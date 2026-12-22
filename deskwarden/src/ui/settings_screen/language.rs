//! The language picker: a row whose menu lists the system's own language and
//! every language the app has a catalog for, each named in itself.
//!
//! What it takes to follow the system and to load a script's fonts is each
//! app's own, and is handed in as [`Follow`].

use eframe::egui::{self, Ui, Vec2};

use crate::i18n::{self, Fonts};
use crate::kit::controls::{self, ButtonKind};
use crate::kit::menu as kit_menu;
use crate::kit::tokens::palette;
use deskwarden_core::settings::Settings;

/// Every language whose name needs a font the bundled faces do not have. Held
/// for as long as the menu is open.
const EVERY_SCRIPT: [Fonts; 5] =
    [Fonts::Greek, Fonts::ChineseSimplified, Fonts::ChineseTraditional, Fonts::Japanese, Fonts::Korean];

/// What differs between the apps.
pub struct Follow<'a> {
    /// What the row says when no language is chosen.
    pub system: &'a str,
    /// Puts a choice into force, `None` being the system's own language.
    pub init: &'a dyn Fn(Option<&str>),
    /// Loads the fonts of the language in force, and of these scripts too.
    pub fonts: &'a dyn Fn(&egui::Context, &[Fonts]),
}

const MENU_WIDTH: f32 = 340.0;
const MENU_MAX_HEIGHT: f32 = 360.0;

fn open_id() -> egui::Id {
    egui::Id::new("settings-language-menu-open")
}

fn area_id() -> egui::Id {
    egui::Id::new("settings-language-menu")
}

/// The id of one option's row: `None` is the system's own language.
pub fn option_id(tag: Option<&str>) -> egui::Id {
    egui::Id::new(("settings-language-option", tag.unwrap_or("")))
}

pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id())).unwrap_or(false)
}

/// Opens the menu without a click, for a screenshot.
pub fn open(ctx: &egui::Context, follow: &Follow<'_>) {
    set_open(ctx, true, follow);
}

fn set_open(ctx: &egui::Context, open: bool, follow: &Follow<'_>) {
    if is_open(ctx) == open {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
    // Opening loads every script so each name is drawn in its own letters;
    // closing puts back only the language in force.
    (follow.fonts)(ctx, if open { &EVERY_SCRIPT } else { &[] });
    ctx.request_repaint();
}

/// The language a stored setting means, or `None` for "follow the system" --
/// which is also what a tag with no catalog means, as [`Settings::language`] says.
fn chosen(saved: Option<&str>) -> Option<&'static i18n::Locale> {
    saved.and_then(i18n::match_tag).and_then(|i| i18n::available().get(i))
}

/// What the row's button says: the chosen language in itself, or the system
/// default's name.
fn current_label(saved: Option<&str>, follow: &Follow<'_>) -> String {
    match chosen(saved) {
        Some(locale) => locale.native_name.to_string(),
        None => follow.system.to_string(),
    }
}

/// Chooses a language: writes the setting, switches the language in force,
/// loads its fonts and repaints. `None` is the system's own.
fn choose(ctx: &egui::Context, settings: &mut Settings, tag: Option<&str>, follow: &Follow<'_>) {
    settings.language = tag.map(str::to_owned);
    (follow.init)(settings.language.as_deref());
    ctx.data_mut(|d| d.insert_temp(open_id(), false));
    (follow.fonts)(ctx, &[]);
    ctx.request_repaint();
}

/// The Language row on General, and its menu while it is open.
pub fn language_row(ui: &mut Ui, settings: &mut Settings, title: &str, follow: &Follow<'_>) {
    let label = current_label(settings.language.as_deref(), follow);
    let width = controls::button_width(ui.ctx(), ButtonKind::Outline, controls::ROW, &label, false);
    let mut anchor = None;
    let mut clicked = false;
    super::rows::control_row_tip(ui, title, "", "", false, width, |ui| {
        let response = controls::button(ui, ButtonKind::Outline, controls::ROW, &label, None);
        clicked = response.clicked();
        anchor = Some(response.rect);
    });
    let ctx = ui.ctx().clone();
    if clicked {
        set_open(&ctx, !is_open(&ctx), follow);
    }
    let Some(anchor) = anchor else { return };
    if !is_open(&ctx) {
        return;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        set_open(&ctx, false, follow);
        return;
    }
    let p = palette(&ctx);
    let selected = chosen(settings.language.as_deref()).map(|l| l.tag);
    let mut picked: Option<Option<&'static str>> = None;
    // Below the button when it fits, above it when the row is near the
    // window's foot (egui would otherwise slide the menu up over the button).
    let screen = ctx.content_rect();
    let room_below = screen.bottom() - anchor.bottom();
    let room_above = anchor.top() - screen.top();
    let upward = room_below < MENU_MAX_HEIGHT + 24.0 && room_above > room_below;
    let (pivot, at) = if upward {
        (egui::Align2::RIGHT_BOTTOM, anchor.right_top() - Vec2::new(0.0, 8.0))
    } else {
        (egui::Align2::RIGHT_TOP, anchor.right_bottom() + Vec2::new(0.0, 8.0))
    };
    let look = kit_menu::MENU.at_least(MENU_WIDTH);
    let shown = egui::Area::new(area_id())
        .order(egui::Order::Foreground)
        .pivot(pivot)
        .fixed_pos(at)
        .show(&ctx, |ui| {
            look.frame(&p)
                .show(ui, |ui| {
                    ui.set_width(look.content_width());
                    egui::ScrollArea::vertical().max_height(MENU_MAX_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                        if option_row(ui, None, follow.system, "", selected.is_none()) {
                            picked = Some(None);
                        }
                        for locale in i18n::available() {
                            let english = if locale.native_name == locale.english_name { "" } else { locale.english_name };
                            if option_row(ui, Some(locale.tag), locale.native_name, english, selected == Some(locale.tag)) {
                                picked = Some(Some(locale.tag));
                            }
                        }
                    });
                });
        });
    // A click anywhere else closes it, as the sign-in steps' add menu does.
    let outside = ctx.input(|i| {
        i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|at| !shown.response.rect.contains(at) && !anchor.contains(at))
    });
    match picked {
        Some(tag) => choose(&ctx, settings, tag, follow),
        None if outside => set_open(&ctx, false, follow),
        None => {}
    }
}

/// One option; whether it was clicked this frame. The kit's row, under this
/// option's own id, with the language's English name as its hint.
fn option_row(ui: &mut Ui, tag: Option<&str>, name: &str, english: &str, selected: bool) -> bool {
    let mut row =
        kit_menu::Item::new(name).selected(selected).id(option_id(tag)).min_width(kit_menu::MENU.at_least(MENU_WIDTH).content_width());
    if !english.is_empty() {
        row = row.hint(english);
    }
    kit_menu::item(ui, row).clicked()
}
