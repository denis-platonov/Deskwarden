//! The vault: the navy rail, the top bar, the list and the open item, drawn
//! with the kit's own pieces at the design's sizes.

use std::time::{SystemTime, UNIX_EPOCH};

use deskwarden_core::i18n::{t, tf};
use deskwarden_core::totp;
use deskwarden_core::vault_bridge::{reprompt_protected, ItemKind, VaultItem};
use deskwarden_core::vault_cache::VaultSnapshot;
use deskwarden_ui::item_look::row_look;
use deskwarden_ui::kit::icon::{self, glyph};
use deskwarden_ui::kit::tokens::{self, palette, Role, SidebarPalette, SidebarStyle};
use deskwarden_ui::kit::{auth, avatar, card, code, controls, field, item_row, motion, nav, select, tips, toast};
use deskwarden_ui::theme;
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use zeroize::{Zeroize, Zeroizing};

use crate::icons::SiteIcons;
use crate::items::{self, Group, ItemRow, ListEntry, ListFilter, RowValue};
use crate::look;

const RAIL_WIDTH: f32 = 252.0;
const TOP_BAR: f32 = 72.0;
const LIST_WIDTH: f32 = 380.0;
const SEARCH: Vec2 = vec2(460.0, 46.0);
/// Room for the window's own buttons above the rail's wordmark.
const ABOVE_WORDMARK: f32 = 20.0;
const LIST_PAD: f32 = 14.0;
const LIST_GAP: f32 = 4.0;
/// Around the open item.
const PANE_PAD: i8 = 24;

/// How the last talk with the server went, for the pill in the top bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sync {
    Done,
    Busy,
    Failed,
}

pub struct VaultScreen {
    pub vault: VaultSnapshot,
    entries: Vec<ListEntry>,
    filter: ListFilter,
    query: String,
    pub open: Option<OpenItem>,
    pub sync: Sync,
    /// What went wrong with the last sync, over the list.
    pub trouble: Option<String>,
}

/// The item in the right-hand pane.
pub struct OpenItem {
    pub id: String,
    rows: Vec<ItemRow>,
    /// Which rows show their secret.
    pub shown: Vec<bool>,
    /// It asks for the master password again, and has not had it yet.
    pub guarded: bool,
    pub password: String,
    reveal: bool,
    pub checking: bool,
    pub trouble: Option<String>,
}

impl Drop for OpenItem {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// What was asked of the window this frame.
pub enum VaultAsk {
    Lock,
    Refresh,
    /// The label, and the value to copy.
    Copy(String, Zeroizing<String>),
    /// Is this the master password? For the open item.
    Check(String, Zeroizing<String>),
}

impl OpenItem {
    pub fn new(item: &VaultItem) -> Self {
        let rows = items::rows(item);
        Self {
            id: item.id.clone(),
            shown: vec![false; rows.len()],
            rows,
            guarded: reprompt_protected(item),
            password: String::new(),
            reveal: false,
            checking: false,
            trouble: None,
        }
    }
}

impl VaultScreen {
    pub fn new(vault: VaultSnapshot) -> Self {
        Self {
            entries: items::entries(&vault),
            vault,
            filter: ListFilter::All,
            query: String::new(),
            open: None,
            sync: Sync::Done,
            trouble: None,
        }
    }

    /// A newer copy of the vault. The open item stays open if it is still
    /// there, and only stays revealed if nothing about it changed.
    pub fn replace(&mut self, vault: VaultSnapshot) {
        let before = self.open.as_ref().and_then(|o| find(&self.vault, &o.id)).map(as_json);
        self.entries = items::entries(&vault);
        self.vault = vault;
        if let Some(open) = &self.open {
            let now = find(&self.vault, &open.id);
            if now.map(as_json) != before {
                self.open = now.map(OpenItem::new);
            }
        }
        if let ListFilter::Folder(id) = &self.filter {
            if !self.vault.folders.iter().any(|f| f.id == *id) {
                self.filter = ListFilter::All;
            }
        }
    }

    fn title(&self) -> String {
        if !self.query.trim().is_empty() {
            return t("list.results").to_string();
        }
        match &self.filter {
            ListFilter::Folder(id) => {
                self.vault.folders.iter().find(|f| f.id == *id).map(|f| f.name.clone()).unwrap_or_default()
            }
            other => RAIL.iter().find(|(_, _, f)| f == other).map(|(key, ..)| t(key).to_string()).unwrap_or_default(),
        }
    }
}

fn find<'a>(vault: &'a VaultSnapshot, id: &str) -> Option<&'a VaultItem> {
    vault.items.iter().find(|i| i.id == id)
}

/// An item as it was read, to tell whether a newer copy differs.
fn as_json(item: &VaultItem) -> Zeroizing<String> {
    Zeroizing::new(serde_json::to_string(item).unwrap_or_default())
}

/// The rail's fixed rows: the catalog key, the glyph and what it narrows to.
const RAIL: [(&str, &str, ListFilter); 7] = [
    ("sidebar.all_items", glyph::ALL, ListFilter::All),
    ("sidebar.favorites", glyph::FAV, ListFilter::Favorites),
    ("sidebar.logins", glyph::LOGIN, ListFilter::Kind(ItemKind::Login)),
    ("sidebar.cards", glyph::CARD, ListFilter::Kind(ItemKind::Card)),
    ("sidebar.identities", glyph::IDENTITY, ListFilter::Kind(ItemKind::Identity)),
    ("sidebar.secure_notes", glyph::NOTE, ListFilter::Kind(ItemKind::SecureNote)),
    ("sidebar.ssh_keys", glyph::SSH, ListFilter::Kind(ItemKind::SshKey)),
];

fn search_id() -> Id {
    Id::new("mac-search")
}

/// Draws the vault. `email` and `server` are whose it is.
pub fn draw(ui: &mut Ui, v: &mut VaultScreen, icons: &mut SiteIcons, email: &str, server: &str) -> Option<VaultAsk> {
    let full = ui.max_rect();
    let p = palette(ui.ctx());
    let mut ask = None;
    let command = |ui: &Ui, key| ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, key));
    if command(ui, Key::L) {
        ask = Some(VaultAsk::Lock);
    }
    if command(ui, Key::R) && v.sync != Sync::Busy {
        ask = Some(VaultAsk::Refresh);
    }
    if command(ui, Key::K) || command(ui, Key::F) {
        ui.memory_mut(|m| m.request_focus(search_id()));
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        if v.query.is_empty() {
            v.open = None;
        }
        v.query.clear();
    }

    let rail = Rect::from_min_size(full.min, vec2(RAIL_WIDTH, full.height()));
    let right = Rect::from_min_max(pos2(rail.right(), full.top()), full.max);
    let bar = Rect::from_min_size(right.min, vec2(right.width(), TOP_BAR));
    let list = Rect::from_min_max(pos2(right.left(), bar.bottom()), pos2(right.left() + LIST_WIDTH, full.bottom()));
    let pane = Rect::from_min_max(list.right_top(), full.max);
    ui.painter().rect_filled(rail, CornerRadius::ZERO, SidebarPalette::of(SidebarStyle::Navy).bg);
    ui.painter().rect_filled(bar, CornerRadius::ZERO, p.card);
    ui.painter().rect_filled(list, CornerRadius::ZERO, p.list_bg);
    ui.painter().rect_filled(pane, CornerRadius::ZERO, p.window_bg);
    ui.painter().hline(right.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.hairline));
    ui.painter().vline(list.right() - 0.5, list.y_range(), Stroke::new(1.0, p.hairline));
    look::title_bar(ui, full);

    let mut part = |rect: Rect, add: &mut dyn FnMut(&mut Ui)| {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(&mut child);
    };
    part(rail, &mut |ui| {
        if draw_rail(ui, v) {
            ask = Some(VaultAsk::Lock);
        }
    });
    part(bar, &mut |ui| {
        if draw_bar(ui, v, email) {
            ask = Some(VaultAsk::Refresh);
        }
    });
    part(list, &mut |ui| draw_list(ui, v, icons, server));
    part(pane, &mut |ui| {
        if let Some(asked) = draw_pane(ui, v, icons, server) {
            ask = Some(asked);
        }
    });
    toast::paint(ui.ctx());
    ask
}

/// The rail. True when Lock was pressed.
fn draw_rail(ui: &mut Ui, v: &mut VaultScreen) -> bool {
    let mut lock = false;
    nav::panel_frame(SidebarStyle::Navy).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = nav::ROW_GAP;
        let width = (ui.available_width() - f32::from(nav::PANEL_PAD_X)).max(0.0);
        let colours = nav::palette(ui);
        ui.add_space(ABOVE_WORDMARK);
        nav::logo(ui, &colours, width);
        let room = (ui.available_height() - nav::ROW_HEIGHT - 8.0).max(0.0);
        ScrollArea::vertical().auto_shrink(false).max_height(room).show(ui, |ui| {
            nav::section_label(ui, &t("sidebar.section_vault").to_uppercase(), true);
            for (key, mark, filter) in &RAIL {
                let count = v.entries.iter().filter(|e| filter.takes(e)).count().to_string();
                let on = v.filter == *filter;
                if nav::row(ui, mark, t(key), Some(&count), on, width, 0.0, nav::ROW_HEIGHT).clicked() {
                    v.filter = filter.clone();
                }
            }
            let mut folders: Vec<_> = v.vault.folders.iter().filter(|f| !f.id.is_empty()).collect();
            if folders.is_empty() {
                return;
            }
            folders.sort_by_cached_key(|f| f.name.to_lowercase());
            nav::section_label(ui, &t("sidebar.section_folders").to_uppercase(), false);
            for folder in folders {
                let filter = ListFilter::Folder(folder.id.clone());
                let count = v.entries.iter().filter(|e| filter.takes(e)).count().to_string();
                let on = v.filter == filter;
                let row = nav::row(ui, glyph::FOLDER, &folder.name, Some(&count), on, width, 0.0, nav::FOLDER_ROW_HEIGHT);
                if row.clicked() {
                    v.filter = filter;
                }
            }
        });
        let row = nav::row(ui, glyph::LOCK, t("sidebar.lock"), None, false, width, 0.0, nav::ROW_HEIGHT);
        tips::hint(ui, &row, t("sidebar.lock"), &["Mod", "L"]);
        lock = row.clicked();
    });
    lock
}

/// The top bar. True when a sync was asked for.
fn draw_bar(ui: &mut Ui, v: &mut VaultScreen, email: &str) -> bool {
    let p = palette(ui.ctx());
    let bar = ui.max_rect();
    let middle = bar.center().y;

    let disc = Rect::from_center_size(pos2(bar.right() - 28.0 - 19.0, middle), Vec2::splat(38.0));
    ui.painter().circle_filled(disc.center(), 19.0, p.ink);
    let role = Role { size: 14.0, face: theme::BOLD, tracking_em: 0.0 };
    let letters = ui.painter().layout_job(tokens::job(role, &theme::initials(email), p.card));
    ui.painter().galley(disc.center() - letters.size() / 2.0, letters, p.card);
    ui.interact(disc, Id::new("mac-account"), Sense::hover()).on_hover_text(email);

    let (words, bg, ink, dot) = match v.sync {
        Sync::Done => (t("topbar.pill_synced"), p.done_wash, p.done_ink, p.done_mark),
        Sync::Busy => ("Syncing\u{2026}", p.field_bg, p.text_muted, p.text_ghost),
        Sync::Failed => (t("topbar.pill_offline"), p.caution_wash, p.caution_mark, p.caution_dot),
    };
    let label = ui.painter().layout_job(tokens::job(tokens::PILL, words, ink));
    let size = vec2(12.0 + 7.0 + 8.0 + label.size().x + 12.0, 34.0);
    let pill = Rect::from_min_size(pos2(disc.left() - 16.0 - size.x, middle - size.y / 2.0), size);
    let pressed = ui.interact(pill, Id::new("mac-sync"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().rect_filled(pill, CornerRadius::same(255), if pressed.hovered() { bg.gamma_multiply(0.97) } else { bg });
    ui.painter().circle_filled(pos2(pill.left() + 12.0 + 3.5, middle), 3.5, dot);
    ui.painter().galley(pos2(pill.left() + 27.0, middle - label.size().y / 2.0), label, ink);
    tips::hint(ui, &pressed, t("topbar.sync_now"), &["Mod", "R"]);

    let left = bar.left() + 28.0;
    let width = SEARCH.x.min(pill.left() - 16.0 - left).max(120.0);
    let rect = Rect::from_min_size(pos2(left, middle - SEARCH.y / 2.0), vec2(width, SEARCH.y));
    search_field(ui, rect, &mut v.query);
    pressed.clicked() && v.sync != Sync::Busy
}

/// The design's search field: the magnifier, the words, and the chip that
/// names its key while empty and clears it once something is typed.
fn search_field(ui: &mut Ui, rect: Rect, value: &mut String) {
    let p = palette(ui.ctx());
    let focused = ui.memory(|m| m.has_focus(search_id()));
    let edge = if focused { p.blue } else { Color32::TRANSPARENT };
    ui.painter().rect(rect, CornerRadius::same(14), p.field_bg, Stroke::new(1.0, edge), StrokeKind::Inside);
    let glass = Rect::from_min_size(pos2(rect.left() + 16.0, rect.center().y - 9.0), Vec2::splat(18.0));
    icon::stroke(ui.painter(), glass, glyph::SEARCH, 2.2, p.text_label);

    let chip_role = Role { size: 12.0, face: theme::REGULAR, tracking_em: 0.0 };
    let words = if value.is_empty() { format!("{} K", tips::key_label("Mod")) } else { "Esc".to_string() };
    let words = ui.painter().layout_job(tokens::job(chip_role, &words, p.text_ghost));
    let size = words.size() + vec2(12.0, 4.0);
    let chip = Rect::from_min_size(pos2(rect.right() - 16.0 - size.x, rect.center().y - size.y / 2.0), size);
    let pressed = ui.interact(chip, search_id().with("chip"), Sense::click());
    ui.painter().rect_stroke(chip, CornerRadius::same(6), Stroke::new(1.0, p.kbd_border), StrokeKind::Inside);
    ui.painter().galley(chip.min + vec2(6.0, 2.0), words, p.text_ghost);
    if pressed.clicked() {
        value.clear();
        ui.memory_mut(|m| m.request_focus(search_id()));
    }

    let font = tokens::font_id(tokens::BODY);
    let inner = Rect::from_min_max(pos2(glass.right() + 10.0, rect.top()), pos2(chip.left() - 10.0, rect.bottom()));
    ui.put(
        inner,
        egui::TextEdit::singleline(value)
            .id(search_id())
            .hint_text(egui::RichText::new(t("topbar.search_placeholder")).font(font.clone()).color(p.text_label))
            .font(font)
            .frame(Frame::NONE)
            .vertical_align(Align::Center)
            .desired_width(inner.width()),
    );
}

fn draw_list(ui: &mut Ui, v: &mut VaultScreen, icons: &mut SiteIcons, server: &str) {
    let p = palette(ui.ctx());
    ui.spacing_mut().item_spacing.y = 0.0;
    let title = v.title();
    let found = items::matching(&v.entries, &v.filter, &v.query);
    Frame::new().inner_margin(Margin { left: 24, right: 24, top: 24, bottom: 14 }).show(ui, |ui| {
        let count_role = Role { size: 14.0, face: theme::REGULAR, tracking_em: 0.0 };
        let count = ui.painter().layout_job(tokens::job(count_role, &found.len().to_string(), p.text_label));
        let mut job = tokens::job(tokens::LIST_HEADER, &title, p.ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width() - count.size().x - 10.0);
        let words = ui.painter().layout_job(job);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), words.size().y), Sense::hover());
        let base = rect.top() + tokens::baseline(&words);
        let after = rect.left() + words.size().x + 10.0;
        ui.painter().galley(rect.min, words, p.ink);
        ui.painter().galley(pos2(after, base - tokens::baseline(&count)), count, p.text_label);
        if let Some(trouble) = &v.trouble {
            ui.add_space(10.0);
            auth::field_error(ui, trouble);
        }
    });
    if found.is_empty() {
        let (head, under) = if v.query.trim().is_empty() {
            (t("list.nothing_yet"), "")
        } else {
            (t("list.nothing_matches"), t("list.nothing_matches_detail"))
        };
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.label(tokens::job(Role { size: 17.0, face: theme::BOLD, tracking_em: 0.0 }, head, p.ink));
            ui.add_space(4.0);
            ui.label(tokens::job(tokens::SUBTITLE, under, p.text_faint));
        });
        return;
    }
    ui.spacing_mut().item_spacing.y = LIST_GAP;
    let mut picked = None;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, item_row::ROW_TILE_HEIGHT, found.len(), |ui, range| {
        for entry in &found[range] {
            let item = &v.vault.items[entry.index];
            let on = v.open.as_ref().is_some_and(|o| o.id == entry.id);
            let picture = icons.of(item, server);
            let (band, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), item_row::ROW_TILE_HEIGHT), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &entry.name)
            });
            let row = item_row::Row {
                look: &row_look(item, picture.as_ref()),
                title: &entry.name,
                subtitle: &entry.subtitle,
                tags: &entry.tags,
            };
            let rect = band.shrink2(vec2(LIST_PAD, 0.0));
            item_row::paint(ui, rect, &row, on, motion::Pose::REST, response.hovered());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                picked = Some(entry.index);
            }
        }
    });
    if let Some(index) = picked {
        select::clear_selection(ui.ctx());
        v.open = Some(OpenItem::new(&v.vault.items[index]));
    }
}

fn draw_pane(ui: &mut Ui, v: &mut VaultScreen, icons: &mut SiteIcons, server: &str) -> Option<VaultAsk> {
    let p = palette(ui.ctx());
    let Some(open) = v.open.as_mut() else {
        ui.centered_and_justified(|ui| ui.label(theme::regular("Pick an item to see it", 15.0).color(p.text_label)));
        return None;
    };
    let item = v.vault.items.iter().find(|i| i.id == open.id)?;
    let folder = item.folder_id.as_ref().and_then(|id| v.vault.folders.iter().find(|f| f.id == *id));
    let picture = icons.of(item, server);
    let mut ask = None;
    let mut close = false;
    ScrollArea::vertical().id_salt(("pane", &open.id)).auto_shrink(false).show(ui, |ui| {
        Frame::new().inner_margin(Margin::same(PANE_PAD)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            close = header(ui, item, folder.map(|f| f.name.as_str()), picture.as_ref());
            ui.add_space(20.0);
            if open.guarded {
                if let Some(password) = guard(ui, open) {
                    ask = Some(VaultAsk::Check(open.id.clone(), password));
                }
                ui.add_space(20.0);
            }
            if let Some((label, value)) = rows(ui, open) {
                ask = Some(VaultAsk::Copy(label, value));
            }
        });
    });
    if close {
        v.open = None;
    }
    ask
}

/// The tile, the name, and the kind with its folder. True when closed.
fn header(ui: &mut Ui, item: &VaultItem, folder: Option<&str>, picture: Option<&egui::TextureHandle>) -> bool {
    let p = palette(ui.ctx());
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let tile = Rect::from_min_size(row.min, Vec2::splat(72.0));
    avatar::paint(ui.painter(), tile, &row_look(item, picture), 20);

    let shut = Rect::from_min_size(pos2(row.right() - 42.0, row.top()), Vec2::splat(42.0));
    let close = ui.interact(shut, Id::new("mac-close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if close.hovered() {
        ui.painter().rect_filled(shut, CornerRadius::same(12), p.hover);
    }
    icon::stroke(ui.painter(), Rect::from_center_size(shut.center(), Vec2::splat(20.0)), glyph::CLOSE, 2.2, p.text_icon);
    tips::hint(ui, &close, t("detail.close"), &["Esc"]);

    let left = tile.right() + 20.0;
    let mut job = tokens::job(tokens::PAGE_TITLE, &item.name, p.ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((shut.left() - 20.0 - left).max(1.0));
    let title = ui.painter().layout_job(job);
    let kind = ui.painter().layout_job(tokens::job(tokens::BODY, &ItemKind::of(item).label(), p.text_faint));
    let chip_h = tokens::font_height(ui.ctx(), tokens::LABEL) + 6.0;
    let line_h = kind.size().y.max(chip_h);
    let top = row.center().y - (title.size().y + 8.0 + line_h) / 2.0;
    let middle = top + title.size().y + 8.0 + line_h / 2.0;
    ui.painter().galley(pos2(left, top), title, p.ink);
    let mut x = left + kind.size().x + 8.0;
    ui.painter().galley(pos2(left, middle - kind.size().y / 2.0), kind, p.text_faint);
    if let Some(folder) = folder {
        let mut job = tokens::job(tokens::LABEL, folder, p.tag_neutral_ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width((shut.right() - x - 35.0).max(1.0));
        let name = ui.painter().layout_job(job);
        let chip = Rect::from_min_size(pos2(x, middle - chip_h / 2.0), vec2(26.0 + name.size().x + 9.0, chip_h));
        ui.painter().rect_filled(chip, CornerRadius::same(7), p.tag_neutral_bg);
        let mark = Rect::from_min_size(pos2(chip.left() + 7.0, middle - 6.5), Vec2::splat(13.0));
        icon::stroke(ui.painter(), mark, glyph::FOLDER, 2.0, p.tag_neutral_ink);
        ui.painter().galley(pos2(mark.right() + 6.0, middle - name.size().y / 2.0), name, p.tag_neutral_ink);
        x = chip.right() + 8.0;
    }
    for tag in items::tags(item) {
        let size = card::tag_size(ui.ctx(), tag, card::TagSize::Detail);
        card::paint_tag(ui.painter(), pos2(x, middle - size.y / 2.0), tag, card::TagSize::Detail);
        x += size.x + 8.0;
    }
    close.clicked()
}

/// The card that asks for the master password again. What was typed, when it
/// was submitted.
fn guard(ui: &mut Ui, open: &mut OpenItem) -> Option<Zeroizing<String>> {
    let p = palette(ui.ctx());
    let mut go = false;
    card::card(ui, tokens::R_CARD, Margin::same(20), |ui| {
        ui.label(tokens::job(tokens::ROW_TITLE, "This item asks for your vault password again", p.ink));
        ui.add_space(12.0);
        let id = Id::new(("mac-guard", &open.id));
        let width = ui.available_width();
        ui.add_enabled_ui(!open.checking, |ui| {
            let wrong = open.trouble.is_some();
            let words = t("auth.password_placeholder");
            auth::field_secret(ui, id, &mut open.password, &mut open.reveal, words, width, wrong);
        });
        if let Some(trouble) = &open.trouble {
            ui.add_space(7.0);
            auth::field_error(ui, trouble);
        }
        ui.add_space(12.0);
        let label = if open.checking { t("login.checking") } else { "Show this item" };
        let button = controls::button(ui, controls::ButtonKind::Primary, controls::LARGE, label, None);
        let entered = ui.memory(|m| m.has_focus(id) || m.had_focus_last_frame(id)) && ui.input(|i| i.key_pressed(Key::Enter));
        go = (button.clicked() || entered) && !open.checking && !open.password.is_empty();
    });
    go.then(|| {
        open.checking = true;
        open.trouble = None;
        Zeroizing::new(std::mem::take(&mut open.password))
    })
}

/// The item's values, a card for each group. What was asked to be copied.
fn rows(ui: &mut Ui, open: &mut OpenItem) -> Option<(String, Zeroizing<String>)> {
    let mut copied = None;
    let guarded = open.guarded;
    let visible: Vec<usize> = (0..open.rows.len())
        .filter(|i| !(guarded && matches!(open.rows[*i].value, RowValue::Secret(_) | RowValue::Code(_))))
        .collect();
    let mut at = 0;
    while at < visible.len() {
        let group = open.rows[visible[at]].group;
        let end = visible[at..].iter().position(|i| open.rows[*i].group != group).map_or(visible.len(), |n| at + n);
        field::card(ui, |ui| {
            if let Some(heading) = heading(group) {
                band(ui, heading);
            }
            for (n, &i) in visible[at..end].iter().enumerate() {
                if n > 0 {
                    card::row_rule(ui);
                }
                if let Some(value) = one_row(ui, &open.rows[i], &mut open.shown[i]) {
                    copied = Some((open.rows[i].label.clone(), value));
                }
            }
        });
        ui.add_space(20.0);
        at = end;
    }
    if visible.is_empty() && !guarded {
        let p = palette(ui.ctx());
        ui.label(theme::regular("Nothing is saved in this item", 15.0).color(p.text_label));
    }
    copied
}

fn heading(group: Group) -> Option<String> {
    Some(match group {
        Group::Main => return None,
        Group::Code => t("detail.totp_heading").to_string(),
        Group::Sites => t("detail.fills_in").to_uppercase(),
        Group::Custom => t("detail.custom_fields_heading").to_string(),
        Group::Notes => t("detail.notes_heading").to_string(),
    })
}

fn band(ui: &mut Ui, heading: String) {
    let p = palette(ui.ctx());
    let words = ui.painter().layout_job(tokens::job(tokens::SECTION, &heading, p.text_muted));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 35.0), Sense::hover());
    ui.painter().galley(pos2(rect.left() + 16.0, rect.center().y - words.size().y / 2.0), words, p.text_muted);
    card::hairline(ui);
}

/// One value, and what its copy button copies if it was pressed.
fn one_row(ui: &mut Ui, row: &ItemRow, shown: &mut bool) -> Option<Zeroizing<String>> {
    match &row.value {
        RowValue::Plain(value) if row.group == Group::Notes => note(ui, value).then(|| Zeroizing::new(value.clone())),
        RowValue::Plain(value) => {
            field::single(ui, &row.label, value, 0.0, None).copy.then(|| Zeroizing::new(value.clone()))
        }
        RowValue::Secret(value) => {
            let dots = theme::masked_readout();
            let words = if *shown { value.as_str() } else { dots.as_str() };
            let said = field::single(ui, &row.label, words, 0.0, Some(*shown));
            if said.reveal {
                *shown = !*shown;
            }
            said.copy.then(|| value.clone())
        }
        RowValue::Code(auth) => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let digits = totp::code_at(auth, now)?;
            let left = u8::try_from(totp::seconds_left(auth, now)).unwrap_or(u8::MAX);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            code_row(ui, &row.label, &digits, left, auth.period).then_some(digits)
        }
        RowValue::Note(words) => {
            field::plain(ui, &row.label, words);
            None
        }
    }
}

/// The notes, as many lines as they take. True when the copy button was
/// pressed.
fn note(ui: &mut Ui, value: &str) -> bool {
    let p = palette(ui.ctx());
    let mut copy = false;
    Frame::new().inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            copy = controls::icon_button(ui, 42.0, glyph::COPY, p.text_icon).clicked();
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.add(egui::Label::new(theme::regular(value, 16.0).color(p.ink)).wrap().selectable(true));
            });
        });
    });
    copy
}

/// The code in its two groups with the ring that counts it down; the whole
/// row copies, as every other row does.
fn code_row(ui: &mut Ui, label: &str, digits: &str, left: u8, period: u16) -> bool {
    let p = palette(ui.ctx());
    let label_h = tokens::font_height(ui.ctx(), tokens::LABEL);
    let column_h = label_h + 4.0 + tokens::font_height(ui.ctx(), tokens::TOTP);
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0 + column_h.max(42.0)), Sense::click());
    let inner = rect.shrink2(vec2(20.0, 16.0));
    let ink = if left <= 5 { p.error } else { p.blue };
    let top = inner.center().y - column_h / 2.0;
    let words = ui.painter().layout_job(tokens::job(tokens::LABEL, label, p.text_label));
    ui.painter().galley(pos2(inner.left(), top), words, p.text_label);
    let spaced = Zeroizing::new(code::grouped_code(digits));
    let shown = ui.painter().layout_job(tokens::job(tokens::TOTP, &spaced, ink));
    ui.painter().galley(pos2(inner.left(), top + label_h + 4.0), shown, ink);
    let copy = Rect::from_min_size(pos2(inner.right() - 42.0, inner.center().y - 21.0), Vec2::splat(42.0));
    let mark = if row.hovered() { p.blue } else { p.text_icon };
    icon::stroke(ui.painter(), Rect::from_center_size(copy.center(), Vec2::splat(19.0)), glyph::COPY, 2.0, mark);
    code::paint_ring(ui, pos2(copy.left() - 34.0, inner.center().y), left, period, ink);
    let row = row.on_hover_cursor(egui::CursorIcon::PointingHand);
    tips::hint_after(ui, &row, t("detail.click_to_copy"), &[], tips::ROW_HINT_DELAY);
    row.clicked()
}

/// What a copy says: "Password copied".
pub fn copied(label: &str) -> String {
    tf("detail.copied", &[("label", label)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(json: serde_json::Value) -> VaultSnapshot {
        VaultSnapshot { items: serde_json::from_value(json).expect("items"), folders: vec![] }
    }

    #[test]
    fn a_sync_that_changes_the_open_item_hides_it_again() {
        let same = vault(serde_json::json!([{ "id": "a", "name": "A", "type": 1, "login": { "password": "pw" } }]));
        let mut v = VaultScreen::new(same.clone());
        v.open = Some(OpenItem::new(&same.items[0]));
        v.open.as_mut().unwrap().shown[0] = true;
        v.replace(same.clone());
        assert!(v.open.as_ref().unwrap().shown[0], "control: nothing changed");
        let mut changed = same;
        changed.items[0].other.insert("reprompt".into(), 1.into());
        v.replace(changed);
        assert!(v.open.as_ref().unwrap().guarded && !v.open.as_ref().unwrap().shown[0]);
        v.replace(vault(serde_json::json!([])));
        assert!(v.open.is_none());
    }

    #[test]
    fn every_rail_row_has_its_words() {
        for (key, ..) in &RAIL {
            assert_ne!(t(key), *key);
        }
    }
}
