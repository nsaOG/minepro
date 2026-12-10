use crate::events::WorkerEvent;
use crate::models::ModLoader;
use crate::storage::Storage;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::Sender;

#[derive(Debug, Deserialize)]
struct LoaderVersionEntry {
    loader: LoaderMeta,
}

#[derive(Debug, Deserialize)]
struct LoaderMeta {
    version: String,
    #[serde(default)]
    stable: bool,
}

#[derive(Debug, Deserialize)]
struct ForgePromotions {
    promos: HashMap<String, String>,
}

pub fn fetch_loader_versions_async(
    mc_version: String,
    loader: ModLoader,
    tx: Sender<WorkerEvent>,
) {
    std::thread::spawn(move || {
        let result = fetch_loader_versions(&mc_version, loader);
        let _ = tx.send(WorkerEvent::LoaderVersionsLoaded {
            mc_version,
            loader,
            result,
        });
    });
}

fn fetch_loader_versions(mc_version: &str, loader: ModLoader) -> Result<Vec<String>, String> {
    match loader {
        ModLoader::Vanilla => Ok(Vec::new()),
        ModLoader::Fabric | ModLoader::Quilt => {
            let (name, meta_base) = if loader == ModLoader::Quilt {
                ("Quilt", "https://meta.quiltmc.org/v3")
            } else {
                ("Fabric", "https://meta.fabricmc.net/v2")
            };
            let url = format!("{meta_base}/versions/loader/{mc_version}");
            let entries: Vec<LoaderVersionEntry> = ureq::get(&url)
                .set("User-Agent", "MinePro/0.1.0")
                .call()
                .map_err(|e| format!("{name} does not support {mc_version} ({e})"))?
                .into_json()
                .map_err(|e| format!("Failed parsing {name} versions: {e}"))?;

            let mut list: Vec<String> = entries.into_iter().map(|e| e.loader.version).collect();
            if list.is_empty() {
                return Err(format!("No {name} versions found for {mc_version}."));
            }
            list.truncate(40);
            Ok(list)
        }
        ModLoader::Forge => {
            let map: HashMap<String, Vec<String>> = ureq::get(
                "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json",
            )
            .set("User-Agent", "MinePro/0.1.0")
            .call()
            .map_err(|e| format!("Failed fetching Forge versions: {e}"))?
            .into_json()
            .map_err(|e| format!("Failed parsing Forge metadata: {e}"))?;

            let prefix = format!("{mc_version}-");
            let mut versions: Vec<String> = map
                .get(mc_version)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|full| full.strip_prefix(&prefix).unwrap_or(&full).to_string())
                .collect();
            versions.reverse();
            if versions.is_empty() {
                return Err(format!("No Forge builds found for {mc_version}."));
            }
            versions.truncate(40);
            Ok(versions)
        }
    }
}

/// Fetches a Fabric or Quilt loader profile JSON (which specifies `mainClass` + extra `libraries`),
/// returning `(profile_json, resolved_loader_version)`.
pub fn fetch_fabric_or_quilt_profile(
    is_quilt: bool,
    mc_version: &str,
    preferred_loader_ver: &str,
    tx: &Sender<WorkerEvent>,
) -> Result<(serde_json::Value, String), String> {
    let (name, meta_base) = if is_quilt {
        ("Quilt", "https://meta.quiltmc.org/v3")
    } else {
        ("Fabric", "https://meta.fabricmc.net/v2")
    };

    let loader_ver = if !preferred_loader_ver.trim().is_empty() {
        preferred_loader_ver.trim().to_string()
    } else {
        let _ = tx.send(WorkerEvent::LaunchProgress(format!(
            "Fetching latest {name} loader for {mc_version}..."
        )));
        let list_url = format!("{meta_base}/versions/loader/{mc_version}");
        let entries: Vec<LoaderVersionEntry> = ureq::get(&list_url)
            .set("User-Agent", "MinePro/0.1.0")
            .call()
            .map_err(|e| format!("{name} does not support Minecraft {mc_version} ({e})"))?
            .into_json()
            .map_err(|e| format!("Failed parsing {name} loader versions: {e}"))?;

        entries
            .iter()
            .find(|e| e.loader.stable)
            .or_else(|| entries.first())
            .map(|e| e.loader.version.clone())
            .ok_or_else(|| format!("No {name} loader builds found for Minecraft {mc_version}."))?
    };

    let profile_url = format!("{meta_base}/versions/loader/{mc_version}/{loader_ver}/profile/json");
    let _ = tx.send(WorkerEvent::Log(format!(
        "[MinePro] Using {name} loader {loader_ver} for Minecraft {mc_version}"
    )));
    let profile: serde_json::Value = ureq::get(&profile_url)
        .set("User-Agent", "MinePro/0.1.0")
        .call()
        .map_err(|e| format!("Failed fetching {name} profile JSON: {e}"))?
        .into_json()
        .map_err(|e| format!("Failed parsing {name} profile JSON: {e}"))?;

    Ok((profile, loader_ver))
}

/// Ensures Forge is installed into `storage.mc_install_dir()`, returning `(version_id, forge_ver)`.
pub fn ensure_forge_installed(
    mc_version: &str,
    preferred_forge_ver: &str,
    java_exe: &str,
    instance_id: Option<&str>,
    storage: &Storage,
    tx: &Sender<WorkerEvent>,
) -> Result<(String, String), String> {
    let forge_ver = if !preferred_forge_ver.trim().is_empty() {
        preferred_forge_ver.trim().to_string()
    } else {
        let _ = tx.send(WorkerEvent::LaunchProgress(format!(
            "Checking Forge version for {mc_version}..."
        )));
        let promos: ForgePromotions = ureq::get(
            "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
        )
        .set("User-Agent", "MinePro/0.1.0")
        .call()
        .map_err(|e| format!("Failed fetching Forge versions: {e}"))?
        .into_json()
        .map_err(|e| format!("Failed parsing Forge promotions: {e}"))?;

        let rec_key = format!("{mc_version}-recommended");
        let lat_key = format!("{mc_version}-latest");
        promos
            .promos
            .get(&rec_key)
            .or_else(|| promos.promos.get(&lat_key))
            .cloned()
            .ok_or_else(|| format!("No Forge build found for Minecraft {mc_version}."))?
    };

    let install_root = storage.mc_install_dir();
    ensure_dummy_launcher_profiles(&install_root)?;

    let expected_ids = [
        format!("{mc_version}-forge-{forge_ver}"),
        format!("{mc_version}-Forge{forge_ver}"),
    ];
    for id in &expected_ids {
        if install_root
            .join("versions")
            .join(id)
            .join(format!("{id}.json"))
            .is_file()
        {
            return Ok((id.clone(), forge_ver));
        }
    }

    let installer_jar = install_root.join(format!("forge-{mc_version}-{forge_ver}-installer.jar"));
    if !installer_jar.exists() {
        let url = format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc_version}-{forge_ver}/forge-{mc_version}-{forge_ver}-installer.jar"
        );
        let stage = format!("Downloading Forge {forge_ver}");
        crate::minecraft::stream_download_with_progress(&url, &installer_jar, &stage, instance_id, tx)?;
    }

    let _ = tx.send(WorkerEvent::DownloadProgress {
        instance_id: instance_id.map(str::to_string),
        stage: format!("Installing Forge {forge_ver}..."),
        fraction: None,
        detail: "Running Forge client installer (15-30s)".to_string(),
    });
    let _ = tx.send(WorkerEvent::Log(format!(
        "[MinePro] Installing Forge {mc_version}-{forge_ver}..."
    )));

    let mut forge_cmd = Command::new(java_exe);
    crate::minecraft::apply_no_window(&mut forge_cmd);
    let output = forge_cmd
        .arg("-jar")
        .arg(&installer_jar)
        .arg("--installClient")
        .arg(&install_root)
        .output()
        .map_err(|e| format!("Failed running Forge installer: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Forge installer failed: {stderr}"));
    }

    for id in &expected_ids {
        if install_root
            .join("versions")
            .join(id)
            .join(format!("{id}.json"))
            .is_file()
        {
            return Ok((id.clone(), forge_ver));
        }
    }

    if let Ok(entries) = fs::read_dir(install_root.join("versions")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(mc_version) && name.to_lowercase().contains("forge") {
                if entry.path().join(format!("{name}.json")).is_file() {
                    return Ok((name, forge_ver));
                }
            }
        }
    }

    Err("Forge installer finished, but the Forge version JSON was not found.".to_string())
}

pub fn ensure_dummy_launcher_profiles(install_root: &Path) -> Result<(), String> {
    fs::create_dir_all(install_root).map_err(|e| e.to_string())?;
    let profiles = install_root.join("launcher_profiles.json");
    if !profiles.exists() {
        fs::write(&profiles, r#"{"profiles":{}}"#).map_err(|e| e.to_string())?;
    }
    Ok(())
}
