//! A one-time code as it is shown: its digits in two groups, and the ring that
//! counts its seconds down.

use eframe::egui;

use crate::kit::tokens;
use crate::theme;

/// How full the TOTP track should be: the share of this card's own window
/// that is still to run, in `0.0..=1.0`.
///
/// **A pure function rather than the expression it replaced inside the paint
/// closure, for this file's standing reason** -- arithmetic reachable only
/// through an `egui` closure is arithmetic no test can call directly -- and
/// because the whole of the fix is the divisor. What stood here was
/// `seconds_left as f32 / 30.0`, with the 30 written in, which is right for
/// exactly the cards whose period is 30. On a 60-second card
/// (`totp_add::PERIOD_CHOICES` offers 60, and a saved `otpauth://` URI can
/// carry any `period=`) the bar reached zero with a full half of the code's
/// life still to run and then sat there, empty, under six digits that were
/// still perfectly good -- and the `clamp` is what made it sit rather than
/// visibly overflow, so the defect had no tell. This is the same bug 9276c7a
/// took out of the countdown text; the bar was the half of it left standing.
///
/// The period is NOT re-derived here and must not be: it arrives from
/// [`TotpState::Code`], written by the one site that reads it off the item's
/// seed. See that variant's doc.
///
/// `period.max(1)`, matching `totp_add::seconds_left_in_period`'s own guard
/// and for its reason: `crate::otpauth` refuses `period=0` at the parser, so
/// a zero can only come from a caller that made one up, and a full bar is a
/// better answer to that than an `inf` fraction (which `clamp` would flatten
/// to a full bar anyway, but by accident rather than on purpose -- and a NaN
/// from `0.0 / 0.0` would survive `clamp` and paint a rect of width NaN).
///
/// The `clamp` outlives the fix and is not redundant: `seconds_left` is a
/// separate wall-clock read from the one the period came from, and a
/// mid-session seed edit (30 -> 60 or back) can leave the two one frame out
/// of step. A fraction above one for a single frame is a bar drawn past the
/// end of its own track.
pub fn fraction(seconds_left: u8, period: u16) -> f32 {
    (f32::from(seconds_left) / f32::from(period.max(1))).clamp(0.0, 1.0)
}

/// A code split in two for reading: `123 456`, `1234 5678`; an odd length
/// puts the longer half second.
pub fn grouped_code(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() < 4 {
        return code.to_string();
    }
    let (a, b) = chars.split_at(chars.len() / 2);
    format!("{} {}", a.iter().collect::<String>(), b.iter().collect::<String>())
}

/// The ring's arc: from twelve o'clock, clockwise, `fraction` of the way
/// round a circle of `radius` about `centre`. Nothing for an empty ring.
pub fn ring_points(centre: egui::Pos2, radius: f32, fraction: f32) -> Vec<egui::Pos2> {
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction <= 0.0 {
        return Vec::new();
    }
    let steps = ((fraction * 64.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * fraction * k as f32 / steps as f32;
            centre + radius * egui::vec2(a.cos(), a.sin())
        })
        .collect()
}

/// Where the ring's centre and its number's corner go, for a ring wanted about
/// `centre`: the middle of what the digits paint on the middle of the ring.
/// A line box is no guide, having uneven room on every side of a digit, and
/// text lands on whole pixels, so the ring gives way by less than one.
///
/// `ink` is what this number paints and `zero` what a 0 does, both from their
/// galley's corner. The height is always the 0's, so that the number keeps
/// one baseline as it counts. Across, an odd width of ink centres on half a
/// pixel and an even one on a whole one; the ring stands between the two, a
/// quarter from either, and doesn't move with the seconds.
fn ring_places(centre: egui::Pos2, ink: egui::Rect, zero: egui::Rect, ppp: f32) -> (egui::Pos2, egui::Pos2) {
    let ring_x = ((centre.x * ppp).floor() + 0.25) / ppp;
    let text_x = ((ring_x - ink.center().x) * ppp).round() / ppp;
    let text_y = ((centre.y - zero.center().y) * ppp).round() / ppp;
    (egui::pos2(ring_x, text_y + zero.center().y), egui::pos2(text_x, text_y))
}

/// The ring about `centre`, 30 across, with the seconds left inside it.
pub fn paint_ring(ui: &egui::Ui, centre: egui::Pos2, seconds_left: u8, period: u16, ink: egui::Color32) {
    let p = tokens::palette(ui.ctx());
    let role = tokens::Role { size: 12.0, face: theme::BOLD, tracking_em: 0.0 };
    let set = |text: &str| ui.painter().layout_job(tokens::job(role, text, p.text_icon));
    let seconds = set(&seconds_left.to_string());
    let (centre, corner) = ring_places(centre, seconds.mesh_bounds, set("0").mesh_bounds, ui.pixels_per_point());
    ui.painter().circle_stroke(centre, 15.0, egui::Stroke::new(4.0, p.badge_bg));
    let points = ring_points(centre, 15.0, fraction(seconds_left, period));
    if points.len() >= 2 {
        ui.painter().add(egui::Shape::line(points, egui::Stroke::new(4.0, ink)));
    }
    ui.painter().galley(corner, seconds, p.text_icon);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::testing::ctx;
    use eframe::egui::{pos2, vec2, Event, Rect, Shape};

    /// Every second of a minute, at the scalings Windows offers and one
    /// between: the digits' own ink is on the ring's centre to within half a
    /// pixel, and the ring stays put while they count.
    #[test]
    fn the_seconds_stand_in_the_middle_of_their_ring() {
        for ppp in [1.0_f32, 1.1, 1.25, 1.5, 1.75, 2.0] {
            for at in [pos2(40.0, 40.0), pos2(40.4, 40.7)] {
                let ctx = ctx();
                ctx.set_pixels_per_point(ppp);
                let mut rings: Vec<egui::Pos2> = Vec::new();
                for left in 1..=60u8 {
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 200.0))),
                        events: Vec::<Event>::new(),
                        ..Default::default()
                    };
                    let out = ctx.run_ui(input, |ui| paint_ring(ui, at, left, 60, egui::Color32::BLUE));
                    let (mut ring, mut ink) = (None, None);
                    for clipped in &out.shapes {
                        match &clipped.shape {
                            Shape::Circle(c) => ring = Some(c.center),
                            Shape::Text(t) => {
                                // As the tessellator does it: the corner on a whole pixel.
                                let corner = (t.pos.to_vec2() * ppp).round() / ppp;
                                ink = Some(t.galley.mesh_bounds.translate(corner));
                            }
                            _ => {}
                        }
                    }
                    let (ring, ink) = (ring.expect("a ring"), ink.expect("its number"));
                    let off = (ink.center() - ring) * ppp;
                    assert!(off.x.abs() <= 0.3 && off.y.abs() <= 0.55, "{left} at {ppp}: {off:?} pixels off");
                    assert!((ring - at).length() * ppp < 1.0, "{left} at {ppp}: the ring moved to {ring:?}");
                    rings.push(ring);
                }
                assert!(rings.windows(2).all(|w| w[0] == w[1]), "the ring moves as it counts at {ppp}");
            }
        }
    }
}
