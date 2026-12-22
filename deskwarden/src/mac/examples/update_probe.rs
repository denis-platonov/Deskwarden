//! Replaces one copy of the app with another as an update does, for
//! `scripts/mac/check-update.sh`:
//!
//! ```text
//! update_probe <archive> <old .app> <version> [open]
//! ```

use deskwarden_mac::update::mac;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (archive, app, version, open) = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [archive, app, version] => (archive, app, version, false),
        [archive, app, version, "open"] => (archive, app, version, true),
        _ => panic!("update_probe <archive> <old .app> <version> [open]"),
    };
    if let Err(why) = mac::replace(archive.as_ref(), app.as_ref(), version, open) {
        eprintln!("{why}");
        std::process::exit(1);
    }
}
