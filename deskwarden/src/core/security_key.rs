//! A security key (FIDO2) as the second step of signing in.
//!
//! A website may only ask a key about its own address, so an app has two ways
//! to it. Windows asks the key itself, for any address: [`Assertion`] is what
//! goes to it and to the server. Everywhere else the server's own page asks,
//! the one Bitwarden's phone apps open ([`page`]), and comes back to the app
//! at [`CALLBACK`] ([`answer`]).
//!
//! Nothing here is a secret worth keeping: the challenge is good once, and
//! what the key signs is of no use without the password hash, which stays in
//! [`crate::rest::api::Challenge`].

use serde_json::{json, Value};

use crate::passkey::{from_url, to_url};
use crate::record::seal::base64_into;

/// The only address the page comes back to, whatever the app is called.
pub const SCHEME: &str = "bitwarden";
pub const CALLBACK: &str = "bitwarden://webauthn-callback";

/// What the page says, in the app's language.
pub struct Words<'a> {
    pub heading: &'a str,
    pub button: &'a str,
    pub back: &'a str,
}

/// The page of `server` that asks the key. `options` is what the server sent
/// for this sign-in.
#[must_use]
pub fn page(server: &str, options: &str, words: &Words<'_>) -> String {
    let told = json!({
        "callbackUri": CALLBACK,
        "data": options,
        "headerText": words.heading,
        "btnText": words.button,
        "btnReturnText": words.back,
        "mobile": true,
    });
    let mut data = String::new();
    base64_into(&mut data, told.to_string().as_bytes());
    format!(
        "{}/webauthn-mobile-connector.html?data={}&parent={}&client=mobile&v=2&deeplinkScheme={SCHEME}",
        server.trim_end_matches('/'),
        encoded(&data),
        encoded(CALLBACK),
    )
}

/// What the page came back with: the key's answer, for the server. `None`
/// when it was cancelled, or is not an answer.
#[must_use]
pub fn answer(callback: &str) -> Option<String> {
    let rest = callback.strip_prefix(CALLBACK)?.trim_start_matches('/').strip_prefix('?')?;
    let data = rest.split('#').next()?.split('&').find_map(|part| part.strip_prefix("data="))?;
    let told = decoded(data)?;
    let read: Value = serde_json::from_str(&told).ok()?;
    read.get("response")?.get("signature")?.as_str()?;
    Some(told)
}

/// Asking the key without a page.
pub struct Assertion {
    pub rp_id: String,
    pub client_data: Vec<u8>,
    /// The keys the account has.
    pub allowed: Vec<Vec<u8>>,
    pub verification: Verification,
    pub timeout_ms: u32,
}

/// Whether the key's PIN or finger is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    Required,
    Preferred,
    Discouraged,
}

impl Assertion {
    /// `None` where `options` cannot be read, or name an address that is not
    /// `server`'s: a server may not ask a key about somebody else's.
    #[must_use]
    pub fn new(server: &str, options: &str) -> Option<Self> {
        let told: Value = serde_json::from_str(options).ok()?;
        let url = url::Url::parse(server).ok()?;
        let host = url.host_str()?;
        let rp_id = told.get("rpId").and_then(Value::as_str).unwrap_or(host).to_string();
        if rp_id.is_empty() || !(host == rp_id || rp_id.contains('.') && host.ends_with(&format!(".{rp_id}"))) {
            return None;
        }
        let challenge = to_url(&from_url(told.get("challenge")?.as_str()?.trim_end_matches('='))?);
        let client_data = json!({
            "type": "webauthn.get",
            "challenge": challenge.as_str(),
            "origin": url.origin().ascii_serialization(),
            "crossOrigin": false,
        });
        let allowed = told.get("allowCredentials").and_then(Value::as_array).into_iter().flatten();
        Some(Self {
            rp_id,
            client_data: client_data.to_string().into_bytes(),
            allowed: allowed.filter_map(|one| from_url(one.get("id")?.as_str()?.trim_end_matches('='))).collect(),
            verification: match told.get("userVerification").and_then(Value::as_str) {
                Some("required") => Verification::Required,
                Some("discouraged") => Verification::Discouraged,
                _ => Verification::Preferred,
            },
            timeout_ms: told.get("timeout").and_then(Value::as_u64).map_or(60_000, |ms| ms.clamp(15_000, 300_000) as u32),
        })
    }

    /// The key's answer, as the page would have put it.
    #[must_use]
    pub fn answered(&self, credential: &[u8], authenticator_data: &[u8], signature: &[u8]) -> String {
        json!({
            "id": to_url(credential).as_str(),
            "rawId": to_url(credential).as_str(),
            "type": "public-key",
            "extensions": {},
            "response": {
                "authenticatorData": to_url(authenticator_data).as_str(),
                "clientDataJson": to_url(&self.client_data).as_str(),
                "signature": to_url(signature).as_str(),
            },
        })
        .to_string()
    }
}

/// For a value in a query.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3 / 2);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: &str = r#"{"challenge":"AQID-v8","rpId":"vault.example.com","timeout":60000,"userVerification":"discouraged","allowCredentials":[{"id":"BAUGBwg","type":"public-key"}]}"#;

    #[test]
    fn the_page_is_the_servers_and_carries_the_challenge_whole() {
        let words = Words { heading: "Zwei Schritte für dich", button: "Schlüssel", back: "Zurück" };
        let url = page("https://vault.example.com/", OPTIONS, &words);
        assert!(url.starts_with("https://vault.example.com/webauthn-mobile-connector.html?data="), "{url}");
        let read = url::Url::parse(&url).unwrap();
        let of = |name: &str| read.query_pairs().find(|(k, _)| k == name).unwrap().1.into_owned();
        assert_eq!((of("parent").as_str(), of("v").as_str(), of("deeplinkScheme").as_str()), (CALLBACK, "2", "bitwarden"));
        let told = crate::record::seal::base64_from(&of("data")).unwrap();
        let told: Value = serde_json::from_slice(&told).unwrap();
        assert_eq!(told["data"], OPTIONS);
        assert_eq!(told["headerText"], "Zwei Schritte für dich");
    }

    #[test]
    fn only_a_keys_answer_is_taken_from_the_way_back() {
        let told = r#"{"id":"a+b","response":{"signature":"c d"}}"#;
        assert_eq!(answer(&format!("{CALLBACK}?data={}", encoded(told))).as_deref(), Some(told));
        assert_eq!(answer(&format!("{CALLBACK}/?data={}#x", encoded(told))).as_deref(), Some(told));
        for not in [
            format!("{CALLBACK}?error=Cancelled"),
            format!("{CALLBACK}?data=%7B%7D"),
            format!("{CALLBACK}?data=%7"),
            format!("{CALLBACK}-else?data={}", encoded(told)),
            format!("https://webauthn-callback?data={}", encoded(told)),
        ] {
            assert_eq!(answer(&not), None, "{not}");
        }
    }

    #[test]
    fn a_key_is_asked_only_about_the_servers_own_address() {
        let one = Assertion::new("https://vault.example.com", OPTIONS).unwrap();
        assert_eq!((one.rp_id.as_str(), one.verification), ("vault.example.com", Verification::Discouraged));
        assert_eq!(one.allowed, vec![vec![4, 5, 6, 7, 8]]);
        let data: Value = serde_json::from_slice(&one.client_data).unwrap();
        assert_eq!((data["type"].as_str(), data["challenge"].as_str()), (Some("webauthn.get"), Some("AQID-v8")));
        assert_eq!(data["origin"], "https://vault.example.com");

        let wide = OPTIONS.replace("vault.example.com", "example.com");
        assert!(Assertion::new("https://vault.example.com:8443", &wide).is_some());
        for server in ["https://example.org", "https://badexample.com", "https://com", "not one"] {
            assert!(Assertion::new(server, &wide).is_none(), "{server}");
        }
        assert!(Assertion::new("https://vault.example.com", &OPTIONS.replace("vault.example.com", "com")).is_none());
    }

    #[test]
    fn the_answer_reads_like_the_pages() {
        let one = Assertion::new("https://vault.example.com", OPTIONS).unwrap();
        let told = one.answered(&[4, 5, 6, 7, 8], &[1, 2], &[250, 255]);
        assert_eq!(answer(&format!("{CALLBACK}?data={}", encoded(&told))).as_deref(), Some(told.as_str()));
        let read: Value = serde_json::from_str(&told).unwrap();
        assert_eq!((read["rawId"].as_str(), read["response"]["signature"].as_str()), (Some("BAUGBwg"), Some("-v8")));
        assert_eq!(from_url(read["response"]["clientDataJson"].as_str().unwrap()).unwrap(), one.client_data);
    }
}
