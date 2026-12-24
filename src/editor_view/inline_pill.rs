//! Shared inline pill & Lab mark geometry helpers.
//!
//! Unifies inline word/selection pills and Lab review mark highlights on one pill layout
//! (`selection::layout_inline_pills`) so overlapping selection pills and Lab marks align
//! pixel-for-pixel with zero horizontal, vertical, or corner-radius overhang.

use std::ops::Range;

use gpui::{Bounds, Corners, Hsla, Pixels, Window, fill, point, px, size};

use super::metrics;
use super::selection::{
    InlinePillBox, InlinePillKind, InlinePillLayout, RawLineRect, layout_inline_pills,
    merge_line_rects, paint_inline_pill_layout,
};
use super::text::{LabMark, LabMarkSpan, TextLayout};
use crate::lab_scan::LabRevealState;

/// Painted inline pill geometry exposed so the Vim block caret can nest flush inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EnclosingPill {
    pub bounds: Bounds<Pixels>,
    pub corners: Corners<Pixels>,
    /// Border stroke thickness on the outer pill (`1.0` for bordered single-line pills, `0.0` otherwise).
    pub border_width: f32,
}

/// Converts visual-row bounding rects from `TextLayout::rects_for` into glyph-height
/// [`RawLineRect`]s centered within `line_height`.
pub(super) fn raw_line_rects_from_layout(
    rects: &[Bounds<Pixels>],
    line_height: f32,
    font_size: f32,
) -> Vec<RawLineRect> {
    let glyph_h = (font_size * metrics::CARET_HEIGHT_RATIO).min(line_height);
    rects
        .iter()
        .map(|r| {
            let raw_top = f32::from(r.origin.y) + (line_height - glyph_h) * 0.5;
            RawLineRect {
                left: f32::from(r.origin.x),
                right: f32::from(r.origin.x + r.size.width),
                top: raw_top,
                bottom: raw_top + glyph_h,
            }
        })
        .collect()
}

/// Shared inline pill layout helper from visual-row rects (used by selections and Lab marks).
pub(super) fn inline_pill_layout_for_rects(
    rects: &[Bounds<Pixels>],
    line_height: f32,
    font_size: f32,
    force_multiline: bool,
) -> (Vec<RawLineRect>, InlinePillLayout) {
    let raw = raw_line_rects_from_layout(rects, line_height, font_size);
    let merged = merge_line_rects(&raw);
    let layout = layout_inline_pills(&merged, force_multiline);
    (merged, layout)
}

fn corner_x_inset(radius: f32, dist_from_bottom: f32, border_inset: f32) -> f32 {
    if radius <= 0.5 {
        return 0.0;
    }
    let dy = dist_from_bottom.max(0.0);
    let curve = if radius > dy {
        radius - (radius * radius - (radius - dy) * (radius - dy)).sqrt()
    } else {
        0.0
    };
    curve + border_inset
}

/// Computes the inner-edge Lab underline bar for a visual row so it sits cleanly inside the
/// shared inline pill without poking outside rounded bottom corners.
pub(super) fn lab_underline_rect(raw: RawLineRect, pill: &InlinePillBox) -> Bounds<Pixels> {
    let thickness = metrics::LAB_UNDERLINE_THICKNESS_PX;
    let pill_left = f32::from(pill.bounds.left());
    let pill_right = f32::from(pill.bounds.right());
    let pill_bottom = f32::from(pill.bounds.bottom());
    let ul_y = (raw.bottom - 0.3).min(pill_bottom - thickness - 0.75);
    let dist_from_bottom = (pill_bottom - (ul_y + thickness)).max(0.0);
    let min_l =
        pill_left + corner_x_inset(f32::from(pill.corners.bottom_left), dist_from_bottom, 1.0);
    let max_r =
        pill_right - corner_x_inset(f32::from(pill.corners.bottom_right), dist_from_bottom, 1.0);
    let mut left = raw.left.max(min_l);
    let mut right = raw.right.min(max_r);
    if right < left + 2.0 {
        let mid = (raw.left + raw.right) * 0.5;
        let half = ((raw.right - raw.left) * 0.5).clamp(1.0, 2.0);
        left = (mid - half).max(pill_left + 1.0);
        right = (mid + half).min(pill_right - 1.0).max(left + 1.0);
    }
    Bounds::new(
        point(px(left), px(ul_y)),
        size(px((right - left).max(1.0)), px(thickness)),
    )
}

/// Paints active Lab mark wash pills behind intact text using the shared inline pill geometry,
/// returning the painted pills so the Vim block caret can nest cleanly inside them.
pub(super) fn paint_lab_washes(
    marks: &[LabMark],
    layout: &TextLayout,
    lh: Pixels,
    font_size: f32,
    reveal: LabRevealState,
    window: &mut Window,
) -> Vec<EnclosingPill> {
    let mut painted = Vec::new();
    for lm in marks {
        let Some(wash) = lm.wash else {
            continue;
        };
        let rects = layout.rects_for(lm.range.clone());
        let (_, pill_layout) = inline_pill_layout_for_rects(
            &rects,
            f32::from(lh),
            font_size,
            lm.span == LabMarkSpan::MultiBlock,
        );
        for b in &pill_layout.boxes {
            let t =
                reveal.reveal_t_for_row(f32::from(b.bounds.origin.y), f32::from(b.bounds.bottom()));
            if t <= 0.001 {
                continue;
            }
            window.paint_quad(fill(b.bounds, wash.opacity(t)).corner_radii(b.corners));
            painted.push(EnclosingPill {
                bounds: b.bounds,
                corners: b.corners,
                border_width: 0.0,
            });
        }
    }
    painted
}

/// Paints Lab mark underlines tucked cleanly along the inner bottom edge of the shared inline pill.
pub(super) fn paint_lab_underlines(
    marks: &[LabMark],
    layout: &TextLayout,
    lh: Pixels,
    font_size: f32,
    reveal: LabRevealState,
    window: &mut Window,
) {
    for lm in marks {
        let Some(ul_col) = lm.underline else {
            continue;
        };
        let rects = layout.rects_for(lm.range.clone());
        let (merged, pill_layout) = inline_pill_layout_for_rects(
            &rects,
            f32::from(lh),
            font_size,
            lm.span == LabMarkSpan::MultiBlock,
        );
        for (raw, pill) in merged.iter().zip(&pill_layout.boxes) {
            let t = reveal.reveal_t_for_row(
                f32::from(pill.bounds.origin.y),
                f32::from(pill.bounds.bottom()),
            );
            if t <= 0.001 {
                continue;
            }
            let ul = lab_underline_rect(*raw, pill);
            window.paint_quad(
                fill(ul, ul_col.opacity(t))
                    .corner_radii(px(metrics::LAB_UNDERLINE_THICKNESS_PX * 0.5)),
            );
        }
    }
}

/// Paints inline selection pills for standalone `RichTextElement` text fields and returns them for
/// caret nesting.
#[expect(
    clippy::too_many_arguments,
    reason = "paint helper takes text selection, layout metrics, pill/edge colors, and GPUI window"
)]
pub(super) fn paint_standalone_selection(
    text_empty: bool,
    sel: &Range<usize>,
    bounds: Bounds<Pixels>,
    layout: &TextLayout,
    lh: Pixels,
    font_size: f32,
    pill_color: Hsla,
    edge_color: Hsla,
    window: &mut Window,
) -> Vec<EnclosingPill> {
    if text_empty {
        let pill = Bounds::new(
            point(bounds.left(), bounds.top() + px(3.0)),
            size(px(8.0), (lh - px(6.0)).max(px(10.0))),
        );
        window.paint_quad(fill(pill, pill_color).corner_radii(px(3.0)));
        return Vec::new();
    }
    let rects = layout.rects_for(sel.clone());
    let (_, pill_layout) = inline_pill_layout_for_rects(&rects, f32::from(lh), font_size, false);
    paint_inline_pill_layout(&pill_layout, pill_color, edge_color, window);
    let border_width = match pill_layout.kind {
        InlinePillKind::Single => 1.0,
        InlinePillKind::Multiline => 0.0,
    };
    pill_layout
        .boxes
        .into_iter()
        .map(|b| EnclosingPill {
            bounds: b.bounds,
            corners: b.corners,
            border_width,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_mark_and_selection_share_exact_inline_pill_geometry() {
        let row_rect = Bounds::new(point(px(200.0), px(100.0)), size(px(120.0), px(36.0)));
        let (sel_raw, sel_layout) = inline_pill_layout_for_rects(&[row_rect], 36.0, 20.0, false);
        let (lab_raw, lab_layout) = inline_pill_layout_for_rects(&[row_rect], 36.0, 20.0, false);

        assert_eq!(sel_raw, lab_raw);
        assert_eq!(sel_layout, lab_layout);
        assert_eq!(sel_layout.boxes.len(), 1);

        let pill = sel_layout.boxes[0];
        let glyph_h = 20.0 * metrics::CARET_HEIGHT_RATIO;
        let expected_top =
            ((100.0 + (36.0 - glyph_h) * 0.5 - metrics::SELECTION_PILL_SINGLE_PAD_Y_PX) * 10.0)
                .round()
                / 10.0;
        assert_eq!(
            f32::from(pill.bounds.left()),
            200.0 - metrics::SELECTION_PILL_PAD_X_PX
        );
        assert_eq!(
            f32::from(pill.bounds.right()),
            320.0 + metrics::SELECTION_PILL_PAD_X_PX
        );
        assert_eq!(f32::from(pill.bounds.top()), expected_top);
        assert_eq!(
            pill.corners,
            Corners::all(px(metrics::SELECTION_PILL_RADIUS_PX))
        );
    }

    #[test]
    fn lab_underline_sits_cleanly_inside_rounded_pill_corners() {
        let row_rect = Bounds::new(point(px(200.0), px(100.0)), size(px(120.0), px(36.0)));
        let (merged, layout) = inline_pill_layout_for_rects(&[row_rect], 36.0, 20.0, false);
        let pill = &layout.boxes[0];
        let ul = lab_underline_rect(merged[0], pill);

        let r = f32::from(pill.corners.bottom_left);
        let cx_l = f32::from(pill.bounds.left()) + r;
        let cx_r = f32::from(pill.bounds.right()) - r;
        let cy = f32::from(pill.bounds.bottom()) - r;

        // Vertically inside the pill bottom edge.
        assert!(f32::from(ul.bottom()) < f32::from(pill.bounds.bottom()));
        assert!(f32::from(ul.top()) > f32::from(pill.bounds.top()));

        // Rounded underline endpoints must lie strictly inside both outer pill corner arcs.
        let cap_r = metrics::LAB_UNDERLINE_THICKNESS_PX * 0.5;
        let ul_bot = f32::from(ul.bottom());
        let left_tip_x = f32::from(ul.left()) + cap_r;
        let right_tip_x = f32::from(ul.right()) - cap_r;
        let dl = ((left_tip_x - cx_l).powi(2) + (ul_bot - cy).powi(2)).sqrt();
        let dr = ((right_tip_x - cx_r).powi(2) + (ul_bot - cy).powi(2)).sqrt();
        assert!(dl <= r, "left tip distance {dl} exceeded pill radius {r}");
        assert!(dr <= r, "right tip distance {dr} exceeded pill radius {r}");

        // Narrow 1-char mark never collapses underline to zero width.
        let narrow_rect = Bounds::new(point(px(200.0), px(100.0)), size(px(5.0), px(36.0)));
        let (narrow_raw, narrow_layout) =
            inline_pill_layout_for_rects(&[narrow_rect], 36.0, 20.0, false);
        let narrow_ul = lab_underline_rect(narrow_raw[0], &narrow_layout.boxes[0]);
        assert!(f32::from(narrow_ul.size.width) >= 2.0);
        assert!(narrow_ul.left() > narrow_layout.boxes[0].bounds.left());
        assert!(narrow_ul.right() < narrow_layout.boxes[0].bounds.right());
    }
}
