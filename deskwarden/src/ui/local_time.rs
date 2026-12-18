//! The core's civil dates, and the machine's own time zone as the app says to
//! read it ([`install_zone`]). Until it has, the zone is UTC.

pub use deskwarden_core::local_time::*;

use std::sync::OnceLock;

static ZONE: OnceLock<fn(i64) -> i64> = OnceLock::new();

/// How this app reads the machine's offset from UTC at an instant, in
/// milliseconds. The first call wins.
pub fn install_zone(offset_millis_at: fn(i64) -> i64) {
    let _ = ZONE.set(offset_millis_at);
}

/// The machine's time zone, as the app said to read it.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemZone;

impl LocalOffset for SystemZone {
    fn offset_millis_at(&self, utc_millis: i64) -> i64 {
        ZONE.get().map_or(0, |zone| zone(utc_millis))
    }
}
