use egui::epaint::Rounding;
use egui::{Color32, Rect, RichText, Ui};

use crate::app::ChibiApp;
use crate::types::MailboxRole;
use crate::ui::{icons, theme};

/// A quiet, clickable navigation row: optional icon, label, optional unread
/// badge, with hover + selected (accent) states. Returns true when clicked.
fn nav_row(
    ui: &mut Ui,
    c: &theme::Colors,
    icon: Option<icons::Icon>,
    label: &str,
    selected: bool,
    badge: Option<u32>,
) -> bool {
    let h = 32.0;
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());

    // surface: selected = accent wash, hover = raised, else transparent
    let bg = if selected {
        c.accent_soft
    } else if resp.hovered() {
        c.raised
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), bg);
    }
    // selected: a 3px accent bar on the left edge
    if selected {
        let bar = Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 3.0, rect.max.y));
        ui.painter().rect_filled(bar, Rounding::ZERO, c.accent);
    }

    let text_color = if selected { c.primary } else { c.secondary };
    let mut x = rect.min.x + 10.0;
    if let Some(ic) = icon {
        let ir = Rect::from_min_size(
            egui::pos2(x, rect.center().y - 8.0),
            egui::vec2(16.0, 16.0),
        );
        icons::draw(ui.painter(), ir, ic, text_color, 1.6);
        x += 24.0;
    }

    // label, vertically centered
    let right_pad = if badge.unwrap_or(0) > 0 { 40.0 } else { 10.0 };
    let label_rect = Rect::from_min_max(
        egui::pos2(x, rect.min.y),
        egui::pos2(rect.max.x - right_pad, rect.max.y),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(label_rect));
    child.vertical_centered(|ui| {
        ui.label(RichText::new(label).color(text_color).size(14.0));
    });

    // unread badge, right aligned, quiet mono
    if badge.unwrap_or(0) > 0 {
        let badge_rect = Rect::from_min_max(
            egui::pos2(rect.max.x - 38.0, rect.min.y),
            egui::pos2(rect.max.x - 8.0, rect.max.y),
        );
        let mut b = ui.new_child(egui::UiBuilder::new().max_rect(badge_rect));
        b.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(badge.unwrap().to_string())
                        .color(c.muted)
                        .small()
                        .monospace(),
                );
            });
        });
    }

    resp.clicked()
}

/// A small section header: quiet, muted, sentence case.
fn section(ui: &mut Ui, c: &theme::Colors, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).small().color(c.muted));
    ui.add_space(4.0);
}

/// Left sidebar: compose, accounts, mailboxes, settings.
pub fn show(ui: &mut Ui, app: &mut ChibiApp) {
    let c = theme::Colors::for_theme(app.dark);

    ui.add_space(4.0);

    // --- Compose: the one primary action, icon + label ------------------
    {
        let btn = egui::Button::new(RichText::new("Compose").color(theme::ON_ACCENT))
            .fill(c.accent)
            .stroke(egui::Stroke::NONE)
            .min_size(egui::vec2(ui.available_width(), 34.0));
        if ui.add(btn).clicked() {
            app.open_compose();
        }
    }

    // --- Accounts -------------------------------------------------------
    section(ui, &c, "Accounts");
    if app.accounts.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new("No accounts yet").small().color(c.muted));
        ui.add_space(4.0);
        if ui.small_button("Add account").clicked() {
            app.show_add_account = true;
        }
    } else {
        let selected_account = app.selected_account.clone();
        let mut clicked: Option<String> = None;
        for acct in &app.accounts {
            let selected = selected_account.as_deref() == Some(acct.id.as_str());
            let label = if acct.display_name.is_empty() {
                acct.email.clone()
            } else {
                acct.display_name.clone()
            };
            if nav_row(ui, &c, None, &label, selected, None) {
                clicked = Some(acct.id.clone());
            }
        }
        if let Some(id) = clicked {
            app.selected_account = Some(id);
            app.refresh_mailboxes();
        }
    }

    // --- Mailboxes ------------------------------------------------------
    section(ui, &c, "Mailboxes");
    if app.mailboxes.is_empty() {
        ui.add_space(2.0);
        ui.label(RichText::new("No mailboxes").small().color(c.muted));
    } else {
        let selected_mailbox = app.selected_mailbox;
        let mut clicked: Option<usize> = None;
        for (i, mb) in app.mailboxes.iter().enumerate() {
            let selected = selected_mailbox == Some(i);
            let icon = match mb.role {
                MailboxRole::Inbox => icons::Icon::Inbox,
                MailboxRole::Sent => icons::Icon::Sent,
                MailboxRole::Drafts => icons::Icon::Drafts,
                MailboxRole::All => icons::Icon::All,
                MailboxRole::Archive => icons::Icon::Archive,
                MailboxRole::Spam => icons::Icon::Spam,
                MailboxRole::Trash => icons::Icon::Trash,
                MailboxRole::Other => icons::Icon::for_mailbox(&mb.name),
            };
            let badge = if mb.unread > 0 { Some(mb.unread) } else { None };
            if nav_row(ui, &c, Some(icon), &mb.name, selected, badge) {
                clicked = Some(i);
            }
        }
        if let Some(i) = clicked {
            app.select_mailbox(i);
        }
    }

    // --- Settings (bottom) ----------------------------------------------
    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.add_space(8.0);
        if nav_row(ui, &c, Some(icons::Icon::Settings), "Settings", false, None) {
            app.show_settings = true;
        }
    });
}
