use egui::epaint::Rounding;
use egui::{Color32, Rect, RichText, ScrollArea, Stroke, Ui};

use crate::app::ChibiApp;
use crate::types::MessageSummary;
use crate::ui::{icons, logo, theme};
use chrono::Datelike;

/// Format an RFC2822 date compactly: time if today, else "Mon d".
fn format_date(s: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(s) {
        let now = chrono::Local::now();
        if dt.date_naive() == now.date_naive() {
            return dt.format("%H:%M").to_string();
        }
        return format!("{} {}", dt.format("%b"), dt.day());
    }
    s.to_string()
}

/// One message row: unread ink-dot, sender+date, subject, snippet.
fn msg_row(ui: &mut Ui, c: &theme::Colors, m: &MessageSummary, selected: bool) -> bool {
    let h = 64.0;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());

    let bg = if selected {
        c.accent_soft
    } else if resp.hovered() {
        c.raised
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(8.0), bg);
    }
    if selected {
        let bar = Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 3.0, rect.max.y));
        ui.painter().rect_filled(bar, Rounding::ZERO, c.accent);
    }

    // unread ink-dot column (reserved so text aligns across rows)
    let mut x = rect.min.x + 12.0;
    if m.unread {
        ui.painter()
            .circle(egui::pos2(x + 3.0, rect.center().y), 3.0, c.accent, Stroke::NONE);
    }
    x += 14.0;

    let text_rect = Rect::from_min_max(
        egui::pos2(x, rect.min.y + 8.0),
        egui::pos2(rect.max.x - 12.0, rect.max.y - 8.0),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
    child.spacing_mut().item_spacing.y = 2.0;
    child.vertical(|ui| {
        ui.horizontal(|ui| {
            let sender = if m.from_name.is_empty() {
                m.from_email.as_str()
            } else {
                m.from_name.as_str()
            };
            let sc = if m.unread { c.primary } else { c.secondary };
            let sender_rt = if m.unread {
                RichText::new(sender).strong().color(sc).size(14.0)
            } else {
                RichText::new(sender).color(sc).size(14.0)
            };
            ui.label(sender_rt);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format_date(&m.date))
                        .color(c.muted)
                        .small()
                        .monospace(),
                );
            });
        });
        ui.label(RichText::new(&m.subject).color(c.primary).size(13.0));
        if !m.snippet.is_empty() {
            ui.label(RichText::new(&m.snippet).color(c.muted).small());
        }
    });

    resp.clicked()
}

/// Central panel: search + the message list (or a crafted empty state).
pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let c = theme::Colors::for_theme(app.dark);

    // --- search row with inline icon ------------------------------------
    ui.horizontal(|ui| {
        let (ir, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        icons::draw(ui.painter(), ir, icons::Icon::Search, c.muted, 1.6);
        ui.add_space(6.0);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut app.search_query)
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            app.run_search();
        }
    });
    ui.add_space(6.0);

    if app.messages.is_empty() {
        // Center the empty state in the space below the search bar.
        let gap = (ui.available_height() - 104.0).max(0.0) / 2.0;
        ui.add_space(gap);
        ui.vertical_centered(|ui| {
            logo::mark(ui, 44.0);
            ui.add_space(12.0);
            let msg = if app.selected_account.is_none() {
                "Select an account to begin"
            } else {
                "No messages in this mailbox"
            };
            ui.label(RichText::new(msg).color(c.secondary).size(15.0));
            ui.add_space(4.0);
            ui.label(
                RichText::new("New mail will appear here as it arrives.")
                    .color(c.muted)
                    .small(),
            );
        });
        return;
    }

    ScrollArea::vertical().show(ui, |ui| {
        let mut to_select: Option<usize> = None;
        for (i, m) in app.messages.clone().iter().enumerate() {
            let selected = app.selected_message == Some(i);
            if msg_row(ui, &c, m, selected) {
                to_select = Some(i);
            }
            ui.add_space(2.0);
        }
        if let Some(i) = to_select {
            app.select_message(i);
        }
    });
}
