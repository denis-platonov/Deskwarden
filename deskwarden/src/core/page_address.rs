//! The address of a web page, as a browser shows it.

/// The longest address-bar text that is parsed at all, in bytes.
///
/// A sign-in page's address is a few hundred characters. The field can hold a
/// pasted `data:` URL of megabytes, and nothing on that path is a website a
/// login was saved for.
pub const MAX_ADDRESS_LEN: usize = 8192;

/// The address-bar text as a URL, or `None` when it is not a web address.
///
/// * trimmed;
/// * `https://` is put in front of text that does not start with a scheme --
///   browsers hide it, so `example.com/login` is what the field often holds.
///   Text has a scheme only when what precedes its FIRST `://` is a valid one
///   (`[A-Za-z][A-Za-z0-9+.-]*`): `accounts.example.com/signin?continue=https://mail.example.com`
///   has a `://` too, but it is in the query of a scheme-less address. Trying
///   `Url::parse` first would be wrong the other way, because `localhost:3000`
///   and `example.com:8443/x` parse, with `localhost` and `example.com` as the
///   scheme;
/// * only `http` and `https` are kept: `chrome://settings`, `about:blank`,
///   `file:///` and `edge://newtab` are not websites;
/// * text with whitespace in it is a search the user is typing, not an
///   address;
/// * the host must be `localhost`, an IP address, or a name with a dot in it
///   -- `intranet` and `printer` are single words the user typed, which a
///   browser would search for. A trailing dot is not a dot: `intranet.` is
///   still a dotless name, while `example.com.` and `localhost.` are fine;
/// * anything the `url` crate does not parse is `None`;
/// * userinfo is dropped: a user who typed `user:pass@host` has put a password
///   in the field, and a `Url` that kept it would print it under `Debug`.
///
/// **Never trusted for anything but choosing a highlighted row.**
pub fn parse(text: &str) -> Option<url::Url> {
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_ADDRESS_LEN || text.chars().any(char::is_whitespace) {
        return None;
    }
    let mut url = if has_scheme(text) {
        url::Url::parse(text).ok()?
    } else {
        url::Url::parse(&format!("https://{text}")).ok()?
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    let looks_like_a_site = match url.host()? {
        url::Host::Ipv4(_) | url::Host::Ipv6(_) => true,
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            name.eq_ignore_ascii_case("localhost") || name.contains('.')
        }
    };
    looks_like_a_site.then_some(url)
}

/// **The page a browser window is showing, and how much of its address is
/// known.**
///
/// The address bar does not always hold the whole address. Chrome's omnibox
/// shows `x.com` for `https://www.x.com/`, and Firefox trims exactly one
/// scheme: `https://` when `browser.urlbar.trimHttps` is on, otherwise
/// `http://` (`browser.urlbar.trimURLs`) -- and which one is not known from
/// the text, so the page is not `complete`. [`parse`] puts
/// `https://` in front of such text, so the `url` it gives is right about the
/// host -- which the field shows exactly, `www.` aside -- and a GUESS about the
/// scheme, the `www.` and, in Chrome, the path.
///
/// `app_candidates::ranked` needs to know which: its rule that a login saved
/// for this very site, whose own rule refused the page, is not offered by the
/// title either, holds only for a refusal the guess cannot have caused. Exact
/// `http://x.com/login` "refusing" a guessed `https://x.com/` says nothing
/// about the real page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageAddress {
    /// The page's address, as well as it is known.
    pub url: url::Url,
    /// **Whether `url` is the browser's whole address**: the field's text had
    /// a scheme of its own (Edge; Chrome with "Always show full URLs"; Firefox
    /// with trimming off), or Chrome's page `Document` agreed with the field
    /// and supplied the address ([`DocumentVerdict::Agrees`]). `false` when
    /// the scheme was put in front of elided text by [`parse`] -- Firefox's
    /// trimmed text, or a Chromium field whose `Document` was unusable.
    pub complete: bool,
}

/// Whether `text` starts with a URL scheme: what precedes its first `://` is
/// `[A-Za-z][A-Za-z0-9+.-]*`. Checked by hand, because this crate has no regex
/// need here and a dependency for one character class is not worth it.
pub fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

/// What the window's first `Document` says about an elided address field.
/// See [`document_verdict`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentVerdict {
    /// The same page, spelled in full: this is the page's address.
    Agrees(url::Url),
    /// Nothing the address field can be checked against -- no `Document`, an
    /// empty one, or one that is not a web page (`chrome://`, `devtools://`).
    /// The field's text stands.
    Unusable,
    /// **A web page on another host, or on the field's host behind another
    /// port.** The field is not showing the page: the user is typing another
    /// address into it. Nothing is the page's address.
    Disagrees,
}

/// **Whether the window's first `Document` confirms, cannot speak to, or
/// contradicts the address field's elided text.**
///
/// `omnibox` is the address field's text after [`parse`]; `document_text` is
/// the value of the window's first `Document`, when one was read (see `browser_url::read`
/// for why, and for the 2026-10-01 measurement this rests on). Only asked when
/// the field's text had no scheme -- see [`prefer_document`].
///
/// * [`DocumentVerdict::Unusable`] when there is no document text, or it does
///   not itself start with a scheme, or [`parse`] refuses it: `http` or
///   `https` only (`chrome://`, `devtools://` and `about:` are not pages),
///   within [`MAX_ADDRESS_LEN`], no whitespace. Such a `Document` says nothing
///   about which web page is in front of the user, so it neither confirms nor
///   contradicts the field.
/// * [`DocumentVerdict::Agrees`] when its host, lowercased and without a
///   trailing dot, **equals** the address field's, or equals `www.` followed
///   by it -- the one prefix Chrome elides -- and its port is the field's.
///   Equality, never "ends with" or "contains":
///   `evil-mail.google.com.attacker.net` is not `mail.google.com`. Userinfo is
///   dropped, as [`parse`] drops it.
/// * [`DocumentVerdict::Disagrees`] when it is a web page on any other host,
///   **or on the field's host behind another port**. Chrome shows a
///   non-default port in the elided text, so a page on `localhost:3000` under
///   a field reading `localhost:8080` is the user typing `localhost:8080` over
///   it -- typed text, exactly as another host is. (This was `Unusable` at
///   first, keeping the field's address on the strength of its host; but the
///   field's port, and so the server, was then the typed one.)
///
/// # Why a disagreeing page withdraws the address instead of being ignored
///
/// The `Document` is the page the browser is showing; the address field is
/// what it is showing ABOVE that page -- and while the user edits it, that is
/// whatever they have typed so far. Typing `bank.com` over
/// `https://news.example/` leaves an elided `bank.com` in the field and
/// `https://news.example/` in the `Document`: reading the field then would
/// rank the bank's login first on the news site. Ignoring the `Document` (the
/// first version of this function) did exactly that.
///
/// **The field is still the authority for the host.** A disagreeing
/// `Document` never supplies an address -- a page on another host could be a
/// side panel, docked devtools showing a page, or a document left over from
/// the previous page as easily as the real one -- it only takes the field's
/// away. The cost of a false alarm (a side panel on another `https` host) is
/// the picker ranking by the window title as it did before any address was
/// read, which is the safe direction to fail in.
pub fn document_verdict(omnibox: &url::Url, document_text: Option<&str>) -> DocumentVerdict {
    let Some(text) = document_text.map(str::trim) else {
        return DocumentVerdict::Unusable;
    };
    if !has_scheme(text) {
        return DocumentVerdict::Unusable;
    }
    let Some(document) = parse(text) else {
        return DocumentVerdict::Unusable;
    };
    let (Some(shown), Some(page)) = (comparable_host(omnibox), comparable_host(&document)) else {
        return DocumentVerdict::Unusable;
    };
    let same_host = page == shown || page.strip_prefix("www.") == Some(shown.as_str());
    if same_host && document.port() == omnibox.port() {
        DocumentVerdict::Agrees(document)
    } else {
        DocumentVerdict::Disagrees
    }
}

/// **The page's address: the address field's, the page `Document`'s when
/// that is the same page spelled in full, or `None` when the `Document` shows
/// the field is holding typed text.**
///
/// `omnibox` is the address field's text after [`parse`]; `omnibox_had_scheme`
/// is whether that text started with a scheme; `document_text` is the value of
/// the window's first `Document`, when one was read.
///
/// * The field's text had a scheme (Edge, or Chrome with "Always show full
///   URLs"): it is already the full address, the `Document` is not consulted
///   at all, and `omnibox` is the answer, `complete`.
/// * Otherwise the [`document_verdict`] decides: `Agrees` gives the
///   document's URL, `complete` -- restoring what the elision hid: the scheme
///   (`http` for a plain-HTTP site the field showed bare), the `www.`, and the
///   full path and query; `Unusable` keeps `omnibox`, NOT complete, because
///   its scheme is [`parse`]'s guess; `Disagrees` is `None`, and the picker
///   ranks by the title as it did before.
///
/// So the `Document` can restore what the field elided, or withdraw the
/// field's address, and nothing else: it never names a host the field did not.
/// The Firefox family reaches here with no document text, so its trimmed text
/// is `Unusable`'s case: the field's host, not complete.
pub fn prefer_document(
    omnibox: url::Url,
    omnibox_had_scheme: bool,
    document_text: Option<&str>,
) -> Option<PageAddress> {
    if omnibox_had_scheme {
        return Some(PageAddress { url: omnibox, complete: true });
    }
    match document_verdict(&omnibox, document_text) {
        DocumentVerdict::Agrees(document) => Some(PageAddress { url: document, complete: true }),
        DocumentVerdict::Unusable => Some(PageAddress { url: omnibox, complete: false }),
        DocumentVerdict::Disagrees => None,
    }
}

/// A URL's host as [`document_verdict`] compares it: lowercased, without a
/// trailing dot.
fn comparable_host(url: &url::Url) -> Option<String> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}
