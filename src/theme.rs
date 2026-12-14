use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, Rounding, Stroke, Visuals};
use std::fs;

// Atmospheric dark steel & crimson-ember palette
pub const TITLEBAR_BG: Color32 = Color32::from_rgb(0x0b, 0x0d, 0x10);
pub const CANVAS_BG: Color32 = Color32::from_rgb(0x0f, 0x12, 0x16);
pub const SIDEBAR_BG: Color32 = Color32::from_rgb(0x11, 0x14, 0x19);
pub const SURFACE_BG: Color32 = Color32::from_rgba_premultiplied(15, 18, 23, 215);
pub const CARD_BG: Color32 = Color32::from_rgba_premultiplied(20, 24, 30, 205);
pub const CARD_HOVER_BG: Color32 = Color32::from_rgba_premultiplied(30, 35, 44, 225);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(28, 28, 28, 28);

pub const EMERALD: Color32 = Color32::from_rgb(0xcb, 0xd5, 0xe1);
pub const EMERALD_HOVER: Color32 = Color32::from_rgb(0xe2, 0xe8, 0xf0);
pub const EMERALD_TEXT: Color32 = Color32::from_rgb(0x0b, 0x0d, 0x10);

pub const BLUE_ACCENT: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);
pub const CYAN_ACCENT: Color32 = Color32::from_rgb(0x00, 0xe5, 0xff);
pub const GLASS_PANEL: Color32 = Color32::from_rgba_premultiplied(12, 15, 21, 178);
pub const GLASS_BORDER: Color32 = Color32::from_rgba_premultiplied(32, 32, 32, 32);
pub const ORANGE_ACCENT: Color32 = Color32::from_rgb(0xf9, 0x73, 0x16);
pub const PURPLE_ACCENT: Color32 = Color32::from_rgb(0xa8, 0x55, 0xf7);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xf1, 0xf5, 0xf9);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x94, 0xa3, 0xb8);
pub const DANGER: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);

// Spacing scale & corner radii
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 14.0;
pub const SPACE_LG: f32 = 20.0;
pub const RADIUS_SM: f32 = 8.0;
pub const RADIUS_MD: f32 = 12.0;
pub const RADIUS_LG: f32 = 16.0;

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * t).round() as u8,
    )
}

fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(segoe) = fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), FontData::from_owned(segoe).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe_ui".to_owned());
    }
    if let Ok(consola) = fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts
            .font_data
            .insert("consolas".to_owned(), FontData::from_owned(consola).into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
    }
    let dancing = include_bytes!("../assets/DancingScript-Regular.ttf");
    fonts
        .font_data
        .insert("dancing_script".to_owned(), FontData::from_static(dancing).into());
    let display_family = fonts
        .families
        .entry(FontFamily::Name("display".into()))
        .or_default();
    display_family.push("dancing_script".to_owned());
    display_family.push("segoe_ui".to_owned());
    ctx.set_fonts(fonts);
}

pub fn apply_minepro_theme(ctx: &egui::Context) {
    load_system_fonts(ctx);

    let mut visuals = Visuals::dark();

    visuals.window_fill = SURFACE_BG;
    visuals.panel_fill = CANVAS_BG;
    visuals.extreme_bg_color = TITLEBAR_BG;
    visuals.faint_bg_color = CARD_BG;

    visuals.window_rounding = Rounding::same(12.0);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0x1b, 0xd9, 0x6a, 50);
    visuals.selection.stroke = Stroke::new(1.2_f32, EMERALD);

    visuals.widgets.noninteractive.bg_fill = SURFACE_BG;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE_BG;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = CARD_BG;
    visuals.widgets.inactive.weak_bg_fill = CARD_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = CARD_HOVER_BG;
    visuals.widgets.hovered.weak_bg_fill = CARD_HOVER_BG;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, EMERALD);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);

    visuals.widgets.active.bg_fill = Color32::from_rgb(0x30, 0x36, 0x42);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x30, 0x36, 0x42);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, EMERALD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(8.0);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.slider_width = 260.0;
    style.spacing.window_margin = egui::Margin::same(16.0);
    ctx.set_style(style);
}
