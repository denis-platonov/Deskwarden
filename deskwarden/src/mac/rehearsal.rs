//! Trying out what an item types, with made-up words, in a dialog of this
//! app's own window.
//!
//! The samples and the card are `deskwarden-ui`'s `rehearsal`, as on Windows.
//! The keys go the way a real fill's do. The words land in the dialog's box and
//! nowhere else: the typing starts once that box has the keyboard, and stops
//! before its next step once the dialog is closed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use deskwarden_core::key_plan::Plan;
use deskwarden_ui::kit::modal::{Dialog, ModalOutcome};
use deskwarden_ui::vault_window::rehearsal::{self, Arrival, RehearsalView};
use eframe::egui;

use crate::fill::Filler;

/// The dialog's id; its scrim is in `item_list::MODAL_SCRIM_AREAS`.
const ID: &str = "mac-try-out";

/// How long the box still listens once the typing says it is over.
const LAST_KEYS: Duration = Duration::from_secs(5);

enum Stage {
    /// Until the box has the keyboard: the passes it was drawn in so far.
    Waiting(Option<Plan>, u8),
    Typing { since: Instant, ended: Receiver<Result<(), String>> },
    /// Typed in this long; the last letters may still be on their way.
    Landing(Duration, Instant),
    Over(Duration),
}

pub struct TryOut {
    stage: Stage,
    sent: Vec<Arrival>,
    /// What landed in the box. Only ever samples.
    pub arrived: String,
    pub failure: Option<String>,
    /// Read by the typing before every step.
    open: Arc<AtomicBool>,
}

impl Drop for TryOut {
    /// Locking and leaving the page close it too.
    fn drop(&mut self) {
        self.open.store(false, Ordering::SeqCst);
    }
}

impl TryOut {
    /// Of `sequence`, or why it cannot be typed.
    pub fn of(sequence: &str) -> Result<Self, String> {
        let plan = rehearsal::sample_plan(sequence).and_then(|plan| rehearsal::rehearsal_plan(&plan));
        let plan = plan.map_err(|refusal| refusal.message())?;
        let sent = rehearsal::transcript(&plan);
        Ok(Self { stage: Stage::Waiting(Some(plan), 0), sent, arrived: String::new(), failure: None, open: Arc::new(AtomicBool::new(true)) })
    }

    pub fn is_over(&self) -> bool {
        matches!(self.stage, Stage::Over(_))
    }

    /// Whether every letter that was sent is in the box.
    fn has_landed(&self) -> bool {
        let letters = |text: &str| text.chars().filter(|c| !c.is_control()).count();
        let sent: usize = self.sent.iter().map(|a| if let Arrival::Typed(text) = a { letters(text) } else { 0 }).sum();
        letters(&self.arrived) >= sent
    }

    /// Draws it, and types. False once it was closed.
    pub fn draw(&mut self, ctx: &egui::Context, filler: &Filler) -> bool {
        self.go_on(ctx, filler);
        let (headline, finished) = match self.stage {
            Stage::Over(elapsed) => (rehearsal::finished_line(elapsed, self.sent.len()), true),
            _ => (rehearsal::waiting_note().to_string(), false),
        };
        let view = RehearsalView { headline, finished, sent: self.sent.clone(), failure: self.failure.clone() };
        // Esc may be one of the keys being tried.
        let dialog = Dialog::new(ID, 500.0).without_close().esc_closes(finished);
        let (outcome, closed) = dialog.show(ctx, |ui| rehearsal::card(ui, &view, &mut self.arrived, None));
        outcome == ModalOutcome::Open && !closed
    }

    fn go_on(&mut self, ctx: &egui::Context, filler: &Filler) {
        let landed = self.has_landed();
        match &mut self.stage {
            Stage::Waiting(plan, drawn) => {
                // The box asks for the keyboard in every pass it lacks it, so
                // whatever holds it after a few of them is the box.
                let ready = *drawn > 2 && ctx.memory(|m| m.focused().is_some()) && !filler.is_typing();
                *drawn = drawn.saturating_add(1);
                if let Some(plan) = plan.take_if(|_| ready) {
                    let since = Instant::now();
                    if let Some(ended) = filler.try_out(plan, self.open.clone()) {
                        self.stage = Stage::Typing { since, ended };
                    }
                }
                ctx.request_repaint();
            }
            Stage::Typing { since, ended } => {
                match ended.try_recv() {
                    Ok(went) => {
                        self.failure = went.err();
                        self.stage = Stage::Landing(since.elapsed(), Instant::now());
                        ctx.request_repaint();
                    }
                    Err(_) => ctx.request_repaint(),
                }
            }
            // The box is gone once it is over, and a letter that comes later is lost.
            Stage::Landing(took, since) => {
                if landed || self.failure.is_some() || since.elapsed() >= LAST_KEYS {
                    self.stage = Stage::Over(*took);
                }
                ctx.request_repaint();
            }
            Stage::Over(_) => {}
        }
    }
}
