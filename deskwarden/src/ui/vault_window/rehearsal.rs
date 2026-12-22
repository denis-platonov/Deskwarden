//! **Design 4d: trying a sequence out with made-up words, before a real
//! password is ever in play.**
//!
//! [`substitute`] is the guarantee, and it is pure: every typed payload becomes
//! a fixed sample, and the keys and the pauses stay as they are.
//! [`sample_plan`] builds the plan from the sequence alone, so no value from
//! the vault is ever near it, and [`rehearsal_plan`] bounds it as a real fill
//! is bounded. Nothing here types: Windows' `scratch_window` and the Mac's
//! `rehearsal` hand the plan to the sender a real fill uses.

use deskwarden_core::key_plan::{self as sequence, Plan, Step};
use deskwarden_core::key_sequence::{self, FieldRef, Token};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use std::time::Duration;

use crate::theme;

// ---------------------------------------------------------------------------
// The substitution
// ---------------------------------------------------------------------------

/// The design's own sample for the first thing a sequence types.
pub const SAMPLE_USER: &str = "sample-user";

/// The design's own sample for everything a sequence types after the first
/// thing. **Named so that a user who sees it in a log, a screenshot or a
/// support ticket knows immediately that it is not a credential.**
pub const SAMPLE_PASSWORD: &str = "not-a-real-password";

/// The sample a text step at `text_step_index` (counted among text steps only)
/// is given.
///
/// The rule is the design's: the first thing typed stands for the username and
/// everything after it stands for the password. **The safety property does not
/// rest on this choice.** It rests on the fact that every arm returns a
/// constant -- there is no branch here that can return an argument, so no
/// payload from the caller can survive [`substitute`] whatever the sequence
/// looked like.
pub fn sample_for(text_step_index: usize) -> &'static str {
    if text_step_index == 0 {
        SAMPLE_USER
    } else {
        SAMPLE_PASSWORD
    }
}

/// Replaces every typed payload with a sample, and changes nothing else.
///
/// `rate` is carried through unchanged: it is what the keyboard sleeps
/// between characters, and rewriting it would make the rehearsal's timing a
/// story about a sequence the user is not going to send.
///
/// **Back-to-back text steps are one act.** [`sequence::plan`] joins every
/// contiguous run of typing into one run, so two text steps in a row only ever
/// come from that run being chopped into bursts -- a long password split for
/// its foreground checks. Each burst used to get a sample of its own, so a
/// rehearsal of a long password typed the password sample twice.
pub fn substitute(steps: &[Step]) -> Vec<Step> {
    let mut text_seen = 0usize;
    let mut out = Vec::with_capacity(steps.len());
    let mut after_text = false;
    for step in steps {
        match step {
            Step::Text { rate, .. } => {
                if !after_text {
                    let text = sample_for(text_seen).to_string();
                    text_seen += 1;
                    out.push(Step::Text { text, rate: *rate });
                }
                after_text = true;
                continue;
            }
            // Untouched, deliberately: the pauses and the key presses are the
            // half of the timing a user is rehearsing to check.
            Step::Key { key, mods } => out.push(Step::Key { key, mods: *mods }),
            Step::Wait(d) => out.push(Step::Wait(*d)),
        }
        after_text = false;
    }
    out
}

/// The plan a rehearsal actually sends: [`substitute`], re-chunked and
/// re-bounded.
///
/// Takes `&Plan` rather than `&[Step]` so that no caller can hand this a step
/// list it assembled itself and skip the substitution.
pub fn rehearsal_plan(real: &Plan) -> Result<Plan, sequence::Refusal> {
    sequence::replan(substitute(real.steps()))
}

/// The sample a `{TOTP}` resolves to for a rehearsal. Six zeros: a shape a
/// user recognises as a code, and a value no authenticator will ever emit.
pub const SAMPLE_TOTP: &str = "000000";

/// **The plan a rehearsal starts from, built without the vault.**
///
/// [`substitute`] would replace every payload anyway, so the obvious thing --
/// plan the user's sequence against the real item and then substitute -- makes
/// one more copy of the password than the feature needs, on the UI thread, for
/// no gain: the *shape* a rehearsal reproduces is its keys, its waits and its
/// rates, and none of those depend on what a field resolves to. `MAX_BURST`
/// chunking does depend on payload length, and that is precisely what
/// [`sequence::replan`] redoes on the substituted text, so planning against the
/// real values would have its answer thrown away.
///
/// So the sequence is resolved against the samples from the start, and
/// [`substitute`] then runs over the result anyway. The two are not redundant:
/// this is the reason no vault value is ever *near* a rehearsal, and that is
/// the reason no vault value can *survive* one.
///
/// An empty sequence is the item's default, exactly as a real fill treats it --
/// rehearsing "nothing" for an item that fills perfectly well would be a
/// rehearsal of the wrong thing.
pub fn sample_plan(sequence: &str) -> Result<Plan, sequence::Refusal> {
    let sequence =
        if sequence.is_empty() { key_sequence::DEFAULT_SEQUENCE } else { sequence };
    let tokens = key_sequence::parse(sequence);
    // Every custom field the sequence names, given a sample. Collected from the
    // tokens rather than from the item, because there is no item here: a
    // `{S:PIN}` must rehearse whether or not this vault has a `PIN`.
    let custom: Vec<(&str, std::borrow::Cow<'_, str>)> = tokens
        .iter()
        .filter_map(|token| match token {
            Token::Field(FieldRef::Custom(name)) => Some((name.as_str(), SAMPLE_PASSWORD.into())),
            _ => None,
        })
        .collect();
    sequence::plan(
        &tokens,
        &sequence::Resolved {
            username: SAMPLE_USER,
            password: SAMPLE_PASSWORD,
            totp: Some(SAMPLE_TOTP),
            custom,
        },
    )
}

// ---------------------------------------------------------------------------
// The transcript
// ---------------------------------------------------------------------------

/// One line of the design's "WHAT ARRIVED" list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrival {
    /// Characters that were typed.
    Typed(String),
    /// A key that was pressed, in the words the step list uses.
    Pressed(String),
    /// A pause.
    Paused(Duration),
}

/// The transcript, read off the plan that was **actually sent**.
///
/// Not off the plan that was *going* to be sent: the argument is the
/// rehearsal plan, after substitution and after chunking, so a transcript can
/// never show something the sender was not given.
///
/// Adjacent text chunks are joined back up, because the chunking is an
/// artefact of `MAX_BURST` and not something the user typed -- a
/// `not-a-real-password` split across two bursts arrived as one word.
pub fn transcript(sent: &Plan) -> Vec<Arrival> {
    let mut out: Vec<Arrival> = Vec::new();
    for step in sent.steps() {
        match step {
            Step::Text { text, .. } => match out.last_mut() {
                Some(Arrival::Typed(existing)) => existing.push_str(text),
                _ => out.push(Arrival::Typed(text.clone())),
            },
            Step::Key { key, .. } => out.push(Arrival::Pressed(key.token.to_string())),
            Step::Wait(d) => out.push(Arrival::Paused(*d)),
        }
    }
    out
}

/// The design's timing readout: `2.1 s`, or `250 ms` under a second.
///
/// Shares [`crate::vault_window::detail_edit::duration_label`] with the
/// builder's own budget line, so the number a user reads before rehearsing and
/// the number they read after cannot be written in two different ways.
pub fn elapsed_label(elapsed: Duration) -> String {
    super::detail_edit::duration_label(elapsed)
}

/// How many acts the rehearsal will perform, for the line above the
/// transcript.
///
/// **Counted off the transcript and not off `Plan::len()`**, which is the
/// chunk count: `sequence::plan` splits text at `MAX_BURST`, so a six-act
/// sequence plans as nine steps and a user told "9 steps" is being told about
/// an implementation detail.
pub fn acts(sent: &Plan) -> usize {
    transcript(sent).len()
}

// ---------------------------------------------------------------------------
// The readout
// ---------------------------------------------------------------------------

/// What the readout says while the sequence is still being typed.
pub fn waiting_note() -> &'static str {
    crate::i18n::t("rehearsal.waiting")
}

/// The design's heading for the panel showing what really landed.
pub fn arrived_heading() -> &'static str {
    crate::i18n::t("rehearsal.arrived_heading")
}

/// The glyph for a Tab that arrived.
///
/// **Not the design's U+21E5.** 4d draws these two marks in a browser, which
/// falls through to a system font that has them; this crate's monospace stack
/// is Consolas over egui's Hack, and `has_glyph` answers `false` for U+21E5,
/// U+23CE *and* U+21B5 in both. A codepoint the stack lacks is drawn as a tofu
/// box -- which is exactly the blank a rehearsal must not answer with, and the
/// same trap [`crate::theme::close_glyph`] exists for. Bundling a fourth face
/// for two characters was rejected against changing the two characters.
///
/// U+2192 and U+00B6 both render, and
/// `scratch_window::the_tab_and_enter_glyphs_are_drawable_in_the_panel_font`
/// asks the real font stack rather than assuming -- so a stack change that
/// took these away is red rather than a rectangle in a screenshot.
pub const ARRIVED_TAB: char = '\u{2192}';

/// The glyph for an Enter that arrived. See [`ARRIVED_TAB`] for why this is a
/// pilcrow and not the design's U+23CE.
pub const ARRIVED_ENTER: char = '\u{00b6}';

/// The characters that really landed, with the two invisible keys drawn.
///
/// **Read off the edit control, not off the plan.** [`transcript`] says what
/// was *sent*; this says what *arrived*, and the whole value of a rehearsal is
/// that those two can differ -- a control that eats a Tab, or a dialog that was
/// not ready for the first character, shows up here and nowhere else.
///
/// A Tab and an Enter are otherwise invisible in a transcript, and a rehearsal
/// whose readout cannot tell "the Tab arrived" from "the Tab did not" is a
/// readout that answers the one question it was opened to answer with a blank.
/// The carriage return of a Windows line ending is dropped rather than drawn:
/// it is how the edit control stores a line break, not a key anybody sent.
pub fn arrived_panel(arrived: &str) -> String {
    let mut out = String::with_capacity(arrived.len());
    for ch in arrived.chars() {
        match ch {
            '\t' => out.push(ARRIVED_TAB),
            '\r' => {}
            '\n' => {
                out.push(ARRIVED_ENTER);
                out.push('\n');
            }
            other => out.push(other),
        }
    }
    out
}

/// The line above the transcript: the design's `Rehearsal finished · 2.1 s`,
/// with the act count beside it.
///
/// **Acts, not `Plan::len()`.** See [`acts`]: `plan` chops text at
/// [`sequence::MAX_BURST`], so a six-act sequence plans as
/// nine steps and a user told "9" is being told an implementation detail.
pub fn finished_line(elapsed: Duration, acts: usize) -> String {
    crate::i18n::tn("rehearsal.finished", acts as u64, &[("elapsed", &elapsed_label(elapsed))])
}

/// The whole readout, as the one string the scratch window's panel shows.
///
/// Windows line endings because its one consumer is a Win32 edit control,
/// which draws a bare `\n` as a box rather than as a line break.
pub fn report_text(arrived: &str, elapsed: Duration, acts: usize) -> String {
    format!(
        "{}\r\n\r\n{}\r\n{}",
        finished_line(elapsed, acts),
        arrived_heading(),
        arrived_panel(arrived).replace('\n', "\r\n")
    )
}

// ---------------------------------------------------------------------------
// The surface (design 4d)
//
// What of 4d is here and what is deliberately not.
//
// The chrome, the type and the three bands are 4d's: a 470-wide card at
// `border-radius: 12px`, a header rule carrying the green check and
// `Rehearsal finished · 2.1 s` with `scratch window` right-aligned in
// `TEXT_GHOST`, the dark `#201e1d` transcript panel under a tracked mono
// `WHAT ARRIVED`, the two invisible keys in `#7fa4ef`, a label/value list at
// 4d's own 96pt label column, and a tinted footer. What is NOT here, and why:
//
//  * **"Dropped keys", "Focus changes" and "Slowest field".** 4d fills its
//    lower list with three MEASUREMENTS of the run. This crate cannot make
//    any of them. `Injector::fill_sequence` reports one `FillOutcome` for a
//    whole plan, not a per-key acknowledgement, so "dropped keys" has no
//    observation behind it; nothing watches the foreground *during* a
//    rehearsal, so "focus changes" would be a count of nothing; and "ready
//    after 190 ms" is a round trip to a control this window owns and does not
//    instrument. Three rows of confident-looking numbers with no measurement
//    under them is the worst thing this surface could show, because the whole
//    point of a rehearsal is that the user believes what it says. So the list
//    reports what IS known -- exactly what the sender was handed, act by act,
//    from `transcript` -- under a heading that says so.
//  * **"Your 250 ms wait has 60 ms of headroom. Deskwarden can trim it to
//    200 ms."** The same gap, one step further on: it is advice derived from
//    the "slowest field" measurement that is not taken, plus an edit to the
//    sequence applied from a window that does not hold the draft.
//  * **"Save rule" and "Rehearse again" in the footer.** The footer answers
//    with one `Close`. *Save rule* belongs to the editor -- this is a separate
//    OS window, opened from a form that still holds the unsaved draft, and a
//    Save here would be a second writer of the same item reachable while the
//    first one is on screen. *Rehearse again* would need the substituted plan
//    kept alive after the run, and `Inner::plan` is deliberately taken by the
//    frame that starts the send precisely so a rehearsal cannot be started
//    twice from one window. Closing and pressing *Rehearse with fake data*
//    again is the path, and it re-reads the sequence as it now stands, which
//    is what a user who has just edited it wants anyway.
// ---------------------------------------------------------------------------

/// The transcript panel is dark in BOTH themes (it is a terminal-like readout,
/// design 4d), so its four inks are the light palette's own entries, fixed,
/// rather than being read from the context's palette -- which, in the dark
/// theme, would turn the panel light under light text.
///
/// The panel's ground.
pub const PANEL_INK: Color32 = crate::kit::tokens::Palette::LIGHT.ink;
/// The design's near-white on the dark transcript panel.
pub const PANEL_TEXT: Color32 = crate::kit::tokens::Palette::LIGHT.window_bg;
/// The panel's small heading.
pub const PANEL_HEADING: Color32 = crate::kit::tokens::Palette::LIGHT.text_ghost;
/// The invisible keys, drawn in the design's blue.
pub const PANEL_KEY: Color32 = crate::kit::tokens::Palette::LIGHT.blue_soft;

// 4d's refusal band, which is 4e's one red.
//
// **The palette's own entries, not a third copy of the hexes.** These were
// `#fdf3f2` and `#e8a9a2` written out here, and they are `DANGER_WASH`
// and `DANGER_EDGE` to the byte -- one of three files that each named
// the same red privately, which does not stop a fourth surface reaching for
// red and only stops anyone noticing when one of them gets it wrong.
//
// **NOT `theme::secret_band()`**, and that is the whole reason these are
// still named here rather than being one call. That helper carries 4e's rule
// about SECRETS with it, and this band is not one: it is 4d's refusal -- the
// rehearsal saying it will not type something -- which happens to be drawn
// in the same red. A band that took the secret primitive would be claiming a
// meaning this card does not have, and the primitive's own doc says so.

/// **Everything the rehearsal surface draws, as data.**
///
/// A value and not a `&Rehearsal`, so [`draw`] can be rendered from
/// `examples/ui_preview.rs` -- which has no rehearsal, no window and no sender
/// -- against a fixture, and what that PNG shows is what the app shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RehearsalView {
    /// The line across the top of the card: 4d's `Rehearsal finished · 2.1 s`,
    /// or [`WAITING_NOTE`] while it is still running.
    pub headline: String,
    /// Whether the run is over -- the check mark, and the glyph transcript in
    /// place of the live typing panel.
    pub finished: bool,
    /// The acts the sender was handed, for 4d's lower list.
    pub sent: Vec<Arrival>,
    /// A refusal to report, drawn as the design's red band. `None` is the
    /// ordinary case.
    pub failure: Option<String>,
}

/// **The arrived transcript, with the two invisible keys in the design's
/// blue.**
///
/// 4d draws the Tab and Enter marks in `#7fa4ef` and everything else in
/// near-white, which is not decoration: the whole question a rehearsal answers
/// is whether those two keys arrived, and a mark the same colour as the text
/// around it is a mark the eye does not find.
///
/// A [`egui::text::LayoutJob`] because `RichText` colours a whole string, and
/// the glyphs are interleaved with the samples. Runs are batched rather than
/// appended per character, so the job holds one section per colour change.
///
/// The characters themselves come from [`arrived_panel`], which is
/// where the decision to draw them at all lives and where it is tested.
pub fn arrived_job(arrived: &str, font: egui::FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let drawn = arrived_panel(arrived);
    let is_key = |c: char| c == ARRIVED_TAB || c == ARRIVED_ENTER;
    let mut run = String::new();
    let mut run_is_key = false;
    let flush = |job: &mut egui::text::LayoutJob, run: &mut String, key: bool| {
        if run.is_empty() {
            return;
        }
        job.append(
            run,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: if key { PANEL_KEY } else { PANEL_TEXT },
                ..Default::default()
            },
        );
        run.clear();
    };
    for ch in drawn.chars() {
        if is_key(ch) != run_is_key {
            flush(&mut job, &mut run, run_is_key);
            run_is_key = is_key(ch);
        }
        run.push(ch);
    }
    flush(&mut job, &mut run, run_is_key);
    job
}

/// One act, as the two strings the design's label/value rows are made of.
///
/// A function rather than four lines inside [`draw`], because a sentence
/// composed inside a frame closure is a sentence no test can read back -- the
/// shape this crate keeps getting caught by.
pub fn act_row(act: &Arrival) -> (String, String) {
    match act {
        Arrival::Typed(text) => (crate::i18n::t("scratch.typed").to_string(), text.clone()),
        Arrival::Pressed(key) => (crate::i18n::t("scratch.pressed").to_string(), key.clone()),
        Arrival::Paused(d) => (crate::i18n::t("scratch.paused").to_string(), elapsed_label(*d)),
    }
}

/// The heading over the list of acts the sender was handed, in the same tracked
/// uppercase mono 4d gives [`arrived_heading()`].
pub fn sent_heading() -> &'static str {
    crate::i18n::t("scratch.sent_heading")
}

/// The width of the label column in the acts list, from 4d's own rows.
const ACT_LABEL_WIDTH: f32 = 104.0;

/// **Design 4d, drawn.** Answers `true` on the frame the user asks to close.
///
/// `arrived` is the text of the dark panel, and while the run is live that
/// panel is a real focused text field -- it is what `SendInput` types into.
/// The two jobs are the same widget on purpose: the box the user watches and
/// the box the keys land in cannot be allowed to differ.
pub fn draw(ui: &mut egui::Ui, view: &RehearsalView, arrived: &mut String) -> bool {
    use crate::kit::tokens;
    theme::paint_window_background(ui);
    let p = tokens::palette(ui.ctx());
    // The v2 dialog's own frame (spec B 2): a white card on the window, 20
    // radius, 24 of padding, the title in 20/800 and the one primary button at
    // the foot.
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::same(22))
        .show(ui, |ui| card(ui, view, arrived, Some(crate::i18n::t("scratch.caption"))))
        .inner
}

/// What the window and the Mac's dialog both show. `caption` says quietly what
/// the place is. True once Close was pressed.
pub fn card(ui: &mut egui::Ui, view: &RehearsalView, arrived: &mut String, caption: Option<&str>) -> bool {
    use crate::kit::tokens::{self, Role};
    let p = tokens::palette(ui.ctx());
    let mut close = false;
    ui.set_width(ui.available_width());
    ui.spacing_mut().item_spacing.y = 0.0;

    // ---- the header ------------------------------------------------
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        check_mark(ui, view.finished);
        ui.add(
            egui::Label::new(tokens::job(
                Role { size: 20.0, face: theme::EXTRABOLD, tracking_em: -0.01 },
                &view.headline,
                p.ink,
            ))
            .truncate(),
        );
    });
    ui.add_space(16.0);

    // ---- WHAT ARRIVED, on a dark panel ------------------------------
    egui::Frame::new()
        .fill(PANEL_INK)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(tokens::job(tokens::SECTION, arrived_heading(), PANEL_HEADING));
            let font = egui::FontId::new(14.0, egui::FontFamily::Monospace);
            if view.finished {
                // The invisible keys, drawn, in the design's blue.
                ui.label(arrived_job(arrived, font));
            } else {
                // **The typing target.** `lock_focus(true)` is what
                // makes a `{TAB}` in the sequence land as a tab
                // character rather than moving egui's focus off this
                // widget -- the same job `ES_WANTRETURN` did for the
                // Win32 edit control this replaces, and without it the
                // one thing a rehearsal is opened to check is the one
                // thing it could not show.
                let field = egui::TextEdit::multiline(arrived)
                    .frame(egui::Frame::new())
                    .desired_width(f32::INFINITY)
                    .desired_rows(4)
                    .lock_focus(true)
                    .font(font)
                    .text_color(PANEL_TEXT);
                let response = ui.add(field);
                // `SendInput` goes to the FOCUSED control of the
                // foreground window. Asked for on every frame it is not
                // held rather than once: a window that has just been
                // raised does not necessarily have egui focus on the
                // frame it was raised on.
                if !response.has_focus() {
                    response.request_focus();
                }
            }
        });
    ui.add_space(18.0);

    // ---- WHAT WAS SENT ---------------------------------------------
    ui.label(tokens::job(tokens::SECTION, sent_heading(), p.text_ghost));
    ui.add_space(8.0);
    for (at, act) in view.sent.iter().enumerate() {
        let (label, value) = act_row(act);
        if at > 0 {
            crate::kit::card::row_rule(ui);
        }
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            ui.allocate_ui_with_layout(
                egui::vec2(ACT_LABEL_WIDTH, 30.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(tokens::job(tokens::SUBTITLE, &label, p.text_faint));
                },
            );
            ui.label(tokens::job(Role { size: 14.0, face: theme::SEMIBOLD, tracking_em: 0.0 }, &value, p.ink));
        });
    }
    if let Some(failure) = &view.failure {
        ui.add_space(10.0);
        failure_band(ui, failure);
    }

    // ---- the foot ---------------------------------------------------
    ui.add_space(14.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        close |= crate::kit::controls::button(ui, crate::kit::controls::ButtonKind::Primary, crate::kit::controls::ROW, crate::i18n::t("scratch.close"), None).clicked();
        // What the window is, quietly, where the pill used to crowd
        // the headline.
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if let Some(caption) = caption {
                ui.label(tokens::job(tokens::SUBTITLE, caption, p.text_ghost));
            }
        });
    });
    close
}

/// 4d's check mark, stroked rather than set as a glyph for the reason
/// [`theme::close_glyph`] gives about U+2715: neither the bundled Archivo faces
/// nor egui's fallback stack can be relied on for it, and two strokes are
/// sharper at this size than any glyph would be.
///
/// Reserves its space whether or not it is drawn, so the headline does not
/// shift sideways the moment a rehearsal finishes.
fn check_mark(ui: &mut egui::Ui, drawn: bool) {
    let p = crate::kit::tokens::palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(36.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 18.0, if drawn { p.done_wash } else { p.blue_wash });
    if !drawn {
        return;
    }
    let stroke = Stroke::new(2.4, p.done_mark);
    let c = rect.center();
    ui.painter().line_segment(
        [egui::pos2(c.x - 6.5, c.y + 0.5), egui::pos2(c.x - 2.0, c.y + 5.0)],
        stroke,
    );
    ui.painter().line_segment(
        [egui::pos2(c.x - 2.0, c.y + 5.0), egui::pos2(c.x + 7.0, c.y - 5.0)],
        stroke,
    );
}

/// The band a refusal is reported in.
fn failure_band(ui: &mut egui::Ui, failure: &str) {
    let p = crate::kit::tokens::palette(ui.ctx());
    egui::Frame::new()
        .fill(p.danger_wash)
        .stroke(Stroke::new(1.0, p.danger_edge))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(failure).size(14.0).color(p.error));
        });
}
