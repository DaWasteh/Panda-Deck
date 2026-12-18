use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, Style, TextStyle, Visuals};
use panda_deck_hid::DEJAVU_SANS_FONT_BYTES;

/// Installs the bundled DejaVu Sans font as a symbol/Unicode fallback for egui 0.38+.
pub fn install_panda_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "dejavu_sans_fallback".to_owned(),
        Arc::new(FontData::from_static(DEJAVU_SANS_FONT_BYTES)),
    );
    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        prop.push("dejavu_sans_fallback".to_owned());
    }
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.push("dejavu_sans_fallback".to_owned());
    }
    ctx.set_fonts(fonts);
}

#[derive(Debug, Clone, Copy)]
pub struct PandaPalette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_panel: Color32,
    pub bg_card: Color32,
    pub bg_chassis: Color32,
    pub bg_input: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub dial_ring: Color32,
}

impl PandaPalette {
    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                dark: true,
                bg_canvas: Color32::from_rgb(15, 19, 27),
                bg_panel: Color32::from_rgb(22, 27, 38),
                bg_card: Color32::from_rgb(31, 38, 54),
                bg_chassis: Color32::from_rgb(12, 14, 21),
                bg_input: Color32::from_rgb(19, 24, 34),
                border: Color32::from_rgb(48, 58, 80),
                text_primary: Color32::from_rgb(240, 244, 251),
                text_muted: Color32::from_rgb(166, 178, 198),
                accent: Color32::from_rgb(76, 175, 245),
                accent_fg: Color32::from_rgb(12, 16, 24),
                ok: Color32::from_rgb(46, 204, 113),
                warn: Color32::from_rgb(245, 176, 65),
                err: Color32::from_rgb(235, 87, 87),
                dial_ring: Color32::from_rgb(56, 66, 88),
            }
        } else {
            Self {
                dark: false,
                bg_canvas: Color32::from_rgb(240, 243, 248),
                bg_panel: Color32::from_rgb(255, 255, 255),
                bg_card: Color32::from_rgb(246, 248, 252),
                bg_chassis: Color32::from_rgb(218, 224, 235),
                bg_input: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(186, 196, 214),
                text_primary: Color32::from_rgb(20, 25, 36),
                text_muted: Color32::from_rgb(72, 84, 104),
                accent: Color32::from_rgb(22, 108, 206),
                accent_fg: Color32::from_rgb(255, 255, 255),
                ok: Color32::from_rgb(24, 138, 72),
                warn: Color32::from_rgb(182, 114, 14),
                err: Color32::from_rgb(192, 46, 46),
                dial_ring: Color32::from_rgb(150, 162, 184),
            }
        }
    }
}

pub fn apply_panda_theme(ctx: &egui::Context, dark: bool) -> PandaPalette {
    let pal = PandaPalette::for_mode(dark);
    let mut style = Style::default();

    style.text_styles.insert(TextStyle::Heading, FontId::proportional(17.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.0));

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = Margin::same(10);

    let mut vis = if dark { Visuals::dark() } else { Visuals::light() };
    vis.panel_fill = pal.bg_panel;
    vis.window_fill = pal.bg_panel;
    vis.extreme_bg_color = pal.bg_input;
    vis.faint_bg_color = pal.bg_card;
    vis.override_text_color = Some(pal.text_primary);
    vis.window_stroke = Stroke::new(1.0_f32, pal.border);
    vis.window_corner_radius = CornerRadius::same(10);
    vis.menu_corner_radius = CornerRadius::same(8);
    vis.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 1,
        color: Color32::from_black_alpha(if dark { 110 } else { 42 }),
    };

    // High-contrast interactive widget states (dropdowns, combo boxes, buttons, toggles)
    vis.widgets.noninteractive.bg_fill = pal.bg_card;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    vis.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);

    vis.widgets.inactive.bg_fill = pal.bg_card;
    vis.widgets.inactive.weak_bg_fill = pal.bg_card;
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    vis.widgets.inactive.corner_radius = CornerRadius::same(6);

    vis.widgets.hovered.bg_fill = if dark {
        Color32::from_rgb(44, 54, 76)
    } else {
        Color32::from_rgb(225, 234, 248)
    };
    vis.widgets.hovered.weak_bg_fill = vis.widgets.hovered.bg_fill;
    vis.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, pal.accent);
    vis.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, pal.text_primary);
    vis.widgets.hovered.corner_radius = CornerRadius::same(6);

    vis.widgets.active.bg_fill = pal.accent;
    vis.widgets.active.weak_bg_fill = pal.accent;
    vis.widgets.active.bg_stroke = Stroke::new(1.5_f32, pal.accent);
    // NOTE: egui uses `widgets.active.fg_stroke` for `RichText::strong()` text! Keep it `text_primary`.
    vis.widgets.active.fg_stroke = Stroke::new(1.5_f32, pal.text_primary);
    vis.widgets.active.corner_radius = CornerRadius::same(6);

    vis.selection.bg_fill = if dark {
        Color32::from_rgb(36, 98, 168)
    } else {
        Color32::from_rgb(206, 228, 252)
    };
    vis.selection.stroke = Stroke::new(1.0_f32, pal.text_primary);

    style.visuals = vis;
    ctx.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    ctx.set_global_style(style);
    pal
}

/// Renders a high-contrast pill badge with solid fill and automatic foreground contrast.
pub fn status_pill(ui: &mut egui::Ui, label: &str, fill: Color32, fg: Color32) {
    egui::Frame::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(11.5).strong().color(fg));
        });
}
