//! **Who else can see this item.**
//!
//! One sentence, and the whole module is an answer to it. Everything below
//! exists so that a surface -- design 8a's `Owner` row, design 5a's "Also
//! visible to 14 people in Engineering", this rail's own ORGANISATIONS
//! section -- can ask that question about a [`VaultItem`] and get a true
//! answer, or an honest "this app does not know".
//!
//! # What was already here, and what was not
//!
//! The key hierarchy was done before this module existed and is not touched
//! by it. [`crate::rest::sync`]'s `CipherKeys::owner_of` resolves a cipher's
//! `organizationId` to that organisation's key and falls back to the user
//! key, and [`VaultKeys::unwrap_from`] has held the org keys since the REST
//! backend was written. **An organisation-owned item already opens.** That is
//! normally the risky half of organisation support, and it was not the half
//! that was missing.
//!
//! What was missing is everything above it: nothing knew an item was shared,
//! with whom, or under what name. This module is that layer and nothing else.
//!
//! # Read only, and the line is drawn at the key
//!
//! Nothing here writes. There is no create, no invite, no policy edit and --
//! most deliberately -- **no move of an item into a collection**. That last
//! one is not an omission of convenience: moving a personal item into an
//! organisation re-encrypts it from the user key to the organisation key,
//! which is the one operation in this feature that changes what a cipher is
//! encrypted under. Everything in this file reads values that are already
//! wrapped under a key this account holds. See [`Directory`]'s closing
//! section for what the move would actually take.
//!
//! # Three round trips become zero, and then one per organisation
//!
//! The obvious build is a fetch per noun: `GET /api/organizations`,
//! `GET /api/collections`, and a members call. Two of those three are already
//! paid for. `GET /api/sync` carries `profile.organizations[]` -- the array
//! [`VaultKeys`] takes the org keys out of, so it is load-bearing already and
//! cannot be dropped -- and a top-level `collections[]` beside `ciphers` and
//! `folders`, which [`crate::rest::sync::SyncResponse`] now parses instead of
//! discarding. Both arrive at the same instant as the items they describe, so
//! a collection row and its item count cannot come from two different reads
//! of the account.
//!
//! Only the **roster** costs a request, because no sync carries one:
//! `profile.organizations[].users` is `[]` on this deployment and absent on
//! others. So [`Directory::load`] makes one `GET` per organisation --
//! **and zero for an account with none**, which is this owner's own
//! situation and the case the whole design is arranged not to charge for.
//!
//! # Every failure is the same failure, on purpose
//!
//! A server that has never heard of `/api/organizations/{id}/members` -- a
//! stock Bitwarden, which spells it `/users`; an older NodeWarden, which had
//! no route at all -- answers 404. A member who may not read the roster gets
//! 403. A transport error is a transport error. All three, plus a body that
//! is not a list, become [`Roster::Unknown`], which is the *same* state as
//! "not fetched yet" and which every surface already has to draw. There is no
//! error screen anywhere in this feature: an account whose server implements
//! none of these routes gets an empty [`Directory`], the ORGANISATIONS
//! section draws nothing at all, and the app behaves exactly as it did before
//! this module existed. That is asserted, not hoped for; see
//! `a_server_that_implements_none_of_this_degrades_to_an_empty_directory`.
//!
//! # Where the directory is held
//!
//! In this module, in a process-wide slot ([`current`], [`remember`]), filled
//! by the sync [`crate::rest::backend::RestBackend::synced`] already makes.
//!
//! **That is a second cache, and `rest::backend`'s module docs argue against
//! second caches.** The argument there is precise and it does not reach this
//! one: two caches disagree about a *vault*, because each decides for itself
//! what the vault is. This holds no vault. It holds a directory of
//! organisations and collections, it is written only by the sync that
//! produced the items the window is drawing, and it is replaced wholesale on
//! every such sync. The one disagreement it *can* have is stated rather than
//! denied: [`crate::vault_cache::VaultCache`] may still be showing an older
//! snapshot than the last sync, in which case a collection created since then
//! has a row and a count of zero. It corrects itself on the next populate,
//! and a row that is briefly empty is a much smaller untruth than the
//! alternative -- threading a new value through `VaultBackend`,
//! `VaultSnapshot` and every forwarding backend so that four impls that have
//! nothing to say about organisations each have to say something.

use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::rest::api::{RestClient, RestError, Session};
use crate::rest::crypto::{EncString, SymmetricKey, decrypt};
use crate::rest::sync::{SyncResponse, VaultKeys};
use crate::vault_bridge::VaultItem;

/// What a collection row says when its name is ciphertext this account
/// cannot open.
///
/// Its own constant and not an empty string, for [`crate::rest::sync`]'s rule
/// about a nameless item: a blank row is indistinguishable from a collection
/// somebody really did call nothing, and the whole point of recording a
/// decryption failure is that the two are different.
pub const UNREADABLE_NAME: &str = "(name unreadable)";

// ---- sharing organisations ---------------------------------------------------
//
// Personal sharing (spec 5.1) puts one hidden organisation behind each sharer,
// named `Shared by <sharer email>` in plaintext. The name is the one place
// every client can read -- the recipient's Deskwarden must recognise SOMEONE
// ELSE'S sharing org to hide it and to say "from ...", and so must the
// sharer's second PC -- so recognition is by name, and "mine" is the name plus
// ownership.

/// The exact prefix a sharing organisation's name starts with.
pub const SHARING_ORG_PREFIX: &str = "Shared by ";

/// Official servers probably cap org names at 50 (spec 4.3); names are kept
/// within it everywhere, which leaves 40 characters for the email.
const SHARING_ORG_NAME_LIMIT: usize = 50;

/// An email as sharing compares it: trimmed and lower-cased.
#[must_use]
pub fn normalise_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// The name a sharer's organisation is created with. An email longer than 40
/// characters is cut to 39 and `…`, so the label reads
/// `from denis.platonov@a-very-long-dom…` -- which is honest.
#[must_use]
pub fn sharing_org_name(email: &str) -> String {
    let email = normalise_email(email);
    let room = SHARING_ORG_NAME_LIMIT - SHARING_ORG_PREFIX.len();
    let shown = if email.chars().count() > room {
        let cut: String = email.chars().take(room - 1).collect();
        format!("{cut}\u{2026}")
    } else {
        email
    };
    format!("{SHARING_ORG_PREFIX}{shown}")
}

/// The sharer a name claims, when it is a sharing org's: the prefix, then
/// something that parses as an email (one `@`, no whitespace), optionally cut
/// with `…`.
#[must_use]
pub fn sharer_of(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(SHARING_ORG_PREFIX)?;
    let bare = rest.strip_suffix('\u{2026}').unwrap_or(rest);
    let mut halves = bare.split('@');
    let (Some(local), Some(domain), None) = (halves.next(), halves.next(), halves.next()) else {
        return None;
    };
    let plausible = !local.is_empty()
        && !domain.is_empty()
        && !bare.chars().any(char::is_whitespace);
    plausible.then_some(rest)
}

/// Whether `claimed` -- what [`sharer_of`] read out of a name -- is `email`.
/// A cut name matches every address it is a prefix of and that was long
/// enough to have been cut.
#[must_use]
pub fn sharer_is(claimed: &str, email: &str) -> bool {
    let email = normalise_email(email);
    match claimed.strip_suffix('\u{2026}') {
        Some(cut) => email.starts_with(&normalise_email(cut)) && sharing_org_name(&email).ends_with('\u{2026}'),
        None => normalise_email(claimed) == email,
    }
}

/// **Whether an organisation is a sharing org, and whose** -- the name's
/// claim, before any roster has spoken (official-path spec §4.3).
///
/// - **This account's own candidate**: it owns the org and the name is its
///   own address. Whether it is really this account's -- not one someone
///   else made and added it to as an owner -- is the sharing engine's roster
///   check (`Sharing::my_org_id`); the directory only marks the candidate.
/// - **One this account owns, named for someone else**: no sharing org.
///   Nobody shares it with this account; it is drawn as the organisation it
///   is.
/// - **Named for this account and not owned by it**: no sharing org either.
///   A "share from me" that I do not own is the planted shape, and it is
///   drawn as the ordinary organisation it provably is.
/// - **Anyone else's "Shared by X"**: a sharing org received from X,
///   **unverified** -- the name is plaintext anyone can set.
///   [`Directory::attest_received`] puts the org's one owner in X's place,
///   verified, where the server lets a member read the roster.
///
/// This replaces NodeWarden's `ownerEmail` attestation, which no other
/// server sends. `claimed` is [`sharer_of`] of the name; `None` is no sharing
/// name at all.
#[must_use]
pub fn sharing_mark(claimed: Option<&str>, is_owner: bool, account_email: &str) -> Option<SharingOrg> {
    let claimed = claimed?;
    let account = normalise_email(account_email);
    let names_me = !account.is_empty() && sharer_is(claimed, &account);
    match (is_owner, names_me) {
        (true, true) => Some(SharingOrg { sharer: account, mine: true, verified: true }),
        (false, false) => Some(SharingOrg { sharer: normalise_email(claimed), mine: false, verified: false }),
        _ => None,
    }
}

/// A sharing organisation, as the directory marks one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharingOrg {
    /// The sharer's email: the org's one owner where a roster said so, else
    /// the name's claim (possibly cut with `…`). This account's own, for its
    /// own org.
    pub sharer: String,
    /// This account owns it and is the sharer it names.
    pub mine: bool,
    /// **The sharer is the server's word** -- the one confirmed owner on a
    /// roster a member may read -- and not only the name's claim. Always
    /// true for this account's own. `false` is drawn "Shared by X ·
    /// unverified" (official-path spec §4.3).
    pub verified: bool,
}

/// One organisation this account is a member of.
///
/// `name` is plaintext on **every** implementation and that is not an
/// oversight -- see [`crate::rest::sync::Organization::name`], which carries
/// the reason (an invitee has no org key, and the name is on the invitation).
/// The collection names underneath are the ciphertext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Organisation {
    pub id: String,
    /// `None` when the server sent no name. The row falls back to the id,
    /// which is ugly and true, rather than to a placeholder that would make
    /// two different organisations look like the same one.
    pub name: Option<String>,
    /// Whether the organisation is switched on. A server that did not say is
    /// read as enabled -- see [`crate::rest::sync::Organization::enabled`].
    pub enabled: bool,
    /// `Some` for a personal-sharing organisation -- hidden from every
    /// organisations surface, see [`Directory::visible_organisations`].
    pub sharing: Option<SharingOrg>,
}

impl Organisation {
    /// What to print for this organisation. Never empty.
    #[must_use]
    pub fn label(&self) -> &str {
        match self.name.as_deref() {
            Some(name) if !name.trim().is_empty() => name,
            _ => &self.id,
        }
    }
}

/// One collection inside one organisation.
///
/// **The name is the only ciphertext in this whole directory**, and it is
/// wrapped under the *organisation's* key rather than the user's -- which is
/// why [`Directory::from_sync`] needs a [`VaultKeys`] at all and why
/// [`VaultKeys::organization`] exists.
///
/// A plain `String` and not a `Zeroizing<String>`, matching
/// [`crate::vault_bridge::Folder::name`] exactly: a folder name is encrypted
/// under the user key and is modelled as a plain `String` for the same
/// reason, which is that the value's destination is an egui label and a
/// `Zeroizing<String>` handed to a painter is wiped no more thoroughly than a
/// `String` is. Consistency with the neighbouring concept is worth more here
/// than a wipe that does not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub organization_id: String,
    /// `None` for a name that arrived as ciphertext this account could not
    /// open -- an organisation whose key failed to unwrap, most likely. See
    /// [`UNREADABLE_NAME`], which is what gets drawn.
    pub name: Option<String>,
    /// **The name decrypted under the org key**, so only a holder of that
    /// key can have written it. `false` for a plaintext name -- which
    /// NodeWarden's web vault may leave, and which the SERVER can write too.
    /// A plaintext name is drawn like any other, but nothing that grants or
    /// confirms trusts it: the sharing engine's rule 2 (spec 11.5) reads a
    /// person collection's email off an authenticated name only, or a hostile
    /// server could list `mallory@...` in plaintext beside an accepted row
    /// and have the org key wrapped to its own key
    /// (`a_plaintext_collection_name_never_confirms_anyone`).
    pub authenticated: bool,
}

impl Collection {
    /// What to print for this collection. Never empty.
    #[must_use]
    pub fn label(&self) -> &str {
        match self.name.as_deref() {
            Some(name) if !name.trim().is_empty() => name,
            _ => UNREADABLE_NAME,
        }
    }
}

/// Where one membership stands. Bitwarden's three steps (spec 2): invited
/// (a row, no account attached yet on NodeWarden), accepted (no org key yet),
/// confirmed (holds the org key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemberStatus {
    Invited,
    Accepted,
    Confirmed,
    /// Official Bitwarden's status -1: access taken away until an admin
    /// restores it. It reaches nothing, so it is not a viewer, not Shared
    /// on the card, and not "a confirmed owner" (DW1 fix round 2, m1). It was
    /// read as Confirmed, the catch-all for a status the reader did not name.
    Revoked,
}

/// One member of one organisation. See the module docs for what it carries
/// and why it is thin; personal sharing added the org-user id, the account id,
/// the three-state status, which collections are read-only, and an
/// invitation's expiry -- each the answer to a question the confirm pass or
/// the SHARING card asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// The org-user id (`ouId`) the membership routes take. On NodeWarden's
    /// older `/members` rows it is the account id, which is what NodeWarden's
    /// membership routes take.
    pub id: String,
    /// The account behind the membership; `None` for an invitation.
    pub user_id: Option<String>,
    pub email: String,
    /// The display name, when the server sent one. Not used for counting;
    /// kept so a surface that wants to *name* the other viewers can.
    pub name: Option<String>,
    /// Lower-cased, as NodeWarden's `normalizeRole` writes it: `owner`,
    /// `admin`, `manager`, `member`, `custom`.
    pub role: String,
    pub status: MemberStatus,
    /// The collection ids listed against this member.
    pub collections: Vec<String>,
    /// The subset of `collections` held read-only.
    pub read_only: Vec<String>,
    /// The subset of `collections` this member MANAGES -- edits who reaches
    /// it. Read-only on the items is not "held read-only" when this is set
    /// (DW1 fix round 2, m3; `rest::sharing::roster_says_mine`).
    pub manage: Vec<String>,
    /// NodeWarden's `invitationExpirationDate`, for an invitation.
    pub invitation_expires: Option<String>,
}

impl Member {
    /// Holds the org key: Bitwarden's status 2.
    #[must_use]
    pub fn confirmed(&self) -> bool {
        self.status == MemberStatus::Confirmed
    }

    /// Listed against `collection_id`.
    #[must_use]
    pub fn has_access(&self, collection_id: &str) -> bool {
        self.collections.iter().any(|c| c == collection_id)
    }

    /// Whether this member reaches every collection in the organisation
    /// without being listed against any of them.
    ///
    /// An owner or an admin does. This is the reason the roster cannot be
    /// counted by intersecting collection lists alone: an organisation's
    /// owner is frequently listed against **no** collections and can still
    /// read every item in it, so a count that only intersected would report
    /// "0 other people" on an item the owner is reading right now.
    #[must_use]
    pub fn reaches_everything(&self) -> bool {
        matches!(self.role.as_str(), "owner" | "admin")
    }

    /// Whether this member can see an item filed in `collections`.
    ///
    /// An item with **no** collections at all is reachable only by the
    /// members who reach everything. That is the honest reading of the wire:
    /// an organisation cipher filed into nothing is visible to the
    /// organisation's administrators and to nobody else, which is what a
    /// server's own access check computes.
    #[must_use]
    pub fn reaches(&self, collections: &[&str]) -> bool {
        self.reaches_everything()
            || collections.iter().any(|id| self.collections.iter().any(|mine| mine == id))
    }
}

/// What is known about one organisation's members.
///
/// **Two states and not an `Option<Vec<Member>>`**, because the empty vector
/// would then mean two opposite things -- "this organisation has no other
/// members" and "the list came back as something this app could not read" --
/// and every surface would have to remember which. `Unknown` is the state a
/// server without the route produces, the state a 403 produces, and the state
/// before the fetch happens; `Known(vec![])` is a real, and very unusual,
/// organisation of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Roster {
    Unknown,
    Known(Vec<Member>),
}

/// **The answer** -- what [`Directory::audience_of`] hands back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// This item belongs to the account and to nobody else.
    Personal,
    /// This item is owned by an organisation.
    Shared {
        /// The organisation's own label, ready to print.
        organisation: String,
        /// The labels of the collections this item is filed in, in the order
        /// the directory holds them. Empty for an organisation item filed in
        /// nothing, which is a real state -- see [`Member::reaches`].
        collections: Vec<String>,
        /// How many people **other than the account holder** can see it, or
        /// `None` when the roster is [`Roster::Unknown`].
        ///
        /// The viewer is subtracted because they are necessarily in the set:
        /// this count is only ever asked about an item that is on the
        /// viewer's screen, which means the server let them read it, which
        /// means they reach it. `saturating_sub` and not `- 1` because a
        /// server that returned a roster not containing the viewer would
        /// otherwise underflow, and "0 other people" is the right answer to
        /// a roster this app cannot find itself in.
        others: Option<usize>,
    },
    /// In this account's own sharing org: the people it is shared with, by
    /// their person collections' names. Never names the organisation.
    SharedWithPeople { people: Vec<String> },
    /// In someone else's sharing org: who shared it, and whether that is the
    /// server's word or only the org name's claim ([`SharingOrg::verified`]).
    SharedWithMe { from: String, verified: bool },
}

impl Audience {
    /// Whether this item is owned by an organisation at all.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        !matches!(self, Audience::Personal)
    }
}

/// Every organisation and collection this account can reach, and what is
/// known about who is in them.
///
/// # What moving an item into a collection would take
///
/// Recorded here because it is the obvious next slice and because this
/// module's shape is what it would be built on. It is **not** implemented and
/// nothing here half-implements it.
///
/// The write itself is `POST /api/ciphers/{id}/share`, whose body is the
/// whole cipher plus a `collectionIds` array. The hard part is not the route:
///
/// 1. **Every field is re-encrypted.** A personal cipher's fields are wrapped
///    under the user key (or under the cipher's own key, which is wrapped
///    under the user key -- [`crate::rest::sync`]'s step 5). An organisation
///    cipher's are wrapped under the org key. So the move is decrypt-all,
///    re-encrypt-all, which means the plaintext of every field of the item
///    exists in this process for the duration, and `rest::write`'s rule -- a
///    value that never decrypted must not be re-encrypted, because doing so
///    buries it -- becomes load-bearing for a whole item at once rather than
///    for one edited field.
/// 2. **`attachments` cannot come with it.** Each attachment has its own key,
///    wrapped under the cipher's, and this crate does not decrypt attachments
///    at all (`rest::sync`'s own doc says so). A share that left them behind
///    would silently lose files; a share that refused an item with
///    attachments is honest and is probably the right first version.
/// 3. **It is not reversible from here.** There is no "move back out" route:
///    the web vault does it by cloning into a personal item and deleting the
///    org one. So the confirmation in front of it has to say so.
/// 4. **The failure mode is the worst in the app.** If the `POST` half-lands
///    -- server takes the cipher, rejects the collection ids -- the item is
///    now encrypted under a key the *organisation* holds and filed nowhere.
///    It is still readable (the account has the org key), but it has left the
///    personal vault and no local state records that it was ever there.
///
/// None of that is a reason not to build it. It is a reason it is its own
/// slice with its own confirmation, its own refusal for attachment-carrying
/// items, and its own test for the half-landed write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Directory {
    organisations: Vec<Organisation>,
    collections: Vec<Collection>,
    /// `(organisation id, what is known about its members)`. A `Vec` and not
    /// a map for [`VaultKeys`]'s own reason, one level up: a user is in a
    /// handful of organisations at most, and a linear scan over four entries
    /// is not worth a hash.
    rosters: Vec<(String, Roster)>,
    /// Accepted-but-unconfirmed sharing orgs from `profile.organizationsNew`
    /// -- the recipient's "waiting for X to finish sharing".
    waiting: Vec<Organisation>,
}

/// **Nothing shared at all, as a `static`** -- so a caller that needs a
/// `&Directory` and has none can have one without allocating.
///
/// `sidebar::VaultLists` holds a borrow rather than an owned directory so
/// that it stays `Copy`, and its `live_only` constructor -- the one every
/// caller starts from, and the one every test in three files uses -- has no
/// directory to borrow. This is what it borrows. A `static` and not a `const`
/// because `&SOME_CONST` of a type that owns a `Vec` cannot be promoted to
/// `'static`; the `Vec::new()`s below are const, so the `static` itself costs
/// no initialiser and no allocation.
pub static NOTHING_SHARED: Directory = Directory {
    organisations: Vec::new(),
    collections: Vec::new(),
    rosters: Vec::new(),
    waiting: Vec::new(),
};

impl Directory {
    /// **Nothing shared at all** -- the whole answer for an account with no
    /// organisations, for a `bw serve` backend, and for a server that
    /// implements none of these routes.
    ///
    /// All three produce this, and they must: the rail asks only
    /// [`Self::is_empty`], so a section that is dead weight for an account
    /// with no organisations is structurally impossible rather than a rule
    /// the drawing code has to keep.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Whether there is anything at all to show.
    ///
    /// **Organisations, and deliberately not collections.** An organisation
    /// with no collections is a real thing and its row is still worth drawing
    /// -- items can be organisation-owned and filed in nothing. A collection
    /// with no organisation cannot happen, so the other direction is not a
    /// state to test for.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.organisations.is_empty()
    }

    /// Every organisation, in the order the server listed them.
    #[must_use]
    pub fn organisations(&self) -> &[Organisation] {
        &self.organisations
    }

    /// The organisations an organisations surface may show: every one but the
    /// sharing orgs, which are plumbing (spec 6.9).
    #[must_use]
    pub fn visible_organisations(&self) -> Vec<&Organisation> {
        self.organisations.iter().filter(|o| o.sharing.is_none()).collect()
    }

    /// Every sharing organisation this account is in, its own and others'.
    #[must_use]
    pub fn sharing_orgs(&self) -> Vec<&Organisation> {
        self.organisations.iter().filter(|o| o.sharing.is_some()).collect()
    }

    /// The ids of the sharing orgs this account shares through (`mine`), or
    /// of those others share with it through.
    #[must_use]
    pub fn sharing_org_ids(&self, mine: bool) -> Vec<String> {
        self.sharing_orgs()
            .into_iter()
            .filter(|o| o.sharing.as_ref().is_some_and(|s| s.mine == mine))
            .map(|o| o.id.clone())
            .collect()
    }

    /// This account's own sharing org: the first in server order, which on
    /// NodeWarden is creation order. The sharing engine prefers the id it
    /// cached (`sharing_state.json`) over this.
    #[must_use]
    pub fn my_sharing_org(&self) -> Option<&Organisation> {
        self.organisations.iter().find(|o| o.sharing.as_ref().is_some_and(|s| s.mine))
    }

    /// Sharing orgs this account has accepted and the sharer has not confirmed.
    #[must_use]
    pub fn waiting(&self) -> &[Organisation] {
        &self.waiting
    }

    /// The person collection for `email` in `org`, by decrypted name, case
    /// folded. Where two decrypt to one email, the first in server order.
    #[must_use]
    pub fn collection_named(&self, org: &str, email: &str) -> Option<&Collection> {
        let email = normalise_email(email);
        self.collections
            .iter()
            .find(|c| c.organization_id == org && c.name.as_deref().map(normalise_email) == Some(email.clone()))
    }

    /// The collections belonging to one organisation, in server order.
    #[must_use]
    pub fn collections_of(&self, organization_id: &str) -> Vec<&Collection> {
        self.collections.iter().filter(|c| c.organization_id == organization_id).collect()
    }

    /// What is known about one organisation's members.
    #[must_use]
    pub fn roster_of(&self, organization_id: &str) -> &Roster {
        self.rosters
            .iter()
            .find(|(id, _)| id == organization_id)
            .map_or(&Roster::Unknown, |(_, roster)| roster)
    }

    /// **The question this module exists for.**
    ///
    /// Pure, and over the item the window already holds: no request, no lock,
    /// no clock. A caller may ask it per row of a list without thinking about
    /// the cost.
    ///
    /// An item whose `organizationId` names an organisation this directory
    /// does not know is still [`Audience::Shared`] -- the item says it is
    /// owned by somebody, and answering `Personal` because the directory is
    /// incomplete would be the one wrong answer that matters. The
    /// organisation's label falls back to its id and the roster to `None`.
    #[must_use]
    pub fn audience_of(&self, item: &VaultItem) -> Audience {
        let Some(org_id) = organization_of(item) else {
            return Audience::Personal;
        };
        let filed_in = collection_ids_of(item);
        let organisation = self
            .organisations
            .iter()
            .find(|o| o.id == org_id)
            .map_or_else(|| org_id.to_string(), |o| o.label().to_string());
        if let Some(sharing) = self.organisations.iter().find(|o| o.id == org_id).and_then(|o| o.sharing.as_ref()) {
            return if sharing.mine {
                Audience::SharedWithPeople {
                    people: filed_in
                        .iter()
                        .filter_map(|id| self.collections.iter().find(|c| c.id == *id))
                        .filter_map(|c| c.name.clone())
                        .collect(),
                }
            } else {
                Audience::SharedWithMe { from: sharing.sharer.clone(), verified: sharing.verified }
            };
        }
        let collections = filed_in
            .iter()
            .filter_map(|id| self.collections.iter().find(|c| c.id == *id))
            .map(|c| c.label().to_string())
            .collect();
        let others = match self.roster_of(org_id) {
            Roster::Unknown => None,
            // Anyone past the invitation counts as a viewer -- the rule this
            // count always had (status "not zero"); a member still waiting
            // for the key is about to see it. A revoked member sees nothing
            // until restored, and is not counted (fix round 2, m1).
            Roster::Known(members) => Some(
                members
                    .iter()
                    .filter(|m| !matches!(m.status, MemberStatus::Invited | MemberStatus::Revoked) && m.reaches(&filed_in))
                    .count()
                    // The viewer. See `Audience::Shared::others`.
                    .saturating_sub(1),
            ),
        };
        Audience::Shared { organisation, collections, others }
    }

    /// The directory a sync carries, with every roster still
    /// [`Roster::Unknown`].
    ///
    /// `keys` is needed for exactly one thing -- a collection's name, which
    /// is wrapped under its organisation's key. A collection whose
    /// organisation has no usable key (it failed to unwrap, and
    /// [`VaultKeys::unwrap_from`] skipped it rather than failing the sync)
    /// keeps a `None` name and is still listed: the row is worth having even
    /// unnamed, because the *items* behind it are the thing the user came
    /// for and they may well decrypt.
    #[must_use]
    pub fn from_sync(response: &SyncResponse, keys: &VaultKeys) -> Self {
        let account_email = response.profile.as_ref().and_then(|p| p.email.clone()).unwrap_or_default();
        // Whether `org` is a sharing organisation, and whose: its name's
        // claim (`sharing_mark`), which `attest_received` may replace with
        // the roster's word. Shared between the confirmed organisations below
        // and `organizationsNew`'s not-yet-confirmed ones.
        let mark = |org: &crate::rest::sync::Organization| {
            sharing_mark(org.name.as_deref().and_then(sharer_of), org.is_owner(), &account_email)
        };

        let organisations: Vec<Organisation> = response
            .profile
            .as_ref()
            .map(|profile| {
                profile
                    .organizations
                    .iter()
                    .map(|org| Organisation {
                        id: org.id.clone(),
                        name: org.name.clone(),
                        // A server that did not say is read as enabled. See
                        // `rest::sync::Organization::enabled`.
                        enabled: org.enabled.unwrap_or(true),
                        sharing: mark(org),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let collections = response
            .collections
            .iter()
            .filter_map(|raw| map_collection(raw, keys))
            .collect();

        let rosters = organisations.iter().map(|o| (o.id.clone(), Roster::Unknown)).collect();

        // `organizationsNew` carries every accepted-or-confirmed membership;
        // `organizations` above is confirmed only. What is in the first and
        // not the second is a sharing org this account has accepted and the
        // sharer has not yet confirmed -- "waiting for X to finish sharing".
        // Only ever somebody else's: this account's own sharing org is
        // created already confirmed, so it can never appear only here.
        let waiting: Vec<Organisation> = response
            .profile
            .as_ref()
            .map(|profile| {
                profile
                    .organizations_new
                    .iter()
                    .filter(|org| !profile.organizations.iter().any(|confirmed| confirmed.id == org.id))
                    .filter_map(|org| {
                        let sharing = mark(org)?;
                        (!sharing.mine).then(|| Organisation {
                            id: org.id.clone(),
                            name: org.name.clone(),
                            enabled: org.enabled.unwrap_or(true),
                            sharing: Some(sharing),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Self { organisations, collections, rosters, waiting }
    }

    /// Replaces what is known about one organisation's members.
    ///
    /// Takes the raw JSON rather than a parsed list, so that
    /// [`crate::rest::api`] holds no opinion about what a member is and this
    /// module holds all of it -- the same split `fetch_cipher` and
    /// `decrypt_cipher` already have.
    ///
    /// An answer this cannot read leaves the roster [`Roster::Unknown`]. It
    /// does **not** become `Known(vec![])`: see [`Roster`] for why that
    /// difference is the whole reason the type has two variants.
    pub fn set_roster(&mut self, organization_id: &str, answer: &Value) {
        let Some(members) = map_members(answer) else {
            return;
        };
        match self.rosters.iter_mut().find(|(id, _)| id == organization_id) {
            Some((_, slot)) => *slot = Roster::Known(members),
            None => self.rosters.push((organization_id.to_string(), Roster::Known(members))),
        }
    }

    /// **The whole fetch**: a sync's directory, plus one roster request per
    /// organisation.
    ///
    /// The sync is the caller's, already made and already parsed -- this
    /// costs no round trip of its own. **An account with no organisations
    /// makes no request at all**, which is the case this is arranged for; the
    /// loop simply does not run.
    ///
    /// Every roster failure is swallowed to [`Roster::Unknown`] by
    /// [`Self::set_roster`] not being reached. Nothing here can fail, and
    /// that is the signature: a server that implements none of this hands
    /// back a directory with organisations and collections read out of the
    /// sync (or an empty one, if it sends neither), and the app is exactly
    /// where it was.
    #[must_use]
    pub fn load(
        client: &RestClient,
        session: &mut Session,
        response: &SyncResponse,
        keys: &VaultKeys,
    ) -> Self {
        let mut directory = Self::from_sync(response, keys);
        // **Not other people's sharing orgs.** A recipient is a plain member,
        // who may not read `/users` on any server -- a request per org per
        // sync for nothing. Who shares them is asked of `mini-details`
        // instead, where the server allows it (`Self::attest_received`).
        let wanted: Vec<String> = directory
            .organisations
            .iter()
            .filter(|o| o.sharing.as_ref().is_none_or(|s| s.mine))
            .map(|o| o.id.clone())
            .collect();
        for id in wanted {
            if let Ok(answer) = client.fetch_organization_members(session, &id) {
                directory.set_roster(&id, &answer);
            }
        }
        directory
    }

    /// **Who shares each received sharing org, on the server's word where it
    /// gives one** (official-path spec §4.3).
    ///
    /// Official Bitwarden lets every member read `GET …/users/mini-details`
    /// (`[Authorize<MemberOrProviderRequirement>]`). There the sharer is the
    /// org's one confirmed owner -- whatever the name claims, so a forged
    /// "Shared by boss@" says who really owns it -- and the org is marked
    /// verified. Anything else leaves the name's claim, unverified:
    ///
    /// - two confirmed owners, or none -- counted BEFORE an email is looked
    ///   at, so a blank-email second owner cannot make the other "the one"
    ///   (fix round 1, m4);
    /// - an owner row with no `status` at all: only an explicit 2 is
    ///   confirmed here ([`confirmed_owner_emails`]);
    /// - the one owner being this account itself: an org it owns is not one
    ///   someone else shares with it (fix round 1, m5).
    ///
    /// Vaultwarden and NodeWarden answer a plain member 404 (or 403). That
    /// answer, before any roster has answered this session, ends the asking:
    /// no other org on that server will answer differently, and each would
    /// cost a request on every whole read. **After** a roster has answered,
    /// a 404 or 403 is about that one org -- deleted, or this account no
    /// longer in it -- which stays unverified while the rest are still asked
    /// (fix round 1, m3).
    ///
    /// **Each answered roster is asked once a session** (fix round 1, m12):
    /// `rosters.owners` keeps its answer by org id, and a later read applies
    /// it without a request. An org that has left the received set is
    /// dropped from it, so one that comes back is asked again. A request
    /// that failed any other way is not kept and is asked again next read.
    ///
    /// `a_received_orgs_sharer_is_read_off_a_roster_a_member_may_read` and
    /// its neighbours hold this.
    pub fn attest_received(&mut self, client: &RestClient, session: &mut Session, account_email: &str, rosters: &mut ReceivedRosters) {
        let received: Vec<String> = self
            .organisations
            .iter()
            .filter(|o| o.sharing.as_ref().is_some_and(|s| !s.mine))
            .map(|o| o.id.clone())
            .collect();
        rosters.owners.retain(|id, _| received.contains(id));
        let account = normalise_email(account_email);
        for id in received {
            let owner = match rosters.owners.get(&id) {
                Some(answered) => answered.clone(),
                None if rosters.readable == Some(false) => None,
                None => match client.fetch_organization_mini_details(session, &id) {
                    Ok(answer) => match confirmed_owner_emails(&answer) {
                        Some(owners) => {
                            rosters.readable = Some(true);
                            let owner = the_one_owner(&owners, &account);
                            rosters.owners.insert(id.clone(), owner.clone());
                            owner
                        }
                        None => None,
                    },
                    Err(RestError::Status(403 | 404)) if rosters.readable != Some(true) => {
                        rosters.readable = Some(false);
                        None
                    }
                    Err(_) => None,
                },
            };
            if let (Some(owner), Some(org)) = (owner, self.organisations.iter_mut().find(|o| o.id == id)) {
                org.sharing = Some(SharingOrg { sharer: owner, mine: false, verified: true });
            }
        }
    }

    /// **This account's own sharing org is never received from anyone**
    /// (DW1 review, M3; fix round 1, m11). `organization_id` is the org this
    /// PC made or the user adopted (`Sharing::own_org_pin`): if the profile
    /// now lists it in a received org's shape -- renamed for someone else,
    /// this account no longer its owner -- it is drawn as the ordinary
    /// organisation it is, so [`Self::audience_of`] never says "Shared by"
    /// of it, and it is never waited on. Its own mark is left alone.
    pub fn not_received(&mut self, organization_id: &str) {
        for org in self.organisations.iter_mut().filter(|o| o.id == organization_id) {
            if org.sharing.as_ref().is_some_and(|s| !s.mine) {
                org.sharing = None;
            }
        }
        self.waiting.retain(|o| o.id != organization_id);
    }
}

/// **What this session has learned about received orgs' rosters**
/// ([`Directory::attest_received`]), kept by the sharing engine between whole
/// reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceivedRosters {
    /// `Some(true)`: a member-readable roster has answered here.
    /// `Some(false)`: a member was refused before any answered, so this
    /// server keeps rosters to managers and nothing more is asked. `None`:
    /// nothing learned yet.
    pub readable: Option<bool>,
    /// By org id, an answered roster's word: its one confirmed owner, or
    /// `None` where it named no single owner (left unverified).
    pub owners: std::collections::BTreeMap<String, Option<String>>,
}

/// The emails of a roster answer's **confirmed** owners, blank ones
/// included so they are counted. `None` for an answer that is not a roster.
///
/// Only a row that says `status: 2` is confirmed here. [`map_member`] reads
/// a missing status as confirmed, which is right for counting who can see an
/// item and wrong for naming who owns an organisation: an owner row with no
/// status is not the server saying it holds the org key (fix round 1, m4).
fn confirmed_owner_emails(answer: &Value) -> Option<Vec<String>> {
    let rows = match answer.get("data") {
        Some(Value::Array(rows)) => rows,
        _ => answer.as_array()?,
    };
    Some(
        rows.iter()
            .filter(|row| row.get("status").and_then(Value::as_i64) == Some(2))
            .filter_map(map_member)
            .filter(|m| m.role == "owner")
            .map(|m| m.email)
            .collect(),
    )
}

/// The sharer a roster names: its one confirmed owner, when there is exactly
/// one, with an email, and it is not this account.
fn the_one_owner(owners: &[String], account: &str) -> Option<String> {
    let [owner] = owners else {
        return None;
    };
    let owner = normalise_email(owner);
    (!owner.is_empty() && owner != account).then_some(owner)
}

/// The organisation that owns this item, or `None` for a personal one.
///
/// **Read off [`VaultItem::other`], where it already is.** `organizationId`
/// is not a modelled field and does not need to be: [`crate::rest::sync`]'s
/// mapper carries every key it does not understand through `other` verbatim,
/// so this fact has been in every item this app has held since the REST
/// backend landed. Modelling it would mean a new field on `VaultItem`, a new
/// `skip_serializing_if`, and a new thing for `rest::write` to get right on
/// every `PUT` -- for a value nothing writes.
///
/// A `null` or an empty string is `None`. NodeWarden's `normalizeOptionalId`
/// sends `null`; a server that sent `""` means the same thing, and an item
/// owned by an organisation with no id is not an item this app can say
/// anything true about.
#[must_use]
pub fn organization_of(item: &VaultItem) -> Option<&str> {
    item.other
        .get("organizationId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

/// The collections this item is filed in.
///
/// [`organization_of`]'s reasoning applied to the other half of the fact:
/// `collectionIds` rides `VaultItem::other` already. A missing key, a `null`
/// and an empty array are all the empty slice -- an organisation item filed
/// in nothing is a real state (see [`Member::reaches`]) and is not
/// distinguishable from a server that omitted the key, so they are not
/// distinguished.
#[must_use]
pub fn collection_ids_of(item: &VaultItem) -> Vec<&str> {
    item.other
        .get("collectionIds")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).filter(|id| !id.is_empty()).collect())
        .unwrap_or_default()
}

/// One collection off the wire.
///
/// Returns `None` only for a value that is not an object, has no `id`, or
/// names no organisation -- a collection belonging to nothing cannot be filed
/// under an organisation row and would be a row with no parent.
fn map_collection(raw: &Value, keys: &VaultKeys) -> Option<Collection> {
    let object = raw.as_object()?;
    let id = object.get("id").and_then(Value::as_str)?.to_string();
    let organization_id = object
        .get("organizationId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?
        .to_string();
    let read = object
        .get("name")
        .and_then(Value::as_str)
        .and_then(|raw| collection_name(raw, keys.organization(&organization_id)));
    let (name, authenticated) = match read {
        Some((name, authenticated)) => (Some(name), authenticated),
        None => (None, false),
    };
    Some(Collection { id, organization_id, name, authenticated })
}

/// A collection's `name`, which is **ciphertext on Bitwarden and plaintext on
/// NodeWarden**, read without the caller having to know which server answered.
///
/// The rule is the parse, and it is a sound discriminator rather than a
/// guess: an [`EncString`] is `type.b64|b64|b64`, and a name a human typed
/// parses as one only if it begins `2.` or `4.` and every part is valid
/// base64 of exactly the right length. "Engineering" does not. So:
///
/// * does not parse -> it is a plaintext name, taken verbatim;
/// * parses and decrypts -> the plaintext inside;
/// * parses and does **not** decrypt -> `None`, which draws as
///   [`UNREADABLE_NAME`].
///
/// The third case is the one that matters and it is why this is not
/// `unwrap_or(raw)`: falling back to the raw text there would paint
/// `2.aB9d...|...|...` into the rail as though it were a collection's name.
///
/// The `bool` is [`Collection::authenticated`]: `true` in the decrypt branch
/// alone.
fn collection_name(raw: &str, key: Option<&SymmetricKey>) -> Option<(String, bool)> {
    let Ok(enc) = raw.parse::<EncString>() else {
        return Some((raw.to_string(), false));
    };
    let key = key?;
    let bytes = decrypt(key, &enc).ok()?;
    std::str::from_utf8(&bytes).ok().map(|name| (name.to_string(), true))
}

/// A members answer, read out of whichever envelope arrived.
///
/// `{"object":"list","data":[...]}` is what both NodeWarden and Bitwarden
/// send; a bare array is read too, because the envelope is presentation and
/// nothing about who is in an organisation turns on which one arrived. This
/// is [`crate::rest::api`]'s own "tolerant about the envelope, strict about
/// the item" rule, applied to the one route that module does not map.
///
/// `None` -- rather than an empty list -- for anything else, including a
/// `{"message":"Not found"}` error body that arrived with a 200. See
/// [`Roster`] on why that distinction is load-bearing.
///
/// `pub(crate)` for the sharing engine, which reads a fresh roster through the same reader.
pub(crate) fn map_members(answer: &Value) -> Option<Vec<Member>> {
    let rows = match answer.get("data") {
        Some(Value::Array(rows)) => rows,
        _ => answer.as_array()?,
    };
    Some(rows.iter().filter_map(map_member).collect())
}

/// One member.
///
/// `None` for a row that is not an object or carries no id: a member this app
/// cannot name is a member it cannot count without double-counting, since two
/// idless rows are indistinguishable.
fn map_member(raw: &Value) -> Option<Member> {
    let object = raw.as_object()?;
    let id = object.get("id").and_then(Value::as_str)?.to_string();
    // **Two row shapes, one reader.** `/users` rows (official, NodeWarden from
    // slice 1) name the account in `userId` and say 0/1/2 in `status`.
    // NodeWarden's older `/members` rows ARE the account -- `id` is the user
    // id -- and say "accepted" as status 1 with `encryptedOrgKey: null`, which
    // the old reader counted as confirmed. That was right for counting viewers
    // and wrong for confirming (spec 3.2).
    let legacy = object.contains_key("encryptedOrgKey");
    let status = match object.get("status").and_then(Value::as_i64) {
        // A server that sent no status is read as confirmed: the row is in
        // the roster, and discounting it would under-count who can see an
        // item.
        None => MemberStatus::Confirmed,
        Some(0) => MemberStatus::Invited,
        Some(1) if legacy => {
            if object.get("encryptedOrgKey").and_then(Value::as_str).is_some_and(|k| !k.is_empty()) {
                MemberStatus::Confirmed
            } else {
                MemberStatus::Accepted
            }
        }
        Some(1) => MemberStatus::Accepted,
        Some(status) if status < 0 => MemberStatus::Revoked,
        Some(_) => MemberStatus::Confirmed,
    };
    let user_id = match object.get("userId") {
        Some(value) => value.as_str().filter(|s| !s.is_empty()).map(str::to_string),
        None if legacy => Some(id.clone()),
        None => None,
    };
    // NodeWarden writes the role as a word and a constant `type: 0` beside it;
    // official rows carry only the number. The word wins.
    let role = match object.get("role").and_then(Value::as_str) {
        Some(role) => role.to_ascii_lowercase(),
        None => match object.get("type").and_then(Value::as_i64) {
            Some(0) => "owner",
            Some(1) => "admin",
            Some(3) => "manager",
            Some(4) => "custom",
            _ => "member",
        }
        .to_string(),
    };
    let mut collections = Vec::new();
    let mut read_only = Vec::new();
    let mut manage = Vec::new();
    for entry in object.get("collections").and_then(Value::as_array).into_iter().flatten() {
        // Bare id strings (NodeWarden's older rows) or `{id, readOnly, manage, ..}`.
        let Some(cid) = entry.as_str().or_else(|| entry.get("id").and_then(Value::as_str)).filter(|id| !id.is_empty())
        else {
            continue;
        };
        if entry.get("readOnly").and_then(Value::as_bool) == Some(true) {
            read_only.push(cid.to_string());
        }
        if entry.get("manage").and_then(Value::as_bool) == Some(true) {
            manage.push(cid.to_string());
        }
        collections.push(cid.to_string());
    }
    Some(Member {
        id,
        user_id,
        email: object.get("email").and_then(Value::as_str).unwrap_or_default().to_string(),
        name: object.get("name").and_then(Value::as_str).map(str::to_string),
        role,
        status,
        collections,
        read_only,
        manage,
        invitation_expires: object
            .get("invitationExpirationDate")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

// ---- the directory on the wire ----------------------------------------------
//
// **The daemon owns the vault, and so it owns this too.** A window reading the
// daemon's vault (`crate::daemon_link`) makes no sync of its own, so nothing
// in its process ever builds a directory -- and its rail drew no
// organisations at all. The daemon serves its own as `GET /organizations`
// (`crate::vault_api`), in this one shape, and the window holds what it is
// handed exactly as it would hold one it had built.
//
// Everything a directory holds crosses: the collection names already
// decrypted, and the rosters -- member emails and roles -- because `audience_
// of` is the question a client asks of it, and a directory without them
// answers "unknown" where an unlinked window answers a count. Nothing here is
// a key or a vault item. A client-agnostic shape: organisations, collections,
// rosters, and nothing about which surface draws them.

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDirectory {
    organisations: Vec<WireOrganisation>,
    collections: Vec<WireCollection>,
    rosters: Vec<WireRoster>,
    #[serde(default)]
    waiting: Vec<WireOrganisation>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOrganisation {
    id: String,
    name: Option<String>,
    enabled: bool,
    #[serde(default)]
    sharer: Option<String>,
    #[serde(default)]
    mine: bool,
    /// [`SharingOrg::verified`]. Absent in a body from before it existed, and
    /// read as `false`: unverified is the safe default.
    #[serde(default)]
    verified: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCollection {
    id: String,
    organization_id: String,
    name: Option<String>,
    /// [`Collection::authenticated`]. Absent in a body from before it
    /// existed, and read as `false`: unauthenticated is the safe default.
    #[serde(default)]
    authenticated: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRoster {
    organization_id: String,
    /// `None` is [`Roster::Unknown`] -- not an empty list, for that type's
    /// whole reason.
    members: Option<Vec<WireMember>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMember {
    id: String,
    #[serde(default)]
    user_id: Option<String>,
    email: String,
    name: Option<String>,
    role: String,
    #[serde(default = "confirmed_status")]
    status: MemberStatus,
    collections: Vec<String>,
    #[serde(default)]
    read_only: Vec<String>,
    #[serde(default)]
    manage: Vec<String>,
    #[serde(default)]
    invitation_expires: Option<String>,
}

/// [`WireMember::status`]'s default -- a wire row from before this field
/// existed (the daemon's own cache, or `daemon_link`'s fixed test JSON) said
/// nothing about status and meant confirmed: the old wire's `confirmed: bool`
/// had no other value.
fn confirmed_status() -> MemberStatus {
    MemberStatus::Confirmed
}

/// One [`Organisation`], to the wire. Shared by `organisations` and `waiting`,
/// which are the same shape wearing two different hats.
fn organisation_to_wire(o: &Organisation) -> WireOrganisation {
    WireOrganisation {
        id: o.id.clone(),
        name: o.name.clone(),
        enabled: o.enabled,
        sharer: o.sharing.as_ref().map(|s| s.sharer.clone()),
        mine: o.sharing.as_ref().is_some_and(|s| s.mine),
        verified: o.sharing.as_ref().is_some_and(|s| s.verified),
    }
}

/// The inverse of [`organisation_to_wire`].
fn organisation_from_wire(o: WireOrganisation) -> Organisation {
    Organisation {
        id: o.id,
        name: o.name,
        enabled: o.enabled,
        sharing: o.sharer.map(|sharer| SharingOrg { sharer, mine: o.mine, verified: o.verified }),
    }
}

impl Directory {
    /// This directory as the JSON `GET /organizations` answers with.
    #[must_use]
    pub fn to_body(&self) -> Value {
        let wire = WireDirectory {
            organisations: self.organisations.iter().map(organisation_to_wire).collect(),
            collections: self
                .collections
                .iter()
                .map(|c| WireCollection {
                    id: c.id.clone(),
                    organization_id: c.organization_id.clone(),
                    name: c.name.clone(),
                    authenticated: c.authenticated,
                })
                .collect(),
            rosters: self
                .rosters
                .iter()
                .map(|(organization_id, roster)| WireRoster {
                    organization_id: organization_id.clone(),
                    members: match roster {
                        Roster::Unknown => None,
                        Roster::Known(members) => Some(
                            members
                                .iter()
                                .map(|m| WireMember {
                                    id: m.id.clone(),
                                    user_id: m.user_id.clone(),
                                    email: m.email.clone(),
                                    name: m.name.clone(),
                                    role: m.role.clone(),
                                    status: m.status,
                                    collections: m.collections.clone(),
                                    read_only: m.read_only.clone(),
                                    manage: m.manage.clone(),
                                    invitation_expires: m.invitation_expires.clone(),
                                })
                                .collect(),
                        ),
                    },
                })
                .collect(),
            waiting: self.waiting.iter().map(organisation_to_wire).collect(),
        };
        serde_json::to_value(wire).unwrap_or(Value::Null)
    }

    /// A directory read back out of [`Self::to_body`]'s JSON.
    ///
    /// # Errors
    ///
    /// A body that is not a directory.
    pub fn from_body(body: Value) -> Result<Self, String> {
        let wire: WireDirectory =
            serde_json::from_value(body).map_err(|e| format!("not a sharing directory: {e}"))?;
        Ok(Self {
            organisations: wire.organisations.into_iter().map(organisation_from_wire).collect(),
            collections: wire
                .collections
                .into_iter()
                .map(|c| Collection { id: c.id, organization_id: c.organization_id, name: c.name, authenticated: c.authenticated })
                .collect(),
            rosters: wire
                .rosters
                .into_iter()
                .map(|r| {
                    let roster = match r.members {
                        None => Roster::Unknown,
                        Some(members) => Roster::Known(
                            members
                                .into_iter()
                                .map(|m| Member {
                                    id: m.id,
                                    user_id: m.user_id,
                                    email: m.email,
                                    name: m.name,
                                    role: m.role,
                                    status: m.status,
                                    collections: m.collections,
                                    read_only: m.read_only,
                                    manage: m.manage,
                                    invitation_expires: m.invitation_expires,
                                })
                                .collect(),
                        ),
                    };
                    (r.organization_id, roster)
                })
                .collect(),
            waiting: wire.waiting.into_iter().map(organisation_from_wire).collect(),
        })
    }
}

// ---- where the directory is held --------------------------------------------

/// The one held directory. See the module docs for why it is here rather than
/// threaded through `VaultBackend`.
static HELD: Mutex<Option<Arc<Directory>>> = Mutex::new(None);

/// Stores `directory` as this process's current one.
///
/// Called by [`crate::rest::backend::RestBackend::synced`], which builds it,
/// and by `crate::daemon_link`'s backend, which is handed the daemon's own
/// alongside the vault it loads -- so in both kinds of process "the directory
/// describes the vault the window is drawing" is true by construction rather
/// than by scheduling.
pub fn remember(directory: Directory) {
    let mut held = HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *held = Some(Arc::new(directory));
}

/// The current directory, or an empty one.
///
/// **Never an `Option`**, and that is the whole ergonomics of the feature: a
/// `bw serve` account, a REST account that has not synced yet, and a REST
/// account on a server with no organisation routes are three different
/// situations that want exactly one behaviour -- draw nothing -- and an
/// `Option` would make three call sites each decide that again.
///
/// An `Arc` clone, so a frame closure holds the lock for the length of one
/// pointer copy and never across a paint.
#[must_use]
pub fn current() -> Arc<Directory> {
    let held = HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    held.as_ref().map_or_else(|| Arc::new(Directory::empty()), Arc::clone)
}

/// Puts the held directory back to nothing.
///
/// **For a lock and for an account switch**, on exactly
/// [`crate::rest::send`]'s `active_account` reasoning: a directory taken for
/// one account is a statement about somebody else's sharing the moment the
/// account changes, and a rail that kept drawing `Engineering` after a switch
/// would be naming an organisation the signed-in user may not be in.
///
/// Also `pub` for the tests in this file and in `vault_window`, which is the
/// honest reason it is not `pub(crate)`: a process-wide slot that tests
/// cannot reset is a slot whose tests depend on their own order.
pub fn forget() {
    let mut held = HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *held = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rest::api::{Device, RestClient, RestError};
    use crate::rest::crypto::encrypt;
    use crate::rest::sync::tests::keys_with_organisation;
    use serde_json::json;

    const ORG: &str = "11111111-1111-1111-1111-111111111111";
    const COLLECTION: &str = "22222222-2222-2222-2222-222222222222";

    /// Sixty-four bytes of a user key, and sixty-four of an organisation's.
    /// Invented; nothing here reaches a real server or a real vault.
    fn keys() -> VaultKeys {
        keys_with_organisation(&[7u8; 64], ORG, &[9u8; 64])
    }

    /// One item as the window holds it: the two facts this module reads ride
    /// `other`, which is where `rest::sync`'s mapper leaves them.
    fn item(organization_id: Option<&str>, collections: &[&str]) -> VaultItem {
        let mut other = serde_json::Map::new();
        other.insert(
            "organizationId".to_string(),
            organization_id.map_or(Value::Null, |id| Value::String(id.to_string())),
        );
        other.insert(
            "collectionIds".to_string(),
            Value::Array(collections.iter().map(|id| Value::String((*id).to_string())).collect()),
        );
        VaultItem {
            id: "item-1".to_string(),
            name: "Shared login".to_string(),
            fields: Vec::new(),
            login: None,
            card: None,
            identity: None,
            ssh_key: None,
            notes: None,
            item_type: Some(1),
            folder_id: None,
            favorite: false,
            other,
        }
    }

    /// An item carrying neither key at all -- the shape a server that sends
    /// no organisation fields produces.
    fn bare_item() -> VaultItem {
        let mut bare = item(None, &[]);
        bare.other.clear();
        bare
    }

    /// A sync payload with one organisation and one collection in it. `name`
    /// on the collection is passed through verbatim so a caller can hand
    /// either ciphertext or plaintext.
    fn sync_payload(collection_name: &str) -> SyncResponse {
        serde_json::from_value(json!({
            "profile": {
                "key": "2.aaa|bbb|ccc",
                "organizations": [
                    { "id": ORG, "name": "Engineering", "enabled": true, "key": "4.zzz" }
                ]
            },
            "ciphers": [],
            "folders": [],
            "collections": [
                { "id": COLLECTION, "organizationId": ORG, "name": collection_name,
                  "object": "collection" }
            ]
        }))
        .expect("the fixture parses")
    }

    /// **The zero-organisation case, which is this owner's own.**
    ///
    /// A sync from an account that has never touched organisations carries no
    /// `collections` key at all and an empty `organizations` array. Three
    /// things are asserted about it and the third is the one the rail depends
    /// on: the parse survives, the directory is empty, and `is_empty` says so
    /// -- which is the single condition `sidebar::draw_organisations` returns
    /// on, so an empty directory is a rail with no section in it.
    #[test]
    fn an_account_with_no_organisations_has_an_empty_directory() {
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": { "key": "2.aaa|bbb|ccc", "organizations": [] },
            "ciphers": [],
            "folders": []
        }))
        .expect("a sync with no collections key at all still parses");
        let directory = Directory::from_sync(&response, &keys());

        assert!(directory.is_empty(), "an account with no organisations has a directory: {directory:?}");
        assert!(directory.organisations().is_empty());
        assert!(directory.collections_of(ORG).is_empty());
        // And the question every surface asks is answered without one.
        assert_eq!(directory.audience_of(&item(None, &[])), Audience::Personal);
    }

    /// **`collections: null` must not fail the whole sync**, which is the
    /// vault. `SyncResponse`'s own doc has always said a server without
    /// organisations "sends no `collections`, or sends `null`"; until this
    /// field existed that sentence cost nothing, and a plain
    /// `#[serde(default)]` would have turned the second half of it into a
    /// vault that will not load.
    #[test]
    fn a_null_collections_array_does_not_fail_the_sync() {
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": { "key": "2.aaa|bbb|ccc", "organizations": [] },
            "ciphers": [],
            "folders": [],
            "collections": Value::Null
        }))
        .expect("`collections: null` fails the whole sync, which is the vault");
        assert!(response.collections.is_empty());
    }

    /// **A collection name is ciphertext on Bitwarden and plaintext on
    /// NodeWarden, and both are read.** The third case is the one that
    /// matters: ciphertext this account cannot open must NOT be painted into
    /// the rail as though it were a name.
    #[test]
    fn a_collection_name_is_read_whether_it_is_ciphertext_or_plaintext() {
        let keys = keys();
        let org_key = keys.organization(ORG).expect("the fixture holds an org key").clone();
        let sealed = encrypt(&org_key, b"Shared credentials").expect("the seal").to_string();

        // Ciphertext under the organisation's key.
        let directory = Directory::from_sync(&sync_payload(&sealed), &keys);
        assert_eq!(directory.collections_of(ORG)[0].label(), "Shared credentials");

        // Plaintext, which is what this owner's own server stores.
        let directory = Directory::from_sync(&sync_payload("Shared credentials"), &keys);
        assert_eq!(directory.collections_of(ORG)[0].label(), "Shared credentials");

        // Ciphertext under somebody else's key: the row survives, and it does
        // not paint `2.aB9d...|...|...` as a collection's name.
        let stranger = keys_with_organisation(&[7u8; 64], "other-org", &[3u8; 64]);
        let sealed_elsewhere = encrypt(
            stranger.organization("other-org").expect("the stranger's key"),
            b"Shared credentials",
        )
        .expect("the seal")
        .to_string();
        let directory = Directory::from_sync(&sync_payload(&sealed_elsewhere), &keys);
        let collection = directory.collections_of(ORG)[0];
        assert_eq!(collection.name, None);
        assert_eq!(collection.label(), UNREADABLE_NAME);
        assert!(
            !collection.label().contains('|'),
            "a ciphertext reached the rail as a collection name: {:?}",
            collection.label()
        );
    }

    /// **The whole answer: who else can see this item.**
    ///
    /// Four members, and every one of them is here to make a different point.
    /// The owner is listed against NO collections and must still be counted,
    /// which is the reason `Member::reaches_everything` exists at all: a
    /// count that only intersected collection lists would report zero other
    /// viewers on an item the organisation's owner is reading right now.
    #[test]
    fn the_audience_counts_everyone_who_reaches_the_item_and_not_the_viewer() {
        let mut directory = Directory::from_sync(&sync_payload("Shared credentials"), &keys());
        directory.set_roster(
            ORG,
            &json!({ "object": "list", "data": [
                // Reaches everything, listed against nothing.
                { "id": "u-owner", "email": "owner@example.invalid", "role": "owner",
                  "status": 1, "collections": [] },
                // Reaches it by being listed against the collection.
                { "id": "u-in", "email": "in@example.invalid", "role": "member",
                  "status": 1, "collections": [COLLECTION] },
                // In the organisation, not in this collection.
                { "id": "u-out", "email": "out@example.invalid", "role": "member",
                  "status": 1, "collections": ["some-other-collection"] },
                // Invited and never accepted: cannot see anything yet.
                { "id": "u-pending", "email": "pending@example.invalid", "role": "member",
                  "status": 0, "collections": [COLLECTION] }
            ]}),
        );

        let Audience::Shared { organisation, collections, others } =
            directory.audience_of(&item(Some(ORG), &[COLLECTION]))
        else {
            panic!("an organisation-owned item read as personal");
        };
        assert_eq!(organisation, "Engineering");
        assert_eq!(collections, vec!["Shared credentials".to_string()]);
        // Owner + the listed member = 2 reachers, minus the viewer = 1.
        assert_eq!(others, Some(1), "the count is wrong about who can see this item");

        // An organisation item filed in NO collection is reachable only by the
        // members who reach everything -- which is one, and that one is the
        // viewer. "0 other people" is the true answer, not a bug.
        let Audience::Shared { collections, others, .. } =
            directory.audience_of(&item(Some(ORG), &[]))
        else {
            panic!("an organisation-owned item read as personal");
        };
        assert!(collections.is_empty());
        assert_eq!(others, Some(0));
    }

    /// **The directory survives the wire whole** -- organisations, decrypted
    /// collection names, a known roster and an unknown one -- so a window
    /// reading the daemon's vault answers `audience_of` exactly as a window
    /// that synced for itself does.
    #[test]
    fn a_directory_read_back_off_the_wire_is_the_same_directory() {
        let mut directory = Directory::from_sync(&sync_payload("Shared credentials"), &keys());
        directory.rosters.push(("org-unknown".to_string(), Roster::Unknown));
        directory.set_roster(
            ORG,
            &json!({ "object": "list", "data": [
                { "id": "u-owner", "email": "owner@example.invalid", "name": "Owner",
                  "role": "owner", "status": 1, "collections": [] },
                { "id": "u-in", "email": "in@example.invalid", "role": "member",
                  "status": 1, "collections": [COLLECTION] }
            ]}),
        );
        let back = Directory::from_body(directory.to_body()).expect("reads back");
        assert_eq!(back, directory);
        assert_eq!(back.roster_of("org-unknown"), &Roster::Unknown, "unknown became known");
        assert_eq!(
            back.audience_of(&item(Some(ORG), &[COLLECTION])),
            directory.audience_of(&item(Some(ORG), &[COLLECTION]))
        );
        // And an empty one is empty, which is the owner's own account.
        assert!(Directory::from_body(Directory::empty().to_body()).expect("reads back").is_empty());
        assert!(Directory::from_body(json!({ "nope": 1 })).is_err());
    }

    /// **An unknown roster is not a roster of nobody**, and this is the whole
    /// reason [`Roster`] has two variants rather than being an
    /// `Option<Vec<Member>>` whose empty case means two opposite things.
    ///
    /// A server that will not answer the members route leaves `others` as
    /// `None` -- "this app does not know" -- which is what a surface draws as
    /// nothing at all. `Some(0)` would be a claim, and the wrong one.
    #[test]
    fn an_unknown_roster_is_not_a_roster_of_nobody() {
        let mut directory = Directory::from_sync(&sync_payload("Shared credentials"), &keys());
        assert_eq!(directory.roster_of(ORG), &Roster::Unknown);
        let Audience::Shared { others, .. } = directory.audience_of(&item(Some(ORG), &[COLLECTION]))
        else {
            panic!("shared item read as personal");
        };
        assert_eq!(others, None, "an unfetched roster claimed a number");

        // A body that is not a list -- an error object that arrived with a
        // 200, say -- leaves it unknown too, rather than becoming `Known([])`.
        directory.set_roster(ORG, &json!({ "message": "Not found" }));
        assert_eq!(directory.roster_of(ORG), &Roster::Unknown);

        // And a real organisation of one is a DIFFERENT state, which is the
        // half that makes the distinction worth having.
        directory.set_roster(ORG, &json!({ "object": "list", "data": [] }));
        assert_eq!(directory.roster_of(ORG), &Roster::Known(Vec::new()));
    }

    /// An item is personal, or it is shared. **An item naming an organisation
    /// this directory has never heard of is still shared** -- answering
    /// `Personal` because the directory is incomplete is the one wrong answer
    /// that matters, because it is the one that tells a user a shared secret
    /// is theirs alone.
    #[test]
    fn an_unknown_organisation_is_still_shared() {
        let directory = Directory::from_sync(&sync_payload("Shared credentials"), &keys());
        assert_eq!(directory.audience_of(&item(None, &[])), Audience::Personal);
        assert!(!directory.audience_of(&item(None, &[])).is_shared());

        let stranger = directory.audience_of(&item(Some("an-organisation-nobody-listed"), &[]));
        assert!(stranger.is_shared(), "an org-owned item read as personal: {stranger:?}");
        let Audience::Shared { organisation, others, .. } = stranger else { unreachable!() };
        // The id, which is ugly and true, rather than a label that would make
        // two unknown organisations look like one.
        assert_eq!(organisation, "an-organisation-nobody-listed");
        assert_eq!(others, None);
    }

    /// **Both member shapes and both envelopes**, because which one a server
    /// sends says nothing about who can see what.
    ///
    /// NodeWarden's member row carries bare collection id strings and wraps
    /// the list in `{"object":"list","data":[..]}`; Bitwarden's carries
    /// `{"id":..,"readOnly":..}` objects. A bare array is read too.
    #[test]
    fn both_member_shapes_and_both_envelopes_are_read() {
        let nodewarden = map_members(&json!({ "object": "list", "data": [
            { "id": "u-1", "email": "a@example.invalid", "role": "member",
              "collections": [COLLECTION] }
        ]}))
        .expect("the list envelope");
        let bitwarden = map_members(&json!([
            { "id": "u-1", "email": "a@example.invalid", "type": 2,
              "collections": [{ "id": COLLECTION, "readOnly": false }] }
        ]))
        .expect("a bare array");

        for (which, members) in [("NodeWarden", nodewarden), ("Bitwarden", bitwarden)] {
            assert_eq!(members.len(), 1, "{which}: the row was dropped");
            assert!(
                members[0].reaches(&[COLLECTION]),
                "{which}: the collection did not survive the read: {:?}",
                members[0]
            );
            // A server that sent no status is read as confirmed -- under-counting
            // the people who can see an item is the direction that misleads.
            assert!(members[0].confirmed(), "{which}: a member with no status was discounted");
        }

        // Anything that is not a list at all is `None`, which stays
        // `Roster::Unknown`. See that type.
        assert!(map_members(&json!({ "message": "Not found" })).is_none());
        assert!(map_members(&Value::Null).is_none());
    }

    /// **A stock Bitwarden, or an older NodeWarden, degrades to exactly
    /// today's behaviour.**
    ///
    /// The members route does not exist -- `404` on every spelling of it --
    /// and the account still gets its organisations and collections out of
    /// the sync, still lists items, and reports the roster as unknown rather
    /// than raising anything. **Nothing in this path can return an error**;
    /// `Directory::load` has no `Result` in its signature, which is what
    /// makes "no error screen" structural rather than a rule.
    #[test]
    fn a_server_without_the_members_route_degrades_to_an_unknown_roster() {
        let mut server = crate::test_http::server();
        server
            .mock("POST", "/identity/connect/token")
            .with_body(
                r#"{"access_token":"AT-1","expires_in":3600,"token_type":"Bearer",
                    "refresh_token":"RT-1","scope":"api offline_access"}"#,
            )
            .create();
        let members = server
            .mock("GET", format!("/api/organizations/{ORG}/users?includeCollections=true").as_str())
            .with_status(404)
            .with_body(r#"{"message":"Not found"}"#)
            .expect(1)
            .create();

        let client = RestClient::new(server.url());
        let mut session = client
            .password_grant(
                "a@b.c",
                "HASH",
                &Device::windows_desktop("11111111-2222-3333-4444-555555555555", "TEST-PC"),
            )
            .expect("the grant");

        let directory =
            Directory::load(&client, &mut session, &sync_payload("Shared credentials"), &keys());

        members.assert();
        assert!(!directory.is_empty(), "the sync's own half of the directory was lost");
        assert_eq!(directory.organisations()[0].label(), "Engineering");
        assert_eq!(directory.collections_of(ORG).len(), 1);
        assert_eq!(directory.roster_of(ORG), &Roster::Unknown);
    }

    /// **An account with no organisations makes no request at all**, which is
    /// the case the whole design is arranged not to charge for -- and the
    /// owner's own.
    ///
    /// A mock with `expect(0)`: the route is registered so that a request
    /// reaching it is *seen*, and asserted never hit. Without the
    /// registration a request would be unmatched and the test would pass on a
    /// server that was in fact contacted.
    #[test]
    fn an_account_with_no_organisations_makes_no_request_at_all() {
        let mut server = crate::test_http::server();
        server
            .mock("POST", "/identity/connect/token")
            .with_body(
                r#"{"access_token":"AT-1","expires_in":3600,"token_type":"Bearer",
                    "refresh_token":"RT-1","scope":"api offline_access"}"#,
            )
            .create();
        let nothing = server.mock("GET", crate::test_http::Matcher::Any).expect(0).create();

        let client = RestClient::new(server.url());
        let mut session = client
            .password_grant(
                "a@b.c",
                "HASH",
                &Device::windows_desktop("11111111-2222-3333-4444-555555555555", "TEST-PC"),
            )
            .expect("the grant");
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": { "key": "2.aaa|bbb|ccc", "organizations": [] },
            "ciphers": [], "folders": []
        }))
        .expect("the fixture parses");

        let directory = Directory::load(&client, &mut session, &response, &keys());

        nothing.assert();
        assert!(directory.is_empty());
    }

    /// The held slot: replaced wholesale, emptied on demand, and **never an
    /// `Option` at the reading end**. A caller that has never stored one gets
    /// an empty directory rather than a `None` it has to decide about.
    ///
    /// Serialised with the other slot test by being the only two that touch
    /// it, and each one leaves it empty.
    #[test]
    fn the_held_directory_is_replaced_wholesale_and_can_be_emptied() {
        forget();
        assert!(current().is_empty(), "the slot was not empty at the start of this test");

        remember(Directory::from_sync(&sync_payload("Shared credentials"), &keys()));
        assert_eq!(current().organisations()[0].label(), "Engineering");

        // An account switch. `RestBackend::new` calls this, which is what
        // stops a rail drawing somebody else's organisation.
        forget();
        assert!(current().is_empty(), "a forgotten directory came back");
    }

    /// `organizationId` and `collectionIds` ride `VaultItem::other`, and the
    /// three empty spellings a server can use for "none" all read as none.
    ///
    /// This is the one place those two keys are read in the whole crate --
    /// `sidebar::SidebarFilter::scope_contains` delegates here rather than
    /// re-reading them -- so this is the only test that has to hold the
    /// spelling.
    #[test]
    fn the_two_facts_are_read_off_the_item_the_window_already_holds() {
        assert_eq!(organization_of(&item(Some(ORG), &[])), Some(ORG));
        assert_eq!(organization_of(&item(None, &[])), None);
        // An empty string is not an organisation; nothing produces it, and an
        // item owned by one with no id is not something this app can say
        // anything true about.
        assert_eq!(organization_of(&item(Some(""), &[])), None);

        assert_eq!(collection_ids_of(&item(Some(ORG), &[COLLECTION])), vec![COLLECTION]);
        assert!(collection_ids_of(&item(Some(ORG), &[])).is_empty());
        // Keys the server did not send at all.
        assert!(collection_ids_of(&bare_item()).is_empty());
        assert_eq!(organization_of(&bare_item()), None);
    }

    // ---- personal sharing -------------------------------------------------

    /// `/users` rows (official shape, NodeWarden from slice 1) say the three
    /// states in `status`; NodeWarden's older `/members` rows ARE the account
    /// and say "accepted" as status 1 with no key. One roster reader serves
    /// both, and `status 1` is never read as confirmed from either.
    #[test]
    fn a_roster_row_says_invited_accepted_or_confirmed_whichever_route_answered() {
        let users = json!({ "data": [
            { "object": "organizationUserUserDetails", "id": "ou-1", "userId": "u-1", "email": "a@x.io",
              "type": 2, "status": 2, "collections": [{ "id": "c1", "readOnly": true, "hidePasswords": false, "manage": false }] },
            { "object": "organizationUserUserDetails", "id": "ou-2", "userId": "u-2", "email": "b@x.io", "type": 2, "status": 1 },
            { "object": "organizationUserUserDetails", "id": "inv-3", "userId": null, "email": "c@x.io", "type": 2, "status": 0,
              "invitationExpirationDate": "2026-10-04T00:00:00Z" }
        ]});
        let members = map_members(&users).expect("a roster");
        assert_eq!(members[0].status, MemberStatus::Confirmed);
        assert_eq!(members[0].user_id.as_deref(), Some("u-1"));
        assert!(members[0].has_access("c1"));
        assert_eq!(members[0].read_only, ["c1"]);
        assert_eq!(members[1].status, MemberStatus::Accepted);
        assert!(!members[1].confirmed());
        assert_eq!(members[2].status, MemberStatus::Invited);
        assert_eq!(members[2].user_id, None);
        assert_eq!(members[2].invitation_expires.as_deref(), Some("2026-10-04T00:00:00Z"));

        let legacy = json!({ "data": [
            { "object": "organizationMember", "id": "u-9", "email": "d@x.io", "role": "member", "type": 0, "status": 1, "encryptedOrgKey": null, "collections": ["c1"] },
            { "object": "organizationMember", "id": "u-8", "email": "e@x.io", "role": "owner", "type": 0, "status": 1, "encryptedOrgKey": "4.k", "collections": [] }
        ]});
        let members = map_members(&legacy).expect("a roster");
        assert_eq!(members[0].status, MemberStatus::Accepted, "status 1 with no key is accepted, not confirmed");
        assert_eq!(members[0].user_id.as_deref(), Some("u-9"));
        assert_eq!(members[0].role, "member", "NodeWarden's constant `type: 0` is not an owner");
        assert_eq!(members[1].status, MemberStatus::Confirmed);
        assert_eq!(members[1].role, "owner");
    }

    /// **A revoked row is not confirmed** (DW1 fix round 2, m1): official
    /// Bitwarden says revoked as status -1, and such a member reaches nothing
    /// until restored. Read as confirmed it counted as a viewer, showed as
    /// Shared on the card, and passed "this account is a confirmed owner".
    #[test]
    fn a_revoked_row_is_neither_confirmed_nor_a_viewer() {
        let users = json!({ "data": [
            { "object": "organizationUserUserDetails", "id": "ou-1", "userId": "u-1", "email": "a@x.io",
              "type": 2, "status": -1, "collections": [{ "id": "c1", "readOnly": true, "hidePasswords": false, "manage": false }] }
        ]});
        let members = map_members(&users).expect("a roster");
        assert!(!members[0].confirmed(), "a revoked member was read as confirmed");
        assert_ne!(members[0].status, MemberStatus::Accepted, "nor as waiting for the key");
        assert_ne!(members[0].status, MemberStatus::Invited);
    }

    #[test]
    fn a_sharing_org_is_named_after_the_sharer_and_a_long_address_is_cut_honestly() {
        assert_eq!(sharing_org_name(" Denis@Example.com "), "Shared by denis@example.com");
        let long = "denis.platonov@a-very-long-domain-name-indeed.example";
        let name = sharing_org_name(long);
        assert_eq!(name.chars().count(), 50);
        assert!(name.ends_with('…'));
        // `sharer_of` returns a literal substring of `name` after the 10-byte
        // prefix, so it is exactly `name`'s 50 chars minus those 10 -- 40,
        // ellipsis included -- matching `SHARING_ORG_NAME_LIMIT`'s own doc
        // ("leaves 40 characters for the email").
        assert_eq!(sharer_of(&name), Some("denis.platonov@a-very-long-domain-name-…"));
        assert!(sharer_is(sharer_of(&name).expect("a sharer"), long));
        assert!(!sharer_is(sharer_of(&name).expect("a sharer"), "someone@else.example"));
        assert_eq!(sharer_of("Engineering"), None);
        assert_eq!(sharer_of("Shared by nobody"), None, "no `@`, not an email");
    }

    /// **The rail never shows a sharing org, and an audience never names one.**
    #[test]
    fn sharing_orgs_are_left_out_of_the_visible_organisations_and_answer_as_people() {
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": {
                "key": "2.aaa|bbb|ccc",
                "email": "denis@example.com",
                "organizations": [
                    { "id": ORG, "name": "Engineering", "enabled": true, "key": "4.zzz" },
                    { "id": "mine", "name": "Shared by denis@example.com", "role": "owner", "key": "4.zzz" },
                    { "id": "theirs", "name": "Shared by anna@example.com", "role": "member", "key": "4.zzz" }
                ],
                "organizationsNew": [
                    { "id": "pending", "name": "Shared by carol@example.com", "role": "member", "status": 1 }
                ]
            },
            "ciphers": [], "folders": [],
            "collections": [ { "id": "c-bob", "organizationId": "mine", "name": "bob@example.com" } ]
        })).expect("parses");
        let directory = Directory::from_sync(&response, &keys());
        let visible: Vec<&str> = directory.visible_organisations().iter().map(|o| o.id.as_str()).collect();
        assert_eq!(visible, [ORG]);
        assert_eq!(directory.my_sharing_org().map(|o| o.id.as_str()), Some("mine"));
        assert_eq!(directory.waiting().iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["pending"]);
        assert_eq!(directory.collection_named("mine", "BOB@example.com").map(|c| c.id.as_str()), Some("c-bob"));

        assert_eq!(
            directory.audience_of(&item(Some("mine"), &["c-bob"])),
            Audience::SharedWithPeople { people: vec!["bob@example.com".to_string()] }
        );
        assert_eq!(
            directory.audience_of(&item(Some("theirs"), &[])),
            Audience::SharedWithMe { from: "anna@example.com".to_string(), verified: false }
        );
        assert!(directory.audience_of(&item(Some("theirs"), &[])).is_shared());

        // The wire keeps all of it, for a window reading the daemon's copy.
        let round = Directory::from_body(directory.to_body()).expect("reads back");
        assert_eq!(round, directory);
    }

    /// **A "Shared by" name is a claim** (official-path spec §4.3): anyone can
    /// create an org named "Shared by boss@..." and add anyone. Received, it
    /// is a sharing org from the name's sharer, marked unverified; owned and
    /// named for this account, it is this account's candidate; named for this
    /// account and not owned by it, or owned and named for someone else, it
    /// is no sharing org at all.
    #[test]
    fn a_shared_by_name_is_a_claim_until_a_roster_says_otherwise() {
        let me = "denis@example.com";
        let mark = |name: &str, is_owner: bool| sharing_mark(sharer_of(name), is_owner, me);
        assert_eq!(
            mark("Shared by Boss@Corp.example", false),
            Some(SharingOrg { sharer: "boss@corp.example".into(), mine: false, verified: false }),
            "received: the name's claim, unverified"
        );
        assert_eq!(mark("Shared by denis@example.com", true), Some(SharingOrg { sharer: me.into(), mine: true, verified: true }), "my own");
        assert_eq!(mark("Shared by denis@example.com", false), None, "named for me and owned by someone else: planted, not a share");
        assert_eq!(mark("Shared by anna@example.com", true), None, "my org named for someone else is no share");
        assert_eq!(mark("Engineering", false), None, "no sharing name, no sharing org");
        let long = "denis.platonov@a-very-long-domain-name-for-testing.example";
        let cut = sharing_org_name(long);
        assert!(cut.ends_with('\u{2026}'), "{cut}");
        assert_eq!(sharing_mark(sharer_of(&cut), true, long).map(|s| s.sharer), Some(long.to_string()), "mine: the whole address, not the cut name");
        assert_eq!(sharer_of("Engineering"), None);
        assert_eq!(sharer_of("Shared by nobody"), None, "no `@`, not an email");

        // Through a whole read: a received name-only org is a sharing org,
        // unverified; one named for me that I do not own is an ordinary org.
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": {
                "key": "2.aaa|bbb|ccc",
                "email": me,
                "organizations": [
                    { "id": "claimed", "name": "Shared by boss@corp.example", "type": 2, "key": "4.zzz" },
                    { "id": "planted", "name": "Shared by denis@example.com", "type": 2, "key": "4.zzz" }
                ],
                "organizationsNew": [
                    { "id": "waiting", "name": "Shared by boss@corp.example", "type": 2, "status": 1 }
                ]
            },
            "ciphers": [], "folders": [], "collections": []
        })).expect("parses");
        let directory = Directory::from_sync(&response, &keys());
        assert_eq!(
            directory.audience_of(&item(Some("claimed"), &[])),
            Audience::SharedWithMe { from: "boss@corp.example".to_string(), verified: false }
        );
        assert!(directory.sharing_orgs().iter().all(|o| o.id != "planted"), "a planted org is not a sharing org");
        assert!(directory.visible_organisations().iter().any(|o| o.id == "planted"), "it is shown as the organisation it is");
        assert_eq!(
            directory.waiting().iter().map(|o| o.sharing.clone()).collect::<Vec<_>>(),
            [Some(SharingOrg { sharer: "boss@corp.example".into(), mine: false, verified: false })]
        );
    }

    /// A signed-in client on a server of its own, for the received-roster
    /// tests: a fresh server per half, so an `expect(0)` is never satisfied
    /// by a mock an earlier half left behind.
    fn received_client() -> (crate::test_http::MockServer, RestClient, crate::rest::api::Session) {
        let mut server = crate::test_http::server();
        server.mock("POST", "/identity/connect/token")
            .with_body(r#"{"access_token":"AT-1","expires_in":3600,"refresh_token":"RT-1","token_type":"Bearer"}"#)
            .create();
        let client = RestClient::new(server.url());
        let device = Device::windows_desktop("11111111-2222-3333-4444-555555555555", "TEST-PC");
        let session = client.password_grant("a@b.c", "HASH", &device).expect("grant");
        (server, client, session)
    }

    /// The account the received-roster tests read as.
    const ME: &str = "denis@example.com";

    /// A whole read listing `ids` as received sharing orgs, each named
    /// "Shared by boss@corp.example".
    fn received_directory(ids: &[&str]) -> Directory {
        let orgs: Vec<Value> =
            ids.iter().map(|id| json!({ "id": id, "name": "Shared by boss@corp.example", "type": 2, "key": "4.zzz" })).collect();
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": { "key": "2.aaa|bbb|ccc", "email": ME, "organizations": orgs },
            "ciphers": [], "folders": [], "collections": []
        }))
        .expect("parses");
        Directory::from_sync(&response, &keys())
    }

    /// One `mini-details` row: `kind` 0 is owner, 2 member; `status` `None`
    /// leaves the key out.
    fn mini_row(id: &str, email: &str, kind: i64, status: Option<i64>) -> Value {
        let mut row = json!({ "id": id, "userId": id, "email": email, "type": kind });
        if let Some(status) = status {
            row["status"] = json!(status);
        }
        row
    }

    /// `org`'s `mini-details`, answered with `rows`, asked exactly once.
    fn mini_details(server: &mut crate::test_http::MockServer, org: &str, rows: &[Value]) -> crate::test_http::Mock {
        server
            .mock("GET", format!("/api/organizations/{org}/users/mini-details").as_str())
            .with_body(json!({ "data": rows }).to_string())
            .expect(1)
            .create()
    }

    fn sharing_of(directory: &Directory, id: &str) -> Option<SharingOrg> {
        directory.organisations().iter().find(|o| o.id == id).and_then(|o| o.sharing.clone())
    }

    /// The name's claim, unverified -- what a roster that settles nothing
    /// leaves.
    fn claimed() -> Option<SharingOrg> {
        Some(SharingOrg { sharer: "boss@corp.example".into(), mine: false, verified: false })
    }

    /// **A received sharing org's sharer is the server's word where it gives
    /// one** (official-path spec §4.3). Official Bitwarden lets a member read
    /// `mini-details`, and the sharer becomes the org's one confirmed owner --
    /// a forged "Shared by boss@" says who really owns it -- marked verified;
    /// two owners leave the name's claim. A server that answers a member 404
    /// before any roster has answered ends the asking, and its orgs keep the
    /// claim, unverified.
    #[test]
    fn a_received_orgs_sharer_is_read_off_a_roster_a_member_may_read() {
        let (mut server, client, mut session) = received_client();
        let forged = mini_details(&mut server, "forged", &[
            mini_row("m", "Mallory@Evil.example", 0, Some(2)),
            mini_row("d", ME, 2, Some(2)),
        ]);
        let shared = mini_details(&mut server, "shared", &[
            mini_row("a", "boss@corp.example", 0, Some(2)),
            mini_row("o", "other@example.com", 0, Some(2)),
        ]);
        let mut directory = received_directory(&["forged", "shared"]);
        let mut rosters = ReceivedRosters::default();
        directory.attest_received(&client, &mut session, ME, &mut rosters);
        forged.assert();
        shared.assert();
        assert_eq!(rosters.readable, Some(true));
        assert_eq!(
            sharing_of(&directory, "forged"),
            Some(SharingOrg { sharer: "mallory@evil.example".into(), mine: false, verified: true }),
            "the real owner, on the server's word"
        );
        assert_eq!(sharing_of(&directory, "shared"), claimed(), "two owners: still only the name's claim");

        let (mut server, client, mut session) = received_client();
        let refused = server.mock("GET", "/api/organizations/forged/users/mini-details").with_status(404).expect(1).create();
        let asked_again = server.mock("GET", "/api/organizations/shared/users/mini-details").expect(0).create();
        let mut hidden = received_directory(&["forged", "shared"]);
        let mut rosters = ReceivedRosters::default();
        hidden.attest_received(&client, &mut session, ME, &mut rosters);
        refused.assert();
        asked_again.assert();
        assert_eq!(rosters.readable, Some(false));
        assert_eq!(sharing_of(&hidden, "forged"), claimed());
    }

    /// **Only one confirmed owner, not this account, with an address, names
    /// the sharer** (fix round 1, m4 and m5). No owner, an invited owner, a
    /// revoked one, one whose row says no status, one this account is, and a
    /// real owner beside a blank-email second one -- each leaves the claim.
    #[test]
    fn a_roster_that_names_no_single_confirmed_owner_leaves_the_claim() {
        let member = mini_row("d", ME, 2, Some(2));
        let cases: [(&str, Vec<Value>); 6] = [
            ("no owner", vec![member.clone()]),
            ("an invited owner", vec![mini_row("b", "boss@corp.example", 0, Some(0)), member.clone()]),
            ("a revoked owner", vec![mini_row("b", "boss@corp.example", 0, Some(-1)), member.clone()]),
            ("an owner with no status", vec![mini_row("b", "boss@corp.example", 0, None), member.clone()]),
            ("this account the owner", vec![mini_row("d", " Denis@Example.com ", 0, Some(2))]),
            ("a blank second owner", vec![mini_row("b", "boss@corp.example", 0, Some(2)), mini_row("x", "  ", 0, Some(2))]),
        ];
        for (case, rows) in cases {
            let (mut server, client, mut session) = received_client();
            let asked = mini_details(&mut server, "claimed", &rows);
            let mut directory = received_directory(&["claimed"]);
            let mut rosters = ReceivedRosters::default();
            directory.attest_received(&client, &mut session, ME, &mut rosters);
            asked.assert();
            assert_eq!(sharing_of(&directory, "claimed"), claimed(), "{case}");
            assert_eq!(rosters.readable, Some(true), "{case}: a roster answered");
        }

        // Control: the one confirmed owner, named, is the sharer.
        let (mut server, client, mut session) = received_client();
        let asked = mini_details(&mut server, "claimed", &[mini_row("b", "Boss@Corp.example", 0, Some(2)), member]);
        let mut directory = received_directory(&["claimed"]);
        directory.attest_received(&client, &mut session, ME, &mut ReceivedRosters::default());
        asked.assert();
        assert_eq!(sharing_of(&directory, "claimed").map(|s| s.verified), Some(true));
    }

    /// **A 403 before any roster has answered ends the asking, as a 404
    /// does; after one has, it is about that org alone** (fix round 1, m3):
    /// the org stays unverified and the others are still asked -- within a
    /// read, and in a later read of a session that already learned rosters
    /// are readable.
    #[test]
    fn a_refusal_ends_the_asking_only_before_any_roster_has_answered() {
        let (mut server, client, mut session) = received_client();
        let refused = server.mock("GET", "/api/organizations/a/users/mini-details").with_status(403).expect(1).create();
        let not_asked = server.mock("GET", "/api/organizations/b/users/mini-details").expect(0).create();
        let mut directory = received_directory(&["a", "b"]);
        let mut rosters = ReceivedRosters::default();
        directory.attest_received(&client, &mut session, ME, &mut rosters);
        refused.assert();
        not_asked.assert();
        assert_eq!(rosters.readable, Some(false));

        let owner = [mini_row("b", "boss@corp.example", 0, Some(2))];
        let (mut server, client, mut session) = received_client();
        let first = mini_details(&mut server, "a", &owner);
        let gone = server.mock("GET", "/api/organizations/b/users/mini-details").with_status(404).expect(1).create();
        let third = mini_details(&mut server, "c", &owner);
        let mut directory = received_directory(&["a", "b", "c"]);
        let mut rosters = ReceivedRosters::default();
        directory.attest_received(&client, &mut session, ME, &mut rosters);
        first.assert();
        gone.assert();
        third.assert();
        assert_eq!(rosters.readable, Some(true), "one org's 404 after a roster answered turns nothing off");
        assert_eq!(sharing_of(&directory, "b"), claimed());
        assert_eq!(sharing_of(&directory, "c").map(|s| s.verified), Some(true), "the next org is still asked");

        // A later read of the same session: its first org's 404 is that org's.
        let (mut server, client, mut session) = received_client();
        let gone = server.mock("GET", "/api/organizations/x/users/mini-details").with_status(404).expect(1).create();
        let next = mini_details(&mut server, "y", &owner);
        let mut directory = received_directory(&["x", "y"]);
        let mut rosters = ReceivedRosters { readable: Some(true), ..ReceivedRosters::default() };
        directory.attest_received(&client, &mut session, ME, &mut rosters);
        gone.assert();
        next.assert();
        assert_eq!(rosters.readable, Some(true));
    }

    /// **An answered roster is asked once a session** (fix round 1, m12): a
    /// second read applies the kept answer without a request; an org that
    /// leaves the received set is forgotten, and asked again if it returns.
    #[test]
    fn an_answered_roster_is_asked_once_and_forgotten_when_its_org_leaves() {
        let (mut server, client, mut session) = received_client();
        let owner = [mini_row("b", "boss@corp.example", 0, Some(2))];
        let once = mini_details(&mut server, "kept", &owner);
        let mut rosters = ReceivedRosters::default();
        for _ in 0..2 {
            let mut directory = received_directory(&["kept"]);
            directory.attest_received(&client, &mut session, ME, &mut rosters);
            assert_eq!(sharing_of(&directory, "kept").map(|s| s.verified), Some(true));
        }
        once.assert();

        let mut without = received_directory(&[]);
        without.attest_received(&client, &mut session, ME, &mut rosters);
        assert!(rosters.owners.is_empty(), "an org that left is forgotten: {rosters:?}");
        let again = mini_details(&mut server, "kept", &owner);
        received_directory(&["kept"]).attest_received(&client, &mut session, ME, &mut rosters);
        again.assert();
    }

    /// **This account's own sharing org is never "Shared by" anyone**, even
    /// when the profile lists it in a received org's shape (fix round 1,
    /// m11): the org the engine pins is drawn as the organisation it is, in
    /// the owner line and the rail, and is not waited on.
    #[test]
    fn the_pinned_org_is_never_received_in_the_directory() {
        let response: SyncResponse = serde_json::from_value(json!({
            "profile": {
                "key": "2.aaa|bbb|ccc",
                "email": ME,
                "organizations": [ { "id": "pinned", "name": "Shared by boss@corp.example", "type": 2, "key": "4.zzz" } ],
                "organizationsNew": [
                    { "id": "pinned", "name": "Shared by boss@corp.example", "type": 2, "status": 2 },
                    { "id": "pinned-waiting", "name": "Shared by boss@corp.example", "type": 2, "status": 1 }
                ]
            },
            "ciphers": [], "folders": [], "collections": []
        }))
        .expect("parses");
        let mut directory = Directory::from_sync(&response, &keys());
        assert!(matches!(directory.audience_of(&item(Some("pinned"), &[])), Audience::SharedWithMe { .. }), "control");
        directory.not_received("pinned");
        directory.not_received("pinned-waiting");
        assert_eq!(
            directory.audience_of(&item(Some("pinned"), &[])),
            Audience::Shared { organisation: "Shared by boss@corp.example".into(), collections: Vec::new(), others: None }
        );
        assert!(directory.visible_organisations().iter().any(|o| o.id == "pinned"));
        assert!(directory.waiting().is_empty(), "{:?}", directory.waiting());
    }

    /// **The roster route is `/users` and nothing else**: NodeWarden's older
    /// `/members` is never asked, even when `/users` is missing -- sharing is
    /// on Bitwarden's routes only, and that server is one it calls too old.
    #[test]
    fn the_roster_reads_users_and_never_the_old_members_route() {
        let mut server = crate::test_http::server();
        server.mock("POST", "/identity/connect/token")
            .with_body(r#"{"access_token":"AT-1","expires_in":3600,"refresh_token":"RT-1","token_type":"Bearer"}"#)
            .create();
        let client = RestClient::new(server.url());
        let device = Device::windows_desktop("11111111-2222-3333-4444-555555555555", "TEST-PC");
        let mut session = client.password_grant("a@b.c", "HASH", &device).expect("grant");
        let users = server
            .mock("GET", format!("/api/organizations/{ORG}/users?includeCollections=true").as_str())
            .with_status(404)
            .expect(1)
            .create();
        let members = server.mock("GET", format!("/api/organizations/{ORG}/members").as_str()).expect(0).create();
        assert_eq!(client.fetch_organization_members(&mut session, ORG), Err(RestError::Status(404)));
        users.assert();
        members.assert();
    }
}
