//! The window: which screen is up, what the worker answered, and when the
//! vault locks itself.
//!
//! Locking drops everything: the items, the keys and the session. Nothing
//! secret is kept on the Mac yet, so unlocking is signing in again.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use deskwarden_ui::kit::{select, splash, toast};
use eframe::egui::{self, Ui};
use zeroize::Zeroizing;

use crate::auth_view::{self, CodeAsk, CodeForm, SignInForm, Spot};
use crate::clip::{self, Clip};
use crate::icons::SiteIcons;
use crate::look;
use crate::session::{Worker, WorkerAsk, WorkerTold};
use crate::sign_in::{server_address, Remembered};
use crate::vault_view::{self, OpenItem, Sync, VaultAsk, VaultScreen};

/// The vault locks itself after this long without a key or the pointer.
pub const LOCK_AFTER: Duration = Duration::from_secs(15 * 60);

/// How often an unlocked window looks at the time, at the least. The Mac's
/// sleep does not count towards egui's own timers, so this bounds how long a
/// vault stays on screen after waking.
const LOOK_EVERY: Duration = Duration::from_secs(15);

pub struct MacWindow {
    worker: Worker,
    clip: Clip,
    icons: SiteIcons,
    remembered: Remembered,
    store: Option<PathBuf>,
    screen: MacScreen,
    last_active: SystemTime,
    /// The password was taken and the vault is being read: the splash is up.
    opening: bool,
    /// A sentence for the next frame's toast.
    say: Option<String>,
}

enum MacScreen {
    SignIn(SignInForm),
    Code(CodeForm),
    Vault(Box<VaultScreen>),
}

impl MacWindow {
    /// `store` is the file the server and email are remembered in; `None`
    /// remembers nothing.
    pub fn new(ctx: &egui::Context, store: Option<PathBuf>, clip: Clip) -> Self {
        look::apply(ctx);
        let remembered = store.as_deref().map_or_else(Remembered::fresh, Remembered::load);
        let (waker, icon_waker) = (ctx.clone(), ctx.clone());
        Self {
            worker: Worker::start(move || waker.request_repaint()),
            icons: SiteIcons::start(move || icon_waker.request_repaint()),
            clip,
            screen: MacScreen::SignIn(SignInForm::starting_with(&remembered, None)),
            remembered,
            store,
            last_active: SystemTime::now(),
            opening: false,
            say: None,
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

    /// Opens the open item's edit form, as its Edit button does.
    pub fn edit_open_item(&mut self) {
        if let MacScreen::Vault(v) = &mut self.screen {
            if let Some(open) = v.open.as_mut().filter(|o| !o.guarded) {
                if let Some(item) = v.vault.items.iter().find(|i| i.id == open.id) {
                    let draft = deskwarden_ui::vault_window::detail_edit::EditDraft::from_item(item);
                    open.mode = crate::pane::PaneMode::Edit(Box::new(draft));
                }
            }
        }
    }

    /// Back to the lock screen, with nothing left to read.
    pub fn lock(&mut self, why: Option<&str>) {
        self.worker.forget();
        self.icons.forget();
        self.opening = false;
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
                Ok(idle) if idle >= LOCK_AFTER => self.lock(Some("Locked after 15 minutes of no activity")),
                Ok(_) => {}
                // The clock was set back; start counting from here.
                Err(_) => self.last_active = now,
            }
            ctx.request_repaint_after(LOOK_EVERY);
        }
        if ctx.input(|i| !i.events.is_empty()) {
            self.last_active = now;
        }
        while let Some(told) = self.worker.next() {
            self.hear(told);
        }
        self.icons.collect(ctx);
    }

    fn hear(&mut self, told: WorkerTold) {
        match (told, &mut self.screen) {
            (WorkerTold::Opening, _) => self.opening = true,
            (WorkerTold::Unlocked(vault), _) => {
                self.opening = false;
                self.last_active = SystemTime::now();
                self.screen = MacScreen::Vault(Box::new(VaultScreen::new(vault)));
            }
            (WorkerTold::WrongPassword, MacScreen::SignIn(form)) => {
                let key = if form.locked { "login.err_bad_master_password" } else { "login.err_bad_credentials" };
                form.fail(Spot::Password, deskwarden_core::i18n::t(key));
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
                form.trouble = Some(why);
            }
            (WorkerTold::CodeEmailed, MacScreen::Code(form)) => {
                form.busy = false;
                form.sent = true;
            }
            (WorkerTold::Refreshed(vault), MacScreen::Vault(v)) => {
                v.sync = Sync::Done;
                v.trouble = None;
                v.replace(vault);
            }
            (WorkerTold::RefreshFailed(why), MacScreen::Vault(v)) => {
                v.sync = Sync::Failed;
                v.trouble = Some(why);
            }
            (WorkerTold::SignedOut, _) => self.lock(Some("The server ended this session. Sign in again.")),
            (WorkerTold::Checked { item, right }, MacScreen::Vault(v)) => {
                if let Some(open) = v.open.as_mut().filter(|o| o.id == item) {
                    open.checking = false;
                    open.guarded = !right;
                    open.trouble =
                        (!right).then(|| deskwarden_core::i18n::t("login.err_bad_master_password").to_string());
                }
            }
            (WorkerTold::Saved(vault), MacScreen::Vault(v)) => {
                // The saved item is read back from the server, so the form
                // closes on what the vault now holds.
                if let Some(open) = &mut v.open {
                    open.saving = false;
                    open.mode = crate::pane::PaneMode::Read;
                }
                v.replace(vault);
                self.say = Some("Saved".into());
            }
            (WorkerTold::SaveFailed(why), MacScreen::Vault(v)) => {
                if let Some(open) = &mut v.open {
                    open.saving = false;
                }
                self.say = Some(why);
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
        let email = form.email.trim().to_string();
        if email.is_empty() {
            return form.fail(Spot::Email, deskwarden_core::i18n::t("login.enter_email"));
        }
        if form.password.is_empty() {
            return form.fail(Spot::Password, deskwarden_core::i18n::t("login.enter_password"));
        }
        let server = match server_address(form.address()) {
            Ok(server) => server,
            Err(refusal) => return form.fail(Spot::Server, refusal.message()),
        };
        form.busy = true;
        form.trouble = None;
        let password = Zeroizing::new(std::mem::take(&mut form.password));
        self.remembered.server.clone_from(&server);
        self.remembered.email.clone_from(&email);
        if let Some(Err(e)) = self.store.as_deref().map(|path| self.remembered.save(path)) {
            log::warn!("the server and email could not be remembered: {e}");
        }
        let device = self.remembered.device.clone();
        self.worker.ask(WorkerAsk::SignIn { server, email, device, password });
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        look::follow_system(ui.ctx());
        let full = ui.max_rect();
        if let Some(words) = self.say.take() {
            toast::show(ui.ctx(), words);
        }
        select::protect_copies(ui.ctx(), clip::copy_selected);
        match &mut self.screen {
            MacScreen::SignIn(form) => {
                if auth_view::sign_in(ui, form) {
                    self.submit_sign_in();
                }
            }
            MacScreen::Code(form) => {
                let ask = auth_view::code(ui, form);
                match ask {
                    Some(CodeAsk::Back) => self.lock(None),
                    Some(CodeAsk::SendEmail) => {
                        (form.busy, form.trouble, form.sent) = (true, None, false);
                        self.worker.ask(WorkerAsk::EmailCode);
                    }
                    Some(CodeAsk::Submit(factor)) => {
                        (form.busy, form.trouble) = (true, None);
                        let code = Zeroizing::new(std::mem::take(&mut form.code));
                        self.worker.ask(WorkerAsk::Code { factor, code });
                    }
                    None => {}
                }
            }
            MacScreen::Vault(v) => {
                let Remembered { email, server, .. } = &self.remembered;
                match vault_view::draw(ui, v, &mut self.icons, email, server) {
                    Some(VaultAsk::Lock) => self.lock(None),
                    Some(VaultAsk::Refresh) => {
                        v.sync = Sync::Busy;
                        self.worker.ask(WorkerAsk::Refresh);
                    }
                    Some(VaultAsk::Copy(label, value)) => {
                        self.clip.copy(value);
                        toast::show(ui.ctx(), vault_view::copied(&label));
                    }
                    Some(VaultAsk::Check(item, password)) => self.worker.ask(WorkerAsk::Check { item, password }),
                    Some(VaultAsk::Save(item)) => self.worker.ask(WorkerAsk::Save(item)),
                    Some(VaultAsk::Move(item, folder)) => self.worker.ask(WorkerAsk::Move(item, folder)),
                    Some(VaultAsk::Open(url)) => crate::pane::open_in_browser(&url),
                    Some(VaultAsk::Note(words)) => toast::show(ui.ctx(), words),
                    None => {}
                }
            }
        }
        // Over whatever is drawn: shown while the vault opens, then faded.
        splash::host(ui.ctx(), full, self.opening, false);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::tests::{over, TestBoard};
    use crate::session::tests::{vault_server, PASSWORD};
    use deskwarden_core::i18n::t;
    use deskwarden_core::rest::api::SecondFactor;
    use deskwarden_core::rest::backend::fixtures;
    use deskwarden_core::test_http::MockServer;
    use deskwarden_core::vault_cache::VaultSnapshot;
    use egui::{Modifiers, Pos2, Rect, Shape};
    use std::time::Instant;

    const SIZE: egui::Vec2 = egui::vec2(1280.0, 820.0);

    struct TestWindow {
        ctx: egui::Context,
        window: MacWindow,
        board: TestBoard,
        /// Seconds, a tenth more each frame.
        time: f64,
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
            let server = vault_server(ciphers);
            let ctx = egui::Context::default();
            let board = TestBoard::default();
            let window = MacWindow::new(&ctx, None, over(&board, Duration::from_secs(60)));
            let mut run = Self { ctx, window, board, time: 0.0, _server: server };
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
        run.window.keep_house_at(&ctx, start + LOCK_AFTER - Duration::from_secs(1));
        assert!(run.window.is_unlocked(), "control: too early to lock");
        let window = &mut run.window;
        let key = egui::RawInput { events: vec![egui::Event::Text("a".into())], ..Default::default() };
        let _ = ctx.run_ui(key, |ui| window.keep_house_at(ui.ctx(), start + LOCK_AFTER));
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
        for words in [t("auth.headline"), t("auth.brand_foot"), t("login.email_label"), t("login.server_self_hosted")] {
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

    #[test]
    fn a_wrong_password_is_said_under_the_password() {
        let mut run = TestWindow::locked(&[]);
        run.tell(WorkerTold::WrongPassword);
        let said = run.place(t("login.err_bad_credentials"));
        assert!(said.top() > run.place(t("login.master_password_label")).top());
        assert!(said.bottom() < run.place(t("login.server_label")).top());
    }
}
