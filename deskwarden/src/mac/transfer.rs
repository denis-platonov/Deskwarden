//! Import and export: the shared wizard over this vault, and Bitwarden's own
//! encrypted export written to a file. The dialogs are asked for here and the
//! work is the worker's; this holds what is on screen meanwhile.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use deskwarden_core::i18n::{t, tf};
use deskwarden_core::vault_bridge::VaultItem;
use deskwarden_ui::vault_window::import_ui::{self, Answer, Wizard};
use eframe::egui;

use crate::dialogs::{Dialogs, Pick};
use crate::session::ImportJob;

/// What the save dialog suggests.
const EXPORT_NAME: &str = "bitwarden-encrypted-export.json";
/// The unfinished file, beside the one it becomes.
const PARTIAL: &str = ".partial";

#[derive(Default)]
pub struct Transfer {
    pub wizard: Option<Wizard>,
    /// A dialog that has not been answered.
    picking: Option<(Pick, Receiver<Option<PathBuf>>)>,
    /// An export is being fetched and written.
    exporting: bool,
    /// How the last export went: whether well, and in what words.
    pub said: Option<(bool, String)>,
}

/// What the window does for it.
pub enum TransferAsk {
    Import(ImportJob),
    Export(PathBuf),
    /// Close the wizard and show every item.
    SeeItems,
}

impl Transfer {
    pub fn is_exporting(&self) -> bool {
        self.exporting
    }

    /// Items are being written to the server.
    pub fn is_importing(&self) -> bool {
        self.wizard.as_ref().is_some_and(Wizard::is_running)
    }

    pub fn open_wizard(&mut self) {
        self.wizard.get_or_insert_with(Wizard::default);
    }

    pub fn ask_where_to_export(&mut self, dialogs: &Dialogs) {
        if !self.exporting {
            self.said = None;
            self.pick(dialogs, Pick::Save(EXPORT_NAME));
        }
    }

    pub fn exported(&mut self, to: &Path, went: Result<(), String>) {
        self.exporting = false;
        let path = to.display().to_string();
        self.said = Some(match went {
            Ok(()) => (true, tf("vault.export_saved", &[("path", &path)])),
            Err(why) => (false, tf("vault.export_failed", &[("path", &path), ("why", &why)])),
        });
    }

    /// Stops a running import after the item in hand, for a vault being
    /// locked under it.
    pub fn stop(&self) {
        if let Some(wizard) = &self.wizard {
            wizard.cancel();
        }
    }

    fn pick(&mut self, dialogs: &Dialogs, pick: Pick) {
        if self.picking.is_some() {
            return;
        }
        let (answer, answered) = channel();
        dialogs.ask(pick.clone(), answer);
        self.picking = Some((pick, answered));
    }

    /// Takes in an answered dialog and draws the wizard.
    pub fn draw(&mut self, ctx: &egui::Context, items: &[VaultItem], dialogs: &Dialogs) -> Option<TransferAsk> {
        let mut file = None;
        if let Some((pick, answered)) = &self.picking {
            match answered.try_recv() {
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) | Ok(None) => self.picking = None,
                Ok(Some(path)) => {
                    let pick = pick.clone();
                    self.picking = None;
                    if let Pick::Save(_) = pick {
                        self.exporting = true;
                        return Some(TransferAsk::Export(path));
                    }
                    file = Some(path);
                }
            }
        }
        let wizard = self.wizard.as_mut()?;
        // The items it wrote come with the vault the worker reads after it.
        let _ = wizard.poll();
        let (mut close, mut pick, mut ask) = (false, false, None);
        match import_ui::draw(ctx, wizard) {
            Answer::Open => {}
            Answer::Closed => close = true,
            Answer::SeeItems => {
                close = true;
                ask = Some(TransferAsk::SeeItems);
            }
            Answer::PickFile => pick = true,
            Answer::File(dropped) => file = Some(dropped),
        }
        if let Some(file) = file.filter(|_| !close) {
            wizard.begin(&file, items, |plan, progress, cancel| {
                let (report, reported) = channel();
                ask = Some(TransferAsk::Import(ImportJob { plan, progress, cancel, report }));
                reported
            });
        }
        if close {
            self.wizard = None;
        } else if pick {
            self.pick(dialogs, Pick::Open);
        }
        ask
    }
}

/// Writes `text` to `to`, whole or not at all: into a file beside it that only
/// this user can read, which then takes its name. Refuses `app_folder`, which
/// goes when the app does.
pub fn write_export(to: &Path, text: &str, app_folder: Option<&Path>) -> Result<(), String> {
    let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else {
        return Err(t("vault.export_no_directory").into());
    };
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if app_folder.is_some_and(|app| real(folder).starts_with(real(app))) {
        return Err(t("vault.export_config_dir").into());
    }
    let mut partial = name.to_os_string();
    partial.push(PARTIAL);
    let partial = folder.join(partial);
    let write = || {
        // Left by an export that was cut short.
        if partial.exists() {
            fs::remove_file(&partial)?;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&partial)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&partial, to)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&partial);
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskwarden_core::test_scratch::ScratchDir;

    #[test]
    fn an_export_is_written_whole_over_an_older_one_and_never_into_the_apps_folder() {
        let dir = ScratchDir::new("mac-export");
        let to = dir.path().join("vault.json");
        fs::write(&to, "older").unwrap();
        fs::write(dir.path().join("vault.json.partial"), "cut short").unwrap();
        write_export(&to, "newer", None).expect("written");
        assert_eq!(fs::read_to_string(&to).unwrap(), "newer");
        assert!(!dir.path().join("vault.json.partial").exists());

        let app = dir.path().join("app");
        fs::create_dir(&app).unwrap();
        let inside = app.join("vault.json");
        assert_eq!(write_export(&inside, "x", Some(&app)), Err(t("vault.export_config_dir").to_string()));
        assert!(!inside.exists());
        assert!(write_export(&dir.path().join("nowhere").join("v.json"), "x", None).is_err());
    }
}
