//! The Settings screen's rows and its controls: one row for every kind of
//! preference, so a row is the same row on every page and in every app.

use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::i18n::t;
use crate::kit::card as kit_card;
use crate::kit::controls::{self, ButtonKind};
use crate::kit::tokens::{self, palette};
use crate::settings::{clamp_auto_lock_minutes, parse_clipboard_minutes, ClearInterval, ClipboardEntry};
use crate::theme;

/// What is typed into the clipboard interval's field, and why the last entry
/// was refused, if it was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntervalEntry {
    /// Mid-edit this may be empty, or `"0."` on the way to `"0.5"`.
    pub text: String,
    /// Why the last entry into the interval field was refused, or `None` if
    /// nothing has been refused since.
    ///
    /// **Kept in state rather than recomputed each frame** because it is about
    /// an *event* -- the moment the field lost focus with something
    /// unacceptable in it -- and not about the current text. Recomputing it
    /// would put the message on screen while the user was still typing `0.` on
    /// the way to `0.5`, which is scolding them for not having finished.
    pub refused: Option<&'static str>,
}

impl IntervalEntry {
    /// The field as it opens over `seconds`.
    pub fn over(seconds: u64) -> Self {
        Self { text: ClearInterval::from_seconds(seconds).as_minutes_text(), refused: None }
    }
}

/// A card row's `padding: 13px 16px` and `gap: 20px`.
pub const ROW_PAD_X: i8 = 24;

pub const ROW_PAD_Y: i8 = 17;

pub const ROW_GAP: f32 = 14.0;

/// A row's label/description `gap: 2px`.
pub const ROW_TEXT_GAP: f32 = 3.0;

/// Width reserved for a row's trailing control. 3e sizes its controls
/// intrinsically and lets the text column flex; a fixed reservation is visually
/// identical (the control is right-aligned inside it, so it still lands on the
/// row's right edge) and it lets the text column be allocated at a known width
/// instead of whatever a flex layout happens to leave. Wide enough for the
/// widest control on this window, the 112pt stepper.
pub const CONTROL_COLUMN_WIDTH: f32 = 200.0;

/// Floor on a row's height, so a single-line row still fits a 28pt control.
pub const CONTROL_MIN_HEIGHT: f32 = STEPPER_HEIGHT;

/// 3e's toggle pill is 40x22 (painted by [`theme::toggle_pill`]).
pub const TOGGLE_SIZE: Vec2 = Vec2::new(50.0, 30.0);

/// The stepper borrows 3e's segmented control exactly -- `border: 1px solid
/// #d7d3d3; border-radius: 7px`, 12px text, cells divided by 1px of the same
/// border -- at the 28px height 3e gives its "+ Add app" button. 3e has no
/// numeric input anywhere, so this is the one control on this window the design
/// does not contain; it is assembled from 3e's own parts rather than invented.
pub const STEPPER_HEIGHT: f32 = 42.0;

pub const STEPPER_STEP_WIDTH: f32 = 40.0;

pub const STEPPER_VALUE_WIDTH: f32 = 64.0;

pub const STEPPER_RADIUS: u8 = 12;

/// Stable across frames because a `TextEdit`'s focus and cursor live in egui's
/// memory under its id, and an id derived from layout position would lose them
/// the moment anything above the row changed height.
pub const STEPPER_FIELD_ID: &str = "prefs-auto-lock-minutes";

/// The clipboard interval's own stable id, for the same reason.
pub const INTERVAL_FIELD_ID: &str = "prefs-clipboard-interval";

/// A v2 row title.
pub const ROW_TITLE: tokens::Role = tokens::Role { size: 16.0, face: theme::SEMIBOLD, tracking_em: 0.0 };

/// A read-only value on a row's right.
pub const VALUE: tokens::Role = tokens::Role { size: 15.0, face: theme::SEMIBOLD, tracking_em: 0.0 };

/// The `?` dot's distance from the title, and its bubble's width.
pub const TIP_GAP: f32 = 8.0;

pub const TIP_WIDTH: f32 = 320.0;

pub const SUB_LINE_HEIGHT: f32 = 20.0;

/// A white card with 3e's hairline border, sized to whatever `add` drew. The
/// background shape is reserved before the content so it paints underneath.
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    kit_card::card(ui, tokens::R_CARD_SETTINGS, Margin::ZERO, |ui| {
        ui.set_width(ui.available_width());
        // Rows carry their own padding and rules; egui's item spacing between
        // them would show as a gap in the card.
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui);
    });
}

pub fn card_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .inner_margin(Margin {
            left: ROW_PAD_X,
            right: ROW_PAD_X,
            top: ROW_PAD_Y,
            bottom: ROW_PAD_Y,
        })
        .show(ui, |ui| add(ui));
}

/// 3e's `border-bottom: 1px solid #f3f2f2` between rows -- one step lighter
/// than the card's own border, which is `HAIRLINE`.
pub fn row_separator(ui: &mut Ui) {
    kit_card::row_rule(ui);
}

/// A row's `flex: 1` text column: 14px semibold title over a 12px faint line.
pub fn row_text(ui: &mut Ui, label: &str, description: &str) {
    row_text_ink(ui, label, description, "", false);
}

/// The v2 row's text column: 16 px semibold title over a 14 px sub. A `tip`
/// puts the design's `?` dot after the title; hovering it shows the tip.
///
/// **The design's rule for a row's copy**: a short title, an optional sub of a
/// few words, and any explanation in the tip -- a row never carries a
/// paragraph under its title.
pub fn row_text_ink(ui: &mut Ui, label: &str, description: &str, tip: &str, ghost: bool) {
    let p = palette(ui.ctx());
    let (ink, sub_ink) = if ghost { (p.text_ghost, p.text_ghost) } else { (p.ink, p.text_label) };
    // **Centred on the ink, not on the line boxes.** A galley keeps its spare
    // room under the glyphs -- the font's descent, and for the sub the whole
    // of its 20 px line height's leading -- so text centred by its boxes sits
    // visibly high in the row. What is centred is the title's cap top down to
    // the last line's baseline.
    let title = ui.fonts_mut(|f| f.layout_job(tokens::job(ROW_TITLE, label, ink)));
    let top_slack = ink_top(&title);
    let sub = (!description.is_empty()).then(|| {
        let width = ui.available_width();
        ui.fonts_mut(|f| {
            let mut job = sub_job(description, sub_ink);
            job.wrap.max_width = width;
            f.layout_job(job)
        })
    });
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = ROW_TEXT_GAP;
        if description.is_empty() {
            // **Most rows have no sub in the design**, and a lone title sits
            // level with its control rather than at the row's top edge.
            let cap = last_baseline(&title) - top_slack;
            ui.add_space(((CONTROL_MIN_HEIGHT - cap) / 2.0 - top_slack).max(0.0));
        }
        // With a sub: the text moves down by half the difference between the
        // room under the last baseline and the room over the cap top, and the
        // sub's box gives the same back at its foot, so the row keeps its
        // height.
        let shift = sub.as_ref().map_or(0.0, |sub| ((sub.size().y - last_baseline(sub) - top_slack) / 2.0).max(0.0));
        ui.add_space(shift);
        if tip.is_empty() {
            ui.label(tokens::job(ROW_TITLE, label, ink));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = TIP_GAP;
                ui.label(tokens::job(ROW_TITLE, label, ink));
                crate::kit::tips::help_dot(
                    ui,
                    egui::Id::new(("settings-row-tip", label)),
                    tip,
                    TIP_WIDTH,
                    crate::kit::tips::Placement::Above,
                );
            });
        }
        if let Some(sub) = sub {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(sub.size().x, (sub.size().y - shift).max(0.0)), egui::Sense::hover());
            ui.painter().galley(rect.min, sub, sub_ink);
        }
    });
}

/// The nudge that centres a one-line galley's cap-top-to-baseline span on its
/// box's centre, rather than its line box (which keeps its spare room under
/// the glyphs).
pub fn text_centring(galley: &egui::Galley) -> Vec2 {
    let ink_mid = (ink_top(galley) + last_baseline(galley)) / 2.0;
    Vec2::new(0.0, galley.size().y / 2.0 - ink_mid)
}

/// How far below a galley's top its ink starts: the room a font keeps over
/// its capitals. Zero for a galley with nothing painted.
pub fn ink_top(galley: &egui::Galley) -> f32 {
    galley
        .rows
        .first()
        .map(|placed| placed.row.visuals.mesh_bounds)
        .filter(|r| r.is_positive())
        .map_or(0.0, |r| r.top().max(0.0))
}

/// Where a galley's last line sits on its baseline, from the galley's top.
pub fn last_baseline(galley: &egui::Galley) -> f32 {
    galley
        .rows
        .last()
        .and_then(|placed| placed.row.glyphs.first().map(|g| placed.pos.y + g.pos.y))
        .unwrap_or_else(|| galley.size().y)
}

/// Keeps the tip after the row titled `label` open, for `ui_preview`'s
/// screenshot of a hovered row. Rows are matched by title.
pub fn pin_row_tip(ctx: &egui::Context, label: &str) {
    crate::kit::tips::pin_open(ctx, egui::Id::new(("settings-row-tip", label)));
}

/// The v2 sub style (14 px) with a line height that lets a wrapped sentence
/// breathe: a two- or three-line sub is common on these pages.
pub fn sub_job(text: &str, ink: egui::Color32) -> egui::text::LayoutJob {
    let mut job = tokens::job(tokens::SUBTITLE, text, ink);
    for section in &mut job.sections {
        section.format.line_height = Some(SUB_LINE_HEIGHT);
    }
    job
}

/// A line of the v2 sub style (14 px, the label grey) for text that sits in a
/// card row on its own: notes, history lines, empty states.
pub fn sub_note(ui: &mut Ui, text: &str) {
    let ink = palette(ui.ctx()).text_label;
    ui.label(sub_job(text, ink));
}

/// [`sub_note`] in the error ink.
pub fn error_note(ui: &mut Ui, text: &str) {
    let ink = palette(ui.ctx()).error;
    ui.label(sub_job(text, ink));
}

/// A group's title: tracked capitals in the label grey, above the card.
pub fn group_title(ui: &mut Ui, title: &str) {
    let ink = palette(ui.ctx()).text_label;
    ui.add_space(6.0);
    kit_card::section_label(ui, &title.to_uppercase(), ink);
}

/// A row whose trailing control is drawn by `control`: 3e's `flex: 1` text
/// column, the 20px gap, then the control right-aligned and vertically centred
/// on the text.
///
/// **The invariant is the measurement, not the title.** The two columns are
/// allocated at explicit widths rather than by wrapping the whole row in a
/// `right_to_left` layout, and that is not a style preference.
/// A `Layout::right_to_left(Align::Center)` has to know its own height to
/// centre anything in it, so given an unbounded one it takes *all* the height
/// still available in the card -- the first row of a two-row card consumed
/// every remaining point and the second row was laid out at the bottom edge of
/// the window with zero height, painting its title and silently dropping its
/// description. Measuring the text column first and handing the control a rect
/// of exactly that height is what makes the centring well-defined. What that
/// column *contains* is the caller's business, which is why [`status_row`] can
/// leave the title out without touching any of the above.
pub fn control_row(ui: &mut Ui, label: &str, description: &str, tip: &str, control: impl FnOnce(&mut Ui)) {
    control_row_tip(ui, label, description, tip, false, CONTROL_COLUMN_WIDTH, control);
}

/// The one row of the v2 Settings: title and sub on the left, a control
/// `control_w` wide on the right, vertically centred on the row. `ghost` greys
/// the text for a row that is present and inert.
/// The tip is the `?` dot after the title.
pub fn control_row_tip(
    ui: &mut Ui,
    label: &str,
    description: &str,
    tip: &str,
    ghost: bool,
    control_w: f32,
    control: impl FnOnce(&mut Ui),
) {
    control_row_of(ui, |ui| row_text_ink(ui, label, description, tip, ghost), control_w, control);
}

/// A row with **no title over its text** -- the text column is a single line
/// of state, and the control beside it names its own action.
///
/// The Updates flow card is the caller this exists for. It used to be a
/// [`control_row`] titled "New releases" above "Version 0.15.11 is
/// available.", stacked under a page heading and a nav row that both already
/// said Updates, and over a release body whose first line is its own
/// `## What's new in <version>`. The title was the third of four ways the
/// same word was painted in one view, so it went; the line under it stayed,
/// because it is not a heading at all -- it is the stage, and it says
/// something different at every one of them.
///
/// **The two-column measurement is [`control_row`]'s, not a copy of it.**
/// That layout's whole point is that the text column is measured before the
/// control is given a rect (see the note there about the row that was laid
/// out at the bottom edge of the window with zero height), and a second
/// implementation of it is a second place for that bug to come back. Both
/// row shapes call [`control_row_of`], which is the only place the
/// arrangement is written down.
pub fn status_row(ui: &mut Ui, status: &str, control_w: f32, control: impl FnOnce(&mut Ui)) {
    let ink = palette(ui.ctx()).ink;
    control_row_of(
        ui,
        |ui| {
            let role = tokens::Role { size: 15.0, face: theme::REGULAR, tracking_em: 0.0 };
            let mut job = tokens::job(role, status, ink);
            for section in &mut job.sections {
                section.format.line_height = Some(24.0);
            }
            let text = egui::WidgetText::from(job);
            let galley = text.into_galley(
                ui,
                Some(egui::TextWrapMode::Wrap),
                ui.available_width(),
                egui::FontSelection::Default,
            );
            ui.add_space(((CONTROL_MIN_HEIGHT - galley.size().y) / 2.0).max(0.0));
            ui.label(galley);
        },
        control_w,
        control,
    );
}

/// The shared body of [`control_row`] and [`status_row`]: whatever `text`
/// paints, measured, then the control right-aligned and vertically centred on
/// exactly that height.
pub fn control_row_of(ui: &mut Ui, text: impl FnOnce(&mut Ui), control_w: f32, control: impl FnOnce(&mut Ui)) {
    card_row(ui, |ui| {
        let width = ui.available_width();
        let text_width = (width - control_w - ROW_GAP).max(80.0);
        let origin = ui.cursor().min;
        let text = ui.allocate_ui_with_layout(
            Vec2::new(text_width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(text_width);
                text(ui);
            },
        );
        let height = text.response.rect.height().max(CONTROL_MIN_HEIGHT);
        let control_rect = Rect::from_min_size(
            Pos2::new(origin.x + width - control_w, origin.y),
            Vec2::new(control_w, height),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(control_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            control,
        );
    });
}

/// 3e's settings row: label, description, trailing 40x22 pill. Returns the new
/// value. The pill is paint-only ([`theme::toggle_pill`]), so the click sense
/// is allocated here.
pub fn toggle_row(ui: &mut Ui, label: &str, description: &str, tip: &str, value: bool) -> bool {
    let mut next = value;
    control_row_tip(ui, label, description, tip, false, TOGGLE_SIZE.x, |ui| {
        controls::switch(ui, &mut next);
    });
    next
}

/// A row that reports a value rather than editing one (About).
pub fn value_row(ui: &mut Ui, label: &str, description: &str, tip: &str, value: &str) {
    let ink = palette(ui.ctx()).text_nav;
    let width = ui.fonts_mut(|f| f.layout_job(tokens::job(VALUE, value, ink))).size().x.ceil() + 2.0;
    control_row_tip(ui, label, description, tip, false, width, |ui| {
        ui.label(tokens::job(VALUE, value, ink));
    });
}

/// A [`toggle_row`] that can be switched off, for a child of a master switch.
///
/// **Disabled means disabled, not merely painted grey.** The pill senses no
/// click, sets no hover cursor, and is drawn at
/// [`theme::toggle_pill_disabled`]'s greyed treatment; the row's text is
/// ghosted so the whole row reads as inert rather than only its control. That
/// is the pair `minutes_stepper` already keeps together and the pair this
/// codebase keeps having to reunite -- "looks disabled" and "is disabled".
///
/// **The row is greyed, never hidden.** A child that vanished when its master
/// switch went off would reflow the card on every click, would hide the value
/// it is about to restore, and -- worst of the three -- would teach the user
/// nothing about what the master switch just did. Three rows going grey says
/// "these are what I turned off"; three rows disappearing says nothing at all.
///
/// The returned value is unchanged when `enabled` is false, so an off master
/// switch cannot have its children edited out from under it by a stray click.
pub fn child_toggle_row(
    ui: &mut Ui,
    label: &str,
    description: &str,
    tip: &str,
    value: bool,
    enabled: bool,
) -> bool {
    if enabled {
        return toggle_row(ui, label, description, tip, value);
    }
    control_row_tip(ui, label, description, tip, true, TOGGLE_SIZE.x, |ui| {
        ui.add_enabled_ui(false, |ui| {
            let mut copy = value;
            controls::switch(ui, &mut copy);
        });
    });
    value
}

/// A row with no control at all: a statement, not a setting.
///
/// Used for `clipboard_history_note()`, and shaped exactly like About's account
/// line -- the same `card_row` plus `row_text`, no trailing column. A row with
/// an empty right-hand column would read as a field that failed to load, and a
/// *disabled* toggle would read as a feature that is present and broken. It is
/// neither: it is a thing that is always on and always will be.
pub fn note_row(ui: &mut Ui, label: &str, note: &str, tip: &str) {
    card_row(ui, |ui| row_text_ink(ui, label, note, tip, false));
}

/// The v2 outline button every Settings pane uses: the kit's 42 px row button,
/// painted inert (and answering `false`) when `enabled` is off.
pub fn outline_button(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    if enabled {
        return controls::button(ui, ButtonKind::Outline, controls::ROW, label, None).clicked();
    }
    ui.add_enabled_ui(false, |ui| {
        controls::button(ui, ButtonKind::Outline, controls::ROW, label, None);
    });
    false
}

/// How wide [`outline_button`] draws `label`.
pub fn outline_button_width(ui: &Ui, label: &str) -> f32 {
    controls::button_width(ui.ctx(), ButtonKind::Outline, controls::ROW, label, false)
}

/// What a typed entry commits to: the number if it is one, otherwise the value
/// that was already there.
///
/// Every path runs through [`clamp_auto_lock_minutes`], so the committed value
/// is by construction one `Settings::auto_lock_timeout` will use unaltered --
/// this control cannot put a number on screen that the clamp then overrides.
/// A non-number (empty, mid-edit, "soon", or a value too large for `u64`)
/// leaves the previous value alone rather than resetting to a default: the
/// user pressing Escape's worth of nonsense should not silently change their
/// lock timeout.
/// [`parse_minutes_entry`] held to a range of the caller's -- the stepper is
/// shared by every minutes setting on this window, and each has its own
/// bounds (see `settings::clamp_sync_poll_minutes`).
pub fn parse_minutes_entry_with(text: &str, previous: u64, clamp: MinutesClamp) -> u64 {
    match text.trim().parse::<u64>() {
        Ok(minutes) => clamp(minutes),
        Err(_) => clamp(previous),
    }
}

/// The range a minutes stepper holds its value to.
pub type MinutesClamp = fn(u64) -> u64;

/// One step down, never below the floor.
pub fn decrement_minutes_with(value: u64, clamp: MinutesClamp) -> u64 {
    clamp(value.saturating_sub(1))
}

/// One step up. `saturating_add` for the same reason `auto_lock_timeout`
/// saturates: `u64::MAX` is reachable from a hand-edited file, and `+ 1` on it
/// panics in a debug build.
pub fn increment_minutes_with(value: u64, clamp: MinutesClamp) -> u64 {
    clamp(value.saturating_add(1))
}

/// `[-] [ 15 ] [+]` in 3e's segmented-control box. Returns the value after this
/// frame; `buffer` is the caller's persistent text state.
///
/// `enabled == false` is the auto-lock toggle being off, and it is a *disabled*
/// control rather than a hidden one: the number stays on screen (greyed, so it
/// reads as inert) because it is still the number that comes back when the
/// toggle is turned on again, and a control that disappears takes its value's
/// visibility with it. Nothing in here is merely painted differently --
/// neither step button senses a click, and the text field is replaced by a
/// painted galley rather than a read-only `TextEdit`, so there is no widget
/// left to focus, click into, or type at. "Looks disabled" and "is disabled"
/// are the pair this codebase keeps having to reunite.
pub fn minutes_stepper(ui: &mut Ui, value: u64, buffer: &mut String, enabled: bool) -> u64 {
    minutes_stepper_with(ui, value, buffer, enabled, clamp_auto_lock_minutes)
}

/// [`minutes_stepper`] over a range of the caller's -- see [`MinutesClamp`].
pub fn minutes_stepper_with(
    ui: &mut Ui,
    value: u64,
    buffer: &mut String,
    enabled: bool,
    clamp: MinutesClamp,
) -> u64 {
    let p = palette(ui.ctx());
    let (outer, _) = ui.allocate_exact_size(
        Vec2::new(STEPPER_STEP_WIDTH * 2.0 + STEPPER_VALUE_WIDTH, STEPPER_HEIGHT),
        Sense::hover(),
    );
    // 3e has no disabled variant of its segmented control, so the greyed
    // treatment is built from 3e's own two lighter greys: the card's hairline
    // border in place of the control border, on the canvas grey in place of
    // white. No new colour is introduced for it.
    let (fill, border) = if enabled {
        (p.card, p.border)
    } else {
        (p.list_bg, p.row_rule)
    };
    ui.painter().rect(
        outer,
        CornerRadius::same(STEPPER_RADIUS),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let minus = Rect::from_min_size(outer.min, Vec2::new(STEPPER_STEP_WIDTH, STEPPER_HEIGHT));
    let field = Rect::from_min_size(
        Pos2::new(minus.max.x, outer.min.y),
        Vec2::new(STEPPER_VALUE_WIDTH, STEPPER_HEIGHT),
    );
    let plus = Rect::from_min_size(
        Pos2::new(field.max.x, outer.min.y),
        Vec2::new(STEPPER_STEP_WIDTH, STEPPER_HEIGHT),
    );
    for x in [field.min.x, field.max.x] {
        ui.painter().rect_filled(
            Rect::from_min_max(Pos2::new(x, outer.min.y), Pos2::new(x + 1.0, outer.max.y)),
            CornerRadius::ZERO,
            border,
        );
    }

    // The buttons run *before* the field is drawn, and that ordering is
    // load-bearing rather than incidental: a `TextEdit` paints the string it
    // was handed, so updating `buffer` after drawing it left the field showing
    // the previous number for one whole frame -- press `-` on 16 and the value
    // was 15 while the control still read 16.
    //
    // A step operates on what the field currently *shows*, not on the last
    // committed value, so typing 45 and then pressing `+` gives 46 rather than
    // discarding the 45 and giving 16.
    let shown = parse_minutes_entry_with(buffer, value, clamp);
    let mut next = value;
    // The floor is shown, not merely enforced: at the minimum there is nothing
    // below to step to, and a `-` that accepts the click and refuses the change
    // is the same lie as a switch that does nothing. `enabled &&` in front of
    // both, so an off toggle disables the ends for the same reason.
    if step_button(ui, minus, "-", enabled && shown > decrement_minutes_with(shown, clamp)) {
        next = decrement_minutes_with(shown, clamp);
    }
    if step_button(ui, plus, "+", enabled && shown < increment_minutes_with(shown, clamp)) {
        next = increment_minutes_with(shown, clamp);
    }
    let stepped = next != value;
    if stepped {
        *buffer = next.to_string();
    }

    if !enabled {
        // A painted galley, not a disabled/read-only `TextEdit`: egui's
        // read-only text edit still takes focus, still shows a caret and
        // still accepts a click, which is precisely the "greyed out but
        // secretly live" state this is meant not to be. Nothing here is
        // interactive because there is no widget here at all.
        let font = FontId::new(15.0, FontFamily::Name(theme::SEMIBOLD.into()));
        let ink_middle = theme::face_ink_middle(ui, &font);
        let galley = ui.painter().layout_no_wrap(value.to_string(), font, p.text_ghost);
        ui.painter().galley(
            Pos2::new(field.center().x - galley.size().x / 2.0, field.center().y - ink_middle),
            galley,
            p.text_ghost,
        );
        // Kept in step with the committed value while the control is off, so
        // turning the toggle back on hands the live field the number that has
        // been on screen all along rather than a stale mid-edit fragment.
        *buffer = value.to_string();
        return value;
    }

    // Frameless: the box around it is painted above, so `TextEdit`'s own frame
    // would draw a second, differently-rounded rectangle inside it.
    // The number is placed by hand rather than by `horizontal_align(Center)`,
    // and that is a measurement, not a preference. On egui 0.35 a singleline
    // `TextEdit` centres its galley over a region 12pt WIDER than the rect it
    // is handed: given `field.shrink(4.0)` (48pt) it centred over 60pt, which
    // put the number 6pt right of the cell while the greyed branch above --
    // which centres an explicit galley -- sat dead centre. So the live control
    // and the disabled one disagreed by 6pt horizontally and 3.5pt vertically,
    // which is what the bug report was.
    //
    // `desired_width` does NOT move it (measured: 48 and 36 give the same
    // result), so there is no width to tune. What IS exact is `Align::Min`,
    // which lands the text at precisely `rect.min.x`. The origin is therefore
    // computed here from the same `layout_no_wrap` measurement the greyed
    // branch uses, so the two branches now agree BY CONSTRUCTION rather than
    // by coincidence -- and neither depends on the 12pt discrepancy being
    // understood, which it is not.
    //
    // The rect still runs to the cell's right edge so most of the cell stays
    // clickable; only the text's left edge moves with the digit count.
    //
    // **Vertically it is placed by its INK, not by its box**, for the same
    // reason and by the same arithmetic as the greyed branch. `Align::Center`
    // centred the galley's box, and a 12-point row carries its descender band
    // under the digits, so the number sat above the cell's middle -- the
    // owner's "feels not centered", of a `5` with no descender to be centred
    // with. `Align::Min` lands the row's top at exactly `rect.min.y`, so the
    // top is chosen to put the face's cap-band middle on the cell's middle.
    let font = FontId::new(15.0, FontFamily::Name(theme::SEMIBOLD.into()));
    let measured = ui.painter().layout_no_wrap(buffer.clone(), font.clone(), p.ink);
    let text_width = measured.size().x;
    let row_top = field.center().y - theme::face_ink_middle(ui, &font);
    let inner = field.shrink(4.0);
    let entry = ui.put(
        Rect::from_min_max(
            Pos2::new(field.center().x - text_width / 2.0, row_top),
            Pos2::new(inner.max.x, row_top + measured.size().y),
        ),
        egui::TextEdit::singleline(buffer)
            .id(egui::Id::new(STEPPER_FIELD_ID))
            .frame(egui::Frame::new())
            .font(font)
            .horizontal_align(egui::Align::Min)
            .vertical_align(egui::Align::Min)
            .margin(Margin::ZERO),
    );
    if entry.lost_focus() && !stepped {
        next = parse_minutes_entry_with(buffer, value, clamp);
    }

    // Reconciled only when the field is not being typed into -- otherwise every
    // keystroke would be replaced by the committed value and the field could
    // never be edited at all.
    if !entry.has_focus() {
        *buffer = next.to_string();
    }
    next
}

/// One end cell of the stepper. Inert when `enabled` is false: no click sense,
/// no hover cursor, ghosted glyph.
pub fn step_button(ui: &mut Ui, rect: Rect, glyph: &str, enabled: bool) -> bool {
    let p = palette(ui.ctx());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, egui::Id::new(STEPPER_FIELD_ID).with(glyph), sense);
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = if enabled { p.text_nav } else { p.text_ghost };
    // ASCII `-` and `+` rather than U+2212 MINUS SIGN: the bundled Archivo
    // subset is the only face these can render in, and a glyph it lacks would
    // paint as a replacement box.
    let galley = ui.painter().layout_no_wrap(
        glyph.to_owned(),
        FontId::new(18.0, FontFamily::Name(theme::SEMIBOLD.into())),
        color,
    );
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    enabled && response.clicked()
}

pub fn clipboard_interval_label() -> &'static str {
    t("prefs.clipboard_interval_label")
}

/// **States the unit, the range and the resolution**, because all three are
/// things a user would otherwise discover by being refused. The floor is
/// stated on screen and not only enforced, exactly as `settings_v2::IDLE_MINUTES_SUB`
/// states its own.
pub fn clipboard_interval_sub() -> &'static str {
    t("prefs.clipboard_interval_sub")
}

/// The tip behind the row's `?` dot.
pub fn clipboard_interval_tip() -> &'static str {
    t("prefs.clipboard_interval_tip")
}

/// What the interval field says when it refuses an entry.
///
/// One sentence per refusal, rather than one shared "invalid": the whole
/// reason `settings::ClipboardEntry` has four variants is that `soon`, `0.1`,
/// `90` and `1.25` are wrong in four different ways and a user who typed one
/// of them needs to be told which.
///
/// The refused entry is **not** applied, so the value in effect is still the
/// one shown a moment ago -- which is why every one of these says what the
/// field wants rather than only what it got.
pub fn clipboard_entry_not_a_number() -> &'static str {
    t("prefs.clipboard_entry_not_a_number")
}

pub fn clipboard_entry_below_floor() -> &'static str {
    t("prefs.clipboard_entry_below_floor")
}

pub fn clipboard_entry_above_ceiling() -> &'static str {
    t("prefs.clipboard_entry_above_ceiling")
}

pub fn clipboard_entry_between_steps() -> &'static str {
    t("prefs.clipboard_entry_between_steps")
}

/// The interval row: the field, and under it whatever the last refused entry
/// has to be told to the user.
///
/// The message is drawn *inside* the row's text column rather than as a row of
/// its own, so it appears attached to the field it is about and the card does
/// not change height by a whole row when an entry is refused.
pub fn interval_row(ui: &mut Ui, entry: &mut IntervalEntry, seconds: &mut u64, enabled: bool) {
    let description = entry
        .refused
        .map_or(clipboard_interval_sub(), |error| error);
    // Two calls rather than a function pointer chosen up front: the two row
    // helpers take a closure, and a `let row = if .. { control_row } else
    // { control_row_ghosted }` cannot be given a type general enough over
    // the closure's lifetime.
    if enabled {
        control_row_tip(ui, clipboard_interval_label(), description, clipboard_interval_tip(), false, STEPPER_STEP_WIDTH + STEPPER_VALUE_WIDTH, |ui| {
            interval_field(ui, entry, seconds, true);
        });
    } else {
        control_row_tip(ui, clipboard_interval_label(), description, clipboard_interval_tip(), true, STEPPER_STEP_WIDTH + STEPPER_VALUE_WIDTH, |ui| {
            interval_field(ui, entry, seconds, false);
        });
    }
}

/// The text field itself, in the same box `minutes_stepper` paints -- but
/// without the `-`/`+` cells.
///
/// **No stepper here, and that is a decision rather than an omission.** The
/// auto-lock control steps in whole minutes and its range is unbounded above,
/// so `-`/`+` is the natural way to move it. This range is 0.5 to 60 in tenths
/// of a minute: 596 steps, which no one is going to press their way across,
/// and a `+` from 0.5 would land on 0.6, a value almost nobody wants. Typing
/// is the operation this field is for, so typing is the whole of it.
pub fn interval_field(ui: &mut Ui, state: &mut IntervalEntry, seconds: &mut u64, enabled: bool) {
    let p = palette(ui.ctx());
    let (outer, _) = ui.allocate_exact_size(
        Vec2::new(STEPPER_VALUE_WIDTH + STEPPER_STEP_WIDTH, STEPPER_HEIGHT),
        Sense::hover(),
    );
    // The same two greys `minutes_stepper` uses for its disabled state, so the
    // two numeric controls in this window are disabled in the same visual
    // language. No new colour.
    let (fill, border) = if enabled {
        (p.card, p.border)
    } else {
        (p.list_bg, p.row_rule)
    };
    ui.painter().rect(
        outer,
        CornerRadius::same(STEPPER_RADIUS),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let committed = ClearInterval::from_seconds(*seconds);
    if !enabled {
        // A painted galley, not a read-only `TextEdit`, for the reason
        // `minutes_stepper` gives at length: egui's read-only text edit still
        // takes focus, still shows a caret and still accepts a click, which is
        // precisely the "greyed out but secretly live" state this must not be.
        // There is no widget here at all.
        let galley = ui.painter().layout_no_wrap(
            committed.as_minutes_text(),
            FontId::new(15.0, FontFamily::Name(theme::SEMIBOLD.into())),
            p.text_ghost,
        );
        ui.painter().galley(
            Pos2::new(
                outer.center().x - galley.size().x / 2.0,
                outer.center().y - galley.size().y / 2.0,
            ),
            galley,
            p.text_ghost,
        );
        // Kept in step with the committed value while the control is off, so
        // turning the master switch back on hands the live field the number
        // that has been on screen all along rather than a stale fragment.
        state.text = committed.as_minutes_text();
        return;
    }

    // Placed by hand from the same `layout_no_wrap` measurement the greyed
    // branch uses, so the two branches agree BY CONSTRUCTION rather than by
    // coincidence -- see `minutes_stepper`, where the 6pt disagreement between
    // a centred `TextEdit` and a centred galley was the bug report.
    let text_width = ui
        .painter()
        .layout_no_wrap(
            state.text.clone(),
            FontId::new(15.0, FontFamily::Name(theme::SEMIBOLD.into())),
            p.ink,
        )
        .size()
        .x;
    let inner = outer.shrink(4.0);
    let entry = ui.put(
        Rect::from_min_max(
            Pos2::new(outer.center().x - text_width / 2.0, inner.min.y),
            inner.max,
        ),
        egui::TextEdit::singleline(&mut state.text)
            .id(egui::Id::new(INTERVAL_FIELD_ID))
            .frame(egui::Frame::new())
            .font(FontId::new(15.0, FontFamily::Name(theme::SEMIBOLD.into())))
            .horizontal_align(egui::Align::Min)
            .vertical_align(egui::Align::Center)
            .margin(Margin::ZERO),
    );

    // **Committed on losing focus, and only then.** Judging every keystroke
    // would refuse `0.` on the way to `0.5` and refuse an empty field the
    // moment the user selected all and started again.
    if entry.lost_focus() {
        match parse_clipboard_minutes(&state.text) {
            ClipboardEntry::Accepted(interval) => {
                *seconds = interval.seconds();
                state.refused = None;
                // Normalised, so `1,5` and `1.50` come back as `1.5` -- the
                // field then shows the value in the form the app stores it,
                // and the two cannot appear to disagree.
                state.text = interval.as_minutes_text();
            }
            // **A refusal leaves the committed value exactly where it was**
            // and puts the reason under the field. The text is deliberately
            // NOT reverted: the user is looking at what they typed while
            // reading why it was not taken, and silently replacing it would
            // hide the thing being explained.
            ClipboardEntry::NotANumber => {
                state.refused = Some(clipboard_entry_not_a_number());
            }
            ClipboardEntry::BelowFloor => {
                state.refused = Some(clipboard_entry_below_floor());
            }
            ClipboardEntry::AboveCeiling => {
                state.refused = Some(clipboard_entry_above_ceiling());
            }
            ClipboardEntry::BetweenSteps => {
                state.refused = Some(clipboard_entry_between_steps());
            }
        }
    }
}

pub const GROUP_GAP: f32 = 10.0;

/// A group: an optional tracked-capitals title over a card, 10 apart.
pub fn group(ui: &mut Ui, title: Option<&str>, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = GROUP_GAP;
        if let Some(title) = title {
            group_title(ui, title);
        }
        add(ui);
    });
}

/// `sw`: a switch bound to a setting. With `enabled` false it is painted
/// inert and `value` is left alone.
pub fn switch_row(ui: &mut Ui, title: &str, sub: &str, tip: &str, value: &mut bool, enabled: bool) {
    control_row_tip(ui, title, sub, tip, !enabled, 50.0, |ui| {
        if enabled {
            controls::switch(ui, value);
        } else {
            ui.add_enabled_ui(false, |ui| {
                let mut copy = *value;
                controls::switch(ui, &mut copy);
            });
        }
    });
}

/// `sg`: a segmented control; the index the user picked this frame.
pub fn segment_row(ui: &mut Ui, title: &str, sub: &str, tip: &str, options: &[&str], selected: usize) -> Option<usize> {
    let width = controls::segmented_width(ui.ctx(), options, controls::SEG_SETTINGS);
    let mut picked = None;
    control_row_tip(ui, title, sub, tip, false, width, |ui| picked = controls::segmented(ui, options, selected, controls::SEG_SETTINGS));
    picked
}

/// `bt`: an outline button; whether it was clicked.
pub fn button_row(ui: &mut Ui, title: &str, sub: &str, tip: &str, label: &str, _danger: bool) -> bool {
    let width = controls::button_width(ui.ctx(), ButtonKind::Outline, controls::ROW, label, false);
    let mut clicked = false;
    control_row_tip(ui, title, sub, tip, false, width, |ui| {
        clicked = controls::button(ui, ButtonKind::Outline, controls::ROW, label, None).clicked();
    });
    clicked
}

/// The bar itself, without a caption.
///
/// Split out of [`progress_bar`] because the scan needs the same bar and a
/// different sentence: `download_label` measures BYTES, and a scan measures
/// passwords. Drawing the update card's caption under a scan's bar would have
/// put "61 B of 128 B" under a whole-vault check -- a number that is true of
/// nothing.
pub fn progress_track(ui: &mut Ui, fraction: f32) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 8.0),
        Sense::hover(),
    );
    ui.painter().rect_filled(rect, CornerRadius::same(4), palette(ui.ctx()).meter_track);
    let filled =
        Rect::from_min_size(rect.min, Vec2::new(rect.width() * fraction, rect.height()));
    ui.painter().rect_filled(
        filled,
        CornerRadius::same(4),
        palette(ui.ctx()).blue,
    );
}
