use crate::models::{
    AccountProfile, Instance, ModLoader, ModrinthHit, ModrinthVersion, VersionManifest,
};

#[derive(Debug)]
pub enum WorkerEvent {
    ManifestLoaded(Result<VersionManifest, String>),
    LoaderVersionsLoaded {
        mc_version: String,
        loader: ModLoader,
        result: Result<Vec<String>, String>,
    },
    ModrinthSearchLoaded(Result<(Vec<ModrinthHit>, u64), String>),
    ModrinthVersionsLoaded {
        project_id: String,
        result: Result<Vec<ModrinthVersion>, String>,
    },
    ModrinthIconLoaded(String, Vec<u8>),
    PlayerSkinLoaded(String, Vec<u8>),
    ModrinthInstallFinished(Result<Option<Instance>, String>, String),
    MsaDeviceCode {
        user_code: String,
        verification_uri: String,
    },
    MsaLoginFinished(Result<AccountProfile, String>),
    JavaDownloadFinished(Result<String, String>),
    Log(String),
    LaunchProgress(String),
    DownloadProgress {
        instance_id: Option<String>,
        stage: String,
        fraction: Option<f32>,
        detail: String,
    },
    ResolvedLoaderVersion {
        instance_id: String,
        loader_version: String,
    },
    InstanceStarted(String, u32),
    InstanceFinished(String, Result<(), String>),
    StartupProgress(f32, String),
    StartupFinished,
}
