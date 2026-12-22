//! Settings > General > Language. The picker is the shared one,
//! [`deskwarden_ui::settings_screen::language`]; Windows' part is where its
//! "System default (Windows)" and its fonts come from.
//!
//! `settings.json` takes the value the way every other preference does (the
//! window hands the edit to the daemon, which re-runs [`i18n::init`] for the
//! tray and the cards it draws).

use eframe::egui::{self, Ui};

use crate::i18n;
use crate::settings::Settings;
use crate::theme;

pub use deskwarden_ui::settings_screen::language::is_open;
use deskwarden_ui::settings_screen::language::{self, Follow};

fn with_follow<R>(body: impl FnOnce(&Follow<'_>) -> R) -> R {
    let init = |saved: Option<&str>| {
        i18n::init(saved);
    };
    body(&Follow { system: i18n::t("settings.language_system"), init: &init, fonts: &theme::set_fonts_for })
}

/// Opens the menu without a click: for `ui_preview`, which has no pointer.
pub fn open(ctx: &egui::Context) {
    with_follow(|follow| language::open(ctx, follow));
}

/// The Language row on General, and its menu while it is open.
pub fn language_row(ui: &mut Ui, settings: &mut Settings, title: &str) {
    with_follow(|follow| language::language_row(ui, settings, title, follow));
}
