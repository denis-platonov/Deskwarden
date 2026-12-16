//! What Windows knows of the user's language and region: the display
//! languages, in preference order, and how a date and a time are written.

use crate::local_time::CivilParts;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, GetUserPreferredUILanguages,
    ENUM_DATE_FORMATS_FLAGS, LOCALE_NOUSEROVERRIDE, LOCALE_SLONGDATE, MUI_LANGUAGE_NAME,
    TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};

/// A day and a time the way the user's Windows region writes them, the month
/// by name: `December 15, 2026, 10:59 PM` in the United States. The order,
/// the separators and a 12 or 24-hour clock are the region's, including
/// anything they changed by hand in Windows' region settings.
///
/// The day is the region's long date without its weekday, for which Windows
/// has no flag -- see [`without_weekday`].
///
/// `parts` is already the user's wall clock; nothing is shifted here. Falls
/// back to [`crate::local_time::format_day_time`] for a date Windows will not
/// write (it has none before 1601).
pub fn day_time(parts: CivilParts) -> String {
    region_day_time(parts, None).unwrap_or_else(|| crate::local_time::format_day_time(parts))
}

/// [`day_time`] for the user's own region (`None`), or for a named one as it
/// ships, without the user's changes to it.
fn region_day_time(parts: CivilParts, region: Option<&str>) -> Option<String> {
    let at = SYSTEMTIME {
        wYear: u16::try_from(parts.year).ok()?,
        wMonth: u16::try_from(parts.month).ok()?,
        wDay: u16::try_from(parts.day).ok()?,
        wHour: u16::try_from(parts.hour).ok()?,
        wMinute: u16::try_from(parts.minute).ok()?,
        ..Default::default()
    };
    let name = region.map(HSTRING::from);
    // A null name is the user's own region.
    let name = name.as_ref().map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let as_shipped = if region.is_some() { LOCALE_NOUSEROVERRIDE } else { 0 };
    let (mut long_date, mut day, mut time) = ([0u16; 128], [0u16; 128], [0u16; 128]);
    // SAFETY: `name`'s string and the buffer outlive the call, which is
    // handed the buffer's real length.
    let long_date_len =
        unsafe { GetLocaleInfoEx(name, LOCALE_SLONGDATE | as_shipped, Some(&mut long_date)) };
    let pattern = HSTRING::from(without_weekday(&written(&long_date, long_date_len)?));
    // SAFETY: `at`, the strings behind `name` and `pattern` and both buffers
    // outlive the calls, and each call is handed its buffer's real length.
    let (day_len, time_len) = unsafe {
        (
            GetDateFormatEx(
                name,
                // A pattern is given, so there is no flag to pass with it.
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&at),
                PCWSTR(pattern.as_ptr()),
                Some(&mut day),
                PCWSTR::null(),
            ),
            GetTimeFormatEx(
                name,
                TIME_FORMAT_FLAGS(TIME_NOSECONDS.0 | as_shipped),
                Some(&at),
                PCWSTR::null(),
                Some(&mut time),
            ),
        )
    };
    // Newer Windows puts a narrow no-break space before PM; a plain one reads
    // the same and is in every font.
    Some(format!("{}, {}", written(&day, day_len)?, written(&time, time_len)?).replace('\u{202f}', " "))
}

/// A Windows long date pattern (`dddd, MMMM d, yyyy`) without its weekday
/// (`ddd` or `dddd`) or the comma that set it off. Text in quotes is the
/// region's own words (`d' de 'MMMM`) and is left as it is.
fn without_weekday(pattern: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut rest = pattern.chars().peekable();
    while let Some(c) = rest.next() {
        quoted ^= c == '\'';
        let mut run = 1;
        while c == 'd' && !quoted && rest.next_if_eq(&'d').is_some() {
            run += 1;
        }
        if run < 3 {
            out.extend(std::iter::repeat_n(c, run));
        }
    }
    out.trim_matches([' ', ',', '\u{60c}', '\u{3001}']).to_string()
}

/// The text a call wrote into `buffer`: `len` counts the closing NUL, and 0
/// is a refusal.
fn written(buffer: &[u16], len: i32) -> Option<String> {
    let len = usize::try_from(len).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(buffer.get(..len)?))
}

/// The tags Windows lists under Settings > Time & language > Language, most
/// preferred first (`en-US`, `zh-CN`, `pt-BR`...). Empty when the call
/// fails -- the caller treats that as "no preference" and shows English.
pub fn preferred_languages() -> Vec<String> {
    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: the first call passes no buffer and only asks how long one has
    // to be; the second passes a buffer of exactly that many u16s, which
    // outlives the call.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, PWSTR::null(), &mut len)
            .is_err()
            || len == 0
        {
            return Vec::new();
        }
        let mut buffer = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
        .is_err()
        {
            return Vec::new();
        }
        split_multi_string(&buffer)
    }
}

/// A double-NUL-terminated list of NUL-separated UTF-16 strings, read into
/// the strings. Stops at the first empty one.
fn split_multi_string(buffer: &[u16]) -> Vec<String> {
    buffer
        .split(|unit| *unit == 0)
        .take_while(|piece| !piece.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_written_the_way_its_region_writes_it() {
        let at = crate::local_time::civil_parts(
            crate::send::parse_iso_utc_millis("2026-12-15T22:59:07.000Z").expect("an instant"),
        );
        let of = |region| region_day_time(at, Some(region)).expect("a date");
        assert_eq!(of("en-US"), "December 15, 2026, 10:59 PM");
        assert_eq!(of("de-DE"), "15. Dezember 2026, 22:59");
        assert_eq!(of("pt-BR"), "15 de dezembro de 2026, 22:59");
    }

    #[test]
    fn only_the_weekday_leaves_a_long_date_pattern() {
        for (long, want) in [
            ("dddd, MMMM d, yyyy", "MMMM d, yyyy"),
            ("dddd, d' de 'MMMM' de 'yyyy", "d' de 'MMMM' de 'yyyy"),
            ("yyyy. MMMM d., dddd", "yyyy. MMMM d."),
            ("dd MMMM yyyy", "dd MMMM yyyy"),
            ("'dddd 'd MMMM", "'dddd 'd MMMM"),
        ] {
            assert_eq!(without_weekday(long), want, "{long}");
        }
    }

    #[test]
    fn a_date_windows_cannot_write_still_shows() {
        let at = CivilParts { year: 1500, month: 3, day: 4, hour: 16, minute: 6, second: 0, millis: 0 };
        assert_eq!(region_day_time(at, None), None);
        assert_eq!(day_time(at), "4 Mar 1500, 16:06");
    }

    #[test]
    fn a_multi_string_is_split_at_its_nuls_and_ends_at_the_empty_one() {
        let utf16: Vec<u16> = "en-US\0de-DE\0\0".encode_utf16().collect();
        assert_eq!(split_multi_string(&utf16), ["en-US", "de-DE"]);
        assert!(split_multi_string(&[0, 0]).is_empty());
        assert!(split_multi_string(&[]).is_empty());
    }

    /// The real call, on whatever machine runs the suite: it must answer
    /// without panicking, and what it answers must be tags, not noise.
    #[test]
    fn the_real_call_answers_language_tags() {
        for tag in preferred_languages() {
            assert!(
                tag.len() >= 2 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                "`{tag}` does not look like a language tag"
            );
        }
    }
}
