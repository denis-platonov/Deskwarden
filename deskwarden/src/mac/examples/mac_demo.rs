//! The Mac window over a made-up vault on a fake server, photographing itself
//! into the folder named by the first argument. CI runs it on a real Mac and
//! keeps the pictures.
//!
//! ```text
//! cargo run -p deskwarden-mac --example mac_demo -- target/mac-pictures
//! ```
//!
//! With `stay` after the folder it only signs in, and stays open to be used.
//! With `allow` after that it also turns Fill on where that is a switch.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use deskwarden_core::rest::backend::fixtures::{self, cipher, enc};
use deskwarden_core::look::{SidebarStyle, ThemeChoice};
use deskwarden_core::test_http::MockServer;
use deskwarden_core::vault_bridge::ItemKind;
use deskwarden_core::lock_reason::AwayEvent;
use deskwarden_mac::desktop::Desktop;
use deskwarden_mac::dialogs::{Dialogs, Pick};
use deskwarden_mac::fill::{Filler, Target};
use deskwarden_mac::{clip::Clip, touch::TouchId, window::MacWindow};
use deskwarden_ui::settings_screen::Page;
use eframe::egui;
use serde_json::json;

/// How long each screen is drawn before its picture: the design's entrances
/// take up to half a second.
const SETTLE: Duration = Duration::from_millis(1500);

/// The pictures, in order: a file name and the item open in it.
const SHOTS: &[(&str, Option<&str>)] = &[
    ("1-sign-in", None),
    ("2-vault", None),
    ("3-login", Some("GitHub")),
    ("4-protected", Some("Bank")),
    ("5-card", Some("Everyday Visa")),
    ("5b-edit", Some("GitHub")),
    ("5b2-try-out", Some("GitHub")),
    ("5c-settings", None),
    ("5c2-shortcuts", None),
    ("5c3-japanese", None),
    ("5c4-greek", None),
    ("5d-security", None),
    ("5e-dark-vault", None),
    ("5f-add-code", Some("Почта")),
    ("5g-delete", Some("Wi-Fi at home")),
    ("5h-trash", None),
    ("5h2-new-login", None),
    ("5h3-new-card", None),
    ("5i-share", Some("GitHub")),
    ("5i1-share-link", Some("GitHub")),
    ("5i2-shared-item", Some("Acme VPN")),
    ("5i3-share-with-someone", Some("Acme VPN")),
    ("5j-shared", None),
    ("5j2-shared-with-me", None),
    ("5k-health", None),
    ("5l-import-export", None),
    ("5m-import", None),
    ("5n-fill", None),
    ("6-locked", None),
];

fn vault(sharing: &std::path::Path) -> MockServer {
    let (mut server, _) = fixtures::signed_in_with_no_sync_route();
    let login = |id: &str, name: &str, user: &str, uri: &str, reprompt: u8, favorite: bool| {
        cipher(
            id,
            name,
            &json!({
                "reprompt": reprompt,
                "favorite": favorite,
                "login": {
                    "username": enc(user),
                    "password": enc("correct horse battery"),
                    "totp": enc("JBSWY3DPEHPK3PXP"),
                    "uris": [{ "uri": enc(uri), "match": null }],
                    "fido2Credentials": []
                }
            }),
        )
    };
    let own = vec![
        login("1", "GitHub", "ann@example.com", "https://github.com", 0, true),
        login("2", "Bank", "ann.lee", "https://bank.example", 1, false),
        login("3", "Почта", "ann@example.com", "https://mail.example", 0, false),
        login("4", "A very long name that does not fit on one line of the list", "ann", "https://x.example", 0, false),
        cipher("5", "Everyday Visa", &json!({
            "type": 3, "reprompt": 0, "login": null,
            "card": {
                "cardholderName": enc("Ann Lee"), "brand": enc("Visa"), "number": enc("4111111111111111"),
                "expMonth": enc("4"), "expYear": enc("2030"), "code": enc("123")
            }
        })),
        cipher("6", "Wi-Fi at home", &json!({
            "type": 2, "reprompt": 0, "login": null, "notes": enc("The router is behind the books."),
            "secureNote": { "type": 0 }
        })),
        cipher("7", "Old router", &json!({ "reprompt": 0, "deletedDate": "2026-12-01T09:30:00.000000Z" })),
    ];
    fixtures::shares_both_ways(&mut server, sharing, own);
    let sends = json!({ "data": [
        fixtures::send_row("s1", "GitHub", "2027-01-14T09:00:00.000Z"),
        fixtures::send_row("s2", "Wi-Fi at home", "2026-12-24T18:00:00.000Z"),
    ] });
    server.mock("GET", "/api/sends").with_body(sends.to_string()).expect_at_least(0).create();
    server
}

struct Demo {
    window: MacWindow,
    server: MockServer,
    into: PathBuf,
    shot: usize,
    since: Instant,
    asked: bool,
    started: Instant,
    /// After the last picture: macOS's own open dialog.
    dialog: Option<OpenDialog>,
    /// After that: leaving the Mac, both ways.
    leaving: Option<Leaving>,
    /// The window's size before Fill made it small.
    large: [usize; 2],
    stays: bool,
    /// Whether the vault was, when it was last looked at.
    open: bool,
}

/// macOS's open dialog, opened as the app opens it and closed again, to show
/// that its event loop and the window's live together. The run fails if no
/// answer comes back.
struct OpenDialog {
    answered: std::sync::mpsc::Receiver<Option<PathBuf>>,
    since: Instant,
}

impl OpenDialog {
    fn ask(ctx: &egui::Context) -> Self {
        // The dialog holds the main thread, so nothing on it can give up.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(60));
            eprintln!("the open dialog was never answered, or the hidden app never locked");
            std::process::exit(1);
        });
        let (answer, answered) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        Dialogs::system(move || ctx.request_repaint()).ask(Pick::Open, answer);
        Self { answered, since: Instant::now() }
    }

    /// True once it has been closed.
    fn is_done(&self) -> bool {
        if let Ok(answer) = self.answered.try_recv() {
            assert_eq!(answer, None, "a closed dialog chose a file");
            println!("the open dialog opened and closed");
            return true;
        }
        if self.since.elapsed() > SETTLE {
            close_the_dialog();
        }
        false
    }
}

/// The unlocked app hidden, then told what macOS says when the user leaves. It
/// has to lock while still hidden, when nothing is being drawn.
struct Leaving {
    left: Vec<AwayEvent>,
    asked_to_sign_in: bool,
    hidden: Option<Instant>,
    told: bool,
}

impl Leaving {
    fn both_ways() -> Self {
        let left = vec![AwayEvent::WorkstationLocked, AwayEvent::Suspending];
        Self { left, asked_to_sign_in: false, hidden: None, told: false }
    }

    /// True once it has locked for each.
    fn is_done(&mut self, window: &mut MacWindow, server: &str) -> bool {
        let Some(event) = self.left.last().copied() else { return true };
        match self.hidden {
            None if window.is_unlocked() => {
                window.hide();
                self.hidden = Some(Instant::now());
            }
            None if !self.asked_to_sign_in => {
                self.asked_to_sign_in = true;
                window.sign_in(server, fixtures::EMAIL, "master");
            }
            Some(since) if !self.told && since.elapsed() > SETTLE => {
                assert!(app::is_hidden(), "the app did not hide");
                assert!(window.is_unlocked(), "hiding locked the vault");
                self.told = true;
                app::report(event);
            }
            Some(since) if self.told && !window.is_unlocked() => {
                assert!(app::is_hidden(), "it came back to lock");
                println!("locked while hidden, {:?} after hiding: {event:?}", since.elapsed());
                app::show();
                self.left.pop();
                (self.asked_to_sign_in, self.hidden, self.told) = (false, None, false);
            }
            _ => {}
        }
        false
    }
}

#[cfg(target_os = "macos")]
mod app {
    use deskwarden_core::lock_reason::AwayEvent;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSWorkspace, NSWorkspaceWillSleepNotification};
    use objc2_foundation::{ns_string, NSDistributedNotificationCenter};

    fn this() -> objc2::rc::Retained<NSApplication> {
        NSApplication::sharedApplication(MainThreadMarker::new().expect("the main thread"))
    }

    pub fn is_hidden() -> bool {
        this().isHidden()
    }

    pub fn show() {
        this().unhide(None);
    }

    /// Says it as macOS does, to whoever is listening.
    pub fn report(event: AwayEvent) {
        // SAFETY: a name and no object.
        unsafe {
            match event {
                AwayEvent::Suspending => NSWorkspace::sharedWorkspace()
                    .notificationCenter()
                    .postNotificationName_object(NSWorkspaceWillSleepNotification, None),
                AwayEvent::WorkstationLocked => NSDistributedNotificationCenter::defaultCenter()
                    .postNotificationName_object(ns_string!("com.apple.screenIsLocked"), None),
            }
        }
    }
}

/// Anywhere else there is no desktop to leave.
#[cfg(not(target_os = "macos"))]
mod app {
    pub fn is_hidden() -> bool {
        true
    }

    pub fn show() {}

    pub fn report(_: deskwarden_core::lock_reason::AwayEvent) {}
}

#[cfg(target_os = "macos")]
fn close_the_dialog() {
    if let Some(main) = objc2::MainThreadMarker::new() {
        objc2_app_kit::NSApplication::sharedApplication(main).abortModal();
    }
}

#[cfg(not(target_os = "macos"))]
fn close_the_dialog() {}

impl Demo {
    fn next(&mut self, ctx: &egui::Context) {
        self.shot += 1;
        self.since = Instant::now();
        self.asked = false;
        self.window.close_dialogs();
        match SHOTS.get(self.shot) {
            None => self.dialog = Some(OpenDialog::ask(ctx)),
            Some(("5b-edit", Some(item))) => {
                self.window.open_item(item);
                self.window.edit_open_item();
            }
            Some(("5b2-try-out", Some(item))) => {
                self.window.open_item(item);
                self.window.try_out(ctx, "{USERNAME}{TAB}{PASSWORD}");
            }
            Some(("5f-add-code", Some(item))) => {
                self.window.change_settings(ctx, |s| (s.theme, s.sidebar_style) = (ThemeChoice::Light, SidebarStyle::Navy));
                self.window.open_item(item);
                self.window.add_code_to_open_item("JBSW Y3DP EHPK 3PXP");
            }
            Some(("5g-delete", Some(item))) => {
                self.window.open_item(item);
                self.window.ask_to_delete_open_item();
            }
            Some(("5i-share", Some(item))) => {
                self.window.open_item(item);
                self.window.share_open_item();
            }
            Some(("5i1-share-link", Some(item))) => {
                self.window.open_item(item);
                self.window.show_finished_link("https://vault.example/#/send/made-up/link");
            }
            Some(("5i3-share-with-someone", Some(item))) => {
                self.window.open_item(item);
                self.window.share_open_item_with_someone();
            }
            Some((_, Some(item))) => self.window.open_item(item),
            Some(("5c-settings", _)) => self.window.open_settings(Page::General),
            Some(("5c2-shortcuts", _)) => self.window.open_settings(Page::Shortcuts),
            Some(("5c3-japanese", _)) => {
                self.window.change_settings(ctx, |s| s.language = Some("ja".into()));
                self.window.open_settings(Page::General);
            }
            Some(("5c4-greek", _)) => {
                self.window.change_settings(ctx, |s| s.language = Some("el".into()));
                self.window.open_settings(Page::Security);
            }
            Some(("5d-security", _)) => {
                self.window.change_settings(ctx, |s| s.language = None);
                self.window.open_settings(Page::Security);
            }
            Some(("5e-dark-vault", _)) => {
                self.window.change_settings(ctx, |s| (s.theme, s.sidebar_style) = (ThemeChoice::Dark, SidebarStyle::Light));
                self.window.open_settings(Page::Vault);
            }
            Some(("5h-trash", _)) => self.window.show_trash(),
            Some(("5h2-new-login", _)) => self.window.start_new(ItemKind::Login),
            Some(("5h3-new-card", _)) => self.window.start_new(ItemKind::Card),
            Some(("5j-shared", _)) => self.window.show_shared(),
            Some(("5j2-shared-with-me", _)) => self.window.show_received(),
            Some(("5k-health", _)) => self.window.show_health(),
            Some(("5l-import-export", _)) => self.window.open_settings(Page::ImportExport),
            Some(("5m-import", _)) => self.window.open_import(),
            Some(("5n-fill", _)) => {
                let (app, title) = ("GitHub Desktop".into(), "Sign in to GitHub".into());
                let bundle = Some("com.github.GitHubClient".into());
                self.window.start_filling(Target { pid: 0, app, bundle, browser: false, title, page: None, window: None, over: None }, true);
            }
            Some(("6-locked", _)) => self.window.lock(Some("Locked after 15 minutes of no activity")),
            Some((_, None)) => self.window.sign_in_setting_up_touch(&self.server.url(), fixtures::EMAIL, "master"),
        }
    }
}

impl eframe::App for Demo {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.window.raw_input_hook(ctx, input);
    }

    /// As in the app: this runs while the window is hidden, and `ui` does not.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.stays {
            if self.shot == 0 {
                self.next(ctx);
            }
            eframe::App::logic(&mut self.window, ctx, frame);
            if std::mem::replace(&mut self.open, self.window.is_unlocked()) != self.open {
                println!("{}", if self.open { "unlocked" } else { "locked" });
            }
            return;
        }
        self.window.keep_house(ctx);
        ctx.request_repaint();
        if self.dialog.as_ref().is_some_and(OpenDialog::is_done) {
            self.dialog = None;
            self.leaving = Some(Leaving::both_ways());
        }
        let server = self.server.url();
        if self.leaving.as_mut().is_some_and(|leaving| leaving.is_done(&mut self.window, &server)) {
            self.leaving = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.stays {
            return self.window.draw(ui);
        }
        assert!(self.started.elapsed() < Duration::from_secs(180), "stuck before picture {}", self.shot);
        self.window.draw(ui);
        let Some((name, _)) = SHOTS.get(self.shot) else { return };
        if (1..SHOTS.len() - 1).contains(&self.shot) && !self.window.is_unlocked() {
            self.since = Instant::now();
            return;
        }
        if let Some(trying) = self.window.trying() {
            if !trying.is_over() {
                self.since = Instant::now();
                return;
            }
            const TYPED: &str = "sample-user\tnot-a-real-password";
            // The last keys are on their way when the typing says it is over.
            if trying.failure.is_none() && trying.arrived != TYPED && self.since.elapsed() < Duration::from_secs(5) {
                return;
            }
            match &trying.failure {
                None => assert_eq!(trying.arrived, TYPED, "the try-out typed something else"),
                Some(why) if !self.asked => eprintln!("NOT TRIED OUT: {why}"),
                Some(_) => {}
            }
        }
        if self.since.elapsed() >= SETTLE && !self.asked {
            self.asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let picture = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(picture) = picture {
            // Fill makes the window small, and gives it back as it was.
            match *name {
                "5m-import" => self.large = picture.size,
                "5n-fill" => assert!(picture.size[0] < self.large[0] * 2 / 3, "Fill took the whole window: {:?}", picture.size),
                "6-locked" => assert_eq!(picture.size, self.large, "the window did not get its size back"),
                _ => {}
            }
            save(&self.into.join(format!("{name}.png")), &picture);
            self.next(&ctx);
        }
    }
}

fn save(path: &std::path::Path, image: &egui::ColorImage) {
    let file = std::fs::File::create(path).expect("the picture's file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.size[0] as u32, image.size[1] as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    encoder.write_header().and_then(|mut w| w.write_image_data(&bytes)).expect("the picture");
    println!("wrote {}", path.display());
}

fn main() -> eframe::Result {
    env_logger::init();
    let into = PathBuf::from(std::env::args().nth(1).expect("the folder to put the pictures in"));
    std::fs::create_dir_all(&into).expect("the pictures' folder");
    let stays = std::env::args().nth(2).is_some_and(|word| word == "stay");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("io.github.denis_platonov.Deskwarden").with_inner_size([1280.0, 820.0]).with_min_inner_size(deskwarden_mac::look::SMALLEST).with_decorations(!deskwarden_mac::ON_LINUX),
        #[cfg(target_os = "linux")]
        event_loop_builder: deskwarden_mac::linux::through_x11(),
        ..Default::default()
    };
    eframe::run_native(
        "Deskwarden demo",
        options,
        Box::new(move |cc| {
            // Not this Mac's Touch ID: nobody is there to give a finger.
            let kept = into.join("made-up-login.bin");
            let _ = std::fs::remove_file(&kept);
            let touch = TouchId::pretend(deskwarden_core::at_rest::TEST_AT_REST, kept);
            let ctx = cc.egui_ctx.clone();
            #[cfg(not(target_os = "linux"))]
            let desktop = Desktop::system(move || ctx.request_repaint());
            #[cfg(target_os = "linux")]
            let desktop = Some(Desktop::on_linux(&deskwarden_mac::linux::OnlyCopy::unasked(), move || ctx.request_repaint()));
            // Without macOS's leave there is nothing to try out, and asking
            // for it would put a question over every picture.
            let ctx = cc.egui_ctx.clone();
            let filler = Filler::system(move || ctx.request_repaint()).filter(|filler| filler.hands.allowed() || filler.hands.switch().is_some());
            // As the switch in Settings does.
            if let Some(filler) = filler.as_ref().filter(|_| std::env::args().nth(3).is_some_and(|word| word == "allow")) {
                filler.hands.ask_to_be_allowed();
            }
            println!("may type: {}", filler.is_some());
            println!("opens at login: {:?}", desktop.as_ref().map(|d| d.at_login));
            // Its own files, new each time: sharing keeps some.
            let files = std::env::temp_dir().join(format!("deskwarden-demo-{}", std::process::id()));
            std::fs::create_dir_all(&files).expect("the demo's files");
            let server = vault(&files.join("sharing_state.json"));
            let window = MacWindow::new(&cc.egui_ctx, Some(files.join("remembered.json")), Clip::system(), touch).on_desktop(desktop).fill_with(filler);
            Ok(Box::new(Demo { window, server, into, shot: 0, since: Instant::now(), asked: false, started: Instant::now(), dialog: None, leaving: None, large: [0; 2], stays, open: false }))
        }),
    )
}
