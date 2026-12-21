//! The look of Deskwarden on every operating system: the theme's type and
//! colours, and the v2 design's widget kit. It draws with egui and asks the
//! system for nothing; what only one system knows is handed in by its app.
//!
//! The app re-exports [`kit`] and [`theme`] under their old paths.

pub use deskwarden_core::{
    app_match, app_profile, card_brand, daemon_link, favicon, generator_mode, invite_link, key_plan, key_sequence, look,
    change_feed, fill_stats, vault_api, vault_cache, vault_host,
    http_agent, password_gen, password_strength, receive_history, record, rest, scan_history, sent_history, settings, uri_match, vault_bridge,
};
/// What a Send is, under the name the screens have always used.
pub use deskwarden_core::send_model as send;

pub mod app_names;
pub mod brand_mark;
pub mod breach;
pub mod breach_scan;
pub mod card_mark;
pub mod chrome;
pub mod i18n;
pub mod local_time;
pub mod copy;
pub mod item_icon;
pub mod item_look;
pub mod kind_mark;
pub mod kit;
pub mod settings_screen;
pub mod theme;
pub mod theme_watch;
pub mod totp_form;
pub mod vault_window;

#[cfg(any(test, feature = "test-support"))]
pub use deskwarden_core::{allocator_probe, below_cut, test_http, test_scratch};

/// The probe every "does this secret reach the allocator in the clear" test
/// in this crate asks, registered for this crate's own test binary only.
#[cfg(test)]
#[global_allocator]
static WATCHER: allocator_probe::Watcher = allocator_probe::Watcher;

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

    /// The core's rule, for the crate above it: egui is this crate's business,
    /// an operating system is not.
    #[test]
    fn this_crate_knows_no_operating_system() {
        // Split so this file does not match itself.
        let needles = [
            concat!("windows", "::"),
            concat!("windows", "_sys"),
            concat!("objc", "2"),
            concat!("target", "_os"),
            concat!("cfg(", "windows"),
            concat!("cfg(", "unix"),
            concat!("std::os::", "windows"),
            concat!("std::os::", "unix"),
        ];
        let offences = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .filter(|line| needles.iter().any(|n| line.contains(n)))
                .map(|line| line.trim().to_string())
                .collect()
        };
        assert_eq!(offences(concat!("use windows", "::Win32;")).len(), 1, "control");
        let mut files = Vec::new();
        sources(Path::new(env!("CARGO_MANIFEST_DIR")), &mut files);
        assert!(files.len() >= 24, "the walk found only {} files", files.len());
        for file in files {
            let found = offences(&std::fs::read_to_string(&file).unwrap());
            assert!(found.is_empty(), "{} knows its operating system: {found:?}", file.display());
        }
    }
}
