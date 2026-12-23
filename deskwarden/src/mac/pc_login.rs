//! Unlocking with the login of this Linux computer: a fingerprint where one
//! is set up, or the password of the computer's user.
//!
//! The desktop asks, in a dialog of its own, through polkit. What a sign-in
//! leaves behind is sealed in one file, with a key that is kept in the
//! desktop's keyring. Without the file the key opens nothing, so deleting the
//! file is enough to be rid of both.
//!
//! **This is weaker than a Mac's Secure Enclave**: no chip holds the key back
//! until the question is answered. A program that already runs as this user
//! can ask the open keyring itself.

use std::collections::HashMap;
use std::io::{Error, Result};
use std::path::Path;
use std::sync::OnceLock;

use deskwarden_core::rest::crypto::{open_bytes, seal_bytes};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::MatchRule;
use zeroize::Zeroizing;

use crate::linux::{in_flatpak, APP_ID};
use crate::touch::{end_as, TouchEnd};

/// What polkit is asked to allow. The package installs its rule, which a
/// Flatpak cannot.
const ACTION: &str = "io.github.denis_platonov.Deskwarden.unlock";
const POLICIES: &str = "/usr/share/polkit-1/actions";

const POLKIT: &str = "org.freedesktop.PolicyKit1";
const KEYRING: &str = "org.freedesktop.secrets";
const KEYRING_AT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";

type Said = Box<dyn std::error::Error + Send + Sync>;

/// Whether it can be offered. Looked at once: it is asked on every frame.
pub fn ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        !in_flatpak()
            && Path::new(POLICIES).join(format!("{ACTION}.policy")).exists()
            && Connection::system().is_ok_and(|bus| answers(&bus, POLKIT))
            && Connection::session().is_ok_and(|bus| answers(&bus, KEYRING))
    })
}

/// Whether `name` runs on that bus, or would be started if asked something.
fn answers(bus: &Connection, name: &str) -> bool {
    let all = |method| {
        let said = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), method, &()).ok()?;
        said.body().deserialize::<Vec<String>>().ok()
    };
    ["ListNames", "ListActivatableNames"].into_iter().filter_map(all).any(|names| names.iter().any(|one| one == name))
}

pub fn wrap(secret: &[u8]) -> Result<Vec<u8>> {
    let mut key = Zeroizing::new([0u8; 64]);
    getrandom::getrandom(&mut *key).map_err(Error::other)?;
    let sealed = seal_bytes(&key, secret).map_err(Error::other)?;
    Keyring::open().and_then(|keyring| keyring.keep(&key)).map_err(|e| {
        log::warn!("the keyring kept nothing: {e}");
        Error::other("the keyring kept nothing")
    })?;
    Ok(sealed.into_bytes())
}

pub fn unwrap(sealed: &[u8]) -> Result<Vec<u8>> {
    let end = |end, words: &str| {
        end_as(end);
        Err(Error::other(words.to_owned()))
    };
    match asked() {
        Ok(true) => {}
        Ok(false) => return end(TouchEnd::Cancelled, "it was not allowed"),
        Err(e) => {
            log::warn!("the desktop did not ask: {e}");
            return end(TouchEnd::Failed, "the desktop did not ask");
        }
    }
    let opened = Keyring::open().and_then(|keyring| keyring.kept()).and_then(|key| Ok(open_bytes(&key, std::str::from_utf8(sealed)?)?));
    match opened {
        Ok(secret) => Ok(secret.to_vec()),
        Err(e) => {
            log::warn!("the keyring's key did not open it: {e}");
            end(TouchEnd::Failed, "the keyring's key did not open it")
        }
    }
}

/// Has the desktop ask who is there, and waits for the answer.
fn asked() -> std::result::Result<bool, Said> {
    const MAY_ASK: u32 = 1;
    let bus = Connection::system()?;
    let me = bus.unique_name().ok_or("no name on the system bus")?.to_string();
    let who = ("system-bus-name", HashMap::from([("name", Value::from(me))]));
    let details: HashMap<&str, &str> = HashMap::new();
    let at = "/org/freedesktop/PolicyKit1/Authority";
    let of = "org.freedesktop.PolicyKit1.Authority";
    let said = bus.call_method(Some(POLKIT), at, Some(of), "CheckAuthorization", &(who, ACTION, details, MAY_ASK, ""))?;
    let (allowed, nobody_to_ask, details): (bool, bool, HashMap<String, String>) = said.body().deserialize()?;
    if nobody_to_ask {
        return Err("no part of this desktop asks for a login".into());
    }
    log::debug!("polkit said {allowed} {details:?}");
    Ok(allowed)
}

/// The desktop's keyring, over the bus that only this user has.
struct Keyring {
    bus: Connection,
    session: OwnedObjectPath,
}

/// A secret as the keyring hands it over: the session, nothing, the bytes, and
/// what they are.
type Handed = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

fn known_by() -> HashMap<&'static str, &'static str> {
    HashMap::from([("application", APP_ID), ("use", "unlock")])
}

impl Keyring {
    fn open() -> std::result::Result<Self, Said> {
        let bus = Connection::session()?;
        let said = bus.call_method(Some(KEYRING), KEYRING_AT, Some(SERVICE), "OpenSession", &("plain", Value::from("")))?;
        let (_, session): (OwnedValue, OwnedObjectPath) = said.body().deserialize()?;
        Ok(Self { bus, session })
    }

    fn keep(&self, key: &[u8; 64]) -> std::result::Result<(), Said> {
        let said = self.bus.call_method(Some(KEYRING), KEYRING_AT, Some(SERVICE), "ReadAlias", &"default")?;
        let collection: OwnedObjectPath = said.body().deserialize()?;
        if collection.as_str() == "/" {
            return Err("there is no keyring yet".into());
        }
        self.unlock(&collection)?;
        let about = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from("Deskwarden")),
            ("org.freedesktop.Secret.Item.Attributes", Value::from(known_by())),
        ]);
        let bytes = Zeroizing::new(key.to_vec());
        let secret = (&self.session, Vec::<u8>::new(), &*bytes, "application/octet-stream");
        let said = self.bus.call_method(Some(KEYRING), &collection, Some(COLLECTION), "CreateItem", &(about, secret, true))?;
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = said.body().deserialize()?;
        self.answered(&prompt)
    }

    fn kept(&self) -> std::result::Result<Zeroizing<[u8; 64]>, Said> {
        let said = self.bus.call_method(Some(KEYRING), KEYRING_AT, Some(SERVICE), "SearchItems", &known_by())?;
        let (open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = said.body().deserialize()?;
        let item = open.first().or(locked.first()).ok_or("the keyring has no key of ours")?;
        if open.is_empty() {
            self.unlock(item)?;
        }
        let said = self.bus.call_method(Some(KEYRING), item, Some("org.freedesktop.Secret.Item"), "GetSecret", &self.session)?;
        let (_, _, bytes, _): Handed = said.body().deserialize()?;
        let bytes = Zeroizing::new(bytes);
        let mut key = Zeroizing::new([0u8; 64]);
        if bytes.len() != key.len() {
            return Err("the keyring's key is not one of ours".into());
        }
        key.copy_from_slice(&bytes);
        Ok(key)
    }

    fn unlock(&self, what: &ObjectPath<'_>) -> std::result::Result<(), Said> {
        let said = self.bus.call_method(Some(KEYRING), KEYRING_AT, Some(SERVICE), "Unlock", &vec![what])?;
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = said.body().deserialize()?;
        self.answered(&prompt)
    }

    /// Shows a question of the keyring's own, if it has one, and waits.
    fn answered(&self, prompt: &ObjectPath<'_>) -> std::result::Result<(), Said> {
        if prompt.as_str() == "/" {
            return Ok(());
        }
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(PROMPT)?
            .member("Completed")?
            .path(prompt.to_owned())?
            .build();
        let mut answers = MessageIterator::for_match_rule(rule, &self.bus, None)?;
        self.bus.call_method(Some(KEYRING), prompt, Some(PROMPT), "Prompt", &"")?;
        let answer = answers.next().ok_or("the keyring went away")??;
        let (dismissed, _): (bool, OwnedValue) = answer.body().deserialize()?;
        if dismissed { Err("the keyring stayed locked".into()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where nothing asks for a login, nothing is offered and nothing opens.
    #[test]
    fn without_the_packages_rule_it_is_not_offered() {
        if !Path::new(POLICIES).join(format!("{ACTION}.policy")).exists() {
            assert!(!ready());
        }
        let names = known_by();
        assert_eq!((names["application"], names["use"]), (APP_ID, "unlock"));
    }
}
