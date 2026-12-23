//! What X11 lets an app do outside its own window: shortcuts that work in any
//! app, seeing which window is in front, and typing into it.
//!
//! Wayland allows none of this, on purpose, so there [`here`] is false. The
//! desktop itself is asked instead: see [`crate::wayland`].
//!
//! X11 gives a key press to whichever window has the keyboard, and cannot be
//! told which one it is meant for. The window in front is therefore looked at
//! again before every single letter, and the typing stops the moment it is
//! another one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use deskwarden_core::chord::{key_label, Code, Modifiers};
use deskwarden_core::key_plan::{self, run, Keyboard, ModSet, Plan};
use deskwarden_core::key_sequence::KeyDef;
use eframe::egui::{pos2, vec2, Rect};
use x11rb::connection::Connection as _;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, GrabMode, KeyButMask, ModMask,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

use crate::desktop::{AnyApp, Chords, Tell};
use crate::fill::{type_when_in_front, Hands, Job, Target, COMES_BACK};
use crate::linux::{Said, APP_ID};
use crate::panel::Place;
use crate::wayland::Letters;
use crate::words::{t, tf};

/// Whether the desktop itself is an X11 one. On Wayland this window is still
/// drawn through X11, but the other apps' are out of its reach.
pub fn here() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    set("DISPLAY") && !set("WAYLAND_DISPLAY") && !set("WAYLAND_SOCKET")
}

/// One of the other apps' windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(u32);

impl Window {
    pub(crate) fn number(self) -> u32 {
        self.0
    }
}

x11rb::atom_manager! {
    Names: NamesCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_SKIP_TASKBAR,
        UTF8_STRING,
        WM_CHANGE_STATE,
    }
}

/// One conversation with the X server.
pub(crate) struct Server {
    bus: RustConnection,
    root: u32,
    names: Names,
}

impl Server {
    pub(crate) fn open() -> Result<Self, Said> {
        let (bus, screen) = x11rb::connect(None)?;
        let root = bus.setup().roots[screen].root;
        let names = Names::new(&bus)?.reply()?;
        Ok(Self { bus, root, names })
    }

    fn numbers(&self, window: u32, name: Atom) -> Vec<u32> {
        let asked = self.bus.get_property(false, window, name, AtomEnum::ANY, 0, 4096);
        let answer = asked.ok().and_then(|asked| asked.reply().ok());
        answer.and_then(|answer| Some(answer.value32()?.collect())).unwrap_or_default()
    }

    fn text(&self, window: u32, name: Atom) -> Option<String> {
        let answer = self.bus.get_property(false, window, name, AtomEnum::ANY, 0, 4096).ok()?.reply().ok()?;
        (!answer.value.is_empty()).then(|| String::from_utf8_lossy(&answer.value).into_owned())
    }

    /// The window in front, as the window manager keeps it.
    pub(crate) fn active(&self) -> Option<u32> {
        self.numbers(self.root, self.names._NET_ACTIVE_WINDOW).first().copied().filter(|window| *window != 0)
    }

    /// What the app calls itself, the same on every computer: `firefox`,
    /// `Slack`.
    fn class(&self, window: u32) -> Option<String> {
        let both = self.text(window, AtomEnum::WM_CLASS.into())?;
        both.split('\0').nth(1).filter(|class| !class.is_empty()).map(str::to_string)
    }

    fn is_ours(&self, window: u32) -> bool {
        self.class(window).as_deref() == Some(APP_ID)
    }

    fn ours(&self) -> Option<u32> {
        self.numbers(self.root, self.names._NET_CLIENT_LIST).into_iter().find(|window| self.is_ours(*window))
    }

    pub(crate) fn is_in_front(&self) -> bool {
        self.active().is_some_and(|window| self.is_ours(window))
    }

    /// Asks the window manager for something about `window`.
    fn ask(&self, window: u32, what: Atom, data: [u32; 5]) -> Result<(), Said> {
        let event = ClientMessageEvent::new(32, window, what, data);
        let to = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
        self.bus.send_event(false, self.root, to, event)?;
        self.bus.flush()?;
        Ok(())
    }

    fn bring_forward(&self, window: u32) -> Result<(), Said> {
        // 2: as a taskbar asks, which no window manager takes for an app
        // pushing itself to the front.
        self.ask(window, self.names._NET_ACTIVE_WINDOW, [2, x11rb::CURRENT_TIME, 0, 0, 0])
    }

    /// Whether the taskbar and the window switcher leave it out.
    fn keep_unlisted(&self, window: u32, on: bool) -> Result<(), Said> {
        let names = &self.names;
        let (first, second) = (names._NET_WM_STATE_SKIP_TASKBAR, names._NET_WM_STATE_SKIP_PAGER);
        self.ask(window, names._NET_WM_STATE, [on.into(), first, second, 2, 0])
    }

    fn put_away(&self, window: u32) -> Result<(), Said> {
        const ICONIC: u32 = 3;
        self.ask(window, self.names.WM_CHANGE_STATE, [ICONIC, 0, 0, 0, 0])
    }

    /// Where a window is, and the screen most of it is on, in the points the
    /// desktop's text size makes of pixels.
    fn place(&self, window: u32) -> Option<Place> {
        let size = self.bus.get_geometry(window).ok()?.reply().ok()?;
        let at = self.bus.translate_coordinates(window, self.root, 0, 0).ok()?.reply().ok()?;
        let rect = |x: i16, y: i16, w: u16, h: u16| Rect::from_min_size(pos2(x.into(), y.into()), vec2(w.into(), h.into()));
        let window = rect(at.dst_x, at.dst_y, size.width, size.height);
        let screens = self.bus.randr_get_monitors(self.root, true).ok().and_then(|asked| asked.reply().ok());
        let screens = screens.map(|all| all.monitors).unwrap_or_default();
        let covers = |screen: &Rect| {
            let both = screen.intersect(window);
            if both.is_positive() { both.area() } else { 0.0 }
        };
        let screen = screens.iter().map(|s| rect(s.x, s.y, s.width, s.height)).max_by(|a, b| covers(a).total_cmp(&covers(b)))?;
        let dpi = x11rb::resource_manager::new_from_default(&self.bus).ok();
        let dpi = dpi.and_then(|all| all.get_value::<f32>("Xft.dpi", "").ok().flatten()).filter(|dpi| *dpi > 0.0);
        let points = 96.0 / dpi.unwrap_or(96.0);
        Some(Place { window: window * points, screen: screen * points })
    }

    /// Every key's symbols.
    fn keyboard(&self) -> Result<Layout, Said> {
        let setup = self.bus.setup();
        let first = setup.min_keycode;
        let map = self.bus.get_keyboard_mapping(first, setup.max_keycode - first + 1)?.reply()?;
        Ok(Layout { first, wide: usize::from(map.keysyms_per_keycode).max(1), symbols: map.keysyms })
    }

    /// What the layout in use can type. On Wayland, the one that was when an X11
    /// window last had the keyboard.
    pub(crate) fn letters(&self) -> Result<Letters, Said> {
        let ours = u16::from(xkb::ID::USE_CORE_KBD);
        self.bus.xkb_use_extension(1, 0)?.reply()?;
        let now = self.bus.xkb_get_state(ours)?.reply()?;
        let (all, none) = (xkb::MapPart::KEY_TYPES | xkb::MapPart::KEY_SYMS, xkb::MapPart::default());
        let map = self.bus.xkb_get_map(ours, all, none, 0, 0, 0, 0, 0, 0, 0, 0, xkb::VMod::default(), 0, 0, 0, 0, 0, 0)?.reply()?;
        let group = usize::from(u8::from(now.group));
        let keys = map.map.syms_rtrn.unwrap_or_default().into_iter().filter_map(move |key| {
            let groups = usize::from(key.group_info & 0x0f);
            let wide = usize::from(key.width).max(1);
            // A key with fewer layouts than the keyboard starts over.
            Some(key.syms.chunks(wide).nth(group.checked_rem(groups)?)?.to_vec())
        });
        Ok(Letters::on(keys, u16::from(now.locked_mods) & u16::from(ModMask::LOCK) != 0))
    }

    fn held(&self) -> KeyButMask {
        let asked = self.bus.query_pointer(self.root).ok().and_then(|asked| asked.reply().ok());
        asked.map(|answer| answer.mask).unwrap_or_default()
    }
}

struct Layout {
    first: u8,
    wide: usize,
    symbols: Vec<u32>,
}

impl Layout {
    fn keys(&self) -> impl Iterator<Item = (u8, &[u32])> {
        (self.first..=u8::MAX).zip(self.symbols.chunks(self.wide))
    }

    /// The key with this symbol: first where it needs no Shift, then on any of
    /// the user's layouts.
    fn key(&self, symbol: u32) -> Option<u8> {
        let plain = self.keys().find(|(_, symbols)| symbols[0] == symbol);
        plain.or_else(|| self.keys().find(|(_, symbols)| symbols.contains(&symbol))).map(|(key, _)| key)
    }

    /// Keys that do nothing on this keyboard, to lend a letter to.
    fn spare(&self) -> Vec<u8> {
        self.keys().filter(|(_, symbols)| symbols.iter().all(|symbol| *symbol == 0)).map(|(key, _)| key).collect()
    }
}

// --- Shortcuts ---------------------------------------------------------------

/// The X symbol of a key a shortcut can have.
fn symbol_of(code: Code) -> Option<u32> {
    Some(match key_label(code)? {
        "SPACE" => 0x20,
        "ENTER" => 0xff0d,
        "TAB" => 0xff09,
        "BACKSPACE" => 0xff08,
        "DELETE" => 0xffff,
        "INSERT" => 0xff63,
        "HOME" => 0xff50,
        "LEFT" => 0xff51,
        "UP" => 0xff52,
        "RIGHT" => 0xff53,
        "DOWN" => 0xff54,
        "PAGEUP" => 0xff55,
        "PAGEDOWN" => 0xff56,
        "END" => 0xff57,
        label if label.len() == 1 => u32::from(label.as_bytes()[0].to_ascii_lowercase()),
        label => 0xffbd + label.strip_prefix('F')?.parse::<u32>().ok()?,
    })
}

const NUM_LOCK: ModMask = ModMask::M2;
/// The modifiers a shortcut can have.
const COUNTED: u16 = 0b100_1101;

fn mask_of(mods: Modifiers) -> u16 {
    let all = [
        (Modifiers::SHIFT, ModMask::SHIFT),
        (Modifiers::CONTROL, ModMask::CONTROL),
        (Modifiers::ALT, ModMask::M1),
        (Modifiers::SUPER, ModMask::M4),
    ];
    all.into_iter().filter(|(each, _)| mods.contains(*each)).fold(0, |mask, (_, bit)| mask | u16::from(bit))
}

type Claimed = Arc<Mutex<Vec<(u8, u16, AnyApp)>>>;

/// This app's place on the desktop, and its shortcuts.
pub struct Outside {
    server: Arc<Server>,
    claimed: Claimed,
}

impl Outside {
    pub fn new(tell: Tell) -> Result<Self, Said> {
        let server = Arc::new(Server::open()?);
        let claimed = Claimed::default();
        let (ear, wanted) = (server.clone(), claimed.clone());
        std::thread::spawn(move || {
            // Ends with the app, or with the desktop.
            while let Ok(event) = ear.bus.wait_for_event() {
                let Event::KeyPress(press) = event else { continue };
                let mods = u16::from(press.state) & COUNTED;
                let all = wanted.lock().unwrap_or_else(|broken| broken.into_inner());
                if let Some((_, _, which)) = all.iter().find(|(key, with, _)| (*key, *with) == (press.detail, mods)) {
                    tell(which.call());
                }
            }
        });
        Ok(Self { server, claimed })
    }

    /// Num Lock and Caps Lock are modifiers to X11, and change nothing here.
    fn with_locks(mods: u16) -> [ModMask; 4] {
        [ModMask::default(), ModMask::LOCK, NUM_LOCK, ModMask::LOCK | NUM_LOCK].map(|lock| ModMask::from(mods) | lock)
    }

    fn let_go(&self, key: u8, mods: u16) {
        for mods in Self::with_locks(mods) {
            let _ = self.server.bus.ungrab_key(key, self.server.root, mods).map(|asked| asked.check());
        }
    }

    pub fn claim(&self, chords: Chords) -> [bool; AnyApp::COUNT] {
        for (key, mods, _) in std::mem::take(&mut *self.claimed.lock().unwrap_or_else(|broken| broken.into_inner())) {
            self.let_go(key, mods);
        }
        let layout = self.server.keyboard();
        let mut works = [true; AnyApp::COUNT];
        for ((which, chord), works) in AnyApp::ALL.into_iter().zip(chords).zip(&mut works) {
            let Some(chord) = chord else { continue };
            let key = layout.as_ref().ok().and_then(|layout| layout.key(symbol_of(chord.code)?));
            let mods = mask_of(chord.mods);
            let taken = key.filter(|key| {
                Self::with_locks(mods).into_iter().all(|mods| {
                    let asked = self.server.bus.grab_key(false, self.server.root, mods, *key, GrabMode::ASYNC, GrabMode::ASYNC);
                    asked.is_ok_and(|asked| asked.check().is_ok())
                })
            });
            *works = taken.is_some();
            match (taken, key) {
                (Some(key), _) => self.claimed.lock().unwrap_or_else(|broken| broken.into_inner()).push((key, mods, which)),
                // Another app has it, with one of the locks or with none.
                (None, Some(key)) => self.let_go(key, mods),
                (None, None) => {}
            }
        }
        works
    }

    pub fn is_in_front(&self) -> bool {
        self.server.is_in_front()
    }

    pub fn show(&self) {
        self.with_ours(|server, ours| {
            server.keep_unlisted(ours, false)?;
            server.bring_forward(ours)
        });
    }

    /// Minimises the window. With `away` only the tray has it from then on.
    pub fn hide(&self, away: bool) {
        self.with_ours(|server, ours| {
            server.put_away(ours)?;
            server.keep_unlisted(ours, away)
        });
    }

    fn with_ours(&self, ask: impl Fn(&Server, u32) -> Result<(), Said>) {
        let Some(ours) = self.server.ours() else { return };
        if let Err(e) = ask(&self.server, ours) {
            log::warn!("the window manager could not be asked: {e}");
        }
    }
}

// --- Typing ------------------------------------------------------------------

/// How long apps get to hear that a key was lent a letter, or that it was
/// taken back.
const HEARD: Duration = Duration::from_millis(150);
/// How long the user has to let go of the keys that called for this.
const LETS_GO: Duration = Duration::from_secs(3);

/// A web browser, by how its class begins.
fn is_browser(class: &str) -> bool {
    const BROWSERS: [&str; 16] = [
        "firefox", "org.mozilla.", "navigator", "google-chrome", "chromium", "brave-browser", "microsoft-edge", "opera", "vivaldi",
        "librewolf", "waterfox", "epiphany", "org.gnome.epiphany", "zen", "tor browser", "falkon",
    ];
    let class = class.to_ascii_lowercase();
    BROWSERS.iter().any(|browser| class.starts_with(browser))
}

/// What to call an app that only gives its class.
fn name_of(class: &str) -> String {
    let address = class.matches('.').count() > 1;
    let last = class.rsplit('.').next().filter(|last| address && !last.is_empty()).unwrap_or(class);
    let mut letters = last.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

pub struct X11;

/// What Wayland lets be seen of the app in front: an X11 one entirely, and of
/// any other only that it is not this one.
pub(crate) fn in_front_on_wayland() -> Option<Target> {
    let server = Server::open().inspect_err(|e| log::warn!("the display could not be asked: {e}")).ok()?;
    if server.is_in_front() {
        return None;
    }
    let unknown = || Target {
        pid: 0,
        app: String::new(),
        bundle: None,
        browser: false,
        title: String::new(),
        page: None,
        window: None,
        over: None,
    };
    Some(X11.in_front().unwrap_or_else(unknown))
}

impl Hands for X11 {
    fn in_front(&self) -> Option<Target> {
        let server = Server::open().inspect_err(|e| log::warn!("the display could not be asked: {e}")).ok()?;
        let window = server.active().filter(|window| !server.is_ours(*window))?;
        let class = server.class(window);
        let title = server.text(window, server.names._NET_WM_NAME).or_else(|| server.text(window, AtomEnum::WM_NAME.into()));
        let pid = server.numbers(window, server.names._NET_WM_PID).first().copied().unwrap_or_default();
        let browser = class.as_deref().is_some_and(is_browser);
        Some(Target {
            pid: pid as i32,
            app: class.as_deref().map(name_of).or_else(|| title.clone()).unwrap_or_default(),
            browser,
            bundle: class,
            title: title.unwrap_or_default(),
            page: if browser { crate::a11y::seen(pid).page() } else { None },
            over: server.place(window),
            window: Some(Window(window)),
        })
    }

    fn allowed(&self) -> bool {
        true
    }

    fn ask_to_be_allowed(&self) {}

    fn type_into(&self, target: &Target, job: &Job) -> Result<(), String> {
        let Some(Window(window)) = target.window else { return Err(t("mac.fill_no_key").into()) };
        let keys = Keys::new(&target.app, Into::Window(window))?;
        if let Err(e) = keys.server.bring_forward(window) {
            log::warn!("the app could not be brought back: {e}");
        }
        type_when_in_front(&keys, None, target, job, COMES_BACK)
    }

    fn type_here(&self, plan: &Plan, open: &AtomicBool) -> Result<(), String> {
        run(&Keys::new("Deskwarden", Into::Ourselves(open))?, 0, plan)
    }
}

/// What may be typed into.
enum Into<'a> {
    Window(u32),
    /// This app's own dialog, for as long as it is open.
    Ourselves(&'a AtomicBool),
}

/// Types letters by lending each to a key that has none, so that neither the
/// user's layout nor Shift has a say in what arrives.
struct Keys<'a> {
    server: Server,
    app: &'a str,
    into: Into<'a>,
    layout: Layout,
    spare: Vec<u8>,
    lent: RefCell<HashMap<char, u8>>,
    /// Caps Lock's key, where it was on and has been switched off meanwhile.
    caps: Option<u8>,
}

impl<'a> Keys<'a> {
    fn new(app: &'a str, into: Into<'a>) -> Result<Self, String> {
        let open = || -> Result<Self, Said> {
            let server = Server::open()?;
            let layout = server.keyboard()?;
            let spare = layout.spare();
            Ok(Self { server, app, into, layout, spare, lent: RefCell::default(), caps: None })
        };
        let mut keys = open().map_err(|e| {
            log::warn!("no key can be pressed: {e}");
            t("mac.fill_no_key").to_string()
        })?;
        // A key still held from the shortcut would change every letter.
        let until = Instant::now() + LETS_GO;
        while u16::from(keys.server.held()) & COUNTED != 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if u16::from(keys.server.held()) & u16::from(ModMask::LOCK) != 0 {
            if let Some(caps) = keys.layout.key(0xffe5) {
                keys.tap(caps)?;
                keys.caps = Some(caps);
            }
        }
        Ok(keys)
    }

    fn send(&self, key: u8, down: bool) -> Result<(), String> {
        const PRESS: u8 = 2;
        const RELEASE: u8 = 3;
        let sent = || -> Result<(), Said> {
            self.server.bus.xtest_fake_input(if down { PRESS } else { RELEASE }, key, 0, self.server.root, 0, 0, 0)?.check()?;
            Ok(())
        };
        sent().map_err(|e| {
            log::warn!("a key was not pressed: {e}");
            t("mac.fill_no_key").into()
        })
    }

    fn tap(&self, key: u8) -> Result<(), String> {
        self.send(key, true)?;
        self.send(key, false)
    }

    /// Gives each key one symbol, with Shift and without; none takes it back.
    fn lend(&self, keys: &[(u8, u32)]) -> Result<(), String> {
        let lent = || -> Result<(), Said> {
            for (key, symbol) in keys {
                self.server.bus.change_keyboard_mapping(1, *key, 2, &[*symbol, *symbol])?.check()?;
            }
            Ok(())
        };
        if keys.is_empty() {
            return Ok(());
        }
        let went = lent().map_err(|e| {
            log::warn!("the keyboard could not be changed: {e}");
            t("mac.fill_no_key").to_string()
        });
        std::thread::sleep(HEARD);
        went
    }

    fn take_back(&self) -> Result<(), String> {
        let lent = std::mem::take(&mut *self.lent.borrow_mut());
        if !lent.is_empty() {
            // The last letters are looked up by the app when it gets to them.
            std::thread::sleep(HEARD);
        }
        self.lend(&lent.into_values().map(|key| (key, 0)).collect::<Vec<_>>())
    }

    /// Has a key ready for every letter of `some`.
    fn ready(&self, some: &[char]) -> Result<(), String> {
        let new = |lent: &HashMap<char, u8>| {
            let mut new: Vec<char> = some.iter().copied().filter(|letter| !lent.contains_key(letter)).collect();
            new.sort_unstable();
            new.dedup();
            new
        };
        let mut wanted = new(&self.lent.borrow());
        if self.lent.borrow().len() + wanted.len() > self.spare.len() {
            self.take_back()?;
            wanted = new(&self.lent.borrow());
        }
        let used: Vec<u8> = self.lent.borrow().values().copied().collect();
        let free = self.spare.iter().copied().filter(|key| !used.contains(key));
        let pairs: Vec<(char, u8)> = wanted.into_iter().zip(free).collect();
        self.lent.borrow_mut().extend(pairs.iter().copied());
        self.lend(&pairs.iter().map(|(letter, key)| (*key, symbol_for(*letter))).collect::<Vec<_>>())
    }

    fn still_there(&self) -> Result<(), String> {
        if self.holds_foreground(0) {
            return Ok(());
        }
        Err(format!("{} window {} is no longer in front. Nothing further was typed.", key_plan::STOPPED_PREFIX, self.describe(0)))
    }
}

/// The symbol that is this letter.
fn symbol_for(letter: char) -> u32 {
    match u32::from(letter) {
        0x0a | 0x0d => 0xff0d,
        0x09 => 0xff09,
        latin @ (0x20..=0x7e | 0xa0..=0xff) => latin,
        other => 0x0100_0000 | other,
    }
}

impl Keyboard for Keys<'_> {
    fn holds_foreground(&self, _: isize) -> bool {
        match self.into {
            Into::Window(window) => self.server.active() == Some(window),
            Into::Ourselves(open) => open.load(Ordering::SeqCst) && self.server.is_in_front(),
        }
    }

    fn type_text(&self, text: &str, rate: Duration) -> Result<(), String> {
        if self.spare.is_empty() {
            log::warn!("every key of this keyboard is taken");
            return Err(t("mac.fill_no_key").into());
        }
        let letters: Vec<char> = text.chars().collect();
        for some in letters.chunks(self.spare.len()) {
            self.ready(some)?;
            for letter in some {
                self.still_there()?;
                let key = self.lent.borrow().get(letter).copied().ok_or(t("mac.fill_no_key"))?;
                self.tap(key)?;
                self.wait(rate);
            }
        }
        Ok(())
    }

    fn press_key(&self, key: &'static KeyDef, mods: ModSet) -> Result<(), String> {
        let missing = || tf("mac.fill_key_missing", &[("key", key.label)]);
        let code = self.layout.key(token_symbol(key.token).ok_or_else(missing)?).ok_or_else(missing)?;
        let with: Vec<u8> = [(mods.shift, 0xffe1), (mods.ctrl, 0xffe3), (mods.alt, 0xffe9)]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, symbol)| self.layout.key(symbol).ok_or_else(missing))
            .collect::<Result<_, _>>()?;
        self.still_there()?;
        let went = with.iter().try_for_each(|each| self.send(*each, true)).and_then(|()| self.tap(code));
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
        let back = self.take_back();
        if let Some(Err(why)) = self.caps.map(|caps| self.tap(caps)).into_iter().chain([back]).find(Result::is_err) {
            log::warn!("the keyboard was not put back as it was: {why}");
        }
    }
}

/// The X symbol of a key, by its name in a sequence.
pub(crate) fn token_symbol(token: &str) -> Option<u32> {
    Some(match token {
        "ENTER" => 0xff0d,
        "TAB" => 0xff09,
        "SPACE" => 0x20,
        "BACKSPACE" | "BKSP" | "BS" => 0xff08,
        "ESC" => 0xff1b,
        "INSERT" | "INS" => 0xff63,
        "DELETE" | "DEL" => 0xffff,
        "HOME" => 0xff50,
        "LEFT" => 0xff51,
        "UP" => 0xff52,
        "RIGHT" => 0xff53,
        "DOWN" => 0xff54,
        "PGUP" => 0xff55,
        "PGDN" => 0xff56,
        "END" => 0xff57,
        key => 0xffbd + key.strip_prefix('F')?.parse::<u32>().ok().filter(|n| (1..=12).contains(n))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_keys_have_the_symbols_x11_gives_them() {
        assert_eq!(symbol_for('a'), 0x61);
        assert_eq!(symbol_for('\u{e4}'), 0xe4);
        assert_eq!(symbol_for('\u{20ac}'), 0x0100_20ac);
        assert_eq!(symbol_for('\t'), 0xff09);
        assert_eq!(symbol_of(Code::KeyB), Some(0x62));
        assert_eq!(symbol_of(Code::F12), Some(0xffc9));
        assert_eq!(symbol_of(Code::BracketLeft), Some(0x5b));
        assert_eq!(mask_of(Modifiers::CONTROL | Modifiers::ALT), 0b1100);
    }

    #[test]
    fn every_key_a_sequence_can_name_has_a_symbol() {
        for key in deskwarden_core::key_sequence::KEYS {
            assert!(token_symbol(key.token).is_some(), "{}", key.token);
        }
        assert_eq!(token_symbol("F1"), Some(0xffbe));
        assert_eq!(token_symbol("F13"), None);
    }

    #[test]
    fn a_layouts_own_keys_are_found_and_only_empty_ones_are_lent() {
        let layout = Layout { first: 8, wide: 2, symbols: vec![0x61, 0x41, 0, 0, 0x6c1, 0x62, 0, 0x63] };
        assert_eq!(layout.key(0x61), Some(8));
        assert_eq!(layout.key(0x62), Some(10), "a second layout's letter");
        assert_eq!(layout.key(0x7a), None);
        assert_eq!(layout.spare(), [9]);
    }

    #[test]
    fn an_app_is_called_by_its_class() {
        assert_eq!(name_of("org.gnome.Nautilus"), "Nautilus");
        assert_eq!(name_of("keepassxc"), "Keepassxc");
        assert_eq!(name_of("setup.exe"), "Setup.exe");
        assert!(is_browser("Google-chrome") && is_browser("firefox_firefox") && !is_browser("Slack"));
    }
}
