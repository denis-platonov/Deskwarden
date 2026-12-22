//! The languages macOS is set to, for the app to follow until one is chosen.

/// The user's own order, as macOS has it for this app: System Settings can
/// give one app a language of its own.
#[cfg(target_os = "macos")]
pub fn system() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages().to_vec().iter().map(|tag| tag.to_string()).collect()
}

#[cfg(target_os = "linux")]
pub use crate::linux::languages as system;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn system() -> Vec<String> {
    Vec::new()
}

/// What the system is called where a shared text says Windows.
pub const SYSTEM: &str = if crate::ON_LINUX { "Linux" } else { "macOS" };

/// Shared words for this computer, as a Mac says them. Every translation that
/// does not say "computer" writes "PC"; Korean's next letter follows its sound.
pub fn on_mac(words: &str) -> String {
    // A PC with Linux on it is one.
    if crate::ON_LINUX {
        return words.to_string();
    }
    words.replace("PC\u{ac00}", "Mac\u{c774}").replace("PC", "Mac")
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_says_at_least_one() {
        let said = super::system();
        assert!(said.iter().any(|tag| deskwarden_core::i18n::match_tag(tag).is_some()), "{said:?}");
    }
}
