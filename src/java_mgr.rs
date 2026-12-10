use crate::events::WorkerEvent;
use crate::storage::Storage;
use serde::Deserialize;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: Option<AdoptiumBinary>,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: Option<AdoptiumPackage>,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    link: String,
}

/// Determines the recommended Java major version for a given Minecraft version string
/// when version.json's `javaVersion.majorVersion` has not been fetched yet.
pub fn required_java_major(mc_version: &str) -> u32 {
    let trimmed = mc_version.trim();
    let parts: Vec<&str> = trimmed.split('.').collect();
    if let Some(first_num) = parts
        .first()
        .and_then(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u32>().ok())
    {
        // Year-based Minecraft versions (e.g., 26.1, 26.2 -> Java 25)
        if first_num >= 26 {
            return 25;
        }
        if first_num >= 24 {
            return 21;
        }
        if first_num == 1 && parts.len() >= 2 {
            let minor: u32 = parts[1]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse()
                .unwrap_or(21);
            let patch: u32 = parts
                .get(2)
                .and_then(|s| {
                    s.chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse()
                        .ok()
                })
                .unwrap_or(0);

            if minor <= 16 {
                return 8;
            }
            if minor <= 19 || (minor == 20 && patch <= 4) {
                return 17;
            }
            return 21;
        }
    }
    // Snapshots (e.g., 26w...) -> Java 25 for 26w+, else 21
    if trimmed.starts_with("26w") || trimmed.starts_with("27w") {
        return 25;
    }
    21
}

pub fn probe_java_major(java_exe: &str) -> Option<u32> {
    let mut cmd = Command::new(java_exe);
    crate::minecraft::apply_no_window(&mut cmd);
    let out = cmd.arg("-version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for line in combined.lines() {
        if let Some(start) = line.find('"') {
            let rest = &line[start + 1..];
            if let Some(end) = rest.find('"') {
                let ver = &rest[..end];
                if let Some(after_one) = ver.strip_prefix("1.") {
                    let major: u32 = after_one
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse()
                        .ok()?;
                    return Some(major);
                }
                let major: u32 = ver
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .ok()?;
                return Some(major);
            }
        }
    }
    None
}

pub fn detect_all_javas(storage: &Storage) -> Vec<(String, u32)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let bin_name = if cfg!(target_os = "windows") {
        "java.exe"
    } else {
        "java"
    };

    // 1. Managed MinePro Java runtimes first
    if let Ok(entries) = fs::read_dir(storage.java_dir()) {
        for entry in entries.flatten() {
            let p = entry.path().join("bin").join(bin_name);
            if p.is_file() {
                candidates.push(p);
            }
        }
    }

    // 2. System Java on PATH
    candidates.push(PathBuf::from("java"));

    // 3. Common Windows JDK/JRE folders
    #[cfg(target_os = "windows")]
    {
        let roots = [
            r"C:\Program Files\Java",
            r"C:\Program Files\Eclipse Adoptium",
            r"C:\Program Files\Microsoft",
            r"C:\Program Files\Zulu",
            r"C:\Program Files\BellSoft",
        ];
        for root in roots {
            if let Ok(entries) = fs::read_dir(root) {
                for entry in entries.flatten() {
                    let p = entry.path().join("bin").join("java.exe");
                    if p.is_file() {
                        candidates.push(p);
                    }
                }
            }
        }
    }

    let mut found = Vec::new();
    for cand in candidates {
        let s = cand.to_string_lossy().to_string();
        if let Some(major) = probe_java_major(&s) {
            if !found.iter().any(|(existing, _)| existing == &s) {
                found.push((s, major));
            }
        }
    }
    found
}

pub fn ensure_java_for_major(
    mc_version: &str,
    needed: u32,
    configured_java: &str,
    auto_download: bool,
    instance_id: Option<&str>,
    storage: &Storage,
    tx: &Sender<WorkerEvent>,
) -> Result<String, String> {
    if !configured_java.trim().is_empty() {
        let cfg = configured_java.trim();
        if let Some(actual) = probe_java_major(cfg) {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[MinePro] Verified configured Java {actual} at {cfg}"
            )));
            if actual == needed || !auto_download {
                return Ok(cfg.to_string());
            }
            let _ = tx.send(WorkerEvent::Log(format!(
                "[MinePro] Minecraft {mc_version} requires Java {needed} (configured is Java {actual}); checking Java {needed}..."
            )));
        }
    }

    let installed = detect_all_javas(storage);
    if let Some((path, ver)) = installed.iter().find(|(_, m)| *m == needed) {
        let _ = tx.send(WorkerEvent::Log(format!(
            "[MinePro] Verified installed Java {ver} for Minecraft {mc_version}: {path}"
        )));
        return Ok(path.clone());
    }

    if !auto_download {
        if let Some((path, ver)) = installed.first() {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[MinePro] Warning: Java {needed} recommended, using Java {ver} ({path})"
            )));
            return Ok(path.clone());
        }
        return Err(format!(
            "Java {needed} is required for Minecraft {mc_version}, and Auto-Download Java is disabled."
        ));
    }

    download_adoptium_jre(needed, instance_id, storage, tx)
}

fn fetch_adoptium_url(major: u32, os: &str, arch: &str) -> Result<String, String> {
    // Try JRE first, then fall back to JDK (e.g. brand-new Java 25 releases sometimes ship JDK before JRE)
    for image_type in ["jre", "jdk"] {
        let api_url = format!(
            "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={arch}&image_type={image_type}&os={os}"
        );
        if let Ok(resp) = ureq::get(&api_url).set("User-Agent", "MinePro/1.0").call() {
            if let Ok(assets) = resp.into_json::<Vec<AdoptiumAsset>>() {
                if let Some(link) = assets
                    .into_iter()
                    .filter_map(|a| a.binary.and_then(|b| b.package).map(|p| p.link))
                    .next()
                {
                    return Ok(link);
                }
            }
        }
    }
    Err(format!(
        "No Adoptium Java {major} build found for {os}/{arch}."
    ))
}

fn download_adoptium_jre(
    major: u32,
    instance_id: Option<&str>,
    storage: &Storage,
    tx: &Sender<WorkerEvent>,
) -> Result<String, String> {
    let bin_name = if cfg!(target_os = "windows") {
        "java.exe"
    } else {
        "java"
    };
    let target_dir = storage.java_dir().join(format!("jre-{major}"));
    let existing_exe = target_dir.join("bin").join(bin_name);
    if existing_exe.is_file() && probe_java_major(&existing_exe.to_string_lossy()).is_some() {
        return Ok(existing_exe.to_string_lossy().to_string());
    }

    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x64"
    };

    let _ = tx.send(WorkerEvent::DownloadProgress {
        instance_id: instance_id.map(str::to_string),
        stage: format!("Resolving Java {major} runtime..."),
        fraction: Some(0.0),
        detail: "Contacting Adoptium API...".to_string(),
    });
    let _ = tx.send(WorkerEvent::Log(format!(
        "[MinePro] Auto-downloading Adoptium Temurin Java {major} ({os}/{arch})..."
    )));

    let download_url = fetch_adoptium_url(major, os, arch)?;

    let archive_path = storage.java_dir().join(format!("jre-{major}.zip"));
    crate::minecraft::stream_download_with_progress(
        &download_url,
        &archive_path,
        &format!("Downloading Java {major}"),
        instance_id,
        tx,
    )?;

    let _ = tx.send(WorkerEvent::DownloadProgress {
        instance_id: instance_id.map(str::to_string),
        stage: format!("Extracting Java {major}..."),
        fraction: Some(0.0),
        detail: "0%".to_string(),
    });
    extract_jre_zip(&archive_path, &target_dir, major, instance_id, tx)?;
    let _ = fs::remove_file(&archive_path);

    if existing_exe.is_file() {
        let exe_str = existing_exe.to_string_lossy().to_string();
        if let Some(verified) = probe_java_major(&exe_str) {
            let _ = tx.send(WorkerEvent::Log(format!(
                "[MinePro] Verified Java {verified} installed at {}",
                target_dir.display()
            )));
            return Ok(exe_str);
        }
    }

    Err(format!(
        "Extracted Java {major}, but {} could not be verified.",
        existing_exe.display()
    ))
}

fn extract_jre_zip(
    zip_path: &Path,
    target_dir: &Path,
    major: u32,
    instance_id: Option<&str>,
    tx: &Sender<WorkerEvent>,
) -> Result<(), String> {
    if target_dir.exists() {
        let _ = fs::remove_dir_all(target_dir);
    }
    fs::create_dir_all(target_dir).map_err(|e| e.to_string())?;
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let total = archive.len().max(1);
    let mut last_emit = Instant::now();

    for i in 0..archive.len() {
        if last_emit.elapsed() >= Duration::from_millis(80) || i + 1 == archive.len() {
            let frac = (i + 1) as f32 / total as f32;
            let _ = tx.send(WorkerEvent::DownloadProgress {
                instance_id: instance_id.map(str::to_string),
                stage: format!("Extracting Java {major}"),
                fraction: Some(frac),
                detail: format!("{:.0}% ({}/{})", frac * 100.0, i + 1, total),
            });
            last_emit = Instant::now();
        }
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let raw_name = entry.name().replace('\\', "/");
        // Strip top-level archive folder (e.g. jdk-21.0.5+11-jre/bin/java.exe -> bin/java.exe)
        let Some((_, rel)) = raw_name.split_once('/') else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        let dest = target_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = File::create(&dest).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
