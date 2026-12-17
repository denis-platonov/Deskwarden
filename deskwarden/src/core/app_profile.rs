//! Which copy of the app this is, and where its files are.
//!
//! `DESKWARDEN_PROFILE=<name>` makes a process a fully separate copy, for
//! testing a build beside the one somebody uses every day. The reasons, the
//! footguns and everything that needs kernel objects -- the markers, the port
//! claims -- are in the app's own `app_profile`; this is the part that is
//! names, rules and folders, and it is the one place a folder is asked of the
//! operating system.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The environment variable that opts a process into a profile.
pub const PROFILE_ENV: &str = "DESKWARDEN_PROFILE";

/// The longest name a profile may have.
pub const MAX_NAME_LEN: usize = 32;

/// The folder, under each of this app's normal folders, that profiles live in.
pub const PROFILES_FOLDER: &str = "profiles";

/// What a profiled window title and tray tooltip end with, before the name.
/// `\u{2014}` is an em dash; written as an escape so the source stays ASCII.
pub const TITLE_MARK: &str = " \u{2014} profile ";

/// The `directories` triple this app's folders are resolved from.
const QUALIFIER: &str = "dev";

const ORGANIZATION: &str = "Deskwarden";

const APPLICATION: &str = "Deskwarden";

/// The triple `bw_acquire` has always kept its download scratch under. A
/// different triple from [`APPLICATION`]'s on purpose -- it is what shipped,
/// and moving it would leave the old scratch folder behind for nothing.
const BW_CLI_APPLICATION: &str = "deskwarden";

/// A profile name that passed [`parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile(String);

impl Profile {
    /// The name, as given.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }
}

/// Why a `DESKWARDEN_PROFILE` value was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileRefusal {
    /// The value is not valid Unicode.
    NotUnicode,
    /// The value does not match `^[a-z0-9-]{1,32}$`.
    Malformed(String),
    /// The value is well formed, but one of its names would spell an object
    /// the default copy owns -- see [`parse`].
    Reserved(String),
    /// The value is a Windows device name (`con`, `nul`, `com1`...), which no
    /// folder can have.
    DeviceName(String),
}

impl ProfileRefusal {
    /// The sentence the startup message box shows.
    #[must_use]
    pub fn message(&self) -> String {
        let shape = format!(
            "A profile name is 1 to {MAX_NAME_LEN} characters of lowercase letters, digits and \
             hyphens. Fix or clear {PROFILE_ENV} and start Deskwarden again. Nothing was started \
             and nothing was changed."
        );
        match self {
            Self::NotUnicode => {
                format!("{PROFILE_ENV} is set, but its value is not readable text. {shape}")
            }
            Self::Malformed(value) => {
                format!("{PROFILE_ENV} is set to {value:?}, which is not a valid profile name. {shape}")
            }
            Self::Reserved(value) => format!(
                "{PROFILE_ENV} is set to {value:?}. Names that are \"quit\" or start with \
                 \"quit-\" are reserved, because the app's lock under that profile would share a \
                 name with another copy's stand-down signal. {shape}"
            ),
            Self::DeviceName(value) => format!(
                "{PROFILE_ENV} is set to {value:?}, which Windows keeps for a device, so no folder \
                 can be named after it. {shape}"
            ),
        }
    }
}

/// **The whole decision about a `DESKWARDEN_PROFILE` value.** Pure.
///
/// `None` and the empty string are "no profile". Anything else must match
/// `^[a-z0-9-]{1,32}$`, and must not be `quit` or start with `quit-`: the
/// stand-down event is the app mutex's name plus `-quit`, so under those names
/// a profile's mutex would be spelled exactly like another copy's stand-down
/// event (the default's for `quit`, profile `x`'s for `quit-x`).
pub fn parse(raw: Option<&OsStr>) -> Result<Option<Profile>, ProfileRefusal> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    let value = raw.to_str().ok_or(ProfileRefusal::NotUnicode)?;
    let well_formed = (1..=MAX_NAME_LEN).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !well_formed {
        return Err(ProfileRefusal::Malformed(value.to_string()));
    }
    if value == "quit" || value.starts_with("quit-") {
        return Err(ProfileRefusal::Reserved(value.to_string()));
    }
    if is_device_name(value) {
        return Err(ProfileRefusal::DeviceName(value.to_string()));
    }
    Ok(Some(Profile(value.to_string())))
}

/// Whether `name` is one Windows keeps for a device -- `con`, `prn`, `aux`,
/// `nul`, `com0`-`com9`, `lpt0`-`lpt9` -- and so can never be a folder: the
/// profile's folders are named after it. Pure; `name` is already lowercase.
fn is_device_name(name: &str) -> bool {
    if matches!(name, "con" | "prn" | "aux" | "nul") {
        return true;
    }
    let numbered = name.strip_prefix("com").or_else(|| name.strip_prefix("lpt"));
    matches!(numbered, Some(digit) if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit())
}

/// This process's profile, once it has been read.
static ACTIVE: OnceLock<Option<Profile>> = OnceLock::new();

/// **Reads `DESKWARDEN_PROFILE` once, for the life of the process.** The
/// first statement of `main`.
///
/// On a refusal nothing is recorded, and `main` exits before anything else
/// runs. A second call returns what the first one recorded.
pub fn init_from_env() -> Result<Option<&'static Profile>, ProfileRefusal> {
    let parsed = parse(std::env::var_os(PROFILE_ENV).as_deref())?;
    Ok(ACTIVE.get_or_init(|| parsed).as_ref())
}

/// This process's profile, or `None` for the default copy.
///
/// Only what [`init_from_env`] recorded. `main` calls that before anything
/// else in every kind of launch -- daemon, window and service -- so nothing in
/// the app can ask before it is answered. A process that never called it (a
/// test binary, an example) is the default copy, whatever its environment
/// says: the suite's pins on the default's names and folders hold even for a
/// developer who has the variable set.
pub fn active() -> Option<&'static Profile> {
    ACTIVE.get().and_then(Option::as_ref)
}

/// `base` as `profile` spells it: unchanged for the default, `base-<name>`
/// under a profile. Pure.
#[must_use]
pub fn suffixed(base: &str, profile: Option<&Profile>) -> String {
    match profile {
        None => base.to_string(),
        Some(profile) => format!("{base}-{}", profile.0),
    }
}

/// **Every per-session kernel object name this app creates or opens goes
/// through here.** `base` for the default copy, `base-<name>` under a profile.
#[must_use]
pub fn kernel_name(base: &str) -> String {
    suffixed(base, active())
}

/// `root` for the default copy, `root\profiles\<name>` under a profile. Pure,
/// and **the one place a profile is applied to a path.**
#[must_use]
pub fn profiled_root(root: PathBuf, profile: Option<&Profile>) -> PathBuf {
    match profile {
        None => root,
        Some(profile) => root.join(PROFILES_FOLDER).join(&profile.0),
    }
}

/// This app's two folders, with the profile applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    /// Settings, the log, accounts, the histories and the vault cache.
    pub config_dir: PathBuf,
    /// The update downloads and the favicon cache.
    pub cache_dir: PathBuf,
}

impl AppDirs {
    /// The two folders under `profile`, from the OS's answers. Pure.
    #[must_use]
    pub fn under(config_dir: PathBuf, cache_dir: PathBuf, profile: Option<&Profile>) -> Self {
        Self {
            config_dir: profiled_root(config_dir, profile),
            cache_dir: profiled_root(cache_dir, profile),
        }
    }
}

/// **This app's folders, and the only place in the crate they are asked of
/// the OS.** `None` where the platform has none.
#[must_use]
pub fn app_dirs() -> Option<AppDirs> {
    let dirs = directories::ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)?;
    Some(AppDirs::under(
        dirs.config_dir().to_path_buf(),
        dirs.cache_dir().to_path_buf(),
        active(),
    ))
}

/// Where the Bitwarden CLI keeps its data when no account directory is
/// chosen: `None` for the default copy -- the CLI's own default,
/// `%APPDATA%\Bitwarden CLI`, as always -- and `<profile config>\bw-cli`
/// under a profile, so a test copy never signs the user's real CLI profile in
/// or out. Pure.
#[must_use]
pub fn bw_cli_fallback_for(config_dir: Option<PathBuf>, profile: Option<&Profile>) -> Option<PathBuf> {
    profile?;
    config_dir.map(|dir| dir.join("bw-cli"))
}

/// [`bw_cli_fallback_for`] for this process, created if it is used.
#[must_use]
pub fn bw_cli_fallback_dir() -> Option<PathBuf> {
    let dir = bw_cli_fallback_for(app_dirs().map(|dirs| dirs.config_dir), active())?;
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

/// The cache folder `bw_acquire` downloads the Bitwarden CLI into, with the
/// profile applied.
#[must_use]
pub fn bw_cli_cache_dir() -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", BW_CLI_APPLICATION)?;
    Some(profiled_root(dirs.cache_dir().to_path_buf(), active()))
}

/// The port `bw serve` listens on: `default` without a profile, and a port of
/// the profile's own, from 18087 to 19086, under one. Pure.
///
/// Derived from the name, not chosen at random, because the daemon and every
/// window it starts have to agree on it without being told. Two profiles may
/// land on one port; the second then finds it held and refuses to start, which
/// is what a port held by anything else already does.
#[must_use]
pub fn bw_serve_port_for(default: u16, profile: Option<&Profile>) -> u16 {
    let Some(profile) = profile else {
        return default;
    };
    // FNV-1a, 32-bit: stable across builds and platforms, unlike `std`'s
    // hasher, which is allowed to change.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in profile.0.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    // `% 1000` is below 1000, so the sum is at most 19086 and fits.
    18_087 + u16::try_from(hash % 1000).unwrap_or(0)
}

/// `false` under a profile: a test copy never writes the logon entry, never
/// changes the user's `PATH` and never runs the installer, all of which act on
/// the copy that is installed rather than on this one.
#[must_use]
pub fn touches_the_installed_copy() -> bool {
    active().is_none()
}

/// The sentence a refused install-side action gives under a profile.
#[must_use]
pub fn installed_copy_refusal(what: &str) -> String {
    let name = active().map_or("", Profile::name);
    format!(
        "this Deskwarden runs under the test profile {name:?}, and a test copy never {what}: \
         that would change the installed copy, not this one"
    )
}

/// `base` as a profiled window title or tooltip: unchanged for the default,
/// `base \u{2014} profile <name>` under a profile. Pure.
#[must_use]
pub fn marked_title(base: &str, profile: Option<&Profile>) -> String {
    match profile {
        None => base.to_string(),
        Some(profile) => format!("{base}{TITLE_MARK}{}", profile.0),
    }
}

/// [`marked_title`] for this process.
#[must_use]
pub fn window_title(base: &str) -> String {
    marked_title(base, active())
}

/// A caption read back off a window, with this process's mark taken off, so
/// that every lookup by title keeps comparing against the plain title it was
/// written with. Pure.
#[must_use]
pub fn unmarked_title(read: String, profile: Option<&Profile>) -> String {
    let Some(profile) = profile else {
        return read;
    };
    let mark = format!("{TITLE_MARK}{}", profile.0);
    match read.strip_suffix(&mark) {
        Some(base) => base.to_string(),
        None => read,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> Profile {
        parse(Some(OsStr::new(name))).expect("valid").expect("a profile")
    }

    #[test]
    fn unset_and_empty_mean_the_default_copy() {
        assert_eq!(parse(None), Ok(None));
        assert_eq!(parse(Some(OsStr::new(""))), Ok(None));
    }

    #[test]
    fn a_well_formed_name_is_a_profile() {
        for name in ["a", "test", "release-check", "0", "x-1-y", &"a".repeat(MAX_NAME_LEN)] {
            assert_eq!(parse(Some(OsStr::new(name))).unwrap().unwrap().name(), name);
        }
    }

    #[test]
    fn an_invalid_name_is_refused_and_never_read_as_the_default() {
        let too_long = "a".repeat(MAX_NAME_LEN + 1);
        for bad in ["Test", "a b", "a_b", "a.b", "../x", "x\\y", "\u{e9}", " ", too_long.as_str()] {
            assert_eq!(
                parse(Some(OsStr::new(bad))),
                Err(ProfileRefusal::Malformed(bad.to_string())),
                "{bad:?} was not refused as malformed"
            );
        }
    }

    #[test]
    fn every_refusal_names_the_variable_and_the_way_out() {
        for refusal in [
            ProfileRefusal::NotUnicode,
            ProfileRefusal::Malformed("A".into()),
            ProfileRefusal::Reserved("quit".into()),
        ] {
            let message = refusal.message();
            assert!(message.contains(PROFILE_ENV), "{message}");
            assert!(message.contains("Nothing was started"), "{message}");
        }
    }

    #[test]
    fn windows_device_names_are_refused() {
        let mut devices = vec!["con".to_string(), "prn".into(), "aux".into(), "nul".into()];
        for n in 0..=9 {
            devices.push(format!("com{n}"));
            devices.push(format!("lpt{n}"));
        }
        for device in &devices {
            assert_eq!(
                parse(Some(OsStr::new(device))),
                Err(ProfileRefusal::DeviceName(device.clone())),
                "{device} was not refused"
            );
        }
        for fine in ["com", "lpt", "com10", "lpt1-x", "console", "conx", "nul-x", "auxiliary"] {
            assert!(parse(Some(OsStr::new(fine))).is_ok(), "{fine} was refused");
        }
        let message = ProfileRefusal::DeviceName("nul".into()).message();
        assert!(message.contains("device") && message.contains(PROFILE_ENV), "{message}");
    }

    #[test]
    fn folders_are_unchanged_by_default_and_moved_under_profiles_with_one() {
        let config = PathBuf::from(r"C:\Users\u\AppData\Roaming\Deskwarden\Deskwarden\config");
        let cache = PathBuf::from(r"C:\Users\u\AppData\Local\Deskwarden\Deskwarden\cache");

        let default = AppDirs::under(config.clone(), cache.clone(), None);
        assert_eq!(default.config_dir, config);
        assert_eq!(default.cache_dir, cache);

        let p = profile("rc");
        let profiled = AppDirs::under(config.clone(), cache.clone(), Some(&p));
        assert_eq!(profiled.config_dir, config.join("profiles").join("rc"));
        assert_eq!(profiled.cache_dir, cache.join("profiles").join("rc"));
        assert_eq!(
            profiled_root(cache.clone(), Some(&p)),
            [cache.as_path(), "profiles".as_ref(), "rc".as_ref()].iter().collect::<PathBuf>()
        );
    }

    /// The OS's answer, with no profile, is exactly `directories`' own -- the
    /// folders the default copy has always used.
    #[test]
    fn the_default_folders_are_the_ones_directories_resolves() {
        let dirs = directories::ProjectDirs::from("dev", "Deskwarden", "Deskwarden").unwrap();
        let ours = app_dirs().unwrap();
        assert_eq!(ours.config_dir, dirs.config_dir());
        assert_eq!(ours.cache_dir, dirs.cache_dir());
        let bw = directories::ProjectDirs::from("", "", "deskwarden").unwrap();
        assert_eq!(bw_cli_cache_dir().unwrap(), bw.cache_dir());
    }

    #[test]
    fn the_bw_serve_port_is_the_default_without_a_profile_and_its_own_with_one() {
        assert_eq!(bw_serve_port_for(8087, None), 8087);
        for name in ["rc", "release-check", "a", "zzzzzzzz"] {
            let port = bw_serve_port_for(8087, Some(&profile(name)));
            assert!((18_087..=19_086).contains(&port), "{name} -> {port}");
            assert_eq!(port, bw_serve_port_for(8087, Some(&profile(name))), "not stable");
        }
    }

    #[test]
    fn titles_are_marked_only_under_a_profile_and_the_mark_comes_back_off() {
        let p = profile("rc");
        assert_eq!(marked_title("Deskwarden", None), "Deskwarden");
        assert_eq!(marked_title("Deskwarden", Some(&p)), "Deskwarden \u{2014} profile rc");
        assert_eq!(unmarked_title("Deskwarden \u{2014} profile rc".into(), Some(&p)), "Deskwarden");
        assert_eq!(unmarked_title("Deskwarden".into(), Some(&p)), "Deskwarden");
        assert_eq!(
            unmarked_title("Deskwarden \u{2014} profile rc".into(), None),
            "Deskwarden \u{2014} profile rc",
            "the default copy reads captions exactly as before"
        );
        assert_eq!(
            unmarked_title("Deskwarden \u{2014} profile other".into(), Some(&p)),
            "Deskwarden \u{2014} profile other",
            "only this profile's own mark is taken off"
        );
    }
}
