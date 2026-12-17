//! Translation, as this app uses it: `deskwarden-core`'s `i18n`, told which
//! languages Windows prefers.
//!
//! The catalogs, the lookup and the file format are the core's and are
//! documented there. Everything is re-exported, so a screen still writes
//! `i18n::t("login.title")`.

mod system;

pub use deskwarden_core::i18n::*;
pub use system::day_time;

/// Picks and sets the language for this process: the saved one, else the
/// first of Windows' display languages that has a catalog, else English.
pub fn init(saved: Option<&str>) -> &'static Locale {
    deskwarden_core::i18n::init(saved, &system::preferred_languages())
}

/// The language a first run on this computer would open in.
pub fn system_default() -> &'static Locale {
    deskwarden_core::i18n::system_default(&system::preferred_languages())
}

#[cfg(test)]
mod tests {
    /// **English is what the screens always said.** Each line pairs what the converted code
    /// answers now with the literal the code held before the catalog existed. The catalog
    /// text itself is checked against the original sources by `scripts/i18n/verify_english.py`;
    /// this is the same fact asked of the running functions, on the screens people see first.
    #[test]
    fn english_is_what_the_screens_always_said() {
        use crate::{kit::auth, login_ui, second_factor_ui as sf, tray, tray_popup};
        let pins: Vec<(String, &str)> = vec![
            (auth::headline().into(), "Your vault, in every app."),
            (auth::brand_foot().into(), "Works with your Bitwarden account. Not affiliated with Bitwarden, Inc."),
            (auth::hello_label().into(), "Unlock with Windows Hello"),
            (auth::lock_sub().into(), "Your vault is locked"),
            (login_ui::enter_email().into(), "Enter your email."),
            (login_ui::bad_email().into(), "That doesn't look like an email address."),
            (login_ui::enter_password().into(), "Enter your vault password."),
            (login_ui::too_many_title().into(), "Too many tries"),
            (login_ui::sign_in_title().into(), "Log in"),
            (login_ui::friendly_auth_error("invalid master password"), "That vault password didn't work. Check it and try again."),
            (login_ui::friendly_auth_error("rate limit"), "Too many failed attempts. Wait a few minutes, then try again."),
            (sf::factor_title(&crate::rest::api::SecondFactor::Authenticator).into(), "Authenticator app"),
            (sf::provider_name(7), "a security key (WebAuthn)"),
            (sf::provider_name(9), "an unrecognised two-step method (9)"),
            (sf::send_code_label().into(), "Send code"),
            (sf::message_for(sf::Trouble::CodeRejected).into(), "That code didn't work. Check it and try again \u{2014} codes change every 30 seconds."),
            (tray::fill_hint(&crate::hotkey::HotkeyStatus::Armed, "Ctrl+Alt+B"), "Fill:  Ctrl+Alt+B"),
            (tray_popup::label_for(true, 0, 0), "RECENT"),
            (tray_popup::label_for(false, 3, 9), "TOP 3 OF 9 MATCHES"),
            (tray_popup::toast_for(tray_popup::Field::Password, tray_popup::CopyResult::Copied).into(), "Password copied"),
        ];
        for (actual, english) in pins {
            assert_eq!(actual, english);
        }
    }
}
