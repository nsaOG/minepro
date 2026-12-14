use crate::auth;
use crate::events::WorkerEvent;
use crate::java_mgr;
use crate::modloaders;
use crate::models::{AccountProfile, Instance, ModLoader, VersionManifest};
use crate::storage::Storage;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MANIFEST_URL: &str = "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json";

pub fn fetch_manifest(tx: Sender<WorkerEvent>) {
    std::thread::spawn(move || {
        let res = ureq::get(MANIFEST_URL)
            .set("User-Agent", "MinePro/0.1.0")
            .call()
            .map_err(|e| format!("Failed to fetch version manifest: {e}"))
            .and_then(|resp| {
                resp.into_json::<VersionManifest>()
                    .map_err(|e| format!("Failed to parse version manifest: {e}"))
            });
        let _ = tx.send(WorkerEvent::ManifestLoaded(res));
    });
}

fn current_os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn rules_allow(rules: Option<&Value>) -> bool {
    let Some(arr) = rules.and_then(|v| v.as_array()) else {
        return true;
    };
    let os_name = current_os_name();
    let mut allowed = false;
    for rule in arr {
        // Skip feature-gated demo/resolution rules
        if rule.get("features").is_some() {
            continue;
        }
        let matches = match rule.get("os").and_then(|o| o.get("name")).and_then(|n| n.as_str()) {
            Some(name) => name == os_name,
            None => true,
        };
        if matches {
            allowed = rule.get("action").and_then(|a| a.as_str()) == Some("allow");
        }
    }
    allowed
}

fn maven_coords_to_path(coords: &str) -> Option<String> {
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group_path = parts[0].replace('.', "/");
    let artifact = parts[1];
    let (ver, ext) = if let Some((v, e)) = parts[2].split_once('@') {
        (v, e)
    } else {
        (parts[2], "jar")
    };
    if parts.len() >= 4 {
        let (cls, cls_ext) = if let Some((c, e)) = parts[3].split_once('@') {
            (c, e)
        } else {
            (parts[3], ext)
        };
        Some(format!("{group_path}/{artifact}/{ver}/{artifact}-{ver}-{cls}.{cls_ext}"))
    } else {
        Some(format!("{group_path}/{artifact}/{ver}/{artifact}-{ver}.{ext}"))
    }
}

pub fn stream_download_with_progress(
    url: &str,
    dest: &Path,
    stage: &str,
    instance_id: Option<&str>,
    tx: &Sender<WorkerEvent>,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let resp = ureq::get(url)
        .set("User-Agent", "MinePro/0.1.0")
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    let total_bytes: Option<u64> = resp
        .header("Content-Length")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0);
    let mut reader = resp.into_reader();
    let tmp = dest.with_extension("part");
    let mut file = File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;

    let mut buf = [0u8; 65536];
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now() - Duration::from_millis(200);

    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("read {url}: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        downloaded += n as u64;

        if last_emit.elapsed() >= Duration::from_millis(80) {
            let (fraction, detail) = match total_bytes {
                Some(total) => {
                    let frac = (downloaded as f32 / total as f32).clamp(0.0, 1.0);
                    (
                        Some(frac),
                        format!(
                            "{:.0}% • {:.1} / {:.1} MB",
                            frac * 100.0,
                            downloaded as f64 / 1_048_576.0,
                            total as f64 / 1_048_576.0
                        ),
                    )
                }
                None => (None, format!("{:.1} MB", downloaded as f64 / 1_048_576.0)),
            };
            let _ = tx.send(WorkerEvent::DownloadProgress {
                instance_id: instance_id.map(str::to_string),
                stage: stage.to_string(),
                fraction,
                detail,
            });
            last_emit = Instant::now();
        }
    }

    let (fraction, detail) = match total_bytes {
        Some(total) => (
            Some(1.0),
            format!("100% • {:.1} MB", total as f64 / 1_048_576.0),
        ),
        None => (
            Some(1.0),
            format!("100% • {:.1} MB", downloaded as f64 / 1_048_576.0),
        ),
    };
    let _ = tx.send(WorkerEvent::DownloadProgress {
        instance_id: instance_id.map(str::to_string),
        stage: stage.to_string(),
        fraction,
        detail,
    });

    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp, dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
    Ok(())
}

fn download_with_agent(agent: &ureq::Agent, url: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let resp = agent
        .get(url)
        .set("User-Agent", "MinePro/0.1.0")
        .call()
        .map_err(|e| format!("GET {url}: {e}"))?;
    let mut reader = resp.into_reader();
    let tmp = dest.with_extension("part");
    let mut file = File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp, dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
    Ok(())
}

/// Downloads missing `(url, dest, strict)` items concurrently using HTTP keep-alive worker threads.
pub fn download_batch_parallel(
    items: &[(String, PathBuf, bool)],
    stage: &str,
    workers: usize,
    instance_id: Option<&str>,
    tx: &Sender<WorkerEvent>,
) -> Result<(), String> {
    let missing: Vec<&(String, PathBuf, bool)> =
        items.iter().filter(|(_, dest, _)| !dest.exists()).collect();
    if missing.is_empty() {
        return Ok(());
    }

    let total = missing.len();
    let _ = tx.send(WorkerEvent::DownloadProgress {
        instance_id: instance_id.map(str::to_string),
        stage: stage.to_string(),
        fraction: Some(0.0),
        detail: format!("0% (0/{total})"),
    });

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build();

    let next_idx = AtomicUsize::new(0);
    let done_count = AtomicUsize::new(0);
    let aborted = AtomicBool::new(false);
    let first_err: Mutex<Option<String>> = Mutex::new(None);
    let last_emit = Mutex::new(Instant::now() - Duration::from_millis(200));

    let thread_count = workers.clamp(1, 24).min(total);
    std::thread::scope(|s| {
        for _ in 0..thread_count {
            s.spawn(|| {
                while !aborted.load(Ordering::Relaxed) {
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    let Some((url, dest, strict)) = missing.get(idx) else {
                        break;
                    };
                    if let Err(err) = download_with_agent(&agent, url, dest) {
                        if *strict {
                            aborted.store(true, Ordering::Relaxed);
                            if let Ok(mut guard) = first_err.lock() {
                                if guard.is_none() {
                                    *guard = Some(err);
                                }
                            }
                            break;
                        }
                    }
                    let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Ok(mut t_guard) = last_emit.try_lock() {
                        if t_guard.elapsed() >= Duration::from_millis(80) || done == total {
                            let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
                            let _ = tx.send(WorkerEvent::DownloadProgress {
                                instance_id: instance_id.map(str::to_string),
                                stage: stage.to_string(),
                                fraction: Some(frac),
                                detail: format!("{:.0}% ({done}/{total})", frac * 100.0),
                            });
                            *t_guard = Instant::now();
                        }
                    }
                }
            });
        }
    });

    if let Ok(guard) = first_err.lock() {
        if let Some(err) = guard.as_ref() {
            return Err(err.clone());
        }
    }
    Ok(())
}

fn download_if_missing(url: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        return Ok(());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build();
    download_with_agent(&agent, url, dest)
}

fn extract_natives(jar_path: &Path, natives_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(natives_dir).map_err(|e| e.to_string())?;
    let file = File::open(jar_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        if entry.is_dir() || name.starts_with("META-INF/") {
            continue;
        }
        if name.ends_with(".dll") || name.ends_with(".so") || name.ends_with(".dylib") {
            let file_name = Path::new(&name)
                .file_name()
                .ok_or_else(|| "invalid native entry".to_string())?;
            let out_path = natives_dir.join(file_name);
            if !out_path.exists() {
                let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn ensure_vanilla_json(
    mc_version: &str,
    versions_root: &Path,
    manifest: Option<&VersionManifest>,
) -> Result<Value, String> {
    let version_dir = versions_root.join(mc_version);
    let json_path = version_dir.join(format!("{mc_version}.json"));
    if !json_path.exists() {
        let fetched;
        let m = match manifest {
            Some(m) => m,
            None => {
                fetched = ureq::get(MANIFEST_URL)
                    .set("User-Agent", "MinePro/0.1.0")
                    .call()
                    .map_err(|e| format!("Failed fetching manifest: {e}"))?
                    .into_json::<VersionManifest>()
                    .map_err(|e| format!("Failed parsing manifest: {e}"))?;
                &fetched
            }
        };
        let entry = m
            .versions
            .iter()
            .find(|v| v.id == mc_version)
            .ok_or_else(|| format!("Minecraft version '{mc_version}' not found in Mojang manifest."))?;
        download_if_missing(&entry.url, &json_path)?;
    }
    let raw = fs::read_to_string(&json_path).map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn launch_instance(
    instance: Instance,
    account: AccountProfile,
    msa_client_id: String,
    default_java: String,
    auto_download_java: bool,
    storage: Storage,
    manifest: Option<VersionManifest>,
    tx: Sender<WorkerEvent>,
) {
    std::thread::spawn(move || {
        let id = instance.id.clone();
        let result = run_launch(
            &instance,
            account,
            &msa_client_id,
            &default_java,
            auto_download_java,
            &storage,
            manifest.as_ref(),
            &tx,
        );
        let _ = tx.send(WorkerEvent::InstanceFinished(id, result));
    });
}

#[allow(clippy::too_many_arguments)]
fn run_launch(
    instance: &Instance,
    mut account: AccountProfile,
    msa_client_id: &str,
    default_java: &str,
    auto_download_java: bool,
    storage: &Storage,
    manifest: Option<&VersionManifest>,
    tx: &Sender<WorkerEvent>,
) -> Result<(), String> {
    let log = |msg: &str| {
        let _ = tx.send(WorkerEvent::Log(msg.to_string()));
    };
    let progress = |msg: &str| {
        let _ = tx.send(WorkerEvent::LaunchProgress(msg.to_string()));
    };

    let inst_id = Some(instance.id.as_str());
    let progress_pct = |stage: &str, fraction: Option<f32>, detail: String| {
        let _ = tx.send(WorkerEvent::DownloadProgress {
            instance_id: inst_id.map(str::to_string),
            stage: stage.to_string(),
            fraction,
            detail,
        });
    };

    log(&format!(
        "[MinePro] Preparing '{}' (Minecraft {} / {})",
        instance.name,
        instance.mc_version,
        instance.loader.label()
    ));

    storage
        .ensure_instance_dirs(&instance.id)
        .map_err(|e| format!("Failed creating instance directories: {e}"))?;

    if !account.is_offline && !account.msa_refresh_token.is_empty() && !msa_client_id.trim().is_empty() {
        progress_pct("Refreshing Microsoft session...", Some(0.05), "5%".to_string());
        if let Ok(refreshed) = auth::refresh_online_account(&account, msa_client_id) {
            account = refreshed;
        }
    }

    // Fetch vanilla version metadata first so we can read Mojang's exact `javaVersion.majorVersion`
    progress_pct(
        "Checking version metadata...",
        Some(0.1),
        format!("MC {}", instance.mc_version),
    );
    let vanilla_json = ensure_vanilla_json(
        &instance.mc_version,
        &storage.root_dir.join("versions"),
        manifest,
    )?;

    let required_java = vanilla_json
        .pointer("/javaVersion/majorVersion")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32)
        .unwrap_or_else(|| java_mgr::required_java_major(&instance.mc_version));

    let configured_java = if !instance.java_path.trim().is_empty() {
        instance.java_path.as_str()
    } else {
        default_java
    };
    let java_cmd = java_mgr::ensure_java_for_major(
        &instance.mc_version,
        required_java,
        configured_java,
        auto_download_java,
        inst_id,
        storage,
        tx,
    )?;
    log(&format!(
        "[MinePro] Required Java: {required_java} -> Using: {java_cmd}"
    ));

    // Resolve loader profiles (inheritsFrom vanilla + loader JSON)
    let mut profiles: Vec<Value> = Vec::new();

    match instance.loader {
        ModLoader::Vanilla => {
            profiles.push(vanilla_json);
        }
        ModLoader::Fabric | ModLoader::Quilt => {
            let is_quilt = instance.loader == ModLoader::Quilt;
            progress_pct(
                &format!("Resolving {} profile...", instance.loader.label()),
                Some(0.0),
                "0%".to_string(),
            );
            let (loader_json, resolved_ver) = modloaders::fetch_fabric_or_quilt_profile(
                is_quilt,
                &instance.mc_version,
                &instance.loader_version,
                tx,
            )?;
            let _ = tx.send(WorkerEvent::ResolvedLoaderVersion {
                instance_id: instance.id.clone(),
                loader_version: resolved_ver,
            });
            profiles.push(vanilla_json);
            profiles.push(loader_json);
        }
        ModLoader::Forge => {
            let (forge_id, resolved_ver) = modloaders::ensure_forge_installed(
                &instance.mc_version,
                &instance.loader_version,
                &java_cmd,
                inst_id,
                storage,
                tx,
            )?;
            let _ = tx.send(WorkerEvent::ResolvedLoaderVersion {
                instance_id: instance.id.clone(),
                loader_version: resolved_ver,
            });
            let forge_json_path = storage
                .mc_install_dir()
                .join("versions")
                .join(&forge_id)
                .join(format!("{forge_id}.json"));
            let forge_raw = fs::read_to_string(&forge_json_path)
                .map_err(|e| format!("Failed reading Forge JSON: {e}"))?;
            let forge_json: Value =
                serde_json::from_str(&forge_raw).map_err(|e| e.to_string())?;
            profiles.push(vanilla_json);
            profiles.push(forge_json);
        }
    }

    // Download client JAR for the base vanilla version
    let base_profile = &profiles[0];
    let base_id = base_profile["id"].as_str().unwrap_or(&instance.mc_version);
    let version_dir = storage.root_dir.join("versions").join(base_id);
    let client_jar = version_dir.join(format!("{base_id}.jar"));
    if !client_jar.exists() {
        if let Some(client_url) = base_profile["downloads"]["client"]["url"].as_str() {
            stream_download_with_progress(
                client_url,
                &client_jar,
                &format!("Downloading MC {base_id}"),
                inst_id,
                tx,
            )?;
        }
    }

    // Also keep a copy in mc-install/versions/<base_id>/<base_id>.jar for Forge/OptiFine compatibility
    let mc_install_client = storage
        .mc_install_dir()
        .join("versions")
        .join(base_id)
        .join(format!("{base_id}.jar"));
    if !mc_install_client.exists() && client_jar.exists() {
        if let Some(p) = mc_install_client.parent() {
            let _ = fs::create_dir_all(p);
        }
        let _ = fs::copy(&client_jar, &mc_install_client);
    }

    // Collect libraries across profiles (avoid duplicates by artifact path)
    let libraries_dir = if instance.loader == ModLoader::Forge {
        storage.mc_install_dir().join("libraries")
    } else {
        storage.root_dir.join("libraries")
    };
    let natives_dir = version_dir.join("natives");
    let mut classpath: Vec<PathBuf> = Vec::new();
    let mut seen_libs: HashSet<String> = HashSet::new();
    let mut lib_downloads: Vec<(String, PathBuf, bool)> = Vec::new();
    let mut native_extracts: Vec<PathBuf> = Vec::new();

    for profile in &profiles {
        let Some(libs) = profile.get("libraries").and_then(|l| l.as_array()) else {
            continue;
        };
        for lib in libs {
            if !rules_allow(lib.get("rules")) {
                continue;
            }
            let lib_name = lib.get("name").and_then(|n| n.as_str()).unwrap_or_default();

            if let Some(artifact) = lib.get("downloads").and_then(|d| d.get("artifact")) {
                if let Some(url) = artifact.get("url").and_then(|u| u.as_str()) {
                    let rel = artifact
                        .get("path")
                        .and_then(|p| p.as_str())
                        .map(str::to_string)
                        .or_else(|| maven_coords_to_path(lib_name))
                        .unwrap_or_else(|| format!("{lib_name}.jar"));
                    let dest = libraries_dir.join(&rel);
                    if !url.is_empty() && !dest.exists() {
                        lib_downloads.push((url.to_string(), dest.clone(), true));
                    }
                    if seen_libs.insert(rel) {
                        classpath.push(dest);
                    }
                }
            } else if let Some(rel) = maven_coords_to_path(lib_name) {
                let base_url = lib
                    .get("url")
                    .and_then(|u| u.as_str())
                    .unwrap_or("https://libraries.minecraft.net/");
                let base_trimmed = base_url.trim_end_matches('/');
                let full_url = format!("{base_trimmed}/{rel}");
                let dest = libraries_dir.join(&rel);
                if !dest.exists() {
                    lib_downloads.push((full_url, dest.clone(), false));
                }
                if seen_libs.insert(rel) {
                    classpath.push(dest);
                }
            }

            if let Some(classifiers) = lib.get("downloads").and_then(|d| d.get("classifiers")) {
                let native_key = format!("natives-{}", current_os_name());
                if let Some(native_art) = classifiers.get(&native_key) {
                    if let (Some(url), Some(rel)) = (
                        native_art.get("url").and_then(|u| u.as_str()),
                        native_art.get("path").and_then(|p| p.as_str()),
                    ) {
                        let native_jar = libraries_dir.join(rel);
                        if !native_jar.exists() {
                            lib_downloads.push((url.to_string(), native_jar.clone(), true));
                        }
                        native_extracts.push(native_jar);
                    }
                }
            }
        }
    }

    if !lib_downloads.is_empty() {
        download_batch_parallel(&lib_downloads, "Downloading Libraries", 12, inst_id, tx)?;
    }
    // Keep only classpath entries that actually exist (optional maven artifacts may 404)
    classpath.retain(|p| p.exists());
    for native_jar in &native_extracts {
        if native_jar.exists() {
            extract_natives(native_jar, &natives_dir)?;
        }
    }

    // For Forge/OptiFine patched jars or standard vanilla client
    let top_profile = profiles.last().unwrap_or(base_profile);
    let top_id = top_profile["id"].as_str().unwrap_or(base_id);
    let top_jar = storage
        .mc_install_dir()
        .join("versions")
        .join(top_id)
        .join(format!("{top_id}.jar"));
    if top_jar.exists() && top_id != base_id {
        classpath.push(top_jar);
    } else {
        classpath.push(client_jar);
    }

    // Assets
    let asset_index_id = base_profile["assetIndex"]["id"]
        .as_str()
        .unwrap_or("legacy");
    let assets_dir = storage.root_dir.join("assets");
    let index_path = assets_dir
        .join("indexes")
        .join(format!("{asset_index_id}.json"));
    if let Some(asset_url) = base_profile["assetIndex"]["url"].as_str() {
        progress("Checking asset index...");
        download_if_missing(asset_url, &index_path)?;
    }

    if let Ok(index_str) = fs::read_to_string(&index_path) {
        if let Ok(val) = serde_json::from_str::<Value>(&index_str) {
            if let Some(objects) = val.get("objects").and_then(|o| o.as_object()) {
                let mut asset_downloads: Vec<(String, PathBuf, bool)> = Vec::new();
                for obj in objects.values() {
                    let Some(hash) = obj.get("hash").and_then(|h| h.as_str()) else {
                        continue;
                    };
                    if hash.len() < 2 {
                        continue;
                    }
                    let prefix = &hash[..2];
                    let obj_path = assets_dir.join("objects").join(prefix).join(hash);
                    if !obj_path.exists() {
                        let url = format!("https://resources.download.minecraft.net/{prefix}/{hash}");
                        asset_downloads.push((url, obj_path, true));
                    }
                }
                if !asset_downloads.is_empty() {
                    download_batch_parallel(
                        &asset_downloads,
                        "Downloading Assets",
                        16,
                        inst_id,
                        tx,
                    )?;
                }
            }
        }
    }

    // Variable replacements
    let cp_sep = if cfg!(target_os = "windows") { ";" } else { ":" };
    let cp_str = classpath
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(cp_sep);
    let game_dir = storage.game_dir(&instance.id);
    let user_type = if account.is_offline { "legacy" } else { "msa" };
    let token = if account.mc_access_token.is_empty() {
        "0"
    } else {
        account.mc_access_token.as_str()
    };

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("${auth_player_name}", account.username.clone());
    vars.insert("${version_name}", top_id.to_string());
    vars.insert("${game_directory}", game_dir.to_string_lossy().to_string());
    vars.insert("${assets_root}", assets_dir.to_string_lossy().to_string());
    vars.insert("${assets_index_name}", asset_index_id.to_string());
    vars.insert("${auth_uuid}", account.uuid.clone());
    vars.insert("${auth_access_token}", token.to_string());
    vars.insert("${user_type}", user_type.to_string());
    vars.insert("${version_type}", "MinePro".to_string());
    vars.insert("${natives_directory}", natives_dir.to_string_lossy().to_string());
    vars.insert("${launcher_name}", "MinePro".to_string());
    vars.insert("${launcher_version}", "0.1.0".to_string());
    vars.insert("${classpath}", cp_str.clone());
    vars.insert("${library_directory}", libraries_dir.to_string_lossy().to_string());
    vars.insert("${classpath_separator}", cp_sep.to_string());
    vars.insert("${user_properties}", "{}".to_string());

    let substitute = |s: &str| -> String {
        let mut out = s.to_string();
        for (k, v) in &vars {
            out = out.replace(k, v);
        }
        out
    };

    let main_class = top_profile["mainClass"]
        .as_str()
        .or_else(|| base_profile["mainClass"].as_str())
        .ok_or_else(|| "Missing mainClass in version profile.".to_string())?;

    let mut jvm_args: Vec<String> = vec![format!("-Xmx{}M", instance.max_memory_mb)];
    for extra in instance.jvm_args.split_whitespace() {
        jvm_args.push(extra.to_string());
    }

    let mut has_cp_arg = false;
    let mut has_natives_arg = false;
    for profile in &profiles {
        if let Some(arr) = profile.pointer("/arguments/jvm").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    let sub = substitute(s);
                    if sub == "-cp" || sub == "-classpath" {
                        has_cp_arg = true;
                    }
                    if sub.starts_with("-Djava.library.path=") {
                        has_natives_arg = true;
                    }
                    jvm_args.push(sub);
                } else if let Some(obj) = item.as_object() {
                    if rules_allow(obj.get("rules")) {
                        if let Some(val) = obj.get("value") {
                            if let Some(s) = val.as_str() {
                                let sub = substitute(s);
                                if sub.starts_with("-Djava.library.path=") {
                                    has_natives_arg = true;
                                }
                                jvm_args.push(sub);
                            } else if let Some(vals) = val.as_array() {
                                for v in vals.iter().filter_map(|x| x.as_str()) {
                                    jvm_args.push(substitute(v));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if !has_natives_arg {
        jvm_args.push(format!("-Djava.library.path={}", natives_dir.display()));
    }
    if !has_cp_arg {
        jvm_args.push("-cp".to_string());
        jvm_args.push(cp_str);
    }

    let mut game_args: Vec<String> = Vec::new();
    let mut found_modern_game_args = false;
    for profile in &profiles {
        if let Some(arr) = profile.pointer("/arguments/game").and_then(|v| v.as_array()) {
            found_modern_game_args = true;
            for item in arr {
                if let Some(s) = item.as_str() {
                    game_args.push(substitute(s));
                } else if let Some(obj) = item.as_object() {
                    if rules_allow(obj.get("rules")) {
                        if let Some(val) = obj.get("value") {
                            if let Some(s) = val.as_str() {
                                game_args.push(substitute(s));
                            } else if let Some(vals) = val.as_array() {
                                for v in vals.iter().filter_map(|x| x.as_str()) {
                                    game_args.push(substitute(v));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if !found_modern_game_args {
        let legacy = top_profile["minecraftArguments"]
            .as_str()
            .or_else(|| base_profile["minecraftArguments"].as_str())
            .unwrap_or(
                "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --assetsDir ${assets_root} --assetIndex ${assets_index_name} --uuid ${auth_uuid} --accessToken ${auth_access_token} --userType ${user_type}",
            );
        for token in legacy.split_whitespace() {
            game_args.push(substitute(token));
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut reg_cmd = Command::new("reg");
        reg_cmd.creation_flags(0x08000000);
        let _ = reg_cmd
            .args([
                "add",
                r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences",
                "/v",
                &java_cmd,
                "/t",
                "REG_SZ",
                "/d",
                "GpuPreference=2;",
                "/f",
            ])
            .output();
    }

    let mut cmd = Command::new(&java_cmd);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000 | 0x00000080); // CREATE_NO_WINDOW | HIGH_PRIORITY_CLASS
    }
    #[cfg(not(target_os = "windows"))]
    apply_no_window(&mut cmd);
    cmd.current_dir(&game_dir);
    cmd.args(&jvm_args);
    cmd.arg(main_class);
    cmd.args(&game_args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    progress("Starting Minecraft...");
    log(&format!("[MinePro] Launching {main_class} as {}", account.username));

    let log_file_path = game_dir.join("logs").join("minepro-latest.log");
    let _ = fs::write(&log_file_path, "");

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start Java process ({java_cmd}): {e}"))?;

    let _ = tx.send(WorkerEvent::InstanceStarted(instance.id.clone(), child.id()));

    if let Some(stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        let lp = log_file_path.clone();
        std::thread::spawn(move || {
            let mut f = OpenOptions::new().create(true).append(true).open(lp).ok();
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(ref mut file) = f {
                    let _ = writeln!(file, "{line}");
                }
                let _ = tx_out.send(WorkerEvent::Log(line));
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let tx_err = tx.clone();
        let lp = log_file_path;
        std::thread::spawn(move || {
            let mut f = OpenOptions::new().create(true).append(true).open(lp).ok();
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let formatted = format!("[ERR] {line}");
                if let Some(ref mut file) = f {
                    let _ = writeln!(file, "{formatted}");
                }
                let _ = tx_err.send(WorkerEvent::Log(formatted));
            }
        });
    }

    let status = child.wait().map_err(|e| format!("Wait failed: {e}"))?;
    log(&format!("[MinePro] Game exited with status: {status}"));
    if status.success() {
        Ok(())
    } else {
        Err(format!("Game exited with non-zero status: {status}"))
    }
}

/// Prevents child console processes (e.g. `java.exe`, `taskkill`) from spawning a blank CMD window on Windows.
pub fn apply_no_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

pub fn kill_process(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        let mut kill_cmd = Command::new("taskkill");
        apply_no_window(&mut kill_cmd);
        let _ = kill_cmd
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    }
}
