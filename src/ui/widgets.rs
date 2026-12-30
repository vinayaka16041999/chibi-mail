use chrono::{DateTime, Datelike, Utc};
use egui::{Align2, Color32, FontFamily, RichText, Stroke, Ui};

use super::{icons, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
}

pub fn button(ui: &mut Ui, label: &str, palette: &theme::Palette, kind: ButtonKind) -> bool {
    let (fill, stroke, foreground) = match kind {
        ButtonKind::Primary => (palette.accent, Stroke::NONE, palette.on_accent),
        ButtonKind::Secondary => (
            palette.panel,
            Stroke::new(1.0_f32, palette.border),
            palette.text,
        ),
        ButtonKind::Ghost => (Color32::TRANSPARENT, Stroke::NONE, palette.muted),
    };
    let mut button = egui::Button::new(RichText::new(label).color(foreground).size(13.0))
        .fill(fill)
        .stroke(stroke)
        .rounding(8.0);
    if kind == ButtonKind::Primary {
        button = button.min_size(egui::vec2(104.0, 34.0));
    }
    ui.add(button).clicked()
}

pub fn icon_button(
    ui: &mut Ui,
    icon: icons::Icon,
    tooltip: &str,
    palette: &theme::Palette,
    size: f32,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 12.0, size + 12.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(8.0), palette.panel_alt);
    }
    let inner = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(size));
    icons::draw(ui.painter(), inner, icon, palette.muted, 1.6);
    response.clone().on_hover_text(tooltip);
    response.clicked()
}

pub fn avatar(ui: &mut Ui, name: &str, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.5, color);
    let initials = theme::initials(name);
    let initials = if initials.is_empty() { "?" } else { &initials };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials,
        egui::FontId::new(size * 0.34, FontFamily::Proportional),
        Color32::from_rgb(0xff, 0xff, 0xff),
    );
}

pub fn avatar_color(name: &str) -> Color32 {
    let sum = name.bytes().fold(0usize, |sum, byte| sum + byte as usize);
    match sum % 5 {
        0 => Color32::from_rgb(0x52, 0x73, 0xa8),
        1 => Color32::from_rgb(0x9a, 0x62, 0x83),
        2 => Color32::from_rgb(0x3f, 0x86, 0x7a),
        3 => Color32::from_rgb(0xa6, 0x71, 0x45),
        _ => Color32::from_rgb(0x65, 0x70, 0x9a),
    }
}

pub fn date_label(date: DateTime<Utc>) -> String {
    if date.timestamp() <= 0 {
        return "—".to_string();
    }
    let now = Utc::now();
    let delta = now.signed_duration_since(date);
    if delta.num_minutes() < 1 && delta.num_seconds() >= 0 {
        return "now".to_string();
    }
    if delta.num_minutes() < 60 && delta.num_seconds() >= 0 {
        return format!("{}m", delta.num_minutes());
    }
    if date.date_naive() == now.date_naive() {
        return date.format("%H:%M").to_string();
    }
    if date.year() == now.year() {
        return date.format("%b %d").to_string();
    }
    date.format("%b %d, %Y").to_string()
}

pub fn full_date(date: DateTime<Utc>) -> String {
    if date.timestamp() <= 0 {
        return "—".to_string();
    }
    date.format("%a, %b %d · %H:%M UTC").to_string()
}

pub fn section_label(ui: &mut Ui, text: &str, palette: &theme::Palette) {
    ui.label(RichText::new(text).color(palette.muted).size(11.0));
}
