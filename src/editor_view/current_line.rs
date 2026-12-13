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
use gpui::{Bounds, ContentMask, Hsla, PathBuilder, Pixels, Window, fill, point, px, size};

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
                // Near-black opaque grounds (e.g. Write On Dark `#050a1c`) have almost no room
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
            read_mode: self.opts.mode.is_read_only(),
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

/// Paints the Vim Normal/Visual block caret behind the active glyph (`web/styles/editor.css:457`).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_block_caret(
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
    window.paint_quad(
        fill(
            Bounds::new(point(p.x, top), size(w, caret_h)),
            spec.block_caret_color.opacity(caret_alpha),
        )
        .corner_radii(px(1.5)),
    );
    window.paint_quad(fill(
        Bounds::new(point(p.x, top + caret_h - px(1.5)), size(w, px(1.5))),
        spec.selection_rail.opacity(caret_alpha),
    ));
}

/// Paints the non-Vim / Insert line caret over text.
#[allow(clippy::too_many_arguments)]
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
    let layout = map.get(&block_idx)?;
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
            indicator_left >= band_left && indicator_right <= col_left - 10.0,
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
        let dark_wo = palette_from_theme(theme_by_id("write-on"));
        let dark_mocha = palette_from_theme(theme_by_id("catppuccin-mocha"));
        let light_wo = palette_from_theme(theme_by_id("write-on-light"));

        let c_wo_opaque = CurrentLineColors::from_palette(&dark_wo, false);
        let c_wo_glass = CurrentLineColors::from_palette(&dark_wo, true);
        let c_mocha = CurrentLineColors::from_palette(&dark_mocha, false);
        let c_light = CurrentLineColors::from_palette(&light_wo, false);

        assert!(c_wo_opaque.band.a > 0.1 && c_wo_opaque.indicator.a > 0.5);
        assert_eq!(c_wo_glass.band.l, 0.0);
        assert_eq!(c_mocha.band.l, 0.0);
        assert!(c_light.band.a > 0.03 && c_light.band.a < 0.1);
    }
}
