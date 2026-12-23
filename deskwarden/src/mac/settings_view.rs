//! Settings: the shared screen, with the pages and the rows that do something
//! on a Mac. What has no effect here yet is not shown, so that no switch is
//! one that changes nothing.

use deskwarden_core::chord::{Chord, Modifiers};
use crate::words::{t, tf};
use deskwarden_core::i18n::{self, Fonts};
use deskwarden_core::look::{SidebarStyle, TextSize, ThemeChoice};
use deskwarden_core::settings::{clamp_sync_poll_minutes, Settings};
use deskwarden_core::vault_bridge::VaultItem;
use deskwarden_ui::breach_scan::{ScanPanel, ScanStage};
use deskwarden_ui::kit::card::row_rule;
use deskwarden_ui::kit::controls;
use deskwarden_ui::settings_screen::chords::{self, Press};
use deskwarden_ui::settings_screen::language::{self, Follow};
use deskwarden_ui::settings_screen::rows::{
    self, button_row, card, control_row_tip, group, interval_row, segment_row, switch_row, value_row, IntervalEntry,
    STEPPER_STEP_WIDTH, STEPPER_VALUE_WIDTH,
};
use deskwarden_ui::settings_screen::{self, scan, NavAnswer, Page};
use eframe::egui::{Context, Ui};

use crate::language::on_mac;
use crate::desktop::{AnyApp, AtLogin};
use crate::fill::Switch;
use crate::health_view::{now_unix_millis, Health};
use crate::look;
use crate::transfer::Transfer;
use crate::update::Stage;

/// The pages with something on them here.
pub fn pages() -> &'static [Page] {
    if crate::reaches_other_apps() {
        &[Page::General, Page::Security, Page::Vault, Page::ImportExport, Page::Shortcuts, Page::Account, Page::About]
    } else {
        &[Page::General, Page::Security, Page::Vault, Page::ImportExport, Page::Account, Page::About]
    }
}

const HELP_URL: &str = "https://github.com/denis-platonov/deskwarden#readme";
const FEEDBACK_URL: &str = "https://github.com/denis-platonov/deskwarden/issues/new";
const PRIVACY_URL: &str = "https://github.com/denis-platonov/deskwarden/blob/main/PRIVACY.md";

/// The app's manifest, for its version: this crate's own is not the app's.
const APP_MANIFEST: &str = include_str!("../../Cargo.toml");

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
    /// `None` leaves the row out: there is nothing here to ask.
    pub at_login: Option<AtLogin>,
    /// Which shortcuts macOS accepted, in [`AnyApp::ALL`]'s order.
    pub works: [bool; AnyApp::COUNT],
    /// How the app's own update stands. `None` leaves it out, as above.
    pub update: Option<&'a Stage>,
    /// macOS's own languages, first choice first.
    pub languages: &'a [String],
    /// Where Fill has a switch: with it off, no shortcut is heard either.
    pub fill: Option<Switch>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SettingsAsk {
    Back,
    TouchOff,
    AtLogin(bool),
    Fill(bool),
    Open(String),
    /// The update's button, whatever it says now.
    Update,
    Import,
    Export,
}

/// Which page is open, and what is typed in its fields.
pub struct SettingsScreen {
    pub page: Page,
    lock_minutes: String,
    sync_minutes: String,
    interval: IntervalEntry,
    /// The shortcut whose row is waiting for keys, and why the last ones were
    /// not taken.
    choosing: Option<(AnyApp, Option<String>)>,
}

impl SettingsScreen {
    pub fn over(settings: &Settings) -> Self {
        Self {
            page: Page::General,
            lock_minutes: settings.auto_lock_minutes.to_string(),
            sync_minutes: settings.sync_poll_minutes.to_string(),
            interval: IntervalEntry::over(settings.clear_clipboard_seconds),
            choosing: None,
        }
    }

    /// Whether the next key pressed is a shortcut being chosen.
    pub fn is_choosing_keys(&self) -> bool {
        self.choosing.is_some()
    }
}

/// The app's version, as its manifest has it.
pub fn app_version() -> &'static str {
    APP_MANIFEST
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.split('"').next())
        .unwrap_or_default()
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
        pages(),
        &mut page,
        None,
        |_, answer| back = answer == NavAnswer::Back,
        |ui, screen, page| match *page {
            Page::General => asked = general(ui, settings, who),
            Page::Security => {
                asked = security(ui, screen, settings, who.touch);
                breaches(ui, settings, health, items);
            }
            Page::Vault => vault(ui, settings),
            Page::ImportExport => asked = import_export(ui, transfer),
            Page::Shortcuts => match who.fill {
                Some(now) => asked = fill_switch(ui, now),
                None => shortcuts(ui, screen, settings, who.works),
            },
            Page::Account => account(ui, screen, settings, who),
            _ => asked = about(ui, settings, who.update),
        },
    );
    if screen.page != page {
        screen.choosing = None;
    }
    screen.page = page;
    if back {
        return Some(SettingsAsk::Back);
    }
    asked
}

fn general(ui: &mut Ui, s: &mut Settings, who: &Who<'_>) -> Option<SettingsAsk> {
    let mut asked = None;
    if let Some(now) = who.at_login {
        group(ui, Some(t("settings.group_startup")), |ui| {
            card(ui, |ui| {
                let sub = match now {
                    AtLogin::NotAllowed => t("mac.login_items_off"),
                    AtLogin::Off | AtLogin::On if crate::ON_LINUX => t("settings.start_in_tray_label"),
                    AtLogin::Off | AtLogin::On => t("mac.at_login_sub"),
                };
                let mut on = now == AtLogin::On;
                switch_row(ui, t("mac.at_login"), sub, "", &mut on, true);
                if on != (now == AtLogin::On) {
                    asked = Some(SettingsAsk::AtLogin(on));
                }
            });
        });
    }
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
            row_rule(ui);
            let init = |saved: Option<&str>| {
                i18n::init(saved, who.languages);
            };
            // Every translation names Windows by its name.
            let system = t("settings.language_system").replace("Windows", crate::language::SYSTEM);
            let fonts = |ctx: &Context, _: &[Fonts]| look::use_language_fonts(ctx);
            let follow = Follow { system: &system, init: &init, fonts: &fonts };
            language::language_row(ui, s, t("settings.language_label"), &follow);
        });
    });
    asked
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
            row_rule(ui);
            // The idle switch turns every automatic lock off, as on Windows.
            let title = t("mac.lock_on_sleep");
            switch_row(ui, title, "", "", &mut s.lock_on_sleep, on);
            row_rule(ui);
            let tip = t("mac.lock_on_screen_tip");
            switch_row(ui, t("settings.lock_on_screen_lock_label"), "", tip, &mut s.lock_on_screen_lock, on);
            let title = t("mac.touch_unlock");
            match touch {
                TouchNow::Missing => {}
                TouchNow::On => {
                    row_rule(ui);
                    let tip = t("mac.touch_off_tip");
                    if button_row(ui, title, "", tip, t("mac.touch_off"), false) {
                        asked = Some(SettingsAsk::TouchOff);
                    }
                }
                TouchNow::Off => {
                    row_rule(ui);
                    let tip = t("mac.touch_set_up_tip");
                    value_row(ui, title, t("mac.touch_set_up"), tip, t("sidebar.lock_off"));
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
            if button_row(ui, t("vault.export_title"), t("mac.export_sub"), t("mac.export_tip"), button, false) && !transfer.is_exporting() {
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

/// The shortcuts that work in any app.
/// On Wayland the desktop has the shortcuts, and asks which keys.
fn fill_switch(ui: &mut Ui, now: Switch) -> Option<SettingsAsk> {
    let mut on = now != Switch::Off;
    card(ui, |ui| {
        switch_row(ui, t("mac.wl_fill"), t("mac.wl_sub"), "", &mut on, now != Switch::Asking);
        row_rule(ui);
        rows::note_row(ui, t("settings.page_shortcuts"), t("mac.wl_keys_sub"), "");
    });
    (on != (now != Switch::Off)).then_some(SettingsAsk::Fill(on))
}

fn shortcuts(ui: &mut Ui, screen: &mut SettingsScreen, s: &mut Settings, works: [bool; AnyApp::COUNT]) {
    card(ui, |ui| {
        for (i, (which, works)) in AnyApp::ALL.into_iter().zip(works).enumerate() {
            if i > 0 {
                row_rule(ui);
            }
            shortcut(ui, screen, s, which, works);
        }
    });
}

fn shortcut(ui: &mut Ui, screen: &mut SettingsScreen, s: &mut Settings, which: AnyApp, works: bool) {
    let refused = screen.choosing.as_ref().filter(|(row, _)| *row == which).map(|(_, why)| why.clone());
    let choosing = refused.is_some();
    let bound = which.chord(&s.shortcuts);
    let sub = match (refused, works) {
        (Some(why), _) => why.unwrap_or_else(|| t("mac.choose_keys").into()),
        (None, false) => t("mac.keys_refused").into(),
        (None, true) => t("mac.keys_work").into(),
    };
    let (mut pressed, mut cleared) = (false, false);
    let width = chords::controls_width(ui, choosing, bound);
    control_row_tip(ui, which.label(), &sub, "", !choosing && !works, width, |ui| {
        ui.spacing_mut().item_spacing.x = chords::CONTROL_GAP;
        if !choosing && bound.is_some() {
            cleared = rows::outline_button(ui, chords::clear_word(), true);
        }
        pressed = chords::chord_button(ui, choosing, bound);
    });
    if cleared {
        which.set(&mut s.shortcuts, None);
        screen.choosing = None;
    } else if pressed {
        screen.choosing = (!choosing).then_some((which, None));
    } else if choosing {
        let why = match chords::press(ui) {
            None => return,
            Some(Press::Cancel) => None,
            Some(Press::Clear) => {
                which.set(&mut s.shortcuts, None);
                None
            }
            Some(Press::Unusable) => Some(t("prefs.shortcut_unusable_key").to_string()),
            Some(Press::Chord(chord)) => match refusal(which, chord, s) {
                None => {
                    which.set(&mut s.shortcuts, Some(chord));
                    None
                }
                why => why,
            },
        };
        screen.choosing = why.map(|why| (which, Some(why)));
        // The row was drawn before the key was read.
        ui.ctx().request_repaint();
    }
}

/// Why `chord` cannot be `which`'s.
fn refusal(which: AnyApp, chord: Chord, s: &Settings) -> Option<String> {
    // Shift alone still types a letter.
    if (chord.mods - Modifiers::SHIFT).is_empty() {
        return Some(t("mac.keys_need_more").into());
    }
    let other = AnyApp::ALL.into_iter().find(|other| *other != which && other.chord(&s.shortcuts) == Some(chord))?;
    Some(tf("mac.keys_taken", &[("name", other.label())]))
}

fn account(ui: &mut Ui, screen: &mut SettingsScreen, s: &mut Settings, who: &Who<'_>) {
    group(ui, Some(t("settings.group_account")), |ui| {
        card(ui, |ui| value_row(ui, t("prefs.account_label"), who.server, "", who.email));
    });
    group(ui, Some(t("settings.group_sync")), |ui| {
        card(ui, |ui| {
            let (title, sub, tip) = (t("prefs.sync_push_label"), t("prefs.sync_push_sub"), t("prefs.sync_push_tip"));
            switch_row(ui, title, sub, tip, &mut s.sync_push, true);
            row_rule(ui);
            let tip = t("prefs.sync_poll_enabled_tip");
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

/// What the button asks for. A Linux package is not the app's to replace, so
/// it leads to the page that has the next one, and says what is new.
fn goes_on(stage: &Stage) -> SettingsAsk {
    match stage {
        Stage::Available(release) if crate::ON_LINUX => SettingsAsk::Open(release.page()),
        _ => SettingsAsk::Update,
    }
}

/// How an update stands, and the button that takes it further. The button is
/// there but inert while something is under way.
fn update(ui: &mut Ui, settings: &mut Settings, stage: &Stage) -> Option<SettingsAsk> {
    let mut asked = None;
    let at = |key, release: &crate::update::Release| tf(key, &[("version", &release.version)]);
    let (words, button, busy) = match stage {
        Stage::Idle => (t("prefs.update_idle_description").to_string(), t("prefs.update_check_button"), false),
        Stage::Checking => (t("prefs.update_checking_description").to_string(), t("prefs.update_checking_button"), true),
        Stage::UpToDate => (t("prefs.update_up_to_date_description").to_string(), t("prefs.update_check_button"), false),
        Stage::Available(release) => (at("prefs.update_available_status", release), t("prefs.update_download_button"), false),
        Stage::Downloading { release, .. } => (at("prefs.update_downloading_status", release), t("prefs.update_downloading_button"), true),
        Stage::Ready(release) => (at("prefs.update_ready_version", release), t("prefs.update_restart_button"), false),
        Stage::Installing(release) => (at("mac.update_installing", release), t("mac.update_installing_button"), true),
        Stage::Failed { why, .. } => (tf("prefs.update_failed", &[("message", why)]), t("prefs.update_retry_button"), false),
    };
    let release = match stage {
        Stage::Available(release) | Stage::Ready(release) | Stage::Downloading { release, .. } => Some(release),
        _ => None,
    };
    // There the button leads to the same page.
    let release = release.filter(|_| !crate::ON_LINUX);
    group(ui, Some(t("prefs.updates_label")), |ui| {
        card(ui, |ui| {
            let (title, sub, tip) = (t("prefs.update_check_label"), t("prefs.update_check_sub"), t("prefs.update_check_tip"));
            switch_row(ui, title, sub, tip, &mut settings.check_for_updates, true);
            row_rule(ui);
            let width = controls::button_width(ui.ctx(), controls::ButtonKind::Outline, controls::ROW, button, false);
            rows::status_row(ui, &words, width, |ui| {
                if rows::outline_button(ui, button, !busy) {
                    asked = Some(goes_on(stage));
                }
            });
            if let Stage::Downloading { done, total: Some(total), .. } = stage {
                row_rule(ui);
                rows::card_row(ui, |ui| rows::progress_track(ui, (*done as f32 / (*total).max(1) as f32).min(1.0)));
            }
            if let Some(release) = release {
                row_rule(ui);
                if button_row(ui, t("mac.update_news"), "", "", t("settings.button_open"), false) {
                    asked = Some(SettingsAsk::Open(release.page()));
                }
            }
        });
    });
    asked
}

fn about(ui: &mut Ui, settings: &mut Settings, stage: Option<&Stage>) -> Option<SettingsAsk> {
    let mut asked = None;
    group(ui, None, |ui| {
        card(ui, |ui| {
            let (title, sub) = (t("settings.about_version_label"), t("settings.about_version_sub"));
            value_row(ui, title, sub, "", &format!("Deskwarden {}", app_version()));
        });
    });
    if let Some(stage) = stage {
        asked = update(ui, settings, stage);
    }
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
                    asked = Some(SettingsAsk::Open(url.to_string()));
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
    fn a_linux_package_is_fetched_from_its_page_and_the_mac_app_fetches_its_own() {
        let found = Stage::Available(crate::update::tests::found());
        let page = "https://github.com/denis-platonov/deskwarden/releases/tag/v9.1.0";
        assert!(match goes_on(&found) {
            SettingsAsk::Open(to) => crate::ON_LINUX && to == page,
            ask => !crate::ON_LINUX && matches!(ask, SettingsAsk::Update),
        });
        assert!(matches!(goes_on(&Stage::Idle), SettingsAsk::Update), "looking is the app's own");
    }

    // One with Linux on it is one.
    #[cfg(not(target_os = "linux"))]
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
