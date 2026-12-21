//! Which vault items plausibly belong to the foreground window.
//!
//! **Deliberately looser than `match_engine::MatchEngine`, and
//! deliberately separate from it.** The engine answers one item or nothing,
//! from an `AppMatch` the user configured; that is what a *fill* is allowed to
//! act on unattended. This answers a ranked list from guesses, and nothing it
//! returns is ever typed without the user picking it -- which is what makes a
//! loose matcher safe here and would make it dangerous there.
//!
//! **In a browser there is one more signal, and it outranks the rest**: the
//! page address `crate::browser_url` read out of the address bar, held against
//! every saved website by Bitwarden's own rules (`crate::uri_match`). It puts
//! the logins saved for that website on top, where the card's first row --
//! which the card focuses when it opens -- is the one Enter takes. It never
//! types anything by itself, for this module's reason above.
//!
//! Pure: it is told whether the window is a browser's, and takes `&[ItemFacts]`
//! rather than a cache, so the whole of it is testable with fixtures and no
//! window, no vault and no clock. Its tests are the Windows app's.


/// One row of the picker. **Display strings and an id -- never a password.**
/// The secret is fetched at dispatch by the component that already holds it;
/// a copy carried here would be a second, non-zeroizing home for it that lived
/// as long as the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub username: String,
}

/// Below this length a title word matches too much to mean anything: "on",
/// "to" and "a" appear in most window titles and most item names.
const MIN_TITLE_WORD: usize = 4;

/// Strongest first. The number is a sort key, not a confidence score, and
/// nothing downstream may treat it as one.
///
/// `RANK_URL` is the only rank a page can earn, and the only one that is not
/// a guess: the user saved that website on that login.
const RANK_URL: u8 = 0;
const RANK_URI_HOST: u8 = 1;
const RANK_NAME: u8 = 2;
const RANK_TITLE: u8 = 3;

/// How strict the rule that accepted a page was; smaller is stricter. Only
/// the `RANK_URL` tier uses it, to break ties inside the tier: of two logins
/// saved for the page, the one the user saved most exactly is the one the card
/// focuses. The order is Bitwarden's rules by how much of the page each one
/// has to see: Exact, StartsWith, Regex, Host, then base domain (also what no
/// match type means). `Never` cannot have accepted a page, so it shares the
/// loosest value rather than needing an arm that can't happen.
fn strictness(rule: Option<crate::uri_match::MatchType>) -> u8 {
    use crate::uri_match::MatchType;
    match rule {
        Some(MatchType::Exact) => 0,
        Some(MatchType::StartsWith) => 1,
        Some(MatchType::RegularExpression) => 2,
        Some(MatchType::Host) => 3,
        Some(MatchType::BaseDomain) | Some(MatchType::Never) | None => 4,
    }
}

/// The exe name without its extension, lowercased: `Slack.exe` -> `slack`.
fn stem(exe_name: &str) -> String {
    exe_name
        .rsplit_once('.')
        .map(|(before, _)| before)
        .unwrap_or(exe_name)
        .to_ascii_lowercase()
}

fn ranked(
    exe_name: &str,
    browser: bool,
    title: &str,
    item: &crate::item_facts::ItemFacts,
    page: Option<&crate::page_address::PageAddress>,
) -> Option<(u8, u8)> {
    if let Some(crate::page_address::PageAddress { url: page, complete }) = page {
        // An item with several accepted websites is as strict as its
        // strictest one. A guessed address (`complete == false`) ranks
        // exactly as a whole one: what it matches, it matches.
        let strictest = item
            .uris
            .iter()
            .filter(|saved| crate::uri_match::matches(&saved.uri, saved.match_type, page))
            .map(|saved| strictness(saved.match_type))
            .min();
        if let Some(strictest) = strictest {
            return Some((RANK_URL, strictest));
        }
        // **A guess must not overrule the login's own saved website.** This
        // login was saved for this very site, and the rule it was saved with
        // -- Exact or StartsWith elsewhere on the site, a regex, Host on
        // another subdomain, Never, or Bitwarden's `google.com` /
        // `script.google.com` blacklist -- just refused this page. The title
        // is written by the page; letting it rank the login anyway would
        // undo the user's rule on the strength of the one string a page
        // controls (a "Google Sign-in" title on `script.google.com`, where
        // anyone's script runs, offering the user's Google login). So it is
        // left out. A login saved for some OTHER site, or for none, knows
        // nothing about this page and keeps the title's guess below.
        //
        // **Only a refusal the address can vouch for.** When `page` is the
        // browser's whole address, every refusal above is real. When it was
        // built on elided text -- Chrome showing `x.com`, Firefox trimming
        // the scheme -- its scheme, its `www.` and (in Chrome) its path are
        // `browser_url::parse`'s guess, and a login saved as Host `www.x.com`
        // or Exact `http://x.com/login` "refused" the guess, not the page.
        // Leaving it out on that would hide the user's own login on its own
        // site. What the guess cannot have caused is a refusal decided by the
        // host, which the field shows exactly, `www.` aside
        // (`uri_match::refuses_by_host_alone`): a `Never`, the blacklist, and
        // a Host, Exact or StartsWith website on another host or port of the
        // site -- Host `mail.google.com` on a guessed
        // `https://accounts.google.com/` -- which no scheme, path or `www.`
        // could make match. Only those keep the login out of a guessed page;
        // any other keeps its title guess below.
        let refused = |saved: &crate::uri_match::SavedUri| {
            if *complete {
                crate::uri_match::same_site(&saved.uri, page)
            } else {
                crate::uri_match::refuses_by_host_alone(&saved.uri, saved.match_type, page)
            }
        };
        if item.uris.iter().any(refused) {
            return None;
        }
    }

    // **No executable-name rank in a browser.** `chrome` against item names
    // and domains is noise there: it surfaces a "Chrome sync" login, or any
    // login saved at `chrome.google.com`, on every website the user visits.
    // The browser's executable says nothing about the page, which is the
    // whole reason `match_engine` refuses browsers.
    let stem = if browser { String::new() } else { stem(exe_name) };
    let name = item.name.to_ascii_lowercase();

    if !stem.is_empty() {
        for saved in &item.uris {
            let Some(domain) = crate::favicon::domain_from_uri(&saved.uri) else { continue };
            if domain.to_ascii_lowercase().contains(&stem) {
                return Some((RANK_URI_HOST, 0));
            }
        }
        if !name.is_empty() && name.contains(&stem) {
            return Some((RANK_NAME, 0));
        }
    }

    if !name.is_empty() {
        for word in title.to_ascii_lowercase().split(|c: char| !c.is_alphanumeric()) {
            if word.len() >= MIN_TITLE_WORD && name.contains(word) {
                return Some((RANK_TITLE, 0));
            }
        }
    }

    None
}

/// The ranked candidates for this window, strongest first. Ties keep the
/// vault's own order, so the list is stable between presses. Inside the
/// `RANK_URL` tier a tie is first broken by the stricter saved rule (see
/// [`strictness`]), and only then by vault order.
/// Takes [`crate::item_facts::ItemFacts`] rather than `VaultItem`s, and that is the
/// point rather than a convenience: a `VaultItem` carries a password, so a
/// matcher over a slice of them meant the daemon holding every password in
/// the vault to answer which windows look familiar. It needs a name and some
/// URIs.
///
/// `page` is the browser's address, when one was read; `None` everywhere
/// else, and then nothing about the URL rank applies. In a browser the
/// exe-stem ranks are dropped even when `page` is `None`. With a `page`, a
/// login saved for that same site whose own rule refused the page is not a
/// candidate at all: no title or name guess brings it back (see [`ranked`]).
/// When the address is a guess built on elided text
/// ([`crate::page_address::PageAddress::complete`] is `false`), only a refusal
/// the page's host decides keeps a login out that way: `Never`, Bitwarden's
/// blacklist, or a Host, Exact or StartsWith website on another host or port
/// of the site (see [`crate::uri_match::refuses_by_host_alone`]).
pub fn candidates(
    exe_name: &str,
    browser: bool,
    title: &str,
    items: &[crate::item_facts::ItemFacts],
    page: Option<&crate::page_address::PageAddress>,
) -> Vec<Candidate> {
    let mut scored: Vec<((u8, u8), Candidate)> = Vec::new();
    for item in items {
        // No id, nothing to fill from later: not a candidate, however well it
        // reads.
        if item.id.is_empty() {
            continue;
        }
        let Some(rank) = ranked(exe_name, browser, title, item, page) else { continue };
        scored.push((
            rank,
            Candidate {
                id: item.id.clone(),
                name: item.name.clone(),
                username: item.username.clone(),
            },
        ));
    }
    // `sort_by_key` is stable, which is what keeps ties in vault order.
    scored.sort_by_key(|(rank, _)| *rank);
    scored.into_iter().map(|(_, c)| c).collect()
}
