//! Typing a login into another app.
//!
//! The app in front is looked at before this one comes forward, and the keys
//! go to that app alone: macOS is given its process, not "whatever has the
//! keyboard". Before every step the app is asked again whether it is still in
//! front, with the same window as before.
//!
//! macOS allows none of it until the user switches this app on in System
//! Settings > Privacy & Security > Accessibility.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use deskwarden_core::fill_choice::{self, FillAction, FillChoice};
use deskwarden_core::key_plan::{run, Keyboard, Plan};
use deskwarden_core::vault_bridge::VaultItem;

/// How long the app has to come back to the front once this one is hidden.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const COMES_BACK: Duration = Duration::from_secs(3);
/// What it then needs to give its field the keyboard again.
const SETTLES: Duration = Duration::from_millis(200);

/// The app to type into, and which of its windows.
#[derive(Clone)]
pub struct Target {
    pub pid: i32,
    /// As the Dock names it.
    pub app: String,
    /// It shows websites, so its own name says nothing about the login.
    pub browser: bool,
    /// Its window's title, where macOS may be asked for it.
    pub title: String,
    /// `None` when the app would not say which window it is.
    pub window: Option<Window>,
}

/// macOS, or a test's stand-in.
pub trait Hands: Send + Sync {
    /// The app in front, unless it is this one. On the main thread.
    fn in_front(&self) -> Option<Target>;
    /// Whether macOS lets this app type into others.
    fn allowed(&self) -> bool;
    /// Has macOS show the user where to allow it.
    fn ask_to_be_allowed(&self);
    /// Types into the target, once it is in front.
    fn type_into(&self, target: &Target, plan: &Plan) -> Result<(), String>;
}

/// Types one login at a time, away from the window.
pub struct Filler {
    pub hands: Arc<dyn Hands>,
    busy: Arc<AtomicBool>,
    tell: Sender<Result<(), String>>,
    told: Receiver<Result<(), String>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Filler {
    /// macOS's own. `wake` is called when the typing has ended.
    pub fn system(wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        Some(Self::over(system()?, wake))
    }

    pub fn over(hands: Arc<dyn Hands>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tell, told) = std::sync::mpsc::channel();
        Self { hands, busy: Arc::default(), tell, told, wake: Arc::new(wake) }
    }

    pub fn is_typing(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// How the last one went, once.
    pub fn ended(&self) -> Option<Result<(), String>> {
        self.told.try_recv().ok()
    }

    /// Types `plan`. Nothing happens while another is being typed.
    pub fn start(&self, target: Target, plan: Plan) {
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let (hands, busy, tell, wake) = (self.hands.clone(), self.busy.clone(), self.tell.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let went = hands.type_into(&target, &plan);
            // Wiped before anyone hears that it is over.
            drop(plan);
            busy.store(false, Ordering::SeqCst);
            let _ = tell.send(went);
            wake();
        });
    }
}

/// What typing `choice` out of `item` takes, or why it cannot be.
pub fn plan_for(item: &VaultItem, choice: &FillChoice) -> Result<Plan, String> {
    let code = fill_choice::needs_a_one_time_code(item, choice).then(|| crate::pane::code_now(item)).flatten();
    match fill_choice::fill_action(item, code.as_ref().map(|code| code.as_str()), choice) {
        Ok(FillAction::Sequence(plan)) => Ok(plan),
        Ok(FillAction::Default) => {
            let login = item.login.as_ref();
            let user = login.and_then(|l| l.username.as_deref()).unwrap_or("");
            let password = login.and_then(|l| l.password.as_deref()).map_or("", |p| p.as_str());
            fill_choice::default_plan(user, password)
        }
        Err(refusal) => Err(refusal.message()),
    }
}

/// Runs `plan` once `keys` says the target is in front, and not at all if that
/// never happens.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn type_when_in_front<K: Keyboard>(keys: &K, target: &Target, plan: &Plan, patience: Duration) -> Result<(), String> {
    let hwnd = target.pid as isize;
    let until = Instant::now() + patience;
    while !keys.holds_foreground(hwnd) {
        if Instant::now() >= until {
            return Err(format!("{} didn\u{2019}t come back to the front, so nothing was typed.", target.app));
        }
        keys.wait(Duration::from_millis(30));
    }
    keys.wait(SETTLES);
    run(keys, hwnd, plan)
}

/// A web browser's bundle, by how its identifier begins.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_browser(bundle: &str) -> bool {
    const BROWSERS: [&str; 18] = [
        "com.apple.safari",
        "com.google.chrome",
        "org.chromium.chromium",
        "com.microsoft.edgemac",
        "com.brave.browser",
        "org.mozilla.firefox",
        "org.mozilla.nightly",
        "company.thebrowser.",
        "com.operasoftware.",
        "com.vivaldi.vivaldi",
        "com.kagi.kagimacos",
        "com.duckduckgo.macos.browser",
        "org.torproject.torbrowser",
        "app.zen-browser.",
        "net.waterfox.",
        "io.gitlab.librewolf",
        "ru.yandex.desktop.yandex-browser",
        "ai.perplexity.comet",
    ];
    let bundle = bundle.to_ascii_lowercase();
    BROWSERS.iter().any(|browser| bundle.starts_with(browser))
}

/// The Mac's number for a key, by its name in a sequence. Not by what is
/// printed on it: these are the same on every layout.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn key_code(token: &str) -> Option<u16> {
    Some(match token {
        "ENTER" => 36,
        "TAB" => 48,
        "SPACE" => 49,
        "BACKSPACE" | "BKSP" | "BS" => 51,
        "ESC" => 53,
        // Where a Mac's full keyboard has Help.
        "INSERT" | "INS" => 114,
        "HOME" => 115,
        "PGUP" => 116,
        "DELETE" | "DEL" => 117,
        "END" => 119,
        "PGDN" => 121,
        "LEFT" => 123,
        "RIGHT" => 124,
        "DOWN" => 125,
        "UP" => 126,
        "F1" => 122,
        "F2" => 120,
        "F3" => 99,
        "F4" => 118,
        "F5" => 96,
        "F6" => 97,
        "F7" => 98,
        "F8" => 100,
        "F9" => 101,
        "F10" => 109,
        "F11" => 103,
        "F12" => 111,
        _ => return None,
    })
}

#[cfg(target_os = "macos")]
pub use mac::Window;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(target_os = "macos"))]
#[derive(Clone, PartialEq)]
pub struct Window;

#[cfg(target_os = "macos")]
fn system() -> Option<Arc<dyn Hands>> {
    Some(Arc::new(mac::Mac))
}

#[cfg(not(target_os = "macos"))]
fn system() -> Option<Arc<dyn Hands>> {
    None
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ptr::NonNull;

    use deskwarden_core::key_plan::ModSet;
    use deskwarden_core::key_sequence::KeyDef;
    use objc2_app_kit::NSWorkspace;
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
    use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID};

    use super::*;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn AXIsProcessTrustedWithOptions(options: Option<&CFDictionary>) -> u8;
        fn AXUIElementCreateApplication(pid: i32) -> Option<NonNull<CFType>>;
        fn AXUIElementSetMessagingTimeout(element: &CFType, seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: *mut *mut CFType) -> i32;
    }

    /// One window of another app, as macOS tells them apart.
    #[derive(Clone, PartialEq)]
    pub struct Window(CFRetained<CFType>);

    // SAFETY: an `AXUIElement` is a process and an identifier that never
    // change; it is only compared, retained and released, which Core
    // Foundation allows on any thread.
    unsafe impl Send for Window {}
    // SAFETY: the same.
    unsafe impl Sync for Window {}

    /// Another app, to be asked about itself.
    struct App(CFRetained<CFType>);

    impl App {
        fn new(pid: i32) -> Option<Self> {
            // SAFETY: takes any number, and what it returns is ours to release.
            let app = unsafe { CFRetained::from_raw(AXUIElementCreateApplication(pid)?) };
            // SAFETY: `app` is an `AXUIElement`. A stuck app is not waited for.
            unsafe { AXUIElementSetMessagingTimeout(&app, 1.0) };
            Some(Self(app))
        }

        fn is_in_front(&self) -> bool {
            attribute(&self.0, "AXFrontmost")
                .is_some_and(|front| front.downcast_ref::<CFBoolean>().is_some_and(CFBoolean::as_bool))
        }

        fn window(&self) -> Option<Window> {
            attribute(&self.0, "AXFocusedWindow").map(Window)
        }
    }

    fn attribute(element: &CFType, name: &'static str) -> Option<CFRetained<CFType>> {
        let mut value = std::ptr::null_mut();
        // SAFETY: `element` is an `AXUIElement`, and `value` is written only
        // where the answer is 0, with something that is ours to release.
        let went = unsafe { AXUIElementCopyAttributeValue(element, &CFString::from_static_str(name), &mut value) };
        let value = NonNull::new(value).filter(|_| went == 0)?;
        // SAFETY: as above.
        Some(unsafe { CFRetained::from_raw(value) })
    }

    pub struct Mac;

    impl Hands for Mac {
        fn in_front(&self) -> Option<Target> {
            let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            let pid = front.processIdentifier();
            if pid == std::process::id() as i32 {
                return None;
            }
            let window = App::new(pid).and_then(|app| app.window());
            let title = window
                .as_ref()
                .and_then(|window| attribute(&window.0, "AXTitle"))
                .and_then(|title| title.downcast_ref::<CFString>().map(ToString::to_string))
                .unwrap_or_default();
            Some(Target {
                pid,
                app: front.localizedName().map(|name| name.to_string()).unwrap_or_default(),
                browser: front.bundleIdentifier().is_some_and(|bundle| is_browser(&bundle.to_string())),
                title,
                window,
            })
        }

        fn allowed(&self) -> bool {
            // SAFETY: takes nothing and answers yes or no.
            unsafe { AXIsProcessTrusted() != 0 }
        }

        fn ask_to_be_allowed(&self) {
            // `kAXTrustedCheckOptionPrompt`.
            let prompt = CFString::from_static_str("AXTrustedCheckOptionPrompt");
            let options = CFDictionary::from_slices(&[&*prompt], &[CFBoolean::new(true)]);
            // SAFETY: the one key it reads, with the kind of value it takes.
            unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
        }

        fn type_into(&self, target: &Target, plan: &Plan) -> Result<(), String> {
            if !self.allowed() {
                return Err("macOS doesn\u{2019}t let Deskwarden type into other apps yet.".into());
            }
            let keys = Keys::new(target).ok_or("macOS couldn\u{2019}t make the key presses.")?;
            type_when_in_front(&keys, target, plan, COMES_BACK)
        }
    }

    struct Keys<'a> {
        target: &'a Target,
        app: App,
        /// Its own state, so a key the user still holds down is not added.
        source: CFRetained<CGEventSource>,
    }

    impl<'a> Keys<'a> {
        fn new(target: &'a Target) -> Option<Self> {
            let source = CGEventSource::new(CGEventSourceStateID::Private)?;
            Some(Self { target, app: App::new(target.pid)?, source })
        }

        /// One key down and up again, to the target and nothing else.
        fn press(&self, code: u16, change: impl Fn(&CGEvent)) -> Result<(), String> {
            for down in [true, false] {
                let event = CGEvent::new_keyboard_event(Some(&self.source), code, down)
                    .ok_or("macOS couldn\u{2019}t make a key press.")?;
                change(&event);
                CGEvent::post_to_pid(self.target.pid, Some(&event));
            }
            Ok(())
        }
    }

    impl Keyboard for Keys<'_> {
        fn holds_foreground(&self, _: isize) -> bool {
            self.app.is_in_front() && self.app.window() == self.target.window
        }

        fn type_text(&self, text: &str, rate: Duration) -> Result<(), String> {
            for letter in text.chars() {
                let mut units = [0; 2];
                let units = letter.encode_utf16(&mut units);
                self.press(0, |event| {
                    CGEvent::set_flags(Some(event), CGEventFlags::empty());
                    // SAFETY: `units` is that many units long, and is copied.
                    unsafe { CGEvent::keyboard_set_unicode_string(Some(event), units.len() as _, units.as_ptr()) };
                })?;
                self.wait(rate * units.len() as u32);
            }
            Ok(())
        }

        fn press_key(&self, key: &'static KeyDef, mods: ModSet) -> Result<(), String> {
            let code = key_code(key.token).ok_or_else(|| format!("A Mac has no {} key.", key.label))?;
            let held = [
                (mods.shift, CGEventFlags::MaskShift),
                (mods.ctrl, CGEventFlags::MaskControl),
                (mods.alt, CGEventFlags::MaskAlternate),
            ];
            let held = held.iter().filter(|(on, _)| *on).fold(CGEventFlags::empty(), |all, (_, flag)| all | *flag);
            self.press(code, |event| {
                // An arrow's own flags say that it is an arrow.
                CGEvent::set_flags(Some(event), CGEvent::flags(Some(event)) | held);
            })?;
            self.wait(deskwarden_core::key_plan::DEFAULT_RATE);
            Ok(())
        }

        fn wait(&self, how_long: Duration) {
            std::thread::sleep(how_long);
        }

        fn describe(&self, _: isize) -> String {
            format!("\u{201C}{}\u{201D}", self.target.app)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use deskwarden_core::key_plan::{ModSet, Step};
    use deskwarden_core::key_sequence::{KeyDef, KEYS};
    use std::cell::{Cell, RefCell};
    use std::sync::Mutex;

    /// An app in front, and what was typed into it.
    pub(crate) struct Pretend {
        pub front: Mutex<Option<Target>>,
        pub allowed: AtomicBool,
        pub asked: AtomicBool,
        pub typed: Mutex<Vec<String>>,
        pub fails: AtomicBool,
    }

    pub(crate) fn slack() -> Target {
        Target { pid: 7, app: "Slack".into(), browser: false, title: "Sign in".into(), window: None }
    }

    pub(crate) fn pretend() -> Arc<Pretend> {
        Arc::new(Pretend {
            front: Mutex::new(Some(slack())),
            allowed: AtomicBool::new(true),
            asked: AtomicBool::default(),
            typed: Mutex::default(),
            fails: AtomicBool::default(),
        })
    }

    pub(crate) fn words(plan: &Plan) -> String {
        plan.steps()
            .iter()
            .map(|step| match step {
                Step::Text { text, .. } => text.clone(),
                Step::Key { key, .. } => format!("<{}>", key.token),
                Step::Wait(_) => "<wait>".into(),
            })
            .collect()
    }

    impl Hands for Pretend {
        fn in_front(&self) -> Option<Target> {
            self.front.lock().unwrap().clone()
        }

        fn allowed(&self) -> bool {
            self.allowed.load(Ordering::SeqCst)
        }

        fn ask_to_be_allowed(&self) {
            self.asked.store(true, Ordering::SeqCst);
        }

        fn type_into(&self, target: &Target, plan: &Plan) -> Result<(), String> {
            if self.fails.load(Ordering::SeqCst) {
                return Err("Slack went away.".into());
            }
            self.typed.lock().unwrap().push(format!("{}: {}", target.app, words(plan)));
            Ok(())
        }
    }

    /// In front only from one look to another.
    struct Keys {
        looks: Cell<usize>,
        front: std::ops::Range<usize>,
        typed: RefCell<String>,
    }

    impl Keyboard for Keys {
        fn holds_foreground(&self, _: isize) -> bool {
            self.looks.set(self.looks.get() + 1);
            self.front.contains(&self.looks.get())
        }

        fn type_text(&self, text: &str, _: Duration) -> Result<(), String> {
            self.typed.borrow_mut().push_str(text);
            Ok(())
        }

        fn press_key(&self, key: &'static KeyDef, _: ModSet) -> Result<(), String> {
            self.typed.borrow_mut().push_str(key.token);
            Ok(())
        }

        fn wait(&self, _: Duration) {}
    }

    fn typed(front: std::ops::Range<usize>, patience: Duration) -> (Result<(), String>, String) {
        let keys = Keys { looks: Cell::new(0), front, typed: RefCell::default() };
        let plan = fill_choice::default_plan("ann", "secret").unwrap();
        let went = type_when_in_front(&keys, &slack(), &plan, patience);
        (went, keys.typed.into_inner())
    }

    #[test]
    fn nothing_is_typed_until_the_app_is_back_and_no_more_once_it_is_gone() {
        let long = Duration::from_secs(20);
        assert_eq!(typed(3..99, long), (Ok(()), "annTABsecret".into()));
        let (went, text) = typed(99..100, Duration::ZERO);
        assert!(went.unwrap_err().contains("Slack") && text.is_empty());
        // Found, then seen for the name and the Tab.
        let (went, text) = typed(1..4, long);
        assert!(went.is_err());
        assert_eq!(text, "annTAB", "the password went to a window that had gone");
    }

    #[test]
    fn every_key_a_sequence_can_name_is_on_a_mac() {
        for key in KEYS {
            assert!(key_code(key.token).is_some(), "{} has no code", key.token);
        }
    }

    #[test]
    fn a_browser_is_told_by_its_bundle() {
        for bundle in ["com.apple.Safari", "com.google.Chrome.canary", "org.mozilla.firefox", "company.thebrowser.Browser"] {
            assert!(is_browser(bundle), "{bundle}");
        }
        for bundle in ["com.tinyspeck.slackmacgap", "com.apple.TextEdit", "com.google.drivefs", "org.mozilla.thunderbird", ""] {
            assert!(!is_browser(bundle), "{bundle}");
        }
    }
}
