use egui::{Context, RichText, Ui};

use crate::types::Provider;

use crate::app::ChibiApp;

use super::{theme, widgets};

pub fn show(ctx: &Context, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    let mut open = app.settings_open;
    let mut reset_requested = false;
    let mut add_account_requested = false;
    let mut done_requested = false;

    egui::Window::new("Settings")
        .open(&mut open)
        .resizable(false)
        .default_width(460.0)
        .default_height(540.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_max_width(410.0);
            ui.label(
                RichText::new("Make the workspace yours")
                    .font(theme::serif(22.0))
                    .color(palette.text),
            );
            ui.add_space(20.0);
            ui.label(RichText::new("Appearance").color(palette.muted).size(12.0));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(app.appearance == theme::Theme::Light, "Light")
                    .clicked()
                {
                    app.appearance = theme::Theme::Light;
                    theme::apply(ctx, app.appearance);
                }
                ui.add_space(8.0);
                if ui
                    .selectable_label(app.appearance == theme::Theme::Dark, "Dark")
                    .clicked()
                {
                    app.appearance = theme::Theme::Dark;
                    theme::apply(ctx, app.appearance);
                }
            });
            ui.add_space(20.0);
            ui.separator();
            ui.add_space(16.0);
            ui.label(
                RichText::new(if app.live {
                    "Live mail"
                } else {
                    "Local workspace"
                })
                .color(palette.muted)
                .size(12.0),
            );
            ui.add_space(8.0);
            ui.label(RichText::new("Storage").color(palette.text).size(13.0));
            let storage = if app.live {
                app.live_db_path()
            } else {
                "In-memory synthetic messages only".to_string()
            };
            ui.label(RichText::new(storage).color(palette.muted).size(12.0));
            ui.add_space(12.0);
            ui.label(RichText::new("Accounts").color(palette.text).size(13.0));
            if app.live && app.live_accounts.len() > 1 {
                let accounts = app.live_accounts.clone();
                egui::ComboBox::from_id_salt("live-account")
                    .selected_text(app.live_account_label())
                    .show_ui(ui, |ui| {
                        for account in accounts {
                            if ui
                                .selectable_label(
                                    Some(account.id.as_str()) == app.live_account_id.as_deref(),
                                    &account.email,
                                )
                                .clicked()
                            {
                                app.select_live_account(account.id);
                            }
                        }
                    });
            } else {
                let accounts = if app.live {
                    app.live_account_label()
                } else {
                    "Not connected · no credentials requested".to_string()
                };
                ui.label(RichText::new(accounts).color(palette.muted).size(12.0));
            }
            ui.add_space(12.0);
            ui.label(RichText::new("Network").color(palette.text).size(13.0));
            ui.label(
                RichText::new(if app.live {
                    "IMAP/SMTP enabled"
                } else {
                    "No mail servers or email sending"
                })
                .color(palette.muted)
                .size(12.0),
            );
            ui.add_space(20.0);
            ui.separator();
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if app.live {
                    if widgets::button(ui, "Add account", &palette, widgets::ButtonKind::Ghost) {
                        add_account_requested = true;
                    }
                    if widgets::button(ui, "Reload mail", &palette, widgets::ButtonKind::Ghost) {
                        reset_requested = true;
                    }
                } else if widgets::button(ui, "Restore demo", &palette, widgets::ButtonKind::Ghost)
                {
                    reset_requested = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::button(ui, "Done", &palette, widgets::ButtonKind::Primary) {
                        done_requested = true;
                    }
                });
            });
        });
    app.settings_open = open;
    if add_account_requested {
        app.settings_open = false;
        app.show_add_account = true;
    } else if reset_requested {
        app.reset_demo();
    } else if done_requested {
        app.settings_open = false;
    }
}

fn label_cell(ui: &mut Ui, palette: &theme::Palette, text: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.vertical_centered(|ui| {
        ui.label(RichText::new(text).color(palette.muted).size(13.0));
    });
}

pub fn show_add_account(ctx: &Context, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    let mut open = app.show_add_account;
    let mut continue_requested = false;
    let mut cancel_requested = false;

    egui::Window::new("Add account")
        .open(&mut open)
        .resizable(true)
        .default_width(480.0)
        .default_height(360.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_max_width(440.0);
            ui.horizontal(|ui| {
                label_cell(ui, &palette, "Provider", 70.0);
                egui::ComboBox::from_id_salt("provider")
                    .selected_text(app.new_account_provider.label())
                    .show_ui(ui, |ui| {
                        for provider in [Provider::Gmail, Provider::Outlook, Provider::Custom] {
                            if ui
                                .selectable_label(
                                    app.new_account_provider == provider,
                                    provider.label(),
                                )
                                .clicked()
                            {
                                app.new_account_provider = provider;
                            }
                        }
                    });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                label_cell(ui, &palette, "Email", 70.0);
                ui.add(
                    egui::TextEdit::singleline(&mut app.new_account_email)
                        .hint_text("you@example.com")
                        .desired_width(300.0),
                );
            });

            if app.new_account_provider == Provider::Custom {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    label_cell(ui, &palette, "IMAP host", 70.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_imap_host)
                            .hint_text("imap.example.com")
                            .desired_width(300.0),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    label_cell(ui, &palette, "SMTP host", 70.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_smtp_host)
                            .hint_text("smtp.example.com")
                            .desired_width(300.0),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    label_cell(ui, &palette, "Password", 70.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_password)
                            .password(true)
                            .desired_width(300.0),
                    );
                });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, "Continue", &palette, widgets::ButtonKind::Primary) {
                    continue_requested = true;
                }
                ui.add_space(8.0);
                if widgets::button(ui, "Cancel", &palette, widgets::ButtonKind::Ghost) {
                    cancel_requested = true;
                }
                if !app.auth_status.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(theme::clamp(&app.auth_status, 40))
                                .color(palette.muted)
                                .size(11.0),
                        );
                    });
                }
            });
        });
    app.show_add_account = open;
    if continue_requested {
        app.start_add_account();
    } else if cancel_requested {
        app.show_add_account = false;
    }
}
