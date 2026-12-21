//! Types a made-up login into whatever app is in front, as Fill does. CI runs
//! it over TextEdit; see scripts/mac/check-typing.sh.
//!
//! Ends with 3 where macOS does not let this program type into others.

use deskwarden_core::fill_choice::default_plan;
use deskwarden_mac::fill::Filler;

fn main() {
    let Some(filler) = Filler::system(|| {}) else {
        println!("this is not a Mac");
        return;
    };
    if !filler.hands.allowed() {
        println!("macOS does not let this program type into others");
        std::process::exit(3);
    }
    let target = filler.hands.in_front().expect("an app in front");
    println!(
        "in front: {}, titled {:?}, browser: {}, window known: {}",
        target.app,
        target.title,
        target.browser,
        target.window.is_some()
    );
    let mut words = std::env::args().skip(1);
    let (user, password) = (words.next().expect("a username"), words.next().expect("a password"));
    let plan = default_plan(&user, &password).expect("a plan");
    filler.hands.type_into(&target, &plan).expect("typed");
}
