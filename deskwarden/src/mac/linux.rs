//! What Linux does where the rest of this crate asks macOS.
//!
//! Files, web pages and pictures of the screen are asked for through the
//! desktop's portals, which every desktop answers in its own way and which are
//! the only way out of a Flatpak. Sleep and the screen's lock are heard on
//! D-Bus.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use deskwarden_core::i18n::Fonts;
use deskwarden_core::lock_reason::AwayEvent;
use deskwarden_ui::theme::SystemFaces;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, OwnedValue, Value};
use deskwarden_core::security_key::CALLBACK;
use zbus::MatchRule;
use zeroize::Zeroizing;

use crate::clip::Board;
use crate::desktop::{AnyApp, AtLogin, Call, Chords, System, Tell};
use crate::dialogs::Pick;
use crate::key_page::Returned;
use crate::qr::{Codes, Miss};
use crate::tray::Tray;
use crate::wayland::{self, Wayland};
use crate::words::t;
use crate::x11::{self, Outside};

/// The app's name on D-Bus, in its `.desktop` file and on Flathub.
pub const APP_ID: &str = "io.github.denis_platonov.Deskwarden";

const APP_PATH: &str = "/io/github/denis_platonov/Deskwarden";

/// A picture somebody points the app at may be anything.
const LARGEST_PICTURE: u64 = 64 * 1024 * 1024;

pub(crate) type Said = Box<dyn std::error::Error + Send + Sync>;

/// Files this app writes are for this user alone, and what it holds in memory
/// is never written out if it stops.
pub fn keep_to_this_user() {
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both only read their arguments, and no other thread runs yet.
    unsafe {
        libc::umask(0o077);
        libc::setrlimit(libc::RLIMIT_CORE, &none);
    }
}

/// How the window reaches the screen: through X11 wherever that is there, also
/// on Wayland.
///
/// A Wayland desktop stops asking a window nobody sees for pictures, and the
/// app then stands still with it: minimised, it would not lock the vault until
/// it was looked at again.
pub fn through_x11() -> Option<eframe::EventLoopBuilderHook> {
    x11rb::connect(None).is_ok().then(|| {
        Box::new(|builder: &mut eframe::EventLoopBuilder<eframe::UserEvent>| {
            winit::platform::x11::EventLoopBuilderExtX11::with_x11(builder);
        }) as eframe::EventLoopBuilderHook
    })
}

// --- One copy at a time ------------------------------------------------------

/// Called to the front by a copy that was started after this one.
struct Activated(Arc<OnceLock<Tell>>);

#[zbus::interface(name = "org.freedesktop.Application")]
impl Activated {
    fn activate(&self, _platform_data: HashMap<String, OwnedValue>) {
        if let Some(tell) = self.0.get() {
            tell(Call::Open);
        }
    }

    /// Links the browser gave that copy.
    fn open(&self, uris: Vec<String>, _platform_data: HashMap<String, OwnedValue>) {
        if let Some(tell) = self.0.get() {
            uris.into_iter().filter(|uri| is_key_page(uri)).take(1).for_each(|uri| tell(Call::Back(Returned::to(uri))));
        }
    }
}

/// The one kind of link this app is there for, and no longer than one is.
fn is_key_page(uri: &str) -> bool {
    uri.starts_with(CALLBACK) && uri.len() <= 16 * 1024
}

/// This copy's place on the session bus.
pub struct OnlyCopy {
    bus: Option<Connection>,
    tell: Arc<OnceLock<Tell>>,
}

impl OnlyCopy {
    /// For a copy that may be open beside another.
    pub fn unasked() -> Self {
        Self { bus: None, tell: Arc::default() }
    }
}

/// `None` when the app is already open: that copy has been called instead.
/// Without a session bus there is no telling, and the app opens.
pub fn only_copy() -> Option<OnlyCopy> {
    let tell = Arc::new(OnceLock::new());
    let take = || -> zbus::Result<Option<Connection>> {
        let bus = zbus::blocking::connection::Builder::session()?
            .serve_at(APP_PATH, Activated(tell.clone()))?
            .build()?;
        let alone = zbus::fdo::RequestNameFlags::DoNotQueue;
        match bus.request_name_with_flags(APP_ID, alone.into()) {
            Ok(_) => Ok(Some(bus)),
            Err(zbus::Error::NameTaken) => {
                let nothing: HashMap<&str, Value<'_>> = HashMap::new();
                let application = Some("org.freedesktop.Application");
                match std::env::args().skip(1).find(|word| is_key_page(word)) {
                    Some(link) => bus.call_method(Some(APP_ID), APP_PATH, application, "Open", &(vec![link], nothing))?,
                    None => bus.call_method(Some(APP_ID), APP_PATH, application, "Activate", &(nothing,))?,
                };
                Ok(None)
            }
            Err(e) => Err(e),
        }
    };
    match take() {
        Ok(None) => None,
        Ok(bus) => Some(OnlyCopy { bus, tell }),
        Err(e) => {
            log::warn!("whether another copy is open could not be asked: {e}");
            Some(OnlyCopy { bus: None, tell })
        }
    }
}

// --- Sleep, and the screen's lock --------------------------------------------

/// Hears when the user leaves. Closing the window quits, unless the tray has
/// the app: not every desktop has one.
pub struct Linux {
    /// Held for as long as the app is open: letting go of it gives up its
    /// place as the only copy.
    _bus: Option<Connection>,
    /// `None` where this window does not go through X11.
    outside: Option<Outside>,
    wayland: Option<Arc<Wayland>>,
    tell: Tell,
    /// Only where the window can be brought back from it.
    tray: Option<Tray>,
}

impl Linux {
    pub fn new(tell: Tell, only: &OnlyCopy) -> Self {
        let _ = only.tell.set(tell.clone());
        let outside = Outside::new(tell.clone()).inspect_err(|e| log::warn!("the window cannot be hidden: {e}")).ok();
        // At login the desktop may still be putting its tray up.
        let patience = Duration::from_secs(if opened_by_login() { 10 } else { 0 });
        let tray = outside.as_ref().and_then(|_| {
            Tray::new(tell.clone(), patience).inspect_err(|e| log::warn!("the tray could not be asked: {e}")).ok()
        });
        let (slept, ours) = (tell.clone(), tell.clone());
        hear(move || hear_sleep(&slept));
        hear(move || hear_the_screen_lock(&tell));
        Self { _bus: only.bus.clone(), outside, wayland: wayland::this(), tell: ours, tray }
    }
}

fn hear(listen: impl FnOnce() -> zbus::Result<()> + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = listen() {
            log::warn!("leaving the computer will not be heard of: {e}");
        }
    });
}

fn hear_sleep(tell: &Tell) -> zbus::Result<()> {
    const LOGIND: &str = "org.freedesktop.login1";
    const MANAGER: &str = "org.freedesktop.login1.Manager";
    let bus = Connection::system()?;
    // Holds sleep back until the vault is locked; logind waits five seconds.
    let hold = || -> Option<OwnedFd> {
        let why = ("sleep", "Deskwarden", "Locks the vault", "delay");
        let said = bus.call_method(Some(LOGIND), "/org/freedesktop/login1", Some(MANAGER), "Inhibit", &why).ok()?;
        said.body().deserialize().ok()
    };
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(MANAGER)?
        .member("PrepareForSleep")?
        .build();
    let mut held = hold();
    for message in MessageIterator::for_match_rule(rule, &bus, None)? {
        if message?.body().deserialize::<bool>()? {
            tell(Call::Away(AwayEvent::Suspending));
            std::thread::sleep(Duration::from_millis(500));
            drop(held.take());
        } else {
            held = hold();
        }
    }
    Ok(())
}

/// GNOME, KDE and the rest each say it under a name of their own, with the
/// same signal.
fn hear_the_screen_lock(tell: &Tell) -> zbus::Result<()> {
    let bus = Connection::session()?;
    let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).member("ActiveChanged")?.build();
    for message in MessageIterator::for_match_rule(rule, &bus, None)? {
        let message = message?;
        let from = message.header().interface().map(|name| name.to_string()).unwrap_or_default();
        if from.ends_with(".ScreenSaver") && message.body().deserialize::<bool>().unwrap_or(false) {
            tell(Call::Away(AwayEvent::WorkstationLocked));
        }
    }
    Ok(())
}

impl System for Linux {
    fn hide(&self) {
        if let Some(outside) = &self.outside {
            outside.hide(self.stays());
        }
    }
    fn show(&self) {
        if let Some(outside) = &self.outside {
            outside.show();
        }
    }
    fn take_keys(&self) {}
    fn has_keys(&self) -> bool {
        // The window in front is the one typed into, floating or not.
        self.outside.as_ref().is_some_and(Outside::is_in_front)
    }
    fn is_in_front(&self) -> bool {
        self.outside.as_ref().is_none_or(Outside::is_in_front)
    }
    fn stays(&self) -> bool {
        self.outside.is_some() && self.tray.as_ref().is_some_and(Tray::is_there)
    }
    fn float(&self, _: bool) {}
    fn show_menu(&mut self, unlocked: bool, _: Option<deskwarden_core::chord::Chord>, _: Option<deskwarden_core::chord::Chord>) {
        if let Some(tray) = &self.tray {
            tray.say(unlocked);
        }
    }
    fn claim(&mut self, chords: Chords) -> [bool; AnyApp::COUNT] {
        if x11::here() {
            return self.outside.as_ref().map_or([true; AnyApp::COUNT], |outside| outside.claim(chords));
        }
        if let Some(wayland) = &self.wayland {
            wayland.claim(self.tell.clone(), chords);
        }
        [true; AnyApp::COUNT]
    }
    /// Offered with the tray alone: it is there that the app then waits.
    fn at_login(&self) -> Option<AtLogin> {
        let file = autostart().filter(|_| self.stays())?;
        if in_flatpak() {
            return Some(if file.exists() { AtLogin::On } else { AtLogin::Off });
        }
        Some(if starts(&std::fs::read_to_string(file).unwrap_or_default()) { AtLogin::On } else { AtLogin::Off })
    }
    fn open_at_login(&self, on: bool) -> Result<(), String> {
        let file = autostart().ok_or("there is no folder for it")?;
        if in_flatpak() {
            return ask_to_open_at_login(on, file);
        }
        let went = if on {
            let app = std::env::current_exe().map_err(|e| e.to_string())?;
            let entry = entry(app.to_str().ok_or("this app's path is not text")?);
            std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| std::fs::write(&file, entry))
        } else {
            std::fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        };
        went.map_err(|e| e.to_string())
    }
}

// --- Opening at login --------------------------------------------------------

const AT_LOGIN: &str = "--at-login";

/// Whether the desktop opened this copy because the user logged in.
pub fn opened_by_login() -> bool {
    std::env::args().skip(1).any(|word| word == AT_LOGIN)
}

/// How a release names the package this copy came in.
pub(crate) fn package() -> &'static str {
    match (in_flatpak(), std::env::consts::ARCH) {
        (true, "aarch64") => "-linux-aarch64.flatpak",
        (true, _) => "-linux-x86_64.flatpak",
        (false, "aarch64") => "-linux-arm64.deb",
        (false, _) => "-linux-amd64.deb",
    }
}

pub(crate) fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// A Flatpak cannot write the desktop's file, and asks for it instead. The
/// desktop does not say later whether it is there, so that is written down.
fn ask_to_open_at_login(on: bool, noted: PathBuf) -> Result<(), String> {
    const BACKGROUND: &str = "org.freedesktop.portal.Background";
    let ask = move || -> Result<(), Said> {
        let options = HashMap::from([
            ("reason", Value::from(t("mac.at_login_sub"))),
            ("autostart", Value::from(on)),
            ("commandline", Value::from(vec!["deskwarden", AT_LOGIN])),
        ]);
        let went = Portals::open()?.ask(BACKGROUND, "RequestBackground", options, |options| ("", options))?;
        let does = went.and_then(|mut went| went.remove("autostart")).and_then(|does| bool::try_from(does).ok()).unwrap_or_default();
        if does {
            std::fs::create_dir_all(noted.parent().unwrap_or(&noted))?;
            std::fs::write(&noted, "")?;
        } else if noted.exists() {
            std::fs::remove_file(&noted)?;
        }
        if does == on { Ok(()) } else { Err("the desktop said no".into()) }
    };
    let (tell, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(ask().map_err(|e| e.to_string())));
    // Desktops answer this at once. One that asks the user first is heard when
    // the window next comes forward.
    heard.recv_timeout(Duration::from_secs(3)).unwrap_or(Ok(()))
}

/// The file that has the desktop open this app at login. A Flatpak sees a
/// folder of its own instead of the desktop's, where the same file is a note.
fn autostart() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let settings = set("XDG_CONFIG_HOME").or_else(|| Some(set("HOME")?.join(".config")))?;
    Some(settings.join("autostart").join(format!("{APP_ID}.desktop")))
}

fn entry(app: &str) -> String {
    // Quoted, then written as a string: a backslash is escaped by both.
    let mut path = String::new();
    for letter in app.chars() {
        match letter {
            '\\' => path.push_str(r"\\\\"),
            '"' | '`' | '$' => path.extend(['\\', '\\', letter]),
            '%' => path.push_str("%%"),
            _ => path.push(letter),
        }
    }
    format!("[Desktop Entry]\nType=Application\nName=Deskwarden\nExec=\"{path}\" {AT_LOGIN}\nIcon={APP_ID}\nTerminal=false\n")
}

/// Whether a desktop would start this. Their own settings switch one off by
/// a line in it.
fn starts(entry: &str) -> bool {
    let off = |line: &str| matches!(line.replace(' ', "").as_str(), "Hidden=true" | "X-GNOME-Autostart-enabled=false");
    entry.lines().any(|line| line.starts_with("Exec=")) && !entry.lines().any(off)
}

// --- The portals -------------------------------------------------------------

pub(crate) const PORTAL: &str = "org.freedesktop.portal.Desktop";
pub(crate) const PORTAL_AT: &str = "/org/freedesktop/portal/desktop";

/// One conversation with them.
pub(crate) struct Portals {
    pub(crate) bus: Connection,
}

impl Portals {
    /// As this app, by name: a desktop keeps a permission for the app it was
    /// given to. The portals take the name only as the first thing they hear,
    /// and in a Flatpak know it already.
    pub(crate) fn open() -> Result<Self, Said> {
        let bus = Connection::session()?;
        let unnamed: HashMap<&str, Value<'_>> = HashMap::new();
        let registry = Some("org.freedesktop.host.portal.Registry");
        if let Err(e) = bus.call_method(Some(PORTAL), PORTAL_AT, registry, "Register", &(APP_ID, unnamed)) {
            log::info!("the portals took no name: {e}");
        }
        Ok(Self { bus })
    }

    /// One question, and what the desktop answers. `None` is Cancel. `body`
    /// puts the options where this question has them.
    pub(crate) fn ask<'v, B: serde::Serialize + zbus::zvariant::DynamicType>(
        &self,
        interface: &str,
        method: &str,
        mut options: HashMap<&'static str, Value<'v>>,
        body: impl FnOnce(HashMap<&'static str, Value<'v>>) -> B,
    ) -> Result<Option<HashMap<String, OwnedValue>>, Said> {
        const REQUEST: &str = "org.freedesktop.portal.Request";
        let token = Self::token();
        let me = self.bus.unique_name().ok_or("no name on the session bus")?.trim_start_matches(':').replace('.', "_");
        options.insert("handle_token", Value::from(token.clone()));
        // Listening first: the answer may come before the question's own reply.
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(REQUEST)?
            .member("Response")?
            .path(format!("{PORTAL_AT}/request/{me}/{token}"))?
            .build();
        let mut answers = MessageIterator::for_match_rule(rule, &self.bus, None)?;
        self.bus.call_method(Some(PORTAL), PORTAL_AT, Some(interface), method, &body(options))?;
        let answer = answers.next().ok_or("the desktop went away")??;
        let (ended, results): (u32, HashMap<String, OwnedValue>) = answer.body().deserialize()?;
        match ended {
            0 => Ok(Some(results)),
            1 => Ok(None),
            _ => Err("the desktop could not ask".into()),
        }
    }

    /// Something that lasts until it is closed, or this conversation ends.
    pub(crate) fn session(&self, interface: &str) -> Result<Option<OwnedObjectPath>, Said> {
        let options = HashMap::from([("session_handle_token", Value::from(Self::token()))]);
        let Some(mut went) = self.ask(interface, "CreateSession", options, |options| (options,))? else { return Ok(None) };
        let session = String::try_from(went.remove("session_handle").ok_or("no session")?)?;
        Ok(Some(OwnedObjectPath::try_from(session)?))
    }

    fn token() -> String {
        static ASKED: AtomicU32 = AtomicU32::new(0);
        format!("deskwarden{}", ASKED.fetch_add(1, Ordering::Relaxed))
    }
}

/// One question to the desktop, and the address it answers with, which is
/// empty where it names none. `None` is Cancel. `about` is a dialog's title,
/// or the page to open.
fn portal(interface: &str, method: &str, about: Option<&str>, options: HashMap<&'static str, Value<'_>>) -> Result<Option<String>, Said> {
    let portals = Portals::open()?;
    let went = match about {
        Some(about) => portals.ask(interface, method, options, |options| ("", about, options))?,
        None => portals.ask(interface, method, options, |options| ("", options))?,
    };
    let Some(mut results) = went else { return Ok(None) };
    let one = match results.remove("uris") {
        Some(all) => Vec::<String>::try_from(all)?.into_iter().next(),
        None => results.remove("uri").map(String::try_from).transpose()?,
    };
    Ok(Some(one.unwrap_or_default()))
}

fn file_at(address: &str) -> Result<PathBuf, Said> {
    url::Url::parse(address)?.to_file_path().map_err(|()| "not a file on this computer".into())
}

pub fn ask(pick: Pick, answer: Sender<Option<PathBuf>>, wake: Arc<dyn Fn() + Send + Sync>) {
    let work = move || {
        const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
        let asked = match &pick {
            Pick::Open => portal(CHOOSER, "OpenFile", Some("Deskwarden"), HashMap::new()),
            Pick::Save(name) => portal(CHOOSER, "SaveFile", Some("Deskwarden"), HashMap::from([("current_name", Value::from(*name))])),
        };
        let chosen = asked.and_then(|address| address.map(|address| file_at(&address)).transpose());
        let _ = answer.send(chosen.unwrap_or_else(|e| {
            log::warn!("the file dialog did not open: {e}");
            None
        }));
        wake();
    };
    std::thread::spawn(work);
}

/// Opens a web page in the browser, or a letter in the mail app, through the
/// desktop: this app starts no program of its own.
pub fn open(address: &str) {
    if !["https://", "http://", "mailto:"].iter().any(|kind| address.starts_with(kind)) {
        log::warn!("only web pages and letters are opened");
        return;
    }
    let address = address.to_string();
    std::thread::spawn(move || {
        if let Err(e) = portal("org.freedesktop.portal.OpenURI", "OpenURI", Some(&address), HashMap::new()) {
            log::warn!("the address did not open: {e}");
        }
    });
}

// --- QR codes ----------------------------------------------------------------

/// The desktop hands its picture of the screen over as a file, which holds the
/// code's secret and so does not outlive the reading.
pub fn screens() -> Codes {
    let taken = portal("org.freedesktop.portal.Screenshot", "Screenshot", None, HashMap::from([("interactive", Value::from(false))]));
    let file = match taken.and_then(|address| address.map(|address| file_at(&address)).transpose()) {
        Ok(Some(file)) => file,
        Ok(None) => return Err(Miss::Failed),
        Err(e) => {
            log::warn!("the screen could not be read: {e}");
            return Err(Miss::Failed);
        }
    };
    let codes = picture(&file);
    if let Err(e) = std::fs::remove_file(&file) {
        log::warn!("the picture of the screen could not be deleted: {e}");
    }
    codes
}

pub fn picture(path: &Path) -> Codes {
    let small = std::fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() <= LARGEST_PICTURE);
    let bytes = small.then(|| std::fs::read(path).ok()).flatten().map(Zeroizing::new).ok_or(Miss::NotAPicture)?;
    let picture = image::load_from_memory(&bytes).map_err(|_| Miss::NotAPicture)?.into_luma8();
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    Ok(codes_in(&Zeroizing::new(picture.into_raw()), [width, height]))
}

/// Every different code in a picture of brightnesses.
pub(crate) fn codes_in(pixels: &[u8], [width, height]: [usize; 2]) -> Vec<Zeroizing<String>> {
    let mut codes = Vec::new();
    // Twice the size reads a small code that its own size does not.
    for scale in [1, 2] {
        let at = |x: usize, y: usize| pixels[y / scale * width + x / scale];
        let mut looked = rqrr::PreparedImage::prepare_from_greyscale(width * scale, height * scale, at);
        for grid in looked.detect_grids() {
            let Ok((_, text)) = grid.decode() else { continue };
            let text = Zeroizing::new(text);
            if !codes.contains(&text) {
                codes.push(text);
            }
        }
        if !codes.is_empty() {
            break;
        }
    }
    codes
}

// --- The clipboard -----------------------------------------------------------

/// X11's and Wayland's. Neither counts its changes, so what was put there is
/// remembered and looked for.
pub struct Desk {
    board: Option<arboard::Clipboard>,
    ours: Option<Zeroizing<String>>,
    changes: i64,
}

impl Desk {
    pub fn new() -> Self {
        let board = arboard::Clipboard::new().inspect_err(|e| log::warn!("there is no clipboard: {e}")).ok();
        Self { board, ours: None, changes: 0 }
    }
}

impl Default for Desk {
    fn default() -> Self {
        Self::new()
    }
}

impl Board for Desk {
    fn put(&mut self, text: &str) -> bool {
        use arboard::SetExtLinux;
        let Some(board) = &mut self.board else { return false };
        // The mark KDE's clipboard history, and those after it, leave alone.
        if let Err(e) = board.set().exclude_from_history().text(text) {
            log::warn!("the clipboard did not take the text: {e}");
            return false;
        }
        self.changes += 1;
        self.ours = Some(Zeroizing::new(text.to_string()));
        true
    }

    fn clear(&mut self) {
        self.ours = None;
        if let Some(Err(e)) = self.board.as_mut().map(arboard::Clipboard::clear) {
            log::warn!("the clipboard was not cleared: {e}");
        }
    }

    fn stamp(&mut self) -> i64 {
        let Some(ours) = &self.ours else { return self.changes };
        let now = self.board.as_mut().and_then(|board| board.get_text().ok()).map(Zeroizing::new);
        if now.as_ref() != Some(ours) {
            self.ours = None;
            self.changes += 1;
        }
        self.changes
    }
}

// --- Language and fonts ------------------------------------------------------

/// The languages the user's session is set to, first choice first.
pub fn languages() -> Vec<String> {
    languages_in(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
}

fn languages_in(var: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let Some(locale) = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(&var) else { return Vec::new() };
    let tag = |locale: &str| locale.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
    // `C` is a computer's own, and switches the list off too.
    if matches!(tag(&locale).as_str(), "C" | "POSIX") {
        return Vec::new();
    }
    let list = var("LANGUAGE").unwrap_or_default();
    list.split(':').filter(|each| !each.is_empty()).chain([locale.as_str()]).map(tag).collect()
}

/// One face: a file, and which of the faces in it.
type Face = (&'static str, u32);

/// The installed fonts, looked through once.
fn installed() -> &'static fontdb::Database {
    static INSTALLED: OnceLock<fontdb::Database> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        let mut all = fontdb::Database::new();
        all.load_system_fonts();
        all
    })
}

/// The best installed face that draws all of `sample`: one of the `liked`
/// families if there is one, then any upright sans, nearest in `weight`.
fn face(sample: &str, liked: &[&str], weight: u16) -> Option<Face> {
    let mut faces: Vec<_> = installed().faces().collect();
    faces.sort_by_cached_key(|face| {
        let family = face.families.first().map(|(name, _)| name.as_str()).unwrap_or_default();
        let place = liked.iter().position(|each| face.families.iter().any(|(name, _)| name == each)).unwrap_or(liked.len());
        (
            place,
            face.style != fontdb::Style::Normal,
            face.monospaced,
            !family.contains("Sans"),
            face.stretch != fontdb::Stretch::Normal,
            face.weight.0.abs_diff(weight),
            family.to_string(),
        )
    });
    let draws = |face: &&fontdb::FaceInfo| {
        let look = |bytes: &[u8], index| {
            let font = ttf_parser::Face::parse(bytes, index).ok()?;
            Some(sample.chars().all(|each| font.glyph_index(each).is_some()))
        };
        installed().with_face_data(face.id, look).flatten().unwrap_or(false)
    };
    let found = faces.into_iter().find(draws)?;
    let (fontdb::Source::File(file) | fontdb::Source::SharedFile(file, _)) = &found.source else { return None };
    Some((&*file.to_str()?.to_string().leak(), found.index))
}

/// Letters of each script that not every font has, and the families that draw
/// it as its readers expect: Chinese and Japanese share letters, not shapes.
const GREEK: (&str, &[&str]) = ("\u{3a9}\u{3ce}", &["Noto Sans", "DejaVu Sans", "Liberation Sans"]);
const SIMPLIFIED: (&str, &[&str]) = ("\u{4eec}\u{8fd9}", &["Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC", "WenQuanYi Micro Hei"]);
const TRADITIONAL: (&str, &[&str]) = ("\u{5011}\u{9019}", &["Noto Sans CJK TC", "Noto Sans TC", "Source Han Sans TC", "WenQuanYi Micro Hei"]);
const JAPANESE: (&str, &[&str]) = ("\u{3042}\u{4fdd}", &["Noto Sans CJK JP", "Noto Sans JP", "Source Han Sans JP", "IPAexGothic", "VL PGothic"]);
const KOREAN: (&str, &[&str]) = ("\u{d55c}\u{ae00}", &["Noto Sans CJK KR", "Noto Sans KR", "Source Han Sans KR", "NanumGothic"]);

/// The desktop's faces for each script the design's own lack.
pub fn faces(need: Fonts) -> Option<SystemFaces> {
    let (sample, liked) = match need {
        Fonts::Bundled => return None,
        Fonts::Greek => GREEK,
        Fonts::ChineseSimplified => SIMPLIFIED,
        Fonts::ChineseTraditional => TRADITIONAL,
        Fonts::Japanese => JAPANESE,
        Fonts::Korean => KOREAN,
    };
    type ByWeight = [&'static [Face]; 3];
    static FOUND: Mutex<Option<HashMap<&str, ByWeight>>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|broken| broken.into_inner());
    let [regular, semibold, bold] = *found.get_or_insert_default().entry(sample).or_insert_with(|| {
        [400, 600, 700].map(|weight| &*face(sample, liked, weight).into_iter().collect::<Vec<_>>().leak())
    });
    Some(SystemFaces { regular, semibold, bold })
}

/// For names in scripts neither the design's faces nor the language's have.
pub fn fallbacks() -> Vec<Face> {
    const ARABIC: (&str, &[&str]) = ("\u{639}\u{644}", &["Noto Sans Arabic", "DejaVu Sans"]);
    const HEBREW: (&str, &[&str]) = ("\u{5e9}\u{5dc}", &["Noto Sans Hebrew", "DejaVu Sans"]);
    const THAI: (&str, &[&str]) = ("\u{e01}\u{e44}", &["Noto Sans Thai", "Loma"]);
    const HINDI: (&str, &[&str]) = ("\u{905}\u{939}", &["Noto Sans Devanagari", "Lohit Devanagari"]);
    static FOUND: OnceLock<Vec<Face>> = OnceLock::new();
    let find = || {
        let mut all: Vec<Face> = Vec::new();
        for (sample, liked) in [GREEK, JAPANESE, KOREAN, SIMPLIFIED, ARABIC, HEBREW, THAI, HINDI] {
            let Some(face) = face(sample, liked, 400) else { continue };
            // The faces of one collection draw the same letters.
            if !all.iter().any(|(file, _)| *file == face.0) {
                all.push(face);
            }
        }
        all
    };
    FOUND.get_or_init(find).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_is_told_to_open_the_app_at_login() {
        let plain = entry("/usr/bin/deskwarden");
        assert!(plain.contains("\nExec=\"/usr/bin/deskwarden\" --at-login\n") && starts(&plain));
        assert!(entry(r#"/a b/$x%\d"#).contains(r#"Exec="/a b/\\$x%%\\\\d""#), "{}", entry(r#"/a b/$x%\d"#));
        assert!(!starts("") && !starts(&format!("{plain}Hidden=true\n")));
        assert!(!starts(&format!("{plain}X-GNOME-Autostart-enabled=false\n")), "switched off in the desktop's settings");
    }

    #[test]
    fn the_sessions_languages_are_read_as_gettext_reads_them() {
        let with = |all: &[(&str, &str)]| {
            languages_in(|name| all.iter().find(|(each, _)| *each == name).map(|(_, value)| value.to_string()))
        };
        assert_eq!(with(&[("LANG", "pt_BR.UTF-8")]), ["pt-BR"]);
        assert_eq!(with(&[("LANG", "de_AT.UTF-8"), ("LANGUAGE", "de_AT:de:en")]), ["de-AT", "de", "en", "de-AT"]);
        assert_eq!(with(&[("LANG", "en_US.UTF-8"), ("LC_ALL", "uk_UA")]), ["uk-UA"]);
        assert!(with(&[("LANG", "C.UTF-8"), ("LANGUAGE", "de")]).is_empty());
        assert!(with(&[]).is_empty());
    }

    #[test]
    fn a_portals_address_is_a_file() {
        assert_eq!(file_at("file:///home/me/My%20codes/a.png").unwrap(), Path::new("/home/me/My codes/a.png"));
        assert!(file_at("https://example.com/a.png").is_err());
    }

    #[test]
    fn what_is_no_picture_is_said_to_be_none() {
        let file = std::env::temp_dir().join(format!("deskwarden-no-picture-{}", std::process::id()));
        std::fs::write(&file, "not a picture").unwrap();
        assert!(matches!(picture(&file), Err(Miss::NotAPicture)));
        std::fs::remove_file(&file).unwrap();
        assert!(matches!(picture(&file), Err(Miss::NotAPicture)));
        assert!(matches!(picture(&std::env::temp_dir()), Err(Miss::NotAPicture)));
    }
}
