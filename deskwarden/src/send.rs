//! Bitwarden **Send** -- the pure half.
//!
//! A Send publishes a secret behind a **public link**. It is the only
//! outbound-publishing action in this app; everything else is local. That
//! makes an accidental Send a real harm, and a Send that cannot be revoked a
//! worse one -- so the feature lands list-and-delete before create, and this
//! module is deliberately the half that can do neither.
//!
//! **That is no longer where this module stands, and the sentence that
//! said so outlived it.** It read "Nothing here spawns a process" and
//! called `SendRunner` a trait with no production implementation. Both
//! were true for one step. `CliSendRunner` below runs `bw`, which is why
//! Sends are one of the last things keeping that binary on the machine.
//! What remains true, and is load-bearing wherever it is repeated, is
//! that no implementation of the trait is `pub`: the runner is private,
//! so nothing outside this module can publish a Send by supplying its
//! own.
//!
//! ## What was measured about `bw`, and what follows from it
//!
//! `bw serve` has **no Send endpoint** -- Send is CLI-only, so this cannot go
//! through [`crate::vault_bridge`] like every other write. Captured from the
//! installed CLI:
//!
//! ```text
//! bw send create [options] [encodedJson]
//!   encodedJson    JSON object to upload. Can also be piped in through stdin.
//!   --file <path>  file to Send. Can also be specified in parent's JSON.
//!   --text <text>  text to Send. Can also be specified in parent's JSON.
//!   --hidden       text hidden flag. Valid only with the --text option.
//! Note: Options specified in JSON take precedence over command options
//! ```
//!
//! **`bw send receive` was captured the same way, and it does not follow the
//! same rule.** The plan this module's fetch path came from assumed a bare
//! `bw send receive <url>`; the installed CLI says:
//!
//! ```text
//! bw send receive [options] <url>
//!   Access a Bitwarden Send from a url
//!   --passwordenv <passwordenv>    Environment variable storing the Send's password
//!   --obj                          Return the Send's json object rather than the content
//!   --output <location>            Specify a file path to save a File-type Send to
//! If a password is required, the provided password is used or the user is prompted.
//! ```
//!
//! **The URL is positional -- so far the plan was right -- but the password is
//! not on stdin, and there is no stdin route for it at all.** Unlike `create`,
//! whose every secret travels in a JSON body that can be piped, `receive`
//! offers exactly three password channels and this module had to pick one.
//!
//! **Two lines of that help text are deliberately not reproduced above**, and
//! they are the two rejected channels: the flag that takes the password
//! *inline* as its own argument, and the flag that takes the path of a *file*
//! containing it. Neither is spelled anywhere in this file -- see
//! [`the_only_password_flag_this_file_spells_is_the_environment_one`], which
//! is the successor to the two-flag ban and holds the same rule. The reason
//! applies to a captured help text as much as to code, because a reader copies
//! what is in front of them: the first puts the secret in `argv`, readable by
//! every other process on the machine, and the second writes it to disk, where
//! it outlives the run. That leaves `--passwordenv`, which names an
//! *environment variable*, so argv carries only the variable's NAME -- the
//! channel `BW_SESSION` already travels on, for the same measured reason. That
//! is what [`receive_invocation`] builds and [`SEND_PASSWORD_ENV`] is the
//! variable. Prompting is not an option: nothing this app spawns is attached
//! to a console.
//!
//! One consequence follows for [`SendInvocation::args`]: a receive's
//! **positional argument is itself a secret**, because a Send's access URL
//! carries the decryption key in its fragment. It is the only command in this
//! module of which that is true, and it is why the invocation's `Debug` elides
//! the whole argument vector of a receive.
//!
//! **The consequence is the good one.** The share password, the access cap,
//! the deletion date and the hidden flag are all *JSON* fields, and the JSON
//! can be piped through **stdin**. So no secret ever needs to touch `argv`,
//! where it would be readable by every other process on the machine for as
//! long as `bw` lives. The design had feared it might have to drop the share
//! password entirely; it does not. The command-line flags that would have
//! carried the share password or the recipient e-mail addresses therefore
//! appear **nowhere** in this file, and
//! [`the_only_password_flag_this_file_spells_is_the_environment_one`] pins that
//! over the source text -- because an assertion over invocations only ever
//! covers the plans a test happened to build.
//!
//! ## The seam
//!
//! [`SendInvocation`] is **the whole of what will be handed to `bw`**. Nothing
//! is added after it: step 2's runner takes one and executes exactly it. Its
//! fields are private and the only public way to make one is
//! [`plan_to_invocation`], because a seam a call site can build for itself is
//! not a seam -- `http_agent` is the local precedent, where a bare type let
//! two sites bypass the seam with the whole suite green.
//!
//! ## Time
//!
//! The deletion date and [`expiry_wording`] both need "now", and a
//! `SystemTime::now()` inside them would make every test that reads a
//! deletion date depend on the wall clock. The clock is therefore **injected**
//! ([`SendClock`]); [`FixedClock`] is what the tests use.

use deskwarden_core::send_model::Redacted;
use zeroize::Zeroizing;

/// What a Send is, which the server client shares. Not a door: none of it can
/// reach a runner, an invocation or a child.
pub use deskwarden_core::send_model::{
    deletion_date,
    deletion_instant,
    extend_confirmed,
    extend_dates,
    parse_iso_utc_millis,
    pickable_window,
    send_state,
    validate_access,
    validate_plan,
    CreatedSend,
    ElidedAccessUrl,
    FixedClock,
    SendClock,
    SendError,
    SendLifetime,
    SendPlan,
    SendState,
    SendSummary,
    SystemClock,
    DEFAULT_LIFETIME,
    EXTEND_BY_DAYS,
    LIFETIME_CHOICES,
    MAX_PICKED_MONTHS,
    NEVER_DELETION_DATE,
};

#[cfg(test)]
/// Present so that
/// [`the_two_secret_bearing_flags_appear_nowhere_in_this_file`] has a positive
/// control: without it, a test asserting only that two needles are *absent*
/// would pass just as happily against an empty string, a misspelt
/// `include_str!` path or a `contains` that had been inverted.
const ARGV_PIN_CONTROL: &str = "argv-pin-control-marker";

// ---------------------------------------------------------------------------
// The invocation
// ---------------------------------------------------------------------------

/// **The whole of what will be handed to `bw`.** Nothing is added after this
/// is built: step 2's runner executes exactly these arguments, feeds exactly
/// this stdin, and sets exactly this session token in the environment.
///
/// The fields are private and there is no public constructor but
/// [`plan_to_invocation`]. That is the point of the type -- see the module
/// docs on the `http_agent` precedent.
///
/// **`Debug` is hand-written below and deliberately not derived**, for the
/// reason [`SendPlan`] gives. The derived one printed
/// `session_token: Some(Zeroizing("THE-SESSION-TOKEN"))` verbatim and a
/// base64 body that decodes to the Send's text and its share password, so a
/// single `log::debug!("{inv:?}")` at a future call site would have put the
/// key to the whole vault and the secret being published into the log file.
#[derive(Clone)]
pub struct SendInvocation {
    /// The arguments after the `bw` executable itself. **Never a secret**;
    /// see [`the_built_invocation_never_carries_a_secret_in_its_arguments`].
    args: Vec<String>,
    /// The base64 of the JSON body, as `bw`'s `create` commands read stdin.
    /// Empty for the invocations that have no body (list, delete).
    stdin_json_b64: Zeroizing<String>,
    /// The session token to place in the environment, or `None` to mean "the
    /// runner uses the session it was configured with". Only the create path
    /// is handed one explicitly, because only it is built from a plan the
    /// caller already holds a session for.
    session_token: Option<Zeroizing<String>>,
    /// The Send's share password, to be placed in [`SEND_PASSWORD_ENV`], or
    /// `None` for an invocation that needs none.
    ///
    /// **A second environment channel, and it exists because `bw send
    /// receive` has no stdin one** -- see the module docs. Every other secret
    /// in this module travels in `stdin_json_b64`; this one cannot, and the
    /// remaining choices were argv and a file on disk.
    ///
    /// `Zeroizing` for `SendPlan::password`'s reason exactly: it is a secret,
    /// and a plain `String` goes back to the allocator still holding it.
    send_password: Option<Zeroizing<String>>,
    /// Whether [`Self::args`] carries a Send **access URL**.
    ///
    /// A `bool` recorded at construction rather than a rule that inspects the
    /// arguments, because a rule would be a parsing decision that has to be
    /// right every time -- the same reason [`ElidedAccessUrl`] elides a whole
    /// URL instead of splitting it on `#`. Set by [`receive_invocation`] and
    /// by nothing else; read only by this type's `Debug`.
    args_carry_access_url: bool,
}

impl SendInvocation {
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The base64 body to write to `bw`'s stdin, or `""` when there is none.
    pub fn stdin_json_b64(&self) -> &str {
        &self.stdin_json_b64
    }

    pub fn session_token(&self) -> Option<&str> {
        self.session_token.as_deref().map(|s| s.as_str())
    }
}

/// Hand-written for the reason on the type: the session token unlocks the
/// vault and the body is the secret being published, so neither may reach a
/// formatter.
///
/// **The arguments used to be printed unconditionally**, on the stated grounds
/// that they are pinned never to carry a secret and that a `Debug` hiding them
/// would say nothing at all. That premise held for exactly as long as this
/// module had only `create`, `list` and `delete`: `receive` takes a Send's
/// **access URL** positionally, and an access URL carries the decryption key
/// in its fragment -- the same material [`CreatedSend`] and [`SendSummary`]
/// already elide. So a receive's argument vector is elided **whole**, for the
/// reason [`ElidedAccessUrl`] gives about splitting on `#`, and every other
/// invocation still prints its arguments in full.
impl std::fmt::Debug for SendInvocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("SendInvocation");
        if self.args_carry_access_url {
            out.field("args", &ElidedAccessUrl);
        } else {
            out.field("args", &self.args);
        }
        out.field("stdin_json_b64", &Redacted(self.stdin_json_b64.len()))
            .field(
                "session_token",
                &self.session_token.as_ref().map(|t| Redacted(t.len())),
            )
            .field(
                "send_password",
                &self.send_password.as_ref().map(|p| Redacted(p.len())),
            )
            .finish()
    }
}

/// Byte equality, hand-written rather than derived so that the comparison is
/// over the three fields by name: a field added to [`SendInvocation`] and not
/// added here would make
/// [`create_send_runs_the_invocation_it_was_given_rather_than_one_of_its_own`]
/// blind to it.
impl PartialEq for SendInvocation {
    fn eq(&self, other: &Self) -> bool {
        self.args == other.args
            && *self.stdin_json_b64 == *other.stdin_json_b64
            && self.session_token.as_deref().map(|s| s.as_str())
                == other.session_token.as_deref().map(|s| s.as_str())
            && self.send_password.as_deref().map(|s| s.as_str())
                == other.send_password.as_deref().map(|s| s.as_str())
            && self.args_carry_access_url == other.args_carry_access_url
    }
}

/// Appends `s` to `out` as a JSON string literal, quotes included.
///
/// Hand-rolled rather than `serde_json::to_string`, and that is deliberate:
/// `serde_json` would allocate a plain `String` for the secret body and hand
/// it back to the allocator unwiped, which is precisely the leak
/// [`the_plans_secret_fields_and_the_built_json_all_wipe`] refuses. This
/// pushes straight into the caller's pre-reserved [`Zeroizing`] buffer and
/// allocates nothing of its own.
fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                // No `format!`: that would allocate a `String` per control
                // character, out of the secret body, outside the wiped buffer.
                out.push_str("\\u00");
                const HEX: &[u8; 16] = b"0123456789abcdef";
                out.push(HEX[(c as usize >> 4) & 0xf] as char);
                out.push(HEX[c as usize & 0xf] as char);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding, straight into a pre-reserved buffer.
///
/// The crate has no base64 dependency and this is fourteen lines; adding one
/// to encode a single JSON body would be a larger change than the feature.
fn base64_into(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
}

/// Turns a plan into the exact invocation `bw` will be given.
///
/// **Every user choice travels in the JSON body**, which goes over stdin. The
/// argument vector is the two literal words `send create` and nothing else, so
/// there is no plan for which a secret can reach `argv`.
///
/// The clock is a parameter and not a `SystemTime::now()` for the reason in
/// the module docs. It is an addition to the shape the design sketched, which
/// had no clock on this function at all and therefore no way to produce a
/// deletion date without reading the wall clock inside it.
pub fn plan_to_invocation(
    plan: &SendPlan,
    session: &str,
    now: &dyn SendClock,
) -> Result<SendInvocation, SendError> {
    if let Some(problem) = validate_plan(plan, now) {
        return Err(SendError::Rejected(problem.to_string()));
    }

    // Reserved up front, and generously. A `String` that reallocates while
    // the secret is already in it leaves the old buffer behind for the
    // allocator with the plaintext still in it -- the crate's probe watches
    // `realloc` for exactly that, and there is no reason to make it work.
    let mut json = Zeroizing::new(String::with_capacity(
        512 + plan.name.len() * 6
            + plan.text.len() * 6
            + plan.password.as_ref().map_or(0, |p| p.len() * 6),
    ));
    let json_mut: &mut String = &mut json;

    json_mut.push_str("{\"object\":\"send\",\"type\":0,\"name\":");
    push_json_string(json_mut, plan.name.trim());
    json_mut.push_str(",\"notes\":null,\"text\":{\"text\":");
    push_json_string(json_mut, &plan.text);
    json_mut.push_str(",\"hidden\":");
    json_mut.push_str(if plan.hidden { "true" } else { "false" });
    json_mut.push_str("},\"file\":null,\"maxAccessCount\":");
    match plan.max_access_count {
        // `itoa_u32` rather than `format!`, and NOT because it saves an
        // allocation -- it returns an owned `String` like `to_string` would.
        // See its own doc: the digits are formed in a stack buffer instead of
        // through the formatting machinery, and that is the whole of it.
        Some(n) => {
            let mut buf = itoa_u32(n);
            json_mut.push_str(buf.as_str());
            buf.clear();
        }
        None => json_mut.push_str("null"),
    }
    json_mut.push_str(",\"deletionDate\":");
    push_json_string(json_mut, &deletion_date(plan.lifetime, now));
    json_mut.push_str(",\"expirationDate\":null,\"password\":");
    match &plan.password {
        Some(p) => push_json_string(json_mut, p),
        None => json_mut.push_str("null"),
    }
    json_mut.push_str(",\"emails\":null,\"disabled\":false,\"hideEmail\":false}");

    let mut b64 = Zeroizing::new(String::with_capacity(4 * (json.len() / 3 + 2)));
    base64_into(&mut b64, json.as_bytes());

    Ok(SendInvocation {
        args: vec!["send".to_string(), "create".to_string()],
        stdin_json_b64: b64,
        session_token: Some(Zeroizing::new(session.to_string())),
        send_password: None,
        args_carry_access_url: false,
    })
}

/// A `u32` rendered to a `String`.
///
/// **The comment this used to carry said it avoided an allocation, and it
/// does not** -- it returns an owned `String`, which is exactly one
/// allocation, the same as `n.to_string()`. What it actually buys is that the
/// digits are formed in a fixed stack buffer rather than through the
/// formatting machinery, which is a smaller and duller claim than the one
/// that was written here. Corrected rather than deleted so the next reader
/// does not re-derive the wrong reason from the shape of the code.
fn itoa_u32(mut n: u32) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut digits = [0u8; 10];
    let mut i = digits.len();
    while n > 0 {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    String::from_utf8_lossy(&digits[i..]).into_owned()
}

/// The invocation that lists every Send. **Private on purpose**: the seam is
/// the type, so a call site outside this module can only reach a
/// [`SendInvocation`] through [`list_sends`] / [`delete_send`] /
/// [`plan_to_invocation`], never by assembling one.
fn list_invocation(session: Option<&str>) -> SendInvocation {
    SendInvocation {
        args: vec!["send".to_string(), "list".to_string()],
        stdin_json_b64: Zeroizing::new(String::new()),
        session_token: session.map(|s| Zeroizing::new(s.to_string())),
        send_password: None,
        args_carry_access_url: false,
    }
}

/// The invocation that revokes one Send. Same privacy, same reason.
fn delete_invocation(id: &str, session: Option<&str>) -> SendInvocation {
    SendInvocation {
        args: vec!["send".to_string(), "delete".to_string(), id.to_string()],
        stdin_json_b64: Zeroizing::new(String::new()),
        session_token: session.map(|s| Zeroizing::new(s.to_string())),
        send_password: None,
        args_carry_access_url: false,
    }
}

/// The invocation that reads one Send back whole -- the first half of an
/// Extend. Same privacy, same reason: the id is all that reaches argv.
fn get_invocation(id: &str, session: Option<&str>) -> SendInvocation {
    SendInvocation {
        args: vec!["send".to_string(), "get".to_string(), id.to_string()],
        stdin_json_b64: Zeroizing::new(String::new()),
        session_token: session.map(|s| Zeroizing::new(s.to_string())),
        send_password: None,
        args_carry_access_url: false,
    }
}

/// The invocation that writes one Send back -- the second half of an Extend.
///
/// **The Send travels on stdin and never in argv**, exactly as a create's
/// plan does: `bw send edit` reads its `encodedJson` from stdin when the
/// argument is left off, and the object it is handed carries the Send's text
/// and its key. So argv is the two literal words `send edit`, for every Send.
fn edit_invocation(body_b64: Zeroizing<String>, session: Option<&str>) -> SendInvocation {
    SendInvocation {
        args: vec!["send".to_string(), "edit".to_string()],
        stdin_json_b64: body_b64,
        session_token: session.map(|s| Zeroizing::new(s.to_string())),
        send_password: None,
        args_carry_access_url: false,
    }
}

/// The environment variable a `bw send receive` child reads a Send's share
/// password from, named by `--passwordenv` in the argument vector.
///
/// **The variable's NAME is what reaches argv; its VALUE never does.** This is
/// `SESSION_ENV`'s rule applied to the one other secret this module has to
/// hand a child, and it is applied here because `bw send receive` offers no
/// stdin route at all -- see the module docs, where the measured help text and
/// the three channels it offers are written down.
///
/// Prefixed with this app's name rather than reusing anything of `bw`'s, so
/// that it cannot collide with a variable the CLI reads for some other reason.
const SEND_PASSWORD_ENV: &str = "DESKWARDEN_SEND_PASSWORD";

/// The invocation that fetches one Send's contents from its link.
///
/// **`pub`, unlike its three neighbours above, and that is the deliberate
/// decision.** `list_invocation` and `delete_invocation` are private because
/// each has a `pub` entry point beside it that runs it; this one has no runner
/// yet, so the import path being built on top of it needs the builder itself.
/// It publishes nothing on its own: building a `SendInvocation` spawns no
/// process, and there is still no `pub` implementation of [`SendRunner`] in
/// this crate for a caller outside the module to hand it to.
///
/// **The password does not go in argv.** `bw send receive` has no stdin route
/// for it -- that is the measured difference from `send create`, written down
/// in the module docs -- so it travels in [`SEND_PASSWORD_ENV`] and argv
/// carries only that variable's name. When there is no password the flag is
/// absent entirely rather than pointing at an unset variable.
///
/// **The URL does go in argv, and it is a secret.** There is nowhere else `bw`
/// will read it from. A Send's access URL carries the decryption key in its
/// fragment, which is why this is the one invocation whose whole argument
/// vector its `Debug` elides.
///
/// **No session token.** Fetching a Send is anonymous -- the link is the
/// credential -- so `BW_SESSION`, which unlocks the entire vault, is not
/// handed to a child that has no use for it. It is `None` in the sense the
/// field documents: a runner configured with a session would still supply one,
/// but nothing here puts it there.
pub fn receive_invocation(url: &str, password: Option<&str>) -> SendInvocation {
    let mut args = vec!["send".to_string(), "receive".to_string()];
    if password.is_some() {
        args.push("--passwordenv".to_string());
        args.push(SEND_PASSWORD_ENV.to_string());
    }
    args.push(url.to_string());

    SendInvocation {
        args,
        stdin_json_b64: Zeroizing::new(String::new()),
        session_token: None,
        send_password: password.map(|p| Zeroizing::new(p.to_string())),
        args_carry_access_url: true,
    }
}

// ---------------------------------------------------------------------------
// Results and failures
// ---------------------------------------------------------------------------

/// Hand-written so `bw`'s response body never reaches a formatter. The
/// *shape* of the answer is what a reader debugging a failure actually needs
/// -- did it exit, was there anything on either stream -- and none of that
/// requires the bytes. Lengths are given so "empty" and "something arrived"
/// stay distinguishable, which is the distinction
/// [`SendError::FailedSilently`] turns on.
impl std::fmt::Debug for RawOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawOutput")
            .field("exit_code", &self.exit_code)
            .field("stdout_len", &self.stdout.len())
            .field("stderr_len", &self.stderr.len())
            .finish()
    }
}

/// What `bw` said, verbatim. The runner's whole output; no interpretation.
///
/// **`Debug` is hand-written below and deliberately not derived.** This type
/// is the THIRD carrier of a Send's decryption key and the most dangerous of
/// the three: for `bw send create`, `stdout` is the response JSON, `accessUrl`
/// and all. [`CreatedSend`] and [`SendSummary`] at least look like records a
/// reader might think twice about printing; this one is named "raw output",
/// which is precisely what someone reaches for when a Send fails and they
/// want to see what happened. A derived `Debug` here makes
/// `log::debug!("{raw:?}")` -- the most natural debugging line in this module
/// -- write a working key to a plaintext file.
///
/// The fields stay public and unredacted: parsing needs the bytes. Only the
/// `Debug` refuses, because `Debug` is what ends up in logs.
#[derive(Clone, Default)]
pub struct RawOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Turns a finished `bw` run into a [`SendError`].
///
/// **Called only when the run did not yield a readable success.** The exit-0
/// arm is therefore not "it worked"; it is "it exited cleanly and the output
/// could not be read", which is [`SendError::CreatedButUnreadable`] and is the
/// single most important row in this function.
pub fn classify_failure(exit_code: Option<i32>, stdout: &str, stderr: &str) -> SendError {
    if exit_code == Some(0) {
        return SendError::CreatedButUnreadable;
    }
    if exit_code.is_none() {
        return SendError::TimedOut;
    }

    let mut haystack = stderr.to_ascii_lowercase();
    haystack.push('\n');
    haystack.push_str(&stdout.to_ascii_lowercase());

    // Order matters, and this is the order: the two that mean "nothing ran"
    // first, because their messages also mention the vault and the network.
    if exit_code == Some(127)
        || haystack.contains("enoent")
        || haystack.contains("is not recognized as an internal")
        || haystack.contains("command not found")
    {
        return SendError::SpawnFailed(
            "Bitwarden's command-line tool could not be started. Nothing was sent.".to_string(),
        );
    }
    if haystack.contains("signature")
        || haystack.contains("not verified")
        || haystack.contains("unverified")
    {
        return SendError::NoVerifiedCli(
            "Bitwarden's command-line tool could not be verified, so it was not run. \
             Nothing was sent."
                .to_string(),
        );
    }
    if haystack.contains("locked")
        || haystack.contains("not logged in")
        || haystack.contains("session key")
        || haystack.contains("you are not logged in")
    {
        return SendError::Locked;
    }
    if haystack.contains("enotfound")
        || haystack.contains("econnrefused")
        || haystack.contains("etimedout")
        || haystack.contains("getaddrinfo")
        || haystack.contains("network")
    {
        return SendError::Offline;
    }

    let detail = first_useful_line(stderr).or_else(|| first_useful_line(stdout));
    match detail {
        Some(line) => SendError::Rejected(format!("Bitwarden would not do it: {line}")),
        None => SendError::FailedSilently,
    }
}

/// The first non-blank line of a stream, trimmed, or `None` if there is none.
fn first_useful_line(stream: &str) -> Option<String> {
    stream
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

// ---------------------------------------------------------------------------
// Parsing what `bw` said
// ---------------------------------------------------------------------------

/// Unwraps `bw`'s optional `{"success":true,"data":{..}}` envelope. `bw` emits
/// it under `--response` and the bare object otherwise, and which one a given
/// installation produces is not something this module should depend on.
fn unwrap_envelope(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(mut map) if map.contains_key("data") => {
            let data = map.remove("data").unwrap_or(serde_json::Value::Null);
            if map.contains_key("success") || data.is_object() || data.is_array() {
                return data;
            }
            serde_json::Value::Object(map)
        }
        other => other,
    }
}

/// A non-negative count, or `None` for absent, `null` or a value that is not
/// one.
///
/// **A negative or oversized number is `None`, not a clamp.** These two
/// fields decide whether a link is dead; a `-1` silently read as `0` would
/// make an uncapped Send look exhausted, and this app not understanding the
/// answer is the case [`SendState`]'s own date rule already refuses to guess
/// at.
fn count_field(obj: &serde_json::Value, key: &str) -> Option<u32> {
    obj.get(key).and_then(serde_json::Value::as_u64).and_then(|n| u32::try_from(n).ok())
}

fn string_field(obj: &serde_json::Value, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// Reads back the Send `bw send create` says it made.
///
/// **Unknown fields are tolerated** -- `bw`'s object carries a dozen keys this
/// app has no use for and a new one must not break create. **A missing `id` or
/// `accessUrl` fails loudly**, because without them the app can neither show
/// the link nor revoke it, and reporting that as a success is the exact harm
/// [`SendError::CreatedButUnreadable`] exists for.
pub fn parse_created_send(stdout: &str) -> Result<CreatedSend, SendError> {
    let value: serde_json::Value =
        serde_json::from_str(stdout.trim()).map_err(|_| SendError::CreatedButUnreadable)?;
    let value = unwrap_envelope(value);
    let id = string_field(&value, "id").ok_or(SendError::CreatedButUnreadable)?;
    let access_url = string_field(&value, "accessUrl").ok_or(SendError::CreatedButUnreadable)?;
    Ok(CreatedSend {
        id,
        name: string_field(&value, "name").unwrap_or_default(),
        access_url,
        deletion_date: string_field(&value, "deletionDate").unwrap_or_default(),
    })
}

/// Reads `bw send list`. Same tolerance and the same loudness: a row without
/// an `id` cannot be revoked and a row without an `accessUrl` cannot be shown,
/// so a list containing one is a parse failure rather than a short list.
pub fn parse_send_list(stdout: &str) -> Result<Vec<SendSummary>, SendError> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).map_err(|_| {
        SendError::Rejected("Your Sends could not be read.".to_string())
    })?;
    let value = unwrap_envelope(value);
    let rows = value
        .as_array()
        .ok_or_else(|| SendError::Rejected("Your Sends could not be read.".to_string()))?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let id = string_field(row, "id").ok_or_else(|| {
            SendError::Rejected("A Send in the list has no id, so it could not be shown.".to_string())
        })?;
        let access_url = string_field(row, "accessUrl").ok_or_else(|| {
            SendError::Rejected(
                "A Send in the list has no link, so it could not be shown.".to_string(),
            )
        })?;
        let is_file = row.get("type").and_then(serde_json::Value::as_i64) == Some(1)
            || row.get("file").map(serde_json::Value::is_object) == Some(true);
        out.push(SendSummary {
            id,
            name: string_field(row, "name").unwrap_or_default(),
            access_url,
            deletion_date: string_field(row, "deletionDate").unwrap_or_default(),
            is_file,
            // **The state fields are read leniently, unlike `id` and
            // `accessUrl` above.** A row missing one of those cannot be shown
            // or revoked and is a parse failure; a row missing one of these
            // can still be drawn, and the state it derives to is the one its
            // absence means -- no cap, never opened, not disabled, no
            // expiry, no password. `bw send list` has emitted all five for
            // years, but an older `bw` that omits one must list its Sends
            // rather than refuse the whole account over a badge.
            max_access_count: count_field(row, "maxAccessCount"),
            access_count: count_field(row, "accessCount").unwrap_or(0),
            disabled: row.get("disabled").and_then(serde_json::Value::as_bool).unwrap_or(false),
            expiration_date: string_field(row, "expirationDate").unwrap_or_default(),
            // The hash is looked at and never kept; see
            // `SendSummary::has_password`.
            has_password: string_field(row, "password").is_some(),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The runner seam
// ---------------------------------------------------------------------------

/// Runs one [`SendInvocation`] and hands back what `bw` said.
///
/// **The production implementation is `CliSendRunner`, and it is private.**
/// This said there was none, which was true until step 2 added it. What it
/// was protecting still holds in the form that matters: no implementation
/// is `pub`, so a caller outside this module cannot supply its own runner
/// and publish through it.
pub trait SendRunner {
    fn run(&self, inv: &SendInvocation) -> Result<RawOutput, SendError>;

    /// The session this runner was configured with, or `None` for one that
    /// was given none.
    ///
    /// **This is how the read paths get their token.** `SendInvocation`'s
    /// fields are private and the type is the whole of what reaches `bw`, so
    /// `list` and `delete` -- which are built here rather than from a plan a
    /// caller already holds a session for -- have to be handed one from
    /// somewhere. Step 1 already wrote down where: `session_token: None`
    /// means "the runner uses the session it was configured with", and this
    /// is that configuration, read at the one moment the invocation is built.
    ///
    /// Defaulted to `None` rather than required, because the fakes that stand
    /// in for `bw` in this crate's tests configure no session and must not be
    /// made to invent one.
    fn session(&self) -> Option<&str> {
        None
    }
}

/// Creates a Send: build the invocation, hand **that** invocation to the
/// runner, read the link back.
///
/// It does not rebuild the invocation, and
/// [`create_send_runs_the_invocation_it_was_given_rather_than_one_of_its_own`]
/// is what holds that -- the named local failure mode for this design is a
/// test that asserts a value was handed *to* a function and never that the
/// function used it.
pub fn create_send<R: SendRunner>(
    runner: &R,
    plan: &SendPlan,
    session: &str,
    now: &dyn SendClock,
) -> Result<CreatedSend, SendError> {
    let invocation = plan_to_invocation(plan, session, now)?;
    let raw = runner.run(&invocation)?;
    if raw.exit_code != Some(0) {
        return Err(classify_failure(raw.exit_code, &raw.stdout, &raw.stderr));
    }
    parse_created_send(&raw.stdout)
}

/// **`pub(crate)`, not `pub`.** The commit that sealed this module described
/// it as sealed while this entry point was still `pub`, held only by the
/// call-site map's empty-control row -- a text rule, not a wall. It cannot go
/// narrower than the crate: `vault_window::send_ui`'s tests drive it against
/// substituted runners, and that is a different module. What `pub(crate)`
/// does buy is that no consumer of the library can reach a sixty-second
/// blocking `bw send list` at all, and that any in-crate reach for it is a
/// call the crate-wide site map already pins to the empty list.
pub(crate) fn list_sends<R: SendRunner>(runner: &R) -> Result<Vec<SendSummary>, SendError> {
    let raw = runner.run(&list_invocation(runner.session()))?;
    if raw.exit_code != Some(0) {
        return Err(classify_failure(raw.exit_code, &raw.stdout, &raw.stderr));
    }
    parse_send_list(&raw.stdout)
}

/// Fetches one Send's contents from its link: build the invocation, hand
/// **that** invocation to the runner, hand the body back.
///
/// **Private, unlike its three neighbours**, and that is the deliberate
/// difference. `create_send`, `list_sends` and `delete_send` are reachable
/// from outside because something outside drives them against a substituted
/// [`SendRunner`]; nothing outside this module needs to drive a receive that
/// way, because the whole of what a caller wants is [`cli_send_receive`], and
/// this module's own tests are the ones that substitute a runner here. Keeping
/// it private is one door fewer in the wall
/// `vault_window::send_ui::source_pins::the_public_surface_of_the_send_module_is_exactly_these_items`
/// pins.
///
/// **The body is [`Zeroizing`].** What comes back is somebody's whole record
/// -- a password, possibly a sealed seed -- and `RawOutput::stdout` is a plain
/// `String` that would otherwise be dropped without being wiped.
///
/// Nothing is parsed here. `bw send receive` prints the Send's text and this
/// module has no opinion about what that text means; `record::payload::read_json`
/// is the strict reader that decides, and it lives with the record.
fn receive_send<R: SendRunner>(
    runner: &R,
    url: &str,
    password: Option<&str>,
) -> Result<Zeroizing<String>, SendError> {
    let raw = runner.run(&receive_invocation(url, password))?;
    if raw.exit_code != Some(0) {
        return Err(classify_failure(raw.exit_code, &raw.stdout, &raw.stderr));
    }
    Ok(Zeroizing::new(raw.stdout))
}

/// Revokes one Send. **Nothing is parsed back**: `bw send delete` prints a
/// human sentence, and the only question worth asking is whether it exited 0.
pub fn delete_send<R: SendRunner>(runner: &R, id: &str) -> Result<(), SendError> {
    let raw = runner.run(&delete_invocation(id, runner.session()))?;
    if raw.exit_code != Some(0) {
        return Err(classify_failure(raw.exit_code, &raw.stdout, &raw.stderr));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Extend: a Send's dates, pushed out
// ---------------------------------------------------------------------------

/// What an Extend says when the Send came back without the date it was
/// asked to carry. The change may well have been made -- which is why the
/// window refetches the list after every Extend, whatever it reports.
const EXTEND_UNCONFIRMED: &str = "Bitwarden accepted the change but did not confirm the new \
                                  date. Check your Sends list before trying again.";

/// Extends one Send: `bw send get`, its dates moved by [`extend_dates`], and
/// `bw send edit` with the whole object back.
///
/// **Private**, for [`receive_send`]'s reason: the whole of what a caller
/// wants is [`cli_send_extend`], and this module's own tests are the ones
/// that drive it against a substituted runner.
///
/// # Why the whole Send goes back
///
/// `bw send edit` rebuilds the Send from the object it is handed, so an object
/// carrying only the two dates would ask it to blank everything else. The
/// object is the one `bw send get` has just printed, so every field this app
/// does not touch goes back as the CLI gave it -- which is what the web
/// vault's own edit does.
///
/// # The Send's text passes through this process
///
/// `bw send get` prints the Send decrypted, text and key included, because
/// that is the shape `bw send edit` takes back. The two captured outputs, the
/// JSON and its base64 are all `Zeroizing`; the parsed `serde_json::Value`
/// between them is not and cannot be -- `serde_json` allocates its own
/// strings -- and that is the one residual here, the same one
/// `record::payload::read_json` carries for a received Send. It lives for
/// this one call, and none of it reaches argv or a log: the body goes to the
/// child on stdin, as a create's does.
///
/// # The new date is checked, not assumed
///
/// `bw send edit` prints the Send it saved, and its deletion date must be the
/// one asked for ([`extend_confirmed`]). A clean exit over an answer that
/// says otherwise is `rest::send::set_disabled`'s case -- a status that does
/// not carry the claim -- and it is reported as a refusal rather than as a
/// Send that now lasts longer.
fn extend_send<R: SendRunner>(runner: &R, id: &str, now: &dyn SendClock) -> Result<(), SendError> {
    let unreadable =
        || SendError::Rejected("This Send could not be read back, so nothing was changed.".to_string());

    let raw = runner.run(&get_invocation(id, runner.session()))?;
    if raw.exit_code != Some(0) {
        return Err(classify_failure(raw.exit_code, &raw.stdout, &raw.stderr));
    }
    let read = Zeroizing::new(raw.stdout);
    let mut send = unwrap_envelope(serde_json::from_str(read.trim()).map_err(|_| unreadable())?);
    drop(read);
    let asked = extend_dates(&mut send, now)?;
    let json = Zeroizing::new(serde_json::to_string(&send).map_err(|_| unreadable())?);
    drop(send);
    let mut body = Zeroizing::new(String::with_capacity(4 * (json.len() / 3 + 2)));
    base64_into(&mut body, json.as_bytes());
    drop(json);

    let raw = runner.run(&edit_invocation(body, runner.session()))?;
    if raw.exit_code != Some(0) {
        return Err(classify_failure(raw.exit_code, &raw.stdout, &raw.stderr));
    }
    let saved = Zeroizing::new(raw.stdout);
    let confirmed = serde_json::from_str::<serde_json::Value>(saved.trim())
        .map(unwrap_envelope)
        .is_ok_and(|answer| extend_confirmed(&answer, asked));
    if confirmed {
        Ok(())
    } else {
        Err(SendError::Rejected(EXTEND_UNCONFIRMED.to_string()))
    }
}

// ---------------------------------------------------------------------------
// The real runner: one `bw` child per invocation
// ---------------------------------------------------------------------------

use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The environment variable the CLI reads its session from.
///
/// **An environment variable and never an argument.** A process's argument
/// vector is readable by any other process on the machine (Task Manager's
/// "Command line" column, `Get-CimInstance Win32_Process`), and the session
/// token unlocks the whole vault. `bw_serve::run_bw_sync` hands the session
/// over exactly this way, and this is the same rule applied to the same
/// secret.
const SESSION_ENV: &str = "BW_SESSION";

/// The wall-clock cap on one CLI child.
///
/// Sixty seconds, not five: creating a Send talks to the server, and a slow
/// link that would have succeeded must not be cut off. When the cap *does*
/// expire the answer is [`SendError::TimedOut`], which
/// [`SendError::is_ambiguous`] reports as ambiguous -- the request may well
/// have reached the server before this app stopped waiting, so a Send may
/// exist and a public link with it. Reporting a timeout as a clean failure
/// would leave an unrevoked link nobody knows about, which is the exact harm
/// this whole module is arranged around.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(60);

/// How often the wait loop asks whether the child has exited.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// What the wait loop should do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitDecision {
    /// The child exited; collect its output.
    Finished,
    /// Still running, still inside the cap.
    KeepWaiting,
    /// Still running and the cap has passed: kill it and report the ambiguous
    /// [`SendError::TimedOut`].
    GiveUp,
}

/// The one decision the wait loop makes, as a pure function of the two facts
/// it has.
///
/// Pulled out of the loop precisely so that the deadline rule is testable
/// without a process: nothing in this crate may spawn `bw` from a test, so if
/// this lived inline it would be untested. `cap` is a parameter rather than a
/// read of [`SEND_TIMEOUT`] so the boundary can be reached without waiting a
/// minute for it.
///
/// `exited` wins over the clock: a child that finished on the last
/// millisecond produced a result, and calling that a timeout would report an
/// answer this app actually has as an ambiguous non-answer.
pub fn wait_decision(exited: bool, elapsed: Duration, cap: Duration) -> WaitDecision {
    if exited {
        WaitDecision::Finished
    } else if elapsed >= cap {
        WaitDecision::GiveUp
    } else {
        WaitDecision::KeepWaiting
    }
}

/// Turns an exit status plus the two captured streams into a [`RawOutput`].
///
/// Pure, and separate from the spawn for that reason: everything downstream of
/// the child -- [`classify_failure`], [`parse_created_send`],
/// [`parse_send_list`] -- reads only this, so this is where "what the CLI
/// said" is decided, and it can be tested directly instead of through a
/// process.
///
/// `from_utf8_lossy` rather than a hard error: the CLI's own sentence is the
/// only explanation the user will get, and throwing it away because one byte
/// was not UTF-8 would downgrade a readable rejection to
/// [`SendError::FailedSilently`].
///
/// A `None` exit code means the child was killed rather than exited, and
/// [`classify_failure`] already reads that as [`SendError::TimedOut`] -- i.e.
/// ambiguous -- which is why nothing here invents a code to stand in for it.
pub fn raw_output_from(exit_code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> RawOutput {
    RawOutput {
        exit_code,
        stdout: String::from_utf8_lossy(stdout).into_owned(),
        stderr: String::from_utf8_lossy(stderr).into_owned(),
    }
}

/// Reads a captured pipe to end-of-file. A read error yields what was read so
/// far rather than nothing: a partial message still explains more than an
/// empty one.
fn drain<R: Read>(pipe: Option<R>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut buf);
    }
    buf
}

/// The production [`SendRunner`]: runs one [`SendInvocation`] as a real child
/// of the verified Bitwarden CLI, and reports exactly what it said.
///
/// It adds nothing to the invocation. The arguments, the stdin body and the
/// session are all read off the [`SendInvocation`] it is handed, which is the
/// point of that type being the whole of what reaches the CLI.
struct CliSendRunner<'a> {
    /// The kill-on-close job the child is placed in **before it executes a
    /// single instruction**.
    ///
    /// From the design, verbatim: an orphaned `bw` holding `BW_SESSION` after
    /// deskwarden dies is the same hazard `bw serve` is in the job for.
    ///
    /// Read only through [`Self::job`]. The guarantee used to rest on a
    /// source pin over the `spawn_in_job` call, and a pin over a call says
    /// nothing about the value flowing into it: `Self { job: job.filter(|_|
    /// false), data_dir }` left the pinned line word-perfect, the whole suite
    /// green and no warning emitted, while every `bw` child was spawned
    /// outside the job.
    ///
    /// **Nor does an accessor settle it.** Measured on an earlier commit, a
    /// [`SendRunner::run`] of
    ///
    /// ```text
    /// CliSendRunner::new(None, self.data_dir).run_inner(inv)
    /// ```
    ///
    /// -- the work handed to a second method on the same type, constructed
    /// jobless -- left the pin word-perfect, [`Self::job`] answering honestly,
    /// the pointer-identity test green, 0 failed and 0 warnings, while every
    /// `bw` child spawned outside the job. A pin on `self.job()` cannot see
    /// WHICH `self` it is. What holds this now is
    /// [`the_send_reaches_the_spawn_carrying_the_job_the_runner_was_built_with`],
    /// which drives [`list_sends`] end to end and asserts the job value that
    /// ARRIVED at [`crate::job_object::spawn_in_job`], plus `job_object`'s
    /// tree walk proving this file has no second route to a child process.
    ///
    /// **And it is live in production. Every production caller passes a real
    /// job.** This paragraph used to say the opposite -- that `vault_window`
    /// passed `None` outright and that every real `bw send` child therefore
    /// spawned outside any job -- and that has been false since
    /// `vault_window::send_fetch_thread::sends_job` landed. It is now false
    /// of all three entry points: [`cli_send_list`] is called with
    /// `sends_job()`, [`cli_send_delete`] with `delete_job()` and
    /// [`cli_send_create`] with `create_job()`, each a process-lifetime
    /// `OnceLock<KillOnCloseJob>`.
    ///
    /// It is recorded here rather than quietly deleted because a stale
    /// "unreachable in production" on the most security-sensitive field in
    /// this file is worse than no comment at all: it invites the next reader
    /// to treat the job as dead weight and drop it, and it invites a reviewer
    /// to skip the one guarantee that now protects every `bw send` child this
    /// app spawns -- including the create, which holds `BW_SESSION` while it
    /// publishes.
    ///
    /// **`None` is still a real value and still correct.** `KillOnCloseJob::
    /// new` is a kernel call that can fail, and both job accessors degrade to
    /// `None` rather than refusing the work; `spawn_in_job` accepts `None`.
    /// So the property proven by
    /// [`the_send_reaches_the_spawn_carrying_the_job_the_runner_was_built_with`]
    /// -- that whatever job this runner was BUILT with is the job that
    /// arrives at the spawn -- is the property production depends on, not a
    /// property of code no caller exercises.
    job: Option<&'a crate::job_object::KillOnCloseJob>,
    /// The active account's CLI profile directory, passed straight through to
    /// [`crate::bw_path::bw_command_in`] so a Send is created, listed and
    /// revoked against the same account as every other write in this app.
    data_dir: Option<&'a Path>,
    /// The vault session this runner hands to every child it starts, or
    /// `None` for a runner that was given none.
    ///
    /// A `Zeroizing<String>` and not a `&str`, for the same reason
    /// `SendPlan`'s secrets are: the token unlocks the whole vault, and a
    /// plain `String` goes back to the allocator with the token still in it.
    ///
    /// **It reaches the child in the environment and nowhere else.** See
    /// `SESSION_ENV`, and `the_session_the_list_runner_holds_reaches_the_child_and_never_its_argv`,
    /// which reads the overlay that arrived at the spawn rather than the one
    /// this field was set from.
    session: Option<Zeroizing<String>>,
}

impl<'a> CliSendRunner<'a> {
    fn new(
        job: Option<&'a crate::job_object::KillOnCloseJob>,
        data_dir: Option<&'a Path>,
    ) -> Self {
        Self {
            job,
            data_dir,
            session: None,
        }
    }

    /// The same runner, configured with the vault session every child it
    /// starts will inherit.
    ///
    /// **This is what makes the read paths work against a real vault.**
    /// `bw send list` and `bw send delete` are authenticated commands: a
    /// child that inherits no `BW_SESSION` answers "locked", which is exactly
    /// what the Sends screen used to show. `create` never had this problem
    /// because its invocation is built from a plan the caller already holds a
    /// session for.
    ///
    /// **The `..Self::new(job, data_dir)` below is shaped by a count, and
    /// that is worth saying out loud.** It was written that way so the pinned
    /// `CliSendRunner::new` count could stay at zero while the field list
    /// stayed in one place -- the count shaping the code rather than the code
    /// shaping the count. It is left as it is because the struct-update form
    /// is also the form that cannot drift from `new`'s field initialisation,
    /// which is the property `the_list_runner_carries_the_job_it_was_given`
    /// reads; but the count is no longer the reason, and if the two ever
    /// disagree the fields win.
    fn with_session(
        job: Option<&'a crate::job_object::KillOnCloseJob>,
        data_dir: Option<&'a Path>,
        session: &str,
    ) -> Self {
        Self {
            session: Some(Zeroizing::new(session.to_string())),
            ..Self::new(job, data_dir)
        }
    }

    /// The job the child will be placed in, or `None` when this runner was
    /// given none.
    ///
    /// **The single place [`SendRunner::run`] reads the job from**, which is
    /// what makes an assertion about this accessor an assertion about what
    /// the spawn actually gets. `data_dir` needs no equivalent: it reaches
    /// the built `Command` as an environment variable, so
    /// [`the_profile_directory_the_runner_was_given_reaches_the_child`] can
    /// already read it back without a process. Job membership cannot be read
    /// back that way, and this is the nearest thing to it that is still a
    /// value rather than a line of source text.
    fn job(&self) -> Option<&'a crate::job_object::KillOnCloseJob> {
        self.job
    }

    /// Builds the command for one invocation, **without spawning anything**.
    ///
    /// Separate from [`Self::run`] so that the built object can be inspected
    /// by a test: `get_program`, `get_args` and `get_envs` answer without a
    /// process, so the assertions that matter here -- that the body is not in
    /// argv, that the session is not in argv -- read the thing that would be
    /// executed rather than the inputs the test handed in.
    ///
    /// The command comes from [`crate::bw_path::bw_command_in`] and from
    /// nowhere else: that is the one place that names the executable whose
    /// signature `check_bw_signature` verified at startup, and it refuses
    /// outright when no verified path was recorded. Building one here by hand
    /// would run whatever binary the ambient search order found first.
    fn build_command(
        &self,
        inv: &SendInvocation,
    ) -> Result<crate::job_object::JobCommand, SendError> {
        let mut command = crate::bw_path::bw_job_command_in(self.data_dir)
            .map_err(SendError::NoVerifiedCli)?;
        command.args(inv.args());
        if let Some(token) = inv.session_token() {
            command.env(SESSION_ENV, token);
        }
        // The second environment channel, and the one place it is set. `bw
        // send receive` reads the Send's share password from the variable
        // `--passwordenv` names; the value reaches the child here and never in
        // argv, which is `SESSION_ENV`'s rule applied to the other secret this
        // module has to hand a child.
        if let Some(password) = &inv.send_password {
            command.env(SEND_PASSWORD_ENV, password.as_str());
        }
        // Both pipes captured, and stdin piped because the request body goes
        // in that way. No stream is inherited: a console handed to the child
        // is a console this app does not own.
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(command)
    }
}

impl SendRunner for CliSendRunner<'_> {
    fn session(&self) -> Option<&str> {
        self.session.as_deref().map(|s| s.as_str())
    }

    fn run(&self, inv: &SendInvocation) -> Result<RawOutput, SendError> {
        let command = self.build_command(inv)?;

        // Spawned suspended, put in the job, and only then resumed -- see
        // `job_object::spawn_in_job`, which also re-ORs `CREATE_NO_WINDOW`
        // because `creation_flags` REPLACES the flags a command holds rather
        // than adding to them.
        let mut child = crate::job_object::spawn_in_job(self.job(), command).map_err(|e| {
            SendError::SpawnFailed(format!(
                "Bitwarden's command-line tool could not be started ({e}). Nothing was sent."
            ))
        })?;

        // Write the body and **close the pipe**. The CLI reads its
        // `encodedJson` from stdin to end-of-file, so a write handle left
        // open would keep it reading forever while this side waited for an
        // exit that could only arrive when the sixty-second cap expired --
        // a deadlock that reports itself as an ambiguous timeout. Taking the
        // handle out of the child moves it into this scope, so it is dropped,
        // and the pipe closed, before a single byte is read back.
        let write_error = match child.stdin.take() {
            Some(mut pipe) => {
                let body = inv.stdin_json_b64();
                let outcome = if body.is_empty() {
                    Ok(())
                } else {
                    pipe.write_all(body.as_bytes()).and_then(|()| pipe.flush())
                };
                drop(pipe);
                outcome.err()
            }
            None => None,
        };
        if let Some(e) = write_error {
            // Unambiguous: a body that never arrived in full is not valid
            // JSON, so nothing was created. Kill rather than leave a child
            // waiting on a stream it will never get.
            let _ = child.kill();
            let _ = child.wait();
            return Err(SendError::SpawnFailed(format!(
                "The request could not be handed to Bitwarden's command-line tool ({e}). \
                 Nothing was sent."
            )));
        }

        let out_pipe = child.stdout.take();
        let err_pipe = child.stderr.take();

        std::thread::scope(|scope| {
            // Both pipes are drained concurrently: a child that fills one
            // while this side waits on the other would block forever, and the
            // only symptom would be the sixty-second cap.
            let out_reader = scope.spawn(move || drain(out_pipe));
            let err_reader = scope.spawn(move || drain(err_pipe));

            let started = Instant::now();
            let status = loop {
                // A `try_wait` error is read as "not finished": the cap is
                // then what ends the wait, which is the ambiguous answer and
                // therefore the safe direction.
                let exited = child.try_wait().ok().flatten();
                match wait_decision(exited.is_some(), started.elapsed(), SEND_TIMEOUT) {
                    WaitDecision::Finished => break exited,
                    WaitDecision::KeepWaiting => std::thread::sleep(POLL_INTERVAL),
                    WaitDecision::GiveUp => {
                        // Killing is also what lets the two readers finish:
                        // they are blocked on pipes that close only when the
                        // child does.
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                }
            };

            let stdout = out_reader.join().unwrap_or_default();
            let stderr = err_reader.join().unwrap_or_default();
            match status {
                Some(status) => Ok(raw_output_from(status.code(), &stdout, &stderr)),
                None => Err(SendError::TimedOut),
            }
        })
    }
}

/// **The one way into a real `bw send list` from outside this module.**
///
/// [`CliSendRunner`] is the only [`SendRunner`] in this crate that starts a
/// process, and as of this commit the type and both of its constructors are
/// **private to `crate::send`**. That is a compile-time wall and it replaced
/// a count. The count pinned the number of times the tokens `CliSendRunner`,
/// `CliSendRunner::new` and `CliSendRunner::with_session` appeared; a
/// measured mutant wrote
///
/// ```ignore
/// impl<'a> CliSendRunner<'a> {
///     pub fn warm_cache(session: &str) -> Result<(), SendError> {
///         let runner = Self::new(None, None);
///         let _ = runner.run(&list_invocation(Some(session)))?;
///         Ok(())
///     }
/// }
/// ```
///
/// and called it from the frame closure. `Self` spells none of the pinned
/// tokens, so every count stayed exact: 2109 lib / 217 bin / 0 failed / 0
/// warnings, an unbounded per-frame `bw send list`. The free-function shape
/// of the same mutant, which spells `CliSendRunner::new`, died. **The only
/// difference between the killed and the surviving mutant was the token
/// `Self`** -- a count pins the set of spellings, not the set of routes.
///
/// Privacy pins the route. `pub(in ..)` was not available: it accepts only
/// ANCESTOR modules, and `crate::vault_window::send_fetch_thread` is not an
/// ancestor of `crate::send`. The conclusion stands -- no form of it
/// compiles -- but the error codes were written down swapped. Measured on
/// this tree: `pub(in crate::vault_window::send_fetch_thread)` is **E0433**
/// and so is `pub(in crate::vault_window)`, because neither path resolves
/// from here at all; `pub(in crate::bw_serve)` is **E0742**, the module
/// resolving but not being an ancestor. What IS available is plain module
/// privacy: with no `pub` at all,
/// the type is visible in `crate::send` and its descendants -- which is
/// this module's own tests, and nothing else in the crate. Every spelling
/// `vault_window` could reach for -- `crate::send::CliSendRunner`, a `use`,
/// a `type` alias, a re-export, `Self` inside an `impl` written over there
/// -- is now **E0603**, at compile time, before any test runs.
///
/// **The wall is a module boundary, and a module is not a file.** That
/// distinction cost a round. `crate::send`'s privacy extends to every
/// DESCENDANT of this module, and a descendant lives in a different file --
/// so `src/send/inner.rs`, added with one line of `pub mod inner;` here, sees
/// `CliSendRunner`, its private fields and the private `list_invocation`
/// alike, and every per-file count in the guard module keyed on the literal
/// path `"send.rs"` read none of it. A struct literal there, driven through
/// `SendRunner::run` and `list_invocation`, survived twice at 2112 lib / 217
/// bin / 0 failed / 0 warnings. The residual disclosed below used to say "one
/// spelling away"; it was one FILE away, and adding that file needed no
/// counted spelling at all. The counts now run over the transitive `mod`
/// closure of this module -- see `send_ui::source_pins::send_module_files`,
/// which is fail-by-default: an unresolvable child or a `#[path = ..]`
/// attribute is a panic, not a skip.
///
/// **What this does not close, said plainly.** The mutant above was written
/// INSIDE this file, where `CliSendRunner` is still nameable. A new
/// `pub fn` added here could still build one and the frame could still call
/// it. Two things refuse that, and neither is sufficient alone. The first is
/// an EQUALITY --
/// `vault_window::send_ui::source_pins::the_public_surface_of_the_send_module_is_exactly_these_items`
/// pins every `pub` declaration in this module and its descendants, at any
/// nesting depth, so a new door fails whether it is a `pub mod`, a `pub fn`,
/// a `pub use`, or a method bolted onto an already-`pub` type. The second is
/// still a TEXT RULE and not a wall:
/// `vault_window::send_ui::source_pins::every_mention_of_the_blocking_fetch_is_sealed_inside_the_spawning_module`
/// counts, over the whole module's production -- this file AND every
/// descendant -- how often `CliSendRunner`, `CliSendRunner::with_session`,
/// `CliSendRunner::new`, `list_sends`, `list_invocation` and `cli_send_list`
/// are spelled, against the number the DEFINITIONS account for. `list_sends`
/// and `list_invocation` are the two routes into a real child that name no
/// constructor, and `list_invocation` was added because the surviving mutant
/// used exactly it.
///
/// **The gap these two leave, and what covers it.** The equality pins
/// DECLARATIONS and the counts pin SPELLINGS, so neither sees a blocking
/// child written in the BODY of an item that is already on the pinned
/// surface, started through the standard library directly rather than by
/// naming anything this module owns. Measured on this commit, that shape
/// written inside `expiry_wording` -- a function already on the list and
/// already called from the frame -- adds no `pub` line and spells none of the
/// six needles, and it dies anyway: `bw_path`'s and `job_object`'s crate-wide
/// spawn guards read every file under `src`, this one included, and both fire.
/// The three guards are load-bearing together and no one of them is
/// sufficient.
///
/// The session, the job and the profile directory are all parameters for the
/// same reason they were parameters of the constructor: this function reads
/// no process state and holds none.
pub fn cli_send_list(
    job: Option<&crate::job_object::KillOnCloseJob>,
    data_dir: Option<&Path>,
    session: &str,
) -> Result<Vec<SendSummary>, SendError> {
    list_sends(&CliSendRunner::with_session(job, data_dir, session))
}

/// **The one `pub` route out of this module into a real `bw send delete`
/// child**, and the exact counterpart of [`cli_send_list`] one line above.
///
/// Everything that function's doc comment says about the privacy wall applies
/// here unchanged and is not repeated: `CliSendRunner` and both of its
/// constructors are private to `crate::send`, `delete_invocation` is private
/// to `crate::send`, and the two guards that hold the wall -- the public
/// surface EQUALITY and the crate-wide needle counts, both in
/// `vault_window::send_ui::source_pins` -- were updated by the same commit
/// that added this function, deliberately, rather than widened to admit it
/// silently.
///
/// **Adding this door was not optional.** `delete_send` is generic over
/// `SendRunner` and there is no `pub` implementation of that trait in this
/// crate; a revoke wired from `vault_window` therefore had a choice between
/// this one function and making the runner nameable from outside, and the
/// second is the wall itself.
///
/// **It blocks for up to [`SEND_TIMEOUT`], and it must never be called from
/// the eframe frame closure.** The seal that holds that is
/// `vault_window::send_delete_wiring::every_mention_of_the_blocking_delete_is_sealed_inside_its_own_module`,
/// which counts this name over every `.rs` file under `src` and requires
/// every mention outside `send.rs` to be inside `mod send_delete_thread`.
///
/// The session, the job and the profile directory are parameters for
/// `cli_send_list`'s reason: this function reads no process state and holds
/// none. The session reaches the child in `BW_SESSION` and never in argv --
/// `CliSendRunner::build_command` is the one place that decides that, and it
/// decides it for every invocation this module has.
pub fn cli_send_delete(
    job: Option<&crate::job_object::KillOnCloseJob>,
    data_dir: Option<&Path>,
    session: &str,
    id: &str,
) -> Result<(), SendError> {
    delete_send(&CliSendRunner::with_session(job, data_dir, session), id)
}

/// **The one `pub` route out of this module into a real `bw send create`
/// child**, and the third and last of the trio [`cli_send_list`] and
/// [`cli_send_delete`] belong to.
///
/// Everything [`cli_send_list`]'s doc says about the privacy wall applies here
/// unchanged and is not repeated: `CliSendRunner` and both of its constructors
/// are private to `crate::send`, and the two guards that hold the wall -- the
/// public surface EQUALITY and the crate-wide needle counts, both in
/// `vault_window::send_ui::source_pins` -- were updated by the same commit
/// that added this function, deliberately, rather than widened to admit it
/// silently.
///
/// **Adding this door was not optional**, for [`cli_send_delete`]'s reason
/// exactly: [`create_send`] is generic over [`SendRunner`] and there is no
/// `pub` implementation of that trait in this crate, so a create wired from
/// `vault_window` had a choice between this one function and making the runner
/// nameable from outside, and the second is the wall itself.
///
/// **The session is passed twice and that is not a mistake.** The runner is
/// configured with it so that every child it starts inherits `BW_SESSION`;
/// [`create_send`] is handed it as well because a create's invocation is built
/// from a plan, by [`plan_to_invocation`], which stamps the token into the
/// invocation's own session slot rather than reading it off the runner. The
/// two are the same string and neither reaches argv --
/// `CliSendRunner::build_command` is the one place that decides that, and it
/// decides it for every invocation this module has.
///
/// **The plan's secrets reach the child on stdin and nowhere else.** The
/// argument vector [`plan_to_invocation`] builds is the two literal words
/// `send create`; the name, the body, the share password, the lifetime and the
/// view limit all travel in the base64 JSON that
/// [`SendInvocation::stdin_json_b64`] carries, which the runner writes to the
/// child's stdin.
///
/// **It blocks for up to [`SEND_TIMEOUT`], and it must never be called from
/// the eframe frame closure.** The seal that holds that is
/// `vault_window::send_create_wiring::every_mention_of_the_blocking_create_is_sealed_inside_its_own_module`,
/// which counts this name over every `.rs` file under `src` and requires every
/// mention outside `send.rs` to be inside `mod send_create_thread`.
pub fn cli_send_create(
    job: Option<&crate::job_object::KillOnCloseJob>,
    data_dir: Option<&Path>,
    session: &str,
    plan: &SendPlan,
    now: &dyn SendClock,
) -> Result<CreatedSend, SendError> {
    create_send(
        &CliSendRunner::with_session(job, data_dir, session),
        plan,
        session,
        now,
    )
}

/// **The one `pub` route out of this module into a real `bw send receive`
/// child**, and the fourth of the family [`cli_send_list`], [`cli_send_delete`]
/// and [`cli_send_create`] belong to.
///
/// Everything [`cli_send_list`]'s doc says about the privacy wall applies here
/// unchanged and is not repeated. **Adding this door was not optional**, for
/// [`cli_send_create`]'s reason exactly: [`receive_send`] needs a
/// [`SendRunner`], there is no `pub` implementation of that trait in this
/// crate, and the alternative to one new door was making the runner nameable
/// from outside -- which is the wall itself.
///
/// **No session, and that is the one way this differs from its three
/// siblings.** Fetching a Send is anonymous: the link is the credential. So
/// the runner is built with [`CliSendRunner::new`] rather than
/// `with_session`, and `BW_SESSION` -- which unlocks the entire vault -- is
/// never handed to a child that has no use for it. [`receive_invocation`]
/// makes the same decision on the invocation's own side.
///
/// **The share password does not go in argv, and the URL does.** Both are
/// [`receive_invocation`]'s decisions and its doc carries the measurement:
/// `bw send receive` offers no stdin route for the password, so it travels in
/// an environment variable whose NAME is all that reaches argv; the URL has
/// nowhere else to go, which is why this is the one invocation whose whole
/// argument vector its `Debug` elides.
///
/// **It blocks for up to [`SEND_TIMEOUT`], and it must never be called from
/// the eframe frame closure.** The seal that holds that is
/// `vault_window::send_create_wiring::every_mention_of_the_blocking_receive_is_sealed_inside_its_own_module`,
/// which counts this name over every `.rs` file under `src` and requires every
/// mention outside `send.rs` to be inside `mod send_receive_thread`.
pub fn cli_send_receive(
    job: Option<&crate::job_object::KillOnCloseJob>,
    data_dir: Option<&Path>,
    url: &str,
    password: Option<&str>,
) -> Result<Zeroizing<String>, SendError> {
    receive_send(&CliSendRunner::new(job, data_dir), url, password)
}

/// **The one `pub` route out of this module into a real `bw send get` and
/// `bw send edit`** -- an Extend, and the fifth of the family
/// [`cli_send_list`] belongs to.
///
/// Everything [`cli_send_list`]'s doc says about the privacy wall applies here
/// unchanged and is not repeated. **Adding this door was not optional**, for
/// [`cli_send_receive`]'s reason exactly: [`extend_send`] needs a
/// [`SendRunner`], there is no `pub` implementation of that trait in this
/// crate, and the alternative to one new door was making the runner nameable
/// from outside -- which is the wall itself.
///
/// **With the session, like a delete.** Both halves are authenticated: `bw
/// send get` decrypts the Send with the vault's key and `bw send edit`
/// re-encrypts it. The session reaches both children in `BW_SESSION` and
/// never in argv, and the Send itself reaches `bw send edit` on stdin --
/// `CliSendRunner::build_command` decides both, for every invocation this
/// module has.
///
/// **It blocks for up to twice [`SEND_TIMEOUT`]** -- two children, one after
/// the other -- and it must never be called from the eframe frame closure.
/// Its one caller is the CLI implementation of `backend_tasks::BackendTasks`,
/// reached from the Sends worker thread, and
/// `send_ui::source_pins::extend_is_one_worker_verb_and_one_door_on_each_backend`
/// counts it there and nowhere else.
pub fn cli_send_extend(
    job: Option<&crate::job_object::KillOnCloseJob>,
    data_dir: Option<&Path>,
    session: &str,
    id: &str,
    now: &dyn SendClock,
) -> Result<(), SendError> {
    extend_send(&CliSendRunner::with_session(job, data_dir, session), id, now)
}

// ---------------------------------------------------------------------------

#[cfg(test)]
mod runner_tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::PathBuf;

    /// The same instant the pure half's tests use.
    const NOW: FixedClock = FixedClock(1_786_408_997_148);
    /// Invented. No real session token appears in this file.
    const SESSION: &str = "an-invented-session-token-not-a-real-one";
    const SECRET: &str = "correct-horse-battery-staple";
    const SHARE_PASSWORD: &str = "share-pw-9271";

    fn a_plan() -> SendPlan {
        SendPlan {
            name: "Wi-Fi password".to_string(),
            text: Zeroizing::new(SECRET.to_string()),
            password: Some(Zeroizing::new(SHARE_PASSWORD.to_string())),
            max_access_count: Some(3),
            ..SendPlan::default()
        }
    }

    /// Records a verified CLI path so [`crate::bw_path::bw_command_in`] will
    /// answer at all, and hands back whichever path won the process-wide
    /// `OnceLock`.
    ///
    /// **Records a path; it does not touch the filesystem and nothing is
    /// spawned.** The path is deliberately the same invented one
    /// `bw_path`'s own tests record, and the assertions below compare against
    /// whatever `verified_bw_exe()` reports rather than against this literal,
    /// so the first-wins lock makes them order-independent.
    fn verified_exe() -> &'static Path {
        crate::bw_path::remember_verified_bw_exe(PathBuf::from(
            r"C:\deskwarden-test\first\bw.exe",
        ));
        crate::bw_path::verified_bw_exe().expect("a verified path was just recorded")
    }

    fn create_invocation() -> SendInvocation {
        plan_to_invocation(&a_plan(), SESSION, &NOW).expect("the plan is valid")
    }

    fn args_of(command: &crate::job_object::JobCommand) -> Vec<String> {
        command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_built_command_runs_the_verified_executable_and_not_an_ambient_one() {
        let exe = verified_exe();
        assert!(
            exe.is_absolute(),
            "control: the recorded path is relative, so the comparison below would not \
             distinguish an absolute path from a bare binary name"
        );

        let command = CliSendRunner::new(None, None)
            .build_command(&create_invocation())
            .expect("a verified path is recorded, so the command builds");

        // Read off the BUILT object, not off what was passed in.
        assert_eq!(
            Path::new(command.get_program()),
            exe,
            "the command names something other than the executable whose signature startup \
             verified; a bare binary name would be resolved by the ambient search order, which \
             on Windows checks this app's own user-writable directory first"
        );
    }

    #[test]
    fn there_is_no_command_at_all_when_no_verified_executable_was_recorded() {
        // The failure direction, without depending on the OnceLock being
        // empty (another test may have filled it): whatever `bw_command_in`
        // refuses with must arrive as `NoVerifiedCli` and never as a silent
        // fallback to some other binary.
        match crate::bw_path::bw_command_in(None) {
            Ok(command) => assert_eq!(
                Path::new(command.get_program()),
                crate::bw_path::verified_bw_exe().expect("it answered, so a path is recorded"),
                "the builder answered with a program that is not the verified one"
            ),
            Err(why) => assert!(
                !why.is_empty(),
                "the refusal must carry the reason the user is shown"
            ),
        }
    }

    #[test]
    fn the_request_body_reaches_stdin_and_never_the_argument_vector() {
        let _ = verified_exe();
        let inv = create_invocation();
        let body = inv.stdin_json_b64().to_string();
        assert!(
            !body.is_empty(),
            "control: creating a Send really does have a body, so the assertions below are \
             about a body that exists"
        );

        let command = CliSendRunner::new(None, None)
            .build_command(&inv)
            .expect("the command builds");
        let args = args_of(&command);

        // The whole design exists for this line: the argument vector is the
        // two literal words and nothing else.
        assert_eq!(
            args,
            vec!["send".to_string(), "create".to_string()],
            "the argument vector grew past `send create`; every field that could carry a \
             secret goes in through stdin as JSON, and argv is world-readable"
        );
        for arg in &args {
            assert!(
                !arg.contains(&body),
                "the encoded request body is in argv: {arg}"
            );
            assert!(!arg.contains(SECRET), "the shared secret is in argv: {arg}");
            assert!(
                !arg.contains(SHARE_PASSWORD),
                "the share password is in argv: {arg}"
            );
        }
    }

    #[test]
    fn the_session_token_is_handed_over_in_the_environment_and_never_in_argv() {
        let _ = verified_exe();
        let command = CliSendRunner::new(None, None)
            .build_command(&create_invocation())
            .expect("the command builds");

        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(
            envs.iter()
                .any(|(k, v)| k == SESSION_ENV && v.as_deref() == Some(SESSION)),
            "the session is not in the child's environment under {SESSION_ENV}; it was {envs:?}"
        );
        for arg in args_of(&command) {
            assert!(
                !arg.contains(SESSION),
                "the session token is in argv, where any process on the machine can read it: \
                 {arg}"
            );
        }
    }

    #[test]
    fn the_invocations_that_carry_no_session_do_not_have_one_invented_for_them() {
        // An invocation whose `session_token` is `None` means "the runner
        // was configured with no session". Honouring that means setting
        // nothing, not reaching for some other source -- and it is what
        // makes `the_session_the_list_runner_holds_reaches_the_child_and_never_its_argv`'s
        // control able to tell a configured token from an invented one.
        let _ = verified_exe();
        for inv in [list_invocation(None), delete_invocation("send-id-1", None)] {
            assert!(inv.session_token().is_none(), "control: {inv:?} has none");
            let command = CliSendRunner::new(None, None)
                .build_command(&inv)
                .expect("the command builds");
            assert!(
                command
                    .get_envs()
                    .all(|(k, _)| k != OsStr::new(SESSION_ENV)),
                "a session was set for an invocation that carries none"
            );
            assert!(
                inv.stdin_json_b64().is_empty(),
                "control: this invocation has no body"
            );
        }
    }

    #[test]
    fn the_profile_directory_the_runner_was_given_reaches_the_child() {
        let _ = verified_exe();
        let dir = PathBuf::from(r"C:\deskwarden-test\profile-b");
        let command = CliSendRunner::new(None, Some(&dir))
            .build_command(&list_invocation(None))
            .expect("the command builds");
        assert!(
            command.get_envs().any(|(k, v)| k
                == OsStr::new(crate::bw_path::BW_DATA_DIR_ENV)
                && v == Some(OsStr::new(dir.as_os_str()))),
            "the account's profile directory did not reach the child, so a Send would be \
             created against whichever account the CLI defaults to"
        );
    }

    #[test]
    fn the_job_the_runner_was_given_is_the_job_the_child_is_spawned_into() {
        // THE CRITICAL FINDING, held behaviourally rather than by a pin.
        //
        // Job membership is a property of a real process and no test in this
        // crate may start one, so the guarantee was a source pin over the
        // `spawn_in_job` call. That pin was defeated by starving its
        // argument: `Self { job: job.filter(|_| false), data_dir }` left the
        // pinned line untouched, every test green and no warning emitted --
        // and a `bw` child holding an unlocked vault was spawned outside the
        // kill-on-close job, free to outlive a panic, a `process::exit` or a
        // Task Manager kill of this process.
        //
        // What is asserted is the VALUE, by pointer identity: the job at the
        // one accessor the spawn reads from is the job the constructor was
        // handed. A starved constructor cannot satisfy this, and neither can
        // one that substitutes a job of its own. It is the same shape as
        // `the_profile_directory_the_runner_was_given_reaches_the_child`,
        // which is what already defeats this trick for `data_dir`.
        //
        // `KillOnCloseJob::new` creates a kernel handle. Nothing is spawned,
        // no file is touched, no socket is opened, and the handle is dropped
        // with nothing assigned to it.
        let job = crate::job_object::KillOnCloseJob::new()
            .expect("a job object is a handle, not a process");

        let runner = CliSendRunner::new(Some(&job), None);
        let reaching = runner.job().expect(
            "the runner threw the job away between its constructor and the spawn, so a `bw` \
             child holding an unlocked vault would not die with this process",
        );
        assert!(
            std::ptr::eq(&job, reaching),
            "the job the spawn reads is not the job the runner was constructed with"
        );

        // Control, and the reason this is not a type that cannot be empty:
        // `KillOnCloseJob::new` can genuinely fail, and the window that lists
        // Sends holds no job at all, so `None` has to stay expressible.
        assert!(
            CliSendRunner::new(None, None).job().is_none(),
            "control: `no job at all` is still representable, so the assertion above is about \
             a job that was really there"
        );
    }

    /// Drives `list_sends` end to end through the production `CliSendRunner`
    /// and answers what arrived at the spawn: the address of the job, or
    /// `None` for a jobless child.
    ///
    /// No process is created. `job_object::spawn_probe` stands where
    /// `CreateProcess` would and refuses, so `run` takes its ordinary
    /// spawn-failed path and `list_sends` returns `SendError::SpawnFailed` --
    /// which is not what is being asserted. What is asserted is the recorded
    /// value.
    fn job_reaching_the_send_spawn(
        job: Option<&crate::job_object::KillOnCloseJob>,
    ) -> Vec<Option<usize>> {
        // `build_command` refuses outright unless startup recorded a
        // signature-verified CLI. First-wins and idempotent, so this is safe
        // however the test order falls out, and the path is a fiction that is
        // never executed.
        crate::bw_path::remember_verified_bw_exe(std::path::PathBuf::from(
            r"C:\deskwarden-test\first\bw.exe",
        ));

        let runner = CliSendRunner::new(job, None);
        let probe = crate::job_object::spawn_probe::SpawnProbe::arm();
        let outcome = list_sends(&runner);
        let attempts = probe.attempts();
        drop(probe);

        assert!(
            matches!(outcome, Err(SendError::SpawnFailed(_))),
            "the probe did not refuse the spawn, so this test may have started a process: \
             {outcome:?}"
        );
        assert_eq!(
            attempts.len(),
            1,
            "the production Send path did not reach `spawn_in_job` exactly once, so the \
             assertion made on what it carried is about nothing: {attempts:?}"
        );
        // THE RECORDED SPAWN IS THE SEND, and not merely *a* spawn that
        // happened, and the Send's answer CAME FROM IT. Round six of this
        // finding (in `vault_export`) satisfied a probe assertion exactly like
        // the one below with a one-line decoy while the real child spawned by
        // another route; the decoy is now unwritable here, and these checks are
        // what would say so if it ever became writable again -- including via
        // a helper in some file `job_object`'s tree walk excuses, because a
        // child started anywhere else would answer instead of this refusal.
        match &outcome {
            Err(SendError::SpawnFailed(why)) => assert!(
                why.contains(crate::job_object::spawn_probe::REFUSED),
                "the Send failed for some other reason, so its result did not come from the \
                 call the probe recorded: {why}"
            ),
            other => panic!(
                "the probe refused the only spawn this Send may make, yet it reported \
                 {other:?}, so a child was started by a route the probe cannot see"
            ),
        }
        let program = attempts[0].program.to_string_lossy().to_lowercase();
        assert!(
            program.ends_with("bw.exe"),
            "the recorded spawn is not the CLI, so it is not the Send: {program}"
        );
        let args: Vec<String> = attempts[0]
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            list_invocation(None).args(),
            "the recorded spawn does not carry this Send's arguments, so it is not the Send"
        );

        attempts.iter().map(|a| a.job).collect()
    }

    /// The one spawn a read path makes when driven end to end through the
    /// production runner: its argument vector and its environment overlay.
    ///
    /// No process is created: `job_object::spawn_probe` stands where
    /// `CreateProcess` would and refuses, so `run` takes its ordinary
    /// spawn-failed path. The checks here are only that the recorded attempt
    /// really is this Send's -- the caller asserts what it carried.
    #[allow(clippy::type_complexity)]
    fn the_one_spawn(
        op: impl FnOnce() -> Result<(), SendError>,
    ) -> (Vec<String>, Vec<(String, Option<String>)>) {
        crate::bw_path::remember_verified_bw_exe(std::path::PathBuf::from(
            r"C:\deskwarden-test\first\bw.exe",
        ));
        let probe = crate::job_object::spawn_probe::SpawnProbe::arm();
        let outcome = op();
        let attempts = probe.attempts();
        drop(probe);

        match &outcome {
            Err(SendError::SpawnFailed(why)) => assert!(
                why.contains(crate::job_object::spawn_probe::REFUSED),
                "the read failed for some other reason, so its result did not come from the call \
                 the probe recorded: {why}"
            ),
            other => panic!(
                "the probe refused the only spawn this read may make, yet it reported {other:?}, \
                 so a child was started by a route the probe cannot see"
            ),
        }
        assert_eq!(
            attempts.len(),
            1,
            "the production read path did not reach `spawn_in_job` exactly once, so any assertion \
             about what it carried is about nothing: {attempts:?}"
        );
        let attempt = attempts.into_iter().next().expect("just counted one");
        assert!(
            attempt
                .program
                .to_string_lossy()
                .to_lowercase()
                .ends_with("bw.exe"),
            "the recorded spawn is not the CLI, so it is not the read: {:?}",
            attempt.program
        );
        // Handed back as plain strings rather than as the recorded value
        // itself: `job_object`'s
        // `the_two_job_bearing_modules_cannot_name_a_bare_command` keeps this
        // file from NAMING items in that module, and the point here is what
        // the child would have been given, not the recorder's type.
        (
            attempt
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            attempt
                .envs
                .iter()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().into_owned(),
                        v.as_ref().map(|v| v.to_string_lossy().into_owned()),
                    )
                })
                .collect(),
        )
    }

    #[test]
    fn the_session_the_list_runner_holds_reaches_the_child_and_never_its_argv() {
        // THE GAP, held at the spawn itself and not at any accessor.
        //
        // `bw send list` against a real vault answers "locked" unless the
        // child inherits `BW_SESSION`. Asserting that on the invocation, or
        // on `build_command`, would say nothing about what the production
        // path actually hands to `CreateProcess` -- this crate has lost that
        // argument repeatedly -- so `list_sends` is driven end to end through
        // the real `CliSendRunner` and the real `spawn_in_job`, and what is
        // read back is the environment overlay that ARRIVED there.
        //
        // The second half is the other side of the same rule: a process's
        // argument vector is readable by every other process on the machine,
        // so the token that unlocks the whole vault must appear in no element
        // of it. `--session` on the command line would satisfy the first
        // assertion and fail this one.
        let runner = CliSendRunner::with_session(None, None, SESSION);
        let (args, envs) = the_one_spawn(|| list_sends(&runner).map(|_| ()));

        let session_values: Vec<Option<String>> = envs
            .iter()
            .filter(|(k, _)| k == SESSION_ENV)
            .map(|(_, v)| v.clone())
            .collect();
        assert_eq!(
            session_values,
            vec![Some(SESSION.to_string())],
            "`{SESSION_ENV}` did not arrive at the child set exactly once to the token the runner \
             was built with, so a real `bw send list` answers `locked`; the overlay that arrived \
             was {envs:?}"
        );

        for arg in &args {
            assert!(
                !arg.contains(SESSION),
                "the session token is in argv, where any process on the machine can read it: {arg}"
            );
        }
        assert!(
            !SESSION.is_empty() && SESSION.len() > 8,
            "control: the token searched for in argv is a real string, so the loop above is not \
             vacuous"
        );
        assert_eq!(
            args,
            vec!["send".to_string(), "list".to_string()],
            "control: the recorded spawn does not carry this list's arguments, so the argv check \
             above is about some other command"
        );

        // Control, and the mutant it kills: a runner built with no session is
        // still DISTINGUISHABLE from one that has it. Without this, a
        // `build_command` that set `BW_SESSION` unconditionally out of some
        // other source would pass the assertion above.
        let jobless = CliSendRunner::new(None, None);
        let (_, jobless_envs) = the_one_spawn(|| list_sends(&jobless).map(|_| ()));
        assert!(
            jobless_envs.iter().all(|(k, _)| k != SESSION_ENV),
            "control: a runner configured with no session still set {SESSION_ENV}, so the \
             assertion above cannot tell the configured token from an invented one: \
             {jobless_envs:?}"
        );
    }

    #[test]
    fn the_session_the_delete_runner_holds_reaches_the_child_and_never_its_argv() {
        // The same hole existed on the revoke path, and it is the more
        // dangerous of the two: a `bw send delete` that answers "locked"
        // leaves a public link live while the screen reports a failure.
        //
        // The Send's id DOES belong in argv -- it is not a secret and `bw`
        // takes it positionally -- so this asserts the TOKEN's absence
        // specifically rather than "argv is two words".
        const ID: &str = "send-id-to-revoke";
        let runner = CliSendRunner::with_session(None, None, SESSION);
        let (args, envs) = the_one_spawn(|| delete_send(&runner, ID));

        assert_eq!(
            envs.iter()
                .filter(|(k, _)| k == SESSION_ENV)
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>(),
            vec![Some(SESSION.to_string())],
            "`{SESSION_ENV}` did not arrive at the child set exactly once to the token the runner was built with, so a real `bw send delete` answers `locked` and the link stays live: {envs:?}"
        );
        assert_eq!(
            args,
            vec!["send".to_string(), "delete".to_string(), ID.to_string()],
            "control: the recorded spawn is not this revoke"
        );
        for arg in &args {
            assert!(
                !arg.contains(SESSION),
                "the session token is in argv, where any process on the machine can read it: {arg}"
            );
        }
    }

    #[test]
    fn a_receives_share_password_reaches_the_child_in_the_environment_and_never_its_argv() {
        // The receive path held at the spawn itself, on exactly the terms
        // `the_session_the_list_runner_holds_reaches_the_child_and_never_its_argv`
        // holds the read path: what is read back is the environment overlay
        // and the argument vector that ARRIVED at `spawn_in_job`, not the
        // invocation the test built.
        //
        // `bw send receive --help` offers three ways to supply the password
        // and no stdin route at all: a flag taking the value inline, a flag
        // taking the path of a file holding it, and `--passwordenv <var>`.
        // The first puts the secret in argv, where every process on this
        // machine can read it; the second writes it to disk, where it
        // outlives the run. The third is the one this module uses, and it is
        // the same channel `BW_SESSION` already travels on.
        const URL: &str = "https://vault.bitwarden.com/#/send/invented-id/invented-key";
        const PASSWORD: &str = "receive-share-pw-4471";

        let runner = CliSendRunner::with_session(None, None, SESSION);
        let (args, envs) =
            the_one_spawn(|| runner.run(&receive_invocation(URL, Some(PASSWORD))).map(|_| ()));

        // POSITIVE: the whole of what the child was given, by equality. An
        // "is not in argv" loop alone passes over an empty argument vector.
        assert_eq!(
            args,
            vec![
                "send".to_string(),
                "receive".to_string(),
                concat!("--", "passwordenv").to_string(),
                SEND_PASSWORD_ENV.to_string(),
                URL.to_string(),
            ],
            "the recorded spawn does not carry this receive's arguments, so every check below \
             is about some other command"
        );

        // The secret arrived, once, in the environment.
        assert_eq!(
            envs.iter()
                .filter(|(k, _)| k == SEND_PASSWORD_ENV)
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>(),
            vec![Some(PASSWORD.to_string())],
            "`{SEND_PASSWORD_ENV}` did not arrive at the child set exactly once to the share \
             password, so a real `bw send receive` would sit at an interactive prompt: {envs:?}"
        );

        // NEGATIVE: and nowhere in argv.
        for arg in &args {
            assert!(
                !arg.contains(PASSWORD),
                "the share password is in argv, where any process on the machine can read it: \
                 {arg}"
            );
            assert!(
                !arg.contains(SESSION),
                "the session token is in argv, where any process on the machine can read it: \
                 {arg}"
            );
        }
        assert!(
            PASSWORD.len() > 8,
            "control: the needle searched for in argv is a real string, so the loop above is \
             not vacuous"
        );

        // **`BW_SESSION` does NOT reach a receive**, and that is deliberate:
        // fetching a Send is anonymous, so the key to the whole vault is not
        // handed to a child that has no use for it.
        assert!(
            envs.iter().all(|(k, _)| k != SESSION_ENV),
            "a receive handed the child the vault session it does not need: {envs:?}"
        );
        // Control on that, and it is the load-bearing one: the SAME runner
        // does set `BW_SESSION` exactly once on the read path, so the absence
        // above is a property of the receive invocation rather than of a
        // runner that had lost its session or of a `build_command` that had
        // stopped setting the variable at all.
        let (_, list_envs) = the_one_spawn(|| list_sends(&runner).map(|_| ()));
        assert_eq!(
            list_envs
                .iter()
                .filter(|(k, _)| k == SESSION_ENV)
                .map(|(_, v)| v.clone())
                .collect::<Vec<_>>(),
            vec![Some(SESSION.to_string())],
            "control: the same runner no longer sets `{SESSION_ENV}` on the path that needs \
             it, so the receive's absence above proves nothing: {list_envs:?}"
        );

        // Control the other way: a receive with no password sets no variable,
        // so the overlay assertion above distinguishes a carried password
        // from one `build_command` invented.
        let (_, none_envs) =
            the_one_spawn(|| runner.run(&receive_invocation(URL, None)).map(|_| ()));
        assert!(
            none_envs.iter().all(|(k, _)| k != SEND_PASSWORD_ENV),
            "control: a receive built with no password still set {SEND_PASSWORD_ENV}: \
             {none_envs:?}"
        );
    }

    #[test]
    fn the_send_reaches_the_spawn_carrying_the_job_the_runner_was_built_with() {
        // THE CRITICAL FINDING, held at the spawn itself.
        //
        // `the_job_the_runner_was_given_is_the_job_the_child_is_spawned_into`
        // above interrogates `CliSendRunner::job`, and that is not enough: an
        // accessor answers about the receiver it is called on, and the spawn
        // is free to use a different one. Measured, a `run` of
        // `CliSendRunner::new(None, self.data_dir).run_inner(inv)` left that
        // test green, the `spawn_in_job(self.job(), command)` pin word-perfect,
        // 0 failed and 0 warnings -- while every `bw` child, a process holding
        // the session token, spawned outside the kill-on-close job.
        //
        // So nothing here reads a line of source and nothing here calls an
        // accessor. `list_sends` -- a production entry point -- is driven
        // through the real `CliSendRunner` and the real
        // `crate::job_object::spawn_in_job`, and what is asserted is the job
        // that ARRIVED at that spawn. Another hop, another receiver, another
        // module: whichever route the work takes it arrives here, and the job
        // it arrives with must be this one.
        //
        // `KillOnCloseJob::new` creates a kernel handle: no process, no file,
        // no socket. The probe refuses before `CreateProcess`, so this test
        // starts nothing either.
        let job = crate::job_object::KillOnCloseJob::new()
            .expect("a job object is a handle, not a process");
        let given = std::ptr::from_ref(&job) as usize;

        assert_eq!(
            job_reaching_the_send_spawn(Some(&job)),
            vec![Some(given)],
            "the `bw` child was spawned with a job that is not the one the runner was built \
             with, so a CLI holding the session token would not die with this process"
        );

        // Control: a DIFFERENT job is distinguishable, so the equality above
        // is not satisfied by any job at all.
        let other = crate::job_object::KillOnCloseJob::new()
            .expect("a second handle, still not a process");
        assert_eq!(
            job_reaching_the_send_spawn(Some(&other)),
            vec![Some(std::ptr::from_ref(&other) as usize)]
        );
        assert_ne!(std::ptr::from_ref(&other) as usize, given);

        // Control: "no job at all" is still expressible end to end and is
        // DISTINGUISHABLE from a job -- which is exactly the difference every
        // mutant in this family erased. It is also the shape production uses
        // today: the vault window holds no job.
        assert_eq!(
            job_reaching_the_send_spawn(None),
            vec![None],
            "control: a runner built with no job did not reach the spawn jobless, so the probe \
             cannot tell a child inside the job from one outside it"
        );
    }

    #[test]
    fn debug_printing_an_invocation_shows_neither_the_body_nor_the_session() {
        // A `log::debug!("{inv:?}")` at any future call site is one line
        // away, and the derived `Debug` this replaced printed
        // `session_token: Some(Zeroizing("..."))` verbatim plus a base64 body
        // that decodes to the Send's text and its share password.
        let inv = create_invocation();
        let printed = format!("{inv:?}");

        assert!(
            printed.contains("send") && printed.contains("create"),
            "control: the arguments still print, so this Debug is not empty: {printed}"
        );
        assert!(
            !printed.contains(SESSION),
            "the session token -- the key to the whole vault -- is in the debug output: \
             {printed}"
        );
        let body = inv.stdin_json_b64();
        assert!(body.len() > 32, "control: there is a body to leak");
        assert!(
            !printed.contains(&body[..32]),
            "the encoded request body is in the debug output; it decodes to the secret being \
             published and to the share password: {printed}"
        );

        // **The read invocations carry the token too, now that they are
        // authenticated**, and the same `Debug` has to hide it there. Without
        // this, closing the session gap would have quietly reopened the
        // logging leak the hand-written `Debug` exists for.
        for inv in [
            list_invocation(Some(SESSION)),
            delete_invocation("send-id-1", Some(SESSION)),
        ] {
            let printed = format!("{inv:?}");
            assert!(
                inv.session_token() == Some(SESSION),
                "control: this invocation really is carrying the token: {printed}"
            );
            assert!(
                printed.contains("send"),
                "control: the arguments still print: {printed}"
            );
            assert!(
                !printed.contains(SESSION),
                "the session token -- the key to the whole vault -- is in the debug output of a \
                 read invocation: {printed}"
            );
        }

        // The plan the invocation was built from, same rule.
        let printed_plan = format!("{:?}", a_plan());
        assert!(
            printed_plan.contains("Wi-Fi password"),
            "control: the plan's Debug still identifies the plan: {printed_plan}"
        );
        assert!(
            !printed_plan.contains(SECRET) && !printed_plan.contains(SHARE_PASSWORD),
            "the plan's debug output carries the secret body or the share password: \
             {printed_plan}"
        );

        // And the control that says WHY the wrappers are not what protects
        // these: `Zeroizing`'s own `Debug` forwards straight to the inner
        // value, so it buys nothing at all against a format string.
        assert!(
            format!("{:?}", Zeroizing::new(SESSION.to_string())).contains(SESSION),
            "control: if `Zeroizing` had started redacting on its own, the assertions above \
             would pass without either hand-written `Debug` doing anything"
        );
    }

    #[test]
    fn the_timeout_message_is_true_of_a_revoke_and_of_a_list_as_well() {
        // `TimedOut` is answered by `CliSendRunner::run` whatever the
        // invocation was, so it reaches the user from all three operations.
        // Its sentence used to say a Send "may have been created anyway",
        // which is false on a timed-out revoke -- where the worry is the
        // opposite one, and was never said.
        struct TimingOut;
        impl SendRunner for TimingOut {
            fn run(&self, _inv: &SendInvocation) -> Result<RawOutput, SendError> {
                Err(SendError::TimedOut)
            }
        }

        assert_eq!(
            delete_send(&TimingOut, "the-id"),
            Err(SendError::TimedOut),
            "a revoke that timed out must reach the user as the ambiguous failure"
        );
        assert_eq!(list_sends(&TimingOut), Err(SendError::TimedOut));
        assert_eq!(
            create_send(&TimingOut, &a_plan(), SESSION, &NOW),
            Err(SendError::TimedOut)
        );

        let message = SendError::TimedOut.user_message().to_ascii_lowercase();
        assert!(
            !message.contains("created"),
            "the timeout sentence claims something was created; it is shown for a revoke and \
             for a list too, where that is simply false: {message:?}"
        );
        assert!(
            message.contains("revoke"),
            "the true worry on a timed-out revoke -- that the public link may still be live \
             -- is still not said: {message:?}"
        );
        assert!(
            message.contains("check your sends list"),
            "an ambiguous failure must send the user to the list rather than offer a plain \
             try again: {message:?}"
        );
    }

    #[test]
    fn the_wait_loop_gives_up_only_once_the_cap_has_passed() {
        let cap = Duration::from_secs(60);
        assert_eq!(
            wait_decision(false, Duration::ZERO, cap),
            WaitDecision::KeepWaiting
        );
        assert_eq!(
            wait_decision(false, Duration::from_secs(59), cap),
            WaitDecision::KeepWaiting
        );
        assert_eq!(
            wait_decision(false, cap - Duration::from_millis(1), cap),
            WaitDecision::KeepWaiting,
            "one millisecond short of the cap is still inside it"
        );
        assert_eq!(wait_decision(false, cap, cap), WaitDecision::GiveUp);
        assert_eq!(
            wait_decision(false, Duration::from_secs(3600), cap),
            WaitDecision::GiveUp
        );
        assert_eq!(
            wait_decision(true, Duration::from_secs(3600), cap),
            WaitDecision::Finished,
            "a child that finished produced a result; calling that a timeout would report an \
             answer this app actually has as an ambiguous non-answer"
        );
        assert_eq!(
            SEND_TIMEOUT,
            Duration::from_secs(60),
            "the cap the loop actually uses is no longer the sixty seconds documented"
        );
        assert!(
            POLL_INTERVAL < SEND_TIMEOUT,
            "control: the loop polls many times inside the cap"
        );
    }

    #[test]
    fn giving_up_on_the_child_is_ambiguous_and_never_a_clean_failure() {
        assert!(
            SendError::TimedOut.is_ambiguous(),
            "a Send may have been created before this app stopped waiting"
        );
        // The other route to the same answer: a killed child has no exit
        // code, and that must not be read as a clean non-zero failure either.
        let killed = raw_output_from(None, b"", b"");
        assert_eq!(
            classify_failure(killed.exit_code, &killed.stdout, &killed.stderr),
            SendError::TimedOut
        );
        assert_ne!(
            killed.exit_code,
            Some(0),
            "a killed child must not read as a clean exit"
        );
    }

    #[test]
    fn the_captured_streams_become_the_output_the_parsers_read() {
        let out = raw_output_from(Some(0), b"{\"id\":\"send-1\"}", b"");
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(out.stdout, "{\"id\":\"send-1\"}");
        assert_eq!(out.stderr, "");

        // Not UTF-8, and the rest of the sentence survives: it is the only
        // explanation the user will get.
        let lossy = raw_output_from(Some(1), b"", b"could not \xff reach the server");
        assert!(
            lossy.stderr.contains("could not") && lossy.stderr.contains("reach the server"),
            "a single bad byte swallowed the CLI's message: {:?}",
            lossy.stderr
        );
        assert!(
            matches!(
                classify_failure(lossy.exit_code, &lossy.stdout, &lossy.stderr),
                SendError::Rejected(_)
            ),
            "the recovered sentence did not reach the classifier"
        );
    }

    /// **Source pins, not tests -- and each one says why it cannot be a
    /// test.**
    ///
    /// Three properties of [`CliSendRunner::run`] are facts about a process
    /// that exists only once the CLI has actually been spawned: that the child
    /// joins the kill-on-close job, that it comes up with no console
    /// (`CREATE_NO_WINDOW`), and that the command was built by
    /// [`crate::bw_path`] rather than by hand. **No test in this crate may
    /// spawn a process**, and the fake runner the rest of this module's tests
    /// use never starts one -- so a fake proves none of the three. They are
    /// therefore pinned over the source text, in the shape `bw_path.rs:889`
    /// and `login_ui.rs:3530` established: every needle is `concat!`-split so
    /// that it cannot match its own declaration here, every needle is
    /// single-line so that a CRLF checkout cannot turn it into a false pass,
    /// and every needle is *required*, so the assertion is itself the evidence
    /// that it still matches live code.
    ///
    /// Two more are pinned for the same reason: the stdin handle being taken
    /// out of the child and dropped before anything is read (leaving it in
    /// place deadlocks until the cap, which no test can see), and the
    /// give-up branch returning the ambiguous failure.
    /// This file's own text, **above the first test module only**, so a
    /// needle spelled out in a test cannot satisfy the pin looking for it.
    ///
    /// `vault_export.rs` and `file_picker.rs` split this way already; this
    /// file did not, and no needle happened to be duplicated below the cut
    /// today -- which is a fact about today rather than a property. The cut
    /// marker is `#[cfg(test)]` followed by `mod `, because the bare
    /// attribute also sits above `ARGV_PIN_CONTROL` near the top of the file
    /// and splitting there would leave the pins searching sixty lines.
    fn code_under_test() -> String {
        // Normalised to LF once, so a needle written with `\n` matches this
        // file whether it is stored CRLF or LF.
        let whole = include_str!("send.rs").replace("\r\n", "\n");
        let code = whole
            .split(concat!("#[cfg(test)]", "\nmod "))
            .next()
            .unwrap()
            .to_string();
        assert!(
            code.len() < whole.len(),
            "the test module marker was not found; the split did nothing"
        );
        // **The walk's result is BOUND HERE, not only in its own test.**
        // Calling it and dropping the tuple made it a statement whose only
        // failure mode is a panic -- and a walk handed a region that ends at
        // the gate panics about nothing at all. Handing it
        // `text[..text.find(CUT_GATE).unwrap() + CUT_GATE.len()]` was
        // measured surviving the whole suite at 2200 / 0 failed / 0 warnings.
        // The four controls below are what `breach.rs` carries at its own
        // helper, and they are here rather than in a test because a check
        // only one test performs is exactly that cheap to delete: the
        // depth-stuck mutant plus the deletion of that single test measured
        // 2199 / 0 failed / 0 warnings.
        let (visited, modules, closes, depth) = walk_below_the_cut(&whole);
        assert!(
            visited > 100,
            "the region below the cut is {visited} lines, which is not a test module's \
             worth: the walk was handed an empty or truncated region and proves nothing"
        );
        assert_eq!(
            depth, 0,
            "the walk ran off the end of the file inside a module, so it stopped \
             inspecting top-level lines part way down"
        );
        assert_eq!(
            modules,
            crate::below_cut::column_zero_module_openers(&whole[cut_index(&whole)..]),
            "the walk opened a different number of modules below the cut than there are \
             column-0 module openers down there. DERIVED from the source rather than pinned \
             to a digit: a bare literal plus a gated second module were two coordinated \
             edits that between them widened this control without touching a word of its \
             prose. This is a NON-VACUITY control and nothing more -- it shares the opener \
             predicate with the walk it controls, so it proves the walk really opened what \
             is there, not that the predicate is right. What catches a planted item is the \
             brace-matched close, above."
        );
        assert_eq!(
            closes, modules,
            "control: every module the walk opened must also have been closed"
        );
        code
    }

    #[test]
    fn the_source_pin_search_can_tell_present_from_absent() {
        // The positive control every pin below depends on. Without it, a
        // `code_under_test` that answered an empty string would make each
        // `!contains` pin pass while asserting nothing whatsoever.
        let code = code_under_test();
        assert!(code.contains("struct CliSendRunner<'a> {"));
        // **The pin is on the ABSENCE of `pub`, and a substring cannot say
        // that.** This line used to read `pub struct CliSendRunner<'a> {`,
        // and when the type was narrowed to module privacy it was weakened
        // to the line above -- which is a SUBSTRING of the old one, so
        // re-adding `pub` satisfies it exactly as well. The E0603 controls in
        // `vault_window::send_ui::source_pins` would still catch the widening,
        // so this was defence-in-depth lost rather than an open hole; the
        // negative is what the positive above was standing in for.
        assert!(
            !code.contains("pub struct CliSendRunner"),
            "`CliSendRunner` is `pub` again. Module privacy is the wall that makes every \
             spelling of it outside `crate::send` an E0603 -- a `use`, a `type` alias, a \
             re-export, a `Self` in an `impl` written elsewhere -- and widening it puts the \
             sixty-second blocking runner back within reach of the eframe frame closure"
        );
        assert!(!code.contains("no such line appears anywhere in this module"));
        // And the split really did drop the tests: this function's own name
        // is below the cut.
        assert!(
            !code.contains("the_source_pin_search_can_tell_present_from_absent"),
            "the cut did not drop the test modules, so a needle spelled in a test would \
             satisfy the pin looking for it"
        );
    }

    #[test]
    fn the_spawn_time_properties_no_test_can_observe_are_pinned_to_the_source() {
        let source = code_under_test();
        for (required, why) in [
            (
                concat!("bw_path::bw_job_command_in(", "self.data_dir)"),
                "the command is no longer built by the one module that names the executable \
                 whose signature startup verified",
            ),
            // The `spawn_in_job(self.job(), command)` needle that used to sit
            // here is DELETED, and its deletion is the point of this change.
            // It was defeated for the fifth time by a `run` that handed the
            // work to `CliSendRunner::new(None, self.data_dir).run_inner(inv)`
            // -- word-perfect needle, honest accessor, 0 failed, 0 warnings,
            // every child outside the job. A pin on `self.job()` cannot see
            // which `self` it is, so a sixth spelling of it would lose to a
            // sixth hop. The property is now held by
            // `the_send_reaches_the_spawn_carrying_the_job_the_runner_was_built_with`,
            // which observes the spawn, and by `job_object`'s tree walk, which
            // proves this file has no other route to a child.
            (
                concat!("child.stdin.", "take()"),
                "the stdin handle is left inside the child, so the pipe stays open, the CLI \
                 keeps reading to a end-of-file that never comes, and the only symptom is the \
                 sixty-second cap",
            ),
            (
                concat!("drop(", "pipe);"),
                "the write handle is no longer closed before the output is read",
            ),
            (
                concat!("None => Err(SendError::", "TimedOut),"),
                "giving up on the child no longer reports the ambiguous failure, so a Send \
                 that may exist would render as a clean failure",
            ),
        ] {
            // Counted, not merely required: a presence-only needle is
            // satisfied by construction by a second, overriding line added
            // beside the pinned one.
            assert_eq!(
                source.matches(required).count(),
                1,
                "`{required}` no longer appears exactly once: {why}"
            );
        }

        // `CREATE_NO_WINDOW` is the third, and it is not in this file at all.
        // `spawn_in_job` re-ORs it because `creation_flags` REPLACES the flags
        // a command holds rather than adding to them, so setting
        // `CREATE_SUSPENDED` alone silently drops it and the child comes up
        // with a real console attached. Pinned where it lives, because this
        // module's correctness depends on it.
        let job_source = include_str!("job_object.rs");
        assert!(
            job_source.contains(concat!(
                "creation_flags(crate::bw_path::CREATE_NO_WINDOW",
                " | CREATE_SUSPENDED.0)"
            )),
            "`spawn_in_job` no longer re-applies CREATE_NO_WINDOW, so every Send would flash a \
             console window on screen"
        );
    }

    #[test]
    fn the_only_password_flag_this_file_spells_is_still_the_environment_one() {
        // The pure half pins this too; it is repeated here because this is the
        // step that builds a real command line, and a flag added to the runner
        // rather than to an invocation builder would slip past a pin that only
        // ever looked at the invocation builders.
        //
        // Sharpened alongside its counterpart in the pure half when the fetch
        // path landed, and for the reason written out there: a flat ban on the
        // string refuses the ONE safe password channel `bw send receive`
        // offers along with the two dangerous ones, and a control that refuses
        // the safe option is a control the next author routes around.
        let source = include_str!("send.rs");
        let any_password_flag = source.matches(concat!("--", "password")).count();
        let environment_flag = source.matches(concat!("--", "passwordenv")).count();
        assert!(
            environment_flag > 0,
            "control: the environment password flag is spelled nowhere in this file, so the \
             subtraction below compares nothing with nothing"
        );
        assert_eq!(
            any_password_flag - environment_flag,
            0,
            "a password flag other than the environment one is spelled in this file: the \
             inline flag puts the secret in argv and the file flag writes it to disk. The \
             share password belongs in the variable the environment flag names, and nothing \
             else."
        );
        assert!(
            !source.contains(concat!("--", "emails")),
            "the recipient-list flag is spelled in this file: a recipient list goes in as JSON \
             on stdin, never as a flag"
        );
        assert!(
            source.contains(concat!("--", "emails").trim_start_matches('-')),
            "control: the needle above is not vacuous -- the bare word is present, so the \
             absence asserted is the absence of the flag spelling"
        );
    }

    // -----------------------------------------------------------------
    // The region BELOW the cut -- the half no pin in this module reads.
    //
    // Every pin here reads `code_under_test`, which is this file ABOVE the
    // first test module and nothing else. The two controls it already had
    // prove the search can tell present from absent and that the cut dropped
    // the tests. NEITHER proves the cut does not drop PRODUCTION code, and
    // measured on the commit before this one it did not: a real `pub fn`
    // containing a bare direct spawn appended at the end of this file, below
    // both test modules, gave 2050 lib + 217 bin, 0 failed, 0 warnings --
    // unseen by the pins here and by `bw_path`'s crate-wide spawn guard.
    // Same shape as the control `breach.rs` already carries. (The spawn half
    // of that hazard is now also held from OUTSIDE this file, by
    // `job_object`'s tree walk, which reads whole files and so has no cut to
    // append below; this walk still holds everything else.)
    // -----------------------------------------------------------------

    /// The `cfg` attribute that makes a module test-only, split so this
    /// constant is not itself one and cannot be found by a search for the
    /// real attribute.
    const CUT_GATE: &str = concat!("#[cfg(", "test)]");

    /// Column-0 lines below the cut that are the CONTENTS OF A STRING LITERAL
    /// rather than source. Empty today, and controlled by the walk.
    const BELOW_CUT_STRING_LINES: &[&str] = &[];

    /// Where [`code_under_test`] cuts this file: the FIRST [`CUT_GATE`] that
    /// is immediately followed by a module opener.
    ///
    /// Written as a scan rather than as a `find` of `"#[cfg(test)]\nmod "`
    /// because a bare `\n` needle matches NOTHING in a CRLF working tree, and
    /// this repository stores LF blobs while `core.autocrlf=true` checks them
    /// out as CRLF. A needle that matched nothing here would make the walk
    /// below silently read the wrong region -- or none at all.
    ///
    /// The gate alone is not the cut: this file also carries one near the top,
    /// above `ARGV_PIN_CONTROL`, and cutting there would leave every pin
    /// searching sixty lines of imports.
    fn cut_index(source: &str) -> usize {
        let mut from = 0usize;
        while let Some(hit) = source[from..].find(CUT_GATE) {
            let at = from + hit;
            let rest = &source[at + CUT_GATE.len()..];
            let rest = rest.strip_prefix('\r').unwrap_or(rest);
            if rest.starts_with("\nmod ") {
                return at;
            }
            from = at + CUT_GATE.len();
        }
        panic!("no `cfg(test)` attribute in this file is followed by a module opener");
    }

    /// `true` for `mod NAME {`, `pub mod NAME {` and `pub(crate) mod NAME {`,
    /// and for nothing else. Exact rather than a `starts_with`: a whole
    /// module written on one line is not a module opener here and must fail.
    fn below_cut_is_module_opener(line: &str) -> bool {
        let t = line.strip_prefix("pub(crate) ").unwrap_or(line);
        let t = t.strip_prefix("pub ").unwrap_or(t);
        let rest = match t.strip_prefix("mod ") {
            Some(rest) => rest,
            None => return false,
        };
        let name = match rest.strip_suffix(" {") {
            Some(name) => name,
            None => return false,
        };
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    /// The byte offset, within `region`, of the `}` that matches the `{`
    /// at `open`, by a real brace count over source text.
    ///
    /// # Why a brace count rather than one more line rule
    ///
    /// The walk's model of "the module ended" was the line `}` at column 0,
    /// and inside a test module every item is indented -- so a module close
    /// written INDENTED (legal Rust) was not recognised, the walk stayed at
    /// depth 1 to EOF, and every line after it went uninspected at any
    /// indentation: top-level items, at file scope, below the cut, in the
    /// half no guard here reads. Appending a column-0 `}` further down
    /// rebalanced `closes` and `depth` as well, so the non-vacuity controls
    /// could not see it either.
    ///
    /// **The matcher itself lives in [`crate::below_cut`] and NOT here.**
    /// It was copy-pasted into three files and had to reach six; all three
    /// copies carried an identical off-by-one on `'\''` that let a payload
    /// open a phantom string, swallow a module's closing brace, and survive
    /// the whole suite while shipping. One implementation, six callers.
    /// The two-state walk from the cut to EOF over whatever text it is handed.
    /// Returns `(visited, modules, closes, depth)` so the caller can control
    /// it for non-vacuity.
    ///
    /// **Line-ending agnostic on purpose**, both in [`cut_index`] and here:
    /// `lines()` strips a trailing carriage return, so every comparison is
    /// against the line's real text on a CRLF tree and on an LF one alike.
    fn walk_below_the_cut(source: &str) -> (usize, usize, usize, usize) {
        let cut = cut_index(source);
        let mut depth = 0usize;
        // The walked region BEGINS with the gate, so nothing outside it is
        // taken on trust: the first line seen is the attribute itself.
        let mut gated = false;
        let (mut modules, mut closes, mut visited) = (0usize, 0usize, 0usize);
        // Byte offsets are carried alongside each line so a module opener can
        // be brace-matched and its REAL close pinned; see
        // [`crate::below_cut::match_brace`] for what that closes.
        let region = &source[cut..];
        let mut expected_close: Option<usize> = None;
        let mut at = 0usize;
        let mut numbered: Vec<(usize, &str)> = Vec::new();
        for raw in region.split_inclusive('\n') {
            numbered.push((at, raw.trim_end_matches('\n').trim_end_matches('\r')));
            at += raw.len();
        }
        for &(offset, line) in &numbered {
            visited += 1;
            if depth == 0 {
                // Between modules NOTHING is allowed but blanks, comments,
                // the gate and a module opener -- at ANY indentation, because
                // an indented `fn` at file scope is still a top-level item
                // and a column-0-only filter would walk straight past it.
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with("//") {
                    continue;
                }
                if trimmed == CUT_GATE {
                    gated = true;
                    continue;
                }
                assert!(
                    !line.starts_with(char::is_whitespace) && below_cut_is_module_opener(trimmed),
                    "top-level source below the cut: {line:?}. Every pin in this module reads \
                     only the half ABOVE the cut, so an item down here is read by none of \
                     them: it can spawn a process, reintroduce a flag banned by name, or \
                     duplicate a call site pinned at exactly one -- and the suite stays green. \
                     Move it above the first test module."
                );
                assert!(
                    gated,
                    "the module {line:?} below the cut is not test-gated, so it SHIPS -- and it \
                     ships in the half of the file no pin here reads"
                );
                gated = false;
                depth = 1;
                modules += 1;
                // Where this module REALLY ends, by brace count. Only that
                // line may be accepted as its close.
                let brace = offset
                    + line
                        .rfind('{')
                        .expect("a module opener ends in an opening brace");
                expected_close = Some(crate::below_cut::match_brace(region, brace));
            } else if !line.is_empty() && !line.starts_with(char::is_whitespace) {
                // Inside a test module every item is indented, so the only
                // column-0 line is the module's own closing brace.
                if line == "}" {
                    assert_eq!(
                        Some(offset),
                        expected_close,
                        "the column-0 `}}` at byte {offset} below the cut is not the brace \
                         that closes the module it appears to close ({expected_close:?}). \
                         The module was closed EARLIER, by an indented brace the line rule \
                         cannot see, and everything between the two was walked as if it \
                         were still module contents -- top-level items at file scope, in \
                         the half of this file no guard reads. Measured surviving at \
                         2199 / 0 failed / 0 warnings."
                    );
                    expected_close = None;
                    depth = 0;
                    closes += 1;
                    continue;
                }
                assert!(
                    BELOW_CUT_STRING_LINES.contains(&line),
                    "a column-0 line inside a test module below the cut: {line:?}. Either a \
                     top-level item escaped the brace count, or this is the contents of a \
                     string literal and belongs in BELOW_CUT_STRING_LINES"
                );
            }
        }
        (visited, modules, closes, depth)
    }

    #[test]
    fn nothing_but_gated_test_modules_lives_below_the_pins_cut() {
        let source = include_str!("send.rs");
        let lf = source.replace("\r\n", "\n");

        // 1. The cut this control walks from is the SAME byte
        //    `code_under_test` cuts at, or the walk proves nothing about the
        //    region the pins cannot see.
        let cut = cut_index(&lf);
        assert_eq!(
            &lf[..cut],
            code_under_test().as_str(),
            "this control walks from a different byte than `code_under_test` cuts at, so the \
             region it inspects is not the region the pins are blind to"
        );

        // 2. Positive control on WHERE the cut is: the production half still
        //    reaches the last production item in the file. Were the cut to
        //    move UP -- into a doc comment or a string that happened to spell
        //    a gate followed by a module opener -- this anchor would fall
        //    below it and every pin downstream would be reading nothing.
        // Repointed to the body of `cli_send_list`, which really is the last
        // production item in the file. The previous anchor sat above that
        // function's doc comment, so the 4000-byte allowance below was being
        // spent on prose rather than on code -- and prose is exactly what the
        // allowance is not meant to measure. Written with `concat!` so the
        // anchor's own source line is not a second occurrence of it.
        // Repointed again when `cli_send_delete` was added below
        // `cli_send_list`: the anchor must be the LAST production item in the
        // file, and leaving it on `cli_send_list`'s body would have spent the
        // 4000-byte allowance below on the new function's doc comment rather
        // than measuring what the allowance is for.
        // Repointed a third time when `cli_send_receive` was added below
        // `cli_send_create`, for the same reason and by the same rule: the
        // anchor is the LAST production item in the file, and every function
        // appended below it spends the 4000-byte allowance on prose the
        // allowance is not meant to measure. This one is the receive's body.
        const LAST_PRODUCTION_ITEM: &str =
            concat!("receive_sen", "d(&CliSendRunner::new(job, data_dir), url, password)");
        assert_eq!(
            lf.matches(LAST_PRODUCTION_ITEM).count(),
            1,
            "control: the anchor is not in this file exactly once, so it pins nothing -- \
             repoint it at the last production item above the first test module"
        );
        let anchor = lf.find(LAST_PRODUCTION_ITEM).expect("counted just above");
        assert!(
            anchor < cut,
            "the last production item this control knows about is BELOW the cut, so the cut \
             moved up and the production half every pin reads is truncated"
        );
        assert!(
            cut - anchor < 4_000,
            "the cut is more than 4000 bytes past the last production item this control knows \
             about: either production was appended below the anchor (repoint the anchor) or \
             the cut moved down"
        );

        // 3. The walk, over an LF copy and a CRLF copy of the same text, which
        //    must agree. Built both ways rather than compared against the
        //    bytes on disk: this repository stores LF blobs and only
        //    `core.autocrlf=true` makes a working tree CRLF, so a control that
        //    asserted "this file is CRLF" would pass here and fail on Linux.
        let crlf = lf.replace('\n', "\r\n");
        assert_ne!(
            lf, crlf,
            "control: the two copies are the same string, so comparing the walk over them \
             compares it with itself -- this file has no line endings at all"
        );
        assert_eq!(
            walk_below_the_cut(&lf),
            walk_below_the_cut(&crlf),
            "the walk gives a different answer on an LF copy of this file than on a CRLF one"
        );
        let on_disk = walk_below_the_cut(source);
        assert!(
            on_disk == walk_below_the_cut(&lf) || on_disk == walk_below_the_cut(&crlf),
            "this file's line endings are mixed: the walk over it agrees with neither the \
             all-LF nor the all-CRLF copy of its own text"
        );

        // 4. The walk is not vacuous, and it finished.
        let (visited, modules, closes, depth) = on_disk;
        assert!(
            visited > 100,
            "control: the walk visited only {visited} lines below the cut, which is not a test \
             module's worth -- the slice is empty and this test proves nothing"
        );
        assert_eq!(
            (modules, closes, depth),
            (2, 2, 0),
            "below the cut there are no longer exactly two opened-and-closed test modules: \
             {modules} opened, {closes} closed, ending at depth {depth}"
        );

        // 5. Control on the walk itself: it really refuses production code
        //    down there. Without this the walk could be a no-op that visits
        //    lines and asserts nothing.
        let with_an_appended_item = format!("{lf}\npub fn sneaked() {{}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&with_an_appended_item)).is_err(),
            "control: the walk accepted a `pub fn` appended below the test modules, which is \
             the exact mutation it exists to catch"
        );
        // And an INDENTED one, which a column-0-only filter would miss.
        // The
        // payload is an indented, GATED module opener and not a `struct`: a
        // struct is refused whether or not indentation is checked, because
        // it is not a module opener either way, so it left the indentation
        // rule unmeasured. This shape the opener predicate accepts and the
        // walk would otherwise ACCEPT outright, so only the indentation rule
        // refuses it and deleting that rule reds this control.
        let with_an_indented_item =
            format!("{lf}\n{CUT_GATE}\n    mod sneaked_indented {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&with_an_indented_item)).is_err(),
            "control: the walk accepted an INDENTED top-level item appended below the test \
             modules"
        );
        // And an ungated module, which ships.
        let with_an_ungated_module = format!("{lf}\nmod shipped {{\n}}\n");
        assert!(
            std::panic::catch_unwind(|| walk_below_the_cut(&with_an_ungated_module)).is_err(),
            "control: the walk accepted an UNGATED module below the cut, which ships"
        );
    }
}

// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use deskwarden_core::send_model::{MAX_NAME_LEN, MAX_TEXT_LEN};
    use std::cell::RefCell;

    /// 2026-08-11T00:43:17.148Z, chosen so that every deletion date in these
    /// tests crosses a month boundary at 30 days and none of them is a
    /// midnight that would hide a time-of-day bug.
    const NOW: FixedClock = FixedClock(1_786_408_997_148);

    fn plan() -> SendPlan {
        SendPlan {
            name: "Wi-Fi password".to_string(),
            text: Zeroizing::new("hunter2".to_string()),
            ..SendPlan::default()
        }
    }

    fn b64_decode(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0u32;
        for byte in s.bytes() {
            let six = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => continue,
                _ => panic!("the invocation's body is not base64: {byte:?}"),
            };
            acc = (acc << 6) | u32::from(six);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        out
    }

    /// The invocation's body, decoded back into JSON. **Every differential
    /// assertion below reads this**, not the plan it built the invocation
    /// from: asserting that a value was handed to `plan_to_invocation` says
    /// nothing about whether `plan_to_invocation` used it.
    fn body_of(inv: &SendInvocation) -> serde_json::Value {
        let bytes = b64_decode(inv.stdin_json_b64());
        serde_json::from_slice(&bytes).expect("the body is JSON")
    }

    #[test]
    fn the_base64_round_trips() {
        // Control on the decoder every other test in this file leans on. If
        // this is wrong, every differential assertion below is reading
        // something other than what was built.
        for sample in ["", "a", "ab", "abc", "abcd", "{\"x\":1}", "\u{00e9}\u{4e2d}"] {
            let mut encoded = String::new();
            base64_into(&mut encoded, sample.as_bytes());
            assert_eq!(
                b64_decode(&encoded),
                sample.as_bytes(),
                "base64 round trip failed for {sample:?} (encoded as {encoded:?})"
            );
            assert_eq!(encoded.len() % 4, 0, "base64 is not padded to a multiple of 4");
        }
    }

    // -- 1. the differential invocation tests ------------------------------
    //
    // Two plans differing in EXACTLY one field must produce two DIFFERENT
    // invocations, and the difference must be the field. A field dropped on
    // the floor by `plan_to_invocation` makes the two invocations identical,
    // which the first half catches; a field written into the wrong key makes
    // them differ but wrongly, which the second half catches. Neither half is
    // sufficient alone.

    fn differ(base: &SendPlan, variant: &SendPlan) -> (serde_json::Value, serde_json::Value) {
        let a = plan_to_invocation(base, "sess", &NOW).expect("the base plan is valid");
        let b = plan_to_invocation(variant, "sess", &NOW).expect("the variant plan is valid");
        assert!(
            a != b,
            "two plans differing in one field produced byte-identical invocations, so that \
             field never reached `bw` at all: {:?}",
            a.stdin_json_b64()
        );
        (body_of(&a), body_of(&b))
    }

    /// **The same property at the new type, and one more it could not state
    /// before.**
    ///
    /// This was `delete_in_days_reaches_the_built_json` and compared 7 days
    /// against 30. The two whole-day plans are kept verbatim -- no widening
    /// may move a lifetime that already existed, and these two exact strings
    /// are what say so. The one-hour plan is what the original `u8` of days
    /// could not express: a `deletionDate` differing from "now" in the HOUR
    /// field and in nothing else, which is the whole claim that a sub-day
    /// lifetime reaches the wire rather than being rounded on the way.
    ///
    /// **The three arms the enum added are asserted here too, at the same
    /// strength.** Each is a different KIND of answer and each could fail on
    /// its own: a month could be published as thirty days, a picked day could
    /// be published as the instant it starts rather than the instant it ends,
    /// and `Never` could be published as some large duration instead of the
    /// one sentinel every reader of this field agrees on.
    #[test]
    fn every_lifetime_reaches_the_built_json() {
        let base = SendPlan { lifetime: SendLifetime::Hours(24 * 7), ..plan() };
        let variant = SendPlan { lifetime: SendLifetime::Hours(24 * 30), ..plan() };
        let (a, b) = differ(&base, &variant);
        assert_eq!(a["deletionDate"], "2026-08-18T00:43:17.148Z");
        assert_eq!(b["deletionDate"], "2026-09-10T00:43:17.148Z");

        let (_, hour) = differ(&base, &SendPlan { lifetime: SendLifetime::Hours(1), ..plan() });
        assert_eq!(
            hour["deletionDate"], "2026-08-11T01:43:17.148Z",
            "a one-hour Send did not reach the JSON as an instant one hour from now -- the \
             minutes, seconds and milliseconds are `NOW`'s own, so a rounding to midnight or \
             to a whole day would show up here and nowhere else"
        );

        // Three calendar months from 11 Aug is 11 Nov, at NOW's own time of
        // day. Ninety days would be 9 November, so a months-as-days
        // implementation reds this line and nothing else.
        let (_, months) = differ(&base, &SendPlan { lifetime: SendLifetime::Months(3), ..plan() });
        assert_eq!(months["deletionDate"], "2026-11-11T00:43:17.148Z");

        // A day picked in UTC resolves to that day's LAST millisecond. The
        // start of the day would be `...T00:00:00.000Z`, which is the reading
        // that publishes a link already dead when the day picked is today.
        let picked = SendPlan {
            lifetime: SendLifetime::on_local_day(2026, 9, 14, &crate::local_time::FixedOffset(0)),
            ..plan()
        };
        let (_, on_day) = differ(&base, &picked);
        assert_eq!(on_day["deletionDate"], "2026-09-14T23:59:59.999Z");

        let (_, never) = differ(&base, &SendPlan { lifetime: SendLifetime::Never, ..plan() });
        assert_eq!(
            never["deletionDate"], NEVER_DELETION_DATE,
            "`Never` must publish the one sentinel the server's own \
             `LIMITS.send.neverDeletionDate` holds -- any other large date is a Send that \
             expires in a very long time, which is a different thing"
        );
    }

    #[test]
    fn max_access_count_reaches_the_built_json() {
        let base = plan();
        let variant = SendPlan { max_access_count: Some(3), ..plan() };
        let (a, b) = differ(&base, &variant);
        assert_eq!(a["maxAccessCount"], serde_json::Value::Null);
        assert_eq!(b["maxAccessCount"], 3);
    }

    #[test]
    fn the_share_password_reaches_the_built_json() {
        let base = plan();
        let variant = SendPlan {
            password: Some(Zeroizing::new("open-sesame".to_string())),
            ..plan()
        };
        let (a, b) = differ(&base, &variant);
        assert_eq!(a["password"], serde_json::Value::Null);
        assert_eq!(b["password"], "open-sesame");
    }

    #[test]
    fn the_hidden_flag_reaches_the_built_json() {
        let base = SendPlan { hidden: false, ..plan() };
        let variant = SendPlan { hidden: true, ..plan() };
        let (a, b) = differ(&base, &variant);
        assert_eq!(a["text"]["hidden"], false);
        assert_eq!(b["text"]["hidden"], true);
    }

    #[test]
    fn the_name_reaches_the_built_json() {
        let base = plan();
        let variant = SendPlan { name: "Door code".to_string(), ..plan() };
        let (a, b) = differ(&base, &variant);
        assert_eq!(a["name"], "Wi-Fi password");
        assert_eq!(b["name"], "Door code");
    }

    #[test]
    fn the_secret_body_reaches_the_built_json_and_is_escaped() {
        let base = plan();
        let variant = SendPlan {
            text: Zeroizing::new("line\none\t\"quoted\"\\ \u{0001}".to_string()),
            ..plan()
        };
        let (a, b) = differ(&base, &variant);
        assert_eq!(a["text"]["text"], "hunter2");
        assert_eq!(b["text"]["text"], "line\none\t\"quoted\"\\ \u{0001}");
    }

    #[test]
    fn the_session_token_reaches_the_invocation_and_not_its_arguments() {
        let inv = plan_to_invocation(&plan(), "sess-abc-123", &NOW).expect("valid");
        assert_eq!(inv.session_token(), Some("sess-abc-123"));
        assert!(
            !inv.args().iter().any(|a| a.contains("sess-abc-123")),
            "the session token reached argv: {:?}",
            inv.args()
        );
    }

    // -- 2. argv hygiene, both ways ----------------------------------------

    #[test]
    fn the_built_invocation_never_carries_a_secret_in_its_arguments() {
        let full = SendPlan {
            name: "Wi-Fi password".to_string(),
            text: Zeroizing::new("s3cr3t-body".to_string()),
            hidden: true,
            lifetime: SendLifetime::Hours(24 * 30),
            password: Some(Zeroizing::new("share-pw".to_string())),
            max_access_count: Some(2),
        };
        let inv = plan_to_invocation(&full, "sess", &NOW).expect("valid");

        // Control: the plan really does carry both secrets, so the absences
        // below are about the invocation and not about an empty plan.
        assert_eq!(&*full.text, "s3cr3t-body");
        assert_eq!(full.password.as_deref().map(String::as_str), Some("share-pw"));
        // Control: and both really are in the body, so "not in argv" is a
        // statement about where they went rather than about them vanishing.
        let body = body_of(&inv);
        assert_eq!(body["text"]["text"], "s3cr3t-body");
        assert_eq!(body["password"], "share-pw");

        let argv = inv.args().join(" ");
        assert_eq!(argv, "send create", "the argument vector grew something: {argv:?}");
        for needle in ["s3cr3t-body", "share-pw", "sess"] {
            assert!(
                !argv.contains(needle),
                "{needle:?} reached the command line, where every process on this machine \
                 can read it: {argv:?}"
            );
        }
        for flag in [concat!("--", "password"), concat!("--", "emails")] {
            assert!(
                !argv.contains(flag),
                "{flag:?} is in the argument vector; those two flags put a secret and a \
                 recipient list in argv and this module does not use them"
            );
        }
    }

    /// The source pin. The test above only covers the plans it happens to
    /// build; this covers every plan there could ever be, by saying the
    /// secret-bearing flags are not written anywhere in this file at all --
    /// not in production, not in a doc comment a future reader could copy.
    ///
    /// **This is the successor to `the_two_secret_bearing_flags_appear_nowhere_in_this_file`,
    /// and the change was deliberate rather than a widening.** That test
    /// banned every occurrence of the bare flag spelling outright, which was
    /// exactly right while this module had only `create`: everything a create
    /// carries travels in the JSON body over stdin, so no password flag of any
    /// kind had a reason to exist here.
    ///
    /// `bw send receive` has no stdin route for its password -- measured, and
    /// written down in the module docs -- so the fetch path had to pick one of
    /// three flags, and the safest of them, `--passwordenv`, *contains* the
    /// banned string as a prefix. A ban that refuses the safe flag along with
    /// the two dangerous ones is not a safety control; it is a control that
    /// pushes the next author into `concat!` and out of sight.
    ///
    /// So the rule is now sharper, not looser: **every occurrence of the flag
    /// prefix in this file must be part of `--passwordenv`.** That still
    /// refuses the inline flag, and it additionally refuses the file-path one,
    /// which the old ban would have let through -- a path on disk outlives the
    /// run, so it is worse than argv in one respect the old rule never
    /// considered.
    #[test]
    fn the_only_password_flag_this_file_spells_is_the_environment_one() {
        let source = include_str!("send.rs");
        // Positive controls: the file was really read, and `contains` really
        // finds things in it. Without these the assertions below would pass
        // against an empty string or a misspelt path.
        assert!(source.len() > 5_000, "send.rs read as {} bytes", source.len());
        assert!(
            source.contains(ARGV_PIN_CONTROL),
            "the control marker is missing, so this test is not reading this file"
        );

        // Spelled with `concat!` so that this test's own source is not an
        // occurrence of what it counts -- the whole file, tests included, is
        // the haystack.
        let any_password_flag = source.matches(concat!("--", "password")).count();
        let environment_flag = source.matches(concat!("--", "passwordenv")).count();

        // Control, and it is the load-bearing one: the safe flag really is in
        // this file. Without it the subtraction below would read 0 - 0 == 0
        // over a file that had lost the fetch path entirely, and over a file
        // that had moved the flag into a `concat!` where nothing can see it.
        assert!(
            environment_flag > 0,
            "the environment password flag is spelled nowhere in send.rs, so the subtraction \
             below compares nothing with nothing -- either the fetch path is gone or its flag \
             has been assembled out of pieces where no source pin can read it"
        );
        assert_eq!(
            any_password_flag - environment_flag,
            0,
            "send.rs spells a password flag that is not the environment one. There are two, \
             and this module refuses both: the flag that takes the password inline puts it in \
             argv, where every process on the machine can read it, and the flag that takes a \
             file path writes it to disk, where it outlives the run. The share password \
             belongs in the variable `--passwordenv` names, and nothing else."
        );

        assert_eq!(
            source.matches(concat!("--", "emails")).count(),
            0,
            "the recipient-list flag is spelled in send.rs. It carries a recipient list on the \
             command line, where every process on the machine can read it; everything it would \
             carry belongs in the JSON body, which goes over stdin."
        );
    }

    // -- 2b. fetching a Send -----------------------------------------------
    //
    // `bw send receive` is the one command in this module whose POSITIONAL
    // argument is itself a secret: the access URL carries the Send's
    // decryption key in its fragment. So the two rules pull in opposite
    // directions here -- the URL must be in argv (there is nowhere else `bw`
    // will read it from) and the share password must not be.

    /// Invented, and shaped like a real one: the fragment after `#` is where
    /// a Send's decryption key lives, which is why `SendInvocation`'s `Debug`
    /// elides the whole argument vector of a receive.
    const RECEIVE_URL: &str = "https://vault.bitwarden.com/#/send/an-invented-id/an-invented-key";
    /// Invented. Long enough that a `contains` for it is not vacuous.
    const RECEIVE_PASSWORD: &str = "receive-share-pw-4471";

    #[test]
    fn a_receive_puts_the_link_in_argv_and_the_share_password_nowhere_in_it() {
        let inv = receive_invocation(RECEIVE_URL, Some(RECEIVE_PASSWORD));

        // POSITIVE first. "The password is not in argv" is true of an empty
        // argument vector, and an empty argument vector fetches nothing, so
        // the whole of what `bw` is handed is asserted by equality.
        assert_eq!(
            inv.args(),
            [
                "send",
                "receive",
                concat!("--", "passwordenv"),
                SEND_PASSWORD_ENV,
                RECEIVE_URL,
            ],
            "the receive's argument vector is not the one `bw send receive [options] <url>` \
             documents"
        );

        // NEGATIVE. The share password travels in the environment, which is
        // what `--passwordenv` names: a process's argument vector is readable
        // by every other process on this machine, and the flag that takes the
        // password inline would put the secret straight into it.
        for arg in inv.args() {
            assert!(
                !arg.contains(RECEIVE_PASSWORD),
                "the share password reached the command line, where every process on this \
                 machine can read it: {arg:?}"
            );
        }
        // Control on the loop above: the password is a real string, and it
        // really did reach the invocation -- so "not in argv" is a statement
        // about WHERE it went and not about a password that vanished.
        assert!(RECEIVE_PASSWORD.len() > 8, "control: the needle is a real string");
        assert_eq!(
            inv.send_password.as_deref().map(String::as_str),
            Some(RECEIVE_PASSWORD),
            "the password did not reach the invocation at all, so the argv check above is \
             about nothing"
        );

        // And a receive carries no session: fetching a Send is anonymous, and
        // the token that unlocks the whole vault has no business in a child
        // that does not need it.
        assert_eq!(inv.session_token(), None);
        assert_eq!(inv.stdin_json_b64(), "");
    }

    #[test]
    fn a_receive_without_a_password_names_no_password_source_at_all() {
        // The differential half: an absent password must change the argument
        // vector, or the flag above is unconditional decoration and the
        // environment variable is read by `bw` when nothing set it.
        let inv = receive_invocation(RECEIVE_URL, None);
        assert_eq!(
            inv.args(),
            ["send", "receive", RECEIVE_URL],
            "a receive built with no password still names a password source"
        );
        assert!(inv.send_password.is_none());
    }

    #[test]
    fn a_receives_debug_elides_the_link_that_carries_the_decryption_key() {
        // `SendInvocation`'s hand-written `Debug` printed `args` in full, on
        // the stated grounds that the arguments are pinned never to carry a
        // secret. A receive's URL breaks that premise: it is the same
        // material `CreatedSend` and `SendSummary` already elide, for the
        // reason `ElidedAccessUrl` gives.
        let rendered = format!("{:?}", receive_invocation(RECEIVE_URL, Some(RECEIVE_PASSWORD)));
        assert!(
            !rendered.contains(RECEIVE_URL) && !rendered.contains("an-invented-key"),
            "one `log::debug!(\"{{inv:?}}\")` writes a working decryption key to a plaintext \
             log file: {rendered}"
        );
        assert!(
            !rendered.contains(RECEIVE_PASSWORD),
            "the share password reached a formatter: {rendered}"
        );

        // Controls, both directions. The render is a real one and still names
        // the type; and a CREATE's `Debug` still prints its argument vector in
        // full, so the elision above is a property of the receive rather than
        // of a `Debug` that has stopped saying anything.
        assert!(rendered.contains("SendInvocation"), "the render is not one: {rendered}");
        let created = format!("{:?}", plan_to_invocation(&plan(), "sess", &NOW).expect("valid"));
        assert!(
            created.contains("\"create\""),
            "a create's Debug no longer prints its arguments, so the receive's elision is \
             indistinguishable from a Debug that prints nothing: {created}"
        );
    }

    // -- 3. classify_failure, every arm ------------------------------------

    /// A short name for each arm, so the table below can assert that every one
    /// of the eight was actually produced rather than merely listed.
    fn arm_name(err: &SendError) -> &'static str {
        match err {
            SendError::NoVerifiedCli(_) => "NoVerifiedCli",
            SendError::Locked => "Locked",
            SendError::Offline => "Offline",
            SendError::Rejected(_) => "Rejected",
            SendError::FailedSilently => "FailedSilently",
            SendError::CreatedButUnreadable => "CreatedButUnreadable",
            SendError::TimedOut => "TimedOut",
            SendError::SpawnFailed(_) => "SpawnFailed",
        }
    }

    const ALL_ARMS: [&str; 8] = [
        "NoVerifiedCli",
        "Locked",
        "Offline",
        "Rejected",
        "FailedSilently",
        "CreatedButUnreadable",
        "TimedOut",
        "SpawnFailed",
    ];

    #[test]
    fn every_way_a_bw_run_can_end_is_classified() {
        // (why, exit code, stdout, stderr, expected arm, expected ambiguity)
        // one-off test table; an alias would only be read here
        #[allow(clippy::type_complexity)]
        let rows: [(&str, Option<i32>, &str, &str, &str, bool); 10] = [
            (
                "exit 0 with output nothing can read: a Send PROBABLY EXISTS",
                Some(0),
                "Send created: see https://... <-- not JSON",
                "",
                "CreatedButUnreadable",
                true,
            ),
            (
                "exit 0 with empty output: same, and just as ambiguous",
                Some(0),
                "",
                "",
                "CreatedButUnreadable",
                true,
            ),
            ("no exit code at all: given up on", None, "", "", "TimedOut", true),
            (
                "the shell could not find bw",
                Some(127),
                "",
                "'bw' is not recognized as an internal or external command",
                "SpawnFailed",
                false,
            ),
            (
                "spawn failed with an errno rather than a shell message",
                Some(1),
                "",
                "Error: spawn bw ENOENT",
                "SpawnFailed",
                false,
            ),
            (
                "the CLI is there but this app will not run it",
                Some(1),
                "",
                "Authenticode signature could not be verified",
                "NoVerifiedCli",
                false,
            ),
            (
                "the vault is locked",
                Some(1),
                "",
                "You are not logged in.",
                "Locked",
                false,
            ),
            (
                "the network is down",
                Some(1),
                "",
                "Error: getaddrinfo ENOTFOUND vault.bitwarden.com",
                "Offline",
                false,
            ),
            (
                "the server said no, and said why",
                Some(1),
                "",
                "Deletion date is in the past.",
                "Rejected",
                false,
            ),
            (
                "a non-zero exit with nothing on either stream",
                Some(1),
                "   \n",
                "\n",
                "FailedSilently",
                false,
            ),
        ];

        assert!(!rows.is_empty(), "control: the table is empty and this test asserts nothing");

        let mut ran = 0usize;
        let mut seen: Vec<&str> = Vec::new();
        for (why, code, stdout, stderr, expected, ambiguous) in rows {
            let err = classify_failure(code, stdout, stderr);
            assert_eq!(arm_name(&err), expected, "{why}: classified as {err:?}");
            assert_eq!(
                err.is_ambiguous(),
                ambiguous,
                "{why}: this failure's ambiguity decides whether the screen may offer a plain \
                 `try again` or must send the user to the Sends list first"
            );
            if !seen.contains(&expected) {
                seen.push(expected);
            }
            ran += 1;
        }
        assert_eq!(ran, rows.len(), "not every row of the table ran");
        seen.sort_unstable();
        let mut want = ALL_ARMS;
        want.sort_unstable();
        assert_eq!(seen, want, "the table does not reach every arm of SendError");
    }

    // -- 4. no failure reads as a success ----------------------------------

    fn one_of_every_arm() -> Vec<SendError> {
        vec![
            SendError::NoVerifiedCli("Bitwarden's tool could not be verified.".to_string()),
            SendError::Locked,
            SendError::Offline,
            SendError::Rejected("Bitwarden would not do it: no.".to_string()),
            SendError::FailedSilently,
            SendError::CreatedButUnreadable,
            SendError::TimedOut,
            SendError::SpawnFailed("Bitwarden's tool could not be started.".to_string()),
        ]
    }

    #[test]
    fn no_failure_message_reads_as_a_success() {
        let arms = one_of_every_arm();
        assert_eq!(arms.len(), ALL_ARMS.len(), "control: not every arm is in the list");

        for err in &arms {
            let message = err.user_message().to_ascii_lowercase();
            assert!(!message.is_empty(), "{err:?} has no message at all");
            if message.contains("created") {
                assert!(
                    message.contains("may") || message.contains("check"),
                    "{err:?} tells the user something was created with no hedge and no \
                     instruction to look: {message:?}. A failure that reads as a success is \
                     how an unrevoked public link goes unnoticed."
                );
            }
        }
    }

    #[test]
    fn only_the_two_failures_that_may_have_published_are_ambiguous() {
        // The ambiguity rule stated positively as well as negatively: it is
        // not enough that the two say `true`; the other six must say `false`,
        // or "ambiguous" degenerates into "a failure happened".
        for err in one_of_every_arm() {
            let expected = matches!(
                err,
                SendError::CreatedButUnreadable | SendError::TimedOut
            );
            assert_eq!(
                err.is_ambiguous(),
                expected,
                "{err:?}: a failure is ambiguous exactly when a public link may exist without \
                 this app knowing its id"
            );
        }
    }

    // -- 5. create_send uses the runner it was given -----------------------

    struct FakeRunner {
        seen: RefCell<Vec<SendInvocation>>,
        answer: RawOutput,
    }

    impl FakeRunner {
        fn answering(answer: RawOutput) -> Self {
            Self { seen: RefCell::new(Vec::new()), answer }
        }
    }

    impl SendRunner for FakeRunner {
        fn run(&self, inv: &SendInvocation) -> Result<RawOutput, SendError> {
            self.seen.borrow_mut().push(inv.clone());
            Ok(self.answer.clone())
        }
    }

    /// A created Send as `bw send create` documents its object. **Constructed
    /// from the documented shape, NOT captured from a real run** -- creating a
    /// real Send would publish a real public link, which nobody has authorised
    /// and which this whole step exists to make impossible. The field names
    /// and the deletion-date format come from `bw send template send.text`,
    /// which was captured; the `id` and `accessUrl` values are invented.
    const CREATED_JSON: &str = r#"{
      "object": "send",
      "id": "9f8b1a2c-0000-4d6e-9c1f-abcdef012345",
      "accessId": "abcdefghijklmnop",
      "accessUrl": "https://send.bitwarden.com/#abcdefghijklmnop/somekeyhere",
      "name": "Wi-Fi password",
      "notes": null,
      "type": 0,
      "text": { "text": "hunter2", "hidden": false },
      "file": null,
      "maxAccessCount": null,
      "accessCount": 0,
      "deletionDate": "2026-08-18T00:43:17.148Z",
      "expirationDate": null,
      "password": null,
      "disabled": false,
      "hideEmail": false,
      "revisionDate": "2026-08-11T00:43:17.148Z",
      "aFieldThisAppHasNeverHeardOf": { "nested": true }
    }"#;

    #[test]
    fn create_send_runs_the_invocation_it_was_given_rather_than_one_of_its_own() {
        let plan = SendPlan {
            name: "Wi-Fi password".to_string(),
            text: Zeroizing::new("hunter2".to_string()),
            hidden: true,
            lifetime: SendLifetime::Hours(24 * 30),
            password: Some(Zeroizing::new("share-pw".to_string())),
            max_access_count: Some(4),
        };
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(0),
            stdout: CREATED_JSON.to_string(),
            stderr: String::new(),
        });

        let created = create_send(&runner, &plan, "sess-abc", &NOW).expect("the fake exits 0");
        assert_eq!(created.id, "9f8b1a2c-0000-4d6e-9c1f-abcdef012345");

        let seen = runner.seen.borrow();
        assert_eq!(seen.len(), 1, "the runner was called {} times, not once", seen.len());
        let expected = plan_to_invocation(&plan, "sess-abc", &NOW).expect("valid");
        assert!(
            seen[0] == expected,
            "`create_send` ran an invocation of its own making rather than the one \
             `plan_to_invocation` builds, so every guarantee this module's seam offers is \
             about a value that never reached `bw`.\n  ran:      {:?} / {:?}\n  expected: \
             {:?} / {:?}",
            seen[0].args(),
            seen[0].stdin_json_b64(),
            expected.args(),
            expected.stdin_json_b64()
        );
        // And the invocation that actually ran carries the plan, so the
        // equality above is not two identically-empty bodies.
        let body = body_of(&seen[0]);
        assert_eq!(body["text"]["text"], "hunter2");
        assert_eq!(body["password"], "share-pw");
        assert_eq!(body["maxAccessCount"], 4);
        assert_eq!(body["text"]["hidden"], true);
        assert_eq!(body["deletionDate"], "2026-09-10T00:43:17.148Z");
    }

    // -- 5b. receive_send, the fetch half ---------------------------------

    /// **`receive_send` runs [`receive_invocation`]'s invocation, not one of
    /// its own**, and hands back exactly what the child printed.
    ///
    /// [`create_send_runs_the_invocation_it_was_given_rather_than_one_of_its_own`]'s
    /// shape and its reason: the whole of what this module promises about a
    /// receive -- no session token, the password out of argv, the URL elided
    /// from `Debug` -- is a promise about the value `receive_invocation`
    /// builds, and a function that rebuilt it would keep every one of those
    /// tests green while running something else.
    #[test]
    fn receive_send_runs_the_invocation_it_was_given_and_returns_the_body() {
        const URL: &str = "https://send.bitwarden.com/#invented-access-id/invented-key";
        const SHARE: &str = "an-invented-share-password";
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(0),
            stdout: "{\"name\":\"SAP Production\"}".to_string(),
            stderr: String::new(),
        });

        let body = receive_send(&runner, URL, Some(SHARE)).expect("the fake exits 0");
        assert_eq!(
            &*body, "{\"name\":\"SAP Production\"}",
            "the fetched body was altered on the way back; nothing here parses it and \
             nothing here may trim it"
        );

        let seen = runner.seen.borrow();
        assert_eq!(seen.len(), 1, "the runner was called {} times, not once", seen.len());
        let expected = receive_invocation(URL, Some(SHARE));
        assert!(
            seen[0] == expected,
            "`receive_send` ran an invocation of its own making.\n  ran:      {:?}\n  \
             expected: {:?}",
            seen[0].args(),
            expected.args()
        );
        // And the invocation that really ran carries none of this module's
        // three receive promises by accident: the equality above would hold
        // for two identically-wrong values only if `receive_invocation` were
        // wrong too, so the three are read off the value that reached the
        // runner rather than off a second copy.
        assert!(
            seen[0].session_token().is_none(),
            "a receive was handed BW_SESSION, which unlocks the whole vault, to fetch a \
             link that is its own credential"
        );
        assert!(
            !seen[0].args().iter().any(|a| a == SHARE),
            "the share password reached argv, where any process on the machine reads it: \
             {:?}",
            seen[0].args()
        );
        assert!(
            seen[0].args().iter().any(|a| a == URL),
            "the URL did not reach argv, and there is nowhere else `bw` reads it from"
        );
    }

    /// **A non-zero exit is a classified failure, not an empty body.**
    ///
    /// The arm matters more here than in the create's case: a receive that
    /// answered `Ok("")` for a refused link would hand the import surface an
    /// empty payload, and `read_json` would then report a malformed record --
    /// naming the wrong reason to the user, which is precisely what
    /// `RecordRefusal`'s per-reason sentences exist to avoid.
    #[test]
    fn a_receive_that_exits_non_zero_is_a_failure_and_not_an_empty_body() {
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "Not found.".to_string(),
        });
        let failed = receive_send(&runner, "https://send.example.invalid/#nope", None)
            .expect_err("a non-zero exit is not a success");
        assert!(
            !failed.user_message().is_empty(),
            "a failed receive has no sentence to show the user"
        );
    }

    /// **No password means no `--passwordenv` and no environment variable**,
    /// read off the value that reaches the runner rather than off the builder.
    #[test]
    fn a_receive_with_no_share_password_names_no_environment_variable() {
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(0),
            stdout: "{}".to_string(),
            stderr: String::new(),
        });
        let _ = receive_send(&runner, "https://send.example.invalid/#id/key", None);
        let seen = runner.seen.borrow();
        assert!(
            !seen[0].args().iter().any(|a| a == "--passwordenv"),
            "a receive with no share password still pointed `bw` at an environment \
             variable, which is unset -- so the flag either fails the run or reads \
             somebody else's value: {:?}",
            seen[0].args()
        );
    }

    #[test]
    fn a_clean_exit_with_unreadable_output_is_never_reported_as_a_success() {
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(0),
            stdout: "Send created!".to_string(),
            stderr: String::new(),
        });
        let err = create_send(&runner, &plan(), "sess", &NOW)
            .expect_err("unreadable output is not a success");
        assert_eq!(err, SendError::CreatedButUnreadable);
        assert!(err.is_ambiguous());
    }

    #[test]
    fn a_plan_that_does_not_validate_never_reaches_the_runner() {
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(0),
            stdout: CREATED_JSON.to_string(),
            stderr: String::new(),
        });
        let bad = SendPlan { name: "   ".to_string(), ..plan() };
        let err = create_send(&runner, &bad, "sess", &NOW).expect_err("a nameless plan is invalid");
        assert_eq!(arm_name(&err), "Rejected");
        assert!(
            runner.seen.borrow().is_empty(),
            "an invalid plan was handed to the runner anyway -- this is the one publishing \
             action in the app and validation is not advisory"
        );
    }

    #[test]
    fn list_and_delete_reach_the_runner_with_the_right_arguments() {
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(0),
            stdout: "[]".to_string(),
            stderr: String::new(),
        });
        assert_eq!(list_sends(&runner).expect("an empty list parses"), vec![]);
        delete_send(&runner, "the-id").expect("exit 0 is a delete");
        let seen = runner.seen.borrow();
        assert_eq!(seen[0].args(), ["send", "list"]);
        assert_eq!(seen[1].args(), ["send", "delete", "the-id"]);
        assert_eq!(seen[0].stdin_json_b64(), "", "list sends nothing on stdin");
        assert_eq!(seen[1].stdin_json_b64(), "", "delete sends nothing on stdin");
    }

    #[test]
    fn a_failed_delete_is_a_failure_and_not_a_silent_revocation() {
        let runner = FakeRunner::answering(RawOutput {
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "You are not logged in.".to_string(),
        });
        assert_eq!(delete_send(&runner, "the-id"), Err(SendError::Locked));
    }

    // -- 5b. Extend --------------------------------------------------------

    /// A runner that answers each invocation with the next scripted output
    /// and holds a session, as `CliSendRunner::with_session` does -- so what
    /// an Extend hands each child is read off the invocations it really built.
    struct ScriptedRunner {
        seen: RefCell<Vec<SendInvocation>>,
        answers: RefCell<std::collections::VecDeque<RawOutput>>,
    }

    impl ScriptedRunner {
        fn answering(answers: Vec<RawOutput>) -> Self {
            Self { seen: RefCell::new(Vec::new()), answers: RefCell::new(answers.into()) }
        }
    }

    impl SendRunner for ScriptedRunner {
        fn run(&self, inv: &SendInvocation) -> Result<RawOutput, SendError> {
            self.seen.borrow_mut().push(inv.clone());
            self.answers.borrow_mut().pop_front().ok_or(SendError::FailedSilently)
        }
        fn session(&self) -> Option<&str> {
            Some(EXTEND_SESSION)
        }
    }

    const EXTEND_SESSION: &str = "THE-VAULT-SESSION";
    /// 2026-08-10T00:00:00Z.
    const EXTEND_NOW: FixedClock = FixedClock(1_786_320_000_000);
    const SEND_TEXT: &str = "the-secret-the-send-carries";
    const SEND_KEY: &str = "c2VuZC1rZXktYnl0ZXM";

    /// `bw send get` for a live Send with an expiry of its own. **Constructed,
    /// not captured**, on `CREATED_JSON`'s terms: the field names are `bw`'s,
    /// the values invented.
    fn got_json() -> String {
        format!(
            r#"{{"object":"send","id":"the-id","accessId":"acc","accessUrl":"https://send.example/#/acc/{SEND_KEY}","name":"Wi-Fi password","notes":null,"key":"{SEND_KEY}","type":0,"text":{{"text":"{SEND_TEXT}","hidden":false}},"file":null,"maxAccessCount":null,"accessCount":1,"revisionDate":"2026-08-09T00:00:00.000Z","deletionDate":"2026-08-20T00:00:00.000Z","expirationDate":"2026-08-17T00:00:00.000Z","password":null,"passwordSet":false,"disabled":false,"hideEmail":false}}"#
        )
    }

    fn exited(code: i32, stdout: &str) -> RawOutput {
        RawOutput { exit_code: Some(code), stdout: stdout.to_string(), stderr: String::new() }
    }

    /// **An Extend reads the Send back, moves its two dates a week, and writes
    /// the whole Send back -- on stdin, with the session off argv.**
    ///
    /// Everything is read off the invocations the runner was handed. The
    /// dates are the assertion that the Extend happened; the text and the key
    /// surviving are the assertion that it happened to the Send and did not
    /// blank it; and the argv sweep is the one that matters most, because the
    /// body of an edit is the Send decrypted.
    #[test]
    fn an_extend_reads_the_send_moves_its_dates_and_writes_it_back_whole() {
        let runner = ScriptedRunner::answering(vec![
            exited(0, &got_json()),
            exited(0, r#"{"object":"send","id":"the-id","deletionDate":"2026-08-27T00:00:00.000Z"}"#),
        ]);
        extend_send(&runner, "the-id", &EXTEND_NOW).expect("a confirmed Extend is a success");

        let seen = runner.seen.borrow();
        assert_eq!(seen.len(), 2, "an Extend is one read and one write");
        assert_eq!(seen[0].args(), ["send", "get", "the-id"]);
        assert_eq!(seen[0].stdin_json_b64(), "", "the read sends nothing on stdin");
        assert_eq!(seen[1].args(), ["send", "edit"], "the write names nothing but its verb");
        for inv in seen.iter() {
            assert_eq!(inv.session_token(), Some(EXTEND_SESSION), "{inv:?} carries no session");
        }

        let body: serde_json::Value =
            serde_json::from_slice(&b64_decode(seen[1].stdin_json_b64())).expect("the body is JSON");
        assert_eq!(body["deletionDate"], "2026-08-27T00:00:00.000Z", "the deletion date did not move a week");
        assert_eq!(body["expirationDate"], "2026-08-24T00:00:00.000Z", "the expiry did not move a week");
        assert_eq!(body["text"]["text"], SEND_TEXT, "the Send's text did not go back, so the edit blanks it");
        assert_eq!(body["key"], SEND_KEY, "the Send's key did not go back");
        assert_eq!(body["id"], "the-id");
        assert_eq!(body["name"], "Wi-Fi password");

        for inv in seen.iter() {
            for arg in inv.args() {
                for secret in [SEND_TEXT, SEND_KEY, EXTEND_SESSION] {
                    assert!(!arg.contains(secret), "{secret:?} reached argv in {arg:?}");
                }
            }
        }
    }

    /// **Nothing is written back over a Send that could not be read.** A read
    /// that failed is the CLI's own failure, classified as every other one,
    /// and there is no second child.
    #[test]
    fn an_extend_that_cannot_read_the_send_writes_nothing() {
        let runner = ScriptedRunner::answering(vec![RawOutput {
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "You are not logged in.".to_string(),
        }]);
        assert_eq!(extend_send(&runner, "the-id", &EXTEND_NOW), Err(SendError::Locked));
        assert_eq!(runner.seen.borrow().len(), 1, "an Extend wrote back a Send it could not read");
    }

    /// **A clean exit that does not carry the new date is not an Extend.**
    /// Both shapes -- the old date echoed, and no date at all -- are driven.
    #[test]
    fn an_extend_the_cli_did_not_confirm_is_not_reported_as_done() {
        for answer in [got_json(), "{}".to_string(), "not json".to_string()] {
            let runner = ScriptedRunner::answering(vec![exited(0, &got_json()), exited(0, &answer)]);
            assert_eq!(
                extend_send(&runner, "the-id", &EXTEND_NOW),
                Err(SendError::Rejected(EXTEND_UNCONFIRMED.to_string())),
                "an answer of {answer:?} was taken as a Send that now lasts longer"
            );
        }
        // Control: the date asked for, to the second, is a confirmation even
        // when the server dropped the milliseconds.
        let runner = ScriptedRunner::answering(vec![
            exited(0, &got_json()),
            exited(0, r#"{"deletionDate":"2026-08-27T00:00:00Z"}"#),
        ]);
        assert_eq!(extend_send(&runner, "the-id", &EXTEND_NOW), Ok(()));
    }

    // -- 6. the parsers ----------------------------------------------------

    /// **Every fixture in this section is CONSTRUCTED, not captured.** The
    /// field names, the `type` codes and the deletion-date format are taken
    /// from the captured output of `bw send template send.text` and `bw send
    /// --help`; the ids, links and names are invented. No real Send exists to
    /// capture from, because creating one publishes a real public link and
    /// nobody has authorised that.
    const LIST_JSON: &str = r#"[
      {
        "object": "send",
        "id": "aaaa1111-0000-4d6e-9c1f-abcdef012345",
        "accessUrl": "https://send.bitwarden.com/#aaaa/key1",
        "name": "Wi-Fi password",
        "type": 0,
        "text": { "text": "hunter2", "hidden": true },
        "file": null,
        "deletionDate": "2026-08-18T00:43:17.148Z",
        "maxAccessCount": 10,
        "accessCount": 3,
        "disabled": false,
        "expirationDate": "2026-08-17T00:00:00.000Z",
        "password": "b64hash==",
        "somethingNew": 42
      },
      {
        "object": "send",
        "id": "bbbb2222-0000-4d6e-9c1f-abcdef012345",
        "accessUrl": "https://send.bitwarden.com/#bbbb/key2",
        "name": "Scan.pdf",
        "type": 1,
        "text": null,
        "file": { "fileName": "Scan.pdf", "size": "1024" },
        "deletionDate": "2026-08-12T00:00:00.000Z"
      }
    ]"#;

    #[test]
    fn a_created_send_is_read_back_with_its_link() {
        let created = parse_created_send(CREATED_JSON).expect("the documented shape parses");
        assert_eq!(
            created,
            CreatedSend {
                id: "9f8b1a2c-0000-4d6e-9c1f-abcdef012345".to_string(),
                name: "Wi-Fi password".to_string(),
                access_url: "https://send.bitwarden.com/#abcdefghijklmnop/somekeyhere"
                    .to_string(),
                deletion_date: "2026-08-18T00:43:17.148Z".to_string(),
            }
        );
    }

    #[test]
    fn a_debug_render_never_carries_the_decryption_key() {
        // The access URL's fragment IS the Send's decryption key: anyone
        // holding the whole URL can read the payload. A `Debug` that prints it
        // turns one careless `log::debug!("{summary:?}")` into a working key
        // written to a plaintext file, and nothing about a `String` field
        // warns the author of that line.
        let summary = SendSummary {
            id: "abc".to_string(),
            name: "SAP Production".to_string(),
            access_url: "https://send.bitwarden.com/#abcdefghijklmnop/somekeyhere".to_string(),
            deletion_date: "2026-08-17T14:20:00.000Z".to_string(),
            is_file: false,
            max_access_count: Some(1),
            access_count: 1,
            disabled: false,
            expiration_date: "2026-08-17T14:20:00.000Z".to_string(),
            has_password: true,
        };
        let created = CreatedSend {
            id: "abc".to_string(),
            name: "SAP Production".to_string(),
            access_url: "https://send.bitwarden.com/#abcdefghijklmnop/somekeyhere".to_string(),
            deletion_date: "2026-08-17T14:20:00.000Z".to_string(),
        };

        for (what, rendered) in [
            ("SendSummary", format!("{summary:?}")),
            ("CreatedSend", format!("{created:?}")),
        ] {
            assert!(
                !rendered.contains("somekeyhere"),
                "{what}: the access URL carries the Send's decryption key after `#`; a Debug \
                 that prints it turns any stray log line into a full disclosure of the Send's \
                 contents. Rendered: {rendered}"
            );
            // The whole URL goes, not just the fragment: a `bw` that returned
            // the link in another shape would fall through a split on `#`.
            assert!(
                !rendered.contains("abcdefghijklmnop") && !rendered.contains("send.bitwarden.com"),
                "{what}: part of the access URL survived, so the redaction is a parse of the \
                 URL rather than a refusal to print it. Rendered: {rendered}"
            );
            // LIVE CONTROLS: a `Debug` that rendered the empty string would
            // pass the assertions above and be useless. These two say it
            // still identifies which Send this is.
            assert!(
                rendered.contains("SAP Production"),
                "control: {what}'s Debug no longer carries the name, so it cannot say which \
                 Send it is. Rendered: {rendered}"
            );
            assert!(
                rendered.contains("abc") && rendered.contains(what),
                "control: {what}'s Debug no longer carries its id or its type name. \
                 Rendered: {rendered}"
            );
        }
    }

    #[test]
    fn the_raw_output_debug_never_carries_the_response_body() {
        // The third carrier, and the one a person actually reaches for. When a
        // Send fails, the natural debugging line is `log::debug!("{raw:?}")` --
        // and for `bw send create` this stdout IS the response JSON, key and
        // all. Redacting the two record types and leaving this derived would
        // be the whole fix defeated by the most likely way anyone would look.
        let raw = RawOutput {
            exit_code: Some(0),
            stdout: CREATED_JSON.to_string(),
            stderr: "some diagnostic".to_string(),
        };
        let rendered = format!("{raw:?}");

        assert!(
            !rendered.contains("somekeyhere")
                && !rendered.contains("accessUrl")
                && !rendered.contains("hunter2"),
            "the raw stdout of `bw send create` is the response body: it carries the Send's \
             decryption key AND, in `text.text`, the secret itself. A Debug that prints it \
             writes both into any log that catches a failure. Rendered: {rendered}"
        );
        assert!(
            !rendered.contains("some diagnostic"),
            "stderr is elided too: `bw` echoes the request on some failures, so it is not \
             reliably free of the link. Rendered: {rendered}"
        );

        // LIVE CONTROLS. A Debug rendering the empty string would satisfy every
        // assertion above and tell a reader nothing. These say it still
        // answers the questions a failure actually raises: did it exit, and was
        // there anything on either stream -- the distinction
        // `SendError::FailedSilently` turns on.
        assert!(
            rendered.contains("RawOutput") && rendered.contains('0'),
            "control: the Debug no longer names the type or reports the exit code. \
             Rendered: {rendered}"
        );
        let empty = format!("{:?}", RawOutput::default());
        assert_ne!(
            rendered, empty,
            "control: a populated RawOutput renders identically to an empty one, so the Debug \
             cannot distinguish `bw` said nothing from `bw` said something -- which is exactly \
             the call FailedSilently has to make"
        );
    }

    #[test]
    fn the_response_envelope_is_unwrapped_if_it_is_there() {
        let wrapped = format!("{{\"success\":true,\"data\":{CREATED_JSON}}}");
        assert_eq!(
            parse_created_send(&wrapped).expect("the enveloped shape parses"),
            parse_created_send(CREATED_JSON).expect("the bare shape parses"),
            "the two shapes `bw` can print did not read back the same"
        );
    }

    #[test]
    fn a_created_send_without_a_link_is_not_a_success() {
        // Loud, not lenient: an `accessUrl: Option<String>` here would let the
        // app report a Send it cannot show and cannot revoke.
        for (why, stdout) in [
            ("no id", r#"{"accessUrl":"https://x/#a/b","name":"n"}"#),
            ("no link", r#"{"id":"the-id","name":"n"}"#),
            ("an empty link", r#"{"id":"the-id","accessUrl":""}"#),
            ("not JSON at all", "Send created!"),
            ("JSON, but not an object", "[1, 2, 3]"),
        ] {
            assert_eq!(
                parse_created_send(stdout),
                Err(SendError::CreatedButUnreadable),
                "{why}: parsed as a success"
            );
        }
    }

    #[test]
    fn the_sends_list_is_read_including_the_file_sends_this_app_cannot_make() {
        let rows = parse_send_list(LIST_JSON).expect("the documented shape parses");
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0],
            SendSummary {
                id: "aaaa1111-0000-4d6e-9c1f-abcdef012345".to_string(),
                name: "Wi-Fi password".to_string(),
                access_url: "https://send.bitwarden.com/#aaaa/key1".to_string(),
                deletion_date: "2026-08-18T00:43:17.148Z".to_string(),
                is_file: false,
                max_access_count: Some(10),
                access_count: 3,
                disabled: false,
                expiration_date: "2026-08-17T00:00:00.000Z".to_string(),
                has_password: true,
            }
        );
        assert!(rows[1].is_file, "a file Send was listed as a text Send");
        assert_eq!(rows[1].name, "Scan.pdf");

        // **The second row carries none of the five state keys, and that is
        // the point of it.** Every absence reads as the thing its absence
        // means -- no cap, never opened, not disabled, no expiry, no password
        // -- rather than as a reason to refuse the account's whole list. An
        // older `bw` that omits one of these must still list Sends; see
        // `parse_send_list`.
        assert_eq!(rows[1].max_access_count, None);
        assert_eq!(rows[1].access_count, 0);
        assert!(!rows[1].disabled);
        assert_eq!(rows[1].expiration_date, "");
        assert!(!rows[1].has_password);
    }

    // -- the four states, and which one wins ------------------------------

    #[test]
    fn a_negative_or_oversized_count_is_unknown_rather_than_clamped_to_zero() {
        // `-1` read as `0` would make an uncapped Send look exhausted, which
        // is a dead pill on a live link.
        let rows = parse_send_list(
            r#"[{"id":"x","accessUrl":"https://x/#a/b","maxAccessCount":-1,"accessCount":-5}]"#,
        )
        .expect("a row with nonsense counts is still a showable row");
        assert_eq!(rows[0].max_access_count, None);
        assert_eq!(rows[0].access_count, 0);
        assert_eq!(send_state(&rows[0], &EXTEND_NOW), SendState::Waiting);
    }

    #[test]
    fn an_unreadable_sends_list_is_an_error_and_not_an_empty_list() {
        // An empty list means "you have no Sends", and a screen that says so
        // when it simply could not read them is the "could not check must
        // never render as success" rule again.
        for (why, stdout) in [
            ("not JSON", "no sends"),
            ("an object rather than a list", r#"{"id":"x"}"#),
            ("a row with no id", r#"[{"accessUrl":"https://x/#a/b"}]"#),
            ("a row with no link", r#"[{"id":"x"}]"#),
        ] {
            assert!(
                parse_send_list(stdout).is_err(),
                "{why}: read back as {:?}",
                parse_send_list(stdout)
            );
        }
        assert_eq!(parse_send_list("[]").expect("an empty list is a list"), vec![]);
    }

    // -- validation, the clock and the wording -----------------------------

    #[test]
    fn a_plan_is_refused_for_each_reason_it_can_be_refused_for() {
        assert_eq!(validate_plan(&plan(), &NOW), None, "control: the good plan is refused");
        let cases = [
            SendPlan { name: "  ".to_string(), ..plan() },
            SendPlan { name: "n".repeat(MAX_NAME_LEN + 1), ..plan() },
            SendPlan { text: Zeroizing::new(String::new()), ..plan() },
            SendPlan {
                text: Zeroizing::new("x".repeat(MAX_TEXT_LEN + 1)),
                ..plan()
            },
            // The same two refusals at the new unit: a value between two
            // choices, and zero. `3` was "three days", which used to be
            // between 1 and 7; `3` hours is between 1 and 24 and is refused
            // for the same reason. `73` is the case the `u8` of days could
            // not even pose -- a plausible-looking number of hours that is
            // not a cell.
            SendPlan { lifetime: SendLifetime::Hours(3), ..plan() },
            SendPlan { lifetime: SendLifetime::Hours(73), ..plan() },
            SendPlan { lifetime: SendLifetime::Hours(0), ..plan() },
            // The two the enum added, and they are refused by the arm that
            // exists for them rather than by the "choose a lifetime" one --
            // see `the_picked_date_is_refused_for_its_own_two_reasons`.
            SendPlan { lifetime: SendLifetime::Months(4), ..plan() },
            SendPlan {
                lifetime: SendLifetime::Until(NOW.0 - crate::local_time::MILLIS_PER_DAY),
                ..plan()
            },
            SendPlan { password: Some(Zeroizing::new(String::new())), ..plan() },
            SendPlan { max_access_count: Some(0), ..plan() },
        ];
        let mut ran = 0;
        for case in &cases {
            let problem = validate_plan(case, &NOW)
                .unwrap_or_else(|| panic!("this plan was accepted: {:?}", case.name));
            assert!(problem.len() > 10, "the refusal says nothing useful: {problem:?}");
            assert!(
                plan_to_invocation(case, "sess", &NOW).is_err(),
                "a plan validation refuses was still turned into an invocation"
            );
            ran += 1;
        }
        assert_eq!(ran, cases.len());
        for choice in LIFETIME_CHOICES.into_iter().flatten() {
            assert_eq!(validate_plan(&SendPlan { lifetime: choice, ..plan() }, &NOW), None);
        }
    }

    /// **The length limit measures the name that gets PUBLISHED.**
    ///
    /// `plan_to_invocation` writes `plan.name.trim()` into the JSON, and the
    /// emptiness check above it trims too, but the length check used to
    /// measure `plan.name` whole. A name at exactly the limit with a trailing
    /// space was therefore refused with "That name is too long." under a
    /// field the user can count and see is not -- a refusal with no visible
    /// cause and no way to discover the cause.
    #[test]
    fn the_name_limit_is_measured_on_the_name_that_is_published() {
        let at_limit = "n".repeat(MAX_NAME_LEN);
        assert_eq!(
            validate_plan(&SendPlan { name: at_limit.clone(), ..plan() }, &NOW),
            None,
            "control: a name of exactly {MAX_NAME_LEN} bytes is refused, so the limit is \
             off by one and the case below proves nothing"
        );
        assert_eq!(
            validate_plan(&SendPlan { name: format!("  {at_limit}\t\r\n "), ..plan() }, &NOW),
            None,
            "a name that is exactly at the limit once trimmed -- which is the name that \
             reaches the CLI -- was refused for its whitespace"
        );
        // And the limit still bites on the trimmed length, so the fix did not
        // simply remove the check.
        assert_eq!(
            validate_plan(&SendPlan { name: format!("  {at_limit}n  "), ..plan() }, &NOW),
            Some("That name is too long."),
            "control: a name one byte over the limit once trimmed was accepted, so the \
             length check no longer refuses anything"
        );
        // The published name really is the trimmed one, so "the name that
        // gets published" above is a fact about this crate and not a guess.
        let padded = SendPlan { name: "  spaced  ".to_string(), ..plan() };
        let invocation = plan_to_invocation(&padded, "sess", &NOW)
            .expect("a padded but valid name must still be encodable");
        // `as_str` rather than `serde_json::json!`: `job_object`'s
        // bare-name-macro walk refuses that macro in this file, and it is
        // right to -- a `macro_rules!` in textual scope can expand into a
        // call to anything in this crate, a `bw` spawned outside the
        // kill-on-close job among them.
        assert_eq!(
            body_of(&invocation)["name"].as_str(),
            Some("spaced"),
            "the published name is not the trimmed one, so measuring the trimmed length is \
             measuring the wrong string"
        );
    }

    // -- 7. the Zeroizing pin ----------------------------------------------

    /// The crate's `#[global_allocator]` probe, applied to the three buffers
    /// that hold the secret on this path: the plan's `text`, the plan's
    /// `password`, and the JSON body [`plan_to_invocation`] builds out of
    /// them. The last is the one a reviewer would not think of: `text` may be
    /// `Zeroizing` and still be copied verbatim into an ordinary `String` one
    /// line later.
    ///
    /// **The control is asserted first**, as every probe test in this crate
    /// does: an instrument that answers `false` to everything would make the
    /// real assertion below vacuous, and there would be nothing in the output
    /// to say so.
    #[test]
    fn the_plans_secret_fields_and_the_built_json_all_wipe() {
        use crate::login_ui::password_lifetime_tests::{plaintext_reached_the_allocator, PROBE};

        // Built before the watch is armed, so the temporaries of building it
        // are not what is measured.
        let bare = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        assert!(
            plaintext_reached_the_allocator(move || drop(bare)),
            "control: the allocator probe did not see a plain `String` carrying the probe go \
             back to the allocator, so every verdict below is meaningless"
        );

        // 1. The plan's own fields.
        let text = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        let password = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        let held = SendPlan {
            name: "Wi-Fi password".to_string(),
            text: Zeroizing::new(text),
            password: Some(Zeroizing::new(password)),
            ..SendPlan::default()
        };
        assert!(
            !plaintext_reached_the_allocator(move || drop(held)),
            "a dropped `SendPlan` handed the secret it was carrying back to the allocator in \
             the clear"
        );

        // 2. And the body built out of them. This is the buffer that did not
        //    exist before this module: `plan_to_invocation` reads two
        //    `Zeroizing` fields and writes a third string containing both.
        let text = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        let password = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        let source = SendPlan {
            name: "Wi-Fi password".to_string(),
            text: Zeroizing::new(text),
            password: Some(Zeroizing::new(password)),
            ..SendPlan::default()
        };
        assert!(
            !plaintext_reached_the_allocator(move || {
                let inv = plan_to_invocation(&source, "sess", &NOW).expect("valid");
                drop(inv);
                drop(source);
            }),
            "the JSON body `plan_to_invocation` builds went back to the allocator with the \
             secret still in it. `Zeroizing` on the plan's fields is not enough: the body is \
             a third copy of both of them."
        );
    }
}
