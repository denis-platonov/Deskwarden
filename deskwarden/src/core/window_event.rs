//! The window in front of the user, as the app's watcher reports it.

/// One foreground window, at the moment it came forward.
pub struct ForegroundEvent {
    pub hwnd: isize,
    pub pid: u32,
    /// The application this window was attributed to -- or, when it could not
    /// be attributed at all, the name of the host that owns it. A consumer
    /// must therefore never treat this as "the app": route it through
    /// [`crate::match_engine::MatchEngine::lookup`], which decides what an
    /// unattributable window is allowed to match, or through
    /// [`crate::app::window_label`], which decides what it is called on screen.
    pub exe_name: String,
    /// The window's own title, as `GetWindowTextW` reports it.
    ///
    /// Empty is possible and means "this window has no title", not "not
    /// looked up": plenty of real top-level windows have none.
    pub title: String,
}
