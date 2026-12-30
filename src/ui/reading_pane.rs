use egui::{Align, RichText, ScrollArea, Stroke, Ui};

use crate::app::ChibiApp;

use super::{html_render, icons, theme, widgets};

pub fn show(ui: &mut Ui, app: &mut ChibiApp, narrow: bool) {
    let palette = theme::Palette::for_theme(app.appearance);
    let offline = std::env::var_os("CHIBI_MAIL_OFFLINE").is_some();
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(20.0);
        if narrow && ui.button("←  Messages").clicked() {
            app.narrow_reader = false;
        }
        if !narrow {
            ui.label(RichText::new("Message").color(palette.muted).size(12.0));
        }
        ui.add_space(20.0);
    });
    ui.add_space(4.0);
    ui.separator();

    let Some(message) = app.workspace.selected_message().cloned() else {
        ui.vertical_centered(|ui| {
            ui.add_space(120.0);
            ui.label(
                RichText::new("Select a message to read")
                    .color(palette.muted)
                    .size(14.0),
            );
        });
        return;
    };

    // The star is drawn here rather than through the generic icon button so
    // starred state retains its semantic color in both palettes.
    ui.horizontal(|ui| {
        ui.add_space(20.0);
        if star_button(ui, message.starred, &palette) {
            app.toggle_star_selected();
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, icons::Icon::Trash, "Move to Trash", &palette, 17.0) {
                app.trash_selected();
            }
            if widgets::icon_button(ui, icons::Icon::Archive, "Archive", &palette, 17.0) {
                app.archive_selected();
            }
            if narrow && widgets::icon_button(ui, icons::Icon::Close, "Close", &palette, 17.0) {
                app.narrow_reader = false;
            }
        });
    });
    ui.add_space(4.0);
    ui.separator();

    ScrollArea::vertical()
        .id_salt(if narrow {
            "narrow-message-scroll"
        } else {
            "message-scroll"
        })
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let content_width = (ui.available_width() - 56.0).max(220.0);
            ui.horizontal(|ui| {
                ui.add_space(28.0);
                ui.vertical(|ui| {
                    ui.set_max_width(content_width);
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        widgets::avatar(
                            ui,
                            &message.from_name,
                            widgets::avatar_color(&message.from_name),
                            44.0,
                        );
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            let sender = if message.from_name.is_empty() {
                                message.from_email.clone()
                            } else {
                                message.from_name.clone()
                            };
                            ui.label(
                                RichText::new(sender)
                                    .color(palette.text)
                                    .size(14.0)
                                    .strong(),
                            );
                            ui.label(
                                RichText::new(&message.from_email)
                                    .color(palette.muted)
                                    .size(12.0),
                            );
                        });
                    });
                    ui.add_space(20.0);
                    ui.label(
                        RichText::new(&message.subject)
                            .font(theme::serif(27.0))
                            .color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(widgets::full_date(message.received_at))
                            .color(palette.faint)
                            .size(11.0),
                    );
                    if !message.to.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("To: {}", message.to))
                                .color(palette.muted)
                                .size(12.0),
                        );
                    }
                    if !message.cc.trim().is_empty() {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("Cc: {}", message.cc))
                                .color(palette.muted)
                                .size(12.0),
                        );
                    }
                    ui.add_space(18.0);
                    ui.horizontal_wrapped(|ui| {
                        if widgets::button(ui, "Reply", &palette, widgets::ButtonKind::Secondary) {
                            app.open_reply(false);
                        }
                        ui.add_space(6.0);
                        if widgets::button(ui, "Reply all", &palette, widgets::ButtonKind::Ghost) {
                            app.open_reply(true);
                        }
                        ui.add_space(6.0);
                        if widgets::button(ui, "Forward", &palette, widgets::ButtonKind::Ghost) {
                            app.open_forward();
                        }
                        ui.add_space(6.0);
                        let read_action = if message.unread {
                            "Mark read"
                        } else {
                            "Mark unread"
                        };
                        if widgets::button(ui, read_action, &palette, widgets::ButtonKind::Ghost) {
                            app.toggle_read_selected();
                        }
                    });
                    ui.add_space(20.0);
                    ui.separator();
                    ui.add_space(20.0);

                    if !message.body_html.trim().is_empty() {
                        html_render::render(ui, &message.body_html, &palette);
                    } else {
                        for (index, paragraph) in message.body.split("\n\n").enumerate() {
                            if index > 0 {
                                ui.add_space(12.0);
                            }
                            ui.label(RichText::new(paragraph).color(palette.text).size(14.0));
                        }
                    }

                    for attachment in &message.attachments {
                        ui.add_space(16.0);
                        egui::Frame::none()
                            .fill(palette.panel_alt)
                            .stroke(Stroke::new(1.0_f32, palette.border))
                            .rounding(10.0)
                            .inner_margin(12.0)
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        icons::draw(
                                            ui.painter(),
                                            egui::Rect::from_center_size(
                                                ui.cursor().min + egui::vec2(9.0, 9.0),
                                                egui::Vec2::splat(18.0),
                                            ),
                                            icons::Icon::Attach,
                                            palette.muted,
                                            1.5,
                                        );
                                        ui.add_space(28.0);
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(&attachment.filename)
                                                    .color(palette.text)
                                                    .size(13.0),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {}",
                                                    attachment.mime,
                                                    format_bytes(attachment.size)
                                                ))
                                                .color(palette.muted)
                                                .size(11.0),
                                            );
                                        });
                                    });
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if widgets::button(
                                            ui,
                                            "Save",
                                            &palette,
                                            widgets::ButtonKind::Secondary,
                                        ) {
                                            app.save_attachment(&message.id, &attachment.part_id);
                                        }
                                        ui.add_space(6.0);
                                        if widgets::button(
                                            ui,
                                            "Open",
                                            &palette,
                                            widgets::ButtonKind::Ghost,
                                        ) {
                                            app.open_attachment(&message.id, &attachment.part_id);
                                        }
                                    });
                                });
                            });
                    }
                    ui.add_space(28.0);
                    let footer = if app.live && offline {
                        "Cached message · offline SQLite"
                    } else if app.live {
                        "Live message · IMAP/SMTP"
                    } else {
                        "Synthetic message · no network activity"
                    };
                    ui.label(RichText::new(footer).color(palette.faint).size(11.0));
                    ui.add_space(20.0);
                });
                ui.add_space(28.0);
            });
        });
}

fn star_button(ui: &mut Ui, starred: bool, palette: &theme::Palette) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(6.0), palette.panel_alt);
    }
    let color = if starred { palette.star } else { palette.muted };
    icons::draw(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(17.0)),
        icons::Icon::Star,
        color,
        1.6,
    );
    let clicked = response.clicked();
    response.on_hover_text("Toggle star");
    clicked
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} B", bytes)
    } else if value >= 10.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
