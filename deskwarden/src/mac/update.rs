//! Deskwarden's own updates on the Mac: the newest release on GitHub, fetched,
//! held to the SHA-256 GitHub published for it, and put in this app's place.
//!
//! What it trusts is what Windows' updater trusts, and says at length in
//! `updater.rs`: GitHub over TLS, and the account that releases. The digest
//! and the address come from one asset of one answer, and a release without a
//! digest is not offered.
//!
//! `scripts/mac/replace_app.swift` unpacks the new copy, looks at it, swaps it
//! in and opens it. **On Linux it only looks and tells**: a package belongs to
//! the system, so the reader is sent to the release's page for the next one.
//! Only `main` gives a window somewhere to look, so no test
//! and no demo asks anybody.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::words::{t, tf};
use deskwarden_core::download::{copy_reporting, file_sha256, parse_asset_digest, Sha256Digest};
use deskwarden_core::http_agent::{bounded_stall, bounded_total};

pub const GITHUB: &str = "https://api.github.com";
const LOOKS_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const CONNECT: Duration = Duration::from_secs(10);
const LOOKS_FOR: Duration = Duration::from_secs(30);
/// With nothing arriving. A slow download may take as long as it needs.
const STALLED: Duration = Duration::from_secs(15);

/// How `.github/workflows/release.yml` ends the name of what this copy is
/// updated from.
fn file_end() -> &'static str {
    #[cfg(target_os = "linux")]
    return crate::linux::package();
    #[cfg(not(target_os = "linux"))]
    "-mac-update.aar"
}

/// `1.2.3`, or `1.2.3-dev`, which comes before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: [u32; 3],
    finished: bool,
}

impl Version {
    fn read(words: &str) -> Option<Self> {
        let (numbers, finished) = words.split_once('-').map_or((words, true), |(numbers, _)| (numbers, false));
        let mut parts = numbers.split('.').map(|part| part.parse().ok());
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self { numbers, finished })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// As numbers and dots.
    pub version: String,
    url: String,
    digest: Sha256Digest,
}

impl Release {
    /// Where people read what is new in it.
    pub fn page(&self) -> String {
        format!("https://github.com/denis-platonov/deskwarden/releases/tag/v{}", self.version)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading { release: Release, done: u64, total: Option<u64> },
    Ready(Release),
    Installing(Release),
    /// With the release, if one had been found: trying again is for it.
    Failed { why: String, release: Option<Release> },
}

/// Puts the update at this path, which is this version, in the app's place and
/// opens it.
pub type Install = Arc<dyn Fn(&Path, &str) -> Result<(), String> + Send + Sync>;

/// Where updates come from, and where they go.
#[derive(Clone)]
pub struct Source {
    pub api: String,
    /// The version running.
    pub current: String,
    /// For what is fetched. Nothing else is kept there.
    pub folder: PathBuf,
    pub install: Install,
    /// Called when there is something to hear.
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Source {
    /// GitHub, for this app. `None` for a test copy, which must never replace
    /// the installed one.
    pub fn system(folder: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        deskwarden_core::app_profile::touches_the_installed_copy().then(|| Self {
            api: GITHUB.into(),
            current: crate::settings_view::app_version().into(),
            folder,
            install: Arc::new(mac::install),
            wake: Arc::new(wake),
        })
    }
}

enum Heard {
    Looked(Result<Option<Release>, String>),
    Progress(u64, Option<u64>),
    Fetched(Result<(), String>),
    Installed(Result<(), String>),
}

/// What is known about updates, and the work under way.
pub struct Updates {
    source: Source,
    stage: Stage,
    heard: Option<Receiver<Heard>>,
    looked: Option<SystemTime>,
    /// Nobody asked for the look under way, so nobody is told it failed.
    unasked: bool,
    /// A release found unasked, until it has been mentioned.
    news: Option<String>,
}

impl Updates {
    pub fn from(source: Source) -> Self {
        // What an earlier run fetched and did not use.
        let _ = std::fs::remove_dir_all(&source.folder);
        Self { source, stage: Stage::Idle, heard: None, looked: None, unasked: false, news: None }
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// The version found by a look nobody asked for, once.
    pub fn news(&mut self) -> Option<String> {
        self.news.take()
    }

    fn start(&mut self, work: impl FnOnce(&Source, &Sender<Heard>) + Send + 'static) {
        let (tell, heard) = channel();
        let source = self.source.clone();
        self.heard = Some(heard);
        std::thread::spawn(move || {
            work(&source, &tell);
            drop(tell);
            (source.wake)();
        });
    }

    /// Looks once a day, for those who leave that on. Never over a release
    /// already found.
    pub fn look_if_due(&mut self, now: SystemTime) {
        let due = self.looked.is_none_or(|at| now.duration_since(at).is_ok_and(|past| past >= LOOKS_EVERY));
        if due && self.heard.is_none() && matches!(self.stage, Stage::Idle | Stage::UpToDate | Stage::Failed { release: None, .. }) {
            self.look(now);
            self.unasked = true;
        }
    }

    /// The button, whatever it says now.
    pub fn go_on(&mut self, now: SystemTime) {
        if self.heard.is_some() {
            return;
        }
        match self.stage.clone() {
            Stage::Idle | Stage::UpToDate | Stage::Failed { release: None, .. } => self.look(now),
            Stage::Available(release) | Stage::Failed { release: Some(release), .. } => self.fetch(release),
            Stage::Ready(release) => self.install(release),
            Stage::Checking | Stage::Downloading { .. } | Stage::Installing(_) => {}
        }
    }

    fn look(&mut self, now: SystemTime) {
        self.looked = Some(now);
        self.unasked = false;
        self.stage = Stage::Checking;
        self.start(|source, tell| drop(tell.send(Heard::Looked(newest(source)))));
    }

    fn fetch(&mut self, release: Release) {
        self.stage = Stage::Downloading { release: release.clone(), done: 0, total: None };
        self.start(move |source, tell| {
            let fetched = fetch(source, &release, &|done, total| {
                let _ = tell.send(Heard::Progress(done, total));
                (source.wake)();
            });
            let _ = tell.send(Heard::Fetched(fetched));
        });
    }

    fn install(&mut self, release: Release) {
        self.stage = Stage::Installing(release.clone());
        self.start(move |source, tell| {
            let file = file_of(source, &release);
            // Looked at again right before it is used: the file has been lying
            // where anything of this user's could have changed it.
            let installed = verify(&file, &release).and_then(|()| (source.install)(&file, &release.version));
            let _ = std::fs::remove_dir_all(&source.folder);
            let _ = tell.send(Heard::Installed(installed));
        });
    }

    /// What has happened since. True once the new copy is open, when this one
    /// should quit.
    pub fn follow(&mut self) -> bool {
        while let Some(heard) = &self.heard {
            match heard.try_recv() {
                Ok(Heard::Installed(Ok(()))) => return true,
                Ok(heard) => self.hear(heard),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.heard = None,
            }
        }
        false
    }

    fn hear(&mut self, heard: Heard) {
        let release = match &self.stage {
            Stage::Downloading { release, .. } | Stage::Installing(release) => Some(release.clone()),
            _ => None,
        };
        self.stage = match (heard, release) {
            (Heard::Looked(Ok(Some(release))), _) => {
                self.news = self.unasked.then(|| release.version.clone());
                Stage::Available(release)
            }
            (Heard::Looked(Ok(None)), _) => Stage::UpToDate,
            (Heard::Looked(Err(why)), _) if self.unasked => {
                log::info!("the daily look for an update failed: {why}");
                Stage::Idle
            }
            (Heard::Progress(done, total), Some(release)) => Stage::Downloading { release, done, total },
            (Heard::Fetched(Ok(())), Some(release)) => Stage::Ready(release),
            (Heard::Looked(Err(why)) | Heard::Fetched(Err(why)) | Heard::Installed(Err(why)), release) => {
                log::warn!("the update did not go on: {why}");
                Stage::Failed { why, release }
            }
            _ => return,
        };
    }
}

/// The newest finished release with an update for this copy in it, if it is
/// newer than this app. A release gets its Mac and Linux files some minutes
/// after it comes out.
fn newest(source: &Source) -> Result<Option<Release>, String> {
    let current = Version::read(&source.current).ok_or("this copy does not know its own version")?;
    let url = format!("{}/repos/denis-platonov/deskwarden/releases?per_page=30", source.api);
    let answer = bounded_total(CONNECT, LOOKS_FOR).get(&url).call().map_err(|e| tf("mac.update_unreachable", &[("error", &e.to_string())]))?;
    let listed: serde_json::Value = answer.into_json().map_err(|e| unreadable(&e.to_string()))?;
    let mut best: Option<(Version, String, &serde_json::Value)> = None;
    for release in listed.as_array().ok_or_else(|| unreadable("not a list of releases"))? {
        if release["draft"] == true || release["prerelease"] == true {
            continue;
        }
        let Some(name) = release["tag_name"].as_str().and_then(|tag| tag.strip_prefix('v')) else { continue };
        let Some(version) = Version::read(name).filter(|v| v.finished && *v > current) else { continue };
        let assets = release["assets"].as_array().into_iter().flatten();
        let Some(asset) = assets.into_iter().find(|asset| asset["name"].as_str().is_some_and(|name| name.ends_with(file_end()))) else { continue };
        if best.as_ref().is_none_or(|(held, ..)| version > *held) {
            best = Some((version, name.to_string(), asset));
        }
    }
    let Some((_, version, asset)) = best else { return Ok(None) };
    let url = asset["browser_download_url"].as_str().ok_or_else(|| unreadable("an update with no address"))?.to_string();
    let digest = asset["digest"].as_str().ok_or("no digest".into()).and_then(parse_asset_digest).map_err(|why: String| {
        log::warn!("the update cannot be checked: {why}");
        t("mac.update_unchecked")
    })?;
    Ok(Some(Release { version, url, digest }))
}

/// The reader is told only that it was not understood; the log says how.
fn unreadable(why: &str) -> &'static str {
    log::warn!("GitHub's answer could not be read: {why}");
    t("mac.update_unreadable")
}

fn file_of(source: &Source, release: &Release) -> PathBuf {
    source.folder.join(format!("deskwarden-{}{}", release.version, file_end()))
}

fn fetch(source: &Source, release: &Release, progress: &dyn Fn(u64, Option<u64>)) -> Result<(), String> {
    std::fs::create_dir_all(&source.folder).map_err(|e| tf("mac.update_not_fetched", &[("error", &e.to_string())]))?;
    let answer = bounded_stall(CONNECT, STALLED).get(&release.url).call().map_err(|e| tf("mac.update_not_fetched", &[("error", &e.to_string())]))?;
    let total = answer.header("Content-Length").and_then(|length| length.parse().ok());
    let path = file_of(source, release);
    let copied = std::fs::File::create(&path)
        .and_then(|mut file| copy_reporting(&mut answer.into_reader(), &mut file, total, progress));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&path);
        return Err(tf("mac.update_not_fetched", &[("error", &e.to_string())]));
    }
    verify(&path, release)
}

/// Whether the file is the one GitHub described. One that is not is deleted.
fn verify(path: &Path, release: &Release) -> Result<(), String> {
    let found = file_sha256(path);
    if found.as_ref().is_ok_and(|found| *found == release.digest) {
        return Ok(());
    }
    let _ = std::fs::remove_file(path);
    Err(match found {
        Ok(found) => {
            log::warn!("what was fetched is not what GitHub published: {found}, not {}", release.digest);
            t("mac.update_unchecked").into()
        }
        Err(why) => why,
    })
}

#[cfg(target_os = "macos")]
pub mod mac {
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    use crate::words::t;

    // In the same library as Touch ID's half.
    #[link(name = "deskwarden_touch_id", kind = "static")]
    extern "C" {
        fn deskwarden_replace_app(archive: *const c_char, app: *const c_char, version: *const c_char, open: i32) -> i32;
    }

    /// Replaces the app that is running, and opens the new one.
    pub fn install(archive: &Path, version: &str) -> Result<(), String> {
        let running = std::env::current_exe().map_err(|e| e.to_string())?;
        // Deskwarden.app/Contents/MacOS/Deskwarden
        let app = running.ancestors().nth(3).filter(|app| app.extension().is_some_and(|e| e == "app"));
        replace(archive, app.ok_or(t("mac.update_move_first"))?, version, true)
    }

    pub fn replace(archive: &Path, app: &Path, version: &str, open: bool) -> Result<(), String> {
        let text = |bytes: &[u8]| CString::new(bytes).map_err(|e| e.to_string());
        let archive = text(archive.as_os_str().as_bytes())?;
        let app = text(app.as_os_str().as_bytes())?;
        let version = text(version.as_bytes())?;
        // SAFETY: each ends in a zero and outlives the call.
        match unsafe { deskwarden_replace_app(archive.as_ptr(), app.as_ptr(), version.as_ptr(), i32::from(open)) } {
            0 => Ok(()),
            -2 => Err(t("mac.update_not_trusted").into()),
            -3 => Err(t("mac.update_move_first").into()),
            -4 => Err(t("mac.update_not_allowed").into()),
            -5 => Err(t("mac.update_not_opened").into()),
            _ => Err(t("mac.update_not_unpacked").into()),
        }
    }
}

/// Anywhere else this crate is only built to be tested.
#[cfg(not(target_os = "macos"))]
pub mod mac {
    use std::path::Path;

    pub fn install(archive: &Path, version: &str) -> Result<(), String> {
        replace(archive, Path::new(""), version, true)
    }

    pub fn replace(_: &Path, _: &Path, _: &str, _: bool) -> Result<(), String> {
        Err("there is no Mac app here to replace".into())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use deskwarden_core::test_http::{server, MockServer};
    use deskwarden_core::test_scratch::ScratchDir;
    use std::sync::Mutex;
    use std::time::Instant;

    const BYTES: &[u8] = b"abc";
    const DIGEST: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn release(tag: &str, asset: &str, url: &str) -> serde_json::Value {
        let asset = serde_json::json!({ "name": asset, "browser_download_url": url, "digest": DIGEST });
        serde_json::json!({ "tag_name": tag, "draft": false, "prerelease": false, "assets": [asset] })
    }

    /// A GitHub with `releases`, whose updates are three letters.
    pub(crate) fn github(releases: impl FnOnce(&str) -> Vec<serde_json::Value>) -> MockServer {
        let mut server = server();
        let file = format!("{}/file", server.url());
        let list = serde_json::Value::Array(releases(&file));
        server.mock("GET", "/repos/denis-platonov/deskwarden/releases?per_page=30").with_body(list.to_string()).expect_at_least(0).create();
        server.mock("GET", "/file").with_body(std::str::from_utf8(BYTES).unwrap()).expect_at_least(0).create();
        server
    }

    pub(crate) fn newer(file: &str) -> Vec<serde_json::Value> {
        vec![release("v9.1.0", &format!("deskwarden-9.1.0{}", file_end()), file)]
    }

    pub(crate) fn found() -> Release {
        Release { version: "9.1.0".into(), url: "https://example.com/x".into(), digest: parse_asset_digest(DIGEST).unwrap() }
    }

    type Installs = Arc<Mutex<Vec<(Vec<u8>, String)>>>;

    /// Updates from `server`, noting what was installed.
    pub(crate) fn source(server: &MockServer, folder: &Path) -> (Source, Installs) {
        let installs = Installs::default();
        let noted = installs.clone();
        let install: Install = Arc::new(move |path, version| {
            noted.lock().unwrap().push((std::fs::read(path).unwrap(), version.to_string()));
            Ok(())
        });
        let folder = folder.join("updates");
        (Source { api: server.url(), current: "1.1.5-dev".into(), folder, install, wake: Arc::new(|| ()) }, installs)
    }

    /// Until the work under way has ended. True when it says to quit.
    fn wait(updates: &mut Updates) -> bool {
        let until = Instant::now() + Duration::from_secs(20);
        while updates.heard.is_some() {
            assert!(Instant::now() < until, "stuck at {:?}", updates.stage);
            if updates.follow() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn versions_are_in_order_and_a_dev_build_comes_before_its_release() {
        let read = |words| Version::read(words).unwrap();
        assert!(read("1.1.5-dev") < read("1.1.5") && read("1.1.4") < read("1.1.5-dev"));
        assert!(read("1.9.0") < read("1.10.0") && read("1.99.99") < read("2.0.0"));
        for bad in ["", "1.2", "1.2.3.4", "1.2.x", "v1.2.3"] {
            assert!(Version::read(bad).is_none(), "{bad}");
        }
        assert!(Version::read(crate::settings_view::app_version()).is_some());
    }

    #[test]
    fn an_update_is_found_fetched_and_installed_one_press_at_a_time() {
        let scratch = ScratchDir::new("mac-update");
        let server = github(newer);
        let (source, installs) = source(&server, scratch.path());
        let mut updates = Updates::from(source);
        let now = SystemTime::now();
        updates.go_on(now);
        assert_eq!(updates.stage, Stage::Checking);
        wait(&mut updates);
        assert!(matches!(&updates.stage, Stage::Available(r) if r.version == "9.1.0"), "{:?}", updates.stage);
        assert!(updates.news().is_none(), "an answer to a press is not news");
        updates.go_on(now);
        wait(&mut updates);
        assert!(matches!(updates.stage, Stage::Ready(_)), "{:?}", updates.stage);
        assert!(installs.lock().unwrap().is_empty(), "it was installed unasked");
        updates.go_on(now);
        assert!(wait(&mut updates), "it does not make way for the new copy");
        assert_eq!(*installs.lock().unwrap(), [(BYTES.to_vec(), "9.1.0".to_string())]);
    }

    #[test]
    fn a_file_that_is_not_the_published_one_is_deleted_and_never_installed() {
        let scratch = ScratchDir::new("mac-update-wrong");
        let server = github(|file| {
            let mut all = newer(file);
            all[0]["assets"][0]["digest"] = format!("sha256:{}", "11".repeat(32)).into();
            all
        });
        let (from, installs) = source(&server, scratch.path());
        let mut updates = Updates::from(from.clone());
        updates.go_on(SystemTime::now());
        wait(&mut updates);
        updates.go_on(SystemTime::now());
        wait(&mut updates);
        let Stage::Failed { release: Some(release), .. } = &updates.stage else { panic!("{:?}", updates.stage) };
        assert!(!file_of(&from, release).exists());

        // Changed between the download and the press.
        let server = github(newer);
        let (from, late) = source(&server, scratch.path());
        let mut updates = Updates::from(from.clone());
        for _ in 0..2 {
            updates.go_on(SystemTime::now());
            wait(&mut updates);
        }
        let Stage::Ready(release) = updates.stage.clone() else { panic!("{:?}", updates.stage) };
        std::fs::write(file_of(&from, &release), b"something else").unwrap();
        updates.go_on(SystemTime::now());
        assert!(!wait(&mut updates));
        assert!(matches!(updates.stage, Stage::Failed { .. }));
        assert!(installs.lock().unwrap().is_empty() && late.lock().unwrap().is_empty());
    }

    #[test]
    fn only_a_newer_finished_release_for_this_copy_is_offered() {
        let scratch = ScratchDir::new("mac-update-which");
        let named = format!("deskwarden{}", file_end());
        let mac = named.as_str();
        let look = |releases: Vec<serde_json::Value>| {
            let server = github(|_| releases);
            newest(&source(&server, scratch.path()).0)
        };
        let with = |tag, key: &str, value: serde_json::Value| {
            let mut release = release(tag, mac, "https://example.com/x");
            release[key] = value;
            release
        };
        let found = look(vec![
            release("v9.3.0", "deskwarden-9.3.0-installer.exe", "https://example.com/windows"),
            with("v9.9.0", "draft", true.into()),
            with("v9.8.0", "prerelease", true.into()),
            release("v9.7.0-beta", mac, "https://example.com/x"),
            release("nightly", mac, "https://example.com/x"),
            release("v9.1.0", mac, "https://example.com/1"),
            release("v9.2.0", mac, "https://example.com/2"),
        ]);
        let found = found.unwrap().expect("nothing was offered");
        assert_eq!((found.version.as_str(), found.url.as_str()), ("9.2.0", "https://example.com/2"));
        assert_eq!(look(vec![release("v1.1.4", mac, "https://example.com/x")]), Ok(None));
        let mut bare = release("v9.1.0", mac, "https://example.com/x");
        bare["assets"][0]["digest"] = serde_json::Value::Null;
        assert_eq!(look(vec![bare]).unwrap_err(), t("mac.update_unchecked"));
    }

    #[test]
    fn the_daily_look_is_daily_quiet_when_it_fails_and_news_when_it_does_not() {
        let scratch = ScratchDir::new("mac-update-daily");
        let server = github(newer);
        let mut updates = Updates::from(source(&server, scratch.path()).0);
        let now = SystemTime::now();
        updates.look_if_due(now);
        wait(&mut updates);
        assert_eq!(updates.news().as_deref(), Some("9.1.0"));
        assert!(updates.news().is_none(), "it is said twice");

        let broken = deskwarden_core::test_http::server();
        let mut updates = Updates::from(source(&broken, scratch.path()).0);
        updates.look_if_due(now);
        wait(&mut updates);
        assert_eq!(updates.stage, Stage::Idle);
        updates.look_if_due(now + Duration::from_secs(60 * 60));
        assert_eq!(updates.stage, Stage::Idle, "it looked twice in a day");
        updates.look_if_due(now + LOOKS_EVERY);
        assert_eq!(updates.stage, Stage::Checking);
        wait(&mut updates);
        updates.go_on(now);
        wait(&mut updates);
        assert!(matches!(updates.stage, Stage::Failed { release: None, .. }), "a press that failed says nothing");
    }
}
