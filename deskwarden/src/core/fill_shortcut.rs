//! The five global fill shortcuts: which they are, the order they are listed
//! in, and the word for each. What one of them types is the app's
//! `app::ShortcutChoice`; which keys it answers to is the settings'.

/// **Which global shortcut was pressed**, and therefore which
/// [`FillChoice`] is fired at the matched item.
///
/// # Why this is here and not in `hotkey`
///
/// `hotkey` owns `RegisterHotKey` and nothing else: whether a chord could be
/// claimed, whether it is still claimed, and which id a press arrives under.
/// **What a press MEANS is a fill question**, and every other fill question in
/// this app is answered in this file -- [`FillChoice`] is here, [`Trigger`] is
/// here (and is itself about this very chord), and [`fill_choices`] is here.
/// Putting the routing beside the thing it routes to is what stops a fifth
/// shortcut being added with a fill path of its own.
///
/// # Four of the five are new; the fifth is not, and that is the design
///
/// [`Self::Picker`] is `CTRL+ALT+B` and behaves exactly as it always has. The
/// other four are the same press against a *narrower* answer: one field, or
/// the item's own stored sequence, typed at the item Deskwarden has already
/// matched to the window in front of the user -- no overlay, no picker, no
/// row to click.
///
/// **[`Self::Picker`] and [`Self::Sequence`] resolve to the same
/// [`FillChoice`], and they are still two shortcuts.** The picker chord has
/// always typed the stored sequence at an *armed* item (see `main`'s hotkey
/// branch and `every_fill_call_site_passes_the_preserving_choice`), so there
/// is nothing to invent for it. Where they part is the case with nothing
/// armed, which is [`Self::opens_a_card_with_nothing_matched`]: the picker
/// chord asks Deskwarden about the window in front of the user and gets a
/// card; a direct action has no item to act on and does not manufacture one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillShortcut {
    /// `CTRL+ALT+B`, unchanged: fill the armed item, or -- with nothing armed
    /// -- ask about the window in front of the user.
    Picker,
    /// Type the matched item's username, alone.
    Username,
    /// Type the matched item's password, alone.
    Password,
    /// Type the matched item's one-time code, alone.
    Totp,
    /// Type the matched item's own stored auto-type sequence.
    Sequence,
}

impl FillShortcut {
    /// The nav order, the settings order, and the order the Shortcuts page
    /// draws its rows in -- one list, so the five cannot be listed in three
    /// orders in three files.
    ///
    /// The picker first because it is the one that already existed and the one
    /// a reader is looking for; then the three fields in the order
    /// [`fill_choices`] offers them (username, password, one-time code), so a
    /// user who has seen the overlay finds the page in the order they know;
    /// then the stored sequence, which is the item-specific one and the odd one
    /// out.
    pub const ALL: [FillShortcut; 5] = [
        FillShortcut::Picker,
        FillShortcut::Username,
        FillShortcut::Password,
        FillShortcut::Totp,
        FillShortcut::Sequence,
    ];

    /// `ALL.len()`, as a `const` so that arrays elsewhere can be sized by it.
    pub const COUNT: usize = Self::ALL.len();

    /// This shortcut's slot in every five-long array in this app: the settings
    /// record, the registrations, the published statuses, the page's rows.
    ///
    /// Derived from [`Self::ALL`] rather than written out as a second `match`,
    /// which is how the order in one of those arrays comes to disagree with
    /// the order in another.
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|which| *which == self)
            // Unreachable: `ALL` is this enum's own variants. A `match`-free
            // lookup is worth the arm.
            .unwrap_or(0)
    }

    /// **Whether pressing this with NOTHING matched puts something on the
    /// screen.**
    ///
    /// True for [`Self::Picker`] alone, and this is the one behavioural
    /// difference between it and the four direct actions.
    ///
    /// # What the picker does, and why the four must not
    ///
    /// With no item armed, `CTRL+ALT+B` dispatches the foreground window
    /// through the one dispatcher with [`Trigger::Hotkey`], and
    /// [`disposition`] answers `Open::NoMatch` (or `Open::Locked`) -- the 3a
    /// "nothing saved for this app" card, or the unlock card. That is the
    /// chord's whole job: *ask Deskwarden about this window*.
    ///
    /// The four direct actions ask a different question -- *type this field of
    /// the item you have already matched* -- and with nothing matched there is
    /// no item, no field, and nothing to type. Three answers were considered:
    ///
    /// * **Open the same card.** Rejected: it makes each of the four a second,
    ///   slower spelling of `CTRL+ALT+B`, so four shortcuts would do one thing
    ///   and the owner's "without going through the picker" would be false of
    ///   all of them. It would also mean a user who pressed the password chord
    ///   by accident at a browser got a save-this-login card about the browser.
    /// * **A refusal dialog** through `injector::sequence::REAL_NOTIFIER`.
    ///   Rejected: that is a topmost notice card that takes the foreground, and one for a
    ///   mistyped chord is the interruption `hotkey`'s module doc refuses to
    ///   put at startup, moved to a place it would happen far more often.
    /// * **Nothing, and say so where the question is asked.** Taken. The press
    ///   is logged, nothing is typed, and no window appears.
    ///
    /// **Silence is only acceptable because it is answered elsewhere**, which
    /// is the same argument `hotkey::availability` makes: the Shortcuts page
    /// is where a user goes to ask "why did that shortcut do nothing", and
    /// each of the four rows says in its description that it needs a matched
    /// window and names the picker chord as the one that does not. See
    /// `prefs_ui::DIRECT_SHORTCUT_NOTE`.
    pub fn opens_a_card_with_nothing_matched(self) -> bool {
        matches!(self, Self::Picker)
    }

    /// The Shortcuts page's row label, and the word the log uses for this
    /// shortcut.
    ///
    /// One spelling for both, so a log line about a shortcut names the row the
    /// reader would go and look at.
    pub fn label(self) -> &'static str {
        match self {
            Self::Picker => crate::i18n::t("shortcut.picker"),
            Self::Username => crate::i18n::t("shortcut.username"),
            Self::Password => crate::i18n::t("shortcut.password"),
            Self::Totp => crate::i18n::t("shortcut.totp"),
            Self::Sequence => crate::i18n::t("shortcut.sequence"),
        }
    }
}
