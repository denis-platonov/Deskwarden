//! The single window: sign-in, then the spinner, then the vault -- one eframe
//! app, one OS window, one event loop.
//!
//! The report this exists for: "When login (not lock) after entering - screen
//! closes and opens another small screen with a spinner, then it closes and
//! tray app loads - should be single screen from the beginning, spinner and
//! same screen with vault open - user needs to close it manually to tray".
//! Three windows on the way in, two of which nobody asked for -- and at the end
//! of them the user was dropped to the tray without ever being shown the vault
//! they had just unlocked, because `open_vault_window` ran only from a tray
//! click or the hotkey.
//!
//! # The launch that already has a session
//!
//! **It used to be excluded from all of this, and that was the second report:**
//! "On start there is another window Setting up your vault and then actual
//! window loads - should be same actual window with spinner". That launch never
//! showed a sign-in card -- there was nothing to sign into -- but it did open
//! `loading_ui::show_while`'s own 360x220 spinner window while `bw serve` came
//! up, close it, and leave the vault to arrive later in a window of a different
//! size somewhere else on the screen. The old note here said that launch "shows
//! nothing today and goes straight to the tray", which was true of the vault
//! and false of the window the user was looking at.
//!
//! [`run_from_working`] is that launch, in the same machine and the same one
//! window, entered at the spinner instead of at the card. `loading_ui::
//! show_while` is still a real window and still used -- by `picker_ui` and by
//! the post-sign-in recovery, both of which run with no window of their own to
//! put a spinner in.
//!
//! # What this is NOT for
//!
//! **The lock/re-auth recovery still closes and reopens.** That recovery is
//! `main::resettle_session`, and it cannot run from inside a frame closure on a
//! worker thread: it borrows a `tray::AppTray` (thread-bound Win32) and its own
//! body opens two more eframe windows. It is the one hardened
//! teardown-and-repopulate sequence in this app and gets reused whole rather
//! than reimplemented, which means the window it needs gone has to actually be
//! gone. The user scoped that out themselves -- "login (not lock)".
//!
//! # The shape
//!
//! The work between the stages -- starting `bw serve`, waiting for it to
//! answer, asking the CLI who is signed in -- is synchronous and used to run
//! while no window was up. Inside one app it may not block the frame closure,
//! or the window freezes exactly where it is meant to be showing a spinner. So
//! it runs on a detached worker thread and the frame closure drains the result,
//! which is the shape `vault_window::spawn_vault_load` already uses for the
//! item load.
//!
//! Neither sub-UI opens its own window: both are frame closures built by
//! `login_ui::build_login_frame` and `vault_window::build_frame`, drawn by this
//! module's own closure. eframe cannot nest event loops, which is the whole
//! reason those two functions exist separately from their own hosts.

use crate::accounts::Account;
use crate::{api_key_ui, foreground, loading_ui, login_ui, second_factor_ui, theme, vault_window};
use eframe::egui;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The OS-level window title. Named rather than inlined, because
/// `foreground::raise_window` and `login_ui::round_window_corners` both find
/// this window BY it -- one declaration means the three cannot drift.
///
/// The same string the vault window uses, deliberately: this window BECOMES
/// that window. Nothing outside this process should be able to tell that the
/// vault the user ends up looking at was not opened by a tray click.
const WINDOW_TITLE: &str = "Deskwarden";

/// How often the working stage re-checks the worker. No user input drives that
/// stage, so without an explicit repaint request egui would sit still --
/// neither animating the spinner nor noticing the channel has a value. The same
/// 80ms `loading_ui::show_while` has always used.
const WORKING_POLL: Duration = Duration::from_millis(80);

/// How many times `wait_for_vault_ready` calls `vault.list_items()` on the
/// schedule the working stage runs it with.
///
/// **One more than the number of delays, not the same as it.**
/// `bw_serve::wait_for_vault_ready` calls first and sleeps second, giving up
/// only once `attempt >= schedule.len()` -- so a 10-delay schedule is 11 calls.
/// That off-by-one is the difference between crediting the readiness phase 100s
/// of network budget and crediting it 110s.
///
/// Reconciled against the real `readiness_schedule` by
/// `the_deadline_covers_every_phase_the_worker_runs`, rather than agreed with it
/// by hand: `readiness_schedule` is not a `const fn` (it builds a `Vec`), so the
/// count cannot be computed where a `const` needs it. A test that recomputes it
/// from the live function is the reconciliation.
const READINESS_ATTEMPTS: u64 = 11;

/// How long the working stage may go on before it ends itself.
///
/// **Derived from what actually bounds each phase, which is not what each phase
/// is named after.** The worker runs `StartupWork::produce`, three phases:
///
///   1. `try_start_backend` -> `bw_serve::run_bw_sync`, a bare
///      `Command::output()` with no timeout. `bw_serve::BACKEND_OP_TIMEOUT` is
///      the number this crate already uses everywhere else as the upper bound
///      on a legitimate backend start or sync (`main`'s wedge check, the
///      picker's probe), so it is what one such phase costs here. Its unlisted
///      sub-step, `wait_for_port_free` up to `bw_serve::PORT_RELEASE_GRACE`
///      (5s), fits inside that 90s rather than adding to it.
///   2. `wait_for_vault_ready` on `readiness_schedule(READINESS_DEADLINE)`.
///      **`READINESS_DEADLINE` does not bound this phase.** It bounds the
///      *sleeps* only -- `readiness_schedule` stops once the accumulated wait
///      would exceed it -- and the phase is sleeps INTERLEAVED WITH network
///      calls, each of which is bounded separately by the bridge's own
///      whole-request budget, `vault_bridge::READ_DEADLINE` -- the sum below
///      reads that constant rather than restating its value, so raising it
///      lengthens this deadline instead of quietly making it too short. (It is
///      `READ_DEADLINE` and not `WRITE_DEADLINE`: `wait_for_vault_ready` probes
///      with `list_items`, a GET on the bridge's `read_agent`.)
///      `readiness_schedule(30s)` yields 10 delays summing 27.75s and therefore
///      11 `list_items()` calls, so the real worst case is 30s of sleeping plus
///      110s of waiting on a backend that answers slowly instead of not at all:
///      ~140s, not 30s.
///      **There is no third phase.** `produce` used to end with a
///      `login_ui::check_bw_status_details_bounded()` -- a `bw status` spawn,
///      unconditional and on the failure path too -- and this sum credited it
///      `login_ui::STATUS_DEADLINE` (30s). The spawn is gone: the toolbar's account
///      name and server come from the sign-in card that ran BEFORE this worker
///      (`login_ui::SignedInIdentity`) or, on a launch that showed no card, off the
///      `Account` on disk. Neither costs a process, so neither is a phase and
///      neither owes this budget anything.
///
/// Hence 90 + (30 + 11*10) = **230s**, down 30s again. Each shortening of this
/// number has been the same trade and it goes the same way: the seconds given
/// back were seconds the window spent refusing to give up on something whose
/// only consumer was a label, while losing this deadline's race costs the
/// whole sign-in.
///
/// Still deliberately generous where generosity is what is at stake: this is a
/// watchdog on a stage the user cannot leave by any other route, and a false
/// timeout on a slow machine throws away a healthy sign-in. Both remaining
/// phases are bounds on the WINDOW rather than on their subprocesses -- the
/// whole total is a budget the worker can overrun while `produce` runs on.
pub const WORKING_DEADLINE: Duration = Duration::from_secs(
    crate::bw_serve::BACKEND_OP_TIMEOUT.as_secs()
        + crate::bw_serve::READINESS_DEADLINE.as_secs()
        + READINESS_ATTEMPTS * crate::vault_bridge::READ_DEADLINE.as_secs(),
);

/// What the one window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The sign-in card over the flat backdrop -- `login_ui`'s frame.
    SignIn,
    /// The spinner -- `loading_ui`'s own body, so it is the same spinner the
    /// other windows show and not a second one that drifts.
    Working,
    /// The vault -- `vault_window`'s frame.
    Vault,
    /// **The code box** -- `second_factor_ui`'s card, over the same backdrop
    /// the sign-in card uses. Entered only when the server asked for a second
    /// factor, which it can only do AFTER the grant, which is why this is a
    /// stage between the card and the spinner rather than a field on the card.
    SecondFactor,
    /// **The API-key card** -- `api_key_ui`'s two steps, over the same backdrop
    /// the sign-in card uses. Reached from the sign-in card's link and from
    /// `second_factor_ui`'s unsupported-only message; it is a way of signing
    /// in, so it lives where signing in happens and is not a Preferences page.
    ApiKey,
}

/// What happened that could move the window on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Sign-in produced a session token.
    SignedIn,
    /// The background work finished and there is a vault to show.
    WorkReady,
    /// There is no vault to show: the work finished without one, OR the worker
    /// died without finishing, OR it has been longer than `WORKING_DEADLINE`
    /// and it is not coming. The window ends and
    /// `main` runs the recovery it has always run -- see
    /// `recover_from_failed_vault_wait`, which is why this is `Close` rather
    /// than a fourth stage that apologises.
    WorkFailed,
    /// **The vault reported a lost session** -- the Lock button, CTRL+L, the
    /// auto-lock timer, or a write that came back 401. The window does NOT go
    /// away for it: it shows the spinner while the teardown runs, which is the
    /// whole of the in-window lock. Caught as a refused close, because all
    /// three lock routes ask for one themselves.
    Locked,
    /// **The teardown reached the point only this thread can pass**: the old
    /// session is gone and the next step is a master password. The window
    /// shows the sign-in card, in place, instead of `main::reauthenticate`
    /// opening one of its own.
    TeardownDone,
    /// The sign-in worker reached `LoginOutcome::NeedsSecondFactor` and is now
    /// blocked holding the challenge, waiting for a
    /// `login_ui::SecondFactorCommand`.
    SecondFactorNeeded,
    /// The factor was accepted. From here the window is in exactly the state a
    /// password-only sign-in leaves it in.
    SecondFactorDone,
    /// The user backed out of the code box, or the challenge expired. The
    /// worker has dropped the challenge; the card is what comes next, because
    /// starting over means a new master password.
    SecondFactorAbandoned,
    /// The user chose to sign in with an API key -- from the sign-in card, or
    /// from the unsupported-only second-factor message.
    ApiKeyChosen,
    /// The API-key sign-in produced a session and a master key. From here the
    /// window is in exactly the state a password sign-in leaves it in.
    ApiKeyDone,
    /// The user backed out of the API-key card. Back to the sign-in card,
    /// because they still have an account to sign into.
    ApiKeyAbandoned,
}

/// **Which of two channels the startup host's working stage is draining.**
///
/// [`run`]'s working stage is entered TWICE once that host can survive a lock:
/// once after the first sign-in, where what it waits for is `prepare`'s result
/// coming down `work_rx`, and again after a lock, where what it waits for is
/// the teardown's steps coming through [`InWindowLock::answer_the_teardown`].
/// The two are different channels with different meanings, and a stage that
/// drained the wrong one would sit out the whole `WORKING_DEADLINE` behind a
/// ghosted close button.
///
/// **Written in exactly one place** -- the lock catch -- which is what makes
/// it a fact about the window's history rather than a flag anything can
/// disagree with. The stage is otherwise shared whole with the other host:
/// one refusal, one watchdog, one `Closing`, one `advance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkingOn {
    /// The first sign-in's `prepare`, on `work_rx`.
    TheFirstPreparation,
    /// A lock's teardown, on the step channel [`InWindowLock`] owns.
    TheLocksTeardown,
}

/// **The code stage's whole state**: what to ask for, and the two channel ends
/// it talks to the sign-in worker over.
///
/// There is no `Challenge` in here and there must not be one. The worker holds
/// it -- see `login_ui::complete_second_factor` -- and this struct lives inside
/// a frame closure that outlives the stage by the whole vault session.
struct SecondFactorStage {
    state: second_factor_ui::Prompt,
    commands: mpsc::Sender<login_ui::SecondFactorCommand>,
    troubles: mpsc::Receiver<second_factor_ui::Trouble>,
    /// Set once a trouble arrives that the stage cannot continue past -- an
    /// expired challenge, which is the one with nothing left on the worker to
    /// retry against.
    fatal: bool,
}

impl SecondFactorStage {
    fn new(session: login_ui::PromptSession) -> Self {
        Self {
            state: second_factor_ui::Prompt::new(session.request.providers),
            commands: session.commands,
            troubles: session.troubles,
            fatal: false,
        }
    }
}

/// **The API-key stage's whole state**: the form, and the three channel ends
/// it talks to its own worker over.
///
/// There is no client secret and no master password in here beyond the text
/// boxes themselves, which is as good as it gets: unlike the code stage's
/// `Challenge`, the credentials of this feature are *typed by the user*, so
/// the buffers have to live on the UI thread. What is contained instead is
/// their lifetime -- see `api_key_ui::ApiKeyForm`.
///
/// **The token end is a channel and not the login card's cell**, because this
/// stage has no login card: its worker is its own, and what it produces is a
/// `login_ui::DIRECT_REST_SESSION` sentinel sent once, after the `adopt` sink
/// has taken the `Authenticated`.
struct ApiKeyStage {
    state: api_key_ui::ApiKeyForm,
    commands: mpsc::Sender<api_key_ui::ApiKeyCommand>,
    reports: mpsc::Receiver<api_key_ui::ApiKeyReport>,
    token: mpsc::Receiver<String>,
}

impl ApiKeyStage {
    /// Starts the worker and returns the stage that talks to it.
    ///
    /// **The worker is this feature's own**, deliberately: it blocks on a
    /// human between two network calls while holding a `Session`, which is a
    /// shape `login_ui`'s `spawn_auth` has no room for. It is bounded exactly
    /// as the code stage's worker is -- an `Abandon` and a disconnected
    /// channel both end it, and ending it drops the session.
    fn start(direct: &login_ui::DirectRestLogin) -> Self {
        let (commands, command_rx) = mpsc::channel();
        let (report_tx, reports) = mpsc::channel();
        let (token_tx, token) = mpsc::channel();
        let account = api_key_ui::ApiKeyAccount {
            server_url: direct.server_url.clone(),
            email: direct.email.clone(),
            device_id: direct.device_id.clone(),
        };
        let adopt = direct.adopt.clone();
        std::thread::spawn(move || {
            if let Some(authenticated) = api_key_ui::run_api_key_sign_in(
                &api_key_ui::PRODUCTION_API_KEY,
                &account,
                &command_rx,
                &report_tx,
            ) {
                // **Sideways, on this thread**, exactly as the password
                // sign-in hands its own `Authenticated` over. The window is
                // told only that a session exists.
                adopt(authenticated);
                // **The sentinel, not an empty string.** `away_lock` is handed
                // `!token.is_empty()` as "is there a session at all", so an
                // empty token here would stop Win+L locking an unlocked vault.
                // See `login_ui::DIRECT_REST_SESSION`.
                let _ = token_tx.send(login_ui::DIRECT_REST_SESSION.to_string());
            }
        });
        Self { state: api_key_ui::ApiKeyForm::new(), commands, reports, token }
    }
}

/// Where an event leaves the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Show(Stage),
    Close,
}

/// The transition table.
///
/// A pure function and not a `match` written inline in the frame closure,
/// because the frame closure is the one thing in this feature no test can run:
/// `eframe::Frame` has no public constructor, so the closure cannot even be
/// called. Everything the window DECIDES lives here, where it can be checked;
/// what is left in the closure is drawing and wiring, and the wiring is pinned
/// by source position in `startup_window_tests`.
///
/// Total rather than exhaustive-with-`unreachable!()`: the pairs that cannot
/// happen (a `WorkReady` while the sign-in card is up) are no-ops rather than
/// panics, because the cost of getting that judgement wrong is the whole app
/// dying at launch and the benefit is nothing the log would not already say.
pub fn advance(stage: Stage, event: Event) -> Next {
    match (stage, event) {
        (Stage::SignIn, Event::SignedIn) => Next::Show(Stage::Working),
        (Stage::Working, Event::WorkReady) => Next::Show(Stage::Vault),
        (Stage::Working, Event::WorkFailed) => Next::Close,
        (Stage::Vault, Event::Locked) => Next::Show(Stage::Working),
        (Stage::Working, Event::TeardownDone) => Next::Show(Stage::SignIn),
        (Stage::SignIn, Event::SecondFactorNeeded) => Next::Show(Stage::SecondFactor),
        (Stage::SecondFactor, Event::SecondFactorDone) => Next::Show(Stage::Working),
        (Stage::SecondFactor, Event::SecondFactorAbandoned) => Next::Show(Stage::SignIn),
        (Stage::SignIn, Event::ApiKeyChosen) => Next::Show(Stage::ApiKey),
        (Stage::SecondFactor, Event::ApiKeyChosen) => Next::Show(Stage::ApiKey),
        (Stage::ApiKey, Event::ApiKeyDone) => Next::Show(Stage::Working),
        (Stage::ApiKey, Event::ApiKeyAbandoned) => Next::Show(Stage::SignIn),
        (stage, _) => Next::Show(stage),
    }
}

/// Why the working stage gave up on itself.
///
/// Carried rather than collapsed to a bare `Event::WorkFailed`, because the two
/// are the same decision reached for opposite reasons and the log line is the
/// only thing that will ever tell them apart in the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkFailure {
    /// The worker thread is gone without ever sending -- it panicked, or was
    /// otherwise torn down. `try_recv` says `Disconnected`, which it can only
    /// say once the closure has let go of its own sender.
    WorkerDied,
    /// The worker may well still be alive; the stage has simply been up longer
    /// than [`WORKING_DEADLINE`].
    Deadline,
}

impl WorkFailure {
    /// What to log. `&'static str` so this cannot become a formatting site that
    /// runs 12 times a second on the polling path.
    pub fn reason(self) -> &'static str {
        match self {
            WorkFailure::WorkerDied => {
                "the thread preparing the vault died without answering (it panicked); ending \
                 the setup stage so the startup recovery can run"
            }
            WorkFailure::Deadline => {
                "the vault backend did not finish starting within the setup stage's deadline; \
                 ending the stage so the startup recovery can run, rather than leaving a \
                 spinner up that has no ✕, no tray and no way out"
            }
        }
    }
}

/// What the working stage does when `try_recv` produced no work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkPoll {
    /// Nothing yet, and there is still time. Repaint and look again.
    KeepWaiting,
    /// The stage is over: `Event::WorkFailed`, for this reason.
    Failed(WorkFailure),
}

/// The channel half of the decision: a failed `try_recv` on its own.
///
/// **The bug this exists to make impossible:** the poll arm used to be
/// `Err(_) => request_repaint_after(..)`, which treats a dead worker exactly
/// like a busy one. A `Disconnected` is not "not yet" -- nothing will ever
/// arrive on that channel again, and the stage refuses every close, so treating
/// it as "not yet" is a spinner that spins until Task Manager. Pure and total so
/// it can be asserted directly; `TryRecvError` is `Copy` and has two variants,
/// both spelled out.
pub fn work_channel_poll(err: mpsc::TryRecvError) -> WorkPoll {
    match err {
        mpsc::TryRecvError::Empty => WorkPoll::KeepWaiting,
        mpsc::TryRecvError::Disconnected => WorkPoll::Failed(WorkFailure::WorkerDied),
    }
}

/// The clock half: how long the stage has been up.
///
/// A live worker that never answers -- `bw sync` on a hung network, the case
/// `BACKEND_OP_TIMEOUT` exists for elsewhere -- keeps the channel open forever,
/// so `work_channel_poll` alone would still spin. This is the bound that does
/// not depend on the worker being well behaved at all.
pub fn work_deadline_poll(elapsed: Duration) -> WorkPoll {
    if elapsed >= WORKING_DEADLINE {
        WorkPoll::Failed(WorkFailure::Deadline)
    } else {
        WorkPoll::KeepWaiting
    }
}

/// Both halves, in the order the closure needs them: a dead worker is reported
/// as a dead worker even if the deadline happens to have passed too, because
/// "it panicked" and "it is slow" call for different investigations.
///
/// This is what the frame closure calls, once, so that deleting the call is a
/// deletion of the whole watchdog rather than of one half of it -- and so that
/// the closure holds no `if` of its own about any of this.
pub fn poll_working(err: mpsc::TryRecvError, elapsed: Duration) -> WorkPoll {
    match work_channel_poll(err) {
        WorkPoll::Failed(why) => WorkPoll::Failed(why),
        WorkPoll::KeepWaiting => work_deadline_poll(elapsed),
    }
}

/// **Ask this window to close, and stand the refusal down first.**
///
/// A function rather than two lines in the frame closure because the two lines
/// are not independent and the second one is invisible to every test that
/// checks the first. `closing.decide()` on its own leaves the window exactly as
/// unleaveable as the bug: the stage stops ending itself, the ✕ is still
/// `Disabled`, and only Alt+F4 gets through. `send_viewport_cmd` on its own is
/// worse -- the refusal below cancels the window's own exit. Here they cannot be
/// separated, and `the_stage_ending_itself_actually_asks_the_window_to_close`
/// runs this against a real `egui::Context` and reads the command back out.
///
/// The flag is set BEFORE the command deliberately: eframe reports this very
/// command back as a `close_requested` on a later frame, while `Stage::Working`
/// is still the stage being drawn.
fn close_this_window(ctx: &egui::Context, closing: &mut Closing) {
    closing.decide();
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// **The working stage's refusal to be closed by anything but itself.**
///
/// The ✕ is drawn `Disabled` and registers no interaction, so this is about the
/// routes that do not go through the chrome at all -- Alt+F4 and the system
/// menu. Refusing them keeps the `bw serve` the worker is holding off the port
/// the recovery needs.
///
/// Returns whether it actually refused, so a test can tell "declined to refuse"
/// from "was never asked" -- two states that are identical in the viewport
/// output when no command is sent.
fn refuse_close_while_working(ctx: &egui::Context, closing: Closing) -> bool {
    if closing.decided() || !ctx.input(|i| i.viewport().close_requested()) {
        return false;
    }
    log::info!(
        "the single window was asked to close while the vault backend was still starting; \
         refusing, so the backend it is holding is not orphaned on the port the recovery needs"
    );
    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
    true
}

/// What gets logged when the stage gives up, as a value rather than as a
/// `log::error!` the tests cannot see.
///
/// Split out so [`WorkFailure::reason`] is on a path a test can run. Folded into
/// the `log::error!` it used to be, the two reasons could be replaced by one
/// fixed string with every test green -- `assert_ne!(WorkerDied.reason(),
/// Deadline.reason())` would then be a true statement about two functions
/// nothing called, since both variants reach the same `Event::WorkFailed` and
/// the same `Next::Close` and the log line is their only user-visible
/// difference.
fn give_up_message(why: WorkFailure, elapsed: Duration) -> String {
    format!("{} (after {elapsed:?})", why.reason())
}

/// **What a `WorkPoll::Failed` does to the window**, whole: name the reason,
/// take the transition, and -- only if the transition really is out of the
/// window -- close it.
///
/// `advance(Stage::Working, Event::WorkFailed)` is spelled here rather than in
/// the closure so that it is under test. Swapped to `Event::WorkReady` this
/// returns `Next::Show(Stage::Vault)` and sends nothing: a `Vault` stage whose
/// `vault_fn` is `None`, which the `Vault` arm draws as a permanently blank
/// window. That is a worse outcome than the bug and it used to be one token
/// away.
fn give_up_working(
    ctx: &egui::Context,
    closing: &mut Closing,
    why: WorkFailure,
    elapsed: Duration,
) -> Next {
    log::error!("{}", give_up_message(why, elapsed));
    let next = advance(Stage::Working, Event::WorkFailed);
    if let Next::Close = next {
        close_this_window(ctx, closing);
    }
    next
}

/// **Whether the working stage has already decided to end**, as a type rather
/// than as a `bool` a single token can invert.
///
/// The value the stage starts on is load-bearing twice over, and neither use is
/// visible from outside the frame closure, which no test can call. Started at
/// "already decided", `refuse_close_while_working` returns on its first branch
/// forever -- the stage refuses NOTHING, so an Alt+F4 or a system-menu close
/// during `bw serve`'s startup is honoured and strands a listening backend on
/// the port the recovery needs -- and the closure's drain guard never opens, so
/// the worker's answer is never taken: the vault never appears, the watchdog
/// never runs, and the spinner spins forever behind a ghosted close control
/// with no tray icon and no Quit item anywhere in the process. That is the
/// originally reported bug, strictly worse, and as a bare `bool` it was one
/// token away with the whole suite green.
///
/// So the field is private to this module: [`Closing::not_yet`] is the only way
/// to make one and [`Closing::decide`] the only way to move one. The starting
/// value is therefore something a test can CALL -- see
/// `the_stage_starts_out_refusing_every_close_and_still_draining_the_worker` --
/// rather than a literal inside a closure a test can only read.
mod closing {
    /// Constructed only by [`Closing::not_yet`]. The field is private so that
    /// `= true` cannot be written at a call site at all.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Closing(bool);

    impl Closing {
        /// What the working stage starts on: nothing has asked to close yet, so
        /// every close that arrives belongs to somebody else.
        pub const fn not_yet() -> Self {
            Self(false)
        }

        /// Whether the stage has decided to end itself.
        pub const fn decided(self) -> bool {
            self.0
        }

        /// Record that it has. Reached from `close_this_window` and nowhere
        /// else, which is counted by
        /// `the_refusal_starts_armed_and_is_stood_down_in_exactly_one_place`.
        pub fn decide(&mut self) {
            self.0 = true;
        }
    }
}

use closing::Closing;

/// What one run of the single window produced.
pub struct StartupOutcome<P> {
    /// The session token sign-in produced. `None` means the user closed the
    /// window on the card instead -- the same fact `login_ui::
    /// run_login_flow_for` reports with `None`, and it costs the same thing.
    pub token: Option<String>,
    /// **Whose account the sign-in in this window was for**, learned from the
    /// login form rather than from a `bw status` spawn.
    ///
    /// This is what replaced the startup `bw status`. `main` mints a
    /// first-install account with an EMPTY email -- nobody has signed in yet,
    /// so there is nothing to record -- and until the sign-in that this
    /// window runs, nothing on this machine knows the address. The spawn used
    /// to be how it was learned afterwards; this is how it is learned
    /// *during*, at no cost. `main` runs it through
    /// `learn_active_account_details`, behind the same account-id guard the
    /// prefetch used.
    ///
    /// `None` means no sign-in succeeded in this window, which is either a
    /// closed card (so [`Self::token`] is `None` too) or a launch that
    /// resumed a stored session without showing one (so the account is
    /// already named).
    pub identity: Option<crate::login_ui::SignedInIdentity>,
    /// Whatever the caller's `prepare` returned. `None` means the window ended
    /// before the work landed, which after [`run`] returns can only be a
    /// sign-in the user abandoned.
    pub prepared: Option<P>,
    /// The vault session's outcome -- lock, re-auth, Preferences, account
    /// switch, or a plain close. `Some` **only if the vault stage was actually
    /// entered**, which is what makes this the reachability evidence: a
    /// `None` here on a launch that signed in successfully means the user was
    /// dropped to the tray without their vault, which is precisely the half of
    /// the report that was never about window count.
    pub vault: Option<vault_window::VaultWindowResult>,
    /// Every stage the window actually PAINTED, in order, first entry first.
    ///
    /// Recorded because "the transition table is correct" and "the vault is
    /// ever shown" are different claims, and this codebase has shipped the
    /// first without the second more than once -- three functions at a time,
    /// on one occasion. `main` logs it, so a launch that never reached
    /// `Vault` says so in the log rather than being something a user has to
    /// notice and report.
    pub stages: Vec<Stage>,
    /// **Whether this window TORE ITS SESSION DOWN**, which is a different
    /// question from [`VaultSessionOutcome::relocked`] and must not be
    /// confused with it. `relocked` answers "is the session down AND NOT
    /// BACK" -- a successful rebuild CLEARS it. This one answers "did a lock
    /// in this window ever start a teardown", and a rebuild does not clear
    /// it, because the thing the caller needs it for is the opposite
    /// question: `main`'s post-window `engine.rebuild` replays a snapshot of
    /// the match engine taken BEFORE this window opened, and a teardown --
    /// rebuilt or not -- has since rewritten that engine. Replayed over a
    /// successful rebuild it reverts the repopulate; replayed over a declined
    /// sign-in it re-arms autofill against a vault the user just locked,
    /// which is exactly what `stand_down_after_unlock` had disarmed.
    pub tore_the_session_down: bool,
    /// **Whether a lock in this window found its teardown ALREADY SPENT**
    /// -- the second lock of one startup session.
    ///
    /// Not a weaker [`Self::tore_the_session_down`]: the two are never both
    /// true of the same lock, and this one means the exact opposite of it.
    /// A lock that tore nothing down leaves the session live -- `bw serve`
    /// still holding it, the item cache still full, autofill still armed --
    /// while the window has already ended the vault frame and cleared
    /// [`Self::token`]. Without this flag `main` sees only the missing token,
    /// takes its "closed without a session" branch, and calls
    /// `std::process::exit(1)` with no dialog: the user presses Lock a
    /// second time and the app disappears without a word.
    ///
    /// **The caller owes this flag a real teardown**, not just a message.
    /// See `main`'s `the_second_lock_takes_the_session_down_and_says_so`.
    pub locked_without_a_teardown: bool,
}

/// **The one place this module puts an OS window on the screen**, and the one
/// place it asks for the foreground.
///
/// Both hosts go through it, and that is load-bearing rather than tidy.
/// `foreground::tests::every_window_this_crate_opens_asks_to_be_brought_to_the_front`
/// counts this file's eframe-launch sites and the raise calls beside them and
/// requires them to be one apiece -- a claim worth making only while there
/// really is one site. **Neither needle is spelled out in this doc**: that test
/// counts over the raw source, so a comment naming what it looks for would
/// inflate its count and it would be guarding its own prose.
/// A second host with its own copy of this block would have been a second
/// window-opening site, a second first-frame styling pass, and a second chance
/// to forget the raise; `app_window` would have had to be relisted as opening
/// two windows, which is the strictly weaker statement.
///
/// **The first frame draws nothing.** egui applies a new font set at the START
/// of the next frame, not the one that calls `set_fonts` -- drawing
/// Archivo-styled text in this same frame would look up a family that does not
/// exist yet and panic. The OS window does exist by this first painted frame
/// (the same hook `round_window_corners` uses), which is why the styling is
/// here -- and why both sub-frames are built `pre_styled`: a vault frame
/// styling, revealing or raising the window again would yank forward a window
/// the user may have deliberately sent behind something while `bw serve`
/// started.
///
/// **The raise is one frame further down, and no longer in that block.** The
/// window is created `with_visible(false)` -- see `the_vault_windows_viewport`
/// and `crate::window_host::Reveal` -- and `foreground::pick` skips invisible
/// windows, so a raise on the styling frame would be searching for a window
/// Windows has not been asked to show yet and would find nothing. Existing and
/// being visible are two different hooks; the corner preference wants the
/// first, the raise wants the second.
/// **The viewport every host in this module opens, which is the VAULT
/// window's.**
///
/// A function and not thirty lines inside one host, because two hosts now open
/// a window that has to arrive where the vault will be: [`run`], whose first
/// stage is the sign-in card, and [`run_from_working`], whose first stage is
/// the spinner. Two hand-written copies of this would be two chances for one of
/// them to open at the login window's size and then jump when the vault frame
/// replaces the card -- which is the whole of what "one window" means to the
/// user. It is not a window count: it is nothing moving.
///
/// The placement is read the way the vault window reads it, by calling its own
/// `initial_placement`, so the size and position are the SAME numbers the vault
/// would have opened with on its own -- including the geometry the user last
/// dragged this window to. The vault's geometry wins over the spinner's because
/// the spinner is the transient stage: a window sized for a spinner would have
/// to grow into the vault, and there is no size at which an item list looks
/// right in 360x220.
///
/// `with_resizable(true)` is inert on its own under `with_decorations(false)` --
/// the grabbable edges are painted by `login_ui::draw_resize_handles`, which the
/// vault frame calls and neither the login card nor the spinner does. So the
/// window is un-resizable while the first stage is up and resizable once the
/// vault arrives, with no viewport command needed to switch: the affordance is
/// drawn or it is not.
fn the_vault_windows_viewport() -> eframe::NativeOptions {
    let placement = vault_window::initial_placement(
        crate::settings::default_path()
            .as_deref()
            .and_then(|path| crate::settings::Settings::load(path).vault_window),
        &login_ui::monitor_work_areas(),
    );
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([placement.width as f32, placement.height as f32])
        .with_resizable(true)
        .with_min_inner_size([
            crate::settings::MIN_VAULT_WINDOW_SIZE.0 as f32,
            crate::settings::MIN_VAULT_WINDOW_SIZE.1 as f32,
        ])
        .with_decorations(false)
        // **The same two flags `vault_window::build_frame_with_search` sets,
        // and for the same two reasons** -- because this window BECOMES that
        // window, and the third stage it shows is `vault_window::build_frame`'s
        // own UI. Whatever the vault window can open from a frame closure, this
        // one can open too, and design 6b's region overlay is that.
        //
        // `with_transparent(true)`: `eframe` decides the GL config's alpha
        // capability once, at startup, from the ROOT viewport -- so a child
        // viewport asking for transparency later is refused, and the overlay
        // that should dim the desktop is cleared to near-black instead. The
        // cost to this window is nothing, because `run_the_one_window` paints
        // its own background on every frame.
        //
        // `with_visible(false)`: the white box the user watched blink through
        // three windows at startup is Windows showing a new window with its own
        // background while the GL context and the font atlas come up. This one
        // is shown by `window_host::Reveal` once it has painted something.
        .with_transparent(true)
        .with_visible(false)
        .with_icon(theme::window_icon());
    if let Some((x, y)) = placement.position {
        viewport = viewport.with_position([x as f32, y as f32]);
    }
    eframe::NativeOptions { viewport, ..Default::default() }
}

fn run_the_one_window(
    options: eframe::NativeOptions,
    mut draw: impl FnMut(&mut egui::Ui, &mut eframe::Frame) + 'static,
) {
    let mut styled = false;
    // This host opens its own window, and `the_vault_windows_viewport` opens it
    // hidden -- so this host is the one that shows it. The frame closures it
    // hands `draw` are all built `pre_styled`, and their own `Reveal`s are
    // inert for exactly that reason. See `crate::window_host::Reveal`.
    let mut window_reveal = crate::window_host::Reveal::hidden();
    // **`window_host::run_ui_native`, not `eframe`'s.** One difference: the app
    // clears to nothing instead of to `epi::App::clear_color`'s near-black
    // default. The vault stage this window ends up showing can open design 6b's
    // region overlay as a child viewport, and a child viewport is cleared with
    // its app's colour -- a near-black clear there is a black screen where a
    // dimmed desktop should be. See `crate::window_host`.
    let _ = crate::window_host::run_ui_native(WINDOW_TITLE, options, move |ui, frame| {
        // **EVERY frame.** With a transparent clear, an unpainted pixel is a
        // see-through pixel; this window's opacity is now this window's own
        // doing. Hoisted above the guard so the one call covers the first
        // frame -- which paints this and nothing else, because egui makes a new
        // font set live only at the start of the following frame -- and every
        // frame after it. See `theme::paint_window_background`.
        theme::paint_window_background(ui);
        if !styled {
            theme::apply(ui.ctx());
            login_ui::round_window_corners(WINDOW_TITLE);
            styled = true;
            ui.ctx().request_repaint();
            return;
        }
        // **The raise moved out of the `!styled` block**, because the window is
        // created hidden and `foreground::pick` skips invisible windows: on the
        // styling frame there is nothing for a raise to find. `advance` asks to
        // be shown on the first frame that paints real content and answers
        // `true` on the next one. See `foreground`: a refusal from Windows
        // flashes the taskbar button rather than being ignored.
        if window_reveal.advance(ui.ctx()) {
            let _ = foreground::raise_window(WINDOW_TITLE);
        }
        draw(ui, frame);
    });
}

/// **How far a lock has actually GOT**, as one ordered value.
///
/// This was two independent `bool` fields, `worker_started` and
/// `teardown_reported`, and three consecutive reviews found the same class of
/// defect on them. The guards pinned WHERE each `= true` is written -- first
/// by byte distance, then by adjacency -- and nothing pinned that it STAYS
/// written. Both of these were measured green across the whole suite:
///
/// * `self.teardown_reported = false;` appended to the `NeedsSignIn` arm. The
///   arm's write is still its first statement, the count is still two, the
///   rule and its table and the call-site pin are untouched -- and a worker
///   that reported a step and then died has its teardown RETRACTED, so `main`
///   runs a second teardown of a session already dismantled.
/// * `self.worker_started = false;` appended to the lock catch, below the
///   `spawn < started < claim` ordering the position pin measures. The
///   retraction then never fires: `relocked` stays true, `main` skips its own
///   recovery, and a worker that died having torn nothing down leaves the
///   vault showing "locked" with `bw serve` still holding the session. That
///   is the v0.5.0 defect verbatim.
///
/// A third positional pin would not have caught either, because neither moves
/// anything the position pins look at. So the two facts are ONE value with an
/// ORDER on it; a lock only ever moves forward along that order
/// ([`lock_reach_after`], a pure total function with its own exhaustive table,
/// for the same reason [`session_torn_down`] and [`retracts_the_teardown`]
/// are); and the value is kept in [`lock_stage::LockStage`], whose field is
/// private to a module the rest of this file is not inside. `= false` in any
/// spelling -- a literal, a `match` arm, `std::mem::replace`, a shadowing
/// binding -- is a TYPE ERROR rather than a silent regression, and the one
/// remaining wrong write that still compiles has to name `LockStage::fresh`
/// out loud, which `the_lock_reach_is_not_assignable_only_advanceable` bans.
///
/// The order is not an arrangement of convenience. A step can only be reported
/// by a worker, and a worker only exists if the spawn returned, so
/// `StepReported` implies `WorkerStarted` in the code as much as in the
/// ordering. [`retracts_the_teardown`] keeps all eight rows of its own table;
/// two of them are merely states this value cannot be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockReach {
    /// No lock has been caught in this window yet, or the one that was caught
    /// found its `FnOnce` teardown already spent and started nothing.
    Nothing,
    /// The lock arm spawned the teardown worker. A THREAD EXISTS; nothing is
    /// yet known to have been torn down, which is the whole reason
    /// [`retracts_the_teardown`] exists.
    WorkerStarted,
    /// The worker reported one of its two steps, so the teardown really did
    /// get underway and must not be retracted.
    StepReported,
}

/// **A lock never un-reaches what it reached.**
///
/// The later of the two, always -- so no call, wherever it is written and
/// whatever it is passed, can move a lock backwards. That is the property the
/// two `bool` fields did not have and could not be given: every `= false` this
/// file's reviews found was a legal write of a legal value.
///
/// Total and pure, with a nine-row table in
/// `a_lock_only_ever_reaches_further`, because a rule this small written
/// inline is exactly what the two inversions of [`retracts_the_teardown`]'s
/// condition proved cannot be trusted to a source pin.
pub fn lock_reach_after(before: LockReach, reached: LockReach) -> LockReach {
    if reached > before {
        reached
    } else {
        before
    }
}

/// **The only place a [`LockReach`] can be kept**, and the reason the wrong
/// value is unrepresentable rather than merely unpinned.
///
/// A private field in a CHILD module: privacy in Rust reaches the defining
/// module and its descendants, and the rest of this file is neither. So
/// outside these few lines there is no expression at all that lowers a stage
/// -- `self.stage.0 = ..` does not compile, and `self.stage = false` does not
/// typecheck. The only mutation reachable from [`InWindowLock`] is
/// [`LockStage::reached`], which routes through [`lock_reach_after`].
mod lock_stage {
    use super::LockReach;

    /// The lock's progress. Deliberately NOT `Clone`, `Copy` or `Default`: a
    /// copy is a stage that can go stale, and a `Default` is a second way to
    /// spell "back to the beginning" without naming it.
    #[derive(Debug)]
    pub struct LockStage(LockReach);

    impl LockStage {
        /// A window that has not locked. Called ONCE, in
        /// [`super::InWindowLock::new`], and banned everywhere else by
        /// `the_lock_reach_is_not_assignable_only_advanceable`.
        pub fn fresh() -> Self {
            Self(LockReach::Nothing)
        }

        /// Records that the lock got this far. Monotone by construction.
        pub fn reached(&mut self, reached: LockReach) {
            self.0 = super::lock_reach_after(self.0, reached);
        }

        /// A teardown worker thread was spawned. See
        /// [`super::retracts_the_teardown`], which is the only reader.
        pub fn worker_started(&self) -> bool {
            self.0 >= LockReach::WorkerStarted
        }

        /// The worker reported at least one of its two steps.
        pub fn teardown_reported(&self) -> bool {
            self.0 >= LockReach::StepReported
        }
    }
}

use lock_stage::LockStage;

/// **The lock's touch points, in one value, for both hosts.**
///
/// [`run_from_vault`] catches the lock today; [`run`] has to catch the same
/// one when the startup window learns to survive it. The sequence -- cancel
/// the frame's own close, end the pre-lock session through `finish`, start the
/// teardown worker, answer its two steps, rebuild, and route every write of
/// `relocked` through [`session_torn_down`] -- is the most heavily guarded in
/// this module, and a second copy of it inside the startup host is exactly the
/// move the recorded design rejects by name. Both hosts already share
/// [`run_the_one_window`]; this is that argument one level in.
///
/// **A value rather than a handful of free functions**, because the state the
/// sequence turns on has to survive between frames and must not be writable
/// from anywhere else: the two `FnOnce` closures (see [`run_from_vault`]'s
/// floor note on what a second lock in one session costs), the two channels,
/// and the two flags the retraction is decided from. `worker_started` and
/// `teardown_reported` are private and are each written in exactly one arm --
/// which is what `the_retraction_asks_the_rule_rather_than_deciding_it_inline`
/// pins, both count and position, over this body.
///
/// **The three `Rc` cells are the HOST's, cloned in.** The host reads them
/// after the event loop returns, which is the only way anything gets out of an
/// eframe update closure. This value is moved INTO that closure and never
/// comes back, so the tail is [`finish_the_locked_session`] over the host's
/// own clones rather than a method here.
struct InWindowLock<T, B> {
    /// The teardown, taken by the first lock. `None` afterwards, which is what
    /// makes the second lock of one session report
    /// [`LockProgress::TeardownAlreadySpent`] rather than claim a worker.
    teardown: Option<T>,
    /// The rebuild, taken by [`TeardownStep::Finished`].
    rebuild_vault: Option<B>,
    /// **The worker gets the ONLY sender.** Cloned into the thread instead,
    /// this side would hold a sender that never sends and never drops, so a
    /// worker that panicked mid-teardown would answer `Empty` forever -- and
    /// the working stage refuses every close. `try_recv` says `Disconnected`
    /// only because nothing is kept here.
    step_tx: Option<mpsc::Sender<TeardownStep>>,
    step_rx: mpsc::Receiver<TeardownStep>,
    /// The other direction: the master password the card produces. In an
    /// `Option` so that LEAVING the sign-in card without a token drops it --
    /// the worker's own `recv` then fails, which is how a user who closes the
    /// window on the card reaches the declined arm instead of blocking a
    /// thread on a password that is never coming.
    token_tx: Option<mpsc::Sender<String>>,
    token_rx: Option<mpsc::Receiver<String>>,
    /// **The two facts that turn "a thread was spawned" into "the teardown
    /// actually got underway".** `teardown` is `FnOnce`, so at most one worker
    /// ever starts in one window's life and these need no per-lock reset. See
    /// [`LockProgress::TeardownNeverRan`], which is what the pair is read into.
    ///
    /// **One ordered value and not two `bool`s**, so that no write anywhere
    /// can un-report a step or un-start a worker: see [`LockReach`] for the
    /// two measured survivors that shape cost, and
    /// [`lock_stage::LockStage`] for why lowering it does not compile.
    stage: LockStage,
    /// **What the last caught lock DID**, for the host that has to tell
    /// the two apart.
    ///
    /// `teardown.is_none()` cannot answer this: the FIRST lock takes the
    /// `FnOnce` too, so from the frame after it the field reads exactly the
    /// same as it does for a second lock that found nothing to take. The
    /// answer therefore has to be recorded at the moment the take is
    /// attempted, which is the one place the two are distinguishable.
    ///
    /// `None` until a lock is caught at all. Read only through
    /// [`InWindowLock::the_teardown_was_already_spent`].
    caught: Option<LockProgress>,
    /// The PRE-LOCK session's outcome, written by the lock catch and read by
    /// the rebuild and by [`finish_the_locked_session`].
    result: Rc<RefCell<Option<vault_window::VaultWindowResult>>>,
    relocked: Rc<RefCell<bool>>,
    vault_handles: Rc<RefCell<Option<vault_window::VaultFrameHandles>>>,
}

impl<T, B> InWindowLock<T, B>
where
    T: FnOnce(&mpsc::Sender<TeardownStep>, mpsc::Receiver<String>) + Send + 'static,
    B: FnOnce(
        Option<crate::settings::Settings>,
    ) -> Option<(vault_window::VaultFrameFn, vault_window::VaultFrameHandles)>,
{
    /// Both channels are made HERE and not by the host, so neither host can
    /// wire them to each other's ends.
    fn new(
        teardown: T,
        rebuild_vault: B,
        result: Rc<RefCell<Option<vault_window::VaultWindowResult>>>,
        relocked: Rc<RefCell<bool>>,
        vault_handles: Rc<RefCell<Option<vault_window::VaultFrameHandles>>>,
    ) -> Self {
        let (step_tx, step_rx) = mpsc::channel::<TeardownStep>();
        let (token_tx, token_rx) = mpsc::channel::<String>();
        Self {
            teardown: Some(teardown),
            rebuild_vault: Some(rebuild_vault),
            step_tx: Some(step_tx),
            step_rx,
            token_tx: Some(token_tx),
            token_rx: Some(token_rx),
            stage: LockStage::fresh(),
            caught: None,
            result,
            relocked,
            vault_handles,
        }
    }

    /// **The lock catch**, called from either host's vault stage every frame.
    ///
    /// The vault frame asks for the close itself on all three lock routes (the
    /// account menu's Lock, CTRL+L, and the auto-lock timer), so the lock
    /// arrives as a close with the flag already set -- which is why no lock
    /// site needed editing for this feature.
    ///
    /// Answers whether the lock was caught. The caller's only remaining job is
    /// the stage transition, which is the machine's and not the lock's.
    fn catch_the_lock(
        &mut self,
        ctx: &egui::Context,
        vault_fn: &mut Option<vault_window::VaultFrameFn>,
    ) -> bool {
        let lost = self.vault_handles.borrow().as_ref().is_some_and(|h| h.lost_session());
        match vault_close(ctx.input(|i| i.viewport().close_requested()), lost) {
            // Nothing to do, and deliberately spelled out rather than folded
            // into a `_`: "no close" and "a close we honour" are the two
            // answers that must NOT keep the window, and a wildcard here would
            // swallow a fourth answer added later.
            VaultClose::Ignore | VaultClose::LetGo => false,
            VaultClose::Lock => {
                // The window's own exit, cancelled. Without this the vault
                // frame's `ViewportCommand::Close` is honoured and the window
                // goes -- which is the blink.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                // **This vault session ends here**, the way every vault
                // session ends: `finish` persists the geometry and reads the
                // outcome cells. Read NOW, because the frame that reported the
                // lock is about to be dropped and replaced -- and its
                // `edited_settings` is a visit to the gear that would
                // otherwise be silently lost.
                let ended = self.vault_handles.borrow_mut().take();
                if let Some(handles) = ended {
                    *self.result.borrow_mut() = Some(handles.finish());
                }
                *vault_fn = None;
                // THE TEARDOWN GOES TO A THREAD, for the reason [`run`]'s
                // `prepare` does: it stops and restarts `bw serve`, which is
                // seconds at best, and run here it would freeze the window on
                // the very frame that is supposed to start showing the
                // spinner.
                //
                // **`relocked` is set from whether the worker ACTUALLY
                // STARTED, not from having reached this arm.** The difference
                // is the second lock of one session: the closures are
                // `FnOnce`, so `teardown.take()` answers `None` there and
                // nothing is torn down. Set unconditionally, this flag would
                // tell the caller "the teardown has already run" about a lock
                // that tore nothing down, and the caller -- whose whole use
                // for it is to SKIP its own recovery -- would skip the only
                // teardown that lock was ever going to get. The vault would
                // report itself locked with the cache still full and
                // `bw serve` still holding a live session, which is the v0.5.0
                // defect in a new place and invisible to every test that
                // cannot run a frame.
                let progress = self.claim_the_teardown();
                let was = *self.relocked.borrow();
                *self.relocked.borrow_mut() = session_torn_down(was, progress);
                true
            }
        }
    }

    /// **Claiming the teardown, and RECORDING which of the two happened.**
    ///
    /// Lifted out of [`Self::catch_the_lock`] without a behaviour change,
    /// for one reason: `catch_the_lock` cannot be called from a test (it
    /// needs a live frame reporting a close), and the property this method
    /// carries is the one the second-lock finding is about. Called twice,
    /// it must answer differently -- and until it could be called at all,
    /// nothing in this crate said so.
    ///
    /// **The recording is the load-bearing line.** The host has to send a
    /// spent-teardown lock somewhere other than the working stage, and it
    /// cannot derive that from `self.teardown`: the FIRST lock takes the
    /// `FnOnce` too, so from the frame after it the field reads exactly the
    /// same. Latching the first answer instead of writing each one --
    /// `self.caught.or(Some(progress))` -- restores the silent exit whole,
    /// and it was measured green across the entire suite before
    /// `a_second_claim_reports_the_teardown_spent_and_so_does_a_third`
    /// existed.
    fn claim_the_teardown(&mut self) -> LockProgress {
        let progress = if let (Some(teardown), Some(step_tx), Some(token_rx)) =
            (self.teardown.take(), self.step_tx.take(), self.token_rx.take())
        {
            std::thread::spawn(move || {
                let step_tx = step_tx;
                teardown(&step_tx, token_rx);
            });
            self.stage.reached(LockReach::WorkerStarted);
            LockProgress::TeardownStarted
        } else {
            LockProgress::TeardownAlreadySpent
        };
        self.caught = Some(progress);
        progress
    }

    /// **Did the lock just caught find its `FnOnce` teardown already
    /// spent** -- the second lock of one session.
    ///
    /// Answers about the LAST catch and nothing else, so it is only
    /// meaningful on the frame [`Self::catch_the_lock`] answered `true`.
    /// `false` before any lock, which is the answer that keeps every
    /// non-lock frame on the ordinary path.
    ///
    /// **Why a host needs it.** A lock that tore nothing down must not be
    /// sent into the working stage: there is no worker, so the step channel
    /// is `Disconnected` from the first poll, the stage gives up, and the
    /// window closes having cleared the token -- which on the startup host
    /// is `main`'s no-session branch and a bare `exit(1)` with no dialog.
    /// See the startup arm below.
    fn the_teardown_was_already_spent(&self) -> bool {
        self.caught == Some(LockProgress::TeardownAlreadySpent)
    }

    /// The card produced a master password; down the channel the worker is
    /// blocked on. The frame thread only ever draws -- it is the worker that
    /// authenticates and starts the backend.
    fn hand_over_the_token(&self, produced: String) {
        if let Some(token_tx) = self.token_tx.as_ref() {
            let _ = token_tx.send(produced);
        }
    }

    /// **Both of the teardown's steps**, answered from either host's working
    /// stage. `Err` is the channel's own answer, handed straight back for
    /// [`poll_working`] -- not swallowed here, because the watchdog is the
    /// stage's and is shared with the startup host.
    fn answer_the_teardown(
        &mut self,
        vault_fn: &mut Option<vault_window::VaultFrameFn>,
    ) -> Result<Event, mpsc::TryRecvError> {
        match self.step_rx.try_recv() {
            Ok(TeardownStep::NeedsSignIn) => {
                self.stage.reached(LockReach::StepReported);
                log::info!(
                    "the lock's teardown is done and the vault needs a master password; \
                     showing the sign-in card in the window that is already open"
                );
                Ok(Event::TeardownDone)
            }
            Ok(TeardownStep::Finished) => {
                self.stage.reached(LockReach::StepReported);
                // Dropped here rather than left alive for the rest of the
                // window: the worker is finished, and a sender this side keeps
                // would stop the channel ever reporting `Disconnected` again.
                self.token_tx = None;
                // The gear visit the PRE-LOCK session produced -- read out of
                // the cell the lock catch's `finish` wrote, and cloned rather
                // than borrowed across the call because `build` is a caller's
                // closure and this cell is alive for the rest of the window.
                // `main` has not written `settings.json` yet, so this is the
                // only place the rebuilt vault can learn the new policy.
                let edited_before_lock =
                    self.result.borrow().as_ref().and_then(|before| before.edited_settings.clone());
                let built = self.rebuild_vault.take().and_then(|build| build(edited_before_lock));
                // **The session is LIVE again on the `Some` arm, so the
                // teardown stops being outstanding there and only there.**
                // Left set through a rebuild, a session that locked, signed
                // back in and was then locked AGAIN would tell the caller a
                // teardown had run when the second lock's `FnOnce` teardown
                // was already spent -- and that lock would be honoured by
                // nobody.
                let (event, progress) = match built {
                    Some((rebuilt, handles)) => {
                        *vault_fn = Some(rebuilt);
                        *self.vault_handles.borrow_mut() = Some(handles);
                        (Event::WorkReady, LockProgress::VaultRebuilt)
                    }
                    None => (Event::WorkFailed, LockProgress::RebuildFailed),
                };
                let was = *self.relocked.borrow();
                *self.relocked.borrow_mut() = session_torn_down(was, progress);
                Ok(event)
            }
            // **Not `Err(_) =>` folded in above.** The kinds are the
            // watchdog's to tell apart, and this arm exists only to hand the
            // error on unchanged.
            Err(err) => Err(err),
        }
    }

    /// **The worker died having reported NOTHING.**
    ///
    /// `relocked` was set from the spawn returning, which says a thread exists
    /// and not that the teardown ran; if the frame thread's forwarding of the
    /// two channel ends never arrived, or the worker panicked before it asked
    /// for the master password, nothing was drained, stopped or cleared.
    /// Retract the claim here so the caller runs the recovery that is now the
    /// only teardown this lock will get.
    ///
    /// The CONDITION is not spelled out here. It was, and two one-token
    /// inversions of it were measured green across the whole suite -- so it is
    /// [`retracts_the_teardown`], a pure function with an exhaustive table,
    /// for the same reason [`session_torn_down`] is. Its doc carries why each
    /// of the three inputs is load-bearing, `Deadline` included.
    fn retract_if_the_teardown_never_ran(&mut self, why: WorkFailure) {
        if retracts_the_teardown(why, self.stage.worker_started(), self.stage.teardown_reported()) {
            log::error!(
                "the lock's teardown worker ended without ever reporting a step, so nothing \
                 was torn down; the session is reported as still live and the caller's own \
                 lock recovery runs"
            );
            let was = *self.relocked.borrow();
            *self.relocked.borrow_mut() = session_torn_down(was, LockProgress::TeardownNeverRan);
        }
    }
}

/// **The tail of a session that may have locked**, shared by both hosts for
/// the same reason the catch is.
///
/// The vault frame that is still up when the window ends -- an ordinary close,
/// or the one rebuilt after a lock -- ends the way every vault session ends:
/// `finish` writes the geometry and reads the outcome cells. `None` there is
/// the failed-rebuild path, where the lock catch took the handles and nothing
/// put any back.
///
/// **MERGED with the lock's own result, not substituted for it.** This used to
/// be an unconditional overwrite, and `build_frame` gives every frame a FRESH
/// `edited_settings` cell -- so a gear visit made before the lock was thrown
/// away by the very session the lock catch's `finish` exists to preserve. See
/// [`carry_settings_forward`] for which field survives from which session and
/// why it is only the one.
///
/// A free function and not a method on [`InWindowLock`], because the lock is
/// moved into the frame closure and does not come back: what the host still
/// holds out here is its own clones of the two cells.
fn finish_the_locked_session(
    result: &Rc<RefCell<Option<vault_window::VaultWindowResult>>>,
    vault_handles: &Rc<RefCell<Option<vault_window::VaultFrameHandles>>>,
) -> Option<vault_window::VaultWindowResult> {
    let rebuilt = vault_handles.borrow().as_ref().map(|handles| handles.finish());
    carry_settings_forward(result.borrow_mut().take(), rebuilt)
}

/// Runs the single window. Blocks until it closes.
///
/// `prepare` runs on a detached worker thread with the session token, and is
/// everything that used to happen between the login window closing and the
/// tray appearing: start `bw serve`, wait for it to answer, ask who is signed
/// in. It must not touch anything this thread owns -- that is what `Send`
/// enforces -- and in particular it must not need the tray, which is why the
/// resettle sequence is not expressible here and does not try to be.
///
/// `build_vault` runs on THIS thread, in the frame that drains the worker's
/// answer, and is the caller's chance to turn the prepared work into a vault
/// frame: populate the cache, then `vault_window::build_frame`. It answers
/// `None` when there is no vault to show, which ends the window and leaves
/// `main` to run its existing recovery.
///
/// `teardown` and `rebuild_vault` are the SAME two closures [`run_from_vault`]
/// takes and mean the same things: this host catches the same lock, through
/// the same [`InWindowLock`], because a startup window that closes on a lock
/// and lets `main` reopen a sign-in window IS the reported bug -- "still
/// showing separate screen after login".
pub fn run<P, W, V, T, B>(
    account: Option<(&Path, &Account)>,
    first_run: bool,
    // **A LOCAL, seeded by the caller, not a fixed parameter read every
    // frame.** The message changes mid-stage on this host now, exactly as it
    // does on the other one: the seed while `prepare` runs, [`LOCK_MESSAGE`]
    // while a lock's teardown runs, and the seed again while the post-lock
    // repopulate runs. See [`LOCK_MESSAGE`]'s own doc, which named this host
    // as the one that did not have it yet.
    mut working_message: &'static str,
    prepare: W,
    build_vault: V,
    teardown: T,
    rebuild_vault: B,
) -> StartupOutcome<P>
where
    P: Send + 'static,
    // **The identity is the second argument**, and it is what lets a sign-in
    // that happened in a `--ui` child be acted on by the daemon WHILE the
    // window is still up. `prepare` is the one stage between the card and the
    // vault, so it is the only place from which a child can say "this account
    // signed in, start its backend" in time for its own vault stage to use
    // the answer. `None` on the post-lock card's path, where no card
    // established anything new.
    W: FnOnce(String, Option<login_ui::SignedInIdentity>) -> P + Send + 'static,
    // **The identity is the third argument, and it is why this host can build
    // a NAMED vault toolbar on a first install.** The worker that produced `P`
    // ran before the account had an address on disk; the card that ran before
    // IT is where the address was typed. Handed here rather than fetched
    // there, so no stage of this window has to spawn a `bw status` to find out
    // whose vault it is showing. `None` on a launch that resumed a stored
    // session without showing a card -- in which case the account is already
    // named and the caller reads it off the account.
    V: FnOnce(
            &str,
            &mut P,
            Option<&login_ui::SignedInIdentity>,
        ) -> Option<(vault_window::VaultFrameFn, vault_window::VaultFrameHandles)>
        + 'static,
    T: FnOnce(&mpsc::Sender<TeardownStep>, mpsc::Receiver<String>) + Send + 'static,
    B: FnOnce(
            Option<crate::settings::Settings>,
        ) -> Option<(vault_window::VaultFrameFn, vault_window::VaultFrameHandles)>
        + 'static,
{
    // What the spinner goes back to saying after the post-lock card, kept
    // before `working_message` is ever reassigned. The other host takes this
    // as its own `after_sign_in_message` parameter; here the seed IS that
    // message, because the thing being set up after the second card is the
    // same vault the first card was setting up.
    let setup_message = working_message;
    // Owned copies for the post-lock card. The parameters are borrows off the
    // caller's stack and the frame closure is `'static`, so the card that is
    // built INSIDE it cannot name them -- the same copy-out
    // `RealVaultOps::open_window` makes for its own `build_sign_in`.
    let sign_in_account: Option<(std::path::PathBuf, Account)> =
        account.map(|(config_dir, account)| (config_dir.to_path_buf(), account.clone()));
    let sign_in_first_run = first_run;
    let options = the_vault_windows_viewport();

    // `pre_styled: true` and `close_on_success: false`: this window's own first
    // frame installs the fonts, rounds the corners and raises it, and a
    // produced token must NOT close the window -- it has two more states to
    // enter. See `login_ui::build_login_frame`.
    // **The code stage's two ends.** The worker gets `second_factor_ask` and
    // uses it to hand a provider list up; this closure drains
    // `second_factor_asked` and turns one into a card. Built here rather than
    // inside the closure because both cards -- the first and the lock's -- ask
    // over the same channel, and the worker holding the challenge must not
    // find the receiver gone between them.
    let (second_factor_ask, second_factor_asked) = login_ui::second_factor_channel();
    // What the code stage is showing, and where its answers go. `None` until a
    // worker asks. Nothing in here is a challenge -- see
    // `login_ui::SecondFactorRequest`.
    let mut second_factor: Option<SecondFactorStage> = None;
    // The API-key stage, and the account it signs into. `None` until the user
    // asks for it; the account is read once here rather than per frame, and a
    // `None` here is a `bw serve` account, for which an API key would mint a
    // session nothing in this process would read.
    let mut api_key: Option<ApiKeyStage> = None;
    let api_key_account = crate::backend_policy::direct_rest_login();

    let (_login_options, login_fn, login_handles) = login_ui::build_login_frame(
        account,
        first_run,
        true,
        false,
        Some(second_factor_ask.clone()),
    );

    // Read back after the event loop returns. `Rc<RefCell<_>>` rather than
    // return values because the update closure is `FnMut + 'static` and cannot
    // hand anything back -- the same handoff every window in this crate uses,
    // and safe for the same reason: eframe runs the closure on this thread,
    // which is blocked inside `run_ui_native` for the whole time.
    let token: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let prepared: Rc<RefCell<Option<P>>> = Rc::new(RefCell::new(None));
    // The HANDLES, not the frame: the frame is `FnMut` and stays owned by the
    // closure, while `finish` -- the geometry write and the four-cell outcome
    // read -- has to be callable out here, after the window is gone.
    let vault_handles: Rc<RefCell<Option<vault_window::VaultFrameHandles>>> =
        Rc::new(RefCell::new(None));
    let stages: Rc<RefCell<Vec<Stage>>> = Rc::new(RefCell::new(Vec::new()));
    // The PRE-LOCK vault session's outcome cells, written by the lock catch
    // at the moment of the lock and merged with the rebuilt session's at the
    // end. See `finish_the_locked_session`.
    let result: Rc<RefCell<Option<vault_window::VaultWindowResult>>> = Rc::new(RefCell::new(None));
    // Written only through `session_torn_down`, by `InWindowLock`. This host
    // does not read it -- `main`'s startup path has no "skip my own lock
    // recovery" branch to spend it on, because a startup window that ends
    // torn-down ends with no token at all and `main` exits. It exists because
    // the shared value writes it, and dropping it here would mean a second
    // constructor for `InWindowLock` with one fewer cell.
    let relocked: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
    // **Did a lock in this window start a teardown at all.** Not `relocked`:
    // see `StartupOutcome::tore_the_session_down` for why a rebuild clears
    // the one and must not clear the other.
    let tore_down: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
    // **Did a lock in this window find its teardown already spent.** The
    // second lock of one startup session: the `FnOnce` was taken by the
    // first, so this one tears nothing down and there is no worker to wait
    // on. Distinct from both flags above -- `tore_down` is false here
    // because nothing WAS torn down, and `relocked` is unchanged for the
    // same reason -- and read by `main` so the exit that follows is an
    // explained one. See `StartupOutcome::locked_without_a_teardown`.
    let locked_without_a_teardown: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));

    // **Whose account signed in here**, carried out beside the token so that
    // `main` can record it without a `bw status` spawn. This host is the one
    // that matters most for that: it is the FIRST-INSTALL window, and a
    // first-install account is minted with an empty email that nothing else
    // can fill in. See `login_ui::SignedInIdentity`.
    //
    // Unlike the token, this is NOT cleared by the lock catch: a lock does not
    // change whose account this is, and the post-lock card would only re-learn
    // the same address.
    let identity: Rc<RefCell<Option<login_ui::SignedInIdentity>>> = Rc::new(RefCell::new(None));
    let identity_for_closure = identity.clone();
    let token_for_closure = token.clone();
    let prepared_for_closure = prepared.clone();
    let vault_handles_for_closure = vault_handles.clone();
    let stages_for_closure = stages.clone();
    let tore_down_for_closure = tore_down.clone();
    let spent_for_closure = locked_without_a_teardown.clone();

    // **In an `Option`, and handed to the worker whole.** It used to be cloned
    // into the thread, which left the original alive inside the closure for the
    // window's whole life -- so a worker that panicked before sending left the
    // receiver with a sender that would never send and never drop, and
    // `try_recv` answered `Empty` forever instead of `Disconnected`. The closure
    // must hold the receiving end and nothing else.
    let (work_tx, work_rx) = mpsc::channel::<P>();
    let mut work_tx = Some(work_tx);
    let mut prepare = Some(prepare);
    let mut build_vault = Some(build_vault);
    // **The lock lives in the shared value, not in this closure** -- the
    // whole reason `InWindowLock` exists. The five entry points this host
    // calls are the five the other host calls, and the tail out here is the
    // same `finish_the_locked_session`.
    let mut lock = InWindowLock::new(
        teardown,
        rebuild_vault,
        result.clone(),
        relocked.clone(),
        vault_handles.clone(),
    );
    // The sign-in card, in an `Option` so the lock can drop it: the FIRST
    // card's frame has already been through a successful sign-in and is
    // sitting on its own "signing in" state, so the post-lock card is a fresh
    // one built on demand. Exactly the shape `run_from_vault` uses, arrived
    // at from the other end.
    let mut login: Option<(login_ui::LoginFrameFn, login_ui::LoginFrameHandles)> =
        Some((login_fn, login_handles));
    let mut vault_fn: Option<vault_window::VaultFrameFn> = None;
    // Which channel the working stage drains. Written in exactly ONE place,
    // the lock catch. See `WorkingOn`.
    let mut working_on = WorkingOn::TheFirstPreparation;
    let mut stage = Stage::SignIn;
    // When sign-in was accepted. The span from here to the first vault frame is
    // the number this change is judged by -- everything the user experiences as
    // "and then it took a while" -- and it is not visible from either end
    // alone, which is why it is measured here rather than inside `prepare`.
    let mut signed_in_at: Option<Instant> = None;
    // When the working stage was entered -- the stopwatch `WORKING_DEADLINE` is
    // read against. Its own binding rather than a reuse of `signed_in_at`, whose
    // job is a log line: one of the two could reasonably move later without the
    // other, and only this one is load-bearing.
    let mut working_since: Option<Instant> = None;
    // Set once the stage has decided to end. The `close_requested` guard below
    // refuses every close, INCLUDING the one this module sends itself: eframe
    // reports `ViewportCommand::Close` back as a `close_requested` on the next
    // frame, and the working stage is still the stage being drawn when it
    // arrives. Without this flag the stage cancels its own exit and the window
    // is exactly as unleaveable as before.
    //
    // A `Closing` and not a `bool`: what it starts as decides both whether the
    // stage refuses anything at all and whether the worker's answer is ever
    // drained, and the token that would say so sits inside a closure no test can
    // call. See the type's own doc.
    let mut closing = Closing::not_yet();

    run_the_one_window(options, move |ui, frame| {
        // Recorded on the frame the stage is actually PAINTED, not on the frame
        // the transition is decided, and deduplicated so this is a list of
        // stages rather than a list of frames. See `StartupOutcome::stages`:
        // this is the difference between a transition table that is right and a
        // window that ever gets there.
        if stages_for_closure.borrow().last() != Some(&stage) {
            stages_for_closure.borrow_mut().push(stage);
            log::info!("single window: showing {stage:?}");
        }

        // **The token is noticed in ONE place, and it is here rather than in a
        // stage's arm.** Two stages can be up when the sign-in worker answers
        // -- the card, and the code box the card leads to -- and the wiring
        // that records the session token, starts `prepare` and hands the lock
        // its password is not something this window may have two copies of.
        // Which stage is up decides only which event the table is asked for.
        //
        // The card is drawn after this, so a token produced during a frame is
        // acted on at the top of the next one; `request_repaint` below is what
        // makes that next frame immediate.
        if matches!(stage, Stage::SignIn | Stage::SecondFactor | Stage::ApiKey) {
            let produced_event = match stage {
                Stage::SecondFactor => Event::SecondFactorDone,
                Stage::ApiKey => Event::ApiKeyDone,
                _ => Event::SignedIn,
            };
            // The card records its token and does NOT close the window
            // (`close_on_success: false`); this is where that token is
            // noticed. `take_token` takes, so this cannot fire twice.
            //
            // **The API-key stage has no card**, so its token comes off its own
            // worker's channel instead. Everything downstream -- the cell, the
            // `prepare` spawn, the lock's password handover -- is the shared
            // wiring below, which is the whole reason this is one block and not
            // an arm per stage.
            let produced = if stage == Stage::ApiKey {
                api_key.as_ref().and_then(|stage| stage.token.try_recv().ok())
            } else {
                login.as_mut().and_then(|(_, handles)| handles.take_token())
            };
            if let Some(produced) = produced {
                // The prompt, if there was one, is over: the code was
                // accepted. Dropping it closes the command channel, which is
                // one of the two things that end
                // `login_ui::complete_second_factor`.
                second_factor = None;
                // And the API-key stage, for the same reason: its worker has
                // returned, so the channels are dead and the form's buffers
                // have no reason to outlive the frame that used them.
                api_key = None;
                // **The token the window ENDED with**, which is what
                // `StartupOutcome::token` means. The lock catch clears it, so
                // a post-lock card overwrites it here and a post-lock card the
                // user CLOSED leaves it `None` -- which is the whole of
                // `main`'s "closed without a session, so exit" check, a check
                // that could never fire while this cell went on holding the
                // first sign-in's token across a lock that threw that session
                // away.
                // **Read from the card that produced the token, in the same
                // block that notices it.** `signed_in_identity` clones rather
                // than takes, so reading it after `take_token` is not a race
                // with anything -- and the API-key stage, which has no card,
                // simply leaves whatever the previous card learned.
                if let Some(learned) =
                    login.as_ref().and_then(|(_, handles)| handles.signed_in_identity())
                {
                    *identity_for_closure.borrow_mut() = Some(learned);
                }
                *token_for_closure.borrow_mut() = Some(produced.clone());
                signed_in_at = Some(Instant::now());
                // **THE FIRST CARD OR THE SECOND, told apart by the `FnOnce`
                // itself.** `prepare` is in an `Option` because it may only
                // run once; `take()` answering `None` therefore IS "the first
                // sign-in already happened and this card is the lock's", and
                // no second flag can disagree with it. The first card starts
                // the worker; the second hands its password to the teardown
                // worker that is already blocked waiting for one.
                match prepare.take() {
                    // THE WORK GOES TO A THREAD. Everything `prepare` does is
                    // synchronous and slow -- a `bw serve` cold start alone is
                    // regularly several seconds -- and doing any of it here
                    // would freeze the window on the frame that is supposed to
                    // start showing the spinner.
                    Some(prepare) => {
                        // `take`, not `clone`: the worker gets the only
                        // sender, so its death is a `Disconnected` the stage
                        // can act on.
                        // **The identity goes to the worker with the token**,
                        // cloned out of the cell that was written three
                        // statements above this one. `prepare` is
                        // `Send + 'static` and cannot borrow an `Rc<RefCell>`
                        // living on the frame thread, so the clone is what
                        // crosses.
                        //
                        // It is here because a `bw serve` sign-in in a `--ui`
                        // child has to tell the daemon WHICH ACCOUNT it just
                        // signed in to before the daemon can start `bw serve`
                        // for it -- and `prepare` is the only stage that runs
                        // between the card and the vault. Reading it later,
                        // in `build_vault`, would be reading it after the
                        // window already needed the backend.
                        let established = identity_for_closure.borrow().clone();
                        if let Some(work_tx) = work_tx.take() {
                            std::thread::spawn(move || {
                                let _ = work_tx.send(prepare(produced, established));
                            });
                        }
                    }
                    None => lock.hand_over_the_token(produced),
                }
                if let Next::Show(next) = advance(stage, produced_event) {
                    stage = next;
                    if next == Stage::Working {
                        // Back to the seed: what is being set up after the
                        // post-lock card is the same vault the first card was
                        // setting up.
                        working_message = setup_message;
                        working_since = Some(Instant::now());
                    }
                }
                ui.ctx().request_repaint();
            }
        }

        match stage {
            Stage::SignIn => {
                // Built on demand rather than up front: the FIRST card is
                // the one handed in above, and the lock drops it so that a
                // post-lock card is a fresh frame instead of one still
                // wearing the first sign-in's own "signing in" state.
                if login.is_none() {
                    let (_options, frame, handles) = login_ui::build_login_frame(
                        sign_in_account
                            .as_ref()
                            .map(|(config_dir, account)| (config_dir.as_path(), account)),
                        sign_in_first_run,
                        true,
                        false,
                        // The SAME prompt the first card got. A post-lock
                        // sign-in is a sign-in: it can meet a second factor
                        // for exactly the reasons the first one can.
                        Some(second_factor_ask.clone()),
                    );
                    login = Some((frame, handles));
                }
                let Some((login_fn, _login_handles)) = login.as_mut() else {
                    return;
                };
                login_fn(ui, frame);
                // **The worker is blocked on this.** It has the challenge and
                // is waiting for a command; until this stage change happens
                // there is nothing on screen that can send one. Drained after
                // the card is drawn so the card's own last frame is complete.
                if let Ok(session) = second_factor_asked.try_recv() {
                    second_factor = Some(SecondFactorStage::new(session));
                    if let Next::Show(next) = advance(stage, Event::SecondFactorNeeded) {
                        stage = next;
                    }
                    ui.ctx().request_repaint();
                }
                // **The card's link to the API-key stage.** Taken, not read,
                // so this fires once; gated on there being an account to sign
                // into, because the stage needs the email as its KDF salt and
                // has no card of its own to ask for one.
                let asked = login
                    .as_ref()
                    .is_some_and(|(_, handles)| handles.take_api_key_request());
                if asked {
                    if let Some(direct) = api_key_account.as_ref() {
                        api_key = Some(ApiKeyStage::start(direct));
                        if let Next::Show(next) = advance(stage, Event::ApiKeyChosen) {
                            stage = next;
                        }
                        ui.ctx().request_repaint();
                    } else {
                        log::warn!(
                            "the API-key stage was asked for on an account this process serves \
                             through `bw serve`; there is nothing here for the session it \
                             would mint to be read by"
                        );
                    }
                }
            }
            Stage::SecondFactor => {
                let Some(prompt) = second_factor.as_mut() else {
                    // Nothing to draw and nothing to wait for. Treated as an
                    // abandonment rather than as a panic: the cost of being
                    // wrong is the whole window dying on the screen a blocked
                    // user is looking at.
                    if let Next::Show(next) = advance(stage, Event::SecondFactorAbandoned) {
                        stage = next;
                    }
                    return;
                };
                for trouble in prompt.troubles.try_iter() {
                    prompt.state.went_wrong(trouble);
                    prompt.fatal |= trouble.is_fatal();
                }
                match second_factor_ui::draw(ui, &mut prompt.state) {
                    Some(second_factor_ui::PromptAction::Send) => {
                        // Said before the answer comes back, because the
                        // failure path clears it (`Trouble::EmailSendFailed`)
                        // and the success path has nothing to say. See
                        // `Prompt::sent_a_code` for why this does not ghost
                        // the card the way an answer does.
                        prompt.state.sent_a_code();
                        let _ = prompt.commands.send(login_ui::SecondFactorCommand::SendEmail);
                    }
                    Some(second_factor_ui::PromptAction::Submit(answer)) => {
                        prompt.state.busy = true;
                        let _ =
                            prompt.commands.send(login_ui::SecondFactorCommand::Answer(answer));
                    }
                    Some(second_factor_ui::PromptAction::UseKey) => {
                        prompt.state.busy = true;
                        prompt.state.error = None;
                        let over = foreground::own_window_titled(WINDOW_TITLE).unwrap_or(0);
                        let _ = prompt.commands.send(login_ui::SecondFactorCommand::UseKey(over));
                    }
                    Some(second_factor_ui::PromptAction::UseApiKey) => {
                        // The unsupported-only card. Its own message told the
                        // user to do this, so the sign-in it is abandoning is
                        // one that could never have finished: tell the worker
                        // to let go of what it is holding.
                        let _ = prompt.commands.send(login_ui::SecondFactorCommand::Abandon);
                        second_factor = None;
                        login = None;
                        if let Some(direct) = api_key_account.as_ref() {
                            api_key = Some(ApiKeyStage::start(direct));
                            if let Next::Show(next) = advance(stage, Event::ApiKeyChosen) {
                                stage = next;
                            }
                        } else if let Next::Show(next) =
                            advance(stage, Event::SecondFactorAbandoned)
                        {
                            stage = next;
                        }
                    }
                    Some(second_factor_ui::PromptAction::Back) => {
                        let _ = prompt.commands.send(login_ui::SecondFactorCommand::Abandon);
                        second_factor = None;
                        // The card is rebuilt from scratch on the way back:
                        // the one that is up has been sitting on its own
                        // "signing in" state since the grant, and its worker
                        // has just been told to go away.
                        login = None;
                        if let Next::Show(next) = advance(stage, Event::SecondFactorAbandoned) {
                            stage = next;
                        }
                    }
                    None => {}
                }
                // An expired challenge is the one trouble with nothing left on
                // the worker to retry against, so the stage ends rather than
                // leaving a box whose every answer will be refused.
                if second_factor.as_ref().is_some_and(|prompt| prompt.fatal) {
                    second_factor = None;
                    login = None;
                    if let Next::Show(next) = advance(stage, Event::SecondFactorAbandoned) {
                        stage = next;
                    }
                }
                // The worker's success arrives as a token on the same channel
                // the card's does, and is noticed by the one block above this
                // match -- which is also where this stage's prompt is let go.
                ui.ctx().request_repaint_after(Duration::from_millis(120));
                let _ = frame;
            }
            Stage::Working => {
                // **This stage cannot be closed, and its ✕ says so.** It no
                // longer owns the only handle to a `bw serve` that is starting
                // up: the worker arms `est.child` in the PARKED estate,
                // through `EstatePark::with`, the instant the process exists,
                // and the estate comes home to `main` whether this window ends
                // early or not -- `EstatePark::reclaim` is what takes it back
                // from a worker that is still running. So a close here strands
                // nothing and the recovery `main` then runs is handed the real
                // process to stop. What a close here still costs is the work
                // itself -- the whole `prepare` result is discarded, and the
                // user is sent back through the master password for a backend
                // that was very likely seconds from ready. That is the reason
                // the refusal stays, and it is a worse-experience reason now
                // rather than a stranded-port one. The spinner now wears the
                // same heading as every other window, so there IS a ✕ on this
                // stage; `CloseControl::Disabled` draws it ghosted and registers
                // no interaction for it, rather than leaving it looking live and
                // silently refusing every click. The guard below is therefore
                // about the routes that do not go through the chrome at all --
                // Alt+F4 and the system menu.
                //
                // **What bounds it is below, and it is not the readiness
                // probe.** This comment used to claim the probe's own deadline
                // ended the stage; it does not. The probe is one of three
                // phases inside `prepare` and the two around it are untimed
                // `bw` spawns, and a `prepare` that panics answers nothing at
                // all. Since there is no tray icon yet at this point in
                // `main` -- `tray::build_tray` runs after this window returns
                // -- a stage that never ends has no Quit anywhere in the
                // process, and Task Manager is the only way out. So the poll
                // arm ends the stage on a dead worker, and `WORKING_DEADLINE`
                // ends it on a live one that never answers.
                match loading_ui::draw_working_body(
                    ui,
                    working_message,
                    login_ui::CloseControl::Disabled,
                ) {
                    // Minimising strands nothing, so it is served.
                    login_ui::ChromeAction::Minimize => ui
                        .ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                    // Unreachable while the ✕ is disabled, and deliberately not
                    // wired to a close: if the chrome ever stops honouring
                    // `CloseControl`, the failure is a ✕ that does nothing
                    // rather than an orphaned `bw serve`.
                    login_ui::ChromeAction::Close | login_ui::ChromeAction::None => {}
                }

                refuse_close_while_working(ui.ctx(), closing);

                // **Not polled once the stage has decided to stop.** After an
                // `Ok(work)` is drained the worker has ended and dropped the
                // only sender; if `build_vault` answered `None` the stage stays
                // `Working` and the `request_repaint` below guarantees another
                // Working frame, whose `try_recv` would now say `Disconnected`.
                // That is a true fact about the channel and a false story about
                // the run -- it would be logged at error level as "the thread
                // preparing the vault died without answering (it panicked)" on
                // the one path that already logged the real reason a frame
                // earlier. `closing` is set only by the two exits, each of which
                // has already asked the window to close, so nothing live is
                // skipped here: the deadline cannot still be owed to a stage
                // that has already ended itself.
                if !closing.decided() {
                    // **ONE DRAIN, TWO SOURCES.** Which source is
                    // `working_on`'s answer and nothing else's. What is done
                    // with what comes out -- the transition, the watchdog,
                    // the refusal and the `Closing` -- is shared whole
                    // between the two entries into this stage, because a
                    // second copy of that machinery inside one host is the
                    // same move as a second host, one level down.
                    let drained = match working_on {
                        WorkingOn::TheFirstPreparation => match work_rx.try_recv() {
                            Ok(mut work) => {
                                let signed_in = token_for_closure.borrow().clone();
                                let built = match (build_vault.take(), signed_in.as_deref()) {
                                    (Some(build), Some(token)) => build(
                                        token,
                                        &mut work,
                                        identity_for_closure.borrow().as_ref(),
                                    ),
                                    _ => None,
                                };
                                *prepared_for_closure.borrow_mut() = Some(work);
                                Ok(match built {
                                    Some((vault, handles)) => {
                                        vault_fn = Some(vault);
                                        *vault_handles_for_closure.borrow_mut() = Some(handles);
                                        Event::WorkReady
                                    }
                                    None => Event::WorkFailed,
                                })
                            }
                            // **Not `Err(_)`.** The decision is
                            // `poll_working`'s, whole -- a `Disconnected`
                            // means the worker is gone and nothing will ever
                            // arrive, and an `Empty` past the deadline means
                            // it is alive and not coming back either.
                            Err(err) => Err(err),
                        },
                        // **The lock's two steps, answered by the SHARED
                        // value** -- the same `answer_the_teardown` the other
                        // host drains, not a second reading of the same
                        // channel.
                        WorkingOn::TheLocksTeardown => lock.answer_the_teardown(&mut vault_fn),
                    };

                    match drained {
                        Ok(event) => {
                            match advance(stage, event) {
                                Next::Show(next) => {
                                    if next == Stage::Vault {
                                        if let Some(at) = signed_in_at {
                                            log::info!(
                                                "single window: vault ready {:?} after \
                                                 sign-in was accepted",
                                                at.elapsed()
                                            );
                                        }
                                    }
                                    stage = next;
                                }
                                Next::Close => {
                                    match working_on {
                                        WorkingOn::TheFirstPreparation => log::warn!(
                                            "the single window has no vault to show; \
                                             closing so the startup recovery can run"
                                        ),
                                        // `main` does NOT re-run a recovery
                                        // for this one: the teardown already
                                        // ran and already authenticated, and
                                        // the window ends with no token, so
                                        // the startup path exits rather than
                                        // asking for the master password the
                                        // user just gave.
                                        WorkingOn::TheLocksTeardown => log::warn!(
                                            "the lock's recovery produced no vault to \
                                             show; the session is torn down and stays \
                                             down, so the window closes"
                                        ),
                                    }
                                    close_this_window(ui.ctx(), &mut closing);
                                }
                            }
                            ui.ctx().request_repaint();
                        }
                        Err(err) => {
                            let elapsed = working_since.map_or(Duration::ZERO, |at| at.elapsed());
                            match poll_working(err, elapsed) {
                                WorkPoll::KeepWaiting => {
                                    ui.ctx().request_repaint_after(WORKING_POLL)
                                }
                                WorkPoll::Failed(why) => {
                                    // Called on BOTH entries and correct on
                                    // both: `retracts_the_teardown` answers
                                    // `false` for a lock that never started a
                                    // worker, which is every failure of the
                                    // first preparation. Guarding the call
                                    // with `working_on` would be a second
                                    // spelling of the same condition, in a
                                    // place the rule's own table cannot see.
                                    lock.retract_if_the_teardown_never_ran(why);
                                    give_up_working(ui.ctx(), &mut closing, why, elapsed);
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                }
            }
            Stage::Vault => {
                // The vault window's own frame, in this window. It draws its
                // own chrome, its own resize handles and its own close, and it
                // reports lock / re-auth / Preferences / switch through the
                // handles above exactly as it does when a tray click opens it.
                if let Some(vault_fn) = vault_fn.as_mut() {
                    vault_fn(ui);
                }
                // **THE LOCK, CAUGHT IN THE STARTUP WINDOW.** Without this
                // arm the vault frame's own `ViewportCommand::Close` is
                // honoured, this window goes, and `main` reopens a sign-in
                // window of its own -- which is the user's report verbatim:
                // "still showing separate screen after login". The catch
                // itself is `InWindowLock`'s and shared with the other host;
                // what is decided here is only where the window goes next.
                if lock.catch_the_lock(ui.ctx(), &mut vault_fn) {
                    // The session this token belongs to is being dismantled,
                    // so it is no longer the token the window will end with.
                    // The post-lock card writes the new one; a post-lock card
                    // the user closes leaves `None` here.
                    *token_for_closure.borrow_mut() = None;
                    // **THE SECOND LOCK OF ONE SESSION, SENT SOMEWHERE
                    // OTHER THAN THE WORKING STAGE.** The `FnOnce` teardown
                    // was spent by the first lock, so this one started no
                    // worker. Taken down the arm below it, the stage would
                    // drain a channel that is `Disconnected` from its first
                    // poll, give up, and close the window with no token --
                    // and `main`'s no-session branch is `exit(1)` with no
                    // dialog at all. From the user's side: press Lock, sign
                    // back in, press Lock, and the whole app vanishes.
                    //
                    // Nothing here pretends a teardown ran. `tore_down` stays
                    // false, the drain is never switched, no card is built,
                    // and the window closes deliberately -- `main` reads the
                    // flag, performs the teardown this lock did not get, says
                    // so, and exits 0.
                    if lock.the_teardown_was_already_spent() {
                        log::warn!(
                            "a second lock in one startup window found its teardown \
                             already spent, so nothing was torn down here; closing so \
                             the session can be taken down outside the window"
                        );
                        *spent_for_closure.borrow_mut() = true;
                        close_this_window(ui.ctx(), &mut closing);
                        ui.ctx().request_repaint();
                    } else {
                        // Set whether or not the teardown is later rebuilt: see
                        // `StartupOutcome::tore_the_session_down`.
                        *tore_down_for_closure.borrow_mut() = true;
                        // The first card's frame is spent; the next one is fresh.
                        login = None;
                        // **The one write of the mode local.**
                        working_on = WorkingOn::TheLocksTeardown;
                        if let Next::Show(next) = advance(stage, Event::Locked) {
                            stage = next;
                            if next == Stage::Working {
                                working_message = lock_message();
                                working_since = Some(Instant::now());
                            }
                        }
                        ui.ctx().request_repaint();
                    }
                }
            }
            // **After the vault arm on purpose.** `second_factor_arm()` and
            // `working_arm()` slice this closure between the labels above, and
            // this arm names a master password -- which the code stage's arm is
            // pinned NOT to. Placed between them it would red a guard that is
            // about a different stage entirely.
            Stage::ApiKey => {
                let Some(card) = api_key.as_mut() else {
                    // No worker, so nothing to answer and nothing to wait for.
                    // Treated as an abandonment rather than a panic, for the
                    // code stage's reason: the cost of being wrong is the
                    // window dying on the one screen a blocked user is on.
                    if let Next::Show(next) = advance(stage, Event::ApiKeyAbandoned) {
                        stage = next;
                    }
                    return;
                };
                for report in card.reports.try_iter() {
                    match report {
                        api_key_ui::ApiKeyReport::KeyPairAccepted => {
                            card.state.busy = false;
                            card.state.error = None;
                            card.state.step = api_key_ui::ApiKeyStep::MasterPassword;
                        }
                        api_key_ui::ApiKeyReport::Refused(refusal) => {
                            card.state.refused(refusal)
                        }
                    }
                }
                match api_key_ui::draw(ui, &mut card.state) {
                    Some(api_key_ui::ApiKeyAction::Submit) => {
                        card.state.busy = true;
                        // **The stage decides which command, not the card.**
                        // Building it in `draw` would mean copying the secret
                        // out of the buffer that owns it a frame early.
                        let command = match card.state.step {
                            api_key_ui::ApiKeyStep::KeyPair => {
                                api_key_ui::ApiKeyCommand::KeyPair {
                                    client_id: card.state.client_id.clone(),
                                    secret: card.state.secret.clone(),
                                }
                            }
                            api_key_ui::ApiKeyStep::MasterPassword => {
                                api_key_ui::ApiKeyCommand::MasterPassword(
                                    card.state.password.clone(),
                                )
                            }
                        };
                        let _ = card.commands.send(command);
                    }
                    Some(api_key_ui::ApiKeyAction::Back) => {
                        // Ends the worker and drops the session it holds.
                        let _ = card.commands.send(api_key_ui::ApiKeyCommand::Abandon);
                        api_key = None;
                        // The card is rebuilt on the way back: the one that is
                        // up may have been sitting on its own "signing in"
                        // state since before the user came here.
                        login = None;
                        if let Next::Show(next) = advance(stage, Event::ApiKeyAbandoned) {
                            stage = next;
                        }
                    }
                    None => {}
                }
            }
        }
    });

    // The vault session ends the way EVERY vault session ends -- `finish`
    // persists the geometry and reads the four outcome cells. `None` when the
    // vault stage was never entered, which is the whole of the difference
    // between "the user closed their vault" and "the user never saw it".
    // **The shared tail**, not a bare `finish` -- the same one
    // `run_from_vault` ends on. A window that locked had its pre-lock cells
    // read at the moment of the lock, and a gear visit made before that lock
    // would be thrown away by an unconditional read of the rebuilt session's
    // fresh cells. See `carry_settings_forward`.
    let vault = finish_the_locked_session(&result, &vault_handles);
    let stages = stages.borrow().clone();
    if !stages.contains(&Stage::Vault) {
        log::warn!(
            "the single window closed without ever showing the vault; stages were {stages:?}"
        );
    }
    // Taken into locals first: a temporary `RefMut` living inside the struct
    // expression would still be borrowing `token` at the end of the statement,
    // after the `Rc` it borrows from has already been dropped.
    let token = token.borrow_mut().take();
    let identity = identity.borrow_mut().take();
    let prepared = prepared.borrow_mut().take();
    let tore_the_session_down = *tore_down.borrow();
    let locked_without_a_teardown = *locked_without_a_teardown.borrow();
    StartupOutcome {
        token,
        identity,
        prepared,
        vault,
        stages,
        tore_the_session_down,
        locked_without_a_teardown,
    }
}

/// What the spinner says while a lock's teardown runs.
///
/// The file's voice: `main`'s `SETUP_MESSAGE` is "Setting up your vault...".
/// The message the stage shows CHANGES mid-stage on this host -- the teardown
/// and the post-sign-in repopulate are both `Stage::Working` -- which is why
/// this host holds a `working_message` local rather than taking one
/// `&'static str` parameter the way [`run`] does.
pub fn lock_message() -> &'static str {
    crate::i18n::t("app_window.locking")
}

/// What a close arriving while the vault is up MEANS.
///
/// A value and a pure function rather than a condition inside the frame
/// closure, because the ordinary close-to-tray gesture and the lock arrive by
/// exactly the same route -- `ViewportCommand::Close` -- and the difference
/// between them is one flag. Getting it backwards either strands the user in a
/// window they cannot leave, or reinstates the blink this whole feature exists
/// to remove, and neither is visible from a closure no test can call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultClose {
    /// Nothing asked to close. The commonest answer by far -- it is what every
    /// frame that is merely being drawn gets.
    Ignore,
    /// The vault reported a lost session, so this close IS the lock. The
    /// window stays and the teardown starts behind a spinner.
    Lock,
    /// An ordinary close: the ✕, or a Preferences/switch outcome that closes
    /// and is handled by the caller. It is honoured.
    LetGo,
}

/// [`VaultClose`], whole.
///
/// `lost_session` is the vault frame's own `locked || needs_reauth` --
/// [`vault_window::VaultFrameHandles::lost_session`] -- which is the same
/// disjunction `main`'s `vault_follow_up` reads, so the 401 recovery shares
/// this path by construction rather than by a second condition that could
/// drift from it.
pub fn vault_close(close_requested: bool, lost_session: bool) -> VaultClose {
    match (close_requested, lost_session) {
        (false, _) => VaultClose::Ignore,
        (true, true) => VaultClose::Lock,
        (true, false) => VaultClose::LetGo,
    }
}

/// The four things a lock session can do that change whether the session is
/// torn down.
///
/// A value, so that [`session_torn_down`] can be a pure total function over
/// them. The three that a frame closure would otherwise decide by assigning a
/// `bool` in three different places are exactly the three that got it wrong
/// (see [`VaultSessionOutcome::relocked`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockProgress {
    /// The lock arm ran and the teardown worker STARTED. From here the old
    /// session is being dismantled.
    TeardownStarted,
    /// The lock arm ran and found its `FnOnce` teardown already spent -- the
    /// second lock of one session (see [`run_from_vault`]'s floor note).
    /// **Nothing is being torn down**, so this lock still needs the caller's
    /// own recovery.
    TeardownAlreadySpent,
    /// A vault was rebuilt behind the spinner. The session is LIVE again.
    VaultRebuilt,
    /// The recovery produced no vault. The session stays down, and the
    /// teardown that took it down has already authenticated once.
    RebuildFailed,
    /// **The worker that [`TeardownStarted`](Self::TeardownStarted) was
    /// reported for ENDED WITHOUT EVER REPORTING A STEP.**
    ///
    /// `TeardownStarted` is reported from `std::thread::spawn` returning --
    /// which says a thread exists, not that the teardown ran. A worker that
    /// never receives the two channel ends the frame thread is supposed to
    /// forward, or that panics before it reaches the sign-in request, drops
    /// the only `TeardownStep` sender and the working stage hears
    /// `Disconnected` with no step ever seen. Nothing was drained, `bw serve`
    /// was never stopped and the cache was never cleared, so the session is
    /// NOT torn down and the caller's own recovery is the only teardown this
    /// lock is ever going to get.
    ///
    /// Without this step the window answers `relocked: true` there -- the
    /// v0.5.0 defect exactly: a vault reporting itself locked while a live
    /// `bw serve` still answers out of a full cache.
    TeardownNeverRan,
}

/// Whether the session is torn down and not rebuilt, after one more step.
///
/// **This is the rule [`VaultSessionOutcome::relocked`] carries out of the
/// window, and getting it wrong is a vault that reports itself locked while
/// `bw serve` still answers.** It is a pure function and not three
/// assignments inside the frame closure for the reason [`vault_close`] is:
/// the closure cannot be called by a test, so a rule written inside it is a
/// rule nothing checks.
///
/// `current` is carried rather than ignored because two of the five steps
/// deliberately change nothing: a lock with a spent teardown must not claim a
/// teardown, and a failed rebuild must not retract the one that did run.
///
/// [`LockProgress::TeardownNeverRan`] RETRACTS one, and is the only step that
/// does so other than a rebuild: it is the discovery that the teardown the
/// lock arm optimistically claimed never actually happened.
pub fn session_torn_down(current: bool, step: LockProgress) -> bool {
    match step {
        LockProgress::TeardownStarted => true,
        LockProgress::VaultRebuilt | LockProgress::TeardownNeverRan => false,
        LockProgress::TeardownAlreadySpent | LockProgress::RebuildFailed => current,
    }
}

/// **Whether a failed working stage is the discovery that the teardown never
/// ran** -- i.e. whether this is the moment to report
/// [`LockProgress::TeardownNeverRan`] and retract the claim the lock arm made.
///
/// A pure function for the reason [`vault_close`] and [`session_torn_down`]
/// are: this decision used to be three bare terms inside `run_from_vault`'s
/// frame closure, and no test in this crate can call that closure --
/// `eframe::Frame` has no public constructor. A rule the closure decides
/// inline is a rule nothing checks, and a measured mutation run showed exactly
/// that: inverting `!teardown_reported` there, and swapping
/// [`WorkFailure::WorkerDied`] for [`WorkFailure::Deadline`], were each one
/// token and each left the whole suite green. The first of those two IS the
/// v0.5.0 defect restored -- a vault reporting itself locked with a full cache
/// and a live `bw serve` -- inside the fix written for it.
///
/// All three arguments are load-bearing, and the table above
/// `the_retraction_rule_is_a_table_over_every_combination_of_its_three_inputs`
/// spells out all eight combinations rather than deriving them:
///
/// * **`why` must be [`WorkFailure::WorkerDied`] and not
///   [`WorkFailure::Deadline`].** On the deadline the worker is ALIVE and
///   mid-sequence; telling the caller to start a second teardown against a
///   session another thread is still dismantling is the multiple-owner shape
///   the parked estate exists to remove. It is also not needed there, and for
///   a better reason than "the worker is probably fine": `EstatePark::with`
///   holds the slot mutex across the whole sequence, so the caller's
///   `park.reclaim()` BLOCKS until the teardown finishes and the worker's
///   writes have landed. (The progress ledger's row claiming an abandoned
///   worker "writes into an empty slot" is wrong for this host; `EstatePark`'s
///   own doc has it right.)
/// * **`worker_started` must hold.** Without it, the second lock of one
///   session -- whose `FnOnce` teardown is spent, so nothing was ever spawned
///   -- would "retract" a claim it never made. `session_torn_down` answers
///   `false` for `TeardownAlreadySpent` from `false` anyway, so this is not
///   currently a behaviour change, but reporting a step about a worker that
///   does not exist is a lie the next reader would build on.
/// * **`teardown_reported` must NOT hold.** A worker that reported
///   `NeedsSignIn` or `Finished` and then died really did drain the cache,
///   stop `bw serve` and take the session down; retracting there sends `main`
///   to run a SECOND teardown against a session already dismantled, and
///   inverting this term also stops the genuine retraction happening at all.
pub fn retracts_the_teardown(
    why: WorkFailure,
    worker_started: bool,
    teardown_reported: bool,
) -> bool {
    why == WorkFailure::WorkerDied && worker_started && !teardown_reported
}

/// **What one window's session produced, when the window held TWO sessions.**
///
/// The in-window lock ends one vault session and (usually) starts another in
/// the same window, and each has its own outcome cells:
/// [`vault_window::build_frame`] makes a fresh `edited_settings` cell per
/// frame. `main` reads exactly one [`vault_window::VaultWindowResult`] per
/// window and is the only writer of `settings.json`, so whichever result does
/// not survive this merge is a preference change the user made and watched
/// vanish.
///
/// **The rule: the LATER session decides everything except a gear visit, and a
/// gear visit survives from either.** Every other field is a request about the
/// session that is ending right now -- `locked`, `needs_reauth`, `switch_to`,
/// `add_account`, `remove_account`, `account_details` -- and carrying the
/// pre-lock session's `locked: true` forward would tell `main` to run a
/// recovery against the vault this window has just rebuilt. `edited_settings`
/// is the one field that is deliberately NOT about the session: it is `Some`
/// for the rest of a window's life once the gear has been clicked (see
/// [`vault_window::VaultWindowResult::edited_settings`]), and a lock in the
/// middle of a window's life must not shorten that life.
///
/// **When BOTH carry one, the rebuilt session's wins**, because it is the
/// later of the two visits to the gear and the two are not merged field by
/// field -- `Settings` is edited as a whole in the modal. This is not a lossy
/// choice: the rebuilt frame is constructed with the pre-lock edit already
/// applied (`run_from_vault` hands it to `rebuild_vault`), so its gear opens
/// on the carried-forward value and what comes back out of it is the pre-lock
/// edit plus whatever the user did next.
pub fn carry_settings_forward(
    before_lock: Option<vault_window::VaultWindowResult>,
    after_rebuild: Option<vault_window::VaultWindowResult>,
) -> Option<vault_window::VaultWindowResult> {
    match (before_lock, after_rebuild) {
        // The failed-rebuild path: there is no later session, so the one that
        // locked is the whole answer -- including its `locked: true`, which is
        // what makes `main`'s branches see a lock at all.
        (Some(before), None) => Some(before),
        (before, Some(mut after)) => {
            if after.edited_settings.is_none() {
                after.edited_settings = before.and_then(|before| before.edited_settings);
            }
            Some(after)
        }
        (None, None) => None,
    }
}

/// How far the teardown worker has got.
///
/// Two messages and not one, because the sequence has a hole in the middle
/// that only this thread can fill: the old session is stopped and the cache is
/// cleared BEFORE anything authenticates, and authenticating means a master
/// password, and a master password means a window. The worker therefore stops
/// and says so, the host shows the sign-in card in the window that is already
/// open, and the token goes back down a channel. That round trip is what
/// replaces `main::reauthenticate`'s own eframe window on this path -- which
/// is the second half of "it should never reload different windows".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeardownStep {
    /// The old session is gone and the worker is blocked on the token
    /// channel. Show the card.
    NeedsSignIn,
    /// The whole sequence is over. Whatever state it left is the state the
    /// caller reads back out of its own park.
    Finished,
}

/// What one `run_from_vault` session produced.
pub struct VaultSessionOutcome {
    /// The outcome cells of whichever vault frame was up when the session
    /// ended -- read through `finish`, so the geometry write happens exactly
    /// as it does on every other vault path.
    ///
    /// **A lock's cells are read at the moment of the lock**, not at the end:
    /// the frame that reported `locked` is torn down and replaced, and its
    /// `edited_settings` (a visit to the gear earlier in the same session)
    /// would otherwise be lost. `None` only if the window ended with no vault
    /// frame at all, which is the failed-repopulate path.
    pub result: Option<vault_window::VaultWindowResult>,
    /// Every stage the window actually PAINTED, in order. Same evidence
    /// [`StartupOutcome::stages`] is, and for the same reason: "the table is
    /// right" and "the window ever got there" are different claims.
    pub stages: Vec<Stage>,
    /// **Whether this window leaves the session TORN DOWN AND NOT REBUILT.**
    ///
    /// Not "was a lock seen here" -- that is the question this field used to
    /// answer, and it is the wrong one. The caller's only use for it is to
    /// decide whether to run its own lock recovery, so it must be true
    /// exactly when running that recovery would be a second teardown of a
    /// session that is already gone:
    ///
    /// * a lock whose teardown worker actually STARTED sets it, because from
    ///   that moment the old session is being dismantled;
    /// * a rebuilt vault CLEARS it, because the session is live again and a
    ///   later lock in the same window is a fresh one;
    /// * a lock that started no worker -- the second lock of one session,
    ///   whose `FnOnce` teardown is spent (see [`run_from_vault`]'s floor) --
    ///   never sets it, so the caller still runs the recovery that lock needs.
    ///
    /// Set on merely reaching the lock arm, this field reports a teardown
    /// that did not happen, the caller skips the recovery, and the vault says
    /// "locked" with its cache full and `bw serve` still answering. That is
    /// the v0.5.0 defect in a new place.
    pub relocked: bool,
}

/// **The second host: a vault session that survives its own lock.**
///
/// [`run`] is the STARTUP host -- sign-in, spinner, vault. This one starts at
/// the vault and runs the same machine backwards: vault, spinner, sign-in
/// card, spinner, vault again. One `advance`, two hosts; the alternative --
/// a lock-specific state machine of its own -- is a second machine, and this
/// crate's ledger is a list of what a second copy of a hardened sequence
/// costs.
///
/// It lives in THIS module and not in `main` because the pieces it is built
/// from are this module's: [`close_this_window`],
/// [`refuse_close_while_working`], [`give_up_working`], [`poll_working`],
/// [`WORKING_DEADLINE`] and `Closing` -- whose constructor is private
/// precisely so a second host cannot start the working stage on "already
/// decided" and ship a spinner that spins forever behind a ghosted ✕.
///
/// `teardown` runs on a detached worker thread and is everything the lock
/// means: drain the in-flight backend operation, stop `bw serve`, clear the
/// cache, authenticate, start a fresh backend, repopulate, rebuild the match
/// engine. It gets the token channel's receiving end and a sender to report
/// its two steps on; like [`run`]'s `prepare` it must be `Send + 'static`,
/// which is why the caller lifts the tray out of it rather than passing one.
///
/// **One lock per session, and what the second one costs.** `teardown`,
/// `build_sign_in` and `rebuild_vault` are all `FnOnce`, so a vault that is
/// locked, re-signed-into and then locked AGAIN in the same window finds
/// nothing left to run. What happens then is not a hang and not a skipped
/// teardown: the second lock still leaves the vault stage, the working stage
/// finds the step channel `Disconnected` -- the first worker dropped the only
/// sender when it finished -- and `poll_working` ends the stage on the spot, so
/// the window closes and the caller runs the recovery it has always run. The
/// second lock therefore still locks; it blinks. That is a deliberate floor
/// rather than an oversight: making the closures `FnMut` would mean a teardown
/// worker per lock with no bound on how many are in flight against one parked
/// estate, which is the multiple-owner shape the estate exists to remove.
///
/// **`rebuild_vault` is handed the preference edit the PRE-LOCK session
/// produced**, because the estate the worker reads the rebuilt vault's
/// settings out of is the pre-edit one: `main` is the only writer of
/// `settings.json` and it does not run until this window is gone. Without
/// this, a gear visit that changed the auto-lock policy and was then followed
/// by a lock would come back to a window still running the OLD policy -- the
/// regression that undoes "the open window honours an auto-lock change at
/// once" across a lock. Whatever the rebuilt session then reports wins; see
/// [`carry_settings_forward`].
///
/// `build_sign_in` and `rebuild_vault` both run on THIS thread. They are
/// closures rather than parameters because both are lazy on purpose:
/// `login_ui::build_login_frame` can still spawn a `bw status` of its own, and
/// a vault session that pays for one on every open -- when the overwhelmingly
/// common outcome is an ordinary close -- would be a regression measured in
/// seconds on every single click.
///
/// **"Can still" and no longer "does".** That spawn is gated on the backend
/// now (`login_ui::LoginCardSource`): a direct-REST account's card is built
/// from its own `Account` and reaches no process at all. The laziness is kept
/// for the `bw serve` account, which is the default and every existing
/// install, and where the spawn is genuinely what knows the answer.
pub fn run_from_vault<T, S, B>(
    vault: (
        eframe::NativeOptions,
        vault_window::VaultFrameFn,
        vault_window::VaultFrameHandles,
    ),
    after_sign_in_message: &'static str,
    teardown: T,
    build_sign_in: S,
    rebuild_vault: B,
) -> VaultSessionOutcome
where
    T: FnOnce(&mpsc::Sender<TeardownStep>, mpsc::Receiver<String>) + Send + 'static,
    S: FnOnce() -> (login_ui::LoginFrameFn, login_ui::LoginFrameHandles) + 'static,
    B: FnOnce(
            Option<crate::settings::Settings>,
        ) -> Option<(vault_window::VaultFrameFn, vault_window::VaultFrameHandles)>
        + 'static,
{
    let (options, vault_frame, handles) = vault;

    // Read back after the event loop returns, for the same reason every window
    // in this crate uses `Rc<RefCell<_>>`: the update closure is
    // `FnMut + 'static` and cannot hand anything back, and eframe runs it on
    // this thread, which is blocked inside `run_ui_native` throughout.
    let result: Rc<RefCell<Option<vault_window::VaultWindowResult>>> = Rc::new(RefCell::new(None));
    let stages: Rc<RefCell<Vec<Stage>>> = Rc::new(RefCell::new(Vec::new()));
    let relocked: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
    // The HANDLES, not the frame, in a cell: the frame is `FnMut` and stays
    // owned by the closure, while `finish` -- the geometry write and the
    // outcome read -- has to be callable out here, after the window is gone.
    // Exactly the split [`run`] makes, and for the same reason.
    let vault_handles: Rc<RefCell<Option<vault_window::VaultFrameHandles>>> =
        Rc::new(RefCell::new(Some(handles)));

    let stages_for_closure = stages.clone();
    // **The lock lives in the shared value, not in this closure.** Everything
    // the lock touches -- the cancelled close, the worker, both teardown
    // steps, the rebuild, every write of `relocked` and the retraction --
    // moved into [`InWindowLock`] so that the startup host reaches the same
    // code rather than a second copy of it. What is left here is this host's
    // own machine: which stage is up, what the spinner says, and when its
    // stopwatch started.
    let mut lock = InWindowLock::new(
        teardown,
        rebuild_vault,
        result.clone(),
        relocked.clone(),
        vault_handles.clone(),
    );

    let mut build_sign_in = Some(build_sign_in);

    let mut vault_fn: Option<vault_window::VaultFrameFn> = Some(vault_frame);
    let mut login: Option<(login_ui::LoginFrameFn, login_ui::LoginFrameHandles)> = None;

    let mut stage = Stage::Vault;
    // The message the spinner shows. A LOCAL and not a parameter, because it
    // changes mid-stage: the teardown and the post-sign-in repopulate are the
    // same `Stage::Working`. See [`LOCK_MESSAGE`].
    let mut working_message: &'static str = lock_message();
    // Restarted on every ENTRY to the working stage, not once. The stage is
    // entered twice on the lock path, and a stopwatch started at the first
    // entry would charge the repopulate for however long the user spent typing
    // their master password -- a deadline that fires while the backend is
    // healthily coming up, which throws away the sign-in that just happened.
    let mut working_since: Option<Instant> = None;
    let mut closing = Closing::not_yet();

    run_the_one_window(options, move |ui, frame| {
        if stages_for_closure.borrow().last() != Some(&stage) {
            stages_for_closure.borrow_mut().push(stage);
            log::info!("vault window: showing {stage:?}");
        }

        match stage {
            Stage::Vault => {
                if let Some(vault_fn) = vault_fn.as_mut() {
                    vault_fn(ui);
                }
                // The lock catch is [`InWindowLock::catch_the_lock`]'s; what
                // is decided here is only where the window goes next, which is
                // the machine's business and not the lock's.
                if lock.catch_the_lock(ui.ctx(), &mut vault_fn) {
                    if let Next::Show(next) = advance(stage, Event::Locked) {
                        stage = next;
                        if next == Stage::Working {
                            working_message = lock_message();
                            working_since = Some(Instant::now());
                        }
                    }
                    ui.ctx().request_repaint();
                }
            }
            Stage::SignIn => {
                if login.is_none() {
                    if let Some(build) = build_sign_in.take() {
                        login = Some(build());
                    }
                }
                if let Some((login_fn, login_handles)) = login.as_mut() {
                    login_fn(ui, frame);
                    if let Some(produced) = login_handles.take_token() {
                        lock.hand_over_the_token(produced);
                        if let Next::Show(next) = advance(stage, Event::SignedIn) {
                            stage = next;
                            if next == Stage::Working {
                                working_message = after_sign_in_message;
                                working_since = Some(Instant::now());
                            }
                        }
                        ui.ctx().request_repaint();
                    }
                }
            }
            // **Unreachable on this host, and returned from rather than
            // drawn.** Nothing here builds a `login_ui::second_factor_channel`,
            // so no worker can reach a prompt and no `SecondFactorNeeded` can
            // be raised; the arm exists because `Stage` is one enum shared by
            // three hosts. Reported once and left on the stage it cannot leave
            // -- a `Close` here would end a window that has a perfectly good
            // vault behind it.
            Stage::SecondFactor => {
                log::error!(
                    "this window reached the second-factor stage, which it has no card for"
                );
                let _ = frame;
            }
            // Unreachable for the same reason, one step further along: this
            // host builds no sign-in card and no code stage, so there is
            // nothing here that could offer the API-key link either.
            Stage::ApiKey => {
                log::error!("this window reached the API-key stage, which it has no card for");
                let _ = frame;
            }
            Stage::Working => {
                match loading_ui::draw_working_body(
                    ui,
                    working_message,
                    login_ui::CloseControl::Disabled,
                ) {
                    login_ui::ChromeAction::Minimize => ui
                        .ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                    login_ui::ChromeAction::Close | login_ui::ChromeAction::None => {}
                }

                refuse_close_while_working(ui.ctx(), closing);

                if !closing.decided() {
                    match lock.answer_the_teardown(&mut vault_fn) {
                        Ok(event) => {
                            match advance(stage, event) {
                                Next::Show(next) => stage = next,
                                Next::Close => {
                                    // `relocked` stays SET here, so the caller
                                    // does not re-run the recovery: this
                                    // teardown already ran and already
                                    // authenticated, and the reason there is
                                    // no vault is that the backend would not
                                    // come back -- which `resettle_session_
                                    // with` has already answered by standing
                                    // autofill down. A second pass would ask
                                    // for the master password the user just
                                    // gave, to retry the thing that just
                                    // failed.
                                    log::warn!(
                                        "the lock's recovery produced no vault to show; the \
                                         session is torn down and stays down, so the window \
                                         closes to the tray rather than asking for the master \
                                         password a second time"
                                    );
                                    close_this_window(ui.ctx(), &mut closing);
                                }
                            }
                            ui.ctx().request_repaint();
                        }
                        Err(err) => {
                            let elapsed = working_since.map_or(Duration::ZERO, |at| at.elapsed());
                            match poll_working(err, elapsed) {
                                WorkPoll::KeepWaiting => {
                                    ui.ctx().request_repaint_after(WORKING_POLL)
                                }
                                WorkPoll::Failed(why) => {
                                    lock.retract_if_the_teardown_never_ran(why);
                                    give_up_working(ui.ctx(), &mut closing, why, elapsed);
                                    ui.ctx().request_repaint();
                                }
                            }
                        }
                    }
                }
            }
        }
    });

    let stages = stages.borrow().clone();
    let relocked = *relocked.borrow();
    let result = finish_the_locked_session(&result, &vault_handles);
    VaultSessionOutcome { result, stages, relocked }
}

/// What one run of [`run_from_working`] produced.
pub struct WarmLaunchOutcome<P> {
    /// Whatever the caller's `prepare` answered, if it answered before the
    /// window ended. `None` means it never did: the user closed the spinner,
    /// the worker died, or [`WORKING_DEADLINE`] fired.
    ///
    /// **It may have been emptied.** `build_vault` is handed `&mut P` and is
    /// expected to move the vault out of it, exactly as [`run`]'s is -- so a
    /// `Some` here whose vault stage really ran is a husk, and the caller must
    /// not read items back out of it. See `main`'s use, which probes again
    /// rather than trusting this on any path where the vault was not shown.
    pub prepared: Option<P>,
    /// The vault session's outcome -- lock, re-auth, Preferences, account
    /// switch, or a plain close. `Some` **only if the vault stage was actually
    /// entered**, which makes it the one honest answer to "did this launch end
    /// up showing the user their vault".
    pub vault: Option<vault_window::VaultWindowResult>,
    /// Every stage the window actually PAINTED, in order. Same evidence
    /// [`StartupOutcome::stages`] is.
    pub stages: Vec<Stage>,
    /// **Whether the user closed the window while the spinner was up.**
    ///
    /// Not a failure and must not be treated as one: it is the escape hatch
    /// this host deliberately keeps (see the ✕ argument on [`run_from_working`]),
    /// and the thing it says is "stop showing me a window", not "the backend is
    /// broken". The caller's response to it is therefore a QUIETER retry than
    /// its response to a failure -- see `main`'s cached-session arm.
    pub abandoned: bool,
}

/// **The third host: a launch that already has a session -- spinner, then
/// vault, in one window.**
///
/// The report: "On start there is another window Setting up your vault and then
/// actual window loads - should be same actual window with spinner". That
/// launch is the one with a good cached session, and until this existed it was
/// the one launch in the app that still showed two windows in sequence: a
/// 360x220 `loading_ui::show_while` spinner, OS-centred, which appeared for as
/// long as `bw serve` took to answer (8s in the reporter's own log) and then
/// vanished, followed later by the vault window somewhere else on screen. Two
/// windows, two sizes, two positions, and a gap between them.
///
/// This is the same machine [`run`] runs, entered one stage later. `run` starts
/// at [`Stage::SignIn`] because that launch has no session; this one starts at
/// [`Stage::Working`] because it does. There is no third transition table --
/// `advance(Working, WorkReady)` is the same edge both hosts take -- and no
/// third window: [`run_the_one_window`] opens it, at
/// [`the_vault_windows_viewport`], so the window that shows the spinner IS the
/// window that shows the item list, at the vault's own size and position from
/// its very first frame. Nothing moves when the content swaps.
///
/// # Its ✕ is LIVE, and that is the difference from [`run`]'s working stage
///
/// `run`'s spinner is `CloseControl::Disabled` and refuses Alt+F4 as well,
/// because closing it strands the sign-in the user just paid for. Nothing here
/// is owed that: the session came off disk, `bw serve` was started by `main`
/// BEFORE this window and `main` still holds the `Child`, so a close here
/// strands no process and loses no typing. The old spinner window could always
/// be closed (`show_while` passes `CloseControl::Active`), and a merged window
/// that took that away would be a spinner with no ✕, no tray -- `build_tray`
/// runs after this returns -- and no way out but Task Manager, for up to
/// [`WORKING_DEADLINE`]. So the ✕ stays live, Alt+F4 is honoured, and both are
/// reported as [`WarmLaunchOutcome::abandoned`] rather than as a failure.
///
/// # What a failure does
///
/// It closes the window, and that is deliberate rather than a shortcut. A
/// failure here means the vault backend never became usable, and the response
/// this app has always had for that is `main`'s recovery -- kill `bw serve`,
/// send the user back through the master password, restart, wait again -- which
/// opens windows of its own and cannot run from inside a frame closure. So this
/// host does exactly what [`run`]'s working stage does on the same event: takes
/// `advance(Working, WorkFailed) == Next::Close`, closes, and leaves the
/// recovery to the caller, which can tell the two apart because `prepared` is
/// `Some(Err(..))` for a probe that failed and `None` for one that never
/// answered at all.
///
/// `prepare` runs on a detached worker thread and is the slow part -- the
/// readiness probe. It may not run on the frame thread, or the window freezes
/// exactly where it is meant to be showing a spinner. `build_vault` runs on
/// THIS thread, in the frame that drains the worker: it is the caller's chance
/// to seed the cache and then `vault_window::build_frame`, and `None` from it
/// is the failure above.
///
/// There is no `teardown` and no `rebuild_vault`, so a lock in this window
/// closes it and `main` dispatches the lock through `open_vault_window`'s first
/// pass exactly as it does for [`run`]'s vault outcome. That is one blink on a
/// path the user asked nothing about, and wiring the in-window teardown here
/// would mean parking the estate for this launch too -- a great deal of
/// machinery for a case the report does not mention.
pub fn run_from_working<P, W, V>(
    working_message: &'static str,
    prepare: W,
    build_vault: V,
) -> WarmLaunchOutcome<P>
where
    P: Send + 'static,
    W: FnOnce() -> P + Send + 'static,
    V: FnOnce(
            &mut P,
        ) -> Option<(vault_window::VaultFrameFn, vault_window::VaultFrameHandles)>
        + 'static,
{
    // **Spawned before the window, not on its first frame.** The probe is the
    // whole wait this window exists to cover, and starting it after eframe has
    // built an OS window and a font atlas would add that to a wait the user is
    // already timing with their own patience.
    let (work_tx, work_rx) = mpsc::channel::<P>();
    std::thread::spawn(move || {
        let _ = work_tx.send(prepare());
    });

    // Read back after the event loop returns, for the reason every window in
    // this crate uses `Rc<RefCell<_>>`: the update closure is `FnMut + 'static`
    // and cannot hand anything back, and eframe runs it on this thread, which
    // is blocked inside `run_ui_native` throughout.
    let prepared: Rc<RefCell<Option<P>>> = Rc::new(RefCell::new(None));
    let vault_handles: Rc<RefCell<Option<vault_window::VaultFrameHandles>>> =
        Rc::new(RefCell::new(None));
    let stages: Rc<RefCell<Vec<Stage>>> = Rc::new(RefCell::new(Vec::new()));
    let abandoned: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));

    let prepared_for_closure = prepared.clone();
    let vault_handles_for_closure = vault_handles.clone();
    let stages_for_closure = stages.clone();
    let abandoned_for_closure = abandoned.clone();

    let mut build_vault = Some(build_vault);
    let mut vault_fn: Option<vault_window::VaultFrameFn> = None;
    let mut stage = Stage::Working;
    // Started here rather than on the first frame: the worker is already
    // running, so a stopwatch that only starts once eframe has a window would
    // credit the stage time it has already spent.
    let working_since = Instant::now();
    let mut closing = Closing::not_yet();

    run_the_one_window(the_vault_windows_viewport(), move |ui, frame| {
        // Recorded on the frame the stage is actually PAINTED, deduplicated so
        // this is a list of stages rather than a list of frames.
        if stages_for_closure.borrow().last() != Some(&stage) {
            stages_for_closure.borrow_mut().push(stage);
            log::info!("warm launch window: showing {stage:?}");
        }

        match stage {
            Stage::Working => {
                // **`CloseControl::Active`, and the one place this host differs
                // from the other two.** See this function's own doc for why
                // abandoning is allowed here and refused there.
                match loading_ui::draw_working_body(
                    ui,
                    working_message,
                    login_ui::CloseControl::Active,
                ) {
                    login_ui::ChromeAction::Close => {
                        log::info!(
                            "the warm launch window was closed while the vault backend was \
                             still starting; nothing is stranded by that -- `main` owns the \
                             `bw serve` this window did not start -- so the close is honoured"
                        );
                        *abandoned_for_closure.borrow_mut() = true;
                        close_this_window(ui.ctx(), &mut closing);
                    }
                    login_ui::ChromeAction::Minimize => ui
                        .ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                    login_ui::ChromeAction::None => {}
                }

                // **Alt+F4 and the system menu, honoured and recorded.**
                // `refuse_close_while_working` is deliberately NOT called here:
                // it is the other hosts' answer to a close that would strand a
                // backend they own, and refusing it here would take away the
                // escape hatch this stage is required to keep. What it IS worth
                // doing is noticing, so a close that came in around the chrome
                // reaches the caller as the same abandonment the ✕ does, and so
                // the drain below stops on the same frame.
                //
                // Through `close_this_window` rather than a bare
                // `closing.decide()`, which is the one place the flag may be
                // moved at all (see
                // `the_refusal_starts_armed_and_is_stood_down_in_exactly_one_place`).
                // The `ViewportCommand::Close` it also sends is not ceremony to
                // satisfy that guard: this arm is reached from a
                // `close_requested` the window has not acted on yet, and asking
                // for the close it is already reporting is what makes it happen.
                if !closing.decided() && ui.ctx().input(|i| i.viewport().close_requested()) {
                    *abandoned_for_closure.borrow_mut() = true;
                    close_this_window(ui.ctx(), &mut closing);
                }

                // Not polled once the stage has decided to end -- the same
                // guard `run`'s working stage keeps, and for the same reason: a
                // drain after the decision reports a true fact about the
                // channel as a false story about the run.
                if !closing.decided() {
                    match work_rx.try_recv() {
                        Ok(mut work) => {
                            let built =
                                build_vault.take().and_then(|build| build(&mut work));
                            *prepared_for_closure.borrow_mut() = Some(work);
                            let event = match built {
                                Some((vault, handles)) => {
                                    vault_fn = Some(vault);
                                    *vault_handles_for_closure.borrow_mut() = Some(handles);
                                    Event::WorkReady
                                }
                                None => Event::WorkFailed,
                            };
                            match advance(stage, event) {
                                Next::Show(next) => stage = next,
                                Next::Close => {
                                    log::warn!(
                                        "the warm launch window has no vault to show; closing \
                                         so the startup recovery can run"
                                    );
                                    close_this_window(ui.ctx(), &mut closing);
                                }
                            }
                            ui.ctx().request_repaint();
                        }
                        Err(err) => match poll_working(err, working_since.elapsed()) {
                            WorkPoll::KeepWaiting => ui.ctx().request_repaint_after(WORKING_POLL),
                            WorkPoll::Failed(why) => {
                                give_up_working(
                                    ui.ctx(),
                                    &mut closing,
                                    why,
                                    working_since.elapsed(),
                                );
                                ui.ctx().request_repaint();
                            }
                        },
                    }
                }
            }
            Stage::Vault => {
                // The vault window's own frame, in this window. It draws its own
                // chrome, its own resize handles and its own close, and it
                // reports lock / re-auth / Preferences / switch through the
                // handles exactly as it does when a tray click opens it.
                if let Some(vault_fn) = vault_fn.as_mut() {
                    vault_fn(ui);
                }
            }
            // **Unreachable, and closed rather than drawn.** No edge of
            // `advance` reaches `SignIn` except `(Working, TeardownDone)`, and
            // this host has no teardown to finish -- it never locks in-window.
            // Drawn as a blank frame this would be a window with nothing in it
            // and no way to tell why; closed, `main` runs the recovery it runs
            // for every other way this window can end without a vault.
            Stage::SignIn => {
                if !closing.decided() {
                    log::error!(
                        "the warm launch window reached the sign-in stage, which it has no card \
                         for; closing so the startup recovery can run"
                    );
                    close_this_window(ui.ctx(), &mut closing);
                }
                let _ = frame;
            }            // Unreachable for the same reason, one step further along: this
            // host has no sign-in card, so it has nothing that could ask for a
            // second factor either.
            Stage::SecondFactor => {
                if !closing.decided() {
                    log::error!(
                        "the warm launch window reached the second-factor stage, which it has \
                         no card for; closing so the startup recovery can run"
                    );
                    close_this_window(ui.ctx(), &mut closing);
                }
                let _ = frame;
            }
            // And one step further along again: no sign-in card means no link
            // to the API-key stage, so nothing here can reach it.
            Stage::ApiKey => {
                if !closing.decided() {
                    log::error!(
                        "the warm launch window reached the API-key stage, which it has no \
                         card for; closing so the startup recovery can run"
                    );
                    close_this_window(ui.ctx(), &mut closing);
                }
                let _ = frame;
            }
        }
    });

    let stages = stages.borrow().clone();
    if !stages.contains(&Stage::Vault) {
        log::warn!(
            "the warm launch window closed without ever showing the vault; stages were {stages:?}"
        );
    }
    // The vault session ends the way EVERY vault session ends -- `finish`
    // persists the geometry and reads the outcome cells. Not
    // `finish_the_locked_session`: that one merges a PRE-LOCK session's cells
    // with a rebuilt one's, and this host has no lock, so there is only ever
    // the one set to read. `None` when the vault stage was never entered, which
    // is the difference between "the user closed their vault" and "the user
    // never saw it".
    let vault = vault_handles.borrow().as_ref().map(|handles| handles.finish());
    // Into a local first: a temporary `RefMut` living inside the struct
    // expression would still be borrowing after the `Rc` it borrows from is
    // dropped.
    let prepared = prepared.borrow_mut().take();
    let abandoned = *abandoned.borrow();
    WarmLaunchOutcome { prepared, vault, stages, abandoned }
}

/// **The fourth host: the recovery, in the window the launch was already
/// using** -- design turn 7.
///
/// # The defect this exists for
///
/// The merged launch hosts above fixed the ordinary launches, and one path was
/// left behind: the recovery. `main`'s `wait_for_vault_ready_with_spinner`
/// still called `loading_ui::show_while`, which opens a 360x220 window of its
/// own. The owner ran a launch where `bw serve` never became reachable and got
/// exactly that -- a small window captioned "Setting up your vault...", then a
/// second small window captioned "Signed in -- starting your vault...", then a
/// modal error box that ended the process. Their words: "why this window
/// again? it should be normal window from the start."
///
/// # The window shape, and what it costs
///
/// **One reopened window that owns the whole recovery sequence, retries
/// included.** By the time a recovery runs, the launch window has already
/// closed: [`run_from_working`] RETURNS on a failed probe, deliberately (see
/// its "What a failure does"), because the recovery kills `bw serve`, sends the
/// user back through the master password and restarts -- none of which can run
/// inside a frame closure. Keeping that window alive across the retry would
/// mean lifting the whole kill/reauthenticate/restart sequence into a worker
/// and parking the estate for the warm launch too, which is the machinery
/// `run_from_working`'s own doc declines for the same reason.
///
/// So the window closes and this one opens. **The cost is one blink**, and it
/// is bounded to that: this host opens at [`the_vault_windows_viewport`], the
/// same size and position the launch window had and the vault will have, so
/// nothing resizes and nothing re-centres -- what the user sees is the same
/// frame, redrawn. What they no longer see is a 360x220 dialog, a second one
/// after it, or a modal box with an OK button that exits.
///
/// # Retry, and what happens when it runs out
///
/// [`RECOVERY_ATTEMPTS`] probes in total: the one this host starts with, and
/// two more the user can ask for by pressing Retry. Each is a fresh run of
/// `probe` on a fresh worker thread, so a Retry is a real readiness probe and
/// not a redraw. When the last one fails the body stops offering the button
/// and says what is left instead (`RetryOffer::Spent`) -- no greyed control,
/// for the reason `loading_ui`'s own `RetryOffer` records. The caller then
/// gets [`RecoveryOutcome::Unreachable`] and decides; nothing here exits.
///
/// # Its ✕ is live in every body
///
/// Same argument as [`run_from_working`]'s, and stronger: this window can sit
/// on an unreachable backend indefinitely, and a screen a user cannot leave is
/// what the merged-window work already fixed once. A close is
/// [`RecoveryOutcome::Abandoned`] -- "stop showing me a window", not "the
/// backend is broken" -- and callers answer the two differently.
///
/// # The way out that is not the backend
///
/// `local_copy` is asked, **every frame**, whether there is an encrypted copy
/// of the vault on this machine. Design 7's slow and unreachable bodies both
/// draw a way into it -- *Open the local copy*, *Continue offline* -- and
/// [`loading_ui::LocalCopy`] is what decides whether either is drawn at all.
///
/// A closure and not a value, for the same reason the footer's hotkey line is
/// read per frame: the answer changes under this window. A user who cancelled
/// the Hello prompt at startup has a copy sitting there and no key for it;
/// that copy is offered, pressing the button asks for the key again, and the
/// answer this closure gives afterwards is a different one. A `LocalCopy`
/// captured once at the top would be a claim about the disk made before any
/// of that happened.
///
/// Pressing it ends the window with [`RecoveryOutcome::OpenLocalCopy`]. This
/// host does not open anything itself -- it has no vault, only a `probe` that
/// produces one -- and the caller, which has the cache, does.
pub fn run_recovery<T, F, L>(
    account: Option<String>,
    probe: F,
    local_copy: L,
) -> RecoveryOutcome<T>
where
    T: Send + 'static,
    F: Fn() -> Result<T, String> + Send + Clone + 'static,
    L: Fn() -> loading_ui::LocalCopy + 'static,
{
    fn spawn_probe<T, F>(probe: &F) -> mpsc::Receiver<Result<T, String>>
    where
        T: Send + 'static,
        F: Fn() -> Result<T, String> + Send + Clone + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let probe = probe.clone();
        std::thread::spawn(move || {
            let _ = tx.send(probe());
        });
        rx
    }

    // Read back after the event loop returns, for the reason every window in
    // this crate uses `Rc<RefCell<_>>`.
    let ready: Rc<RefCell<Option<T>>> = Rc::new(RefCell::new(None));
    let unreachable: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let ready_cell = ready.clone();
    let unreachable_cell = unreachable.clone();

    let mut rx = spawn_probe(&probe);
    // Restarted by every Retry, so the seconds the slow body shows are the
    // seconds THIS attempt has been running -- not the age of the window.
    let mut attempt_started = Instant::now();
    let mut attempts_used: u32 = 1;
    let mut failure: Option<String> = None;
    let mut closing = Closing::not_yet();

    let offline = Rc::new(RefCell::new(false));
    let offline_cell = offline.clone();

    run_the_one_window(the_vault_windows_viewport(), move |ui, _frame| {
        // PromptAction here, once per frame, so both bodies are told the same thing
        // on the same frame and neither can be drawn from a stale answer.
        let local = local_copy();
        let body = match failure {
            Some(_) => loading_ui::FirstWindowBody::Unreachable {
                retry: if attempts_used < RECOVERY_ATTEMPTS {
                    loading_ui::RetryOffer::Offered
                } else {
                    loading_ui::RetryOffer::Spent
                },
                local,
            },
            // **The threshold is `loading_ui`'s, applied to a real
            // `Instant`.** A body picked here from a literal would be a
            // second copy of the rule the design states once.
            None => loading_ui::waiting_body(attempt_started.elapsed(), local),
        };

        let outcome = loading_ui::draw_first_window_body(
            ui,
            body,
            loading_ui::FirstWindowFooter {
                account: account.as_deref(),
                // Read every frame rather than captured once: the answer can
                // change under this window, and a footer that cached it would
                // be a claim about the shortcut made before the attempt.
                hotkey: crate::hotkey::availability(crate::app::FillShortcut::Picker),
                // From the same published cell as the status directly above,
                // and read in the same frame, so the line can never name one
                // chord's combination beside another chord's state -- see
                // `hotkey::STATUS`, which holds the pair.
                hotkey_chord: &crate::hotkey::published_chord_text(
                    crate::app::FillShortcut::Picker,
                ),
            },
            login_ui::CloseControl::Active,
        );

        match outcome.chrome {
            login_ui::ChromeAction::Close => {
                log::info!(
                    "the recovery window was closed while the vault backend was still \
                     unreachable; nothing is stranded by that -- `main` owns the `bw serve` \
                     this window did not start -- so the close is honoured"
                );
                close_this_window(ui.ctx(), &mut closing);
            }
            login_ui::ChromeAction::Minimize => ui
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            login_ui::ChromeAction::None => {}
        }

        // Alt+F4 and the system menu, honoured for the same reason the ✕ is.
        // `refuse_close_while_working` is deliberately not called here.
        if !closing.decided() && ui.ctx().input(|i| i.viewport().close_requested()) {
            close_this_window(ui.ctx(), &mut closing);
        }

        // **Before Retry**, and before the channel is polled: a user who
        // asked for the local copy has stopped waiting for the backend, and a
        // probe answering on the same frame must not overrule them.
        if outcome.open_local_copy && !closing.decided() {
            log::info!(
                "the recovery window was asked to open the local copy of the vault instead of \
                 waiting for the backend; the readiness attempt in flight is abandoned and its \
                 result will be dropped unheard"
            );
            *offline_cell.borrow_mut() = true;
            // Retracted with it, so a failure already on screen is not also
            // reported as the reason this window ended.
            *unreachable_cell.borrow_mut() = None;
            close_this_window(ui.ctx(), &mut closing);
            return;
        }

        if outcome.retry && !closing.decided() {
            attempts_used += 1;
            log::info!(
                "the recovery window's Retry was pressed; readiness probe attempt \
                 {attempts_used} of {RECOVERY_ATTEMPTS}"
            );
            failure = None;
            // Retracted with it: the outcome must not report a failure the
            // user has already asked this window to try again past.
            *unreachable_cell.borrow_mut() = None;
            attempt_started = Instant::now();
            rx = spawn_probe(&probe);
            ui.ctx().request_repaint();
            return;
        }

        // Not polled once the window has decided to end, and not polled while
        // a failure is on screen -- the same guard the other hosts keep: a
        // drain after the decision reports a true fact about the channel as a
        // false story about the run.
        if closing.decided() || failure.is_some() {
            return;
        }
        match rx.try_recv() {
            Ok(Ok(value)) => {
                *ready_cell.borrow_mut() = Some(value);
                close_this_window(ui.ctx(), &mut closing);
            }
            Ok(Err(why)) => {
                log::warn!("the recovery window's readiness probe failed: {why}");
                *unreachable_cell.borrow_mut() = Some(why.clone());
                failure = Some(why);
                ui.ctx().request_repaint();
            }
            Err(err) => match poll_working(err, attempt_started.elapsed()) {
                WorkPoll::KeepWaiting => ui.ctx().request_repaint_after(WORKING_POLL),
                WorkPoll::Failed(why) => {
                    let message = give_up_message(why, attempt_started.elapsed());
                    log::warn!("the recovery window gave up on this attempt: {message}");
                    *unreachable_cell.borrow_mut() = Some(message.clone());
                    failure = Some(message);
                    ui.ctx().request_repaint();
                }
            },
        }
    });

    if let Some(value) = ready.borrow_mut().take() {
        return RecoveryOutcome::Ready(value);
    }
    // **Above the failure**, deliberately: a window that ended because the
    // user chose the local copy did so with a failure on screen more often
    // than not, and reporting that failure would send the caller down the
    // recovery path the user just declined.
    if *offline.borrow() {
        return RecoveryOutcome::OpenLocalCopy;
    }
    // The window's last failure, if it ended on one. Taken from the outer
    // handle: the closure's clone went with the closure when the event loop
    // returned.
    // Into a local first, for the reason `run_from_working`'s `prepared` is: a
    // temporary `RefMut` living inside the `match` would still be borrowing
    // after the `Rc` it borrows from is dropped.
    let why = unreachable.borrow_mut().take();
    match why {
        Some(why) => RecoveryOutcome::Unreachable(why),
        None => RecoveryOutcome::Abandoned,
    }
}

/// How many readiness probes one recovery window may run: the one it opens
/// with, plus two the user can ask for.
///
/// **Bounded, and bounded by a number rather than by the user's patience.**
/// Each probe spends its own `wait_for_vault_ready` schedule (~30s), so three
/// is already a minute and a half of asking a backend that is not answering.
/// When they are spent the body stops offering Retry and says so, and the
/// caller is handed [`RecoveryOutcome::Unreachable`].
pub const RECOVERY_ATTEMPTS: u32 = 3;

/// How a recovery window ended.
///
/// Three outcomes and not two, for the reason [`WarmLaunchOutcome::abandoned`]
/// is a field rather than a failure: a user closing this window is not evidence
/// that anything is broken, and the callers answer it more quietly than they
/// answer a backend that never came back.
pub enum RecoveryOutcome<T> {
    /// A probe answered, and the vault is ready.
    Ready(T),
    /// The user closed the window (✕ or Alt+F4) without a probe having
    /// answered either way.
    Abandoned,
    /// Every attempt was spent, or the user closed the window with a failure
    /// on screen. Carries the last failure's own words.
    Unreachable(String),
    /// The user pressed *Open the local copy* / *Continue offline*.
    ///
    /// **Not a failure**, even though the window was usually showing one when
    /// it was pressed: it is an instruction about where to get the vault
    /// from, and a caller that folded it into [`Self::Unreachable`] would run
    /// the kill-and-reauthenticate recovery over a user who just said they
    /// want what is already on the disk.
    ///
    /// Carries nothing. This host has no vault and no cache -- only a `probe`
    /// it has been told to stop waiting on. The caller owns the copy and
    /// opens it.
    OpenLocalCopy,
}

#[cfg(test)]
mod transition_tests {
    use super::*;

    /// The whole table, spelled out rather than derived, so a rewritten
    /// `advance` cannot be checked against itself.
    #[test]
    fn signing_in_leads_to_the_spinner_and_the_spinner_leads_to_the_vault() {
        assert_eq!(
            advance(Stage::SignIn, Event::SignedIn),
            Next::Show(Stage::Working),
            "a produced token does not move the window to the spinner, so the card stays up \
             with nothing happening on it"
        );
        assert_eq!(
            advance(Stage::Working, Event::WorkReady),
            Next::Show(Stage::Vault),
            "the vault is never shown: the user signs in, watches a spinner, and is dropped \
             to the tray without the vault they just unlocked -- which is the half of the \
             report that was never about window count"
        );
    }

    /// **The code stage sits between the card and the spinner**, and the two
    /// ways out of it are the two things that can happen: a completed factor
    /// goes on to the spinner, an abandoned one goes BACK to the card.
    #[test]
    fn the_code_stage_sits_between_the_card_and_the_spinner() {
        assert_eq!(
            advance(Stage::SignIn, Event::SecondFactorNeeded),
            Next::Show(Stage::SecondFactor)
        );
        assert_eq!(
            advance(Stage::SecondFactor, Event::SecondFactorDone),
            Next::Show(Stage::Working),
            "a completed factor enters the spinner exactly as a password-only sign-in does"
        );
        assert_eq!(
            advance(Stage::SecondFactor, Event::SecondFactorAbandoned),
            Next::Show(Stage::SignIn),
            "backing out returns to the card, not to a closed window: the user still has \
             an account to sign into"
        );
    }

    /// **The API-key card is reachable from BOTH places the design names**,
    /// and it leaves the way a sign-in leaves.
    #[test]
    fn the_api_key_card_is_reached_from_the_card_and_from_the_blocked_factor() {
        assert_eq!(advance(Stage::SignIn, Event::ApiKeyChosen), Next::Show(Stage::ApiKey));
        assert_eq!(
            advance(Stage::SecondFactor, Event::ApiKeyChosen),
            Next::Show(Stage::ApiKey),
            "a Duo account is told to use an API key, so the message must be able to get \
             the user there"
        );
        assert_eq!(
            advance(Stage::ApiKey, Event::ApiKeyDone),
            Next::Show(Stage::Working),
            "a finished API-key sign-in enters the spinner exactly as a password one does"
        );
        assert_eq!(
            advance(Stage::ApiKey, Event::ApiKeyAbandoned),
            Next::Show(Stage::SignIn),
            "backing out returns to the card: the user still has an account to sign into"
        );
        assert_eq!(
            advance(Stage::ApiKey, Event::SignedIn),
            Next::Show(Stage::ApiKey),
            "a stale SignedIn must not skip the key pair"
        );
        // Positive control: the table still moves for the events it owns.
        assert_eq!(advance(Stage::ApiKey, Event::ApiKeyDone), Next::Show(Stage::Working));
    }

    /// The stage does not become a hole in the table. A `SignedIn` arriving
    /// while the code box is up is a no-op, not a jump past the factor.
    #[test]
    fn the_code_stage_ignores_events_that_are_not_about_it() {
        assert_eq!(
            advance(Stage::SecondFactor, Event::SignedIn),
            Next::Show(Stage::SecondFactor),
            "a stale SignedIn must not skip the factor"
        );
        assert_eq!(
            advance(Stage::SecondFactor, Event::WorkReady),
            Next::Show(Stage::SecondFactor)
        );
        // Positive control: the table still moves for the events it owns.
        assert_eq!(
            advance(Stage::SecondFactor, Event::SecondFactorDone),
            Next::Show(Stage::Working)
        );
    }

    /// And the second factor's own events do nothing to the stages they are
    /// not about, so a request that arrives one frame late cannot drag the
    /// vault back to a code box.
    #[test]
    fn the_second_factors_events_do_not_disturb_the_other_stages() {
        for stage in [Stage::Working, Stage::Vault] {
            for event in [
                Event::SecondFactorNeeded,
                Event::SecondFactorDone,
                Event::SecondFactorAbandoned,
            ] {
                assert_eq!(
                    advance(stage, event),
                    Next::Show(stage),
                    "{event:?} moved the window off {stage:?}"
                );
            }
        }
        // Control: the one pair among these stages that IS a transition still
        // is, so the loop above is about events being inert and not about
        // `advance` having stopped moving at all.
        assert_eq!(advance(Stage::Vault, Event::Locked), Next::Show(Stage::Working));
    }

    #[test]
    fn work_that_produced_no_vault_ends_the_window() {
        assert_eq!(
            advance(Stage::Working, Event::WorkFailed),
            Next::Close,
            "a failed startup leaves the spinner up forever instead of closing so `main`'s \
             recovery can run"
        );
    }

    /// Every stage is reachable from the first one by SOME sequence of events.
    /// Written as a walk rather than as three assertions about `advance`,
    /// because "the table is right" and "the table connects" are different
    /// claims and this codebase has shipped the first without the second.
    #[test]
    fn the_vault_is_reachable_from_the_sign_in_card() {
        let mut stage = Stage::SignIn;
        let mut seen = vec![stage];
        for event in [Event::SignedIn, Event::WorkReady] {
            match advance(stage, event) {
                Next::Show(next) => {
                    if next != stage {
                        stage = next;
                        seen.push(stage);
                    }
                }
                Next::Close => break,
            }
        }
        assert_eq!(
            seen,
            vec![Stage::SignIn, Stage::Working, Stage::Vault],
            "the walk from the sign-in card does not reach the vault"
        );
    }

    // The hand-written list of refused pairs that used to be here is now the
    // exhaustive walk in `lock_transition_tests::
    // an_event_that_does_not_belong_to_the_current_stage_moves_nothing`. Two
    // new events took it from six entries to ten, and a hand-written ten is a
    // list the next event silently under-counts -- so it is derived from the
    // two variant lists and the one list of moves instead, with a count
    // control that fails if either variant list loses a member.
    //
    // The positive control that used to sit at the bottom of it -- that the
    // comparison can tell a move from a stay -- moved with it.
}

/// The working stage's watchdog, decided away from the frame closure so it can
/// be asserted at all.
///
/// Every test here is about a window the user cannot close: while the stage is
/// up there is no live ✕, no tray icon (`tray::build_tray` runs after
/// `app_window::run` returns) and therefore no Quit item anywhere in the
/// process. Anything that reaches "keep waiting" and stays there is Task
/// Manager.
#[cfg(test)]
mod working_watchdog_tests {
    use super::*;

    /// **The reported defect, as an assertion.** A worker that panics drops its
    /// sender; with the closure holding no second one, `try_recv` answers
    /// `Disconnected` -- and this is what that must mean.
    #[test]
    fn a_worker_that_died_ends_the_stage_rather_than_being_polled_forever() {
        assert_eq!(
            work_channel_poll(mpsc::TryRecvError::Disconnected),
            WorkPoll::Failed(WorkFailure::WorkerDied),
            "a dead worker is treated as a busy one, so the spinner polls a channel nothing \
             can ever send on again -- with no ✕, no tray and no Quit, that is Task Manager"
        );
        assert_eq!(
            work_channel_poll(mpsc::TryRecvError::Empty),
            WorkPoll::KeepWaiting,
            "a worker that simply has not answered yet ends the stage, which throws away a \
             healthy sign-in on any machine slower than this one"
        );
    }

    /// The `Disconnected` half is real only if the channel can actually produce
    /// it -- which is the whole reason the closure hands the worker its sender
    /// instead of a clone. Asserted against a live channel of the same shape,
    /// because "the mapping is right" and "the input ever occurs" are the two
    /// claims this codebase keeps shipping one of.
    #[test]
    fn a_sender_that_only_the_worker_holds_disconnects_when_the_worker_dies() {
        let (tx, rx) = mpsc::channel::<u32>();
        let worker = std::thread::spawn(move || {
            let _tx = tx;
            panic!("the worker died before sending");
        });
        assert!(worker.join().is_err(), "control: the worker was supposed to panic");
        assert_eq!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected),
            "the receiver never learns its worker is gone, so `Disconnected` is a case that \
             cannot occur and the arm handling it is dead code"
        );
        // The negative control: a second sender kept behind -- the shape the
        // closure had -- and the same dead worker is indistinguishable from a
        // slow one. This is the bug, reproduced.
        let (tx, rx) = mpsc::channel::<u32>();
        let kept = tx.clone();
        let worker = std::thread::spawn(move || {
            let _tx = tx;
            panic!("the worker died before sending");
        });
        assert!(worker.join().is_err());
        assert_eq!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Empty),
            "control: with a sender kept behind, a dead worker no longer reads as Empty -- so \
             the test above proves nothing about handing the worker the only sender"
        );
        drop(kept);
    }

    /// A worker that is alive and never answers keeps the channel open, so the
    /// clock is the only thing left.
    #[test]
    fn a_live_worker_that_never_answers_is_bounded_by_the_deadline() {
        assert_eq!(
            work_deadline_poll(Duration::ZERO),
            WorkPoll::KeepWaiting,
            "the stage gives up on its own first frame"
        );
        assert_eq!(
            work_deadline_poll(WORKING_DEADLINE - Duration::from_millis(1)),
            WorkPoll::KeepWaiting,
            "the stage gives up a millisecond early, which on a slow machine throws away a \
             sign-in that was about to land"
        );
        assert_eq!(
            work_deadline_poll(WORKING_DEADLINE),
            WorkPoll::Failed(WorkFailure::Deadline),
            "the stage is not bounded by the clock either, so an untimed `bw sync` on a hung \
             network is a window with no way out"
        );
        assert_eq!(
            work_deadline_poll(WORKING_DEADLINE * 100),
            WorkPoll::Failed(WorkFailure::Deadline),
            "the deadline is a moment rather than a bound: past it, the stage waits again"
        );
    }

    /// The combination, including the ordering: a dead worker is reported as
    /// dead even when the deadline has also passed.
    #[test]
    fn the_two_halves_combine_and_a_dead_worker_is_named_as_one() {
        assert_eq!(
            poll_working(mpsc::TryRecvError::Empty, Duration::ZERO),
            WorkPoll::KeepWaiting
        );
        assert_eq!(
            poll_working(mpsc::TryRecvError::Empty, WORKING_DEADLINE),
            WorkPoll::Failed(WorkFailure::Deadline),
            "`poll_working` ignores the clock, so only a dead worker can end the stage"
        );
        assert_eq!(
            poll_working(mpsc::TryRecvError::Disconnected, Duration::ZERO),
            WorkPoll::Failed(WorkFailure::WorkerDied),
            "`poll_working` ignores the channel, so a panicking worker still polls forever"
        );
        assert_eq!(
            poll_working(mpsc::TryRecvError::Disconnected, WORKING_DEADLINE * 10),
            WorkPoll::Failed(WorkFailure::WorkerDied),
            "a panicked worker is reported as a timeout, which sends the next person \
             investigating this to the network rather than to the panic"
        );
        // Both reasons say something, and something different: this is the only
        // record of which of the two happened on a user's machine.
        assert_ne!(
            WorkFailure::WorkerDied.reason(),
            WorkFailure::Deadline.reason()
        );
        assert!(!WorkFailure::Deadline.reason().is_empty());
    }

    /// **Both endings are endings the user can leave.** `WorkFailed` is only a
    /// fix if what it lands on is not another stage with a ghosted ✕ -- and
    /// there is no fourth stage: it closes the window, which returns from `run`
    /// and hands `main` its existing `recover_from_failed_vault_wait`.
    #[test]
    fn every_way_the_stage_can_give_up_closes_the_window() {
        for (err, elapsed) in [
            (mpsc::TryRecvError::Disconnected, Duration::ZERO),
            (mpsc::TryRecvError::Empty, WORKING_DEADLINE),
        ] {
            let WorkPoll::Failed(_) = poll_working(err, elapsed) else {
                panic!("{err:?} after {elapsed:?} does not end the stage at all");
            };
            assert_eq!(
                advance(Stage::Working, Event::WorkFailed),
                Next::Close,
                "the stage gives up into a stage rather than out of the window -- and every \
                 stage this window has except the vault refuses to close"
            );
        }
    }

    /// The deadline is derived from the numbers the crate already agrees on, so
    /// a change to any of them moves it rather than leaving it stale.
    #[test]
    fn the_deadline_covers_every_phase_the_worker_runs() {
        use crate::bw_serve::{BACKEND_OP_TIMEOUT, READINESS_DEADLINE, readiness_schedule};
        use crate::vault_bridge::READ_DEADLINE;
        assert_eq!(
            WORKING_DEADLINE,
            BACKEND_OP_TIMEOUT + READINESS_DEADLINE + READ_DEADLINE * READINESS_ATTEMPTS as u32,
            "the working stage's deadline is no longer the sum of what actually bounds the \
             TWO phases `StartupWork::produce` runs -- an untimed backend start, and the \
             readiness probe's sleeps AND its per-attempt bridge reads -- so a \
             healthy-but-slow startup can be cut off"
        );
        // **There is no third term any more, and its absence is asserted
        // rather than merely omitted.** The third phase was a `bw status`
        // spawn credited `login_ui::STATUS_DEADLINE`; the toolbar's account
        // name now comes off the sign-in card or the `Account` on disk, at no
        // cost. A term for it reappearing here would mean the spawn had come
        // back, and this module would be budgeting for work nobody does.
        //
        // Asserted over the CONST'S OWN DEFINITION and not over the module,
        // because the way the phase would come back is a fourth term added to
        // that sum -- and prose above and below this line discusses the
        // deadline it used to charge, which a module-wide scan would match.
        let definition = include_str!("app_window.rs")
            .split_once("pub const WORKING_DEADLINE: Duration = Duration::from_secs(")
            .expect("the working stage's deadline must still be declared in this module")
            .1
            .split_once(");")
            .expect("its declaration must be terminated")
            .0;
        assert!(
            definition.contains("BACKEND_OP_TIMEOUT"),
            "control: the slice is not the deadline's definition, so the negative below \
             proves nothing"
        );
        assert!(
            !definition.contains("login_ui"),
            "the working stage's deadline charges for a `login_ui` phase again. The only one \
             it ever charged for was a `bw status` spawn, and the startup worker no longer \
             runs one -- so either the spawn is back, or the budget is paying for it anyway"
        );
        // **The claim `READINESS_ATTEMPTS` makes, checked against the real
        // function rather than agreed with it.** `wait_for_vault_ready` calls
        // first and sleeps second, giving up once `attempt >= schedule.len()`,
        // so the call count is one more than the delay count. Recomputed here
        // because `readiness_schedule` builds a `Vec` and cannot run in a
        // `const`.
        assert_eq!(
            readiness_schedule(READINESS_DEADLINE).len() as u64 + 1,
            READINESS_ATTEMPTS,
            "the readiness schedule no longer makes {READINESS_ATTEMPTS} attempts, so the \
             deadline is crediting that phase the wrong amount of network time"
        );
        // The phase the old sum got wrong, stated on its own: the readiness
        // probe costs far more than the deadline it is named after, because
        // `READINESS_DEADLINE` bounds only the sleeps between its attempts.
        assert!(
            READINESS_DEADLINE + READ_DEADLINE * READINESS_ATTEMPTS as u32
                > READINESS_DEADLINE * 4,
            "control: the readiness phase's real bound has collapsed back to roughly its \
             sleep budget, which is the mistake this sum was rewritten to fix"
        );

        // **The one absolute bound -- and the only one here that is.** Every
        // assertion above is a restatement of `WORKING_DEADLINE`'s own
        // definition: each right-hand side is a sub-expression of it, so none
        // of them can fail however far the source constants move. Not a
        // hypothetical: halving `BACKEND_OP_TIMEOUT` drops this deadline from
        // 230s to 185s with all of the above green. The one below is compared
        // against a LITERAL declared in this module, so nothing in `bw_serve`
        // or `vault_bridge` can move both sides at once.
        assert!(
            WORKING_DEADLINE <= SPINNER_PATIENCE,
            "the working stage may now hold a window the user cannot close for longer than \
             anyone will sit in front of it ({WORKING_DEADLINE:?} > {SPINNER_PATIENCE:?}); \
             past this the watchdog is not a way out, it is Task Manager with extra steps"
        );
        // **THE FLOOR IS RETIRED, AND ITS OWN ARGUMENT IS WHAT RETIRED IT.**
        //
        // `MINIMUM_STARTUP_GRACE` was a literal 240s asserted to sit strictly
        // between "the part of startup only this window bounds" and
        // `WORKING_DEADLINE`. It could occupy that gap only because a third
        // phase -- the `bw status`, credited `STATUS_DEADLINE` -- padded the
        // deadline above the phases it covered. That phase is gone, so
        // `WORKING_DEADLINE` IS the sum of the window-bounded phases: the two
        // ends of the gap have met, and a floor between them cannot exist.
        //
        // Nothing is lost, and the retired assertion is what says so. It
        // required `MINIMUM_STARTUP_GRACE < WORKING_DEADLINE` on the grounds
        // that "a floor equal to the sum is not a margin, it is the same claim
        // written twice" -- and the equality at the top of this test is now
        // exactly that claim, made once. The deadline cannot fall below what a
        // cold start needs, not because a literal forbids it, but because it
        // is derived from the same constants: halve `BACKEND_OP_TIMEOUT` and
        // both sides move together. That is the scenario the floor was written
        // to catch, and the structure now makes it unreachable rather than
        // merely detected.
        let still_unbounded_by_the_worker =
            BACKEND_OP_TIMEOUT + READINESS_DEADLINE + READ_DEADLINE * READINESS_ATTEMPTS as u32;
        assert_eq!(
            WORKING_DEADLINE, still_unbounded_by_the_worker,
            "the deadline has drifted away from the phases it covers: it is either paying for \
             work nobody does or cutting off work somebody does"
        );
    }

    /// The longest anyone will sit in front of a spinner with no ✕, no tray and
    /// no Quit before Task Manager is the reasonable response -- and therefore
    /// the point past which a longer watchdog buys nothing, because the user has
    /// already killed the process.
    ///
    /// Six minutes: generous against the ~4m20s the phases above can legitimately
    /// cost, and deliberately not derived from them, so that it is a bound on the
    /// definition rather than a restatement of it.
    ///
    /// Unchanged when phase 3 stopped being an untimed spawn and the deadline
    /// fell to 260s, and unchanged again when phase 3 stopped existing at all
    /// and it fell to 230s. This is a claim about a PERSON -- how long anyone
    /// will sit in front of a spinner with no way out -- and nothing about how
    /// the app spends the time changes it. It simply has more headroom now.
    const SPINNER_PATIENCE: Duration = Duration::from_secs(6 * 60);

    // **`MINIMUM_STARTUP_GRACE` was here, and is gone.** A literal 240s floor
    // under `WORKING_DEADLINE`, which could only exist while a `bw status`
    // phase padded that deadline above the phases it covered. See
    // `the_deadline_covers_every_phase_the_worker_runs`, which retired it and
    // says why the equality it now asserts is the same claim the floor was
    // making.
}

/// **The window's own close, run for real.**
///
/// The frame closure cannot be called by a test -- `eframe::Frame` has no public
/// constructor -- but the three things it does to the viewport are ordinary
/// functions over an `egui::Context`, and a headless `Context` records every
/// command sent to it. So these are behavioural: they send the command and read
/// it back, rather than searching the source for the line that sends it.
///
/// This is the file's central property. The reviewer of `6fc3792` could not
/// construct a state the user cannot leave, but observed that deleting the two
/// `ViewportCommand::Close` lines -- keeping `closing = true` -- left the whole
/// suite green while restoring most of the hang.
#[cfg(test)]
mod window_close_tests {
    use super::*;

    /// Every viewport command one frame sent, in order.
    fn commands_of(output: &egui::FullOutput) -> Vec<egui::ViewportCommand> {
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.commands.clone())
            .unwrap_or_default()
    }

    /// A frame's input, optionally carrying the close the OS reports when the
    /// user hits Alt+F4 -- or that eframe echoes back after this module's own
    /// `ViewportCommand::Close`.
    fn input(close_requested: bool) -> egui::RawInput {
        let mut raw = egui::RawInput::default();
        if close_requested {
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .events
                .push(egui::ViewportEvent::Close);
        }
        raw
    }

    /// **The deleted line, as an assertion.** `closing = true` on its own leaves
    /// the stage refusing nothing and ending nothing: the ✕ is still `Disabled`,
    /// so the window stops asking to close and only Alt+F4 gets through.
    #[test]
    fn the_stage_ending_itself_actually_asks_the_window_to_close() {
        let ctx = egui::Context::default();
        let mut closing = Closing::not_yet();
        let output = ctx.run_ui(input(false), |ui| {
            close_this_window(ui.ctx(), &mut closing);
        });
        assert!(
            commands_of(&output).contains(&egui::ViewportCommand::Close),
            "the stage decided to stop and never asked the window to close, so the spinner \
             stays up with a ghosted ✕, no tray and no Quit anywhere in the process: {:?}",
            commands_of(&output)
        );
        assert!(
            closing.decided(),
            "the close was sent without disarming the refusal, so the next frame cancels the \
             window's own exit"
        );
        // Positive control on the harness: a frame that sends nothing records
        // nothing, so `contains` above is a statement about `close_this_window`
        // and not about every frame.
        let quiet = ctx.run_ui(input(false), |_ui| {});
        assert!(
            !commands_of(&quiet).contains(&egui::ViewportCommand::Close),
            "control: the harness reports a Close for a frame that sent none"
        );
    }

    /// The refusal, both ways round.
    #[test]
    fn the_stage_refuses_a_close_it_did_not_ask_for_and_only_that_one() {
        let ctx = egui::Context::default();
        let output = ctx.run_ui(input(true), |ui| {
            assert!(
                refuse_close_while_working(ui.ctx(), Closing::not_yet()),
                "the working stage let an Alt+F4 through, stranding the `bw serve` it is \
                 holding on the port the recovery needs"
            );
        });
        assert!(
            commands_of(&output).contains(&egui::ViewportCommand::CancelClose),
            "the refusal decided to refuse and sent nothing, so the window closes anyway: {:?}",
            commands_of(&output)
        );
        // Not asked at all: no close request, so nothing to refuse.
        let output = ctx.run_ui(input(false), |ui| {
            assert!(!refuse_close_while_working(ui.ctx(), Closing::not_yet()));
        });
        assert!(
            !commands_of(&output).contains(&egui::ViewportCommand::CancelClose),
            "the stage cancels a close nobody asked for, which is a `CancelClose` on every \
             frame of the spinner"
        );
    }

    /// **The value the stage starts on, RUN rather than read.**
    ///
    /// `Closing::not_yet` is what the frame closure initialises its own local
    /// to, and inverting it ships two failures at once with every other test in
    /// this file green: a working stage that refuses no close at all, and a
    /// worker whose answer is never drained. The closure cannot be called by a
    /// test -- `eframe::Frame` has no public constructor -- but the starting
    /// value itself is an ordinary function, so both halves are asserted here
    /// against a real `egui::Context`, and only which local the closure builds
    /// from it is left to source position.
    #[test]
    fn the_stage_starts_out_refusing_every_close_and_still_draining_the_worker() {
        let ctx = egui::Context::default();
        let output = ctx.run_ui(input(true), |ui| {
            assert!(
                refuse_close_while_working(ui.ctx(), Closing::not_yet()),
                "the working stage starts out refusing NOTHING, so an Alt+F4 or a system-menu \
                 close while `bw serve` is starting is honoured and leaves it listening on the \
                 port the recovery needs"
            );
        });
        assert!(
            commands_of(&output).contains(&egui::ViewportCommand::CancelClose),
            "the stage refused the close it did not ask for and sent nothing, so the window \
             closes anyway: {:?}",
            commands_of(&output)
        );
        // The other half of the same token, and the worse one: the closure
        // drains the worker only while this is false. Started decided, the
        // vault never appears, the watchdog never runs, and the spinner spins
        // behind a ghosted close control with no tray and no Quit in existence.
        assert!(
            !Closing::not_yet().decided(),
            "the working stage begins already believing it has decided to end, so the frame \
             closure never drains the worker's answer: the vault is never shown and the spinner \
             runs forever with no way out of it"
        );
    }

    /// **The property the whole fix exists for, end to end.** Frame one: the
    /// stage gives up and asks to close. Frame two: eframe reports that very
    /// close back while `Stage::Working` is still the stage being drawn -- and
    /// the refusal must stand down for it, or the window cancels its own exit
    /// and is exactly as unleaveable as the bug.
    #[test]
    fn the_close_the_stage_sends_itself_is_not_then_refused_by_the_stage() {
        let ctx = egui::Context::default();
        let mut closing = Closing::not_yet();

        let first = ctx.run_ui(input(false), |ui| {
            give_up_working(ui.ctx(), &mut closing, WorkFailure::Deadline, WORKING_DEADLINE);
        });
        assert!(
            commands_of(&first).contains(&egui::ViewportCommand::Close),
            "giving up does not ask the window to close at all"
        );

        let second = ctx.run_ui(input(true), |ui| {
            refuse_close_while_working(ui.ctx(), closing);
        });
        assert!(
            !commands_of(&second).contains(&egui::ViewportCommand::CancelClose),
            "the stage cancelled the close IT sent, so `WorkFailed` never actually ends the \
             window and the user is back to Task Manager: {:?}",
            commands_of(&second)
        );

        // The control, and the bug: with the flag never set, the same second
        // frame refuses the window's own exit. This is what an unconditional
        // refusal ships.
        let bug = ctx.run_ui(input(true), |ui| {
            refuse_close_while_working(ui.ctx(), Closing::not_yet());
        });
        assert!(
            commands_of(&bug).contains(&egui::ViewportCommand::CancelClose),
            "control: the second frame cannot refuse anything, so the assertion above holds \
             for a reason other than the flag"
        );
    }

    /// **Which transition giving up takes, and that it is the one that leaves.**
    ///
    /// `advance(Stage::Working, Event::WorkReady)` returns `Next::Show(Vault)`,
    /// and the vault stage's `vault_fn` is `None` on this path -- the `Vault` arm
    /// then draws nothing at all. A permanently blank window is worse than the
    /// spinner it replaces, and it was one token away with the suite green.
    #[test]
    fn giving_up_leaves_the_window_rather_than_landing_on_a_blank_vault() {
        for why in [WorkFailure::WorkerDied, WorkFailure::Deadline] {
            let ctx = egui::Context::default();
            let mut closing = Closing::not_yet();
            let output = ctx.run_ui(input(false), |ui| {
                assert_eq!(
                    give_up_working(ui.ctx(), &mut closing, why, Duration::ZERO),
                    Next::Close,
                    "{why:?} moves the window to another stage instead of out of it -- and the \
                     only stage it can reach that way is a vault with no frame built for it, \
                     which paints nothing"
                );
            });
            assert!(
                commands_of(&output).contains(&egui::ViewportCommand::Close),
                "{why:?} reached `Next::Close` and still did not ask the window to close"
            );
            assert!(
                closing.decided(),
                "{why:?} left the refusal armed against its own close"
            );
        }
    }

    /// **The reason survives, and the two reasons stay different.**
    ///
    /// Both variants reach the same `Event::WorkFailed` and the same
    /// `Next::Close`, so this line is their ONLY user-visible difference and the
    /// only record of which happened on a user's machine. Asserted through
    /// `give_up_message`, which is what production logs, so replacing
    /// `why.reason()` with a fixed string fails here -- rather than through
    /// `reason()` alone, which nothing on the live path would then call.
    #[test]
    fn the_two_ways_of_giving_up_are_told_apart_in_the_log() {
        let elapsed = Duration::from_secs(7);
        let died = give_up_message(WorkFailure::WorkerDied, elapsed);
        let timed_out = give_up_message(WorkFailure::Deadline, elapsed);
        assert_ne!(
            died, timed_out,
            "a panicked worker and a hung backend log the same line, so the next person \
             investigating this cannot tell which one they are looking at"
        );
        for (message, why) in [(&died, WorkFailure::WorkerDied), (&timed_out, WorkFailure::Deadline)]
        {
            assert!(
                message.contains(why.reason()),
                "{why:?} is logged as something other than its own reason: {message}"
            );
            assert!(
                message.contains("7s"),
                "the log line drops how long the stage had been up, which is the one number \
                 that says whether the deadline or the worker ended it: {message}"
            );
        }
    }
}

/// The half of this window no harness can reach.
///
/// `eframe::Frame` has no public constructor, so the frame closure cannot be
/// called by a test at all -- deleting the `Stage::Vault` arm, or the spawn
/// that starts the background work, leaves every test above green and ships a
/// window that never shows a vault or freezes on the frame it signs in. Held by
/// source position instead, the same way every other window in this crate is.
#[cfg(test)]
mod startup_window_tests {
    fn source() -> &'static str {
        include_str!("app_window.rs")
    }

    /// Everything before the first `#[cfg(test)]`. Split with `concat!` so the
    /// marker exists in the binary but appears in this file only where the real
    /// attributes are -- otherwise this needle would find ITSELF, above all the
    /// production code, and every slice below would be empty.
    ///
    /// **What is below the cut is invisible to every guard that uses this**,
    /// and the length check here does not change that: it holds for any file
    /// with a test module at all. The region below the cut is held instead by
    /// `nothing_but_gated_test_modules_lives_below_the_guards_cut`, which
    /// walks it in full and requires it to be test modules and nothing else.
    pub(super) fn production() -> &'static str {
        let source = source();
        let end = source
            .find(concat!("#[cfg(", "test)]"))
            .expect("no test marker in this file");
        let production = &source[..end];
        assert!(
            !production.is_empty() && production.len() < source.len(),
            "control: the slice is empty or is the whole file, so it is not the production \
             half of anything"
        );
        production
    }

    /// Everything on a line before a `//`.
    ///
    /// Load-bearing for the guards below, not tidiness, and in two ways.
    ///
    /// The first: the comment above the spinner call names
    /// `CloseControl::Disabled` out loud, so a guard that matched the raw source
    /// would go on passing after the argument itself was changed. This crate has
    /// already shipped exactly that mistake once (the icon guard that matched
    /// the comment naming the thing it was looking for).
    ///
    /// The second, and the reason this runs BEFORE the slices are cut rather
    /// than after: the bounds are themselves needles. A comment inside the
    /// working arm containing `Stage::Vault =>`, or one above the closure
    /// carrying its head, would end a slice early -- and every guard whose
    /// needle fell outside the truncated region would then be a statement about
    /// code that is no longer in it. That is silent where it matters most: a
    /// truncation that still satisfies the positive controls vacates the
    /// negative guards entirely. Stripping first means a comment cannot be a
    /// bound at all, and the length checks below catch anything else that
    /// shortens one.
    pub(super) fn code(source: &str) -> String {
        source
            .lines()
            .map(|line| match line.find("//") {
                Some(at) => &line[..at],
                None => line,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The frame closure: from its head to the end of production code, comments
    /// already stripped.
    fn closure() -> String {
        let production = code(production());
        // **Anchored on the host, not on the eframe call.** Both hosts hand
        // their closure to `run_the_one_window` now -- there is exactly one
        // eframe-launch site in this file and it is in there -- so
        // the old anchor would land in the shared opener and every guard below
        // would be a statement about eight lines of styling. See
        // `every_host_goes_through_the_one_window_opener`, which is what now
        // holds the fact the old anchor incidentally held.
        let at = production
            .find(concat!("pub fn ", "run<P, W, V, T, B>("))
            .expect(
                "no startup host in this file -- if `run` is gone, the single-window startup \
                 is gone entirely",
            );
        let rest = &production[at..];
        // **Bounded forward at the second host**, not run to the end of
        // production. `run_from_vault` has a `Stage::Working` arm of its own;
        // left unbounded, `working_arm` below would still cut at THIS host's
        // arms (they come first) but every `contains` here would be satisfied
        // by either host -- so deleting the startup host's spinner call would
        // leave this file green on the strength of the lock host's.
        let closure = match rest.find(concat!("pub fn run_from_", "vault<")) {
            Some(end) => rest[..end].to_string(),
            None => rest.to_string(),
        };
        assert!(
            closure.len() > 4_000,
            "the frame closure sliced down to {} bytes, which is not the whole of it -- the \
             guards below would then be statements about a region that stops short of the code \
             they name",
            closure.len()
        );
        closure
    }

    #[test]
    fn every_stage_the_table_names_is_drawn_by_the_closure() {
        let closure = closure();
        for (arm, what) in [
            (
                concat!("Stage::SignIn ", "=>"),
                ("the sign-in card is never drawn", "login_fn(ui, frame);"),
            ),
            (
                concat!("Stage::Working ", "=>"),
                (
                    "the spinner is never drawn",
                    "loading_ui::draw_working_body(",
                ),
            ),
            (
                concat!("Stage::Vault ", "=>"),
                ("THE VAULT IS NEVER DRAWN", "vault_fn(ui);"),
            ),
        ] {
            let (why, draws) = what;
            assert!(
                closure.contains(arm),
                "the closure has no {arm:?} arm, so {why} -- the stage is reachable in the \
                 table and paints nothing in the window, which is a blank screen"
            );
            assert!(
                closure.contains(draws),
                "the {arm:?} arm does not call {draws:?}: {why}"
            );
        }
        // Positive control on the slice: it really is the closure and not the
        // whole file, so "contains" above is a statement about the closure.
        assert!(
            !closure.contains(concat!("pub fn ", "advance(")),
            "control: the sliced region reaches back above the closure"
        );
    }

    /// The `Stage::Working` arm alone, cut out of the already-stripped closure.
    /// Bounded forward to the next arm rather than by a byte count, so it cannot
    /// overrun into the vault's own chrome call -- which passes
    /// `CloseControl::Active` and would satisfy a careless search.
    fn working_arm() -> String {
        let closure = closure();
        let start = closure
            .find(concat!("Stage::Working ", "=>"))
            .expect("the closure has no working stage at all");
        let rest = &closure[start..];
        let end = rest
            .find(concat!("Stage::Vault ", "=>"))
            .expect("the working arm is not followed by the vault arm");
        let arm = rest[..end].to_string();
        assert!(
            arm.len() > 3_000,
            "the working arm sliced down to {} bytes, which is not the whole of it -- the \
             negative guards below (no stand-down by hand, no `Err(_)`, no vault draw) would \
             then be statements about a region that stops before the code they are about",
            arm.len()
        );
        arm
    }

    /// The startup host's code-stage arm, from its own `match` label to the
    /// working stage's.
    fn second_factor_arm() -> String {
        let closure = closure();
        let start = closure
            .find(concat!("Stage::SecondFactor ", "=>"))
            .expect("the closure has no second-factor stage at all");
        let rest = &closure[start..];
        let end = rest
            .find(concat!("Stage::Working ", "=>"))
            .expect("the second-factor arm is not followed by the working arm");
        let arm = rest[..end].to_string();
        assert!(
            arm.len() > 1_000,
            "the second-factor arm sliced down to {} bytes, which is not the whole of it -- \
             the guards below would then be statements about a region that stops before the \
             code they are about",
            arm.len()
        );
        arm
    }

    /// **The one part of this feature no test can run.** `eframe::Frame` has
    /// no public constructor, so the frame closure cannot be called at all;
    /// what the arm DECIDES is in `advance` and is tested, and what is left is
    /// wiring that only source position can pin.
    ///
    /// Three things have to be true of it, and each has been shipped false in
    /// this crate at least once: it must draw the card, it must send what the
    /// card asked for down the command channel, and it must never bind a
    /// challenge.
    #[test]
    fn the_code_stage_draws_the_card_and_answers_it_over_the_channel() {
        let arm = second_factor_arm();

        assert!(
            arm.contains(concat!("second_factor_ui::", "draw(")),
            "the code stage never draws the card, so the user waits at a blank stage while a \
             worker holds their master key: {arm}"
        );
        for command in ["SendEmail", "Answer(", "Abandon"] {
            assert!(
                arm.contains(command),
                "the code stage never sends `{command}` -- a control that answers nothing is \
                 the defect this crate ships most: {arm}"
            );
        }
        assert!(
            arm.contains("went_wrong("),
            "the code stage never applies the worker's troubles, so a rejected code leaves \
             the box full and the message absent: {arm}"
        );
        assert!(
            arm.contains("is_fatal()"),
            "the code stage never notices an expired challenge, so it keeps asking for codes \
             against a login that no longer resumes: {arm}"
        );

        // **And it holds nothing it should not.** The window's whole safety
        // argument is that the credential never crossed the thread boundary;
        // a `Challenge` named anywhere in this arm would mean it had.
        for forbidden in ["Challenge", "MasterKey", "password"] {
            assert!(
                !arm.contains(forbidden),
                "`{forbidden}` in the code stage's arm: this stage is drawn by a closure that \
                 outlives the whole vault session, and the credential belongs on the worker \
                 thread: {arm}"
            );
        }
    }

    /// The stage is not merely drawable -- it is REACHABLE. The sign-in arm is
    /// the only thing that can put the window into it, and it does that by
    /// draining the channel the worker asks over.
    #[test]
    fn the_sign_in_arm_is_what_enters_the_code_stage() {
        let closure = closure();
        let start = closure
            .find(concat!("Stage::SignIn ", "=>"))
            .expect("the closure has no sign-in stage at all");
        let arm = &closure[start..start
            + closure[start..]
                .find(concat!("Stage::SecondFactor ", "=>"))
                .expect("the sign-in arm is not followed by the code stage")];
        assert!(
            arm.contains("second_factor_asked"),
            "the sign-in arm never looks for a second-factor request, so the worker blocks \
             forever holding the challenge and the card sits there saying nothing: {arm}"
        );
        assert!(
            arm.contains(concat!("Event::SecondFactor", "Needed")),
            "the sign-in arm never raises the event that enters the stage: {arm}"
        );
    }

    /// **The stage that refuses to close shows a ✕ that refuses to be clicked.**
    ///
    /// Before the spinner wore a heading there was no ✕ here at all, so the
    /// refusal below was invisible by accident. Now it is a decision, and this
    /// is where it is made -- passing `Active` here would ship a control that
    /// looks live, does nothing, and logs a line the user never sees.
    #[test]
    fn the_stage_that_refuses_to_close_draws_a_disabled_close_control() {
        let arm = working_arm();
        assert!(
            arm.contains(concat!("CloseControl::", "Disabled")),
            "the spinner stage's ✕ is live while the stage refuses every close, so clicking it \
             does nothing at all: {arm}"
        );
        assert!(
            arm.contains(concat!("refuse_close_while_", "working(ui.ctx(), closing)")),
            "the working stage no longer refuses a close it did not draw the affordance for \
             (Alt+F4, the system menu), so a `bw serve` still starting up is stranded on the \
             port the recovery needs. What it refuses and when is behavioural -- see \
             `window_close_tests` -- but nothing there can tell whether the arm CALLS it: {arm}"
        );
        // Positive control on the slice: it really is the working arm and stops
        // before the vault's, whose chrome passes `CloseControl::Active`.
        assert!(
            arm.contains(concat!("draw_working_", "body(")),
            "control: the sliced region is not the arm that draws the spinner: {arm}"
        );
        assert!(
            !arm.contains(concat!("vault_fn(", "ui);")),
            "control: the sliced region runs on into the vault arm: {arm}"
        );
    }

    #[test]
    fn the_slow_work_runs_on_a_thread_rather_than_on_the_frame() {
        let closure = closure();
        assert!(
            closure.contains(concat!("std::thread::", "spawn(move || {")),
            "the startup work no longer runs on a worker thread. Run inline, it blocks the \
             frame closure -- so the window FREEZES on the frame it was supposed to start \
             showing the spinner on, for however long `bw serve` takes to come up."
        );
        assert!(
            closure.contains(concat!("work_rx.", "try_recv()")),
            "the closure never drains the worker's answer, so the spinner runs forever"
        );
        // `try_recv`, never `recv`: a blocking receive here is the same freeze
        // as running the work inline, just harder to see.
        assert!(
            !closure.contains(concat!("work_rx.", "recv()")),
            "the closure BLOCKS on the worker, which freezes the window exactly as running \
             the work inline would"
        );
    }

    /// **The watchdog is only a fix if the closure asks it anything.**
    ///
    /// `poll_working` and its tests are pure and would stay green with the call
    /// deleted from the frame -- which is exactly the failure this crate keeps
    /// shipping (three functions complete, correct and unreachable at once). The
    /// arm's poll must therefore be pinned by source position, the same way the
    /// spinner and the vault's own draw calls are.
    #[test]
    fn the_working_arm_asks_the_watchdog_and_does_not_swallow_the_error() {
        let arm = working_arm();
        assert!(
            arm.contains(concat!("poll_", "working(")),
            "the working arm never asks the watchdog, so a dead worker and a hung `bw sync` \
             both leave a spinner up that has no live ✕, no tray and no Quit anywhere in the \
             process yet: {arm}"
        );
        assert!(
            arm.contains(concat!("WorkPoll::", "Failed")),
            "the working arm ignores what the watchdog answered, so it can only ever keep \
             waiting: {arm}"
        );
        assert!(
            !arm.contains(concat!("Err(_) ", "=>")),
            "the poll arm is back to catching every `TryRecvError` the same way, which treats \
             a worker that panicked as one that is merely slow: {arm}"
        );
        // **The ARGUMENT, not just the call.** A stopwatch that is never
        // started reads zero forever, so `poll_working` would still be called,
        // every deadline test would still pass, and the deadline would never
        // fire on a user's machine. This crate has shipped exactly that shape
        // once already (the observer that read a window title and then passed
        // `""` on), so both needles are here.
        assert!(
            arm.contains(concat!("working_since.map_or(Duration::ZERO, ", "|at| at.elapsed())")),
            "the watchdog is asked about something other than how long this stage has been \
             up, so the deadline is measuring nothing: {arm}"
        );
        assert!(
            closure().contains(concat!("working_since = Some(", "Instant::now());")),
            "nothing ever starts the working stage's stopwatch, so it reads zero on every \
             frame and the deadline can never fire"
        );
        // **A stage that has already stopped is not polled again.** After an
        // `Ok(work)` whose `build_vault` answered `None`, the worker has ended
        // and dropped the only sender, and the repaint that follows guarantees
        // another Working frame -- whose `try_recv` says `Disconnected`, which
        // this arm would report at error level as a panic that never happened,
        // on the one path that already logged the real reason. The guard is
        // `!closing`, and `closing` is set only by the two exits that have
        // already asked the window to close, so no live path loses its deadline.
        assert!(
            arm.contains(concat!("if !closing.", "decided() {")),
            "the working arm polls the channel after the stage has decided to stop, so a \
             `build_vault` that answered `None` is logged a frame later as a worker that \
             panicked: {arm}"
        );
    }

    /// The other half of the same fix, and the half that is invisible in the
    /// arm: a `Disconnected` can only ever be observed if the closure lets go of
    /// its sender. A `clone` here is the whole defect back, with every test
    /// above still green.
    #[test]
    fn the_worker_gets_the_only_sender() {
        let closure = closure();
        assert!(
            closure.contains(concat!("work_tx.", "take()")),
            "the closure no longer hands the worker its sender outright, so it is keeping one \
             of its own -- and a worker that panics leaves `try_recv` answering Empty forever \
             instead of Disconnected, which is the spinner that never ends"
        );
        assert!(
            !closure.contains(concat!("work_tx.", "clone()")),
            "the closure keeps a sender of its own alive for the window's whole life, so the \
             channel can never disconnect and the dead-worker arm is unreachable"
        );
    }

    /// **Both ways the stage ends go through the one function that ends it.**
    ///
    /// What that function does -- set the flag AND send the command, in that
    /// order -- is behavioural, in `window_close_tests`. What no test there can
    /// see is whether the arm still calls it on both of its exits, because the
    /// arm is inside the frame closure. So the call sites are counted here, and
    /// only the call sites.
    ///
    /// Counted rather than merely `contains`ed: the stage has exactly two exits
    /// -- work that produced no vault, and the watchdog giving up -- and a fix
    /// that reaches one of them is the defect this file keeps shipping.
    #[test]
    fn both_of_the_stages_exits_go_through_the_window_close() {
        let arm = working_arm();
        // One each, not two between them: a sum would still read 2 if one exit
        // were duplicated and the other deleted, which is the exact shape of
        // "the fix reached one of the two paths".
        for (call, exit) in [
            (
                concat!("close_this_", "window(ui.ctx(), &mut closing)"),
                "work arrived but built no vault",
            ),
            (
                concat!("give_up_", "working(ui.ctx(), &mut closing,"),
                "the watchdog gave up on a dead or hung worker",
            ),
        ] {
            assert_eq!(
                arm.matches(call).count(),
                1,
                "the working stage's exit for {exit:?} no longer ends the window -- it stops \
                 the stage without asking to close, leaving a ghosted ✕, no tray and no Quit \
                 anywhere in the process: {arm}"
            );
        }
        // The flag is never set in the arm any more; it is set inside
        // `close_this_window`, where the command it must accompany cannot be
        // deleted without a behavioural test failing. If it comes back here, the
        // two have been split again.
        assert!(
            !arm.contains(concat!("closing.", "decide()")),
            "the arm stands the refusal down by hand again, which is how it became possible to \
             delete the close it is supposed to accompany: {arm}"
        );
        // Positive control on the slice, in both directions.
        assert!(
            arm.contains(concat!("poll_", "working(err, elapsed)")),
            "control: the sliced region is not the arm that polls the watchdog: {arm}"
        );
    }

    /// **The watchdog's verdict must reach the window as a close.**
    ///
    /// `give_up_working` is behaviourally tested -- it sends the command, and
    /// swapping its `Event::WorkFailed` for `WorkReady` fails
    /// `giving_up_leaves_the_window_rather_than_landing_on_a_blank_vault`. This
    /// is the one link that test cannot cover: that the `WorkPoll::Failed` arm
    /// hands its verdict to it rather than dropping it.
    #[test]
    fn the_watchdogs_verdict_is_handed_to_the_window() {
        let arm = working_arm();
        assert!(
            arm.contains(concat!("give_up_", "working(ui.ctx(), &mut closing, why, elapsed)")),
            "the watchdog answered `Failed` and the arm does nothing with it -- the stage \
             computes that it should stop and then keeps waiting: {arm}"
        );
    }

    /// **Where the refusal starts, and the one place it may be stood down.**
    ///
    /// What the starting value MEANS is behavioural -- see
    /// `the_stage_starts_out_refusing_every_close_and_still_draining_the_worker`
    /// -- but which value the frame closure builds its own local from, and
    /// whether some other arm stands the refusal down before the working stage
    /// has even begun, is inside the closure and therefore invisible to every
    /// behavioural test in this file. A `closing.decide()` added to the
    /// `Stage::SignIn` arm, before the transition to `Working`, leaves the
    /// working stage refusing nothing for its whole life -- an Alt+F4 during
    /// `bw serve`'s startup then strands it on the port the recovery needs --
    /// and leaves the worker's answer undrained, with every other test green.
    ///
    /// Counted, not merely `contains`ed: there is exactly one place the stage
    /// ends itself, and it is `close_this_window`, where the flag and the
    /// command it must accompany cannot be separated.
    #[test]
    fn the_refusal_starts_armed_and_is_stood_down_in_exactly_one_place() {
        let production = code(production());
        assert!(
            production.contains(concat!("let mut closing = Closing::", "not_yet();")),
            "the frame closure no longer starts the working stage's refusal armed, so the stage \
             refuses nothing AND never drains the worker: a close during `bw serve`'s startup \
             strands it on the port the recovery needs, and the vault is never shown at all"
        );
        assert_eq!(
            production.matches(concat!("closing.", "decide()")).count(),
            1,
            "the refusal is stood down somewhere other than `close_this_window` -- so a stage \
             that has not asked to close is no longer refusing anything, and the frame closure \
             has stopped draining the worker's answer"
        );
    }

    #[test]
    fn the_window_is_raised_once_and_the_sub_frames_do_not_raise_it_again() {
        let production = production();
        assert_eq!(
            production.matches(concat!("raise_window(", "WINDOW_TITLE)")).count(),
            1,
            "this window must ask to be brought to the front exactly once -- on the first frame \
             it is actually VISIBLE on, which is not its first frame: it is created hidden and \
             `window_host::Reveal` shows it once it has painted something"
        );
        // Both sub-frames are built `pre_styled`, which is what stops them
        // raising the window again from inside it. Spelled as the argument
        // lists, because a bare `true` names nothing.
        //
        // **Read off whitespace-squashed source**, because the login call took
        // a fifth argument -- the second-factor prompt -- and rustfmt then
        // broke it across lines. A needle spelled with the old single-line
        // spacing matches nothing and passes no more, which is the shape a
        // guard fails silently in.
        let squashed = production.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            squashed.contains(concat!(
                "build_login_frame( account, first_run, ",
                "true, false, Some(second_factor_ask.clone()), )"
            )),
            "the login frame is no longer built `pre_styled`/non-closing: either it re-raises \
             this window from inside it, or a produced token closes the window before the \
             spinner and vault it is supposed to become -- or the sign-in worker has no way \
             to reach the code stage, which is a two-step account that cannot sign in"
        );
    }
    // -----------------------------------------------------------------
    // The region BELOW the cut -- the half no source guard in this file
    // reads.
    // -----------------------------------------------------------------

    /// The `cfg` attribute that makes a module test-only, split so this
    /// constant is not itself one and so it cannot be found by a guard
    /// looking for the real attributes.
    const BELOW_CUT_GATE: &str = concat!("#[cfg(", "test)]");

    /// The literal the source guards in this file cut the file at. Split for
    /// the same reason: an unsplit copy would BE the first occurrence, and
    /// every production slice in this file would come back empty.
    const BELOW_CUT_MARKER: &str = BELOW_CUT_GATE;

    /// Column-0 lines that live below the cut but are the CONTENTS OF A
    /// STRING LITERAL rather than source. Each is controlled below: it must
    /// still occur in this file exactly once, so a stale entry here cannot
    /// quietly widen the hole this test exists to close.
    const BELOW_CUT_STRING_LINES: &[&str] = &[];

    /// `true` for `mod NAME {`, `pub mod NAME {` and `pub(crate) mod NAME {`,
    /// and for nothing else. Deliberately exact rather than a `starts_with`:
    /// `mod x { fn escape() {} }` on one line is not a module opener as far
    /// as this walk is concerned, and must fail it.
    fn below_cut_is_module_opener(line: &str) -> bool {
        let t = line.strip_prefix("pub(crate) ").unwrap_or(line);
        let t = t.strip_prefix("pub ").unwrap_or(t);
        let Some(rest) = t.strip_prefix("mod ") else {
            return false;
        };
        let Some(name) = rest.strip_suffix(" {") else {
            return false;
        };
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    /// What this file's below-the-cut region is walked under.
    ///
    /// The walk itself is [`crate::below_cut::walk`] and is NOT written here.
    /// It used to be, in fifteen near-identical copies, which is how the
    /// escaped-quote off-by-one in the brace matcher reached three files at
    /// once and how every fix since has had to be applied N times or silently
    /// fail to propagate. What the copies really disagreed about is this
    /// struct's worth of text, so that is what stayed local.
    ///
    /// `is_module_opener` is this file's OWN
    /// [`below_cut_is_module_opener`] and not
    /// [`crate::below_cut::is_module_opener`], deliberately: the
    /// `modules == column_zero_module_openers(..)` control below compares the
    /// walk's count against the other instance, so a one-edit widening of
    /// either predicate desynchronizes the two and reds the suite. Pointing
    /// the walk at the shared predicate would have made both sides move
    /// together and thrown that property away.
    const BELOW_CUT_RULES: crate::below_cut::WalkRules = crate::below_cut::WalkRules {
        gate: BELOW_CUT_GATE,
        gated_at_start: false,
        gate_at_column_zero: false,
        is_module_opener: below_cut_is_module_opener,
        string_lines: BELOW_CUT_STRING_LINES,
        top_level_item_note: "Every source guard in this file slices at the first test gate and reads only what is ABOVE it, so an item down here is read by none of them: it can open a window off the pinned path, duplicate a call site pinned at exactly one, or reintroduce a construct banned by name, and the suite stays green.",
        ungated_module_note: "A `pub(crate) mod ext { impl super::T { .. } }` written down here is the same escape, one `mod` deep.",
    };

    /// `(visited, modules, closes, depth)` for the region below this file's
    /// cut, by the one shared walk.
    fn walk_below_the_cut(source: &str) -> (usize, usize, usize, usize) {
        let cut = source
            .find(BELOW_CUT_MARKER)
            .expect("the cut marker is controlled by the caller");
        crate::below_cut::walk(&source[cut..], &BELOW_CUT_RULES)
    }

    /// **Below the cut there is nothing but test-only modules, and the cut is
    /// where every guard in this file believes it is.**
    ///
    /// This file guards a great deal of behaviour by slicing its own source at
    /// the first `cfg(test)` attribute and counting needles in the half ABOVE that cut.
    /// Two things can silently empty those guards, and neither of them changes
    /// a single guard's own text:
    ///
    /// 1. **Anything appended below the test modules is invisible to all of
    ///    them.** It is not counted, not forbidden and not read. Confirmed by
    ///    mutation, in this crate, tonight: a second production item appended
    ///    under the test module of `main.rs` -- a duplicate startup handoff,
    ///    the exact defect a guard pins at "exactly one" -- left the whole
    ///    binary suite green with zero warnings. The bottom of a file is a
    ///    natural place to add a helper, and until this test existed nothing
    ///    stopped it.
    /// 2. **The cut can move UPWARDS.** The slice is a `find` of a literal, so
    ///    that literal appearing in a comment or a string above the real test
    ///    modules truncates the production half and blinds every guard to
    ///    everything after it. This file already contains that literal in prose
    ///    elsewhere; the guards survive it today only because the marker they
    ///    match is spelled to avoid it, which is an accident of spelling and
    ///    not a check.
    ///
    /// So the whole region from the cut to EOF is walked and required to be a
    /// sequence of `#[cfg(test)]`-gated, column-0 module blocks and nothing
    /// else, and the cut itself is pinned against a production anchor that must
    /// still be found (a positive control) immediately above it.
    ///
    /// This is a source-analysis test, which is the class that has failed in
    /// this codebase repeatedly, so every part of it carries its own control:
    /// the anchor's occurrence count, the module count, the close count, the
    /// number of lines actually visited, and the string-literal exceptions.
    /// A walk that visited nothing would fail on all five.
    #[test]
    fn nothing_but_gated_test_modules_lives_below_the_guards_cut() {
        let source = include_str!("app_window.rs");

        // 1. The cut lands where the guards think it does.
        let cut = source.find(BELOW_CUT_MARKER).unwrap_or_else(|| {
            panic!(
                "{BELOW_CUT_MARKER:?} is not in this file at all -- every source guard here \
                 slices at it, and a slice that cannot be made is a guard that reads nothing"
            )
        });
        assert!(
            cut > 0 && source.as_bytes()[cut - 1] == b'\n',
            "the cut landed in the MIDDLE of a line, so the marker was matched inside a \
             comment or a string literal rather than at a real declaration; that truncates \
             the production half and blinds every source guard in this file to everything \
             below the truncation point"
        );

        // 2. Positive control on where the cut is: the production half must
        //    still reach the LAST production item in the file. If the marker
        //    were matched earlier than the real test modules, this anchor
        //    would fall below the cut instead of just above it.
        const LAST_PRODUCTION_ITEM: &str =
            concat!("Unreachable(String)", ",");
        assert_eq!(
            source.matches(LAST_PRODUCTION_ITEM).count(),
            1,
            "control: {LAST_PRODUCTION_ITEM:?} is not in this file exactly once, so it no \
             longer pins anything -- repoint it at the last production item above the test \
             modules"
        );
        let anchor = source.find(LAST_PRODUCTION_ITEM).expect("counted just above");
        assert!(
            anchor < cut,
            "the last production item this control knows about is BELOW the cut, which means \
             the cut moved up and the production half every guard in this file reads is \
             truncated"
        );
        assert!(
            cut - anchor < 4_000,
            "the cut is more than 4000 bytes past the last production item this control knows \
             about: either production was appended below the anchor (repoint the anchor) or \
             the cut moved down"
        );

        // 3. The walk. `lines()` strips the `\r` of this file's CRLF endings,
        //    so every comparison below is against the line's real text.
        let (visited, modules, closes, depth) = walk_below_the_cut(source);
        // 4. The walk is not vacuous, and it finished.
        assert!(
            visited > 100,
            "control: the walk visited only {visited} lines below the cut, which is not a test \
             module's worth -- the slice is empty or nearly so and this test proves nothing"
        );
        assert_eq!(
            depth, 0,
            "a test module below the cut is never closed by a column-0 `}}`, so the walk ran \
             off the end of the file inside it and stopped inspecting top-level lines"
        );
        assert_eq!(
            modules, 8,
            "the number of top-level test modules below the cut changed. That is fine -- but \
             this count is the control that proves the walk really visited them, so update it \
             deliberately rather than loosening it"
        );
        assert_eq!(
            closes, modules,
            "control: every module the walk opened must also have been closed at column 0"
        );

        // The opener count, cross-checked against a SECOND instance of the
        // opener predicate. `column_zero_module_openers` uses
        // `below_cut::is_module_opener`; the walk used this file's own
        // `below_cut_is_module_opener`. Widening either one alone
        // desynchronizes them and fails here, which is the property that
        // sharing a single predicate would have cost.
        assert_eq!(
            modules,
            crate::below_cut::column_zero_module_openers(&source[cut..]),
            "the walk opened {modules} modules but there are {} column-0 gated module openers \
             below the cut -- the walk's opener predicate and \
             `below_cut::is_module_opener` no longer agree",
            crate::below_cut::column_zero_module_openers(&source[cut..])
        );

        // Controls on the walk itself. Without these it could be a no-op that
        // visits lines and asserts nothing.
        let appended = format!("{source}\npub fn sneaked() {{}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&appended)).is_err(),
            "control: the walk accepted a `pub fn` appended below the test modules, which is \
             the exact mutation it exists to catch"
        );
        // An INDENTED top-level item, which a column-0-only filter would miss.
        // The payload is an indented, GATED module opener and not a
        // `struct`: a struct is refused whether or not indentation is
        // checked, because it is not a module opener either way, so it left
        // the indentation rule unmeasured. This shape the opener predicate
        // accepts, so only the indentation rule can refuse it -- and the
        // trailing column-0 `}` makes the payload one the walk would
        // otherwise ACCEPT, so deleting the rule reds this control.
        let indented =
            format!("{source}\n{BELOW_CUT_GATE}\n    mod sneaked_indented {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&indented)).is_err(),
            "control: the walk accepted an INDENTED, gated module opener appended below \
             the test modules, which a column-0-only filter would miss"
        );
        // A column-0 line INSIDE the last test module that this file does
        // not name in its string-literal allowance. The line is planted by
        // dropping the file's final column-0 `}` and writing it back after
        // the payload, so the braces still balance and the module's real
        // close is still the last line -- the ONLY thing that refuses it is
        // the allowance being an exact list rather than a permission.
        // Measured: without this the `string_lines` rule was held by one
        // test in the whole crate, so a mutation plus deleting that test
        // were the two edits that opened it.
        let unlisted = format!(
            "{}zz_not_source\n}}\n",
            source
                .replace("\r\n", "\n")
                .strip_suffix("}\n")
                .expect("this file ends with a column-0 closing brace")
        );
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&unlisted)).is_err(),
            "control: the walk accepted a column-0 line inside a test module that this \
             file's string-literal allowance does not name, so the allowance is a \
             permission and not a list"
        );
        // Liveness control at the IDENTICAL site: the SAME planting, walked
        // with this file's own rules except that the planted line is named in
        // the allowance, is ACCEPTED. So the refusal above is about the
        // allowance and not about the planting having broken the region.
        // This file's real `BELOW_CUT_STRING_LINES` is empty, so the naming
        // has to be done here rather than read off the constant.
        let naming_it = crate::below_cut::WalkRules {
            string_lines: &["zz_not_source"],
            ..BELOW_CUT_RULES
        };
        let cut_of_unlisted =
            unlisted.find(BELOW_CUT_MARKER).expect("the marker survives the planting");
        assert!(
            crate::below_cut::try_walk(&unlisted[cut_of_unlisted..], &naming_it).is_ok(),
            "control: the walk refuses the planted region even when the line IS named in \
             the allowance, so the refusal above is not measuring the allowance"
        );
        let ungated = format!("{source}\nmod shipped {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&ungated)).is_err(),
            "control: the walk accepted an UNGATED module below the cut, which ships"
        );

        // And the one the line walk could not catch: this file's own text with
        // its last module closed by an INDENTED brace, a `pub fn` at file
        // scope after it, and a column-0 `}` further down to rebalance the
        // count. Perfectly balanced source, no lexer trick -- every payload
        // line is indented, so the `depth == 1` branch skips it and the walk
        // ends with `closes == modules` and `depth == 0`. Measured SURVIVING
        // the whole suite at 2211 lib / 217 bin / 0 failed / 0 warnings in
        // both profiles, and shipping in the lib's DEBUG LLVM IR. Only the
        // byte-offset close check kills it.
        let balanced = format!(
            "{}    }}\n    pub fn sneaked(x: u64) -> u64 {{ x }}\n    \
             #[allow(dead_code)]\n    mod filler {{\n}}\n",
            source
                .replace("\r\n", "\n")
                .strip_suffix("}\n")
                .expect("this file ends with a column-0 closing brace")
        );
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&balanced)).is_err(),
            "control: the walk accepted this file's last test module closed by an INDENTED \
             brace with a `pub fn` at file scope after it. That is the payload the byte-offset \
             close check exists for, and it is once again invisible"
        );
        for known in BELOW_CUT_STRING_LINES {
            assert_eq!(
                source.matches(known).count(),
                1,
                "control: the string-literal exception {known:?} is not in this file exactly \
                 once, so it is stale and is widening this check for nothing"
            );
        }
    }
}

/// The lock catch, and the two events the in-window lock added to the table.
///
/// Every test here is about a window the user asked to LOCK. The failure this
/// whole feature exists to remove is the window going away and coming back --
/// the blink -- and the failure it must not introduce instead is a window that
/// refuses an ordinary close, which is the same gesture arriving with one flag
/// down.
#[cfg(test)]
mod lock_transition_tests {
    use super::*;

    /// Every stage, in the order the enum declares them. Written out rather
    /// than derived, and held to that by `every_stage_and_event_is_in_the_walk`
    /// below -- a `strum`-free crate has no way to iterate a `Copy` enum, and a
    /// list that silently missed a variant would vacate the exhaustive table.
    const ALL_STAGES: &[Stage] = &[Stage::SignIn, Stage::Working, Stage::Vault];

    /// Every event, likewise.
    const ALL_EVENTS: &[Event] = &[
        Event::SignedIn,
        Event::WorkReady,
        Event::WorkFailed,
        Event::Locked,
        Event::TeardownDone,
    ];

    /// The pairs that MOVE, spelled out with what they move to, so a rewritten
    /// `advance` cannot be checked against itself.
    const LEGAL: &[(Stage, Event, Next)] = &[
        (Stage::SignIn, Event::SignedIn, Next::Show(Stage::Working)),
        (Stage::Working, Event::WorkReady, Next::Show(Stage::Vault)),
        (Stage::Working, Event::WorkFailed, Next::Close),
        (Stage::Vault, Event::Locked, Next::Show(Stage::Working)),
        (Stage::Working, Event::TeardownDone, Next::Show(Stage::SignIn)),
    ];

    /// **The two new rows, as the behaviour they buy.**
    ///
    /// `(Vault, Locked)` is the whole feature: a lock that leaves the vault
    /// stage for the spinner *in the same window*. Answering `Next::Close`
    /// here is the shipped bug -- the window is torn down and `main` opens
    /// another one, which is the blink the report is about.
    ///
    /// `(Working, TeardownDone)` is the half that makes the first one
    /// survivable: without it the spinner has nowhere to go once the old
    /// session is gone, and the stage sits there until `WORKING_DEADLINE`
    /// gives up on a worker that is not late but waiting -- for a master
    /// password nobody is being asked for.
    #[test]
    fn a_lock_moves_the_vault_to_the_spinner_and_the_teardown_moves_it_to_the_card() {
        assert_eq!(
            advance(Stage::Vault, Event::Locked),
            Next::Show(Stage::Working),
            "a lock does not move the vault stage to the spinner, so the window is torn down \
             and reopened -- the blink this feature exists to remove"
        );
        assert_eq!(
            advance(Stage::Working, Event::TeardownDone),
            Next::Show(Stage::SignIn),
            "the finished teardown does not reach the sign-in card, so the spinner waits out \
             `WORKING_DEADLINE` for a master password nobody is asking for"
        );
    }

    /// **The whole lock round trip, walked**, because "the two rows are right"
    /// and "the window gets back to the vault" are different claims and this
    /// crate has shipped the first without the second.
    #[test]
    fn the_lock_walk_leaves_the_vault_and_comes_back_to_it() {
        let mut stage = Stage::Vault;
        let mut seen = vec![stage];
        let mut steps = 0;
        for event in [
            Event::Locked,
            Event::TeardownDone,
            Event::SignedIn,
            Event::WorkReady,
        ] {
            steps += 1;
            match advance(stage, event) {
                Next::Show(next) => {
                    if next != stage {
                        stage = next;
                        seen.push(stage);
                    }
                }
                Next::Close => break,
            }
        }
        assert_eq!(steps, 4, "control: the walk stopped early, so it proves less than it says");
        assert_eq!(
            seen,
            vec![
                Stage::Vault,
                Stage::Working,
                Stage::SignIn,
                Stage::Working,
                Stage::Vault
            ],
            "the lock's round trip does not return to the vault in one window"
        );
    }

    /// **The table, exhaustively**: every one of the fifteen pairs is either a
    /// listed move or a no-op, and nothing else.
    ///
    /// This replaces a hand-written list of refused pairs. Two new events
    /// multiplied that list from six entries to ten, and a hand-written ten is
    /// a list the next event will silently under-count -- which is how a stray
    /// `Locked` arriving while the sign-in card is up could jump to a spinner
    /// with no worker behind it, refusing every close with nothing to wait for.
    #[test]
    fn an_event_that_does_not_belong_to_the_current_stage_moves_nothing() {
        let mut checked = 0;
        let mut moved = 0;
        for &stage in ALL_STAGES {
            for &event in ALL_EVENTS {
                checked += 1;
                match LEGAL
                    .iter()
                    .find(|(s, e, _)| *s == stage && *e == event)
                {
                    Some((_, _, expected)) => {
                        moved += 1;
                        assert_eq!(
                            advance(stage, event),
                            *expected,
                            "{event:?} on {stage:?} does not do what the table says"
                        );
                    }
                    None => assert_eq!(
                        advance(stage, event),
                        Next::Show(stage),
                        "{event:?} moved the window away from {stage:?}"
                    ),
                }
            }
        }
        assert_eq!(
            checked,
            ALL_STAGES.len() * ALL_EVENTS.len(),
            "control: the walk did not visit every pair"
        );
        assert_eq!(
            checked, 15,
            "control: three stages and five events is fifteen pairs; a different number means \
             one of the two lists is missing a variant it was supposed to enumerate, and every \
             pair it omits is unchecked"
        );
        assert_eq!(
            moved,
            LEGAL.len(),
            "control: some listed move was never reached by the walk, so listing it asserted \
             nothing"
        );
        assert_eq!(moved, 5, "control: the table has five moves, not {moved}");
    }

    /// **The ordinary close-to-tray gesture, and the lock, are the same
    /// gesture.** They differ by one flag, and this is where the difference is
    /// decided. Getting it backwards costs either the blink (a lock let go) or
    /// a window the user cannot close (an ordinary close caught).
    #[test]
    fn only_a_close_that_carries_a_lost_session_is_a_lock() {
        assert_eq!(
            vault_close(true, true),
            VaultClose::Lock,
            "a lock is let go, so the window closes and reopens -- the blink"
        );
        assert_eq!(
            vault_close(true, false),
            VaultClose::LetGo,
            "an ordinary close is caught as a lock: the ✕ starts a teardown of a session \
             nobody asked to end, and the window will not go away"
        );
        assert_eq!(
            vault_close(false, true),
            VaultClose::Ignore,
            "a vault frame that has ALREADY reported `locked` -- its own flag stays set for \
             the rest of its life -- starts a second teardown on every later frame, twelve \
             times a second, if the close is not what triggers this"
        );
        assert_eq!(vault_close(false, false), VaultClose::Ignore);
    }

    /// The three answers are three, and the two that keep the window are not
    /// the same one. A `vault_close` collapsed to a `bool` is one token from
    /// treating "nothing asked" as "let it go" -- which is inert here and
    /// disastrous in a host that acts on `LetGo`.
    #[test]
    fn the_three_answers_stay_three() {
        assert_ne!(VaultClose::Ignore, VaultClose::LetGo);
        assert_ne!(VaultClose::Ignore, VaultClose::Lock);
        assert_ne!(VaultClose::LetGo, VaultClose::Lock);
    }

    /// Every step, in the order the enum declares them. Written out rather
    /// than derived, and held to that by the exhaustive walk below.
    const ALL_PROGRESS: &[LockProgress] = &[
        LockProgress::TeardownStarted,
        LockProgress::TeardownAlreadySpent,
        LockProgress::VaultRebuilt,
        LockProgress::RebuildFailed,
        LockProgress::TeardownNeverRan,
    ];

    /// **The whole of [`session_torn_down`], spelled out rather than derived
    /// from the function it checks**, and asserted to have visited every one
    /// of the ten `(current, step)` pairs -- a table that silently stopped
    /// covering a pair would be a rule nobody checks for that pair.
    #[test]
    fn the_torn_down_rule_is_a_table_and_every_pair_is_in_it() {
        // (current, step, expected)
        let expected: &[(bool, LockProgress, bool)] = &[
            (false, LockProgress::TeardownStarted, true),
            (true, LockProgress::TeardownStarted, true),
            (false, LockProgress::TeardownAlreadySpent, false),
            (true, LockProgress::TeardownAlreadySpent, true),
            (false, LockProgress::VaultRebuilt, false),
            (true, LockProgress::VaultRebuilt, false),
            (false, LockProgress::RebuildFailed, false),
            (true, LockProgress::RebuildFailed, true),
            (false, LockProgress::TeardownNeverRan, false),
            (true, LockProgress::TeardownNeverRan, false),
        ];
        let mut visited = 0usize;
        for &(current, step, want) in expected {
            assert_eq!(
                session_torn_down(current, step),
                want,
                "session_torn_down({current}, {step:?}) is the wrong way round, and this rule \
                 is what tells the caller whether to run its own lock recovery"
            );
            visited += 1;
        }
        assert_eq!(visited, 10, "the table stopped covering all ten pairs");
        assert_eq!(
            ALL_PROGRESS.len() * 2,
            10,
            "a `LockProgress` variant was added or removed, so the table above is no longer \
             exhaustive -- add its two rows"
        );
        for step in ALL_PROGRESS {
            assert!(
                expected.iter().any(|(_, s, _)| s == step),
                "{step:?} has no row in the table, so its rule is unchecked"
            );
        }
    }

    /// **The second lock of one session must still lock.**
    ///
    /// `teardown` is `FnOnce`, so the second lock in a window starts no
    /// worker and tears nothing down; the caller's own recovery is the only
    /// one that lock will ever get. This is the regression that the field
    /// being set on merely REACHING the lock arm would have shipped: the
    /// caller reads "a teardown has already run", skips its recovery, and the
    /// vault reports itself locked with its cache full and `bw serve` still
    /// answering with a live session.
    #[test]
    fn a_lock_that_started_no_teardown_never_claims_one() {
        assert!(
            !session_torn_down(false, LockProgress::TeardownAlreadySpent),
            "a lock whose FnOnce teardown was already spent claimed a teardown it did not \
             start, so the caller will skip the only recovery that lock can get and the vault \
             will not actually lock"
        );
        // The whole walk, in order: lock, rebuild, lock again.
        let after_first = session_torn_down(false, LockProgress::TeardownStarted);
        let after_rebuild = session_torn_down(after_first, LockProgress::VaultRebuilt);
        let after_second = session_torn_down(after_rebuild, LockProgress::TeardownAlreadySpent);
        assert!(after_first, "the first lock's teardown is not reported at all");
        assert!(
            !after_rebuild,
            "a rebuilt vault still reports the session as torn down, so every later lock in \
             this window is silently disarmed"
        );
        assert!(
            !after_second,
            "the SECOND lock of one session reports a teardown that never happened -- the \
             caller skips its recovery and the vault does not lock"
        );
    }

    /// The other direction, which the same field is also the only guard for:
    /// a teardown that DID run must not be retracted by the rebuild failing,
    /// or the caller asks for the master password the user just gave, to
    /// retry the backend start that just failed.
    #[test]
    fn a_failed_rebuild_does_not_retract_the_teardown_that_ran() {
        let after_lock = session_torn_down(false, LockProgress::TeardownStarted);
        assert!(
            session_torn_down(after_lock, LockProgress::RebuildFailed),
            "a teardown that ran and then failed to repopulate is reported as no teardown at \
             all, so the caller runs the whole sequence again on a session that is already gone"
        );
    }

    /// **A worker that reported NOTHING never tore anything down.**
    ///
    /// The lock arm sets the flag from `std::thread::spawn` returning, which
    /// is a claim about a thread existing and not about the teardown running.
    /// If the frame thread's forwarding of the two channel ends is dropped --
    /// or the worker panics before it asks for the master password -- the
    /// step channel goes `Disconnected` with no step ever seen, and the
    /// window would otherwise tell the caller "already torn down" about a
    /// session whose cache is full and whose `bw serve` still answers. That
    /// is the v0.5.0 defect, reachable through the in-window lock.
    #[test]
    fn a_teardown_that_never_reported_a_step_retracts_its_own_claim() {
        let after_lock = session_torn_down(false, LockProgress::TeardownStarted);
        assert!(after_lock, "control: the lock arm's own step must claim the teardown");
        assert!(
            !session_torn_down(after_lock, LockProgress::TeardownNeverRan),
            "a lock whose worker ended without ever reporting a step still reports the session \
             as torn down, so the caller skips the only recovery that lock can get and the \
             vault does not lock"
        );
    }

    /// **A lock only ever reaches FURTHER**, all nine pairs.
    ///
    /// The property the two `bool` flags did not have. `worker_started` and
    /// `teardown_reported` were ordinary fields, so every `= false` a review
    /// found -- appended to the `NeedsSignIn` arm, appended to the lock catch
    /// -- was a legal write of a legal value that no guard in this file
    /// looked at. Here going backwards is not a defect to be pinned, it is an
    /// answer [`lock_reach_after`] cannot give.
    #[test]
    fn a_lock_only_ever_reaches_further() {
        use LockReach::{Nothing, StepReported, WorkerStarted};
        const ALL: [LockReach; 3] = [Nothing, WorkerStarted, StepReported];
        // (before, reached, after)
        let expected = [
            (Nothing, Nothing, Nothing),
            (Nothing, WorkerStarted, WorkerStarted),
            (Nothing, StepReported, StepReported),
            (WorkerStarted, Nothing, WorkerStarted),
            (WorkerStarted, WorkerStarted, WorkerStarted),
            (WorkerStarted, StepReported, StepReported),
            (StepReported, Nothing, StepReported),
            (StepReported, WorkerStarted, StepReported),
            (StepReported, StepReported, StepReported),
        ];
        for &(before, reached, after) in &expected {
            assert_eq!(
                lock_reach_after(before, reached),
                after,
                "lock_reach_after({before:?}, {reached:?}) is a row of this table that is \
                 wrong, and every row of it is a lock either forgetting a teardown that ran \
                 or claiming one that did not"
            );
        }
        for &before in &ALL {
            for &reached in &ALL {
                assert!(
                    expected.iter().any(|&(b, r, _)| b == before && r == reached),
                    "({before:?}, {reached:?}) has no row in the table, so its answer is \
                     unchecked"
                );
                assert!(
                    lock_reach_after(before, reached) >= before,
                    "a lock at {before:?} was moved BACKWARDS by {reached:?}. That is the \
                     whole defect class: un-reporting a step retracts a teardown that really \
                     ran and `main` dismantles the session twice; un-starting a worker stops \
                     the retraction firing at all and the vault says locked with `bw serve` \
                     still holding the session"
                );
            }
        }
    }

    /// **The two facts the rule reads, and that neither can be lost.**
    ///
    /// `LockStage` is what `InWindowLock` actually keeps, so this is the
    /// accessor pair [`retracts_the_teardown`] is fed. The last line is the
    /// measured survivor `self.teardown_reported = false;` in the only
    /// spelling that still typechecks.
    #[test]
    fn a_stage_never_un_reports_a_step_or_un_starts_a_worker() {
        let mut stage = LockStage::fresh();
        assert!(
            !stage.worker_started() && !stage.teardown_reported(),
            "a window that has not locked already claims a worker or a reported step, so the \
             retraction is decided from facts that were never true"
        );
        stage.reached(LockReach::WorkerStarted);
        assert!(
            stage.worker_started() && !stage.teardown_reported(),
            "the spawn does not record a started worker, or it records a REPORTED step -- the \
             first leaves the retraction unable to fire, the second makes it unreachable"
        );
        stage.reached(LockReach::StepReported);
        assert!(
            stage.worker_started() && stage.teardown_reported(),
            "a reported step does not imply the worker that reported it"
        );
        stage.reached(LockReach::Nothing);
        assert!(
            stage.worker_started() && stage.teardown_reported(),
            "a stage was talked back down to `Nothing`, which is the `= false` write this \
             file has now had three reviews about"
        );
    }

    /// A lock with no frame behind it: the closures are stubs, the rebuild
    /// answers `None` (the failed-rebuild path, which needs no
    /// `VaultFrameHandles` -- there is no way to build one from this module),
    /// and nothing here spawns a process, opens a window or touches disk.
    // test constructor; the `impl FnOnce` return shape is the point
    #[allow(clippy::type_complexity)]
    fn a_lock_under_test(
        relocked: &Rc<RefCell<bool>>,
    ) -> InWindowLock<
        impl FnOnce(&mpsc::Sender<TeardownStep>, mpsc::Receiver<String>) + Send + 'static,
        impl FnOnce(
            Option<crate::settings::Settings>,
        )
            -> Option<(vault_window::VaultFrameFn, vault_window::VaultFrameHandles)>,
    > {
        InWindowLock::new(
            |_step_tx: &mpsc::Sender<TeardownStep>, _token_rx: mpsc::Receiver<String>| {},
            |_edited: Option<crate::settings::Settings>| None,
            Rc::new(RefCell::new(None)),
            relocked.clone(),
            Rc::new(RefCell::new(None)),
        )
    }

    /// **A teardown that REPORTED a step is never retracted** -- driven
    /// through the real value, not through the rule.
    ///
    /// This is the measured survivor A1 as behaviour. `catch_the_lock` cannot
    /// be called from a test (it needs a live `VaultFrameHandles` reporting a
    /// lost session, and this module cannot build one), so the lock arm is
    /// reproduced here in its two effects -- the stage advance and the write
    /// of `relocked` through the rule -- and then the drain and the
    /// retraction are the production ones. A write that un-reports the step,
    /// in the arm or anywhere else, ends with `relocked` false and `main`
    /// tearing down a session that is already dismantled.
    #[test]
    fn a_worker_that_reported_a_step_and_then_died_keeps_its_teardown() {
        let relocked = Rc::new(RefCell::new(false));
        let mut lock = a_lock_under_test(&relocked);
        lock.stage.reached(LockReach::WorkerStarted);
        *relocked.borrow_mut() = session_torn_down(false, LockProgress::TeardownStarted);
        let step_tx = lock.step_tx.take().expect("the lock holds the only sender");
        step_tx.send(TeardownStep::NeedsSignIn).expect("the receiver is the lock own end");
        let mut vault_fn: Option<vault_window::VaultFrameFn> = None;
        assert!(
            matches!(lock.answer_the_teardown(&mut vault_fn), Ok(Event::TeardownDone)),
            "the drain did not answer the step the worker really sent"
        );
        lock.retract_if_the_teardown_never_ran(WorkFailure::WorkerDied);
        assert!(
            *relocked.borrow(),
            "a worker that reported `NeedsSignIn` and then died had its teardown RETRACTED, \
             so `main` runs a second teardown of a session already dismantled -- the master \
             password is asked for again to redo work that is done"
        );
    }

    /// The same walk with the `Finished` step, whose arm also rebuilds.
    #[test]
    fn a_worker_that_finished_and_then_died_keeps_its_teardown() {
        let relocked = Rc::new(RefCell::new(false));
        let mut lock = a_lock_under_test(&relocked);
        lock.stage.reached(LockReach::WorkerStarted);
        *relocked.borrow_mut() = session_torn_down(false, LockProgress::TeardownStarted);
        let step_tx = lock.step_tx.take().expect("the lock holds the only sender");
        step_tx.send(TeardownStep::Finished).expect("the receiver is the lock own end");
        let mut vault_fn: Option<vault_window::VaultFrameFn> = None;
        assert!(
            matches!(lock.answer_the_teardown(&mut vault_fn), Ok(Event::WorkFailed)),
            "the rebuild stub answered `None`, so this walk must be the failed-rebuild one"
        );
        lock.retract_if_the_teardown_never_ran(WorkFailure::WorkerDied);
        assert!(
            *relocked.borrow(),
            "a worker that finished its teardown and then died had it retracted, so the \
             session is torn down twice"
        );
    }

    /// **THE SECOND LOCK OF ONE SESSION, driven rather than argued.**
    ///
    /// The first claim starts a worker and answers `TeardownStarted`. Every
    /// claim after it must answer `TeardownAlreadySpent` -- the closures are
    /// `FnOnce` and there is exactly one of each per window.
    ///
    /// **This is the assertion that did not exist**, and the reason it did
    /// not is that the thing to assert about was an ABSENCE: no second
    /// teardown, nothing to write a test against. What it cost was measured
    /// rather than argued -- the second lock cleared the token, entered a
    /// working stage draining a channel nothing sends on, closed the window
    /// with no token, and `main` called `std::process::exit(1)` with no
    /// dialog. Press Lock, sign back in, press Lock, and the app vanishes.
    ///
    /// The THIRD claim is asserted too. It is unreachable in a real window
    /// -- the host ends the window on the second -- but the recording it
    /// depends on is per-claim rather than latched, and a latch is exactly
    /// the shape that reads correct and answers the first lock forever.
    #[test]
    fn a_second_claim_reports_the_teardown_spent_and_so_does_a_third() {
        let relocked = Rc::new(RefCell::new(false));
        let mut lock = a_lock_under_test(&relocked);
        assert!(
            !lock.the_teardown_was_already_spent(),
            "control: a lock that has caught nothing yet already reports its teardown \
             spent, so every FIRST lock would be sent down the second-lock arm"
        );

        assert_eq!(
            lock.claim_the_teardown(),
            LockProgress::TeardownStarted,
            "the FIRST lock of a window did not claim its teardown, so nothing is torn \
             down at all"
        );
        assert!(
            !lock.the_teardown_was_already_spent(),
            "the first lock reports itself as a second one, so a lock that DID start a \
             worker is sent to the exit instead of to its own spinner"
        );

        for nth in ["second", "third"] {
            assert_eq!(
                lock.claim_the_teardown(),
                LockProgress::TeardownAlreadySpent,
                "the {nth} lock of one window claims a teardown that is already spent, so \
                 the host is told a worker started when none did"
            );
            assert!(
                lock.the_teardown_was_already_spent(),
                "the {nth} lock does not report its teardown spent, so the host sends it \
                 into a working stage whose channel is `Disconnected` from the first \
                 poll -- the window closes with no token and `main` exits 1 in silence"
            );
        }
    }

    /// **And the other direction, which is the one the vault actually hangs
    /// on:** a worker that started and reported NOTHING must retract, so the
    /// caller runs the only recovery that lock will ever get.
    #[test]
    fn a_worker_that_reported_nothing_retracts_through_the_real_value() {
        let relocked = Rc::new(RefCell::new(false));
        let mut lock = a_lock_under_test(&relocked);
        lock.stage.reached(LockReach::WorkerStarted);
        *relocked.borrow_mut() = session_torn_down(false, LockProgress::TeardownStarted);
        assert!(*relocked.borrow(), "control: the lock arm claims the teardown it started");
        lock.retract_if_the_teardown_never_ran(WorkFailure::WorkerDied);
        assert!(
            !*relocked.borrow(),
            "a teardown worker that died having reported nothing still reports the session as \
             torn down. `main` skips its own recovery, and the vault shows `locked` with the \
             cache full and `bw serve` still holding the session -- the v0.5.0 defect"
        );
    }

    /// **The whole of [`retracts_the_teardown`], spelled out rather than
    /// derived** -- all eight combinations of its three inputs, in one table,
    /// so a rewritten predicate cannot be checked against itself.
    ///
    /// This test exists because the condition it covers used to be three bare
    /// terms inside `run_from_vault`'s frame closure, where nothing could
    /// reach it. Two separate one-token inversions of it were MEASURED green
    /// across the entire suite, and one of them was the v0.5.0 defect
    /// restored: a worker that dies having reported nothing keeps
    /// `relocked: true`, `main` skips its recovery, and the vault reports
    /// itself locked with a full cache and a live `bw serve`.
    ///
    /// The exhaustiveness is what kills a predicate that IGNORES one of its
    /// arguments: every input is the sole difference between some pair of rows
    /// below, so dropping any one of the three makes two rows disagree.
    #[test]
    fn the_retraction_rule_is_a_table_over_every_combination_of_its_three_inputs() {
        // (why, worker_started, teardown_reported, retracts)
        let expected: &[(WorkFailure, bool, bool, bool)] = &[
            // The one row that retracts, and the only one: the worker really
            // started, it really died, and it never reported a step.
            (WorkFailure::WorkerDied, true, false, true),
            // It reported a step first, so the teardown really ran -- a
            // retraction here sends `main` to tear down a session already
            // dismantled, and the claim it retracts was true.
            (WorkFailure::WorkerDied, true, true, false),
            // No worker was ever spawned (the second lock of one session,
            // `FnOnce` spent), so there is no claim of this shape to retract.
            (WorkFailure::WorkerDied, false, false, false),
            (WorkFailure::WorkerDied, false, true, false),
            // The deadline: the worker is ALIVE and mid-sequence. Never.
            (WorkFailure::Deadline, true, false, false),
            (WorkFailure::Deadline, true, true, false),
            (WorkFailure::Deadline, false, false, false),
            (WorkFailure::Deadline, false, true, false),
        ];
        for &(why, worker_started, teardown_reported, retracts) in expected {
            assert_eq!(
                retracts_the_teardown(why, worker_started, teardown_reported),
                retracts,
                "retracts_the_teardown({why:?}, {worker_started}, {teardown_reported}) is the \
                 wrong way round. Retracting when it should not re-runs a teardown against a \
                 session that is already down, or against one another thread is still \
                 dismantling; NOT retracting when it should leaves the window claiming a \
                 teardown that never happened -- `main` skips its recovery and the vault \
                 reports itself locked with the cache full and `bw serve` still answering"
            );
        }
        assert_eq!(expected.len(), 8, "the table is no longer all eight combinations");
        // Exhaustiveness on `WorkFailure` itself: a third variant makes this
        // fail to compile, rather than quietly leaving four rows unwritten.
        for &(why, ..) in expected {
            match why {
                WorkFailure::WorkerDied | WorkFailure::Deadline => {}
            }
        }
        // Each argument is the SOLE difference across some pair of rows above,
        // so a predicate that ignores it cannot satisfy both. Stated here as
        // well as implied by the table, because "the table is exhaustive" and
        // "every argument matters" are different claims.
        assert_ne!(
            retracts_the_teardown(WorkFailure::WorkerDied, true, false),
            retracts_the_teardown(WorkFailure::Deadline, true, false),
            "`why` is ignored: the deadline and a dead worker are answered alike"
        );
        assert_ne!(
            retracts_the_teardown(WorkFailure::WorkerDied, true, false),
            retracts_the_teardown(WorkFailure::WorkerDied, false, false),
            "`worker_started` is ignored: a lock that spawned nothing retracts a claim it \
             never made"
        );
        assert_ne!(
            retracts_the_teardown(WorkFailure::WorkerDied, true, false),
            retracts_the_teardown(WorkFailure::WorkerDied, true, true),
            "`teardown_reported` is ignored: a worker that reported a step is treated as one \
             that reported none"
        );
    }

    /// The rule and [`session_torn_down`] read together, which is the claim
    /// the window actually makes: on the one retracting row the flag really
    /// goes back to `false`, and on the neighbouring rows it really stays set.
    #[test]
    fn only_the_retracting_row_puts_the_flag_back_to_false() {
        let after_lock = session_torn_down(false, LockProgress::TeardownStarted);
        assert!(after_lock, "control: the lock arm's own step must claim the teardown");
        for (why, worker_started, teardown_reported) in [
            (WorkFailure::WorkerDied, true, true),
            (WorkFailure::Deadline, true, false),
        ] {
            assert!(
                !retracts_the_teardown(why, worker_started, teardown_reported),
                "control: this row is supposed to leave the claim standing"
            );
            assert!(
                after_lock,
                "a row that does not retract must leave `relocked` exactly as the lock arm set \
                 it -- the window must not answer `false` about a session that IS being torn \
                 down"
            );
        }
        assert!(
            retracts_the_teardown(WorkFailure::WorkerDied, true, false),
            "control: the retracting row"
        );
        assert!(
            !session_torn_down(after_lock, LockProgress::TeardownNeverRan),
            "the retraction does not actually clear the flag"
        );
    }

    /// One vault result, spelled out field by field so a new field cannot be
    /// silently defaulted into these fixtures.
    fn result_with(
        locked: bool,
        edited: Option<crate::settings::Settings>,
    ) -> vault_window::VaultWindowResult {
        vault_window::VaultWindowResult {
            locked,
            needs_reauth: false,
            edited_settings: edited,
            switch_to: None,
            add_account: false,
            remove_account: false,
            account_details: None,
        }
    }

    /// A `Settings` that is NOT the default, so "the edit survived" cannot be
    /// satisfied by a struct nobody wrote to.
    fn edited_settings() -> crate::settings::Settings {
        let mut settings = crate::settings::Settings::default();
        settings.auto_lock_enabled = !settings.auto_lock_enabled;
        assert_ne!(
            settings,
            crate::settings::Settings::default(),
            "control: the fixture equals the default, so every assertion below would pass \
             against a `Settings` the gear never touched"
        );
        settings
    }

    /// **THE FINDING: a gear visit made before a lock reached `main` as
    /// nothing at all.**
    ///
    /// `build_frame` gives every frame a fresh `edited_settings` cell, so the
    /// rebuilt session's result carries `None` -- and the tail used to
    /// overwrite the lock's own carefully preserved result with it. `main` is
    /// the only writer of `settings.json`, so the change was not merely
    /// delayed: it was gone.
    #[test]
    fn a_gear_visit_made_before_the_lock_survives_the_rebuilt_session() {
        let merged = carry_settings_forward(
            Some(result_with(true, Some(edited_settings()))),
            Some(result_with(false, None)),
        )
        .expect("a window with two sessions must produce a result");
        assert_eq!(
            merged.edited_settings,
            Some(edited_settings()),
            "the preference change the user made before locking was discarded by the session \
             that replaced it"
        );
        assert!(
            !merged.locked,
            "the LATER session decides the lock/close fields; carrying `locked` forward would \
             send `main` to run a lock recovery against the vault this window just rebuilt"
        );
    }

    /// The other half of the same rule: everything that is *not* a gear visit
    /// comes from the later session, and the rebuilt session's own gear visit
    /// is not overwritten by the older one.
    #[test]
    fn the_rebuilt_sessions_own_gear_visit_wins_when_both_carry_one() {
        let mut newer = edited_settings();
        newer.auto_lock_minutes += 7;
        assert_ne!(newer, edited_settings(), "control: the two fixtures are the same edit");
        let merged = carry_settings_forward(
            Some(result_with(true, Some(edited_settings()))),
            Some(result_with(false, Some(newer.clone()))),
        )
        .expect("a window with two sessions must produce a result");
        assert_eq!(
            merged.edited_settings,
            Some(newer),
            "the gear visit made AFTER the lock was overwritten by the one made before it, so \
             the window's last word about the user's preferences is its first one"
        );
    }

    /// **The failed-rebuild path must not be broken by the fix for the
    /// succeeding one.** No vault came back, so the lock's own result -- the
    /// only one there is, `locked: true` included -- is the whole answer.
    #[test]
    fn a_lock_whose_rebuild_failed_still_reports_the_lock_and_its_gear_visit() {
        let merged = carry_settings_forward(Some(result_with(true, Some(edited_settings()))), None)
            .expect("the failed-rebuild path still has the lock's own result");
        assert!(
            merged.locked,
            "a lock whose rebuild failed stopped reporting the lock, so `main`'s branches see \
             an ordinary close of a vault that is not there"
        );
        assert_eq!(merged.edited_settings, Some(edited_settings()));
    }

    /// An ordinary close of the second host -- no lock at all -- still
    /// produces the frame's own cells. Deleting the tail entirely made this
    /// return `None`, which `main` answers with an all-`false` fallback: a
    /// close that silently discards a gear visit, an account switch and the
    /// warm account details together.
    #[test]
    fn an_ordinary_close_reports_the_only_session_there_was() {
        let merged = carry_settings_forward(None, Some(result_with(false, Some(edited_settings()))))
            .expect("an ordinary close must still produce outcome cells");
        assert_eq!(merged.edited_settings, Some(edited_settings()));
        assert!(
            carry_settings_forward(None, None).is_none(),
            "a window that had no vault frame at all invents a result, which `main` would read \
             as an ordinary close"
        );
    }

    /// How one non-crossing field is read out of a result. A `String` and not
    /// the value, because `VaultWindowResult` is neither `Debug` nor `Clone`
    /// and the six fields are six different types.
    type FieldRead = fn(&vault_window::VaultWindowResult) -> String;

    /// **The six fields [`carry_settings_forward`]'s doc says must come from
    /// the LATER session** -- every field of `VaultWindowResult` except
    /// `edited_settings`.
    ///
    /// A table rather than six assertions, so a seventh field added to the
    /// struct is one row here rather than a whole test nobody writes. The
    /// count is asserted against the fixtures' own field count below.
    fn non_crossing_fields() -> [(&'static str, FieldRead); 6] {
        [
            ("locked", |r| format!("{}", r.locked)),
            ("needs_reauth", |r| format!("{}", r.needs_reauth)),
            ("switch_to", |r| format!("{:?}", r.switch_to)),
            ("add_account", |r| format!("{}", r.add_account)),
            ("remove_account", |r| format!("{}", r.remove_account)),
            ("account_details", |r| format!("{:?}", r.account_details)),
        ]
    }

    /// A result whose six non-crossing fields are ALL set to the value that
    /// asks `main` to do something (`loud`), or all to the value that asks for
    /// nothing (`quiet`).
    ///
    /// This exists because `result_with` built every one of them as `false` /
    /// `None`, so no fixture in this file could tell a field that crossed the
    /// lock from a field that did not: a merge that additionally did
    /// `after.needs_reauth |= before.needs_reauth` -- a master-password prompt
    /// on a vault the window had just rebuilt -- was measured green across the
    /// entire suite.
    ///
    /// Spelled out field by field, and `edited_settings` deliberately `None`
    /// on both sides so the crossing field is tested where it is tested and
    /// not accidentally here.
    fn every_field_set(loud: bool, id: &crate::accounts::AccountId) -> vault_window::VaultWindowResult {
        vault_window::VaultWindowResult {
            locked: loud,
            needs_reauth: loud,
            edited_settings: None,
            switch_to: loud.then(|| id.clone()),
            add_account: loud,
            remove_account: loud,
            account_details: loud.then(|| crate::login_ui::BwStatusDetails {
                status: crate::login_ui::BwStatus::Unlocked,
                user_email: Some("loud@example.invalid".to_string()),
                server_url: Some("https://example.invalid".to_string()),
            }),
        }
    }

    /// **THE FINDING: of the six fields the doc says must not cross the lock,
    /// exactly one was pinned.**
    ///
    /// `locked` had a test; `needs_reauth`, `switch_to`, `add_account`,
    /// `remove_account` and `account_details` had none, and every fixture in
    /// this file built all six as `false`/`None`, so nothing could distinguish
    /// crossing from not. A merge that additionally did
    /// `after.needs_reauth |= before.needs_reauth` survived the whole suite:
    /// a pre-lock re-auth request then reaches `main` about a session the
    /// window has just REBUILT, which is a master password demanded on a live
    /// vault.
    ///
    /// Both directions are checked, because they fail to different mutations:
    /// this one to a field leaking FORWARD out of the ending session, and
    /// [`the_rebuilt_sessions_own_requests_all_survive_the_merge`] to a field
    /// being clobbered on the way through.
    #[test]
    fn no_request_of_the_ending_session_crosses_the_lock_except_the_gear_visit() {
        let id = crate::accounts::AccountId::generate();
        let before = every_field_set(true, &id);
        let after = every_field_set(false, &id);
        let fields = non_crossing_fields();
        assert_eq!(fields.len(), 6, "the table no longer covers every non-crossing field");
        // Control: the two fixtures really do disagree on every field, so a
        // green run below is a fact about the merge and not about two fixtures
        // that were equal all along -- which is precisely the state this file
        // was in.
        for (name, read) in fields {
            assert_ne!(
                read(&before),
                read(&after),
                "control: the two fixtures agree on `{name}`, so the assertion below cannot \
                 tell a field that crossed the lock from one that did not"
            );
        }

        let expected: Vec<String> = fields.iter().map(|(_, read)| read(&after)).collect();
        let merged = carry_settings_forward(Some(before), Some(after))
            .expect("a window with two sessions must produce a result");
        for ((name, read), want) in fields.into_iter().zip(expected) {
            assert_eq!(
                read(&merged),
                want,
                "`{name}` crossed the lock. Every field but `edited_settings` is a request \
                 about the session that is ENDING; carried into the rebuilt session's result \
                 it tells `main` to act on a vault this window has already brought back -- a \
                 lock recovery, a master-password prompt, an account switch or an account \
                 removal against a live session"
            );
        }
    }

    /// The other direction: nothing the REBUILT session asked for is lost or
    /// overwritten by the older result. Without this, a merge that simply
    /// zeroed the six fields would pass the test above.
    #[test]
    fn the_rebuilt_sessions_own_requests_all_survive_the_merge() {
        let id = crate::accounts::AccountId::generate();
        let before = every_field_set(false, &id);
        let after = every_field_set(true, &id);
        let fields = non_crossing_fields();
        for (name, read) in fields {
            assert_ne!(
                read(&before),
                read(&after),
                "control: the two fixtures agree on `{name}`"
            );
        }
        let expected: Vec<String> = fields.iter().map(|(_, read)| read(&after)).collect();
        let merged = carry_settings_forward(Some(before), Some(after))
            .expect("a window with two sessions must produce a result");
        for ((name, read), want) in fields.into_iter().zip(expected) {
            assert_eq!(
                read(&merged),
                want,
                "`{name}` was dropped or overwritten by the pre-lock session's answer, so a \
                 request the user made AFTER signing back in is silently discarded"
            );
        }
    }

    /// The gear visit crosses in the presence of all six, which the two tests
    /// above deliberately do not check (their fixtures carry no edit at all).
    /// Together the three say: exactly one field crosses, and it is that one.
    #[test]
    fn the_gear_visit_crosses_while_the_six_beside_it_do_not() {
        let id = crate::accounts::AccountId::generate();
        let mut before = every_field_set(true, &id);
        before.edited_settings = Some(edited_settings());
        let after = every_field_set(false, &id);
        let merged = carry_settings_forward(Some(before), Some(after))
            .expect("a window with two sessions must produce a result");
        assert_eq!(
            merged.edited_settings,
            Some(edited_settings()),
            "the gear visit made before the lock did not survive alongside the six fields that \
             must not"
        );
        for (name, read) in non_crossing_fields() {
            assert_eq!(
                read(&merged),
                read(&every_field_set(false, &id)),
                "`{name}` crossed the lock when a gear visit was present, so the one field \
                 that is allowed to cross drags the other six with it"
            );
        }
    }
}

/// The vault host's own wiring, pinned by source position -- the same way
/// `startup_window_tests` pins the startup host's, and for the same reason:
/// `eframe::Frame` has no public constructor, so neither frame closure can be
/// called by a test at all.
#[cfg(test)]
mod lock_host_tests {
    use super::startup_window_tests::{code, production};

    /// **One eframe launch, one raise, THREE hosts.**
    ///
    /// The count below went from two to three when `run_from_working` arrived,
    /// and a raised number is normally the dishonest edit -- here it is the
    /// only honest one: the whole claim is that every host in this module hands
    /// its closure to the one opener rather than opening a window of its own,
    /// so the number has to be the number of hosts. The two assertions that
    /// must NOT move are the ones above it -- one eframe launch and one raise
    /// -- and those are what `foreground.rs` counts independently.
    ///
    /// `foreground.rs` lists this module as opening exactly one window titled
    /// `WINDOW_TITLE` and raising it exactly once, and that file is where the
    /// count lives. This is the same fact asserted from the side that can
    /// explain it: a second host that opened its own window would need that
    /// list relaxed to two, which is the strictly weaker statement -- and it
    /// would ship a second first-frame styling pass that can forget the raise
    /// independently of the first.
    ///
    /// Counted over the COMMENT-STRIPPED production half, because the needles
    /// are the sort a doc comment wants to name; this crate has shipped a
    /// guard that matched its own prose before.
    #[test]
    fn every_host_goes_through_the_one_window_opener() {
        let production = code(production());
        assert_eq!(
            production.matches(concat!("run_ui_", "native(WINDOW_TITLE,")).count(),
            1,
            "this module opens its window somewhere other than `run_the_one_window`, or in \r
             more than one place -- `foreground.rs` says it opens exactly one"
        );
        assert_eq!(
            production.matches(concat!("raise_window(", "WINDOW_TITLE)")).count(),
            1,
            "this module asks for the foreground somewhere other than the one opener"
        );
        assert_eq!(
            production.matches(concat!("run_the_one_", "window(options, move |ui, frame|")).count(),
            2,
            "the two hosts that take their options as a parameter do not both hand their \r
             closure to the one opener, so one of them either draws nothing or opens a \r
             window of its own"
        );
        // The third host builds its own options at the call, because it is the
        // only one whose caller has no vault frame to take them from -- hence a
        // needle of its own rather than a raised count on the one above, which
        // would be satisfied by two calls from one host.
        assert_eq!(
            production
                .matches(concat!(
                    "run_the_one_",
                    "window(the_vault_windows_viewport(), move |ui, frame|"
                ))
                .count(),
            1,
            "the warm-launch host does not hand its closure to the one opener, so the launch \r
             the second report was about either draws nothing or opens a window of its own"
        );
    }

    /// **The host's own body**: `run_from_vault` from its head to the end of
    /// production code, comments stripped.
    ///
    /// **The lock's touch points are NO LONGER IN HERE**, and that is the
    /// whole of what changed under these guards. `InWindowLock` and
    /// `finish_the_locked_session` sit ABOVE `run` -- with the one window
    /// opener, which is where this module keeps what both hosts share -- so
    /// this slice is the CALL SITES and nothing else. Every guard below
    /// therefore says which of the two regions it is a statement about, and
    /// the ones that moved carry a control asserting the needle is NOT in the
    /// other region. A guard that quietly matched the lifted body from here,
    /// or the call site from there, would pass for free, which is this
    /// ledger's house defect in its precise form for a lift.
    ///
    /// Stripping first is not tidiness: the arms below are guarded on names
    /// -- `CancelClose`, `vault_close(`, `TeardownStep::` -- that this
    /// module's own prose says out loud, and a guard that matched the raw
    /// source would go on passing after the call itself was deleted. This
    /// crate has shipped exactly that mistake before.
    fn closure() -> String {
        let production = code(production());
        let at = production
            .find(concat!("pub fn run_from_", "vault<T, S, B>("))
            .expect(
                "the vault host is gone entirely -- the lock is back to tearing the window \
                 down and reopening it",
            );
        // **Bounded forward at the THIRD host**, not run to the end of
        // production. `run_from_working` sits below this one and has a
        // `Stage::Working` arm and a `std::thread::spawn` of its own; left
        // unbounded, the negative guards here -- "the vault host does NOT start
        // a thread beside the shared catch" chief among them -- would fail on
        // code that belongs to a host they are not about, and the positive ones
        // could be satisfied by it.
        let rest = &production[at..];
        let closure = match rest.find(concat!("pub fn run_from_", "working<P, W, V>(")) {
            Some(end) => rest[..end].to_string(),
            None => rest.to_string(),
        };
        assert!(
            closure.len() > 3_000,
            "the vault host sliced down to {} bytes, which is not the whole of it -- every \
             guard below would then be a statement about a region that stops short of the \
             code it names",
            closure.len()
        );
        // **The lifted value is really outside this slice.** If it were ever
        // moved below the host, every "the call site does X" guard here would
        // be satisfied by the lifted body itself and every "the lifted body
        // does X" control would be satisfied twice.
        assert!(
            !closure.contains(concat!("struct InWindow", "Lock<T, B> {")),
            "the shared lock value has moved BELOW the vault host, so this slice contains it \
             and the two regions the guards below distinguish are one region"
        );
        closure
    }

    /// The shared lock value: from its declaration to the startup host, which
    /// is the next production item below it. Comments already stripped.
    ///
    /// Bounded forward at `run` rather than run to the end of production, for
    /// the reason `startup_window_tests::closure` is bounded at
    /// `run_from_vault`: unbounded, every `contains` here would be satisfied
    /// by either host's own body and deleting the lifted code would leave this
    /// file green on the strength of a call site.
    fn lock_value() -> String {
        let production = code(production());
        let at = production
            .find(concat!("struct InWindow", "Lock<T, B> {"))
            .expect(
                "the shared lock value is gone -- the lock's touch points are back inside one \
                 host, so the other host can only get them by copying them",
            );
        let rest = &production[at..];
        let end = rest
            .find(concat!("pub fn ", "run<P, W, V, T, B>("))
            .expect("the shared lock value is not above the startup host");
        let value = rest[..end].to_string();
        assert!(
            value.len() > 2_000,
            "the shared lock value sliced down to {} bytes, which is not the whole of it",
            value.len()
        );
        // Positive control on the slice: it really is the lifted region and
        // not a region that reaches into a host.
        assert!(
            !value.contains(concat!("run_the_one_", "window(options, move |ui, frame|")),
            "control: the lifted region reaches into a host's frame closure"
        );
        value
    }

    /// One method of the lifted value, bounded by the next item below it.
    /// Every guard that moved names the METHOD it moved into, not merely the
    /// value: a needle that drifted from the catch into the drain would
    /// otherwise still be "in the lifted body".
    fn lifted(from: &str, to: &str) -> String {
        let value = lock_value();
        let start = value
            .find(from)
            .unwrap_or_else(|| panic!("the lifted value has no {from:?}: {value}"));
        let rest = &value[start..];
        let end = rest
            .find(to)
            .unwrap_or_else(|| panic!("{from:?} is not followed by {to:?}: {value}"));
        let body = rest[..end].to_string();
        assert!(
            body.len() > 200,
            "{from:?} sliced down to {} bytes, which is not the whole of it",
            body.len()
        );
        body
    }

    /// The two regions a lock decision could live in: the shared value and
    /// the host that calls it. **Not the whole production half** -- the rule
    /// `retracts_the_teardown` is itself written in terms of `worker_started`
    /// and `teardown_reported`, so a ban over the file would forbid the rule
    /// its own body and the guard would be red on a correct tree.
    fn where_a_lock_decision_could_live() -> String {
        format!("{}\n{}", lock_value(), closure())
    }

    /// **The startup host**, bounded the same way the vault host is: from
    /// its own `pub fn` down to the next one. Added when step 5 wired the
    /// lock into it -- the guard below names both call sites rather than
    /// raising a number, which is what that step's brief requires and what
    /// keeps "one caller per host" a statement about each host.
    fn startup_host() -> String {
        let production = code(production());
        let at = production
            .find(concat!("pub fn ", "run<P, W, V, T, B>("))
            .expect(
                "the startup host is gone entirely -- the single-window startup is gone \
                 with it",
            );
        let rest = &production[at..];
        let end = rest
            .find(concat!("pub fn run_from_", "vault<T, S, B>("))
            .expect("the startup host is no longer above the vault host");
        let host = rest[..end].to_string();
        assert!(
            host.len() > 3_000,
            "the startup host sliced down to {} bytes, which is not the whole of it",
            host.len()
        );
        assert!(
            !host.contains(concat!("struct InWindow", "Lock<T, B> {")),
            "control: the startup host slice reaches back over the shared lock value"
        );
        host
    }

    fn catch_body() -> String {
        lifted(concat!("fn catch_the_", "lock("), concat!("fn hand_over_the_", "token("))
    }

    fn drain_body() -> String {
        lifted(
            concat!("fn answer_the_", "teardown("),
            concat!("fn retract_if_the_teardown_never_", "ran("),
        )
    }

    fn retract_body() -> String {
        lifted(
            concat!("fn retract_if_the_teardown_never_", "ran("),
            concat!("fn finish_the_locked_", "session("),
        )
    }

    fn tail_body() -> String {
        let value = lock_value();
        let at = value
            .find(concat!("fn finish_the_locked_", "session("))
            .expect("the shared tail is gone, so each host merges its two sessions by hand");
        value[at..].to_string()
    }

    /// The host's `Stage::Vault` arm alone: the call site of the lock catch,
    /// and nothing else.
    fn vault_arm() -> String {
        let closure = closure();
        let start = closure
            .find(concat!("Stage::Vault ", "=>"))
            .expect("the vault host has no vault stage at all");
        let rest = &closure[start..];
        let end = rest
            .find(concat!("Stage::SignIn ", "=>"))
            .expect("the vault arm is not followed by the sign-in arm");
        let arm = rest[..end].to_string();
        assert!(
            arm.len() > 200,
            "the vault arm sliced down to {} bytes, which is not the whole of it",
            arm.len()
        );
        arm
    }

    /// **THE FEATURE, as a source guard.** The vault frame asks for the close
    /// itself on all three lock routes; if the catch does not cancel it, the
    /// window goes away and `main` opens another -- which is the blink, with
    /// every behavioural test in this file still green, because none of them
    /// can run a frame.
    ///
    /// **Two halves now, and both are load-bearing.** The cancel and the
    /// question live in `InWindowLock::catch_the_lock`, so that the startup
    /// host reaches the same code rather than a second copy; the host's vault
    /// arm has to CALL it. Pinned separately, with a control on each that the
    /// needle is not in the other region -- a lift whose body is perfect and
    /// whose call site was dropped is a window that closes on every lock, and
    /// it is invisible to any guard that reads the two regions as one.
    #[test]
    fn the_lock_arm_keeps_the_window_instead_of_letting_it_close() {
        let catch = catch_body();
        assert!(
            catch.contains(concat!("ViewportCommand::", "CancelClose")),
            "the lock catch does not cancel the vault frame's own close, so the window is torn \
             down and reopened -- the blink this feature exists to remove: {catch}"
        );
        // **Both arguments, in order.** `lost` replaced by `false` was measured
        // green across the whole suite here and at `8556e21`, where this call
        // was still inline: a session the backend has lost then reads as an
        // ordinary close, the window goes and `main` opens another -- the
        // blink, on the one route the user did not ask for. The rule cannot
        // see it (both are `bool`), so it is pinned here.
        assert!(
            catch.contains(concat!(
                "vault_",
                "close(ctx.input(|i| i.viewport().close_requested()), lost)"
            )),
            "the lock catch no longer asks `vault_close` what the close meant, with the \
             close request and the lost session in that order, so the decision is back inside \
             a frame closure no test can call -- or it is asking about something other than \
             this frame: {catch}"
        );
        assert!(
            catch.contains(concat!(
                "let lost = self.vault_handles.borrow().as_ref().is_some_and(|h| h.lost_",
                "session());"
            )),
            "the lost-session half of the question is read from something other than the \
             handles of the vault frame that is up, so a lock forced by a backend that dropped \
             the session is not caught: {catch}"
        );
        // Positive control on the slice: it really is the catch.
        assert!(
            catch.contains(concat!("VaultClose::", "Lock =>")),
            "control: the sliced region is not the method that decides what a close meant: \
             {catch}"
        );

        let closure = closure();
        assert_eq!(
            closure
                .matches(concat!("if lock.catch_the_", "lock(ui.ctx(), &mut vault_fn) {"))
                .count(),
            1,
            "the vault host does not ask the shared lock value to catch its close, exactly \
             once, with this frame's context and this host's vault frame slot. A MISSING call \
             is a perfectly lifted catch that nothing runs -- every guard over the lifted body \
             stays green and the window closes on every lock, which is the blink restored by \
             the refactor meant to enable removing it: {closure}"
        );
        // Positive control on the slice: it really is the arm that draws the
        // vault, and the call is in THAT arm rather than anywhere in the host.
        let arm = vault_arm();
        assert!(
            arm.contains(concat!("vault_fn(", "ui);")),
            "control: the sliced region is not the arm that draws the vault: {arm}"
        );
        assert!(
            arm.contains(concat!("if lock.catch_the_", "lock(ui.ctx(), &mut vault_fn) {")),
            "the catch is called from somewhere other than the vault arm, so a lock that \
             arrives while the vault is on screen is not caught at all: {arm}"
        );
        // **The call IS the condition, and nothing stands in front of it.**
        // `if false && lock.catch_the_lock(..)` left the needle in place and
        // the whole suite green: short-circuited away, the catch never runs,
        // so nothing is cancelled and nothing is torn down and the window
        // closes on every lock. Pinning the `if ` and the `{` is what makes
        // the guard a statement about a call the code REACHES rather than one
        // it merely contains -- the same reachability-over-mention lesson the
        // teardown flags' adjacency pin records.
        let at = arm
            .find(concat!("lock.catch_the_", "lock(ui.ctx(), &mut vault_fn)"))
            .expect("pinned just above");
        let transition = arm
            .find(concat!("advance(stage, Event::", "Locked)"))
            .unwrap_or_else(|| panic!("the vault arm takes no `Locked` transition: {arm}"));
        assert!(
            transition > at && transition - at < 200,
            "the `Locked` transition is not inside the block the catch guards, so the catch's \
             answer is computed and discarded: the window stays on the vault stage with its \
             close cancelled and no spinner ever appears"
        );

        // **Neither region holds the other's needle.** Without these two the
        // guard above would pass for free the moment the lifted body moved
        // back into the host, or the call site grew a second inline copy.
        assert!(
            !closure.contains(concat!("ViewportCommand::", "CancelClose")),
            "the vault host cancels a close of its own, beside the shared catch -- a second \
             copy of the touch point this lift exists to share: {closure}"
        );
        assert!(
            !catch.contains(concat!("lock.catch_the_", "lock(")),
            "control: the lifted catch contains its own call site, so the two slices overlap"
        );

        // The plain Close nobody may send, over BOTH regions.
        for (region, what) in [(&closure, "the vault host"), (&catch, "the lock catch")] {
            assert!(
                !region.contains(concat!("ViewportCommand::", "Close)")),
                "{what} sends a plain Close of its own: {region}"
            );
        }
    }

    /// **Every write of `relocked` goes through [`session_torn_down`], and
    /// none is a literal.**
    ///
    /// The name says "two" because that is what there were when the mutant
    /// below was first killed; there are THREE now -- the lock, the rebuild,
    /// and the retraction when the teardown worker dies having reported
    /// nothing. The count moved, the rule did not, and the mutant the name
    /// records (a literal `= true` in the lock arm) is still killed here.
    ///
    /// **Counted twice, deliberately.** Three inside the lifted value says
    /// every write the lock makes is routed; three in the WHOLE production
    /// half says there is no fourth anywhere else -- in particular not a copy
    /// left behind in a host, which counting the lifted region alone could
    /// never see.
    #[test]
    fn the_hosts_two_relocked_writes_both_go_through_the_rule() {
        let value = lock_value();
        let production = code(production());
        for (region, where_) in [
            (&value, "the shared lock value"),
            (&production, "this file"),
        ] {
            assert_eq!(
                region.matches(concat!("session_torn_", "down(was, ")).count(),
                3,
                "{where_} does not have exactly three writes of `relocked` routed through the \
                 rule -- one at the lock, one at the rebuild, and one retracting a teardown \
                 that never ran. A write that bypasses it is a `relocked` nothing checks; a \
                 MISSING one is a lock that claims a teardown nothing performed; a FOURTH is a \
                 second copy of a touch point that is supposed to exist once: {region}"
            );
        }
        // The two counts agreeing is the statement: all three writes are in
        // the lifted value and none survives in a host.
        for literal in [
            concat!("self.relocked.borrow_mut() = ", "true"),
            concat!("self.relocked.borrow_mut() = ", "false"),
            concat!("relocked_for_closure.borrow_mut() = ", "true"),
            concat!("relocked_for_closure.borrow_mut() = ", "false"),
        ] {
            assert!(
                !production.contains(literal),
                "this file assigns `relocked` the literal {literal:?} instead of asking \
                 `session_torn_down`, which is the shape that shipped a lock claiming a \
                 teardown it never started: {production}"
            );
        }
        // Positive controls: all five of the rule's decision points are really
        // in the lifted value, so the counts above are over the real sites.
        for needle in [
            concat!("LockProgress::", "TeardownStarted"),
            concat!("LockProgress::", "TeardownAlreadySpent"),
            concat!("LockProgress::", "VaultRebuilt"),
            concat!("LockProgress::", "RebuildFailed"),
            concat!("LockProgress::", "TeardownNeverRan"),
        ] {
            assert!(
                value.contains(needle),
                "control: {needle:?} is not in the shared lock value, so one of the five steps \
                 the rule is defined over is never actually reported: {value}"
            );
        }
    }

    /// **The retraction ASKS [`retracts_the_teardown`]; it does not decide
    /// inline.**
    ///
    /// The unit table above holds the rule to all eight combinations of its
    /// inputs. This is the other half, and it is the half that was missing:
    /// the condition selecting the retraction lived in a frame closure as
    /// three bare terms, and two separate one-token inversions of it --
    /// inverting `!teardown_reported`, and `WorkerDied` for `Deadline` -- were
    /// MEASURED green across the whole suite. `eframe::Frame` has no public
    /// constructor, so nothing behavioural in this crate can reach the arm; a
    /// source pin on the call is what ties the code to the tabled rule.
    ///
    /// The call is pinned AS WRITTEN, arguments and order included, so a
    /// swapped pair is caught here rather than by the rule (which cannot see
    /// it -- both are `bool`).
    ///
    /// **All of it now measures the lifted value**, because that is where the
    /// two flags live: they are private fields written in one arm each, and
    /// the host cannot reach them at all. The one thing measured at the CALL
    /// SITE is that the host asks for the retraction -- a lifted retraction
    /// nobody calls is a lock whose dead worker still reports itself torn
    /// down.
    #[test]
    fn the_retraction_asks_the_rule_rather_than_deciding_it_inline() {
        let value = lock_value();
        let retract = retract_body();
        assert_eq!(
            value
                .matches(concat!(
                    "retracts_the_teardown(why, self.stage.worker_started(), ",
                    "self.stage.teardown_reported())"
                ))
                .count(),
            1,
            "the shared lock value does not select the retraction through \
             `retracts_the_teardown`, called exactly once with `why`, `worker_started` and \
             `teardown_reported` in that order. A MISSING call is a lock whose teardown never \
             ran still reporting itself torn down -- `main` skips the only recovery it can get \
             and the vault says locked with the cache full and `bw serve` answering. A SECOND \
             call is a second decision point the rule does not govern: {value}"
        );
        assert!(
            retract.contains(concat!(
                "retracts_the_teardown(why, self.stage.worker_started(), ",
                "self.stage.teardown_reported())"
            )),
            "the call is not in `retract_if_the_teardown_never_ran`, so it is somewhere the \
             failure kind is not the one being answered: {retract}"
        );
        // The inline shape, banned term by term, over the shared value AND
        // the host -- the two places a decision could be written back by
        // hand, and not the rule's own body, which is written in exactly
        // these terms and must stay legal. Each of these three is one of the
        // mutations that survived when the condition lived in the closure.
        let regions = where_a_lock_decision_could_live();
        for (fragment, why) in [
            (
                concat!("why == WorkFailure::", "WorkerDied"),
                "the failure kind is tested by hand again, so which kinds retract is back to \
                 being a decision no test can reach",
            ),
            (
                concat!("&& worker_", "started"),
                "`worker_started` is conjoined inline instead of being handed to the rule",
            ),
            (
                concat!("!teardown_", "reported"),
                "`teardown_reported` is negated inline -- the exact term whose inversion \
                 restored the v0.5.0 defect and left the whole suite green",
            ),
        ] {
            assert!(
                !regions.contains(fragment),
                "{why}: {fragment:?} is back in the lock's own code: {regions}"
            );
        }
        // The host asks for it, exactly once, and hands the kind straight on.
        let closure = closure();
        assert_eq!(
            closure
                .matches(concat!("lock.retract_if_the_teardown_never_", "ran(why)"))
                .count(),
            1,
            "the vault host does not ask the shared value to retract, exactly once, with the \
             failure kind the watchdog just decided. A MISSING call leaves a perfectly lifted \
             retraction that nothing runs: a teardown worker that dies having reported nothing \
             still reports the session torn down, `main` skips the only recovery that lock can \
             get, and the vault says locked with `bw serve` still answering: {closure}"
        );
        // Positive controls. The two facts the rule is asked about are really
        // maintained in the lifted value, and the call really does guard the
        // retraction -- otherwise the pin above would be a call whose answer
        // is discarded.
        for (needle, why) in [
            (
                concat!("self.stage.reached(LockReach::", "WorkerStarted);"),
                "nothing ever records that a worker started, so the rule is asked about a flag \
                 that is always `false` and the retraction never fires",
            ),
            (
                concat!("self.stage.reached(LockReach::", "StepReported);"),
                "nothing ever records that a step arrived, so the rule is asked about a flag \
                 that is always `false` and a genuine teardown gets retracted",
            ),
            (
                concat!("LockProgress::", "TeardownNeverRan)"),
                "control: the step the retraction reports is not in the lifted value at all, \
                 so the call pinned above guards nothing",
            ),
        ] {
            assert!(value.contains(needle), "{why}: {needle:?} is not in the shared lock value");
        }
        // **Where the two flags are SET, not merely that they are set.** A
        // correct rule fed a flag written in the wrong arm is this file's
        // recurring defect one level down: `teardown_reported = true;` hoisted
        // into the lock catch makes the retraction unreachable, and
        // `worker_started = true;` moved outside the spawn makes it claim a
        // worker that the spent-`FnOnce` path never started -- and both leave
        // the rule, the table and the call above completely untouched.
        assert_eq!(
            regions.matches(concat!("stage.reached(LockReach::", "WorkerStarted);")).count(),
            1,
            "`worker_started` is set somewhere other than exactly once: {regions}"
        );
        let catch = catch_body();
        let spawn = catch
            .find(concat!("std::thread::", "spawn(move || {"))
            .expect("the spawn is pinned by the_lock_arm_starts_the_teardown_on_a_thread");
        let started =
            catch.find(concat!("stage.reached(LockReach::", "WorkerStarted);")).expect("counted above");
        let claim = catch
            .find(concat!("LockProgress::", "TeardownStarted"))
            .expect("pinned by the_hosts_two_relocked_writes_both_go_through_the_rule");
        assert!(
            spawn < started && started < claim,
            "`worker_started` is not set between the spawn and the `TeardownStarted` claim, so \
             it no longer means what the rule is told it means -- set before the spawn it is \
             `true` on the second lock of one session, whose `FnOnce` teardown is spent and \
             which starts no worker at all"
        );
        // Both of the teardown's steps set `teardown_reported`, and each does
        // it inside its own arm. The two arms are pinned by
        // `the_host_answers_both_teardown_steps`.
        let drain = drain_body();
        assert_eq!(
            regions.matches(concat!("stage.reached(LockReach::", "StepReported);")).count(),
            2,
            "`teardown_reported` is not set exactly twice -- once per teardown step. A \
             MISSING one is a worker whose reported step is forgotten, so a session that \
             really was torn down gets a second teardown from `main`; an EXTRA one, or one \
             hoisted out of these arms, makes the retraction unreachable and restores the \
             v0.5.0 defect: {regions}"
        );
        for step in [
            concat!("Ok(TeardownStep::", "NeedsSignIn) =>"),
            concat!("Ok(TeardownStep::", "Finished) =>"),
        ] {
            let arm = drain
                .find(step)
                .unwrap_or_else(|| panic!("control: {step:?} is not in the drain: {drain}"));
            let next = drain[arm..]
                .find(concat!("self.stage.reached(LockReach::", "StepReported);"))
                .unwrap_or_else(|| panic!("no `teardown_reported` write follows {step:?}: {drain}"));
            assert!(
                next < 400,
                "the `teardown_reported` write nearest to {step:?} is {next} bytes below it, so \
                 it is not this arm's own write -- one of the two steps no longer records that \
                 the worker reported anything"
            );
            // **REACHABILITY, not distance.** The byte budget above only
            // says the write is NEAR its arm; it says nothing about whether
            // the arm ever executes it. Wrapping the write in
            // `if closing.decided() { ... }` -- inside an arm that is
            // already under `if !closing.decided()`, so the write is dead --
            // costs about 60 bytes against a 400-byte budget and left the
            // whole suite green: count still 2, both writes still near their
            // arms, rule and table and call-site pin all untouched, and a
            // worker that reports `NeedsSignIn` and then dies has its
            // teardown RETRACTED, so `main` tears down a session already
            // dismantled. That is the "MISSING one" case the count's own
            // message names, reached without moving the count.
            //
            // So the write is pinned as the arm's FIRST STATEMENT: between
            // the arm's marker and the write there may be the arm's own
            // opening brace and nothing else. Comments are already stripped
            // by `code`, so this is a statement about code. Any wrapper --
            // `if`, `match`, a nested block, a closure -- puts a second
            // token in that gap and fails here, whatever its size. The
            // distance assertion above is KEPT rather than replaced: it is
            // what kills a write hoisted OUT of its arm, which adjacency
            // alone would not distinguish from a correct arm whose own write
            // moved.
            let between = drain[arm + step.len()..arm + next].trim();
            assert_eq!(
                between, "{",
                "the `teardown_reported` write for {step:?} is not that arm's first \
                 statement -- {between:?} stands between the arm and the write, so the \
                 write is nested inside something that may not run. A write the arm does \
                 not reach leaves `teardown_reported` false for a step that WAS reported, \
                 and the retraction then un-reports a teardown that really happened: \
                 `main` runs a second teardown of a session already torn down"
            );
        }

        // The call and the write it guards are adjacent -- the retraction is
        // not a call whose answer is computed and then thrown away.
        let at = retract
            .find(concat!(
                "retracts_the_teardown(why, self.stage.worker_started(), ",
                "self.stage.teardown_reported())"
            ))
            .expect("counted just above");
        let write = retract
            .find(concat!("session_torn_down(was, LockProgress::", "TeardownNeverRan)"))
            .unwrap_or_else(|| {
                panic!("the retraction's write of `relocked` is not in this method: {retract}")
            });
        assert!(
            write > at && write - at < 1_200,
            "the retraction's write is not inside the block the rule guards, so the rule's \
             answer is computed and discarded -- a correct condition reaching nothing"
        );
    }

    /// **The lock actually starts the teardown**, on a thread.
    ///
    /// The v0.5.0 defect in its new home: a lock that reaches the spinner and
    /// never tears anything down leaves `bw serve` holding a live session with
    /// the vault "locked" on screen. Run on the frame thread instead, it
    /// freezes the window on the frame that is meant to start showing the
    /// spinner.
    ///
    /// Measured over the lifted catch, with a control that no host spawns a
    /// teardown of its own beside it -- which is the second copy this lift
    /// exists to make impossible.
    #[test]
    fn the_lock_arm_starts_the_teardown_on_a_thread() {
        let catch = catch_body();
        assert!(
            catch.contains(concat!("std::thread::", "spawn(move || {")),
            "the lock does not start its teardown on a worker thread: either nothing is torn \
             down at all -- the vault says locked and `bw serve` still holds the session -- or \
             it runs on the frame thread and freezes the spinner it is meant to be showing: \
             {catch}"
        );
        assert!(
            catch.contains(concat!("teardown(&step_tx, ", "token_rx);")),
            "the spawned thread does not run the caller's teardown: {catch}"
        );
        assert!(
            catch.contains(concat!("handles.", "finish()")),
            "the vault session that just locked is not ended through `finish`, so its geometry \
             is never written and a visit to the gear earlier in the same session is lost: \
             {catch}"
        );
        let production = code(production());
        assert_eq!(
            production.matches(concat!("teardown(&step_tx, ", "token_rx);")).count(),
            1,
            "the caller's teardown is run from more than one place in this file, which is the \
             second copy of the lock's touch points that the shared value exists to prevent: \
             {production}"
        );
        let closure = closure();
        assert!(
            !closure.contains(concat!("std::thread::", "spawn(move || {")),
            "the vault host starts a thread of its own beside the shared catch: {closure}"
        );
    }

    /// **The working stage is this module's working stage, not a second one.**
    ///
    /// A host that re-implemented the refusal, the watchdog or the closing flag
    /// would be a second copy of the most heavily guarded sequence in this
    /// crate -- which is the move the recorded design rejects by name.
    ///
    /// These five needles did NOT move: the stage machinery is the host's and
    /// stays there. What moved is what the stage's drain does, which is the
    /// guard below.
    #[test]
    fn the_vault_host_reuses_the_one_working_stage_rather_than_writing_a_second() {
        let closure = closure();
        for (needle, why) in [
            (
                concat!("refuse_close_while_", "working(ui.ctx(), closing)"),
                "the vault host's spinner refuses no close it did not draw the affordance for, \
                 so an Alt+F4 mid-teardown leaves a half-stopped backend",
            ),
            (
                concat!("poll_", "working(err, elapsed)"),
                "the vault host's spinner has no watchdog: a teardown worker that panics or \
                 hangs leaves a spinner that spins forever, refusing every close",
            ),
            (
                concat!("give_up_", "working(ui.ctx(), &mut closing, why, elapsed)"),
                "the vault host does not end its own stage the way the startup host does",
            ),
            (
                concat!("Closing::", "not_yet()"),
                "the vault host's working stage starts on something other than `not_yet`, and \
                 started on `decided` it refuses nothing and drains nothing",
            ),
            (
                concat!("CloseControl::", "Disabled"),
                "the vault host's spinner draws a live ✕ over a stage that refuses every close",
            ),
        ] {
            assert!(closure.contains(needle), "{why}: {needle:?} is not in the vault host");
        }
        // Positive control: the slice really is the vault host and not the
        // whole production half, whose startup host contains all of the above
        // too.
        assert!(
            !closure.contains(concat!("pub fn ", "advance(")),
            "control: the sliced region reaches back above the vault host"
        );
        assert!(
            closure.contains(concat!("lock.answer_the_", "teardown(&mut vault_fn)")),
            "control: the sliced region is not the host that drains the teardown's steps"
        );
    }

    /// **Both of the teardown's two steps are handled**, and they are handled
    /// differently. Collapsed to one, either the card is never shown (the
    /// spinner waits out the deadline for a password nobody is asked for) or
    /// the vault is never rebuilt (the window closes and `main` reopens it --
    /// the blink, one step later).
    ///
    /// The two arms are the lifted drain's; the transition they produce is the
    /// host's, because the state machine belongs to the window and not to the
    /// lock. Both halves are pinned, and each carries the control that the
    /// other region does not hold its needle.
    #[test]
    fn the_host_answers_both_teardown_steps() {
        let drain = drain_body();
        for (needle, why) in [
            (
                concat!("Ok(TeardownStep::", "NeedsSignIn) =>"),
                "the card is never shown when the teardown asks for a password",
            ),
            (
                concat!("Ok(TeardownStep::", "Finished) =>"),
                "nothing notices the teardown finished, so the vault is never rebuilt",
            ),
            (
                concat!("Event::", "TeardownDone"),
                "the drain does not produce the `TeardownDone` transition",
            ),
            (
                concat!("Event::", "WorkReady"),
                "a rebuilt vault does not produce the transition that shows it",
            ),
            (
                concat!("Event::", "WorkFailed"),
                "a failed rebuild does not produce the transition that closes the window",
            ),
        ] {
            assert!(drain.contains(needle), "{why}: {needle:?} is not in the lifted drain");
        }
        let closure = closure();
        assert_eq!(
            closure.matches(concat!("lock.answer_the_", "teardown(&mut vault_fn)")).count(),
            1,
            "the vault host does not drain the teardown's steps through the shared value, \
             exactly once, handing it this host's vault frame slot. A MISSING call is a \
             perfectly lifted drain that nothing runs: the spinner waits out the deadline for \
             a step that has already arrived: {closure}"
        );
        for (needle, why) in [
            (
                concat!("advance(stage, ", "event)"),
                "the host does not feed the drain's answer to the transition table, so a \
                 finished teardown moves the window nowhere",
            ),
            (
                concat!("Event::", "Locked"),
                "the host does not take the `Locked` transition, so the lock moves nothing",
            ),
        ] {
            assert!(closure.contains(needle), "{why}: {needle:?} is not in the vault host");
        }
        // The kinds stay apart, in BOTH regions: the drain hands its `Err`
        // straight on and the host gives it to the watchdog whole.
        for (region, what) in [(&drain, "the lifted drain"), (&closure, "the vault host")] {
            assert!(
                !region.contains(concat!("Err(", "_) =>")),
                "{what} treats every channel error alike, so a dead teardown worker is polled \
                 as a busy one -- a spinner that refuses every close, forever: {region}"
            );
        }
    }

    /// **The tail MERGES the two sessions' results; it does not overwrite one
    /// with the other.**
    ///
    /// The unit tests above hold `carry_settings_forward` to the rule. This is
    /// the other half: a rule nothing calls is a rule that governs nothing,
    /// and the shape it replaced was
    /// `*result.borrow_mut() = Some(handles.finish());` -- an unconditional
    /// overwrite sitting directly under a comment explaining why the lock's
    /// own result had been preserved.
    ///
    /// The merge is `finish_the_locked_session`, shared for the same reason
    /// the catch is: the startup host ends the same two sessions.
    #[test]
    fn the_tail_merges_the_two_sessions_rather_than_replacing_one() {
        let tail = tail_body();
        assert!(
            tail.contains(concat!(
                "carry_settings_",
                "forward(result.borrow_mut().take(), rebuilt)"
            )),
            "the shared tail does not merge the pre-lock result into the rebuilt one, so a \
             visit to the gear made before a lock is discarded by the session that replaced \
             it -- and `main`, the only writer of `settings.json`, never hears about it: \
             {tail}"
        );
        assert!(
            tail.contains(concat!("vault_handles.borrow().as_ref().map(|handles| handles.", "finish())")),
            "the shared tail does not end the surviving vault session through `finish`, so \
             whichever session is up when the window closes never writes its geometry: {tail}"
        );
        let closure = closure();
        assert_eq!(
            closure
                .matches(concat!("finish_the_locked_", "session(&result, &vault_handles)"))
                .count(),
            1,
            "the vault host does not end its session through the shared tail, exactly once, \
             over its own two cells. A MISSING call leaves a perfectly lifted merge that \
             nothing runs: {closure}"
        );
        // The overwrite shape, banned over the whole production half -- it is
        // what either region would grow back.
        let production = code(production());
        assert!(
            !production.contains(concat!("*result.borrow_mut() = Some(handles.", "finish());")),
            "the tail is back to overwriting the lock's own result with the rebuilt frame's, \
             whose `edited_settings` cell is always fresh: {production}"
        );
        // Positive controls: the host really does contain the tail it calls
        // the merge from, and the lock catch's own preserving write -- the one
        // the merge consumes -- is still there. Without the second, the merge
        // would be reading a cell nothing ever fills.
        assert!(
            closure.contains(concat!("VaultSessionOutcome { result, ", "stages, relocked }")),
            "control: the sliced region stops before the tail it is a claim about: {closure}"
        );
        assert!(
            catch_body()
                .contains(concat!("*self.result.borrow_mut() = Some(handles.", "finish());")),
            "control: the lock catch no longer records the ending session at all, so the merge \
             above has nothing to merge"
        );
        assert!(
            !closure.contains(concat!("carry_settings_", "forward(")),
            "the vault host merges by hand beside the shared tail: {closure}"
        );
    }

    /// **The rebuilt vault is built with the preference edit the pre-lock
    /// session produced.**
    ///
    /// The estate the worker reads `auto_lock` out of is the PRE-EDIT one --
    /// `main` is the only writer of `settings.json` and it does not run until
    /// this window is gone. Handed nothing, the rebuilt window silently
    /// reverts to the old auto-lock policy, which undoes "the open window
    /// honours an auto-lock change at once" across a lock.
    #[test]
    fn the_rebuild_is_handed_the_gear_visit_that_preceded_the_lock() {
        let drain = drain_body();
        assert!(
            drain.contains(concat!("build(", "edited_before_lock)")),
            "the rebuilt vault is built without the preference edit made before the lock, so a \
             window that changed its auto-lock policy and then locked comes back running the \
             OLD policy: {drain}"
        );
        assert!(
            drain.contains(concat!("before.edited_settings.", "clone()")),
            "the value handed to the rebuild is not the pre-lock session's gear visit: {drain}"
        );
        // The cell it is read out of is the one the catch wrote, and it is the
        // SHARED one -- read from a cell of the drain's own the value would
        // always be `None` and this guard would still pass.
        assert!(
            drain.contains(concat!("self.result.borrow().as_ref()", ".and_then")),
            "the gear visit is read from something other than the lock's own result cell, so \
             the rebuild is handed whatever that other cell happens to hold: {drain}"
        );
    }

    /// **Each lifted piece has ONE definition and ONE caller, and the caller
    /// is named.**
    ///
    /// `the_lock_arm_keeps_the_window_instead_of_letting_it_close` and the
    /// three guards beside it each pin their own call site; this is the same
    /// property stated once, over every entry point at once, and it is the one
    /// that bites when a piece grows a SECOND caller. A second caller is not a
    /// second copy, so nothing that counts copies can see it -- and a second
    /// caller of the catch is two teardown workers against one estate, which
    /// is the multiple-owner shape the estate exists to remove.
    ///
    /// **This guard is what forces step 5 through a test edit.** When the
    /// startup host wires the lock in, every count here goes to three, and the
    /// honest edit is to name the second call site as well -- not to raise a
    /// number. That is the shape finding C prescribes and the shape step 1's
    /// `the_lifted_teardown_pieces_have_one_definition_and_one_caller_each`
    /// already uses in `main.rs`.
    #[test]
    fn the_lifted_lock_pieces_have_one_definition_and_one_caller_each() {
        let production = code(production());
        let value = lock_value();
        let closure = closure();
        let startup = startup_host();
        for (define, call) in [
            (concat!("fn ", "new("), concat!("InWindow", "Lock::new(")),
            (concat!("fn catch_the_", "lock("), concat!("lock.catch_the_", "lock(")),
            (concat!("fn hand_over_the_", "token("), concat!("lock.hand_over_the_", "token(")),
            (concat!("fn answer_the_", "teardown("), concat!("lock.answer_the_", "teardown(")),
            (
                concat!("fn retract_if_the_teardown_never_", "ran("),
                concat!("lock.retract_if_the_teardown_never_", "ran("),
            ),
            (
                concat!("fn finish_the_locked_", "session("),
                concat!("finish_the_locked_", "session(&result"),
            ),
        ] {
            assert_eq!(
                value.matches(define).count(),
                1,
                "{define:?} is not defined exactly once in the shared lock value -- a second \
                 definition is the copy this lift exists to prevent, and none at all is a \
                 touch point that has gone back inside a host: {value}"
            );
            // **TWO callers now, and both are NAMED rather than counted.**
            // Step 5 wired the startup host into the same value, so the
            // production count went from one to two -- and a raised number
            // is precisely the edit this guard's own doc forbids: it would
            // be satisfied by two calls from ONE host, which is two
            // teardown workers against one estate. What is pinned instead
            // is one call from each host, which no arrangement of two
            // calls in one place can satisfy.
            assert_eq!(
                production.matches(call).count(),
                2,
                "{call:?} is called from other than the two hosts. A SECOND caller inside \
                 ONE host is not a second copy, so nothing that counts copies can see it \
                 -- and a second caller of the catch is two teardown workers against one \
                 session, which is the multiple-owner shape the estate exists to remove: \
                 {production}"
            );
            assert_eq!(
                closure.matches(call).count(),
                1,
                "{call:?} is not called exactly once from the vault host, so one of the \
                 two calls counted above is somewhere else: {closure}"
            );
            assert_eq!(
                startup.matches(call).count(),
                1,
                "{call:?} is not called exactly once from the STARTUP host. Zero is the \
                 reported bug restored: the startup window closes on a lock and `main` \
                 opens a sign-in window of its own, which is \"still showing separate \
                 screen after login\" verbatim: {startup}"
            );
        }
    }

    /// **THE SECOND LOCK OF ONE SESSION, as a source guard over the startup
    /// host** -- the arm that must NOT be taken into the working stage.
    ///
    /// A second lock finds the `FnOnce` teardown spent, so no worker starts.
    /// Sent down the ordinary arm it clears the token, switches the drain to
    /// a channel that is `Disconnected` from its first poll, and closes the
    /// window with no token -- which is `main`'s "closed without a session"
    /// branch and a bare `std::process::exit(1)` with no dialog. The user
    /// presses Lock, signs back in, presses Lock, and the app vanishes.
    ///
    /// **The `if ` and the `{` are part of every needle**, for the reason the
    /// guard above records: `if false && lock.the_teardown_was_already_spent()`
    /// leaves the call in the text and short-circuits it away, and it was
    /// MEASURED green across the whole suite before this test existed. A
    /// guard that merely finds the mention is a guard about a call the code
    /// contains rather than one it reaches.
    #[test]
    fn the_startup_hosts_second_lock_never_enters_the_working_stage() {
        let startup = startup_host();
        const ASK: &str = concat!("if lock.the_teardown_was_already_", "spent() {");
        assert_eq!(
            startup.matches(ASK).count(),
            1,
            "the startup host does not ask, exactly once and as the condition itself, \
             whether the lock it just caught found its teardown already spent. Without \
             that question a second lock takes the ordinary arm, waits out a channel \
             nothing is sending on, and ends in `main`'s no-dialog `exit(1)`: {startup}"
        );
        // Positive control on the needle: it really does fail to match the
        // short-circuited spelling, so the assertion above is about
        // reachability and not about mention.
        assert!(
            !concat!("if false && lock.the_teardown_was_already_", "spent() {").contains(ASK),
            "control: the needle matches a short-circuited call, so it could never tell \
             a live question from a dead one"
        );

        let at = startup.find(ASK).expect("counted just above");
        let rest = &startup[at..];
        let end = rest
            .find(concat!("} else", " {"))
            .expect("the spent-teardown branch has no other arm, so nothing locks normally");
        let spent = &rest[..end];
        for (needle, why) in [
            (
                concat!("*spent_for_closure.borrow_mut() = ", "true;"),
                "nothing records that this lock tore nothing down, so `main` cannot tell \
                 it from a closed sign-in card and takes the silent `exit(1)` again",
            ),
            (
                concat!("close_this_", "window(ui.ctx(), &mut closing);"),
                "the branch records the second lock and then leaves the window open on a \
                 vault stage whose frame it has already torn down -- a blank window the \
                 user cannot lock and cannot leave",
            ),
        ] {
            assert!(spent.contains(needle), "{why}: {spent}");
        }
        for (banned, why) in [
            (
                concat!("working_on = WorkingOn::", "TheLocksTeardown;"),
                "the second lock switches the drain to the teardown channel after all, \
                 so the stage waits out a channel nothing will ever send on",
            ),
            (
                concat!("advance(stage, Event::", "Locked)"),
                "the second lock takes the transition into the working stage, which is \
                 the whole of the defect",
            ),
            (
                concat!("*tore_down_for_closure.borrow_mut() = ", "true;"),
                "the second lock claims it tore the session down when it tore nothing \
                 down, so `main` skips the match-engine rebuild it is owed",
            ),
        ] {
            assert!(!spent.contains(banned), "{why}: {spent}");
        }
        // And the ordinary arm really is the OTHER one, so the three bans
        // above cannot be passing because the whole lock arm went away.
        let ordinary = &rest[end..];
        assert!(
            ordinary.contains(concat!("working_on = WorkingOn::", "TheLocksTeardown;")),
            "control: the else arm no longer enters the working stage either, so a lock \
             that DOES tear down never reaches its own spinner: {ordinary}"
        );

        // **And the flag has to leave the window.** Recorded in a cell no
        // reader ever sees is the same as not recorded at all.
        assert!(
            startup.contains(concat!(
                "let locked_without_a_teardown = *locked_without_a_teardown.",
                "borrow();"
            )),
            "the second-lock flag is never read back out of its cell, so whatever the \
             arm wrote dies with the window and `main` sees only a missing token: \
             {startup}"
        );
        assert!(
            startup.contains(concat!("locked_without_a_teardown,", "")),
            "the flag is read and then not carried in `StartupOutcome`: {startup}"
        );
    }

    /// **THE REPORTED BUG, as a source guard over the startup host.**
    ///
    /// The user's sentence is "still showing separate screen after login":
    /// launch, sign in, press Lock, and the window closes while a separate
    /// sign-in window appears. A tray-opened vault already keeps its
    /// window; the startup one did not, because nothing in it caught the
    /// close the vault frame asks for on all three lock routes.
    ///
    /// The guard above pins that the startup host CALLS the shared catch.
    /// This one pins the five things the arm has to do around that call,
    /// each of which is silent on its own: an arm that catches the lock but
    /// never switches the drain sits out `WORKING_DEADLINE` behind a
    /// ghosted close button; one that never clears the token carries the
    /// dead session's token into the tray; one that never records the
    /// teardown lets `main` replay a pre-window snapshot over the engine
    /// the teardown just armed; one that keeps the first card's frame shows
    /// a spent card; one that never changes the message tells the user it
    /// is setting their vault up while it is locking it.
    #[test]
    fn the_startup_host_catches_its_own_lock_rather_than_letting_the_window_close() {
        let startup = startup_host();
        for (needle, why) in [
            (
                concat!("lock.catch_the_", "lock(ui.ctx(), &mut vault_fn)"),
                "the startup window does not catch its own lock at all, so the vault \
                 frame's own close is honoured, the window goes, and `main` opens a \
                 separate sign-in window -- the reported bug, verbatim",
            ),
            (
                concat!("working_on = WorkingOn::", "TheLocksTeardown;"),
                "the working stage is never told which channel it is draining, so after \
                 a lock it polls the spent `work_rx` and waits out the whole \
                 `WORKING_DEADLINE` behind a close button that refuses every click",
            ),
            (
                concat!("*token_for_closure.borrow_mut() = ", "None;"),
                "the window goes on reporting the FIRST sign-in's token after a lock \
                 threw that session away, so `main`'s \"closed without a session\" check \
                 never fires and a dead token is carried into the tray",
            ),
            (
                concat!("*tore_down_for_closure.borrow_mut() = ", "true;"),
                "nothing records that the session was torn down, so `main` replays its \
                 pre-window match-engine snapshot over whatever the teardown left -- and \
                 on a declined sign-in that re-arms autofill against a vault the user \
                 just locked",
            ),
            (
                concat!("working_message = ", "lock_message();"),
                "the spinner goes on saying it is setting the vault up while it is \
                 locking it, which is the message half of the same report",
            ),
        ] {
            assert!(startup.contains(needle), "{why}: {needle:?} is not in the startup host");
        }
        // The mode local is written in exactly ONE place. A second write
        // is a stage that can be told it is draining the other channel
        // from somewhere that is not the lock.
        // The SEED is not an assignment for this purpose -- it is the
        // declaration -- so it is subtracted rather than matched around,
        // the same difference-of-two-counts idiom `main.rs` uses to tell a
        // `SessionEstate` construction from a destructure.
        let all = startup.matches(concat!("working_on", " = ")).count();
        let seeds = startup.matches(concat!("let mut working_on", " = ")).count();
        assert_eq!(seeds, 1, "the mode local is declared other than once: {startup}");
        assert_eq!(
            all - seeds,
            1,
            "the working stage's mode is assigned {} time(s) below its declaration \
             rather than exactly once. Which channel the stage drains then stops being \
             a fact about whether a lock happened: {startup}",
            all - seeds
        );
        // And the FIRST card is told from the SECOND by the `FnOnce`
        // itself, not by a flag that can disagree with it.
        assert!(
            startup.contains(concat!("match prepare.", "take() {")),
            "the startup host no longer discriminates its two sign-in cards by whether \
             `prepare` has already been spent. Any other discriminator is a second piece \
             of state that can disagree with the one that decides whether the worker \
             actually starts: {startup}"
        );
        assert!(
            startup.contains(concat!("None => lock.hand_over_the_", "token(produced),")),
            "the post-lock card's password is not handed to the teardown worker, which \
             is blocked waiting for one: the spinner then waits out the deadline for a \
             password the user has already typed: {startup}"
        );
    }

    /// **The stage is ADVANCED, never assigned.**
    ///
    /// The type does the work: [`LockReach`] lives behind a private field in
    /// a child module, so `self.stage = false` is a type error and
    /// `self.stage.0 = ..` is a privacy error. Exactly one wrong write still
    /// compiles -- re-seeding the field with a fresh stage -- and it has to
    /// name `LockStage::fresh` out loud. This is the whole remaining surface,
    /// and it is banned as a CLASS rather than pinned to a position: the two
    /// positional pins on these flags each caught the shape they were given
    /// and left the class open.
    #[test]
    fn the_lock_reach_is_not_assignable_only_advanceable() {
        let regions = where_a_lock_decision_could_live();
        assert_eq!(
            regions.matches(concat!("LockStage::", "fresh()")).count(),
            1,
            "the lock stage is seeded somewhere other than exactly once. A SECOND seed is a \
             lock talked back to `Nothing` after it started a worker or answered a step, \
             which is the `= false` write this file has had three reviews about, in the one \
             spelling the type system still allows: {regions}"
        );
        let seed = lifted(concat!("fn ", "new("), concat!("fn catch_the_", "lock("));
        assert!(
            seed.contains(concat!("stage: LockStage::", "fresh()")),
            "the one seed is not the constructor own, so the stage is re-seeded somewhere a \
             lock is already under way: {seed}"
        );
        for (region, name) in [
            (catch_body(), "the lock catch"),
            (drain_body(), "the teardown drain"),
            (retract_body(), "the retraction"),
            (closure(), "the vault host"),
        ] {
            // `.stage =` and not `stage =`: both hosts keep a LOCAL called
            // `stage` for the state machine, which is a different thing
            // entirely and is assigned every frame.
            for banned in [concat!("LockStage::", "fresh"), concat!(".stage", " =")] {
                assert!(
                    !region.contains(banned),
                    "{name} contains {banned:?}: the stage is being written rather than \
                     advanced, which is how a worker that started reads as one that did not \
                     -- the retraction never fires and the vault says locked with `bw serve` \
                     still holding the session: {region}"
                );
            }
            assert!(
                !region.contains(concat!("LockReach::", "Nothing")),
                "{name} advances the stage to `Nothing`, which is a write dressed as a step: \
                 {region}"
            );
        }
        // Positive control: the two advances the rule is fed really are in
        // the lifted value, so the bans above are not vacuous.
        for needle in [
            concat!("self.stage.reached(LockReach::", "WorkerStarted);"),
            concat!("self.stage.reached(LockReach::", "StepReported);"),
        ] {
            assert!(
                regions.contains(needle),
                "control: {needle:?} is not in the lock own code, so nothing ever records \
                 the fact the retraction is decided from"
            );
        }
    }
}

/// **The warm-launch host's own wiring**, pinned by source position for the
/// reason the other two are: `eframe::Frame` has no public constructor, so no
/// test can call the frame closure at all.
///
/// What is under test here is the half of this feature that is a DECISION
/// rather than a transition -- the transitions are `advance`'s and are already
/// asserted directly. The decisions are: which window it opens (the vault's,
/// so nothing moves when the spinner is replaced), whether it can be left (yes,
/// unlike the other two hosts), and what it does when there is no vault to show
/// (close, so `main`'s recovery is still the thing that runs).
#[cfg(test)]
mod warm_launch_host_tests {
    use super::startup_window_tests::{code, production};
    use super::*;

    /// The warm-launch host from its head to the head of the RECOVERY host,
    /// comments stripped.
    ///
    /// **Bounded forward at the fourth host**, which is what it stopped being
    /// unbounded for: `run_recovery` sits below this one, draws a body of its
    /// own and closes its own window, so an unbounded slice would let this
    /// file's negative guards fail on code they are not about and its positive
    /// ones be satisfied by it.
    fn host() -> String {
        let production = code(production());
        let at = production
            .find(concat!("pub fn run_from_", "working<P, W, V>("))
            .expect(
                "the warm-launch host is gone entirely -- the launch that already has a \
                 session is back to a separate spinner window, which is the report",
            );
        let rest = &production[at..];
        let host = match rest.find(concat!("pub fn run_", "recovery<T, F>(")) {
            Some(end) => rest[..end].to_string(),
            None => rest.to_string(),
        };
        assert!(
            host.len() > 2_000,
            "the warm-launch host sliced down to {} bytes, which is not the whole of it -- \
             every guard below would then be a statement about a region that stops short of \
             the code it names",
            host.len()
        );
        host
    }

    /// **The window it opens is the VAULT's, not a spinner-sized one of its
    /// own.**
    ///
    /// This is the whole of "no flash, no jump, no re-centre": the OS window is
    /// created once, at `vault_window::initial_placement`'s size and position,
    /// and the swap from spinner to item list changes only what is painted
    /// inside it. A host that built its own `ViewportBuilder` -- at
    /// `loading_ui`'s own window size, say, which is what the window it
    /// replaces was -- would be back to a window that has to grow and re-centre
    /// when the vault arrives, which is what the user sees as two windows
    /// however many there really are.
    #[test]
    fn the_warm_launch_window_opens_at_the_vault_windows_own_geometry() {
        let host = host();
        assert!(
            host.contains(concat!("the_vault_windows_", "viewport()")),
            "the warm-launch host no longer opens at the vault window's geometry, so the \
             window jumps or re-centres when the spinner is replaced by the item list: {host}"
        );
        assert!(
            !host.contains(concat!("Viewport", "Builder::default()")),
            "the warm-launch host builds a viewport of its own, so the window it opens is no \
             longer provably the one the vault would have opened: {host}"
        );
        // The shared builder really is shared, rather than a function only this
        // host calls -- which is what makes "the same geometry" a fact about
        // both windows and not a coincidence between two copies.
        assert_eq!(
            code(production()).matches(concat!("the_vault_windows_", "viewport()")).count(),
            4,
            "the vault window's viewport is not built in one place and used by every host \
             that opens a window the vault arrives in -- one definition, three calls. The \
             third call is `run_recovery`'s, and it is the whole of design turn 7's \
             requirement that the recovery use the vault's frame rather than a dialog of \
             its own"
        );
    }

    /// **A stuck startup can be abandoned, and that is deliberate.**
    ///
    /// `run`'s working stage is `CloseControl::Disabled` and refuses Alt+F4 as
    /// well, because closing it throws away a sign-in the user has just typed
    /// and strands the `bw serve` its own worker started. Neither is true here:
    /// the session came off disk and `main` owns the backend. The window this
    /// host replaces could always be closed, and merging it into a window that
    /// could not would be a spinner with no close control, no tray -- the tray
    /// is built after this returns -- and no way out but Task Manager for up to
    /// `WORKING_DEADLINE`. Two windows would be better than that.
    #[test]
    fn the_warm_launch_spinner_can_be_closed() {
        let host = host();
        assert!(
            host.contains(concat!("CloseControl::", "Active")),
            "the warm-launch spinner's close control is no longer live, so a startup that \
             wedges leaves a spinner with nothing to close it, no tray, and no way out but \
             Task Manager: {host}"
        );
        assert!(
            !host.contains(concat!("CloseControl::", "Disabled")),
            "the warm-launch spinner ghosts its own close control, which is the other host's \
             answer to a close that would strand something -- nothing here is owed that: \
             {host}"
        );
        assert!(
            !host.contains(concat!("refuse_close_while_", "working(")),
            "the warm-launch host refuses closes that do not go through the chrome, so Alt+F4 \
             is swallowed too and the escape hatch above is only half there: {host}"
        );
        // And a close is REPORTED, not silently indistinguishable from a
        // failure: the caller answers the two differently -- a quiet retry for
        // one, kill-and-reauthenticate for the other.
        assert_eq!(
            host.matches(concat!("abandoned_for_closure.borrow_", "mut() = true")).count(),
            2,
            "the two ways out of this stage -- the chrome's close control and Alt+F4 -- are \
             not both reported as an abandonment, so one of them reaches `main` looking like \
             a broken backend and costs the user their master password: {host}"
        );
    }

    /// **No vault to show closes the window, and the recovery is `main`'s.**
    ///
    /// The failure has to be reachable from this stage at all -- that is the
    /// half a transition table cannot answer -- and what it must NOT do is stay
    /// on the spinner. `main`'s recovery kills `bw serve`, sends the user back
    /// through the master password and starts over; it opens windows of its own
    /// and cannot run inside a frame closure, so the window has to end first.
    #[test]
    fn the_warm_launch_host_ends_the_stage_when_there_is_no_vault() {
        let host = host();
        assert!(
            host.contains(concat!("give_up_", "working(")),
            "the warm-launch host has no watchdog, so a worker that dies or never answers \
             leaves the spinner up until the process is killed: {host}"
        );
        assert!(
            host.contains(concat!("close_this_", "window(")),
            "the warm-launch host never closes its own window, so nothing hands control back \
             to the startup recovery: {host}"
        );
        assert!(
            host.contains(concat!("Event::Work", "Failed")),
            "the warm-launch host never reaches the failed event, so a `build_vault` that \
             answers `None` shows an empty vault stage instead: {host}"
        );
        // The event really does leave the window, rather than being a value
        // nothing acts on. Asserted through `advance` -- the one table -- so
        // this is the same edge `run`'s working stage takes.
        assert_eq!(
            advance(Stage::Working, Event::WorkFailed),
            Next::Close,
            "the failed event no longer leaves the working stage, so both hosts sit on a \
             spinner after the work has already failed"
        );
    }

    /// **Both stages are actually drawn**, which is the claim a transition
    /// table cannot make: this crate has shipped a correct machine whose vault
    /// stage painted nothing more than once.
    #[test]
    fn the_warm_launch_host_draws_both_of_its_stages() {
        let host = host();
        assert!(
            host.contains(concat!("draw_working_", "body(")),
            "the warm-launch host's working stage draws no spinner, so the eight seconds the \
             report is about are an empty window: {host}"
        );
        assert!(
            host.contains(concat!("vault_fn", "(ui)")),
            "the warm-launch host's vault stage never calls the vault frame, so the window \
             the spinner hands over to is blank: {host}"
        );
        assert!(
            host.contains(concat!("handles.", "finish()")),
            "the warm-launch vault session does not end through `finish`, so its geometry is \
             never written and everything it reported -- a lock, a switch, a gear visit -- is \
             dropped: {host}"
        );
    }
}

/// **The recovery host, held by source position** -- design turn 7.
///
/// `run_recovery` blocks on a real winit event loop and opens a real OS
/// window, so nothing here can call it. What CAN be held is every property the
/// design makes load-bearing and a transition table cannot state: that the
/// window it opens is the vault's, that its close control is live, that Retry
/// runs a real probe rather than a redraw, and that the bound on those probes
/// exists. The same discipline, and the same needles-split-with-`concat!`
/// discipline, as the three host test modules above.
#[cfg(test)]
mod recovery_host_tests {
    use super::startup_window_tests::{code, production};
    use super::*;

    /// The recovery host from its head to the end of production code,
    /// comments stripped -- and it IS the end of production: this host is the
    /// last item in the file.
    fn host() -> String {
        let production = code(production());
        // `<T, F, L>` and not `<T, F>` since design 7's offline affordances:
        // `L` is the per-frame local-copy question. The needle carries all
        // three deliberately -- a host that lost `L` would be a host drawing
        // both bodies from one answer captured before the window opened,
        // which is the stale claim `run_recovery`'s own doc refuses.
        let at = production
            .find(concat!("pub fn run_", "recovery<T, F, L>("))
            .expect(
                "the recovery host is gone entirely, or no longer asks about the local copy \
                 -- either the recovery is back to `loading_ui::show_while`'s own 360x220 \
                 window, which is the owner's report, or design 7b's `Continue offline` has \
                 lost the answer it is drawn from",
            );
        let host = production[at..].to_string();
        assert!(
            host.len() > 2_000,
            "the recovery host sliced down to {} bytes, which is not the whole of it -- every \
             guard below would then be a statement about a region that stops short of the \
             code it names",
            host.len()
        );
        host
    }

    /// **The window it opens is the VAULT's**, which is design turn 7's whole
    /// governing line: "same frame, same 1240 x 700 as the vault window, so
    /// nothing jumps when the list arrives -- only the body changes".
    ///
    /// The recovery is entered from a launch window that has just closed at
    /// that geometry, so a host that built a viewport of its own would put the
    /// user back where they started: a differently sized box, somewhere else on
    /// screen, in the middle of a failure.
    #[test]
    fn the_recovery_window_opens_at_the_vault_windows_own_geometry() {
        let host = host();
        assert!(
            host.contains(concat!("the_vault_windows_", "viewport()")),
            "the recovery host no longer opens at the vault window's geometry, so the window \
             jumps or re-centres between the launch that failed and the recovery: {host}"
        );
        assert!(
            !host.contains(concat!("Viewport", "Builder::default()")),
            "the recovery host builds a viewport of its own, so the window it opens is no \
             longer provably the one the launch was already using: {host}"
        );
    }

    /// **Every body can be left.**
    ///
    /// This window can sit on a backend that is never coming back. `run`'s
    /// working stage may refuse a close because closing it strands a sign-in;
    /// nothing here is owed that -- `main` owns the `bw serve` -- and a failure
    /// screen with no way out is worse than a spinner with none, because there
    /// is nothing left for it to be waiting for.
    #[test]
    fn the_recovery_window_can_be_closed() {
        let host = host();
        assert!(
            host.contains(concat!("CloseControl::", "Active")),
            "the recovery window's close control is no longer live: {host}"
        );
        assert!(
            !host.contains(concat!("CloseControl::", "Disabled")),
            "the recovery window ghosts its own close control: {host}"
        );
        assert!(
            !host.contains(concat!("refuse_close_while_", "working(")),
            "the recovery host refuses closes that do not go through the chrome, so Alt+F4 is \
             swallowed too and the escape hatch is only half there: {host}"
        );
    }

    /// **It draws design 7's bodies, and the threshold it picks them by is
    /// `loading_ui`'s own applied to a real clock.**
    ///
    /// A host that compared elapsed time to a literal of its own would be a
    /// second copy of a rule the design states once; a host that picked the
    /// slow body from anything other than an `Instant` would be showing a
    /// number that is decoration.
    #[test]
    fn the_recovery_host_draws_the_designed_bodies() {
        let host = host();
        assert!(
            host.contains(concat!("draw_first_window_", "body(")),
            "the recovery host draws none of design 7's bodies, so the window it opens is \
             blank: {host}"
        );
        assert!(
            host.contains(concat!("waiting_body(attempt_started.", "elapsed(), local)")),
            "the recovery host no longer picks its body from how long THIS attempt has \
             actually been running, so `Taking longer than usual` is either always on screen \
             or never is: {host}"
        );
        // **The needle grew an argument, and that is the pin reporting a real
        // change.** There are five shortcuts now, so `availability` takes the
        // one being asked about; the footer asks about the picker chord, which
        // is the one it has always named.
        assert!(
            host.contains(concat!("hotkey::", "availability(crate::app::FillShortcut::Picker)")),
            "the recovery host no longer reads the shortcut's real status, so the footer is \
             back to asserting a hotkey nothing has registered: {host}"
        );
        // And the chord beside it is read too, rather than spelled into the
        // footnote -- the picker chord is remappable, so a window that printed
        // a constant would teach a user who had moved it a combination this
        // process does not claim.
        assert!(
            host.contains(concat!("hotkey::published_chord_", "text(")),
            "the recovery host names a chord of its own rather than the one that is actually \
             registered: {host}"
        );
    }

    /// **The local copy is asked about once per frame, and choosing it is not
    /// a failure** -- design 7b's *Open the local copy* / *Continue offline*.
    ///
    /// Three properties, all of them things a transition table cannot state
    /// and all of them ways this host has a real chance of going wrong:
    ///
    /// * The answer is read **inside** the frame closure. A `local_copy()`
    ///   hoisted above `run_the_one_window` would be one answer captured
    ///   before the window opened, so a user who dismissed the Hello prompt
    ///   and then pressed the button would be told for the rest of the window
    ///   that the copy they just opened is not there.
    /// * The press is answered **before** Retry and before the probe channel
    ///   is drained. A user who asked for the copy has stopped waiting, and a
    ///   probe answering on the same frame must not overrule them.
    /// * It leaves as [`RecoveryOutcome::OpenLocalCopy`] and clears the
    ///   recorded failure. Reported as `Unreachable` instead, it would send
    ///   the caller into the kill-and-reauthenticate recovery -- which deletes
    ///   the very file the user asked to open.
    #[test]
    fn the_local_copy_is_read_per_frame_and_choosing_it_is_not_a_failure() {
        let host = host();
        let call = host
            .find(concat!("let local = local_", "copy();"))
            .expect(concat!(
                "the recovery host does not ask for the local copy once per frame, so both ",
                "design 7b bodies are drawn from whatever was true before the window opened: ",
                "a dismissed Hello prompt would then hide the copy for the rest of the window"
            ));
        let window = host
            .find(concat!("run_the_one_", "window("))
            .expect("the recovery host no longer opens a window at all");
        assert!(
            call > window,
            "the local-copy answer is read above the frame closure, which makes it one \
             captured claim rather than a live one: {host}"
        );

        let pressed = host
            .find(concat!("outcome.open_local_", "copy &&"))
            .expect(
                "the recovery host never acts on the offline button, so *Continue offline* is \
                 drawn and does nothing -- the exact treatment `RetryOffer::Spent` refuses",
            );
        let retry = host
            .find(concat!("outcome.", "retry &&"))
            .expect("the recovery host no longer acts on Retry");
        let drain = host
            .find(concat!("rx.try_", "recv()"))
            .expect("the recovery host no longer polls its probe");
        assert!(
            pressed < retry && pressed < drain,
            "the offline press is answered after Retry or after the probe is drained, so a \
             probe landing on the same frame can overrule a user who has stopped waiting: \
             {host}"
        );
        assert!(
            host.contains(concat!("RecoveryOutcome::Open", "LocalCopy")),
            "the recovery host never leaves by the offline door, so pressing the button is \
             reported as the failure that was on screen -- and the caller's recovery deletes \
             the file the user asked to open: {host}"
        );
    }

    /// **Retry really retries, and it is bounded.**
    ///
    /// The button's whole justification is that pressing it runs a fresh
    /// readiness probe -- a Retry that redrew the same failure would be a
    /// control that looks live and does nothing, which is the treatment
    /// `RetryOffer::Spent` exists to avoid. And the bound has to be a bound: a
    /// window that offered Retry forever would ask a user to keep pressing a
    /// button at a backend that is not answering.
    #[test]
    fn retry_runs_a_real_probe_and_the_attempts_are_bounded() {
        let host = host();
        assert_eq!(
            host.matches(concat!("spawn_", "probe(&probe)")).count(),
            2,
            "there are not exactly two places a probe is started in this host -- the one it \
             opens with and the one Retry runs. Fewer means Retry does not probe; more means \
             an unaccounted attempt: {host}"
        );
        assert!(
            host.contains(concat!("attempts_used < RECOVERY_", "ATTEMPTS")),
            "the recovery host no longer bounds its retries, so the unreachable body offers \
             Retry forever: {host}"
        );
        assert!(
            host.contains(concat!("RetryOffer::", "Spent")),
            "the recovery host never reaches the spent state, so the bound above can only \
             ever be reached by a button that stays on screen: {host}"
        );
        assert_eq!(
            RECOVERY_ATTEMPTS, 3,
            "the number of attempts is what it is on purpose -- each spends its own ~30s \
             readiness schedule, so three is already a minute and a half"
        );
    }

    /// **The 360x220 window is gone from the launch entirely.**
    ///
    /// This is the report, held where it can actually fail. `loading_ui::
    /// show_while` still exists and is still right for `picker_ui` -- a fill
    /// from the hotkey with no window of its own to draw in -- but `main` must
    /// not reach it, because `main` is the launch, and every wait on the launch
    /// now has the vault's frame around it.
    #[test]
    fn the_launch_never_opens_the_small_spinner_window_again() {
        let main_rs = code(include_str!("main.rs"));
        assert!(
            !main_rs.contains(concat!("loading_ui::show_", "while(")),
            "`main` opens `loading_ui::show_while`'s own 360x220 window again. That is the \
             owner's report verbatim -- a small window captioned `Setting up your vault...`, \
             then a second small one, then a message box -- and design turn 7 exists to \
             remove it"
        );
        // Positive control: the function is still there to have been called,
        // so the absence above is a decision and not a rename.
        assert!(
            code(include_str!("picker_ui.rs")).contains(concat!("loading_ui::show_", "while(")),
            "control: nothing in this crate calls `show_while` any more, so the guard above \
             would pass on a deleted function rather than on a launch that stopped opening a \
             second window"
        );
    }
}
