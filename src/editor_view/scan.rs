//! Editor-side Lab scan integration: laid-out text bounds measurement, Metal optical shader
//! painting with GPU alpha, and per-row progressive trim-cut dimming during reveal sweeps.

use std::ops::Range;
use std::time::Instant;

use gpui::*;

use super::metrics;
use super::text::{LayoutCache, Row, StyledRun};
use super::view::{CachedBlockSpan, EditorView};
use crate::chrome::{self, ThemePalette};
use crate::lab_scan::{
    BeamFrame, LabRevealState, ScanLookConfig, ScanTextBounds, trim_opacity_for_reveal,
};
use crate::prefs::Motion;

/// Measures the actual laid-out text vertical bounds inside `viewport` from `cache` and
/// `block_spans` (scoped strictly to `scope` when a scoped Lab pass is active).
pub(super) fn measure_text_bounds(
    cache: &LayoutCache,
    block_spans: &[CachedBlockSpan],
    viewport: Bounds<Pixels>,
    scope: Option<&Range<usize>>,
) -> Option<ScanTextBounds> {
    let map = cache.borrow();
    if map.is_empty() {
        return None;
    }
    let viewport_top = f32::from(viewport.origin.y);
    let viewport_bottom = f32::from(viewport.origin.y + viewport.size.height);

    let matches_filter = |bi: usize, require_non_empty: bool, sc: Option<&Range<usize>>| -> bool {
        let Some(span) = block_spans.get(bi) else {
            return false;
        };
        if require_non_empty && span.end <= span.start {
            return false;
        }
        if let Some(r) = sc {
            !r.is_empty() && span.end > r.start && span.start < r.end
        } else {
            true
        }
    };

    // When a scope is active, NEVER fall back to unscoped whole-document bounds.
    let (require_non_empty, active_scope) = if let Some(sc) = scope {
        if sc.is_empty() {
            return None;
        }
        (true, Some(sc))
    } else if map.keys().any(|&bi| matches_filter(bi, true, None)) {
        (true, None)
    } else {
        (false, None)
    };

    let mut text_top = f32::INFINITY;
    let mut text_bottom = f32::NEG_INFINITY;
    let mut min_bi = usize::MAX;
    let mut max_bi = 0usize;
    let mut matched_any = false;
    let mut has_clipped_above = false;
    let mut has_clipped_below = false;

    for (&bi, layout) in map.iter() {
        if !matches_filter(bi, require_non_empty, active_scope) {
            continue;
        }
        let (b_top, b_bottom) = if let Some(r) = active_scope {
            let span = &block_spans[bi];
            let block_len = span.end - span.start;
            let local_start = r.start.saturating_sub(span.start).min(block_len);
            let local_end = r.end.saturating_sub(span.start).min(block_len);
            if local_start >= local_end {
                continue;
            }
            match layout.glyph_bounds_for_range(local_start..local_end) {
                Some(pair) => pair,
                None => continue,
            }
        } else {
            let b = layout.bounds();
            layout
                .first_and_last_glyph_bounds()
                .unwrap_or((f32::from(b.top()), f32::from(b.bottom())))
        };

        // Ignore off-screen GPUI list overdraw blocks so `text_top..text_bottom` reflects
        // visible target text and `has_blocks_above/below` tracks off-screen continuation.
        if b_bottom <= viewport_top {
            has_clipped_above = true;
            continue;
        }
        if b_top >= viewport_bottom {
            has_clipped_below = true;
            continue;
        }

        text_top = text_top.min(b_top);
        text_bottom = text_bottom.max(b_bottom);
        min_bi = min_bi.min(bi);
        max_bi = max_bi.max(bi);
        matched_any = true;
    }

    if !matched_any {
        return None;
    }

    let first_target = (0..block_spans.len())
        .find(|&bi| matches_filter(bi, require_non_empty, active_scope))
        .unwrap_or(min_bi);
    let last_target = (0..block_spans.len())
        .rev()
        .find(|&bi| matches_filter(bi, require_non_empty, active_scope))
        .unwrap_or(max_bi);

    Some(ScanTextBounds {
        text_top,
        text_bottom,
        viewport_top,
        viewport_bottom,
        has_blocks_above: has_clipped_above || first_target < min_bi,
        has_blocks_below: has_clipped_below || last_target > max_bi,
    })
}

/// Paints the native Metal Lab scan optical shader (`Beam` = 0, `Liquid` = 1, `Prism` = 2,
/// `Comet` = 3) with full 100% coverage across `[x, x + width]`, outer feather margins,
/// directional velocity wake, and Shrink-to-Hairline compression.
#[allow(clippy::too_many_arguments)] // Keeps geometry, theme palette, and window paint target explicit.
pub(super) fn paint_scan_shader(
    x: f32,
    width: f32,
    viewport_width: f32,
    frame: &BeamFrame,
    scoped_band_height: Option<f32>,
    palette: &ThemePalette,
    translucent: bool,
    w: &mut Window,
) {
    if frame.alpha <= 0.001 {
        return;
    }
    const SCAN_EDGE_MARGIN: f32 = 42.0;
    let base_half = frame.look.strength.strip_half();
    let unclamped_half = match scoped_band_height {
        Some(h) => base_half.min((h * 0.45).max(18.0)),
        None => base_half,
    };
    let strip_half = (unclamped_half * frame.thickness_scale).max(1.8);
    let text_left = x.clamp(0.0, viewport_width);
    let text_right = (x + width).clamp(text_left, viewport_width);
    let scan_left = (text_left - SCAN_EDGE_MARGIN).max(0.0);
    let scan_right = (text_right + SCAN_EDGE_MARGIN).min(viewport_width);
    let scan_w = (scan_right - scan_left).max(2.0);
    let bounds = Bounds::new(
        point(px(scan_left), px(frame.y - strip_half)),
        size(px(scan_w), px(strip_half * 2.0)),
    );
    if !crate::platform::MACOS {
        crate::gpu_fx::soft_beam(w, bounds, chrome::hsla_hex_alpha(palette.lab, frame.alpha));
        return;
    }
    w.paint_scan_shader(
        bounds,
        px(text_left),
        px(text_right),
        px(frame.y),
        px(strip_half),
        frame.time,
        frame.look.style.shader_index(),
        frame.look.strength.scale(),
        frame.alpha,
        frame.dir,
        frame.vel_norm,
        frame.bloom_boost,
        chrome::rgb_f32(palette.lab),
        chrome::rgb_f32(palette.accent),
        !palette.dark,
        translucent,
    );
}

/// Applies per-visual-row progressive trim-cut dimming (`1.0 -> LAB_TRIM_OPACITY`) to a block's
/// styled runs during an active reveal sweep. Returns `None` when no trim range in this block
/// has started revealing yet (avoiding any re-shaping below the beam).
pub(super) fn apply_trim_reveal_to_runs(
    runs: &[StyledRun],
    trim_ranges: &[Range<usize>],
    rows: &[Row],
    block_top: f32,
    reveal: LabRevealState,
) -> Option<Vec<StyledRun>> {
    if trim_ranges.is_empty()
        || !matches!(reveal, LabRevealState::Sweeping { .. })
        || rows.is_empty()
    {
        return None;
    }

    let row_t: Vec<f32> = rows
        .iter()
        .map(|r| {
            let top = block_top + f32::from(r.y);
            let bot = top + f32::from(r.h);
            reveal.reveal_t_for_row(top, bot)
        })
        .collect();

    let any_active = rows.iter().enumerate().any(|(ri, r)| {
        row_t[ri] > 0.001
            && trim_ranges
                .iter()
                .any(|tr| tr.start < r.range.end && r.range.start < tr.end)
    });
    if !any_active {
        return None;
    }

    let total_len: usize = runs.iter().map(|r| r.len).sum();
    if total_len == 0 {
        return None;
    }

    let mut cuts = Vec::with_capacity(runs.len() * 2 + trim_ranges.len() * 2 + rows.len() * 2 + 2);
    cuts.push(0);
    cuts.push(total_len);
    let mut pos = 0usize;
    for r in runs {
        cuts.push(pos);
        pos += r.len;
        cuts.push(pos);
    }
    for tr in trim_ranges {
        cuts.push(tr.start.min(total_len));
        cuts.push(tr.end.min(total_len));
    }
    for r in rows {
        cuts.push(r.range.start.min(total_len));
        cuts.push(r.range.end.min(total_len));
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut out: Vec<StyledRun> = Vec::with_capacity(runs.len() + trim_ranges.len());
    let mut run_idx = 0usize;
    let mut run_start = 0usize;

    for pair in cuts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if a >= b {
            continue;
        }
        while run_idx + 1 < runs.len() && run_start + runs[run_idx].len <= a {
            run_start += runs[run_idx].len;
            run_idx += 1;
        }
        let Some(sr) = runs.get(run_idx) else {
            break;
        };
        let mut color = sr.color;
        if trim_ranges.iter().any(|tr| tr.start <= a && a < tr.end) {
            let ri = rows
                .iter()
                .position(|r| r.range.start <= a && a < r.range.end)
                .or_else(|| rows.iter().rposition(|r| r.range.start <= a))
                .unwrap_or(0);
            let mult = trim_opacity_for_reveal(row_t[ri], metrics::LAB_TRIM_OPACITY);
            if mult < 0.999 {
                color = color.opacity(mult);
            }
        }
        if let Some(last) = out.last_mut()
            && last.font == sr.font
            && last.color == color
            && last.underline == sr.underline
            && last.strikethrough == sr.strikethrough
        {
            last.len += b - a;
        } else {
            out.push(StyledRun {
                len: b - a,
                font: sr.font.clone(),
                color,
                underline: sr.underline,
                strikethrough: sr.strikethrough,
            });
        }
    }

    Some(out)
}

impl EditorView {
    pub fn start_lab_scan(&mut self, look: ScanLookConfig, motion: Motion, now: Instant) {
        self.last_text_bounds.set(None);
        self.scan.borrow_mut().start_waiting(look, motion, now);
    }

    pub fn measure_text_bounds_for_scope(
        &self,
        scope: Option<&Range<usize>>,
    ) -> Option<ScanTextBounds> {
        let viewport = self.last_viewport.get()?;
        measure_text_bounds(&self.cache, &self.block_spans, viewport, scope)
    }

    pub fn on_lab_results_arrived(&mut self, has_items: bool, motion: Motion, now: Instant) {
        self.scan
            .borrow_mut()
            .on_results_arrived(has_items, motion, now);
    }

    pub fn stop_lab_scan(&mut self) {
        self.scan.borrow_mut().stop();
    }

    pub fn is_lab_scan_animating(&self) -> bool {
        self.scan.borrow().is_animating()
    }

    #[cfg(feature = "test-support")]
    pub fn last_text_bounds(&self) -> Option<ScanTextBounds> {
        self.last_text_bounds.get()
    }

    pub fn set_smoke_scan_progress(&mut self, progress: Option<f32>) {
        self.smoke_scan_progress = progress;
    }

    pub fn set_smoke_scan_reveal(&mut self, look: ScanLookConfig, progress: f32, now: Instant) {
        if let Some(bounds) = self.last_text_bounds.get() {
            self.scan
                .borrow_mut()
                .set_smoke_reveal(look, bounds, progress, now);
        }
    }

    #[cfg(feature = "test-support")]
    pub fn lab_scan_state(&self) -> crate::lab_scan::ScanState {
        self.scan.borrow().state().clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ops::Range;
    use std::rc::Rc;

    use gpui::{Bounds, point, px, size};

    use super::measure_text_bounds;
    use crate::editor_view::text::{BlockLayout, LayoutCache, Row, TextLayout};
    use crate::editor_view::view::CachedBlockSpan;

    fn synthetic_layout(top: f32, row_ranges: &[Range<usize>], line_h: f32) -> BlockLayout {
        let rows: Vec<Row> = row_ranges
            .iter()
            .enumerate()
            .map(|(i, r)| Row {
                range: r.clone(),
                hard: 0,
                y: px(i as f32 * line_h),
                h: px(line_h),
                x0: px(0.0),
                x1: px(400.0),
            })
            .collect();
        let total_h = (rows.len().max(1) as f32) * line_h;
        BlockLayout::Text(TextLayout {
            bounds: Bounds::new(point(px(100.0), px(top)), size(px(400.0), px(total_h))),
            lines: Rc::from(Vec::new()),
            rows: Rc::from(rows),
            line_height: px(line_h),
            font_size: 20.0,
            letter_spacing: 0.0,
            align: gpui::TextAlign::Left,
            ghost_span: None,
        })
    }

    #[test]
    fn scoped_measure_returns_only_middle_paragraph_with_scoped_continuation_flags() {
        // 7-block document: blocks 0 and 6 are off-screen (not in cache), blocks 1..=5 are visible.
        let spans = vec![
            CachedBlockSpan { start: 0, end: 80 },
            CachedBlockSpan {
                start: 81,
                end: 160,
            },
            CachedBlockSpan {
                start: 161,
                end: 240,
            },
            CachedBlockSpan {
                start: 241,
                end: 360,
            }, // middle scoped block (3 rows)
            CachedBlockSpan {
                start: 361,
                end: 440,
            },
            CachedBlockSpan {
                start: 441,
                end: 520,
            },
            CachedBlockSpan {
                start: 521,
                end: 600,
            },
        ];
        let mut map = HashMap::new();
        map.insert(1, synthetic_layout(60.0, &[0..40, 40..79], 28.0));
        map.insert(2, synthetic_layout(160.0, &[0..40, 40..79], 28.0));
        map.insert(3, synthetic_layout(280.0, &[0..40, 40..80, 80..119], 28.0));
        map.insert(4, synthetic_layout(410.0, &[0..40, 40..79], 28.0));
        map.insert(5, synthetic_layout(510.0, &[0..40, 40..79], 28.0));
        let cache: LayoutCache = Rc::new(RefCell::new(map));
        let vp = Bounds::new(point(px(0.0), px(0.0)), size(px(1200.0), px(800.0)));

        // Whole document reports off-screen blocks 0 above and 6 below.
        let whole = measure_text_bounds(&cache, &spans, vp, None).expect("whole bounds");
        assert_eq!(whole.text_top, 60.0);
        assert_eq!(whole.text_bottom, 566.0);
        assert!(whole.has_blocks_above);
        assert!(whole.has_blocks_below);

        // Scoped to block 3 only: stays strictly inside [280, 364] with NO off-screen flags.
        let scoped =
            measure_text_bounds(&cache, &spans, vp, Some(&(241..360))).expect("scoped bounds");
        assert_eq!(scoped.text_top, 280.0);
        assert_eq!(scoped.text_bottom, 364.0);
        assert!(
            !scoped.has_blocks_above && !scoped.has_blocks_below,
            "unselected off-screen blocks must not set scoped continuation flags: {scoped:?}"
        );
    }

    #[test]
    fn scoped_measure_tracks_mid_paragraph_subrange_rows_only() {
        // Single tall 5-row paragraph (bytes 0..250, rows of 50 bytes each, 30px line height).
        let spans = vec![CachedBlockSpan { start: 0, end: 250 }];
        let mut map = HashMap::new();
        map.insert(
            0,
            synthetic_layout(100.0, &[0..50, 50..100, 100..150, 150..200, 200..250], 30.0),
        );
        let cache: LayoutCache = Rc::new(RefCell::new(map));
        let vp = Bounds::new(point(px(0.0), px(0.0)), size(px(1200.0), px(800.0)));

        // Select only middle rows 2 and 3 (bytes 105..190 -> y = 160..220).
        let sub = measure_text_bounds(&cache, &spans, vp, Some(&(105..190))).expect("sub bounds");
        assert_eq!(sub.text_top, 160.0);
        assert_eq!(sub.text_bottom, 220.0);
        assert!(!sub.has_blocks_above && !sub.has_blocks_below);
    }

    #[test]
    fn scoped_measure_returns_none_when_scope_scrolled_offscreen_never_falls_back() {
        // Blocks 0..=4; only blocks 3 and 4 are visible in cache. Scope is block 0 (off-screen).
        let spans = vec![
            CachedBlockSpan { start: 0, end: 80 },
            CachedBlockSpan {
                start: 81,
                end: 160,
            },
            CachedBlockSpan {
                start: 161,
                end: 240,
            },
            CachedBlockSpan {
                start: 241,
                end: 320,
            },
            CachedBlockSpan {
                start: 321,
                end: 400,
            },
        ];
        let mut map = HashMap::new();
        // Block 0 is even in GPUI overdraw cache above viewport (-100..-44), still off-screen!
        map.insert(0, synthetic_layout(-100.0, &[0..40, 40..80], 28.0));
        map.insert(3, synthetic_layout(120.0, &[0..40, 40..79], 28.0));
        map.insert(4, synthetic_layout(240.0, &[0..40, 40..79], 28.0));
        let cache: LayoutCache = Rc::new(RefCell::new(map));
        let vp = Bounds::new(point(px(0.0), px(0.0)), size(px(1200.0), px(800.0)));

        assert!(
            measure_text_bounds(&cache, &spans, vp, Some(&(0..80))).is_none(),
            "off-screen scoped selection must return None and never fall back to whole doc"
        );

        // When scope spans off-screen block 0 + visible block 3, has_blocks_above is true
        // while text_top..text_bottom covers only visible block 3.
        let partial =
            measure_text_bounds(&cache, &spans, vp, Some(&(0..320))).expect("partial scope");
        assert_eq!(partial.text_top, 120.0);
        assert_eq!(partial.text_bottom, 176.0);
        assert!(partial.has_blocks_above);
        assert!(!partial.has_blocks_below);
    }

    #[test]
    fn sorted_position_matches_the_full_row_scan() {
        // Soft wraps share an edge, hard lines leave a gap, and empty lines have empty rows.
        let ranges = [0..5, 5..9, 9..9, 10..10, 11..11, 12..20, 20..26, 27..27];
        let BlockLayout::Text(mut layout) = synthetic_layout(50.0, &ranges, 20.0) else {
            unreachable!()
        };
        let hard = [0, 0, 0, 1, 2, 3, 3, 4];
        let mut rows = layout.rows.to_vec();
        for (row, hard) in rows.iter_mut().zip(hard) {
            row.hard = hard;
        }
        layout.rows = Rc::from(rows);
        layout.lines = (0..5).map(|_| (0, gpui::WrappedLine::default())).collect();
        for index in 0..32 {
            assert_eq!(
                layout.position_for_sorted(index),
                layout.position_for(index),
                "{index}"
            );
        }
    }
}
