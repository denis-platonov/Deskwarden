//! Types a made-up login into whatever app is in front, as Fill does. CI runs
//! it over TextEdit, Safari and Chrome, on a made-up page: see
//! scripts/mac/check-typing.sh and check-browser.sh.
//!
//! With `--read` it then prints what the field with the keyboard holds. That
//! is asked with the same permission as the typing; AppleScript would need
//! another, which nobody is there to give.
//!
//! With `--where` it first says what has the keyboard, and what a second look
//! finds: a browser may describe its page only once it has been asked.
//!
//! Ends with 3 where macOS does not let this program type into others.

use deskwarden_core::fill_choice::default_plan;
use deskwarden_mac::fill::Filler;

fn main() {
    let Some(filler) = Filler::system(|| {}) else {
        println!("this is not a Mac");
        return;
    };
    if !filler.hands.allowed() {
        println!("macOS does not let this program type into others");
        std::process::exit(3);
    }
    let target = filler.hands.in_front().expect("an app in front");
    println!(
        "in front: {}, titled {:?}, browser: {}, window known: {}",
        target.app,
        target.title,
        target.browser,
        target.window.is_some()
    );
    if let Some(page) = &target.page {
        println!("page: {} (whole: {})", page.url, page.complete);
    }
    if std::env::args().any(|word| word == "--where") {
        println!("keyboard: {}", keyboard(target.pid));
        std::thread::sleep(std::time::Duration::from_secs(2));
        let again = filler.hands.in_front().and_then(|target| target.page);
        println!("second look: {:?}", again.map(|page| (page.url.to_string(), page.complete)));
        println!("keyboard, later: {}", keyboard(target.pid));
    }
    let read = std::env::args().any(|word| word == "--read");
    let mut words = std::env::args().skip(1).filter(|word| !word.starts_with("--"));
    let (user, password) = (words.next().expect("a username"), words.next().expect("a password"));
    let plan = default_plan(&user, &password).expect("a plan");
    filler.hands.type_into(&target, &plan).expect("typed");
    if read {
        std::thread::sleep(std::time::Duration::from_secs(1));
        println!("holds: {}", held(target.pid).expect("a field with the keyboard"));
    }
}

#[cfg(not(target_os = "macos"))]
fn held(_: i32) -> Option<String> {
    None
}

#[cfg(not(target_os = "macos"))]
fn keyboard(_: i32) -> String {
    String::new()
}

/// What the field with the keyboard holds, in the app `pid`.
#[cfg(target_os = "macos")]
fn held(pid: i32) -> Option<String> {
    ax::words(&*ax::focused(pid)?, "AXValue")
}

/// What has the keyboard in the app `pid`, and all it stands in.
#[cfg(target_os = "macos")]
fn keyboard(pid: i32) -> String {
    let mut at = ax::focused(pid);
    let mut chain = Vec::new();
    while let Some(element) = at.take().filter(|_| chain.len() < 40) {
        let role = ax::words(&element, "AXRole").unwrap_or_else(|| "?".into());
        let named = ax::words(&element, "AXDescription").or_else(|| ax::words(&element, "AXIdentifier"));
        chain.push(format!("{role} {:?}", named.unwrap_or_default()));
        at = ax::ask(&element, "AXParent");
    }
    if chain.is_empty() {
        return "macOS would not say".into();
    }
    chain.join(" < ")
}

#[cfg(target_os = "macos")]
mod ax {
    use objc2_core_foundation::{CFRetained, CFString, CFType};
    use std::ptr::{null, NonNull};

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> *mut CFType;
        fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: *mut *const CFType) -> i32;
    }

    pub fn ask(element: &CFType, name: &'static str) -> Option<CFRetained<CFType>> {
        let mut value = null();
        // SAFETY: both are alive, and macOS hands over one count of `value`.
        let failed = unsafe { AXUIElementCopyAttributeValue(element, &CFString::from_static_str(name), &mut value) };
        let value = NonNull::new(value.cast_mut()).filter(|_| failed == 0)?;
        // SAFETY: as above.
        Some(unsafe { CFRetained::from_raw(value) })
    }

    pub fn words(element: &CFType, name: &'static str) -> Option<String> {
        ask(element, name)?.downcast_ref::<CFString>().map(ToString::to_string)
    }

    pub fn focused(pid: i32) -> Option<CFRetained<CFType>> {
        // SAFETY: takes any process id, and hands over one count.
        let app = unsafe { CFRetained::from_raw(NonNull::new(AXUIElementCreateApplication(pid))?) };
        ask(&app, "AXFocusedUIElement")
    }
}
