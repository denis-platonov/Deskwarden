//! What this window adds to the shared look: a font for scripts the design's
//! own lack, the theme and text size from Settings, and the strip its title bar leaves.

use std::sync::Arc;

use deskwarden_core::i18n::{self, Fonts};
use deskwarden_core::look::{TextSize, ThemeChoice};
use deskwarden_ui::kit::{tips, tokens};
#[cfg(not(target_os = "linux"))]
use deskwarden_ui::theme::SystemFaces;
use deskwarden_ui::theme::{self, SystemFonts};
use eframe::egui::{self, FontData, Rect, Sense, Ui, ViewportCommand};

/// macOS's widest-covering font, for names in scripts the app's own lack.
#[cfg(not(target_os = "linux"))]
const FALLBACK: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";

#[cfg(not(target_os = "linux"))]
fn fallbacks() -> Vec<(&'static str, u32)> {
    vec![(FALLBACK, 0)]
}

#[cfg(target_os = "linux")]
use crate::linux::{faces, fallbacks};

/// Linux names each face by its whole path.
const FONTS: &str = if crate::ON_LINUX { "/" } else { "/System/Library/Fonts" };

/// macOS's faces for each script the design's own lack, in [`FONTS`]. The
/// members of a collection are named by number, so a test below checks on a
/// Mac that each draws its script and that the heavier ones are heavier.
#[cfg(not(target_os = "linux"))]
fn faces(need: Fonts) -> Option<SystemFaces> {
    Some(match need {
        Fonts::Bundled => return None,
        Fonts::Greek => SystemFaces {
            regular: &[("Supplemental/Arial.ttf", 0)],
            semibold: &[("Supplemental/Arial Bold.ttf", 0)],
            bold: &[("Supplemental/Arial Bold.ttf", 0)],
        },
        Fonts::ChineseSimplified => SystemFaces {
            regular: &[("Hiragino Sans GB.ttc", 0), ("STHeiti Light.ttc", 1)],
            semibold: &[("Hiragino Sans GB.ttc", 2), ("STHeiti Medium.ttc", 1)],
            bold: &[("Hiragino Sans GB.ttc", 2), ("STHeiti Medium.ttc", 1)],
        },
        Fonts::ChineseTraditional => SystemFaces {
            regular: &[("STHeiti Light.ttc", 0)],
            semibold: &[("STHeiti Medium.ttc", 0)],
            bold: &[("STHeiti Medium.ttc", 0)],
        },
        Fonts::Japanese => SystemFaces {
            regular: &[("\u{30d2}\u{30e9}\u{30ad}\u{3099}\u{30ce}\u{89d2}\u{30b3}\u{3099}\u{30b7}\u{30c3}\u{30af} W4.ttc", 0)],
            semibold: &[("\u{30d2}\u{30e9}\u{30ad}\u{3099}\u{30ce}\u{89d2}\u{30b3}\u{3099}\u{30b7}\u{30c3}\u{30af} W6.ttc", 0)],
            bold: &[("\u{30d2}\u{30e9}\u{30ad}\u{3099}\u{30ce}\u{89d2}\u{30b3}\u{3099}\u{30b7}\u{30c3}\u{30af} W7.ttc", 0)],
        },
        Fonts::Korean => SystemFaces {
            regular: &[("AppleSDGothicNeo.ttc", 0)],
            semibold: &[("AppleSDGothicNeo.ttc", 4)],
            bold: &[("AppleSDGothicNeo.ttc", 6)],
        },
    })
}

fn fonts_of(needs: Fonts) -> egui::FontDefinitions {
    theme::font_definitions_from(&[needs], &SystemFonts { folder: Some(FONTS.into()), faces })
}

/// How tall the see-through title bar is: the close, minimise and zoom
/// buttons float over the top left of the window's own drawing.
pub const TITLE_BAR: f32 = 30.0;

/// How much of the window's top moves it. On Linux, as on Windows, all of the
/// top bar does.
const DRAGS: f32 = if crate::ON_LINUX { 72.0 } else { TITLE_BAR };

/// The design's fonts and style, once per window.
pub fn apply(ctx: &egui::Context) {
    theme::apply(ctx);
    if !crate::reaches_other_apps() {
        deskwarden_ui::vault_window::detail::this_app_never_fills();
    }
    if !crate::ON_LINUX {
        tips::use_command_key();
    }
    deskwarden_ui::kit::splash::system_draws_caption();
    use_language_fonts(ctx);
}

/// The fonts of the language in force. [`fallbacks`] draw every other script,
/// so the names in the language picker need no more.
pub fn use_language_fonts(ctx: &egui::Context) {
    let mut fonts = fonts_of(i18n::current().fonts);
    for (file, index) in fallbacks() {
        let Ok(bytes) = std::fs::read(file) else { continue };
        let name = format!("fallback {file}");
        fonts.font_data.insert(name.clone(), Arc::new(FontData { index, ..FontData::from_owned(bytes) }));
        for faces in fonts.families.values_mut() {
            faces.push(name.clone());
        }
    }
    ctx.set_fonts(fonts);
}

/// The theme Settings asks for; "System" is macOS's light or dark appearance.
/// Once a frame.
pub fn follow_theme(ctx: &egui::Context, choice: ThemeChoice) {
    let dark = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark);
    tokens::set_palette(ctx, tokens::Palette::of(choice, dark));
}

/// The smallest the window may be, in points at the text size in force.
pub const SMALLEST: egui::Vec2 = egui::vec2(960.0, 620.0);

/// Draws everything at `size` from the next frame on, and makes room for it in
/// a window that is now too small.
pub fn set_text_size(ctx: &egui::Context, size: TextSize) {
    let zoom = size.zoom_factor();
    if (ctx.zoom_factor() - zoom).abs() <= f32::EPSILON {
        return;
    }
    let now = ctx.content_rect().size() * (ctx.zoom_factor() / zoom);
    ctx.set_zoom_factor(zoom);
    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SMALLEST));
    if now.x < SMALLEST.x || now.y < SMALLEST.y {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(now.max(SMALLEST)));
    }
}

/// The strip along the top that moves the window, and zooms it on a double
/// click. Call it before whatever is drawn over it, so that keeps its clicks.
pub fn title_bar(ui: &Ui, full: Rect) {
    let strip = Rect::from_min_size(full.min, egui::vec2(full.width(), DRAGS));
    let response = ui.interact(strip, ui.id().with("title-bar"), Sense::click_and_drag());
    if response.double_clicked() {
        let zoomed = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!zoomed));
    } else if response.drag_started() {
        crate::frame::hand_over(ui.ctx(), ViewportCommand::StartDrag);
    }
}

#[cfg(test)]
mod tests {
    use super::{egui, theme, FontData};
    use std::sync::Arc;

    /// How much ink each letter of `text` takes in `face` alone; `None` for one
    /// it has not. egui's own `has_glyph` says no to every letter of a font
    /// that is by itself, so each is held against the sign for a missing one.
    fn ink_of(face: &Arc<FontData>, text: &str) -> Vec<Option<u64>> {
        let mut alone = egui::FontDefinitions::default();
        alone.font_data.insert("own".into(), face.clone());
        alone.families.insert(egui::FontFamily::Proportional, vec!["own".into()]);
        let ctx = egui::Context::default();
        ctx.set_fonts(alone);
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        let place = |letter: char| {
            let font = egui::FontId::proportional(64.0);
            let galley = ctx.fonts_mut(|f| f.layout_no_wrap(letter.into(), font, egui::Color32::WHITE));
            let drawn = galley.rows[0].glyphs[0].uv_rect;
            (drawn.min, drawn.max)
        };
        let missing = place('\u{E123}');
        let each = |letter| {
            let (min, max) = place(letter);
            let atlas = ctx.fonts(|f| f.image());
            let dots = (min[1]..max[1]).flat_map(|y| (min[0]..max[0]).map(move |x| (x as usize, y as usize)));
            let ink: u64 = dots.map(|dot| u64::from(atlas[dot].a())).sum();
            ((min, max) != missing && ink > 0).then_some(ink)
        };
        text.chars().map(each).collect()
    }

    #[test]
    fn a_letter_a_font_lacks_is_told_from_one_it_has() {
        let fonts = theme::font_definitions_for(&[]);
        let own = &fonts.families[&egui::FontFamily::Proportional][0];
        let found = ink_of(&fonts.font_data[own], "A\u{5bc6}g\u{be44}");
        assert_eq!(found.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, true, false]);
    }

    /// On a Mac only: the signs are in `FALLBACK`, which is macOS's own.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_macs_key_signs_can_be_drawn() {
        let ctx = egui::Context::default();
        super::apply(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
        let font = egui::FontId::new(14.0, egui::FontFamily::Name(theme::BOLD.into()));
        for sign in "\u{2303}\u{2325}\u{21E7}\u{2318}\u{2191}\u{2193}\u{2190}\u{2192}".chars() {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, sign)), "no {sign:?}");
        }
        assert!(!ctx.fonts_mut(|f| f.has_glyph(&font, '\u{E123}')), "control");
    }

    /// The faces `theme.rs` names by file and number are the ones it means:
    /// each is there, draws its script itself, and is as heavy as its place.
    #[cfg(target_os = "macos")]
    #[test]
    fn each_script_has_its_own_faces_and_the_heavier_ones_are_heavier() {
        use super::i18n;
        for (tag, text) in [
            ("el", "\u{39a}\u{3c9}\u{3b4}\u{3b9}\u{3ba}\u{3cc}\u{3c2}"),
            ("ja", "\u{30d1}\u{30b9}\u{30ef}\u{30fc}\u{30c9}\u{4fdd}\u{7ba1}\u{5eab}"),
            ("ko", "\u{be44}\u{bc00}\u{bc88}\u{d638}"),
            ("zh-Hans", "\u{5bc6}\u{7801}\u{5e93}\u{8bbe}\u{7f6e}"),
            ("zh-Hant", "\u{5bc6}\u{78bc}\u{5eab}\u{8a2d}\u{5b9a}"),
        ] {
            let fonts = super::fonts_of(i18n::locale(tag).unwrap().fonts);
            let weights = [egui::FontFamily::Proportional]
                .into_iter()
                .chain([theme::SEMIBOLD, theme::BOLD].map(|name| egui::FontFamily::Name(name.into())));
            let mut inks = Vec::new();
            for family in weights {
                let own = fonts.families[&family].iter().find(|name| name.starts_with("System-"));
                let own = own.unwrap_or_else(|| panic!("{tag}: no face of its own in {family:?}"));
                let each = ink_of(&fonts.font_data[own], text);
                assert!(each.iter().all(Option::is_some), "{tag}: {own} lacks some of {text}: {each:?}");
                let ink: u64 = each.into_iter().flatten().sum();
                println!("{tag} {own}: {ink}");
                inks.push(ink);
            }
            assert!(inks[0] > 0 && inks[1] * 100 > inks[0] * 110, "{tag}: SemiBold is no heavier than Regular: {inks:?}");
            assert!(inks[2] >= inks[1], "{tag}: Bold is lighter than SemiBold: {inks:?}");
        }
    }
}
