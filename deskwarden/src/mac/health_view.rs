//! Password health on the Mac: the shared page's report over the open vault,
//! and the breach scan Settings starts. It lives with the open vault, so
//! locking forgets what a scan found and stops one that is running.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use deskwarden_core::scan_history::ScanHistory;
use deskwarden_core::vault_bridge::VaultItem;
use deskwarden_ui::breach_scan::{ScanPanel, ScanWith, SCAN_POLL_INTERVAL};
use deskwarden_ui::vault_window::password_health::{self, HealthReport};
use eframe::egui;

#[derive(Default)]
pub struct Health {
    /// The page is in the list's and the open item's place.
    pub shown: bool,
    pub scan: ScanPanel,
    /// What earlier scans counted.
    pub history: ScanHistory,
    /// What a scan asks and where it is recorded. Without it none can run.
    pub with: Option<ScanWith>,
}

impl Health {
    pub fn over(with: Option<ScanWith>) -> Self {
        let file = with.as_ref().and_then(|w| w.history_path.as_deref());
        Self { history: file.map(ScanHistory::load).unwrap_or_default(), with, ..Self::default() }
    }

    /// Takes in what a running scan has answered since the last frame,
    /// whichever page is open.
    pub fn keep_up(&mut self, ctx: &egui::Context) {
        if self.scan.pump(now_unix_millis()) {
            if let Some(file) = self.file() {
                self.history = ScanHistory::load(file);
            }
        }
        if self.scan.is_busy() {
            ctx.request_repaint_after(SCAN_POLL_INTERVAL);
        }
    }

    fn file(&self) -> Option<&Path> {
        self.with.as_ref()?.history_path.as_deref()
    }

    /// The report on `items`, with what the last scan found.
    pub fn report(&self, items: &[VaultItem]) -> HealthReport {
        password_health::report_with_scan(items, self.scan.found())
    }
}

pub fn now_unix_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_millis()).ok()).unwrap_or(0)
}
