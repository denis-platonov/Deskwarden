//! Website pictures for the list and the open item, fetched the way Windows
//! fetches them: through the server's own icon service, or from the site itself
//! when it is on a private network or Settings says to ask it first. A picture
//! somebody chose for the item comes before those.
//!
//! They are kept in memory only, and dropped when the vault locks: a folder of
//! them on disk would say which sites are in the vault.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};

use deskwarden_core::favicon::{self, IconFreshness, IconSource};
use deskwarden_core::vault_bridge::VaultItem;
use deskwarden_ui::item_icon::{IconChoice, ICON_FIELD_NAME};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

/// A picture to fetch: from the address somebody chose, else for the site.
struct Wanted {
    era: u64,
    key: String,
    chosen: Option<String>,
    site: Option<IconSource>,
}

struct Found {
    era: u64,
    key: String,
    size: [usize; 2],
    rgba: Vec<u8>,
}

/// What an item's icon field holds, read once and again when it changes.
struct Own {
    field: String,
    what: Choice,
}

#[derive(Clone)]
enum Choice {
    /// Nothing that is a picture: a colour, or what this version cannot read.
    None,
    Address(String),
    Picture(TextureHandle),
}

/// The pictures this window has: the chosen ones by item, the others by the
/// site or address they come from.
pub struct SiteIcons {
    wanted: bool,
    direct: bool,
    ask: Sender<Wanted>,
    found: Receiver<Found>,
    era: u64,
    asked: HashSet<String>,
    pictures: HashMap<String, TextureHandle>,
    own: HashMap<String, Own>,
    /// Asked for again: past what the icon service has kept.
    afresh: HashSet<String>,
}

impl SiteIcons {
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (ask, wanted) = channel();
        let (tell, found) = channel();
        std::thread::spawn(move || serve(&wanted, &tell, &wake));
        Self { wanted: true, direct: false, ask, found, era: 0, asked: HashSet::new(), pictures: HashMap::new(), own: HashMap::new(), afresh: HashSet::new() }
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
    pub fn of(&mut self, ctx: &Context, item: &VaultItem, server: &str) -> Option<TextureHandle> {
        let chosen = match self.choice(ctx, item) {
            Choice::Picture(picture) => return Some(picture),
            Choice::Address(url) => Some(url),
            Choice::None => None,
        };
        if !self.wanted {
            return None;
        }
        let site = favicon::icon_authority_for(item);
        let key = key(chosen.as_deref(), site.as_deref())?;
        if self.asked.insert(key.clone()) {
            let freshness = if self.afresh.remove(&key) { IconFreshness::Refresh } else { IconFreshness::Cached };
            let site = site.map(|site| favicon::icon_source_for(&site, Some(server), self.direct, freshness));
            if self.ask.send(Wanted { era: self.era, key: key.clone(), chosen, site }).is_err() {
                log::warn!("the icon worker has stopped");
            }
        }
        self.pictures.get(&key).cloned()
    }

    /// Lets go of the picture fetched for `item`, so that it is fetched again.
    pub fn refresh(&mut self, ctx: &Context, item: &VaultItem) {
        let chosen = match self.choice(ctx, item) {
            Choice::Address(url) => Some(url),
            _ => None,
        };
        if let Some(key) = key(chosen.as_deref(), favicon::icon_authority_for(item).as_deref()) {
            self.asked.remove(&key);
            self.pictures.remove(&key);
            self.afresh.insert(key);
        }
    }

    /// The picture chosen for `item`, if there is one.
    fn choice(&mut self, ctx: &Context, item: &VaultItem) -> Choice {
        let field = item.fields.iter().find(|f| f.name.as_deref() == Some(ICON_FIELD_NAME));
        let Some(field) = field.and_then(|f| f.value.as_ref()).map(|value| value.as_str()).filter(|v| !v.is_empty()) else {
            self.own.remove(&item.id);
            return Choice::None;
        };
        if let Some(own) = self.own.get(&item.id).filter(|own| own.field == field) {
            return own.what.clone();
        }
        let what = match IconChoice::from_field_value(field) {
            Ok(IconChoice::Url { url }) => Choice::Address(url),
            Ok(choice) => choice.pixels().map_or(Choice::None, |(width, height, rgba)| {
                let image = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                Choice::Picture(ctx.load_texture(format!("icon-of-{}", item.id), image, TextureOptions::LINEAR))
            }),
            Err(_) => Choice::None,
        };
        self.own.insert(item.id.clone(), Own { field: field.to_string(), what: what.clone() });
        what
    }

    /// Takes in what has arrived. Once a frame.
    pub fn collect(&mut self, ctx: &Context) {
        while let Ok(found) = self.found.try_recv() {
            if found.era == self.era {
                let image = ColorImage::from_rgba_unmultiplied(found.size, &found.rgba);
                let picture = ctx.load_texture(format!("icon-{}", found.key), image, TextureOptions::LINEAR);
                self.pictures.insert(found.key, picture);
            }
        }
    }

    pub fn forget(&mut self) {
        self.era += 1;
        self.asked.clear();
        self.pictures.clear();
        self.own.clear();
        self.afresh.clear();
    }
}

/// What a fetched picture is kept under.
fn key(chosen: Option<&str>, site: Option<&str>) -> Option<String> {
    chosen.map(|url| format!("chosen {url}")).or_else(|| site.map(str::to_string))
}

/// The chosen address's picture; the site's own where that gives none.
fn fetch(wanted: &Wanted) -> Option<(usize, usize, Vec<u8>)> {
    let chosen = wanted.chosen.as_deref().and_then(favicon::fetch_chosen_icon).and_then(|bytes| favicon::decode_rgba(&bytes));
    chosen.or_else(|| favicon::decode_rgba(&favicon::fetch_icon_for(wanted.site.as_ref()?)?))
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
        let Some((width, height, rgba)) = fetch(&next) else { continue };
        if tell.send(Found { era: next.era, key: next.key, size: [width, height], rgba }).is_err() {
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
        let ctx = Context::default();
        let mut icons = SiteIcons::start(|| {});
        icons.set(false, false);
        assert!(icons.of(&ctx, &item, "http://127.0.0.1:1").is_none() && icons.asked.is_empty());
        icons.set(true, false);
        icons.of(&ctx, &item, "http://127.0.0.1:1");
        assert_eq!(icons.asked.len(), 1, "control: with them on it is");
        icons.set(true, true);
        assert!(icons.asked.is_empty(), "a change starts over");
    }

    #[test]
    fn a_chosen_picture_comes_before_the_sites_and_goes_with_the_choice() {
        let item: VaultItem = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "A", "type": 1, "login": { "uris": [{ "uri": "http://127.0.0.1:1" }] }
        }))
        .expect("an item");
        let ctx = Context::default();
        let mut icons = SiteIcons::start(|| {});
        let blue = deskwarden_ui::item_icon::choice_from_rgba(16, 16, &[20, 60, 200, 255].repeat(256)).unwrap();
        let own = crate::icon_pick::written(&item, &blue.to_field_value());
        // Chosen for this item, so also with websites' pictures off.
        icons.set(false, false);
        let picture = icons.of(&ctx, &own, "").expect("the chosen picture");
        assert_eq!(icons.of(&ctx, &own, "").map(|again| again.id()), Some(picture.id()), "read again every frame");
        assert!(icons.of(&ctx, &crate::icon_pick::written(&own, ""), "").is_none() && icons.asked.is_empty());

        // An address is asked, and asked again when told to.
        icons.set(true, false);
        let address = deskwarden_ui::item_icon::choice_from_url("http://127.0.0.1:1/a.png").unwrap();
        let address = crate::icon_pick::written(&item, &address.to_field_value());
        assert!(icons.of(&ctx, &address, "").is_none());
        assert!(icons.asked.contains("chosen http://127.0.0.1:1/a.png"));
        icons.refresh(&ctx, &address);
        assert!(icons.asked.is_empty() && icons.afresh.len() == 1);
        icons.of(&ctx, &address, "");
        assert!(icons.asked.len() == 1 && icons.afresh.is_empty());
    }
}
