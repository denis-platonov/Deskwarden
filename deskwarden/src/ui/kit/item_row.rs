//! A row of the item list: the tile, the title, and the subtitle with its tags.

use eframe::egui::{self, CornerRadius, Stroke};

use crate::kit::tokens;
use crate::kit::{avatar, card, motion};

/// The design's avatar/favicon tile: `width: 32px; height: 32px`.
///
/// `pub(crate)` only so the detail pane can PIN its own `HEADER_AVATAR` equal
/// to it (`the_header_tile_is_the_list_row_tile`). The two panes draw one tile
/// at one size by the owner's decision, and a number agreed by two private
/// constants is a number that can quietly stop agreeing. Nothing outside this
/// module lays anything out with it.
pub const AVATAR_SIZE: f32 = 44.0;

/// Design 2b's row box, in full: `padding: 10px 12px` around a 32px avatar,
/// plus the 1px border every row carries. egui's `Frame` sizes itself
/// `content + inner_margin + 2 * stroke.width`, which is the same box CSS's
/// content-box model produces -- 32 + 10 + 10 + 1 + 1.
///
/// This is what `ScrollArea::show_rows` is virtualized against, so it has to
/// be the height the rows really paint at; `consecutive_row_tiles_sit_exactly_
/// one_design_gap_apart_and_span_the_pane` asserts that from painted output
/// rather than trusting the arithmetic above.
pub const ROW_TILE_HEIGHT: f32 = AVATAR_SIZE + 2.0 * ROW_PAD_Y + 2.0 * ROW_BORDER;

/// The row's `padding: 10px 12px` and its border. **`pub(crate)`, with the
/// three below it, because the Sent list is drawn to
/// this row's shape.** The two columns swap places in one window, and the
/// owner's report was that a Send's row was not a record's row -- a 54pt band
/// with a 32pt tile beside a 62pt band with a 40pt one, its own padding, its
/// own radius. `send_ui` reads these rather than spelling its own, so the two
/// rows cannot drift apart again.
pub const ROW_PAD_Y: f32 = 12.0;

pub const ROW_PAD_X: f32 = 12.0;

/// v2 rows carry no border; the selected one wears a ring painted outside it.
pub const ROW_BORDER: f32 = 0.0;

/// The row's `gap: 11px`, between the avatar, the title column and the badge.
pub const ROW_GAP_X: f32 = 14.0;

/// The row's `border-radius: 10px`.
pub const ROW_RADIUS: u8 = 14;

pub const TITLE_GAP_Y: f32 = 3.0;

/// The selected row's lift: `0 2px 8px rgba(32,30,29,.08)`.
const SELECTED_ROW_SHADOW: egui::Shadow =
    egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: egui::Color32::from_rgba_premultiplied(3, 2, 2, 20) };

/// Spec 3.1's subtitle row `gap: 6`.
const TAG_GAP: f32 = 6.0;

/// What a row says.
pub struct Row<'a> {
    pub look: &'a avatar::Look,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub tags: &'a [card::TagKind],
}

/// Paints one row into `rect`: spec 3.1's tile, avatar, title and the
/// subtitle line with its tags. Allocates nothing.
pub fn paint(ui: &egui::Ui, rect: egui::Rect, row: &Row<'_>, selected: bool, pose: motion::Pose, hovered: bool) {
    use egui::epaint::RectShape;
    let p = tokens::palette(ui.ctx());
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(pose.opacity);
    let rect = rect.translate(egui::vec2(pose.dx, pose.dy));
    let radius = CornerRadius::same(ROW_RADIUS);
    if selected {
        painter.add(SELECTED_ROW_SHADOW.as_shape(rect, radius));
        // The ring is painted INSIDE the row: outside it, the scroll area
        // clips the first row's top edge.
        painter.add(RectShape::new(rect, radius, p.card, Stroke::new(2.0, p.blue), egui::StrokeKind::Inside));
    } else if hovered {
        painter.rect_filled(rect, radius, p.hover);
    }

    let tile = egui::Rect::from_min_size(
        egui::pos2(rect.left() + ROW_PAD_X, rect.center().y - AVATAR_SIZE / 2.0),
        egui::Vec2::splat(AVATAR_SIZE),
    );
    avatar::paint(&painter, tile, row.look, 12);

    let left = tile.right() + ROW_GAP_X;
    let width = (rect.right() - ROW_PAD_X - left).max(1.0);
    let ctx = ui.ctx();
    let title_h = tokens::font_height(ctx, tokens::ROW_TITLE);
    let (subtitle, tags) = (row.subtitle, row.tags);
    let tag_sizes: Vec<egui::Vec2> =
        tags.iter().map(|t| card::tag_size(ctx, *t, card::TagSize::List)).collect();
    let second_line = !subtitle.is_empty() || !tags.is_empty();
    let sub_h = tokens::font_height(ctx, tokens::SUBTITLE);
    let line_h = tag_sizes.iter().map(|s| s.y).fold(sub_h, f32::max);
    let column_h = if second_line { title_h + TITLE_GAP_Y + line_h } else { title_h };
    let top = rect.center().y - column_h / 2.0;

    let mut title = tokens::job(tokens::ROW_TITLE, row.title, p.ink);
    title.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.galley(egui::pos2(left, top), painter.layout_job(title), p.ink);
    if !second_line {
        return;
    }
    let line_top = top + title_h + TITLE_GAP_Y;
    let tags_width: f32 = tag_sizes.iter().map(|s| s.x).sum::<f32>() + TAG_GAP * tags.len() as f32;
    let mut x = left;
    if !subtitle.is_empty() {
        let room = (width - tags_width).max(1.0);
        let mut job = tokens::job(tokens::SUBTITLE, subtitle, p.text_faint);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let galley = painter.layout_job(job);
        let at = egui::pos2(x, line_top + (line_h - galley.size().y) / 2.0);
        x += galley.size().x + TAG_GAP;
        painter.galley(at, galley, p.text_faint);
    }
    for (tag, size) in tags.iter().zip(&tag_sizes) {
        card::paint_tag(&painter, egui::pos2(x, line_top + (line_h - size.y) / 2.0), *tag, card::TagSize::List);
        x += size.x + TAG_GAP;
    }
}
