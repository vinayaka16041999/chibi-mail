use egui::{Align2, Color32, RichText, ScrollArea, Stroke, Ui};

use crate::app::ChibiApp;
use crate::workspace::{Folder, Message};

use super::{icons, logo, theme, widgets};

enum RowAction {
    Open(String),
    Star(String),
}

fn paint_text(
    ui: &Ui,
    position: egui::Pos2,
    align: Align2,
    text: String,
    size: f32,
    color: Color32,
    bold: bool,
) {
    let family = if bold {
        egui::FontFamily::Proportional
    } else {
        egui::FontFamily::Proportional
    };
    ui.painter().text(
        position,
        align,
        text,
        egui::FontId::new(size, family),
        color,
    );
}

fn row(
    ui: &mut Ui,
    app: &ChibiApp,
    message: &Message,
    selected: bool,
    width: f32,
) -> Option<RowAction> {
    let palette = theme::Palette::for_theme(app.appearance);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 108.0), egui::Sense::click());
    let row_painter = ui.painter().with_clip_rect(rect);
    let background = if selected {
        palette.accent_soft
    } else if response.hovered() {
        palette.panel_alt
    } else {
        Color32::TRANSPARENT
    };
    if background != Color32::TRANSPARENT {
        row_painter.rect_filled(rect, egui::Rounding::same(12.0), background);
    }
    if selected {
        row_painter.rect_stroke(
            rect,
            egui::Rounding::same(12.0),
            Stroke::new(1.0_f32, palette.accent),
        );
    }

    if message.unread {
        row_painter.circle_filled(
            egui::pos2(rect.min.x + 14.0, rect.center().y),
            3.5,
            palette.accent,
        );
    }
    let avatar_center = egui::pos2(rect.min.x + 42.0, rect.min.y + 32.0);
    row_painter.circle_filled(
        avatar_center,
        17.0,
        widgets::avatar_color(&message.from_name),
    );
    let initials = theme::initials(&message.from_name);
    row_painter.text(
        avatar_center,
        Align2::CENTER_CENTER,
        if initials.is_empty() { "?" } else { &initials },
        egui::FontId::new(11.0, egui::FontFamily::Proportional),
        Color32::from_rgb(0xff, 0xff, 0xff),
    );

    let text_left = rect.min.x + 68.0;
    let text_right = rect.max.x - 18.0;
    let sender = if message.from_name.is_empty() {
        message.from_email.clone()
    } else {
        message.from_name.clone()
    };
    let sender = theme::clamp(&sender, ((rect.width() - 150.0) / 7.0).max(8.0) as usize);
    paint_text(
        ui,
        egui::pos2(text_left, rect.min.y + 22.0),
        Align2::LEFT_CENTER,
        sender,
        13.0,
        if message.unread {
            palette.text
        } else {
            palette.muted
        },
        message.unread,
    );
    let date = widgets::date_label(message.received_at);
    paint_text(
        ui,
        egui::pos2(text_right, rect.min.y + 22.0),
        Align2::RIGHT_CENTER,
        date,
        11.0,
        palette.faint,
        false,
    );

    let subject = theme::clamp(
        &message.subject,
        ((rect.width() - 100.0) / 7.0).max(12.0) as usize,
    );
    paint_text(
        ui,
        egui::pos2(text_left, rect.min.y + 49.0),
        Align2::LEFT_CENTER,
        subject,
        14.0,
        palette.text,
        true,
    );
    let preview = theme::clamp(
        &message.preview,
        ((rect.width() - 96.0) / 6.5).max(16.0) as usize,
    );
    paint_text(
        ui,
        egui::pos2(text_left, rect.min.y + 76.0),
        Align2::LEFT_CENTER,
        preview,
        12.0,
        palette.muted,
        false,
    );
    if message.attachment.is_some() {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 27.0, rect.min.y + 73.0),
            egui::Vec2::splat(14.0),
        );
        icons::draw(
            &row_painter,
            icon_rect,
            icons::Icon::Attach,
            palette.faint,
            1.4,
        );
    }

    let star_rect = egui::Rect::from_center_size(
        egui::pos2(rect.max.x - 27.0, rect.max.y - 22.0),
        egui::Vec2::splat(18.0),
    );
    let star_response = ui.interact(
        star_rect,
        ui.id().with(&message.id).with("star"),
        egui::Sense::click(),
    );
    let star_color = if message.starred {
        palette.star
    } else {
        palette.faint
    };
    icons::draw(&row_painter, star_rect, icons::Icon::Star, star_color, 1.4);
    if star_response.clicked() {
        eprintln!("star clicked {}", message.id);
        return Some(RowAction::Star(message.id.clone()));
    }
    if response.clicked() {
        eprintln!("row clicked {}", message.id);
        return Some(RowAction::Open(message.id.clone()));
    }
    None
}

pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    ui.add_space(20.0);
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        let count = app.workspace.visible_messages().len();
        let count_label = if count == 1 {
            "1 conversation".to_string()
        } else {
            format!("{} conversations", count)
        };
        ui.label(RichText::new(count_label).color(palette.muted).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(24.0);
            ui.label(
                RichText::new("Newest first")
                    .color(palette.faint)
                    .size(11.0),
            );
        });
        ui.add_space(12.0);
    });
    ui.add_space(8.0);

    let messages = app
        .workspace
        .visible_messages()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    if messages.is_empty() {
        let gap = (ui.available_height() - 260.0).max(24.0) / 2.0;
        ui.add_space(gap);
        ui.vertical_centered(|ui| {
            logo::mark(ui, 52.0, palette.panel_alt, palette.faint);
            ui.add_space(16.0);
            let title = if app.workspace.search.trim().is_empty() {
                "Nothing here yet"
            } else {
                "No matching messages"
            };
            ui.label(
                RichText::new(title)
                    .font(theme::serif(22.0))
                    .color(palette.text),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(if app.workspace.search.trim().is_empty() {
                    "Messages in this folder will appear here."
                } else {
                    "Try another name or a different search."
                })
                .color(palette.muted)
                .size(13.0),
            );
            ui.add_space(16.0);
            if !app.workspace.search.trim().is_empty() {
                if widgets::button(ui, "Clear search", &palette, widgets::ButtonKind::Secondary) {
                    app.workspace.search.clear();
                }
            } else if app.workspace.folder != Folder::Inbox {
                if widgets::button(ui, "Go to Inbox", &palette, widgets::ButtonKind::Secondary) {
                    app.set_folder(Folder::Inbox);
                }
            }
        });
        return;
    }

    ScrollArea::vertical()
        .id_salt("message-list-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(4.0);
            let row_width = (ui.available_width() - 32.0).max(160.0);
            let mut action = None;
            for (index, message) in messages.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    if let Some(row_action) = row(
                        ui,
                        app,
                        message,
                        app.workspace.selected_id.as_deref() == Some(message.id.as_str()),
                        row_width,
                    ) {
                        action = Some(row_action);
                    }
                    ui.add_space(16.0);
                });
                if index + 1 < messages.len() {
                    ui.add_space(6.0);
                }
            }
            match action {
                Some(RowAction::Open(id)) => app.select_message(&id),
                Some(RowAction::Star(id)) => {
                    app.workspace.toggle_star(&id);
                    app.notify("Star updated locally");
                }
                None => {}
            }
        });
    ui.add_space(16.0);
}
