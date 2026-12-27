//! The vault window's screens: the list and the rail, an item read and
//! edited, Sends and sharing, password health. What they ask of the system is
//! handed in by the app that shows them; the window around them is the app's.

use std::time::Duration;

use crate::vault_bridge::{ItemKind, VaultItem};
use eframe::egui;

pub mod delete_modal;
pub mod detail;
pub mod detail_edit;
pub mod folder_modal;
pub use deskwarden_core::import_formats;
pub mod import_ui;
pub mod icon_modal;
pub mod item_list;
pub mod new_item_modal;
pub mod password_health;
pub mod record_ui;
pub mod rehearsal;
pub mod relative_time;
pub mod send_ui;
pub mod sequence_builder;
pub mod share_ui;
pub mod sidebar;
pub mod sign_in_steps;
pub mod top_bar;
pub mod trash_modal;

pub const SIDEBAR_WIDTH: f32 = 252.0;

pub const LIST_WIDTH: f32 = 380.0;

/// The tighter cadence the loading body asks for on top of [`FRAME_INTERVAL`],
/// so the spinner animates smoothly and a landed load is painted promptly.
/// Roughly one 60Hz refresh.
pub const LOADING_FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// What a modal shows about the item it is asking about: **the very row the
/// results list draws for it** -- the item's own tile, its name, and its
/// username under the name.
///
/// # Why a copy, and never a borrow
///
/// [`delete_modal::DeleteConfirmState`] and
/// [`icon_modal::IconPickState`] each carry one of these, and both hold it by
/// value for the reason their ids are ids and not items: a modal is open
/// across frames, a sync can replace the snapshot under it, and a card
/// holding `&VaultItem` would be holding a row that no longer exists. Every
/// field here is owned -- including the [`egui::TextureHandle`], which is a
/// reference-counted handle to the icon cache's texture and costs a pointer
/// to keep alive, not a copy of the picture.
///
/// # Why it lives here and not in `theme`
///
/// The branch it carries is a decision about vault items: the favicon when
/// the icon cache has one, the item's KIND mark when it does not, and the
/// name's monogram when the kind has no mark of its own. `theme` knows
/// nothing about [`crate::vault_bridge::ItemKind`] and is under `item_list`
/// in the dependency order, so it draws the LINE -- the tile's size, the two
/// type sizes, the gap -- and takes what goes in the tile as a closure. This
/// is the one place that closure is written, which is the same rule
/// `theme::modal_card` exists to enforce one level up: a layout written out
/// again at every call site is a design that drifts one modal at a time.
///
/// `kind_mark::avatar` is in turn the one place the kind-versus-monogram half
/// of the branch is made, so this reproduces neither of the two decisions
/// `item_list::item_row` makes -- it calls both of them.
pub struct ModalSubject {
    name: String,
    /// The login's username, or `""` for an item that has no login block at
    /// all. Empty rather than `Option`, because that is the shape
    /// `item_row` reads it in and `crate::kit::pills::modal_subject` answers to.
    username: String,
    kind: ItemKind,
    icon: Option<egui::TextureHandle>,
}

impl ModalSubject {
    /// Copies out of `item` everything the card will draw, at the moment the
    /// modal opens.
    ///
    /// `icon` is the caller's `icons.textures.get(item.id.as_str())` -- the
    /// same lookup the row and the detail header make, passed in rather than
    /// made here for the reason the modals do not read the vault: this runs
    /// where the cache is in hand, and the card that draws it runs where
    /// nothing is.
    pub fn of(item: &VaultItem, icon: Option<&egui::TextureHandle>) -> Self {
        Self {
            name: item.name.clone(),
            username: item
                .login
                .as_ref()
                .and_then(|l| l.username.as_deref())
                .unwrap_or_default()
                .to_string(),
            kind: ItemKind::of(item),
            icon: icon.cloned(),
        }
    }

    /// The item's name, for the one caller that needs the words rather than
    /// the line -- a refusal sentence naming what could not be deleted.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Draws the line.
    ///
    /// Never emphasized: `item_row`'s `selected` argument is what turns a
    /// tile's edge blue, and on a card there is nothing to be selected
    /// against -- the modal is about exactly one item, so a treatment that
    /// distinguishes it from its neighbours has no neighbours to do it among.
    pub fn draw(&self, ui: &mut egui::Ui) {
        crate::kit::pills::modal_subject(ui, &self.name, &self.username, |ui, size| match &self.icon {
            // `avatar_artwork_tile` then `avatar_image`, which is
            // `item_row`'s pair and not a second way of saying it: the tile
            // is drawn unfilled and the artwork fills it, clipped to the
            // tile's own radius, with the border re-drawn on top.
            Some(texture) => {
                let tile = crate::kit::pills::artwork_tile(ui, size, false);
                crate::kit::pills::artwork_image(ui, tile, texture, false);
            }
            None => crate::kind_mark::avatar(ui, self.kind, &self.name, size, false),
        });
    }
}

/// True when `url` is safe to hand off to the shell to open: an `http://`
/// or `https://` URL (case-insensitive scheme), nothing else. This is
/// defense in depth alongside `webbrowser_open`'s use of `ShellExecuteW`
/// (which, unlike the `cmd.exe /C start` invocation it replaced, isn't
/// vulnerable to shell-metacharacter injection in the first place) -- the
/// URL here is vault data, reachable from shared/imported collections and
/// not just what the user typed themselves, so a `javascript:`/`file:`/
/// no-scheme value is rejected outright rather than trusted to be a normal
/// web link.
pub fn is_safe_web_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

