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
        theme::bold_family()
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
    let compact = app.density_compact;
    let row_height = if compact { 78.0 } else { 108.0 };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, row_height), egui::Sense::click());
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
    let avatar_radius = if compact { 14.0 } else { 17.0 };
    let avatar_x = if rect.width() < 240.0 { 30.0 } else { 42.0 };
    let avatar_y = if compact { 28.0 } else { 32.0 };
    let avatar_center = egui::pos2(rect.min.x + avatar_x, rect.min.y + avatar_y);
    row_painter.circle_filled(
        avatar_center,
        avatar_radius,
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

    let text_left = rect.min.x + if rect.width() < 240.0 { 54.0 } else { 68.0 };
    let text_right = rect.max.x - 64.0;
    let text_width = (text_right - text_left).max(1.0);
    let sender_y = if compact { 18.0 } else { 22.0 };
    let subject_y = if compact { 41.0 } else { 49.0 };
    let preview_y = if compact { 62.0 } else { 76.0 };
    let sender = if message.from_name.is_empty() {
        message.from_email.clone()
    } else {
        message.from_name.clone()
    };
    let date = widgets::date_label(message.received_at);
    let date_width = (date.chars().count() as f32 * 6.0)
        .min(text_width * 0.45)
        .max(20.0);
    let sender_width = (text_width - date_width - 8.0).max(12.0);
    let sender = theme::clamp(&sender, (sender_width / 7.0).max(4.0) as usize);
    paint_text(
        ui,
        egui::pos2(text_left, rect.min.y + sender_y),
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
    paint_text(
        ui,
        egui::pos2(text_right, rect.min.y + sender_y),
        Align2::RIGHT_CENTER,
        date,
        11.0,
        palette.faint,
        false,
    );

    let subject = theme::clamp(&message.subject, (text_width / 7.0).max(4.0) as usize);
    paint_text(
        ui,
        egui::pos2(text_left, rect.min.y + subject_y),
        Align2::LEFT_CENTER,
        subject,
        14.0,
        palette.text,
        true,
    );
    let preview = theme::clamp(&message.preview, (text_width / 6.5).max(6.0) as usize);
    paint_text(
        ui,
        egui::pos2(text_left, rect.min.y + preview_y),
        Align2::LEFT_CENTER,
        preview,
        12.0,
        palette.muted,
        false,
    );
    if message.has_attachment || !message.attachments.is_empty() {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 48.0, rect.min.y + preview_y),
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
        egui::pos2(rect.max.x - 24.0, rect.min.y + sender_y),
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
        return Some(RowAction::Star(message.id.clone()));
    }
    if response.clicked() {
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
                    app.workspace.live_search_active = false;
                    app.search_live();
                }
            } else if app.workspace.folder != Folder::Inbox
                && widgets::button(ui, "Go to Inbox", &palette, widgets::ButtonKind::Secondary)
            {
                app.set_folder(Folder::Inbox);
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
                Some(RowAction::Star(id)) => app.toggle_star(&id),
                None => {}
            }
        });
    ui.add_space(16.0);
}
