//! The core's catalogs, and a date and time written the way the user's region
//! writes them, as the app says to ([`install_day_time`]).

pub use deskwarden_core::i18n::*;

use std::sync::OnceLock;

use crate::local_time::{format_day_time, CivilParts};

static DAY_TIME: OnceLock<fn(CivilParts) -> String> = OnceLock::new();

/// How this app writes a date and time in the user's regional format. The
/// first call wins.
pub fn install_day_time(write: fn(CivilParts) -> String) {
    let _ = DAY_TIME.set(write);
}

/// `parts`, as the user's region writes a date and time; the core's own form
/// until the app has said how.
pub fn day_time(parts: CivilParts) -> String {
    DAY_TIME.get().map_or_else(|| format_day_time(parts), |write| write(parts))
}
