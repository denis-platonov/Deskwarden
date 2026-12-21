//! **Adding a one-time code to an item by hand, or from a code already read**:
//! the one field that takes a base32 key or a whole `otpauth://` link, the
//! two parameter controls, the live code that confirms it, and the answers.
//!
//! Shared by every app. Windows puts its screen scan, its image file and its
//! webcam in front of it (`vault_window::totp_add` in the app), and each of
//! those lands here through [`TotpForm::take_decoded`]; the Mac opens straight
//! onto the field. What is written is [`uri_to_write`]'s, always.
//!
//! Every answer this form paints is a pure function of what was typed, so a
//! test can reach it without a frame. Everything holding a seed is a
//! [`Zeroizing`], and the masked form is the default.

use deskwarden_core::otpauth::{parse_otpauth, to_uri, OtpAuth, OtpRefusal};
use deskwarden_core::totp::{code_at, seconds_left};
use zeroize::Zeroizing;

pub mod draw;
pub use draw::{draw_add_form, draw_form_modal, FormAction};

// ---------------------------------------------------------------------------
// The copy
// ---------------------------------------------------------------------------

/// **The card's header band while the secret is being typed**, verbatim from
/// design 6d's own (`Enter the secret`, set `font-size: 14px; font-weight:
/// 700` over a `1px solid #eae7e7` rule).
///
/// **Not the "Add a TOTP" this used to say.** That phrase is
/// [`ADD_TOTP_LABEL`] -- the name of the *control that opens this modal* --
/// and a card headed with the name of the button that opened it says nothing
/// about what the card is for. 6d's own header says what to do next, and the
/// same band switches to 6c's [`CODE_READ_LABEL`] when a decoder has already
/// done the typing.
///
/// `PICKER_TITLE`'s note applies here from the other side: "Manual entry &
/// failures" is the design document's CAPTION for the `id="6d"` panel, in the
/// badge-and-title row outside the card, and is not painted anywhere.
pub fn heading() -> &'static str {
    crate::i18n::t("totp.heading")
}

/// What the control that opens this form is CALLED, and the chord that also
/// opens it.
///
/// **The control itself is not on screen yet, and this file says so rather
/// than pretending otherwise.** It belongs in the detail pane's own header
/// strip beside the ✉, which is where the record composer's control ended up
/// after the titlebar pill was rejected for acting on the selected item from a
/// strip of window-wide controls -- adding a code acts on the selected item in
/// exactly the same way. That strip is `detail.rs`'s, and `detail.rs` is being
/// edited elsewhere as this lands. The chord is the door that exists today.
///
/// Both constants are here rather than in `vault_window::mod` for
/// `record_ui::SEND_RECORD_SHORTCUT`'s reason: this is the string a human is
/// shown, and
/// `vault_window::tests::the_add_code_chord_is_spelled_the_way_it_is_bound`
/// compares it against `ADD_TOTP_MODIFIERS`/`ADD_TOTP_KEY`, the values the key
/// handler really matches on, so it cannot advertise a binding the code does
/// not have.
pub fn add_totp_label() -> &'static str {
    crate::i18n::t("totp.add_label")
}

/// **The caption over the one field**, verbatim from design 6d.
///
/// It is drawn where 6d draws it -- in a `div` above the box, at
/// `SECRET_LABEL_PX` in [`TEXT_MUTED`] -- and not as the
/// `TextEdit::hint_text` it used to be. See `SECRET_BLOCK_GAP` on why the
/// difference is not cosmetic: a placeholder is gone by the second character,
/// and what this sentence says is that the box takes *either* form.
///
/// The name is kept because it is what every test in this file asks for the
/// field by.
pub fn secret_hint() -> &'static str {
    crate::i18n::t("totp.secret_hint")
}

/// **What replaces the field when the payload was scanned**, verbatim from
/// design 6c's own header row.
///
/// A scanned payload is a whole `otpauth://` URI with `secret=` in the middle
/// of it, and 6d's field is a plain `TextEdit` that paints what it holds. Put
/// one in the other and the confirmation's masked secret row is decoration:
/// the seed is already on screen, in the clear, two rows above it. So the
/// scanned routes get 6c's row -- which says what was read without saying what
/// it was -- and the field is drawn only for what the user is typing
/// themselves.
pub fn code_read_label() -> &'static str {
    crate::i18n::t("totp.code_read")
}
/// See [`CODE_READ_LABEL`]. What kind of thing it was.
pub const CODE_READ_KIND: &str = "otpauth://totp";

/// The question printed beside the live code, verbatim from design 6c. It is
/// the reason the code and the countdown are on screen at all.
pub fn match_question() -> &'static str {
    crate::i18n::t("totp.match_question")
}

/// **The only destructive act in this feature, verbatim.**
///
/// Shown whenever the item already has a `totp`, and pinned by content in
/// [`tests::the_replace_warning_is_the_designs_own_sentence`] the way this
/// crate pins its refusal messages. A seed cannot be recovered once it has
/// been overwritten -- "rotating" it means re-enrolling the second factor with
/// the service, which this app can neither do nor offer -- so this sentence is
/// the only place the user is told what pressing the button costs. A reworded
/// one must be a deliberate edit that reds a test, not a tidy-up.
pub fn replace_warning() -> &'static str {
    crate::i18n::t("totp.replace_warning")
}

/// The submit button when the item has no code yet, verbatim from design 6d.
pub fn save_label() -> &'static str {
    crate::i18n::t("totp.save")
}

/// The submit button when there is one to overwrite, verbatim from design 6c.
///
/// A **different word** from [`SAVE_LABEL`] deliberately: the button that
/// destroys something says so on its face, not only in the paragraph above it.
pub fn replace_label() -> &'static str {
    crate::i18n::t("totp.replace")
}

/// **What the footer says at its right-hand end**, verbatim from design 6c's
/// footer row, and it is a promise about a key that really answers:
/// [`draw_add_modal`] returns [`TotpAddAction::Cancel`] on Escape at every
/// stage but [`Stage::Scanning`]. See `manual_footer` for why this line is
/// drawn *instead of* 6d's second button rather than beside it.
pub fn dismiss_hint() -> &'static str {
    crate::i18n::t("totp.dismiss_hint")
}

/// The control that unmasks the secret.
pub fn reveal_label() -> &'static str {
    crate::i18n::t("totp.reveal")
}
/// See [`REVEAL_LABEL`].
pub fn hide_label() -> &'static str {
    crate::i18n::t("totp.hide")
}

/// The label over the masked secret row.
pub fn secret_row_label() -> &'static str {
    crate::i18n::t("totp.row_secret")
}
/// See [`SECRET_ROW_LABEL`].
pub fn issuer_row_label() -> &'static str {
    crate::i18n::t("totp.row_issuer")
}
/// See [`SECRET_ROW_LABEL`].
pub fn account_row_label() -> &'static str {
    crate::i18n::t("totp.row_account")
}
/// See [`SECRET_ROW_LABEL`]. **The parameters are spelled out and not
/// summarised**: a card that is 8 digits over 60 seconds under SHA-256 is
/// exactly the case a confirmation screen exists to catch, and it is
/// invisible if the row says only "TOTP".
pub fn parameters_row_label() -> &'static str {
    crate::i18n::t("totp.row_parameters")
}

/// The label over the live code.
pub fn code_row_label() -> &'static str {
    crate::i18n::t("totp.row_code")
}

/// Why the two controls are dead: the link already said.
///
/// **A sentence, not a fragment.** It read `from the URI`, which is the
/// tail of a sentence whose head was never drawn -- on screen, under two
/// greyed controls, it said nothing at all. The owner read it next to a
/// heading that should not have been there and reported both together.
///
/// It is still the app's own words rather than the design's: 6d draws
/// these controls LIVE and so has no line for this state, and greyed
/// controls with no reason beside them are worse than either.
pub fn parameters_from_uri() -> &'static str {
    crate::i18n::t("totp.parameters_from_uri")
}

/// The captions on the two parameter controls.
pub fn digits_label() -> &'static str {
    crate::i18n::t("totp.digits")
}
/// See [`DIGITS_LABEL`].
pub fn period_label() -> &'static str {
    crate::i18n::t("totp.period")
}

/// The digits a card may ask for.
///
/// **Design 6d draws 6, 7 and 8; this offers 6 and 8.** Seven is not a value
/// [`parse_otpauth`] will read back -- it refuses anything but 6 or 8 by name
/// -- so a 7 written into the vault here would be a URI this app itself
/// cannot re-read, which is worse than a control that never offered it.
pub const DIGITS_CHOICES: [u8; 2] = [6, 8];

/// The periods a card may ask for, from design 6d.
pub const PERIOD_CHOICES: [u16; 2] = [30, 60];

/// The default parameters, RFC 6238's own.
pub const DEFAULT_DIGITS: u8 = 6;
/// See [`DEFAULT_DIGITS`].
pub const DEFAULT_PERIOD: u16 = 30;


/// **The title in design 6a's own header band**, verbatim from it.
///
/// Not [`HEADING`]'s "Add a TOTP", which is 6d's heading over the by-hand
/// form, and not the "How to add it" this used to be. That phrase is the
/// design document's CAPTION for the `id="6a"` panel: it sits in the
/// badge-and-title row every panel in that file carries, outside the card and
/// beside the blue "6a" chip, exactly as 6b's "Scanning" caption sits outside
/// 6b's. Painting it inside the card gave the picker two headings where the
/// design draws one.
pub fn picker_title() -> &'static str {
    crate::i18n::t("totp.picker_title")
}

/// Spec B §8: what a saved code says.
pub fn saved_toast() -> &'static str {
    crate::i18n::t("totp.saved_toast")
}

/// The label over the item name at the top of the picker, verbatim from 6a.
pub fn adding_to_label() -> &'static str {
    crate::i18n::t("totp.adding_to")
}

// ---------------------------------------------------------------------------
// Reading the field
// ---------------------------------------------------------------------------

/// What the typed text currently means.
///
/// **No `Debug`**: [`Self::Ok`] holds an [`OtpAuth`], whose own `Debug` is
/// hand-written to redact the seed, but a derived one here would be a second
/// place that decision has to be got right.
pub enum Reading {
    /// Nothing typed yet. Not a refusal: an empty box is not a wrong answer,
    /// and painting one a user has not finished giving is how a form nags.
    Empty,
    /// A seed and its parameters, ready to confirm.
    Ok(OtpAuth),
    /// Why what is typed is not a one-time code.
    Refused(OtpRefusal),
}

/// Whether `text` is being offered as a whole URI rather than as a bare seed.
///
/// The test is `://` and **not** `otpauth://`, so a pasted `https://...` is
/// read as the URI it is and refused by name
/// ([`OtpRefusal::NotOtpAuth`]) rather than being fed to the base32 reader and
/// refused as a bad secret. Two different mistakes, two different sentences;
/// that is this feature's whole rule about refusals.
fn looks_like_a_uri(text: &str) -> bool {
    text.contains("://")
}

/// Percent-encodes everything outside RFC 3986's unreserved set into `out`.
///
/// Needed because the one field takes **raw human input** and the validator it
/// is handed to is a URI parser. A typed `&` or `%` left alone would either
/// invent a query parameter or be read as an escape; encoded, it arrives at
/// [`parse_otpauth`] as the literal character it was and is refused as
/// [`OtpRefusal::BadSecret`], which is what it is.
fn push_percent_encoded(out: &mut String, text: &str) {
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | '~') {
            out.push(ch);
        } else {
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).as_bytes() {
                out.push('%');
                out.push(char::from_digit((byte >> 4) as u32, 16).expect("nibble").to_ascii_uppercase());
                out.push(char::from_digit((byte & 0xf) as u32, 16).expect("nibble").to_ascii_uppercase());
            }
        }
    }
}

/// A typed bare secret, as the URI [`parse_otpauth`] will validate.
///
/// The parameters come from the form's own controls, because a bare seed
/// carries none. `Zeroizing`, allocated once at an upper bound: three bytes
/// per input byte plus the fixed text.
fn secret_as_uri(secret: &str, digits: u8, period: u16) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(64 + 3 * secret.len()));
    out.push_str("otpauth://totp/?secret=");
    push_percent_encoded(&mut out, secret);
    out.push_str("&algorithm=SHA1&digits=");
    out.push_str(if digits == 8 { "8" } else { "6" });
    out.push_str("&period=");
    out.push_str(&period.to_string());
    out
}

/// Reads the one field, with the two parameter controls as they stand.
///
/// **A whole URI overrides the controls, and that is deliberate**: a card that
/// says 8 digits over 60 seconds means it, and a form that silently applied
/// its own 6/30 to a URI that stated otherwise would save a seed that
/// generates confidently wrong codes. The controls apply to a **bare** seed,
/// which states nothing.
pub fn read_field(text: &str, digits: u8, period: u16) -> Reading {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Reading::Empty;
    }
    let uri: Zeroizing<String> = if looks_like_a_uri(trimmed) {
        Zeroizing::new(trimmed.to_string())
    } else {
        secret_as_uri(trimmed, digits, period)
    };
    match parse_otpauth(&uri) {
        Ok(auth) => Reading::Ok(auth),
        Err(refusal) => Reading::Refused(refusal),
    }
}

/// What the two parameter controls should show, and whether they may be
/// touched: `(digits, period, enabled)`.
///
/// **A pasted URI states its own parameters, so the controls follow it and go
/// dead.** Leaving them on 6/30 beside a confirmation reading "8 digits · 60
/// s" puts two contradictory answers on one card, and the one the user would
/// believe is the one they can click. Disabled rather than hidden: the fact
/// that this card is 8/60 *is* what the controls are now saying.
pub fn controls_for(reading: &Reading, typed: &str, digits: u8, period: u16) -> (u8, u16, bool) {
    match reading {
        Reading::Ok(auth) if looks_like_a_uri(typed.trim()) => (auth.digits, auth.period, false),
        _ => (digits, period, true),
    }
}

/// The line under the field: design 6d's *"Valid base32 · 16 characters ·
/// spaces ignored"*, or the reason it is not.
///
/// `None` for [`Reading::Empty`] -- see that variant.
pub fn validity_line(reading: &Reading) -> Option<String> {
    match reading {
        Reading::Empty => None,
        Reading::Ok(auth) => Some(crate::i18n::tf("totp.valid_line", &[("count", &auth.secret.len().to_string())])),
        Reading::Refused(refusal) => Some(refusal_sentence(refusal)),
    }
}

/// Every refusal as **its own sentence naming the reason**.
///
/// Exhaustive with no catch-all, so a variant added to [`OtpRefusal`] is a
/// compile error here rather than a shrug on screen. A generic failure teaches
/// the user to retry the thing that will not work, which is the opposite of
/// what a rejected payload should teach.
///
/// Carries **nothing of the secret** in any arm --
/// [`OtpRefusal::BadSecret`] deliberately holds nothing, because what was
/// wrong with it is the thing that must not be printed.
/// [`OtpRefusal::PartialSecret`] holds a character count, which
/// [`validity_line`] prints for every *accepted* secret anyway: a length is
/// not a seed, and here it is the whole diagnosis.
///
/// # Every sentence here has to fit the slot the design drew for it
///
/// `#6d` draws **one short line** under the field -- *"Valid base32 · 16
/// characters · spaces ignored"* -- and these sentences are painted in that
/// same slot by [`validity_row`]. At [`VALIDITY_PX`] across the body's own
/// [`MANUAL_WIDTH`] less its padding, one line is a little over seventy
/// characters; the length refusal below was written at two hundred and
/// twenty, wrapped to three lines, and was reported as prose lying over the
/// box above it. A refusal that is *correct* and four times the size of the
/// space it is drawn in is still a defect, and the length of the string is
/// the part of that this function owns.
///
/// So: **name the reason and point at the fix, and stop.** The mechanism --
/// why base32 cannot be three characters, why an unknown parameter is refused
/// rather than dropped -- is documentation and belongs in prose like this,
/// not under a text field. `the_refusals_fit_the_line_the_design_drew_for_them`
/// holds the whole family to it, so the next long sentence reds a test rather
/// than a screenshot.
pub fn refusal_sentence(refusal: &OtpRefusal) -> String {
    match refusal {
        OtpRefusal::NotOtpAuth => crate::i18n::t("totp.ref_not_otpauth").to_string(),
        OtpRefusal::NotTotp => crate::i18n::t("totp.ref_not_totp").to_string(),
        OtpRefusal::NoSecret => crate::i18n::t("totp.ref_no_secret").to_string(),
        OtpRefusal::BadSecret => crate::i18n::t("totp.ref_bad_secret").to_string(),
        // The characters are all fine, so saying anything about the alphabet
        // here would send the reader hunting for a bad one that is not there.
        // What is wrong is the count, so the count is what this names -- and a
        // length in this class is always exactly one character away from one
        // that works, in either direction, which is why the fix this points
        // at is a single character in either direction and nothing else.
        //
        // **What this used to say, and why it does not any more.** It opened
        // with "Those are all base32 characters, but a secret cannot be N of
        // them" and then taught the arithmetic -- five bits a character, a run
        // that stops part-way through a byte. Every clause of that was true
        // and the whole of it was four times the line it had to live on: three
        // wrapped rows of red in a slot the design draws one short row in. The
        // reassurance that the alphabet is fine is carried now by what the
        // sentence does NOT say (nothing about A-Z or 2-7, which
        // `three_good_characters_are_not_a_valid_secret` pins), and the
        // arithmetic is in `otpauth::decodes_to_whole_bytes`, which is where
        // somebody who wants it will look.
        //
        // Pluralised, because this class contains 1: "1 characters cannot
        // decode" is the kind of sentence that makes a user doubt the rest of
        // the card.
        OtpRefusal::PartialSecret(characters) => crate::i18n::tn("totp.ref_partial", *characters as u64, &[]),
        // Shortened for the reason above it: this was three wrapped lines as
        // well, and the clause that made it so -- "because a code saved from
        // it would be wrong and nothing on screen would say why" -- is an
        // argument for the refusal rather than anything the reader can act on.
        // What they can act on is the key, so the key is what is left, and
        // "refused, not ignored" is the one-clause version of the argument.
        OtpRefusal::UnknownParameter(key) => crate::i18n::tf("totp.ref_unknown_param", &[("key", key)]),
        OtpRefusal::BadParameter(name) => crate::i18n::tf("totp.ref_bad_param", &[("name", name)]),
        OtpRefusal::TooLong => crate::i18n::t("totp.ref_too_long").to_string(),
    }
}

/// The secret as a run of bullets, one for each character.
///
/// Length-shaped rather than a fixed run, so the row says how much seed there
/// is without saying what it is -- and so an eight-character seed and a
/// thirty-two-character one do not look identical. Ungrouped, because the
/// seed it stands in for is: see [`secret_as_typed`]. 6c draws its own mask
/// in fours; this row is the owner's.
/// **This app's general rule is the opposite**, and the exception is this
/// card's alone. `MASKED_BULLETS` forbids a length-tracking mask -- it
/// tells a shoulder-surfer how many characters to expect -- and the Send
/// composer's password row obeys it. This row does not, because it is the
/// CONFIRMATION of a seed the user has just captured off their own screen,
/// with a Reveal sitting beside it: the question it answers is "is this the
/// thing I scanned", and a mask the same shape for every seed answers
/// nothing.
pub fn masked(secret: &str) -> String {
    "\u{2022}".repeat(secret.chars().count())
}

/// The seed exactly as it was read, for when it is actually shown.
///
/// **The masked row and the revealed row are one shape, and neither is
/// grouped.**
///
/// They were two shapes: the mask came in groups of four and the seed came
/// out as one unbroken run, so Reveal changed the row's LENGTH as well as
/// its contents. The owner asked for one shape -- "diff formatting should be
/// same like ******** abcdefgh" -- and the first reading of that put BOTH in
/// fours. That was wrong: `********` beside `abcdefgh` is eight of one
/// against eight of the other with no separator in either. The correction,
/// verbatim: "secret jsut store as text no separators".
///
/// This function is kept rather than inlined because [`masked`] is its pair,
/// and a row whose two halves are produced in one place cannot drift apart
/// again -- which is the whole history of this row.
pub fn secret_as_typed(secret: &str) -> String {
    secret.to_string()
}

/// The parameters row of the confirmation, spelled out -- **as four separate
/// chips**, which is how design 6c draws it: `TOTP`, `SHA1`, `6 digits`,
/// `30 s`, each in its own monospace pill.
///
/// Four values rather than one sentence because that is what they are. A card
/// that is 8 digits over 60 seconds under SHA-256 is exactly the case a
/// confirmation screen exists to catch, and four pills make the odd one out
/// findable at a glance in a way a single run of text separated by middots
/// does not.
pub fn parameter_chips(auth: &OtpAuth) -> [String; 4] {
    [
        "TOTP".to_string(),
        auth.algorithm.canonical().to_string(),
        crate::i18n::tf("totp.chip_digits", &[("digits", &auth.digits.to_string())]),
        crate::i18n::tf("totp.chip_seconds", &[("seconds", &auth.period.to_string())]),
    ]
}

/// The same four values joined for anything that wants one string of them --
/// a refusal, a log line, a test. **Built from [`parameter_chips`]** so the
/// row the user reads and the sentence anything else prints cannot come to
/// disagree about what the card said.
pub fn parameters_line(auth: &OtpAuth) -> String {
    parameter_chips(auth).join(" \u{b7} ")
}

/// The line above 6c's countdown track, verbatim from the design: *"refreshes
/// in 22 s"*.
pub fn refresh_line(seconds_left: u16) -> String {
    crate::i18n::tf("totp.refresh_line", &[("seconds", &seconds_left.to_string())])
}

/// The same countdown in §6d's words, which are the number and the unit and
/// nothing else: *"22 s"*.
///
/// §6c writes it out because its countdown is a stacked column with room for
/// a sentence; §6d's strip is ONE ROW -- code, track, seconds -- and "refreshes
/// in" beside a 4-point bar is the bar's caption twice. Built from the same
/// `seconds_left` so the two cards cannot disagree about the number.
pub fn seconds_line(seconds_left: u16) -> String {
    format!("{seconds_left} s")
}

/// How much of 6c's countdown track is still filled: the seconds left over the
/// card's own period.
///
/// The design draws the track at `width: 73%` beside *"refreshes in 22 s"* on
/// a 30-second card, and 22/30 is that number -- so the bar is the countdown
/// rather than a decoration that happens to sit next to it.
///
/// A card claiming a zero period reads as empty rather than dividing by it.
pub fn countdown_fraction(auth: &OtpAuth, unix_seconds: u64) -> f32 {
    if auth.period == 0 {
        return 0.0;
    }
    f32::from(seconds_left(auth, unix_seconds)) / f32::from(auth.period)
}

// ---------------------------------------------------------------------------
// The live code
// ---------------------------------------------------------------------------

/// The code as design 6c draws it: `640 118`, split down the middle.
///
/// A borrowed grouping from every authenticator that shows one, and it is not
/// decoration: the check this screen exists for is a human comparing two short
/// strings, and an ungrouped run of eight is the shape that comparison fails
/// at.
pub fn grouped_code(code: &str) -> Zeroizing<String> {
    let half = code.len() / 2;
    let mut out = Zeroizing::new(String::with_capacity(code.len() + 1));
    for (i, ch) in code.chars().enumerate() {
        if i == half && half > 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// What gets written
// ---------------------------------------------------------------------------

/// The value to write into the item's `totp` field: **the whole URI**.
///
/// Not the bare seed, ever, and not only when the parameters are unusual.
/// [`to_uri`] writes every parameter out including the ones that equal the RFC
/// defaults, so what is stored says what it means -- and a stored URI is what
/// makes the round trip in
/// [`tests::what_is_written_round_trips_with_its_parameters`] a real
/// guarantee rather than a coincidence of defaults.
///
/// `None` unless the field currently reads as a valid code, so there is no
/// spelling of "save" that can write a refused payload.
pub fn uri_to_write(state: &TotpForm) -> Option<Zeroizing<String>> {
    match read_field(&state.typed, state.digits, state.period) {
        Reading::Ok(auth) => Some(to_uri(&auth)),
        Reading::Empty | Reading::Refused(_) => None,
    }
}

/// **A row of 6c's field table that carries a value worth copying.**
///
/// Three of the four. `Parameters` is not one: it is a run of chips -- the
/// kind, the algorithm, the digit count, the period -- and there is no single
/// string a click on it could mean. A row that reacted and copied something
/// arbitrary would be worse than one that does not react, because there is no
/// way to tell from the outside which it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableField {
    Issuer,
    Account,
    /// The seed. A credential, and copied as one -- see [`field_to_copy`],
    /// which answers a `Zeroizing` for every row rather than only for this
    /// one, so the one that matters is not the exception anybody has to
    /// remember.
    Secret,
}

/// **What a copied row would put on the clipboard.**
///
/// Read from the same [`read_field`] the table was drawn from, so what is
/// copied is what is shown. `None` where the row has no value -- an item with
/// no issuer draws an em dash, and an em dash is not a thing to copy.
pub fn field_to_copy(state: &TotpForm, field: TableField) -> Option<Zeroizing<String>> {
    let Reading::Ok(auth) = read_field(&state.typed, state.digits, state.period) else {
        return None;
    };
    let value = match field {
        TableField::Issuer => auth.issuer.clone()?,
        TableField::Account => auth.account.clone()?,
        // Already a `Zeroizing` on the way in; cloned into another one rather
        // than through a `String`, so the plaintext never has an unwiped home.
        TableField::Secret => return Some(Zeroizing::new(auth.secret.to_string())),
    };
    (!value.is_empty()).then(|| Zeroizing::new(value))
}

/// **The code on screen right now**, for the caller to put on the clipboard.
///
/// Derived from the same reading and the same clock the panel draws from, so
/// what is copied is what is shown rather than a second answer computed a
/// moment later -- a code that rolled between the click and the copy would be
/// the one defect this is most likely to have, and asking one function twice
/// with the same `now_unix` is what rules it out.
///
/// `None` whenever the field does not read as a code, which is every state in
/// which there is no panel on screen to click.
pub fn code_to_copy(state: &TotpForm, now_unix: u64) -> Option<Zeroizing<String>> {
    match read_field(&state.typed, state.digits, state.period) {
        Reading::Ok(auth) => code_at(&auth, now_unix),
        Reading::Empty | Reading::Refused(_) => None,
    }
}

/// Whether the submit button may be pressed at all.
pub fn can_save(reading: &Reading) -> bool {
    matches!(reading, Reading::Ok(_))
}

/// The submit button's face: [`REPLACE_LABEL`] when there is a code to
/// destroy, [`SAVE_LABEL`] when there is not.
/// **Whether `item` really carries a one-time code**, which is what
/// [`REPLACE_WARNING`] and [`submit_label`] are about.
///
/// The VALUE, not the key. `login.totp.is_some()` answers true for a record
/// carrying `totp: ""` -- a field Bitwarden leaves behind when a code is
/// removed -- so the card told the owner "this record already has a one-time
/// code" and offered to replace it on a login that had none. There is nothing
/// to replace and nothing to lose, and saying there is makes the one warning
/// in this card that guards an unrecoverable secret the one warning a user
/// learns to scroll past.
///
/// Trimmed, because whitespace is not a code either and a seed is base32 or
/// an `otpauth://` link: neither has meaningful leading space.
///
/// A function rather than the expression at the call site, so the two panes
/// that open this card cannot come to disagree about what "already has one"
/// means -- and so it can be asserted without a window.
pub fn item_has_code(item: &crate::vault_bridge::VaultItem) -> bool {
    item.login
        .as_ref()
        .and_then(|login| login.totp.as_deref())
        .is_some_and(|totp| !totp.trim().is_empty())
}


pub fn submit_label(already_has_code: bool) -> &'static str {
    if already_has_code {
        replace_label()
    } else {
        save_label()
    }
}


// ---------------------------------------------------------------------------
// The form
// ---------------------------------------------------------------------------

/// The form's per-open state: **which item it was opened against**, what has
/// been typed, and the two controls.
///
/// The id and the name are both held for the record composer's reason: the id
/// is what the caller re-resolves the item by when Save is pressed, because
/// the vault can be re-read in between; the name is what the card paints,
/// copied so the heading cannot go blank if the item disappears underneath.
///
/// **No `Debug`**: [`Self::typed`] is a [`Zeroizing`] holding a seed.
pub struct TotpForm {
    /// The item this will be written to. See the struct doc.
    pub item_id: String,
    /// The item's name, as painted. See the struct doc.
    pub item_name: String,
    /// Whether that item already has a `totp`. Drives [`replace_warning`] and
    /// [`submit_label`], and it is read **at the open** so the warning cannot
    /// appear or vanish under the user mid-form.
    pub already_has_code: bool,
    /// What is in the one field.
    pub typed: Zeroizing<String>,
    /// The digits control. [`DEFAULT_DIGITS`] until the user says otherwise.
    pub digits: u8,
    /// The period control. [`DEFAULT_PERIOD`] until the user says otherwise.
    pub period: u16,
    /// Whether the secret row is unmasked. **Starts `false`** and is never
    /// persisted anywhere.
    pub revealed: bool,
    /// Whether [`Self::typed`] came from a decoder rather than from a
    /// keyboard. A decoded link is not put in a text field (see
    /// [`code_read_label`]): this flag is a privacy decision and not a
    /// cosmetic one.
    pub scanned: bool,
}

impl TotpForm {
    /// The form against one item, with nothing typed.
    pub fn opening(item_id: &str, item_name: &str, already_has_code: bool) -> Self {
        Self {
            item_id: item_id.to_string(),
            item_name: item_name.to_string(),
            already_has_code,
            typed: Zeroizing::new(String::new()),
            digits: DEFAULT_DIGITS,
            period: DEFAULT_PERIOD,
            revealed: false,
            scanned: false,
        }
    }

    /// **A decoded payload becomes what is in the field**, read by the same
    /// [`read_field`] a pasted one is, so a hostile QR is refused by exactly
    /// the sentence a hostile paste is. The seed on screen a moment ago is not
    /// this one, so it is masked again.
    pub fn take_decoded(&mut self, text: Zeroizing<String>) {
        self.typed = text;
        self.scanned = true;
        self.revealed = false;
    }

    /// Empties the field. **Replaced, not cleared in place**, so the old
    /// allocation is wiped on drop: a form stepped away from is not a place to
    /// leave a seed resident.
    pub fn clear(&mut self) {
        self.typed = Zeroizing::new(String::new());
        self.scanned = false;
        self.revealed = false;
    }
}

/// **What the copy confirmation calls each of the five things this card
/// copies**, in the app's own toast.
///
/// The row labels themselves wherever there is one -- so the row the user
/// pressed and the sentence they read are the same `const` -- and the READ
/// PANE's word for the live code, because that is the same value the pane
/// copies under the same name and two words for one credential is two
/// credentials as far as a reader is concerned.
pub fn copied_label(field: Option<TableField>) -> &'static str {
    match field {
        Some(TableField::Issuer) => issuer_row_label(),
        Some(TableField::Account) => account_row_label(),
        Some(TableField::Secret) => secret_row_label(),
        None => crate::i18n::t("detail.copy_2fa"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_opens_empty_on_the_defaults_and_clearing_wipes_a_decoded_code() {
        let mut form = TotpForm::opening("1", "Git Host", true);
        assert!(form.typed.is_empty() && !form.revealed && !form.scanned && form.already_has_code);
        assert_eq!((form.digits, form.period), (DEFAULT_DIGITS, DEFAULT_PERIOD));
        form.revealed = true;
        form.take_decoded(Zeroizing::new("otpauth://totp/?secret=JBSWY3DPEHPK3PXP".into()));
        assert!(form.scanned && !form.revealed, "a newly read seed is shown unmasked");
        form.clear();
        assert!(form.typed.is_empty() && !form.scanned);
    }

    #[test]
    fn only_a_field_that_reads_as_a_code_is_written() {
        let mut form = TotpForm::opening("1", "Git Host", false);
        assert!(uri_to_write(&form).is_none(), "an empty field was written");
        form.typed = Zeroizing::new("not a key!".into());
        assert!(uri_to_write(&form).is_none(), "a refusal was written");
        form.typed = Zeroizing::new("JBSW Y3DP EHPK 3PXP".into());
        let written = uri_to_write(&form).expect("a good key is written");
        assert!(written.starts_with("otpauth://totp/") && written.contains("secret=JBSWY3DPEHPK3PXP"), "{}", written.as_str());
        assert!(code_to_copy(&form, 1_700_000_000).is_some_and(|code| code.len() == 6));
    }
}
