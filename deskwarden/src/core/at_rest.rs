//! How a secret is wrapped before it touches the disk.
//!
//! The operating system does the wrapping -- DPAPI on Windows -- so the two
//! functions are handed in by the app and passed along by value. There is no
//! default and no global: a store cannot be built without one, so there is no
//! state in which a secret could be written unwrapped because nobody had
//! installed the real thing yet.

/// The pair, as plain `fn` pointers.
#[derive(Clone, Copy)]
pub struct AtRest {
    /// Wraps bytes so that only this user of this machine can open them.
    pub wrap: fn(&[u8]) -> std::io::Result<Vec<u8>>,
    /// The inverse. An error means the bytes are not ours, or not openable
    /// here.
    pub unwrap: fn(&[u8]) -> std::io::Result<Vec<u8>>,
}
