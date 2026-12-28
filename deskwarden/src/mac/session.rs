//! The worker that talks to the server and holds the keys.
//!
//! The window sends an [`WorkerAsk`] and reads [`WorkerTold`]s back; no request is ever
//! made on the window's thread. Every ask carries an *era*, and the window
//! starts a new era whenever it locks or gives up on a sign-in, so an answer
//! that was already on its way cannot open a vault that has been locked since.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use crate::words::{t, tf};
use deskwarden_core::rest::api::{
    Authenticated, Challenge, Device, LoginOutcome, RestClient, RestError, SecondFactor,
    SecondFactorAnswer,
};
use deskwarden_core::rest::backend::RestBackend;
use deskwarden_core::security_key::{self, Words};
use deskwarden_core::vault_backend::VaultBackend;
use deskwarden_core::vault_bridge::{NewItem, VaultError, VaultItem};
use deskwarden_core::send_model::{CreatedSend, SendError, SendPlan, SendSummary, SystemClock};
use deskwarden_core::vault_cache::VaultSnapshot;
use deskwarden_core::rest::export::ExportProblem;
use deskwarden_core::rest::sharing::SharingSetup;
use deskwarden_ui::vault_window::import_formats::{self, Plan, Report, Sinks};
use deskwarden_ui::vault_window::share_ui::SharingReport;
use zeroize::Zeroizing;

use crate::language::on_mac;
use crate::people::{self, PeopleStep};
use crate::touch::{TouchEnd, TouchId};

/// What the user's device list calls this app, as on Windows.
const DEVICE_NAME: &str = "Deskwarden";

pub enum WorkerAsk {
    /// `keep` leaves a login behind for Touch ID; without it, one left there
    /// before is deleted once this sign-in succeeds.
    SignIn { server: String, email: String, device: String, password: Zeroizing<String>, keep: bool },
    /// Ask for a finger and open the login it guards.
    Touch { server: String, email: String, device: String },
    /// Delete the login Touch ID opens.
    TouchOff,
    /// Sign in with the account's personal API key. The password never
    /// leaves: it only opens the vault.
    ApiKey { server: String, email: String, device: String, id: String, secret: Zeroizing<String>, password: Zeroizing<String> },
    Code { factor: SecondFactor, code: Zeroizing<String> },
    EmailCode,
    /// The address of the page that asks a security key.
    KeyPage,
    Refresh,
    /// Is this the account's master password? For an item that asks again.
    Check { item: String, password: Zeroizing<String> },
    /// Write this version of an item, then read the vault again.
    Save(VaultItem),
    /// Make this item, then move the one it takes the place of to the Trash.
    Create(NewItem, Option<String>),
    /// Read the Send behind this link.
    Receive(Zeroizing<String>),
    /// Write which apps an item is kept for. Its answer is its own, so that no
    /// form open meanwhile takes it for the answer to its Save.
    Keep(VaultItem),
    /// File an item in this folder, or in none, then read the vault again.
    Move(VaultItem, Option<String>),
    /// Read what is in the Trash, or do this to an item and read it again.
    Trash(TrashStep),
    /// Write what a file held, one item at a time, then read the vault again.
    Import(ImportJob),
    /// Fetch the encrypted export and write it to this file, unless that is
    /// in the app's own folder, the second path.
    Export(PathBuf, Option<PathBuf>),
    /// List the Sends, after making, revoking or extending one.
    Sends(SendStep),
    /// Share a record, stop, or read who shares what.
    People(PeopleStep),
    /// Nothing to answer: it makes the worker notice the new era.
    Forget,
}

pub enum WorkerTold {
    /// The server took the password; the vault is being read.
    Opening,
    Unlocked(VaultSnapshot),
    /// Whether Touch ID opens this account from now on.
    TouchKept(bool),
    /// No finger was given, or it opened nothing.
    TouchEnded(TouchEnd),
    /// The email or the password, the server does not say which.
    WrongPassword,
    SignInFailed(String),
    /// The password was right, and the account wants one of these too.
    NeedsCode(Vec<SecondFactor>),
    CodeFailed(String),
    CodeEmailed,
    KeyPage(String),
    Refreshed(VaultSnapshot),
    RefreshFailed(String),
    /// The server no longer accepts this session.
    SignedOut,
    Checked { item: String, right: bool },
    CheckFailed(String),
    /// The write was taken; this is the vault after it.
    Saved(VaultSnapshot),
    SaveFailed(String),
    /// The item was made. The vault after it, or why that could not be read:
    /// the item is there all the same. `kept_old` when the one it was to
    /// replace could not be removed.
    Created { item: Box<VaultItem>, vault: Result<VaultSnapshot, String>, kept_old: bool },
    CreateFailed(String),
    /// What a Send's link held, or why it could not be read.
    Received(Result<Zeroizing<String>, String>),
    /// The answers to `Keep`.
    Kept(VaultSnapshot),
    KeepFailed(String),
    /// The vault and the Trash after `TrashStep`.
    TrashRead {
        vault: VaultSnapshot,
        trash: Vec<VaultItem>,
        after: TrashStep,
        /// `Empty` stopped at an item the server refused; those before it are
        /// gone.
        stopped: bool,
    },
    /// `TrashStep` did not happen, and why.
    TrashFailed { after: TrashStep, why: String },
    /// What was done, and the Sends as the server lists them after it. A
    /// list that could not be read is said in its place, and a link that was
    /// made is still handed over.
    Sends { done: SendDone, sends: Result<Vec<SendSummary>, SendError> },
    /// The answer to `People`, and the vault after it where it changed.
    People { report: SharingReport, vault: Option<VaultSnapshot> },
    /// An export ended: written to this file, or why not.
    Exported(PathBuf, Result<(), String>),
    /// The step was not done.
    SendFailed { step: SendKind, error: SendError },
}

/// One import: what to write, and where the wizard hears about it.
pub struct ImportJob {
    pub plan: Plan,
    pub progress: Arc<AtomicUsize>,
    pub cancel: Arc<AtomicBool>,
    pub report: Sender<Report>,
}

/// What is done before the Sends are listed.
pub enum SendStep {
    Read,
    Create(Box<SendPlan>),
    Revoke(String),
    Extend(String),
}

/// Which step a refusal answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendKind {
    Read,
    Create,
    Revoke,
    Extend,
}

/// What a step came to.
#[derive(Debug)]
pub enum SendDone {
    Read,
    Created(CreatedSend),
    Revoked(String),
    Extended(String),
}

/// What is done to the Trash before it is read. Every step names its item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrashStep {
    /// Only read it.
    Read,
    /// Move this item from the vault to the Trash.
    Delete(String),
    /// Put this item back in the vault.
    Restore(String),
    /// Delete this item from the Trash for good.
    Purge(String),
    /// Delete these for good: everything the Trash held when it was asked.
    Empty(Vec<String>),
}

/// The window's end of the worker.
pub struct Worker {
    asks: Sender<(u64, WorkerAsk)>,
    told: Receiver<(u64, WorkerTold)>,
    era: Arc<AtomicU64>,
}

impl Worker {
    /// `wake` is called after every answer, so the window looks for it.
    /// `sharing` is where the sharing engine keeps its files.
    pub fn start(touch: TouchId, sharing: SharingSetup, wake: impl Fn() + Send + 'static) -> Self {
        let (asks, todo) = channel();
        let (tell, told) = channel();
        let era = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&era);
        std::thread::spawn(move || serve(touch, sharing, &todo, &tell, &current, &wake));
        Self { asks, told, era }
    }

    pub fn ask(&self, ask: WorkerAsk) {
        if self.asks.send((self.era.load(Ordering::SeqCst), ask)).is_err() {
            log::error!("the session worker has stopped");
        }
    }

    /// Drops the keys, the session and any half-finished sign-in. Answers
    /// still on their way are ignored.
    pub fn forget(&self) {
        self.era.fetch_add(1, Ordering::SeqCst);
        self.ask(WorkerAsk::Forget);
    }

    /// The next answer of the current era.
    pub fn next(&self) -> Option<WorkerTold> {
        let now = self.era.load(Ordering::SeqCst);
        loop {
            match self.told.try_recv() {
                Ok((era, told)) if era == now => return Some(told),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }
}

/// Who is signed in, for [`WorkerAsk::Check`].
struct SignedInAs {
    server: String,
    email: String,
    device: Device,
    /// Their login is kept for Touch ID.
    keep: bool,
}

struct WorkerState {
    touch: TouchId,
    sharing: SharingSetup,
    who: Option<SignedInAs>,
    challenge: Option<Challenge>,
    backend: Option<RestBackend>,
}

fn serve(
    touch: TouchId,
    sharing: SharingSetup,
    asks: &Receiver<(u64, WorkerAsk)>,
    tell: &Sender<(u64, WorkerTold)>,
    current: &AtomicU64,
    wake: &dyn Fn(),
) {
    let mut held = WorkerState { touch, sharing, who: None, challenge: None, backend: None };
    let mut held_era = 0;
    while let Ok((era, ask)) = asks.recv() {
        if era != held_era {
            held.drop_all();
            held_era = era;
        }
        if era != current.load(Ordering::SeqCst) {
            continue;
        }
        let now = |told: WorkerTold| {
            if era == current.load(Ordering::SeqCst) && tell.send((era, told)).is_ok() {
                wake();
            }
        };
        let answer = held.answer(ask, &now, &|| era == current.load(Ordering::SeqCst));
        if era != current.load(Ordering::SeqCst) {
            // Locked while this was being answered.
            held.drop_all();
            continue;
        }
        let Some(answer) = answer else { continue };
        if tell.send((era, answer)).is_err() {
            return;
        }
        wake();
    }
}

impl WorkerState {
    /// Forgets who is signed in, and everything that came with it.
    fn drop_all(&mut self) {
        (self.who, self.challenge, self.backend) = (None, None, None);
    }

    /// `now` says something before the answer is ready. `wanted` is false once
    /// the vault was locked meanwhile.
    fn answer(&mut self, ask: WorkerAsk, now: &dyn Fn(WorkerTold), wanted: &dyn Fn() -> bool) -> Option<WorkerTold> {
        Some(match ask {
            WorkerAsk::Forget => return None,
            WorkerAsk::SignIn { server, email, device, password, keep } => {
                self.drop_all();
                let device = Device::mac_desktop(device, DEVICE_NAME);
                let outcome = RestClient::new(&server).authenticate(&email, password.as_bytes(), &device);
                drop(password);
                self.who = Some(SignedInAs { server, email, device, keep });
                match outcome {
                    Ok(LoginOutcome::Done(authenticated)) => {
                        now(WorkerTold::Opening);
                        self.open(authenticated, now).unwrap_or_else(|e| WorkerTold::SignInFailed(vault_message(&e)))
                    }
                    Ok(LoginOutcome::NeedsSecondFactor(challenge)) => {
                        let factors = challenge.providers().to_vec();
                        self.challenge = Some(challenge);
                        WorkerTold::NeedsCode(factors)
                    }
                    Err(RestError::InvalidCredentials) => WorkerTold::WrongPassword,
                    Err(e) => WorkerTold::SignInFailed(rest_message(&e)),
                }
            }
            WorkerAsk::Touch { server, email, device } => {
                self.drop_all();
                let Some(authenticated) = self.touch.store().and_then(|store| store.load()) else {
                    return Some(WorkerTold::TouchEnded(TouchId::ended()));
                };
                let device = Device::mac_desktop(device, DEVICE_NAME);
                self.who = Some(SignedInAs { server, email, device, keep: true });
                now(WorkerTold::Opening);
                match self.open(authenticated, now) {
                    Ok(told) => told,
                    Err(VaultError::Unauthorized) => {
                        self.drop_all();
                        self.touch_off();
                        now(WorkerTold::TouchKept(false));
                        WorkerTold::SignInFailed(
                            t("mac.touch_ended").into(),
                        )
                    }
                    Err(e) => WorkerTold::SignInFailed(vault_message(&e)),
                }
            }
            WorkerAsk::ApiKey { server, email, device, id, secret, password } => {
                self.drop_all();
                let device = Device::mac_desktop(device, DEVICE_NAME);
                let client = RestClient::new(&server);
                let session = match client.api_key_grant(&id, &secret, &device) {
                    Ok(session) => session,
                    Err(
                        RestError::InvalidCredentials
                        | RestError::Unauthorized
                        | RestError::Rejected { .. }
                        | RestError::Status(400),
                    ) => return Some(WorkerTold::SignInFailed(t("mac.api_key_refused").into())),
                    Err(e) => return Some(WorkerTold::SignInFailed(rest_message(&e))),
                };
                let master_key = match client.unlock_session(&email, &session, password.as_bytes()) {
                    Ok(master_key) => master_key,
                    Err(RestError::Crypto(_)) => return Some(WorkerTold::WrongPassword),
                    Err(e) => return Some(WorkerTold::SignInFailed(rest_message(&e))),
                };
                // Nothing for Touch ID: this session cannot be renewed
                // without the key, which is not kept.
                self.who = Some(SignedInAs { server, email, device, keep: false });
                now(WorkerTold::Opening);
                self.open(Authenticated { session, master_key }, now)
                    .unwrap_or_else(|e| WorkerTold::SignInFailed(vault_message(&e)))
            }
            WorkerAsk::TouchOff => {
                // Asked while signed in, the next read must not keep it again.
                if let Some(who) = &mut self.who {
                    who.keep = false;
                }
                self.touch_off();
                WorkerTold::TouchKept(false)
            }
            WorkerAsk::KeyPage => {
                let challenge = self.challenge.as_ref()?;
                let options = challenge.providers().iter().find_map(|factor| match factor {
                    SecondFactor::SecurityKey { options } => Some(options),
                    _ => None,
                })?;
                let heading = t("second_factor.heading_security_key");
                let words = Words { heading, button: t("second_factor.continue"), back: t("second_factor.back") };
                WorkerTold::KeyPage(security_key::page(challenge.server_url(), options, &words))
            }
            WorkerAsk::Code { factor, code } => {
                let challenge = self.challenge.as_ref()?;
                let answer = SecondFactorAnswer::new(factor, &code);
                match RestClient::new(challenge.server_url()).finish_second_factor(challenge, &answer) {
                    Ok(authenticated) => {
                        self.challenge = None;
                        now(WorkerTold::Opening);
                        self.open(authenticated, now).unwrap_or_else(|e| WorkerTold::SignInFailed(vault_message(&e)))
                    }
                    // A server may answer a wrong code by asking again.
                    Err(
                        RestError::TwoFactorRequired { .. }
                        | RestError::InvalidCredentials
                        | RestError::Unauthorized
                        | RestError::Rejected { .. },
                    ) => WorkerTold::CodeFailed(t("mac.code_refused").into()),
                    Err(e) => WorkerTold::CodeFailed(rest_message(&e)),
                }
            }
            WorkerAsk::EmailCode => {
                let challenge = self.challenge.as_ref()?;
                match RestClient::new(challenge.server_url()).send_email_code(challenge) {
                    Ok(()) => WorkerTold::CodeEmailed,
                    Err(e) => WorkerTold::CodeFailed(rest_message(&e)),
                }
            }
            WorkerAsk::Save(item) => {
                let backend = self.backend.as_ref()?;
                self.written(backend.update_item(&item).map(drop))
            }
            WorkerAsk::Create(new, replaces) => {
                let backend = self.backend.as_ref()?;
                let item = match backend.create_item(&new) {
                    Ok(item) => Box::new(item),
                    Err(VaultError::Unauthorized) => {
                        self.drop_all();
                        return Some(WorkerTold::SignedOut);
                    }
                    Err(e) => return Some(WorkerTold::CreateFailed(save_message(&e))),
                };
                // Only once the new one exists: a refusal above costs nothing.
                let kept_old = replaces.is_some_and(|id| {
                    backend.delete_item(&id).inspect_err(|e| log::warn!("the replaced item is still there: {e:?}")).is_err()
                });
                let vault = match backend.list_vault() {
                    Err(VaultError::Unauthorized) => {
                        self.drop_all();
                        return Some(WorkerTold::SignedOut);
                    }
                    read => read.map_err(|e| vault_message(&e)),
                };
                self.keep_login();
                WorkerTold::Created { item, vault, kept_old }
            }
            WorkerAsk::Receive(link) => {
                let read = self.backend.as_ref()?.receive_send(&link);
                WorkerTold::Received(read.map_err(|e| on_mac(&e.user_message())))
            }
            WorkerAsk::Keep(item) => {
                let backend = self.backend.as_ref()?;
                match self.written(backend.update_item(&item).map(drop)) {
                    WorkerTold::Saved(vault) => WorkerTold::Kept(vault),
                    WorkerTold::SaveFailed(why) => WorkerTold::KeepFailed(why),
                    other => other,
                }
            }
            WorkerAsk::Move(item, folder) => {
                let backend = self.backend.as_ref()?;
                self.written(backend.move_item_to_folder(&item, folder.as_deref()).map(drop))
            }
            WorkerAsk::Trash(step) => {
                let backend = self.backend.as_ref()?;
                let mut stopped = false;
                let done = match &step {
                    TrashStep::Read => Ok(()),
                    TrashStep::Delete(id) => backend.delete_item(id),
                    TrashStep::Restore(id) => backend.restore_item(id),
                    TrashStep::Purge(id) => backend.purge_item(id),
                    // One at a time, up to the first refusal, as on Windows.
                    TrashStep::Empty(ids) => match ids.iter().take_while(|_| wanted()).try_for_each(|id| backend.purge_item(id)) {
                        Err(VaultError::Unauthorized) => Err(VaultError::Unauthorized),
                        Err(e) => {
                            log::warn!("the Trash was not emptied: {e:?}");
                            stopped = true;
                            Ok(())
                        }
                        Ok(()) => Ok(()),
                    },
                };
                // The vault is read first, so the Trash costs nothing more:
                // the backend keeps the sync while the server's revision holds.
                let read = done.and_then(|()| Ok((backend.list_vault()?, backend.list_trash()?)));
                match read {
                    Ok((vault, trash)) => {
                        self.keep_login();
                        WorkerTold::TrashRead { vault, trash, after: step, stopped }
                    }
                    Err(VaultError::Unauthorized) => {
                        self.drop_all();
                        WorkerTold::SignedOut
                    }
                    Err(e) => WorkerTold::TrashFailed { why: trash_message(&step, &e), after: step },
                }
            }
            WorkerAsk::Import(ImportJob { plan, progress, cancel, report }) => {
                let backend = self.backend.as_ref()?;
                let folders = match backend.list_vault() {
                    Ok(vault) => vault.folders,
                    Err(e) => {
                        let _ = report.send(Report { failed: plan.to_create.len(), first_error: Some(e), ..Report::default() });
                        return None;
                    }
                };
                let ended = import_formats::run(
                    plan,
                    Sinks {
                        existing_folders: folders,
                        create_folder: &mut |name| backend.create_folder(name),
                        create_item: &mut |item| backend.create_item(item).map(drop),
                    },
                    &progress,
                    &cancel,
                );
                let signed_out = matches!(ended.first_error, Some(VaultError::Unauthorized));
                let _ = report.send(ended);
                if signed_out {
                    self.drop_all();
                    return Some(WorkerTold::SignedOut);
                }
                match backend.list_vault() {
                    Ok(vault) => {
                        self.keep_login();
                        WorkerTold::Refreshed(vault)
                    }
                    Err(e) => WorkerTold::RefreshFailed(vault_message(&e)),
                }
            }
            WorkerAsk::Export(to, app_folder) => match self.backend.as_ref()?.export_document() {
                Ok(document) => {
                    self.keep_login();
                    let went = crate::transfer::write_export(&to, &document, app_folder.as_deref());
                    WorkerTold::Exported(to, went)
                }
                Err(ExportProblem::Locked) => {
                    self.drop_all();
                    WorkerTold::SignedOut
                }
                // The core speaks of the computer it was written for.
                Err(ExportProblem::Failed(why)) => {
                    WorkerTold::Exported(to, Err(on_mac(&why)))
                }
            },
            WorkerAsk::Sends(step) => {
                let backend = self.backend.as_ref()?;
                let (kind, done) = match step {
                    SendStep::Read => (SendKind::Read, Ok(SendDone::Read)),
                    SendStep::Create(plan) => (SendKind::Create, backend.publish_send(&plan, &SystemClock).map(SendDone::Created)),
                    SendStep::Revoke(id) => (SendKind::Revoke, backend.revoke_send(&id).map(|()| SendDone::Revoked(id))),
                    SendStep::Extend(id) => {
                        (SendKind::Extend, backend.extend_send(&id, &SystemClock).map(|()| SendDone::Extended(id)))
                    }
                };
                match done {
                    Err(SendError::Locked) => {
                        self.drop_all();
                        WorkerTold::SignedOut
                    }
                    Err(error) => WorkerTold::SendFailed { step: kind, error },
                    Ok(done) => {
                        let sends = backend.read_sends();
                        self.keep_login();
                        WorkerTold::Sends { done, sends }
                    }
                }
            }
            WorkerAsk::People(step) => {
                // Of a view that could not be read, the next one tells.
                let failed = step.call.failed(t("mac.vault_unread"));
                match people::carry_out(self.backend.as_ref()?, step) {
                    Ok((report, vault)) => {
                        self.keep_login();
                        WorkerTold::People { report, vault }
                    }
                    Err(VaultError::Unauthorized) => {
                        self.drop_all();
                        WorkerTold::SignedOut
                    }
                    Err(e) => {
                        log::warn!("the vault could not be read for sharing: {e:?}");
                        WorkerTold::People { report: failed, vault: None }
                    }
                }
            }
            WorkerAsk::Refresh => match self.backend.as_ref()?.list_vault() {
                Ok(vault) => {
                    self.keep_login();
                    WorkerTold::Refreshed(vault)
                }
                Err(VaultError::Unauthorized) => {
                    self.drop_all();
                    WorkerTold::SignedOut
                }
                Err(e) => WorkerTold::RefreshFailed(vault_message(&e)),
            },
            WorkerAsk::Check { item, password } => {
                let who = self.who.as_ref()?;
                // The server checks the password before it asks for a second
                // factor, so either success says the password is right. What
                // the sign-in returned is dropped here.
                match RestClient::new(&who.server).authenticate(&who.email, password.as_bytes(), &who.device) {
                    Ok(_) => WorkerTold::Checked { item, right: true },
                    Err(RestError::InvalidCredentials) => WorkerTold::Checked { item, right: false },
                    Err(e) => WorkerTold::CheckFailed(rest_message(&e)),
                }
            }
        })
    }

    /// After a write: the vault as it is now, or why the write did not happen.
    fn written(&mut self, wrote: Result<(), VaultError>) -> WorkerTold {
        let read = wrote.and_then(|()| self.backend.as_ref().map_or(Err(VaultError::Unauthorized), |b| b.list_vault()));
        match read {
            Ok(vault) => {
                self.keep_login();
                WorkerTold::Saved(vault)
            }
            Err(VaultError::Unauthorized) => {
                self.drop_all();
                WorkerTold::SignedOut
            }
            Err(e) => WorkerTold::SaveFailed(save_message(&e)),
        }
    }

    /// A sign-in is only a success once the vault could be read with it.
    fn open(&mut self, authenticated: Authenticated, now: &dyn Fn(WorkerTold)) -> Result<WorkerTold, VaultError> {
        let who = self.who.as_ref().ok_or(VaultError::Unauthorized)?;
        let backend = RestBackend::new(RestClient::new(&who.server), authenticated);
        backend.sharing_engine().set_up(self.sharing.clone());
        let vault = backend.list_vault()?;
        self.backend = Some(backend);
        now(WorkerTold::TouchKept(self.keep_login()));
        Ok(WorkerTold::Unlocked(vault))
    }

    /// Leaves the login as it is now for Touch ID, or nothing if this user
    /// does not want that. The server may have renewed the session during any
    /// request, so this runs after each read. Asks for no finger.
    fn keep_login(&self) -> bool {
        let (Some(who), Some(backend), Some(store)) = (&self.who, &self.backend, self.touch.store()) else {
            return false;
        };
        let kept = who.keep
            && backend.store_login(&store).unwrap_or_else(|e| {
                log::warn!("the login could not be kept for Touch ID: {e}");
                false
            });
        if !kept {
            self.touch_off();
        }
        kept
    }

    fn touch_off(&self) {
        if let Some(Err(e)) = self.touch.store().map(|store| store.clear()) {
            log::warn!("the login kept for Touch ID could not be deleted: {e}");
        }
    }
}

/// What went wrong with a sign-in, for the person signing in. The detail goes
/// to the log; none of these errors can carry a credential.
fn rest_message(error: &RestError) -> String {
    log::warn!("the server refused or did not answer: {error}");
    match error {
        RestError::Transport(_) => {
            t("mac.server_unreachable").into()
        }
        RestError::Status(404 | 405) => t("mac.server_not_bitwarden").into(),
        RestError::Status(429) => t("mac.server_too_many").into(),
        RestError::Status(code) if *code >= 500 => {
            tf("mac.server_trouble", &[("code", &code.to_string())])
        }
        RestError::WeakProtection => t("mac.server_weak").into(),
        RestError::CodeNotSent(_) => t("mac.server_no_email").into(),
        RestError::Rejected { description, .. } if !description.trim().is_empty() => {
            tf("mac.server_said", &[("words", description.trim())])
        }
        _ => t("mac.server_unclear").into(),
    }
}

fn save_message(error: &VaultError) -> String {
    log::warn!("a change could not be saved: {error:?}");
    match error {
        VaultError::Unreachable(_) => t("mac.save_unreachable").into(),
        _ => t("mac.save_refused").into(),
    }
}

fn trash_message(step: &TrashStep, error: &VaultError) -> String {
    log::warn!("the Trash could not be changed or read: {error:?}");
    let unreachable = matches!(error, VaultError::Unreachable(_));
    match (step, unreachable) {
        (TrashStep::Read, true) => t("mac.trash_unreachable").into(),
        (TrashStep::Read, false) => t("mac.trash_unread").into(),
        (_, true) => t("mac.change_unreachable").into(),
        (_, false) => t("mac.change_refused").into(),
    }
}

fn vault_message(error: &VaultError) -> String {
    log::warn!("the vault could not be read: {error:?}");
    match error {
        VaultError::Unreachable(_) => {
            t("mac.vault_unreachable").into()
        }
        VaultError::Unauthorized => t("mac.signed_out").into(),
        _ => t("mac.vault_unread").into(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use deskwarden_core::at_rest::TEST_AT_REST;
    use deskwarden_core::rest::backend::fixtures;
    use deskwarden_core::test_http::{server, MockServer};
    use deskwarden_core::test_scratch::ScratchDir;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    pub(crate) const PASSWORD: &str = "master";
    const DEVICE: &str = "11111111-2222-3333-4444-555555555555";

    fn wait(session: &Worker) -> WorkerTold {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(told) = session.next() {
                return told;
            }
            assert!(Instant::now() < until, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The vault, after the word on Touch ID that comes before it.
    fn unlocked(session: &Worker) -> VaultSnapshot {
        assert!(matches!(wait(session), WorkerTold::TouchKept(_)));
        let WorkerTold::Unlocked(vault) = wait(session) else { panic!("not unlocked") };
        vault
    }

    fn sign_in_keeping(server: &str) -> WorkerAsk {
        let WorkerAsk::SignIn { server, email, device, password, .. } = sign_in(server) else { unreachable!() };
        WorkerAsk::SignIn { server, email, device, password, keep: true }
    }

    fn touch(server: &str) -> WorkerAsk {
        WorkerAsk::Touch { server: server.to_string(), email: fixtures::EMAIL.into(), device: DEVICE.into() }
    }

    fn sign_in(server: &str) -> WorkerAsk {
        WorkerAsk::SignIn {
            server: server.to_string(),
            email: fixtures::EMAIL.into(),
            device: DEVICE.into(),
            password: Zeroizing::new(PASSWORD.into()),
            keep: false,
        }
    }

    /// A server holding the core's fixture vault, with `ciphers` in place of
    /// its own when there are any.
    pub(crate) fn vault_server(ciphers: &[serde_json::Value]) -> MockServer {
        assert_eq!(fixtures::PASSWORD, PASSWORD.as_bytes());
        let (mut server, _) = fixtures::signed_in_with_no_sync_route();
        let mut body: serde_json::Value = serde_json::from_str(&fixtures::sync_body()).unwrap();
        if !ciphers.is_empty() {
            body["ciphers"] = ciphers.into();
        }
        server.mock("GET", "/api/sync?excludeDomains=true").with_body(body.to_string()).expect_at_least(0).create();
        server
    }

    #[test]
    fn signing_in_opens_the_vault_without_what_is_trashed_or_archived() {
        let server = vault_server(&[]);
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        let vault = unlocked(&session);
        let names: Vec<_> = vault.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["A live item"]);
        session.ask(WorkerAsk::Refresh);
        assert!(matches!(wait(&session), WorkerTold::Refreshed(_)));
    }

    #[test]
    fn after_forgetting_nothing_can_be_read_and_late_answers_are_dropped() {
        let server = vault_server(&[]);
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        session.forget();
        // Answered by a worker that still held the backend.
        session.ask(WorkerAsk::Refresh);
        session.ask(sign_in("http://127.0.0.1:1"));
        assert!(
            matches!(wait(&session), WorkerTold::SignInFailed(_)),
            "the first answer of the new era must be the new sign-in's, not a vault"
        );
    }

    #[test]
    fn the_server_is_told_this_is_a_mac() {
        let mut server = server();
        server.mock("POST", "/identity/accounts/prelogin").with_body(r#"{"kdf":0,"kdfIterations":5000}"#).create();
        server
            .mock("POST", "/identity/connect/token")
            .match_request(|request| {
                let body = request.utf8_lossy_body().to_lowercase();
                body.contains("devicetype=7") && body.contains(DEVICE)
            })
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant","error_description":"invalid_username_or_password"}"#)
            .create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::WrongPassword));
    }

    #[test]
    fn a_server_with_weak_protection_is_told_nothing_and_the_person_is_told_why() {
        let mut server = server();
        server.mock("POST", "/identity/accounts/prelogin").with_body(r#"{"kdf":0,"kdfIterations":1}"#).create();
        let token = server.mock("POST", "/identity/connect/token").expect(0).create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        let WorkerTold::SignInFailed(why) = wait(&session) else { panic!("it signed in") };
        assert_eq!(why, t("mac.server_weak"));
        token.assert();
    }

    #[test]
    fn a_second_factor_is_asked_for_and_a_wrong_code_can_be_retried() {
        let mut server = server();
        server.mock("POST", "/identity/accounts/prelogin").with_body(r#"{"kdf":0,"kdfIterations":5000}"#).create();
        server
            .mock("POST", "/identity/connect/token")
            .with_status(400)
            .with_body(
                r#"{"error":"invalid_grant","error_description":"Two factor required.",
                    "TwoFactorProviders":["0"],"TwoFactorProviders2":{"0":null}}"#,
            )
            .expect_at_least(0)
            .create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        let WorkerTold::NeedsCode(factors) = wait(&session) else { panic!("no second factor") };
        assert_eq!(factors, [SecondFactor::Authenticator]);
        for _ in 0..2 {
            session.ask(WorkerAsk::Code {
                factor: SecondFactor::Authenticator,
                code: Zeroizing::new("000000".into()),
            });
            assert!(matches!(wait(&session), WorkerTold::CodeFailed(_)));
        }
    }

    #[test]
    fn a_save_reaches_the_server_and_answers_with_the_vault() {
        let mut server = vault_server(&[]);
        server
            .mock("GET", "/api/ciphers/live-1")
            .with_body(fixtures::fixture_cipher_for("/api/ciphers/live-1"))
            .expect_at_least(0)
            .create();
        // The server answers a write with the cipher it now holds.
        let put = server
            .mock("PUT", "/api/ciphers/live-1")
            .match_body(deskwarden_core::test_http::Matcher::PartialJson(serde_json::json!({ "id": "live-1" })))
            .with_body(fixtures::fixture_cipher_for("/api/ciphers/live-1"))
            .create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        let vault = unlocked(&session);
        let mut item = vault.items[0].clone();
        item.name = "Renamed".into();
        session.ask(WorkerAsk::Save(item));
        assert!(matches!(wait(&session), WorkerTold::Saved(_)), "the save was not answered with the vault");
        put.assert();
    }

    #[test]
    fn the_trash_is_read_and_an_item_goes_there_comes_back_and_goes_for_good() {
        let mut server = vault_server(&[]);
        let delete = server.mock("PUT", "/api/ciphers/live-1/delete").with_status(200).create();
        let restore = server.mock("PUT", "/api/ciphers/trash-1/restore").with_body("{}").create();
        let purge = server.mock("DELETE", "/api/ciphers/trash-1").with_status(200).create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        session.ask(WorkerAsk::Trash(TrashStep::Read));
        let WorkerTold::TrashRead { vault, trash, after, .. } = wait(&session) else { panic!("the Trash was not read") };
        assert_eq!(after, TrashStep::Read);
        assert_eq!(trash.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["trash-1"]);
        assert!(vault.items.iter().all(|i| i.id != "trash-1"), "a trashed item is not in the vault");
        for step in [
            TrashStep::Delete("live-1".into()),
            TrashStep::Restore("trash-1".into()),
            TrashStep::Purge("trash-1".into()),
        ] {
            session.ask(WorkerAsk::Trash(step.clone()));
            let WorkerTold::TrashRead { after, .. } = wait(&session) else { panic!("{step:?} was not answered") };
            assert_eq!(after, step);
        }
        delete.assert();
        restore.assert();
        purge.assert();
    }

    #[test]
    fn sends_are_listed_after_each_step_and_a_refused_one_is_named() {
        let mut server = vault_server(&[]);
        let row = fixtures::send_row("s1", "Wi-Fi", "2099-01-01T00:00:00.000Z");
        server.mock("GET", "/api/sends").with_body(serde_json::json!({ "data": [row] }).to_string()).expect_at_least(0).create();
        let revoke = server.mock("DELETE", "/api/sends/s1").with_status(200).create();
        server.mock("DELETE", "/api/sends/gone").with_status(404).create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        session.ask(WorkerAsk::Sends(SendStep::Read));
        let WorkerTold::Sends { done: SendDone::Read, sends: Ok(sends) } = wait(&session) else { panic!("not listed") };
        assert_eq!(sends.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Wi-Fi"]);
        session.ask(WorkerAsk::Sends(SendStep::Revoke("s1".into())));
        assert!(matches!(wait(&session), WorkerTold::Sends { done: SendDone::Revoked(id), .. } if id == "s1"));
        revoke.assert();
        session.ask(WorkerAsk::Sends(SendStep::Revoke("gone".into())));
        assert!(matches!(wait(&session), WorkerTold::SendFailed { step: SendKind::Revoke, .. }));
    }

    #[test]
    fn emptying_the_trash_goes_up_to_the_first_refusal_and_reads_it_again() {
        let mut server = vault_server(&[]);
        let gone = server.mock("DELETE", "/api/ciphers/a").with_status(200).create();
        server.mock("DELETE", "/api/ciphers/b").with_status(400).create();
        let kept = server.mock("DELETE", "/api/ciphers/c").with_status(200).expect(0).create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        session.ask(WorkerAsk::Trash(TrashStep::Empty(["a", "b", "c"].map(String::from).to_vec())));
        assert!(matches!(wait(&session), WorkerTold::TrashRead { stopped: true, .. }));
        gone.assert();
        kept.assert();
    }

    #[test]
    fn a_refused_delete_says_nothing_changed() {
        let mut server = vault_server(&[]);
        server.mock("PUT", "/api/ciphers/live-1/delete").with_status(400).create();
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        session.ask(WorkerAsk::Trash(TrashStep::Delete("live-1".into())));
        let WorkerTold::TrashFailed { after, why } = wait(&session) else { panic!("the refusal was not passed on") };
        assert_eq!(after, TrashStep::Delete("live-1".into()));
        assert!(why.contains("nothing changed"), "{why}");
    }

    #[test]
    fn the_master_password_is_checked_by_the_server() {
        let mut server = vault_server(&[]);
        let session = Worker::start(TouchId::system(None), SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        let check =
            |password: &str| WorkerAsk::Check { item: "x".into(), password: Zeroizing::new(password.into()) };
        session.ask(check(PASSWORD));
        assert!(matches!(wait(&session), WorkerTold::Checked { right: true, .. }));
        server
            .mock("POST", "/identity/connect/token")
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant","error_description":"invalid_username_or_password"}"#)
            .create();
        session.ask(check("wrong"));
        assert!(matches!(wait(&session), WorkerTold::Checked { right: false, .. }));
    }

    /// A scratch folder, and Touch ID over a file in it.
    fn finger() -> (ScratchDir, PathBuf, TouchId) {
        let dir = ScratchDir::new("mac-touch-session");
        let file = dir.path().join(crate::touch::FILE_NAME);
        let touch = TouchId::pretend(TEST_AT_REST, file.clone());
        (dir, file, touch)
    }

    #[test]
    fn a_kept_login_opens_the_vault_again_without_the_password() {
        let mut server = vault_server(&[]);
        let (_dir, file, touch_id) = finger();
        let session = Worker::start(touch_id.clone(), SharingSetup::none(), || {});
        session.ask(sign_in_keeping(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        assert!(matches!(wait(&session), WorkerTold::TouchKept(true)));
        assert!(matches!(wait(&session), WorkerTold::Unlocked(_)));

        // From here on the only way in is the kept right to renew a session.
        let renewed = server
            .mock("POST", "/identity/connect/token")
            .match_request(|request| request.utf8_lossy_body().contains("grant_type=refresh_token"))
            .with_body(r#"{"access_token":"again","expires_in":3600,"refresh_token":"the-next-one"}"#)
            .expect_at_least(1)
            .create();
        let before = std::fs::read(&file).unwrap();
        let session = Worker::start(touch_id, SharingSetup::none(), || {});
        session.ask(touch(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        assert_eq!(unlocked(&session).items.len(), 1);
        renewed.assert();
        assert_ne!(std::fs::read(&file).unwrap(), before, "the renewed session was not kept");
    }

    #[test]
    fn nothing_is_kept_unless_asked_and_a_plain_sign_in_deletes_what_was() {
        let server = vault_server(&[]);
        let (_dir, file, touch_id) = finger();
        std::fs::write(&file, b"somebody else's").unwrap();
        let session = Worker::start(touch_id, SharingSetup::none(), || {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        assert!(!file.exists());
        session.ask(sign_in_keeping(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        unlocked(&session);
        assert!(file.exists(), "control: asked to, it is kept");
        session.ask(WorkerAsk::TouchOff);
        assert!(matches!(wait(&session), WorkerTold::TouchKept(false)));
        assert!(!file.exists());
    }

    #[test]
    fn a_session_the_server_ended_is_deleted_and_the_password_asked_for() {
        let mut server = server();
        server
            .mock("POST", "/identity/connect/token")
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant"}"#)
            .expect_at_least(0)
            .create();
        server.mock("GET", "/api/sync?excludeDomains=true").with_status(401).expect_at_least(0).create();
        let (_dir, file, touch_id) = finger();
        assert!(touch_id.store().unwrap().store_a_fixture_key().unwrap());
        let session = Worker::start(touch_id, SharingSetup::none(), || {});
        session.ask(touch(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        assert!(matches!(wait(&session), WorkerTold::TouchKept(false)));
        assert!(matches!(wait(&session), WorkerTold::SignInFailed(_)));
        assert!(!file.exists());
    }

    #[test]
    fn no_answer_from_the_server_or_the_finger_keeps_the_login_for_next_time() {
        let (_dir, file, touch_id) = finger();
        assert!(touch_id.store().unwrap().store_a_fixture_key().unwrap());
        let session = Worker::start(touch_id, SharingSetup::none(), || {});
        session.ask(touch("http://127.0.0.1:1"));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        assert!(matches!(wait(&session), WorkerTold::SignInFailed(_)));
        assert!(file.exists());

        let session = Worker::start(crate::touch::tests::refused(file.clone()), SharingSetup::none(), || {});
        session.ask(touch("http://127.0.0.1:1"));
        assert!(matches!(wait(&session), WorkerTold::TouchEnded(TouchEnd::Cancelled)));
        assert!(file.exists());
    }
}
