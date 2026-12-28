//! `/api/sync`'s payload: parsed, decrypted, and mapped into the
//! [`VaultItem`] shapes the rest of the app already depends on.
//!
//! # The one sentence that explains the whole file
//!
//! **`bw serve` hands over plaintext; `/api/sync` hands over ciphertext.**
//! Every field of a cipher that could hold user data -- the *name*, the
//! notes, the username, every URI, every card and identity field, every
//! custom field's label as well as its value -- arrives as an
//! [`EncString`](crate::rest::crypto::EncString). The `bw` CLI decrypted them
//! before this app ever saw them. Nothing else does now.
//!
//! That is the difference the brief asked about, and it is not the only one.
//! See [`the payload comparison`](self#how-the-rest-payload-differs-from-bw-serves).
//!
//! # The key hierarchy, and the trap in the middle of it
//!
//! 1. The master key comes from the login ([`crate::rest::api`]).
//! 2. Stretched, it unwraps `profile.key` -- the **user key**.
//! 3. `profile.privateKey` is an `EncString` under the user key; inside is
//!    PKCS#8 DER. That private key unwraps each `profile.organizations[].key`
//!    into an **organisation key**.
//! 4. A cipher decrypts under its organisation's key if it has an
//!    `organizationId`, else under the user key.
//! 5. **And then there is `cipher.key`.** A cipher may carry its own wrapped
//!    symmetric key, and when it does, *every field of that cipher decrypts
//!    under that key instead* -- the key from step 4 only unwraps it. This is
//!    the trap: a client that ignores `cipher.key` decrypts nothing on such
//!    an item and, worse, may show a MAC failure on an item that is
//!    perfectly fine. It is handled in [`CipherKeys::for_cipher`].
//!
//! # What a failure to decrypt does
//!
//! **One bad field does not lose the item.** [`DecryptedVault::failures`]
//! records which field of which cipher failed, by *name* -- never its
//! ciphertext, never a key -- and the item is still produced with that field
//! absent. The alternative, refusing the whole sync, means one corrupt cipher
//! hides an entire vault; the alternative to *that*, silently blanking it,
//! means a user cannot tell an empty field from a broken one.
//!
//! An item whose *name* cannot be decrypted is the one exception the mapper
//! makes visible, because a nameless row is unusable: the name becomes the
//! empty string and a failure is recorded, so the caller can decide.
//!
//! # How the REST payload differs from `bw serve`'s
//!
//! `vault_bridge`'s capture test
//! `a_real_shaped_item_round_trips_with_every_observed_key` records every key
//! a real item carries over the CLI's local HTTP. Against `/api/sync`'s
//! `cipherDetails` (Vaultwarden `src/db/models/cipher.rs`, `to_json`):
//!
//! * **`object` is `"cipherDetails"`, not `"item"`.**
//! * **All five type objects are present, four of them `null`.** `bw serve`
//!   sends only the one that applies. A `"card": null` on a login is
//!   *dropped* by this mapper rather than carried into
//!   [`VaultItem::other`] -- see [`strip_null_type_objects`] -- because
//!   `VaultItem`'s own `skip_serializing_if` would not re-emit them and a
//!   round-trip assertion would fail on a difference that means nothing.
//! * **Keys `bw serve` never sends**: `edit`, `viewPassword`, `permissions`,
//!   `organizationUseTotp`, `archivedDate`, and `deletedDate` on items that
//!   are not deleted (`bw serve` omits it; the API sends `null`).
//! * **`login.uri`** -- a back-compat duplicate of `uris[0].uri`, encrypted,
//!   which this mapper decrypts along with the array so the two do not
//!   disagree.
//! * **`login.uris[].match`** is a number or `null` here; the CLI has been
//!   observed sending it as a string. `UriEntry::other` carries whichever
//!   arrives, unchanged.
//! * **`passwordHistory[].password` is encrypted**; `lastUsedDate` is not.
//! * **`attachments[]`** carry an encrypted `fileName` and their own `key`.
//!   Not decrypted here -- see [`DecryptedVault`]'s doc on what is unmapped.
//! * **`key`** on an item means two entirely different things on the two
//!   wires. Over `bw serve` the captured item carried `"key":"K"` and this
//!   crate treats it as opaque; over the API it is the per-cipher key
//!   described above.
//!
//! # Zeroizing
//!
//! Every decrypted value that lands in a modelled field goes straight into
//! the `Zeroizing<String>` that field already is; no plaintext `String`
//! intermediate is created for them. There is exactly one exception and it is
//! named at [`decrypt_password_history`], with the reason.

use serde::Deserialize;
use zeroize::Zeroizing;

use crate::rest::crypto::{
    CryptoError, EncString, MasterKey, SymmetricKey, decrypt, unwrap_org_key, unwrap_user_key,
};
use crate::vault_bridge::{
    CardData, Folder, IdentityData, LoginData, SshKeyData, UriEntry, VaultField, VaultItem,
};

/// A `serde_json` object, spelled once.
type Object = serde_json::Map<String, serde_json::Value>;

// ---- the wire shapes --------------------------------------------------------

/// `/api/sync`'s top level.
///
/// Everything is optional. This is deliberate and it is the difference
/// between a client that works against one implementation and a client that
/// works: a Bitwarden-compatible server is free to omit a section it does not
/// implement (a self-hosted server without organisations sends no
/// `collections`, or sends `null`), and a field that must be present is a
/// field whose absence is a crash rather than a diagnosis.
#[derive(Debug, Deserialize)]
pub struct SyncResponse {
    #[serde(default)]
    pub profile: Option<Profile>,
    #[serde(default)]
    pub ciphers: Vec<serde_json::Value>,
    #[serde(default)]
    pub folders: Vec<serde_json::Value>,
    /// Every collection this account can reach, across every organisation it
    /// is in -- **already here, and until now dropped on the floor.**
    ///
    /// The paragraph above says a server without organisations sends no
    /// `collections` or sends `null`, and that was written as an argument for
    /// tolerance rather than as an observation about a field this struct
    /// read; it did not read one. It does now, and nothing about the
    /// tolerance changes: `default` covers the absent key, and
    /// `deserialize_with` is not needed because `Vec<Value>` on a `null` is
    /// the one case `serde` would refuse -- which is why the field is read
    /// through [`Self::collections`] rather than directly.
    ///
    /// `Vec<serde_json::Value>` and not a typed struct, exactly as `ciphers`
    /// and `folders` are: the mapping is [`crate::rest::organizations`]'s
    /// job, and a typed shape here would be a second opinion about what a
    /// collection is, held by the module that does not decrypt one.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub collections: Vec<serde_json::Value>,
}

/// `null` where a list was expected reads as an empty list.
///
/// The sync's optional sections are optional in two different ways on two
/// different servers -- absent, or present and `null` -- and `#[serde(default)]`
/// only covers the first. `ciphers` and `folders` have never needed this
/// because no deployment omits them; `collections` is exactly the section the
/// struct's own doc says a server without organisations "sends no ... or sends
/// `null`", so it is the first field here where the second half of that
/// sentence is real. A failure to parse it would fail the **whole sync**, which
/// is the vault, over a section that says the account shares nothing.
fn null_as_empty<'de, D>(de: D) -> Result<Vec<serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<Vec<serde_json::Value>>::deserialize(de)?.unwrap_or_default())
}

/// The account, and the two key blobs the whole vault hangs off.
///
/// `Debug` is derived and that is safe: both fields are ciphertext, and
/// [`crate::debug_leak_guard`] would flag this type if either were
/// `Zeroizing`. Printing a wrapped key is printing the thing an offline
/// attack targets, so they are `Option<String>` rather than parsed
/// `EncString` here only because parsing is the mapper's job; nothing logs
/// this type.
#[derive(Debug, Deserialize)]
pub struct Profile {
    /// The user's symmetric key, wrapped under the stretched master key.
    #[serde(default)]
    pub key: Option<String>,
    /// The RSA private key (PKCS#8 DER), wrapped under the user key. Absent
    /// on an account that has never been in an organisation.
    #[serde(rename = "privateKey", default)]
    pub private_key: Option<String>,
    #[serde(default)]
    pub organizations: Vec<Organization>,
    /// The account's own id -- the material its fingerprint phrase is keyed
    /// with, and its org-user id on NodeWarden, where members are keyed by
    /// user id. Absent on servers that do not send it; nothing but sharing
    /// reads it.
    #[serde(default)]
    pub id: Option<String>,
    /// The account's email, as the server spells it. Sharing names its
    /// organisation after it (`Shared by <email>`).
    #[serde(default)]
    pub email: Option<String>,
    /// NodeWarden's account role: `"admin"` for the server's administrator,
    /// who may mint registration codes (`/api/admin/invites`). Official
    /// servers send no such field.
    #[serde(default)]
    pub role: Option<String>,
    /// Accepted AND confirmed memberships -- where official servers and
    /// NodeWarden from slice 1 put a membership that has no key yet.
    /// `organizations` above is confirmed only, which is why the recipient's
    /// "waiting for X to finish sharing" can only be read from here.
    #[serde(rename = "organizationsNew", default)]
    pub organizations_new: Vec<Organization>,
}

/// One organisation the user is a confirmed member of.
#[derive(Debug, Deserialize)]
pub struct Organization {
    pub id: String,
    /// The organisation's symmetric key, RSA-OAEP-wrapped to the user's
    /// public key. A type-4 `EncString`.
    #[serde(default)]
    pub key: Option<String>,
    /// The same key under the name **NodeWarden** puts it, and the reason
    /// [`unwrap_one_org`] tries two fields rather than one.
    ///
    /// This is not tolerance for its own sake; it is a measured disagreement
    /// between the two halves of this owner's system, and it would have made
    /// the first organisation they ever create undecryptable. Bitwarden's
    /// `profile.organizations[].key` is the org key wrapped to the member's
    /// RSA public key, which is what `key` above documents and what
    /// [`unwrap_org_key`] expects. NodeWarden's `buildProfileResponse`
    /// (`src/utils/profile-response.ts`) sets `key: org.publicKey` -- the
    /// organisation's **public** key, which is not an `EncString` at all and
    /// unwraps to nothing -- and puts the member's actual wrapped key in
    /// `encryptedOrgKey` beside it.
    ///
    /// So `key` is still tried first and still wins whenever it parses: a
    /// stock Bitwarden and a Vaultwarden are unaffected, and a server that
    /// sends both gets the field this crate already documented. The fallback
    /// fires only where the first field cannot be an org key, which is
    /// precisely the deployment this app is written against. See
    /// `an_organisation_key_can_arrive_under_nodewardens_own_field_name`.
    #[serde(rename = "encryptedOrgKey", default)]
    pub encrypted_org_key: Option<String>,
    /// The organisation's display name -- **plaintext, on every
    /// implementation, and that is not an oversight.**
    ///
    /// Bitwarden stores an organisation's name in the clear because the
    /// server has to show it to a user who is *not yet* a member: it is on
    /// the invitation, and an invitee has no org key to read it with. The
    /// collection names underneath it are the ciphertext
    /// ([`crate::rest::organizations::Collection`]), and that split is the one
    /// the directory in [`crate::rest::organizations`] is built around.
    ///
    /// `Option`, because nothing may be relied on from a server that
    /// implements a subset -- see this module's own rule.
    #[serde(default)]
    pub name: Option<String>,
    /// Whether the organisation is switched on. A disabled organisation still
    /// appears in the profile on some servers and its items are still in the
    /// sync; `None` means the server did not say, which this crate reads as
    /// enabled rather than inventing a reason to hide rows.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Bitwarden's `OrganizationUserType`: 0 owner, 1 admin, 2 user,
    /// 3 manager, 4 custom. NodeWarden sends a constant `0` here on some
    /// routes and says the real thing in `role`, which is why [`Self::is_owner`]
    /// reads `role` first.
    #[serde(rename = "type", default)]
    pub kind: Option<i64>,
    /// NodeWarden's word for the same thing: `owner`, `admin`, `manager`,
    /// `member`.
    #[serde(default)]
    pub role: Option<String>,
    /// 0 invited, 1 accepted, 2 confirmed.
    #[serde(default)]
    pub status: Option<i64>,
    // NodeWarden's `ownerEmail` is not read (official-path spec §1): no other
    // server sends it. Who owns an organisation is the roster's to say --
    // `organizations::Directory::attest_received` for a received one, and
    // `Sharing::my_org_id` for this account's own.
}

// ---- what comes out ---------------------------------------------------------

/// One field of one cipher that could not be decrypted.
///
/// Both strings are *names*: the cipher's id (already public -- it is a GUID
/// the server assigned and it appears in URLs) and the JSON path of the
/// field. Neither is derived from a plaintext, a ciphertext or a key, which
/// is [`CryptoError`]'s own rule applied one level up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptFailure {
    pub cipher_id: String,
    pub field: String,
    pub why: CryptoError,
}

impl std::fmt::Display for DecryptFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cipher {}: {} could not be decrypted ({})", self.cipher_id, self.field, self.why)
    }
}

/// One decrypted cipher, **with the record of which of its in-place values
/// actually decrypted**.
///
/// # Why a wrapper exists rather than a bare [`VaultItem`]
///
/// Two values are decrypted *in place* inside a catch-all rather than into a
/// typed field -- `login.uri` and `passwordHistory[].password` (see
/// [`map_login`] and [`decrypt_password_history`]). Everywhere else, a field
/// that failed to decrypt becomes `None` and the difference between "absent"
/// and "broken" is carried by [`DecryptedVault::failures`]. For these two
/// there is no `None` to become: a failure leaves the **ciphertext** sitting
/// in `other`, byte-identical to a plaintext as far as the type system is
/// concerned.
///
/// [`crate::rest::write`] has to invert exactly this, and it must not guess:
/// re-encrypting a value that never decrypted buries it, and *not* encrypting
/// a value that did decrypt writes a password to the server in the clear.
/// This type is how the fact travels instead of the guess -- and it is not new
/// bookkeeping, it is [`DecryptFailure::field`]'s own vocabulary: a field this
/// mapper recorded a failure for is, by definition, a field whose ciphertext
/// is still where it was.
pub struct DecryptedItem {
    pub item: VaultItem,
    /// Everything this cipher carried that the [`VaultItem`] beside it cannot
    /// hold: the ciphertext of every field that did **not** decrypt, and every
    /// `fields`/`uris` element that was not a JSON object.
    ///
    /// See [`Retained`] for why the ciphertext travels *here* rather than
    /// being left behind in [`VaultItem::other`].
    retained: Retained,
}

/// The part of a cipher that a [`VaultItem`] cannot represent, kept verbatim
/// so [`crate::rest::write`] can put it back byte-for-byte.
///
/// # Why this exists at all
///
/// `PUT /api/ciphers/{id}` replaces the whole cipher, and the write path
/// defends that by laying the modelled fields over [`VaultItem::other`]. That
/// protects fields this crate does not model. It does **not** protect a field
/// this crate *does* model but could not decrypt: the mapper strips every
/// modelled key out of the catch-all, and a field that failed to decrypt is
/// `None` in the model, so the write path used to remove the key and the
/// server used to forget the value. A card number, a TOTP seed, an SSH
/// private key -- destroyed by an autofill's `set_app_match`.
///
/// The name was worse in kind: a name that did not decrypt became `""`, and
/// the write replaced the real ciphertext with a valid encryption of the
/// empty string -- data lost behind something that looks correct.
///
/// # Why the ciphertext is kept *here* and not in `VaultItem::other`
///
/// Leaving the undecryptable ciphertext in the catch-all would work for the
/// write path, but [`VaultItem::other`] is serialized (to the `bw` backend,
/// to the cache) and read by the UI, so a modelled key would appear twice --
/// exactly the duplicate `VaultItem::other`'s own doc forbids -- and a
/// base64 blob would be handed to callers as if it were a value. Keeping it
/// on the decryption record instead means the read side is unchanged and the
/// write side is *told*, in the same voice it is already told which in-place
/// values are still ciphertext.
///
/// # The paths are `sync`'s own spellings
///
/// [`DecryptFailure::field`]'s, exactly -- `card.number`,
/// `fields[2].value`, `login.uris[0].uri`. `every_modelled_path_is_spelled_the_same_on_both_sides`
/// is what makes a rename on one side fail.
#[derive(Clone, Default)]
pub struct Retained {
    /// Path -> the ciphertext exactly as the server sent it.
    ciphertext: std::collections::BTreeMap<String, String>,
    /// Elements of `fields` / `login.uris` that were not JSON objects, with
    /// the index they arrived at. The mappers cannot model them and used to
    /// drop them, which destroyed them on the next write.
    raw: Vec<(String, usize, serde_json::Value)>,
    /// How long `fields` / `login.uris` were on the wire, so the write path
    /// can tell whether the caller's edit still lines up index-for-index with
    /// what was recorded.
    lengths: std::collections::BTreeMap<String, usize>,
}

impl Retained {
    /// The server's own ciphertext for `path`, if it did not decrypt.
    pub(crate) fn ciphertext(&self, path: &str) -> Option<&str> {
        self.ciphertext.get(path).map(String::as_str)
    }

    /// The non-object elements recorded for `array`, in wire order.
    pub(crate) fn raw_elements(&self, array: &str) -> Vec<(usize, &serde_json::Value)> {
        self.raw.iter().filter(|(a, _, _)| a == array).map(|(_, i, v)| (*i, v)).collect()
    }

    /// How long `array` was on the wire, if this record saw it at all.
    pub(crate) fn recorded_len(&self, array: &str) -> Option<usize> {
        self.lengths.get(array).copied()
    }
}

/// Paths and counts only. A ciphertext is not a secret -- [`EncString`]'s own
/// `Display` prints the wire form -- but nothing is served by printing one,
/// and this type's whole contents would otherwise land in the sync warning
/// `crate::rest::backend` logs.
impl std::fmt::Debug for Retained {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Retained")
            .field("still_encrypted", &self.ciphertext.keys().collect::<Vec<_>>())
            .field("raw_elements", &self.raw.iter().map(|(a, i, _)| (a, i)).collect::<Vec<_>>())
            .finish()
    }
}

/// One cipher's decryption, as it happens: the failures that will join the
/// sync's list, and the [`Retained`] that will ride the item to the write
/// path.
///
/// A struct rather than the `FnMut` closure the mappers used to take, because
/// there are now two things to record -- a failure and a dropped array
/// element -- and two closures would each want `&mut` to the same state.
struct Recorder {
    cipher_id: String,
    failures: Vec<DecryptFailure>,
    retained: Retained,
}

impl Recorder {
    fn new(cipher_id: String) -> Self {
        Self { cipher_id, failures: Vec::new(), retained: Retained::default() }
    }

    /// Records that `field` did not decrypt, and keeps the `ciphertext` that
    /// did not -- the two halves of the same fact.
    fn fail(&mut self, field: &str, why: CryptoError, ciphertext: &str) {
        self.failures.push(DecryptFailure {
            cipher_id: self.cipher_id.clone(),
            field: field.to_string(),
            why,
        });
        self.retained.ciphertext.insert(field.to_string(), ciphertext.to_string());
    }

    /// Keeps an array element the mappers cannot model.
    fn keep_raw(&mut self, array: &str, index: usize, value: &serde_json::Value) {
        self.retained.raw.push((array.to_string(), index, value.clone()));
    }

    /// Records how long an array was on the wire.
    fn array_len(&mut self, array: &str, len: usize) {
        self.retained.lengths.insert(array.to_string(), len);
    }
}

impl DecryptedItem {
    /// An item this crate composed itself, rather than one that came back from
    /// a server.
    ///
    /// Its catch-all holds nothing this mapper ever decrypted, so nothing in
    /// it is stale ciphertext and every in-place value is plaintext. That is
    /// also the **safe default** for the write path: with an empty record,
    /// [`crate::rest::write`] encrypts, and the worst a mistake here can do is
    /// double-wrap a value the user can see and fix -- never send one in the
    /// clear.
    pub fn newly_composed(item: VaultItem) -> Self {
        Self { item, retained: Retained::default() }
    }

    /// **This cipher's decryption record, carrying an edited copy of the
    /// item.**
    ///
    /// The write path needs both halves of a [`DecryptedItem`], but the
    /// [`crate::vault_backend::VaultBackend`] trait speaks bare
    /// [`VaultItem`]s: a caller reads an item, edits it, and hands back a
    /// `VaultItem` with the record gone. Re-deriving the record is what this
    /// is for -- the backend finds the *same cipher* in a fresh sync and asks
    /// it to carry the caller's edit.
    ///
    /// **Which fields are still ciphertext is a property of the cipher, not
    /// of the edit.** `login.uri` and `passwordHistory[].password` are
    /// decrypted in place inside [`VaultItem::other`] (see the module docs),
    /// and a caller editing a username does not touch either. So the record
    /// this cipher carried a moment ago is the record its edited copy needs.
    ///
    /// # Two moments, and why they no longer have to agree
    ///
    /// That paragraph is true of the *cipher* and was not true of the two
    /// things this call used to put together. The record comes from the sync
    /// just performed; `item` comes from whenever the caller read it. If
    /// `login.uri` decrypted then -- so the caller's `other["uri"]` holds
    /// **plaintext** -- but fails now (the item was re-keyed by another
    /// client, or its `cipher.key` rotated), the fresh record says "still
    /// encrypted" while the stale JSON holds a plaintext URI. The write path
    /// used to answer that by skipping the encryption and sending what was
    /// there: the user's URI, `PUT` to the server in the clear.
    ///
    /// [`Retained`] closes that by carrying the *ciphertext itself* rather
    /// than only the path. The write path no longer trusts the caller's JSON
    /// for a path the record names -- it overwrites it with the ciphertext
    /// recorded in the same moment as the record. Record and value are one
    /// object from one sync, so there is no pair left to disagree.
    ///
    /// The direction this can still be wrong in is the safe one, and it is the
    /// same one [`Self::newly_composed`] documents: a record naming a path
    /// whose value the caller has since edited leaves a value the user can see
    /// and re-save, while the record being *empty* -- which is what a bare
    /// `newly_composed` would give -- encrypts, and encryption is never the
    /// leaking direction.
    #[must_use]
    pub fn carrying(&self, item: VaultItem) -> Self {
        Self { item, retained: self.retained.clone() }
    }

    /// What the server sent, for everything the [`VaultItem`] cannot hold.
    pub(crate) fn retained(&self) -> &Retained {
        &self.retained
    }
}

/// Delegated so that a caller reading an item off a decrypted vault writes
/// `item.name` and not `item.item.name`. Deliberately read-only: there is no
/// `DerefMut`, because handing out `&mut VaultItem` through a wrapper whose
/// whole purpose is to describe that item's contents invites the two drifting
/// apart silently.
impl std::ops::Deref for DecryptedItem {
    type Target = VaultItem;
    fn deref(&self) -> &VaultItem {
        &self.item
    }
}

/// Counts and field names only, for [`DecryptedVault`]'s reason: the item
/// itself hand-writes a `Debug` that elides its secrets, and the path list is
/// names -- never a ciphertext, never a plaintext.
impl std::fmt::Debug for DecryptedItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecryptedItem")
            .field("item", &self.item)
            .field("retained", &self.retained)
            .finish()
    }
}

/// A whole sync, decrypted.
///
/// # What is deliberately not mapped
///
/// Named here rather than discovered later, because an unmapped field is a
/// field the user loses on the first write this crate ever does:
///
/// * **Attachments.** `attachments[].fileName` is an `EncString` and each
///   attachment has its own `key`. They ride [`VaultItem::other`] encrypted.
///   Downloading an attachment is not in this read path, and decrypting a
///   filename this crate cannot then fetch would be decoration. **A write
///   path must handle this before it round-trips an item with attachments.**
/// * **`login.fido2Credentials`.** Passkeys, with several encrypted fields
///   of their own. Carried encrypted: [`crate::passkey`] opens one when it
///   is to be signed in with, and nothing else needs what is in it.
/// * **Collections and organisation membership beyond the key.** The app has
///   no concept of a collection.
/// * **Sends**, explicitly out of scope.
///
/// Everything else on the wire is either mapped into a typed field or ridden
/// through [`VaultItem::other`] byte-for-byte.
pub struct DecryptedVault {
    pub items: Vec<DecryptedItem>,
    pub folders: Vec<Folder>,
    /// Empty on a healthy sync. Non-empty means some field of some item is
    /// missing from `items` and the caller should say so rather than pretend
    /// the vault is complete.
    pub failures: Vec<DecryptFailure>,
}

/// Hand-written: [`VaultItem`] and [`Folder`] carry secrets and refuse a
/// derived `Debug` themselves, but printing a whole vault's worth of them is
/// not something any log line should do even redacted. Counts only.
impl std::fmt::Debug for DecryptedVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecryptedVault")
            .field("items", &self.items.len())
            .field("folders", &self.folders.len())
            .field("failures", &self.failures)
            .finish()
    }
}

// ---- the keys ---------------------------------------------------------------

/// Every key a sync's ciphers might need, worked out once.
///
/// Built rather than looked up per cipher because the RSA unwrap of an
/// organisation key is the single most expensive operation in this file, and
/// a vault with a thousand ciphers in one organisation would otherwise do it
/// a thousand times.
pub struct VaultKeys {
    user: SymmetricKey,
    /// `(organisation id, its key)`. A `Vec` rather than a map: a user is in
    /// a handful of organisations at most, and a linear scan over four
    /// entries is not worth a hash.
    orgs: Vec<(String, SymmetricKey)>,
}

/// Hand-written for the reason every key type in this crate hand-writes one.
impl std::fmt::Debug for VaultKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultKeys")
            .field("user", &"<redacted>")
            .field("organisations", &self.orgs.len())
            .finish()
    }
}

impl Organization {
    /// Whether this account owns the organisation: NodeWarden's `role`, when
    /// it sent one, else the official `type == 0`.
    #[must_use]
    pub fn is_owner(&self) -> bool {
        match self.role.as_deref() {
            Some(role) => role.eq_ignore_ascii_case("owner"),
            None => self.kind == Some(0),
        }
    }
}

impl Profile {
    /// NodeWarden's server administrator. Only they may mint a registration
    /// code; see [`Self::role`].
    #[must_use]
    pub fn is_server_admin(&self) -> bool {
        self.role.as_deref().is_some_and(|role| role.eq_ignore_ascii_case("admin"))
    }
}

impl VaultKeys {
    /// Unwraps the user key, and every organisation key reachable from it.
    ///
    /// # An organisation that cannot be unwrapped is skipped, not fatal
    ///
    /// The user key is fatal: without it there is no vault. An organisation
    /// key is not -- a member whose RSA key does not open one organisation
    /// can still read every personal item and every *other* organisation, and
    /// failing the whole sync would hide all of them. The ciphers of the
    /// skipped organisation then fail per field, and say so, which is the
    /// behaviour this module already has for a bad field.
    pub fn unwrap_from(
        master_key: &MasterKey,
        profile: &Profile,
    ) -> Result<(Self, Vec<DecryptFailure>), CryptoError> {
        let Some(protected) = profile.key.as_deref() else {
            return Err(CryptoError::Malformed("the profile carries no protected user key"));
        };
        let user = unwrap_user_key(&master_key.stretch(), &protected.parse::<EncString>()?)?;

        let mut failures = Vec::new();
        let mut orgs = Vec::new();
        if !profile.organizations.is_empty() {
            // The private key is only needed if there is an organisation to
            // use it on, so an account without one is not held to having a
            // readable RSA key it never uses.
            match private_key_der(&user, profile) {
                Ok(der) => {
                    for org in &profile.organizations {
                        match unwrap_one_org(&der, org) {
                            Ok(key) => orgs.push((org.id.clone(), key)),
                            Err(why) => failures.push(DecryptFailure {
                                cipher_id: org.id.clone(),
                                field: "organizations[].key".to_string(),
                                why,
                            }),
                        }
                    }
                }
                Err(why) => failures.push(DecryptFailure {
                    cipher_id: String::new(),
                    field: "profile.privateKey".to_string(),
                    why,
                }),
            }
        }
        Ok((Self { user, orgs }, failures))
    }

    /// The user key itself.
    ///
    /// **Only for values that are always wrapped under the user key and never
    /// under an organisation's or a cipher's own** -- which, of everything
    /// this crate writes, is exactly a folder's `name`. Folders are personal
    /// on Bitwarden: there is no organisation folder, so there is no
    /// `organizationId` to resolve and [`Self::owner_of`] has nothing to
    /// choose between.
    ///
    /// `pub(crate)` and not `pub`, and it hands out a borrow rather than a
    /// copy: [`crate::rest::write`] needs it to encrypt a folder name, and
    /// nothing outside this crate has any business holding the user key.
    /// Reaching for this to encrypt a *cipher* field would be a bug -- use
    /// [`CipherKeys::for_cipher`], which is the thing that knows the answer
    /// can be one of three keys.
    pub(crate) fn user(&self) -> &SymmetricKey {
        &self.user
    }

    /// One organisation's key, by id, or `None` when this account holds no
    /// key for it -- either it is in no such organisation, or that one key
    /// failed to unwrap and was skipped (see [`Self::unwrap_from`]).
    ///
    /// **Its own method rather than making [`Self::owner_of`] visible**, and
    /// the difference is the whole point. `owner_of(None)` is the user key,
    /// so a caller holding that function can reach the user key by passing
    /// nothing -- which is exactly what [`Self::user`]'s doc spends a
    /// paragraph restricting. This one cannot: there is no id that means
    /// "personal", so no caller of it can decrypt a personal item by
    /// accident.
    ///
    /// `pub(crate)`, for [`crate::rest::organizations`], which needs it for
    /// the one value in the directory that is ciphertext -- a collection's
    /// name. Nothing else in this crate should want it: a cipher's key is
    /// [`CipherKeys::for_cipher`]'s answer, and that is one of three keys
    /// rather than this one.
    pub(crate) fn organization(&self, id: &str) -> Option<&SymmetricKey> {
        self.owner_of(Some(id))
    }

    /// These keys with one organisation's added (or replaced). For the sharing
    /// engine's first share: the org it just created is in no profile yet.
    #[must_use]
    pub(crate) fn with_organization(&self, id: &str, key: SymmetricKey) -> VaultKeys {
        let mut orgs: Vec<(String, SymmetricKey)> =
            self.orgs.iter().filter(|(known, _)| known != id).cloned().collect();
        orgs.push((id.to_string(), key));
        VaultKeys { user: self.user.clone(), orgs }
    }

    /// The key a cipher's *own* key is wrapped under, or that its fields are
    /// wrapped under when it has none.
    pub(crate) fn owner_of(&self, organization_id: Option<&str>) -> Option<&SymmetricKey> {
        match organization_id {
            None => Some(&self.user),
            Some(id) => self.orgs.iter().find(|(known, _)| known == id).map(|(_, key)| key),
        }
    }
}

/// The RSA private key's DER, decrypted under the user key.
/// `pub(crate)` for the sharing engine, which derives the account's own
/// public key from it.
pub(crate) fn private_key_der(
    user: &SymmetricKey,
    profile: &Profile,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let Some(wrapped) = profile.private_key.as_deref() else {
        return Err(CryptoError::Malformed("the profile carries no private key"));
    };
    decrypt(user, &wrapped.parse::<EncString>()?)
}

/// One organisation key, RSA-unwrapped -- from `key`, or from
/// `encryptedOrgKey` when `key` is not an org key at all.
///
/// **Two fields, tried in order, and the order is the contract.** See
/// [`Organization::encrypted_org_key`] for the measurement behind the second:
/// on NodeWarden, `key` holds the organisation's *public* key, so a client
/// that reads only that field cannot open a single organisation item on this
/// owner's own server. `key` is still first and still wins whenever it
/// parses and unwraps, so no server that spells the field correctly is
/// affected by the fallback existing.
///
/// The error returned when both fail is the **first** one, not the second.
/// `key` is the field every implementation is supposed to carry, so its
/// failure is the diagnosis; reporting the fallback's would tell a reader
/// about a field their server may never have sent.
fn unwrap_one_org(der: &[u8], org: &Organization) -> Result<SymmetricKey, CryptoError> {
    let first = match org.key.as_deref() {
        Some(wrapped) => wrapped
            .parse::<EncString>()
            .and_then(|enc| unwrap_org_key(der, &enc)),
        None => Err(CryptoError::Malformed("the organisation carries no key")),
    };
    let Err(why) = first else {
        return first;
    };
    match org.encrypted_org_key.as_deref() {
        Some(wrapped) => wrapped
            .parse::<EncString>()
            .and_then(|enc| unwrap_org_key(der, &enc))
            // The first field's error, deliberately -- see the doc above.
            .map_err(|_| why),
        None => Err(why),
    }
}

/// The key one cipher's fields actually decrypt under.
///
/// A newtype over a borrowed-or-owned key rather than a bare reference,
/// because a per-cipher key is *created* here and lives only as long as the
/// cipher is being mapped.
pub(crate) enum CipherKeys<'k> {
    Shared(&'k SymmetricKey),
    Own(SymmetricKey),
}

impl CipherKeys<'_> {
    pub(crate) fn key(&self) -> &SymmetricKey {
        match self {
            Self::Shared(key) => key,
            Self::Own(key) => key,
        }
    }

    /// Works out which key a cipher's fields are under. See the module docs'
    /// step 5 for why this exists and what ignoring it would cost.
    pub(crate) fn for_cipher<'k>(
        keys: &'k VaultKeys,
        cipher: &Object,
    ) -> Result<CipherKeys<'k>, CryptoError> {
        let org = cipher.get("organizationId").and_then(|v| v.as_str());
        let Some(owner) = keys.owner_of(org) else {
            return Err(CryptoError::Malformed("no key for this cipher's organisation"));
        };
        match cipher.get("key").and_then(|v| v.as_str()) {
            // `unwrap_user_key` is named for its commonest caller but is
            // exactly the operation wanted here: decrypt, then split 64 bytes
            // into an encryption key and a MAC key. A per-cipher key has the
            // same shape as a user key because it is the same kind of thing.
            Some(wrapped) => {
                Ok(CipherKeys::Own(unwrap_user_key(owner, &wrapped.parse::<EncString>()?)?))
            }
            None => Ok(CipherKeys::Shared(owner)),
        }
    }
}

// ---- the mapping ------------------------------------------------------------

/// Decrypts a whole sync into the app's shapes.
pub fn decrypt_vault(
    response: &SyncResponse,
    master_key: &MasterKey,
) -> Result<DecryptedVault, CryptoError> {
    let Some(profile) = response.profile.as_ref() else {
        return Err(CryptoError::Malformed("the sync payload carries no profile"));
    };
    let (keys, mut failures) = VaultKeys::unwrap_from(master_key, profile)?;

    let mut items = Vec::with_capacity(response.ciphers.len());
    for raw in &response.ciphers {
        if let Some(item) = map_cipher(raw, &keys, &mut failures) {
            items.push(item);
        }
    }

    let mut folders = Vec::with_capacity(response.folders.len());
    for raw in &response.folders {
        if let Some(folder) = map_folder(raw, &keys.user, &mut failures) {
            folders.push(folder);
        }
    }

    Ok(DecryptedVault { items, folders, failures })
}

/// **One cipher, decrypted on its own** -- the write endpoints' answer.
///
/// `POST /api/ciphers` and `PUT /api/ciphers/{id}` reply with the server's own
/// copy of the cipher they just wrote, still encrypted and carrying the `id`
/// and the freshly bumped `revisionDate`. That answer is the *only* place a
/// caller learns a created item's id, and the only non-stale `revisionDate`
/// after an edit (see [`crate::vault_bridge::VaultBridge::update_item`] on
/// what holding a stale one costs). Decrypting it here is what lets a write
/// return the item without a second `GET /api/sync` behind it.
///
/// Returns `None` on the same terms as the whole-sync path: a value that is
/// not a JSON object, or one with no `id`. The failures are returned rather
/// than pushed into a caller's list, because a single cipher has no vault to
/// belong to.
pub fn decrypt_cipher(
    raw: &serde_json::Value,
    keys: &VaultKeys,
) -> Option<(DecryptedItem, Vec<DecryptFailure>)> {
    let mut failures = Vec::new();
    let item = map_cipher(raw, keys, &mut failures)?;
    Some((item, failures))
}

/// **One folder, decrypted on its own** -- the folder write endpoints' answer.
///
/// `POST /api/folders` and `PUT /api/folders/{id}` reply with the server's own
/// copy of the folder they just wrote: the `id` it assigned (the only place a
/// created folder's id exists), its `revisionDate`, and the `name` still
/// encrypted under the user key. This is [`decrypt_cipher`]'s counterpart for
/// them, and it exists for the same two reasons -- a caller learns the id
/// without a second `GET /api/sync`, and the answer is *read* rather than
/// assumed.
///
/// It goes through the same [`map_folder`] the whole-sync path uses, so a
/// written folder and a synced one cannot be decrypted two different ways.
///
/// Returns `None` for a value that is not a JSON object or has no `id`, on
/// exactly [`decrypt_cipher`]'s terms. The failures are returned rather than
/// pushed into a caller's list, because a single folder has no vault to
/// belong to.
pub fn decrypt_folder(
    raw: &serde_json::Value,
    keys: &VaultKeys,
) -> Option<(Folder, Vec<DecryptFailure>)> {
    let mut failures = Vec::new();
    let folder = map_folder(raw, &keys.user, &mut failures)?;
    Some((folder, failures))
}

/// One cipher.
///
/// Returns `None` only for a cipher that is not a JSON object or has no `id`
/// -- there is nothing to produce, and an item with a synthesised id would be
/// an item this app could later write back over the wrong record.
fn map_cipher(
    raw: &serde_json::Value,
    keys: &VaultKeys,
    failures: &mut Vec<DecryptFailure>,
) -> Option<DecryptedItem> {
    let cipher = raw.as_object()?;
    let id = cipher.get("id").and_then(|v| v.as_str())?.to_string();

    let cipher_keys = match CipherKeys::for_cipher(keys, cipher) {
        Ok(k) => k,
        Err(why) => {
            failures.push(DecryptFailure { cipher_id: id, field: "key".to_string(), why });
            return None;
        }
    };
    let key = cipher_keys.key();
    // This cipher's own failures, collected locally before they join the
    // sync's list -- because they are also the answer to "which of this
    // item's values are still ciphertext", which is what [`DecryptedItem`]
    // carries to the write path. One record, read two ways; see
    // [`Retained`] on why that is the same fact rather than a second
    // bookkeeping structure.
    let rec = &mut Recorder::new(id.clone());

    // `VaultItem::name` is a plain `String` and not `Zeroizing`, which is the
    // shape the rest of the app already has: a name is what is on screen in
    // the list, in the tray and in the overlay. The decryption still happens
    // into a wiped buffer and only the copy that has to live in the struct
    // outlives it.
    let name =
        text(key, cipher.get("name"), "name", rec).map(|n| n.to_string()).unwrap_or_default();
    let notes = text(key, cipher.get("notes"), "notes", rec);

    let fields = cipher
        .get("fields")
        .and_then(|v| v.as_array())
        .map(|list| map_array(list, "fields", rec, |raw, i, rec| map_field(key, raw, i, rec)))
        .unwrap_or_default();

    let login = cipher.get("login").and_then(|v| v.as_object()).map(|o| map_login(key, o, rec));
    let card = cipher.get("card").and_then(|v| v.as_object()).map(|o| map_card(key, o, rec));
    let identity =
        cipher.get("identity").and_then(|v| v.as_object()).map(|o| map_identity(key, o, rec));
    let ssh_key =
        cipher.get("sshKey").and_then(|v| v.as_object()).map(|o| map_ssh_key(key, o, rec));

    let item_type = cipher.get("type").and_then(serde_json::Value::as_i64);
    let folder_id =
        cipher.get("folderId").and_then(|v| v.as_str()).map(std::string::ToString::to_string);
    let favorite = cipher.get("favorite").and_then(serde_json::Value::as_bool).unwrap_or(false);

    let mut other = cipher.clone();
    for modelled in MODELLED_TOP_LEVEL_KEYS {
        other.remove(*modelled);
    }
    strip_null_type_objects(&mut other);
    decrypt_password_history(key, &mut other, rec);

    let retained = std::mem::take(&mut rec.retained);
    failures.append(&mut rec.failures);

    Some(DecryptedItem {
        item: VaultItem {
            id,
            name,
            fields,
            login,
            card,
            identity,
            ssh_key,
            notes,
            item_type,
            folder_id,
            favorite,
            other,
        },
        retained,
    })
}

/// Maps one wire array, keeping the elements the mapper cannot model.
///
/// `map_field` and `map_uri` both return `None` for an element that is not a
/// JSON object. Those used to be dropped by a `filter_map`, and since the
/// write path rebuilds both arrays wholesale from the model, dropped meant
/// **destroyed on the next write** -- the Critical one class narrower. They
/// are recorded with the index they arrived at instead, and
/// [`crate::rest::write`] splices them back.
///
/// The wire length is recorded too, so the write path can tell whether the
/// caller's edited array still lines up index-for-index with this one.
fn map_array<T>(
    list: &[serde_json::Value],
    array: &str,
    rec: &mut Recorder,
    mut map: impl FnMut(&serde_json::Value, usize, &mut Recorder) -> Option<T>,
) -> Vec<T> {
    rec.array_len(array, list.len());
    let mut out = Vec::with_capacity(list.len());
    for (i, raw) in list.iter().enumerate() {
        match map(raw, i, rec) {
            Some(mapped) => out.push(mapped),
            None => rec.keep_raw(array, i, raw),
        }
    }
    out
}

/// The top-level keys [`VaultItem`] models as typed fields, and which
/// therefore must **not** also appear in its catch-all.
///
/// A duplicate would serialize twice and `bw` would take the last one, which
/// is the hazard `VaultItem::other`'s own doc records. Spelled as one list so
/// adding a modelled field and forgetting to remove it here is one edit
/// rather than two -- and `every_modelled_key_is_stripped_from_the_catch_all`
/// checks the list against the struct.
const MODELLED_TOP_LEVEL_KEYS: &[&str] =
    &["id", "name", "fields", "login", "card", "identity", "sshKey", "notes", "type", "folderId", "favorite"];

/// Drops the four `null` type objects `/api/sync` sends on every cipher.
///
/// `bw serve` sends only the one that applies, so carrying `"card": null` on
/// a login into the catch-all would make a REST-sourced item a different
/// shape from a CLI-sourced one for no information at all. Only `null` is
/// dropped: a `"card": {...}` on an item that also has a login is data, and
/// would survive (through the typed field).
fn strip_null_type_objects(other: &mut Object) {
    for key in ["login", "card", "identity", "sshKey", "secureNote"] {
        if other.get(key).is_some_and(serde_json::Value::is_null) {
            other.remove(key);
        }
    }
}

/// Decrypts `passwordHistory[].password` in place.
///
/// # The one recorded zeroize exception in this file
///
/// A historical password is a secret, and this is the only decrypted secret
/// that lands in a `serde_json::Value` -- an ordinary `String`, freed
/// unwiped -- rather than in a `Zeroizing<String>`. It is done anyway, and
/// the alternative is worse in a way worth being explicit about: leaving it
/// encrypted means [`crate::vault_bridge::password_history`] hands the detail
/// pane a base64 blob and calls it the user's previous password. A wrong
/// secret shown as a right one is a worse failure than a right one in a page
/// that is not wiped -- and the same page already holds every other value on
/// its way out of ureq's response buffer, which `vault_bridge` records as a
/// pre-existing, unfixable-here exception.
///
/// `lastUsedDate` is plaintext on this wire and is left exactly as it
/// arrived.
fn decrypt_password_history(
    key: &SymmetricKey,
    other: &mut Object,
    rec: &mut Recorder,
) {
    let Some(entries) = other.get_mut("passwordHistory").and_then(|v| v.as_array_mut()) else {
        return;
    };
    for (i, entry) in entries.iter_mut().enumerate() {
        let Some(object) = entry.as_object_mut() else { continue };
        let Some(cipher_text) = object.get("password").and_then(|v| v.as_str()) else { continue };
        match plaintext(key, cipher_text) {
            Ok(plain) => {
                object.insert("password".to_string(), serde_json::Value::String(plain.to_string()));
            }
            Err(why) => rec.fail(&format!("passwordHistory[{i}].password"), why, cipher_text),
        }
    }
}

/// One custom field. `type` and anything else ride [`VaultField::other`].
fn map_field(
    key: &SymmetricKey,
    raw: &serde_json::Value,
    index: usize,
    rec: &mut Recorder,
) -> Option<VaultField> {
    let field = raw.as_object()?;
    // The label is encrypted too, which is the thing most easily forgotten:
    // a user's custom field is called "Recovery code", and that is data.
    let name = text(key, field.get("name"), &format!("fields[{index}].name"), rec);
    let value = text(key, field.get("value"), &format!("fields[{index}].value"), rec);
    let mut other = field.clone();
    other.remove("name");
    other.remove("value");
    Some(VaultField { name: name.map(|n| n.to_string()), value, other })
}

fn map_login(
    key: &SymmetricKey,
    login: &Object,
    rec: &mut Recorder,
) -> LoginData {
    let uris = login
        .get("uris")
        .and_then(|v| v.as_array())
        .map(|list| map_array(list, "login.uris", rec, |raw, i, rec| map_uri(key, raw, i, rec)))
        .unwrap_or_default();

    let mut other = login.clone();
    for modelled in ["username", "password", "totp", "uris"] {
        other.remove(modelled);
    }
    // `login.uri` is the API's back-compat duplicate of `uris[0].uri` and is
    // encrypted like the rest. Decrypted in place so the two do not disagree;
    // it stays on the catch-all because `LoginData` does not model it.
    if let Some(text) = other.get("uri").and_then(|v| v.as_str()) {
        match plaintext(key, text) {
            Ok(plain) => {
                other.insert("uri".to_string(), serde_json::Value::String(plain.to_string()));
            }
            Err(why) => rec.fail("login.uri", why, text),
        }
    }

    LoginData {
        username: text(key, login.get("username"), "login.username", rec).map(|u| u.to_string()),
        password: text(key, login.get("password"), "login.password", rec),
        totp: text(key, login.get("totp"), "login.totp", rec),
        uris,
        other,
    }
}

fn map_uri(
    key: &SymmetricKey,
    raw: &serde_json::Value,
    index: usize,
    rec: &mut Recorder,
) -> Option<UriEntry> {
    let entry = raw.as_object()?;
    let uri = text(key, entry.get("uri"), &format!("login.uris[{index}].uri"), rec);
    let mut other = entry.clone();
    other.remove("uri");
    Some(UriEntry { uri: uri.map(|u| u.to_string()), other })
}

fn map_card(key: &SymmetricKey, card: &Object, rec: &mut Recorder) -> CardData {
    let mut other = card.clone();
    for modelled in ["cardholderName", "brand", "number", "expMonth", "expYear", "code"] {
        other.remove(modelled);
    }
    CardData {
        cardholder_name: text(key, card.get("cardholderName"), "card.cardholderName", rec)
            .map(|v| v.to_string()),
        brand: text(key, card.get("brand"), "card.brand", rec).map(|v| v.to_string()),
        number: text(key, card.get("number"), "card.number", rec),
        exp_month: text(key, card.get("expMonth"), "card.expMonth", rec).map(|v| v.to_string()),
        exp_year: text(key, card.get("expYear"), "card.expYear", rec).map(|v| v.to_string()),
        code: text(key, card.get("code"), "card.code", rec),
        other,
    }
}

/// The eighteen identity fields.
///
/// A macro would be shorter and is not used: this is the one place where the
/// wire name and the struct field have to line up eighteen times, and a
/// reader checking that `postalCode` goes to `postal_code` should be able to
/// see it rather than expand a macro in their head.
fn map_identity(
    key: &SymmetricKey,
    id: &Object,
    rec: &mut Recorder,
) -> IdentityData {
    let mut get = |wire: &str| {
        text(key, id.get(wire), &format!("identity.{wire}"), rec).map(|v| v.to_string())
    };
    let mapped = IdentityData {
        title: get("title"),
        first_name: get("firstName"),
        middle_name: get("middleName"),
        last_name: get("lastName"),
        address1: get("address1"),
        address2: get("address2"),
        address3: get("address3"),
        city: get("city"),
        state: get("state"),
        postal_code: get("postalCode"),
        country: get("country"),
        company: get("company"),
        email: get("email"),
        phone: get("phone"),
        ssn: get("ssn"),
        username: get("username"),
        passport_number: get("passportNumber"),
        license_number: get("licenseNumber"),
        other: Object::new(),
    };
    let mut other = id.clone();
    for modelled in IDENTITY_WIRE_KEYS {
        other.remove(*modelled);
    }
    IdentityData { other, ..mapped }
}

/// The wire names of every field [`IdentityData`] models, so the catch-all
/// does not duplicate them. Checked against the struct by
/// `every_identity_field_is_mapped_and_stripped`.
const IDENTITY_WIRE_KEYS: &[&str] = &[
    "title",
    "firstName",
    "middleName",
    "lastName",
    "address1",
    "address2",
    "address3",
    "city",
    "state",
    "postalCode",
    "country",
    "company",
    "email",
    "phone",
    "ssn",
    "username",
    "passportNumber",
    "licenseNumber",
];

fn map_ssh_key(
    key: &SymmetricKey,
    ssh: &Object,
    rec: &mut Recorder,
) -> SshKeyData {
    let mut other = ssh.clone();
    for modelled in ["privateKey", "publicKey", "keyFingerprint"] {
        other.remove(modelled);
    }
    SshKeyData {
        private_key: text(key, ssh.get("privateKey"), "sshKey.privateKey", rec),
        public_key: text(key, ssh.get("publicKey"), "sshKey.publicKey", rec).map(|v| v.to_string()),
        key_fingerprint: text(key, ssh.get("keyFingerprint"), "sshKey.keyFingerprint", rec)
            .map(|v| v.to_string()),
        other,
    }
}

/// One folder. Only the name is encrypted.
fn map_folder(
    raw: &serde_json::Value,
    user: &SymmetricKey,
    failures: &mut Vec<DecryptFailure>,
) -> Option<Folder> {
    let folder = raw.as_object()?;
    let id = folder.get("id").and_then(|v| v.as_str())?.to_string();
    // A folder has one encrypted field and no write path that lays fields
    // over retained JSON -- a rename sends the name the user typed -- so the
    // recorder here is only the failure list, spelled through the same type.
    let rec = &mut Recorder::new(id.clone());
    let name = text(user, folder.get("name"), "name", rec).unwrap_or_default();
    failures.append(&mut rec.failures);
    let mut other = folder.clone();
    other.remove("id");
    other.remove("name");
    Some(Folder { id, name: name.to_string(), other })
}

// ---- the two primitives every mapper above is built from --------------------

/// Decrypts one optional JSON string field.
///
/// `None` in, `None` out -- an absent field and a `null` field are both
/// absent, which is what every `skip_serializing_if` on [`VaultItem`] already
/// assumes. A decryption failure is *also* `None`, but it is recorded first,
/// which is the difference between a field that is empty and one that is
/// broken.
fn text(
    key: &SymmetricKey,
    value: Option<&serde_json::Value>,
    field: &str,
    rec: &mut Recorder,
) -> Option<Zeroizing<String>> {
    let raw = value?.as_str()?;
    match plaintext(key, raw) {
        Ok(plain) => Some(plain),
        Err(why) => {
            // `raw` -- the ciphertext that did not open -- is kept as well as
            // the fact that it did not. It is the only copy of the user's
            // value left, and without it the write path removes the field and
            // the server forgets it. See [`Retained`].
            rec.fail(field, why, raw);
            None
        }
    }
}

/// Parse, decrypt, and interpret as UTF-8, wiping every intermediate.
///
/// Invalid UTF-8 after a MAC that verified is a corrupt store rather than an
/// attack -- the same reasoning [`CryptoError::Padding`] carries -- and it is
/// reported as `Malformed` rather than lossily replaced, because a password
/// with a replacement character in it is a password that will not work and
/// will not look wrong.
fn plaintext(key: &SymmetricKey, raw: &str) -> Result<Zeroizing<String>, CryptoError> {
    let bytes = decrypt(key, &raw.parse::<EncString>()?)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| CryptoError::Malformed("the plaintext is not UTF-8"))?;
    Ok(Zeroizing::new(text.to_string()))
}

/// `pub` for the same reason [`crate::rest::crypto::tests`] is, and with the
/// same limit: a sibling module's tests need a `VaultKeys` fixture, and the
/// alternative was a production constructor for one -- a `pub fn` that builds
/// a key set out of raw bytes, which is a wider door than a shared test
/// helper. No production item changed to allow this.
#[cfg(test)]
pub mod tests {
    pub use super::fixtures::*;
    use super::*;
    use crate::rest::crypto::master_key;
    use crate::rest::crypto::tests::{
        ORG_KEY_PRIVATE_PKCS8_DER, ORG_KEY_WRAPPED_OAEP_SHA1, base64, hex, key_from_64, seal,
    };
    use crate::rest::crypto::Kdf;

    /// A deterministic 64-byte symmetric key. Different `seed`s give
    /// different keys, which is all any fixture here needs.
    fn key(seed: u8) -> SymmetricKey {
        let mut bytes = [0u8; 64];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = seed.wrapping_mul(31).wrapping_add(u8::try_from(i % 251).expect("under 251"));
        }
        key_from_64(&bytes)
    }

    /// The 64 bytes behind [`key`], for sealing a key *as* a payload.
    fn key_bytes(seed: u8) -> [u8; 64] {
        let mut bytes = [0u8; 64];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = seed.wrapping_mul(31).wrapping_add(u8::try_from(i % 251).expect("under 251"));
        }
        bytes
    }

    /// Seals text. A thin wrapper so the fixtures below read as data rather
    /// than as byte handling.
    fn enc(key: &SymmetricKey, plain: &str) -> String {
        seal(key, plain.as_bytes())
    }

    /// A master key, the user key it protects, and the `profile.key` blob
    /// that ties the two together -- built through the real arrangement
    /// (stretch, then seal the 64 bytes) so a test can drive
    /// [`decrypt_vault`] from the top.
    fn account() -> (MasterKey, SymmetricKey, String) {
        let master =
            master_key(b"master", "fixture@example.invalid", Kdf::Pbkdf2 { iterations: 5000 })
                .expect("one iteration");
        let protected = seal(&master.stretch(), &key_bytes(1));
        (master, key(1), protected)
    }

    /// Control on the fixtures themselves. Without it every assertion below
    /// could be passing over ciphertext nothing can read, or over a "key"
    /// that opens everything.
    #[test]
    fn the_fixture_helpers_produce_something_only_the_right_key_opens() {
        let k = key(3);
        let sealed = enc(&k, "hello, world");
        assert!(sealed.starts_with("2."), "{sealed}");
        assert_eq!(*plaintext(&k, &sealed).expect("decrypts"), "hello, world");
        assert!(!sealed.contains("hello"), "the plaintext is in the wrapper: {sealed}");
        assert!(plaintext(&key(4), &sealed).is_err(), "a different key opened it");
    }

    /// A sync payload shaped like the real one: every key Vaultwarden's
    /// `cipherDetails` carries, including the four `null` type objects and
    /// the keys `bw serve` never sends.
    fn sync_fixture(k: &SymmetricKey, protected_user_key: &str) -> serde_json::Value {
        serde_json::json!({
            "object": "sync",
            "profile": { "key": protected_user_key, "privateKey": null, "organizations": [] },
            "folders": [{
                "id": "f1", "name": enc(k, "Work"), "object": "folder",
                "revisionDate": "2020-01-01T00:00:00.000000Z"
            }],
            "ciphers": [{
                "object": "cipherDetails",
                "id": "c1",
                "type": 1,
                "creationDate": "2020-01-01T00:00:00.000000Z",
                "revisionDate": "2021-01-01T00:00:00.000000Z",
                "deletedDate": null,
                "archivedDate": null,
                "reprompt": 1,
                "organizationId": null,
                "key": null,
                "attachments": null,
                "organizationUseTotp": true,
                "collectionIds": [],
                "name": enc(k, "Site"),
                "notes": enc(k, "a note"),
                "fields": [{
                    "name": enc(k, "Recovery code"),
                    "value": enc(k, "s3cret"),
                    "type": 1,
                    "linkedId": null
                }],
                "passwordHistory": [{
                    "password": enc(k, "old-pass"),
                    "lastUsedDate": "2020-06-01T00:00:00.000000Z"
                }],
                "login": {
                    "username": enc(k, "u@example.com"),
                    "password": enc(k, "p4ssw0rd"),
                    "totp": enc(k, "JBSWY3DPEHPK3PXP"),
                    "uri": enc(k, "https://example.com"),
                    "uris": [{ "uri": enc(k, "https://example.com"), "match": null }],
                    "fido2Credentials": [],
                    "passwordRevisionDate": null
                },
                "secureNote": null,
                "card": null,
                "identity": null,
                "sshKey": null,
                "folderId": "f1",
                "favorite": true,
                "edit": true,
                "viewPassword": true,
                "permissions": { "delete": true, "restore": true }
            }]
        })
    }

    fn vault_of(payload: serde_json::Value, master: &MasterKey) -> DecryptedVault {
        let response: SyncResponse = serde_json::from_value(payload).expect("the sync shape");
        decrypt_vault(&response, master).expect("the vault")
    }

    #[test]
    fn a_real_shaped_cipher_decrypts_into_every_modelled_field() {
        let (master, user, protected) = account();
        let vault = vault_of(sync_fixture(&user, &protected), &master);

        assert_eq!(vault.failures, Vec::new(), "a healthy payload produced failures");
        let item = &vault.items[0];
        assert_eq!(item.id, "c1");
        assert_eq!(item.name, "Site");
        assert_eq!(item.notes.as_deref().map(String::as_str), Some("a note"));
        assert_eq!(item.item_type, Some(1));
        assert_eq!(item.folder_id.as_deref(), Some("f1"));
        assert!(item.favorite);

        let login = item.login.as_ref().expect("a login object");
        assert_eq!(login.username.as_deref(), Some("u@example.com"));
        assert_eq!(login.password.as_deref().map(String::as_str), Some("p4ssw0rd"));
        assert_eq!(login.totp.as_deref().map(String::as_str), Some("JBSWY3DPEHPK3PXP"));
        assert_eq!(login.uris[0].uri.as_deref(), Some("https://example.com"));
        // `uris[].match` is unmodelled and must ride the entry's own catch-all.
        assert!(login.uris[0].other.contains_key("match"));
        // The API's back-compat duplicate is decrypted too, and stays put.
        assert_eq!(login.other["uri"], serde_json::json!("https://example.com"));

        // The custom field's LABEL is encrypted on this wire, which is the
        // half most easily forgotten.
        assert_eq!(item.fields[0].name.as_deref(), Some("Recovery code"));
        assert_eq!(item.fields[0].value.as_deref().map(String::as_str), Some("s3cret"));
        assert_eq!(item.fields[0].other["type"], serde_json::json!(1));

        assert_eq!(vault.folders[0].name, "Work");
        assert!(vault.folders[0].other.contains_key("revisionDate"));
    }

    /// The keys this app already reads out of `other` must be there and must
    /// mean what they meant over `bw serve`. Named one by one: an assertion
    /// that `other` is non-empty would pass on the wrong keys entirely.
    #[test]
    fn every_unmodelled_key_survives_onto_the_catch_all() {
        let (master, user, protected) = account();
        let vault = vault_of(sync_fixture(&user, &protected), &master);
        let item = &vault.items[0];

        for key in [
            "object",
            "creationDate",
            "revisionDate",
            "deletedDate",
            "archivedDate",
            "reprompt",
            "organizationId",
            "key",
            "attachments",
            "organizationUseTotp",
            "collectionIds",
            "passwordHistory",
            "edit",
            "viewPassword",
            "permissions",
        ] {
            assert!(item.other.contains_key(key), "{key} was dropped on the way through");
        }
        // The app's existing readers of `other` still work on a REST item --
        // which is the whole point of routing them through `other` at all.
        assert!(crate::vault_bridge::reprompt_protected(item));
        assert_eq!(crate::vault_bridge::deleted_date(item), None);
        let history = crate::vault_bridge::password_history(item);
        assert_eq!(history.len(), 1);
        assert_eq!(*history[0].password, "old-pass");
        assert_eq!(history[0].last_used_date.as_deref(), Some("2020-06-01T00:00:00.000000Z"));
    }

    /// A modelled field must appear once, not twice. A key left on the
    /// catch-all *and* in a typed field serializes twice, and `bw` takes the
    /// last one -- the hazard [`VaultItem::other`]'s own doc records.
    #[test]
    fn no_modelled_key_is_duplicated_onto_the_catch_all() {
        let (master, user, protected) = account();
        let vault = vault_of(sync_fixture(&user, &protected), &master);
        let item = &vault.items[0];

        for key in MODELLED_TOP_LEVEL_KEYS {
            assert!(!item.other.contains_key(*key), "{key} is both modelled and on the catch-all");
        }
        for key in ["username", "password", "totp", "uris"] {
            let login = item.login.as_ref().expect("a login");
            assert!(!login.other.contains_key(key), "login.{key} is duplicated");
        }
        // Serializing must not emit a duplicate JSON key either, which is the
        // failure the check above exists to prevent rather than describe.
        // `serde_json`'s object is a map, so a duplicate would appear as one
        // key too many rather than as invalid JSON: the round trip is what
        // catches it.
        let text = serde_json::to_string(&item.item).expect("serializes");
        let back: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(back["name"], serde_json::json!("Site"));
        assert_eq!(back["notes"], serde_json::json!("a note"));
        assert_eq!(back["fields"][0]["name"], serde_json::json!("Recovery code"));
    }

    /// A decrypted item must round-trip through serde unchanged, exactly as
    /// `vault_bridge`'s own capture test demands of a CLI-sourced one. This
    /// is the assertion that a dropped key would fail.
    #[test]
    fn a_decrypted_item_round_trips_through_serde_unchanged() {
        let (master, user, protected) = account();
        let vault = vault_of(sync_fixture(&user, &protected), &master);
        let before = serde_json::to_value(&vault.items[0].item).expect("serializes");
        let again: VaultItem = serde_json::from_value(before.clone()).expect("deserializes");
        assert_eq!(before, serde_json::to_value(&again).expect("serializes"));

        // The live control `vault_bridge`'s capture test uses: name the
        // unmodelled keys, so "everything survived" means something.
        let object = before.as_object().expect("an object");
        for key in ["object", "creationDate", "revisionDate", "reprompt", "passwordHistory"] {
            assert!(object.contains_key(key), "{key} did not reach the serialized form");
        }
    }

    /// The `null` type objects the API sends and the CLI does not. They must
    /// not reach `other`, or a REST item and a CLI item of the same content
    /// are different shapes.
    #[test]
    fn the_apis_null_type_objects_do_not_reach_the_catch_all() {
        let (master, user, protected) = account();
        let vault = vault_of(sync_fixture(&user, &protected), &master);
        let item = &vault.items[0];
        for key in ["card", "identity", "sshKey", "secureNote"] {
            assert!(!item.other.contains_key(key), "a null {key} was carried through");
        }
        assert!(item.card.is_none());
        assert!(item.identity.is_none());
        assert!(item.ssh_key.is_none());
    }

    /// A secure note's `secureNote` object is a real discriminator when it is
    /// not null, and must survive: it is the only thing that distinguishes
    /// the type on the wire besides `type`.
    #[test]
    fn a_secure_notes_discriminator_object_survives_but_its_body_is_the_notes_field() {
        let (master, user, protected) = account();
        let vault = vault_of(
            serde_json::json!({
                "profile": { "key": protected },
                "ciphers": [{
                    "id": "n1", "type": 2, "name": enc(&user, "Note"),
                    "notes": enc(&user, "the body"),
                    "secureNote": { "type": 0 }
                }]
            }),
            &master,
        );
        let item = &vault.items[0];
        assert_eq!(item.notes.as_deref().map(String::as_str), Some("the body"));
        assert_eq!(item.other["secureNote"], serde_json::json!({ "type": 0 }));
    }

    /// A cipher with its own `key`: every field is under it, and the vault
    /// key only unwraps it. The control is the second half -- the same
    /// ciphertext under the user key must fail -- so this cannot be passing
    /// on a payload where either key would have worked.
    #[test]
    fn a_cipher_with_its_own_key_decrypts_under_that_key_and_not_the_users() {
        let (master, user, protected) = account();
        let per_cipher = key(9);

        let vault = vault_of(
            serde_json::json!({
                "profile": { "key": protected },
                "folders": [],
                "ciphers": [{
                    "id": "c1", "type": 1,
                    "key": seal(&user, &key_bytes(9)),
                    "name": enc(&per_cipher, "Under its own key"),
                    "login": { "password": enc(&per_cipher, "p") }
                }]
            }),
            &master,
        );
        assert_eq!(vault.failures, Vec::new());
        assert_eq!(vault.items[0].name, "Under its own key");
        assert_eq!(
            vault.items[0].login.as_ref().and_then(|l| l.password.as_deref()).map(String::as_str),
            Some("p")
        );

        // The control: that ciphertext under the user key is unreadable, so
        // `cipher.key` really is load-bearing here.
        assert!(plaintext(&user, &enc(&per_cipher, "Under its own key")).is_err());
    }

    /// One unreadable field loses that field and nothing else. This is the
    /// property that decides whether a single corrupt cipher hides a vault.
    #[test]
    fn one_undecryptable_field_is_recorded_and_the_rest_of_the_item_survives() {
        let (master, user, protected) = account();
        let mut payload = sync_fixture(&user, &protected);
        // A well-formed type-2 EncString whose MAC does not verify.
        payload["ciphers"][0]["notes"] = serde_json::json!(enc(&key(200), "a note"));
        let vault = vault_of(payload, &master);

        let item = &vault.items[0];
        assert_eq!(item.name, "Site", "an unrelated field was lost with the broken one");
        assert!(item.notes.is_none(), "a field that failed to decrypt was not left absent");
        assert_eq!(
            vault.failures,
            vec![DecryptFailure {
                cipher_id: "c1".to_string(),
                field: "notes".to_string(),
                why: CryptoError::MacMismatch,
            }]
        );
    }

    /// The failure must name the field and nothing else. A message carrying
    /// the ciphertext hands whoever reads a log the thing an offline attack
    /// runs against.
    #[test]
    fn a_failure_names_the_field_and_never_the_ciphertext_or_the_plaintext() {
        let (master, user, protected) = account();
        let mut payload = sync_fixture(&user, &protected);
        let bad = enc(&key(200), "a note");
        payload["ciphers"][0]["notes"] = serde_json::json!(bad.clone());
        let vault = vault_of(payload, &master);

        for rendered in [vault.failures[0].to_string(), format!("{:?}", vault.failures[0])] {
            assert!(rendered.contains("notes"), "{rendered}");
            assert!(rendered.contains("c1"), "{rendered}");
            assert!(!rendered.contains(&bad), "the ciphertext reached the error: {rendered}");
            assert!(!rendered.contains("a note"), "a plaintext reached the error: {rendered}");
        }
        // And the vault's own Debug prints counts, not contents.
        let printed = format!("{vault:?}");
        assert!(printed.contains("items: 1"), "{printed}");
        assert!(!printed.contains("p4ssw0rd"), "{printed}");
        // `VaultKeys` too: it holds the user key.
        let keys = VaultKeys {
            user: key(1),
            orgs: vec![("org1".to_string(), key(2))],
        };
        let printed = format!("{keys:?}");
        assert!(printed.contains("redacted"), "{printed}");
        assert!(printed.contains("organisations: 1"), "{printed}");
    }

    /// A plaintext that is not UTF-8 after a MAC that verified is a corrupt
    /// store, and must be refused rather than lossily replaced -- a password
    /// with a replacement character in it will not work and will not look
    /// wrong.
    #[test]
    fn a_decrypted_value_that_is_not_utf8_is_refused_rather_than_mangled() {
        let (master, user, protected) = account();
        let mut payload = sync_fixture(&user, &protected);
        payload["ciphers"][0]["notes"] = serde_json::json!(seal(&user, &[0xff, 0xfe, 0xfd]));
        let vault = vault_of(payload, &master);
        assert!(vault.items[0].notes.is_none());
        assert_eq!(
            vault.failures[0].why,
            CryptoError::Malformed("the plaintext is not UTF-8")
        );
    }

    /// A missing profile key is fatal and must say so rather than producing
    /// an empty vault, which a caller would render as "you have no items".
    #[test]
    fn a_sync_without_a_protected_user_key_is_an_error_not_an_empty_vault() {
        let (master, _, _) = account();
        let response: SyncResponse = serde_json::from_value(
            serde_json::json!({ "profile": {}, "ciphers": [], "folders": [] }),
        )
        .expect("the sync shape");
        assert_eq!(
            decrypt_vault(&response, &master).map(|v| v.items.len()),
            Err(CryptoError::Malformed("the profile carries no protected user key"))
        );
    }

    /// A wrong master password produces a MAC failure on the user key, which
    /// must be one clean error and not a vault of broken items.
    #[test]
    fn the_wrong_master_password_fails_at_the_user_key_and_goes_no_further() {
        let (_, user, protected) = account();
        let wrong =
            master_key(b"not the master", "fixture@example.invalid", Kdf::Pbkdf2 { iterations: 5000 })
                .expect("one iteration");
        let response: SyncResponse =
            serde_json::from_value(sync_fixture(&user, &protected)).expect("the sync shape");
        assert_eq!(
            decrypt_vault(&response, &wrong).map(|v| v.items.len()),
            Err(CryptoError::MacMismatch)
        );
    }

    /// A server that omits a whole section must parse, not fail. This is the
    /// tolerance a subset implementation needs: `collections`, `sends`,
    /// `policies` and `domains` are all absent here, and so are `ciphers` and
    /// `folders` themselves.
    #[test]
    fn a_sync_payload_missing_whole_sections_still_parses() {
        let (master, _, protected) = account();
        let response: SyncResponse =
            serde_json::from_value(serde_json::json!({ "profile": { "key": protected } }))
                .expect("a payload with no ciphers or folders key at all");
        let vault = decrypt_vault(&response, &master).expect("the vault");
        assert!(vault.items.is_empty());
        assert!(vault.folders.is_empty());
        assert!(vault.failures.is_empty());
    }

    /// A card, an identity and an SSH key, each with an unmodelled nested key
    /// that must survive -- the rule `CardData`'s and `UriEntry`'s own
    /// `other` fields exist for, applied to a REST payload.
    #[test]
    fn the_other_three_item_types_map_and_keep_their_unmodelled_nested_keys() {
        let (master, user, protected) = account();
        let vault = vault_of(
            serde_json::json!({
                "profile": { "key": protected },
                "folders": [],
                "ciphers": [
                    {
                        "id": "card1", "type": 3, "name": enc(&user, "Visa"),
                        "card": {
                            "cardholderName": enc(&user, "John Doe"),
                            "brand": enc(&user, "Visa"),
                            "number": enc(&user, "4242424242424242"),
                            "expMonth": enc(&user, "04"),
                            "expYear": enc(&user, "2030"),
                            "code": enc(&user, "123"),
                            "somethingNew": { "deep": true }
                        }
                    },
                    {
                        "id": "id1", "type": 4, "name": enc(&user, "Me"),
                        "identity": {
                            "firstName": enc(&user, "Ada"),
                            "lastName": enc(&user, "Lovelace"),
                            "postalCode": enc(&user, "SW1A"),
                            "passportNumber": enc(&user, "P1"),
                            "somethingNew": 1
                        }
                    },
                    {
                        "id": "ssh1", "type": 5, "name": enc(&user, "Key"),
                        "sshKey": {
                            "privateKey": enc(&user, "-----BEGIN-----"),
                            "publicKey": enc(&user, "ssh-ed25519 AAAA"),
                            "keyFingerprint": enc(&user, "SHA256:abc"),
                            "somethingNew": null
                        }
                    }
                ]
            }),
            &master,
        );
        assert_eq!(vault.failures, Vec::new());

        let card = vault.items[0].card.as_ref().expect("a card");
        assert_eq!(card.cardholder_name.as_deref(), Some("John Doe"));
        assert_eq!(card.number.as_deref().map(String::as_str), Some("4242424242424242"));
        // The zero padding is a string on both wires and must stay one.
        assert_eq!(card.exp_month.as_deref(), Some("04"));
        assert_eq!(card.code.as_deref().map(String::as_str), Some("123"));
        assert_eq!(card.other["somethingNew"], serde_json::json!({ "deep": true }));

        let identity = vault.items[1].identity.as_ref().expect("an identity");
        assert_eq!(identity.first_name.as_deref(), Some("Ada"));
        assert_eq!(identity.postal_code.as_deref(), Some("SW1A"));
        assert_eq!(identity.passport_number.as_deref(), Some("P1"));
        assert_eq!(identity.other["somethingNew"], serde_json::json!(1));
        // An identity field the server did not send must stay absent rather
        // than becoming an empty string on the next write.
        assert!(identity.middle_name.is_none());

        let ssh = vault.items[2].ssh_key.as_ref().expect("an ssh key");
        assert_eq!(ssh.private_key.as_deref().map(String::as_str), Some("-----BEGIN-----"));
        assert_eq!(ssh.public_key.as_deref(), Some("ssh-ed25519 AAAA"));
        assert_eq!(ssh.key_fingerprint.as_deref(), Some("SHA256:abc"));
        assert!(ssh.other.contains_key("somethingNew"));
    }

    /// The two constant lists above are the kind of thing that rots: a field
    /// added to the struct and forgotten here becomes a duplicated JSON key.
    /// Checked against `vault_bridge.rs`'s own source rather than a second
    /// hand-written list.
    #[test]
    fn the_modelled_key_lists_match_the_structs_they_describe() {
        let source = include_str!("../vault_bridge.rs");
        // Positive control: the parse really read `vault_bridge.rs`, so every
        // check below is not vacuously passing on an empty string.
        assert!(source.contains("pub struct IdentityData"), "the source was not found");

        for wire in IDENTITY_WIRE_KEYS {
            let snake = to_snake(wire);
            assert!(
                source.contains(&format!("rename = \"{wire}\""))
                    || source.contains(&format!("pub {snake}: Option<String>")),
                "{wire} is stripped from the identity catch-all but is not a field of \
                 IdentityData"
            );
        }
        // `IdentityData` models eighteen fields plus `other`; a nineteenth
        // added without touching this list would be silently duplicated.
        assert_eq!(IDENTITY_WIRE_KEYS.len(), 18);
        assert_eq!(MODELLED_TOP_LEVEL_KEYS.len(), 11);
    }

    /// `postalCode` -> `postal_code`, for the check above only.
    fn to_snake(camel: &str) -> String {
        let mut out = String::new();
        for c in camel.chars() {
            if c.is_ascii_uppercase() {
                out.push('_');
                out.push(c.to_ascii_lowercase());
            } else {
                out.push(c);
            }
        }
        out
    }

    /// An organisation cipher, decrypted through the RSA-wrapped
    /// organisation key.
    ///
    /// # This one has real external ground truth, and it is the only one here
    /// that does
    ///
    /// The private key and the wrapped organisation key are **OpenSSL's**,
    /// transcribed in `crypto.rs` -- and OpenSSL's plaintext for that
    /// ciphertext is the 64 bytes `00 01 .. 3f`, which is exactly the shape
    /// an organisation key has. So the whole chain below except the outermost
    /// AES layer is checked against an implementation that is not this one.
    ///
    /// **What it is still not**: an organisation cipher from a real server.
    /// The account this backend was written for runs a self-hosted server
    /// that does not implement organisations at all, so no live payload will
    /// ever exercise this path, and that gap is named rather than implied.
    #[test]
    fn an_organisation_cipher_decrypts_through_the_rsa_wrapped_org_key() {
        let (master, user, protected) = account();
        // The org key OpenSSL's ciphertext actually contains.
        let mut org_bytes = [0u8; 64];
        for (i, b) in org_bytes.iter_mut().enumerate() {
            *b = u8::try_from(i).expect("under 64");
        }
        let org_key = key_from_64(&org_bytes);

        let vault = vault_of(
            serde_json::json!({
                "profile": {
                    "key": protected,
                    "privateKey": seal(&user, &hex(ORG_KEY_PRIVATE_PKCS8_DER)),
                    "organizations": [{
                        "id": "org1",
                        "key": format!("4.{}", base64(&hex(ORG_KEY_WRAPPED_OAEP_SHA1)))
                    }]
                },
                "folders": [],
                "ciphers": [{
                    "id": "oc1", "type": 1, "organizationId": "org1",
                    "name": enc(&org_key, "Shared login"),
                    "login": { "password": enc(&org_key, "shared") }
                }]
            }),
            &master,
        );
        assert_eq!(vault.failures, Vec::new());
        assert_eq!(vault.items[0].name, "Shared login");
        assert_eq!(
            vault.items[0].login.as_ref().and_then(|l| l.password.as_deref()).map(String::as_str),
            Some("shared")
        );
        // Control: the user key does not open an organisation cipher, so the
        // RSA hop above is really being taken.
        assert!(plaintext(&user, &enc(&org_key, "Shared login")).is_err());
    }

    /// **NodeWarden puts the member's wrapped organisation key in
    /// `encryptedOrgKey`, and `key` holds the organisation's PUBLIC key.**
    ///
    /// This is a measured disagreement between the two halves of this owner's
    /// own system, and without the fallback in [`unwrap_one_org`] it would
    /// have made the first organisation they ever create undecryptable --
    /// every field of every shared item failing, on a client that was doing
    /// exactly what the protocol says.
    /// `buildProfileResponse` in `nodewarden/src/utils/profile-response.ts`
    /// is where it happens: `key: org.publicKey`.
    ///
    /// **Three cases, and the order between them is the contract.** The
    /// correct field still wins when it works; the fallback fires only when
    /// the first field cannot be an organisation key; and an organisation
    /// with neither still fails the way it always did rather than silently
    /// half-working.
    #[test]
    fn an_organisation_key_can_arrive_under_nodewardens_own_field_name() {
        let (master, user, protected) = account();
        let mut org_bytes = [0u8; 64];
        for (i, b) in org_bytes.iter_mut().enumerate() {
            *b = u8::try_from(i).expect("under 64");
        }
        let org_key = key_from_64(&org_bytes);
        let wrapped = format!("4.{}", base64(&hex(ORG_KEY_WRAPPED_OAEP_SHA1)));
        let cipher = serde_json::json!([{
            "id": "oc1", "type": 1, "organizationId": "org1",
            "name": enc(&org_key, "Shared login")
        }]);
        let vault_with = |organisation: serde_json::Value| {
            vault_of(
                serde_json::json!({
                    "profile": {
                        "key": protected,
                        "privateKey": seal(&user, &hex(ORG_KEY_PRIVATE_PKCS8_DER)),
                        "organizations": [organisation]
                    },
                    "folders": [],
                    "ciphers": cipher
                }),
                &master,
            )
        };

        // (a) NodeWarden's shape: `key` is the organisation's public key --
        //     not an `EncString` at all -- and the real one is beside it.
        let vault = vault_with(serde_json::json!({
            "id": "org1",
            "key": "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAoPUBLIC",
            "encryptedOrgKey": wrapped
        }));
        assert_eq!(vault.failures, Vec::new(), "the fallback field was not tried");
        assert_eq!(vault.items[0].name, "Shared login");

        // (b) Bitwarden's shape is untouched, and `key` still wins: the
        //     fallback here is deliberate rubbish, and the item still opens.
        let vault = vault_with(serde_json::json!({
            "id": "org1",
            "key": wrapped,
            "encryptedOrgKey": "4.AAAA"
        }));
        assert_eq!(vault.failures, Vec::new(), "the correct field stopped winning");
        assert_eq!(vault.items[0].name, "Shared login");

        // (c) Neither field carries a key: this fails exactly as it did
        //     before the fallback existed, recorded against
        //     `organizations[].key` -- the field every implementation is
        //     supposed to carry, which is the diagnosis a reader needs.
        let vault = vault_with(serde_json::json!({ "id": "org1", "key": "4.AAAA" }));
        assert_eq!(vault.failures[0].field, "organizations[].key");
        assert_eq!(vault.failures[0].cipher_id, "org1");
        // And the item under it fails per this module's existing rule --
        // recorded, named, and not silently absent.
        assert!(
            vault.failures.iter().any(|f| f.cipher_id == "oc1" && f.field == "key"),
            "the organisation's own cipher failed silently: {:?}",
            vault.failures
        );
    }

    /// **The sync's `collections` array is read, and a `null` one does not
    /// take the vault down with it.**
    ///
    /// [`SyncResponse`]'s own doc has said since it was written that a server
    /// without organisations "sends no `collections`, or sends `null`". Until
    /// the field existed that sentence cost nothing; a plain
    /// `#[serde(default)]` would have turned the second half of it into a
    /// vault that will not load at all, over a section whose content is "this
    /// account shares nothing".
    ///
    /// The array itself is carried verbatim rather than typed here, for the
    /// reason `ciphers` and `folders` are: the mapping is
    /// [`crate::rest::organizations`]'s job.
    #[test]
    fn the_collections_array_is_read_and_a_null_one_is_empty() {
        let (master, user, protected) = account();
        let payload = |collections: serde_json::Value| {
            serde_json::json!({
                "profile": { "key": protected, "organizations": [] },
                "folders": [],
                "ciphers": [{ "id": "p1", "type": 1, "name": enc(&user, "Personal") }],
                "collections": collections
            })
        };

        let present: SyncResponse = serde_json::from_value(payload(serde_json::json!([
            { "id": "col-1", "organizationId": "org-1", "name": "Production" }
        ])))
        .expect("a sync with collections in it");
        assert_eq!(present.collections.len(), 1);
        assert_eq!(present.collections[0]["id"], "col-1");

        for empty in [serde_json::Value::Null, serde_json::json!([])] {
            let response: SyncResponse = serde_json::from_value(payload(empty.clone()))
                .unwrap_or_else(|e| panic!("`collections: {empty}` failed the whole sync: {e}"));
            assert!(response.collections.is_empty());
        }

        // And the whole vault still loads through the ordinary path with the
        // section present -- the control that says this field was added
        // without disturbing what was already read.
        let vault = vault_of(payload(serde_json::Value::Null), &master);
        assert_eq!(vault.failures, Vec::new());
        assert_eq!(vault.items[0].name, "Personal");
    }

    /// An organisation whose key will not unwrap must not take the personal
    /// vault down with it.
    ///
    /// Both ways it can go wrong are covered, and they are recorded at
    /// **different** field names on purpose -- "the RSA key itself is
    /// unreadable" and "one organisation's key does not open" are different
    /// problems with different remedies, and a single message for both would
    /// send a reader looking in the wrong place.
    #[test]
    fn an_unreadable_organisation_key_is_recorded_and_personal_items_still_load() {
        let (master, user, protected) = account();
        let personal = serde_json::json!([{ "id": "p1", "type": 1, "name": enc(&user, "Personal") }]);

        // (a) The private key decrypts but is not a key: the failure is the
        //     organisation's, because that is where the unwrap is attempted.
        let vault = vault_of(
            serde_json::json!({
                "profile": {
                    "key": protected,
                    "privateKey": seal(&user, b"not a PKCS#8 key at all"),
                    "organizations": [{ "id": "org1", "key": "4.AAAA" }]
                },
                "ciphers": personal.clone()
            }),
            &master,
        );
        assert_eq!(vault.items.len(), 1);
        assert_eq!(vault.items[0].name, "Personal");
        assert_eq!(vault.failures.len(), 1);
        assert_eq!(vault.failures[0].field, "organizations[].key");
        assert_eq!(vault.failures[0].cipher_id, "org1");

        // (b) The private key does not decrypt at all -- wrapped under
        //     something that is not the user key. One failure, named at the
        //     private key, and no per-organisation noise on top of it.
        let vault = vault_of(
            serde_json::json!({
                "profile": {
                    "key": protected,
                    "privateKey": seal(&key(77), b"whatever"),
                    "organizations": [{ "id": "org1", "key": "4.AAAA" }]
                },
                "ciphers": personal
            }),
            &master,
        );
        assert_eq!(vault.items.len(), 1);
        assert_eq!(vault.failures.len(), 1);
        assert_eq!(vault.failures[0].field, "profile.privateKey");
        assert_eq!(vault.failures[0].why, CryptoError::MacMismatch);
    }

    /// A cipher belonging to an organisation whose key never arrived is
    /// dropped with a recorded reason -- not emitted with an empty name,
    /// which would look like a real but blank item.
    #[test]
    fn a_cipher_of_an_unknown_organisation_is_dropped_with_a_reason() {
        let (master, user, protected) = account();
        let vault = vault_of(
            serde_json::json!({
                "profile": { "key": protected },
                "folders": [],
                "ciphers": [{ "id": "oc1", "type": 1, "organizationId": "ghost",
                              "name": enc(&user, "Unreachable") }]
            }),
            &master,
        );
        assert!(vault.items.is_empty());
        assert_eq!(vault.failures.len(), 1);
        assert_eq!(vault.failures[0].cipher_id, "oc1");
        assert_eq!(vault.failures[0].field, "key");
    }

    /// A cipher with no `id` has nothing this app could ever write back to,
    /// and must be dropped rather than given a synthesised one.
    #[test]
    fn a_cipher_with_no_id_is_dropped_rather_than_given_one() {
        let (master, user, protected) = account();
        let vault = vault_of(
            serde_json::json!({
                "profile": { "key": protected },
                "ciphers": [{ "type": 1, "name": enc(&user, "No id") }, "not an object"]
            }),
            &master,
        );
        assert!(vault.items.is_empty());
    }

    /// **Who the account is, and what it is to each organisation**, read off
    /// the profile the sync (or `GET /api/accounts/profile`) already carries.
    /// Personal sharing needs all of it: the account's id and email name its
    /// sharing org and its fingerprint, `role` says whether it may mint a
    /// NodeWarden invite code, and `organizationsNew` is the one place an
    /// accepted-but-unconfirmed membership appears.
    #[test]
    fn a_profile_says_who_the_account_is_and_which_organisations_are_only_accepted() {
        let profile: Profile = serde_json::from_value(serde_json::json!({
            "id": "user-1",
            "email": "Denis@Example.com",
            "role": "admin",
            "key": "2.aaa|bbb|ccc",
            "organizations": [
                { "id": "o1", "type": 0, "status": 2, "role": "owner", "name": "Shared by denis@example.com" }
            ],
            "organizationsNew": [
                { "id": "o1", "type": 0, "status": 2 },
                { "id": "o2", "type": 2, "status": 1, "name": "Shared by anna@example.com" }
            ]
        }))
        .expect("a profile");
        assert_eq!(profile.id.as_deref(), Some("user-1"));
        assert_eq!(profile.email.as_deref(), Some("Denis@Example.com"));
        assert!(profile.is_server_admin());
        assert!(profile.organizations[0].is_owner());
        assert_eq!(profile.organizations_new.len(), 2);
        assert_eq!(profile.organizations_new[1].status, Some(1));
        assert!(!profile.organizations_new[1].is_owner());

        // A profile from a server that sends none of it still parses, and says
        // nothing it was not told.
        let bare: Profile = serde_json::from_value(serde_json::json!({ "key": "2.a|b|c" })).expect("bare");
        assert!(bare.id.is_none() && bare.email.is_none() && bare.organizations_new.is_empty());
        // NodeWarden's `ownerEmail` is not read: an organisation that sends it
        // still parses, and the field goes nowhere.
        let _with_owner: Organization =
            serde_json::from_value(serde_json::json!({ "id": "o3", "ownerEmail": "anna@example.com" })).expect("org");
        assert!(!bare.is_server_admin());
    }

    /// NodeWarden writes the role as a word, official servers as `type`; either
    /// makes an owner.
    #[test]
    fn an_owner_is_recognised_by_role_or_by_type() {
        let by_role: Organization = serde_json::from_value(serde_json::json!({ "id": "a", "role": "Owner" })).expect("org");
        let by_type: Organization = serde_json::from_value(serde_json::json!({ "id": "b", "type": 0 })).expect("org");
        let member: Organization = serde_json::from_value(serde_json::json!({ "id": "c", "role": "member", "type": 0 })).expect("org");
        assert!(by_role.is_owner());
        assert!(by_type.is_owner());
        assert!(!member.is_owner(), "a role word wins over NodeWarden's constant `type: 0`");
    }

    /// **A just-created organisation's key, added without a second read.** The
    /// first share makes the org and then files a record into it; nothing on
    /// the server lists that org for this account until the next profile read,
    /// and asking for one would be a request for a key already in hand.
    #[test]
    fn keys_gain_an_organisation_without_losing_the_user_key_or_the_others() {
        let keys = keys_with_organisation(&[1u8; 64], "old", &[2u8; 64]);
        let fresh = crate::rest::crypto::tests::key_from_64(&[3u8; 64]);
        let more = keys.with_organization("new", fresh.clone());
        assert_eq!(more.organization("new"), Some(&fresh));
        assert_eq!(more.organization("old"), keys.organization("old"));
        assert_eq!(more.user(), keys.user());
        // Adding one that is already there replaces it rather than duplicating.
        let replaced = more.with_organization("old", fresh.clone());
        assert_eq!(replaced.organization("old"), Some(&fresh));
    }
}

/// **A `VaultKeys` out of raw bytes**, for the tests of the modules that
/// handle ciphertext: `VaultKeys`' fields are private and a production
/// constructor taking raw key bytes would be a far wider door than this.
///
/// Compiled for this crate's own tests and, under the `test-support` feature,
/// for the app's. Nothing in it is compiled into a shipped build.
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use super::*;
    use crate::rest::crypto::fixtures::key_from_64;

    /// A [`VaultKeys`] holding the given user key and no organisations.
    ///
    /// For `crate::rest::send`'s tests: a Send's key is wrapped under the
    /// user key and never under an organisation's, so an empty `orgs` is the
    /// whole of what that path needs.
    pub fn keys_from_user(bytes: &[u8; 64]) -> VaultKeys {
        VaultKeys { user: key_from_64(bytes), orgs: Vec::new() }
    }

    /// [`keys_from_user`], plus one organisation key under a known id.
    ///
    /// For `crate::rest::organizations`'s tests, which need the one thing in
    /// a sharing directory that is ciphertext: a collection's name, wrapped
    /// under its organisation's key. Built here rather than there for
    /// [`keys_from_user`]'s reason exactly -- `VaultKeys`'s fields are
    /// private and a production constructor taking raw key bytes would be a
    /// far wider door than a shared test helper.
    pub fn keys_with_organisation(
        user: &[u8; 64],
        organization_id: &str,
        org: &[u8; 64],
    ) -> VaultKeys {
        VaultKeys {
            user: key_from_64(user),
            orgs: vec![(organization_id.to_string(), key_from_64(org))],
        }
    }
}
