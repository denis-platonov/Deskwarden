//! Copying a secret, as the app copies one: marked so clipboard history leaves
//! it out, and taken back after a while. How is the platform's, so the app
//! says it once, at start, with [`install`]; until it has, nothing is copied.

use std::sync::OnceLock;

static COPY: OnceLock<fn(&str)> = OnceLock::new();

/// How this app copies a secret. The first call wins.
pub fn install(copy: fn(&str)) {
    let _ = COPY.set(copy);
}

/// Copies `text` the way the app said to, or not at all.
pub fn copy_secret(text: &str) {
    match COPY.get() {
        Some(copy) => copy(text),
        None => log::warn!("nothing was copied: this app never said how to copy a secret"),
    }
}
