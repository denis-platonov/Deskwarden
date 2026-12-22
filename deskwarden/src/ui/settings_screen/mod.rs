//! The Settings screen, less what is on its pages: the list of pages on the
//! left, the open page's title and column on the right, and ([`rows`]) the rows
//! they are made of. Which pages there are, and what each holds, is each app's.

use eframe::egui::{self, CornerRadius, Margin, Pos2, Rect, Sense, Ui, UiBuilder, Vec2};

use crate::i18n::t;
use crate::kit::icon;
use crate::kit::tokens::{self, palette, Role};
use crate::theme;

pub mod chords;
pub mod language;
pub mod rows;
pub mod scan;

/// What was clicked in the list of pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavAnswer {
    Nothing,
    /// Another page: `page` is already it.
    Moved,
    /// The Back row: leave Settings.
    Back,
}

/// Draws the screen into `ui`'s rect: its ground, `pages` on the left with
/// `page` lit, and `page`'s title over whatever `body` draws. `answered` hears
/// the click before the page is drawn. `scroll_y` places the page, for a
/// screenshot.
pub fn draw<S>(
    ui: &mut Ui,
    state: &mut S,
    pages: &[Page],
    page: &mut Page,
    scroll_y: Option<f32>,
    answered: impl FnOnce(&mut S, NavAnswer),
    body: impl FnOnce(&mut Ui, &mut S, &mut Page),
) {
    let full = ui.max_rect();
    // The screen's own ground, from the palette, so the theme reaches it.
    ui.painter().rect_filled(full, CornerRadius::ZERO, palette(ui.ctx()).window_bg);
    let nav = Rect::from_min_max(full.min, Pos2::new(full.min.x + NAV_WIDTH, full.max.y));
    let content = Rect::from_min_max(Pos2::new(nav.max.x, full.min.y), full.max);
    let answer = draw_nav(ui, nav, pages, page);
    answered(state, answer);
    ui.scope_builder(UiBuilder::new().max_rect(content), |ui| draw_page(ui, state, page, scroll_y, body));
}

fn draw_nav(ui: &mut Ui, nav: Rect, pages: &[Page], page: &mut Page) -> NavAnswer {
    let p = palette(ui.ctx());
    ui.painter().rect_filled(nav, CornerRadius::ZERO, p.list_bg);
    ui.painter().rect_filled(
        Rect::from_min_max(Pos2::new(nav.max.x - 1.0, nav.min.y), nav.max),
        CornerRadius::ZERO,
        p.hairline,
    );
    let inner = Rect::from_min_max(Pos2::new(nav.min.x + 12.0, nav.min.y + 20.0), Pos2::new(nav.max.x - 12.0, nav.max.y));
    let mut answer = NavAnswer::Nothing;
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
        let back = nav_row(ui, icon::glyph::BACK, back_label(), false, 36.0);
        ui.add_space(8.0);
        egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 14 }).show(ui, |ui| {
            ui.label(tokens::job(HEADING, nav_heading(), p.ink));
        });
        egui::ScrollArea::vertical().id_salt("settings-nav").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            for &each in pages {
                if nav_row(ui, each.icon(), each.label(), *page == each, 42.0) && *page != each {
                    answer = NavAnswer::Moved;
                    *page = each;
                }
            }
        });
        if back {
            answer = NavAnswer::Back;
        }
    });
    answer
}

fn draw_page<S>(
    ui: &mut Ui,
    state: &mut S,
    page: &mut Page,
    scroll_y: Option<f32>,
    body: impl FnOnce(&mut Ui, &mut S, &mut Page),
) {
    let p = palette(ui.ctx());
    let mut scroll = egui::ScrollArea::vertical().id_salt(("settings-page", *page as u8)).auto_shrink([false, false]);
    if let Some(y) = scroll_y {
        scroll = scroll.vertical_scroll_offset(y);
    }
    scroll.show(ui, |ui| {
        let available = ui.available_width();
        let column = (available - 80.0).clamp(320.0, COLUMN_MAX);
        let side = ((available - column) / 2.0).max(24.0);
        ui.add_space(32.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(column);
                ui.spacing_mut().item_spacing.y = PAGE_GAP;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(tokens::job(PAGE_TITLE, page.label(), p.ink));
                    if let Some(sub) = page.subtitle() {
                        ui.label(tokens::job(tokens::Role { size: 16.0, face: theme::REGULAR, tracking_em: 0.0 }, &sub, p.text_faint));
                    }
                });
                body(ui, state, page);
                ui.add_space(48.0);
            });
        });
    });
}

pub const NAV_WIDTH: f32 = 232.0;

const COLUMN_MAX: f32 = 760.0;

const PAGE_GAP: f32 = 18.0;

const HEADING: Role = Role { size: 26.0, face: theme::EXTRABOLD, tracking_em: -0.02 };

const PAGE_TITLE: Role = Role { size: 30.0, face: theme::EXTRABOLD, tracking_em: -0.03 };

/// The nav's heading.
pub fn nav_heading() -> &'static str {
    t("settings.nav_heading")
}

/// The Back affordance at the top of the nav.
pub fn back_label() -> &'static str {
    t("settings.back_label")
}

/// The twelve pages, in nav order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Autofill,
    Apps,
    Security,
    Vault,
    Generator,
    Notifications,
    ImportExport,
    Devices,
    Shortcuts,
    Account,
    About,
}

/// One nav row: an 18 px stroke icon and a 15 px label; the selected row is
/// washed blue.
fn nav_row(ui: &mut Ui, glyph: &str, label: &str, selected: bool, height: f32) -> bool {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(tokens::R_NAV), p.blue_wash);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(tokens::R_NAV), p.hover);
    }
    let ink = if selected { p.blue_deep } else { p.text_nav };
    let glyph_rect = Rect::from_center_size(Pos2::new(rect.min.x + 12.0 + 9.0, rect.center().y), Vec2::splat(18.0));
    icon::stroke(ui.painter(), glyph_rect, glyph, 2.0, ink);
    let galley = ui.fonts_mut(|f| f.layout_job(tokens::job(tokens::NAV, label, ink)));
    ui.painter().galley(Pos2::new(rect.min.x + 12.0 + 18.0 + 12.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl Page {
    pub const ALL: [Page; 12] = [
        Page::General,
        Page::Autofill,
        Page::Apps,
        Page::Security,
        Page::Vault,
        Page::Generator,
        Page::Notifications,
        Page::ImportExport,
        Page::Devices,
        Page::Shortcuts,
        Page::Account,
        Page::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::General => t("settings.page_general"),
            Page::Autofill => t("settings.page_autofill"),
            Page::Apps => t("settings.page_apps"),
            Page::Security => t("settings.page_security"),
            Page::Vault => t("settings.page_vault"),
            Page::Generator => t("settings.page_generator"),
            Page::Notifications => t("settings.page_notifications"),
            Page::ImportExport => t("settings.page_import_export"),
            Page::Devices => t("settings.page_devices"),
            Page::Shortcuts => t("settings.page_shortcuts"),
            Page::Account => t("settings.page_account"),
            Page::About => t("settings.page_about"),
        }
    }

    /// The spec's subtitle, for the pages that have one.
    pub fn subtitle(self) -> Option<String> {
        Some(match self {
            Page::General => t("settings.subtitle_general").into(),
            Page::Autofill => t("settings.subtitle_autofill").into(),
            Page::Apps => t("settings.subtitle_apps").into(),
            Page::Security => t("settings.subtitle_security").into(),
            Page::Vault => t("settings.subtitle_vault").into(),
            Page::Generator => t("settings.subtitle_generator").into(),
            Page::Notifications => t("settings.subtitle_notifications").into(),
            Page::ImportExport => t("settings.subtitle_import_export").into(),
            Page::Devices => t("settings.subtitle_devices").into(),
            Page::Shortcuts => return None,
            Page::Account => return None,
            // The version is the first tile on the page; saying it here too
            // was the same line twice.
            Page::About => return None,
        })
    }

    /// The spec's nav icon (24x24 viewBox, stroke 2).
    fn icon(self) -> &'static str {
        match self {
            Page::General => icon::glyph::SETTINGS,
            Page::Autofill => "M15 4V2M15 16v-2M8 9h2M20 9h2M17.8 11.8 19 13M17.8 6.2 19 5M3 21l9-9M12.2 6.2 11 5",
            Page::Apps => icon::glyph::APPS,
            Page::Security => "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z",
            Page::Vault => icon::glyph::ARCHIVE,
            Page::Generator => icon::glyph::GEN,
            Page::Notifications => "M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9M10.3 21a1.94 1.94 0 0 0 3.4 0",
            Page::ImportExport => "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3",
            Page::Devices => "M4 5h16v11H4zM2 20h20",
            Page::Shortcuts => "M2 6h20v12H2zM6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10",
            Page::Account => icon::glyph::PERSON,
            Page::About => "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM12 16v-4M12 8h.01",
        }
    }
}
