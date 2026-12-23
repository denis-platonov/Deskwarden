//! Tries what this app asks of a real Linux desktop: the clipboard, QR codes
//! out of pictures and off a webcam, hearing that the screen was locked, and being the only
//! copy. `scripts/linux/check.sh` runs it under a virtual screen.
//!
//! ```text
//! linux_probe copy <text> | qr <picture> | screens | camera [which] | pc-login <file> | open | save | browse <page> | leaving | fill <name> <password> | login [off] | fonts
//! ```

#[cfg(target_os = "linux")]
fn main() {
    use std::sync::Arc;
    use std::time::Duration;

    use deskwarden_mac::clip::Board;
    use deskwarden_mac::desktop::Desktop;
    use deskwarden_mac::dialogs::Pick;
    use deskwarden_mac::linux;

    env_logger::init();
    let mut args = std::env::args().skip(1);
    let what = args.next().unwrap_or_default();
    let given = args.next().unwrap_or_default();
    let codes = |codes: deskwarden_mac::qr::Codes| match codes {
        Ok(codes) => println!("{} read: {}", codes.len(), codes.iter().map(|code| code.as_str()).collect::<Vec<_>>().join(" ")),
        Err(why) => println!("nothing read: {why:?}"),
    };
    match what.as_str() {
        // Copies, says whether it is still there, and takes it back.
        "copy" => {
            let mut board = linux::Desk::new();
            println!("took it: {}", board.put(&given));
            let stamp = board.stamp();
            std::thread::sleep(Duration::from_secs(2));
            println!("still ours: {}", board.stamp() == stamp);
            if board.stamp() == stamp {
                board.clear();
            }
            println!("cleared");
            std::thread::sleep(Duration::from_secs(1));
        }
        "qr" => codes(linux::picture(given.as_ref())),
        "screens" => codes(linux::screens()),
        // Seals something with a key in the keyring and has polkit ask before
        // it is opened. An existing file is only opened.
        "pc-login" => {
            use deskwarden_mac::pc_login;
            println!("offered: {}", pc_login::ready());
            let sealed = std::fs::read(&given).unwrap_or_else(|_| {
                let sealed = pc_login::wrap(b"what a sign-in leaves").expect("it was not sealed");
                std::fs::write(&given, &sealed).expect("it was not written");
                sealed
            });
            println!("asks next");
            let _ = std::io::stdin().read_line(&mut String::new());
            match pc_login::unwrap(&sealed) {
                Ok(secret) => println!("opened: {}", String::from_utf8_lossy(&secret)),
                Err(why) => println!("not opened: {why}"),
            }
        }
        // Watches a webcam for a code, as the form does.
        "camera" => {
            use deskwarden_mac::camera::{mac::open, CameraNews};
            let started = std::time::Instant::now();
            let mut feed = open(given.parse().unwrap_or(0));
            let mut seen = false;
            while started.elapsed() < Duration::from_secs(5) {
                match feed.take() {
                    Ok(CameraNews::Code(code)) => {
                        println!("code {}", code.as_str());
                        break;
                    }
                    Ok(CameraNews::Picture(picture)) if !std::mem::replace(&mut seen, true) => {
                        println!("pictures of {:?}, {} bytes, of {} cameras", picture.size, picture.pixels.len(), picture.cameras);
                    }
                    Ok(_) => {}
                    Err(why) => {
                        println!("refused {why:?}");
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            drop(feed);
            println!("done");
        }
        "open" | "save" => {
            let (answer, heard) = std::sync::mpsc::channel();
            let pick = if what == "open" { Pick::Open } else { Pick::Save("vault.json") };
            linux::ask(pick, answer, Arc::new(|| {}));
            println!("chosen: {:?}", heard.recv());
        }
        "browse" => {
            linux::open(&given);
            std::thread::sleep(Duration::from_secs(1));
        }
        // Types this and the next argument into the window in front.
        "fill" => {
            use deskwarden_mac::fill::{Hands, Job};
            let target = deskwarden_mac::x11::X11.in_front().expect("no app is in front");
            println!("place {:?}", target.place());
            println!("into {:?} {:?} browser {} at {:?}", target.app, target.title, target.browser, target.over);
            let job = Job::login(&given, &args.next().unwrap_or_default()).expect("a login");
            println!("typed: {:?}", deskwarden_mac::x11::X11.type_into(&target, &job));
        }
        // Has the desktop open the app at login, or with `off` no longer.
        "login" => {
            let mut desktop = deskwarden_mac::desktop::Desktop::on_linux(&deskwarden_mac::linux::OnlyCopy::unasked(), || {});
            println!("before: {:?}", desktop.at_login);
            println!("said: {:?}", desktop.open_at_login(given != "off"));
            println!("after: {:?}", desktop.at_login);
        }
        "leaving" => {
            let Some(only) = linux::only_copy() else { return println!("another copy is open") };
            let desktop = Desktop::on_linux(&only, || {});
            println!("listening");
            for _ in 0..80 {
                while let Some(call) = desktop.next() {
                    println!("heard: {call:?}");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        _ => {
            use deskwarden_core::i18n::Fonts;
            println!("languages: {:?}", linux::languages());
            for need in [Fonts::Greek, Fonts::ChineseSimplified, Fonts::ChineseTraditional, Fonts::Japanese, Fonts::Korean] {
                let faces = linux::faces(need).expect("asked for");
                println!("{:?} {:?}", faces.regular, faces.bold);
            }
            println!("fallbacks: {:?}", linux::fallbacks());
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("only for Linux");
}
