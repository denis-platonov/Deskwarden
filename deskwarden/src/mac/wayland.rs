//! Fill on Wayland, where no app may type into another or hear its keys until
//! the desktop has asked the user.
//!
//! Two portals do both: one types, for as long as a session with it is open,
//! and one hears the shortcuts. Off until the user turns it on, because the
//! desktop's question calls it remote control.
//!
//! The desktop says neither which app has the keyboard nor whether a letter
//! arrived. GNOME leaves out, without a word, any letter the keyboard layout in
//! use does not have. So a whole login is compared with that layout before the
//! first letter of it is typed. X11, which Deskwarden's own window goes
//! through, tells which layout that is.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use deskwarden_core::chord::{key_label, Chord, Modifiers};
use deskwarden_core::key_plan::{self, run, Keyboard, ModSet, Plan, Step};
use deskwarden_core::key_sequence::KeyDef;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::MatchRule;

use crate::desktop::{AnyApp, Chords, Tell};
use crate::fill::{type_when_in_front, Hands, Job, Switch, Target, COMES_BACK};
use crate::linux::{Portals, Said, PORTAL, PORTAL_AT};
use crate::words::{t, tf};
use crate::x11::{self, token_symbol, Server};

const TYPES: &str = "org.freedesktop.portal.RemoteDesktop";
const HEARS: &str = "org.freedesktop.portal.GlobalShortcuts";
const SESSION: &str = "org.freedesktop.portal.Session";

/// The file that is there while Fill is on. In it is what lets the desktop
/// recognise the permission it gave, so that it asks once.
const ALLOWED: &str = "typing-allowed";

/// A session that took longer than this to open had the user answer a dialog,
/// and what has the keyboard after one is anyone's guess.
const UNASKED: Duration = Duration::from_millis(1500);

const SHIFT: u32 = 0xffe1;
const CTRL: u32 = 0xffe3;
const ALT: u32 = 0xffe9;
/// The key itself, by Linux's number for it: KDE does not find it by its symbol.
const CAPS_LOCK: u32 = 58;

pub struct Wayland {
    file: PathBuf,
    on: AtomicBool,
    asking: AtomicBool,
    trouble: Mutex<Option<&'static str>>,
    /// Who hears the shortcuts, and which they are.
    ears: Mutex<Option<(Tell, Chords)>>,
    /// Open while they are heard.
    hearing: Mutex<Option<(Connection, OwnedObjectPath)>>,
}

/// This desktop's, where it is a Wayland one that lets apps ask to type.
pub fn this() -> Option<Arc<Wayland>> {
    static THIS: OnceLock<Option<Arc<Wayland>>> = OnceLock::new();
    THIS.get_or_init(|| {
        let wayland = !x11::here() && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
        if !wayland || Server::open().is_err() {
            return None;
        }
        if !desktop_types(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()) {
            types_here().inspect_err(|e| log::warn!("this desktop lets no app type: {e}")).ok().filter(|types| *types)?;
        }
        let file = deskwarden_core::app_profile::app_dirs()?.config_dir.join(ALLOWED);
        Some(Arc::new(Wayland::over(file)))
    })
    .clone()
}

/// The two whose portals type, by the names they go by. Not asked: at login the
/// portals may come up after this app does.
fn desktop_types(names: &str) -> bool {
    names.split(':').any(|name| ["GNOME", "KDE"].contains(&name))
}

/// Whether another desktop has a portal that types. Asked while the window
/// opens, so not for long.
fn types_here() -> Result<bool, Said> {
    const KEYBOARD: u32 = 1;
    let bus = zbus::blocking::connection::Builder::session()?.method_timeout(Duration::from_secs(5)).build()?;
    let asked = bus.call_method(Some(PORTAL), PORTAL_AT, Some("org.freedesktop.DBus.Properties"), "Get", &(TYPES, "AvailableDeviceTypes"))?;
    let types: OwnedValue = asked.body().deserialize()?;
    Ok(u32::try_from(types)? & KEYBOARD != 0)
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|broken| broken.into_inner())
}

impl Wayland {
    fn over(file: PathBuf) -> Self {
        Self {
            on: AtomicBool::new(file.exists()),
            file,
            asking: AtomicBool::new(false),
            trouble: Mutex::default(),
            ears: Mutex::default(),
            hearing: Mutex::default(),
        }
    }

    /// Has the desktop hear these, now if Fill is on and otherwise once it is.
    pub fn claim(self: &Arc<Self>, tell: Tell, chords: Chords) {
        *held(&self.ears) = Some((tell, chords));
        if self.on.load(Ordering::SeqCst) {
            self.hear();
        }
    }

    /// The desktop asks about the keys the first time, and the user may choose
    /// others there. Every desktop types before it hears: where this one does
    /// not hear yet, the tray's menu has Fill.
    fn hear(self: &Arc<Self>) {
        let Some((tell, chords)) = held(&self.ears).clone() else { return };
        self.stop_hearing();
        let this = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = this.hear_until_stopped(&tell, chords) {
                log::warn!("no shortcut works in other apps: {e}");
            }
        });
    }

    fn hear_until_stopped(&self, tell: &Tell, chords: Chords) -> Result<(), Said> {
        let portals = Portals::open()?;
        let session = portals.session(HEARS)?.ok_or("the desktop refused")?;
        // Listening first, so that none is missed. To the keys being let go of:
        // GNOME says nothing of that to a window that came up in between, and
        // the last of them would be typed over and over.
        let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(HEARS)?.member("Deactivated")?.build();
        let heard = MessageIterator::for_match_rule(rule, &portals.bus, None)?;
        *held(&self.hearing) = Some((portals.bus.clone(), session.clone()));
        let wanted: Vec<(&str, HashMap<&str, Value<'_>>)> = AnyApp::ALL
            .into_iter()
            .zip(chords)
            .filter_map(|(which, chord)| Some((which, chord?)))
            .map(|(which, chord)| {
                let mut about = HashMap::from([("description", Value::from(which.label()))]);
                about.extend(trigger(chord).map(|keys| ("preferred_trigger", Value::from(keys))));
                (id(which), about)
            })
            .collect();
        portals.ask(HEARS, "BindShortcuts", HashMap::new(), |options| (&session, wanted, "", options))?.ok_or("the user said no")?;
        for message in heard {
            let message = message?;
            let body = message.body();
            let (at, name, _, _): (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>) = body.deserialize()?;
            if let Some(which) = AnyApp::ALL.into_iter().find(|which| at == session && id(*which) == name) {
                tell(which.call());
            }
        }
        Ok(())
    }

    fn stop_hearing(&self) {
        if let Some((bus, session)) = held(&self.hearing).take() {
            let _ = bus.call_method(Some(PORTAL), &session, Some(SESSION), "Close", &());
            // Ends the thread that listens on it.
            let _ = bus.close();
        }
    }

    fn turn_on(self: &Arc<Self>) {
        if self.on.load(Ordering::SeqCst) || self.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = self.clone();
        std::thread::spawn(move || {
            let went = Portals::open().and_then(|portals| Typing::open(&portals, None).map(|typing| typing.map(|typing| typing.token.clone())));
            match went {
                Ok(Some(token)) => match this.keep(&token) {
                    Ok(()) => {
                        this.on.store(true, Ordering::SeqCst);
                        this.hear();
                    }
                    Err(e) => {
                        log::warn!("the permission could not be kept: {e}");
                        *held(&this.trouble) = Some(t("mac.wl_failed"));
                    }
                },
                // The user's own answer needs no words.
                Ok(None) => {}
                Err(e) => {
                    log::warn!("the desktop could not ask: {e}");
                    *held(&this.trouble) = Some(t("mac.wl_failed"));
                }
            }
            this.asking.store(false, Ordering::SeqCst);
        });
    }

    fn turn_off(&self) {
        self.on.store(false, Ordering::SeqCst);
        self.stop_hearing();
        if let Err(e) = std::fs::remove_file(&self.file) {
            log::warn!("the permission could not be forgotten: {e}");
        }
    }

    /// For this user's eyes alone, as every file this app writes.
    fn keep(&self, token: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(self.file.parent().unwrap_or(&self.file))?;
        std::fs::write(&self.file, token)
    }

    /// Opens a session, letter for letter ready for `plans`.
    fn typing(&self, plans: &[&Plan]) -> Result<(Portals, Typing, Letters), String> {
        let failed = |e: Said| {
            log::warn!("no key can be pressed: {e}");
            t("mac.fill_no_key").to_string()
        };
        // Known from when Deskwarden's own window last had the keyboard, which
        // was a moment ago.
        let letters = Server::open().and_then(|server| server.letters()).map_err(failed)?;
        if !plans.iter().all(|plan| letters.have(plan)) {
            return Err(t("mac.wl_letter").into());
        }
        let portals = Portals::open().map_err(failed)?;
        let token = std::fs::read_to_string(&self.file).unwrap_or_default();
        let since = Instant::now();
        let Some(typing) = Typing::open(&portals, Some(token.as_str()).filter(|token| !token.is_empty())).map_err(failed)? else {
            self.turn_off();
            return Err(t("mac.fill_not_allowed").into());
        };
        // Good for one use each.
        if let Err(e) = self.keep(&typing.token) {
            log::warn!("the desktop will ask again: {e}");
        }
        // A desktop that forgets asks each time, and the user has just answered
        // for this login.
        if since.elapsed() > UNASKED && !token.is_empty() {
            typing.close(&portals);
            return Err(t("mac.wl_again").into());
        }
        Ok((portals, typing, letters))
    }
}

/// What the desktop keeps a shortcut under. Never shown.
fn id(which: AnyApp) -> &'static str {
    match which {
        AnyApp::Open => "open",
        AnyApp::Fill => "fill",
        AnyApp::Lock => "lock",
    }
}

/// A chord as the portal spells it, for the desktop to propose.
fn trigger(chord: Chord) -> Option<String> {
    let key = match key_label(chord.code)? {
        "SPACE" => "space".to_string(),
        "ENTER" => "Return".to_string(),
        "TAB" => "Tab".to_string(),
        "BACKSPACE" => "BackSpace".to_string(),
        "DELETE" => "Delete".to_string(),
        "INSERT" => "Insert".to_string(),
        "HOME" => "Home".to_string(),
        "END" => "End".to_string(),
        "LEFT" => "Left".to_string(),
        "UP" => "Up".to_string(),
        "RIGHT" => "Right".to_string(),
        "DOWN" => "Down".to_string(),
        "PAGEUP" => "Page_Up".to_string(),
        "PAGEDOWN" => "Page_Down".to_string(),
        one if one.len() == 1 => one.to_ascii_lowercase(),
        function => function.to_string(),
    };
    let mods = [(Modifiers::CONTROL, "CTRL"), (Modifiers::ALT, "ALT"), (Modifiers::SHIFT, "SHIFT"), (Modifiers::SUPER, "LOGO")];
    let mods = mods.into_iter().filter(|(each, _)| chord.mods.contains(*each)).map(|(_, name)| name.to_string());
    Some(mods.chain([key]).collect::<Vec<_>>().join("+"))
}

/// What the keyboard layout in use can type, and by which symbol. The same
/// letter has two in X11, and GNOME knows only the one that is on the key.
pub(crate) struct Letters {
    by: HashMap<char, u32>,
    caps: bool,
}

impl Letters {
    /// `keys` is each key's symbols in the layout in use, by level. A desktop
    /// presses Shift or AltGr for a symbol, and never both.
    pub(crate) fn on(keys: impl Iterator<Item = Vec<u32>>, caps: bool) -> Self {
        let mut by = HashMap::from([('\t', 0xff09), ('\n', 0xff0d), ('\r', 0xff0d)]);
        for symbol in keys.flat_map(|levels| levels.into_iter().take(3)) {
            if let Some(letter) = xkeysym::Keysym::new(symbol).key_char().filter(|letter| !letter.is_control()) {
                by.entry(letter).or_insert(symbol);
            }
        }
        Self { by, caps }
    }

    fn have(&self, plan: &Plan) -> bool {
        plan.steps().iter().all(|step| match step {
            Step::Text { text, .. } => text.chars().all(|letter| self.by.contains_key(&letter)),
            _ => true,
        })
    }
}

/// An open session the desktop types for.
struct Typing {
    session: OwnedObjectPath,
    token: String,
}

impl Typing {
    /// `None` where the user said no. With a `token` that still holds, nobody
    /// is asked.
    fn open(portals: &Portals, token: Option<&str>) -> Result<Option<Self>, Said> {
        const KEYBOARD: u32 = 1;
        const UNTIL_REVOKED: u32 = 2;
        let Some(session) = portals.session(TYPES)? else { return Ok(None) };
        let mut wanted = HashMap::from([("types", Value::from(KEYBOARD)), ("persist_mode", Value::from(UNTIL_REVOKED))]);
        wanted.extend(token.map(|token| ("restore_token", Value::from(token))));
        portals.ask(TYPES, "SelectDevices", wanted, |options| (&session, options))?;
        let Some(mut went) = portals.ask(TYPES, "Start", HashMap::new(), |options| (&session, "", options))? else {
            return Ok(None);
        };
        let given = went.remove("devices").and_then(|devices| u32::try_from(devices).ok()).unwrap_or_default();
        let token = went.remove("restore_token").and_then(|token| String::try_from(token).ok()).unwrap_or_default();
        let typing = Self { session, token };
        if given & KEYBOARD == 0 {
            typing.close(portals);
            return Ok(None);
        }
        Ok(Some(typing))
    }

    fn close(&self, portals: &Portals) {
        let _ = portals.bus.call_method(Some(PORTAL), &self.session, Some(SESSION), "Close", &());
    }
}

struct Keys<'a> {
    portals: Portals,
    typing: Typing,
    letters: Letters,
    server: Server,
    app: &'a str,
    /// What X11 says is in front of what is typed into: its window, or none
    /// where that is a Wayland one.
    over: Option<u32>,
    /// This app's own dialog, for as long as it is open.
    ourselves: Option<&'a AtomicBool>,
}

impl Keys<'_> {
    fn send(&self, symbol: u32, down: bool) -> Result<(), String> {
        self.notify("NotifyKeyboardKeysym", symbol, down)
    }

    fn notify(&self, method: &str, key: u32, down: bool) -> Result<(), String> {
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        let session: &ObjectPath<'_> = &self.typing.session;
        let sent = self.portals.bus.call_method(
            Some(PORTAL),
            PORTAL_AT,
            Some(TYPES),
            method,
            &(session, options, key as i32, u32::from(down)),
        );
        sent.map(drop).map_err(|e| {
            log::warn!("a key was not pressed: {e}");
            t("mac.fill_no_key").into()
        })
    }

    fn tap(&self, symbol: u32) -> Result<(), String> {
        self.send(symbol, true)?;
        self.send(symbol, false)
    }

    fn still_there(&self) -> Result<(), String> {
        if self.holds_foreground(0) {
            return Ok(());
        }
        Err(format!("{} window {} is no longer in front. Nothing further was typed.", key_plan::STOPPED_PREFIX, self.describe(0)))
    }

    /// Types with Caps Lock off, and leaves it as it was.
    fn without_caps(&self, typing: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        if !self.letters.caps {
            return typing();
        }
        let press = || [true, false].into_iter().try_for_each(|down| self.notify("NotifyKeyboardKeycode", CAPS_LOCK, down));
        press()?;
        let went = typing();
        went.and(press())
    }
}

impl Keyboard for Keys<'_> {
    fn holds_foreground(&self, _: isize) -> bool {
        match self.ourselves {
            Some(open) => open.load(Ordering::SeqCst) && self.server.is_in_front(),
            None => !self.server.is_in_front() && self.server.active() == self.over,
        }
    }

    fn type_text(&self, text: &str, rate: Duration) -> Result<(), String> {
        for letter in text.chars() {
            self.still_there()?;
            self.tap(*self.letters.by.get(&letter).ok_or(t("mac.wl_letter"))?)?;
            self.wait(rate);
        }
        Ok(())
    }

    fn press_key(&self, key: &'static KeyDef, mods: ModSet) -> Result<(), String> {
        let symbol = token_symbol(key.token).ok_or_else(|| tf("mac.fill_key_missing", &[("key", key.label)]))?;
        let with: Vec<u32> = [(mods.shift, SHIFT), (mods.ctrl, CTRL), (mods.alt, ALT)].into_iter().filter(|(on, _)| *on).map(|(_, key)| key).collect();
        self.still_there()?;
        let went = with.iter().try_for_each(|each| self.send(*each, true)).and_then(|()| self.tap(symbol));
        // Let go of, whatever became of the rest.
        let released = with.iter().rev().map(|each| self.send(*each, false)).fold(Ok(()), Result::and);
        went.and(released)?;
        self.wait(key_plan::DEFAULT_RATE);
        Ok(())
    }

    fn wait(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }

    fn describe(&self, _: isize) -> String {
        format!("\u{201C}{}\u{201D}", self.app)
    }
}

impl Drop for Keys<'_> {
    fn drop(&mut self) {
        self.typing.close(&self.portals);
    }
}

/// The hands of a [`Wayland`] desktop.
pub struct Asked(pub Arc<Wayland>);

impl Asked {
    fn keys<'a>(&self, app: &'a str, over: Option<u32>, ourselves: Option<&'a AtomicBool>, plans: &[&Plan]) -> Result<Keys<'a>, String> {
        let (portals, typing, letters) = self.0.typing(plans)?;
        match Server::open() {
            Ok(server) => Ok(Keys { portals, typing, letters, server, app, over, ourselves }),
            Err(e) => {
                typing.close(&portals);
                log::warn!("the display could not be asked: {e}");
                Err(t("mac.fill_no_key").into())
            }
        }
    }
}

impl Hands for Asked {
    fn in_front(&self) -> Option<Target> {
        x11::in_front_on_wayland()
    }

    fn allowed(&self) -> bool {
        self.0.on.load(Ordering::SeqCst)
    }

    fn ask_to_be_allowed(&self) {
        self.0.turn_on();
    }

    fn type_into(&self, target: &Target, job: &Job) -> Result<(), String> {
        let over = target.window.map(|window| window.number());
        let keys = self.keys(&target.app, over, None, &[&job.whole])?;
        keys.without_caps(|| type_when_in_front(&keys, None, target, job, COMES_BACK))
    }

    fn type_here(&self, plan: &Plan, open: &AtomicBool) -> Result<(), String> {
        let keys = self.keys("Deskwarden", None, Some(open), &[plan])?;
        keys.without_caps(|| run(&keys, 0, plan))
    }

    fn switch(&self) -> Option<Switch> {
        Some(match (self.allowed(), self.0.asking.load(Ordering::SeqCst)) {
            (true, _) => Switch::On,
            (false, true) => Switch::Asking,
            (false, false) => Switch::Off,
        })
    }

    fn turn_off(&self) {
        self.0.turn_off();
    }

    fn trouble(&self) -> Option<String> {
        held(&self.0.trouble).take().map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskwarden_core::chord::Code;

    #[test]
    fn a_letter_goes_by_the_symbol_that_is_on_the_key() {
        // A Russian key, a German Q and E, a dead key, and one behind both
        // Shift and AltGr.
        let keys = vec![vec![0x6d6, 0x6f6], vec![0x71, 0x51, 0x40, 0x7d9], vec![0x65, 0x45, 0x20ac], vec![0xfe51, 0xfe50], vec![0, 0]];
        let letters = Letters::on(keys.into_iter(), false);
        assert_eq!(letters.by.get(&'\u{416}'), Some(&0x6f6));
        assert_eq!(letters.by.get(&'@'), Some(&0x40));
        assert_eq!(letters.by.get(&'\u{20ac}'), Some(&0x20ac));
        assert_eq!(letters.by.get(&'\t'), Some(&0xff09));
        assert_eq!(letters.by.get(&'\u{3a9}'), None);
        assert_eq!(letters.by.get(&'\u{b4}'), None);
    }

    #[test]
    fn a_login_with_a_letter_the_layout_lacks_is_not_begun() {
        let letters = Letters::on("anpswor".chars().map(|c| vec![u32::from(c)]), false);
        let job = |password: &str| Job::login("ann", password).unwrap();
        assert!(letters.have(&job("password".trim_end_matches('d')).whole));
        assert!(!letters.have(&job("passw\u{f6}r").whole));
    }

    #[test]
    fn a_shortcut_is_spelled_as_the_portal_wants_it() {
        let chord = |mods, code| trigger(Chord { mods, code });
        assert_eq!(chord(Modifiers::CONTROL | Modifiers::ALT, Code::KeyB).as_deref(), Some("CTRL+ALT+b"));
        assert_eq!(chord(Modifiers::SUPER | Modifiers::SHIFT, Code::F5).as_deref(), Some("SHIFT+LOGO+F5"));
        assert_eq!(chord(Modifiers::CONTROL, Code::Space).as_deref(), Some("CTRL+space"));
    }

    #[test]
    fn the_two_large_desktops_are_known_by_name() {
        assert!(desktop_types("ubuntu:GNOME") && desktop_types("GNOME") && desktop_types("KDE"));
        assert!(!desktop_types("sway:wlroots") && !desktop_types("GNOME-Flashback:Unity") && !desktop_types(""));
    }

    #[test]
    fn it_is_off_until_the_permission_is_kept_and_again_once_it_is_forgotten() {
        let folder = std::env::temp_dir().join(format!("deskwarden-wayland-{}", std::process::id()));
        let file = folder.join(ALLOWED);
        let new = || Wayland::over(file.clone());
        assert!(!new().on.load(Ordering::SeqCst));
        new().keep("a token").unwrap();
        let on = new();
        assert!(on.on.load(Ordering::SeqCst));
        on.turn_off();
        assert!(!on.on.load(Ordering::SeqCst) && !file.exists());
        let _ = std::fs::remove_dir(folder);
    }
}
