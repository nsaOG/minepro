#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText, Rounding, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

const MANIFEST_URL: &str = "https://github.com/nsaOG/mineprodownload/releases/latest/download/manifest.json";

#[derive(Clone)]
enum InstallState {
    Working(f32, String),
    Done(String),
    Error(String),
    ConfirmUninstall,
}

struct InstallerApp {
    state: InstallState,
    rx: Receiver<InstallState>,
    tx: Sender<InstallState>,
    is_uninstall: bool,
    exe_path: Option<PathBuf>,
}

impl InstallerApp {
    fn new(cc: &eframe::CreationContext<'_>, is_uninstall: bool) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = Color32::from_rgb(11, 19, 36);
        visuals.panel_fill = Color32::from_rgb(11, 19, 36);
        cc.egui_ctx.set_visuals(visuals);

        let (tx, rx) = channel();
        let state = if is_uninstall {
            InstallState::ConfirmUninstall
        } else {
            Self::start_install(tx.clone());
            InstallState::Working(0.05, "Connecting to MinePro servers...".to_string())
        };

        Self {
            state,
            rx,
            tx,
            is_uninstall,
            exe_path: None,
        }
    }

    fn install_dir() -> PathBuf {
        Self::data_dir()
    }

    fn data_dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
            .join("MinePro")
    }

    fn start_install(tx: Sender<InstallState>) {
        std::thread::spawn(move || {
            let _ = tx.send(InstallState::Working(0.15, "Fetching latest MinePro manifest...".into()));
            let resp = match ureq::get(MANIFEST_URL).timeout(std::time::Duration::from_secs(10)).call() {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(InstallState::Error(format!("Connection failed: {e}")));
                    return;
                }
            };
            let manifest: serde_json::Value = match resp.into_json() {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(InstallState::Error(format!("Invalid manifest: {e}")));
                    return;
                }
            };
            let exe_url = match manifest.get("exe_url").and_then(|v| v.as_str()) {
                Some(u) => u.to_string(),
                None => {
                    let _ = tx.send(InstallState::Error("Missing exe_url in manifest".into()));
                    return;
                }
            };
            let version = manifest.get("version").and_then(|v| v.as_str()).unwrap_or("1.1.0");

            let _ = tx.send(InstallState::Working(0.40, format!("Downloading MinePro v{version}...")));
            let dl = match ureq::get(&exe_url).timeout(std::time::Duration::from_secs(60)).call() {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(InstallState::Error(format!("Download failed: {e}")));
                    return;
                }
            };
            let mut buf = Vec::new();
            if let Err(e) = std::io::Read::read_to_end(&mut dl.into_reader(), &mut buf) {
                let _ = tx.send(InstallState::Error(format!("Read failed: {e}")));
                return;
            }
            if buf.len() < 5_000_000 || !buf.starts_with(b"MZ") {
                let _ = tx.send(InstallState::Error("Downloaded file is invalid or incomplete.".into()));
                return;
            }

            let _ = tx.send(InstallState::Working(0.75, "Installing MinePro...".into()));
            let dir = Self::install_dir();
            let _ = std::fs::create_dir_all(&dir);
            let exe_dest = dir.join("minepro.exe");
            if let Err(e) = std::fs::write(&exe_dest, &buf) {
                let _ = tx.send(InstallState::Error(format!("Failed to write minepro.exe: {e}")));
                return;
            }

            if let Ok(cur) = std::env::current_exe() {
                let _ = std::fs::copy(&cur, dir.join("uninstall.exe"));
            }

            let _ = tx.send(InstallState::Working(0.90, "Creating Desktop shortcut...".into()));
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                let exe_s = exe_dest.to_string_lossy().replace('\'', "''");
                let dir_s = dir.to_string_lossy().replace('\'', "''");
                let ps = format!(
                    "$ws = New-Object -ComObject WScript.Shell; \
                     $sc = $ws.CreateShortcut(\"$env:USERPROFILE\\Desktop\\MinePro.lnk\"); \
                     $sc.TargetPath = '{exe_s}'; \
                     $sc.WorkingDirectory = '{dir_s}'; \
                     $sc.Save()"
                );
                let _ = std::process::Command::new("powershell")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                    .creation_flags(0x08000000)
                    .output();
            }

            let _ = tx.send(InstallState::Done(format!("MinePro v{version} has been installed!")));
        });
    }

    fn start_uninstall(tx: Sender<InstallState>) {
        std::thread::spawn(move || {
            let _ = tx.send(InstallState::Working(0.25, "Closing running MinePro...".into()));
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new("taskkill")
                    .args(["/F", "/IM", "minepro.exe"])
                    .creation_flags(0x08000000)
                    .output();
            }

            let _ = tx.send(InstallState::Working(0.55, "Removing instances & settings...".into()));
            let _ = std::fs::remove_dir_all(Self::data_dir());

            let _ = tx.send(InstallState::Working(0.80, "Removing launcher & shortcuts...".into()));
            if let Some(profile) = std::env::var_os("USERPROFILE") {
                let _ = std::fs::remove_file(PathBuf::from(profile).join("Desktop").join("MinePro.lnk"));
            }
            let _ = std::fs::remove_dir_all(Self::install_dir());

            let _ = tx.send(InstallState::Done("MinePro has been completely uninstalled.".into()));
        });
    }
}

impl eframe::App for InstallerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(st) = self.rx.try_recv() {
            if matches!(st, InstallState::Done(_)) && !self.is_uninstall {
                self.exe_path = Some(Self::install_dir().join("minepro.exe"));
            }
            self.state = st;
        }
        if matches!(self.state, InstallState::Working(_, _)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        let accent = Color32::from_rgb(0x3b, 0x82, 0xf6);
        let border = Color32::from_rgb(0x1e, 0x3a, 0x5f);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(11, 19, 36))
                    .stroke(Stroke::new(1.0, border))
                    .inner_margin(egui::Margin::same(24.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if self.is_uninstall { "MinePro Uninstaller" } else { "MinePro Installer" })
                            .size(18.0)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("×").frame(false)).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });

                ui.add_space(20.0);

                match &self.state {
                    InstallState::ConfirmUninstall => {
                        ui.label(
                            RichText::new("Remove MinePro, all instances, mods, and settings?")
                                .size(13.5)
                                .color(Color32::from_rgb(200, 210, 225)),
                        );
                        ui.add_space(28.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Uninstall").color(Color32::WHITE).strong())
                                        .fill(Color32::from_rgb(220, 53, 69))
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(110.0, 34.0)),
                                )
                                .clicked()
                            {
                                Self::start_uninstall(self.tx.clone());
                                self.state = InstallState::Working(0.1, "Starting uninstall...".into());
                            }
                            ui.add_space(10.0);
                            if ui
                                .add(
                                    egui::Button::new("Cancel")
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(90.0, 34.0)),
                                )
                                .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                    InstallState::Working(frac, msg) => {
                        ui.label(RichText::new(msg).size(13.5).color(Color32::from_rgb(210, 220, 235)));
                        ui.add_space(14.0);
                        let bar_rect = ui.allocate_exact_size(Vec2::new(ui.available_width(), 10.0), egui::Sense::hover()).0;
                        ui.painter().rect_filled(bar_rect, Rounding::same(5.0), Color32::from_rgb(20, 32, 56));
                        let mut fill_rect = bar_rect;
                        fill_rect.set_width(bar_rect.width() * frac.clamp(0.0, 1.0));
                        ui.painter().rect_filled(fill_rect, Rounding::same(5.0), accent);
                    }
                    InstallState::Done(msg) => {
                        ui.label(RichText::new(msg).size(14.0).strong().color(Color32::WHITE));
                        ui.add_space(24.0);
                        ui.horizontal(|ui| {
                            if let Some(ref exe) = self.exe_path {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Launch MinePro").color(Color32::WHITE).strong())
                                            .fill(accent)
                                            .rounding(Rounding::same(8.0))
                                            .min_size(Vec2::new(130.0, 34.0)),
                                    )
                                    .clicked()
                                {
                                    let _ = std::process::Command::new(exe).spawn();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                                ui.add_space(10.0);
                            }
                            if ui
                                .add(
                                    egui::Button::new("Close")
                                        .rounding(Rounding::same(8.0))
                                        .min_size(Vec2::new(90.0, 34.0)),
                                )
                                .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                    InstallState::Error(err) => {
                        ui.label(RichText::new(err).size(13.0).color(Color32::from_rgb(248, 113, 113)));
                        ui.add_space(20.0);
                        if ui.button("Close").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            });
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../../assets/minepro.ico");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result {
    let is_uninstall = std::env::args().any(|a| a == "--uninstall")
        || std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase().contains("uninstall")))
            .unwrap_or(false);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([440.0, 210.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_title(if is_uninstall { "MinePro Uninstaller" } else { "MinePro Installer" });
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "MinePro Installer",
        options,
        Box::new(move |cc| Ok(Box::new(InstallerApp::new(cc, is_uninstall)))),
    )
}
