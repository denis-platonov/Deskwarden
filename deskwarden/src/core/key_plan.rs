//! The auto-type sequence **runner**: turning a parsed keystroke sequence into
//! a list of things to do, and doing them without ever typing a secret into a
//! window nobody verified.
//!
//! [`crate::key_sequence`] ends at the notation. It parses, renders and
//! previews, and its own module doc says in as many words that it does not
//! type anything because "sending synthetic input is a separate problem
//! (focus, elevation, per-key timing, cancellation)". This module is that
//! separate problem.
//!
//! # The shape: a pure plan, then a dumb runner
//!
//! Everything that can be got wrong is in [`plan`], which is a pure function
//! from `(tokens, resolved values)` to either a [`Plan`] or a [`Refusal`] and
//! is unit-tested directly. [`run`] is then deliberately boring: walk the
//! steps, and before each one ask whether the target still has foreground.
//! Both halves are testable without sending a single real keystroke -- [`run`]
//! because it takes a [`Keyboard`], which the tests at the bottom implement
//! with a recorder whose "foreground" answer they choose.
//!
//! # The hazard this module exists to contain
//!
//! `SendInput` types into whatever holds keyboard focus *right now*. The
//! existing username-Tab-password fill contains that with a single
//! `injector::send_input::ensure_foreground`] check, and that is
//! sufficient *because the whole burst is over in under a second*.
//!
//! **A sequence is not.** `{USERNAME}{ENTER}{DELAY 2000}{PASSWORD}{ENTER}` --
//! the Microsoft 365 shape this whole feature exists for -- spends two
//! seconds doing nothing between the address screen and the password screen.
//! In those two seconds the user can alt-tab, a notification can take
//! foreground, or the browser can open a window. A runner that checked
//! foreground once at the start and then typed for five seconds would type
//! the *password* into whatever won that race. That is the same family of
//! defect as the one fixed in `aae9429`, and it is the single thing this
//! module is designed around.
//!
//! So: [`run`] re-asks before **every** step, and the moment the answer is no
//! it returns, having emitted nothing further. There is no "finish the token
//! we started" path, because the token we started is the one holding the
//! password.
//!
//! ## Why the granularity is "per step", and why a text run is chopped
//!
//! Per-token would still be too coarse: `{PASSWORD}` is one token and could
//! be a 60-character passphrase. Per-*character* would be too fine -- a
//! `GetForegroundWindow` between every keystroke triples the cost of the one
//! operation that is already deliberately slowed to 15ms/char, and it buys
//! nothing, because the gap it would close is microseconds wide.
//!
//! The gap that actually matters is measured in *time*, not tokens. So
//! [`plan`] chops every run of typed text into chunks whose projected
//! duration is at most [`MAX_BURST`], using the sequence's own current
//! `{DELAY=n}` rate to project it. Whatever the rate, the window between two
//! foreground checks is bounded by half a second, and a `{DELAY}` --
//! the long gap, the dangerous one -- is *always* followed by a check before
//! anything is typed.
//!
//! **Both the chop and the projection count UTF-16 code units, not
//! characters**, because that is the unit the keyboard actually pauses on:
//! `RealKeyboard::type_text` sleeps once per `encode_utf16` unit. Counting
//! characters made every astral-plane character (emoji, CJK extension B)
//! cost two sleeps against a budget of one, so a burst projected at 249ms
//! really slept up to 498ms and the gap between two foreground checks was
//! twice its stated bound. Text in the BMP -- accents, ordinary CJK,
//! Cyrillic -- was never affected, which is why it survived so long.
//!
//! # Refuse the whole sequence, or type what we can?
//!
//! Refuse. Every time, and before the first keystroke.
//!
//! A `{S:PIN}` that does not resolve, a `{TOTP}` with no code, a
//! `{PICKCHARS}` this build does not implement: each of these means the
//! sequence the user wrote is not the sequence we would perform. Half-typing
//! a login leaves a form in a state the user then has to diagnose, and in the
//! `{PICKCHARS}` case the alternative -- typing the token's characters as
//! literal text -- would put the string `{PICKCHARS}` into a login form, which
//! is never what anyone meant. A refusal names the construct and types
//! nothing, so the user's next move is obvious.
//!
//! # The total time bound
//!
//! `{DELAY 3600000}` parses (the editor caps what *it* writes at an hour, but
//! a sequence pasted from KeePass is not the editor's output). Honouring it
//! would leave a fill armed for an hour: an hour in which every step is a
//! foreground check that will eventually pass on some unrelated window that
//! happens to be the one we matched, and an hour in which the plaintext
//! password sits in memory waiting. [`MAX_SEQUENCE`] bounds the *projected*
//! total, and a sequence over it is refused at plan time -- before the
//! password is even asked for a second time.
//!
//! That bound covers typing and delays. It does **not** cover key presses,
//! which are charged nothing: an arbitrarily long run of `{TAB}` passes it.
//! See [`MAX_SEQUENCE`]'s own doc for why that is a correction to the claim
//! rather than a gap in the defence.
//!
//! # Secrets
//!
//! A [`Plan`] contains the password in plaintext by construction: that is what
//! it is for. So [`Plan`] wipes every one of its text steps on `Drop`, the
//! same discipline [`crate::login_ui::LoginForm`] applies, and the same reason
//! `vault_window::detail::DetailAction`]'s secret variants carry no
//! values. The allocator-probe harness in `login_ui.rs` watches for exactly
//! this, and `plan_tests::a_dropped_plan_does_not_release_the_password_in_the_clear`
//! points it at a `Plan`.

use crate::key_sequence::{FieldRef, KeyDef, Modifier, Token, KEYS};
use std::time::Duration;
use zeroize::Zeroize;

/// The pause between simulated keystrokes when the sequence does not say.
///
/// Controls that do per-character work on their own UI thread -- the game
/// launchers the SendInput fallback exists for, in particular -- drop
/// characters delivered faster than this. It is a mitigation and not a
/// guarantee, since detecting a partially delivered batch is out of scope.
///
/// **Fifteen milliseconds, not the three it used to be.** At 3ms an Electron
/// app's sign-in form (mabl's Email field) lost letters from the middle of a
/// typed address: Chromium hands each key to its renderer asynchronously, and
/// a page that re-renders its field on every keystroke can drop one that
/// arrives before the last re-render is done. Fifteen is still about 67
/// characters a second -- a forty-character username and password in about
/// 0.6s -- and keeps every burst far inside [`MAX_SEQUENCE`]. A slower app can
/// still be given more with `{DELAY=n}`.
///
/// **The one such constant in the crate.** `send_input` used to hold a second
/// 3ms literal of its own for the default fill's straight-line typing. The
/// default fill is now a [`Plan`] like any other (see
/// [`crate::injector::default_plan`]), so a fill with no `{DELAY=n}` types at
/// this rate because it is stamped with this constant, rather than because two
/// literals happen to agree.
pub const DEFAULT_RATE: Duration = Duration::from_millis(15);

/// The longest a single uninterrupted burst of typing may be projected to
/// take before [`plan`] splits it, so [`run`] can re-verify foreground.
///
/// Half a second is chosen against the thing it is defending: a human
/// alt-tabbing. Switching windows and starting to type in the new one takes
/// longer than that, so a burst this short cannot straddle a switch the user
/// could act on, while still being ~33 characters at the default rate -- long
/// enough that the common case (one username, one password, one burst each)
/// costs exactly one extra check.
///
/// **It was a quarter of a second while [`DEFAULT_RATE`] was 3ms**, which was
/// ~80 characters. When the rate went to 15ms that would have cut an ordinary
/// email address in two; the bound doubled so a burst still holds a whole
/// credential.
pub const MAX_BURST: Duration = Duration::from_millis(500);

/// What one `SendInput` call costs, charged by [`Step::projected`] on top of
/// the sleep, once per UTF-16 unit typed and once per key press.
///
/// **Why it exists.** `RealKeyboard::type_text` makes a `SendInput` call per
/// `encode_utf16` unit and `press_key` makes one per chord. While this was
/// charged nothing, the projection was not an estimate of real time but a sum
/// of the *sleeps* -- so a run with a small `rate` was projected at a fraction
/// of what it takes, and the [`MAX_BURST`] gap between two foreground checks
/// really was longer than the constant says. A run of key presses, which
/// sleeps nowhere at all, was projected at exactly zero: free, at any length,
/// against [`MAX_SEQUENCE`].
///
/// # Where the number comes from
///
/// It is measured, at a floor, and then rounded up -- and the measurement is
/// deliberately of the one thing that can be measured without injecting
/// anything into the user's desktop. `SendInput(0, NULL, sizeof(INPUT))`
/// performs the full user32 stub and kernel transition and injects **no**
/// input; 200,000 such calls averaged 7.8us each, against 5.0us each for an
/// equally-marshalled call to `GetTickCount` in the same harness. The
/// difference, ~2.8us, is `SendInput`'s own cost with the injection work
/// removed.
///
/// A real call does strictly more than that: it builds an input packet, walks
/// whatever low-level keyboard hook chain is installed, and posts to the raw
/// input thread. So 2.8us is a **lower bound**, and a lower bound is the
/// unsafe direction to charge. Ten microseconds is that floor rounded up by
/// ~3.5x, which is the direction that is safe to be wrong in: over-charging
/// makes [`MAX_BURST`] chunks *smaller* (more foreground checks, never fewer)
/// and makes [`MAX_SEQUENCE`] refuse *sooner*.
///
/// It is still an estimate and is not claimed to be otherwise. What changed is
/// that the estimate is no longer of zero, and no longer describes a call the
/// keyboard provably makes as costing nothing.
///
/// At [`DEFAULT_RATE`] this is under 0.1% of a keystroke and at [`MIN_RATE`] 1%, so
/// it does not meaningfully shrink an ordinary fill; its whole effect is on
/// the two cases where the sleep was small or absent.
pub const SEND_INPUT_COST: Duration = Duration::from_micros(10);

/// The floor a `{DELAY=n}` typing rate is clamped to.
///
/// **Without it, `{DELAY=0}` switched both bounds off.** It parses cleanly --
/// `key_sequence::whole_number` rejects *leading* zeros, not a bare zero -- and
/// at `rate == 0` [`TextRun::chunk_units`] computes `MAX_BURST / 1ns`, i.e.
/// 250,000,000 units, so a 5000-character password became **one** chunk with no
/// foreground check anywhere inside it; and [`Step::projected`] returned
/// `ZERO`, so [`MAX_SEQUENCE`] saw nothing at all. Both defences evaporated on
/// a sequence a user can write by hand.
///
/// # Why a floor here at all, now that the syscall is charged
///
/// A `Step::Text` is the one place [`run`] cannot look inside, so its
/// projection is the only thing standing between the user and an unbounded
/// gap between two foreground checks. Charging it zero costs exactly that
/// guarantee.
///
/// One millisecond is a floor, not a measurement, and it is wrong in the safe
/// direction for both consumers: over-charging a keystroke makes [`MAX_BURST`]
/// chunks *smaller* (more foreground checks, never fewer) and makes
/// [`MAX_SEQUENCE`] refuse *sooner*.
///
/// **This used to be the only thing under a zero rate, and it was not enough.**
/// [`Step::projected`] charged a text unit its `rate` and nothing for the
/// `SendInput` call that accompanies every one of them, so at **any** rate the
/// real elapsed time of a burst exceeded its projection by roughly
/// `units x syscall cost` -- at the tightest chunk, a few percent over the
/// [`MAX_BURST`] gap rather than under it. That is now charged:
/// [`SEND_INPUT_COST`] is added per unit, so the projection is an estimate of
/// real elapsed time rather than a sum of sleeps, and this floor is a floor
/// under the *sleep* alone.
///
/// The two constants are not redundant. Drop this floor and `{DELAY=0}` still
/// projects at `SEND_INPUT_COST` per unit -- a hundredfold looser bound, and
/// [`chunk_units`](TextRun::chunk_units) would hand back 25,000-unit chunks.
/// Drop [`SEND_INPUT_COST`] and a key press is free again.
///
/// Clamping rather than refusing, because `{DELAY=0}` is a legible request
/// ("as fast as you can") and refusing a sequence that parses, for a reason
/// about our own internal arithmetic, would be a worse answer than honouring
/// it at the fastest rate we can still bound.
pub const MIN_RATE: Duration = Duration::from_millis(1);

/// The longest a whole sequence may be projected to spend **typing and
/// waiting**.
///
/// Sixty seconds is far more than any real sign-in flow -- the motivating
/// Microsoft 365 case is about three -- and far less than the hour a
/// `{DELAY 3600000}` would ask for. See the module doc.
///
/// # How loosely it bounds a key-only sequence
///
/// A key press used to be charged nothing at all, so a sequence of nothing but
/// `{TAB}` and `{ENTER}` passed this check at any length: the bound was on
/// typing and delays, not on step count, and the doc claimed more than that.
///
/// It is now charged [`SEND_INPUT_COST`], which is what such a press really
/// costs, so this bound does apply to key presses -- but only at
/// 60s / 10us = six million of them. That is a real bound and a very loose
/// one, and the looseness is the honest answer rather than a shortfall:
/// charging a key some larger invented constant would make the sentence
/// "bounded at 60s" bite sooner at the cost of putting a fiction into
/// [`Step::projected`], which [`MAX_BURST`] chunking also depends on being an
/// honest projection of real time.
///
/// The looseness costs little, because a key-only run is not what this
/// constant defends against. The thing [`MAX_SEQUENCE`] exists to stop is a
/// fill that stays *armed* -- a plaintext password sitting in memory while a
/// `{DELAY 3600000}` runs down, and a foreground check that will eventually
/// pass on some unrelated window. A run of bare key presses arms nothing: it
/// carries no password, it sleeps nowhere, and [`run`] re-verifies foreground
/// before every single one of them, so the user switching away stops it at the
/// next key.
pub const MAX_SEQUENCE: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------
// Modifiers
// ---------------------------------------------------------------------------

/// The modifiers held down for one key press.
///
/// A set rather than a single modifier because `^+{TAB}` is a real chord.
/// `Copy` and three `bool`s rather than bitflags because there are three of
/// them and a wrong bit here is a wrong chord sent to the user's browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModSet {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl ModSet {
    pub fn is_empty(self) -> bool {
        !self.shift && !self.ctrl && !self.alt
    }

    fn with(mut self, m: Modifier) -> Self {
        match m {
            Modifier::Shift => self.shift = true,
            Modifier::Ctrl => self.ctrl = true,
            Modifier::Alt => self.alt = true,
            // `~` is not a modifier at all -- see `plan`.
            Modifier::Enter => {}
        }
        self
    }

    /// How the modifiers read in a refusal message.
    pub fn label(self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.join("+")
    }
}

// ---------------------------------------------------------------------------
// Steps
// ---------------------------------------------------------------------------

/// One thing the runner does, between two foreground checks.
///
/// The variants are deliberately the three *physically different* acts --
/// type characters, press a key, wait -- and not one variant per [`Token`].
/// A `{USERNAME}` and the literal text around it are the same act and become
/// one [`Self::Text`]; a `{DELAY=50}` is not an act at all and becomes no step,
/// only a change to the rate the following [`Self::Text`] carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Type these characters, `rate` apart.
    ///
    /// **May contain a password.** [`Plan`]'s `Drop` wipes it.
    Text { text: String, rate: Duration },
    /// Press this key, with these modifiers held.
    Key { key: &'static KeyDef, mods: ModSet },
    /// Do nothing for this long.
    Wait(Duration),
}

impl Step {
    /// How long this step is expected to take. Used both for [`MAX_BURST`]
    /// chunking and for the [`MAX_SEQUENCE`] bound, so the two cannot disagree
    /// about what a step costs.
    ///
    /// **Text is counted in UTF-16 code units, because that is what the
    /// keyboard sleeps on**: `RealKeyboard::type_text` pauses once per
    /// `encode_utf16` unit, so an astral-plane character (emoji, CJK
    /// extension B) costs two pauses and not one. Counting `chars` here made
    /// every projection of such text exactly half its real duration.
    ///
    /// **Every `SendInput` call is charged [`SEND_INPUT_COST`] on top of the
    /// sleep.** It used to be charged nothing, which made this a sum of sleeps
    /// rather than a projection of real time: a burst at a small rate ran
    /// past the [`MAX_BURST`] gap it was chunked to fit, and a run of key
    /// presses -- which sleeps nowhere -- was projected at exactly zero and
    /// so was free at any length against [`MAX_SEQUENCE`]. The keyboard makes
    /// one such call per UTF-16 unit typed and one per chord pressed, so this
    /// is a cost that provably exists; see the constant for how it is derived
    /// and why it is deliberately rounded up.
    pub fn projected(&self) -> Duration {
        match self {
            // Per unit, not per step: `RealKeyboard::type_text` calls
            // `SendInput` once for each `encode_utf16` unit, the same thing it
            // sleeps `rate` for.
            Self::Text { text, rate } => {
                (*rate + SEND_INPUT_COST) * text.encode_utf16().count() as u32
            }
            // One call for the whole chord: `RealKeyboard::press_key` sends
            // the down-and-up batch in a single `SendInput` and returns, with
            // no sleep anywhere in it.
            Self::Key { .. } => SEND_INPUT_COST,
            Self::Wait(d) => *d,
        }
    }
}

/// A whole sequence, ready to run.
///
/// Owns its steps and **wipes every text step on `Drop`**. Not a bare
/// `Vec<Step>` for exactly that reason: a `Vec<Step>` would hand the
/// plaintext password back to the allocator on every early return in this
/// module, and there is no place in the type system to hang the wipe on.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    steps: Vec<Step>,
}

impl Plan {
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// What the whole plan is expected to take. The value [`plan`] checks
    /// against [`MAX_SEQUENCE`].
    pub fn projected(&self) -> Duration {
        self.steps.iter().map(Step::projected).sum()
    }
}

/// **The backstop: no `Plan` is released to the allocator holding a password
/// in the clear.**
///
/// Every exit from [`run`] -- success, foreground abort, a `SendInput`
/// failure -- drops the plan, and one of those exits is the one that fires
/// when a password has just been half-typed into a window that stopped being
/// ours. Wiping here rather than at each call site means the guarantee is a
/// property of the type and not of six callers remembering.
impl Drop for Plan {
    fn drop(&mut self) {
        for step in &mut self.steps {
            if let Step::Text { text, .. } = step {
                text.zeroize();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Refusals
// ---------------------------------------------------------------------------

/// Why a sequence will not be typed. Every variant names the thing the user
/// has to go and change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A field placeholder whose value is not there: `{S:PIN}` on an item with
    /// no `PIN`, `{TOTP}` with no code.
    Unresolved(String),
    /// A construct this build does not implement -- `{PICKCHARS}`,
    /// `{APPACTIVATE Foo}`, a `(` group. Carried faithfully by the parser
    /// (nothing is ever dropped) and refused faithfully here.
    Unsupported(String),
    /// A `+`, `^` or `%` that is not followed by a key.
    DanglingModifier(String),
    /// A key spelling with no virtual-key code behind it.
    UntypableKey(String),
    /// Projected to take longer than [`MAX_SEQUENCE`].
    TooLong(Duration),
    /// A sequence that would type nothing at all.
    Nothing,
}

impl Refusal {
    /// The sentence shown to the user and written to the log. Phrased as the
    /// fact plus the reference, so the next move is to go and fix the named
    /// thing -- the same phrasing rule
    /// [`crate::key_sequence::resolve_preview`]'s `missing` follows.
    pub fn message(&self) -> String {
        match self {
            Self::Unresolved(what) => {
                format!("the auto-type sequence needs {what}, and this item has none")
            }
            Self::Unsupported(what) => {
                format!("the auto-type sequence uses {what}, which this build cannot type")
            }
            Self::DanglingModifier(what) => {
                format!("the auto-type sequence has a {what} modifier with no key after it")
            }
            Self::UntypableKey(key) => {
                format!("the auto-type sequence presses {{{key}}}, which has no key code")
            }
            Self::TooLong(projected) => format!(
                "the auto-type sequence would take {}s, over the {}s limit",
                projected.as_secs(),
                MAX_SEQUENCE.as_secs()
            ),
            Self::Nothing => "the auto-type sequence types nothing".to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// The values a sequence resolves against
// ---------------------------------------------------------------------------

/// Everything [`plan`] reads, borrowed.
///
/// Borrowed rather than owned for the same reason
/// [`crate::key_sequence::ResolveSource`] is: building it must not make a
/// second copy of the password. The one copy [`plan`] does make lands in a
/// [`Plan`], which wipes it.
pub struct Resolved<'a> {
    pub username: &'a str,
    pub password: &'a str,
    /// The current one-time code, if one was fetched. `None` is not "no TOTP
    /// configured" and not "fetch failed" -- from here both are the same
    /// thing, a `{TOTP}` that cannot be typed, and both refuse.
    pub totp: Option<&'a str>,
    pub custom: Vec<(&'a str, std::borrow::Cow<'a, str>)>,
}

impl Resolved<'_> {
    fn custom_value(&self, name: &str) -> Option<&str> {
        self.custom.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_ref())
    }
}

// ---------------------------------------------------------------------------
// Virtual keys
// ---------------------------------------------------------------------------

/// The Win32 virtual-key code for a [`KeyDef`] spelling, and whether it is an
/// *extended* key.
///
/// Extended matters: the arrows, `Home`/`End`, `PgUp`/`PgDn`, `Insert` and
/// `Delete` on the navigation cluster share virtual-key codes with the numeric
/// keypad, and a `VK_DELETE` sent without `KEYEVENTF_EXTENDEDKEY` is the
/// keypad's `.` to some applications. Getting this wrong types a full stop
/// into a login form.
///
/// `None` is a spelling with no code, which [`plan`] refuses rather than
/// silently performing as nothing. Every entry in [`KEYS`] has one today --
/// `every_known_key_has_a_virtual_key` is the test that keeps it that way when
/// someone adds a spelling.
///
/// The codes are Windows' virtual-key numbers, which do not change; the
/// Windows app holds them equal to its own constants
/// (`virtual_keys_are_windows_own`).
pub fn virtual_key(token: &str) -> Option<(u16, bool)> {
    let (vk, extended) = match token {
        "ENTER" => (0x0D, false),
        "TAB" => (0x09, false),
        "ESC" => (0x1B, false),
        "SPACE" => (0x20, false),
        "BACKSPACE" | "BKSP" | "BS" => (0x08, false),
        "DELETE" | "DEL" => (0x2E, true),
        "INSERT" | "INS" => (0x2D, true),
        "HOME" => (0x24, true),
        "END" => (0x23, true),
        "PGUP" => (0x21, true),
        "PGDN" => (0x22, true),
        "UP" => (0x26, true),
        "DOWN" => (0x28, true),
        "LEFT" => (0x25, true),
        "RIGHT" => (0x27, true),
        "F1" => (0x70, false),
        "F2" => (0x71, false),
        "F3" => (0x72, false),
        "F4" => (0x73, false),
        "F5" => (0x74, false),
        "F6" => (0x75, false),
        "F7" => (0x76, false),
        "F8" => (0x77, false),
        "F9" => (0x78, false),
        "F10" => (0x79, false),
        "F11" => (0x7A, false),
        "F12" => (0x7B, false),
        _ => return None,
    };
    Some((vk, extended))
}

/// The `{ENTER}` definition, for `~`.
pub fn enter_key() -> Option<&'static KeyDef> {
    KEYS.iter().find(|k| k.token == "ENTER")
}

// ---------------------------------------------------------------------------
// The plan
// ---------------------------------------------------------------------------

/// Accumulates a run of typed text at one rate, flushing it into
/// [`MAX_BURST`]-bounded [`Step::Text`] chunks.
struct TextRun {
    pending: String,
    rate: Duration,
}

impl TextRun {
    fn new(rate: Duration) -> Self {
        Self { pending: String::new(), rate }
    }

    /// Appends to the accumulator **without ever letting `String` grow it**.
    ///
    /// This is the half of the wipe that was missing. `push_str` past capacity
    /// goes through `GlobalAlloc::realloc`, and when the block moves, the old
    /// buffer -- password and all -- is handed back to the allocator unwiped.
    /// Neither [`Self::flush`]'s `zeroize` nor `Drop for TextRun` can reach
    /// it: both act on the buffer that exists *now*, and by then the leaked
    /// one is long gone. It happened on the **ordinary success path**, for any
    /// sequence with content after `{PASSWORD}`.
    ///
    /// So growth is done by hand here: allocate a buffer that is big enough,
    /// copy across, **wipe the old one, and only then release it**. After this
    /// returns, `push_str` below is guaranteed to fit, so `String` never
    /// reallocates this buffer at all.
    ///
    /// Doubling rather than reserving exactly keeps a long sequence from being
    /// quadratic; the floor gives a first allocation that an ordinary username
    /// does not immediately outgrow.
    fn push(&mut self, text: &str) {
        if self.pending.capacity() - self.pending.len() < text.len() {
            let needed = self.pending.len() + text.len();
            let mut grown =
                String::with_capacity(needed.max(self.pending.capacity() * 2).max(64));
            grown.push_str(&self.pending);
            // Before the handover, not after: the assignment is what frees the
            // old buffer, and it must already be zeroed when it goes.
            self.pending.zeroize();
            self.pending = grown;
        }
        debug_assert!(
            self.pending.capacity() - self.pending.len() >= text.len(),
            "the hand-grown buffer must leave String nothing to reallocate"
        );
        self.pending.push_str(text);
    }

    /// The most **UTF-16 code units** that fit in one burst at this rate. At
    /// least one, so a `{DELAY=100000}` cannot produce a zero-length chunk and
    /// loop forever.
    ///
    /// Units, not characters, because a unit is what the keyboard sleeps on:
    /// [`crate::injector::send_input::RealKeyboard::type_text`] pauses once
    /// per `encode_utf16` unit. Budgeting sleeps but spending *characters* is
    /// how a burst projected at 249ms came to sleep 498ms of astral-plane
    /// text -- a half-second hole between two foreground checks, from a
    /// counter that was right for every character in the BMP.
    ///
    /// **The per-unit cost budgeted here is the one [`Step::projected`]
    /// charges**, sleep plus [`SEND_INPUT_COST`], and not the sleep alone. The
    /// two must agree or the chunks this produces do not satisfy the bound the
    /// projection is then checked against: with the syscall uncharged here, a
    /// chunk sized to 250ms of *sleep* took 250ms plus one syscall per unit,
    /// so the gap between two foreground checks ran past [`MAX_BURST`] by a
    /// few percent at the tightest rate.
    fn chunk_units(&self) -> usize {
        let per_unit = self.rate.max(Duration::from_nanos(1)) + SEND_INPUT_COST;
        (MAX_BURST.as_nanos() / per_unit.as_nanos()).max(1) as usize
    }

    fn flush(&mut self, out: &mut Vec<Step>) {
        if self.pending.is_empty() {
            return;
        }
        let budget = self.chunk_units();
        let mut start = 0usize;
        let mut used = 0usize;
        for (idx, ch) in self.pending.char_indices() {
            let cost = ch.len_utf16();
            // `used > 0` keeps a single character that is on its own wider
            // than the budget from producing an empty chunk and looping: an
            // astral character costs 2 units and a one-unit budget is
            // reachable via `{DELAY=250}`. A surrogate pair is never split,
            // so that one case overshoots by exactly one unit's rate -- the
            // smallest overshoot that still emits a character at all.
            if used > 0 && used + cost > budget {
                // Slicing the accumulated `String` allocates each chunk once,
                // at exactly its size. The previous `Vec<char>` + `collect()`
                // grew an intermediate buffer per chunk, handing reallocated
                // plaintext back to the allocator on the way.
                out.push(Step::Text {
                    text: self.pending[start..idx].to_string(),
                    rate: self.rate,
                });
                start = idx;
                used = 0;
            }
            used += cost;
        }
        // `pending` is non-empty and `start` always sits on a character
        // boundary strictly before its end, so this tail is never empty.
        out.push(Step::Text { text: self.pending[start..].to_string(), rate: self.rate });
        // The accumulated plaintext must not be handed back to the allocator
        // when this `String` is reallocated or dropped: `clear` alone would
        // leave the bytes in the buffer.
        self.pending.zeroize();
        self.pending.clear();
    }
}

impl Drop for TextRun {
    fn drop(&mut self) {
        self.pending.zeroize();
    }
}

/// **The whole of the typing decision, as a pure function.**
///
/// `(tokens, values) -> Plan | Refusal`, with no clock, no Win32 and no I/O,
/// so every branch below is reachable from a unit test. This is where the
/// crate's signature defect -- correct code that nothing calls -- is defended
/// against by construction: there is nothing here that needs a window to
/// exercise.
pub fn plan(tokens: &[Token], values: &Resolved<'_>) -> Result<Plan, Refusal> {
    // **A `Plan` from the first push, not a bare `Vec<Step>` wrapped up at the
    // end.** `Plan`'s own doc says why -- "a `Vec<Step>` would hand the
    // plaintext password back to the allocator on every early return in this
    // module" -- and this function was the one place that did exactly that.
    // `run.flush` empties the accumulator into these steps at every `{KEY}`,
    // `{DELAY}` and `{DELAY=n}`, so any sequence with a key or a delay after
    // `{PASSWORD}` had the password sitting in a `Step::Text` here; and five
    // of the six `return Err` paths below sit *after* that point, so each of
    // them dropped a `Vec` full of plaintext with no wipe anywhere on it.
    // Wrapping at the end put the guarantee where the failures were not.
    //
    // Named `acc` rather than shadowing `steps`, so that a future `push` to a
    // bare local is a name that does not exist rather than one that silently
    // works. See `sequence_refusal_tests`.
    let mut acc = Plan { steps: Vec::new() };
    let mut run = TextRun::new(DEFAULT_RATE);
    let mut pending_mods = ModSet::default();
    let mut pending_mod_label: Option<String> = None;

    for token in tokens {
        // A modifier binds to the *next* token, and the only next token it can
        // mean anything on is a key. Anything else and we would be guessing:
        // KeePass applies a modifier to the first character of following text,
        // which for `{PASSWORD}` would send Ctrl+<first letter of the
        // password> -- a chord, into the user's browser, derived from a
        // secret. Refusing is the only honest reading.
        // `^+{TAB}` stacks two modifiers onto one key, and `+~` is
        // Shift+Enter, so another modifier is a legitimate next token; the
        // refusal is for a modifier followed by text, a delay, or nothing.
        if let Some(label) = &pending_mod_label {
            if !matches!(token, Token::Key(_) | Token::Modifier(_)) {
                return Err(Refusal::DanglingModifier(label.clone()));
            }
        }

        match token {
            Token::Literal(text) => run.push(text),
            Token::Field(FieldRef::Username) => {
                if values.username.is_empty() {
                    return Err(Refusal::Unresolved("a username".into()));
                }
                run.push(values.username);
            }
            Token::Field(FieldRef::Password) => {
                if values.password.is_empty() {
                    return Err(Refusal::Unresolved("a password".into()));
                }
                run.push(values.password);
            }
            Token::Field(FieldRef::Totp) => match values.totp {
                Some(code) if !code.is_empty() => run.push(code),
                _ => return Err(Refusal::Unresolved("a one-time code".into())),
            },
            Token::Field(FieldRef::Custom(name)) => match values.custom_value(name) {
                Some(value) if !value.is_empty() => run.push(value),
                _ => return Err(Refusal::Unresolved(format!("a field called {name}"))),
            },
            Token::Key(key) => {
                if virtual_key(key.token).is_none() {
                    return Err(Refusal::UntypableKey(key.token.to_string()));
                }
                run.flush(&mut acc.steps);
                acc.steps.push(Step::Key { key, mods: pending_mods });
                pending_mods = ModSet::default();
                pending_mod_label = None;
            }
            Token::Delay(ms) => {
                run.flush(&mut acc.steps);
                acc.steps.push(Step::Wait(Duration::from_millis(u64::from(*ms))));
            }
            Token::DelayRate(ms) => {
                // The rate change applies from here on, so the text typed
                // *before* it must be flushed at the old rate first.
                run.flush(&mut acc.steps);
                // Clamped: a rate of zero switches off both MAX_BURST chunking
                // and the MAX_SEQUENCE bound. See MIN_RATE.
                run.rate = Duration::from_millis(u64::from(*ms)).max(MIN_RATE);
            }
            Token::Modifier(Modifier::Enter) => {
                // `~` is KeePass's shorthand for the Enter *key*, not a
                // modifier, whatever the parser's variant is called.
                let Some(key) = enter_key() else {
                    return Err(Refusal::UntypableKey("ENTER".into()));
                };
                run.flush(&mut acc.steps);
                acc.steps.push(Step::Key { key, mods: pending_mods });
                pending_mods = ModSet::default();
                pending_mod_label = None;
            }
            Token::Modifier(m) => {
                pending_mods = pending_mods.with(*m);
                // `Modifier::label` is a chip caption and ends in "+";
                // a sentence wants the bare name.
                pending_mod_label = Some(m.label().trim_end_matches('+').to_string());
            }
            Token::Grouping(c) => {
                return Err(Refusal::Unsupported(format!("a {c} group")));
            }
            Token::Unknown(raw) => {
                return Err(Refusal::Unsupported(format!("{{{raw}}}")));
            }
        }
    }

    if let Some(label) = pending_mod_label {
        return Err(Refusal::DanglingModifier(label));
    }
    run.flush(&mut acc.steps);

    let plan = acc;
    if plan.is_empty() {
        return Err(Refusal::Nothing);
    }
    let projected = plan.projected();
    if projected > MAX_SEQUENCE {
        return Err(Refusal::TooLong(projected));
    }
    Ok(plan)
}

/// **Re-wraps an already-planned step list into a [`Plan`], re-chunking and
/// re-bounding it.**
///
/// The rehearsal ([`crate::vault_window::rehearsal`]) takes a real plan's
/// steps, swaps every [`Step::Text`] payload for a sample, and needs the
/// result back as a `Plan` so it can go through the *same* sender a real fill
/// does. There is no other constructor, and there deliberately is not one that
/// simply wraps: substituted text is a different length, so it must be chunked
/// against [`MAX_BURST`] again and checked against [`MAX_SEQUENCE`] again, or
/// the rehearsal would be the one run in this crate that can open a gap
/// between two foreground checks.
///
/// It re-chunks through the very same [`TextRun`] [`plan`] uses, so the two
/// cannot disagree about what a burst is -- and so the accumulator is wiped on
/// the way out here too.
pub fn replan(steps: Vec<Step>) -> Result<Plan, Refusal> {
    let mut acc = Plan { steps: Vec::new() };
    for step in steps {
        match step {
            Step::Text { text, rate } => {
                let mut run = TextRun::new(rate);
                run.push(&text);
                run.flush(&mut acc.steps);
                // The step was moved out of the caller's `Vec`, so nothing
                // else will wipe it. Cheap, and it means `replan` cannot
                // become the one door a plaintext payload leaves by.
                let mut text = text;
                text.zeroize();
            }
            other => acc.steps.push(other),
        }
    }
    if acc.is_empty() {
        return Err(Refusal::Nothing);
    }
    let projected = acc.projected();
    if projected > MAX_SEQUENCE {
        return Err(Refusal::TooLong(projected));
    }
    Ok(acc)
}

// ---------------------------------------------------------------------------
// The runner
// ---------------------------------------------------------------------------

/// Everything [`run`] needs from the outside world.
///
/// A trait, and not four free functions, purely so the tests below can answer
/// `holds_foreground` however they like and record what was typed. There is no
/// second production implementation and there is not meant to be: the point is
/// that the abort logic is exercised, not that the keyboard is swappable.
pub trait Keyboard {
    /// Whether `hwnd` is still the window we are allowed to type into. Asked
    /// again before every single step -- see the module doc.
    fn holds_foreground(&self, hwnd: isize) -> bool;
    fn type_text(&self, text: &str, rate: Duration) -> Result<(), String>;
    fn press_key(&self, key: &'static KeyDef, mods: ModSet) -> Result<(), String>;
    fn wait(&self, how_long: Duration);
    /// What to call `hwnd` in a message a person reads: its title and
    /// program. The number is all a test double has to give.
    fn describe(&self, hwnd: isize) -> String {
        hwnd.to_string()
    }
    /// The window in front now, described, when it is not `hwnd` -- so a
    /// stopped run can say what took over.
    fn in_front_instead(&self, _hwnd: isize) -> Option<String> {
        None
    }
}

/// How [`run`]'s abandoned-run message begins, and the one thing that tells it
/// apart from every refusal that typed nothing: `crate::notice_card` titles
/// the card "Typing stopped" for it rather than "Nothing was typed", because a
/// run abandoned after its first step has already typed something.
pub const STOPPED_PREFIX: &str = "auto-type stopped:";

/// Performs `plan` against `hwnd`, abandoning it the instant `hwnd` stops
/// being the foreground window.
///
/// **The check is before the step, never after**, and there is no path that
/// performs a step it has not just re-verified. The returned `Err` names how
/// far it got, because "your password went somewhere" and "nothing happened"
/// are different things to a user and the message is what tells them which.
pub fn run<K: Keyboard>(kb: &K, hwnd: isize, plan: &Plan) -> Result<(), String> {
    let total = plan.len();
    for (index, step) in plan.steps().iter().enumerate() {
        if !kb.holds_foreground(hwnd) {
            let window = kb.describe(hwnd);
            return Err(match kb.in_front_instead(hwnd) {
                Some(other) => format!(
                    "{STOPPED_PREFIX} window {window} is no longer in front; {other} is (after \
                     {index} of {total} steps). Nothing further was typed."
                ),
                None => format!(
                    "{STOPPED_PREFIX} window {window} is no longer in front (after {index} of \
                     {total} steps). Nothing further was typed."
                ),
            });
        }
        match step {
            Step::Text { text, rate } => kb.type_text(text, *rate)?,
            Step::Key { key, mods } => kb.press_key(key, *mods)?,
            Step::Wait(how_long) => kb.wait(*how_long),
        }
    }
    Ok(())
}
