//! Inline link run styling and pointer hit-testing helpers for [`EditorView`].

use std::ops::Range;

use editor::Span;
use gpui::{
    Bounds, Context, Font, FontStyle, FontWeight, Hsla, Pixels, Point, StrikethroughStyle,
    UnderlineStyle, px,
};

use super::metrics;
use super::text::StyledRun;
use super::view::{EditorLabView, EditorView, EditorViewEvent, LabPaintKind};
use crate::chrome::{self, ThemePalette, hsla_hex_alpha};

/// Default maximum character count for formatted inline-link hover labels (`web/src/doc/links.ts`).
pub const DISPLAY_HREF_MAX_LEN: usize = 48;

/// Window-space geometry and validated target URL of the inline link under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct HoveredLink {
    pub href: String,
    pub bounds: Bounds<Pixels>,
}

/// Compact, readable label for hover previews matching `web/src/doc/links.ts:displayHref`.
/// Strips leading `https://`, `http://`, and `mailto:` (case-insensitive), removes a single
/// trailing `/`, and truncates with `…` at `max_len` Unicode scalar values.
pub fn display_href(href: &str, max_len: usize) -> String {
    let mut clean = href;
    if clean.len() >= 8 && clean[..8].eq_ignore_ascii_case("https://") {
        clean = &clean[8..];
    } else if clean.len() >= 7 && clean[..7].eq_ignore_ascii_case("http://") {
        clean = &clean[7..];
    }
    if clean.len() >= 7 && clean[..7].eq_ignore_ascii_case("mailto:") {
        clean = &clean[7..];
    }
    if let Some(stripped) = clean.strip_suffix('/') {
        clean = stripped;
    }
    if max_len == 0 {
        return String::new();
    }
    let count = clean.chars().count();
    if count <= max_len {
        return clean.to_string();
    }
    let mut out: String = clean.chars().take(max_len - 1).collect();
    out.push('\u{2026}');
    out
}

/// Full tooltip copy matching `web/src/features/links.ts:329`: `"{displayHref} · ⌘Click"`.
pub fn format_link_tooltip(href: &str) -> String {
    format!(
        concat!("{} \u{00b7} ", crate::platform::primary_key!("Click")),
        display_href(href, DISPLAY_HREF_MAX_LEN)
    )
}

/// Pure hit-tester for inline links within one laid-out block: returns the validated safe `href`
/// and exact glyph rectangle containing `p`, or `None` if no safe link contains `p`.
pub(super) fn resolve_link_hit<F>(
    spans: &[Span],
    block_start: usize,
    block_end: usize,
    p: Point<Pixels>,
    mut rects_for: F,
) -> Option<HoveredLink>
where
    F: FnMut(Range<usize>) -> Vec<Bounds<Pixels>>,
{
    let block_len = block_end.saturating_sub(block_start);
    let start_ix = spans.partition_point(|s| s.range.end <= block_start);
    for s in &spans[start_ix..] {
        if s.range.start >= block_end {
            break;
        }
        let Some(raw_href) = s.href.as_deref() else {
            continue;
        };
        let lo = s.range.start.saturating_sub(block_start).min(block_len);
        let hi = s.range.end.saturating_sub(block_start).min(block_len);
        if lo < hi
            && let Some(bounds) = rects_for(lo..hi).into_iter().find(|r| r.contains(&p))
            && let Some(href) = editor::links::safe_href(raw_href)
        {
            return Some(HoveredLink { href, bounds });
        }
    }
    None
}

pub(super) struct BlockRunsInput<'a> {
    pub(super) text: &'a str,
    pub(super) block_start: usize,
    pub(super) level: u8,
    pub(super) is_quote: bool,
    pub(super) is_code: bool,
    pub(super) is_task_checked: bool,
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
///
/// Runs in O(spans + lab_cuts) via an interval sweep over style boundaries (O(1) fast path
/// for plain blocks with zero per-character `Font::clone()`).
pub(super) fn build_block_runs(input: BlockRunsInput<'_>) -> Vec<StyledRun> {
    let text_len = input.text.len();
    if text_len == 0 {
        return Vec::new();
    }
    let block_start = input.block_start;
    let block_end = block_start + text_len;

    let mut base_face = input.base_font.clone();
    let base_color = if input.level > 0 {
        base_face.weight = FontWeight::BOLD;
        input.palette.heading_hsla()
    } else if input.is_task_checked {
        hsla_hex_alpha(input.palette.text, metrics::TASK_CHECKED_TEXT_ALPHA)
    } else if input.is_quote {
        hsla_hex_alpha(input.palette.text, metrics::QUOTE_TEXT_ALPHA)
    } else {
        input.palette.text_hsla()
    };
    let base_strikethrough = input.is_task_checked.then_some(StrikethroughStyle {
        thickness: px(1.0),
        color: Some(base_color),
    });
    if input.is_code {
        base_face.family = chrome::MONO_FONT.into();
    }

    let mut span_lo = input.span_idx;
    while input
        .spans
        .get(span_lo)
        .is_some_and(|s| s.range.end <= block_start)
    {
        span_lo += 1;
    }
    let mut span_hi = span_lo;
    while input
        .spans
        .get(span_hi)
        .is_some_and(|s| s.range.start < block_end)
    {
        span_hi += 1;
    }
    let block_spans = &input.spans[span_lo..span_hi];

    // `web/styles/lab.css:442-446` — `#editor [data-trim] { opacity: 0.22; }`.
    // During an active reveal sweep, per-row dimming runs in `RichTextElement::prepaint`.
    let mut cut_ranges: Vec<Range<usize>> = Vec::new();
    if input.lab_settled
        && let EditorLabView::Marks { items, .. } = input.lab
    {
        for it in items {
            if it.kind == LabPaintKind::Cut
                && it.range.start < block_end
                && it.range.end > block_start
            {
                cut_ranges.push(it.range.clone());
            }
        }
    }

    let (panel_partial, panel_uniform_dim) = match input.active_panel_range {
        None => (None, 1.0_f32),
        Some(target) => {
            if !input.block_has_panel_target {
                (None, 1.0 - 0.64 * input.panel_t)
            } else if target.start <= block_start && target.end >= block_end {
                (None, 1.0)
            } else {
                (Some(target), 1.0)
            }
        }
    };

    // O(1) fast path: plain block with no inline spans, settled Lab cuts, or partial panel dim.
    if block_spans.is_empty() && cut_ranges.is_empty() && panel_partial.is_none() {
        let color = if panel_uniform_dim < 0.999 {
            base_color.opacity(panel_uniform_dim)
        } else {
            base_color
        };
        let strikethrough = base_strikethrough.map(|mut st| {
            if panel_uniform_dim < 0.999
                && let Some(c) = &mut st.color
            {
                *c = c.opacity(panel_uniform_dim);
            }
            st
        });
        return vec![StyledRun {
            len: text_len,
            font: base_face,
            color,
            underline: None,
            strikethrough,
        }];
    }

    let accent_hsla = input.palette.accent_hsla();
    let mut cuts = Vec::with_capacity(2 + block_spans.len() * 2 + cut_ranges.len() * 2 + 2);
    cuts.push(0);
    cuts.push(text_len);
    for s in block_spans {
        cuts.push(s.range.start.saturating_sub(block_start).min(text_len));
        cuts.push(s.range.end.saturating_sub(block_start).min(text_len));
    }
    for r in &cut_ranges {
        cuts.push(r.start.saturating_sub(block_start).min(text_len));
        cuts.push(r.end.saturating_sub(block_start).min(text_len));
    }
    if let Some(target) = panel_partial {
        cuts.push(target.start.saturating_sub(block_start).min(text_len));
        cuts.push(target.end.saturating_sub(block_start).min(text_len));
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut runs: Vec<StyledRun> = Vec::with_capacity(cuts.len());
    let mut si = 0usize;
    for pair in cuts.windows(2) {
        let lo = pair[0];
        let hi = pair[1];
        if lo >= hi {
            continue;
        }
        let at = block_start + lo;
        while block_spans.get(si).is_some_and(|s| s.range.end <= at) {
            si += 1;
        }
        let mut face = base_face.clone();
        let mut color = base_color;
        let mut underline: Option<UnderlineStyle> = None;
        let mut strikethrough: Option<StrikethroughStyle> = base_strikethrough;

        if let Some(s) = block_spans.get(si).filter(|s| s.range.contains(&at)) {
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
                if let Some(st) = &mut strikethrough
                    && let Some(c) = &mut st.color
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

        if !cut_ranges.is_empty() && cut_ranges.iter().any(|r| r.contains(&at)) {
            color = color.opacity(metrics::LAB_TRIM_OPACITY);
            if let Some(ul) = &mut underline
                && let Some(c) = &mut ul.color
            {
                *c = c.opacity(metrics::LAB_TRIM_OPACITY);
            }
            if let Some(st) = &mut strikethrough
                && let Some(c) = &mut st.color
            {
                *c = c.opacity(metrics::LAB_TRIM_OPACITY);
            }
        }

        let dim = if let Some(target_range) = panel_partial {
            if target_range.contains(&at) {
                1.0
            } else {
                1.0 - 0.34 * input.panel_t
            }
        } else {
            panel_uniform_dim
        };
        if dim < 0.999 {
            color = color.opacity(dim);
            if let Some(ul) = &mut underline
                && let Some(c) = &mut ul.color
            {
                *c = c.opacity(dim);
            }
            if let Some(st) = &mut strikethrough
                && let Some(c) = &mut st.color
            {
                *c = c.opacity(dim);
            }
        }

        let len = hi - lo;
        if let Some(last) = runs.last_mut()
            && last.font == face
            && last.color == color
            && last.underline == underline
            && last.strikethrough == strikethrough
        {
            last.len += len;
        } else {
            runs.push(StyledRun {
                len,
                font: face,
                color,
                underline,
                strikethrough,
            });
        }
    }
    runs
}

/// Advancing O(1) cursor resolving each glyph's [`Hsla`] from block-local [`StyledRun`]s.
pub(super) struct RunColorCursor<'a> {
    runs: &'a [StyledRun],
    idx: usize,
    run_start: usize,
    run_end: usize,
    color: Hsla,
    default: Hsla,
}

impl<'a> RunColorCursor<'a> {
    pub(super) fn new(runs: &'a [StyledRun], default: Hsla) -> Self {
        Self {
            runs,
            idx: 0,
            run_start: 0,
            run_end: 0,
            color: default,
            default,
        }
    }

    pub(super) fn color_at(&mut self, byte_offset: usize) -> Hsla {
        if byte_offset < self.run_start {
            (self.idx, self.run_start, self.run_end, self.color) = (0, 0, 0, self.default);
        }
        while byte_offset >= self.run_end {
            let Some(run) = self.runs.get(self.idx) else {
                self.color = self.default;
                return self.color;
            };
            self.run_start = self.run_end;
            self.run_end += run.len;
            self.color = run.color;
            self.idx += 1;
        }
        self.color
    }
}

impl EditorView {
    /// Returns the validated safe URL and exact window-space glyph bounds of the visible inline
    /// link containing `p` (excluding the solid top/bottom scroll-fade chrome bands).
    pub fn hit_link_at(&self, p: Point<Pixels>) -> Option<HoveredLink> {
        let vb = self.list.viewport_bounds();
        let fade = px(metrics::SCROLL_FADE_SOLID_PX);
        if vb.size.height > fade * 2.0 && (p.y < vb.top() + fade || p.y > vb.bottom() - fade) {
            return None;
        }
        let spans = match &self.cached_doc {
            Some(c) if c.rev == self.doc_rev => c.spans.as_slice(),
            _ => return None,
        };
        let map = self.cache.borrow();
        let (&bi, layout) = map.iter().find(|(_, l)| l.bounds().contains(&p))?;
        let block = self.block_spans.get(bi)?;
        resolve_link_hit(spans, block.start, block.end, p, |r| layout.rects_for(r))
    }

    /// Currently hovered inline link (safe href + glyph rect), if any.
    pub fn hovered_link(&self) -> Option<&HoveredLink> {
        self.hovered_link.as_ref()
    }

    /// True if the list scrolled since the layout cache was last painted.
    pub fn is_scroll_stale(&self) -> bool {
        (self.scroll_y() - self.painted_scroll_y).abs() > 0.5
    }

    /// Clears the active hovered link silently (used while syncing options in render).
    pub fn clear_hovered_link_silent(&mut self) {
        self.hovered_link = None;
    }

    /// Clears the active hovered link and notifies parent listeners when state changes.
    pub fn clear_hovered_link(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hovered_link.take().is_some() {
            cx.emit(EditorViewEvent::HoveredLinkChanged);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Seeds hover state on the first visible safe inline link in the painted layout
    /// (used for deterministic `--smoke --panel link-hover` captures).
    pub fn hover_first_link(&mut self) -> bool {
        let spans = match &self.cached_doc {
            Some(c) if c.rev == self.doc_rev => c.spans.clone(),
            _ => return false,
        };
        let map = self.cache.borrow();
        let mut keys: Vec<usize> = map.keys().copied().collect();
        keys.sort_unstable();
        for bi in keys {
            let Some(layout) = map.get(&bi) else {
                continue;
            };
            let Some(block) = self.block_spans.get(bi) else {
                continue;
            };
            let block_len = block.end.saturating_sub(block.start);
            for s in spans.iter() {
                if s.range.start >= block.end {
                    break;
                }
                let Some(raw_href) = s.href.as_deref() else {
                    continue;
                };
                if s.range.end <= block.start {
                    continue;
                }
                let lo = s.range.start.saturating_sub(block.start).min(block_len);
                let hi = s.range.end.saturating_sub(block.start).min(block_len);
                if lo < hi
                    && let Some(bounds) = layout.rects_for(lo..hi).into_iter().next()
                    && let Some(href) = editor::links::safe_href(raw_href)
                {
                    self.hovered_link = Some(HoveredLink { href, bounds });
                    return true;
                }
            }
        }
        false
    }

    /// Active text-area cursor style for the last pointer position (`PointingHand` over links
    /// or paragraph review bars, else `IBeam`).
    #[cfg(feature = "test-support")]
    pub fn cursor_style(&self) -> gpui::CursorStyle {
        if self.hovered_link.is_some() || self.hovered_review_bar.is_some() {
            gpui::CursorStyle::PointingHand
        } else {
            gpui::CursorStyle::IBeam
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BlockRunsInput, DISPLAY_HREF_MAX_LEN, HoveredLink, RunColorCursor, build_block_runs,
        display_href, format_link_tooltip, resolve_link_hit,
    };
    use crate::chrome::{self, hsla_hex_alpha};
    use crate::editor_view::metrics;
    use crate::editor_view::view::EditorLabView;
    use crate::prefs::{THEMES, ThemeKind};
    use editor::Span;
    use gpui::{Bounds, UnderlineStyle, font, point, px, size};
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
        let text = "Read Thoughtbox today.";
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
                is_task_checked: false,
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
        let text = "Visit Thoughtbox now";
        let spans = vec![link_span(6..17)];
        let base_font = font(chrome::MONO_FONT);
        let palette = chrome::THOUGHTBOX_DARK;

        let heading_runs = build_block_runs(BlockRunsInput {
            text,
            block_start: 0,
            level: 2,
            is_quote: false,
            is_code: false,
            is_task_checked: false,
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
            is_task_checked: false,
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

    #[test]
    fn display_href_strips_scheme_trailing_slash_and_truncates_with_ellipsis() {
        assert_eq!(display_href("https://example.com/", 48), "example.com");
        assert_eq!(
            display_href("HTTP://Example.com/docs/intro/", 48),
            "Example.com/docs/intro"
        );
        assert_eq!(
            display_href("mailto:hi@thoughtbox.app", 48),
            "hi@thoughtbox.app"
        );
        assert_eq!(
            display_href("MAILTO:writer@example.com/", 48),
            "writer@example.com"
        );

        // Exact 48 characters: never truncated.
        let exact = format!("https://{}", "a".repeat(DISPLAY_HREF_MAX_LEN));
        assert_eq!(
            display_href(&exact, DISPLAY_HREF_MAX_LEN).chars().count(),
            48
        );
        assert!(!display_href(&exact, DISPLAY_HREF_MAX_LEN).ends_with('…'));

        // 49+ characters: 47 chars + ellipsis.
        let long = "https://youtube.com/shorts/abcdefghijklmnopqrstuvwxyz0123456789";
        let formatted = display_href(long, DISPLAY_HREF_MAX_LEN);
        assert_eq!(formatted.chars().count(), DISPLAY_HREF_MAX_LEN);
        assert!(formatted.ends_with('\u{2026}'));
        assert!(formatted.starts_with("youtube.com/shorts/"));

        // Multi-byte UTF-8 path truncates cleanly on char boundaries.
        let utf8 = format!("https://example.com/{}", "é".repeat(50));
        let utf8_fmt = display_href(&utf8, 20);
        assert_eq!(utf8_fmt.chars().count(), 20);
        assert!(utf8_fmt.ends_with('\u{2026}'));

        assert_eq!(
            format_link_tooltip("https://thoughtbox.app/"),
            "thoughtbox.app \u{00b7} \u{2318}Click"
        );
    }

    #[test]
    fn resolve_link_hit_returns_safe_href_and_exact_bounds_and_rejects_unsafe_hrefs() {
        let safe_rect = Bounds::new(point(px(120.0), px(200.0)), size(px(90.0), px(28.0)));
        let unsafe_rect = Bounds::new(point(px(260.0), px(200.0)), size(px(70.0), px(28.0)));
        let spans = vec![
            Span {
                range: 10..21,
                bold: false,
                italic: false,
                underline: false,
                code: false,
                ghost: false,
                href: Some("https://thoughtbox.app/guide".to_string()),
                group: None,
            },
            Span {
                range: 25..32,
                bold: false,
                italic: false,
                underline: false,
                code: false,
                ghost: false,
                href: Some("javascript:alert(1)".to_string()),
                group: None,
            },
        ];

        let rects_for = |r: Range<usize>| {
            if r == (5..16) {
                vec![safe_rect]
            } else if r == (20..27) {
                vec![unsafe_rect]
            } else {
                vec![]
            }
        };

        // Inside safe link -> returns exact validated href + glyph bounds.
        let hit = resolve_link_hit(&spans, 5, 40, point(px(150.0), px(214.0)), rects_for);
        assert_eq!(
            hit,
            Some(HoveredLink {
                href: "https://thoughtbox.app/guide".to_string(),
                bounds: safe_rect,
            })
        );

        // Outside any link -> None.
        let miss = resolve_link_hit(&spans, 5, 40, point(px(80.0), px(214.0)), rects_for);
        assert_eq!(miss, None);

        // Inside unsafe javascript: link -> rejected (None).
        let unsafe_hit = resolve_link_hit(&spans, 5, 40, point(px(280.0), px(214.0)), rects_for);
        assert_eq!(unsafe_hit, None);
    }

    #[test]
    fn interval_sweep_handles_mixed_spans_lab_cuts_and_panel_dim_with_exact_lengths() {
        use crate::editor_view::view::{LabPaintItem, LabPaintKind};
        use gpui::{FontStyle, FontWeight};

        let text = "Intro bold-and-italic ghost cut tail.";
        let block_start = 100usize;
        let spans = vec![
            Span {
                range: 106..121, // "bold-and-italic"
                bold: true,
                italic: true,
                underline: false,
                code: false,
                ghost: false,
                href: None,
                group: None,
            },
            Span {
                range: 122..127, // "ghost"
                bold: false,
                italic: false,
                underline: false,
                code: false,
                ghost: true,
                href: None,
                group: None,
            },
        ];
        let lab = EditorLabView::Marks {
            items: vec![LabPaintItem {
                range: 128..131, // "cut"
                kind: LabPaintKind::Cut,
            }],
            current: None,
            scope: None,
        };
        let target = 106..121;
        let base_font = font(chrome::MONO_FONT);
        let palette = chrome::THOUGHTBOX_DARK;

        let runs = build_block_runs(BlockRunsInput {
            text,
            block_start,
            level: 0,
            is_quote: false,
            is_code: false,
            is_task_checked: false,
            base_font: &base_font,
            palette: &palette,
            spans: &spans,
            span_idx: 0,
            lab_settled: true,
            lab: &lab,
            active_panel_range: Some(&target),
            block_has_panel_target: true,
            panel_t: 1.0,
        });

        let total: usize = runs.iter().map(|r| r.len).sum();
        assert_eq!(total, text.len());
        assert_eq!(runs.len(), 7);
        let dim = 1.0_f32 - 0.34_f32;
        // "Intro " (dimmed 1.0 - 0.34)
        assert_eq!(runs[0].len, 6);
        assert_eq!(runs[0].color, palette.text_hsla().opacity(dim));
        // "bold-and-italic" (full opacity, bold + italic)
        assert_eq!(runs[1].len, 15);
        assert_eq!(runs[1].font.weight, FontWeight::BOLD);
        assert_eq!(runs[1].font.style, FontStyle::Italic);
        assert_eq!(runs[1].color, palette.text_hsla());
        // "ghost" (ghost opacity * dim)
        assert_eq!(runs[3].len, 5);
        assert_eq!(
            runs[3].color,
            palette
                .text_hsla()
                .opacity(metrics::GHOST_OPACITY)
                .opacity(dim)
        );
        // "cut" (trim opacity * dim)
        assert_eq!(runs[5].len, 3);
        assert_eq!(
            runs[5].color,
            palette
                .text_hsla()
                .opacity(metrics::LAB_TRIM_OPACITY)
                .opacity(dim)
        );
    }

    #[test]
    fn tracked_heading_run_color_cursor_resolves_ghost_trim_and_dim_per_glyph() {
        use crate::editor_view::view::{LabPaintItem, LabPaintKind};

        // Heading with normal word, ghosted word, Lab trim word, and trailing normal word.
        let text = "Keep ghost trim end";
        let spans = vec![Span {
            range: 5..10, // "ghost"
            bold: false,
            italic: false,
            underline: false,
            code: false,
            ghost: true,
            href: None,
            group: None,
        }];
        let lab = EditorLabView::Marks {
            items: vec![LabPaintItem {
                range: 11..15, // "trim"
                kind: LabPaintKind::Cut,
            }],
            current: None,
            scope: None,
        };
        let base_font = font(chrome::MONO_FONT);
        let palette = chrome::THOUGHTBOX_DARK;
        let runs = build_block_runs(BlockRunsInput {
            text,
            block_start: 0,
            level: 1,
            is_quote: false,
            is_code: false,
            is_task_checked: false,
            base_font: &base_font,
            palette: &palette,
            spans: &spans,
            span_idx: 0,
            lab_settled: true,
            lab: &lab,
            active_panel_range: None,
            block_has_panel_target: false,
            panel_t: 0.0,
        });

        let full = palette.heading_hsla();
        let ghost = full.opacity(metrics::GHOST_OPACITY);
        let trim = full.opacity(metrics::LAB_TRIM_OPACITY);

        let mut cursor = RunColorCursor::new(&runs, full);
        for (byte_ix, ch) in text.char_indices() {
            let expected = if (5..10).contains(&byte_ix) {
                ghost
            } else if (11..15).contains(&byte_ix) {
                trim
            } else {
                full
            };
            assert_eq!(
                cursor.color_at(byte_ix),
                expected,
                "tracked heading glyph '{ch}' at byte {byte_ix} must use its run color"
            );
        }
        // Non-monotonic lookup (resetting backward) and past-the-end fallback.
        assert_eq!(cursor.color_at(6), ghost);
        assert_eq!(cursor.color_at(0), full);
        assert_eq!(cursor.color_at(999), full);
    }
}
