//! What the account picker is told about a vault item: names, never values.

use crate::key_sequence;
use crate::vault_bridge::{extract_app_match, VaultItem};

/// The stored auto-type sequence for `item`, or `""` if it has no app match
/// or the match records none.
///
/// The sequence lives on the item's own `deskwarden:app-match` field, so this
/// needs nothing but the item -- which is why [`fill_from_vault`] keeps its
/// signature and why the hotkey path in `main` gets sequences without knowing
/// they exist.
pub fn sequence_for(item: &VaultItem) -> String {
    extract_app_match(item).map(|m| m.sequence).unwrap_or_default()
}

/// **Everything the account picker needs about one vault item, and nothing
/// a secret fits in.**
///
/// The picker used to run on `&[VaultItem]`, which meant the daemon cloned
/// the whole vault -- every password included -- to answer "which of these
/// look like the window in front of the user". It has never needed one: the
/// card shows a name and a username, matches on URIs, and offers a *palette*
/// of which fields exist. What it types is fetched at the moment it types it.
///
/// **A type of its own rather than a `VaultItem` with the password blanked.**
/// A type that could carry a secret and happens not to is one edit away from
/// carrying one again, with nothing failing. This one has no field a password,
/// TOTP seed, note or card number fits in, which is the guarantee made
/// structural instead of remembered.
///
/// The derived values are computed once here, under the cache's lock, rather
/// than by the card: `palette` is `key_sequence::field_palette`, which tests
/// only whether a field is non-empty and returns `FieldRef`s -- names, never
/// values -- and `icon_domain` is the authority (host, and port when the URL
/// has one) the favicon cache is keyed by: [`crate::favicon::icon_authority_for`],
/// the same answer the vault window saves and reads its icons under.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ItemFacts {
    pub id: String,
    pub name: String,
    /// Shown in full on the card: two accounts for one app cannot be told
    /// apart by a masked username, which is design 2a's decision applied
    /// here.
    pub username: String,
    /// Every saved website, with the match rule Bitwarden saved beside it:
    /// `app_candidates` ranks on these -- by host against the executable's
    /// name, and by [`crate::uri_match::matches`] against a browser's
    /// address bar. A website is not a secret; it is what the card's icon
    /// is already keyed by.
    pub uris: Vec<crate::uri_match::SavedUri>,
    /// Which fields this item has, as names. No values -- see
    /// [`crate::key_sequence::field_palette`].
    pub palette: Vec<crate::key_sequence::FieldRef>,
    pub has_sequence: bool,
    /// The favicon cache's keys, in the order the vault window tries them:
    /// [`crate::favicon::icon_authorities_for`] -- every website, each
    /// followed by its parent domains -- so `www.testpro.io:2087` and not a
    /// bare host. The picker draws the first of these that has a cached
    /// icon, which is the one the vault window settled on: it caches only
    /// what it drew, and asks in this same order.
    pub icon_domains: Vec<String>,
}

impl ItemFacts {
    /// The projection, as a plain function so it can be passed to
    /// [`crate::vault_cache::VaultCache::project`] without a closure that
    /// captures anything.
    #[must_use]
    pub fn of(item: &VaultItem) -> Self {
        Self {
            id: item.id.clone(),
            name: item.name.clone(),
            username: item
                .login
                .as_ref()
                .and_then(|l| l.username.clone())
                .unwrap_or_default(),
            uris: item
                .login
                .as_ref()
                .map(|l| l.uris.iter().filter_map(crate::uri_match::SavedUri::of).collect())
                .unwrap_or_default(),
            palette: key_sequence::field_palette(item),
            has_sequence: !sequence_for(item).is_empty(),
            // `icon_authorities_for`, the keys the vault window SAVES icons
            // under, in the order it tries them -- not `icon_domain_for`,
            // which drops a port and so looked for `www.testpro.io.png`
            // beside the `www.testpro.io_2087.png` the vault window had
            // written. One function for both, so the picker and the read pane
            // cannot disagree about a file name.
            icon_domains: crate::favicon::icon_authorities_for(item),
        }
    }
}
