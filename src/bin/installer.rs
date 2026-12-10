#![windows_subsystem = "windows"]

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

/// Replace this with your custom domain's direct download URL for minepro.exe
const LAUNCHER_DOWNLOAD_URL: &str = "https://minepro.nsaog.in/download/minepro.exe";

fn install_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("MinePro")
}

fn create_desktop_shortcut(target_exe: &PathBuf) {
    let target = target_exe.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $lnk = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\\MinePro.lnk'); \
         $lnk.TargetPath = '{target}'; \
         $lnk.WorkingDirectory = '{}'; \
         $lnk.Save()",
        target_exe
            .parent()
            .map(|p| p.to_string_lossy().replace('\'', "''"))
            .unwrap_or_default()
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .status();
}

fn main() {
    let dir = install_dir();
    let _ = fs::create_dir_all(&dir);
    let exe_path = dir.join("minepro.exe");

    if let Ok(resp) = ureq::get(LAUNCHER_DOWNLOAD_URL)
        .set("User-Agent", "MinePro-Installer/0.1.0")
        .call()
    {
        let mut reader = resp.into_reader();
        if let Ok(mut file) = File::create(&exe_path) {
            let mut buf = Vec::new();
            if std::io::Read::read_to_end(&mut reader, &mut buf).is_ok() && !buf.is_empty() {
                let _ = file.write_all(&buf);
                create_desktop_shortcut(&exe_path);
                let _ = Command::new(&exe_path).spawn();
            }
        }
    }
}
