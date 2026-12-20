//! What this window adds to the shared look: a font for scripts the design's
//! own lack, the theme and text size from Settings, and the strip its title bar leaves.

use std::sync::Arc;

use deskwarden_core::look::{TextSize, ThemeChoice};
use deskwarden_ui::kit::{tips, tokens};
use deskwarden_ui::theme;
use eframe::egui::{self, FontData, Rect, Sense, Ui, ViewportCommand};

/// macOS's widest-covering font, for names in scripts the app's own lack.
const FALLBACK: &str = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf";

/// How tall the see-through title bar is: the close, minimise and zoom
/// buttons float over the top left of the window's own drawing.
pub const TITLE_BAR: f32 = 30.0;

/// The design's fonts and style, once per window.
pub fn apply(ctx: &egui::Context) {
    theme::apply(ctx);
    tips::use_command_key();
    deskwarden_ui::kit::splash::system_draws_caption();
    if let Ok(bytes) = std::fs::read(FALLBACK) {
        let mut fonts = theme::font_definitions_for(&[]);
        fonts.font_data.insert("fallback".into(), Arc::new(FontData::from_owned(bytes)));
        for faces in fonts.families.values_mut() {
            faces.push("fallback".into());
        }
        ctx.set_fonts(fonts);
    }
}

/// The theme Settings asks for; "System" is macOS's light or dark appearance.
/// Once a frame.
pub fn follow_theme(ctx: &egui::Context, choice: ThemeChoice) {
    let dark = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark);
    tokens::set_palette(ctx, tokens::Palette::of(choice, dark));
}

/// The smallest the window may be, in points at the text size in force.
pub const SMALLEST: egui::Vec2 = egui::vec2(960.0, 620.0);

/// Draws everything at `size` from the next frame on, and makes room for it in
/// a window that is now too small.
pub fn set_text_size(ctx: &egui::Context, size: TextSize) {
    let zoom = size.zoom_factor();
    if (ctx.zoom_factor() - zoom).abs() <= f32::EPSILON {
        return;
    }
    let now = ctx.content_rect().size() * (ctx.zoom_factor() / zoom);
    ctx.set_zoom_factor(zoom);
    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SMALLEST));
    if now.x < SMALLEST.x || now.y < SMALLEST.y {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(now.max(SMALLEST)));
    }
}

/// The strip along the top that moves the window, and zooms it on a double
/// click. Call it before whatever is drawn over it, so that keeps its clicks.
pub fn title_bar(ui: &Ui, full: Rect) {
    let strip = Rect::from_min_size(full.min, egui::vec2(full.width(), TITLE_BAR));
    let response = ui.interact(strip, ui.id().with("title-bar"), Sense::click_and_drag());
    if response.double_clicked() {
        let zoomed = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!zoomed));
    } else if response.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}
