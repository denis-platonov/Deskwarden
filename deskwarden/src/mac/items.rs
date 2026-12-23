//! What a vault item looks like: one [`ListEntry`] in the list, and the [`ItemRow`]s
//! of the pane beside it. Nothing here draws.

use deskwarden_core::otpauth::OtpAuth;
use deskwarden_core::totp;
use deskwarden_core::vault_bridge::{reprompt_protected, ItemKind, VaultField, VaultItem};
use deskwarden_core::vault_cache::VaultSnapshot;
use deskwarden_ui::item_look::card_last_four;
use deskwarden_ui::kit::card::TagKind;
use zeroize::Zeroizing;

/// The custom fields this app keeps its own settings in; no client's user
/// typed them, and they mean nothing on a Mac yet.
const OWN_FIELD_PREFIX: &str = "deskwarden:";

/// An item as the list shows it. It holds no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    /// Where it is in the snapshot it was made from.
    pub index: usize,
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub kind: ItemKind,
    pub folder: Option<String>,
    pub favorite: bool,
    /// This account shares it with someone, or someone shares it with this
    /// account. Marked by the screen, which knows the people.
    pub by_me: bool,
    pub with_me: bool,
    pub tags: Vec<TagKind>,
    /// Name, subtitle and websites, in lower case.
    haystack: String,
}

/// What the list is narrowed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListFilter {
    All,
    Favorites,
    Kind(ItemKind),
    Folder(String),
    SharedByMe,
    SharedWithMe,
    /// What was deleted. Its entries are [`trash_entries`], not the vault's.
    Trash,
}

impl ListFilter {
    pub fn takes(&self, entry: &ListEntry) -> bool {
        match self {
            Self::All => true,
            Self::Favorites => entry.favorite,
            Self::Kind(kind) => entry.kind == *kind,
            Self::Folder(id) => entry.folder.as_ref() == Some(id),
            Self::SharedByMe => entry.by_me,
            Self::SharedWithMe => entry.with_me,
            Self::Trash => true,
        }
    }
}

/// Every item in the order the list shows them: by name, ignoring case.
pub fn entries(vault: &VaultSnapshot) -> Vec<ListEntry> {
    let mut all: Vec<ListEntry> = vault.items.iter().enumerate().map(|(i, item)| entry(i, item)).collect();
    all.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id.clone()));
    all
}

/// What is in the Trash, in the same order, each saying when it was deleted
/// where the vault's entries say who they are.
pub fn trash_entries(trash: &[VaultItem]) -> Vec<ListEntry> {
    let today = deskwarden_ui::vault_window::detail::today_days();
    let mut all: Vec<ListEntry> = trash
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mut entry = entry(i, item);
            if let Some(when) = deskwarden_ui::vault_window::item_list::deleted_line(item, today) {
                entry.subtitle = when;
            }
            entry
        })
        .collect();
    all.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id.clone()));
    all
}

fn entry(index: usize, item: &VaultItem) -> ListEntry {
    let kind = ItemKind::of(item);
    let username = item.login.as_ref().and_then(|l| l.username.clone()).unwrap_or_default();
    let holder = item.card.as_ref().and_then(|c| c.cardholder_name.clone()).unwrap_or_default();
    let subtitle = match card_last_four(item) {
        Some(last) => format!("\u{2022}\u{2022}\u{2022}\u{2022} {last}"),
        None => username,
    };
    let mut haystack = format!("{}\n{subtitle}\n{holder}\n{}", item.name, full_name(item));
    for uri in websites(item) {
        haystack.push('\n');
        haystack.push_str(uri);
    }
    ListEntry {
        index,
        id: item.id.clone(),
        name: if item.name.trim().is_empty() { "(no name)".into() } else { item.name.clone() },
        subtitle,
        kind,
        folder: item.folder_id.clone(),
        favorite: item.favorite,
        by_me: false,
        with_me: false,
        tags: tags(item),
        haystack: haystack.to_lowercase(),
    }
}

/// The tags this app can tell: a one-time code and a passkey.
pub fn tags(item: &VaultItem) -> Vec<TagKind> {
    let mut tags = Vec::new();
    if item.login.as_ref().is_some_and(|l| l.totp.as_ref().is_some_and(|s| !s.trim().is_empty())) {
        tags.push(TagKind::TwoFa);
    }
    if has_passkey(item) {
        tags.push(TagKind::Passkey);
    }
    tags
}

fn has_passkey(item: &VaultItem) -> bool {
    let saved = item.login.as_ref().and_then(|l| l.other.get("fido2Credentials"));
    saved.and_then(|p| p.as_array()).is_some_and(|p| !p.is_empty())
}

/// The entries `filter` takes that contain every word of `query`.
pub fn matching<'a>(all: &'a [ListEntry], filter: &ListFilter, query: &str) -> Vec<&'a ListEntry> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    all.iter()
        .filter(|e| filter.takes(e) && words.iter().all(|w| e.haystack.contains(w)))
        .collect()
}

fn websites(item: &VaultItem) -> impl Iterator<Item = &str> {
    item.login
        .iter()
        .flat_map(|l| &l.uris)
        .filter_map(|u| u.uri.as_deref())
        .filter(|u| !u.trim().is_empty())
}

fn full_name(item: &VaultItem) -> String {
    let Some(i) = &item.identity else { return String::new() };
    joined(&[&i.title, &i.first_name, &i.middle_name, &i.last_name], " ")
}

fn joined(parts: &[&Option<String>], with: &str) -> String {
    parts
        .iter()
        .filter_map(|p| p.as_deref())
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(with)
}

/// Which of the pane's cards a row is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Main,
    Code,
    Sites,
    Custom,
    Notes,
}

/// One labelled value of the open item.
pub struct ItemRow {
    pub group: Group,
    pub label: String,
    pub value: RowValue,
}

pub enum RowValue {
    Plain(String),
    /// Dots until shown, and behind the master password for an item that
    /// asks for it again.
    Secret(Zeroizing<String>),
    /// A one-time code, worked out from this.
    Code(OtpAuth),
    /// Something this version can only mention.
    Note(&'static str),
}

/// Everything the pane shows of `item`, in order. Empty values have no row.
pub fn rows(item: &VaultItem) -> Vec<ItemRow> {
    let mut out = ItemRows { rows: Vec::new(), group: Group::Main };
    if let Some(login) = &item.login {
        out.plain("Username", login.username.as_deref());
        out.secret("Password", login.password.as_ref());
        if has_passkey(item) {
            out.push("Passkey", RowValue::Note("Saved with this login"));
        }
        if let Some(seed) = login.totp.as_ref().filter(|s| !s.trim().is_empty()) {
            out.group = Group::Code;
            out.push(
                "2FA code",
                match totp::read_seed(seed) {
                    Some(auth) => RowValue::Code(auth),
                    None => RowValue::Note("This kind of code isn't supported yet"),
                },
            );
        }
        out.group = Group::Sites;
        for uri in websites(item) {
            out.plain("Website", Some(uri));
        }
    }
    if let Some(card) = &item.card {
        out.plain("Name on card", card.cardholder_name.as_deref());
        out.plain("Brand", card.brand.as_deref());
        out.secret("Card number", card.number.as_ref());
        out.plain("Expires", Some(&joined(&[&card.exp_month, &card.exp_year], " / ")));
        out.secret("Security code", card.code.as_ref());
    }
    if let Some(i) = &item.identity {
        out.plain("Name", Some(&full_name(item)));
        out.plain("Username", i.username.as_deref());
        out.plain("Company", i.company.as_deref());
        out.plain("Email", i.email.as_deref());
        out.plain("Phone", i.phone.as_deref());
        let street = joined(&[&i.address1, &i.address2, &i.address3], ", ");
        let town = joined(&[&i.city, &i.state, &i.postal_code, &i.country], ", ");
        out.plain("Address", Some(&joined(&[&Some(street), &Some(town)], ", ")));
        out.hidden("Social security number", i.ssn.as_deref());
        out.hidden("Passport number", i.passport_number.as_deref());
        out.hidden("License number", i.license_number.as_deref());
    }
    if let Some(key) = &item.ssh_key {
        out.plain("Public key", key.public_key.as_deref());
        out.plain("Fingerprint", key.key_fingerprint.as_deref());
        out.secret("Private key", key.private_key.as_ref());
    }
    out.group = Group::Custom;
    for field in &item.fields {
        out.custom(field);
    }
    // Plain on an ordinary item, as every Bitwarden client shows them; a
    // protected item's notes wait for the password like its secrets.
    out.group = Group::Notes;
    if reprompt_protected(item) {
        out.secret("Notes", item.notes.as_ref());
    } else {
        out.plain("Notes", item.notes.as_ref().map(|n| n.as_str()));
    }
    out.rows
}

struct ItemRows {
    rows: Vec<ItemRow>,
    /// The card the next row goes in.
    group: Group,
}

impl ItemRows {
    fn push(&mut self, label: &str, value: RowValue) {
        self.rows.push(ItemRow { group: self.group, label: label.to_string(), value });
    }

    fn plain(&mut self, label: &str, value: Option<&str>) {
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            self.push(label, RowValue::Plain(value.to_string()));
        }
    }

    fn hidden(&mut self, label: &str, value: Option<&str>) {
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            self.push(label, RowValue::Secret(Zeroizing::new(value.to_string())));
        }
    }

    fn secret(&mut self, label: &str, value: Option<&Zeroizing<String>>) {
        self.hidden(label, value.map(|v| v.as_str()));
    }

    fn custom(&mut self, field: &VaultField) {
        let name = field.name.as_deref().unwrap_or_default().trim();
        if name.starts_with(OWN_FIELD_PREFIX) {
            return;
        }
        let name = if name.is_empty() { "Custom field" } else { name };
        let value = field.value.as_ref().map(|v| v.as_str());
        // Bitwarden's numbers: 0 text, 1 hidden, 2 yes or no, 3 linked.
        match field.other.get("type").and_then(serde_json::Value::as_i64) {
            None | Some(0) => self.plain(name, value),
            Some(2) => self.plain(name, Some(if value == Some("true") { "Yes" } else { "No" })),
            // A linked field has no value of its own; it names another row.
            Some(3) => {}
            // Hidden, and anything newer than this list.
            Some(_) => self.hidden(name, value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(json: serde_json::Value) -> VaultItem {
        serde_json::from_value(json).expect("an item")
    }

    fn shown(rows: &[ItemRow]) -> Vec<(String, String)> {
        rows.iter()
            .map(|r| {
                let value = match &r.value {
                    RowValue::Plain(v) => v.clone(),
                    RowValue::Secret(v) => format!("secret:{}", v.as_str()),
                    RowValue::Code(auth) => format!("code:{}", auth.digits),
                    RowValue::Note(note) => format!("note:{note}"),
                };
                (r.label.clone(), value)
            })
            .collect()
    }

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_login_shows_its_secrets_as_secrets_and_hides_this_apps_own_fields() {
        let login = item(serde_json::json!({
            "id": "1", "name": "Shop", "type": 1, "notes": "a note",
            "login": {
                "username": "ann", "password": "pw", "totp": "JBSWY3DPEHPK3PXP",
                "uris": [{ "uri": "https://shop.example" }, { "uri": " " }],
                "fido2Credentials": [{}]
            },
            "fields": [
                { "name": "Branch", "value": "42", "type": 0 },
                { "name": "PIN", "value": "1234", "type": 1 },
                { "name": "Member", "value": "true", "type": 2 },
                { "name": "Linked", "value": null, "type": 3, "linkedId": 100 },
                { "name": "Future", "value": "x", "type": 9 },
                { "name": "deskwarden:app-match", "value": "{}", "type": 0 }
            ]
        }));
        assert_eq!(
            shown(&rows(&login)),
            pairs(&[
                ("Username", "ann"),
                ("Password", "secret:pw"),
                ("Passkey", "note:Saved with this login"),
                ("2FA code", "code:6"),
                ("Website", "https://shop.example"),
                ("Branch", "42"),
                ("PIN", "secret:1234"),
                ("Member", "Yes"),
                ("Future", "secret:x"),
                ("Notes", "a note"),
            ])
        );
    }

    #[test]
    fn a_protected_items_notes_are_a_secret_too() {
        let note = item(serde_json::json!({
            "id": "1", "name": "N", "type": 2, "notes": "a note", "reprompt": 1
        }));
        assert_eq!(shown(&rows(&note)), pairs(&[("Notes", "secret:a note")]));
    }

    #[test]
    fn a_card_and_an_identity_show_what_they_hold() {
        let card = item(serde_json::json!({
            "id": "1", "name": "C", "type": 3,
            "card": { "cardholderName": "Ann", "number": "4111", "expMonth": "4", "expYear": "2030", "code": "999" }
        }));
        assert_eq!(
            shown(&rows(&card)),
            pairs(&[
                ("Name on card", "Ann"),
                ("Card number", "secret:4111"),
                ("Expires", "4 / 2030"),
                ("Security code", "secret:999"),
            ])
        );
        let identity = item(serde_json::json!({
            "id": "1", "name": "I", "type": 4,
            "identity": { "firstName": "Ann", "lastName": "Lee", "address1": "1 High St", "city": "Leeds", "ssn": "77" }
        }));
        assert_eq!(
            shown(&rows(&identity)),
            pairs(&[
                ("Name", "Ann Lee"),
                ("Address", "1 High St, Leeds"),
                ("Social security number", "secret:77"),
            ])
        );
    }

    #[test]
    fn the_list_is_sorted_and_searched_by_name_username_and_website() {
        let vault = VaultSnapshot {
            items: vec![
                item(serde_json::json!({ "id": "b", "name": "beta", "type": 2, "folderId": "f" })),
                item(serde_json::json!({ "id": "a", "name": "Alpha", "type": 1, "favorite": true,
                    "login": { "username": "Ann", "password": "hunter2", "uris": [{ "uri": "https://shop.example" }] } })),
            ],
            folders: vec![],
        };
        let all = entries(&vault);
        let ids = |filter: &ListFilter, query: &str| {
            matching(&all, filter, query).iter().map(|e| e.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(&ListFilter::All, ""), ["a", "b"]);
        assert_eq!(ids(&ListFilter::All, "shop ANN"), ["a"]);
        assert!(ids(&ListFilter::All, "hunter2").is_empty(), "a password must not be searchable");
        assert_eq!(ids(&ListFilter::Favorites, ""), ["a"]);
        assert_eq!(ids(&ListFilter::Kind(ItemKind::SecureNote), ""), ["b"]);
        assert_eq!(ids(&ListFilter::Folder("f".into()), ""), ["b"]);
    }

    #[test]
    fn the_trash_says_when_each_item_was_deleted_and_is_searched_by_name() {
        let trash = [
            item(serde_json::json!({ "id": "t", "name": "Old bank", "type": 1, "deletedDate": "2020-01-01T00:00:00Z",
                "login": { "username": "ann" } })),
            item(serde_json::json!({ "id": "u", "name": "a note", "type": 2, "deletedDate": "2020-01-02T00:00:00Z" })),
        ];
        let all = trash_entries(&trash);
        assert_eq!(all.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["u", "t"]);
        assert!(all.iter().all(|e| e.subtitle.starts_with("Deleted ")), "{all:?}");
        let found: Vec<_> = matching(&all, &ListFilter::Trash, "bank").iter().map(|e| e.index).collect();
        assert_eq!(found, [0], "an entry still points at its item");
    }
}
