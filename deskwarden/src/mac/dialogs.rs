//! macOS's own open and save dialogs, as one question with one answer.
//!
//! A dialog runs its own event loop until it is answered. It is opened from
//! the main queue rather than from the frame that asked, so that loop never
//! runs inside the window's own handling of an event, and the answer comes
//! back over a channel some frames later.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A file to read.
    Open,
    /// Where to write a new file, suggested by this name.
    Save(&'static str),
}

/// Who answers: macOS, or a test. `None` is Cancel.
#[derive(Clone)]
pub struct Dialogs(Arc<dyn Fn(Pick, Sender<Option<PathBuf>>) + Send + Sync>);

impl Dialogs {
    /// `wake` is called after every answer, so the window looks for it.
    pub fn system(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake = Arc::new(wake);
        Self(Arc::new(move |pick, answer| ask(pick, answer, wake.clone())))
    }

    pub fn answered_by(answer: impl Fn(Pick) -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        Self(Arc::new(move |pick, to| drop(to.send(answer(pick)))))
    }

    pub fn ask(&self, pick: Pick, answer: Sender<Option<PathBuf>>) {
        (self.0)(pick, answer);
    }
}

#[cfg(target_os = "macos")]
fn ask(pick: Pick, answer: Sender<Option<PathBuf>>, wake: Arc<dyn Fn() + Send + Sync>) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        let _ = answer.send(run(&pick));
        wake();
    });
}

#[cfg(target_os = "macos")]
fn run(pick: &Pick) -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
    use objc2_foundation::NSString;
    // The main queue runs nowhere else.
    let main = MainThreadMarker::new()?;
    let chosen = match pick {
        Pick::Open => {
            let panel = NSOpenPanel::openPanel(main);
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            (panel.runModal() == NSModalResponseOK).then(|| panel.URL())
        }
        Pick::Save(name) => {
            let panel = NSSavePanel::savePanel(main);
            panel.setNameFieldStringValue(&NSString::from_str(name));
            (panel.runModal() == NSModalResponseOK).then(|| panel.URL())
        }
    };
    chosen.flatten()?.path().map(|path| PathBuf::from(path.to_string()))
}

#[cfg(target_os = "linux")]
use crate::linux::ask;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn ask(_: Pick, answer: Sender<Option<PathBuf>>, wake: Arc<dyn Fn() + Send + Sync>) {
    log::info!("the file dialogs are the Mac's");
    let _ = answer.send(None);
    wake();
}
