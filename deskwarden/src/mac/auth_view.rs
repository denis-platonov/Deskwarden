//! The three screens before the vault, on the design's split: signing in, the
//! vault locked, and the code of a second factor. They draw and say what was
//! asked; [`crate::window`] does it.

use crate::words::{t, tf};
use deskwarden_core::rest::api::{preferred_second_factor, SecondFactor};
use deskwarden_ui::kit::auth::{self, AccountChip, FIELD_LABEL_GAP, FORM_GAP};
use deskwarden_ui::kit::icon::glyph;
use deskwarden_ui::kit::{controls, input, tips, tokens};
use deskwarden_ui::theme;
use eframe::egui::{self, Align, Id, Key, Layout, Ui};
use zeroize::Zeroize;

use crate::look;
use crate::sign_in::{AddressRefusal, Remembered};

/// The envelope on the email code's tile.
const ENVELOPE: &str =
    "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM22 7l-10 6L2 7";

/// The lock screen stacks its parts this far apart, and so does the code step.
const STAGE_GAP: f32 = 20.0;

/// Where on the form a problem belongs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spot {
    Email,
    Password,
    Server,
    Anywhere,
}

/// Which of the design's three servers is picked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ServerPick {
    Us,
    Eu,
    Own,
}

const PICKS: [ServerPick; 3] = [ServerPick::Us, ServerPick::Eu, ServerPick::Own];

/// What the form can say about Touch ID.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchOffer {
    /// No finger can be asked for on this Mac now.
    No,
    SetUp,
    Unlock,
}

/// What the form asks of the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SignInAsk {
    Submit,
    /// Submit, and leave a login for Touch ID.
    SubmitAndSetUpTouch,
    Touch,
    TouchOff,
    /// The form for the account's API key.
    ApiKey,
}

pub struct SignInForm {
    pub server: String,
    pub email: String,
    pub password: String,
    pub busy: bool,
    pub trouble: Option<(Spot, String)>,
    /// The account is known and only its password is asked for.
    pub locked: bool,
    /// Why it is locked, when there is something to say.
    pub why: Option<String>,
    pub touch: TouchOffer,
    pick: ServerPick,
    reveal: bool,
    focused: bool,
}

impl Drop for SignInForm {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl SignInForm {
    /// The lock screen for a known account, the whole form otherwise.
    pub fn starting_with(remembered: &Remembered, touch: TouchOffer, why: Option<String>) -> Self {
        Self {
            server: remembered.server.clone(),
            email: remembered.email.clone(),
            password: String::new(),
            busy: false,
            trouble: None,
            locked: !remembered.server.is_empty() && !remembered.email.is_empty(),
            why,
            touch,
            pick: ServerPick::Own,
            reveal: false,
            focused: false,
        }
    }

    /// The address to sign in to: what was typed, or the picked cloud's.
    pub fn address(&self) -> &str {
        match self.pick {
            ServerPick::Us => "https://vault.bitwarden.com",
            ServerPick::Eu => "https://vault.bitwarden.eu",
            ServerPick::Own => &self.server,
        }
    }

    pub fn fail(&mut self, spot: Spot, why: impl Into<String>) {
        self.busy = false;
        self.trouble = Some((spot, why.into()));
        self.focused = false;
    }

    /// Ready to be typed in again, with nothing to say.
    pub fn rest(&mut self) {
        (self.busy, self.focused) = (false, false);
    }

    fn trouble_at(&self, spot: Spot) -> Option<String> {
        self.trouble.as_ref().filter(|(at, _)| *at == spot).map(|(_, why)| why.clone())
    }
}

/// Draws the form or the lock screen, and says what was asked.
pub fn sign_in(ui: &mut Ui, form: &mut SignInForm) -> Option<SignInAsk> {
    let full = ui.max_rect();
    look::title_bar(ui, full);
    let mut go = None;
    auth::split_plain(ui, full, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        go = if form.locked { lock_stage(ui, form) } else { whole_form(ui, form) };
    });
    go.filter(|_| !form.busy)
}

fn whole_form(ui: &mut Ui, form: &mut SignInForm) -> Option<SignInAsk> {
    let width = ui.available_width();
    auth::title(ui, t("login.sign_in_title"));
    ui.add_space(6.0);
    auth::subtitle(ui, t("login.sign_in_subtitle"));
    ui.add_space(FORM_GAP);

    let (email_id, server_id) = (Id::new("mac-email"), Id::new("mac-server"));
    auth::label_dim(ui, t("login.email_label"), form.busy);
    ui.add_space(FIELD_LABEL_GAP);
    let wrong = form.trouble_at(Spot::Email);
    if form.busy {
        input::text_disabled(ui, &form.email, width, input::SIGN_IN);
    } else {
        auth::field_text(ui, email_id, &mut form.email, "you@company.com", width, wrong.is_some(), None);
    }
    under(ui, wrong);
    ui.add_space(FORM_GAP);

    password(ui, form, (50.0, 38.0), t("login.password_placeholder"));
    ui.add_space(FORM_GAP);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        auth::label(ui, t("login.server_label"));
        tips::help_dot(ui, Id::new("mac-server-tip"), t("login.server_tip"), 260.0, tips::Placement::Above);
    });
    ui.add_space(FIELD_LABEL_GAP);
    ui.add_enabled_ui(!form.busy, |ui| {
        let labels = ["bitwarden.com", t("login.server_eu"), t("login.server_self_hosted")];
        let now = PICKS.iter().position(|p| *p == form.pick).unwrap_or(2);
        if let Some(picked) = controls::segmented(ui, &labels, now, controls::SEG_TABS) {
            form.pick = PICKS[picked];
            form.trouble = None;
        }
    });
    let mut wrong = form.trouble_at(Spot::Server);
    if form.pick == ServerPick::Own {
        ui.add_space(FIELD_LABEL_GAP);
        address_field(ui, server_id, form, width, wrong.is_some());
    } else if wrong.is_none() {
        wrong = Some(AddressRefusal::BitwardenCloud.message().to_string());
    }
    under(ui, wrong);
    ui.add_space(FORM_GAP);

    let mut ask = submit(ui, form, t("login.log_in")).then_some(SignInAsk::Submit);
    if form.touch != TouchOffer::No {
        ui.add_space(FORM_GAP);
        if touch_button(ui, form, t("mac.touch_log_in")) {
            ask = Some(SignInAsk::SubmitAndSetUpTouch);
        }
    }
    ui.add_space(FORM_GAP);
    if auth::link(ui, t("api_key.use_api_key")).clicked() {
        ask = Some(SignInAsk::ApiKey);
    }
    if !form.focused && !form.busy {
        let first = if form.email.is_empty() {
            email_id
        } else if form.server.is_empty() {
            server_id
        } else {
            password_id()
        };
        ui.memory_mut(|m| m.request_focus(first));
        form.focused = true;
    }
    ask
}

/// The outlined button with the fingerprint, as Windows Hello's is drawn.
fn touch_button(ui: &mut Ui, form: &SignInForm, label: &str) -> bool {
    let width = ui.available_width();
    let button = ui.add_enabled_ui(!form.busy, |ui| {
        auth::wide_button(ui, controls::ButtonKind::Outline, 52.0, 14, 16.0, label, Some(glyph::FINGERPRINT), width)
    });
    button.inner.clicked()
}

/// `https://` in grey in front of the rest of the address, as on Windows. A
/// pasted scheme takes the prefix's place.
fn address_field(ui: &mut Ui, id: Id, form: &mut SignInForm, width: f32, wrong: bool) {
    if form.busy {
        input::text_disabled(ui, &form.server, width, input::SIGN_IN);
        return;
    }
    let (scheme, rest) = parts(&form.server);
    let mut typed = rest.to_string();
    auth::field_text(ui, id, &mut typed, "vault.yourcompany.com", width, wrong, Some(scheme));
    if typed != rest {
        let typed = typed.trim_start().to_string();
        form.server = if typed.is_empty() || typed.contains("://") { typed } else { format!("{scheme}{typed}") };
    }
}

fn parts(address: &str) -> (&'static str, &str) {
    match address.strip_prefix("http://") {
        Some(rest) => ("http://", rest),
        None => ("https://", address.strip_prefix("https://").unwrap_or(address)),
    }
}

fn password_id() -> Id {
    Id::new("mac-password")
}

fn password(ui: &mut Ui, form: &mut SignInForm, size: (f32, f32), placeholder: &str) {
    let width = ui.available_width();
    auth::label_dim(ui, t("login.master_password_label"), form.busy);
    ui.add_space(FIELD_LABEL_GAP);
    let wrong = form.trouble_at(Spot::Password);
    if form.busy {
        let look = input::BoxLook { height: size.0, radius: 14, font_px: 16.0 };
        input::secret_disabled(ui, width, look);
    } else {
        let bad = wrong.is_some();
        auth::field_secret_sized(ui, password_id(), &mut form.password, &mut form.reveal, placeholder, width, bad, size);
    }
    under(ui, wrong);
}

fn submit(ui: &mut Ui, form: &SignInForm, label: &str) -> bool {
    let label = if form.busy { t("login.checking") } else { label };
    let pressed = auth::submit_button(ui, label, form.busy, ui.available_width()).clicked();
    if let Some(why) = form.trouble_at(Spot::Anywhere) {
        ui.add_space(FORM_GAP);
        auth::field_error(ui, &why);
    }
    !form.busy && (pressed || ui.input(|i| i.key_pressed(Key::Enter)))
}

fn under(ui: &mut Ui, wrong: Option<String>) {
    if let Some(wrong) = wrong {
        ui.add_space(FIELD_LABEL_GAP);
        auth::field_error(ui, &wrong);
    }
}

fn lock_stage(ui: &mut Ui, form: &mut SignInForm) -> Option<SignInAsk> {
    let host = parts(&form.server).1.to_string();
    let chip = AccountChip {
        initials: &theme::initials(&form.email),
        email: &form.email,
        status: t("locked_card.pill"),
        host: &host,
        host_hint: t("auth.host_own"),
    };
    auth::account_chip(ui, &chip);
    ui.add_space(STAGE_GAP);
    auth::stage_title(ui, t("auth.lock_sub"));
    if let Some(why) = &form.why {
        ui.add_space(6.0);
        auth::subtitle(ui, why);
    }
    ui.add_space(STAGE_GAP);
    password(ui, form, auth::LOCK_FIELD, t("auth.password_placeholder"));
    // A saved address that stopped being one has no field of its own here.
    under(ui, form.trouble_at(Spot::Server));
    ui.add_space(STAGE_GAP);
    let mut ask = submit(ui, form, t("login.unlock")).then_some(SignInAsk::Submit);
    let (label, asks) = match form.touch {
        TouchOffer::Unlock => (t("mac.touch_unlock"), SignInAsk::Touch),
        _ => (t("mac.touch_unlock_setup"), SignInAsk::SubmitAndSetUpTouch),
    };
    if form.touch != TouchOffer::No {
        ui.add_space(STAGE_GAP);
        if touch_button(ui, form, label) {
            ask = Some(asks);
        }
    }
    ui.add_space(STAGE_GAP);
    let mut links = vec![t("auth.not_you")];
    if form.touch == TouchOffer::Unlock {
        links.push(t("mac.touch_stop"));
    }
    let link = auth::link_row(ui, &links).filter(|_| !form.busy);
    if link == Some(1) {
        return Some(SignInAsk::TouchOff);
    }
    if link == Some(0) {
        form.locked = false;
        form.email.clear();
        form.password.zeroize();
        form.trouble = None;
        form.focused = false;
        return None;
    }
    if !form.focused && !form.busy {
        ui.memory_mut(|m| m.request_focus(password_id()));
        form.focused = true;
    }
    ask
}

/// Signing in with the account's API key: its two halves, and the password
/// that opens the vault. For a second step this app cannot do.
#[derive(Default)]
pub struct KeySignIn {
    pub server: String,
    pub email: String,
    pub id: String,
    pub secret: String,
    pub password: String,
    pub busy: bool,
    /// What went wrong, and whether it was the password.
    pub trouble: Option<(bool, String)>,
    reveal: (bool, bool),
    focused: bool,
}

impl Drop for KeySignIn {
    fn drop(&mut self) {
        self.id.zeroize();
        self.secret.zeroize();
        self.password.zeroize();
    }
}

impl KeySignIn {
    pub fn of(server: String, email: String) -> Self {
        let mut form = Self::default();
        (form.server, form.email) = (server, email);
        form
    }

    pub fn fail(&mut self, password: bool, why: impl Into<String>) {
        self.busy = false;
        self.trouble = Some((password, why.into()));
    }

    fn is_filled(&self) -> bool {
        ![&self.id, &self.secret, &self.password].iter().any(|typed| typed.trim().is_empty())
    }
}

/// What the API key form asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyAsk {
    Submit,
    Back,
}

pub fn api_key(ui: &mut Ui, form: &mut KeySignIn) -> Option<KeyAsk> {
    let full = ui.max_rect();
    look::title_bar(ui, full);
    let mut ask = None;
    auth::split_plain(ui, full, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ask = key_stage(ui, form);
    });
    ask
}

fn key_stage(ui: &mut Ui, form: &mut KeySignIn) -> Option<KeyAsk> {
    let width = ui.available_width();
    auth::stage_title(ui, t("api_key.key_pair_title"));
    ui.add_space(6.0);
    auth::subtitle(ui, t("api_key.key_pair_hint"));
    ui.add_space(FORM_GAP);
    let (bad_key, bad_password) = match &form.trouble {
        Some((password, _)) => (!password, *password),
        None => (false, false),
    };
    let first = Id::new("mac-key-id");
    ui.add_enabled_ui(!form.busy, |ui| {
        auth::label(ui, t("api_key.client_id"));
        ui.add_space(FIELD_LABEL_GAP);
        auth::field_text(ui, first, &mut form.id, "", width, bad_key, None);
        ui.add_space(FORM_GAP);
        auth::label(ui, t("api_key.client_secret"));
        ui.add_space(FIELD_LABEL_GAP);
        auth::field_secret(ui, Id::new("mac-key-secret"), &mut form.secret, &mut form.reveal.0, "", width, bad_key);
        ui.add_space(FORM_GAP);
        auth::label(ui, t("login.master_password_label"));
        ui.add_space(FIELD_LABEL_GAP);
        auth::field_secret(ui, Id::new("mac-key-password"), &mut form.password, &mut form.reveal.1, "", width, bad_password);
    });
    under(ui, form.trouble.as_ref().map(|(_, why)| why.clone()));
    ui.add_space(FORM_GAP);
    if !std::mem::replace(&mut form.focused, true) {
        ui.memory_mut(|m| m.request_focus(first));
    }
    let label = if form.busy { t("login.checking") } else { t("login.log_in") };
    let ready = form.is_filled() && !form.busy;
    let pressed = ui.add_enabled_ui(form.is_filled(), |ui| auth::submit_button(ui, label, form.busy, width).clicked()).inner;
    let go = ready && (pressed || ui.input(|i| i.key_pressed(Key::Enter)));
    ui.add_space(STAGE_GAP);
    if auth::link_big(ui, t("second_factor.back")).clicked() {
        return Some(KeyAsk::Back);
    }
    go.then_some(KeyAsk::Submit)
}

pub struct CodeForm {
    factors: Vec<SecondFactor>,
    chosen: Option<SecondFactor>,
    pub code: String,
    pub busy: bool,
    pub trouble: Option<String>,
    pub sent: bool,
}

impl Drop for CodeForm {
    fn drop(&mut self) {
        self.code.zeroize();
    }
}

/// What the code step asks for.
pub enum CodeAsk {
    Submit(SecondFactor),
    /// Open the page that asks a security key.
    KeyPage,
    SendEmail,
    Back,
    /// The form for the account's API key.
    ApiKey,
}

impl CodeForm {
    pub fn new(factors: Vec<SecondFactor>) -> Self {
        Self {
            chosen: preferred_second_factor(&factors).cloned(),
            factors,
            code: String::new(),
            busy: false,
            trouble: None,
            sent: false,
        }
    }

    /// The security key, while it is what is asked for.
    pub fn security_key(&self) -> Option<&SecondFactor> {
        self.chosen.as_ref().filter(|factor| matches!(factor, SecondFactor::SecurityKey { .. }))
    }

    /// The next method after the chosen one that this app can do.
    fn other(&self) -> Option<SecondFactor> {
        let can: Vec<_> = self.factors.iter().filter(|f| !matches!(f, SecondFactor::Unsupported(_))).collect();
        let at = can.iter().position(|f| Some(*f) == self.chosen.as_ref())?;
        let next = can[(at + 1) % can.len()];
        (Some(next) != self.chosen.as_ref()).then(|| next.clone())
    }
}

pub fn code(ui: &mut Ui, form: &mut CodeForm) -> Option<CodeAsk> {
    let full = ui.max_rect();
    look::title_bar(ui, full);
    let mut ask = None;
    auth::split_plain(ui, full, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ask = code_stage(ui, form);
    });
    ask
}

fn code_stage(ui: &mut Ui, form: &mut CodeForm) -> Option<CodeAsk> {
    let width = ui.available_width();
    let Some(chosen) = form.chosen.clone() else {
        auth::stage_tile(ui, auth::LOCK_TILE, false);
        ui.add_space(STAGE_GAP);
        auth::stage_title(ui, t("second_factor.title_generic"));
        ui.add_space(6.0);
        auth::subtitle(
            ui,
            t("mac.no_second_step"),
        );
        ui.add_space(STAGE_GAP);
        return match auth::link_row(ui, &[t("second_factor.back"), t("api_key.use_api_key")]) {
            Some(0) => Some(CodeAsk::Back),
            Some(_) => Some(CodeAsk::ApiKey),
            None => None,
        };
    };
    let key = matches!(chosen, SecondFactor::YubiKey);
    // Asked on a page of the server's, not typed.
    let page = form.security_key().is_some();
    let (tile, heading, hint) = match &chosen {
        SecondFactor::Email { masked } => (
            ENVELOPE,
            t("second_factor.heading_code"),
            match masked {
                Some(to) => tf("second_factor.hint_email_masked", &[("address", to)]),
                None => t("second_factor.hint_email_unmasked").to_string(),
            },
        ),
        SecondFactor::SecurityKey { .. } => (
            glyph::PASSKEY,
            t("second_factor.heading_security_key"),
            t("second_factor.hint_security_key_page").to_string(),
        ),
        SecondFactor::YubiKey => {
            (glyph::PASSKEY, t("second_factor.heading_yubikey"), t("second_factor.hint_yubikey").to_string())
        }
        SecondFactor::Authenticator | SecondFactor::Unsupported(_) => {
            (auth::PHONE_CODE, t("second_factor.heading_code"), t("second_factor.hint_authenticator").to_string())
        }
    };
    auth::stage_tile(ui, tile, false);
    ui.add_space(STAGE_GAP);
    auth::stage_title(ui, heading);
    ui.add_space(6.0);
    auth::subtitle(ui, &hint);
    ui.add_space(STAGE_GAP);

    let mut ask = None;
    if matches!(chosen, SecondFactor::Email { .. }) {
        let send = ui.add_enabled_ui(!form.busy, |ui| {
            controls::button(ui, controls::ButtonKind::Outline, controls::ROW, t("second_factor.send_code"), None)
        });
        if send.inner.clicked() {
            ask = Some(CodeAsk::SendEmail);
        }
        if form.sent {
            ui.add_space(10.0);
            let p = tokens::palette(ui.ctx());
            ui.add(egui::Label::new(theme::regular(t("second_factor.code_sent"), 14.0).color(p.text_muted)).wrap());
        }
        ui.add_space(STAGE_GAP);
    }

    let id = Id::new("mac-code");
    let bad = form.trouble.is_some();
    if !page {
        let entry = if key {
            ui.add_enabled_ui(!form.busy, |ui| auth::field_text(ui, id, &mut form.code, "", width, bad, None)).inner
        } else {
            auth::code_boxes(ui, id, &mut form.code, bad, width, !form.busy)
        };
        if !form.busy {
            entry.request_focus();
        }
    }
    under(ui, form.trouble.clone());
    if !page || bad {
        ui.add_space(STAGE_GAP);
    }

    let label = if form.busy { t("login.checking") } else { t("second_factor.continue") };
    let pressed = auth::submit_button(ui, label, form.busy, width).clicked();
    if !form.busy && (pressed || ui.input(|i| i.key_pressed(Key::Enter))) {
        let length = form.code.trim().len();
        if page {
            ask = Some(CodeAsk::KeyPage);
        } else if length == 0 || (!key && length < 6) {
            form.trouble = Some(t("second_factor.short_code").to_string());
        } else {
            ask = Some(CodeAsk::Submit(chosen));
        }
    }

    ui.add_space(STAGE_GAP);
    let other = form.other();
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        let mut labels = vec![t("second_factor.back")];
        if other.is_some() {
            labels.push(t("second_factor.other_method"));
        }
        match auth::link_row(ui, &labels) {
            Some(0) => ask = Some(CodeAsk::Back),
            Some(_) => {
                form.chosen = other;
                form.code.zeroize();
                form.trouble = None;
                form.sent = false;
            }
            None => {}
        }
    });
    ask
}
