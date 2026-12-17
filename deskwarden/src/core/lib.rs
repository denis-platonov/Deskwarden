//! What Deskwarden is on every operating system.
//!
//! The rule is one line: **nothing here may know which system it is running
//! on.** No Win32, no egui, no `cfg` on a target. What needs the system goes
//! in the app and reaches this crate, never the other way round.
//! [`tests::this_crate_knows_no_operating_system`] is that rule.
//!
//! The app re-exports every module under its old path, so `crate::otpauth` in
//! the app and `deskwarden::otpauth` in `main.rs` still mean what they did.

pub mod app_match;
/// Which copy of the app this is, and where its files are.
pub mod app_profile;
pub mod at_rest;
pub mod card_brand;
pub mod chord;
pub mod fill_shortcut;
pub mod fill_recall;
pub mod fill_stats;
pub mod generator_mode;
pub mod http_agent;
/// The translations and the functions that read them. Which languages the
/// system prefers is the app's to find out and pass to `init`.
pub mod i18n;
pub mod invite_link;
/// Civil dates. The machine's own time zone is the app's `SystemZone`.
pub mod local_time;
pub mod logging;
pub mod look;
pub mod multi_account;
pub mod otpauth;
pub mod password_strength;
/// A Bitwarden Send as both back ends see it.
pub mod send_model;
/// The sentences a Send's errors and dates are told in.
pub mod send_words;
pub mod service_token;
#[cfg(any(test, feature = "test-support"))]
pub mod test_http;
#[cfg(any(test, feature = "test-support"))]
pub mod test_scratch;
pub mod totp;
pub mod window_event;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the crate's own source").flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// The offending needles on the code lines of `text`; a comment may say
    /// "Windows" as often as it likes.
    fn offences(text: &str) -> Vec<String> {
        // Split so this file does not match itself.
        let needles = [
            concat!("windows", "::"),
            concat!("windows", "_sys"),
            concat!("objc", "2"),
            concat!("egui", "::"),
            concat!("eframe", "::"),
            concat!("target", "_os"),
            concat!("target", "_family"),
            concat!("cfg(", "windows"),
            concat!("cfg(", "unix"),
            concat!("cfg!(", "windows"),
            concat!("std::os::", "windows"),
            concat!("std::os::", "unix"),
        ];
        text.lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(|line| needles.iter().filter(|n| line.contains(**n)).map(move |n| format!("{n} in `{}`", line.trim())))
            .collect()
    }

    #[test]
    fn this_crate_knows_no_operating_system() {
        // Controls first: the reader sees an offence, and reads past a comment.
        assert_eq!(offences(concat!("use windows", "::Win32::Foundation::HWND;")).len(), 1);
        assert!(offences(concat!("// use windows", "::Win32;")).is_empty());

        let mut files = Vec::new();
        sources(Path::new(env!("CARGO_MANIFEST_DIR")), &mut files);
        assert!(files.len() >= 19, "the walk found only {} files", files.len());
        for file in files {
            let found = offences(&std::fs::read_to_string(&file).unwrap());
            assert!(found.is_empty(), "{} knows its operating system: {found:?}", file.display());
        }
    }
}
