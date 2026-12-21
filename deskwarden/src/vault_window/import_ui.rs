//! The Import wizard, which every app shares, and what is this app's own: its
//! writes go through the window's cache, on the window's one shared worker.

use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use eframe::egui;

pub use deskwarden_ui::vault_window::import_ui::*;

use super::import_formats::{self, Plan, Report, Sinks};
use crate::vault_cache::VaultCache;

/// The production launcher: the writes go through `cache`, on the window's one
/// shared worker.
pub fn launch_on_cache(
    ctx: egui::Context,
    cache: Arc<VaultCache>,
) -> impl FnOnce(Plan, Arc<AtomicUsize>, Arc<AtomicBool>) -> Receiver<Report> {
    move |plan, progress, cancel| {
        let (tx, rx) = mpsc::channel();
        let work = move || {
            let existing_folders = cache.folders();
            let mut create_folder = |name: &str| cache.create_folder(name);
            let mut create_item = |item: &crate::vault_bridge::NewItem| cache.create_item(item).map(|_| ());
            import_formats::run(
                plan,
                Sinks { existing_folders, create_folder: &mut create_folder, create_item: &mut create_item },
                &progress,
                &cancel,
            )
        };
        // A worker that panics is reported as a stopped import with nothing
        // known to have landed beyond the counter.
        super::spawn_reporting(ctx, tx, work, || Report { stopped_early: true, failed: 1, ..Report::default() });
        rx
    }
}
