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
/// `block_spans` (scoped to `scope` when a scoped Lab pass is active).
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
            span.end > r.start && span.start < r.end
        } else {
            true
        }
    };

    // Prefer non-empty blocks inside scope, then any non-empty blocks, then any cached blocks.
    let (require_non_empty, active_scope) = if map.keys().any(|&bi| matches_filter(bi, true, scope))
    {
        (true, scope)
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

    for (&bi, layout) in map.iter() {
        if !matches_filter(bi, require_non_empty, active_scope) {
            continue;
        }
        let (b_top, b_bottom) = layout.first_and_last_glyph_bounds().unwrap_or((
            f32::from(layout.bounds.top()),
            f32::from(layout.bounds.bottom()),
        ));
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
        has_blocks_above: first_target < min_bi,
        has_blocks_below: last_target > max_bi,
    })
}

/// Paints the native Metal Lab scan optical shader (`web/src/fx/scan-shader.ts:152-320`) with
/// smooth GPU alpha scaling (`Beam` = 0, `Liquid` = 1, `Prism` = 2).
#[allow(clippy::too_many_arguments)] // Keeps geometry, theme palette, and window paint target explicit.
pub(super) fn paint_scan_shader(
    x: f32,
    width: f32,
    viewport_width: f32,
    frame: &BeamFrame,
    palette: &ThemePalette,
    translucent: bool,
    w: &mut Window,
) {
    if frame.alpha <= 0.001 {
        return;
    }
    const SCAN_EDGE_MARGIN: f32 = 24.0;
    let strip_half = frame.look.strength.strip_half();
    let scan_left = (x - SCAN_EDGE_MARGIN).max(0.0);
    let scan_right = (x + width + SCAN_EDGE_MARGIN).min(viewport_width);
    let scan_w = (scan_right - scan_left).max(2.0);
    let bounds = Bounds::new(
        point(px(scan_left), px(frame.y - strip_half)),
        size(px(scan_w), px(strip_half * 2.0)),
    );
    w.paint_scan_shader(
        bounds,
        px(frame.y),
        px(strip_half),
        frame.time,
        frame.look.style.shader_index(),
        frame.look.strength.scale(),
        frame.alpha,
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
        {
            last.len += b - a;
        } else {
            out.push(StyledRun {
                len: b - a,
                font: sr.font.clone(),
                color,
                underline: sr.underline,
            });
        }
    }

    Some(out)
}

impl EditorView {
    pub fn start_lab_scan(&mut self, look: ScanLookConfig, motion: Motion, now: Instant) {
        self.scan.borrow_mut().start_waiting(look, motion, now);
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
