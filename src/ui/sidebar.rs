use egui::{RichText, Ui};

use crate::app::ChibiApp;
use crate::workspace::Folder;

use super::{icons, logo, theme, widgets};

fn nav_row(ui: &mut Ui, app: &ChibiApp, folder: Folder, icon: icons::Icon, selected: bool) -> bool {
    let palette = theme::Palette::for_theme(app.appearance);
    let count = match folder {
        Folder::Inbox => app.workspace.unread_count(),
        _ => app.workspace.count(folder),
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(208.0, 36.0), egui::Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(8.0), palette.sidebar_alt);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
            egui::Rounding::ZERO,
            palette.accent,
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(8.0), palette.sidebar_alt);
    }

    let foreground = if selected {
        palette.sidebar_text
    } else {
        palette.sidebar_muted
    };
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.min.x + 20.0, rect.center().y),
        egui::Vec2::splat(16.0),
    );
    icons::draw(ui.painter(), icon_rect, icon, foreground, 1.6);
    let count_text = if count > 0 {
        count.to_string()
    } else {
        String::new()
    };
    let label_rect = egui::Rect::from_min_max(
        egui::pos2(rect.min.x + 40.0, rect.min.y),
        egui::pos2(rect.max.x - 34.0, rect.max.y),
    );
    ui.painter().text(
        egui::pos2(label_rect.min.x, label_rect.center().y),
        egui::Align2::LEFT_CENTER,
        folder.label(),
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
        foreground,
    );
    if !count_text.is_empty() {
        ui.painter().text(
            egui::pos2(rect.max.x - 18.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            count_text,
            egui::FontId::new(11.0, egui::FontFamily::Monospace),
            palette.sidebar_muted,
        );
    }
    response.clone().on_hover_text(folder.label());
    response.clicked()
}

pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, palette.sidebar);
    ui.vertical(|ui| {
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            logo::mark(ui, 32.0, palette.accent, palette.on_accent);
            ui.add_space(10.0);
            ui.label(
                RichText::new("chibi")
                    .font(theme::serif(26.0))
                    .color(palette.sidebar_text),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.label(
                RichText::new("a quieter place for mail")
                    .color(palette.sidebar_muted)
                    .size(11.0),
            );
        });
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let compose = egui::Button::new(
                RichText::new("New message")
                    .color(palette.on_accent)
                    .size(13.0),
            )
            .fill(palette.accent)
            .stroke(egui::Stroke::NONE)
            .rounding(9.0)
            .min_size(egui::vec2(ui.available_width() - 32.0, 38.0));
            if ui.add(compose).clicked() {
                app.open_compose();
            }
            ui.add_space(16.0);
        });
        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            widgets::section_label(ui, "Workspace", &palette);
        });
        ui.add_space(4.0);

        let mut destination = None;
        for folder in Folder::ALL {
            let icon = match folder {
                Folder::Inbox => icons::Icon::Inbox,
                Folder::Starred => icons::Icon::Star,
                Folder::Sent => icons::Icon::Sent,
                Folder::Drafts => icons::Icon::Drafts,
                Folder::Archive => icons::Icon::Archive,
                Folder::Trash => icons::Icon::Trash,
                Folder::Other => icons::Icon::Inbox,
            };
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                if nav_row(ui, app, folder, icon, app.workspace.folder == folder) {
                    destination = Some(folder);
                }
                ui.add_space(12.0);
            });
            ui.add_space(2.0);
        }
        if let Some(folder) = destination {
            app.set_folder(folder);
        }

        ui.add_space(24.0);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(160.0);
                egui::Frame::none()
                    .fill(palette.sidebar_alt)
                    .stroke(egui::Stroke::new(1.0_f32, palette.sidebar_alt))
                    .rounding(12.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.painter().circle_filled(
                                ui.cursor().min + egui::vec2(5.0, 7.0),
                                4.0,
                                palette.success,
                            );
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new(if app.live {
                                    "Live mail"
                                } else {
                                    "Local workspace"
                                })
                                .color(palette.sidebar_text)
                                .size(12.0),
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(if app.live {
                                app.live_account_label()
                            } else {
                                "No accounts connected".to_string()
                            })
                            .color(palette.sidebar_muted)
                            .size(11.0),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(if app.live {
                                "Isolated config && SQLite"
                            } else {
                                "Messages stay on this device"
                            })
                            .color(palette.sidebar_muted)
                            .size(11.0),
                        );
                    });
            });
            ui.add_space(16.0);
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            if widgets::icon_button(ui, icons::Icon::Settings, "Settings", &palette, 16.0) {
                app.settings_open = true;
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("Settings")
                    .color(palette.sidebar_muted)
                    .size(12.0),
            );
        });
        ui.add_space(12.0);
    });
}
