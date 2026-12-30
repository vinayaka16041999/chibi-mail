use egui::{Align, RichText, Ui};

use crate::app::ChibiApp;
use crate::types::ThemeMode;

use super::{icons, theme, widgets};

pub fn compact_subtitle(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("invalid_grant") || lower.contains("token has been expired or revoked") {
        return "Sign-in expired · reconnect in Settings".to_string();
    }
    let single = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() > 56 {
        let mut s: String = single.chars().take(55).collect();
        s.push('…');
        s
    } else {
        single
    }
}

pub fn panel_height(window_width: f32) -> f32 {
    if window_width < 1000.0 {
        116.0
    } else {
        76.0
    }
}

fn raw_subtitle(app: &ChibiApp) -> String {
    if !app.workspace.search.trim().is_empty() {
        format!("Results for “{}”", app.workspace.search.trim())
    } else if app.live {
        app.live_status.clone()
    } else if app.workspace.folder == crate::workspace::Folder::Inbox {
        format!(
            "{} unread · synthetic workspace",
            app.workspace.unread_count()
        )
    } else {
        "Synthetic workspace · no network".to_string()
    }
}

fn heading(ui: &mut Ui, app: &ChibiApp, palette: &theme::Palette, subtitle_width: f32) {
    let title = app.workspace.folder.label();
    ui.label(
        RichText::new(title)
            .font(theme::serif(26.0))
            .color(palette.text),
    );
    ui.add_space(12.0);
    let raw_subtitle = raw_subtitle(app);
    let short_subtitle = compact_subtitle(&raw_subtitle);
    let sub_color = if short_subtitle.starts_with("Sign-in expired") {
        palette.accent
    } else {
        palette.muted
    };
    let sub_resp = ui.add_sized(
        [subtitle_width, 18.0],
        egui::Label::new(RichText::new(&short_subtitle).color(sub_color).size(12.0)).truncate(),
    );
    let pixel_truncated = raw_subtitle.chars().count() > (subtitle_width / 6.0).max(1.0) as usize;
    if short_subtitle != raw_subtitle || pixel_truncated {
        sub_resp.on_hover_text(&raw_subtitle);
    }
}

fn search_field(
    ui: &mut Ui,
    app: &mut ChibiApp,
    width: f32,
    palette: &theme::Palette,
    reserve_clear: bool,
) {
    let mut clear_requested = false;
    let mut remote_requested = false;
    ui.horizontal(|ui| {
        if reserve_clear {
            if app.workspace.search.is_empty() {
                let _ = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
            } else if widgets::icon_button(ui, icons::Icon::Close, "Clear search", palette, 14.0) {
                clear_requested = true;
            }
        }
        let clear_width = if reserve_clear { 44.0 } else { 0.0 };
        let response = ui.add(
            egui::TextEdit::singleline(&mut app.workspace.search)
                .id(egui::Id::new("chibi-mail-search"))
                .hint_text("Search mail")
                .desired_width((width - clear_width).max(80.0))
                .text_color(palette.text),
        );
        let enter_pressed = ui.input(|input| input.key_pressed(egui::Key::Enter));
        let remote_enter =
            enter_pressed && !clear_requested && (response.has_focus() || response.lost_focus());
        if response.changed() && !clear_requested && !remote_enter {
            app.workspace.selected_id = None;
            app.narrow_reader = false;
            app.search_live();
        }
        if remote_enter {
            remote_requested = true;
        }
        response.on_hover_text(if app.live {
            "Search live mail"
        } else {
            "Search this synthetic workspace"
        });
    });
    if clear_requested {
        app.workspace.search.clear();
        app.workspace.live_search_active = false;
        app.workspace.selected_id = None;
        app.narrow_reader = false;
        app.search_live();
    } else if remote_requested {
        app.search_live_remote_now();
    }
}

fn show_wide(ui: &mut Ui, app: &mut ChibiApp, palette: &theme::Palette) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        let subtitle_width = (ui.available_width() * 0.30).clamp(80.0, 220.0);
        heading(ui, app, palette, subtitle_width);
        let search_width = (ui.available_width() - 160.0).clamp(120.0, 230.0);
        let mut sync_requested = false;
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, icons::Icon::Settings, "Settings", palette, 18.0) {
                app.settings_open = true;
            }
            let theme_icon = if app.appearance.is_dark() {
                icons::Icon::Sun
            } else {
                icons::Icon::Moon
            };
            if widgets::icon_button(ui, theme_icon, "Switch theme", palette, 18.0) {
                let mode = if app.appearance.is_dark() {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                app.set_theme_mode(ui.ctx(), mode);
            }
            if widgets::icon_button(
                ui,
                icons::Icon::Refresh,
                if app.live { "Sync mail" } else { "Refresh" },
                palette,
                18.0,
            ) {
                sync_requested = true;
            }
            search_field(ui, app, search_width, palette, true);
        });
        if sync_requested {
            if app.live {
                app.trigger_manual_sync();
            } else {
                app.reset_demo();
            }
        }
        ui.add_space(16.0);
    });
}

fn show_compact(ui: &mut Ui, app: &mut ChibiApp, palette: &theme::Palette) {
    let mut sync_requested = false;
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let subtitle_width = (ui.available_width() - 240.0).clamp(40.0, 180.0);
        heading(ui, app, palette, subtitle_width);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, icons::Icon::Settings, "Settings", palette, 18.0) {
                app.settings_open = true;
            }
            let theme_icon = if app.appearance.is_dark() {
                icons::Icon::Sun
            } else {
                icons::Icon::Moon
            };
            if widgets::icon_button(ui, theme_icon, "Switch theme", palette, 18.0) {
                let mode = if app.appearance.is_dark() {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                app.set_theme_mode(ui.ctx(), mode);
            }
            if widgets::icon_button(
                ui,
                icons::Icon::Refresh,
                if app.live { "Sync mail" } else { "Refresh" },
                palette,
                18.0,
            ) {
                sync_requested = true;
            }
        });
        ui.add_space(16.0);
    });
    if sync_requested {
        if app.live {
            app.trigger_manual_sync();
        } else {
            app.reset_demo();
        }
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let search_width = (ui.available_width() - 32.0).max(120.0);
        search_field(
            ui,
            app,
            search_width,
            palette,
            !app.workspace.search.is_empty(),
        );
        ui.add_space(16.0);
    });
}

pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    if ui.ctx().screen_rect().width() < 1000.0 {
        show_compact(ui, app, &palette);
    } else {
        show_wide(ui, app, &palette);
    }
}

#[cfg(test)]
mod tests {
    use super::compact_subtitle;

    #[test]
    fn expired_oauth_error_becomes_friendly_single_line() {
        let raw = "Live mail: authentication failed: refresh endpoint returned 400 Bad Request: {\n  \"error\": \"invalid_grant\",\n  \"error_description\": \"Token has been expired or revoked.\"\n}";
        assert_eq!(
            compact_subtitle(raw),
            "Sign-in expired · reconnect in Settings"
        );
    }

    #[test]
    fn long_multiline_status_is_flattened_and_truncated() {
        let raw = "Live mail: something\nwent wrong with a very long status message that should stay on one line";
        let got = compact_subtitle(raw);
        assert!(!got.contains('\n'));
        assert!(got.ends_with('…'));
        assert!(got.chars().count() <= 56);
    }
}
