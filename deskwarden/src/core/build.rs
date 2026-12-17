//! Packs the translations for `i18n.rs` to embed. It reads `locales/`, writes
//! to `OUT_DIR`, and does nothing else: like the app's own build script it
//! runs outside every fence, so `job_object.rs` pins it by content.

fn main() {
    println!("cargo:rerun-if-changed=../../locales");
    println!("cargo:rerun-if-changed=build.rs");

    pack_the_translations();
}

/// Writes each `locales/<tag>.txt` deflated to `OUT_DIR/<tag>.txt.z`, which is
/// what `i18n.rs` embeds. The text is five and a half megabytes and any
/// one person reads one language of it, so it is carried packed and unpacked
/// when that language is asked for. English is embedded as it is, being the
/// text everything falls back to.
///
/// A failure here stops the build, unlike the icon's: the app does not compile
/// without these, and a missing language must not be a warning nobody reads.
fn pack_the_translations() {
    use std::io::Write as _;
    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let locales = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
    for entry in std::fs::read_dir(&locales).expect("the locales directory") {
        let path = entry.expect("an entry of the locales directory").path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if !name.ends_with(".txt") || name == "en.txt" {
            continue;
        }
        let text = std::fs::read(&path).expect("a locale file");
        let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        packed.write_all(&text).expect("deflating into memory");
        let packed = packed.finish().expect("deflating into memory");
        std::fs::write(out_dir.join(format!("{name}.z")), packed).expect("writing a packed locale");
    }
}
