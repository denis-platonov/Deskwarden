//! The window: which screen is up, what the worker answered, and when the
//! vault locks itself.
//!
//! Locking drops everything: the items, the keys and the session. Unlocking is
//! signing in again, or Touch ID where the user has set it up.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::words::{t, tf};
use deskwarden_core::i18n;
use deskwarden_core::favicon;
use deskwarden_core::fill_choice::FillChoice;
use deskwarden_core::lock_reason::AwayEvent;
use deskwarden_core::look::ThemeChoice;
use deskwarden_core::record::payload::read_json;
use deskwarden_core::rest::notifications::HubListener;
use deskwarden_core::scan_history::SCAN_HISTORY_FILE_NAME;
use deskwarden_core::security_key;
use deskwarden_core::settings::{AutoLock, ClearInterval, Settings, SETTINGS_FILE_NAME};
use deskwarden_core::vault_bridge::ItemKind;
use deskwarden_ui::brand_mark;
use deskwarden_ui::breach::BreachCheck;
use deskwarden_ui::breach_scan::{self, ScanWith};
use deskwarden_ui::card_mark::{install_logo_policy, LogoPolicy};
use deskwarden_ui::kit::{select, splash, toast, tokens};
use deskwarden_ui::settings_screen::Page;
use deskwarden_ui::vault_window::detail::DetailAction;
use deskwarden_ui::vault_window::share_ui::SharingReport;
use eframe::egui::{self, Ui, ViewportCommand};
use zeroize::Zeroizing;

use crate::auth_view::{self, CodeAsk, CodeForm, KeyAsk, KeySignIn, SignInAsk, SignInForm, Spot, TouchOffer};
use crate::clip::{self, Clip};
use crate::desktop::{self, AnyApp, Call, Desktop};
use crate::dialogs::Dialogs;
use crate::fill::{self, Filler, Switch, Target};
use crate::frame;
use crate::fill_view::{self, FillAsk, FillScreen};
use crate::health_view::Health;
use crate::icons::SiteIcons;
use crate::key_page::KeyPage;
use crate::look;
use crate::panel::{self, Panel};
use crate::qr::Reader;
use crate::rehearsal::TryOut;
use crate::settings_view::{SettingsScreen, TouchNow, Who};
use crate::session::{SendDone, SendKind, SendStep, TrashStep, Worker, WorkerAsk, WorkerTold};
use crate::shared_view::SharedSends;
use crate::transfer::TransferAsk;
use crate::update::{Source, Updates};
use crate::sign_in::{server_address, Remembered};
use crate::touch::{TouchEnd, TouchId};
use crate::vault_view::{self, Sync, VaultAsk, VaultScreen};

/// How often an unlocked window looks at the time, at the least. The Mac's
/// sleep does not count towards egui's own timers, so this bounds how long a
/// vault stays on screen after waking.
const LOOK_EVERY: Duration = Duration::from_secs(15);

/// Coming back to the window reads the vault again, but not more often than
/// this: switching between two windows is not a reason to ask each time.
const SYNC_GAP: Duration = Duration::from_secs(30);

pub struct MacWindow {
    worker: Worker,
    clip: Clip,
    icons: SiteIcons,
    touch: TouchId,
    /// This sign-in was asked to set Touch ID up.
    setting_up_touch: bool,
    /// The window has just opened: ask for a finger without being told to.
    ask_for_finger: bool,
    remembered: Remembered,
    store: Option<PathBuf>,
    /// As Settings shows them, and as `settings_file` holds them.
    settings: Settings,
    settings_file: Option<PathBuf>,
    /// macOS's own languages. See [`Self::speaking`].
    languages: Vec<String>,
    screen: MacScreen,
    last_active: SystemTime,
    /// When the vault was last read, or asked for.
    last_sync: SystemTime,
    had_focus: bool,
    /// The password was taken and the vault is being read: the splash is up.
    opening: bool,
    /// A sentence for the next frame's toast.
    say: Option<String>,
    /// What went wrong, for the same.
    problem: Option<String>,
    /// See [`Self::scan_with`].
    breach_check: Option<BreachCheck>,
    /// The app's own updates. See [`Self::update_from`].
    updates: Option<Updates>,
    /// Starts hearing of changes from the server. See [`Self::listen_with`].
    listener: Option<Listener>,
    /// The connection, while the vault is open and Settings wants it.
    hub: Option<HubListener>,
    dialogs: Dialogs,
    codes: Reader,
    /// The menu bar and the rest of it. Without one, closing the window quits.
    desktop: Option<Desktop>,
    /// Quit was chosen in the menu bar, so closing is quitting.
    quitting: bool,
    /// macOS opened the app at login: it goes to the menu bar.
    starts_hidden: bool,
    /// Types into other apps, where macOS is there to do it.
    filler: Option<Filler>,
    /// A login is being chosen for another app, or will be once unlocked.
    fill: Option<FillScreen>,
    /// The window is small for it. See [`panel`].
    panel: Option<Panel>,
    /// See [`Self::asking_keys`].
    key_page: KeyPage,
    /// It is open, or was when last looked at.
    key_page_open: bool,
    /// When the window was last put out of sight, until it comes forward.
    hidden: Cell<Option<Instant>>,
}

/// How often the page that asks a security key is looked at.
const KEY_PAGE_EVERY: Duration = Duration::from_millis(200);

/// Opens a connection the server announces changes over.
pub type Listener = Box<dyn Fn() -> HubListener>;

enum MacScreen {
    SignIn(SignInForm),
    Code(CodeForm),
    ApiKey(KeySignIn),
    Vault(Box<VaultScreen>),
}

impl MacWindow {
    /// `store` is the file the server and email are remembered in, with the
    /// settings in a file beside it; `None` remembers nothing.
    pub fn new(ctx: &egui::Context, store: Option<PathBuf>, clip: Clip, touch: TouchId) -> Self {
        look::apply(ctx);
        // The form here takes a pasted key; there is no screen scan yet.
        deskwarden_ui::vault_window::detail::install_add_2fa_detail(ctx, t("mac.add_code"));
        let settings_file = store.as_ref().map(|path| path.with_file_name(SETTINGS_FILE_NAME));
        let settings = load_settings(settings_file.as_deref());
        let remembered = store.as_deref().map_or_else(Remembered::fresh, Remembered::load);
        let offer = offer(&touch, &remembered);
        let (waker, icon_waker, dialog_waker, code_waker) = (ctx.clone(), ctx.clone(), ctx.clone(), ctx.clone());
        let mut window = Self {
            worker: Worker::start(touch.clone(), crate::people::setup(store.as_deref()), move || waker.request_repaint()),
            icons: SiteIcons::start(move || icon_waker.request_repaint()),
            clip,
            screen: MacScreen::SignIn(SignInForm::starting_with(&remembered, offer, None)),
            touch,
            setting_up_touch: false,
            ask_for_finger: offer == TouchOffer::Unlock,
            remembered,
            store,
            settings,
            settings_file,
            languages: Vec::new(),
            last_active: SystemTime::now(),
            last_sync: SystemTime::now(),
            had_focus: true,
            opening: false,
            say: None,
            problem: None,
            breach_check: None,
            updates: None,
            listener: None,
            hub: None,
            dialogs: Dialogs::system(move || dialog_waker.request_repaint()),
            codes: Reader::system(move || code_waker.request_repaint()),
            desktop: None,
            quitting: false,
            starts_hidden: false,
            filler: None,
            fill: None,
            panel: None,
            key_page: KeyPage::none(),
            key_page_open: false,
            hidden: Cell::new(None),
        };
        window.obey_settings(ctx);
        window
    }

    /// The language chosen in Settings, or else the first of `languages` there
    /// is a translation for. **Only `main` says**: a window without it speaks
    /// whatever is in force, which in a test is English.
    pub fn speaking(mut self, ctx: &egui::Context, languages: Vec<String>) -> Self {
        self.languages = languages;
        self.speak(ctx);
        self
    }

    fn speak(&self, ctx: &egui::Context) {
        deskwarden_core::i18n::init(self.settings.language.as_deref(), &self.languages);
        look::use_language_fonts(ctx);
        deskwarden_ui::vault_window::detail::install_add_2fa_detail(ctx, t("mac.add_code"));
    }

    /// What a breach scan asks. **Only `main` says**: a window without it has
    /// a scan button that starts nothing, so no test and no demo asks anyone.
    pub fn scan_with(mut self, check: BreachCheck) -> Self {
        self.breach_check = Some(check);
        self
    }

    /// How the page that asks a security key is opened. **Only `main` says**:
    /// a window without it opens none.
    pub fn asking_keys(mut self, page: KeyPage) -> Self {
        self.key_page = page;
        self
    }

    /// How this app hears of changes made elsewhere. **Only `main` says**, for
    /// the same reason: a window without it only asks, on its interval.
    pub fn listen_with(mut self, listener: Listener) -> Self {
        self.listener = Some(listener);
        self
    }

    /// Where this app's updates come from. **Only `main` says**, for the same
    /// reason: a window without it neither looks nor offers to.
    pub fn update_from(mut self, source: Option<Source>) -> Self {
        self.updates = source.map(Updates::from);
        self
    }

    /// The daily look for an update, what has become of one, and making way
    /// for the new copy once it is open.
    fn follow_the_update(&mut self, ctx: &egui::Context, now: SystemTime) {
        let unlocked = self.is_unlocked();
        let Some(updates) = &mut self.updates else { return };
        if self.settings.check_for_updates {
            updates.look_if_due(now);
        }
        if updates.follow() {
            self.quit(ctx);
        } else if unlocked {
            // Said once there is a vault to say it over.
            if let Some(version) = updates.news() {
                self.say = Some(tf("prefs.update_available_status", &[("version", &version)]));
            }
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    /// Keeps the app in the menu bar when its window is closed, and answers
    /// what is asked of it there.
    pub fn on_desktop(mut self, desktop: Option<Desktop>) -> Self {
        self.starts_hidden = desktop.is_some() && desktop::opened_by_login();
        // Nobody asked to unlock anything by logging in.
        self.ask_for_finger &= !self.starts_hidden;
        self.desktop = desktop;
        self
    }

    /// Puts the settings into effect, for what does not read them as it runs.
    fn obey_settings(&mut self, ctx: &egui::Context) {
        let s = &self.settings;
        look::set_text_size(ctx, s.text_size);
        tokens::set_sidebar_style(ctx, s.sidebar_style);
        let logos = if s.use_brand_logos {
            LogoPolicy { enabled: true, dirs: std::sync::Arc::new(brand_mark::search_dirs()) }
        } else {
            LogoPolicy::off()
        };
        install_logo_policy(ctx, logos);
        favicon::set_tls_leniency_for_private_hosts(s.icons_ignore_tls_on_private_hosts);
        self.icons.set(s.fetch_icons, s.fetch_icons_direct);
        self.clip.keep_for(s.clipboard_clearing().timer.map(ClearInterval::duration));
    }

    /// Changes the settings as the Settings screen does.
    pub fn change_settings(&mut self, ctx: &egui::Context, change: impl FnOnce(&mut Settings)) {
        let spoken = self.settings.language.clone();
        change(&mut self.settings);
        if self.settings.language != spoken {
            self.speak(ctx);
        }
        self.settings_changed(ctx);
    }

    /// Settings was used: obey it, and write it down.
    fn settings_changed(&mut self, ctx: &egui::Context) {
        self.obey_settings(ctx);
        let Some(path) = &self.settings_file else { return };
        let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        if let Err(e) = folder.and_then(|()| self.settings.persist_preferences(path)) {
            log::warn!("the settings could not be saved: {e}");
            self.problem = Some(t("mac.settings_unsaved").into());
        }
    }

    /// Fills in the sign-in form and submits it.
    pub fn sign_in(&mut self, server: &str, email: &str, password: &str) {
        self.fill_in(server, email, password, false);
    }

    /// [`Self::sign_in`], setting Touch ID up as well.
    pub fn sign_in_setting_up_touch(&mut self, server: &str, email: &str, password: &str) {
        self.fill_in(server, email, password, true);
    }

    fn fill_in(&mut self, server: &str, email: &str, password: &str, set_up_touch: bool) {
        if let MacScreen::SignIn(form) = &mut self.screen {
            form.server = server.to_string();
            form.email = email.to_string();
            form.password = password.to_string();
            self.submit_sign_in(set_up_touch);
        }
    }

    /// The id of the open item, if there is one.
    pub fn screen_open(&self) -> Option<&str> {
        match &self.screen {
            MacScreen::Vault(v) => v.open.as_ref().map(|o| o.id.as_str()),
            _ => None,
        }
    }

    pub fn is_unlocked(&self) -> bool {
        matches!(self.screen, MacScreen::Vault(_))
    }

    /// Opens the item called `name` in the right-hand pane, leaving Settings
    /// for it as picking it in the list does.
    pub fn open_item(&mut self, name: &str) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.open_named(name);
        }
    }

    /// Opens the open item's edit form, as its Edit button does.
    pub fn edit_open_item(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            if let Some(open) = v.open.as_mut().filter(|o| !o.guarded) {
                if let Some(item) = v.vault.items.iter().find(|i| i.id == open.id) {
                    let draft = crate::pane::edit_draft(item);
                    open.mode = crate::pane::PaneMode::Edit(Box::new(draft));
                }
            }
        }
    }

    /// Opens an empty form for a new item, as the list's + does.
    pub fn start_new(&mut self, kind: ItemKind) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.start_new(kind);
        }
    }

    /// Shows the Trash, as the rail's row does.
    pub fn show_trash(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.look_in_trash();
            v.sync = Sync::Busy;
            self.worker.ask(WorkerAsk::Trash(TrashStep::Read));
        }
    }

    /// Asks whether to delete the open item, as its Delete does.
    pub fn ask_to_delete_open_item(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.ask_to_delete();
        }
    }

    /// Opens the add-a-code form on the open login, with `key` typed in.
    pub fn add_code_to_open_item(&mut self, key: &str) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.add_code(key);
        }
    }

    /// Shows the Shared page, as the rail's row does.
    pub fn show_shared(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.show_shared(false);
            v.sync = Sync::Busy;
            self.worker.ask(WorkerAsk::Sends(crate::session::SendStep::Read));
        }
    }

    /// Opens the import wizard, as its row in Settings does.
    pub fn open_import(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.transfer.open_wizard();
        }
    }

    /// Shows Password health, as the rail's row does.
    pub fn show_health(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.show_health();
        }
    }

    /// Opens the composer on the open item, as its Share does.
    pub fn share_open_item(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            if let Some(item) = v.open.as_ref().and_then(|o| v.vault.items.iter().find(|i| i.id == o.id)) {
                v.sends.compose(item);
            }
        }
    }

    /// Opens the same dialog where it ends, with `link` made.
    pub fn show_finished_link(&mut self, link: &str) {
        self.share_open_item();
        if let MacScreen::Vault(v) = &mut self.screen {
            if let Some(composer) = v.sends.composer.as_mut() {
                composer.summary = deskwarden_ui::vault_window::record_ui::done_summary(&composer.draft, false);
                composer.done = Some(Zeroizing::new(link.to_string()));
            }
        }
    }

    /// Opens the dialog that shares the open item with someone.
    pub fn share_open_item_with_someone(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            if let Some(item) = v.open.as_ref().and_then(|o| v.vault.items.iter().find(|i| i.id == o.id)) {
                let _ = v.people.press(DetailAction::ShareRecord, item, &v.vault.items);
            }
        }
    }

    /// Shows what is shared with this account, as the rail's row does.
    pub fn show_received(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.show_shared(true);
        }
    }

    /// Opens Settings on `page`.
    pub fn open_settings(&mut self, page: Page) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.leave_page();
            let mut screen = SettingsScreen::over(&self.settings);
            screen.page = page;
            v.settings = Some(screen);
        }
    }

    /// Types `sequence` with made-up words into a dialog, to show what it does.
    pub fn try_out(&mut self, ctx: &egui::Context, sequence: &str) {
        let MacScreen::Vault(v) = &mut self.screen else { return };
        let Some(filler) = &self.filler else {
            toast::show(ctx, t("mac.not_yet"));
            return;
        };
        if !filler.hands.allowed() {
            filler.hands.ask_to_be_allowed();
            toast::show_problem(ctx, t("mac.fill_not_allowed"));
            return;
        }
        match TryOut::of(sequence) {
            Ok(trying) => v.trying = Some(trying),
            Err(why) => toast::show_problem(ctx, why),
        }
    }

    /// The try-out on screen.
    pub fn trying(&self) -> Option<&TryOut> {
        match &self.screen {
            MacScreen::Vault(v) => v.trying.as_ref(),
            _ => None,
        }
    }

    /// Closes the try-out and the sharing dialogs, as their Close does.
    pub fn close_dialogs(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            v.trying = None;
            v.sends.composer = None;
            v.people.pane.dialog = None;
        }
    }

    /// What types into other apps.
    pub fn fill_with(mut self, filler: Option<Filler>) -> Self {
        self.filler = filler;
        self
    }

    /// Has a login chosen for `target`, after unlocking if need be.
    pub fn start_filling(&mut self, target: Target, allowed: bool) {
        if let MacScreen::SignIn(form) = &mut self.screen {
            form.why = Some(target.words("mac.fill_unlock", "mac.fill_front"));
        }
        self.fill = Some(FillScreen::over(target, allowed));
    }

    /// Out of sight, as closing the window puts it.
    pub fn hide(&self) {
        if let Some(desktop) = &self.desktop {
            desktop.hide();
            self.hidden.set(Some(Instant::now()));
        }
    }

    /// Back to the lock screen, with nothing left to read.
    pub fn lock(&mut self, why: Option<&str>) {
        if self.settings.clipboard_clearing().on_lock {
            self.clip.take_back();
        }
        if let MacScreen::Vault(v) = &self.screen {
            v.transfer.stop();
        }
        self.fill = None;
        self.worker.forget();
        self.icons.forget();
        // The process's own copy of what a scan found; this vault's goes with
        // its screen.
        breach_scan::clear();
        self.opening = false;
        self.setting_up_touch = false;
        let offer = offer(&self.touch, &self.remembered);
        self.screen = MacScreen::SignIn(SignInForm::starting_with(&self.remembered, offer, why.map(str::to_string)));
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
            // An import under way is the user's own work: no lock cuts it short.
            if matches!(&self.screen, MacScreen::Vault(v) if v.transfer.is_importing()) {
                self.last_active = now;
            }
            match now.duration_since(self.last_active) {
                Ok(idle) if self.settings.auto_lock() != AutoLock::Never && idle >= self.lock_after() => {
                    self.lock(Some(&locked_after(self.lock_after())));
                }
                Ok(_) => {}
                // The clock was set back; start counting from here.
                Err(_) => self.last_active = now,
            }
            ctx.request_repaint_after(LOOK_EVERY);
        }
        if ctx.input(|i| !i.events.is_empty()) {
            self.last_active = now;
        }
        if self.key_page_open {
            match (self.key_page.take)() {
                Some(back) => self.key_answered(back.address()),
                None => ctx.request_repaint_after(KEY_PAGE_EVERY),
            }
        }
        while let Some(told) = self.worker.next() {
            self.hear(told);
        }
        while let Some(call) = self.desktop.as_ref().and_then(Desktop::next) {
            self.answer(ctx, call, now);
        }
        self.follow_the_typing(ctx);
        let unlocked = self.is_unlocked();
        // Unlocking first has its own screen, which is not a small one.
        let wanted = self.fill.as_ref().filter(|_| unlocked).map(|screen| panel::Wanted { over: screen.target.over, tall: screen.tall });
        panel::follow(&mut self.panel, wanted, self.hidden.get(), ctx);
        self.land(ctx);
        if let Some(soon) = self.desktop.as_ref().and_then(|desktop| desktop.insist(Instant::now())) {
            ctx.request_repaint_after(soon);
        }
        // Nobody sees what a camera sees while the window is hidden.
        if self.hidden.get().is_some() {
            if let MacScreen::Vault(v) = &mut self.screen {
                if let Some(open) = &mut v.open {
                    open.scan.stop();
                }
            }
        }
        if let Some(desktop) = &mut self.desktop {
            desktop.follow(unlocked, &self.settings.shortcuts);
            // Login Items may have been changed in System Settings meanwhile.
            if !self.had_focus && ctx.input(|i| i.focused) {
                desktop.look_at_login();
            }
        }
        self.follow_the_update(ctx, now);
        self.icons.collect(ctx);
        self.sync_if_due(ctx.input(|i| i.focused), now);
        self.follow_the_server(ctx, now);
    }

    /// Reads again what the server says has changed, once a burst of it is
    /// over. The connection lives as long as the vault is open.
    fn follow_the_server(&mut self, ctx: &egui::Context, now: SystemTime) {
        let wanted = self.settings.sync_push && self.is_unlocked();
        if !wanted {
            self.hub = None;
        } else if self.hub.is_none() {
            self.hub = self.listener.as_ref().map(|listen| listen());
        }
        let (Some(hub), MacScreen::Vault(v)) = (&self.hub, &mut self.screen) else { return };
        // What cannot be read now is kept, and asked about again.
        if let Some(settle) = hub.waiting() {
            ctx.request_repaint_after(settle.max(Duration::from_millis(100)));
        }
        if v.sync == Sync::Busy {
            return;
        }
        if hub.settled(Instant::now()) {
            // The whole vault answers for each of them: the backend keeps what
            // it has while the account's revision has not moved.
            hub.take();
            v.sync = Sync::Busy;
            self.last_sync = now;
            self.worker.ask(WorkerAsk::Refresh);
            return;
        }
        // A list never read has nothing to bring up to date.
        let read = v.sends.listed.is_some();
        if read && !v.sends.may_be_read_again() {
            return;
        }
        if hub.sends_changed(Instant::now()) && read {
            v.sync = Sync::Busy;
            self.worker.ask(WorkerAsk::Sends(SendStep::Read));
        }
    }

    /// An ordinary app again after a login was chosen over a full-screen one:
    /// out of sight, and not in the middle of the typing.
    fn land(&mut self, ctx: &egui::Context) {
        let Some(desktop) = self.desktop.as_mut().filter(|desktop| desktop.floats()) else { return };
        let Some(at) = self.hidden.get().filter(|_| self.fill.is_none()) else { return };
        if self.filler.as_ref().is_some_and(Filler::is_typing) || at.elapsed() < panel::HIDES_IN {
            ctx.request_repaint_after(panel::HIDES_IN);
        } else {
            desktop.float(false);
        }
    }

    /// The page that asked a security key came back to this address.
    fn key_answered(&mut self, back: &str) {
        self.key_page_open = false;
        let MacScreen::Code(form) = &mut self.screen else { return };
        let Some(factor) = form.security_key().filter(|_| !form.busy).cloned() else { return };
        match security_key::answer(back) {
            Some(answer) => {
                (form.busy, form.trouble) = (true, None);
                self.worker.ask(WorkerAsk::Code { factor, code: Zeroizing::new(answer) });
            }
            None => form.trouble = Some(t("second_factor.err_key_unused").into()),
        }
    }

    fn answer(&mut self, ctx: &egui::Context, call: Call, now: SystemTime) {
        match call {
            Call::Open => {
                self.fill = None;
                self.come_forward(ctx, now);
            }
            Call::Back(back) => {
                self.key_answered(back.address());
                self.come_forward(ctx, now);
            }
            Call::Fill => {
                let Some(filler) = self.filler.as_ref().filter(|filler| !filler.is_typing()) else { return };
                // Looked at before this window is what is in front.
                match filler.hands.in_front() {
                    Some(target) => {
                        let allowed = filler.hands.allowed();
                        self.start_filling(target, allowed);
                    }
                    None if self.fill.is_some() => return,
                    None => self.problem = Some(t("mac.fill_no_app").into()),
                }
                self.come_forward(ctx, now);
            }
            Call::Lock if self.is_unlocked() => self.lock(None),
            Call::Sync => {
                if let MacScreen::Vault(v) = &mut self.screen {
                    if v.sync != Sync::Busy {
                        v.sync = Sync::Busy;
                        self.last_sync = now;
                        self.worker.ask(WorkerAsk::Refresh);
                    }
                }
            }
            Call::Quit => self.quit(ctx),
            Call::Away(event) => self.user_left(event),
            Call::Lock => {}
        }
    }

    fn come_forward(&mut self, ctx: &egui::Context, now: SystemTime) {
        self.last_active = now;
        self.ask_for_finger = true;
        self.hidden.set(None);
        let over = self.fill.as_ref().and_then(|screen| screen.target.over);
        if let Some(desktop) = &mut self.desktop {
            desktop.float(over.is_some_and(|place| place.is_full_screen()));
            desktop.show();
        }
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Whether the last login was typed, and whether macOS allows it yet.
    fn follow_the_typing(&mut self, ctx: &egui::Context) {
        let Some(filler) = &self.filler else { return };
        if let Some(screen) = self.fill.as_mut().filter(|screen| !screen.allowed) {
            screen.allowed = filler.hands.allowed();
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if filler.hands.switch() == Some(Switch::Asking) {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        if let Some(why) = filler.hands.trouble() {
            toast::show_problem(ctx, why);
        }
        if let Some(Err(why)) = filler.ended() {
            log::warn!("a login was not typed to its end");
            self.problem = Some(why);
            self.come_forward(ctx, SystemTime::now());
        }
    }

    fn draw_fill(&mut self, ui: &mut Ui) {
        let (Some(screen), MacScreen::Vault(v)) = (&mut self.fill, &self.screen) else { return };
        match fill_view::draw(ui, screen, v, &mut self.icons, &self.remembered.server) {
            Some(FillAsk::Cancel) => {
                self.fill = None;
                self.hide();
                ui.ctx().request_repaint();
            }
            Some(FillAsk::Allow) => {
                if let Some(filler) = &self.filler {
                    filler.hands.ask_to_be_allowed();
                }
            }
            Some(FillAsk::Check(item, password)) => self.worker.ask(WorkerAsk::Check { item, password }),
            Some(FillAsk::Keep(item)) => self.worker.ask(WorkerAsk::Keep(*item)),
            Some(FillAsk::Type(id, choice)) => self.type_out(&id, &choice),
            None => {}
        }
    }

    /// Gives the other app the front again and types into it.
    fn type_out(&mut self, id: &str, choice: &FillChoice) {
        let (Some(screen), MacScreen::Vault(v), Some(filler)) = (&mut self.fill, &self.screen, &self.filler) else {
            return;
        };
        let Some(item) = v.vault.items.iter().find(|item| item.id == id) else { return };
        match fill::plan_for(item, choice) {
            Ok(job) => {
                let target = screen.target.clone();
                self.hide();
                filler.start(target, job);
                self.fill = None;
            }
            Err(why) => {
                screen.guard = None;
                screen.trouble = Some(why);
            }
        }
    }

    /// The Mac slept or its screen was locked. By Windows' rules: each has its
    /// own switch, and neither locks a vault told never to lock itself.
    fn user_left(&mut self, event: AwayEvent) {
        let (wanted, why) = match event {
            AwayEvent::Suspending => (self.settings.lock_on_sleep, t("mac.locked_sleep")),
            AwayEvent::WorkstationLocked => (self.settings.lock_on_screen_lock, t("mac.locked_screen")),
        };
        // One still being opened counts: it would finish opening unattended.
        if wanted && self.settings.auto_lock() != AutoLock::Never && (self.is_unlocked() || self.opening) {
            self.lock(Some(why));
        }
    }

    /// The window's own close button, and Cmd+W: out of sight, and still in
    /// the menu bar and the Dock. Quit is in both menus.
    fn close_to_the_menu_bar(&mut self, ctx: &egui::Context) {
        if !self.desktop.as_ref().is_some_and(Desktop::stays) {
            return;
        }
        let choosing = matches!(&self.screen, MacScreen::Vault(v) if v.settings.as_ref().is_some_and(SettingsScreen::is_choosing_keys));
        let asked_to = ctx.input(|i| i.viewport().close_requested()) && !self.quitting;
        if asked_to {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if asked_to || !choosing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)) {
            // Closing the panel is choosing nothing.
            self.fill = None;
            self.hide();
            ctx.request_repaint();
        }
        // eframe puts the window up after drawing it once.
        if self.starts_hidden {
            if ctx.cumulative_pass_nr() > 2 {
                self.starts_hidden = false;
                self.hide();
            }
            ctx.request_repaint();
        }
    }

    /// How long the vault stays open unused, while it locks itself at all.
    fn lock_after(&self) -> Duration {
        match self.settings.auto_lock() {
            AutoLock::After(time) => time,
            AutoLock::Never => Duration::MAX,
        }
    }

    /// Reads the vault again on Settings' interval, and on coming back to the
    /// window. None of it counts as using the vault.
    fn sync_if_due(&mut self, focused: bool, now: SystemTime) {
        let had_focus = std::mem::replace(&mut self.had_focus, focused);
        let came_back = focused && !had_focus;
        let Some(every) = self.settings.sync_poll_interval() else { return };
        // The server says by itself what has changed.
        if self.hub.as_ref().is_some_and(HubListener::is_live) {
            return;
        }
        let MacScreen::Vault(v) = &mut self.screen else { return };
        // A clock set back starts the wait over.
        let Ok(waited) = now.duration_since(self.last_sync) else {
            self.last_sync = now;
            return;
        };
        if v.sync != Sync::Busy && (waited >= every || (came_back && waited >= SYNC_GAP)) {
            self.last_sync = now;
            v.sync = Sync::Busy;
            self.worker.ask(WorkerAsk::Refresh);
        }
    }

    fn hear(&mut self, told: WorkerTold) {
        match (told, &mut self.screen) {
            (WorkerTold::Opening, _) => self.opening = true,
            (WorkerTold::TouchKept(kept), _) => {
                if std::mem::take(&mut self.setting_up_touch) && !kept {
                    self.say = Some(t("mac.touch_not_set_up").into());
                }
                self.remembered.touch = kept;
                self.remember();
                if let MacScreen::SignIn(form) = &mut self.screen {
                    form.touch = offer(&self.touch, &self.remembered);
                }
            }
            (WorkerTold::TouchEnded(TouchEnd::Cancelled), MacScreen::SignIn(form)) => form.rest(),
            (WorkerTold::TouchEnded(TouchEnd::Failed), MacScreen::SignIn(form)) => {
                form.fail(Spot::Anywhere, t("mac.touch_refused"));
            }
            (WorkerTold::Unlocked(vault), _) => {
                self.opening = false;
                (self.last_active, self.last_sync) = (SystemTime::now(), SystemTime::now());
                let mut screen = VaultScreen::new(vault);
                let history = self.store.as_ref().map(|p| p.with_file_name(deskwarden_core::sent_history::SENT_HISTORY_FILE_NAME));
                screen.sends = SharedSends::with_history(history.as_deref());
                let file = self.store.as_ref().map(|p| p.with_file_name(SCAN_HISTORY_FILE_NAME));
                let with = self.breach_check.clone().map(|check| ScanWith { check, history_path: file });
                screen.health = Health::over(with);
                self.screen = MacScreen::Vault(Box::new(screen));
            }
            (WorkerTold::WrongPassword, MacScreen::SignIn(form)) => {
                let key = if form.locked { "login.err_bad_master_password" } else { "login.err_bad_credentials" };
                form.fail(Spot::Password, t(key));
            }
            (WorkerTold::WrongPassword, MacScreen::ApiKey(form)) => form.fail(true, t("login.err_bad_master_password")),
            (WorkerTold::SignInFailed(why), MacScreen::ApiKey(form)) => {
                self.opening = false;
                form.fail(false, why);
            }
            (WorkerTold::SignInFailed(why), MacScreen::SignIn(form)) => {
                self.opening = false;
                form.fail(Spot::Anywhere, why);
            }
            // After the code was right: the challenge is spent, so start over.
            (WorkerTold::SignInFailed(why), MacScreen::Code(_)) => {
                self.lock(None);
                self.opening = false;
                if let MacScreen::SignIn(form) = &mut self.screen {
                    form.fail(Spot::Anywhere, why);
                }
            }
            (WorkerTold::NeedsCode(factors), MacScreen::SignIn(_)) => {
                self.screen = MacScreen::Code(CodeForm::new(factors));
            }
            (WorkerTold::CodeFailed(why), MacScreen::Code(form)) => {
                form.busy = false;
                // A key has no code to check.
                let key = form.security_key().is_some() && why == t("mac.code_refused");
                form.trouble = Some(if key { t("second_factor.err_key_rejected").into() } else { why });
            }
            (WorkerTold::KeyPage(url), MacScreen::Code(form)) => {
                form.busy = false;
                self.key_page_open = (self.key_page.open)(&url);
                if !self.key_page_open {
                    form.trouble = Some(t("second_factor.err_key_unused").into());
                }
            }
            (WorkerTold::CodeEmailed, MacScreen::Code(form)) => {
                form.busy = false;
                form.sent = true;
            }
            (WorkerTold::Refreshed(vault), MacScreen::Vault(v)) => {
                v.sync = Sync::Done;
                v.trouble = None;
                v.replace(vault);
                // Who shares what may have changed with it.
                v.people.pane.invalidate();
            }
            (WorkerTold::People { report, vault }, MacScreen::Vault(v)) => {
                let read_only = matches!(report, SharingReport::View(_) | SharingReport::Fingerprint { .. });
                if let Some((old, new)) = v.people.hear(report) {
                    // The record came home under another id, and stays open.
                    if let Some(open) = v.open.as_mut().filter(|o| o.id == old) {
                        open.id = new;
                    }
                }
                if let Some(vault) = vault {
                    v.replace(vault);
                }
                if !read_only {
                    v.sends.read_history_again();
                }
            }
            (WorkerTold::RefreshFailed(why), MacScreen::Vault(v)) => {
                v.sync = Sync::Failed;
                v.trouble = Some(why);
            }
            (WorkerTold::SignedOut, _) => self.lock(Some(t("mac.signed_out"))),
            (WorkerTold::Checked { item, right }, MacScreen::Vault(_)) if self.fill.as_ref().is_some_and(|f| f.waits_for(&item)) => {
                let Some((open, choice)) = self.fill.as_mut().and_then(|f| f.guard.as_mut()) else { return };
                open.checking = false;
                if right {
                    let choice = choice.clone();
                    self.type_out(&item, &choice);
                } else {
                    open.trouble = Some(t("login.err_bad_master_password").to_string());
                }
            }
            (WorkerTold::Checked { item, right }, MacScreen::Vault(v)) => {
                if let Some(open) = v.open.as_mut().filter(|o| o.id == item) {
                    open.checking = false;
                    open.guarded = !right;
                    open.trouble =
                        (!right).then(|| t("login.err_bad_master_password").to_string());
                    if let Some(step) = open.then_let_in.take_if(|_| right) {
                        v.people.go(&open.id, step);
                    }
                    if right && open.then_edit {
                        if let Some(item) = v.vault.items.iter().find(|i| i.id == open.id) {
                            open.edit(item);
                        }
                    }
                }
            }
            (WorkerTold::Saved(vault), MacScreen::Vault(v)) => {
                self.say = Some(t("mac.saved").into());
                if let Some(open) = &mut v.open {
                    open.saving = false;
                    if std::mem::take(&mut open.code_write) {
                        // Only the code was written. An edit form underneath
                        // is told, or its next Save would clear it again.
                        open.totp = None;
                        let seed = vault.items.iter().find(|i| i.id == open.id).and_then(|i| i.login.as_ref());
                        let seed = seed.and_then(|l| l.totp.as_deref()).map_or("", |s| s.as_str());
                        if let crate::pane::PaneMode::Edit(draft) = &mut open.mode {
                            draft.adopt_totp(seed);
                        }
                        self.say = Some(deskwarden_ui::totp_form::saved_toast().into());
                    } else if std::mem::take(&mut open.icon_write) {
                        // Only the picture was, and the form stays as it is.
                        v.icon = None;
                    } else {
                        // The saved item is read back from the server, so the
                        // form closes on what the vault now holds.
                        open.mode = crate::pane::PaneMode::Read;
                    }
                }
                v.replace(vault);
            }
            (WorkerTold::SaveFailed(why), MacScreen::Vault(v)) => {
                // A code that was not taken stays in its form, to try again.
                if let Some(open) = &mut v.open {
                    open.saving = false;
                    open.code_write = false;
                    if let Some(pick) = v.icon.as_mut().filter(|_| std::mem::take(&mut open.icon_write)) {
                        pick.not_stored();
                    }
                    open.icon_write = false;
                }
                self.problem = Some(why);
            }
            (WorkerTold::Created { item, vault, kept_old }, MacScreen::Vault(v)) => {
                v.made(*item, vault);
                self.say = Some(t(if kept_old { "vault.import_replaced_nothing" } else { "mac.saved" }).into());
            }
            (WorkerTold::CreateFailed(why), MacScreen::Vault(v)) => self.problem = v.not_made(why),
            (WorkerTold::Received(read), MacScreen::Vault(v)) => {
                if let Some(form) = &mut v.received {
                    form.in_flight = false;
                    match read {
                        Ok(text) => form.fetched = Some(read_json(&text)),
                        Err(why) => form.failure = Some(why),
                    }
                }
            }
            (WorkerTold::Kept(vault), MacScreen::Vault(v)) => {
                v.replace(vault);
                if let Some(fill) = &mut self.fill {
                    fill.keeping = None;
                }
            }
            (WorkerTold::KeepFailed(why), MacScreen::Vault(_)) => match &mut self.fill {
                Some(fill) => {
                    fill.keeping = None;
                    fill.trouble = Some(why);
                }
                // The login was typed meanwhile, and the window is gone.
                None => self.problem = Some(why),
            },
            (WorkerTold::TrashRead { vault, trash, after, stopped }, MacScreen::Vault(v)) => {
                v.sync = Sync::Done;
                v.replace(vault);
                v.set_trash(trash);
                v.delete = None;
                v.deleting = false;
                // What was put back or deleted for good leaves the Trash, and
                // nothing else opens in its place.
                if let TrashStep::Restore(id) | TrashStep::Purge(id) = &after {
                    if v.open.as_ref().is_some_and(|o| o.id == *id) {
                        v.open = None;
                    }
                }
                self.say = match after {
                    TrashStep::Read => None,
                    TrashStep::Delete(_) => Some(t("mac.trash_moved").into()),
                    TrashStep::Restore(_) => Some(t("mac.trash_restored").into()),
                    TrashStep::Purge(_) => Some(t("mac.trash_purged").into()),
                    TrashStep::Empty(_) if stopped => Some(t("trash.empty_failed").into()),
                    TrashStep::Empty(_) => Some(deskwarden_ui::vault_window::trash_modal::emptied_toast().into()),
                };
            }
            (WorkerTold::Exported(to, went), MacScreen::Vault(v)) => v.transfer.exported(&to, went),
            (WorkerTold::Sends { done, sends }, MacScreen::Vault(v)) => {
                v.sync = Sync::Done;
                v.sends.listed(sends);
                match done {
                    SendDone::Read => {}
                    SendDone::Created(made) => {
                        // "Create & copy link": the link carries the Send's
                        // key, so it goes under the same clearing as a password.
                        self.clip.copy(Zeroizing::new(made.access_url.clone()));
                        self.say = Some(deskwarden_ui::vault_window::send_ui::link_copied_toast().into());
                        v.sends.created(&made);
                    }
                    SendDone::Revoked(id) => v.sends.revoked(&id),
                    SendDone::Extended(_) => self.say = Some(t("mac.send_extended").into()),
                }
            }
            (WorkerTold::SendFailed { step, error }, MacScreen::Vault(v)) => {
                v.sync = Sync::Done;
                let why = error.user_message().to_string();
                if step == SendKind::Read {
                    v.sends.listed(Err(error));
                } else {
                    v.sends.refused(step == SendKind::Create, &why);
                    if step == SendKind::Create {
                        self.problem = Some(why);
                    }
                }
            }
            (WorkerTold::TrashFailed { after, why }, MacScreen::Vault(v)) => {
                v.sync = Sync::Done;
                v.deleting = false;
                match (&mut v.delete, after) {
                    (Some(asking), TrashStep::Delete(_) | TrashStep::Purge(_)) => asking.error = Some(why),
                    _ => self.problem = Some(why),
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

    fn remember(&self) {
        if let Some(Err(e)) = self.store.as_deref().map(|path| self.remembered.save(path)) {
            log::warn!("the server and email could not be remembered: {e}");
        }
    }

    fn unlock_with_touch(&mut self) {
        let MacScreen::SignIn(form) = &mut self.screen else { return };
        if form.busy || !form.locked || form.touch != TouchOffer::Unlock {
            return;
        }
        form.busy = true;
        form.trouble = None;
        let Remembered { server, email, device, .. } = self.remembered.clone();
        self.worker.ask(WorkerAsk::Touch { server, email, device });
    }

    /// `set_up_touch` also leaves a login for Touch ID, as does having set it
    /// up before for this account.
    fn submit_sign_in(&mut self, set_up_touch: bool) {
        let MacScreen::SignIn(form) = &mut self.screen else { return };
        if form.busy {
            return;
        }
        if !form.email.trim().is_empty() && form.password.is_empty() {
            return form.fail(Spot::Password, t("login.enter_password"));
        }
        let Some((server, email)) = account_in(form) else { return };
        form.busy = true;
        form.trouble = None;
        let password = Zeroizing::new(std::mem::take(&mut form.password));
        self.remembered.signing_in(&server, &email);
        self.remember();
        self.setting_up_touch = set_up_touch;
        let keep = set_up_touch || self.remembered.touch;
        let device = self.remembered.device.clone();
        self.worker.ask(WorkerAsk::SignIn { server, email, device, password, keep });
    }

    /// Leaves the form for the API key's, which needs the same account.
    fn ask_for_api_key(&mut self) {
        let MacScreen::SignIn(form) = &mut self.screen else { return };
        if let Some((server, email)) = account_in(form) {
            self.screen = MacScreen::ApiKey(KeySignIn::of(server, email));
        }
    }

    fn submit_api_key(&mut self) {
        let MacScreen::ApiKey(form) = &mut self.screen else { return };
        (form.busy, form.trouble) = (true, None);
        let (server, email) = (form.server.clone(), form.email.clone());
        let id = form.id.trim().to_string();
        let secret = Zeroizing::new(form.secret.trim().to_string());
        let password = Zeroizing::new(form.password.clone());
        self.remembered.signing_in(&server, &email);
        self.remember();
        let device = self.remembered.device.clone();
        self.worker.ask(WorkerAsk::ApiKey { server, email, device, id, secret, password });
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        look::follow_theme(ui.ctx(), self.settings.theme);
        let full = ui.max_rect();
        if let Some(words) = self.say.take() {
            toast::show(ui.ctx(), words);
        }
        if let Some(words) = self.problem.take() {
            toast::show_problem(ui.ctx(), words);
        }
        select::protect_copies(ui.ctx(), clip::copy_selected);
        match &mut self.screen {
            MacScreen::Vault(_) if self.fill.is_some() => self.draw_fill(ui),
            MacScreen::SignIn(form) => {
                match auth_view::sign_in(ui, form) {
                    Some(SignInAsk::Submit) => self.submit_sign_in(false),
                    Some(SignInAsk::SubmitAndSetUpTouch) => self.submit_sign_in(true),
                    Some(SignInAsk::Touch) => self.unlock_with_touch(),
                    Some(SignInAsk::ApiKey) => self.ask_for_api_key(),
                    Some(SignInAsk::TouchOff) => self.worker.ask(WorkerAsk::TouchOff),
                    None if self.ask_for_finger => self.unlock_with_touch(),
                    None => {}
                }
                self.ask_for_finger = false;
            }
            MacScreen::Code(form) => {
                let ask = auth_view::code(ui, form);
                match ask {
                    Some(CodeAsk::Back) => self.lock(None),
                    // Who is signing in was remembered on the way here.
                    Some(CodeAsk::ApiKey) => {
                        self.worker.forget();
                        let Remembered { server, email, .. } = self.remembered.clone();
                        self.screen = MacScreen::ApiKey(KeySignIn::of(server, email));
                    }
                    Some(CodeAsk::SendEmail) => {
                        (form.busy, form.trouble, form.sent) = (true, None, false);
                        self.worker.ask(WorkerAsk::EmailCode);
                    }
                    Some(CodeAsk::KeyPage) => {
                        (form.busy, form.trouble) = (true, None);
                        self.worker.ask(WorkerAsk::KeyPage);
                    }
                    Some(CodeAsk::Submit(factor)) => {
                        (form.busy, form.trouble) = (true, None);
                        let code = Zeroizing::new(std::mem::take(&mut form.code));
                        self.worker.ask(WorkerAsk::Code { factor, code });
                    }
                    None => {}
                }
            }
            MacScreen::ApiKey(form) => match auth_view::api_key(ui, form) {
                Some(KeyAsk::Back) => self.lock(None),
                Some(KeyAsk::Submit) => self.submit_api_key(),
                None => {}
            },
            MacScreen::Vault(v) => {
                let Remembered { email, server, .. } = &self.remembered;
                let touch = match (self.touch.ready(), self.remembered.touch) {
                    (_, true) => TouchNow::On,
                    (true, false) => TouchNow::Off,
                    (false, false) => TouchNow::Missing,
                };
                let before = self.settings.clone();
                let (at_login, works) = self.desktop.as_ref().map_or((None, [true; AnyApp::COUNT]), |d| (d.at_login, d.works));
                let update = self.updates.as_ref().map(Updates::stage);
                let fill = self.filler.as_ref().and_then(|filler| filler.hands.switch());
                let who = Who { email, server, touch, at_login, works, update, languages: &self.languages, fill };
                let asked = vault_view::draw(ui, v, &mut self.icons, &mut self.settings, &who);
                match asked {
                    Some(VaultAsk::Lock) => self.lock(None),
                    Some(VaultAsk::TouchOff) => self.worker.ask(WorkerAsk::TouchOff),
                    Some(VaultAsk::AtLogin(on)) => {
                        if let Some(words) = self.desktop.as_mut().and_then(|d| d.open_at_login(on)) {
                            toast::show(ui.ctx(), words);
                        }
                    }
                    Some(VaultAsk::Fill(on)) => {
                        if let Some(filler) = &self.filler {
                            if on {
                                filler.hands.ask_to_be_allowed();
                            } else {
                                filler.hands.turn_off();
                            }
                        }
                    }
                    Some(VaultAsk::Refresh) => {
                        v.sync = Sync::Busy;
                        self.last_sync = SystemTime::now();
                        self.worker.ask(WorkerAsk::Refresh);
                    }
                    Some(VaultAsk::Copy(label, value)) => {
                        self.clip.copy(value);
                        toast::show(ui.ctx(), vault_view::copied(&label));
                    }
                    Some(VaultAsk::Check(item, password)) => self.worker.ask(WorkerAsk::Check { item, password }),
                    Some(VaultAsk::Create(item, replaces)) => self.worker.ask(WorkerAsk::Create(item, replaces)),
                    Some(VaultAsk::Receive(link)) => self.worker.ask(WorkerAsk::Receive(link)),
                    Some(VaultAsk::Save(item)) => self.worker.ask(WorkerAsk::Save(item)),
                    Some(VaultAsk::Move(item, folder)) => self.worker.ask(WorkerAsk::Move(item, folder)),
                    Some(VaultAsk::PickIcon) => {
                        if let Some(pick) = &mut v.icon {
                            pick.ask_for_file(&self.dialogs);
                        }
                    }
                    Some(VaultAsk::PickExport) => v.transfer.ask_where_to_export(&self.dialogs),
                    Some(VaultAsk::Scan(look)) => {
                        if let Some(open) = &mut v.open {
                            open.scan.start(look, &self.codes, &self.dialogs);
                        }
                    }
                    Some(VaultAsk::Sends(step)) => {
                        v.sync = Sync::Busy;
                        self.worker.ask(WorkerAsk::Sends(step));
                    }
                    Some(VaultAsk::CopyLink(link)) => {
                        self.clip.copy(link);
                        toast::show(ui.ctx(), deskwarden_ui::vault_window::send_ui::link_copied_toast());
                    }
                    Some(VaultAsk::Trash(step)) => {
                        v.sync = Sync::Busy;
                        self.worker.ask(WorkerAsk::Trash(step));
                    }
                    Some(VaultAsk::Update) => {
                        if let Some(updates) = &mut self.updates {
                            updates.go_on(SystemTime::now());
                        }
                    }
                    Some(VaultAsk::Open(url)) => crate::pane::open_in_browser(&url),
                    Some(VaultAsk::Note(words)) => toast::show(ui.ctx(), words),
                    Some(VaultAsk::TryOut(sequence)) => self.try_out(ui.ctx(), &sequence),
                    None => {}
                }
                if let MacScreen::Vault(v) = &mut self.screen {
                    for step in v.people.take_steps() {
                        self.worker.ask(WorkerAsk::People(step));
                    }
                    match v.transfer.draw(ui.ctx(), &v.vault.items, &self.dialogs) {
                        Some(TransferAsk::Import(job)) => self.worker.ask(WorkerAsk::Import(job)),
                        Some(TransferAsk::Export(to)) => {
                            let app_folder = self.store.as_deref().and_then(Path::parent).map(Path::to_path_buf);
                            self.worker.ask(WorkerAsk::Export(to, app_folder));
                        }
                        Some(TransferAsk::SeeItems) => v.show_all(),
                        None => {}
                    }
                    if let (Some(trying), Some(filler)) = (&mut v.trying, &self.filler) {
                        if !trying.draw(ui.ctx(), filler) {
                            v.trying = None;
                        }
                    }
                }
                if self.settings != before {
                    self.settings_changed(ui.ctx());
                }
            }
        }
        // Over whatever is drawn: shown while the vault opens, then faded.
        splash::host(ui.ctx(), full, self.opening, false);
        if crate::ON_LINUX {
            frame::draw(ui.ctx(), self.fill.is_some(), self.opening);
        }
    }
}

/// What `file` holds. Where nothing has been chosen yet, the theme is macOS's
/// own.
fn load_settings(file: Option<&Path>) -> Settings {
    match file.filter(|path| path.exists()) {
        Some(path) => Settings::load(path),
        None => Settings { theme: ThemeChoice::System, ..Settings::default() },
    }
}

/// The server and email the form names, or none once it has said what is
/// wrong with them.
fn account_in(form: &mut SignInForm) -> Option<(String, String)> {
    let email = form.email.trim().to_string();
    if email.is_empty() {
        form.fail(Spot::Email, t("login.enter_email"));
        return None;
    }
    match server_address(form.address()) {
        Ok(server) => Some((server, email)),
        Err(refusal) => {
            form.fail(Spot::Server, refusal.message());
            None
        }
    }
}

fn locked_after(time: Duration) -> String {
    i18n::tn("auth.locked_idle", time.as_secs() / 60, &[])
}

/// Unlocking with Touch ID needs a finger to ask for, an account it was set up
/// for, and the login that was kept then.
fn offer(touch: &TouchId, remembered: &Remembered) -> TouchOffer {
    match (touch.ready(), remembered.touch && touch.holds_a_login()) {
        (false, _) => TouchOffer::No,
        (true, false) => TouchOffer::SetUp,
        (true, true) => TouchOffer::Unlock,
    }
}

impl eframe::App for MacWindow {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        frame::let_go(ctx, input);
        if let Some(desktop) = &self.desktop {
            desktop.focus(input);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.keep_house(ctx);
        self.close_to_the_menu_bar(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if self.settings.clipboard_clearing().on_quit {
            self.clip.take_back();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::people::PersonStep;
    use serde_json::json;
    use crate::vault_view::OpenItem;
    use crate::clip::tests::{over, TestBoard};
    use crate::session::tests::{vault_server, PASSWORD};
    use deskwarden_core::at_rest::TEST_AT_REST;
    use deskwarden_core::test_scratch::ScratchDir;
    use crate::words::t;
    use deskwarden_core::rest::api::SecondFactor;
    use deskwarden_core::rest::backend::fixtures;
    use deskwarden_core::rest::notifications;
    use deskwarden_core::test_http::MockServer;
    use deskwarden_core::vault_cache::VaultSnapshot;
    use deskwarden_ui::vault_window::detail::TotpState;
    use deskwarden_ui::vault_window::detail_edit::{app_sequence_rehearse, sequence_edit_button, AppMatchDraft};
    use deskwarden_ui::item_icon;
    use deskwarden_ui::vault_window::{icon_modal, item_list, record_ui, sequence_builder, share_ui};
    use crate::icon_pick::IconPick;
    use crate::key_page::Returned;
    use crate::pane::{PaneAsk, PaneMode};
    use egui::{Modifiers, Pos2, Rect, Shape};
    use crate::camera::{CameraNews, CameraPicture, CameraFeed, Refusal};
    use crate::update::Stage;

    const SIZE: egui::Vec2 = egui::vec2(1280.0, 820.0);

    struct TestWindow {
        ctx: egui::Context,
        window: MacWindow,
        board: TestBoard,
        /// The window's, and what it asked of macOS.
        size: egui::Vec2,
        said: Vec<ViewportCommand>,
        /// Seconds, a tenth more each frame.
        time: f64,
        /// How long the last frame may stand before the next is wanted.
        rest: Duration,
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
        fn locked(ciphers: &[serde_json::Value]) -> Self {
            Self::locked_with(ciphers, TouchId::system(None), None)
        }

        fn locked_with(ciphers: &[serde_json::Value], touch: TouchId, store: Option<PathBuf>) -> Self {
            let server = vault_server(ciphers);
            let ctx = egui::Context::default();
            let board = TestBoard::default();
            let window = MacWindow::new(&ctx, store, over(&board, Duration::from_secs(60)), touch);
            let mut run = Self { ctx, window, board, size: SIZE, said: Vec::new(), time: 0.0, rest: Duration::ZERO, _server: server };
            run.settle();
            run
        }

        /// A window signed in to a vault of `ciphers`.
        fn unlocked(ciphers: &[serde_json::Value]) -> Self {
            let mut run = Self::locked(ciphers);
            let url = run._server.url();
            run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
            run.until(|w| w.is_unlocked());
            run
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
            self.time += 0.1;
            let input = egui::RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            };
            let window = &mut self.window;
            let output = self.ctx.run_ui(input, |ui| {
                window.keep_house(&ui.ctx().clone());
                window.draw(ui);
            });
            let asked = output.viewport_output.values().flat_map(|view| view.commands.iter().cloned());
            self.said.extend(asked);
            self.rest = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            let mut out = Vec::new();
            output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
            out
        }

        /// Lets the design's entrances finish.
        fn settle(&mut self) {
            (0..8).for_each(|_| drop(self.frame(vec![])));
        }

        fn tell(&mut self, told: WorkerTold) {
            self.window.hear(told);
            self.settle();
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

        /// Where the last thing that says `text` is: the rightmost pane wins.
        fn place(&mut self, text: &str) -> Rect {
            let on_screen = self.frame(vec![]);
            let found = on_screen.iter().rev().find(|(t, _)| t == text);
            found.unwrap_or_else(|| panic!("no {text:?} in {on_screen:?}")).1
        }

        fn click_at(&mut self, at: Pos2) {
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

        /// Scrolls whatever is under `at` all the way down.
        fn scroll_down(&mut self, at: Pos2) {
            self.scroll(at, 5000.0);
        }

        fn scroll(&mut self, at: Pos2, by: f32) {
            self.frame(vec![egui::Event::PointerMoved(at)]);
            let wheel = egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -by),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::default(),
            };
            self.frame(vec![wheel]);
            self.settle();
        }

        /// Scrolls the open item until `text` can be clicked.
        fn scroll_to(&mut self, text: &str) {
            let pane = Pos2::new(self.size.x - 200.0, self.size.y / 2.0);
            for _ in 0..40 {
                let seen = self.frame(vec![]);
                if seen.iter().any(|(t, at)| t == text && at.top() > 160.0 && at.bottom() < self.size.y - 80.0) {
                    return;
                }
                self.scroll(pane, 150.0);
            }
            panic!("never came to {text:?}");
        }

        fn click(&mut self, text: &str) {
            let at = self.place(text).center();
            self.click_at(at);
        }

        fn open_of(&self) -> &OpenItem {
            let MacScreen::Vault(v) = &self.window.screen else { panic!("locked") };
            v.open.as_ref().expect("an open item")
        }
    }

    fn protected() -> serde_json::Value {
        fixtures::cipher("p", "Protected", &serde_json::json!({ "reprompt": 1 }))
    }

    fn open_one() -> serde_json::Value {
        fixtures::cipher("o", "Ordinary", &serde_json::json!({ "reprompt": 0 }))
    }

    /// A window nobody sees is drawn as fast as it asks to be, so one screen
    /// that never stops asking keeps a whole core busy for days.
    #[test]
    fn a_screen_left_alone_stops_asking_to_be_drawn() {
        fn calm(run: &mut TestWindow, what: &str) -> Option<String> {
            (0..60).for_each(|_| drop(run.frame(vec![])));
            // Ten seconds on a display of 120 frames a second. A text cursor blinks.
            let (until, mut frames) = (run.time + 10.0, 0);
            while run.time < until && frames < 100 {
                run.frame(vec![]);
                frames += 1;
                run.time += run.rest.min(Duration::from_secs(10)).as_secs_f64().max(1.0 / 120.0) - 0.1;
            }
            (frames >= 100).then(|| format!("{what}: {:?}", run.ctx.repaint_causes()))
        }
        let mut busy = Vec::new();
        let mut run = TestWindow::locked(&[open_one(), protected()]);
        busy.extend(calm(&mut run, "sign-in"));
        run.window.hide();
        busy.extend(calm(&mut run, "sign-in, hidden"));
        let mut run = TestWindow::unlocked(&[open_one(), protected()]);
        busy.extend(calm(&mut run, "vault"));
        run.click("Ordinary");
        busy.extend(calm(&mut run, "item"));
        for &page in crate::settings_view::pages() {
            run.window.open_settings(page);
            busy.extend(calm(&mut run, page.label()));
        }
        run.window.lock(Some("why"));
        busy.extend(calm(&mut run, "locked"));
        for size in [egui::vec2(900.0, 600.0), egui::vec2(1440.0, 870.0), egui::vec2(1470.5, 923.5)] {
            run.size = size;
            busy.extend(calm(&mut run, &format!("locked at {size}")));
        }
        assert!(busy.is_empty(), "{busy:#?}");
    }

    #[test]
    fn a_password_is_dots_until_shown_and_copies_without_being_shown() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary");
        assert!(run.sees("u@example.com"), "the shared screen shows the username");
        assert!(!run.sees("p4ssw0rd"));
        // The whole row copies, as on Windows.
        run.click(t("field.password"));
        run.board.wait_for("p4ssw0rd");
        assert!(!run.sees("p4ssw0rd"));
        if let MacScreen::Vault(v) = &mut run.window.screen {
            v.open.as_mut().unwrap().shown.password = true;
        }
        assert!(run.sees("p4ssw0rd"));
    }

    #[test]
    fn edit_opens_the_shared_form_and_a_save_closes_it_on_the_servers_copy() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary");
        run.click(t("detail.edit"));
        assert!(matches!(run.open_of().mode, crate::pane::PaneMode::Edit(_)), "Edit did not open the form");
        let MacScreen::Vault(v) = &run.window.screen else { panic!("locked") };
        let vault = v.vault.clone();
        run.tell(WorkerTold::Saved(vault));
        assert!(matches!(run.open_of().mode, crate::pane::PaneMode::Read));
        assert!(run.sees("Saved"));
    }

    #[test]
    fn a_protected_item_shows_neither_screen_before_the_master_password() {
        let mut run = TestWindow::unlocked(&[protected()]);
        run.click("Protected");
        assert!(run.sees("This item asks for your vault password again"));
        assert!(!run.sees(t("detail.edit")), "the shared screen, and its Edit, are behind the password");
        // The list shows every username, as on Windows; the pane shows no row.
        assert!(!run.sees(t("field.password")));
    }

    #[test]
    fn locking_leaves_nothing_on_screen_and_asks_for_the_password_again() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary");
        run.click(t("sidebar.lock"));
        assert!(!run.window.is_unlocked() && !run.sees("Ordinary"));
        assert!(run.sees(t("auth.lock_sub")) && run.sees(fixtures::EMAIL));
        let MacScreen::SignIn(form) = &run.window.screen else { panic!("not the lock screen") };
        assert!(form.password.is_empty());
        // "Not you?" leads to the whole form.
        run.click(t("auth.not_you"));
        assert!(run.sees(t("login.sign_in_subtitle")) && !run.sees(fixtures::EMAIL));
    }

    #[test]
    fn an_unused_vault_locks_itself_even_if_a_key_is_what_wakes_it() {
        let mut run = TestWindow::unlocked(&[]);
        let start = run.window.last_active;
        let ctx = run.ctx.clone();
        let after = run.window.lock_after();
        assert_eq!(after, Duration::from_secs(15 * 60));
        run.window.keep_house_at(&ctx, start + after - Duration::from_secs(1));
        assert!(run.window.is_unlocked(), "control: too early to lock");
        let window = &mut run.window;
        let key = egui::RawInput { events: vec![egui::Event::Text("a".into())], ..Default::default() };
        let _ = ctx.run_ui(key, |ui| window.keep_house_at(ui.ctx(), start + after));
        assert!(!run.window.is_unlocked());
    }

    #[test]
    fn a_protected_item_gives_up_nothing_before_the_master_password() {
        let mut run = TestWindow::unlocked(&[protected(), open_one()]);
        let code = t("detail.totp_heading");
        run.click("Ordinary");
        assert!(run.sees(t("field.password")), "control: an ordinary item shows its password row");
        run.click("Protected");
        assert!(run.sees("This item asks for your vault password again"));
        assert!(!run.sees(t("field.password")) && !run.sees(code));
        assert!(run.open_of().guarded);

        if let MacScreen::Vault(v) = &mut run.window.screen {
            v.open.as_mut().unwrap().password = PASSWORD.into();
        }
        run.click("Show this item");
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.open.as_ref().is_some_and(|o| !o.checking)));
        assert!(!run.open_of().guarded);
        assert!(run.sees(t("field.password")));
        // And it asks again the next time it is opened.
        run.click("Ordinary");
        run.click("Protected");
        assert!(run.open_of().guarded);
    }

    #[test]
    fn a_wrong_answer_or_one_for_another_item_does_not_open_this_one() {
        let mut run = TestWindow::unlocked(&[protected(), open_one()]);
        run.window.open_item("Protected");
        run.window.hear(WorkerTold::Checked { item: "o".into(), right: true });
        assert!(run.open_of().guarded);
        run.window.hear(WorkerTold::Checked { item: "p".into(), right: false });
        assert!(run.open_of().guarded);
        assert!(run.sees(t("login.err_bad_master_password")));
    }

    #[test]
    fn a_second_factor_asks_for_its_code_and_offers_the_other_method() {
        let mut run = TestWindow::locked(&[]);
        run.tell(WorkerTold::NeedsCode(vec![
            SecondFactor::Email { masked: Some("a***@b.c".into()) },
            SecondFactor::Authenticator,
        ]));
        assert!(run.sees(t("second_factor.heading_code")) && !run.sees(t("second_factor.send_code")));
        run.click(t("second_factor.other_method"));
        assert!(run.sees(t("second_factor.send_code")));
        run.click(t("second_factor.continue"));
        assert!(run.sees(t("second_factor.short_code")));
    }

    #[test]
    fn a_security_key_is_asked_on_the_servers_page() {
        let mut run = TestWindow::locked(&[]);
        let key = SecondFactor::SecurityKey { options: "{}".into() };
        run.tell(WorkerTold::NeedsCode(vec![SecondFactor::Authenticator, key]));
        assert!(run.sees(t("second_factor.heading_security_key")) && !run.sees(t("second_factor.heading_code")));
        let form = |run: &TestWindow| match &run.window.screen {
            MacScreen::Code(form) => (form.busy, form.trouble.clone()),
            _ => panic!("not the second step"),
        };
        run.click(t("second_factor.continue"));
        assert_eq!(form(&run), (true, None));

        // A page that cannot be opened, one that is closed, and a stray link.
        let unused = Some(t("second_factor.err_key_unused").to_string());
        run.tell(WorkerTold::KeyPage("https://vault.example.com/page".into()));
        assert_eq!(form(&run), (false, unused.clone()));
        run.window.key_page = KeyPage { open: |url| url == "https://vault.example.com/page", take: || Some(Returned::to(String::new())) };
        run.click(t("second_factor.continue"));
        run.tell(WorkerTold::KeyPage("https://vault.example.com/page".into()));
        assert_eq!((form(&run), run.window.key_page_open), ((false, unused.clone()), false));
        let ctx = run.ctx.clone();
        run.window.answer(&ctx, Call::Back(Returned::to("bitwarden://webauthn-callback?data=%7B%7D".into())), SystemTime::now());
        assert_eq!(form(&run), (false, unused));

        let answer = "bitwarden://webauthn-callback?data=%7B%22response%22%3A%7B%22signature%22%3A%22AQ%22%7D%7D";
        run.window.answer(&ctx, Call::Back(Returned::to(answer.into())), SystemTime::now());
        assert_eq!(form(&run), (true, None));
        run.tell(WorkerTold::CodeFailed(t("mac.code_refused").into()));
        assert_eq!(form(&run), (false, Some(t("second_factor.err_key_rejected").into())));

        run.click(t("second_factor.other_method"));
        assert!(run.sees(t("second_factor.heading_code")));
        run.window.answer(&ctx, Call::Back(Returned::to(answer.into())), SystemTime::now());
        assert_eq!(form(&run), (false, None), "an answer nobody asked for");
    }

    #[test]
    fn an_account_with_only_a_security_key_is_told_what_to_do() {
        let mut run = TestWindow::locked(&[]);
        run.tell(WorkerTold::NeedsCode(vec![SecondFactor::Unsupported(7)]));
        assert!(run.sees(t("second_factor.title_generic")) && !run.sees(t("second_factor.continue")));
        run.click(t("second_factor.back"));
        run.settle();
        assert!(run.sees(t("login.sign_in_subtitle")));
    }

    #[test]
    fn the_sign_in_screen_is_the_designs_and_a_cloud_account_is_told_why_not() {
        let mut run = TestWindow::locked(&[]);
        for words in [deskwarden_ui::kit::auth::headline(), t("auth.brand_foot"), t("login.email_label"), t("login.server_self_hosted")] {
            assert!(run.sees(words), "{words}");
        }
        run.click("bitwarden.com");
        let why = crate::sign_in::AddressRefusal::BitwardenCloud.message();
        assert!(run.frame(vec![]).iter().any(|(t, _)| t == why));
        run.window.sign_in("vault.example.com", "a@b.c", "pw");
        let MacScreen::SignIn(form) = &run.window.screen else { panic!("not the sign-in screen") };
        assert!(!form.busy, "nothing may be sent to a cloud address");
    }

    #[test]
    fn the_splash_covers_the_wait_and_fades_into_the_vault() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.window.lock(None);
        run.settle();
        let opening = deskwarden_ui::kit::splash::opening();
        assert!(!run.sees(opening), "control: no splash on the lock screen");
        run.tell(WorkerTold::Opening);
        assert!(run.sees(opening));
        let vault = VaultSnapshot { items: vec![], folders: vec![] };
        run.window.hear(WorkerTold::Unlocked(vault));
        assert!(run.sees(opening), "it fades rather than vanishing");
        run.settle();
        assert!(!run.sees(opening) && run.sees(t("sidebar.lock")));
    }

    /// The API key form, filled in, for the fixture account.
    fn key_form(run: &mut TestWindow, password: &str) {
        let server = run._server.url();
        let mut form = KeySignIn::of(server, fixtures::EMAIL.into());
        (form.id, form.secret, form.password) = (" user.1 ".into(), "SECRET".into(), password.into());
        run.window.screen = MacScreen::ApiKey(form);
        run.settle();
        run.click(t("login.log_in"));
    }

    #[test]
    fn an_account_with_duo_opens_with_its_api_key() {
        let mut run = TestWindow::locked(&[open_one()]);
        run.tell(WorkerTold::NeedsCode(vec![SecondFactor::Unsupported(2)]));
        run.click(t("api_key.use_api_key"));
        run.settle();
        assert!(run.sees(t("api_key.client_id")));
        let grant = run
            ._server
            .mock("POST", "/identity/connect/token")
            .match_body(deskwarden_core::test_http::Matcher::Regex("grant_type=client_credentials.*client_id=user.1&".into()))
            .with_body(r#"{"access_token":"AT-9","expires_in":3600,"token_type":"Bearer"}"#)
            .create();
        key_form(&mut run, PASSWORD);
        run.until(|w| w.is_unlocked());
        grant.assert();
        run.settle();
        assert!(run.sees("Ordinary"));
    }

    #[test]
    fn a_wrong_password_beside_a_right_key_is_said_and_the_key_stays() {
        let mut run = TestWindow::locked(&[]);
        key_form(&mut run, "not it");
        run.until(|w| matches!(&w.screen, MacScreen::ApiKey(form) if form.trouble.is_some()));
        let MacScreen::ApiKey(form) = &run.window.screen else { panic!("left the form") };
        assert!(!form.busy && form.secret == "SECRET");
        assert_eq!(form.trouble, Some((true, t("login.err_bad_master_password").into())));
    }

    #[test]
    fn a_refused_api_key_is_said() {
        let mut run = TestWindow::locked(&[]);
        run._server.mock("POST", "/identity/connect/token").with_status(400).with_body(r#"{"error":"invalid_client"}"#).create();
        key_form(&mut run, PASSWORD);
        run.until(|w| matches!(&w.screen, MacScreen::ApiKey(form) if form.trouble.is_some()));
        assert!(run.sees(t("mac.api_key_refused")));
        run.click(t("second_factor.back"));
        run.settle();
        assert!(matches!(run.window.screen, MacScreen::SignIn(_)));
    }

    #[test]
    fn the_api_key_form_needs_to_know_whose_it_is() {
        let mut run = TestWindow::locked(&[]);
        run.click(t("api_key.use_api_key"));
        run.settle();
        assert!(run.sees(t("login.enter_email")));
    }

    #[test]
    fn a_wrong_password_is_said_under_the_password() {
        let mut run = TestWindow::locked(&[]);
        run.tell(WorkerTold::WrongPassword);
        let said = run.place(t("login.err_bad_credentials"));
        assert!(said.top() > run.place(t("login.master_password_label")).top());
        assert!(said.bottom() < run.place(t("login.server_label")).top());
    }

    #[test]
    fn touch_id_is_not_offered_where_there_is_none() {
        let mut run = TestWindow::unlocked(&[]);
        run.window.lock(None);
        run.settle();
        assert!(run.sees(t("login.unlock")), "control: the lock screen");
        assert!(!run.sees(t("mac.touch_unlock_setup")) && !run.sees(t("mac.touch_unlock")));
    }

    #[test]
    fn touch_id_is_set_up_with_the_password_unlocks_and_can_be_stopped() {
        let dir = ScratchDir::new("mac-touch-window");
        let touch = TouchId::pretend(TEST_AT_REST, dir.path().join(crate::touch::FILE_NAME));
        let mut run = TestWindow::locked_with(&[open_one()], touch.clone(), None);
        assert!(run.sees(t("mac.touch_log_in")));
        let url = run._server.url();
        run.window.sign_in_setting_up_touch(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        assert!(run.window.remembered.touch && touch.holds_a_login());

        run.window.lock(None);
        run.settle();
        let MacScreen::SignIn(form) = &run.window.screen else { panic!("not the lock screen") };
        assert!(!form.busy, "locking must not ask for a finger by itself");
        run.click(t("mac.touch_unlock"));
        run.until(|w| w.is_unlocked());

        // Typing the password instead leaves Touch ID as it was.
        run.window.lock(None);
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        assert!(run.window.remembered.touch && touch.holds_a_login());

        run.window.lock(None);
        run.settle();
        run.click(t("mac.touch_stop"));
        run.until(|w| !w.remembered.touch);
        assert!(!touch.holds_a_login());
        run.settle();
        assert!(run.sees(t("mac.touch_unlock_setup")));
    }

    #[test]
    fn opening_the_app_asks_for_a_finger_once() {
        let dir = ScratchDir::new("mac-touch-window");
        let (store, file) = (dir.path().join("remembered.json"), dir.path().join(crate::touch::FILE_NAME));
        let touch = crate::touch::tests::refused(file);
        assert!(touch.store().unwrap().store_a_fixture_key().unwrap());
        let remembered =
            Remembered { server: "http://127.0.0.1:1".into(), email: "a@b.c".into(), touch: true, ..Remembered::fresh() };
        remembered.save(&store).unwrap();
        let ctx = egui::Context::default();
        let board = TestBoard::default();
        let mut window = MacWindow::new(&ctx, Some(store), over(&board, Duration::from_secs(60)), touch);
        let busy = |w: &MacWindow| matches!(&w.screen, MacScreen::SignIn(form) if form.busy);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| window.draw(ui));
        assert!(busy(&window), "opening did not ask");
        window.hear(WorkerTold::TouchEnded(TouchEnd::Cancelled));
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| window.draw(ui));
        assert!(!busy(&window), "a finger not given must leave the password to type");
        window.hear(WorkerTold::TouchEnded(TouchEnd::Failed));
        assert!(matches!(&window.screen, MacScreen::SignIn(form) if form.trouble.is_some()));
    }
    /// The switch or button on the row titled `title`: its right end.
    fn control_of(run: &mut TestWindow, title: &str) -> Pos2 {
        let row = run.place(title);
        let nav = deskwarden_ui::settings_screen::NAV_WIDTH;
        let page = SIZE.x - 252.0 - nav;
        let column = (page - 80.0).min(760.0);
        egui::pos2(SIZE.x - (page - column) / 2.0 - 24.0 - 25.0, row.center().y)
    }

    #[test]
    fn settings_open_in_the_vaults_place_and_close_on_back_a_filter_or_a_search() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        assert!(run.sees("Ordinary"));
        run.click(t("sidebar.settings"));
        assert!(run.sees(t("settings.theme_label")) && !run.sees("Ordinary"));
        for &page in crate::settings_view::pages() {
            run.window.open_settings(page);
            run.settle();
            let titles = run.frame(vec![]).iter().filter(|(text, _)| text == page.label()).count();
            assert!(titles >= 2, "{page:?} is not both in the list and over the page");
        }
        run.click(t("settings.back_label"));
        assert!(run.sees("Ordinary"));
        run.window.open_settings(Page::General);
        run.click(t("sidebar.favorites"));
        assert!(!run.sees(t("settings.theme_label")));
        run.window.open_settings(Page::General);
        run.settle();
        run.click(t("topbar.search_placeholder"));
        run.frame(vec![egui::Event::Text("ord".into())]);
        run.settle();
        assert!(!run.sees(t("settings.theme_label")));
    }

    #[test]
    fn a_changed_setting_takes_effect_and_is_there_next_time() {
        let dir = ScratchDir::new("mac-settings");
        let store = dir.path().join("new-folder").join("remembered.json");
        let mut run = TestWindow::locked_with(&[], TouchId::system(None), Some(store.clone()));
        assert_eq!(run.window.settings.theme, ThemeChoice::System, "macOS's own until one is chosen");
        let url = run._server.url();
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());

        run.window.open_settings(Page::General);
        run.settle();
        run.click(t("settings.theme_dark"));
        run.settle();
        assert_eq!(tokens::palette(&run.ctx).card, tokens::Palette::DARK.card);
        // The sidebar's "Light" is the first of the two on the page.
        let first = run.frame(vec![]).into_iter().find(|(text, _)| text == t("settings.sidebar_light")).unwrap().1;
        run.click_at(first.center());
        run.settle();
        assert_eq!(tokens::sidebar_style(&run.ctx), deskwarden_core::look::SidebarStyle::Light);

        run.window.open_settings(Page::Security);
        run.settle();
        let switch = control_of(&mut run, t("prefs.auto_lock_enabled_label"));
        run.click_at(switch);
        assert!(!run.window.settings.auto_lock_enabled);
        let ctx = run.ctx.clone();
        let year = Duration::from_secs(365 * 24 * 3600);
        run.window.keep_house_at(&ctx, run.window.last_active + year);
        assert!(run.window.is_unlocked(), "told not to lock itself, it did");

        let again = load_settings(Some(&store.with_file_name(SETTINGS_FILE_NAME)));
        assert_eq!(again, run.window.settings);
        assert!(again.theme == ThemeChoice::Dark && !again.auto_lock_enabled);
    }

    #[test]
    fn it_speaks_macos_language_until_one_is_chosen_and_the_menu_bar_follows() {
        deskwarden_core::i18n::with_language("en", || {
            let dir = ScratchDir::new("mac-language");
            let store = dir.path().join("remembered.json");
            let mut run = TestWindow::locked_with(&[], TouchId::system(None), Some(store.clone()));
            let ctx = run.ctx.clone();
            // The first has no translation; the second is as macOS writes it.
            run.window.languages = vec!["eo".into(), "de-DE".into(), "fr-FR".into()];
            run.window.speak(&ctx);
            assert_eq!(deskwarden_core::i18n::current().tag, "de");
            let (desktop, _calls, asked) = desktop::tests::pretend();
            run.window.desktop = Some(desktop);
            let url = run._server.url();
            run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
            run.until(|w| w.is_unlocked());
            run.window.open_settings(Page::General);
            run.settle();

            let system = t("settings.language_system").replace("Windows", crate::language::SYSTEM);
            assert!(system.contains(crate::language::SYSTEM), "{system}");
            run.click(&system);
            run.settle();
            asked.borrow_mut().said.clear();
            run.click("Dansk");
            run.settle();
            assert_eq!(deskwarden_core::i18n::current().tag, "da");
            assert!(run.sees(t("settings.language_label")));
            assert!(asked.borrow().said.iter().any(|said| said.starts_with("menu")), "the menu bar kept its words");
            let kept = load_settings(Some(&store.with_file_name(SETTINGS_FILE_NAME)));
            assert_eq!(kept.language.as_deref(), Some("da"));

            run.click("Dansk");
            run.settle();
            run.click(&t("settings.language_system").replace("Windows", crate::language::SYSTEM));
            run.settle();
            assert_eq!((deskwarden_core::i18n::current().tag, run.window.settings.language.clone()), ("de", None));
        });
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_not_written_over() {
        let dir = ScratchDir::new("mac-settings");
        let file = dir.path().join(SETTINGS_FILE_NAME);
        std::fs::write(&file, "{ not settings").unwrap();
        let store = dir.path().join("remembered.json");
        let mut run = TestWindow::locked_with(&[], TouchId::system(None), Some(store));
        run.window.settings.auto_lock_minutes = 3;
        let ctx = run.ctx.clone();
        run.window.settings_changed(&ctx);
        assert!(run.window.problem.is_some(), "nothing said it was not saved");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not settings");
    }

    #[test]
    fn locking_takes_a_copied_secret_back_unless_settings_says_not_to() {
        for clear in [true, false] {
            let mut run = TestWindow::unlocked(&[open_one()]);
            run.window.settings.clear_clipboard_on_lock = clear;
            run.window.clip.copy(Zeroizing::new("s3cret".into()));
            run.board.wait_for("s3cret");
            run.window.lock(None);
            assert_eq!(run.board.text().is_empty(), clear);
        }
    }

    #[test]
    fn the_vault_is_read_again_on_the_interval_and_on_coming_back_but_not_when_off() {
        let mut run = TestWindow::unlocked(&[]);
        let start = run.window.last_sync;
        let busy = |run: &TestWindow| matches!(&run.window.screen, MacScreen::Vault(v) if v.sync == Sync::Busy);
        let every = run.window.settings.sync_poll_interval().expect("polling is on by default");

        run.window.settings.sync_polling = false;
        run.window.sync_if_due(true, start + every);
        assert!(!busy(&run), "it was asked with polling off");
        run.window.settings.sync_polling = true;
        run.window.sync_if_due(true, start + every - Duration::from_secs(1));
        assert!(!busy(&run), "too early");
        run.window.sync_if_due(true, start + every);
        assert!(busy(&run));

        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.sync == Sync::Done));
        let start = run.window.last_sync;
        run.window.sync_if_due(false, start);
        run.window.sync_if_due(true, start + Duration::from_secs(5));
        assert!(!busy(&run), "gone for a moment only");
        run.window.sync_if_due(false, start);
        run.window.sync_if_due(true, start + SYNC_GAP);
        assert!(busy(&run));
    }

    /// A window whose server connection is the test's own, and connected.
    fn listening(ciphers: &[serde_json::Value]) -> (TestWindow, notifications::fixtures::SendPushes) {
        let mut run = TestWindow::unlocked(ciphers);
        let (hub, server) = notifications::fixtures::a_listener_the_test_can_push_to();
        server.go_live(true);
        let hub = Cell::new(Some(hub));
        run.window.listener = Some(Box::new(move || hub.take().expect("one connection")));
        run.settle();
        (run, server)
    }

    fn busy(run: &TestWindow) -> bool {
        matches!(&run.window.screen, MacScreen::Vault(v) if v.sync == Sync::Busy)
    }

    #[test]
    fn a_change_the_server_tells_of_is_read_at_once_and_polling_rests_meanwhile() {
        let (mut run, server) = listening(&[]);
        let later = run.window.last_sync + run.window.settings.sync_poll_interval().unwrap();
        run.window.sync_if_due(true, later);
        assert!(!busy(&run), "it asked although the server tells");
        server.hear_vault(notifications::Announcement::Whole);
        run.frame(vec![]);
        assert!(busy(&run) && server.vault_announcements_waiting() == 0);
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.sync == Sync::Done));
        server.go_live(false);
        run.window.sync_if_due(true, run.window.last_sync + Duration::from_secs(24 * 3600));
        assert!(busy(&run), "with the connection down nobody asks");
    }

    #[test]
    fn a_changed_send_is_read_again_only_if_the_list_was_read_before() {
        let (mut run, server) = listening(&[]);
        run._server.mock("GET", "/api/sends").with_body(r#"{"data":[]}"#).expect_at_least(1).create();
        server.hear_one();
        run.frame(vec![]);
        assert!(!busy(&run), "it read a list nobody has looked at");
        if let MacScreen::Vault(v) = &mut run.window.screen {
            v.sends.listed = Some(Ok(vec![]));
        }
        run.frame(vec![]);
        assert!(!busy(&run), "an answered push was answered again");
        server.hear_one();
        run.frame(vec![]);
        assert!(busy(&run));
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.sync == Sync::Done));
    }

    #[test]
    fn the_connection_ends_with_the_lock_and_with_the_switch() {
        let (mut run, _server) = listening(&[]);
        assert!(run.window.hub.is_some());
        run.window.settings.sync_push = false;
        run.frame(vec![]);
        assert!(run.window.hub.is_none(), "it listens although Settings says not to");
        let (mut run, _server) = listening(&[]);
        run.window.lock(None);
        run.frame(vec![]);
        assert!(run.window.hub.is_none(), "it listens for a locked vault");
    }

    #[test]
    fn touch_id_is_turned_off_in_settings_for_good() {
        let dir = ScratchDir::new("mac-touch-settings");
        let touch = TouchId::pretend(TEST_AT_REST, dir.path().join(crate::touch::FILE_NAME));
        let mut run = TestWindow::locked_with(&[], touch.clone(), None);
        let url = run._server.url();
        run.window.sign_in_setting_up_touch(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        run.window.open_settings(Page::Security);
        run.settle();
        run.click("Turn off");
        run.until(|w| !w.remembered.touch);
        // Reading the vault again keeps the login for those who want it kept.
        run.window.worker.ask(WorkerAsk::Refresh);
        if let MacScreen::Vault(v) = &mut run.window.screen {
            v.sync = Sync::Busy;
        }
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.sync == Sync::Done));
        assert!(!touch.holds_a_login());
        run.settle();
        assert!(run.sees("Set up from the lock screen"));
    }

    fn no_code() -> serde_json::Value {
        let mut cipher = fixtures::cipher("n", "No code yet", &serde_json::json!({ "reprompt": 0 }));
        cipher["login"]["totp"] = serde_json::Value::Null;
        cipher
    }

    /// Types `text` into whatever has the keyboard.
    fn type_text(run: &mut TestWindow, text: &str) {
        run.frame(vec![egui::Event::Text(text.into())]);
        run.settle();
    }

    #[test]
    fn a_pasted_key_is_checked_by_its_live_code_and_written_to_the_item() {
        let mut run = TestWindow::unlocked(&[no_code()]);
        run._server.mock("GET", "/api/ciphers/n").with_body(no_code().to_string()).expect_at_least(0).create();
        let put = run
            ._server
            .mock("PUT", "/api/ciphers/n")
            .match_body(deskwarden_core::test_http::Matcher::Regex("\"totp\":\"2\\.".into()))
            .with_body(no_code().to_string())
            .create();
        run.click("No code yet");
        assert!(run.sees(t("mac.add_code")), "the row still offers a screen scan");
        run.click(t("mac.add_code"));
        assert!(run.open_of().totp.is_some(), "the form did not open");
        assert!(run.sees(t("totp.cancel")));
        let field = run.place("JBSW Y3DP EHPK 3PXP").center();
        run.click_at(field);
        type_text(&mut run, "JBSW Y3DP EHPK 3PXP");
        assert!(run.sees(deskwarden_ui::totp_form::draw::code_now()), "a good key showed no live code");
        run.click(t("totp.save"));
        idle_save(&mut run);
        put.assert();
        assert!(run.open_of().totp.is_none(), "the form stayed after the save");
    }

    #[test]
    fn settings_takes_an_update_from_found_to_installed_and_then_makes_way() {
        let scratch = ScratchDir::new("mac-update-window");
        let github = crate::update::tests::github(crate::update::tests::newer);
        let (source, installs) = crate::update::tests::source(&github, scratch.path());
        let mut run = TestWindow::unlocked(&[]);
        run.window.open_settings(Page::About);
        run.settle();
        assert!(!run.sees(t("prefs.update_check_label")), "it offers what it has no way to do");

        run.window.settings.check_for_updates = false;
        run.window.updates = Some(Updates::from(source));
        run.settle();
        assert_eq!(run.window.updates.as_ref().unwrap().stage(), &Stage::Idle, "it looked though told not to");
        let stage = |w: &MacWindow| w.updates.as_ref().unwrap().stage().clone();
        run.click(t("prefs.update_check_button"));
        run.until(|w| matches!(stage(w), Stage::Available(_)));
        run.settle();
        assert!(run.sees(t("prefs.update_download_button")));
        assert_ne!(run.sees(t("mac.update_news")), crate::ON_LINUX);
        if crate::ON_LINUX {
            // The button leads to a web page, and nothing is fetched here.
            return assert!(installs.lock().unwrap().is_empty());
        }
        run.click(t("prefs.update_download_button"));
        run.until(|w| matches!(stage(w), Stage::Ready(_)));
        run.settle();
        assert!(installs.lock().unwrap().is_empty() && !run.window.quitting);
        run.click(t("prefs.update_restart_button"));
        run.until(|w| w.quitting);
        assert_eq!(installs.lock().unwrap().len(), 1);
        assert!(run.said.contains(&ViewportCommand::Close));
    }

    #[test]
    fn an_update_found_by_itself_is_mentioned_once_the_vault_is_open() {
        let scratch = ScratchDir::new("mac-update-news");
        let github = crate::update::tests::github(crate::update::tests::newer);
        let mut run = TestWindow::locked(&[]);
        run.window.updates = Some(Updates::from(crate::update::tests::source(&github, scratch.path()).0));
        run.until(|w| matches!(w.updates.as_ref().unwrap().stage(), Stage::Available(_)));
        run.settle();
        let url = run._server.url();
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        run.settle();
        assert!(run.sees("Version 9.1.0 is available."));
    }

    const SCANNED: &str = "otpauth://totp/Shop:ann?secret=JBSWY3DPEHPK3PXP&issuer=Shop";

    /// The form for the login with no code, on a Mac whose screens and
    /// pictures hold what is given.
    fn adding(screens: crate::qr::Codes, picture: crate::qr::Codes) -> TestWindow {
        let mut run = TestWindow::unlocked(&[no_code()]);
        run.window.codes = Reader::answered_by(move || screens.clone(), move |_| picture.clone());
        run.click("No code yet");
        run.click(t("mac.add_code"));
        run
    }

    #[test]
    fn the_scan_buttons_fit_in_every_language() {
        let mut run = adding(Ok(vec![]), Ok(vec![]));
        let mut tight = Vec::new();
        for language in deskwarden_core::i18n::available() {
            deskwarden_core::i18n::with_language(language.tag, || {
                run.settle();
                let keys = ["mac.scan_screen", "mac.scan_picture", "mac.scan_camera"];
                let places = keys[..crate::qr::ways().len()].iter().map(|key| run.place(t(key))).collect::<Vec<_>>();
                // The words are centred in equal buttons 10 apart.
                let each = places[1].center().x - places[0].center().x - 10.0;
                for at in places {
                    if at.width() > each - 16.0 {
                        tight.push((language.tag, at.width(), each));
                    }
                }
            });
        }
        assert!(tight.is_empty(), "wider than their buttons: {tight:?}");
    }

    /// Until the looking has ended.
    fn looked(run: &mut TestWindow) {
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.open.as_ref().is_some_and(|open| !open.scan.busy())));
        run.settle();
    }

    #[test]
    fn the_add_a_code_row_keeps_its_words_clear_of_its_arrow_in_a_small_window() {
        let mut run = TestWindow::unlocked(&[no_code()]);
        run.size = egui::vec2(1024.0, 653.0);
        run.click("No code yet");
        run.settle();
        let words = run.place(t("mac.add_code"));
        assert!(words.right() < 962.0 && words.height() > 25.0, "{words:?}");
    }

    #[test]
    fn a_code_on_the_screen_is_read_into_the_form_and_not_yet_saved() {
        let mut run = adding(Ok(vec![Zeroizing::new(SCANNED.into())]), Ok(vec![]));
        run.click(t("mac.scan_screen"));
        looked(&mut run);
        let form = run.open_of().totp.as_ref().expect("the form closed");
        assert!(form.scanned && *form.typed == SCANNED);
        assert!(run.sees(deskwarden_ui::totp_form::draw::match_prompt()), "no live code to compare");
        assert!(!run.open_of().saving);
    }

    /// A camera that shows these one after another, and how many are on.
    struct TestCamera {
        shows: std::vec::IntoIter<Result<CameraNews, Refusal>>,
        on: std::sync::Arc<std::sync::atomic::AtomicIsize>,
    }

    impl Drop for TestCamera {
        fn drop(&mut self) {
            self.on.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl CameraFeed for TestCamera {
        fn take(&mut self) -> Result<CameraNews, Refusal> {
            self.shows.next().unwrap_or(Ok(CameraNews::Nothing))
        }
    }

    /// The form with the camera on, which shows `shows`; which cameras were
    /// turned on, and how many are on now.
    #[allow(clippy::type_complexity)]
    fn watching(
        shows: impl Fn(usize) -> Vec<Result<CameraNews, Refusal>> + Send + std::marker::Sync + 'static,
    ) -> (TestWindow, std::sync::Arc<std::sync::Mutex<Vec<usize>>>, impl Fn() -> isize) {
        let mut run = adding(Ok(vec![]), Ok(vec![]));
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let on = std::sync::Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let (noted, lit) = (asked.clone(), on.clone());
        run.window.codes = run.window.codes.clone().with_camera(move |which| {
            noted.lock().unwrap().push(which);
            lit.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::new(TestCamera { shows: shows(which).into_iter(), on: lit.clone() })
        });
        run.click(t("mac.scan_camera"));
        run.settle();
        (run, asked, move || on.load(std::sync::atomic::Ordering::SeqCst))
    }

    fn view(cameras: usize) -> Result<CameraNews, Refusal> {
        Ok(CameraNews::Picture(CameraPicture { size: [4, 3], pixels: Zeroizing::new(vec![90; 36]), cameras }))
    }

    fn holding(code: &str) -> Result<CameraNews, Refusal> {
        Ok(CameraNews::Code(Zeroizing::new(code.into())))
    }

    #[test]
    fn a_code_held_up_to_the_camera_is_read_and_the_camera_goes_off() {
        // A poster comes by first.
        let (mut run, _, on) = watching(|_| vec![Ok(CameraNews::Starting), view(1), holding("https://example.com"), view(1), holding(SCANNED)]);
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.open.as_ref().is_some_and(|o| o.totp.as_ref().is_some_and(|f| f.scanned))));
        let open = run.open_of();
        assert!(open.scan.camera.is_none() && open.scan.trouble.is_none() && !open.saving);
        assert_eq!(open.totp.as_ref().unwrap().typed.as_str(), SCANNED);
        assert_eq!(on(), 0);
    }

    #[test]
    fn the_camera_is_on_only_while_it_is_in_sight() {
        let (mut run, asked, on) = watching(|_| vec![view(2)]);
        assert_eq!((on(), run.sees(t("totp.webcam_heading"))), (1, true));
        // Never two at once.
        run.click(t("totp.webcam_another"));
        assert_eq!((on(), asked.lock().unwrap().clone()), (1, vec![0, 1]));
        run.click(t("totp.other_ways"));
        assert_eq!(on(), 0);
        assert!(run.sees(t("mac.scan_camera")), "the form did not come back");
        run.click(t("mac.scan_camera"));
        assert_eq!(on(), 1);
        run.window.lock(None);
        assert_eq!(on(), 0, "it outlived the lock");

        let (mut run, _, on) = watching(|_| vec![view(1)]);
        assert!(!run.sees(t("totp.webcam_another")));
        run.window.hidden.set(Some(Instant::now()));
        let ctx = run.ctx.clone();
        run.window.keep_house(&ctx);
        assert_eq!(on(), 0, "it watches with the window hidden");
    }

    #[test]
    fn a_camera_that_cannot_be_used_says_why_on_the_form() {
        for why in [Refusal::NotAllowed, Refusal::NoCamera, Refusal::Lost, Refusal::Unwatched] {
            let (mut run, _, on) = watching(move |_| vec![Ok(CameraNews::Starting), Err(why)]);
            assert_eq!(on(), 0);
            assert_eq!(run.open_of().scan.trouble.as_deref(), Some(why.sentence()));
            assert!(run.sees(t("mac.scan_screen")));
        }
    }

    #[test]
    fn a_scan_that_finds_nothing_says_so_and_leaves_what_was_typed() {
        let mut run = adding(Err(crate::qr::Miss::NotAllowed), Ok(vec![]));
        let field = run.place("JBSW Y3DP EHPK 3PXP").center();
        run.click_at(field);
        type_text(&mut run, "JBSW Y3DP EHPK 3PXP");
        run.click(t("mac.scan_screen"));
        looked(&mut run);
        let open = run.open_of();
        assert!(open.scan.trouble.as_ref().is_some_and(|why| why.contains("System Settings")));
        assert_eq!(open.totp.as_ref().unwrap().typed.as_str(), "JBSW Y3DP EHPK 3PXP");
        // No file chosen is not a fault.
        run.window.dialogs = Dialogs::answered_by(|_| None);
        run.click(t("mac.scan_picture"));
        looked(&mut run);
        assert!(run.open_of().scan.trouble.is_none());
        run.window.dialogs = Dialogs::answered_by(|_| Some("code.png".into()));
        run.click(t("mac.scan_picture"));
        looked(&mut run);
        assert!(run.open_of().scan.trouble.as_ref().is_some_and(|why| why.contains("No QR code in that picture")));
    }

    #[test]
    fn cancel_and_esc_close_the_form_with_nothing_written() {
        let mut run = TestWindow::unlocked(&[no_code()]);
        run.click("No code yet");
        run.click(t("mac.add_code"));
        run.click(t("totp.cancel"));
        assert!(run.open_of().totp.is_none(), "Cancel left the form open");
        run.click(t("mac.add_code"));
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run.frame(vec![esc]);
        run.settle();
        assert!(run.window.screen_open().is_some(), "Esc closed the item under the form");
        assert!(run.open_of().totp.is_none(), "Esc left the form open");
    }

    #[test]
    fn a_code_added_from_the_edit_form_leaves_it_open_and_holding_the_code() {
        let mut run = TestWindow::unlocked(&[no_code()]);
        run.click("No code yet");
        run.click(t("detail.edit"));
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        let open = v.open.as_mut().expect("open");
        open.totp = Some(deskwarden_ui::totp_form::TotpForm::opening("n", "No code yet", false));
        open.code_write = true;
        let mut vault = v.vault.clone();
        vault.items[0].login.as_mut().unwrap().totp =
            Some(Zeroizing::new("otpauth://totp/?secret=JBSWY3DPEHPK3PXP".into()));
        run.tell(WorkerTold::Saved(vault));
        let open = run.open_of();
        assert!(open.totp.is_none(), "the form stayed open");
        let crate::pane::PaneMode::Edit(draft) = &open.mode else { panic!("the edit form closed") };
        let item = draft.apply_to(&match &run.window.screen {
            MacScreen::Vault(v) => v.vault.items[0].clone(),
            _ => unreachable!(),
        });
        assert!(
            item.login.and_then(|l| l.totp).is_some_and(|s| s.contains("JBSWY3DPEHPK3PXP")),
            "the edit form's next save would clear the code"
        );
    }

    fn idle_save(run: &mut TestWindow) {
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.open.as_ref().is_none_or(|o| !o.saving)));
        run.settle();
    }

    fn with_a_send(run: &mut TestWindow) {
        let row = fixtures::send_row("s1", "Wi-Fi password", "2099-01-01T00:00:00.000Z");
        let list = serde_json::json!({ "data": [row] }).to_string();
        run._server.mock("GET", "/api/sends").with_body(list).expect_at_least(0).create();
    }

    #[test]
    fn the_shared_page_lists_the_links_and_revokes_one_only_after_asking() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        with_a_send(&mut run);
        let revoke = run._server.mock("DELETE", "/api/sends/s1").with_status(200).create();
        run.click(t("sidebar.sends"));
        idle(&mut run);
        assert!(run.sees("Wi-Fi password"), "the Send is not listed");
        assert!(!run.sees("Ordinary"), "the vault's list is still showing");
        run.click("Wi-Fi password");
        run.settle();
        run.click(t("sends.revoke_label"));
        run.settle();
        assert!(run.sees(t("sends.confirm_prompt")), "Revoke did not ask first");
        run.click(t("sends.confirm_label"));
        idle(&mut run);
        revoke.assert();
        // Esc leaves the page for the vault.
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        run.frame(vec![esc]);
        run.settle();
        assert!(run.sees("Ordinary"), "Esc did not leave the Shared page");
    }

    /// How many full-height upright lines the window draws: the edge between
    /// the list and the open item.
    fn dividers(run: &mut TestWindow) -> usize {
        run.time += 0.1;
        let input = egui::RawInput {
            time: Some(run.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            ..Default::default()
        };
        let window = &mut run.window;
        let output = run.ctx.run_ui(input, |ui| window.draw(ui));
        let upright = |s: &Shape| {
            matches!(s, Shape::LineSegment { points: [a, b], .. } if a.x == b.x && (a.y - b.y).abs() > SIZE.y / 2.0)
        };
        output.shapes.iter().filter(|s| upright(&s.shape)).count()
    }

    #[test]
    fn the_shared_page_has_no_list_edge_running_through_it() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        with_a_send(&mut run);
        assert_eq!(dividers(&mut run), 1, "control: the vault draws the edge");
        run.click(t("sidebar.sends"));
        idle(&mut run);
        assert_eq!(dividers(&mut run), 0);
    }

    #[test]
    fn a_record_is_sent_as_a_link_that_is_copied_at_once() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        with_a_send(&mut run);
        let made = run
            ._server
            .mock("POST", "/api/sends")
            .with_body(serde_json::json!({ "id": "s2", "accessId": "acc-s2", "deletionDate": "2099-01-01T00:00:00.000Z" }).to_string())
            .create();
        run.click("Ordinary");
        run.click(t("detail.share"));
        assert!(run.sees(t("record.share_sub")), "Share did not open the composer");
        run.click(t("record.create_link"));
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.sends.composer.as_ref().is_some_and(|c| c.done.is_some())));
        made.assert();
        run.until(|_| true);
        let link = run.board.text();
        assert!(link.contains("acc-s2") && link.contains('#'), "the link was not copied with its key: {link:?}");
    }

    #[test]
    fn password_health_finds_what_is_weak_or_reused_and_opens_it() {
        let mut run = TestWindow::unlocked(&[open_one(), protected()]);
        run.click(t("health.row_label"));
        run.settle();
        assert!(run.sees(t("health.reused_heading")) || run.sees(t("health.filter_reused")));
        assert_eq!(dividers(&mut run), 0, "the list's edge runs through the page");
        run.click("Ordinary");
        run.settle();
        assert_eq!(run.window.screen_open(), Some("o"));
        assert!(run.sees(t("detail.edit")), "a finding did not open its item");

        // Change password goes on to the edit form; an item that asks for the
        // master password again asks first.
        let change = |run: &mut TestWindow, id: &str| {
            let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
            v.show_health();
            v.open_from_page(id, true);
            run.settle();
        };
        change(&mut run, "o");
        assert!(matches!(run.open_of().mode, crate::pane::PaneMode::Edit(_)));
        change(&mut run, "p");
        assert!(run.open_of().guarded && matches!(run.open_of().mode, crate::pane::PaneMode::Read));
        run.tell(WorkerTold::Checked { item: "p".into(), right: true });
        assert!(matches!(run.open_of().mode, crate::pane::PaneMode::Edit(_)), "the password was given and nothing opened");
    }

    #[test]
    fn a_scan_runs_only_on_its_button_once_a_password_and_a_lock_forgets_it() {
        use deskwarden_ui::breach::BreachStatus;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = deskwarden_core::test_scratch::ScratchDir::new("mac-breach-scan");
        let asked = std::sync::Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let store = dir.path().join(crate::sign_in::FILE_NAME);
        let mut run = TestWindow::locked_with(&[open_one(), protected()], TouchId::system(None), Some(store));
        run.window.breach_check = Some(std::sync::Arc::new(move |_, _| {
            count.fetch_add(1, Ordering::SeqCst);
            BreachStatus::Breached(7)
        }));
        let url = run._server.url();
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        run.window.show_health();
        run.window.open_settings(Page::Security);
        run.settle();
        assert_eq!(asked.load(Ordering::SeqCst), 0, "looking at the pages asked about a password");

        run.scroll_down(egui::pos2(900.0, 500.0));
        run.click(t("prefs.scan_button"));
        let done = |w: &MacWindow| matches!(&w.screen, MacScreen::Vault(v) if !v.health.history.entries.is_empty());
        run.until(done);
        assert_eq!(asked.load(Ordering::SeqCst), 1, "two items share one password");
        let MacScreen::Vault(v) = &run.window.screen else { panic!("locked") };
        assert_eq!(v.health.history.latest().map(|r| (r.found, r.items_covered)), Some((1, 2)));
        assert!(dir.path().join(SCAN_HISTORY_FILE_NAME).exists());
        run.window.show_health();
        run.settle();
        assert!(run.sees(&deskwarden_ui::breach::breach_phrase(7)) || run.frame(vec![]).iter().any(|(t, _)| t.contains("7 times")));

        run.window.lock(None);
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        let MacScreen::Vault(v) = &run.window.screen else { panic!("locked") };
        assert!(v.health.scan.found().is_empty(), "what the scan found outlived the lock");
        assert!(done(&run.window), "the counts of earlier scans are kept");
    }

    #[test]
    fn a_file_is_imported_into_the_vault_without_what_is_already_there() {
        let dir = deskwarden_core::test_scratch::ScratchDir::new("mac-import");
        let csv = dir.path().join("passwords.csv");
        std::fs::write(&csv, "name,url,username,password\nNew one,https://a.test,u,p\nNew one,https://a.test,u,p\n").unwrap();
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.window.dialogs = Dialogs::answered_by(move |pick| (pick == crate::dialogs::Pick::Open).then(|| csv.clone()));
        let made = run._server.mock("POST", "/api/ciphers").with_body(open_one().to_string()).create();
        run.window.open_settings(Page::ImportExport);
        run.settle();
        run.click(t("settings.import_button"));
        run.settle();
        let tile = deskwarden_ui::vault_window::import_ui::tile_id(
            deskwarden_ui::vault_window::import_formats::ImportSource::Browser,
        );
        let at = run.ctx.read_response(tile).expect("the wizard is open").rect.center();
        run.click_at(at);
        run.settle();
        let zone = run.ctx.read_response(deskwarden_ui::vault_window::import_ui::zone_id()).expect("the file step").rect;
        run.click_at(zone.center());
        let done = |w: &MacWindow| {
            matches!(&w.screen, MacScreen::Vault(v) if v.transfer.wizard.as_ref().is_some_and(|w| w.summary.is_some()))
        };
        run.until(done);
        made.assert();
        let MacScreen::Vault(v) = &run.window.screen else { panic!("locked") };
        let summary = v.transfer.wizard.as_ref().and_then(|w| w.summary.clone()).unwrap();
        assert_eq!((summary.imported, summary.duplicates, summary.failed), (1, 1, 0));
        run.settle();
        let see = run.ctx.read_response(deskwarden_ui::vault_window::import_ui::see_id()).expect("See my items").rect;
        run.click_at(see.center());
        run.settle();
        assert!(run.sees("Ordinary"), "See my items did not show the vault");
    }

    #[test]
    fn an_export_is_written_where_the_dialog_says_and_cannot_be_read() {
        let dir = deskwarden_core::test_scratch::ScratchDir::new("mac-window-export");
        let to = dir.path().join("vault.json");
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.window.open_settings(Page::ImportExport);
        run.settle();
        run.window.dialogs = Dialogs::answered_by(|_| None);
        run.click(t("vault.export_vault"));
        run.settle();
        let said = |w: &MacWindow| match &w.screen {
            MacScreen::Vault(v) => v.transfer.said.as_ref().map(|(well, _)| *well),
            _ => None,
        };
        assert_eq!(said(&run.window), None, "Cancel was taken for an answer");
        assert!(run.sees(t("vault.export_vault")), "the button stayed busy after Cancel");

        let there = to.clone();
        run.window.dialogs = Dialogs::answered_by(move |_| Some(there.clone()));
        run.click(t("vault.export_vault"));
        run.until(|w| said(w).is_some());
        assert_eq!(said(&run.window), Some(true));
        let written = std::fs::read_to_string(&to).unwrap();
        assert!(written.contains("\"encrypted\": true"));
        assert!(!written.contains("Ordinary") && !written.contains("p4ssw0rd"), "the export can be read");
    }

    #[test]
    fn leaving_the_mac_locks_the_vault_by_its_own_switch() {
        let (sleep, screen) = (AwayEvent::Suspending, AwayEvent::WorkstationLocked);
        for (event, words) in [(sleep, t("mac.locked_sleep")), (screen, t("mac.locked_screen"))] {
            let mut run = TestWindow::unlocked(&[open_one()]);
            let (desktop, calls, _) = desktop::tests::pretend();
            run.window.desktop = Some(desktop);
            // The other one's switch, and the one for every automatic lock.
            for off in [
                (|s: &mut Settings, e| (s.lock_on_sleep, s.lock_on_screen_lock) = (e != AwayEvent::Suspending, e == AwayEvent::Suspending)) as fn(&mut Settings, AwayEvent),
                |s, _| (s.lock_on_sleep, s.lock_on_screen_lock, s.auto_lock_enabled) = (true, true, false),
            ] {
                off(&mut run.window.settings, event);
                calls.send(Call::Away(event)).unwrap();
                run.settle();
                assert!(run.window.is_unlocked(), "{event:?} locked a vault it was told to leave");
            }
            run.window.settings.auto_lock_enabled = true;
            calls.send(Call::Away(event)).unwrap();
            run.settle();
            assert!(!run.window.is_unlocked() && run.sees(words), "{event:?}");
            // Already locked: the first reason stays.
            calls.send(Call::Away(if event == sleep { screen } else { sleep })).unwrap();
            run.settle();
            assert!(run.sees(words));
        }
    }

    #[test]
    fn the_menu_bar_opens_locks_and_quits_and_closing_only_hides() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        let (desktop, calls, asked) = desktop::tests::pretend();
        run.window.desktop = Some(desktop);
        run.settle();
        assert_eq!(asked.borrow().said, ["claim CTRL+ALT+D,CTRL+ALT+B,", "menu unlocked CTRL+ALT+D CTRL+ALT+B"]);

        let ctx = run.ctx.clone();
        let logic = |window: &mut MacWindow, closing: bool| -> Vec<ViewportCommand> {
            let mut input = egui::RawInput::default();
            let events = if closing { vec![egui::ViewportEvent::Close] } else { vec![] };
            input.viewports.entry(input.viewport_id).or_default().events = events;
            let out = ctx.run_ui(input, |ui| {
                window.keep_house(ui.ctx());
                window.close_to_the_menu_bar(ui.ctx());
            });
            out.viewport_output[&egui::ViewportId::ROOT].commands.clone()
        };
        asked.borrow_mut().said.clear();
        assert_eq!(logic(&mut run.window, true), [ViewportCommand::CancelClose]);
        assert_eq!(asked.borrow().said, ["hide"]);
        assert!(run.window.is_unlocked(), "hiding is not locking");

        asked.borrow_mut().said.clear();
        calls.send(Call::Lock).unwrap();
        calls.send(Call::Open).unwrap();
        let asked_of_window = logic(&mut run.window, false);
        assert!(!run.window.is_unlocked());
        assert_eq!(asked_of_window, [ViewportCommand::Minimized(false), ViewportCommand::Focus]);
        assert_eq!(asked.borrow().said, ["show", "menu locked CTRL+ALT+D CTRL+ALT+B"]);

        calls.send(Call::Quit).unwrap();
        assert_eq!(logic(&mut run.window, false), [ViewportCommand::Close]);
        assert_eq!(logic(&mut run.window, true), [], "Quit was answered by hiding");
    }

    #[test]
    fn a_shortcut_is_chosen_by_pressing_it_and_opening_at_login_is_a_switch() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        let (desktop, _calls, asked) = desktop::tests::pretend();
        run.window.desktop = Some(desktop);
        run.window.open_settings(Page::Shortcuts);
        run.settle();
        let press = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let option = Modifiers { ctrl: true, alt: true, ..Modifiers::default() };

        run.click(t("prefs.shortcut_not_set"));
        assert!(run.sees(t("prefs.shortcut_capturing")));
        // Shift alone, then the other shortcut's keys: refused, still asking.
        run.frame(vec![press(egui::Key::L, Modifiers::SHIFT)]);
        assert!(run.sees(t("prefs.shortcut_capturing")) && run.window.settings.shortcuts.lock.is_none());
        run.frame(vec![press(egui::Key::D, option)]);
        assert!(run.frame(vec![]).iter().any(|(words, _)| words.contains("Open Deskwarden") && words.contains("already")));
        // The key that locks this window is only a key here.
        run.frame(vec![press(egui::Key::L, Modifiers { mac_cmd: true, command: true, ..option })]);
        run.settle();
        assert!(run.window.is_unlocked() && !run.sees(t("prefs.shortcut_capturing")));
        assert_eq!(run.window.settings.shortcuts.lock.unwrap().to_string(), "CTRL+ALT+WIN+L");
        assert_eq!(asked.borrow().said.last().unwrap(), "claim CTRL+ALT+D,CTRL+ALT+B,CTRL+ALT+WIN+L");

        // Esc leaves the row, not Settings.
        run.click("L");
        run.frame(vec![press(egui::Key::Escape, Modifiers::default())]);
        run.settle();
        assert!(!run.sees(t("prefs.shortcut_capturing")) && run.sees("Open Deskwarden"));

        run.window.open_settings(Page::General);
        run.settle();
        assert!(run.sees("Open when you log in"));
        let row = run.place("Open when you log in");
        let right = run.place(t("settings.theme_system")).right();
        run.click_at(Pos2::new(right - 12.0, row.center().y + 8.0));
        assert_eq!(asked.borrow().at_login, Some(desktop::AtLogin::On));
    }

    /// A window over a vault, asked by its shortcut to fill in Slack.
    fn filling(mut run: TestWindow) -> (TestWindow, std::sync::Arc<fill::tests::Pretend>, std::rc::Rc<std::cell::RefCell<desktop::tests::Asked>>) {
        let hands = fill::tests::pretend();
        let (desktop, calls, asked) = desktop::tests::pretend();
        run.window.desktop = Some(desktop);
        run.window.filler = Some(Filler::over(hands.clone(), || {}));
        calls.send(Call::Fill).unwrap();
        run.settle();
        (run, hands, asked)
    }

    fn typed(run: &mut TestWindow, hands: &fill::tests::Pretend) -> Vec<String> {
        run.until(|w| w.filler.as_ref().is_some_and(|f| !f.is_typing()));
        hands.typed.lock().unwrap().clone()
    }

    fn named(id: &str, name: &str, reprompt: u8) -> serde_json::Value {
        fixtures::cipher(id, name, &serde_json::json!({ "reprompt": reprompt }))
    }

    const ENTER: egui::Event = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };

    #[test]
    fn the_fill_shortcut_offers_the_apps_login_and_types_it_there() {
        let run = TestWindow::unlocked(&[named("a", "Another", 0), named("s", "Slack", 0)]);
        let (mut run, hands, asked) = filling(run);
        assert!(run.sees("Fill in Slack") && run.sees("Looks like Slack") && !run.sees("Another"));
        assert!(asked.borrow().said.contains(&"show".to_string()));
        run.frame(vec![ENTER]);
        let typed = typed(&mut run, &hands);
        assert!(typed.len() == 1 && typed[0].starts_with("Slack: ") && typed[0].contains("<TAB>"), "{typed:?}");
        assert_eq!(asked.borrow().said.last().unwrap(), "hide");
        assert!(run.window.fill.is_none() && run.window.is_unlocked());
    }

    /// Presses the switch that keeps the chosen login for Slack.
    fn press_keep(run: &mut TestWindow) {
        let words = run.place("Offer this login first in Slack");
        run.click_at(Pos2::new(words.left() - 30.0, words.center().y));
    }

    fn kept_for_slack(id: &str, name: &str) -> serde_json::Value {
        let value = r#"[{"bundle":"com.example.slack","name":"Slack"}]"#;
        let field = serde_json::json!({
            "name": fixtures::enc(deskwarden_core::mac_apps::MAC_APPS_FIELD), "value": fixtures::enc(value), "type": 0
        });
        fixtures::cipher(id, name, &serde_json::json!({ "reprompt": 0, "fields": [field] }))
    }

    #[test]
    fn filling_makes_the_window_small_and_gives_it_back_once_it_is_out_of_sight() {
        let (mut run, hands, _) = filling(TestWindow::unlocked(&[named("s", "Slack", 0)]));
        let (small, large) = (ViewportCommand::InnerSize(panel::SIZE), ViewportCommand::InnerSize(SIZE));
        assert!(run.said.contains(&small) && !run.said.contains(&large));
        run.frame(vec![ENTER]);
        run.frame(vec![]);
        assert!(!run.said.contains(&large), "it grew before it was out of sight");
        run.until(|w| w.panel.is_none());
        assert!(run.said.contains(&large) && typed(&mut run, &hands).len() == 1);
        assert_eq!(run.said.iter().filter(|said| **said == small).count(), 1);

        // Opened by hand instead: at once, for it is in sight.
        let ctx = run.ctx.clone();
        run.window.answer(&ctx, Call::Fill, SystemTime::now());
        run.settle();
        assert!(run.window.panel.is_some());
        run.window.answer(&ctx, Call::Open, SystemTime::now());
        run.frame(vec![]);
        assert!(run.window.panel.is_none());
    }

    #[test]
    fn a_full_screen_app_keeps_the_screen_while_a_login_is_chosen_for_it() {
        let (mut run, hands, asked) = filling(TestWindow::unlocked(&[named("s", "Slack", 0)]));
        assert!(!asked.borrow().said.contains(&"float".to_string()), "nothing has the screen to itself");
        let screen = Rect::from_min_size(Pos2::ZERO, SIZE);
        hands.front.lock().unwrap().as_mut().unwrap().over = Some(panel::Place { window: screen, screen });
        let ctx = run.ctx.clone();
        run.window.answer(&ctx, Call::Fill, SystemTime::now());
        run.settle();
        assert!(asked.borrow().said.ends_with(&["float".into(), "show".into()]), "{:?}", asked.borrow().said);
        run.frame(vec![ENTER]);
        assert_eq!(asked.borrow().said.last().unwrap(), "hide", "back in the Dock before it was out of sight");
        run.until(|w| w.desktop.as_ref().is_some_and(|desktop| !desktop.floats()));
        assert_eq!(typed(&mut run, &hands).len(), 1);
        assert_eq!(asked.borrow().said.last().unwrap(), "land");
    }

    #[test]
    fn a_locked_window_keeps_its_size_until_it_is_unlocked() {
        let (mut run, ..) = filling(TestWindow::locked(&[named("s", "Slack", 0)]));
        assert!(run.window.panel.is_none() && run.window.fill.is_some());
        let url = run._server.url();
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.panel.is_some());
        run.window.lock(None);
        run.frame(vec![]);
        assert!(run.window.panel.is_none(), "the lock screen is the panel's size");
    }

    #[test]
    fn everything_in_the_panel_fits_with_a_long_list() {
        let logins: Vec<_> = (0..12)
            .map(|n| {
                let login = serde_json::json!({
                    "username": fixtures::enc("ann"), "password": fixtures::enc("pw"), "totp": fixtures::enc("JBSWY3DPEHPK3PXP")
                });
                fixtures::cipher(&format!("s{n}"), &format!("Slack {n}"), &serde_json::json!({ "reprompt": 0, "login": login }))
            })
            .collect();
        let (mut run, ..) = filling(TestWindow::unlocked(&logins));
        run.size = panel::SIZE;
        run.settle();
        let cancel = run.place(t("totp.cancel"));
        let switch = run.place("Offer this login first in Slack");
        assert!(cancel.bottom() < panel::SIZE.y - 12.0 && switch.bottom() < cancel.top(), "{switch:?} {cancel:?}");
        let (first, last) = (run.place("Username + Tab + Password"), run.place("TOTP"));
        assert!((first.center().y - last.center().y).abs() < 2.0, "the buttons are on two rows: {first:?} {last:?}");
        assert!(last.right() < panel::SIZE.x - 24.0);
        let whole = |(words, at): &(String, Rect)| words.starts_with("Slack ") && at.bottom() < first.top() - 14.0;
        let rows = run.frame(vec![]).iter().filter(|text| whole(text)).count();
        assert!(rows >= 4, "only {rows} rows show");
    }

    #[test]
    fn the_panel_is_as_tall_as_what_is_in_it() {
        let logins: Vec<_> = (0..12).map(|n| named(&format!("s{n}"), &format!("Slack {n}"), 0)).chain([named("a", "Another", 0)]).collect();
        let (mut run, ..) = filling(TestWindow::unlocked(&logins));
        let asked = |run: &TestWindow| {
            let sizes = run.said.iter().rev().filter_map(|said| match said {
                ViewportCommand::InnerSize(size) => Some(*size),
                _ => None,
            });
            sizes.take(1).next().expect("no size was asked for")
        };
        run.size = panel::SIZE;
        run.settle();
        let many = asked(&run);
        for letter in "another".chars() {
            run.frame(vec![egui::Event::Text(letter.to_string())]);
        }
        run.settle();
        let one = asked(&run);
        assert!(one.x == many.x && one.y < many.y - 100.0, "{one:?} for one login, {many:?} for twelve");
        run.size = one;
        run.settle();
        let cancel = run.place(t("totp.cancel"));
        assert!(cancel.bottom() < one.y - 12.0 && cancel.bottom() > one.y - 40.0, "{cancel:?} in {one:?}");
        assert_eq!(asked(&run), one, "it changed its mind once it was that size");
        // Searching for many again, from the small one, gets the room back.
        run.frame(vec![egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        run.frame(vec![egui::Event::Text("slack".into())]);
        run.settle();
        assert_eq!(asked(&run).y, many.y);
    }

    #[test]
    fn a_login_kept_for_the_app_comes_before_the_ones_that_look_like_it() {
        let vault = [named("s", "Slack", 0), kept_for_slack("w", "Work account"), named("a", "Another", 0)];
        let (mut run, ..) = filling(TestWindow::unlocked(&vault));
        assert!(run.sees("Looks like Slack") && !run.sees("Another"));
        let kept = run.place("Work account");
        let guess = run.frame(vec![]).into_iter().find(|(t, _)| t == "Slack").expect("the guess is gone").1;
        assert!(kept.top() < guess.top(), "a guess came before the user's own choice");
    }

    #[test]
    fn a_login_is_kept_for_an_app_and_nothing_is_typed_by_it() {
        let (mut run, hands, _) = filling(TestWindow::unlocked(&[named("a", "Another", 0)]));
        run._server.mock("GET", "/api/ciphers/a").with_body(named("a", "Another", 0).to_string()).expect_at_least(0).create();
        let put = run._server.mock("PUT", "/api/ciphers/a").with_body(named("a", "Another", 0).to_string()).create();
        press_keep(&mut run);
        assert_eq!(run.window.fill.as_ref().unwrap().keeping, Some(("a".to_string(), true)));
        run.until(|w| w.fill.as_ref().is_some_and(|f| f.keeping.is_none()));
        put.assert();
        assert!(run.window.fill.as_ref().unwrap().trouble.is_none() && typed(&mut run, &hands).is_empty());
        assert!(run.sees("Fill in Slack"), "keeping it closed the screen");
    }

    #[test]
    fn a_refused_keep_is_said_and_the_switch_goes_back() {
        let (mut run, ..) = filling(TestWindow::unlocked(&[named("a", "Another", 0)]));
        run._server.mock("GET", "/api/ciphers/a").with_body(named("a", "Another", 0).to_string()).expect_at_least(0).create();
        run._server.mock("PUT", "/api/ciphers/a").with_status(400).create();
        press_keep(&mut run);
        run.until(|w| w.fill.as_ref().is_some_and(|f| f.keeping.is_none()));
        let said = run.window.fill.as_ref().unwrap().trouble.clone().expect("the refusal was not said");
        assert!(run.sees(&said) && run.sees("Fill in Slack"), "{said}");
    }

    #[test]
    fn there_is_no_switch_in_a_browser_or_for_a_login_that_may_only_be_read() {
        let read_only = fixtures::cipher("a", "Another", &serde_json::json!({ "reprompt": 0, "edit": false }));
        let (mut run, ..) = filling(TestWindow::unlocked(&[read_only]));
        assert!(run.sees("Another") && !run.sees("Offer this login first in Slack"));
        let (mut run, ..) = filling(TestWindow::unlocked(&[named("a", "Another", 0)]));
        assert!(run.sees("Offer this login first in Slack"));
        run.window.fill.as_mut().unwrap().target.browser = true;
        run.settle();
        assert!(!run.sees("Offer this login first in Slack"));
    }

    #[test]
    fn in_a_browser_the_websites_login_is_the_one_offered() {
        let at = |id: &str, name: &str, uri: &str| {
            let uris = serde_json::json!([{ "uri": fixtures::enc(uri), "match": null }]);
            let login = serde_json::json!({ "username": fixtures::enc("ann"), "password": fixtures::enc("pw"), "uris": uris });
            fixtures::cipher(id, name, &serde_json::json!({ "reprompt": 0, "login": login }))
        };
        let vault = [at("b", "My bank", "https://bank.example"), at("n", "News of the bank", "https://news.example")];
        let (mut run, hands, _) = filling(TestWindow::unlocked(&vault));
        let url = deskwarden_core::page_address::parse("https://www.news.example/login").unwrap();
        // The page wrote the title, and it says another's name.
        *hands.front.lock().unwrap() = Some(Target {
            app: "Safari".into(),
            browser: true,
            title: "My bank".into(),
            page: Some(deskwarden_core::page_address::PageAddress { url, complete: true }),
            ..fill::tests::slack()
        });
        let ctx = run.ctx.clone();
        run.window.answer(&ctx, Call::Fill, SystemTime::now());
        run.settle();
        assert!(run.sees("Fill in news.example") && run.sees("Looks like news.example"));
        let (news, bank) = (run.place("News of the bank"), run.frame(vec![]).into_iter().find(|(t, _)| t == "My bank"));
        assert!(bank.is_none_or(|(_, bank)| news.top() < bank.top()), "the title came before the address");
    }

    #[test]
    fn any_login_can_be_searched_for_and_esc_types_nothing() {
        let (mut run, hands, asked) = filling(TestWindow::unlocked(&[named("a", "Another", 0), named("b", "Bank", 0)]));
        assert!(run.sees("Another") && run.sees("Bank"), "none looks like it, so all are there");
        type_text(&mut run, "ban");
        run.settle();
        assert!(run.sees("Bank") && !run.sees("Another"));
        run.frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(run.window.fill.is_none() && typed(&mut run, &hands).is_empty());
        assert_eq!(asked.borrow().said.last().unwrap(), "hide");
    }

    #[test]
    fn a_protected_login_is_typed_only_after_the_master_password() {
        let (mut run, hands, _) = filling(TestWindow::unlocked(&[named("s", "Slack", 1)]));
        run.frame(vec![ENTER]);
        run.settle();
        assert!(run.sees("Fill it in"));
        run.tell(WorkerTold::Checked { item: "s".into(), right: true });
        assert!(typed(&mut run, &hands).is_empty(), "an answer nobody asked for");
        // The made-up server takes any password, so a wrong one is said here.
        run.window.fill.as_mut().unwrap().guard.as_mut().unwrap().0.checking = true;
        run.tell(WorkerTold::Checked { item: "s".into(), right: false });
        assert!(run.sees(t("login.err_bad_master_password")) && typed(&mut run, &hands).is_empty());
        // Its field has the keyboard already.
        type_text(&mut run, PASSWORD);
        run.frame(vec![ENTER]);
        run.until(|w| w.fill.is_none());
        assert_eq!(typed(&mut run, &hands).len(), 1);
    }

    #[test]
    fn filling_waits_for_the_unlock_and_for_macos_to_allow_it() {
        let (mut run, hands, _) = filling(TestWindow::locked(&[named("s", "Slack", 0)]));
        hands.allowed.store(false, std::sync::atomic::Ordering::SeqCst);
        run.window.fill.as_mut().unwrap().allowed = false;
        let url = run._server.url();
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| w.is_unlocked());
        run.settle();
        assert!(run.sees(t("mac.allow_once")));
        run.frame(vec![ENTER]);
        run.click("Allow in System Settings");
        assert!(hands.asked.load(std::sync::atomic::Ordering::SeqCst) && typed(&mut run, &hands).is_empty());
        hands.allowed.store(true, std::sync::atomic::Ordering::SeqCst);
        run.settle();
        assert!(run.sees("Looks like Slack"));
        // Locking forgets what was being filled.
        run.window.lock(None);
        assert!(run.window.fill.is_none());
    }

    #[test]
    fn typing_that_stopped_is_said() {
        let (mut run, hands, asked) = filling(TestWindow::unlocked(&[named("s", "Slack", 0)]));
        hands.fails.store(true, std::sync::atomic::Ordering::SeqCst);
        run.frame(vec![ENTER]);
        typed(&mut run, &hands);
        let said = (0..20).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            run.sees("Slack went away.")
        });
        assert!(said && asked.borrow().said.last().unwrap() == "show");
    }

    fn trashed() -> serde_json::Value {
        fixtures::cipher("g", "Gone", &serde_json::json!({ "reprompt": 0, "deletedDate": "2020-01-01T00:00:00.000000Z" }))
    }

    fn idle(run: &mut TestWindow) {
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.sync == Sync::Done));
        run.settle();
    }

    #[test]
    fn an_item_is_deleted_only_after_the_question_and_goes_to_the_trash() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        let delete = run._server.mock("PUT", "/api/ciphers/o/delete").with_status(200).create();
        run.click("Ordinary");
        run.click(t("detail.edit"));
        run.scroll_down(egui::pos2(950.0, 500.0));
        run.click(t("edit.move_to_trash"));
        assert!(run.sees(t("delete.body_trash")), "Move to trash did not ask first");
        run.click(t("delete.cancel"));
        assert!(!run.sees(t("delete.body_trash")));
        assert!(matches!(run.open_of().mode, crate::pane::PaneMode::Edit(_)), "Cancel lost the form");
        run.click(t("edit.move_to_trash"));
        run.click(t("delete.confirm_trash"));
        idle(&mut run);
        delete.assert();
        assert!(!run.sees(t("delete.body_trash")), "the question stayed after the answer");
    }

    #[test]
    fn a_refused_delete_is_said_in_the_question_and_can_be_tried_again() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run._server.mock("PUT", "/api/ciphers/o/delete").with_status(400).create();
        run.click("Ordinary");
        run.click(t("detail.edit"));
        run.scroll_down(egui::pos2(950.0, 500.0));
        run.click(t("edit.move_to_trash"));
        run.click(t("delete.confirm_trash"));
        idle(&mut run);
        assert!(run.sees("The server didn't take the change, so nothing changed."));
        assert!(run.sees(t("delete.confirm_trash")), "the question closed on a refusal");
    }

    #[test]
    fn the_rail_leaves_out_kinds_with_nothing_in_them() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        assert!(run.sees(t("sidebar.cards")) && run.sees(t("sidebar.trash")), "the design's rows are always there");
        assert!(!run.sees(t("sidebar.identities")) && !run.sees(t("sidebar.ssh_keys")));
        let mut run = TestWindow::unlocked(&[fixtures::cipher("s", "Server", &serde_json::json!({
            "reprompt": 0, "type": 5, "login": null,
            "sshKey": { "privateKey": fixtures::enc("k"), "publicKey": fixtures::enc("p"), "keyFingerprint": fixtures::enc("f") }
        }))]);
        assert!(run.sees(t("sidebar.ssh_keys")), "a kind with an item in it is left out");
    }

    #[test]
    fn the_trash_lists_what_was_deleted_and_puts_it_back_or_deletes_it_for_good() {
        let mut run = TestWindow::unlocked(&[open_one(), trashed()]);
        let restore = run._server.mock("PUT", "/api/ciphers/g/restore").with_status(200).create();
        let purge = run._server.mock("DELETE", "/api/ciphers/g").with_status(200).create();
        assert!(!run.sees("Gone"), "a trashed item is in the vault's list");
        run.click(t("sidebar.trash"));
        idle(&mut run);
        assert!(!run.sees("Ordinary"), "the Trash lists the vault");
        run.click("Gone");
        assert!(run.sees(t("detail.trash_title")), "the trashed item opened as a live one");
        assert!(!run.sees("u@example.com"), "a trashed item shows its username");
        run.click(t("list.restore"));
        idle(&mut run);
        restore.assert();
        assert!(run.window.screen_open().is_none(), "the restored item stayed open");

        run.click("Gone");
        run.click(t("list.purge"));
        assert!(run.sees(t("delete.body_forever")), "Delete forever did not ask first");
        run.click(t("delete.confirm_forever"));
        idle(&mut run);
        purge.assert();
        run.click(t("sidebar.all_items"));
        assert!(run.sees("Ordinary"));
    }

    fn vault_of(run: &TestWindow) -> &VaultScreen {
        let MacScreen::Vault(v) = &run.window.screen else { panic!("locked") };
        v
    }

    fn press_new(run: &mut TestWindow) {
        run.settle();
        let plus = run.ctx.read_response(deskwarden_ui::vault_window::item_list::new_button_id()).expect("no +").rect;
        run.click_at(plus.center());
        run.settle();
    }

    /// The server takes one new item, called `name`.
    fn takes_one(run: &mut TestWindow, name: &str) -> deskwarden_core::test_http::Mock {
        let made = fixtures::cipher("new-1", name, &serde_json::json!({ "reprompt": 0 }));
        // It is in the vault from then on, beside what was there.
        let mut body: serde_json::Value = serde_json::from_str(&fixtures::sync_body()).unwrap();
        body["ciphers"] = serde_json::json!([open_one(), made]);
        run._server.mock("GET", "/api/sync?excludeDomains=true").with_body(body.to_string()).expect_at_least(0).create();
        run._server.mock("POST", "/api/ciphers").with_body(made.to_string()).create()
    }

    fn name_it(run: &mut TestWindow, name: &str) {
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        v.form().expect("a form").name = name.into();
        run.settle();
    }

    #[test]
    fn a_new_login_is_made_from_the_menu_and_opens_once() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        let post = takes_one(&mut run, "Brand new");
        run.click("Ordinary");
        press_new(&mut run);
        run.click(&ItemKind::Login.label());
        run.settle();
        assert!(run.window.screen_open().is_none() && vault_of(&run).adding.is_some(), "no empty form");
        name_it(&mut run, "Brand new");
        run.click("Save changes");
        run.until(|w| w.screen_open() == Some("new-1"));
        post.assert();
        assert!(vault_of(&run).adding.is_none());
    }

    #[test]
    fn a_refused_new_item_keeps_its_form() {
        let mut run = TestWindow::unlocked(&[]);
        run._server.mock("POST", "/api/ciphers").with_status(400).create();
        run.window.start_new(ItemKind::SecureNote);
        name_it(&mut run, "Kept");
        run.click("Save changes");
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.adding.as_ref().is_some_and(|new| !new.saving)));
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        assert_eq!(v.form().unwrap().name, "Kept");
    }

    #[test]
    fn what_was_typed_is_not_thrown_away_by_another_row_or_esc() {
        let mut run = TestWindow::unlocked(&[open_one(), protected()]);
        let esc = || egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        for (make, leave) in [(true, true), (true, false), (false, true), (false, false)] {
            if make {
                run.window.start_new(ItemKind::Login);
            } else {
                run.window.open_item("Ordinary");
                run.window.edit_open_item();
            }
            name_it(&mut run, "Half typed");
            if leave {
                run.click("Protected");
            } else {
                run.frame(vec![esc()]);
            }
            run.settle();
            let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
            let form = v.form().expect("the form was closed");
            assert!(form.name == "Half typed" && form.discard_prompt, "new {make}, row {leave}: it did not ask");
            (v.adding, v.open) = (None, None);
            run.settle();
        }
    }

    #[test]
    fn command_n_asks_what_to_add() {
        let mut run = TestWindow::unlocked(&[]);
        run.frame(vec![egui::Event::Key { key: egui::Key::N, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        run.settle();
        assert!(run.sees(t("new_item.title")));
        run.click(t("new_item.card"));
        run.settle();
        assert!(!run.sees(t("new_item.title")) && vault_of(&run).adding.is_some());
    }

    /// The form over a fetched record called `name`.
    fn received(run: &mut TestWindow, name: &str) {
        press_new(run);
        run.click(t("record.import_from_send_label"));
        run.settle();
        assert!(run.sees(t("record.import_heading")));
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        let form = v.received.as_mut().unwrap();
        (form.draft.link, form.in_flight) = ("https://example.com/#/send/a/b".into(), true);
        let record = deskwarden_core::record::Record {
            name: name.into(),
            username: Some("dana".into()),
            password: Some(Zeroizing::new("hunter2".into())),
            uri: None,
            notes: None,
            totp_sealed: None,
            not_after: None,
        };
        run.tell(WorkerTold::Received(Ok(deskwarden_core::record::payload::write_json(&record))));
    }

    #[test]
    fn a_received_record_is_saved_as_a_new_item() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        let post = takes_one(&mut run, "From Dana");
        received(&mut run, "From Dana");
        assert!(!run.sees("hunter2"), "a stranger's password is on screen");
        run.click(record_ui::import_submit_label());
        run.until(|w| w.screen_open() == Some("new-1"));
        post.assert();
        assert!(vault_of(&run).received.is_none());
    }

    #[test]
    fn a_received_record_replaces_one_of_the_same_name_only_when_told_to() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        takes_one(&mut run, "Ordinary");
        let delete = run._server.mock("PUT", "/api/ciphers/o/delete").with_status(200).create();
        received(&mut run, "Ordinary");
        run.click(record_ui::import_submit_label());
        run.settle();
        assert!(!vault_of(&run).received.as_ref().unwrap().in_flight, "it went ahead unanswered");
        run.click(record_ui::replace_label());
        run.click(record_ui::import_submit_label());
        run.until(|w| w.screen_open() == Some("new-1"));
        delete.assert();
    }

    #[test]
    fn a_link_to_another_server_is_refused_in_the_form() {
        let mut run = TestWindow::unlocked(&[]);
        press_new(&mut run);
        run.click(t("record.import_from_send_label"));
        run.settle();
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        v.received.as_mut().unwrap().draft.link = "https://elsewhere.example/#/send/abc/AAAAAAAAAAAAAAAAAAAAAA".into();
        run.settle();
        run.click(record_ui::fetch_label());
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.received.as_ref().is_some_and(|f| f.failure.is_some())));
    }

    #[test]
    fn the_whole_trash_is_emptied_only_after_the_question() {
        let mut run = TestWindow::unlocked(&[open_one(), trashed()]);
        let purge = run._server.mock("DELETE", "/api/ciphers/g").with_status(200).create();
        run.click(t("sidebar.trash"));
        idle(&mut run);
        run.click(t("list.empty_trash"));
        run.settle();
        run.click(t("trash.cancel"));
        run.settle();
        assert!(run.window.is_unlocked() && !run.sees(t("trash.title")), "Cancel did not close it");
        run.click(t("list.empty_trash"));
        run.settle();
        assert!(run.sees(t("trash.title")));
        run.click(t("trash.confirm"));
        idle(&mut run);
        purge.assert();
        assert!(!run.sees(t("trash.title")));
    }

    /// A window over an account that shares "Acme VPN" with Bob, knows Anna,
    /// and may read "Their Wi-Fi", which someone else shares. Its files are in
    /// the folder.
    fn sharing(tag: &str) -> (TestWindow, ScratchDir) {
        let dir = ScratchDir::new(tag);
        let mut run = TestWindow::locked_with(&[open_one()], TouchId::system(None), Some(dir.join("remembered.json")));
        fixtures::shares_both_ways(&mut run._server, &dir.join("sharing_state.json"), vec![open_one()]);
        let url = run._server.url();
        run.window.sign_in(&url, fixtures::EMAIL, PASSWORD);
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.people.pane.view.as_ref().is_some_and(|view| view.available)));
        (run, dir)
    }

    fn vault_mut(run: &mut TestWindow) -> &mut VaultScreen {
        let MacScreen::Vault(v) = &mut run.window.screen else { panic!("locked") };
        v
    }

    /// An item matched on Windows to an app that types `sequence`.
    fn matched(sequence: &str) -> serde_json::Value {
        let app = json!({ "process": "Slack.exe", "trigger": "prompt", "sequence": sequence }).to_string();
        let field = json!({ "type": 0, "name": fixtures::enc("deskwarden:app-match"), "value": fixtures::enc(&app) });
        fixtures::cipher("m", "Matched", &json!({ "reprompt": 0, "fields": [field] }))
    }

    /// The form over `matched`, with its sequence open in the builder.
    fn building() -> TestWindow {
        let mut run = TestWindow::unlocked(&[matched("{USERNAME}{TAB}{PASSWORD}")]);
        run.click("Matched");
        run.click(t("detail.edit"));
        let form = vault_mut(&mut run).form().expect("the form");
        assert_eq!(form.app.as_ref().expect("matched").sequence, "{USERNAME}{TAB}{PASSWORD}");
        form.name = "Renamed".into();
        run.scroll_to(sequence_edit_button());
        run.click(sequence_edit_button());
        run.settle();
        assert!(matches!(run.open_of().mode, PaneMode::Sequence(_, Some(_))), "the builder did not open");
        run
    }

    #[test]
    fn the_sequence_builder_hands_its_steps_back_to_the_form_it_was_opened_from() {
        let mut run = building();
        let PaneMode::Sequence(builder, _) = &mut vault_mut(&mut run).open.as_mut().unwrap().mode else { unreachable!() };
        builder.sequence = "{PASSWORD}{ENTER}".into();
        run.settle();
        run.click(sequence_builder::save_label());
        run.settle();
        let form = vault_mut(&mut run).form().expect("back in the form");
        assert_eq!((form.name.as_str(), form.app.as_ref().unwrap().sequence.as_str()), ("Renamed", "{PASSWORD}{ENTER}"));
        assert!(matches!(run.open_of().mode, PaneMode::Edit(_)));
    }

    #[test]
    fn leaving_the_sequence_builder_keeps_the_form_as_it_was() {
        let mut run = building();
        run.click(sequence_builder::discard_label());
        run.settle();
        assert!(matches!(run.open_of().mode, PaneMode::Edit(_)));
        let form = vault_mut(&mut run).form().expect("back in the form");
        assert_eq!((form.name.as_str(), form.app.as_ref().unwrap().sequence.as_str()), ("Renamed", "{USERNAME}{TAB}{PASSWORD}"));
    }

    #[test]
    fn a_picture_is_chosen_from_the_form_and_the_form_stays_open() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary");
        run.click(t("detail.edit"));
        vault_mut(&mut run).form().unwrap().name = "Renamed".into();
        let v = vault_mut(&mut run);
        v.icon = Some(IconPick::over(&v.vault.items[0], None));
        let folder = ScratchDir::new("mac-icon");
        let (bad, good) = (folder.path().join("a.txt"), folder.path().join("a.png"));
        std::fs::write(&bad, "not a picture").unwrap();
        let blue = item_icon::choice_from_rgba(16, 16, &[20, 60, 200, 255].repeat(256)).unwrap();
        let item_icon::IconChoice::Png { png } = &blue else { unreachable!() };
        std::fs::write(&good, deskwarden_core::record::seal::base64_from(png).unwrap()).unwrap();
        run.settle();

        // Cancelled, then a file that is no picture: it says so and stays.
        run.window.dialogs = Dialogs::answered_by(|_| None);
        run.click(t("icon.choose_file"));
        run.settle();
        assert!(vault_mut(&mut run).icon.as_ref().unwrap().form.error.is_none());
        run.window.dialogs = Dialogs::answered_by(move |_| Some(bad.clone()));
        run.click(t("icon.choose_file"));
        run.settle();
        assert!(vault_mut(&mut run).icon.as_ref().unwrap().form.error.is_some() && !run.open_of().saving);

        run.window.dialogs = Dialogs::answered_by(move |_| Some(good.clone()));
        run.click(t("icon.choose_file"));
        // It is sent, and this server takes no writes.
        run.until(|w| {
            let MacScreen::Vault(v) = &w.screen else { return false };
            v.icon.as_ref().is_some_and(|pick| pick.form.error == Some(icon_modal::write_failed_sentence()))
        });
        assert!(!run.open_of().icon_write && !run.open_of().saving);

        let open = vault_mut(&mut run).open.as_mut().unwrap();
        (open.saving, open.icon_write) = (true, true);
        let mut vault = vault_mut(&mut run).vault.clone();
        vault.items[0] = crate::icon_pick::written(&vault.items[0], &blue.to_field_value());
        run.tell(WorkerTold::Saved(vault));
        assert!(vault_mut(&mut run).icon.is_none());
        let item = vault_mut(&mut run).vault.items[0].clone();
        let form = vault_mut(&mut run).form().expect("the form closed");
        assert_eq!(form.name, "Renamed");
        // And its own Save keeps the picture.
        assert_eq!(item_icon::chosen_icon(&form.apply_to(&item)), Some(blue));
    }

    #[test]
    fn the_list_says_which_items_are_shared_and_which_are_someone_elses() {
        use deskwarden_core::rest::sharing::{PersonEntry, PersonState, ReceivedEntry, RecordEntry, SharingView};
        let mut run = TestWindow::unlocked(&[named("a", "Mine", 0), named("b", "Asked", 0), named("c", "Theirs", 0)]);
        let tags = |run: &mut TestWindow, words: &str| run.frame(vec![]).iter().filter(|(text, _)| text == words).count();
        let shared = tags(&mut run, item_list::shared_pill());
        assert_eq!(tags(&mut run, item_list::view_only_chip()), 0);
        let person = |email: &str, state| PersonEntry { email: email.into(), state, expires_at: None, authenticated: true };
        let record = |id: &str, who: &str| RecordEntry { item_id: id.into(), people: vec![who.into()] };
        vault_mut(&mut run).people.pane.view = Some(SharingView {
            available: true,
            people: vec![person("bob@x.io", PersonState::Shared), person("eve@x.io", PersonState::Invited)],
            records: vec![record("a", "bob@x.io"), record("b", "eve@x.io")],
            received: vec![ReceivedEntry { item_id: "c".into(), from: "ann@x.io".into(), verified: true, organization_id: "o".into() }],
            ..SharingView::default()
        });
        // Each is in its folder, under the person's name.
        run.click(t("sidebar.shared_by_me"));
        assert!(run.sees("bob@x.io") && run.sees("eve@x.io") && !run.sees("Theirs"), "{:?}", run.frame(vec![]));
        run.click(t("sidebar.received"));
        assert!(run.sees("Theirs") && run.sees("ann@x.io") && !run.sees("Mine"), "{:?}", run.frame(vec![]));
        run.click(t("sidebar.all_items"));
        // Only invited is not shared yet.
        assert_eq!(tags(&mut run, item_list::shared_pill()), shared + 1);
        assert_eq!(tags(&mut run, item_list::view_only_chip()), 1);
    }

    #[test]
    fn a_short_name_is_whole_in_the_form_of_a_small_window() {
        let mut run = TestWindow::unlocked(&[named("g", "GitHub", 0)]);
        run.size = egui::vec2(1024.0, 653.0);
        run.click("GitHub");
        // Its button is a picture alone at this size.
        run.window.edit_open_item();
        run.settle();
        let on_screen = run.frame(vec![]);
        let save = on_screen.iter().find(|(text, _)| text == t("edit.save_button")).expect("Save").1;
        let name = on_screen.iter().find(|(text, at)| text == "GitHub" && at.left() > 632.0).expect("the name").1;
        assert!(name.right() < save.left() - 28.0, "{name:?} runs under {save:?}");
    }

    /// A window that may type, and what it typed.
    fn may_type() -> (TestWindow, std::sync::Arc<fill::tests::Pretend>) {
        let mut run = TestWindow::unlocked(&[named("s", "Slack", 0)]);
        let hands = fill::tests::pretend();
        run.window.filler = Some(Filler::over(hands.clone(), || {}));
        (run, hands)
    }

    #[test]
    fn a_sequence_is_tried_out_with_made_up_words_in_this_window_alone() {
        let (mut run, hands) = may_type();
        let ctx = run.ctx.clone();
        run.window.try_out(&ctx, "{USERNAME}{TAB}{PASSWORD}");
        run.frame(vec![]);
        run.frame(vec![]);
        // What is typed lands in its box, Tab and all.
        let tab = egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        run.frame(vec![egui::Event::Text("sample-user".into()), tab, egui::Event::Text("not-a-real-passwor".into())]);
        // The typing is over by now, and its last letter comes late.
        for _ in 0..20 {
            run.frame(vec![]);
        }
        assert!(!run.window.trying().unwrap().is_over());
        run.frame(vec![egui::Event::Text("d".into())]);
        run.until(|w| w.trying().is_some_and(TryOut::is_over));
        let trying = run.window.trying().unwrap();
        assert_eq!((trying.arrived.as_str(), &trying.failure), ("sample-user\tnot-a-real-password", &None));
        assert_eq!(*hands.typed.lock().unwrap(), ["here: sample-user<TAB>not-a-real-password"]);
        run.window.close_dialogs();
        run.settle();
        assert!(run.window.trying().is_none() && !run.sees("sample-user"));
    }

    #[test]
    fn a_try_out_needs_macos_to_let_this_app_type_and_ends_with_the_vault() {
        let (mut run, hands) = may_type();
        let ctx = run.ctx.clone();
        hands.allowed.store(false, std::sync::atomic::Ordering::SeqCst);
        run.window.try_out(&ctx, "{USERNAME}");
        run.settle();
        assert!(run.window.trying().is_none() && hands.asked.load(std::sync::atomic::Ordering::SeqCst));
        assert!(run.sees(t("mac.fill_not_allowed")) && hands.typed.lock().unwrap().is_empty());

        hands.allowed.store(true, std::sync::atomic::Ordering::SeqCst);
        run.window.try_out(&ctx, "{USERNAME}");
        assert!(run.window.trying().is_some());
        run.window.lock(None);
        run.settle();
        assert!(run.window.trying().is_none());
    }

    #[test]
    fn a_new_items_steps_can_be_tried_out_from_its_form() {
        let (mut run, _) = may_type();
        run.window.start_new(ItemKind::Login);
        let app = deskwarden_core::app_match::AppMatch::from_field_value(
            &json!({ "process": "Slack.exe", "trigger": "prompt", "sequence": "{USERNAME}" }).to_string(),
        );
        let mut app = AppMatchDraft::from_match(&app.unwrap());
        app.sequence_open = true;
        vault_mut(&mut run).form().unwrap().app = Some(app);
        run.settle();
        run.scroll_to(app_sequence_rehearse());
        run.click(app_sequence_rehearse());
        run.until(|w| w.trying().is_some_and(TryOut::is_over));
    }

    #[test]
    fn a_copy_of_an_item_opens_as_a_new_one_and_a_folder_chip_lists_the_folder() {
        let mut run = TestWindow::unlocked(&[named("s", "Slack", 0)]);
        run.click("Slack");
        let item = vault_mut(&mut run).vault.items[0].clone();
        if !crate::reaches_other_apps() {
            assert!(!run.sees(t("detail.fill")), "a button for what it cannot do");
        } else {
            run.click(t("detail.fill"));
            assert!(run.sees(&deskwarden_ui::vault_window::detail::fill_toast(&item)));
        }
        let mut mode = PaneMode::Read;
        let asked = crate::pane::read_action(DetailAction::Clone, &item, &TotpState::NoSecret, &mut mode);
        let Some(PaneAsk::Clone(draft)) = asked else { panic!("no copy") };
        assert_eq!(draft.name, tf("vault.clone_name", &[("name", "Slack")]));
        assert_eq!(draft.username, "u@example.com");
        let folder = crate::pane::read_action(DetailAction::ShowFolder("f1".into()), &item, &TotpState::NoSecret, &mut mode);
        assert!(matches!(folder, Some(PaneAsk::Folder(id)) if id == "f1"));
    }

    /// Presses `action` on the open item's SHARING card.
    fn press_sharing(run: &mut TestWindow, action: DetailAction) -> Option<PersonStep> {
        let v = vault_mut(run);
        let id = v.open.as_ref().expect("an open item").id.clone();
        let item = v.vault.items.iter().find(|i| i.id == id).expect("in the vault").clone();
        v.people.press(action, &item, &v.vault.items)
    }

    #[test]
    fn a_record_is_shared_with_someone_from_its_dialog() {
        use deskwarden_core::test_http::Matcher;
        let (mut run, dir) = sharing("mac-share");
        let took = run
            ._server
            .mock("PUT", "/api/ciphers/s1/collections")
            .match_body(Matcher::Json(json!({ "collectionIds": ["c-bob", "c-anna"] })))
            .with_body(fixtures::shared_cipher("s1", "Acme VPN", &["c-bob", "c-anna"]).to_string())
            .expect(1)
            .create();
        run.click("Acme VPN");
        assert!(run.sees("bob@example.com"), "the card does not say who has it: {:?}", run.frame(vec![]));
        assert_eq!(press_sharing(&mut run, DetailAction::ShareRecord), None);
        run.settle();
        type_text(&mut run, "anna@example.com");
        run.click(share_ui::share_button());
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.people.pane.toast.is_some()));
        took.assert();
        assert!(vault_mut(&mut run).people.pane.dialog.is_none(), "the dialog stayed up over a share that worked");
        let kept = deskwarden_core::sent_history::SentHistory::load(&dir.join("sent_history.json"));
        assert_eq!(kept.entries.iter().map(|e| e.recipient.as_str()).collect::<Vec<_>>(), ["anna@example.com"]);
        assert_eq!(vault_mut(&mut run).sends.history().entries.len(), 1, "the window does not know whom it shared with");
    }

    #[test]
    fn a_refused_share_says_so_in_the_dialog_and_a_refused_stop_on_the_card() {
        let (mut run, _dir) = sharing("mac-share-refused");
        run._server.mock("PUT", "/api/ciphers/s1/collections").with_status(500).create();
        run.click("Acme VPN");
        press_sharing(&mut run, DetailAction::ShareRecord);
        run.settle();
        type_text(&mut run, "anna@example.com");
        run.click(share_ui::share_button());
        let error = |w: &MacWindow| match &w.screen {
            MacScreen::Vault(v) => v.people.pane.dialog.as_ref().and_then(|d| d.error.clone()),
            _ => None,
        };
        run.until(|w| error(w).is_some());
        assert!(run.window.is_unlocked());
        vault_mut(&mut run).people.pane.dialog = None;
        press_sharing(&mut run, DetailAction::ConfirmStopSharing("bob@example.com".into()));
        run.until(|w| matches!(&w.screen, MacScreen::Vault(v) if v.people.pane.notice.is_some()));
        assert!(vault_mut(&mut run).people.pane.stopping.is_none(), "it still says it is stopping");
        assert_eq!(run.open_of().id, "s1");
    }

    #[test]
    fn the_shared_page_lists_the_people_and_a_link_is_asked_about_before_it_is_taken() {
        let (mut run, _dir) = sharing("mac-shared-page");
        run.click(t("sidebar.sends"));
        assert!(run.sees("Acme VPN"), "what is shared with people is not on the page: {:?}", run.frame(vec![]));
        run.click(t("sidebar.invitations"));
        assert!(run.sees("Their Wi-Fi"), "what is shared with this account is not listed: {:?}", run.frame(vec![]));
        vault_mut(&mut run).people.pane.paste = Zeroizing::new("not a link".into());
        run.settle();
        assert_eq!(vault_mut(&mut run).people.pane.paste.as_str(), "not a link", "the box lost what was typed");
        assert!(!vault_mut(&mut run).people.is_asking());
    }

    #[test]
    fn a_record_that_came_home_under_another_id_stays_open() {
        let mut run = TestWindow::unlocked(&[open_one()]);
        run.click("Ordinary");
        let v = vault_mut(&mut run);
        v.people.pane.stopping = Some(("o".into(), "bob@example.com".into()));
        let mut vault = v.vault.clone();
        vault.items[0].id = "home".into();
        run.tell(WorkerTold::People {
            report: SharingReport::Stopped { email: "bob@example.com".into(), result: Ok(Some("home".into())) },
            vault: Some(vault),
        });
        assert_eq!(run.open_of().id, "home");
    }

    /// Letting someone back in reaches everything shared with them, so one
    /// protected record among those asks for the master password.
    #[test]
    fn letting_someone_back_in_asks_first_when_they_had_a_protected_record() {
        use deskwarden_core::rest::sharing::{PersonState, SharingView};
        let mut run = TestWindow::unlocked(&[open_one(), protected()]);
        run.click("Ordinary");
        let view: SharingView = serde_json::from_value(json!({
            "available": true, "reason": null, "rosterVisibleToRecipients": false, "canMintInvites": false,
            "people": [{ "email": "bob@example.com", "state": PersonState::Gone }],
            "records": [{ "itemId": "o", "people": ["bob@example.com"] }, { "itemId": "p", "people": ["bob@example.com"] }],
            "received": [], "waiting": []
        }))
        .expect("a view");
        vault_mut(&mut run).people.pane.view = Some(view);
        let again = PersonStep::Reinvite("bob@example.com".into());
        assert_eq!(press_sharing(&mut run, DetailAction::Reinvite("bob@example.com".into())), Some(again.clone()));
        assert!(vault_mut(&mut run).people.take_steps().is_empty(), "it was sent before the password was given");
        let open = vault_mut(&mut run).open.as_mut().unwrap();
        (open.guarded, open.then_let_in) = (true, Some(again));
        assert!(run.sees(share_ui::reinvite_label()), "the button does not say what it does");
        run.window.hear(WorkerTold::Checked { item: "o".into(), right: false });
        assert!(vault_mut(&mut run).people.take_steps().is_empty(), "a wrong password let someone in");
        run.window.hear(WorkerTold::Checked { item: "o".into(), right: true });
        assert_eq!(vault_mut(&mut run).people.take_steps().len(), 1);
    }

    #[test]
    fn forgetting_someone_asks_only_when_something_is_shared_with_them() {
        let (mut run, _dir) = sharing("mac-forget");
        let v = vault_mut(&mut run);
        let history = deskwarden_core::sent_history::SentHistory::default();
        assert!(v.people.forget("nobody@example.com", None, &v.vault.items, &history, false), "there was nothing to ask about");
        assert!(!v.people.forget("bob@example.com", None, &v.vault.items, &history, false));
        assert!(v.people.is_asking());
        run.settle();
        assert!(run.sees(t("record.forget_keep")), "the question is not on screen: {:?}", run.frame(vec![]));
        run.click(t("record.forget_keep"));
        assert!(!vault_mut(&mut run).people.is_asking() && vault_mut(&mut run).people.take_steps().is_empty());
    }
}
