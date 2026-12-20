//! Website pictures for the list and the open item, fetched the way Windows
//! fetches them: through the server's own icon service, or from the site itself
//! when it is on a private network or Settings says to ask it first.
//!
//! They are kept in memory only, and dropped when the vault locks: a folder of
//! them on disk would say which sites are in the vault.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};

use deskwarden_core::favicon;
use deskwarden_core::vault_bridge::VaultItem;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

/// A site, and the server whose icon service to ask about it.
struct Wanted {
    era: u64,
    site: String,
    server: String,
    /// Ask the site itself before the icon service.
    direct: bool,
}

struct Found {
    era: u64,
    site: String,
    size: [usize; 2],
    rgba: Vec<u8>,
}

/// The pictures this window has, by site.
pub struct SiteIcons {
    wanted: bool,
    direct: bool,
    ask: Sender<Wanted>,
    found: Receiver<Found>,
    era: u64,
    asked: HashSet<String>,
    pictures: HashMap<String, TextureHandle>,
}

impl SiteIcons {
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (ask, wanted) = channel();
        let (tell, found) = channel();
        std::thread::spawn(move || serve(&wanted, &tell, &wake));
        Self { wanted: true, direct: false, ask, found, era: 0, asked: HashSet::new(), pictures: HashMap::new() }
    }

    /// What Settings says: whether to have pictures at all, and whether to ask
    /// each site before the icon service. A change starts them over.
    pub fn set(&mut self, wanted: bool, direct: bool) {
        if (self.wanted, self.direct) != (wanted, direct) {
            (self.wanted, self.direct) = (wanted, direct);
            self.forget();
        }
    }

    /// The picture for `item` if it is here, asking for it if nobody has yet.
    pub fn of(&mut self, item: &VaultItem, server: &str) -> Option<TextureHandle> {
        if !self.wanted {
            return None;
        }
        let site = favicon::icon_authority_for(item)?;
        if self.asked.insert(site.clone()) {
            let wanted = Wanted { era: self.era, site: site.clone(), server: server.to_string(), direct: self.direct };
            if self.ask.send(wanted).is_err() {
                log::warn!("the icon worker has stopped");
            }
        }
        self.pictures.get(&site).cloned()
    }

    /// Takes in what has arrived. Once a frame.
    pub fn collect(&mut self, ctx: &Context) {
        while let Ok(found) = self.found.try_recv() {
            if found.era == self.era {
                let image = ColorImage::from_rgba_unmultiplied(found.size, &found.rgba);
                let picture = ctx.load_texture(format!("icon-{}", found.site), image, TextureOptions::LINEAR);
                self.pictures.insert(found.site, picture);
            }
        }
    }

    pub fn forget(&mut self) {
        self.era += 1;
        self.asked.clear();
        self.pictures.clear();
    }
}

fn serve(wanted: &Receiver<Wanted>, tell: &Sender<Found>, wake: &dyn Fn()) {
    let mut waiting: Vec<Wanted> = Vec::new();
    loop {
        if waiting.is_empty() {
            let Ok(first) = wanted.recv() else { return };
            waiting.push(first);
        }
        waiting.extend(wanted.try_iter());
        // The newest first: it is what is on screen now. Nothing asked before
        // a lock is fetched after it.
        let Some(next) = waiting.pop() else { continue };
        waiting.retain(|w| w.era == next.era);
        let source = favicon::icon_source_for(&next.site, Some(&next.server), next.direct, favicon::IconFreshness::Cached);
        let picture = favicon::fetch_icon_for(&source).and_then(|bytes| favicon::decode_rgba(&bytes));
        let Some((width, height, rgba)) = picture else { continue };
        if tell.send(Found { era: next.era, site: next.site, size: [width, height], rgba }).is_err() {
            return;
        }
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_pictures_off_no_site_is_asked_about() {
        // Nothing listens on port 1, so nothing leaves this machine either way.
        let item: VaultItem = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "A", "type": 1, "login": { "uris": [{ "uri": "http://127.0.0.1:1" }] }
        }))
        .expect("an item");
        let mut icons = SiteIcons::start(|| {});
        icons.set(false, false);
        assert!(icons.of(&item, "http://127.0.0.1:1").is_none() && icons.asked.is_empty());
        icons.set(true, false);
        icons.of(&item, "http://127.0.0.1:1");
        assert_eq!(icons.asked.len(), 1, "control: with them on it is");
        icons.set(true, true);
        assert!(icons.asked.is_empty(), "a change starts over");
    }
}
