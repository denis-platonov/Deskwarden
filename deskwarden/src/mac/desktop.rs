//! What the app does outside its window: the menu bar, shortcuts that work in
//! any app, hearing that the user has left, and opening at login.
//!
//! macOS reports all of it on the main thread, as calls into code of ours.
//! Each only leaves a [`Call`] and wakes the window, which answers them in its
//! own turn, hidden or not.

use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use deskwarden_core::chord::Chord;
use crate::key_page::Returned;
use crate::words::t;
use deskwarden_core::lock_reason::AwayEvent;
use deskwarden_core::settings::Shortcuts;
use eframe::egui::{Event, RawInput};

/// Something asked of the app from outside its window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Open,
    /// The page that asks a security key came back to this address.
    Back(Returned),
    /// Choose a login for the app in front.
    Fill,
    Lock,
    Sync,
    Quit,
    Away(AwayEvent),
}

/// What a shortcut that works in any app does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnyApp {
    Open,
    Fill,
    Lock,
}

impl AnyApp {
    pub const COUNT: usize = 3;
    pub const ALL: [Self; Self::COUNT] = [Self::Open, Self::Fill, Self::Lock];

    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    pub(crate) fn call(self) -> Call {
        match self {
            Self::Open => Call::Open,
            Self::Fill => Call::Fill,
            Self::Lock => Call::Lock,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => t("mac.open_app"),
            Self::Fill => t("mac.fill_front"),
            Self::Lock => t("mac.lock_vault"),
        }
    }

    pub fn chord(self, all: &Shortcuts) -> Option<Chord> {
        match self {
            Self::Open => all.open,
            // Windows' own: it asks which login there, too.
            Self::Fill => all.picker,
            Self::Lock => all.lock,
        }
    }

    pub fn set(self, all: &mut Shortcuts, chord: Option<Chord>) {
        match self {
            Self::Open => all.open = chord,
            Self::Fill => all.picker = chord,
            Self::Lock => all.lock = chord,
        }
    }
}

/// Whether macOS opens the app at login. macOS keeps the answer, and the user
/// can change it in System Settings, so it is asked for and never remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtLogin {
    Off,
    On,
    /// Asked for, and switched off in System Settings.
    NotAllowed,
}

/// The shortcuts, in [`AnyApp::ALL`]'s order.
pub type Chords = [Option<Chord>; AnyApp::COUNT];

/// How long the app goes on asking to be in front, and how often.
const INSISTS_FOR: Duration = Duration::from_millis(1500);
const ASKS_EVERY: Duration = Duration::from_millis(100);

/// macOS, or a test's stand-in.
pub trait System {
    /// Puts the app out of sight, as its Hide menu does.
    fn hide(&self);
    /// Brings the app to the front.
    fn show(&self);
    /// Takes the keyboard for a floating window without coming to the front,
    /// where macOS lets [`System::show`] pass unheard.
    fn take_keys(&self);
    /// Whether they are taken now.
    fn has_keys(&self) -> bool;
    fn is_in_front(&self) -> bool;
    /// Whether closing the window leaves the app running, out of sight.
    fn stays(&self) -> bool {
        true
    }
    /// Whether the window may come up over an app that has the screen to
    /// itself. While it may, the app is not in the Dock: macOS allows it to no
    /// app that is.
    fn float(&self, on: bool);
    /// The shortcuts are the ones to show beside Open and Fill.
    fn show_menu(&mut self, unlocked: bool, open: Option<Chord>, fill: Option<Chord>);
    /// Claims these, and lets go of any others. False for one macOS refused.
    fn claim(&mut self, chords: Chords) -> [bool; AnyApp::COUNT];
    /// `None` where macOS has nothing to say about this copy.
    fn at_login(&self) -> Option<AtLogin>;
    fn open_at_login(&self, on: bool) -> Result<(), String>;
}

pub struct Desktop {
    calls: Receiver<Call>,
    system: Box<dyn System>,
    menu: Option<(bool, Option<Chord>, Option<Chord>, &'static str)>,
    claimed: Option<Chords>,
    /// The shortcuts in force, in [`AnyApp::ALL`]'s order: false for one that
    /// macOS refused.
    pub works: [bool; AnyApp::COUNT],
    pub at_login: Option<AtLogin>,
    floats: bool,
    /// Since when it has wanted to be in front, and when it last asked.
    coming: Cell<Option<(Instant, Instant)>>,
}

impl Desktop {
    /// macOS's own. Only on the main thread, and once in a process. `wake` is
    /// called after every call, so the window looks for it.
    pub fn system(wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let (calls, heard) = std::sync::mpsc::channel();
        let tell = move |call| {
            let _ = Sender::send(&calls, call);
            wake();
        };
        Some(Self::over(system(Arc::new(tell))?, heard))
    }

    /// Linux's, for the one copy that is open.
    #[cfg(target_os = "linux")]
    pub fn on_linux(only: &crate::linux::OnlyCopy, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (calls, heard) = std::sync::mpsc::channel();
        let tell = move |call| {
            let _ = Sender::send(&calls, call);
            wake();
        };
        Self::over(Box::new(crate::linux::Linux::new(Arc::new(tell), only)), heard)
    }

    pub fn over(system: Box<dyn System>, calls: Receiver<Call>) -> Self {
        let at_login = system.at_login();
        Self { calls, system, menu: None, claimed: None, works: [true; AnyApp::COUNT], at_login, floats: false, coming: Cell::new(None) }
    }

    pub fn next(&self) -> Option<Call> {
        self.calls.try_recv().ok()
    }

    pub fn hide(&self) {
        self.coming.set(None);
        self.system.hide();
    }

    pub fn show(&self) {
        let now = Instant::now();
        self.coming.set(Some((now, now)));
        self.system.show();
    }

    /// Asks again while macOS has not brought the app to the front: one that
    /// has only just left the Dock, to come up over a full-screen app, is
    /// now and then left behind it. When to look next, if it is to be looked
    /// at again.
    pub fn insist(&self, now: Instant) -> Option<Duration> {
        let (since, asked) = self.coming.get()?;
        if now.saturating_duration_since(since) >= INSISTS_FOR {
            self.coming.set(None);
            return None;
        }
        if now.saturating_duration_since(asked) >= ASKS_EVERY {
            if self.is_in_front() {
                self.coming.set(None);
                return None;
            }
            self.coming.set(Some((since, now)));
            self.system.show();
            if self.floats {
                self.system.take_keys();
            }
        }
        Some(ASKS_EVERY)
    }

    /// Whether what is typed comes here. A window that floats has to have
    /// taken the keyboard: macOS may call the app active while the one that
    /// has the screen to itself is still the one typed into.
    pub fn is_in_front(&self) -> bool {
        if self.floats {
            self.system.has_keys()
        } else {
            self.system.is_in_front()
        }
    }

    /// Tells egui that the window has the keyboard while it is taken for it.
    /// egui asks the window, which says no, and a text field without the
    /// keyboard passes over what is typed.
    pub fn focus(&self, input: &mut RawInput) {
        if !self.system.has_keys() {
            return;
        }
        input.focused = true;
        for event in &mut input.events {
            if let Event::WindowFocused(has) = event {
                *has = true;
            }
        }
        if let Some(window) = input.viewports.get_mut(&input.viewport_id) {
            window.focused = Some(true);
        }
    }

    /// See [`System::float`]. Asked before the window is shown.
    pub fn float(&mut self, on: bool) {
        if std::mem::replace(&mut self.floats, on) != on {
            self.system.float(on);
        }
    }

    pub fn floats(&self) -> bool {
        self.floats
    }

    /// Brings the menu and the shortcuts up to date with the window.
    pub fn follow(&mut self, unlocked: bool, shortcuts: &Shortcuts) {
        let chords = AnyApp::ALL.map(|which| which.chord(shortcuts));
        if self.claimed != Some(chords) {
            self.claimed = Some(chords);
            self.works = self.system.claim(chords);
        }
        let menu = (unlocked, shortcuts.open, shortcuts.picker, deskwarden_core::i18n::current().tag);
        if self.menu != Some(menu) {
            self.menu = Some(menu);
            self.system.show_menu(unlocked, shortcuts.open, shortcuts.picker);
        }
    }

    /// See [`System::stays`].
    pub fn stays(&self) -> bool {
        self.system.stays()
    }

    pub fn look_at_login(&mut self) {
        self.at_login = self.system.at_login();
    }

    /// What to tell the user, if it did not simply work.
    pub fn open_at_login(&mut self, on: bool) -> Option<&'static str> {
        let went = self.system.open_at_login(on);
        self.look_at_login();
        match (went, self.at_login) {
            (_, Some(AtLogin::NotAllowed)) if on => {
                Some(t("mac.login_items_ask"))
            }
            (Ok(()), _) => None,
            (Err(why), _) => {
                log::warn!("opening at login could not be changed: {why}");
                Some(t("mac.login_items_failed"))
            }
        }
    }
}

pub type Tell = Arc<dyn Fn(Call) + Send + Sync>;

/// The app's shield for the menu bar, `size` pixels square: black where it is
/// drawn, since macOS colours it to suit the bar.
pub fn menu_mark(size: u32) -> Vec<u8> {
    /// Samples a side for each pixel, for smooth edges.
    const FINE: u32 = 4;
    /// Half the gap between the quarters, in the artwork's units. At 18 points
    /// a thinner one closes up.
    const GAP: f32 = 0.8;
    let (wide, tall) = (24.0, 28.0);
    let scale = tall / size as f32;
    let inside = |x: f32, y: f32| {
        let on_gap = (x - 12.0).abs() < GAP || (y - 14.0).abs() < GAP;
        !on_gap && deskwarden_ui::theme::quadrant_outlines().iter().any(|quarter| holds(quarter, x, y))
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for (py, px) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))) {
        let hits = (0..FINE * FINE)
            .filter(|i| {
                let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / FINE as f32) * scale;
                inside(at(px, i % FINE) - (tall - wide) / 2.0, at(py, i / FINE))
            })
            .count() as u32;
        out.extend([0, 0, 0, (hits * 255 / (FINE * FINE)) as u8]);
    }
    out
}

/// Whether a closed outline holds this point.
fn holds(outline: &[eframe::egui::Pos2], x: f32, y: f32) -> bool {
    let ends = outline.iter().zip(outline.iter().cycle().skip(1));
    ends.filter(|(a, b)| (a.y > y) != (b.y > y) && x < (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x).count() % 2 == 1
}

#[cfg(target_os = "macos")]
fn system(tell: Tell) -> Option<Box<dyn System>> {
    Some(Box::new(mac::Mac::new(tell)?))
}

/// Anywhere else this crate is only built to be tested.
#[cfg(not(target_os = "macos"))]
fn system(_: Tell) -> Option<Box<dyn System>> {
    None
}

/// Whether macOS opened this copy because the user logged in. Only true while
/// the app is starting.
#[cfg(target_os = "macos")]
pub fn opened_by_login() -> bool {
    mac::opened_by_login()
}

#[cfg(target_os = "linux")]
pub use crate::linux::opened_by_login;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn opened_by_login() -> bool {
    false
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::OnceCell;
    use std::sync::Mutex;

    use crate::words::t;
    use global_hotkey::hotkey::HotKey;
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol};
    use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent, NSEventType, NSPanel, NSWindow,
        NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace, NSWorkspaceSessionDidResignActiveNotification,
        NSWorkspaceWillSleepNotification,
    };
    use objc2_foundation::{
        ns_string, NSAppleEventDescriptor, NSAppleEventManager, NSDistributedNotificationCenter, NSError,
        NSNotification, NSNotificationSuspensionBehavior, NSObject, NSPoint, NSRect, NSSize,
    };
    use tray_icon::menu::accelerator::Accelerator;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    use super::*;

    pub struct Mac {
        main: MainThreadMarker,
        menu: Option<InBar>,
        keys: Option<GlobalHotKeyManager>,
        held: [Option<HotKey>; AnyApp::COUNT],
        /// Which presses are whose; read by the handler.
        ids: Arc<Mutex<[Option<u32>; AnyApp::COUNT]>>,
        _ears: Retained<Ears>,
        typing: OnceCell<Retained<Typing>>,
    }

    struct InBar {
        _icon: TrayIcon,
        open: MenuItem,
        fill: MenuItem,
        lock: MenuItem,
        sync: MenuItem,
        quit: MenuItem,
    }

    impl Mac {
        pub fn new(tell: Tell) -> Option<Self> {
            let main = MainThreadMarker::new()?;
            let ids = Arc::new(Mutex::new([None; AnyApp::COUNT]));
            let (heard, to) = (ids.clone(), tell.clone());
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                let ids = *heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if event.state == HotKeyState::Pressed {
                    if let Some(at) = ids.iter().position(|id| *id == Some(event.id)) {
                        to(AnyApp::ALL[at].call());
                    }
                }
            }));
            let keys = GlobalHotKeyManager::new().map_err(|e| log::warn!("no shortcuts in other apps: {e}")).ok();
            let menu = InBar::new(tell.clone()).map_err(|e| log::warn!("no menu-bar icon: {e}")).ok();
            Some(Self { main, menu, keys, held: [None; AnyApp::COUNT], ids, _ears: Ears::listening(tell), typing: OnceCell::new() })
        }
    }

    impl Mac {
        fn leave_keys(&self) {
            if let Some(typing) = self.typing.get() {
                typing.orderOut(None);
            }
        }
    }

    define_class!(
        /// Takes the keyboard for the app's window while another app stays in
        /// front, as Spotlight does: only a panel may, and the app's window
        /// is not one. Nothing of it can be seen or clicked.
        // SAFETY: `NSPanel` asks nothing more of its subclasses, and this one
        // is not `Drop`.
        #[unsafe(super(NSPanel))]
        #[thread_kind = MainThreadOnly]
        #[name = "DeskwardenTyping"]
        #[ivars = Retained<NSWindow>]
        struct Typing;

        impl Typing {
            /// One without a title bar does not, unless it says so.
            #[unsafe(method(canBecomeKeyWindow))]
            fn can_become_key(&self) -> bool {
                true
            }

            #[unsafe(method(sendEvent:))]
            fn send_event(&self, event: &NSEvent) {
                let view = self.ivars().contentView();
                match (event.r#type(), view) {
                    (NSEventType::KeyDown, Some(view)) => view.keyDown(event),
                    (NSEventType::KeyUp, Some(view)) => view.keyUp(event),
                    (NSEventType::FlagsChanged, Some(view)) => view.flagsChanged(event),
                    // SAFETY: what `NSPanel` does with it.
                    _ => unsafe { msg_send![super(self), sendEvent: event] },
                }
            }
        }
    );

    impl Typing {
        fn into(window: &NSWindow, main: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(main).set_ivars(window.retain());
            let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1.0, 1.0));
            let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
            // SAFETY: `NSPanel`'s own way to make one, with what it takes.
            let this: Retained<Self> = unsafe {
                msg_send![
                    super(this),
                    initWithContentRect: frame,
                    styleMask: style,
                    backing: NSBackingStoreType::Buffered,
                    defer: false,
                ]
            };
            // SAFETY: it is ours to release, not macOS's when it closes.
            unsafe { this.setReleasedWhenClosed(false) };
            this.setCollectionBehavior(
                NSWindowCollectionBehavior::MoveToActiveSpace | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            this.setHidesOnDeactivate(false);
            this.setIgnoresMouseEvents(true);
            this.setHasShadow(false);
            this.setOpaque(false);
            this.setBackgroundColor(Some(&NSColor::clearColor()));
            this
        }
    }

    impl InBar {
        fn new(tell: Tell) -> Result<Self, Box<dyn std::error::Error>> {
            let open = MenuItem::with_id("open", t("mac.open_app"), true, None);
            let fill = MenuItem::with_id("fill", AnyApp::Fill.label(), true, None);
            let lock = MenuItem::with_id("lock", t("tray.lock"), false, None);
            let sync = MenuItem::with_id("sync", t("tray.sync"), false, None);
            let quit = MenuItem::with_id("quit", t("tray.quit"), true, None);
            let rule = PredefinedMenuItem::separator;
            let menu = Menu::with_items(&[&open, &fill, &rule(), &lock, &sync, &rule(), &quit])?;
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.0.as_str() {
                "open" => tell(Call::Open),
                "fill" => tell(Call::Fill),
                "lock" => tell(Call::Lock),
                "sync" => tell(Call::Sync),
                "quit" => tell(Call::Quit),
                _ => {}
            }));
            // Twice the 18 points macOS shows it at.
            const SIZE: u32 = 36;
            let icon = TrayIconBuilder::new()
                .with_icon(Icon::from_rgba(menu_mark(SIZE), SIZE, SIZE)?)
                .with_icon_as_template(true)
                .with_tooltip("Deskwarden")
                .with_menu(Box::new(menu))
                .build()?;
            Ok(Self { _icon: icon, open, fill, lock, sync, quit })
        }
    }

    impl System for Mac {
        fn hide(&self) {
            self.leave_keys();
            NSApplication::sharedApplication(self.main).hide(None);
        }

        fn show(&self) {
            let app = NSApplication::sharedApplication(self.main);
            app.unhide(None);
            // Its replacement needs macOS 14, and asks rather than tells.
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            // Over a full-screen app, whether or not macOS has made this one
            // the app in front yet.
            if app.activationPolicy() == NSApplicationActivationPolicy::Accessory {
                for window in app.windows().iter().filter(|w| w.styleMask().contains(NSWindowStyleMask::Titled)) {
                    window.orderFrontRegardless();
                }
            }
        }

        fn take_keys(&self) {
            let app = NSApplication::sharedApplication(self.main);
            let shown = app.windows().iter().find(|w| w.styleMask().contains(NSWindowStyleMask::Titled));
            let Some(window) = shown else { return };
            let typing = self.typing.get_or_init(|| Typing::into(&window, self.main));
            // Within the window it types into.
            typing.setFrameOrigin(window.frame().origin);
            typing.makeKeyAndOrderFront(None);
        }

        fn has_keys(&self) -> bool {
            self.typing.get().is_some_and(|typing| typing.isKeyWindow())
        }

        fn is_in_front(&self) -> bool {
            NSApplication::sharedApplication(self.main).isActive()
        }

        fn float(&self, on: bool) {
            let app = NSApplication::sharedApplication(self.main);
            let over = NSWindowCollectionBehavior::MoveToActiveSpace | NSWindowCollectionBehavior::FullScreenAuxiliary;
            let own = NSWindowCollectionBehavior::FullScreenPrimary;
            if !on {
                self.leave_keys();
            }
            let policy =
                if on { NSApplicationActivationPolicy::Accessory } else { NSApplicationActivationPolicy::Regular };
            // The menu-bar icon has a window too, without a title bar.
            for window in app.windows().iter().filter(|w| w.styleMask().contains(NSWindowStyleMask::Titled)) {
                let now = window.collectionBehavior();
                window.setCollectionBehavior(if on { now.difference(own) | over } else { now.difference(over) | own });
            }
            if !app.setActivationPolicy(policy) {
                log::warn!("macOS did not change whether the app is in the Dock");
            }
        }

        fn show_menu(&mut self, unlocked: bool, open: Option<Chord>, fill: Option<Chord>) {
            let Some(menu) = &self.menu else { return };
            // The language may have changed.
            menu.lock.set_text(t("tray.lock"));
            menu.sync.set_text(t("tray.sync"));
            menu.quit.set_text(t("tray.quit"));
            menu.lock.set_enabled(unlocked);
            menu.sync.set_enabled(unlocked);
            for (row, chord) in [(&menu.open, open), (&menu.fill, fill)] {
                let shown = chord.map(|chord| Accelerator::new(Some(chord.mods), chord.code));
                if let Err(e) = row.set_accelerator(shown) {
                    log::warn!("the menu could not show its shortcut: {e}");
                }
            }
        }

        fn claim(&mut self, chords: Chords) -> [bool; AnyApp::COUNT] {
            let Some(keys) = &self.keys else { return chords.map(|chord| chord.is_none()) };
            // All let go before any is claimed: two may have changed places.
            for old in self.held.iter_mut().filter_map(Option::take) {
                if let Err(e) = keys.unregister(old) {
                    log::warn!("a shortcut could not be let go: {e}");
                }
            }
            let mut works = [true; AnyApp::COUNT];
            for ((chord, held), works) in chords.iter().zip(&mut self.held).zip(&mut works) {
                let Some(chord) = chord else { continue };
                let key = HotKey::new(Some(chord.mods), chord.code);
                match keys.register(key) {
                    Ok(()) => *held = Some(key),
                    Err(e) => {
                        log::warn!("macOS refused the shortcut {chord}: {e}");
                        *works = false;
                    }
                }
            }
            *self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                self.held.map(|held| held.map(|key| key.id()));
            works
        }

        fn at_login(&self) -> Option<AtLogin> {
            let service = login_service()?;
            // SAFETY: `status` takes nothing and returns an `NSInteger`.
            let status: isize = unsafe { msg_send![&service, status] };
            Some(match status {
                1 => AtLogin::On,
                2 => AtLogin::NotAllowed,
                // Never asked for, or not found: macOS says either of an app
                // that has not been registered.
                _ => AtLogin::Off,
            })
        }

        fn open_at_login(&self, on: bool) -> Result<(), String> {
            let service = login_service().ok_or("macOS has no login items")?;
            // SAFETY: both take an error to fill in and return a `BOOL`.
            let went: Result<(), Retained<NSError>> = unsafe {
                if on {
                    msg_send![&service, registerAndReturnError: _]
                } else {
                    msg_send![&service, unregisterAndReturnError: _]
                }
            };
            went.map_err(|e| e.localizedDescription().to_string())
        }
    }

    #[link(name = "ServiceManagement", kind = "framework")]
    extern "C" {}

    /// This app as a login item.
    fn login_service() -> Option<Retained<AnyObject>> {
        let class = AnyClass::get(c"SMAppService")?;
        // SAFETY: a class property that returns an object, from macOS 13 on.
        unsafe { msg_send![class, mainAppService] }
    }

    pub fn opened_by_login() -> bool {
        /// `keyAEPropData` and `keyAELaunchedAsLogInItem`.
        const DATA: u32 = u32::from_be_bytes(*b"prdt");
        const LOGIN: u32 = u32::from_be_bytes(*b"lgit");
        let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else { return false };
        // SAFETY: takes a four-letter code and returns a descriptor or nil.
        let why: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![&event, paramDescriptorForKeyword: DATA] };
        why.is_some_and(|why| why.enumCodeValue() == LOGIN)
    }

    struct EarsIvars {
        tell: Tell,
    }

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements, and this has no
        // `Drop`.
        #[unsafe(super(NSObject))]
        #[ivars = EarsIvars]
        struct Ears;

        // SAFETY: `NSObjectProtocol` has no safety requirements.
        unsafe impl NSObjectProtocol for Ears {}

        impl Ears {
            // SAFETY: as macOS calls an observer: one notification, no answer.
            #[unsafe(method(deskwardenGoingToSleep:))]
            fn going_to_sleep(&self, _: &NSNotification) {
                (self.ivars().tell)(Call::Away(AwayEvent::Suspending));
            }

            // SAFETY: the same.
            #[unsafe(method(deskwardenScreenLocked:))]
            fn screen_locked(&self, _: &NSNotification) {
                (self.ivars().tell)(Call::Away(AwayEvent::WorkstationLocked));
            }
        }
    );

    impl Ears {
        fn listening(tell: Tell) -> Retained<Self> {
            let ears = Self::alloc().set_ivars(EarsIvars { tell });
            // SAFETY: `NSObject`'s own `init`.
            let ears: Retained<Self> = unsafe { msg_send![super(ears), init] };
            let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
            let locked = sel!(deskwardenScreenLocked:);
            // SAFETY: the selectors are the two methods above, each taking the
            // one notification.
            unsafe {
                workspace.addObserver_selector_name_object(
                    &ears,
                    sel!(deskwardenGoingToSleep:),
                    Some(NSWorkspaceWillSleepNotification),
                    None,
                );
                // Another user's turn at this Mac.
                workspace.addObserver_selector_name_object(
                    &ears,
                    locked,
                    Some(NSWorkspaceSessionDidResignActiveNotification),
                    None,
                );
                // At once: macOS otherwise holds these back from an app that
                // is not in front, which is when they matter.
                NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object_suspensionBehavior(
                    &ears,
                    locked,
                    Some(ns_string!("com.apple.screenIsLocked")),
                    None,
                    NSNotificationSuspensionBehavior::DeliverImmediately,
                );
            }
            ears
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// What was asked of macOS, in order, and what it answers.
    #[derive(Default)]
    pub(crate) struct Asked {
        pub said: Vec<String>,
        pub refuses: bool,
        /// Another app stays in front, whatever is asked.
        pub behind: bool,
        pub keys: bool,
        pub at_login: Option<AtLogin>,
    }

    pub(crate) struct Pretend(pub Rc<RefCell<Asked>>);

    impl System for Pretend {
        fn hide(&self) {
            self.0.borrow_mut().keys = false;
            self.0.borrow_mut().said.push("hide".into());
        }

        fn show(&self) {
            self.0.borrow_mut().said.push("show".into());
        }

        fn take_keys(&self) {
            self.0.borrow_mut().keys = true;
            self.0.borrow_mut().said.push("keys".into());
        }

        fn has_keys(&self) -> bool {
            self.0.borrow().keys
        }

        fn is_in_front(&self) -> bool {
            !self.0.borrow().behind
        }

        fn float(&self, on: bool) {
            self.0.borrow_mut().said.push(if on { "float" } else { "land" }.into());
        }

        fn show_menu(&mut self, unlocked: bool, open: Option<Chord>, fill: Option<Chord>) {
            let [open, fill] = [open, fill].map(|chord| chord.map(|chord| chord.to_string()).unwrap_or_default());
            let lock = if unlocked { "unlocked" } else { "locked" };
            self.0.borrow_mut().said.push(format!("menu {lock} {open} {fill}"));
        }

        fn claim(&mut self, chords: Chords) -> [bool; AnyApp::COUNT] {
            let mut asked = self.0.borrow_mut();
            let text = chords.map(|c| c.map(|c| c.to_string()).unwrap_or_default()).join(",");
            asked.said.push(format!("claim {text}"));
            let refuses = asked.refuses;
            chords.map(|chord| chord.is_none() || !refuses)
        }

        fn at_login(&self) -> Option<AtLogin> {
            self.0.borrow().at_login
        }

        fn open_at_login(&self, on: bool) -> Result<(), String> {
            let mut asked = self.0.borrow_mut();
            if asked.refuses {
                return Err("no".into());
            }
            asked.at_login = Some(if on { AtLogin::On } else { AtLogin::Off });
            Ok(())
        }
    }

    /// A desktop that hears `Sender`'s calls, and what it asked of macOS.
    pub(crate) fn pretend() -> (Desktop, Sender<Call>, Rc<RefCell<Asked>>) {
        let asked = Rc::new(RefCell::new(Asked { at_login: Some(AtLogin::Off), ..Asked::default() }));
        let (calls, heard) = std::sync::mpsc::channel();
        (Desktop::over(Box::new(Pretend(asked.clone())), heard), calls, asked)
    }

    #[test]
    fn the_app_asks_again_until_it_is_in_front_and_then_leaves_it() {
        let asked = Rc::new(RefCell::new(Asked { behind: true, ..Asked::default() }));
        let mut desktop = Desktop::over(Box::new(Pretend(asked.clone())), std::sync::mpsc::channel().1);
        let shows = || asked.borrow().said.iter().filter(|said| *said == "show").count();
        let at = |millis| Instant::now() + Duration::from_millis(millis);
        assert!(desktop.insist(at(0)).is_none(), "nobody asked for it");

        desktop.show();
        assert!(desktop.insist(at(0)).is_some() && shows() == 1, "asked again at once");
        assert!(desktop.insist(at(150)).is_some() && shows() == 2);
        assert_eq!(asked.borrow().said, ["show", "show"], "an ordinary window waits its turn");
        asked.borrow_mut().behind = false;
        assert!(desktop.insist(at(300)).is_none() && shows() == 2);
        // Another app the user goes to afterwards keeps its place.
        asked.borrow_mut().behind = true;
        assert!(desktop.insist(at(450)).is_none() && shows() == 2);

        // Not for ever, and not once it is to be out of sight.
        desktop.show();
        assert!(desktop.insist(at(2000)).is_none() && desktop.insist(at(100)).is_none() && shows() == 3);
        desktop.show();
        desktop.hide();
        assert!(desktop.insist(at(150)).is_none() && shows() == 4);

        // One that floats takes the keyboard where it is, even if macOS says
        // the app is active.
        desktop.float(true);
        asked.borrow_mut().behind = false;
        asked.borrow_mut().said.clear();
        desktop.show();
        assert_eq!(asked.borrow().said, ["show"]);
        assert!(desktop.insist(at(150)).is_some());
        assert_eq!(asked.borrow().said, ["show", "show", "keys"]);
        assert!(desktop.is_in_front() && desktop.insist(at(300)).is_none(), "and then has what it wanted");

        // egui heard from the window itself that it has no keyboard.
        let heard = || RawInput { focused: false, events: vec![Event::WindowFocused(false)], ..RawInput::default() };
        let mut input = heard();
        desktop.focus(&mut input);
        assert!(input.focused && input.events == [Event::WindowFocused(true)]);
        assert_eq!(input.viewport().focused, Some(true));
        desktop.hide();
        let mut input = heard();
        desktop.focus(&mut input);
        assert!(!input.focused && input.events == [Event::WindowFocused(false)], "nothing is taken any more");
    }

    #[test]
    fn macos_is_asked_again_only_when_something_changed() {
        let (mut desktop, _, asked) = pretend();
        let mut keys = Shortcuts::default();
        desktop.follow(false, &keys);
        desktop.follow(false, &keys);
        assert_eq!(asked.borrow().said, ["claim CTRL+ALT+D,CTRL+ALT+B,", "menu locked CTRL+ALT+D CTRL+ALT+B"]);
        asked.borrow_mut().said.clear();
        desktop.follow(true, &keys);
        assert_eq!(asked.borrow().said, ["menu unlocked CTRL+ALT+D CTRL+ALT+B"], "unlocking claims nothing again");
        keys.open = None;
        keys.lock = Chord::parse("CTRL+ALT+L");
        asked.borrow_mut().refuses = true;
        desktop.follow(true, &keys);
        assert_eq!(desktop.works, [true, false, false], "an unset shortcut is not a refused one");
    }

    #[test]
    fn opening_at_login_says_what_the_user_has_to_do() {
        let (mut desktop, _, asked) = pretend();
        assert_eq!(desktop.open_at_login(true), None);
        assert_eq!(desktop.at_login, Some(AtLogin::On));
        asked.borrow_mut().refuses = true;
        asked.borrow_mut().at_login = Some(AtLogin::NotAllowed);
        assert!(desktop.open_at_login(true).unwrap().contains("Login Items"));
        asked.borrow_mut().at_login = Some(AtLogin::Off);
        assert_eq!(desktop.open_at_login(true), Some(t("mac.login_items_failed")));
    }

    #[test]
    fn the_menu_bars_shield_is_a_shield_in_four_quarters() {
        let size = 36;
        let mark = menu_mark(size);
        assert_eq!(mark.len(), (size * size * 4) as usize);
        assert!(mark.chunks(4).all(|p| p[..3] == [0, 0, 0]), "macOS gives it its colour");
        let alpha = |x: u32, y: u32| mark[((y * size + x) * 4 + 3) as usize];
        for (x, y) in [(10, 9), (26, 9), (10, 22), (26, 22)] {
            assert_eq!(alpha(x, y), 255, "the quarter at {x},{y}");
        }
        for (x, y) in [(0, 0), (35, 35), (0, 35), (18, 9), (10, 18)] {
            assert!(alpha(x, y) < 128, "a corner or a gap is filled at {x},{y}");
        }
    }
}
