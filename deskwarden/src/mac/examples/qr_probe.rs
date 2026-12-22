//! Reads QR codes as the form for one-time codes does, for
//! `scripts/mac/check-qr.sh`:
//!
//! ```text
//! qr_probe picture <file>
//! qr_probe screens
//! qr_probe camera
//! ```
//!
//! Prints one code to a line. Ends with 3 where macOS allows no pictures of
//! the screen, and with 4 where there is no camera.

use deskwarden_mac::camera::{self, CameraNews, Refusal};
use deskwarden_mac::qr::{mac, Miss};

/// What the camera says once it has started, or cannot.
fn camera() -> ! {
    let mut camera = camera::mac::open(0);
    for _ in 0..200 {
        match camera.take() {
            Ok(CameraNews::Starting | CameraNews::Nothing) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Ok(_) => {
                println!("it sees");
                std::process::exit(0);
            }
            Err(why) => {
                eprintln!("{why:?}");
                std::process::exit(if why == Refusal::NoCamera { 4 } else { 1 });
            }
        }
    }
    panic!("the camera said nothing");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let codes = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["picture", file] => mac::picture(file.as_ref()),
        ["screens"] => mac::screens(),
        ["camera"] => camera(),
        _ => panic!("qr_probe picture <file> | qr_probe screens | qr_probe camera"),
    };
    match codes {
        Ok(codes) => codes.iter().for_each(|code| println!("{}", code.as_str())),
        Err(why) => {
            eprintln!("nothing could be read: {why:?}");
            std::process::exit(if why == Miss::NotAllowed { 3 } else { 1 });
        }
    }
}
