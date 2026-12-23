//! The vault: the navy rail, the top bar, the list and the open item, drawn
//! with the kit's own pieces at the design's sizes.


use deskwarden_core::fill_choice::fill_choices;
use crate::words::{t, tf};
use deskwarden_core::record::import::{self, Collision};
use deskwarden_core::send_model::SystemClock;
use deskwarden_core::settings::Settings;
use deskwarden_core::vault_bridge::{may_edit, reprompt_protected, ItemKind, NewItem, VaultItem};
use deskwarden_core::vault_cache::VaultSnapshot;
use deskwarden_ui::app_names::AppIdentityCache;
use deskwarden_ui::breach::BreachCache;
use deskwarden_ui::item_look::row_look;
use deskwarden_ui::vault_window::delete_modal::{self, DeleteConfirmAction, DeleteConfirmState, DeleteKind};
use deskwarden_ui::vault_window::detail::{self, DetailAction, RevealState};
use deskwarden_ui::vault_window::detail_edit::EditDraft;
use deskwarden_ui::vault_window::item_list::{self, ItemListAction, RowPeople};
use deskwarden_ui::vault_window::send_ui;
use deskwarden_ui::vault_window::new_item_modal::{self, ChooserAnswer};
use deskwarden_ui::vault_window::share_ui;
use deskwarden_ui::vault_window::password_health::{self, HealthAction, HealthReport};
use deskwarden_ui::vault_window::record_ui::{self, CollisionChoice, RecordImport, RecordUiAction};
use deskwarden_ui::vault_window::sidebar::{invitations_row_label, received_row_label, shared_by_me_label, OutOfVault};
use deskwarden_ui::vault_window::trash_modal::{self, EmptyTrashAnswer};
use deskwarden_ui::kit::icon::{self, glyph};
use deskwarden_ui::kit::tokens::{self, palette, Role, SidebarPalette};
use deskwarden_ui::kit::modal::{Dialog, ModalOutcome};
use deskwarden_ui::kit::{auth, avatar, card, controls, item_row, motion, nav, select, tips, toast};
use deskwarden_ui::theme;
use deskwarden_ui::totp_form::{self, FormAction, TotpForm};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Frame, Id, Key, Margin, Modifiers, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use zeroize::{Zeroize, Zeroizing};

use crate::language::on_mac;
use crate::health_view::Health;
use crate::icon_pick::{self, IconAsk, IconPick, IconStep};
use crate::icons::SiteIcons;
use crate::people::{People, PersonStep};
use crate::rehearsal::TryOut;
use crate::pane::{self, PaneAsk, PaneMode, PaneParts};
use crate::items::{self, ListEntry, ListFilter};
use crate::look;
use crate::qr::{Look, Scan};
use crate::session::{SendStep, TrashStep};
use crate::shared_view::{self, SharedAsk, SharedScreen, SharedSends};
use crate::transfer::Transfer;
use crate::settings_view::{self, SettingsAsk, SettingsScreen, Who};

const RAIL_WIDTH: f32 = 252.0;
const TOP_BAR: f32 = 72.0;
const LIST_WIDTH: f32 = 380.0;
const SEARCH: Vec2 = vec2(460.0, 46.0);
/// Room for the window's own buttons above the rail's wordmark.
const ABOVE_WORDMARK: f32 = if crate::ON_LINUX { 0.0 } else { 20.0 };
/// On Linux the window's own buttons are at that end.
const RIGHT_OF_ACCOUNT: f32 = if crate::ON_LINUX { crate::frame::BUTTONS + 16.0 } else { 28.0 };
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
    /// The item being made, in the open item's place.
    pub adding: Option<ItemBeingMade>,
    /// "What are you adding?" is being asked.
    choosing_kind: bool,
    /// The form that saves a record someone sent as a Send.
    pub received: Option<RecordImport>,
    /// Settings, in the list's and the open item's place.
    pub settings: Option<SettingsScreen>,
    pub sync: Sync,
    /// What went wrong with the last sync, over the list.
    pub trouble: Option<String>,
    /// The app names the shared screens show; this app reads none yet.
    apps: AppIdentityCache,
    /// The breach badge on an open item, when Settings asks for one.
    breaches: BreachCache,
    /// What is in the Trash, once it has been read.
    trash: Option<Vec<VaultItem>>,
    trash_entries: Vec<ListEntry>,
    /// The question before an item is deleted.
    pub delete: Option<DeleteConfirmState>,
    /// Its answer is on the way to the server.
    pub deleting: bool,
    /// What Empty trash would delete, while it asks.
    pub emptying: Option<Vec<String>>,
    /// The Sends: the Shared page and the composer.
    pub sends: SharedSends,
    /// The people items are shared with, and who shares theirs.
    pub people: People,
    /// A sequence being tried out with made-up words.
    pub trying: Option<TryOut>,
    /// The dialog choosing an item's picture.
    pub icon: Option<IconPick>,
    /// Password health, and the breach scan.
    pub health: Health,
    /// The import wizard, and an export under way.
    pub transfer: Transfer,
}

/// An item that is not in the vault yet.
pub struct ItemBeingMade {
    draft: Box<EditDraft>,
    /// It is on its way to the server.
    pub saving: bool,
}

/// The item in the right-hand pane.
pub struct OpenItem {
    pub id: String,
    /// Reading it, or changing it.
    pub mode: PaneMode,
    /// Which secrets the reading screen shows.
    pub shown: RevealState,
    /// A save is on its way to the server.
    pub saving: bool,
    /// It asks for the master password again, and has not had it yet.
    pub guarded: bool,
    pub password: String,
    reveal: bool,
    pub checking: bool,
    pub trouble: Option<String>,
    /// The form adding a one-time code to it, while it is open.
    pub totp: Option<TotpForm>,
    /// The QR code being looked for, for that form.
    pub scan: Scan,
    /// The save on its way is that form's: it writes the code and nothing
    /// else, and an edit form open underneath stays open.
    pub code_write: bool,
    /// Or it writes the item's picture and nothing else.
    pub icon_write: bool,
    /// Its edit form is what was asked for, and opens once the master
    /// password has been given.
    pub then_edit: bool,
    /// This is what was asked for instead, and is done then.
    pub then_let_in: Option<PersonStep>,
}

impl Drop for OpenItem {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// What was asked of the window this frame.
pub enum VaultAsk {
    Lock,
    /// Open the app when the user logs in, or no longer.
    AtLogin(bool),
    /// Turn Fill on, where the desktop asks about it, or off.
    Fill(bool),
    Refresh,
    /// The label, and the value to copy.
    Copy(String, Zeroizing<String>),
    /// Is this the master password? For the open item.
    Check(String, Zeroizing<String>),
    /// Write this version of an item.
    Save(VaultItem),
    /// Make this item, in the place of the one with this id.
    Create(NewItem, Option<String>),
    /// Read the Send behind this link.
    Receive(Zeroizing<String>),
    /// Read the Trash, after doing this to it.
    Trash(TrashStep),
    /// List the Sends, after doing this.
    Sends(SendStep),
    /// Ask where the export goes.
    PickExport,
    /// Put a Send's link on the clipboard.
    CopyLink(Zeroizing<String>),
    /// File an item in this folder, or in none.
    Move(VaultItem, Option<String>),
    /// Delete the login Touch ID opens.
    TouchOff,
    /// Look for a QR code, for the form that adds a one-time code.
    Scan(Look),
    /// Take the app's own update further.
    Update,
    /// Open a web address in the browser.
    Open(String),
    /// Say this, briefly.
    Note(String),
    /// Type this sequence with made-up words.
    TryOut(String),
    /// Ask macOS for a picture file, for the dialog choosing one.
    PickIcon,
}

impl OpenItem {
    pub fn new(item: &VaultItem) -> Self {
        Self {
            id: item.id.clone(),
            mode: PaneMode::Read,
            shown: RevealState::default(),
            saving: false,
            guarded: reprompt_protected(item),
            password: String::new(),
            reveal: false,
            checking: false,
            trouble: None,
            totp: None,
            scan: Scan::default(),
            code_write: false,
            icon_write: false,
            then_edit: false,
            then_let_in: None,
        }
    }

    /// Opens the edit form, or leaves word to once the item may be shown.
    pub fn edit(&mut self, item: &VaultItem) {
        self.then_edit = self.guarded;
        if !self.guarded {
            self.mode = PaneMode::Edit(Box::new(pane::edit_draft(item)));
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
            adding: None,
            choosing_kind: false,
            received: None,
            settings: None,
            sync: Sync::Done,
            trouble: None,
            apps: AppIdentityCache::default(),
            breaches: BreachCache::live(),
            trash: None,
            trash_entries: Vec::new(),
            delete: None,
            deleting: false,
            emptying: None,
            sends: SharedSends::default(),
            people: People::default(),
            trying: None,
            icon: None,
            health: Health::default(),
            transfer: Transfer::default(),
        }
    }

    /// Something is in the list's and the open item's place: Settings, the
    /// Shared page or Password health.
    fn on_page(&self) -> bool {
        self.settings.is_some() || self.sends.screen.is_some() || self.health.shown
    }

    /// Back to the vault from whichever page is open. True if one was.
    pub fn leave_page(&mut self) -> bool {
        let on = self.on_page();
        self.settings = None;
        self.sends.screen = None;
        self.health.shown = false;
        on
    }

    /// The form on screen, for a new item or the open one.
    pub fn form(&mut self) -> Option<&mut EditDraft> {
        match (&mut self.adding, &mut self.open) {
            (Some(new), _) => Some(&mut new.draft),
            (None, Some(OpenItem { mode: PaneMode::Edit(draft) | PaneMode::Sequence(_, Some(draft)), .. })) => Some(draft),
            _ => None,
        }
    }

    /// Whether the form on screen may be left. One with something typed into
    /// it asks first, and stays.
    fn may_leave_form(&mut self) -> bool {
        // What is on its way to the server is not left either.
        if self.adding.as_ref().is_some_and(|new| new.saving) {
            return false;
        }
        match self.form() {
            Some(draft) if draft.is_dirty() => {
                draft.discard_prompt = true;
                false
            }
            _ => true,
        }
    }

    /// Opens an empty form for an item of this kind.
    pub fn start_new(&mut self, kind: ItemKind) {
        self.leave_page();
        if self.may_leave_form() {
            leave_trash(self);
            if self.filter == ListFilter::Trash {
                self.filter = ListFilter::All;
            }
            self.open = None;
            self.adding = Some(ItemBeingMade { draft: Box::new(EditDraft::empty_of(kind)), saving: false });
        }
    }

    /// An item was made: it opens, and whatever made it closes.
    pub fn made(&mut self, item: VaultItem, vault: Result<VaultSnapshot, String>) {
        match vault {
            Ok(vault) => self.replace(vault),
            Err(why) => {
                self.sync = Sync::Failed;
                self.trouble = Some(why);
                self.vault.items.push(item.clone());
                self.entries = items::entries(&self.vault);
            }
        }
        // The received record's own form may be over an item being edited.
        let from_link = self.received.take().is_some();
        if !from_link {
            self.adding = None;
        }
        if !from_link || self.may_leave_form() {
            self.adding = None;
            self.open = find(&self.vault, &item.id).map(OpenItem::new);
        }
    }

    /// It was not made: its form stays as it was, and says why.
    pub fn not_made(&mut self, why: String) -> Option<String> {
        if let Some(form) = &mut self.received {
            (form.in_flight, form.failure) = (false, Some(why));
            return None;
        }
        if let Some(new) = &mut self.adding {
            new.saving = false;
        }
        Some(why)
    }

    /// Leaves the page for every item.
    pub fn show_all(&mut self) {
        self.leave_page();
        leave_trash(self);
        self.query.clear();
        self.filter = ListFilter::All;
    }

    /// Shows Password health, as the rail's row does.
    pub fn show_health(&mut self) {
        self.leave_page();
        self.query.clear();
        self.health.shown = true;
    }

    /// Leaves the page for the item with `id`, and for its edit form if
    /// `edit`.
    pub fn open_from_page(&mut self, id: &str, edit: bool) {
        self.leave_page();
        leave_trash(self);
        self.filter = ListFilter::All;
        if !self.may_leave_form() {
            return;
        }
        self.adding = None;
        self.open = find(&self.vault, id).map(|item| {
            let mut open = OpenItem::new(item);
            if edit && may_edit(item) {
                open.edit(item);
            }
            open
        });
    }

    /// Shows the Shared page, as the rail's row does. The window reads the
    /// Sends from the server.
    pub fn show_shared(&mut self, received: bool) {
        self.leave_page();
        self.sends.composer = None;
        self.query.clear();
        self.sends.screen = Some(SharedScreen::showing(received));
    }

    /// What the Trash holds now. An open item that is in neither the Trash
    /// nor the vault any more is closed.
    pub fn set_trash(&mut self, trash: Vec<VaultItem>) {
        self.trash_entries = items::trash_entries(&trash);
        self.trash = Some(trash);
        if self.open.as_ref().is_some_and(|o| self.located(&o.id).is_none()) {
            self.open = None;
        }
    }

    /// Opens the item called `name` out of the whole vault, leaving any page
    /// over the list for it.
    pub fn open_named(&mut self, name: &str) {
        self.leave_page();
        self.filter = ListFilter::All;
        self.adding = None;
        self.open = self.vault.items.iter().find(|i| i.name == name).map(OpenItem::new);
    }

    /// Shows the Trash in the list, as the rail's row does. The window reads
    /// it from the server.
    pub fn look_in_trash(&mut self) {
        self.open = None;
        self.leave_page();
        self.filter = ListFilter::Trash;
    }

    /// Asks whether to move the open item to the Trash, as its Delete does.
    pub fn ask_to_delete(&mut self) {
        let item = self.open.as_ref().and_then(|o| find(&self.vault, &o.id));
        self.delete = item.map(|item| DeleteConfirmState::new(item, None, DeleteKind::ToTrash));
    }

    /// Opens the form adding a one-time code to the open login, with `key`
    /// typed into it.
    pub fn add_code(&mut self, key: &str) {
        let Some(open) = self.open.as_mut() else { return };
        let Some(item) = find(&self.vault, &open.id).filter(|i| i.login.is_some() && may_edit(i)) else { return };
        let mut form = TotpForm::opening(&item.id, &item.name, totp_form::item_has_code(item));
        form.typed = Zeroizing::new(key.to_string());
        open.totp = Some(form);
        open.scan = Scan::default();
    }

    /// Where the item with `id` is: in the vault, or in the Trash (true).
    fn located(&self, id: &str) -> Option<(&VaultItem, bool)> {
        let trashed = self.trash.iter().flatten().find(|i| i.id == id).map(|i| (i, true));
        find(&self.vault, id).map(|i| (i, false)).or(trashed)
    }

    /// The list's own entries and the items they point into.
    fn listed(&self) -> (&[ListEntry], &[VaultItem]) {
        if self.filter == ListFilter::Trash {
            (&self.trash_entries, self.trash.as_deref().unwrap_or_default())
        } else {
            (&self.entries, &self.vault.items)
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
            // A form being filled in is not thrown away by a sync: its save
            // writes over whatever the server had.
            let editing = !matches!(open.mode, PaneMode::Read) && now.is_some();
            if !editing && now.map(as_json) != before {
                self.open = now.map(OpenItem::new);
            }
        }
        if let ListFilter::Folder(id) = &self.filter {
            if !self.vault.folders.iter().any(|f| f.id == *id) {
                self.filter = ListFilter::All;
            }
        }
    }

    /// Files each entry under the sharing folders, as sharing is now.
    fn mark_shared(&mut self) {
        let people = RowPeople::from_view(self.people.pane.view.as_ref());
        for entry in &mut self.entries {
            entry.by_me = people.with.contains_key(&entry.id);
            entry.with_me = people.received.contains_key(&entry.id);
        }
    }

    /// The logins with something to type that hold every word of `query`, by
    /// name.
    pub fn logins(&self, query: &str) -> Vec<(&ListEntry, &VaultItem)> {
        items::matching(&self.entries, &ListFilter::Kind(ItemKind::Login), query)
            .into_iter()
            .map(|entry| (entry, &self.vault.items[entry.index]))
            .filter(|(_, item)| !fill_choices(item).is_empty())
            .collect()
    }

    fn title(&self) -> String {
        if !self.query.trim().is_empty() {
            return t("list.results").to_string();
        }
        match &self.filter {
            ListFilter::Folder(id) => {
                self.vault.folders.iter().find(|f| f.id == *id).map(|f| f.name.clone()).unwrap_or_default()
            }
            ListFilter::Trash => t("sidebar.trash").to_string(),
            ListFilter::SharedByMe => shared_by_me_label().to_string(),
            ListFilter::SharedWithMe => received_row_label().to_string(),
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

/// The rows the rail leaves out while they hold nothing.
const OPTIONAL: [ListFilter; 2] = [ListFilter::Kind(ItemKind::Identity), ListFilter::Kind(ItemKind::SshKey)];

fn search_id() -> Id {
    Id::new("mac-search")
}

/// Draws the vault, which is `who`'s. The Settings screen writes into
/// `settings`; everything else only reads it.
pub fn draw(
    ui: &mut Ui,
    v: &mut VaultScreen,
    icons: &mut SiteIcons,
    settings: &mut Settings,
    who: &Who<'_>,
) -> Option<VaultAsk> {
    let Who { email, server, .. } = *who;
    v.mark_shared();
    let full = ui.max_rect();
    let p = palette(ui.ctx());
    let mut ask = None;
    // A shortcut being chosen takes every key.
    let choosing = v.settings.as_ref().is_some_and(SettingsScreen::is_choosing_keys);
    let command = |ui: &Ui, key| !choosing && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, key));
    if command(ui, Key::L) {
        ask = Some(VaultAsk::Lock);
    }
    if command(ui, Key::R) && v.sync != Sync::Busy {
        ask = Some(VaultAsk::Refresh);
    }
    if command(ui, Key::K) || command(ui, Key::F) {
        ui.memory_mut(|m| m.request_focus(search_id()));
    }
    if command(ui, Key::Comma) && v.settings.is_none() {
        v.query.clear();
        v.leave_page();
        v.settings = Some(SettingsScreen::over(settings));
    }
    // The question being asked has the keyboard: its own Esc is its Cancel.
    let building = v.open.as_ref().is_some_and(|o| matches!(o.mode, PaneMode::Sequence(..)));
    let asking = choosing || building || v.trying.is_some() || v.icon.is_some() || v.people.is_asking() || v.transfer.wizard.is_some() || v.emptying.is_some() || v.choosing_kind || v.received.is_some()
        || v.delete.is_some() || v.sends.composer.is_some() || v.open.as_ref().is_some_and(|o| o.totp.is_some());
    // A form answers Esc itself: it asks before throwing anything away.
    let in_form = !v.on_page() && v.query.is_empty() && v.form().is_some();
    if !asking && command(ui, Key::N) {
        v.choosing_kind = true;
    }
    if !asking && !in_form && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) && !v.leave_page() {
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
    ui.painter().rect_filled(rail, CornerRadius::ZERO, SidebarPalette::of(tokens::sidebar_style(ui.ctx())).bg);
    ui.painter().rect_filled(bar, CornerRadius::ZERO, p.card);
    v.health.keep_up(ui.ctx());
    let health = v.health.report(&v.vault.items);
    // A page is one sheet across both columns: no list behind it.
    let columns = !v.on_page();
    ui.painter().rect_filled(list, CornerRadius::ZERO, if columns || v.settings.is_some() { p.list_bg } else { p.window_bg });
    ui.painter().rect_filled(pane, CornerRadius::ZERO, p.window_bg);
    ui.painter().hline(right.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.hairline));
    if columns {
        ui.painter().vline(list.right() - 0.5, list.y_range(), Stroke::new(1.0, p.hairline));
    }
    look::title_bar(ui, full);

    let mut part = |rect: Rect, add: &mut dyn FnMut(&mut Ui)| {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(&mut child);
    };
    part(rail, &mut |ui| {
        if let Some(asked) = draw_rail(ui, v, settings, health.flagged_items()) {
            ask = Some(asked);
        }
    });
    part(bar, &mut |ui| {
        if draw_bar(ui, v, email) {
            ask = Some(VaultAsk::Refresh);
        }
    });
    // Looking for something leaves the page for what was found.
    if !v.query.is_empty() {
        v.leave_page();
    }
    if let Some(screen) = &mut v.settings {
        let mut asked = None;
        part(list.union(pane), &mut |ui| {
            asked = settings_view::draw(ui, screen, settings, who, &mut v.health, &v.transfer, &v.vault.items);
        });
        match asked {
            Some(SettingsAsk::Back) => v.settings = None,
            Some(SettingsAsk::Import) => v.transfer.open_wizard(),
            Some(SettingsAsk::Export) => ask = Some(VaultAsk::PickExport),
            Some(SettingsAsk::TouchOff) => ask = Some(VaultAsk::TouchOff),
            Some(SettingsAsk::Fill(on)) => ask = Some(VaultAsk::Fill(on)),
            Some(SettingsAsk::AtLogin(on)) => ask = Some(VaultAsk::AtLogin(on)),
            Some(SettingsAsk::Open(url)) => ask = Some(VaultAsk::Open(url)),
            Some(SettingsAsk::Update) => ask = Some(VaultAsk::Update),
            None => {}
        }
    } else if v.sends.screen.is_some() {
        let mut asked = None;
        part(list.union(pane), &mut |ui| {
            asked = shared_view::draw_page(ui, &mut v.sends, &mut v.people, &v.vault.items, v.trash.as_deref().unwrap_or_default());
        });
        if let Some(asked) = asked.and_then(|a| shared_ask(v, a)) {
            ask = Some(asked);
        }
    } else if v.health.shown {
        let mut asked = HealthAction::None;
        part(list.union(pane), &mut |ui| asked = draw_health(ui, &health, settings));
        match asked {
            HealthAction::None => {}
            HealthAction::Open(id) => v.open_from_page(&id, false),
            HealthAction::ChangePassword(id) => v.open_from_page(&id, true),
        }
    } else {
        part(list, &mut |ui| {
            match draw_list(ui, v, icons, server) {
                Some(ListAsk::EmptyTrash) => {
                    v.emptying = v.trash.as_ref().map(|trash| trash.iter().map(|i| i.id.clone()).collect());
                }
                Some(ListAsk::New(kind)) => v.start_new(kind),
                Some(ListAsk::FromSend) => v.received = Some(RecordImport::opening()),
                None => {}
            }
        });
        part(pane, &mut |ui| {
            if let Some(asked) = draw_pane(ui, v, icons, settings, server) {
                ask = Some(asked);
            }
        });
    }
    if v.choosing_kind {
        match new_item_modal::draw(ui.ctx()) {
            ChooserAnswer::Open => {}
            ChooserAnswer::Closed => v.choosing_kind = false,
            ChooserAnswer::Picked(kind) => {
                v.choosing_kind = false;
                v.start_new(kind);
            }
        }
    }
    if let Some(asked) = draw_received(ui.ctx(), v) {
        ask = Some(asked);
    }
    if let Some(asked) = draw_delete(ui.ctx(), v) {
        ask = Some(asked);
    }
    if let Some(asked) = draw_emptying(ui.ctx(), v) {
        ask = Some(asked);
    }
    if let Some(asked) = draw_add_code(ui.ctx(), v) {
        ask = Some(asked);
    }
    if let Some(asked) = draw_icon_pick(ui.ctx(), v) {
        ask = Some(asked);
    }
    let advanced = settings.advanced_sharing;
    let composed = shared_view::draw_composer(ui.ctx(), &mut v.sends, &v.vault.items, &v.vault.folders, advanced, &mut v.people);
    if let Some(asked) = composed.and_then(|a| shared_ask(v, a)) {
        ask = Some(asked);
    }
    if let Some(asked) = draw_people(ui, v) {
        ask = Some(asked);
    }
    toast::paint(ui.ctx());
    ask
}

/// The shared page, which checks nothing itself: what it says about breaches
/// is what the last scan found.
fn draw_health(ui: &mut Ui, report: &HealthReport, settings: &Settings) -> HealthAction {
    password_health::draw_password_health(ui, report, settings.check_breaches)
}

/// The form that saves a record from a Send's link, while it is open.
fn draw_received(ctx: &egui::Context, v: &mut VaultScreen) -> Option<VaultAsk> {
    let form = v.received.as_mut()?;
    let record = |form: &RecordImport| form.fetched.as_ref().and_then(|r| r.as_ref().ok()).cloned();
    // Asked of the vault as it is now: it may have been read again meanwhile.
    let collision = record(form).map_or(Collision::Fresh, |r| import::collides(&r, &v.vault.items));
    match record_ui::draw_import_modal(ctx, form, &collision, &SystemClock) {
        RecordUiAction::Cancel => {
            v.received = None;
            None
        }
        RecordUiAction::FetchLink if !form.in_flight => {
            (form.in_flight, form.failure, form.fetched, form.draft.choice) = (true, None, None, None);
            Some(VaultAsk::Receive(Zeroizing::new(form.draft.link.trim().to_string())))
        }
        RecordUiAction::SubmitImport => {
            let record = record(form)?;
            if !record_ui::import_can_proceed(Some(&record), &form.draft, &collision, form.in_flight) {
                return None;
            }
            let passphrase = record_ui::needs_passphrase(&record).then(|| form.draft.passphrase.as_str());
            match import::item_from(&record, passphrase) {
                Err(refusal) => {
                    form.failure = Some(refusal.sentence().to_string());
                    None
                }
                Ok(new) => {
                    (form.in_flight, form.failure) = (true, None);
                    let replaces = match (collision, form.draft.choice) {
                        (Collision::SameName { existing_id }, Some(CollisionChoice::Replace)) => Some(existing_id),
                        _ => None,
                    };
                    Some(VaultAsk::Create(new, replaces))
                }
            }
        }
        _ => None,
    }
}

/// What is being asked about sharing, over everything else, and what the last
/// answer came to.
fn draw_people(ui: &mut Ui, v: &mut VaultScreen) -> Option<VaultAsk> {
    let mut ask = None;
    let (asked, forget) = v.people.draw(ui.ctx(), &v.vault.items, &v.vault.folders, v.sends.history());
    if let Some(email) = forget {
        if v.people.forget(&email, v.sends.ids().as_deref(), &v.vault.items, v.sends.history(), true) {
            v.sends.forget(&email);
        }
    }
    if let Some((email, links)) = v.people.keep_up(ui.input(|i| i.time)) {
        v.sends.forget(&email);
        if links {
            ask = Some(VaultAsk::Sends(SendStep::Read));
        }
    }
    share_ui::draw_share_toast(ui, ui.max_rect(), None, &v.people.pane);
    asked.copy.map(|(label, value)| VaultAsk::Copy(label, value)).or(ask)
}

/// The question before the Trash is emptied, while it is open.
fn draw_emptying(ctx: &egui::Context, v: &mut VaultScreen) -> Option<VaultAsk> {
    let count = v.emptying.as_ref()?.len();
    match trash_modal::draw(ctx, count) {
        EmptyTrashAnswer::Open => None,
        EmptyTrashAnswer::Cancel => {
            v.emptying = None;
            None
        }
        EmptyTrashAnswer::Confirm => {
            v.deleting = true;
            v.emptying.take().map(|ids| VaultAsk::Trash(TrashStep::Empty(ids)))
        }
    }
}

/// The question before a delete, while it is open. Its answer is sent once.
fn draw_delete(ctx: &egui::Context, v: &mut VaultScreen) -> Option<VaultAsk> {
    let state = v.delete.as_mut()?;
    match delete_modal::draw_delete_modal(ctx, state) {
        DeleteConfirmAction::Confirm if !v.deleting => {
            v.deleting = true;
            state.error = None;
            let id = state.item_id.clone();
            Some(VaultAsk::Trash(match state.kind {
                DeleteKind::ToTrash => TrashStep::Delete(id),
                DeleteKind::Forever => TrashStep::Purge(id),
            }))
        }
        DeleteConfirmAction::Cancel if !v.deleting => {
            v.delete = None;
            None
        }
        _ => None,
    }
}

/// What a press on the Shared page or in the composer asks of the window.
fn shared_ask(v: &mut VaultScreen, asked: SharedAsk) -> Option<VaultAsk> {
    Some(match asked {
        SharedAsk::Read => VaultAsk::Sends(SendStep::Read),
        SharedAsk::Create(plan) => VaultAsk::Sends(SendStep::Create(plan)),
        SharedAsk::Revoke(id) => VaultAsk::Sends(SendStep::Revoke(id)),
        SharedAsk::Extend(id) => VaultAsk::Sends(SendStep::Extend(id)),
        SharedAsk::CopyLink(link) => VaultAsk::CopyLink(link),
        SharedAsk::OpenRecord(id) => {
            v.open_from_page(&id, false);
            return None;
        }
        SharedAsk::ChangePassword(id) => {
            v.open_from_page(&id, true);
            return None;
        }
    })
}

/// The ways to give a one-time code without typing, and what became of the
/// last one.
fn draw_ways(ui: &mut Ui, scan: &Scan) -> Option<Look> {
    let mut look = None;
    let ways = crate::qr::ways();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let gaps = ways.len().saturating_sub(1) as f32;
        let each = (ui.available_width() - 10.0 * gaps) / ways.len() as f32;
        ui.add_enabled_ui(!scan.busy(), |ui| {
            for &way in ways {
                let words = match way {
                    Look::Screens => t("mac.scan_screen"),
                    Look::Picture => t("mac.scan_picture"),
                    Look::Camera | Look::NextCamera => t("mac.scan_camera"),
                };
                ui.allocate_ui(vec2(each, controls::ROW.height), |ui| {
                    if controls::button_filling(ui, controls::ButtonKind::Outline, controls::ROW, words).clicked() {
                        look = Some(way);
                    }
                });
            }
        });
    });
    if let Some(trouble) = &scan.trouble {
        auth::field_error(ui, trouble);
    }
    look
}

/// What the camera sees, in the form's place while it is on. The way back to
/// the form is every way out of it.
fn draw_camera(ctx: &egui::Context, scan: &mut Scan) -> Option<Look> {
    let camera = scan.camera.as_ref()?;
    let (picture, several) = (camera.picture(), camera.several);
    let (heading, hint) = (t("totp.webcam_heading"), t("totp.webcam_hint"));
    let (outcome, (next, back)) = Dialog::new("mac-camera", 560.0).title(heading).sub(hint).show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        let (screen, _) = ui.allocate_exact_size(vec2(ui.available_width(), 300.0), Sense::hover());
        ui.painter().rect_filled(screen, CornerRadius::same(14), Color32::from_rgb(16, 20, 34));
        if let Some((texture, [wide, high])) = picture {
            let size = vec2(wide as f32, high as f32);
            let fit = screen.shrink(8.0);
            let at = Rect::from_center_size(fit.center(), size * (fit.width() / size.x).min(fit.height() / size.y));
            // As a mirror shows it, so that the code moves the way the hand does.
            let mirrored = Rect::from_min_max(egui::pos2(1.0, 0.0), egui::pos2(0.0, 1.0));
            ui.painter().image(texture, at, mirrored, Color32::WHITE);
        } else {
            let role = Role { size: 16.0, face: theme::SEMIBOLD, tracking_em: 0.0 };
            let words = ui.fonts_mut(|f| f.layout_job(tokens::job(role, t("totp.webcam_starting"), Color32::WHITE)));
            ui.painter().galley(screen.center() - words.size() / 2.0, words, Color32::WHITE);
        }
        if let Some(trouble) = &scan.trouble {
            auth::field_error(ui, trouble);
        }
        let role = Role { size: 14.0, face: theme::REGULAR, tracking_em: 0.0 };
        let private = on_mac(t("totp.webcam_privacy"));
        ui.label(tokens::job(role, &private, palette(ui.ctx()).text_faint));
        let (mut next, mut back) = (false, false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let each = if several { (ui.available_width() - 10.0) / 2.0 } else { ui.available_width() };
            let mut button = |words: &str| {
                let drawn = ui.allocate_ui(vec2(each, controls::ROW.height), |ui| {
                    controls::button_filling(ui, controls::ButtonKind::Outline, controls::ROW, words).clicked()
                });
                drawn.inner
            };
            next = several && button(t("totp.webcam_another"));
            back = button(t("totp.other_ways"));
        });
        (next, back)
    });
    if back || outcome == ModalOutcome::Closed {
        scan.stop();
        scan.trouble = None;
    }
    next.then_some(Look::NextCamera)
}

/// Writes `value` as the item's picture, and nothing else.
fn write_icon(open: &mut OpenItem, item: &VaultItem, value: &str) -> Option<VaultAsk> {
    if open.saving {
        return None;
    }
    open.saving = true;
    open.icon_write = true;
    Some(VaultAsk::Save(icon_pick::written(item, value)))
}

/// The dialog choosing an item's picture, while it is open.
fn draw_icon_pick(ctx: &egui::Context, v: &mut VaultScreen) -> Option<VaultAsk> {
    let pick = v.icon.as_mut()?;
    let Some(open) = v.open.as_mut().filter(|open| open.id == pick.form.item_id) else {
        v.icon = None;
        return None;
    };
    match pick.draw(ctx)? {
        IconStep::File => Some(VaultAsk::PickIcon),
        IconStep::Store(choice) => write_icon(open, find(&v.vault, &open.id)?, &choice.to_field_value()),
        IconStep::Close => {
            v.icon = None;
            None
        }
    }
}

/// The form adding a one-time code, while it is open. Save writes the item as
/// the vault holds it now, with only its code changed.
fn draw_add_code(ctx: &egui::Context, v: &mut VaultScreen) -> Option<VaultAsk> {
    let open = v.open.as_mut()?;
    let form = open.totp.as_mut()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    ctx.request_repaint_after(std::time::Duration::from_secs(1));
    open.scan.collect(ctx, form);
    if open.scan.camera.is_some() {
        return draw_camera(ctx, &mut open.scan).map(VaultAsk::Scan);
    }
    let (scan, mut look) = (&open.scan, None);
    let answer = totp_form::draw_form_modal(ctx, form, now, |ui| look = draw_ways(ui, scan));
    if let Some(look) = look {
        return Some(VaultAsk::Scan(look));
    }
    match answer {
        FormAction::Save if !open.saving => {
            let uri = totp_form::uri_to_write(form)?;
            // Gone since the form opened: it closes with nothing written.
            let Some(mut item) = find(&v.vault, &form.item_id).cloned() else {
                open.totp = None;
                return None;
            };
            item.login.get_or_insert_with(Default::default).totp = Some(Zeroizing::new(uri.to_string()));
            open.saving = true;
            open.code_write = true;
            Some(VaultAsk::Save(item))
        }
        FormAction::Back | FormAction::Cancel if !open.saving => {
            open.totp = None;
            None
        }
        FormAction::CopyCode => {
            totp_form::code_to_copy(form, now).map(|code| VaultAsk::Copy(totp_form::copied_label(None).into(), code))
        }
        FormAction::CopyField(field) => totp_form::field_to_copy(form, field)
            .map(|value| VaultAsk::Copy(totp_form::copied_label(Some(field)).into(), value)),
        _ => None,
    }
}

/// The rail: Lock, or a look in the Trash, when either was pressed.
/// `findings` is how many items Password health has something to say about.
fn draw_rail(ui: &mut Ui, v: &mut VaultScreen, settings: &Settings, findings: usize) -> Option<VaultAsk> {
    let mut asked = None;
    nav::panel_frame(tokens::sidebar_style(ui.ctx())).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = nav::ROW_GAP;
        let width = (ui.available_width() - f32::from(nav::PANEL_PAD_X)).max(0.0);
        let colours = nav::palette(ui);
        ui.add_space(ABOVE_WORDMARK);
        nav::logo(ui, &colours, width);
        let room = (ui.available_height() - 2.0 * (nav::ROW_HEIGHT + nav::ROW_GAP) - 8.0).max(0.0);
        ScrollArea::vertical().auto_shrink(false).max_height(room).show(ui, |ui| {
            nav::section_label(ui, &t("sidebar.section_vault").to_uppercase(), true);
            for (key, mark, filter) in &RAIL {
                let count = v.entries.iter().filter(|e| filter.takes(e)).count();
                let on = !v.on_page() && v.filter == *filter;
                // As on Windows: the kinds the design does not draw stay out
                // of sight while they hold nothing, so the rail keeps its
                // length and the folders stay in view.
                if count == 0 && !on && OPTIONAL.contains(filter) {
                    continue;
                }
                let count = count.to_string();
                if nav::row(ui, mark, t(key), Some(&count), on, width, 0.0, nav::ROW_HEIGHT).clicked() {
                    leave_trash(v);
                    v.filter = filter.clone();
                    v.leave_page();
                }
            }
            // Read again each time it is looked at: other clients delete too.
            let count = v.trash.as_ref().map(|t| t.len().to_string());
            let on = !v.on_page() && v.filter == ListFilter::Trash;
            if nav::row(ui, glyph::TRASH, t("sidebar.trash"), count.as_deref(), on, width, 0.0, nav::ROW_HEIGHT).clicked() {
                v.leave_page();
                if on || v.may_leave_form() {
                    if !on {
                        (v.open, v.adding) = (None, None);
                    }
                    v.filter = ListFilter::Trash;
                    asked = Some(VaultAsk::Trash(TrashStep::Read));
                }
            }
            // The links sent from this account, read again each time.
            let shared = v.people.shared(&v.vault.items, v.trash.as_deref().unwrap_or_default(), v.sends.history()).len();
            let count = match &v.sends.listed {
                Some(Ok(sends)) => Some((sends.len() + shared).to_string()),
                _ => None,
            };
            let on = v.sends.screen.as_ref().is_some_and(|s| !s.received);
            if nav::row(ui, glyph::SHARED, t("sidebar.sends"), count.as_deref(), on, width, 0.0, nav::ROW_HEIGHT).clicked() {
                v.show_shared(false);
                asked = Some(VaultAsk::Sends(SendStep::Read));
            }
            let count = v.people.received(&v.vault.items).len().to_string();
            let on = v.sends.screen.as_ref().is_some_and(|s| s.received);
            let row = nav::row(ui, glyph::RECEIVED, invitations_row_label(), Some(&count), on, width, 0.0, nav::ROW_HEIGHT);
            if v.people.is_waiting() {
                let at = pos2(row.rect.left() + 6.0, row.rect.center().y);
                ui.painter().circle_filled(at, 3.0, palette(ui.ctx()).blue_bright);
            }
            if row.clicked() {
                v.show_shared(true);
                asked = Some(VaultAsk::Sends(SendStep::Read));
            }
            let (label, count, on) = (password_health::health_row_label(), findings.to_string(), v.health.shown);
            if nav::row(ui, glyph::HEALTH, label, Some(&count), on, width, 0.0, nav::ROW_HEIGHT).clicked() {
                v.show_health();
            }
            let mut folders: Vec<_> = v.vault.folders.iter().filter(|f| !f.id.is_empty()).collect();
            folders.sort_by_cached_key(|f| f.name.to_lowercase());
            nav::section_label(ui, &t("sidebar.section_folders").to_uppercase(), false);
            let mut picked = None;
            let mut rows: Vec<_> =
                folders.iter().map(|f| (glyph::FOLDER, f.name.as_str(), ListFilter::Folder(f.id.clone()))).collect();
            rows.push((glyph::SHARED, shared_by_me_label(), ListFilter::SharedByMe));
            rows.push((glyph::RECEIVED, received_row_label(), ListFilter::SharedWithMe));
            for (mark, name, filter) in rows {
                let count = v.entries.iter().filter(|e| filter.takes(e)).count().to_string();
                let on = !v.on_page() && v.filter == filter;
                let row = nav::row(ui, mark, name, Some(&count), on, width, 0.0, nav::FOLDER_ROW_HEIGHT);
                if row.clicked() {
                    picked = Some(filter);
                }
            }
            if let Some(filter) = picked {
                leave_trash(v);
                v.filter = filter;
                v.leave_page();
            }
        });
        let on = v.settings.is_some();
        let row = nav::row(ui, glyph::SETTINGS, t("sidebar.settings"), None, on, width, 0.0, nav::ROW_HEIGHT);
        tips::hint(ui, &row, t("sidebar.settings"), &["Mod", ","]);
        if row.clicked() && !on {
            v.query.clear();
            v.leave_page();
            v.settings = Some(SettingsScreen::over(settings));
        }
        let row = nav::row(ui, glyph::LOCK, t("sidebar.lock"), None, false, width, 0.0, nav::ROW_HEIGHT);
        tips::hint(ui, &row, t("sidebar.lock"), &["Mod", "L"]);
        if row.clicked() {
            asked = Some(VaultAsk::Lock);
        }
    });
    asked
}

/// Leaving the Trash closes the item opened there.
fn leave_trash(v: &mut VaultScreen) {
    if v.filter == ListFilter::Trash {
        v.open = None;
    }
}

/// The top bar. True when a sync was asked for.
fn draw_bar(ui: &mut Ui, v: &mut VaultScreen, email: &str) -> bool {
    let p = palette(ui.ctx());
    let bar = ui.max_rect();
    let middle = bar.center().y;

    let disc = Rect::from_center_size(pos2(bar.right() - RIGHT_OF_ACCOUNT - 19.0, middle), Vec2::splat(38.0));
    ui.painter().circle_filled(disc.center(), 19.0, p.ink);
    let role = Role { size: 14.0, face: theme::BOLD, tracking_em: 0.0 };
    let letters = ui.painter().layout_job(tokens::job(role, &theme::initials(email), p.card));
    ui.painter().galley(disc.center() - letters.size() / 2.0, letters, p.card);
    ui.interact(disc, Id::new("mac-account"), Sense::hover()).on_hover_text(email);

    let (words, bg, ink, dot) = match v.sync {
        Sync::Done => (t("topbar.pill_synced"), p.done_wash, p.done_ink, p.done_mark),
        Sync::Busy => (t("mac.syncing"), p.field_bg, p.text_muted, p.text_ghost),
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

/// What was pressed over the list.
enum ListAsk {
    EmptyTrash,
    New(ItemKind),
    /// Save a record someone sent as a Send.
    FromSend,
}

/// The list, and what was pressed over it.
fn draw_list(ui: &mut Ui, v: &mut VaultScreen, icons: &mut SiteIcons, server: &str) -> Option<ListAsk> {
    let p = palette(ui.ctx());
    let mut asked = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    let title = v.title();
    let in_trash = v.filter == ListFilter::Trash;
    let (entries, listed) = v.listed();
    let found = items::matching(entries, &v.filter, &v.query);
    Frame::new().inner_margin(Margin { left: 24, right: 24, top: 24, bottom: 14 }).show(ui, |ui| {
        let count_role = Role { size: 14.0, face: theme::REGULAR, tracking_em: 0.0 };
        let count = ui.painter().layout_job(tokens::job(count_role, &found.len().to_string(), p.text_label));
        let mut job = tokens::job(tokens::LIST_HEADER, &title, p.ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width() - count.size().x - 20.0 - item_list::NEW_BUTTON_SIZE);
        let words = ui.painter().layout_job(job);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), words.size().y), Sense::hover());
        let base = rect.top() + tokens::baseline(&words);
        let after = rect.left() + words.size().x + 10.0;
        ui.painter().galley(rect.min, words, p.ink);
        ui.painter().galley(pos2(after, base - tokens::baseline(&count)), count, p.text_label);
        let half = item_list::NEW_BUTTON_SIZE / 2.0;
        let plus = Rect::from_center_size(pos2(rect.right() - half, rect.center().y), Vec2::splat(2.0 * half));
        asked = match item_list::new_menu(&mut ui.new_child(egui::UiBuilder::new().max_rect(plus)), &p) {
            Some(ItemListAction::NewItem(kind)) => Some(ListAsk::New(kind)),
            Some(ItemListAction::ImportFromSend) => Some(ListAsk::FromSend),
            _ => None,
        };
        if let Some(trouble) = &v.trouble {
            ui.add_space(10.0);
            auth::field_error(ui, trouble);
        }
    });
    if in_trash && item_list::trash_band(ui, !found.is_empty() && !v.deleting) {
        asked = Some(ListAsk::EmptyTrash);
    }
    if found.is_empty() {
        let (head, under) = if in_trash && v.query.trim().is_empty() {
            (t("list.trash_empty"), t("list.trash_empty_detail"))
        } else if v.query.trim().is_empty() {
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
        return asked;
    }
    ui.spacing_mut().item_spacing.y = LIST_GAP;
    let mut picked = None;
    let people = RowPeople::from_view(v.people.pane.view.as_ref());
    // By name: a Send is a copy, with no link back to its record.
    let sent = send_ui::shared_names(v.sends.listed.as_ref(), &SystemClock);
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, item_row::ROW_TILE_HEIGHT, found.len(), |ui, range| {
        for entry in &found[range] {
            let item = &listed[entry.index];
            let on = v.open.as_ref().is_some_and(|o| o.id == entry.id);
            let picture = icons.of(ui.ctx(), item, server);
            let (band, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), item_row::ROW_TILE_HEIGHT), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &entry.name)
            });
            let mut tags = entry.tags.clone();
            if people.from(&item.id).is_some() {
                tags.push(card::TagKind::ViewOnly);
            }
            if !in_trash && (people.shared.contains(&item.id) || sent.contains(&item.name)) {
                tags.push(card::TagKind::Shared);
            }
            let who = match v.filter {
                ListFilter::SharedByMe => people.with.get(&item.id).map(String::as_str),
                ListFilter::SharedWithMe => people.from(&item.id),
                _ => None,
            };
            let row = item_row::Row {
                look: &row_look(item, picture.as_ref()),
                title: &entry.name,
                subtitle: who.filter(|w| !w.is_empty()).unwrap_or(&entry.subtitle),
                tags: &tags,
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
        let mut open = OpenItem::new(&listed[index]);
        // A trashed item shows nothing secret, so there is nothing to guard.
        open.guarded &= !in_trash;
        if v.may_leave_form() {
            v.adding = None;
            v.open = Some(open);
        }
    }
    asked
}

fn draw_pane(
    ui: &mut Ui,
    v: &mut VaultScreen,
    icons: &mut SiteIcons,
    settings: &Settings,
    server: &str,
) -> Option<VaultAsk> {
    let p = palette(ui.ctx());
    if let Some(new) = &mut v.adding {
        let saving = new.saving;
        let asked = ui.push_id("new-item", |ui| {
            if saving {
                ui.disable();
            }
            pane::draw_new(ui, &mut new.draft, &v.vault.folders, &mut v.apps)
        });
        return match asked.inner? {
            _ if saving => None,
            PaneAsk::Close => {
                v.adding = None;
                None
            }
            PaneAsk::Create(item) => {
                new.saving = true;
                Some(VaultAsk::Create(item, None))
            }
            PaneAsk::Copy(label, value) => Some(VaultAsk::Copy(label, value)),
            PaneAsk::Note(words) => Some(VaultAsk::Note(words)),
            PaneAsk::TryOut(sequence) => Some(VaultAsk::TryOut(sequence)),
            _ => None,
        };
    }
    let Some(open) = v.open.as_mut() else {
        ui.centered_and_justified(|ui| ui.label(theme::regular(t("mac.pick_item"), 15.0).color(p.text_label)));
        return None;
    };
    let (item, trashed) = {
        let trashed = v.trash.iter().flatten().find(|i| i.id == open.id).map(|i| (i, true));
        v.vault.items.iter().find(|i| i.id == open.id).map(|i| (i, false)).or(trashed)?
    };
    let picture = icons.of(ui.ctx(), item, server);
    if trashed {
        let folder = item.folder_id.as_ref().and_then(|id| v.vault.folders.iter().find(|f| f.id == *id));
        let folder = folder.map(|f| f.name.as_str());
        let asked = ui.push_id(pane::id_for(item), |ui| {
            detail::draw_out_of_vault_read(ui, item, OutOfVault::Trash, folder, picture.as_ref())
        });
        return match asked.inner {
            DetailAction::ClosePane => {
                v.open = None;
                None
            }
            DetailAction::Restore => Some(VaultAsk::Trash(TrashStep::Restore(item.id.clone()))),
            DetailAction::PurgeForever => {
                v.delete = Some(DeleteConfirmState::new(item, picture.as_ref(), DeleteKind::Forever));
                None
            }
            _ => None,
        };
    }
    if open.guarded {
        let folder = item.folder_id.as_ref().and_then(|id| v.vault.folders.iter().find(|f| f.id == *id));
        let mut ask = None;
        let mut close = false;
        ScrollArea::vertical().id_salt(("pane", &open.id)).auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(PANE_PAD)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                close = header(ui, item, folder.map(|f| f.name.as_str()), picture.as_ref());
                ui.add_space(20.0);
                let go = open.then_let_in.as_ref().map_or(t("mac.show_item"), PersonStep::label);
                if let Some(password) = guard(ui, open, go) {
                    ask = Some(VaultAsk::Check(open.id.clone(), password));
                }
            });
        });
        if close {
            v.open = None;
        }
        return ask;
    }
    share_ui::route_stray_notice(&mut v.people.pane, &item.id, ui.input(|i| i.time));
    let lines = v.people.lines(item, v.sends.history());
    let parts = PaneParts {
        folders: &v.vault.folders,
        vault: &v.vault.items,
        breaches: &mut v.breaches,
        icon: picture.as_ref(),
        settings,
        people: share_ui::people_sharing(&v.people.pane, true, item, &lines),
        trying: v.trying.is_some(),
    };
    let asked = ui.push_id(pane::id_for(item), |ui| pane::draw(ui, item, &mut open.mode, &mut open.shown, &mut v.apps, parts)).inner;
    match asked? {
        PaneAsk::Close => {
            v.open = None;
            None
        }
        PaneAsk::Copy(label, value) => Some(VaultAsk::Copy(label, value)),
        PaneAsk::Save(item) => {
            open.saving = true;
            Some(VaultAsk::Save(item))
        }
        PaneAsk::Create(item) => Some(VaultAsk::Create(item, None)),
        PaneAsk::Move(item, folder) => Some(VaultAsk::Move(item, folder)),
        PaneAsk::Delete => {
            v.delete = Some(DeleteConfirmState::new(item, picture.as_ref(), DeleteKind::ToTrash));
            None
        }
        PaneAsk::Send => {
            v.sends.compose(item);
            None
        }
        PaneAsk::AddTotp => {
            if item.login.is_some() && may_edit(item) {
                open.totp = Some(TotpForm::opening(&item.id, &item.name, totp_form::item_has_code(item)));
            }
            None
        }
        PaneAsk::Sharing(action) => {
            // Letting someone back in may want the master password first.
            open.then_let_in = v.people.press(action, item, &v.vault.items);
            open.guarded = open.then_let_in.is_some();
            None
        }
        PaneAsk::TryOut(sequence) => Some(VaultAsk::TryOut(sequence)),
        PaneAsk::Clone(draft) => {
            v.open = None;
            v.adding = Some(ItemBeingMade { draft, saving: false });
            None
        }
        PaneAsk::Icon(IconAsk::Pick) => {
            v.icon = Some(IconPick::over(item, picture.as_ref()));
            None
        }
        PaneAsk::Icon(IconAsk::Refresh) => {
            icons.refresh(ui.ctx(), item);
            None
        }
        PaneAsk::Icon(IconAsk::Write(value)) => write_icon(open, item, &value),
        PaneAsk::Folder(id) => {
            v.filter = ListFilter::Folder(id);
            v.query.clear();
            None
        }
        PaneAsk::Open(url) => Some(VaultAsk::Open(url)),
        PaneAsk::Note(words) => Some(VaultAsk::Note(words)),
    }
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

/// The password field of [`guard`].
pub fn guard_id(open: &OpenItem) -> Id {
    Id::new(("mac-guard", &open.id))
}

/// The card that asks for the master password again. What was typed, when it
/// was submitted; `go_label` is what its button does then.
pub fn guard(ui: &mut Ui, open: &mut OpenItem, go_label: &str) -> Option<Zeroizing<String>> {
    let p = palette(ui.ctx());
    let mut go = false;
    card::card(ui, tokens::R_CARD, Margin::same(20), |ui| {
        ui.label(tokens::job(tokens::ROW_TITLE, t("mac.asks_again"), p.ink));
        ui.add_space(12.0);
        let id = guard_id(open);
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
        let label = if open.checking { t("login.checking") } else { go_label };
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







/// What a copy says: "Password copied".
pub fn copied(label: &str) -> String {
    tf("detail.copied", &[("label", label)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskwarden_ui::vault_window::detail_edit::EditDraft;

    fn vault(json: serde_json::Value) -> VaultSnapshot {
        VaultSnapshot { items: serde_json::from_value(json).expect("items"), folders: vec![] }
    }

    #[test]
    fn a_sync_that_changes_the_open_item_hides_it_again_unless_it_is_being_edited() {
        let same = vault(serde_json::json!([{ "id": "a", "name": "A", "type": 1, "login": { "password": "pw" } }]));
        let mut v = VaultScreen::new(same.clone());
        v.open = Some(OpenItem::new(&same.items[0]));
        v.open.as_mut().unwrap().shown = RevealState { password: true, ..RevealState::default() };
        v.replace(same.clone());
        assert!(v.open.as_ref().unwrap().shown.password, "control: nothing changed");
        let mut changed = same.clone();
        changed.items[0].other.insert("reprompt".into(), 1.into());
        v.replace(changed.clone());
        assert!(v.open.as_ref().unwrap().guarded && !v.open.as_ref().unwrap().shown.password);
        // A form being filled in stays, whatever the server says meanwhile.
        v.open.as_mut().unwrap().mode = PaneMode::Edit(Box::new(EditDraft::from_item(&changed.items[0])));
        v.replace(same);
        assert!(matches!(v.open.as_ref().unwrap().mode, PaneMode::Edit(_)));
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
