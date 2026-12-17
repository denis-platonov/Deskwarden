//! The rail down the window's left: its frame, the wordmark, the section
//! headings and the rows.

use eframe::egui::{self, CornerRadius};

use crate::kit::icon;
use crate::kit::tokens::{self, SidebarPalette};
use crate::theme;

/// A nav row (design 1a: `height: 44px`, radius 12).
pub const ROW_HEIGHT: f32 = 44.0;

/// A folder row is a little shorter (`height: 40px`).
pub const FOLDER_ROW_HEIGHT: f32 = 40.0;

/// A row's own side padding (`padding: 0 12px`).
pub const ROW_INSET_X: f32 = 12.0;

/// Between rows in the scroll region (`gap: 2px`).
pub const ROW_GAP: f32 = 2.0;

/// The gap between a row's glyph and its label.
pub const GLYPH_GAP: f32 = 12.0;

/// The v2 panel's side padding (design 1a: `padding: 22px 14px 16px`), and
/// therefore the width of the lane the rail's scroll bar lives in.
///
/// **One constant for two things that must be the same number.** The panel
/// frame keeps it as its LEFT inner margin and sets its RIGHT one to zero; the
/// rail then hands the same value to [`crate::kit::rows::scrollbar_in_gutter`], which
/// reserves it back as a lane down the rail's right edge. The two cancel, so
/// the rows span the panel less 14 on each side -- 224pt on the 252pt panel --
/// and the bar is drawn in the lane instead of on top of them.
///
/// `i8` because that is what `egui::Margin`'s fields are; the scroll helper
/// takes the `f32`.
pub const PANEL_PAD_X: i8 = 14;

/// The frame the vault window wraps [`draw_sidebar`] in: design 1a's
/// `padding: 22px 14px 16px` on the sidebar style's ground, with the RIGHT 14
/// given up to the rail's scroll bar (see [`PANEL_PAD_X`]).
///
/// A function because it is drawn in two places -- the window and the rail's
/// own tests -- and they must be the same frame.
pub fn panel_frame(style: tokens::SidebarStyle) -> egui::Frame {
    egui::Frame::new().fill(tokens::SidebarPalette::of(style).bg).inner_margin(egui::Margin {
        left: PANEL_PAD_X,
        right: 0,
        top: 22,
        bottom: 16,
    })
}

/// The colours the rail paints in this frame: the window publishes the
/// user's style into the context (`kit::tokens::set_sidebar_style`), so the
/// rail and every test that draws it read one answer.
pub fn palette(ui: &egui::Ui) -> tokens::SidebarPalette {
    tokens::SidebarPalette::of(tokens::sidebar_style(ui.ctx()))
}

/// The logo row: the mark at 28x32 in the sidebar's colourway, then the
/// wordmark (design 1a: `padding: 2px 10px 22px`, gap 11).
pub fn logo(ui: &mut egui::Ui, palette: &SidebarPalette, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 2.0 + 32.0 + 22.0), egui::Sense::hover());
    let mark = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 2.0), egui::vec2(28.0, 32.0));
    theme::paint_mark_colours(ui.painter(), mark, theme::mark_on_sidebar(palette.q1));
    let word = ui
        .painter()
        .layout_job(tokens::job(tokens::WORDMARK, "Deskwarden", palette.text));
    let at = egui::pos2(mark.right() + 11.0, mark.center().y - word.size().y / 2.0);
    ui.painter().galley(at, word, palette.text);
}

/// A section header (VAULT / TOOLS / FOLDERS / ORGANISATIONS): the design's
/// 12px Bold capitals tracked 0.12em, in the style's muted ink, 12 in from the
/// rows' edge, with `padding: 0 12px 6px` -- and 20 above every section but
/// the first.
pub fn section_label(ui: &mut egui::Ui, text: &str, first: bool) -> egui::Rect {
    let palette = self::palette(ui);
    if !first {
        ui.add_space(20.0);
    }
    let job = tokens::job(tokens::SECTION, text, palette.muted);
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), galley.size().y + 6.0),
        egui::Sense::hover(),
    );
    ui.painter().galley(egui::pos2(rect.left() + ROW_INSET_X, rect.top()), galley, palette.muted);
    rect
}

/// A row's count, laid out as [`sidebar_row`] paints it -- one place for its
/// type, so whatever sits beside the count measures the same text.
pub fn count_galley(ui: &egui::Ui, text: &str, color: egui::Color32) -> std::sync::Arc<egui::Galley> {
    let role = tokens::Role { size: 13.0, face: theme::REGULAR, tracking_em: 0.0 };
    ui.painter().layout_job(tokens::job(role, text, color.gamma_multiply(0.7)))
}

/// One rail row: glyph, label, right-aligned count, allocated at exactly
/// `width` by `height` (design 1a: 44 for nav rows, 40 for folder rows,
/// radius 12, `padding: 0 12px`, gap 12, 15px SemiBold, 19px glyph).
///
/// Selected rows take the style's active ground and ink; others its nav ink
/// with the hover tint. `indent` moves the glyph and label only -- never the
/// band, the hover rect or the count -- so a collection row is as easy to hit
/// as its organisation.
///
/// Every part is PAINTED rather than added as a child widget: a nested
/// layout container rewinds the parent cursor to its own content height,
/// which is what once made rows overlap. The one `allocate_exact_size` is the
/// only thing that moves the cursor.
#[allow(clippy::too_many_arguments)]
pub fn row(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    count: Option<&str>,
    selected: bool,
    width: f32,
    indent: f32,
    height: f32,
) -> egui::Response {
    let palette = self::palette(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    paint_row(ui, &palette, rect, response.hovered(), selected, glyph, label, count, indent);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The painting half of [`sidebar_row`], shared with the Lock row.
#[allow(clippy::too_many_arguments)]
pub fn paint_row(
    ui: &egui::Ui,
    palette: &SidebarPalette,
    rect: egui::Rect,
    hovered: bool,
    selected: bool,
    glyph: &str,
    label: &str,
    count: Option<&str>,
    indent: f32,
) {
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(12), palette.active);
    } else if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(12), palette.hover);
    }
    let ink = if selected { palette.active_fg } else { palette.nav_fg };
    // One 19pt glyph box on every row, with a folder row's 18pt glyph centred
    // in it, so every label starts on the same x whatever the row's height.
    let glyph_size = if rect.height() < ROW_HEIGHT { 18.0 } else { 19.0 };
    let glyph_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + ROW_INSET_X + indent, rect.center().y - 19.0 / 2.0),
        egui::Vec2::splat(19.0),
    );
    icon::stroke(
        ui.painter(),
        egui::Rect::from_center_size(glyph_rect.center(), egui::Vec2::splat(glyph_size)),
        glyph,
        2.0,
        ink,
    );

    // Count first: it is right-aligned, and its measured width bounds how far
    // the label may run.
    let count_left = match count {
        Some(text) => {
            let galley = count_galley(ui, text, ink);
            let at = egui::pos2(
                rect.right() - ROW_INSET_X - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            );
            ui.painter().galley(at, galley, ink);
            at.x
        }
        None => rect.right() - ROW_INSET_X,
    };
    let label_left = glyph_rect.right() + GLYPH_GAP;
    let room = (count_left - 8.0 - label_left).max(1.0);
    // Ellipsised to the room left of the count, so a long folder name ends
    // in "…" rather than running underneath its own count.
    let galley = theme::truncated_galley(
        ui,
        tokens::job(tokens::NAV, label, ink),
        room,
        egui::TextStyle::Body,
    );
    ui.painter().galley(egui::pos2(label_left, rect.center().y - galley.size().y / 2.0), galley, ink);
}
