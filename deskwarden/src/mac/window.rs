//! The window: signing in, the code a second factor asks for, and the vault.
//!
//! Locking drops everything: the items, the keys and the session. Nothing
//! secret is kept on the Mac yet, so unlocking is signing in again.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use deskwarden_core::rest::api::{preferred_second_factor, SecondFactor};
use deskwarden_core::totp;
use deskwarden_core::vault_bridge::{reprompt_protected, Folder, ItemKind, VaultItem};
use deskwarden_core::vault_cache::VaultSnapshot;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, Modifiers, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui,
};
use zeroize::{Zeroize, Zeroizing};

use crate::clip::{Clip, KEEP_FOR};
use crate::items::{self, ListEntry, ListFilter, ItemRow, RowValue};
use crate::look::{self, regular, semibold, Palette};
use crate::session::{WorkerAsk, Worker, WorkerTold};
use crate::sign_in::{server_address, Remembered};

/// The vault locks itself after this long without a key or the pointer.
pub const LOCK_AFTER: Duration = Duration::from_secs(15 * 60);

/// How often an unlocked window looks at the time, at the least. The Mac's
/// sleep does not count towards egui's own timers, so this bounds how long a
/// vault stays on screen after waking.
const LOOK_EVERY: Duration = Duration::from_secs(15);

/// How long a short message such as "Copied" stays.
const NOTICE_FOR: Duration = Duration::from_secs(4);

const ROW_HEIGHT: f32 = 52.0;
const DOTS: &str = "••••••••••••";

pub struct MacWindow {
    session: Worker,
    clip: Clip,
    remembered: Remembered,
    store: Option<PathBuf>,
    screen: MacScreen,
    last_active: SystemTime,
}

enum MacScreen {
    SignIn(SignInForm),
    Code(CodeForm),
    Vault(Box<VaultScreen>),
}

struct SignInForm {
    server: String,
    email: String,
    password: String,
    busy: bool,
    trouble: Option<String>,
    /// Put the cursor in the first empty box, once.
    focused: bool,
}

struct CodeForm {
    factors: Vec<SecondFactor>,
    chosen: Option<SecondFactor>,
    code: String,
    busy: bool,
    trouble: Option<String>,
    note: Option<String>,
    focused: bool,
}

struct VaultScreen {
    vault: VaultSnapshot,
    entries: Vec<ListEntry>,
    filter: ListFilter,
    query: String,
    open: Option<OpenItem>,
    refreshing: bool,
    notice: Option<(String, bool, SystemTime)>,
    find: bool,
}

/// The item in the right-hand pane.
struct OpenItem {
    id: String,
    rows: Vec<ItemRow>,
    /// Which rows show their secret.
    shown: Vec<bool>,
    /// It asks for the master password again, and has not had it yet.
    guarded: bool,
    password: String,
    checking: bool,
    trouble: Option<String>,
}

impl Drop for SignInForm {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl Drop for CodeForm {
    fn drop(&mut self) {
        self.code.zeroize();
    }
}

impl Drop for OpenItem {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl SignInForm {
    fn starting_with(remembered: &Remembered, trouble: Option<String>) -> Self {
        Self {
            server: remembered.server.clone(),
            email: remembered.email.clone(),
            password: String::new(),
            busy: false,
            trouble,
            focused: false,
        }
    }
}

impl OpenItem {
    fn new(item: &VaultItem) -> Self {
        let rows = items::rows(item);
        Self {
            id: item.id.clone(),
            shown: vec![false; rows.len()],
            rows,
            guarded: reprompt_protected(item),
            password: String::new(),
            checking: false,
            trouble: None,
        }
    }
}

impl VaultScreen {
    fn new(vault: VaultSnapshot) -> Self {
        Self {
            entries: items::entries(&vault),
            vault,
            filter: ListFilter::All,
            query: String::new(),
            open: None,
            refreshing: false,
            notice: None,
            find: false,
        }
    }

    /// A newer copy of the vault. The open item stays open if it is still
    /// there, and only stays revealed if nothing about it changed.
    fn replace(&mut self, vault: VaultSnapshot) {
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

    fn say(&mut self, what: impl Into<String>, is_trouble: bool) {
        self.notice = Some((what.into(), is_trouble, SystemTime::now()));
    }
}

fn find<'a>(vault: &'a VaultSnapshot, id: &str) -> Option<&'a VaultItem> {
    vault.items.iter().find(|i| i.id == id)
}

/// An item as it was read, to tell whether a newer copy differs.
fn as_json(item: &VaultItem) -> Zeroizing<String> {
    Zeroizing::new(serde_json::to_string(item).unwrap_or_default())
}

impl MacWindow {
    /// `store` is the file the server and email are remembered in; `None`
    /// remembers nothing.
    pub fn new(ctx: &egui::Context, store: Option<PathBuf>, clip: Clip) -> Self {
        look::apply(ctx);
        let remembered = store.as_deref().map_or_else(Remembered::fresh, Remembered::load);
        let waker = ctx.clone();
        Self {
            session: Worker::start(move || waker.request_repaint()),
            clip,
            screen: MacScreen::SignIn(SignInForm::starting_with(&remembered, None)),
            remembered,
            store,
            last_active: SystemTime::now(),
        }
    }

    /// Fills in the sign-in form and submits it.
    pub fn sign_in(&mut self, server: &str, email: &str, password: &str) {
        if let MacScreen::SignIn(form) = &mut self.screen {
            form.server = server.to_string();
            form.email = email.to_string();
            form.password = password.to_string();
            self.submit_sign_in();
        }
    }

    pub fn is_unlocked(&self) -> bool {
        matches!(self.screen, MacScreen::Vault(_))
    }

    /// Opens the item called `name` in the right-hand pane.
    pub fn open_item(&mut self, name: &str) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.open = v.vault.items.iter().find(|i| i.name == name).map(OpenItem::new);
        }
    }

    /// Back to the sign-in screen, with nothing left to read.
    pub fn lock(&mut self, why: Option<&str>) {
        self.session.forget();
        self.screen = MacScreen::SignIn(SignInForm::starting_with(&self.remembered, why.map(str::to_string)));
    }

    /// Answers from the worker, and the idle lock. Runs even while the window
    /// is hidden, which drawing does not.
    pub fn keep_house(&mut self, ctx: &egui::Context) {
        self.keep_house_at(ctx, SystemTime::now());
    }

    fn keep_house_at(&mut self, ctx: &egui::Context, now: SystemTime) {
        // Before this frame's own input counts: the key that wakes a Mac left
        // alone for an hour must find the vault locked.
        if self.is_unlocked() {
            match now.duration_since(self.last_active) {
                Ok(idle) if idle >= LOCK_AFTER => self.lock(Some("Locked after 15 minutes without use.")),
                Ok(_) => {}
                // The clock was set back; start counting from here.
                Err(_) => self.last_active = now,
            }
            ctx.request_repaint_after(LOOK_EVERY);
        }
        if ctx.input(|i| !i.events.is_empty()) {
            self.last_active = now;
        }
        while let Some(told) = self.session.next() {
            self.hear(told);
        }
    }

    fn hear(&mut self, told: WorkerTold) {
        match (told, &mut self.screen) {
            (WorkerTold::Unlocked(vault), _) => {
                self.last_active = SystemTime::now();
                self.screen = MacScreen::Vault(Box::new(VaultScreen::new(vault)));
            }
            (WorkerTold::SignInFailed(why), MacScreen::SignIn(form)) => {
                form.busy = false;
                form.trouble = Some(why);
            }
            // After the code was right: the challenge is spent, so start over.
            (WorkerTold::SignInFailed(why), MacScreen::Code(_)) => self.lock(Some(&why)),
            (WorkerTold::NeedsCode(factors), MacScreen::SignIn(_)) => {
                self.screen = MacScreen::Code(CodeForm {
                    chosen: preferred_second_factor(&factors).cloned(),
                    factors,
                    code: String::new(),
                    busy: false,
                    trouble: None,
                    note: None,
                    focused: false,
                });
            }
            (WorkerTold::CodeFailed(why), MacScreen::Code(form)) => {
                form.busy = false;
                form.trouble = Some(why);
            }
            (WorkerTold::CodeEmailed, MacScreen::Code(form)) => {
                form.busy = false;
                form.note = Some("Sent. It can take a minute to arrive.".into());
            }
            (WorkerTold::Refreshed(vault), MacScreen::Vault(v)) => {
                v.refreshing = false;
                v.replace(vault);
                v.say("Up to date", false);
            }
            (WorkerTold::RefreshFailed(why), MacScreen::Vault(v)) => {
                v.refreshing = false;
                v.say(why, true);
            }
            (WorkerTold::SignedOut, _) => self.lock(Some("The server signed this session out. Sign in again.")),
            (WorkerTold::Checked { item, right }, MacScreen::Vault(v)) => {
                if let Some(open) = v.open.as_mut().filter(|o| o.id == item) {
                    open.checking = false;
                    open.guarded = !right;
                    open.trouble = (!right).then(|| "That's not your master password.".to_string());
                }
            }
            (WorkerTold::CheckFailed(why), MacScreen::Vault(v)) => {
                if let Some(open) = &mut v.open {
                    open.checking = false;
                    open.trouble = Some(why);
                }
            }
            // An answer to a screen that has been left.
            _ => {}
        }
    }

    fn submit_sign_in(&mut self) {
        let MacScreen::SignIn(form) = &mut self.screen else { return };
        if form.busy {
            return;
        }
        let server = match server_address(&form.server) {
            Ok(server) => server,
            Err(refusal) => {
                form.trouble = Some(refusal.message().into());
                return;
            }
        };
        let email = form.email.trim().to_string();
        if email.is_empty() || form.password.is_empty() {
            form.trouble = Some("Enter your email and master password.".into());
            return;
        }
        form.busy = true;
        form.trouble = None;
        let password = Zeroizing::new(std::mem::take(&mut form.password));
        self.remembered.server.clone_from(&server);
        self.remembered.email.clone_from(&email);
        if let Some(Err(e)) = self.store.as_deref().map(|path| self.remembered.save(path)) {
            log::warn!("the server and email could not be remembered: {e}");
        }
        let device = self.remembered.device.clone();
        self.session.ask(WorkerAsk::SignIn { server, email, device, password });
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let p = look::palette(ui.ctx());
        match &self.screen {
            MacScreen::SignIn(_) => self.draw_sign_in(ui, &p),
            MacScreen::Code(_) => self.draw_code(ui, &p),
            MacScreen::Vault(_) => self.draw_vault(ui, &p),
        }
    }

    fn draw_sign_in(&mut self, ui: &mut Ui, p: &Palette) {
        let MacScreen::SignIn(form) = &mut self.screen else { return };
        let mut go = false;
        centered_card(ui, p, |ui| {
            title(ui, p, "Deskwarden", "Sign in to your own Bitwarden-compatible server.");
            let first = if form.server.is_empty() {
                0
            } else if form.email.is_empty() {
                1
            } else {
                2
            };
            ui.add_enabled_ui(!form.busy, |ui| {
                let boxes = [
                    labelled(ui, p, "Server", "vault.example.com", &mut form.server, false),
                    labelled(ui, p, "Email", "you@example.com", &mut form.email, false),
                    labelled(ui, p, "Master password", "", &mut form.password, true),
                ];
                if !form.focused {
                    boxes[first].request_focus();
                    form.focused = true;
                }
                go = boxes.iter().any(|b| b.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
                trouble(ui, p, form.trouble.as_deref());
                go |= primary(ui, p, if form.busy { "Signing in…" } else { "Sign in" });
            });
        });
        if go {
            self.submit_sign_in();
        }
    }

    fn draw_code(&mut self, ui: &mut Ui, p: &Palette) {
        let MacScreen::Code(form) = &mut self.screen else { return };
        let mut ask = None;
        let mut back = false;
        centered_card(ui, p, |ui| {
            let can: Vec<SecondFactor> =
                form.factors.iter().filter(|f| !matches!(f, SecondFactor::Unsupported(_))).cloned().collect();
            let Some(chosen) = form.chosen.clone() else {
                title(
                    ui,
                    p,
                    "Two-step login",
                    "This account uses Duo or a security key, which doesn't work here yet. \
                     Add an authenticator app in your web vault to sign in on this Mac.",
                );
                back = ui.button("Back").clicked();
                return;
            };
            title(ui, p, "Two-step login", &explain(&chosen));
            ui.add_enabled_ui(!form.busy, |ui| {
                if can.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
                        for factor in &can {
                            if ui.selectable_label(*factor == chosen, factor_name(factor)).clicked() {
                                form.chosen = Some(factor.clone());
                                form.code.zeroize();
                                form.trouble = None;
                                form.note = None;
                                form.focused = false;
                            }
                        }
                    });
                }
                let code = labelled(ui, p, "Code", "", &mut form.code, matches!(chosen, SecondFactor::YubiKey));
                if !form.focused {
                    code.request_focus();
                    form.focused = true;
                }
                trouble(ui, p, form.trouble.as_deref());
                if let Some(note) = &form.note {
                    ui.label(RichText::new(note).color(p.muted));
                }
                let entered = code.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let pressed = primary(ui, p, if form.busy { "Checking…" } else { "Continue" });
                if (entered || pressed) && !form.code.trim().is_empty() {
                    let code = Zeroizing::new(std::mem::take(&mut form.code));
                    ask = Some(WorkerAsk::Code { factor: chosen.clone(), code });
                }
                if matches!(chosen, SecondFactor::Email { .. }) && ui.button("Email me a code").clicked() {
                    ask = Some(WorkerAsk::EmailCode);
                }
            });
            back = ui.button("Back").clicked();
        });
        if let Some(ask) = ask {
            form.busy = true;
            form.trouble = None;
            form.note = None;
            self.session.ask(ask);
        }
        if back {
            self.lock(None);
        }
    }

    fn draw_vault(&mut self, ui: &mut Ui, p: &Palette) {
        let MacScreen::Vault(v) = &mut self.screen else { return };
        let mut lock = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L));
        v.find |= ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F));
        let mut refresh = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::R));

        egui::Panel::left("rail")
            .exact_size(186.0)
            .resizable(false)
            .frame(Frame::new().fill(look::RAIL).inner_margin(Margin::same(12)))
            .show(ui, |ui| {
                ui.label(RichText::new("Deskwarden").font(semibold(17.0)).color(Color32::WHITE));
                ui.label(RichText::new(&self.remembered.email).font(regular(12.0)).color(look::ON_RAIL));
                ui.add_space(8.0);
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    lock |= rail_row(ui, "Lock", false);
                    refresh |= rail_row(ui, if v.refreshing { "Syncing…" } else { "Sync" }, false);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                            for (label, filter) in filters(&v.vault.folders) {
                                if rail_row(ui, &label, v.filter == filter) {
                                    v.filter = filter;
                                }
                            }
                        });
                    });
                });
            });

        egui::Panel::left("list")
            .exact_size(304.0)
            .resizable(false)
            .frame(Frame::new().fill(p.list).inner_margin(Margin::same(10)))
            .show(ui, |ui| draw_list(ui, p, v));

        let mut copied = None;
        egui::CentralPanel::default().frame(Frame::new().fill(p.window).inner_margin(Margin::same(20))).show(
            ui,
            |ui| {
                draw_notice(ui, p, v);
                if v.open.is_some() {
                    copied = draw_item(ui, p, v, &self.session);
                } else {
                    let words = if v.entries.is_empty() { "Your vault is empty." } else { "Pick an item to see it." };
                    ui.centered_and_justified(|ui| ui.label(RichText::new(words).color(p.label)));
                }
            },
        );
        if let Some((label, text)) = copied {
            self.clip.copy(text);
            v.say(format!("{label} copied. It's cleared in {} seconds.", KEEP_FOR.as_secs()), false);
        }
        if refresh && !v.refreshing {
            v.refreshing = true;
            self.session.ask(WorkerAsk::Refresh);
        }
        if lock {
            self.lock(None);
        }
    }
}

impl eframe::App for MacWindow {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.keep_house(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.clip.quit();
    }
}

fn filters(folders: &[Folder]) -> Vec<(String, ListFilter)> {
    let mut all = vec![
        ("All items".to_string(), ListFilter::All),
        ("Favorites".to_string(), ListFilter::Favorites),
        ("Logins".to_string(), ListFilter::Kind(ItemKind::Login)),
        ("Cards".to_string(), ListFilter::Kind(ItemKind::Card)),
        ("Identities".to_string(), ListFilter::Kind(ItemKind::Identity)),
        ("Notes".to_string(), ListFilter::Kind(ItemKind::SecureNote)),
        ("SSH keys".to_string(), ListFilter::Kind(ItemKind::SshKey)),
    ];
    let mut folders: Vec<_> = folders.iter().filter(|f| !f.id.is_empty()).collect();
    folders.sort_by_cached_key(|f| f.name.to_lowercase());
    all.extend(folders.iter().map(|f| (f.name.clone(), ListFilter::Folder(f.id.clone()))));
    all
}

fn draw_list(ui: &mut Ui, p: &Palette, v: &mut VaultScreen) {
    let search = ui.add(
        TextEdit::singleline(&mut v.query)
            .hint_text("Search")
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 8)),
    );
    if std::mem::take(&mut v.find) {
        search.request_focus();
    }
    let found = items::matching(&v.entries, &v.filter, &v.query);
    let count = if found.len() == 1 { "1 item".to_string() } else { format!("{} items", found.len()) };
    ui.label(RichText::new(count).font(regular(12.0)).color(p.label));
    let mut picked = None;
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_HEIGHT, found.len(), |ui, range| {
        for entry in &found[range] {
            let is_open = v.open.as_ref().is_some_and(|o| o.id == entry.id);
            if list_row(ui, p, entry, is_open) {
                picked = Some(entry.id.clone());
            }
        }
    });
    if let Some(id) = picked.filter(|id| v.open.as_ref().is_none_or(|o| o.id != *id)) {
        v.open = find(&v.vault, &id).map(OpenItem::new);
    }
}

fn list_row(ui: &mut Ui, p: &Palette, entry: &ListEntry, is_open: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, is_open, &entry.name));
    let fill = if is_open {
        p.selected
    } else if response.hovered() || response.has_focus() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    let mark = egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 10.0), egui::vec2(32.0, 32.0));
    painter.rect_filled(mark, CornerRadius::same(8), p.blue);
    let initial = entry.name.chars().find(|c| c.is_alphanumeric()).map_or('•', |c| c.to_uppercase().next().unwrap_or(c));
    painter.text(mark.center(), Align2::CENTER_CENTER, initial, semibold(15.0), Color32::WHITE);
    let width = rect.right() - mark.right() - 18.0;
    for (text, font, color, y) in
        [(&entry.name, semibold(14.0), p.ink, 8.0), (&entry.subtitle, regular(12.5), p.muted, 28.0)]
    {
        let line = one_line(ui, text, font, color, width);
        painter.galley(egui::pos2(mark.right() + 10.0, rect.top() + y), line, color);
    }
    response.clicked()
}

/// `text` on one line, cut with an ellipsis where it stops fitting.
fn one_line(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.replace('\n', " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

fn rail_row(ui: &mut Ui, label: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label));
    if active || response.hovered() || response.has_focus() {
        let fill = if active { look::RAIL_ACTIVE } else { look::RAIL_ACTIVE.gamma_multiply(0.5) };
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    }
    let color = if active { Color32::WHITE } else { look::ON_RAIL };
    let line = one_line(ui, label, if active { semibold(13.5) } else { regular(13.5) }, color, rect.width() - 20.0);
    let at = egui::pos2(rect.left() + 10.0, rect.center().y - line.size().y / 2.0);
    ui.painter().galley(at, line, color);
    response.clicked()
}

fn draw_notice(ui: &mut Ui, p: &Palette, v: &mut VaultScreen) {
    let Some((text, is_trouble, since)) = &v.notice else { return };
    let age = since.elapsed().unwrap_or(NOTICE_FOR);
    // What went wrong stays up long enough to be read.
    let keep = if *is_trouble { NOTICE_FOR * 3 } else { NOTICE_FOR };
    if age >= keep {
        v.notice = None;
        return;
    }
    let color = if *is_trouble { p.error } else { p.muted };
    let font = regular(13.0);
    // Over the pane's bottom edge, so nothing moves when it comes or goes.
    let galley = ui.painter().layout(text.clone(), font, color, ui.max_rect().width());
    let at = ui.max_rect().left_bottom() - egui::vec2(0.0, galley.size().y - 12.0);
    ui.painter().galley(at, galley, color);
    ui.ctx().request_repaint_after(keep - age);
}

/// The open item. Returns what was asked to be copied, and its label.
fn draw_item(ui: &mut Ui, p: &Palette, v: &mut VaultScreen, session: &Worker) -> Option<(String, Zeroizing<String>)> {
    let open = v.open.as_mut()?;
    let entry = v.entries.iter().find(|e| e.id == open.id)?;
    let mut copied = None;
    ui.add(egui::Label::new(RichText::new(&entry.name).font(semibold(22.0))).wrap());
    let folder = entry.folder.as_ref().and_then(|id| v.vault.folders.iter().find(|f| f.id == *id));
    let about = match folder {
        Some(folder) => format!("{} in {}", entry.kind.label(), folder.name),
        None => entry.kind.label(),
    };
    ui.label(RichText::new(about).color(p.muted));
    ui.add_space(6.0);
    // Room for the notice under the card.
    let height = (ui.available_height() - 24.0).max(80.0);
    ScrollArea::vertical().id_salt(&open.id).max_height(height).auto_shrink([false, true]).show(ui, |ui| {
        if open.guarded {
            card(ui, p, |ui| draw_guard(ui, p, open, session));
            ui.add_space(8.0);
        }
        card(ui, p, |ui| {
            let guarded = open.guarded;
            let mut first = true;
            for (row, shown) in open.rows.iter().zip(&mut open.shown) {
                let is_secret = matches!(row.value, RowValue::Secret(_) | RowValue::Code(_));
                if guarded && is_secret {
                    continue;
                }
                if !std::mem::take(&mut first) {
                    ui.separator();
                }
                if let Some(text) = draw_row(ui, p, row, shown) {
                    copied = Some((row.label.clone(), text));
                }
            }
            if first {
                let words = if guarded { "Everything in this item is protected." } else { "Nothing is saved in this item." };
                ui.label(RichText::new(words).color(p.label));
            }
        });
    });
    copied
}

fn draw_guard(ui: &mut Ui, p: &Palette, open: &mut OpenItem, session: &Worker) {
    ui.label(RichText::new("This item asks for your master password again").font(semibold(14.0)));
    ui.add_enabled_ui(!open.checking, |ui| {
        let typed = labelled(ui, p, "Master password", "", &mut open.password, true);
        trouble(ui, p, open.trouble.as_deref());
        let entered = typed.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let pressed = primary(ui, p, if open.checking { "Checking…" } else { "Show" });
        if (entered || pressed) && !open.password.is_empty() {
            open.checking = true;
            open.trouble = None;
            let password = Zeroizing::new(std::mem::take(&mut open.password));
            session.ask(WorkerAsk::Check { item: open.id.clone(), password });
        }
    });
}

/// One row, and what its Copy button copies if it was pressed.
fn draw_row(ui: &mut Ui, p: &Palette, row: &ItemRow, shown: &mut bool) -> Option<Zeroizing<String>> {
    let mut copied = None;
    ui.horizontal(|ui| {
        let wide = (ui.available_width() - 150.0).max(80.0);
        ui.allocate_ui_with_layout(egui::vec2(wide, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(wide);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(&row.label).font(regular(12.0)).color(p.label));
            let text = |ui: &mut Ui, text: &str, font| {
                ui.add(egui::Label::new(RichText::new(text).font(font)).wrap());
            };
            match &row.value {
                RowValue::Plain(value) => text(ui, value, regular(14.5)),
                RowValue::Secret(value) if *shown => text(ui, value, egui::FontId::monospace(14.0)),
                RowValue::Secret(_) => text(ui, DOTS, regular(14.5)),
                RowValue::Code(auth) => {
                    let now = unix_now();
                    let left = totp::seconds_left(auth, now);
                    let code = totp::code_at(auth, now).map(|c| spaced(&c)).unwrap_or_default();
                    ui.horizontal(|ui| {
                        text(ui, &code, semibold(19.0));
                        ui.label(RichText::new(format!("{left}s")).color(p.muted));
                    });
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
                RowValue::Note(note) => {
                    ui.label(RichText::new(*note).color(p.muted));
                }
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let copy = match &row.value {
                RowValue::Note(_) => None,
                RowValue::Plain(value) => Some(Zeroizing::new(value.clone())),
                RowValue::Secret(value) => Some(value.clone()),
                RowValue::Code(auth) => totp::code_at(auth, unix_now()),
            };
            if let Some(copy) = copy {
                if ui.button("Copy").on_hover_text(format!("Copy {}", row.label)).clicked() {
                    copied = Some(copy);
                }
            }
            if matches!(row.value, RowValue::Secret(_)) && ui.button(if *shown { "Hide" } else { "Show" }).clicked() {
                *shown = !*shown;
            }
        });
    });
    copied
}

/// `123456` as `123 456`.
fn spaced(code: &str) -> Zeroizing<String> {
    let (left, right) = code.split_at(code.len() / 2);
    Zeroizing::new(format!("{left} {right}"))
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn factor_name(factor: &SecondFactor) -> &'static str {
    match factor {
        SecondFactor::Authenticator => "Authenticator app",
        SecondFactor::Email { .. } => "Email",
        SecondFactor::YubiKey => "YubiKey",
        SecondFactor::Unsupported(_) => "Not supported",
    }
}

fn explain(factor: &SecondFactor) -> String {
    match factor {
        SecondFactor::Authenticator => "Enter the 6-digit code from your authenticator app.".into(),
        SecondFactor::Email { masked: Some(to) } => format!("Enter the code emailed to {to}."),
        SecondFactor::Email { masked: None } => "Enter the code from the email.".into(),
        SecondFactor::YubiKey => "Plug in your YubiKey, click in the box and touch the key.".into(),
        SecondFactor::Unsupported(_) => String::new(),
    }
}

fn title(ui: &mut Ui, p: &Palette, heading: &str, under: &str) {
    ui.label(RichText::new(heading).font(semibold(24.0)));
    ui.label(RichText::new(under).color(p.muted));
    ui.add_space(6.0);
}

fn trouble(ui: &mut Ui, p: &Palette, what: Option<&str>) {
    if let Some(what) = what {
        ui.label(RichText::new(what).color(p.error));
    }
}

fn labelled(ui: &mut Ui, p: &Palette, label: &str, hint: &str, text: &mut String, secret: bool) -> egui::Response {
    let name = ui.label(RichText::new(label).font(semibold(13.0)).color(p.muted));
    ui.add(
        TextEdit::singleline(text)
            .password(secret)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 8)),
    )
    .labelled_by(name.id)
}

fn primary(ui: &mut Ui, p: &Palette, label: &str) -> bool {
    let width = ui.available_width();
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (state, fill) in
            [(&mut widgets.inactive, p.blue), (&mut widgets.hovered, p.blue_hover), (&mut widgets.active, p.blue_hover)]
        {
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
        }
        let text = RichText::new(label).font(semibold(14.0)).color(Color32::WHITE);
        // `add_sized` centres the label; a button's own `min_size` does not.
        ui.add_sized(egui::vec2(width, 36.0), egui::Button::new(text)).clicked()
    })
    .inner
}

fn card(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// A 380-wide card in the middle of the window.
fn centered_card(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui)) {
    egui::CentralPanel::default().frame(Frame::new().fill(p.window)).show(ui, |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.14).max(16.0));
                ui.allocate_ui_with_layout(egui::vec2(412.0, 0.0), Layout::top_down(Align::Min), |ui| {
                    card(ui, p, add);
                });
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::tests::{over, TestBoard};
    use crate::session::tests::{vault_server, PASSWORD};
    use deskwarden_core::rest::backend::fixtures;
    use deskwarden_core::test_http::MockServer;
    use egui::{Pos2, Rect, Shape};
    use std::time::Instant;

    const SIZE: egui::Vec2 = egui::vec2(1040.0, 680.0);

    struct TestWindow {
        ctx: egui::Context,
        window: MacWindow,
        board: TestBoard,
        _server: MockServer,
    }

    fn texts(shape: &Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            Shape::Vec(all) => all.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }

    impl TestWindow {
        /// A window signed in to a vault of `ciphers`.
        fn unlocked(ciphers: &[serde_json::Value]) -> Self {
            let server = vault_server(ciphers);
            let ctx = egui::Context::default();
            let board = TestBoard::default();
            let window = MacWindow::new(&ctx, None, over(&board, Duration::from_secs(60)));
            let mut run = Self { ctx, window, board, _server: server };
            run.frame(vec![]);
            let url = run._server.url();
            run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
            run.until(|w| w.is_unlocked());
            run
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                events,
                ..Default::default()
            };
            let window = &mut self.window;
            let output = self.ctx.run_ui(input, |ui| {
                window.keep_house(&ui.ctx().clone());
                window.draw(ui);
            });
            let mut out = Vec::new();
            output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
            out
        }

        fn until(&mut self, ready: impl Fn(&MacWindow) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            while !ready(&self.window) {
                assert!(Instant::now() < until, "on screen: {:?}", self.frame(vec![]));
                self.frame(vec![]);
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn sees(&mut self, text: &str) -> bool {
            self.frame(vec![]).iter().any(|(t, _)| t == text)
        }

        /// Clicks the `nth` thing that says `text`.
        fn click(&mut self, text: &str, nth: usize) {
            let on_screen = self.frame(vec![]);
            let Some((_, rect)) = on_screen.iter().filter(|(t, _)| t == text).nth(nth) else {
                panic!("no {text:?} number {nth} in {on_screen:?}")
            };
            let at = rect.center();
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        fn open_of(&self) -> &OpenItem {
            let MacScreen::Vault(v) = &self.window.screen else { panic!("locked") };
            v.open.as_ref().expect("an open item")
        }
    }

    #[test]
    fn a_password_is_dots_until_shown_and_copies_without_being_shown() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary", 0);
        assert!(run.sees("u@example.com"));
        assert!(run.sees(DOTS));
        assert!(!run.sees("p4ssw0rd"));
        // Username, then password.
        run.click("Copy", 1);
        run.board.wait_for("p4ssw0rd");
        assert!(!run.sees("p4ssw0rd"));
        run.click("Show", 0);
        assert!(run.sees("p4ssw0rd"));
    }

    #[test]
    fn locking_leaves_nothing_on_screen_and_asks_for_the_password_again() {
        let mut run = TestWindow::unlocked(&[]);
        run.click("A live item", 0);
        run.click("Lock", 0);
        assert!(!run.window.is_unlocked());
        assert!(!run.sees("A live item"));
        let MacScreen::SignIn(form) = &run.window.screen else { panic!("not the sign-in screen") };
        assert_eq!((form.email.as_str(), form.password.as_str()), (fixtures::EMAIL, ""));
    }

    #[test]
    fn an_unused_vault_locks_itself_even_if_a_key_is_what_wakes_it() {
        let mut run = TestWindow::unlocked(&[]);
        let start = run.window.last_active;
        let ctx = run.ctx.clone();
        run.window.keep_house_at(&ctx, start + LOCK_AFTER - Duration::from_secs(1));
        assert!(run.window.is_unlocked(), "control: too early to lock");
        let window = &mut run.window;
        let key = egui::RawInput { events: vec![egui::Event::Text("a".into())], ..Default::default() };
        let _ = ctx.run_ui(key, |ui| window.keep_house_at(ui.ctx(), start + LOCK_AFTER));
        assert!(!run.window.is_unlocked());
    }

    fn protected() -> serde_json::Value {
        // Reprompt 1 is what the fixture cipher carries.
        fixtures::cipher("p", "Protected", &serde_json::json!({ "reprompt": 1 }))
    }

    fn open_one() -> serde_json::Value {
        fixtures::cipher("o", "Ordinary", &serde_json::json!({ "reprompt": 0 }))
    }

    #[test]
    fn a_protected_item_gives_up_nothing_before_the_master_password() {
        let mut run = TestWindow::unlocked(&[protected(), open_one()]);
        run.click("Ordinary", 0);
        assert!(run.sees("One-time code"), "control: an ordinary item shows its code");
        run.click("Protected", 0);
        assert!(run.sees("This item asks for your master password again"));
        assert!(!run.sees("Password") && !run.sees("One-time code") && !run.sees(DOTS));
        assert!(run.open_of().guarded);

        let ask = |run: &mut TestWindow, password: &str| {
            if let MacScreen::Vault(v) = &mut run.window.screen {
                v.open.as_mut().unwrap().password = password.into();
            }
            run.click("Show", 0);
            run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.open.as_ref().is_some_and(|o| !o.checking)));
        };
        ask(&mut run, PASSWORD);
        assert!(!run.open_of().guarded);
        assert!(run.sees("Password") && run.sees("One-time code"));
        // And it asks again the next time it is opened.
        run.click("Ordinary", 0);
        run.click("Protected", 0);
        assert!(run.open_of().guarded);
    }

    #[test]
    fn a_wrong_answer_for_another_item_does_not_open_this_one() {
        let mut run = TestWindow::unlocked(&[protected(), open_one()]);
        run.window.open_item("Protected");
        run.window.hear(WorkerTold::Checked { item: "o".into(), right: true });
        assert!(run.open_of().guarded);
        run.window.hear(WorkerTold::Checked { item: "p".into(), right: false });
        assert!(run.open_of().guarded);
        assert!(run.sees("That's not your master password."));
    }

    #[test]
    fn a_sync_that_changes_the_open_item_hides_it_again() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary", 0);
        run.click("Show", 0);
        assert!(run.sees("p4ssw0rd"));
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        let same = v.vault.clone();
        v.replace(same.clone());
        assert_eq!(v.open.as_ref().map(|o| o.shown.contains(&true)), Some(true), "control: nothing changed");
        let mut changed = same.clone();
        changed.items[0].other.insert("reprompt".into(), 1.into());
        v.replace(changed);
        assert_eq!(v.open.as_ref().map(|o| o.guarded), Some(true));
        v.replace(VaultSnapshot { items: vec![], folders: vec![] });
        assert!(v.open.is_none());
    }

    #[test]
    fn a_second_factor_asks_for_its_code() {
        let mut run = TestWindow::unlocked(&[]);
        run.window.lock(None);
        run.window.hear(WorkerTold::NeedsCode(vec![
            SecondFactor::Email { masked: Some("a***@b.c".into()) },
            SecondFactor::Authenticator,
        ]));
        assert!(run.sees("Enter the 6-digit code from your authenticator app."));
        run.click("Email", 0);
        assert!(run.sees("Enter the code emailed to a***@b.c."));
        assert!(run.sees("Email me a code"));
    }

    #[test]
    fn an_account_with_only_a_security_key_is_told_what_to_do() {
        let mut run = TestWindow::unlocked(&[]);
        run.window.lock(None);
        run.window.hear(WorkerTold::NeedsCode(vec![SecondFactor::Unsupported(7)]));
        assert!(run.sees("Two-step login") && !run.sees("Continue"));
        run.click("Back", 0);
        assert!(run.sees("Sign in"));
    }

    #[test]
    fn a_refused_address_is_said_on_the_form_and_nothing_is_sent() {
        let mut run = TestWindow::unlocked(&[]);
        run.window.lock(None);
        run.window.sign_in("bitwarden.com", "a@b.c", "pw");
        let MacScreen::SignIn(form) = &run.window.screen else { panic!("not the sign-in screen") };
        assert!(!form.busy && form.trouble.as_deref().is_some_and(|t| t.contains("bitwarden.com")));
    }
}
