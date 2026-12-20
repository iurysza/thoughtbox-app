//! Live non-destructive Overflow landing caret & inline preview rendering for [`super::EditorView`].
//!
//! Keeps Overflow preview state (`OverflowLanding`), steady landing-caret alpha, display-only
//! text splicing (zero `Document` / `History` mutation), and the dot-free tapered lavender
//! underline (`paint_wobble_stroke`) cleanly isolated from `view.rs` and `render.rs`.

use std::ops::Range;
use std::time::Instant;

use editor::{Scope, VimMode};
use gpui::{Hsla, Window};

use super::alt_geom::inline_alt_metrics;
use super::autocomplete::font_at_offset;
use super::paint_marks::{WobbleStroke, paint_wobble_stroke};
use super::text::{RichTextElement, StyledRun, TextLayout};
use super::view::EditorView;
use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::prefs;

/// Calm, steady opacity for the main-editor landing caret while Overflow is open and focused.
pub const LANDING_CARET_ALPHA: f32 = 0.72;

/// Calm ghosted ink opacity for live inline Overflow preview text on the main page.
const OVERFLOW_PREVIEW_INK_ALPHA: f32 = 0.56;

/// Live landing indicator state pushed from `AppWindow` while the Overflow drawer is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OverflowLanding {
    /// Overflow is closed (or covered by an overlay / Alternatives).
    #[default]
    Inactive,
    /// Overflow is open: keep a steady landing caret visible on blur, with no inline preview text.
    CaretOnly,
    /// Overflow is open and focused with non-empty text to preview inline at the landing position.
    Preview(String),
}

impl OverflowLanding {
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Inactive)
    }

    pub fn preview_text(&self) -> Option<&str> {
        match self {
            Self::Preview(text) if !text.is_empty() => Some(text.as_str()),
            _ => None,
        }
    }
}

/// Display-space tapered lavender underline painted under spliced Overflow preview text
/// (matching the Alternatives phrase underline aesthetic WITHOUT variant dots underneath).
#[derive(Clone, Debug)]
pub struct OverflowPreviewMark {
    pub disp_range: Range<usize>,
    pub line_color: Hsla,
}

impl EditorView {
    pub(crate) fn overflow_landing(&self) -> &OverflowLanding {
        &self.opts.overflow_landing
    }

    /// Currently rendered inline Overflow preview text (test probe; never mutates `Document`).
    #[cfg(feature = "test-support")]
    pub fn overflow_preview_text(&self) -> Option<&str> {
        self.opts.overflow_landing.preview_text()
    }

    pub(super) fn compute_caret_alpha(&self, editor_focused: bool, now: Instant) -> f32 {
        if !self.opts.caret.is_shown() || self.opts.active_panel_vid.is_some() {
            return 0.0;
        }
        let vim_block_caret = matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        );
        if editor_focused {
            if self.opts.render_mode.is_smoke_snapshot() {
                return 1.0;
            }
            if self.doc.selection().is_empty() || vim_block_caret {
                if self.opts.prefs.blink_caret {
                    self.blink.alpha(now)
                } else {
                    1.0
                }
            } else {
                0.0
            }
        } else if self.opts.overflow_landing.is_active()
            && (self.doc.selection().is_empty() || vim_block_caret)
        {
            LANDING_CARET_ALPHA
        } else {
            0.0
        }
    }
}

/// Non-destructively splices `preview` into `el` at block-local byte offset `caret_local` with
/// calm ghosted ink and a dot-free tapered lavender underline (`Scope::Phrase` wobble metrics).
///
/// Records `el.ghost_span` so hit-testing, selections, and existing marks stay mapped to real
/// document offsets without ever mutating `Document` or `History`.
pub(super) fn attach_overflow_preview(
    el: &mut RichTextElement,
    caret_local: usize,
    preview: &str,
    palette: &ThemePalette,
) {
    if preview.is_empty() {
        return;
    }
    let caret = caret_local.min(el.text.len());
    if !el.text.is_char_boundary(caret) {
        return;
    }
    let active_font = font_at_offset(&el.runs, &el.spec, caret);
    let preview_color = hsla_hex_alpha(palette.text, OVERFLOW_PREVIEW_INK_ALPHA);
    let line_color = hsla_hex_alpha(palette.accent, prefs::strength::WORD_LINE);

    let mut spliced = String::with_capacity(el.text.len() + preview.len());
    spliced.push_str(&el.text[..caret]);
    spliced.push_str(preview);
    spliced.push_str(&el.text[caret..]);

    let preview_run = StyledRun {
        len: preview.len(),
        font: active_font,
        color: preview_color,
        underline: None,
        strikethrough: None,
    };
    let mut next_runs = Vec::with_capacity(el.runs.len() + 2);
    let mut pos = 0usize;
    let mut inserted = false;
    for run in &el.runs {
        let end = pos + run.len;
        if !inserted && caret >= pos && caret <= end {
            let before = caret - pos;
            let after = end - caret;
            if before > 0 {
                next_runs.push(StyledRun {
                    len: before,
                    ..run.clone()
                });
            }
            next_runs.push(preview_run.clone());
            if after > 0 {
                next_runs.push(StyledRun {
                    len: after,
                    ..run.clone()
                });
            }
            inserted = true;
        } else {
            next_runs.push(run.clone());
        }
        pos = end;
    }
    if !inserted {
        next_runs.push(preview_run);
    }

    el.text = spliced.into();
    el.runs = next_runs;
    el.ghost_span = Some((caret, preview.len()));
    el.overflow_preview_mark = Some(OverflowPreviewMark {
        disp_range: caret..(caret + preview.len()),
        line_color,
    });
}

/// Paints the dot-free tapered lavender underline beneath each visual row of the spliced
/// Overflow preview using the exact Alternatives phrase wobble stroke geometry.
pub(super) fn paint_overflow_preview_underline(
    w: &mut Window,
    layout: &TextLayout,
    mark: &OverflowPreviewMark,
    body_scale: f32,
) {
    let rects = layout.rects_for_display(mark.disp_range.clone(), false);
    if rects.is_empty() {
        return;
    }
    let Some(m) = inline_alt_metrics(Scope::Phrase, layout.font_size, body_scale) else {
        return;
    };
    for (ri, r) in rects.iter().enumerate() {
        let width = f32::from(r.size.width);
        if width <= 0.5 {
            continue;
        }
        let baseline = layout.baseline_for_y(r.origin.y);
        let seed = format!("overflow-preview:{ri}");
        let from = f32::from(r.origin.x);
        let to = from + width - 0.5;
        let lead = if ri == 0 { m.lead } else { m.trail };
        paint_wobble_stroke(
            w,
            &WobbleStroke {
                from,
                to,
                across: baseline + m.line_off,
                seed: &seed,
                amp: m.amp,
                stroke_w: m.stroke_w,
                lead,
                trail: m.trail,
                vertical: false,
                color: mark.line_color,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use super::*;
    use crate::chrome::palette_from_theme;
    use crate::editor_view::text::TextSpec;
    use crate::prefs::theme_by_id;

    fn sample_el(text: &str) -> RichTextElement {
        let palette = palette_from_theme(theme_by_id("thoughtbox"));
        let spec = TextSpec::from_palette(&palette, crate::chrome::MONO_FONT, 20.0, 32.0);
        RichTextElement::plain(
            0,
            text.to_string(),
            spec,
            Rc::new(RefCell::new(HashMap::new())),
        )
    }

    #[test]
    fn attach_overflow_preview_splices_blank_mid_and_end_without_corrupting_runs() {
        let palette = palette_from_theme(theme_by_id("thoughtbox"));

        // 1. Blank block (caret 0).
        let mut blank = sample_el("");
        attach_overflow_preview(&mut blank, 0, "Spare line.", &palette);
        assert_eq!(blank.text.as_ref(), "Spare line.");
        assert_eq!(blank.ghost_span, Some((0, 11)));
        assert_eq!(
            blank
                .overflow_preview_mark
                .as_ref()
                .map(|m| m.disp_range.clone()),
            Some(0..11)
        );
        assert_eq!(blank.runs.iter().map(|r| r.len).sum::<usize>(), 11);

        // 2. Mid-line splice preserves surrounding runs.
        let mut mid = sample_el("Hello world");
        attach_overflow_preview(&mut mid, 6, "bright ", &palette);
        assert_eq!(mid.text.as_ref(), "Hello bright world");
        assert_eq!(mid.ghost_span, Some((6, 7)));
        assert_eq!(
            mid.overflow_preview_mark
                .as_ref()
                .map(|m| m.disp_range.clone()),
            Some(6..13)
        );
        let run_lens: Vec<usize> = mid.runs.iter().map(|r| r.len).collect();
        assert_eq!(run_lens, vec![6, 7, 5]);
        assert!(mid.runs[1].color.a < mid.runs[0].color.a);

        // 3. End-of-line splice appends preview run cleanly.
        let mut eol = sample_el("Draft.");
        attach_overflow_preview(&mut eol, 6, " Extra.", &palette);
        assert_eq!(eol.text.as_ref(), "Draft. Extra.");
        assert_eq!(eol.ghost_span, Some((6, 7)));
        let eol_lens: Vec<usize> = eol.runs.iter().map(|r| r.len).collect();
        assert_eq!(eol_lens, vec![6, 7]);
    }
}
