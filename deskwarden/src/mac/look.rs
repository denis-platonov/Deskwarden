//! Fonts and colours: the Windows app's, for the few things this window
//! draws. The values are `kit::tokens`' until the kit itself is shared.

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke};

/// The heavier face's family name.
pub const SEMIBOLD: &str = "semibold";

/// macOS's widest-covering font, for names in scripts the app's own lack.
const FALLBACK: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";

#[derive(Clone, Copy)]
pub struct Palette {
    pub ink: Color32,
    pub muted: Color32,
    pub label: Color32,
    pub card: Color32,
    pub list: Color32,
    pub window: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub hairline: Color32,
    pub border: Color32,
    pub blue: Color32,
    pub blue_hover: Color32,
    pub error: Color32,
}

/// The navy rail, the same in light and dark.
pub const RAIL: Color32 = Color32::from_rgb(0x14, 0x30, 0x7a);
pub const RAIL_ACTIVE: Color32 = Color32::from_rgb(0x2b, 0x4a, 0x9c);
pub const ON_RAIL: Color32 = Color32::from_rgb(0xdf, 0xe7, 0xfb);

const LIGHT: Palette = Palette {
    ink: Color32::from_rgb(0x20, 0x1e, 0x1d),
    muted: Color32::from_rgb(0x60, 0x5d, 0x5d),
    label: Color32::from_rgb(0x7d, 0x79, 0x79),
    card: Color32::from_rgb(0xff, 0xff, 0xff),
    list: Color32::from_rgb(0xfa, 0xf9, 0xf8),
    window: Color32::from_rgb(0xf5, 0xf4, 0xf2),
    field: Color32::from_rgb(0xf3, 0xf2, 0xf0),
    hover: Color32::from_rgb(0xf1, 0xf0, 0xee),
    selected: Color32::from_rgb(0xdb, 0xe4, 0xf7),
    hairline: Color32::from_rgb(0xe8, 0xe6, 0xe3),
    border: Color32::from_rgb(0xe0, 0xde, 0xda),
    blue: Color32::from_rgb(0x1b, 0x3f, 0xa0),
    blue_hover: Color32::from_rgb(0x14, 0x30, 0x7a),
    error: Color32::from_rgb(0xb4, 0x23, 0x18),
};

const DARK: Palette = Palette {
    ink: Color32::from_rgb(0xf2, 0xf0, 0xee),
    muted: Color32::from_rgb(0xb0, 0xad, 0xaa),
    label: Color32::from_rgb(0x9b, 0x98, 0x95),
    card: Color32::from_rgb(0x26, 0x24, 0x23),
    list: Color32::from_rgb(0x1f, 0x1d, 0x1c),
    window: Color32::from_rgb(0x18, 0x17, 0x16),
    field: Color32::from_rgb(0x2d, 0x2b, 0x2a),
    hover: Color32::from_rgb(0x30, 0x2e, 0x2d),
    selected: Color32::from_rgb(0x2a, 0x3d, 0x70),
    hairline: Color32::from_rgb(0x30, 0x2e, 0x2c),
    border: Color32::from_rgb(0x40, 0x3d, 0x3a),
    blue: Color32::from_rgb(0x3b, 0x74, 0xe8),
    blue_hover: Color32::from_rgb(0x5a, 0x8a, 0xf0),
    error: Color32::from_rgb(0xf0, 0x78, 0x6e),
};

/// The colours for the theme macOS is in.
pub fn palette(ctx: &egui::Context) -> Palette {
    match ctx.theme() {
        egui::Theme::Dark => DARK,
        egui::Theme::Light => LIGHT,
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Registers the fonts and restyles egui's own widgets, once.
pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add("archivo", include_bytes!("../../assets/fonts/Archivo-Regular.ttf"));
    add("archivo-semibold", include_bytes!("../../assets/fonts/Archivo-SemiBold.ttf"));
    add("cyrillic", include_bytes!("../../assets/fonts/NotoSans-Cyrillic-Regular.ttf"));
    add("cyrillic-semibold", include_bytes!("../../assets/fonts/NotoSans-Cyrillic-SemiBold.ttf"));
    let fallback = std::fs::read(FALLBACK).ok().map(|bytes| {
        fonts.font_data.insert("fallback".into(), Arc::new(FontData::from_owned(bytes)));
        "fallback".to_string()
    });
    let shipped = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, own) in [
        (FontFamily::Proportional, ["archivo", "cyrillic"]),
        (FontFamily::Name(SEMIBOLD.into()), ["archivo-semibold", "cyrillic-semibold"]),
    ] {
        let faces = own
            .iter()
            .map(|name| name.to_string())
            .chain(shipped.iter().cloned())
            .chain(fallback.iter().cloned())
            .collect();
        fonts.families.insert(family, faces);
    }
    ctx.set_fonts(fonts);

    for (theme, p) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] {
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.text_styles.insert(egui::TextStyle::Body, regular(14.0));
            style.text_styles.insert(egui::TextStyle::Button, regular(13.5));
            let v = &mut style.visuals;
            v.panel_fill = p.window;
            v.window_fill = p.card;
            v.extreme_bg_color = p.field;
            v.override_text_color = Some(p.ink);
            v.selection.bg_fill = p.selected;
            v.selection.stroke = Stroke::new(1.0, p.blue);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.hairline);
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = CornerRadius::same(8);
                w.bg_stroke = Stroke::new(1.0, p.border);
                w.weak_bg_fill = p.card;
                w.bg_fill = p.card;
                w.expansion = 0.0;
            }
            v.widgets.hovered.weak_bg_fill = p.hover;
            v.widgets.active.weak_bg_fill = p.hairline;
        });
    }
}
