//! Bringing this process's own windows to the front when one opens.
//!
//! Reported as two symptoms with one cause: "when you click Login with Hello
//! - Windows PIN screen launches in background ... same after login - has to
//!   be visible right away and not behind or even worse in tray". Before this
//!   module the only foreground handling in the crate was
//!   `with_always_on_top()` on the autofill overlay; every other window took
//!   whatever z-order Windows happened to hand it.
//!
//! ## Why the Hello prompt in particular lands behind
//!
//! `KeyCredentialManager` has **no** window-parenting interop. The WinRT
//! classes that can be told which HWND to parent their UI to expose a COM
//! interop interface for it -- `IUserConsentVerifierInterop::
//! RequestVerificationForWindowAsync(hwnd, ...)` is the one people reach for
//! by analogy -- and `Windows.Security.Credentials` has no counterpart. That
//! is not a guess about the docs: the `windows` 0.58 projection this crate
//! builds against contains 50-odd `I*Interop` interfaces, `Security` is not
//! among the namespaces that get one, and `KeyCredential`'s only signing
//! entry point is the bare `RequestSignAsync(data)`. So there is nothing to
//! parent the prompt to, and the practical fix is the one this module is:
//! make this process the foreground process immediately *before* the call,
//! so the broker that shows the prompt inherits foreground rights from us.
//!
//! ## `SetForegroundWindow` is allowed to say no
//!
//! It fails by design unless the caller already owns the foreground, received
//! the last input event, or was granted permission. On the machine of whoever
//! writes this fix it will essentially always succeed, because they clicked
//! the button that ran it. On a user's machine it will not: the vault window
//! opens after a `bw serve` start that can take ~28s, and anything the user
//! clicks in that time takes the right away from us.
//!
//! The refusal is therefore a *handled* outcome, not an ignored return value.
//! When Windows says no, [`raise_on`] flashes the taskbar button
//! (`FlashWindowEx`, `FLASHW_ALL | FLASHW_TIMERNOFG` -- flash until the
//! window comes to the foreground) and reports [`Raised::Flashed`]. That is
//! what Windows expects an application to do instead of stealing focus, and
//! it is also the honest answer to "or even worse in tray": the window is
//! open and its taskbar button is asking for attention.
//!
//! What this deliberately does not do: `AttachThreadInput` to the current
//! foreground thread, or a minimise/restore bounce, to force the activation
//! through. Both are focus-stealing tricks that work by lying to the window
//! manager, and both would make this app the thing that yanks the user out of
//! whatever they were typing into.
//!
//! `with_always_on_top` is likewise not the answer for ordinary windows. The
//! overlay (`save_login_card` and its five siblings) is topmost because each
//! is a transient prompt drawn
//! over another app; a vault window that outranks every other window on the
//! desktop for as long as it is open is a worse bug than the one being fixed.
//!
//! ## What is testable here and what is not
//!
//! Nothing about real Win32 focus can be asserted from `cargo test` -- there
//! is no window, and the outcome of `SetForegroundWindow` depends on which
//! process last received input. So the two decisions are split out of the
//! calls: [`pick`] (*which* window should be raised) is pure, and [`raise_on`]
//! (*whether* a raise is warranted, and what happens when it is refused) is
//! written against the [`Desktop`] trait so the whole sequence -- restore,
//! foreground check, refusal, flash -- runs against a fake. [`Win32Desktop`]
//! is the only untestable part and is kept to thin wrappers with no decisions
//! in them. Like `window_list`, every call degrades rather than panicking: a
//! window that cannot be found or raised costs the user a click, not a crash.

/// One top-level window belonging to *this* process, as [`pick`] sees it.
///
/// `visible` is `IsWindowVisible`, which stays `true` for a **minimised**
/// window -- minimising does not clear `WS_VISIBLE`. That is what makes
/// `minimised` a separate field and not a reason to skip the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnWindow {
    pub hwnd: isize,
    pub title: String,
    pub visible: bool,
    /// `WS_EX_TOOLWINDOW`. The tray icon and the hotkey listener own helper
    /// windows of this kind; raising one would be raising nothing the user
    /// can see.
    pub tool_window: bool,
    pub minimised: bool,
}

/// Which of this process's windows a caller wants in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<'a> {
    /// The window with exactly this title. Every window site passes the same
    /// `const` it passed to `eframe::run_ui_native`, so the two cannot drift.
    Titled(&'a str),
    /// Whichever eligible window this process has. For callers that do not
    /// know the title because they can be reached from more than one window
    /// -- `hello`, which is called from the login window and from the vault
    /// window's re-auth prompt.
    Any,
}

/// What [`raise_on`] did. Returned rather than only logged so the sequence
/// can be asserted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raised {
    /// No window of ours matched. Nothing was called.
    NoWindow,
    /// Ours was already the foreground window. Nothing was called.
    AlreadyInFront,
    /// Windows accepted the activation.
    Front,
    /// Windows refused the activation; the taskbar button was flashed.
    Flashed,
}

/// The Win32 calls [`raise_on`] makes, behind a trait so the sequencing can
/// be tested without a desktop. The real implementation is [`Win32Desktop`].
pub trait Desktop {
    fn own_windows(&self) -> Vec<OwnWindow>;
    /// `GetForegroundWindow`, as a raw handle value. `0` when there is no
    /// foreground window at all (which is one of the cases in which
    /// `SetForegroundWindow` is *allowed* to succeed).
    fn foreground(&self) -> isize;
    fn restore(&self, hwnd: isize);
    /// `SetForegroundWindow`. `false` is the documented refusal, not an error.
    fn set_foreground(&self, hwnd: isize) -> bool;
    fn flash(&self, hwnd: isize);
}

/// Which window should be raised -- the pure half.
///
/// Skips what the user cannot point at: invisible windows, `WS_EX_TOOLWINDOW`
/// helper windows, and untitled ones (the same three exclusions
/// `window_list::enum_proc` applies for the same reason). A **minimised**
/// window is deliberately still eligible; restoring it is the whole of the
/// "or even worse in tray" half of the report.
pub fn pick<'w>(windows: &'w [OwnWindow], target: Target<'_>) -> Option<&'w OwnWindow> {
    windows.iter().find(|w| {
        if !w.visible || w.tool_window || w.title.is_empty() {
            return false;
        }
        match target {
            Target::Titled(title) => w.title == title,
            Target::Any => true,
        }
    })
}

/// Restore-if-minimised, then activate, then flash if Windows refused.
///
/// Generic over [`Desktop`] so every branch of that sequence is reachable
/// from a test; [`raise_window`] and [`raise_this_process`] are the real
/// entry points.
pub fn raise_on<D: Desktop + ?Sized>(desktop: &D, target: Target<'_>) -> Raised {
    let windows = desktop.own_windows();
    let Some(window) = pick(&windows, target) else {
        return Raised::NoWindow;
    };

    // Checked before the restore below, so that a window already in front and
    // already restored costs no calls at all -- a `SetForegroundWindow` on the
    // window that already has the foreground would succeed, but a needless
    // one is a needless chance to be refused and flash at a user who is
    // already looking straight at the window.
    if desktop.foreground() == window.hwnd && !window.minimised {
        return Raised::AlreadyInFront;
    }

    if window.minimised {
        // `SetForegroundWindow` on an iconic window activates it without
        // un-minimising it, which is exactly the "it went to the tray"
        // outcome. Restore first, then activate.
        desktop.restore(window.hwnd);
    }

    if desktop.set_foreground(window.hwnd) {
        Raised::Front
    } else {
        // The documented refusal. Not an error, not retried, and not worked
        // around -- see this module's header.
        desktop.flash(window.hwnd);
        log::info!(
            "Windows declined to bring {:?} to the front; flashing its taskbar button instead",
            window.title
        );
        Raised::Flashed
    }
}

/// Bring this process's window titled `title` to the front.
///
/// **Called from the first VISIBLE frame of every window this crate opens**,
/// which is no longer its first painted frame. Every one of them is created
/// `with_visible(false)` and shown by `crate::window_host::Reveal` once it has
/// drawn its real content -- see that type for why, and for the white flash it
/// removes. [`pick`] skips invisible windows, so a raise issued before the show
/// finds nothing and reports [`Raised::NoWindow`]; the reveal and the raise are
/// therefore a frame apart, deliberately.
///
/// `login_ui::round_window_corners` still runs on the first painted frame,
/// beside the styling, and can: it resolves the window through
/// [`own_window_titled`], which does NOT skip invisible windows, and a corner
/// preference set before a window appears is applied when it does.
pub fn raise_window(title: &str) -> Raised {
    raise_on(&Win32Desktop, Target::Titled(title))
}

/// Bring whichever window this process has to the front, for callers that
/// cannot name one. See [`Target::Any`].
pub fn raise_this_process() -> Raised {
    raise_on(&Win32Desktop, Target::Any)
}

/// The handle of **this process's** top-level window titled `title`, if it
/// has one.
///
/// The process-scoped answer to "which window is ours". `FindWindowW(None,
/// title)` is the obvious way to ask and it is the wrong one: it walks the
/// whole desktop and returns whichever window `EnumWindows` reaches first,
/// so a File Explorer window open on a folder named `Deskwarden` -- or a
/// second copy of this app -- answers it. Callers here only ever want their
/// OWN window, and `win32::own_windows` already filters by
/// `GetCurrentProcessId`, so this is both the safer question and the one
/// that was actually meant.
///
/// Unlike [`pick`] this does NOT skip invisible windows: its one caller
/// ([`crate::login_ui::round_window_corners`]) runs from the first painted
/// frame, before the window is necessarily mapped, and a corner preference
/// set on a not-yet-visible window is applied when it appears.
///
/// In a test process, which has no windows at all, this is `None` and every
/// caller becomes a no-op -- which is why no test can reach out of the
/// process through it.
pub fn own_window_titled(title: &str) -> Option<isize> {
    win32::own_windows().into_iter().find(|w| w.title == title).map(|w| w.hwnd)
}

/// Bring **another process's** window to the front.
///
/// The daemon spawned the vault window as `deskwarden.exe --ui vault`, so the
/// window the user is asking for again is not one of this process's windows
/// at all -- [`raise_this_process`] would find nothing and report
/// [`Raised::NoWindow`]. Everything else is identical: the same `pick`, the
/// same restore-then-activate-then-flash sequence in [`raise_on`], and the
/// same reading of a refusal as a documented outcome rather than an error.
///
/// `Target::Any` because the daemon has no business knowing what the UI
/// process titled its window -- the process id is the whole of what it holds,
/// and it is the same id the child's result file is named by.
pub fn raise_process(pid: u32) -> Raised {
    raise_on(&ProcessDesktop { pid }, Target::Any)
}

/// [`Win32Desktop`] pointed at somebody else's process. Only `own_windows`
/// differs; a handle is a handle once it has been found.
pub struct ProcessDesktop {
    pub pid: u32,
}

impl Desktop for ProcessDesktop {
    fn own_windows(&self) -> Vec<OwnWindow> {
        win32::windows_of(self.pid)
    }

    fn foreground(&self) -> isize {
        win32::foreground()
    }

    fn restore(&self, hwnd: isize) {
        win32::restore(hwnd);
    }

    fn set_foreground(&self, hwnd: isize) -> bool {
        win32::set_foreground(hwnd)
    }

    fn flash(&self, hwnd: isize) {
        win32::flash(hwnd);
    }
}

/// The real desktop. Thin wrappers only: every decision is in [`raise_on`].
pub struct Win32Desktop;

impl Desktop for Win32Desktop {
    fn own_windows(&self) -> Vec<OwnWindow> {
        win32::own_windows()
    }

    fn foreground(&self) -> isize {
        win32::foreground()
    }

    fn restore(&self, hwnd: isize) {
        win32::restore(hwnd);
    }

    fn set_foreground(&self, hwnd: isize) -> bool {
        win32::set_foreground(hwnd)
    }

    fn flash(&self, hwnd: isize) {
        win32::flash(hwnd);
    }
}

/// The Win32 calls themselves. No branches beyond "this handle is unusable,
/// do nothing", so there is nothing here for a test to have an opinion about.
mod win32 {
    use super::OwnWindow;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FlashWindowEx, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId,
        InternalGetWindowText, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow,
        FLASHWINFO, FLASHW_ALL, FLASHW_TIMERNOFG, GWL_EXSTYLE, SW_RESTORE, WS_EX_TOOLWINDOW,
    };

    pub fn own_windows() -> Vec<OwnWindow> {
        windows_of(unsafe { GetCurrentProcessId() })
    }

    /// The top-level windows of one process, named by id.
    ///
    /// `own_windows` is this with our own id, which is how it stays the one
    /// enumeration: the "belongs to us" filter was never anything but a pid
    /// comparison, and the daemon now has a second pid it legitimately wants
    /// the windows of -- the UI process it spawned.
    pub fn windows_of(pid: u32) -> Vec<OwnWindow> {
        let mut collected = Collecting { pid, out: Vec::new() };
        unsafe {
            let _ = EnumWindows(
                Some(enum_proc),
                LPARAM(&mut collected as *mut Collecting as isize),
            );
        }
        collected.out
    }

    /// What `enum_proc` is handed: which process to keep, and where to put
    /// what it kept.
    struct Collecting {
        pid: u32,
        out: Vec<OwnWindow>,
    }

    /// Collects this process's top-level windows. The *only* filter applied
    /// here is "belongs to us" -- visibility, tool-window-ness and iconic
    /// state are recorded and left for `foreground::pick` to weigh, so that
    /// the rule lives somewhere a test can reach it.
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // Every return is "keep enumerating"; there is no early stop.
        const CONTINUE: BOOL = BOOL(1);

        let collecting = &mut *(lparam.0 as *mut Collecting);

        let mut owner_pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
        if owner_pid == 0 || owner_pid != collecting.pid {
            return CONTINUE;
        }

        // Under a test profile every window's caption carries the profile's
        // mark (`window_host::run_ui_native`); it comes back off here, so the
        // titles every lookup compares against stay the plain ones they were
        // written with. A no-op for the default copy.
        let title = window_title(hwnd);
        let title = crate::app_profile::unmarked_title(title, crate::app_profile::active());

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;

        collecting.out.push(OwnWindow {
            hwnd: hwnd.0 as isize,
            title,
            visible: IsWindowVisible(hwnd).as_bool(),
            tool_window: ex_style & WS_EX_TOOLWINDOW.0 != 0,
            minimised: IsIconic(hwnd).as_bool(),
        });

        CONTINUE
    }

    /// How many UTF-16 units of a caption [`window_title`] reads. See there
    /// for why it is a fixed buffer and not a length query; every title this
    /// crate looks up is a fraction of it, which
    /// `every_title_this_crate_looks_up_fits_the_buffer` pins.
    pub const TITLE_CAPACITY: usize = 512;

    /// **The caption, read out of the window structure and never asked of
    /// the window.** `InternalGetWindowText` and not `GetWindowTextW`, and
    /// the difference was 430 ms on every call to [`windows_of`].
    ///
    /// # The measurement
    ///
    /// `GetWindowTextW` on a window of ANOTHER process copies the caption
    /// out of the window structure. On a window of THIS process it sends
    /// `WM_GETTEXT` and waits for the owning thread to answer -- instant
    /// when that thread is the caller's, and otherwise the owning thread's
    /// message pump, whatever that thread happens to be doing. And this
    /// process does not only own the windows it made. On the owner's
    /// machine the NVIDIA OpenGL driver keeps two hidden windows in every
    /// process that holds a GL context -- an `NVOpenGLPbuffer` titled
    /// "NVOGLDC invisible" and its thread's "Default IME" -- on a thread of
    /// its own that pumps roughly every 100 ms. `examples/overlay_window_probe`,
    /// release build, from inside a frame of a process with one `eframe`
    /// window, timing each call `enum_proc` used to make:
    ///
    /// ```text
    /// "Window Class"    "overlay probe root"  thread 57900 (this thread 57900): GetWindowTextLengthW 16 us,     GetWindowTextW 11 us
    /// "NVOpenGLPbuffer" "NVOGLDC invisible"   thread 60188 (this thread 57900): GetWindowTextLengthW 108814 us, GetWindowTextW 107049 us
    /// "IME"             "Default IME"         thread 60188 (this thread 57900): GetWindowTextLengthW 108381 us, GetWindowTextW 109724 us
    /// the timed enumeration took 440 ms
    /// ```
    ///
    /// Four sends at ~108 ms each. [`own_window_titled`] cost 415-437 ms on
    /// every one of eleven calls across six runs, against 0 ms for the same
    /// call made before the event loop existed -- no GL context yet, so no
    /// driver windows -- and `EnumWindows` itself over the same 404
    /// top-level windows was 0 ms. That was the whole of the region
    /// overlay's 1.8 s tail: four lookups between registering its viewport
    /// and finding its window, on a path it had attributed first to an
    /// unoptimised build and then to `eframe` building the window, which the
    /// same probe puts at 9-19 ms. It was also 430 ms on every other lookup
    /// in this crate that runs in a GL process, `window_host::Reveal`'s
    /// included.
    ///
    /// # Why the answer is the same
    ///
    /// Every window this function has ever been asked to name is a top-level
    /// window whose caption lives in the window structure and whose
    /// procedure answers `WM_GETTEXT` from `DefWindowProcW`: `winit`'s (every
    /// `eframe` window in this crate), the tray icon's helper, the hotkey
    /// listener's, and the three bare-Win32 prompts. For those the message
    /// was only ever a slower way to read the same field. What
    /// `InternalGetWindowText` does not do is ask a control that keeps its
    /// text somewhere else -- an edit box -- and this enumeration meets no
    /// controls: `EnumWindows` walks top-level windows only. It is the entry
    /// point Windows provides for exactly this situation, a reader that must
    /// not wait on a message queue it does not own.
    ///
    /// # What was rejected
    ///
    /// * **Skipping windows on other threads.** Right for every window this
    ///   crate makes today, and a rule about threads in a function about
    ///   titles: `away_lock` calls this from the session-notification path,
    ///   and the day a window is looked up from a thread other than the one
    ///   that made it, a lookup that silently found nothing would be the
    ///   defect nobody could see.
    /// * **`SendMessageTimeoutW(WM_GETTEXT, ..)`.** Still waits out the
    ///   timeout on every driver window, and answers with no title when it
    ///   gives up. `SMTO_ABORTIFHUNG` does not help: a thread that pumps every
    ///   100 ms is not hung by Windows' definition, which is five seconds.
    /// * **Excluding the driver's window classes by name.** A list of another
    ///   vendor's class names, wrong on the next driver and on every other
    ///   vendor.
    ///
    /// # The buffer
    ///
    /// A fixed [`TITLE_CAPACITY`] rather than `GetWindowTextLengthW` first,
    /// because the length query is a `WM_GETTEXTLENGTH` with the same cost.
    /// A caption longer than the buffer is truncated, and a truncated title
    /// cannot equal any title this crate asks for -- the right answer for a
    /// window this crate did not make.
    fn window_title(hwnd: HWND) -> String {
        let mut buffer = [0u16; TITLE_CAPACITY];
        let copied = unsafe { InternalGetWindowText(hwnd, &mut buffer) };
        String::from_utf16_lossy(&buffer[..copied.clamp(0, TITLE_CAPACITY as i32) as usize])
    }

    pub fn foreground() -> isize {
        unsafe { GetForegroundWindow().0 as isize }
    }

    pub fn restore(hwnd: isize) {
        // `ShowWindow` returns the *previous* visibility, not success; there
        // is nothing to check.
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut core::ffi::c_void), SW_RESTORE);
        }
    }

    pub fn set_foreground(hwnd: isize) -> bool {
        unsafe { SetForegroundWindow(HWND(hwnd as *mut core::ffi::c_void)).as_bool() }
    }

    pub fn flash(hwnd: isize) {
        let info = FLASHWINFO {
            cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
            hwnd: HWND(hwnd as *mut core::ffi::c_void),
            // Caption and taskbar button, flashing until the window comes to
            // the foreground -- `FLASHW_TIMERNOFG` is what makes this stop on
            // its own when the user finally clicks it, with no timer of ours.
            dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
            uCount: 0,
            dwTimeout: 0,
        };
        unsafe {
            let _ = FlashWindowEx(&info);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Call {
        Restore(isize),
        SetForeground(isize),
        Flash(isize),
    }

    struct FakeDesktop {
        windows: Vec<OwnWindow>,
        foreground: isize,
        set_foreground_succeeds: bool,
        calls: RefCell<Vec<Call>>,
    }

    impl FakeDesktop {
        fn new(windows: Vec<OwnWindow>) -> Self {
            Self {
                windows,
                foreground: 0,
                set_foreground_succeeds: true,
                calls: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.borrow().clone()
        }
    }

    impl Desktop for FakeDesktop {
        fn own_windows(&self) -> Vec<OwnWindow> {
            self.windows.clone()
        }
        fn foreground(&self) -> isize {
            self.foreground
        }
        fn restore(&self, hwnd: isize) {
            self.calls.borrow_mut().push(Call::Restore(hwnd));
        }
        fn set_foreground(&self, hwnd: isize) -> bool {
            self.calls.borrow_mut().push(Call::SetForeground(hwnd));
            self.set_foreground_succeeds
        }
        fn flash(&self, hwnd: isize) {
            self.calls.borrow_mut().push(Call::Flash(hwnd));
        }
    }

    /// A module's source with its comments cut off, so a needle counted below
    /// can only be satisfied by code.
    ///
    /// The same helper `app_window.rs`'s source-position tests use, and for the
    /// same reason: `include_str!` hands back the file's raw bytes, so a guard
    /// that counts `with_always_on_top(` was satisfiable by writing that text
    /// into a doc comment. The M2E escape (delist `loading_ui` from
    /// [`RAISING_SITES`], excuse it, delete its `raise_window` call) went green
    /// with one planted line reading
    /// `/// Kept above everything with with_always_on_top( in the builder.`
    /// Everything from the first `//` on a line is dropped, which also takes
    /// the tail of a line whose *string literal* contains `//` -- accepted,
    /// because the needles here name Rust call syntax and never a URL.
    fn code(source: &str) -> String {
        source
            .lines()
            .map(|line| match line.find("//") {
                Some(at) => &line[..at],
                None => line,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `true` for `mod NAME {`, `pub mod NAME {` and `pub(crate) mod NAME {`,
    /// and for nothing else. The same shape `breach.rs` walks its own cut
    /// with, deliberately exact rather than a `starts_with`: a whole module
    /// written on one line is not a module opener as far as this walk is
    /// concerned.
    fn is_module_opener(line: &str) -> bool {
        let t = line.strip_prefix("pub(crate) ").unwrap_or(line);
        let t = t.strip_prefix("pub ").unwrap_or(t);
        let Some(rest) = t.strip_prefix("mod ") else {
            return false;
        };
        let Some(name) = rest.strip_suffix(" {") else {
            return false;
        };
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    /// **A module's source with its test modules cut out**, and how many were
    /// cut.
    ///
    /// The reason every cross-file needle below is counted over this rather
    /// than over the raw `include_str!` bytes. An exact-count pin -- and the
    /// raise guard pins `raise_window(WINDOW_TITLE)` at exactly ONE occurrence
    /// in each of six other files -- **false-fires the day a fixture in one of
    /// those files spells the needle**, which none of those files' owners has
    /// any reason to expect. A guard that fires for a reason unrelated to what
    /// it guards gets deleted rather than obeyed, and a deleted guard is how
    /// the original window-behind-everything bug survived in the first place.
    ///
    /// Not "everything above the first `#[cfg(test)]`", which is what
    /// `settings.rs` and `breach.rs` can do for themselves: these six files
    /// **interleave** production and test modules -- `app_window.rs` has a test
    /// module at line 790 and a `raise_window` call at 1814 -- so a
    /// split-at-the-first-gate would truncate the very lines being pinned. It
    /// would fail loudly rather than silently, the count going to zero, but it
    /// would not work at all.
    ///
    /// So each gated module is skipped instead: a line that is exactly
    /// `#[cfg(test)]` followed immediately by a column-0 module opener starts a
    /// skip that runs to the next column-0 `}`. Inside a module every item is
    /// indented, so that brace is the module's own.
    ///
    /// **Line-ending agnostic on purpose.** `lines()` strips a trailing
    /// carriage return, so every comparison here is against the line's real
    /// text on a CRLF working tree and on an LF one alike. This repository
    /// stores LF blobs and only `core.autocrlf=true` makes the working tree
    /// CRLF, so a needle written with a carriage return in it would match
    /// nothing on a plain checkout -- green, and reading nothing.
    fn production_half(source: &str) -> (String, usize) {
        let mut kept: Vec<&str> = Vec::new();
        let mut cut = 0usize;
        let mut gated = false;
        let mut skipping = false;
        for line in source.lines() {
            if skipping {
                if line == "}" {
                    skipping = false;
                }
                continue;
            }
            if gated && is_module_opener(line) {
                // The `#[cfg(test)]` line itself was pushed on the previous
                // turn; it belongs to the module being cut.
                kept.pop();
                skipping = true;
                cut += 1;
                gated = false;
                continue;
            }
            gated = line.trim() == "#[cfg(test)]";
            kept.push(line);
        }
        assert!(
            !skipping,
            "a test module was opened and never closed by a column-0 brace, so the rest of the \
             file was dropped and every needle counted over this reads nothing"
        );
        (kept.join("\n"), cut)
    }

    fn window(hwnd: isize, title: &str) -> OwnWindow {
        OwnWindow {
            hwnd,
            title: title.to_string(),
            visible: true,
            tool_window: false,
            minimised: false,
        }
    }

    // ---- pick: which window ------------------------------------------------

    #[test]
    fn the_window_with_the_asked_for_title_is_the_one_picked() {
        let windows = vec![window(1, "Deskwarden"), window(2, "Preferences")];

        assert_eq!(pick(&windows, Target::Titled("Preferences")).unwrap().hwnd, 2);
        // Positive control on the same list: the mechanism can also find the
        // other one, so a hit above is a match and not "always the first".
        assert_eq!(pick(&windows, Target::Titled("Deskwarden")).unwrap().hwnd, 1);
        assert!(
            pick(&windows, Target::Titled("Log in to Deskwarden")).is_none(),
            "a title no window has must not fall back to some other window -- raising the wrong \
             window is worse than raising none"
        );
    }

    #[test]
    fn the_tray_and_hotkey_helper_windows_are_never_what_gets_raised() {
        let mut tool = window(7, "Deskwarden");
        tool.tool_window = true;
        let mut invisible = window(8, "Deskwarden");
        invisible.visible = false;
        let mut untitled = window(9, "");
        untitled.title = String::new();

        let windows = vec![tool, invisible, untitled, window(10, "Deskwarden")];

        // `Any` walks past all three helpers to the one real window...
        assert_eq!(pick(&windows, Target::Any).unwrap().hwnd, 10);
        // ...and a titled ask does not let the tool window in by the back door
        // just because its title matches.
        assert_eq!(pick(&windows, Target::Titled("Deskwarden")).unwrap().hwnd, 10);
        // Positive control: those same three rows ARE returned once the thing
        // that disqualifies each is removed, so the filter is reading the
        // fields it names rather than rejecting everything.
        for hwnd in [7, 8, 9] {
            let fixed = vec![window(hwnd, "Deskwarden")];
            assert_eq!(pick(&fixed, Target::Any).unwrap().hwnd, hwnd);
        }
    }

    #[test]
    fn a_minimised_window_is_still_a_window_worth_raising() {
        let mut minimised = window(3, "Deskwarden");
        minimised.minimised = true;
        assert_eq!(
            pick(&[minimised], Target::Any).map(|w| w.hwnd),
            Some(3),
            "skipping minimised windows would leave the user with exactly the tray-only window \
             they reported"
        );
    }

    // ---- raise_on: whether, and what happens when refused ------------------

    #[test]
    fn a_window_that_is_behind_is_brought_to_the_front() {
        let mut desktop = FakeDesktop::new(vec![window(1, "Deskwarden")]);
        desktop.foreground = 99; // some other app

        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::Front);
        assert_eq!(desktop.calls(), vec![Call::SetForeground(1)]);
    }

    #[test]
    fn the_window_already_in_front_is_left_alone() {
        let mut desktop = FakeDesktop::new(vec![window(1, "Deskwarden")]);
        desktop.foreground = 1;

        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::AlreadyInFront);
        assert_eq!(desktop.calls(), Vec::new(), "nothing should have been called");
    }

    #[test]
    fn a_refusal_flashes_the_taskbar_button_instead_of_being_ignored() {
        let mut desktop = FakeDesktop::new(vec![window(1, "Deskwarden")]);
        desktop.foreground = 99;
        desktop.set_foreground_succeeds = false;

        assert_eq!(
            raise_on(&desktop, Target::Titled("Deskwarden")),
            Raised::Flashed,
            "SetForegroundWindow is allowed to refuse; a fix that reports success anyway is the \
             one that works on the developer's machine and not the user's"
        );
        assert_eq!(desktop.calls(), vec![Call::SetForeground(1), Call::Flash(1)]);
    }

    #[test]
    fn an_accepted_raise_does_not_flash() {
        // The positive control for the assertion above: the same desktop, the
        // same window, only the answer from Windows differs.
        let mut desktop = FakeDesktop::new(vec![window(1, "Deskwarden")]);
        desktop.foreground = 99;
        desktop.set_foreground_succeeds = true;

        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::Front);
        assert_eq!(desktop.calls(), vec![Call::SetForeground(1)]);
    }

    #[test]
    fn a_minimised_window_is_restored_before_it_is_activated() {
        let mut minimised = window(1, "Deskwarden");
        minimised.minimised = true;
        let mut desktop = FakeDesktop::new(vec![minimised]);
        desktop.foreground = 99;

        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::Front);
        assert_eq!(
            desktop.calls(),
            vec![Call::Restore(1), Call::SetForeground(1)],
            "activating an iconic window without restoring it first leaves it minimised, which is \
             the reported 'even worse in tray'"
        );
    }

    #[test]
    fn a_minimised_window_is_restored_even_when_it_is_already_the_foreground_window() {
        // Windows keeps a minimised window as the foreground window in some
        // states; the "already in front, do nothing" shortcut must not swallow
        // the restore, or the window stays invisible and this reports success.
        let mut minimised = window(1, "Deskwarden");
        minimised.minimised = true;
        let mut desktop = FakeDesktop::new(vec![minimised]);
        desktop.foreground = 1;

        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::Front);
        assert_eq!(desktop.calls(), vec![Call::Restore(1), Call::SetForeground(1)]);
    }

    #[test]
    fn a_window_that_is_not_minimised_is_never_restored() {
        // Positive control for the pair above: `Restore` is conditional, not
        // unconditional. An unconditional restore would un-maximise the vault
        // window on every single open.
        let mut desktop = FakeDesktop::new(vec![window(1, "Deskwarden")]);
        desktop.foreground = 99;

        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::Front);
        assert!(
            !desktop.calls().contains(&Call::Restore(1)),
            "calls were {:?}",
            desktop.calls()
        );
    }

    #[test]
    fn nothing_is_called_when_this_process_has_no_window_to_raise() {
        let desktop = FakeDesktop::new(Vec::new());

        assert_eq!(raise_on(&desktop, Target::Any), Raised::NoWindow);
        assert_eq!(desktop.calls(), Vec::new());
        // ...and specifically not a flash of some other process's window.
        assert_eq!(raise_on(&desktop, Target::Titled("Deskwarden")), Raised::NoWindow);
        assert_eq!(desktop.calls(), Vec::new());
    }

    // ---- the wiring at each window site ------------------------------------

    /// **Every module that opens a window and raises it**, with the source it
    /// lives in, the title identifier it opens under, and how many windows.
    ///
    /// A `const` rather than a local of
    /// `every_window_this_crate_opens_asks_to_be_brought_to_the_front`, because
    /// `every_module_in_this_crate_is_classified_as_opening_windows_or_not`
    /// reconciles `OPENS_WINDOWS` against *this exact list*. It used to hold a
    /// second, hand-written copy of the same knowledge, and two lists that
    /// agree by hand is not a guard: deleting `loading_ui`'s row from here and
    /// its `raise_window` call from `loading_ui.rs` left the whole suite green,
    /// because the classification test still found `loading_ui` in
    /// `OPENS_WINDOWS` and asked nothing further.
    ///
    /// First field is the MODULE name, not the file name, so it can be
    /// compared with the module list parsed out of `lib.rs` without a second
    /// mapping in between (`vault_window` is the only one where those differ,
    /// and it is exactly the row a hand-written mapping would get wrong).
    /// The modules that put a window on screen. Each must then appear in
    /// exactly one of [`RAISING_SITES`] (it raises, and
    /// `every_window_this_crate_opens_asks_to_be_brought_to_the_front` holds
    /// that) or [`OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE`] (it does
    /// not, and carries the reason). This list used to claim to be "the modules
    /// that test covers", which was false: the egui autofill overlay was in it
    /// and covered by nothing.
    ///
    /// At this scope rather than inside
    /// `every_module_in_this_crate_is_classified_as_opening_windows_or_not`,
    /// where it used to live, so that
    /// `only_one_window_of_this_process_can_exist_at_a_time` can count against
    /// it. That test's coverage control used to re-derive its expectation from
    /// the two tables it was chaining, which made it unfailable; this list is
    /// reconciled with `lib.rs` by a different test, so counting against it is
    /// a claim that can actually come out false.
    const OPENS_WINDOWS: [&str; 15] = [
        "app_window",
        // The autofill notice: a refused or abandoned fill, said on a card in
        // the account picker's style rather than in the system message box it
        // replaced. The SEVENTH bare-Win32 window, and the only one opened on
        // a thread of its own -- the thread the message box had -- because its
        // callers are the daemon's loop and the typing thread. See
        // [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`].
        "notice_card",
        // Design 3d's password generator. The THIRD bare-Win32 window in this
        // crate, and one for the same measured reason the other two are: an
        // egui window costs ~50 MB of OpenGL driver arenas that nothing
        // releases, against this card's low single-digit MB, and this card is
        // on the daemon's own fill path. See
        // [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`], which is the table that
        // holds its raise.
        "generate_prompt",
        "loading_ui",
        "login_ui",
        "picker_ui",
        // The account picker's card. The SECOND bare-Win32 window in this
        // crate, and one for the same measured reason `unlock_prompt` is: an
        // egui window costs ~102 MB of OpenGL driver arenas that nothing
        // releases against this card's low single-digit MB. See
        // [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`], which is the table that
        // holds its raise and which stopped being a one-row table for it.
        "picker_prompt",
        // **`preflight_card` was the fifteenth row and is not a row any
        // more.** Design 4b's send preflight -- "About to type into", "Will
        // send", hold Space -- was the confirmation shown before a stored
        // sequence typed a real password, and the owner had it removed: a fill
        // is something the user asked for twice over, and being asked a third
        // time is the app second-guessing them. The module went with the
        // screen rather than being left behind as three thousand lines of
        // Win32 nothing draws. See `vault_window::preflight`'s module doc for the
        // whole argument, and for what stayed: the gate, the refusal and the
        // foreground re-check.
        "prefs_ui",
        // Design 2a's matched-item card. The FOURTH bare-Win32 window in this
        // crate, and the one the measured argument bites hardest on: it fires
        // on every matched fill, so it is the most frequently opened surface
        // in the product and it paid ~50 MB of unreleasable OpenGL driver
        // arenas to be. It is also the one Win32 card that KEEPS its anchor --
        // it appears unbidden, beside the field the user is in -- and, unlike
        // the egui card it replaced, it takes the foreground, because its own
        // footer advertises `Enter Fill` and `Esc Dismiss` and a window that
        // never has focus cannot receive either. See
        // [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`], which is the table that
        // holds its raise.
        "prompt_card",
        // The 6b region-selection overlay. The SECOND egui viewport in this
        // crate, and the reason [`OPENS_A_VIEWPORT_AND_RAISES_IT`] stopped
        // being a one-row table -- see the argument on it.
        "region_overlay",
        // Design 3c's save-a-login card. The SIXTH bare-Win32 window in this
        // crate, and the one that retired `overlay_ui` -- the module that held
        // every egui card the daemon showed. It is the tallest card in the
        // crate, the only one with two text boxes, and the only one that holds
        // a plaintext password in a control, which is why its capture exclusion
        // is not optional. See [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`].
        "save_login_card",
        // The 4d rehearsal scratch window. The first window in this crate
        // `eframe` does not start a loop for -- it is an egui VIEWPORT, opened
        // inside the vault window's running loop. See
        // [`OPENS_A_VIEWPORT_AND_RAISES_IT`], which is the table that holds
        // its raise.
        "scratch_window",
        // Design 1d's tray popup (slice 12 of the 1.0 redesign): left click on
        // the tray icon opens it. The EIGHTH bare-Win32 window in this crate,
        // for the measured reason the other seven are -- the daemon owns the
        // tray, and an egui window would cost it ~50 MB of driver arenas for
        // ever. It takes the foreground because it is typed into (the search
        // box) and because it closes when it loses it: a panel that never has
        // focus can neither hear Esc nor notice a click elsewhere. See
        // [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`].
        "tray_popup",
        // The daemon's unlock prompt. The FIRST window in this crate that is
        // neither an `eframe` loop nor an egui viewport since the rehearsal
        // window stopped being one -- it is bare Win32, deliberately, because
        // creating an egui window costs ~95 MB of OpenGL driver arenas that
        // nothing releases. See [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`], which
        // is the table that came back to hold it.
        "unlock_prompt",
        "vault_window",
    ];

    const RAISING_SITES: [(&str, &str, &str, usize); 6] = [
        ("vault_window", include_str!("vault_window/mod.rs"), "WINDOW_TITLE", 1),
        // The single startup window: sign-in, spinner and vault in one
        // event loop. It is the ONLY window on the launch that signs in,
        // so a raise it does not ask for is a launch that lands behind
        // whatever the user was doing -- with no second window afterwards
        // to correct it, which is what the three-window flow accidentally
        // provided.
        ("app_window", include_str!("app_window.rs"), "WINDOW_TITLE", 1),
        // Added when the login window got its raise. It was excluded
        // while another agent owned that file, and an excluded site is
        // an unguarded one: the raise was applied there and nothing in
        // this test would have noticed it being deleted again.
        ("login_ui", include_str!("login_ui.rs"), "WINDOW_TITLE", 1),
        ("prefs_ui", include_str!("prefs_ui.rs"), "WINDOW_TITLE", 1),
        ("loading_ui", include_str!("loading_ui.rs"), "WINDOW_TITLE", 1),
        // Two windows, two titles; the second is checked just below the
        // loop rather than in it.
        ("picker_ui", include_str!("picker_ui.rs"), "PICK_ITEM_TITLE", 1),
    ];

    /// **Opens a window `eframe` did not start a loop for, and raises it.**
    ///
    /// The third category, and it exists because [`RAISING_SITES`] holds its
    /// windows by grepping for `run_ui_native(TITLE,` -- a needle that names
    /// `eframe`'s entry point and nothing else. `scratch_window` opens neither
    /// that nor a Win32 window: a rehearsal is started from *inside* the vault
    /// window's event loop, `winit` will not build a second one, and the answer
    /// is `show_viewport_deferred` -- a second real OS window on the SAME loop,
    /// painted by egui. It would count zero under `run_ui_native(`.
    ///
    /// Zero is exactly the wrong answer. Left in [`RAISING_SITES`] the guard
    /// would fail on a window that does everything right; moved to the
    /// exemption list it would be excused from raising when it is the one
    /// window in this crate the user is meant to sit and watch. So it is held
    /// here instead, by the needle that names how it really opens.
    ///
    /// **This table was `OPENS_A_WIN32_WINDOW_AND_RAISES_IT`, and its needle
    /// was `CreateWindowExW(`.** That was true of the rehearsal window's first
    /// implementation, which was a raw Win32 window with system `EDIT` controls
    /// and was therefore the only surface in the product with none of the app's
    /// theme, tokens or type. The table is renamed rather than joined by a
    /// fourth: there is no Win32 window left in this crate for the old one to
    /// hold, and a table kept alive for a case that no longer exists is a guard
    /// that counts zero forever.
    ///
    /// # Widened to two rows rather than made a count, and why
    ///
    /// It held one row while `scratch_window` was the only viewport in this
    /// crate, and design 6b's region overlay is the second. Three shapes were
    /// available and two of them are worse:
    ///
    /// * **A global count of `show_viewport_deferred` across the crate.** That
    ///   is what the prose on
    ///   [`only_one_window_of_this_process_can_exist_at_a_time`] used to imply
    ///   ("Nothing in this crate calls it"), and it is the shape that ages
    ///   badly: with two callers the guard can only say "two viewports exist
    ///   somewhere", which is satisfied by one module opening both -- the exact
    ///   case the exactly-one claim was written to rule out.
    /// * **A second table for the second window.** A table per window turns a
    ///   guard into a registry and the reconciliation below into a chain of
    ///   `len()`s, which is how a list stops failing.
    ///
    /// So: one row per viewport module, and every assertion in
    /// [`every_viewport_window_this_crate_opens_asks_to_be_brought_to_the_front`]
    /// stays **per-module** -- exactly one `show_viewport_deferred(`, exactly
    /// one `with_title(TITLE)`, exactly one `raise_window(TITLE)`, in *that
    /// module's own source*. Widening the array does not weaken any of them; it
    /// makes the same claim about one more file. The one property that is
    /// genuinely about the pair rather than about either row is that the titles
    /// are distinct, and that is asserted directly on the constants in
    /// [`only_one_window_of_this_process_can_exist_at_a_time`].
    ///
    /// **`region_overlay` raises, and the decision is not the automatic one.**
    /// A window in this crate was once excused from raising precisely because
    /// it was `with_always_on_top()`, and this one is too -- so the same
    /// argument appears to apply. It does not, for a reason particular to this
    /// window: always-on-top governs Z-order, not **focus**, and this surface
    /// has to receive keyboard input. Escape cancels it and `A` selects the
    /// whole screen; without the foreground those keys go to whatever the user
    /// was in, and Escape landing in someone else's app while a full-screen
    /// dimmed overlay sits on top of it with no way out is the worst failure
    /// this feature has. The egui preflight host's other reason does not apply
    /// either: it opened under the literal `"Deskwarden"` that three raising
    /// windows share, so a raise there could have picked the wrong one.
    /// `REGION_TITLE` is unique, so `raise_window`'s `find` is exact.
    const OPENS_A_VIEWPORT_AND_RAISES_IT: [(&str, &str, &str); 2] = [
        ("scratch_window", include_str!("scratch_window.rs"), "SCRATCH_TITLE"),
        ("region_overlay", include_str!("region_overlay.rs"), "REGION_TITLE"),
    ];

    /// **Opens a raw Win32 window -- no `eframe`, no egui -- and raises it.**
    ///
    /// The fourth category, and it is a table that was deleted and has come
    /// back. [`OPENS_A_VIEWPORT_AND_RAISES_IT`]'s own docstring records the
    /// deletion: it used to be `OPENS_A_WIN32_WINDOW_AND_RAISES_IT`, holding
    /// the rehearsal window's first implementation, and it was renamed rather
    /// than joined by a fourth on the stated ground that "there is no Win32
    /// window left in this crate for the old one to hold" and "a table kept
    /// alive for a case that no longer exists is a guard that counts zero
    /// forever".
    ///
    /// That reasoning was right and its premise has expired. `unlock_prompt`
    /// is a Win32 window, and it is one **on purpose and permanently**: the
    /// daemon/UI split measured a process that creates an egui window at ~95 MB
    /// of unreleasable OpenGL driver arenas against 1.61 MB for one that never
    /// does, and the unlock prompt is the surface that pays that on the
    /// commonest interaction a locked vault has. So this is not a table
    /// speculatively kept for a case that might return; it is a table for a
    /// case that is now load-bearing.
    ///
    /// **Its needle is `CreateWindowExW(`, and the raise it holds is
    /// `SetForegroundWindow`, not `raise_window`.** Both differ from every
    /// other table here and both are deliberate:
    ///
    /// * `RAISING_SITES` greps `run_ui_native(TITLE,`, which names `eframe`'s
    ///   entry point. This module does not call it and must not: calling it is
    ///   the 95 MB.
    /// * `raise_window(TITLE)` finds a window by walking this process's own
    ///   windows and matching the title. This module already **holds the
    ///   `HWND` it just created**, so going out to `EnumWindows` to find a
    ///   window it is holding would be strictly worse -- slower, and matching
    ///   on a string where an exact handle is in scope. `foreground`'s whole
    ///   reason for matching on titles is that `eframe` never hands the window
    ///   back; bare Win32 does.
    ///
    /// What is unchanged is the obligation: a window that takes the foreground
    /// has to ask for it somewhere a test can see, and a refusal has to be a
    /// handled outcome rather than an ignored return value.
    ///
    /// **Widened to two rows rather than turned into a count**, for exactly
    /// the reason [`OPENS_A_VIEWPORT_AND_RAISES_IT`] was: a crate-wide count
    /// of `CreateWindowExW(` could only say "two bare-Win32 windows exist
    /// somewhere", which one module opening both satisfies. So it is one row
    /// per module, and every assertion in
    /// [`the_bare_win32_window_this_crate_opens_asks_for_the_foreground`] is
    /// per-module: that module's own source opens under its own title, asks
    /// for the foreground exactly once, and excludes itself from capture
    /// exactly once.
    ///
    /// **`picker_prompt` excludes itself from capture too, and it shows no
    /// password.** What it shows is which accounts this user holds for the app
    /// they are in front of, which is the thing a screen recorder should not
    /// be handed -- so the same one-call check applies to it, and the
    /// assertion's message is worded for all three.
    ///
    /// **`generate_prompt` is the row the capture check exists for most.** The
    /// unlock prompt protects a password being *typed in*; the picker protects
    /// a list of account names. Design 3d paints a live generated password
    /// **on screen in the clear**, deliberately -- it is a value the user has
    /// to be able to read and re-type, and a masked generator is one nobody
    /// can check. That is the one surface in this app where a screen recorder
    /// running while the card is up would capture a credential outright.
    /// **`prompt_card` is the row that changed the rule about raising.** The
    /// three rows above it are answers to something the user asked for -- a
    /// chord, a click, a locked vault they tried to fill from -- and they take
    /// the foreground because they are typed into. Design 2a is not asked for
    /// at all: it appears because a field was focused, and its egui ancestor
    /// sat in [`OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE`] on the ground
    /// that taking the foreground is "the opposite of what this window wants".
    /// Two things retire that. The card's own footer advertises `Enter Fill`
    /// and `Esc Dismiss`, and its ancestor's source admits in the same
    /// paragraph that "Esc is not guaranteed to reach us at all" -- a card
    /// that cannot be answered the way it says it can. And the fill costs
    /// nothing for it: `injector::send_input::ensure_foreground` restores the
    /// target window before any keystroke is sent. The other reason that row
    /// gave -- that the egui overlay opened under the literal `"Deskwarden"`
    /// three raising windows share, so a raise could pick the wrong one -- is
    /// gone with the title: this card opens under `PROMPT_CARD_TITLE`, and it
    /// holds its own `HWND` and never needs to find one by name.
    ///
    /// **`notice_card` takes the foreground the way `MB_SETFOREGROUND` did for
    /// the message box it replaced**: once, on open, because it advertises
    /// Enter and Esc. It never retakes it, so a user who clicks back into
    /// their app keeps it. Its capture exclusion covers a refusal's wording,
    /// which can name an item's custom fields.
    const OPENS_A_WIN32_WINDOW_AND_RAISES_IT: [(&str, &str, &str); 7] = [
        ("unlock_prompt", include_str!("unlock_prompt.rs"), "UNLOCK_PROMPT_TITLE"),
        ("picker_prompt", include_str!("picker_prompt.rs"), "PICKER_PROMPT_TITLE"),
        ("generate_prompt", include_str!("generate_prompt.rs"), "GENERATE_PROMPT_TITLE"),
        ("prompt_card", include_str!("prompt_card.rs"), "PROMPT_CARD_TITLE"),
        ("save_login_card", include_str!("save_login_card.rs"), "SAVE_LOGIN_CARD_TITLE"),
        ("notice_card", include_str!("notice_card.rs"), "NOTICE_CARD_TITLE"),
        ("tray_popup", include_str!("tray_popup.rs"), "TRAY_POPUP_TITLE"),
    ];

    /// **Opens a window, and deliberately does not raise it -- because.**
    ///
    /// The third category, and the one whose absence made the docstring on
    /// `OPENS_WINDOWS` false as written: the egui autofill overlay opened a
    /// window, never had a row in [`RAISING_SITES`], and nothing anywhere
    /// recorded that this was a decision rather than the same omission that
    /// let `app_window` in unguarded. "Not in the raise list" and "must not be in the raise list"
    /// are different claims and now live in different places.
    ///
    /// The reason is carried in the source because it is the whole content of
    /// the exemption; the test below refuses a blank one, and refuses a module
    /// listed here that turns out to raise after all.
    ///
    /// # It is empty, and the table is kept anyway
    ///
    /// It held two modules and now holds none. The egui autofill overlay went
    /// first, with `overlay_ui`; `preflight_host` -- design 4b's confirmation
    /// -- went second, when that card was redrawn in bare Win32 as
    /// `preflight_card` and joined [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`].
    /// Both of the reasons its row gave expired at once: it opened under the
    /// literal `"Deskwarden"` three raising windows share, and the Win32 card
    /// opened under a title of its own and held its own `HWND`; and it was
    /// `with_always_on_top()`, which governs Z-order and not **focus** -- the
    /// card's send was a HELD KEY, and a card without the foreground sends
    /// that key to the app it is standing in front of, which for that card was
    /// a run of spaces typed into the very password box the sequence was aimed
    /// at.
    ///
    /// **Design 4b itself has since been removed**, on the owner's
    /// instruction: a fill is something the user deliberately asked for, so
    /// confirming it was the app second-guessing them. There is no longer any
    /// surface between a fill and its keystrokes, and `preflight_card` is gone
    /// from [`OPENS_WINDOWS`] and from the raise table with it. The reasoning
    /// above is kept because it is the record of why *no* exemption was
    /// written, which is what this table is for; the gate, the refusal and the
    /// foreground re-check all survive in `vault_window::preflight` and
    /// `injector::sequence`, and that module's doc carries the argument.
    ///
    /// **An empty table is not a dead one.** It is still chained into
    /// `every_module_in_this_crate_is_classified_as_opening_windows_or_not`,
    /// where zero rows makes the classification claim strictly stronger --
    /// *every* module that opens a window raises it -- and it is still the
    /// only place a future exemption can be written, with the checks below
    /// waiting for it. What it can no longer do is act as its own positive
    /// control, so the control that asserted it was non-empty is gone and the
    /// reason is recorded at that assertion.
    const OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE: [(&str, &str, &str); 0] = [];

    /// Every window this crate opens must actually ask to be raised, and must
    /// ask for the SAME title it opened under. Neither can be asserted by
    /// running anything: `eframe::run_ui_native` blocks on a real OS event
    /// loop and opens a real window, so no test in this crate calls any of
    /// these window functions -- deleting a `raise_window` call leaves the
    /// whole suite green, and the user gets the window-behind-everything they
    /// reported back. So it is held by source position instead. ("these four"
    /// is what this said while there were four; a count in prose goes stale
    /// silently, and every count in this test is now read off
    /// [`RAISING_SITES`].)
    ///
    /// What it can see: the call is present, once per window. What it cannot:
    /// that it runs on the frame the window first BECOMES VISIBLE on rather
    /// than somewhere unreachable. That much is visible in any diff touching
    /// these lines, and is what the comment at each call site is for.
    ///
    /// ("first exists on" is what this said while every window raised itself
    /// from its `!styled` block. They are all created `with_visible(false)`
    /// now and shown by [`crate::window_host::Reveal`] a frame later, and the
    /// raise had to move with the show: [`pick`] skips invisible windows, so a
    /// raise on the frame the window first exists on would find nothing at all.
    /// The count is unchanged -- one call per window -- which is the whole of
    /// what this test was ever able to hold.)
    ///
    /// The list itself is [`RAISING_SITES`], and a module missing from it is
    /// not merely unchecked here -- it fails
    /// `every_module_in_this_crate_is_classified_as_opening_windows_or_not`,
    /// which is what makes delisting alone insufficient to escape this test.
    #[test]
    fn every_window_this_crate_opens_asks_to_be_brought_to_the_front() {
        for (name, source, title, opens) in RAISING_SITES {
            // **The production half, not the whole file.** These are exact
            // counts over six OTHER modules' sources, and an exact count over
            // a whole file false-fires the day a fixture in one of them spells
            // the needle -- see `production_half`.
            let (source, cut) = production_half(source);
            assert!(
                cut > 0,
                "no test module was cut out of `{name}`, so this is still counting over that \
                 file's fixtures as well as its code"
            );
            assert_eq!(
                source.matches(&format!("run_ui_native({title},")).count(),
                opens,
                "{name} should open {opens} window(s) titled `{title}`"
            );
            assert_eq!(
                source.matches(&format!("raise_window({title})")).count(),
                opens,
                "{name} opens a window titled `{title}` and must raise that same window"
            );
        }

        let (picker, cut) = production_half(include_str!("picker_ui.rs"));
        assert!(cut > 0, "no test module was cut out of `picker_ui`");
        assert_eq!(picker.matches("run_ui_native(ADD_APP_TITLE,").count(), 1);
        assert_eq!(picker.matches("raise_window(ADD_APP_TITLE)").count(), 1);

        // Positive control on the matcher itself: it can count, and can tell
        // one occurrence from two -- so a count of 1 above is one call and not
        // a needle that happens to match anything.
        assert_eq!(
            "raise_window(WINDOW_TITLE); raise_window(WINDOW_TITLE);"
                .matches("raise_window(WINDOW_TITLE)")
                .count(),
            2
        );

        // **Positive control on the cut itself, which is the new thing here.**
        // Two claims, and neither is provable from the counts above:
        //
        // 1. It removes a gated test module. Fed a file whose test module
        //    spells the needle a second time, the raw count is 2 -- the false
        //    fire this change exists to stop -- and the cut count is 1.
        // 2. It removes ONLY that, and specifically not production that
        //    happens to sit below a test module. That is the interleaving
        //    every one of these six files has and the reason this is a walk
        //    rather than a split at the first gate: a split would read 1 here
        //    (the fixture's, having thrown the second real call away) and this
        //    control would still pass on the count alone. So the tail is
        //    asserted to have survived by name.
        let interleaved = concat!(
            "fn open() { run_ui_native(WINDOW_TITLE, ..); raise_window(WINDOW_TITLE); }\n",
            "#[cfg(test)]\n",
            "mod fixtures {\n",
            "    const SAMPLE: &str = \"raise_window(WINDOW_TITLE)\";\n",
            "}\n",
            "fn open_later() { raise_window(WINDOW_TITLE); let _ = SURVIVOR; }\n"
        );
        assert_eq!(
            interleaved.matches("raise_window(WINDOW_TITLE)").count(),
            3,
            "control: the fixture no longer spells the needle, so the cut below proves nothing"
        );
        let (cut_fixture, cuts) = production_half(interleaved);
        assert_eq!(cuts, 1, "the walk did not find the gated test module");
        assert_eq!(
            cut_fixture.matches("raise_window(WINDOW_TITLE)").count(),
            2,
            "the walk did not remove the occurrence inside the test module"
        );
        assert!(
            cut_fixture.contains("SURVIVOR"),
            "the walk threw away production below the test module, which is exactly what a \
             split at the first `#[cfg(test)]` would have done to these six files"
        );
    }

    /// The same claim [`every_window_this_crate_opens_asks_to_be_brought_to_the_front`]
    /// makes, for the window `eframe` did not start a loop for.
    ///
    /// What it can see: the module really opens a viewport, really opens it
    /// under the title it raises -- which is the whole of why this window may
    /// be alive alongside the vault window, see
    /// [`only_one_window_of_this_process_can_exist_at_a_time`] -- really raises
    /// that title, and has not quietly become an `eframe` window, which would
    /// move it into the other table's remit and out of this one's with both
    /// guards then reading zero.
    ///
    /// **Exactly one viewport, not at least one.** A second
    /// `show_viewport_deferred` here would be a second OS window that no table
    /// holds and no title distinguishes, which is precisely the collision the
    /// title-uniqueness argument exists to rule out.
    #[test]
    fn every_viewport_window_this_crate_opens_asks_to_be_brought_to_the_front() {
        for (name, source, title) in OPENS_A_VIEWPORT_AND_RAISES_IT {
            // The production half and then `code()`, for both reasons the
            // exemption loop below gives: an exact count over another module's
            // file false-fires on a fixture that spells the needle, and a
            // comment can hold a needle as well as a call can.
            let (production, cut) = production_half(source);
            assert!(cut > 0, "no test module was cut out of `{name}`");
            let source = code(&production);
            assert_eq!(
                source.matches("show_viewport_deferred(").count(),
                1,
                "`{name}` is listed as opening exactly one viewport and opens a different \
                 number of them"
            );
            assert_eq!(
                source.matches(&format!("with_title({title})")).count(),
                1,
                "`{name}` raises `{title}` but does not OPEN its viewport under that title. \
                 `own_window_titled` matches on the string, so a viewport built without it is a \
                 window no raise can find and no rehearsal has a target in."
            );
            assert_eq!(
                source.matches(&format!("raise_window({title})")).count(),
                1,
                "`{name}` opens a window titled `{title}` and must raise that same window"
            );
            assert_eq!(
                source.matches("run_ui_native(").count(),
                0,
                "`{name}` has become an `eframe` window. Move it to `RAISING_SITES`, which \
                 counts `run_ui_native(TITLE,` -- otherwise neither table holds its raise."
            );
        }
        // Positive control on the two zero-counts' needles, through the same
        // `code()` the loop uses: they can be found where they really are, so a
        // zero above is an absence and not a typo.
        assert!(RAISING_SITES.iter().all(|(_, s, ..)| code(s).contains("run_ui_native(")));
    }

    /// **The bare-Win32 window really opens, really opens under its own title,
    /// and really asks for the foreground.**
    ///
    /// [`OPENS_A_WIN32_WINDOW_AND_RAISES_IT`]'s sibling of the two tests above,
    /// and it has to be its own because none of their needles apply: this
    /// module calls neither `run_ui_native(` nor `show_viewport_deferred(`, and
    /// it raises by `SetForegroundWindow` on a handle it is holding rather than
    /// by `raise_window` on a title it has to go and find. A row added to
    /// either of the other tables would fail on a window that is doing
    /// everything right; a row in neither would be a window nothing checks,
    /// which is the hole this whole file exists to close.
    #[test]
    fn the_bare_win32_window_this_crate_opens_asks_for_the_foreground() {
        for (name, source, title) in OPENS_A_WIN32_WINDOW_AND_RAISES_IT {
            let (production, cut) = production_half(source);
            assert!(cut > 0, "no test module was cut out of `{name}`");
            let source = code(&production);

            assert!(
                source.contains(&format!("&HSTRING::from({title})")),
                "`{name}` does not open its window under `{title}`. The title is what keeps \
                 `pick`'s `find` exact while this window is up alongside the tray's and the hotkey \
                 listener's helper windows, and \
                 `only_one_window_of_this_process_can_exist_at_a_time` asserts it is unique -- an \
                 assertion about a constant no window is actually opened under proves nothing."
            );
            assert_eq!(
                source.matches("SetForegroundWindow(").count(),
                1,
                "`{name}` opens a window the user has to type into and does not ask for the \
                 foreground exactly once. This surface is answered by typing; without the \
                 foreground the keystrokes go to whatever the user was in, which for a master \
                 password is considerably worse than a window sitting behind something."
            );
            assert_eq!(
                source.matches("SetWindowDisplayAffinity(").count(),
                1,
                "`{name}` shows something a screen recorder must not be handed -- a master \
                 password, or the list of which accounts this user holds for the app in front of \
                 them -- and does not exclude itself from screen capture exactly once. \
                 `unlock_prompt`'s own `the_capture_exclusion_goes_on_the_top_level_window` holds \
                 that the call is MADE and reaches the top-level window rather than the child \
                 `EDIT` (which Windows refuses with E_INVALIDARG); this holds that the call is \
                 still in the file at all."
            );
            assert_eq!(
                source.matches("run_ui_native(").count(),
                0,
                "`{name}` has become an `eframe` window, which is the ~95 MB of unreleasable \
                 OpenGL driver arenas this surface exists to not spend. If that is deliberate, \
                 move it to `RAISING_SITES` -- and re-measure, because the daemon/UI split's whole \
                 premise is that this file never links a renderer."
            );
        }
        // Positive controls on the four needles above, so none of them is a
        // count over a string that occurs nowhere. The three that must be
        // present are found by the loop itself; these are the two that must be
        // ABSENT, checked where they really do occur.
        assert!(RAISING_SITES.iter().all(|(_, s, ..)| code(s).contains("run_ui_native(")));
        assert!(
            OPENS_A_WIN32_WINDOW_AND_RAISES_IT
                .iter()
                .all(|(_, s, _)| code(&production_half(s).0).contains("CreateWindowExW(")),
            "control: the bare-Win32 table's source does not create a window at all"
        );
    }

    /// **The list above is hand-enumerated, and that is its one weakness.** A
    /// module added to this crate that opens a window is simply absent from it:
    /// every assertion still passes, and the new window is unguarded -- which
    /// is exactly what happened when `app_window` was added, and was caught by
    /// reading rather than by anything failing.
    ///
    /// So every module this crate declares must be classified, here, as one
    /// that opens windows or one that does not. Adding a module and not
    /// deciding is the failure. The module list is read out of `lib.rs` rather
    /// than written out again, because a second hand-written list would have
    /// the same hole one level up.
    ///
    /// **And being classified as opening a window is not enough on its own.**
    /// Until this test reconciled the two, `OPENS_WINDOWS` and the raise list
    /// were independent hand-written lists that merely happened to agree, so a
    /// module could be dropped from the raise table and lose its raise with
    /// every assertion still passing -- `loading_ui` was demonstrably deletable
    /// that way. It also let the egui autofill overlay sit in `OPENS_WINDOWS`
    /// with no row in the raise table at all and nothing recording why. Both are closed below,
    /// by requiring `OPENS_WINDOWS` to be exactly `RAISING_SITES` plus
    /// `OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE`, with nothing in two
    /// lists and nothing in none.
    #[test]
    fn every_module_in_this_crate_is_classified_as_opening_windows_or_not() {
        /// Everything else. Listed rather than inferred, because "this module
        /// does not open a window" is a decision someone has to make; a module
        /// missing from BOTH lists fails below rather than being quietly
        /// unguarded.
        const OPENS_NO_WINDOW: [&str; 116] = [
            // What a security key is asked, and Windows asking it: the window
            // that puts up is Windows' own, over ours.
            "security_key",
            "windows_key",
            // What a Send is: dates, states and refusals.
            "send_model",
            // How a secret is wrapped on disk, what the vault cache asks of
            // Windows, and the watcher's report as a plain record.
            "at_rest",
            "disk_cache_env",
            "window_event",
            // Types and arithmetic, most of them the shared core's: a chord's
            // spelling, the sign-in's message types, the five shortcuts, what
            // the picker is told about an item, the look settings, whether a
            // second account is possible, and one-time codes.
            "chord",
            "direct_login",
            // Copies and hashes a file being fetched; draws nothing.
            "download",
            "fill_shortcut",
            "item_facts",
            "look",
            "multi_account",
            "totp",
            "accounts",
            // The API-key sign-in stage. It draws into `app_window`'s one
            // window, exactly as `second_factor_ui` and `login_ui`'s frame do
            // -- it is a stage, not a surface. See `app_window::Stage::ApiKey`.
            "api_key_ui",
            "app",
            // A pure matching function over vault items: it scores and
            // ranks the candidates for the account picker. No Win32, no
            // window -- the card that lays out what it returns is drawn
            // elsewhere.
            "app_candidates",
            // Reads an executable's version resource and its shell icon.
            // Draws nothing itself; the edit form paints what it returns.
            "app_identity",
            "app_match",
            // Creates one named kernel object and holds its handle, so the
            // installer can tell that this app is running. No UI of any kind:
            // the window this module causes to appear is Inno Setup's "please
            // close Deskwarden" box, which belongs to setup, lives in setup's
            // process, and is the whole point -- see `app_mutex`'s own docs
            // for why setup asks rather than force-closing.
            "app_mutex",
            // Names, folders and a title suffix for a test profile, plus two
            // marker mutexes it holds. Opens no window; the windows it marks
            // are opened at their own `run_ui_native(TITLE,` as before.
            "app_profile",
            // **Registers on a window; creates none.** Its whole design is
            // that a second hidden window would have been the wrong answer:
            // `WM_POWERBROADCAST` is broadcast only to top-level windows, so a
            // message-only one would miss half the feature, and this process
            // already owns two `WS_EX_TOOLWINDOW` helpers (the tray's and the
            // hotkey manager's) that receive both messages. It calls no
            // `CreateWindowExW` and hooks no window procedure -- the messages
            // are read out of the queue `main`'s pump already drains.
            // Reads one registry value and decides whether to rewrite it.
            // No window, no drawing.
            "autostart_repair",
            "away_lock",
            "backend_policy",
            // A test-only brace matcher over source text. It is
            // `#[cfg(test)]` at its declaration and draws nothing.
            "below_cut",
            // Reads brand logo files off disk, bounds them and normalises
            // them to pixels. It draws nothing and knows nothing about a
            // window: `card_mark` turns what it returns into a texture.
            "brand_mark",
            // Hashes a password and talks to the Have I Been Pwned range
            // API. Pure logic plus one HTTP call; it draws nothing.
            "breach",
            // The whole-vault breach scan: a plan, a worker pool and a state
            // machine the Preferences page draws. It opens no window of its
            // own -- the page that draws it is `prefs_ui`.
            "breach_scan",
            // Reads the foreground browser's address field through UI
            // Automation and parses it. It asks another process's window a
            // question and draws nothing -- `injector`, where its UI
            // Automation half lives, is on this list for the same reason.
            "browser_url",
            // Downloads, hashes and verifies. It paints nothing: the modal
            // that narrates it is drawn by `login_ui`, in that window.
            "bw_acquire",
            "bw_path",
            "bw_serve",
            // The card network table: a prefix lookup and two string masks,
            // pure data with no I/O. The panes that draw what it returns are
            // `detail` and `item_list`, and neither is this module.
            "card_brand",
            // **This one DOES create a window, and is classified here on
            // purpose rather than by accident.** It is the decoration under
            // each bare-Win32 card: a `WS_EX_LAYERED | WS_EX_TRANSPARENT |
            // WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` popup carrying the card's
            // antialiased 18 px silhouette, its hairline and its soft shadow,
            // painted once per size with `UpdateLayeredWindow`. It is not a
            // surface: it holds no content, takes no input (`HTTRANSPARENT`)
            // and no focus (`MA_NOACTIVATE`), has no title, and exists only
            // between a card's creation and its `WM_DESTROY`, slaved to it --
            // placed directly below it in z-order, shown and hidden with it.
            // The raise guard in this file protects windows a user types into
            // from opening behind something; a click-through shadow cannot,
            // and the card it is slaved to IS in `OPENS_WINDOWS`, raised and
            // capture-excluded, with the shell mirroring the exclusion. Its
            // own pins (the `card_shell` tests that read its source)
            // hold the styles that make it harmless.
            "card_shell",
            // The network marks: a lookup returning `include_bytes!`-ed PNG
            // bytes. It hands a picture to whoever is painting; the tile and
            // the detail pane draw it, and neither is this module.
            "card_mark",
            // Reads this crate's own source to check that no type carrying a
            // secret derives `Debug`. Like `below_cut` it is `#[cfg(test)]`
            // at its declaration and draws nothing.
            "debug_leak_guard",
            // Puts a copied secret on the Windows clipboard through raw Win32
            // and decides when to take it back off again. It talks to the
            // system clipboard, which is not a window: it opens nothing,
            // paints nothing, and has no title for `raise_window` to match.
            "clipboard",
            // The daemon's vault, and a client's line to it: a change log, a
            // request-and-answer API, a loopback listener and the client
            // backend over it. Sockets, threads and JSON -- no window, and
            // nothing a window of theirs could be raised by.
            "change_feed",
            "daemon_link",
            "dispatch",
            "favicon",
            // **Judgement call, recorded rather than assumed.** It puts the
            // shell's `IFileOpenDialog` on screen, so "opens no window" is
            // true only in the sense this list means it: the tables above are
            // about windows THIS crate opens through `eframe::run_ui_native`
            // and must therefore raise itself, and this is not one -- it is a
            // system-modal dialog the shell owns, foregrounds and destroys,
            // with no title constant of ours and nothing for `raise_window`
            // to match on. `RAISING_SITES` greps for `run_ui_native(TITLE,`,
            // which this file has not got and cannot be given.
            "file_picker",
            // **Three scalars and a string, and it answers questions about
            // them.** It remembers which vault item the last fill used, at
            // which window, and when, so the next press of the fill hotkey at
            // that same window inside five minutes can offer it back. It
            // creates nothing, paints nothing, and has no title for
            // `foreground::pick` to match -- the card its answer causes to
            // appear is `prompt_card`'s, which is classified in its own right
            // and raised by its own site. `app_candidates` and `app_match` are
            // classified here for exactly this reason: deciding what to show
            // is not showing it.
            "fill_recall",
            "fill_stats",
            "foreground",
            "hello",
            "hotkey",
            "http_agent",
            // Text catalogs and the calls that read them: no Win32, no window.
            "i18n",
            "icon",
            "injector",
            // A pasted invite link, read: text in, two ids, an email and a
            // token out. It draws nothing -- the paste box is Shared with me's,
            // in `vault_window::share_ui`.
            "invite_link",
            // The chosen-icon custom field: its shape, its parse, its size
            // caps and one `std::fs::read` of a file somebody already picked.
            // It draws nothing and knows nothing about a window -- the shell
            // dialog belongs to `file_picker` and the modal to
            // `vault_window::icon_modal`, and neither is this module.
            "item_icon",
            "job_object",
            "key_sequence",
            // The v2 widget kit. It paints into windows other modules open
            // and has no viewport of its own.
            "kit",
            // Four `egui` glyphs for the four non-login item kinds, painted
            // into an avatar tile a caller has already allocated. It draws
            // into the window it is handed and has no viewport of its own.
            "kind_mark",
            // Civil dates, and the one place a stored UTC instant becomes the
            // wall clock the user reads. Integer arithmetic plus a single
            // Win32 timezone lookup that takes a `SYSTEMTIME` and hands back
            // a `SYSTEMTIME`: it paints nothing and opens nothing.
            "local_time",
            // A small file in the config directory naming why the vault locked.
            "lock_reason",
            "logging",
            "match_engine",
            // Parses and renders `otpauth://totp` URIs. A pure string
            // function with no I/O of any kind: it opens nothing, paints
            // nothing, and the picker and confirmation screens that will
            // draw what it returns are a later step and are not this module.
            "otpauth",
            // This crate's password generator: a recipe in, a string out.
            // Pure arithmetic over the OS CSPRNG, with no window, no dialog
            // and no I/O beyond `getrandom`. The overlay that will show what
            // it returns is a different module and is classified there.
            "password_gen",
            // Slice 6: the Generator screen's modes and strength (pure).
            "generator_mode",
            "password_strength",
            // Wraps the QR decoder: an RGBA buffer in, a string out. Pure, with
            // no I/O at all -- the region capture that will feed it is a
            // later step and is not this module.
            "qr",
            // The record payload written into a Send and read back out of
            // one, plus the passphrase seal over the TOTP seed. Pure data
            // with no I/O at all; the surfaces that will draw it are a later
            // step and are not this module.
            "record",
            // `receive_history.json`: three fields per imported Send -- a
            // timestamp, a name and the vault item id -- read and written
            // through `serde_json`. It touches one file and paints nothing.
            "receive_history",
            "sent_history",
            // `sharing_state.json`: pins, moves and the sharing org's id,
            // read and written through `serde_json`. It touches one file and
            // paints nothing.
            "sharing_state",
            // `scan_history.json`: five counts per scan, read and written
            // through `serde_json`. It touches one file and paints nothing.
            "scan_history",
            // Slice 8: one Win32 call on a window another module opened.
            "screen_share",
            // **Judgement call, recorded rather than assumed**, and the same
            // one `file_picker` above carries. The master-password re-prompt
            // does put a window on screen -- the Windows Hello verification
            // dialog -- but it is not a window THIS crate opens: it belongs
            // to the OS, which foregrounds and destroys it, and this module
            // has no title constant and no `run_ui_native` call for
            // `RAISING_SITES` to find. The module itself is a decision and a
            // gate over one call into `hello`, which is on this list for
            // exactly the same reason.
            "reprompt",
            // The direct-REST vault backend. Today it is one file of
            // client-side cryptography -- key derivation, key stretching,
            // `EncString` parsing, AES-CBC-plus-HMAC and RSA-OAEP -- with no
            // I/O of any kind: no HTTP, no API client, no login flow, and no
            // caller anywhere in the app. It cannot open a window, and when
            // the layers above it arrive, the surfaces that ask for a master
            // password will be `login_ui` and `unlock_prompt`, which are
            // classified in their own right and are not this module.
            "rest",
            // **Judgement call, recorded rather than assumed**, and a
            // different one from `file_picker`'s and `reprompt`'s above: this
            // module opens nothing at all, not even somebody else's window.
            // It calls `GetDC(None)` and `BitBlt` -- it READS the screen
            // rather than painting on it, and a device context is not a
            // window: it has no HWND, no title, nothing for `raise_window`
            // to match on and nothing that could steal the foreground. The
            // dimmed full-screen surface the user drags on IS a window, and
            // it is `region_overlay` -- which is now in `OPENS_WINDOWS` above,
            // and which is the whole point of the split: the part that shows
            // something and the part that touches the OS are separate files so
            // that this one can stay windowless.
            "screen_capture",
            // The second-factor card's state, copy and pure decisions. It
            // draws into a `Ui` the one window hands it -- `app_window`'s
            // `Stage::SecondFactor`, which is a stage of a window that already
            // exists and is already raised. Nothing here opens one.
            "second_factor_ui",
            // Builds the argument vector, the stdin JSON and the failure
            // classification for `bw send`. Pure data; the Sends screen that
            // will draw it is a later step and is not this module.
            "send",
            // Owns a loopback socket for the vault service. A socket is
            // not a window: nothing here draws, and the service runs with
            // no UI at all -- which is why it costs ~10 MB and not ~50.
            "service_host",
            // Builds JSON and filters a list by scope. Pure serde over
            // values it is handed; no socket, no vault, no window.
            "service_body",
            // Key records, scopes and expiry: serde, a hash and some
            // comparisons. No window, no socket, no clock of its own --
            // `find` is told what time it is.
            "service_keys",
            // The routing and authorisation decision as a pure function.
            // It binds no socket -- that is the process's job -- and draws
            // nothing.
            "service_api",
            // Mints, compares and parses a bearer token. Pure string work
            // and one call for random bytes; it draws nothing and knows
            // nothing about windows.
            "service_token",
            "session_store",
            "settings",
            "signature",
            // **Kernel objects and a wait, and no UI at all.** It creates a
            // named event and waits on it from a thread of its own; when a
            // newer Deskwarden signals it, this process runs its teardown and
            // exits. The two windows that belong to that handover are
            // elsewhere on purpose: the "already running" message box is
            // `main`'s, on the incoming side, and the window that
            // DISAPPEARS on the outgoing side is whichever one that process
            // already had. This module opens none and raises none.
            "single_instance",
            // Pure drawing: it copies a rectangle of a device context a card
            // already owns into a DIB, rasterises antialiased shapes over it
            // with tiny-skia and blits it back. It creates no window.
            "skia_paint",
            // Test-only at its declaration in `lib.rs`, like `below_cut`, and
            // four functions long: it builds a `VaultCache` and writes a
            // snapshot the caller already holds into it. It draws nothing,
            // owns no window, and cannot ship.
            "test_vault",
            // Test-only at its declaration in `lib.rs`, like `test_vault`: a
            // hand-rolled mock HTTP server. A TCP listener on loopback is not
            // a window and raises nothing.
            "test_http",
            // Test-only at its declaration in `lib.rs`, like `test_http`: a
            // scratch directory under `%TEMP%` and the `Drop` that removes it.
            // It creates directories, not windows.
            "test_scratch",
            // Slice 8: a registry read of Windows' app theme.
            "system_theme",
            // Popups slice: a per-thread colour table the cards' own
            // painters read; it draws nothing and owns no window.
            "gdi_palette",
            "theme",
            "tray",
            // The About page's update flow: a state machine, two worker
            // threads and a channel. It draws nothing and owns no window --
            // the frames it reports into belong to `prefs_ui`, which is
            // classified in its own right -- and the only window it can cause
            // to appear is the installer's, in a process that replaces this
            // one.
            "update_panel",
            "updater",
            // The daemon/UI process boundary: a command-line plan, a small
            // non-secret result file, and the exit-code carrier for it. It
            // decides WHAT a spawned process is asked to open and reads what
            // that process reported; the window itself belongs to
            // `vault_window`, which is classified in its own right. Nothing
            // here touches Win32 at all.
            "ui_process",
            // Signals a window that ALREADY EXISTS to show itself again; it
            // creates none of its own. The showing is a viewport command sent
            // by the process that owns the window, in `vault_window`.
            "ui_show",
            // Bitwarden's six URI match rules as one pure function: a saved
            // website and the page in the address bar in, a yes or no out.
            // No I/O and no window -- the card whose row order it decides is
            // `picker_prompt`'s.
            "uri_match",
            // One account's DPAPI-wrapped master key and refresh token: a
            // path, two file reads and a byte layout. It draws nothing, and
            // the master password it saves the user from being asked for is
            // asked for by `unlock_prompt` and `login_ui`, which own those
            // windows and are classified in their own right.
            "user_key_store",
            // The seam trait over the twenty-one vault operations, plus the
            // delegating impl for `VaultBridge`. No route, no window: it
            // moves calls that already existed, unchanged, behind a name
            // that does not mention `bw`.
            "vault_backend",
            // `change_feed`'s neighbours: see there.
            "vault_api",
            "vault_host",
            "vault_bridge",
            "vault_cache",
            // **Judgement call, recorded rather than assumed**, and exactly
            // `hello`'s and `reprompt`'s: acquiring the key for the encrypted
            // disk cache does put a window on screen -- the Windows Hello
            // verification dialog -- but it is not a window THIS crate opens.
            // It belongs to the OS, which foregrounds and destroys it, and
            // this module has no title constant and no `run_ui_native` call
            // for `RAISING_SITES` to find. What it does have, for the same
            // reported symptom ("Windows PIN screen launches in background"),
            // is `foreground::raise_this_process` immediately before each
            // call that can show one.
            "vault_disk_cache",
            // Plans an export, builds the `bw export` command and
            // classifies the result. The save dialog it is pointed at
            // is the shell's, opened elsewhere; this module draws
            // nothing and calls no `run_ui_native`.
            "vault_export",
            // Named kernel objects and a list of names: who is currently
            // using the vault. Every OS call it makes is behind the
            // `ServiceEnv` `fn` pointers, and not one of them draws. The
            // service it counts attachments to is `bw serve` or the REST
            // backend, neither of which has a window either.
            "vault_service",
            // Opens a CAMERA and not a window. It enumerates video capture
            // devices, reads frames off one on a thread of its own, and hands
            // them to `qr::decode_qr`; the preview those frames are painted
            // into is a rectangle inside the vault window's own modal, drawn
            // by `vault_window::totp_add`. It calls no `CreateWindowExW`, no
            // `run_ui_native` and no `show_viewport_*`, and has no title for
            // `raise_window` to match -- which is deliberate rather than
            // incidental: design 6a's other capture route needed a
            // full-screen overlay because the thing being captured was the
            // screen, and this one needs no surface of its own because the
            // thing being captured is in front of the machine.
            "webcam",
            // GDI painting helpers -- brushes, text and blits -- called from
            // an existing window's paint path. It creates no window of its
            // own; whatever HWND it draws into was already created by its
            // caller.
            "win32_draw",
            // The v2 autofill panel kit (slice 11): geometry, painters and
            // the done check's animation curves, all drawn into a device
            // context a card already owns. It creates no window.
            "panel_draw",
            // **Judgement call, recorded rather than assumed** -- the same
            // shape as `file_picker`'s above, and the harder of the two.
            //
            // This module DOES call `eframe::run_native`. What it does not
            // have is a window: no title constant, no `ViewportBuilder`, no
            // geometry and no frame closure. It is the `eframe::App` impl that
            // `eframe::run_ui_native` builds privately, exported so this crate
            // can override `clear_color` on it, plus the little state machine
            // that decides when a window created `with_visible(false)` may
            // appear. The window it runs belongs to whichever module called
            // it, under that module's own title.
            //
            // A row in `OPENS_WINDOWS` would need a matching row in a raise
            // table, and every one of those tables is keyed on a title
            // constant in the module's own source -- `RAISING_SITES` greps
            // `run_ui_native(TITLE,`, `OPENS_A_VIEWPORT_AND_RAISES_IT` greps
            // `with_title(TITLE)`, the Win32 table greps
            // `&HSTRING::from(TITLE)`. This file has none and can be given
            // none, because it is called by two modules with two different
            // titles and would have to hold both.
            //
            // So the guard stays where it can see something: `vault_window`
            // and `app_window` each still open at their own
            // `run_ui_native(WINDOW_TITLE,` and raise `WINDOW_TITLE` in their
            // own source, exactly as they did when they called `eframe`
            // directly, and both are still held by `RAISING_SITES`. That is
            // the whole reason this module's function is named
            // `run_ui_native` rather than anything more descriptive -- see
            // its own doc comment.
            // Not a module: the core's translation-key macro, re-exported.
            "tk",
            "window_host",
            "window_list",
            "window_watch",
        ];

        let declared: Vec<&str> = include_str!("lib.rs")
            .lines()
            // `pub use deskwarden_core::x;` and `deskwarden_ui::x` are modules
            // too: they moved to a shared crate and are reached here under
            // their old names.
            .filter_map(|line| {
                let line = line.trim();
                line.strip_prefix("pub mod ")
                    .or_else(|| line.strip_prefix("pub use deskwarden_core::"))
                    .or_else(|| line.strip_prefix("pub use deskwarden_ui::"))
            })
            .filter_map(|rest| rest.strip_suffix(';'))
            .collect();
        // Positive control: the parse really found the module list, rather
        // than an empty vector every loop below would skip.
        assert!(
            declared.len() > 20,
            "only {} modules parsed out of lib.rs -- the parse is wrong, and every check below is \
             vacuous: {declared:?}",
            declared.len()
        );
        assert!(
            declared.contains(&"vault_window"),
            "control: the parse did not find a module known to be there: {declared:?}"
        );

        for module in OPENS_WINDOWS.iter().chain(OPENS_NO_WINDOW.iter()) {
            assert!(
                declared.contains(module),
                "`{module}` is classified here but is not declared in lib.rs; if it was renamed or \
                 removed, update this list"
            );
        }
        for module in &declared {
            assert!(
                OPENS_WINDOWS.contains(module) != OPENS_NO_WINDOW.contains(module),
                "`{module}` is in neither list (or in both). Every module in this crate has to be \
                 classified: if it opens a window, add it to the `sites` table in \
                 `every_window_this_crate_opens_asks_to_be_brought_to_the_front` AND to \
                 `OPENS_WINDOWS` here, so its raise is guarded. If it does not, say so in \
                 `OPENS_NO_WINDOW`. A module in neither is a window nothing checks -- which is how \
                 `app_window` was added, unguarded, and the whole reason this test exists."
            );
        }

        // ---- and the raise lists reconcile with OPENS_WINDOWS --------------
        let raises: Vec<&str> = RAISING_SITES
            .iter()
            .map(|(module, ..)| *module)
            .chain(OPENS_A_VIEWPORT_AND_RAISES_IT.iter().map(|(module, ..)| *module))
            .chain(OPENS_A_WIN32_WINDOW_AND_RAISES_IT.iter().map(|(module, ..)| *module))
            .collect();
        let excused: Vec<&str> = OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE
            .iter()
            .map(|(module, ..)| *module)
            .collect();

        // Positive controls on the two projections, so every check below is
        // reading real names rather than iterating an empty vector.
        assert_eq!(
            raises.len(),
            RAISING_SITES.len()
                + OPENS_A_VIEWPORT_AND_RAISES_IT.len()
                + OPENS_A_WIN32_WINDOW_AND_RAISES_IT.len(),
            "control: a name per raising site -- `eframe`'s loops, the viewports and the one \
             bare-Win32 window alike"
        );
        assert!(
            raises.contains(&"scratch_window"),
            "control: the viewport raise table is being read at all: {raises:?}"
        );
        assert!(
            raises.contains(&"unlock_prompt"),
            "control: the bare-Win32 raise table is being read at all: {raises:?}"
        );
        assert!(
            raises.contains(&"vault_window"),
            "control: the raise table is being read, and by module name rather than file name \
             -- `vault_window` lives in `vault_window/mod.rs` and is the one row where those \
             differ: {raises:?}"
        );
        // **No control on `excused` being non-empty.** It is empty, and that
        // is the point: `preflight_host` was the last row, design 4b became a
        // bare-Win32 card that raised, and design 4b has since been removed
        // outright. An empty exemption list makes the
        // reconciliation below a stronger claim rather than a weaker one --
        // every module in `OPENS_WINDOWS` must now appear in a raise table --
        // and the two loops that read it are kept for the next module that
        // needs one. See the table's own docstring.
        assert!(
            excused.is_empty(),
            "the exemption list has gained a row: {excused:?}. That is allowed, but the \r
             control above was removed when it emptied -- reinstate the reasoning in that \r
             table's docstring rather than leaving this assertion to fail"
        );

        for module in OPENS_WINDOWS {
            assert!(
                raises.contains(&module) != excused.contains(&module),
                "`{module}` opens a window but is in neither `RAISING_SITES` nor \
                 `OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE` (or is in both). Saying a \
                 module opens a window is only half the decision; the other half is whether it \
                 brings that window to the front. If it should raise, add its row to \
                 `RAISING_SITES` so \
                 `every_window_this_crate_opens_asks_to_be_brought_to_the_front` holds the call \
                 -- delisting it from there is otherwise enough to delete the raise with the \
                 whole suite green, which is exactly what `loading_ui` was shown to do. If it \
                 should not, say so in the exemption list AND say why."
            );
        }
        for module in raises.iter().chain(excused.iter()) {
            assert!(
                OPENS_WINDOWS.contains(module),
                "`{module}` is listed as opening a window by the raise tables but is missing \
                 from `OPENS_WINDOWS`, so the two disagree about what this crate even puts on \
                 screen"
            );
        }

        // The exemption has to be falsifiable, or it is just a place to put
        // modules to make this test stop asking. A blank reason is not a
        // decision, and a module that DOES raise is in the wrong list -- which
        // is the failure mode of an excuse nobody rereads.
        for (module, source, reason) in OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE {
            assert!(
                reason.len() > 40,
                "`{module}` is excused from raising with no reason worth the name: {reason:?}"
            );
            // **And the reason has to be true of the source, not merely long.**
            // A reason string is prose: `loading_ui` was demonstrably
            // delistable from `RAISING_SITES` into this list behind a
            // plausible forty-character excuse, with its `raise_window` call
            // deleted and the whole suite green. What separates the real
            // exemption from that forgery is structural, and it is the
            // exemption's own first sentence: the OS keeps this window above
            // everything because the window asks it to. `with_always_on_top(`
            // was the real exemption's own structural claim, and it holds any
            // module moved here to it: an egui window genuinely kept above
            // everything by the OS says so in its builder. The table is empty
            // today, so this loop runs zero times -- see its docstring.
            //
            // **Counted over `code()`, not the raw file.** Against the raw
            // `include_str!` bytes the whole M2E escape went green with one
            // extra planted line -- a doc comment mentioning
            // `with_always_on_top(` -- because a comment can hold the needle
            // as well as a call can. Stripping comments first means only a
            // real builder call satisfies this, and only a real call site
            // trips the `raise_window(` count below.
            //
            // **And over the production half, for the same reason the raise
            // guard is**: this is an exact count over another module's file,
            // so a fixture in an exempt module's own test modules spelling
            // `with_always_on_top(` would take it to 2 and false-fire.
            let (production, cut) = production_half(source);
            assert!(cut > 0, "no test module was cut out of `{module}`");
            let source = code(&production);
            assert_eq!(
                source.matches("with_always_on_top(").count(),
                1,
                "`{module}` is excused from raising because the OS already keeps it above \
                 everything -- but its window is not `with_always_on_top()`. A window that is \
                 neither raised nor always-on-top is a window that can open behind something."
            );
            assert_eq!(
                source.matches("raise_window(").count(),
                0,
                "`{module}` is listed as deliberately not raising, but its source calls \
                 `raise_window(`. Move it to `RAISING_SITES` -- with the title identifier it \
                 opens under -- so the call is actually guarded. The stale excuse reads: \
                 {reason:?}"
            );
        }
        // Positive control for that last needle, through the same
        // comment-stripping the loop uses: it can find a raise where one
        // really is, so a count of 0 above is an absence and not a typo -- and
        // `code()` does not eat the real calls while eating the fake ones.
        assert_eq!(
            RAISING_SITES
                .iter()
                .filter(|(_, source, ..)| code(source).contains("raise_window("))
                .count(),
            RAISING_SITES.len(),
            "control: every raising site's source really does contain the needle this counted \
             to zero in the exempt ones"
        );
        // And a control on `code()` itself, in both directions -- a stripper
        // that stripped everything, or nothing, would make one of the two
        // counts above vacuous. The first line is the exact plant that took
        // the M2E escape green.
        let sample = code(concat!(
            "/// Kept above everything with with_always_on_top( in the builder.\n",
            "    let builder = builder.with_always_on_top();\n",
            "    raise_window(WINDOW_TITLE); // and this trailing one goes too\n",
        ));
        assert_eq!(
            sample.matches("with_always_on_top(").count(),
            1,
            "control: `code()` drops the needle written in a comment and keeps the one written \
             as a call -- if it dropped both, the exemption's always-on-top check passes for \
             every module; if it dropped neither, a comment is still enough to satisfy it: \
             {sample:?}"
        );
        assert_eq!(
            sample.matches("raise_window(").count(),
            1,
            "control: `code()` strips a trailing comment without eating the code before it: \
             {sample:?}"
        );
    }

    /// **The invariant that makes matching a window BY TITLE safe at all.**
    ///
    /// [`RAISING_SITES`] compares title *identifiers*; it never looks at their
    /// values. **Three** modules open a window titled literally `"Deskwarden"`
    /// -- `vault_window`, `app_window` and `loading_ui`, and all three raise.
    /// (It said "five" while `overlay_ui` was one of them, and "four" while
    /// `preflight_host` was: both are gone, and every window the daemon shows
    /// is bare Win32 now, each under a title of its own. A count in prose goes
    /// stale silently, which is why the one below is asserted.) [`pick`] is a `find`, so if two of them were ever on
    /// screen together a raise would take whichever `EnumWindows` happened to
    /// hand back first, silently and non-deterministically.
    ///
    /// **`scratch_window` is the sixth window and is deliberately not the sixth
    /// of those**, because it is the one window here that provably IS alive
    /// alongside another: it is opened from inside the vault window's frame
    /// closure and pumps its own message loop while that window is still up.
    /// Serialisation is therefore not what makes it safe -- a unique title is,
    /// and that is asserted below rather than left in prose.
    ///
    /// For the four that do share a title, the collision is not reachable
    /// today, and the reason is worth naming because it is the thing being
    /// pinned rather than the collision itself:
    ///
    /// * **No `with_any_thread`.** On Windows, `winit` refuses to build an
    ///   event loop off the main thread -- it panics -- unless the builder was
    ///   given `with_any_thread()`. So without that call anywhere, every
    ///   `eframe::run_*native` in this crate is on the main thread, and a
    ///   window opened from a spawned thread is not a second window but a
    ///   crash. This is what makes the spawn side unnecessary to check
    ///   separately: `with_any_thread` is the only door to it.
    /// * **One viewport per viewport module, and every one of them named.**
    ///   `show_viewport*` opens a second OS window inside a running loop, on
    ///   the same thread, with no `run_*native` call for `RAISING_SITES` to
    ///   count and no title for it to compare. This bullet said "Nothing in
    ///   this crate calls it" until design 4d's rehearsal window stopped being
    ///   a raw Win32 window and became one, and it said "exactly one place"
    ///   until design 6b's region overlay became the second. Both are held the
    ///   same way: `OPENS_A_VIEWPORT_AND_RAISES_IT` carries one row per
    ///   module, and the checks on it are **per-module** -- `scratch_window`
    ///   calls `show_viewport_deferred` exactly once under `SCRATCH_TITLE`,
    ///   `region_overlay` exactly once under `REGION_TITLE`. See that table for
    ///   why it was widened rather than turned into a crate-wide count. The
    ///   count below is therefore per-module rather than globally zero -- and
    ///   the two titles they open under are asserted, above, to be distinct
    ///   from each other and from the literal the five `eframe` windows share,
    ///   which is what keeps `pick`'s `find` exact while more than one window
    ///   is on screen.
    ///
    /// Together with `run_*native` blocking until its window closes -- which
    /// the queued-tray-click behaviour is itself the evidence of -- that makes
    /// the four windows strictly one-at-a-time, and `pick`'s `find` exact.
    ///
    /// **Why this rather than distinct titles.** Asserting the raising sites'
    /// title strings are pairwise distinct would fail today, so it is not a
    /// guard that can be added -- it is a demand to rename three windows. That
    /// rename was rejected: the titles are load-bearing outside this crate.
    /// `round_window_corners` (`login_ui.rs`) reaches for its window by title
    /// through [`own_window_titled`] -- process-scoped now, but still matching
    /// on the string -- and `raise_window` matches on it too; and all
    /// three files are owned elsewhere. Distinct titles would also only remove
    /// the *consequence*. Serialization is the property the code actually
    /// relies on, so it is the one written down here.
    #[test]
    fn only_one_window_of_this_process_can_exist_at_a_time() {
        // **The one window that is not serialised with the rest**, and the one
        // property that makes that safe. `scratch_window` is open while the
        // vault window is, so a title it shared with anything would make
        // `pick`'s `find` non-deterministic for exactly as long as a rehearsal
        // is on screen -- which is when a `SendInput` burst is in flight.
        //
        // One comparison where there used to be two: the second named
        // `preflight_host::PREFLIGHT_TITLE`, which was a second spelling of
        // the same `"Deskwarden"` literal. Design 4b's card took a title of
        // its own and has since been removed altogether, so there is no third
        // window to compare here either. The literal is still shared by
        // `vault_window`, `app_window` and `loading_ui`, and `WINDOW_TITLE` is
        // the one of those three this module can name.
        assert_ne!(
            crate::vault_window::rehearsal::SCRATCH_TITLE,
            crate::vault_window::WINDOW_TITLE,
            "the rehearsal scratch window shares a title with a window it is open alongside"
        );
        // Control on the comparison above: `WINDOW_TITLE` really is the shared
        // literal, so an `assert_ne!` against it is an assertion about that
        // literal and not about an unrelated name. Asserted against the string
        // itself now that no second constant spells it.
        assert_eq!(crate::vault_window::WINDOW_TITLE, "Deskwarden");

        // **The two bare-Win32 windows.** Neither is an `eframe` window, so
        // neither shares the `"Deskwarden"` literal the five above do -- but
        // both are opened from the daemon while the tray's and the hotkey
        // listener's helper windows already exist, and `pick` is a `find`. So
        // their titles are asserted distinct from each other and from the
        // shared literal, which is what keeps that `find` exact.
        assert_ne!(
            crate::picker_prompt::PICKER_PROMPT_TITLE,
            crate::unlock_prompt::UNLOCK_PROMPT_TITLE,
            "the account picker and the unlock prompt are both opened from the daemon and both \
             found by title"
        );
        assert_ne!(
            crate::picker_prompt::PICKER_PROMPT_TITLE,
            crate::vault_window::WINDOW_TITLE
        );
        assert_ne!(
            crate::unlock_prompt::UNLOCK_PROMPT_TITLE,
            crate::vault_window::WINDOW_TITLE
        );
        assert!(!crate::picker_prompt::PICKER_PROMPT_TITLE.is_empty());
        assert!(!crate::unlock_prompt::UNLOCK_PROMPT_TITLE.is_empty());

        // **The third bare-Win32 window**, design 3d's generator. It is opened
        // from the daemon while 3c's egui window has been and will be up, and
        // it is found by title like the two above.
        assert_ne!(
            crate::generate_prompt::GENERATE_PROMPT_TITLE,
            crate::picker_prompt::PICKER_PROMPT_TITLE,
            "the generator and the account picker are both opened from the daemon and both \
             found by title"
        );
        assert_ne!(
            crate::generate_prompt::GENERATE_PROMPT_TITLE,
            crate::unlock_prompt::UNLOCK_PROMPT_TITLE
        );
        assert_ne!(
            crate::generate_prompt::GENERATE_PROMPT_TITLE,
            crate::vault_window::WINDOW_TITLE
        );
        assert!(!crate::generate_prompt::GENERATE_PROMPT_TITLE.is_empty());

        // **The tray popup**, opened from the daemon's loop on a left click and
        // found by title like the cards above. It can be up while the vault
        // window is, so it shares a title with none of them.
        for other in [
            crate::vault_window::WINDOW_TITLE,
            crate::picker_prompt::PICKER_PROMPT_TITLE,
            crate::unlock_prompt::UNLOCK_PROMPT_TITLE,
            crate::generate_prompt::GENERATE_PROMPT_TITLE,
        ] {
            assert_ne!(crate::tray_popup::TRAY_POPUP_TITLE, other);
        }
        assert!(!crate::tray_popup::TRAY_POPUP_TITLE.is_empty());

        // **The 6b region overlay, the second viewport.** It is open alongside
        // the vault window too, and it takes the foreground deliberately -- so
        // a title it shared with anything would let `raise_window` bring the
        // wrong window forward while a full-screen dimmed overlay is up. All
        // three comparisons, so that a `REGION_TITLE` set to any of the titles
        // this crate already uses fails here rather than in production.
        assert_ne!(
            crate::region_overlay::REGION_TITLE,
            crate::vault_window::WINDOW_TITLE,
            "the region overlay shares a title with a window it is open alongside"
        );
        assert_ne!(
            crate::region_overlay::REGION_TITLE,
            crate::unlock_prompt::UNLOCK_PROMPT_TITLE,
            "the region overlay shares a title with a bare-Win32 card the daemon opens"
        );
        assert_ne!(
            crate::region_overlay::REGION_TITLE,
            crate::vault_window::rehearsal::SCRATCH_TITLE,
            "the two viewport windows share a title, and each is found by its own"
        );
        // Control on the three above: they are comparisons between real,
        // non-empty strings, so an `assert_ne!` against a constant that had
        // become empty would not be quietly true of everything.
        assert!(!crate::region_overlay::REGION_TITLE.is_empty());
        assert!(!crate::vault_window::rehearsal::SCRATCH_TITLE.is_empty());

        let sources = RAISING_SITES
            .iter()
            .map(|(module, source, ..)| (*module, *source))
            .chain(
                OPENS_A_VIEWPORT_AND_RAISES_IT
                    .iter()
                    .map(|(module, source, _)| (*module, *source)),
            )
            .chain(
                OPENS_A_WIN32_WINDOW_AND_RAISES_IT
                    .iter()
                    .map(|(module, source, _)| (*module, *source)),
            )
            .chain(
                OPENS_A_WINDOW_AND_DELIBERATELY_DOES_NOT_RAISE
                    .iter()
                    .map(|(module, source, _)| (*module, *source)),
            );
        // Positive control: the loop below really walks every window module.
        //
        // Counted against [`OPENS_WINDOWS`] and not against the lengths of the
        // two tables being chained. That is what this used to do --
        // `sources.count() == RAISING_SITES.len() + EXCUSED.len()` -- and
        // `sources` is *built* by chaining exactly those two iterators, so it
        // re-derived its expectation from the thing under test and could not
        // come out false for any edit at all. `OPENS_WINDOWS` is an
        // independently written list, reconciled with `lib.rs`'s `pub mod`
        // lines by
        // `every_module_in_this_crate_is_classified_as_opening_windows_or_not`,
        // so a window module dropped from both tables now fails here too.
        let walked: Vec<&str> = sources.clone().map(|(module, _)| module).collect();
        for module in OPENS_WINDOWS {
            assert!(
                walked.contains(&module),
                "`{module}` opens a window but no source for it reaches the checks below, so \
                 nothing says it cannot open a second one off the main thread: {walked:?}"
            );
        }
        assert_eq!(
            walked.len(),
            OPENS_WINDOWS.len(),
            "the window modules walked here do not match `OPENS_WINDOWS` one for one -- either \
             a module is listed in both raise tables, or one is checked here that is not \
             classified as opening a window at all: {walked:?}"
        );

        for (module, source) in sources {
            // Control on the string, not on the needle: both counts below are
            // zero, and a zero over the wrong string -- an `include_str!`
            // pointed elsewhere, or a table row whose module stopped opening a
            // window -- is indistinguishable from a zero over the right one.
            // Every window-opening module in this crate builds a viewport.
            //
            // The two counts below are deliberately NOT taken over `code()`,
            // unlike the exemption's needles: those must be 1, so a comment
            // holding the needle is an escape; these must be 0, so a comment
            // holding it is a false alarm and nothing worse. Raw is the
            // stricter side of that trade, and the strict side is the one a
            // zero-count guard wants. (The cost is that documenting
            // `with_any_thread` by name inside a window module fails this test
            // -- which is a build failure that says exactly what it means.)
            assert!(
                source.contains("ViewportBuilder") || source.contains("CreateWindowExW("),
                "control: `{module}`'s source neither builds a viewport nor creates a Win32
                 window, so it is either not the file this thinks it is or not a
                 window-opening module -- and the counts below are then zero for a reason
                 that has nothing to do with the invariant.

                 (`CreateWindowExW` was accepted here once before, for the rehearsal
                 window's first, raw-Win32 implementation, and was removed when that window
                 became an egui viewport and `ViewportBuilder` really was universal. It is
                 back for `unlock_prompt`, which is bare Win32 permanently and for a
                 measured reason -- see `OPENS_A_WIN32_WINDOW_AND_RAISES_IT`. The two
                 needles are an OR rather than a per-module table because what this control
                 asserts is only that the source is a real window-opening file; WHICH kind
                 of window it opens is the raise tables' business, and they hold it
                 per-module.)"
            );
            assert_eq!(
                source.matches("with_any_thread").count(),
                0,
                "`{module}` builds its event loop with `with_any_thread`, which lets a window \
                 open off the main thread. Four of this crate's windows are titled literally \
                 `\"Deskwarden\"`, and `raise_window` matches by title with `pick` taking the \
                 first hit in `EnumWindows` order -- so two of them alive at once is a raise \
                 that brings an arbitrary one forward. Without this call winit panics off the \
                 main thread, which is what keeps them one at a time."
            );
            // **This count is zero for every module except the one that
            // deliberately opens a viewport, and that module is checked
            // elsewhere rather than loosely here.**
            //
            // The zero is raw -- not over `code()`, not over
            // `production_half` -- for the reason given above: it must be 0, so
            // a comment holding the needle is a false alarm and nothing worse,
            // and raw is the stricter side of that trade. That strictness is
            // exactly why `scratch_window` cannot be checked here for a count
            // of ONE: its own header and its own tests discuss
            // `show_viewport_deferred` by name, and a raw count over that file
            // is seven. Loosening this to `code(production_half(..))` for
            // everyone would weaken the zero for the eight modules the zero is
            // actually about.
            //
            // So the viewport module is skipped here and held by
            // `every_viewport_window_this_crate_opens_asks_to_be_brought_to_the_front`,
            // which counts `show_viewport_deferred(` over that file's stripped
            // production half and requires exactly one -- together with the
            // `with_title(SCRATCH_TITLE)` that gives the window the unique
            // title this whole test rests on. Skipping is safe because the
            // module is not skipped from the loop: the `with_any_thread` count
            // above still runs over it, and
            // `every_module_in_this_crate_is_classified_as_opening_windows_or_not`
            // still requires it to be in exactly one raise table.
            if OPENS_A_VIEWPORT_AND_RAISES_IT.iter().any(|(name, ..)| *name == module) {
                continue;
            }
            assert_eq!(
                source.matches("show_viewport").count(),
                0,
                "`{module}` opens a second viewport, which is a second OS window on the same \
                 event loop -- with no `run_*native` call for `RAISING_SITES` to count and no \
                 title for it to compare. If that is deliberate, it belongs in \
                 `OPENS_A_VIEWPORT_AND_RAISES_IT`, which holds the title it opens under. See \
                 the title collision described on this test."
            );
        }

        // **The controls on the two needles, and why they are not `matches`
        // against a string literal.**
        //
        // They used to be exactly that: `"builder.with_any_thread(true);"
        // .matches("with_any_thread").count() == 1`. That proved `str::matches`
        // works on a literal written three lines above it in this same file --
        // it could not fail for any edit to this crate, and it never showed the
        // needle naming anything real. Worse, it read as coverage.
        //
        // What the zeros above actually depend on is that these two needles
        // name the *real* spellings of two APIs, and that the strings they are
        // counted over are the real sources.
        //
        // Neither can be controlled the way the rest of this file controls a
        // needle -- by finding it somewhere it really occurs -- because "this
        // crate contains no such call" is the invariant itself: a source-text
        // control would have to match a call that must not exist. What the
        // previous controls did instead was count each needle in a string
        // literal written three lines above them. That proved `str::matches`
        // works on a literal in the same file. It could not fail for any edit
        // to this crate, and it read as coverage.
        //
        // (They also cannot be turned into scans of `foreground.rs` itself:
        // the literal `with_any_thread` occurs in this file, so adding it to
        // the scanned set would fail the zero above on this test's own text.)
        //
        // So the two halves are controlled separately, and both can fail:
        //
        // 1. **The sources are real** -- controlled in the loop above, by a
        //    needle every window-opening module must contain. An
        //    `include_str!` pointed at the wrong file, or a table row whose
        //    source no longer opens a window, is a zero for the wrong reason.
        // 2. **`show_viewport_deferred` is the real API name** -- controlled
        //    by the compiler in `_the_show_viewport_needle_names_a_real_api`
        //    below, which calls it. A rename upstream is then a build failure
        //    here, not a needle that counts to zero forever.
        //
        // `with_any_thread` gets no compiler control, and that is a gap worth
        // naming rather than papering over: it is a `winit` trait method, and
        // `winit` is not a direct dependency of this crate (`eframe` re-exports
        // `EventLoopBuilder` and `UserEvent`, but not
        // `platform::windows::EventLoopBuilderExtWindows`, so the method cannot
        // be named here). Taking a dependency on `winit` to hold a test needle
        // was rejected as the larger risk -- it pins a second version of a
        // crate whose renderer version conflicts are already documented on this
        // crate's `eframe` dependency. What holds it instead is that the same
        // method name appears in `NativeOptions::event_loop_builder`'s own
        // documentation, which is what anyone adding the call would read.
        let _control = _the_show_viewport_needle_names_a_real_api;
    }

    /// **The compiler-checked half of the `show_viewport` needle in
    /// [`only_one_window_of_this_process_can_exist_at_a_time`].**
    ///
    /// Never called -- referenced from that test only so it cannot be dropped
    /// without the test noticing. Its whole content is that it compiles:
    /// `show_viewport_deferred` is named here in call position on the real
    /// `egui` context, so if that API is renamed upstream this file stops
    /// building instead of silently counting a stale needle to zero in every
    /// window module forever.
    #[allow(dead_code)]
    fn _the_show_viewport_needle_names_a_real_api() {
        let ctx = eframe::egui::Context::default();
        ctx.show_viewport_deferred(
            eframe::egui::ViewportId::ROOT,
            eframe::egui::ViewportBuilder::default(),
            |_, _| {},
        );
    }

    // ---- the real desktop, weakly ------------------------------------------

    /// Live, and deliberately weak -- there is no window of ours under `cargo
    /// test`, so this cannot assert an outcome. It is here for the same reason
    /// `window_list`'s live test is: a bad `LPARAM` cast or an unterminated
    /// walk in `enum_proc` has no other test at all.
    #[test]
    fn enumerating_this_processs_own_windows_terminates_and_stays_within_this_process() {
        for w in Win32Desktop.own_windows() {
            assert_ne!(w.hwnd, 0, "a null window handle came back from EnumWindows");
        }
        // `GetForegroundWindow` is allowed to return 0 (no foreground window);
        // this only pins that the call itself returns.
        let _ = Win32Desktop.foreground();
    }

    /// **A title is read out of the window structure, and never asked of
    /// the window by message.**
    ///
    /// The cost is in `win32::window_title`'s doc and cannot be reproduced
    /// here: a test process holds no GL context, so it has none of the
    /// graphics driver's windows, and every lookup in it is fast whichever
    /// way the title is read. What can be held is the shape that makes the
    /// cost impossible -- no `GetWindowTextW`, no `GetWindowTextLengthW`,
    /// and no `WM_GETTEXT` sent by hand -- and that the one reader that
    /// replaced them is the one call in this file. Reverting to the message
    /// puts 430 ms back on every lookup in every GL process, and this is the
    /// test that says so by name.
    #[test]
    fn a_title_is_read_from_the_window_structure_and_never_asked_by_message() {
        let source = include_str!("foreground.rs").replace("\r\n", "\n");
        let code = source.split("#[cfg(test)]").next().unwrap();
        assert!(code.len() < source.len(), "the test module marker was not found");
        // Comments carry the names of the calls this forbids, so only
        // statements are read.
        let statements: String = code
            .lines()
            .map(|line| match line.find("//") {
                Some(at) => &line[..at],
                None => line,
            })
            .collect::<Vec<_>>()
            .join("\n");
        for gone in [
            "GetWindowTextW",
            "GetWindowTextLengthW",
            "SendMessageW",
            "SendMessageTimeoutW",
            "WM_GETTEXT",
        ] {
            assert!(
                !statements.contains(gone),
                "`{gone}` is back in this module. On a window this process owns on another \
                 thread that is a message the owning thread has to answer, and the graphics \
                 driver's threads answer it in ~108 ms -- see `win32::window_title`"
            );
        }
        assert_eq!(
            statements.matches("InternalGetWindowText(").count(),
            1,
            "the caption is read from a different number of places than one"
        );
        // The reader is the one `enum_proc` uses, so the enumeration cannot
        // have a second, slower path of its own.
        let walker = statements
            .split("unsafe extern \"system\" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {")
            .nth(1)
            .expect("`enum_proc` is gone")
            .split("\n    }")
            .next()
            .unwrap();
        assert!(
            walker.contains("let title = window_title(hwnd);"),
            "`enum_proc` no longer names a window through `window_title`"
        );
        // And the buffer is the named capacity, with the copied length clamped
        // to it rather than trusted: a fixed buffer with an unclamped index is
        // the one way this reader could panic.
        let reader = statements
            .split("fn window_title(hwnd: HWND) -> String {")
            .nth(1)
            .expect("`window_title` is gone")
            .split("\n    }")
            .next()
            .unwrap();
        assert!(
            reader.contains("[0u16; TITLE_CAPACITY]")
                && reader.contains("clamp(0, TITLE_CAPACITY as i32)"),
            "`window_title` reads into something other than a `TITLE_CAPACITY` buffer, or \
             indexes it by an unclamped count"
        );
    }

    /// **Every title this crate looks up fits `window_title`'s buffer.**
    ///
    /// A fixed buffer truncates, and a truncated caption matches nothing --
    /// which is the right outcome for a stranger's window and the wrong one
    /// for ours. The public titles are checked by value; the private ones
    /// (`app_window`, `loading_ui`, `login_ui`, `picker_ui`, `prefs_ui`) are
    /// read off their source, where each is a `const .._TITLE: &str = "..."`
    /// on one line.
    #[test]
    fn every_title_this_crate_looks_up_fits_the_buffer() {
        let capacity = win32::TITLE_CAPACITY;
        let public: [&str; 7] = [
            crate::vault_window::WINDOW_TITLE,
            crate::vault_window::rehearsal::SCRATCH_TITLE,
            crate::region_overlay::REGION_TITLE,
            crate::picker_prompt::PICKER_PROMPT_TITLE,
            crate::unlock_prompt::UNLOCK_PROMPT_TITLE,
            crate::generate_prompt::GENERATE_PROMPT_TITLE,
            crate::tray_popup::TRAY_POPUP_TITLE,
        ];
        for title in public {
            let units = title.encode_utf16().count();
            assert!(
                units > 0 && units < capacity / 4,
                "{title:?} is {units} UTF-16 units against a buffer of {capacity}; a title \
                 near the buffer is a title one edit away from never being found"
            );
        }
        let sources = [
            ("app_window.rs", include_str!("app_window.rs")),
            ("loading_ui.rs", include_str!("loading_ui.rs")),
            ("login_ui.rs", include_str!("login_ui.rs")),
            ("picker_ui.rs", include_str!("picker_ui.rs")),
            ("prefs_ui.rs", include_str!("prefs_ui.rs")),
        ];
        let mut found = 0;
        for (name, source) in sources {
            for line in source.lines() {
                let Some(rest) = line.trim_start().strip_prefix("const ") else {
                    continue;
                };
                let Some(at) = rest.find("_TITLE: &str = \"") else {
                    continue;
                };
                let literal = &rest[at + "_TITLE: &str = \"".len()..];
                let Some(end) = literal.find('"') else {
                    continue;
                };
                let units = literal[..end].encode_utf16().count();
                assert!(
                    units > 0 && units < capacity / 4,
                    "{name}: {literal:?} is {units} UTF-16 units against a buffer of {capacity}"
                );
                found += 1;
            }
        }
        assert!(
            found >= 5,
            "control: only {found} private title literal(s) were read off the source, so the \
             scan above is over the wrong lines"
        );
    }
}
