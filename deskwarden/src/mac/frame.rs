//! What a window without a title bar has to do itself, on Linux: its three
//! buttons, the edges that resize it, and a line around it, for desktops give
//! such a window no shadow. `look::title_bar` moves it.

use deskwarden_ui::kit::tokens::palette;
use deskwarden_ui::vault_window::top_bar::{captions, TopBarAction, CAPTION};
use eframe::egui::viewport::ResizeDirection;
use eframe::egui::{self, pos2, Color32, Context, CornerRadius, CursorIcon, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, ViewportCommand};

/// How wide the three buttons are, which the top bar leaves free for them.
pub const BUTTONS: f32 = CAPTION.x * 3.0;

/// How far in from an edge the window can be taken hold of, and from a corner.
const EDGE: f32 = 6.0;
const CORNER: f32 = 14.0;

/// Draws all of it over the window, whatever else is open in it, so that it
/// can always be closed. The Fill panel has only the line: it is as large as
/// what is in it, and goes with Esc.
///
/// `opening` is while the navy splash is up.
pub fn draw(ctx: &Context, panel: bool, opening: bool) {
    let (window, maximized, fullscreen) =
        ctx.input(|i| (i.viewport_rect(), i.viewport().maximized == Some(true), i.viewport().fullscreen == Some(true)));
    let over = |name: &str, at: Pos2, order: Order| egui::Area::new(Id::new(("frame", name))).order(order).fixed_pos(at).movable(false).constrain(false);
    if !maximized && !fullscreen {
        let line = Stroke::new(1.0, palette(ctx).text_ghost.gamma_multiply(0.6));
        let layer = egui::LayerId::new(Order::Foreground, Id::new("frame-line"));
        ctx.layer_painter(layer).rect_stroke(window, CornerRadius::ZERO, line, StrokeKind::Inside);
    }
    if panel {
        return;
    }
    over("buttons", pos2(window.right() - BUTTONS, window.top()), Order::Tooltip).show(ctx, |ui| {
        ui.set_clip_rect(window);
        let ink = if opening { Color32::from_white_alpha(190) } else { palette(ctx).text_icon };
        let action = captions(ui, window.right_top(), ink, maximized);
        ctx.send_viewport_cmd(match action {
            TopBarAction::Minimize => ViewportCommand::Minimized(true),
            TopBarAction::ToggleMaximize => ViewportCommand::Maximized(!maximized),
            // Asked of the window as the desktop would, which may only hide it.
            TopBarAction::Close => ViewportCommand::Close,
            TopBarAction::None | TopBarAction::Sync => return,
        });
    });
    if maximized || fullscreen {
        return;
    }
    over("edges", window.min, Order::Tooltip).show(ctx, |ui| {
        ui.set_clip_rect(window);
        for (at, (rect, direction, cursor)) in edges(window).into_iter().enumerate() {
            let held = ui.interact(rect, Id::new(("frame-edge", at)), Sense::drag());
            if held.hovered() || held.dragged() {
                ctx.set_cursor_icon(cursor);
            }
            if held.drag_started() {
                hand_over(ctx, ViewportCommand::BeginResize(direction));
            }
        }
    });
}

/// Has the desktop move or resize the window with the button that is down.
pub fn hand_over(ctx: &Context, what: ViewportCommand) {
    ctx.send_viewport_cmd(what);
    ctx.data_mut(|d| d.insert_temp(handed_over(), true));
}

fn handed_over() -> Id {
    Id::new("frame-handed-over")
}

/// From then on a Linux desktop keeps the pointer to itself, the button coming
/// up included, and the next press would be taken for the same one. So it is
/// let go of here. Before each frame.
pub fn let_go(ctx: &Context, input: &mut egui::RawInput) {
    if !crate::ON_LINUX || !ctx.data_mut(|d| d.remove_temp::<bool>(handed_over())).unwrap_or_default() {
        return;
    }
    let button = |pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: input.modifiers };
    input.events.insert(0, button(ctx.input(|i| i.pointer.latest_pos()).unwrap_or_default()));
}

/// The four corners and the four edges between them, none over another.
fn edges(window: Rect) -> [(Rect, ResizeDirection, CursorIcon); 8] {
    use {CursorIcon as Cursor, ResizeDirection as To};
    let Rect { min, max } = window;
    let zone = |left, top, right, bottom| Rect::from_min_max(pos2(left, top), pos2(right, bottom));
    [
        (zone(min.x, min.y, min.x + CORNER, min.y + CORNER), To::NorthWest, Cursor::ResizeNorthWest),
        (zone(max.x - EDGE, min.y, max.x, min.y + EDGE), To::NorthEast, Cursor::ResizeNorthEast),
        (zone(min.x, max.y - CORNER, min.x + CORNER, max.y), To::SouthWest, Cursor::ResizeSouthWest),
        (zone(max.x - CORNER, max.y - CORNER, max.x, max.y), To::SouthEast, Cursor::ResizeSouthEast),
        // The buttons are there, and a press in the corner of the screen is
        // meant for the last of them: only a thin line above them resizes.
        (zone(min.x + CORNER, min.y, max.x - EDGE, min.y + EDGE / 2.0), To::North, Cursor::ResizeNorth),
        (zone(min.x + CORNER, max.y - EDGE, max.x - CORNER, max.y), To::South, Cursor::ResizeSouth),
        (zone(min.x, min.y + CORNER, min.x + EDGE, max.y - CORNER), To::West, Cursor::ResizeWest),
        (zone(max.x - EDGE, min.y + EDGE, max.x, max.y - CORNER), To::East, Cursor::ResizeEast),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn every_edge_resizes_its_own_way() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 620.0));
        let zones = edges(window);
        let at = |x: f32, y: f32| {
            let hit: Vec<_> = zones.iter().filter(|(rect, ..)| rect.contains(pos2(x, y))).map(|(_, to, _)| *to).collect();
            assert!(hit.len() < 2, "{x} {y} is in {hit:?}");
            hit.first().copied()
        };
        use ResizeDirection as To;
        for (x, y, wanted) in [
            (1.0, 1.0, To::NorthWest),
            (959.0, 1.0, To::NorthEast),
            (1.0, 619.0, To::SouthWest),
            (959.0, 619.0, To::SouthEast),
            (480.0, 1.0, To::North),
            (480.0, 618.0, To::South),
            (2.0, 300.0, To::West),
            (958.0, 300.0, To::East),
        ] {
            assert_eq!(at(x, y), Some(wanted));
        }
        assert_eq!(at(480.0, 300.0), None);
        assert_eq!(at(960.0 - CAPTION.x / 2.0, CAPTION.y / 2.0), None, "the close button is under an edge");
    }

    /// What a press at `at` asks of a window that is `maximized`.
    fn pressed(at: Pos2, maximized: bool, panel: bool) -> Vec<ViewportCommand> {
        let ctx = Context::default();
        let mut asked = Vec::new();
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        for events in [vec![], vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]] {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960.0, 620.0))),
                events,
                ..Default::default()
            };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(maximized);
            let mut out = ctx.run_ui(input, |ui| draw(ui.ctx(), panel, false));
            asked.append(&mut out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default());
        }
        asked
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_button_the_desktop_took_over_is_let_go_of() {
        let ctx = Context::default();
        let button = egui::Event::PointerButton { pos: pos2(5.0, 5.0), button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        let frame = |events| {
            let mut input = egui::RawInput { events, ..Default::default() };
            let_go(&ctx, &mut input);
            let mut down = false;
            let _ = ctx.run_ui(input, |ui| down = ui.input(|i| i.pointer.primary_down()));
            down
        };
        assert!(frame(vec![button]) && frame(vec![]));
        hand_over(&ctx, ViewportCommand::StartDrag);
        assert!(!frame(vec![]));
    }

    #[test]
    fn the_three_buttons_ask_the_window() {
        let button = |nth: f32| pos2(960.0 - CAPTION.x * (nth + 0.5), CAPTION.y / 2.0);
        assert_eq!(pressed(button(0.0), false, false), [ViewportCommand::Close]);
        assert_eq!(pressed(button(1.0), false, false), [ViewportCommand::Maximized(true)]);
        assert_eq!(pressed(button(1.0), true, false), [ViewportCommand::Maximized(false)]);
        assert_eq!(pressed(button(2.0), false, false), [ViewportCommand::Minimized(true)]);
        assert_eq!(pressed(button(0.0), false, true), [], "the panel has none");
        // Its very corner closes a window that fills the screen.
        assert_eq!(pressed(pos2(959.0, 1.0), true, false), [ViewportCommand::Close]);
    }
}
