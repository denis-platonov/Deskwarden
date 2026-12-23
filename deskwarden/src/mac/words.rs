//! This app's own words, as the computer it runs on is called.
//!
//! The `mac.` texts were written for a Mac. On Linux they say "PC" for the
//! computer, as every shared text does, and "Linux" for the system.

#[cfg(not(target_os = "linux"))]
pub use deskwarden_core::i18n::{t, tf};

#[cfg(target_os = "linux")]
pub use linux::{t, tf};

#[cfg(any(target_os = "linux", test))]
mod linux {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use deskwarden_core::i18n;

    /// These say where the app runs, and the app on a Windows PC does more.
    const NAMES_THE_SYSTEM: [&str; 2] = ["mac.address_cloud", "mac.not_yet"];

    /// [`i18n::t`], and for a text of this app's own its Linux wording.
    pub fn t(key: &'static str) -> &'static str {
        // It has another way to unlock, which goes by another name.
        let key = match key {
            "mac.touch_log_in" => "mac.pc_log_in",
            "mac.touch_unlock" => "mac.pc_unlock",
            "mac.touch_unlock_setup" => "mac.pc_unlock_setup",
            "mac.touch_stop" => "mac.pc_stop",
            "mac.touch_not_set_up" => "mac.pc_not_set_up",
            "mac.touch_refused" => "mac.pc_refused",
            "mac.touch_ended" => "mac.pc_ended",
            key => key,
        };
        type Said = HashMap<(&'static str, &'static str), &'static str>;
        static SAID: Mutex<Option<Said>> = Mutex::new(None);
        let words = i18n::t(key);
        if !key.starts_with("mac.") || !["Mac", "macOS", "\u{2318}", "Touch ID"].iter().any(|theirs| words.contains(theirs)) {
            return words;
        }
        let mut said = SAID.lock().unwrap_or_else(|broken| broken.into_inner());
        said.get_or_insert_default().entry((i18n::current().tag, key)).or_insert_with(|| on_linux(key, words).leak())
    }

    /// [`i18n::tf`], likewise. What is filled in is left as it is.
    pub fn tf(key: &'static str, args: &[(&str, &str)]) -> String {
        i18n::fill(t(key), args)
    }

    fn on_linux(key: &str, words: &str) -> String {
        // The keys have words on them.
        let words = words.replace('\u{2303}', "Ctrl").replace('\u{2325}', "Alt").replace('\u{2318}', "Super");
        let words = words.replace("macOS", "Linux");
        // This one names a button.
        if key == "mac.touch_set_up_tip" {
            return words.replace(i18n::t("mac.touch_unlock_setup"), i18n::t("mac.pc_unlock_setup"));
        }
        // Nothing has to be moved for it there.
        if key == "mac.login_items_failed" {
            let end = words.find(['.', '\u{3002}']).map_or(words.len(), |at| at + 1);
            return words[..end].trim_end_matches(['.', '\u{3002}']).to_string();
        }
        if NAMES_THE_SYSTEM.contains(&key) {
            return words.replace("Mac", "Linux");
        }
        // Korean's next letter follows the sound before it.
        words.replace("Mac\u{c774}", "PC\u{ac00}").replace("Mac", "PC")
    }
}

#[cfg(test)]
mod tests {
    use super::linux::{t, tf};
    use deskwarden_core::i18n;

    #[test]
    fn linux_is_never_called_a_mac() {
        for language in i18n::available() {
            i18n::with_language(language.tag, || {
                for key in ["mac.touch_unlock", "mac.touch_set_up_tip", "mac.touch_off_tip", "mac.touch_ended", "mac.locked_sleep", "mac.no_second_step", "mac.not_yet", "mac.address_cloud", "mac.scan_failed", "mac.keys_need_more", "mac.fill_key_missing"] {
                    let words = t(key);
                    assert!(!words.contains("Mac") && !words.contains("macOS") && !words.contains("Touch ID") && !words.contains('\u{2318}'), "{} {key}: {words}", language.tag);
                }
            });
        }
        i18n::with_language("en", || {
            assert_eq!(t("mac.locked_sleep"), "Locked when your PC went to sleep");
            assert_eq!(t("mac.login_items_failed"), "Linux didn't change that");
            assert_eq!(t("mac.not_yet"), "That isn't on Linux yet.");
            assert_eq!(tf("mac.server_said", &[("words", "Hello from a Mac")]), "The server said: Hello from a Mac");
        });
    }
}
