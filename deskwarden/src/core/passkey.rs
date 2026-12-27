//! Signing in with a passkey kept in the vault, and making one.
//!
//! What a website sends and gets back is WebAuthn's
//! (<https://www.w3.org/TR/webauthn-3/>); how the passkey is kept is
//! Bitwarden's `login.fido2Credentials`, so one made here works in its own
//! apps and the other way round. Only ES256 on P-256 is there, as in theirs.
//!
//! Nothing here asks anybody anything. The caller has made sure that the
//! person is there, that the vault is open, and which website is asking: on
//! the Mac the system says so.

use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::record::seal::{base64_from, base64_into};
use crate::rest::crypto::{decrypt, encrypt, EncString, SymmetricKey};

/// Why a passkey could not be read, made or used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasskeyTrouble {
    /// What the vault holds is not a whole passkey.
    Unreadable,
    /// It is one, of a kind this version cannot sign with.
    Unsupported,
    /// The system gave no randomness, or signing or sealing failed.
    Failed,
}

/// Who a new passkey is for, as the website says.
pub struct PasskeyRequest<'a> {
    pub rp_id: &'a str,
    pub rp_name: Option<&'a str>,
    pub user_handle: &'a [u8],
    pub user_name: Option<&'a str>,
    pub user_display_name: Option<&'a str>,
    /// It can be found without the website naming it.
    pub discoverable: bool,
}

/// One passkey, opened. It holds the private key, so it is never printed.
pub struct SavedPasskey {
    /// Bitwarden's spelling: a GUID, or `b64.` and base64url.
    credential_id: String,
    /// PKCS#8.
    key: Zeroizing<Vec<u8>>,
    pub rp_id: String,
    pub rp_name: Option<String>,
    pub user_handle: Option<Vec<u8>>,
    pub user_name: Option<String>,
    pub user_display_name: Option<String>,
    counter: u32,
    pub discoverable: bool,
    created: String,
}

/// What a website gets for a sign-in, beside what it sent.
#[derive(Debug, PartialEq, Eq)]
pub struct PasskeyAnswer {
    pub credential_id: Vec<u8>,
    pub authenticator_data: Vec<u8>,
    pub signature: Vec<u8>,
    pub user_handle: Option<Vec<u8>>,
    /// The passkey counts its uses, so it has changed: it is saved before the
    /// answer is given, or the next sign-in would look like a copy's.
    pub save_first: bool,
}

impl SavedPasskey {
    /// Makes one. `created` is now, as the server writes times.
    ///
    /// # Errors
    ///
    /// [`PasskeyTrouble::Failed`] when the system has no randomness to give.
    pub fn make(asked: &PasskeyRequest, created: &str) -> Result<Self, PasskeyTrouble> {
        let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &SystemRandom::new())
            .map_err(|_| PasskeyTrouble::Failed)?;
        let mut id = [0; 16];
        getrandom::getrandom(&mut id).map_err(|_| PasskeyTrouble::Failed)?;
        // A random GUID says that it is one.
        id[6] = id[6] & 0x0f | 0x40;
        id[8] = id[8] & 0x3f | 0x80;
        Ok(Self {
            credential_id: guid(&id),
            key: Zeroizing::new(key.as_ref().to_vec()),
            rp_id: asked.rp_id.to_string(),
            rp_name: asked.rp_name.map(str::to_string),
            user_handle: Some(asked.user_handle.to_vec()),
            user_name: asked.user_name.map(str::to_string),
            user_display_name: asked.user_display_name.map(str::to_string),
            counter: 0,
            discoverable: asked.discoverable,
            created: created.to_string(),
        })
    }

    /// Reads one element of `fido2Credentials`, sealed under the item's key.
    ///
    /// # Errors
    ///
    /// When a part it cannot do without is missing or does not open, or the
    /// key is of another kind.
    pub fn open(stored: &Value, key: &SymmetricKey) -> Result<Self, PasskeyTrouble> {
        let read = |name: &str| -> Result<Option<Zeroizing<String>>, PasskeyTrouble> {
            let Some(text) = stored.get(name).and_then(Value::as_str) else { return Ok(None) };
            let sealed: EncString = text.parse().map_err(|_| PasskeyTrouble::Unreadable)?;
            let plain = decrypt(key, &sealed).map_err(|_| PasskeyTrouble::Unreadable)?;
            let plain = std::str::from_utf8(&plain).map_err(|_| PasskeyTrouble::Unreadable)?;
            Ok(Some(Zeroizing::new(plain.to_string())))
        };
        let need = |name: &str| read(name)?.ok_or(PasskeyTrouble::Unreadable);
        let text = |name: &str| Ok(read(name)?.map(|words| words.to_string()));
        if *need("keyType")? != "public-key" || *need("keyAlgorithm")? != "ECDSA" || *need("keyCurve")? != "P-256" {
            return Err(PasskeyTrouble::Unsupported);
        }
        let user_handle = match read("userHandle")? {
            Some(handle) => Some(from_url(&handle).ok_or(PasskeyTrouble::Unreadable)?),
            None => None,
        };
        let passkey = Self {
            credential_id: need("credentialId")?.to_string(),
            key: Zeroizing::new(from_url(&need("keyValue")?).ok_or(PasskeyTrouble::Unreadable)?),
            rp_id: need("rpId")?.to_string(),
            rp_name: text("rpName")?,
            user_handle,
            user_name: text("userName")?,
            user_display_name: text("userDisplayName")?,
            counter: need("counter")?.parse().map_err(|_| PasskeyTrouble::Unreadable)?,
            discoverable: need("discoverable")?.eq_ignore_ascii_case("true"),
            created: stored.get("creationDate").and_then(Value::as_str).unwrap_or_default().to_string(),
        };
        id_bytes(&passkey.credential_id).ok_or(PasskeyTrouble::Unreadable)?;
        passkey.pair()?;
        Ok(passkey)
    }

    /// The element of `fido2Credentials` it is kept as, under the item's key.
    ///
    /// # Errors
    ///
    /// [`PasskeyTrouble::Failed`] when it could not be encrypted.
    pub fn seal(&self, key: &SymmetricKey) -> Result<Value, PasskeyTrouble> {
        let seal = |plain: &str| {
            encrypt(key, plain.as_bytes()).map(|sealed| Value::String(sealed.to_string())).map_err(|_| PasskeyTrouble::Failed)
        };
        let maybe = |plain: Option<&str>| plain.map_or(Ok(Value::Null), seal);
        let handle = self.user_handle.as_deref().map(to_url);
        Ok(json!({
            "credentialId": seal(&self.credential_id)?,
            "keyType": seal("public-key")?,
            "keyAlgorithm": seal("ECDSA")?,
            "keyCurve": seal("P-256")?,
            "keyValue": seal(&to_url(&self.key))?,
            "rpId": seal(&self.rp_id)?,
            "rpName": maybe(self.rp_name.as_deref())?,
            "userHandle": maybe(handle.as_ref().map(|handle| handle.as_str()))?,
            "userName": maybe(self.user_name.as_deref())?,
            "userDisplayName": maybe(self.user_display_name.as_deref())?,
            "counter": seal(&self.counter.to_string())?,
            "discoverable": seal(if self.discoverable { "true" } else { "false" })?,
            "creationDate": self.created,
        }))
    }

    /// Whether it counts its uses. Those made here do not; one brought from
    /// elsewhere may.
    pub fn counts(&self) -> bool {
        self.counter > 0
    }

    /// What websites know it by.
    pub fn id(&self) -> Vec<u8> {
        id_bytes(&self.credential_id).unwrap_or_default()
    }

    /// Signs in with it. `client_data_hash` is the SHA-256 of what the
    /// browser says about the request; `verified`, that the person proved who
    /// they are and not only that they are there.
    ///
    /// # Errors
    ///
    /// [`PasskeyTrouble::Failed`] when it could not be signed.
    pub fn sign_in(&mut self, client_data_hash: &[u8; 32], verified: bool) -> Result<PasskeyAnswer, PasskeyTrouble> {
        // Bitwarden's rule: one that starts at nothing never counts, because
        // several devices share it.
        let save_first = self.counts();
        let counter = if save_first { self.counter.checked_add(1).ok_or(PasskeyTrouble::Failed)? } else { 0 };
        let authenticator_data = authenticator_data(&self.rp_id, verified, counter, None);
        let signed = [authenticator_data.as_slice(), client_data_hash].concat();
        let signature = self.pair()?.sign(&SystemRandom::new(), &signed).map_err(|_| PasskeyTrouble::Failed)?;
        self.counter = counter;
        Ok(PasskeyAnswer {
            credential_id: self.id(),
            authenticator_data,
            signature: signature.as_ref().to_vec(),
            user_handle: self.user_handle.clone(),
            save_first,
        })
    }

    /// What the website it was made for keeps: the public key, with no claim
    /// about who made it.
    ///
    /// # Errors
    ///
    /// [`PasskeyTrouble`] when the key is not whole.
    pub fn attestation_object(&self, verified: bool) -> Result<Vec<u8>, PasskeyTrouble> {
        let pair = self.pair()?;
        let made = Made { maker: NO_MAKER, id: &self.id(), public: pair.public_key().as_ref() };
        Ok(attested(&authenticator_data(&self.rp_id, verified, self.counter, Some(&made))))
    }

    fn pair(&self) -> Result<EcdsaKeyPair, PasskeyTrouble> {
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &self.key, &SystemRandom::new())
            .map_err(|_| PasskeyTrouble::Unsupported)
    }
}

/// The passkeys `rp_id` may be offered. `allowed` are the ones it named; with
/// none named, those that can be found without a name. The website is its
/// whole name: neither a part of it nor one that only ends like it.
pub fn offered<'a>(passkeys: &'a [SavedPasskey], rp_id: &str, allowed: &[Vec<u8>]) -> Vec<&'a SavedPasskey> {
    let asked = |p: &&SavedPasskey| if allowed.is_empty() { p.discoverable } else { allowed.contains(&p.id()) };
    passkeys.iter().filter(|p| p.rp_id == rp_id).filter(asked).collect()
}

/// Whether the vault has one the website said not to make another beside.
pub fn already_there(passkeys: &[SavedPasskey], rp_id: &str, excluded: &[Vec<u8>]) -> bool {
    passkeys.iter().any(|p| p.rp_id == rp_id && excluded.contains(&p.id()))
}

/// Nobody in particular: which program made a passkey is not said.
const NO_MAKER: [u8; 16] = [0; 16];

/// A new passkey, as its website is told about it.
struct Made<'a> {
    maker: [u8; 16],
    id: &'a [u8],
    /// 4, then both halves of the point.
    public: &'a [u8],
}

/// WebAuthn's authenticator data: the website, what is claimed, the count.
fn authenticator_data(rp_id: &str, verified: bool, counter: u32, made: Option<&Made>) -> Vec<u8> {
    const PRESENT: u8 = 0x01;
    const VERIFIED: u8 = 0x04;
    /// It may be, and is, on more than one device.
    const SYNCED: u8 = 0x08 | 0x10;
    const HAS_KEY: u8 = 0x40;
    let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
    data.push(PRESENT | SYNCED | if verified { VERIFIED } else { 0 } | if made.is_some() { HAS_KEY } else { 0 });
    data.extend(counter.to_be_bytes());
    if let Some(made) = made {
        data.extend(made.maker);
        data.extend((made.id.len() as u16).to_be_bytes());
        data.extend(made.id);
        // COSE: an elliptic-curve key, ES256, P-256, x and y.
        let (x, y) = made.public[1..].split_at(32);
        data.extend([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
        data.extend(x);
        data.extend([0x22, 0x58, 0x20]);
        data.extend(y);
    }
    data
}

/// `{"fmt": "none", "attStmt": {}, "authData": data}` in CBOR.
fn attested(data: &[u8]) -> Vec<u8> {
    let mut out = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData".to_vec();
    match u8::try_from(data.len()) {
        Ok(len) => out.extend([0x58, len]),
        Err(_) => {
            out.push(0x59);
            out.extend((data.len() as u16).to_be_bytes());
        }
    }
    out.extend(data);
    out
}

fn guid(id: &[u8; 16]) -> String {
    let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

fn id_bytes(id: &str) -> Option<Vec<u8>> {
    if let Some(text) = id.strip_prefix("b64.") {
        return from_url(text).filter(|id| !id.is_empty());
    }
    let whole = id.len() == 36 && id.bytes().enumerate().all(|(at, c)| match at {
        8 | 13 | 18 | 23 => c == b'-',
        _ => c.is_ascii_hexdigit(),
    });
    let hex = whole.then(|| id.replace('-', ""))?;
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok()).collect()
}

/// Base64url without padding, as Bitwarden keeps bytes in a passkey.
pub fn to_url(bytes: &[u8]) -> Zeroizing<String> {
    let mut plain = Zeroizing::new(String::with_capacity(bytes.len().div_ceil(3) * 4));
    base64_into(&mut plain, bytes);
    let mut url = Zeroizing::new(String::with_capacity(plain.len()));
    url.extend(plain.chars().filter(|c| *c != '=').map(|c| match c {
        '+' => '-',
        '/' => '_',
        c => c,
    }));
    url
}

pub fn from_url(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut plain = Zeroizing::new(String::with_capacity(text.len() + 3));
    plain.extend(text.chars().map(|c| match c {
        '-' => '+',
        '_' => '/',
        c => c,
    }));
    while !plain.len().is_multiple_of(4) {
        plain.push('=');
    }
    base64_from(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rest::crypto::generate_symmetric_key;
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
    }

    // WebAuthn level 3, 16.2: "ES256 Credential with No Attestation", for
    // example.org.
    const PRIVATE: &str = "6e68e7a58484a3264f66b77f5d6dc5bc36a47085b615c9727ab334e8c369c2ee";
    const X: &str = "afefa16f97ca9b2d23eb86ccb64098d20db90856062eb249c33a9b672f26df61";
    const Y: &str = "930a56b87a2fca66334b03458abf879717c12cc68ed73290af2e2664796b9220";
    const MAKER: &str = "8446ccb9ab1db374750b2367ff6f3a1f";
    const ID: &str = "f91f391db4c9b2fde0ea70189cba3fb63f579ba6122b33ad94ff3ec330084be4";
    const ATTESTED: &str = "a363666d74646e6f6e656761747453746d74a068617574684461746158a4bfabc37432958b063360d3ad6461c9c4735ae7f8edd46592a5e0f01452b2e4b559000000008446ccb9ab1db374750b2367ff6f3a1f0020f91f391db4c9b2fde0ea70189cba3fb63f579ba6122b33ad94ff3ec330084be4a5010203262001215820afefa16f97ca9b2d23eb86ccb64098d20db90856062eb249c33a9b672f26df61225820930a56b87a2fca66334b03458abf879717c12cc68ed73290af2e2664796b9220";
    const SIGN_IN_DATA: &str = "bfabc37432958b063360d3ad6461c9c4735ae7f8edd46592a5e0f01452b2e4b51900000000";
    const CLIENT_DATA: &str = "7b2274797065223a22776562617574686e2e676574222c226368616c6c656e6765223a224f63446e55685158756c5455506f334a5558543049393770767a7a59425039745a63685879617630314167222c226f726967696e223a2268747470733a2f2f6578616d706c652e6f7267222c2263726f73734f726967696e223a66616c73657d";
    const SIGNATURE: &str = "3046022100f50a4e2e4409249c4a853ba361282f09841df4dd4547a13a87780218deffcd380221008480ac0f0b93538174f575bf11a1dd5d78c6e486013f937295ea13653e331e87";

    /// The standard's passkey, as Bitwarden would keep it.
    fn standards() -> SavedPasskey {
        let key = ["308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b0201010420", PRIVATE, "a14403420004", X, Y];
        SavedPasskey {
            credential_id: format!("b64.{}", *to_url(&hex(ID))),
            key: Zeroizing::new(hex(&key.concat())),
            rp_id: "example.org".into(),
            rp_name: None,
            user_handle: Some(vec![1, 2, 3]),
            user_name: None,
            user_display_name: None,
            counter: 0,
            discoverable: true,
            created: "2026-12-22T00:00:00.000Z".into(),
        }
    }

    fn made(rp_id: &str, discoverable: bool) -> SavedPasskey {
        let asked = PasskeyRequest {
            rp_id,
            rp_name: Some("Example"),
            user_handle: &[0xfb, 0xff, 0, 7],
            user_name: Some("ann@example.com"),
            user_display_name: None,
            discoverable,
        };
        SavedPasskey::make(&asked, "2026-12-22T09:00:00.000Z").expect("made")
    }

    #[test]
    fn a_new_passkey_is_told_the_way_the_standards_example_is() {
        let passkey = standards();
        let pair = passkey.pair().expect("the standard's key");
        let made = Made { maker: hex(MAKER).try_into().unwrap(), id: &passkey.id(), public: pair.public_key().as_ref() };
        assert_eq!(attested(&authenticator_data("example.org", false, 0, Some(&made))), hex(ATTESTED));
        // Ours differs from it in the maker alone, which it does not name.
        let ours = passkey.attestation_object(false).unwrap();
        assert_eq!(ours, hex(&ATTESTED.replace(MAKER, &"0".repeat(32))));
        assert_eq!(passkey.attestation_object(true).unwrap()[30 + 32], 0x5d);
    }

    #[test]
    fn a_sign_in_is_the_standards_and_its_public_key_agrees() {
        let hash: [u8; 32] = Sha256::digest(hex(CLIENT_DATA)).into();
        let answer = standards().sign_in(&hash, false).unwrap();
        assert_eq!(answer.authenticator_data, hex(SIGN_IN_DATA));
        assert_eq!((answer.credential_id, answer.user_handle, answer.save_first), (hex(ID), Some(vec![1, 2, 3]), false));
        let public = hex(&["04", X, Y].concat());
        let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, public);
        let signed = [answer.authenticator_data.as_slice(), &hash].concat();
        public.verify(&signed, &hex(SIGNATURE)).expect("the standard's signature");
        public.verify(&signed, &answer.signature).expect("ours");
        let another = [answer.authenticator_data.as_slice(), &[0; 32]].concat();
        assert!(public.verify(&another, &answer.signature).is_err());
        assert_eq!(standards().sign_in(&hash, true).unwrap().authenticator_data[32], 0x1d);
    }

    #[test]
    fn a_passkey_comes_back_from_the_vault_as_it_went_in() {
        let key = generate_symmetric_key().unwrap();
        let passkey = made("example.com", true);
        let stored = passkey.seal(&key).unwrap();
        for (name, value) in stored.as_object().unwrap() {
            let plain = matches!(name.as_str(), "creationDate" | "userDisplayName");
            assert!(plain || value.as_str().is_some_and(|v| v.starts_with("2.")), "{name} is not sealed: {value}");
        }
        assert_eq!(stored["userDisplayName"], Value::Null);
        assert_eq!(stored["creationDate"], "2026-12-22T09:00:00.000Z");
        let back = SavedPasskey::open(&stored, &key).expect("opened");
        assert_eq!(back.credential_id, passkey.credential_id);
        assert_eq!((back.id(), back.id().len()), (passkey.id(), 16));
        assert!(*back.key == *passkey.key && back.discoverable && back.counter == 0);
        assert_eq!(back.user_handle.as_deref(), Some(&[0xfb, 0xff, 0, 7][..]));
        assert_eq!((back.rp_name.as_deref(), back.user_name.as_deref()), (Some("Example"), Some("ann@example.com")));
        // Another item's key opens nothing.
        let other = generate_symmetric_key().unwrap();
        assert_eq!(SavedPasskey::open(&stored, &other).err(), Some(PasskeyTrouble::Unreadable));
    }

    #[test]
    fn what_is_not_a_whole_passkey_of_a_kind_we_know_is_refused() {
        let key = generate_symmetric_key().unwrap();
        let seal = |plain: &str| Value::String(encrypt(&key, plain.as_bytes()).unwrap().to_string());
        let good = made("example.com", true).seal(&key).unwrap();
        for (name, value, why) in [
            ("keyAlgorithm", seal("RSA"), PasskeyTrouble::Unsupported),
            ("keyCurve", seal("P-384"), PasskeyTrouble::Unsupported),
            ("keyValue", seal("AAAA"), PasskeyTrouble::Unsupported),
            ("keyValue", seal("not base64!"), PasskeyTrouble::Unreadable),
            ("credentialId", seal("no such id"), PasskeyTrouble::Unreadable),
            ("credentialId", seal("b64."), PasskeyTrouble::Unreadable),
            ("counter", seal("-1"), PasskeyTrouble::Unreadable),
            ("rpId", Value::Null, PasskeyTrouble::Unreadable),
            ("rpId", json!("example.com"), PasskeyTrouble::Unreadable),
        ] {
            let mut bad = good.clone();
            bad[name] = value;
            assert_eq!(SavedPasskey::open(&bad, &key).err(), Some(why), "{name}");
        }
    }

    #[test]
    fn a_passkey_that_counts_goes_on_counting_and_one_that_does_not_never_starts() {
        let mut passkey = made("example.com", true);
        assert!(!passkey.sign_in(&[0; 32], true).unwrap().save_first && passkey.counter == 0);
        passkey.counter = 255;
        let answer = passkey.sign_in(&[0; 32], true).unwrap();
        assert!(answer.save_first && passkey.counter == 256);
        assert_eq!(answer.authenticator_data[33..], [0, 0, 1, 0]);
        // At the end it stops, and does not begin again at nothing.
        passkey.counter = u32::MAX;
        assert_eq!(passkey.sign_in(&[0; 32], true).err(), Some(PasskeyTrouble::Failed));
        assert_eq!(passkey.counter, u32::MAX);
    }

    #[test]
    fn a_website_is_offered_its_own_passkeys_and_no_look_alike_is() {
        let all = [made("example.com", true), made("example.com", false), made("login.example.com", true)];
        let ids = |rp_id: &str, allowed: &[Vec<u8>]| -> Vec<Vec<u8>> {
            offered(&all, rp_id, allowed).iter().map(|p| p.id()).collect()
        };
        assert_eq!(ids("example.com", &[]), [all[0].id()]);
        // Named, it need not be one that can be found.
        assert_eq!(ids("example.com", &[all[1].id(), vec![9]]), [all[1].id()]);
        assert!(ids("example.com", &[vec![9]]).is_empty());
        // Naming another website's gives nothing.
        assert!(ids("example.com", &[all[2].id()]).is_empty());
        for look_alike in ["example.com.evil.net", "evilexample.com", "com", "www.example.com", ""] {
            assert!(ids(look_alike, &[]).is_empty(), "{look_alike}");
        }
        assert!(already_there(&all, "example.com", &[all[1].id()]));
        assert!(!already_there(&all, "example.com", &[all[2].id()]) && !already_there(&all, "example.com", &[]));
    }

    #[test]
    fn a_guid_is_the_sixteen_bytes_it_spells() {
        let id = id_bytes("00010203-0405-0607-0809-0a0b0c0d0e0f").unwrap();
        assert_eq!(id, (0..16).collect::<Vec<u8>>());
        assert_eq!(guid(&id.try_into().unwrap()), "00010203-0405-0607-0809-0a0b0c0d0e0f");
        for bad in ["", "00010203", "0001020304050607-0809-0a0b0c0d0e0f-0", "é0010203-0405-0607-0809-0a0b0c0d0e0"] {
            assert_eq!(id_bytes(bad), None, "{bad}");
        }
    }
}
