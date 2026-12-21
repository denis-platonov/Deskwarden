//! The Breaches group's scan: the button that checks every password in the
//! vault once, how far a running one has got, and what earlier ones counted.
//!
//! It draws and answers a click. **It starts nothing**: the app begins the
//! scan, with its own vault and its own history file, and only when this says
//! the button was pressed.

use eframe::egui::Ui;

use super::rows::*;
use crate::breach_scan::ScanStage;
use crate::kit::tokens::{self, palette};
use crate::scan_history::ScanHistory;

/// The scan card's own heading.
///
/// It keeps a title where the Updates flow card dropped one, and what
/// separates them is not the number of headings on the page -- both pages put
/// their name in the nav row and again over the content ([`Section::label`] is
/// both). It is that this title says something neither of those two say. "New
/// releases" was a third spelling of "Updates"; "Scan the whole vault" names
/// an action the word "Breaches" does not contain, over a card whose sibling
/// on the same page is the automatic-checking pill.
///
/// An imperative rather than a noun phrase because it stays true while a scan
/// is running.
pub fn scan_section_label() -> &'static str {
    crate::i18n::t("prefs.scan_section_label")
}
pub fn scan_button_text() -> &'static str {
    crate::i18n::t("prefs.scan_button")
}
pub fn scan_running_button() -> &'static str {
    crate::i18n::t("prefs.scan_running_button")
}
/// **Says what a scan costs before it is started**, in requests and in what
/// leaves the machine, because the button beside it is the one control in
/// this app that makes hundreds of outbound calls from a single click.
pub fn scan_idle_sub() -> &'static str {
    crate::i18n::t("prefs.scan_idle_sub")
}
/// The tip behind the row's `?` dot.
pub fn scan_idle_tip() -> &'static str {
    crate::i18n::t("prefs.scan_idle_tip")
}
/// The empty state of the history list. A result, not a blank panel: see
/// `password_health`'s summary for the same argument.
pub fn scan_no_history() -> &'static str {
    crate::i18n::t("prefs.scan_no_history")
}
pub fn scan_history_label() -> &'static str {
    crate::i18n::t("prefs.scan_history_label")
}
/// What the page says when the vault has nothing to check. Its own wording,
/// not "0 found": those are different results.
pub fn scan_nothing_description() -> &'static str {
    crate::i18n::t("prefs.scan_nothing_description")
}
/// The state no shipped build reaches -- rendered honestly rather than as a
/// button that does nothing.
pub fn scan_unavailable_description() -> &'static str {
    crate::i18n::t("prefs.scan_unavailable_description")
}

/// Draws the button's card and the history under it. True when the button was
/// pressed. `idle_tip` is [`scan_idle_tip`], in the words of this computer.
pub fn draw(ui: &mut Ui, stage: &ScanStage, history: &ScanHistory, idle_tip: &str) -> bool {
    let mut clicked = false;
    card(ui, |ui| {
        let (description, tip) = match stage {
            ScanStage::Idle => (scan_idle_sub().to_string(), idle_tip),
            ScanStage::Running { done, total, found, failed } => {
                (crate::breach_scan::progress_wording(*done, *total, *found, *failed), "")
            }
            // **The outcome, in `breach_scan`'s own words**, so the sentence
            // on this page and the numbers in `scan_history.json` cannot
            // disagree about what just happened -- and so the failure count
            // is the last thing said, here as everywhere.
            ScanStage::Finished(record) => (crate::breach_scan::outcome_wording(record), ""),
            ScanStage::NothingToScan => (scan_nothing_description().to_string(), ""),
            ScanStage::Unavailable => (scan_unavailable_description().to_string(), ""),
        };
        // A running scan still draws a button -- disabled, and labelled with
        // what is happening -- rather than drawing nothing: a control that
        // vanishes mid-action reflows the card under the cursor. Driven by the
        // STAGE, not by `is_busy`: the screenshot example parks a panel in
        // `Running` with no channel behind it.
        let running = matches!(stage, ScanStage::Running { .. });
        let label = if running { scan_running_button() } else { scan_button_text() };
        let width = outline_button_width(ui, label);
        control_row_tip(ui, scan_section_label(), &description, tip, false, width, |ui| {
            clicked = scan_button(ui, label, !running);
        });
        if let ScanStage::Running { done, total, .. } = stage {
            row_separator(ui);
            // The same bar the update card's download uses, so "something is
            // in flight and this is how far it has got" looks the same in
            // both places. The total is always known here -- it is the number
            // of distinct passwords the plan counted before anything was
            // spawned -- which is the honest half of `progress_bar`'s
            // `Option`.
            //
            // The bar alone: the sentence above it already says "Checked 61
            // of 128", in passwords, and `progress_bar`'s own caption counts
            // BYTES.
            let fraction = if *total == 0 { 0.0 } else { *done as f32 / *total as f32 };
            card_row(ui, |ui| progress_track(ui, fraction.clamp(0.0, 1.0)));
        }
        row_separator(ui);
        card_row(ui, |ui| {
            sub_note(ui, crate::breach_scan::scan_consent_note());
        });
    });

    group_title(ui, scan_history_label());
    card(ui, |ui| {
        if history.entries.is_empty() {
            card_row(ui, |ui| {
                sub_note(ui, scan_no_history());
            });
            return;
        }
        for (index, record) in history.entries.iter().enumerate() {
            if index > 0 {
                row_separator(ui);
            }
            card_row(ui, |ui| {
                ui.spacing_mut().item_spacing.y = ROW_TEXT_GAP;
                ui.label(tokens::job(ROW_TITLE, &scan_history_when(record), palette(ui.ctx()).ink));
                // A run with a failure in it is not an ordinary result and is
                // not painted like one: the error ink is what this app uses
                // for "something is wrong"; a complete run is ordinary sub ink.
                let outcome = crate::breach_scan::outcome_wording(record);
                if record.is_complete() {
                    sub_note(ui, &outcome);
                } else {
                    error_note(ui, &outcome);
                }
            });
        }
    });
    clicked
}

/// When a recorded scan finished, in the user's **own** timezone.
///
/// The stored instant is UTC and the label never says so; see
/// [`crate::local_time`]. The offset is resolved for that instant rather than
/// once for the process, so an entry from the far side of a daylight-saving
/// change still reads as the time the user's clock showed.
pub fn scan_history_when(record: &crate::scan_history::ScanRecord) -> String {
    crate::i18n::day_time(crate::local_time::local_parts(
        record.finished_at_unix_millis,
        &crate::local_time::SystemZone,
    ))
}

/// The scan button: [`update_button`]'s box, wide enough for its own label.
fn scan_button(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    outline_button(ui, label, enabled)
}
