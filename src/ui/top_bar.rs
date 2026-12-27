use egui::{Align, RichText, Ui};

use crate::app::ChibiApp;

use super::{icons, theme, widgets};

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
        let subtitle = if !app.workspace.search.trim().is_empty() {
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
        ui.label(RichText::new(subtitle).color(palette.muted).size(12.0));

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
