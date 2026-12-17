//! Whether Windows is in dark mode, for Settings > General > Theme > System
//! (spec D2).
//!
//! Windows keeps the choice in one DWORD, `AppsUseLightTheme`, under the
//! current user's `Themes\Personalize` key: 0 means apps are dark, 1 light,
//! and a machine that has never been asked has no value at all (light).
//! Read-only and cheap, so the vault window asks once a second rather than
//! subscribing to a change message it has no window procedure for.

/// What the value means. `None` (no value, or a key that could not be read)
/// is light: it is what Windows itself does.
#[must_use]
pub const fn dark_from_value(apps_use_light_theme: Option<u32>) -> bool {
    matches!(apps_use_light_theme, Some(0))
}

/// Reads `AppsUseLightTheme`.
fn read_apps_use_light_theme() -> Option<u32> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
    let subkey = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = HSTRING::from("AppsUseLightTheme");
    unsafe {
        let mut key = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut key).ok().ok()?;
        let mut data = [0u8; 4];
        let mut len = 4u32;
        let read = RegQueryValueExW(key, PCWSTR(name.as_ptr()), None, None, Some(data.as_mut_ptr()), Some(&mut len));
        let _ = RegCloseKey(key);
        (read.is_ok() && len == 4).then(|| u32::from_le_bytes(data))
    }
}

/// Whether Windows' app theme is dark right now.
#[must_use]
pub fn apps_use_dark() -> bool {
    dark_from_value(read_apps_use_light_theme())
}

pub use deskwarden_ui::theme_watch::Watcher;

/// [`ThemeFollower`](crate::kit::tokens::ThemeFollower) against the real
/// registry, which the kit does not know about.
pub trait FollowWindows {
    /// Sets `ctx`'s palette for `choice`, asking Windows when it is `System`.
    fn apply(&self, ctx: &eframe::egui::Context, choice: crate::look::ThemeChoice);
}

impl FollowWindows for crate::kit::tokens::ThemeFollower {
    fn apply(&self, ctx: &eframe::egui::Context, choice: crate::look::ThemeChoice) {
        self.apply_with(ctx, choice, apps_use_dark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_zero_means_dark() {
        assert!(dark_from_value(Some(0)));
        assert!(!dark_from_value(Some(1)));
        assert!(!dark_from_value(None), "no value is Windows' light default");
    }

    #[test]
    fn reading_the_real_value_does_not_panic() {
        let _ = apps_use_dark();
    }
}
