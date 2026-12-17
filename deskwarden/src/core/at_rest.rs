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

/// A wrapping that is not an operating system's, for tests of the code that
/// is handed one. It is reversible, it is not the identity, and what it
/// unwraps it first checks was wrapped by it -- the three things those tests
/// rely on. It protects nothing.
///
/// Test-only at the declaration in `lib.rs`'s sense: it exists only under
/// `cfg(test)` or the `test-support` feature, so no shipped build holds it.
#[cfg(any(test, feature = "test-support"))]
pub const TEST_AT_REST: AtRest = AtRest {
    wrap: |data| {
        let mut out = b"test-at-rest/1:".to_vec();
        out.extend(data.iter().map(|b| b ^ 0x5A));
        Ok(out)
    },
    unwrap: |data| match data.strip_prefix(b"test-at-rest/1:") {
        Some(rest) => Ok(rest.iter().map(|b| b ^ 0x5A).collect()),
        None => Err(std::io::Error::other("not wrapped by the test wrapping")),
    },
};
