//! Organic wavy alternative underlines (`web/src/editor/wobble.ts`), alternative variant dots,
//! inline code pills (`web/styles/editor.css:347-356`), and tracked heading glyph painting
//! (`web/styles/editor.css:300-314`).

use std::f32::consts::TAU;

use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, WrappedLine, fill, point, px, size};

const KAPPA: f32 = 0.552_284_8;

/// FNV-1a + mulberry32 deterministic RNG matching `web/src/editor/wobble.ts:1-20`.
struct SeededRng {
    state: u32,
}

impl SeededRng {
    fn new(seed: &str) -> Self {
        let mut h: u32 = 0x811c_9dc5;
        for unit in seed.encode_utf16() {
            h ^= u32::from(unit);
            h = h.wrapping_mul(0x0100_0193);
        }
        Self { state: h }
    }

    fn next_f32(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64 / 4_294_967_296.0) as f32
    }
}

/// Paints an organic hand-drawn slightly wavy horizontal underline matching
/// `web/src/editor/wobble.ts:36-64` (`amp = 0.3`, `period = 100`, `tilt = 0.4`, `step = 6`).
pub(super) fn paint_wobble_underline(
    w: &mut Window,
    x0: f32,
    x1: f32,
    y: f32,
    seed: &str,
    stroke_w: f32,
    color: Hsla,
) {
    let length = x1 - x0;
    if !length.is_finite() || length <= 0.0 {
        return;
    }
    let mut rng = SeededRng::new(seed);
    let amp = 0.55_f32;
    let period = 100.0_f32;
    let tilt = 0.4_f32;
    let step = 6.0_f32;

    let main_amp = amp * (0.55 + rng.next_f32() * 0.25);
    let main_len = period * (0.8 + rng.next_f32() * 0.5);
    let main_phase = rng.next_f32() * TAU;
    let fine_amp = amp * (0.1 + rng.next_f32() * 0.1);
    let fine_len = main_len * (0.31 + rng.next_f32() * 0.12);
    let fine_phase = rng.next_f32() * TAU;
    let slope = (rng.next_f32() - 0.5) * tilt;

    let y_at = |x: f32| -> f32 {
        let along = x - x0;
        let wave = main_amp * ((along / main_len) * TAU + main_phase).sin()
            + fine_amp * ((along / fine_len) * TAU + fine_phase).sin();
        y + wave + slope * (along / length - 0.5)
    };

    let count = ((length / step).round() as usize).max(1);
    let mut pb = PathBuilder::stroke(px(stroke_w));
    pb.move_to(point(px(x0), px(y_at(x0))));
    for i in 1..=count {
        let x = if i == count {
            x1
        } else {
            x0 + (length * i as f32) / count as f32
        };
        pb.line_to(point(px(x), px(y_at(x))));
    }
    match pb.build() {
        Ok(path) => w.paint_path(path, color),
        Err(err) => eprintln!("thoughtbox: failed to build wobble underline path: {err}"),
    }
}

fn add_circle_px(pb: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
    let c = r * KAPPA;
    pb.move_to(point(px(cx + r), px(cy)));
    pb.cubic_bezier_to(
        point(px(cx), px(cy + r)),
        point(px(cx + r), px(cy + c)),
        point(px(cx + c), px(cy + r)),
    );
    pb.cubic_bezier_to(
        point(px(cx - r), px(cy)),
        point(px(cx - c), px(cy + r)),
        point(px(cx - r), px(cy + c)),
    );
    pb.cubic_bezier_to(
        point(px(cx), px(cy - r)),
        point(px(cx - r), px(cy - c)),
        point(px(cx - c), px(cy - r)),
    );
    pb.cubic_bezier_to(
        point(px(cx + r), px(cy)),
        point(px(cx + c), px(cy - r)),
        point(px(cx + r), px(cy - c)),
    );
    pb.close();
}

/// Paints the alternative variant dot row centered below the last line of an alternative span
/// (`web/src/editor/decor.ts:106-114`).
pub(super) fn paint_alt_dots(
    w: &mut Window,
    center_x: f32,
    y: f32,
    variants: usize,
    active: usize,
    active_color: Hsla,
    ring_color: Hsla,
) {
    let count = variants.min(8);
    if count <= 1 {
        return;
    }
    let radius = 1.65_f32;
    let spacing = 5.2_f32;
    let total_w = (count.saturating_sub(1) as f32) * spacing;
    let start_x = center_x - total_w * 0.5;
    for idx in 0..count {
        let cx = start_x + (idx as f32) * spacing;
        if idx == active {
            let mut pb = PathBuilder::fill();
            add_circle_px(&mut pb, cx, y, radius);
            match pb.build() {
                Ok(path) => w.paint_path(path, active_color),
                Err(err) => eprintln!("thoughtbox: failed to build active alt dot path: {err}"),
            }
        } else {
            let mut pb = PathBuilder::stroke(px(0.65));
            add_circle_px(&mut pb, cx, y, radius);
            match pb.build() {
                Ok(path) => w.paint_path(path, ring_color),
                Err(err) => eprintln!("thoughtbox: failed to build alt ring path: {err}"),
            }
        }
    }
}

/// Paints rounded bordered inline code chips (`web/styles/editor.css:347-356`).
pub(super) fn paint_code_pills(
    w: &mut Window,
    rects: &[Bounds<Pixels>],
    lh: Pixels,
    font_size: f32,
    bg: Hsla,
    edge: Hsla,
) {
    let pad_x = (font_size * 0.30).max(4.0);
    let glyph_h = (font_size * 1.18).min(f32::from(lh));
    let pad_y = (font_size * 0.14).max(2.0);
    for r in rects {
        let g_top = f32::from(r.origin.y) + (f32::from(lh) - glyph_h) * 0.5;
        let pill = Bounds::new(
            point(px(f32::from(r.origin.x) - pad_x), px(g_top - pad_y)),
            size(
                px(f32::from(r.size.width) + pad_x * 2.0),
                px(glyph_h + pad_y * 2.0),
            ),
        );
        w.paint_quad(
            fill(pill, bg)
                .corner_radii(px(5.0))
                .border_widths(px(1.0))
                .border_color(edge),
        );
    }
}

/// Paints a single-line heading with CSS `letter-spacing` (`web/styles/editor.css:300-314`)
/// by offsetting each shaped glyph horizontally via [`Window::paint_glyph`].
pub(super) fn paint_tracked_line(
    line: &WrappedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    letter_spacing: f32,
    color: Hsla,
    w: &mut Window,
) {
    let layout = &line.unwrapped_layout;
    let padding_top = ((line_height - (layout.ascent + layout.descent)) * 0.5).max(px(0.0));
    let baseline_y = origin.y + padding_top + layout.ascent;
    let mut glyph_ix = 0usize;
    for run in &layout.runs {
        for glyph in &run.glyphs {
            let x = origin.x + glyph.position.x + px(glyph_ix as f32 * letter_spacing);
            let y = baseline_y + glyph.position.y;
            let res = if glyph.is_emoji {
                w.paint_emoji(point(x, y), run.font_id, glyph.id, layout.font_size)
            } else {
                w.paint_glyph(point(x, y), run.font_id, glyph.id, layout.font_size, color)
            };
            if let Err(err) = res {
                eprintln!("thoughtbox: failed to paint tracked glyph: {err}");
            }
            glyph_ix += 1;
        }
    }
}
