//! What the encrypted vault cache asks of Windows: DPAPI, and whether Hello is
//! set up. The cache itself is [`crate::vault_disk_cache`].

use std::path::Path;
use windows::Security::Credentials::KeyCredentialManager;
use zeroize::Zeroizing;

use crate::session_store::DPAPI;
use crate::vault_disk_cache::{seal_key_in, DiskCacheEnv};

/// The real one.
pub fn production() -> DiskCacheEnv {
    DiskCacheEnv {
        wrap: |bytes| (DPAPI.wrap)(bytes).map_err(|e| format!("DPAPI could not wrap the vault cache: {e}")),
        unwrap: |bytes| (DPAPI.unwrap)(bytes).map_err(|e| format!("DPAPI could not unwrap the vault cache: {e}")),
        seal_key: stored_seal_key,
    }
}

/// This account's sealing key: the 32 random bytes in
/// `<dir>/vault-cache-key.bin`, minted on first use.
///
/// **The whole of what replaced the Windows Hello signature**, and the reason
/// the app starts again -- see the module doc. Every step here is silent and
/// non-interactive; there is no path through it that can wait for a person.
///
/// # Why a file of random bytes rather than something derived
///
/// DPAPI protects data, it does not yield a key, and its output is not
/// deterministic -- so "DPAPI-derived key" is not a thing that exists. What
/// does exist is the shape [`crate::user_key_store`] already uses for the
/// master key, which is strictly more valuable than anything this seals: mint
/// randomness once, keep it DPAPI-wrapped, unwrap it on use.
///
/// # Why its own file
///
/// The cache file is deleted for half a dozen ordinary reasons -- expiry, a
/// foreign fingerprint, a re-auth, an unknown format version. A key stored
/// inside it would be a key rotated by each of those, which is churn with no
/// security in it, and the account's directory is already where its
/// `session.bin`, `hello.bin` and `userkey.bin` live.
///
/// # Why an unreadable key file mints a new one instead of failing
///
/// The only thing lost is a cache that could not have been read anyway: the
/// bytes that sealed it are gone. Failing here would leave the app with no
/// key, no cache, and a permanent error, when minting leaves it with a cache
/// rebuilt at the next populate. A DPAPI *call* failing is a different
/// matter -- that says this Windows user's credentials are not available, and
/// it is returned as an error rather than papered over with a fresh key that
/// could not be stored either.
fn stored_seal_key(dir: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
    seal_key_in(
        dir,
        |bytes| (DPAPI.wrap)(bytes).map_err(|e| e.to_string()),
        |bytes| (DPAPI.unwrap)(bytes).map_err(|e| e.to_string()),
    )
}

/// Whether Windows Hello is set up on this machine at all.
///
/// **Nothing in this module needs it any more** -- the sealing key is DPAPI
/// alone, see the module doc. This is kept because `prefs_ui` still asks it
/// to decide what the disk-cache row says and whether it is offered, and that
/// copy is a user-facing security claim that has to be re-decided by the
/// owner rather than quietly rewritten here.
pub fn hello_available() -> bool {
    KeyCredentialManager::IsSupportedAsync()
        .and_then(|op| op.get())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second `fn` of the same shape, for the control below.
    fn key_seven(_dir: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
        Ok(Zeroizing::new([7; 32]))
    }

    /// **The startup path cannot reach Windows Hello.**
    ///
    /// This is the whole defect, asserted two ways, because either one alone
    /// can pass while the app hangs.
    ///
    /// By pointer identity: what `production()` will call is
    /// [`stored_seal_key`] and nothing else. A future edit that points the
    /// field at a prompting function fails here rather than at a launch that
    /// never finishes -- which is how this shipped, since a hang produces no
    /// error to notice.
    ///
    /// And by source, because pointer identity only says "it is this
    /// function", not "this function shows no UI": the production half of
    /// this file must name none of the three `KeyCredential` calls that put
    /// the OS dialog on screen. `stored_seal_key` could grow one and stay the
    /// same pointer.
    #[test]
    fn productions_sealing_key_cannot_reach_windows_hello() {
        // Pointer identity. The `as usize` casts are what `export_wiring`
        // does: `fn` items are zero-sized distinct types, so they have to be
        // coerced to a common `fn` pointer type before they compare.
        let wired: fn(&Path) -> Result<Zeroizing<[u8; 32]>, String> =
            production().seal_key;
        let expected: fn(&Path) -> Result<Zeroizing<[u8; 32]>, String> = stored_seal_key;
        assert_eq!(
            wired as usize, expected as usize,
            "production's sealing key does not come from the key file"
        );

        // POSITIVE CONTROL for the comparison itself. Without it this test
        // would still pass if every `fn` pointer in the build compared equal
        // -- which is not hypothetical: identical zero-argument bodies have
        // been merged by the linker before.
        let other: fn(&Path) -> Result<Zeroizing<[u8; 32]>, String> = key_seven;
        assert_ne!(
            wired as usize, other as usize,
            "control: two different functions compared equal, so the assertion above proves \
             nothing"
        );

        // Source. `concat!`-split so no needle matches its own declaration
        // here, and the search is cut at `mod tests` so this very block does
        // not satisfy it -- the idiom `hello.rs` and `main.rs` both use.
        // Both halves: this file, and the cache it hands the key to.
        let cut_at = |source: &'static str| {
            let cut = source
                .find(concat!("mod ", "tests {"))
                .expect("the test module opener must be findable, or the cut below is the whole file");
            &source[..cut]
        };
        let production_half =
            format!("{}{}", cut_at(include_str!("disk_cache_env.rs")), cut_at(include_str!("core/vault_disk_cache.rs")));
        for prompting in [
            concat!("RequestSign", "Async"),
            concat!("RequestCreate", "Async"),
            concat!("KeyCredentialManager::", "OpenAsync"),
        ] {
            assert_eq!(
                production_half.matches(prompting).count(),
                0,
                "the production half of this module names {prompting}, which is a call that can \
                 put a Windows Hello dialog on a startup path"
            );
        }

        // POSITIVE CONTROL for the scan. Three counts of zero are exactly
        // what a broken needle, a bad cut, or a renamed file produce, and
        // this repo has shipped a test that passed because it never reached
        // the thing it named. `IsSupportedAsync` is in the production half
        // (`hello_available`, which `prefs_ui` still calls) and shows the
        // same haystack answering non-zero for a real needle.
        assert!(
            production_half
                .matches(concat!("IsSupported", "Async"))
                .count()
                > 0,
            "control: the scan found nothing at all, so the three zeroes above are the \
             mechanism failing rather than the property holding"
        );
    }
}
