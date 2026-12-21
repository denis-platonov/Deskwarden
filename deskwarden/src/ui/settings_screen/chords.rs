//! A keyboard shortcut's controls: its keys drawn as keycaps, the button that
//! clears it, and reading the next one off the keyboard. Which shortcuts there
//! are, and what may be bound to them, is each app's own.

use deskwarden_core::chord::{key_label, Chord, Code, Modifiers};
use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use super::rows::{outline_button_width, text_centring};
use crate::i18n::t;
use crate::kit::tips;
use crate::kit::tokens::{self, palette};
use crate::theme;

/// Between the keys and the button that clears them.
pub const CONTROL_GAP: f32 = 8.0;

/// What the chip says on a row the user has cleared.
pub fn not_set_word() -> &'static str {
    t("prefs.shortcut_not_set")
}

/// The button that clears a row.
pub fn clear_word() -> &'static str {
    t("prefs.shortcut_clear")
}

/// What a row says while it is waiting for keys.
///
/// **It replaces the chord in the chip, not the description**, so the thing
/// under the pointer is the thing that changed. The instructions go where the
/// description was.
pub fn capturing_word() -> &'static str {
    t("prefs.shortcut_capturing")
}

/// What was pressed on a row that is listening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Esc: leave the row as it was.
    Cancel,
    /// Backspace or Delete: turn the shortcut off.
    Clear,
    /// A key no chord can name.
    Unusable,
    Chord(Chord),
}

/// The first key pressed this frame, or `None`.
///
/// **Modifier keys produce none.** egui's `Key` has no `Control`/`Alt`/`Shift`
/// variant at all, so holding the modifiers down emits nothing and the chord
/// arrives whole on the press of the key that completes it -- which is exactly
/// the behaviour a capture widget wants and would otherwise have to filter for.
pub fn press(ui: &Ui) -> Option<Press> {
    let (key, modifiers) = ui.input(|i| {
        i.events.iter().find_map(|event| match event {
            // `repeat` is not filtered: a key held down long enough to repeat
            // is still the key the user meant, and the first event of the run
            // has already ended the capture by then.
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
            _ => None,
        })
    })?;
    Some(match key {
        egui::Key::Escape => Press::Cancel,
        egui::Key::Backspace | egui::Key::Delete => Press::Clear,
        key => match code_for(key) {
            Some(code) => Press::Chord(Chord::new(egui_modifiers(modifiers), code)),
            None => Press::Unusable,
        },
    })
}

/// How a Mac writes its Control key.
const CONTROL_SIGN: &str = "\u{2303}";

/// A chord's keys as a Mac writes them, modifiers in the order its menus use.
pub fn mac_keys(chord: Chord) -> Vec<String> {
    let signs = [
        (Modifiers::CONTROL, CONTROL_SIGN),
        (Modifiers::ALT, "\u{2325}"),
        (Modifiers::SHIFT, "\u{21E7}"),
        (Modifiers::SUPER, "\u{2318}"),
    ];
    let key = match chord.code {
        Code::ArrowUp => "\u{2191}".into(),
        Code::ArrowDown => "\u{2193}".into(),
        Code::ArrowLeft => "\u{2190}".into(),
        Code::ArrowRight => "\u{2192}".into(),
        code => titled(key_label(code).unwrap_or("?")),
    };
    let mods = signs.into_iter().filter(|(m, _)| chord.mods.contains(*m));
    mods.map(|(_, sign)| sign.to_string()).chain([key]).collect()
}

/// `PAGEUP` as `Pageup`; a single letter as it is.
fn titled(word: &str) -> String {
    let mut chars = word.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}", chars.as_str().to_lowercase())
}

/// The chord chip, as a button: press it and the row starts listening.
///
/// **The outline button's box rather than `theme::kbd_chip`.** The chip is
/// paint-only and has no pressed state, and this control is the one thing on
/// the row a user has to find and click; giving it the same box as the *Clear*
/// button beside it is what makes the pair read as one control column.
pub fn chord_button(ui: &mut Ui, capturing: bool, bound: Option<Chord>) -> bool {
    let p = palette(ui.ctx());
    let keys = chord_keys(capturing, bound);
    let role = tokens::Role { size: 14.0, face: theme::BOLD, tracking_em: 0.0 };
    let ink = match (capturing, bound) {
        (true, _) => p.blue_deep,
        (false, Some(_)) => p.ink,
        (false, None) => p.text_label,
    };
    let galleys: Vec<_> = keys.iter().map(|k| ui.fonts_mut(|f| f.layout_job(tokens::job(role, k, ink)))).collect();
    // Spec C 2.7: chips at least 32 wide and exactly 32 high, 6 apart, inside
    // a well with 6 of padding and a 2 px border (blue while recording).
    let chip_w: Vec<f32> = galleys
        .iter()
        .map(|g| if capturing { g.size().x + 20.0 } else { (g.size().x + 20.0).max(32.0) })
        .collect();
    let width = chip_w.iter().sum::<f32>() + 6.0 * keys.len().saturating_sub(1) as f32 + 12.0 + 4.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0 + 12.0 + 4.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    if response.hovered() && !capturing {
        painter.rect_filled(rect, CornerRadius::same(12), p.list_bg);
    }
    if capturing {
        painter.rect_stroke(rect, CornerRadius::same(12), Stroke::new(2.0, p.blue), StrokeKind::Inside);
    }
    let mut x = rect.min.x + 2.0 + 6.0;
    let top = rect.min.y + 2.0 + 6.0;
    for (galley, w) in galleys.into_iter().zip(chip_w) {
        let chip = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, 32.0));
        let keycap = !capturing && bound.is_some();
        // The text is centred on the face; a keycap's face is the chip less
        // its 2 px edge.
        let face = if keycap { chip.with_max_y(chip.max.y - 2.0) } else { chip };
        if keycap {
            // A key: its edge is the same rounded shape a step lower, so the
            // edge follows the corners instead of being a bar under the chip.
            painter.rect_filled(chip, CornerRadius::same(9), p.kbd_border);
            painter.rect_filled(face, CornerRadius::same(9), p.hover);
        } else if !capturing {
            // **"Not set" is not a key**, so it is not drawn as one: a plain
            // outline, its word in the label grey.
            painter.rect_stroke(chip, CornerRadius::same(9), Stroke::new(1.0, p.border), StrokeKind::Inside);
        }
        if galley.text() == CONTROL_SIGN {
            // Drawn: the font macOS has it in makes it a speck.
            let at = |x: f32, y: f32| face.center() + Vec2::new(x, y);
            let stroke = Stroke::new(1.6, ink);
            painter.line_segment([at(-4.0, 1.5), at(0.0, -2.5)], stroke);
            painter.line_segment([at(0.0, -2.5), at(4.0, 1.5)], stroke);
        } else {
            painter.galley(face.center() - galley.size() / 2.0 + text_centring(&galley), galley, ink);
        }
        x += w + 6.0;
    }
    response.clicked()
}

/// The chord's keys as the chips say them: `Ctrl`, `Shift`, `F`.
pub fn chord_keys(capturing: bool, bound: Option<Chord>) -> Vec<String> {
    match (capturing, bound) {
        (true, _) => vec![capturing_word().to_string()],
        (false, Some(chord)) if tips::key_label("Mod") != "Ctrl" => mac_keys(chord),
        (false, Some(chord)) => chord
            .to_string()
            .split('+')
            .map(titled)
            .collect(),
        (false, None) => vec![not_set_word().to_string()],
    }
}

/// The width a shortcut row's controls take: the chip well, and `Clear`
/// beside it when there is something to clear.
pub fn controls_width(ui: &Ui, capturing: bool, bound: Option<Chord>) -> f32 {
    let p = palette(ui.ctx());
    let role = tokens::Role { size: 14.0, face: theme::BOLD, tracking_em: 0.0 };
    let keys = chord_keys(capturing, bound);
    let chips: f32 = keys
        .iter()
        .map(|k| {
            let w = ui.fonts_mut(|f| f.layout_job(tokens::job(role, k, p.ink))).size().x + 20.0;
            if capturing { w } else { w.max(32.0) }
        })
        .sum();
    let well = chips + 6.0 * keys.len().saturating_sub(1) as f32 + 16.0;
    if !capturing && bound.is_some() {
        well + CONTROL_GAP + outline_button_width(ui, clear_word())
    } else {
        well
    }
}

/// egui's modifier set as a chord's.
///
/// **`command` is deliberately not read.** On Windows egui sets `command` from
/// `ctrl`, so reading both would be reading `ctrl` twice; on macOS it is the
/// Cmd key, which `mac_cmd` already says. `Chord::new` truncates anything
/// `RegisterHotKey` cannot claim in any case, so what is stored is what is
/// registered.
fn egui_modifiers(modifiers: egui::Modifiers) -> Modifiers {
    let mut mods = Modifiers::empty();
    if modifiers.ctrl {
        mods |= Modifiers::CONTROL;
    }
    if modifiers.alt {
        mods |= Modifiers::ALT;
    }
    if modifiers.shift {
        mods |= Modifiers::SHIFT;
    }
    if modifiers.mac_cmd {
        mods |= Modifiers::SUPER;
    }
    mods
}

/// One egui key as the `Code` `RegisterHotKey` is given, or `None` for a key
/// this app will not bind.
///
/// **A `match` and not a name-based lookup.** `egui::Key` and
/// `keyboard_types::Code` disagree about spelling in both directions (`Num0`
/// against `Digit0`, `OpenBracket` against `BracketLeft`, `A` against `KeyA`),
/// so a lookup through `Display` would silently return `None` for every letter
/// on the keyboard.
///
/// The `None` arm is the interesting one: egui has keys that are *characters*
/// rather than positions -- `Plus`, `Pipe`, `Questionmark`, `Colon`,
/// `Exclamationmark`, the curly brackets -- which a user only ever produces by
/// holding Shift, and which have no `Code` of their own because a `Code` names
/// the physical key. Binding one would store a chord whose registered form is
/// the *unshifted* key, so the page would name one combination and the OS
/// would listen for another. They are refused, and the page
/// says so out loud rather than leaving the row looking stuck.
pub fn code_for(key: egui::Key) -> Option<Code> {
    use egui::Key as K;
    use Code as C;
    Some(match key {
        K::A => C::KeyA,
        K::B => C::KeyB,
        K::C => C::KeyC,
        K::D => C::KeyD,
        K::E => C::KeyE,
        K::F => C::KeyF,
        K::G => C::KeyG,
        K::H => C::KeyH,
        K::I => C::KeyI,
        K::J => C::KeyJ,
        K::K => C::KeyK,
        K::L => C::KeyL,
        K::M => C::KeyM,
        K::N => C::KeyN,
        K::O => C::KeyO,
        K::P => C::KeyP,
        K::Q => C::KeyQ,
        K::R => C::KeyR,
        K::S => C::KeyS,
        K::T => C::KeyT,
        K::U => C::KeyU,
        K::V => C::KeyV,
        K::W => C::KeyW,
        K::X => C::KeyX,
        K::Y => C::KeyY,
        K::Z => C::KeyZ,
        K::Num0 => C::Digit0,
        K::Num1 => C::Digit1,
        K::Num2 => C::Digit2,
        K::Num3 => C::Digit3,
        K::Num4 => C::Digit4,
        K::Num5 => C::Digit5,
        K::Num6 => C::Digit6,
        K::Num7 => C::Digit7,
        K::Num8 => C::Digit8,
        K::Num9 => C::Digit9,
        K::F1 => C::F1,
        K::F2 => C::F2,
        K::F3 => C::F3,
        K::F4 => C::F4,
        K::F5 => C::F5,
        K::F6 => C::F6,
        K::F7 => C::F7,
        K::F8 => C::F8,
        K::F9 => C::F9,
        K::F10 => C::F10,
        K::F11 => C::F11,
        K::F12 => C::F12,
        K::Space => C::Space,
        K::Enter => C::Enter,
        K::Tab => C::Tab,
        K::Insert => C::Insert,
        K::Home => C::Home,
        K::End => C::End,
        K::PageUp => C::PageUp,
        K::PageDown => C::PageDown,
        K::ArrowUp => C::ArrowUp,
        K::ArrowDown => C::ArrowDown,
        K::ArrowLeft => C::ArrowLeft,
        K::ArrowRight => C::ArrowRight,
        K::Minus => C::Minus,
        K::Equals => C::Equal,
        K::OpenBracket => C::BracketLeft,
        K::CloseBracket => C::BracketRight,
        K::Backslash => C::Backslash,
        K::Semicolon => C::Semicolon,
        K::Quote => C::Quote,
        K::Comma => C::Comma,
        K::Period => C::Period,
        K::Slash => C::Slash,
        K::Backtick => C::Backquote,
        // Escape, Backspace and Delete are handled by [`press`] before
        // this is reached and must never be bindable; the rest are the
        // shifted characters and the clipboard keys, which name no physical
        // key. See this function's doc.
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_reads_its_own_signs_in_its_menus_order() {
        let keys = |text| mac_keys(Chord::parse(text).expect("a chord")).concat();
        assert_eq!(keys("CTRL+ALT+D"), "\u{2303}\u{2325}D");
        assert_eq!(keys("SHIFT+WIN+UP"), "\u{21E7}\u{2318}\u{2191}");
        assert_eq!(keys("CTRL+F9"), "\u{2303}F9");
        assert_eq!(keys("CTRL+SPACE"), "\u{2303}Space");
    }
}
