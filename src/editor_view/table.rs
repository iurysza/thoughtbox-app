//! Native GPUI editable Markdown table grid (`BlockLayout`, width solver, and row renderer).
//!
//! Each table row is a `ListState` item (`1 Block = 1 Row`) rendered as a styled flex row of
//! real `RichTextElement` cells sharing `EditorView`'s `ShapedBlockLru` cache. After prepaint,
//! `TableRowWrapperElement` stitches each cell's window-space `TextLayout` into a unified
//! `BlockLayout::TableRow` in `EditorView.cache` so hit-testing, selection, link hover, Lab
//! marks, Review highlights, Alternatives, and Vim navigation work natively inside every cell.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use editor::chars::graphemes;
use editor::{Block, LineKind, Scope, TableAlign, VimMode, VisualItem, VisualLine};
use gpui::{prelude::*, *};

use super::links::{BlockRunsInput, build_block_runs};
use super::paint_marks::resolve_singleton_inline_alt;
use super::render::BlockRenderCtx;
use super::review_fx::{collect_block_review_flashes, collect_block_reviews};
use super::text::{
    AltMark, HoverTint, LabMark, LabMarkSpan, LayoutCache, RichTextElement, TextLayout, TextSpec,
};
use super::view::{DragMode, EditorLabView, EditorView, LabPaintKind};
use crate::chrome::{self, hsla_hex, hsla_hex_alpha};
use crate::prefs;

// --- Unified BlockLayout ---------------------------------------------------------------------

/// Cached window-space layout for one cell inside a table row.
#[derive(Clone)]
pub struct TableCellLayout {
    pub range: Range<usize>,
    pub layout: TextLayout,
}

/// Cached window-space layout for one rendered table row (`TableHeader` or `TableRow`).
#[derive(Clone)]
pub struct TableRowLayout {
    pub bounds: Bounds<Pixels>,
    pub line_height: Pixels,
    pub font_size: f32,
    pub cells: Vec<TableCellLayout>,
}

/// Cached window-space layout for one rendered block (normal text block or table row).
#[derive(Clone)]
pub enum BlockLayout {
    Text(TextLayout),
    TableRow(TableRowLayout),
}

impl TableRowLayout {
    fn cell_for_offset(&self, offset: usize) -> Option<&TableCellLayout> {
        self.cells
            .iter()
            .find(|c| offset >= c.range.start && offset <= c.range.end)
            .or_else(|| self.cells.last())
    }

    fn cell_for_x(&self, window_x: Pixels) -> Option<&TableCellLayout> {
        if self.cells.is_empty() {
            return None;
        }
        for (i, cell) in self.cells.iter().enumerate() {
            let Some(next) = self.cells.get(i + 1) else {
                return Some(cell);
            };
            let midpoint = (cell.layout.bounds.right() + next.layout.bounds.left()) * 0.5;
            if window_x < midpoint {
                return Some(cell);
            }
        }
        self.cells.last()
    }

    pub fn position_for(&self, index: usize) -> Point<Pixels> {
        let Some(cell) = self.cell_for_offset(index) else {
            return self.bounds.origin;
        };
        cell.layout.position_for(index - cell.range.start)
    }

    pub fn position_at_row_end(&self, index: usize) -> Point<Pixels> {
        let Some(cell) = self.cell_for_offset(index) else {
            return self.bounds.origin;
        };
        cell.layout.position_at_row_end(index - cell.range.start)
    }

    pub fn caret_for(&self, p: Point<Pixels>) -> (usize, bool) {
        let Some(cell) = self.cell_for_x(p.x) else {
            return (0, false);
        };
        let (local, end) = cell.layout.caret_for(p);
        (cell.range.start + local, end)
    }

    pub fn rects_for(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut out = Vec::new();
        for cell in &self.cells {
            if cell.range.is_empty() {
                if range.start <= cell.range.start && range.end > cell.range.end {
                    let origin = cell.layout.position_for(0);
                    out.push(Bounds::new(origin, size(px(5.0), cell.layout.line_height)));
                }
                continue;
            }
            if range.end <= cell.range.start || range.start >= cell.range.end {
                continue;
            }
            let lo = range
                .start
                .saturating_sub(cell.range.start)
                .min(cell.range.len());
            let hi = range
                .end
                .saturating_sub(cell.range.start)
                .min(cell.range.len());
            if lo < hi {
                out.extend(cell.layout.rects_for_display(lo..hi, false));
            }
        }
        out
    }

    pub fn first_and_last_glyph_bounds(&self) -> Option<(f32, f32)> {
        let mut top = f32::INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for cell in &self.cells {
            if let Some((t, b)) = cell.layout.first_and_last_glyph_bounds() {
                top = top.min(t);
                bottom = bottom.max(b);
            }
        }
        if top.is_finite() && bottom.is_finite() {
            Some((top, bottom))
        } else {
            Some((
                f32::from(self.bounds.top()),
                f32::from(self.bounds.bottom()),
            ))
        }
    }

    pub fn glyph_bounds_for_range(&self, local_range: Range<usize>) -> Option<(f32, f32)> {
        let mut top = f32::INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        let mut found = false;
        for cell in &self.cells {
            if local_range.end <= cell.range.start || local_range.start >= cell.range.end {
                continue;
            }
            let lo = local_range
                .start
                .saturating_sub(cell.range.start)
                .min(cell.range.len());
            let hi = local_range
                .end
                .saturating_sub(cell.range.start)
                .min(cell.range.len());
            if lo < hi
                && let Some((t, b)) = cell.layout.glyph_bounds_for_range(lo..hi)
            {
                top = top.min(t);
                bottom = bottom.max(b);
                found = true;
            }
        }
        found.then_some((top, bottom))
    }

    /// Steps one wrapped visual line inside the cell owning `local`, returning `None` when
    /// moving past the first/last wrapped line of that cell (so caller jumps to `bi ± 1`).
    pub fn move_vertical_inside(
        &self,
        local: usize,
        at_row_end: bool,
        down: bool,
    ) -> Option<(usize, bool)> {
        let cell = self.cell_for_offset(local)?;
        let cell_local = local - cell.range.start;
        let ri = cell.layout.row_index_for_caret(cell_local, at_row_end);
        let cur_pos = if at_row_end {
            cell.layout.position_at_row_end(cell_local)
        } else {
            cell.layout.position_for(cell_local)
        };
        if down {
            if ri + 1 < cell.layout.rows.len() {
                let (ix, end) = cell.layout.caret_in_row(ri + 1, cur_pos.x);
                return Some((cell.range.start + ix, end));
            }
        } else if ri > 0 {
            let (ix, end) = cell.layout.caret_in_row(ri - 1, cur_pos.x);
            return Some((cell.range.start + ix, end));
        }
        None
    }

    /// Lands inside the column containing `window_x`, on its first visual line (`from_above`)
    /// or its last visual line (`!from_above`).
    pub fn caret_entering_from_vertical(
        &self,
        window_x: Pixels,
        from_above: bool,
    ) -> Option<(usize, bool)> {
        let cell = self.cell_for_x(window_x)?;
        if cell.layout.rows.is_empty() {
            return Some((cell.range.start, false));
        }
        let target_ri = if from_above {
            0
        } else {
            cell.layout.rows.len() - 1
        };
        let (ix, end) = cell.layout.caret_in_row(target_ri, window_x);
        Some((cell.range.start + ix, end))
    }

    /// Builds a single logical `VisualLine` across all cells for Vim `gj`/`gk`/`Ctrl+D`/`Ctrl+U`.
    pub fn visual_lines_for_vim(&self, text: &str, char_width: f32) -> Vec<VisualLine> {
        let mut items = Vec::new();
        for cell in &self.cells {
            let lo = cell.range.start.min(text.len());
            let hi = cell.range.end.min(text.len());
            if lo == hi {
                let p0 = cell.layout.position_for(0);
                items.push(VisualItem {
                    offset: lo,
                    left: f32::from(p0.x - self.bounds.left()),
                    width: char_width.max(4.0),
                });
                continue;
            }
            for g in graphemes(&text[lo..hi]) {
                let off = lo + g.start;
                let p0 = cell.layout.position_for(g.start);
                let p1 = cell.layout.position_for(g.end);
                let left = f32::from(p0.x - self.bounds.left());
                let width = if (f32::from(p1.y) - f32::from(p0.y)).abs() < 2.0 {
                    f32::from(p1.x - p0.x).max(1.0)
                } else {
                    char_width
                };
                items.push(VisualItem {
                    offset: off,
                    left,
                    width,
                });
            }
        }
        let left = items.first().map_or(0.0, |it| it.left);
        vec![VisualLine { left, items }]
    }
}

impl BlockLayout {
    pub fn as_text(&self) -> Option<&TextLayout> {
        match self {
            BlockLayout::Text(t) => Some(t),
            BlockLayout::TableRow(_) => None,
        }
    }

    pub fn bounds(&self) -> Bounds<Pixels> {
        match self {
            BlockLayout::Text(t) => t.bounds,
            BlockLayout::TableRow(r) => r.bounds,
        }
    }

    pub fn line_height(&self) -> Pixels {
        match self {
            BlockLayout::Text(t) => t.line_height,
            BlockLayout::TableRow(r) => r.line_height,
        }
    }

    pub fn font_size(&self) -> f32 {
        match self {
            BlockLayout::Text(t) => t.font_size,
            BlockLayout::TableRow(r) => r.font_size,
        }
    }

    pub fn position_for(&self, index: usize) -> Point<Pixels> {
        match self {
            BlockLayout::Text(t) => t.position_for(index),
            BlockLayout::TableRow(r) => r.position_for(index),
        }
    }

    pub fn position_at_row_end(&self, index: usize) -> Point<Pixels> {
        match self {
            BlockLayout::Text(t) => t.position_at_row_end(index),
            BlockLayout::TableRow(r) => r.position_at_row_end(index),
        }
    }

    pub fn caret_for(&self, p: Point<Pixels>) -> (usize, bool) {
        match self {
            BlockLayout::Text(t) => t.caret_for(p),
            BlockLayout::TableRow(r) => r.caret_for(p),
        }
    }

    pub fn rects_for(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        match self {
            BlockLayout::Text(t) => t.rects_for(range),
            BlockLayout::TableRow(r) => r.rects_for(range),
        }
    }

    pub fn first_and_last_glyph_bounds(&self) -> Option<(f32, f32)> {
        match self {
            BlockLayout::Text(t) => t.first_and_last_glyph_bounds(),
            BlockLayout::TableRow(r) => r.first_and_last_glyph_bounds(),
        }
    }

    pub fn glyph_bounds_for_range(&self, local_range: Range<usize>) -> Option<(f32, f32)> {
        match self {
            BlockLayout::Text(t) => t.glyph_bounds_for_range(local_range),
            BlockLayout::TableRow(r) => r.glyph_bounds_for_range(local_range),
        }
    }

    pub fn step_vertical_inside(
        &self,
        local: usize,
        at_row_end: bool,
        down: bool,
    ) -> Option<(usize, bool)> {
        match self {
            BlockLayout::TableRow(r) => r.move_vertical_inside(local, at_row_end, down),
            BlockLayout::Text(t) => {
                let ri = t.row_index_for_caret(local, at_row_end);
                let cur_pos = if at_row_end {
                    t.position_at_row_end(local)
                } else {
                    t.position_for(local)
                };
                if down {
                    (ri + 1 < t.rows.len()).then(|| t.caret_in_row(ri + 1, cur_pos.x))
                } else {
                    (ri > 0).then(|| t.caret_in_row(ri - 1, cur_pos.x))
                }
            }
        }
    }

    pub fn caret_entering_from_vertical(
        &self,
        window_x: Pixels,
        from_above: bool,
    ) -> Option<(usize, bool)> {
        match self {
            BlockLayout::TableRow(r) => r.caret_entering_from_vertical(window_x, from_above),
            BlockLayout::Text(t) => (!t.rows.is_empty()).then(|| {
                let ri = if from_above { 0 } else { t.rows.len() - 1 };
                t.caret_in_row(ri, window_x)
            }),
        }
    }
}

// --- Proportional column width allocator -----------------------------------------------------

/// Solved layout geometry for one contiguous Markdown table.
#[derive(Clone, Debug)]
pub(super) struct TableGeometry {
    pub table_left: f32,
    pub table_w: f32,
    pub col_widths: Vec<f32>,
    pub pad_x: f32,
    pub pad_y: f32,
    pub font_size: f32,
    pub line_height: f32,
}

/// What every row of one table shares, solved once per frame.
pub(super) struct TableFrame {
    span: Range<usize>,
    geom: TableGeometry,
    aligns: Vec<TableAlign>,
}

/// The table drawn last in this frame. It lives only as long as the frame's row builder, so
/// an edit, resize or font change can never see stale widths.
pub(super) type TableFrameMemo = RefCell<Option<Rc<TableFrame>>>;

fn table_frame(
    memo: &TableFrameMemo,
    blocks: &[Block],
    index: usize,
    vw_total: f32,
    col_w: f32,
    body_font_size: f32,
) -> Option<Rc<TableFrame>> {
    if let Some(hit) = memo.borrow().as_ref().filter(|t| t.span.contains(&index)) {
        return Some(hit.clone());
    }
    let span = editor::table::table_span(blocks, index)?;
    let made = Rc::new(TableFrame {
        geom: compute_table_geometry(blocks, span.clone(), vw_total, col_w, body_font_size),
        aligns: editor::table::table_aligns_at(blocks, index),
        span,
    });
    *memo.borrow_mut() = Some(made.clone());
    Some(made)
}

fn estimate_run_width(text: &str, fs: f32, is_code: bool, is_header: bool) -> f32 {
    let char_em = if is_code {
        0.58
    } else if is_header {
        0.55
    } else {
        0.51
    };
    let mut w = 0.0f32;
    for ch in text.chars() {
        let factor =
            match ch {
                ' ' => 0.30,
                'i' | 'l' | 'I' | '1' | '.' | ',' | ':' | ';' | '|' | '!' | '\'' | '/' => {
                    if is_code { char_em } else { 0.30 }
                }
                'm' | 'w' | 'M' | 'W' => {
                    if is_code {
                        char_em
                    } else {
                        0.76
                    }
                }
                c if (c as u32) >= 0x2E80 => 1.0,
                _ => char_em,
            };
        w += fs * factor;
    }
    if is_code && !text.is_empty() {
        w += 8.0; // inline code chip horizontal breathing room
    }
    w
}

/// Computes proportional column widths and centered table measure for `blocks[span]`.
pub(super) fn compute_table_geometry(
    blocks: &[Block],
    span: Range<usize>,
    vw_total: f32,
    col_w: f32,
    body_font_size: f32,
) -> TableGeometry {
    let header = &blocks[span.start];
    let ncols = editor::table::cell_count(&header.text()).max(1);
    let font_size = (body_font_size * 0.84).clamp(12.5, 16.0);
    let line_height = (font_size * 1.46).round();
    let pad_x = 12.0;
    let pad_y = 7.0;

    let mut min_w = vec![48.0f32; ncols];
    let mut header_w = vec![48.0f32; ncols];
    let mut col_samples: Vec<Vec<f32>> = vec![Vec::new(); ncols];

    for (row_off, block) in blocks[span.clone()].iter().enumerate() {
        let is_header = row_off == 0;
        let cells = editor::table::cell_runs_of(&block.runs);
        for c in 0..ncols {
            let Some(cell_runs) = cells.get(c) else {
                continue;
            };
            let mut total_w = 0.0f32;
            let mut max_word_w = 0.0f32;
            for r in cell_runs {
                total_w += estimate_run_width(&r.text, font_size, r.code, is_header);
                for word in r.text.split([' ', '/']) {
                    let ww = estimate_run_width(word, font_size, r.code, is_header);
                    max_word_w = max_word_w.max(ww);
                }
            }
            let padded_total = total_w + pad_x * 2.0 + 4.0;
            // Sublinear damping above 190px keeps long paths generous without starving neighbors.
            let damped = if padded_total > 190.0 {
                190.0 + (padded_total - 190.0).powf(0.88)
            } else {
                padded_total
            };
            col_samples[c].push(damped.min(380.0));

            if is_header {
                let header_floor = (max_word_w + pad_x * 2.0 + 4.0).clamp(54.0, 128.0);
                min_w[c] = min_w[c].max(header_floor);
                header_w[c] = (padded_total.min(220.0)).max(header_floor);
            } else {
                let body_floor = (max_word_w.min(82.0) + pad_x * 2.0).clamp(50.0, 108.0);
                min_w[c] = min_w[c].max(body_floor);
            }
        }
    }
    let mut pref_w = vec![64.0f32; ncols];
    for c in 0..ncols {
        let samples = &mut col_samples[c];
        samples.sort_by(f32::total_cmp);
        let p80 = if samples.is_empty() {
            64.0
        } else {
            let idx = ((samples.len() - 1) * 4) / 5;
            samples[idx]
        };
        let max_s = samples.last().copied().unwrap_or(64.0);
        // Blend 75% p80 + 25% max so one outlier row never bloats a compact column like `Port`.
        pref_w[c] = (p80 * 0.75 + max_s * 0.25).max(header_w[c]).max(min_w[c]);
    }

    let sum_pref: f32 = pref_w.iter().sum();
    let available = (vw_total - chrome::GUTTER_WIDTH * 2.0).max(160.0);
    // Wide 4+ column tables expand gently beyond the narrow prose measure when viewport allows,
    // staying cleanly centered and never overflowing horizontally.
    let wide_cap = if ncols >= 4 {
        (col_w * 1.54).min(available - 12.0).max(col_w)
    } else {
        col_w
    };
    let table_w = if ncols >= 4 && sum_pref > col_w {
        sum_pref.clamp(col_w, wide_cap)
    } else {
        col_w.min(available)
    }
    .floor();
    let table_left = ((vw_total - table_w) * 0.5)
        .max(chrome::GUTTER_WIDTH * 0.5)
        .floor();

    let col_widths = allocate_column_widths(&min_w, &pref_w, table_w);
    TableGeometry {
        table_left,
        table_w,
        col_widths,
        pad_x,
        pad_y,
        font_size,
        line_height,
    }
}

fn allocate_column_widths(min_w: &[f32], pref_w: &[f32], total_w: f32) -> Vec<f32> {
    let ncols = min_w.len().max(1);
    let sum_pref: f32 = pref_w.iter().sum();
    let sum_min: f32 = min_w.iter().sum();

    let mut widths = vec![0.0f32; ncols];
    if sum_pref <= total_w {
        let extra = total_w - sum_pref;
        let denom = sum_pref.max(1.0);
        for c in 0..ncols {
            widths[c] = (pref_w[c] + extra * (pref_w[c] / denom)).floor();
        }
    } else if sum_min >= total_w {
        let scale = total_w / sum_min.max(1.0);
        for c in 0..ncols {
            widths[c] = (min_w[c] * scale).floor().max(28.0);
        }
    } else {
        let avail_flex = total_w - sum_min;
        let sum_flex = (sum_pref - sum_min).max(1.0);
        for c in 0..ncols {
            let flex = (pref_w[c] - min_w[c]).max(0.0);
            widths[c] = (min_w[c] + avail_flex * (flex / sum_flex)).floor();
        }
    }

    // Absorb floor rounding remainder into the widest column so borders align to exact `table_w`.
    let used: f32 = widths.iter().sum();
    let diff = total_w - used;
    if diff.abs() >= 0.5
        && let Some((widest, _)) = widths
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
    {
        widths[widest] = (widths[widest] + diff).max(28.0);
    }
    widths
}

// --- Wrapper element populating BlockLayout::TableRow ----------------------------------------

struct TableRowWrapperElement {
    block_idx: usize,
    cell_ranges: Vec<Range<usize>>,
    line_height: Pixels,
    font_size: f32,
    cell_cache: LayoutCache,
    editor_cache: LayoutCache,
    child: AnyElement,
}

impl Element for TableRowWrapperElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = self.child.request_layout(window, cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
        let cell_map = self.cell_cache.borrow();
        let mut cells = Vec::with_capacity(self.cell_ranges.len());
        for (ci, range) in self.cell_ranges.iter().enumerate() {
            if let Some(layout) = cell_map.get(&ci).and_then(BlockLayout::as_text) {
                cells.push(TableCellLayout {
                    range: range.clone(),
                    layout: layout.clone(),
                });
            }
        }
        self.editor_cache.borrow_mut().insert(
            self.block_idx,
            BlockLayout::TableRow(TableRowLayout {
                bounds,
                line_height: self.line_height,
                font_size: self.font_size,
                cells,
            }),
        );
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

// --- Table row builder on EditorView ---------------------------------------------------------

impl EditorView {
    pub(super) fn build_table_row_element(
        &self,
        block_idx: usize,
        ctx: &BlockRenderCtx<'_>,
    ) -> AnyElement {
        let Some(block_line) = ctx.lines.get(block_idx) else {
            return div().into_any_element();
        };
        let blocks = self.doc.blocks();
        let Some(table) = table_frame(
            ctx.table,
            blocks,
            block_idx,
            ctx.vw_total,
            ctx.col_w,
            self.opts.prefs.font_size,
        ) else {
            return div().into_any_element();
        };
        let TableFrame { span, geom, aligns } = table.as_ref();
        let is_header = block_line.kind == LineKind::TableHeader;
        let is_first = block_idx == span.start;
        let is_last = block_idx + 1 == span.end;
        let row_in_table = block_idx - span.start;

        let palette = ctx.palette;
        let (block_start, block_end) = (block_line.range.start, block_line.range.end);
        let row_text = &self.doc.text()[block_line.range.clone()];
        let cell_ranges = editor::table::cell_ranges(row_text);
        let selection = self.doc.selection();
        let show_alts = !self.opts.mode.is_read_mode() && self.opts.marks.is_shown();
        let block_caret = matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        );
        let caret_byte = if block_caret {
            self.doc.vim_cursor()
        } else {
            selection.start
        };
        let show_caret_for_focus = ctx.editor_focused || self.opts.overflow_landing.is_active();
        let row_has_caret = self.opts.caret.is_shown()
            && self.opts.active_panel_vid.is_none()
            && show_caret_for_focus
            && (block_caret || selection.is_empty())
            && (block_start..=block_end).contains(&caret_byte);
        let active_cell_idx = if row_has_caret && !self.opts.mode.is_read_mode() {
            Some(editor::table::cell_index_at(
                row_text,
                caret_byte - block_start,
            ))
        } else {
            None
        };

        let outer_border = hsla_hex_alpha(palette.text, if palette.dark { 0.14 } else { 0.16 });
        let inner_border = hsla_hex_alpha(palette.text, if palette.dark { 0.08 } else { 0.10 });
        let header_bottom = hsla_hex_alpha(palette.text, if palette.dark { 0.16 } else { 0.18 });
        let row_bg = if is_header {
            hsla_hex_alpha(palette.text, if palette.dark { 0.055 } else { 0.045 })
        } else if row_in_table.is_multiple_of(2) {
            hsla_hex_alpha(palette.text, if palette.dark { 0.022 } else { 0.02 })
        } else {
            hsla(0.0, 0.0, 0.0, 0.0)
        };
        let active_cell_bg = hsla_hex_alpha(palette.accent, if palette.dark { 0.08 } else { 0.06 });

        let font_family = crate::prefs::resolve_font_family(&self.opts.prefs.font).to_string();
        let base_font = crate::chrome::font_with_symbol_fallbacks(font_family.clone());
        let body_decor_scale = geom.font_size / 20.0;
        let panel_t = self.opts.panel_dim_t;
        let cell_cache: LayoutCache = Rc::new(RefCell::new(HashMap::new()));

        let mut row_flex = div()
            .flex()
            .flex_row()
            .items_stretch()
            .w(px(geom.table_w))
            .bg(row_bg)
            .border_l_1()
            .border_r_1()
            .border_color(outer_border)
            .when(is_first, |d| d.border_t_1().rounded_t(px(6.0)))
            .when(is_last, |d| d.border_b_1().rounded_b(px(6.0)))
            .when(!is_last, |d| {
                // Separate header with crisper divider, body rows with quiet hairlines.
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(1.0))
                        .bg(if is_header {
                            header_bottom
                        } else {
                            inner_border
                        }),
                )
            })
            .relative();

        for (ci, cr) in cell_ranges.iter().enumerate() {
            let cw = geom.col_widths.get(ci).copied().unwrap_or(80.0);
            let cell_abs_start = block_start + cr.start;
            let cell_abs_end = block_start + cr.end;
            let cell_text = &row_text[cr.clone()];
            let cell_has_panel_target = ctx
                .active_panel_range
                .is_some_and(|r| r.start < cell_abs_end && cell_abs_start < r.end);

            let mut code_ranges = Vec::new();
            let mut link_ranges = Vec::new();
            let span_idx = ctx.spans.partition_point(|s| s.range.end <= cell_abs_start);
            for s in &ctx.spans[span_idx..] {
                if s.range.start >= cell_abs_end {
                    break;
                }
                let lo = s
                    .range
                    .start
                    .saturating_sub(cell_abs_start)
                    .min(cell_text.len());
                let hi = s
                    .range
                    .end
                    .saturating_sub(cell_abs_start)
                    .min(cell_text.len());
                if lo < hi {
                    if s.code {
                        code_ranges.push(lo..hi);
                    }
                    if s.href.is_some() && self.drag == DragMode::None {
                        link_ranges.push(lo..hi);
                    }
                }
            }

            let runs = build_block_runs(BlockRunsInput {
                text: cell_text,
                block_start: cell_abs_start,
                level: if is_header { 3 } else { 0 },
                is_quote: false,
                is_code: false,
                is_task_checked: false,
                base_font: &base_font,
                palette,
                spans: ctx.spans,
                span_idx,
                lab_settled: ctx.lab_reveal.is_settled(),
                lab: &self.opts.lab,
                active_panel_range: ctx.active_panel_range,
                block_has_panel_target: cell_has_panel_target,
                panel_t,
            });
            // Header cells use Semibold (calm editorial contrast, not oversized H3 Bold).
            let runs = if is_header {
                runs.into_iter()
                    .map(|mut r| {
                        if r.font.weight == FontWeight::BOLD
                            && !ctx.spans.iter().any(|s| {
                                s.bold
                                    && s.range.start < cell_abs_end
                                    && s.range.end > cell_abs_start
                            })
                        {
                            r.font.weight = FontWeight::SEMIBOLD;
                        }
                        r
                    })
                    .collect()
            } else {
                runs
            };

            let mut spec = TextSpec::from_palette(
                palette,
                font_family.clone(),
                geom.font_size,
                geom.line_height,
            );
            spec.align = match aligns.get(ci).copied().unwrap_or_default() {
                TableAlign::Left => TextAlign::Left,
                TableAlign::Center => TextAlign::Center,
                TableAlign::Right => TextAlign::Right,
            };
            if is_header {
                spec.weight = FontWeight::SEMIBOLD;
                spec.color = palette.heading_hsla();
            }

            let mut el = RichTextElement::plain(ci, cell_text.to_owned(), spec, cell_cache.clone());
            el.runs = runs;
            el.code_ranges = code_ranges;
            el.link_ranges = link_ranges;
            el.decor_scale = body_decor_scale;
            el.shaped_cache = Some(self.shaped_cache.clone());
            #[cfg(feature = "test-support")]
            {
                el.shaped_counter = Some(self.frame_blocks_shaped.clone());
            }

            if row_has_caret
                && editor::table::cell_index_at(row_text, caret_byte - block_start) == ci
            {
                let local_in_cell = (caret_byte - block_start).saturating_sub(cr.start);
                el.caret = Some(local_in_cell.min(cell_text.len()));
                el.caret_row_end = !block_caret && self.at_row_end;
                el.caret_alpha = ctx.caret_alpha;
                el.block_caret = block_caret;
                el.enclosing_pills = block_caret.then(|| self.painted_inline_pills.clone());
            }

            if let Some(m) = &self.marked
                && m.end > cell_abs_start
                && m.start < cell_abs_end
            {
                let lo = m.start.saturating_sub(cell_abs_start).min(cell_text.len());
                let hi = m.end.saturating_sub(cell_abs_start).min(cell_text.len());
                el.marked = Some(lo..hi);
            }

            if let Some((hr, scope)) = ctx.hovered_alt
                && ctx.hover_tint_alpha > 0.002
                && hr.end > cell_abs_start
                && hr.start < cell_abs_end
                && !matches!(scope, Scope::Paragraph)
            {
                let lo = hr.start.saturating_sub(cell_abs_start).min(cell_text.len());
                let hi = hr.end.saturating_sub(cell_abs_start).min(cell_text.len());
                el.hover_tint = Some(HoverTint::Inline {
                    range: lo..hi,
                    scope: *scope,
                    color: hsla_hex_alpha(
                        palette.hover,
                        prefs::strength::HOVER * ctx.hover_tint_alpha,
                    ),
                    body_scale: body_decor_scale,
                });
            }

            if show_alts {
                let word_line_color = hsla_hex_alpha(palette.accent, prefs::strength::WORD_LINE);
                let sentence_line_color =
                    hsla_hex_alpha(palette.sentence_dot, prefs::strength::SENTENCE_LINE);
                let ring_color = hsla_hex(palette.ring);
                for g in ctx.groups {
                    if matches!(g.scope, Scope::Paragraph)
                        || g.range.end <= cell_abs_start
                        || g.range.start >= cell_abs_end
                    {
                        continue;
                    }
                    let lo = g
                        .range
                        .start
                        .saturating_sub(cell_abs_start)
                        .min(cell_text.len());
                    let hi = g
                        .range
                        .end
                        .saturating_sub(cell_abs_start)
                        .min(cell_text.len());
                    let (line_color, dot_color) = match g.scope {
                        Scope::Word | Scope::Phrase => (word_line_color, palette.accent_hsla()),
                        Scope::Sentence => (sentence_line_color, hsla_hex(palette.sentence_dot)),
                        Scope::Paragraph => continue,
                    };
                    let variants = if self.opts.active_panel_vid.as_deref() == Some(g.id.as_str()) {
                        g.variants.max(self.opts.active_panel_rows)
                    } else {
                        g.variants
                    };
                    el.alts.push(AltMark {
                        seed: g.id.clone(),
                        range: lo..hi,
                        scope: g.scope,
                        variants,
                        active: g.active,
                        line_color,
                        dot_color,
                        ring_color,
                    });
                }
                if let Some(singleton) = resolve_singleton_inline_alt(
                    self.opts.active_panel_vid.as_deref(),
                    self.opts.active_panel_rows,
                    ctx.groups,
                    self.doc.groups(),
                    self.opts
                        .active_panel_vid
                        .as_deref()
                        .and_then(|vid| self.doc.group_range(vid)),
                    cell_abs_start,
                    cell_abs_end,
                    palette,
                ) {
                    el.alts.push(singleton);
                }
                super::alt_geom::dedup_coincident_inline_alts(
                    &mut el.alts,
                    self.opts.active_panel_vid.as_deref(),
                );
            }

            let (cell_inline_reviews, _) = collect_block_reviews(
                ctx.inline_reviews,
                ctx.paragraph_reviews,
                block_idx,
                cell_abs_start,
                cell_abs_end,
                cell_text.len(),
            );
            el.reviews = cell_inline_reviews;
            el.review_flashes = collect_block_review_flashes(
                ctx.review_flashes,
                block_idx,
                cell_abs_start,
                cell_abs_end,
                cell_text.len(),
                palette,
            );

            el.lab_reveal = ctx.lab_reveal;
            if let EditorLabView::Marks { items, current, .. } = &self.opts.lab {
                let lab_wash = hsla_hex_alpha(palette.lab, prefs::strength::LAB_WASH);
                let lab_col = hsla_hex(palette.lab);
                for (idx, sug) in items.iter().enumerate() {
                    if sug.range.end <= cell_abs_start || sug.range.start >= cell_abs_end {
                        continue;
                    }
                    let lo = sug
                        .range
                        .start
                        .saturating_sub(cell_abs_start)
                        .min(cell_text.len());
                    let hi = sug
                        .range
                        .end
                        .saturating_sub(cell_abs_start)
                        .min(cell_text.len());
                    if !ctx.lab_reveal.is_settled() && sug.kind == LabPaintKind::Cut && lo < hi {
                        el.lab_trim_ranges.push(lo..hi);
                    }
                    let is_current = *current == Some(idx);
                    let is_trim = sug.kind != LabPaintKind::Mark;
                    let wash = (!is_trim && is_current).then_some(lab_wash);
                    let underline = (!is_trim || is_current).then_some(lab_col);
                    if wash.is_some() || underline.is_some() {
                        el.lab_marks.push(LabMark {
                            range: lo..hi,
                            wash,
                            underline,
                            span: LabMarkSpan::SingleBlock,
                        });
                    }
                }
            }

            let is_active_cell = active_cell_idx == Some(ci);
            let pad_y = if is_header {
                geom.pad_y + 1.0
            } else {
                geom.pad_y
            };
            let cell_div = div()
                .w(px(cw))
                .flex_shrink_0()
                .px(px(geom.pad_x))
                .py(px(pad_y))
                .overflow_hidden()
                .when(ci > 0, |d| d.border_l_1().border_color(inner_border))
                .when(is_active_cell, |d| d.bg(active_cell_bg))
                .child(el);

            row_flex = row_flex.child(cell_div);
        }

        let wrapped = TableRowWrapperElement {
            block_idx,
            cell_ranges,
            line_height: px(geom.line_height),
            font_size: geom.font_size,
            cell_cache,
            editor_cache: self.cache.clone(),
            child: row_flex.into_any_element(),
        };

        div()
            .w_full()
            .pl(px(geom.table_left))
            .when(is_first, |d| d.pt(px(8.0)))
            .when(is_last, |d| d.pb(px(10.0)))
            .child(div().w(px(geom.table_w)).cursor_text().child(wrapped))
            .into_any_element()
    }
}
