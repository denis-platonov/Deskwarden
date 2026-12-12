//! **Antialiased shapes for the bare-Win32 cards, drawn by tiny-skia.**
//!
//! # Why this file exists
//!
//! GDI never antialiases: a `RoundRect`, an `Ellipse`, a `LineTo` pen stroke all
//! land on whole pixels, so every rounded rectangle, ring, check, arrow and
//! close mark on a card showed a stair. "Glyphs are particularly ugly." The
//! cards keep their ordinary windows, child controls, focus and keyboard
//! handling, and keep GDI **for text** (ClearType, the bundled faces, the
//! Cyrillic font-link); what moves here is every NON-TEXT shape.
//!
//! # tiny-skia, and no new dependency
//!
//! `resvg` already links `tiny-skia` for the favicon rasteriser, so this adds no
//! crate and touches no `Cargo.toml`. Direct2D and GDI+ would also smooth
//! shapes and were measured at 53.85 MB against a plain GDI window's 1.79 MB;
//! tiny-skia is pure CPU, and a [`Canvas`] lives only for the length of one
//! shape's paint call.
//!
//! # How a shape reaches the card
//!
//! [`paint`] copies the `bounds` rectangle of the destination DC into a 32 bpp
//! DIB section, wraps the pixels in a [`Canvas`] (a `tiny_skia::Pixmap`, opaque
//! because the destination is), lets the caller draw any number of shapes into
//! it, converts back and blits the rectangle home. Because the soft edge is
//! mixed with what is **really under it**, a shape works on a window DC and a
//! memory DC alike, over any background, and the card's own double-buffering
//! and background fills are untouched. Text is drawn by GDI afterwards, exactly
//! where it was before.
//!
//! # Coordinates
//!
//! Everything is DEVICE pixels as `f32`, in the DC's own coordinates; the
//! canvas translates them. A pixel `(x, y)` covers `[x, x + 1) x [y, y + 1)`,
//! so a line meant to run through the middle of pixel 10 is at `10.5`.
//!
//! # Handles
//!
//! One memory DC and one DIB section per [`paint`] call, both deleted on every
//! path out: this runs in the daemon's repaint path, and a leaked handle there
//! exhausts the table.

use resvg::tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, SRCCOPY,
};

/// A cubic's control-point distance for a quarter circle, as a fraction of the
/// radius.
const KAPPA: f32 = 0.552_284_8;

/// The pixels of a rectangle of a DC, and the shapes drawn over them.
pub struct Canvas {
    pixmap: Pixmap,
    /// The DC coordinate of the pixmap's top left.
    origin: (f32, f32),
}

fn channels(c: COLORREF) -> [u8; 3] {
    [(c.0 & 0xff) as u8, ((c.0 >> 8) & 0xff) as u8, ((c.0 >> 16) & 0xff) as u8]
}

fn ink(c: COLORREF) -> Paint<'static> {
    let [r, g, b] = channels(c);
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    paint.anti_alias = true;
    paint
}

/// A rounded rectangle's outline, corners of radius `r` (clamped to what fits),
/// as a closed path. `None` for an empty or inverted rectangle.
fn rounded_path(l: f32, t: f32, r: f32, b: f32, radius: f32) -> Option<Path> {
    let (w, h) = (r - l, b - t);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let rad = radius.clamp(0.0, w.min(h) / 2.0);
    if rad <= 0.0 {
        return Some(PathBuilder::from_rect(Rect::from_ltrb(l, t, r, b)?));
    }
    let k = rad * KAPPA;
    let mut pb = PathBuilder::new();
    pb.move_to(l + rad, t);
    pb.line_to(r - rad, t);
    pb.cubic_to(r - rad + k, t, r, t + rad - k, r, t + rad);
    pb.line_to(r, b - rad);
    pb.cubic_to(r, b - rad + k, r - rad + k, b, r - rad, b);
    pb.line_to(l + rad, b);
    pb.cubic_to(l + rad - k, b, l, b - rad + k, l, b - rad);
    pb.line_to(l, t + rad);
    pb.cubic_to(l, t + rad - k, l + rad - k, t, l + rad, t);
    pb.close();
    pb.finish()
}

/// The path through `points`, closed or open. `None` for fewer than two.
fn line_path(points: &[(f32, f32)], closed: bool) -> Option<Path> {
    if points.len() < 2 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for p in &points[1..] {
        pb.line_to(p.0, p.1);
    }
    if closed {
        pb.close();
    }
    pb.finish()
}

impl Canvas {
    /// A canvas of `w` x `h` pixels filled with `background`, whose top left is
    /// the DC point `origin`. `None` if the size is empty or unallocatable.
    pub fn new(w: i32, h: i32, origin: (i32, i32), background: COLORREF) -> Option<Canvas> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut pixmap = Pixmap::new(w as u32, h as u32)?;
        let [r, g, b] = channels(background);
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(r, g, b, 255));
        Some(Canvas { pixmap, origin: (origin.0 as f32, origin.1 as f32) })
    }

    /// A canvas over `pixels` (`0x00RRGGBB`, `w` x `h`, a DIB's own layout).
    fn from_dib(pixels: &[u32], w: i32, h: i32, origin: (i32, i32)) -> Option<Canvas> {
        let mut canvas = Canvas::new(w, h, origin, COLORREF(0))?;
        if pixels.len() < (w * h) as usize {
            return None;
        }
        for (dst, src) in canvas.pixmap.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
            dst[0] = (src >> 16) as u8;
            dst[1] = (src >> 8) as u8;
            dst[2] = *src as u8;
            dst[3] = 255;
        }
        Some(canvas)
    }

    /// The canvas written back as `0x00RRGGBB`.
    fn write_dib(&self, pixels: &mut [u32]) {
        for (dst, src) in pixels.iter_mut().zip(self.pixmap.data().as_chunks::<4>().0) {
            *dst = (u32::from(src[0]) << 16) | (u32::from(src[1]) << 8) | u32::from(src[2]);
        }
    }

    /// The colour of the pixel at `(x, y)` of the canvas, as `[r, g, b]`.
    pub fn pixel(&self, x: i32, y: i32) -> [u8; 3] {
        let (w, h) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        if x < 0 || y < 0 || x >= w || y >= h {
            return [0, 0, 0];
        }
        let at = ((y * w + x) * 4) as usize;
        let d = self.pixmap.data();
        [d[at], d[at + 1], d[at + 2]]
    }

    /// The canvas's width and height in pixels.
    pub fn size(&self) -> (i32, i32) {
        (self.pixmap.width() as i32, self.pixmap.height() as i32)
    }

    fn transform(&self) -> Transform {
        Transform::from_translate(-self.origin.0, -self.origin.1)
    }

    fn fill(&mut self, path: &Path, colour: COLORREF, rule: FillRule) {
        let transform = self.transform();
        self.pixmap.fill_path(path, &ink(colour), rule, transform, None);
    }

    fn stroke(&mut self, path: &Path, width: f32, colour: COLORREF) {
        let stroke = Stroke {
            width: width.max(0.1),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let transform = self.transform();
        self.pixmap.stroke_path(path, &ink(colour), &stroke, transform, None);
    }

    /// A rectangle on whole pixels, `colour`, no soft edge.
    pub fn fill_rect(&mut self, l: f32, t: f32, r: f32, b: f32, colour: COLORREF) {
        if let Some(path) = rounded_path(l, t, r, b, 0.0) {
            self.fill(&path, colour, FillRule::Winding);
        }
    }

    /// **A rounded rectangle** `[l, r) x [t, b)` with corners of `radius`:
    /// `fill` inside, and `edge` -- `(colour, width)` -- drawn just INSIDE the
    /// outline. A disc is a square with `radius = side / 2`.
    pub fn round_rect(
        &mut self,
        (l, t, r, b): (f32, f32, f32, f32),
        radius: f32,
        fill: COLORREF,
        edge: Option<(COLORREF, f32)>,
    ) {
        let Some(outer) = rounded_path(l, t, r, b, radius) else { return };
        match edge {
            Some((colour, width)) => {
                self.fill(&outer, colour, FillRule::Winding);
                let w = width.max(0.0);
                if let Some(inner) = rounded_path(l + w, t + w, r - w, b - w, (radius - w).max(0.0)) {
                    self.fill(&inner, fill, FillRule::Winding);
                }
            }
            None => self.fill(&outer, fill, FillRule::Winding),
        }
    }

    /// **Only the outline** of a rounded rectangle: `colour`, `width` thick,
    /// inside the outline, the interior left exactly as it was. A focus ring.
    pub fn round_ring(&mut self, (l, t, r, b): (f32, f32, f32, f32), radius: f32, colour: COLORREF, width: f32) {
        let Some(outer) = rounded_path(l, t, r, b, radius) else { return };
        let w = width.max(0.0);
        let Some(inner) = rounded_path(l + w, t + w, r - w, b - w, (radius - w).max(0.0)) else {
            self.fill(&outer, colour, FillRule::Winding);
            return;
        };
        let mut pb = PathBuilder::new();
        pb.push_path(&outer);
        pb.push_path(&inner);
        if let Some(ring) = pb.finish() {
            self.fill(&ring, colour, FillRule::EvenOdd);
        }
    }

    /// A disc centred on `(cx, cy)`: `fill` inside, `edge` inside the outline.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, fill: COLORREF, edge: Option<(COLORREF, f32)>) {
        self.round_rect((cx - r, cy - r, cx + r, cy + r), r, fill, edge);
    }

    /// A ring whose stroke is CENTRED on radius `r`: a lens, a dot's outline.
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, colour: COLORREF) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
            self.stroke(&path, width, colour);
        }
    }

    /// A solid disc with no edge, centred on `(cx, cy)`.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, colour: COLORREF) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
            self.fill(&path, colour, FillRule::Winding);
        }
    }

    /// A line through `points`, `width` thick, with the round caps and joins
    /// the design's `stroke-linecap: round` asks for. `closed` joins the last
    /// point back to the first.
    pub fn polyline(&mut self, points: &[(f32, f32)], closed: bool, width: f32, colour: COLORREF) {
        if let Some(path) = line_path(points, closed) {
            self.stroke(&path, width, colour);
        }
    }

    /// An arc of the circle of radius `r` about `(cx, cy)`, from `start` through
    /// `sweep` DEGREES (screen angles: y grows downward, so a positive sweep
    /// runs clockwise), as a stroked line. Returns the arc's points so a caller
    /// can hang an arrowhead on the free end.
    pub fn arc(&mut self, (cx, cy): (f32, f32), r: f32, start: f32, sweep: f32, width: f32, colour: COLORREF) -> Vec<(f32, f32)> {
        let steps = ((sweep.abs() / 4.0).ceil() as usize).max(2);
        let points: Vec<(f32, f32)> = (0..=steps)
            .map(|i| {
                let a = (start + sweep * i as f32 / steps as f32).to_radians();
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        self.polyline(&points, false, width, colour);
        points
    }

    /// A filled polygon. `grow` strokes the outline with the same colour at that
    /// width, so two polygons that share an edge overlap by half of it and leave
    /// no seam of background between them.
    pub fn polygon(&mut self, points: &[(f32, f32)], colour: COLORREF, grow: f32) {
        if let Some(path) = line_path(points, true) {
            self.fill(&path, colour, FillRule::Winding);
            if grow > 0.0 {
                self.stroke(&path, grow, colour);
            }
        }
    }

    /// **The design's own glyph**: the 24 x 24 SVG path data `d` (the same
    /// strings `crate::kit::icon::glyph` hands the egui kit) stroked `width`
    /// DEVICE pixels wide, fitted and centred in `(l, t, r, b)`.
    pub fn icon(&mut self, (l, t, r, b): (f32, f32, f32, f32), d: &str, width: f32, colour: COLORREF) {
        let Ok(paths) = crate::kit::icon::parse(d) else { return };
        let scale = ((r - l) / 24.0).min((b - t) / 24.0);
        let (ox, oy) = ((l + r) / 2.0 - 12.0 * scale, (t + b) / 2.0 - 12.0 * scale);
        for sub in paths {
            let points: Vec<(f32, f32)> = sub.points.iter().map(|p| (ox + p.x * scale, oy + p.y * scale)).collect();
            self.polyline(&points, sub.closed, width, colour);
        }
    }
}

/// Runs `draw` over the `bounds` rectangle of `hdc`: the destination is copied
/// into a DIB section, wrapped in a [`Canvas`], drawn on, and copied back.
/// `false` if the DC refused any step, in which case nothing was changed.
pub fn paint(hdc: HDC, bounds: RECT, draw: impl FnOnce(&mut Canvas)) -> bool {
    let (w, h) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
    if w <= 0 || h <= 0 {
        return true;
    }
    unsafe {
        let mem = CreateCompatibleDC(hdc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut done = false;
        if let Ok(dib) = dib {
            if !bits.is_null() && !mem.is_invalid() {
                let old = SelectObject(mem, dib);
                if BitBlt(mem, 0, 0, w, h, hdc, bounds.left, bounds.top, SRCCOPY).is_ok() {
                    let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                    if let Some(mut canvas) = Canvas::from_dib(pixels, w, h, (bounds.left, bounds.top)) {
                        draw(&mut canvas);
                        canvas.write_dib(pixels);
                        done = BitBlt(hdc, bounds.left, bounds.top, w, h, mem, 0, 0, SRCCOPY).is_ok();
                    }
                }
                SelectObject(mem, old);
            }
            let _ = DeleteObject(dib);
        }
        if !mem.is_invalid() {
            let _ = DeleteDC(mem);
        }
        done
    }
}

/// The smallest integer rectangle holding `points`, `pad` pixels bigger on
/// every side: the `bounds` for a [`paint`] of a stroked line.
pub fn bounds_of(points: &[(f32, f32)], pad: f32) -> RECT {
    let mut it = points.iter();
    let Some(&(x0, y0)) = it.next() else { return RECT::default() };
    let (mut l, mut t, mut r, mut b) = (x0, y0, x0, y0);
    for &(x, y) in it {
        l = l.min(x);
        t = t.min(y);
        r = r.max(x);
        b = b.max(y);
    }
    RECT {
        left: (l - pad).floor() as i32,
        top: (t - pad).floor() as i32,
        right: (r + pad).ceil() as i32,
        bottom: (b + pad).ceil() as i32,
    }
}

fn rect_f(rc: RECT) -> (f32, f32, f32, f32) {
    (rc.left as f32, rc.top as f32, rc.right as f32, rc.bottom as f32)
}

/// **An antialiased rounded rectangle** over `rc` (DEVICE pixels): `fill`
/// inside, `edge` -- `(colour, width)` -- drawn just inside the outline.
pub fn round_rect(hdc: HDC, rc: RECT, radius: i32, fill: COLORREF, edge: Option<(COLORREF, i32)>) {
    paint(hdc, rc, |c| {
        c.round_rect(
            rect_f(rc),
            radius.max(0) as f32,
            fill,
            edge.map(|(colour, width)| (colour, width.max(1) as f32)),
        );
    });
}

/// **An antialiased rounded outline**, the inside left alone: the focus ring.
pub fn round_ring(hdc: HDC, rc: RECT, radius: i32, colour: COLORREF, width: i32) {
    paint(hdc, rc, |c| c.round_ring(rect_f(rc), radius.max(0) as f32, colour, width.max(1) as f32));
}

/// **An antialiased disc** centred on `(cx, cy)`, radius `r` DEVICE pixels.
pub fn circle(hdc: HDC, cx: i32, cy: i32, r: i32, fill: COLORREF, edge: Option<(COLORREF, i32)>) {
    let r = r.max(0);
    round_rect(hdc, RECT { left: cx - r, top: cy - r, right: cx + r, bottom: cy + r }, r, fill, edge);
}

/// **An antialiased line** through `points`, `width` thick, round caps and
/// joins.
pub fn line(hdc: HDC, points: &[(f32, f32)], closed: bool, width: f32, colour: COLORREF) {
    paint(hdc, bounds_of(points, width + 2.0), |c| c.polyline(points, closed, width, colour));
}

/// **Several open lines in one pass**, each a run of points, `width` thick:
/// the strokes of a ✕ or a tick, one DIB round trip for all of them.
pub fn lines(hdc: HDC, runs: &[&[(f32, f32)]], width: f32, colour: COLORREF) {
    let all: Vec<(f32, f32)> = runs.iter().flat_map(|run| run.iter().copied()).collect();
    paint(hdc, bounds_of(&all, width + 2.0), |c| {
        for run in runs {
            c.polyline(run, false, width, colour);
        }
    });
}

/// **The design's glyph** `d` stroked `width` pixels wide into `rc`; see
/// [`Canvas::icon`].
pub fn icon(hdc: HDC, rc: RECT, d: &str, width: f32, colour: COLORREF) {
    let pad = (width + 2.0).ceil() as i32;
    let bounds = RECT { left: rc.left - pad, top: rc.top - pad, right: rc.right + pad, bottom: rc.bottom + pad };
    paint(hdc, bounds, |c| c.icon(rect_f(rc), d, width, colour));
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: COLORREF = COLORREF(0x00ff_ffff);
    const BLACK: COLORREF = COLORREF(0);
    const RED: COLORREF = COLORREF(0x0000_00ff);
    const BLUE: COLORREF = COLORREF(0x00ff_0000);

    fn canvas(w: i32, h: i32) -> Canvas {
        Canvas::new(w, h, (0, 0), WHITE).unwrap()
    }

    /// How far a pixel is from the background, 0 = untouched, 255 = black.
    fn ink_of(c: &Canvas, x: i32, y: i32) -> u32 {
        255 - u32::from(c.pixel(x, y)[0])
    }

    #[test]
    fn a_rounded_corner_is_antialiased_and_a_straight_edge_is_crisp() {
        let mut c = canvas(40, 30);
        c.round_rect((0.0, 0.0, 40.0, 30.0), 8.0, BLACK, None);
        // The straight left edge is a full column; the interior is solid.
        assert_eq!(ink_of(&c, 0, 15), 255);
        assert_eq!(ink_of(&c, 20, 15), 255);
        // Outside the arc is untouched.
        assert_eq!(ink_of(&c, 0, 0), 0);
        // Along the arc there are several distinct partial levels: smooth.
        let mut levels = std::collections::BTreeSet::new();
        for y in 0..8 {
            for x in 0..8 {
                let v = ink_of(&c, x, y);
                if v > 0 && v < 255 {
                    levels.insert(v);
                }
            }
        }
        assert!(levels.len() >= 3, "{} distinct levels along the arc", levels.len());
    }

    #[test]
    fn an_edge_is_drawn_inside_the_outline_and_blends_into_the_fill() {
        let mut c = canvas(40, 30);
        c.round_rect((0.0, 0.0, 40.0, 30.0), 8.0, BLUE, Some((RED, 1.0)));
        assert_eq!(c.pixel(0, 15), [255, 0, 0], "the outline pixel");
        assert_eq!(c.pixel(1, 15), [0, 0, 255], "the fill beside it");
        assert_eq!(c.pixel(20, 15), [0, 0, 255]);
    }

    #[test]
    fn a_ring_paints_only_the_outline_and_leaves_the_inside_alone() {
        let mut c = Canvas::new(40, 30, (0, 0), COLORREF(0x00ef_cdab)).unwrap();
        c.round_ring((0.0, 0.0, 40.0, 30.0), 8.0, RED, 2.0);
        assert_eq!(c.pixel(0, 15), [255, 0, 0], "the outline pixel");
        assert_eq!(c.pixel(1, 15), [255, 0, 0], "the second pixel of a 2 px ring");
        assert_eq!(c.pixel(2, 15), [0xab, 0xcd, 0xef], "inside the ring is what was there");
        assert_eq!(c.pixel(20, 15), [0xab, 0xcd, 0xef]);
        assert_eq!(c.pixel(0, 0), [0xab, 0xcd, 0xef], "outside the arc is untouched");
    }

    #[test]
    fn a_circle_is_symmetric_and_leaves_the_bounding_corner_alone() {
        let mut c = canvas(20, 20);
        c.circle(10.0, 10.0, 10.0, BLACK, None);
        assert_eq!(ink_of(&c, 10, 10), 255);
        assert_eq!(ink_of(&c, 0, 0), 0, "the bounding box's corner is outside the disc");
        for y in 0..20 {
            for x in 0..20 {
                // tiny-skia's coverage is supersampled, so mirror pixels agree
                // to within a few levels rather than exactly.
                let (a, b) = (c.pixel(x, y)[0], c.pixel(19 - x, 19 - y)[0]);
                assert!(a.abs_diff(b) <= 32, "({x}, {y}): {a} against {b}");
            }
        }
    }

    #[test]
    fn a_diagonal_stroke_is_antialiased_with_round_caps() {
        let mut c = canvas(30, 30);
        c.polyline(&[(5.0, 5.0), (25.0, 25.0)], false, 2.0, BLACK);
        let mut partial = 0;
        for y in 0..30 {
            for x in 0..30 {
                let v = ink_of(&c, x, y);
                if v > 0 && v < 255 {
                    partial += 1;
                }
            }
        }
        assert!(partial >= 40, "a diagonal has a soft edge all along it ({partial} partial pixels)");
        assert!(ink_of(&c, 15, 15) > 200, "the middle of the stroke is solid");
        // The round cap reaches half a stroke past the end point.
        assert!(ink_of(&c, 4, 4) > 0, "the cap runs past the end");
        assert_eq!(ink_of(&c, 29, 0), 0);
    }

    #[test]
    fn two_polygons_sharing_an_edge_leave_no_seam() {
        let mut c = canvas(20, 20);
        // A diagonal seam, so the shared edge cuts pixels in two.
        c.polygon(&[(0.0, 0.0), (20.0, 0.0), (0.0, 20.0)], BLACK, 0.8);
        c.polygon(&[(20.0, 0.0), (20.0, 20.0), (0.0, 20.0)], BLACK, 0.8);
        for i in 0..20 {
            assert!(ink_of(&c, i, 19 - i) > 230, "pixel ({i}, {}) is a seam", 19 - i);
        }
    }

    #[test]
    fn the_designs_icon_paths_are_stroked_into_a_box() {
        let mut c = canvas(24, 24);
        c.icon((0.0, 0.0, 24.0, 24.0), crate::kit::icon::glyph::CLOSE, 2.0, BLACK);
        // M18 6 6 18 and M6 6l12 12: both diagonals cross at the centre.
        assert!(ink_of(&c, 12, 12) > 200);
        assert!(ink_of(&c, 8, 8) > 200);
        assert!(ink_of(&c, 15, 8) > 200);
        assert_eq!(ink_of(&c, 12, 3), 0);
    }

    #[test]
    fn a_degenerate_shape_paints_nothing() {
        let mut c = canvas(4, 4);
        c.round_rect((0.0, 0.0, 0.0, 4.0), 2.0, BLACK, None);
        c.polyline(&[(1.0, 1.0)], false, 2.0, BLACK);
        c.polygon(&[], BLACK, 1.0);
        assert!((0..4).all(|y| (0..4).all(|x| ink_of(&c, x, y) == 0)));
        assert!(Canvas::new(0, 4, (0, 0), WHITE).is_none());
    }

    #[test]
    fn the_origin_translates_device_coordinates_into_the_canvas() {
        let mut c = Canvas::new(10, 10, (100, 50), WHITE).unwrap();
        c.fill_rect(102.0, 53.0, 104.0, 55.0, BLACK);
        assert_eq!(ink_of(&c, 2, 3), 255);
        assert_eq!(ink_of(&c, 3, 4), 255);
        assert_eq!(ink_of(&c, 1, 3), 0);
        assert_eq!(ink_of(&c, 4, 3), 0);
    }

    #[test]
    fn bounds_cover_the_points_and_the_padding() {
        let b = bounds_of(&[(10.5, 20.5), (30.2, 40.8)], 2.0);
        assert_eq!((b.left, b.top, b.right, b.bottom), (8, 18, 33, 43));
    }

    /// **No card draws a shape with GDI any more.** Every rounded rectangle,
    /// disc, stroke and polygon on the cards goes through this module; GDI is
    /// left with text, solid rectangles and the bitmaps it blits.
    #[test]
    fn no_card_paints_a_shape_with_gdi() {
        fn code(source: &str) -> String {
            let production = source.replace("\r\n", "\n");
            let production = production.split("#[cfg(test)]").next().unwrap().to_string();
            production
                .lines()
                .map(|l| match l.find("//") {
                    Some(at) => l[..at].to_string(),
                    None => l.to_string(),
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        let cut_marker_seen = include_str!("win32_draw.rs").contains("#[cfg(test)]");
        assert!(cut_marker_seen, "control: win32_draw.rs has no `#[cfg(test)]` cut marker");
        for (name, source) in [
            ("win32_draw", include_str!("win32_draw.rs")),
            ("panel_draw", include_str!("panel_draw.rs")),
            ("picker_prompt", include_str!("picker_prompt.rs")),
            ("prompt_card", include_str!("prompt_card.rs")),
            ("notice_card", include_str!("notice_card.rs")),
            ("save_login_card", include_str!("save_login_card.rs")),
            ("unlock_prompt", include_str!("unlock_prompt.rs")),
            ("generate_prompt", include_str!("generate_prompt.rs")),
            ("tray_popup", include_str!("tray_popup.rs")),
            ("card_shell", include_str!("card_shell.rs")),
        ] {
            let code = code(source);
            for api in ["RoundRect(", "Ellipse(", "Polygon(", "Polyline(", "CreatePen(", "LineTo(", "MoveToEx(", "Arc(", "Pie("] {
                assert!(!code.contains(api), "`{name}` draws with GDI's `{api}` again");
            }
        }
        // The shared painters route through this module.
        assert!(code(include_str!("win32_draw.rs")).contains("skia_paint::round_rect("));
        assert!(code(include_str!("panel_draw.rs")).contains("skia_paint::"));
    }

    /// Every GDI object `paint` makes is freed: one DIB, one memory DC.
    #[test]
    fn the_painter_frees_what_it_makes() {
        let source = include_str!("skia_paint.rs").replace("\r\n", "\n");
        let body = source
            .split("pub fn paint(")
            .nth(1)
            .unwrap()
            .split("/// The smallest integer rectangle")
            .next()
            .unwrap();
        assert_eq!(body.matches("CreateDIBSection(").count(), 1);
        assert_eq!(body.matches("CreateCompatibleDC(").count(), 1);
        assert!(body.contains("DeleteObject(dib)"));
        assert!(body.contains("DeleteDC(mem)"));
        assert!(body.contains("SelectObject(mem, old)"));
    }
}
