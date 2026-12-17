//! One key combination, as the user chose it: how it is spelled in
//! `settings.json` and on the Shortcuts page, and how that text is read back.
//!
//! Claiming a chord from the operating system is the app's `hotkey`.

use std::fmt;
use std::str::FromStr;

/// The key and modifier names, re-exported so nobody who handles a chord has
/// to name the crate they come from.
pub use keyboard_types::{Code, Modifiers};

/// One key combination, as the user chose it.
///
/// **A type of this crate's own rather than `global_hotkey::hotkey::HotKey`**,
/// which is what actually gets registered. Three reasons, and none of them is
/// taste:
///
/// * `HotKey` carries a precomputed `id` field, so two `HotKey`s that describe
///   the same combination compare equal only because that id is derived -- a
///   thing to rely on rather than a thing to state. A `Chord` is the two
///   things a user picked and nothing else.
/// * `HotKey`'s own `Display`/`FromStr` spell the key as `KeyB` and the
///   modifiers as `control+alt`, which is `global-hotkey`'s wire format and
///   not text to show a person or to write into `settings.json`.
/// * It keeps the persisted form of a preference out of a third-party crate's
///   hands. `settings.json` is read by builds years apart; the spelling of a
///   chord in it is this app's promise, not a dependency's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    /// Only `CONTROL`, `ALT`, `SHIFT` and `SUPER` are ever set -- see
    /// [`Chord::new`], which drops everything else rather than persisting a
    /// modifier `RegisterHotKey` has no concept of.
    pub mods: Modifiers,
    pub code: Code,
}

/// The modifiers a chord may carry: the four `RegisterHotKey` understands.
///
/// `Modifiers::META` is deliberately absent even though `keyboard-types` has
/// it: `HotKey::new` silently rewrites `META` to `SUPER`, so a chord that
/// stored `META` would round-trip through registration as a *different* chord
/// than the one on disk, and the row would name a combination that is not the
/// one listening.
const REGISTRABLE_MODIFIERS: Modifiers = Modifiers::from_bits_truncate(
    Modifiers::CONTROL.bits() | Modifiers::ALT.bits() | Modifiers::SHIFT.bits()
        | Modifiers::SUPER.bits(),
);

/// Every key this app will bind, with the word the user sees for it.
///
/// **A closed table, in both directions.** It is what [`Chord::parse`] reads
/// and what [`Chord`]'s `Display` writes, so a key that is not here cannot be
/// captured, cannot be persisted, and cannot come back off disk -- which is
/// the property that makes the round trip total rather than merely usually
/// right. `Code` has around two hundred variants, most of them keys no
/// keyboard in front of a user has (`BrowserFavorites`, `LaunchMail`,
/// `Lang3`), and a table that admitted them would let a chord be stored that
/// nothing can press.
///
/// **`Escape` is not here on purpose.** It is the capture widget's cancel key
/// (see `prefs_ui::capture_chord`), so a user pressing it to back out of a
/// capture must never find they have bound it instead.
///
/// **Neither are the arrow keys' and function keys' graphics-driver
/// neighbours.** They *are* here -- `F1`-`F12` and the four arrows -- because
/// refusing a key on the grounds that some driver might want it would be this
/// table deciding what is on the user's machine. What that hazard actually
/// gets is a *default* that avoids them; see `settings::Shortcuts::default`.
const KEYS: &[(Code, &str)] = &[
    (Code::KeyA, "A"),
    (Code::KeyB, "B"),
    (Code::KeyC, "C"),
    (Code::KeyD, "D"),
    (Code::KeyE, "E"),
    (Code::KeyF, "F"),
    (Code::KeyG, "G"),
    (Code::KeyH, "H"),
    (Code::KeyI, "I"),
    (Code::KeyJ, "J"),
    (Code::KeyK, "K"),
    (Code::KeyL, "L"),
    (Code::KeyM, "M"),
    (Code::KeyN, "N"),
    (Code::KeyO, "O"),
    (Code::KeyP, "P"),
    (Code::KeyQ, "Q"),
    (Code::KeyR, "R"),
    (Code::KeyS, "S"),
    (Code::KeyT, "T"),
    (Code::KeyU, "U"),
    (Code::KeyV, "V"),
    (Code::KeyW, "W"),
    (Code::KeyX, "X"),
    (Code::KeyY, "Y"),
    (Code::KeyZ, "Z"),
    (Code::Digit0, "0"),
    (Code::Digit1, "1"),
    (Code::Digit2, "2"),
    (Code::Digit3, "3"),
    (Code::Digit4, "4"),
    (Code::Digit5, "5"),
    (Code::Digit6, "6"),
    (Code::Digit7, "7"),
    (Code::Digit8, "8"),
    (Code::Digit9, "9"),
    (Code::F1, "F1"),
    (Code::F2, "F2"),
    (Code::F3, "F3"),
    (Code::F4, "F4"),
    (Code::F5, "F5"),
    (Code::F6, "F6"),
    (Code::F7, "F7"),
    (Code::F8, "F8"),
    (Code::F9, "F9"),
    (Code::F10, "F10"),
    (Code::F11, "F11"),
    (Code::F12, "F12"),
    (Code::Space, "SPACE"),
    (Code::Enter, "ENTER"),
    (Code::Tab, "TAB"),
    (Code::Backspace, "BACKSPACE"),
    (Code::Delete, "DELETE"),
    (Code::Insert, "INSERT"),
    (Code::Home, "HOME"),
    (Code::End, "END"),
    (Code::PageUp, "PAGEUP"),
    (Code::PageDown, "PAGEDOWN"),
    (Code::ArrowUp, "UP"),
    (Code::ArrowDown, "DOWN"),
    (Code::ArrowLeft, "LEFT"),
    (Code::ArrowRight, "RIGHT"),
    (Code::Minus, "-"),
    (Code::Equal, "="),
    (Code::BracketLeft, "["),
    (Code::BracketRight, "]"),
    (Code::Backslash, "\\"),
    (Code::Semicolon, ";"),
    (Code::Quote, "'"),
    (Code::Comma, ","),
    (Code::Period, "."),
    (Code::Slash, "/"),
    (Code::Backquote, "`"),
];

/// The word for a key, or `None` for one this app will not bind.
pub fn key_label(code: Code) -> Option<&'static str> {
    KEYS.iter().find(|(c, _)| *c == code).map(|(_, label)| *label)
}

/// The key a word names, or `None`. Case-insensitive, because a hand-edited
/// `settings.json` will say `ctrl+alt+b` as often as `CTRL+ALT+B`.
pub fn key_from_label(label: &str) -> Option<Code> {
    KEYS.iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(label))
        .map(|(code, _)| *code)
}

impl Chord {
    /// A chord with only the modifiers `RegisterHotKey` understands.
    ///
    /// Truncating rather than refusing: the callers are a capture widget
    /// reading egui's modifier set (which has `command`, a Mac alias) and a
    /// parser reading a file, and neither has anything useful to do with a
    /// modifier this platform cannot claim. Dropping it here means the chord
    /// that is stored is exactly the chord that is registered.
    pub fn new(mods: Modifiers, code: Code) -> Self {
        Self { mods: mods & REGISTRABLE_MODIFIERS, code }
    }

    /// Whether this chord carries at least one modifier.
    ///
    /// A bare key is a global claim on that key for the whole logon session:
    /// bind `P` and every `P` typed into every program on the machine comes
    /// here instead. `RegisterHotKey` will happily do it, which is exactly why
    /// the refusal has to be ours -- see `prefs_ui::capture_chord`.
    pub fn has_a_modifier(self) -> bool {
        !self.mods.is_empty()
    }

    /// The chord a piece of text names, or `None` if it names none.
    ///
    /// Total in the direction that matters: anything this returns `Some` for
    /// prints back as text this returns the same `Some` for
    /// (`a_chord_survives_the_round_trip_through_its_own_text`). Unknown
    /// modifier words, unknown keys, an empty string, two keys, no key: all
    /// `None`, and every caller of this treats `None` as "use the default"
    /// rather than as "unbound" -- see `settings::Shortcuts`.
    pub fn parse(text: &str) -> Option<Chord> {
        let mut mods = Modifiers::empty();
        let mut code = None;
        for token in text.split('+') {
            let token = token.trim();
            if token.is_empty() {
                return None;
            }
            let as_modifier = match token.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => Some(Modifiers::CONTROL),
                "ALT" => Some(Modifiers::ALT),
                "SHIFT" => Some(Modifiers::SHIFT),
                "WIN" | "SUPER" | "META" => Some(Modifiers::SUPER),
                _ => None,
            };
            match as_modifier {
                Some(m) => {
                    // A repeated modifier is a malformed chord, not a
                    // harmless one: `CTRL+CTRL+B` was written by something
                    // that does not know what it wrote.
                    if mods.contains(m) {
                        return None;
                    }
                    // Modifiers first, exactly as the text prints -- a second
                    // key or a modifier after the key is refused rather than
                    // quietly reordered.
                    if code.is_some() {
                        return None;
                    }
                    mods |= m;
                }
                None => {
                    if code.is_some() {
                        return None;
                    }
                    code = Some(key_from_label(token)?);
                }
            }
        }
        Some(Chord { mods, code: code? })
    }
}

/// The chord as the Shortcuts page shows it and as `settings.json` stores it:
/// `CTRL+ALT+B`.
///
/// **Modifiers in a fixed order**, and not the order they were pressed in:
/// `CTRL+ALT+B` and `ALT+CTRL+B` are the same claim on the same keyboard, and
/// two spellings of one chord is two rows that look different and collide.
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (flag, word) in [
            (Modifiers::CONTROL, "CTRL"),
            (Modifiers::ALT, "ALT"),
            (Modifiers::SHIFT, "SHIFT"),
            (Modifiers::SUPER, "WIN"),
        ] {
            if self.mods.contains(flag) {
                write!(f, "{word}+")?;
            }
        }
        // The `unwrap_or` is unreachable through `parse` and the capture
        // widget, both of which only ever build a `Chord` from `KEYS`. It is
        // here rather than an `expect` because a panic while *painting the
        // Preferences window* is the failure this whole module is about not
        // having, one subsystem over.
        f.write_str(key_label(self.code).unwrap_or("?"))
    }
}

impl FromStr for Chord {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Chord::parse(text).ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chord the app has shipped with from the start.
    fn conflicting_chord() -> Chord {
        Chord::new(Modifiers::CONTROL | Modifiers::ALT, Code::KeyB)
    }

    /// **The persisted spelling is total in the direction that matters.**
    ///
    /// Every key this app will bind, in every combination of the four
    /// modifiers it will bind, prints to text that parses back to the same
    /// chord. Without this, a chord could be captured, written to
    /// `settings.json`, and read back on the next launch as a *different*
    /// combination -- which is the one failure a preference must not have,
    /// because the user cannot see it happen.
    #[test]
    fn a_chord_survives_the_round_trip_through_its_own_text() {
        let mut checked = 0usize;
        for (code, _) in KEYS {
            for bits in 0..16u8 {
                let mut mods = Modifiers::empty();
                for (bit, flag) in [
                    (1, Modifiers::CONTROL),
                    (2, Modifiers::ALT),
                    (4, Modifiers::SHIFT),
                    (8, Modifiers::SUPER),
                ] {
                    if bits & bit != 0 {
                        mods |= flag;
                    }
                }
                let chord = Chord::new(mods, *code);
                let text = chord.to_string();
                assert_eq!(
                    Chord::parse(&text),
                    Some(chord),
                    "{chord:?} prints as {text:?}, which does not read back as itself -- a \
                     settings.json written by this build would be read wrong by it"
                );
                checked += 1;
            }
        }
        assert_eq!(
            checked,
            KEYS.len() * 16,
            "control: the sweep stopped covering every key in every modifier combination"
        );
    }

    /// **`CTRL+ALT+B` is still `CTRL+ALT+B`.**
    ///
    /// The one spelling that already existed in this app's UI (`prefs_ui`'s
    /// `FILL_HOTKEY`) and in three of `Unavailable`'s sentences. A `Display`
    /// that produced `Control+Alt+KeyB` would be correct by the round-trip
    /// test above and wrong on every screen.
    #[test]
    fn the_picker_chord_prints_the_way_the_app_has_always_written_it() {
        assert_eq!(conflicting_chord().to_string(), "CTRL+ALT+B");
        assert_eq!(Chord::parse("CTRL+ALT+B"), Some(conflicting_chord()));
        // Order-insensitive on the way in, canonical on the way out: a
        // hand-edited file may say either, and both are the same claim on the
        // same keyboard.
        assert_eq!(Chord::parse("ALT+CTRL+B"), Some(conflicting_chord()));
        assert_eq!(Chord::parse("ctrl+alt+b"), Some(conflicting_chord()));
    }

    /// Text that names no chord is refused rather than guessed at.
    #[test]
    fn malformed_chord_text_is_refused() {
        for text in [
            "",
            "+",
            "CTRL+",
            "+B",
            "CTRL+ALT",       // modifiers and no key
            "B+CTRL",         // key before a modifier
            "CTRL+B+C",       // two keys
            "CTRL+CTRL+B",    // a repeated modifier
            "CTRL+ALT+ESCAPE", // deliberately not in KEYS
            "HYPER+B",
            "CTRL+ALT+BrowserBack",
        ] {
            assert_eq!(Chord::parse(text), None, "{text:?} was read as a chord");
        }
    }

    /// A bare key is representable and is *known* to be one, which is what the
    /// capture widget refuses on.
    #[test]
    fn a_chord_knows_whether_it_has_a_modifier() {
        assert!(!Chord::new(Modifiers::empty(), Code::KeyP).has_a_modifier());
        assert!(conflicting_chord().has_a_modifier());
        // `parse` will produce one, deliberately: the refusal belongs to the
        // capture widget and to nothing else, so that a `settings.json` a user
        // hand-edited into a bare key is read faithfully and then reported.
        assert_eq!(Chord::parse("P"), Some(Chord::new(Modifiers::empty(), Code::KeyP)));
    }
}
