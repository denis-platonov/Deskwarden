//! The vault window's **Sent** screen: the Sends this account has published.
//!
//! Steps 3, 4 and 5 of five, in that order, and the order was the point. A
//! Send is a public URL: the only outbound publishing action in this app. The
//! design built list, then delete, then create -- **revocation before
//! publication**, so that at no commit could this app make a link it could not
//! then show and take down.
//!
//! The screen lists every Send, copies any Send's link, extends one, and
//! revokes one in two steps. **It makes none.** A Send is made from a record
//! -- `record_ui::draw_export_form`, behind the envelope on a vault item --
//! and the text composer this screen used to carry went with its `New Send`
//! button; see [`scope_subtext()`], which says where Sends come from.
//!
//! ## The one rule this file exists to keep
//!
//! **"You have no Sends" and "we could not ask" must never look the same.**
//! An empty list is a claim about the account; a failed fetch is a claim
//! about this app. [`SendPaneState`] is the type that keeps them apart, and
//! [`pane_state`] the single place the decision is made -- so no drawing
//! branch can reach an empty row list by way of an error. `SendError` already
//! carries [`crate::send::SendError::is_ambiguous`] for the same reason one
//! step earlier: a "could not check" must not render as a success.
//!
//! ## File Sends are SHOWN, never hidden
//!
//! This app cannot create a file Send (`bw send create` takes a file path,
//! and this window has no upload path -- which is why a Send made from a
//! record is always a text Send, and nothing offers a type switch that would
//! refuse). It can list and revoke one. So a file Send made in the web vault appears here with a
//! tag saying what it is. Filtering them out would make "your Sends" a lie in
//! exactly the direction that matters: an unlisted public link is one the
//! user cannot revoke from here and does not know is there.
//!
//! ## The link is shown, always
//!
//! Every row carries a Copy link button. A link shown once, at creation, and
//! never again is a support ticket; the whole point of the list is that the
//! user can get back to a link they published. The create's own banner shows
//! the new link too, but the list is what makes it durable -- which is why a
//! successful create invalidates the list rather than only reporting.
//!
//! ## Design §5b and §5c, and what this screen is not
//!
//! §5a — "Compose a Send" — is **not this file**. It is
//! [`super::record_ui::draw_export_form`], whose card header is §5a's own
//! `Send a record` and whose tick list is §5a's field-level opt-in. What this
//! file does keep for it is §5a's ACCESS block, [`draw_access_block`], and
//! the recipient row: they are drawn by that card, and live here because the
//! lifetime, the view cap and the share password are questions about a Send.
//!
//! **§5b, "Shared folder", is a full-window frame and not a screen to build.**
//! It wears the page's dark badge, which across the whole design marks the
//! frames drawn at window width (2b "Vault window", 3f, 4e, 7b) rather than
//! the panel-sized mockups, and its caption says so outright: SAME LIST +
//! DETAIL AS THE VAULT. It is the existing vault window with the Sends screen
//! in the centre column — a wider framing of surfaces that exist — plus three
//! things that do not: a `SHARING` sidebar section with `Waiting` / `Used` /
//! `Ended` sub-filters under it, a `Shared with me` row, and a per-Send detail
//! pane. The titlebar `Send a record CTRL+⇧+S` pill it draws was built, then
//! **removed at the owner's direction** and replaced by an envelope in the
//! detail pane's header strip; see [`super::record_ui::SEND_RECORD_LABEL`],
//! where that departure is argued in place. So §5b is not evidence of an
//! unbuilt screen so much as of an unbuilt *state model* — see §5c.
//!
//! **§5c, "History & states", is a feature and not a treatment.** It wants
//! four named states (`Waiting`, `Used`, `Expired`, `Revoked`) and a per-Send
//! timeline reading "Password revealed · 15:01 · Edge on Windows · Berlin, DE
//! · 84.13.…". [`SendSummary`] carries an id, a name, an access URL, a
//! deletion date and `is_file`, and [`SendRow`] paints those. The states are
//! *derivable* from fields Bitwarden's Send API does have and this crate's
//! parser does not read (`accessCount`, `maxAccessCount`, `disabled`,
//! `expirationDate`); the timeline is not, at any price — there is no
//! per-access audit in a Bitwarden Send, no recipient, no user agent and no
//! geolocation, and nothing here could invent them. Painting the four state
//! pills over an inferred state, while the card above them promises an
//! opened-at time this app cannot know, would make the richer half of §5c a
//! blank that reads as a bug. Both halves need the owner's call on what the
//! feature is before either is drawn.

use crate::local_time::LocalOffset;
use crate::send::{SendClock, SendError, SendSummary};
use crate::theme;
use eframe::egui::{self, CornerRadius};

mod shared_page;
pub use deskwarden_core::send_words as words;

/// The Shared page's own title. The rail row now says the same word (the
/// design has one name for the screen), so it no longer proves the PANE drew.
pub fn shared_title() -> &'static str {
    shared_page::title()
}

/// The Shared page's sub-line: a sentence only the pane paints, which the
/// window's reachability tests look for to know the PANE drew and not just the
/// row that leads to it.
pub fn shared_sub() -> &'static str {
    shared_page::sub()
}

/// The one line of subtext under the heading. **It is what makes the excluded
/// scope honest rather than hidden**: this screen shows every Send, including
/// the kinds this app will never be able to make, and the user is told where
/// the rest of the feature lives instead of discovering its absence.
///
/// **A Send is made from a record now**, and this line says where: the
/// owner, "for simplicity let's just send from the record itself".
pub fn scope_subtext() -> &'static str {
    crate::i18n::t("sends.scope_subtext")
}

/// [`scope_subtext()`] once person shares are in the list: design 6c's `.lnote`,
/// word for word.
fn shares_subtext() -> &'static str {
    crate::i18n::t("sends.shares_subtext")
}

/// The list's sort, drawn where design 5b draws it: the server lists Sends
/// newest first, and so does this column.
pub fn newest_label() -> &'static str {
    crate::i18n::t("sends.newest_label")
}

/// The tag drawn on a Send this app could not have created.
pub fn file_tag() -> &'static str {
    crate::i18n::t("sends.file_tag")
}

/// What the tag means, spelled out, when the list actually contains one.
///
/// **A three-letter tag is a label, not an explanation.** A user who sees
/// `FILE` beside a Send learns that this row differs from the others and
/// nothing about how -- in particular not that the two buttons on it still
/// work. The sentence is the design's own
/// (`2026-08-30-sends-without-the-cli-design.md`, section 2), and it says the
/// limit and the remedy in that order: this app sends text, and a file Send
/// made elsewhere is still yours to copy or revoke from here.
///
/// Painted only when a file Send is present, so a list of text Sends is not
/// told about a restriction it has not met.
pub fn file_send_explanation() -> &'static str {
    crate::i18n::t("sends.file_send_explanation")
}

/// What a Send **read from a link** needs, when reading one fails for want of
/// the CLI.
///
/// The one genuine subtraction in dropping `bw.exe` for Sends, and it is said
/// as a missing tool rather than left to surface as a bad link: a user told
/// "that link could not be read" goes and checks the link, which is fine.
/// The second sentence is there because without it the first reads as "Sends
/// are broken", which is false in three operations out of four.
pub fn receive_needs_the_cli() -> &'static str {
    crate::i18n::t("sends.receive_needs_the_cli")
}

/// What the pane says when the account genuinely has no Sends. A **claim**,
/// and only reachable from a fetch that succeeded -- see [`pane_state`].
pub fn empty_headline() -> &'static str {
    crate::i18n::t("sends.empty_headline")
}
pub fn empty_detail() -> &'static str {
    crate::i18n::t("sends.empty_detail")
}

/// What the pane says when the fetch failed. Deliberately shares not one word
/// with [`empty_headline()`]: these two blocks are the pair that must never be
/// mistaken for each other, and the tests below assert the separation over
/// the glyphs actually painted rather than over the enum.
pub fn failed_headline() -> &'static str {
    crate::i18n::t("sends.failed_headline")
}

/// The extra sentence an **ambiguous** failure gets, on top of the error's own
/// message. `SendError::is_ambiguous` exists because "could not check" must
/// never render as success, and the strongest form of that untruth on this
/// screen is a blank pane that reads as "you have none".
pub fn ambiguous_detail() -> &'static str {
    crate::i18n::t("sends.ambiguous_detail")
}

/// What the pane says while the CLI has not answered yet.
pub fn loading_label() -> &'static str {
    crate::i18n::t("sends.loading_label")
}

/// One drawn row: everything the pane paints for one Send, and nothing else.
///
/// Built by [`row_from`] out of a [`SendSummary`], so the wording of the
/// expiry -- the only computed field -- is decided once, in a pure function,
/// rather than inside the drawing closure where no test in this crate could
/// reach it.
/// **What this PC filed about a Send it made from a record** -- see
/// `crate::sent_history`. A Send made anywhere else has none, and its row and
/// detail say only what the server says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SentFacts {
    /// Who it went to, as typed; empty when nobody was named.
    pub recipient: String,
    /// The vault item it was made from -- what `Open record` opens.
    pub item_id: String,
    /// The names of the fields that went.
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendRow {
    /// See [`SentFacts`]. `None` for a Send this PC has no entry for.
    pub sent: Option<SentFacts>,
    /// The Send's id. Not painted; carried because step 4's revoke needs it
    /// and a row that cannot name itself is a row that cannot be deleted.
    pub id: String,
    pub name: String,
    /// The expiry **in words**, already relative to a clock. See
    /// [`expiry_words`].
    pub expiry: String,
    /// A Send this app could not have made. Shown, never filtered.
    pub is_file: bool,
    /// The public URL. What Copy link puts on the clipboard.
    pub access_url: String,
    /// Design §5c's state, as [`crate::send::send_state`] derived it from the
    /// summary and the same clock the expiry was worded against.
    ///
    /// Held on the row rather than re-derived in the painter for
    /// [`expiry`](SendRow::expiry)'s reason: one clock read per list, decided
    /// in a pure function, so two cells of one row cannot disagree about what
    /// time it is.
    pub state: crate::send::SendState,
    /// How many times the link has been opened, and the cap it is counted
    /// against -- `None` for "as often as the recipient likes".
    ///
    /// Carried raw rather than pre-worded because the detail pane draws them
    /// as a fraction AND as a bar, and a string could only be one of the two.
    /// The words the SUBTITLE uses are still decided once, in
    /// [`row_subtitle`].
    pub access_count: u32,
    pub max_access_count: Option<u32>,
    /// Whether opening the link needs the share password. 5b's `link only`
    /// row, in the one direction worth printing; see [`row_subtitle`].
    pub has_password: bool,
    /// **5c's first line, as much of it as this client can actually know.**
    ///
    /// 5c opens "Opened once, 40 minutes after it was sent", because whether
    /// it was used is the question people actually have. The *when* half of
    /// that is not derivable -- there is no per-access record in a Bitwarden
    /// Send -- and the *whether* half is. So the sentence says what was
    /// opened and what is left, and says nothing about when, rather than
    /// leaving 5c's premise unanswered on a screen whose whole subject it is.
    /// See [`activity_sentence`].
    pub activity: String,
    /// When the link stops answering, in words -- the detail pane's `Expires`
    /// row.
    ///
    /// **Its own field beside [`expiry`](SendRow::expiry), which is NOT the
    /// same date.** That one is `deletion_date`, when the record goes;
    /// Bitwarden lets a link stop answering some time before that, and the
    /// two being one field is precisely how a dead link comes to be described
    /// as live. See [`crate::send::SendSummary::expiration_date`].
    pub expires: String,
    /// When the record itself is removed, in words -- the detail pane's
    /// `Deleted` row, and the same date [`expiry`](SendRow::expiry) is worded
    /// from.
    pub deletes: String,
    /// Whether the detail pane offers **Extend** for this Send: it has an
    /// end this app can read and move. See [`can_extend`].
    pub extendable: bool,
}

/// Whether a Send has an end an Extend could move: a deletion date this app
/// can read that is not `send::NEVER_DELETION_DATE`, or an expiry of its own.
///
/// **A Send that lasts forever is not offered one**, rather than offered a
/// button that changes nothing: `send::extend_dates` leaves "never" as it is,
/// so the press would come back reading "now lasts 7 more days" over dates
/// that did not move. A deletion date this app cannot read is not offered one
/// either, for `extend_dates`' own rule -- it refuses to move a date it
/// cannot read, and a button that can only fail is not a button to draw.
pub fn can_extend(send: &SendSummary) -> bool {
    let never = parse_iso_utc_millis(crate::send::NEVER_DELETION_DATE);
    let Some(deletion) = parse_iso_utc_millis(&send.deletion_date) else {
        return false;
    };
    let expires = !send.expiration_date.is_empty();
    Some(deletion) != never || expires
}

/// What the pane shows this frame.
///
/// Four states and not three: `Empty` and `Failed` are separate variants
/// precisely so that no drawing branch can arrive at "draw no rows" from an
/// error. A single `Vec<SendRow>` plus an `Option<String>` error would make
/// the empty-vs-failed confusion a matter of remembering to check the second
/// field in the right order, which is the class of bug this window keeps
/// having to un-write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendPaneState {
    /// Nothing has been asked yet, or the answer has not come back.
    /// **Not `Empty`** -- an unanswered question is not an answer.
    Loading,
    /// The CLI answered, and the answer was "none".
    Empty,
    /// The CLI answered with these.
    Rows(Vec<SendRow>),
    /// The CLI could not be asked, or could not be understood.
    Failed {
        /// `SendError::user_message`'s own wording. Not re-written here: a
        /// second copy is a second thing to keep true.
        message: String,
        /// `SendError::is_ambiguous`. Adds [`ambiguous_detail()`].
        ambiguous: bool,
    },
}

impl SendPaneState {
    /// Whether this state is a **claim about the account** rather than about
    /// this app's ability to ask. Only `Empty` and `Rows` are.
    ///
    /// Exists so the badge rule and the pane cannot disagree about what a
    /// failure means -- see [`SendFetch::badge_count`].
    pub fn is_an_answer(&self) -> bool {
        matches!(self, SendPaneState::Empty | SendPaneState::Rows(_))
    }
}

/// What the window holds between frames for this screen.
///
/// Modelled on `vault_window::AuxList` -- the same three questions, one
/// answer each -- with one deliberate difference: the failure is stored
/// *inside* `result` rather than beside it. `AuxList` keeps `items` and
/// `error` as separate `Option`s, and that shape is exactly the one where a
/// caller can read the first and forget the second. Here there is one
/// `Option<Result<..>>`, so "not asked" and "asked and failed" are different
/// values of the same field and every reader must pass through both.
#[derive(Default)]
pub struct SendFetch {
    /// `None` means the question has not been answered in this visit.
    pub result: Option<Result<Vec<SendSummary>, SendError>>,
    /// A background thread is running. Cleared by the drain, **before** any
    /// currency check, for the reason the TOTP and aux drains give: gating
    /// the clear on currency is how a flag like this latches forever.
    pub in_flight: bool,
    /// Which question the current `result` is an answer to.
    ///
    /// **This is what makes `invalidate` real.** Bumped by every invalidate,
    /// carried by every spawn, and compared by [`apply_answer`]. Without it,
    /// a fetch started on one visit and landing after the user has left is
    /// written into `result` anyway -- so the next visit finds `result`
    /// already `Some`, `wants_fetch` false, and shows the *previous* visit's
    /// list with no refetch. That is precisely the stale list the refetch
    /// policy exists to prevent, arrived at through the code that was
    /// supposed to prevent it. See
    /// `a_late_answer_from_the_visit_before_is_dropped_and_the_next_visit_asks_again`.
    ///
    /// Private, and there is no setter: [`invalidate`] is the only thing that
    /// may move it, so "the tag changed" and "the answer is stale" cannot
    /// drift apart.
    ///
    /// [`apply_answer`]: SendFetch::apply_answer
    /// [`invalidate`]: SendFetch::invalidate
    generation: u64,
    /// Whether the Sends screen was up on the PREVIOUS frame.
    ///
    /// **Owned here rather than beside the fetch in the frame closure**, and
    /// private, so that the refetch policy cannot be separated from the state
    /// it acts on. It used to be a `let mut was_on_sends` local, with the
    /// whole decision written out as an `if` in the render closure -- and
    /// logic inside that closure is logic no test in this crate can run. The
    /// measured consequence: replacing the `if`'s body with a log line left
    /// the entire suite green while leaving Sends silently stopped dropping
    /// the list, so a returning user saw the previous visit's Copy links
    /// forever. The decision is [`note_screen`] now, and it is tested
    /// directly.
    ///
    /// [`note_screen`]: SendFetch::note_screen
    was_selected: bool,
}

impl SendFetch {
    /// Whether the window should start a fetch this frame.
    ///
    /// A pure predicate rather than three conditions inside the render
    /// closure, for the reason `AuxList::wants_fetch` gives: every failure
    /// mode here is "reachable but wrong" rather than "does not compile". A
    /// missing `in_flight` check spawns a `bw` child per frame -- sixty
    /// processes a second -- and a missing `result` check refetches a list it
    /// already holds on every frame the screen is open.
    ///
    /// A **failed** fetch is not retried automatically: `result` is `Some`,
    /// so this is false. The retry is the pane's own Try again button, or
    /// leaving the screen and coming back. Retrying a dead CLI at 60Hz is the
    /// same defect in a different costume.
    pub fn wants_fetch(&self, selected: bool) -> bool {
        selected && self.wants_fetch_now()
    }

    /// **The same question with the screen taken out of it**, for the readers
    /// that are not the Sends screen.
    ///
    /// Design 5d put two of them on the vault screen -- the `shared` pill on
    /// every row and the read pane's `SHARING` card -- and a list fetched only
    /// while the Sends screen is up is a pill that appears after a detour
    /// through a screen the user had no reason to visit.
    ///
    /// Still one fetch per visit and not a poll: the only thing that clears
    /// `result` is [`invalidate`](Self::invalidate). `wants_fetch` is this
    /// with the screen gate in front of it, so the Sends screen's own policy
    /// and its tests are unchanged.
    pub fn wants_fetch_now(&self) -> bool {
        self.result.is_none() && !self.in_flight
    }

    /// The tag a fetch started **now** should carry back with its answer.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Forget the answer, so the next frame asks again.
    ///
    /// `in_flight` is deliberately NOT cleared -- a thread is still running,
    /// and clearing it would let a second one start. **That is only safe
    /// because the generation moves at the same instant**: the running
    /// thread's answer is now tagged with a generation this value no longer
    /// holds, so [`apply_answer`] drops it. `AuxList::invalidate` says the
    /// same thing about its own generation check; this line without the bump
    /// is the same comment attached to nothing.
    ///
    /// [`apply_answer`]: SendFetch::apply_answer
    pub fn invalidate(&mut self) {
        self.result = None;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Take -- or drop -- an answer that a background fetch has reported.
    ///
    /// **The whole drain, as one pure function.** The window's drain is a
    /// `try_recv` inside the frame closure, which no test in this crate can
    /// run; keeping the decision here rather than there is what makes the
    /// late-answer rule testable at all instead of pinned in source.
    ///
    /// `in_flight` is cleared whatever the tag says: the thread that set it
    /// has finished, and a currency-gated clear is how a flag like this
    /// latches forever.
    ///
    /// Returns whether the answer was kept, for the caller's log line.
    pub fn apply_answer(
        &mut self,
        tag: u64,
        result: Result<Vec<SendSummary>, SendError>,
    ) -> bool {
        self.in_flight = false;
        if tag != self.generation {
            return false;
        }
        self.result = Some(result);
        true
    }

    /// **The refetch policy, applied.** Tell the fetch which screen the frame
    /// is drawing; if the user has just left Sends, the list it fetched is
    /// dropped so the next visit asks again.
    ///
    /// The whole of the decision, so that the frame closure carries none of
    /// it: the rule ([`should_invalidate_on_leave`]), the action
    /// ([`invalidate`]) and the remembering are one call with one argument.
    /// A frame that calls this has the policy; a frame that does not has no
    /// half of it left behind to look correct. That is the point -- the
    /// previous shape spelled all three out in the render closure, where an
    /// edit that kept the `if` and dropped the `invalidate` was invisible to
    /// every test in this file.
    ///
    /// Must be called BEFORE [`wants_fetch`] in the same frame: the whole
    /// value of dropping the list is that the gate below sees `None` on the
    /// frame the user returns.
    ///
    /// [`invalidate`]: SendFetch::invalidate
    /// [`wants_fetch`]: SendFetch::wants_fetch
    pub fn note_screen(&mut self, now_selected: bool) {
        if should_invalidate_on_leave(self.was_selected, now_selected) {
            self.invalidate();
        }
        self.was_selected = now_selected;
    }

    /// What the sidebar's Sends badge should read, or `None` for "unknown".
    ///
    /// **A failure is `None`, not `Some(0)`.** This is the same rule as the
    /// pane's, applied to the eight pixels most likely to be read at a
    /// glance: a `0` beside Sends is a claim that nothing is published, and a
    /// fetch that failed does not know that. `sidebar::badge_text` already
    /// draws `None` as an en dash for exactly this reason.
    pub fn badge_count(&self) -> Option<usize> {
        match self.result.as_ref()? {
            Ok(sends) => Some(sends.len()),
            Err(_) => None,
        }
    }

    /// [`badge_count`](Self::badge_count) and design 5b's three sub-row
    /// counts, **in one value derived in one pass against one clock**.
    ///
    /// The clock is a parameter for `crate::send`'s standing reason -- three
    /// of the four states are readings of a date against now, so a function
    /// that reached for the wall clock could only be tested for the shape of
    /// its answer and never for its content.
    ///
    /// It is one call and not four because the four badges are four cells of
    /// one row of arithmetic: `waiting + used + ended == all` is a property
    /// of the SAME list read at the SAME instant, and two calls a frame apart
    /// (or against two clocks) would draw a rail whose sub-rows do not add up
    /// to their parent. `sidebar::SendCounts::over` is where the tallying
    /// happens; this is only the "did the fetch answer at all" half, which is
    /// `badge_count`'s rule unchanged: a failure is `None`, never a set of
    /// zeroes.
    pub fn counts(&self, now: &dyn SendClock) -> Option<crate::vault_window::sidebar::SendCounts> {
        match self.result.as_ref()? {
            Ok(sends) => Some(crate::vault_window::sidebar::SendCounts::over(
                sends.iter().map(|send| crate::send::send_state(send, now)),
            )),
            Err(_) => None,
        }
    }
}

/// Whether leaving the Sends screen should drop the list it fetched.
///
/// **The refetch policy, as one testable rule.** The list is fetched once per
/// visit: entering the screen asks, leaving it forgets, and the pane's Try
/// again button asks again without leaving.
///
/// Why not "once per window" (the `AuxList` policy): a Send is a public link
/// with a server-side lifetime, and it can be deleted or expire without this
/// app doing anything. A stale Sends list offers Copy link for a URL that
/// 404s and -- once step 4 lands -- a Revoke button for something already
/// gone. That is a correctness problem, not a cosmetic one.
///
/// Why not a timer: a timer spawns a `bw` child on a schedule nobody asked
/// for, including while the window sits idle in the tray, and the staleness it
/// removes is exactly the staleness a deliberate navigation already removes.
/// The cost of this rule is one CLI spawn per visit to one screen.
pub fn should_invalidate_on_leave(was_selected: bool, now_selected: bool) -> bool {
    was_selected && !now_selected
}

/// The **single** place a fetch outcome becomes something drawable.
///
/// `result` is `None` for "not answered yet" -- whether or not a thread has
/// been started -- and that is why `in_flight` is not a parameter: a frame
/// before the spawn and a frame during it are the same thing to the user, and
/// giving them different pane states would mean an "empty" flash on the first
/// frame of every visit.
pub fn pane_state(
    result: Option<&Result<Vec<SendSummary>, SendError>>,
    now: &dyn SendClock,
    zone: &dyn LocalOffset,
) -> SendPaneState {
    match result {
        None => SendPaneState::Loading,
        Some(Err(e)) => SendPaneState::Failed {
            message: e.user_message().to_string(),
            ambiguous: e.is_ambiguous(),
        },
        Some(Ok(sends)) if sends.is_empty() => SendPaneState::Empty,
        Some(Ok(sends)) => SendPaneState::Rows(rows_from(sends, now, zone)),
    }
}

/// **The rows, with what this PC filed about each** -- the recipient on the
/// row's second line (`to m.reyes · ...`, design 5b's own opening), and the
/// record and fields the detail pane's `Open record` and `WHAT WAS SHARED`
/// need. Anything that is not rows passes through untouched.
pub fn with_sent_facts(
    state: SendPaneState,
    history: &crate::sent_history::SentHistory,
) -> SendPaneState {
    match state {
        SendPaneState::Rows(rows) => SendPaneState::Rows(
            rows.into_iter()
                .map(|mut row| {
                    if let Some(entry) = history.for_send(&row.id) {
                        let recipient = entry.recipient.trim().to_string();
                        if !recipient.is_empty() {
                            let short = recipient.split('@').next().unwrap_or(&recipient);
                            row.expiry = crate::i18n::tf("sends.to_recipient_expiry", &[("short", short), ("expiry", &row.expiry.to_string())]);
                        }
                        row.sent = Some(SentFacts {
                            recipient,
                            item_id: entry.item_id.clone(),
                            fields: entry.fields.clone(),
                        });
                    }
                    row
                })
                .collect(),
        ),
        other => other,
    }
}

/// Every summary becomes a row, **including the file ones**. There is no
/// filter here and there must not be one; see the module docs.
pub fn rows_from(
    sends: &[SendSummary],
    now: &dyn SendClock,
    zone: &dyn LocalOffset,
) -> Vec<SendRow> {
    sends.iter().map(|send| row_from(send, now, zone)).collect()
}

/// One summary to one row.
///
/// A Send with no name is drawn as `(no name)` rather than as an empty
/// string: `bw` allows it, and a row with nothing where the name goes reads
/// as a rendering failure rather than as the Send it is.
pub fn row_from(send: &SendSummary, now: &dyn SendClock, zone: &dyn LocalOffset) -> SendRow {
    SendRow {
        sent: None,
        id: send.id.clone(),
        name: if send.name.trim().is_empty() {
            crate::i18n::t("sends.no_name").to_string()
        } else {
            send.name.clone()
        },
        expiry: row_subtitle(send, now),
        is_file: send.is_file,
        access_url: send.access_url.clone(),
        state: crate::send::send_state(send, now),
        access_count: send.access_count,
        max_access_count: send.max_access_count,
        has_password: send.has_password,
        activity: activity_sentence(send, now),
        expires: date_words(&send.expiration_date, now, zone, no_expiry_of_its_own()),
        deletes: date_words(&send.deletion_date, now, zone, deletion_date_unknown()),
        extendable: can_extend(send),
    }
}

/// **Design 5c's headline, reduced to what this client can stand behind.**
///
/// # What 5c wanted and what is here
///
/// 5c's card reads "Opened once, 40 minutes after it was sent", and under it
/// a per-access timeline: `Password revealed - 15:01 - Edge on Windows -
/// Berlin, DE - 84.13.…`. **None of the second half exists at any price.** A
/// Bitwarden Send carries `accessCount` and nothing else about access: no
/// per-open record, no user agent, no address, no geolocation, and no time of
/// any particular open. Building it would mean the owner's server logging
/// every access with an IP, which is their decision and not a gap in this
/// screen.
///
/// So the detail pane draws **no Activity card at all** rather than a
/// labelled empty box waiting for one, and this sentence is what takes its
/// place: the one fact behind 5c's premise, stated in words, on the first
/// line of the pane. "Opened once" is here. "40 minutes after it was sent" is
/// not, and is not alluded to.
///
/// # Why the state is not simply re-printed
///
/// The pill beside the title already says `Used`. This says the *arithmetic*
/// the pill is a summary of -- how many opens happened, how many are left,
/// and for `Revoked`, what would undo it. A sentence that only restated the
/// pill would be the labelled empty box in prose.
pub fn activity_sentence(send: &SendSummary, now: &dyn SendClock) -> String {
    let opened = match send.access_count {
        0 => crate::i18n::t("sends.nobody_opened").to_string(),
        n => crate::i18n::tn("sends.opened_times", n as u64, &[]),
    };
    match crate::send::send_state(send, now) {
        // Somebody switched the link off -- in another Bitwarden app, since
        // this one no longer does: its Revoke deletes the Send. There is no
        // undo to name here, so the sentence says what is true of the link
        // and stops. Not the word "revoke", which on this screen means the
        // Send is gone rather than switched off.
        crate::send::SendState::Revoked => {
            crate::i18n::tf("sends.activity_revoked", &[("opened", &opened)])
        }
        crate::send::SendState::Used => {
            crate::i18n::tf("sends.activity_used", &[("opened", &opened)])
        }
        crate::send::SendState::Expired => {
            crate::i18n::tf("sends.activity_expired", &[("opened", &opened)])
        }
        // Both live states say the same kind of thing -- what has been
        // opened and what is left -- because the first half of the sentence
        // is already the difference between them ("Nobody has opened this
        // link" against "Opened twice").
        crate::send::SendState::Waiting | crate::send::SendState::Opened => match (
            send.max_access_count,
            send.access_count,
        ) {
            // The remaining budget, which is the fact a live capped link is
            // actually about. Saturating rather than wrapping: a server that
            // reported more opens than the cap while still calling the Send
            // live would otherwise print four billion views left.
            (Some(cap), used) => {
                let left = cap.saturating_sub(used);
                crate::i18n::tn("sends.activity_views_left", left as u64, &[("opened", &opened)])
            }
            (None, _) => crate::i18n::tf("sends.activity_unlimited", &[("opened", &opened)]),
        },
    }
}

/// What the detail pane says where a Send has no expiry of its own -- the
/// ordinary case for a Send made by this app's composer, which sets a
/// lifetime rather than a separate expiry.
///
/// **Not "never".** The record still goes on its deletion date and the link
/// goes with it, so "never" would be the one wrong word available here; the
/// pane prints this beside a `Deleted` row that gives the actual date.
pub fn no_expiry_of_its_own() -> &'static str {
    crate::i18n::t("sends.no_expiry_of_its_own")
}

/// What the detail pane says for a deletion date it could not read.
///
/// `expiry_words` has refused to guess "Expired" from an unparseable date
/// since this screen shipped, for the reason it gives: this app failing to
/// understand a date is not the same fact as the link being dead. Same rule,
/// same wording style.
pub fn deletion_date_unknown() -> &'static str {
    crate::i18n::t("sends.deletion_date_unknown")
}

/// One stored date as the detail pane prints it: the user's own day and time,
/// then how far off it is, or `absent` when the field is empty or
/// unparseable.
///
/// **Relative AND absolute, not one or the other.** `expiry_words` gives the
/// list rows "Expires in 3 days", which is the right answer for a row that is
/// scanned; a detail pane is what somebody opens when that is not precise
/// enough, and an absolute instant with no "in 3 days" beside it puts the
/// arithmetic back on the reader. The absolute half is deliberately NOT
/// printed by the list rows, so the two surfaces stay different rather than
/// redundant.
pub fn date_words(
    date: &str,
    now: &dyn SendClock,
    zone: &dyn LocalOffset,
    absent: &'static str,
) -> String {
    let Some(at) = parse_iso_utc_millis(date) else {
        return absent.to_string();
    };
    let relative = relative_words(at - now.now_unix_millis());
    format!("{when} \u{00b7} {relative}", when = at_words(at, zone))
}

/// An instant as `17 Aug 2026, 14:20`, in the user's **own** timezone.
///
/// The zone is a parameter, and threading one all the way down through
/// [`pane_state`] and [`rows_from`] to get it here is the point rather than
/// the cost. This file's standing rule is that nothing which decides what a
/// date SAYS may read the machine for itself -- `now` has been a parameter
/// since the screen shipped, and `zone` joined it when the composer's expiry
/// line stopped naming the UTC day. A detail pane printing an absolute
/// wall-clock instant is the strongest case for that rule, not an exception
/// to it: read off `SystemZone` here, its every assertion would say something
/// different on a runner in another timezone, or on the same runner in March.
fn at_words(millis: i64, zone: &dyn LocalOffset) -> String {
    crate::local_time::format_day_time(crate::local_time::local_parts(millis, zone))
}

/// `in 3 days` / `23 hours ago`, from a signed millisecond delta.
///
/// Hours below a day and days above, which is what 5b prints on both sides of
/// its own list ("expires in 3 h", "2 d ago"): a link with four hours left
/// described as "in 0 days" is the arithmetic slip that makes a countdown
/// useless exactly when it matters.
fn relative_words(remaining: i64) -> String {
    let past = remaining < 0;
    let magnitude = remaining.unsigned_abs();
    let hours = magnitude / crate::local_time::MILLIS_PER_HOUR.unsigned_abs();
    let days = magnitude / crate::local_time::MILLIS_PER_DAY.unsigned_abs();
    let amount = if days >= 1 {
        crate::i18n::tn("sends.rel_days", days, &[])
    } else if hours >= 1 {
        crate::i18n::tn("sends.rel_hours", hours, &[])
    } else {
        crate::i18n::t("sends.rel_under_an_hour").to_string()
    };
    if past {
        crate::i18n::tf("sends.rel_ago", &[("amount", &amount)])
    } else {
        crate::i18n::tf("sends.rel_in", &[("amount", &amount)])
    }
}

/// The row's second line, as design §5b writes it: what the link needs, how
/// many views are left, and when it ends, separated by the design's own
/// middot.
///
/// # What is here, what is not, and why
///
/// 5b's five rows read "to m.reyes - 40 min ago", "link only - 3 of 10 views
/// - 6 d left", "to j.abara - expires in 3 h", "to contractor@vantage.io -
///   never opened" and "revoked by you - 2 d ago". **Only the middle one is
///   derivable today.** A recipient address is `emails` on the wire and this
///   client neither sets it nor reads it; "40 min ago" and "2 d ago" are a
///   `revisionDate` relative to now, which is available but says nothing until
///   there is a per-access record to date -- see the `5c` timeline, which this
///   pass deliberately did not build.
///
/// **"link only" is omitted and its opposite is not.** The design prints it
/// on the one row that has no password, and printing it on every unprotected
/// row here would put four words of nothing on the majority of Sends this app
/// creates (the composer's password is off by default). A password, on the
/// other hand, is the notable fact -- it is the difference between a link
/// that is the whole credential and one that is not -- so it is said and its
/// absence is not.
///
/// # Why a dead link has no expiry on it
///
/// The expiry is [`expiry_words`] unchanged and it is last, for 5b's reason:
/// it is the only segment that keeps moving. But it is **omitted entirely
/// unless the link is still live**, and that is not tidiness -- it is the one
/// thing this line could say that would be false.
///
/// `expiry_words` reads `deletion_date`, and a Send can be dead for two
/// reasons that date knows nothing about: its views can be spent, and its
/// `expiration_date` can pass while the record lives on until deletion. Both
/// leave a row whose pill says `Used` or `Expired` beside words that say
/// "Expires in 7 days". The pill is right and the words are wrong, so the
/// words go: a state that has ended is fully described by the pill that names
/// it, and this line goes back to carrying only what the pill cannot say.
pub fn row_subtitle(send: &SendSummary, now: &dyn SendClock) -> String {
    let mut parts: Vec<String> = Vec::new();
    if send.has_password {
        parts.push(password_segment().to_string());
    }
    match (send.max_access_count, send.access_count) {
        // Capped: the design's own "3 of 10 views", which says the remaining
        // budget and the spent one in one phrase.
        (Some(cap), used) => parts.push(crate::i18n::tf(
            "sends.subtitle_views_of_cap",
            &[("used", &used.to_string()), ("cap", &cap.to_string())],
        )),
        // Uncapped and untouched: nothing. "0 views" on a link nobody has
        // opened yet reads as a failure rather than as a beginning, and the
        // state pill beside it already says `Waiting`.
        (None, 0) => {}
        (None, used) => parts.push(crate::i18n::tn("sends.subtitle_opened_times", used as u64, &[])),
    }
    if crate::send::send_state(send, now).is_live() {
        parts.push(expiry_words(&send.deletion_date, now));
    }
    parts.join(" \u{00b7} ")
}

/// What the subtitle says about a Send whose link is not the whole
/// credential.
pub fn password_segment() -> &'static str {
    crate::i18n::t("sends.password_segment")
}

/// Milliseconds in a day. Same constant `send.rs` uses, spelled here because
/// that one is private to it.
const MILLIS_PER_DAY: i64 = 86_400_000;

/// The expiry of a Send **in words**, relative to `now`.
///
/// `bw send list` reports `deletionDate` as `2026-08-18T00:43:17.148Z` -- an
/// absolute UTC instant. A row that showed it verbatim would be asking the
/// user to do date arithmetic against a timestamp with milliseconds in it, on
/// a screen whose whole subject is "how long is this link alive".
///
/// The unparseable case is its own wording and **not** "Expired": this app
/// not understanding a date is not the same as the link being dead, and
/// guessing the safe-sounding one of those two is how a live public link
/// comes to be ignored.
pub fn expiry_words(deletion_date: &str, now: &dyn SendClock) -> String {
    let Some(at) = parse_iso_utc_millis(deletion_date) else {
        return crate::i18n::t("sends.expiry_unknown").to_string();
    };
    let remaining = at - now.now_unix_millis();
    if remaining <= 0 {
        return expired_label().to_string();
    }
    let days = remaining / MILLIS_PER_DAY;
    match days {
        0 => crate::i18n::t("sends.expires_today").to_string(),
        1 => crate::i18n::t("sends.expires_tomorrow").to_string(),
        d => crate::i18n::tn("sends.expires_in_days", d as u64, &[]),
    }
}

/// **`crate::send`'s parser, re-exported rather than owned.**
///
/// This function was written here, and it moved when the states pass needed
/// the same bytes read on the other side of the seam: `send::send_state`
/// compares `expiration_date` and `deletion_date` against a clock, and it
/// lives beside the type those are fields of. Two parsers for one wire format
/// agree only by coincidence, and this file already carries the scar of that
/// -- `send::lifetime_label` is here in re-export form for the same reason,
/// after a duration was spelled twice and the two spellings drifted.
///
/// The name is kept and the path is kept, so `record_ui`'s certificate dates
/// -- the one caller outside this file -- still read
/// `send_ui::parse_iso_utc_millis` and are unaffected by where the arithmetic
/// now lives.
pub use crate::send::parse_iso_utc_millis;

/// What a frame of this pane reports back to `vault_window::run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendUiAction {
    None,
    /// Put this **row's own** URL on the clipboard. The URL travels in the
    /// action rather than an index, so there is no second lookup on the far
    /// side that could resolve to a different row than the one clicked.
    CopyLink(String),
    /// Ask again. Both the Try again button on a failure and the Refresh
    /// button in the header report this.
    Refresh,
    /// The inline notice band was clicked away.
    DismissNotice,
    /// **Step one of two.** The Delete button on a row was pressed. Nothing
    /// is destroyed by this: it asks the window to put that row -- and only
    /// that row -- into the confirming state, which is what redraws it with
    /// the confirmation.
    ///
    /// The id travels in the action for [`CopyLink`](Self::CopyLink)'s
    /// reason: it is read off the row that was clicked and off nothing else,
    /// so there is no second lookup on the far side that could resolve to a
    /// different Send. For a destructive operation that is not a nicety --
    /// revoking the wrong link is not undoable.
    AskDelete(String),
    /// `Open record`: show the vault item this Send was made from.
    OpenRecord(String),
    /// Spec B §7's "Change password": open the item this Send was made
    /// from in its editor.
    ChangePassword(String),
    /// **Step two of two.** The confirmation's own destructive button was
    /// pressed, on the row named here.
    ///
    /// Carries the name as well as the id, again off the clicked row, because
    /// the report the user is shown afterwards has to say WHICH Send was
    /// revoked -- and by then the list it came from has been thrown away and
    /// refetched.
    ConfirmDelete { id: String, name: String },
    /// The confirmation was declined. Its button occupies the pixels the
    /// Delete button was drawn in -- see [`draw_row`].
    CancelDelete,
    /// **Design 5b's Extend**: push this Send's dates out by
    /// `send::EXTEND_BY_DAYS`. One step -- it destroys nothing -- and the id
    /// and the name travel in it for [`ConfirmDelete`](Self::ConfirmDelete)'s
    /// reasons: read off the Send that was on screen, and named again in the
    /// report after the list has been thrown away.
    Extend { id: String, name: String },
}

/// **A [`SendUiAction`] that this pane produced, which cannot be thrown away
/// in silence.**
///
/// Every earlier pin over the seam between [`draw_send_pane`] and
/// `vault_window::apply_send_action` was a statement about the CALL -- its
/// spelling, its arguments, its brace depth -- and each was defeated by a
/// shadow written one layer outside what it pinned:
///
/// ```ignore
/// let send_action = { drop(send_action); send_ui::SendUiAction::None };
/// let send_action = if send_delete.report.is_some() { None } else { send_action };
/// let send_action = if items.is_empty() { send_action } else { None };
/// ```
///
/// The frame click tests answer those by pressing the real controls, but they
/// can only answer a shadow gated on a state the FIXTURE CONSTRUCTS. The
/// third one above was measured green through a click test whose doc claimed
/// it "covers every state a shadow can plausibly be gated on": the harness
/// loads a vault, `items` is in scope at the call, and the harness's vault
/// was empty -- so every real user, who has at least one item, got a wholly
/// dead Sends pane. Enumerating states loses that race by construction,
/// because the mutant picks its gate AFTER reading the fixture.
///
/// It is a linear value: the action lives inside it,
/// [`into_action`](Self::into_action) is the ONLY way out, and that method
/// consumes `self`. A verdict that reaches its `Drop` still holding an
/// action was **abandoned**, and the drop is counted in
/// [`abandoned_in_this_thread`].
///
/// **THE CLAIM THIS DOC USED TO MAKE HERE WAS FALSE, AND WAS MEASURED
/// FALSE.** It said the count "does not depend on which states a fixture
/// happens to build". A drop is only COUNTED when a test executes the
/// discarding branch, so a gated shadow still needs the fixture to build
/// its state -- the requirement was weakened from "build the state AND
/// assert on the action" to "build the state", not removed. The evidence
/// was already in the numbers that shipped the claim: the `items` shadow
/// died in 4 tests, all in the populated fixture, and its mirror died in
/// exactly 1, in the empty one. A state-independent hold would have killed
/// both in every frame test that draws this pane. A sixth state was then
/// found green against the whole suite -- `search`, the vault window's own
/// search box, live at the pane and never made non-empty by any test before
/// reaching the Sends screen.
///
/// **So the SITE was deleted, which is what actually closed the class.**
/// `vault_window::run` has no binding between the pane and
/// `apply_send_action`: the panel closure returns the verdict and that
/// expression is written directly as the applier's first argument, and the
/// pane's model is written inline at its one use rather than bound above
/// the panel. There is no name to shadow, so there is no frame state left
/// to gate on. See
/// `send_delete_wiring::the_applier_takes_the_panel_with_no_binding_between`.
///
/// **PRIVACY IS THE LOAD-BEARING PART OF THIS TYPE, NOT THE DROP COUNTER.**
/// The tuple field and [`seal`](Self::seal) are private to this module, so
/// `vault_window` cannot mint a verdict carrying a different action; the
/// most it can express is dropping a real one for
/// [`no_sends_screen_this_frame`]. The counter was measured contributing
/// nothing on its own: a shadow that consumed the verdict linearly
/// (`into_action()` then `.filter(..)` in the argument list) left the count
/// at zero, fired no `debug_assert`, and was noticed by NO behavioural test
/// -- only by a source-text equality over the call. It is kept because it
/// does catch the drop-and-mint shape, which was measured, and it is
/// written down here with the reach it actually has.
///
/// **IT IS A `debug_assert`, SO IT HOLDS NOTHING IN A RELEASE BUILD.** The
/// only guard in `vault_window::run` is `debug_assert_eq!(
/// abandoned_in_this_thread(), 0, ..)`; the two hard `assert_eq!`s are
/// `#[cfg(test)]`. Under `--release`, which is what CI ships, an abandoned
/// verdict is not detected at all. That is deliberate -- in a paint loop
/// the right answer is a dead pane rather than a dead process -- but it
/// means the count is a TEST-TIME hold. What holds this seam in a shipping
/// build is the shape of the code (no binding, private constructor) and the
/// source pins that keep that shape.
///
/// **Residual, recorded plainly.** `std::mem::forget` -- or leaking the
/// verdict into something that outlives the frame -- suppresses the `Drop`
/// and so suppresses the count. That is not a gate a shadow can hide behind;
/// it is a whole extra statement naming a leak primitive in a paint loop. But
/// it is the one shape this mechanism does not see, which is why the frame
/// click tests are kept alongside it rather than replaced by it.
#[derive(Debug)]
#[must_use = "a Sends verdict must be applied with `into_action`, not dropped"]
pub struct SendUiVerdict(Option<SendUiAction>);

thread_local! {
    /// How many verdicts this thread has dropped while they still held an
    /// action. Thread-local rather than global, so two tests running in
    /// parallel cannot read each other's counts.
    static ABANDONED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many [`SendUiVerdict`]s this thread has dropped without applying.
///
/// Zero is the only correct value anywhere a frame has finished with its
/// pane. See [`SendUiVerdict`].
pub fn abandoned_in_this_thread() -> usize {
    ABANDONED.with(|c| c.get())
}

/// A verdict for a frame on which **the Sends screen was not drawn**.
///
/// This is the only verdict `vault_window` can obtain without calling
/// [`draw_send_pane`], and it carries [`SendUiAction::None`] by
/// construction -- there is no parameter, so it cannot be made to carry
/// anything else. [`SendUiVerdict::seal`] and the field stay private, so
/// substituting an action for the one the pane reported is not expressible
/// outside this module; the most a caller can do is DROP the real verdict
/// in favour of this one, which is what [`abandoned_in_this_thread`]
/// counts. See [`SendUiVerdict`].
pub fn no_sends_screen_this_frame() -> SendUiVerdict {
    SendUiVerdict::seal(SendUiAction::None)
}

/// **Design 5d's Revoke, minted for a frame on which the Sends screen was not
/// drawn.**
///
/// The second and last thing `vault_window` can obtain without calling
/// [`draw_send_pane`], and it exists because the read pane's `SHARING` card
/// has a Revoke on it while the Sends screen is nowhere on the glass.
///
/// **Why a mint here rather than a second `apply_send_action` call there.**
/// The frame closure applies exactly one Sends action, unconditionally, and
/// `send_delete_wiring::the_frame_applies_the_sends_action_unconditionally`
/// counts the call sites to keep it that way -- four separate ways of making
/// the whole Sends screen inert were measured green before that count existed,
/// every one of them a gate or a shadowed binding in front of the applier. A
/// conditional second call is that shape again. So the read pane's request
/// travels as the frame's ONE action instead, through the one applier, taking
/// the same `in_flight` lock and reporting through the same band as a Revoke
/// pressed on the Sends screen itself.
///
/// It carries exactly one action, chosen here from the three the card can ask
/// for, with the id and the name the caller found; `SendUiVerdict::seal` and
/// the field stay private, so this is still not a door to substituting an
/// arbitrary action for a drawn pane's.
///
/// **Revoke is a delete, and asks first**, exactly as on the Sent screen: the
/// three requests map onto that screen's own three actions, so the card arms,
/// answers and disarms the same confirmation the Sent screen does.
pub fn revoke_from_the_read_pane(asked: ReadPaneRevoke) -> SendUiVerdict {
    SendUiVerdict::seal(match asked {
        ReadPaneRevoke::Ask(id) => SendUiAction::AskDelete(id),
        ReadPaneRevoke::Confirm { id, name } => SendUiAction::ConfirmDelete { id, name },
        ReadPaneRevoke::Cancel => SendUiAction::CancelDelete,
    })
}

/// What the read pane's `SHARING` card asked of its Send this frame -- the
/// Sent screen's two steps and their way out, and nothing else. See
/// [`revoke_from_the_read_pane`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadPaneRevoke {
    /// Revoke was pressed: arm the confirmation on this Send.
    Ask(String),
    /// `Delete permanently` was pressed: delete this Send.
    Confirm { id: String, name: String },
    /// The confirmation was declined.
    Cancel,
}

/// **One share of a person being forgotten, deleted.** The owner confirmed
/// it ("deleting will remove all shares yes\no"), so this is the confirmed
/// delete itself -- the same action the Sends screen's confirmation sends --
/// sealed like every verdict so it reaches the frame's one
/// `apply_send_action` rather than a second call beside it.
pub fn delete_for_forgetting(id: String, name: String) -> SendUiVerdict {
    SendUiVerdict::seal(SendUiAction::ConfirmDelete { id, name })
}

impl SendUiVerdict {
    /// Mints a verdict. Private on purpose: only this module decides what the
    /// Sends pane reported.
    fn seal(action: SendUiAction) -> Self {
        Self(Some(action))
    }

    /// The action, consuming the verdict. The only way out.
    pub fn into_action(mut self) -> SendUiAction {
        self.0
            .take()
            .expect("a verdict holds its action until exactly one `into_action`")
    }
}

impl Drop for SendUiVerdict {
    fn drop(&mut self) {
        // Deliberately no panic: a `Drop` that panics during an unwind aborts
        // the process, and this runs in a paint loop. Counting is enough --
        // the frame and the tests read the count.
        if self.0.is_some() {
            ABANDONED.with(|c| c.set(c.get().saturating_add(1)));
        }
    }
}

/// What the window knows about a delete, as the pane needs it in order to
/// draw one.
///
/// Two `Option<&str>` rather than one enum because they answer two
/// independent questions -- "which row is asking?" and "which row is already
/// being deleted?" -- and the window can hold both at once when the user asks
/// about a second row while a first is still in flight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SendDeleteView<'a> {
    /// The id of the row whose confirmation is showing, if any.
    pub confirming: Option<&'a str>,
    /// The id of the row a `bw send delete` is running for, if any.
    pub in_flight: Option<&'a str>,
    /// Whether the work running for `in_flight` is an **Extend** and not a
    /// delete. The lock is the same; only the words differ.
    pub extending: bool,
}

impl SendDeleteView<'_> {
    /// What the Send `in_flight` names says while its work runs, in place
    /// of its controls and of its row's subtitle.
    fn busy_label(&self) -> &'static str {
        if self.extending {
            extending_label()
        } else {
            deleting_label()
        }
    }
}

/// The detail header's **primary** control, and the one the screen is for: a
/// Send exists so that a link can be handed to somebody.
///
/// Named now that [`action_labels`] has to measure the row before the row is
/// drawn -- a literal in two places is one rewording away from a header
/// measured for a label it does not carry.
pub fn copy_link_label() -> &'static str {
    crate::i18n::t("sends.copy_link_label")
}
/// The row's first, non-destructive button.
/// The confirmation's destructive button. **Deliberately not "Delete"**: the
/// two steps must not be the same word, or the second click is muscle memory
/// rather than a decision.
pub fn confirm_label() -> &'static str {
    crate::i18n::t("sends.confirm_label")
}
/// The confirmation's way out, drawn in the Delete button's own rectangle.
pub fn cancel_label() -> &'static str {
    crate::i18n::t("sends.cancel_label")
}
/// The question the row asks while it is confirming, in place of the expiry.
pub fn confirm_prompt() -> &'static str {
    crate::i18n::t("sends.confirm_prompt")
}
/// What a row says while its `bw send delete` is running. It has no buttons
/// at all in that state, so a second click cannot start a second child.
pub fn deleting_label() -> &'static str {
    crate::i18n::t("sends.deleting_label")
}
/// What a Send says while its Extend runs, on the same terms as
/// [`deleting_label()`]: no buttons at all in that state.
pub fn extending_label() -> &'static str {
    crate::i18n::t("sends.extending_label")
}
/// Design §5c's four state words, exactly as the design spells them.
///
/// Public because the paint tests press on them and because the words are the
/// whole of what a pill says -- a state pill whose label drifted from the
/// design would be a pill nobody could look up.
pub fn waiting_label() -> &'static str {
    crate::i18n::t("sends.waiting_label")
}
/// **Not one of §5c's four.** A live link somebody has opened; see
/// `crate::send::SendState`, where why the owner needed a fifth word is
/// argued.
pub fn opened_label() -> &'static str {
    crate::i18n::t("sends.opened_label")
}
pub fn used_label() -> &'static str {
    crate::i18n::t("sends.used_label")
}
pub fn expired_label() -> &'static str {
    crate::i18n::t("sends.expired_label")
}
pub fn revoked_label() -> &'static str {
    crate::i18n::t("sends.revoked_label")
}

/// One [`crate::send::SendState`] as the word the design prints for it.
pub fn state_label(state: crate::send::SendState) -> &'static str {
    match state {
        crate::send::SendState::Waiting => waiting_label(),
        crate::send::SendState::Opened => opened_label(),
        crate::send::SendState::Used => used_label(),
        crate::send::SendState::Expired => expired_label(),
        crate::send::SendState::Revoked => revoked_label(),
    }
}

/// One [`crate::send::SendState`] as the colours and mark design §5c draws it
/// in.
///
/// **A pure function returning a value, rather than four call sites into
/// `theme::state_pill`.** The mapping is the thing worth testing -- that
/// `Used` is the only one with a tick, that `Expired` and `Revoked` carry no
/// mark at all, that `Waiting` is the only blue one -- and a test can read a
/// returned `PillTone` without a frame.
///
/// Every colour is the palette's, so the pills go dark with the window: the
/// greens and reds are `done_*` and `danger_*`. 5b draws this pill in the list
/// and again in the detail header and 5d draws it on a record.
pub fn state_tone(p: &crate::kit::tokens::Palette, state: crate::send::SendState) -> theme::PillTone {
    // Spec section 4's pills, borderless: the edge is the fill.
    let pill = |fill, ink, mark| theme::PillTone { fill, edge: fill, ink, mark };
    match state {
        crate::send::SendState::Waiting => pill(p.blue_wash, p.blue_deep, theme::PillMark::Dot(p.blue)),
        crate::send::SendState::Opened => pill(p.done_wash, p.done_ink, theme::PillMark::Dot(p.done_mark)),
        crate::send::SendState::Used => pill(p.done_wash, p.done_ink, theme::PillMark::Check(p.done_mark)),
        // **No mark, and that is the design's own distinction**, not an
        // omission: a dot on these two would say the link is still doing
        // something. See `theme::PillMark`.
        crate::send::SendState::Expired => pill(p.hover, p.text_faint, theme::PillMark::None),
        crate::send::SendState::Revoked => pill(p.danger_wash, p.error, theme::PillMark::None),
    }
}

/// What copying a Send's link says (spec section 4).
pub fn link_copied_toast() -> &'static str {
    crate::i18n::t("sends.link_copied_toast")
}

/// **A record's fields as a row of pills** -- design 5b's `WHAT WAS SHARED`
/// and the whole-record line of 5a's card both draw one. Blue for an ordinary
/// field, red for a secret one (the password), as the design draws them.
/// Wraps when the row runs out of width.
pub fn field_pills(ui: &mut egui::Ui, fields: &[(&str, bool)]) {
    let p = crate::kit::tokens::palette(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        for (label, secret) in fields {
            let tone = if *secret { secret_field_tone(&p) } else { field_tone(&p) };
            let width = crate::kit::rows::state_pill_width(ui.painter(), tone, label);
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(width, theme::PILL_HEIGHT), egui::Sense::hover());
            crate::kit::rows::state_pill(ui.painter(), egui::pos2(rect.left(), rect.center().y), tone, label);
        }
    });
}

/// An ordinary field's pill: the blue the `Waiting` pill wears, without its dot.
pub fn field_tone(p: &crate::kit::tokens::Palette) -> theme::PillTone {
    theme::PillTone { fill: p.blue_wash, edge: p.blue_edge, ink: p.blue_deep, mark: theme::PillMark::None }
}

/// A secret field's pill: the red the `Revoked` pill wears.
pub fn secret_field_tone(p: &crate::kit::tokens::Palette) -> theme::PillTone {
    theme::PillTone { fill: p.danger_wash, edge: p.danger_edge, ink: p.danger_ink, mark: theme::PillMark::None }
}

/// The heading the Sends PANE paints in its list column's strip.
///
/// **It is no longer the same string as `sidebar::SENDS_ROW_LABEL`, and that
/// is the point of this rewording rather than a side effect of it.** Design
/// 5b gives the list column an uppercase eyebrow (`SHARED`) over a rail row
/// in sentence case, so the two differ in the design; they used to be equal
/// here, and the matrix test exploited that by counting "two occurrences of
/// `Sends`" to tell "the pane painted" from "only the rail row that leads to
/// it painted".
///
/// A count of a SHARED string is the weakest form of that check: it fails
/// open the moment any third surface prints the same word, and it says
/// nothing about which of the two occurrences is which. A string only the
/// pane paints is a direct witness, so the matrix now asserts THIS constant
/// is on screen and separately asserts the two constants are not equal -- so
/// the witness cannot quietly degenerate back into the rail row by somebody
/// making them match again. See
/// `vault_window::send_delete_wiring::drive_the_sends_screen_in`.
pub fn sends_heading() -> &'static str {
    crate::i18n::t("sends.sends_heading")
}

// ---------------------------------------------------------------------------
// Design 5d -- which record a live Send belongs to
// ---------------------------------------------------------------------------

/// **The Send a record has out right now, or `None`.**
///
/// Design 5d: "A record with a live Send carries a filled pill, so sharing is
/// visible from the list", and the pill "always means *someone can open this
/// right now*, never 'was shared once'". That sentence is the whole
/// specification of this function: `Waiting` is the only state in which a link
/// works, so it is the only state that answers `Some`.
///
/// # The link is the NAME, and that is a decision with a cost
///
/// Nothing on a Bitwarden Send records which record it was made from. There
/// were two ways to supply that:
///
///   * **A local file** keyed send id to item id, written when a record Send
///     is created. Exact, and this crate has three precedents for such a file
///     (`fill_stats`, `scan_history`, `receive_history`). Rejected on two
///     counts. It is another on-disk record of what the user has been doing --
///     `fill_recall` argues at length against persisting a timeline of which
///     accounts were used, and "which records I have shared" is the same kind
///     of fact. And it is per-machine: a Send published from a laptop would
///     leave no pill on the desktop, which is exactly the case where a user
///     most needs to be told that a record is out there.
///
///   * **The name**, which is what this does. `record_ui::send_plan_from`
///     names every record Send after the record -- `name: record.name.clone()`
///     -- so the name IS the link, it needs no new state anywhere, and it
///     works from any machine the account is signed in on.
///
/// **What the name cannot do**, stated because it is a real cost and not a
/// footnote: two records with the same name share a pill, and a Send made by
/// hand and named after a record lights that record's pill. Both are wrong in
/// the same direction and it is the safe one -- the pill says something named
/// after this record can be opened right now, which in each of those cases is
/// true -- but neither is precise, and a user who renames a record loses the
/// pill on a Send that is still live. The exact answer stays available: it is
/// the local file above, and this doc is where the argument for it is if the
/// trade ever stops paying.
///
/// The first match wins. A record with two live Sends has one pill either way;
/// the card beside it names the one it found.
pub fn live_send_named<'a>(
    sends: &'a [SendSummary],
    name: &str,
    now: &dyn SendClock,
) -> Option<&'a SendSummary> {
    sends
        .iter()
        .find(|send| send.name == name && crate::send::send_state(send, now).is_live())
}

/// [`live_send_named`] against the fetch's own answer, which is three states
/// and not one: not asked yet, failed, or a list.
///
/// **A failure answers `None`, and that is the same rule `badge_count` makes
/// for the sidebar's number**: a fetch that did not happen does not know that
/// nothing is shared, and a pill is a claim. No pill is the honest reading of
/// "we do not know", because the pill's meaning is positive -- it says
/// something can be opened, never that nothing can.
pub fn live_send_in<'a>(
    fetched: Option<&'a Result<Vec<SendSummary>, SendError>>,
    name: &str,
    now: &dyn SendClock,
) -> Option<&'a SendSummary> {
    match fetched? {
        Ok(sends) => live_send_named(sends, name, now),
        Err(_) => None,
    }
}

/// The names of every record with a live Send, for the item list.
///
/// A set rather than a lookup per row for the reason the list is virtualized
/// at all: `item_row` is called for every visible row on every frame, and a
/// linear walk of the Sends inside it would be a walk per row per frame.
pub fn shared_names(
    fetched: Option<&Result<Vec<SendSummary>, SendError>>,
    now: &dyn SendClock,
) -> std::collections::HashSet<String> {
    let Some(Ok(sends)) = fetched else {
        return std::collections::HashSet::new();
    };
    sends
        .iter()
        .filter(|send| crate::send::send_state(send, now).is_live())
        .map(|send| send.name.clone())
        .collect()
}

/// The eyebrow over the `Shared with me` list. 5b's own row label, in the
/// case the design's list strips are drawn in.
pub fn received_heading() -> &'static str {
    crate::i18n::t("sends.received_heading")
}

/// What the `Shared with me` screen says when nothing has ever been imported.
///
/// A **claim**, and a true one in every state: unlike the Sends list there is
/// no fetch behind this row and therefore no "could not check" -- see
/// [`crate::receive_history`], whose `load` folds every failure into an empty
/// history for reasons argued there.
pub fn received_empty_headline() -> &'static str {
    crate::i18n::t("sends.received_empty_headline")
}
pub fn received_empty_detail() -> &'static str {
    crate::i18n::t("sends.received_empty_detail")
}

/// The detail pane's standing line while no row is picked.
///
/// **Words, not a blank pane.** The vault's own detail pane says "Select an
/// item." for the same reason: an empty right-hand column reads as a load
/// that failed, and this screen's whole history is about not letting "we do
/// not know" and "there is nothing" look alike.
pub fn nothing_picked() -> &'static str {
    crate::i18n::t("sends.nothing_picked")
}
pub fn nothing_picked_received() -> &'static str {
    crate::i18n::t("sends.nothing_picked_received")
}
/// Which of the two SHARING screens this pane is drawing, and -- for the
/// account's own Sends -- which of design 5b's sub-filters is in force.
///
/// **One enum rather than a `SendScope` plus a `bool`**, because the two
/// screens do not overlap: a scope is meaningless for `Shared with me`, and
/// the received rows are meaningless for the account's own Sends. Passed as
/// two parameters, every reader would have to remember which combinations are
/// real, and the combination that is not (`Received` with a scope) is exactly
/// the one that would silently draw a filtered list of the wrong things.
///
/// The received rows ride inside the variant that uses them for the same
/// reason: there is no way to be handed them and draw the other screen.
pub enum SendView<'a> {
    /// The account's own published Sends, cut to this scope.
    Mine(crate::vault_window::sidebar::SendScope),
    /// Design 5b's `Shared with me`: what other people sent this user, off
    /// the local record in [`crate::receive_history`].
    Received(&'a [ReceivedRow]),
}

impl SendView<'_> {
    /// The uppercase word over the list column.
    pub fn heading(&self) -> &'static str {
        match self {
            SendView::Mine(scope) => scope.eyebrow(),
            SendView::Received(_) => received_heading(),
        }
    }

}

/// The `Shared with me` screen's own scope line, in [`scope_subtext()`]'s
/// spirit: it says where the feature lives rather than leaving its edge to be
/// discovered.
pub fn received_scope_subtext() -> &'static str {
    crate::i18n::t("sends.received_scope_subtext")
}

/// [`received_scope_subtext()`] once records from people are in the list:
/// design 6d's `.lnote`, word for word -- [`shares_subtext()`]'s rule on the
/// other screen.
pub fn received_people_subtext() -> &'static str {
    crate::i18n::t("sends.received_people_subtext")
}

/// One line of the `Shared with me` list: an import that happened, as this
/// app is allowed to remember it.
///
/// Built by [`received_rows`] out of a [`crate::receive_history::ReceivedRecord`]
/// and the live vault, so the one derived fact -- whether the item is still
/// there -- is decided in a pure function rather than inside a drawing
/// closure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedRow {
    /// What the detail pane selects on. The vault item's id where there is
    /// one, and a synthetic key off the timestamp where there is not -- see
    /// [`received_rows`].
    pub key: String,
    pub name: String,
    /// When it arrived, in the user's own day and time, with how long ago
    /// beside it.
    pub when: String,
    /// Whether the item this import created is still in the vault.
    pub still_in_vault: bool,
}

/// What the detail pane says about a received record whose item has gone.
///
/// **The history outlives the item, so this state is ordinary rather than
/// exceptional**, and saying nothing would leave a row that quietly points at
/// nothing. It names both innocent explanations, because both are common and
/// neither is a fault.
pub fn received_item_gone() -> &'static str {
    crate::i18n::t("sends.received_item_gone")
}
/// Its opposite, said just as plainly so the two rows read as one question
/// answered two ways rather than as a warning and a silence.
pub fn received_item_present() -> &'static str {
    crate::i18n::t("sends.received_item_present")
}

/// Every recorded import, newest first, as rows.
///
/// `items` is the LIVE vault list, which is what makes `still_in_vault` mean
/// what it says: an item in the trash is not in that list, and the wording
/// [`received_item_gone()`] uses names that case rather than claiming the item
/// was destroyed.
///
/// A record written by a version that did not store an item id -- or by a
/// hand-edited file -- has an empty `item_id`, and gets a key off its
/// timestamp so the row is still selectable. It is reported as gone, which is
/// the honest reading: this app cannot find the item, and saying "still in
/// your vault" about an item it cannot name would be a guess in the
/// reassuring direction.
pub fn received_rows(
    history: &crate::receive_history::ReceiveHistory,
    items: &[crate::vault_bridge::VaultItem],
    now: &dyn SendClock,
    zone: &dyn LocalOffset,
) -> Vec<ReceivedRow> {
    history
        .entries
        .iter()
        .map(|record| ReceivedRow {
            key: if record.item_id.is_empty() {
                format!("received-{}", record.received_at_unix_millis)
            } else {
                record.item_id.clone()
            },
            name: if record.name.trim().is_empty() {
                crate::i18n::t("sends.no_name").to_string()
            } else {
                record.name.clone()
            },
            when: date_words(
                &iso_from_millis(record.received_at_unix_millis),
                now,
                zone,
                received_when_unknown(),
            ),
            still_in_vault: !record.item_id.is_empty()
                && items.iter().any(|item| item.id == record.item_id),
        })
        .collect()
}

/// What a row says when its timestamp could not be read.
pub fn received_when_unknown() -> &'static str {
    crate::i18n::t("sends.received_when_unknown")
}

/// A stored millisecond instant back into the one date shape this crate
/// parses.
///
/// **A round trip rather than a second formatter**, and that is the decision
/// worth writing down. `date_words` already turns the CLI's
/// `2026-08-18T00:43:17.148Z` into the sentence the detail pane prints, and a
/// second path from "a number" to that same sentence is a second thing that
/// can word a date differently. So the history's `i64` is rendered into the
/// wire shape and handed to the one reader, which is one conversion in a
/// direction that cannot lose anything: `parse_iso_utc_millis` is its exact
/// inverse, and `the_epoch_and_a_leap_day_round_trip` already pins that.
fn iso_from_millis(millis: i64) -> String {
    let parts = crate::local_time::civil_parts(millis);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        parts.year,
        parts.month,
        parts.day,
        parts.hour,
        parts.minute,
        parts.second,
        parts.millis,
    )
}

/// The rows of `state` that belong on `scope`, in the list's own order.
///
/// **A borrowing filter and not a second list**, so the pane cannot end up
/// holding rows that were derived at a different instant from the ones the
/// rail counted. The predicate is [`crate::vault_window::sidebar::SendScope::admits`]
/// -- the SAME function the badge counts through -- which is what stops a
/// sub-row saying 2 over a list of three.
pub fn rows_in_scope(
    rows: &[SendRow],
    scope: crate::vault_window::sidebar::SendScope,
) -> Vec<&SendRow> {
    rows.iter().filter(|row| scope.admits(row.state)).collect()
}

/// What the list column says when the ACCOUNT has Sends but none of them is
/// on the sub-row in force.
///
/// **Not [`empty_headline()`]**, and the separation is this file's oldest rule
/// applied to a third case: "you have no Sends" is a claim about the account,
/// "we could not ask" is a claim about this app, and this is a claim about
/// the filter the user themselves just chose. Printing the account sentence
/// here would tell somebody who clicked `Used` that they have published
/// nothing, which is false and alarming in the direction that matters.
pub fn scope_empty_headline(scope: crate::vault_window::sidebar::SendScope) -> String {
    crate::i18n::tf("sends.scope_empty_headline", &[("scope", &(scope.label().to_lowercase()).to_string())])
}

/// The one way back out of an empty sub-row, said rather than left to be
/// worked out.
pub fn scope_empty_detail() -> &'static str {
    crate::i18n::t("sends.scope_empty_detail")
}

/// Draws the whole Sends screen -- spec A 4's **Shared page**, a grid of cards,
/// and spec B 7's **Send detail modal** over it -- and reports what was
/// pressed. The drawing is `shared_page`'s; this is the screen's door.
///
/// # What replaced what
///
/// 0.15 drew two columns: a list of rows beside a detail pane, the second
/// painted into hand-measured rectangles. The v2 design has one page of cards
/// (two to a row, one on a narrow window) and a modal a card opens, which is
/// how every other detail in the redesign works, and `shared_page` is that.
/// Everything the old screen could do is still done from the same
/// [`SendUiAction`]s -- see its module doc.
///
/// # `notice` spans the page
///
/// It is drawn above it, at full width, because it is a message about the
/// SCREEN. `notice` is the message the window's single inline band is showing
/// this frame, already chosen by `vault_window::inline_notice` -- this
/// function does not decide which of the window's messages wins, it only
/// paints the one it is handed.
///
/// # Eight parameters, and no clock among them
///
/// `view` and `selected` are the window's state and not this pane's: which of
/// the two SHARING screens is up and which card's modal is open. A selection
/// that reset every time the user glanced at Password health would be a modal
/// that could not be left and returned to. `people` joined with design 6c, for
/// the same reason: the shares and the stop the user is in the middle of are
/// the window's `share_ui::SharingPane`, and what a press here asks of it goes
/// back out through `people.asked` -- the verdict stays the Sends' own, one
/// action, for `apply_send_action`.
///
/// Every date the page and the modal print is already worded by
/// [`pane_state`], which is handed the clock and the zone before this function
/// sees a row, so nothing drawn here reads the time at all.
// Draw entry point: its arguments are the state it paints; a bundle would only move them.
#[allow(clippy::too_many_arguments)]
pub fn draw_send_pane(
    ui: &mut egui::Ui,
    state: &SendPaneState,
    notice: Option<&str>,
    delete: SendDeleteView<'_>,
    // Which SHARING screen, and which sub-filter. See [`SendView`].
    view: SendView<'_>,
    // **Which card's modal is open.** `&mut` and the window's, exactly like
    // the item list's `selected_id`: a card writes it, the modal resolves it
    // and clears it when closed, and a selection naming a row that is no
    // longer listed draws no modal rather than a stale one.
    selected: &mut Option<String>,
    // The vault's records and their icons, for the tiles: a Send made from a
    // record wears that record's tile. See [`RecordTiles`].
    records: RecordTiles<'_>,
    // **Design 6c's person shares**, listed before the Sends on the
    // unfiltered row, and the Stop sharing two-step on a share's own detail:
    // the rows in, what was pressed out (`asked`). The window's, like
    // `selected` -- see `share_ui::PeopleRows`. `PeopleRows::none()` for a
    // caller that is not about sharing.
    people: &mut super::share_ui::PeopleRows<'_>,
) -> SendUiVerdict {
    let mut action = SendUiAction::None;

    // **The same sentence is never printed twice.** A failed fetch reaches
    // this function through both doors: `vault_window` turns it into the
    // window's inline notice (`NoticeSource::Sends`), and `pane_state` turns
    // the very same `SendError` into `Failed { message }` below -- both from
    // `SendError::user_message`. Handed both, the pane used to paint the
    // identical line in the band and again under the headline, which reads
    // as two failures.
    //
    // The page's own rendering wins, because it is the richer one: it has the
    // headline, the "could not check" line for an ambiguous failure, and Try
    // again. A notice that is *not* the failure being drawn (a move or
    // generate error arriving while the cards are up) is still shown.
    let notice = match (notice, state) {
        (Some(n), SendPaneState::Failed { message, .. }) if n == message => None,
        (n, _) => n,
    };
    if let Some(message) = notice {
        if draw_notice_band(ui, message) {
            action = SendUiAction::DismissNotice;
        }
    }

    // **The Shared page** (spec A 4) and, over it, the Send detail modal
    // (spec B 7): one column of cards where 0.15 had a list and a detail
    // pane. Whatever the page or its modal reports wins the frame.
    if let Some(reported) = shared_page::draw(ui, state, &view, delete, selected, records, people) {
        action = reported;
    }

    SendUiVerdict::seal(action)
}

/// What the strip's count counts, on each of the two screens this pane draws.
///
/// Four constants rather than two `format!`s with the word inlined, because
/// the pair that is easy to get wrong is the SINGULAR: a count line reading
/// "1 sends" is the defect this shape exists to make impossible to write.
pub const SEND_NOUN: &str = "send";
pub const SENDS_NOUN: &str = "sends";
pub const RECORD_NOUN: &str = "record";
pub const RECORDS_NOUN: &str = "records";
/// The failure's own retry, and the one way to ask for the list again without
/// leaving the screen. **Not "Refresh"**, which is what the strip's own button
/// said before it went: this one sits under a sentence explaining what went
/// wrong, and "Refresh" under an error reads as a suggestion that nothing did.
pub fn try_again_label() -> &'static str {
    crate::i18n::t("sends.try_again_label")
}

/// **The records this screen's tiles are drawn from**: the vault's items and
/// the icon cache's textures, both the window's, both borrowed.
///
/// A Send made from a record knows that record through the sent history
/// ([`SentFacts::item_id`]), and the owner's report was that its row showed
/// the monogram `2X` where the records list shows the same record's favicon.
/// So the row asks this for the record, and draws what the records list would
/// draw for it: its icon when the cache has one, its kind's tile when it does
/// not. A Send made anywhere else, or whose record has since gone, has no
/// record here and wears the monogram of its own name.
///
/// `Default` is the answer for a caller with no vault to hand -- a paint test
/// about something else, or `Shared with me`, whose rows are imports and not
/// Sends -- and it draws every tile as a monogram.
#[derive(Clone, Copy, Default)]
pub struct RecordTiles<'a> {
    pub items: &'a [crate::vault_bridge::VaultItem],
    pub icons: Option<&'a std::collections::HashMap<String, egui::TextureHandle>>,
}

impl<'a> RecordTiles<'a> {
    /// The record with this id, while it is still in the vault: the one a
    /// Send was made from (`SentFacts::item_id`, when this PC filed one), or
    /// the one a person share is of.
    fn record(&self, item_id: Option<&str>) -> Option<&'a crate::vault_bridge::VaultItem> {
        let id = item_id?;
        self.items.iter().find(|item| item.id == id)
    }
}

/// One tile, in `tile`, **drawn by `item_list::row_tile`** -- the records
/// list's own tile, so a Send's tile and a record's are one thing: the same
/// unfilled box, the same monogram face and size, the same favicon treatment.
/// This screen used to paint its own: a filled box with a bold 12px pair of
/// initials, visibly not the tile beside it.
///
/// Drawn by a child `Ui` placed exactly on `tile`, because the records tile is
/// a widget that allocates, and this screen lays its rows out against explicit
/// rectangles. `opacity` is design 5b's faded row (see
/// [`ENDED_ROW_OPACITY`]), applied to the child as a whole so the tile
/// recedes with its row whatever is drawn in it.
fn paint_send_tile(
    ui: &mut egui::Ui,
    tile: egui::Rect,
    records: RecordTiles<'_>,
    // The record the row is of or was made from, by id -- see
    // [`RecordTiles::record`].
    record: Option<&str>,
    name: &str,
    emphasised: bool,
    opacity: f32,
) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(tile)
            .layout(egui::Layout::left_to_right(egui::Align::Min)),
    );
    child.multiply_opacity(opacity);
    match records.record(record) {
        Some(item) => super::item_list::row_tile(
            &mut child,
            records.icons.and_then(|icons| icons.get(&item.id)),
            crate::vault_bridge::ItemKind::of(item),
            &item.name,
            tile.width(),
            emphasised,
        ),
        None => super::item_list::row_tile(
            &mut child,
            None,
            crate::vault_bridge::ItemKind::Login,
            name,
            tile.width(),
            emphasised,
        ),
    }
}

/// Spec B 7's caution band: what it says, and its button.
pub fn seen_title() -> &'static str {
    crate::i18n::t("sends.seen_title")
}
pub fn seen_body() -> &'static str {
    crate::i18n::t("sends.seen_body")
}
pub fn change_password() -> &'static str {
    crate::i18n::t("sends.change_password")
}

/// Whether `row` was opened and carried the item's password.
pub fn password_was_seen(row: &SendRow) -> bool {
    row.state == crate::send::SendState::Opened
        && row.sent.as_ref().is_some_and(|sent| {
            !sent.item_id.is_empty() && sent.fields.iter().any(|f| f == super::record_ui::STORED_PASSWORD)
        })
}

/// One line of `text` laid out to fit `max_width`, with an ellipsis where it
/// does not.
///
/// **A real layout and not a clip rect.** A clipped galley still measures its
/// full width, so a pane that lets one run overflow looks identical to one
/// that fits until something reads the rects -- and what the reader sees is a
/// string that has silently lost its end with nothing to say so. This returns
/// a galley whose OWN width is the space available, which is what makes "no
/// run is painted outside this pane" an assertion worth making.
///
/// `break_anywhere`, because a URL has no spaces to break at.
fn elided(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    colour: egui::Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::text::TextFormat { font_id: font, color: colour, ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    painter.layout_job(job)
}

/// Design 5b's `Extend`: the Send's dates, `send::EXTEND_BY_DAYS` later.
pub fn extend_label() -> &'static str {
    crate::i18n::t("sends.extend_label")
}

/// What hovering Extend says, with the period in it -- read off the same
/// constant the arithmetic uses, so the promise and the date cannot differ.
pub fn extend_hint() -> String {
    crate::i18n::tn("sends.extend_hint", crate::send::EXTEND_BY_DAYS as u64, &[])
}

/// Design 5b's first header button: the vault item the Send was made from.
pub fn open_record_label() -> &'static str {
    crate::i18n::t("sends.open_record_label")
}
/// Design 5b's red header button. **It deletes the Send**, after the
/// confirmation -- the owner's choice between switching a link off and
/// taking it down: "Revoke = delete".
pub fn revoke_label() -> &'static str {
    crate::i18n::t("sends.revoke_label")
}
/// The header's kind line for a Send this PC made from a record.
pub fn record_send_kind() -> &'static str {
    crate::i18n::t("sends.record_send_kind")
}
/// The link card's recipient row.
pub fn recipient_row() -> &'static str {
    crate::i18n::t("sends.recipient_row")
}
/// Design 5b's second card.
pub fn shared_card_title() -> &'static str {
    crate::i18n::t("sends.shared_card_title")
}
/// Design 5b's third card.
pub fn activity_card_title() -> &'static str {
    crate::i18n::t("sends.activity_card_title")
}
/// The activity card's views row.
pub fn opened_row() -> &'static str {
    crate::i18n::t("sends.opened_row")
}
/// Drawn at the right of a live address: press to copy the link.
pub fn copy_marker() -> &'static str {
    crate::i18n::t("sends.copy_marker")
}
/// Every field a record Send can carry, in the order the card names them.
const ALL_SHARED_FIELDS: [&str; 5] = [
    super::record_ui::STORED_USERNAME,
    super::record_ui::STORED_PASSWORD,
    super::record_ui::STORED_WEBSITES,
    super::record_ui::STORED_NOTES,
    super::record_ui::STORED_TOTP,
];

/// The sentence after the pills: what did NOT go.
pub fn not_included(fields: &[String]) -> Option<String> {
    let left: Vec<&str> = ALL_SHARED_FIELDS
        .iter()
        .copied()
        .filter(|f| !fields.iter().any(|sent| sent == f))
        .collect();
    match left.as_slice() {
        [] => None,
        [one] => Some(crate::i18n::tf("sends.not_included_one", &[("field", &super::record_ui::field_label(one))])),
        [init @ .., last] => {
            let shown: Vec<String> = init.iter().map(|f| super::record_ui::field_label(f).into_owned()).collect();
            Some(crate::i18n::tf(
                "sends.not_included_many",
                &[
                    ("fields", &shown.join(", ")),
                    ("last", &super::record_ui::field_label(last).to_lowercase()),
                ],
            ))
        }
    }
}

/// What design 5c's band says, in the one form this client can support.
///
/// **5c says "This password has been seen by someone else" and this cannot**,
/// because a Send made here is arbitrary text: it may be a password, a
/// connection string, a one-off token or a note. Naming it a password would
/// be a guess, and a guess in the reassuring direction on the half of the
/// cases where it is something worse. So the headline says what is certainly
/// true -- somebody opened the link, and whatever was behind it is out -- and
/// the advice is conditional in the one place where it has to be.
pub fn caution_headline() -> &'static str {
    crate::i18n::t("sends.caution_headline")
}
pub fn caution_advice() -> &'static str {
    crate::i18n::t("sends.caution_advice")
}

/// The detail header's subtitle: what kind of Send this is. 5b's slot for
/// "Send - created ...", carrying the one half of that this client holds.
pub fn text_send_kind() -> &'static str {
    crate::i18n::t("sends.text_send_kind")
}
pub fn file_send_kind() -> &'static str {
    crate::i18n::t("sends.file_send_kind")
}
/// Its counterpart on the `Shared with me` detail.
pub fn received_kind() -> &'static str {
    crate::i18n::t("sends.received_kind")
}

/// Design 5b's `Link` card and its rows.
pub fn link_card_title() -> &'static str {
    crate::i18n::t("sends.link_card_title")
}
pub fn address_row() -> &'static str {
    crate::i18n::t("sends.address_row")
}
pub fn opens_with_row() -> &'static str {
    crate::i18n::t("sends.opens_with_row")
}
pub fn views_row() -> &'static str {
    crate::i18n::t("sends.views_row")
}
pub fn expires_row() -> &'static str {
    crate::i18n::t("sends.expires_row")
}
pub fn deleted_row() -> &'static str {
    crate::i18n::t("sends.deleted_row")
}
/// 5b's own word beside a struck-through address.
pub fn dead_marker() -> &'static str {
    crate::i18n::t("sends.dead_marker")
}
/// The `Opens with` row for a Send that has no share password -- 5b's "link
/// only", said as what the recipient needs rather than as what is missing.
pub fn link_only() -> &'static str {
    crate::i18n::t("sends.link_only")
}
/// The `Views` row for an uncapped Send.
pub fn no_view_limit() -> &'static str {
    crate::i18n::t("sends.no_view_limit")
}
/// The `Address` row for a Send the server described without one. See
/// `draw_send_card` on why the control beside it is drawn and dead rather
/// than absent.
pub fn address_missing() -> &'static str {
    crate::i18n::t("sends.address_missing")
}

/// The `Shared with me` detail's card and its rows.
pub fn received_card_title() -> &'static str {
    crate::i18n::t("sends.received_card_title")
}
pub fn arrived_row() -> &'static str {
    crate::i18n::t("sends.arrived_row")
}
pub fn in_vault_row() -> &'static str {
    crate::i18n::t("sends.in_vault_row")
}
pub fn in_vault_yes() -> &'static str {
    crate::i18n::t("sends.in_vault_yes")
}
pub fn in_vault_no() -> &'static str {
    crate::i18n::t("sends.in_vault_no")
}

/// The standing note at the record composer's footer's right-hand end:
/// **§5a's `Appears in Shared`, in this app's own vocabulary.**
///
/// §5a says `Shared` because the rail row its design puts a new Send into is
/// called that. This app's is called `Sends` -- `sidebar::SENDS_ROW_LABEL` --
/// under a `SHARING` section, so `Appears in Shared` would name a row the
/// user cannot find. The note's job is to answer "where does this go when I
/// press the blue button", and an answer that does not match the rail is
/// worse than none.
///
/// It is `pub`, and here beside the Access block rather than in `record_ui`,
/// because it is a fact about where a Send goes -- the list this file draws --
/// and not about the card that makes one.
pub fn appears_in_sends() -> &'static str {
    crate::i18n::t("sends.appears_in_sends")
}

/// The share-password field's placeholder. **It says what an empty box
/// means**, because empty is both the default and the off position, and a
/// blank box under the words "Open with" otherwise reads as something the
/// user has forgotten to fill in. See [`draw_access_block`].
pub fn password_hint() -> &'static str {
    crate::i18n::t("sends.password_hint")
}

// `PASSWORD_TOGGLE_LABEL` -- "Require a password to open the link" -- and
// `LIFETIME_PROMPT` -- "The link stops working after" -- are DELETED here
// rather than parked, and the deletion is the decision. Both were the old
// text composer's own captions for two questions that are now asked once, in
// [`access_eyebrow()`]'s block, in the row labels [`expires_label()`],
// [`views_label()`] and [`open_with_label()`]. Keeping them would have left two
// spellings of one question in one file, which is the defect this pass
// exists to remove; and a `pub const` raises no dead-code warning in a lib
// crate, so an unused one sits indefinitely looking like copy somebody still
// paints. The password switch went with its label -- see
// [`draw_access_block`] on why an empty box is the off position now.
// ---------------------------------------------------------------------------
// Design section 5a's ACCESS block
// ---------------------------------------------------------------------------

/// Design §5a's third section eyebrow, over the Access rows. The design's own
/// word, in the design's own case, for `record_ui::RECORD_EYEBROW`'s reason:
/// [`theme::eyebrow`] deliberately does not uppercase for the caller, so the
/// constant carries the case the glyphs are painted in and a paint test can
/// look for it.
pub fn access_eyebrow() -> &'static str {
    crate::i18n::t("sends.access_eyebrow")
}

/// §5a's first Access row label.
pub fn expires_label() -> &'static str {
    crate::i18n::t("sends.expires_label")
}
/// §5a's second Access row label. **The design's own word**, and the right
/// one: the server counts *accesses*, and "Opens" would promise that a
/// recipient who loads the page twice has spent two.
pub fn views_label() -> &'static str {
    crate::i18n::t("sends.views_label")
}
/// §5a's third Access row label.
pub fn open_with_label() -> &'static str {
    crate::i18n::t("sends.open_with_label")
}

/// §5a's own word on the link beside [`open_with_label()`]'s box.
pub fn generate_label() -> &'static str {
    crate::i18n::t("sends.generate_label")
}

/// §5a's `font-size: 12px` on that link, and the gap before it.
const ACCESS_LINK_PX: f32 = 12.0;
/// See [`ACCESS_LINK_PX`] -- §5a's `gap: 10px`.
const ACCESS_LINK_GAP: f32 = 10.0;

/// The view-limit field's placeholder, and the whole of how the row says its
/// off position. See [`views_note`].
pub fn views_hint() -> &'static str {
    crate::i18n::t("sends.views_hint")
}

/// What the Access block says beside the view-limit box when there is no
/// limit. **Not an empty space**: a blank box with nothing after it is a
/// field the user is being asked to fill in, and this one is optional.
pub fn no_view_limit_note() -> &'static str {
    crate::i18n::t("sends.no_view_limit_note")
}

/// What it says when there is one. §5a's own phrase, and it is the sentence
/// that makes the number worth typing: a cap is not "how many people may
/// read this", it is "after this many, the link is dead".
pub fn view_limit_note() -> &'static str {
    crate::i18n::t("sends.view_limit_note")
}

/// The most digits the view-limit box will take.
///
/// **A guard and not a style rule.** The box parses to a `u32`, and a `u32`
/// runs out at ten digits -- so an eleven-digit entry would fail to parse,
/// and a `parse().ok()` on a failure is `None`, which in this control means
/// *no limit at all*. A user holding a key down would have silently turned a
/// cap into an uncapped link. Six digits is far more views than any Send has,
/// and it cannot overflow.
pub const MAX_VIEW_LIMIT_DIGITS: usize = 6;

/// The view limit a box holding `text` means, or `None` for no limit.
///
/// **A pure function, and the whole of the box's rule**, so the states this
/// control can be in are assertable without running a frame -- which is this
/// file's standing rule and is worth more here than usual, because the
/// dangerous state ("the user meant a cap and got none") is invisible on
/// screen.
///
/// Non-digits are dropped rather than refused. The box is a number and the
/// only things a user types into it that are not digits are a stray letter
/// and a pasted `"3 views"`; refusing the keystroke and dropping it look the
/// same to a person typing, and dropping it means the paste does the obvious
/// thing.
///
/// An empty box is `None`, which is the off position: see
/// [`draw_access_block`] on why neither optional control has a switch in
/// front of it. A `0` is `Some(0)`, deliberately -- it is a real thing to
/// have typed and `crate::send::validate_plan` already has the sentence for
/// it ("A limit of zero views would make the link useless."). Swallowing it
/// to `None` here would turn a typo into an uncapped link with no refusal
/// anywhere.
pub fn view_limit_from(text: &str) -> Option<u32> {
    let digits: String =
        text.chars().filter(char::is_ascii_digit).take(MAX_VIEW_LIMIT_DIGITS).collect();
    digits.parse::<u32>().ok()
}

/// The note beside the view-limit box, for the limit in force.
pub fn views_note(limit: Option<u32>) -> &'static str {
    match limit {
        Some(_) => view_limit_note(),
        None => no_view_limit_note(),
    }
}

/// The three fields of a [`crate::send::SendPlan`] design §5a's Access block
/// is a control for, borrowed rather than copied.
///
/// # Why a borrow bundle and not a struct the screen owns
///
/// The record composer builds its plan at submit time out of a
/// `record_ui::RecordDraft`, and this block writes three of that draft's
/// fields as the user answers. Borrowing them is what keeps the block from
/// owning a copy -- and a copy is exactly where the validated value and the
/// published value come apart. Three `&mut`s cost nothing, convert nothing,
/// and mean the block writes into the buffer that will be published. (It
/// was shaped this way when a second screen, the Sent screen's text
/// composer, drove it from a whole `SendPlan`; that screen went, and the
/// shape is still the right one for the one that is left.)
///
/// Named fields rather than three positional arguments because two of the
/// three are `Option`s of different types today and could stop being so
/// tomorrow; `AccessControls { password, .. }` cannot be got wrong at a call
/// site, which is [`theme::Segment`]'s stated reason for the same shape.
pub struct AccessControls<'a> {
    /// One of `crate::send::LIFETIME_CHOICES`, or a date the user picked.
    pub lifetime: &'a mut crate::send::SendLifetime,
    /// The share password. `None` **is** the off position -- see
    /// [`draw_access_block`].
    pub password: &'a mut Option<zeroize::Zeroizing<String>>,
    /// The view cap. `None` is no cap.
    pub max_access_count: &'a mut Option<u32>,
}

/// The width of the label column §5a's Access rows line their controls up
/// against: the design's own `width: 96px`.
const ACCESS_LABEL_WIDTH: f32 = 96.0;

/// The design's `gap: 14px` between an Access row's label and its control,
/// and between the control and the note after it.
const ACCESS_ROW_GAP: f32 = 14.0;

/// The vertical gap between one Access row and the next: the design's
/// `flex-direction: column; gap: 10px`.
const ACCESS_ROW_SPACING: f32 = 10.0;

/// The height of the two boxed controls in the Access block.
///
/// **§5a's `height: 30px` measured as a BORDER-BOX, which is 32.** The design
/// page is content-box -- `box-sizing` is never set on it -- so a `div` with
/// `height: 30px` inside `border: 1px solid #d7d3d3` occupies 32 points on
/// screen, and 30 is what is left inside the border. Reading those numbers as
/// border-box has cost this project rework more than once, which is why the
/// arithmetic is written down here rather than the answer.
///
/// 32 is [`BUTTON_HEIGHT`] exactly, which is not a coincidence worth
/// hiding: it is the height every small action control in this app already
/// is, and a row whose box matched the design to the point and matched
/// nothing else in the app would be the odd one out in a card full of this
/// design system's controls.
const ACCESS_FIELD_HEIGHT: f32 = 32.0;

/// The view-limit box's width: §5a's `width: 58px` plus its two 1-point
/// borders -- [`ACCESS_FIELD_HEIGHT`]'s border-box arithmetic applied
/// sideways.
const VIEW_LIMIT_FIELD_WIDTH: f32 = 60.0;

/// The expiry dropdown's width.
///
/// A fixed box, which is the whole point of moving this row off a segmented
/// run: it no longer changes size when a label is reworded or a choice is
/// added. 150 is comfortably over the widest thing it ever has to hold -- the
/// `A date you pick…` row, which is the longest of the nine at 12px semibold
/// -- and comfortably under the **226 points** §5a's Access block actually has
/// for a control inside `record_ui`'s 360-point export modal (12-point margins
/// each side, then a 96-point label column and a 14-point gap). That budget is
/// the constraint this row failed against, and
/// `the_access_block_fits_inside_the_modal_it_is_drawn_in` is what holds it.
pub const EXPIRY_FIELD_WIDTH: f32 = 180.0;

/// The salt `theme::date_picker` remembers its month under.
///
/// A constant rather than a literal at the call site because both composers
/// draw the same block through [`draw_access_block`], and two screens that
/// each invented a salt would each remember a different month for what the
/// user experiences as one control.
const EXPIRY_CALENDAR_ID: &str = "send-expiry-calendar";

/// One row of the expiry dropdown, named.
///
/// The eight fixed rows are `crate::vault_window::send_ui::words::lifetime_label`'s job. The ninth has
/// no fixed value, so it says what pressing it does -- until a date has
/// actually been picked, at which point the row says that date, because a row
/// that still read "a date you pick" beside a calendar showing 14 March would
/// be the control refusing to admit it has an answer.
fn lifetime_row_label(
    choice: Option<crate::send::SendLifetime>,
    current: crate::send::SendLifetime,
    zone: &dyn crate::local_time::LocalOffset,
) -> String {
    match choice {
        Some(lifetime) => crate::vault_window::send_ui::words::lifetime_label(lifetime, zone),
        None if matches!(current, crate::send::SendLifetime::Until(_)) => {
            crate::vault_window::send_ui::words::lifetime_label(current, zone)
        }
        None => crate::vault_window::send_ui::words::pick_a_date_label().to_string(),
    }
}

/// What choosing row `index` means, given what was already chosen.
///
/// # The picked-date row keeps the deadline it inherited
///
/// Eight of the nine rows are their own answer. The ninth is "I want to name a
/// day", and it has to become *some* day the moment it is pressed, because the
/// calendar under it opens on one and the sentence above it names one.
///
/// It takes the day the current answer already lands on. Switching from
/// `30 days` to a picked date therefore changes nothing about when the link
/// dies until the user clicks a cell -- it only changes how the deadline is
/// expressed. The alternative, seeding it with today or with some invented
/// default, would silently move the deadline as a side effect of opening a
/// calendar to look at it.
///
/// `Never` has no day to inherit, so that one case falls back to the day
/// `crate::send::DEFAULT_LIFETIME` lands on. Either way the seed is clamped
/// into the window the calendar offers, so the picker never opens on a day it
/// would refuse.
fn lifetime_for_row(
    index: usize,
    current: crate::send::SendLifetime,
    now: &dyn crate::send::SendClock,
    zone: &dyn crate::local_time::LocalOffset,
) -> Option<crate::send::SendLifetime> {
    match crate::send::LIFETIME_CHOICES.get(index)? {
        Some(lifetime) => Some(*lifetime),
        None => {
            if matches!(current, crate::send::SendLifetime::Until(_)) {
                return Some(current);
            }
            let (first, last) = crate::send::pickable_window(now, zone);
            let seed = current
                .local_day(now, zone)
                .or_else(|| crate::send::DEFAULT_LIFETIME.local_day(now, zone))
                .unwrap_or(first)
                .clamp(first, last);
            Some(crate::send::SendLifetime::on_local_day(seed.0, seed.1, seed.2, zone))
        }
    }
}

/// `crate::send::pickable_window` in the shape the calendar takes it.
fn pickable_window(
    now: &dyn crate::send::SendClock,
    zone: &dyn crate::local_time::LocalOffset,
) -> (crate::kit::pills::Day, crate::kit::pills::Day) {
    let (first, last) = crate::send::pickable_window(now, zone);
    (
        crate::kit::pills::Day { year: first.0, month: first.1, day: first.2 },
        crate::kit::pills::Day { year: last.0, month: last.1, day: last.2 },
    )
}

/// The three Access row labels, in the order the block draws them, so
/// [`access_label_width`] measures exactly the set that is on screen.
fn access_labels() -> [&'static str; 3] {
    [expires_label(), views_label(), open_with_label()]
}

/// §5a's Access label type size.
const ACCESS_LABEL_PX: f32 = 13.0;

/// **How wide the label column is, for the width this block was actually
/// given.**
///
/// §5a's answer is 96 and that is the first answer this returns. It is not
/// the only one it can return, and the reason is the detail column: 250
/// points of card at `settings::MIN_VAULT_WINDOW_SIZE` is 226 inside
/// `FORM_CARD_PAD_X`, and `96 + 14 + 150` is 260. Something has to
/// give, and it is worth being exact about what:
///
///   * **Not the control.** [`EXPIRY_FIELD_WIDTH`] is 150 because the widest
///     row it has to state is `A date you pick…`; a narrower box elides the
///     answer in force, which is the one thing that control exists to show.
///   * **Not the block's shape.** Stacking each label above its control at
///     narrow widths would make the same form two different forms depending
///     on how the window is dragged.
///   * **The column's WIDTH, not its existence.** §5a's claim here is that
///     three questions have their answers on one vertical line -- which is a
///     claim about the three agreeing with each other, not about the number
///     96. Measuring the widest of the three labels and giving all three that
///     keeps the claim exactly and costs the block nothing it can see.
///
/// It is a function of the room rather than a constant for the same reason
/// `action_pad_for` is: the pane is resizable, so the answer has to be too.
fn access_label_width(ui: &egui::Ui) -> f32 {
    let ink = crate::kit::tokens::palette(ui.ctx()).text_nav;
    let room = ui.available_width();
    if ACCESS_LABEL_WIDTH + ACCESS_ROW_GAP + EXPIRY_FIELD_WIDTH <= room {
        return ACCESS_LABEL_WIDTH;
    }
    access_labels()
        .iter()
        .map(|label| {
            ui.painter()
                .layout_no_wrap(
                    (*label).to_string(),
                    egui::FontId::new(ACCESS_LABEL_PX, egui::FontFamily::Proportional),
                    ink,
                )
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        .ceil()
}

/// One Access row: a fixed-width label, then whatever the caller draws.
///
/// The label column is fixed rather than laid out naturally because that is
/// the whole visual claim of §5a's block -- three questions whose answers
/// start on one vertical line. Laid out naturally, "Expires", "Views" and
/// "Open with" are three different widths and the three controls step
/// rightwards down the card.
///
/// **And that is what it did**, for as long as the column was drawn with
/// `allocate_ui_with_layout`. That function allocates what its CHILD ended up
/// occupying, not the size it was asked for, so the "fixed" 96-point column
/// was in fact each label's own width -- the three controls stepped rightwards
/// exactly as this doc says they must not, on both composers, in every
/// screenshot ever taken of either. The slot is now allocated first and the
/// label placed into it, which is `theme::modal_answer`'s idiom and is the
/// only one in this codebase that actually reserves a rectangle.
fn access_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    label_width: f32,
    enabled: bool,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let p = crate::kit::tokens::palette(ui.ctx());
    ui.horizontal(|ui| {
        // The design's gap, rather than egui's default item spacing, applied
        // once for the whole row so the note after a control sits the same
        // distance from it as the control sits from its label.
        ui.spacing_mut().item_spacing.x = ACCESS_ROW_GAP;
        let (slot, _) = ui.allocate_exact_size(
            egui::vec2(label_width, ACCESS_FIELD_HEIGHT),
            egui::Sense::hover(),
        );
        let mut cell = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(slot)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        cell.label(
            egui::RichText::new(label)
                .size(ACCESS_LABEL_PX)
                .color(if enabled { p.text_nav } else { p.text_ghost }),
        );
        body(ui)
    })
    .inner
}

/// The Recipient row's label, 5a's own word.
pub fn recipient_label() -> &'static str {
    crate::i18n::t("sends.recipient_label")
}
/// What the empty box says. Optional, and it says so: a Send needs no
/// recipient, and naming one only files the Send under that person.
pub fn recipient_hint() -> &'static str {
    crate::i18n::t("sends.recipient_hint")
}
/// The eyebrow over the suggestions.
pub fn suggestions_eyebrow() -> &'static str {
    crate::i18n::t("sends.suggestions_eyebrow")
}
/// The forget mark at the end of each suggestion.
pub const FORGET_MARK: &str = "\u{00D7}";

/// A suggestion's hover wash, rounded inside the list's own 9pt corner.
const SUGGESTION_ROW_RADIUS: CornerRadius = CornerRadius::same(10);

/// A suggestion row (the v2 popover): a 30 tile with 7 above and below.
const SUGGESTION_ROW_HEIGHT: f32 = 44.0;

/// How many Sends this file holds for a person, beside their address.
pub fn sent_count_words(count: usize) -> String {
    crate::i18n::tf("sends.sent_count", &[("count", &count.to_string())])
}

/// What the Recipient row reports: nothing, or that a suggestion's
/// [`FORGET_MARK`] was pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipientAnswer {
    Nothing,
    Forget(String),
}

/// **5a's Recipient row, and the people sent to before.**
///
/// The owner: "if sent once - we should save the email\recepient and suggest
/// those from the list next time, person can also click x in the list to
/// delete a person". A box in the Access block's label column; while it has
/// focus -- or the pointer is over the list, so a click on a suggestion is
/// not lost to the box giving up focus on the press -- the people in
/// `crate::sent_history` whose address contains what is typed, most recently
/// sent first. A click fills the box; [`FORGET_MARK`] asks to forget the
/// person, which the window confirms first when they still hold shares.
///
/// It is a label kept on this PC, not a lock on the link: see
/// `crate::sent_history`.
pub fn draw_recipient_row(
    ui: &mut egui::Ui,
    recipient: &mut String,
    history: &crate::sent_history::SentHistory,
    enabled: bool,
) -> RecipientAnswer {
    let label_width = access_label_width(ui);
    ui.add_space(ACCESS_ROW_SPACING);
    let field = access_row(ui, recipient_label(), label_width, enabled, |ui| {
        let width = ui.available_width();
        ui.add_enabled_ui(enabled, |ui| crate::kit::input::inline(ui, recipient, recipient_hint(), width, false))
            .inner
    });
    match draw_people_suggestions(
        ui,
        egui::Id::new("record-recipient-suggestions"),
        &field,
        recipient,
        history,
        enabled,
        suggestions_eyebrow(),
        &|person| sent_count_words(person.send_ids.len()),
    ) {
        Some(email) => RecipientAnswer::Forget(email),
        None => RecipientAnswer::Nothing,
    }
}

/// **The people suggested under an address box** -- 5a's `SENT TO BEFORE`
/// list, and 6a's `SHARED WITH BEFORE`, which is the same list fed by both
/// kinds of entry. Answers the address whose [`FORGET_MARK`] was pressed.
///
/// One function for the two boxes that suggest people, because 6a's own note
/// is that the Share dialog's list is the Send composer's list, renamed: the
/// same rows, the same hover wash, the same ✕ at the same inset. The two
/// differ in their eyebrow and in what the count beside each address says --
/// a Send composer counts Sends, the Share dialog counts both kinds -- so
/// those two are what a caller passes.
///
/// While `field` has focus -- or the pointer is over the list, so a click on
/// a suggestion is not lost to the box giving up focus on the press -- the
/// people in `crate::sent_history` whose address contains what is typed, most
/// recently sent first. A click fills the box.
#[allow(clippy::too_many_arguments)]
pub fn draw_people_suggestions(
    ui: &mut egui::Ui,
    popup_id: egui::Id,
    field: &egui::Response,
    typed: &mut String,
    history: &crate::sent_history::SentHistory,
    enabled: bool,
    eyebrow: &str,
    count: &dyn Fn(&crate::sent_history::Person) -> String,
) -> Option<String> {
    let recipient = typed;
    let mut answer = None;
    let last: Option<egui::Rect> = ui.data(|d| d.get_temp(popup_id));
    let pointer_in = last.is_some_and(|rect| {
        ui.input(|i| i.pointer.hover_pos().is_some_and(|at| rect.contains(at)))
    });
    let people = history.suggestions(recipient);
    if !(enabled && !people.is_empty() && (field.has_focus() || pointer_in)) {
        ui.data_mut(|d| d.remove::<egui::Rect>(popup_id));
        return answer;
    }
    let width = field.rect.width();
    let shown = egui::Area::new(popup_id)
        .order(egui::Order::Foreground)
        .fixed_pos(field.rect.left_bottom() + egui::vec2(0.0, 4.0))
        .show(ui.ctx(), |ui| {
            // The v2 popover: a white card at radius 14 with the design's ring
            // and soft shadow, 8 of padding, tracked capitals over rows with
            // an initials tile.
            let palette = crate::kit::tokens::palette(ui.ctx());
            crate::kit::menu::RICH
                .frame(&palette)
                .show(ui, |ui| {
                    let inner = (width - 16.0).max(160.0);
                    ui.set_width(inner);
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        crate::kit::card::section_label(ui, eyebrow, palette.text_ghost);
                    });
                    ui.add_space(4.0);
                    for person in &people {
                        let (row, pressed) =
                            ui.allocate_exact_size(egui::vec2(inner, SUGGESTION_ROW_HEIGHT), egui::Sense::click());
                        let mark = egui::Rect::from_min_size(
                            egui::pos2(row.right() - 32.0, row.top()),
                            egui::vec2(32.0, row.height()),
                        );
                        let forget = ui.interact(
                            mark,
                            popup_id.with(&person.email).with("forget"),
                            egui::Sense::click(),
                        );
                        let p = ui.painter();
                        if pressed.hovered() || forget.hovered() {
                            p.rect_filled(row, SUGGESTION_ROW_RADIUS, palette.row_hover_blue);
                        }
                        let tile = egui::Rect::from_min_size(
                            egui::pos2(row.left() + 6.0, row.center().y - 15.0),
                            egui::Vec2::splat(30.0),
                        );
                        let (bg, fg) = crate::kit::avatar::initials_colours(&person.email);
                        let initials: String = person.email.chars().take(2).flat_map(char::to_uppercase).collect();
                        crate::kit::avatar::paint(p, tile, &crate::kit::avatar::Look::Initials { text: initials, bg, fg }, 9);
                        let text_left = tile.right() + 10.0;
                        let count = p.text(
                            egui::pos2(mark.left() - 6.0, row.center().y),
                            egui::Align2::RIGHT_CENTER,
                            count(person),
                            egui::FontId::new(13.0, egui::FontFamily::Proportional),
                            palette.text_faint,
                        );
                        let email = elided(
                            p,
                            &person.email,
                            egui::FontId::new(15.0, egui::FontFamily::Name(theme::SEMIBOLD.into())),
                            palette.ink,
                            (count.left() - 10.0 - text_left).max(0.0),
                        );
                        p.galley(egui::pos2(text_left, row.center().y - email.size().y / 2.0), email, palette.ink);
                        p.text(
                            mark.center(),
                            egui::Align2::CENTER_CENTER,
                            FORGET_MARK,
                            egui::FontId::new(15.0, egui::FontFamily::Proportional),
                            if forget.hovered() { palette.error } else { palette.text_faint },
                        );
                        if forget.hovered() || pressed.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if forget.clicked() {
                            answer = Some(person.email.clone());
                        } else if pressed.clicked() {
                            *recipient = person.email.clone();
                            ui.memory_mut(|m| m.surrender_focus(field.id));
                        }
                    }
                });
        });
    ui.data_mut(|d| d.insert_temp(popup_id, shown.response.rect));
    answer
}

/// **Design §5a's `ACCESS` block, and the one copy of it this app has.**
///
/// `record_ui::draw_export_form` calls it, in the record modal, and it is the
/// only Send composer this app has: the Sent screen's text composer went with
/// its `New Send` button, because a Send is made from a record. The block was
/// shared while there were two, so that two screens publishing one kind of
/// Send could not answer "how long does this link live, who can open it, how
/// many times" differently; it is kept here, beside the Sends it describes.
/// Before it, one composer had a lifetime row and a password tick-box, the
/// other had neither, and neither offered the view cap that
/// `SendPlan::max_access_count` has carried and published since the feature
/// was written.
///
/// # Three of §5a's six controls are built, and three are not
///
/// §5a's Access block draws six things. The three below are properties of a
/// Bitwarden Send and reach the wire; the other three are argued, by name, at
/// the bottom of this doc.
///
/// # Both optional controls are OFF by default, and neither has a switch
///
/// A password field that is empty means there is no password; a view box that
/// is empty means there is no cap. The composer used to put a tick-box in
/// front of the password ("Require a password to open the link") and that is
/// now gone -- a switch in front of a single text box is a second way to say
/// what the box already says, and it has a failure mode the box does not: a
/// ticked switch over an empty field is a state the user reads as "password
/// on", which `validate_plan` then has to refuse with a sentence about
/// turning the password off. The box is its own switch, and emptying it drops
/// the `Zeroizing` buffer, which wipes it -- the same guarantee
/// `set_wants_password` gave when it took the tick-box's `false`.
///
/// # What the block does NOT draw, and why each one is absent
///
/// **A recipient e-mail address**, **an "only this address can open it"
/// switch**, and **"tell me when it is opened"**. §5a draws all three, and
/// none of them is a property of a Bitwarden Send.
///
/// *The recipient and the address lock are one thing on the wire, and it does
/// not work here.* A Send's object does have an `emails` array and an
/// `authType` of `Email`, so the field is nameable -- but the mechanism
/// behind it is a one-time code the SERVER mails to that address before it
/// will hand over the content, and the server this app is built against
/// answers `501 Not Implemented` to every send whose `authType` is `Email`,
/// on create, on update and on access alike. Drawing the box would therefore
/// produce, for anyone who typed in it, a publish that fails -- or, worse,
/// against a server that accepted the field and did nothing with it, a link
/// the user believes is locked to one person and which anyone holding it can
/// open. That second outcome is the reason this is a refusal and not a
/// to-do: a lock that does not lock is worse than a visibly absent one.
///
/// *An open notification is not a Send concept at all.* There is no field on
/// the object, no endpoint that subscribes to one, and nothing in the
/// protocol that pushes to a client. It could only be built as polling --
/// this app asking the server for `accessCount` on a timer and comparing --
/// which is a different feature (a background job, a notification surface, a
/// thing that must run while the app is closed to be worth anything) wearing
/// a switch's clothes. A switch that silently means "if the app happens to be
/// open, and you happen to look" is not the switch the design drew.
///
/// **§5a's `Generate` beside the password** is also absent, and for a smaller
/// reason. This app masks a typed secret and offers no reveal on either of
/// these two forms -- `record_ui`'s seed passphrase and the composer's own
/// password are both plain masked fields. A generated share password that the
/// sender cannot read is a password they cannot tell the recipient, so
/// `Generate` is not one control but two, and the second one (a reveal) would
/// be this file inventing a third treatment for secrets on a form that has
/// two already. It is a coherent small feature and it is not this one.
///
/// `now` and `zone` are injected for `crate::vault_window::send_ui::words::expiry_wording`'s reason,
/// which is this whole feature's rule: nothing here reads the machine's clock
/// or its timezone, so every assertion about the sentence under the Expires
/// row is exact wherever the suite runs.
pub fn draw_access_block(
    ui: &mut egui::Ui,
    controls: AccessControls<'_>,
    enabled: bool,
    now: &dyn SendClock,
    zone: &dyn LocalOffset,
) {
    let p = crate::kit::tokens::palette(ui.ctx());
    crate::kit::card::section_label(ui, access_eyebrow(), p.text_ghost);
    ui.add_space(theme::EYEBROW_GAP);

    // Measured ONCE, at the top, and handed to all three rows: the property
    // §5a's label column is for is that the three agree, and three rows each
    // measuring for themselves is three chances to disagree by a point.
    let label_width = access_label_width(ui);

    // ---- Expires ---------------------------------------------------------
    //
    // **The segmented run is gone from this row, and the reason is that nine
    // choices are not a segmented control's question.**
    //
    // This row held `theme::segmented_control` for as long as the answer was a
    // short duration: four cells, `1 hour · 1 day · 7 days · 30 days`, one
    // control with four positions. Then the choices became nine -- months, a
    // date the user picks, and no end date at all.
    //
    // Nine will not fit, and the measurement is not close. The binding
    // container is `record_ui`'s export modal, not the composer: 360 points
    // wide with a 12-point margin each side, minus §5a's 96-point label column
    // and its 14-point gap, leaves **226 points** for the control. The four
    // cells that are there today come to a little over 200 of it. Adding
    // `3 months`, `6 months`, `12 months`, the date row and `Never` roughly
    // triples that -- a run sizes every cell to its own label, so there is no
    // setting of any constant that recovers it.
    //
    // Three shapes were considered and two were rejected:
    //
    //   * **Wrapping the run onto two or three lines.** Cheapest, and it keeps
    //     the pixels while throwing away the property that justified them. A
    //     segmented control earns its joined cells by being *one run with one
    //     lit position*; stacked into three pills that is three controls with
    //     one lit between them, which is a thing the reader has to work out
    //     rather than see. It is also 90 points of vertical space in a modal
    //     that is already scrolling.
    //
    //   * **A short run of the common choices plus a way into the rest.** Two
    //     controls for one question, and the answer in force moves between
    //     them depending on what it is -- so "what does this say right now"
    //     has two places to look. It would also have put `Never` behind a
    //     secondary surface, and `Never` is a common answer, not an advanced
    //     one: a password shared with someone in the same house is wanted
    //     again next month.
    //
    //   * **One dropdown holding all nine.** Chosen. It is a fixed box that
    //     does not grow with the set, it states the answer in force in the
    //     space the run's widest cell took, every choice including `Never` is
    //     one press from every other, and it lines up with the view-limit
    //     field below it instead of running past it. It costs one extra click
    //     on a form that already costs a name, a body and a button.
    //
    // The dropdown is `theme::dropdown` and not a widget built here, for this
    // codebase's standing rule: a control drawn privately on one screen is a
    // second design system. See that function on when a dropdown is right and
    // when a segmented run still is -- this row is the first caller, and the
    // §5a Views row's own `1 ▾` is the obvious second.
    //
    // The rows come from `send.rs` and are not spelled here: `validate_access`
    // refuses any other answer, so a row offering one would be a control that
    // cannot work.
    let labels: Vec<String> = crate::send::LIFETIME_CHOICES
        .iter()
        .map(|choice| lifetime_row_label(*choice, *controls.lifetime, zone))
        .collect();
    let choices: Vec<crate::kit::menu::Choice<'_>> = labels
        .iter()
        .zip(crate::send::LIFETIME_CHOICES)
        .map(|(label, choice)| {
            // The picked-date row is the answer in force whenever the answer
            // IS a picked date, whatever date that is -- it is one row, not a
            // row per day.
            crate::kit::menu::Choice::new(
                label.as_str(),
                match choice {
                    Some(lifetime) => *controls.lifetime == lifetime,
                    None => matches!(*controls.lifetime, crate::send::SendLifetime::Until(_)),
                },
            )
        })
        .collect();
    let current = crate::vault_window::send_ui::words::lifetime_label(*controls.lifetime, zone);
    access_row(ui, expires_label(), label_width, enabled, |ui| {
        // `dropdown_disabled` and not `add_enabled_ui`, for the reason that
        // split exists in this design system (see `toggle_pill` /
        // `toggle_pill_disabled`, and the segmented run before it): the inert
        // box senses nothing, so while a publish is in flight there is no path
        // by which it can be opened at all -- and the answer in force stays at
        // full strength rather than fading with the box round it.
        if enabled {
            if let Some(index) =
                crate::kit::menu::select(ui, "send-expiry", EXPIRY_FIELD_WIDTH, crate::kit::menu::ROW, &current, &choices)
            {
                if let Some(next) = lifetime_for_row(index, *controls.lifetime, now, zone) {
                    *controls.lifetime = next;
                }
            }
        } else {
            crate::kit::menu::select_disabled(ui, crate::kit::menu::ROW, EXPIRY_FIELD_WIDTH, &current);
        }
    });
    // **The DATE, not only the duration**, and for a sub-day lifetime the
    // clock time with it. A publishing action where being wrong about the
    // lifetime is the harm gets the thing the user can check against a
    // calendar. `expiry_wording` is `send.rs`'s own, so this line and the
    // `deletionDate` in the built JSON cannot disagree about what the choice
    // means, and the day it prints is the user's LOCAL day -- the stored
    // instant is UTC and stays UTC. For `Never` it is the one sentence that
    // says what "no end date" actually means; it does not caution, because
    // `Never` is a choice this form offers rather than one it tolerates.
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(crate::vault_window::send_ui::words::expiry_wording(*controls.lifetime, now, zone))
            .size(11.0)
            .color(p.text_faint),
    );
    // ---- the calendar, only while the answer is a date -------------------
    //
    // **A disclosure under the row, not a second popup layer.** The dropdown
    // is already a floating layer; opening a calendar inside it would mean a
    // menu whose contents change shape when one of its rows is pressed, and
    // `PopupCloseBehavior` has no reading of that which is not surprising. A
    // block that appears under the row is the pattern `detail_edit` already
    // chose for the same question, it paints in one frame so a test can read
    // it, and it leaves the answer and the means of changing it on screen
    // together.
    if matches!(*controls.lifetime, crate::send::SendLifetime::Until(_)) {
        ui.add_space(6.0);
        let (first, last) = pickable_window(now, zone);
        let selected = controls
            .lifetime
            .local_day(now, zone)
            .map(|(year, month, day)| crate::kit::pills::Day { year, month, day });
        // The calendar is drawn while a publish is in flight too, and it is
        // simply not asked for its answer: the chosen day stays legible, which
        // is what the row above it does, and a grid that vanished for the
        // duration of a publish would take the reader's own answer off the
        // card at the moment they are watching it be used.
        if let Some(day) = crate::kit::pills::date_picker(ui, EXPIRY_CALENDAR_ID, selected, first, last) {
            if enabled {
                *controls.lifetime =
                    crate::send::SendLifetime::on_local_day(day.year, day.month, day.day, zone);
            }
        }
    }
    ui.add_space(ACCESS_ROW_SPACING);

    // ---- Views -----------------------------------------------------------
    //
    // **A typed number and not §5a's `1 ▾` dropdown.** A dropdown is a fixed
    // set of answers, and there is no fixed set here: the field is a `u32` on
    // the wire and the useful values run from 1 to whatever the sender's
    // situation is. It also cannot express the off position without a "no
    // limit" row that reads as one of the numbers, where an empty box says it
    // by being empty. Everything the box means is `view_limit_from`, which is
    // a pure function and not a rule inside this closure.
    let mut typed = controls.max_access_count.map(|n| n.to_string()).unwrap_or_default();
    access_row(ui, views_label(), label_width, enabled, |ui| {
        // `theme::inline_field` and not a bare `egui::TextEdit`, which is what
        // stood here: the bare one wears egui's frame, egui's radius and
        // egui's one-line height, so this row's box and the `Open with` box
        // below it and the two boxes on the composer above were four
        // different-looking controls on one card. See that function.
        let changed = ui
            .add_enabled_ui(enabled, |ui| {
                crate::kit::input::inline(ui, &mut typed, views_hint(), VIEW_LIMIT_FIELD_WIDTH, false)
            })
            .inner
            .changed();
        if changed {
            *controls.max_access_count = view_limit_from(&typed);
        }
        ui.label(
            egui::RichText::new(views_note(*controls.max_access_count))
                .size(12.0)
                .color(p.text_faint),
        );
    });
    ui.add_space(ACCESS_ROW_SPACING);

    // ---- Open with -------------------------------------------------------
    //
    // **The buffer is taken out of the plan and put back**, rather than a
    // `get_or_insert_with(...)` that would leave an empty `Some` behind the
    // moment the field is touched. Taken, typed into, and put back only if it
    // still holds something: an emptied box drops the `Zeroizing` here, which
    // wipes it, and leaves the plan's `password` at `None` -- which is
    // exactly "there is no password on this Send" rather than "there is an
    // empty one", the state `validate_plan` has to refuse.
    //
    // Masked with `.password(true)`, which is what BOTH of this app's forms
    // already do for a typed secret -- the composer's own password field was
    // one, and `record_ui`'s seed passphrase is another. `totp_add`'s
    // Reveal/Hide is a different job: it unmasks a secret the app is SHOWING
    // the user, not one they are typing.
    let mut buffer = controls
        .password
        .take()
        .unwrap_or_else(|| zeroize::Zeroizing::new(String::new()));
    access_row(ui, open_with_label(), label_width, enabled, |ui| {
        // **§5a's `Generate`**, which this row did not have.
        //
        // The design puts it at the right end of this row and it is the one
        // control on the card that makes the share password a realistic
        // answer rather than an aspiration: a link password typed by hand is
        // a link password the recipient can guess, and the alternative on
        // offer -- opening the vault's own generator in another window,
        // copying, coming back -- is why this box was usually left empty.
        //
        // Measured first and the field given what is left, for the reason
        // every row in this app that ends in a control is laid out that way:
        // a field taking `available_width` pushes whatever follows it off the
        // card.
        let link = ui
            .painter()
            .layout_no_wrap(
                generate_label().to_string(),
                egui::FontId::proportional(ACCESS_LINK_PX),
                p.blue_deep,
            )
            .size()
            .x;
        let room = (ui.available_width() - link - ACCESS_LINK_GAP).max(0.0);
        ui.add_enabled_ui(enabled, |ui| {
            crate::kit::input::inline(ui, &mut buffer, password_hint(), room, true);
        });
        ui.add_space(ACCESS_LINK_GAP);
        if enabled && crate::kit::controls::link(ui, generate_label(), ACCESS_LINK_PX).clicked() {
            // The vault's own generator at its own defaults -- one generator
            // in this app, not a second recipe written here. A refusal (the
            // recipe cannot produce nothing at these defaults) leaves the box
            // as it was rather than clearing a password the user had typed.
            if let Ok(made) = crate::password_gen::generate_password(
                &crate::vault_bridge::PasswordRecipe::default(),
            ) {
                buffer = made;
            }
        }
    });
    *controls.password = (!buffer.is_empty()).then_some(buffer);
}

/// The inline band. Same shape the item list's band has -- one line, clicking
/// it anywhere dismisses -- drawn here because the item list is not on screen
/// when this pane is.
fn draw_notice_band(ui: &mut egui::Ui, message: &str) -> bool {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
    let p = crate::kit::tokens::palette(ui.ctx());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), p.blue_wash);
    painter.text(
        egui::pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        message,
        egui::FontId::new(12.0, egui::FontFamily::Proportional),
        p.error,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

/// **The abandonment counter really counts** -- so that every assertion
/// written against it, in this file and in `vault_window::run`, is saying
/// something.
///
/// A `debug_assert_eq!(abandoned_in_this_thread(), 0, ..)` that could never be
/// anything but zero is not a hold, it is decoration, and this is the only
/// place that difference can be measured directly. Each test runs on a thread
/// of its own, because the counter is thread-local by design and monotonic:
/// reading it on the test runner's thread would be reading whatever every
/// other test on that thread had already done.
#[cfg(test)]
mod verdict_linearity {
    use super::*;

    /// Runs `body` and answers with how far the count moved across it.
    ///
    /// A DELTA rather than the raw count, and no thread of its own:
    /// `std::thread::spawn` is censused crate-wide by
    /// `job_object::the_thread_spawn_census_is_exact`, and a test helper is not
    /// a reason to widen that census. It does not need one -- libtest already
    /// runs every test on a thread of its own, so the control below really is
    /// measuring a fresh thread-local.
    fn abandoned_by(body: impl FnOnce()) -> usize {
        let before = abandoned_in_this_thread();
        assert_eq!(
            before, 0,
            "control: this test's own thread starts with a non-zero abandonment count, \
             so the counter is not thread-local and every measurement below is somebody \
             else's"
        );
        body();
        abandoned_in_this_thread() - before
    }

    /// **THE LIVENESS CONTROL for every assertion on this counter.** A verdict
    /// dropped while it still holds an action is counted -- which is what a
    /// shadowed Sends action must do, whatever state it is gated on.
    #[test]
    fn a_verdict_dropped_instead_of_applied_is_counted() {
        assert_eq!(
            abandoned_by(|| {
                let verdict = SendUiVerdict::seal(SendUiAction::Refresh);
                drop(verdict);
            }),
            1,
            "a `SendUiVerdict` was dropped still holding its action and nothing counted it, \
             so `abandoned_in_this_thread` reports zero no matter what happens and every \
             assertion on it -- including `vault_window::run`'s own `debug_assert` -- holds \
             nothing at all"
        );
    }

    /// And a verdict that was applied is NOT counted, so the assertion is not
    /// one that fails on a correct frame.
    #[test]
    fn a_verdict_that_was_applied_is_not_counted() {
        assert_eq!(
            abandoned_by(|| {
                let verdict = SendUiVerdict::seal(SendUiAction::Refresh);
                assert_eq!(verdict.into_action(), SendUiAction::Refresh);
            }),
            0,
            "applying a verdict counted it as abandoned, so the count is a count of verdicts \
             and not of LOST ones -- every assertion on it would fail on a correct frame"
        );
    }

    /// The count is per abandonment rather than a flag, so two losses read as
    /// two -- a frame that drops one verdict and a run that drops several are
    /// distinguishable in a failure message.
    #[test]
    fn each_abandoned_verdict_is_counted_separately() {
        assert_eq!(
            abandoned_by(|| {
                drop(SendUiVerdict::seal(SendUiAction::Refresh));
                drop(SendUiVerdict::seal(SendUiAction::CancelDelete));
            }),
            2,
            "two abandoned verdicts read as something other than two"
        );
    }

    /// **And the pane's own product is a verdict that must be consumed**, so
    /// the mechanism is on the real path and not only on hand-built values.
    /// This is what makes `let _ = draw_send_pane(..)` a counted loss rather
    /// than a silent one anywhere in the crate.
    #[test]
    fn the_pane_hands_back_a_verdict_that_counts_when_it_is_dropped() {
        assert_eq!(
            abandoned_by(|| {
                let ctx = egui::Context::default();
                let state = SendPaneState::Loading;
                // **Two warm-up frames, because the pane now paints in this
                // app's own faces.** `theme::apply`'s families only exist
                // from the frame AFTER it is called, and the list column's
                // strip draws a letterspaced eyebrow in `theme::BOLD`;
                // without this the draw panics inside epaint with
                // "FontFamily::Name(..) is not bound to any fonts" and the
                // count below is never reached. That would make this test
                // fail loudly rather than silently, which is why it is a
                // fixture fix and not a hole -- but a panic is not the
                // property being asserted.
                let _ = ctx.run_ui(Default::default(), |_ui| {});
                theme::apply(&ctx);
                let _ = ctx.run_ui(Default::default(), |_ui| {});
                let _ = ctx.run_ui(Default::default(), |ui| {
                    // Deliberately dropped rather than applied: this is the
                    // shape every measured shadow reduces to.
                    let _ = draw_send_pane(ui, &state, None, SendDeleteView::default(), SendView::Mine(crate::vault_window::sidebar::SendScope::All), &mut None, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none());
                });
            }),
            1,
            "the Sends pane's own answer can be thrown away without anything counting it, so \
             the linearity `SendUiVerdict` exists for does not reach the real pane"
        );
    }
}

#[cfg(test)]
mod paint_tests {
    //! What this pane **actually paints**, driven through real frames at the
    //! smallest window the OS will let the user make.
    //!
    //! Two hard-won details are baked in. (1) `theme::apply`'s font families
    //! only exist from the frame after it is called, so every fixture runs
    //! two warm-up frames first. (2) **egui culls shapes entirely outside the
    //! screen rect**, so a control pushed off the pane comes back as
    //! *nothing* rather than as a rect out of bounds -- which is why every
    //! geometry assertion here is preceded by a count assertion, and why the
    //! button is measured for a non-zero size rather than merely found.

    use super::*;
    use crate::send::FixedClock;

    const NOW: i64 = 1_786_320_000_000;

    /// The offset every assertion in this module stands at. Injected for
    /// `send::expiry_wording`'s stated reason: no test in this crate reads
    /// the machine's timezone.
    const UTC: crate::local_time::FixedOffset = crate::local_time::FixedOffset(0);

    /// The vault window's centre pane at the **minimum window size**: 900x600
    /// is `settings::MIN_VAULT_WINDOW_SIZE`, less the sidebar's 212. If the
    /// window floor ever moves, this is measured off the constant and moves
    /// with it.
    ///
    /// **The width is now exact, and it used to carry a 40pt "generous
    /// allowance for the titlebar and chrome".** That allowance was harmless
    /// while this pane was one column -- it only ever made the assertions
    /// stricter than reality -- and it stopped being harmless the moment the
    /// pane became a fixed 390pt list beside a detail that takes what is
    /// left: 40pt off the width is 40pt off the DETAIL alone, which is a
    /// sixth of its content box at the floor, and a control row tuned against
    /// that number would have been tuned against a pane narrower than any
    /// user can make. The height keeps its allowance, where it is still only
    /// a conservative guess at the chrome above.
    fn min_pane_size() -> egui::Vec2 {
        let (w, h) = crate::settings::MIN_VAULT_WINDOW_SIZE;
        egui::vec2(w as f32 - crate::vault_window::SIDEBAR_WIDTH, h as f32 - 120.0)
    }

    /// The width the DETAIL column has at [`min_pane_size`], which is the
    /// number every control in that column has to fit inside.
    fn min_detail_width() -> f32 {
        min_pane_size().x - crate::vault_window::LIST_WIDTH
    }

    #[derive(Default)]
    struct Painted {
        text: Vec<String>,
        rects: Vec<egui::Rect>,
        /// The rect of each painted text run, by its text.
        text_rects: Vec<(String, egui::Rect)>,
        /// Each filled rectangle **with the colour it was filled in**.
        ///
        /// `rects` above drops the fill, which is fine for the geometry
        /// assertions it was added for and useless for the only question a
        /// test can ask about a button: what colour is it. A segmented
        /// control's chosen cell and a primary button are both "a rectangle
        /// somewhere behind a label" until the fill is read.
        fills: Vec<(egui::Rect, egui::Color32)>,
        /// Each rectangle's **outline**, with the colour it was stroked in.
        ///
        /// `fills` cannot answer for the composer's card: `theme::form_card`
        /// paints its edge as a separate transparent-filled `rect_stroke`
        /// after the contents (see that function for why), so the card's
        /// border arrives as a shape with no fill at all and would be
        /// invisible to every assertion in this module.
        strokes: Vec<(egui::Rect, egui::Color32)>,
        /// Every textured rectangle -- a favicon is the only picture this
        /// screen paints, and it paints no string and no plain fill.
        images: Vec<egui::Rect>,
        /// Runs painted with a line through them.
        struck: Vec<String>,
        /// Where in `text_rects` the Send detail modal's own words begin: the
        /// scrim is painted after the page and before the dialog, so what
        /// follows it is the modal's. `None` when no modal was up.
        dialog_from: Option<usize>,
    }

    impl Painted {
        fn has(&self, needle: &str) -> bool {
            self.text.iter().any(|t| t.contains(needle))
        }
        fn count(&self, needle: &str) -> usize {
            self.text.iter().filter(|t| t.contains(needle)).count()
        }
        fn rect_of(&self, needle: &str) -> Option<egui::Rect> {
            self.text_rects
                .iter()
                .find(|(t, _)| t.contains(needle))
                .map(|(_, r)| *r)
        }

        /// Every rect a run of **exactly** `label` was painted in.
        ///
        /// **Exact and not `contains`, which is what the two above do.** That
        /// is right for a sentence -- "is this paragraph on screen" -- and
        /// wrong for a control: a sentence that names a button contains the
        /// button's label, so a substring count cannot tell the sentence from
        /// the button it names. Naming the button in prose is good writing
        /// and the test has to be the thing that adapts.
        fn rects_of_exact(&self, label: &str) -> Vec<egui::Rect> {
            self.text_rects
                .iter()
                .filter(|(t, _)| t == label)
                .map(|(_, r)| *r)
                .collect()
        }

        fn count_exact(&self, label: &str) -> usize {
            self.rects_of_exact(label).len()
        }

        /// Runs of exactly `label` painted on the PAGE (the cards), and in
        /// the Send detail MODAL over it, told apart by where the scrim fell
        /// in the paint order.
        ///
        /// **The page and the modal draw some of the same words** -- a card
        /// and the modal of the same Send both carry its pill -- so a
        /// whole-screen count cannot say where a thing is. "The pill is on
        /// the card" and "the pill is on the modal" are two claims.
        fn in_list(&self, label: &str) -> usize {
            let end = self.dialog_from.unwrap_or(self.text_rects.len());
            self.text_rects[..end].iter().filter(|(t, _)| t == label).count()
        }

        fn in_detail(&self, label: &str) -> usize {
            let from = self.dialog_from.unwrap_or(self.text_rects.len());
            self.text_rects[from..].iter().filter(|(t, _)| t == label).count()
        }

        /// Every run the modal painted.
        fn dialog_text_rects(&self) -> impl Iterator<Item = &(String, egui::Rect)> {
            let from = self.dialog_from.unwrap_or(self.text_rects.len());
            self.text_rects[from..].iter()
        }

        /// The rect of the modal's run of exactly `label`.
        fn dialog_rect_of(&self, label: &str) -> egui::Rect {
            self.dialog_text_rects()
                .find(|(t, _)| t == label)
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("{label:?} was not painted in the modal: {:?}", self.text))
        }

        /// Where a click on `label` lands: the modal's runs when it has any
        /// (the scrim is over the page), the page's otherwise.
        fn rects_clickable(&self, label: &str) -> Vec<egui::Rect> {
            let modal: Vec<egui::Rect> =
                self.dialog_text_rects().filter(|(t, _)| t == label).map(|(_, r)| *r).collect();
            if modal.is_empty() {
                self.text_rects[..self.dialog_from.unwrap_or(self.text_rects.len())]
                    .iter()
                    .filter(|(t, _)| t == label)
                    .map(|(_, r)| *r)
                    .collect()
            } else {
                modal
            }
        }

        /// The **smallest** filled rectangle containing `inner`, and its fill
        /// -- the control a label sits on rather than the card the control
        /// sits on. Smallest and not first, because the card, the pane and
        /// any wrapping frame all contain the label too.
        fn fill_behind(&self, inner: egui::Rect) -> Option<(egui::Rect, egui::Color32)> {
            self.fills
                .iter()
                .filter(|(r, _)| r.contains_rect(inner))
                .min_by(|a, b| {
                    let area = |r: &egui::Rect| r.width() * r.height();
                    area(&a.0).partial_cmp(&area(&b.0)).expect("finite rects")
                })
                .copied()
        }

        /// [`Self::fill_behind`], found from a control's own words.
        fn control_under(&self, label: &str) -> (egui::Rect, egui::Color32) {
            let text = self
                .rect_of(label)
                .unwrap_or_else(|| panic!("{label:?} was not painted at all: {:?}", self.text));
            self.fill_behind(text).unwrap_or_else(|| {
                panic!("{label:?} was painted with no filled rectangle behind it at all")
            })
        }
    }

    fn collect(shape: &egui::Shape, out: &mut Painted) {
        match shape {
            egui::Shape::Text(text) => {
                if text.galley.job.sections.iter().any(|s| s.format.strikethrough.width > 0.0) {
                    out.struck.push(text.galley.text().to_owned());
                }
                out.text.push(text.galley.text().to_owned());
                out.text_rects
                    .push((text.galley.text().to_owned(), text.visual_bounding_rect()));
            }
            egui::Shape::Rect(rect) => {
                // The scrim: a window-sized rectangle in the dialog's blue-grey
                // at some strength up to its own (it fades in, so the first
                // frames are fainter than `modal::SCRIM`).
                let scrim = rect.rect.min == egui::Pos2::ZERO
                    && rect.rect.width() >= 600.0
                    && rect.fill.a() > 0
                    && rect.fill.a() <= crate::kit::modal::SCRIM.a();
                if scrim && out.dialog_from.is_none() {
                    out.dialog_from = Some(out.text_rects.len());
                }
                out.rects.push(rect.rect);
                out.fills.push((rect.rect, rect.fill));
                out.strokes.push((rect.rect, rect.stroke.color));
                if rect.brush.is_some() {
                    out.images.push(rect.rect);
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, out);
                }
            }
            _ => {}
        }
    }

    /// Runs `f` for three frames and answers the last one's output. **A
    /// dialog's card is an anchored `Area`, invisible on its first pass**, so
    /// a harness that draws once never sees the modal the page opened.
    fn warm_run(
        ctx: &egui::Context,
        input: impl Fn() -> egui::RawInput,
        mut f: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        for _ in 0..2 {
            let _ = ctx.run_ui(input(), |ui| f(ui));
        }
        ctx.run_ui(input(), |ui| f(ui))
    }

    /// Runs `draw_send_pane` in a pane of `size` and returns everything it
    /// painted, plus the action of the last frame.
    fn paint(state: &SendPaneState, notice: Option<&str>, size: egui::Vec2) -> (Painted, SendUiAction) {
        paint_with(state, notice, size, SendDeleteView::default())
    }

    /// The row every fixture describes in the detail pane unless it says
    /// otherwise: the FIRST one.
    ///
    /// **Every control on this screen except Refresh and New Send lives in
    /// the detail pane now**, so a fixture that picked nothing would paint a
    /// list beside the words "Pick a Send..." and every assertion about a
    /// control would be an assertion about a pane that is not showing one.
    /// Picking the first row is what a user does before they can press
    /// anything, so it is what the default fixture does; [`paint_picking`]
    /// and [`click_nth_picking`] take a different row where the test is about
    /// WHICH row the control acted on.
    fn first_row_id(state: &SendPaneState) -> Option<String> {
        match state {
            SendPaneState::Rows(rows) => rows.first().map(|row| row.id.clone()),
            _ => None,
        }
    }

    /// The unfiltered SHARING screen, which is what every fixture here draws
    /// unless it is about the sub-filters.
    const ALL_SENDS: crate::vault_window::sidebar::SendScope =
        crate::vault_window::sidebar::SendScope::All;

    /// [`paint`], with the window's delete state as the pane would really be
    /// handed it.
    fn paint_with(
        state: &SendPaneState,
        notice: Option<&str>,
        size: egui::Vec2,
        delete: SendDeleteView<'_>,
    ) -> (Painted, SendUiAction) {
        paint_picking(state, notice, size, delete, first_row_id(state))
    }

    /// [`paint_with`], describing a NAMED row in the detail pane.
    fn paint_picking(
        state: &SendPaneState,
        notice: Option<&str>,
        size: egui::Vec2,
        delete: SendDeleteView<'_>,
        picked: Option<String>,
    ) -> (Painted, SendUiAction) {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(input(), |_ui| {});

        let mut selected = picked;
        let mut action = SendUiAction::None;
        let output = warm_run(&ctx, input, |ui| {
            action = draw_send_pane(ui, state, notice, delete, SendView::Mine(ALL_SENDS), &mut selected, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });

        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        assert!(
            !painted.text.is_empty(),
            "the pane painted no text at all, so every assertion over this list would pass \
             against nothing"
        );
        (painted, action)
    }

    /// **The design-system BOX a label sits in**, and not whatever rectangle
    /// happens to be smallest around it.
    ///
    /// [`Painted::control_under`] takes the smallest filled rect containing
    /// the text, which is right for a button and wrong for a field: every box
    /// in `theme.rs` puts a frameless `egui::TextEdit` inside itself, and a
    /// frameless `TextEdit` still paints its own transparent frame at the
    /// text's inset rect. That rect is smaller than the box and ten points to
    /// the right of it, so a test written against `control_under` measures a
    /// 15-point-tall field starting inside its own padding -- which is how
    /// this pair of assertions failed the first time they were run against a
    /// form that was in fact correct.
    fn box_under(painted: &Painted, label: &str) -> egui::Rect {
        let text = painted
            .rect_of(label)
            .unwrap_or_else(|| panic!("{label:?} was not painted at all: {:?}", painted.text));
        let area = |r: &egui::Rect| r.width() * r.height();
        painted
            .fills
            .iter()
            .filter(|(rect, colour)| *colour == crate::kit::tokens::Palette::LIGHT.card && rect.contains_rect(text))
            .map(|(rect, _)| *rect)
            .min_by(|a, b| area(a).total_cmp(&area(b)))
            .unwrap_or_else(|| {
                panic!("{label:?} is not inside any box this design system painted")
            })
    }

    /// **§5a's Access block is three questions whose answers start on one
    /// vertical line, and for the whole life of this block they did not.**
    ///
    /// `access_row` reserved its label column with
    /// `Ui::allocate_ui_with_layout`, which allocates what the child ended up
    /// occupying rather than the size it was asked for -- so the "fixed" 96
    /// points was in fact each label's own width, and `Expires`, `Views` and
    /// `Open with` being three different widths stepped their three controls
    /// rightwards down the card. It was in every screenshot ever taken of
    /// the block and no test could see it, because every assertion on
    /// this block was about one row at a time.
    ///
    /// The floor pane is the half of this that matters most: 96 + 14 + 150 is
    /// 260 against 226 of card, so the design's own column does not fit and
    /// `access_label_width` narrows it. What must survive that is not the 96
    /// -- it is the three agreeing.
    #[test]
    fn the_access_rows_start_their_controls_on_one_line() {
        for (where_, pane) in access_cards() {
            let mut plan = a_plan();
            let painted = paint_access_at(&mut plan, true, pane);
            let chosen = crate::vault_window::send_ui::words::lifetime_label(plan.lifetime, &UTC);

            let expires = box_under(&painted, &chosen);
            let views = box_under(&painted, views_hint());
            let open_with = box_under(&painted, password_hint());

            for (name, rect) in [("Views", views), ("Open with", open_with)] {
                assert!(
                    (rect.left() - expires.left()).abs() <= 1.0,
                    "{where_}: the {name} control starts at {} against the Expires control's \
                     {} -- §5a's Access block is a label column, and controls that step \
                     rightwards are what having one prevents",
                    rect.left(),
                    expires.left()
                );
            }
        }
    }

    /// **§5a's ACCESS block, painted on its own card**, with whatever plan
    /// the caller wants and the block live or inert.
    ///
    /// The block used to be reached from here only through the Sent screen's
    /// text composer, which drew it on the same card the record composer
    /// does; the composer went with its `New Send` button, and the block did
    /// not -- `record_ui::draw_export_form` draws it for every Send made from
    /// a record. So these tests draw it the way that card does, on
    /// `theme::form_card`, through the same three `&mut`s into a
    /// `SendPlan`, and lose none of what they measured.
    ///
    /// `enabled: false` is the card while a publish is running, which is the
    /// state the record composer draws it in.
    fn paint_access_at(
        plan: &mut crate::send::SendPlan,
        enabled: bool,
        size: egui::Vec2,
    ) -> Painted {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(input(), |_ui| {});

        let output = ctx.run_ui(input(), |ui| {
            crate::kit::form::section_card(ui, |ui| {
                crate::kit::form::section_card_body_at(ui, crate::kit::form::section_card_pad_x(ui.available_width()), |ui| {
                    draw_access_block(
                        ui,
                        AccessControls {
                            lifetime: &mut plan.lifetime,
                            password: &mut plan.password,
                            max_access_count: &mut plan.max_access_count,
                        },
                        enabled,
                        &crate::send::FixedClock(NOW),
                        &UTC,
                    );
                });
            });
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        assert!(
            painted.has(access_eyebrow()),
            "the fixture did not draw the Access block at all, so every assertion below would \
             be about an empty card: {:?}",
            painted.text
        );
        painted
    }

    /// [`paint_access_at`] on a comfortable card.
    fn paint_access(plan: &mut crate::send::SendPlan, enabled: bool) -> Painted {
        paint_access_at(plan, enabled, ROOMY_ACCESS_CARD)
    }

    /// A card with room to spare, for the assertions about the block's own
    /// internal geometry.
    const ROOMY_ACCESS_CARD: egui::Vec2 = egui::vec2(720.0, 900.0);

    /// **The two cards every assertion about the block's GEOMETRY is made
    /// against**, named together so a test cannot quietly be written at one of
    /// them.
    ///
    /// The second is the narrowest this block has ever been drawn at: the
    /// Sent screen's detail column at the pane floor, less its padding -- the
    /// 250 points §5a's Access block does not fit at the design's own
    /// measurements, which is why `access_label_width` exists. Made TALL
    /// rather than 600 high, because egui culls shapes outside the screen
    /// rect and the axis under test is the width.
    fn access_cards() -> [(&'static str, egui::Vec2); 2] {
        [
            ("the roomy card", ROOMY_ACCESS_CARD),
            ("the narrowest card", egui::vec2(min_detail_width() - 48.0, 1600.0)),
        ]
    }

    /// A plan with a name and a body, at every default -- what the record
    /// composer hands the block before the user touches it.
    fn a_plan() -> crate::send::SendPlan {
        crate::send::SendPlan {
            name: "SAP Production".to_string(),
            text: zeroize::Zeroizing::new("hunter2".to_string()),
            ..crate::send::SendPlan::default()
        }
    }

    /// **The lifetime picker is ONE control, it states the answer in force,
    /// and it is a fixed box rather than a run that grows with the set.**
    ///
    /// This test's ancestor asserted the shape of a four-cell segmented run:
    /// every cell [`SEGMENT_HEIGHT`] tall, consecutive cells joined
    /// within [`SEGMENT_SEAM`], the one in force filled blue. The
    /// control moved to `theme::dropdown` when the set reached nine (see
    /// [`draw_access_block`] for the measurement that forced it), so the run's
    /// geometry is gone -- but the property those three assertions were
    /// protecting is not, and this asserts it at the new shape:
    ///
    ///  * there is **one** control for the question, [`DROPDOWN_HEIGHT`]
    ///    tall -- not a row of buttons and not two controls between which the
    ///    answer moves;
    ///  * it **says the answer in force** when shut, so the form does not
    ///    require a press to be readable;
    ///  * it is exactly [`EXPIRY_FIELD_WIDTH`] wide whatever the answer is, so
    ///    a longer label cannot push it past the card. The old run's width was
    ///    the sum of its labels, and that is precisely what stopped working.
    #[test]
    fn the_lifetime_picker_is_one_fixed_box_that_states_the_answer() {
        let mut plan = a_plan();
        let chosen = crate::vault_window::send_ui::words::lifetime_label(plan.lifetime, &UTC);
        let painted = paint_access(&mut plan, true);

        let (shut, _) = painted.control_under(&chosen);
        assert_eq!(
            shut.height(),
            crate::kit::menu::ROW.height,
            "the lifetime control is {}pt tall against the design system's dropdown box of {}",
            shut.height(),
            crate::kit::menu::ROW.height
        );
        assert!(
            (shut.width() - EXPIRY_FIELD_WIDTH).abs() < 0.5,
            "the lifetime control is {}pt wide rather than its fixed {EXPIRY_FIELD_WIDTH} -- a \
             control whose width follows its label is the shape that overflowed the card",
            shut.width()
        );

        // The eight other answers are behind a press and must NOT be on the
        // card: a dropdown that painted its whole list shut would be a
        // segmented run with extra steps, and would overflow for the same
        // reason.
        for other in crate::send::LIFETIME_CHOICES.into_iter().flatten() {
            let label = crate::vault_window::send_ui::words::lifetime_label(other, &UTC);
            if label == chosen {
                continue;
            }
            assert!(
                !painted.has(&label),
                "the {label:?} row is on the card with the control shut: {:?}",
                painted.text
            );
        }

        // And the one that is NOT a duration is reachable in the same list,
        // rather than behind some other surface -- the point of the dropdown
        // was that `Never` costs exactly what `7 days` costs.
        assert!(
            crate::send::LIFETIME_CHOICES.contains(&Some(crate::send::SendLifetime::Never)),
            "`Never` is not one of the picker's own rows"
        );
    }

    /// **Pressing row N gives the answer row N is labelled with**, for all
    /// nine, and the picked-date row inherits rather than invents.
    ///
    /// A pure function over an index, which is what the dropdown hands back --
    /// so the one place this feature could silently publish a different
    /// lifetime from the one pressed is tested without running a frame. An
    /// off-by-one here would be invisible on screen until a link died on the
    /// wrong day.
    #[test]
    fn pressing_a_row_gives_the_answer_that_row_is_labelled_with() {
        let now = FixedClock(NOW);
        for (index, row) in crate::send::LIFETIME_CHOICES.into_iter().enumerate() {
            let got = lifetime_for_row(index, crate::send::DEFAULT_LIFETIME, &now, &UTC)
                .unwrap_or_else(|| panic!("row {index} gave no answer"));
            match row {
                Some(expected) => assert_eq!(
                    got, expected,
                    "row {index} is labelled {:?} and produces {got:?}",
                    lifetime_row_label(row, crate::send::DEFAULT_LIFETIME, &UTC)
                ),
                // The picked-date row keeps the deadline it inherited: the
                // default is seven days out, so pressing it must land on that
                // same day and not on today, on the first of a month, or on
                // anything else invented.
                None => {
                    let day = got.local_day(&now, &UTC).expect("a picked date has a day");
                    assert_eq!(
                        Some(day),
                        crate::send::DEFAULT_LIFETIME.local_day(&now, &UTC),
                        "the picked-date row moved the deadline as a side effect of opening \
                         a calendar to look at it"
                    );
                    assert!(matches!(got, crate::send::SendLifetime::Until(_)));
                }
            }
            // Whatever it produced, the encoder must accept it -- a row the
            // picker offers and the validator refuses is a control whose every
            // press is a refusal.
            assert_eq!(
                crate::send::validate_access(got, None, None, &now),
                None,
                "row {index} produces an answer the encoder refuses"
            );
        }

        // `Never` has no day to inherit, and the fallback is the default's
        // rather than a panic or a zero.
        let from_never =
            lifetime_for_row(7, crate::send::SendLifetime::Never, &now, &UTC).expect("an answer");
        assert_eq!(
            from_never.local_day(&now, &UTC),
            crate::send::DEFAULT_LIFETIME.local_day(&now, &UTC)
        );

        // An index off the end is `None` and not a panic: the dropdown and the
        // list are built from the same array, but a draw closure is not the
        // place to find out that they were not.
        assert_eq!(
            lifetime_for_row(99, crate::send::DEFAULT_LIFETIME, &now, &UTC),
            None
        );
    }

    /// **The picked-date row says what pressing it does, until it has an
    /// answer -- and then it says the answer.**
    #[test]
    fn the_picked_date_row_names_itself_and_then_names_the_date() {
        assert_eq!(
            lifetime_row_label(None, crate::send::DEFAULT_LIFETIME, &UTC),
            crate::vault_window::send_ui::words::pick_a_date_label()
        );
        let picked = crate::send::SendLifetime::on_local_day(2027, 3, 14, &UTC);
        assert_eq!(lifetime_row_label(None, picked, &UTC), "14 Mar 2027");
        // And a fixed row is never affected by what is in force.
        assert_eq!(
            lifetime_row_label(Some(crate::send::SendLifetime::Never), picked, &UTC),
            crate::vault_window::send_ui::words::never_label()
        );
    }

    /// **Every row of the picker fits inside the box that holds it.**
    ///
    /// The dropdown does not grow to its widest row -- that is the whole
    /// reason it replaced the run -- so a reworded or added choice that is
    /// wider than [`EXPIRY_FIELD_WIDTH`] would be silently clipped rather than
    /// visibly overflowing, which is the failure mode a fixed box trades for
    /// the one it fixes. This is the assertion that catches it.
    #[test]
    fn every_row_of_the_lifetime_picker_fits_the_box() {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let mut widest = 0.0f32;
        let mut name = String::new();
        let _ = ctx.run_ui(input(), |ui| {
            for row in crate::send::LIFETIME_CHOICES {
                let label = lifetime_row_label(row, crate::send::DEFAULT_LIFETIME, &UTC);
                let width = {
                    let job = crate::kit::tokens::job(crate::kit::menu::ROW.role, &label, egui::Color32::BLACK);
                    ui.fonts_mut(|f| f.layout_job(job)).size().x
                };
                if width > widest {
                    widest = width;
                    name = label;
                }
            }
        });
        assert!(widest > 0.0, "control: no row was measured at all");
        let room = EXPIRY_FIELD_WIDTH
            - (crate::kit::menu::ROW.pad_x * 2.0 + crate::kit::menu::CHEVRON_WIDTH + crate::kit::menu::ROW_GAP);
        assert!(
            widest <= room,
            "the {name:?} row is {widest}pt wide and the box leaves {room}pt for text, \
             so it is clipped"
        );
    }

    /// **While a publish is in flight the lifetime control is inert, and the
    /// answer in force is still legible.**
    ///
    /// The record composer draws the block with `enabled: false` while its
    /// `bw send create` runs. `theme::dropdown_disabled` is what the block
    /// draws in that state, and
    /// it exists for the reason its segmented-run predecessor did: the reader
    /// needs "you have this answer and cannot change it", not "you have no
    /// answer". Pinned because the alternative -- an `add_enabled_ui(false)`
    /// round the live control -- looks nearly the same in a screenshot while
    /// fading the answer with the box, and leaves a control egui will still
    /// let through on a re-layout.
    #[test]
    fn a_publish_in_flight_leaves_the_lifetime_control_inert_and_readable() {
        let mut plan = a_plan();
        let chosen = crate::vault_window::send_ui::words::lifetime_label(plan.lifetime, &UTC);
        let live = paint_access(&mut plan, true);
        let (_, live_fill) = live.control_under(&chosen);
        let painted = paint_access(&mut plan, false);

        assert!(
            painted.has(&chosen),
            "the lifetime in force is not on the card while a publish is running, so the \
             user cannot read back what they are publishing: {:?}",
            painted.text
        );
        let (_, fill) = painted.control_under(&chosen);
        assert_eq!(
            fill,
            crate::kit::tokens::Palette::LIGHT.list_bg,
            "the lifetime control is not the design system's inert box while a publish is \
             running -- either it is still live, or it has been faded out with everything \
             the user still needs to read on it"
        );
        assert_ne!(
            fill, live_fill,
            "control: the inert box and the live one paint the same, so this test would \
             pass over a control that was never disabled at all"
        );
    }

    /// **The whole of what an empty view-limit box means, and what a filled
    /// one does.**
    ///
    /// A pure function, so the states this control can be in are assertable
    /// without running a frame -- which matters more here than usual, because
    /// the dangerous state is invisible on screen: a box that looked capped
    /// and parsed to `None` would publish an uncapped link with nothing
    /// anywhere to say so.
    #[test]
    fn the_view_limit_box_reads_empty_as_no_limit_and_digits_as_a_cap() {
        assert_eq!(view_limit_from(""), None, "an empty box is the off position");
        assert_eq!(view_limit_from("   "), None, "whitespace is an empty box");
        assert_eq!(view_limit_from("1"), Some(1));
        assert_eq!(view_limit_from("42"), Some(42));

        // A zero is kept and NOT swallowed to `None`. It is a real thing to
        // have typed, and `validate_plan` has the sentence for it; turning it
        // into "no limit" here would make a typo into an uncapped link with
        // no refusal anywhere in the app.
        assert_eq!(view_limit_from("0"), Some(0));
        assert_eq!(
            crate::send::validate_access(
                crate::send::DEFAULT_LIFETIME,
                None,
                Some(0),
                &FixedClock(NOW),
            ),
            Some("A limit of zero views would make the link useless."),
            "a zero cap is accepted by the encoder, so the box may not produce one silently"
        );

        // Non-digits are dropped, so a pasted "3 views" does the obvious
        // thing rather than being refused with nothing on screen to say why.
        assert_eq!(view_limit_from("3 views"), Some(3));
        assert_eq!(view_limit_from("abc"), None);
        assert_eq!(view_limit_from("-5"), Some(5), "a minus sign is not a digit");

        // **The overflow guard, which is the reason the cap exists.** Eleven
        // digits do not fit a `u32`; an ungated `parse().ok()` would answer
        // `None`, and `None` in this control means NO LIMIT AT ALL. A user
        // holding a key down would have quietly uncapped their own link.
        let held_down = "9".repeat(20);
        assert_eq!(
            view_limit_from(&held_down),
            Some(999_999),
            "a long run of digits did not stop at {MAX_VIEW_LIMIT_DIGITS} -- if this is `None`, \
             leaning on a key turns a cap into an uncapped Send"
        );
        assert!(
            "9".repeat(MAX_VIEW_LIMIT_DIGITS).parse::<u32>().is_ok(),
            "control: {MAX_VIEW_LIMIT_DIGITS} nines do not fit a u32, so the cap is too high"
        );

        // The note beside the box says which of the two states it is in.
        assert_eq!(views_note(None), no_view_limit_note());
        assert_eq!(views_note(Some(1)), view_limit_note());
        assert_ne!(no_view_limit_note(), view_limit_note());
    }

    /// **§5a's Access block is whole, with all three of its buildable
    /// rows.**
    ///
    /// The old text composer had a lifetime row and a password tick-box and
    /// no view cap at all; the block replaced all three. This says it is
    /// whole -- and the three absences at the bottom say it did not bring with
    /// it the three controls no server behind this app can honour.
    #[test]
    fn the_access_block_is_whole() {
        let mut plan = a_plan();
        let painted = paint_access(&mut plan, true);

        assert!(painted.has(access_eyebrow()), "the ACCESS eyebrow is missing: {:?}", painted.text);
        for label in [expires_label(), views_label(), open_with_label()] {
            assert!(painted.has(label), "the {label:?} row is missing: {:?}", painted.text);
        }
        assert!(
            painted.has(no_view_limit_note()),
            "the view box is empty and says nothing about what that means: {:?}",
            painted.text
        );
        assert!(
            painted.has(password_hint()),
            "the password box is empty and says nothing about what that means: {:?}",
            painted.text
        );

        // **The tick-box is gone.** It was "Require a password to open the
        // link" over a field that appeared only once ticked; the box is its
        // own switch now, and a switch left in front of it would be a second
        // way to say what the box says.
        assert!(
            !painted.has("Require a password"),
            "the password switch is still drawn in front of a box that is its own switch"
        );

        // The three §5a rows that are absences and not to-dos. Named here so
        // that adding one reds a test rather than shipping a control that
        // cannot do what its label says.
        for absent in ["Recipient", "Only this address can open it", "Tell me when it is opened"] {
            assert!(
                !painted.has(absent),
                "{absent:?} is drawn in the Access block, and there is no server behind it"
            );
        }
    }

    /// **What is typed into the Access block reaches the plan that is
    /// published**, by the route a user actually takes.
    ///
    /// `draw_access_block` writes through three `&mut`s into the draft's own
    /// `SendPlan` fields, which `record_ui::send_plan_from` carries into the
    /// plan that is published -- there is no conversion step in between and
    /// this says so. The password
    /// half is the one that matters most: a control that drew, validated and
    /// then published `None` would ship a Send anyone with the link can open,
    /// with the user's own password visible in the box they typed it into.
    #[test]
    fn what_the_access_block_holds_is_what_would_be_published() {
        let mut plan = a_plan();
        plan.lifetime = crate::send::SendLifetime::Hours(1);
        plan.password = Some(zeroize::Zeroizing::new("share-pw-9271".to_string()));
        plan.max_access_count = Some(3);

        // A frame of the real block, which is where a block that dropped what
        // it was handed would do the dropping.
        let painted = paint_access(&mut plan, true);

        assert_eq!(plan.lifetime, crate::send::SendLifetime::Hours(1), "a frame reset the lifetime");
        assert_eq!(
            plan.password.as_deref().map(String::as_str),
            Some("share-pw-9271"),
            "a frame dropped the share password, so an open link would be published"
        );
        assert_eq!(plan.max_access_count, Some(3), "a frame dropped the view cap");
        assert_eq!(
            crate::send::validate_plan(&plan, &FixedClock(NOW)),
            None,
            "the draft the user typed is refused"
        );

        // And the sub-day lifetime is the one now on screen, spelled by the
        // one function that spells lifetimes.
        assert!(
            painted.has(&crate::vault_window::send_ui::words::lifetime_label(crate::send::SendLifetime::Hours(1), &UTC)),
            "the one-hour answer is not the one in the shut box: {:?}",
            painted.text
        );
        assert!(
            painted.has("The link stops working after 1 hour"),
            "the sentence under the run does not name the sub-day lifetime: {:?}",
            painted.text
        );
    }

    /// **A masked password box never paints what was typed into it.**
    ///
    /// The block writes a `Zeroizing` buffer through a `&mut` and hands it to
    /// a `TextEdit`; `.password(true)` is one call away from being lost in an
    /// edit, and losing it puts a share password on screen in a window the
    /// user may well be screen-sharing. Nothing else in this file would
    /// notice.
    #[test]
    fn the_share_password_is_never_painted_in_the_clear() {
        let mut plan = a_plan();
        plan.password = Some(zeroize::Zeroizing::new("share-pw-9271".to_string()));
        let painted = paint_access(&mut plan, true);
        assert!(painted.has(open_with_label()), "control: the password row did not draw");
        assert!(
            !painted.has("share-pw-9271"),
            "the share password was painted in the clear: {:?}",
            painted.text
        );
    }

    fn rows(n: usize) -> SendPaneState {
        let sends: Vec<SendSummary> = (0..n)
            .map(|i| SendSummary {
                id: format!("id{i}"),
                name: format!("send-number-{i}"),
                access_url: format!("https://send.bitwarden.com/#/{i}"),
                deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
                is_file: i % 2 == 1,
                // Live and untouched, so every row here derives to `Waiting`
                // and the geometry assertions below are measuring one pill
                // rather than four different widths.
                max_access_count: None,
                access_count: 0,
                disabled: false,
                expiration_date: String::new(),
                has_password: false,
            })
            .collect();
        pane_state(Some(&Ok(sends)), &FixedClock(NOW), &UTC)
    }

    /// A one-row pane whose single Send really is in `state`.
    ///
    /// **The control is inside the fixture**: `send_state` is asserted on the
    /// summary before it is handed to the pane, so a test below that finds no
    /// `Revoked` pill is telling you the pane did not paint one, not that the
    /// fixture was never revoked in the first place.
    fn one_row(state: crate::send::SendState) -> SendPaneState {
        use crate::send::SendState;
        let base = SendSummary {
            id: "id0".to_string(),
            name: "SAP Production".to_string(),
            access_url: "https://send.bitwarden.com/#/x".to_string(),
            deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        };
        let send = match state {
            SendState::Waiting => base,
            SendState::Opened => SendSummary { access_count: 2, ..base },
            SendState::Used => SendSummary {
                max_access_count: Some(1),
                access_count: 1,
                ..base
            },
            SendState::Expired => SendSummary {
                deletion_date: "2026-08-01T00:00:00.000Z".to_string(),
                ..base
            },
            SendState::Revoked => SendSummary { disabled: true, ..base },
        };
        assert_eq!(
            crate::send::send_state(&send, &FixedClock(NOW)),
            state,
            "control: the fixture for {state:?} does not derive to {state:?}"
        );
        pane_state(Some(&Ok(vec![send])), &FixedClock(NOW), &UTC)
    }

    /// **`Used` is the only state with a mark that is not a dot, and two of
    /// the four have no mark at all.**
    ///
    /// The distinction is the design's own and it carries meaning -- see
    /// `theme::PillMark` -- so it is asserted on the mapping rather than
    /// left to whoever next edits the four arms.
    #[test]
    fn only_the_two_live_states_carry_a_mark_and_only_one_of_them_is_a_tick() {
        use crate::send::SendState;
        assert!(matches!(
            state_tone(&crate::kit::tokens::Palette::LIGHT, SendState::Waiting).mark,
            theme::PillMark::Dot(_)
        ));
        assert!(matches!(
            state_tone(&crate::kit::tokens::Palette::LIGHT, SendState::Used).mark,
            theme::PillMark::Check(_)
        ));
        assert_eq!(state_tone(&crate::kit::tokens::Palette::LIGHT, SendState::Expired).mark, theme::PillMark::None);
        assert_eq!(state_tone(&crate::kit::tokens::Palette::LIGHT, SendState::Revoked).mark, theme::PillMark::None);
        // The four words are four words. A mapping that returned one label
        // twice would leave two states indistinguishable on screen while
        // every assertion above still passed.
        let words = [
            state_label(SendState::Waiting),
            state_label(SendState::Used),
            state_label(SendState::Expired),
            state_label(SendState::Revoked),
        ];
        let mut sorted = words.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 4, "two states are drawn with the same word: {words:?}");
    }

    /// A `SendRow` for the two assertions above.
    fn summary_row(name: &str, is_file: bool) -> SendRow {
        SendRow {
            sent: None,
            id: format!("id-of-{name}"),
            name: name.to_string(),
            access_url: "https://vault.example.com/#/send/acc/AAAAAAAAAAAAAAAAAAAAAA".to_string(),
            expiry: "Expires in 7 days".to_string(),
            is_file,
            state: crate::send::SendState::Waiting,
            // The facts the detail pane draws, at the shape a live, untouched
            // Send really has. Spelled out rather than defaulted: a `Default`
            // on `SendRow` would be a row that describes no Send at all, and
            // this file's whole subject is states that must not be
            // mistakable for one another.
            access_count: 0,
            max_access_count: None,
            has_password: false,
            activity: "Nobody has opened this link. The link works, as often as they like."
                .to_string(),
            expires: no_expiry_of_its_own().to_string(),
            deletes: "17 Aug 2026, 00:00 \u{00b7} in 7 days".to_string(),
            extendable: true,
        }
    }

    /// **The receive sentence names the tool and then limits the claim.**
    ///
    /// Two properties, and the second is the one that is easy to lose: it
    /// must not read as "Sends need the CLI", which is false for three of the
    /// four operations and is exactly the impression a user would take from
    /// the first sentence alone.
    #[test]
    fn the_receive_sentence_says_what_is_missing_without_condemning_what_is_not() {
        assert!(
            receive_needs_the_cli().contains("command-line tool"),
            "the sentence does not name the thing that is missing: {receive_needs_the_cli}", receive_needs_the_cli = receive_needs_the_cli()
        );
        for kept in ["Publishing", "listing", "revoking"] {
            assert!(
                receive_needs_the_cli().contains(kept),
                "{kept:?} is not named as still working, so the sentence reads as `Sends need the \
                 CLI`: {receive_needs_the_cli}", receive_needs_the_cli = receive_needs_the_cli()
            );
        }
        // The control: the two sentences are not the same sentence, so an
        // assertion satisfied by either is satisfied by the right one.
        assert!(
            !file_send_explanation().contains("command-line"),
            "the file sentence and the receive sentence have merged"
        );
        assert!(
            !receive_needs_the_cli().contains("file"),
            "the receive sentence has picked up the file restriction"
        );
    }

    /// Empty and failed do not share a single word on screen.
    #[test]
    fn an_empty_account_and_a_failed_fetch_paint_different_words() {
        let size = min_pane_size();
        let (empty, _) = paint(&SendPaneState::Empty, None, size);
        assert!(empty.has(empty_headline()));
        assert!(!empty.has(failed_headline()));
        assert!(!empty.has("could not"), "the empty state hedged: {:?}", empty.text);

        let failed = SendPaneState::Failed {
            message: SendError::Offline.user_message().to_string(),
            ambiguous: false,
        };
        let (failed, _) = paint(&failed, None, size);
        assert!(failed.has(failed_headline()));
        assert!(
            !failed.has(empty_headline()),
            "a failed fetch told the user they have no Sends: {:?}",
            failed.text
        );
        assert!(failed.has(&SendError::Offline.user_message()));
        assert!(failed.has("Try again"), "a failure with no way to retry");
    }

    /// An ambiguous failure says so, on screen, in words.
    #[test]
    fn an_ambiguous_failure_paints_the_sentence_that_stops_it_reading_as_none() {
        let size = min_pane_size();
        let state = SendPaneState::Failed {
            message: SendError::TimedOut.user_message().to_string(),
            ambiguous: true,
        };
        let (painted, _) = paint(&state, None, size);
        assert!(painted.has(ambiguous_detail()), "painted: {:?}", painted.text);
        assert!(!painted.has(empty_headline()));

        let plain = SendPaneState::Failed {
            message: SendError::Offline.user_message().to_string(),
            ambiguous: false,
        };
        let (plain, _) = paint(&plain, None, size);
        assert!(
            !plain.has(ambiguous_detail()),
            "an unambiguous failure claimed it might have missed some"
        );
    }

    /// Loading is not empty, on screen as well as in the enum.
    #[test]
    fn a_pane_that_has_not_been_answered_yet_says_so() {
        let (painted, _) = paint(&SendPaneState::Loading, None, min_pane_size());
        assert!(painted.has(loading_label()));
        assert!(!painted.has(empty_headline()));
        assert!(!painted.has(failed_headline()));
    }

    #[test]
    fn the_notice_band_paints_the_message_it_is_handed() {
        let (painted, _) = paint(&rows(1), Some("something went wrong"), min_pane_size());
        assert!(painted.has("something went wrong"));
    }

    // ---- clicks ----------------------------------------------------------

    /// Presses the widget whose painted text is `label`, `nth` occurrence,
    /// and returns the action the pane reported.
    ///
    /// A press **and** a release is what egui counts as a click, and the
    /// frame that locates the control cannot be the frame that clicks it --
    /// both learned the hard way elsewhere in this window.
    fn click_nth(state: &SendPaneState, label: &str, nth: usize) -> SendUiAction {
        click_nth_with(state, SendDeleteView::default(), label, nth)
    }

    /// [`click_nth`], with the window's delete state as the pane would really
    /// be handed it -- so a confirmation can be armed and then answered.
    fn click_nth_with(
        state: &SendPaneState,
        delete: SendDeleteView<'_>,
        label: &str,
        nth: usize,
    ) -> SendUiAction {
        click_nth_picking(state, delete, first_row_id(state), label, nth)
    }

    /// [`click_nth_with`], with a NAMED row described in the detail pane --
    /// which is where every control this presses now lives. See
    /// [`first_row_id`].
    fn click_nth_picking(
        state: &SendPaneState,
        delete: SendDeleteView<'_>,
        picked: Option<String>,
        label: &str,
        nth: usize,
    ) -> SendUiAction {
        // The selection is held ACROSS the three frames, exactly as the
        // window holds it: a fixture that re-picked per frame would be
        // re-opening the detail pane under the pointer between the press and
        // the release.
        let mut selected = picked;
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let base = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(base(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(base(), |_ui| {});

        let output = warm_run(&ctx, base, |ui| {
            let _ = draw_send_pane(ui, state, None, delete, SendView::Mine(ALL_SENDS), &mut selected, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        let targets: Vec<egui::Rect> = painted.rects_clickable(label);
        assert!(
            targets.len() > nth,
            "only {} widgets labelled {label:?} were painted, so clicking the {nth}th would \
             click nothing",
            targets.len()
        );
        let pos = targets[nth].center();

        let press = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            ..base()
        };
        let mut action = SendUiAction::None;
        let _ = ctx.run_ui(press, |ui| {
            let _ = draw_send_pane(ui, state, None, delete, SendView::Mine(ALL_SENDS), &mut selected, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });
        let release = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
            ..base()
        };
        let _ = ctx.run_ui(release, |ui| {
            action = draw_send_pane(ui, state, None, delete, SendView::Mine(ALL_SENDS), &mut selected, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });
        action
    }

    /// **A failure is not printed twice.** The window turns a failed fetch
    /// into the inline notice AND `pane_state` turns the same `SendError`
    /// into `Failed { message }`, both from `SendError::user_message`. Handed
    /// both, the pane must show the sentence once.
    #[test]
    fn a_failure_that_is_also_the_notice_is_shown_once_and_not_twice() {
        let message = SendError::Offline.user_message().to_string();
        let state = SendPaneState::Failed { message: message.clone(), ambiguous: false };
        let (painted, _) = paint(&state, Some(message.as_str()), min_pane_size());
        assert!(
            painted.has(failed_headline()),
            "the failure was not drawn at all, so the count below would be vacuous"
        );
        assert_eq!(
            painted.count(message.as_str()),
            1,
            "{message:?} was painted {} times -- the notice band and the failure body are \
             printing the same sentence, which reads as two failures",
            painted.count(message.as_str())
        );
    }

    /// ...and the de-duplication is by **content**, not by "the pane is
    /// failed". A move or generate error arriving while the Sends fetch has
    /// failed is a different message and must still be shown.
    #[test]
    fn a_notice_that_is_not_the_failure_is_still_shown_beside_it() {
        let message = SendError::Offline.user_message().to_string();
        let state = SendPaneState::Failed { message: message.clone(), ambiguous: false };
        let other = "Could not move that item.";
        let (painted, _) = paint(&state, Some(other), min_pane_size());
        assert!(
            painted.has(other),
            "an unrelated notice was swallowed by the failure body"
        );
        assert_eq!(painted.count(message.as_str()), 1);
    }

    #[test]
    fn a_failure_can_be_retried_from_the_pane_itself() {
        let state = SendPaneState::Failed {
            message: SendError::Offline.user_message().to_string(),
            ambiguous: false,
        };
        assert_eq!(click_nth(&state, "Try again", 0), SendUiAction::Refresh);
    }

    #[test]
    fn clicking_the_notice_band_dismisses_it() {
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let base = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(base(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(base(), |_ui| {});
        let state = SendPaneState::Empty;
        let output = warm_run(&ctx, base, |ui| {
            let _ = draw_send_pane(ui, &state, Some("a message"), SendDeleteView::default(), SendView::Mine(ALL_SENDS), &mut None, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        let pos = painted.rect_of("a message").expect("the band was not painted").center();
        let press = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            ..base()
        };
        let _ = ctx.run_ui(press, |ui| {
            let _ = draw_send_pane(ui, &state, Some("a message"), SendDeleteView::default(), SendView::Mine(ALL_SENDS), &mut None, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });
        let release = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
            ..base()
        };
        let mut action = SendUiAction::None;
        let _ = ctx.run_ui(release, |ui| {
            action = draw_send_pane(ui, &state, Some("a message"), SendDeleteView::default(), SendView::Mine(ALL_SENDS), &mut None, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action();
        });
        assert_eq!(action, SendUiAction::DismissNotice);
    }

    // ---- the revoke affordance, step 4 -----------------------------------

    // ---- design 5b's Extend ------------------------------------------------

    /// **A Send that lasts forever is not offered Extend** -- the arithmetic
    /// leaves "never" where it is, so the press would report a week that
    /// never arrived -- and neither is one whose date this app cannot read.
    /// One with an expiry of its own is, whatever its deletion date says.
    #[test]
    fn only_a_send_with_an_end_this_app_can_read_is_offered_extend() {
        let send = |deletion: &str, expiration: &str| SendSummary {
            id: "id0".to_string(),
            name: "forever".to_string(),
            access_url: "https://send.bitwarden.com/#/0".to_string(),
            deletion_date: deletion.to_string(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: expiration.to_string(),
            has_password: false,
        };
        let never = crate::send::NEVER_DELETION_DATE;
        assert!(can_extend(&send("2026-08-17T00:00:00.000Z", "")));
        assert!(!can_extend(&send(never, "")), "a Send with no end was offered Extend");
        assert!(can_extend(&send(never, "2026-08-17T00:00:00.000Z")), "its expiry can move");
        assert!(!can_extend(&send("", "")), "an unreadable date was offered Extend");

        let forever = pane_state(Some(&Ok(vec![send(never, "")])), &FixedClock(NOW), &UTC);
        let (painted, _) = paint_with(&forever, None, min_pane_size(), SendDeleteView::default());
        assert_eq!(painted.count_exact(extend_label()), 0, "{:?}", painted.text);
        assert_eq!(painted.in_detail(revoke_label()), 1, "control: the modal is not up");
    }

    // ---- the records list's shape ----------------------------------------------

    /// A record as the vault holds one: a login with a username, so its row
    /// has two lines like a Send's, and its tile with no icon is its name's
    /// monogram.
    fn a_record(id: &str, name: &str) -> crate::vault_bridge::VaultItem {
        crate::vault_bridge::VaultItem {
            id: id.to_string(),
            name: name.to_string(),
            fields: Vec::new(),
            login: Some(crate::vault_bridge::LoginData {
                username: Some("dancefront".to_string()),
                password: None,
                totp: None,
                uris: Vec::new(),
                other: serde_json::Map::new(),
            }),
            card: None,
            identity: None,
            ssh_key: None,
            notes: None,
            item_type: Some(1),
            folder_id: None,
            favorite: false,
            other: serde_json::Map::new(),
        }
    }

    /// One live Send, made from `record` and filed as such, as the Sent
    /// list's single row.
    fn a_send_made_from(record: &crate::vault_bridge::VaultItem) -> SendPaneState {
        let send = SendSummary {
            id: "send-of-the-record".to_string(),
            name: record.name.clone(),
            access_url: "https://send.bitwarden.com/#/r".to_string(),
            deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        };
        let mut history = crate::sent_history::SentHistory::default();
        history.record(crate::sent_history::SentRecord {
            kind: crate::sent_history::SentKind::Send,
            sent_at_unix_millis: NOW,
            send_id: send.id.clone(),
            recipient: "dancefront".to_string(),
            item_id: record.id.clone(),
            name: record.name.clone(),
            fields: Vec::new(),
        });
        with_sent_facts(pane_state(Some(&Ok(vec![send])), &FixedClock(NOW), &UTC), &history)
    }

    /// A 2x2 texture, because what is asserted is that the record's picture
    /// is painted and where, never what is in it.
    fn a_texture(ctx: &egui::Context) -> egui::TextureHandle {
        ctx.load_texture(
            "the-records-icon",
            egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255u8; 16]),
            egui::TextureOptions::default(),
        )
    }

    /// The Sent screen, with the first row picked, drawn with `records` for
    /// its tiles.
    fn paint_sent_with(
        state: &SendPaneState,
        size: egui::Vec2,
        records: impl Fn(&egui::Context) -> (Vec<crate::vault_bridge::VaultItem>, Option<egui::TextureHandle>),
    ) -> Painted {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(input(), |_ui| {});
        let (items, texture) = records(&ctx);
        let icons: std::collections::HashMap<String, egui::TextureHandle> = texture
            .into_iter()
            .flat_map(|t| items.iter().map(move |item| (item.id.clone(), t.clone())))
            .collect();
        let mut selected = first_row_id(state);
        let output = warm_run(&ctx, input, |ui| {
            let _ = draw_send_pane(
                ui,
                state,
                None,
                SendDeleteView::default(),
                SendView::Mine(ALL_SENDS),
                &mut selected,
                RecordTiles { items: &items, icons: Some(&icons) },
                &mut crate::vault_window::share_ui::PeopleRows::none(),
            )
            .into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        painted
    }

    /// The two steps do not share a word, so the second click is a decision
    /// rather than muscle memory.
    #[test]
    fn the_two_steps_are_not_labelled_the_same_thing() {
        assert_ne!(revoke_label(), confirm_label());
        assert_ne!(cancel_label(), confirm_label());
        assert!(
            confirm_label().len() > revoke_label().len(),
            "the destructive label says no more than the harmless one does"
        );
    }

    // ---- design 5b's detail pane, and the half of 5c that is derivable ----

    /// A Send with every fact the detail pane can show: a password, a view
    /// cap partly spent, an expiry of its own, and a deletion date after it.
    fn a_fully_described_send() -> SendSummary {
        SendSummary {
            id: "id-detail".to_string(),
            name: "SAP Production".to_string(),
            access_url: "https://send.bitwarden.com/#/g7HqK2".to_string(),
            // 2026-08-17 and 2026-08-20: the link stops answering three days
            // before the record goes, which is the gap `send_state` reads
            // both dates for and the reason the pane prints both.
            expiration_date: "2026-08-17T00:00:00.000Z".to_string(),
            deletion_date: "2026-08-20T00:00:00.000Z".to_string(),
            is_file: false,
            max_access_count: Some(10),
            access_count: 3,
            disabled: false,
            has_password: true,
        }
    }

    fn detail_of(send: SendSummary) -> (Painted, SendUiAction) {
        let id = send.id.clone();
        let state = pane_state(Some(&Ok(vec![send])), &FixedClock(NOW), &UTC);
        paint_picking(&state, None, TALL_WINDOW, SendDeleteView::default(), Some(id))
    }

    /// A window as wide as the app's minimum and tall enough for the whole
    /// modal, for the assertions about what the modal SAYS rather than where
    /// it scrolls.
    const TALL_WINDOW: egui::Vec2 = egui::vec2(688.0, 1300.0);

    // ---- design 5b's SHARING sub-filters, on the pane ----

    /// Four Sends, one in each state, so a scope test can see what it cut.
    fn one_of_each_state() -> SendPaneState {
        use crate::send::SendState;
        let base = SendSummary {
            id: String::new(),
            name: String::new(),
            access_url: "https://send.bitwarden.com/#/x".to_string(),
            deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        };
        let sends: Vec<SendSummary> = [
            SendState::Waiting,
            SendState::Used,
            SendState::Expired,
            SendState::Revoked,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, state)| {
            let send = match state {
                SendState::Waiting => base.clone(),
                SendState::Opened => SendSummary { access_count: 2, ..base.clone() },
                SendState::Used => SendSummary {
                    max_access_count: Some(1),
                    access_count: 1,
                    ..base.clone()
                },
                SendState::Expired => SendSummary {
                    deletion_date: "2026-08-01T00:00:00.000Z".to_string(),
                    ..base.clone()
                },
                SendState::Revoked => SendSummary { disabled: true, ..base.clone() },
            };
            let send = SendSummary {
                id: format!("id-{i}"),
                name: format!("send-{}", state_label(state).to_lowercase()),
                ..send
            };
            assert_eq!(
                crate::send::send_state(&send, &FixedClock(NOW)),
                state,
                "control: the fixture for {state:?} does not derive to {state:?}"
            );
            send
        })
        .collect();
        pane_state(Some(&Ok(sends)), &FixedClock(NOW), &UTC)
    }

    /// [`paint_picking`] on a named SHARING sub-filter.
    fn paint_scope(
        state: &SendPaneState,
        scope: crate::vault_window::sidebar::SendScope,
    ) -> Painted {
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(input(), |_ui| {});
        let mut selected = None;
        let output = warm_run(&ctx, input, |ui| {
            draw_send_pane(
                ui,
                state,
                None,
                SendDeleteView::default(),
                SendView::Mine(scope),
                &mut selected,
                RecordTiles::default(),
                &mut crate::vault_window::share_ui::PeopleRows::none(),
            )
            .into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        painted
    }

    /// **An empty sub-row does NOT say "you have no Sends".**
    ///
    /// Three claims this screen has always had to keep apart, and this is the
    /// third: "you have none" is about the account, "we could not check" is
    /// about this app, and "none of yours is used" is about the filter the
    /// user themselves just chose. Telling somebody who clicked `Used` that
    /// they have published nothing is false in the direction that matters.
    #[test]
    fn an_empty_sub_filter_says_which_filter_is_empty_and_not_that_the_account_is() {
        use crate::vault_window::sidebar::SendScope;
        // One Send, waiting. `Used` and `Ended` are therefore empty cuts of a
        // non-empty account.
        let state = one_row(crate::send::SendState::Waiting);
        for scope in [SendScope::Used, SendScope::Ended] {
            let painted = paint_scope(&state, scope);
            assert!(
                painted.has(&scope_empty_headline(scope)),
                "the {scope:?} row is empty and does not say so in its own words: {:?}",
                painted.text
            );
            assert!(
                !painted.has(empty_headline()),
                "an empty {scope:?} row told the user their ACCOUNT has no Sends, which is \
                 false: {:?}",
                painted.text
            );
            assert!(
                painted.has(scope_empty_detail()),
                "the empty row does not say where the rest of the Sends are: {:?}",
                painted.text
            );
        }
        // The control: the same account, unfiltered, has a Send.
        let all = paint_scope(&state, SendScope::All);
        assert!(!all.has(empty_headline()), "control: the fixture account really is empty");
        assert_eq!(all.in_list("SAP Production"), 1);
    }

    // ---- design 5b's `Shared with me` ----

    fn a_received_record(at: i64, name: &str, item: &str) -> crate::receive_history::ReceivedRecord {
        crate::receive_history::ReceivedRecord {
            received_at_unix_millis: at,
            name: name.to_string(),
            item_id: item.to_string(),
        }
    }

    fn vault_item(id: &str) -> crate::vault_bridge::VaultItem {
        crate::vault_bridge::VaultItem {
            id: id.to_string(),
            name: id.to_string(),
            fields: vec![],
            login: None,
            card: None,
            identity: None,
            ssh_key: None,
            notes: None,
            item_type: Some(1),
            folder_id: None,
            favorite: false,
            other: serde_json::Map::new(),
        }
    }

    /// **A received row knows whether the item it made is still there**, and
    /// a record whose item id never existed is reported as gone rather than
    /// guessed at.
    ///
    /// The history outlives the item, so this is ordinary rather than
    /// exceptional -- and a row that silently points at nothing is the
    /// failure this screen has to avoid.
    #[test]
    fn a_received_row_says_whether_its_item_survived() {
        let history = crate::receive_history::ReceiveHistory {
            entries: vec![
                a_received_record(NOW - 3_600_000, "SAP Production", "item-here"),
                a_received_record(NOW - 7_200_000, "Office WiFi", "item-gone"),
                // A record from a version that did not store an id, or a
                // hand-edited file. Still a row, still selectable, and
                // reported as gone: this app cannot find the item, and
                // "still in your vault" about an item it cannot name would
                // be a guess in the reassuring direction.
                a_received_record(NOW - 10_800_000, "Legacy", ""),
            ],
        };
        let items = vec![vault_item("item-here")];
        let built = received_rows(&history, &items, &FixedClock(NOW), &UTC);
        assert_eq!(built.len(), 3);
        assert!(built[0].still_in_vault, "the item that IS in the vault is reported as gone");
        assert!(!built[1].still_in_vault, "an item that is not in the vault is reported present");
        assert!(!built[2].still_in_vault, "a record with no item id claimed the item survives");
        // Newest first, and every row has a key to be picked by.
        assert_eq!(built[0].name, "SAP Production");
        for row in &built {
            assert!(!row.key.is_empty(), "a row has no key, so it cannot be picked: {row:?}");
        }
        assert_ne!(built[2].key, built[1].key, "two rows share one key");
        // The times are the user's own day, and "1 hour ago" rather than a
        // raw instant alone.
        assert!(
            built[0].when.contains("ago"),
            "a received row does not say how long ago it arrived: {:?}",
            built[0].when
        );
    }

    /// The `Shared with me` screen, drawn.
    fn paint_received(rows: &[ReceivedRow], picked: Option<String>) -> Painted {
        paint_received_with(rows, &[], picked)
    }

    /// [`paint_received`] with records people share with this account
    /// (mock 6d's FROM PEOPLE).
    fn paint_received_with(
        rows: &[ReceivedRow],
        from_people: &[crate::vault_window::share_ui::ReceivedShareRow],
        picked: Option<String>,
    ) -> Painted {
        let mut people =
            crate::vault_window::share_ui::PeopleRows { received: from_people, ..crate::vault_window::share_ui::PeopleRows::none() };
        paint_received_people(rows, &mut people, picked).0
    }

    /// [`paint_received`] with every sharing input the screen takes -- 6d's
    /// invitations and waiting sharers too -- and the selection it ended on.
    fn paint_received_people(
        rows: &[ReceivedRow],
        people: &mut crate::vault_window::share_ui::PeopleRows<'_>,
        picked: Option<String>,
    ) -> (Painted, Option<String>) {
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(input(), |_ui| {});
        let mut selected = picked;
        let state = SendPaneState::Loading;
        let output = warm_run(&ctx, input, |ui| {
            draw_send_pane(
                ui,
                // **`Loading`, deliberately.** The received screen asks no
                // question of the server, so the Sends fetch is untouched
                // while it is up -- and nothing it draws may come from that
                // state. A pane that leaked `Loading` onto this screen would
                // paint the spinner, which is asserted against below.
                &state,
                None,
                SendDeleteView::default(),
                SendView::Received(rows),
                &mut selected,
                RecordTiles::default(),
                people,
            )
            .into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        (painted, selected)
    }

    /// **An empty `Shared with me` is a claim, and it is a true one.**
    ///
    /// Unlike the Sends list there is no fetch behind this screen, so there
    /// is no "we could not check" to be confused with "there is nothing" --
    /// `ReceiveHistory::load` folds every failure into an empty history, for
    /// the reasons argued there. So the empty state says so outright.
    #[test]
    fn an_empty_shared_with_me_says_nothing_has_arrived() {
        let painted = paint_received(&[], None);
        assert!(painted.has(received_empty_headline()), "{:?}", painted.text);
        assert!(painted.has(received_empty_detail()), "{:?}", painted.text);
        assert!(
            !painted.has(empty_headline()),
            "the received screen borrowed the Sends list's own empty sentence, which is a \
             claim about a different thing: {:?}",
            painted.text
        );
    }

    /// **The activity sentence says what happened and what is left, and never
    /// invents a time.**
    ///
    /// Pure, so every state is checked rather than the one a fixture happens
    /// to build. The forbidden half is asserted too: 5c's timeline wants
    /// clock times and places, and none of them is derivable, so none of them
    /// may appear.
    #[test]
    fn the_activity_sentence_answers_whether_it_was_used_and_invents_no_when() {
        use crate::send::SendState;
        let base = a_fully_described_send();
        let cases = [
            (SendSummary { access_count: 0, max_access_count: None, ..base.clone() }, SendState::Waiting, "Nobody has opened this link"),
            (SendSummary { access_count: 1, max_access_count: None, ..base.clone() }, SendState::Opened, "Opened once"),
            (SendSummary { access_count: 3, max_access_count: Some(10), ..base.clone() }, SendState::Opened, "7 views left"),
            (SendSummary { access_count: 1, max_access_count: Some(1), ..base.clone() }, SendState::Used, "spent"),
            (SendSummary { disabled: true, ..base.clone() }, SendState::Revoked, "switched off"),
            (
                SendSummary {
                    deletion_date: "2026-08-01T00:00:00.000Z".to_string(),
                    expiration_date: String::new(),
                    max_access_count: None,
                    ..base.clone()
                },
                SendState::Expired,
                "ran out of time",
            ),
        ];
        for (send, state, needle) in cases {
            assert_eq!(
                crate::send::send_state(&send, &FixedClock(NOW)),
                state,
                "control: the fixture for {state:?} does not derive to {state:?}"
            );
            let sentence = activity_sentence(&send, &FixedClock(NOW));
            assert!(
                sentence.contains(needle),
                "the {state:?} sentence does not contain {needle:?}: {sentence:?}"
            );
            // Nothing 5c wanted and this client cannot know.
            for forbidden in ["15:0", "minutes after", "Edge", "Berlin", "84."] {
                assert!(
                    !sentence.contains(forbidden),
                    "the {state:?} sentence claims {forbidden:?}, which no Bitwarden Send \
                     records: {sentence:?}"
                );
            }
        }
        // A server that reports more opens than the cap must not print four
        // billion views left.
        let over = SendSummary { access_count: 5, max_access_count: Some(10), ..a_fully_described_send() };
        assert!(activity_sentence(&over, &FixedClock(NOW)).contains("5 views left"));
    }

    /// **A stored instant round-trips into the one date sentence this screen
    /// has**, so the received rows and the Send rows word a date the same
    /// way. See `iso_from_millis`, which exists so there is not a second
    /// formatter.
    #[test]
    fn a_stored_instant_is_worded_by_the_same_reader_as_a_wire_date() {
        // 2026-08-10T00:00:00Z is `NOW`, so an instant one day earlier is
        // "1 day ago" and the day itself is the ninth.
        let a_day_ago = NOW - crate::local_time::MILLIS_PER_DAY;
        let round_tripped = iso_from_millis(a_day_ago);
        assert_eq!(
            parse_iso_utc_millis(&round_tripped),
            Some(a_day_ago),
            "the instant did not survive the trip through the wire shape: {round_tripped:?}"
        );
        let words = date_words(&round_tripped, &FixedClock(NOW), &UTC, "absent");
        assert!(words.contains("9 Aug 2026"), "{words:?}");
        assert!(words.contains("1 day ago"), "{words:?}");

        // Hours below a day, which is what 5b prints on both sides of its own
        // list ("expires in 3 h"): a link with four hours left described as
        // "in 0 days" is the arithmetic slip that makes a countdown useless
        // exactly when it matters.
        let in_four_hours = NOW + 4 * crate::local_time::MILLIS_PER_HOUR;
        let soon = date_words(&iso_from_millis(in_four_hours), &FixedClock(NOW), &UTC, "absent");
        assert!(soon.contains("in 4 hours"), "{soon:?}");
        assert!(!soon.contains("0 days"), "{soon:?}");

        // An unreadable date is the caller's own word, never a guess.
        assert_eq!(date_words("not a date", &FixedClock(NOW), &UTC, "absent"), "absent");
    }

    // -----------------------------------------------------------------
    // The pass that put this screen beside design 5b
    // -----------------------------------------------------------------
    //
    // Every assertion below is run at BOTH pane widths, which is this
    // screen's standing rule and is more than a formality here: three of
    // these four properties are about a layout that deliberately differs
    // between the two, and a test at one size would pin half of it.

    /// The vault window's centre pane at the SHIPPED window size -- 1240 wide
    /// less the rail -- which is the comfortable end of the range
    /// [`min_pane_size`] is the floor of.
    ///
    /// Named beside its twin because almost nothing on this screen is
    /// interesting at one width alone: what a reviewer is looking for is the
    /// difference, and what a test is looking for is that BOTH ends behave.
    fn roomy_pane_size() -> egui::Vec2 {
        egui::vec2(1240.0 - crate::vault_window::SIDEBAR_WIDTH, 740.0)
    }

    /// **Design 5b's `opacity: 0.72`: a Send whose link is over steps back,
    /// and a live one does not.**
    ///
    /// Read off the PILL's own fill rather than off the words, because that
    /// is the one cell of the row whose colour a test can see -- and because
    /// it is the cell where a half-applied fade would be most obvious: a
    /// receded row with a full-strength pill is a row whose loudest element
    /// is its least important one.
    #[test]
    fn an_ended_row_is_drawn_back_and_a_live_one_is_not() {
        use crate::send::{SendState, SendSummary};
        let sends = vec![
            SendSummary {
                id: "id-live".to_string(),
                name: "Office WiFi".to_string(),
                access_url: "https://send.bitwarden.com/#/a".to_string(),
                deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
                is_file: false,
                max_access_count: None,
                access_count: 0,
                disabled: false,
                expiration_date: String::new(),
                has_password: false,
            },
            SendSummary {
                id: "id-ended".to_string(),
                name: "Atlas Studio".to_string(),
                access_url: "https://send.bitwarden.com/#/b".to_string(),
                deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
                is_file: false,
                max_access_count: None,
                access_count: 0,
                // Revoked, and NOT the picked row: a selection restores a
                // receded row to full strength, so a fixture that picked this
                // one would be measuring the exception.
                disabled: true,
                expiration_date: String::new(),
                has_password: false,
            },
        ];
        // **The control is inside the fixture**, as `one_row`'s is: a test
        // below that finds no faded pill should be telling you the pane did
        // not fade one, never that the fixture was never revoked.
        assert_eq!(
            sends.iter().map(|s| crate::send::send_state(s, &FixedClock(NOW))).collect::<Vec<_>>(),
            vec![SendState::Waiting, SendState::Revoked],
            "control: the two fixtures do not derive to a live row and an ended one"
        );
        let state = pane_state(Some(&Ok(sends)), &FixedClock(NOW), &UTC);
        for size in [roomy_pane_size(), min_pane_size()] {
            let (painted, _) = paint(&state, None, size);
            let live = painted.control_under(waiting_label()).1;
            let ended = painted.control_under(revoked_label()).1;
            assert_eq!(
                live.a(),
                255,
                "at a {}pt pane the LIVE row's pill is faded, so nothing in the column comes \
                 forward",
                size.x
            );
            assert!(
                ended.a() < 255,
                "at a {}pt pane the ended row's pill is drawn at full strength, so a revoked \
                 link has exactly the weight of one somebody is about to open: alpha {}",
                size.x,
                ended.a()
            );
        }
    }

    // ---- person shares in the Sent list (design 6c) -------------------------------

    use crate::rest::sharing::PersonState;
    use crate::vault_window::share_ui::{self, PeopleAsk, PeopleRows, ShareRow};

    /// `record`'s share with `email`, as `share_ui::share_rows` would list it.
    fn a_share_of(record: &crate::vault_bridge::VaultItem, email: &str, state: PersonState) -> ShareRow {
        ShareRow {
            key: share_ui::share_key(&record.id, email),
            item_id: record.id.clone(),
            name: record.name.clone(),
            email: email.to_string(),
            state,
            subtitle: format!("to {email} \u{b7} Shared"),
            since: Some("14 Sep".to_string()),
        }
    }

    /// The Sent screen with `people` handed to it and `selected` picked, drawn
    /// with `records` for its tiles, over a warm frame and a plain one before
    /// the frame that carries `events` -- a press is hit-tested against the
    /// widgets of the frame before it. `people.asked` is what that last frame
    /// asked.
    fn paint_sharing(
        state: &SendPaneState,
        people: &mut PeopleRows<'_>,
        selected: &mut Option<String>,
        records: &[crate::vault_bridge::VaultItem],
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (Painted, SendUiAction) {
        let ctx = egui::Context::default();
        let input = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input(Vec::new()), |_ui| {});
        theme::apply(&ctx);
        let tiles = RecordTiles { items: records, icons: None };
        let _ = warm_run(&ctx, || input(Vec::new()), |ui| {
            let _ = draw_send_pane(ui, state, None, SendDeleteView::default(), SendView::Mine(ALL_SENDS), selected, tiles, people)
                .into_action();
        });
        people.asked = None;
        let mut action = SendUiAction::None;
        let output = ctx.run_ui(input(events), |ui| {
            action = draw_send_pane(ui, state, None, SendDeleteView::default(), SendView::Mine(ALL_SENDS), selected, tiles, people)
                .into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        (painted, action)
    }

    fn press_at(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() },
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() },
        ]
    }


    // ====================================================================
    // The Shared page (spec A 4) and the Send detail modal (spec B 7)
    //
    // The page is a grid of cards; a card opens a modal. `in_list` counts
    // what the PAGE painted and `in_detail` what the MODAL painted (see
    // `Painted`), so the old column vocabulary still reads true: a picked
    // Send's words are in "the detail".
    // ====================================================================

    /// The card (a white 18-radius rect) a name sits on, on the page.
    fn card_of(painted: &Painted, name: &str) -> egui::Rect {
        let text = painted
            .rects_of_exact(name)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("{name:?} was not painted: {:?}", painted.text));
        painted
            .fills
            .iter()
            .filter(|(r, fill)| *fill == crate::kit::tokens::Palette::LIGHT.card && r.width() > 200.0 && r.contains_rect(text))
            .map(|(r, _)| *r)
            .min_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
            .unwrap_or_else(|| panic!("{name:?} is on no card"))
    }

    /// [`click_nth_picking`], also answering the selection the click left.
    fn click_picking_sel(
        state: &SendPaneState,
        delete: SendDeleteView<'_>,
        picked: Option<String>,
        label: &str,
        nth: usize,
    ) -> (SendUiAction, Option<String>) {
        let mut selected = picked;
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let base = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run_ui(base(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(base(), |_ui| {});
        let draw = |ui: &mut egui::Ui, selected: &mut Option<String>| {
            draw_send_pane(ui, state, None, delete, SendView::Mine(ALL_SENDS), selected, RecordTiles::default(), &mut crate::vault_window::share_ui::PeopleRows::none()).into_action()
        };
        let output = warm_run(&ctx, base, |ui| {
            let _ = draw(ui, &mut selected);
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        let targets = painted.rects_clickable(label);
        assert!(targets.len() > nth, "only {} widgets labelled {label:?} were painted: {:?}", targets.len(), painted.text);
        let pos = targets[nth].center();
        let events = press_at(pos);
        let mut action = SendUiAction::None;
        let _ = ctx.run_ui(egui::RawInput { events: events[..2].to_vec(), ..base() }, |ui| {
            let _ = draw(ui, &mut selected);
        });
        let _ = ctx.run_ui(egui::RawInput { events: events[2..].to_vec(), ..base() }, |ui| {
            action = draw(ui, &mut selected);
        });
        (action, selected)
    }

    #[test]
    fn each_state_paints_its_own_pill_on_its_card_and_on_its_modal() {
        use crate::send::SendState;
        for state in [SendState::Waiting, SendState::Used, SendState::Expired, SendState::Revoked] {
            let word = state_label(state);
            let tone = state_tone(&crate::kit::tokens::Palette::LIGHT, state);
            let (painted, _) = paint(&one_row(state), None, min_pane_size());
            assert_eq!(painted.in_list(word), 1, "{state:?}: the card's pill: {:?}", painted.text);
            assert_eq!(painted.in_detail(word), 1, "{state:?}: the modal header's pill: {:?}", painted.text);
            let (rect, fill) = painted.control_under(word);
            assert_eq!(fill.a(), tone.fill.a().min(fill.a()), "control: {fill:?}");
            let word_rect = painted.rects_of_exact(word)[0];
            // Spec A 4: 13 bold, padding `5 11`, fully round.
            assert!(
                (rect.width() - word_rect.width() - 22.0).abs() < 4.0,
                "the {state:?} pill is {} wide around a {} word: not the design's 11 either side",
                rect.width(),
                word_rect.width()
            );
            assert!((24.0..=28.0).contains(&rect.height()), "the {state:?} pill is {} tall", rect.height());
        }
        // Opened is its own state and its own colours (a live link, seen).
        let painted = paint(&one_row(SendState::Opened), None, min_pane_size()).0;
        assert_eq!(painted.in_list(opened_label()), 1, "{:?}", painted.text);
        assert_eq!(painted.in_list(waiting_label()), 0, "an opened link still says Waiting");
        assert_ne!(
            state_tone(&crate::kit::tokens::Palette::LIGHT, SendState::Opened).fill,
            state_tone(&crate::kit::tokens::Palette::LIGHT, SendState::Waiting).fill
        );
    }

    #[test]
    fn a_cards_pill_sits_inside_its_card_and_clear_of_its_name() {
        let state = one_row(crate::send::SendState::Waiting);
        let (painted, _) = paint(&state, None, min_pane_size());
        let card = card_of(&painted, "SAP Production");
        let (pill, _) = painted.control_under(waiting_label());
        let name = painted.rects_of_exact("SAP Production")[0];
        assert!(card.contains_rect(pill), "the pill leaves its card: {pill:?} in {card:?}");
        assert!(pill.left() >= name.right(), "the name ends at {} and the pill starts at {}", name.right(), pill.left());
        assert!(
            card.right() - pill.right() >= 20.0,
            "the pill is {}pt from the card's edge: it shares the line with the chevron, 20pt in",
            card.right() - pill.right()
        );
    }

    #[test]
    fn the_page_lists_every_send_as_a_card_and_says_which_are_files() {
        let state = rows(6);
        let (painted, _) = paint_picking(&state, None, min_pane_size(), SendDeleteView::default(), None);
        for i in 0..6 {
            assert_eq!(painted.in_list(&format!("send-number-{i}")), 1, "card {i}: {:?}", painted.text);
        }
        assert_eq!(painted.count("File Send"), 3, "the file Sends say so on their card: {:?}", painted.text);
        // Two to a row at this width, and the cards of one row share a top.
        let a = card_of(&painted, "send-number-0");
        let b = card_of(&painted, "send-number-1");
        let c = card_of(&painted, "send-number-2");
        assert!((a.top() - b.top()).abs() < 0.5 && b.left() > a.right(), "{a:?} {b:?}");
        assert!(c.top() > a.bottom(), "the third card starts a new row: {a:?} {c:?}");
        assert!((b.left() - a.right() - 16.0).abs() < 0.5, "the grid's gap is 16: {a:?} {b:?}");
        assert!(painted.has(shared_page::title()), "the page's title");
        assert!(painted.has(shared_page::sub()), "the page's sub-line");
    }

    #[test]
    fn a_live_card_offers_copy_link_and_revoke_and_an_ended_one_offers_neither() {
        let live = paint_picking(&one_row(crate::send::SendState::Waiting), None, min_pane_size(), SendDeleteView::default(), None).0;
        assert_eq!(live.count_exact(copy_link_label()), 1, "{:?}", live.text);
        assert_eq!(live.count_exact(revoke_label()), 1, "{:?}", live.text);
        for state in [crate::send::SendState::Used, crate::send::SendState::Expired, crate::send::SendState::Revoked] {
            let ended = paint_picking(&one_row(state), None, min_pane_size(), SendDeleteView::default(), None).0;
            assert_eq!(ended.count_exact(copy_link_label()), 0, "{state:?} offers Copy link on its card");
            assert_eq!(ended.count_exact(revoke_label()), 0, "{state:?} offers Revoke on its card");
        }
    }

    #[test]
    fn a_cards_copy_link_reports_the_url_of_its_own_send() {
        let state = rows(6);
        let SendPaneState::Rows(model) = &state else { panic!("not rows") };
        for index in [0usize, 1] {
            let (action, selected) =
                click_picking_sel(&state, SendDeleteView::default(), None, copy_link_label(), index);
            assert_eq!(action, SendUiAction::CopyLink(model[index].access_url.clone()), "card {index}");
            assert_eq!(selected, None, "Copy link does not also open the modal");
        }
    }

    #[test]
    fn a_cards_revoke_asks_about_that_send_and_opens_its_modal_for_the_answer() {
        let state = rows(4);
        for index in [0usize, 1] {
            let (action, selected) = click_picking_sel(&state, SendDeleteView::default(), None, revoke_label(), index);
            assert_eq!(action, SendUiAction::AskDelete(format!("id{index}")));
            assert_eq!(selected, Some(format!("id{index}")), "the question is asked in the modal");
        }
    }

    #[test]
    fn pressing_a_card_opens_the_modal_of_that_send() {
        let state = rows(4);
        let (action, selected) = click_picking_sel(&state, SendDeleteView::default(), None, "send-number-2", 0);
        assert_eq!(action, SendUiAction::None);
        assert_eq!(selected.as_deref(), Some("id2"));
        let (painted, _) = paint_picking(&state, None, min_pane_size(), SendDeleteView::default(), selected);
        assert_eq!(painted.in_detail("send-number-2"), 1, "the modal names the Send: {:?}", painted.text);
        assert_eq!(painted.in_detail("send-number-0"), 0);
    }

    #[test]
    fn a_card_whose_url_is_empty_copies_nothing() {
        let state = SendPaneState::Rows(vec![SendRow {
            sent: None,
            id: "id-no-url".into(),
            name: "no url".into(),
            expiry: "Expires in 7 days".into(),
            is_file: false,
            access_url: String::new(),
            state: crate::send::SendState::Waiting,
            access_count: 0,
            max_access_count: None,
            has_password: false,
            activity: "Nobody has opened this link. The link works, as often as they like.".to_string(),
            expires: no_expiry_of_its_own().to_string(),
            deletes: "17 Aug 2026, 00:00 \u{00b7} in 7 days".to_string(),
            extendable: true,
        }]);
        assert_eq!(
            click_picking_sel(&state, SendDeleteView::default(), None, copy_link_label(), 0).0,
            SendUiAction::None,
            "a Send with no link put an empty string on the clipboard"
        );
        let (painted, _) = paint(&state, None, min_pane_size());
        assert!(painted.has(address_missing()), "the missing link is not said: {:?}", painted.text);
        assert_eq!(painted.in_detail(copy_link_label()), 1, "control: the modal was not drawn");
    }

    #[test]
    fn a_send_with_no_id_asks_to_revoke_nothing() {
        let state = SendPaneState::Rows(vec![SendRow {
            sent: None,
            id: String::new(),
            name: "no id".into(),
            expiry: "Expires in 7 days".into(),
            is_file: false,
            access_url: "https://send.bitwarden.com/#/x".into(),
            state: crate::send::SendState::Waiting,
            access_count: 0,
            max_access_count: None,
            has_password: false,
            activity: "Nobody has opened this link. The link works, as often as they like.".to_string(),
            expires: no_expiry_of_its_own().to_string(),
            deletes: "17 Aug 2026, 00:00 \u{00b7} in 7 days".to_string(),
            extendable: true,
        }]);
        let (painted, _) = paint_picking(&state, None, min_pane_size(), SendDeleteView::default(), None);
        assert_eq!(painted.count_exact(revoke_label()), 0, "a card with no id offered Revoke: {:?}", painted.text);
        assert_eq!(painted.count_exact(copy_link_label()), 0, "a card with no id offered actions");
    }

    #[test]
    fn the_modal_copies_the_link_of_the_send_it_is_showing() {
        let state = rows(6);
        let SendPaneState::Rows(model) = &state else { panic!("not rows") };
        for index in [0usize, 3, 5] {
            let expected = model[index].access_url.clone();
            assert_eq!(
                click_nth_picking(&state, SendDeleteView::default(), Some(model[index].id.clone()), copy_link_label(), 0),
                SendUiAction::CopyLink(expected.clone()),
                "Copy link did not report {expected} while row {index} was picked"
            );
        }
    }

    #[test]
    fn a_picked_send_can_be_revoked_and_the_first_click_only_asks() {
        let state = rows(6);
        let (painted, _) = paint_with(&state, None, min_pane_size(), SendDeleteView::default());
        assert_eq!(painted.in_detail(revoke_label()), 1, "the picked Send's modal has no Revoke: {:?}", painted.text);
        assert!(!painted.has(confirm_label()), "the destructive button is painted before anything was asked");
        for nth in [0usize, 5] {
            let action =
                click_nth_picking(&state, SendDeleteView::default(), Some(format!("id{nth}")), revoke_label(), 0);
            assert_eq!(action, SendUiAction::AskDelete(format!("id{nth}")), "row {nth}");
        }
    }

    #[test]
    fn only_the_send_asked_about_shows_the_confirmation() {
        let state = rows(4);
        let armed = SendDeleteView { confirming: Some("id2"), in_flight: None, extending: false };
        let (painted, _) = paint_picking(&state, None, min_pane_size(), armed, Some("id2".to_string()));
        assert_eq!(painted.count_exact(confirm_label()), 1, "{:?}", painted.text);
        assert_eq!(painted.count_exact(cancel_label()), 1, "the way out of the confirmation is not painted once");
        assert_eq!(painted.in_detail(revoke_label()), 0, "the armed Send kept its Revoke beside the question");
        assert!(painted.has(confirm_prompt()), "the question is not asked: {:?}", painted.text);

        let (other, _) = paint_picking(&state, None, min_pane_size(), armed, Some("id0".to_string()));
        assert_eq!(other.count_exact(confirm_label()) + other.count_exact(cancel_label()), 0, "id2's question is over id0");
        assert_eq!(other.in_detail(revoke_label()), 1, "the Send that is NOT being asked about lost its Revoke");
        assert!(!other.has(confirm_prompt()), "the question followed the selection");

        assert_eq!(
            click_nth_picking(&state, armed, Some("id2".to_string()), confirm_label(), 0),
            SendUiAction::ConfirmDelete { id: "id2".to_string(), name: "send-number-2".to_string() },
            "the confirmation answered for a Send other than the one it was asked about"
        );
    }

    #[test]
    fn a_send_being_revoked_says_so_on_its_card_and_its_modal_and_has_no_buttons() {
        let state = rows(3);
        let busy = SendDeleteView { confirming: None, in_flight: Some("id0"), extending: false };
        let (painted, _) = paint_with(&state, None, min_pane_size(), busy);
        assert_eq!(painted.in_detail(deleting_label()), 1, "the modal does not say anything is happening: {:?}", painted.text);
        assert_eq!(painted.in_list(deleting_label()), 1, "the card of the Send being revoked does not say so: {:?}", painted.text);
        for label in [revoke_label(), open_record_label(), confirm_label(), extend_label()] {
            assert_eq!(painted.in_detail(label), 0, "{label:?} is offered on a Send already being revoked");
        }
        let card = card_of(&painted, "send-number-0");
        assert!(
            !painted.rects_of_exact(revoke_label()).iter().any(|r| card.contains_rect(*r)),
            "the busy card kept its Revoke"
        );
        assert_eq!(painted.in_list("Expires in"), 0, "the card printed its expiry BESIDE the progress word");
    }

    #[test]
    fn extend_reports_the_send_it_was_pressed_on_in_one_step() {
        let state = rows(3);
        let (painted, _) = paint_with(&state, None, min_pane_size(), SendDeleteView::default());
        assert_eq!(painted.in_detail(extend_label()), 1, "no Extend on the modal: {:?}", painted.text);
        assert_eq!(painted.in_list(extend_label()), 0, "Extend leaked onto the cards");
        assert_eq!(
            click_nth_with(&state, SendDeleteView::default(), extend_label(), 0),
            SendUiAction::Extend { id: "id0".to_string(), name: "send-number-0".to_string() }
        );
    }

    #[test]
    fn extend_steps_back_for_the_question_and_a_busy_send_says_extending() {
        let state = rows(3);
        let armed = SendDeleteView { confirming: Some("id0"), in_flight: None, extending: false };
        let (asking, _) = paint_with(&state, None, min_pane_size(), armed);
        assert_eq!(asking.in_detail(extend_label()), 0, "Extend beside a question about destroying");
        assert_eq!(asking.count_exact(cancel_label()), 1, "control: the question is not up");

        let busy = SendDeleteView { confirming: None, in_flight: Some("id0"), extending: true };
        let (painted, _) = paint_with(&state, None, min_pane_size(), busy);
        assert_eq!(painted.in_detail(extending_label()), 1, "{:?}", painted.text);
        assert_eq!(painted.in_list(extending_label()), 1, "{:?}", painted.text);
        assert_eq!(painted.count_exact(deleting_label()), 0, "an Extend is described as a revoke");
        for label in [extend_label(), revoke_label(), open_record_label()] {
            assert_eq!(painted.in_detail(label), 0, "{label:?} is offered while the Extend runs");
        }
    }

    #[test]
    fn the_modal_says_what_the_link_is_and_what_has_happened_to_it() {
        let (painted, _) = detail_of(a_fully_described_send());
        for (label, times) in [(address_row(), 1), (opens_with_row(), 1), (views_row(), 1), (expires_row(), 1), (deleted_row(), 1), ("Opens", 1), ("Link", 1), ("Includes", 1), ("Activity", 1)] {
            assert_eq!(painted.in_detail(label), times, "the modal does not draw {label:?} {times} time(s): {:?}", painted.text);
        }
        assert!(painted.has("https://send.bitwarden.com/#/g7HqK2"), "the link: {:?}", painted.text);
        assert_eq!(painted.count_exact(password_segment()), 1, "a password Send does not say so: {:?}", painted.text);
        assert!(painted.has("3 of 10"), "the count against its cap: {:?}", painted.text);
        let expires = painted.text.iter().find(|t| t.contains("17 Aug 2026")).expect("an expiry date");
        let deletes = painted.text.iter().find(|t| t.contains("20 Aug 2026")).expect("a deletion date");
        assert_ne!(expires, deletes, "the Expires and Deleted rows print one date, so one of the two is not being read");
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, TALL_WINDOW);
        for (text, rect) in painted.dialog_text_rects() {
            assert!(
                pane.contains_rect(rect.shrink(0.5)),
                "{text:?} was painted at {rect:?}, outside the {pane:?} window at the minimum size"
            );
        }
    }

    #[test]
    fn the_opens_with_row_says_what_the_recipient_needs() {
        let (with, _) = detail_of(a_fully_described_send());
        assert_eq!(with.count_exact(password_segment()), 1);
        assert_eq!(with.count_exact(link_only()), 0);
        let (without, _) = detail_of(SendSummary { has_password: false, ..a_fully_described_send() });
        assert_eq!(without.count_exact(link_only()), 1, "{:?}", without.text);
        assert_eq!(without.count_exact(password_segment()), 0);
    }

    #[test]
    fn a_dead_links_address_is_struck_through_and_marked() {
        let (live, _) = detail_of(a_fully_described_send());
        assert_eq!(live.count_exact(dead_marker()), 0, "a live link is marked dead: {:?}", live.text);
        let used = SendSummary { access_count: 10, ..a_fully_described_send() };
        assert_eq!(crate::send::send_state(&used, &FixedClock(NOW)), crate::send::SendState::Used, "control");
        let (painted, _) = detail_of(used);
        assert_eq!(painted.count_exact(dead_marker()), 1, "a spent Send still presents its link as working: {:?}", painted.text);
        assert!(
            painted.struck.iter().any(|t| t.starts_with("https://send.bitwarden.com")),
            "nothing is struck through the dead address: {:?}",
            painted.struck
        );
        assert!(live.struck.is_empty(), "a live link is struck through: {:?}", live.struck);
    }

    #[test]
    fn the_activity_answers_whether_it_was_used_and_invents_no_timeline() {
        let (painted, _) = detail_of(a_fully_described_send());
        assert_eq!(painted.in_detail("Activity"), 1, "no Activity: {:?}", painted.text);
        for absent in ["Berlin", "Edge", "Password revealed"] {
            assert!(!painted.has(absent), "the modal paints {absent:?}: a Bitwarden Send keeps no per-open record");
        }
        assert!(painted.has("Opened 3 times"), "{:?}", painted.text);
        assert!(painted.has("7 views left"), "{:?}", painted.text);
        let SendPaneState::Rows(rows) = pane_state(Some(&Ok(vec![a_fully_described_send()])), &FixedClock(NOW), &UTC) else {
            panic!("not rows")
        };
        let events = shared_page::activity_events(&rows[0]);
        assert_eq!(events.first().map(|e| e.0.as_str()), Some("Created by you"));
        assert!(events.iter().any(|e| e.0 == "Opened 3 times" && e.1 == "3 of 10 opens"), "{events:?}");
        assert!(events.last().is_some_and(|e| e.0 == "The link stops working"), "{events:?}");
    }

    #[test]
    fn an_opened_password_send_is_cautioned_in_the_modal_and_an_untouched_one_is_not() {
        let with_password = |state| match one_row(state) {
            SendPaneState::Rows(mut rows) => {
                rows[0].sent = Some(SentFacts { recipient: String::new(), item_id: "item-1".into(), fields: vec!["Password".into()] });
                SendPaneState::Rows(rows)
            }
            other => other,
        };
        for size in [roomy_pane_size(), min_pane_size()] {
            let mut window = Session::new(size, Some("id0".to_string()));
            let painted = window.settle(&with_password(crate::send::SendState::Opened), SendDeleteView::default(), &mut PeopleRows::none(), &[]);
            assert_eq!(painted.in_detail(seen_title()), 1, "at {}pt: {:?}", size.x, painted.text);
            let text = painted.dialog_rect_of(seen_title());
            let (band, fill) = painted.fill_behind(text).expect("the caution has no band behind it");
            assert_eq!(fill, crate::kit::tokens::Palette::LIGHT.caution_wash, "the caution is not on the amber ground");
            assert!(band.right() <= size.x + 1.0 && band.left() >= 0.0, "{band:?}");
            assert_eq!(
                click_nth_picking(&with_password(crate::send::SendState::Opened), SendDeleteView::default(), Some("id0".into()), change_password(), 0),
                SendUiAction::ChangePassword("item-1".into()),
                "Change password does not open the record's edit"
            );
            let (quiet, _) = paint(&with_password(crate::send::SendState::Waiting), None, size);
            assert!(!quiet.has(seen_title()), "a link nobody has opened is warned about anyway");
        }
    }

    #[test]
    fn a_long_name_ends_in_an_ellipsis_on_the_card_and_in_the_modal() {
        let send = SendSummary {
            id: "id0".to_string(),
            name: "Remote Desktop \u{2014} Bastion \u{2014} contractor access, third quarter, and then some more words".to_string(),
            access_url: "https://send.bitwarden.com/#/x".to_string(),
            deletion_date: "2026-08-17T00:00:00.000Z".to_string(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        };
        let state = pane_state(Some(&Ok(vec![send])), &FixedClock(NOW), &UTC);
        for size in [roomy_pane_size(), min_pane_size()] {
            let (painted, _) = paint(&state, None, size);
            let names: Vec<_> = painted.text_rects.iter().filter(|(t, _)| t.starts_with("Remote Desktop")).collect();
            assert!(names.len() >= 2, "the card and the modal both name it: {:?}", painted.text);
            for (text, rect) in names {
                assert!(rect.right() <= size.x + 1.0, "at {}pt the name runs past the edge: {text:?} at {rect:?}", size.x);
                // Laid out to fit (with its ellipsis), not painted full width
                // and clipped: the whole name at 17pt bold is wider than this.
                assert!(rect.width() < 520.0, "at {}pt the name was not shortened: {text:?} at {rect:?}", size.x);
            }
        }
    }

    #[test]
    fn nothing_picked_draws_no_modal_and_a_stale_pick_draws_none_either() {
        let state = rows(3);
        let (painted, _) = paint_picking(&state, None, min_pane_size(), SendDeleteView::default(), None);
        assert_eq!(painted.in_detail(revoke_label()) + painted.in_detail(extend_label()), 0, "a modal with nothing picked");
        assert_eq!(painted.dialog_text_rects().count(), 0, "{:?}", painted.text);
        let (stale, _) = paint_picking(&state, None, min_pane_size(), SendDeleteView::default(), Some("id-that-is-gone".to_string()));
        assert_eq!(stale.dialog_text_rects().count(), 0, "a selection naming a Send that is gone draws a modal: {:?}", stale.text);
    }

    #[test]
    fn a_modal_that_is_taller_than_the_window_scrolls_and_keeps_its_buttons_on_screen() {
        let send = SendSummary { access_count: 3, ..a_fully_described_send() };
        let state = pane_state(Some(&Ok(vec![send])), &FixedClock(NOW), &UTC);
        let size = egui::vec2(688.0, 430.0);
        let (painted, _) = paint_picking(&state, None, size, SendDeleteView::default(), Some("id-detail".to_string()));
        let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for label in [revoke_label(), copy_link_label(), extend_label()] {
            let at = painted.dialog_rect_of(label);
            assert!(pane.contains_rect(at), "{label:?} at {at:?} is off a {size:?} window");
        }
    }

    #[test]
    fn a_send_made_from_a_record_with_an_icon_wears_it_on_its_card_and_its_modal() {
        let size = min_pane_size();
        let record = a_record("rec-1", "23000268.xyz");
        let state = a_send_made_from(&record);
        let with_icon = paint_sent_with(&state, size, |ctx| (vec![record.clone()], Some(a_texture(ctx))));
        assert!(with_icon.images.len() >= 2, "the card's and the modal's tiles hold no picture: {:?}", with_icon.images);
        assert!(
            !with_icon.text.iter().any(|t| t == &crate::vault_window::item_list::initials(&record.name)),
            "the monogram was painted as well as the icon: {:?}",
            with_icon.text
        );
        let without = paint_sent_with(&state, size, |_| (vec![record.clone()], None));
        assert!(without.images.is_empty(), "a picture with no icon: {:?}", without.images);
        assert!(
            without.text.iter().any(|t| t == &crate::vault_window::item_list::initials(&record.name)),
            "no monogram when the record has no icon: {:?}",
            without.text
        );
    }

    #[test]
    fn the_standing_notes_sit_below_the_cards_and_a_file_is_explained_only_when_listed() {
        let state = SendPaneState::Rows(vec![summary_row("a text Send", false), summary_row("report.pdf", true)]);
        let size = egui::vec2(688.0, 900.0);
        let (painted, _) = paint_picking(&state, None, size, SendDeleteView::default(), None);
        let note = painted.rect_of(scope_subtext()).unwrap_or_else(|| panic!("the standing note vanished: {:?}", painted.text));
        let card = card_of(&painted, "report.pdf");
        assert!(note.top() > card.bottom(), "the note is above the cards: {note:?} {card:?}");
        assert!(painted.has(file_send_explanation()), "a file Send was listed with nothing saying what it means");
        let text_only = SendPaneState::Rows(vec![summary_row("a text Send", false)]);
        let (painted, _) = paint_picking(&text_only, None, size, SendDeleteView::default(), None);
        assert!(!painted.has(file_send_explanation()), "a list of text Sends was told about a restriction it has not met");
        assert!(painted.has(scope_subtext()));
    }

    #[test]
    fn each_sharing_sub_filter_lists_exactly_what_its_badge_counts() {
        use crate::send::SendState;
        use crate::vault_window::sidebar::SendScope;
        let state = one_of_each_state();
        for (scope, expected) in [
            (SendScope::All, vec!["send-waiting", "send-used", "send-expired", "send-revoked"]),
            (SendScope::Waiting, vec!["send-waiting"]),
            (SendScope::Used, vec!["send-used"]),
            (SendScope::Ended, vec!["send-expired", "send-revoked"]),
        ] {
            let painted = paint_scope(&state, scope);
            for name in ["send-waiting", "send-used", "send-expired", "send-revoked"] {
                let wanted = expected.contains(&name);
                assert_eq!(painted.in_list(name) == 1, wanted, "under {scope:?} {name:?}: {:?}", painted.text);
            }
            let title = if scope == SendScope::All { shared_page::title() } else { scope.label() };
            assert!(painted.has(title), "the page does not name the {scope:?} cut it shows: {:?}", painted.text);
        }
        let counts = crate::vault_window::sidebar::SendCounts::over([SendState::Waiting, SendState::Used, SendState::Expired, SendState::Revoked]);
        assert_eq!((counts.waiting, counts.used, counts.ended, counts.all), (1, 1, 2, 4));
    }

    // ---- person shares -----------------------------------------------------

    #[test]
    fn a_share_is_a_card_listed_before_the_sends_and_wears_a_share_pill() {
        let record = a_record("rec-1", "SAP Production");
        let shares = [a_share_of(&record, "anna@x.io", PersonState::Shared)];
        let mut people = PeopleRows { shares: &shares, ..PeopleRows::none() };
        let size = min_pane_size();
        let (painted, _) = paint_sharing(&a_send_made_from(&record), &mut people, &mut None, std::slice::from_ref(&record), size, Vec::new());
        let cards: Vec<egui::Rect> = painted
            .text_rects
            .iter()
            .filter(|(t, _)| t == &record.name)
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(cards.len(), 2, "one share and one Send: {:?}", painted.text);
        assert!(cards[0].top() <= cards[1].top() && cards[0].left() < cards[1].left(), "the share leads: {cards:?}");
        assert_eq!(painted.in_list("to anna@x.io \u{b7} Shared"), 1, "{:?}", painted.text);
        let pill = crate::kit::rows::share_tone(&crate::kit::tokens::Palette::LIGHT, theme::SharePillKind::Shared).0;
        let share_card = card_of(&painted, &record.name);
        assert!(
            painted.fills.iter().any(|(r, f)| *f == pill.fill && share_card.contains_rect(*r)),
            "the share card wears no share pill"
        );
        assert!(painted.has("Since 14 Sep"), "{:?}", painted.text);
    }

    #[test]
    fn a_shares_modal_shows_the_person_and_stops_in_two_steps() {
        let size = min_pane_size();
        let record = a_record("rec-1", "Acme VPN");
        let state = a_send_made_from(&record);
        let shares = [a_share_of(&record, "anna@x.io", PersonState::Shared)];
        let key = shares[0].key.clone();
        let records = std::slice::from_ref(&record);
        let mut people = PeopleRows { shares: &shares, ..PeopleRows::none() };

        let mut selected = None;
        let (painted, _) = paint_sharing(&state, &mut people, &mut selected, records, size, Vec::new());
        let card = card_of(&painted, "Acme VPN");
        let _ = paint_sharing(&state, &mut people, &mut selected, records, size, press_at(card.center_top() + egui::vec2(0.0, 30.0)));
        assert_eq!(selected.as_deref(), Some(key.as_str()), "the share card did not pick itself");

        let (painted, _) = paint_sharing(&state, &mut people, &mut selected, records, size, Vec::new());
        for words in [
            share_ui::shared_with_a_person(),
            share_ui::view_only(),
            share_ui::follows_edits(),
            share_ui::whole_record(),
            "anna@x.io",
            "14 Sep",
            open_record_label(),
            share_ui::stop_label(),
        ] {
            assert_eq!(painted.in_detail(words), 1, "{words:?} in the modal: {:?}", painted.text);
        }
        assert_eq!(painted.in_detail(revoke_label()), 0, "a share has no link to revoke");

        let open = painted.dialog_rect_of(open_record_label()).center();
        let (_, action) = paint_sharing(&state, &mut people, &mut selected, records, size, press_at(open));
        assert_eq!(action, SendUiAction::OpenRecord(record.id.clone()));
        assert_eq!(people.asked, None);

        let stop = painted.dialog_rect_of(share_ui::stop_label()).center();
        let (_, action) = paint_sharing(&state, &mut people, &mut selected, records, size, press_at(stop));
        assert_eq!(people.asked, Some(PeopleAsk::Stop(key.clone())), "step one asks, and nothing else");
        assert_eq!(action, SendUiAction::None);
    }

    #[test]
    fn a_shares_modal_says_what_went_wrong_at_its_foot() {
        let record = a_record("rec-1", "Acme VPN");
        let shares = [a_share_of(&record, "anna@x.io", PersonState::WaitingAccept)];
        let mut people = PeopleRows { shares: &shares, notice: Some(share_ui::busy().to_string()), ..PeopleRows::none() };
        let mut selected = Some(shares[0].key.clone());
        let (painted, _) =
            paint_sharing(&a_send_made_from(&record), &mut people, &mut selected, std::slice::from_ref(&record), TALL_WINDOW, Vec::new());
        assert_eq!(painted.in_detail(share_ui::busy()), 1, "no notice: {:?}", painted.text);
        let notice = painted.dialog_rect_of(share_ui::busy());
        let facts = painted.dialog_rect_of(share_ui::can_row());
        assert!(notice.top() > facts.top(), "the sentence is not under the facts");
        assert_eq!(painted.in_detail(share_ui::follows_edits()), 0);
        assert_eq!(painted.in_detail(share_ui::status_row()), 1, "{:?}", painted.text);
    }

    #[test]
    fn a_gone_share_draws_no_modal_and_shares_list_only_on_all() {
        let record = a_record("rec-1", "Acme VPN");
        let records = std::slice::from_ref(&record);
        let size = min_pane_size();
        let mut people = PeopleRows::none();
        let mut selected = Some(share_ui::share_key("the-old-id", "anna@x.io"));
        let (painted, _) = paint_sharing(&a_send_made_from(&record), &mut people, &mut selected, records, size, Vec::new());
        assert_eq!(painted.dialog_text_rects().count(), 0, "{:?}", painted.text);

        let shares = [a_share_of(&record, "anna@x.io", PersonState::Shared)];
        let mut people = PeopleRows { shares: &shares, ..PeopleRows::none() };
        let (painted, _) = paint_sharing(&SendPaneState::Empty, &mut people, &mut None, records, size, Vec::new());
        assert_eq!(painted.in_list("to anna@x.io \u{b7} Shared"), 1, "an account with no Sends still lists its share");
        assert!(!painted.has(empty_headline()), "{:?}", painted.text);
        assert!(painted.has(shares_subtext()) || painted.has(scope_subtext()), "{:?}", painted.text);

        let waiting_only = paint_scope_with(&a_send_made_from(&record), crate::vault_window::sidebar::SendScope::Waiting, &mut people);
        assert_eq!(waiting_only.in_list("to anna@x.io \u{b7} Shared"), 0, "a share on a Send-state sub-row");
    }

    /// [`paint_scope`] with person shares handed to the pane.
    fn paint_scope_with(
        state: &SendPaneState,
        scope: crate::vault_window::sidebar::SendScope,
        people: &mut PeopleRows<'_>,
    ) -> Painted {
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let _ = ctx.run_ui(input(), |_ui| {});
        theme::apply(&ctx);
        let _ = ctx.run_ui(input(), |_ui| {});
        let output = warm_run(&ctx, input, |ui| {
            let _ = draw_send_pane(ui, state, None, SendDeleteView::default(), SendView::Mine(scope), &mut None, RecordTiles::default(), people).into_action();
        });
        let mut painted = Painted::default();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        painted
    }

    #[test]
    fn shares_are_listed_while_the_sends_load_and_after_they_fail() {
        let record = a_record("rec-1", "Acme VPN");
        let records = std::slice::from_ref(&record);
        let shares = [a_share_of(&record, "anna@x.io", PersonState::Shared)];
        let failed = SendPaneState::Failed { message: "bw is not signed in.".to_string(), ambiguous: true };
        for size in [egui::vec2(1028.0, 740.0), min_pane_size()] {
            for (state, status) in [(&SendPaneState::Loading, loading_label()), (&failed, try_again_label())] {
                let mut people = PeopleRows { shares: &shares, ..PeopleRows::none() };
                let (painted, _) = paint_sharing(state, &mut people, &mut None, records, size, Vec::new());
                assert_eq!(painted.in_list("to anna@x.io \u{b7} Shared"), 1, "{status:?}: the share is not listed: {:?}", painted.text);
                let card = card_of(&painted, "Acme VPN");
                let words = painted.rect_of(status).unwrap_or_else(|| panic!("no {status:?}: {:?}", painted.text));
                assert!(words.top() > card.bottom(), "{status:?} is not under the share");
                assert!(words.bottom() <= size.y, "{status:?} is pushed off a {}pt window", size.y);

                let mut none = PeopleRows::none();
                let (bare, _) = paint_sharing(state, &mut none, &mut None, records, size, Vec::new());
                assert_eq!(bare.in_list("to anna@x.io \u{b7} Shared"), 0);
                assert!(bare.has(status));
            }
        }
    }

    // ---- Shared with me ------------------------------------------------------

    #[test]
    fn shared_with_me_lists_imports_as_cards_and_says_where_each_went() {
        let history = crate::receive_history::ReceiveHistory {
            entries: vec![
                a_received_record(NOW - 3_600_000, "SAP Production", "item-here"),
                a_received_record(NOW - 7_200_000, "Office WiFi", "item-gone"),
            ],
        };
        let items = vec![vault_item("item-here")];
        let rows = received_rows(&history, &items, &FixedClock(NOW), &UTC);

        let listed = paint_received(&rows, None);
        assert!(listed.has(shared_page::received_title()), "the page does not name itself: {:?}", listed.text);
        assert_eq!(listed.in_list("SAP Production"), 1);
        assert_eq!(listed.in_list("Office WiFi"), 1);
        assert_eq!(listed.in_list("In your vault"), 1);
        assert_eq!(listed.in_list("Gone"), 1);
        assert_eq!(listed.dialog_text_rects().count(), 0, "a modal with nothing picked");
        for leaked in [loading_label(), scope_subtext()] {
            assert!(!listed.has(leaked), "{leaked:?} is drawn on `Shared with me`, which asks the server nothing: {:?}", listed.text);
        }

        let present = paint_received(&rows, Some("item-here".to_string()));
        assert!(present.has(received_item_present()), "{:?}", present.text);
        assert_eq!(present.in_detail(in_vault_yes()), 1);
        assert!(present.has(arrived_row()));

        let gone = paint_received(&rows, Some("item-gone".to_string()));
        assert!(gone.has(received_item_gone()), "{:?}", gone.text);
        assert_eq!(gone.in_detail(in_vault_no()), 1);
    }

    #[test]
    fn an_empty_shared_with_me_says_nothing_has_arrived_and_the_scope_line_is_its_own() {
        let painted = paint_received(&[], None);
        assert!(painted.has(received_empty_headline()), "{:?}", painted.text);
        assert!(painted.has(received_scope_subtext()));
    }

    #[test]
    fn shared_with_me_puts_records_from_people_above_the_imports_and_opens_them() {
        use crate::vault_window::share_ui::{ReceivedShareRow, from_people_eyebrow, from_sends_eyebrow};
        let history = crate::receive_history::ReceiveHistory {
            entries: vec![a_received_record(NOW - 3_600_000, "SAP Production", "item-here")],
        };
        let rows = received_rows(&history, &[vault_item("item-here")], &FixedClock(NOW), &UTC);
        let people = [ReceivedShareRow { key: "recv:r9".into(), item_id: "r9".into(), name: "Acme VPN".into(), from: "denis@x.io".into(), verified: true, organization_id: "org-x".into() }];
        let painted = paint_received_with(&rows, &people, None);
        let top = |label: &str| painted.rect_of(label).unwrap_or_else(|| panic!("no {label:?} in {:?}", painted.text)).top();
        assert!(top(from_people_eyebrow()) < top("Acme VPN"));
        assert!(top("Acme VPN") < top(from_sends_eyebrow()));
        assert!(top(from_sends_eyebrow()) < top("SAP Production"));
        assert!(painted.has("from denis@x.io \u{b7} view-only"), "{:?}", painted.text);
        assert!(painted.has(received_people_subtext()) && !painted.has(received_scope_subtext()), "{:?}", painted.text);
        let imports_only = paint_received_with(&rows, &[], None);
        assert!(imports_only.has(received_scope_subtext()) && !imports_only.has(received_people_subtext()));

        let alone = paint_received_with(&[], &people, None);
        assert!(alone.has("Acme VPN"));
        assert!(!alone.has(received_empty_headline()), "{:?}", alone.text);
        assert!(!alone.has(from_sends_eyebrow()), "an eyebrow over no rows: {:?}", alone.text);

        // A press on a record from a person opens it in the vault, as the
        // 0.15 row did, and picks nothing (the vault is where it is read).
        let at = card_of(&painted, "Acme VPN").center_top() + egui::vec2(0.0, 30.0);
        let mut people_rows = PeopleRows { received: &people, ..PeopleRows::none() };
        let (action, selected) = press_received(&rows, &mut people_rows, at);
        assert_eq!(action, SendUiAction::OpenRecord("r9".into()));
        assert_eq!(selected, None);
    }

    /// Presses `at` on the `Shared with me` page and answers the action and
    /// the selection it left.
    fn press_received(rows: &[ReceivedRow], people: &mut PeopleRows<'_>, at: egui::Pos2) -> (SendUiAction, Option<String>) {
        let size = min_pane_size();
        let ctx = egui::Context::default();
        let input = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input(Vec::new()), |_ui| {});
        theme::apply(&ctx);
        let mut selected = None;
        let state = SendPaneState::Loading;
        let mut run = |events: Vec<egui::Event>, selected: &mut Option<String>| {
            let mut action = SendUiAction::None;
            let _ = ctx.run_ui(input(events), |ui| {
                action = draw_send_pane(ui, &state, None, SendDeleteView::default(), SendView::Received(rows), selected, RecordTiles::default(), people).into_action();
            });
            action
        };
        let _ = run(Vec::new(), &mut selected);
        let events = press_at(at);
        let _ = run(events[..2].to_vec(), &mut selected);
        let action = run(events[2..].to_vec(), &mut selected);
        (action, selected)
    }

    #[test]
    fn organisations_that_share_with_you_are_told_apart_by_a_hairline() {
        use crate::vault_window::share_ui::ReceivedShareRow;
        let row = |id: &str, org: &str| ReceivedShareRow { key: format!("recv:{id}"), item_id: id.into(), name: id.into(), from: "boss@x.io".into(), verified: false, organization_id: org.into() };
        let hairlines = |rows: &[ReceivedShareRow]| {
            paint_received_with(&[], rows, None)
                .fills
                .iter()
                .filter(|(r, f)| *f == crate::kit::tokens::Palette::LIGHT.hairline && r.height() <= 1.5 && r.width() > 100.0)
                .count()
        };
        let one = hairlines(&[row("a", "org-1"), row("b", "org-1")]);
        let two = hairlines(&[row("a", "org-1"), row("b", "org-2")]);
        assert_eq!(two, one + 1, "one hairline between the two organisations' records");
    }

    #[test]
    fn paste_an_invite_link_leads_shared_with_me() {
        use crate::vault_window::share_ui::{self as sharing, PeopleRows, ReceivedShareRow};
        let history = crate::receive_history::ReceiveHistory {
            entries: vec![a_received_record(NOW - 3_600_000, "SAP Production", "item-here")],
        };
        let rows = received_rows(&history, &[vault_item("item-here")], &FixedClock(NOW), &UTC);
        let from_people = [ReceivedShareRow { key: "recv:r9".into(), item_id: "r9".into(), name: "Acme VPN".into(), from: "denis@x.io".into(), verified: true, organization_id: "org-x".into() }];
        let mut people = PeopleRows { received: &from_people, paste: Some(zeroize::Zeroizing::new(String::new())), ..PeopleRows::none() };
        let (painted, selected) = paint_received_people(&rows, &mut people, None);
        assert_eq!(selected, None, "nothing is picked for the user");
        let top = |label: &str| painted.rect_of(label).unwrap_or_else(|| panic!("no {label:?} in {:?}", painted.text)).top();
        assert!(top(sharing::paste_accept_label()) < top(sharing::from_people_eyebrow()));

        let mut box_only = PeopleRows { paste: Some(zeroize::Zeroizing::new(String::new())), ..PeopleRows::none() };
        let (alone, _) = paint_received_people(&[], &mut box_only, None);
        assert!(alone.has(sharing::paste_accept_label()), "{:?}", alone.text);
        assert!(alone.has(received_empty_headline()), "{:?}", alone.text);

        let waiting = [crate::rest::sharing::WaitingEntry { organization_id: "org-x".into(), from: "denis@x.io".into(), verified: true }];
        let mut only_waiting = PeopleRows { waiting: &waiting, ..PeopleRows::none() };
        let (painted, _) = paint_received_people(&[], &mut only_waiting, None);
        assert!(painted.has(&sharing::waiting_line("denis@x.io")), "{:?}", painted.text);
        assert!(!painted.has(received_empty_headline()), "{:?}", painted.text);
    }

    /// **One window across frames**, for what depends on the frame before: a
    /// dialog's card shows on its second pass, and a question that joins the
    /// modal keeps the height the modal had at rest.
    struct Session {
        ctx: egui::Context,
        size: egui::Vec2,
        selected: Option<String>,
        /// Seconds; a second a frame, so a fade or a pop is over by the next.
        clock: f64,
    }

    impl Session {
        fn new(size: egui::Vec2, selected: Option<String>) -> Self {
            let ctx = egui::Context::default();
            let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
            let _ = ctx.run_ui(input(), |_ui| {});
            theme::apply(&ctx);
            Self { ctx, size, selected, clock: 0.0 }
        }

        /// One frame with `events`.
        fn frame(
            &mut self,
            state: &SendPaneState,
            delete: SendDeleteView<'_>,
            people: &mut PeopleRows<'_>,
            records: &[crate::vault_bridge::VaultItem],
            events: Vec<egui::Event>,
        ) -> (Painted, SendUiAction) {
            self.clock += 1.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.clock),
                events,
                ..Default::default()
            };
            let mut action = SendUiAction::None;
            let selected = &mut self.selected;
            let tiles = RecordTiles { items: records, icons: None };
            let output = self.ctx.run_ui(input, |ui| {
                action = draw_send_pane(ui, state, None, delete, SendView::Mine(ALL_SENDS), selected, tiles, people).into_action();
            });
            let mut painted = Painted::default();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut painted);
            }
            (painted, action)
        }

        /// Six quiet frames (an anchored card is placed by the size it had the
        /// frame before, and a scrolled body takes a few to find its own), the
        /// last one's paint.
        fn settle(
            &mut self,
            state: &SendPaneState,
            delete: SendDeleteView<'_>,
            people: &mut PeopleRows<'_>,
            records: &[crate::vault_bridge::VaultItem],
        ) -> Painted {
            for _ in 0..5 {
                let _ = self.frame(state, delete, people, records, Vec::new());
            }
            self.frame(state, delete, people, records, Vec::new()).0
        }
    }

    #[test]
    fn cancel_stands_exactly_where_revoke_was_at_both_window_sizes() {
        let state = one_row(crate::send::SendState::Waiting);
        for size in [roomy_pane_size(), min_pane_size()] {
            let mut window = Session::new(size, Some("id0".to_string()));
            let mut none = PeopleRows::none();
            let before = window.settle(&state, SendDeleteView::default(), &mut none, &[]);
            let revoke = before.fill_behind(before.dialog_rect_of(revoke_label())).expect("Revoke has no button").0;
            let armed = SendDeleteView { confirming: Some("id0"), in_flight: None, extending: false };
            let during = window.settle(&state, armed, &mut none, &[]);
            let cancel = during.fill_behind(during.dialog_rect_of(cancel_label())).expect("Cancel has no button").0;
            assert!(
                (revoke.min - cancel.min).length() < 0.5 && (revoke.max - cancel.max).length() < 0.5,
                "at {}pt Revoke is {revoke:?} and Cancel {cancel:?}: the question grew the dialog and moved the buttons",
                size.x
            );
        }
    }

    #[test]
    fn a_second_click_where_revoke_was_cancels_and_never_destroys() {
        let state = rows(3);
        let mut window = Session::new(min_pane_size(), Some("id0".to_string()));
        let mut none = PeopleRows::none();
        let before = window.settle(&state, SendDeleteView::default(), &mut none, &[]);
        let where_revoke_was = before.dialog_rect_of(revoke_label()).center();
        let armed = SendDeleteView { confirming: Some("id0"), in_flight: None, extending: false };
        let during = window.settle(&state, armed, &mut none, &[]);
        assert!(
            !during.dialog_rect_of(confirm_label()).contains(where_revoke_was),
            "control: the destructive button covers Revoke's place"
        );
        let (_, action) = window.frame(&state, armed, &mut none, &[], press_at(where_revoke_was));
        assert_eq!(
            action,
            SendUiAction::CancelDelete,
            "the pixel Revoke occupied does something other than cancel once the question is up -- a \
             double-click on Revoke would delete a public link with no decision taken"
        );
        assert!(!matches!(action, SendUiAction::ConfirmDelete { .. }));
    }

    #[test]
    fn stopping_a_share_asks_first_and_cancel_takes_the_stops_place() {
        let record = a_record("rec-1", "Acme VPN");
        let state = a_send_made_from(&record);
        let shares = [a_share_of(&record, "anna@x.io", PersonState::Shared)];
        let key = shares[0].key.clone();
        let records = std::slice::from_ref(&record);
        for size in [egui::vec2(1028.0, 740.0), min_pane_size()] {
            let mut window = Session::new(size, Some(key.clone()));
            let mut people = PeopleRows { shares: &shares, ..PeopleRows::none() };
            let at_rest = window.settle(&state, SendDeleteView::default(), &mut people, records);
            let stop_rect = at_rest.dialog_rect_of(share_ui::stop_label());
            assert!(stop_rect.right() <= size.x + 0.5, "Stop sharing runs off a {}pt window", size.x);

            people.confirming = Some(key.clone());
            let asking = window.settle(&state, SendDeleteView::default(), &mut people, records);
            assert!(asking.has(&share_ui::stop_question("Acme VPN", "anna@x.io")), "{:?}", asking.text);
            assert_eq!(asking.in_detail(share_ui::remove_label()), 1);
            assert_eq!(asking.in_detail(open_record_label()), 0, "Open record steps back while the question is up");
            assert_eq!(asking.in_detail(share_ui::stop_label()), 0);
            let cancel_button = asking.fill_behind(asking.dialog_rect_of(share_ui::cancel_button())).expect("Cancel has no button").0;
            let stop_button = at_rest.fill_behind(stop_rect).expect("Stop has no button").0;
            assert!(
                (cancel_button.min - stop_button.min).length() < 0.51 && (cancel_button.max - stop_button.max).length() < 0.51,
                "Cancel is not in Stop sharing's slot at {}pt: {cancel_button:?} vs {stop_button:?}",
                size.x
            );

            let remove = asking.dialog_rect_of(share_ui::remove_label()).center();
            people.asked = None;
            let _ = window.frame(&state, SendDeleteView::default(), &mut people, records, press_at(remove));
            assert_eq!(people.asked, Some(PeopleAsk::ConfirmStop(key.clone())));
            let cancel = asking.dialog_rect_of(share_ui::cancel_button()).center();
            people.asked = None;
            let _ = window.frame(&state, SendDeleteView::default(), &mut people, records, press_at(cancel));
            assert_eq!(people.asked, Some(PeopleAsk::CancelStop));

            people.confirming = None;
            people.stopping = Some(key.clone());
            let running = window.settle(&state, SendDeleteView::default(), &mut people, records);
            assert_eq!(running.in_detail(share_ui::stopping_label()), 1, "{:?}", running.text);
            for control in [share_ui::stop_label(), share_ui::cancel_button(), open_record_label(), share_ui::remove_label()] {
                assert_eq!(running.in_detail(control), 0, "{control:?} is offered while the stop runs");
            }
        }
    }
}

#[cfg(test)]
mod seen_password_tests {
    use super::*;

    fn row(state: crate::send::SendState, fields: &[&str]) -> SendRow {
        SendRow {
            sent: Some(SentFacts { recipient: String::new(), item_id: "item-1".into(), fields: fields.iter().map(|f| f.to_string()).collect() }),
            state,
            id: "send-1".into(),
            name: "Ledgerline".into(),
            expiry: String::new(),
            is_file: false,
            access_url: String::new(),
            access_count: 1,
            max_access_count: Some(1),
            has_password: false,
            activity: String::new(),
            expires: String::new(),
            deletes: String::new(),
            extendable: false,
        }
    }

    #[test]
    fn the_warning_shows_for_an_opened_password_send() {
        assert!(password_was_seen(&row(crate::send::SendState::Opened, &["Username", "Password"])));
        assert!(!password_was_seen(&row(crate::send::SendState::Waiting, &["Password"])), "not before it is opened");
        assert!(!password_was_seen(&row(crate::send::SendState::Opened, &["Username"])), "not without the password");
    }
}

#[cfg(test)]
mod tests {
    /// Spec section 4's state pills: Waiting blue, Opened and Used green,
    /// Expired grey, Revoked red -- each fill with its own ink.
    #[test]
    fn state_pills_wear_the_designs_colours() {
        use crate::kit::tokens::Palette;
        use crate::send::SendState;
        let p = Palette::LIGHT;
        for (state, fill, ink) in [
            (SendState::Waiting, p.blue_wash, p.blue_deep),
            (SendState::Opened, p.done_wash, p.done_ink),
            (SendState::Used, p.done_wash, p.done_ink),
            (SendState::Expired, p.hover, p.text_faint),
            (SendState::Revoked, p.danger_wash, p.error),
        ] {
            let tone = super::state_tone(&p, state);
            assert_eq!((tone.fill, tone.ink), (fill, ink), "{state:?}");
        }
        assert_eq!(super::link_copied_toast(), "Link copied");
    }

    use super::*;
    use crate::send::FixedClock;

    /// 2026-08-10T00:00:00Z, so every expiry wording below is exact rather
    /// than approximate.
    const NOW: i64 = 1_786_320_000_000;

    /// The offset every dated assertion in this module stands at. Injected
    /// for `send::expiry_wording`'s stated reason: no test in this crate reads
    /// the machine's timezone, so no assertion here says something different
    /// on a runner in another one.
    const UTC: crate::local_time::FixedOffset = crate::local_time::FixedOffset(0);

    fn at(days: i64) -> String {
        // Built from the same civil arithmetic the parser inverts, so the
        // fixtures cannot drift from the format.
        let (y, mo, d) = (2026i64, 8i64, 10i64 + days);
        format!("{y:04}-{mo:02}-{d:02}T00:00:00.000Z")
    }

    fn summary(name: &str, is_file: bool, days: i64) -> SendSummary {
        SendSummary {
            id: format!("id-{name}"),
            name: name.to_string(),
            access_url: format!("https://send.bitwarden.com/#/{name}"),
            deletion_date: at(days),
            is_file,
            ..live()
        }
    }

    /// The five state fields of a Send nobody has touched: no cap, never
    /// opened, not disabled, no separate expiry, no share password.
    ///
    /// **A base for `..`, not a `Default` on the type.** A defaulted
    /// `SendSummary` would have no id and no link, which `parse_send_list`
    /// refuses to produce and the screen refuses to act on; giving the
    /// production type a constructor for that shape so that tests could be
    /// three lines shorter is the trade this file has declined before.
    fn live() -> SendSummary {
        SendSummary {
            id: String::new(),
            name: String::new(),
            access_url: String::new(),
            deletion_date: String::new(),
            is_file: false,
            max_access_count: None,
            access_count: 0,
            disabled: false,
            expiration_date: String::new(),
            has_password: false,
        }
    }

    // ---- the clock the fixtures are pinned to ----------------------------

    /// A control. Every expiry assertion below rests on `NOW` really being
    /// 2026-08-10T00:00:00Z; if it is not, they all still pass and all mean
    /// something else.
    #[test]
    fn the_fixture_clock_is_the_instant_the_fixtures_claim() {
        assert_eq!(
            parse_iso_utc_millis("2026-08-10T00:00:00.000Z"),
            Some(NOW),
            "the fixture clock and the fixture dates are not the same instant"
        );
    }

    // ---- the date parser -------------------------------------------------

    #[test]
    fn the_epoch_and_a_leap_day_round_trip() {
        assert_eq!(parse_iso_utc_millis("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(
            parse_iso_utc_millis("1970-01-01T00:00:01.500Z"),
            Some(1_000),
            "the fractional part must be ignored, not added"
        );
        // 2024-02-29 is 19782 days after the epoch.
        assert_eq!(
            parse_iso_utc_millis("2024-02-29T00:00:00.000Z"),
            Some(19_782 * MILLIS_PER_DAY)
        );
    }

    #[test]
    fn a_date_that_is_not_the_cli_shape_is_refused_rather_than_guessed() {
        for bad in [
            "",
            "2026-08-10",
            "not a date",
            "2026/08/10T00:00:00.000Z",
            "2026-13-10T00:00:00.000Z",
            "2026-08-10T25:00:00.000Z",
        ] {
            assert_eq!(parse_iso_utc_millis(bad), None, "{bad:?} parsed as a date");
        }
    }

    // ---- expiry in words -------------------------------------------------

    #[test]
    fn an_expiry_is_words_and_never_a_raw_timestamp() {
        let clock = FixedClock(NOW);
        assert_eq!(expiry_words(&at(7), &clock), "Expires in 7 days");
        assert_eq!(expiry_words(&at(2), &clock), "Expires in 2 days");
        assert_eq!(expiry_words(&at(1), &clock), "Expires tomorrow");
        assert_eq!(
            expiry_words("2026-08-10T18:00:00.000Z", &clock),
            "Expires today"
        );
        assert_eq!(expiry_words(&at(-1), &clock), "Expired");
        assert_eq!(expiry_words(&at(0), &clock), "Expired", "the exact instant");
    }

    /// The unreadable date is its own wording. Reporting it as `Expired`
    /// would be this app's own confusion presented as a fact about a link
    /// that may well still be live.
    #[test]
    fn an_unreadable_expiry_says_unknown_and_never_expired() {
        let words = expiry_words("who knows", &FixedClock(NOW));
        assert_eq!(words, "Expiry unknown");
        assert!(!words.contains("Expired"));
    }

    // ---- the row model ---------------------------------------------------

    #[test]
    fn a_row_carries_its_own_url_and_id() {
        let row = row_from(&summary("alpha", false, 3), &FixedClock(NOW), &UTC);
        assert_eq!(row.id, "id-alpha");
        assert_eq!(row.name, "alpha");
        assert_eq!(row.access_url, "https://send.bitwarden.com/#/alpha");
        assert_eq!(row.expiry, "Expires in 3 days");
        assert!(!row.is_file);
        assert_eq!(row.state, crate::send::SendState::Waiting);
    }

    /// **The second line says only what there is to say.**
    ///
    /// A plain Send is its expiry and nothing else; every other segment
    /// appears because a fact exists to report. The case that would be easy
    /// to get wrong is the last one: an uncapped link nobody has opened must
    /// not say "0 views", which reads as a failure rather than as a
    /// beginning.
    #[test]
    fn the_subtitle_adds_a_segment_only_where_there_is_a_fact_to_add() {
        let clock = FixedClock(NOW);
        let plain = summary("alpha", false, 7);
        assert_eq!(row_subtitle(&plain, &clock), "Expires in 7 days");

        assert_eq!(
            row_subtitle(
                &SendSummary { max_access_count: Some(10), access_count: 3, ..plain.clone() },
                &clock
            ),
            "3 of 10 views \u{00b7} Expires in 7 days"
        );
        assert_eq!(
            row_subtitle(&SendSummary { access_count: 1, ..plain.clone() }, &clock),
            "opened once \u{00b7} Expires in 7 days"
        );
        assert_eq!(
            row_subtitle(&SendSummary { access_count: 4, ..plain.clone() }, &clock),
            "opened 4 times \u{00b7} Expires in 7 days"
        );
        assert_eq!(
            row_subtitle(
                &SendSummary {
                    has_password: true,
                    max_access_count: Some(1),
                    ..plain.clone()
                },
                &clock
            ),
            "Password required \u{00b7} 0 of 1 views \u{00b7} Expires in 7 days",
            "the segments are in the design's order: what it needs, how many are left, when \
             it ends"
        );
        // **The absence of a password is not a segment.** See `row_subtitle`:
        // the composer's password is off by default, so "link only" on every
        // row is four words of nothing on the majority of this app's Sends.
        assert!(
            !row_subtitle(&plain, &clock).contains("link"),
            "an unprotected Send announced that it is unprotected"
        );

        // **A dead link makes no promise about when it ends.** Each of the
        // three ways to die, and none of them may carry a future expiry
        // beside a pill that says the link is already gone.
        for (why, send) in [
            (
                "out of views",
                SendSummary { max_access_count: Some(1), access_count: 1, ..plain.clone() },
            ),
            (
                "expired while the record lives on",
                SendSummary {
                    expiration_date: "2026-08-01T00:00:00.000Z".to_string(),
                    ..plain.clone()
                },
            ),
            ("revoked", SendSummary { disabled: true, ..plain.clone() }),
        ] {
            let line = row_subtitle(&send, &clock);
            assert!(
                !line.contains("Expires"),
                "a Send that is {why} still says {line:?} -- the pill beside it says the link \
                 is gone, so those words are the only false thing on the row"
            );
        }
        assert_eq!(
            row_subtitle(
                &SendSummary { max_access_count: Some(1), access_count: 1, ..plain },
                &clock
            ),
            "1 of 1 views",
            "a spent Send lost the one fact that is still true about it"
        );
    }

    #[test]
    fn a_send_with_no_name_is_still_a_row_with_something_in_it() {
        let mut send = summary("x", false, 1);
        send.name = "   ".to_string();
        assert_eq!(row_from(&send, &FixedClock(NOW), &UTC).name, "(no name)");
    }

    /// **File Sends are shown.** The list is not filtered anywhere, and this
    /// asserts both halves: the count is unchanged and the file row is
    /// tagged.
    #[test]
    fn file_sends_are_listed_and_tagged_rather_than_hidden() {
        let sends = [
            summary("text-one", false, 5),
            summary("a-file", true, 5),
            summary("text-two", false, 5),
        ];
        let rows = rows_from(&sends, &FixedClock(NOW), &UTC);
        assert_eq!(rows.len(), 3, "a Send was dropped from the list");
        assert_eq!(
            rows.iter().filter(|r| r.is_file).count(),
            1,
            "the file Send lost the tag that says what it is"
        );
        assert_eq!(rows[1].name, "a-file", "the rows are not in the CLI's order");
    }

    // ---- empty is not failed ---------------------------------------------

    #[test]
    fn an_answered_empty_list_is_empty_and_nothing_else() {
        let state = pane_state(Some(&Ok(Vec::new())), &FixedClock(NOW), &UTC);
        assert_eq!(state, SendPaneState::Empty);
        assert!(state.is_an_answer());
    }

    /// **The single most important assertion in this file.** Every failure
    /// arm `list_sends` can produce must land on `Failed`, and none of them
    /// may land on `Empty` or on `Rows(vec![])`.
    #[test]
    fn no_failure_is_ever_an_empty_list() {
        let failures = [
            SendError::NoVerifiedCli("no bw".to_string()),
            SendError::Locked,
            SendError::Offline,
            SendError::Rejected("nope".to_string()),
            SendError::FailedSilently,
            SendError::CreatedButUnreadable,
            SendError::TimedOut,
            SendError::SpawnFailed("boom".to_string()),
        ];
        for failure in failures {
            let expected_ambiguous = failure.is_ambiguous();
            let expected_message = failure.user_message().to_string();
            let state = pane_state(Some(&Err(failure.clone())), &FixedClock(NOW), &UTC);
            assert_ne!(state, SendPaneState::Empty, "{failure:?} rendered as empty");
            assert_ne!(
                state,
                SendPaneState::Rows(Vec::new()),
                "{failure:?} rendered as a list of nothing"
            );
            assert!(
                !state.is_an_answer(),
                "{failure:?} rendered as a claim about the account"
            );
            assert_eq!(
                state,
                SendPaneState::Failed {
                    message: expected_message,
                    ambiguous: expected_ambiguous,
                },
                "{failure:?} did not carry its own message and ambiguity through"
            );
        }
    }

    /// The ambiguous arms carry the extra sentence, and the unambiguous ones
    /// do not. Pinned in both directions, exactly as `is_ambiguous` is one
    /// step down.
    #[test]
    fn only_an_ambiguous_failure_says_it_could_not_check() {
        let ambiguous = pane_state(Some(&Err(SendError::TimedOut)), &FixedClock(NOW), &UTC);
        assert_eq!(
            ambiguous,
            SendPaneState::Failed {
                message: SendError::TimedOut.user_message().to_string(),
                ambiguous: true,
            }
        );
        let plain = pane_state(Some(&Err(SendError::Offline)), &FixedClock(NOW), &UTC);
        match plain {
            SendPaneState::Failed { ambiguous, .. } => {
                assert!(!ambiguous, "an unambiguous failure claimed it might have missed some")
            }
            other => panic!("an offline failure rendered as {other:?}"),
        }
    }

    #[test]
    fn an_unanswered_fetch_is_loading_and_never_empty() {
        let state = pane_state(None, &FixedClock(NOW), &UTC);
        assert_eq!(state, SendPaneState::Loading);
        assert!(
            !state.is_an_answer(),
            "a question nobody has answered was reported as an answer"
        );
    }

    // ---- the fetch state machine -----------------------------------------

    #[test]
    fn the_fetch_asks_once_per_visit_and_never_per_frame() {
        let fresh = SendFetch::default();
        assert!(fresh.wants_fetch(true), "the selected screen never asked");
        assert!(!fresh.wants_fetch(false), "an unselected screen asked anyway");

        let running = SendFetch { in_flight: true, ..SendFetch::default() };
        assert!(!running.wants_fetch(true), "a second `bw` child started while one was running");

        let answered = SendFetch { result: Some(Ok(Vec::new())), in_flight: false, ..Default::default() };
        assert!(!answered.wants_fetch(true), "a list already in hand was fetched again");

        let failed = SendFetch {
            result: Some(Err(SendError::Offline)),
            in_flight: false,
            ..Default::default()
        };
        assert!(!failed.wants_fetch(true), "a failed fetch was retried at frame rate");
    }

    /// `invalidate` re-arms the fetch. **The absence this asserts against is
    /// "the list never refreshes"** -- an omitted `invalidate` is invisible
    /// in every other test in this file, because every other test starts from
    /// a fresh `SendFetch`.
    #[test]
    fn invalidating_re_arms_the_fetch_without_letting_a_second_thread_start() {
        let mut fetch = SendFetch {
            result: Some(Ok(vec![summary("a", false, 1)])),
            in_flight: false,
            ..Default::default()
        };
        assert!(!fetch.wants_fetch(true));
        fetch.invalidate();
        assert!(fetch.wants_fetch(true), "the list did not become refetchable");

        let mut running = SendFetch {
            result: Some(Err(SendError::Offline)),
            in_flight: true,
            ..Default::default()
        };
        running.invalidate();
        assert!(
            !running.wants_fetch(true),
            "a refresh while a thread was still running armed a second one"
        );
    }

    /// The refetch policy itself, as a truth table.
    #[test]
    fn leaving_the_screen_is_what_makes_the_next_visit_ask_again() {
        assert!(should_invalidate_on_leave(true, false), "leaving kept a stale list");
        assert!(!should_invalidate_on_leave(true, true), "staying threw the list away");
        assert!(!should_invalidate_on_leave(false, false), "a screen never visited was invalidated");
        assert!(!should_invalidate_on_leave(false, true), "arriving threw away a list being fetched");
    }

    /// The badge is the same rule as the pane, on the eight pixels most
    /// likely to be read at a glance.
    #[test]
    fn a_failed_fetch_never_badges_the_sidebar_with_a_zero() {
        assert_eq!(SendFetch::default().badge_count(), None, "an unfetched list claimed a count");
        assert_eq!(
            SendFetch { result: Some(Ok(Vec::new())), in_flight: false, ..Default::default() }.badge_count(),
            Some(0),
            "an answered empty list must say 0, which is a fact it has"
        );
        assert_eq!(
            SendFetch {
                result: Some(Ok(vec![summary("a", false, 1), summary("b", true, 1)])),
                in_flight: false,
                ..Default::default()
            }
            .badge_count(),
            Some(2)
        );
        assert_eq!(
            SendFetch { result: Some(Err(SendError::Offline)), in_flight: false, ..Default::default() }.badge_count(),
            None,
            "a failed fetch badged a count it does not have -- a 0 here reads as `no Sends`"
        );
    }

    // ---- over the real seam ----------------------------------------------


    // ---- The late answer -------------------------------------------------

    /// **The reviewer's reproduction, kept as a test.** Every step is a
    /// thing the window actually does, in the order an ordinary user does
    /// them, and the whole sequence used to end with the previous visit's
    /// list on screen and no refetch.
    ///
    /// 1. On Sends, a fetch is in flight.
    /// 2. The user clicks Cards. `should_invalidate_on_leave` fires and
    ///    `invalidate` runs -- a **no-op** on `result`, which is already
    ///    `None`.
    /// 3. The detached thread lands. Before the generation tag, the drain
    ///    wrote it into `result` unconditionally.
    /// 4. The user comes back to Sends. `was_on_sends` was false so nothing
    ///    invalidates, and `result` is `Some`, so `wants_fetch` is false.
    ///
    /// The result was a list from before the user left, shown and counted in
    /// the badge as current -- the stale Copy link the refetch policy exists
    /// to prevent, reached through the code meant to prevent it.
    #[test]
    fn a_late_answer_from_the_visit_before_is_dropped_and_the_next_visit_asks_again() {
        let mut fetch = SendFetch::default();

        // 1. Arriving on Sends asks, once.
        assert!(fetch.wants_fetch(true));
        fetch.in_flight = true;
        let tag = fetch.generation();
        assert!(!fetch.wants_fetch(true), "a second thread was allowed to start");

        // 2. Leaving for Cards.
        assert!(should_invalidate_on_leave(true, false));
        fetch.invalidate();
        assert!(fetch.result.is_none());
        assert!(fetch.in_flight, "`invalidate` must not let a second thread start");

        // 3. The thread from step 1 lands, late.
        let stale = vec![SendSummary {
            id: "stale".into(),
            name: "from the visit before".into(),
            access_url: "https://send.bitwarden.com/#/stale".into(),
            deletion_date: at(7),
            is_file: false,
            ..live()
        }];
        assert!(
            !fetch.apply_answer(tag, Ok(stale)),
            "an answer to a question the user has navigated away from was kept"
        );
        assert!(!fetch.in_flight, "`in_flight` latched -- no further fetch can ever start");
        assert!(
            fetch.result.is_none(),
            "the late answer was stored, so the next visit will show it without asking"
        );
        assert_eq!(
            fetch.badge_count(),
            None,
            "the sidebar badge counted a list from a visit the user has left"
        );

        // 4. Returning to Sends. Nothing invalidates on arrival...
        assert!(!should_invalidate_on_leave(false, true));
        // ...and the screen asks again anyway, because the stale answer never
        // landed.
        assert!(
            fetch.wants_fetch(true),
            "returning to Sends did not refetch -- the previous visit's list is on screen"
        );
    }

    /// The other half, so the drop rule cannot be satisfied by dropping
    /// *everything*: an answer to the question actually on screen is kept.
    #[test]
    fn an_answer_tagged_with_the_current_question_is_kept() {
        let mut fetch = SendFetch::default();
        assert!(fetch.wants_fetch(true));
        fetch.in_flight = true;
        let tag = fetch.generation();
        assert!(fetch.apply_answer(tag, Ok(vec![summary("alpha", false, 7)])));
        assert!(!fetch.in_flight);
        assert_eq!(fetch.badge_count(), Some(1));
        assert!(!fetch.wants_fetch(true), "a held list was refetched");
    }

    /// A **failure** is current-or-stale on the same terms. A failed fetch
    /// from a previous visit must not be the failure the next visit shows.
    #[test]
    fn a_late_failure_is_dropped_just_as_a_late_success_is() {
        let mut fetch = SendFetch {
            in_flight: true,
            ..SendFetch::default()
        };
        let tag = fetch.generation();
        fetch.invalidate();
        assert!(!fetch.apply_answer(tag, Err(SendError::Offline)));
        assert!(matches!(
            pane_state(fetch.result.as_ref(), &FixedClock(NOW), &UTC),
            SendPaneState::Loading
        ));
    }

    /// `invalidate` moves the tag. This is the line that makes the "in_flight
    /// is deliberately NOT cleared" comment true rather than merely copied
    /// from `AuxList`.
    #[test]
    fn invalidating_moves_the_generation_so_the_running_thread_is_disowned() {
        let mut fetch = SendFetch::default();
        let before = fetch.generation();
        fetch.invalidate();
        assert_ne!(fetch.generation(), before);
        fetch.invalidate();
        assert_ne!(fetch.generation(), before);
    }

    // -- the refetch policy, driven rather than pinned ---------------------
    //
    // `should_invalidate_on_leave` was already tested as a standalone
    // predicate, and that proved nothing about the frame: the predicate can
    // be right while its answer is thrown away. Measured on `c14afb2`,
    // replacing the frame's `send_fetch.invalidate();` with a `log::trace!`
    // left 2050 lib + 217 bin green with the policy entirely gone. The
    // decision is `note_screen` now -- rule, action and remembering in one
    // place -- so these run it.

    /// **The property, end to end.** Visit, get an answer, leave, come back:
    /// the list must be asked for again rather than redrawn from the last
    /// visit.
    #[test]
    fn leaving_the_sends_screen_and_returning_asks_the_server_again() {
        let mut fetch = SendFetch::default();

        // Visit one: the gate opens, a fetch runs, an answer lands.
        fetch.note_screen(true);
        assert!(fetch.wants_fetch(true), "the first visit did not ask");
        fetch.in_flight = true;
        let tag = fetch.generation();
        assert!(fetch.apply_answer(tag, Ok(vec![summary("alpha", false, 7)])));
        assert!(!fetch.wants_fetch(true), "the held list was refetched mid-visit");

        // Staying on the screen for further frames changes nothing.
        fetch.note_screen(true);
        assert_eq!(fetch.badge_count(), Some(1), "the list was dropped without leaving");

        // Leaving drops it.
        fetch.note_screen(false);
        assert_eq!(
            fetch.badge_count(),
            None,
            "leaving the Sends screen did not drop the list, so the next visit will show a \
             Copy link for a Send that may have been deleted or expired since"
        );

        // Frames spent elsewhere are not repeated leaves, and do not ask.
        fetch.note_screen(false);
        assert!(!fetch.wants_fetch(false), "a fetch was started for a screen that is not up");

        // Returning asks.
        fetch.note_screen(true);
        assert!(
            fetch.wants_fetch(true),
            "returning to Sends did not ask again -- the previous visit's list would be drawn"
        );
    }

    /// **Arriving is not leaving.** A `note_screen` that invalidated on every
    /// transition, or on every frame, would pass the test above and refetch
    /// on the frame after the answer lands -- a `bw` child per frame.
    #[test]
    fn only_the_leaving_edge_drops_the_list() {
        for (was, now) in [(false, false), (false, true), (true, true)] {
            let mut fetch = SendFetch::default();
            fetch.note_screen(was);
            fetch.in_flight = true;
            let tag = fetch.generation();
            assert!(fetch.apply_answer(tag, Ok(vec![summary("alpha", false, 7)])));
            let before = fetch.generation();

            fetch.note_screen(now);

            assert_eq!(
                fetch.badge_count(),
                Some(1),
                "the list was dropped moving from was_selected={was} to {now}, which is not a \
                 leave"
            );
            assert_eq!(
                fetch.generation(),
                before,
                "the generation moved on a transition that is not a leave, which disowns a \
                 fetch that is still the current question"
            );
        }
    }

    /// The leave **bumps the generation**, so a fetch still running from the
    /// visit being left cannot land as though it answered the next one. This
    /// is the same reason `invalidate` bumps it; routing through `note_screen`
    /// must not lose that.
    #[test]
    fn a_fetch_still_running_when_the_user_leaves_is_disowned() {
        let mut fetch = SendFetch::default();
        fetch.note_screen(true);
        fetch.in_flight = true;
        let tag = fetch.generation();

        fetch.note_screen(false);

        assert!(
            !fetch.apply_answer(tag, Ok(vec![summary("alpha", false, 7)])),
            "an answer to the visit the user has left was accepted as the current one"
        );
        fetch.note_screen(true);
        assert!(fetch.wants_fetch(true), "the next visit did not ask");
    }

    /// A window that opens straight onto some other screen has never been on
    /// Sends, so the first frame must not be treated as a leave.
    #[test]
    fn the_first_frame_is_not_a_leave() {
        let mut fetch = SendFetch::default();
        let before = fetch.generation();
        fetch.note_screen(false);
        assert_eq!(fetch.generation(), before);
        assert!(fetch.result.is_none());
    }

}
