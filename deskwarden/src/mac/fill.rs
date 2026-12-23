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

use crate::words::{t, tf};
use deskwarden_core::fill_choice::{self, FillAction, FillChoice};
use deskwarden_core::key_plan::{self, run, Keyboard, Plan};
use deskwarden_core::page_address::{self, DocumentVerdict, PageAddress};
use deskwarden_core::mac_apps::MacApp;
use deskwarden_core::vault_bridge::VaultItem;

use crate::boxes::{type_into_boxes, Form};
use crate::panel::Place;

/// How long the app has to come back to the front once this one is hidden.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub(crate) const COMES_BACK: Duration = Duration::from_secs(3);
/// What it then needs to give its field the keyboard again.
const SETTLES: Duration = Duration::from_millis(200);

/// The app to type into, and which of its windows.
#[derive(Clone)]
pub struct Target {
    pub pid: i32,
    /// As the Dock names it.
    pub app: String,
    /// The identifier its maker gave it, where it has one.
    pub bundle: Option<String>,
    /// It shows websites, so its own name says nothing about the login.
    pub browser: bool,
    /// Its window's title, where macOS may be asked for it.
    pub title: String,
    /// The website a browser is showing, where that could be told.
    pub page: Option<PageAddress>,
    /// `None` when the app would not say which window it is.
    pub window: Option<Window>,
    /// Where that window is, for the panel to be put over it.
    pub over: Option<Place>,
}

impl Target {
    /// What the user would call the place: the website's name, or the app's.
    pub fn place(&self) -> &str {
        let host = self.page.as_ref().and_then(|page| page.url.host_str());
        host.map_or(&self.app, |host| host.strip_prefix("www.").unwrap_or(host))
    }

    /// `named` with the place in it, or `unnamed` where nobody says which app
    /// is in front.
    pub fn words(&self, named: &'static str, unnamed: &'static str) -> String {
        match self.place() {
            "" => t(unnamed).to_string(),
            place => tf(named, &[("app", place)]),
        }
    }

    /// What a login can be kept for. Not a browser: every website is one app
    /// there, and a login has its own list of those.
    pub fn keeps(&self) -> Option<MacApp> {
        let bundle = self.bundle.as_ref().filter(|bundle| !self.browser && !bundle.is_empty())?;
        Some(MacApp { bundle: bundle.clone(), name: self.app.clone() })
    }
}

/// What a browser's window says about the page in it. Each is the browser's
/// own word: a page's elements are never looked into, so none can pose as the
/// address bar or as another page. **Never logged.**
#[derive(Default)]
pub(crate) struct Seen {
    /// The address of the page the keyboard is in.
    pub under_the_keyboard: Option<String>,
    /// The address of every page in the window: the tab's, and an extension's
    /// or a side panel's.
    pub pages: Vec<String>,
    /// What stands in the first field outside them that reads as an address.
    /// It may be shortened, or half typed.
    pub bar: Option<String>,
}

impl Seen {
    /// The page the user is on, or `None` where these do not agree on one.
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    pub fn page(&self) -> Option<PageAddress> {
        let whole = |text: &String| {
            let url = page_address::has_scheme(text.trim()).then(|| page_address::parse(text)).flatten()?;
            Some(PageAddress { url, complete: true })
        };
        if let Some(page) = self.under_the_keyboard.as_ref().and_then(whole) {
            return Some(page);
        }
        let pages: Vec<PageAddress> = self.pages.iter().filter_map(whole).collect();
        let Some(bar) = &self.bar else {
            let first = pages.first()?;
            let one_site = pages.iter().all(|page| page.url.origin() == first.url.origin());
            return one_site.then(|| first.clone());
        };
        let shown = page_address::parse(bar)?;
        for page in &pages {
            if let DocumentVerdict::Agrees(url) = page_address::document_verdict(&shown, Some(page.url.as_str())) {
                return Some(PageAddress { url, complete: true });
            }
        }
        // A page is there, and it is not the one in the bar: an address being
        // typed.
        let complete = page_address::has_scheme(bar.trim());
        pages.is_empty().then_some(PageAddress { url: shown, complete })
    }
}

/// What to type.
pub struct Job {
    /// All of it, from wherever the keyboard is.
    pub whole: Plan,
    /// A username and its password apart, for a window whose boxes for them
    /// can be told.
    pub halves: Option<(Plan, Plan)>,
}

impl Job {
    /// The username, Tab and the password.
    pub fn login(username: &str, password: &str) -> Result<Self, String> {
        let half = |words: &str| {
            let values = key_plan::Resolved { username, password, totp: None, custom: vec![] };
            key_plan::plan(&deskwarden_core::key_sequence::parse(words), &values).map_err(|refusal| refusal.message())
        };
        let whole = fill_choice::default_plan(username, password)?;
        let halves = if username.is_empty() || password.is_empty() { None } else { Some((half("{USERNAME}")?, half("{PASSWORD}")?)) };
        Ok(Self { whole, halves })
    }
}

/// Where the user turns Fill on in this app, and whether they have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Off,
    /// The desktop is asking them.
    Asking,
    On,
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
    fn type_into(&self, target: &Target, job: &Job) -> Result<(), String>;
    /// Types into this app's own window, for as long as `open` says so.
    fn type_here(&self, plan: &Plan, open: &AtomicBool) -> Result<(), String>;
    /// `None` where there is nothing to turn on in this app.
    fn switch(&self) -> Option<Switch> {
        None
    }
    fn turn_off(&self) {}
    /// Why it could not be turned on, said once.
    fn trouble(&self) -> Option<String> {
        None
    }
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

    /// Types `job`. Nothing happens while another is being typed.
    pub fn start(&self, target: Target, job: Job) {
        let hands = self.hands.clone();
        self.type_away(self.tell.clone(), move || hands.type_into(&target, &job));
    }

    /// Types `plan`, which holds made-up words, into this app's own window for
    /// as long as `open` says so. Answers where to hear how that went.
    pub fn try_out(&self, plan: Plan, open: Arc<AtomicBool>) -> Option<Receiver<Result<(), String>>> {
        let (tell, told) = std::sync::mpsc::channel();
        let hands = self.hands.clone();
        self.type_away(tell, move || hands.type_here(&plan, &open)).then_some(told)
    }

    /// False where another is being typed, and then nothing is done.
    fn type_away(&self, tell: Sender<Result<(), String>>, typing: impl FnOnce() -> Result<(), String> + Send + 'static) -> bool {
        if self.busy.swap(true, Ordering::SeqCst) {
            return false;
        }
        let (busy, wake) = (self.busy.clone(), self.wake.clone());
        std::thread::spawn(move || {
            // What it typed goes with it: wiped before anyone hears that it
            // is over.
            let went = typing();
            busy.store(false, Ordering::SeqCst);
            let _ = tell.send(went);
            wake();
        });
        true
    }
}

/// What typing `choice` out of `item` takes, or why it cannot be.
pub fn plan_for(item: &VaultItem, choice: &FillChoice) -> Result<Job, String> {
    let code = fill_choice::needs_a_one_time_code(item, choice).then(|| crate::pane::code_now(item)).flatten();
    match fill_choice::fill_action(item, code.as_ref().map(|code| code.as_str()), choice) {
        Ok(FillAction::Sequence(whole)) => Ok(Job { whole, halves: None }),
        Ok(FillAction::Default) => {
            let login = item.login.as_ref();
            let user = login.and_then(|l| l.username.as_deref()).unwrap_or("");
            let password = login.and_then(|l| l.password.as_deref()).map_or("", |p| p.as_str());
            Job::login(user, password)
        }
        Err(refusal) => Err(refusal.message()),
    }
}

/// Types `job` once `keys` says the target is in front, and not at all if that
/// never happens. Into its boxes where `form` can tell which; a browser has
/// none, for a page could name its own as it likes.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub(crate) fn type_when_in_front<K: Keyboard>(
    keys: &K,
    form: Option<&dyn Form>,
    target: &Target,
    job: &Job,
    patience: Duration,
) -> Result<(), String> {
    let hwnd = target.pid as isize;
    let until = Instant::now() + patience;
    while !keys.holds_foreground(hwnd) {
        if Instant::now() >= until {
            return Err(target.words("mac.fill_not_back", "mac.fill_no_app"));
        }
        keys.wait(Duration::from_millis(30));
    }
    keys.wait(SETTLES);
    if let (Some(form), Some((username, password))) = (form.filter(|_| !target.browser), &job.halves) {
        if let Some(went) = type_into_boxes(keys, form, hwnd, username, password) {
            return went;
        }
    }
    run(keys, hwnd, &job.whole)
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

#[cfg(target_os = "linux")]
pub use crate::x11::Window;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[derive(Clone, PartialEq)]
pub struct Window;

#[cfg(target_os = "macos")]
fn system() -> Option<Arc<dyn Hands>> {
    Some(Arc::new(mac::Mac))
}

#[cfg(target_os = "linux")]
fn system() -> Option<Arc<dyn Hands>> {
    if crate::x11::here() {
        return Some(Arc::new(crate::x11::X11));
    }
    crate::wayland::this().map(|desktop| Arc::new(crate::wayland::Asked(desktop)) as _)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system() -> Option<Arc<dyn Hands>> {
    None
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::OnceCell;
    use std::ptr::NonNull;

    use crate::boxes::TextBox;
    use deskwarden_core::key_plan::ModSet;
    use deskwarden_core::key_sequence::KeyDef;
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use eframe::egui::{pos2, vec2, Rect};
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFGetTypeID, CFNumber, CFRange, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
    };
    use crate::words::t;
    use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID};

    use super::*;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn AXIsProcessTrustedWithOptions(options: Option<&CFDictionary>) -> u8;
        fn AXUIElementCreateApplication(pid: i32) -> Option<NonNull<CFType>>;
        fn AXUIElementSetMessagingTimeout(element: &CFType, seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: *mut *mut CFType) -> i32;
        fn AXUIElementSetAttributeValue(element: &CFType, name: &CFString, value: &CFType) -> i32;
        fn AXValueCreate(kind: u32, from: *const std::ffi::c_void) -> Option<NonNull<CFType>>;
        fn AXValueGetTypeID() -> usize;
        fn AXValueGetValue(value: &CFType, kind: u32, into: *mut std::ffi::c_void) -> u8;
        fn CGGetDisplaysWithPoint(point: CGPoint, most: u32, displays: *mut u32, found: *mut u32) -> i32;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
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

        /// Looks at `window`, a browser's, for the page in it.
        fn seen(&self, window: &Window) -> Seen {
            let until = Instant::now() + LOOKS_FOR;
            let mut seen = Seen { under_the_keyboard: self.page_under_the_keyboard(until), ..Seen::default() };
            if seen.under_the_keyboard.is_some() {
                return seen;
            }
            // Level by level: the bar and the page are both near the top.
            let mut next = std::collections::VecDeque::from([window.0.clone()]);
            while let Some(element) = next.pop_front().filter(|_| Instant::now() < until) {
                match text(&element, "AXRole").as_deref() {
                    // Not looked into: what is inside is the page's to write.
                    Some(WEB_AREA) => seen.pages.extend(address(&element)),
                    Some("AXTextField") => {
                        let words = text(&element, "AXValue").filter(|words| page_address::parse(words).is_some());
                        seen.bar = seen.bar.or(words);
                    }
                    Some("AXButton" | "AXRadioButton" | "AXMenuButton" | "AXPopUpButton" | "AXStaticText" | "AXImage") => {}
                    _ => next.extend(children(&element)),
                }
            }
            seen
        }

        /// The outermost page around what has the keyboard: a sign-in form in
        /// a frame belongs to the page that shows the frame.
        fn page_under_the_keyboard(&self, until: Instant) -> Option<String> {
            let mut at = attribute(&self.0, "AXFocusedUIElement");
            let mut outermost = None;
            while let Some(element) = at.take().filter(|_| Instant::now() < until) {
                match text(&element, "AXRole").as_deref() {
                    // The whole way up, or nothing: half of it could be a
                    // frame's.
                    Some("AXWindow") => return outermost,
                    Some(WEB_AREA) => outermost = address(&element),
                    _ => {}
                }
                at = attribute(&element, "AXParent");
            }
            None
        }
    }

    /// How long a browser may be looked at. The window waits for it.
    const LOOKS_FOR: Duration = Duration::from_millis(600);
    /// How many letters an element holds; only one that is typed in, or read, says.
    const LETTERS: &str = "AXNumberOfCharacters";
    /// What a page is to macOS.
    const WEB_AREA: &str = "AXWebArea";

    fn text(element: &CFType, name: &'static str) -> Option<String> {
        attribute(element, name)?.downcast_ref::<CFString>().map(ToString::to_string)
    }

    /// Where `window` is, and its screen.
    fn place(window: &Window) -> Option<Place> {
        // macOS's numbers for a point and a size.
        let (mut at, mut size) = (CGPoint { x: 0.0, y: 0.0 }, CGSize { width: 0.0, height: 0.0 });
        read(&window.0, "AXPosition", 1, &mut at)?;
        read(&window.0, "AXSize", 2, &mut size)?;
        let rect = |at: CGPoint, size: CGSize| {
            Rect::from_min_size(pos2(at.x as f32, at.y as f32), vec2(size.width as f32, size.height as f32))
        };
        let window = rect(at, size);
        let middle = CGPoint { x: at.x + size.width / 2.0, y: at.y + size.height / 2.0 };
        let (mut display, mut found) = (0, 0);
        // SAFETY: room for one display, and one is asked for.
        let went = unsafe { CGGetDisplaysWithPoint(middle, 1, &mut display, &mut found) };
        if went != 0 || found == 0 {
            // SAFETY: takes nothing.
            display = unsafe { CGMainDisplayID() };
        }
        // SAFETY: any number is taken; one that is no display is an empty one.
        let screen = unsafe { CGDisplayBounds(display) };
        Some(Place { window, screen: rect(screen.origin, screen.size) })
    }

    /// Reads one of an element's measures. `T` is what macOS calls `kind`.
    fn read<T>(element: &CFType, name: &'static str, kind: u32, into: &mut T) -> Option<()> {
        let value = attribute(element, name)?;
        // SAFETY: takes nothing.
        if CFGetTypeID(Some(&value)) != unsafe { AXValueGetTypeID() } {
            return None;
        }
        // SAFETY: `value` is an `AXValue`, which is copied out only where it
        // holds the kind asked for, and `into` has that kind's shape.
        let went = unsafe { AXValueGetValue(&value, kind, std::ptr::from_mut(into).cast()) };
        (went != 0).then_some(())
    }

    fn address(page: &CFType) -> Option<String> {
        let url = attribute(page, "AXURL")?;
        url.downcast_ref::<CFURL>().map(|url| url.string().to_string())
    }

    fn children(element: &CFType) -> Vec<CFRetained<CFType>> {
        let Some(all) = attribute(element, "AXChildren").and_then(|all| all.downcast::<CFArray>().ok()) else {
            return Vec::new();
        };
        // SAFETY: macOS answers with an array of `AXUIElement`s.
        let all: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(all) };
        all.iter().collect()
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
            let app = App::new(pid);
            let window = app.as_ref().and_then(App::window);
            let title = window.as_ref().and_then(|window| text(&window.0, "AXTitle")).unwrap_or_default();
            let bundle = front.bundleIdentifier().map(|bundle| bundle.to_string());
            let browser = bundle.as_deref().is_some_and(is_browser);
            let page = app.zip(window.as_ref()).filter(|_| browser).and_then(|(app, window)| app.seen(window).page());
            Some(Target {
                pid,
                app: front.localizedName().map(|name| name.to_string()).unwrap_or_default(),
                bundle,
                browser,
                title,
                page,
                over: window.as_ref().and_then(place),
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

        fn type_into(&self, target: &Target, job: &Job) -> Result<(), String> {
            if !self.allowed() {
                return Err(t("mac.fill_not_allowed").into());
            }
            let keys = Keys::new(target).ok_or(t("mac.fill_no_key"))?;
            let form = target.window.as_ref().map(|window| Boxes { window, found: OnceCell::new() });
            type_when_in_front(&keys, form.as_ref().map(|form| form as &dyn Form), target, job, COMES_BACK)
        }

        fn type_here(&self, plan: &Plan, open: &AtomicBool) -> Result<(), String> {
            if !self.allowed() {
                return Err(t("mac.fill_not_allowed").into());
            }
            let pid = std::process::id() as i32;
            let app = "Deskwarden".into();
            let here = Target { pid, app, bundle: None, browser: false, title: String::new(), page: None, window: None, over: None };
            let keys = Here { keys: Keys::new(&here).ok_or(t("mac.fill_no_key"))?, open };
            run(&keys, pid as isize, plan)?;
            // The last key is still on its way to the box.
            keys.wait(SETTLES);
            Ok(())
        }
    }

    /// Into this app itself, whose dialog may be closed meanwhile.
    struct Here<'a> {
        keys: Keys<'a>,
        open: &'a AtomicBool,
    }

    impl Keyboard for Here<'_> {
        fn holds_foreground(&self, _: isize) -> bool {
            self.open.load(Ordering::SeqCst) && NSRunningApplication::currentApplication().isActive()
        }

        fn type_text(&self, text: &str, rate: Duration) -> Result<(), String> {
            self.keys.type_text(text, rate)
        }

        fn press_key(&self, key: &'static KeyDef, mods: ModSet) -> Result<(), String> {
            self.keys.press_key(key, mods)
        }

        fn wait(&self, how_long: Duration) {
            self.keys.wait(how_long);
        }

        fn describe(&self, hwnd: isize) -> String {
            self.keys.describe(hwnd)
        }
    }

    /// The boxes of one window, once they were looked for.
    struct Boxes<'a> {
        window: &'a Window,
        found: OnceCell<Vec<CFRetained<CFType>>>,
    }

    impl Boxes<'_> {
        fn at(&self, at: usize) -> Option<&CFRetained<CFType>> {
            self.found.get()?.get(at)
        }
    }

    impl Form for Boxes<'_> {
        fn boxes(&self) -> Option<Vec<TextBox>> {
            let until = Instant::now() + LOOKS_FOR;
            let (mut boxes, mut found) = (Vec::new(), Vec::new());
            // In the order they are listed: the next one is on top.
            let mut next = vec![self.window.0.clone()];
            while let Some(element) = next.pop() {
                if Instant::now() >= until {
                    return None;
                }
                match text(&element, "AXRole").as_deref() {
                    // A page writes what is in it, and may not say all of it.
                    Some(WEB_AREA) => return None,
                    Some("AXButton" | "AXStaticText" | "AXImage" | "AXTextArea" | "AXMenuButton" | "AXPopUpButton") => {}
                    // One with a list under it is a box too: it holds letters.
                    role if role == Some("AXTextField") || attribute(&element, LETTERS).is_some() => {
                        let subrole = text(&element, "AXSubrole");
                        if is(&element, "AXEnabled") != Some(false) {
                            boxes.push(TextBox {
                                secret: subrole.as_deref() == Some("AXSecureTextField"),
                                focused: is(&element, "AXFocused") == Some(true),
                                search: subrole.as_deref() == Some("AXSearchField"),
                            });
                            found.push(element);
                        }
                    }
                    _ => next.extend(children(&element).into_iter().rev()),
                }
            }
            let _ = self.found.set(found);
            Some(boxes)
        }

        fn aim(&self, at: usize) {
            if let Some(element) = self.at(at) {
                set(element, "AXFocused", CFBoolean::new(true));
            }
        }

        fn select(&self, at: usize) {
            let Some(element) = self.at(at) else { return };
            let long = attribute(element, LETTERS);
            let long = long.and_then(|long| long.downcast_ref::<CFNumber>().and_then(CFNumber::as_isize)).unwrap_or(0);
            if long > 0 {
                let all = CFRange { location: 0, length: long };
                // SAFETY: 4 is macOS's number for a range, and `all` is one. It
                // is copied, and what comes back is ours to release.
                let all = unsafe { AXValueCreate(4, (&raw const all).cast()).map(|all| CFRetained::from_raw(all)) };
                if let Some(all) = all {
                    set(element, "AXSelectedTextRange", &all);
                }
            }
        }

        fn has_keyboard(&self, at: usize) -> bool {
            self.at(at).is_some_and(|element| is(element, "AXFocused") == Some(true))
        }
    }

    fn is(element: &CFType, name: &'static str) -> Option<bool> {
        attribute(element, name)?.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
    }

    /// An app that refuses is found out by looking again.
    fn set(element: &CFType, name: &'static str, value: &CFType) {
        // SAFETY: `element` is an `AXUIElement`; both others are only read.
        unsafe { AXUIElementSetAttributeValue(element, &CFString::from_static_str(name), value) };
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
                    .ok_or(t("mac.fill_no_key"))?;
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
            let code = key_code(key.token).ok_or_else(|| tf("mac.fill_key_missing", &[("key", key.label)]))?;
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
        let bundle = Some("com.example.slack".into());
        Target { pid: 7, app: "Slack".into(), bundle, browser: false, title: "Sign in".into(), page: None, window: None, over: None }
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

        fn type_into(&self, target: &Target, job: &Job) -> Result<(), String> {
            if self.fails.load(Ordering::SeqCst) {
                return Err("Slack went away.".into());
            }
            self.typed.lock().unwrap().push(format!("{}: {}", target.app, words(&job.whole)));
            Ok(())
        }

        fn type_here(&self, plan: &Plan, open: &AtomicBool) -> Result<(), String> {
            let seen = if open.load(Ordering::SeqCst) { "here" } else { "closed" };
            self.typed.lock().unwrap().push(format!("{seen}: {}", words(plan)));
            Ok(())
        }
    }

    /// In front only from one look to another.
    pub(crate) struct Keys {
        looks: Cell<usize>,
        front: std::ops::Range<usize>,
        typed: RefCell<String>,
    }

    impl Keys {
        pub fn seen(front: std::ops::Range<usize>) -> Self {
            Self { looks: Cell::new(0), front, typed: RefCell::default() }
        }

        pub fn typed(self) -> String {
            self.typed.into_inner()
        }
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
        let keys = Keys::seen(front);
        let went = type_when_in_front(&keys, None, &slack(), &Job::login("ann", "secret").unwrap(), patience);
        (went, keys.typed())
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

    /// A window with a password box and nothing else, already in it.
    struct OnlyAPassword;

    impl Form for OnlyAPassword {
        fn boxes(&self) -> Option<Vec<crate::boxes::TextBox>> {
            Some(vec![crate::boxes::TextBox { secret: true, focused: true, search: false }])
        }

        fn aim(&self, _: usize) {}

        fn select(&self, _: usize) {}

        fn has_keyboard(&self, _: usize) -> bool {
            true
        }
    }

    #[test]
    fn a_pages_boxes_are_not_looked_for_and_a_sequence_is_typed_as_it_is() {
        let typed = |target: &Target, job: &Job| {
            let keys = Keys::seen(0..99);
            type_when_in_front(&keys, Some(&OnlyAPassword), target, job, Duration::ZERO).unwrap();
            keys.typed()
        };
        let login = Job::login("ann", "secret").unwrap();
        assert_eq!(typed(&slack(), &login), "secret");
        assert_eq!(typed(&Target { browser: true, ..slack() }, &login), "annTABsecret");
        assert_eq!(typed(&slack(), &Job { halves: None, ..login }), "annTABsecret");
    }

    #[test]
    fn every_key_a_sequence_can_name_is_on_a_mac() {
        for key in KEYS {
            assert!(key_code(key.token).is_some(), "{} has no code", key.token);
        }
    }

    /// The page told from these, and `~` before one that is partly a guess.
    fn page(keyboard: &str, pages: &[&str], bar: &str) -> String {
        let some = |text: &str| (!text.is_empty()).then(|| text.to_string());
        let pages = pages.iter().map(ToString::to_string).collect();
        let seen = Seen { under_the_keyboard: some(keyboard), pages, bar: some(bar) };
        seen.page().map_or("none".into(), |p| format!("{}{}", if p.complete { "" } else { "~" }, p.url))
    }

    #[test]
    fn the_page_is_the_browsers_word_and_never_a_half_typed_address() {
        let (mail, news) = ("https://www.mail.example/in?x=1", "https://news.example/");
        assert_eq!(page(mail, &[news], "news.example"), mail, "the keyboard is in it");
        // An extension's popup has the keyboard: the tab is still the page.
        assert_eq!(page("chrome-extension://abc/popup.html", &[mail], "mail.example"), mail);
        assert_eq!(page("", &[news, mail], "mail.example"), mail, "beside a side panel");
        assert_eq!(page("", &[mail], "bank.example"), "none", "typed over the page");
        assert_eq!(page("", &[], "bank.example"), "~https://bank.example/", "a browser that shows no pages");
        assert_eq!(page("", &[mail], ""), mail);
        assert_eq!(page("", &[mail, news], ""), "none");
        assert_eq!(page("about:blank", &["file:///Users/ann/a.html"], ""), "none");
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
