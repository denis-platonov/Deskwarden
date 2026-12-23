//! Unlocking with Touch ID.
//!
//! What a sign-in leaves behind -- the key that opens the vault and the right
//! to renew the session -- is kept in one file, sealed to a key inside this
//! Mac's Secure Enclave that the enclave uses only after a fingerprint. It is
//! written only once the user has asked for Touch ID, and deleted when they
//! turn it off, sign in as somebody else, or the server ends the session.
//!
//! `scripts/mac/touch_id.swift` is the part that talks to the enclave. On
//! Linux [`crate::pc_login`] stands in for it. Anywhere else there is none, so
//! [`TouchId::system`] is never ready and nothing is offered.

use std::cell::Cell;
use std::path::PathBuf;

use deskwarden_core::at_rest::AtRest;
use deskwarden_core::user_key_store::UserKeyStore;

/// The sealed file, in the app's folder.
pub const FILE_NAME: &str = if crate::ON_LINUX { "pc-login.bin" } else { "mac-touch-id.bin" };

/// Why the sealed file was not opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchEnd {
    /// The user closed the question, or chose the password.
    Cancelled,
    Failed,
}

thread_local! {
    /// [`AtRest`] answers with an `io::Error`, and the store over it with
    /// nothing at all, so the one thing worth telling apart is left here for
    /// the thread that asked.
    static ENDED: Cell<TouchEnd> = const { Cell::new(TouchEnd::Failed) };
}

/// Says why, before an error is given back.
#[cfg(target_os = "linux")]
pub(crate) fn end_as(end: TouchEnd) {
    ENDED.set(end);
}

/// How this Mac seals the file, and where it is.
#[derive(Clone)]
pub struct TouchId {
    ready: fn() -> bool,
    at_rest: AtRest,
    file: Option<PathBuf>,
}

impl TouchId {
    /// The Secure Enclave's. With no `file` nothing is kept or offered.
    pub fn system(file: Option<PathBuf>) -> Self {
        Self { ready: enclave::ready, at_rest: AtRest { wrap: enclave::wrap, unwrap: enclave::unwrap }, file }
    }

    /// A finger that is always there, for tests and the demo's pictures.
    pub fn pretend(at_rest: AtRest, file: PathBuf) -> Self {
        Self { ready: || true, at_rest, file: Some(file) }
    }

    /// Whether a finger can be asked for now.
    pub fn ready(&self) -> bool {
        self.file.is_some() && (self.ready)()
    }

    /// Whether something is sealed.
    pub fn holds_a_login(&self) -> bool {
        self.file.as_ref().is_some_and(|file| file.exists())
    }

    pub(crate) fn store(&self) -> Option<UserKeyStore> {
        Some(UserKeyStore::new(self.file.clone()?, self.at_rest))
    }

    /// Why the last unwrapping on this thread gave nothing.
    pub(crate) fn ended() -> TouchEnd {
        ENDED.replace(TouchEnd::Failed)
    }
}

#[cfg(target_os = "macos")]
pub mod enclave {
    use super::{TouchEnd, ENDED};
    use std::ffi::{c_char, CString};
    use std::io::{Error, Result};

    const CANCELLED: isize = -2;
    /// More than the enclave's copy of its key and the seal add to a secret.
    const ROOM: usize = 4096;

    #[link(name = "deskwarden_touch_id", kind = "static")]
    extern "C" {
        fn deskwarden_touch_enclave() -> i32;
        fn deskwarden_touch_ready() -> i32;
        fn deskwarden_touch_wrap(secret: *const u8, length: isize, guarded: i32, out: *mut u8, room: isize) -> isize;
        fn deskwarden_touch_unwrap(
            sealed: *const u8,
            length: isize,
            reason: *const c_char,
            out: *mut u8,
            room: isize,
        ) -> isize;
    }

    /// Whether this Mac has a Secure Enclave at all.
    pub fn present() -> bool {
        // SAFETY: takes nothing and returns a number.
        unsafe { deskwarden_touch_enclave() == 1 }
    }

    pub fn ready() -> bool {
        // SAFETY: takes nothing and returns a number.
        unsafe { deskwarden_touch_ready() == 1 }
    }

    pub fn wrap(secret: &[u8]) -> Result<Vec<u8>> {
        seal(secret, true)
    }

    /// `guarded` false leaves the fingerprint out: only `touch_probe` does.
    pub fn seal(secret: &[u8], guarded: bool) -> Result<Vec<u8>> {
        let mut out = vec![0u8; secret.len() + ROOM];
        // SAFETY: both buffers outlive the call and are as long as it is told.
        let wrote = unsafe {
            deskwarden_touch_wrap(
                secret.as_ptr(),
                secret.len() as isize,
                i32::from(guarded),
                out.as_mut_ptr(),
                out.len() as isize,
            )
        };
        let length = usize::try_from(wrote).map_err(|_| Error::other("the Secure Enclave did not seal it"))?;
        out.truncate(length);
        Ok(out)
    }

    pub fn unwrap(sealed: &[u8]) -> Result<Vec<u8>> {
        // Finishes macOS's own "Deskwarden is trying to ...".
        let reason = CString::new(crate::words::t("mac.touch_reason"))?;
        let mut out = vec![0u8; sealed.len()];
        // SAFETY: as in `seal`, and `reason` ends in a nul.
        let wrote = unsafe {
            deskwarden_touch_unwrap(
                sealed.as_ptr(),
                sealed.len() as isize,
                reason.as_ptr(),
                out.as_mut_ptr(),
                out.len() as isize,
            )
        };
        let Ok(length) = usize::try_from(wrote) else {
            ENDED.set(if wrote == CANCELLED { TouchEnd::Cancelled } else { TouchEnd::Failed });
            return Err(Error::other("Touch ID did not open it"));
        };
        out.truncate(length);
        Ok(out)
    }
}

#[cfg(target_os = "linux")]
pub use crate::pc_login as enclave;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub mod enclave {
    use std::io::{Error, Result};

    pub fn ready() -> bool {
        false
    }

    pub fn wrap(_: &[u8]) -> Result<Vec<u8>> {
        Err(Error::other("Touch ID is the Mac's"))
    }

    pub fn unwrap(_: &[u8]) -> Result<Vec<u8>> {
        Err(Error::other("Touch ID is the Mac's"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use deskwarden_core::at_rest::TEST_AT_REST;

    /// Seals as the tests' wrapping does, and its finger is never given.
    pub(crate) fn refused(file: PathBuf) -> TouchId {
        let unwrap = |_: &[u8]| {
            ENDED.set(TouchEnd::Cancelled);
            Err(std::io::Error::other("cancelled"))
        };
        TouchId::pretend(AtRest { unwrap, ..TEST_AT_REST }, file)
    }

    #[test]
    fn without_a_file_nothing_is_offered_or_kept() {
        let none = TouchId::system(None);
        assert!(none.store().is_none() && !none.ready() && !none.holds_a_login());
        let dir = deskwarden_core::test_scratch::ScratchDir::new("mac-touch");
        let file = dir.path().join(FILE_NAME);
        let pretend = TouchId::pretend(TEST_AT_REST, file.clone());
        assert!(pretend.ready() && !pretend.holds_a_login());
        // A file the enclave did not seal opens nothing, and asks nobody.
        std::fs::write(&file, b"not ours").unwrap();
        assert!(TouchId::system(Some(file)).store().unwrap().load().is_none());
        assert_eq!(TouchId::ended(), TouchEnd::Failed);
    }
}
