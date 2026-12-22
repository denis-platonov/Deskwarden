//! Copying a value, and taking it back off the clipboard afterwards.
//!
//! One worker owns the clipboard for the life of the app. It clears what it
//! put there after a while, when the vault locks and on quitting, as Settings
//! says, but only while the clipboard still holds it: something copied since is
//! the user's.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use deskwarden_core::settings::{ClearInterval, Settings};
use zeroize::Zeroizing;

/// A system clipboard, as far as this module needs one.
pub trait Board {
    /// Puts `text` on the board, marked as a password where the system has a
    /// mark for that. `false` if the system refused it.
    fn put(&mut self, text: &str) -> bool;
    fn clear(&mut self);
    /// A number that changes whenever anyone changes the board.
    fn stamp(&mut self) -> i64;
}

enum ClipJob {
    Copy(Zeroizing<String>),
    /// How long what is copied from now on stays; `None` leaves it there.
    KeepFor(Option<Duration>),
    /// Clear what is still ours, then say so.
    TakeBack(Sender<()>),
}

/// Where [`copy_selected`] sends: the window's own clipboard worker.
static SELECTED: std::sync::Mutex<Option<Sender<ClipJob>>> = std::sync::Mutex::new(None);

/// Copies text that was selected on screen, through the same worker as the
/// copy buttons, so it too is marked and taken back.
pub fn copy_selected(text: &str) {
    let to = SELECTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(jobs) = to.as_ref() {
        let _ = jobs.send(ClipJob::Copy(Zeroizing::new(text.to_string())));
    }
}

/// The app's end of the clipboard worker.
pub struct Clip {
    jobs: Sender<ClipJob>,
}

impl Clip {
    pub fn system() -> Self {
        let clip = Self::over(system_board, Settings::default().clipboard_clearing().timer.map(ClearInterval::duration));
        *SELECTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(clip.jobs.clone());
        clip
    }

    /// `make` runs on the worker, so the board never crosses a thread.
    pub fn over<B: Board>(make: impl FnOnce() -> B + Send + 'static, keep_for: Option<Duration>) -> Self {
        let (jobs, todo) = channel();
        std::thread::spawn(move || serve(&mut make(), &todo, keep_for));
        Self { jobs }
    }

    pub fn copy(&self, text: Zeroizing<String>) {
        if self.jobs.send(ClipJob::Copy(text)).is_err() {
            log::warn!("the clipboard worker has stopped");
        }
    }

    /// How long what is copied from now on stays; `None` leaves it there.
    pub fn keep_for(&self, time: Option<Duration>) {
        let _ = self.jobs.send(ClipJob::KeepFor(time));
    }

    /// Clears what is still ours, and waits for it, briefly.
    pub fn take_back(&self) {
        let (done, wait) = channel();
        if self.jobs.send(ClipJob::TakeBack(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn serve(board: &mut impl Board, jobs: &Receiver<ClipJob>, mut keep_for: Option<Duration>) {
    // The stamp our value went up under, and when to take it down, if ever.
    let mut ours: Option<(i64, Option<Instant>)> = None;
    loop {
        let job = match ours {
            None | Some((_, None)) => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((_, Some(until))) => jobs.recv_timeout(until.saturating_duration_since(Instant::now())),
        };
        match job {
            Ok(ClipJob::Copy(text)) => {
                ours = if board.put(&text) {
                    Some((board.stamp(), keep_for.map(|time| Instant::now() + time)))
                } else {
                    log::warn!("the clipboard did not take the copied value");
                    None
                };
            }
            Ok(ClipJob::KeepFor(time)) => keep_for = time,
            Ok(ClipJob::TakeBack(done)) => {
                take_down(board, ours.take());
                let _ = done.send(());
            }
            Err(RecvTimeoutError::Timeout) => take_down(board, ours.take()),
            Err(RecvTimeoutError::Disconnected) => {
                take_down(board, ours.take());
                return;
            }
        }
    }
}

fn take_down(board: &mut impl Board, ours: Option<(i64, Option<Instant>)>) {
    if ours.is_some_and(|(stamp, _)| board.stamp() == stamp) {
        board.clear();
    }
}

#[cfg(target_os = "macos")]
fn system_board() -> impl Board {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::NSString;

    /// `NSPasteboard.general`. The second type is the one clipboard managers
    /// agree to look for and leave alone (nspasteboard.org).
    struct General;
    impl Board for General {
        fn put(&mut self, text: &str) -> bool {
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            board.setString_forType(
                &NSString::from_str(""),
                &NSString::from_str("org.nspasteboard.ConcealedType"),
            );
            // SAFETY: a constant AppKit defines for the life of the process.
            let plain = unsafe { NSPasteboardTypeString };
            board.setString_forType(&NSString::from_str(text), plain)
        }
        fn clear(&mut self) {
            NSPasteboard::generalPasteboard().clearContents();
        }
        fn stamp(&mut self) -> i64 {
            NSPasteboard::generalPasteboard().changeCount() as i64
        }
    }
    General
}

#[cfg(target_os = "linux")]
fn system_board() -> impl Board {
    crate::linux::Desk::new()
}

/// Anywhere else this crate is only built to be tested, and leaves the real
/// clipboard alone.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system_board() -> impl Board {
    struct Nowhere;
    impl Board for Nowhere {
        fn put(&mut self, _: &str) -> bool {
            false
        }
        fn clear(&mut self) {}
        fn stamp(&mut self) -> i64 {
            0
        }
    }
    Nowhere
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A board the test can look at: its text and its stamp.
    #[derive(Clone, Default)]
    pub(crate) struct TestBoard(Arc<Mutex<(String, i64)>>);

    impl TestBoard {
        pub(crate) fn text(&self) -> String {
            self.0.lock().unwrap().0.clone()
        }

        fn set(&self, text: &str) {
            let mut held = self.0.lock().unwrap();
            *held = (text.to_string(), held.1 + 1);
        }

        pub(crate) fn wait_for(&self, text: &str) {
            let until = Instant::now() + Duration::from_secs(10);
            while self.text() != text {
                assert!(Instant::now() < until, "the board still holds {:?}", self.text());
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Board for TestBoard {
        fn put(&mut self, text: &str) -> bool {
            self.set(text);
            true
        }
        fn clear(&mut self) {
            self.set("");
        }
        fn stamp(&mut self) -> i64 {
            self.0.lock().unwrap().1
        }
    }

    pub(crate) fn over(board: &TestBoard, keep_for: Duration) -> Clip {
        let board = board.clone();
        Clip::over(move || board, Some(keep_for))
    }

    #[test]
    fn a_copied_value_is_taken_back() {
        let board = TestBoard::default();
        let clip = over(&board, Duration::from_millis(300));
        clip.copy(Zeroizing::new("s3cret".into()));
        board.wait_for("s3cret");
        board.wait_for("");
    }

    #[test]
    fn something_copied_since_is_left_alone() {
        let board = TestBoard::default();
        let clip = over(&board, Duration::from_secs(60));
        clip.copy(Zeroizing::new("s3cret".into()));
        board.wait_for("s3cret");
        // Let the worker finish reading the stamp its own copy made.
        std::thread::sleep(Duration::from_millis(100));
        board.set("the user's own");
        clip.take_back();
        assert_eq!(board.text(), "the user's own");
    }

    #[test]
    fn quitting_clears_at_once() {
        let board = TestBoard::default();
        let clip = over(&board, Duration::from_secs(60));
        clip.copy(Zeroizing::new("s3cret".into()));
        clip.take_back();
        assert_eq!(board.text(), "");
    }

    #[test]
    fn with_no_time_set_a_copy_stays_until_it_is_taken_back() {
        let board = TestBoard::default();
        let clip = over(&board, Duration::from_millis(50));
        clip.keep_for(None);
        clip.copy(Zeroizing::new("s3cret".into()));
        board.wait_for("s3cret");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(board.text(), "s3cret");
        clip.take_back();
        assert_eq!(board.text(), "");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_real_pasteboard_takes_a_value_and_gives_it_up() {
        let mut board = system_board();
        let before = board.stamp();
        assert!(board.put("deskwarden test value"));
        let put = board.stamp();
        assert_ne!(before, put);
        board.clear();
        assert_ne!(put, board.stamp());
    }
}
