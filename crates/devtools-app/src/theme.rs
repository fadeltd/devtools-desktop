//! The site's design system: flat tones, hairline borders and one accent.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, Vec2,
    epaint::text::{FontTweak, VariationCoords},
    style::WidgetVisuals,
};

pub const BG: Color32 = Color32::from_rgb(0x12, 0x13, 0x16);
pub const SURFACE: Color32 = Color32::from_rgb(0x1c, 0x1d, 0x22);
pub const SURFACE_2: Color32 = Color32::from_rgb(0x24, 0x25, 0x2c);
pub const GUTTER: Color32 = Color32::from_rgb(0x16, 0x17, 0x1b);
pub const BORDER: Color32 = Color32::from_rgb(0x2d, 0x2e, 0x37);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x3e, 0x40, 0x4d);
pub const FG: Color32 = Color32::from_rgb(0xed, 0xed, 0xed);
pub const MUTED: Color32 = Color32::from_rgb(0x8b, 0x8d, 0x98);
pub const FAINT: Color32 = Color32::from_rgb(0x52, 0x54, 0x5d);
/// Focus and active state only.
pub const ACCENT: Color32 = Color32::from_rgb(0x38, 0xbd, 0xf8);
const ACCENT_DIM: Color32 = Color32::from_rgb(0x00, 0x49, 0x65);
/// Diff and validation only.
pub const ADD: Color32 = Color32::from_rgb(0x22, 0xc5, 0x5e);
pub const DEL: Color32 = Color32::from_rgb(0xef, 0x44, 0x44);
pub const WARN: Color32 = Color32::from_rgb(0xf5, 0x9e, 0x0b);

pub const CONTROL_HEIGHT: f32 = 28.0;
pub const CONTROL_RADIUS: u8 = 4;
pub const PANEL_RADIUS: u8 = 6;
pub const HAIRLINE: Stroke = Stroke { width: 1.0, color: BORDER };

/// Inter at weight 600, for titles.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    ctx.style_mut_of(Theme::Dark, |style| {
        style.text_styles = [
            (TextStyle::Heading, semibold(14.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(12.5)),
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = Vec2::new(6.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.interact_size.y = CONTROL_HEIGHT;
        style.spacing.icon_width = 14.0;
        style.spacing.icon_width_inner = 8.0;
        style.spacing.window_margin = Margin::same(0);
        style.animation_time = 0.0;

        let visuals = &mut style.visuals;
        visuals.panel_fill = BG;
        visuals.window_fill = SURFACE;
        visuals.window_stroke = HAIRLINE;
        visuals.window_corner_radius = CornerRadius::same(PANEL_RADIUS);
        visuals.menu_corner_radius = CornerRadius::same(PANEL_RADIUS);
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.extreme_bg_color = BG;
        visuals.faint_bg_color = SURFACE;
        visuals.warn_fg_color = WARN;
        visuals.error_fg_color = DEL;
        visuals.hyperlink_color = FG;
        visuals.weak_text_color = Some(MUTED);
        visuals.selection.bg_fill = ACCENT_DIM;
        visuals.selection.stroke = Stroke::new(1.0, FG);
        visuals.text_cursor.stroke = Stroke::new(2.0, ACCENT);

        let widget = |fill, border, text| WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: fill,
            bg_stroke: Stroke::new(1.0, border),
            corner_radius: CornerRadius::same(CONTROL_RADIUS),
            fg_stroke: Stroke::new(1.0, text),
            expansion: 0.0,
        };
        visuals.widgets.noninteractive = widget(SURFACE, BORDER, FG);
        visuals.widgets.inactive = widget(SURFACE, BORDER, FG);
        visuals.widgets.hovered = widget(SURFACE_2, BORDER_STRONG, FG);
        // egui also uses this for keyboard focus, which gets the accent ring.
        visuals.widgets.active =
            WidgetVisuals { bg_stroke: Stroke::new(2.0, ACCENT), ..widget(SURFACE_2, ACCENT, FG) };
        visuals.widgets.open = widget(SURFACE_2, BORDER_STRONG, FG);
    });
}

/// Inter and JetBrains Mono first, then egui's own fonts. eframe looks up
/// anything still missing, such as Japanese, in the system's fonts.
fn fonts() -> FontDefinitions {
    const INTER: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
    // "NL" has no ligatures: data must show the characters that are there, not
    // == drawn as one long sign.
    const MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMonoNL-Regular.ttf");

    let mut fonts = FontDefinitions::default();
    let semibold =
        FontTweak { coords: VariationCoords::new([(b"wght", 600.0)]), ..Default::default() };
    fonts.font_data.insert("inter".into(), Arc::new(FontData::from_static(INTER)));
    fonts
        .font_data
        .insert("inter-semibold".into(), Arc::new(FontData::from_static(INTER).tweak(semibold)));
    fonts.font_data.insert("mono".into(), Arc::new(FontData::from_static(MONO)));

    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let family = |first: &str| {
        let mut names = vec![first.to_owned()];
        names.extend(fallback.iter().cloned());
        names
    };
    fonts.families.insert(FontFamily::Proportional, family("inter"));
    fonts.families.insert(FontFamily::Monospace, family("mono"));
    fonts.families.insert(FontFamily::Name("semibold".into()), family("inter-semibold"));
    fonts
}
