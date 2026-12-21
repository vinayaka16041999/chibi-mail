use egui::{Context, RichText, Stroke, Ui};

use crate::app::ChibiApp;
use crate::types::Provider;
use crate::ui::theme;

/// Fixed-width quiet label cell so form controls line up.
fn label_cell(ui: &mut Ui, c: &theme::Colors, text: &str, width: f32) {
    let (lr, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(lr));
    child.vertical_centered(|ui| {
        ui.label(RichText::new(text).color(c.muted).size(13.0));
    });
}

/// Settings overlay: compact, centered, calm.
pub fn show(ctx: &Context, app: &mut ChibiApp) {
    let mut open = app.show_settings;
    let colors = theme::Colors::for_theme(app.dark);

    egui::Window::new("Settings")
        .open(&mut open)
        .resizable(true)
        .default_width(420.0)
        .default_height(232.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            // --- theme choice ---
            ui.horizontal(|ui| {
                label_cell(ui, &colors, "Theme", 64.0);
                if ui.selectable_label(!app.dark, "Light").clicked() {
                    app.set_dark(false);
                    theme::apply(ctx, app.dark);
                }
                ui.add_space(4.0);
                if ui.selectable_label(app.dark, "Dark").clicked() {
                    app.set_dark(true);
                    theme::apply(ctx, app.dark);
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(12.0);

            if ui.button("Add account").clicked() {
                app.show_settings = false;
                app.show_add_account = true;
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                RichText::new("Chibi Mail — a calm, native mail client")
                    .weak()
                    .small(),
            );
        });

    app.show_settings = open;
}

/// Add-account overlay: pick a provider, enter email, start OAuth.
pub fn show_add_account(ctx: &Context, app: &mut ChibiApp) {
    let mut open = app.show_add_account;
    let colors = theme::Colors::for_theme(app.dark);

    egui::Window::new("Add account")
        .open(&mut open)
        .resizable(true)
        .default_width(440.0)
        .default_height(300.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_max_width(440.0);
            // --- provider picker ---
            ui.horizontal(|ui| {
                label_cell(ui, &colors, "Provider", 70.0);
                egui::ComboBox::from_id_salt("provider")
                    .selected_text(app.new_account_provider.label())
                    .show_ui(ui, |ui| {
                        for p in [Provider::Gmail, Provider::Outlook, Provider::Custom] {
                            if ui
                                .selectable_label(app.new_account_provider == p, p.label())
                                .clicked()
                            {
                                app.new_account_provider = p;
                            }
                        }
                    });
            });

            ui.add_space(8.0);

            // --- email ---
            ui.horizontal(|ui| {
                label_cell(ui, &colors, "Email", 70.0);
                ui.add(
                    egui::TextEdit::singleline(&mut app.new_account_email)
                        .hint_text("you@example.com")
                        .desired_width(300.0),
                );
            });

            // --- custom server fields (only for Custom provider) ---
            if app.new_account_provider == Provider::Custom {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    label_cell(ui, &colors, "IMAP host", 70.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_imap_host)
                            .hint_text("imap.example.com")
                            .desired_width(300.0),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    label_cell(ui, &colors, "SMTP host", 70.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_smtp_host)
                            .hint_text("smtp.example.com")
                            .desired_width(300.0),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    label_cell(ui, &colors, "Password", 70.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_password)
                            .password(true)
                            .desired_width(300.0),
                    );
                });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            // --- footer: primary Continue, quiet Cancel ---
            ui.horizontal(|ui| {
                let cont =
                    egui::Button::new(RichText::new("Continue").strong().color(theme::ON_ACCENT))
                        .fill(colors.accent)
                        .stroke(Stroke::NONE)
                        .min_size(egui::vec2(80.0, 0.0));
                if ui.add(cont).clicked() {
                    app.start_add_account();
                }

                ui.add_space(4.0);
                if ui.button("Cancel").clicked() {
                    app.show_add_account = false;
                }

                // Push auth status to the right if present.
                if !app.auth_status.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let shown = theme::clamp(&app.auth_status, 40);
                        ui.label(RichText::new(shown).weak().small());
                    });
                }
            });
        });

    app.show_add_account = open;
}
