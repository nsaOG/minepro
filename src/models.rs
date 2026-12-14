use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModLoader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
}

impl ModLoader {
    pub const ALL: [ModLoader; 4] = [
        ModLoader::Vanilla,
        ModLoader::Fabric,
        ModLoader::Quilt,
        ModLoader::Forge,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ModLoader::Vanilla => "Vanilla",
            ModLoader::Fabric => "Fabric",
            ModLoader::Quilt => "Quilt",
            ModLoader::Forge => "Forge",
        }
    }

    pub fn modrinth_slug(&self) -> Option<&'static str> {
        match self {
            ModLoader::Fabric => Some("fabric"),
            ModLoader::Quilt => Some("quilt"),
            ModLoader::Forge => Some("forge"),
            ModLoader::Vanilla => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    #[serde(default)]
    pub loader_version: String,
    pub max_memory_mb: u32,
    pub java_path: String,
    pub jvm_args: String,
    #[serde(default)]
    pub notes: String,
}

impl Instance {
    pub fn new(name: String, mc_version: String, loader: ModLoader, max_memory_mb: u32) -> Self {
        let base_name = if name.trim().is_empty() {
            mc_version.clone()
        } else {
            name.trim().to_string()
        };
        let sanitize = |s: &str| -> String {
            let cleaned: String = s
                .chars()
                .map(|c| match c {
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
                    _ => c,
                })
                .collect();
            let t = cleaned.trim().trim_end_matches('.');
            if t.is_empty() {
                "instance".to_string()
            } else {
                t.to_string()
            }
        };
        let instances_root = if let Some(dirs) = directories::ProjectDirs::from("com", "minepro", "MinePro") {
            dirs.data_dir().join("instances")
        } else {
            std::path::PathBuf::from("minepro-data").join("instances")
        };
        let base_id = sanitize(&base_name);
        let mut final_id = base_id.clone();
        let mut final_name = base_name.clone();
        let mut n = 1usize;
        while instances_root.join(&final_id).exists() {
            final_id = format!("{base_id} ({n})");
            final_name = format!("{base_name} ({n})");
            n += 1;
        }
        Self {
            id: final_id,
            name: final_name,
            mc_version,
            loader,
            loader_version: String::new(),
            max_memory_mb,
            java_path: String::new(),
            jvm_args: String::new(),
            notes: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountProfile {
    pub id: String,
    pub username: String,
    pub uuid: String,
    pub is_offline: bool,
    #[serde(default)]
    pub mc_access_token: String,
    #[serde(default)]
    pub msa_refresh_token: String,
}

impl AccountProfile {
    pub fn offline(username: &str) -> Self {
        let clean = if username.trim().is_empty() {
            "Steve"
        } else {
            username.trim()
        };
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            username: clean.to_string(),
            uuid: offline_uuid_for(clean),
            is_offline: true,
            mc_access_token: "0".to_string(),
            msa_refresh_token: String::new(),
        }
    }
}

/// Computes standard Minecraft offline UUID (MD5 of "OfflinePlayer:<username>", v3 format).
pub fn offline_uuid_for(username: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{username}").as_bytes());
    let mut bytes: [u8; 16] = hasher.finalize().into();
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherConfig {
    pub default_java_path: String,
    #[serde(default = "default_true")]
    pub auto_download_java: bool,
    pub default_memory_mb: u32,
    #[serde(default)]
    pub accounts: Vec<AccountProfile>,
    #[serde(default)]
    pub active_account_id: Option<String>,
    #[serde(default)]
    pub msa_client_id: String,
    #[serde(default = "default_theme_id")]
    pub theme_id: String,
    #[serde(default = "default_custom_rgb")]
    pub custom_theme_rgb: [u8; 3],
    #[serde(default = "default_custom_bg_rgb")]
    pub custom_bg_rgb: [u8; 3],
    #[serde(default = "default_custom_border_rgb")]
    pub custom_border_rgb: [u8; 3],
    #[serde(default = "default_true")]
    pub fog_enabled: bool,
    #[serde(default)]
    pub custom_bg_path: String,
}

fn default_true() -> bool {
    true
}

fn default_theme_id() -> String {
    "obsidian".to_string()
}

fn default_custom_rgb() -> [u8; 3] {
    [0xe2, 0xe8, 0xf0]
}

fn default_custom_bg_rgb() -> [u8; 3] {
    [0x0f, 0x13, 0x1a]
}

fn default_custom_border_rgb() -> [u8; 3] {
    [0x28, 0x30, 0x40]
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            default_java_path: String::new(),
            auto_download_java: true,
            default_memory_mb: 2048,
            accounts: Vec::new(),
            active_account_id: None,
            msa_client_id: String::new(),
            theme_id: default_theme_id(),
            custom_theme_rgb: default_custom_rgb(),
            custom_bg_rgb: default_custom_bg_rgb(),
            custom_border_rgb: default_custom_border_rgb(),
            fog_enabled: true,
            custom_bg_path: String::new(),
        }
    }
}

impl LauncherConfig {
    pub fn active_account_opt(&self) -> Option<&AccountProfile> {
        if let Some(active_id) = &self.active_account_id {
            if let Some(found) = self.accounts.iter().find(|a| &a.id == active_id) {
                return Some(found);
            }
        }
        self.accounts.first()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<VersionEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LatestVersions {
    pub release: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModrinthContentType {
    Mod,
    Modpack,
    ResourcePack,
    Shader,
}

impl ModrinthContentType {
    pub const ALL: [ModrinthContentType; 4] = [
        ModrinthContentType::Mod,
        ModrinthContentType::Modpack,
        ModrinthContentType::ResourcePack,
        ModrinthContentType::Shader,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ModrinthContentType::Mod => "Mods",
            ModrinthContentType::Modpack => "Modpacks",
            ModrinthContentType::ResourcePack => "Resource Packs",
            ModrinthContentType::Shader => "Shaders",
        }
    }

    pub fn facet_value(&self) -> &'static str {
        match self {
            ModrinthContentType::Mod => "mod",
            ModrinthContentType::Modpack => "modpack",
            ModrinthContentType::ResourcePack => "resourcepack",
            ModrinthContentType::Shader => "shader",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthSearchResponse {
    pub hits: Vec<ModrinthHit>,
    #[serde(default)]
    pub total_hits: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthVersion {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub loaders: Vec<String>,
    pub files: Vec<ModrinthVersionFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthVersionFile {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub size: u64,
}
