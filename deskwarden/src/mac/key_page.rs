//! The page that asks a security key, and the way back from it.
//!
//! macOS opens it in a window of its own and says what it returned to. On
//! Linux it opens in the browser, which then opens the address the page
//! returns to: that starts this app again, and the new copy hands it over
//! ([`crate::linux::only_copy`]).

use zeroize::Zeroizing;

/// How the page is opened, and what it came back with once it has: nothing
/// at all when it was closed.
#[derive(Clone, Copy)]
pub struct KeyPage {
    pub open: fn(&str) -> bool,
    pub take: fn() -> Option<Returned>,
}

/// The address the page came back to. It has what the key signed in it, which
/// is as good as a one-time code until the server has seen it.
#[derive(Clone, PartialEq, Eq)]
pub struct Returned(Zeroizing<String>);

impl Returned {
    pub fn to(address: String) -> Self {
        Self(Zeroizing::new(address))
    }

    pub fn address(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Returned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a link of {}", self.0.len())
    }
}

impl KeyPage {
    /// **Only `main` asks for it**: a test must not open a browser.
    pub fn system() -> Self {
        Self { open: system::open, take: system::take }
    }

    pub fn none() -> Self {
        Self { open: |_| false, take: || None }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Returned;
    use std::ffi::{c_char, CString};
    use zeroize::Zeroizing;

    /// More than the longest answer a key gives.
    const ROOM: usize = 16 * 1024;

    // In the same library as Touch ID's half.
    #[link(name = "deskwarden_touch_id", kind = "static")]
    extern "C" {
        fn deskwarden_key_open(address: *const c_char) -> bool;
        fn deskwarden_key_take(out: *mut u8, room: isize) -> isize;
    }

    pub fn open(url: &str) -> bool {
        let Ok(address) = CString::new(url) else { return false };
        // SAFETY: read before this returns, on the window's own thread.
        deskwarden_ui::vault_window::is_safe_web_url(url) && unsafe { deskwarden_key_open(address.as_ptr()) }
    }

    pub fn take() -> Option<Returned> {
        let mut room = Zeroizing::new(vec![0; ROOM]);
        // SAFETY: the buffer is as long as the other side takes it to be.
        let length = unsafe { deskwarden_key_take(room.as_mut_ptr(), ROOM as isize) };
        let came = room.get(..usize::try_from(length).ok()?)?;
        Some(Returned::to(String::from_utf8_lossy(came).into_owned()))
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Returned;

    pub fn open(url: &str) -> bool {
        crate::pane::open_in_browser(url);
        true
    }

    /// It comes as a [`crate::desktop::Call`] instead.
    pub fn take() -> Option<Returned> {
        None
    }
}
