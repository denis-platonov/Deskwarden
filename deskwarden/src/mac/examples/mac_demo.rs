//! The Mac window over a made-up vault on a fake server, photographing itself
//! into the folder named by the first argument. CI runs it on a real Mac and
//! keeps the pictures.
//!
//! ```text
//! cargo run -p deskwarden-mac --example mac_demo -- target/mac-pictures
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use deskwarden_core::rest::backend::fixtures::{self, cipher, enc};
use deskwarden_core::look::{SidebarStyle, ThemeChoice};
use deskwarden_core::test_http::MockServer;
use deskwarden_mac::dialogs::{Dialogs, Pick};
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
    ("5c-settings", None),
    ("5d-security", None),
    ("5e-dark-vault", None),
    ("5f-add-code", Some("Почта")),
    ("5g-delete", Some("Wi-Fi at home")),
    ("5h-trash", None),
    ("5i-share", Some("GitHub")),
    ("5j-shared", None),
    ("5k-health", None),
    ("5l-import-export", None),
    ("5m-import", None),
    ("6-locked", None),
];

fn vault() -> MockServer {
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
    let mut body: serde_json::Value = serde_json::from_str(&fixtures::sync_body()).expect("the fixture sync");
    body["ciphers"] = json!([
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
    ]);
    server.mock("GET", "/api/sync?excludeDomains=true").with_body(body.to_string()).expect_at_least(0).create();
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
            std::thread::sleep(Duration::from_secs(30));
            eprintln!("the open dialog was never answered");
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
        match SHOTS.get(self.shot) {
            None => self.dialog = Some(OpenDialog::ask(ctx)),
            Some(("5b-edit", Some(item))) => {
                self.window.open_item(item);
                self.window.edit_open_item();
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
            Some((_, Some(item))) => self.window.open_item(item),
            Some(("5c-settings", _)) => self.window.open_settings(Page::General),
            Some(("5d-security", _)) => self.window.open_settings(Page::Security),
            Some(("5e-dark-vault", _)) => {
                self.window.change_settings(ctx, |s| (s.theme, s.sidebar_style) = (ThemeChoice::Dark, SidebarStyle::Light));
                self.window.open_settings(Page::Vault);
            }
            Some(("5h-trash", _)) => self.window.show_trash(),
            Some(("5j-shared", _)) => self.window.show_shared(),
            Some(("5k-health", _)) => self.window.show_health(),
            Some(("5l-import-export", _)) => self.window.open_settings(Page::ImportExport),
            Some(("5m-import", _)) => self.window.open_import(),
            Some(("6-locked", _)) => self.window.lock(Some("Locked after 15 minutes of no activity")),
            Some((_, None)) => self.window.sign_in_setting_up_touch(&self.server.url(), fixtures::EMAIL, "master"),
        }
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        assert!(self.started.elapsed() < Duration::from_secs(120), "stuck before picture {}", self.shot);
        self.window.keep_house(&ctx);
        self.window.draw(ui);
        ctx.request_repaint();
        if self.dialog.as_ref().is_some_and(OpenDialog::is_done) {
            self.dialog = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let Some((name, _)) = SHOTS.get(self.shot) else { return };
        if (1..SHOTS.len() - 1).contains(&self.shot) && !self.window.is_unlocked() {
            self.since = Instant::now();
            return;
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
    let into = PathBuf::from(std::env::args().nth(1).expect("the folder to put the pictures in"));
    std::fs::create_dir_all(&into).expect("the pictures' folder");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 820.0]),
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
            let window = MacWindow::new(&cc.egui_ctx, None, Clip::system(), touch);
            Ok(Box::new(Demo { window, server: vault(), into, shot: 0, since: Instant::now(), asked: false, started: Instant::now(), dialog: None }))
        }),
    )
}
