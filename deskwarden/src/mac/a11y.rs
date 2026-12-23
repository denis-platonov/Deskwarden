//! Which website a browser is showing, from the desktop's accessibility
//! service.
//!
//! A browser answers only where the user has that service switched on, and
//! Chromium only when it was started to. This app does not switch it on: that
//! is a setting of the whole desktop. Without an answer the page is unknown,
//! and Fill goes by the window's title.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use zbus::blocking::connection::Builder;
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue};

use crate::fill::Seen;
use crate::linux::Said;
use deskwarden_core::page_address;

/// How long a browser may be looked at. The window waits for it.
const LOOKS_FOR: Duration = Duration::from_millis(600);
const SERVICE: &str = "org.a11y.Bus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";

/// The service's numbers for what an element is.
const FRAME: u32 = 23;
const ENTRY: u32 = 79;
const PAGE: u32 = 95;
/// And for how it is: the window typed into, and one that is on the screen.
const ACTIVE: u32 = 1;
const SHOWING: u32 = 25;

/// An element: the app it is in, and its place there.
type Element = (String, OwnedObjectPath);

struct Eyes(Connection);

impl Eyes {
    /// `None` where the service is off.
    fn open() -> Result<Option<Self>, Said> {
        let session = Builder::session()?.method_timeout(LOOKS_FOR).build()?;
        let on = session.call_method(Some(SERVICE), "/org/a11y/bus", Some(PROPERTIES), "Get", &("org.a11y.Status", "IsEnabled"))?;
        if !bool::try_from(on.body().deserialize::<OwnedValue>()?)? {
            return Ok(None);
        }
        let at = session.call_method(Some(SERVICE), "/org/a11y/bus", Some(SERVICE), "GetAddress", &())?;
        let at: String = at.body().deserialize()?;
        Ok(Some(Self(Builder::address(at.as_str())?.method_timeout(LOOKS_FOR / 2).build()?)))
    }

    fn ask<T>(&self, of: &Element, interface: &str, what: &str, with: &(impl serde::Serialize + DynamicType)) -> Option<T>
    where
        T: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let answer = self.0.call_method(Some(of.0.as_str()), of.1.as_str(), Some(interface), what, with).ok()?;
        answer.body().deserialize().ok()
    }

    fn children(&self, of: &Element) -> Vec<Element> {
        self.ask(of, ACCESSIBLE, "GetChildren", &()).unwrap_or_default()
    }

    fn role(&self, of: &Element) -> Option<u32> {
        self.ask(of, ACCESSIBLE, "GetRole", &())
    }

    fn is(&self, of: &Element, state: u32) -> bool {
        self.ask::<Vec<u32>>(of, ACCESSIBLE, "GetState", &()).and_then(|all| Some(all.first()? >> state & 1 == 1)).unwrap_or(false)
    }

    /// Firefox and Chromium each have a name of their own for it.
    fn address(&self, page: &Element) -> Option<String> {
        ["DocURL", "URI"].iter().find_map(|name| {
            self.ask::<String>(page, "org.a11y.atspi.Document", "GetAttributeValue", &(*name,)).filter(|address| !address.is_empty())
        })
    }

    fn words(&self, of: &Element) -> Option<String> {
        self.ask(of, "org.a11y.atspi.Text", "GetText", &(0i32, -1i32))
    }

    fn pid(&self, of: &Element) -> Option<u32> {
        let bus = ("org.freedesktop.DBus".to_string(), OwnedObjectPath::try_from("/org/freedesktop/DBus").ok()?);
        self.ask(&bus, "org.freedesktop.DBus", "GetConnectionUnixProcessID", &(of.0.as_str(),))
    }

    /// The one window of the app `pid` that is typed into.
    fn window(&self, pid: u32) -> Option<Element> {
        let all = ("org.a11y.atspi.Registry".to_string(), OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").ok()?);
        let apps = self.children(&all).into_iter().filter(|app| self.pid(app) == Some(pid));
        let mut windows =
            apps.flat_map(|app| self.children(&app)).filter(|window| self.role(window) == Some(FRAME) && self.is(window, ACTIVE));
        let first = windows.next()?;
        windows.next().is_none().then_some(first)
    }

    fn look(&self, pid: u32) -> Seen {
        let until = Instant::now() + LOOKS_FOR;
        let mut seen = Seen::default();
        let mut next: VecDeque<Element> = self.window(pid).into_iter().collect();
        while let Some(element) = next.pop_front() {
            if Instant::now() >= until {
                // A page not come to yet could be another one.
                return Seen::default();
            }
            // The other tabs' pages are there too, out of sight.
            if !self.is(&element, SHOWING) {
                continue;
            }
            match self.role(&element) {
                // Not looked into: what is inside is the page's to write.
                Some(PAGE) => seen.pages.extend(self.address(&element)),
                Some(ENTRY) => {
                    let words = self.words(&element).filter(|words| page_address::parse(words).is_some());
                    seen.bar = seen.bar.or(words);
                }
                _ => next.extend(self.children(&element)),
            }
        }
        seen
    }
}

/// Looks at the browser `pid`, whose window is in front.
pub(crate) fn seen(pid: u32) -> Seen {
    match Eyes::open() {
        Ok(Some(eyes)) => eyes.look(pid),
        Ok(None) => Seen::default(),
        Err(e) => {
            log::debug!("no browser can be asked for its page: {e}");
            Seen::default()
        }
    }
}
