//! The open item, drawn by the shared screens the Windows app draws it with:
//! `detail` to read it, `detail_edit` to change it. What they ask for is
//! answered here or handed to the window as a [`PaneAsk`].
//!
//! An item that asks for the master password again never reaches either
//! screen until it has been given: [`crate::vault_view`] shows its own card
//! in their place. The shared screens leave that check to the window around
//! them, and this is that window's answer.

use std::time::{SystemTime, UNIX_EPOCH};

use deskwarden_core::password_gen;
use deskwarden_core::rest::organizations::Audience;
use deskwarden_core::settings::Settings;
use deskwarden_core::totp;
use deskwarden_core::vault_bridge::{password_history, with_favorite, Folder, NewItem, VaultItem};
use deskwarden_ui::app_names::AppNames;
use deskwarden_ui::breach::BreachCache;
use deskwarden_ui::i18n::t;
use deskwarden_ui::vault_window::detail::{self, DetailAction, PeopleSharing, RevealState, TotpState};
use deskwarden_ui::vault_window::detail_edit::{self, EditAction, EditDraft};
use eframe::egui::{self, TextureHandle, Ui};
use zeroize::Zeroizing;

/// Reading the item, or changing it.
pub enum PaneMode {
    Read,
    Edit(Box<EditDraft>),
}

/// What the pane asks of the window.
pub enum PaneAsk {
    Close,
    /// The label, and the value to copy.
    Copy(String, Zeroizing<String>),
    /// Write this version of the item.
    Save(VaultItem),
    /// Make this item.
    Create(NewItem),
    /// File the item in this folder, or in none.
    Move(VaultItem, Option<String>),
    /// Ask whether to move the item to the Trash.
    Delete,
    /// Open the form that adds a one-time code to the item.
    AddTotp,
    /// Open the composer that sends the item as a link.
    Send,
    /// Something about who the item is shared with.
    Sharing(DetailAction),
    /// Open this web address in the browser.
    Open(String),
    /// Tell the user this, briefly.
    Note(String),
}

/// The edit form for `item`. The Mac always talks to the server directly, so
/// taking an item out of its folder works.
pub fn edit_draft(item: &VaultItem) -> EditDraft {
    EditDraft::from_item(item).unfiling(true)
}

/// What the Mac cannot do yet, said the same way for each of them.
fn not_yet() -> PaneAsk {
    PaneAsk::Note(t("mac.not_yet").into())
}

/// The item's one-time code now, to be typed.
pub fn code_now(item: &VaultItem) -> Option<Zeroizing<String>> {
    let auth = totp::read_seed(item.login.as_ref()?.totp.as_ref()?)?;
    totp::code_at(&auth, SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

/// The item's one-time code now, worked out here: the Mac reads every item
/// from its own copy of the vault, so there is nothing to wait for.
pub fn totp_state(item: &VaultItem) -> TotpState {
    let Some(seed) = item.login.as_ref().and_then(|l| l.totp.as_ref()).filter(|s| !s.trim().is_empty()) else {
        return TotpState::NoSecret;
    };
    let Some(auth) = totp::read_seed(seed) else {
        return TotpState::NoCodeReported;
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match totp::code_at(&auth, now) {
        Some(code) => TotpState::Code {
            code: code.to_string(),
            seconds_left: u8::try_from(totp::seconds_left(&auth, now)).unwrap_or(u8::MAX),
            period: auth.period,
        },
        None => TotpState::NoCodeReported,
    }
}

/// Everything the pane holds besides the item itself.
pub struct PaneParts<'a> {
    pub folders: &'a [Folder],
    pub vault: &'a [VaultItem],
    pub apps: &'a mut dyn AppNames,
    pub breaches: &'a mut BreachCache,
    pub icon: Option<&'a TextureHandle>,
    pub settings: &'a Settings,
    pub people: PeopleSharing<'a>,
}

/// Draws `item` read or edited, and says what was asked.
pub fn draw(ui: &mut Ui, item: &VaultItem, mode: &mut PaneMode, reveal: &mut RevealState, parts: PaneParts<'_>) -> Option<PaneAsk> {
    let totp = totp_state(item);
    if matches!(totp, TotpState::Code { .. }) {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let folder = item.folder_id.as_ref().and_then(|id| parts.folders.iter().find(|f| f.id == *id)).map(|f| f.name.as_str());
    match mode {
        PaneMode::Read => {
            let action = detail::draw_detail_read(
                ui,
                item,
                folder,
                parts.folders,
                0,
                &totp,
                true,
                reveal,
                parts.icon,
                parts.apps,
                None,
                parts.settings.check_breaches,
                parts.settings.reveal_totp_seed,
                parts.breaches,
                parts.people,
                parts.vault,
            );
            read_action(action, item, &totp, mode)
        }
        PaneMode::Edit(draft) => {
            let action = detail_edit::draw_detail_edit(
                ui,
                draft,
                parts.folders,
                false,
                parts.apps,
                Some(item),
                0,
                &Audience::Personal,
                &totp,
                parts.icon,
            );
            match action {
                EditAction::Save => Some(PaneAsk::Save(draft.apply_to(item))),
                EditAction::Cancel => {
                    *mode = PaneMode::Read;
                    None
                }
                EditAction::CopyPasswordHistory(i) => history(item, i),
                EditAction::Delete => Some(PaneAsk::Delete),
                EditAction::AddTotp => Some(PaneAsk::AddTotp),
                other => form_action(other, draft),
            }
        }
    }
}

/// Draws the form for an item that does not exist yet.
pub fn draw_new(ui: &mut Ui, draft: &mut EditDraft, folders: &[Folder], apps: &mut dyn AppNames) -> Option<PaneAsk> {
    let none = TotpState::NoSecret;
    match detail_edit::draw_detail_edit(ui, draft, folders, true, apps, None, 0, &Audience::Personal, &none, None) {
        EditAction::Save => draft.to_new_item().map(PaneAsk::Create),
        EditAction::Cancel => Some(PaneAsk::Close),
        other => form_action(other, draft),
    }
}

/// What the form asks for whether or not its item exists yet.
fn form_action(action: EditAction, draft: &mut EditDraft) -> Option<PaneAsk> {
    match action {
        EditAction::None => None,
        EditAction::GeneratePassword => match password_gen::generate(&draft.generator_request()) {
            Ok(generated) => {
                draft.set_generated_candidate(&generated);
                None
            }
            Err(e) => {
                log::warn!("could not generate a password: {e:?}");
                Some(PaneAsk::Note(t("mac.no_password_made").into()))
            }
        },
        EditAction::CopyUsername => copy(t("field.username"), &draft.username),
        EditAction::CopyPassword => copy(t("field.password"), &draft.password),
        _ => Some(not_yet()),
    }
}

fn copy(label: &str, value: &str) -> Option<PaneAsk> {
    (!value.is_empty()).then(|| PaneAsk::Copy(label.to_string(), Zeroizing::new(value.to_string())))
}

fn history(item: &VaultItem, index: usize) -> Option<PaneAsk> {
    let entry = password_history(item).into_iter().nth(index)?;
    Some(PaneAsk::Copy(t("field.password").to_string(), entry.password))
}

fn read_action(action: DetailAction, item: &VaultItem, totp: &TotpState, mode: &mut PaneMode) -> Option<PaneAsk> {
    let login = item.login.as_ref();
    let card = item.card.as_ref();
    let secret = |label: &str, value: Option<&Zeroizing<String>>| copy(label, value.map_or("", |v| v.as_str()));
    match action {
        DetailAction::None => None,
        DetailAction::Edit => {
            *mode = PaneMode::Edit(Box::new(edit_draft(item)));
            None
        }
        DetailAction::ClosePane => Some(PaneAsk::Close),
        DetailAction::CopyUsername => copy(t("field.username"), login.and_then(|l| l.username.as_deref()).unwrap_or("")),
        DetailAction::CopyPassword => secret(t("field.password"), login.and_then(|l| l.password.as_ref())),
        DetailAction::CopyTotp => match totp {
            TotpState::Code { code, .. } => copy(t("detail.copy_2fa"), code),
            _ => None,
        },
        DetailAction::CopyTotpSecret => {
            detail::totp_secret_clipboard_text(item).map(|key| PaneAsk::Copy(t("edit.sec_key").into(), Zeroizing::new(key.to_string())))
        }
        DetailAction::CopyCardNumber => secret(t("detail.card_number"), card.and_then(|c| c.number.as_ref())),
        DetailAction::CopyCardCode => secret(t("detail.card_code"), card.and_then(|c| c.code.as_ref())),
        DetailAction::CopySshPrivateKey => {
            secret(t("detail.private_key"), item.ssh_key.as_ref().and_then(|k| k.private_key.as_ref()))
        }
        DetailAction::CopyValue(value) => copy(t("edit.field_value_label"), &value),
        DetailAction::CopyField(index) => {
            let field = item.fields.get(index)?;
            secret(field.name.as_deref().unwrap_or(t("edit.field_value_label")), field.value.as_ref())
        }
        DetailAction::CopyPasswordHistory(index) => history(item, index),
        DetailAction::OpenWebsite(url) => Some(PaneAsk::Open(url)),
        DetailAction::ToggleFavorite(on) => Some(PaneAsk::Save(with_favorite(item, on))),
        DetailAction::MoveToFolder(id) => Some(PaneAsk::Move(item.clone(), Some(id))),
        DetailAction::Unfile => Some(PaneAsk::Move(item.clone(), None)),
        DetailAction::Delete => Some(PaneAsk::Delete),
        DetailAction::AddTotp => Some(PaneAsk::AddTotp),
        DetailAction::SendRecord => Some(PaneAsk::Send),
        DetailAction::ShareRecord
        | DetailAction::StopSharing(_)
        | DetailAction::CancelStopSharing
        | DetailAction::ConfirmStopSharing(_)
        | DetailAction::Reinvite(_)
        | DetailAction::ShowFingerprint(_)
        | DetailAction::HideFingerprint
        | DetailAction::ShareAnyway(_)
        | DetailAction::StopReceiving(_) => Some(PaneAsk::Sharing(action)),
        _ => Some(not_yet()),
    }
}

/// Opens `url` in the user's browser. Only `http` and `https` are opened.
pub fn open_in_browser(url: &str) {
    if !deskwarden_ui::vault_window::is_safe_web_url(url) {
        log::warn!("refused to open an address that is not a web address");
        return;
    }
    open(url);
}

#[cfg(target_os = "macos")]
fn open(url: &str) {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    let Some(address) = NSURL::URLWithString(&NSString::from_str(url)) else {
        log::warn!("the address could not be read");
        return;
    };
    if !NSWorkspace::sharedWorkspace().openURL(&address) {
        log::warn!("the browser did not open the address");
    }
}

/// Anywhere else this crate is only built to be tested.
#[cfg(not(target_os = "macos"))]
fn open(_: &str) {
    log::info!("opening a web address is the Mac's");
}

/// The pane's egui id for `item`, so its scroll position is the item's own.
pub fn id_for(item: &VaultItem) -> egui::Id {
    egui::Id::new(("mac-pane", &item.id))
}
