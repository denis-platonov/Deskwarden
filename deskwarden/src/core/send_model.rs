//! A Bitwarden Send as both back ends see it: what one is made of, how long
//! it lasts, the state it is in, and what can go wrong with one.
//!
//! Nothing here can publish, list or revoke a Send. Running `bw` is the app's
//! `send`, whose runner is private; asking the server is `rest::send`.

// The civil arithmetic is `local_time`'s and not a second copy here: two copies
// are how two surfaces come to disagree about one moment by a day.
use crate::local_time::{LocalOffset, MILLIS_PER_HOUR};
use zeroize::Zeroizing;

/// **How long a Send lasts, in the four shapes that answer is ever given in.**
///
/// Not a `u32` of hours any more, and the widening is the reason. A duration
/// can say "1 hour" and "30 days"; it cannot say "3 months" without lying
/// about how long a month is, it cannot say "the 14th of March" at all, and it
/// cannot say "never" except by naming a number so large it is a sentinel
/// wearing a duration's clothes. Each of those is a different kind of answer,
/// so each is its own variant and the compiler makes every formatter,
/// validator and encoder in this file account for all four.
///
/// `Copy`, so the composers' per-frame reads cost nothing and the type can sit
/// in a `const` array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendLifetime {
    /// A fixed number of hours from the moment the link is published.
    ///
    /// The unit is hours and not days because design §5a's Access block
    /// offers a one-hour link, and a day cannot express one. Nothing
    /// downstream rounds: [`deletion_date`] has always stamped a full ISO
    /// instant, `bw send create` reads one, and the user's own server parses
    /// it at full ISO-8601 precision.
    ///
    /// One hour is the shortest the picker offers rather than, say, five
    /// minutes, because a Send is published by pressing a button and then
    /// *told to someone*; a link that can die before the sentence naming it
    /// has been read is a foot-gun rather than a control.
    Hours(u32),
    /// A whole number of calendar months from the day the link is published.
    ///
    /// **A month is not a number of days and this app does not pretend it
    /// is.** `3 months` published as `90 days` is wrong by a day or two
    /// depending on which months it crosses, and it is wrong where the cell
    /// and the sentence under it are read together -- a control saying "3
    /// months" beside a date three months and two days out is a form
    /// disagreeing with itself. The arithmetic is
    /// [`crate::local_time::add_months`], which clamps rather than wraps, so
    /// 31 January plus one month is 28 February and never 3 March.
    Months(u32),
    /// A day the user pointed at on a calendar, **already resolved to the UTC
    /// instant that day ends at** -- see
    /// [`crate::local_time::end_of_local_day_utc_millis`] for why the end and
    /// not the start.
    ///
    /// # Why an instant and not a `(year, month, day)`
    ///
    /// The two would be the same thing said twice, and the pair would need a
    /// timezone to reconcile them -- meaning every function here that formats
    /// a lifetime would take a zone in order to answer a question about a day
    /// it was already told. Holding the resolved instant instead means
    /// [`deletion_date`] is the same one line it is for every other variant,
    /// and the day is recovered exactly when it is wanted for display, by the
    /// same `local_parts` every other date in this app goes through.
    ///
    /// The conversion happens once, where the user picks, through
    /// [`SendLifetime::on_local_day`]. There is no second spelling of it.
    Until(i64),
    /// No end date at all. The link works until the Send is deleted.
    ///
    /// **A first-class choice and drawn like one.** A credential shared inside
    /// a household is wanted again next month and the month after; a link that
    /// has to be re-made every thirty days is the wrong answer to that, not
    /// the safe one. So there is no confirmation step, no warning colour and
    /// no defensive wording anywhere on its path -- it is a cell like the
    /// others, sitting with the others.
    ///
    /// On the wire it is [`NEVER_DELETION_DATE`], a real instant in the year
    /// 9999, because `deletionDate` is a required non-null field for every
    /// Bitwarden-compatible server and client. That is an implementation
    /// detail of the transport and **the user is never shown it**:
    /// [`lifetime_label`] says `Never` and [`expiry_wording`] says the link
    /// has no end date.
    Never,
}

/// **The nine rows the picker offers, in the order it offers them.**
///
/// `None` is the one row that has no constant value: a date the user points
/// at, whose value *is* their answer. It is a slot in this list rather than a
/// thing bolted on beside it, so there is exactly one statement anywhere of
/// what the choices are and what order they come in -- the picker draws this,
/// [`validate_access`] refuses anything not in it, and a row added here
/// appears in both without either being edited.
///
/// # The order
///
/// Ascending, all the way through. `Never` is last because it is the longest,
/// and the picked date sits just before it because it cannot reach past
/// [`MAX_PICKED_MONTHS`].
///
/// **`Never` is a row like the others.** It is not tucked behind a "more"
/// surface, not separated by a rule, and not last because it is dangerous. A
/// credential shared with someone in the same house is wanted again next month
/// and the month after; a link that expires is the wrong answer to that, and
/// making the right one harder to reach would be this form disagreeing with
/// its user about their own situation.
pub const LIFETIME_CHOICES: [Option<SendLifetime>; 9] = [
    Some(SendLifetime::Hours(1)),
    Some(SendLifetime::Hours(24)),
    Some(SendLifetime::Hours(24 * 7)),
    Some(SendLifetime::Hours(24 * 30)),
    Some(SendLifetime::Months(3)),
    Some(SendLifetime::Months(6)),
    Some(SendLifetime::Months(12)),
    None,
    Some(SendLifetime::Never),
];

/// The default, and the one the picker starts on. **Seven days, unchanged**
/// through every widening this control has had -- a user who never touches the
/// row gets exactly the lifetime they have always got.
pub const DEFAULT_LIFETIME: SendLifetime = SendLifetime::Hours(24 * 7);

/// The `deletionDate` that means "this Send never expires".
///
/// # Why a sentinel instant and not an absent field
///
/// `deletionDate` is non-null in the D1 schema the user's own server runs, in
/// its `storage-schema.ts`, in both of its response mappers, and in what every
/// other Bitwarden client expects to render. A null would be a migration, four
/// server call-site changes and a wire shape no existing client has seen, in
/// exchange for nothing the user can perceive. The sentinel is also *true*:
/// that server runs no cleanup job, so a Send dated in the year 9999 is a Send
/// that genuinely never goes away.
///
/// This exact string, and not merely some large date: it is the largest
/// four-digit-year ISO instant, it is what the server's own
/// `LIMITS.send.neverDeletionDate` holds, and it sorts last lexicographically
/// among ISO `Z` strings -- which is literally what that server's
/// `deletion_date > ?` comparison does.
///
/// **It is never painted.** Every surface that names a lifetime goes through
/// [`lifetime_label`] or [`expiry_wording`], and neither of them will show a
/// user the year 9999.
pub const NEVER_DELETION_DATE: &str = "9999-12-31T23:59:59.999Z";

/// How far ahead the calendar lets a date be picked, as a count of whole
/// months. Twelve, which is exactly as far as the longest preset reaches.
///
/// A date further out than the longest offered duration is not a date the user
/// is reasoning about; it is `Never` said less clearly, and `Never` is right
/// there in the same list. Bounding it also keeps the calendar navigable by
/// month alone -- twelve taps from today to the far end, and no year control
/// at all. See `theme::date_picker`.
pub const MAX_PICKED_MONTHS: u32 = 12;

/// The furthest a picked date may land, as milliseconds from now.
///
/// 366 days is [`MAX_PICKED_MONTHS`] at its longest -- a year that contains a
/// leap day. The extra day is not slop: a picked date resolves to the **end**
/// of a local day, which is up to a day-minus-a-millisecond past that day's
/// start, and the local day itself sits up to fourteen hours either side of
/// UTC. Measuring the window in whole days and adding one covers both exactly,
/// and the calendar cannot offer a day outside it in the first place.
const MAX_PICKED_MILLIS: i64 = 367 * crate::local_time::MILLIS_PER_DAY;

/// [`validate_access`]'s answer for a lifetime that is none of the choices the
/// picker offers.
///
/// **A literal, and held against [`LIFETIME_CHOICES`] by a test rather than
/// built from it.** [`validate_plan`] returns `&'static str` -- every one of
/// its answers is a finished sentence shown beside the form, and a `String`
/// there would make the one function this feature's two screens share allocate
/// on every frame they validate. So the choices are spelled here, and
/// `the_lifetime_refusal_names_every_choice_the_picker_offers` reads the
/// array, runs each entry through [`lifetime_label`] and insists this sentence
/// contains all of them. A ninth preset added to the picker reds that test
/// rather than shipping a refusal that names eight.
pub const LIFETIME_CHOICES_SENTENCE: &str =
    "Choose how long the link should last: 1 hour, 1 day, 7 days, 30 days, 3 months, 6 months, \
     12 months, a date you pick, or Never.";

/// [`validate_access`]'s answer for a picked date that is no longer ahead of
/// the clock -- the composer left open across midnight with "today" chosen.
///
/// It matters because the server accepts a deletion date in the past without
/// complaint: the publish would succeed and the link would be dead before it
/// was copied.
pub const LIFETIME_DATE_PASSED: &str = "That date has gone by. Pick a later one.";

/// [`validate_access`]'s answer for a picked date beyond
/// [`MAX_PICKED_MONTHS`]. It names the other choice rather than only refusing,
/// because a user reaching past a year almost always wants the one that has no
/// end at all.
pub const LIFETIME_DATE_TOO_FAR: &str =
    "Pick a date within the next 12 months, or choose Never for a link with no end date.";

/// The longest name that will be accepted. `bw` has no documented limit; this
/// exists so a name pasted out of a document cannot become a multi-kilobyte
/// argument to a JSON builder.
pub const MAX_NAME_LEN: usize = 200;

/// The longest secret body that will be accepted, in bytes.
pub const MAX_TEXT_LEN: usize = 100_000;

/// Everything the user chose, and nothing else. Deliberately inert: building
/// one publishes nothing.
///
/// `text` and `password` are [`Zeroizing`] for the same reason
/// `vault_bridge::LoginData::password` is -- the whole point of a Send is that
/// the body is a secret, and a `String` handed back to the allocator with the
/// secret still in it is exactly what the crate's `#[global_allocator]` probe
/// exists to catch. [`the_plans_secret_fields_and_the_built_json_all_wipe`]
/// holds all three buffers against that probe.
///
/// **`Debug` is hand-written below and deliberately not derived.**
/// `vault_bridge.rs`'s `PasswordHistoryEntry` set the precedent, and the
/// reason applies here word for word: a new secret-carrying struct starts
/// without the escape route rather than adding one more. `Zeroizing` is not
/// that escape route's lock -- its own `Debug` forwards straight to the inner
/// value, so a derived one would print the secret body and the share password
/// in full to anyone who wrote `{plan:?}`.
#[derive(Clone)]
pub struct SendPlan {
    pub name: String,
    pub text: Zeroizing<String>,
    pub hidden: bool,
    /// One of [`LIFETIME_CHOICES`], or a date the user picked. Defaults to
    /// [`DEFAULT_LIFETIME`] via [`Default`].
    pub lifetime: SendLifetime,
    pub password: Option<Zeroizing<String>>,
    pub max_access_count: Option<u32>,
}

impl Default for SendPlan {
    fn default() -> Self {
        Self {
            name: String::new(),
            text: Zeroizing::new(String::new()),
            hidden: false,
            lifetime: DEFAULT_LIFETIME,
            password: None,
            max_access_count: None,
        }
    }
}

/// A stand-in for a value that must not be printed, carrying only its length.
///
/// A length is safe and is the one thing worth knowing from a log line: it
/// separates "the body is there" from "the body is empty", which is the only
/// question a `Debug` of one of these types can usefully answer.
pub struct Redacted(pub usize);

impl std::fmt::Debug for Redacted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{} bytes redacted>", self.0)
    }
}

/// Hand-written so the two secrets never reach a formatter.
///
/// `name` is kept: it is the label the user typed to identify the Send to
/// themselves, it is already on screen and in the Sends list, and redacting it
/// would leave a `Debug` that cannot tell two plans apart.
impl std::fmt::Debug for SendPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendPlan")
            .field("name", &self.name)
            .field("text", &Redacted(self.text.len()))
            .field("hidden", &self.hidden)
            .field("lifetime", &self.lifetime)
            .field("password", &self.password.as_ref().map(|p| Redacted(p.len())))
            .field("max_access_count", &self.max_access_count)
            .finish()
    }
}

/// The problem with a plan, phrased for the user, or `None` if there is none.
///
/// A `&'static str` rather than an enum because every one of these is a
/// sentence shown beside the form; there is nothing for a caller to branch on.
///
/// # Why it takes a clock
///
/// One of the rules it delegates to is "the date you picked has not gone by",
/// and the past is not a property of a `SendPlan`. The clock is injected for
/// this module's blanket reason: nothing here reads the wall clock for itself,
/// so every assertion about a refusal is exact wherever the suite runs.
pub fn validate_plan(plan: &SendPlan, now: &dyn SendClock) -> Option<&'static str> {
    if plan.name.trim().is_empty() {
        return Some("Give the Send a name.");
    }
    // **Trimmed, like the emptiness check above it and like the name that is
    // actually published.** `real_send_create` sends `plan.name.trim()`, so
    // measuring the untrimmed string refused drafts whose PUBLISHED name is
    // within the limit -- and refused them with "That name is too long."
    // under a field the user can see is not too long, with no way to find
    // out that trailing whitespace was the reason.
    if plan.name.trim().len() > MAX_NAME_LEN {
        return Some("That name is too long.");
    }
    if plan.text.is_empty() {
        return Some("There is nothing to send.");
    }
    if plan.text.len() > MAX_TEXT_LEN {
        return Some("That is too much text for one Send.");
    }
    validate_access(
        plan.lifetime,
        plan.password.as_deref().map(String::as_str),
        plan.max_access_count,
        now,
    )
}

/// The three rules that belong to **design §5a's `ACCESS` block alone** --
/// the lifetime, the share password and the view cap -- with the name and
/// body rules left out.
///
/// # Why the rules split here
///
/// [`validate_plan`] is the name rules, the body rules, and then this. The
/// record composer in `vault_window::record_ui` has an Access block and **no
/// name or body yet**: it draws against a `RecordDraft`, and the record whose
/// name and JSON will fill those two fields is re-resolved by id at the
/// moment Create is pressed, precisely so the form never holds a record's
/// values between frames. Before this split it had two bad options -- restate
/// the three sentences, or invent a stand-in name and body to get past the
/// first four rules, which meant cloning the share password out of a
/// `Zeroizing` buffer on every frame it validated. Neither is acceptable, and
/// both are avoided by letting the caller ask for exactly the rules that
/// apply to it.
///
/// `password` is an `Option<&str>` and not the plan's `Option<Zeroizing<..>>`
/// for that same reason: a borrow validates, a clone copies a secret.
///
/// The one rule NOT here is `hidden`, which has none: every value of it is
/// legal and this app always publishes `true`.
pub fn validate_access(
    lifetime: SendLifetime,
    password: Option<&str>,
    max_access_count: Option<u32>,
    now: &dyn SendClock,
) -> Option<&'static str> {
    // **The picked date gets its own two refusals, and they are not the
    // "choose a lifetime" sentence.** A user who picked 14 March has chosen
    // from the list; what is wrong is the date, and a sentence listing nine
    // choices back at them says nothing about which one to change.
    //
    // The past arm is the one that matters. The composer can sit open across
    // local midnight with "today" selected, and the server accepts a deletion
    // date that has already gone by without a word -- so without this, the
    // publish succeeds and the link is dead before it is copied.
    match lifetime {
        SendLifetime::Until(at) => {
            if at <= now.now_unix_millis() {
                return Some(LIFETIME_DATE_PASSED);
            }
            if at > now.now_unix_millis().saturating_add(MAX_PICKED_MILLIS) {
                return Some(LIFETIME_DATE_TOO_FAR);
            }
        }
        other => {
            if !LIFETIME_CHOICES.contains(&Some(other)) {
                return Some(LIFETIME_CHOICES_SENTENCE);
            }
        }
    }
    // **An empty `Some` is not reachable from either composer any more** --
    // both draw the password as one box where empty *is* "no password", and
    // emptying it drops the buffer to `None`. The rule stays because the type
    // still admits the state: `SendPlan::password` is an `Option<Zeroizing<
    // String>>` and any caller can build `Some("")`, which would publish a
    // Send the server marks password-protected and which nothing can open.
    //
    // The sentence no longer names a switch. It used to read "Either set a
    // password or turn the password off", which was an instruction to press a
    // tick-box that has since been deleted -- see
    // `vault_window::send_ui::draw_access_block` on why the box is its own
    // switch.
    if password == Some("") {
        return Some("A password with nothing in it protects nothing. Type one, or leave the box empty.");
    }
    if max_access_count == Some(0) {
        return Some("A limit of zero views would make the link useless.");
    }
    None
}

/// "Now", injected. See the module docs: nothing in this file reads the wall
/// clock for itself.
pub trait SendClock {
    /// Milliseconds since the Unix epoch, UTC.
    fn now_unix_millis(&self) -> i64;
}

/// A clock that always answers the same instant. What the tests use, and the
/// reason every assertion about a deletion date in this file is exact rather
/// than approximate.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub i64);

impl SendClock for FixedClock {
    fn now_unix_millis(&self) -> i64 {
        self.0
    }
}

/// The wall clock. **Not used anywhere in this module** -- it exists so that
/// step 2's call site has one obvious thing to pass, rather than inventing its
/// own and drifting from the format the tests pin.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl SendClock for SystemClock {
    fn now_unix_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

/// The UTC civil parts of a Unix millisecond instant, in the tuple shape this
/// file's two formatters read.
///
/// A thin adapter over [`crate::local_time::civil_parts`]: the wire format
/// below is **UTC and must stay UTC** -- `bw` reads `deletionDate` as an ISO
/// instant with a `Z` on it, and shifting that into the user's zone would
/// change what is stored rather than what is shown. The half that is shifted
/// is [`expiry_wording`], and only that half.
fn utc_parts(millis: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let p = crate::local_time::civil_parts(millis);
    (p.year, p.month, p.day, p.hour, p.minute, p.second, p.millis)
}

/// The instant a Send planned `hours` from `now` should be deleted, in the
/// shape `bw send template` emits: `2026-08-18T00:43:17.148Z`.
///
/// **`pub(crate)`, and the reason is one instant.** [`crate::rest::send`]
/// stamps the same field for the direct-REST backend. A second copy of this
/// arithmetic beside the first is exactly how two backends come to disagree
/// about when a link dies -- the failure [`crate::local_time`] was extracted
/// to end.
///
/// **The format did not move**, which is the whole of why the lifetime could
/// be widened at all: this function has always emitted a full instant, so
/// `now + 1 hour`, `now + 3 months` and a day the user pointed at are all
/// expressible in the bytes that already went over the wire. Nothing
/// downstream rounds -- `bw` reads an ISO instant, and the server this app is
/// built against parses one at full precision.
///
/// [`SendLifetime::Never`] is the one answer that is not arithmetic on `now`:
/// it is [`NEVER_DELETION_DATE`] verbatim, for the reason that constant gives.
pub fn deletion_date(lifetime: SendLifetime, now: &dyn SendClock) -> String {
    match deletion_instant(lifetime, now) {
        Some(at) => wire_instant(at),
        None => NEVER_DELETION_DATE.to_string(),
    }
}

/// One UTC instant in the shape `bw send template` emits and both backends
/// store: `2026-08-18T00:43:17.148Z`. [`deletion_date`] and [`extend_dates`]
/// both write through it, so a created Send and an extended one carry their
/// dates in the same bytes.
fn wire_instant(at: i64) -> String {
    let (y, mo, d, h, mi, s, ms) = utc_parts(at);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{ms:03}Z")
}

/// The UTC instant a lifetime resolves to, or `None` for
/// [`SendLifetime::Never`], which resolves to no instant at all.
///
/// **The one place a lifetime becomes a moment.** [`deletion_date`] formats
/// it for the wire and [`expiry_wording`] shifts it into the user's zone for
/// the sentence under the picker; both take it from here, so the date the form
/// promises and the date the server is told cannot come apart.
///
/// `Months` is calendar arithmetic on the **UTC** civil date, keeping the time
/// of day: three months from 14:20 on 10 September is 14:20 on 10 December,
/// and 31 January plus a month is the 28th or 29th of February rather than
/// spilling into March. Doing it in UTC rather than in the user's zone can put
/// the local clock time an hour out across a daylight-saving boundary, which
/// is immaterial for a lifetime measured in months -- where it would not be
/// immaterial, for a day the user pointed at, the zone is honoured exactly and
/// [`SendLifetime::Until`] carries the already-resolved instant to prove it.
pub fn deletion_instant(lifetime: SendLifetime, now: &dyn SendClock) -> Option<i64> {
    let at = now.now_unix_millis();
    match lifetime {
        SendLifetime::Hours(hours) => Some(at + i64::from(hours) * MILLIS_PER_HOUR),
        SendLifetime::Months(months) => {
            let parts = crate::local_time::civil_parts(at);
            let (y, mo, d) =
                crate::local_time::add_months(parts.year, parts.month, parts.day, months);
            let time_of_day = at.rem_euclid(crate::local_time::MILLIS_PER_DAY);
            Some(
                crate::local_time::days_from_civil(y, mo, d)
                    .saturating_mul(crate::local_time::MILLIS_PER_DAY)
                    .saturating_add(time_of_day),
            )
        }
        SendLifetime::Until(instant) => Some(instant),
        SendLifetime::Never => None,
    }
}

impl SendLifetime {
    /// The lifetime meaning "until the end of this local day".
    ///
    /// **The only way a [`SendLifetime::Until`] should ever be built**, and the
    /// single place the calendar's `(year, month, day)` becomes an instant. See
    /// [`crate::local_time::end_of_local_day_utc_millis`] for why the end of
    /// the day and not the start -- in one line, because "until Friday" has to
    /// include Friday, and because a day picked as *today* must not resolve to
    /// a moment that has already gone.
    pub fn on_local_day(year: i64, month: u32, day: u32, zone: &dyn LocalOffset) -> Self {
        SendLifetime::Until(crate::local_time::end_of_local_day_utc_millis(
            year, month, day, zone,
        ))
    }

    /// The local day this lifetime lands on, for a calendar that has to open
    /// showing the answer already in force. `None` when there is no day to
    /// show -- [`SendLifetime::Never`].
    pub fn local_day(self, now: &dyn SendClock, zone: &dyn LocalOffset) -> Option<(i64, u32, u32)> {
        let at = deletion_instant(self, now)?;
        let parts = crate::local_time::local_parts(at, zone);
        Some((parts.year, parts.month, parts.day))
    }
}

/// The first and last local day a date may be picked on: today, and
/// [`MAX_PICKED_MONTHS`] months after today.
///
/// **Today and not tomorrow.** "This link dies tonight" is a real thing to
/// want, and a picked day resolves to the *end* of that day (see
/// [`crate::local_time::end_of_local_day_utc_millis`]), so today is a
/// lifetime of however much of today is left rather than a lifetime of zero.
///
/// It is here and not on the calendar because the window is a fact about what
/// this app will publish, which is this module's subject: [`validate_access`]
/// enforces the same bound in milliseconds, and a calendar that offered a day
/// the validator refuses would be a control whose every press produced a
/// refusal.
pub fn pickable_window(
    now: &dyn SendClock,
    zone: &dyn LocalOffset,
) -> ((i64, u32, u32), (i64, u32, u32)) {
    let today = crate::local_time::local_parts(now.now_unix_millis(), zone);
    let first = (today.year, today.month, today.day);
    let last = crate::local_time::add_months(today.year, today.month, today.day, MAX_PICKED_MONTHS);
    (first, last)
}

/// A Send that was created and whose link was read back. The link is the whole
/// point: a `CreatedSend` the user cannot be shown the URL for is not a
/// success, which is why [`SendError::CreatedButUnreadable`] exists rather
/// than an `access_url: Option<String>`.
///
/// **`Debug` is hand-written below and deliberately not derived**, for the
/// reason [`SendPlan`] gives: `access_url` carries the Send's decryption key
/// in its fragment, so a derived `Debug` turns one stray log line into full
/// disclosure of the Send's contents.
#[derive(Clone, PartialEq, Eq)]
pub struct CreatedSend {
    pub id: String,
    pub name: String,
    pub access_url: String,
    pub deletion_date: String,
}

/// One row of the Sends screen.
///
/// **`Debug` is hand-written below and deliberately not derived**, for the
/// reason [`CreatedSend`] gives.
#[derive(Clone, PartialEq, Eq)]
pub struct SendSummary {
    pub id: String,
    pub name: String,
    pub access_url: String,
    pub deletion_date: String,
    /// File Sends are listed and can be revoked, but this app cannot create
    /// one; the screen says so rather than pretending they are the same thing.
    pub is_file: bool,
    /// How many times the link may be opened, or `None` for "as often as the
    /// recipient likes".
    ///
    /// **`Option<u32>` rather than `u32` with `0` meaning unlimited.** Zero is
    /// a cap a Send can genuinely carry -- it is what `maxAccessCount: 1`
    /// becomes the moment the one view is spent, and it is what
    /// [`SendState::Used`] turns on -- so a sentinel here would make "nobody
    /// may open this" and "anybody may" the same value.
    pub max_access_count: Option<u32>,
    /// How many times it already has been opened.
    pub access_count: u32,
    /// The owner turned the link off. See [`SendState::Revoked`].
    ///
    /// **This is the design's "Revoke", and it is NOT `bw send delete`.** 5b
    /// lists a revoked Send -- "Atlas Studio - revoked by you - 2 d ago" --
    /// which a deleted one could not be, because a deleted Send is gone from
    /// the server and therefore from this list. So the state exists only
    /// because this flag does.
    pub disabled: bool,
    /// When the link stops working, or empty for "it does not, until the
    /// deletion date".
    ///
    /// Distinct from `deletion_date`, and both are read: Bitwarden lets a
    /// Send stop answering (`expirationDate`) some time before the record
    /// itself is removed (`deletionDate`), and a screen that read only the
    /// second would call a dead link live for the gap between them.
    pub expiration_date: String,
    /// Whether opening the link needs the share password.
    ///
    /// **A `bool`, and the hash it is derived from is not carried.** The
    /// server returns `password` as the stored hash; that is a credential
    /// verifier, it has no use in this process, and a field holding it would
    /// be a third thing this type's hand-written `Debug` had to remember to
    /// elide. What the screen needs is the one bit.
    pub has_password: bool,
}

/// What has become of one Send: design §5c's four states, and `Opened`.
///
/// # Why this is derived rather than recorded
///
/// Nothing in this app writes a Send's state down. Every one of these five is
/// a reading of fields the server already puts on the wire and this client
/// used to throw away -- `disabled`, `accessCount`, `maxAccessCount`,
/// `expirationDate`, `deletionDate` -- so the state cannot drift from the
/// Send, and there is no sixth "we think it is still live" to go stale.
///
/// # The names are the design's, and one of them is not what it sounds like
///
/// **`Revoked` means `disabled`, NOT deleted.** 5b lists a revoked Send in
/// among the live ones ("Atlas Studio - revoked by you - 2 d ago"), which a
/// deleted Send could never be: `bw send delete` removes the record, and a
/// removed record is not in the list to carry a pill. This app's own Revoke
/// deletes, so a Send wears this pill only when it was switched off in
/// another Bitwarden app. See [`SendSummary::disabled`].
///
/// # `Waiting` means nobody has opened it, and `Opened` means somebody has
///
/// **The owner's question is "has it been opened?"**, and a pill that could
/// not answer it was the defect: `Waiting` used to mean only "the link is
/// live", so a link opened twice with no view cap still said `Waiting` --
/// which reads as "nobody has looked yet", the opposite of what had happened.
/// 5c's own gloss is the reading people have ("the link is live, and nobody
/// has opened it yet"), so the rule now matches it: `Waiting` is live and
/// never opened, and `Opened` is live with at least one view spent. 5b's
/// "3 of 10 views - 6 d left" row, which it drew `Waiting`, is `Opened` here,
/// and that departure from the mock is the point. Both are live -- see
/// [`SendState::is_live`] -- and every reader that asked "is this link still
/// working?" asks that, not "is it `Waiting`?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    /// The link works, and nobody has opened it yet.
    Waiting,
    /// The link works, and somebody has opened it -- once or more, with views
    /// left or no cap at all.
    Opened,
    /// Every permitted view is spent. The link is dead and no date will
    /// revive it.
    Used,
    /// Out of time -- past the expiry the owner set, or past the deletion
    /// date the server holds it to.
    Expired,
    /// Somebody turned the link off -- in another Bitwarden app, since this
    /// one's Revoke deletes the Send.
    Revoked,
}

impl SendState {
    /// Whether the link still answers: [`Self::Waiting`] or [`Self::Opened`].
    ///
    /// **The question every "live" reader asks**, answered once. Before
    /// `Opened` existed that question was spelled `== Waiting` in five
    /// places, and each of them would have quietly called an opened link
    /// dead -- no expiry on its row, no SHARING card, no `shared` pill.
    pub fn is_live(self) -> bool {
        matches!(self, SendState::Waiting | SendState::Opened)
    }
}

/// [`SendState`] for one row, at one instant.
///
/// # The precedence, and why it is this order
///
/// Several of the five can be true of one Send at once -- a disabled Send
/// that is also out of views, an exhausted Send that has also expired -- so
/// the order below is the whole of the answer, and it is deliberate:
/// **Revoked, then Used, then Expired, then Opened, then Waiting.**
///
/// 1. **`Revoked` first, over everything.** It is the only state a person
///    caused and the only one that is news: somebody deliberately pulled the
///    link back. The argument against -- that a used-up Send switched back on
///    would still not open, so `Used` is the more useful warning -- is real,
///    and it is answered one state later rather than here: the moment it is
///    re-enabled the row says `Used`. What the other order would cost is
///    worse: a link somebody deliberately pulled back would be described by a
///    state nobody chose.
///
/// 2. **`Used` over `Expired`.** 5c's own subtitle says the question people
///    actually have is whether it was used, and "views exhausted" answers it
///    where "ran out of time" does not. A Send that hit its cap and then
///    expired was ended by the cap; the expiry that arrived afterwards
///    changed nothing about it.
///
/// 3. **`Expired` over both live states**, which is not a choice so much as
///    what "live" means: a link out of time is not waiting for anybody, and
///    whether it was opened before it died is the activity line's to say.
///
/// 4. **`Opened` over `Waiting`**, and `Waiting` last: of two live links, the
///    one somebody has opened is the one whose pill has news. A single view
///    spent is enough -- the question is whether anybody has looked, not how
///    often.
///
/// # What "out of time" reads
///
/// **Both dates, and either one is enough.** `expiration_date` is when the
/// link stops answering and `deletion_date` is when the record goes; Bitwarden
/// allows a gap between them, and a client that read only the second would
/// paint `Waiting` on a link that already 404s for the whole of that gap. An
/// empty or unparseable date is *not* treated as passed -- `expiry_words` has
/// carried that rule since the Sends screen shipped, for the reason it gives:
/// this app failing to understand a date is not the same fact as the link
/// being dead, and guessing the safe-sounding one of those is how a live
/// public link comes to be ignored.
///
/// A cap of `Some(0)` counts as exhausted, which is arithmetic rather than a
/// special case: `0 >= 0`.
pub fn send_state(send: &SendSummary, now: &dyn SendClock) -> SendState {
    if send.disabled {
        return SendState::Revoked;
    }
    if let Some(cap) = send.max_access_count {
        if send.access_count >= cap {
            return SendState::Used;
        }
    }
    let at = now.now_unix_millis();
    let passed = |date: &str| parse_iso_utc_millis(date).is_some_and(|when| when <= at);
    if passed(&send.expiration_date) || passed(&send.deletion_date) {
        return SendState::Expired;
    }
    if send.access_count > 0 {
        return SendState::Opened;
    }
    SendState::Waiting
}

/// `2026-08-18T00:43:17.148Z` to milliseconds since the Unix epoch, or `None`
/// if it is not that shape.
///
/// **This was `vault_window::send_ui`'s, and it moved here rather than being
/// copied.** [`send_state`] has to compare two dates against a clock and it
/// lives beside the type those dates are fields of; the screen's
/// `expiry_words` has to do the same thing with the same bytes. Two parsers
/// agreeing by coincidence is the shape this file already refused once -- see
/// [`lifetime_label`], moved here for the same reason -- so `send_ui`
/// re-exports this one instead of keeping its own.
///
/// Hand-written rather than a new dependency: this is the only date this app
/// parses, the format is fixed by the server and by the CLI that both emit
/// it, and `chrono` is a large surface to add for one field. The fractional
/// part is optional and skipped rather than added -- a Send's lifetime is
/// measured in days and no wording turns on a millisecond.
pub fn parse_iso_utc_millis(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    // The fixed prefix is exactly `YYYY-MM-DDTHH:MM:SS`, 19 bytes.
    if bytes.len() < 19 {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> { text.get(from..to)?.parse::<i64>().ok() };
    let sep = |at: usize, want: u8| -> Option<()> { (bytes[at] == want).then_some(()) };
    sep(4, b'-')?;
    sep(7, b'-')?;
    sep(10, b'T')?;
    sep(13, b':')?;
    sep(16, b':')?;
    let year = num(0, 4)?;
    let month = num(5, 7)?;
    let day = num(8, 10)?;
    let hour = num(11, 13)?;
    let minute = num(14, 16)?;
    let second = num(17, 19)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // `crate::local_time`'s own, which is the exact inverse of the
    // `civil_from_days` this file already calls for the other direction. A
    // third copy of Howard Hinnant's arithmetic was what moving this here
    // deleted.
    let days = crate::local_time::days_from_civil(year, month as u32, day as u32);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1_000)
}

/// Stands in for an `access_url` in a `Debug`.
///
/// **The WHOLE URL is elided, not just the fragment after `#`.** Splitting on
/// `#` and printing the left half would be a parsing rule that has to be right
/// every time: a URL `bw` returned in some other shape -- no `#`, or the key
/// carried elsewhere -- would fall through the split and print the key in
/// full. There is also nothing the left half buys: the record's own `id` is
/// already a field beside it, so the `Debug` still names the Send without it.
///
/// `pub(crate)` rather than private to this module because an access URL is
/// copied out of [`CreatedSend`] and carried around the app: the vault
/// window's own `SendCreateReport` holds one, and the alternative to sharing
/// this type was a second stand-in beside a second copy of the reasoning
/// above, which is how one of the two ends up split on `#`.
pub struct ElidedAccessUrl;

impl std::fmt::Debug for ElidedAccessUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<access URL elided: carries the decryption key>")
    }
}

/// Hand-written so the decryption key never reaches a formatter. `id` and
/// `name` are kept: they are what identify the Send to a reader, and both are
/// already on screen.
impl std::fmt::Debug for CreatedSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreatedSend")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("access_url", &ElidedAccessUrl)
            .field("deletion_date", &self.deletion_date)
            .finish()
    }
}

/// Hand-written for the reason [`CreatedSend`]'s impl gives.
impl std::fmt::Debug for SendSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendSummary")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("access_url", &ElidedAccessUrl)
            .field("deletion_date", &self.deletion_date)
            .field("is_file", &self.is_file)
            // The six added by the states pass. Every one of them is a count,
            // a flag or a date -- nothing here is a credential, and the one
            // field that WAS (`password`, the server's stored hash) is
            // deliberately not on this type at all; see `has_password`.
            .field("max_access_count", &self.max_access_count)
            .field("access_count", &self.access_count)
            .field("disabled", &self.disabled)
            .field("expiration_date", &self.expiration_date)
            .field("has_password", &self.has_password)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// There is no `bw` this app is willing to run. Carries the reason from
    /// [`crate::bw_path`] / [`crate::signature`].
    NoVerifiedCli(String),
    /// The vault is locked or the session token is stale.
    Locked,
    /// `bw` could not reach the server.
    Offline,
    /// The server, or this module's own validation, refused the request and
    /// said why. The string is the sentence to show.
    Rejected(String),
    /// A non-zero exit with nothing on either stream.
    FailedSilently,
    /// **The load-bearing arm.** `bw` exited 0 -- so a Send has probably been
    /// created and a public link probably exists -- but its output could not
    /// be read, so this app does not know the link or the id and cannot offer
    /// to revoke it.
    ///
    /// It must render as neither a success nor a clean failure. This is the
    /// crate's "could not check must never render as success" rule applied to
    /// "could not create": the user is told to go and look at the Sends list,
    /// because the alternative is an unrevoked public link nobody knows about.
    CreatedButUnreadable,
    /// `bw` was still running when the deadline passed and was given up on.
    /// **Ambiguous in the same way as [`Self::CreatedButUnreadable`]**: the
    /// request may well have reached the server before the app stopped
    /// waiting.
    ///
    /// Unlike [`Self::CreatedButUnreadable`] this arm is reached from **all
    /// three** operations -- create, list and revoke -- because
    /// [`CliSendRunner::run`] answers it whenever the cap expires, whatever
    /// the invocation was. Its sentence must therefore be true of a revoke
    /// that may not have happened as well as of a create that may have; see
    /// [`the_timeout_message_is_true_of_a_revoke_and_of_a_list_as_well`].
    TimedOut,
    /// `bw` could not be started at all. Unambiguous -- nothing ran.
    SpawnFailed(String),
}

impl SendError {
    /// Whether this failure leaves it **unknown** whether a public link now
    /// exists. The screen must not offer a plain "try again" for these; it
    /// must send the user to the list first.
    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Self::CreatedButUnreadable | Self::TimedOut)
    }
}

/// **How far one press of Extend pushes a Send's dates out: a week.**
///
/// Design 5b draws an `Extend` button and says nothing about how far it goes.
/// Seven days is [`DEFAULT_LIFETIME`]'s own week, so an extended Send gets
/// what a new one would have been given. One constant, read by both backends
/// and by the button's hover text, so the words and the arithmetic cannot
/// drift apart.
pub const EXTEND_BY_DAYS: i64 = 7;

/// Moves one Send's `deletionDate` -- and its `expirationDate`, when it has
/// one -- [`EXTEND_BY_DAYS`] later, in place, on the object `bw send get` or
/// `GET /api/sends/{id}` returned. Both spell the two fields the same way, so
/// both backends move them with this one function. Answers the new deletion
/// instant, which is what the caller checks the server's echo against.
///
/// **`pub(crate)`**, for [`deletion_date`]'s reason: [`crate::rest::send`]
/// extends through it too, and two copies of this arithmetic are two answers
/// to "when does the link die now".
///
/// # From the later of the date and now
///
/// A date that has already gone by is pushed out from NOW, not from itself:
/// a link that stopped working yesterday, extended by a week from yesterday,
/// would get six days where the button promised seven -- and one that
/// stopped a month ago would be "extended" to a date still in the past, which
/// the server refuses.
///
/// # What is left alone
///
/// A Send with no expiry of its own keeps having none: Extend moves a limit,
/// it does not invent one. A deletion date of [`NEVER_DELETION_DATE`] stays
/// exactly that, and no date is ever pushed past it. An expiry is never
/// pushed past the new deletion date, because the link cannot outlive the
/// Send. Nothing else in the object is touched; both callers write it back
/// whole.
///
/// # Errors
///
/// [`SendError::Rejected`] when the object is not a Send, when its deletion
/// date is missing or unreadable, or when it has an expiry this app cannot
/// read. A date this app cannot read is not a date it may move --
/// `send_ui::expiry_words`' rule for reading one, applied to a write.
pub fn extend_dates(
    send: &mut serde_json::Value,
    now: &dyn SendClock,
) -> Result<i64, SendError> {
    let now = now.now_unix_millis();
    let by = EXTEND_BY_DAYS * crate::local_time::MILLIS_PER_DAY;
    let never = parse_iso_utc_millis(NEVER_DELETION_DATE).unwrap_or(i64::MAX);
    let pushed = |at: i64| {
        if at >= never {
            never
        } else {
            at.max(now).saturating_add(by).min(never)
        }
    };
    let on_the_wire = |at: i64| {
        if at >= never {
            NEVER_DELETION_DATE.to_string()
        } else {
            wire_instant(at)
        }
    };
    let unreadable = |what: &str| {
        SendError::Rejected(format!("This Send's {what} could not be read, so nothing was changed."))
    };

    let object = send.as_object_mut().ok_or_else(|| {
        SendError::Rejected("Bitwarden's answer was not a Send, so nothing was changed.".to_string())
    })?;
    let deletion = object
        .get("deletionDate")
        .and_then(serde_json::Value::as_str)
        .and_then(parse_iso_utc_millis)
        .ok_or_else(|| unreadable("deletion date"))?;
    let expiration = match object.get("expirationDate") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(text)) if text.is_empty() => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(parse_iso_utc_millis)
                .ok_or_else(|| unreadable("expiry date"))?,
        ),
    };

    let new_deletion = pushed(deletion);
    object.insert("deletionDate".to_string(), on_the_wire(new_deletion).into());
    if let Some(at) = expiration {
        object.insert(
            "expirationDate".to_string(),
            on_the_wire(pushed(at).min(new_deletion)).into(),
        );
    }
    Ok(new_deletion)
}

/// Whether an answer's `deletionDate` is the one an Extend asked for.
///
/// **To the second, not to the millisecond.** A server is free to store a
/// date at a coarser grain than it was sent at, and one that rounded the
/// milliseconds away has still done what it was asked; one that kept the old
/// date, or none, has not.
pub fn extend_confirmed(answer: &serde_json::Value, asked: i64) -> bool {
    answer
        .get("deletionDate")
        .and_then(serde_json::Value::as_str)
        .and_then(parse_iso_utc_millis)
        .is_some_and(|echoed| (echoed - asked).abs() < 1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: FixedClock = FixedClock(1_786_408_997_148);
    const EXTEND_NOW: FixedClock = FixedClock(1_786_320_000_000);

    fn obj(text: &str) -> serde_json::Value {
        serde_json::from_str(text).expect("the fixture is JSON")
    }

    /// **The date rules, one by one**: a past date moves from now, "never"
    /// stays never, a Send with no expiry keeps having none, an expiry never
    /// outlives the Send, and a date this app cannot read is not moved.
    #[test]
    fn extend_dates_moves_what_it_can_read_and_nothing_else() {
        let week = EXTEND_BY_DAYS * crate::local_time::MILLIS_PER_DAY;
        let now = EXTEND_NOW.now_unix_millis();

        // Already gone by: pushed from now, not from itself.
        let mut send = obj(r#"{"deletionDate":"2026-08-01T00:00:00.000Z"}"#);
        let asked = extend_dates(&mut send, &EXTEND_NOW).expect("readable");
        assert_eq!(asked, now + week);
        assert_eq!(send["deletionDate"], "2026-08-17T00:00:00.000Z");
        assert!(send.get("expirationDate").is_none(), "an expiry was invented");

        // Null and empty expiries stay what they were.
        for none in ["null", r#""""#] {
            let mut send = obj(&format!(
                r#"{{"deletionDate":"2026-08-20T00:00:00.000Z","expirationDate":{none}}}"#
            ));
            extend_dates(&mut send, &EXTEND_NOW).expect("readable");
            assert_eq!(send["expirationDate"], obj(none));
        }

        // "Never" is never, and nothing is pushed past it.
        let mut send = obj(&format!(
            r#"{{"deletionDate":"{NEVER_DELETION_DATE}","expirationDate":"2026-08-17T00:00:00.000Z"}}"#
        ));
        extend_dates(&mut send, &EXTEND_NOW).expect("readable");
        assert_eq!(send["deletionDate"], NEVER_DELETION_DATE);
        assert_eq!(send["expirationDate"], "2026-08-24T00:00:00.000Z");

        // An expiry never outlives the Send it belongs to.
        let mut send =
            obj(r#"{"deletionDate":"2026-08-12T00:00:00.000Z","expirationDate":"2026-08-15T00:00:00.000Z"}"#);
        extend_dates(&mut send, &EXTEND_NOW).expect("readable");
        assert_eq!(send["deletionDate"], "2026-08-19T00:00:00.000Z");
        assert_eq!(send["expirationDate"], "2026-08-19T00:00:00.000Z");

        // Unreadable dates are refused, and the object is left alone.
        for bad in [
            obj("{}"),
            obj(r#"{"deletionDate":"next week"}"#),
            obj(r#"{"deletionDate":"2026-08-20T00:00:00.000Z","expirationDate":7}"#),
            obj(r#""not a Send""#),
        ] {
            let mut send = bad.clone();
            assert!(
                matches!(extend_dates(&mut send, &EXTEND_NOW), Err(SendError::Rejected(_))),
                "{bad:?} was extended anyway"
            );
            assert_eq!(send, bad, "a refused Extend still changed {bad:?}");
        }
    }

    /// **A picked date has two ways of being wrong and neither is "that is not
    /// one of the choices".**
    ///
    /// The past arm is the one that matters and the one this feature could
    /// most easily have shipped without: the composer can sit open across
    /// local midnight with "today" chosen, and the server accepts a deletion
    /// date that has already gone by without a word -- so the publish would
    /// succeed and the link would be dead before it was copied.
    #[test]
    fn the_picked_date_is_refused_for_its_own_two_reasons() {
        let utc = crate::local_time::FixedOffset(0);
        // Control: a day inside the window is accepted, so the two refusals
        // below are about the dates and not about the variant.
        assert_eq!(
            validate_access(SendLifetime::on_local_day(2026, 9, 14, &utc), None, None, &NOW),
            None
        );
        // Today, resolved to the END of today, is still ahead of NOW -- which
        // is the whole reason `on_local_day` takes the end of the day.
        assert_eq!(
            validate_access(SendLifetime::on_local_day(2026, 8, 11, &utc), None, None, &NOW),
            None,
            "a date picked as today must be publishable for the rest of today"
        );
        assert_eq!(
            validate_access(SendLifetime::on_local_day(2026, 8, 10, &utc), None, None, &NOW),
            Some(LIFETIME_DATE_PASSED)
        );
        assert_eq!(
            validate_access(SendLifetime::on_local_day(2028, 1, 1, &utc), None, None, &NOW),
            Some(LIFETIME_DATE_TOO_FAR)
        );
        // The far edge of the window, which is what `pickable_window` offers
        // and therefore what the validator must accept.
        let (_, last) = pickable_window(&NOW, &utc);
        assert_eq!(
            validate_access(
                SendLifetime::on_local_day(last.0, last.1, last.2, &utc),
                None,
                None,
                &NOW
            ),
            None,
            "the last day the calendar offers is refused by the validator behind it"
        );
    }

    /// The same instants, at the new unit, **plus the two the old one could
    /// not name**.
    ///
    /// Every whole-day assertion below is the one that stood before, written
    /// as `24 *` its old argument: the widening is not allowed to move a
    /// lifetime that already existed, and these exact strings are the claim.
    /// The hour cases are new, and they are the point -- an hour that crosses
    /// midnight lands on the NEXT civil day, which is the arithmetic a
    /// day-granular function never had to do.
    #[test]
    fn the_deletion_date_is_the_injected_now_plus_the_chosen_hours() {
        // Control: the clock is read at all. A `deletion_date` that ignored
        // its argument would fail here rather than in a month's time.
        assert_eq!(deletion_date(SendLifetime::Hours(0), &FixedClock(0)), "1970-01-01T00:00:00.000Z");
        assert_eq!(deletion_date(SendLifetime::Hours(24), &NOW), "2026-08-12T00:43:17.148Z");
        assert_eq!(deletion_date(SendLifetime::Hours(24 * 7), &NOW), "2026-08-18T00:43:17.148Z");
        assert_eq!(deletion_date(SendLifetime::Hours(24 * 30), &NOW), "2026-09-10T00:43:17.148Z");
        // The sub-day lifetimes. `NOW` is 00:43 UTC on the 11th, so one hour
        // is 01:43 the same day -- and twenty-three hours is 23:43, still the
        // same day, while twenty-four is the next. The minutes, seconds and
        // milliseconds are carried through untouched, which is what says no
        // step of this rounds to anything.
        assert_eq!(deletion_date(SendLifetime::Hours(1), &NOW), "2026-08-11T01:43:17.148Z");
        assert_eq!(deletion_date(SendLifetime::Hours(23), &NOW), "2026-08-11T23:43:17.148Z");
        // An hour that crosses midnight, which is the case a function taking
        // whole days never met: 23:30 on the 11th plus one hour is 00:30 on
        // the **12th**.
        const HALF_PAST_ELEVEN: FixedClock = FixedClock(1_786_491_000_000);
        assert_eq!(
            deletion_date(SendLifetime::Hours(0), &HALF_PAST_ELEVEN),
            "2026-08-11T23:30:00.000Z",
            "control: the fixture instant is not the one this test believes it is, so the \
             midnight crossing below would be asserting nothing"
        );
        assert_eq!(deletion_date(SendLifetime::Hours(1), &HALF_PAST_ELEVEN), "2026-08-12T00:30:00.000Z");
        // A leap day, crossed both ways, because the civil-date arithmetic is
        // hand-rolled and February is where hand-rolled date code goes wrong.
        assert_eq!(
            deletion_date(SendLifetime::Hours(24), &FixedClock(1_709_078_400_000)),
            "2024-02-29T00:00:00.000Z"
        );
        assert_eq!(
            deletion_date(SendLifetime::Hours(24), &FixedClock(1_709_164_800_000)),
            "2024-03-01T00:00:00.000Z"
        );
        assert_eq!(
            deletion_date(SendLifetime::Hours(24), &FixedClock(4_107_456_000_000)),
            "2100-03-01T00:00:00.000Z"
        );
        // The longest lifetime the picker offers, in hours, does not overflow
        // the `i64` multiply -- 720 * 3_600_000 is nowhere near it, and this
        // is the assertion that says so rather than a comment claiming it.
        assert_eq!(
            deletion_date(SendLifetime::Hours(24 * 30), &NOW),
            "2026-09-10T00:43:17.148Z"
        );
    }

    /// 2026-08-10T00:00:00Z, the same instant `send_ui`'s fixtures use, so a
    /// reader moving between the two files is reading one clock.
    const STATE_NOW: FixedClock = FixedClock(1_786_320_000_000);

    /// A live, uncapped, unexpired Send at [`STATE_NOW`], to be spoiled one
    /// field at a time. Everything below is `SendSummary { .., ..waiting() }`
    /// so that each case names only the fact it is about.
    fn waiting() -> SendSummary {
        SendSummary {
            id: "the-id".to_string(),
            name: "SAP Production".to_string(),
            access_url: "https://send.example.invalid/#a/b".to_string(),
            // A week after `STATE_NOW`.
            deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        }
    }

    /// **A live Send is `Waiting` until somebody opens it, and `Opened` from
    /// the first view on** -- capped or not, and whatever is left.
    ///
    /// This used to assert the opposite: that a live link stayed `Waiting`
    /// however often it was opened, on the strength of 5b drawing "3 of 10
    /// views - 6 d left" as `Waiting`. The owner opened a link twice and saw
    /// `Waiting`, which reads as "nobody has looked", and asked for the pill
    /// to answer the question it is read as answering. The mutant this holds
    /// out is the old rule coming back: an uncapped link, opened, `Waiting`.
    #[test]
    fn a_live_send_is_waiting_until_somebody_opens_it_and_opened_after() {
        assert_eq!(send_state(&waiting(), &STATE_NOW), SendState::Waiting);
        for (why, send) in [
            ("uncapped, opened twice", SendSummary { access_count: 2, ..waiting() }),
            ("uncapped, opened once", SendSummary { access_count: 1, ..waiting() }),
            (
                "5b's own \"3 of 10 views\" row",
                SendSummary { max_access_count: Some(10), access_count: 3, ..waiting() },
            ),
        ] {
            let state = send_state(&send, &STATE_NOW);
            assert_eq!(state, SendState::Opened, "{why}: a live link somebody opened says {state:?}");
            assert!(state.is_live(), "{why}: an opened link is not live");
        }
        // A capped link with views left and none spent is still `Waiting`:
        // the cap is not the question, the opening is.
        assert_eq!(
            send_state(&SendSummary { max_access_count: Some(10), ..waiting() }, &STATE_NOW),
            SendState::Waiting
        );
        assert!(SendState::Waiting.is_live());
        for dead in [SendState::Used, SendState::Expired, SendState::Revoked] {
            assert!(!dead.is_live(), "{dead:?} counts as a live link");
        }
    }

    /// **The precedence, with `Opened` in it: Revoked, Used, Expired,
    /// Opened, Waiting.** An opened link that is also switched off, spent or
    /// out of time says that, not `Opened` -- a pill that said a dead link
    /// had been opened would read as a live one.
    #[test]
    fn opened_gives_way_to_every_state_that_ends_the_link() {
        let opened = SendSummary { access_count: 2, ..waiting() };
        assert_eq!(
            send_state(&SendSummary { disabled: true, ..opened.clone() }, &STATE_NOW),
            SendState::Revoked
        );
        assert_eq!(
            send_state(&SendSummary { max_access_count: Some(2), ..opened.clone() }, &STATE_NOW),
            SendState::Used
        );
        assert_eq!(
            send_state(
                &SendSummary { deletion_date: "2026-08-01T00:00:00.000Z".to_string(), ..opened.clone() },
                &STATE_NOW
            ),
            SendState::Expired
        );
        assert_eq!(send_state(&opened, &STATE_NOW), SendState::Opened, "control");
    }

    #[test]
    fn a_send_is_used_the_moment_its_last_permitted_view_is_spent() {
        for (why, access_count) in [("exactly the cap", 1u32), ("somehow past it", 2)] {
            assert_eq!(
                send_state(
                    &SendSummary { max_access_count: Some(1), access_count, ..waiting() },
                    &STATE_NOW
                ),
                SendState::Used,
                "{why}"
            );
        }
        // A cap of zero is exhausted by arithmetic and not by a special case.
        assert_eq!(
            send_state(
                &SendSummary { max_access_count: Some(0), access_count: 0, ..waiting() },
                &STATE_NOW
            ),
            SendState::Used
        );
    }

    #[test]
    fn either_date_can_end_a_send_and_a_date_this_app_cannot_read_ends_nothing() {
        let past = "2026-08-09T23:59:59.000Z".to_string();
        assert_eq!(
            send_state(&SendSummary { deletion_date: past.clone(), ..waiting() }, &STATE_NOW),
            SendState::Expired
        );
        // **The expiry alone is enough**, with the deletion date still a week
        // out. This is the gap Bitwarden allows between "the link stops
        // answering" and "the record goes", and a client that read only
        // `deletionDate` would paint `Waiting` over a link that already 404s.
        assert_eq!(
            send_state(&SendSummary { expiration_date: past, ..waiting() }, &STATE_NOW),
            SendState::Expired
        );
        // The boundary is inclusive: the instant it expires, it has.
        assert_eq!(
            send_state(
                &SendSummary {
                    expiration_date: "2026-08-10T00:00:00.000Z".to_string(),
                    ..waiting()
                },
                &STATE_NOW
            ),
            SendState::Expired
        );
        // And a date this app cannot parse is **not** a date that has passed.
        // `expiry_words` has carried this rule since the screen shipped: not
        // understanding a date is not the same fact as the link being dead,
        // and guessing the safe-sounding one is how a live public link comes
        // to be ignored.
        for unreadable in ["", "not a date", "2026-08-09", "2026-13-09T00:00:00Z"] {
            assert_eq!(
                send_state(
                    &SendSummary { expiration_date: unreadable.to_string(), ..waiting() },
                    &STATE_NOW
                ),
                SendState::Waiting,
                "{unreadable:?} was read as an expiry that has passed"
            );
        }
    }

    /// **The whole of the precedence, in the cases where more than one state
    /// is true at once.** See [`send_state`] for the argument; this is the
    /// argument as assertions, and it is the part of this derivation most
    /// likely to be quietly reordered by someone adding a fifth state.
    #[test]
    fn when_several_states_are_true_at_once_exactly_one_of_them_wins() {
        let exhausted = SendSummary { max_access_count: Some(1), access_count: 1, ..waiting() };
        let expired =
            SendSummary { deletion_date: "2026-08-09T00:00:00.000Z".to_string(), ..waiting() };

        // Revoked over everything: it is the only state a person caused.
        assert_eq!(
            send_state(&SendSummary { disabled: true, ..exhausted.clone() }, &STATE_NOW),
            SendState::Revoked,
            "a disabled Send that is also out of views reported as Used, so the row would not \
             say that the owner is the one who ended it"
        );
        assert_eq!(
            send_state(&SendSummary { disabled: true, ..expired.clone() }, &STATE_NOW),
            SendState::Revoked
        );

        // Used over Expired: the cap is what ended it, and the expiry that
        // arrived afterwards changed nothing about it.
        assert_eq!(
            send_state(
                &SendSummary {
                    max_access_count: Some(1),
                    access_count: 1,
                    deletion_date: "2026-08-09T00:00:00.000Z".to_string(),
                    ..waiting()
                },
                &STATE_NOW
            ),
            SendState::Used,
            "an exhausted Send that has since expired reported as Expired, which answers a \
             question nobody asked in place of the one 5c says they do"
        );

        // Controls: each of the two is really in the state the case above
        // claims it was overridden out of.
        assert_eq!(send_state(&exhausted, &STATE_NOW), SendState::Used);
        assert_eq!(send_state(&expired, &STATE_NOW), SendState::Expired);
    }
}
