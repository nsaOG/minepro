use crate::events::WorkerEvent;
use crate::models::{
    Instance, ModLoader, ModrinthContentType, ModrinthHit, ModrinthSearchResponse, ModrinthVersion,
};
use crate::storage::Storage;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

const MODRINTH_API: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Deserialize)]
struct MrPackIndex {
    name: String,
    #[serde(default)]
    files: Vec<MrPackFile>,
    dependencies: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct MrPackFile {
    path: String,
    downloads: Vec<String>,
    #[serde(default)]
    env: Option<MrPackEnv>,
}

#[derive(Debug, Deserialize)]
struct MrPackEnv {
    client: Option<String>,
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn search_modrinth(
    query: String,
    content_type: ModrinthContentType,
    mc_version_filter: Option<String>,
    loader_filter: Option<ModLoader>,
    offset: u64,
    tx: Sender<WorkerEvent>,
) {
    std::thread::spawn(move || {
        let mut facets: Vec<Vec<String>> = vec![vec![format!(
            "project_type:{}",
            content_type.facet_value()
        )]];
        if let Some(ver) = mc_version_filter {
            if !ver.trim().is_empty() {
                facets.push(vec![format!("versions:{}", ver.trim())]);
            }
        }
        if content_type == ModrinthContentType::Mod {
            if let Some(loader) = loader_filter {
                if let Some(slug) = loader.modrinth_slug() {
                    facets.push(vec![format!("categories:{slug}")]);
                }
            }
        }

        let facets_json = serde_json::to_string(&facets).unwrap_or_else(|_| "[]".to_string());
        let url = format!(
            "{MODRINTH_API}/search?query={}&facets={}&limit=24&offset={offset}",
            url_encode(query.trim()),
            url_encode(&facets_json)
        );

        let res = ureq::get(&url)
            .set("User-Agent", "MinePro/0.1.0")
            .call()
            .map_err(|e| format!("Modrinth search failed: {e}"))
            .and_then(|resp| {
                resp.into_json::<ModrinthSearchResponse>()
                    .map(|r| (r.hits, r.total_hits))
                    .map_err(|e| format!("Modrinth response parse failed: {e}"))
            });

        if let Ok((ref hits, _)) = res {
            for hit in hits {
                if !hit.icon_url.is_empty() {
                    let pid = hit.project_id.clone();
                    let icon_url = hit.icon_url.clone();
                    let tx_icon = tx.clone();
                    std::thread::spawn(move || {
                        if let Ok(resp) = ureq::get(&icon_url).set("User-Agent", "MinePro/0.1.0").call() {
                            let mut bytes = Vec::new();
                            if std::io::Read::read_to_end(&mut resp.into_reader(), &mut bytes).is_ok()
                                && !bytes.is_empty()
                            {
                                let _ = tx_icon.send(WorkerEvent::ModrinthIconLoaded(pid, bytes));
                            }
                        }
                    });
                }
            }
        }

        let _ = tx.send(WorkerEvent::ModrinthSearchLoaded(res));
    });
}

pub fn fetch_project_versions(project_id: String, tx: Sender<WorkerEvent>) {
    std::thread::spawn(move || {
        let url = format!("{MODRINTH_API}/project/{project_id}/version");
        let res = ureq::get(&url)
            .set("User-Agent", "MinePro/0.1.0")
            .call()
            .map_err(|e| format!("Failed fetching versions: {e}"))
            .and_then(|resp| {
                resp.into_json::<Vec<ModrinthVersion>>()
                    .map_err(|e| format!("Failed parsing Modrinth versions: {e}"))
            });
        let _ = tx.send(WorkerEvent::ModrinthVersionsLoaded {
            project_id,
            result: res,
        });
    });
}

#[allow(clippy::too_many_arguments)]
pub fn install_modrinth_version(
    hit: ModrinthHit,
    content_type: ModrinthContentType,
    chosen: ModrinthVersion,
    custom_name: Option<String>,
    target_instance: Option<Instance>,
    storage: Storage,
    default_mem_mb: u32,
    tx: Sender<WorkerEvent>,
) {
    std::thread::spawn(move || {
        let res = run_install_chosen_version(
            &hit,
            content_type,
            &chosen,
            custom_name,
            target_instance.as_ref(),
            &storage,
            default_mem_mb,
            &tx,
        );
        match res {
            Ok((opt_inst, msg)) => {
                let _ = tx.send(WorkerEvent::ModrinthInstallFinished(Ok(opt_inst), msg));
            }
            Err(e) => {
                let _ = tx.send(WorkerEvent::ModrinthInstallFinished(Err(e.clone()), e));
            }
        }
    });
}

pub fn import_local_mrpack(
    mrpack_path: PathBuf,
    storage: Storage,
    default_mem_mb: u32,
    tx: Sender<WorkerEvent>,
) {
    std::thread::spawn(move || {
        let res = install_mrpack_file(&mrpack_path, None, &storage, default_mem_mb, &tx);
        match res {
            Ok(inst) => {
                let msg = format!("Imported modpack '{}'!", inst.name);
                let _ = tx.send(WorkerEvent::ModrinthInstallFinished(Ok(Some(inst)), msg));
            }
            Err(e) => {
                let _ = tx.send(WorkerEvent::ModrinthInstallFinished(Err(e.clone()), e));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn run_install_chosen_version(
    hit: &ModrinthHit,
    content_type: ModrinthContentType,
    chosen: &ModrinthVersion,
    custom_name: Option<String>,
    target_instance: Option<&Instance>,
    storage: &Storage,
    default_mem_mb: u32,
    tx: &Sender<WorkerEvent>,
) -> Result<(Option<Instance>, String), String> {
    let file = chosen
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| chosen.files.first())
        .ok_or_else(|| "No downloadable file in selected Modrinth version.".to_string())?;

    if content_type == ModrinthContentType::Modpack {
        let tmp_path = storage.root_dir.join(format!("{}.mrpack", hit.slug));
        crate::minecraft::stream_download_with_progress(
            &file.url,
            &tmp_path,
            &format!("Downloading {}", hit.title),
            None,
            tx,
        )?;
        let fallback_name = custom_name
            .filter(|s| !s.trim().is_empty())
            .or_else(|| Some(hit.title.clone()));
        let inst = install_mrpack_file(&tmp_path, fallback_name, storage, default_mem_mb, tx)?;
        let _ = fs::remove_file(&tmp_path);
        let msg = format!("Installed modpack '{}' ({})!", inst.name, inst.mc_version);
        return Ok((Some(inst), msg));
    }

    let inst = target_instance.ok_or_else(|| {
        "Select a target instance before installing mods, resource packs, or shaders.".to_string()
    })?;
    storage
        .ensure_instance_dirs(&inst.id)
        .map_err(|e| e.to_string())?;

    let subfolder = match content_type {
        ModrinthContentType::Mod => "mods",
        ModrinthContentType::ResourcePack => "resourcepacks",
        ModrinthContentType::Shader => "shaderpacks",
        ModrinthContentType::Modpack => unreachable!(),
    };

    let dest = storage.game_dir(&inst.id).join(subfolder).join(&file.filename);
    crate::minecraft::stream_download_with_progress(
        &file.url,
        &dest,
        &format!("Downloading {}", file.filename),
        Some(&inst.id),
        tx,
    )?;
    let _ = tx.send(WorkerEvent::Log(format!(
        "[MinePro] Installed {} ({}) -> {}",
        hit.title,
        chosen.version_number,
        dest.display()
    )));
    Ok((
        None,
        format!(
            "Installed '{}' ({}) into '{}' ({subfolder}/).",
            hit.title, chosen.version_number, inst.name
        ),
    ))
}

fn install_mrpack_file(
    mrpack_path: &Path,
    fallback_name: Option<String>,
    storage: &Storage,
    default_mem_mb: u32,
    tx: &Sender<WorkerEvent>,
) -> Result<Instance, String> {
    let file = File::open(mrpack_path).map_err(|e| format!("Open modpack failed: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid .mrpack archive: {e}"))?;

    let index_json = {
        let mut idx_entry = archive
            .by_name("modrinth.index.json")
            .map_err(|_| "Archive does not contain modrinth.index.json.".to_string())?;
        let mut buf = String::new();
        std::io::Read::read_to_string(&mut idx_entry, &mut buf).map_err(|e| e.to_string())?;
        buf
    };

    let index: MrPackIndex =
        serde_json::from_str(&index_json).map_err(|e| format!("Invalid modrinth.index.json: {e}"))?;

    let mc_version = index
        .dependencies
        .get("minecraft")
        .cloned()
        .ok_or_else(|| "Modpack missing minecraft dependency.".to_string())?;

    let (loader, loader_version) = if let Some(v) = index.dependencies.get("fabric-loader") {
        (ModLoader::Fabric, v.clone())
    } else if let Some(v) = index.dependencies.get("quilt-loader") {
        (ModLoader::Quilt, v.clone())
    } else if let Some(v) = index.dependencies.get("forge") {
        (ModLoader::Forge, v.clone())
    } else {
        (ModLoader::Vanilla, String::new())
    };

    let name = if index.name.trim().is_empty() {
        fallback_name.unwrap_or_else(|| format!("Modpack {mc_version}"))
    } else {
        index.name.clone()
    };

    let mut inst = Instance::new(name, mc_version, loader, default_mem_mb.max(3072));
    inst.loader_version = loader_version;
    storage
        .ensure_instance_dirs(&inst.id)
        .map_err(|e| e.to_string())?;
    let game_dir = storage.game_dir(&inst.id);

    let mut pack_downloads: Vec<(String, PathBuf, bool)> = Vec::new();
    for entry in &index.files {
        if let Some(env) = &entry.env {
            if env.client.as_deref() == Some("unsupported") {
                continue;
            }
        }
        let clean_rel = entry.path.replace('\\', "/");
        if clean_rel.starts_with('/') || clean_rel.contains("..") {
            continue;
        }
        let Some(dl_url) = entry.downloads.first() else {
            continue;
        };
        pack_downloads.push((dl_url.clone(), game_dir.join(&clean_rel), true));
    }
    if !pack_downloads.is_empty() {
        crate::minecraft::download_batch_parallel(
            &pack_downloads,
            &format!("Installing {}", inst.name),
            8,
            Some(&inst.id),
            tx,
        )?;
    }

    // Extract overrides/ and client-overrides/
    let _ = tx.send(WorkerEvent::DownloadProgress {
        instance_id: Some(inst.id.clone()),
        stage: "Extracting modpack overrides...".to_string(),
        fraction: Some(0.95),
        detail: "95%".to_string(),
    });
    for i in 0..archive.len() {
        let mut zf = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = zf.name().replace('\\', "/");
        let rel = if let Some(r) = name.strip_prefix("overrides/") {
            r
        } else if let Some(r) = name.strip_prefix("client-overrides/") {
            r
        } else {
            continue;
        };
        if rel.is_empty() || rel.contains("..") {
            continue;
        }
        let out_path = game_dir.join(rel);
        if zf.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut zf, &mut out).map_err(|e| e.to_string())?;
        }
    }

    let _ = tx.send(WorkerEvent::Log(format!(
        "[MinePro] Imported modpack '{}' ({} {} / {})",
        inst.name,
        inst.mc_version,
        inst.loader.label(),
        inst.loader_version
    )));
    Ok(inst)
}
