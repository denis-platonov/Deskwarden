//! The vault's passkeys, through the built-in client: found, used, and kept.
//!
//! Every write is an edit like any other ([`RestBackend::write_through`]), so
//! it is laid over the server's own copy and loses nothing else of the item.
//! A login holds one passkey: Bitwarden's apps look at the first and at no
//! other, so a second would be lost to them, and one in the first's place
//! would lock its owner out.
//!
//! An item that asks for the master password again is for the caller to ask
//! about, as with any other use of it.

use serde_json::Value;

use super::{crypto_error, no_such_item, RestBackend};
use crate::passkey::{PasskeyAnswer, PasskeyTrouble, SavedPasskey};
use crate::rest::sync::{CipherKeys, DecryptedItem, VaultKeys};
use crate::vault_bridge::{may_edit, NewItem, VaultError, VaultItem};

const KEPT_IN: &str = "fido2Credentials";

/// A passkey and the login that holds it.
pub struct FoundPasskey {
    pub item_id: String,
    pub item_name: String,
    pub passkey: SavedPasskey,
}

#[derive(Debug)]
pub enum PasskeyFailure {
    Passkey(PasskeyTrouble),
    Vault(VaultError),
    /// The login has a passkey already.
    Taken,
    /// The item is not a login, or its passkey is no longer there.
    NotThere,
    /// Someone else's item, which this account may only look at.
    ViewOnly,
    /// The server took the item and left the passkey out of it.
    NotKept,
}

impl From<VaultError> for PasskeyFailure {
    fn from(why: VaultError) -> Self {
        Self::Vault(why)
    }
}

impl From<PasskeyTrouble> for PasskeyFailure {
    fn from(why: PasskeyTrouble) -> Self {
        Self::Passkey(why)
    }
}

impl RestBackend {
    /// The passkeys these items hold. One that cannot be read is left out:
    /// the others still work.
    ///
    /// # Errors
    ///
    /// When there are some and the vault's keys cannot be had.
    pub fn passkeys_in(&self, items: &[VaultItem]) -> Result<Vec<FoundPasskey>, VaultError> {
        let holders: Vec<&VaultItem> = items.iter().filter(|item| !stored(item).is_empty()).collect();
        if holders.is_empty() {
            return Ok(Vec::new());
        }
        let keys = match self.remembered_keys() {
            Some(keys) => keys,
            None => self.keys_only()?,
        };
        let found = |item: &VaultItem| {
            let (item_id, item_name) = (item.id.clone(), item.name.clone());
            opened(item, &keys).into_iter().map(move |(_, passkey)| FoundPasskey {
                item_id: item_id.clone(),
                item_name: item_name.clone(),
                passkey,
            })
        };
        Ok(holders.into_iter().flat_map(found).collect())
    }

    /// Signs in with it. One that counts its uses is read again first, and
    /// the new count is saved before there is an answer to give.
    ///
    /// # Errors
    ///
    /// [`PasskeyFailure`]; nothing may then be sent to the website.
    pub fn sign_in_with_passkey(
        &self,
        found: &mut FoundPasskey,
        client_data_hash: &[u8; 32],
        verified: bool,
    ) -> Result<PasskeyAnswer, PasskeyFailure> {
        if !found.passkey.counts() {
            return Ok(found.passkey.sign_in(client_data_hash, verified)?);
        }
        let (record, keys) = self.a_login(&found.item_id)?;
        let same = |(_, passkey): &(usize, SavedPasskey)| {
            passkey.id() == found.passkey.id() && passkey.rp_id == found.passkey.rp_id
        };
        let (at, mut passkey) =
            opened(&record.item, &keys).into_iter().find(same).ok_or(PasskeyFailure::NotThere)?;
        let answer = passkey.sign_in(client_data_hash, verified)?;
        if answer.save_first {
            let mut item = record.item.clone();
            let count = sealed(&passkey, &item, &keys)?["counter"].take();
            // Only the count: the rest stays as whoever made it wrote it.
            let kept = item.login.as_mut().and_then(|login| login.other.get_mut(KEPT_IN));
            let kept = kept.and_then(|all| all.get_mut(at)).and_then(Value::as_object_mut);
            kept.ok_or(PasskeyFailure::NotThere)?.insert("counter".to_string(), count);
            self.save(&record, item, &keys)?;
        }
        found.passkey = passkey;
        Ok(answer)
    }

    /// Keeps a new passkey in a login that has none, and answers with the
    /// server's copy of it. The website is told only after this.
    ///
    /// # Errors
    ///
    /// [`PasskeyFailure`]; the passkey is then not kept, and must not be used.
    pub fn keep_passkey(&self, item_id: &str, passkey: &SavedPasskey) -> Result<VaultItem, PasskeyFailure> {
        let (record, keys) = self.a_login(item_id)?;
        if !stored(&record.item).is_empty() {
            return Err(PasskeyFailure::Taken);
        }
        let mut item = record.item.clone();
        hold(&mut item, passkey, &keys)?;
        was_kept(self.save(&record, item, &keys)?, passkey, &keys)
    }

    /// Keeps a new passkey in a new login, made with it in one step.
    ///
    /// # Errors
    ///
    /// As [`Self::keep_passkey`].
    pub fn keep_passkey_in_new_login(
        &self,
        new_item: &NewItem,
        passkey: &SavedPasskey,
    ) -> Result<VaultItem, PasskeyFailure> {
        let keys = self.keys_only()?;
        let mut item = Self::composed(new_item)?;
        hold(&mut item, passkey, &keys)?;
        let fresh = DecryptedItem::newly_composed(item.clone());
        let made = self.write_through(&fresh, item, &keys, |client, state, cipher| {
            client.create_cipher(&mut state.session, cipher)
        })?;
        was_kept(made, passkey, &keys)
    }

    /// The server's copy of a login that may be written to.
    fn a_login(&self, id: &str) -> Result<(DecryptedItem, std::sync::Arc<VaultKeys>), PasskeyFailure> {
        let (record, keys) = self.one_record(id)?;
        if record.item.other.get("deletedDate").is_some_and(Value::is_string) {
            return Err(no_such_item(id).into());
        }
        if record.item.login.is_none() {
            return Err(PasskeyFailure::NotThere);
        }
        if !may_edit(&record.item) {
            return Err(PasskeyFailure::ViewOnly);
        }
        Ok((record, keys))
    }

    fn save(&self, record: &DecryptedItem, item: VaultItem, keys: &VaultKeys) -> Result<VaultItem, VaultError> {
        let id = item.id.clone();
        self.write_through(record, item, keys, move |client, state, cipher| {
            client.update_cipher(&mut state.session, &id, cipher)
        })
    }
}

/// As the server sent them, sealed.
fn stored(item: &VaultItem) -> &[Value] {
    let kept = item.login.as_ref().and_then(|login| login.other.get(KEPT_IN));
    kept.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Those that open, each with its place among the stored ones.
fn opened(item: &VaultItem, keys: &VaultKeys) -> Vec<(usize, SavedPasskey)> {
    let Ok(key) = CipherKeys::for_cipher(keys, &item.other) else { return Vec::new() };
    let open = |(at, one): (usize, &Value)| match SavedPasskey::open(one, key.key()) {
        Ok(passkey) => Some((at, passkey)),
        Err(why) => {
            log::warn!("a passkey of item {} could not be read: {why:?}", item.id);
            None
        }
    };
    stored(item).iter().enumerate().filter_map(open).collect()
}

fn sealed(passkey: &SavedPasskey, item: &VaultItem, keys: &VaultKeys) -> Result<Value, PasskeyFailure> {
    let key = CipherKeys::for_cipher(keys, &item.other).map_err(crypto_error)?;
    Ok(passkey.seal(key.key())?)
}

fn hold(item: &mut VaultItem, passkey: &SavedPasskey, keys: &VaultKeys) -> Result<(), PasskeyFailure> {
    let one = sealed(passkey, item, keys)?;
    let login = item.login.as_mut().ok_or(PasskeyFailure::NotThere)?;
    login.other.insert(KEPT_IN.to_string(), Value::Array(vec![one]));
    // As Bitwarden's apps do.
    if login.username.as_deref().unwrap_or_default().is_empty() {
        login.username.clone_from(&passkey.user_name);
    }
    Ok(())
}

/// A server that does not know passkeys may take the item and drop them.
fn was_kept(written: VaultItem, passkey: &SavedPasskey, keys: &VaultKeys) -> Result<VaultItem, PasskeyFailure> {
    if opened(&written, keys).iter().any(|(_, kept)| kept.id() == passkey.id()) {
        Ok(written)
    } else {
        Err(PasskeyFailure::NotKept)
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{cipher, enc, user_key};
    use super::super::tests::logged_in;
    use super::*;
    use crate::passkey::PasskeyRequest;
    use crate::test_http::{Matcher, MockServer};
    use crate::vault_backend::VaultBackend;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn made(user_name: Option<&str>) -> SavedPasskey {
        let asked = PasskeyRequest {
            rp_id: "example.com",
            rp_name: Some("Example"),
            user_handle: &[7],
            user_name,
            user_display_name: None,
            discoverable: true,
        };
        SavedPasskey::make(&asked, "2026-12-22T09:00:00.000Z").expect("a passkey")
    }

    /// As a server keeps one that has been used `count` times.
    fn used(passkey: &SavedPasskey, count: &str) -> Value {
        let mut one = passkey.seal(&user_key()).expect("seals");
        one["counter"] = json!(enc(count));
        one["aFieldOfTheirs"] = json!("keep me too");
        one
    }

    fn login(kept: &[Value]) -> Value {
        json!({ "username": null, "password": enc("p4ssw0rd"), "totp": null, "uris": [], "fido2Credentials": kept })
    }

    /// The server holds `live-1` with `extra`, and `writes` sees each body.
    /// `answers` makes the reply of it.
    fn holds(server: &mut MockServer, extra: &Value, answers: fn(Value) -> Value) -> Arc<Mutex<Vec<Value>>> {
        server.mock("GET", "/api/ciphers/live-1").with_body(cipher("live-1", "Example", extra).to_string()).expect_at_least(0).create();
        let writes = Arc::new(Mutex::new(Vec::new()));
        for (method, path) in [("PUT", "/api/ciphers/live-1"), ("POST", "/api/ciphers")] {
            let seen = writes.clone();
            server
                .mock(method, Matcher::Exact(path.to_string()))
                .with_body_from_request(move |request| {
                    let mut body: Value = serde_json::from_slice(request.body()).expect("JSON");
                    seen.lock().unwrap().push(body.clone());
                    body["id"] = json!("live-1");
                    answers(body).to_string().into_bytes()
                })
                .expect_at_least(0)
                .create();
        }
        writes
    }

    fn whole(body: Value) -> Value {
        body
    }

    #[test]
    fn a_passkey_that_does_not_count_signs_in_and_writes_nothing() {
        let (mut server, backend) = logged_in();
        let passkey = made(None);
        let broken = json!({ "credentialId": "not sealed" });
        let extra = json!({ "login": login(&[broken, passkey.seal(&user_key()).unwrap()]) });
        let writes = holds(&mut server, &extra, whole);
        let item = backend.get_item("live-1").expect("the item");
        let mut found = backend.passkeys_in(&[item]).expect("found");
        // The one that cannot be read does not take the other with it.
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].item_id.as_str(), found[0].item_name.as_str()), ("live-1", "Example"));
        let answer = backend.sign_in_with_passkey(&mut found[0], &[1; 32], true).expect("signs in");
        assert_eq!(answer.credential_id, passkey.id());
        assert!(writes.lock().unwrap().is_empty());
    }

    #[test]
    fn a_count_is_saved_before_the_answer_and_nothing_else_of_the_item_changes() {
        let (mut server, backend) = logged_in();
        let passkey = made(None);
        let seen_before = json!({ "login": login(&[used(&passkey, "4")]) });
        holds(&mut server, &seen_before, whole);
        let old = backend.get_item("live-1").expect("the item");
        // Used on another device since.
        let one = used(&passkey, "8");
        let writes = holds(&mut server, &json!({ "login": login(std::slice::from_ref(&one)) }), whole);
        let mut found = backend.passkeys_in(&[old]).expect("found");
        let answer = backend.sign_in_with_passkey(&mut found[0], &[1; 32], true).expect("signs in");
        assert_eq!(answer.authenticator_data[33..], [0, 0, 0, 9]);
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0]["aKeyNoClientModels"], "keep me");
        let mut kept = writes[0]["login"][KEPT_IN][0].clone();
        assert_eq!(writes[0]["login"][KEPT_IN].as_array().map(Vec::len), Some(1));
        assert!(SavedPasskey::open(&kept, &user_key()).unwrap().sign_in(&[1; 32], true).unwrap().authenticator_data[33..] == [0, 0, 0, 10]);
        kept["counter"] = one["counter"].clone();
        assert_eq!(kept, one);
    }

    #[test]
    fn a_count_that_could_not_be_saved_gives_no_answer() {
        let (mut server, backend) = logged_in();
        let kept = json!({ "login": login(&[used(&made(None), "4")]) });
        holds(&mut server, &kept, whole);
        server.mock("PUT", "/api/ciphers/live-1").with_status(503).create();
        let item = backend.get_item("live-1").expect("the item");
        let mut found = backend.passkeys_in(&[item]).expect("found");
        let went = backend.sign_in_with_passkey(&mut found[0], &[1; 32], true);
        assert!(matches!(went, Err(PasskeyFailure::Vault(VaultError::Unreachable(_)))), "{went:?}");
        // And one that has been taken out of the item meanwhile gives none.
        holds(&mut server, &json!({ "login": login(&[]) }), whole);
        let went = backend.sign_in_with_passkey(&mut found[0], &[1; 32], true);
        assert!(matches!(went, Err(PasskeyFailure::NotThere)), "{went:?}");
    }

    #[test]
    fn a_new_passkey_is_kept_in_a_login_that_has_none_or_in_a_new_one() {
        let (mut server, backend) = logged_in();
        let writes = holds(&mut server, &json!({ "login": login(&[]) }), whole);
        let passkey = made(Some("ann@example.com"));
        let kept = backend.keep_passkey("live-1", &passkey).expect("kept");
        assert_eq!(kept.login.as_ref().and_then(|l| l.username.as_deref()), Some("ann@example.com"));
        assert_eq!(kept.login.as_ref().and_then(|l| l.password.as_ref()).map(|p| p.as_str()), Some("p4ssw0rd"));
        assert_eq!(writes.lock().unwrap()[0]["aKeyNoClientModels"], "keep me");
        let new = NewItem::login("Example", "bob", "", None);
        let kept = backend.keep_passkey_in_new_login(&new, &passkey).expect("kept");
        assert_eq!(backend.passkeys_in(&[kept]).expect("found")[0].passkey.id(), passkey.id());
        assert_eq!(writes.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_passkey_is_kept_only_where_it_can_be_and_only_if_the_server_keeps_it() {
        let passkey = made(None);
        let edit = |extra: Value| {
            let (mut server, backend) = logged_in();
            let writes = holds(&mut server, &extra, whole);
            let went = backend.keep_passkey("live-1", &passkey).expect_err("refused");
            assert!(writes.lock().unwrap().is_empty());
            went
        };
        let taken = edit(json!({ "login": login(&[used(&made(None), "0")]) }));
        assert!(matches!(taken, PasskeyFailure::Taken), "{taken:?}");
        let view_only = edit(json!({ "edit": false }));
        assert!(matches!(view_only, PasskeyFailure::ViewOnly), "{view_only:?}");
        let note = edit(json!({ "type": 2, "login": null }));
        assert!(matches!(note, PasskeyFailure::NotThere), "{note:?}");
        let trashed = edit(json!({ "deletedDate": "2022-01-01T00:00:00.000000Z" }));
        assert!(matches!(trashed, PasskeyFailure::Vault(_)), "{trashed:?}");

        let (mut server, backend) = logged_in();
        holds(&mut server, &json!({ "login": login(&[]) }), |mut body| {
            body["login"].as_object_mut().unwrap().remove(KEPT_IN);
            body
        });
        let dropped = backend.keep_passkey("live-1", &passkey).expect_err("refused");
        assert!(matches!(dropped, PasskeyFailure::NotKept), "{dropped:?}");
    }
}
