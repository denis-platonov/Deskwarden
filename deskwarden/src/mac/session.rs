//! The worker that talks to the server and holds the keys.
//!
//! The window sends an [`WorkerAsk`] and reads [`WorkerTold`]s back; no request is ever
//! made on the window's thread. Every ask carries an *era*, and the window
//! starts a new era whenever it locks or gives up on a sign-in, so an answer
//! that was already on its way cannot open a vault that has been locked since.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use deskwarden_core::rest::api::{
    Authenticated, Challenge, Device, LoginOutcome, RestClient, RestError, SecondFactor,
    SecondFactorAnswer,
};
use deskwarden_core::rest::backend::RestBackend;
use deskwarden_core::vault_backend::VaultBackend;
use deskwarden_core::vault_bridge::{VaultError, VaultItem};
use deskwarden_core::vault_cache::VaultSnapshot;
use zeroize::Zeroizing;

/// What the user's device list calls this app, as on Windows.
const DEVICE_NAME: &str = "Deskwarden";

pub enum WorkerAsk {
    SignIn { server: String, email: String, device: String, password: Zeroizing<String> },
    Code { factor: SecondFactor, code: Zeroizing<String> },
    EmailCode,
    Refresh,
    /// Is this the account's master password? For an item that asks again.
    Check { item: String, password: Zeroizing<String> },
    /// Write this version of an item, then read the vault again.
    Save(VaultItem),
    /// File an item in this folder, or in none, then read the vault again.
    Move(VaultItem, Option<String>),
    /// Nothing to answer: it makes the worker notice the new era.
    Forget,
}

pub enum WorkerTold {
    /// The server took the password; the vault is being read.
    Opening,
    Unlocked(VaultSnapshot),
    /// The email or the password, the server does not say which.
    WrongPassword,
    SignInFailed(String),
    /// The password was right, and the account wants one of these too.
    NeedsCode(Vec<SecondFactor>),
    CodeFailed(String),
    CodeEmailed,
    Refreshed(VaultSnapshot),
    RefreshFailed(String),
    /// The server no longer accepts this session.
    SignedOut,
    Checked { item: String, right: bool },
    CheckFailed(String),
    /// The write was taken; this is the vault after it.
    Saved(VaultSnapshot),
    SaveFailed(String),
}

/// The window's end of the worker.
pub struct Worker {
    asks: Sender<(u64, WorkerAsk)>,
    told: Receiver<(u64, WorkerTold)>,
    era: Arc<AtomicU64>,
}

impl Worker {
    /// `wake` is called after every answer, so the window looks for it.
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (asks, todo) = channel();
        let (tell, told) = channel();
        let era = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&era);
        std::thread::spawn(move || serve(&todo, &tell, &current, &wake));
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
}

#[derive(Default)]
struct WorkerState {
    who: Option<SignedInAs>,
    challenge: Option<Challenge>,
    backend: Option<RestBackend>,
}

fn serve(asks: &Receiver<(u64, WorkerAsk)>, tell: &Sender<(u64, WorkerTold)>, current: &AtomicU64, wake: &dyn Fn()) {
    let mut held = WorkerState::default();
    let mut held_era = 0;
    while let Ok((era, ask)) = asks.recv() {
        if era != held_era {
            held = WorkerState::default();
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
        let answer = held.answer(ask, &now);
        if era != current.load(Ordering::SeqCst) {
            // Locked while this was being answered.
            held = WorkerState::default();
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
    /// `now` says something before the answer is ready.
    fn answer(&mut self, ask: WorkerAsk, now: &dyn Fn(WorkerTold)) -> Option<WorkerTold> {
        Some(match ask {
            WorkerAsk::Forget => return None,
            WorkerAsk::SignIn { server, email, device, password } => {
                *self = Self::default();
                let device = Device::mac_desktop(device, DEVICE_NAME);
                let outcome = RestClient::new(&server).authenticate(&email, password.as_bytes(), &device);
                drop(password);
                self.who = Some(SignedInAs { server, email, device });
                match outcome {
                    Ok(LoginOutcome::Done(authenticated)) => {
                        now(WorkerTold::Opening);
                        self.open(authenticated)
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
            WorkerAsk::Code { factor, code } => {
                let challenge = self.challenge.as_ref()?;
                let answer = SecondFactorAnswer::new(factor, &code);
                match RestClient::new(challenge.server_url()).finish_second_factor(challenge, &answer) {
                    Ok(authenticated) => {
                        self.challenge = None;
                        now(WorkerTold::Opening);
                        self.open(authenticated)
                    }
                    // A server may answer a wrong code by asking again.
                    Err(
                        RestError::TwoFactorRequired { .. }
                        | RestError::InvalidCredentials
                        | RestError::Unauthorized
                        | RestError::Rejected { .. },
                    ) => WorkerTold::CodeFailed("That code wasn't accepted. Try again.".into()),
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
            WorkerAsk::Move(item, folder) => {
                let backend = self.backend.as_ref()?;
                self.written(backend.move_item_to_folder(&item, folder.as_deref()).map(drop))
            }
            WorkerAsk::Refresh => match self.backend.as_ref()?.list_vault() {
                Ok(vault) => WorkerTold::Refreshed(vault),
                Err(VaultError::Unauthorized) => {
                    *self = Self::default();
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
            Ok(vault) => WorkerTold::Saved(vault),
            Err(VaultError::Unauthorized) => {
                *self = Self::default();
                WorkerTold::SignedOut
            }
            Err(e) => WorkerTold::SaveFailed(save_message(&e)),
        }
    }

    /// A sign-in is only a success once the vault could be read with it.
    fn open(&mut self, authenticated: Authenticated) -> WorkerTold {
        let Some(who) = &self.who else { return WorkerTold::SignedOut };
        let backend = RestBackend::new(RestClient::new(&who.server), authenticated);
        match backend.list_vault() {
            Ok(vault) => {
                self.backend = Some(backend);
                WorkerTold::Unlocked(vault)
            }
            Err(e) => WorkerTold::SignInFailed(vault_message(&e)),
        }
    }
}

/// What went wrong with a sign-in, for the person signing in. The detail goes
/// to the log; none of these errors can carry a credential.
fn rest_message(error: &RestError) -> String {
    log::warn!("the server refused or did not answer: {error}");
    match error {
        RestError::Transport(_) => {
            "The server couldn't be reached. Check the address and your connection.".into()
        }
        RestError::Status(404 | 405) => "There's no Bitwarden-compatible server at that address.".into(),
        RestError::Status(429) => "Too many tries. Wait a minute, then try again.".into(),
        RestError::Status(code) if *code >= 500 => {
            format!("The server has a problem right now ({code}). Try again later.")
        }
        RestError::CodeNotSent(_) => "The server couldn't email a code. Try again, or use another method.".into(),
        RestError::Rejected { description, .. } if !description.trim().is_empty() => {
            format!("The server said: {}", description.trim())
        }
        _ => "The server's answer wasn't understood.".into(),
    }
}

fn save_message(error: &VaultError) -> String {
    log::warn!("a change could not be saved: {error:?}");
    match error {
        VaultError::Unreachable(_) => "The server couldn't be reached, so nothing was saved. Try again.".into(),
        _ => "The server didn't take the change, so nothing was saved.".into(),
    }
}

fn vault_message(error: &VaultError) -> String {
    log::warn!("the vault could not be read: {error:?}");
    match error {
        VaultError::Unreachable(_) => {
            "The server couldn't be reached, so your vault couldn't be read. Try again.".into()
        }
        VaultError::Unauthorized => "The server signed this session out. Sign in again.".into(),
        _ => "Your vault couldn't be read from this server.".into(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use deskwarden_core::rest::backend::fixtures;
    use deskwarden_core::test_http::{server, MockServer};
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

    fn sign_in(server: &str) -> WorkerAsk {
        WorkerAsk::SignIn {
            server: server.to_string(),
            email: fixtures::EMAIL.into(),
            device: DEVICE.into(),
            password: Zeroizing::new(PASSWORD.into()),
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
        let session = Worker::start(|| {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        let WorkerTold::Unlocked(vault) = wait(&session) else { panic!("not unlocked") };
        let names: Vec<_> = vault.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["A live item"]);
        session.ask(WorkerAsk::Refresh);
        assert!(matches!(wait(&session), WorkerTold::Refreshed(_)));
    }

    #[test]
    fn after_forgetting_nothing_can_be_read_and_late_answers_are_dropped() {
        let server = vault_server(&[]);
        let session = Worker::start(|| {});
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
        server.mock("POST", "/identity/accounts/prelogin").with_body(r#"{"kdf":0,"kdfIterations":1}"#).create();
        server
            .mock("POST", "/identity/connect/token")
            .match_request(|request| {
                let body = request.utf8_lossy_body().to_lowercase();
                body.contains("devicetype=7") && body.contains(DEVICE)
            })
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant","error_description":"invalid_username_or_password"}"#)
            .create();
        let session = Worker::start(|| {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::WrongPassword));
    }

    #[test]
    fn a_second_factor_is_asked_for_and_a_wrong_code_can_be_retried() {
        let mut server = server();
        server.mock("POST", "/identity/accounts/prelogin").with_body(r#"{"kdf":0,"kdfIterations":1}"#).create();
        server
            .mock("POST", "/identity/connect/token")
            .with_status(400)
            .with_body(
                r#"{"error":"invalid_grant","error_description":"Two factor required.",
                    "TwoFactorProviders":["0"],"TwoFactorProviders2":{"0":null}}"#,
            )
            .expect_at_least(0)
            .create();
        let session = Worker::start(|| {});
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
        let session = Worker::start(|| {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        let WorkerTold::Unlocked(vault) = wait(&session) else { panic!("not unlocked") };
        let mut item = vault.items[0].clone();
        item.name = "Renamed".into();
        session.ask(WorkerAsk::Save(item));
        assert!(matches!(wait(&session), WorkerTold::Saved(_)), "the save was not answered with the vault");
        put.assert();
    }

    #[test]
    fn the_master_password_is_checked_by_the_server() {
        let mut server = vault_server(&[]);
        let session = Worker::start(|| {});
        session.ask(sign_in(&server.url()));
        assert!(matches!(wait(&session), WorkerTold::Opening));
        assert!(matches!(wait(&session), WorkerTold::Unlocked(_)));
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
}
