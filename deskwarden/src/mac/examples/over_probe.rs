//! A window that comes up over whatever has the screen to itself, as the Fill
//! panel does. CI runs it over a made-up full-screen app: see
//! scripts/mac/check-full-screen.sh, which leaves it one-word files in the
//! folder it is given. `over` and `plain` bring it up, `away` puts it out of
//! sight, `quit` ends it. The Fill shortcut brings it up as `over` does; macOS
//! gives the keyboard more readily to an app that a person has just called.
//! It says what is typed into it.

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
    field: String,
}

impl eframe::App for Probe {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        self.desktop.focus(input);
    }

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
        self.desktop.follow(false, &Shortcuts::default());
        let pressed = std::iter::from_fn(|| self.desktop.next()).any(|call| call == Call::Fill);
        if pressed {
            println!("the shortcut was heard");
        }
        let asked = ["over", "plain", "away", "quit"].into_iter().find(|w| std::fs::remove_file(self.asks.join(w)).is_ok());
        let Some(word) = asked.or(pressed.then_some("over")) else { return };
        println!("asked: {word}");
        match word {
            "away" => {
                self.desktop.hide();
                self.lands = Some(Instant::now());
            }
            "quit" => std::process::exit(0),
            _ => {
                self.desktop.float(word == "over");
                self.desktop.show();
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        // Only over the other app does a key say anything.
        ui.heading(if self.desktop.floats() { "PRESS X NOW, WITHOUT CLICKING" } else { "Wait..." });
        let field = ui.text_edit_singleline(&mut self.field);
        field.request_focus();
        if field.changed() {
            println!("typed: {}, caret: {}", self.field, ui.input(|i| i.focused));
        }
    }
}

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
            Ok(Box::new(Probe { desktop, asks, lands: None, in_front: false, field: String::new() }))
        }),
    )
}
