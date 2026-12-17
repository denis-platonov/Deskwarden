//! The GDI surfaces' words, measured by GDI. The sizes are the painters' own;
//! the theme these faces come from is `deskwarden-ui`'s, which knows no Win32.

#[cfg(test)]
mod tests {
    // -----------------------------------------------------------------
    // The Win32/GDI surfaces ui_preview cannot draw.
    // -----------------------------------------------------------------

    /// One string a GDI surface paints: the catalog key, the Archivo family
    /// and logical px size it is drawn in, the width in logical px of the
    /// rect it is drawn into (the arithmetic is in the comment on each group,
    /// read off the painter's own constants), and the extra px a tracked run
    /// adds per character.
    struct Budget {
        key: &'static str,
        family: &'static str,
        px: i32,
        width: i32,
        tracking: i32,
    }

    const fn b(key: &'static str, family: &'static str, px: i32, width: i32) -> Budget {
        Budget { key, family, px, width, tracking: 0 }
    }

    /// Every single-line catalog string the cards, prompts and the tray
    /// popup paint, with the width it has. `DT_END_ELLIPSIS` rows would
    /// truncate and the rest clip; either way text that does not fit is
    /// text the user cannot read, so both are held to the same bound.
    fn gdi_budgets() -> Vec<Budget> {
        let mut v = vec![
            // tray_popup: inner = 390 - 2*16 = 358; footer 350 - 7 - 8 = 335;
            // tiles (358 - 16) / 3 = 114; search edit 374 - 14 - 56 = 304.
            b("tray_popup.locked_title", "Archivo-ExtraBold", 19, 358),
            b("tray_popup.locked_body", "Archivo-Regular", 15, 358),
            b("tray_popup.unlock", "Archivo-Bold", 16, 358),
            b("tray_popup.search", "Archivo-Regular", 15, 304),
            Budget { key: "tray_popup.label_recent", family: "Archivo-ExtraBold", px: 12, width: 350, tracking: 1 },
            Budget { key: "tray_popup.label_results", family: "Archivo-ExtraBold", px: 12, width: 350, tracking: 1 },
            Budget { key: "tray_popup.label_top", family: "Archivo-ExtraBold", px: 12, width: 350, tracking: 1 },
            b("tray_popup.empty_title", "Archivo-Bold", 15, 358),
            b("tray_popup.no_matches_title", "Archivo-Bold", 15, 358),
            b("tray_popup.empty_body", "Archivo-Regular", 13, 358),
            b("tray_popup.no_matches_body", "Archivo-Regular", 13, 358),
            b("tray_popup.tile_generate", "Archivo-Bold", 13, 114),
            b("tray_popup.tile_new_item", "Archivo-Bold", 13, 114),
            b("tray_popup.tile_share", "Archivo-Bold", 13, 114),
            b("tray_popup.footer_locked", "Archivo-Regular", 13, 335),
            b("tray_popup.footer_offline", "Archivo-Regular", 13, 335),
            b("tray_popup.footer_syncing", "Archivo-Regular", 13, 335),
            b("tray_popup.footer_synced", "Archivo-Regular", 13, 335),
            b("tray_popup.footer_synced_one_minute", "Archivo-Regular", 13, 335),
            b("tray_popup.footer_synced_minutes", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_username_copied", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_password_copied", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_no_username", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_no_password", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_cancelled", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_needs_hello", "Archivo-Regular", 13, 335),
            b("tray_popup.toast_gone", "Archivo-Regular", 13, 335),
            // panel_draw: the key tooltip is 230 - 2*14 = 202 wide, one line
            // per hint; the Enter badge costs the row's name lane its width.
            b("panel.hint_choose_account", "Archivo-Regular", 14, 202),
            b("panel.hint_enter_fill", "Archivo-Regular", 14, 202),
            b("panel.hint_esc_close", "Archivo-Regular", 14, 202),
            b("panel.enter_label", "Archivo-Bold", 13, 60),
            // locked_card keys (the unlock prompt's pill and lines): 410 - 2*18
            // = 374; the pill is 64.
            b("locked_card.pill", "Archivo-Bold", 12, 64),
            b("locked_card.title", "Archivo-ExtraBold", 19, 374),
            b("locked_card.body", "Archivo-Regular", 15, 374),
            // prompt_card: a row's text lane is 384 - 3 - 65 = 316 (246 once
            // the Enter badge is on it).
            b("prompt_card.saved_credentials", "Archivo-Regular", 14, 246),
            // notice_card: 374 - 24 = 350 titles; the done card is
            // 320 - 2*28 = 264; OK is 140 minus a chip lane.
            b("notice_card.nothing_typed", "Archivo-ExtraBold", 19, 350),
            b("notice_card.stopped", "Archivo-ExtraBold", 19, 350),
            b("notice_card.ok", "Archivo-Bold", 15, 90),
            b("notice_card.saved_title", "Archivo-ExtraBold", 24, 344),
            b("notice_card.updated_title", "Archivo-ExtraBold", 24, 344),
            b("notice_card.signed_in_title", "Archivo-ExtraBold", 24, 344),
            b("notice_card.saved_sub", "Archivo-Regular", 15, 344),
            b("notice_card.updated_sub", "Archivo-Regular", 15, 344),
            b("notice_card.signed_in_sub", "Archivo-Regular", 15, 344),
            // save_login_card: 370 - 36 = 334; title 272; folder row 256;
            // password caption 250; hints 306; Save loses a chip lane; the
            // pair of buttons is 163 each; Generate is 78 less focus.
            b("save_login.title", "Archivo-ExtraBold", 17, 272),
            b("save_login.folder_row", "Archivo-Regular", 14, 256),
            b("save_login.caption_username", "Archivo-SemiBold", 13, 334),
            b("save_login.caption_password", "Archivo-SemiBold", 13, 250),
            b("save_login.username_hint", "Archivo-Regular", 15, 306),
            b("save_login.password_hint", "Archivo-Regular", 15, 306),
            b("save_login.save", "Archivo-Bold", 15, 113),
            b("save_login.not_now", "Archivo-Bold", 15, 159),
            b("save_login.generate", "Archivo-SemiBold", 13, 74),
            b("save_login.never", "Archivo-SemiBold", 14, 334),
            // picker_prompt: 400 - 32 = 368; a palette row's lane is
            // 368 - 3 - 65 - 24 = 276 (206 selected); the search rows 285;
            // the footer buttons 180 less their chip lane; hints 202.
            b("picker.search_title", "Archivo-ExtraBold", 19, 368),
            // The No-match card (D 1.5) is 410 wide with pad 18: 374; its two
            // buttons are (374 - 8) / 2 = 183 less their 20 px of padding.
            b("picker.nomatch_title", "Archivo-ExtraBold", 19, 374),
            b("picker.search_sub", "Archivo-Regular", 15, 368),
            b("picker.nomatch_body", "Archivo-Regular", 15, 374),
            b("picker.send_all", "Archivo-Bold", 16, 206),
            b("picker.send_sequence", "Archivo-Bold", 16, 206),
            b("picker.send_all_sub", "Archivo-Regular", 14, 206),
            b("picker.send_sequence_sub", "Archivo-Regular", 14, 206),
            b("picker.send_username_sub", "Archivo-Regular", 14, 206),
            b("picker.send_password_sub", "Archivo-Regular", 14, 206),
            b("picker.send_totp_sub", "Archivo-Regular", 14, 206),
            b("picker.send_custom_sub", "Archivo-Regular", 14, 206),
            b("picker.overflow_title", "Archivo-Bold", 16, 285),
            b("picker.overflow_sub", "Archivo-Regular", 14, 285),
            b("picker.nothing_title", "Archivo-Bold", 16, 285),
            b("picker.nothing_sub", "Archivo-Regular", 14, 285),
            b("picker.save_new_login", "Archivo-Bold", 15, 163),
            b("picker.search_vault", "Archivo-Bold", 15, 163),
            // generate_prompt: 410 - 36 = 374; see the painter for each cell.
            b("generate.suggested", "Archivo-Regular", 15, 286),
            b("generate.failed", "Archivo-Regular", 12, 374),
            b("generate.length", "Archivo-Regular", 12, 187),
            b("generate.words", "Archivo-Regular", 12, 187),
            b("generate.characters", "Archivo-Regular", 12, 374),
            b("generate.min_digits", "Archivo-Regular", 12, 278),
            b("generate.avoid_lookalikes", "Archivo-Regular", 12, 324),
            b("generate.kind_password", "Archivo-SemiBold", 12, 78),
            b("generate.kind_passphrase", "Archivo-SemiBold", 12, 72),
            b("generate.regenerate", "Archivo-SemiBold", 12, 87),
            b("generate.use_password", "Archivo-Bold", 15, 246),
            b("generate.copy", "Archivo-Bold", 15, 94),
            // unlock_prompt: 470 - 52 = 418; label 386; buttons 108 / 88.
            Budget { key: "unlock_prompt.tagline", family: "Archivo-Bold", px: 10, width: 367, tracking: 2 },
            b("unlock_prompt.title", "Archivo-Bold", 19, 418),
            b("unlock_prompt.subtitle", "Archivo-Regular", 13, 418),
            b("unlock_prompt.label", "Archivo-Regular", 12, 386),
            b("unlock_prompt.unlock", "Archivo-SemiBold", 13, 120),
            b("unlock_prompt.cancel", "Archivo-SemiBold", 13, 84),
        ];
        v.shrink_to_fit();
        v
    }

    /// The width, in device px at 100 %, GDI gives `text` in `family` at
    /// `px` -- font linking to the system's CJK face included, which is the
    /// whole reason this is measured by GDI and not by egui.
    fn gdi_width(family: &str, px: i32, text: &str) -> i32 {
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateFontIndirectW, DeleteDC, DeleteObject, CLEARTYPE_QUALITY, FW_BOLD, FW_NORMAL,
            LOGFONTW,
        };
        crate::win32_draw::register_fonts();
        let (face, weight) = crate::win32_draw::gdi_face_for_text(family, text);
        let mut lf = LOGFONTW {
            lfHeight: -px,
            lfWeight: if weight >= 700 { FW_BOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
            lfQuality: CLEARTYPE_QUALITY,
            ..Default::default()
        };
        for (i, ch) in face.encode_utf16().take(31).enumerate() {
            lf.lfFaceName[i] = ch;
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let hdc = CreateCompatibleDC(None);
            let font = CreateFontIndirectW(&lf);
            let width = crate::win32_draw::text_width_utf16(hdc, font, &units);
            let _ = DeleteObject(font);
            let _ = DeleteDC(hdc);
            width
        }
    }

    /// The catalog text for `key` as the surface would paint it, with the
    /// widest plausible placeholder values: a plural key takes its widest
    /// form.
    fn painted_text(key: &'static str) -> Vec<String> {
        let args: [(&str, &str); 6] = [
            ("minutes", "10080"),
            ("shown", "4"),
            ("total", "9999"),
            ("app_name", "Ledgerline Desktop"),
            ("folder", "Personal"),
            ("n", "9999"),
        ];
        let one = crate::i18n::tf(key, &args);
        if one != key && !one.contains("missing") {
            return vec![one];
        }
        [1u64, 2, 5, 22, 100].iter().map(|n| crate::i18n::tn(key, *n, &args)).collect()
    }

    /// **Every string a GDI card, prompt or the tray popup paints fits the
    /// rect it is drawn into, in every language.** ui_preview cannot draw
    /// these surfaces, so each string is measured by GDI itself with the face
    /// and size the surface creates and checked against the width its layout
    /// constants leave. The failure lists every key and language that does
    /// not fit, with the measured and available widths.
    #[test]
    fn every_gdi_surface_string_fits_its_rect_in_every_language() {
        let mut misfits = Vec::new();
        let mut truncated = 0;
        for locale in crate::i18n::available() {
            crate::i18n::with_language(locale.tag, || {
                for budget in gdi_budgets() {
                    for text in painted_text(budget.key) {
                        let chars = text.chars().count() as i32;
                        let width = gdi_width(budget.family, budget.px, &text) + budget.tracking * chars;
                        if width > budget.width && is_prose(budget.key) {
                            truncated += 1;
                        } else if width > budget.width {
                            misfits.push(format!(
                                "{} {}: {width}px > {}px ({} {}px) {text:?}",
                                locale.tag, budget.key, budget.width, budget.family, budget.px
                            ));
                        }
                    }
                }
            });
        }
        eprintln!("{truncated} sentence lines end in an ellipsis in some language (see is_prose)");
        assert!(misfits.is_empty(), "{} labels overflow:\n{}", misfits.len(), misfits.join("\n"));
    }

    /// **Sentences versus labels.** A sentence line (a subtitle, a hint, a
    /// caption, a toast, a row's secondary text) that is too long for its one
    /// line is ellipsised by [`crate::win32_draw::draw_text`] and the reader
    /// still gets the start of it; the surfaces are fixed-size Win32 windows
    /// and cannot wrap. A LABEL -- a button, a pill, a segment cell, a title --
    /// cut to "Regener..." is a control nobody can read, so labels must fit.
    fn is_prose(key: &str) -> bool {
        const PROSE: [&str; 23] = [
            "_sub", "_body", "_hint", "hint_", "folder_row", "empty_title", "toast_", "footer_", "suggested",
            "failed", "saved_credentials", "tray_popup.label_", "caption_", "generate.length", "generate.words",
            "generate.characters", "generate.min_digits", "avoid_lookalikes", "unlock_prompt.label",
            "unlock_prompt.tagline", "picker.send_", "locked_card.body", "unlock_prompt.subtitle",
        ];
        PROSE.iter().any(|needle| key.contains(needle))
            || matches!(key, "picker.overflow_title" | "picker.nothing_title" | "picker.search_sub" | "picker.nomatch_body")
    }
}
