//! What both apps' updaters do with a file they have fetched: copy it while
//! saying how far they are, and hold it to the SHA-256 GitHub published.

use sha2::{Digest as _, Sha256};
use std::path::Path;

/// A SHA-256 digest, as 32 raw bytes.
///
/// A newtype rather than a `String` so that the comparison at the gate is
/// between two things that are *already* known to be well-formed digests. A
/// string comparison would have to decide, at the gate, what to do about
/// casing, about a `sha256:` prefix that might or might not be there, and
/// about a value that is not hex at all -- and "decide at the gate" is where
/// a lenient answer turns into a launch. Parsing happens once, at the edge, in
/// [`parse_asset_digest`]; by the time a value of this type exists it is 32
/// bytes and nothing else, and `==` on it cannot mean anything but equality of
/// those bytes.
///
/// `Copy` because it is 32 bytes and gets carried around inside [`ReleaseInfo`]
/// clones; `Eq` because that is the whole point of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sha256Digest([u8; 32]);

impl std::fmt::Display for Sha256Digest {
    /// Lowercase hex, no prefix -- the spelling that appears in error messages
    /// when a digest is rejected, so a user can compare it by eye against
    /// what GitHub shows for the asset.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// The prefix GitHub puts on a release asset's `digest` field.
///
/// Required rather than tolerated-if-absent. The field is documented as
/// algorithm-qualified, and the qualifier is the only thing that says the 64
/// hex characters after it are a SHA-256 rather than something else this code
/// would then compare a SHA-256 against and always reject -- or, worse, some
/// future shorter algorithm it would compare against a truncation of.
const ASSET_DIGEST_PREFIX: &str = "sha256:";

/// Parses a release asset's `digest` field: `"sha256:"` followed by exactly 64
/// hex characters.
///
/// Every rejection here is a refusal to offer the update at all, which is the
/// intended direction: this runs inside [`check_for_update`], long before
/// anything has been downloaded, and a release this function cannot make sense
/// of is a release nothing in this module will go on to launch.
pub fn parse_asset_digest(field: &str) -> Result<Sha256Digest, String> {
    let hex = field.strip_prefix(ASSET_DIGEST_PREFIX).ok_or_else(|| {
        format!(
            "release asset digest '{field}' is not a SHA-256 digest (expected a \
             '{ASSET_DIGEST_PREFIX}' prefix)"
        )
    })?;
    if hex.len() != 64 {
        return Err(format!(
            "release asset digest '{field}' has {} hex characters after the prefix, not 64",
            hex.len()
        ));
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        // `from_str_radix` on a two-character slice, rather than a hand-rolled
        // nibble table, because it is the piece that rejects a non-hex
        // character -- and rejecting it is the job. Note it also rejects a
        // leading `+`, and `-`, and whitespace, all of which `u8::from_str`
        // would take. Slicing by byte index is safe here: the length check
        // above passed, and every character of a 64-length ASCII-hex string is
        // one byte. A multi-byte character makes `len()` exceed 64 and so
        // never reaches this loop.
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| format!("release asset digest '{field}' is not hexadecimal"))?;
    }
    Ok(Sha256Digest(out))
}

/// SHA-256 of the file at `path`, read as a stream.
///
/// **Streamed, in [`HASH_CHUNK`]-sized reads, rather than via
/// `std::fs::read`.** The installer is ~6 MB and this function runs twice per
/// update -- once at download time and once immediately before the launch --
/// so reading the whole thing into a `Vec` would mean two 6 MB allocations
/// that exist only to be fed forward a chunk at a time anyway.
///
/// An I/O error is an `Err`, never a zero hash or a partial one. That matters
/// more here than the usual amount: this function's return value is the only
/// thing standing between a file on disk and a process start, so a failure to
/// READ the file has to be as loud as a failure to MATCH it. Both callers
/// treat it as a refusal.
/// Shared for ONE reason: `bw_acquire` hashes the
/// Bitwarden CLI zip it just downloaded, and it must do it with this function
/// rather than a second one. A second hasher is a second set of decisions
/// about I/O errors, chunk sizes and what a partial read means -- and the one
/// decision that matters here (an unreadable file is an `Err`, never a zero
/// hash) is exactly the sort that a copy re-derives wrongly.
pub fn file_sha256(path: &Path) -> Result<Sha256Digest, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("could not open {} to hash it: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_CHUNK];
    loop {
        let n = match std::io::Read::read(&mut file, &mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("could not read {} to hash it: {e}", path.display())),
        };
        hasher.update(&buf[..n]);
    }
    Ok(Sha256Digest(hasher.finalize().into()))
}

/// Read size for [`file_sha256`]. The same 8 KiB `std::io::copy` uses, and the
/// same [`copy_reporting`] uses, for no deeper reason than that there is no
/// reason for this file to have two different opinions about a buffer size.
pub const HASH_CHUNK: usize = 8 * 1024;

/// `std::io::copy` that also says how far it has got.
///
/// Its own function, over plain `Read`/`Write`, so the reporting contract is
/// testable without a socket: the tests below drive it from a `&[u8]` and
/// assert on what came out of the sink. What is pinned is the contract the
/// About page depends on -- **the final call always reports the total number
/// of bytes actually written** -- which is what stops a progress bar from
/// stopping at 97% on a transfer that finished.
///
/// `total` is passed through untouched rather than being reconciled against
/// what arrived. It is the server's claim; `copied` is the truth, and the
/// caller is shown both.
/// Shared with `bw_acquire` and the Mac's updater, which stream downloads too.
/// The contract pinned below -- **the final call always reports the total
/// number of bytes actually written** -- is what their progress bars depend
/// on, and it is cheaper to share the function than to pin the contract
/// again.
pub fn copy_reporting(
    reader: &mut dyn std::io::Read,
    writer: &mut dyn std::io::Write,
    total: Option<u64>,
    on_progress: &dyn Fn(u64, Option<u64>),
) -> std::io::Result<u64> {
    let mut buf = vec![0u8; 8 * 1024];
    let mut copied: u64 = 0;
    on_progress(0, total);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        writer.write_all(&buf[..n])?;
        copied += n as u64;
        on_progress(copied, total);
    }
    Ok(copied)
}
