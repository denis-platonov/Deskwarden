//! What a window's own caption buttons ask for, for windows that draw them.

/// What the custom titlebar asked for this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeAction {
    None,
    Minimize,
    Close,
}

/// Whether the chrome's ✕ is live this frame.
///
/// A window that cannot be closed right now is a real state in this app -- the
/// single startup window's WORKING stage holds the only handle to a `bw serve`
/// that is still coming up, and closing would strand that process on the port
/// the recovery then needs to bind. That stage used to have no chrome at all,
/// so the question never arose; now that it wears the same heading as every
/// other window, it has a ✕, and a ✕ that silently refuses is worse than one
/// that shows it is unavailable. This is how the chrome says so, rather than a
/// second copy of the titlebar that would start diverging from this one.
///
/// The same judgement the sign-in card already makes about its credential
/// fields, which grey out while a sign-in is in flight instead of staying live
/// and ignoring input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseControl {
    /// Clickable, and reports [`ChromeAction::Close`]. Every window whose ✕
    /// means something.
    Active,
    /// Drawn ghosted in the palette's `text_ghost` -- the same treatment the ▢ gets
    /// on a fixed-size window -- with no hover and no interaction registered
    /// at all, so it cannot report a close for a host to have to refuse.
    Disabled,
}
