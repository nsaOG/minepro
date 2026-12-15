use crate::auth;
use crate::events::WorkerEvent;
use crate::java_mgr;
use crate::minecraft;
use crate::modloaders;
use crate::models::{
    AccountProfile, Instance, LauncherConfig, ModLoader, ModrinthContentType, ModrinthHit,
    ModrinthVersion, VersionManifest,
};
use crate::modrinth;
use crate::storage::{open_folder_in_explorer, Storage};
use crate::theme::{
    self, lerp_color, BLUE_ACCENT, BORDER_SUBTLE, CARD_BG, CARD_HOVER_BG, DANGER, EMERALD,
    EMERALD_HOVER, EMERALD_TEXT, ORANGE_ACCENT, PURPLE_ACCENT, SIDEBAR_BG, SURFACE_BG,
    TEXT_MUTED, TEXT_PRIMARY, TITLEBAR_BG,
};
use eframe::egui::{
    self, Color32, ColorImage, Id, Pos2, RichText, Rounding, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2, ViewportCommand,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum NavTab {
    Home,
    Manage,
    Discover,
    Accounts,
    Console,
    Toolbox,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManageSubTab {
    Mods,
    Shaders,
    ResourcePacks,
    Servers,
    Worlds,
}

impl ManageSubTab {
    const ALL: [ManageSubTab; 5] = [
        ManageSubTab::Mods,
        ManageSubTab::Shaders,
        ManageSubTab::ResourcePacks,
        ManageSubTab::Servers,
        ManageSubTab::Worlds,
    ];

    fn label(self) -> &'static str {
        match self {
            ManageSubTab::Mods => "Mods",
            ManageSubTab::Shaders => "Shaders",
            ManageSubTab::ResourcePacks => "Resource Packs",
            ManageSubTab::Servers => "Servers",
            ManageSubTab::Worlds => "Worlds",
        }
    }

    fn folder_name(self) -> &'static str {
        match self {
            ManageSubTab::Mods => "mods",
            ManageSubTab::Shaders => "shaderpacks",
            ManageSubTab::ResourcePacks => "resourcepacks",
            ManageSubTab::Servers => "saves",
            ManageSubTab::Worlds => "saves",
        }
    }
}

#[derive(Debug, Clone)]
struct ActiveDownload {
    instance_id: Option<String>,
    stage: String,
    fraction: Option<f32>,
    detail: String,
}

#[derive(Debug, Clone)]
struct ModrinthInstallModal {
    hit: ModrinthHit,
    content_type: ModrinthContentType,
    versions: Option<Result<Vec<ModrinthVersion>, String>>,
    selected_idx: usize,
    custom_name: String,
    compatible_only: bool,
    open_time: f64,
}

pub struct MineProApp {
    storage: Storage,
    config: LauncherConfig,
    instances: Vec<Instance>,
    manifest: Option<VersionManifest>,
    manifest_error: Option<String>,
    loading_manifest: bool,
    logo_texture: Option<TextureHandle>,
    home_bg_texture: Option<TextureHandle>,
    home_bg_blur_texture: Option<TextureHandle>,
    home_title_texture: Option<TextureHandle>,
    custom_bg_texture: Option<TextureHandle>,

    active_tab: NavTab,
    tab_transition_start: f64,
    smooth_cursor: Option<Pos2>,
    search_query: String,
    loader_filter: Option<ModLoader>,
    selected_instance_id: Option<String>,
    running_pids: HashMap<String, Option<u32>>,
    active_download: Option<ActiveDownload>,
    mods_count_cache: HashMap<String, usize>,
    status_banner: Option<String>,
    logs: Vec<String>,
    log_filter: String,

    // Discover (Modrinth) state
    modrinth_type: ModrinthContentType,
    modrinth_query: String,
    modrinth_hits: Vec<ModrinthHit>,
    modrinth_icons: HashMap<String, TextureHandle>,
    player_skins: HashMap<String, TextureHandle>,
    skin_fetching: HashSet<String>,
    modrinth_loading: bool,
    modrinth_error: Option<String>,
    modrinth_filter_by_instance: bool,
    modrinth_target_instance_id: Option<String>,
    modrinth_loaded_once: bool,
    modrinth_page: u64,
    modrinth_total_hits: u64,
    modrinth_install_modal: Option<ModrinthInstallModal>,
    manage_sub_tab: ManageSubTab,

    // Accounts state
    new_offline_username: String,
    offline_error: Option<String>,
    show_msa_modal: bool,
    msa_modal_open_time: f64,
    msa_device_code: Option<(String, String)>,
    msa_logging_in: bool,
    msa_cancel: Arc<AtomicBool>,

    // Java list cache
    detected_javas: Vec<(String, u32)>,

    // New Instance modal
    show_new_modal: bool,
    new_modal_open_time: f64,
    new_name: String,
    new_version: String,
    new_loader: ModLoader,
    new_loader_version: String,
    new_memory_mb: u32,
    show_snapshots: bool,

    // Edit Instance modal
    editing_instance_idx: Option<usize>,
    edit_modal_open_time: f64,

    // Theme modal
    show_theme_modal: bool,
    theme_modal_open_time: f64,

    // Official MinePro modpack on Home screen
    official_pack_versions: Option<Result<Vec<ModrinthVersion>, String>>,
    official_pack_selected_idx: usize,
    home_mode_official: bool,
    curtain_open_time: Option<f64>,

    // Startup verification
    startup_ready: bool,
    startup_progress: f32,
    startup_status: String,

    // Cached Fabric/Quilt/Forge versions keyed by (mc_version, loader)
    loader_versions_cache: HashMap<(String, ModLoader), Result<Vec<String>, String>>,
    loader_versions_loading: HashSet<(String, ModLoader)>,

    tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
}

fn load_home_bg_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/home_bg.jpg");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
    Some(ctx.load_texture("minepro_home_bg", color_img, TextureOptions::LINEAR))
}

fn load_home_bg_blur_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/home_bg.jpg");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let blurred = image::imageops::blur(&img, 18.0);
    let (w, h) = blurred.dimensions();
    let color_img =
        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &blurred.into_raw());
    Some(ctx.load_texture("minepro_home_bg_blur", color_img, TextureOptions::LINEAR))
}

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/minepro.ico");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
    Some(ctx.load_texture("minepro_logo", color_img, TextureOptions::LINEAR))
}

fn load_home_title_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../assets/home_title.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
    Some(ctx.load_texture("minepro_home_title", color_img, TextureOptions::LINEAR))
}

fn loader_badge_color(loader: ModLoader) -> Color32 {
    match loader {
        ModLoader::Vanilla => BLUE_ACCENT,
        ModLoader::Fabric => EMERALD,
        ModLoader::Quilt => PURPLE_ACCENT,
        ModLoader::Forge => ORANGE_ACCENT,
    }
}

fn loader_monogram(loader: ModLoader) -> &'static str {
    match loader {
        ModLoader::Vanilla => "MC",
        ModLoader::Fabric => "F",
        ModLoader::Quilt => "Q",
        ModLoader::Forge => "FG",
    }
}

fn draw_progress_bar(
    ui: &mut egui::Ui,
    fraction: Option<f32>,
    accent: Color32,
    width: f32,
    height: f32,
    time_sec: f64,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    let radius = height * 0.5;
    painter.rect_filled(rect, Rounding::same(radius), Color32::from_rgb(0x0d, 0x10, 0x16));
    painter.rect_stroke(
        rect,
        Rounding::same(radius),
        ui.ctx().style().visuals.window_stroke,
    );
    let inner = rect.shrink(1.0);
    match fraction {
        Some(f) => {
            let clamped = f.clamp(0.0, 1.0);
            if clamped > 0.01 {
                let fill_w = (inner.width() * clamped).max(height);
                let fill_rect =
                    egui::Rect::from_min_size(inner.min, Vec2::new(fill_w.min(inner.width()), inner.height()));
                painter.rect_filled(fill_rect, Rounding::same(radius), accent);
                // Top specular highlight for glassy glow
                let gloss = egui::Rect::from_min_size(
                    fill_rect.min,
                    Vec2::new(fill_rect.width(), (fill_rect.height() * 0.45).max(1.5)),
                );
                painter.rect_filled(
                    gloss,
                    Rounding::same(radius * 0.5),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 55),
                );
            }
        }
        None => {
            let span = (inner.width() * 0.28).max(24.0);
            let t = ((time_sec * 1.15) % 1.0) as f32;
            let travel = inner.width() - span;
            let x = inner.left() + travel * t;
            let pulse_rect =
                egui::Rect::from_min_size(Pos2::new(x, inner.top()), Vec2::new(span, inner.height()));
            painter.rect_filled(pulse_rect, Rounding::same(radius), accent);
        }
    }
}

fn styled_text_input(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    let mut inner_resp = None;
    egui::Frame::none()
        .fill(ui.ctx().style().visuals.widgets.inactive.bg_fill)
        .rounding(Rounding::same(8.0))
        .stroke(ui.ctx().style().visuals.window_stroke)
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .show(ui, |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .frame(false)
                    .desired_width((width - 22.0).max(80.0)),
            );
            inner_resp = Some(r);
        });
    inner_resp.expect("inner_resp")
}

fn render_memory_selector(ui: &mut egui::Ui, id_salt: &str, memory_mb: &mut u32) -> bool {
    let mut changed = false;
    let accent = ui.ctx().style().visuals.hyperlink_color;
    let gb = *memory_mb as f32 / 1024.0;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Memory Allocation").size(13.0).strong());
        ui.add_space(6.0);
        pill_badge(ui, &format!("{memory_mb} MB ({gb:.1} GB)"), accent);
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for gb_preset in [2u32, 4, 6, 8, 12] {
            let mb = gb_preset * 1024;
            let selected = *memory_mb == mb;
            let (fill, txt, stroke) = if selected {
                (
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36),
                    accent,
                    Stroke::new(1.0_f32, accent),
                )
            } else {
                (CARD_BG, TEXT_MUTED, ui.ctx().style().visuals.window_stroke)
            };
            let btn = egui::Button::new(RichText::new(format!("{gb_preset} GB")).size(11.5).color(txt).strong())
                .fill(fill)
                .stroke(stroke)
                .rounding(Rounding::same(7.0))
                .min_size(Vec2::new(48.0, 26.0));
            if ui.add(btn).clicked() {
                *memory_mb = mb;
                changed = true;
            }
        }
    });
    ui.add_space(4.0);
    ui.push_id(id_salt, |ui| {
        changed |= ui
            .add(
                egui::Slider::new(memory_mb, 512..=16384)
                    .step_by(256.0)
                    .show_value(false),
            )
            .changed();
    });
    changed
}

fn compact_action_button(
    ui: &mut egui::Ui,
    label: &str,
    text_color: Color32,
) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).size(11.5).color(text_color))
        .fill(Color32::from_rgba_unmultiplied(0x1f, 0x25, 0x30, 220))
        .stroke(ui.ctx().style().visuals.window_stroke)
        .rounding(Rounding::same(7.0))
        .min_size(Vec2::new(0.0, 26.0));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn pill_badge(ui: &mut egui::Ui, text: &str, accent: Color32) {
    let bg = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28);
    let border = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 95);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(accent).size(11.0).strong());
        });
}

fn format_downloads(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        format!("{count}")
    }
}

fn sanitize_ascii_preview(text: &str, max_chars: usize) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() > max_chars {
        let mut s: String = trimmed.chars().take(max_chars.saturating_sub(3)).collect();
        s.push_str("...");
        s
    } else if trimmed.is_empty() {
        "Modrinth project".to_string()
    } else {
        trimmed.to_string()
    }
}

impl MineProApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_minepro_theme(&cc.egui_ctx);
        let logo_texture = load_logo_texture(&cc.egui_ctx);
        let home_bg_texture = load_home_bg_texture(&cc.egui_ctx);
        let home_bg_blur_texture = load_home_bg_blur_texture(&cc.egui_ctx);
        let home_title_texture = load_home_title_texture(&cc.egui_ctx);

        let storage = Storage::new();
        let mut config = storage.load_config();
        let custom_bg_texture = if !config.custom_bg_path.is_empty() {
            Self::load_texture_from_path(&cc.egui_ctx, "minepro_custom_bg", &config.custom_bg_path)
        } else {
            None
        };
        let detected_javas = java_mgr::detect_all_javas(&storage);
        if config.default_java_path.is_empty() {
            if let Some((path, _)) = detected_javas.first() {
                config.default_java_path = path.clone();
                storage.save_config(&config);
            }
        }
        let mut instances = storage.load_instances();
        let before_len = instances.len();
        instances.retain(|inst| storage.instance_dir(&inst.id).exists());
        if instances.len() != before_len {
            storage.save_instances(&instances);
        }
        let mods_count_cache = Self::scan_mods_counts(&storage, &instances);
        let first_inst_id = instances.first().map(|i| i.id.clone());
        let (tx, rx) = channel();

        minecraft::fetch_manifest(tx.clone());
        modrinth::fetch_project_versions("minepro".to_string(), tx.clone());
        Self::start_startup_verification(tx.clone(), storage.root_dir.clone());

        let running_pids = Self::load_live_running_pids(&storage.root_dir);
        Self {
            storage,
            config,
            instances,
            manifest: None,
            manifest_error: None,
            loading_manifest: true,
            logo_texture,
            home_bg_texture,
            home_bg_blur_texture,
            home_title_texture,
            custom_bg_texture,
            active_tab: NavTab::Home,
            tab_transition_start: 0.0,
            smooth_cursor: None,
            search_query: String::new(),
            loader_filter: None,
            selected_instance_id: first_inst_id.clone(),
            running_pids,
            active_download: None,
            mods_count_cache,
            status_banner: Some("Fetching Mojang version list...".to_string()),
            logs: vec!["[MinePro] Launcher ready.".to_string()],
            log_filter: String::new(),
            modrinth_type: ModrinthContentType::Modpack,
            modrinth_query: String::new(),
            modrinth_hits: Vec::new(),
            modrinth_icons: HashMap::new(),
            player_skins: HashMap::new(),
            skin_fetching: HashSet::new(),
            modrinth_loading: false,
            modrinth_error: None,
            modrinth_filter_by_instance: true,
            modrinth_target_instance_id: first_inst_id,
            modrinth_loaded_once: false,
            modrinth_page: 0,
            modrinth_total_hits: 0,
            modrinth_install_modal: None,
            manage_sub_tab: ManageSubTab::Mods,
            new_offline_username: String::new(),
            offline_error: None,
            show_msa_modal: false,
            msa_modal_open_time: 0.0,
            msa_device_code: None,
            msa_logging_in: false,
            msa_cancel: Arc::new(AtomicBool::new(false)),
            detected_javas,
            show_new_modal: false,
            new_modal_open_time: 0.0,
            new_name: String::new(),
            new_version: "1.21.4".to_string(),
            new_loader: ModLoader::Vanilla,
            new_loader_version: String::new(),
            new_memory_mb: 2048,
            show_snapshots: false,
            editing_instance_idx: None,
            edit_modal_open_time: 0.0,
            show_theme_modal: false,
            theme_modal_open_time: 0.0,
            official_pack_versions: None,
            official_pack_selected_idx: 0,
            home_mode_official: false,
            curtain_open_time: None,
            startup_ready: false,
            startup_progress: 0.1,
            startup_status: "Verifying launcher files...".to_string(),
            loader_versions_cache: HashMap::new(),
            loader_versions_loading: HashSet::new(),
            tx,
            rx,
        }
    }

    fn scan_mods_counts(storage: &Storage, instances: &[Instance]) -> HashMap<String, usize> {
        let mut map = HashMap::new();
        for inst in instances {
            let count = fs::read_dir(storage.game_dir(&inst.id).join("mods"))
                .ok()
                .map(|entries| {
                    entries
                        .flatten()
                        .filter(|e| {
                            e.path()
                                .extension()
                                .and_then(|ext| ext.to_str())
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
                        })
                        .count()
                })
                .unwrap_or(0);
            map.insert(inst.id.clone(), count);
        }
        map
    }

    fn refresh_mods_counts(&mut self) {
        self.mods_count_cache = Self::scan_mods_counts(&self.storage, &self.instances);
    }

    fn switch_tab(&mut self, ctx: &egui::Context, tab: NavTab) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.tab_transition_start = ctx.input(|i| i.time);
            if tab == NavTab::Home {
                self.refresh_mods_counts();
            }
        }
    }

    fn open_new_modal(&mut self, ctx: &egui::Context) {
        self.new_name.clear();
        self.new_loader_version.clear();
        self.new_memory_mb = self.config.default_memory_mb;
        self.show_new_modal = true;
        self.new_modal_open_time = ctx.input(|i| i.time);
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::ManifestLoaded(Ok(manifest)) => {
                    if self.new_version.is_empty() || self.new_version == "1.21.4" {
                        self.new_version = manifest.latest.release.clone();
                    }
                    self.manifest = Some(manifest);
                    self.loading_manifest = false;
                    self.manifest_error = None;
                    self.status_banner = None;
                }
                WorkerEvent::ManifestLoaded(Err(err)) => {
                    self.loading_manifest = false;
                    self.manifest_error = Some(err.clone());
                    self.status_banner =
                        Some("Offline mode: could not fetch Mojang version list.".to_string());
                    self.logs.push(format!("[MinePro] {err}"));
                }
                WorkerEvent::ModrinthSearchLoaded(Ok((hits, total_hits))) => {
                    self.modrinth_hits = hits;
                    self.modrinth_total_hits = total_hits;
                    self.modrinth_loading = false;
                    self.modrinth_error = None;
                }
                WorkerEvent::ModrinthSearchLoaded(Err(err)) => {
                    self.modrinth_loading = false;
                    self.modrinth_error = Some(err.clone());
                    self.logs.push(format!("[MinePro] {err}"));
                }
                WorkerEvent::ModrinthVersionsLoaded { project_id, result } => {
                    if project_id == "minepro" {
                        self.official_pack_versions = Some(result.clone());
                    }
                    if let Some(ref mut modal) = self.modrinth_install_modal {
                        if modal.hit.project_id == project_id {
                            let mut default_idx = 0usize;
                            if let Ok(ref vers) = result {
                                if modal.content_type != ModrinthContentType::Modpack {
                                    if let Some(inst) = self.instances.iter().find(|i| {
                                        Some(i.id.as_str())
                                            == self.modrinth_target_instance_id.as_deref()
                                    }) {
                                        if let Some(pos) = vers.iter().position(|v| {
                                            let mc_ok = v
                                                .game_versions
                                                .iter()
                                                .any(|g| g == &inst.mc_version);
                                            let loader_ok = modal.content_type
                                                != ModrinthContentType::Mod
                                                || inst
                                                    .loader
                                                    .modrinth_slug()
                                                    .is_none_or(|slug| {
                                                        v.loaders.iter().any(|l| l == slug)
                                                        });
                                            mc_ok && loader_ok
                                        }) {
                                            default_idx = pos;
                                        }
                                    }
                                }
                            }
                            modal.selected_idx = default_idx;
                            modal.versions = Some(result);
                        }
                    }
                }
                WorkerEvent::ModrinthIconLoaded(project_id, bytes) => {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        let cimg = ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba.into_raw(),
                        );
                        let tex = ctx.load_texture(
                            format!("mr_icon_{project_id}"),
                            cimg,
                            TextureOptions::LINEAR,
                        );
                        self.modrinth_icons.insert(project_id, tex);
                    }
                }
                WorkerEvent::PlayerSkinLoaded(username, bytes) => {
                    self.skin_fetching.remove(&username);
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        let cimg = ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba.into_raw(),
                        );
                        let tex = ctx.load_texture(
                            format!("skin_{username}"),
                            cimg,
                            TextureOptions::LINEAR,
                        );
                        self.player_skins.insert(username, tex);
                    }
                }
                WorkerEvent::ModrinthInstallFinished(res, msg) => {
                    self.active_download = None;
                    match res {
                        Ok(Some(new_inst)) => {
                            self.selected_instance_id = Some(new_inst.id.clone());
                            self.modrinth_target_instance_id = Some(new_inst.id.clone());
                            self.instances.push(new_inst);
                            self.storage.save_instances(&self.instances);
                            self.refresh_mods_counts();
                            self.switch_tab(ctx, NavTab::Home);
                        }
                        Ok(None) => {
                            self.refresh_mods_counts();
                        }
                        Err(ref err) => {
                            self.logs.push(format!("[MinePro] Install error: {err}"));
                        }
                    }
                    self.status_banner = Some(msg);
                }
                WorkerEvent::MsaDeviceCode {
                    user_code,
                    verification_uri,
                } => {
                    self.msa_device_code = Some((user_code, verification_uri));
                }
                WorkerEvent::MsaLoginFinished(res) => {
                    self.msa_logging_in = false;
                    self.msa_device_code = None;
                    self.show_msa_modal = false;
                    match res {
                        Ok(acct) => {
                            self.status_banner = Some(format!("Signed in as {}!", acct.username));
                            self.logs.push(format!(
                                "[MinePro] Microsoft login succeeded: {}",
                                acct.username
                            ));
                            self.config.active_account_id = Some(acct.id.clone());
                            self.config
                                .accounts
                                .retain(|a| a.uuid != acct.uuid || a.is_offline);
                            self.config.accounts.push(acct);
                            self.storage.save_config(&self.config);
                        }
                        Err(err) => {
                            self.status_banner = Some(format!("Login failed: {err}"));
                            self.logs
                                .push(format!("[MinePro] Microsoft login failed: {err}"));
                        }
                    }
                }
                WorkerEvent::JavaDownloadFinished(res) => {
                    self.active_download = None;
                    self.detected_javas = java_mgr::detect_all_javas(&self.storage);
                    match res {
                        Ok(path) => {
                            self.status_banner =
                                Some(format!("Java installed & verified: {path}"));
                        }
                        Err(err) => {
                            self.status_banner = Some(format!("Java download error: {err}"));
                            self.logs.push(format!("[MinePro] Java error: {err}"));
                        }
                    }
                }
                WorkerEvent::Log(line) => {
                    self.logs.push(line);
                    if self.logs.len() > 3000 {
                        let excess = self.logs.len() - 3000;
                        self.logs.drain(0..excess);
                    }
                }
                WorkerEvent::LaunchProgress(msg) => {
                    self.status_banner = Some(msg);
                }
                WorkerEvent::DownloadProgress {
                    instance_id,
                    stage,
                    fraction,
                    detail,
                } => {
                    self.status_banner = Some(format!("{stage} — {detail}"));
                    self.active_download = Some(ActiveDownload {
                        instance_id,
                        stage,
                        fraction,
                        detail,
                    });
                    ctx.request_repaint();
                }
                WorkerEvent::ResolvedLoaderVersion {
                    instance_id,
                    loader_version,
                } => {
                    if let Some(inst) = self.instances.iter_mut().find(|i| i.id == instance_id) {
                        if inst.loader_version.trim().is_empty() && !loader_version.trim().is_empty()
                        {
                            inst.loader_version = loader_version;
                            self.storage.save_instances(&self.instances);
                        }
                    }
                }
                WorkerEvent::InstanceStarted(id, pid) => {
                    self.active_download = None;
                    self.running_pids.insert(id, Some(pid));
                    Self::save_running_pids(&self.storage.root_dir, &self.running_pids);
                    self.status_banner = Some("Minecraft is running!".to_string());
                }
                WorkerEvent::InstanceFinished(id, res) => {
                    self.active_download = None;
                    self.running_pids.remove(&id);
                    Self::save_running_pids(&self.storage.root_dir, &self.running_pids);
                    self.detected_javas = java_mgr::detect_all_javas(&self.storage);
                    self.refresh_mods_counts();
                    match res {
                        Ok(()) => self.status_banner = Some("Game session finished.".to_string()),
                        Err(e) => {
                            self.status_banner = Some(format!("Launch error: {e}"));
                            self.logs.push(format!("[MinePro] Error: {e}"));
                        }
                    }
                }
                WorkerEvent::StartupProgress(p, msg) => {
                    self.startup_progress = p;
                    self.startup_status = msg;
                }
                WorkerEvent::StartupFinished => {
                    self.startup_progress = 1.0;
                    self.startup_ready = true;
                }
                WorkerEvent::LoaderVersionsLoaded {
                    mc_version,
                    loader,
                    result,
                } => {
                    let key = (mc_version, loader);
                    self.loader_versions_loading.remove(&key);
                    self.loader_versions_cache.insert(key, result);
                }
            }
        }
    }

    fn ensure_loader_versions(&mut self, mc_version: &str, loader: ModLoader, force: bool) {
        if loader == ModLoader::Vanilla {
            return;
        }
        let mc = mc_version.trim();
        if mc.is_empty() {
            return;
        }
        let key = (mc.to_string(), loader);
        if self.loader_versions_loading.contains(&key) {
            return;
        }
        if !force && self.loader_versions_cache.contains_key(&key) {
            return;
        }
        self.loader_versions_loading.insert(key.clone());
        modloaders::fetch_loader_versions_async(mc.to_string(), loader, self.tx.clone());
    }

    /// Renders a selectable Fabric/Quilt/Forge version dropdown for a given Minecraft version.
    /// Returns `(selection_changed, refresh_clicked)`.
    #[allow(clippy::too_many_arguments)]
    fn render_loader_version_picker(
        cache: &HashMap<(String, ModLoader), Result<Vec<String>, String>>,
        loading: &HashSet<(String, ModLoader)>,
        ui: &mut egui::Ui,
        id_salt: &str,
        mc_version: &str,
        loader: ModLoader,
        loader_version: &mut String,
        width: f32,
    ) -> (bool, bool) {
        if loader == ModLoader::Vanilla {
            return (false, false);
        }
        let mut changed = false;
        let mut refresh = false;
        let key = (mc_version.trim().to_string(), loader);
        let is_loading = loading.contains(&key);
        let cached = cache.get(&key);

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} Version", loader.label()))
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
            if is_loading {
                ui.spinner();
                ui.label(
                    RichText::new("Fetching versions...")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            } else if ui.small_button("Refresh").clicked() {
                refresh = true;
            }
        });

        let selected_display = if loader_version.trim().is_empty() {
            match cached {
                Some(Ok(list)) if !list.is_empty() => format!("Auto (latest: {})", list[0]),
                _ => "Auto (latest)".to_string(),
            }
        } else {
            loader_version.clone()
        };

        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(selected_display)
            .width(width)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_value(loader_version, String::new(), "Auto (latest)")
                    .changed()
                {
                    changed = true;
                }
                match cached {
                    Some(Ok(versions)) if !versions.is_empty() => {
                        for ver in versions.iter().take(120) {
                            if ui
                                .selectable_value(loader_version, ver.clone(), ver)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    }
                    Some(Ok(_)) => {
                        ui.label(
                            RichText::new(format!(
                                "No {} builds found for MC {}",
                                loader.label(),
                                mc_version
                            ))
                            .size(11.5)
                            .color(ORANGE_ACCENT),
                        );
                    }
                    Some(Err(err)) => {
                        ui.label(RichText::new(err).size(11.5).color(ORANGE_ACCENT));
                    }
                    None => {
                        ui.label(
                            RichText::new("Loading versions...")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    }
                }
            });

        if let Some(Ok(versions)) = cached {
            if versions.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "No {} release available for Minecraft {}",
                        loader.label(),
                        mc_version
                    ))
                    .size(11.0)
                    .color(ORANGE_ACCENT),
                );
            }
        } else if let Some(Err(err)) = cached {
            ui.label(RichText::new(err).size(11.0).color(ORANGE_ACCENT));
        }

        (changed, refresh)
    }

    fn primary_button(ui: &mut egui::Ui, id_salt: &str, label: &str) -> egui::Response {
        let id = ui.make_persistent_id(id_salt);
        let prev_hov = ui
            .ctx()
            .memory(|m| m.data.get_temp::<bool>(id).unwrap_or(false));
        let t = ui.ctx().animate_bool_with_time(id, prev_hov, 0.14);

        let accent = ui.ctx().style().visuals.hyperlink_color;
        let accent_hover = lerp_color(accent, Color32::WHITE, 0.18);
        let luma = (accent.r() as u32 * 299 + accent.g() as u32 * 587 + accent.b() as u32 * 114) / 1000;
        let text_col = if luma > 145 { Color32::from_rgb(0x09, 0x0d, 0x14) } else { Color32::WHITE };

        let fill = lerp_color(accent, accent_hover, t);
        let stroke = Stroke::new(
            1.0_f32 + t * 0.5_f32,
            lerp_color(Color32::TRANSPARENT, accent_hover, t),
        );
        let btn = egui::Button::new(RichText::new(label).color(text_col).strong())
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(82.0, 32.0));
        let resp = ui.add(btn);
        ui.ctx().memory_mut(|m| m.data.insert_temp(id, resp.hovered()));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp
    }

    fn draw_3d_cursor_background(&mut self, ctx: &egui::Context, ui: &egui::Ui) {
        let rect = ui.max_rect();
        let time = ctx.input(|i| i.time) as f32;
        let pointer = ctx.input(|i| i.pointer.hover_pos());

        if let Some(p) = pointer {
            let next = match self.smooth_cursor {
                Some(prev) => Pos2::new(
                    prev.x + (p.x - prev.x) * 0.22,
                    prev.y + (p.y - prev.y) * 0.22,
                ),
                None => p,
            };
            self.smooth_cursor = Some(next);
        }

        let painter = ui.painter_at(rect);
        let center = rect.center();
        let cursor = self.smooth_cursor.unwrap_or(center);
        let parallax_x = ((cursor.x - center.x) / rect.width().max(1.0)) * 28.0;
        let parallax_y = ((cursor.y - center.y) / rect.height().max(1.0)) * 22.0;

        // 1. Subtle 3D perspective depth grid & drifting 3D particles
        let horizon_y = rect.top() + rect.height() * 0.35 - parallax_y * 0.6;
        let vanish_x = center.x - parallax_x * 1.4;
        let grid_col = Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, 13);

        for i in -6..=6 {
            let x_bottom = center.x + (i as f32) * 110.0 - parallax_x * 2.2;
            let start = Pos2::new(vanish_x + (i as f32) * 16.0, horizon_y);
            let end = Pos2::new(x_bottom, rect.bottom());
            painter.line_segment([start, end], Stroke::new(1.0_f32, grid_col));
        }
        for j in 1..=6 {
            let depth = (j as f32 / 6.0).powi(2);
            let y = horizon_y + (rect.bottom() - horizon_y) * depth;
            painter.line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, (6.0 + depth * 10.0) as u8)),
            );
        }

        // Floating 3D depth stars
        for idx in 0..26 {
            let fi = idx as f32;
            let z = ((fi * 0.37 + time * 0.18).fract()).max(0.08);
            let angle = fi * 2.399_963;
            let spread = (1.0 - z) * 420.0;
            let px = center.x + angle.cos() * spread - parallax_x * (1.5 - z);
            let py = center.y + angle.sin() * spread * 0.65 - parallax_y * (1.5 - z);
            let pos = Pos2::new(px, py);
            if rect.contains(pos) {
                let alpha = ((1.0 - z) * 55.0) as u8;
                let col = if idx % 3 == 0 {
                    Color32::from_rgba_unmultiplied(0x94, 0xa3, 0xb8, alpha)
                } else {
                    Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, alpha)
                };
                painter.circle_filled(pos, 1.0 + (1.0 - z) * 1.8, col);
            }
        }

        // 2. Cursor-following radial emerald glow + sleek glowing crosshair
        if rect.contains(cursor) {
            painter.circle_filled(
                cursor,
                135.0,
                Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, 8),
            );
            painter.circle_filled(
                cursor,
                72.0,
                Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, 14),
            );
            painter.circle_filled(
                cursor,
                28.0,
                Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, 22),
            );

            // Sleek glowing crosshair ticks around cursor
            let gap = 7.0;
            let len = 15.0;
            let cross_col = Color32::from_rgba_unmultiplied(0x2d, 0xec, 0x7c, 95);
            let stroke = Stroke::new(1.2_f32, cross_col);
            painter.line_segment(
                [Pos2::new(cursor.x - gap - len, cursor.y), Pos2::new(cursor.x - gap, cursor.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(cursor.x + gap, cursor.y), Pos2::new(cursor.x + gap + len, cursor.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(cursor.x, cursor.y - gap - len), Pos2::new(cursor.x, cursor.y - gap)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(cursor.x, cursor.y + gap), Pos2::new(cursor.x, cursor.y + gap + len)],
                stroke,
            );
            painter.circle_stroke(
                cursor,
                11.0 + (time * 3.0).sin() * 1.5,
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, 55)),
            );
        }
    }

    fn custom_titlebar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("minepro_titlebar")
            .exact_height(38.0)
            .frame(
                egui::Frame::none()
                    .fill(TITLEBAR_BG)
                    .inner_margin(egui::Margin::symmetric(12.0, 4.0))
                    .stroke(Stroke::NONE),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.logo_texture {
                        ui.add(
                            egui::Image::new((tex.id(), Vec2::splat(20.0)))
                                .rounding(Rounding::same(5.0)),
                        );
                    }
                    ui.label(RichText::new("MinePro").strong().size(14.0).color(TEXT_PRIMARY));
                    ui.label(RichText::new("v1.1").size(11.0).color(TEXT_MUTED));

                    if let Some(dl) = &self.active_download {
                        ui.add_space(10.0);
                        ui.add(egui::Spinner::new().size(14.0).color(theme::CYAN_ACCENT));
                        let pct = dl
                            .fraction
                            .map(|f| format!("{:.0}%", f * 100.0))
                            .unwrap_or_else(|| dl.stage.clone());
                        ui.label(RichText::new(pct).size(11.5).color(TEXT_MUTED));
                    }

                    let dl_reserved = if self.active_download.is_some() {
                        110.0
                    } else {
                        0.0
                    };
                    let drag_width = (ui.available_width() - 270.0 - dl_reserved).max(60.0);
                    let (_drag_rect, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_width, 32.0), Sense::drag());
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Close button
                        let close_id = Id::new("tb_close_hov");
                        let close_prev =
                            ctx.memory(|m| m.data.get_temp::<bool>(close_id).unwrap_or(false));
                        let close_t = ctx.animate_bool_with_time(close_id, close_prev, 0.12);
                        let close_btn = egui::Button::new(
                            RichText::new("X")
                                .strong()
                                .size(13.0)
                                .color(lerp_color(TEXT_MUTED, Color32::WHITE, close_t)),
                        )
                        .fill(lerp_color(Color32::TRANSPARENT, DANGER, close_t))
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0))
                        .min_size(Vec2::new(34.0, 26.0));
                        let close_resp = ui.add(close_btn);
                        ctx.memory_mut(|m| m.data.insert_temp(close_id, close_resp.hovered()));
                        if close_resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if close_resp.clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }

                        // Fullscreen toggle button
                        let is_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                        let fs_id = Id::new("tb_fs_hov");
                        let fs_prev =
                            ctx.memory(|m| m.data.get_temp::<bool>(fs_id).unwrap_or(false));
                        let fs_t = ctx.animate_bool_with_time(fs_id, fs_prev, 0.12);
                        let fs_btn = egui::Button::new(
                            RichText::new(if is_fs { "❐" } else { "□" })
                                .strong()
                                .size(13.0)
                                .color(lerp_color(TEXT_MUTED, Color32::WHITE, fs_t)),
                        )
                        .fill(lerp_color(Color32::TRANSPARENT, CARD_HOVER_BG, fs_t))
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0))
                        .min_size(Vec2::new(34.0, 26.0));
                        let fs_resp = ui.add(fs_btn);
                        ctx.memory_mut(|m| m.data.insert_temp(fs_id, fs_resp.hovered()));
                        if fs_resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if fs_resp.clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!is_fs));
                        }

                        // Minimize button
                        let min_id = Id::new("tb_min_hov");
                        let min_prev =
                            ctx.memory(|m| m.data.get_temp::<bool>(min_id).unwrap_or(false));
                        let min_t = ctx.animate_bool_with_time(min_id, min_prev, 0.12);
                        let min_btn = egui::Button::new(
                            RichText::new("-")
                                .strong()
                                .size(15.0)
                                .color(lerp_color(TEXT_MUTED, Color32::WHITE, min_t)),
                        )
                        .fill(lerp_color(Color32::TRANSPARENT, CARD_HOVER_BG, min_t))
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0))
                        .min_size(Vec2::new(34.0, 26.0));
                        let min_resp = ui.add(min_btn);
                        ctx.memory_mut(|m| m.data.insert_temp(min_id, min_resp.hovered()));
                        if min_resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if min_resp.clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }

                        ui.add_space(6.0);

                        // Active account pill in titlebar
                        let (pill_label, pill_col) = match self.config.active_account_opt() {
                            Some(acct) => (
                                acct.username.clone(),
                                if acct.is_offline { EMERALD } else { BLUE_ACCENT },
                            ),
                            None => ("Sign In Required".to_string(), ORANGE_ACCENT),
                        };
                        let pill = egui::Button::new(
                            RichText::new(pill_label).size(12.0).color(pill_col).strong(),
                        )
                        .fill(SURFACE_BG)
                        .stroke(ctx.style().visuals.window_stroke)
                        .rounding(Rounding::same(14.0))
                        .min_size(Vec2::new(0.0, 26.0));
                        let p_resp = ui.add(pill);
                        if p_resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if p_resp.clicked() {
                            self.switch_tab(ctx, NavTab::Accounts);
                        }

                        if let Some(dl) = &self.active_download {
                            ui.add_space(6.0);
                            let pct_badge = match dl.fraction {
                                Some(f) => format!("{:.0}%", f * 100.0),
                                None => "...".to_string(),
                            };
                            pill_badge(ui, &pct_badge, BLUE_ACCENT);
                        }
                    });
                });
            });
    }

    fn trigger_modrinth_search(&mut self) {
        self.modrinth_loading = true;
        self.modrinth_error = None;
        let target_inst = self.modrinth_target_instance().cloned();
        let (mc_ver, loader) = if self.modrinth_filter_by_instance {
            if let Some(inst) = target_inst {
                (Some(inst.mc_version), Some(inst.loader))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };
        modrinth::search_modrinth(
            self.modrinth_query.clone(),
            self.modrinth_type,
            mc_ver,
            loader,
            self.modrinth_page * 24,
            self.tx.clone(),
        );
    }

    fn modrinth_target_instance(&self) -> Option<&Instance> {
        let id = self.modrinth_target_instance_id.as_deref()?;
        self.instances.iter().find(|i| i.id == id)
    }

    fn trigger_import_mrpack(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Modrinth Modpack", &["mrpack"])
            .pick_file()
        {
            self.status_banner = Some("Importing .mrpack modpack...".to_string());
            modrinth::import_local_mrpack(
                path,
                self.storage.clone(),
                self.config.default_memory_mb,
                self.tx.clone(),
            );
        }
    }


    fn render_nav_button(
        &self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        tab: NavTab,
        label: &str,
    ) -> bool {
        let active = self.active_tab == tab;
        let active_t = ctx.animate_bool_with_time(Id::new(("nav_active", tab)), active, 0.18);
        let hov_id = Id::new(("nav_hov", tab));
        let hov_prev = ctx.memory(|m| m.data.get_temp::<bool>(hov_id).unwrap_or(false));
        let hov_t = ctx.animate_bool_with_time(hov_id, hov_prev, 0.14);

        let accent = ctx.style().visuals.hyperlink_color;
        let hover_bg = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 18);
        let active_bg = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 38);
        let fill = lerp_color(
            lerp_color(Color32::TRANSPARENT, hover_bg, hov_t),
            active_bg,
            active_t,
        );

        let text_color = lerp_color(
            lerp_color(TEXT_MUTED, TEXT_PRIMARY, hov_t),
            accent,
            active_t,
        );
        let stroke = Stroke::new(
            1.0_f32,
            lerp_color(
                Color32::TRANSPARENT,
                Color32::from_rgba_unmultiplied(0xcb, 0xd5, 0xe1, 105),
                active_t,
            ),
        );

        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(8.0), fill);
        painter.rect_stroke(rect, Rounding::same(8.0), stroke);

        // Monochrome theme-blended icon on the left
        let icon_center = Pos2::new(rect.left() + 20.0, rect.center().y);
        let icon_stroke = Stroke::new(1.5_f32, text_color);
        match tab {
            NavTab::Home => {
                // House roof + body
                painter.line_segment(
                    [Pos2::new(icon_center.x - 6.0, icon_center.y), Pos2::new(icon_center.x, icon_center.y - 6.0)],
                    icon_stroke,
                );
                painter.line_segment(
                    [Pos2::new(icon_center.x, icon_center.y - 6.0), Pos2::new(icon_center.x + 6.0, icon_center.y)],
                    icon_stroke,
                );
                painter.rect_stroke(
                    egui::Rect::from_min_size(Pos2::new(icon_center.x - 4.5, icon_center.y), Vec2::new(9.0, 6.0)),
                    Rounding::same(1.0),
                    icon_stroke,
                );
            }
            NavTab::Manage => {
                // Grid / blocks icon
                for (ox, oy) in [(-4.5, -4.5), (1.5, -4.5), (-4.5, 1.5), (1.5, 1.5)] {
                    painter.rect_stroke(
                        egui::Rect::from_min_size(Pos2::new(icon_center.x + ox, icon_center.y + oy), Vec2::splat(4.0)),
                        Rounding::same(1.0),
                        icon_stroke,
                    );
                }
            }
            NavTab::Discover => {
                // Compass / circle
                painter.circle_stroke(icon_center, 6.0, icon_stroke);
                painter.circle_filled(icon_center, 1.8, text_color);
            }
            NavTab::Accounts => {
                // User head + shoulders
                painter.circle_stroke(Pos2::new(icon_center.x, icon_center.y - 3.0), 3.0, icon_stroke);
                painter.line_segment(
                    [Pos2::new(icon_center.x - 5.0, icon_center.y + 5.0), Pos2::new(icon_center.x + 5.0, icon_center.y + 5.0)],
                    icon_stroke,
                );
            }
            NavTab::Console => {
                // Terminal >_
                painter.line_segment(
                    [Pos2::new(icon_center.x - 5.0, icon_center.y - 3.5), Pos2::new(icon_center.x - 1.0, icon_center.y)],
                    icon_stroke,
                );
                painter.line_segment(
                    [Pos2::new(icon_center.x - 5.0, icon_center.y + 3.5), Pos2::new(icon_center.x - 1.0, icon_center.y)],
                    icon_stroke,
                );
                painter.line_segment(
                    [Pos2::new(icon_center.x + 1.0, icon_center.y + 3.5), Pos2::new(icon_center.x + 6.0, icon_center.y + 3.5)],
                    icon_stroke,
                );
            }
            NavTab::Toolbox => {
                let r = egui::Rect::from_center_size(icon_center, Vec2::new(12.0, 9.0));
                painter.rect_stroke(r, Rounding::same(2.0), icon_stroke);
                painter.line_segment(
                    [
                        Pos2::new(icon_center.x - 3.0, icon_center.y - 4.5),
                        Pos2::new(icon_center.x - 3.0, icon_center.y - 7.0),
                    ],
                    icon_stroke,
                );
                painter.line_segment(
                    [
                        Pos2::new(icon_center.x + 3.0, icon_center.y - 4.5),
                        Pos2::new(icon_center.x + 3.0, icon_center.y - 7.0),
                    ],
                    icon_stroke,
                );
            }
            NavTab::Settings => {
                // Gear ring
                painter.circle_stroke(icon_center, 5.2, icon_stroke);
                painter.circle_stroke(icon_center, 2.0, icon_stroke);
            }
        }

        if ui.available_width() >= 80.0 {
            // Left-aligned label
            painter.text(
                Pos2::new(rect.left() + 36.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(14.0),
                text_color,
            );
        }
        let resp = resp.on_hover_text(label);

        ctx.memory_mut(|m| m.data.insert_temp(hov_id, resp.hovered()));
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        let time = ctx.input(|i| i.time);
        let pulse = ((time * 2.2).sin() * 0.5 + 0.5) as f32;

        let (accent, accent_hover, sidebar_bg, surface_bg, border_col, text_on_accent) =
            self.active_palette();

        egui::SidePanel::left("minepro_sidebar")
            .exact_width(58.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(sidebar_bg)
                    .inner_margin(egui::Margin::symmetric(8.0, 12.0))
                    .stroke(Stroke::NONE),
            )
            .show(ctx, |ui| {
                let mut go_home = false;
                if let Some(tex) = &self.logo_texture {
                    ui.vertical_centered(|ui| {
                        let logo_btn = egui::ImageButton::new((tex.id(), Vec2::splat(34.0)))
                            .frame(false)
                            .rounding(Rounding::same(8.0));
                        let resp = ui.add(logo_btn).on_hover_text("Home");
                        if resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            go_home = true;
                        }
                    });
                }
                if go_home {
                    self.switch_tab(ctx, NavTab::Home);
                }

                ui.add_space(16.0);

                let nav_items = [
                    (NavTab::Manage, "Manage Instance"),
                    (NavTab::Discover, "Discover"),
                    (NavTab::Accounts, "Accounts"),
                    (NavTab::Console, "Console Logs"),
                ];

                let mut switch_to: Option<NavTab> = None;
                for (tab, label) in nav_items {
                    if self.render_nav_button(ctx, ui, tab, label) {
                        switch_to = Some(tab);
                    }
                    ui.add_space(2.0);
                }

                // Settings pinned cleanly at bottom of sidebar (no clutter/account box/open data folder)
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if self.render_nav_button(ctx, ui, NavTab::Settings, "Settings") {
                        switch_to = Some(NavTab::Settings);
                    }
                });

                if let Some(tab) = switch_to {
                    self.switch_tab(ctx, tab);
                    if tab == NavTab::Discover && !self.modrinth_loaded_once {
                        self.modrinth_loaded_once = true;
                        self.trigger_modrinth_search();
                    }
                }
            });
    }

    fn draw_skin_head_following_cursor(ctx: &egui::Context, ui: &mut egui::Ui, username: &str) {
        let size = 92.0_f32;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        let painter = ui.painter();

        // Outer frame
        painter.rect_filled(rect, Rounding::same(14.0), Color32::from_rgb(0x14, 0x18, 0x20));
        painter.rect_stroke(rect, Rounding::same(14.0), Stroke::new(1.2_f32, BORDER_SUBTLE));

        // Compute cursor offset relative to head center (like Minecraft inventory player head!)
        let center = rect.center();
        let (dx, dy) = if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            let nx = ((pos.x - center.x) / 260.0).clamp(-1.0, 1.0);
            let ny = ((pos.y - center.y) / 220.0).clamp(-1.0, 1.0);
            (nx, ny)
        } else {
            (0.0, 0.0)
        };

        // 8x8 Steve-style Minecraft head with subtle 3D parallax shift toward cursor
        let head_size = 56.0_f32;
        let head_center = Pos2::new(center.x + dx * 4.5, center.y + dy * 4.5);
        let head_rect = egui::Rect::from_center_size(head_center, Vec2::splat(head_size));

        // Subtle drop shadow
        painter.rect_filled(
            head_rect.translate(Vec2::new(-dx * 2.0, 3.0)),
            Rounding::same(6.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 110),
        );

        let px = head_size / 8.0;
        let skin = Color32::from_rgb(0xc8, 0x96, 0x74);
        let hair = Color32::from_rgb(0x3a, 0x24, 0x16);
        let beard = Color32::from_rgb(0x4b, 0x2e, 0x1b);
        let eye_white = Color32::WHITE;
        let iris = Color32::from_rgb(0x3b, 0x5c, 0xb8);
        let nose = Color32::from_rgb(0xa8, 0x72, 0x54);

        // Base skin
        painter.rect_filled(head_rect, Rounding::same(4.0), skin);

        // Hair (top 2 rows + sideburns)
        painter.rect_filled(
            egui::Rect::from_min_size(head_rect.min, Vec2::new(head_size, px * 2.0)),
            Rounding::same(2.0),
            hair,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(Pos2::new(head_rect.left(), head_rect.top() + px * 2.0), Vec2::new(px, px)),
            Rounding::ZERO,
            hair,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(Pos2::new(head_rect.right() - px, head_rect.top() + px * 2.0), Vec2::new(px, px)),
            Rounding::ZERO,
            hair,
        );

        // Eyes (track cursor slightly!)
        let eye_y = head_rect.top() + px * 4.0 + dy * 1.8;
        let left_eye = egui::Rect::from_min_size(Pos2::new(head_rect.left() + px * 1.0 + dx * 1.6, eye_y), Vec2::new(px * 2.0, px));
        let right_eye = egui::Rect::from_min_size(Pos2::new(head_rect.left() + px * 5.0 + dx * 1.6, eye_y), Vec2::new(px * 2.0, px));
        painter.rect_filled(left_eye, Rounding::ZERO, eye_white);
        painter.rect_filled(right_eye, Rounding::ZERO, eye_white);

        let pupil_dx = (dx * 1.5).clamp(-1.2, 1.2);
        painter.rect_filled(
            egui::Rect::from_min_size(Pos2::new(left_eye.left() + px * 0.8 + pupil_dx, eye_y), Vec2::new(px * 0.9, px)),
            Rounding::ZERO,
            iris,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(Pos2::new(right_eye.left() + px * 0.3 + pupil_dx, eye_y), Vec2::new(px * 0.9, px)),
            Rounding::ZERO,
            iris,
        );

        // Nose & mouth/beard
        painter.rect_filled(
            egui::Rect::from_min_size(Pos2::new(head_rect.left() + px * 3.0 + dx * 1.5, head_rect.top() + px * 5.0 + dy * 1.5), Vec2::new(px * 2.0, px)),
            Rounding::ZERO,
            nose,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(Pos2::new(head_rect.left() + px * 2.0 + dx * 1.0, head_rect.top() + px * 6.0 + dy * 1.0), Vec2::new(px * 4.0, px * 1.5)),
            Rounding::ZERO,
            beard,
        );
        let _ = username;
    }

    fn ensure_player_skin(&mut self, username: &str) {
        let clean = username.trim();
        if clean.is_empty()
            || self.player_skins.contains_key(clean)
            || self.skin_fetching.contains(clean)
        {
            return;
        }
        self.skin_fetching.insert(clean.to_string());
        let name = clean.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let url = format!("https://mc-heads.net/body/{name}/180");
            if let Ok(resp) = ureq::get(&url).set("User-Agent", "MinePro/0.1.0").call() {
                let mut bytes = Vec::new();
                if std::io::Read::read_to_end(&mut resp.into_reader(), &mut bytes).is_ok()
                    && !bytes.is_empty()
                {
                    let _ = tx.send(WorkerEvent::PlayerSkinLoaded(name, bytes));
                }
            }
        });
    }

    fn load_texture_from_path(
        ctx: &egui::Context,
        name: &str,
        path: &str,
    ) -> Option<TextureHandle> {
        let bytes = std::fs::read(path).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.into_raw());
        Some(ctx.load_texture(name, color_img, TextureOptions::LINEAR))
    }

    fn active_palette(&self) -> (Color32, Color32, Color32, Color32, Color32, Color32) {
        // Returns: (accent, accent_hover, sidebar_bg, surface_bg, border, text_on_accent)
        (
            Color32::from_rgb(0x3b, 0x82, 0xf6),
            Color32::from_rgb(0x60, 0xa5, 0xfa),
            Color32::from_rgb(0x0b, 0x13, 0x24),
            Color32::from_rgb(0x11, 0x1c, 0x33),
            Color32::from_rgb(0x1e, 0x3a, 0x5f),
            Color32::WHITE,
        )
    }

    fn active_theme_color(&self) -> Color32 {
        self.active_palette().0
    }

    fn draw_scenic_minecraft_backdrop(
        ui: &egui::Ui,
        tex: Option<&TextureHandle>,
        theme_color: Color32,
        is_home: bool,
    ) {
        let rect = ui.max_rect().expand(24.0);
        let painter = ui.painter_at(rect);
        if let Some(t) = tex {
            let tex_sz = t.size_vec2();
            let rect_sz = rect.size();
            let scale = (rect_sz.x / tex_sz.x.max(1.0)).max(rect_sz.y / tex_sz.y.max(1.0));
            let draw_sz = tex_sz * scale;
            let draw_rect = egui::Rect::from_center_size(rect.center(), draw_sz);
            painter.image(
                t.id(),
                draw_rect,
                egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            painter.rect_filled(
                rect,
                Rounding::ZERO,
                Color32::from_rgba_unmultiplied(8, 14, 28, if is_home { 95 } else { 165 }),
            );
            return;
        }
        // Starry twilight sky gradient + layered mountain silhouettes (fallback)
        let sky_top = Color32::from_rgb(
            (18u16 + (theme_color.r() as u16 / 20)) as u8,
            (22u16 + (theme_color.g() as u16 / 20)) as u8,
            (48u16 + (theme_color.b() as u16 / 12)) as u8,
        );
        let sky_horizon = Color32::from_rgb(
            (58u16 + (theme_color.r() as u16 / 8)) as u8,
            (54u16 + (theme_color.g() as u16 / 8)) as u8,
            (96u16 + (theme_color.b() as u16 / 6)) as u8,
        );
        let bands = 16;
        for i in 0..bands {
            let t = i as f32 / (bands - 1) as f32;
            let y0 = rect.top() + rect.height() * (i as f32 / bands as f32) * 0.65;
            let y1 = rect.top() + rect.height() * ((i + 1) as f32 / bands as f32) * 0.65;
            painter.rect_filled(
                egui::Rect::from_min_max(Pos2::new(rect.left(), y0), Pos2::new(rect.right(), y1 + 1.0)),
                Rounding::ZERO,
                lerp_color(sky_top, sky_horizon, t),
            );
        }
        // Subtle stars
        let stars = [
            (0.12, 0.14), (0.28, 0.08), (0.42, 0.19), (0.58, 0.11),
            (0.73, 0.16), (0.86, 0.09), (0.19, 0.27), (0.64, 0.24),
        ];
        for (sx, sy) in stars {
            painter.circle_filled(
                Pos2::new(rect.left() + rect.width() * sx, rect.top() + rect.height() * sy),
                1.3,
                Color32::from_rgba_unmultiplied(255, 255, 255, 130),
            );
        }
        // Far & near mountain silhouettes
        let base_y = rect.top() + rect.height() * 0.62;
        let far_pts = vec![
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.left(), base_y + 20.0),
            Pos2::new(rect.left() + rect.width() * 0.22, base_y - 28.0),
            Pos2::new(rect.left() + rect.width() * 0.45, base_y + 12.0),
            Pos2::new(rect.left() + rect.width() * 0.68, base_y - 36.0),
            Pos2::new(rect.left() + rect.width() * 0.88, base_y + 8.0),
            Pos2::new(rect.right(), base_y - 14.0),
            Pos2::new(rect.right(), rect.bottom()),
        ];
        painter.add(egui::Shape::convex_polygon(
            far_pts,
            Color32::from_rgb(36, 38, 66),
            Stroke::NONE,
        ));
        let near_pts = vec![
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.left(), base_y + 42.0),
            Pos2::new(rect.left() + rect.width() * 0.30, base_y + 8.0),
            Pos2::new(rect.left() + rect.width() * 0.56, base_y + 34.0),
            Pos2::new(rect.left() + rect.width() * 0.82, base_y + 4.0),
            Pos2::new(rect.right(), base_y + 26.0),
            Pos2::new(rect.right(), rect.bottom()),
        ];
        painter.add(egui::Shape::convex_polygon(
            near_pts,
            Color32::from_rgb(20, 23, 40),
            Stroke::NONE,
        ));
    }

    fn render_home_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {

        let glass_fill = Color32::from_rgba_unmultiplied(0x0f, 0x13, 0x1c, 198);
        let (_, _, _, _, theme_border, _) = self.active_palette();
        let glass_stroke = Stroke::new(1.0_f32, theme_border);

        if self.config.active_account_opt().is_none() {
            egui::Frame::none()
                .fill(Color32::from_rgba_unmultiplied(0xf9, 0x73, 0x16, 40))
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(0xf9, 0x73, 0x16, 150),
                ))
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Account required to play! Add an Offline name or sign in with Microsoft.")
                                .color(TEXT_PRIMARY)
                                .size(13.0),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Open Accounts").clicked() {
                                self.switch_tab(ctx, NavTab::Accounts);
                            }
                        });
                    });
                });
            ui.add_space(12.0);
        }

        if self.instances.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                egui::Frame::none()
                    .fill(glass_fill)
                    .rounding(Rounding::same(18.0))
                    .stroke(glass_stroke)
                    .inner_margin(egui::Margin::same(32.0))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        pill_badge(ui, "GET STARTED", EMERALD);
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Create Your First Instance")
                                .size(22.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Pick any Minecraft version with Vanilla, Fabric, Quilt, or Forge.")
                                .color(TEXT_MUTED)
                                .size(13.0),
                        );
                        ui.add_space(18.0);
                        if Self::primary_button(ui, "empty_create_inst", "+ Create Instance")
                            .clicked()
                        {
                            self.open_new_modal(ctx);
                        }
                    });
            });
            return;
        }

        let active_acct = self.config.active_account_opt().cloned();
        let uname = active_acct
            .as_ref()
            .map(|a| a.username.clone())
            .unwrap_or_else(|| "Guest".to_string());

        let selected_idx = self
            .selected_instance_id
            .as_deref()
            .and_then(|id| self.instances.iter().position(|i| i.id == id))
            .unwrap_or(0);
        self.selected_instance_id = Some(self.instances[selected_idx].id.clone());

        let sel_inst = self.instances[selected_idx].clone();
        let sel_sub = match sel_inst.loader {
            ModLoader::Vanilla => format!("Minecraft {}  •  Vanilla", sel_inst.mc_version),
            _ if !sel_inst.loader_version.trim().is_empty() => format!(
                "Minecraft {}  •  {} {}",
                sel_inst.mc_version,
                sel_inst.loader.label(),
                sel_inst.loader_version.trim()
            ),
            _ => format!("Minecraft {}  •  {}", sel_inst.mc_version, sel_inst.loader.label()),
        };
        let sel_ver_label = format!("{}  ({})", sel_inst.name, sel_sub);
        let running_pid = self.running_pids.get(&sel_inst.id).copied();
        let dl_state = self
            .active_download
            .as_ref()
            .filter(|d| d.instance_id.as_deref() == Some(sel_inst.id.as_str()))
            .cloned();
        let time_now = ctx.input(|i| i.time);

        let mut launch_idx: Option<usize> = None;
        let mut stop_id: Option<String> = None;

        // Top Apple-Glass Bar: Player Pill + Quick Shortcuts
        ui.horizontal(|ui| {
            egui::Frame::none()
                .fill(glass_fill)
                .rounding(Rounding::same(18.0))
                .stroke(glass_stroke)
                .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let acct_col = match &active_acct {
                            Some(a) if a.is_offline => EMERALD,
                            Some(_) => BLUE_ACCENT,
                            None => ORANGE_ACCENT,
                        };
                        ui.label(RichText::new("●").color(acct_col).size(10.0));
                        ui.label(RichText::new(&uname).strong().size(13.5).color(TEXT_PRIMARY));
                    });
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let plus_btn = egui::Button::new(
                    RichText::new("+").size(16.0).strong().color(TEXT_PRIMARY),
                )
                .fill(glass_fill)
                .stroke(glass_stroke)
                .rounding(Rounding::same(10.0))
                .min_size(Vec2::new(32.0, 32.0));
                if ui.add(plus_btn).on_hover_text("Create New Instance").clicked() {
                    self.open_new_modal(ctx);
                }
            });
        });

        
let avail_h = ui.available_height();
let top_gap = ((avail_h - 460.0) * 0.15).max(4.0);

ui.add_space(top_gap);

ctx.request_repaint_after(
    std::time::Duration::from_millis(33)
);

let float_y = (time_now * 1.2).sin() as f32 * 3.5;

let avail_h = ui.available_height();
ui.add_space((avail_h * 0.22).clamp(36.0, 180.0));
let block_w = 260.0_f32;
ui.horizontal(|ui| {
    ui.add_space((ui.available_width() * 0.05).clamp(20.0, 80.0));
    // Left column: Launcher controls
    ui.vertical(|ui| {
        ui.set_width(block_w);
        let accent = ui.ctx().style().visuals.hyperlink_color;

                // Row 1: "Custom" / "Official" + push-toggle (I / O)
                ui.horizontal(|ui| {
                    ui.set_width(block_w);
                    ui.label(
                        RichText::new(if self.home_mode_official {
                            "Official"
                        } else {
                            "Custom"
                        })
                        .size(13.0)
                        .strong()
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(88.0);
                    let toggle_lbl = if self.home_mode_official { "O" } else { "I" };
                    let toggle_btn = egui::Button::new(
                        RichText::new(toggle_lbl)
                            .size(10.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(if self.home_mode_official {
                        Color32::from_rgb(16, 20, 28)
                    } else {
                        accent
                    })
                    .stroke(Stroke::new(1.0_f32, if self.home_mode_official { ui.ctx().style().visuals.window_stroke.color } else { accent }))
                    .rounding(Rounding::same(5.0))
                    .min_size(Vec2::new(22.0, 20.0));
                    if ui
                        .add(toggle_btn)
                        .on_hover_text(if self.home_mode_official {
                            "Switch to Custom Instances (I)"
                        } else {
                            "Switch to MinePro Official Pack (O)"
                        })
                        .clicked()
                    {
                        self.home_mode_official = !self.home_mode_official;
                    }
                });

                ui.add_space(4.0);

                if !self.home_mode_official {
                    // Row 2: Instance name (left-aligned, clickable to switch instance)
                    let popup_id = ui.make_persistent_id("home_borderless_inst_popup");
                    let name_resp = ui
                        .add(
                            egui::Button::new(
                                RichText::new(&sel_inst.name)
                                    .size(32.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Click to switch instance");
                    if name_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if name_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        popup_id,
                        &name_resp,
                        egui::PopupCloseBehavior::CloseOnClick,
                        |ui| {
                            ui.set_min_width(220.0);
                            for inst in &self.instances {
                                let lbl = format!("{}  ({})", inst.name, inst.mc_version);
                                if ui
                                    .selectable_label(
                                        self.selected_instance_id.as_deref()
                                            == Some(inst.id.as_str()),
                                        lbl,
                                    )
                                    .clicked()
                                {
                                    self.selected_instance_id = Some(inst.id.clone());
                                }
                            }
                        },
                    );

                    // Row 3: MC version + loader
                    ui.label(
                        RichText::new(&sel_sub)
                            .size(13.0)
                            .color(TEXT_MUTED),
                    );

                    ui.add_space(10.0);

                    // Row 4: Play + Gear right next to it (matching Official)
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let is_running = matches!(running_pid, Some(Some(_)));
                        let is_busy = running_pid.is_some();

                        if is_running {
                            let stop_btn = egui::Button::new(
                                RichText::new("■  Stop")
                                    .size(14.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(DANGER)
                            .rounding(Rounding::same(10.0))
                            .min_size(Vec2::new(116.0, 38.0));
                            if ui.add(stop_btn).clicked() {
                                stop_id = Some(sel_inst.id.clone());
                            }
                        } else {
                            let play_lbl = if is_busy {
                                dl_state
                                    .as_ref()
                                    .and_then(|d| d.fraction)
                                    .map(|f| format!("{:.0}%", f * 100.0))
                                    .unwrap_or_else(|| "WAIT...".to_string())
                            } else {
                                "▶  Play".to_string()
                            };
                            let play_btn = egui::Button::new(
                                RichText::new(play_lbl)
                                    .size(14.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(accent)
                            .rounding(Rounding::same(10.0))
                            .min_size(Vec2::new(116.0, 38.0));
                            let resp = ui.add_enabled(!is_busy, play_btn);
                            if resp.hovered() && !is_busy {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                launch_idx = Some(selected_idx);
                            }
                        }

                        let gear_btn = egui::Button::new(
                            RichText::new("⚙").size(16.0).color(TEXT_PRIMARY),
                        )
                        .fill(ui.ctx().style().visuals.widgets.inactive.bg_fill)
                        .stroke(ui.ctx().style().visuals.window_stroke)
                        .rounding(Rounding::same(10.0))
                        .min_size(Vec2::new(38.0, 38.0));
                        if ui
                            .add(gear_btn)
                            .on_hover_text("Instance Settings")
                            .clicked()
                        {
                            self.editing_instance_idx = Some(selected_idx);
                            self.edit_modal_open_time = ui.ctx().input(|i| i.time);
                        }
                    });
                } else {
                    let official_idx = self.instances.iter().position(|i| {
                        i.name == "MinePro Official" || i.name.eq_ignore_ascii_case("minepro")
                    });
                    let official_inst_id = official_idx.map(|i| self.instances[i].id.clone());
                    let official_running = official_inst_id
                        .as_ref()
                        .and_then(|id| self.running_pids.get(id).copied());

                    match &self.official_pack_versions {
                        None => {
                            ui.label(
                                RichText::new("Loading...")
                                    .size(32.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new("MinePro Official")
                                    .size(12.5)
                                    .color(TEXT_MUTED),
                            );
                        }
                        Some(Err(err)) => {
                            ui.label(
                                RichText::new("MinePro Official")
                                    .size(32.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(RichText::new(err).size(12.0).color(DANGER));
                        }
                        Some(Ok(vers)) if vers.is_empty() => {
                            ui.label(
                                RichText::new("MinePro Official")
                                    .size(32.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new("No versions found.")
                                    .size(12.5)
                                    .color(TEXT_MUTED),
                            );
                        }
                        Some(Ok(vers)) => {
                            let idx = self.official_pack_selected_idx.min(vers.len() - 1);
                            let chosen = vers[idx].clone();
                            let chosen_lbl = format!(
                                "{} (MC {})",
                                chosen.version_number,
                                chosen.game_versions.join(", ")
                            );
                            let ver_resp = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(&chosen_lbl)
                                            .size(30.0)
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Click to change version");
                            if ver_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let popup_id = ui.make_persistent_id("official_ver_popup");
                            if ver_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(popup_id));
                            }
                            egui::popup_below_widget(
                                ui,
                                popup_id,
                                &ver_resp,
                                egui::PopupCloseBehavior::CloseOnClick,
                                |ui| {
                                    for (i, v) in vers.iter().enumerate() {
                                        let lbl = format!(
                                            "{} (MC {})",
                                            v.version_number,
                                            v.game_versions.join(", ")
                                        );
                                        ui.selectable_value(
                                            &mut self.official_pack_selected_idx,
                                            i,
                                            lbl,
                                        );
                                    }
                                },
                            );
                            ui.label(
                                RichText::new("MinePro Official")
                                    .size(12.5)
                                    .color(TEXT_MUTED),
                            );

                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let is_running = matches!(official_running, Some(Some(_)));
                                let official_installed = official_idx.is_some_and(|oidx| {
                                    let inst = &self.instances[oidx];
                                    let mc_match = chosen.game_versions.is_empty()
                                        || chosen.game_versions.iter().any(|g| g == &inst.mc_version);
                                    let has_mods = self.mods_count_cache.get(&inst.id).copied().unwrap_or(0) > 0;
                                    mc_match && has_mods
                                });
                                if is_running {
                                    let stop_btn = egui::Button::new(
                                        RichText::new("■  Stop")
                                            .size(14.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(DANGER)
                                    .rounding(Rounding::same(10.0))
                                    .min_size(Vec2::new(116.0, 38.0));
                                    if ui.add(stop_btn).clicked() {
                                        stop_id = official_inst_id;
                                    }
                                } else if official_installed {
                                    let oidx = official_idx.unwrap();
                                    let play_btn = egui::Button::new(
                                        RichText::new("▶  Play")
                                            .size(14.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(accent)
                                    .rounding(Rounding::same(10.0))
                                    .min_size(Vec2::new(116.0, 38.0));
                                    if ui.add(play_btn).clicked() {
                                        launch_idx = Some(oidx);
                                    }
                                } else {
                                    let inst_btn = egui::Button::new(
                                        RichText::new("Install Pack")
                                            .size(14.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(accent)
                                    .rounding(Rounding::same(10.0))
                                    .min_size(Vec2::new(116.0, 38.0));
                                    if ui.add(inst_btn).clicked() {
                                        let hit = ModrinthHit {
                                            project_id: "minepro".to_string(),
                                            title: "MinePro".to_string(),
                                            description: "MinePro Official Modpack".to_string(),
                                            author: "nsaOG_".to_string(),
                                            downloads: 0,
                                            icon_url: String::new(),
                                            slug: "minepro".to_string(),
                                            categories: Vec::new(),
                                        };
                                        self.status_banner = Some(format!(
                                            "Installing MinePro Official Pack ({})...",
                                            chosen.version_number
                                        ));
                                        modrinth::install_modrinth_version(
                                            hit,
                                            ModrinthContentType::Modpack,
                                            chosen,
                                            Some("MinePro Official".to_string()),
                                            None,
                                            self.storage.clone(),
                                            self.config.default_memory_mb,
                                            self.tx.clone(),
                                        );
                                    }
                                }
                                if let Some(oidx) = official_idx {
                                    let gear_btn = egui::Button::new(
                                        RichText::new("⚙").size(16.0).color(TEXT_PRIMARY),
                                    )
                                    .fill(ui.ctx().style().visuals.widgets.inactive.bg_fill)
                                    .stroke(ui.ctx().style().visuals.window_stroke)
                                    .rounding(Rounding::same(10.0))
                                    .min_size(Vec2::new(38.0, 38.0));
                                    if ui
                                        .add(gear_btn)
                                        .on_hover_text("Instance Settings")
                                        .clicked()
                                    {
                                        self.editing_instance_idx = Some(oidx);
                                        self.edit_modal_open_time = ui.ctx().input(|i| i.time);
                                    }
                                }
                            });
                        }
                    }
                }
            });

            // Right column: MinePro Logo
            ui.vertical_centered(|ui| {
                if let Some(tex) = &self.home_title_texture {
                    let tex_size = tex.size_vec2();
                    let target_h = (avail_h * 0.48).clamp(220.0, 420.0);
                    let aspect = if tex_size.y > 0.0 { tex_size.x / tex_size.y } else { 3.0 };
                    let target_w = (target_h * aspect).min(ui.available_width() - 24.0);
                    let draw_h = target_w / aspect;
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(target_w, draw_h + 12.0),
                        Sense::hover(),
                    );
                    let img_rect = egui::Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.center().y + float_y),
                        Vec2::new(target_w, draw_h),
                    );
                    ui.painter().image(
                        tex.id(),
                        img_rect,
                        egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(500.0, 160.0),
                        Sense::hover(),
                    );
                    let pos = Pos2::new(rect.center().x, rect.center().y + float_y);
                    let font = egui::FontId::new(120.0, egui::FontFamily::Name("display".into()));
                    ui.painter().text(
                        pos,
                        egui::Align2::CENTER_CENTER,
                        "MinePro",
                        font,
                        Color32::from_rgb(250, 247, 255),
                    );
                }
            });
        });

        if let Some(id) = stop_id {
            if let Some(Some(pid)) = self.running_pids.get(&id).copied() {
                minecraft::kill_process(pid);
                self.status_banner = Some("Stopping Minecraft process...".to_string());
            }
        }

        if let Some(idx) = launch_idx {
            if let Some(account) = self.config.active_account_opt().cloned() {
                let inst = self.instances[idx].clone();
                self.running_pids.insert(inst.id.clone(), None);
                self.status_banner = Some(format!("Preparing {}...", inst.name));
                minecraft::launch_instance(
                    inst,
                    account,
                    self.config.msa_client_id.clone(),
                    self.config.default_java_path.clone(),
                    self.config.auto_download_java,
                    self.storage.clone(),
                    self.manifest.clone(),
                    self.tx.clone(),
                );
            } else {
                self.status_banner = Some(
                    "Account required to launch! Add an offline username or sign in with Microsoft."
                        .to_string(),
                );
                self.switch_tab(ctx, NavTab::Accounts);
            }
        }
    }

    fn render_manage_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Manage Instance").size(22.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Self::primary_button(ui, "mgr_create", "+ New Instance").clicked() {
                    self.open_new_modal(ctx);
                }
            });
        });

        if self.instances.is_empty() {
            ui.add_space(16.0);
            ui.label(
                RichText::new("No instances yet. Create an instance first to manage mods, shaders, packs, servers, and worlds.")
                    .color(TEXT_MUTED),
            );
            return;
        }

        let selected_idx = self
            .selected_instance_id
            .as_deref()
            .and_then(|id| self.instances.iter().position(|i| i.id == id))
            .unwrap_or(0);
        self.selected_instance_id = Some(self.instances[selected_idx].id.clone());
        let inst = self.instances[selected_idx].clone();
        let game_dir = self.storage.game_dir(&inst.id);

        ui.add_space(8.0);
        egui::Frame::none()
            .fill(SURFACE_BG)
            .rounding(Rounding::same(10.0))
            .stroke(ui.ctx().style().visuals.window_stroke)
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 24.0).max(260.0));
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Instance:").color(TEXT_MUTED).strong());
                    egui::ComboBox::from_id_salt("manage_inst_select")
                        .selected_text(format!(
                            "{} (MC {} • {})",
                            inst.name,
                            inst.mc_version,
                            inst.loader.label()
                        ))
                        .width(280.0)
                        .show_ui(ui, |ui| {
                            for item in &self.instances {
                                ui.selectable_value(
                                    &mut self.selected_instance_id,
                                    Some(item.id.clone()),
                                    format!(
                                        "{} (MC {} • {})",
                                        item.name,
                                        item.mc_version,
                                        item.loader.label()
                                    ),
                                );
                            }
                        });
                    if ui.button("Edit Settings").clicked() {
                        self.editing_instance_idx = Some(selected_idx);
                        self.edit_modal_open_time = ctx.input(|i| i.time);
                    }
                    if ui.button("Open Folder").clicked() {
                        open_folder_in_explorer(&game_dir);
                    }
                });
            });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for sub in ManageSubTab::ALL {
                let sel = self.manage_sub_tab == sub;
                if ui.selectable_label(sel, sub.label()).clicked() {
                    self.manage_sub_tab = sub;
                }
            }
        });
        ui.add_space(8.0);

        // Handle Drag & Drop files into the active sub-tab folder
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() && matches!(
            self.manage_sub_tab,
            ManageSubTab::Mods | ManageSubTab::Shaders | ManageSubTab::ResourcePacks
        ) {
            let dest_dir = game_dir.join(self.manage_sub_tab.folder_name());
            let _ = fs::create_dir_all(&dest_dir);
            let mut added = 0usize;
            for f in dropped {
                if let Some(src_path) = f.path {
                    if let Some(fname) = src_path.file_name() {
                        if fs::copy(&src_path, dest_dir.join(fname)).is_ok() {
                            added += 1;
                        }
                    }
                }
            }
            if added > 0 {
                self.status_banner = Some(format!(
                    "Added {added} file(s) to {}/{}!",
                    inst.name,
                    self.manage_sub_tab.folder_name()
                ));
            }
        }

        if self.manage_sub_tab == ManageSubTab::Servers {
            let servers_dat = game_dir.join("servers.dat");
            egui::Frame::none()
                .fill(CARD_BG)
                .rounding(Rounding::same(12.0))
                .stroke(ui.ctx().style().visuals.window_stroke)
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.set_width((ui.available_width() - 32.0).max(260.0));
                    ui.label(RichText::new("Saved Servers").strong().size(15.0));
                    ui.add_space(4.0);
                    let status = if servers_dat.is_file() {
                        "servers.dat found — multiplayer servers are saved in this instance."
                    } else {
                        "No servers.dat yet. Add servers inside Minecraft Multiplayer or open the instance folder."
                    };
                    ui.label(RichText::new(status).color(TEXT_MUTED).size(12.5));
                    ui.add_space(8.0);
                    if ui.button("Open Instance Folder").clicked() {
                        open_folder_in_explorer(&game_dir);
                    }
                });
            return;
        }

        let target_dir = game_dir.join(self.manage_sub_tab.folder_name());
        let _ = fs::create_dir_all(&target_dir);

        if matches!(
            self.manage_sub_tab,
            ManageSubTab::Mods | ManageSubTab::Shaders | ManageSubTab::ResourcePacks
        ) {
        }

        let mut entries: Vec<std::path::PathBuf> = fs::read_dir(&target_dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();

        egui::ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
            if entries.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "No {} found in this instance yet.",
                        self.manage_sub_tab.label()
                    ))
                    .color(TEXT_MUTED),
                );
                return;
            }
            for path in entries {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let is_disabled = name.ends_with(".disabled");
                let display_name = name.strip_suffix(".disabled").unwrap_or(&name);

                egui::Frame::none()
                    .fill(CARD_BG)
                    .rounding(Rounding::same(9.0))
                    .stroke(ui.ctx().style().visuals.window_stroke)
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 24.0).max(260.0));
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(display_name)
                                    .size(13.0)
                                    .color(if is_disabled { TEXT_MUTED } else { TEXT_PRIMARY }),
                            );
                            if is_disabled {
                                pill_badge(ui, "DISABLED", ORANGE_ACCENT);
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(RichText::new("Delete").color(DANGER)).clicked() {
                                        if path.is_dir() {
                                            let _ = fs::remove_dir_all(&path);
                                        } else {
                                            let _ = fs::remove_file(&path);
                                        }
                                    }
                                    if self.manage_sub_tab == ManageSubTab::Mods && path.is_file() {
                                        let toggle_lbl = if is_disabled { "Enable" } else { "Disable" };
                                        if ui.button(toggle_lbl).clicked() {
                                            let new_name = if is_disabled {
                                                display_name.to_string()
                                            } else {
                                                format!("{name}.disabled")
                                            };
                                            let _ = fs::rename(&path, target_dir.join(new_name));
                                        }
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(5.0);
            }
        });
    }

    fn render_discover_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Discover on Modrinth").size(22.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if Self::primary_button(ui, "modrinth_search", "Search").clicked() {
                    self.modrinth_page = 0;
                    self.trigger_modrinth_search();
                }
                let resp = styled_text_input(
                    ui,
                    &mut self.modrinth_query,
                    "Search mods, modpacks, texture packs, shaders...",
                    280.0,
                );
                if resp.changed() && self.modrinth_query.trim().len() >= 3 {
                    self.modrinth_page = 0;
                    self.trigger_modrinth_search();
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.modrinth_page = 0;
                    self.trigger_modrinth_search();
                }
            });
        });

        if self.modrinth_query.trim().len() >= 3 {
            let q_low = self.modrinth_query.trim().to_lowercase();
            let recs: Vec<String> = self
                .modrinth_hits
                .iter()
                .filter(|h| h.title.to_lowercase().contains(&q_low))
                .take(5)
                .map(|h| h.title.clone())
                .collect();
            if !recs.is_empty() {
                ui.add_space(4.0);
                let mut picked: Option<String> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Suggestions:").size(11.5).color(TEXT_MUTED));
                    for title in recs {
                        if ui.small_button(&title).clicked() {
                            picked = Some(title);
                        }
                    }
                });
                if let Some(t) = picked {
                    self.modrinth_query = t;
                    self.modrinth_page = 0;
                    self.trigger_modrinth_search();
                }
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            for ct in ModrinthContentType::ALL {
                let selected = self.modrinth_type == ct;
                if ui.selectable_label(selected, ct.label()).clicked() {
                    self.modrinth_type = ct;
                    self.modrinth_page = 0;
                    self.trigger_modrinth_search();
                }
            }
        });

        ui.add_space(6.0);
        egui::Frame::none()
            .fill(SURFACE_BG)
            .rounding(Rounding::same(10.0))
            .stroke(ui.ctx().style().visuals.window_stroke)
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 24.0).max(260.0));
                ui.horizontal(|ui| {
                    if self.modrinth_type != ModrinthContentType::Modpack {
                        ui.label(
                            RichText::new("Target:")
                                .size(12.0)
                                .color(TEXT_MUTED)
                                .strong(),
                        );
                        let target_label = self
                            .modrinth_target_instance()
                            .map(|i| format!("{} ({})", i.name, i.mc_version))
                            .unwrap_or_else(|| "Select instance".to_string());
                        egui::ComboBox::from_id_salt("modrinth_target_inst")
                            .selected_text(target_label)
                            .width(190.0)
                            .show_ui(ui, |ui| {
                                for inst in &self.instances {
                                    ui.selectable_value(
                                        &mut self.modrinth_target_instance_id,
                                        Some(inst.id.clone()),
                                        format!(
                                            "{} ({} • {})",
                                            inst.name,
                                            inst.mc_version,
                                            inst.loader.label()
                                        ),
                                    );
                                }
                            });
                        if ui
                            .checkbox(&mut self.modrinth_filter_by_instance, "Match version")
                            .changed()
                        {
                            self.modrinth_page = 0;
                            self.trigger_modrinth_search();
                        }
                    } else {
                        ui.label(
                            RichText::new("Modpacks")
                                .size(12.0)
                                .color(TEXT_MUTED)
                                .strong(),
                        );
                    }

                    // Fixed top-bar pagination (< 1 2 ... last >)
                    let total_pages = (self.modrinth_total_hits.max(1) + 23) / 24;
                    if total_pages > 1 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui
                                .add_enabled(
                                    self.modrinth_page + 1 < total_pages,
                                    egui::Button::new(">").min_size(Vec2::new(26.0, 24.0)),
                                )
                                .clicked()
                            {
                                self.modrinth_page += 1;
                                self.trigger_modrinth_search();
                            }

                            let mut pages_to_show: Vec<u64> = Vec::new();
                            pages_to_show.push(0);
                            if self.modrinth_page > 2 {
                                pages_to_show.push(u64::MAX);
                            }
                            let start = self.modrinth_page.saturating_sub(1).max(1);
                            let end = (self.modrinth_page + 1).min(total_pages.saturating_sub(2));
                            for p in start..=end {
                                pages_to_show.push(p);
                            }
                            if self.modrinth_page + 2 < total_pages.saturating_sub(1) {
                                pages_to_show.push(u64::MAX);
                            }
                            if total_pages > 1 {
                                pages_to_show.push(total_pages - 1);
                            }
                            pages_to_show.dedup();
                            pages_to_show.reverse(); // right_to_left

                            for p in pages_to_show {
                                if p == u64::MAX {
                                    ui.label(RichText::new("..").color(TEXT_MUTED).size(11.0));
                                } else {
                                    let is_cur = p == self.modrinth_page;
                                    let accent = ui.ctx().style().visuals.hyperlink_color;
                                    let btn = egui::Button::new(
                                        RichText::new(format!("{}", p + 1))
                                            .size(11.5)
                                            .color(if is_cur { Color32::WHITE } else { TEXT_PRIMARY })
                                            .strong(),
                                    )
                                    .fill(if is_cur { accent } else { CARD_BG })
                                    .rounding(Rounding::same(12.0))
                                    .min_size(Vec2::new(26.0, 24.0));
                                    if ui.add(btn).clicked() && !is_cur {
                                        self.modrinth_page = p;
                                        self.trigger_modrinth_search();
                                    }
                                }
                            }

                            if ui
                                .add_enabled(
                                    self.modrinth_page > 0,
                                    egui::Button::new("<").min_size(Vec2::new(26.0, 24.0)),
                                )
                                .clicked()
                            {
                                self.modrinth_page -= 1;
                                self.trigger_modrinth_search();
                            }
                        });
                    }
                });
            });

        ui.add_space(10.0);

        if self.modrinth_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Searching Modrinth...").color(TEXT_MUTED));
            });
            return;
        }
        if let Some(err) = &self.modrinth_error {
            ui.label(RichText::new(err).color(DANGER));
            return;
        }

        let installed_files: Vec<String> = if self.modrinth_type != ModrinthContentType::Modpack {
            if let Some(inst) = self.modrinth_target_instance() {
                let sub = match self.modrinth_type {
                    ModrinthContentType::Mod => "mods",
                    ModrinthContentType::ResourcePack => "resourcepacks",
                    ModrinthContentType::Shader => "shaderpacks",
                    ModrinthContentType::Modpack => "",
                };
                fs::read_dir(self.storage.game_dir(&inst.id).join(sub))
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_lowercase())
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let mut install_hit: Option<ModrinthHit> = None;
        egui::ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
            let avail_w = ui.available_width();
            let cols = 3usize;
            let card_w = ((avail_w - 24.0) / cols as f32).max(220.0);

            for chunk in self.modrinth_hits.chunks(cols) {
                ui.horizontal(|ui| {
                    for hit in chunk {
                        let hov_id = Id::new(("mr_hit_hov", &hit.project_id));
                        let hov_prev =
                            ctx.memory(|m| m.data.get_temp::<bool>(hov_id).unwrap_or(false));
                        let hov_t = ctx.animate_bool_with_time(hov_id, hov_prev, 0.14);

                        let resp = egui::Frame::none()
                            .fill(lerp_color(CARD_BG, CARD_HOVER_BG, hov_t * 0.75))
                            .rounding(Rounding::same(12.0))
                            .stroke(Stroke::new(
                                1.0_f32,
                                lerp_color(
                                    ctx.style().visuals.window_stroke.color,
                                    ctx.style().visuals.hyperlink_color,
                                    hov_t * 0.85,
                                ),
                            ))
                            .inner_margin(egui::Margin::same(12.0))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 26.0);
                                ui.set_min_height(172.0);
                                ui.vertical(|ui| {
                                    // Top Row: Mod/Modpack Logo + Title + Author/Downloads
                                    ui.horizontal(|ui| {
                                        if let Some(tex) = self.modrinth_icons.get(&hit.project_id) {
                                            ui.add(
                                                egui::Image::new((tex.id(), Vec2::splat(44.0)))
                                                    .rounding(Rounding::same(8.0)),
                                            );
                                        } else {
                                            egui::Frame::none()
                                                .fill(SURFACE_BG)
                                                .rounding(Rounding::same(8.0))
                                                .stroke(ctx.style().visuals.window_stroke)
                                                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                                                .show(ui, |ui| {
                                                    let ch = hit
                                                        .title
                                                        .chars()
                                                        .next()
                                                        .unwrap_or('M')
                                                        .to_uppercase()
                                                        .to_string();
                                                    ui.label(
                                                        RichText::new(ch)
                                                            .color(EMERALD)
                                                            .strong()
                                                            .size(16.0),
                                                    );
                                                    });
                                        }
                                        ui.vertical(|ui| {
                                            let title_short = sanitize_ascii_preview(&hit.title, 26);
                                            ui.label(
                                                RichText::new(title_short)
                                                    .strong()
                                                    .size(14.0)
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "by {} | {}",
                                                    sanitize_ascii_preview(&hit.author, 14),
                                                    format_downloads(hit.downloads)
                                                ))
                                                .color(EMERALD)
                                                .size(11.0),
                                            );
                                            });
                                        });

                                    ui.add_space(6.0);
                                    let desc = sanitize_ascii_preview(&hit.description, 78);
                                    ui.label(RichText::new(desc).color(TEXT_MUTED).size(11.5));

                                    ui.add_space(6.0);
                                    if !hit.categories.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            for cat in hit.categories.iter().take(2) {
                                                ui.label(
                                                    RichText::new(cat)
                                                        .size(11.0)
                                                        .color(TEXT_MUTED),
                                                );
                                            }
                                            });
                                    }

                                    ui.add_space(8.0);
                                    let is_installed = self.modrinth_type
                                        != ModrinthContentType::Modpack
                                        && !installed_files.is_empty()
                                        && {
                                            let slug_l = hit.slug.to_lowercase();
                                            let title_l = hit.title.to_lowercase().replace(' ', "");
                                            installed_files.iter().any(|f| {
                                                let f_norm = f.replace(['-', '_', ' '], "");
                                                f.contains(&slug_l)
                                                    || (!title_l.is_empty()
                                                        && f_norm.contains(&title_l))
                                            })
                                        };
                                    ui.horizontal(|ui| {
                                        if is_installed {
                                            let upg_btn = egui::Button::new(
                                                RichText::new("Upgrade")
                                                    .color(Color32::WHITE)
                                                    .strong(),
                                            )
                                            .fill(BLUE_ACCENT)
                                            .rounding(Rounding::same(8.0))
                                            .min_size(Vec2::new(82.0, 32.0));
                                            if ui.add(upg_btn).clicked() {
                                                install_hit = Some(hit.clone());
                                            }
                                            pill_badge(ui, "Installed", ui.ctx().style().visuals.hyperlink_color);
                                        } else if Self::primary_button(
                                            ui,
                                            &format!("mr_inst_{}", hit.project_id),
                                            "Install",
                                        )
                                        .clicked()
                                        {
                                            install_hit = Some(hit.clone());
                                        }
                                        if ui.button("Web").clicked() {
                                            let _ = open::that(format!(
                                                "https://modrinth.com/project/{}",
                                                hit.slug
                                            ));
                                        }
                                        });
                                    });
                            });
                        ctx.memory_mut(|m| m.data.insert_temp(hov_id, resp.response.hovered()));
                    }
                });
                ui.add_space(10.0);
            }
        });

        if let Some(hit) = install_hit {
            let pid = hit.project_id.clone();
            let title = hit.title.clone();
            self.modrinth_install_modal = Some(ModrinthInstallModal {
                hit,
                content_type: self.modrinth_type,
                versions: None,
                selected_idx: 0,
                custom_name: title,
                compatible_only: self.modrinth_type != ModrinthContentType::Modpack,
                open_time: ctx.input(|i| i.time),
            });
            modrinth::fetch_project_versions(pid, self.tx.clone());
        }
    }

    fn render_accounts_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Accounts & Profiles").size(22.0).strong());
        ui.label(
            RichText::new("A player account (Offline username or Online Microsoft account) is required to launch Minecraft.")
                .color(TEXT_MUTED)
                .size(13.0),
        );
        ui.add_space(12.0);

        let mut set_active: Option<String> = None;
        let mut remove_idx: Option<usize> = None;

        egui::ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
            let total_w = ui.available_width();

            ui.columns(2, |cols| {
                // Card 1: Offline Account Card
                cols[0].vertical(|ui| {
                    egui::Frame::none()
                        .fill(SURFACE_BG)
                        .rounding(Rounding::same(12.0))
                        .stroke(ui.ctx().style().visuals.window_stroke)
                        .inner_margin(egui::Margin::same(16.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(185.0);
                            ui.vertical(|ui| {
                                let accent = ui.ctx().style().visuals.hyperlink_color;
                                pill_badge(ui, "OFFLINE ACCOUNT", accent);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Offline Player Name")
                                        .strong()
                                        .size(16.0)
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new("Enter a required player name (3-16 characters) for offline/LAN play.")
                                        .color(TEXT_MUTED)
                                        .size(12.0),
                                );
                                ui.add_space(10.0);
                                let resp = styled_text_input(
                                    ui,
                                    &mut self.new_offline_username,
                                    "Enter player username...",
                                    ui.available_width(),
                                );
                                if resp.changed() {
                                    self.offline_error = None;
                                }
                                if let Some(err) = &self.offline_error {
                                    ui.label(RichText::new(err).color(DANGER).size(11.5));
                                } else {
                                    ui.add_space(4.0);
                                }
                                ui.add_space(6.0);
                                if Self::primary_button(
                                    ui,
                                    "acct_add_offline",
                                    "+ Add Offline Account",
                                )
                                .clicked()
                                {
                                    let clean = self.new_offline_username.trim().to_string();
                                    if clean.len() < 3 || clean.len() > 16 || clean.contains(' ') {
                                        self.offline_error = Some(
                                            "Username must be 3-16 characters with no spaces."
                                                .to_string(),
                                        );
                                    } else {
                                        let acct = AccountProfile::offline(&clean);
                                        self.config.active_account_id = Some(acct.id.clone());
                                        self.config.accounts.push(acct);
                                        self.new_offline_username.clear();
                                        self.offline_error = None;
                                        self.storage.save_config(&self.config);
                                        self.status_banner =
                                            Some(format!("Offline account '{clean}' selected!"));
                                    }
                                }
                            });
                        });
                });

                // Card 2: Online Microsoft Account Card
                cols[1].vertical(|ui| {
                    egui::Frame::none()
                        .fill(SURFACE_BG)
                        .rounding(Rounding::same(12.0))
                        .stroke(ui.ctx().style().visuals.window_stroke)
                        .inner_margin(egui::Margin::same(16.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(185.0);
                            ui.vertical(|ui| {
                                pill_badge(ui, "PREMIUM MICROSOFT", BLUE_ACCENT);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Sign in with Microsoft")
                                        .strong()
                                        .size(16.0)
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new("Opens Microsoft sign-in in your browser with your auto-filled code and adds your account automatically.")
                                        .color(TEXT_MUTED)
                                        .size(12.0),
                                );
                                ui.add_space(20.0);
                                let ms_btn = egui::Button::new(
                                    RichText::new("Sign in with Microsoft")
                                        .color(Color32::WHITE)
                                        .strong(),
                                )
                                .fill(BLUE_ACCENT)
                                .rounding(Rounding::same(8.0))
                                .min_size(Vec2::new(200.0, 36.0));
                                let resp = ui.add(ms_btn);
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    self.msa_modal_open_time = ui.ctx().input(|i| i.time);
                                    self.show_msa_modal = true;
                                    self.msa_logging_in = true;
                                    self.msa_device_code = None;
                                    self.msa_cancel.store(false, Ordering::Relaxed);
                                    auth::start_microsoft_device_login(
                                        self.config.msa_client_id.clone(),
                                        self.msa_cancel.clone(),
                                        self.tx.clone(),
                                    );
                                }
                            });
                        });
                });
            });

            ui.add_space(18.0);
            ui.label(RichText::new("Saved Accounts").strong().size(17.0));
            ui.add_space(8.0);

            if self.config.accounts.is_empty() {
                egui::Frame::none()
                    .fill(SURFACE_BG)
                    .rounding(Rounding::same(10.0))
                    .stroke(ui.ctx().style().visuals.window_stroke)
                    .inner_margin(egui::Margin::same(18.0))
                    .show(ui, |ui| {
                        ui.set_width((total_w - 30.0).max(200.0));
                        ui.label(
                            RichText::new("No accounts saved yet. Add an Offline username or sign in with Microsoft above.")
                                .color(TEXT_MUTED),
                        );
                    });
            } else {
                for (idx, acct) in self.config.accounts.iter().enumerate() {
                    let is_active =
                        self.config.active_account_id.as_deref() == Some(acct.id.as_str());
                    let act_t = ui.ctx().animate_bool_with_time(
                        Id::new(("acct_sel", &acct.id)),
                        is_active,
                        0.18,
                    );
                    let theme_accent = ui.ctx().style().visuals.hyperlink_color;
                    let accent = if acct.is_offline {
                        theme_accent
                    } else {
                        BLUE_ACCENT
                    };

                    egui::Frame::none()
                        .fill(CARD_BG)
                        .rounding(Rounding::same(10.0))
                        .stroke(Stroke::new(
                            1.0_f32 + 0.6_f32 * act_t,
                            lerp_color(ui.ctx().style().visuals.window_stroke.color, accent, act_t),
                        ))
                        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                        .show(ui, |ui| {
                            ui.set_width((total_w - 30.0).max(200.0));
                            ui.horizontal(|ui| {
                                let avatar_bg = Color32::from_rgba_unmultiplied(
                                    accent.r(),
                                    accent.g(),
                                    accent.b(),
                                    36,
                                );
                                egui::Frame::none()
                                    .fill(avatar_bg)
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(egui::Margin::symmetric(11.0, 8.0))
                                    .show(ui, |ui| {
                                        let initial = acct
                                            .username
                                            .chars()
                                            .next()
                                            .unwrap_or('M')
                                            .to_uppercase()
                                            .to_string();
                                        ui.label(
                                            RichText::new(initial).color(accent).strong().size(16.0),
                                        );
                                        });
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&acct.username).strong().size(15.0));
                                        pill_badge(
                                            ui,
                                            if acct.is_offline { "OFFLINE" } else { "ONLINE" },
                                            accent,
                                        );
                                        });
                                    ui.label(
                                        RichText::new(format!("UUID: {}", acct.uuid))
                                            .color(TEXT_MUTED)
                                            .size(11.0),
                                    );
                                    });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .button(RichText::new("Remove").color(DANGER))
                                            .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                        if is_active {
                                            pill_badge(ui, "ACTIVE", accent);
                                        } else if ui.button("Use Account").clicked() {
                                            set_active = Some(acct.id.clone());
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(8.0);
                }
            }
        });

        if let Some(id) = set_active {
            self.config.active_account_id = Some(id);
            self.storage.save_config(&self.config);
        }
        if let Some(idx) = remove_idx {
            let removed = self.config.accounts.remove(idx);
            if self.config.active_account_id.as_deref() == Some(removed.id.as_str()) {
                self.config.active_account_id =
                    self.config.accounts.first().map(|a| a.id.clone());
            }
            self.storage.save_config(&self.config);
        }
    }

    fn render_settings_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Settings").size(22.0).strong());
        ui.add_space(12.0);

        egui::ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
            let card_w = (ui.available_width() - 36.0).max(260.0);

            // Card 1: Java Runtime (refined)
            let accent = ui.ctx().style().visuals.hyperlink_color;
            egui::Frame::none()
                .fill(SURFACE_BG)
                .rounding(Rounding::same(12.0))
                .stroke(ui.ctx().style().visuals.window_stroke)
                .inner_margin(egui::Margin::same(18.0))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Java Runtime").strong().size(16.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Re-Verify").clicked() {
                                self.detected_javas = java_mgr::detect_all_javas(&self.storage);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if ui
                        .checkbox(
                            &mut self.config.auto_download_java,
                            "Automatically download required Java",
                        )
                        .changed()
                    {
                        self.storage.save_config(&self.config);
                    }

                    if !self.detected_javas.is_empty() {
                        ui.add_space(6.0);
                        let mut majors: Vec<u32> = self.detected_javas.iter().map(|(_, m)| *m).collect();
                        majors.sort_unstable();
                        majors.dedup();
                        ui.horizontal_wrapped(|ui| {
                            for major in majors {
                                pill_badge(ui, &format!("Java {major} Ready"), accent);
                            }
                        });
                    }
                });

            ui.add_space(12.0);

            // Card 2: Memory & Performance
            egui::Frame::none()
                .fill(SURFACE_BG)
                .rounding(Rounding::same(12.0))
                .stroke(ui.ctx().style().visuals.window_stroke)
                .inner_margin(egui::Margin::same(18.0))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.label(
                        RichText::new("Default Memory & Performance")
                            .strong()
                            .size(16.0),
                    );
                    ui.label(
                        RichText::new("Default RAM allocated when creating new Minecraft instances.")
                            .color(TEXT_MUTED)
                            .size(12.0),
                    );
                    ui.add_space(10.0);
                    if render_memory_selector(
                        ui,
                        "settings_default_ram",
                        &mut self.config.default_memory_mb,
                    ) {
                        self.storage.save_config(&self.config);
                    }
                });

            ui.add_space(12.0);

            // Card 3: Storage & Launcher Data
            egui::Frame::none()
                .fill(SURFACE_BG)
                .rounding(Rounding::same(12.0))
                .stroke(ui.ctx().style().visuals.window_stroke)
                .inner_margin(egui::Margin::same(18.0))
                .show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.label(RichText::new("Storage & Folders").strong().size(16.0));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{}", self.storage.root_dir.display()))
                            .color(TEXT_MUTED)
                            .size(12.0),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Open Launcher Data Folder").clicked() {
                            open_folder_in_explorer(&self.storage.root_dir);
                        }
                        ui.label(
                            RichText::new(format!("{}", self.storage.root_dir.display()))
                                .color(TEXT_MUTED)
                                .size(12.0),
                        );
                        if ui.button("Open Instances Folder").clicked() {
                            open_folder_in_explorer(&self.storage.root_dir.join("instances"));
                        }
                    });
                });
        });
    }

    fn render_console_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Live Game & Launcher Logs").size(22.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    self.logs.clear();
                }
                if ui.button("Copy All").clicked() {
                    ui.ctx().copy_text(self.logs.join("\n"));
                    self.status_banner = Some("Copied all logs to clipboard.".to_string());
                }
                if ui.button("Save Log").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("minepro-log.txt")
                        .save_file()
                    {
                        let _ = fs::write(path, self.logs.join("\n"));
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.log_filter)
                        .hint_text("Filter logs...")
                        .desired_width(180.0),
                );
            });
        });
        ui.add_space(8.0);

        let filter = self.log_filter.to_lowercase();
        egui::Frame::none()
            .fill(SIDEBAR_BG)
            .rounding(Rounding::same(10.0))
            .stroke(ui.ctx().style().visuals.window_stroke)
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for line in &self.logs {
                            if !filter.is_empty() && !line.to_lowercase().contains(&filter) {
                                continue;
                            }
                            let color = if line.contains("[ERR]")
                                || line.contains("ERROR")
                                || line.contains("Exception")
                            {
                                DANGER
                            } else if line.contains("WARN") {
                                Color32::from_rgb(0xf5, 0x9e, 0x0b)
                            } else if line.starts_with("[MinePro]") {
                                EMERALD
                            } else {
                                TEXT_PRIMARY
                            };
                            ui.label(RichText::new(line).monospace().size(12.0).color(color));
                        }
                    });
            });
    }

    fn start_startup_verification(tx: Sender<WorkerEvent>, root_dir: std::path::PathBuf) {
        std::thread::spawn(move || {
            let _ = tx.send(WorkerEvent::StartupProgress(
                0.25,
                "Verifying launcher directories...".to_string(),
            ));
            for sub in ["instances", "versions", "libraries", "assets", "java", "mc-install", "themes"] {
                let _ = std::fs::create_dir_all(root_dir.join(sub));
            }
            std::thread::sleep(std::time::Duration::from_millis(220));

            let _ = tx.send(WorkerEvent::StartupProgress(
                0.60,
                "Checking cloud manifest...".to_string(),
            ));
            // Replace with your custom domain's manifest URL when your website is live
            const CLOUD_MANIFEST_URL: &str = "https://github.com/nsaOG/mineprodownload/releases/latest/download/manifest.json";
            if let Ok(resp) = ureq::get(CLOUD_MANIFEST_URL)
                .timeout(std::time::Duration::from_secs(3))
                .call()
            {
                if let Ok(manifest) = resp.into_json::<serde_json::Value>() {
                    // Auto-update check: if manifest has a newer "version" and "exe_url", download & relaunch
                    if let (Some(remote_ver), Some(exe_url)) = (
                        manifest.get("version").and_then(|v| v.as_str()),
                        manifest.get("exe_url").and_then(|v| v.as_str()),
                    ) {
                        if remote_ver != env!("CARGO_PKG_VERSION") {
                            let _ = tx.send(WorkerEvent::StartupProgress(
                                0.75,
                                format!("Updating MinePro to v{remote_ver}..."),
                            ));
                            if let Ok(current_exe) = std::env::current_exe() {
                                let new_exe = current_exe.with_extension("exe.new");
                                if let Ok(r) = ureq::get(exe_url).call() {
                                    let mut buf = Vec::new();
                                    if std::io::Read::read_to_end(&mut r.into_reader(), &mut buf)
                                        .is_ok()
                                        && buf.len() > 5_000_000
                                        && buf.starts_with(b"MZ")
                                        && std::fs::write(&new_exe, &buf).is_ok()
                                    {
                                        let cur_s = current_exe.to_string_lossy().replace('\'', "''");
                                        let new_s = new_exe.to_string_lossy().replace('\'', "''");
                                        let ps = format!(
                                            "Start-Sleep -Seconds 1; Move-Item -Force '{new_s}' '{cur_s}'; Start-Process '{cur_s}'"
                                        );
                                        let _ = std::process::Command::new("powershell")
                                            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                                            .spawn();
                                        std::process::exit(0);
                                    }
                                }
                            }
                        }
                    }

                    if let Some(files) = manifest.get("files").and_then(|f| f.as_array()) {
                        for entry in files {
                            if let (Some(rel), Some(url)) = (
                                entry.get("path").and_then(|v| v.as_str()),
                                entry.get("url").and_then(|v| v.as_str()),
                            ) {
                                let dest = root_dir.join(rel);
                                if !dest.exists() {
                                    if let Some(parent) = dest.parent() {
                                        let _ = std::fs::create_dir_all(parent);
                                    }
                                    if let Ok(r) = ureq::get(url).call() {
                                        let mut buf = Vec::new();
                                        if std::io::Read::read_to_end(&mut r.into_reader(), &mut buf)
                                            .is_ok()
                                        {
                                            let _ = std::fs::write(&dest, &buf);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let _ = tx.send(WorkerEvent::StartupProgress(
                1.0,
                "Ready!".to_string(),
            ));
            std::thread::sleep(std::time::Duration::from_millis(160));
            let _ = tx.send(WorkerEvent::StartupFinished);
        });
    }

    fn render_modals(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let (accent, _, _, _, border_col, text_on_accent) = self.active_palette();

        if self.show_new_modal
            || self.editing_instance_idx.is_some()
            || self.modrinth_install_modal.is_some()
        {
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("modal_dim_backdrop"))
                .fixed_pos(screen.min)
                .order(egui::Order::Middle)
                .interactable(false)
                .show(ctx, |ui| {
                    ui.painter().rect_filled(
                        screen,
                        Rounding::ZERO,
                        Color32::from_rgba_unmultiplied(6, 9, 16, 175),
                    );
                });
        }

        if self.show_theme_modal {
            let t = ((now - self.theme_modal_open_time) / 0.15).clamp(0.0, 1.0) as f32;
            if t < 1.0 {
                ctx.request_repaint();
            }
            let eased = 1.0 - (1.0 - t).powi(3);
            let mut open = true;
            let mut done_clicked = false;
            let mut changed = false;

            let resp = egui::Window::new("Theme & Appearance")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, (1.0 - eased) * 14.0])
                .show(ctx, |ui| {
                    ui.set_opacity(eased);
                    ui.set_min_width(430.0);

                    ui.label(RichText::new("Theme Preset").strong());
                    ui.add_space(4.0);
                    let presets = [
                        ("dark", "Dark", Color32::from_rgb(0x1e, 0x29, 0x3b)),
                        ("light", "Light", Color32::from_rgb(0xf8, 0xfa, 0xfc)),
                        ("bluish", "Blue", Color32::from_rgb(0x3b, 0x82, 0xf6)),
                        ("gray", "Gray", Color32::from_rgb(0x9c, 0xa3, 0xaf)),
                        ("greenish", "Green", Color32::from_rgb(0x1b, 0xd9, 0x6a)),
                        ("custom", "Custom", Color32::from_rgb(
                            self.config.custom_theme_rgb[0],
                            self.config.custom_theme_rgb[1],
                            self.config.custom_theme_rgb[2],
                        )),
                    ];
                    ui.horizontal_wrapped(|ui| {
                        for (id, label, col) in presets {
                            let selected = self.config.theme_id == id;
                            let btn = egui::Button::new(
                                RichText::new(label)
                                    .color(if selected { Color32::BLACK } else { TEXT_PRIMARY })
                                    .strong(),
                            )
                            .fill(if selected { col } else { CARD_BG })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if selected { col } else { BORDER_SUBTLE },
                            ))
                            .rounding(Rounding::same(8.0));
                            if ui.add(btn).clicked() {
                                self.config.theme_id = id.to_string();
                                changed = true;
                            }
                        }
                    });

                    if self.config.theme_id == "custom" {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label("Selection Color:");
                            if ui.color_edit_button_srgb(&mut self.config.custom_theme_rgb).changed() {
                                changed = true;
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Background / Filler Color:");
                            if ui.color_edit_button_srgb(&mut self.config.custom_bg_rgb).changed() {
                                changed = true;
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Border Color:");
                            if ui.color_edit_button_srgb(&mut self.config.custom_border_rgb).changed() {
                                changed = true;
                            }
                        });
                    }

                    ui.add_space(14.0);
                    if Self::primary_button(ui, "modal_theme_done", "Done").clicked() {
                        done_clicked = true;
                    }
                });

            if changed {
                self.storage.save_config(&self.config);
            }
            if done_clicked
                || !open
                || (now - self.theme_modal_open_time > 0.1
                    && resp.as_ref().is_some_and(|r| r.response.clicked_elsewhere())
                    && !ctx.memory(|m| m.any_popup_open()))
            {
                self.show_theme_modal = false;
            }
        }

        if self.show_new_modal {
            let t = ((now - self.new_modal_open_time) / 0.15).clamp(0.0, 1.0) as f32;
            if t < 1.0 {
                ctx.request_repaint();
            }
            let eased = 1.0 - (1.0 - t).powi(3);

            let mut open = true;
            let mut refresh_new_loader = false;
            egui::Window::new("Create New Instance")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, (1.0 - eased) * 14.0])
                .show(ctx, |ui| {
                    ui.set_opacity(eased);
                    ui.set_min_width(410.0);
                    ui.label(RichText::new("Instance Name").strong());
                    styled_text_input(ui, &mut self.new_name, "e.g. Survival SMP", 390.0);

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Minecraft Version");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.checkbox(&mut self.show_snapshots, "Show Snapshots");
                        });
                    });
                    let mut mc_or_loader_changed = false;

                    if let Some(manifest) = &self.manifest {
                        egui::ComboBox::from_id_salt("new_mc_ver")
                            .selected_text(&self.new_version)
                            .width(390.0)
                            .show_ui(ui, |ui| {
                                for v in manifest
                                    .versions
                                    .iter()
                                    .filter(|v| self.show_snapshots || v.version_type == "release")
                                    .take(120)
                                {
                                    if ui
                                        .selectable_value(
                                            &mut self.new_version,
                                            v.id.clone(),
                                            format!("{} ({})", v.id, v.version_type),
                                        )
                                        .changed()
                                    {
                                        mc_or_loader_changed = true;
                                    }
                                }
                            });
                    } else if styled_text_input(
                        ui,
                        &mut self.new_version,
                        "e.g. 1.21.4 or 26.2",
                        390.0,
                    )
                    .changed()
                    {
                        mc_or_loader_changed = true;
                    }

                    let req_java = java_mgr::required_java_major(&self.new_version);
                    ui.label(
                        RichText::new(format!("Requires Java {req_java} (auto-installed if missing)"))
                            .size(11.5)
                            .color(BLUE_ACCENT),
                    );

                    ui.add_space(8.0);
                    ui.label("Mod Loader");
                    ui.horizontal_wrapped(|ui| {
                        for loader in ModLoader::ALL {
                            if ui
                                .selectable_value(&mut self.new_loader, loader, loader.label())
                                .changed()
                            {
                                mc_or_loader_changed = true;
                            }
                        }
                    });

                    if mc_or_loader_changed {
                        self.new_loader_version.clear();
                    }

                    if self.new_loader != ModLoader::Vanilla {
                        let (_, refresh) = Self::render_loader_version_picker(
                            &self.loader_versions_cache,
                            &self.loader_versions_loading,
                            ui,
                            "new_loader_ver",
                            &self.new_version,
                            self.new_loader,
                            &mut self.new_loader_version,
                            390.0,
                        );
                        refresh_new_loader = refresh;
                    }

                    ui.add_space(10.0);
                    render_memory_selector(ui, "new_inst_ram", &mut self.new_memory_mb);

                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.show_new_modal = false;
                        }
                        if ui.button("Import .mrpack").clicked() {
                            self.show_new_modal = false;
                            self.trigger_import_mrpack();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if Self::primary_button(ui, "modal_create_inst", "Create Instance")
                                .clicked()
                            {
                                let name = if self.new_name.trim().is_empty() {
                                    format!("{} {}", self.new_loader.label(), self.new_version)
                                } else {
                                    self.new_name.trim().to_string()
                                };
                                let mut inst = Instance::new(
                                    name,
                                    self.new_version.trim().to_string(),
                                    self.new_loader,
                                    self.new_memory_mb,
                                );
                                inst.loader_version = self.new_loader_version.trim().to_string();
                                let _ = self.storage.ensure_instance_dirs(&inst.id);
                                self.selected_instance_id = Some(inst.id.clone());
                                self.modrinth_target_instance_id = Some(inst.id.clone());
                                self.instances.push(inst);
                                self.storage.save_instances(&self.instances);
                                self.show_new_modal = false;
                                self.switch_tab(ctx, NavTab::Home);
                            }
                        });
                    });
                });
            let new_ver = self.new_version.clone();
            self.ensure_loader_versions(&new_ver, self.new_loader, refresh_new_loader);
            if !open {
                self.show_new_modal = false;
            }
        }

        if let Some(idx) = self.editing_instance_idx {
            if idx < self.instances.len() {
                let t = ((now - self.edit_modal_open_time) / 0.15).clamp(0.0, 1.0) as f32;
                if t < 1.0 {
                    ctx.request_repaint();
                }
                let eased = 1.0 - (1.0 - t).powi(3);

                let mut open = true;
                let mut done_clicked = false;
                let mut changed = false;
                let mut refresh_edit_loader = false;
                let game_dir = self.storage.game_dir(&self.instances[idx].id);
                let cache_ref = &self.loader_versions_cache;
                let loading_ref = &self.loader_versions_loading;

                let resp = egui::Window::new("Instance Settings")
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, (1.0 - eased) * 14.0])
                    .show(ctx, |ui| {
                        ui.set_opacity(eased);
                        ui.set_min_width(430.0);
                        egui::ScrollArea::vertical()
                            .max_height(520.0)
                            .show(ui, |ui| {
                                let inst = &mut self.instances[idx];
                                ui.label(RichText::new("Name").strong());
                                changed |=
                                    styled_text_input(ui, &mut inst.name, "Instance name", 410.0)
                                        .changed();

                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(format!("Mod Loader: {}", inst.loader.label()))
                                        .strong(),
                                );

                                if inst.loader != ModLoader::Vanilla {
                                    ui.add_space(4.0);
                                    let (ver_changed, refresh) = Self::render_loader_version_picker(
                                        cache_ref,
                                        loading_ref,
                                        ui,
                                        "edit_loader_ver",
                                        &inst.mc_version,
                                        inst.loader,
                                        &mut inst.loader_version,
                                        410.0,
                                    );
                                    changed |= ver_changed;
                                    refresh_edit_loader = refresh;
                                }

                                ui.add_space(8.0);
                                ui.label("Custom Java Path (blank = auto-verify & auto-download)");
                                changed |= styled_text_input(
                                    ui,
                                    &mut inst.java_path,
                                    "Auto-selected per Minecraft version",
                                    410.0,
                                )
                                .changed();

                                ui.add_space(8.0);
                                ui.label("Extra JVM Arguments");
                                changed |= styled_text_input(
                                    ui,
                                    &mut inst.jvm_args,
                                    "-XX:+UseG1GC ...",
                                    410.0,
                                )
                                .changed();

                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button("Mods Folder").clicked() {
                                        open_folder_in_explorer(&game_dir.join("mods"));
                                    }
                                    if ui.button("Resource Packs").clicked() {
                                        open_folder_in_explorer(&game_dir.join("resourcepacks"));
                                    }
                                    if ui.button("Shader Packs").clicked() {
                                        open_folder_in_explorer(&game_dir.join("shaderpacks"));
                                    }
                                    });

                                ui.add_space(12.0);
                                if Self::primary_button(ui, "modal_edit_done", "Done").clicked() {
                                    done_clicked = true;
                                }
                            });
                    });
                if done_clicked
                    || (now - self.edit_modal_open_time > 0.1
                        && resp.as_ref().is_some_and(|r| r.response.clicked_elsewhere())
                        && !ctx.memory(|m| m.any_popup_open()))
                {
                    open = false;
                }
                let edit_mc = self.instances[idx].mc_version.clone();
                let edit_loader = self.instances[idx].loader;
                if changed {
                    self.storage.save_instances(&self.instances);
                }
                self.ensure_loader_versions(&edit_mc, edit_loader, refresh_edit_loader);
                if !open {
                    self.editing_instance_idx = None;
                }
            } else {
                self.editing_instance_idx = None;
            }
        }

        // Centered Modrinth Version Selection Popup Modal (Modpacks, Mods, Resource Packs, Shaders)
        if let Some(mut modal) = self.modrinth_install_modal.take() {
            let t = ((now - modal.open_time) / 0.15).clamp(0.0, 1.0) as f32;
            if t < 1.0 {
                ctx.request_repaint();
            }
            let eased = 1.0 - (1.0 - t).powi(3);
            let mut keep_open = true;
            let mut trigger_install: Option<(ModrinthHit, ModrinthContentType, ModrinthVersion, Option<String>)> = None;

            let (_, _, _, surface_bg, border_col, _) = self.active_palette();
            let resp = egui::Window::new("modrinth_ver_modal")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, (1.0 - eased) * 14.0])
                .frame(
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(
                            surface_bg.r(),
                            surface_bg.g(),
                            surface_bg.b(),
                            248,
                        ))
                        .rounding(Rounding::same(14.0))
                        .stroke(Stroke::new(1.2_f32, border_col))
                        .inner_margin(egui::Margin::same(20.0)),
                )
                .show(ctx, |ui| {
                    ui.set_opacity(eased);
                    ui.set_width(500.0);

                    // Modal Header
                    ui.horizontal(|ui| {
                        if let Some(tex) = self.modrinth_icons.get(&modal.hit.project_id) {
                            ui.add(
                                egui::Image::new((tex.id(), Vec2::splat(42.0)))
                                    .rounding(Rounding::same(8.0)),
                            );
                        }
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&modal.hit.title)
                                    .strong()
                                    .size(17.0)
                                    .color(TEXT_PRIMARY),
                            );
                            ui.horizontal(|ui| {
                                pill_badge(ui, modal.content_type.label(), EMERALD);
                                ui.label(
                                    RichText::new(format!("by {}", modal.hit.author))
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                );
                            });
                        });
                    });

                    ui.add_space(12.0);

                    if modal.content_type == ModrinthContentType::Modpack {
                        ui.label(RichText::new("New Instance Name").strong().size(12.5));
                        styled_text_input(
                            ui,
                            &mut modal.custom_name,
                            "Instance name...",
                            496.0,
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Install into Instance:").strong().size(12.5));
                            let target_label = self
                                .modrinth_target_instance()
                                .map(|i| format!("{} ({} • {})", i.name, i.mc_version, i.loader.label()))
                                .unwrap_or_else(|| "Select instance...".to_string());
                            egui::ComboBox::from_id_salt("modal_mr_target_inst")
                                .selected_text(target_label)
                                .width(230.0)
                                .show_ui(ui, |ui| {
                                    for inst in &self.instances {
                                        ui.selectable_value(
                                            &mut self.modrinth_target_instance_id,
                                            Some(inst.id.clone()),
                                            format!(
                                                "{} ({} • {})",
                                                inst.name,
                                                inst.mc_version,
                                                inst.loader.label()
                                            ),
                                        );
                                    }
                                    });
                            ui.checkbox(&mut modal.compatible_only, "Compatible only");
                        });
                        if self.instances.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Create an instance on Home first before installing mods/packs/shaders.")
                                    .size(12.0)
                                    .color(ORANGE_ACCENT),
                            );
                        }
                    }

                    ui.add_space(10.0);
                    ui.label(RichText::new("Select Version to Install").strong().size(13.0));
                    ui.add_space(4.0);

                    let target_inst_opt = self.modrinth_target_instance().cloned();
                    match &modal.versions {
                        None => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("Loading versions from Modrinth...")
                                        .color(TEXT_MUTED),
                                );
                            });
                        }
                        Some(Err(err)) => {
                            ui.label(RichText::new(err).color(DANGER));
                        }
                        Some(Ok(versions)) => {
                            let visible_indices: Vec<usize> = versions
                                .iter()
                                .enumerate()
                                .filter(|(_, v)| {
                                    if !modal.compatible_only
                                        || modal.content_type == ModrinthContentType::Modpack
                                    {
                                        return true;
                                    }
                                    if let Some(ref inst) = target_inst_opt {
                                        let mc_ok = v.game_versions.is_empty()
                                            || v.game_versions.iter().any(|g| g == &inst.mc_version);
                                        let loader_ok = modal.content_type
                                            != ModrinthContentType::Mod
                                            || inst
                                                .loader
                                                .modrinth_slug()
                                                .is_none_or(|slug| v.loaders.iter().any(|l| l == slug));
                                        mc_ok && loader_ok
                                    } else {
                                        true
                                    }
                                })
                                .map(|(i, _)| i)
                                .collect();

                            if visible_indices.is_empty() {
                                ui.label(
                                    RichText::new("No matching versions for this instance. Uncheck 'Compatible only' to see all releases.")
                                        .size(12.0)
                                        .color(ORANGE_ACCENT),
                                );
                            } else {
                                if !visible_indices.contains(&modal.selected_idx) {
                                    modal.selected_idx = visible_indices[0];
                                }
                                egui::ScrollArea::vertical()
                                    .max_height(240.0)
                                    .show(ui, |ui| {
                                        for &v_idx in visible_indices.iter().take(80) {
                                            let ver = &versions[v_idx];
                                            let is_sel = modal.selected_idx == v_idx;
                                            let ver_title = if ver.version_number.trim().is_empty() {
                                                &ver.name
                                            } else {
                                                &ver.version_number
                                            };
                                            let chan_col = match ver.version_type.as_str() {
                                                "beta" => ORANGE_ACCENT,
                                                "alpha" => PURPLE_ACCENT,
                                                _ => EMERALD,
                                            };
                                            let file_mb = ver
                                                .files
                                                .first()
                                                .map(|f| f.size as f64 / 1_048_576.0)
                                                .unwrap_or(0.0);
                                            let mc_list = ver
                                                .game_versions
                                                .iter()
                                                .take(4)
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join(", ");
                                            let loader_list = ver.loaders.join(", ");

                                            let row_resp = egui::Frame::none()
                                                .fill(if is_sel {
                                                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 32)
                                                } else {
                                                    CARD_BG
                                                })
                                                .rounding(Rounding::same(8.0))
                                                .stroke(Stroke::new(
                                                    1.0_f32,
                                                    if is_sel { accent } else { border_col },
                                                ))
                                                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                                                .show(ui, |ui| {
                                                    ui.set_width(464.0);
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(ver_title)
                                                                .strong()
                                                                .size(13.0)
                                                                .color(TEXT_PRIMARY),
                                                        );
                                                        if !ver.version_type.is_empty() {
                                                            pill_badge(
                                                                ui,
                                                                &ver.version_type.to_uppercase(),
                                                                chan_col,
                                                            );
                                                        }
                                                        if file_mb > 0.05 {
                                                            ui.label(
                                                                RichText::new(format!("{file_mb:.1} MB"))
                                                                    .size(11.0)
                                                                    .color(TEXT_MUTED),
                                                            );
                                                        }
                                                        });
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "MC: {mc_list}   •   Loaders: {loader_list}"
                                                        ))
                                                        .size(11.5)
                                                        .color(TEXT_MUTED),
                                                    );
                                                    });
                                            if row_resp.response.interact(Sense::click()).clicked() {
                                                modal.selected_idx = v_idx;
                                            }
                                            ui.add_space(4.0);
                                        }
                                        });
                            }
                        }
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            keep_open = false;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_install = matches!(&modal.versions, Some(Ok(v)) if modal.selected_idx < v.len())
                                && (modal.content_type == ModrinthContentType::Modpack
                                    || self.modrinth_target_instance().is_some());
                            if ui
                                .add_enabled(
                                    can_install,
                                    egui::Button::new(
                                        RichText::new("Install Selected Version")
                                            .color(text_on_accent)
                                            .strong(),
                                    )
                                    .fill(accent)
                                    .rounding(Rounding::same(8.0))
                                    .min_size(Vec2::new(165.0, 32.0)),
                                )
                                .clicked()
                            {
                                if let Some(Ok(ref vers)) = modal.versions {
                                    if let Some(chosen) = vers.get(modal.selected_idx).cloned() {
                                        let cname = if modal.content_type == ModrinthContentType::Modpack
                                        {
                                            Some(modal.custom_name.clone())
                                        } else {
                                            None
                                        };
                                        trigger_install = Some((
                                            modal.hit.clone(),
                                            modal.content_type,
                                            chosen,
                                            cname,
                                        ));
                                        keep_open = false;
                                    }
                                }
                            }
                        });
                    });
                });
            if (now - modal.open_time > 0.1)
                && resp.as_ref().is_some_and(|r| r.response.clicked_elsewhere())
                && !ctx.memory(|m| m.any_popup_open())
            {
                keep_open = false;
            }

            if let Some((hit, ct, chosen, cname)) = trigger_install {
                let target = self.modrinth_target_instance().cloned();
                self.status_banner = Some(format!(
                    "Installing {} ({})...",
                    hit.title, chosen.version_number
                ));
                modrinth::install_modrinth_version(
                    hit,
                    ct,
                    chosen,
                    cname,
                    target,
                    self.storage.clone(),
                    self.config.default_memory_mb,
                    self.tx.clone(),
                );
            }
            if keep_open {
                self.modrinth_install_modal = Some(modal);
            }
        }

        // Centered Modrinth-style "Sign in to Microsoft" Modal with auto-filled browser link
        if self.show_msa_modal {
            let t = ((now - self.msa_modal_open_time) / 0.16).clamp(0.0, 1.0) as f32;
            if t < 1.0 {
                ctx.request_repaint();
            }
            let eased = 1.0 - (1.0 - t).powi(3);

            egui::Window::new("msa_signin_modal")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, (1.0 - eased) * 14.0])
                .frame(
                    egui::Frame::none()
                        .fill(SURFACE_BG)
                        .rounding(Rounding::same(14.0))
                        .stroke(ctx.style().visuals.window_stroke)
                        .inner_margin(egui::Margin::same(26.0)),
                )
                .show(ctx, |ui| {
                    ui.set_opacity(eased);
                    ui.set_width(380.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Sign in to Microsoft")
                                .strong()
                                .size(21.0)
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(10.0);

                        if let Some((code, auto_url)) = &self.msa_device_code {
                            ui.label(
                                RichText::new("We opened the Microsoft sign-in page in your browser.\nFinish there and you'll be brought back automatically.")
                                    .color(TEXT_MUTED)
                                    .size(12.5),
                            );
                            ui.add_space(14.0);
                            let open_again = egui::Button::new(
                                RichText::new("Open in browser again")
                                    .color(Color32::WHITE)
                                    .strong(),
                            )
                            .fill(BLUE_ACCENT)
                            .rounding(Rounding::same(8.0))
                            .min_size(Vec2::new(210.0, 36.0));
                            if ui.add(open_again).clicked() {
                                let _ = open::that(auto_url);
                            }

                            ui.add_space(14.0);
                            ui.label(RichText::new("or").color(TEXT_MUTED).size(12.0));
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Or enter this code at the Microsoft sign-in page:")
                                    .color(TEXT_MUTED)
                                    .size(12.5),
                            );
                            ui.add_space(10.0);

                            egui::Frame::none()
                                .fill(TITLEBAR_BG)
                                .rounding(Rounding::same(10.0))
                                .stroke(Stroke::new(1.2_f32, BLUE_ACCENT))
                                .inner_margin(egui::Margin::symmetric(24.0, 14.0))
                                .show(ui, |ui| {
                                    ui.set_width(310.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new(code)
                                                .strong()
                                                .monospace()
                                                .size(28.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                        });
                                    });

                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.add_space(40.0);
                                if ui
                                    .add_sized([132.0, 34.0], egui::Button::new("Copy code"))
                                    .clicked()
                                {
                                    ui.ctx().copy_text(code.clone());
                                    self.status_banner = Some("Copied login code!".to_string());
                                }
                                let open_btn = egui::Button::new(
                                    RichText::new("Open in browser")
                                        .color(Color32::WHITE)
                                        .strong(),
                                )
                                .fill(BLUE_ACCENT)
                                .rounding(Rounding::same(8.0))
                                .min_size(Vec2::new(148.0, 34.0));
                                if ui.add(open_btn).clicked() {
                                    let _ = open::that(auto_url);
                                }
                            });

                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.add_space(78.0);
                                ui.spinner();
                                ui.label(
                                    RichText::new("Waiting for you to finish signing in...")
                                        .color(TEXT_MUTED)
                                        .size(12.0),
                                );
                            });
                        } else {
                            ui.add_space(18.0);
                            ui.spinner();
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Generating Microsoft login code...")
                                    .color(TEXT_MUTED)
                                    .size(13.0),
                            );
                        }

                        ui.add_space(16.0);
                        if ui.button("Cancel").clicked() {
                            self.msa_cancel.store(true, Ordering::Relaxed);
                            self.msa_logging_in = false;
                            self.msa_device_code = None;
                            self.show_msa_modal = false;
                        }
                    });
                });
        }
    }
}

impl eframe::App for MineProApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);

        if !self.startup_ready {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
            let now = ctx.input(|i| i.time);
            let theme_col = self.active_theme_color();
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(theme::CANVAS_BG))
                .show(ctx, |ui| {
                    Self::draw_scenic_minecraft_backdrop(
                        ui,
                        self.home_bg_blur_texture
                            .as_ref()
                            .or(self.home_bg_texture.as_ref()),
                        theme_col,
                        false,
                    );
                    let avail_h = ui.available_height();
                    ui.add_space((avail_h * 0.30).max(40.0));
                    ui.vertical_centered(|ui| {
                        if let Some(tex) = &self.home_title_texture {
                            let tex_sz = tex.size_vec2();
                            let target_h = 120.0_f32;
                            let aspect =
                                if tex_sz.y > 0.0 { tex_sz.x / tex_sz.y } else { 3.0 };
                            let target_w =
                                (target_h * aspect).min(ui.available_width() - 60.0);
                            let draw_h = target_w / aspect;
                            ui.add(egui::Image::new((tex.id(), Vec2::new(target_w, draw_h))));
                        } else {
                            ui.heading(RichText::new("MinePro").size(36.0).strong());
                        }
                        ui.add_space(22.0);
                        draw_progress_bar(
                            ui,
                            Some(self.startup_progress),
                            theme_col,
                            320.0,
                            8.0,
                            now,
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(&self.startup_status)
                                .color(TEXT_PRIMARY)
                                .size(13.0),
                        );
                    });
                });
            return;
        }

        // Smooth 3D background & cursor animation repaint
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        if self.active_download.is_some() || !self.running_pids.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }

        self.custom_titlebar(ctx);
        self.sidebar(ctx);

        if self.active_download.is_some() || self.status_banner.is_some() {
            let now = ctx.input(|i| i.time);
            let pulse = ((now * 4.0).sin() * 0.5 + 0.5) as f32;
            let dot_color = lerp_color(EMERALD, Color32::from_rgb(0x86, 0xef, 0xac), pulse);

            egui::TopBottomPanel::bottom("status_bar")
                .frame(
                    egui::Frame::none()
                        .fill(TITLEBAR_BG)
                        .inner_margin(egui::Margin::symmetric(14.0, 7.0))
                        .stroke(ctx.style().visuals.window_stroke),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("●").color(dot_color).size(10.0));
                        if let Some(dl) = &self.active_download {
                            ui.label(
                                RichText::new(&dl.stage)
                                    .color(TEXT_PRIMARY)
                                    .strong()
                                    .size(12.0),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(&dl.detail)
                                            .color(EMERALD)
                                            .strong()
                                            .size(12.0),
                                    );
                                    ui.add_space(8.0);
                                    draw_progress_bar(ui, dl.fraction, EMERALD, 210.0, 9.0, now);
                                },
                            );
                        } else if let Some(banner) = &self.status_banner {
                            ui.label(RichText::new(banner).color(TEXT_MUTED).size(12.0));
                        }
                    });
                });
        }

        let now = ctx.input(|i| i.time);
        let tab_t = ((now - self.tab_transition_start) / 0.18).clamp(0.0, 1.0) as f32;
        if tab_t < 1.0 {
            ctx.request_repaint();
        }
        let eased = 1.0 - (1.0 - tab_t).powi(3);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(theme::CANVAS_BG)
                    .inner_margin(egui::Margin::same(22.0)),
            )
            .show(ctx, |ui| {
                let (theme_col, _, _, surface_bg, border_col, _) = self.active_palette();
                ctx.style_mut(|style| {
                    style.visuals.hyperlink_color = theme_col;
                    style.visuals.window_fill = surface_bg;
                    style.visuals.window_stroke = Stroke::new(1.0_f32, border_col);
                    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border_col);
                    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border_col);
                    style.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
                        theme_col.r(),
                        theme_col.g(),
                        theme_col.b(),
                        160,
                    );
                    style.visuals.selection.stroke = Stroke::new(1.2_f32, Color32::WHITE);
                    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, theme_col);
                });
                let is_home = self.active_tab == NavTab::Home;
                let bg_tex = if is_home {
                    self.home_bg_texture.as_ref()
                } else {
                    self.home_bg_blur_texture
                        .as_ref()
                        .or(self.home_bg_texture.as_ref())
                };
                Self::draw_scenic_minecraft_backdrop(ui, bg_tex, theme_col, is_home);
                ui.set_opacity(eased);
                if eased < 1.0 {
                    ui.add_space((1.0 - eased) * 10.0);
                }
                match self.active_tab {
                    NavTab::Home => self.render_home_tab(ctx, ui),
                    NavTab::Manage => self.render_manage_tab(ctx, ui),
                    NavTab::Discover => self.render_discover_tab(ctx, ui),
                    NavTab::Accounts => self.render_accounts_tab(ui),
                    NavTab::Console => self.render_console_tab(ui),
                    NavTab::Toolbox => self.render_toolbox_tab(ui),
                    NavTab::Settings => self.render_settings_tab(ui),
                }
            });

        self.render_modals(ctx);

        // Curtain-reveal opening animation when startup finishes
        let now = ctx.input(|i| i.time);
        let curtain_start = *self.curtain_open_time.get_or_insert(now);
        let ct = ((now - curtain_start) / 0.50).clamp(0.0, 1.0) as f32;
        if ct < 1.0 {
            ctx.request_repaint();
            let eased = 1.0 - (1.0 - ct).powi(3);
            let screen = ctx.screen_rect();
            let curtain_top = screen.top() + screen.height() * eased;
            if curtain_top < screen.bottom() {
                egui::Area::new(egui::Id::new("startup_curtain_reveal"))
                    .fixed_pos(Pos2::new(screen.left(), curtain_top))
                    .order(egui::Order::Foreground)
                    .interactable(false)
                    .show(ctx, |ui| {
                        let rect = egui::Rect::from_min_max(
                            Pos2::new(screen.left(), curtain_top),
                            screen.max,
                        );
                        ui.painter().rect_filled(
                            rect,
                            Rounding::ZERO,
                            Color32::from_rgb(10, 16, 30),
                        );
                    });
            }
        }
    }
}

impl MineProApp {
    fn save_running_pids(root_dir: &std::path::Path, pids: &HashMap<String, Option<u32>>) {
        let map: HashMap<String, u32> = pids
            .iter()
            .filter_map(|(k, v)| v.map(|pid| (k.clone(), pid)))
            .collect();
        if let Ok(json) = serde_json::to_string(&map) {
            let _ = std::fs::write(root_dir.join("running_pids.json"), json);
        }
    }

    fn load_live_running_pids(root_dir: &std::path::Path) -> HashMap<String, Option<u32>> {
        let mut out = HashMap::new();
        let path = root_dir.join("running_pids.json");
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return out;
        };
        let Ok(map) = serde_json::from_str::<HashMap<String, u32>>(&raw) else {
            return out;
        };
        for (id, pid) in map {
            #[cfg(target_os = "windows")]
            let alive = {
                use std::os::windows::process::CommandExt;
                std::process::Command::new("tasklist")
                    .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                    .creation_flags(0x08000000)
                    .output()
                    .map(|o| {
                        let s = String::from_utf8_lossy(&o.stdout);
                        s.contains(&pid.to_string())
                    })
                    .unwrap_or(false)
            };
            #[cfg(not(target_os = "windows"))]
            let alive = false;
            if alive {
                out.insert(id, Some(pid));
            }
        }
        Self::save_running_pids(root_dir, &out);
        out
    }
    fn render_toolbox_tab(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Toolbox").size(24.0).strong().color(TEXT_PRIMARY));
        ui.label(
            RichText::new("In-game calculators and quick references.")
                .size(13.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(16.0);

        // Coordinate Converter (Overworld <-> Nether 8:1)
        let card = egui::Frame::none()
            .fill(CARD_BG)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::same(16.0));

        card.show(ui, |ui| {
            ui.label(
                RichText::new("Coordinate Converter (Overworld ↔ Nether 8:1)")
                    .size(16.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            let x_id = Id::new("toolbox_coord_x");
            let z_id = Id::new("toolbox_coord_z");
            let mut x_str: String = ui.data_mut(|d| d.get_temp(x_id).unwrap_or_else(|| "0".to_owned()));
            let mut z_str: String = ui.data_mut(|d| d.get_temp(z_id).unwrap_or_else(|| "0".to_owned()));

            ui.horizontal(|ui| {
                ui.label(RichText::new("X:").color(TEXT_MUTED));
                ui.add(egui::TextEdit::singleline(&mut x_str).desired_width(90.0));
                ui.add_space(12.0);
                ui.label(RichText::new("Z:").color(TEXT_MUTED));
                ui.add(egui::TextEdit::singleline(&mut z_str).desired_width(90.0));
            });

            ui.data_mut(|d| {
                d.insert_temp(x_id, x_str.clone());
                d.insert_temp(z_id, z_str.clone());
            });

            let x_val = x_str.trim().parse::<f64>().unwrap_or(0.0);
            let z_val = z_str.trim().parse::<f64>().unwrap_or(0.0);
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Overworld → Nether:  X {:.1}, Z {:.1}",
                    x_val / 8.0,
                    z_val / 8.0
                ))
                .color(EMERALD_TEXT),
            );
            ui.label(
                RichText::new(format!(
                    "Nether → Overworld:  X {:.0}, Z {:.0}",
                    x_val * 8.0,
                    z_val * 8.0
                ))
                .color(BLUE_ACCENT),
            );
        });

        ui.add_space(12.0);
        for (title, desc) in [
            (
                "Enchanting Order",
                "Combine the most expensive books/items in pairs (tree order) to minimize anvil XP penalty.",
            ),
            (
                "Brewing Guide",
                "Nether Wart → Awkward Potion base; Redstone extends duration, Glowstone boosts level.",
            ),
        ] {
            card.show(ui, |ui| {
                ui.label(RichText::new(title).size(15.0).strong().color(TEXT_PRIMARY));
                ui.label(RichText::new(desc).size(13.0).color(TEXT_MUTED));
            });
            ui.add_space(10.0);
        }
    }
}
