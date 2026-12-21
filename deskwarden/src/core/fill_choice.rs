//! What a login offers to type, and the plan for typing the one the user chose.

use crate::item_facts::sequence_for;
use crate::key_plan::{self as sequence, Plan};
use crate::key_sequence;
use crate::vault_bridge::VaultItem;

/// What the user asked to be typed. Never persisted; never leaves a fill.
///
/// One screen may want an email only (an SSO stop), the next a username and a
/// password together, a third nothing but a one-time code. The overlay asks
/// *what* to type rather than guessing, and this is the answer it carries.
///
/// **No `Email` row exists, deliberately.** Bitwarden's login object has no
/// email field; the SSO case wants `login.username`, which *is* the address.
/// Inventing a row for a field that is not on the wire would be a row that can
/// never resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FillChoice {
    /// The existing default fill: UI Automation's named-field fill first,
    /// `SendInput` username-Tab-password second.
    ///
    /// **Not `parse(DEFAULT_SEQUENCE)`**, for exactly the reason
    /// [`FillAction::Default`] is not: UI Automation fills named fields and a
    /// sequence types at focus, and collapsing the two would delete the UI
    /// Automation path for every item in every existing vault.
    UserTabPass,
    /// One field, alone, through the sequence runner.
    Just(key_sequence::FieldRef),
    /// The item's own stored auto-type sequence.
    Saved,
}

impl FillChoice {
    /// The overlay's row label.
    ///
    /// [`Self::Just`] defers to [`key_sequence::FieldRef::label`] rather than
    /// restating it, so a field renamed there cannot end up named two
    /// different things in two different parts of this UI.
    pub fn label(&self) -> String {
        match self {
            Self::UserTabPass => crate::i18n::t("picker.send_all").to_string(),
            Self::Just(field) => field.label(),
            Self::Saved => crate::i18n::t("picker.send_sequence").to_string(),
        }
    }
}

/// The rows to offer for **this item**, in the order they are shown.
///
/// Pure and presence-only: it asks whether a value is there, never what it is,
/// so building the overlay's rows reads no secret. The presence question
/// itself is [`key_sequence::field_palette`]'s, reused rather than restated --
/// it already answers "what does this item have" and is already tested.
///
/// **An item with a stored sequence offers that sequence first, and every
/// value it has beneath it.** It used to offer the sequence and nothing else,
/// on the argument that the user wrote it because the generic rows were not
/// what that app wanted. But a sequence is saved with ONE app's binding, and
/// the same record is offered on screens it was not written for -- the account
/// picker in a browser tab, the remembered record on a second sign-in step --
/// where it hid the username, the password and the one-time code entirely.
/// The owner: "it only shows sequence now but it should show all of values
/// for the record". First, so the row Enter takes on the matched app's own
/// card is still the sequence written for it.
///
/// **Custom `{S:Field}` rows are deliberately absent.** An item may carry any
/// number of custom fields, and an unbounded row count is a geometry hazard
/// for a fixed-size overlay; the sequence builder already covers them. That
/// cap is what makes this list at most five rows long, by construction --
/// one fewer than `prompt_card::ROW_CAP`, so the remembered record's
/// card has room for its way back under all of them.
pub fn fill_choices(item: &VaultItem) -> Vec<FillChoice> {
    let palette = key_sequence::field_palette(item);
    let has = |field: key_sequence::FieldRef| palette.contains(&field);
    let username = has(key_sequence::FieldRef::Username);
    let password = has(key_sequence::FieldRef::Password);

    let mut out = Vec::new();
    if !sequence_for(item).is_empty() {
        out.push(FillChoice::Saved);
    }
    if username && password {
        // First, because it is what the overwhelming majority of screens
        // want; the single-field rows below exist for the ones that do not.
        out.push(FillChoice::UserTabPass);
    }
    if username {
        out.push(FillChoice::Just(key_sequence::FieldRef::Username));
    }
    if password {
        out.push(FillChoice::Just(key_sequence::FieldRef::Password));
    }
    if has(key_sequence::FieldRef::Totp) {
        out.push(FillChoice::Just(key_sequence::FieldRef::Totp));
    }
    out
}

/// Whether **this choice** needs an HTTP round-trip for a one-time code.
///
/// Separate from [`fill_action`] because it is the one question that cannot be
/// answered purely: the answer decides whether a request happens.
///
/// This takes the *choice*, not just the item, and that is the whole point of
/// it. `app::sequence_needs_a_one_time_code` inspects only the **stored
/// sequence**, so it answers `false` for [`FillChoice::Just`] of
/// [`key_sequence::FieldRef::Totp`] on an item whose sequence has no
/// `{TOTP}` -- and the one-time-code row would then be shown, be clickable,
/// and refuse with `Refusal::Unresolved` every single time.
pub fn needs_a_one_time_code(item: &VaultItem, choice: &FillChoice) -> bool {
    match choice {
        FillChoice::Just(key_sequence::FieldRef::Totp) => true,
        FillChoice::Just(_) | FillChoice::UserTabPass => false,
        FillChoice::Saved => key_sequence::parse(&sequence_for(item))
            .iter()
            .any(|t| matches!(t, key_sequence::Token::Field(key_sequence::FieldRef::Totp))),
    }
}

/// What a fill will actually do.
#[derive(Debug)]
pub enum FillAction {
    /// This item stores no sequence, so the fill is **exactly** what it has
    /// always been: UI Automation's named-field fill, falling back to
    /// username-Tab-password through `SendInput`.
    ///
    /// Not `Sequence(plan_of(DEFAULT_SEQUENCE))`, even though
    /// [`key_sequence::DEFAULT_SEQUENCE`] says that is what the fallback
    /// types. See `injector::Injector::fill_sequence` for why the two
    /// are different acts and collapsing them would delete the UI Automation
    /// path for every item in every existing vault.
    Default,
    /// This item stores a sequence, and it planned.
    Sequence(sequence::Plan),
}

/// **The whole of the sequence-versus-default decision, as a pure function.**
///
/// Takes the item and the one value that cannot be read off it (the current
/// one-time code) and answers what to do, with no cache, no injector and no
/// window -- so every branch is reachable from a unit test. The alternative,
/// which this crate has been bitten by ten commits running, is a decision made
/// inside `app::fill_from_vault`, which nothing can call.
/// **`choice` is what the user asked for, and it is not a hint.**
/// [`FillChoice::UserTabPass`] answers [`FillAction::Default`], and answers it
/// *before* anything is parsed or planned. It is emphatically **not**
/// `plan(parse(DEFAULT_SEQUENCE))`, even though [`key_sequence::DEFAULT_SEQUENCE`]
/// spells out what the fallback types: `FillAction::Default` tries UI
/// Automation's named-field fill first and only then falls back to `SendInput`,
/// while a plan types at whatever happens to have focus. Collapsing the two
/// reads as a simplification and would silently delete the UI Automation path
/// for every item in every existing vault. See [`FillAction::Default`]'s own
/// doc and `injector::Injector::fill_sequence`.
///
/// [`FillChoice::Just`] goes through the *same* runner as a stored sequence --
/// [`key_sequence::render`] of that one field, then [`key_sequence::parse`],
/// then [`sequence::plan`] -- rather than constructing a [`sequence::Plan`] by
/// hand. A hand-built plan would not get the runner's rate, its literal
/// escaping or its `Unresolved` refusal, so a field that cannot resolve would
/// type nothing where it should have refused.
///
/// [`FillChoice::Saved`] is exactly what this function did before it took a
/// choice at all, the empty-sequence fallback to `Default` included. That is
/// why it is the choice `main.rs`'s hotkey path names: it has no overlay
/// answer of its own to forward, so `Saved` is the only spelling there that
/// preserves what the hotkey has always done. `handle_match` forwards the
/// user's answer instead, which as of step 5 is deliberately not
/// behaviour-preserving. `app::fill_call_site_tests` holds each file to its
/// own rule.
///
/// **What is NOT pinned, stated plainly.** The `UserTabPass` arm returns
/// before the parse, and that ordering is deliberate for the reason above --
/// but nothing here can catch it being lost. Rewriting the arm as
/// `FillChoice::UserTabPass => String::new(),` and letting it fall through to
/// the `stored.is_empty()` fallback was measured to leave the whole suite
/// green, because it is genuinely behaviour-identical: both routes answer
/// `FillAction::Default`. Nothing ships broken by that spelling; it simply is
/// not a distinction any test in this crate can see, so do not read the
/// guards named above as pinning it. What they pin is that `UserTabPass`
/// answers `Default` **and not a planned `DEFAULT_SEQUENCE`**, which is the
/// difference that costs users the UI Automation path.
pub fn fill_action(
    item: &VaultItem,
    totp: Option<&str>,
    choice: &FillChoice,
) -> Result<FillAction, sequence::Refusal> {
    let stored = match choice {
        // Returns before the parse, deliberately. See the doc above.
        FillChoice::UserTabPass => return Ok(FillAction::Default),
        FillChoice::Just(field) => {
            key_sequence::render(&[key_sequence::Token::Field(field.clone())])
        }
        FillChoice::Saved => sequence_for(item),
    };
    if stored.is_empty() {
        return Ok(FillAction::Default);
    }
    let login = item.login.as_ref();
    let username = login.and_then(|l| l.username.as_deref()).unwrap_or("");
    let password = login.and_then(|l| l.password.as_deref()).map(|p| p.as_str()).unwrap_or("");
    let values = sequence::Resolved {
        username,
        password,
        totp,
        custom: key_sequence::custom_pairs(item),
    };
    sequence::plan(&key_sequence::parse(&stored), &values).map(FillAction::Sequence)
}

/// **The sequence template the default fill is, spelled out.**
///
/// [`crate::key_sequence::DEFAULT_SEQUENCE`] is `{USERNAME}{TAB}{PASSWORD}`
/// and that is what a fill with both credentials types. The two elisions are
/// not a shortcut, they are the only way to keep the old behaviour: the old
/// body called `type_text(user)` unconditionally, and typing an **empty**
/// string sends no keystrokes -- whereas [`sequence::plan`] refuses a
/// `{USERNAME}` it cannot resolve with [`sequence::Refusal::Unresolved`]. Left
/// in, a login that stores only a password -- which the vault permits, and
/// which filled perfectly well yesterday -- would stop filling at all.
///
/// **The `{TAB}` is never elided, including when both are empty.** It looks
/// like a case worth tidying and it is not ours to tidy: `fill_via_send_input`
/// pressed Tab between two `type_text` calls with no reference to whether
/// either had anything to type, so a password-only item has always had a Tab
/// pressed *before* its password. That may well be wrong, but this change is
/// about bounding the gap between foreground checks, and quietly deleting a
/// keystroke from every password-only fill on the way past is exactly the kind
/// of unrelated behaviour change a security fix must not smuggle in. It is
/// recorded, not fixed.
///
/// A template and not a plan: the string returned here holds placeholders and
/// never a secret. The one copy of the password is made by [`sequence::plan`],
/// into a [`Plan`], which wipes it.
pub fn default_sequence_for(user: &str, pass: &str) -> String {
    let mut template = String::new();
    if !user.is_empty() {
        template.push_str("{USERNAME}");
    }
    template.push_str("{TAB}");
    if !pass.is_empty() {
        template.push_str("{PASSWORD}");
    }
    template
}

/// The default fill as a [`Plan`], so it runs through the same machinery a
/// stored sequence does.
///
/// Built by parsing a template and planning it rather than by assembling
/// [`sequence::Step`]s here, so that the [`MAX_BURST`](sequence::MAX_BURST)
/// chunking, the UTF-16 projection, the [`MIN_RATE`](sequence::MIN_RATE) floor
/// and the [`MAX_SEQUENCE`](sequence::MAX_SEQUENCE) bound are the *same*
/// tested code and not a second implementation of each that has to be kept in
/// step.
pub fn default_plan(user: &str, pass: &str) -> Result<Plan, String> {
    sequence::plan(
        &crate::key_sequence::parse(&default_sequence_for(user, pass)),
        &sequence::Resolved { username: user, password: pass, totp: None, custom: vec![] },
    )
    .map_err(|refusal| refusal.message())
}
