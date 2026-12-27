//! The shield in a Linux desktop's tray, and its menu.
//!
//! Desktops that have a tray keep one watcher on the session bus. This app
//! puts itself on the bus and tells the watcher, which reads the icon and the
//! menu from here and calls back when a row is clicked. GNOME has none unless
//! an extension brings it, which Ubuntu's does.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{ObjectPath, OwnedValue, Structure, Value};
use zbus::MatchRule;

use crate::desktop::{AnyApp, Call, Tell};
use crate::linux::{Said, APP_ID};
use crate::words::t;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const MENU: &str = "com.canonical.dbusmenu";

/// The menu's rows, top to bottom. `None` is a line between two groups. A
/// row's number on the bus is its place here, from 1.
const ROWS: [Option<Call>; 7] =
    [Some(Call::Open), Some(Call::Fill), None, Some(Call::Lock), Some(Call::Sync), None, Some(Call::Quit)];

fn words(call: &Call) -> &'static str {
    match call {
        Call::Open => AnyApp::Open.label(),
        Call::Fill => AnyApp::Fill.label(),
        Call::Lock => t("tray.lock"),
        Call::Sync => t("tray.sync"),
        Call::Quit => t("tray.quit"),
        Call::Away(_) | Call::Back(_) => "",
    }
}

/// What the menu says now. Words are looked up where the language is known,
/// which on the bus's own thread it need not be.
type Said7 = [(String, bool); ROWS.len()];

fn said(unlocked: bool) -> Said7 {
    ROWS.map(|row| match row {
        // An underscore marks the letter that chooses a row.
        Some(call) => (words(&call).replace('_', "__"), match call {
            Call::Lock | Call::Sync => unlocked,
            Call::Fill => crate::reaches_other_apps(),
            _ => true,
        }),
        None => (String::new(), true),
    })
}

type Properties = HashMap<String, OwnedValue>;
/// A row as the bus wants it: its number, what is true of it, and the rows
/// under it.
type Row = (i32, Properties, Vec<OwnedValue>);

fn owned<'a>(value: impl Into<Value<'a>>) -> Option<OwnedValue> {
    OwnedValue::try_from(value.into()).ok()
}

struct Item {
    tell: Tell,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        APP_ID
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "Deskwarden"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }
    /// None by name: the pictures below are there wherever the app runs from.
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        const DRAWN: [&[u8]; 2] =
            [include_bytes!("../../assets/linux/deskwarden-48.png"), include_bytes!("../../assets/linux/deskwarden-128.png")];
        DRAWN.iter().filter_map(|file| pixels(file)).collect()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    fn activate(&self, _x: i32, _y: i32) {
        (self.tell)(Call::Open);
    }
    fn secondary_activate(&self, _x: i32, _y: i32) {
        (self.tell)(Call::Open);
    }
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _by: i32, _way: &str) {}
}

/// A picture as the tray wants it: its size, then alpha, red, green and blue
/// of every pixel.
fn pixels(file: &[u8]) -> Option<(i32, i32, Vec<u8>)> {
    let picture = image::load_from_memory(file).ok()?.into_rgba8();
    let (wide, tall) = (picture.width() as i32, picture.height() as i32);
    Some((wide, tall, picture.pixels().flat_map(|image::Rgba([r, g, b, a])| [*a, *r, *g, *b]).collect()))
}

struct Menu {
    tell: Tell,
    now: Arc<Mutex<Said7>>,
    changes: Arc<AtomicU32>,
}

impl Menu {
    fn row(&self, id: i32) -> Option<Properties> {
        if id == 0 {
            // What all of them are in.
            return Some(owned("submenu").map(|value| ("children-display".to_string(), value)).into_iter().collect());
        }
        let at = usize::try_from(id).ok()?.checked_sub(1)?;
        let row = ROWS.get(at)?;
        let (words, enabled) = self.now.lock().unwrap_or_else(|broken| broken.into_inner())[at].clone();
        let all = match row {
            None => vec![("type", owned("separator"))],
            Some(_) => vec![("label", owned(words)), ("enabled", owned(enabled))],
        };
        Some(all.into_iter().filter_map(|(name, value)| Some((name.to_string(), value?))).collect())
    }

    fn clicked(&self, id: i32, what: &str) {
        if what != "clicked" {
            return;
        }
        let at = usize::try_from(id).ok().and_then(|id| id.checked_sub(1));
        if let Some(Some(call)) = at.and_then(|at| ROWS.get(at)) {
            (self.tell)(call.clone());
        }
    }

    fn whole(&self) -> Row {
        let rows = (1..=ROWS.len() as i32).filter_map(|id| {
            let nothing: Vec<Value<'_>> = Vec::new();
            owned(Structure::from((id, self.row(id)?, nothing)))
        });
        (0, self.row(0).unwrap_or_default(), rows.collect())
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Row) {
        let row = match parent {
            0 => self.whole(),
            id => (id, self.row(id).unwrap_or_default(), Vec::new()),
        };
        (self.changes.load(Ordering::SeqCst), row)
    }
    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let ids = if ids.is_empty() { (0..=ROWS.len() as i32).collect() } else { ids };
        ids.into_iter().filter_map(|id| Some((id, self.row(id)?))).collect()
    }
    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedValue> {
        let found = self.row(id).and_then(|mut row| row.remove(name));
        found.ok_or_else(|| zbus::fdo::Error::InvalidArgs(name.into()))
    }
    fn event(&self, id: i32, what: &str, _data: Value<'_>, _at: u32) {
        self.clicked(id, what);
    }
    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (id, what, _, _) in events {
            self.clicked(id, &what);
        }
        Vec::new()
    }
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }
}

/// This app's place in the tray.
pub struct Tray {
    bus: Connection,
    there: Arc<AtomicBool>,
    now: Arc<Mutex<Said7>>,
    changes: Arc<AtomicU32>,
}

impl Tray {
    /// Waits up to `patience` for the desktop to have a tray: at login this
    /// app may be there first.
    pub fn new(tell: Tell, patience: Duration) -> Result<Self, Said> {
        let (there, changes) = (Arc::<AtomicBool>::default(), Arc::new(AtomicU32::new(1)));
        let now = Arc::new(Mutex::new(said(false)));
        let menu = Menu { tell: tell.clone(), now: now.clone(), changes: changes.clone() };
        let bus = zbus::blocking::connection::Builder::session()?
            .serve_at(ITEM_PATH, Item { tell })?
            .serve_at(MENU_PATH, menu)?
            .build()?;
        // Heard before the first try, so a watcher that comes up in between
        // is not missed.
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .arg(0, WATCHER)?
            .build();
        let comes_and_goes = MessageIterator::for_match_rule(rule, &bus, None)?;
        let until = Instant::now() + patience;
        while !join(&bus, &there) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
        }
        let (ours, still) = (bus.clone(), there.clone());
        std::thread::spawn(move || {
            for _ in comes_and_goes {
                join(&ours, &still);
            }
        });
        Ok(Self { bus, there, now, changes })
    }

    /// Whether the desktop shows it.
    pub fn is_there(&self) -> bool {
        self.there.load(Ordering::SeqCst)
    }

    pub fn say(&self, unlocked: bool) {
        *self.now.lock().unwrap_or_else(|broken| broken.into_inner()) = said(unlocked);
        let change = self.changes.fetch_add(1, Ordering::SeqCst) + 1;
        if let Err(e) = self.bus.emit_signal(None::<&str>, MENU_PATH, MENU, "LayoutUpdated", &(change, 0i32)) {
            log::warn!("the tray was not told of the new menu: {e}");
        }
    }
}

/// Has the desktop show the icon, where it has a tray.
fn join(bus: &Connection, there: &AtomicBool) -> bool {
    let me = bus.unique_name().map(|name| name.to_string()).unwrap_or_default();
    let joined = bus.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &me).is_ok();
    // A watcher may be there with nothing to show icons in.
    let shown = bus
        .call_method(Some(WATCHER), WATCHER_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(WATCHER, "IsStatusNotifierHostRegistered"))
        .ok()
        .and_then(|answer| answer.body().deserialize::<OwnedValue>().ok())
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(true);
    there.store(joined && shown, Ordering::SeqCst);
    joined && shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_calls_what_the_row_says() {
        let (calls, heard) = std::sync::mpsc::channel();
        let calls = Mutex::new(calls);
        let tell: Tell = Arc::new(move |call| calls.lock().unwrap().send(call).unwrap());
        let menu = Menu { tell, now: Arc::new(Mutex::new(said(false))), changes: Arc::default() };
        for id in 0..=8 {
            menu.clicked(id, "hovered");
            menu.clicked(id, "clicked");
        }
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), [Call::Open, Call::Fill, Call::Lock, Call::Sync, Call::Quit]);
        let label = |id: i32| menu.row(id).and_then(|mut row| row.remove("label")).and_then(|v| String::try_from(v).ok());
        assert_eq!(label(4).as_deref(), Some(t("tray.lock")));
        assert_eq!(label(3), None, "a line has no words");
        assert_eq!(menu.whole().2.len(), ROWS.len());
        let can = |id: i32| menu.row(id).and_then(|mut row| row.remove("enabled")).and_then(|v| bool::try_from(v).ok());
        assert_eq!([can(1), can(4)], [Some(true), Some(false)], "nothing to lock while it is locked");
        *menu.now.lock().unwrap() = said(true);
        assert_eq!(can(4), Some(true));
    }

    #[test]
    fn the_icon_is_the_shield_in_the_trays_order_of_colours() {
        let (wide, tall, all) = pixels(include_bytes!("../../assets/linux/deskwarden-48.png")).unwrap();
        assert_eq!((wide, tall, all.len()), (48, 48, 48 * 48 * 4));
        assert_eq!(all[0], 0, "its corner is see-through");
        assert!(all.chunks(4).any(|p| p[0] == 255 && p[3] > p[1]), "and blue is the last of the four");
    }
}
