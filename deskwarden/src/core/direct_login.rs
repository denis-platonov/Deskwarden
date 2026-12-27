//! The types a direct sign-in is described with: what it needs that the
//! password is not, the calls it makes, and what crosses between the worker
//! that holds the challenge and the window that asks for the code.
//!
//! Types only. The worker that uses them, and the one production
//! [`SecondFactorSeam`], are `login_ui`'s.

use crate::rest::api::Authenticated;

/// The login the direct-REST backend needs, as a `fn` pointer.
///
/// **This is the whole of the resolution to "`RestClient::authenticate` needs
/// the master password".** It does not get one. The password never leaves this
/// module: the derivation is performed *here*, on the worker thread that
/// already holds the plaintext for `bw login`, and what comes back is an
/// [`Authenticated`] -- a session and a master key, neither of which is the
/// password and neither of which can be turned back into it.
///
/// And that [`Authenticated`] does not cross the window's boundary either.
/// It is handed to [`DirectRestLogin::adopt`], the sink `main` installed, from
/// the same worker thread; the window's own answer is still the
/// `Result<String, String>` session token it has always been. So this change
/// does not invert the boundary the two allocator guards in
/// `password_lifetime_tests` were built around -- it adds a second thing that
/// must not cross it, and those guards were retargeted onto
/// [`authenticate_then_wipe`], which is the function the new secret's whole
/// life fits inside.
///
/// A `fn` pointer rather than a `cfg(test)` seam, which this crate bans, and
/// rather than a trait object, because there is exactly one call: a test hands
/// in its own function and gets a fixed [`Authenticated`] with no server, no
/// socket and no six hundred thousand PBKDF2 iterations, while production
/// hands in [`start_direct_rest`].
///
/// **It answers an outcome and not a session**, which is the whole of what
/// this branch changed here: a grant that comes back asking for a code has not
/// failed, and reporting it as an error was what made a two-step account a
/// dead end. See [`crate::rest::api::LoginOutcome`] and
/// [`complete_second_factor`].
///
/// `Err` is a **message for a log**, built by [`start_direct_rest`] out of a
/// [`crate::rest::api::RestError`], whose `Display` carries a status and a
/// route and nothing of what was sent. Nothing here may put the password, the
/// hash or the key into it.
pub type StartLoginFn = fn(
    server_url: &str,
    email: &str,
    device_id: &str,
    password: &[u8],
) -> Result<crate::rest::api::LoginOutcome, String>;

/// Everything the direct-REST derivation needs that the password is not, plus
/// the one place its answer is allowed to go.
///
/// Built by [`crate::backend_policy::direct_rest_login`] out of the
/// environment `main` installs, and owned rather than borrowed because the
/// worker outlives the frame that builds it -- the same reason `enroll_hello`
/// and `data_dir` are owned.
#[derive(Clone)]
pub struct DirectRestLogin {
    /// The server the account is on. Only ever a positively self-hosted one:
    /// [`crate::backend_policy::choose`] is what decides this value exists.
    pub server_url: String,
    /// The account's address, which is also the KDF's salt.
    pub email: String,
    /// A per-account, per-installation device identifier. See
    /// [`crate::rest::api::Device`] and `main`'s own note on where it comes
    /// from.
    pub device_id: String,
    /// See [`SecondFactorSeam`]. Replaces the old `authenticate` field: the
    /// first grant is now one of three calls that move together, because a
    /// grant that comes back asking for a code is only half a sign-in.
    pub second_factor: SecondFactorSeam,
    /// How the worker reaches the window's code stage. `None` on the hosts
    /// that have no stage to show -- and a `None` here means a two-step
    /// account simply cannot sign in on that host, which is exactly what it
    /// meant before this change.
    pub prompt: Option<std::sync::Arc<dyn SecondFactorPrompt + Send + Sync>>,
    /// Where a derived login goes.
    ///
    /// `main` installs this, and what it does there is the whole of Task B's
    /// second half: write the key to the account's [`crate::user_key_store`]
    /// and put a [`crate::rest::backend::RestBackend`] into the
    /// [`crate::vault_backend::LateBoundBackend`] the vault cache was built
    /// around.
    ///
    /// **A sink and not a return value**, and that is what keeps every login
    /// path in this app on one wiring. `run_login_flow_for`, `app_window`'s
    /// startup card, its post-lock card, `reauthenticate`,
    /// `recover_from_failed_vault_wait` and the account switch are six hosts
    /// for this one window; a derived login handed *back* would have to be
    /// carried by all six. Handed *sideways* it is carried by none, and there
    /// is no host through which a master key can be forgotten.
    pub adopt: std::sync::Arc<dyn Fn(Authenticated) + Send + Sync>,
}

/// **What the worker tells the window when the server asks for a second
/// factor.**
///
/// Providers and nothing else. What those providers came out of stays on the
/// worker thread for the life of the prompt, because it holds the derived
/// password hash and the master key, and this struct is received by a frame
/// closure that outlives the stage.
///
/// Pinned by `second_factor_boundary::the_request_carries_no_credential`,
/// which reads this definition's own source: no runtime value can demonstrate
/// the absence of a field.
pub struct SecondFactorRequest {
    /// Every provider the account offers, unsupported entries included --
    /// `second_factor_ui::unsupported_only_message` needs them to name Duo.
    pub providers: Vec<crate::rest::api::SecondFactor>,
}

/// **What the window tells the worker.**
///
/// Digits, or a request to send some, or nothing at all. What the answer is
/// checked against is not here because it never left; the worker matches these
/// against the one it is holding.
///
/// No `Debug`: [`crate::rest::api::SecondFactorAnswer`] has none, because a
/// live one-time code is a credential for as long as it lasts, and a derived
/// `Debug` here would be a request to give it one.
pub enum SecondFactorCommand {
    /// Complete the sign-in with these digits, against the provider named.
    Answer(crate::rest::api::SecondFactorAnswer),
    /// Email only: ask the server to send a code.
    SendEmail,
    /// Ask the user's security key, over this window, and complete the sign-in
    /// with what it says.
    UseKey(isize),
    /// The user closed the window or backed out. The worker drops what it is
    /// holding and returns.
    Abandon,
}

/// The two `rest::api` calls the prompt makes, plus the grant that starts it,
/// as `fn` pointers.
///
/// A struct and not three aliases: a test that faked `finish` but let
/// `send_email` reach the network would be a test of half a worker. A
/// `fn`-pointer struct and not a `cfg(test)` seam, which this crate bans
/// crate-wide, and not a trait object, because there is exactly one production
/// value.
///
/// **`C` is the challenge, and it is a parameter for one reason**:
/// [`crate::rest::api::Challenge`] has no constructor outside its own module
/// -- deliberately, because a `cfg(test)` way to build a password-equivalent
/// credential is exactly what that module refuses -- so a test of
/// [`complete_second_factor`] can only exist if the loop is written against
/// *a* challenge rather than *the* challenge. Production is `C = Challenge`
/// and the default says so.
///
/// **Every `Err` here is a message for a log.** `RestError`'s `Display`
/// carries a status and a route and nothing of what was sent; nothing in this
/// module may put the challenge, the hash or the key into one.
pub struct SecondFactorSeam<C = crate::rest::api::Challenge> {
    /// The first grant -- see [`StartLoginFn`], which is where the master
    /// password's boundary is written down.
    /// `Ok(LoginOutcome::NeedsSecondFactor(..))` is the case this whole
    /// feature is about.
    pub start: StartLoginFn,
    /// `POST /api/two-factor/send-email-login`. Every failure is the same
    /// trouble -- the user has nothing to check either way -- so this one
    /// carries only a log line.
    pub send_email: fn(&C) -> Result<(), String>,
    /// Asks a security key about this challenge, over the window given.
    /// `None` when none answered.
    pub ask_key: fn(&C, isize) -> Option<crate::rest::api::SecondFactorAnswer>,
    /// The retry, carrying the same hash the first grant derived. Its `Err`
    /// carries the classification as well as the log line, because "the server
    /// said no to these digits" and "the server said nothing at all" are two
    /// different things to tell the user, and this is the only call that can
    /// tell them apart.
    pub finish: fn(&C, &crate::rest::api::SecondFactorAnswer) -> Result<Authenticated, GrantRefusal>,
}

/// A `Clone`/`Copy` written by hand rather than derived.
///
/// A derived one would require `C: Copy`, and the production `C` is
/// [`crate::rest::api::Challenge`], which is deliberately not even `Clone`.
/// No field is a `C` -- they are `fn` pointers, which are always `Copy` -- so
/// the bound would forbid the one instantiation that matters.
impl<C> Clone for SecondFactorSeam<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for SecondFactorSeam<C> {}

/// Why a second-factor grant did not produce a session: what to tell the user,
/// and what to write down.
///
/// The two are separate fields because they have separate audiences and
/// separate rules. `trouble` is a variant the window may render; `log` is a
/// `RestError`'s own `Display`, which names a status and a route and is never
/// shown.
pub struct GrantRefusal {
    pub trouble: Trouble,
    pub log: String,
}

/// Why the prompt is showing a message.
///
/// Four variants and not one `String`, because the *behaviour* differs and not
/// only the wording: a rejected code empties the box, a failed send does not,
/// and an expired challenge ends the stage. A `String` error would put that
/// decision in the caller, where nothing tests it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The server said no to these digits.
    CodeRejected,
    /// [`crate::rest::api::RestClient::send_email_code`] failed, which
    /// `rest::api` reports as its own [`crate::rest::api::RestError::
    /// CodeNotSent`] precisely so it cannot be confused with this next one.
    /// **Not** a rejected code: the user has nothing to check.
    EmailSendFailed,
    /// The challenge no longer resumes -- the server expired it, or the worker
    /// holding it is gone. There is no hash left to retry with, so this one
    /// ends the stage.
    ChallengeExpired,
    /// Neither the grant nor the send got an answer at all.
    Unreachable,
    /// No security key answered: cancelled, or none was there. The server was
    /// never asked.
    KeyNotUsed,
}

impl Trouble {
    /// Whether the stage can continue. `false` for exactly one variant, and it
    /// is the variant with nothing on the worker to retry against.
    pub fn is_fatal(self) -> bool {
        matches!(self, Trouble::ChallengeExpired)
    }
}

/// The window, as the worker sees it: hand over a request, get back the two
/// channel ends to talk over -- or `None` if the window will not prompt.
///
/// A trait object here and a `fn` pointer in [`SecondFactorSeam`], and the
/// difference is real: the seam has one production value, while this has one
/// per host and each closes over its host's own state.
pub trait SecondFactorPrompt {
    #[allow(clippy::type_complexity)]
    fn ask(
        &self,
        request: SecondFactorRequest,
    ) -> Option<(
        std::sync::mpsc::Receiver<SecondFactorCommand>,
        std::sync::mpsc::Sender<Trouble>,
    )>;
}
