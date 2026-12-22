//! Choosing an item's own picture, from the edit form's avatar menu.
//!
//! The dialog and the rules for what may be stored are Windows'
//! (`icon_modal`, `item_icon`). The choice is written to the item at once, in
//! the field Windows writes it to, and an edit form underneath stays open.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

use deskwarden_core::vault_bridge::{with_custom_field, VaultItem};
use deskwarden_ui::item_icon::{self, IconChoice, ICON_FIELD_NAME};
use deskwarden_ui::vault_window::icon_modal::{self, IconPickAction, IconPickState};
use eframe::egui::{Context, TextureHandle};

use crate::dialogs::{Dialogs, Pick};

/// What the avatar menu asks for.
pub enum IconAsk {
    /// A file or an address, through the dialog.
    Pick,
    /// This, in the item's icon field. Empty takes the choice away.
    Write(String),
    /// Get the picture again.
    Refresh,
}

/// `item` with `value` as its icon choice.
pub fn written(item: &VaultItem, value: &str) -> VaultItem {
    with_custom_field(item, ICON_FIELD_NAME, value)
}

/// What the dialog wants done.
pub enum IconStep {
    Close,
    File,
    Store(IconChoice),
}

pub struct IconPick {
    pub form: IconPickState,
    file: Option<Receiver<Option<PathBuf>>>,
}

impl IconPick {
    pub fn over(item: &VaultItem, picture: Option<&TextureHandle>) -> Self {
        Self { form: IconPickState::new(item, picture, item_icon::chosen_icon(item).as_ref()), file: None }
    }

    /// Opens macOS's file dialog, unless it is open already.
    pub fn ask_for_file(&mut self, dialogs: &Dialogs) {
        if self.file.is_none() {
            let (tell, told) = channel();
            dialogs.ask(Pick::Open, tell);
            self.file = Some(told);
        }
    }

    /// The server did not take it: the dialog stays, and says so.
    pub fn not_stored(&mut self) {
        self.form.error = Some(icon_modal::write_failed_sentence());
    }

    pub fn draw(&mut self, ctx: &Context) -> Option<IconStep> {
        let answered = self.file.as_ref().and_then(|file| file.try_recv().ok());
        let picked = match icon_modal::draw_icon_modal(ctx, &mut self.form) {
            IconPickAction::Cancel => return Some(IconStep::Close),
            IconPickAction::ChooseFile => return Some(IconStep::File),
            IconPickAction::UseUrl(url) => Some(item_icon::choice_from_url(&url)),
            IconPickAction::None => {
                if answered.is_some() {
                    self.file = None;
                }
                answered.flatten().map(|path| item_icon::read_icon_file(&path))
            }
        }?;
        match picked {
            Ok(choice) => Some(IconStep::Store(choice)),
            Err(why) => {
                self.form.error = Some(icon_modal::refusal_sentence(why));
                None
            }
        }
    }
}
