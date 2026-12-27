//! Sends on the Mac: the shared Shared page, where the links already sent are
//! listed, copied, extended and revoked, and the shared composer that turns a
//! record into a new one. Both are drawn by `deskwarden-ui`; what is held
//! between frames, and what each press asks of the server, is here.
//!
//! Who each Send went to is kept in the same `sent_history.json` Windows
//! keeps, beside the settings, so the page can say it.

use std::path::{Path, PathBuf};

use deskwarden_core::send_model::{CreatedSend, SendClock, SendError, SendPlan, SendSummary, SystemClock};
use deskwarden_core::sent_history::{self, SentHistory, SentKind, SentRecord};
use deskwarden_core::vault_bridge::{may_edit, Folder, VaultItem};
use deskwarden_ui::local_time::SystemZone;
use deskwarden_ui::vault_window::record_ui::{self, RecordSend, RecordUiAction};
use deskwarden_ui::vault_window::send_ui::{
    self, RecordTiles, SendDeleteView, SendUiAction, SendView,
};
use deskwarden_ui::vault_window::share_ui;
use deskwarden_ui::vault_window::sidebar::SendScope;
use eframe::egui::{self, Ui};
use zeroize::Zeroizing;

use crate::people::People;

/// The Shared page's own state, while it is on screen.
#[derive(Default)]
pub struct SharedScreen {
    /// Shared with me, in place of what this account shares.
    pub received: bool,
    /// The card whose detail is open.
    selected: Option<String>,
    /// The Send whose revoke is being asked about.
    confirming: Option<String>,
    /// The Send a revoke or an extend is on its way for.
    busy: Option<String>,
    extending: bool,
    /// What the last revoke or extend came to, over the cards.
    pub notice: Option<String>,
}

/// Everything about Sends the vault screen holds.
#[derive(Default)]
pub struct SharedSends {
    /// The last list the server gave, or why it gave none. `None` until read.
    pub listed: Option<Result<Vec<SendSummary>, SendError>>,
    /// The Shared page, in the list's and the open item's place.
    pub screen: Option<SharedScreen>,
    /// A record being turned into a Send.
    pub composer: Option<RecordSend>,
    /// Who each Send went to.
    history: SentHistory,
    history_file: Option<PathBuf>,
    /// The record of the Send being made, filed once the server names it.
    pending: Option<SentRecord>,
}

/// What a press asks of the window.
pub enum SharedAsk {
    Read,
    Create(Box<SendPlan>),
    Revoke(String),
    Extend(String),
    CopyLink(Zeroizing<String>),
    /// Leave the page for this record in the vault.
    OpenRecord(String),
    /// Leave the page to change this record's password.
    ChangePassword(String),
}

impl SharedScreen {
    /// What this account shares, or what is shared with it.
    pub fn showing(received: bool) -> Self {
        Self { received, ..Self::default() }
    }
}

impl SharedSends {
    /// Who the Sends went to, as kept in `file`.
    pub fn with_history(file: Option<&Path>) -> Self {
        Self {
            history: file.map(SentHistory::load).unwrap_or_default(),
            history_file: file.map(Path::to_path_buf),
            ..Self::default()
        }
    }

    /// Opens the composer on `item`, if it is this account's to send.
    pub fn compose(&mut self, item: &VaultItem) {
        if may_edit(item) {
            self.composer = Some(RecordSend::opening(&item.id, &item.name));
        }
    }

    /// Nothing is being asked or done on the page that a new list would sweep
    /// away.
    pub fn may_be_read_again(&self) -> bool {
        self.screen.as_ref().is_none_or(|s| s.confirming.is_none() && s.busy.is_none())
    }

    /// The server's answer to a step.
    pub fn listed(&mut self, sends: Result<Vec<SendSummary>, SendError>) {
        self.listed = Some(sends);
        if let Some(screen) = &mut self.screen {
            (screen.busy, screen.confirming, screen.extending) = (None, None, false);
        }
    }

    /// A Send was made: the composer shows its link, and who it went to is
    /// filed under the id the server gave it.
    pub fn created(&mut self, made: &CreatedSend) {
        if let Some(composer) = &mut self.composer {
            composer.waiting = false;
            composer.done = Some(Zeroizing::new(made.access_url.clone()));
        }
        if let Some(mut entry) = self.pending.take() {
            entry.send_id = made.id.clone();
            self.change_history(|h| h.record(entry.clone()));
        }
    }

    /// A Send was revoked: nothing about it is kept.
    pub fn revoked(&mut self, id: &str) {
        self.change_history(|h| h.drop_send(id));
    }

    /// A step was refused. A refused create closes the composer; the words
    /// are the caller's to say.
    pub fn refused(&mut self, create: bool, why: &str) {
        if create {
            self.composer = None;
            self.pending = None;
        }
        if let Some(screen) = &mut self.screen {
            (screen.busy, screen.confirming, screen.extending) = (None, None, false);
            screen.notice = (!create).then(|| why.to_string());
        }
    }

    /// Who was sent or shared what.
    pub fn history(&self) -> &SentHistory {
        &self.history
    }

    /// The sharing engine writes in the same file.
    pub fn read_history_again(&mut self) {
        if let Some(file) = &self.history_file {
            self.history = SentHistory::load(file);
        }
    }

    /// Nothing about this person is kept.
    pub fn forget(&mut self, email: &str) {
        self.change_history(|h| drop(h.forget(email)));
    }

    /// The ids of the Sends the server lists, once it has.
    pub fn ids(&self) -> Option<Vec<String>> {
        match &self.listed {
            Some(Ok(sends)) => Some(sends.iter().map(|s| s.id.clone()).collect()),
            _ => None,
        }
    }

    fn change_history(&mut self, change: impl Fn(&mut SentHistory)) {
        change(&mut self.history);
        if let Some(file) = &self.history_file {
            if let Err(e) = sent_history::update(file, change) {
                log::warn!("who a Send went to could not be saved: {e}");
            }
        }
    }
}

/// The Shared page, filling `ui`: the links and people this account shares
/// with, or what is shared with it.
pub fn draw_page(
    ui: &mut Ui,
    sends: &mut SharedSends,
    people: &mut People,
    items: &[VaultItem],
    trash: &[VaultItem],
) -> Option<SharedAsk> {
    let screen = sends.screen.as_mut()?;
    let state = send_ui::pane_state(sends.listed.as_ref(), &SystemClock, &SystemZone);
    let state = send_ui::with_sent_facts(state, &sends.history);
    let delete = SendDeleteView {
        confirming: screen.confirming.as_deref(),
        in_flight: screen.busy.as_deref(),
        extending: screen.extending,
    };
    let records = RecordTiles { items, icons: None };
    let (shares, received) = (people.shared(items, trash, &sends.history), people.received(items));
    let about = screen.selected.as_deref().and_then(share_ui::parse_share_key).map(|(id, _)| id);
    let about = about.filter(|_| !screen.received);
    let view = if screen.received { SendView::Received(&[]) } else { SendView::Mine(SendScope::All) };
    let (notice, selected) = (screen.notice.as_deref(), &mut screen.selected);
    let verdict = people.with_rows(&shares, &received, about.as_deref(), |rows| {
        send_ui::draw_send_pane(ui, &state, notice, delete, view, selected, records, rows)
    });
    let busy = screen.busy.is_some();
    match verdict.into_action() {
        SendUiAction::None => None,
        SendUiAction::CopyLink(link) => Some(SharedAsk::CopyLink(Zeroizing::new(link))),
        SendUiAction::Refresh => Some(SharedAsk::Read),
        SendUiAction::DismissNotice => {
            screen.notice = None;
            None
        }
        SendUiAction::AskDelete(id) => {
            screen.confirming = Some(id);
            None
        }
        SendUiAction::CancelDelete => {
            screen.confirming = None;
            None
        }
        SendUiAction::ConfirmDelete { id, .. } if !busy => {
            screen.busy = Some(id.clone());
            Some(SharedAsk::Revoke(id))
        }
        SendUiAction::Extend { id, .. } if !busy => {
            (screen.busy, screen.extending) = (Some(id.clone()), true);
            Some(SharedAsk::Extend(id))
        }
        SendUiAction::OpenRecord(id) => Some(SharedAsk::OpenRecord(id)),
        SendUiAction::ChangePassword(id) => Some(SharedAsk::ChangePassword(id)),
        SendUiAction::ConfirmDelete { .. } | SendUiAction::Extend { .. } => None,
    }
}

/// The composer, while it is open, over everything else.
pub fn draw_composer(
    ctx: &egui::Context,
    sends: &mut SharedSends,
    items: &[VaultItem],
    folders: &[Folder],
    advanced: bool,
    people: &mut People,
) -> Option<SharedAsk> {
    let composer = sends.composer.as_mut()?;
    let item = items.iter().find(|i| i.id == composer.item_id);
    let folder = item
        .and_then(|i| i.folder_id.as_ref())
        .and_then(|id| folders.iter().find(|f| f.id == *id))
        .map(|f| f.name.as_str());
    let answer = record_ui::draw_export_modal(
        ctx,
        composer,
        item,
        folder,
        advanced,
        &sends.history,
        composer.waiting,
        &SystemClock,
        &SystemZone,
    );
    // Forgetting someone from the suggestions takes back what they have.
    if let Some(email) = composer.draft.forget.take() {
        if people.forget(&email, sends.ids().as_deref(), items, &sends.history, false) {
            sends.forget(&email);
        }
    }
    let composer = sends.composer.as_mut()?;
    match answer {
        RecordUiAction::SubmitExport if !composer.waiting => {
            // Re-found by id: the vault may have been read again since it opened.
            let Some(item) = items.iter().find(|i| i.id == composer.item_id) else {
                sends.composer = None;
                return None;
            };
            composer.summary = record_ui::done_summary(&composer.draft, advanced);
            let access = std::mem::take(&mut composer.draft.access);
            let seed = item.login.as_ref().and_then(|l| l.totp.as_ref()).map(|t| t.as_str());
            let totp = composer.draft.totp_to_send(seed);
            let sealed = matches!(totp, deskwarden_core::record::TotpToSend::Sealed { .. });
            let pending = SentRecord {
                kind: SentKind::Send,
                sent_at_unix_millis: SystemClock.now_unix_millis(),
                send_id: String::new(),
                recipient: composer.draft.recipient.trim().to_string(),
                item_id: item.id.clone(),
                name: item.name.clone(),
                fields: record_ui::fields_travelling(&composer.draft.selection, item, sealed),
            };
            let record = deskwarden_core::record::record_from(item, &composer.draft.selection, totp, None);
            let plan = record_ui::send_plan_from(&record, access);
            composer.draft.passphrase = Zeroizing::new(String::new());
            composer.waiting = true;
            sends.pending = Some(pending);
            Some(SharedAsk::Create(Box::new(plan)))
        }
        RecordUiAction::Cancel if !composer.waiting => {
            sends.composer = None;
            None
        }
        RecordUiAction::Email => {
            if let Some(letter) = record_ui::letter(composer) {
                crate::pane::open_mail(&letter);
            }
            None
        }
        RecordUiAction::SeeInShared => {
            sends.composer = None;
            sends.screen = Some(SharedScreen::default());
            Some(SharedAsk::Read)
        }
        _ => None,
    }
}
