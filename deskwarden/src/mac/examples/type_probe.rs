//! Types a made-up login into whatever app is in front, as Fill does. CI runs
//! it over TextEdit, Safari and Chrome, on a made-up page: see
//! scripts/mac/check-typing.sh and check-browser.sh.
//!
//! With `--read` it then prints what the field with the keyboard holds. That
//! is asked with the same permission as the typing; AppleScript would need
//! another, which nobody is there to give.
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
    let read = std::env::args().any(|word| word == "--read");
    let mut words = std::env::args().skip(1).filter(|word| word != "--read");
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

/// What the field with the keyboard holds, in the app `pid`.
#[cfg(target_os = "macos")]
fn held(pid: i32) -> Option<String> {
    use objc2_core_foundation::{CFRetained, CFString, CFType};
    use std::ptr::{null, NonNull};

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> *mut CFType;
        fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: *mut *const CFType) -> i32;
    }
    let ask = |element: &CFType, name: &'static str| {
        let mut value = null();
        // SAFETY: both are alive, and macOS hands over one count of `value`.
        let failed = unsafe { AXUIElementCopyAttributeValue(element, &CFString::from_static_str(name), &mut value) };
        let value = NonNull::new(value.cast_mut()).filter(|_| failed == 0)?;
        // SAFETY: as above.
        Some(unsafe { CFRetained::from_raw(value) })
    };
    // SAFETY: takes any process id, and hands over one count.
    let app = unsafe { CFRetained::from_raw(NonNull::new(AXUIElementCreateApplication(pid))?) };
    let field = ask(&app, "AXFocusedUIElement")?;
    ask(&field, "AXValue")?.downcast_ref::<CFString>().map(ToString::to_string)
}
