//! A window that comes up over whatever has the screen to itself, as the Fill
//! panel does. CI runs it over a made-up full-screen app: see
//! scripts/mac/check-full-screen.sh, which leaves it one-word files in the
//! folder it is given. `over` and `plain` bring it up, `away` puts it out of
//! sight, `quit` ends it. The Fill shortcut brings it up as `over` does; macOS
//! gives the keyboard more readily to an app that a person has just called.
//! `lift` asks for the front through accessibility, to compare. It says what
//! is typed into it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use deskwarden_core::settings::Shortcuts;
use deskwarden_mac::desktop::{Call, Desktop};
use deskwarden_mac::panel::HIDES_IN;
use eframe::egui;

struct Probe {
    desktop: Desktop,
    asks: PathBuf,
    lands: Option<Instant>,
    in_front: bool,
}

impl eframe::App for Probe {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(200));
        if let Some(soon) = self.desktop.insist(Instant::now()) {
            ctx.request_repaint_after(soon);
        }
        if self.lands.is_some_and(|at| at.elapsed() >= HIDES_IN) {
            self.lands = None;
            self.desktop.float(false);
        }
        let in_front = self.desktop.is_in_front();
        if std::mem::replace(&mut self.in_front, in_front) != in_front {
            println!("in front: {in_front}");
        }
        for event in ctx.input(|i| i.events.clone()) {
            if let egui::Event::Text(text) = event {
                println!("typed: {text}");
            }
        }
        self.desktop.follow(false, &Shortcuts::default());
        let pressed = std::iter::from_fn(|| self.desktop.next()).any(|call| call == Call::Fill);
        if pressed {
            println!("the shortcut was heard");
        }
        let asked = ["over", "plain", "away", "lift", "quit"].into_iter().find(|w| std::fs::remove_file(self.asks.join(w)).is_ok());
        let Some(word) = asked.or(pressed.then_some("over")) else { return };
        println!("asked: {word}");
        match word {
            "away" => {
                self.desktop.hide();
                self.lands = Some(Instant::now());
            }
            "lift" => lift(),
            "quit" => std::process::exit(0),
            _ => {
                self.desktop.float(word == "over");
                self.desktop.show();
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        ui.heading("Deskwarden's window");
    }
}

/// Not on the main thread, which may have to answer.
#[cfg(target_os = "macos")]
fn lift() {
    use objc2_core_foundation::{CFBoolean, CFRetained, CFString, CFType};
    use std::ptr::NonNull;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> Option<NonNull<CFType>>;
        fn AXUIElementSetAttributeValue(element: &CFType, name: &CFString, value: &CFType) -> i32;
    }
    std::thread::spawn(|| {
        // SAFETY: takes any number, and what it returns is ours to release.
        let Some(app) = (unsafe { AXUIElementCreateApplication(std::process::id() as i32) }) else { return };
        // SAFETY: as above.
        let app = unsafe { CFRetained::from_raw(app) };
        // SAFETY: `app` is an `AXUIElement`; both others are only read.
        let went =
            unsafe { AXUIElementSetAttributeValue(&app, &CFString::from_static_str("AXFrontmost"), CFBoolean::new(true)) };
        println!("through accessibility: {went}");
    });
}

#[cfg(not(target_os = "macos"))]
fn lift() {}

fn main() -> eframe::Result {
    let asks = PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let viewport = egui::ViewportBuilder::default().with_inner_size([600.0, 400.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "over_probe",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let desktop = Desktop::system(move || ctx.request_repaint()).ok_or("this is not a Mac")?;
            Ok(Box::new(Probe { desktop, asks, lands: None, in_front: false }))
        }),
    )
}
