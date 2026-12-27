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
use deskwarden_core::key_sequence::{custom_pairs, field_palette, ResolveSource};
use deskwarden_core::vault_bridge::{
    extract_app_match, may_edit, password_history, with_app_match, with_favorite, without_app_match, Folder, NewItem, VaultItem,
};
use deskwarden_ui::app_names::AppNames;
use deskwarden_ui::breach::BreachCache;
use deskwarden_ui::i18n::{t, tf};
use deskwarden_ui::vault_window::detail::{self, DetailAction, PeopleSharing, RevealState, TotpState};
use deskwarden_ui::vault_window::detail_edit::{self, EditAction, EditDraft};
use deskwarden_ui::vault_window::sequence_builder::{self, BuilderAction, SequenceDraft};
use eframe::egui::{self, TextureHandle, Ui};
use zeroize::Zeroizing;

use crate::icon_pick::IconAsk;

/// Reading the item, or changing it.
pub enum PaneMode {
    Read,
    Edit(Box<EditDraft>),
    /// The sequence builder, over the form it was opened from, if it was one.
    Sequence(Box<SequenceDraft>, Option<Box<EditDraft>>),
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
    /// Type this sequence with made-up words, to see what it does.
    TryOut(String),
    /// Start a new item with what is in this one.
    Clone(Box<EditDraft>),
    /// List what is in this folder.
    Folder(String),
    /// The item's own picture.
    Icon(IconAsk),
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
    pub breaches: &'a mut BreachCache,
    pub icon: Option<&'a TextureHandle>,
    pub settings: &'a Settings,
    pub people: PeopleSharing<'a>,
    /// A sequence is being tried out, over all of this.
    pub trying: bool,
}

/// Draws `item` read or edited, and says what was asked.
pub fn draw(ui: &mut Ui, item: &VaultItem, mode: &mut PaneMode, reveal: &mut RevealState, apps: &mut dyn AppNames, parts: PaneParts<'_>) -> Option<PaneAsk> {
    let totp = totp_state(item);
    if matches!(totp, TotpState::Code { .. }) {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let folder = item.folder_id.as_ref().and_then(|id| parts.folders.iter().find(|f| f.id == *id)).map(|f| f.name.as_str());
    match mode {
        PaneMode::Read => {
            let action = draw_read(ui, item, folder, &totp, reveal, apps, parts);
            // The page draws none of these for an item that may only be read.
            let action = if may_edit(item) { action } else { detail::view_only(action) };
            match action {
                DetailAction::EditSequence => {
                    if let Some(builder) = open_builder(ui, item, folder, apps) {
                        *mode = PaneMode::Sequence(Box::new(builder), None);
                    }
                    None
                }
                action => read_action(action, item, &totp, mode),
            }
        }
        PaneMode::Edit(draft) => match draw_form(ui, item, draft, &totp, parts.folders, apps, parts.icon) {
            EditAction::Save => Some(PaneAsk::Save(draft.apply_to(item))),
            EditAction::Cancel => {
                *mode = PaneMode::Read;
                None
            }
            EditAction::CopyPasswordHistory(i) => history(item, i),
            EditAction::Delete => Some(PaneAsk::Delete),
            EditAction::AddTotp => Some(PaneAsk::AddTotp),
            EditAction::SelectIcon => Some(PaneAsk::Icon(IconAsk::Pick)),
            EditAction::RefreshIcon => Some(PaneAsk::Icon(IconAsk::Refresh)),
            EditAction::ClearIcon => Some(PaneAsk::Icon(IconAsk::Write(String::new()))),
            EditAction::SetIconColour(index) => {
                Some(PaneAsk::Icon(IconAsk::Write(detail_edit::swatch_choice(index).to_field_value())))
            }
            // The matched app is a Windows one, and its file is not here.
            EditAction::UseAppIcon => Some(PaneAsk::Note(t("vault.app_icon_unreadable").into())),
            EditAction::OpenSequenceBuilder => {
                if let Some(builder) = open_builder(ui, item, folder, apps) {
                    // What the form holds, which may have changed already.
                    let sequence = draft.app.as_ref().map_or("", |app| app.sequence.as_str());
                    *mode = PaneMode::Sequence(Box::new(builder.continuing(sequence)), Some(draft.clone()));
                }
                None
            }
            other => form_action(other, draft),
        },
        PaneMode::Sequence(builder, form) => {
            // Behind the builder is what it was opened from. Nothing there can
            // be pressed.
            let (trying, icon) = (parts.trying, parts.icon);
            match form {
                Some(form) => drop(draw_form(ui, item, form, &totp, parts.folders, apps, icon)),
                None => drop(draw_read(ui, item, folder, &totp, reveal, apps, parts)),
            }
            if trying {
                // The try-out has the keyboard.
                return None;
            }
            let login = item.login.as_ref();
            let source = ResolveSource {
                username: login.and_then(|l| l.username.as_deref()).unwrap_or(""),
                password: login.and_then(|l| l.password.as_ref()).map_or("", |p| p.as_str()),
                custom: custom_pairs(item),
                totp: &totp,
            };
            let action = sequence_builder::draw_sequence_builder(ui, builder, &field_palette(item), &source, icon, apps);
            match action {
                BuilderAction::None => None,
                BuilderAction::Rehearse => Some(PaneAsk::TryOut(builder.sequence.clone())),
                BuilderAction::Discard => {
                    *mode = form.take().map_or(PaneMode::Read, PaneMode::Edit);
                    None
                }
                // Opened from the form, the form still owns the write.
                BuilderAction::Save => match form.take() {
                    Some(mut form) => {
                        if let Some(app) = form.app.as_mut() {
                            app.sequence = builder.sequence.clone();
                        }
                        *mode = PaneMode::Edit(form);
                        None
                    }
                    None => Some(PaneAsk::Save(with_app_match(item, &builder.saved()))),
                },
            }
        }
    }
}

fn draw_read(
    ui: &mut Ui,
    item: &VaultItem,
    folder: Option<&str>,
    totp: &TotpState,
    reveal: &mut RevealState,
    apps: &mut dyn AppNames,
    parts: PaneParts<'_>,
) -> DetailAction {
    detail::draw_detail_read(
        ui,
        item,
        folder,
        parts.folders,
        0,
        totp,
        true,
        reveal,
        parts.icon,
        apps,
        None,
        parts.settings.check_breaches,
        parts.settings.reveal_totp_seed,
        parts.breaches,
        parts.people,
        parts.vault,
    )
}

fn draw_form(
    ui: &mut Ui,
    item: &VaultItem,
    draft: &mut EditDraft,
    totp: &TotpState,
    folders: &[Folder],
    apps: &mut dyn AppNames,
    icon: Option<&TextureHandle>,
) -> EditAction {
    detail_edit::draw_detail_edit(ui, draft, folders, false, apps, Some(item), 0, &Audience::Personal, totp, icon)
}

/// The sequence builder, over what `item` types in the app it is matched to.
fn open_builder(ui: &Ui, item: &VaultItem, folder: Option<&str>, apps: &mut dyn AppNames) -> Option<SequenceDraft> {
    let app = extract_app_match(item)?;
    let name = apps.label(ui.ctx(), detail::app_name_lookup_path(&app), &app.process).name.to_string();
    SequenceDraft::for_item(item, folder.unwrap_or_default(), &name)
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
        EditAction::Rehearse => {
            Some(PaneAsk::TryOut(draft.app.as_ref().map(|app| app.sequence.clone()).unwrap_or_default()))
        }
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

pub(crate) fn read_action(action: DetailAction, item: &VaultItem, totp: &TotpState, mode: &mut PaneMode) -> Option<PaneAsk> {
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
        // Where to click: the filling itself is the shortcut's.
        DetailAction::Fill => Some(PaneAsk::Note(detail::fill_toast(item))),
        DetailAction::ShowFolder(id) => Some(PaneAsk::Folder(id)),
        DetailAction::RemoveAppMatch => Some(PaneAsk::Save(without_app_match(item))),
        DetailAction::Clone => {
            let mut draft = edit_draft(item);
            draft.name = tf("vault.clone_name", &[("name", &item.name)]);
            Some(PaneAsk::Clone(Box::new(draft)))
        }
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

/// Opens a letter, as `record_ui::letter` writes it, in the user's mail app.
/// It holds a link, so it is not logged.
pub fn open_mail(letter: &str) {
    if !letter.starts_with("mailto:") {
        log::warn!("refused to open a letter that is not one");
        return;
    }
    open(letter);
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
        log::warn!("no app opened the address");
    }
}

#[cfg(target_os = "linux")]
use crate::linux::open;

/// Anywhere else this crate is only built to be tested.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn open(_: &str) {
    log::info!("opening an address is the Mac's");
}

/// The pane's egui id for `item`, so its scroll position is the item's own.
pub fn id_for(item: &VaultItem) -> egui::Id {
    egui::Id::new(("mac-pane", &item.id))
}
