use egui::{Context, RichText, Stroke, Ui};

use crate::app::ChibiApp;
use crate::ui::theme;

/// A form row with a fixed-width quiet label, so every field lines up like a
/// printed letter rather than a ragged form.
fn field_row(ui: &mut Ui, c: &theme::Colors, label: &str, value: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        let (lr, _) = ui.allocate_exact_size(egui::vec2(52.0, 18.0), egui::Sense::hover());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(lr));
        child.vertical_centered(|ui| {
            ui.label(RichText::new(label).color(c.muted).size(13.0));
        });
        ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        );
    });
}

/// Compose overlay: a "letter card" window — warm paper, one teal-ink accent
/// on the single primary action (Send).
pub fn show(ctx: &Context, app: &mut ChibiApp) {
    let mut open = app.compose_open;
    let title = if app.compose.is_reply {
        "Reply"
    } else {
        "New message"
    };
    let colors = theme::Colors::for_theme(app.dark);

    egui::Window::new(title)
        .open(&mut open)
        .resizable(true)
        .default_width(640.0)
        .default_height(560.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            field_row(ui, &colors, "To", &mut app.compose.to, "recipient@example.com");
            ui.add_space(6.0);
            field_row(ui, &colors, "Subject", &mut app.compose.subject, "Subject");

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            // --- body: the letter itself ---
            egui::ScrollArea::vertical()
                .max_height(340.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut app.compose.body)
                            .desired_width(f32::INFINITY)
                            .desired_rows(14),
                    );
                });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            // --- footer: one primary action, quiet secondary/tertiary ---
            ui.horizontal(|ui| {
                let send =
                    egui::Button::new(RichText::new("Send").strong().color(theme::ON_ACCENT))
                        .fill(colors.accent)
                        .stroke(Stroke::NONE)
                        .min_size(egui::vec2(72.0, 0.0));
                if ui.add(send).clicked() {
                    app.send_draft();
                }

                ui.add_space(4.0);
                if ui.button("Save draft").clicked() {
                    app.save_draft();
                }

                // Discard: quietest, pushed to the far right.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new("Discard").weak()).clicked() {
                        app.compose_open = false;
                    }
                });
            });
        });

    app.compose_open = open;
}
