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
    /// and supplied the address (`browser_url::DocumentVerdict::Agrees`). `false` when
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
