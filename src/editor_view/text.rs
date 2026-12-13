//! Rich text GPUI element ported from `refs/quiet-md/src/editor/text.rs` (MIT),
//! adapted for Thought Box's typography and inline overlays.
//!
//! Key guarantees inherited from `quiet-md`:
//! - Text runs are NEVER split for selection, hover, review, or Lab washes, so selecting
//!   text never shifts glyph kerning or subpixel positions.
//! - Each wrapped visual row tracks its exact `(range, hard, y, h, x0, x1)` for subpixel
//!   hit-testing, wrap-boundary caret placement (`at_row_end`), and BiDi/RTL geometry.
//! - `LayoutCache` stores each rendered block's `TextLayout` for O(visible) hit-testing.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::*;

use super::bidi;
use super::metrics;
pub use super::paint_marks::{
    AltMark, HoverTint, ParagraphAltMark, ParagraphReviewMark, ReviewMark,
};
use super::paint_marks::{
    paint_code_pills, paint_hover_tint, paint_inline_alts, paint_paragraph_alt, paint_reviews,
    paint_tracked_line,
};
use super::shaped_cache::{ShapedBlock, ShapedBlockCache, ShapedLookup};
use super::wrap::{row_starts, shape_css_wrapped_segments};
use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::prefs;

/// Laid-out bounding box of one visible visual line in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineBox {
    pub origin: Point<Pixels>,
    pub size: Size<Pixels>,
}

/// One visual (wrapped) row of a laid-out block.
#[derive(Clone, Debug)]
pub struct Row {
    pub range: Range<usize>,
    pub hard: usize,
    pub y: Pixels,
    pub h: Pixels,
    pub x0: Pixels,
    pub x1: Pixels,
}

/// Cached geometry for one rendered block or text field.
pub struct TextLayout {
    pub bounds: Bounds<Pixels>,
    pub lines: Rc<[(usize, WrappedLine)]>,
    pub rows: Rc<[Row]>,
    pub line_height: Pixels,
    pub font_size: f32,
    pub letter_spacing: f32,
}

impl TextLayout {
    pub fn row_for(&self, index: usize) -> usize {
        for (i, r) in self.rows.iter().enumerate() {
            let last_of_hard = self.rows.get(i + 1).is_none_or(|n| n.hard != r.hard);
            if index >= r.range.start
                && (index < r.range.end || (last_of_hard && index == r.range.end))
            {
                return i;
            }
        }
        self.rows.len().saturating_sub(1)
    }

    pub fn row_wraps(&self, ri: usize) -> bool {
        matches!(
            (self.rows.get(ri), self.rows.get(ri + 1)),
            (Some(r), Some(n)) if r.hard == n.hard
        )
    }

    fn row_ending_at(&self, index: usize) -> Option<usize> {
        (0..self.rows.len()).find(|&ri| self.row_wraps(ri) && self.rows[ri].range.end == index)
    }

    pub fn row_index_for_caret(&self, index: usize, at_row_end: bool) -> usize {
        match at_row_end.then(|| self.row_ending_at(index)).flatten() {
            Some(ri) => ri,
            None => self.row_for(index),
        }
    }

    pub fn position_for(&self, index: usize) -> Point<Pixels> {
        self.position_in_row(self.row_for(index), index)
    }

    pub fn position_at_row_end(&self, index: usize) -> Point<Pixels> {
        self.position_in_row(
            self.row_ending_at(index)
                .unwrap_or_else(|| self.row_for(index)),
            index,
        )
    }

    fn position_in_row(&self, ri: usize, index: usize) -> Point<Pixels> {
        let Some(r) = self.rows.get(ri) else {
            return self.bounds.origin;
        };
        let x = self.x_in_row(r, index) - r.x0;
        point(self.bounds.left() + x, self.bounds.top() + r.y)
    }

    fn x_in_row(&self, r: &Row, index: usize) -> Pixels {
        let (start, line) = &self.lines[r.hard];
        let i = index.saturating_sub(*start).min(line.len());
        let l = &line.unwrapped_layout;
        if bidi::has_rtl(&line.text)
            && let Some(x) = bidi::x_for_index(l, &line.text, r.x0..r.x1, i)
        {
            return x;
        }
        let base = l.x_for_index(i);
        if self.letter_spacing.abs() > 0.001 {
            let chars = line.text.get(..i).map_or(0, |s| s.chars().count());
            base + px(chars as f32 * self.letter_spacing)
        } else {
            base
        }
    }

    pub fn caret_for(&self, p: Point<Pixels>) -> (usize, bool) {
        if self.rows.is_empty() {
            return (0, false);
        }
        let local_y = p.y - self.bounds.top();
        let ri = if local_y < px(0.0) {
            0
        } else {
            self.rows
                .iter()
                .position(|r| local_y < r.y + r.h)
                .unwrap_or(self.rows.len() - 1)
        };
        self.caret_in_row(ri, p.x)
    }

    pub fn caret_in_row(&self, ri: usize, window_x: Pixels) -> (usize, bool) {
        let r = &self.rows[ri];
        let (start, line) = &self.lines[r.hard];
        let x = window_x - self.bounds.left() + r.x0;
        let l = &line.unwrapped_layout;
        let rtl = if bidi::has_rtl(&line.text) {
            bidi::index_for_x(l, &line.text, r.x0..r.x1, x)
        } else {
            None
        };
        let ix = (start + rtl.unwrap_or_else(|| l.closest_index_for_x(x.max(px(0.0)))))
            .clamp(r.range.start, r.range.end);
        (ix, self.row_wraps(ri) && ix == r.range.end)
    }

    /// Exact window-space rectangles covering `range`, one per visual row, without splitting text runs.
    pub fn rects_for(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut out = Vec::new();
        for (ri, r) in self.rows.iter().enumerate() {
            let a = range.start.max(r.range.start);
            let b = range.end.min(r.range.end);
            let last_of_hard = self.rows.get(ri + 1).is_none_or(|n| n.hard != r.hard);
            if a > b || (a == b && !(range.start <= r.range.start && range.end > r.range.end)) {
                continue;
            }
            let (start, line) = &self.lines[r.hard];
            let top = self.bounds.top() + r.y;
            let rect = |xa: Pixels, xb: Pixels| {
                let (xa, xb) = (xa - r.x0, xb - r.x0);
                Bounds::from_corners(
                    point(self.bounds.left() + xa, top),
                    point(self.bounds.left() + xb, top + self.line_height),
                )
            };
            if bidi::has_rtl(&line.text) {
                let l = &line.unwrapped_layout;
                let mut parts = bidi::ranges_for(l, &line.text, r.x0..r.x1, a - start..b - start);
                if parts.is_empty() {
                    let x = self.x_in_row(r, a);
                    parts.push((x, x));
                }
                if range.end > r.range.end && last_of_hard {
                    if bidi::rtl_line(&line.text) {
                        if let Some(first) = parts
                            .iter_mut()
                            .min_by(|p, q| f32::from(p.0).total_cmp(&f32::from(q.0)))
                        {
                            first.0 -= px(5.0);
                        }
                    } else if let Some(last) = parts
                        .iter_mut()
                        .max_by(|p, q| f32::from(p.1).total_cmp(&f32::from(q.1)))
                    {
                        last.1 += px(5.0);
                    }
                }
                out.extend(parts.into_iter().map(|(xa, xb)| rect(xa, xb)));
                continue;
            }
            let xa = self.x_in_row(r, a);
            let mut xb = self.x_in_row(r, b);
            if range.end > r.range.end && last_of_hard {
                xb += px(5.0);
            }
            out.push(rect(xa, xb));
        }
        out
    }

    pub fn text_width(&self) -> Pixels {
        self.lines
            .iter()
            .map(|(_, l)| l.unwrapped_layout.width)
            .fold(px(0.0), Pixels::max)
    }

    fn row_metrics(&self, row: &Row) -> Option<(f32, f32, f32)> {
        let (_, line) = self.lines.get(row.hard)?;
        let ul = &line.unwrapped_layout;
        let pad_top = ((self.line_height - (ul.ascent + ul.descent)) * 0.5).max(px(0.0));
        let top = f32::from(self.bounds.top() + row.y + pad_top);
        let baseline = top + f32::from(ul.ascent);
        let bottom = baseline + f32::from(ul.descent);
        Some((top, baseline, bottom))
    }

    pub fn baseline_for_y(&self, y: Pixels) -> f32 {
        let target = f32::from(y);
        self.rows
            .iter()
            .min_by(|a, b| {
                let da = (f32::from(self.bounds.top() + a.y) - target).abs();
                let db = (f32::from(self.bounds.top() + b.y) - target).abs();
                da.total_cmp(&db)
            })
            .and_then(|r| self.row_metrics(r))
            .map_or_else(
                || target + f32::from(self.line_height) * 0.72,
                |(_, b, _)| b,
            )
    }

    pub fn first_and_last_baselines(&self) -> Option<(f32, f32)> {
        let first = self.row_metrics(self.rows.first()?)?.1;
        let last = self.row_metrics(self.rows.last()?)?.1;
        Some((first, last))
    }

    pub fn first_and_last_glyph_bounds(&self) -> Option<(f32, f32)> {
        let first = self.row_metrics(self.rows.first()?)?.0;
        let last = self.row_metrics(self.rows.last()?)?.2;
        Some((first, last))
    }

    /// Vertical glyph bounds `(top, bottom)` for all visual rows intersecting `local_range`.
    pub fn glyph_bounds_for_range(&self, local_range: Range<usize>) -> Option<(f32, f32)> {
        if local_range.is_empty() {
            return None;
        }
        let mut top = f32::INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        let mut found = false;
        for row in self.rows.iter() {
            let intersects = if row.range.is_empty() {
                local_range.start <= row.range.start && row.range.start < local_range.end
            } else {
                row.range.start < local_range.end && local_range.start < row.range.end
            };
            if !intersects {
                continue;
            }
            let (r_top, r_bottom) = self.row_metrics(row).map_or_else(
                || {
                    (
                        f32::from(self.bounds.top() + row.y),
                        f32::from(self.bounds.top() + row.y + row.h),
                    )
                },
                |(t, _, b)| (t, b),
            );
            top = top.min(r_top);
            bottom = bottom.max(r_bottom);
            found = true;
        }
        found.then_some((top, bottom))
    }
}

/// Single-line horizontal scroll keeping the caret 8pt inside the visible box (`quiet-md`).
pub fn hscroll(text_w: Pixels, caret_x: Pixels, view_w: Pixels, prev: Pixels) -> Pixels {
    let pad = px(8.0);
    let max = (text_w + pad - view_w).max(px(0.0));
    let mut s = prev.min(max);
    if caret_x - s > view_w - pad {
        s = caret_x - (view_w - pad);
    } else if caret_x - s < pad {
        s = caret_x - pad;
    }
    s.max(px(0.0)).min(max)
}

pub type LayoutCache = Rc<RefCell<HashMap<usize, TextLayout>>>;

/// Maps a window-space point to `(block_id, local_byte_offset, at_row_end)` across visible blocks.
pub fn hit_test(cache: &LayoutCache, p: Point<Pixels>) -> Option<(usize, usize, bool)> {
    let map = cache.borrow();
    if map.is_empty() {
        return None;
    }
    // Prefer a block whose vertical span contains `p.y`.
    if let Some((&id, layout)) = map
        .iter()
        .find(|(_, l)| p.y >= l.bounds.top() && p.y <= l.bounds.bottom())
    {
        let (ix, end) = layout.caret_for(p);
        return Some((id, ix, end));
    }
    // Otherwise snap to the closest block vertically.
    let (&id, layout) = map.iter().min_by(|(_, a), (_, b)| {
        let dy = |l: &TextLayout| {
            if p.y < l.bounds.top() {
                f32::from(l.bounds.top() - p.y)
            } else {
                f32::from(p.y - l.bounds.bottom())
            }
        };
        dy(a).total_cmp(&dy(b))
    })?;
    let (ix, end) = layout.caret_for(p);
    Some((id, ix, end))
}

#[derive(Clone)]
pub struct TextSpec {
    pub font_family: SharedString,
    pub size: f32,
    pub line_height: f32,
    pub letter_spacing: f32,
    pub weight: FontWeight,
    pub italic: bool,
    pub color: Hsla,
    pub wrap: bool,
    pub caret_color: Hsla,
    pub selection_pill: Hsla,
    pub selection_edge: Hsla,
    pub selection_rail: Hsla,
    pub block_caret_color: Hsla,
    pub code_bg: Hsla,
    pub code_edge: Hsla,
}

impl TextSpec {
    pub fn from_palette(
        palette: &ThemePalette,
        font_family: impl Into<SharedString>,
        size: f32,
        line_height: f32,
    ) -> Self {
        Self {
            font_family: font_family.into(),
            size,
            line_height,
            letter_spacing: 0.0,
            weight: FontWeight::NORMAL,
            italic: false,
            color: palette.text_hsla(),
            wrap: true,
            caret_color: palette.text_hsla(),
            // `web/styles/base.css:65-68`
            selection_pill: hsla_hex_alpha(palette.accent, 0.20),
            selection_edge: hsla_hex_alpha(palette.accent, 0.24),
            selection_rail: hsla_hex_alpha(palette.accent, 0.84),
            block_caret_color: hsla_hex_alpha(palette.accent, prefs::strength::BLOCK_CARET),
            code_bg: hsla_hex_alpha(palette.text, metrics::CODE_BG_ALPHA),
            code_edge: hsla_hex_alpha(palette.text, metrics::CODE_EDGE_ALPHA),
        }
    }
}

/// Inline Lab mark painted behind/under intact text (`web/styles/lab.css:442-475`).
#[derive(Clone, Debug)]
pub struct LabMark {
    pub range: Range<usize>,
    pub wash: Option<Hsla>,
    pub underline: Option<Hsla>,
}

/// Styled run input for `RichTextElement` (block-local byte range).
#[derive(Clone)]
pub struct StyledRun {
    pub len: usize,
    pub font: Font,
    pub color: Hsla,
    pub underline: Option<UnderlineStyle>,
}

pub struct RichTextElement {
    pub id: usize,
    pub text: SharedString,
    pub runs: Vec<StyledRun>,
    pub placeholder: Option<(SharedString, Hsla)>,
    pub spec: TextSpec,
    pub selection: Option<Range<usize>>,
    pub caret: Option<usize>,
    pub caret_row_end: bool,
    pub caret_alpha: f32,
    pub block_caret: bool,
    pub marked: Option<Range<usize>>,
    pub hover_tint: Option<HoverTint>,
    pub code_ranges: Vec<Range<usize>>,
    pub link_ranges: Vec<Range<usize>>,
    pub alts: Vec<AltMark>,
    pub paragraph_alt: Option<ParagraphAltMark>,
    pub decor_scale: f32,
    pub reviews: Vec<ReviewMark>,
    pub paragraph_reviews: Vec<ParagraphReviewMark>,
    pub lab_marks: Vec<LabMark>,
    pub lab_trim_ranges: Vec<Range<usize>>,
    pub lab_reveal: crate::lab_scan::LabRevealState,
    pub heading_level: u8,
    pub hscroll_state: Option<Rc<Cell<Pixels>>>,
    pub shaped_cache: Option<ShapedBlockCache>,
    #[cfg(feature = "test-support")]
    pub shaped_counter: Option<Rc<Cell<usize>>>,
    pub cache: LayoutCache,
}

impl RichTextElement {
    pub fn plain(
        id: usize,
        text: impl Into<SharedString>,
        spec: TextSpec,
        cache: LayoutCache,
    ) -> Self {
        let text: SharedString = text.into();
        let font = Font {
            family: spec.font_family.clone(),
            weight: spec.weight,
            style: if spec.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..Default::default()
        };
        let runs = if text.is_empty() {
            Vec::new()
        } else {
            vec![StyledRun {
                len: text.len(),
                font,
                color: spec.color,
                underline: None,
            }]
        };
        Self {
            id,
            text,
            runs,
            placeholder: None,
            spec,
            selection: None,
            caret: None,
            caret_row_end: false,
            caret_alpha: 1.0,
            block_caret: false,
            marked: None,
            hover_tint: None,
            code_ranges: Vec::new(),
            link_ranges: Vec::new(),
            alts: Vec::new(),
            paragraph_alt: None,
            decor_scale: 1.0,
            reviews: Vec::new(),
            paragraph_reviews: Vec::new(),
            lab_marks: Vec::new(),
            lab_trim_ranges: Vec::new(),
            lab_reveal: crate::lab_scan::LabRevealState::Settled,
            heading_level: 0,
            hscroll_state: None,
            shaped_cache: None,
            #[cfg(feature = "test-support")]
            shaped_counter: None,
            cache,
        }
    }
}

fn build_hard_line_runs(
    runs: &[StyledRun],
    spec: &TextSpec,
    hard_start: usize,
    hard_end: usize,
) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    for sr in runs {
        let run_start = pos;
        let run_end = pos + sr.len;
        pos = run_end;
        if run_end <= hard_start || run_start >= hard_end {
            continue;
        }
        let lo = run_start.max(hard_start);
        let hi = run_end.min(hard_end);
        if lo < hi {
            out.push(TextRun {
                len: hi - lo,
                font: sr.font.clone(),
                color: sr.color,
                background_color: None,
                underline: sr.underline,
                strikethrough: None,
            });
        }
    }
    if out.is_empty() {
        out.push(TextRun {
            len: (hard_end - hard_start).max(1),
            font: Font {
                family: spec.font_family.clone(),
                weight: spec.weight,
                style: if spec.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..Default::default()
            },
            color: spec.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    out
}

fn shape_block(
    query: &ShapedLookup<'_>,
    #[cfg(feature = "test-support")] shaped_counter: Option<&Rc<Cell<usize>>>,
    window: &mut Window,
) -> ShapedBlock {
    #[cfg(feature = "test-support")]
    if let Some(counter) = shaped_counter {
        counter.set(counter.get() + 1);
    }
    let text = query.text;
    let runs = query.runs;
    let placeholder = query.placeholder;
    let spec = query.spec;
    let wrap_w = query.wrap_w;
    let lh = px(spec.line_height);
    let fs = px(spec.size);

    if text.is_empty() {
        let (content, color) = match placeholder {
            Some((ph, col)) if !ph.is_empty() => (ph.clone(), *col),
            _ => (SharedString::from(" "), spec.color),
        };
        let run = TextRun {
            len: content.len(),
            font: Font {
                family: spec.font_family.clone(),
                weight: spec.weight,
                style: if spec.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..Default::default()
            },
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut lines = Vec::new();
        let mut rows = Vec::new();
        match window
            .text_system()
            .shape_text(content, fs, &[run], wrap_w, None)
        {
            Ok(shaped) => {
                if let Some(line) = shaped.into_iter().next() {
                    rows.push(Row {
                        range: 0..0,
                        hard: 0,
                        y: px(0.0),
                        h: lh,
                        x0: px(0.0),
                        x1: px(0.0),
                    });
                    lines.push((0, line));
                }
            }
            Err(err) => eprintln!("thoughtbox: failed to shape placeholder text: {err}"),
        }
        return ShapedBlock {
            lines: Rc::from(lines),
            rows: Rc::from(rows),
            total_height: lh,
        };
    }

    let mut lines = Vec::new();
    let mut rows = Vec::new();
    let mut y = px(0.0);
    let mut offset = 0usize;

    for (hard_idx, raw) in text.split('\n').enumerate() {
        let start = offset;
        let end = start + raw.len();
        offset = end + 1;

        let (content, hard_runs) = if raw.is_empty() {
            (
                SharedString::from(" "),
                vec![TextRun {
                    len: 1,
                    font: Font {
                        family: spec.font_family.clone(),
                        weight: spec.weight,
                        style: if spec.italic {
                            FontStyle::Italic
                        } else {
                            FontStyle::Normal
                        },
                        ..Default::default()
                    },
                    color: spec.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
            )
        } else {
            (
                SharedString::from(raw.to_owned()),
                build_hard_line_runs(runs, spec, start, end),
            )
        };

        let shaped_res = if raw.is_empty() {
            window
                .text_system()
                .shape_text(content, fs, &hard_runs, wrap_w, None)
                .map(|v| {
                    v.into_iter()
                        .next()
                        .map(|l| vec![(0, l)])
                        .unwrap_or_default()
                })
        } else {
            shape_css_wrapped_segments(window, raw, fs, &hard_runs, wrap_w)
        };
        match shaped_res {
            Ok(segments) if !segments.is_empty() => {
                for (seg_rel, line) in segments {
                    let line_idx = lines.len();
                    let seg_abs = start + seg_rel;
                    let seg_len = if raw.is_empty() { 0 } else { line.text.len() };
                    let starts = row_starts(&line);
                    let total_w = line.unwrapped_layout.width;
                    for (ri, &(r_start, x0)) in starts.iter().enumerate() {
                        let r_end = starts.get(ri + 1).map_or(seg_len, |s| s.0);
                        let x1 = starts.get(ri + 1).map_or(total_w, |s| s.1);
                        rows.push(Row {
                            range: (seg_abs + r_start)..(seg_abs + r_end.max(r_start)),
                            hard: line_idx,
                            y,
                            h: lh,
                            x0,
                            x1,
                        });
                        y += lh;
                    }
                    lines.push((seg_abs, line));
                }
            }
            Ok(_) => {
                rows.push(Row {
                    range: start..end,
                    hard: lines.len(),
                    y,
                    h: lh,
                    x0: px(0.0),
                    x1: px(0.0),
                });
                y += lh;
            }
            Err(err) => {
                eprintln!("thoughtbox: failed to shape line {hard_idx}: {err}");
                rows.push(Row {
                    range: start..end,
                    hard: lines.len(),
                    y,
                    h: lh,
                    x0: px(0.0),
                    x1: px(0.0),
                });
                y += lh;
            }
        }
    }
    ShapedBlock {
        lines: Rc::from(lines),
        rows: Rc::from(rows),
        total_height: y.max(lh),
    }
}

fn resolve_shaped_block(
    shaped_cache: Option<&ShapedBlockCache>,
    text: &SharedString,
    query: &ShapedLookup<'_>,
    #[cfg(feature = "test-support")] shaped_counter: Option<&Rc<Cell<usize>>>,
    window: &mut Window,
) -> Rc<ShapedBlock> {
    if let Some(cache) = shaped_cache
        && let Some(hit) = cache.borrow_mut().get(query)
    {
        return hit;
    }
    let shaped = Rc::new(shape_block(
        query,
        #[cfg(feature = "test-support")]
        shaped_counter,
        window,
    ));
    if let Some(cache) = shaped_cache {
        cache
            .borrow_mut()
            .insert(query, text.clone(), Rc::clone(&shaped));
    }
    shaped
}

fn wrap_w_eq(a: Option<Pixels>, b: Option<Pixels>) -> bool {
    a.map(|w| f32::from(w).to_bits()) == b.map(|w| f32::from(w).to_bits())
}

pub struct MeasuredBlock {
    wrap_w: Option<Pixels>,
    shaped: Rc<ShapedBlock>,
}

pub struct RichTextPrepaint {
    sx: Pixels,
    link_hitboxes: Vec<Hitbox>,
}

impl Element for RichTextElement {
    type RequestLayoutState = Rc<RefCell<Option<MeasuredBlock>>>;
    type PrepaintState = RichTextPrepaint;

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
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        let wrap = self.spec.wrap;
        let line_height = self.spec.line_height;
        let spec = self.spec.clone();
        let text = self.text.clone();
        let runs = self.runs.clone();
        let placeholder = self.placeholder.clone();
        let shaped_cache = self.shaped_cache.clone();
        #[cfg(feature = "test-support")]
        let shaped_counter = self.shaped_counter.clone();
        let measured: Rc<RefCell<Option<MeasuredBlock>>> = Rc::new(RefCell::new(None));
        let measured_out = Rc::clone(&measured);

        let layout_id =
            window.request_measured_layout(style, move |known, available, window, _| {
                let width = known.width.or(match available.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let wrap_w = if wrap {
                    width.map(|w| w.max(px(24.0)))
                } else {
                    None
                };
                if let Some(prev) = measured.borrow().as_ref()
                    && wrap_w_eq(prev.wrap_w, wrap_w)
                {
                    return size(
                        width.unwrap_or(px(0.0)),
                        prev.shaped.total_height.max(px(line_height)),
                    );
                }
                let query = ShapedLookup {
                    text: text.as_ref(),
                    placeholder: placeholder.as_ref(),
                    runs: &runs,
                    spec: &spec,
                    wrap_w,
                    scale_factor: window.scale_factor(),
                };
                let shaped = resolve_shaped_block(
                    shaped_cache.as_ref(),
                    &text,
                    &query,
                    #[cfg(feature = "test-support")]
                    shaped_counter.as_ref(),
                    window,
                );
                let total_h = shaped.total_height;
                *measured.borrow_mut() = Some(MeasuredBlock { wrap_w, shaped });
                size(width.unwrap_or(px(0.0)), total_h.max(px(line_height)))
            });
        (layout_id, measured_out)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let wrap_w = if self.spec.wrap {
            Some(bounds.size.width.max(px(24.0)))
        } else {
            None
        };
        let mut shaped = match state.borrow_mut().take() {
            Some(m) if wrap_w_eq(m.wrap_w, wrap_w) => m.shaped,
            _ => {
                let query = ShapedLookup {
                    text: self.text.as_ref(),
                    placeholder: self.placeholder.as_ref(),
                    runs: &self.runs,
                    spec: &self.spec,
                    wrap_w,
                    scale_factor: window.scale_factor(),
                };
                resolve_shaped_block(
                    self.shaped_cache.as_ref(),
                    &self.text,
                    &query,
                    #[cfg(feature = "test-support")]
                    self.shaped_counter.as_ref(),
                    window,
                )
            }
        };
        if let Some(dimmed) = super::scan::apply_trim_reveal_to_runs(
            &self.runs,
            &self.lab_trim_ranges,
            &shaped.rows,
            f32::from(bounds.top()),
            self.lab_reveal,
        ) {
            self.runs = dimmed;
            let query = ShapedLookup {
                text: self.text.as_ref(),
                placeholder: self.placeholder.as_ref(),
                runs: &self.runs,
                spec: &self.spec,
                wrap_w,
                scale_factor: window.scale_factor(),
            };
            shaped = resolve_shaped_block(
                self.shaped_cache.as_ref(),
                &self.text,
                &query,
                #[cfg(feature = "test-support")]
                self.shaped_counter.as_ref(),
                window,
            );
        }
        let lh = px(self.spec.line_height);

        let mut layout = TextLayout {
            bounds,
            lines: Rc::clone(&shaped.lines),
            rows: Rc::clone(&shaped.rows),
            line_height: lh,
            font_size: self.spec.size,
            letter_spacing: self.spec.letter_spacing,
        };

        let sx = if !self.spec.wrap
            && let Some(hs) = &self.hscroll_state
        {
            let caret_x = self
                .caret
                .map_or(px(0.0), |c| layout.position_for(c).x - bounds.left());
            let next = hscroll(layout.text_width(), caret_x, bounds.size.width, hs.get());
            hs.set(next);
            layout.bounds.origin.x -= next;
            next
        } else {
            px(0.0)
        };

        let link_hitboxes = self
            .link_ranges
            .iter()
            .flat_map(|r| layout.rects_for(r.clone()))
            .map(|r| window.insert_hitbox(r, HitboxBehavior::Normal))
            .collect();
        self.cache.borrow_mut().insert(self.id, layout);
        RichTextPrepaint { sx, link_hitboxes }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cache = self.cache.borrow();
        let Some(layout) = cache.get(&self.id) else {
            return;
        };
        let (lh, sx) = (layout.line_height, prepaint.sx);
        let text_origin = point(bounds.left() - sx, bounds.top());
        for hitbox in &prepaint.link_hitboxes {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }

        let paint_inner = |window: &mut Window, cx: &mut App| {
            // 1. UNDERLAY: Hover/caret tint behind hovered or careted alternative span.
            if let Some(tint) = &self.hover_tint {
                paint_hover_tint(window, layout, bounds, tint);
            }

            // 1b. UNDERLAY: Inline code chips (`web/styles/editor.css:347-356`).
            for cr in &self.code_ranges {
                let rects = layout.rects_for(cr.clone());
                paint_code_pills(
                    window,
                    &rects,
                    lh,
                    self.spec.size,
                    self.spec.code_bg,
                    self.spec.code_edge,
                );
            }

            // 2. UNDERLAY: Review highlights (inline wash+underline & paragraph wash+margin bar).
            paint_reviews(
                window,
                layout,
                bounds,
                lh,
                self.spec.size,
                &self.reviews,
                &self.paragraph_reviews,
            );

            // 3. UNDERLAY: Lab suggestion wash (`lab.css:472-475`, active walk item only).
            for lm in &self.lab_marks {
                let Some(wash) = lm.wash else {
                    continue;
                };
                for r in layout.rects_for(lm.range.clone()) {
                    let t = self
                        .lab_reveal
                        .reveal_t_for_row(f32::from(r.origin.y), f32::from(r.bottom()));
                    if t <= 0.001 {
                        continue;
                    }
                    let pill = Bounds::new(
                        point(r.origin.x - px(1.0), r.origin.y + px(2.0)),
                        size(
                            r.size.width + px(2.0),
                            (r.size.height - px(4.0)).max(px(12.0)),
                        ),
                    );
                    window.paint_quad(fill(pill, wash.opacity(t)).corner_radii(px(3.0)));
                }
            }

            // 4. UNDERLAY: Inline selection pills for standalone `RichTextElement` text fields
            // (`EditorView` paints document-wide selection once in `selection::paint_editor_selection`).
            if let Some(sel) = &self.selection {
                if self.text.is_empty() {
                    let pill = Bounds::new(
                        point(bounds.left(), bounds.top() + px(3.0)),
                        size(px(8.0), (lh - px(6.0)).max(px(10.0))),
                    );
                    window.paint_quad(fill(pill, self.spec.selection_pill).corner_radii(px(3.0)));
                } else {
                    let glyph_h = (self.spec.size * metrics::CARET_HEIGHT_RATIO).min(f32::from(lh));
                    let raw: Vec<super::selection::RawLineRect> = layout
                        .rects_for(sel.clone())
                        .into_iter()
                        .map(|r| {
                            let raw_top = f32::from(r.origin.y) + (f32::from(lh) - glyph_h) * 0.5;
                            super::selection::RawLineRect {
                                left: f32::from(r.origin.x),
                                right: f32::from(r.origin.x + r.size.width),
                                top: raw_top,
                                bottom: raw_top + glyph_h,
                            }
                        })
                        .collect();
                    let merged = super::selection::merge_line_rects(&raw);
                    let pill_layout = super::selection::layout_inline_pills(&merged, false);
                    super::selection::paint_inline_pill_layout(
                        &pill_layout,
                        self.spec.selection_pill,
                        self.spec.selection_edge,
                        window,
                    );
                }
            }

            // 5. UNDERLAY: Vim block caret behind glyph (measured glyph advance width).
            if self.block_caret
                && self.caret_alpha > 0.01
                && let Some(c) = self.caret
            {
                let p = if self.text.is_empty() {
                    text_origin
                } else if self.caret_row_end {
                    layout.position_at_row_end(c)
                } else {
                    layout.position_for(c)
                };
                let caret_h =
                    px((self.spec.size * metrics::CARET_HEIGHT_RATIO).min(self.spec.line_height));
                let top = p.y + (lh - caret_h) * 0.5;
                let w = if !self.text.is_empty() && c < self.text.len() {
                    let next_c = editor::vim::next_grapheme_offset(&self.text, c, 1);
                    let ri = layout.row_for(c);
                    if let Some(row) = layout.rows.get(ri) {
                        let x0 = layout.x_in_row(row, c);
                        let x1 = layout.x_in_row(row, next_c.min(row.range.end));
                        let adv = f32::from(x1 - x0).abs();
                        if adv >= 2.0 {
                            px(adv.max(4.0))
                        } else {
                            px(self.spec.size * 0.6)
                        }
                    } else {
                        px(self.spec.size * 0.6)
                    }
                } else {
                    px(self.spec.size * 0.6)
                };
                window.paint_quad(
                    fill(
                        Bounds::new(point(p.x, top), size(w, caret_h)),
                        self.spec.block_caret_color.opacity(self.caret_alpha),
                    )
                    .corner_radii(px(1.5)),
                );
                // `web/styles/editor.css:457` — `#vim-caret { border-bottom: 1.5px solid var(--accent); }`.
                window.paint_quad(fill(
                    Bounds::new(point(p.x, top + caret_h - px(1.5)), size(w, px(1.5))),
                    self.spec.selection_rail.opacity(self.caret_alpha),
                ));
            }

            // 6. TEXT: Paint intact shaped lines (with CSS letter-spacing for headings).
            for (hi, (line_start, line)) in layout.lines.iter().enumerate() {
                let tops: Vec<Pixels> = layout
                    .rows
                    .iter()
                    .filter(|r| r.hard == hi)
                    .map(|r| r.y)
                    .collect();
                if self.spec.letter_spacing.abs() > 0.001
                    && !self.text.is_empty()
                    && line.wrap_boundaries().is_empty()
                    && !bidi::has_rtl(&line.text)
                    && !self.runs.iter().any(|r| r.underline.is_some())
                    && let Some(&row_y) = tops.first()
                {
                    let orig = point(text_origin.x, text_origin.y + row_y);
                    paint_tracked_line(
                        line,
                        *line_start,
                        &self.runs,
                        orig,
                        lh,
                        self.spec.letter_spacing,
                        self.spec.color,
                        window,
                    );
                    continue;
                }
                let align = if bidi::rtl_line(&line.text) {
                    TextAlign::Right
                } else {
                    TextAlign::Left
                };
                if let Err(err) =
                    line.paint_rows(text_origin, lh, &tops, align, Some(bounds), window, cx)
                {
                    eprintln!("thoughtbox: failed to paint line rows: {err}");
                }
            }

            // 7. OVERLAY: Lab underline marks (`web/styles/lab.css:457-462`).
            for lm in &self.lab_marks {
                let Some(ul_col) = lm.underline else {
                    continue;
                };
                for r in layout.rects_for(lm.range.clone()) {
                    let t = self
                        .lab_reveal
                        .reveal_t_for_row(f32::from(r.origin.y), f32::from(r.bottom()));
                    if t <= 0.001 {
                        continue;
                    }
                    let ul_y = r.origin.y + r.size.height * 0.84;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(r.origin.x, ul_y),
                            size(r.size.width, px(metrics::LAB_UNDERLINE_THICKNESS_PX)),
                        ),
                        ul_col.opacity(t),
                    ));
                }
            }

            // 8. OVERLAY: Thought Box alternative underlines, paragraph gutter bar & variant dots.
            if !self.alts.is_empty() {
                paint_inline_alts(window, layout, &self.alts, self.decor_scale);
            }
            if let Some(para) = &self.paragraph_alt {
                paint_paragraph_alt(window, layout, f32::from(text_origin.x), para);
            }

            // 9. OVERLAY: IME marked range underline.
            if let Some(mark) = &self.marked {
                for r in layout.rects_for(mark.clone()) {
                    let ul = Bounds::new(
                        point(r.origin.x, r.origin.y + r.size.height - px(2.0)),
                        size(r.size.width, px(1.5)),
                    );
                    window.paint_quad(fill(ul, self.spec.caret_color));
                }
            }

            // 10. OVERLAY: Line caret (non-Vim / Insert mode).
            if !self.block_caret
                && self.caret_alpha > 0.01
                && let Some(c) = self.caret
            {
                let p = if self.text.is_empty() {
                    text_origin
                } else if self.caret_row_end {
                    layout.position_at_row_end(c)
                } else {
                    layout.position_for(c)
                };
                let caret_h =
                    px((self.spec.size * metrics::CARET_HEIGHT_RATIO).min(self.spec.line_height));
                let top = p.y + (lh - caret_h) * 0.5;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(p.x, top),
                            size(px(crate::design::motion::CARET_WIDTH_PT), caret_h),
                        ),
                        self.spec.caret_color.opacity(self.caret_alpha),
                    )
                    .corner_radii(px(1.0)),
                );
            }
        };

        if !self.spec.wrap {
            window.with_content_mask(Some(ContentMask { bounds }), |w| paint_inner(w, cx));
        } else {
            paint_inner(window, cx);
        }
    }
}
