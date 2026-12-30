use egui::{Context, RichText};

use crate::app::ChibiApp;

use super::{theme, widgets};

pub fn show(ctx: &Context, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    let mut open = app.compose_open;
    let mut send_requested = false;
    let mut save_requested = false;
    let mut discard_requested = false;
    let mut delete_requested = false;
    let title = if app.compose.subject.starts_with("Re:") {
        "Reply"
    } else if app.compose.subject.to_ascii_lowercase().starts_with("fwd:") {
        "Forward"
    } else {
        "New message"
    };

    let viewport = ctx.screen_rect();
    let modal_width = (viewport.width() - 32.0).clamp(360.0, 660.0);
    let modal_height = (viewport.height() - 32.0).clamp(300.0, 600.0);
    egui::Window::new(title)
        .open(&mut open)
        .resizable(true)
        .default_width(modal_width)
        .default_height(modal_height)
        .min_width(360.0)
        .min_height(240.0)
        .max_width(modal_width)
        .max_height(modal_height)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_width((modal_width - 28.0).max(320.0));
            egui::ScrollArea::vertical()
                .id_salt("compose-window-scroll")
                .max_height((modal_height - 150.0).max(120.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if app.live { "Live SMTP" } else { "Local draft" })
                                .color(palette.accent_strong)
                                .size(12.0),
                        );
                        ui.label(
                            RichText::new(
                                if app.live && std::env::var_os("CHIBI_MAIL_OFFLINE").is_some() {
                                    "Offline · cached profile (sending disabled)"
                                } else if app.live {
                                    "Authenticated account"
                                } else {
                                    "No email will be sent"
                                },
                            )
                            .color(palette.muted)
                            .size(12.0),
                        );
                    });
                    ui.add_space(12.0);

                    ui.label(RichText::new("To").color(palette.muted).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.compose.to)
                            .hint_text("person@example.test")
                            .desired_width(f32::INFINITY)
                            .text_color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Cc").color(palette.muted).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.compose.cc)
                            .hint_text("optional@example.test")
                            .desired_width(f32::INFINITY)
                            .text_color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Bcc").color(palette.muted).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.compose.bcc)
                            .hint_text("hidden@example.test")
                            .desired_width(f32::INFINITY)
                            .text_color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Subject").color(palette.muted).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.compose.subject)
                            .hint_text("What is this about?")
                            .desired_width(f32::INFINITY)
                            .text_color(palette.text),
                    );
                    ui.add_space(12.0);
                    ui.label(RichText::new("Message").color(palette.muted).size(12.0));
                    ui.add(
                        egui::TextEdit::multiline(&mut app.compose.body)
                            .hint_text("Write something thoughtful…")
                            .desired_width(f32::INFINITY)
                            .desired_rows(8)
                            .text_color(palette.text),
                    );
                });
            if let Some(error) = app.compose_error.clone() {
                ui.add_space(8.0);
                ui.label(RichText::new(error).color(palette.danger).size(12.0));
            }
            ui.add_space(16.0);
            ui.separator();
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if app.compose.draft_id.is_some()
                    && widgets::button(ui, "Delete draft", &palette, widgets::ButtonKind::Ghost)
                {
                    delete_requested = true;
                }
                ui.add_space(8.0);
                if widgets::button(
                    ui,
                    if app.live { "Send" } else { "Send demo" },
                    &palette,
                    widgets::ButtonKind::Primary,
                ) {
                    send_requested = true;
                }
                ui.add_space(8.0);
                if widgets::button(ui, "Save draft", &palette, widgets::ButtonKind::Secondary) {
                    save_requested = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::button(ui, "Cancel", &palette, widgets::ButtonKind::Ghost) {
                        discard_requested = true;
                    }
                });
            });
        });
    app.compose_open = open;
    if delete_requested {
        app.delete_compose_draft();
    } else if send_requested {
        app.send_compose();
    } else if save_requested {
        app.save_compose_draft();
    } else if discard_requested {
        app.discard_compose();
    }
}
