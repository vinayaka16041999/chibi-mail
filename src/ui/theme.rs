use egui::epaint::Rounding;
use egui::{Color32, Context, Stroke, Visuals};

// Chibi Mail palette — "a writing desk": warm paper, ink text, one teal-ink
// accent. Derived from the product (mail = letters on a desk), not a template.
pub const ACCENT: Color32 = Color32::from_rgb(0x0f, 0x76, 0x6e); // deep teal ink
/// Text/icon color that sits on the accent fill — warm paper white, never pure
/// white, so primary buttons stay in the same family as the rest of the desk.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0xfd, 0xfb, 0xf7);

// Warm paper (light)
const PAPER_PAGE: Color32 = Color32::from_rgb(0xf7, 0xf4, 0xee);
const PAPER_CARD: Color32 = Color32::from_rgb(0xfd, 0xfb, 0xf7);
const PAPER_RAISED: Color32 = Color32::from_rgb(0xef, 0xe9, 0xdf);
const PAPER_INPUT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
const INK_PRIMARY: Color32 = Color32::from_rgb(0x1f, 0x1b, 0x16);
const INK_SECONDARY: Color32 = Color32::from_rgb(0x5e, 0x55, 0x4a);
const INK_MUTED: Color32 = Color32::from_rgb(0x7b, 0x72, 0x66);
const HAIRLINE_LIGHT: Color32 = Color32::from_rgb(0xe3, 0xde, 0xd4);
const SELECTION_LIGHT: Color32 = Color32::from_rgb(0xdc, 0xe8, 0xe6);

// Warm ink (dark)
const INK_PAGE: Color32 = Color32::from_rgb(0x16, 0x15, 0x13);
const INK_CARD: Color32 = Color32::from_rgb(0x1c, 0x1a, 0x18);
const INK_RAISED: Color32 = Color32::from_rgb(0x26, 0x24, 0x21);
const INK_INPUT: Color32 = Color32::from_rgb(0x12, 0x11, 0x0f);
const PAPER_TEXT_DARK: Color32 = Color32::from_rgb(0xef, 0xe9, 0xde);
const PAPER_TEXT2_DARK: Color32 = Color32::from_rgb(0xaa, 0xa3, 0x98);
const PAPER_TEXT3_DARK: Color32 = Color32::from_rgb(0x8a, 0x84, 0x7a);
const HAIRLINE_DARK: Color32 = Color32::from_rgb(0x33, 0x31, 0x2e);
const ACCENT_DARK: Color32 = Color32::from_rgb(0x17, 0xa3, 0x94); // lifted teal for dark
const SELECTION_DARK: Color32 = Color32::from_rgb(0x12, 0x38, 0x32);

/// Apply the Chibi Mail visuals + spacing for the given theme.
pub fn apply(ctx: &Context, dark: bool) {
    let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };

    if dark {
        visuals.panel_fill = INK_PAGE;
        visuals.window_fill = INK_CARD;
        visuals.faint_bg_color = INK_RAISED;
        visuals.extreme_bg_color = INK_INPUT;
        visuals.hyperlink_color = ACCENT_DARK;
        visuals.selection.bg_fill = SELECTION_DARK;
        visuals.selection.stroke = Stroke::new(1.0, ACCENT_DARK);
        visuals.widgets.hovered.bg_fill = INK_RAISED;
        visuals.widgets.hovered.weak_bg_fill = INK_RAISED;
        visuals.widgets.open.weak_bg_fill = INK_CARD;
        visuals.window_stroke = Stroke::new(1.0, HAIRLINE_DARK);
        visuals.window_rounding = Rounding::same(12.0);
    } else {
        visuals.panel_fill = PAPER_PAGE;
        visuals.window_fill = PAPER_CARD;
        visuals.faint_bg_color = PAPER_RAISED;
        visuals.extreme_bg_color = PAPER_INPUT;
        visuals.hyperlink_color = ACCENT;
        visuals.selection.bg_fill = SELECTION_LIGHT;
        visuals.selection.stroke = Stroke::new(1.0, ACCENT);
        visuals.widgets.hovered.bg_fill = PAPER_RAISED;
        visuals.widgets.hovered.weak_bg_fill = PAPER_RAISED;
        // Dialog title bars sit on the same warm paper as the body, not a gray band.
        visuals.widgets.open.weak_bg_fill = PAPER_CARD;
        visuals.window_stroke = Stroke::new(1.0, HAIRLINE_LIGHT);
        visuals.window_rounding = Rounding::same(12.0);
    }

    // Consistent control radii across every widget state.
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);
    visuals.widgets.active.rounding = Rounding::same(8.0);
    visuals.widgets.open.rounding = Rounding::same(8.0);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    // 4px-grid rhythm: tight inside controls, breathing between groups.
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.indent = 16.0;
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(10.0);
    ctx.set_style(style);
}

/// Clamp a string to at most `max` chars, appending an ellipsis when cut, so a
/// long message can never overflow a bar or dialog.
pub fn clamp(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Text + surface colors for the current theme, so panels stay consistent.
#[derive(Clone, Copy)]
pub struct Colors {
    pub primary: Color32,
    pub secondary: Color32,
    pub muted: Color32,
    pub accent: Color32,
    /// Pale accent wash for selected rows / subtle emphasis.
    pub accent_soft: Color32,
    /// Raised surface for hover / selected rows and inputs.
    pub raised: Color32,
    /// Quiet hairline for borders and separators.
    pub border: Color32,
}

impl Colors {
    pub fn for_theme(dark: bool) -> Colors {
        if dark {
            Colors {
                primary: PAPER_TEXT_DARK,
                secondary: PAPER_TEXT2_DARK,
                muted: PAPER_TEXT3_DARK,
                accent: ACCENT_DARK,
                accent_soft: SELECTION_DARK,
                raised: INK_RAISED,
                border: HAIRLINE_DARK,
            }
        } else {
            Colors {
                primary: INK_PRIMARY,
                secondary: INK_SECONDARY,
                muted: INK_MUTED,
                accent: ACCENT,
                accent_soft: SELECTION_LIGHT,
                raised: PAPER_RAISED,
                border: HAIRLINE_LIGHT,
            }
        }
    }
}
