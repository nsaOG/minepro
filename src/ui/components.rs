#![allow(dead_code)]

use eframe::egui::{self, Color32, RichText, Rounding, Stroke, Vec2};

use crate::theme;

pub fn card(
    ui: &mut egui::Ui,
    fill: Color32,
    border: Color32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::none()
        .fill(fill)
        .rounding(Rounding::same(theme::RADIUS_MD))
        .stroke(Stroke::new(1.0_f32, border))
        .inner_margin(egui::Margin::same(theme::SPACE_MD))
        .show(ui, add_contents);
}

pub fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30))
        .rounding(Rounding::same(6.0))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110),
        ))
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(color));
        });
}

pub fn section_header(ui: &mut egui::Ui, title: &str, subtitle: Option<&str>) {
    ui.label(RichText::new(title).size(18.0).strong().color(theme::TEXT_PRIMARY));
    if let Some(sub) = subtitle {
        ui.label(RichText::new(sub).size(12.5).color(theme::TEXT_MUTED));
    }
    ui.add_space(theme::SPACE_SM);
}

pub fn empty_state(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(theme::SPACE_LG);
        ui.label(RichText::new(title).size(16.0).strong().color(theme::TEXT_PRIMARY));
        ui.add_space(theme::SPACE_XS);
        ui.label(RichText::new(subtitle).size(12.5).color(theme::TEXT_MUTED));
        ui.add_space(theme::SPACE_LG);
    });
}

pub fn skeleton_box(ui: &mut egui::Ui, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        Rounding::same(theme::RADIUS_SM),
        Color32::from_rgba_unmultiplied(255, 255, 255, 16),
    );
}
