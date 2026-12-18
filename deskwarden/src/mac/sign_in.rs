//! Which server to sign in to, and what is remembered between launches: the
//! server's address, the email, this copy's device id and whether Touch ID opens
//! the account. No password, no token and no key is written here; what Touch ID
//! opens is in [`crate::touch`]'s own sealed file.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file in the app's folder that [`Remembered`] is kept in.
pub const FILE_NAME: &str = "mac-sign-in.json";

/// What the sign-in screen starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub email: String,
    /// Stable for this installation: the server lists a new device for every
    /// new value, and may email about each one.
    #[serde(default)]
    pub device: String,
    /// Touch ID was set up for exactly this server and email.
    #[serde(default)]
    pub touch: bool,
}

impl Remembered {
    /// Nothing typed yet, and a new device id.
    pub fn fresh() -> Self {
        Self { server: String::new(), email: String::new(), device: new_device_id(), touch: false }
    }

    /// What `path` holds, or a fresh start if it holds nothing readable.
    pub fn load(path: &Path) -> Self {
        let read = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok());
        match read {
            Some(kept) if is_a_device_id(&kept.device) => kept,
            Some(kept) => Self { device: new_device_id(), ..kept },
            None => Self::fresh(),
        }
    }

    /// Remembers who is signing in. What Touch ID opens is the account it was
    /// set up for, so for any other it is off until it is set up again.
    pub fn signing_in(&mut self, server: &str, email: &str) {
        self.touch &= self.server == server && self.email == email;
        self.server = server.to_string();
        self.email = email.to_string();
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)
    }
}

fn is_a_device_id(text: &str) -> bool {
    text.len() == 36 && text.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// A random (version 4) GUID.
fn new_device_id() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("the system's random source");
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Why an address cannot be signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressRefusal {
    Empty,
    NotAnAddress,
    NotHttps,
    /// bitwarden.com or bitwarden.eu. On Windows the official `bw` program
    /// serves those; the built-in client has not been proven against them.
    BitwardenCloud,
}

impl AddressRefusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Enter your server's address, like vault.example.com.",
            Self::NotAnAddress => "That doesn't look like a server address. Try one like vault.example.com.",
            Self::NotHttps => "The address has to start with https://, so your password is never sent unprotected.",
            Self::BitwardenCloud => {
                "bitwarden.com and bitwarden.eu accounts don't work on Mac yet. Servers you host yourself do."
            }
        }
    }
}

/// The typed address as the server client wants it: `https://` added when no
/// scheme was typed, no slash at the end. Plain `http://` is only for a
/// server on this same machine.
pub fn server_address(typed: &str) -> Result<String, AddressRefusal> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(AddressRefusal::Empty);
    }
    let lower = typed.to_ascii_lowercase();
    let (scheme, rest) = if lower.starts_with("https://") {
        ("https", &typed[8..])
    } else if lower.starts_with("http://") {
        ("http", &typed[7..])
    } else if typed.contains("://") {
        return Err(AddressRefusal::NotAnAddress);
    } else {
        ("https", typed)
    };
    let rest = rest.trim_end_matches('/');
    if rest.contains(|c: char| c.is_whitespace() || matches!(c, '@' | '?' | '#' | '\\')) {
        return Err(AddressRefusal::NotAnAddress);
    }
    let authority = rest.split('/').next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    // `example.com.` and `EXAMPLE.com` are the same host as `example.com`.
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err(AddressRefusal::NotAnAddress);
    }
    let here = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1");
    if scheme == "http" && !here {
        return Err(AddressRefusal::NotHttps);
    }
    if deskwarden_core::favicon::bitwarden_cloud(&host).is_some() {
        return Err(AddressRefusal::BitwardenCloud);
    }
    Ok(format!("{scheme}://{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_completed_and_tidied() {
        for (typed, wanted) in [
            ("vault.example.com", "https://vault.example.com"),
            (" https://vault.example.com/ ", "https://vault.example.com"),
            ("HTTPS://vault.example.com:8443/bw/", "https://vault.example.com:8443/bw"),
            ("http://localhost:8080", "http://localhost:8080"),
            ("http://[::1]:8080", "http://[::1]:8080"),
        ] {
            assert_eq!(server_address(typed).as_deref(), Ok(wanted), "{typed}");
        }
    }

    #[test]
    fn an_address_that_would_expose_or_misdirect_the_password_is_refused() {
        use AddressRefusal::{BitwardenCloud, Empty, NotAnAddress, NotHttps};
        for (typed, why) in [
            ("  ", Empty),
            ("http://vault.example.com", NotHttps),
            ("http://localhost.evil.example", NotHttps),
            ("ftp://vault.example.com", NotAnAddress),
            ("https://", NotAnAddress),
            ("vault.example.com@evil.example", NotAnAddress),
            ("my server", NotAnAddress),
            ("bitwarden.com", BitwardenCloud),
            ("https://vault.bitwarden.com", BitwardenCloud),
            ("vault.bitwarden.com.", BitwardenCloud),
            ("VAULT.Bitwarden.COM:443/", BitwardenCloud),
            ("vault.bitwarden.eu", BitwardenCloud),
        ] {
            assert_eq!(server_address(typed), Err(why), "{typed}");
        }
        // Not Bitwarden's, only named like it.
        assert!(server_address("vault.bitwarden.community").is_ok());
    }

    #[test]
    fn touch_id_stays_only_with_the_account_it_was_set_up_for() {
        for (server, email, stays) in
            [("https://a", "a@b.c", true), ("https://b", "a@b.c", false), ("https://a", "x@b.c", false)]
        {
            let mut r = Remembered {
                server: "https://a".into(),
                email: "a@b.c".into(),
                touch: true,
                ..Remembered::fresh()
            };
            r.signing_in(server, email);
            assert_eq!((r.touch, r.server.as_str(), r.email.as_str()), (stays, server, email));
        }
    }

    #[test]
    fn what_is_remembered_comes_back_and_the_device_id_does_not_change() {
        let dir = deskwarden_core::test_scratch::ScratchDir::new("mac-sign-in");
        let path = dir.path().join("sub").join(FILE_NAME);
        let first = Remembered::load(&path);
        assert!(is_a_device_id(&first.device), "{}", first.device);
        let kept = Remembered { server: "https://v.example".into(), email: "a@b.c".into(), ..first };
        kept.save(&path).unwrap();
        assert_eq!(Remembered::load(&path), kept);
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(Remembered::load(&path).server, "");
        assert_ne!(new_device_id(), new_device_id());
    }
}
