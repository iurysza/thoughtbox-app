//! CSS `white-space: pre-wrap` trailing-space hanging line wrapper (`web/styles/editor.css:275`).
//!
//! GPUI's `compute_wrap_boundaries` counts a word's trailing `' '` against `wrap_width`,
//! pushing a word that fits inside `wrap_width` onto the next line when its trailing space
//! crosses `wrap_width`. This module splits only at hanging-space breaks so wrapped rows
//! match CSS/WebKit column boundaries across monospace and proportional fonts while keeping
//! text runs intact within every visual row.

use gpui::{Pixels, Result, SharedString, TextRun, Window, WrappedLine, px};

use super::bidi;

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

fn slice_runs(runs: &[TextRun], lo: usize, hi: usize) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    for r in runs {
        let r_start = pos;
        let r_end = pos + r.len;
        pos = r_end;
        if r_end <= lo || r_start >= hi {
            continue;
        }
        let a = r_start.max(lo);
        let b = r_end.min(hi);
        if a < b {
            let mut copy = r.clone();
            copy.len = b - a;
            out.push(copy);
        }
    }
    out
}

/// Shapes one hard line into `(segment_byte_offset, WrappedLine)` segments with CSS
/// hanging-space semantics.
pub(super) fn shape_css_wrapped_segments(
    window: &mut Window,
    raw: &str,
    font_size: Pixels,
    runs: &[TextRun],
    wrap_w: Option<Pixels>,
) -> Result<Vec<(usize, WrappedLine)>> {
    let mut out = Vec::new();
    let mut seg_start = 0usize;
    for _ in 0..64 {
        let slice = &raw[seg_start..];
        let seg_runs = if seg_start == 0 {
            runs.to_vec()
        } else {
            slice_runs(runs, seg_start, raw.len())
        };
        let shaped = window.text_system().shape_text(
            SharedString::from(slice.to_owned()),
            font_size,
            &seg_runs,
            wrap_w,
            None,
        )?;
        let Some(line) = shaped.into_iter().next() else {
            break;
        };
        let Some(max_w) = wrap_w else {
            out.push((seg_start, line));
            break;
        };
        if line.wrap_boundaries().is_empty() || bidi::has_rtl(&line.text) {
            out.push((seg_start, line));
            break;
        }
        let starts = row_starts(&line);
        let mut hang: Option<(usize, usize)> = None;
        for wi in 1..starts.len() {
            let (prev_idx, prev_x0) = starts[wi - 1];
            let word_start = starts[wi].0;
            let Some(rel_sp) = slice[word_start..].find(' ') else {
                continue;
            };
            let word_end = word_start + rel_sp;
            let word_end_x = line.unwrapped_layout.x_for_index(word_end);
            if word_end_x - prev_x0 <= max_w {
                hang = Some((prev_idx, word_end + 1));
                break;
            }
        }
        let Some((hang_row_start, cut)) = hang else {
            out.push((seg_start, line));
            break;
        };
        if cut == 0 || cut >= slice.len() {
            out.push((seg_start, line));
            break;
        }
        // Emit any preceding rows before the hanging row cleanly at `max_w`.
        if hang_row_start > 0 {
            let head_runs = slice_runs(runs, seg_start, seg_start + hang_row_start);
            if let Some(head_line) = window
                .text_system()
                .shape_text(
                    SharedString::from(slice[..hang_row_start].to_owned()),
                    font_size,
                    &head_runs,
                    Some(max_w),
                    None,
                )?
                .into_iter()
                .next()
            {
                out.push((seg_start, head_line));
                seg_start += hang_row_start;
                continue;
            }
        }
        // Emit the single hanging-space row unwrapped (its non-space content fits inside `max_w`).
        let prefix_runs = slice_runs(runs, seg_start, seg_start + cut);
        if let Some(prefix_line) = window
            .text_system()
            .shape_text(
                SharedString::from(slice[..cut].to_owned()),
                font_size,
                &prefix_runs,
                None,
                None,
            )?
            .into_iter()
            .next()
        {
            out.push((seg_start, prefix_line));
            seg_start += cut;
        } else {
            out.push((seg_start, line));
            break;
        }
    }
    Ok(out)
}
