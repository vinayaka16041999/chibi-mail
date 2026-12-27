use egui::{Align, RichText, Ui};

use crate::app::ChibiApp;

use super::{icons, theme, widgets};

fn compact_subtitle(raw: &str) -> String {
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

pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let palette = theme::Palette::for_theme(app.appearance);
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        let title = app.workspace.folder.label();
        ui.label(
            RichText::new(title)
                .font(theme::serif(26.0))
                .color(palette.text),
        );
        ui.add_space(12.0);
        let raw_subtitle = if !app.workspace.search.trim().is_empty() {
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
        };
        let short_subtitle = compact_subtitle(&raw_subtitle);
        let is_auth_err = short_subtitle.starts_with("Sign-in expired");
        let sub_color = if is_auth_err {
            palette.accent
        } else {
            palette.muted
        };
        let sub_resp = ui.add(
            egui::Label::new(RichText::new(&short_subtitle).color(sub_color).size(12.0)).truncate(),
        );
        if short_subtitle != raw_subtitle {
            sub_resp.on_hover_text(&raw_subtitle);
        }

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, icons::Icon::Settings, "Settings", &palette, 18.0) {
                app.settings_open = true;
            }
            let theme_icon = if app.appearance.is_dark() {
                icons::Icon::Sun
            } else {
                icons::Icon::Moon
            };
            if widgets::icon_button(ui, theme_icon, "Switch theme", &palette, 18.0) {
                app.appearance = app.appearance.toggle();
                theme::apply(ui.ctx(), app.appearance);
            }

            ui.add_space(8.0);
            let response = ui.add(
                egui::TextEdit::singleline(&mut app.workspace.search)
                    .hint_text("Search mail")
                    .desired_width(230.0)
                    .text_color(palette.text),
            );
            if response.changed() {
                app.workspace.selected_id = None;
                app.narrow_reader = false;
                app.search_live();
            }
            response.on_hover_text(if app.live {
                "Search live mail"
            } else {
                "Search this synthetic workspace"
            });
        });
        ui.add_space(16.0);
    });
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
