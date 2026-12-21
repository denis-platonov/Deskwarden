//! Settings: the shared screen, with the pages and the rows that do something
//! on a Mac. What has no effect here yet is not shown, so that no switch is
//! one that changes nothing.

use deskwarden_core::i18n::t;
use deskwarden_core::look::{SidebarStyle, TextSize, ThemeChoice};
use deskwarden_core::settings::{clamp_sync_poll_minutes, Settings};
use deskwarden_core::vault_bridge::VaultItem;
use deskwarden_ui::breach_scan::{ScanPanel, ScanStage};
use deskwarden_ui::kit::card::row_rule;
use deskwarden_ui::settings_screen::rows::{
    self, button_row, card, control_row_tip, group, interval_row, segment_row, switch_row, value_row, IntervalEntry,
    STEPPER_STEP_WIDTH, STEPPER_VALUE_WIDTH,
};
use deskwarden_ui::settings_screen::{self, scan, NavAnswer, Page};
use eframe::egui::Ui;

use crate::health_view::{now_unix_millis, Health};
use crate::transfer::Transfer;

/// The pages with something on them here.
pub const PAGES: [Page; 6] =
    [Page::General, Page::Security, Page::Vault, Page::ImportExport, Page::Account, Page::About];

const HELP_URL: &str = "https://github.com/denis-platonov/deskwarden#readme";
const FEEDBACK_URL: &str = "https://github.com/denis-platonov/deskwarden/issues/new";
const PRIVACY_URL: &str = "https://github.com/denis-platonov/deskwarden/blob/main/PRIVACY.md";

/// The app's manifest, for its version: this crate's own is not the app's.
const APP_MANIFEST: &str = include_str!("../../Cargo.toml");

const EXPORT_SUB: &str = "An encrypted file only this account can open";
const EXPORT_TIP: &str = "Bitwarden's own encrypted export. Import it into this same account to get your items back. \
    Another account can't open it, and it leaves out the Trash and attachments.";

/// Whether Touch ID opens this account.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchNow {
    /// No finger can be asked for on this Mac now.
    Missing,
    Off,
    On,
}

/// Who is signed in, and what opens their vault.
pub struct Who<'a> {
    pub email: &'a str,
    pub server: &'a str,
    pub touch: TouchNow,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SettingsAsk {
    Back,
    TouchOff,
    Open(&'static str),
    Import,
    Export,
}

/// Which page is open, and what is typed in its fields.
pub struct SettingsScreen {
    pub page: Page,
    lock_minutes: String,
    sync_minutes: String,
    interval: IntervalEntry,
}

impl SettingsScreen {
    pub fn over(settings: &Settings) -> Self {
        Self {
            page: Page::General,
            lock_minutes: settings.auto_lock_minutes.to_string(),
            sync_minutes: settings.sync_poll_minutes.to_string(),
            interval: IntervalEntry::over(settings.clear_clipboard_seconds),
        }
    }
}

/// The app's version, as its manifest has it.
pub fn app_version() -> &'static str {
    APP_MANIFEST
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.split('"').next())
        .unwrap_or_default()
}

/// Windows' words for this computer, as a Mac says them.
fn on_mac(words: &str) -> String {
    words.replace("your PC", "your Mac")
}

/// Draws the screen over `ui`'s rect. Switches write into `settings` at once.
/// The breach scan runs in `health`, over `items`.
pub fn draw(
    ui: &mut Ui,
    screen: &mut SettingsScreen,
    settings: &mut Settings,
    who: &Who<'_>,
    health: &mut Health,
    transfer: &Transfer,
    items: &[VaultItem],
) -> Option<SettingsAsk> {
    let mut back = false;
    let mut asked = None;
    let mut page = screen.page;
    settings_screen::draw(
        ui,
        screen,
        &PAGES,
        &mut page,
        None,
        |_, answer| back = answer == NavAnswer::Back,
        |ui, screen, page| match *page {
            Page::General => general(ui, settings),
            Page::Security => {
                asked = security(ui, screen, settings, who.touch);
                breaches(ui, settings, health, items);
            }
            Page::Vault => vault(ui, settings),
            Page::ImportExport => asked = import_export(ui, transfer),
            Page::Account => account(ui, screen, settings, who),
            _ => asked = about(ui),
        },
    );
    screen.page = page;
    if back {
        return Some(SettingsAsk::Back);
    }
    asked
}

fn general(ui: &mut Ui, s: &mut Settings) {
    group(ui, Some(t("settings.group_look")), |ui| {
        card(ui, |ui| {
            let styles = [SidebarStyle::Navy, SidebarStyle::Light];
            let names = [t("settings.sidebar_navy"), t("settings.sidebar_light")];
            pick(ui, t("prefs.sidebar_style_label"), &names, &styles, &mut s.sidebar_style);
            row_rule(ui);
            let themes = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System];
            let names = [t("settings.theme_light"), t("settings.theme_dark"), t("settings.theme_system")];
            pick(ui, t("settings.theme_label"), &names, &themes, &mut s.theme);
            row_rule(ui);
            let sizes = [TextSize::Default, TextSize::Large, TextSize::Larger];
            let names = [t("settings.text_default"), t("settings.text_large"), t("settings.text_larger")];
            pick(ui, t("settings.text_size_label"), &names, &sizes, &mut s.text_size);
        });
    });
}

/// A segmented row over `value`, one segment for each of `all`.
fn pick<T: Copy + PartialEq>(ui: &mut Ui, title: &str, names: &[&str], all: &[T], value: &mut T) {
    let now = all.iter().position(|each| each == value).unwrap_or(0);
    if let Some(picked) = segment_row(ui, title, "", "", names, now) {
        *value = all[picked];
    }
}

fn security(ui: &mut Ui, screen: &mut SettingsScreen, s: &mut Settings, touch: TouchNow) -> Option<SettingsAsk> {
    let mut asked = None;
    group(ui, Some(t("settings.group_locking")), |ui| {
        card(ui, |ui| {
            let title = t("prefs.auto_lock_enabled_label");
            switch_row(ui, title, "", t("settings.idle_lock_tip"), &mut s.auto_lock_enabled, true);
            row_rule(ui);
            let on = s.auto_lock_enabled;
            let (title, sub, tip) =
                (t("prefs.auto_lock_label"), t("settings.idle_minutes_sub"), t("settings.idle_minutes_tip"));
            control_row_tip(ui, title, sub, tip, !on, stepper_width(), |ui| {
                s.auto_lock_minutes = rows::minutes_stepper(ui, s.auto_lock_minutes, &mut screen.lock_minutes, on);
            });
            let title = "Unlock with Touch ID";
            match touch {
                TouchNow::Missing => {}
                TouchNow::On => {
                    row_rule(ui);
                    let tip = "Turning it off deletes the login this Mac keeps for it. Your vault password still works.";
                    if button_row(ui, title, "", tip, "Turn off", false) {
                        asked = Some(SettingsAsk::TouchOff);
                    }
                }
                TouchNow::Off => {
                    row_rule(ui);
                    let tip = "Lock the vault, type your vault password, then choose Unlock and set up Touch ID.";
                    value_row(ui, title, "Set up from the lock screen", tip, "Off");
                }
            }
        });
    });
    group(ui, Some(t("settings.group_privacy")), |ui| {
        card(ui, |ui| {
            let (title, sub) = (t("prefs.clipboard_master_label"), t("prefs.clipboard_master_sub"));
            switch_row(ui, title, sub, "", &mut s.clear_clipboard, true);
            row_rule(ui);
            let on = s.clear_clipboard;
            let (title, sub) = (t("prefs.clipboard_on_lock_label"), t("prefs.clipboard_on_lock_sub"));
            switch_row(ui, title, sub, "", &mut s.clear_clipboard_on_lock, on);
            row_rule(ui);
            let (title, sub) = (t("prefs.clipboard_on_quit_label"), t("prefs.clipboard_on_quit_sub"));
            switch_row(ui, title, sub, "", &mut s.clear_clipboard_on_quit, on);
            row_rule(ui);
            interval_row(ui, &mut screen.interval, &mut s.clear_clipboard_seconds, on);
        });
    });
    asked
}

/// The automatic check's switch, and the one button that checks the whole
/// vault at once.
fn breaches(ui: &mut Ui, s: &mut Settings, health: &mut Health, items: &[VaultItem]) {
    group(ui, Some(t("settings.group_breaches")), |ui| {
        card(ui, |ui| {
            let (title, sub) = (t("prefs.breach_label"), t("prefs.breach_sub"));
            switch_row(ui, title, sub, &on_mac(t("prefs.breach_tip")), &mut s.check_breaches, true);
        });
        if scan::draw(ui, health.scan.stage(), &health.history, &on_mac(scan::scan_idle_tip())) {
            match &health.with {
                Some(with) => health.scan.begin_scan_of(items, with, now_unix_millis()),
                None => health.scan = ScanPanel::parked(ScanStage::Unavailable),
            }
        }
    });
}

fn import_export(ui: &mut Ui, transfer: &Transfer) -> Option<SettingsAsk> {
    let mut asked = None;
    group(ui, None, |ui| {
        card(ui, |ui| {
            let (title, sub, tip) = (t("settings.import_label"), t("settings.import_sub"), t("settings.import_tip"));
            if button_row(ui, title, sub, tip, t("settings.import_button"), false) {
                asked = Some(SettingsAsk::Import);
            }
            row_rule(ui);
            let button = if transfer.is_exporting() { t("vault.exporting") } else { t("vault.export_vault") };
            if button_row(ui, t("vault.export_title"), EXPORT_SUB, EXPORT_TIP, button, false) && !transfer.is_exporting() {
                asked = Some(SettingsAsk::Export);
            }
            if let Some((well, words)) = &transfer.said {
                rows::card_row(ui, |ui| if *well { rows::sub_note(ui, words) } else { rows::error_note(ui, words) });
            }
        });
    });
    asked
}

fn vault(ui: &mut Ui, s: &mut Settings) {
    group(ui, Some(t("settings.group_display")), |ui| {
        card(ui, |ui| {
            let tip = on_mac(t("prefs.fetch_icons_tip"));
            switch_row(ui, t("prefs.fetch_icons_label"), "", &tip, &mut s.fetch_icons, true);
            row_rule(ui);
            let on = s.fetch_icons;
            let tip = on_mac(t("prefs.direct_icons_tip"));
            let (title, sub) = (t("prefs.direct_icons_label"), t("prefs.direct_icons_sub"));
            switch_row(ui, title, sub, &tip, &mut s.fetch_icons_direct, on);
            row_rule(ui);
            // Not a child of the switch above, unlike on Windows' page: an
            // address on your own network is always asked directly.
            let (title, sub, tip) = (t("prefs.lan_tls_label"), t("prefs.lan_tls_sub"), t("prefs.lan_tls_tip"));
            switch_row(ui, title, sub, tip, &mut s.icons_ignore_tls_on_private_hosts, on);
            row_rule(ui);
            let (title, sub, tip) =
                (t("prefs.brand_logos_label"), t("prefs.brand_logos_sub"), t("prefs.brand_logos_tip"));
            switch_row(ui, title, sub, tip, &mut s.use_brand_logos, true);
            row_rule(ui);
            let (title, sub, tip) =
                (t("prefs.totp_secret_label"), t("prefs.totp_secret_sub"), t("prefs.totp_secret_tip"));
            switch_row(ui, title, sub, tip, &mut s.reveal_totp_seed, true);
        });
    });
}

fn account(ui: &mut Ui, screen: &mut SettingsScreen, s: &mut Settings, who: &Who<'_>) {
    group(ui, Some(t("settings.group_account")), |ui| {
        card(ui, |ui| value_row(ui, t("prefs.account_label"), who.server, "", who.email));
    });
    group(ui, Some(t("settings.group_sync")), |ui| {
        card(ui, |ui| {
            let tip = "Checks for changes made in other Bitwarden apps while the vault is open, when you switch back \
                       to it and on the interval below. Off, the vault still updates when it opens and when you press \
                       Sync.";
            let (title, sub) = (t("prefs.sync_poll_enabled_label"), t("prefs.sync_poll_enabled_sub"));
            switch_row(ui, title, sub, tip, &mut s.sync_polling, true);
            row_rule(ui);
            let on = s.sync_polling;
            let (title, sub, tip) = (t("prefs.sync_poll_label"), t("prefs.sync_poll_sub"), t("prefs.sync_poll_tip"));
            control_row_tip(ui, title, sub, tip, !on, stepper_width(), |ui| {
                let (now, typed) = (s.sync_poll_minutes, &mut screen.sync_minutes);
                s.sync_poll_minutes = rows::minutes_stepper_with(ui, now, typed, on, clamp_sync_poll_minutes);
            });
        });
    });
}

fn about(ui: &mut Ui) -> Option<SettingsAsk> {
    let mut asked = None;
    group(ui, None, |ui| {
        card(ui, |ui| {
            let (title, sub) = (t("settings.about_version_label"), t("settings.about_version_sub"));
            value_row(ui, title, sub, "", &format!("Deskwarden {}", app_version()));
        });
    });
    group(ui, Some(t("settings.group_support")), |ui| {
        card(ui, |ui| {
            let links = [
                (t("settings.help_label"), t("settings.button_open"), HELP_URL),
                (t("settings.feedback_label"), t("settings.button_write"), FEEDBACK_URL),
                (t("settings.privacy_label"), t("settings.button_open"), PRIVACY_URL),
            ];
            for (i, (title, button, url)) in links.into_iter().enumerate() {
                if i > 0 {
                    row_rule(ui);
                }
                if button_row(ui, title, "", "", button, false) {
                    asked = Some(SettingsAsk::Open(url));
                }
            }
        });
    });
    asked
}

fn stepper_width() -> f32 {
    STEPPER_STEP_WIDTH * 2.0 + STEPPER_VALUE_WIDTH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_the_apps_and_not_this_crates() {
        let version = app_version();
        assert!(version.split('.').count() >= 3 && version != env!("CARGO_PKG_VERSION"), "{version:?}");
        assert!(APP_MANIFEST.contains(&format!("version = \"{version}\"")));
    }

    #[test]
    fn no_row_calls_this_computer_a_pc() {
        for words in [t("prefs.fetch_icons_tip"), t("prefs.direct_icons_tip"), t("prefs.breach_tip"), scan::scan_idle_tip()] {
            assert!(words.contains("PC"), "control: {words}");
            assert!(!on_mac(words).contains("PC"), "{words}");
        }
        for plain in [t("prefs.lan_tls_tip"), t("prefs.brand_logos_tip"), t("prefs.sync_poll_tip"), t("settings.idle_lock_tip")] {
            assert!(!plain.contains("PC") && !plain.contains("Windows"), "{plain}");
        }
    }
}
