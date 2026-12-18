//! What this Mac's Secure Enclave lets an app without an Apple developer
//! account do. CI runs it; nobody is there to give a finger, so it seals with
//! the fingerprint asked for, and opens only what was sealed without one.
//!
//! ```text
//! RUSTFLAGS=$(../scripts/mac/touch-id.sh target/touch-id) \
//!   cargo run -p deskwarden-mac --example touch_probe
//! ```

#[cfg(target_os = "macos")]
fn main() {
    use deskwarden_mac::touch::enclave;
    const SECRET: &[u8] = b"a made-up secret";
    println!("Secure Enclave: {}; a finger can be asked for: {}", enclave::present(), enclave::ready());
    if !enclave::present() {
        println!("nothing more can be tried here");
        return;
    }
    let sealed = enclave::seal(SECRET, false).expect("sealing without a fingerprint");
    assert!(!sealed.windows(SECRET.len()).any(|w| w == SECRET), "the secret is readable in what was sealed");
    assert_eq!(enclave::unwrap(&sealed).expect("opening it again"), SECRET);
    let mut changed = sealed;
    *changed.last_mut().expect("a byte") ^= 1;
    assert!(enclave::unwrap(&changed).is_err(), "a changed file was opened");
    println!("sealed and opened without a fingerprint");
    match enclave::seal(SECRET, true) {
        Ok(sealed) => println!("sealed behind a fingerprint, {} bytes", sealed.len()),
        Err(e) => println!("not sealed behind a fingerprint: {e}"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("there is no Touch ID here");
}
