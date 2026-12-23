//! The window while a login is being chosen for another app: small, and over
//! that app. It is the one window there is, so what it was is put back when
//! the choosing ends, once nobody can see it change.

use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Pos2, Rect, Vec2, ViewportCommand};

use crate::look;

/// The most it takes, in points at the text size in force. It is no taller
/// than what is in it.
pub const SIZE: Vec2 = vec2(600.0, 680.0);
/// The least it takes, and the least the user can drag it to.
const LEAST: f32 = 200.0;
/// What macOS needs to put an app out of sight.
pub const HIDES_IN: Duration = Duration::from_millis(300);
/// Kept clear at the sides, and at the top for the menu bar.
const EDGE: Vec2 = vec2(8.0, 40.0);

/// Where the other app's window is, and the screen most of it is on. In
/// macOS's points, from the top left of the main screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub window: Rect,
    pub screen: Rect,
}

impl Place {
    /// Whether the other app has the screen to itself: its window goes from
    /// side to side and down to the bottom edge. The top may be kept clear
    /// for the camera.
    pub fn is_full_screen(&self) -> bool {
        let (window, screen) = (self.window, self.screen);
        let same = |a: f32, b: f32| (a - b).abs() < 1.0;
        same(window.left(), screen.left())
            && same(window.right(), screen.right())
            && same(window.bottom(), screen.bottom())
            && window.top() - screen.top() < EDGE.y
    }

    /// The top left of a panel of `size`: over the middle of the window, a
    /// little high, and all of it on the screen.
    fn over(&self, size: Vec2) -> Pos2 {
        let wanted = pos2(self.window.center().x - size.x / 2.0, self.window.top() + (self.window.height() - size.y) / 3.0);
        let first = self.screen.min + EDGE;
        let last = self.screen.max - size - vec2(EDGE.x, EDGE.x);
        // The top left wins on a screen too small for it.
        wanted.min(last).max(first)
    }
}

/// What the window was before it became the panel.
pub struct Panel {
    size: Vec2,
    /// It filled the screen, which a Linux desktop takes for its size until it
    /// is told otherwise.
    maximized: bool,
    at: Option<Pos2>,
    over: Option<Place>,
    tall: f32,
}

/// What the panel is asked to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    /// No place when it could not be told.
    pub over: Option<Place>,
    /// How tall what is in it is, once it has been drawn.
    pub tall: Option<f32>,
}

impl Wanted {
    fn tall(&self) -> f32 {
        self.tall.map_or(SIZE.y, |tall| tall.ceil().clamp(LEAST, SIZE.y))
    }
}

/// Makes the window the panel while one is `wanted`, as tall as it needs to
/// be, and puts it back after. `hidden` is when it was put out of
/// sight, if it was. Once a frame.
pub fn follow(held: &mut Option<Panel>, wanted: Option<Wanted>, hidden: Option<Instant>, ctx: &egui::Context) {
    let send = |command| ctx.send_viewport_cmd(command);
    // egui multiplies by the text size, and macOS's points know nothing of it.
    let zoom = ctx.zoom_factor();
    let put_over = |place: Place| {
        let at = place.over(SIZE * zoom);
        send(ViewportCommand::OuterPosition(pos2(at.x / zoom, at.y / zoom)));
    };
    match (held.as_mut(), wanted) {
        (None, Some(wanted)) => {
            let (inner, outer, full, maximized) = ctx.input(|i| {
                let view = i.viewport();
                (view.inner_rect, view.outer_rect, view.fullscreen == Some(true), crate::ON_LINUX && view.maximized == Some(true))
            });
            // It has a screen to itself, and nothing to be small over.
            if full {
                return;
            }
            let size = inner.map_or_else(|| ctx.content_rect().size(), |inner| inner.size());
            let tall = wanted.tall();
            if maximized {
                send(ViewportCommand::Maximized(false));
            }
            send(ViewportCommand::MinInnerSize(vec2(SIZE.x, LEAST)));
            send(ViewportCommand::InnerSize(vec2(SIZE.x, tall)));
            // Where one of the full size goes, so its top edge stays put
            // while it grows and shrinks.
            match (wanted.over, outer) {
                (Some(place), _) => put_over(place),
                (None, Some(outer)) => send(ViewportCommand::OuterPosition(outer.center() - SIZE / 2.0)),
                (None, None) => {}
            }
            *held = Some(Panel { size, maximized, at: outer.map(|outer| outer.min), over: wanted.over, tall });
        }
        // Asked again, over another window.
        (Some(panel), Some(wanted)) if panel.over != wanted.over => {
            panel.over = wanted.over;
            if let Some(place) = wanted.over {
                put_over(place);
            }
        }
        (Some(panel), Some(wanted)) if panel.tall != wanted.tall() => {
            panel.tall = wanted.tall();
            // macOS measures from the bottom, so the top is said again, where
            // the user may have dragged it to.
            let top = ctx.input(|i| i.viewport().outer_rect).map(|outer| outer.min);
            send(ViewportCommand::InnerSize(vec2(SIZE.x, panel.tall)));
            if let Some(top) = top {
                send(ViewportCommand::OuterPosition(top));
            }
        }
        (Some(panel), None) => {
            if let Some(left) = hidden.and_then(|at| HIDES_IN.checked_sub(at.elapsed())).filter(|left| !left.is_zero()) {
                ctx.request_repaint_after(left);
                return;
            }
            // What it is made smaller to later, if it fills the screen now.
            let size = if panel.maximized { panel.size * 0.85 } else { panel.size };
            send(ViewportCommand::InnerSize(size.max(look::SMALLEST)));
            if let Some(at) = panel.at {
                send(ViewportCommand::OuterPosition(at));
            }
            send(ViewportCommand::MinInnerSize(look::SMALLEST));
            if panel.maximized {
                send(ViewportCommand::Maximized(true));
            }
            *held = None;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(w, h))
    }

    #[test]
    fn a_window_with_the_screen_to_itself_is_told_from_a_large_one() {
        let screen = rect(-1512.0, 0.0, 1512.0, 982.0);
        let full = |window| Place { window, screen }.is_full_screen();
        assert!(full(screen));
        assert!(full(rect(-1512.0, 37.0, 1512.0, 945.0)), "below the camera");
        assert!(!full(rect(-1512.0, 37.0, 1512.0, 880.0)), "above the Dock");
        assert!(!full(rect(-756.0, 0.0, 756.0, 982.0)), "half of the screen");
    }

    #[test]
    fn the_panel_is_over_the_window_and_never_off_its_screen() {
        let size = vec2(600.0, 680.0);
        let main = rect(0.0, 0.0, 1440.0, 900.0);
        let over = |window, screen| Rect::from_min_size(Place { window, screen }.over(size), size);
        let middle = over(rect(200.0, 60.0, 1000.0, 800.0), main);
        assert_eq!(middle, rect(400.0, 100.0, 600.0, 680.0));
        // A second screen to the left and above.
        let left = rect(-1920.0, -200.0, 1920.0, 1080.0);
        for screen in [main, left] {
            for corner in [screen.min, screen.max - vec2(200.0, 100.0), pos2(screen.right() - 100.0, screen.top())] {
                let panel = over(Rect::from_min_size(corner, vec2(200.0, 100.0)), screen);
                assert!(screen.contains_rect(panel), "{panel:?} is not on {screen:?}");
                assert!(panel.top() >= screen.top() + 40.0, "under the menu bar");
            }
        }
        let small = rect(0.0, 0.0, 500.0, 500.0);
        assert_eq!(over(small, small).min, pos2(8.0, 40.0));
    }
}
