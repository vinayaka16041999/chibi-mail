use egui::{Context, RichText, Ui};

use crate::app::ChibiApp;
use crate::types::{Provider, ThemeMode};

use super::{theme, widgets};

pub fn show(ctx: &Context, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    let mut open = app.settings_open;
    let mut reset_requested = false;
    let mut add_account_requested = false;
    let mut done_requested = false;
    let mut save_oauth_requested = false;
    let mut copy_url_requested = false;
    let mut reconnect_requested = None;
    let mut remove_requested = None;
    let accounts = app.live_accounts.clone();

    let viewport = ctx.screen_rect();
    let modal_width = (viewport.width() - 32.0).clamp(340.0, 560.0);
    let modal_height = (viewport.height() - 32.0).clamp(280.0, 680.0);
    let scroll_max_height = (modal_height - 136.0).max(120.0);
    egui::Window::new("Settings")
        .open(&mut open)
        .resizable(true)
        .default_width(modal_width)
        .default_height(modal_height)
        .min_width(340.0)
        .min_height(280.0)
        .max_width(modal_width)
        .max_height(modal_height)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_width((modal_width - 28.0).max(300.0));
            egui::ScrollArea::vertical()
                .id_salt("settings-window-scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .max_height(scroll_max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Make the workspace yours")
                            .font(theme::serif(22.0))
                            .color(palette.text),
                    );
                    ui.add_space(16.0);
                    ui.label(RichText::new("Appearance").color(palette.muted).size(12.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        for (mode, label) in [
                            (ThemeMode::System, "System"),
                            (ThemeMode::Light, "Light"),
                            (ThemeMode::Dark, "Dark"),
                        ] {
                            if ui.selectable_label(app.theme_mode == mode, label).clicked() {
                                app.set_theme_mode(ctx, mode);
                            }
                        }
                    });
                    ui.add_space(8.0);
                    let mut split = app.split_pane;
                    if ui
                        .checkbox(&mut split, "Show reading pane beside messages")
                        .changed()
                    {
                        app.set_split_pane(split);
                    }
                    let mut compact = app.density_compact;
                    if ui.checkbox(&mut compact, "Compact density").changed() {
                        app.set_density_compact(compact);
                    }
                    ui.add_space(8.0);
                    if app.live {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Sync interval (seconds; 0 off)")
                                    .color(palette.muted)
                                    .size(12.0),
                            );
                            let mut sync = app.sync_interval_secs;
                            if ui.add(egui::DragValue::new(&mut sync).speed(1)).changed() {
                                app.set_sync_interval_secs(sync.min(86_400));
                            }
                        });
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(12.0);
                    if app.live {
                        ui.label(RichText::new("OAuth client").color(palette.text).size(13.0));
                        ui.add_space(4.0);
                        ui.label(RichText::new("Client ID").color(palette.muted).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut app.oauth_client_id_input)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Client secret")
                                .color(palette.muted)
                                .size(12.0),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.oauth_client_secret_input)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                        if widgets::button(
                            ui,
                            "Save OAuth credentials",
                            &palette,
                            widgets::ButtonKind::Secondary,
                        ) {
                            save_oauth_requested = true;
                        }
                        if let Some(url) = app.oauth_manual_url.as_deref() {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Manual sign-in URL")
                                    .color(palette.muted)
                                    .size(12.0),
                            );
                            copy_url_requested |= url_box(ui, url);
                        }
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(12.0);
                        ui.label(RichText::new("Accounts").color(palette.text).size(13.0));
                        ui.add_space(4.0);
                        if accounts.is_empty() {
                            ui.label(
                                RichText::new("No accounts configured")
                                    .color(palette.muted)
                                    .size(12.0),
                            );
                        }
                        for account in &accounts {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&account.email)
                                            .color(palette.text)
                                            .size(12.0),
                                    );
                                    let status = app.account_auth_status(&account.id);
                                    ui.label(RichText::new(status).color(palette.muted).size(11.0));
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if widgets::button(
                                            ui,
                                            "Remove",
                                            &palette,
                                            widgets::ButtonKind::Ghost,
                                        ) {
                                            remove_requested = Some(account.id.clone());
                                        }
                                        if widgets::button(
                                            ui,
                                            "Reconnect",
                                            &palette,
                                            widgets::ButtonKind::Secondary,
                                        ) {
                                            reconnect_requested = Some(account.id.clone());
                                        }
                                    },
                                );
                            });
                            ui.separator();
                        }
                    }
                    ui.add_space(12.0);
                    ui.label(RichText::new("Storage").color(palette.text).size(13.0));
                    let storage = if app.live {
                        app.live_db_path()
                    } else {
                        "In-memory synthetic messages only".to_string()
                    };
                    ui.label(RichText::new(storage).color(palette.muted).size(12.0));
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
                    ui.add_space(16.0);
                });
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
    if copy_url_requested {
        app.notify("Sign-in URL copied");
    }
    if add_account_requested {
        app.settings_open = false;
        app.show_add_account = true;
    } else if let Some(account_id) = reconnect_requested {
        app.start_reconnect_account(&account_id);
    } else if let Some(account_id) = remove_requested {
        app.remove_account(&account_id);
    } else if save_oauth_requested {
        app.save_oauth_credentials();
    } else if reset_requested {
        app.reset_demo();
    } else if done_requested {
        app.settings_open = false;
    }
}

fn url_box(ui: &mut Ui, url: &str) -> bool {
    let mut copied = false;
    ui.horizontal(|ui| {
        let text_width = (ui.available_width() - 90.0).max(80.0);
        let mut value = url.to_string();
        ui.add(
            egui::TextEdit::singleline(&mut value)
                .desired_width(text_width)
                .interactive(false),
        );
        if ui.button("Copy URL").clicked() {
            ui.ctx().copy_text(url.to_string());
            copied = true;
        }
    });
    copied
}

pub fn show_add_account(ctx: &Context, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    let mut open = app.show_add_account;
    let mut continue_requested = false;
    let mut cancel_requested = false;
    let mut copy_url_requested = false;
    let viewport = ctx.screen_rect();
    let modal_width = (viewport.width() - 32.0).clamp(320.0, 500.0);
    let modal_height = (viewport.height() - 32.0).clamp(260.0, 540.0);

    egui::Window::new("Add account")
        .open(&mut open)
        .resizable(true)
        .default_width(modal_width)
        .default_height(520.0)
        .min_width(320.0)
        .min_height(240.0)
        .max_width(modal_width)
        .max_height(modal_height)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.set_width((modal_width - 28.0).max(280.0));
            egui::ScrollArea::vertical()
                .id_salt("add-account-scroll")
                .max_height((modal_height - 136.0).max(120.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Provider").color(palette.muted).size(12.0));
                        egui::ComboBox::from_id_salt("provider")
                            .selected_text(app.new_account_provider.label())
                            .show_ui(ui, |ui| {
                                for provider in
                                    [Provider::Gmail, Provider::Outlook, Provider::Custom]
                                {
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
                    ui.label(RichText::new("Email").color(palette.muted).size(12.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut app.new_account_email)
                            .hint_text("you@example.com")
                            .desired_width(f32::INFINITY),
                    );
                    if app.new_account_provider == Provider::Custom {
                        ui.add_space(8.0);
                        ui.label(RichText::new("IMAP host").color(palette.muted).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut app.new_imap_host)
                                .hint_text("imap.example.com")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(8.0);
                        ui.label(RichText::new("SMTP host").color(palette.muted).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut app.new_smtp_host)
                                .hint_text("smtp.example.com")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(8.0);
                        ui.label(RichText::new("Password").color(palette.muted).size(12.0));
                        ui.add(
                            egui::TextEdit::singleline(&mut app.new_password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                    }
                    if let Some(url) = app.oauth_manual_url.as_deref() {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Manual sign-in URL")
                                .color(palette.muted)
                                .size(12.0),
                        );
                        copy_url_requested |= url_box(ui, url);
                    }
                    if !app.auth_status.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(&app.auth_status)
                                .color(palette.muted)
                                .size(12.0),
                        );
                    }
                    ui.add_space(16.0);
                });
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, "Continue", &palette, widgets::ButtonKind::Primary) {
                    continue_requested = true;
                }
                ui.add_space(8.0);
                if widgets::button(ui, "Cancel", &palette, widgets::ButtonKind::Ghost) {
                    cancel_requested = true;
                }
            });
        });
    app.show_add_account = open;
    if copy_url_requested {
        app.notify("Sign-in URL copied");
    }
    if continue_requested {
        app.start_add_account();
    } else if cancel_requested {
        app.show_add_account = false;
    }
}
