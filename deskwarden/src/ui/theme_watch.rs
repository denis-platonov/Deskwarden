//! Whether the system is in dark mode, asked at most once a second. How it is
//! asked is the app's to know.

/// The system's answer, re-read at most once a second: a window paints every
/// frame and the system should not be asked on each.
#[derive(Debug, Default)]
pub struct Watcher(std::cell::Cell<Option<(f64, bool)>>);

impl Watcher {
    /// How often the system is asked, in seconds.
    pub const EVERY: f64 = 1.0;

    /// Whether the system is dark at `now` (seconds on any steady clock), asking
    /// `read` only when the last answer is [`Self::EVERY`] old or there is
    /// none.
    pub fn dark_at(&self, now: f64, read: impl FnOnce() -> bool) -> bool {
        match self.0.get() {
            Some((at, dark)) if now - at < Self::EVERY && now >= at => dark,
            _ => {
                let dark = read();
                self.0.set(Some((now, dark)));
                dark
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watcher_asks_once_a_second_not_once_a_frame() {
        let watcher = Watcher::default();
        let asked = std::cell::Cell::new(0);
        let read = |answer: bool| {
            asked.set(asked.get() + 1);
            answer
        };
        assert!(watcher.dark_at(10.0, || read(true)));
        assert!(watcher.dark_at(10.4, || read(false)), "asked again inside the second");
        assert_eq!(asked.get(), 1);
        assert!(!watcher.dark_at(11.1, || read(false)), "a change is picked up after the second");
        assert_eq!(asked.get(), 2);
    }
}
