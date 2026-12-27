//! The files attached to an item: named, added, opened and deleted.
//!
//! Each has a key of its own, wrapped under the item's as its fields are. Only
//! a very old one has none, and is sealed under the owner's key itself.

use serde_json::Value;
use zeroize::Zeroizing;

use super::{crypto_error, rest_error, RestBackend};
use crate::rest::api::RestError;
use crate::rest::crypto::{
    decrypt, encrypt, generate_symmetric_key, open_file, seal_file, unwrap_key_under, wrap_key_under, CryptoError, EncString, SymmetricKey,
};
use crate::rest::sync::{CipherKeys, VaultKeys};
use crate::vault_bridge::{may_edit, VaultError, VaultItem};

/// The largest file handled: it is held whole while it is sealed.
pub const LARGEST: u64 = 100 * 1024 * 1024;

pub struct Attachment {
    pub id: String,
    /// Empty when it cannot be read.
    pub name: String,
    pub size: u64,
}

#[derive(Debug)]
pub enum AttachmentFailure {
    Vault(VaultError),
    /// In the server's own words.
    Refused(String),
    TooLarge,
    /// Someone else's item, which this account may only look at.
    ViewOnly,
}

impl From<VaultError> for AttachmentFailure {
    fn from(why: VaultError) -> Self {
        Self::Vault(why)
    }
}

impl From<CryptoError> for AttachmentFailure {
    fn from(why: CryptoError) -> Self {
        Self::Vault(crypto_error(why))
    }
}

impl From<RestError> for AttachmentFailure {
    fn from(why: RestError) -> Self {
        match why {
            RestError::Status(413) => Self::TooLarge,
            RestError::Rejected { description, .. } if !description.is_empty() => Self::Refused(description),
            other => Self::Vault(rest_error(other)),
        }
    }
}

impl RestBackend {
    /// The item's files, by name.
    ///
    /// # Errors
    ///
    /// When there are some and the vault's keys cannot be had.
    pub fn attachments_of(&self, item: &VaultItem) -> Result<Vec<Attachment>, VaultError> {
        let kept = item.other.get("attachments").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        if kept.is_empty() {
            return Ok(Vec::new());
        }
        let keys = self.at_hand()?;
        let key = CipherKeys::for_cipher(&keys, &item.other).map_err(crypto_error)?;
        Ok(kept.iter().filter_map(|one| named(one, key.key())).collect())
    }

    /// Attaches a file.
    ///
    /// # Errors
    ///
    /// [`AttachmentFailure`]; nothing is then left at the server.
    pub fn attach(&self, item: &VaultItem, name: &str, plain: &[u8]) -> Result<(), AttachmentFailure> {
        if !may_edit(item) {
            return Err(AttachmentFailure::ViewOnly);
        }
        if plain.len() as u64 > LARGEST {
            return Err(AttachmentFailure::TooLarge);
        }
        let keys = self.at_hand()?;
        let owner = CipherKeys::for_cipher(&keys, &item.other)?;
        let key = generate_symmetric_key()?;
        let sealed = seal_file(&key, plain)?;
        let (name, wrapped) = (encrypt(owner.key(), name.as_bytes())?, wrap_key_under(&key, owner.key())?);
        let offer = self.client.offer_attachment(&mut self.locked().session, &item.id, &name, &wrapped, sealed.len())?;
        let upload = self.client.attachment_upload(&self.locked().session, &item.id, &offer);
        let sent = upload.and_then(|upload| upload.send(&sealed));
        if let (Err(_), Some(id)) = (&sent, offer.get("attachmentId").and_then(Value::as_str)) {
            // It would be listed and never open.
            let _ = self.client.delete_attachment(&mut self.locked().session, &item.id, id);
        }
        Ok(sent?)
    }

    /// A file's contents.
    ///
    /// # Errors
    ///
    /// [`AttachmentFailure`]
    pub fn open_attachment(&self, item: &VaultItem, id: &str) -> Result<Zeroizing<Vec<u8>>, AttachmentFailure> {
        let keys = self.at_hand()?;
        let owner = CipherKeys::for_cipher(&keys, &item.other)?;
        let about = self.client.find_attachment(&mut self.locked().session, &item.id, id)?;
        let sealed = self.client.fetch_attachment(&about, LARGEST + 64)?;
        match about.get("key").and_then(Value::as_str) {
            Some(wrapped) => Ok(open_file(&unwrap_key_under(&wrapped.parse()?, owner.key())?, &sealed)?),
            None => {
                let whose = keys.owner_of(item.other.get("organizationId").and_then(Value::as_str));
                Ok(open_file(whose.unwrap_or(owner.key()), &sealed)?)
            }
        }
    }

    /// Deletes a file, for good.
    ///
    /// # Errors
    ///
    /// [`AttachmentFailure`]
    pub fn detach(&self, item: &VaultItem, id: &str) -> Result<(), AttachmentFailure> {
        if !may_edit(item) {
            return Err(AttachmentFailure::ViewOnly);
        }
        Ok(self.client.delete_attachment(&mut self.locked().session, &item.id, id)?)
    }

    fn at_hand(&self) -> Result<std::sync::Arc<VaultKeys>, VaultError> {
        self.remembered_keys().map_or_else(|| self.keys_only(), Ok)
    }
}

fn named(one: &Value, key: &SymmetricKey) -> Option<Attachment> {
    let name = one.get("fileName").and_then(Value::as_str).and_then(|sealed| sealed.parse::<EncString>().ok());
    let name = name.and_then(|sealed| decrypt(key, &sealed).ok());
    let size = one.get("size");
    Some(Attachment {
        id: one.get("id")?.as_str()?.to_string(),
        name: name.map(|n| String::from_utf8_lossy(&n).into_owned()).unwrap_or_default(),
        // Bitwarden writes it as text.
        size: size.and_then(|s| s.as_u64().or_else(|| s.as_str()?.parse().ok())).unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{cipher, enc, user_key};
    use super::super::tests::logged_in;
    use super::*;
    use crate::test_http::{Matcher, MockServer};
    use crate::vault_backend::VaultBackend;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    const WHAT: &[u8] = b"a passport, scanned";

    fn holding(server: &mut MockServer, backend: &RestBackend, attachments: &Value) -> VaultItem {
        let one = cipher("live-1", "Example", &json!({ "attachments": attachments }));
        server.mock("GET", "/api/ciphers/live-1").with_body(one.to_string()).expect_at_least(0).create();
        backend.get_item("live-1").expect("the item")
    }

    /// Keeps the body of each request, and answers with `status`.
    fn takes(server: &mut MockServer, method: &str, path: &str, status: usize, body: String) -> Arc<Mutex<Vec<Vec<u8>>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let keep = seen.clone();
        server
            .mock(method, Matcher::Exact(path.to_string()))
            .with_status(status)
            .with_body_from_request(move |request| {
                keep.lock().unwrap().push(request.body().to_vec());
                body.clone().into_bytes()
            })
            .expect_at_least(0)
            .create();
        seen
    }

    #[test]
    fn a_file_goes_up_sealed_under_a_key_of_its_own() {
        for kind in [0, 1] {
            let (mut server, backend) = logged_in();
            let item = holding(&mut server, &backend, &json!(null));
            let away = format!("{}/away/a-1?token=t", server.url());
            let offer = json!({ "attachmentId": "a-1", "url": away, "fileUploadType": kind }).to_string();
            let offered = takes(&mut server, "POST", "/api/ciphers/live-1/attachment/v2", 200, offer);
            let own = takes(&mut server, "POST", "/api/ciphers/live-1/attachment/a-1", 200, String::new());
            let elsewhere = takes(&mut server, "PUT", "/away/a-1?token=t", 201, String::new());

            backend.attach(&item, "passport.pdf", WHAT).expect("attached");

            let body: Value = serde_json::from_slice(&offered.lock().unwrap()[0]).expect("JSON");
            let said = |field: &str| body[field].as_str().unwrap().parse::<EncString>().expect("sealed");
            assert_eq!(decrypt(&user_key(), &said("fileName")).unwrap().as_slice(), b"passport.pdf");
            let key = unwrap_key_under(&said("key"), &user_key()).expect("its key");
            let sent = if kind == 1 { elsewhere } else { own };
            let sent = sent.lock().unwrap()[0].clone();
            let sealed = if kind == 1 {
                sent
            } else {
                let start = sent.windows(4).position(|w| w == b"\r\n\r\n").expect("a part") + 4;
                sent[start..start + usize::try_from(body["fileSize"].as_u64().unwrap()).unwrap()].to_vec()
            };
            assert_eq!(sealed.len() as u64, body["fileSize"].as_u64().unwrap());
            assert_eq!(open_file(&key, &sealed).expect("opens").as_slice(), WHAT);
        }
    }

    #[test]
    fn a_file_that_does_not_arrive_is_not_left_listed() {
        let (mut server, backend) = logged_in();
        let item = holding(&mut server, &backend, &json!(null));
        let away = format!("{}/away", server.url());
        let offer = json!({ "attachmentId": "a-1", "url": away, "fileUploadType": 1 }).to_string();
        takes(&mut server, "POST", "/api/ciphers/live-1/attachment/v2", 200, offer);
        takes(&mut server, "PUT", "/away", 413, String::new());
        let gone = takes(&mut server, "DELETE", "/api/ciphers/live-1/attachment/a-1", 200, String::new());
        assert!(matches!(backend.attach(&item, "a", WHAT), Err(AttachmentFailure::TooLarge)));
        assert_eq!(gone.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_refusal_is_told_in_the_servers_words() {
        let (mut server, backend) = logged_in();
        let item = holding(&mut server, &backend, &json!(null));
        let no = json!({ "message": "You must have premium status to use attachments." }).to_string();
        takes(&mut server, "POST", "/api/ciphers/live-1/attachment/v2", 400, no);
        let told = backend.attach(&item, "a", WHAT);
        assert!(matches!(told, Err(AttachmentFailure::Refused(why)) if why.contains("premium")));
    }

    #[test]
    fn files_are_named_and_opened_with_their_own_key_or_the_owners() {
        let own = generate_symmetric_key().expect("a key");
        for (key, wrapped) in [(&own, json!(wrap_key_under(&own, &user_key()).unwrap().to_string())), (&user_key(), Value::Null)] {
            let (mut server, backend) = logged_in();
            let listed = json!([
                { "id": "a-1", "fileName": enc("passport.pdf"), "size": "1234" },
                { "id": "a-2", "fileName": "not sealed", "size": 5 },
            ]);
            let item = holding(&mut server, &backend, &listed);
            let files = backend.attachments_of(&item).expect("listed");
            let told: Vec<_> = files.iter().map(|f| (f.id.as_str(), f.name.as_str(), f.size)).collect();
            assert_eq!(told, [("a-1", "passport.pdf", 1234), ("a-2", "", 5)]);

            let about = json!({ "url": format!("{}/kept", server.url()), "key": wrapped }).to_string();
            takes(&mut server, "GET", "/api/ciphers/live-1/attachment/a-1", 200, about);
            server.mock("GET", "/kept").with_body(seal_file(key, WHAT).unwrap()).create();
            assert_eq!(backend.open_attachment(&item, "a-1").expect("opens").as_slice(), WHAT);
        }
    }

    #[test]
    fn a_file_is_not_fetched_in_the_clear_from_elsewhere() {
        let (mut server, backend) = logged_in();
        let item = holding(&mut server, &backend, &json!(null));
        let about = json!({ "url": "http://example.com/kept", "key": null }).to_string();
        takes(&mut server, "GET", "/api/ciphers/live-1/attachment/a-1", 200, about);
        assert!(backend.open_attachment(&item, "a-1").is_err());
    }

    #[test]
    fn a_changed_file_does_not_open() {
        let mut sealed = seal_file(&user_key(), WHAT).expect("sealed");
        assert_eq!(open_file(&user_key(), &sealed).expect("opens").as_slice(), WHAT);
        *sealed.last_mut().unwrap() ^= 1;
        assert!(open_file(&user_key(), &sealed).is_err());
        assert!(open_file(&user_key(), &sealed[..40]).is_err());
        assert!(open_file(&user_key(), &[]).is_err());
    }
}
