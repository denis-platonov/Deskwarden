//! **Bitwarden's URI match rules: does one saved website match the page in
//! the address bar?**
//!
//! The account picker's ranking asks this, and nothing else does. It decides
//! which row of the picker is on top -- never whether anything is typed. That
//! is what makes reading the address bar safe at all: a wrong answer here costs
//! the user one arrow key, because the fill still waits for their key press.
//! `match_engine` is untouched by it and still matches no browser unattended.
//!
//! # The six rules, transcribed from Bitwarden's clients rather than invented
//!
//! `LoginUriView.matchesUri` in Bitwarden's `libs/common`:
//!
//! * **Base domain** (`0`, and the absent key): the registrable domains --
//!   eTLD+1, by the public-suffix list -- are equal. `localhost` and IP
//!   addresses have no registrable domain, so they compare by host ALONE:
//!   Bitwarden's `Utils.getDomain` returns the hostname without a port, so a
//!   login saved for `localhost:3000` is offered on `localhost:8080` too. (The
//!   Host rule below does compare the port.)
//!   Bitwarden asks the list with private suffixes ON (`allowPrivateDomains`),
//!   which is what keeps `alice.github.io` and `bob.github.io` apart, and the
//!   `psl` crate's compiled list carries that section.
//!   Its `DomainMatchBlacklist` applies here and to no other rule: a login
//!   saved for `google.com` is not offered on `script.google.com`.
//! * **Host** (`1`): host and port equal. The scheme is not compared, exactly
//!   as Bitwarden's `getHost` does not: `http://example.com` saved matches
//!   `https://example.com` in the address bar.
//! * **Starts with** (`2`) and **Exact** (`3`): the page URL as a string,
//!   against the saved string as typed. Case-sensitive, as Bitwarden is.
//! * **Regular expression** (`4`): the saved pattern, case-insensitive (the
//!   `i` flag Bitwarden compiles it with), against the page URL. A pattern this
//!   crate's `regex` cannot compile -- including JavaScript-only syntax such as
//!   look-behind -- matches nothing. Rust's `\d` and `\w` are Unicode classes,
//!   not ASCII as in JavaScript; that is harmless for URLs, which are ASCII once
//!   parsed.
//! * **Never** (`5`): nothing.
//!
//! A saved website without a scheme is read as `http://` for the two host
//! rules, which is Bitwarden's `getUrl` rule. Those two rules also ignore a
//! saved website whose scheme is not `http` or `https` (`androidapp://...`).
//!
//! # What is not here, on purpose
//!
//! The account's own "default URI match detection" setting and equivalent
//! domains (`google.com` and `youtube.com`) are out of scope by the owner's
//! decision: an entry with no match type is base domain, always.
//!
//! **Nothing in this module logs**, and `the_matcher_writes_no_log_line` holds
//! it: both of its inputs are websites the user visits.

use url::{Host, Url};

/// Bitwarden's six match rules, by the names its clients show.
///
/// The wire numbers are NOT spelled here. They are read through
/// [`crate::vault_window::detail_edit::UriMatchChoice::from_wire`], the edit
/// form's own reader, so `0`..`5` are transcribed in one place in this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MatchType {
    BaseDomain,
    Host,
    StartsWith,
    Exact,
    RegularExpression,
    Never,
}

/// Bitwarden's per-URI **match type**, as the wire spells it and as design
/// 8a's `Base domain \u{25be}` dropdown offers it.
///
/// The six numbers are Bitwarden's own and are transcribed rather than
/// invented: `0` base domain, `1` host, `2` starts with, `3` exact, `4`
/// regular expression, `5` never. They are what every other Bitwarden client
/// writes into `uris[].match`, and the absence of the key -- or an explicit
/// `null`, which is what Bitwarden's own template sends -- means "use
/// whichever default the client is configured with", which is
/// [`Self::Default`] here.
///
/// **[`Self::Unrecognised`] is the safety catch, and it is the reason this is
/// an enumeration and not an `Option<u8>`.** A `match` this build cannot name
/// -- a seventh type a later Bitwarden adds, a string where a number was
/// expected, an object -- must survive an edit of the item's NAME untouched.
/// It is never offered in the dropdown, it reads as
/// [`UNRECOGNISED_MATCH_LABEL`] in the closed control, and
/// [`UriDraft::to_entry`] writes nothing over it: the value goes back exactly
/// as it arrived, inside the `other` map it arrived in. Moving away from it is
/// possible (the user picks a real row) and moving back is not, which is the
/// honest shape -- this build cannot reconstruct a value it could not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UriMatchChoice {
    /// No `match` key at all, or `"match": null`.
    Default,
    /// `0`.
    BaseDomain,
    /// `1`.
    Host,
    /// `2`.
    StartsWith,
    /// `3`.
    Exact,
    /// `4`.
    RegularExpression,
    /// `5`.
    Never,
    /// Something else entirely. See the type's doc.
    Unrecognised,
}

/// What the closed combo shows for a [`UriMatchChoice::Unrecognised`] value.
///
/// It says the value is there and that this app is not the one that set it,
/// rather than reading blank -- a control whose closed state is empty reads as
/// one that failed to load, which is [`BRAND_UNSET`]'s own argument.
pub fn unrecognised_match_label() -> &'static str {
    crate::i18n::t("edit.unrecognised_match_label")
}

impl UriMatchChoice {
    /// The rows the dropdown offers, in Bitwarden's own order with `Default`
    /// first.
    ///
    /// [`Self::Unrecognised`] is deliberately not in it; see the type's doc.
    /// A slice rather than a second `match` at the draw site, for the reason
    /// `CARD_BRANDS` gives: a hand-written list beside an enumeration is the
    /// "two enumerations that must agree" defect, and the one that drifts
    /// offers a spelling no other client writes.
    pub const OFFERED: [Self; 7] = [
        Self::Default,
        Self::BaseDomain,
        Self::Host,
        Self::StartsWith,
        Self::Exact,
        Self::RegularExpression,
        Self::Never,
    ];

    /// The word the control shows. Bitwarden's own wording for five of them;
    /// `Default` is this app's word for the absent key, said as what it does
    /// rather than as what is missing.
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => crate::i18n::t("edit.match_default"),
            Self::BaseDomain => crate::i18n::t("edit.match_base_domain"),
            Self::Host => crate::i18n::t("edit.match_host"),
            Self::StartsWith => crate::i18n::t("edit.match_starts_with"),
            Self::Exact => crate::i18n::t("edit.match_exact"),
            Self::RegularExpression => crate::i18n::t("edit.match_regex"),
            Self::Never => crate::i18n::t("edit.match_never"),
            Self::Unrecognised => unrecognised_match_label(),
        }
    }

    /// What `uris[].match` held, read.
    ///
    /// `None` -- the key is absent -- and `null` are the same state, because
    /// they are the same state to Bitwarden. Everything else that is not one
    /// of the six numbers is [`Self::Unrecognised`], **including a number
    /// outside the range**: `7` is not "near enough to 5".
    pub fn from_wire(value: Option<&serde_json::Value>) -> Self {
        match value {
            None => Self::Default,
            Some(serde_json::Value::Null) => Self::Default,
            Some(serde_json::Value::Number(n)) => match n.as_u64() {
                Some(0) => Self::BaseDomain,
                Some(1) => Self::Host,
                Some(2) => Self::StartsWith,
                Some(3) => Self::Exact,
                Some(4) => Self::RegularExpression,
                Some(5) => Self::Never,
                _ => Self::Unrecognised,
            },
            Some(_) => Self::Unrecognised,
        }
    }

    /// The value to write for this choice, or `None` for a choice that is
    /// spelled by the key's ABSENCE.
    ///
    /// [`Self::Unrecognised`] answers `None` too, and that is not the same
    /// "remove the key": nothing ever asks it, because [`UriDraft::to_entry`]
    /// only writes when the choice has CHANGED and the user cannot select
    /// this one. The arm exists so the function is total rather than
    /// panicking on a state the type admits.
    pub fn to_wire(self) -> Option<serde_json::Value> {
        let n: u64 = match self {
            Self::BaseDomain => 0,
            Self::Host => 1,
            Self::StartsWith => 2,
            Self::Exact => 3,
            Self::RegularExpression => 4,
            Self::Never => 5,
            Self::Default | Self::Unrecognised => return None,
        };
        Some(serde_json::Value::Number(n.into()))
    }
}

impl MatchType {
    /// What a URI entry's `match` value asks for. `None` is "no match type":
    /// the key is absent or `null`, and the matcher reads it as base domain.
    ///
    /// **A value this build cannot name is [`MatchType::Never`]**, not base
    /// domain. A rule written by a later Bitwarden, or by hand, that this
    /// build does not understand must not pre-pick a login on a guess about
    /// what it meant.
    pub fn from_wire(value: Option<&serde_json::Value>) -> Option<Self> {
        use UriMatchChoice as Choice;
        match Choice::from_wire(value) {
            Choice::Default => None,
            Choice::BaseDomain => Some(Self::BaseDomain),
            Choice::Host => Some(Self::Host),
            Choice::StartsWith => Some(Self::StartsWith),
            Choice::Exact => Some(Self::Exact),
            Choice::RegularExpression => Some(Self::RegularExpression),
            Choice::Never | Choice::Unrecognised => Some(Self::Never),
        }
    }
}

/// One saved website of a login, and the rule it was saved with: what
/// [`matches`] needs and nothing more. Carried by `app::ItemFacts`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedUri {
    /// The website exactly as saved -- not parsed, not trimmed. Exact and
    /// starts-with compare this string.
    pub uri: String,
    /// `None` when the entry carries no match type.
    pub match_type: Option<MatchType>,
}

impl SavedUri {
    /// The entry as the matcher needs it, or `None` for an entry with no
    /// `uri` at all.
    pub fn of(entry: &crate::vault_bridge::UriEntry) -> Option<Self> {
        Some(Self {
            uri: entry.uri.clone()?,
            match_type: MatchType::from_wire(entry.other.get("match")),
        })
    }
}

/// The largest compiled program a saved pattern may become, in bytes.
///
/// `regex` runs in time linear in the input whatever the pattern, so there is
/// no catastrophic backtracking to defend against; what is left is a pattern
/// whose compiled form is huge. A megabyte is far past any URL rule a person
/// writes, and a pattern past it matches nothing, like an invalid one.
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// Whether the website `saved`, with the rule `match_type`, matches `page`.
pub fn matches(saved: &str, match_type: Option<MatchType>, page: &Url) -> bool {
    // An empty entry matches nothing under any rule. Bitwarden's
    // `if (!this.uri) return false` -- without it, "starts with" an empty
    // string would match every page.
    if saved.trim().is_empty() {
        return false;
    }
    match match_type.unwrap_or(MatchType::BaseDomain) {
        MatchType::BaseDomain => match (saved_url(saved), base_domain(page)) {
            (Some(saved), Some(page_domain)) => {
                base_domain(&saved) == Some(page_domain) && !blacklisted(&saved, page)
            }
            _ => false,
        },
        MatchType::Host => match (saved_url(saved), host_and_port(page)) {
            (Some(saved), Some(page)) => host_and_port(&saved) == Some(page),
            _ => false,
        },
        MatchType::StartsWith => page.as_str().starts_with(saved),
        MatchType::Exact => page.as_str() == saved,
        MatchType::RegularExpression => regex::RegexBuilder::new(saved)
            .case_insensitive(true)
            .size_limit(REGEX_SIZE_LIMIT)
            .build()
            .is_ok_and(|pattern| pattern.is_match(page.as_str())),
        MatchType::Never => false,
    }
}

/// Whether the website `saved` is on the same site as `page` -- an `http` or
/// `https` website (or one without a scheme, read as `http`) whose base domain
/// is `page`'s, by the same comparison the base-domain rule makes: the
/// registrable domain, or the host alone for `localhost` and an IP address.
///
/// **Not a match, and the opposite of one in how it is used.** It ignores the
/// entry's own rule and Bitwarden's blacklist on purpose: the account picker
/// asks it of a login [`matches`] REFUSED, to tell "saved for some other
/// website" (the title may still guess it) from "saved for this very site,
/// under a rule that refuses this page" -- an Exact address elsewhere on the
/// site, a `Never`, `google.com` on `script.google.com` -- which the title
/// must not bring back. See `app_candidates::ranked`, which asks it only of a
/// page address that is the browser's whole one, and [`refuses_by_host_alone`]
/// of one built on elided text.
pub fn same_site(saved: &str, page: &Url) -> bool {
    if saved.trim().is_empty() {
        return false;
    }
    match (saved_url(saved), base_domain(page)) {
        (Some(saved), Some(page_domain)) => base_domain(&saved) == Some(page_domain),
        _ => false,
    }
}

/// **Whether the website `saved`, on `page`'s own site, refuses `page` by
/// what the page's host alone decides** -- so the refusal holds whatever the
/// page's scheme and path turn out to be, and whether or not Chrome elided a
/// `www.` from it.
///
/// `app_candidates::ranked` asks this when the page address is a guess built
/// on elided text (`browser_url::PageAddress`), where only a refusal the guess
/// cannot have caused may keep a login out. What such a guess knows: the host
/// the field showed, `H`, and its port. Firefox trims a scheme and never a
/// `www.`; Chrome elides the scheme and only ever REMOVES a `www.`. So the
/// page's real host is `H` or `www.` + `H`, and nothing else.
///
/// * **Never** refuses every page.
/// * **Base domain** (also what no match type means) refuses when Bitwarden's
///   blacklist excludes the page's host for the saved base domain
///   (`google.com` on `script.google.com`). For a website [`same_site`]
///   accepts, the base-domain rule refusing IS the blacklist: [`matches`]
///   compares the same base domains and then asks the one blacklist, so this
///   asks [`matches`] rather than keeping a second copy of either.
/// * **Host, Exact and StartsWith** each fix a host and port, and refuse when
///   that host and port is none the page can have: not `(H, port)`, not
///   `(www.H, port)`, and not `(H` without a leading `www.`, `port)` -- the
///   last is not a host the page can have, and accepting it only ever offers
///   more. Host `mail.google.com` on a guessed `https://accounts.google.com/`
///   is refused; Host `www.x.com` and Exact `http://x.com/login` on a guessed
///   `https://x.com/` are not, because only the `www.`, the scheme and the path
///   are in doubt there (see `could_be_the_pages_host`).
/// * **StartsWith saved as `http://` or `https://` and an authority with
///   nothing after it** is the exception, and is `false`: such a string is a
///   prefix of LONGER authorities -- `https://x.com:8` of `https://x.com:8080/`,
///   `https://a.x.com` of `https://a.x.com-b.x.com/` -- so its host is not the
///   only host it matches. Once anything follows the authority (a `/`, `?` or
///   `#`), the page's serialised authority must end exactly where the saved one
///   does, and the saved host and port are the only ones it can match. A saved
///   string without `http://` or `https://` in front can never be a prefix of a
///   page's address at all, so judging it by its host is never wrong. (Ending
///   exactly at the authority was the other rule considered, and is precisely
///   the case that is not safe.)
/// * **Regex** reads whatever its pattern says, and is `false`.
///
/// The port is the guess's: `host_and_port` reads `None` for the default of
/// the guessed `https`. A real `http` page on port `443` would show as
/// `x.com:443` and be guessed as `https://x.com/` with no port, refusing a
/// login saved for `http://x.com:443` -- a refusal the guess caused, accepted
/// because it is the direction that offers less.
pub fn refuses_by_host_alone(saved: &str, match_type: Option<MatchType>, page: &Url) -> bool {
    if !same_site(saved, page) {
        return false;
    }
    match match_type.unwrap_or(MatchType::BaseDomain) {
        MatchType::Never => true,
        MatchType::BaseDomain => !matches(saved, match_type, page),
        MatchType::StartsWith if ends_at_its_authority(saved) => false,
        MatchType::Host | MatchType::StartsWith | MatchType::Exact => !could_be_the_pages_host(saved, page),
        MatchType::RegularExpression => false,
    }
}

/// Whether the saved website `saved` names a host and port `page`'s real
/// address can have, when `page` was built on elided text: its host `H`, or
/// `www.` + `H` (the `www.` Chrome elides), or `H` without a leading `www.`
/// (harmless: it only ever offers more). A saved website with no web host
/// says nothing, and is `true`, so it refuses nothing.
fn could_be_the_pages_host(saved: &str, page: &Url) -> bool {
    let (Some((saved_host, saved_port)), Some((host, port))) =
        (saved_url(saved).as_ref().and_then(host_and_port), host_and_port(page))
    else {
        return true;
    };
    saved_port == port
        && (saved_host == host
            || saved_host.strip_prefix("www.") == Some(host.as_str())
            || host.strip_prefix("www.") == Some(saved_host.as_str()))
}

/// Whether `saved` is `http://` or `https://` followed by an authority and
/// nothing else -- no `/`, `?` or `#` after it -- which, as a StartsWith
/// string, is also a prefix of longer authorities. See
/// [`refuses_by_host_alone`].
fn ends_at_its_authority(saved: &str) -> bool {
    saved
        .strip_prefix("https://")
        .or_else(|| saved.strip_prefix("http://"))
        .is_some_and(|rest| !rest.contains(['/', '?', '#']))
}

/// A saved website as a web URL for the two host rules.
///
/// It is parsed as written first, and only when that fails -- or yields a URL
/// with no host, which is what `localhost:3000` does (scheme `localhost`, path
/// `3000`) -- is it retried with `http://` in front. A test for the substring
/// `://` was the first version and was wrong: `example.com/r?u=https://other.com`
/// contains one, and is a scheme-less website with a redirect in its query.
///
/// **A scheme that is not `http` or `https` yields `None`**: `androidapp://com.example.app`
/// parses with a host, and must not match a page on `example.app`. A scheme-less
/// string has been given `http://` by then, so it is never caught by this.
fn saved_url(saved: &str) -> Option<Url> {
    let saved = saved.trim();
    let url = match Url::parse(saved) {
        Ok(url) if url.has_host() => url,
        _ => Url::parse(&format!("http://{saved}")).ok()?,
    };
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// Bitwarden's `DomainMatchBlacklist`: saved base domain -> page hosts that the
/// base-domain rule must NOT match it with, though the registrable domains are
/// equal. `script.google.com` runs arbitrary user scripts, so a login saved for
/// `google.com` is not offered there. Only the base-domain rule asks.
const DOMAIN_MATCH_BLACKLIST: &[(&str, &[&str])] = &[("google.com", &["script.google.com"])];

/// Whether `page`'s host is excluded for the website `saved` (already known to
/// share `page`'s registrable domain).
fn blacklisted(saved: &Url, page: &Url) -> bool {
    let (Some(domain), Some(host)) = (base_domain(saved), host_and_port(page).map(|(host, _)| host)) else {
        return false;
    };
    DOMAIN_MATCH_BLACKLIST
        .iter()
        .any(|(listed, hosts)| *listed == domain && hosts.contains(&host.as_str()))
}

/// The host, lowercased and without a trailing dot, and the port as the URL
/// spells it -- `None` for the scheme's default, so `https://x` and
/// `https://x:443` are one place, as they are to a browser.
fn host_and_port(url: &Url) -> Option<(String, Option<u16>)> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((host, url.port()))
}

/// What base domain compares: the registrable domain, or -- for `localhost`
/// and an IP address, which have none -- the host, WITHOUT a port.
///
/// Bitwarden's `Utils.getDomain` returns the hostname for those, and a
/// hostname has no port, so `localhost:3000` and `localhost:8080` are one
/// domain to the base-domain rule. (The Host rule is the one that compares
/// ports: see [`host_and_port`].)
///
/// **The IP arm is not an optimisation.** The public-suffix list knows nothing
/// about addresses: asked about `192.168.1.10` it answers `1.10`, so every
/// address ending in `.1.10` would be one "domain".
fn base_domain(url: &Url) -> Option<String> {
    match url.host()? {
        Host::Ipv4(_) | Host::Ipv6(_) => host_and_port(url).map(|(host, _)| host),
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.');
            if domain.eq_ignore_ascii_case("localhost") {
                return host_and_port(url).map(|(host, _)| host);
            }
            psl::domain_str(domain).map(|registrable| registrable.to_ascii_lowercase())
        }
    }
}

/// The registrable domain of a host or a saved website, by the same
/// public-suffix rules [`base_domain`] compares with: `dashboard.brex.com` is
/// `brex.com`, and `chase.co.uk` is itself.
///
/// **`None` for an IP address, `localhost`, or a value that is not a web
/// address.** None of them has a registrable domain; [`base_domain`]'s answer
/// for the first two is the host itself, which is a comparison key and not a
/// name. The card form's bank label asks this to name a bank, and a bank
/// named `192` is worse than the address it came from.
pub fn registrable_domain(saved: &str) -> Option<String> {
    let url = saved_url(saved)?;
    match url.host()? {
        Host::Domain(domain) if !domain.trim_end_matches('.').eq_ignore_ascii_case("localhost") => {
            base_domain(&url)
        }
        Host::Domain(_) | Host::Ipv4(_) | Host::Ipv6(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registrable_domain_is_the_public_suffix_lists_and_nothing_for_an_address() {
        assert_eq!(registrable_domain("dashboard.brex.com").as_deref(), Some("brex.com"));
        assert_eq!(registrable_domain("https://www.Chase.co.uk/login").as_deref(), Some("chase.co.uk"));
        assert_eq!(registrable_domain("brex.com").as_deref(), Some("brex.com"));
        assert_eq!(registrable_domain("192.168.1.10"), None);
        assert_eq!(registrable_domain("http://[::1]:8080/"), None);
        assert_eq!(registrable_domain("localhost"), None);
        assert_eq!(registrable_domain("not a url"), None);
        assert_eq!(registrable_domain(""), None);
    }

    fn page(text: &str) -> Url {
        Url::parse(text).expect("the fixture page is a URL")
    }

    fn base(saved: &str, at: &str) -> bool {
        matches(saved, Some(MatchType::BaseDomain), &page(at))
    }

    #[test]
    fn base_domain_matches_a_subdomain_of_the_saved_domain() {
        assert!(base("https://google.com", "https://accounts.google.com/signin"));
        assert!(base("https://accounts.google.com", "https://mail.google.com/"));
        assert!(!base("https://google.com", "https://google.org/"), "another TLD is another site");
    }

    #[test]
    fn no_match_type_is_base_domain() {
        assert!(matches("https://google.com", None, &page("https://accounts.google.com/")));
        assert!(!matches("https://google.com", None, &page("https://example.com/")));
    }

    #[test]
    fn base_domain_uses_the_public_suffix_list_and_not_the_last_two_labels() {
        assert!(base("https://bbc.co.uk", "https://www.bbc.co.uk/account"));
        assert!(
            !base("https://bbc.co.uk", "https://other.co.uk/"),
            "`co.uk` is a public suffix: two sites under it are two sites"
        );
        assert!(base("https://example.co.jp", "https://a.b.example.co.jp/"));
    }

    #[test]
    fn base_domain_keeps_private_suffixes_apart() {
        assert!(
            !base("https://alice.github.io", "https://bob.github.io/"),
            "`github.io` is a private suffix: alice's login must not be offered on bob's page"
        );
        assert!(base("https://alice.github.io", "https://alice.github.io/blog/"));
    }

    #[test]
    fn a_saved_website_without_a_scheme_is_read_as_http() {
        assert!(base("bbc.co.uk", "https://www.bbc.co.uk/"));
        assert!(matches("accounts.google.com", Some(MatchType::Host), &page("https://accounts.google.com/")));
    }

    #[test]
    fn base_domain_compares_ip_addresses_by_address_and_not_by_port() {
        assert!(base("192.168.1.10", "https://192.168.1.10/login"));
        assert!(!base("192.168.1.10", "https://192.168.1.11/"));
        assert!(
            !base("10.0.1.10", "https://192.168.1.10/"),
            "the suffix list reads both of these as `1.10`; an address is not a domain"
        );
        assert!(base("192.168.1.10:8443", "https://192.168.1.10:8443/"));
        assert!(
            base("192.168.1.10:8443", "https://192.168.1.10:9443/"),
            "Bitwarden's getDomain returns the hostname, which has no port"
        );
        assert!(base("https://[::1]:8080", "http://[::1]:8080/"));
        assert!(base("https://[::1]:8080", "http://[::1]:9090/"));
        assert!(!base("https://[::1]:8080", "http://[::2]:8080/"));
    }

    #[test]
    fn base_domain_compares_localhost_by_host_and_not_by_port() {
        assert!(base("http://localhost:3000", "http://localhost:3000/login"));
        assert!(
            base("http://localhost:3000", "http://localhost:8080/"),
            "Bitwarden's getDomain returns the hostname, which has no port"
        );
        assert!(base("localhost", "https://localhost/"));
        assert!(base("localhost:3000", "http://localhost:8080/"));
    }

    #[test]
    fn host_still_compares_the_port_for_localhost_and_ip_addresses() {
        let host = |saved: &str, at: &str| matches(saved, Some(MatchType::Host), &page(at));
        assert!(host("http://localhost:3000", "http://localhost:3000/login"));
        assert!(!host("http://localhost:3000", "http://localhost:8080/"));
        assert!(host("192.168.1.10:8443", "https://192.168.1.10:8443/"));
        assert!(!host("192.168.1.10:8443", "https://192.168.1.10:9443/"));
    }

    #[test]
    fn a_saved_website_is_parsed_as_written_before_http_is_put_in_front() {
        assert!(
            base("example.com/r?u=https://other.com", "https://www.example.com/"),
            "a `://` in the query does not make the website a URL with a scheme"
        );
        assert!(
            !base("example.com/r?u=https://other.com", "https://other.com/"),
            "and it is example.com that was saved, not other.com"
        );
        assert!(base("localhost:3000", "http://localhost:3000/"));
        assert!(base("example.com:8443", "https://example.com/"));
    }

    #[test]
    fn google_com_is_not_offered_on_script_google_com_under_base_domain() {
        assert!(!base("https://google.com", "https://script.google.com/home"));
        assert!(!base("google.com", "https://script.google.com/"));
        assert!(
            !base("https://accounts.google.com", "https://script.google.com/"),
            "the blacklist is keyed by the saved website's base domain, whatever its subdomain"
        );
        assert!(base("https://google.com", "https://mail.google.com/"), "control: the rest of google.com still matches");
        assert!(
            !base("https://script.google.com", "https://script.google.com/"),
            "as in Bitwarden, the key is the saved base domain: a login for script.google.com itself needs the Host rule"
        );
        assert!(
            base("https://google.com", "https://other.script.google.com/"),
            "control: Bitwarden's set holds exactly the one host, as written"
        );
    }

    #[test]
    fn the_blacklist_belongs_to_base_domain_alone() {
        let page = page("https://script.google.com/home");
        assert!(matches("https://script.google.com", Some(MatchType::Host), &page));
        assert!(matches("https://script.google.com", Some(MatchType::StartsWith), &page));
        assert!(matches("^https://script\\.google\\.com/", Some(MatchType::RegularExpression), &page));
        assert!(matches("https://script.google.com/home", Some(MatchType::Exact), &page));
    }

    #[test]
    fn base_domain_and_host_ignore_a_saved_website_that_is_not_http_or_https() {
        let at = page("https://example.app/");
        for rule in [None, Some(MatchType::BaseDomain), Some(MatchType::Host)] {
            assert!(!matches("androidapp://com.example.app", rule, &at), "{rule:?}");
            assert!(!matches("androidapp://example.app", rule, &at), "{rule:?}");
            assert!(!matches("ftp://example.app/", rule, &at), "{rule:?}");
        }
        assert!(matches("example.app", Some(MatchType::BaseDomain), &at), "control: no scheme is http");
        assert!(matches("http://example.app", Some(MatchType::Host), &at), "control: http is a web scheme");
    }

    #[test]
    fn base_domain_does_not_match_a_bare_public_suffix() {
        assert!(
            !base("https://co.uk", "https://bbc.co.uk/"),
            "a public suffix has no registrable domain, so it matches nothing"
        );
    }

    #[test]
    fn internationalised_domains_compare_in_their_ascii_form() {
        assert!(base("https://bücher.de", "https://shop.xn--bcher-kva.de/"));
        assert!(base("https://xn--bcher-kva.de", "https://bücher.de/"));
    }

    #[test]
    fn host_needs_the_same_host_and_port_and_ignores_the_scheme() {
        let host = |saved: &str, at: &str| matches(saved, Some(MatchType::Host), &page(at));
        assert!(host("https://accounts.google.com", "https://accounts.google.com/x"));
        assert!(!host("https://accounts.google.com", "https://mail.google.com/"));
        assert!(host("example.com:8443", "https://example.com:8443/"));
        assert!(!host("example.com:8443", "https://example.com/"));
        assert!(host("http://example.com", "https://example.com/"), "Bitwarden's host rule has no scheme in it");
        assert!(host("https://EXAMPLE.com", "https://example.com/"));
    }

    #[test]
    fn starts_with_compares_the_page_url_as_a_string() {
        let starts = |saved: &str, at: &str| matches(saved, Some(MatchType::StartsWith), &page(at));
        assert!(starts("https://example.com/app", "https://example.com/app/login"));
        assert!(!starts("https://example.com/app", "https://example.com/other"));
        assert!(!starts("https://example.com/App", "https://example.com/app/"), "case-sensitive, as Bitwarden is");
    }

    #[test]
    fn exact_needs_the_whole_url() {
        let exact = |saved: &str, at: &str| matches(saved, Some(MatchType::Exact), &page(at));
        assert!(exact("https://example.com/login", "https://example.com/login"));
        assert!(!exact("https://example.com/login", "https://example.com/login?next=1"));
    }

    #[test]
    fn a_regular_expression_matches_case_insensitively() {
        let re = |saved: &str, at: &str| matches(saved, Some(MatchType::RegularExpression), &page(at));
        assert!(re(r"^https://(www\.)?example\.com/", "https://www.example.com/login"));
        assert!(re(r"^HTTPS://EXAMPLE\.COM/", "https://example.com/"));
        assert!(!re(r"^https://example\.com/", "https://example.org/"));
    }

    #[test]
    fn an_invalid_regular_expression_matches_nothing() {
        let re = |saved: &str| matches(saved, Some(MatchType::RegularExpression), &page("https://example.com/"));
        assert!(!re("("), "an unbalanced group is not a pattern");
        assert!(!re("(?<=a)b"), "JavaScript's look-behind is not this crate's syntax");
        assert!(re("example"), "control: a valid pattern does match this page");
    }

    #[test]
    fn never_matches_nothing() {
        assert!(!matches("https://example.com", Some(MatchType::Never), &page("https://example.com/")));
    }

    #[test]
    fn an_empty_or_unreadable_saved_website_matches_nothing() {
        for rule in [None, Some(MatchType::Host), Some(MatchType::StartsWith), Some(MatchType::RegularExpression)] {
            assert!(!matches("", rule, &page("https://example.com/")), "{rule:?}");
            assert!(!matches("   ", rule, &page("https://example.com/")), "{rule:?}");
        }
        assert!(!base("http://exa mple.com", "https://example.com/"));
    }

    #[test]
    fn the_match_value_is_read_with_the_edit_forms_own_reader() {
        use serde_json::json;
        assert_eq!(MatchType::from_wire(None), None);
        assert_eq!(MatchType::from_wire(Some(&json!(null))), None);
        assert_eq!(MatchType::from_wire(Some(&json!(0))), Some(MatchType::BaseDomain));
        assert_eq!(MatchType::from_wire(Some(&json!(1))), Some(MatchType::Host));
        assert_eq!(MatchType::from_wire(Some(&json!(2))), Some(MatchType::StartsWith));
        assert_eq!(MatchType::from_wire(Some(&json!(3))), Some(MatchType::Exact));
        assert_eq!(MatchType::from_wire(Some(&json!(4))), Some(MatchType::RegularExpression));
        assert_eq!(MatchType::from_wire(Some(&json!(5))), Some(MatchType::Never));
        assert_eq!(
            MatchType::from_wire(Some(&json!(7))),
            Some(MatchType::Never),
            "a rule this build cannot read must not pre-pick anything"
        );
        assert_eq!(MatchType::from_wire(Some(&json!("exact"))), Some(MatchType::Never));
    }

    #[test]
    fn a_saved_uri_carries_its_entrys_match_value() {
        let entry: crate::vault_bridge::UriEntry =
            serde_json::from_str(r#"{"uri":"https://example.com","match":3}"#).unwrap();
        assert_eq!(
            SavedUri::of(&entry),
            Some(SavedUri { uri: "https://example.com".to_string(), match_type: Some(MatchType::Exact) })
        );
        let no_uri: crate::vault_bridge::UriEntry = serde_json::from_str(r#"{"match":3}"#).unwrap();
        assert_eq!(SavedUri::of(&no_uri), None, "an entry with no website is not a website");
    }

    #[test]
    fn same_site_is_the_base_domain_whatever_the_rule_or_the_blacklist_says() {
        let at = page("https://script.google.com/home");
        assert!(same_site("https://google.com", &at), "the blacklist is a rule, not another site");
        assert!(!matches("https://google.com", None, &at), "control: the rule itself refuses this page");
        assert!(same_site("google.com", &page("https://accounts.google.com/")));
        assert!(same_site("https://bank.com/login", &page("https://bank.com/other")));
        assert!(!same_site("https://google.org", &at));
        assert!(!same_site("https://bbc.co.uk", &page("https://other.co.uk/")), "the public-suffix list still decides");
        assert!(!same_site("https://alice.github.io", &page("https://bob.github.io/")));
    }

    #[test]
    fn same_site_compares_localhost_and_ip_addresses_by_host_alone() {
        assert!(same_site("http://localhost:3000", &page("http://localhost:8080/")));
        assert!(same_site("192.168.1.10:8443", &page("https://192.168.1.10/")));
        assert!(!same_site("10.0.1.10", &page("https://192.168.1.10/")), "the suffix list's `1.10` is not a site");
    }

    #[test]
    fn same_site_needs_a_web_website() {
        let at = page("https://example.app/");
        assert!(!same_site("androidapp://example.app", &at));
        assert!(!same_site("", &at));
        assert!(!same_site("   ", &at));
        assert!(!same_site(r"^https://example\.app/", &at), "a pattern is not a website");
        assert!(same_site("example.app", &at), "control: no scheme is http");
        assert!(!same_site("https://co.uk", &page("https://co.uk/")), "a bare public suffix is no site");
    }

    #[test]
    fn never_and_the_blacklist_refuse_by_the_host_alone() {
        let at = page("https://script.google.com/");
        for rule in [None, Some(MatchType::BaseDomain)] {
            assert!(refuses_by_host_alone("google.com", rule, &at), "{rule:?}: the blacklist");
            assert!(refuses_by_host_alone("https://accounts.google.com", rule, &at), "{rule:?}");
            assert!(!refuses_by_host_alone("google.com", rule, &page("https://mail.google.com/")), "{rule:?}: control");
        }
        assert!(refuses_by_host_alone("https://x.com", Some(MatchType::Never), &page("https://x.com/")));
        assert!(refuses_by_host_alone("http://www.x.com/a", Some(MatchType::Never), &page("https://x.com/b")));
    }

    #[test]
    fn a_refusal_the_guess_may_have_caused_is_not_a_refusal_by_the_host_alone() {
        let at = page("https://x.com/");
        assert!(!refuses_by_host_alone("www.x.com", Some(MatchType::Host), &at), "Chrome elides the `www.`");
        assert!(!refuses_by_host_alone("http://x.com/login", Some(MatchType::Exact), &at));
        assert!(!refuses_by_host_alone("http://x.com/", Some(MatchType::StartsWith), &at));
        assert!(!refuses_by_host_alone("https://www.x.com/a", Some(MatchType::StartsWith), &at));
        assert!(
            !refuses_by_host_alone("x.com", Some(MatchType::Host), &page("https://www.x.com/")),
            "a `www.` the field showed, missing from the saved host: harmless to accept"
        );
        assert!(!refuses_by_host_alone(r"^http://x\.com/", Some(MatchType::RegularExpression), &at));
        assert!(
            !refuses_by_host_alone("https://y.com", Some(MatchType::Never), &at),
            "a Never on another site says nothing about this one"
        );
        assert!(!refuses_by_host_alone("google.com", None, &page("https://script.google.org/")));
    }

    /// **Another host on the same site is refused by the host alone.** The
    /// page's real host is the one the field showed, or `www.` + it; a Host,
    /// Exact or StartsWith website fixing any other host refuses the page
    /// whatever its scheme and path.
    #[test]
    fn another_host_on_the_site_refuses_by_the_host_alone() {
        let at = page("https://accounts.google.com/");
        assert!(refuses_by_host_alone("mail.google.com", Some(MatchType::Host), &at));
        assert!(refuses_by_host_alone("https://www.google.com", Some(MatchType::Host), &at));
        assert!(refuses_by_host_alone("https://mail.x.com/a", Some(MatchType::Exact), &page("https://x.com/")));
        assert!(refuses_by_host_alone("https://mail.x.com/", Some(MatchType::StartsWith), &page("https://x.com/")));
        assert!(refuses_by_host_alone("https://mail.x.com?a", Some(MatchType::StartsWith), &page("https://x.com/")));
        assert!(
            refuses_by_host_alone("mail.x.com", Some(MatchType::StartsWith), &page("https://x.com/")),
            "no scheme in front: never a prefix of any page's address"
        );
        assert!(
            refuses_by_host_alone("https://www.www.x.com/a", Some(MatchType::Exact), &page("https://x.com/")),
            "Chrome elides one `www.`, not two"
        );
        assert!(
            !refuses_by_host_alone(r"^https://mail\.x\.com/", Some(MatchType::RegularExpression), &page("https://x.com/")),
            "a pattern names no host"
        );
    }

    #[test]
    fn another_port_on_the_same_host_refuses_by_the_host_alone() {
        let at = page("https://x.com:8443/");
        assert!(refuses_by_host_alone("x.com:9443", Some(MatchType::Host), &at));
        assert!(refuses_by_host_alone("https://x.com/login", Some(MatchType::Exact), &at));
        assert!(refuses_by_host_alone("https://x.com:8/", Some(MatchType::StartsWith), &page("https://x.com:8080/")));
        assert!(!refuses_by_host_alone("x.com:8443", Some(MatchType::Host), &at), "control: the same port");
    }

    /// A StartsWith string that stops at its authority is a prefix of longer
    /// authorities, so its host is not the only one it can match.
    #[test]
    fn a_starts_with_that_ends_at_its_authority_does_not_refuse_by_the_host_alone() {
        let longer_port = page("https://x.com:8080/");
        assert!(matches("https://x.com:8", Some(MatchType::StartsWith), &longer_port), "control: it does match");
        assert!(!refuses_by_host_alone("https://x.com:8", Some(MatchType::StartsWith), &longer_port));
        let longer_host = page("https://a.x.com-b.x.com/");
        assert!(matches("https://a.x.com", Some(MatchType::StartsWith), &longer_host), "control: it does match");
        assert!(!refuses_by_host_alone("https://a.x.com", Some(MatchType::StartsWith), &longer_host));
        assert!(
            refuses_by_host_alone("https://a.x.com", Some(MatchType::Host), &longer_host),
            "control: the Host rule compares the host whole"
        );
    }

    #[test]
    fn the_matcher_writes_no_log_line() {
        let source = include_str!("uri_match.rs");
        let production = source
            .split_once(concat!("#[cfg(", "test)]"))
            .map_or(source, |(above, _)| above);
        assert!(production.len() < source.len(), "control: the test gate was not found");
        assert!(
            !production.contains(concat!("log", "::")),
            "uri_match logs: both of its inputs are websites the user visits"
        );
    }
}
