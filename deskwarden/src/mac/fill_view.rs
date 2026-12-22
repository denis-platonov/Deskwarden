//! Choosing the login to type into another app: the ones that look like that
//! app's, or any by searching.

use deskwarden_core::app_candidates;
use deskwarden_core::fill_choice::{fill_choices, FillChoice};
use deskwarden_core::i18n::t;
use deskwarden_core::item_facts::ItemFacts;
use deskwarden_core::mac_apps::{is_kept_for, is_matched_by_name, with_mac_app};
use deskwarden_core::vault_bridge::{may_edit, VaultItem};
use deskwarden_ui::item_look::row_look;
use deskwarden_ui::kit::tokens::{self, palette, Role};
use deskwarden_ui::kit::{auth, card, controls, item_row, motion};
use deskwarden_ui::theme;
use eframe::egui::{self, vec2, Align, Id, Key, Layout, Margin, Modifiers, Rect, ScrollArea, Sense, Ui, UiBuilder};
use zeroize::Zeroizing;

use crate::fill::Target;
use crate::icons::SiteIcons;
use crate::items::ListEntry;
use crate::look;
use crate::pane::PaneMode;
use crate::panel;
use crate::vault_view::{self, OpenItem, VaultScreen};

const WIDTH: f32 = 560.0;
/// Rows on show before the list scrolls.
const ROWS: f32 = 5.0;
/// Kept clear over the title, for the close button, and under Cancel.
const ABOVE: f32 = 44.0;
const UNDER: f32 = 24.0;
/// What is under the list: one row of buttons, the switch and Cancel.
const BELOW: f32 = 146.0;

pub struct FillScreen {
    pub target: Target,
    /// macOS lets this app type into others.
    pub allowed: bool,
    pub trouble: Option<String>,
    /// What the panel has to be to hold what was last drawn.
    pub tall: Option<f32>,
    query: String,
    /// Which row the arrow keys are on.
    at: usize,
    /// The ids of the logins that look like this app's, best first, once the
    /// vault has been gone through.
    likely: Option<Vec<String>>,
    /// The login being kept for this app, or let go, until the server answers.
    pub keeping: Option<(String, bool)>,
    /// A chosen login that asks for the master password first.
    pub guard: Option<(OpenItem, FillChoice)>,
}

pub enum FillAsk {
    /// Back to the app, with nothing typed.
    Cancel,
    /// Show the user where macOS allows typing.
    Allow,
    /// Is this the master password? For the login with this id.
    Check(String, Zeroizing<String>),
    /// Write this login, which is now kept for the app or no longer is.
    Keep(Box<VaultItem>),
    /// Type this out of the login with this id.
    Type(String, FillChoice),
}

impl FillScreen {
    pub fn over(target: Target, allowed: bool) -> Self {
        Self { target, allowed, trouble: None, tall: None, query: String::new(), at: 0, likely: None, keeping: None, guard: None }
    }

    /// Whether `id` is the login whose password question is being answered.
    pub fn waits_for(&self, id: &str) -> bool {
        self.guard.as_ref().is_some_and(|(open, _)| open.checking && open.id == id)
    }

    /// The rows, and whether they are the ones that look right.
    fn rows<'v>(&mut self, v: &'v VaultScreen) -> (Vec<(&'v ListEntry, &'v VaultItem)>, bool) {
        let all = v.logins(&self.query);
        if !self.query.trim().is_empty() {
            return (all, false);
        }
        let target = &self.target;
        let likely = self.likely.get_or_insert_with(|| {
            let facts: Vec<ItemFacts> = all.iter().map(|(_, item)| ItemFacts::of(item)).collect();
            let found = app_candidates::candidates(&target.app, target.browser, &target.title, &facts, target.page.as_ref());
            // The user's own word first, then what they said on Windows, then
            // the guesses.
            let kept = |item: &VaultItem| target.keeps().is_some_and(|app| is_kept_for(item, &app.bundle));
            let matched = |item: &VaultItem| !target.browser && is_matched_by_name(item, &target.app);
            let mut ids: Vec<String> = all.iter().filter(|(_, item)| kept(item)).map(|(_, item)| item.id.clone()).collect();
            let known = all.iter().filter(|(_, item)| matched(item)).map(|(_, item)| item.id.clone());
            for id in known.chain(found.into_iter().map(|found| found.id)) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            ids
        });
        let found: Vec<_> = likely.iter().filter_map(|id| all.iter().find(|(entry, _)| entry.id == *id).copied()).collect();
        if found.is_empty() {
            (all, false)
        } else {
            (found, true)
        }
    }

    /// Types `choice`, or asks for the master password first where the login
    /// wants it.
    fn choose(&mut self, item: &VaultItem, choice: FillChoice) -> Option<FillAsk> {
        let open = OpenItem::new(item);
        if open.guarded {
            self.guard = Some((open, choice));
            return None;
        }
        Some(FillAsk::Type(item.id.clone(), choice))
    }
}

pub fn draw(ui: &mut Ui, screen: &mut FillScreen, v: &VaultScreen, icons: &mut SiteIcons, server: &str) -> Option<FillAsk> {
    let p = palette(ui.ctx());
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, p.window_bg);
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        // Out of the password question first.
        return match screen.guard.take() {
            Some(_) => None,
            None => Some(FillAsk::Cancel),
        };
    }
    // The top edge moves it. A double click there does not make it large.
    let strip = Rect::from_min_size(full.min, vec2(full.width(), look::TITLE_BAR));
    if ui.interact(strip, ui.id().with("panel-bar"), Sense::drag()).drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    let width = WIDTH.min(full.width() - 48.0);
    // Lower down only in a window that could not be made the panel.
    let top = full.top() + if full.height() > panel::SIZE.y { full.height() * 0.12 } else { ABOVE };
    // Laid out as in a panel of the full size: this one may still be as small
    // as what was in it before.
    let bottom = full.bottom().max(full.top() + panel::SIZE.y) - UNDER;
    let area = Rect::from_min_max(egui::pos2(full.center().x - width / 2.0, top), egui::pos2(full.center().x + width / 2.0, bottom));
    let mut asked = None;
    let drawn = ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::top_down(Align::Min)), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let title = format!("Fill in {}", screen.target.place());
        let mut job = tokens::job(Role { size: 24.0, face: theme::BOLD, tracking_em: 0.0 }, &title, p.ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.label(job);
        ui.add_space(6.0);
        if let Some(trouble) = &screen.trouble {
            auth::field_error(ui, trouble);
            ui.add_space(6.0);
        }
        asked = if !screen.allowed {
            not_allowed(ui)
        } else if let Some((open, choice)) = &mut screen.guard {
            ui.add_space(12.0);
            if ui.memory(|m| m.focused().is_none()) {
                ui.memory_mut(|m| m.request_focus(vault_view::guard_id(open)));
            }
            vault_view::guard(ui, open, "Fill it in").map(|password| {
                log::debug!("checking the password before typing {}", choice.label());
                FillAsk::Check(open.id.clone(), password)
            })
        } else {
            choose(ui, screen, v, icons, server)
        };
        ui.add_space(14.0);
        ui.vertical_centered(|ui| {
            if controls::link(ui, t("totp.cancel"), 14.0).clicked() {
                asked = Some(FillAsk::Cancel);
            }
        });
    });
    screen.tall = Some(ABOVE + drawn.response.rect.height() + UNDER);
    asked
}

fn not_allowed(ui: &mut Ui) -> Option<FillAsk> {
    let p = palette(ui.ctx());
    ui.add_space(12.0);
    card::card(ui, tokens::R_CARD, Margin::same(20), |ui| {
        ui.label(tokens::job(tokens::ROW_TITLE, "macOS has to allow this once", p.ink));
        ui.add_space(6.0);
        let words = "Deskwarden types a login for you, as a keyboard would. Switch Deskwarden on in System Settings > \
                     Privacy & Security > Accessibility, then come back here.";
        ui.label(tokens::job(tokens::SUBTITLE, words, p.text_muted));
        ui.add_space(14.0);
        controls::button(ui, controls::ButtonKind::Primary, controls::LARGE, "Allow in System Settings", None)
            .clicked()
            .then_some(FillAsk::Allow)
    })
}

fn choose(ui: &mut Ui, screen: &mut FillScreen, v: &VaultScreen, icons: &mut SiteIcons, server: &str) -> Option<FillAsk> {
    let p = palette(ui.ctx());
    let id = Id::new("mac-fill-search");
    let before = screen.query.clone();
    ui.add_space(10.0);
    let width = ui.available_width();
    auth::field_text(ui, id, &mut screen.query, "Search your logins", width, false, None);
    ui.memory_mut(|m| m.request_focus(id));
    if screen.query != before {
        screen.at = 0;
    }
    let (rows, likely) = screen.rows(v);
    let over = match (likely, screen.query.trim().is_empty(), rows.is_empty()) {
        (_, _, true) => t("list.nothing_matches").to_string(),
        (true, ..) => format!("Looks like {}", screen.target.place()),
        (false, true, _) => format!("None looks like {}. All your logins:", screen.target.place()),
        (false, false, _) => t("list.results").to_string(),
    };
    ui.add_space(16.0);
    ui.label(tokens::job(tokens::SUBTITLE, &over, p.text_faint));
    ui.add_space(8.0);
    let last = rows.len().checked_sub(1)?;

    let step = |ui: &Ui, key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let was = screen.at.min(last);
    screen.at = was;
    if step(ui, Key::ArrowDown) {
        screen.at = (was + 1).min(last);
    }
    if step(ui, Key::ArrowUp) {
        screen.at = was.saturating_sub(1);
    }
    let moved = screen.at != was;
    let tall = item_row::ROW_TILE_HEIGHT + 4.0;
    // Whole rows, and room below for the buttons, the switch and Cancel.
    let below = if fill_choices(rows[screen.at].1).len() > 4 { BELOW + controls::ROW.height + 8.0 } else { BELOW };
    let shown = ((ui.available_height() - below) / tall).floor().clamp(2.0, ROWS);
    ui.spacing_mut().item_spacing.y = 4.0;
    ScrollArea::vertical().max_height(tall * shown).auto_shrink([false, true]).show(ui, |ui| {
        for (i, (entry, item)) in rows.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), item_row::ROW_TILE_HEIGHT), Sense::click());
            let on = i == screen.at;
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &entry.name));
            if on && moved {
                response.scroll_to_me(None);
            }
            if ui.is_rect_visible(rect) {
                let picture = icons.of(item, server);
                let look = row_look(item, picture.as_ref());
                let row = item_row::Row { look: &look, title: &entry.name, subtitle: &entry.subtitle, tags: &entry.tags };
                item_row::paint(ui, rect, &row, on, motion::Pose::REST, response.hovered());
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                screen.at = i;
            }
        }
    });
    ui.spacing_mut().item_spacing.y = 0.0;

    let (_, item) = rows[screen.at];
    let choices = fill_choices(item);
    let mut chosen = ui.input(|i| i.key_pressed(Key::Enter)).then(|| choices.first().cloned()).flatten();
    ui.add_space(14.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (i, choice) in choices.iter().enumerate() {
            let kind = if i == 0 { controls::ButtonKind::Primary } else { controls::ButtonKind::Outline };
            if controls::button(ui, kind, controls::ROW, &choice.label(), None).clicked() {
                chosen = Some(choice.clone());
            }
        }
    });
    let kept = keep(ui, screen, v, item);
    match chosen {
        Some(choice) => screen.choose(item, choice),
        None => kept,
    }
}

/// The switch that has this login offered first in this app from now on. Not
/// there for one this account may only read, nor for one whose edit form is
/// open: that form would put back what it was opened with.
fn keep(ui: &mut Ui, screen: &mut FillScreen, v: &VaultScreen, item: &VaultItem) -> Option<FillAsk> {
    let app = screen.target.keeps()?;
    let being_edited = v.open.as_ref().is_some_and(|open| open.id == item.id && matches!(open.mode, PaneMode::Edit(_)));
    if being_edited || !may_edit(item) {
        return None;
    }
    let asked = screen.keeping.as_ref().filter(|(id, _)| *id == item.id).map(|(_, keep)| *keep);
    let mut on = asked.unwrap_or_else(|| is_kept_for(item, &app.bundle));
    let words = format!("Offer this login first in {}", app.name);
    ui.add_space(16.0);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.add_enabled_ui(screen.keeping.is_none(), |ui| {
            let switch = controls::switch(ui, &mut on);
            switch.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &words));
            changed = switch.changed();
        });
        let mut job = tokens::job(tokens::SUBTITLE, &words, palette(ui.ctx()).text_muted);
        job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width());
        ui.label(job);
    });
    changed.then(|| {
        screen.trouble = None;
        screen.keeping = Some((item.id.clone(), on));
        FillAsk::Keep(Box::new(with_mac_app(item, &app, on)))
    })
}
