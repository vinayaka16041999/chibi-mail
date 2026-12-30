use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

impl Theme {
    pub fn toggle(self) -> Self {
        match self {
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Light,
        }
    }

    pub fn is_dark(self) -> bool {
        self == Theme::Dark
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub sidebar: Color32,
    pub sidebar_alt: Color32,
    pub sidebar_text: Color32,
    pub sidebar_muted: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub accent_strong: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub star: Color32,
    pub success: Color32,
    pub danger: Color32,
}

impl Palette {
    pub fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self {
                bg: Color32::from_rgb(0xf5, 0xf6, 0xf7),
                panel: Color32::from_rgb(0xff, 0xff, 0xff),
                panel_alt: Color32::from_rgb(0xec, 0xf0, 0xf3),
                sidebar: Color32::from_rgb(0x17, 0x23, 0x3c),
                sidebar_alt: Color32::from_rgb(0x24, 0x32, 0x4d),
                sidebar_text: Color32::from_rgb(0xf7, 0xf5, 0xef),
                sidebar_muted: Color32::from_rgb(0xa9, 0xb4, 0xc5),
                text: Color32::from_rgb(0x20, 0x24, 0x2d),
                muted: Color32::from_rgb(0x5f, 0x67, 0x72),
                faint: Color32::from_rgb(0x5f, 0x68, 0x77),
                border: Color32::from_rgb(0xdf, 0xe4, 0xe9),
                accent: Color32::from_rgb(0xa9, 0x3e, 0x2e),
                accent_strong: Color32::from_rgb(0x8f, 0x32, 0x26),
                accent_soft: Color32::from_rgb(0xfc, 0xe9, 0xe2),
                on_accent: Color32::from_rgb(0xff, 0xff, 0xff),
                star: Color32::from_rgb(0x8f, 0x5f, 0x00),
                success: Color32::from_rgb(0x27, 0x6b, 0x55),
                danger: Color32::from_rgb(0xb4, 0x3c, 0x3c),
            },
            Theme::Dark => Self {
                bg: Color32::from_rgb(0x11, 0x15, 0x1c),
                panel: Color32::from_rgb(0x18, 0x1e, 0x28),
                panel_alt: Color32::from_rgb(0x22, 0x2b, 0x38),
                sidebar: Color32::from_rgb(0x0d, 0x11, 0x1a),
                sidebar_alt: Color32::from_rgb(0x1d, 0x27, 0x36),
                sidebar_text: Color32::from_rgb(0xed, 0xf0, 0xf5),
                sidebar_muted: Color32::from_rgb(0x9a, 0xa4, 0xb5),
                text: Color32::from_rgb(0xed, 0xf0, 0xf5),
                muted: Color32::from_rgb(0x9a, 0xa4, 0xb5),
                faint: Color32::from_rgb(0x8a, 0x96, 0xa8),
                border: Color32::from_rgb(0x30, 0x3a, 0x49),
                accent: Color32::from_rgb(0xf2, 0x8c, 0x6b),
                accent_strong: Color32::from_rgb(0xff, 0xad, 0x94),
                accent_soft: Color32::from_rgb(0x3a, 0x29, 0x28),
                on_accent: Color32::from_rgb(0x17, 0x23, 0x3c),
                star: Color32::from_rgb(0xe0, 0xb4, 0x5a),
                success: Color32::from_rgb(0x72, 0xc7, 0xa5),
                danger: Color32::from_rgb(0xf0, 0x8a, 0x8a),
            },
        }
    }
}

pub fn apply(ctx: &Context, theme: Theme) {
    let palette = Palette::for_theme(theme);
    let dark = theme.is_dark();
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.panel_fill = palette.bg;
    visuals.window_fill = palette.panel;
    visuals.faint_bg_color = palette.panel_alt;
    visuals.extreme_bg_color = if dark { palette.bg } else { palette.panel_alt };
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = palette.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.window_fill = palette.panel;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.window_rounding = egui::Rounding::same(16.0);
    visuals.widgets.noninteractive.bg_fill = palette.panel;
    visuals.widgets.noninteractive.weak_bg_fill = palette.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.muted);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.inactive.bg_fill = palette.panel;
    visuals.widgets.inactive.weak_bg_fill = palette.panel_alt;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);
    visuals.widgets.hovered.bg_fill = palette.panel_alt;
    visuals.widgets.hovered.weak_bg_fill = palette.panel_alt;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.muted);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);
    visuals.widgets.active.bg_fill = palette.accent_soft;
    visuals.widgets.active.weak_bg_fill = palette.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);
    visuals.widgets.open.bg_fill = palette.panel_alt;
    visuals.widgets.open.weak_bg_fill = palette.panel_alt;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette.text);
    visuals.widgets.open.rounding = egui::Rounding::same(8.0);
    ctx.set_visuals(visuals);

    let mut fonts = FontDefinitions::default();
    load_font(
        &mut fonts,
        "Chibi Sans",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    );
    load_font(
        &mut fonts,
        "Chibi Sans Bold",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    );
    load_font(
        &mut fonts,
        "Chibi Serif",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
    );
    if fonts.font_data.contains_key("Chibi Sans") {
        fonts.families.insert(
            FontFamily::Proportional,
            vec!["Chibi Sans".to_string(), "Ubuntu-Light".to_string()],
        );
    }
    fonts.families.insert(
        FontFamily::Name("Chibi Sans Bold".into()),
        vec!["Chibi Sans Bold".to_string(), "Chibi Sans".to_string()],
    );
    if fonts.font_data.contains_key("Chibi Serif") {
        fonts.families.insert(
            FontFamily::Name("Chibi Serif".into()),
            vec!["Chibi Serif".to_string(), "Chibi Sans".to_string()],
        );
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(12.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );
    ctx.set_style(style);
}

fn load_font(fonts: &mut FontDefinitions, name: &str, path: &str) {
    if let Ok(bytes) = std::fs::read(path) {
        fonts
            .font_data
            .insert(name.to_string(), FontData::from_owned(bytes));
    }
}

pub fn serif(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Chibi Serif".into()))
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name("Chibi Sans Bold".into())
}

pub fn clamp(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut result = value
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>();
    result.push('…');
    result
}

pub fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|part| part.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}
