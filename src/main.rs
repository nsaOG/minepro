#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod auth;
mod events;
mod java_mgr;
mod minecraft;
mod models;
mod modloaders;
mod modrinth;
mod storage;
mod theme;
mod ui;

use app::MineProApp;
use eframe::egui;

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/minepro.ico");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result {
    let _single_instance = match std::net::TcpListener::bind("127.0.0.1:47291") {
        Ok(l) => l,
        Err(_) => return Ok(()),
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 700.0])
        .with_min_inner_size([1100.0, 700.0])
        .with_max_inner_size([1100.0, 700.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_maximize_button(false)
        .with_minimize_button(true)
        .with_close_button(true)
        .with_title("MinePro");

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "MinePro",
        options,
        Box::new(|cc| Ok(Box::new(MineProApp::new(cc)))),
    )
}
