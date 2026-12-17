//! Finds the icons above in a frame's shape list, for tests that can no
//! longer look them up by a painted string because they paint none.
//!
//! Deliberately in this module: the identifying features are the vertex
//! counts and the dot radius declared right above, and a test in another
//! file that spelled them out again would keep passing against a retuned
//! shape it had stopped finding.

use super::*;

// The identifying features of the icons the probes look for. The kit draws
// them with the same counts; they live here, with the probes that read
// them, so a retuned shape the probes stopped finding fails a test.
/// Corners in the star's skeleton: five points and five valleys.
///
/// The skeleton is not the outline. Every one of these ten corners is
/// replaced by a rounding arc in [`star_outline`], so the path that reaches
/// the screen has [`STAR_VERTICES`] points and not ten.
const STAR_CORNERS: usize = 10;

/// Samples along each corner's rounding arc, endpoints included, so a corner
/// contributes `STAR_ROUND_SEGMENTS + 1` points.
///
/// Three. The arc it draws is about 1.5px long at the shipped size, and a
/// quadratic Bézier across 1.5px is already smooth at four samples; more of
/// them buy nothing a person can see and cost vertices in every frame the
/// detail pane is drawn in.
const STAR_ROUND_SEGMENTS: usize = 3;

/// Vertices in the star's outline: one rounding arc per [`STAR_CORNERS`].
///
/// **It was 10** -- one point per corner, back when the corners were sharp.
/// The number itself is this file's business; what is not is that it stays
/// distinct from every other closed path this crate strokes, because
/// [`icon_probe`] tells the marks apart by point count and nothing else.
/// [`no_two_drawn_icons_share_a_vertex_count`] is the live guard, which is
/// why the arithmetic is written out here rather than the answer.
const STAR_VERTICES: usize = STAR_CORNERS * (STAR_ROUND_SEGMENTS + 1);

/// Samples along the eye's upper lid.
const EYE_LID_SEGMENTS: usize = 12;

/// Vertices in the eye's almond outline: the upper lid sampled
/// `EYE_LID_SEGMENTS + 1` times, and the lower lid the `EYE_LID_SEGMENTS - 1`
/// times strictly between the two corners it shares with it.
const EYE_VERTICES: usize = EYE_LID_SEGMENTS * 2;

/// The kebab's dot radius. Also what tells its three circles apart from the
/// eye's pupil, which is deliberately a different size.
const KEBAB_DOT_RADIUS: f32 = 1.7;

/// Vertices in the envelope's body: a plain rectangle, stroked as a closed
/// path rather than emitted as an `egui::Shape::Rect` **so that
/// [`icon_probe`] can find it the way it finds every other mark in this
/// family** -- by point count. A `Rect` shape would be indistinguishable
/// from the strip's own white fill and every card behind it.
const ENVELOPE_VERTICES: usize = 4;

/// Vertices in the envelope's flap: the two top corners and the point the
/// fold meets in the middle.
///
/// Three, which is also the point count `icon_probe::stars` walks for a
/// star's fill triangles -- and it does not collide, because that probe
/// additionally requires a non-transparent `fill` and this path is stroked
/// with no fill at all. [`the_envelope_flap_is_not_findable_as_a_star_fill`]
/// is the live guard on that, not this comment.
const ENVELOPE_FLAP_VERTICES: usize = 3;

/// Vertices in the folder mark's single closed outline: the tab's two top
/// corners, the shoulder where the tab steps down onto the body, and the
/// body's three remaining corners.
///
/// **Six, and nothing else in this crate strokes a six-point closed path** --
/// the star is [`STAR_VERTICES`], the eye [`EYE_VERTICES`], the envelope's
/// two paths [`ENVELOPE_VERTICES`] and [`ENVELOPE_FLAP_VERTICES`], and no
/// module outside this file emits an `egui::Shape::Path` at all. That is what
/// lets [`icon_probe::folder_marks`] find this mark by point count the way
/// every other probe in that module finds its own, and `detail.rs`'s
/// `the_folder_mark_is_the_only_six_point_path_in_the_header` is the live
/// guard on it rather than this sentence.
const FOLDER_VERTICES: usize = 6;

/// Half the diagonal extent of the detail pane's close ✕, so its two arms
/// span 14.1x14.1 and the mark's ink covers 15.4x15.4 once
/// [`ICON_STROKE`] is on it.
///
/// **It was 5.5 -- an 11x11 cross, 12.3x12.3 of ink -- and that was the
/// strip's odd one out.** Reported as "also those icons are not same size
/// feels like", and measured rather than left at that: the other four marks
/// cover 15.4 to 19.3 on their long side, and this one covered 12.3. All five
/// allocate the same 34pt square, so nothing about the boxes or the hit
/// targets was wrong and no rect assertion could ever have seen it; the
/// difference was entirely in what got drawn inside them.
///
/// 7.05 is not a chosen number. It is what puts this mark's ink at exactly
/// the kebab's 15.4 -- the nearest neighbour in the set and the smallest mark
/// that was NOT reported -- so the target is read off the strip rather than
/// invented. It deliberately does not go all the way to the clock's 18.3: a ✕
/// reaches its corners diagonally, so a cross whose box matches a circle's
/// diameter reads as the bigger mark, and every icon set draws diagonal marks
/// inside the nominal for that reason. [`every_header_mark_is_drawn_at_the_
/// same_optical_size`] is the live band check.
///
/// **Deliberately none of the other three ✕ sizes in this app.** The vault
/// titlebar strokes a 9x9 close and [`close_glyph`] a 7x7 one, and
/// [`icon_probe::pane_close_marks`] tells them apart by extent alone -- so a
/// ✕ that matched either would report the titlebar's window-close as the
/// detail pane's, in every frame the whole window is painted in. Growing this
/// one moves it further from both, not nearer.
/// [`the_drawn_close_marks_do_not_share_an_extent`] is the live guard.
const PANE_CLOSE_ARM: f32 = 7.05;

/// The clock face of [`add_totp_button`], as a radius.
///
/// **Deliberately none of the other ring radii in this app.**
/// [`icon_probe::kebab_dots`] matches [`KEBAB_DOT_RADIUS`] and the eye's
/// pupil is [`EYE_PUPIL_RADIUS`]; both of those are walked out of the same
/// shape tree this mark is painted into, and a ring that shared a radius
/// with either would be counted as one of that family in every frame the
/// detail header is drawn in. [`the_drawn_circles_do_not_share_a_radius`] is
/// the live guard, and it is the reason this is 8.5 rather than a rounder
/// number that happened to collide.
///
/// The Preferences mark used to be a fourth radius in this list. It is a
/// mixer now and its handles are filled blocks, so it contributes no circle
/// at all -- see that test for why the shorter list is not a weaker one.
///
/// 8.5 also puts the face at 17px across, inside the 34px header button and
/// at the same optical extent as the star's 18 and the envelope's 18.
const CLOCK_RADIUS: f32 = 8.5;

/// Channel faders in the Preferences mark. **Three, and the mark is
/// vertical.**
///
/// It was two horizontal slider rows, on a density argument: the icons it
/// sits with are one- and two-mark shapes, and a third row would have made
/// this the busiest thing in the strip again. That argument was sound and it
/// has been overruled by the person it was made for, who asked for "vertical
/// with just cross bars like a DJ mixer" and, asked how many, answered
/// three.
///
/// Three is also what the metaphor needs once the mark turns vertical. Two
/// faders at different heights read as a comparison; three is the fewest
/// that reads as a *bank* of them, which is the whole of what a mixing desk
/// looks like. The density cost is paid back by the handles: a fader block
/// is a solid rectangle rather than a stroked ring, so three tracks and
/// three blocks are still only two kinds of mark, which is what
/// [`the_tune_icon_repeats_no_more_marks_than_the_kebab_beside_it`] actually
/// bounds.
const TUNE_FADERS: usize = 3;

/// Half the length of each fader's track, so each spans 16.7px inside the
/// 28px button and the mark stands 18.0px tall with its stroke -- the extent
/// the drawn-icon family shares.
const TUNE_TRACK_HALF_HEIGHT: f32 = 8.35;

/// Half the switcher chevron's width. Deliberately smaller than the gear's
/// 9px tip radius: this is a subordinate mark beside the avatar, not a control
/// competing with it.
///
/// At file scope rather than inside [`account_switcher_button`] so
/// [`icon_probe::chevrons`] can find the mark by the same two numbers that
/// draw it -- the vault titlebar strokes ✕ and — as line segments too, and a
/// probe that spelled these out again would go on finding the close glyph
/// after this shape was retuned out from under it.
const SWITCHER_CHEVRON_ARM: f32 = 4.0;

/// How far the switcher chevron's point drops below its two arms' ends.
const SWITCHER_CHEVRON_DROP: f32 = 2.6;

/// The chevron's stroke width, at file scope for the same reason as the two
/// above: `Shape::visual_bounding_rect` expands a line segment by half the
/// stroke at each end, so a probe matching on the raw arm and drop finds
/// nothing at all.
///
/// [`ICON_STROKE`] by definition rather than by coincidence: these two
/// controls sit next to each other in the same 28px strip.
const SWITCHER_CHEVRON_STROKE: f32 = ICON_STROKE;

/// The mock's `ic('share', 21, ...)`: the Share control's glyph box.
const SHARE_GLYPH: f32 = 21.0;

/// The head of the header's Share glyph: `r="3.7"` in the 24-unit box, at
/// [`SHARE_GLYPH`]. What `icon_probe::share_controls` finds the control by --
/// a ring radius nothing else in this crate strokes (the clock is 8.5, the
/// kebab's dots 1.7 and filled, the dialog's own 18-point glyph 2.8).
const SHARE_HEAD_RADIUS: f32 = 3.7 * SHARE_GLYPH / 24.0;

fn walk(shape: &egui::Shape, out: &mut Vec<Rect>, keep: &dyn Fn(&egui::Shape) -> bool) {
    if keep(shape) {
        out.push(shape.visual_bounding_rect());
    }
    if let egui::Shape::Vec(shapes) = shape {
        for shape in shapes {
            walk(shape, out, keep);
        }
    }
}

fn closed_paths(shape: &egui::Shape, vertices: usize) -> Vec<Rect> {
    let mut out = Vec::new();
    walk(shape, &mut out, &|s| {
        matches!(s, egui::Shape::Path(p) if p.closed && p.points.len() == vertices)
    });
    out
}

/// One favourite star: where it is, what colour it was stroked in, and
/// whether it is FILLED -- which is the whole visible difference between
/// a favourited item and one that is not.
#[derive(Debug, Clone, Copy)]
pub struct Star {
    pub rect: Rect,
    pub stroke: Color32,
    pub filled: bool,
}

/// The favourite stars this shape tree paints, in both states -- the
/// filled star carries the same outline the outlined one does, plus the
/// triangle fan that fills it (see `paint_star`).
///
/// **The fan is a `Shape::Mesh` and this used to look for three-point
/// filled paths.** It changed with the mark: a fan of separately
/// tessellated triangles laid a visible seam down every spoke, so
/// `paint_star` emits one mesh instead. A mesh is a *better* anchor than
/// the old triangles were -- nothing else in this crate paints one
/// (images do, but through `Shape::Image`), where a filled triangle was
/// close enough to the envelope's flap that
/// [`the_envelope_flap_is_not_findable_as_a_star_fill`] had to exist to
/// hold them apart.
pub fn stars(shape: &egui::Shape) -> Vec<Star> {
    let mut fills = Vec::new();
    walk(shape, &mut fills, &|s| matches!(s, egui::Shape::Mesh(_)));
    let mut strokes = Vec::new();
    walk_paths(shape, STAR_VERTICES, &mut strokes);
    strokes
        .into_iter()
        .map(|(rect, stroke)| Star {
            rect,
            stroke,
            filled: fills.iter().any(|t| rect.expand(1.0).contains_rect(*t)),
        })
        .collect()
}

fn walk_paths(shape: &egui::Shape, vertices: usize, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        egui::Shape::Path(p) if p.closed && p.points.len() == vertices => {
            let color = match p.stroke.color {
                egui::epaint::ColorMode::Solid(color) => color,
                // Nothing here paints a gradient stroke; if something
                // starts to, this should be looked at rather than
                // silently reported as transparent.
                egui::epaint::ColorMode::UV(_) => Color32::TRANSPARENT,
            };
            out.push((shape.visual_bounding_rect(), color));
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                walk_paths(shape, vertices, out);
            }
        }
        _ => {}
    }
}

/// The reveal eyes this shape tree paints, in both states -- the strike
/// is a separate segment, so the almond is found either way.
pub fn eyes(shape: &egui::Shape) -> Vec<Rect> {
    closed_paths(shape, EYE_VERTICES)
}

/// The "Send a record" envelopes this shape tree paints, each as the
/// union of its body and its flap, with the colour it was stroked in --
/// which is the only way `send_record_button`'s hover state is visible to
/// a test, since it paints no fill and no string.
///
/// **Found by its FLAP and not by its body.** A closed four-point path is
/// the least distinctive shape in this module -- anything that ever
/// strokes a quadrilateral becomes an envelope to a probe phrased over
/// [`ENVELOPE_VERTICES`] alone. The flap's three points plus a
/// transparent fill is the pair nothing else in this crate paints, so
/// that is the anchor; the body is then the one
/// [`ENVELOPE_VERTICES`]-point path enclosing it, and a flap with no body
/// around it is a probe that has stopped matching what
/// `send_record_button` draws, so it panics rather than reporting half a
/// mark -- exactly as [`chevrons`] and [`tune_icons`] do.
pub fn envelopes(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let mut flaps = Vec::new();
    walk_open_paths(shape, ENVELOPE_FLAP_VERTICES, &mut flaps);
    let mut bodies = Vec::new();
    walk_paths(shape, ENVELOPE_VERTICES, &mut bodies);
    flaps
        .into_iter()
        .map(|(flap, color)| {
            let body = bodies
                .iter()
                .find(|(b, _)| b.expand(1.0).contains_rect(flap))
                .unwrap_or_else(|| {
                    panic!(
                        "found an envelope flap at {flap:?} with no {ENVELOPE_VERTICES}\
                         -point body around it -- this probe has stopped matching what \
                         `send_record_button` draws"
                    )
                });
            (body.0.union(flap), color)
        })
        .collect()
}

/// The subtitle's folder mark, as its outline's bounding box and the
/// colour it was stroked in.
///
/// Matched on [`FOLDER_VERTICES`] alone, which is enough here in a way it
/// would not be for the envelope's four-point body: six is a point count
/// nothing else in this crate paints, and `detail.rs` guards that over a
/// whole rendered header rather than trusting the claim.
///
/// The colour is reported because it is the only way a test can see that
/// this mark rests at [`TEXT_FAINT`] -- it paints no fill and no string,
/// the same blindness [`envelopes`] was written around.
pub fn folder_marks(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let mut out = Vec::new();
    walk_open_paths(shape, FOLDER_VERTICES, &mut out);
    out
}

/// Like [`walk_paths`], but only closed paths that are **not filled** --
/// which is what keeps the envelope's flap clear of the star's fill
/// triangles, since those share its point count. See [`envelopes`].
fn walk_open_paths(shape: &egui::Shape, vertices: usize, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        egui::Shape::Path(p)
            if p.closed
                && p.points.len() == vertices
                && p.fill == Color32::TRANSPARENT =>
        {
            let color = match p.stroke.color {
                egui::epaint::ColorMode::Solid(color) => color,
                egui::epaint::ColorMode::UV(_) => Color32::TRANSPARENT,
            };
            out.push((shape.visual_bounding_rect(), color));
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                walk_open_paths(shape, vertices, out);
            }
        }
        _ => {}
    }
}

/// The detail pane's close ✕, as the union of its two arms, with the
/// colour it was stroked in.
///
/// **Matched on [`PANE_CLOSE_ARM`], and that is why that number is not
/// shared with the app's other two ✕ marks.** The vault titlebar strokes
/// a window-close in every frame this pane is painted in, and
/// [`line_segments`] finds it, the eye's strike and this identically. So
/// this probe measures the extent: only a segment whose bounding box is
/// the pane close's own diagonal is one of these.
///
/// The pairing is positional -- `close_pane_button` emits its two
/// segments back to back -- and an odd count is half a ✕, which is a
/// probe that has stopped matching rather than a mark worth reporting.
pub fn pane_close_marks(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let span = PANE_CLOSE_ARM * 2.0;
    let mut arms = Vec::new();
    walk_segments(shape, span, &mut arms);
    assert!(
        arms.len() % 2 == 0,
        "found {} pane-close arms, which is not a whole number of two-armed ✕ marks \
         -- this probe has stopped matching what `close_pane_button` draws",
        arms.len()
    );
    arms.chunks(2)
        .map(|pair| (pair[0].0.union(pair[1].0), pair[0].1))
        .collect()
}

fn walk_segments(shape: &egui::Shape, span: f32, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        egui::Shape::LineSegment { points, stroke } => {
            let rect = Rect::from_two_pos(points[0], points[1]);
            if (rect.width() - span).abs() < 0.01 && (rect.height() - span).abs() < 0.01 {
                out.push((rect, stroke.color));
            }
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                walk_segments(shape, span, out);
            }
        }
        _ => {}
    }
}

/// The "Add a one-time code" clock faces this shape tree paints, each as
/// its ring's bounding box and the colour it was stroked in -- which is
/// the only way `add_totp_button`'s hover state is visible to a test,
/// since it paints no fill and no string.
///
/// **Found by its FACE alone**, matched on [`CLOCK_RADIUS`], and that is
/// why that number is not shared with the app's other three ring radii:
/// this walks the same shape tree [`kebab_dots`], [`tune_icons`] and
/// [`eyes`] walk, and the detail header paints a kebab in every frame
/// this mark appears in. The hands are deliberately NOT part of the
/// identification -- they are axis-aligned segments, which the tune
/// icon's own lines and the titlebar's — also draw -- so retuning a hand
/// cannot make the control invisible here.
pub fn clocks(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let mut out = Vec::new();
    walk_rings(shape, CLOCK_RADIUS, &mut out);
    out
}

/// The header's Share controls (mock 6a), each as its head's ring and
/// the colour it was stroked in -- the only way `share_record_button` is
/// visible to a test, since it paints no fill and no string.
///
/// **Found by the HEAD**, at [`SHARE_HEAD_RADIUS`], for [`clocks`]'s
/// reason: a ring radius is a thing one mark owns, where the plus's two
/// short axis-aligned segments are the shape the clock's hands also are.
pub fn share_controls(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let mut out = Vec::new();
    walk_rings(shape, SHARE_HEAD_RADIUS, &mut out);
    out
}

/// The Preferences mixer marks this shape tree paints, each as the union
/// of its tracks, with the colour they were stroked in -- which is the
/// only way `tune_button`'s hover state is visible to a test, since the
/// mark paints no string.
///
/// **Found by its TRACKS**, which is the reverse of how the two-slider
/// version of this mark was found: that one was identified by its ring
/// knobs, on the same principle [`kebab_dots`] works by, and its lines
/// were deliberately excluded because a plain horizontal segment is a
/// shape the titlebar's own — close glyph also draws.
///
/// Turning the mark vertical inverts both halves of that. The handles
/// became filled rounded rectangles, which is the least distinctive
/// shape in this app -- every card, pill and badge is one -- while the
/// tracks became vertical segments of one exact length, which nothing
/// else here draws. [`walk_tracks`] carries the full argument.
/// [`TUNE_FADERS`] consecutive tracks are one mark.
///
/// An odd remainder means half an icon was found, which is a probe that
/// has stopped matching rather than a shape worth reporting -- so it
/// panics, exactly as [`chevrons`] does.
pub fn tune_icons(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let mut tracks = Vec::new();
    walk_tracks(shape, &mut tracks);
    assert!(
        tracks.len() % TUNE_FADERS == 0,
        "found {} mixer tracks, which is not a whole number of {TUNE_FADERS}-channel \
         marks -- this probe has stopped matching what `tune_button` draws",
        tracks.len()
    );
    tracks
        .chunks(TUNE_FADERS)
        .map(|channels| {
            let rect = channels.iter().fold(Rect::NOTHING, |a, (r, _)| a.union(*r));
            (rect, channels[0].1)
        })
        .collect()
}

/// One mixer channel's track: a VERTICAL line segment of exactly the
/// length [`tune_rows`] gives it.
///
/// **The track is the anchor and not the block**, which is the opposite
/// of how the knob-ringed version of this mark was found. A filled
/// rounded rectangle is the least distinctive shape this crate paints --
/// every card, pill and badge in the app is one -- so anchoring on the
/// blocks would have made this probe report a control surface wherever
/// three small rects happened to line up. A line segment whose bounding
/// box is exactly [`ICON_STROKE`] wide and the full track long is a
/// shape nothing else here draws: the app's other short segments are the
/// clock's hands (much shorter), the eye's strike, the switcher's
/// chevron and the ✕ marks (all diagonal, so none has a box this narrow).
fn walk_tracks(shape: &egui::Shape, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        egui::Shape::LineSegment { stroke, .. } => {
            let rect = shape.visual_bounding_rect();
            let long = TUNE_TRACK_HALF_HEIGHT * 2.0 + stroke.width;
            if (rect.width() - stroke.width).abs() < 0.01
                && (rect.height() - long).abs() < 0.01
            {
                out.push((rect, stroke.color));
            }
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                walk_tracks(shape, out);
            }
        }
        _ => {}
    }
}

/// Stroked circles at one radius. The mixer mark no longer paints any --
/// its handles are filled blocks -- but [`one_time_code_clocks`] still
/// finds its face this way.
fn walk_rings(shape: &egui::Shape, radius: f32, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        egui::Shape::Circle(c)
            if (c.radius - radius).abs() < 0.01 && c.stroke.width > 0.0 =>
        {
            out.push((shape.visual_bounding_rect(), c.stroke.color));
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                walk_rings(shape, radius, out);
            }
        }
        _ => {}
    }
}

/// The strikes through the eyes above -- the ONLY thing that tells the
/// revealed state from the masked one on screen, so without a way to see
/// it `eye_toggle` could ignore its argument entirely and look correct.
///
/// Every line segment, left to the caller to intersect with [`eyes`]:
/// keeping the geometry test at the call site is what stops this from
/// silently answering "yes" about some unrelated line drawn nearby.
pub fn line_segments(shape: &egui::Shape) -> Vec<Rect> {
    let mut out = Vec::new();
    walk(shape, &mut out, &|s| {
        matches!(s, egui::Shape::LineSegment { .. })
    });
    out
}

/// Every account-switcher chevron in a frame, each as the union of its
/// two strokes.
///
/// In this module, and matched on [`SWITCHER_CHEVRON_ARM`] and
/// [`SWITCHER_CHEVRON_DROP`] rather than on numbers written out again,
/// for the reason this module exists at all: the vault titlebar this
/// chevron lives in also strokes ✕ (two 9x9 arms) and — (one 9x0 bar) as
/// line segments, so a test over there that used
/// [`line_segments`] directly would find three marks and could not say
/// which was the switcher -- and one that spelled out 4.0 x 2.6 itself
/// would go on finding the close glyph after this shape was retuned.
///
/// The pairing is positional: `account_switcher_button` emits its two
/// segments back to back, so consecutive matching pairs are one chevron
/// each. An odd count means half a chevron was found, which is a probe
/// that has stopped matching rather than a shape worth reporting -- so it
/// panics rather than silently dropping it.
pub fn chevrons(shape: &egui::Shape) -> Vec<Rect> {
    let arms: Vec<Rect> = line_segments(shape)
        .into_iter()
        .filter(|r| {
            // `visual_bounding_rect` expands a segment by half the stroke
            // at each end, so the arm's box is one whole stroke wider and
            // taller than the arm.
            (r.width() - (SWITCHER_CHEVRON_ARM + SWITCHER_CHEVRON_STROKE)).abs() < 0.01
                && (r.height() - (SWITCHER_CHEVRON_DROP + SWITCHER_CHEVRON_STROKE)).abs()
                    < 0.01
        })
        .collect();
    assert!(
        arms.len().is_multiple_of(2),
        "found {} chevron arms, which is not a whole number of chevrons -- this probe \
         has stopped matching what `account_switcher_button` draws",
        arms.len()
    );
    arms.chunks(2).map(|pair| pair[0].union(pair[1])).collect()
}

/// The kebab's individual dots, each with the colour it was filled in --
/// which is how `armed` is visible to a test at all.
///
/// Three of them is one kebab; the count is left to the caller so "the
/// header paints exactly three" is an assertion a test can make rather
/// than one this helper hides.
pub fn kebab_dots(shape: &egui::Shape) -> Vec<(Rect, Color32)> {
    let mut out = Vec::new();
    collect_dots(shape, &mut out);
    out
}

fn collect_dots(shape: &egui::Shape, out: &mut Vec<(Rect, Color32)>) {
    match shape {
        egui::Shape::Circle(c) if (c.radius - KEBAB_DOT_RADIUS).abs() < 0.01 => {
            out.push((shape.visual_bounding_rect(), c.fill));
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_dots(shape, out);
            }
        }
        _ => {}
    }
}
