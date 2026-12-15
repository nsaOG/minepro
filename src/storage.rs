use crate::models::{Instance, LauncherConfig};
use directories::ProjectDirs;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Storage {
    pub root_dir: PathBuf,
}

impl Storage {
    pub fn new() -> Self {
        #[cfg(target_os = "windows")]
        let root_dir = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
            .join("MinePro")
            .join("game");
        #[cfg(not(target_os = "windows"))]
        let root_dir = if let Some(dirs) = ProjectDirs::from("org", "minepro", "MinePro") {
            dirs.data_dir().to_path_buf()
        } else {
            PathBuf::from("minepro-data")
        };
        let _ = fs::create_dir_all(&root_dir);
        let _ = fs::create_dir_all(root_dir.join("instances"));
        let _ = fs::create_dir_all(root_dir.join("versions"));
        let _ = fs::create_dir_all(root_dir.join("libraries"));
        let _ = fs::create_dir_all(root_dir.join("assets"));
        let _ = fs::create_dir_all(root_dir.join("java"));
        let _ = fs::create_dir_all(root_dir.join("mc-install"));
        let _ = fs::create_dir_all(root_dir.join("themes"));
        Self { root_dir }
    }

    pub fn instances_file(&self) -> PathBuf {
        self.root_dir.join("instances.json")
    }

    pub fn config_file(&self) -> PathBuf {
        self.root_dir.join("config.json")
    }

    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.root_dir.join("instances").join(id)
    }

    pub fn game_dir(&self, id: &str) -> PathBuf {
        self.instance_dir(id).join(".minecraft")
    }

    pub fn java_dir(&self) -> PathBuf {
        self.root_dir.join("java")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.root_dir.join("themes")
    }

    pub fn mc_install_dir(&self) -> PathBuf {
        self.root_dir.join("mc-install")
    }

    pub fn ensure_instance_dirs(&self, id: &str) -> std::io::Result<()> {
        let mc = self.game_dir(id);
        fs::create_dir_all(&mc)?;
        fs::create_dir_all(mc.join("mods"))?;
        fs::create_dir_all(mc.join("resourcepacks"))?;
        fs::create_dir_all(mc.join("shaderpacks"))?;
        fs::create_dir_all(mc.join("saves"))?;
        fs::create_dir_all(mc.join("logs"))?;
        Ok(())
    }

    pub fn delete_instance_dir(&self, id: &str) -> std::io::Result<()> {
        let dir = self.instance_dir(id);
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn load_instances(&self) -> Vec<Instance> {
        let path = self.instances_file();
        if let Ok(data) = fs::read_to_string(path) {
            if let Ok(list) = serde_json::from_str::<Vec<Instance>>(&data) {
                return list;
            }
        }
        Vec::new()
    }

    pub fn save_instances(&self, instances: &[Instance]) {
        if let Ok(json) = serde_json::to_string_pretty(instances) {
            let _ = fs::write(self.instances_file(), json);
        }
    }

    pub fn load_config(&self) -> LauncherConfig {
        let path = self.config_file();
        if let Ok(data) = fs::read_to_string(path) {
            if let Ok(cfg) = serde_json::from_str::<LauncherConfig>(&data) {
                return cfg;
            }
        }
        LauncherConfig::default()
    }

    pub fn save_config(&self, config: &LauncherConfig) {
        if let Ok(json) = serde_json::to_string_pretty(config) {
            let _ = fs::write(self.config_file(), json);
        }
    }
}

pub fn open_folder_in_explorer(path: &Path) {
    let _ = fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
}
