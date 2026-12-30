use egui::{RichText, Ui};

use crate::app::ChibiApp;
use crate::workspace::Folder;

use super::{icons, logo, theme, widgets};

fn nav_row(
    ui: &mut Ui,
    app: &ChibiApp,
    folder: Folder,
    icon: icons::Icon,
    selected: bool,
    width: f32,
) -> bool {
    let palette = theme::Palette::for_theme(app.appearance);
    let count = if app.live {
        match folder {
            Folder::Inbox => app.cached_inbox_unread,
            _ => app.cached_folder_counts.get(&folder).copied().unwrap_or(0),
        }
    } else {
        match folder {
            Folder::Inbox => app.workspace.unread_count(),
            _ => app.workspace.count(folder),
        }
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 36.0), egui::Sense::click());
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
    let count_width = if count_text.is_empty() {
        0.0
    } else {
        count_text.len() as f32 * 7.0 + 12.0
    };
    let label_right = (rect.max.x - 24.0 - count_width).max(rect.min.x + 40.0);
    let label_rect = egui::Rect::from_min_max(
        egui::pos2(rect.min.x + 40.0, rect.min.y),
        egui::pos2(label_right, rect.max.y),
    );
    let label = theme::clamp(
        folder.label(),
        ((label_rect.width() / 7.0).max(4.0) as usize).min(32),
    );
    ui.painter().text(
        egui::pos2(label_rect.min.x, label_rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
        foreground,
    );
    if !count_text.is_empty() {
        ui.painter().text(
            egui::pos2(rect.max.x - 12.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            count_text,
            egui::FontId::new(11.0, egui::FontFamily::Monospace),
            palette.sidebar_muted,
        );
    }
    response.clone().on_hover_text(folder.label());
    response.clicked()
}

fn settings_row(ui: &mut Ui, app: &ChibiApp, width: f32) -> bool {
    let palette = theme::Palette::for_theme(app.appearance);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 36.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(8.0), palette.sidebar_alt);
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(rect.min.x + 20.0, rect.center().y),
        egui::Vec2::splat(16.0),
    );
    icons::draw(
        ui.painter(),
        icon_rect,
        icons::Icon::Settings,
        palette.sidebar_muted,
        1.6,
    );
    ui.painter().text(
        egui::pos2(rect.min.x + 40.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "Settings",
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
        palette.sidebar_muted,
    );
    response.clone().on_hover_text("Settings");
    response.clicked()
}

pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    let content_width = (ui.available_width() - 32.0).max(120.0);
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, palette.sidebar);
    egui::ScrollArea::vertical()
        .id_salt("sidebar-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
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
                    .min_size(egui::vec2(content_width, 38.0));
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
                        ui.add_space(16.0);
                        if nav_row(
                            ui,
                            app,
                            folder,
                            icon,
                            app.workspace.folder == folder,
                            content_width,
                        ) {
                            destination = Some(folder);
                        }
                        ui.add_space(16.0);
                    });
                    ui.add_space(2.0);
                }
                if let Some(folder) = destination {
                    app.set_folder(folder);
                }

                ui.add_space(24.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    let status_width = content_width;
                    ui.vertical(|ui| {
                        ui.set_width(status_width);
                        let auth_status = if app.live {
                            app.live_account_id
                                .as_deref()
                                .map(|id| app.account_auth_status(id))
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        let auth_status = auth_status.to_ascii_lowercase();
                        let missing_scope = auth_status.contains("missing");
                        let needs_reconnect = auth_status.contains("reconnect") && !missing_scope;
                        let dot_color = if app.live && needs_reconnect {
                            palette.danger
                        } else if app.live && missing_scope {
                            palette.accent
                        } else {
                            palette.success
                        };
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
                                        dot_color,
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
                                let account_label = if app.live {
                                    app.live_account_label()
                                } else {
                                    "No accounts connected".to_string()
                                };
                                let account_label = theme::clamp(
                                    &account_label,
                                    ((status_width - 24.0) / 6.5).max(8.0) as usize,
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(account_label)
                                            .color(palette.sidebar_muted)
                                            .size(11.0),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(if app.live {
                                            "Local profile & SQLite"
                                        } else {
                                            "Messages stay on this device"
                                        })
                                        .color(palette.sidebar_muted)
                                        .size(11.0),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                    ui.add_space(16.0);
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    if settings_row(ui, app, content_width) {
                        app.settings_open = true;
                    }
                    ui.add_space(16.0);
                });
                ui.add_space(12.0);
            });
        });
}
