//! This computer's own time zone, and everything else about dates.
//!
//! The calendar arithmetic, the [`LocalOffset`] trait and the labels are
//! `deskwarden-core`'s and are re-exported here. What is Windows' is the one
//! thing below: what the clock on this machine says at a given instant.

pub use deskwarden_core::local_time::*;

/// The offset Windows itself reports for this machine, resolved afresh at
/// every instant asked about.
///
/// # How it is computed, and why it is a round trip rather than a lookup
///
/// `GetTimeZoneInformation` hands back a *rule* -- a bias, a daylight bias,
/// and the two transition dates -- and applying that rule by hand means
/// reimplementing "the last Sunday in October" and getting it wrong for the
/// southern hemisphere, for zones that do not transition on a Sunday, and for
/// the year a government moves the date. `SystemTimeToTzSpecificLocalTime` is
/// the OS applying its own rule to one instant, which is the only version of
/// this that stays correct after the binary ships.
///
/// So: the UTC instant becomes a `FILETIME` by pure integer arithmetic (no
/// calendar involved), `FileTimeToSystemTime` turns it into a UTC
/// `SYSTEMTIME`, `SystemTimeToTzSpecificLocalTime` shifts it, and
/// `SystemTimeToFileTime` turns the shifted reading back into a number. The
/// **difference** between the two numbers is the offset. Nothing here parses
/// a date and nothing here needs to.
///
/// # What it does when the OS refuses
///
/// Zero -- i.e. the label shows UTC. That is not a good answer and it is not
/// dressed up as one; it is the least bad one available inside a function
/// whose signature is `-> i64`. Every one of these calls fails only if the
/// system timezone data is unreadable, which is a broken installation rather
/// than a state this app can be in. Widening the return type to propagate it
/// would put a `Result` in front of every label in the app to describe a
/// condition under which the app would not start.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemZone;

/// 100-nanosecond intervals between the FILETIME epoch (1601-01-01) and the
/// Unix epoch (1970-01-01). The one constant that relates the two.
const FILETIME_EPOCH_OFFSET_100NS: i64 = 116_444_736_000_000_000;

impl LocalOffset for SystemZone {
    fn offset_millis_at(&self, utc_millis: i64) -> i64 {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        };

        let ticks = match utc_millis.checked_mul(10_000) {
            Some(t) => t.saturating_add(FILETIME_EPOCH_OFFSET_100NS),
            // Only reachable for an instant hundreds of thousands of years
            // out, which nothing in this app produces. UTC is the honest
            // answer for a number that is not a date.
            None => return 0,
        };
        if ticks < 0 {
            // `SYSTEMTIME` cannot express a date before 1601.
            return 0;
        }
        let utc_file = FILETIME {
            dwLowDateTime: (ticks as u64 & 0xFFFF_FFFF) as u32,
            dwHighDateTime: ((ticks as u64) >> 32) as u32,
        };

        let mut utc_system = SYSTEMTIME::default();
        let mut local_system = SYSTEMTIME::default();
        let mut local_file = FILETIME::default();
        // SAFETY: every pointer is to a live local, and each call is checked
        // before the next reads what it wrote. Nothing is allocated and
        // nothing outlives this frame.
        unsafe {
            if FileTimeToSystemTime(&utc_file, &mut utc_system).is_err() {
                return 0;
            }
            // `None` for the zone means "this machine's own", which is the
            // whole question being asked.
            if SystemTimeToTzSpecificLocalTime(None, &utc_system, &mut local_system).is_err() {
                return 0;
            }
            if SystemTimeToFileTime(&local_system, &mut local_file).is_err() {
                return 0;
            }
        }

        let local_ticks = ((local_file.dwHighDateTime as u64) << 32
            | local_file.dwLowDateTime as u64) as i64;
        // Back to milliseconds, and the DIFFERENCE rather than the value: the
        // caller adds this to the instant it already has, so a wrong sign
        // here would show up as a date twice the offset away rather than as
        // a plausible-looking one.
        (local_ticks - ticks) / 10_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real call, on whatever machine runs the suite. It must answer with
    /// something a time zone can be: no zone on earth is further than fourteen
    /// hours out, and all of them sit on a quarter of an hour.
    #[test]
    fn this_machines_zone_is_one_a_zone_can_be() {
        // January and July of 2026, so both halves of a daylight-saving year
        // are asked about.
        for instant in [1_768_000_000_000, 1_784_000_000_000] {
            let offset = SystemZone.offset_millis_at(instant);
            assert!(offset.abs() <= 14 * MILLIS_PER_HOUR, "{offset}");
            assert_eq!(offset % (MILLIS_PER_HOUR / 4), 0, "{offset}");
        }
    }

    #[test]
    fn an_instant_windows_cannot_express_reads_as_utc() {
        assert_eq!(SystemZone.offset_millis_at(i64::MAX), 0);
        assert_eq!(SystemZone.offset_millis_at(-20_000_000_000_000), 0);
    }
}
