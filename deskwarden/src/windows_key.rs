//! Asking a security key through Windows.
//!
//! Windows shows its own window for it, over ours, and talks to the key:
//! this app never sees a PIN or a finger. What to ask, and what the server is
//! told, is [`crate::security_key::Assertion`]'s.
//!
//! `webauthn.dll` came with Windows 10 1903, and earlier ones are still about.
//! It is looked for when it is wanted, so that the app opens without it.

use crate::security_key::{Assertion, Verification};
use windows::core::{s, w, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Networking::WindowsWebServices as webauthn;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type Ask = unsafe extern "system" fn(
    HWND,
    PCWSTR,
    *const webauthn::WEBAUTHN_CLIENT_DATA,
    *const webauthn::WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS,
    *mut *mut webauthn::WEBAUTHN_ASSERTION,
) -> HRESULT;
type Free = unsafe extern "system" fn(*const webauthn::WEBAUTHN_ASSERTION);

fn system() -> Option<(Ask, Free)> {
    // SAFETY: the name is a constant, and only the system's own folder is
    // looked in. The library stays loaded, so what is found in it stays good.
    unsafe {
        let library = LoadLibraryExW(w!("webauthn.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let ask = GetProcAddress(library, s!("WebAuthNAuthenticatorGetAssertion"))?;
        let free = GetProcAddress(library, s!("WebAuthNFreeAssertion"))?;
        // SAFETY: the shapes `webauthn.h` gives the two.
        Some((
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Ask>(ask),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Free>(free),
        ))
    }
}

/// The key's answer for the server, or `None` where nobody gave one: it was
/// cancelled, it ran out of time, or this Windows cannot ask. Waits for the
/// user, so never on the window's thread. `window` is what Windows' own goes
/// over.
pub fn ask(assertion: &Assertion, window: isize) -> Option<String> {
    let Some((ask, free)) = system() else {
        log::warn!("this Windows cannot ask a security key");
        return None;
    };
    let mut ids = assertion.allowed.clone();
    let mut keys: Vec<_> = ids
        .iter_mut()
        .map(|id| webauthn::WEBAUTHN_CREDENTIAL_EX {
            dwVersion: webauthn::WEBAUTHN_CREDENTIAL_EX_CURRENT_VERSION,
            cbId: id.len() as u32,
            pbId: id.as_mut_ptr(),
            pwszCredentialType: webauthn::WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
            dwTransports: 0,
        })
        .collect();
    let mut each: Vec<_> = keys.iter_mut().map(std::ptr::from_mut).collect();
    let mut list = webauthn::WEBAUTHN_CREDENTIAL_LIST { cCredentials: each.len() as u32, ppCredentials: each.as_mut_ptr() };
    let mut client_data = assertion.client_data.clone();
    let data = webauthn::WEBAUTHN_CLIENT_DATA {
        dwVersion: webauthn::WEBAUTHN_CLIENT_DATA_CURRENT_VERSION,
        cbClientDataJSON: client_data.len() as u32,
        pbClientDataJSON: client_data.as_mut_ptr(),
        pwszHashAlgId: webauthn::WEBAUTHN_HASH_ALGORITHM_SHA_256,
    };
    let options = webauthn::WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
        dwVersion: webauthn::WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_4,
        dwTimeoutMilliseconds: assertion.timeout_ms,
        dwAuthenticatorAttachment: webauthn::WEBAUTHN_AUTHENTICATOR_ATTACHMENT_ANY,
        dwUserVerificationRequirement: match assertion.verification {
            Verification::Required => webauthn::WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            Verification::Preferred => webauthn::WEBAUTHN_USER_VERIFICATION_REQUIREMENT_PREFERRED,
            Verification::Discouraged => webauthn::WEBAUTHN_USER_VERIFICATION_REQUIREMENT_DISCOURAGED,
        },
        pAllowCredentialList: if each.is_empty() { std::ptr::null_mut() } else { &mut list },
        ..Default::default()
    };
    let about = HSTRING::from(assertion.rp_id.as_str());
    let mut got = std::ptr::null_mut();
    // SAFETY: everything pointed to above lives until this returns, and each
    // length is its buffer's own.
    let went = unsafe { ask(HWND(window as *mut _), PCWSTR(about.as_ptr()), &data, &options, &mut got) };
    if went.is_err() || got.is_null() {
        log::info!("no security key answered: {:#010x}", went.0);
        return None;
    }
    // SAFETY: Windows' answer, whole until it is freed below, and copied first.
    unsafe {
        let told = &*got;
        let answer = assertion.answered(
            bytes(told.Credential.pbId, told.Credential.cbId),
            bytes(told.pbAuthenticatorData, told.cbAuthenticatorData),
            bytes(told.pbSignature, told.cbSignature),
        );
        free(got);
        Some(answer)
    }
}

/// # Safety
/// `at` is null, or `length` bytes that outlive what is returned.
unsafe fn bytes<'a>(at: *const u8, length: u32) -> &'a [u8] {
    if at.is_null() {
        &[]
    } else {
        // SAFETY: the caller's word for it.
        unsafe { std::slice::from_raw_parts(at, length as usize) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finds the two by name. Nothing is asked: that would put a window up.
    #[test]
    fn windows_has_what_a_security_key_is_asked_through() {
        assert!(system().is_some());
    }
}
