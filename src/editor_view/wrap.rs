//! CSS `white-space: pre-wrap` trailing-space hanging line wrapper (`web/styles/editor.css:275`).
//!
//! GPUI's `compute_wrap_boundaries` counts a word's trailing `' '` against `wrap_width`,
//! pushing a word that fits inside `wrap_width` onto the next line when its trailing space
//! crosses `wrap_width`. This module computes all hanging-space cuts in a single O(glyphs)
//! pass over the shaped line's glyph positions so wrapped rows match CSS/WebKit column
//! boundaries across monospace and proportional fonts without O(W^2) tail re-shaping.

use std::ops::Range;

use gpui::{LineLayout, Pixels, Result, SharedString, TextRun, Window, WrappedLine, px};

use super::bidi;
use super::text::{StyledRun, TextSpec};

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

pub(super) fn build_hard_line_runs(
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
                strikethrough: sr.strikethrough,
            });
        }
    }
    if out.is_empty() {
        out.push(TextRun {
            len: (hard_end - hard_start).max(1),
            font: spec.base_font(),
            color: spec.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    out
}

/// Returns `(byte_offset, x_position)` for the start of every wrapped visual row in `line`.
pub(super) fn row_starts(line: &WrappedLine) -> Vec<(usize, Pixels)> {
    let layout = &line.unwrapped_layout;
    let mut out = vec![(0, px(0.0))];
    for b in line.wrap_boundaries() {
        if let Some(run) = layout.runs.get(b.run_ix)
            && let Some(g) = run.glyphs.get(b.glyph_ix)
        {
            out.push((g.index, g.position.x));
        }
    }
    if out.len() > 1 && bidi::has_rtl(&line.text) {
        let mut wraps = line.wrap_boundaries().iter().peekable();
        let mut row = 0;
        for (run_ix, run) in layout.runs.iter().enumerate() {
            for (glyph_ix, g) in run.glyphs.iter().enumerate() {
                if wraps
                    .peek()
                    .is_some_and(|b| b.run_ix == run_ix && b.glyph_ix == glyph_ix)
                {
                    wraps.next();
                    row += 1;
                }
                if row > 0 && row < out.len() {
                    out[row].0 = out[row].0.min(g.index);
                }
            }
        }
    }
    out
}

/// Cuts style runs into consecutive byte ranges in one forward pass over the runs.
struct RunSlicer<'a> {
    runs: &'a [TextRun],
    /// Byte offset where `runs[0]` starts.
    start: usize,
}

impl<'a> RunSlicer<'a> {
    fn new(runs: &'a [TextRun]) -> Self {
        Self { runs, start: 0 }
    }

    /// The runs covering `lo..hi`. `lo` must not go backwards between calls.
    fn slice(&mut self, lo: usize, hi: usize) -> Vec<TextRun> {
        while let Some((first, rest)) = self.runs.split_first()
            && self.start + first.len <= lo
        {
            self.start += first.len;
            self.runs = rest;
        }
        let mut out = Vec::new();
        let mut pos = self.start;
        for r in self.runs {
            if pos >= hi {
                break;
            }
            let a = pos.max(lo);
            pos += r.len;
            let b = pos.min(hi);
            if a < b {
                let mut copy = r.clone();
                copy.len = b - a;
                out.push(copy);
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlannedSegment {
    range: Range<usize>,
    hanging: bool,
}

fn is_break_opportunity(raw: &str, index: usize) -> bool {
    let Some(prev) = raw.get(..index).and_then(|s| s.chars().next_back()) else {
        return false;
    };
    let Some(cur) = raw.get(index..).and_then(|s| s.chars().next()) else {
        return false;
    };
    if matches!(prev, ' ' | '\t') {
        return true;
    }
    if matches!(prev, '-' | '\u{2014}' | '/') && !matches!(cur, ' ' | '\t') {
        return true;
    }
    let is_cjk =
        |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F);
    is_cjk(prev) || is_cjk(cur)
}

/// Computes disjoint `(byte_range, hanging)` segments in one O(glyphs) pass over `layout`.
///
/// Adjacent non-hanging rows are coalesced into a single wrapped chunk so GPUI shapes them
/// together, while each hanging-space row is emitted unwrapped (`hanging == true`) because
/// its non-space content fits inside `max_w`.
fn plan_css_wrap_segments(layout: &LineLayout, raw: &str, max_w: Pixels) -> Vec<PlannedSegment> {
    let total_glyphs: usize = layout.runs.iter().map(|r| r.glyphs.len()).sum();
    let mut glyphs: Vec<(usize, Pixels)> = Vec::with_capacity(total_glyphs);
    for run in &layout.runs {
        for g in &run.glyphs {
            if glyphs
                .last()
                .is_some_and(|&(prev_ix, _)| prev_ix == g.index)
            {
                continue;
            }
            glyphs.push((g.index, g.position.x));
        }
    }
    if glyphs.is_empty() {
        return Vec::new();
    }

    let mut rows: Vec<PlannedSegment> = Vec::new();
    let mut row_start = 0usize;
    let mut row_start_x = px(0.0);
    let mut last_break: Option<(usize, Pixels)> = None;
    let bytes = raw.as_bytes();

    for gi in 0..glyphs.len() {
        let (index, x) = glyphs[gi];
        let next_x = glyphs.get(gi + 1).map_or(layout.width, |g| g.1);
        let byte = bytes.get(index).copied().unwrap_or(0);

        if byte == b' ' {
            if next_x - row_start_x > max_w && x - row_start_x <= max_w {
                let cut = (index + 1).min(raw.len());
                if cut > row_start {
                    rows.push(PlannedSegment {
                        range: row_start..cut,
                        hanging: true,
                    });
                    row_start = cut;
                    row_start_x = next_x;
                    last_break = None;
                }
            }
            continue;
        }

        if index > row_start && is_break_opportunity(raw, index) {
            last_break = Some((index, x));
        }

        if next_x - row_start_x > max_w && index > row_start {
            let (brk_byte, brk_x) = match last_break.take() {
                Some((b, bx)) if b > row_start => (b, bx),
                _ => (index, x),
            };
            rows.push(PlannedSegment {
                range: row_start..brk_byte,
                hanging: false,
            });
            row_start = brk_byte;
            row_start_x = brk_x;

            // If an unbreakable token itself exceeds `max_w`, hard-break before the overflowing glyph.
            if index > row_start && next_x - row_start_x > max_w {
                rows.push(PlannedSegment {
                    range: row_start..index,
                    hanging: false,
                });
                row_start = index;
                row_start_x = x;
            }
        }
    }

    if row_start < raw.len() {
        rows.push(PlannedSegment {
            range: row_start..raw.len(),
            hanging: false,
        });
    }

    // Coalesce adjacent non-hanging rows into contiguous chunks shaped at `Some(max_w)`.
    let mut coalesced: Vec<PlannedSegment> = Vec::with_capacity(rows.len());
    for seg in rows {
        if !seg.hanging
            && let Some(prev) = coalesced.last_mut()
            && !prev.hanging
            && prev.range.end == seg.range.start
        {
            prev.range.end = seg.range.end;
            continue;
        }
        coalesced.push(seg);
    }
    coalesced
}

fn has_hanging_space(line: &WrappedLine, raw: &str, max_w: Pixels) -> bool {
    let starts = row_starts(line);
    (1..starts.len()).any(|wi| {
        let prev_x0 = starts[wi - 1].1;
        let word_start = starts[wi].0;
        raw.get(word_start..)
            .and_then(|tail| tail.find(' '))
            .is_some_and(|rel_sp| {
                line.unwrapped_layout.x_for_index(word_start + rel_sp) - prev_x0 <= max_w
            })
    })
}

/// Shapes one hard line into `(segment_byte_offset, WrappedLine)` segments with CSS
/// hanging-space semantics in O(glyphs) time.
pub(super) fn shape_css_wrapped_segments(
    window: &mut Window,
    raw: &str,
    font_size: Pixels,
    runs: &[TextRun],
    wrap_w: Option<Pixels>,
) -> Result<Vec<(usize, WrappedLine)>> {
    let shaped = window.text_system().shape_text(
        SharedString::from(raw.to_owned()),
        font_size,
        runs,
        wrap_w,
        None,
    )?;
    let Some(line) = shaped.into_iter().next() else {
        return Ok(Vec::new());
    };
    let Some(max_w) = wrap_w else {
        return Ok(vec![(0, line)]);
    };
    if line.wrap_boundaries().is_empty()
        || bidi::has_rtl(&line.text)
        || !has_hanging_space(&line, raw, max_w)
    {
        return Ok(vec![(0, line)]);
    }

    let plan = plan_css_wrap_segments(&line.unwrapped_layout, raw, max_w);
    if plan.is_empty() || (plan.len() == 1 && !plan[0].hanging) {
        return Ok(vec![(0, line)]);
    }

    let mut out = Vec::with_capacity(plan.len());
    let mut slicer = RunSlicer::new(runs);
    for seg in plan {
        let seg_runs = slicer.slice(seg.range.start, seg.range.end);
        let seg_wrap = (!seg.hanging).then_some(max_w);
        let Some(slice) = raw.get(seg.range.clone()) else {
            continue;
        };
        if let Some(seg_line) = window
            .text_system()
            .shape_text(
                SharedString::from(slice.to_owned()),
                font_size,
                &seg_runs,
                seg_wrap,
                None,
            )?
            .into_iter()
            .next()
        {
            out.push((seg.range.start, seg_line));
        }
    }
    if out.is_empty() {
        out.push((0, line));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{PlannedSegment, RunSlicer, plan_css_wrap_segments};
    use gpui::{
        FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, TextRun, black, font, point, px,
    };

    /// Builds a synthetic monospace `LineLayout` with `char_w` advance per Unicode scalar.
    fn mono_layout(text: &str, char_w: f32) -> LineLayout {
        let mut x = 0.0_f32;
        let glyphs: Vec<ShapedGlyph> = text
            .char_indices()
            .map(|(index, _)| {
                let g = ShapedGlyph {
                    id: GlyphId(0),
                    position: point(px(x), px(0.0)),
                    index,
                    is_emoji: false,
                };
                x += char_w;
                g
            })
            .collect();
        LineLayout {
            font_size: px(16.0),
            width: px(x),
            ascent: px(12.0),
            descent: px(4.0),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            len: text.len(),
        }
    }

    /// Reference: scans every run for every range.
    fn slice_by_full_scan(runs: &[TextRun], lo: usize, hi: usize) -> Vec<TextRun> {
        let mut pos = 0;
        let mut out = Vec::new();
        for r in runs {
            let (a, b) = (pos.max(lo), (pos + r.len).min(hi));
            pos += r.len;
            if a < b {
                out.push(TextRun {
                    len: b - a,
                    ..r.clone()
                });
            }
        }
        out
    }

    #[test]
    fn slicing_runs_forward_matches_a_full_scan() {
        let mut rng = editor::model::Rng::new(7);
        let mut pick = |n: usize| (rng.next_f64() * n as f64) as usize;
        for _ in 0..500 {
            let runs: Vec<TextRun> = (0..pick(12))
                .map(|i| TextRun {
                    len: pick(9),
                    font: font(format!("Font {i}")),
                    color: black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                })
                .collect();
            let mut slicer = RunSlicer::new(&runs);
            let mut lo = 0;
            for _ in 0..8 {
                lo += pick(3);
                let hi = lo + pick(20);
                assert_eq!(slicer.slice(lo, hi), slice_by_full_scan(&runs, lo, hi));
                lo = hi;
            }
        }
    }

    #[test]
    fn single_pass_hangs_trailing_space_and_coalesces_non_hanging_tail() {
        // 10px per char, max_w = 100px (10 chars fit per row).
        // "alpha beta " -> "alpha beta" is 100px (fits), space at byte 10 crosses to 110px (hangs!).
        // Remaining "gamma delta epsilon" wraps cleanly without hanging spaces.
        let text = "alpha beta gamma delta epsilon";
        let layout = mono_layout(text, 10.0);
        let plan = plan_css_wrap_segments(&layout, text, px(100.0));
        assert_eq!(
            plan,
            vec![
                PlannedSegment {
                    range: 0..11,
                    hanging: true,
                },
                PlannedSegment {
                    range: 11..text.len(),
                    hanging: false,
                },
            ]
        );
    }

    #[test]
    fn single_pass_handles_multiple_hanging_rows_in_one_paragraph() {
        // Every 10-char pair ends on a hanging space:
        // "aaaa bbbbb " (0..11) -> hanging
        // "cccc ddddd " (11..22) -> hanging
        // "eeee fffff " (22..33) -> hanging
        // "gggg" (33..37) -> non-hanging
        let text = "aaaa bbbbb cccc ddddd eeee fffff gggg";
        let layout = mono_layout(text, 10.0);
        let plan = plan_css_wrap_segments(&layout, text, px(100.0));
        assert_eq!(
            plan,
            vec![
                PlannedSegment {
                    range: 0..11,
                    hanging: true,
                },
                PlannedSegment {
                    range: 11..22,
                    hanging: true,
                },
                PlannedSegment {
                    range: 22..33,
                    hanging: true,
                },
                PlannedSegment {
                    range: 33..37,
                    hanging: false,
                },
            ]
        );
        // Segments partition the line contiguously (total bytes == text.len(), O(N) total).
        let covered: usize = plan.iter().map(|s| s.range.len()).sum();
        assert_eq!(covered, text.len());
    }

    #[test]
    fn single_pass_preserves_multibyte_utf8_and_long_unbreakable_words() {
        // Multi-byte UTF-8 ("café naïve ") is 10 chars + hanging space (13 UTF-8 bytes).
        // "supercalifragilistic" is 20 chars: hard-breaks into "supercalif" (10 chars) +
        // "ragilistic " (10 chars + hanging space!), followed by "end".
        let text = "café naïve supercalifragilistic end";
        let layout = mono_layout(text, 10.0);
        let plan = plan_css_wrap_segments(&layout, text, px(100.0));
        let slices: Vec<(&str, bool)> = plan
            .iter()
            .map(|s| (&text[s.range.clone()], s.hanging))
            .collect();
        assert_eq!(
            slices,
            vec![
                ("café naïve ", true),
                ("supercalif", false),
                ("ragilistic ", true),
                ("end", false),
            ]
        );
    }

    #[test]
    fn single_pass_no_hanging_space_returns_single_non_hanging_chunk() {
        let text = "short words wrap before hitting exact edge";
        let layout = mono_layout(text, 10.0);
        let plan = plan_css_wrap_segments(&layout, text, px(150.0));
        assert_eq!(
            plan,
            vec![PlannedSegment {
                range: 0..text.len(),
                hanging: false,
            }]
        );
    }
}
