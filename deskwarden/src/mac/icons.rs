//! Website pictures for the list and the open item, fetched the way Windows
//! fetches them by default: through the server's own icon service, or from the
//! site itself when it is on a private network.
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
}

struct Found {
    era: u64,
    site: String,
    size: [usize; 2],
    rgba: Vec<u8>,
}

/// The pictures this window has, by site.
pub struct SiteIcons {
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
        Self { ask, found, era: 0, asked: HashSet::new(), pictures: HashMap::new() }
    }

    /// The picture for `item` if it is here, asking for it if nobody has yet.
    pub fn of(&mut self, item: &VaultItem, server: &str) -> Option<TextureHandle> {
        let site = favicon::icon_authority_for(item)?;
        if self.asked.insert(site.clone()) {
            let wanted = Wanted { era: self.era, site: site.clone(), server: server.to_string() };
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
        let source = favicon::icon_source_for(&next.site, Some(&next.server), false, favicon::IconFreshness::Cached);
        let picture = favicon::fetch_icon_for(&source).and_then(|bytes| favicon::decode_rgba(&bytes));
        let Some((width, height, rgba)) = picture else { continue };
        if tell.send(Found { era: next.era, site: next.site, size: [width, height], rgba }).is_err() {
            return;
        }
        wake();
    }
}
