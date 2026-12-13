//! Inline link run styling and pointer hit-testing helpers for [`EditorView`].

use std::ops::Range;

use editor::Span;
use gpui::{Font, FontStyle, FontWeight, Pixels, Point, UnderlineStyle, px};

use super::metrics;
use super::text::StyledRun;
use super::view::{EditorLabView, EditorView, LabPaintKind};
use crate::chrome::{self, ThemePalette, hsla_hex_alpha};

pub(super) struct BlockRunsInput<'a> {
    pub(super) text: &'a str,
    pub(super) block_start: usize,
    pub(super) level: u8,
    pub(super) is_quote: bool,
    pub(super) is_code: bool,
    pub(super) base_font: &'a Font,
    pub(super) palette: &'a ThemePalette,
    pub(super) spans: &'a [Span],
    pub(super) span_idx: usize,
    pub(super) lab_settled: bool,
    pub(super) lab: &'a EditorLabView,
    pub(super) active_panel_range: Option<&'a Range<usize>>,
    pub(super) block_has_panel_target: bool,
    pub(super) panel_t: f32,
}

/// Builds intact styled runs for one document block without splitting runs for selection,
/// hover, review, or Lab washes. Inline links keep normal prose text color and distinguish
/// themselves with an accent-colored underline only.
pub(super) fn build_block_runs(input: BlockRunsInput<'_>) -> Vec<StyledRun> {
    let text_hsla = input.palette.text_hsla();
    let heading_hsla = input.palette.heading_hsla();
    let quote_text_hsla = hsla_hex_alpha(input.palette.text, metrics::QUOTE_TEXT_ALPHA);
    let accent_hsla = input.palette.accent_hsla();
    let mut span_idx = input.span_idx;
    let mut runs: Vec<StyledRun> = Vec::new();

    for (i, ch) in input.text.char_indices() {
        let at = input.block_start + i;
        while input.spans.get(span_idx).is_some_and(|s| s.range.end <= at) {
            span_idx += 1;
        }
        let mut face = input.base_font.clone();
        let mut color = if input.level > 0 {
            face.weight = FontWeight::BOLD;
            heading_hsla
        } else if input.is_quote {
            quote_text_hsla
        } else {
            text_hsla
        };
        if input.is_code {
            face.family = chrome::MONO_FONT.into();
        }
        let mut underline: Option<UnderlineStyle> = None;
        if let Some(s) = input.spans.get(span_idx).filter(|s| s.range.contains(&at)) {
            if s.bold {
                face.weight = FontWeight::BOLD;
            }
            if s.italic {
                face.style = FontStyle::Italic;
            }
            if s.code {
                face.family = chrome::MONO_FONT.into();
            }
            if s.href.is_some() {
                // Inline links keep normal prose text color and distinguish themselves with an
                // accent-colored underline only.
                underline = Some(UnderlineStyle {
                    thickness: px(1.5),
                    color: Some(accent_hsla),
                    ..Default::default()
                });
            }
            if s.ghost {
                color = color.opacity(metrics::GHOST_OPACITY);
                if let Some(ul) = &mut underline
                    && let Some(c) = &mut ul.color
                {
                    *c = c.opacity(metrics::GHOST_OPACITY);
                }
            }
            if s.underline && underline.is_none() {
                underline = Some(UnderlineStyle {
                    thickness: px(metrics::LAB_UNDERLINE_THICKNESS_PX),
                    color: None,
                    ..Default::default()
                });
            }
        }
        // `web/styles/lab.css:442-446` — `#editor [data-trim] { opacity: 0.22; }`.
        // During an active reveal sweep, per-row dimming runs in `RichTextElement::prepaint`.
        if input.lab_settled
            && let EditorLabView::Marks { items, .. } = input.lab
            && items
                .iter()
                .any(|it| it.kind == LabPaintKind::Cut && it.range.contains(&at))
        {
            color = color.opacity(metrics::LAB_TRIM_OPACITY);
            if let Some(ul) = &mut underline
                && let Some(c) = &mut ul.color
            {
                *c = c.opacity(metrics::LAB_TRIM_OPACITY);
            }
        }
        if let Some(target_range) = input.active_panel_range {
            let dim = if target_range.contains(&at) {
                1.0
            } else if input.block_has_panel_target {
                1.0 - 0.34 * input.panel_t
            } else {
                1.0 - 0.64 * input.panel_t
            };
            if dim < 0.999 {
                color = color.opacity(dim);
                if let Some(ul) = &mut underline
                    && let Some(c) = &mut ul.color
                {
                    *c = c.opacity(dim);
                }
            }
        }
        let sr = StyledRun {
            len: ch.len_utf8(),
            font: face,
            color,
            underline,
        };
        if let Some(last) = runs.last_mut()
            && last.font == sr.font
            && last.color == sr.color
            && last.underline == sr.underline
        {
            last.len += sr.len;
        } else {
            runs.push(sr);
        }
    }
    runs
}

impl EditorView {
    /// Returns whether window-space point `p` lies inside a visible inline link's
    /// laid-out glyph rectangle (excluding the solid top/bottom scroll-fade chrome bands).
    pub fn is_point_on_link(&self, p: Point<Pixels>) -> bool {
        let vb = self.list.viewport_bounds();
        let fade = px(metrics::SCROLL_FADE_SOLID_PX);
        if vb.size.height > fade * 2.0 && (p.y < vb.top() + fade || p.y > vb.bottom() - fade) {
            return false;
        }
        let spans = match &self.cached_doc {
            Some(c) if c.rev == self.doc_rev => c.spans.as_slice(),
            _ => return false,
        };
        let map = self.cache.borrow();
        let Some((&bi, layout)) = map.iter().find(|(_, l)| l.bounds.contains(&p)) else {
            return false;
        };
        let Some(block) = self.block_spans.get(bi) else {
            return false;
        };
        let block_len = block.end.saturating_sub(block.start);
        for s in spans {
            if s.range.start >= block.end {
                break;
            }
            if s.href.is_none() || s.range.end <= block.start {
                continue;
            }
            let lo = s.range.start.saturating_sub(block.start).min(block_len);
            let hi = s.range.end.saturating_sub(block.start).min(block_len);
            if lo < hi && layout.rects_for(lo..hi).iter().any(|r| r.contains(&p)) {
                return true;
            }
        }
        false
    }

    /// Active text-area cursor style for the last pointer position (`PointingHand` over links,
    /// else `IBeam`).
    #[cfg(feature = "test-support")]
    pub fn cursor_style(&self) -> gpui::CursorStyle {
        if self.hover_link {
            gpui::CursorStyle::PointingHand
        } else {
            gpui::CursorStyle::IBeam
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BlockRunsInput, build_block_runs};
    use crate::chrome::{self, hsla_hex_alpha};
    use crate::editor_view::metrics;
    use crate::editor_view::view::EditorLabView;
    use crate::prefs::{THEMES, ThemeKind};
    use editor::Span;
    use gpui::{UnderlineStyle, font, px};
    use std::ops::Range;

    fn link_span(range: Range<usize>) -> Span {
        Span {
            range,
            bold: false,
            italic: false,
            underline: false,
            code: false,
            ghost: false,
            href: Some("https://example.com".to_string()),
            group: None,
        }
    }

    #[test]
    fn inline_link_keeps_prose_color_with_accent_underline_in_dark_and_light_themes() {
        let text = "Read Thought Box today.";
        let spans = vec![link_span(5..16)];
        let base_font = font(chrome::MONO_FONT);

        for kind in [ThemeKind::Dark, ThemeKind::Light] {
            let theme = THEMES
                .iter()
                .find(|t| t.kind == kind)
                .expect("bundled theme exists");
            let palette = chrome::palette_from_theme(theme);
            let runs = build_block_runs(BlockRunsInput {
                text,
                block_start: 0,
                level: 0,
                is_quote: false,
                is_code: false,
                base_font: &base_font,
                palette: &palette,
                spans: &spans,
                span_idx: 0,
                lab_settled: true,
                lab: &EditorLabView::Closed,
                active_panel_range: None,
                block_has_panel_target: false,
                panel_t: 0.0,
            });
            assert_eq!(runs.len(), 3, "prose + link + prose should form 3 runs");
            assert_eq!(runs[0].color, palette.text_hsla());
            assert_eq!(runs[0].underline, None);

            // Link run keeps exact prose text color (never accent!) and uses accent underline only.
            assert_eq!(
                runs[1].color,
                palette.text_hsla(),
                "inline link text must match normal prose color in {kind:?}"
            );
            assert_ne!(runs[1].color, palette.accent_hsla());
            assert_eq!(
                runs[1].underline,
                Some(UnderlineStyle {
                    thickness: px(1.5),
                    color: Some(palette.accent_hsla()),
                    ..Default::default()
                })
            );

            assert_eq!(runs[2].color, palette.text_hsla());
            assert_eq!(runs[2].underline, None);
        }
    }

    #[test]
    fn inline_link_in_heading_and_quote_preserves_block_text_color_with_accent_underline() {
        let text = "Visit Thought Box now";
        let spans = vec![link_span(6..17)];
        let base_font = font(chrome::MONO_FONT);
        let palette = chrome::WRITE_ON_DARK;

        let heading_runs = build_block_runs(BlockRunsInput {
            text,
            block_start: 0,
            level: 2,
            is_quote: false,
            is_code: false,
            base_font: &base_font,
            palette: &palette,
            spans: &spans,
            span_idx: 0,
            lab_settled: true,
            lab: &EditorLabView::Closed,
            active_panel_range: None,
            block_has_panel_target: false,
            panel_t: 0.0,
        });
        assert_eq!(heading_runs[1].color, palette.heading_hsla());
        assert_eq!(
            heading_runs[1].underline.and_then(|u| u.color),
            Some(palette.accent_hsla())
        );

        let quote_runs = build_block_runs(BlockRunsInput {
            text,
            block_start: 0,
            level: 0,
            is_quote: true,
            is_code: false,
            base_font: &base_font,
            palette: &palette,
            spans: &spans,
            span_idx: 0,
            lab_settled: true,
            lab: &EditorLabView::Closed,
            active_panel_range: None,
            block_has_panel_target: false,
            panel_t: 0.0,
        });
        assert_eq!(
            quote_runs[1].color,
            hsla_hex_alpha(palette.text, metrics::QUOTE_TEXT_ALPHA)
        );
        assert_eq!(
            quote_runs[1].underline.and_then(|u| u.color),
            Some(palette.accent_hsla())
        );
    }
}
