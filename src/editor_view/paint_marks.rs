//! Organic wavy alternative underlines & paragraph gutter bars (`web/src/editor/wobble.ts`,
//! `web/src/editor/decor.ts`), pixel-seated variant dots, hover tints, review highlights /
//! right-margin bars, inline code pills (`web/styles/editor.css:347-356`), and tracked heading
//! glyph painting (`web/styles/editor.css:300-314`).

use std::f32::consts::TAU;
use std::ops::Range;

use editor::{GroupSpan, Line, Scope, Span};
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, WrappedLine, fill, point, px, size};

use super::links::RunColorCursor;
use super::metrics;
use super::text::{StyledRun, TextLayout};
use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::control::review::{
    Kind as ReviewKind, ReviewItem, Scope as ReviewScope, Status as ReviewStatus,
};

/// Hover or caret tint underlay (`web/src/editor/decor.ts:400-437`, `editor.css:121-133`).
#[derive(Clone, Debug)]
pub enum HoverTint {
    Inline {
        range: Range<usize>,
        scope: Scope,
        color: Hsla,
        scale: f32,
    },
    Paragraph {
        color: Hsla,
        kind: editor::LineKind,
        indent: f32,
    },
}

impl HoverTint {
    pub(super) fn paragraph(color: Hsla, kind: editor::LineKind, indent: f32) -> Self {
        Self::Paragraph {
            color,
            kind,
            indent,
        }
    }
}

/// Left-gutter vertical pen bar + vertical variant dots for a paragraph alternative group
/// (`web/src/editor/decor.ts:114, 354-365`).
#[derive(Clone, Debug)]
pub struct ParagraphAltMark {
    pub seed: String,
    pub variants: usize,
    pub active: usize,
    pub bar_color: Hsla,
    pub dot_color: Hsla,
    pub ring_color: Hsla,
    pub scale: f32,
}

/// Paragraph-scoped review right-margin bar + optional active wash (`decor.ts:453-492`).
#[derive(Clone, Debug)]
pub struct ParagraphReviewMark {
    pub wash: Option<Hsla>,
    pub bar_color: Hsla,
    pub bar_radius: f32,
}

/// Inline alternative underline + dot indicator painted over intact text.
#[derive(Clone, Debug)]
pub struct AltMark {
    pub seed: String,
    pub range: Range<usize>,
    pub scope: Scope,
    pub variants: usize,
    pub active: usize,
    pub line_color: Hsla,
    pub dot_color: Hsla,
    pub ring_color: Hsla,
}

/// Inline review wash + underline painted behind intact text.
#[derive(Clone, Debug)]
pub struct ReviewMark {
    pub range: Range<usize>,
    pub wash: Hsla,
    pub line: Hsla,
    pub dashed: bool,
}

const KAPPA: f32 = 0.552_284_8;

/// `web/src/editor/decor.ts:106-108` — 3px dot and 2px of air, 0.5px ring stroke on Retina.
pub(crate) const DOT_PITCH: f32 = 5.0;
pub(crate) const DOT_SIZE: f32 = 3.0;
pub(crate) const RING_LINE: f32 = 0.5;

/// `web/src/editor/decor.ts:112-114` — stroke offsets, lead/trail fades, and gutter distances.
pub(crate) const WORD_LINE: f32 = 3.8;
pub(crate) const WORD_DOTS: f32 = 7.9;
pub(crate) const WORD_LEAD: f32 = 6.0;
pub(crate) const WORD_TRAIL: f32 = 7.0;
pub(crate) const WORD_AMP: f32 = 0.3;
pub(crate) const WORD_STROKE_W: f32 = 1.3;

pub(crate) const SENTENCE_LINE: f32 = 9.8;
pub(crate) const SENTENCE_DOTS: f32 = 13.9;
pub(crate) const SENTENCE_LEAD: f32 = 18.0;
pub(crate) const SENTENCE_TRAIL: f32 = 7.0;
pub(crate) const SENTENCE_AMP: f32 = 0.25;
pub(crate) const SENTENCE_STROKE_W: f32 = 1.2;

pub(crate) const PARAGRAPH_LEFT: f32 = 19.1;
pub(crate) const PARAGRAPH_ABOVE: f32 = 18.2;
pub(crate) const PARAGRAPH_BELOW: f32 = 3.85;
pub(crate) const PARAGRAPH_DOTS: f32 = 5.65;
pub(crate) const PARAGRAPH_DOTS_DOWN: f32 = 0.6;
pub(crate) const PARAGRAPH_LEAD: f32 = 7.0;
pub(crate) const PARAGRAPH_TRAIL: f32 = 7.0;
pub(crate) const PARAGRAPH_AMP: f32 = 0.4;
pub(crate) const PARAGRAPH_STROKE_W: f32 = 2.0;

/// `web/src/editor/decor.ts:122-125` — hover/caret tint reach around baseline.
const TINT_WORD: (f32, f32, f32, f32, f32, f32) = (1.0, 0.5, 20.45, 9.3, 8.0, 8.0);
const TINT_SENTENCE: (f32, f32, f32, f32, f32, f32) = (0.0, -1.0, 20.55, 15.5, 13.0, 12.0);

/// `web/src/editor/decor.ts:486-490` — right-margin paragraph review bar geometry.
pub(crate) const REVIEW_BAR_OFFSET_X: f32 = 14.0;
pub(crate) const REVIEW_BAR_WIDTH: f32 = 3.0;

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

/// Pixel-seated dot metrics matching `web/src/editor/decor.ts:150-163`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DotGrid {
    pub(crate) ratio: f32,
    pub(crate) size: f32,
    pub(crate) line: f32,
    pub(crate) filled: f32,
    pub(crate) ring: f32,
}

impl DotGrid {
    pub(crate) fn for_scale(ratio: f32) -> Self {
        let ratio = if ratio.is_finite() && ratio > 0.0 {
            ratio
        } else {
            1.0
        };
        let size = (DOT_SIZE * ratio).round().max(1.0) / ratio;
        let line = RING_LINE.max(1.0 / ratio);
        Self {
            ratio,
            size,
            line,
            filled: size * 0.5,
            ring: (size - line) * 0.5,
        }
    }

    pub(crate) fn seat(self, center: f32) -> f32 {
        ((center - self.size * 0.5) * self.ratio).round() / self.ratio + self.size * 0.5
    }
}

/// Computed lead/trail fade lengths clamped to `30%` / `15%` of stroke length (`decor.ts:305-306`).
pub(crate) fn compute_wobble_fade(length: f32, lead: f32, trail: f32) -> (f32, f32) {
    if !length.is_finite() || length <= 0.5 {
        return (0.0, 0.0);
    }
    (
        lead.max(0.0).min(length * 0.3),
        trail.max(0.0).min(length * 0.15),
    )
}

/// Computed geometry of a paragraph's left-gutter vertical bar and vertical variant dots
/// (`web/src/editor/decor.ts:114, 354-365, 692`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParagraphBarGeometry {
    pub(crate) bar_x: f32,
    pub(crate) bar_top: f32,
    pub(crate) bar_bottom: f32,
    pub(crate) lead_len: f32,
    pub(crate) trail_len: f32,
    pub(crate) dot_cx: f32,
    pub(crate) dot_centers_y: Vec<f32>,
    pub(crate) grid: DotGrid,
}

pub(crate) fn compute_paragraph_bar_geom(
    text_left: f32,
    first_baseline: f32,
    last_baseline: f32,
    scale: f32,
    count: usize,
    dpr: f32,
) -> ParagraphBarGeometry {
    let grid = DotGrid::for_scale(dpr);
    // Gutter distances (`PARAGRAPH_LEFT`, `PARAGRAPH_DOTS`) stay fixed at any text size (`decor.ts:692`).
    let bar_x = text_left - PARAGRAPH_LEFT;
    let bar_top = first_baseline - PARAGRAPH_ABOVE * scale;
    let bar_bottom = last_baseline + PARAGRAPH_BELOW * scale;
    let (lead_len, trail_len) = compute_wobble_fade(
        bar_bottom - bar_top,
        PARAGRAPH_LEAD * scale,
        PARAGRAPH_TRAIL * scale,
    );
    let dot_cx = grid.seat(bar_x - PARAGRAPH_DOTS);
    let first_y = (bar_top + bar_bottom) * 0.5 + PARAGRAPH_DOTS_DOWN * scale
        - ((count.saturating_sub(1) as f32) * DOT_PITCH) * 0.5;
    let dot_centers_y = (0..count)
        .map(|i| grid.seat(first_y + (i as f32) * DOT_PITCH))
        .collect();
    ParagraphBarGeometry {
        bar_x,
        bar_top,
        bar_bottom,
        lead_len,
        trail_len,
        dot_cx,
        dot_centers_y,
        grid,
    }
}

/// Computed geometry of a paragraph-scoped review's highlight rect and right-margin bar
/// (`web/src/editor/decor.ts:453-492`).
pub(crate) fn compute_paragraph_review_geom(
    bounds: Bounds<Pixels>,
    first_glyph_top: f32,
    last_glyph_bottom: f32,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let top = first_glyph_top - 2.0;
    let bottom = last_glyph_bottom + 2.0;
    let height = (bottom - top).max(8.0);
    let hl = Bounds::new(
        point(bounds.left() - px(4.0), px(top)),
        size(bounds.size.width + px(8.0), px(height)),
    );
    let bar = Bounds::new(
        point(bounds.right() + px(REVIEW_BAR_OFFSET_X), px(top + 2.0)),
        size(px(REVIEW_BAR_WIDTH), px((height - 4.0).max(6.0))),
    );
    (hl, bar)
}

/// Parameters for a horizontal or vertical wobbly pen stroke with smooth lead/trail fade
/// (`web/src/editor/decor.ts:294-314`, `web/src/editor/wobble.ts:36-64`).
pub(crate) struct WobbleStroke<'a> {
    pub(crate) from: f32,
    pub(crate) to: f32,
    pub(crate) across: f32,
    pub(crate) seed: &'a str,
    pub(crate) amp: f32,
    pub(crate) stroke_w: f32,
    pub(crate) lead: f32,
    pub(crate) trail: f32,
    pub(crate) vertical: bool,
    pub(crate) color: Hsla,
}

fn with_alpha_factor(color: Hsla, factor: f32) -> Hsla {
    Hsla {
        a: (color.a * factor.clamp(0.0, 1.0)).clamp(0.0, 1.0),
        ..color
    }
}

/// Paints an organic hand-drawn slightly wavy horizontal or vertical stroke with smooth
/// lead/trail alpha fade matching `web/src/editor/decor.ts:294-314` & `wobble.ts:36-64`.
pub(super) fn paint_wobble_stroke(w: &mut Window, stroke: &WobbleStroke<'_>) {
    let length = stroke.to - stroke.from;
    if !length.is_finite() || length <= 0.5 {
        return;
    }
    let mut rng = SeededRng::new(stroke.seed);
    let period = 100.0_f32;
    let tilt = 0.4_f32;
    let step = 6.0_f32;

    let main_amp = stroke.amp * (0.55 + rng.next_f32() * 0.25);
    let main_len = period * (0.8 + rng.next_f32() * 0.5);
    let main_phase = rng.next_f32() * TAU;
    let fine_amp = stroke.amp * (0.1 + rng.next_f32() * 0.1);
    let fine_len = main_len * (0.31 + rng.next_f32() * 0.12);
    let fine_phase = rng.next_f32() * TAU;
    let slope = (rng.next_f32() - 0.5) * tilt;

    let at = |s: f32| -> f32 {
        let along = s - stroke.from;
        let wave = main_amp * ((along / main_len) * TAU + main_phase).sin()
            + fine_amp * ((along / fine_len) * TAU + fine_phase).sin();
        stroke.across + wave + slope * (along / length - 0.5)
    };

    let hw = stroke.stroke_w * 0.5;
    let edges = |s: f32| -> (Point<Pixels>, Point<Pixels>) {
        let off = at(s);
        if stroke.vertical {
            (point(px(off - hw), px(s)), point(px(off + hw), px(s)))
        } else {
            (point(px(s), px(off - hw)), point(px(s), px(off + hw)))
        }
    };

    let paint_quad_slice = |w: &mut Window, s0: f32, s1: f32, color: Hsla| {
        if color.a <= 0.002 {
            return;
        }
        let (l0, r0) = edges(s0);
        let (l1, r1) = edges(s1);
        let mut pb = PathBuilder::fill();
        pb.move_to(l0);
        pb.line_to(r0);
        pb.line_to(r1);
        pb.line_to(l1);
        pb.close();
        match pb.build() {
            Ok(path) => w.paint_path(path, color),
            Err(err) => eprintln!("thoughtbox: failed to build wobble fade segment: {err}"),
        }
    };

    let (lead_len, trail_len) = compute_wobble_fade(length, stroke.lead, stroke.trail);
    let mid_start = stroke.from + lead_len;
    let mid_end = (stroke.to - trail_len).max(mid_start);

    const WOBBLE_FADE_SLICES: usize = 4;

    // 1. Lead pen touch-down fade (0 -> 1).
    if lead_len > 0.25 {
        for i in 0..WOBBLE_FADE_SLICES {
            let s0 = stroke.from + lead_len * (i as f32 / WOBBLE_FADE_SLICES as f32);
            let s1 = stroke.from + lead_len * ((i + 1) as f32 / WOBBLE_FADE_SLICES as f32);
            let alpha = (i as f32 + 0.5) / WOBBLE_FADE_SLICES as f32;
            paint_quad_slice(w, s0, s1, with_alpha_factor(stroke.color, alpha));
        }
    }

    // 2. Solid continuous ribbon body (`mid_start..=mid_end`).
    let mid_len = mid_end - mid_start;
    if mid_len > 0.05 {
        let count = ((mid_len / step).round() as usize).max(1);
        let mut left_pts = Vec::with_capacity(count + 1);
        let mut right_pts = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let s = if i == count {
                mid_end
            } else {
                mid_start + (mid_len * i as f32) / count as f32
            };
            let (l, r) = edges(s);
            left_pts.push(l);
            right_pts.push(r);
        }
        let mut pb = PathBuilder::fill();
        pb.move_to(left_pts[0]);
        for &pt in &left_pts[1..] {
            pb.line_to(pt);
        }
        for &pt in right_pts.iter().rev() {
            pb.line_to(pt);
        }
        pb.close();
        match pb.build() {
            Ok(path) => w.paint_path(path, stroke.color),
            Err(err) => eprintln!("thoughtbox: failed to build wobble body path: {err}"),
        }
    }

    // 3. Trail pen lift-off fade (1 -> 0).
    if trail_len > 0.25 {
        for i in 0..WOBBLE_FADE_SLICES {
            let s0 = mid_end + trail_len * (i as f32 / WOBBLE_FADE_SLICES as f32);
            let s1 = mid_end + trail_len * ((i + 1) as f32 / WOBBLE_FADE_SLICES as f32);
            let alpha = 1.0 - (i as f32 + 0.5) / WOBBLE_FADE_SLICES as f32;
            paint_quad_slice(w, s0, s1, with_alpha_factor(stroke.color, alpha));
        }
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

fn paint_dot(
    w: &mut Window,
    cx: f32,
    cy: f32,
    is_active: bool,
    grid: DotGrid,
    active_color: Hsla,
    ring_color: Hsla,
) {
    if is_active {
        let mut pb = PathBuilder::fill();
        add_circle_px(&mut pb, cx, cy, grid.filled);
        match pb.build() {
            Ok(path) => w.paint_path(path, active_color),
            Err(err) => eprintln!("thoughtbox: failed to build active alt dot path: {err}"),
        }
    } else {
        let mut pb = PathBuilder::stroke(px(grid.line));
        add_circle_px(&mut pb, cx, cy, grid.ring);
        match pb.build() {
            Ok(path) => w.paint_path(path, ring_color),
            Err(err) => eprintln!("thoughtbox: failed to build alt ring path: {err}"),
        }
    }
}

/// Paints inline word & sentence alternative underlines + variant dots (`decor.ts:324-352`).
pub(super) fn paint_inline_alts(w: &mut Window, layout: &TextLayout, alts: &[AltMark], scale: f32) {
    let grid = DotGrid::for_scale(w.scale_factor());
    for alt in alts {
        let rects = layout.rects_for(alt.range.clone());
        if rects.is_empty() {
            continue;
        }
        let (line_off, dots_off, amp, stroke_w, trail) = match alt.scope {
            Scope::Word => (
                WORD_LINE * scale,
                WORD_DOTS * scale,
                WORD_AMP,
                WORD_STROKE_W,
                WORD_TRAIL * scale,
            ),
            Scope::Sentence => (
                SENTENCE_LINE * scale,
                SENTENCE_DOTS * scale,
                SENTENCE_AMP,
                SENTENCE_STROKE_W,
                SENTENCE_TRAIL * scale,
            ),
            Scope::Paragraph => continue,
        };
        for (ri, r) in rects.iter().enumerate() {
            let baseline = layout.baseline_for_y(r.origin.y);
            let seed = format!("{}:{ri}", alt.seed);
            let (from, to, lead) = match alt.scope {
                Scope::Word => (
                    f32::from(r.origin.x),
                    f32::from(r.origin.x + r.size.width) - 0.5,
                    WORD_LEAD * scale,
                ),
                Scope::Sentence => (
                    f32::from(r.origin.x),
                    f32::from(r.origin.x + r.size.width),
                    if ri == 0 {
                        SENTENCE_LEAD * scale
                    } else {
                        SENTENCE_TRAIL * scale
                    },
                ),
                Scope::Paragraph => continue,
            };
            paint_wobble_stroke(
                w,
                &WobbleStroke {
                    from,
                    to,
                    across: baseline + line_off,
                    seed: &seed,
                    amp,
                    stroke_w,
                    lead,
                    trail,
                    vertical: false,
                    color: alt.line_color,
                },
            );
        }
        if alt.variants > 0
            && let Some(last_r) = rects.last()
        {
            let baseline = layout.baseline_for_y(last_r.origin.y);
            let cy = grid.seat(baseline + dots_off);
            let mid_x = f32::from(last_r.origin.x) + f32::from(last_r.size.width) * 0.5;
            let first_x = mid_x - (alt.variants as f32 * DOT_PITCH) * 0.5 + DOT_SIZE * 0.5;
            for idx in 0..alt.variants {
                let cx = grid.seat(first_x + idx as f32 * DOT_PITCH);
                paint_dot(
                    w,
                    cx,
                    cy,
                    idx == alt.active,
                    grid,
                    alt.dot_color,
                    alt.ring_color,
                );
            }
        }
    }
}

/// Paints a paragraph's vertical wobbly pen bar and vertical column of variant dots in the
/// left gutter (`web/src/editor/decor.ts:114, 294-322, 354-365`).
pub(super) fn paint_paragraph_alt(
    w: &mut Window,
    layout: &TextLayout,
    text_left: f32,
    mark: &ParagraphAltMark,
) {
    let Some((first_baseline, last_baseline)) = layout.first_and_last_baselines() else {
        return;
    };
    let geom = compute_paragraph_bar_geom(
        text_left,
        first_baseline,
        last_baseline,
        mark.scale,
        mark.variants,
        w.scale_factor(),
    );
    paint_wobble_stroke(
        w,
        &WobbleStroke {
            from: geom.bar_top,
            to: geom.bar_bottom,
            across: geom.bar_x,
            seed: &mark.seed,
            amp: PARAGRAPH_AMP,
            stroke_w: PARAGRAPH_STROKE_W,
            lead: geom.lead_len,
            trail: geom.trail_len,
            vertical: true,
            color: mark.bar_color,
        },
    );
    for (idx, &cy) in geom.dot_centers_y.iter().enumerate() {
        paint_dot(
            w,
            geom.dot_cx,
            cy,
            idx == mark.active,
            geom.grid,
            mark.dot_color,
            mark.ring_color,
        );
    }
}

/// Paints hover or caret tint underlay (`web/src/editor/decor.ts:400-437`, `editor.css:121-133`).
///
/// - `Scope::Paragraph` paints ONE continuous rounded rectangle (`radius 4px`) over the block.
/// - `Scope::Word` / `Scope::Sentence` paints baseline-aligned line strips with lead/trail fade.
pub(super) fn paint_hover_tint(
    w: &mut Window,
    layout: &TextLayout,
    bounds: Bounds<Pixels>,
    tint: &HoverTint,
) {
    match tint {
        HoverTint::Paragraph {
            color,
            kind,
            indent,
        } => {
            let right_inset = match kind {
                editor::LineKind::Code => metrics::CODE_INDENT_PX,
                editor::LineKind::Quote => metrics::QUOTE_RIGHT_PAD_PX,
                _ => 0.0,
            };
            let extra_y = super::selection::block_outer_pad_y(*kind);
            let frame = super::selection::paragraph_frame_bounds(
                bounds.left() - px(*indent),
                bounds.size.width + px(*indent + right_inset),
                bounds.top() - px(extra_y),
                bounds.bottom() + px(extra_y),
            );
            w.paint_quad(fill(frame, *color).corner_radii(px(metrics::SELECTION_FRAME_RADIUS_PX)));
        }
        HoverTint::Inline {
            range,
            scope,
            color,
            scale,
        } => {
            let rects = layout.rects_for(range.clone());
            if rects.is_empty() {
                return;
            }
            let (before, after, above, below, lead, trail) = match scope {
                Scope::Sentence => TINT_SENTENCE,
                _ => TINT_WORD,
            };
            let last_idx = rects.len() - 1;
            for (idx, r) in rects.iter().enumerate() {
                let first = idx == 0;
                let last = idx == last_idx;
                let baseline = layout.baseline_for_y(r.origin.y);
                let left = f32::from(r.origin.x) - if first { before * scale } else { 0.0 };
                let right =
                    f32::from(r.origin.x + r.size.width) + if last { after * scale } else { 0.0 };
                let top = baseline - above * scale;
                let bottom = baseline + below * scale;
                let width = right - left;
                let height = (bottom - top).max(8.0);
                if width <= 0.5 {
                    continue;
                }
                let lead_w = if first {
                    (lead * scale).min(width * 0.45)
                } else {
                    0.0
                };
                let trail_w = if last {
                    (trail * scale).min(width * 0.45)
                } else {
                    0.0
                };
                let mid_left = left + lead_w;
                let mid_right = (right - trail_w).max(mid_left);

                if lead_w > 0.5 {
                    let steps = 6usize;
                    let sw = lead_w / steps as f32;
                    for s in 0..steps {
                        let a = (s as f32 + 0.5) / steps as f32;
                        w.paint_quad(fill(
                            Bounds::new(
                                point(px(left + s as f32 * sw), px(top)),
                                size(px(sw + 0.25), px(height)),
                            ),
                            with_alpha_factor(*color, a),
                        ));
                    }
                }
                if mid_right > mid_left {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(px(mid_left), px(top)),
                            size(px(mid_right - mid_left), px(height)),
                        ),
                        *color,
                    ));
                }
                if trail_w > 0.5 {
                    let steps = 6usize;
                    let sw = trail_w / steps as f32;
                    for s in 0..steps {
                        let a = 1.0 - (s as f32 + 0.5) / steps as f32;
                        w.paint_quad(fill(
                            Bounds::new(
                                point(px(mid_right + s as f32 * sw), px(top)),
                                size(px(sw + 0.25), px(height)),
                            ),
                            with_alpha_factor(*color, a),
                        ));
                    }
                }
            }
        }
    }
}

/// Paints inline and paragraph-scoped review highlights + right-margin bars
/// (`web/src/editor/decor.ts:453-513`, `web/styles/editor.css:141-201`).
pub(super) fn paint_reviews(
    w: &mut Window,
    layout: &TextLayout,
    bounds: Bounds<Pixels>,
    lh: Pixels,
    font_size: f32,
    inline_reviews: &[ReviewMark],
    paragraph_reviews: &[ParagraphReviewMark],
) {
    let rev_glyph_h = (font_size * metrics::CARET_HEIGHT_RATIO).min(f32::from(lh));
    for rev in inline_reviews {
        for r in layout.rects_for(rev.range.clone()) {
            let g_top = f32::from(r.origin.y) + (f32::from(lh) - rev_glyph_h) * 0.5;
            let pill = Bounds::new(
                point(r.origin.x - px(1.5), px(g_top - 2.0)),
                size(r.size.width + px(3.0), px(rev_glyph_h + 4.0)),
            );
            w.paint_quad(fill(pill, rev.wash).corner_radii(px(3.0)));
            let ul_y = px(g_top + rev_glyph_h + 1.5);
            let ul_x0 = f32::from(r.origin.x) - 1.5;
            let ul_w = f32::from(r.size.width) + 3.0;
            if rev.dashed {
                let mut x = ul_x0;
                let end = ul_x0 + ul_w;
                while x < end {
                    let seg_w = (end - x).min(4.0);
                    w.paint_quad(fill(
                        Bounds::new(point(px(x), ul_y), size(px(seg_w), px(1.5))),
                        rev.line,
                    ));
                    x += 7.0;
                }
            } else {
                w.paint_quad(fill(
                    Bounds::new(point(px(ul_x0), ul_y), size(px(ul_w), px(1.5))),
                    rev.line,
                ));
            }
        }
    }

    if !paragraph_reviews.is_empty()
        && let Some((first_top, last_bottom)) = layout.first_and_last_glyph_bounds()
    {
        let (hl_rect, bar_rect) = compute_paragraph_review_geom(bounds, first_top, last_bottom);
        for pr in paragraph_reviews {
            if let Some(wash) = pr.wash {
                w.paint_quad(fill(hl_rect, wash).corner_radii(px(4.0)));
            }
            w.paint_quad(fill(bar_rect, pr.bar_color).corner_radii(px(pr.bar_radius)));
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
/// by offsetting each shaped glyph horizontally via [`Window::paint_glyph`] while respecting
/// per-run colors/opacity (ghost, Lab trim, panel dimming).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_tracked_line(
    line: &WrappedLine,
    line_start: usize,
    styled_runs: &[StyledRun],
    origin: Point<Pixels>,
    line_height: Pixels,
    letter_spacing: f32,
    default_color: Hsla,
    w: &mut Window,
) {
    let layout = &line.unwrapped_layout;
    let padding_top = ((line_height - (layout.ascent + layout.descent)) * 0.5).max(px(0.0));
    let baseline_y = origin.y + padding_top + layout.ascent;
    let mut colors = RunColorCursor::new(styled_runs, default_color);
    let mut glyph_ix = 0usize;
    for run in &layout.runs {
        for glyph in &run.glyphs {
            let x = origin.x + glyph.position.x + px(glyph_ix as f32 * letter_spacing);
            let y = baseline_y + glyph.position.y;
            let color = colors.color_at(line_start + glyph.index);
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

/// Resolved inline review highlight span in document byte offsets.
#[derive(Clone, Debug)]
pub(super) struct InlineReviewSpan {
    pub(super) range: Range<usize>,
    pub(super) wash: Hsla,
    pub(super) line: Hsla,
    pub(super) dashed: bool,
}

/// Splits visible reviews into inline spans and paragraph-scoped right-margin bars
/// (`web/src/editor/decor.ts:442-562`, `web/styles/base.css:87-92`).
pub(super) fn partition_reviews(
    reviews: &[ReviewItem],
    active_review: Option<&str>,
    doc_lines: &[Line],
    doc_text: &str,
    palette: &ThemePalette,
) -> (Vec<InlineReviewSpan>, Vec<(usize, ParagraphReviewMark)>) {
    let mut inline = Vec::new();
    let mut paragraph = Vec::new();
    for r in reviews {
        let Some(anchor) = &r.anchor else {
            continue;
        };
        if r.scope == ReviewScope::Document || anchor.detached {
            continue;
        }
        let active = active_review == Some(r.id.as_str());
        if r.status != ReviewStatus::Open && !active {
            continue;
        }
        let res_mul = if r.status != ReviewStatus::Open {
            0.45
        } else {
            1.0
        };
        let is_suggestion = r.kind == ReviewKind::Suggestion;
        if r.scope == ReviewScope::Paragraph {
            paragraph.push((
                anchor.block,
                ParagraphReviewMark {
                    wash: active.then(|| hsla_hex_alpha(palette.review, 0.14 * res_mul)),
                    bar_color: hsla_hex_alpha(
                        palette.review,
                        (if active { 0.94 } else { 0.58 }) * res_mul,
                    ),
                    bar_radius: if is_suggestion { 1.0 } else { 2.0 },
                },
            ));
        } else if !anchor.quote.is_empty() {
            let found = doc_lines
                .get(anchor.block)
                .and_then(|line| {
                    doc_text[line.range.clone()]
                        .find(anchor.quote.as_str())
                        .map(|rel| line.range.start + rel)
                })
                .or_else(|| doc_text.find(anchor.quote.as_str()));
            if let Some(pos) = found {
                inline.push(InlineReviewSpan {
                    range: pos..pos + anchor.quote.len(),
                    wash: hsla_hex_alpha(
                        palette.review,
                        (if active { 0.26 } else { 0.14 }) * res_mul,
                    ),
                    line: hsla_hex_alpha(
                        palette.review,
                        (if active { 0.95 } else { 0.62 }) * res_mul,
                    ),
                    dashed: is_suggestion,
                });
            }
        }
    }
    (inline, paragraph)
}

/// Resolves the active Alternatives panel's target byte range (including singleton groups).
pub(super) fn resolve_active_panel_range(
    active_vid: Option<&str>,
    groups: &[GroupSpan],
    doc_lines: &[Line],
    doc_spans: &[Span],
    selection_start: usize,
) -> Option<Range<usize>> {
    active_vid
        .and_then(|vid| {
            groups
                .iter()
                .find(|g| g.id == vid)
                .map(|g| g.range.clone())
                .or_else(|| {
                    doc_lines
                        .iter()
                        .find(|l| l.group.as_deref() == Some(vid))
                        .map(|l| l.range.clone())
                })
                .or_else(|| {
                    let mut lo = usize::MAX;
                    let mut hi = 0usize;
                    for s in doc_spans.iter().filter(|s| s.group.as_deref() == Some(vid)) {
                        lo = lo.min(s.range.start);
                        hi = hi.max(s.range.end);
                    }
                    (lo < hi).then_some(lo..hi)
                })
        })
        .or_else(|| {
            groups
                .iter()
                .find(|g| g.range.start <= selection_start && selection_start <= g.range.end)
                .map(|g| g.range.clone())
        })
}

/// Resolves the hovered or Vim-careted/Visual alternative group, preferring narrowest scope first
/// (Word -> Sentence -> Paragraph) matching `web/src/features/alternatives.ts:440-447`.
/// In Visual / VisualLine mode, tints the single intersecting alternative group (if any).
pub(super) fn resolve_hover_target(
    groups: &[GroupSpan],
    hover_byte: Option<usize>,
    vim_caret: Option<usize>,
    vim_visual: Option<&Range<usize>>,
) -> Option<(Range<usize>, Scope)> {
    let find_at = |pos: usize| -> Option<(Range<usize>, Scope)> {
        groups
            .iter()
            .find(|g| matches!(g.scope, Scope::Word) && g.range.start <= pos && pos < g.range.end)
            .or_else(|| {
                groups.iter().find(|g| {
                    matches!(g.scope, Scope::Sentence) && g.range.start <= pos && pos < g.range.end
                })
            })
            .or_else(|| {
                groups.iter().find(|g| {
                    matches!(g.scope, Scope::Paragraph) && g.range.start <= pos && pos < g.range.end
                })
            })
            .map(|g| (g.range.clone(), g.scope))
    };
    let find_visual = |sel: &Range<usize>| -> Option<(Range<usize>, Scope)> {
        if sel.is_empty() {
            return find_at(sel.start);
        }
        if let Some(exact) = groups
            .iter()
            .find(|g| matches!(g.scope, Scope::Word) && g.range == *sel)
            .or_else(|| {
                groups
                    .iter()
                    .find(|g| matches!(g.scope, Scope::Sentence) && g.range == *sel)
            })
            .or_else(|| {
                groups
                    .iter()
                    .find(|g| matches!(g.scope, Scope::Paragraph) && g.range == *sel)
            })
        {
            return Some((exact.range.clone(), exact.scope));
        }
        let mut intersecting = groups
            .iter()
            .filter(|g| g.range.start < sel.end && sel.start < g.range.end);
        let first = intersecting.next()?;
        if intersecting.next().is_some() {
            return None;
        }
        Some((first.range.clone(), first.scope))
    };
    hover_byte
        .and_then(find_at)
        .or_else(|| vim_caret.and_then(find_at))
        .or_else(|| vim_visual.and_then(find_visual))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_bar_and_dots_match_decor_ts_geometry() {
        // 24px font -> scale = 1.2; 4-line paragraph starting at x = 280.0
        let scale = 24.0 / 20.0;
        let geom = compute_paragraph_bar_geom(280.0, 200.0, 335.0, scale, 4, 2.0);
        // Fixed gutter offsets regardless of scale (`decor.ts:692`)
        assert!((geom.bar_x - (280.0 - 19.1)).abs() < 1e-4);
        assert!((geom.bar_top - (200.0 - 18.2 * scale)).abs() < 1e-4);
        assert!((geom.bar_bottom - (335.0 + 3.85 * scale)).abs() < 1e-4);
        // 4 vertical dots centered vertically at (top + bottom)/2 + 0.6*scale, pitch = 5.0px
        assert_eq!(geom.dot_centers_y.len(), 4);
        assert!((geom.dot_cx - (geom.bar_x - 5.65)).abs() <= 0.5);
        for pair in geom.dot_centers_y.windows(2) {
            assert!((pair[1] - pair[0] - 5.0).abs() <= 0.5);
        }
        let expected_mid = (geom.bar_top + geom.bar_bottom) * 0.5 + 0.6 * scale;
        let actual_mid = (geom.dot_centers_y[0] + geom.dot_centers_y[3]) * 0.5;
        assert!((actual_mid - expected_mid).abs() <= 0.5);
        // Retina 2x dot grid: 3px dot -> filled r=1.5, ring line=0.5, ring r=1.25
        assert!((geom.grid.filled - 1.5).abs() < 1e-4);
        assert!((geom.grid.line - 0.5).abs() < 1e-4);
        assert!((geom.grid.ring - 1.25).abs() < 1e-4);
    }

    #[test]
    fn wobble_fade_clamps_lead_30pct_and_trail_15pct() {
        // Short 20px stroke: lead 18 -> 6.0 (30%), trail 7 -> 3.0 (15%)
        let (lead, trail) = compute_wobble_fade(20.0, 18.0, 7.0);
        assert!((lead - 6.0).abs() < 1e-4);
        assert!((trail - 3.0).abs() < 1e-4);

        // Long 160px paragraph bar: lead 8.4 -> 8.4, trail 8.4 -> 8.4 (unclamped)
        let (lead_long, trail_long) = compute_wobble_fade(160.0, 8.4, 8.4);
        assert!((lead_long - 8.4).abs() < 1e-4);
        assert!((trail_long - 8.4).abs() < 1e-4);
    }

    #[test]
    fn paragraph_review_bar_sits_14px_right_of_block() {
        let block = Bounds::new(point(px(280.0), px(180.0)), size(px(720.0), px(140.0)));
        let (hl, bar) = compute_paragraph_review_geom(block, 188.0, 312.0);
        assert!((f32::from(hl.left()) - 276.0).abs() < 1e-4);
        assert!((f32::from(hl.size.width) - 728.0).abs() < 1e-4);
        assert!((f32::from(bar.left()) - (280.0 + 720.0 + 14.0)).abs() < 1e-4);
        assert!((f32::from(bar.size.width) - 3.0).abs() < 1e-4);
        assert!((f32::from(bar.top()) - 188.0).abs() < 1e-4);
        assert!((f32::from(bar.size.height) - (312.0 - 188.0)).abs() < 1e-4);
    }

    #[test]
    fn hover_target_prefers_narrower_scope_and_includes_paragraph() {
        let groups = vec![
            GroupSpan {
                id: "para1".into(),
                range: 0..60,
                scope: Scope::Paragraph,
                variants: 4,
                active: 0,
                ai: false,
            },
            GroupSpan {
                id: "word1".into(),
                range: 10..15,
                scope: Scope::Word,
                variants: 3,
                active: 0,
                ai: false,
            },
        ];
        // Hovering inside the word picks Word over the enclosing Paragraph.
        assert_eq!(
            resolve_hover_target(&groups, Some(12), None, None),
            Some((10..15, Scope::Word))
        );
        // Hovering elsewhere in the paragraph picks Paragraph (renders ONE single block rect).
        assert_eq!(
            resolve_hover_target(&groups, Some(30), None, None),
            Some((0..60, Scope::Paragraph))
        );
        // Vim normal mode caret falls back when pointer is not hovering a group.
        assert_eq!(
            resolve_hover_target(&groups, None, Some(30), None),
            Some((0..60, Scope::Paragraph))
        );
        // Vim Visual selection tints a single intersecting group and refuses ambiguous multi-group spans.
        let single_groups = vec![GroupSpan {
            id: "word1".into(),
            range: 10..15,
            scope: Scope::Word,
            variants: 3,
            active: 0,
            ai: false,
        }];
        assert_eq!(
            resolve_hover_target(&single_groups, None, None, Some(&(8..13))),
            Some((10..15, Scope::Word))
        );
        let two_words = vec![
            GroupSpan {
                id: "w1".into(),
                range: 0..4,
                scope: Scope::Word,
                variants: 2,
                active: 0,
                ai: false,
            },
            GroupSpan {
                id: "w2".into(),
                range: 8..12,
                scope: Scope::Word,
                variants: 2,
                active: 0,
                ai: false,
            },
        ];
        assert_eq!(
            resolve_hover_target(&two_words, None, None, Some(&(2..10))),
            None
        );
    }

    #[test]
    fn partition_reviews_splits_paragraph_margin_bars_and_inline_marks() {
        use crate::chrome::WRITE_ON_DARK;
        use crate::control::review::Anchor;
        use editor::LineKind;

        let text = "First paragraph here.\nSecond paragraph here.";
        let lines = vec![
            Line {
                range: 0..21,
                kind: LineKind::Paragraph,
                group: None,
            },
            Line {
                range: 22..44,
                kind: LineKind::Paragraph,
                group: None,
            },
        ];
        let reviews = vec![
            ReviewItem {
                id: "r-para-open".into(),
                kind: ReviewKind::Comment,
                scope: ReviewScope::Paragraph,
                body: "Tighten opening.".into(),
                status: ReviewStatus::Open,
                created_at: 1,
                author: None,
                suggestion: None,
                anchor: Some(Anchor::new(0, 0, 21, "First paragraph here.")),
            },
            ReviewItem {
                id: "r-para-active".into(),
                kind: ReviewKind::Suggestion,
                scope: ReviewScope::Paragraph,
                body: "Rewrite second.".into(),
                status: ReviewStatus::Open,
                created_at: 2,
                author: None,
                suggestion: Some("Better second.".into()),
                anchor: Some(Anchor::new(1, 0, 22, "Second paragraph here.")),
            },
            ReviewItem {
                id: "r-inline-sug".into(),
                kind: ReviewKind::Suggestion,
                scope: ReviewScope::Inline,
                body: "Swap word.".into(),
                status: ReviewStatus::Open,
                created_at: 3,
                author: None,
                suggestion: Some("intro".into()),
                anchor: Some(Anchor::new(0, 6, 15, "paragraph")),
            },
        ];

        let (inline, para) = partition_reviews(
            &reviews,
            Some("r-para-active"),
            &lines,
            text,
            &WRITE_ON_DARK,
        );
        // Only the inline review produces an inline underline; paragraph reviews produce margin bars.
        assert_eq!(inline.len(), 1);
        assert_eq!(inline[0].range, 6..15);
        assert!(inline[0].dashed);

        assert_eq!(para.len(), 2);
        assert_eq!(para[0].0, 0);
        assert!(para[0].1.wash.is_none());
        assert!((para[0].1.bar_radius - 2.0).abs() < 1e-4);

        assert_eq!(para[1].0, 1);
        assert!(para[1].1.wash.is_some());
        assert!((para[1].1.bar_radius - 1.0).abs() < 1e-4);
        assert!(para[1].1.bar_color.a > para[0].1.bar_color.a);
    }
}
