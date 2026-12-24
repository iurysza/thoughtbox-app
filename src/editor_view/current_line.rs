//! Active-line highlight underlay: subtle shaded column band plus a delicate vertical
//! tapered indicator in the left margin.
//!
//! Painted strictly in the underlay canvas from the already-populated [`LayoutCache`]
//! (zero text re-shaping, zero `ShapedBlockCache` invalidation).

#[cfg(feature = "test-support")]
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use editor::{Line, VimMode};
use gpui::{
    Bounds, ContentMask, Corners, Edges, Hsla, PathBuilder, Pixels, Window, fill, point, px, size,
};

use super::inline_pill::EnclosingPill;
use super::metrics;
use super::selection::byte_to_block_pos;
use super::text::{LayoutCache, Row};
use super::view::EditorView;
use crate::chrome::{ThemePalette, hsla_hex_alpha};

/// Horizontal padding of the shaded active-line band past the text column edges.
/// Matches [`metrics::SELECTION_FRAME_PAD_X_PX`] so active-line bands, paragraph hover tints,
/// and whole-paragraph selection frames share one unified left/right column grid.
pub(super) const BAND_PAD_X: f32 = metrics::SELECTION_FRAME_PAD_X_PX;
/// Corner radius of the shaded active-line band.
pub(super) const BAND_RADIUS: f32 = 6.0;
/// Center offset of the tapered vertical indicator to the left of `col_left`.
///
/// Nestled cleanly along the inner left edge of the `-14px` band (matching the block-selection
/// rail axis) while staying ~4px clear of paragraph-alternative margin bars (`PARAGRAPH_LEFT = 19.1`,
/// right edge ~`17.7` px left of text), guaranteeing zero visual collision.
pub(super) const INDICATOR_OFFSET_X: f32 = metrics::SELECTION_FRAME_PAD_X_PX - 1.2;
/// Peak stroke width of the tapered vertical indicator at its midpoint.
pub(super) const INDICATOR_WIDTH: f32 = 1.8;
/// Slight vertical inset inside the band so tapered tips rest cleanly inside rounded corners.
const INDICATOR_INSET_Y: f32 = 1.5;
/// Fraction of indicator height tapered smoothly at each end (top and bottom).
const TAPER_FRAC: f32 = 0.30;
/// Number of trapezoid slices per tapered end for smooth Retina anti-aliasing.
const TAPER_STEPS: usize = 6;

/// Palette-derived colors for the active-line band and its left tapered indicator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CurrentLineColors {
    pub band: Hsla,
    pub indicator: Hsla,
}

impl CurrentLineColors {
    pub(super) fn from_palette(palette: &ThemePalette, translucent: bool) -> Self {
        let band = if !palette.dark {
            // Subtle warm/cool darker wash matching the theme's ink over light paper.
            hsla_hex_alpha(palette.text, 0.055)
        } else {
            let r = (palette.bg >> 16) & 0xff;
            let g = (palette.bg >> 8) & 0xff;
            let b = palette.bg & 0xff;
            let bg_max = r.max(g).max(b);
            if translucent || bg_max >= 36 {
                // Dark recess over mid-dark themes (Catppuccin, Nord, Gruvbox, etc.) and glass.
                Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 0.24,
                }
            } else {
                // Near-black opaque grounds (e.g. Thoughtbox Dark `#050a1c`) have almost no room
                // darker than `#000000`, so lift gently toward the theme's recessed popover tone.
                hsla_hex_alpha(palette.popover, 0.62)
            }
        };
        let indicator = hsla_hex_alpha(palette.accent, if palette.dark { 0.74 } else { 0.68 });
        Self { band, indicator }
    }
}

/// Window-space geometry of the active-line band and its left vertical tapered indicator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CurrentLineGeometry {
    pub band: Bounds<Pixels>,
    pub indicator_x: f32,
    pub indicator_top: f32,
    pub indicator_bottom: f32,
}

/// Inputs for painting the active-line highlight in the [`EditorView`] underlay canvas.
pub(super) struct CurrentLinePaint {
    pub enabled: bool,
    pub read_mode: bool,
    pub active_panel: bool,
    pub selection: Range<usize>,
    pub vim_mode: VimMode,
    pub caret_byte: usize,
    pub at_row_end: bool,
    pub col_left: f32,
    pub col_w: f32,
    pub colors: CurrentLineColors,
    pub lines: Rc<Vec<Line>>,
    pub cache: LayoutCache,
    #[cfg(feature = "test-support")]
    pub geom_out: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EditorView {
    pub(super) fn build_current_line_paint(
        &self,
        selection: &Range<usize>,
        col_left: f32,
        col_w: f32,
        palette: &ThemePalette,
        lines: Rc<Vec<Line>>,
    ) -> CurrentLinePaint {
        let vim_mode = self.doc.vim_mode();
        let block_caret = matches!(
            vim_mode,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        );
        CurrentLinePaint {
            enabled: self.opts.prefs.highlight_current_line,
            read_mode: self.opts.mode.is_read_mode(),
            active_panel: self.opts.active_panel_vid.is_some(),
            selection: selection.clone(),
            vim_mode,
            caret_byte: if block_caret {
                self.doc.vim_cursor()
            } else {
                selection.start
            },
            at_row_end: !block_caret && self.at_row_end,
            col_left,
            col_w,
            colors: CurrentLineColors::from_palette(palette, self.opts.prefs.translucent),
            lines,
            cache: self.cache.clone(),
            #[cfg(feature = "test-support")]
            geom_out: self.current_line_geom.clone(),
        }
    }
}

/// Returns whether the active-line highlight should paint for the current editor state.
pub(super) fn should_paint_current_line(
    enabled: bool,
    read_mode: bool,
    selection: &Range<usize>,
    vim_mode: VimMode,
    active_panel: bool,
) -> bool {
    enabled
        && !read_mode
        && !active_panel
        && selection.is_empty()
        && !matches!(vim_mode, VimMode::Visual | VimMode::VisualLine)
}

/// Computed bounds and corner radii for the Vim Normal/Visual block caret.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BlockCaretGeometry {
    pub bounds: Bounds<Pixels>,
    pub corners: Corners<Pixels>,
}

const STANDALONE_BLOCK_CARET_RADIUS_PX: f32 = 1.5;
const BLOCK_CARET_ACCENT_H_PX: f32 = 1.5;

fn concentric_caret_radius(outer_r: Pixels, inset: f32, max_r: f32) -> Pixels {
    let r = f32::from(outer_r);
    if r <= 0.5 {
        px(0.0)
    } else {
        px((r - inset).max(2.0_f32.min(r)).min(max_r))
    }
}

/// Finds the enclosing inline pill (if any) containing the raw block-caret bounds.
pub(super) fn find_enclosing_pill(
    raw: Bounds<Pixels>,
    pills: &[EnclosingPill],
) -> Option<EnclosingPill> {
    let raw_l = f32::from(raw.left());
    let raw_r = f32::from(raw.right());
    let cy = f32::from(raw.top() + raw.size.height * 0.5);
    pills.iter().copied().find(|p| {
        let pl = f32::from(p.bounds.left());
        let pr = f32::from(p.bounds.right());
        let pt = f32::from(p.bounds.top());
        let pb = f32::from(p.bounds.bottom());
        cy >= pt && cy <= pb && raw_r > pl + 0.5 && raw_l < pr - 0.5
    })
}

/// Computes Vim block-caret bounds and corner radii, nesting cleanly inside an enclosing inline
/// selection/Lab pill when present:
/// - Matches the pill's inner vertical height (`inset = pill.border_width`) so there is no uneven
///   top/bottom sliver gap.
/// - Snaps flush to the pill's inner left/right edge when touching that edge (within `pad_x`),
///   using concentric corner radii (`(pill_radius - inset).max(2.0)`) on the outer touching corners.
/// - Uses square (`0.0`) inner corners where flush against straight horizontal pill borders so no
///   tiny dark corner notch appears.
/// - Leaves standalone block carets (no enclosing pill) crisp with `1.5px` rounding.
pub(super) fn compute_block_caret_geometry(
    raw: Bounds<Pixels>,
    enclosing: Option<EnclosingPill>,
) -> BlockCaretGeometry {
    let Some(pill) = enclosing else {
        return BlockCaretGeometry {
            bounds: raw,
            corners: Corners::all(px(STANDALONE_BLOCK_CARET_RADIUS_PX)),
        };
    };

    let raw_l = f32::from(raw.left());
    let raw_r = f32::from(raw.right());
    let pl = f32::from(pill.bounds.left());
    let pr = f32::from(pill.bounds.right());
    let pt = f32::from(pill.bounds.top());
    let pb = f32::from(pill.bounds.bottom());

    let inset = pill.border_width.max(0.0);
    let inner_l = pl + inset;
    let inner_r = (pr - inset).max(inner_l + 2.0);
    let inner_t = pt + inset;
    let inner_b = (pb - inset).max(inner_t + 4.0);

    let edge_tol = metrics::SELECTION_PILL_PAD_X_PX + 1.25;
    let touches_left = (raw_l - pl) <= edge_tol;
    let touches_right = (pr - raw_r) <= edge_tol;

    let mut left = if touches_left {
        inner_l
    } else {
        raw_l.clamp(inner_l, inner_r)
    };
    let mut right = if touches_right {
        inner_r
    } else {
        raw_r.clamp(left, inner_r)
    };
    if right - left < 2.0 {
        right = (left + 2.0).min(inner_r);
        left = (right - 2.0).max(inner_l);
    }

    let w = (right - left).max(1.0);
    let h = (inner_b - inner_t).max(4.0);
    let max_r = (w.min(h) * 0.5).max(0.0);

    let corners = Corners {
        top_left: if touches_left {
            concentric_caret_radius(pill.corners.top_left, inset, max_r)
        } else {
            px(0.0)
        },
        top_right: if touches_right {
            concentric_caret_radius(pill.corners.top_right, inset, max_r)
        } else {
            px(0.0)
        },
        bottom_right: if touches_right {
            concentric_caret_radius(pill.corners.bottom_right, inset, max_r)
        } else {
            px(0.0)
        },
        bottom_left: if touches_left {
            concentric_caret_radius(pill.corners.bottom_left, inset, max_r)
        } else {
            px(0.0)
        },
    };

    BlockCaretGeometry {
        bounds: Bounds::new(point(px(left), px(inner_t)), size(px(w), px(h))),
        corners,
    }
}

/// Paints the Vim Normal/Visual block caret behind the active glyph (`web/styles/editor.css:457`).
#[expect(
    clippy::too_many_arguments,
    reason = "caret paint pass keeps text state, layout, style spec, enclosing pills, and GPUI window explicit"
)]
pub(super) fn paint_block_caret(
    text: &str,
    caret: usize,
    caret_row_end: bool,
    caret_alpha: f32,
    text_origin: gpui::Point<Pixels>,
    lh: Pixels,
    spec: &super::text::TextSpec,
    layout: &super::text::TextLayout,
    enclosing_pills: &[EnclosingPill],
    fallback_pills: &[EnclosingPill],
    window: &mut Window,
) {
    let p = if text.is_empty() {
        text_origin
    } else if caret_row_end {
        layout.position_at_row_end(caret)
    } else {
        layout.position_for(caret)
    };
    let caret_h = px((spec.size * super::metrics::CARET_HEIGHT_RATIO).min(spec.line_height));
    let top = p.y + (lh - caret_h) * 0.5;
    let w = if !text.is_empty() && caret < text.len() {
        let next_c = editor::vim::next_grapheme_offset(text, caret, 1);
        let ri = layout.row_for(caret);
        if let Some(row) = layout.rows.get(ri) {
            let x0 = layout.x_in_row(row, caret);
            let x1 = layout.x_in_row(row, next_c.min(row.range.end));
            let adv = f32::from(x1 - x0).abs();
            if adv >= 2.0 {
                px(adv.max(4.0))
            } else {
                px(spec.size * 0.6)
            }
        } else {
            px(spec.size * 0.6)
        }
    } else {
        px(spec.size * 0.6)
    };
    let raw = Bounds::new(point(p.x, top), size(w, caret_h));
    let enclosing = find_enclosing_pill(raw, enclosing_pills)
        .or_else(|| find_enclosing_pill(raw, fallback_pills));
    let geom = compute_block_caret_geometry(raw, enclosing);
    window.paint_quad(
        fill(geom.bounds, spec.block_caret_color.opacity(caret_alpha))
            .corner_radii(geom.corners)
            .border_widths(Edges {
                top: px(0.0),
                right: px(0.0),
                bottom: px(BLOCK_CARET_ACCENT_H_PX),
                left: px(0.0),
            })
            .border_color(spec.selection_rail.opacity(caret_alpha)),
    );
}

/// Paints the non-Vim / Insert line caret over text.
#[expect(
    clippy::too_many_arguments,
    reason = "caret paint pass keeps text state, layout, style spec, and GPUI window explicit"
)]
pub(super) fn paint_line_caret(
    text: &str,
    caret: usize,
    caret_row_end: bool,
    caret_alpha: f32,
    text_origin: gpui::Point<Pixels>,
    lh: Pixels,
    spec: &super::text::TextSpec,
    layout: &super::text::TextLayout,
    window: &mut Window,
) {
    let p = if text.is_empty() {
        text_origin
    } else if caret_row_end {
        layout.position_at_row_end(caret)
    } else {
        layout.position_for(caret)
    };
    let caret_h = px((spec.size * super::metrics::CARET_HEIGHT_RATIO).min(spec.line_height));
    let top = p.y + (lh - caret_h) * 0.5;
    window.paint_quad(
        fill(
            Bounds::new(
                point(p.x, top),
                size(px(crate::design::motion::CARET_WIDTH_PT), caret_h),
            ),
            spec.caret_color.opacity(caret_alpha),
        )
        .corner_radii(px(1.0)),
    );
}

/// Computes the visual-row index containing `local_byte` across wrapped rows, respecting
/// wrap-boundary placement (`at_row_end`).
pub(super) fn row_index_for_local_caret(
    rows: &[Row],
    local_byte: usize,
    at_row_end: bool,
) -> usize {
    if at_row_end
        && let Some(ri) = (0..rows.len()).find(|&ri| {
            matches!(
                (rows.get(ri), rows.get(ri + 1)),
                (Some(r), Some(n)) if r.hard == n.hard && r.range.end == local_byte
            )
        })
    {
        return ri;
    }
    for (i, r) in rows.iter().enumerate() {
        let last_of_hard = rows.get(i + 1).is_none_or(|n| n.hard != r.hard);
        if local_byte >= r.range.start
            && (local_byte < r.range.end || (last_of_hard && local_byte == r.range.end))
        {
            return i;
        }
    }
    rows.len().saturating_sub(1)
}

/// Computes the active-line shaded band and tapered vertical indicator geometry from a single
/// laid-out visual row.
pub(super) fn compute_row_highlight_geometry(
    viewport_x: f32,
    col_left: f32,
    col_w: f32,
    row_top: f32,
    row_h: f32,
    font_size: f32,
) -> CurrentLineGeometry {
    let glyph_h = (font_size * metrics::CARET_HEIGHT_RATIO).min(row_h);
    let inset_y = ((row_h - glyph_h) * 0.22).clamp(0.0, 2.5);
    let band_top = row_top + inset_y;
    let band_h = (row_h - inset_y * 2.0).max(12.0);
    let text_left = viewport_x + col_left;
    let band = Bounds::new(
        point(px(text_left - BAND_PAD_X), px(band_top)),
        size(px(col_w + BAND_PAD_X * 2.0), px(band_h)),
    );
    CurrentLineGeometry {
        band,
        indicator_x: text_left - INDICATOR_OFFSET_X,
        indicator_top: band_top + INDICATOR_INSET_Y,
        indicator_bottom: band_top + band_h - INDICATOR_INSET_Y,
    }
}

/// Resolves the window-space highlight geometry for the caret's exact visual row in `cache`.
pub(super) fn resolve_current_line_geometry(
    lines: &[Line],
    cache: &LayoutCache,
    caret_byte: usize,
    at_row_end: bool,
    viewport_x: f32,
    col_left: f32,
    col_w: f32,
) -> Option<CurrentLineGeometry> {
    let (block_idx, local_byte) = byte_to_block_pos(lines, caret_byte)?;
    let map = cache.borrow();
    let layout = map.get(&block_idx)?.as_text()?;
    let (row_top, row_h) = if layout.rows.is_empty() {
        (
            f32::from(layout.bounds.top()),
            f32::from(layout.line_height),
        )
    } else {
        let ri = row_index_for_local_caret(&layout.rows, local_byte, at_row_end);
        let row = layout.rows.get(ri)?;
        (
            f32::from(layout.bounds.top() + row.y),
            f32::from(row.h).max(f32::from(layout.line_height)),
        )
    };
    Some(compute_row_highlight_geometry(
        viewport_x,
        col_left,
        col_w,
        row_top,
        row_h,
        layout.font_size,
    ))
}

/// Paints the active-line band and its tapered vertical left-margin indicator underneath text.
pub(super) fn paint_current_line_highlight(
    params: &CurrentLinePaint,
    viewport: Bounds<Pixels>,
    window: &mut Window,
) {
    if !should_paint_current_line(
        params.enabled,
        params.read_mode,
        &params.selection,
        params.vim_mode,
        params.active_panel,
    ) {
        return;
    }

    let Some(geom) = resolve_current_line_geometry(
        &params.lines,
        &params.cache,
        params.caret_byte,
        params.at_row_end,
        f32::from(viewport.origin.x),
        params.col_left,
        params.col_w,
    ) else {
        return;
    };

    #[cfg(feature = "test-support")]
    params.geom_out.set(Some(geom.band));

    window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
        window.paint_quad(fill(geom.band, params.colors.band).corner_radii(px(BAND_RADIUS)));
        paint_tapered_vertical_indicator(
            window,
            geom.indicator_x,
            geom.indicator_top,
            geom.indicator_bottom,
            INDICATOR_WIDTH,
            params.colors.indicator,
        );
    });
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn with_alpha_factor(color: Hsla, factor: f32) -> Hsla {
    Hsla {
        a: (color.a * factor.clamp(0.0, 1.0)).clamp(0.0, 1.0),
        ..color
    }
}

/// Paints a sleek vertical indicator centered at `x` spanning `top..bottom` with smooth
/// width and opacity taper at both ends, modeled on the left-margin indicator aesthetic.
fn paint_tapered_vertical_indicator(
    w: &mut Window,
    x: f32,
    top: f32,
    bottom: f32,
    peak_width: f32,
    color: Hsla,
) {
    let len = bottom - top;
    if !len.is_finite() || len <= 1.0 || color.a <= 0.002 {
        return;
    }
    let taper_len = (len * TAPER_FRAC).min(12.0);
    let mid_top = top + taper_len;
    let mid_bottom = (bottom - taper_len).max(mid_top);
    let max_hw = peak_width * 0.5;

    let paint_trapezoid = |w: &mut Window, y0: f32, y1: f32, hw0: f32, hw1: f32, c: Hsla| {
        if c.a <= 0.002 || y1 <= y0 {
            return;
        }
        let mut pb = PathBuilder::fill();
        pb.move_to(point(px(x - hw0), px(y0)));
        pb.line_to(point(px(x + hw0), px(y0)));
        pb.line_to(point(px(x + hw1), px(y1)));
        pb.line_to(point(px(x - hw1), px(y1)));
        pb.close();
        match pb.build() {
            Ok(path) => w.paint_path(path, c),
            Err(err) => eprintln!("thoughtbox: failed to build current-line indicator path: {err}"),
        }
    };

    // 1. Top taper (0 -> 1).
    if taper_len > 0.25 {
        for i in 0..TAPER_STEPS {
            let f0 = i as f32 / TAPER_STEPS as f32;
            let f1 = (i + 1) as f32 / TAPER_STEPS as f32;
            let y0 = top + taper_len * f0;
            let y1 = top + taper_len * f1;
            let s0 = smoothstep(f0);
            let s1 = smoothstep(f1);
            let s_mid = smoothstep((f0 + f1) * 0.5);
            paint_trapezoid(
                w,
                y0,
                y1,
                max_hw * (0.25 + 0.75 * s0),
                max_hw * (0.25 + 0.75 * s1),
                with_alpha_factor(color, s_mid),
            );
        }
    }

    // 2. Solid crisp center segment.
    if mid_bottom > mid_top {
        paint_trapezoid(w, mid_top, mid_bottom, max_hw, max_hw, color);
    }

    // 3. Bottom taper (1 -> 0).
    if taper_len > 0.25 {
        for i in 0..TAPER_STEPS {
            let f0 = i as f32 / TAPER_STEPS as f32;
            let f1 = (i + 1) as f32 / TAPER_STEPS as f32;
            let y0 = mid_bottom + taper_len * f0;
            let y1 = mid_bottom + taper_len * f1;
            let s0 = smoothstep(1.0 - f0);
            let s1 = smoothstep(1.0 - f1);
            let s_mid = smoothstep(1.0 - (f0 + f1) * 0.5);
            paint_trapezoid(
                w,
                y0,
                y1,
                max_hw * (0.25 + 0.75 * s0),
                max_hw * (0.25 + 0.75 * s1),
                with_alpha_factor(color, s_mid),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::palette_from_theme;
    use crate::editor_view::paint_marks::{PARAGRAPH_AMP, PARAGRAPH_LEFT, PARAGRAPH_STROKE_W};
    use crate::prefs::theme_by_id;

    fn wrapped_rows(ranges: &[Range<usize>], line_height: f32) -> Vec<Row> {
        ranges
            .iter()
            .enumerate()
            .map(|(i, range)| Row {
                range: range.clone(),
                hard: 0,
                y: px(i as f32 * line_height),
                h: px(line_height),
                x0: px(0.0),
                x1: px(780.0),
            })
            .collect()
    }

    #[test]
    fn visibility_gate_hides_when_disabled_read_mode_selected_or_visual() {
        assert!(should_paint_current_line(
            true,
            false,
            &(5..5),
            VimMode::Off,
            false
        ));
        assert!(should_paint_current_line(
            true,
            false,
            &(5..5),
            VimMode::Normal,
            false
        ));
        assert!(should_paint_current_line(
            true,
            false,
            &(5..5),
            VimMode::Insert,
            false
        ));

        // Disabled in prefs
        assert!(!should_paint_current_line(
            false,
            false,
            &(5..5),
            VimMode::Off,
            false
        ));
        // Read Mode
        assert!(!should_paint_current_line(
            true,
            true,
            &(5..5),
            VimMode::Off,
            false
        ));
        // Non-empty selection
        assert!(!should_paint_current_line(
            true,
            false,
            &(5..12),
            VimMode::Off,
            false
        ));
        // Vim Visual / VisualLine (even when selection range is empty on a blank line)
        assert!(!should_paint_current_line(
            true,
            false,
            &(5..5),
            VimMode::Visual,
            false
        ));
        assert!(!should_paint_current_line(
            true,
            false,
            &(5..5),
            VimMode::VisualLine,
            false
        ));
        // Alternatives panel open
        assert!(!should_paint_current_line(
            true,
            false,
            &(5..5),
            VimMode::Off,
            true
        ));
    }

    #[test]
    fn single_line_geometry_clears_paragraph_alternative_bar_with_air_gap() {
        let col_left = 200.0;
        let col_w = 780.0;
        let geom = compute_row_highlight_geometry(0.0, col_left, col_w, 120.0, 36.0, 20.0);

        assert_eq!(f32::from(geom.band.origin.x), col_left - BAND_PAD_X);
        assert_eq!(f32::from(geom.band.size.width), col_w + BAND_PAD_X * 2.0);
        assert!(f32::from(geom.band.origin.y) >= 120.0);
        assert!(f32::from(geom.band.bottom()) <= 156.0);

        // Paragraph-alternative bar right-most possible edge (including wobble amplitude).
        let para_bar_right = col_left - PARAGRAPH_LEFT + PARAGRAPH_STROKE_W * 0.5 + PARAGRAPH_AMP;
        let indicator_left = geom.indicator_x - INDICATOR_WIDTH * 0.5;
        let indicator_right = geom.indicator_x + INDICATOR_WIDTH * 0.5;
        let band_left = f32::from(geom.band.origin.x);

        assert!(
            indicator_left >= para_bar_right + 3.5,
            "current-line indicator ({indicator_left}) must never collide with paragraph alt bar ({para_bar_right})"
        );
        assert!(
            indicator_left >= band_left && indicator_right <= col_left - 6.0,
            "current-line indicator ({indicator_left}..{indicator_right}) should hug inner left edge of band ({band_left}) clear of text ({col_left})"
        );
    }

    #[test]
    fn wrapped_paragraph_picks_exact_visual_row_including_wrap_boundary() {
        let rows = wrapped_rows(&[0..42, 42..85, 85..112], 36.0);

        assert_eq!(row_index_for_local_caret(&rows, 0, false), 0);
        assert_eq!(row_index_for_local_caret(&rows, 20, false), 0);
        // Offset 42 is start of row 1 normally, or end of row 0 when `at_row_end == true`.
        assert_eq!(row_index_for_local_caret(&rows, 42, false), 1);
        assert_eq!(row_index_for_local_caret(&rows, 42, true), 0);
        assert_eq!(row_index_for_local_caret(&rows, 60, false), 1);
        assert_eq!(row_index_for_local_caret(&rows, 85, false), 2);
        assert_eq!(row_index_for_local_caret(&rows, 85, true), 1);
        assert_eq!(row_index_for_local_caret(&rows, 112, false), 2);

        // Verify distinct non-overlapping vertical bands for row 0 vs row 1.
        let g0 = compute_row_highlight_geometry(0.0, 200.0, 780.0, 100.0, 36.0, 20.0);
        let g1 = compute_row_highlight_geometry(0.0, 200.0, 780.0, 136.0, 36.0, 20.0);
        assert!(f32::from(g0.band.bottom()) < f32::from(g1.band.origin.y));
    }

    #[test]
    fn colors_adapt_cleanly_to_light_dark_and_translucent_themes() {
        let dark_wo = palette_from_theme(theme_by_id("thoughtbox"));
        let dark_mocha = palette_from_theme(theme_by_id("catppuccin-mocha"));
        let light_wo = palette_from_theme(theme_by_id("thoughtbox-light"));

        let c_wo_opaque = CurrentLineColors::from_palette(&dark_wo, false);
        let c_wo_glass = CurrentLineColors::from_palette(&dark_wo, true);
        let c_mocha = CurrentLineColors::from_palette(&dark_mocha, false);
        let c_light = CurrentLineColors::from_palette(&light_wo, false);

        assert!(c_wo_opaque.band.a > 0.1 && c_wo_opaque.indicator.a > 0.5);
        assert_eq!(c_wo_glass.band.l, 0.0);
        assert_eq!(c_mocha.band.l, 0.0);
        assert!(c_light.band.a > 0.03 && c_light.band.a < 0.1);
    }

    #[test]
    fn block_caret_nests_flush_inside_enclosing_pill_with_concentric_corners() {
        let pill = EnclosingPill {
            bounds: Bounds::new(point(px(197.0), px(104.3)), size(px(66.0), px(27.4))),
            corners: Corners::all(px(5.0)),
            border_width: 1.0,
        };

        // 1. Standalone caret (no enclosing pill): preserves raw bounds and 1.5px rounding.
        let raw_mid = Bounds::new(point(px(220.0), px(105.8)), size(px(10.0), px(24.4)));
        let standalone = compute_block_caret_geometry(raw_mid, None);
        assert_eq!(standalone.bounds, raw_mid);
        assert_eq!(standalone.corners, Corners::all(px(1.5)));

        // 2. Left-edge char (x = 200.0, 3px inside pill left = 197.0): snaps flush to inner_l (198.0),
        //    matches inner vertical span (105.3..130.7), concentric 4px left corners, 0px right corners.
        let raw_left = Bounds::new(point(px(200.0), px(105.8)), size(px(12.0), px(24.4)));
        let left_geom = compute_block_caret_geometry(raw_left, Some(pill));
        assert!((f32::from(left_geom.bounds.left()) - 198.0).abs() < 1e-4);
        assert!((f32::from(left_geom.bounds.right()) - 212.0).abs() < 1e-4);
        assert!((f32::from(left_geom.bounds.top()) - 105.3).abs() < 1e-4);
        assert!((f32::from(left_geom.bounds.bottom()) - 130.7).abs() < 1e-4);
        assert_eq!(
            left_geom.corners,
            Corners {
                top_left: px(4.0),
                top_right: px(0.0),
                bottom_right: px(0.0),
                bottom_left: px(4.0),
            }
        );

        // 3. Right-edge char (x = 250.0..260.0, 3px inside pill right = 263.0): snaps flush to inner_r (262.0),
        //    concentric 4px right corners, 0px left corners.
        let raw_right = Bounds::new(point(px(250.0), px(105.8)), size(px(10.0), px(24.4)));
        let right_geom = compute_block_caret_geometry(raw_right, Some(pill));
        assert!((f32::from(right_geom.bounds.left()) - 250.0).abs() < 1e-4);
        assert!((f32::from(right_geom.bounds.right()) - 262.0).abs() < 1e-4);
        assert_eq!(
            right_geom.corners,
            Corners {
                top_left: px(0.0),
                top_right: px(4.0),
                bottom_right: px(4.0),
                bottom_left: px(0.0),
            }
        );

        // 4. Middle char (neither edge within pad_x): keeps glyph width, aligns inner_t..inner_b, 0px corners.
        let mid_geom = compute_block_caret_geometry(raw_mid, Some(pill));
        assert!((f32::from(mid_geom.bounds.left()) - 220.0).abs() < 1e-4);
        assert!((f32::from(mid_geom.bounds.right()) - 230.0).abs() < 1e-4);
        assert!((f32::from(mid_geom.bounds.top()) - 105.3).abs() < 1e-4);
        assert!((f32::from(mid_geom.bounds.bottom()) - 130.7).abs() < 1e-4);
        assert_eq!(mid_geom.corners, Corners::all(px(0.0)));

        // 5. Single-character pill (touches BOTH left and right): fills entire inner cavity with all 4 concentric corners.
        let single_pill = EnclosingPill {
            bounds: Bounds::new(point(px(197.0), px(104.3)), size(px(16.0), px(27.4))),
            corners: Corners::all(px(5.0)),
            border_width: 1.0,
        };
        let raw_one = Bounds::new(point(px(200.0), px(105.8)), size(px(10.0), px(24.4)));
        let one_geom = compute_block_caret_geometry(raw_one, Some(single_pill));
        assert!((f32::from(one_geom.bounds.left()) - 198.0).abs() < 1e-4);
        assert!((f32::from(one_geom.bounds.right()) - 212.0).abs() < 1e-4);
        assert_eq!(one_geom.corners, Corners::all(px(4.0)));

        // 6. Multiline borderless pill with flush top seam (top corners 0, bottom corners 4): preserves seam squareness.
        let multi_pill = EnclosingPill {
            bounds: Bounds::new(point(px(197.0), px(136.0)), size(px(80.0), px(33.0))),
            corners: Corners {
                top_left: px(0.0),
                top_right: px(0.0),
                bottom_right: px(4.0),
                bottom_left: px(4.0),
            },
            border_width: 0.0,
        };
        let raw_multi_r = Bounds::new(point(px(264.0), px(141.0)), size(px(10.0), px(24.4)));
        let multi_geom = compute_block_caret_geometry(raw_multi_r, Some(multi_pill));
        assert!((f32::from(multi_geom.bounds.right()) - 277.0).abs() < 1e-4);
        assert_eq!(
            multi_geom.corners,
            Corners {
                top_left: px(0.0),
                top_right: px(0.0),
                bottom_right: px(4.0),
                bottom_left: px(0.0),
            }
        );

        // 7. find_enclosing_pill matches overlapping pill and ignores distant pills.
        assert_eq!(find_enclosing_pill(raw_right, &[pill]), Some(pill));
        let outside = Bounds::new(point(px(400.0), px(105.8)), size(px(10.0), px(24.4)));
        assert_eq!(find_enclosing_pill(outside, &[pill]), None);
    }
}
