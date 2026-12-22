//! Sharing with people on the Mac.
//!
//! The cards, the dialogs and every rule about them are `deskwarden-ui`'s
//! `share_ui`, and the work is the core's sharing engine. On Windows a daemon
//! holds that engine and the window asks it over a socket; here the session's
//! worker holds it, so [`carry_out`] is what the daemon's routes are there and
//! [`People`] is what the window keeps between frames.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::words::t;
use deskwarden_core::rest::backend::RestBackend;
use deskwarden_core::rest::eff_wordlist::{eff_wordlist_paths, EFF_WORDLIST_FILE};
use deskwarden_core::rest::organizations::normalise_email;
use deskwarden_core::rest::sharing::{PersonState, SharingError, SharingSetup, Trigger};
use deskwarden_core::send_model::{SendClock, SystemClock};
use deskwarden_core::sent_history::{SentHistory, SentKind, SENT_HISTORY_FILE_NAME};
use deskwarden_core::sharing_state::SHARING_STATE_FILE_NAME;
use deskwarden_core::vault_backend::VaultBackend;
use deskwarden_core::vault_bridge::{reprompt_protected, Folder, VaultError, VaultItem};
use deskwarden_core::vault_cache::VaultSnapshot;
use deskwarden_ui::local_time::SystemZone;
use deskwarden_ui::vault_window::detail::DetailAction;
use deskwarden_ui::vault_window::record_ui::{self, ForgetAnswer};
use deskwarden_ui::vault_window::share_ui::{
    self, DaemonForget, OrgAnswer, PeopleAsk, PeopleRows, PersonLine, ReceivedShareRow, ShareDialog,
    ShareDialogAction, ShareRow, SharingCall, SharingPane, SharingReport,
};
use eframe::egui;
use zeroize::Zeroizing;

use crate::language::on_mac;

/// Where the engine keeps its files: beside `store`, the file the server and
/// email are remembered in. Without one it keeps none.
pub fn setup(store: Option<&Path>) -> SharingSetup {
    // In the bundle the words are a resource, and on Linux they are in `share`;
    // what is not code has no place beside the program there.
    let folder = if crate::ON_LINUX { "share/deskwarden" } else { "Resources" };
    let resource = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join(folder).join(EFF_WORDLIST_FILE)));
    SharingSetup {
        state_path: store.map(|p| p.with_file_name(SHARING_STATE_FILE_NAME)),
        sent_path: store.map(|p| p.with_file_name(SENT_HISTORY_FILE_NAME)),
        eff_wordlist: resource.into_iter().chain(eff_wordlist_paths()).collect(),
        ..SharingSetup::none()
    }
}

/// One thing for the worker to do about sharing.
pub struct PeopleStep {
    pub call: SharingCall,
    /// Sends to revoke first: forgetting someone takes back their links too.
    pub revoke: Vec<String>,
}

/// Does `step`, and answers what came of it, with the vault after it where
/// it changed.
///
/// # Errors
///
/// Only that the vault could not be read. What the engine refuses is in the
/// report, as the sentence to show.
pub fn carry_out(backend: &RestBackend, step: PeopleStep) -> Result<(SharingReport, Option<VaultSnapshot>), VaultError> {
    let engine = backend.sharing_engine();
    let mut changed = false;
    let report = match step.call {
        SharingCall::View => {
            match engine.refresh(Trigger::WholeRead) {
                Ok(pass) => changed = !pass.outcome.is_empty(),
                Err(e) => {
                    log::info!("the sharing pass did not complete: {e}");
                    // Never read yet: there is nothing to show, so ask again later.
                    if engine.view(&[]).reason.is_some() {
                        return Ok((SharingReport::View(Err(sentence(&e))), None));
                    }
                }
            }
            let vault = backend.list_vault()?;
            let view = engine.view(&vault.items);
            return Ok((SharingReport::View(Ok(view)), changed.then_some(vault)));
        }
        SharingCall::Share { item_id, item_name, email, org } => {
            let shared = match &org {
                OrgAnswer::Ask => engine.share(&item_id, &email),
                OrgAnswer::Adopt(organization) => engine.adopt(organization).and_then(|()| engine.share(&item_id, &email)),
                OrgAnswer::New => engine.share_in_a_new_org(&item_id, &email),
            };
            match shared {
                Ok(outcome) => {
                    changed = true;
                    SharingReport::Shared { email, item_name, result: Ok(outcome.result) }
                }
                Err(SharingError::NeedsAdoption(question)) => SharingReport::AdoptionAsked { email, item_name, question },
                Err(e) => SharingReport::Shared { email, item_name, result: Err(sentence(&e)) },
            }
        }
        SharingCall::Stop { item_id, email } => {
            let result = engine.stop(&item_id, &email).map(|outcome| outcome.moved_to).map_err(|e| sentence(&e));
            changed = result.is_ok();
            SharingReport::Stopped { email, result }
        }
        SharingCall::Forget(email) => {
            for id in &step.revoke {
                if let Err(e) = backend.revoke_send(id) {
                    return Ok((SharingReport::Forgot(Err(on_mac(&e.user_message()))), None));
                }
            }
            let items = backend.list_vault()?.items;
            SharingReport::Forgot(match engine.forget(&email, &items) {
                Ok(outcome) => {
                    // What it did stop is stopped even when it did not finish.
                    changed = !outcome.changed.is_empty();
                    outcome.failed.map_or(Ok(outcome.stopped), |e| Err(sentence(&e)))
                }
                Err(e) => Err(sentence(&e)),
            })
        }
        SharingCall::Reinvite(email) => {
            let result = engine.reinvite(&email).map(drop).map_err(|e| sentence(&e));
            SharingReport::Reinvited { email, result }
        }
        SharingCall::Confirm { email, key_sha256 } => {
            let result = engine.confirm_anyway(&email, &key_sha256).map_err(|e| sentence(&e));
            SharingReport::Confirmed { email, result }
        }
        SharingCall::Fingerprint(email) => {
            let result = engine.fingerprint(&email).map_err(|e| sentence(&e));
            SharingReport::Fingerprint { email, result }
        }
        SharingCall::InviteCode { email, password } => {
            SharingReport::InviteCode(engine.mint_invite_code(&email, password.as_bytes()).map_err(|e| sentence(&e)))
        }
        SharingCall::AcceptLink(link) => SharingReport::LinkAccepted(engine.accept_link(&link).map_err(|e| sentence(&e))),
        SharingCall::Leave { organization_id, from } => {
            let items = backend.list_vault()?.items;
            let result = engine.leave(&organization_id, &items).map(drop).map_err(|e| sentence(&e));
            changed = result.is_ok();
            SharingReport::Left { from, result }
        }
    };
    // The write stands whether or not the vault can be read after it: the
    // next sync brings it up to date.
    let vault = changed.then(|| backend.list_vault().inspect_err(|e| log::warn!("the vault was not read after sharing: {e:?}")).ok());
    Ok((report, vault.flatten()))
}

/// What the engine refused, in words. It can name a decrypted record, so it
/// is shown and never logged.
fn sentence(error: &SharingError) -> String {
    match error {
        SharingError::Refused(words) => on_mac(words),
        SharingError::Unavailable(_) => on_mac(share_ui::sharing_unavailable()),
        SharingError::NeedsAdoption(question) => question.sentence(),
        SharingError::Vault(VaultError::Unauthorized) => t("mac.signed_out").into(),
        SharingError::Vault(VaultError::Unreachable(_)) => t("mac.server_unreachable").into(),
        SharingError::Vault(_) => t("mac.server_unclear").into(),
    }
}

/// A press that lets someone back in, to everything shared with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersonStep {
    ShareAnyway(String),
    Reinvite(String),
}

impl PersonStep {
    /// What the button that asked for it says.
    pub fn label(&self) -> &'static str {
        match self {
            Self::ShareAnyway(_) => t("share.share_anyway_label"),
            Self::Reinvite(_) => share_ui::reinvite_label(),
        }
    }
}

/// Someone being forgotten.
struct Forgetting {
    email: String,
    /// What is shared with them, to be named in the question.
    names: Vec<String>,
    /// Their links that still work.
    sends: Vec<String>,
    from_dialog: bool,
}

/// What a frame of [`People::draw`] asks of the window.
#[derive(Default)]
pub struct PeopleWants {
    /// Copy this, called that.
    pub copy: Option<(String, Zeroizing<String>)>,
    /// Links were revoked: read the Sends again.
    pub read_sends: bool,
}

/// Everything about sharing the vault screen holds.
pub struct People {
    pub pane: SharingPane,
    /// For the worker, in order.
    out: Vec<PeopleStep>,
    tell: Sender<SharingReport>,
    told: Receiver<SharingReport>,
    now: f64,
    /// Leaving this organisation, whose sharer is called this, was asked
    /// about from this record.
    leaving: Option<(String, String, String)>,
    /// The question before someone is forgotten.
    asking: Option<Forgetting>,
    /// Who is being forgotten, until the server has answered.
    forgetting: Option<Forgetting>,
}

impl Default for People {
    fn default() -> Self {
        let (tell, told) = channel();
        Self {
            pane: SharingPane::default(),
            out: Vec::new(),
            tell,
            told,
            now: 0.0,
            leaving: None,
            asking: None,
            forgetting: None,
        }
    }
}

impl People {
    /// What the worker is to do now.
    pub fn take_steps(&mut self) -> Vec<PeopleStep> {
        std::mem::take(&mut self.out)
    }

    /// A question or a dialog is up, and has the keyboard.
    pub fn is_asking(&self) -> bool {
        self.pane.dialog.is_some() || self.pane.join_asking.is_some() || self.leaving.is_some() || self.asking.is_some()
    }

    /// The worker's answer. A record that came home did so under a new id:
    /// the old one and the new.
    pub fn hear(&mut self, report: SharingReport) -> Option<(String, String)> {
        let _ = self.tell.send(report);
        share_ui::drain(&self.told, &mut self.pane, self.now);
        self.pane.take_moved_home()
    }

    fn send(&mut self, call: SharingCall) -> bool {
        let started = share_ui::begin(&mut self.pane, true, &call);
        if started {
            self.out.push(PeopleStep { call, revoke: Vec::new() });
        }
        started
    }

    fn send_on(&mut self, record: &str, call: SharingCall) {
        if share_ui::begin_on(&mut self.pane, record, true, &call) {
            self.out.push(PeopleStep { call, revoke: Vec::new() });
        }
    }

    /// The people on `item`'s card.
    pub fn lines(&self, item: &VaultItem, history: &SentHistory) -> Vec<PersonLine> {
        share_ui::person_lines(self.pane.view.as_ref(), &item.id, history, SystemClock.now_unix_millis(), &SystemZone)
    }

    /// A press on `item`'s SHARING card. Answers a step that first needs the
    /// master password.
    pub fn press(&mut self, action: DetailAction, item: &VaultItem, items: &[VaultItem]) -> Option<PersonStep> {
        match action {
            DetailAction::ShareRecord => self.pane.dialog = Some(ShareDialog::opening(&item.id, &item.name)),
            DetailAction::StopSharing(email) => self.pane.stop_confirming = Some((item.id.clone(), email)),
            DetailAction::CancelStopSharing => self.pane.stop_confirming = None,
            DetailAction::ConfirmStopSharing(email) => {
                self.send(SharingCall::Stop { item_id: item.id.clone(), email });
            }
            DetailAction::ShowFingerprint(email) => {
                self.send(SharingCall::Fingerprint(email));
            }
            DetailAction::HideFingerprint => self.pane.hide_fingerprint(),
            DetailAction::Reinvite(email) => return self.step(PersonStep::Reinvite(email), item, items),
            DetailAction::ShareAnyway(email) => return self.step(PersonStep::ShareAnyway(email), item, items),
            DetailAction::StopReceiving(org) => {
                let view = self.pane.view.as_ref();
                let from = view.and_then(|v| v.received_from(&item.id).map(|from| share_ui::named_sharer(from, v.received_verified(&item.id))));
                self.leaving = Some((org, from.unwrap_or_default(), item.id.clone()));
            }
            _ => {}
        }
        None
    }

    /// Lets the person back in, unless something shared with them asks for
    /// the master password: then `step` comes back, to be given to
    /// [`Self::go`] once it was right. `item` asked for it itself to be open,
    /// if it is one of those.
    fn step(&mut self, step: PersonStep, item: &VaultItem, items: &[VaultItem]) -> Option<PersonStep> {
        let view = self.pane.view.as_ref();
        let (email, lets_in) = match &step {
            PersonStep::ShareAnyway(email) => (email, true),
            // Someone still invited gets nothing they were not given already.
            PersonStep::Reinvite(email) => {
                (email, view.and_then(|v| v.person(&normalise_email(email))).is_some_and(|p| p.state == PersonState::Gone))
            }
        };
        if lets_in && !reprompt_protected(item) && share_ui::shares_a_protected_record(view, email, items) {
            return Some(step);
        }
        self.go(&item.id, step);
        None
    }

    /// Does `step`, asked on the record with id `record`.
    pub fn go(&mut self, record: &str, step: PersonStep) {
        let call = match step {
            PersonStep::Reinvite(email) => Some(SharingCall::Reinvite(email)),
            PersonStep::ShareAnyway(email) => self.pane.share_anyway(&email),
        };
        match call {
            Some(call) => self.send_on(record, call),
            None => self.pane.say(share_ui::check_fingerprint_first().to_string(), None),
        }
    }

    /// Forgets `email`: at once when nothing is shared with them, and after a
    /// question otherwise. True when it was done.
    pub fn forget(&mut self, email: &str, listed: Option<&[String]>, items: &[VaultItem], history: &SentHistory, from_dialog: bool) -> bool {
        let view = self.pane.view.as_ref();
        let (sends, mut names): (Vec<String>, Vec<String>) = history
            .entries
            .iter()
            .filter(|e| e.kind == SentKind::Send && e.recipient.trim().eq_ignore_ascii_case(email.trim()))
            .filter(|e| listed.is_none_or(|ids| ids.contains(&e.send_id)))
            .map(|e| (e.send_id.clone(), e.name.clone()))
            .unzip();
        names.extend(share_ui::records_shared_with(view, email, items));
        if names.is_empty() && view.is_some_and(|v| v.person(&normalise_email(email)).is_none()) {
            return true;
        }
        self.asking = Some(Forgetting { email: email.to_string(), names, sends, from_dialog });
        false
    }

    /// Takes in the time, asks for what is shared when that is due, and says
    /// whom to forget once the server has.
    pub fn keep_up(&mut self, now: f64) -> Option<(String, bool)> {
        self.now = now;
        share_ui::drain(&self.told, &mut self.pane, now);
        if self.pane.wants_view(now) {
            self.send(SharingCall::View);
        }
        let who = self.forgetting.as_ref()?;
        match self.pane.daemon_forget(&who.email) {
            DaemonForget::Waiting => None,
            DaemonForget::Stopped => {
                self.pane.end_forget();
                self.forgetting.take().map(|who| (who.email, !who.sends.is_empty()))
            }
            DaemonForget::Failed | DaemonForget::NotAsked => {
                self.pane.end_forget();
                self.forgetting = None;
                None
            }
        }
    }

    /// The dialogs and questions, over everything else. The second answer is
    /// someone to forget, from the dialog's suggestions.
    pub fn draw(&mut self, ctx: &egui::Context, items: &[VaultItem], folders: &[Folder], history: &SentHistory) -> (PeopleWants, Option<String>) {
        let mut asked = PeopleWants::default();
        let mut forget = None;
        if let Some(mut dialog) = self.pane.dialog.take() {
            let item = items.iter().find(|i| i.id == dialog.item_id);
            let folder = item.and_then(|i| i.folder_id.as_ref()).and_then(|id| folders.iter().find(|f| f.id == *id));
            let folder = folder.map(|f| f.name.as_str());
            let answer = share_ui::draw_share_modal(ctx, &mut dialog, item, folder, history, self.pane.view.as_ref());
            let out = &mut self.out;
            let mut send = |pane: &mut SharingPane, call: SharingCall| {
                let started = share_ui::begin(pane, true, &call);
                if started {
                    out.push(PeopleStep { call, revoke: Vec::new() });
                }
                started
            };
            match share_ui::answer_dialog_with(&mut self.pane, dialog, answer, &mut send) {
                ShareDialogAction::Forget(email) => forget = Some(email),
                ShareDialogAction::CopyCode => {
                    let code = self.pane.dialog.as_ref().and_then(|d| d.invite_code.as_ref());
                    asked.copy = code.map(|code| {
                        (share_ui::invite_code_label().to_string(), Zeroizing::new(share_ui::invite_text(code).to_string()))
                    });
                }
                _ => {}
            }
        }
        self.draw_forgetting(ctx);
        if let Some((org, from, record)) = self.leaving.clone() {
            if let Some(yes) = share_ui::draw_leave_confirm(ctx, &from) {
                self.leaving = None;
                if yes {
                    self.send_on(&record, SharingCall::Leave { organization_id: org, from });
                }
            }
        }
        if let Some(title) = self.pane.join_asking.clone() {
            if let Some(yes) = share_ui::draw_join_confirm(ctx, &title) {
                self.pane.join_asking = None;
                if yes {
                    // The box keeps the link until the server took it.
                    let link = self.pane.paste.clone();
                    self.send(SharingCall::AcceptLink(link));
                }
            }
        }
        (asked, forget)
    }

    fn draw_forgetting(&mut self, ctx: &egui::Context) {
        let Some(who) = &self.asking else { return };
        // Nothing to name, but someone the server may still know: no question.
        let answer = if who.names.is_empty() {
            Some(ForgetAnswer::DeleteShares)
        } else {
            record_ui::draw_forget_confirm(ctx, &who.email, &who.names)
        };
        let Some(answer) = answer else { return };
        let Some(who) = self.asking.take().filter(|_| answer == ForgetAnswer::DeleteShares) else { return };
        let call = SharingCall::Forget(who.email.clone());
        if share_ui::begin(&mut self.pane, true, &call) {
            self.pane.begin_forget(&who.email, who.from_dialog);
            self.out.push(PeopleStep { call, revoke: who.sends.clone() });
            self.forgetting = Some(who);
        } else if who.from_dialog {
            share_ui::say_refusal_in_dialog(&mut self.pane);
        }
    }

    /// What is shared with other people, for the Shared page.
    pub fn shared(&self, items: &[VaultItem], trash: &[VaultItem], history: &SentHistory) -> Vec<ShareRow> {
        share_ui::share_rows(self.pane.view.as_ref(), &[items, trash], history, &SystemZone)
    }

    /// What other people share with this account.
    pub fn received(&self, items: &[VaultItem]) -> Vec<ReceivedShareRow> {
        share_ui::received_share_rows(self.pane.view.as_ref(), items)
    }

    /// Someone's records are on their way, once they have finished.
    pub fn is_waiting(&self) -> bool {
        self.pane.view.as_ref().is_some_and(|v| !v.waiting.is_empty())
    }

    /// Lends `draw` the rows about people, and does what was pressed on them.
    /// `about` is the record whose share is on screen.
    pub fn with_rows<T>(
        &mut self,
        shares: &[ShareRow],
        received: &[ReceivedShareRow],
        about: Option<&str>,
        draw: impl FnOnce(&mut PeopleRows<'_>) -> T,
    ) -> T {
        share_ui::route_stray_notice(&mut self.pane, about.unwrap_or_default(), self.now);
        let waiting = self.pane.view.as_ref().map(|v| v.waiting.clone()).unwrap_or_default();
        let key = |pair: &Option<(String, String)>| pair.as_ref().map(|(id, email)| share_ui::share_key(id, email));
        let mut rows = PeopleRows {
            shares,
            confirming: key(&self.pane.stop_confirming),
            stopping: key(&self.pane.stopping),
            notice: about.and_then(|id| self.pane.notice_for(id)).map(str::to_string),
            asked: None,
            received,
            paste: self.pane.view.as_ref().is_some_and(|v| v.available).then(|| std::mem::take(&mut self.pane.paste)),
            waiting: &waiting,
            busy: self.pane.is_busy(),
        };
        let drawn = draw(&mut rows);
        let (paste, asked) = (rows.paste.take(), rows.asked.take());
        if let Some(text) = paste {
            self.pane.paste = text;
        }
        match asked {
            Some(PeopleAsk::Stop(key)) => self.pane.stop_confirming = share_ui::parse_share_key(&key),
            Some(PeopleAsk::CancelStop) => self.pane.stop_confirming = None,
            Some(PeopleAsk::ConfirmStop(key)) => {
                if let Some((item_id, email)) = share_ui::parse_share_key(&key) {
                    self.send(SharingCall::Stop { item_id, email });
                }
            }
            Some(PeopleAsk::AcceptLink) => share_ui::ask_to_join(&mut self.pane),
            None => {}
        }
        drawn
    }
}
