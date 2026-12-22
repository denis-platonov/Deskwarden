//! Reads QR codes as the form for one-time codes does, for
//! `scripts/mac/check-qr.sh`:
//!
//! ```text
//! qr_probe picture <file>
//! qr_probe screens
//! ```
//!
//! Prints one code to a line. Ends with 3 where macOS allows no pictures of
//! the screen.

use deskwarden_mac::qr::{mac, Miss};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let codes = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["picture", file] => mac::picture(file.as_ref()),
        ["screens"] => mac::screens(),
        _ => panic!("qr_probe picture <file> | qr_probe screens"),
    };
    match codes {
        Ok(codes) => codes.iter().for_each(|code| println!("{}", code.as_str())),
        Err(why) => {
            eprintln!("nothing could be read: {why:?}");
            std::process::exit(if why == Miss::NotAllowed { 3 } else { 1 });
        }
    }
}
