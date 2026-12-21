use egui::epaint::Rounding;
use egui::{Rect, RichText, ScrollArea, Ui};

use crate::app::ChibiApp;
use crate::ui::{icons, theme};

/// A quiet icon+label action button with a hover surface. Returns clicked.
fn action_btn(ui: &mut Ui, c: &theme::Colors, icon: icons::Icon, label: &str) -> bool {
    let galley = ui.fonts(|f| {
        f.layout_no_wrap(
            label.to_string(),
            egui::FontId::proportional(13.0),
            c.secondary,
        )
    });
    let text_w = galley.size().x;
    let w = 16.0 + 6.0 + text_w + 16.0;
    let h = 26.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());

    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), c.raised);
    }
    let ir = Rect::from_min_size(
        egui::pos2(rect.min.x + 8.0, rect.center().y - 8.0),
        egui::vec2(16.0, 16.0),
    );
    icons::draw(ui.painter(), ir, icon, c.secondary, 1.6);

    let lr = Rect::from_min_max(
        egui::pos2(rect.min.x + 30.0, rect.min.y),
        egui::pos2(rect.max.x - 8.0, rect.max.y),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(lr));
    child.vertical_centered(|ui| {
        ui.label(RichText::new(label).color(c.secondary).size(13.0));
    });

    resp.clicked()
}

/// Humanize a byte count.
fn human_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{} KB", bytes / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Right panel: the selected message, typeset like a letter on paper.
pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let c = theme::Colors::for_theme(app.dark);

    let Some(msg) = app.current_message.clone() else {
        ui.vertical_centered(|ui| {
            ui.add_space(56.0);
            ui.label(RichText::new("Select a message to read").color(c.muted));
        });
        return;
    };

    // generous side margins so it reads like a letter, not a form
    ui.horizontal(|ui| {
        ui.add_space(28.0);
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width());

            ui.add_space(4.0);
            ui.label(RichText::new(&msg.subject).strong().size(20.0).color(c.primary));
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                let sender = if msg.from_name.is_empty() {
                    msg.from_email.as_str()
                } else {
                    msg.from_name.as_str()
                };
                ui.label(RichText::new(sender).strong().color(c.primary));
                if !msg.from_name.is_empty() && !msg.from_email.is_empty() {
                    ui.label(RichText::new(format!("<{}>", msg.from_email)).color(c.muted).small());
                }
            });
            ui.add_space(2.0);
            ui.label(RichText::new(&msg.date).color(c.muted).small().monospace());

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);

            // --- action row ---------------------------------------------
            ui.horizontal(|ui| {
                if action_btn(ui, &c, icons::Icon::Reply, "Reply") {
                    app.open_reply(false);
                }
                if action_btn(ui, &c, icons::Icon::ReplyAll, "Reply all") {
                    app.open_reply(true);
                }
                if action_btn(ui, &c, icons::Icon::Forward, "Forward") {
                    app.open_forward();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_btn(ui, &c, icons::Icon::Delete, "Delete") {
                        app.delete_selected();
                    }
                    if action_btn(ui, &c, icons::Icon::Archive, "Archive") {
                        app.archive_selected();
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(10.0);

            // --- the letter body ----------------------------------------
            ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(2.0);
                if !msg.body_html.is_empty() {
                    crate::ui::html_render::render(ui, &msg.body_html);
                } else if msg.body_text.is_empty() {
                    ui.label(RichText::new("No content").color(c.muted).italics());
                } else {
                    ui.label(
                        RichText::new(&msg.body_text)
                            .color(c.primary)
                            .line_height(Some(1.5)),
                    );
                }
            });

            // --- attachments --------------------------------------------
            if !msg.attachments.is_empty() {
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let (ir, _) =
                        ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    icons::draw(ui.painter(), ir, icons::Icon::Attach, c.muted, 1.6);
                    ui.add_space(6.0);
                    ui.label(RichText::new("Attachments").color(c.muted).small());
                });
                ui.add_space(4.0);
                for att in &msg.attachments {
                    ui.label(
                        RichText::new(format!("{}  ·  {}", att.filename, human_size(att.size)))
                            .color(c.secondary)
                            .small(),
                    );
                }
            }

            ui.add_space(12.0);
        });
        ui.add_space(28.0);
    });
}
