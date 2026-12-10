use crate::events::WorkerEvent;
use crate::models::AccountProfile;
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

// Official Microsoft Live OAuth desktop client ID (supports device_code with zero Azure setup)
const LIVE_CLIENT_ID: &str = "00000000402b5328";
const LIVE_CONNECT_URL: &str = "https://login.live.com/oauth20_connect.srf";
const LIVE_TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";
const LIVE_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";

// Optional Azure Device Code endpoints when a custom Azure Client ID is configured
const DEVICE_CODE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

const XBL_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_AUTH_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    user_code: String,
    device_code: String,
    verification_uri: String,
    #[serde(default = "default_interval")]
    interval: u64,
    #[serde(default = "default_expires")]
    expires_in: u64,
}

fn default_interval() -> u64 {
    5
}
fn default_expires() -> u64 {
    900
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct XboxResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: DisplayClaims,
}

#[derive(Debug, Deserialize)]
struct DisplayClaims {
    xui: Vec<XuiEntry>,
}

#[derive(Debug, Deserialize)]
struct XuiEntry {
    uhs: String,
}

#[derive(Debug, Deserialize)]
struct McLoginResponse {
    access_token: String,
}

#[derive(Debug, Deserialize)]
struct McProfileResponse {
    id: String,
    name: String,
}

pub fn start_microsoft_device_login(
    custom_client_id: String,
    cancel: Arc<AtomicBool>,
    tx: Sender<WorkerEvent>,
) {
    std::thread::spawn(move || {
        let res = run_device_login(&custom_client_id, &cancel, &tx);
        if !cancel.load(Ordering::Relaxed) {
            let _ = tx.send(WorkerEvent::MsaLoginFinished(res));
        }
    });
}

fn run_device_login(
    custom_client_id: &str,
    cancel: &AtomicBool,
    tx: &Sender<WorkerEvent>,
) -> Result<AccountProfile, String> {
    let cid = custom_client_id.trim();
    let use_azure = !cid.is_empty();

    let device_resp: DeviceCodeResponse = if use_azure {
        ureq::post(DEVICE_CODE_URL)
            .send_form(&[("client_id", cid), ("scope", "XboxLive.signin offline_access")])
            .map_err(|e| format!("Microsoft device code request failed: {e}"))?
            .into_json()
            .map_err(|e| format!("Failed parsing device code response: {e}"))?
    } else {
        ureq::post(LIVE_CONNECT_URL)
            .send_form(&[
                ("client_id", LIVE_CLIENT_ID),
                ("scope", LIVE_SCOPE),
                ("response_type", "device_code"),
            ])
            .map_err(|e| format!("Microsoft Live connect failed: {e}"))?
            .into_json()
            .map_err(|e| format!("Failed parsing Microsoft connect response: {e}"))?
    };

    let auto_url = if device_resp.verification_uri.contains('?') {
        format!("{}&otc={}", device_resp.verification_uri, device_resp.user_code)
    } else {
        format!("{}?otc={}", device_resp.verification_uri, device_resp.user_code)
    };

    let _ = open::that(&auto_url);
    let _ = tx.send(WorkerEvent::MsaDeviceCode {
        user_code: device_resp.user_code.clone(),
        verification_uri: auto_url.clone(),
    });
    let _ = tx.send(WorkerEvent::Log(format!(
        "[MinePro] Microsoft Login: opened {auto_url} (code: {})",
        device_resp.user_code
    )));

    let interval = Duration::from_secs(device_resp.interval.max(3));
    let max_polls = (device_resp.expires_in / interval.as_secs()).max(1);

    let mut msa_access = String::new();
    let mut msa_refresh = String::new();

    for _ in 0..max_polls {
        std::thread::sleep(interval);
        if cancel.load(Ordering::Relaxed) {
            return Err("Login cancelled.".to_string());
        }

        let resp = if use_azure {
            ureq::post(TOKEN_URL).send_form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", cid),
                ("device_code", &device_resp.device_code),
            ])
        } else {
            ureq::post(LIVE_TOKEN_URL).send_form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", LIVE_CLIENT_ID),
                ("device_code", &device_resp.device_code),
            ])
        };

        let parsed: TokenResponse = match resp {
            Ok(r) => r.into_json().map_err(|e| e.to_string())?,
            Err(ureq::Error::Status(_, r)) => r.into_json().map_err(|e| e.to_string())?,
            Err(e) => return Err(format!("Microsoft token polling failed: {e}")),
        };

        if let Some(token) = parsed.access_token {
            msa_access = token;
            msa_refresh = parsed.refresh_token.unwrap_or_default();
            break;
        }

        match parsed.error.as_deref() {
            Some("authorization_pending") | Some("slow_down") => continue,
            Some(other) => return Err(format!("Microsoft auth error: {other}")),
            None => continue,
        }
    }

    if msa_access.is_empty() {
        return Err("Microsoft login timed out before completion.".to_string());
    }

    complete_xbox_and_mc_auth(&msa_access, &msa_refresh, use_azure)
}

pub fn refresh_online_account(
    account: &AccountProfile,
    client_id: &str,
) -> Result<AccountProfile, String> {
    if account.is_offline || account.msa_refresh_token.is_empty() {
        return Ok(account.clone());
    }
    let cid = client_id.trim();
    let use_azure = !cid.is_empty();
    let resp: TokenResponse = if use_azure {
        ureq::post(TOKEN_URL)
            .send_form(&[
                ("grant_type", "refresh_token"),
                ("client_id", cid),
                ("refresh_token", &account.msa_refresh_token),
                ("scope", "XboxLive.signin offline_access"),
            ])
            .map_err(|e| format!("Failed refreshing Microsoft token: {e}"))?
            .into_json()
            .map_err(|e| format!("Failed parsing token refresh: {e}"))?
    } else {
        ureq::post(LIVE_TOKEN_URL)
            .send_form(&[
                ("client_id", LIVE_CLIENT_ID),
                ("refresh_token", &account.msa_refresh_token),
                ("grant_type", "refresh_token"),
                ("scope", LIVE_SCOPE),
            ])
            .map_err(|e| format!("Failed refreshing Live token: {e}"))?
            .into_json()
            .map_err(|e| format!("Failed parsing Live token refresh: {e}"))?
    };

    let msa_access = resp
        .access_token
        .ok_or_else(|| "No access token returned during refresh.".to_string())?;
    let msa_refresh = resp
        .refresh_token
        .unwrap_or_else(|| account.msa_refresh_token.clone());
    let mut updated = complete_xbox_and_mc_auth(&msa_access, &msa_refresh, use_azure)?;
    updated.id = account.id.clone();
    Ok(updated)
}

fn complete_xbox_and_mc_auth(
    msa_access: &str,
    msa_refresh: &str,
    prefix_d: bool,
) -> Result<AccountProfile, String> {
    let ticket = if prefix_d {
        format!("d={msa_access}")
    } else {
        msa_access.to_string()
    };

    let xbl_body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": ticket
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let xbl_resp: XboxResponse = ureq::post(XBL_AUTH_URL)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_json(xbl_body)
        .map_err(|e| format!("Xbox Live auth failed: {e}"))?
        .into_json()
        .map_err(|e| format!("Xbox Live response error: {e}"))?;

    let xsts_body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl_resp.token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });
    let xsts_resp: XboxResponse = ureq::post(XSTS_AUTH_URL)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_json(xsts_body)
        .map_err(|e| format!("Xbox XSTS auth failed: {e}"))?
        .into_json()
        .map_err(|e| format!("Xbox XSTS response error: {e}"))?;

    let uhs = xsts_resp
        .display_claims
        .xui
        .first()
        .map(|x| x.uhs.as_str())
        .ok_or_else(|| "Missing Xbox userhash (uhs).".to_string())?;

    let mc_login_body = serde_json::json!({
        "identityToken": format!("XBL3.0 x={uhs};{}", xsts_resp.token)
    });
    let mc_login: McLoginResponse = ureq::post(MC_LOGIN_URL)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_json(mc_login_body)
        .map_err(|e| format!("Minecraft services login failed: {e}"))?
        .into_json()
        .map_err(|e| format!("Minecraft login response error: {e}"))?;

    let profile: McProfileResponse = ureq::get(MC_PROFILE_URL)
        .set("Authorization", &format!("Bearer {}", mc_login.access_token))
        .call()
        .map_err(|e| format!("Failed fetching Minecraft profile (do you own Java Edition?): {e}"))?
        .into_json()
        .map_err(|e| format!("Minecraft profile parse error: {e}"))?;

    Ok(AccountProfile {
        id: uuid::Uuid::new_v4().to_string(),
        username: profile.name,
        uuid: profile.id,
        is_offline: false,
        mc_access_token: mc_login.access_token,
        msa_refresh_token: msa_refresh.to_string(),
    })
}
