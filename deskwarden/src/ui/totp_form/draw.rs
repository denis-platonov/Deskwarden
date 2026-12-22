//! Spec B section 8's form in the v2 look: the key field, the live code, the
//! Digits and Period controls, the table of what a code carried, and the
//! answers. The dialog around it is each app's: Windows draws its picker,
//! scan and camera stages in the same card, and the Mac draws only this, in
//! [`draw_form_modal`].

use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::*;
use crate::kit::controls::{self, ButtonKind, ButtonSize};
use crate::kit::icon::{self, glyph};
use crate::kit::modal::{self, Dialog, ModalOutcome};
use crate::kit::tokens::{self, palette, Role};
use crate::theme;

/// What one frame of the form reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormAction {
    None,
    /// Write [`uri_to_write`]'s value to the item. **Carries nothing**: the
    /// value is a seed, and this `Copy` enum would give it a second home
    /// that is not wiped. The caller asks [`uri_to_write`].
    Save,
    /// The first answer: Back to Windows' picker, Scan again, or the Mac's
    /// Cancel. Nothing is written.
    Back,
    /// Close without writing anything: Esc, the close mark or the scrim.
    Cancel,
    /// Put the live code on the clipboard; the caller asks [`code_to_copy`].
    CopyCode,
    /// Put one of the table's rows on the clipboard; the caller asks
    /// [`field_to_copy`].
    CopyField(TableField),
}

/// The scrim's area name is `"totp-add-scrim"` (listed in
/// `item_list::MODAL_SCRIM_AREAS`).
pub const ID: &str = "totp-add";

/// The id of the Save code / Replace code answer, for tests.
pub fn save_id() -> egui::Id {
    egui::Id::new((ID, "save"))
}

/// The id of the Back / Scan again answer, for tests.
pub fn back_id() -> egui::Id {
    egui::Id::new((ID, "back"))
}

/// The id of the live code (the preview row, or the found card), for tests.
pub fn code_id() -> egui::Id {
    egui::Id::new((ID, "code"))
}

/// The id of the Reveal / Hide control in the table, for tests.
pub fn reveal_id() -> egui::Id {
    egui::Id::new((ID, "reveal"))
}

/// The id of a table row, by its label, for tests.
pub fn table_row_id(label: &str) -> egui::Id {
    egui::Id::new((ID, "row", label.to_string()))
}

/// Spec B section 2: the QR modal is 580 wide.
pub const WIDTH: f32 = 580.0;

/// Spec B 0.4: the QR tip's bubble is 280 wide.
pub const TIP_WIDTH: f32 = 280.0;

/// Spec B section 8: the tip under the title, verbatim.
pub fn tip() -> &'static str {
    crate::i18n::t("totp.tip")
}

/// What the scanned card says when the code carries neither an issuer nor an
/// account (0.15's heading for the same card).
pub fn found_title() -> &'static str {
    crate::i18n::t("totp.found_title")
}

/// The question under the found card, verbatim from the design.
pub fn match_prompt() -> &'static str {
    crate::i18n::t("totp.match_prompt")
}

/// The preview row's label on the by-hand form, verbatim.
pub fn code_now() -> &'static str {
    crate::i18n::t("totp.code_now")
}

/// The two answers' button: 52 high, radius 15, 16 px (spec B section 8).
pub const ANSWER: ButtonSize = ButtonSize { height: 52.0, pad_x: 18.0, radius: 15, font_px: 16.0 };

/// Spacing between a body's blocks (spec B 0.6 cards use 16).
pub const GAP: f32 = 16.0;

pub fn bold(text: &str, px: f32, ink: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(egui::FontId::new(px, egui::FontFamily::Name(theme::BOLD.into())))
        .color(ink)
}

pub fn plain(text: &str, px: f32, ink: Color32) -> egui::RichText {
    egui::RichText::new(text).size(px).color(ink)
}

/// The design's `rgba(...)` tints do not need the palette: they are the same
/// in both themes because the panel they sit on is.
pub fn layout(ui: &egui::Ui, role: Role, text: &str, ink: Color32) -> std::sync::Arc<egui::Galley> {
    ui.fonts_mut(|f| f.layout_job(tokens::job(role, text, ink)))
}

/// The refusal sentence, as the design's danger tint.
pub fn refusal_note(ui: &mut egui::Ui, text: &str) {
    modal::note(ui, modal::Tone::Danger, text);
}

/// The amber band over the buttons when saving would replace a code.
pub fn caution_note(ui: &mut egui::Ui) {
    modal::note(ui, modal::Tone::Caution, replace_warning());
}

pub fn layout_wrapped(ui: &egui::Ui, role: Role, text: &str, ink: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = tokens::job(role, text, ink);
    job.wrap.max_width = width;
    ui.fonts_mut(|f| f.layout_job(job))
}

// ---------------------------------------------------------------------------
// The dialog, where nothing comes before the form
// ---------------------------------------------------------------------------

/// **The whole dialog for an app with no picker**: the title, the `?` tip,
/// "For {item}", and the form, whose first answer is Cancel. Esc, the close
/// mark and the scrim answer [`FormAction::Cancel`]; nothing saves but a
/// press of Save. `above` draws the app's other ways to give a code.
pub fn draw_form_modal(
    ctx: &egui::Context,
    state: &mut TotpForm,
    now_unix: u64,
    above: impl FnOnce(&mut egui::Ui),
) -> FormAction {
    let sub = crate::i18n::tf("totp.for_item", &[("name", &state.item_name)]);
    let (outcome, action) = Dialog::new(ID, WIDTH).title(picker_title()).sub(&sub).title_tip(tip(), TIP_WIDTH).show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        above(ui);
        draw_add_form(ui, state, now_unix, cancel_label())
    });
    match (action, outcome) {
        (FormAction::None, ModalOutcome::Closed) => FormAction::Cancel,
        (action, _) => action,
    }
}

/// The first answer where there is nothing to go back to.
pub fn cancel_label() -> &'static str {
    crate::i18n::t("totp.cancel")
}

// ---------------------------------------------------------------------------
// The form: by hand, or read from a code
// ---------------------------------------------------------------------------

/// Spec B section 8 `manual` and `found`, on one body, ending in `back_label`
/// and Save: the by-hand form is a
/// key field, its live code and the two parameters; the read-from-a-code form
/// is the found card, its parameters (set by the link, so inert) and the
/// table of what was read. Both end in the same answers.
pub fn draw_add_form(ui: &mut egui::Ui, state: &mut TotpForm, now_unix: u64, back_label: &str) -> FormAction {
    let mut action = FormAction::None;
    let mut copy_asked = FormAction::None;
    let p = palette(ui.ctx());

    // One reading drives the whole body, taken before anything is drawn.
    let reading = if state.scanned {
        let reading = read_field(&state.typed, state.digits, state.period);
        if let Reading::Refused(refusal) = &reading {
            refusal_note(ui, &refusal_sentence(refusal));
        }
        reading
    } else {
        let valid = matches!(read_field(&state.typed, state.digits, state.period), Reading::Ok(_));
        secret_field(ui, &mut state.typed, valid);
        let reading = read_field(&state.typed, state.digits, state.period);
        match &reading {
            Reading::Refused(_) => {
                if let Some(line) = validity_line(&reading) {
                    refusal_note(ui, &line);
                }
            }
            Reading::Ok(_) => {
                if let Some(line) = validity_line(&reading) {
                    ui.label(plain(&line, 13.0, p.done_ink));
                }
            }
            Reading::Empty => {}
        }
        reading
    };

    let (shown_digits, shown_period, live) = controls_for(&reading, &state.typed, state.digits, state.period);
    if !matches!(reading, Reading::Refused(_)) || !state.scanned {
        let (digits, period) = parameter_controls(ui, shown_digits, shown_period, live);
        if let Some(digits) = digits {
            state.digits = digits;
        }
        if let Some(period) = period {
            state.period = period;
        }
        if !live {
            ui.label(plain(parameters_from_uri(), 13.0, p.text_label));
        }
    }

    if let Reading::Ok(auth) = &reading {
        let asked = draw_confirmation(ui, auth, state, now_unix);
        if asked != FormAction::None {
            copy_asked = asked;
        }
    }

    if state.already_has_code {
        caution_note(ui);
    }

    // The answers: Back / Save code by hand, Scan again / Save code when the
    // code was read. Save dims to .4 until the field reads as a code.
    let enabled = can_save(&reading);
    let label = submit_label(state.already_has_code);
    let mut save = false;
    let mut back = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let each = (ui.available_width() - 10.0) / 2.0;
        ui.allocate_ui(egui::vec2(each, ANSWER.height), |ui| {
            let button = controls::button_filling(ui, ButtonKind::Outline, ANSWER, back_label);
            let _ = ui.interact(button.rect, back_id(), Sense::hover());
            back = button.clicked();
        });
        ui.allocate_ui(egui::vec2(each, ANSWER.height), |ui| {
            ui.scope(|ui| {
                if !enabled {
                    ui.set_opacity(0.4);
                }
                let button = controls::button_filling(ui, ButtonKind::Primary, ANSWER, label);
                let _ = ui.interact(button.rect, save_id(), Sense::hover());
                save = button.clicked() && enabled;
            });
        });
    });
    if save {
        action = FormAction::Save;
    }
    if back {
        action = FormAction::Back;
    }
    if copy_asked != FormAction::None && action == FormAction::None {
        action = copy_asked;
    }
    action
}

/// The Back answer on the by-hand form (spec B section 8).
pub fn back_label() -> &'static str {
    crate::i18n::t("totp.back")
}

/// The first answer on the read-from-a-code form (spec B section 8 `found`).
/// It returns to the picker, where Scan from screen is one press away and so
/// are the image and the camera.
pub fn scan_again_label() -> &'static str {
    crate::i18n::t("totp.scan_again")
}

/// Spec B section 8: the key field is 58 high, radius 16, a 2 px edge that is
/// blue once the field reads as a code, mono 18 with `.1em` tracking, and its
/// placeholder is `JBSW Y3DP EHPK 3PXP`.
///
/// Not upper-cased as the design's CSS does: the field also takes a whole
/// `otpauth://` link, which is case-sensitive, and a field that rewrote what
/// was pasted would corrupt it.
fn secret_field(ui: &mut egui::Ui, typed: &mut String, valid: bool) -> egui::Response {
    let p = palette(ui.ctx());
    let id = ui.id().with("totp-secret");
    let (outer, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 58.0), Sense::hover());
    let edge = if valid { p.blue } else { p.border };
    ui.painter().rect(outer, CornerRadius::same(16), p.card, Stroke::new(2.0, edge), StrokeKind::Inside);
    let font = egui::FontId::new(18.0, egui::FontFamily::Monospace);
    let inner = outer.shrink2(egui::vec2(18.0, 0.0));
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, _wrap: f32| {
        let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping::no_max_width(), ..Default::default() };
        job.append(
            buffer.as_str(),
            0.0,
            egui::TextFormat { extra_letter_spacing: 1.8, font_id: font.clone(), color: p.ink, ..Default::default() },
        );
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let response = ui.put(
        inner,
        egui::TextEdit::singleline(typed)
            .id(id)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .hint_text(egui::RichText::new("JBSW Y3DP EHPK 3PXP").font(font.clone()).color(p.text_ghost))
            .desired_width(inner.width())
            .vertical_align(egui::Align::Center)
            .layouter(&mut layouter),
    );
    ui.advance_cursor_after_rect(outer);
    response
}

/// Digits and Period: a label over a full-width segmented control each, side
/// by side. When the link that was read set them they are shown and inert.
fn parameter_controls(ui: &mut egui::Ui, digits: u8, period: u16, live: bool) -> (Option<u8>, Option<u16>) {
    let p = palette(ui.ctx());
    let mut chosen_digits = None;
    let mut chosen_period = None;
    ui.add_enabled_ui(live, |ui| {
        ui.columns(2, |columns| {
            columns[0].vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.label(bold(digits_label(), 14.0, p.text_nav));
                let faces: Vec<String> = DIGITS_CHOICES.iter().map(|d| d.to_string()).collect();
                let faces: Vec<&str> = faces.iter().map(String::as_str).collect();
                let selected = DIGITS_CHOICES.iter().position(|d| *d == digits).unwrap_or(0);
                if let Some(at) = controls::segmented(ui, &faces, selected, controls::SEG_EXPIRY) {
                    chosen_digits = Some(DIGITS_CHOICES[at]);
                }
            });
            columns[1].vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.label(bold(period_label(), 14.0, p.text_nav));
                let faces: Vec<String> = PERIOD_CHOICES.iter().map(|s| format!("{s} s")).collect();
                let faces: Vec<&str> = faces.iter().map(String::as_str).collect();
                let selected = PERIOD_CHOICES.iter().position(|s| *s == period).unwrap_or(0);
                if let Some(at) = controls::segmented(ui, &faces, selected, controls::SEG_EXPIRY) {
                    chosen_period = Some(PERIOD_CHOICES[at]);
                }
            });
        });
    });
    (chosen_digits, chosen_period)
}

/// What a good reading looks like under the field. By hand it is the design's
/// "Your code right now" row; read from a code it is the found card and the
/// table of what the link carried.
fn draw_confirmation(ui: &mut egui::Ui, auth: &OtpAuth, state: &mut TotpForm, now_unix: u64) -> FormAction {
    let mut action = FormAction::None;
    let Some(code) = code_at(auth, now_unix) else {
        return action;
    };
    if state.scanned {
        if found_card(ui, auth, &code, now_unix) {
            action = FormAction::CopyCode;
        }
        ui.vertical_centered(|ui| {
            ui.label(plain(match_prompt(), 15.0, palette(ui.ctx()).text_icon));
        });
        if let Some(field) = draw_field_table(ui, auth, state) {
            if action == FormAction::None {
                action = FormAction::CopyField(field);
            }
        }
    } else if code_now_row(ui, auth, &code, now_unix) {
        action = FormAction::CopyCode;
    }
    action
}

/// The tip shown when a live code is hovered.
pub fn code_copy_hint() -> &'static str {
    crate::i18n::t("totp.code_copy_hint")
}

fn code_font(size: f32) -> Role {
    Role { size, face: theme::BOLD, tracking_em: 0.12 }
}

/// Spec B section 8 `manual`'s preview row: padding 16 20, radius 16, the
/// check, "Your code right now", and the live code in 24/700. A 3 px line along
/// its foot drains with the period (0.15's countdown).
fn code_now_row(ui: &mut egui::Ui, auth: &OtpAuth, code: &str, now_unix: u64) -> bool {
    let p = palette(ui.ctx());
    let left = seconds_left(auth, now_unix);
    let digits = layout(ui, code_font(24.0), &grouped_code(code), p.blue_deep);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0 + digits.size().y.max(24.0)), Sense::hover());
    let response = ui.interact(rect, code_id(), Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::same(16), if response.hovered() { p.blue_wash } else { p.chip_on });
    let mark = Rect::from_center_size(egui::pos2(rect.left() + 20.0 + 10.0, rect.center().y), Vec2::splat(20.0));
    icon::stroke(ui.painter(), mark, glyph::TICK, 2.8, p.done_mark);
    let label = layout(ui, Role { size: 15.0, face: theme::REGULAR, tracking_em: 0.0 }, code_now(), p.text_nav);
    let label_w = label.size().x;
    ui.painter().galley(egui::pos2(mark.right() + 14.0, rect.center().y - label.size().y / 2.0), label, p.text_nav);
    let refresh = layout(ui, Role { size: 13.0, face: theme::REGULAR, tracking_em: 0.0 }, &format!("\u{b7} {}", refresh_line(left)), p.text_label);
    let refresh_x = mark.right() + 14.0 + label_w + 8.0;
    let right_edge = rect.right() - 20.0;
    let digits_x = right_edge - digits.size().x;
    if refresh_x + refresh.size().x + 12.0 < digits_x {
        ui.painter().galley(egui::pos2(refresh_x, rect.center().y - refresh.size().y / 2.0), refresh, p.text_label);
    }
    ui.painter().galley(egui::pos2(digits_x, rect.center().y - digits.size().y / 2.0), digits, p.blue_deep);
    let track = Rect::from_min_max(egui::pos2(rect.left() + 20.0, rect.bottom() - 7.0), egui::pos2(rect.right() - 20.0, rect.bottom() - 4.0));
    ui.painter().rect_filled(track, CornerRadius::same(2), p.focus);
    let filled = Rect::from_min_size(track.min, egui::vec2(track.width() * countdown_fraction(auth, now_unix).clamp(0.0, 1.0), track.height()));
    if filled.width() > 0.0 {
        ui.painter().rect_filled(filled, CornerRadius::same(2), p.blue);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(code_copy_hint()).clicked()
}

/// Spec B section 8 `found`: padding 18 20, radius 18, bg `#f5f7fd`, a 1 px
/// `#dbe4f7` edge; a 48 px success circle, "Found it" 18/800 over the issuer
/// and account, the live code 26/700 and "new code in Ns" at the right.
fn found_card(ui: &mut egui::Ui, auth: &OtpAuth, code: &str, now_unix: u64) -> bool {
    let p = palette(ui.ctx());
    let left = seconds_left(auth, now_unix);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0 * 2.0 + 48.0), Sense::hover());
    let response = ui.interact(rect, code_id(), Sense::click());
    ui.painter().rect(
        rect,
        CornerRadius::same(18),
        if response.hovered() { p.blue_wash } else { p.chip_on },
        Stroke::new(1.0, p.focus),
        StrokeKind::Inside,
    );
    let circle = egui::pos2(rect.left() + 20.0 + 24.0, rect.center().y);
    ui.painter().circle_filled(circle, 24.0, p.done_wash);
    icon::stroke(ui.painter(), Rect::from_center_size(circle, Vec2::splat(24.0)), glyph::TICK, 2.8, p.done_mark);

    let code_galley = layout(ui, code_font(26.0), &grouped_code(code), p.blue_deep);
    let secs = layout(ui, Role { size: 13.0, face: theme::REGULAR, tracking_em: 0.0 }, &crate::i18n::tf("totp.new_code_in", &[("seconds", &left.to_string())]), p.text_icon);
    let right_w = code_galley.size().x.max(secs.size().x);
    let right = rect.right() - 20.0;
    let block_h = code_galley.size().y + 2.0 + secs.size().y;
    let top = rect.center().y - block_h / 2.0;
    let secs_h = secs.size().y;
    let code_h = code_galley.size().y;
    ui.painter().galley(egui::pos2(right - code_galley.size().x, top), code_galley, p.blue_deep);
    ui.painter().galley(egui::pos2(right - secs.size().x, top + code_h + 2.0), secs, p.text_icon);

    let text_left = circle.x + 24.0 + 14.0;
    let title = layout(ui, Role { size: 18.0, face: theme::EXTRABOLD, tracking_em: 0.0 }, found_title(), p.ink);
    let who = match (auth.issuer.as_deref(), auth.account.as_deref()) {
        (Some(issuer), Some(account)) => format!("{issuer} \u{b7} {account}"),
        (Some(only), None) | (None, Some(only)) => only.to_string(),
        (None, None) => CODE_READ_KIND.to_string(),
    };
    let who = layout_wrapped(ui, Role { size: 15.0, face: theme::REGULAR, tracking_em: 0.0 }, &who, p.text_nav, (rect.right() - 20.0 - right_w - 14.0 - text_left).max(40.0));
    let who_h = who.size().y.min(secs_h + code_h);
    let text_h = title.size().y + 3.0 + who_h;
    let text_top = rect.center().y - text_h / 2.0;
    let title_h = title.size().y;
    ui.painter().galley(egui::pos2(text_left, text_top), title, p.ink);
    ui.painter().galley(egui::pos2(text_left, text_top + title_h + 3.0), who, p.text_nav);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(code_copy_hint()).clicked()
}

// ---------------------------------------------------------------------------
// What the link carried
// ---------------------------------------------------------------------------

/// Issuer, account, secret (with its Reveal) and the four parameters, as one
/// quiet card: rows of 13/600 label over 15 value, a hairline between them.
fn draw_field_table(ui: &mut egui::Ui, auth: &OtpAuth, state: &mut TotpForm) -> Option<TableField> {
    let p = palette(ui.ctx());
    let mut pressed = None;
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.card_ring))
        .corner_radius(CornerRadius::same(16))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            ui.set_min_width(width);
            let issuer = auth.issuer.as_deref().unwrap_or("\u{2014}").to_string();
            if table_row(ui, issuer_row_label(), field_to_copy(state, TableField::Issuer).is_some(), |ui| {
                ui.label(bold(&issuer, 15.0, p.ink));
            }, |_| {}) {
                pressed = Some(TableField::Issuer);
            }
            table_seam(ui);
            let account = auth.account.as_deref().unwrap_or("\u{2014}").to_string();
            if table_row(ui, account_row_label(), field_to_copy(state, TableField::Account).is_some(), |ui| {
                ui.label(plain(&account, 15.0, p.ink));
            }, |_| {}) {
                pressed = Some(TableField::Account);
            }
            table_seam(ui);
            let mut toggle = false;
            let shown = if state.revealed { secret_as_typed(&auth.secret) } else { masked(&auth.secret) };
            if table_row(ui, secret_row_label(), true, |ui| {
                ui.add(egui::Label::new(
                    egui::RichText::new(&shown).font(egui::FontId::new(14.0, egui::FontFamily::Monospace)).color(p.ink),
                ).truncate());
            }, |ui| {
                toggle = row_action(ui, if state.revealed { hide_label() } else { reveal_label() }).clicked();
            }) {
                pressed = Some(TableField::Secret);
            }
            if toggle {
                state.revealed = !state.revealed;
                pressed = None;
            }
            table_seam(ui);
            let chips = parameter_chips(auth);
            let _ = table_row(ui, parameters_row_label(), false, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for chip in &chips {
                        param_chip(ui, chip);
                    }
                });
            }, |_| {});
        });
    pressed
}

/// One row of the table: padding 12 16, a 96 px label column, the value, and
/// a trailing control. Answers whether a copyable row was pressed.
fn table_row(
    ui: &mut egui::Ui,
    label: &str,
    copyable: bool,
    value: impl FnOnce(&mut egui::Ui),
    trailing: impl FnOnce(&mut egui::Ui),
) -> bool {
    let p = palette(ui.ctx());
    let full = ui.available_width();
    let (row, _) = ui.allocate_exact_size(egui::vec2(full, 44.0), Sense::hover());
    let response = ui.interact(row, table_row_id(label), if copyable { Sense::click() } else { Sense::hover() });
    if copyable && response.hovered() {
        ui.painter().rect_filled(row.shrink(1.0), CornerRadius::same(12), p.secondary_hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let galley = layout(ui, Role { size: 13.0, face: theme::SEMIBOLD, tracking_em: 0.0 }, label, p.text_label);
    ui.painter().galley(egui::pos2(row.left() + 16.0, row.center().y - galley.size().y / 2.0), galley, p.text_label);
    let value_rect = Rect::from_min_max(egui::pos2(row.left() + 16.0 + 96.0, row.top() + 4.0), egui::pos2(row.right() - 16.0, row.bottom() - 4.0));
    let mut value_ui = ui.new_child(egui::UiBuilder::new().max_rect(value_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    value_ui.spacing_mut().item_spacing.x = 8.0;
    // The trailing control (Reveal) sits at the right edge; the value takes the rest.
    value_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), trailing);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(value_rect.min, egui::pos2(value_rect.right() - 70.0, value_rect.bottom()))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    value(&mut inner);
    response.clicked() && copyable
}

fn table_seam(ui: &mut egui::Ui) {
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.row_rule);
}

fn row_action(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = palette(ui.ctx());
    let galley = layout(ui, Role { size: 14.0, face: theme::BOLD, tracking_em: 0.0 }, text, p.blue_deep);
    let (rect, _) = ui.allocate_exact_size(galley.size() + egui::vec2(8.0, 8.0), Sense::hover());
    let response = ui.interact(rect, reveal_id(), Sense::click());
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.blue_deep);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn param_chip(ui: &mut egui::Ui, text: &str) {
    let p = palette(ui.ctx());
    let galley = ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), egui::FontId::new(12.0, egui::FontFamily::Monospace), p.text_nav)
    });
    let (rect, _) = ui.allocate_exact_size(galley.size() + egui::vec2(16.0, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(8), p.field_bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.text_nav);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::testing;

    const SCREEN: egui::Vec2 = egui::vec2(900.0, 1000.0);

    /// Three frames of the dialog, `events` in the last; what it answered then.
    fn dialog(ctx: &egui::Context, form: &mut TotpForm, events: Vec<egui::Event>) -> (testing::Painted, FormAction) {
        let mut action = FormAction::None;
        let mut painted = None;
        let base = ctx.input(|i| i.time);
        for (i, step) in [0.1, 0.2, 0.3].into_iter().enumerate() {
            let events = if i == 2 { events.clone() } else { vec![] };
            painted = Some(testing::frame(ctx, base + step, SCREEN, events, |ui| {
                action = draw_form_modal(ui.ctx(), form, 1_700_000_000, |_| ());
            }));
        }
        (painted.expect("a frame"), action)
    }

    fn press(ctx: &egui::Context, form: &mut TotpForm, id: egui::Id) -> FormAction {
        let at = ctx.read_response(id).expect("the answer is drawn").rect.center();
        dialog(ctx, form, testing::click_at(at)).1
    }

    #[test]
    fn the_dialog_without_a_picker_offers_cancel_and_saves_only_a_good_key() {
        let ctx = testing::ctx();
        let mut form = TotpForm::opening("1", "Git Host", false);
        let (painted, _) = dialog(&ctx, &mut form, vec![]);
        assert!(painted.text(cancel_label()).is_some(), "the first answer is not Cancel");
        assert!(painted.text(picker_title()).is_some());
        assert_eq!(press(&ctx, &mut form, save_id()), FormAction::None, "Save answered on an empty field");
        form.typed = Zeroizing::new("JBSW Y3DP EHPK 3PXP".into());
        let (painted, _) = dialog(&ctx, &mut form, vec![]);
        assert!(painted.text(code_now()).is_some(), "a good key shows no live code");
        assert_eq!(press(&ctx, &mut form, save_id()), FormAction::Save);
        assert_eq!(press(&ctx, &mut form, back_id()), FormAction::Back);
    }

    #[test]
    fn esc_cancels_and_an_item_with_a_code_is_warned_it_is_replaced() {
        let ctx = testing::ctx();
        let mut form = TotpForm::opening("1", "Git Host", true);
        let (painted, _) = dialog(&ctx, &mut form, vec![]);
        assert!(painted.text(replace_label()).is_some(), "Save does not say it replaces");
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(dialog(&ctx, &mut form, vec![esc]).1, FormAction::Cancel);
    }
}
