//! The design's field rows (spec part A section 3.3): a label over a value,
//! with an eye for secrets and a copy button, alone or in a pair.

use crate::kit::icon::{self, glyph};
use crate::kit::tokens::{self, palette, Palette};
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, CursorIcon, Rect, Sense, Ui, Vec2};

/// What a field row reported this frame.
#[derive(Clone, Copy, Debug)]
pub struct FieldResponse {
    /// The copy button was clicked.
    pub copy: bool,
    /// The eye was clicked: the caller flips the secret's reveal.
    pub reveal: bool,
    /// Where the eye button sits, when the field is a secret.
    pub eye_rect: Option<Rect>,
    /// Where the copy button sits.
    pub copy_rect: Rect,
}

thread_local! {
    /// The hover tints of the [`card`] being laid out, or `None` outside one:
    /// a row does not know whether it touches its card's rounded corners, so
    /// the card paints the tints once its own rect is known.
    pub(crate) static TINTS: std::cell::RefCell<Option<Vec<(egui::layers::ShapeIdx, Rect, Color32)>>> =
        const { std::cell::RefCell::new(None) };
}

/// A card of field rows: [`crate::kit::card::card`] with no margin, whose rows'
/// hover tints take the card's rounded corners where they touch them.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    crate::kit::card::card(ui, tokens::R_CARD, egui::Margin::ZERO, |ui| {
        let outer = TINTS.with(|t| t.replace(Some(Vec::new())));
        let inner = add(ui);
        let tints = TINTS.with(|t| t.replace(outer)).unwrap_or_default();
        let card = ui.min_rect();
        for (slot, rect, color) in tints {
            ui.painter().set(slot, egui::Shape::rect_filled(rect, tint_corners(rect, card), color));
        }
        inner
    })
}

/// The corners of a row's tint: rounded, one inside the card's ring, exactly
/// where the row meets the card's own corner.
fn tint_corners(row: Rect, card: Rect) -> CornerRadius {
    let r = tokens::R_CARD.saturating_sub(1);
    let (top, bottom) = (row.top() <= card.top() + 0.5, row.bottom() >= card.bottom() - 0.5);
    let (left, right) = (row.left() <= card.left() + 0.5, row.right() >= card.right() - 0.5);
    let pick = |on: bool| if on { r } else { 0 };
    CornerRadius { nw: pick(top && left), ne: pick(top && right), sw: pick(bottom && left), se: pick(bottom && right) }
}

/// One half of a [`pair`].
#[derive(Clone, Copy, Debug)]
pub struct Cell<'a> {
    pub label: &'a str,
    pub value: &'a str,
    /// The value's letter-spacing in em (spec 1.2: secrets track wider).
    pub tracking_em: f32,
    /// `Some(revealed)` for a secret, which gets the eye.
    pub secret: Option<bool>,
}

/// Padding (top, right, bottom, left), button side and button radius.
struct Shape {
    pad: [f32; 4],
    button: f32,
    radius: u8,
}

const SINGLE: Shape = Shape { pad: [16.0, 20.0, 16.0, 20.0], button: 42.0, radius: 12 };
/// The same buttons and right padding as [`SINGLE`]: a pair's right-hand copy
/// and eye sit in the column the full-width rows above and below put theirs in.
const PAIRED: Shape = Shape { pad: [16.0, 20.0, 16.0, 20.0], button: 42.0, radius: 12 };
/// Between the text column and the buttons.
const GAP: f32 = 14.0;
/// Between the label and the value.
const LABEL_GAP: f32 = 4.0;

fn row_height(ctx: &egui::Context, shape: &Shape) -> f32 {
    let text = tokens::font_height(ctx, tokens::LABEL) + LABEL_GAP + tokens::font_height(ctx, tokens::FIELD_VALUE);
    shape.pad[0] + text.max(shape.button) + shape.pad[2]
}

/// One labelled value with copy (and, for a secret, the eye), full width.
pub fn single(ui: &mut Ui, label: &str, value: &str, tracking_em: f32, secret: Option<bool>) -> FieldResponse {
    let height = row_height(ui.ctx(), &SINGLE);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let cell = Cell { label, value, tracking_em, secret };
    paint_cell(ui, rect, &cell, &SINGLE, ui.id().with(("field", label)), true)
}

/// A labelled value that copies nothing -- a boolean's Yes/No, or what a
/// linked field stands for: the same row as [`single`], with no buttons and no
/// hover, its text still selectable.
pub fn plain(ui: &mut Ui, label: &str, value: &str) {
    let height = row_height(ui.ctx(), &SINGLE);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let cell = Cell { label, value, tracking_em: 0.0, secret: None };
    paint_cell(ui, rect, &cell, &SINGLE, ui.id().with(("plain", label)), false);
}

/// Two labelled values side by side in equal columns, a rule between them.
pub fn pair(ui: &mut Ui, a: Cell<'_>, b: Cell<'_>) -> (FieldResponse, FieldResponse) {
    let height = row_height(ui.ctx(), &PAIRED);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let mid = rect.center().x;
    let left = Rect::from_min_max(rect.min, pos2(mid, rect.bottom()));
    let right = Rect::from_min_max(pos2(mid, rect.top()), rect.max);
    let p = palette(ui.ctx());
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(mid - 0.5, rect.top()), pos2(mid + 0.5, rect.bottom())),
        0.0,
        p.row_rule,
    );
    let id = ui.id().with(("pair", a.label, b.label));
    (paint_cell(ui, left, &a, &PAIRED, id.with(0), true), paint_cell(ui, right, &b, &PAIRED, id.with(1), true))
}

fn paint_cell(ui: &mut Ui, rect: Rect, cell: &Cell<'_>, shape: &Shape, id: egui::Id, copyable: bool) -> FieldResponse {
    let p = palette(ui.ctx());
    let [top, right, bottom, left] = shape.pad;
    let inner = Rect::from_min_max(pos2(rect.left() + left, rect.top() + top), pos2(rect.right() - right, rect.bottom() - bottom));
    let size = Vec2::splat(shape.button);

    // **The whole row copies**, as every other value row does: the copy
    // button is a shortcut to the same click. Registered before the buttons
    // and the value's text, so those sit on top and keep their own clicks.
    let row = ui.interact(rect, id.with("row"), if copyable { Sense::click() } else { Sense::hover() });
    let tint = ui.painter().add(egui::Shape::Noop);

    let copy_rect = Rect::from_min_size(pos2(inner.right() - shape.button, inner.center().y - shape.button / 2.0), size);
    // The copy button does what the row does, so it has no hover of its own:
    // the row's tint and a blue glyph, wherever on the row the pointer is.
    let copy = ui.interact(copy_rect, id.with("copy"), if copyable { Sense::click() } else { Sense::hover() });
    let copy = if copyable { copy.on_hover_cursor(CursorIcon::PointingHand) } else { copy };
    let (eye_rect, reveal) = match cell.secret {
        Some(revealed) => {
            let eye_rect = copy_rect.translate(vec2(-shape.button, 0.0));
            let d = if revealed { glyph::EYE_OFF } else { glyph::EYE };
            (Some(eye_rect), button(ui, eye_rect, id.with("eye"), d, 20.0, shape.radius, &p))
        }
        None => (None, false),
    };

    let text_right = if copyable { eye_rect.unwrap_or(copy_rect).left() - GAP } else { inner.right() };
    let width = (text_right - inner.left()).max(0.0);
    let label_h = tokens::font_height(ui.ctx(), tokens::LABEL);
    let text_h = label_h + LABEL_GAP + tokens::font_height(ui.ctx(), tokens::FIELD_VALUE);
    let y = inner.center().y - text_h / 2.0;

    let painter = ui.painter();
    let mut label_job = tokens::job(tokens::LABEL, cell.label, p.text_label);
    label_job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.galley(pos2(inner.left(), y), painter.layout_job(label_job), p.text_label);

    let mut value_job = tokens::job(tokens::Role { tracking_em: cell.tracking_em, ..tokens::FIELD_VALUE }, cell.value, p.ink);
    value_job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let value = painter.layout_job(value_job);
    // **The value can be selected with the mouse -- unless it is a masked
    // secret.** `Some(false)` is the eye shut: the dots are painted as they
    // always were, with no widget under them for a drag to start on.
    let selectable = cell.secret != Some(false);
    let text = crate::kit::select::galley(ui, id.with("value"), pos2(inner.left(), y + label_h + LABEL_GAP), value, p.ink, selectable);
    let text_hovered = text.as_ref().is_some_and(egui::Response::hovered);
    let hot = copyable && (row.hovered() || text_hovered || copy.hovered());
    if hot {
        let deferred = TINTS.with(|t| match t.borrow_mut().as_mut() {
            Some(list) => {
                list.push((tint, rect, p.list_bg));
                true
            }
            None => false,
        });
        if !deferred {
            ui.painter().set(tint, egui::Shape::rect_filled(rect, CornerRadius::ZERO, p.list_bg));
        }
    }
    if !copyable {
        return FieldResponse { copy: false, reveal, eye_rect, copy_rect };
    }
    let ink = if hot { p.blue } else { p.text_icon };
    icon::stroke(ui.painter(), Rect::from_center_size(copy_rect.center(), Vec2::splat(19.0)), glyph::COPY, 2.0, ink);
    for target in [&row, &copy] {
        if target.hovered() {
            crate::kit::tips::hint_after(ui, target, crate::i18n::t("detail.click_to_copy"), &[], crate::kit::tips::ROW_HINT_DELAY);
        }
    }
    let copy = copy.clicked() || row.clicked() || text.as_ref().is_some_and(egui::Response::clicked);

    FieldResponse { copy, reveal, eye_rect, copy_rect }
}

/// The eye: `hover` behind it under the pointer.
fn button(ui: &mut Ui, rect: Rect, id: egui::Id, d: &str, glyph_size: f32, radius: u8, p: &Palette) -> bool {
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(radius), p.hover);
    }
    let ink: Color32 = p.text_icon;
    icon::stroke(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(glyph_size)), d, 2.0, ink);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::testing::{self, click_at};
    use crate::kit::tokens::Palette;
    use eframe::egui::{self, vec2};

    const SCREEN: egui::Vec2 = egui::vec2(600.0, 400.0);
    const P: Palette = Palette::LIGHT;

    #[test]
    fn a_single_field_paints_label_value_and_its_two_buttons() {
        let ctx = testing::ctx();
        let mut got = None;
        let p = testing::frame(&ctx, 0.0, SCREEN, vec![], |ui| {
            got = Some(single(ui, "Password", "hunter2", 0.02, Some(true)));
        });
        let r = got.unwrap();
        assert_eq!(p.text("Password").unwrap().1, P.text_label);
        assert_eq!(p.text("hunter2").unwrap().1, P.ink);
        let (eye, copy) = (r.eye_rect.expect("a secret has an eye"), r.copy_rect);
        assert_eq!(eye.size(), vec2(42.0, 42.0));
        assert_eq!(copy.size(), vec2(42.0, 42.0));
        assert!(eye.right() <= copy.left(), "the eye comes before copy");
    }

    #[test]
    fn a_value_only_field_paints_its_label_and_value() {
        let ctx = testing::ctx();
        let p = testing::frame(&ctx, 0.0, SCREEN, vec![], |ui| plain(ui, "Enabled", "Yes"));
        assert_eq!(p.text("Yes").unwrap().1, P.ink);
        assert_eq!(p.text("Enabled").unwrap().1, P.text_label);
    }

    #[test]
    fn a_plain_field_has_copy_and_no_eye() {
        let ctx = testing::ctx();
        let mut got = None;
        testing::frame(&ctx, 0.0, SCREEN, vec![], |ui| got = Some(single(ui, "Username", "a.novak", 0.0, None)));
        assert!(got.unwrap().eye_rect.is_none());
    }

    #[test]
    fn clicking_copy_and_eye_reports_them() {
        let ctx = testing::ctx();
        let mut got = None;
        testing::frame(&ctx, 0.0, SCREEN, vec![], |ui| got = Some(single(ui, "Password", "••••", 0.12, Some(false))));
        let r = got.unwrap();
        let (eye, copy) = (r.eye_rect, r.copy_rect);
        let mut clicked = None;
        testing::frame(&ctx, 0.1, SCREEN, click_at(copy.center()), |ui| {
            clicked = Some(single(ui, "Password", "••••", 0.12, Some(false)))
        });
        let c = clicked.unwrap();
        assert!(c.copy && !c.reveal);
        let mut revealed = None;
        testing::frame(&ctx, 0.2, SCREEN, click_at(eye.unwrap().center()), |ui| {
            revealed = Some(single(ui, "Password", "••••", 0.12, Some(false)))
        });
        let r = revealed.unwrap();
        assert!(r.reveal && !r.copy);
    }

    #[test]
    fn a_long_value_ellipsises_before_the_buttons() {
        let ctx = testing::ctx();
        let long = "a.very.long.username.that.does.not.fit@an-even-longer-domain.example";
        let mut got = None;
        let p = testing::frame(&ctx, 0.0, vec2(320.0, 300.0), vec![], |ui| {
            got = Some(single(ui, "Username", long, 0.0, None))
        });
        let (drawn, _, rect) = p.texts.iter().find(|(t, _, _)| t.starts_with("a.very")).unwrap();
        assert!(drawn.ends_with('…'), "{drawn}");
        assert!(rect.right() <= got.unwrap().copy_rect.left());
    }

    #[test]
    fn a_pair_splits_the_row_in_two_with_a_rule_between() {
        let ctx = testing::ctx();
        let mut got = None;
        let p = testing::frame(&ctx, 0.0, SCREEN, vec![], |ui| {
            got = Some(pair(
                ui,
                Cell { label: "Expires", value: "08 / 29", tracking_em: 0.0, secret: None },
                Cell { label: "Security code", value: "•••", tracking_em: 0.12, secret: Some(false) },
            ));
        });
        let (a, b) = got.unwrap();
        let (_, _, expires) = p.text("Expires").unwrap();
        let (_, _, code) = p.text("Security code").unwrap();
        assert!(expires.center().x < SCREEN.x / 2.0 && code.center().x > SCREEN.x / 2.0 - 10.0);
        assert_eq!(a.copy_rect.size(), vec2(42.0, 42.0));
        assert!(b.eye_rect.is_some() && a.eye_rect.is_none());
        assert!(p.rects.iter().any(|r| r.fill == P.row_rule && r.rect.width() <= 1.0), "no rule between the cells");
    }

    #[test]
    fn a_pairs_right_buttons_line_up_with_a_single_rows_buttons() {
        let ctx = testing::ctx();
        let (mut one, mut two) = (None, None);
        testing::frame(&ctx, 0.0, SCREEN, vec![], |ui| {
            one = Some(single(ui, "Number", "4111", 0.06, Some(false)));
            two = Some(pair(
                ui,
                Cell { label: "Expires", value: "08 / 29", tracking_em: 0.0, secret: None },
                Cell { label: "Security code", value: "•••", tracking_em: 0.12, secret: Some(false) },
            ));
        });
        let (one, (_, b)) = (one.unwrap(), two.unwrap());
        assert_eq!(one.copy_rect.center().x, b.copy_rect.center().x, "copy buttons in one column");
        assert_eq!(one.eye_rect.unwrap().center().x, b.eye_rect.unwrap().center().x, "eyes in one column");
    }
}
