//! Document-wide selection classification, geometry, and underlay painting ported from
//! `web/src/editor/selection-paint.ts` and `web/styles/editor.css:57-114`.
//!
//! Painted once per frame in an underlay canvas BEFORE the virtualized block list so:
//! - Blockwise selections (triple-click, Vim VisualLine, full-block spans, Cmd+A) paint ONE
//!   unified rounded frame + continuous left rail spanning all selected blocks — never per-block
//!   padded frames that overlap vertically.
//! - Inline selections across wrapped lines or multiple paragraphs compute one unified pill
//!   layout across every selected visual line, keeping flush seams between adjacent lines/blocks
//!   and never mixing a block frame with inline pills.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use editor::{Line, LineKind, VimMode};
use gpui::{Bounds, ContentMask, Corners, Hsla, Pixels, Window, fill, point, px, size};

use super::inline_pill::{EnclosingPill, raw_line_rects_from_layout};
use super::metrics;
use super::text::LayoutCache;
use super::view::BlockSelection;
use crate::chrome::{ThemePalette, hsla_hex_alpha};

/// Palette-derived colors for selection frames, rails, and inline pills (`web/styles/base.css:65-68`).
#[derive(Clone, Copy, Debug)]
pub(super) struct SelectionColors {
    pub pill: Hsla,
    pub edge: Hsla,
    pub wash: Hsla,
    pub rail: Hsla,
}

impl SelectionColors {
    pub(super) fn from_palette(palette: &ThemePalette) -> Self {
        Self {
            pill: hsla_hex_alpha(palette.accent, 0.20),
            edge: hsla_hex_alpha(palette.accent, 0.24),
            wash: hsla_hex_alpha(palette.accent, 0.13),
            rail: hsla_hex_alpha(palette.accent, 0.84),
        }
    }
}

/// One raw visual-line selection rectangle in window coordinates (glyph height, not full line-height).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RawLineRect {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InlinePillKind {
    Single,
    Multiline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct InlinePillBox {
    pub bounds: Bounds<Pixels>,
    pub corners: Corners<Pixels>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct InlinePillLayout {
    pub kind: InlinePillKind,
    pub boxes: Vec<InlinePillBox>,
}

/// Maps a document byte offset to `(block_index, byte_offset_within_block)`.
pub(super) fn byte_to_block_pos(lines: &[Line], byte: usize) -> Option<(usize, usize)> {
    if lines.is_empty() {
        return None;
    }
    let idx = lines.partition_point(|line| line.range.end < byte);
    if let Some(line) = lines.get(idx) {
        return Some((idx, byte.saturating_sub(line.range.start)));
    }
    let last = lines.len() - 1;
    let last_line = &lines[last];
    Some((
        last,
        last_line.range.end.saturating_sub(last_line.range.start),
    ))
}

/// Classifies whether `selection` should paint as ONE unified blockwise frame + rail
/// (`web/src/editor/selection-paint.ts:56-89`) and returns the inclusive `(first_block, last_block)`
/// span when it should.
///
/// Rules:
/// - Vim `VisualLine` (`V`) is always blockwise, even on a single blank line.
/// - Character-wise Vim `Visual` (`v`) NEVER flips into a blockwise frame — reaching a blank
///   line (`end_off == 0`) or the final character of a paragraph (`end_off == end_len`) stays
///   consistent inline pills so moving across paragraphs never flickers.
/// - Other selections (non-Vim triple-click, Cmd+A, full-paragraph spans) must be non-empty,
///   start at offset 0 of `start_block`, and either:
///   - cover the entire single non-empty block (triple-click / `--select block:N`), OR
///   - span multiple blocks and end at offset 0 of `end_block` (trimmed back to `end_block - 1`,
///     matching WebKit triple-click, Shift+Down, and Cmd+A with a trailing blank line) or at/past
///     the end of `end_block`.
/// - Partial selections starting or ending mid-block ALWAYS return `None`, so every block in the
///   selection paints consistently as inline pills (never mixing a block frame with inline pills).
pub(super) fn blockwise_selection_span(
    selection: &Range<usize>,
    lines: &[Line],
    vim_mode: VimMode,
) -> Option<(usize, usize)> {
    if lines.is_empty() || vim_mode == VimMode::Visual {
        return None;
    }
    let (start_block, start_off) = byte_to_block_pos(lines, selection.start)?;
    let (end_block, end_off) = byte_to_block_pos(lines, selection.end)?;

    if vim_mode == VimMode::VisualLine {
        return Some((start_block, end_block.max(start_block)));
    }
    if selection.is_empty() || start_off != 0 {
        return None;
    }
    let end_line = lines.get(end_block)?;
    let end_len = end_line.range.end.saturating_sub(end_line.range.start);

    if end_block == start_block {
        return (end_len > 0 && end_off >= end_len).then_some((start_block, end_block));
    }

    if end_off == 0 {
        return Some((start_block, end_block - 1));
    }
    if end_off >= end_len {
        return Some((start_block, end_block));
    }
    None
}

/// Returns the inclusive `(first_block, last_block)` covered by a non-empty selection, used to
/// anchor the shrinking block frame while morphing `Blockwise -> Inline`.
fn covered_block_span(selection: &Range<usize>, lines: &[Line]) -> Option<(usize, usize)> {
    if lines.is_empty() || selection.is_empty() {
        return None;
    }
    let (start_block, _) = byte_to_block_pos(lines, selection.start)?;
    let (end_block, end_off) = byte_to_block_pos(lines, selection.end)?;
    let last = if end_block > start_block && end_off == 0 {
        end_block - 1
    } else {
        end_block
    };
    Some((start_block, last.max(start_block)))
}

/// Collapses same-line fragments into one visual-line rectangle (`selection-paint.ts:119-138`).
pub(super) fn merge_line_rects(rects: &[RawLineRect]) -> Vec<RawLineRect> {
    let mut merged: Vec<RawLineRect> = Vec::new();
    for &r in rects {
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        if !(height > 0.0 && width > 0.5) {
            continue;
        }
        let mid = r.top + height * 0.5;
        if let Some(prev) = merged.last_mut() {
            let prev_mid = (prev.top + prev.bottom) * 0.5;
            if (mid - prev_mid).abs() <= 4.0_f32.max(height * 0.35) {
                prev.left = prev.left.min(r.left);
                prev.right = prev.right.max(r.right);
                prev.top = prev.top.min(r.top);
                prev.bottom = prev.bottom.max(r.bottom);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

/// Computes single-line bordered pill or multi-line flush-seam pills across all selected visual
/// lines (`web/src/editor/selection-paint.ts:140-229`).
pub(super) fn layout_inline_pills(
    lines: &[RawLineRect],
    force_multiline: bool,
) -> InlinePillLayout {
    if lines.is_empty() {
        return InlinePillLayout {
            kind: InlinePillKind::Single,
            boxes: Vec::new(),
        };
    }

    if lines.len() == 1 && !force_multiline {
        let line = lines[0];
        let pad_x = metrics::SELECTION_PILL_PAD_X_PX;
        let pad_y = metrics::SELECTION_PILL_SINGLE_PAD_Y_PX;
        let radius = px(metrics::SELECTION_PILL_RADIUS_PX);
        let left = ((line.left - pad_x) * 10.0).round() / 10.0;
        let top = ((line.top - pad_y) * 10.0).round() / 10.0;
        let width = (((line.right - line.left + pad_x * 2.0).max(8.0)) * 10.0).round() / 10.0;
        let height = (((line.bottom - line.top + pad_y * 2.0).max(10.0)) * 10.0).round() / 10.0;
        return InlinePillLayout {
            kind: InlinePillKind::Single,
            boxes: vec![InlinePillBox {
                bounds: Bounds::new(point(px(left), px(top)), size(px(width), px(height))),
                corners: Corners::all(radius),
            }],
        };
    }

    let pad_x = metrics::SELECTION_PILL_PAD_X_PX;
    let radius = metrics::SELECTION_PILL_MULTILINE_RADIUS_PX;

    struct Band {
        left: f32,
        right: f32,
        top: f32,
        bottom: f32,
        raw_top: f32,
        raw_bottom: f32,
        raw_height: f32,
    }

    let mut bands: Vec<Band> = lines
        .iter()
        .map(|line| {
            let left = (line.left - pad_x).round();
            let width = (line.right - line.left + pad_x * 2.0).max(8.0).round();
            let raw_height = line.bottom - line.top;
            let outer_pad_y = (raw_height * 0.14).round().clamp(2.0, 4.0);
            Band {
                left,
                right: left + width,
                top: (line.top - outer_pad_y).round(),
                bottom: (line.bottom + outer_pad_y).round(),
                raw_top: line.top,
                raw_bottom: line.bottom,
                raw_height,
            }
        })
        .collect();

    let mut touch_below = vec![false; bands.len()];
    for i in 0..bands.len().saturating_sub(1) {
        let gap = bands[i + 1].raw_top - bands[i].raw_bottom;
        let max_h = bands[i].raw_height.max(bands[i + 1].raw_height);
        let overlap_x =
            bands[i].right.min(bands[i + 1].right) - bands[i].left.max(bands[i + 1].left);
        // Consecutive visual lines (wrapped or adjacent blocks) sit well under one glyph height
        // apart; blank paragraph separators leave a gap wider than a full line.
        if gap <= max_h * 0.9 && overlap_x >= 2.0 {
            touch_below[i] = true;
            let seam = ((bands[i].raw_bottom + bands[i + 1].raw_top) * 0.5).round();
            bands[i].bottom = seam;
            bands[i + 1].top = seam;
        } else if bands[i].bottom > bands[i + 1].top {
            // Tightly stacked blocks with horizontally disjoint spans: keep rounded corners
            // (`touch_below == false`) while preventing any vertical projection overlap.
            let seam = ((bands[i].raw_bottom + bands[i + 1].raw_top) * 0.5).round();
            bands[i].bottom = seam;
            bands[i + 1].top = seam;
        }
    }

    let corner = |overhang: f32| -> Pixels {
        if overhang >= 3.0 {
            px(radius.min(overhang.floor()))
        } else {
            px(0.0)
        }
    };

    let boxes = bands
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let prev = (i > 0 && touch_below[i - 1]).then(|| &bands[i - 1]);
            let next = touch_below[i].then(|| &bands[i + 1]);
            let corners = Corners {
                top_left: prev.map_or(px(radius), |p| corner(p.left - b.left)),
                top_right: prev.map_or(px(radius), |p| corner(b.right - p.right)),
                bottom_right: next.map_or(px(radius), |n| corner(b.right - n.right)),
                bottom_left: next.map_or(px(radius), |n| corner(n.left - b.left)),
            };
            InlinePillBox {
                bounds: Bounds::new(
                    point(px(b.left), px(b.top)),
                    size(px(b.right - b.left), px((b.bottom - b.top).max(10.0))),
                ),
                corners,
            }
        })
        .collect();

    InlinePillLayout {
        kind: InlinePillKind::Multiline,
        boxes,
    }
}

/// Paints an [`InlinePillLayout`] (used by both [`EditorView`] and [`RichTextElement`] text fields).
pub(super) fn paint_inline_pill_layout(
    layout: &InlinePillLayout,
    pill_color: Hsla,
    edge_color: Hsla,
    window: &mut Window,
) {
    match layout.kind {
        InlinePillKind::Single => {
            for b in &layout.boxes {
                window.paint_quad(
                    fill(b.bounds, pill_color)
                        .corner_radii(b.corners)
                        .border_widths(px(1.0))
                        .border_color(edge_color),
                );
            }
        }
        InlinePillKind::Multiline => {
            for b in &layout.boxes {
                window.paint_quad(fill(b.bounds, pill_color).corner_radii(b.corners));
            }
        }
    }
}

pub(super) fn block_outer_pad_y(kind: LineKind) -> f32 {
    match kind {
        LineKind::Code => metrics::CODE_BLOCK_PAD_Y_PX,
        LineKind::Quote => 6.0,
        _ => 0.0,
    }
}

/// Unified paragraph-frame rectangle shared by whole-paragraph blockwise selection and
/// `HoverTint::Paragraph` (`SELECTION_FRAME_PAD_X_PX`, `SELECTION_FRAME_PAD_Y_PX`,
/// `SELECTION_FRAME_RADIUS_PX`), so both align pixel-for-pixel when active together.
pub(super) fn paragraph_frame_bounds(
    col_left: Pixels,
    col_w: Pixels,
    top: Pixels,
    bottom: Pixels,
) -> Bounds<Pixels> {
    let pad_x = px(metrics::SELECTION_FRAME_PAD_X_PX);
    let pad_y = px(metrics::SELECTION_FRAME_PAD_Y_PX);
    let frame_top = top - pad_y;
    let frame_bottom = bottom + pad_y;
    Bounds::new(
        point(col_left - pad_x, frame_top),
        size(
            col_w + pad_x * 2.0,
            (frame_bottom - frame_top).max(px(12.0)),
        ),
    )
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn scale_alpha(color: Hsla, factor: f32) -> Hsla {
    Hsla {
        a: (color.a * factor.clamp(0.0, 1.0)).clamp(0.0, 1.0),
        ..color
    }
}

/// Interpolates `(pad_x, pad_y, corner_radius)` smoothly from pill-tight padding (`t = 0.0`)
/// to full blockwise frame padding (`t = 1.0`).
pub(super) fn morph_frame_metrics(t: f32) -> (f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    (
        lerp(
            metrics::SELECTION_PILL_PAD_X_PX,
            metrics::SELECTION_FRAME_PAD_X_PX,
            t,
        ),
        lerp(
            metrics::SELECTION_PILL_SINGLE_PAD_Y_PX,
            metrics::SELECTION_FRAME_PAD_Y_PX,
            t,
        ),
        lerp(
            metrics::SELECTION_PILL_MULTILINE_RADIUS_PX,
            metrics::SELECTION_FRAME_RADIUS_PX,
            t,
        ),
    )
}

/// Computes the ONE unified blockwise selection frame + continuous left rail spanning
/// `first_block..=last_block` (`web/src/editor/selection-paint.ts:332-352`).
///
/// `morph_t` smoothly interpolates frame padding from pill-tight (`0.0`) to full blockwise
/// frame (`1.0`). When `first_block` or `last_block` is scrolled off-screen in the virtualized
/// list, the frame extends cleanly past the viewport edge.
#[expect(
    clippy::too_many_arguments,
    reason = "pure frame calculation keeps block bounds, layout cache, viewport geometry, and morph factor explicit"
)]
fn compute_blockwise_frame(
    first_block: usize,
    last_block: usize,
    lines: &[Line],
    cache: &LayoutCache,
    viewport: Bounds<Pixels>,
    col_left: Pixels,
    col_w: Pixels,
    morph_t: f32,
) -> Option<BlockSelection> {
    let map = cache.borrow();
    let mut vis_first: Option<usize> = None;
    let mut vis_last: Option<usize> = None;
    for &bi in map.keys() {
        if bi >= first_block && bi <= last_block {
            vis_first = Some(vis_first.map_or(bi, |cur| cur.min(bi)));
            vis_last = Some(vis_last.map_or(bi, |cur| cur.max(bi)));
        }
    }
    let (vf, vl) = (vis_first?, vis_last?);
    let first_layout = map.get(&vf)?;
    let last_layout = map.get(&vl)?;

    let (pad_x_f, pad_y_f, _) = morph_frame_metrics(morph_t);
    let pad_x = px(pad_x_f);
    let pad_y = px(pad_y_f);
    let offscreen_bleed = px(metrics::SELECTION_FRAME_RADIUS_PX + 2.0);

    let content_top =
        first_layout.bounds().top() - px(lines.get(vf).map_or(0.0, |l| block_outer_pad_y(l.kind)));
    let content_bottom = last_layout.bounds().bottom()
        + px(lines.get(vl).map_or(0.0, |l| block_outer_pad_y(l.kind)));

    let frame_top = if vf == first_block {
        content_top - pad_y
    } else {
        viewport.top() - offscreen_bleed
    };
    let frame_bottom = if vl == last_block {
        content_bottom + pad_y
    } else {
        viewport.bottom() + offscreen_bleed
    };

    let frame_h = (frame_bottom - frame_top).max(px(12.0));
    let frame = Bounds::new(
        point(col_left - pad_x, frame_top),
        size(col_w + pad_x * 2.0, frame_h),
    );
    let rail_inset = px((f32::from(frame_h) * 0.15).floor().clamp(2.0, 6.0));
    let rail = Bounds::new(
        point(col_left - pad_x, frame_top + rail_inset),
        size(
            px(metrics::SELECTION_RAIL_WIDTH_PX),
            (frame_h - rail_inset * 2.0).max(px(4.0)),
        ),
    );
    Some(BlockSelection { frame, rail })
}

/// Inputs for painting an active Vim visual yank highlight in the underlay canvas.
#[derive(Clone, Debug)]
pub(super) struct YankFlashPaint {
    pub range: Range<usize>,
    pub linewise: bool,
    pub alpha: f32,
    pub flash_hex: u32,
}

/// Inputs for painting the document-wide selection underlay in `EditorView`.
pub(super) struct EditorSelectionPaint {
    pub selection: Range<usize>,
    pub vim_mode: VimMode,
    /// Smooth morph progress (`0.0` = pure inline pills, `1.0` = pure blockwise frame).
    pub selection_mode_t: f32,
    /// Cross-fade inline pills `(1 - t)` with the morphing frame `(t)` while `0 < t < 1`.
    pub cross_fade_pills: bool,
    /// Fallback block span for morphing a blockwise frame back into inline pills.
    pub morph_block_span: Option<(usize, usize)>,
    pub col_left: f32,
    pub col_w: f32,
    pub colors: SelectionColors,
    pub lines: Rc<Vec<Line>>,
    pub cache: LayoutCache,
    pub block_selection_out: Rc<Cell<Option<BlockSelection>>>,
    pub painted_pills_out: Rc<RefCell<Vec<EnclosingPill>>>,
    pub yank_flash: Option<YankFlashPaint>,
    #[cfg(feature = "test-support")]
    pub selection_rects_out: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

/// Paints the active document selection once across all visible blocks (underneath text),
/// plus any active Vim visual yank flash highlight.
pub(super) fn paint_editor_selection(
    params: &EditorSelectionPaint,
    viewport: Bounds<Pixels>,
    window: &mut Window,
) {
    let has_sel = !params.selection.is_empty() || params.vim_mode == VimMode::VisualLine;
    let has_flash = params.yank_flash.as_ref().is_some_and(|f| f.alpha > 0.002);
    if !has_sel && !has_flash {
        return;
    }

    window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
        if has_sel {
            paint_selection_inner(params, viewport, window);
        }
        if let Some(flash) = &params.yank_flash
            && flash.alpha > 0.002
        {
            paint_yank_flash_inner(params, flash, viewport, window);
        }
    });
}

fn paint_selection_inner(
    params: &EditorSelectionPaint,
    viewport: Bounds<Pixels>,
    window: &mut Window,
) {
    let block_span = blockwise_selection_span(&params.selection, &params.lines, params.vim_mode);
    let is_blockwise = block_span.is_some();
    let t = params.selection_mode_t.clamp(0.0, 1.0);

    let frame_span = block_span.or_else(|| {
        (t > 0.002)
            .then(|| {
                covered_block_span(&params.selection, &params.lines).or(params.morph_block_span)
            })
            .flatten()
    });
    let frame_geom = frame_span.and_then(|(first_block, last_block)| {
        compute_blockwise_frame(
            first_block,
            last_block,
            &params.lines,
            &params.cache,
            viewport,
            viewport.origin.x + px(params.col_left),
            px(params.col_w),
            t,
        )
    });

    let pill_alpha = if !is_blockwise {
        if t <= 0.001 { 1.0 } else { 1.0 - t }
    } else if params.cross_fade_pills && t < 0.999 {
        1.0 - t
    } else {
        0.0
    };

    if !params.selection.is_empty() && (pill_alpha > 0.002 || !is_blockwise) {
        let (merged, has_offscreen) =
            collect_inline_rects(&params.selection, &params.lines, &params.cache);
        if !merged.is_empty() {
            let mut pill_layout = layout_inline_pills(&merged, has_offscreen);
            #[cfg(feature = "test-support")]
            if !is_blockwise {
                let mut out = params.selection_rects_out.borrow_mut();
                for b in &pill_layout.boxes {
                    out.push(b.bounds);
                }
            }
            if pill_alpha > 0.002 {
                // While morphing with a block frame, nestle every pill inside the morphing
                // frame's horizontal edges so trailing wrap-space overhang never pokes past
                // the frame border mid-transition.
                if let Some(bs) = frame_geom
                    && t > 0.002
                {
                    let inner_left = bs.frame.left() + px(1.0);
                    let inner_right = bs.frame.right() - px(1.0);
                    for b in &mut pill_layout.boxes {
                        let left = b.bounds.left().max(inner_left);
                        let right = b.bounds.right().min(inner_right).max(left);
                        b.bounds.origin.x = left;
                        b.bounds.size.width = right - left;
                    }
                }
                paint_inline_pill_layout(
                    &pill_layout,
                    scale_alpha(params.colors.pill, pill_alpha),
                    scale_alpha(params.colors.edge, pill_alpha),
                    window,
                );
                let border_width = match pill_layout.kind {
                    InlinePillKind::Single => 1.0,
                    InlinePillKind::Multiline => 0.0,
                };
                let mut pills_out = params.painted_pills_out.borrow_mut();
                for b in &pill_layout.boxes {
                    pills_out.push(EnclosingPill {
                        bounds: b.bounds,
                        corners: b.corners,
                        border_width,
                    });
                }
            }
        }
    }

    if let Some(bs) = frame_geom {
        let frame_alpha = if is_blockwise && !params.cross_fade_pills {
            0.35 + 0.65 * t
        } else {
            t
        };
        if frame_alpha > 0.002 {
            let (_, _, radius) = morph_frame_metrics(t);
            window.paint_quad(
                fill(bs.frame, scale_alpha(params.colors.wash, frame_alpha))
                    .corner_radii(px(radius))
                    .border_widths(px(1.0))
                    .border_color(scale_alpha(params.colors.edge, frame_alpha)),
            );
            window.paint_quad(
                fill(bs.rail, scale_alpha(params.colors.rail, frame_alpha)).corner_radii(px(2.0)),
            );
        }
        if is_blockwise {
            params.block_selection_out.set(Some(bs));
        }
    }
}

fn paint_yank_flash_inner(
    params: &EditorSelectionPaint,
    flash: &YankFlashPaint,
    viewport: Bounds<Pixels>,
    window: &mut Window,
) {
    let wash = hsla_hex_alpha(flash.flash_hex, flash.alpha);
    let edge = hsla_hex_alpha(flash.flash_hex, (flash.alpha * 1.45).min(0.85));
    let rail = hsla_hex_alpha(flash.flash_hex, (flash.alpha * 2.4).min(0.95));

    if flash.linewise
        && let Some((first_block, last_block)) =
            blockwise_selection_span(&flash.range, &params.lines, VimMode::VisualLine)
    {
        if let Some(bs) = compute_blockwise_frame(
            first_block,
            last_block,
            &params.lines,
            &params.cache,
            viewport,
            viewport.origin.x + px(params.col_left),
            px(params.col_w),
            1.0,
        ) {
            window.paint_quad(
                fill(bs.frame, wash)
                    .corner_radii(px(metrics::SELECTION_FRAME_RADIUS_PX))
                    .border_widths(px(1.0))
                    .border_color(edge),
            );
            window.paint_quad(fill(bs.rail, rail).corner_radii(px(2.0)));
        }
        return;
    }

    if flash.range.is_empty() {
        return;
    }
    let (merged, has_offscreen) = collect_inline_rects(&flash.range, &params.lines, &params.cache);
    if merged.is_empty() {
        return;
    }
    let pill_layout = layout_inline_pills(&merged, has_offscreen);
    paint_inline_pill_layout(&pill_layout, wash, edge, window);
}

fn collect_inline_rects(
    range: &Range<usize>,
    lines: &[Line],
    cache: &LayoutCache,
) -> (Vec<RawLineRect>, bool) {
    let map = cache.borrow();
    let mut visible_ids: Vec<usize> = map.keys().copied().collect();
    visible_ids.sort_unstable();
    let min_vis = visible_ids.first().copied();
    let max_vis = visible_ids.last().copied();

    let mut has_offscreen = false;
    if let (Some(lo_vis), Some(hi_vis)) = (min_vis, max_vis) {
        for (bi, line) in lines.iter().enumerate() {
            if bi >= lo_vis && bi <= hi_vis {
                continue;
            }
            if line.range.is_empty() {
                continue;
            }
            if range.start < line.range.end && range.end > line.range.start {
                has_offscreen = true;
                break;
            }
        }
    }

    let mut raw_rects: Vec<RawLineRect> = Vec::new();
    for bi in visible_ids {
        let Some(line) = lines.get(bi) else {
            continue;
        };
        let block_len = line.range.end.saturating_sub(line.range.start);
        if block_len == 0 || range.end <= line.range.start || range.start >= line.range.end {
            continue;
        }
        let lo = range.start.saturating_sub(line.range.start).min(block_len);
        let hi = range.end.saturating_sub(line.range.start).min(block_len);
        if lo >= hi {
            continue;
        }
        let Some(layout) = map.get(&bi) else {
            continue;
        };
        let row_rects = layout.rects_for(lo..hi);
        raw_rects.extend(raw_line_rects_from_layout(
            &row_rects,
            f32::from(layout.line_height()),
            layout.font_size(),
        ));
    }
    (merge_line_rects(&raw_rects), has_offscreen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_lines(texts: &[&str]) -> Vec<Line> {
        let mut at = 0usize;
        texts
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if i > 0 {
                    at += 1; // '\n' separator
                }
                let start = at;
                at += s.len();
                Line {
                    range: start..at,
                    kind: if s.is_empty() {
                        LineKind::Blank
                    } else {
                        LineKind::Paragraph
                    },
                    group: None,
                }
            })
            .collect()
    }

    #[test]
    fn blockwise_span_matches_original_selection_paint_rules() {
        let lines = make_lines(&["First line", "", "Second line", ""]);
        // Offsets:
        // block 0: 0..10 ("First line")
        // block 1: 11..11 ("")
        // block 2: 12..23 ("Second line")
        // block 3: 24..24 ("")

        // Vim VisualLine: always blockwise, even on single blank line
        assert_eq!(
            blockwise_selection_span(&(0..10), &lines, VimMode::VisualLine),
            Some((0, 0))
        );
        assert_eq!(
            blockwise_selection_span(&(11..11), &lines, VimMode::VisualLine),
            Some((1, 1))
        );
        assert_eq!(
            blockwise_selection_span(&(0..24), &lines, VimMode::VisualLine),
            Some((0, 3))
        );

        // Vim Visual (character-wise `v`): NEVER hijacked into a blockwise frame, even on
        // full-paragraph spans or blank-line boundaries
        assert_eq!(
            blockwise_selection_span(&(0..10), &lines, VimMode::Visual),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..11), &lines, VimMode::Visual),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..12), &lines, VimMode::Visual),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..23), &lines, VimMode::Visual),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..24), &lines, VimMode::Visual),
            None
        );

        // Single-block triple-click (non-Vim)
        assert_eq!(
            blockwise_selection_span(&(0..10), &lines, VimMode::Off),
            Some((0, 0))
        );
        assert_eq!(
            blockwise_selection_span(&(12..23), &lines, VimMode::Off),
            Some((2, 2))
        );

        // Multi-block full span and Cmd+A with trailing blank line trimmed
        assert_eq!(
            blockwise_selection_span(&(0..23), &lines, VimMode::Off),
            Some((0, 2))
        );
        assert_eq!(
            blockwise_selection_span(&(0..24), &lines, VimMode::Off),
            Some((0, 2))
        );

        // Shift+Down from start of block 0 to start of block 1 / block 2
        assert_eq!(
            blockwise_selection_span(&(0..11), &lines, VimMode::Off),
            Some((0, 0))
        );
        assert_eq!(
            blockwise_selection_span(&(0..12), &lines, VimMode::Off),
            Some((0, 1))
        );

        // Partial selections NEVER classify as blockwise (prevents mixed frame + pills)
        assert_eq!(
            blockwise_selection_span(&(3..10), &lines, VimMode::Off),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(4..23), &lines, VimMode::Off),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..17), &lines, VimMode::Off),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..5), &lines, VimMode::Off),
            None
        );
        assert_eq!(
            blockwise_selection_span(&(0..0), &lines, VimMode::Off),
            None
        );
    }

    #[test]
    fn blockwise_span_for_adjacent_heading_and_paragraph() {
        let lines = make_lines(&["My Agentic Coding workflow", "Late 2026 version"]);
        // block 0: 0..26, block 1: 27..44
        // Full both blocks -> ONE unified span (0, 1)
        assert_eq!(
            blockwise_selection_span(&(0..44), &lines, VimMode::Off),
            Some((0, 1))
        );
        // Start of heading to mid-subtitle -> NOT blockwise (consistent inline pills)
        assert_eq!(
            blockwise_selection_span(&(0..35), &lines, VimMode::Off),
            None
        );
        // Mid-heading to end of subtitle -> NOT blockwise
        assert_eq!(
            blockwise_selection_span(&(3..44), &lines, VimMode::Off),
            None
        );
        // Vim character-wise Visual across both full blocks stays inline pills
        assert_eq!(
            blockwise_selection_span(&(0..44), &lines, VimMode::Visual),
            None
        );
    }

    #[test]
    fn morph_frame_metrics_interpolates_from_pill_tight_to_full_frame() {
        let (px0, py0, r0) = morph_frame_metrics(0.0);
        assert_eq!(px0, metrics::SELECTION_PILL_PAD_X_PX);
        assert_eq!(py0, metrics::SELECTION_PILL_SINGLE_PAD_Y_PX);
        assert_eq!(r0, metrics::SELECTION_PILL_MULTILINE_RADIUS_PX);

        let (pxm, pym, rm) = morph_frame_metrics(0.5);
        assert!(
            (pxm - (metrics::SELECTION_PILL_PAD_X_PX + metrics::SELECTION_FRAME_PAD_X_PX) * 0.5)
                .abs()
                < 1e-5
        );
        assert!(
            (pym - (metrics::SELECTION_PILL_SINGLE_PAD_Y_PX + metrics::SELECTION_FRAME_PAD_Y_PX)
                * 0.5)
                .abs()
                < 1e-5
        );
        assert!(
            (rm - (metrics::SELECTION_PILL_MULTILINE_RADIUS_PX
                + metrics::SELECTION_FRAME_RADIUS_PX)
                * 0.5)
                .abs()
                < 1e-5
        );

        let (px1, py1, r1) = morph_frame_metrics(1.0);
        assert_eq!(px1, metrics::SELECTION_FRAME_PAD_X_PX);
        assert_eq!(py1, metrics::SELECTION_FRAME_PAD_Y_PX);
        assert_eq!(r1, metrics::SELECTION_FRAME_RADIUS_PX);
    }

    #[test]
    fn merge_line_rects_collapses_same_line_fragments_and_filters_slivers() {
        let merged = merge_line_rects(&[
            RawLineRect {
                left: 100.0,
                right: 180.0,
                top: 20.0,
                bottom: 48.0,
            },
            RawLineRect {
                left: 180.0,
                right: 260.0,
                top: 21.0,
                bottom: 47.0,
            },
            RawLineRect {
                left: 260.0,
                right: 260.2,
                top: 20.0,
                bottom: 48.0,
            },
            RawLineRect {
                left: 100.0,
                right: 210.0,
                top: 56.0,
                bottom: 84.0,
            },
        ]);
        assert_eq!(
            merged,
            vec![
                RawLineRect {
                    left: 100.0,
                    right: 260.0,
                    top: 20.0,
                    bottom: 48.0,
                },
                RawLineRect {
                    left: 100.0,
                    right: 210.0,
                    top: 56.0,
                    bottom: 84.0,
                },
            ]
        );
    }

    #[test]
    fn layout_inline_pills_flush_seams_no_overlap_and_blank_line_gaps() {
        // Single-line pill
        let single = layout_inline_pills(
            &[RawLineRect {
                left: 140.0,
                right: 220.0,
                top: 70.0,
                bottom: 96.0,
            }],
            false,
        );
        assert_eq!(single.kind, InlinePillKind::Single);
        assert_eq!(single.boxes.len(), 1);
        assert_eq!(single.boxes[0].corners, Corners::all(px(5.0)));

        // Multi-line across wrapped lines + blank line + adjacent paragraph
        let multi = layout_inline_pills(
            &[
                RawLineRect {
                    left: 180.0,
                    right: 820.0,
                    top: 70.0,
                    bottom: 96.0,
                },
                RawLineRect {
                    left: 100.0,
                    right: 860.0,
                    top: 106.0,
                    bottom: 132.0,
                },
                RawLineRect {
                    left: 100.0,
                    right: 440.0,
                    top: 178.0,
                    bottom: 204.0,
                },
                RawLineRect {
                    left: 100.0,
                    right: 620.0,
                    top: 214.0,
                    bottom: 240.0,
                },
            ],
            false,
        );
        assert_eq!(multi.kind, InlinePillKind::Multiline);
        assert_eq!(multi.boxes.len(), 4);

        let b = &multi.boxes;
        // Flush seam between line 0 & line 1 (zero overlap, zero gap)
        assert_eq!(b[0].bounds.bottom(), b[1].bounds.top());
        assert_eq!(
            b[0].corners,
            Corners {
                top_left: px(4.0),
                top_right: px(4.0),
                bottom_right: px(0.0),
                bottom_left: px(0.0),
            }
        );
        assert_eq!(b[1].corners, Corners::all(px(4.0)));

        // Preserves blank-line gap between line 1 & line 2
        assert!(f32::from(b[2].bounds.top() - b[1].bounds.bottom()) > 20.0);

        // Flush seam between adjacent paragraphs (line 2 & line 3)
        assert_eq!(b[2].bounds.bottom(), b[3].bounds.top());
        assert_eq!(
            b[2].corners,
            Corners {
                top_left: px(4.0),
                top_right: px(4.0),
                bottom_right: px(0.0),
                bottom_left: px(0.0),
            }
        );
        assert_eq!(
            b[3].corners,
            Corners {
                top_left: px(0.0),
                top_right: px(4.0),
                bottom_right: px(4.0),
                bottom_left: px(4.0),
            }
        );

        // Tightly stacked heading + subtitle with disjoint horizontal ranges: zero vertical overlap
        let tight_disjoint = layout_inline_pills(
            &[
                RawLineRect {
                    left: 500.0,
                    right: 620.0,
                    top: 100.0,
                    bottom: 144.0,
                },
                RawLineRect {
                    left: 100.0,
                    right: 200.0,
                    top: 150.0,
                    bottom: 179.0,
                },
            ],
            false,
        );
        assert_eq!(tight_disjoint.boxes.len(), 2);
        assert!(
            tight_disjoint.boxes[1].bounds.top() >= tight_disjoint.boxes[0].bounds.bottom(),
            "disjoint tight lines must never overlap vertically: {:?}",
            tight_disjoint.boxes
        );
        assert_eq!(tight_disjoint.boxes[0].corners, Corners::all(px(4.0)));
        assert_eq!(tight_disjoint.boxes[1].corners, Corners::all(px(4.0)));
    }

    #[test]
    fn paragraph_frame_bounds_matches_selection_frame_metrics() {
        let frame = paragraph_frame_bounds(px(200.0), px(780.0), px(120.0), px(228.0));
        assert_eq!(
            f32::from(frame.origin.x),
            200.0 - metrics::SELECTION_FRAME_PAD_X_PX
        );
        assert_eq!(
            f32::from(frame.size.width),
            780.0 + metrics::SELECTION_FRAME_PAD_X_PX * 2.0
        );
        assert_eq!(
            f32::from(frame.origin.y),
            120.0 - metrics::SELECTION_FRAME_PAD_Y_PX
        );
        assert_eq!(
            f32::from(frame.bottom()),
            228.0 + metrics::SELECTION_FRAME_PAD_Y_PX
        );
    }
}
