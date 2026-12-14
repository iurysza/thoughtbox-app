//! Block rendering, inline marks, focus-scoped action bindings, and viewport overlays
//! for [`EditorView`].

use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;

use editor::{GroupSpan, Line, LineKind, Scope, Span, VimMode};
use gpui::{prelude::*, *};

use super::current_line::paint_current_line_highlight;
use super::keymap as k;
use super::links::{BlockRunsInput, build_block_runs};
use super::metrics;
use super::paint_marks::{resolve_active_panel_range, resolve_singleton_inline_alt};
use super::review_fx::{
    InlineReviewSpan, ReviewFlashSample, ReviewFxKind, ReviewFxTarget,
    collect_block_review_flashes, collect_block_reviews, partition_reviews,
};
use super::scan::{measure_text_bounds, paint_scan_shader};
use super::selection::{EditorSelectionPaint, SelectionColors, paint_editor_selection};
use super::text::{
    AltMark, HoverTint, LabMark, LabMarkSpan, ParagraphAltMark, ParagraphReviewMark,
    RichTextElement, TextSpec,
};
use super::view::{CaretLead, DragMode, EditorLabView, EditorView, EditorViewEvent, LabPaintKind};
use crate::chrome::{self, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::lab_scan::{LabRevealState, ScanChoreography, ScanLookConfig};
use crate::prefs;
use crate::startup_trace;

fn paint_scroll_fade(b: Bounds<Pixels>, bg: Hsla, w: &mut Window) {
    let solid = px(metrics::SCROLL_FADE_SOLID_PX);
    let end = px(metrics::SCROLL_FADE_END_PX);
    w.paint_vertical_fade(b, bg, solid, end, solid, end);
}

struct BlockRenderCtx<'a> {
    palette: &'a ThemePalette,
    lines: &'a [Line],
    spans: &'a [Span],
    groups: &'a [GroupSpan],
    inline_reviews: &'a [InlineReviewSpan],
    paragraph_reviews: &'a [(usize, ParagraphReviewMark)],
    review_flashes: &'a [(ReviewFxKind, ReviewFxTarget, ReviewFlashSample)],
    active_panel_range: Option<&'a Range<usize>>,
    hovered_alt: Option<&'a (Range<usize>, Scope)>,
    hover_tint_alpha: f32,
    caret_alpha: f32,
    editor_focused: bool,
    lab_reveal: LabRevealState,
}

impl EditorView {
    fn build_block_element(&self, block_idx: usize, ctx: &BlockRenderCtx<'_>) -> AnyElement {
        let Some(block) = ctx.lines.get(block_idx) else {
            return div().into_any_element();
        };
        let palette = ctx.palette;
        let (start, block_end) = (block.range.start, block.range.end);
        let text = &self.doc.text()[block.range.clone()];
        let selection = self.doc.selection();
        let show_alts = !self.opts.mode.is_read_only() && self.opts.marks.is_shown();
        let block_caret = matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        );

        let level = match block.kind {
            LineKind::Heading(n) => n,
            _ => 0,
        };
        let is_quote = matches!(block.kind, LineKind::Quote);
        let is_code = matches!(block.kind, LineKind::Code);
        let (scale, lh_mult, letter_spacing_em) = metrics::heading_metrics(level);
        let fs = if is_code {
            self.opts.prefs.font_size * metrics::CODE_BLOCK_FONT_SCALE
        } else {
            self.opts.prefs.font_size * scale
        };
        let lh = if is_code {
            (fs * metrics::CODE_BLOCK_LINE_HEIGHT).floor()
        } else if level == 0 {
            self.opts.prefs.line_height()
        } else {
            (fs * lh_mult).floor()
        };
        let indent = match block.kind {
            LineKind::Quote => metrics::QUOTE_INDENT_PX,
            LineKind::Bullet => self.opts.prefs.font_size * metrics::UL_INDENT_EM,
            LineKind::Numbered(_) => self.opts.prefs.font_size * metrics::OL_INDENT_EM,
            LineKind::Code => metrics::CODE_INDENT_PX,
            _ => 0.0,
        };

        let font_family = crate::prefs::resolve_font_family(&self.opts.prefs.font).to_string();
        let base_font = font(font_family.clone());
        let text_hsla = palette.text_hsla();
        let heading_hsla = palette.heading_hsla();
        let quote_text_hsla = hsla_hex_alpha(palette.text, metrics::QUOTE_TEXT_ALPHA);
        let accent_hsla = palette.accent_hsla();
        let panel_t = self.opts.panel_dim_t;
        let block_has_panel_target = ctx
            .active_panel_range
            .is_some_and(|r| r.start < block_end && start < r.end);

        // Build intact styled runs (NEVER split for selection/review/lab backgrounds!).
        let mut code_ranges: Vec<Range<usize>> = Vec::new();
        let mut link_ranges: Vec<Range<usize>> = Vec::new();
        let span_idx = ctx.spans.partition_point(|s| s.range.end <= start);
        for s in &ctx.spans[span_idx..] {
            if s.range.start >= block_end {
                break;
            }
            let lo = s.range.start.saturating_sub(start).min(text.len());
            let hi = s.range.end.saturating_sub(start).min(text.len());
            if lo < hi {
                if !is_code && s.code {
                    code_ranges.push(lo..hi);
                }
                if s.href.is_some() && self.drag == DragMode::None {
                    link_ranges.push(lo..hi);
                }
            }
        }
        let runs = build_block_runs(BlockRunsInput {
            text,
            block_start: start,
            level,
            is_quote,
            is_code,
            base_font: &base_font,
            palette,
            spans: ctx.spans,
            span_idx,
            lab_settled: ctx.lab_reveal.is_settled(),
            lab: &self.opts.lab,
            active_panel_range: ctx.active_panel_range,
            block_has_panel_target,
            panel_t,
        });

        let mut spec = TextSpec::from_palette(palette, font_family.clone(), fs, lh);
        spec.color = if level > 0 {
            let dim = if ctx.active_panel_range.is_some() && !block_has_panel_target {
                1.0 - 0.64 * panel_t
            } else {
                1.0
            };
            heading_hsla.opacity(dim)
        } else if is_quote {
            quote_text_hsla
        } else {
            text_hsla
        };
        if level > 0 {
            spec.weight = FontWeight::BOLD;
            spec.letter_spacing = fs * letter_spacing_em;
        }
        if is_code {
            spec.font_family = chrome::MONO_FONT.into();
        }

        let mut el = RichTextElement::plain(block_idx, text.to_owned(), spec, self.cache.clone());
        let body_decor_scale = self.opts.prefs.font_size / 20.0;
        let block_decor_scale = fs / 20.0;
        el.runs = runs;
        el.code_ranges = code_ranges;
        el.link_ranges = link_ranges;
        el.heading_level = level;
        el.decor_scale = body_decor_scale;
        el.review_bars_out = Some(self.review_bars.clone());
        el.shaped_cache = Some(self.shaped_cache.clone());
        #[cfg(feature = "test-support")]
        {
            el.shaped_counter = Some(self.frame_blocks_shaped.clone());
        }

        // Caret (hidden whenever the Alternatives panel is open, `panel.ts:352`).
        let caret_byte = if block_caret {
            self.doc.vim_cursor()
        } else {
            selection.start
        };
        if self.opts.caret.is_shown()
            && self.opts.active_panel_vid.is_none()
            && ctx.editor_focused
            && (block_caret || selection.is_empty())
            && (start..=block_end).contains(&caret_byte)
        {
            el.caret = Some(caret_byte - start);
            el.caret_row_end = !block_caret && self.at_row_end;
            el.caret_alpha = ctx.caret_alpha;
            el.block_caret = block_caret;
            el.enclosing_pills = block_caret.then(|| self.painted_inline_pills.clone());
        }
        if let Some(ghost) = self.block_ghost_text(el.caret, ctx.editor_focused, palette) {
            super::autocomplete::attach_block_ghost(&mut el, ghost);
        }

        // IME marked range
        if let Some(m) = &self.marked
            && m.end > start
            && m.start < block_end
        {
            let lo = m.start.saturating_sub(start).min(text.len());
            let hi = m.end.saturating_sub(start).min(text.len());
            el.marked = Some(lo..hi);
        }

        // Hover / caret tint (`decor.ts:400-437`, `editor.css:121-133`).
        // Opening Alternatives only dims other blocks (`panel.ts:212-217`); it NEVER paints
        // an accent wash behind the target paragraph or line.
        if let Some((hr, scope)) = ctx.hovered_alt
            && ctx.hover_tint_alpha > 0.002
            && hr.end > start
            && hr.start < block_end
        {
            let tint_color =
                hsla_hex_alpha(palette.hover, prefs::strength::HOVER * ctx.hover_tint_alpha);
            el.hover_tint = Some(match scope {
                Scope::Paragraph => HoverTint::paragraph(tint_color, block.kind, indent),
                Scope::Word | Scope::Phrase | Scope::Sentence => {
                    let lo = hr.start.saturating_sub(start).min(text.len());
                    let hi = hr.end.saturating_sub(start).min(text.len());
                    HoverTint::Inline {
                        range: lo..hi,
                        scope: *scope,
                        color: tint_color,
                        body_scale: body_decor_scale,
                    }
                }
            });
        }

        let dots_for = |vid: &str, variants: usize| -> usize {
            if self.opts.active_panel_vid.as_deref() == Some(vid) {
                variants.max(self.opts.active_panel_rows)
            } else {
                variants
            }
        };

        // Alternative underlines + dots (inline word/sentence) and paragraph gutter bar + dots.
        if show_alts {
            let word_line_color = hsla_hex_alpha(palette.accent, prefs::strength::WORD_LINE);
            let sentence_line_color =
                hsla_hex_alpha(palette.sentence_dot, prefs::strength::SENTENCE_LINE);
            let ring_color = hsla_hex(palette.ring);
            for g in ctx.groups {
                if matches!(g.scope, Scope::Paragraph)
                    || g.range.end <= start
                    || g.range.start >= block_end
                {
                    continue;
                }
                let lo = g.range.start.saturating_sub(start).min(text.len());
                let hi = g.range.end.saturating_sub(start).min(text.len());
                let (line_color, dot_color) = match g.scope {
                    Scope::Word | Scope::Phrase => (word_line_color, accent_hsla),
                    Scope::Sentence => (sentence_line_color, hsla_hex(palette.sentence_dot)),
                    Scope::Paragraph => continue,
                };
                el.alts.push(AltMark {
                    seed: g.id.clone(),
                    range: lo..hi,
                    scope: g.scope,
                    variants: dots_for(&g.id, g.variants),
                    active: g.active,
                    line_color,
                    dot_color,
                    ring_color,
                });
            }
            // Singleton (1-variant) inline Word/Sentence group while the Alternatives panel is open
            // (`decor.ts:278, 324-352, 606-624`).
            if let Some(singleton) = resolve_singleton_inline_alt(
                self.opts.active_panel_vid.as_deref(),
                self.opts.active_panel_rows,
                ctx.groups,
                self.doc.groups(),
                self.opts
                    .active_panel_vid
                    .as_deref()
                    .and_then(|vid| self.doc.group_range(vid)),
                start,
                block_end,
                palette,
            ) {
                el.alts.push(singleton);
            }
            super::alt_geom::dedup_coincident_inline_alts(
                &mut el.alts,
                self.opts.active_panel_vid.as_deref(),
            );
            #[cfg(feature = "test-support")]
            if !el.alts.is_empty() {
                let mut out = self.painted_inline_alts_geom.borrow_mut();
                for alt in &el.alts {
                    out.push(super::view::PaintedInlineAlt {
                        id: alt.seed.clone(),
                        range: (start + alt.range.start)..(start + alt.range.end),
                        scope: alt.scope,
                        variants: alt.variants,
                    });
                }
            }
            if let Some(gid) = block.group.as_deref()
                && let Some(group) = self.doc.groups().get(gid)
            {
                let count = dots_for(gid, group.variants.len());
                if count >= 2 {
                    el.paragraph_alt = Some(ParagraphAltMark {
                        seed: gid.to_string(),
                        variants: count,
                        active: group.active,
                        bar_color: hsla_hex(palette.paragraph_bar),
                        dot_color: hsla_hex(palette.paragraph_dot),
                        ring_color,
                        scale: block_decor_scale,
                    });
                }
            }
        }

        // Inline review highlights, paragraph-scoped right-margin bars, and one-shot review flashes.
        let (block_inline_reviews, block_para_reviews) = collect_block_reviews(
            ctx.inline_reviews,
            ctx.paragraph_reviews,
            block_idx,
            start,
            block_end,
            text.len(),
        );
        el.reviews = block_inline_reviews;
        el.paragraph_reviews = block_para_reviews;
        el.review_flashes = collect_block_review_flashes(
            ctx.review_flashes,
            block_idx,
            start,
            block_end,
            text.len(),
            palette,
        );

        // Lab highlights (`web/styles/lab.css:442-475`).
        // - Trim cuts (`replacement.is_empty()`): dimmed to 0.22 opacity (progressively per row
        //   during reveal sweeps); only the active walk-through item gets a crimson underline.
        // - Non-trim marks (`[data-mark]`): crimson underline; active walk item adds wash.
        el.lab_reveal = ctx.lab_reveal;
        if let EditorLabView::Marks { items, current, .. } = &self.opts.lab {
            let lab_wash = hsla_hex_alpha(palette.lab, prefs::strength::LAB_WASH);
            let lab_col = hsla_hex(palette.lab);
            for (idx, sug) in items.iter().enumerate() {
                if sug.range.end <= start || sug.range.start >= block_end {
                    continue;
                }
                let lo = sug.range.start.saturating_sub(start).min(text.len());
                let hi = sug.range.end.saturating_sub(start).min(text.len());
                if !ctx.lab_reveal.is_settled() && sug.kind == LabPaintKind::Cut && lo < hi {
                    el.lab_trim_ranges.push(lo..hi);
                }
                let is_current = *current == Some(idx);
                let is_trim = sug.kind != LabPaintKind::Mark;
                let wash = (!is_trim && is_current).then_some(lab_wash);
                let underline = (!is_trim || is_current).then_some(lab_col);
                if wash.is_none() && underline.is_none() {
                    continue;
                }
                el.lab_marks.push(LabMark {
                    range: lo..hi,
                    wash,
                    underline,
                    span: if sug.range.start < start || sug.range.end > block_end {
                        LabMarkSpan::MultiBlock
                    } else {
                        LabMarkSpan::SingleBlock
                    },
                });
            }
        }

        let list_marker_color = hsla_hex_alpha(palette.accent, metrics::LIST_MARKER_ALPHA);

        let mut row = div()
            .relative()
            .w_full()
            .pl(px(indent))
            .when(is_code, |d| {
                d.pr(px(metrics::CODE_INDENT_PX))
                    .py(px(metrics::CODE_BLOCK_PAD_Y_PX))
                    .my(px(6.0))
                    .bg(hsla_hex_alpha(palette.text, metrics::CODE_BLOCK_BG_ALPHA))
                    .border_1()
                    .border_color(hsla_hex_alpha(palette.text, metrics::CODE_BLOCK_EDGE_ALPHA))
                    .rounded(px(metrics::CODE_BLOCK_RADIUS_PX))
            })
            .when(is_quote, |d| {
                d.pr(px(metrics::QUOTE_RIGHT_PAD_PX))
                    .py(px(6.0))
                    .bg(hsla_hex_alpha(palette.accent, metrics::QUOTE_BG_ALPHA))
                    .rounded_r(px(6.0))
            })
            .child(el);

        if is_quote {
            row = row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(metrics::QUOTE_RAIL_WIDTH_PX))
                    .bg(hsla_hex_alpha(palette.accent, metrics::QUOTE_RAIL_ALPHA)),
            );
        }
        if matches!(block.kind, LineKind::Bullet) {
            row = row.child(
                div()
                    .absolute()
                    .left(px(self.opts.prefs.font_size * 0.42))
                    .top_0()
                    .font_family(font_family.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(fs))
                    .line_height(px(lh))
                    .text_color(list_marker_color)
                    .child("•"),
            );
        }
        if let LineKind::Numbered(n) = block.kind {
            row = row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(self.opts.prefs.font_size * 1.55))
                    .flex()
                    .justify_end()
                    .font_family(font_family.clone())
                    .text_size(px(fs * 0.92))
                    .line_height(px(lh))
                    .text_color(list_marker_color)
                    .child(format!("{n}.")),
            );
        }
        row.into_any_element()
    }
}

impl Render for EditorView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static FIRST_RENDER: AtomicBool = AtomicBool::new(false);
        startup_trace::mark_once(&FIRST_RENDER, "first_frame_render");
        let cached_doc = self.ensure_doc_cache();
        let (doc_lines, doc_spans, groups) =
            (cached_doc.lines, cached_doc.spans, cached_doc.groups);
        if self.is_scroll_stale() {
            self.hovered_link = None;
        }
        self.cache.borrow_mut().clear();
        self.review_bars.borrow_mut().clear();
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        #[cfg(feature = "test-support")]
        {
            self.frame_blocks_shaped.set(0);
            self.frame_full_doc_scans = self.pending_doc_scans;
            self.pending_doc_scans = 0;
            self.selection_rects_geom.borrow_mut().clear();
            self.painted_inline_alts_geom.borrow_mut().clear();
            self.current_line_geom.set(None);
        }
        self.block_selection_geom.set(None);
        self.painted_inline_pills.borrow_mut().clear();

        let now = cx.background_executor().now();
        self.step_smooth_scroll(now, w);
        let palette = chrome::palette_from_theme(self.opts.prefs.current_theme());
        let is_smoke = self.opts.render_mode.is_smoke_snapshot();
        let editor_focused =
            (self.focus.is_focused(w) || is_smoke) && self.opts.active_panel_vid.is_none();
        let show_caret_now = self.doc.selection().is_empty()
            || matches!(
                self.doc.vim_mode(),
                VimMode::Normal | VimMode::Visual | VimMode::VisualLine
            );
        if self.opts.prefs.blink_caret
            && !is_smoke
            && editor_focused
            && self.opts.caret.is_shown()
            && show_caret_now
        {
            let wait = self.blink.next_wake(now);
            if self.blink_task.is_none() {
                self.blink_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    if let Some(entity) = this.upgrade() {
                        entity.update(cx, |ed, cx| {
                            ed.blink_task = None;
                            cx.notify();
                        });
                    }
                }));
            }
        } else {
            self.blink_task = None;
        }
        let caret_alpha = self.compute_caret_alpha(editor_focused, now);
        self.last_caret_alpha = caret_alpha;
        let selection_morph = self.sync_block_selection_anim(&doc_lines, now, w);
        let scan_look = ScanLookConfig {
            style: self.opts.prefs.scan_style,
            strength: self.opts.prefs.scan_glow,
            speed: self.opts.prefs.scan_speed,
        };
        if !is_smoke {
            let mut scan = self.scan.borrow_mut();
            scan.sync_look(scan_look, self.opts.prefs.motion);
            scan.tick(now, self.last_text_bounds.get());
        }
        let lab_reveal = self.scan.borrow().reveal_state();
        let (smoke_waiting_scan, lab_scope) = match &self.opts.lab {
            EditorLabView::Scanning { scope } => (true, scope.clone()),
            EditorLabView::Marks { scope, .. } => (false, scope.clone()),
            EditorLabView::Closed => (false, None),
        };
        let scan_handle = self.scan.clone();
        let cache_for_scan = self.cache.clone();
        let last_bounds_out = self.last_text_bounds.clone();
        let last_viewport_out = self.last_viewport.clone();
        let block_spans_for_scan = self.block_spans.clone();
        let smoke_scan_progress = self.smoke_scan_progress;

        let vw_total = f32::from(w.viewport_size().width);
        let vh_total = f32::from(w.viewport_size().height);
        // `web/styles/editor.css:33-38` & `panels.css`: drawers are fixed overlays; the page
        // column stays centred in the full viewport and never flex-shifts when drawers open.
        let available = (vw_total - chrome::GUTTER_WIDTH * 2.0).max(32.0);
        let col_w = self.opts.prefs.column_width(available).max(32.0);
        let col_left = ((vw_total - col_w) * 0.5).max(chrome::GUTTER_WIDTH * 0.5);

        let top_pad = (vh_total * metrics::PAGE_TOP_PAD_VH + metrics::PAGE_TOP_PAD_OFFSET_PX)
            .max(metrics::PAGE_TOP_PAD_MIN_PX);
        let bottom_pad =
            (vh_total * metrics::PAGE_BOTTOM_PAD_VH).max(metrics::PAGE_BOTTOM_PAD_MIN_PX);

        let doc_text = self.doc.text();
        let hovered_review_ref = self
            .opts
            .hovered_review
            .as_deref()
            .or(self.hovered_review_bar.as_deref());
        let (inline_reviews_vec, paragraph_reviews_vec) = if !self.opts.mode.is_read_only() {
            partition_reviews(
                &self.opts.reviews,
                self.opts.active_review.as_deref(),
                hovered_review_ref,
                &doc_lines,
                doc_text,
                &palette,
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let inline_reviews = Rc::new(inline_reviews_vec);
        let paragraph_reviews = Rc::new(paragraph_reviews_vec);

        let review_flashes = Rc::new(self.sample_review_flashes(is_smoke, now, w));

        let selection = self.doc.selection();
        let active_panel_range: Option<Range<usize>> = if self.opts.panel_dim_t > 0.01 {
            self.opts
                .active_panel_vid
                .as_deref()
                .and_then(|vid| self.doc.group_range(vid))
                .or_else(|| {
                    resolve_active_panel_range(
                        self.opts.active_panel_vid.as_deref(),
                        &groups,
                        &doc_lines,
                        &doc_spans,
                        selection.start,
                    )
                })
        } else {
            None
        };
        let (hovered_alt, hover_tint_alpha) =
            self.sync_hover_tint(&groups, &selection, editor_focused, is_smoke, now, w);

        let key_ctx = match self.doc.vim_mode() {
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => "EditorVim",
            _ if self.opts.mode.is_read_only() => "EditorRO",
            _ => "Editor",
        };

        let yank_flash = self.sample_yank_flash(&palette, is_smoke, now, w);

        let entity = cx.entity();
        let entity_for_list = entity.clone();
        let focus_for_ime = self.focus.clone();
        let block_count = self.block_spans.len().max(1);
        let inline_reviews_list = inline_reviews.clone();
        let paragraph_reviews_list = paragraph_reviews.clone();
        let review_flashes_list = review_flashes.clone();
        let doc_lines_list = doc_lines.clone();
        let doc_spans_list = doc_spans.clone();
        let groups_list = groups.clone();
        let current_line_paint =
            self.build_current_line_paint(&selection, col_left, col_w, &palette, doc_lines.clone());
        let selection_paint = EditorSelectionPaint {
            selection: selection.clone(),
            vim_mode: self.doc.vim_mode(),
            selection_mode_t: selection_morph.t,
            cross_fade_pills: selection_morph.cross_fade_pills,
            morph_block_span: selection_morph.morph_block_span,
            col_left,
            col_w,
            colors: SelectionColors::from_palette(&palette),
            lines: doc_lines.clone(),
            cache: self.cache.clone(),
            block_selection_out: self.block_selection_geom.clone(),
            painted_pills_out: self.painted_inline_pills.clone(),
            yank_flash,
            #[cfg(feature = "test-support")]
            selection_rects_out: self.selection_rects_geom.clone(),
        };

        let doc_list = list(self.list.clone(), move |ix, _w, cx| {
            if ix == 0 {
                return div().w_full().h(px(top_pad)).into_any_element();
            }
            if ix > block_count {
                return div().w_full().h(px(bottom_pad)).into_any_element();
            }
            let bi = ix - 1;
            let row_ctx = BlockRenderCtx {
                palette: &palette,
                lines: &doc_lines_list,
                spans: &doc_spans_list,
                groups: &groups_list,
                inline_reviews: &inline_reviews_list,
                paragraph_reviews: &paragraph_reviews_list,
                review_flashes: &review_flashes_list,
                active_panel_range: active_panel_range.as_ref(),
                hovered_alt: hovered_alt.as_ref(),
                hover_tint_alpha,
                caret_alpha,
                editor_focused,
                lab_reveal,
            };
            let row_el = entity_for_list.read(cx).build_block_element(bi, &row_ctx);
            div()
                .w_full()
                .pl(px(col_left))
                .child(div().w(px(col_w)).cursor_text().child(row_el))
                .into_any_element()
        })
        .size_full();

        let translucent = self.opts.prefs.translucent;
        let fade_bg = metrics::scroll_fade_background(
            &palette,
            translucent,
            self.opts.prefs.translucent_strength,
        );

        div()
            .id("editor-view")
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context(key_ctx)
            .on_hover(cx.listener(|this, &hovered: &bool, _, cx| {
                if !hovered {
                    this.clear_hovered_link(cx);
                    this.clear_hovered_review_bar(cx);
                }
            }))
            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                this.cancel_smooth_scroll();
                this.clear_hovered_link(cx);
                this.clear_hovered_review_bar(cx);
            }))
            .on_key_down(cx.listener(Self::handle_key_down))
            // Focus-scoped GPUI actions (ONLY fire when EditorView has focus!).
            .on_action(cx.listener(|this, _: &k::MoveLeft, _, cx| {
                if this.try_hover_cycle(-1, cx) { return; }
                let r = this.doc.selection();
                if !r.is_empty() {
                    this.go(r.start, false, false, cx);
                } else {
                    let i = this.caret_byte();
                    let left = this.doc.text()[..i].char_indices().next_back().map_or(0, |(x, _)| x);
                    this.go(left, false, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &k::MoveRight, _, cx| {
                if this.try_hover_cycle(1, cx) { return; }
                let r = this.doc.selection();
                if !r.is_empty() {
                    this.go(r.end, false, false, cx);
                } else {
                    let i = this.caret_byte();
                    let right = this.doc.text()[i..].chars().next().map_or(i, |c| i + c.len_utf8());
                    this.go(right, false, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &k::MoveUp, _, cx| {
                if this.try_hover_cycle(-1, cx) {
                    return;
                }
                this.move_vertical(false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::MoveDown, _, cx| {
                if this.try_hover_cycle(1, cx) {
                    return;
                }
                this.move_vertical(true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectLeft, _, cx| {
                let i = this.caret_byte();
                let left = this.doc.text()[..i]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(x, _)| x);
                this.go(left, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectRight, _, cx| {
                let i = this.caret_byte();
                let right = this.doc.text()[i..]
                    .chars()
                    .next()
                    .map_or(i, |c| i + c.len_utf8());
                this.go(right, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectUp, _, cx| {
                this.move_vertical(false, true, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectDown, _, cx| {
                this.move_vertical(true, true, cx);
            }))
            .on_action(cx.listener(|this, _: &k::WordLeft, _, cx| {
                let t = this.doc.prev_word_boundary(this.caret_byte());
                this.go(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::WordRight, _, cx| {
                let t = this.doc.next_word_boundary(this.caret_byte());
                this.go(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectWordLeft, _, cx| {
                let t = this.doc.prev_word_boundary(this.caret_byte());
                this.go(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectWordRight, _, cx| {
                let t = this.doc.next_word_boundary(this.caret_byte());
                this.go(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::LineStart, _, cx| {
                let lr = this.doc.line_range_at(this.caret_byte());
                this.go(lr.start, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::LineEnd, _, cx| {
                let lr = this.doc.line_range_at(this.caret_byte());
                this.go(lr.end, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectLineStart, _, cx| {
                let lr = this.doc.line_range_at(this.caret_byte());
                this.go(lr.start, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectLineEnd, _, cx| {
                let lr = this.doc.line_range_at(this.caret_byte());
                this.go(lr.end, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::DocStart, _, cx| {
                this.go(0, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::DocEnd, _, cx| {
                let end = this.doc.text().len();
                this.go(end, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectToDocStart, _, cx| {
                this.go(0, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::SelectToDocEnd, _, cx| {
                let end = this.doc.text().len();
                this.go(end, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &k::PageUp, w, cx| {
                this.cancel_smooth_scroll();
                let h = w.viewport_size().height * 0.75;
                this.list.scroll_by(h);
                this.clear_hovered_link(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::PageDown, w, cx| {
                this.cancel_smooth_scroll();
                let h = w.viewport_size().height * 0.75;
                this.list.scroll_by(-h);
                this.clear_hovered_link(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Backspace, _, cx| {
                this.doc.backspace();
                this.caret_lead = CaretLead::PointerOrTyping;
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.on_backspace_prediction(cx);
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Delete, _, cx| {
                this.doc.delete_forward();
                this.dismiss_prediction();
                this.caret_lead = CaretLead::PointerOrTyping;
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::DeleteWordBack, _, cx| {
                if !this.doc.selection().is_empty() {
                    this.doc.backspace();
                } else {
                    let i = this.caret_byte();
                    let prev = this.doc.prev_word_boundary(i);
                    if prev < i {
                        this.doc.select(prev..i);
                        this.doc.backspace();
                    }
                }
                this.caret_lead = CaretLead::PointerOrTyping;
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::DeleteWordForward, _, cx| {
                if !this.doc.selection().is_empty() {
                    this.doc.delete_forward();
                } else {
                    let i = this.caret_byte();
                    let next = this.doc.next_word_boundary(i);
                    if next > i {
                        this.doc.select(i..next);
                        this.doc.delete_forward();
                    }
                }
                this.caret_lead = CaretLead::PointerOrTyping;
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::DeleteToLineStart, _, cx| {
                if !this.doc.selection().is_empty() {
                    this.doc.backspace();
                } else {
                    let i = this.caret_byte();
                    let lr = this.doc.line_range_at(i);
                    if lr.start < i {
                        this.doc.select(lr.start..i);
                        this.doc.backspace();
                    }
                }
                this.caret_lead = CaretLead::PointerOrTyping;
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Enter, _, cx| {
                this.doc.enter();
                this.dismiss_prediction();
                this.caret_lead = CaretLead::PointerOrTyping;
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::SelectAll, _, cx| {
                this.doc.select_all();
                this.caret_lead = CaretLead::KeyboardNav;
                this.anchor = Some(0);
                cx.emit(EditorViewEvent::SelectionChanged);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::SelectAllAction, _, cx| {
                this.doc.select_all();
                this.caret_lead = CaretLead::KeyboardNav;
                this.anchor = Some(0);
                cx.emit(EditorViewEvent::SelectionChanged);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Copy, _, cx| this.perform_copy(cx)))
            .on_action(cx.listener(|this, _: &crate::menubar::CopyAction, _, cx| {
                this.perform_copy(cx);
            }))
            .on_action(cx.listener(|this, _: &k::Cut, _, cx| this.perform_cut(cx)))
            .on_action(cx.listener(|this, _: &crate::menubar::CutAction, _, cx| {
                this.perform_cut(cx);
            }))
            .on_action(cx.listener(|this, _: &k::Paste, _, cx| {
                this.perform_paste(false, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::PasteAction, _, cx| {
                this.perform_paste(false, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::PastePlainAction, _, cx| {
                this.perform_paste(true, cx);
            }))
            .on_action(cx.listener(|this, _: &k::Undo, _, cx| {
                if this.doc.undo() {
                    this.dismiss_prediction();
                    this.anchor = None;
                    this.at_row_end = false;
                    this.blink.reset_at(cx.background_executor().now());
                    this.sync_list_len();
                    this.reveal_caret();
                    cx.emit(EditorViewEvent::Edited);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &k::Redo, _, cx| {
                if this.doc.redo() {
                    this.dismiss_prediction();
                    this.anchor = None;
                    this.at_row_end = false;
                    this.blink.reset_at(cx.background_executor().now());
                    this.sync_list_len();
                    this.reveal_caret();
                    cx.emit(EditorViewEvent::Edited);
                    cx.notify();
                }
            }))
            // Mouse interaction: multi-click (word / paragraph), drag selection + edge auto-scroll.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    this.caret_lead = CaretLead::PointerOrTyping;
                    if this.handle_review_bar_mouse_down(e, w, cx) {
                        return;
                    }
                    // macOS Control+Click is a secondary click: open the context menu.
                    if e.modifiers.control && !e.modifiers.platform {
                        this.cancel_smooth_scroll();
                        this.clear_hovered_link(cx);
                        this.clear_hovered_review_bar(cx);
                        if this.prepare_context_menu_at(e.position, w, cx) {
                            cx.emit(EditorViewEvent::ContextMenu {
                                position: e.position,
                            });
                            cx.notify();
                        }
                        return;
                    }
                    // macOS Cmd+Click on an inline link opens it in the default browser
                    // without starting a drag or clobbering the caret/selection.
                    if e.modifiers.platform
                        && !e.modifiers.control
                        && let Some(link) = this.hit_link_at(e.position)
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.emit(EditorViewEvent::OpenLink(link.href));
                        return;
                    }
                    this.cancel_smooth_scroll();
                    this.clear_hovered_link(cx);
                    this.focus.focus(w, cx);
                    this.drag_moved = false;
                    this.blink.reset_at(cx.background_executor().now());
                    let (i, row_end) = this.hit_doc(e.position);
                    match e.click_count {
                        2 => {
                            let wr = this.doc.word_range_at(i);
                            this.anchor = Some(wr.start);
                            this.at_row_end = false;
                            this.doc.select(wr.clone());
                            this.drag = DragMode::Word(wr.start, wr.end);
                            cx.emit(EditorViewEvent::SelectionChanged);
                        }
                        c if c >= 3 => {
                            let lr = this.doc.line_range_at(i);
                            this.anchor = Some(lr.start);
                            this.at_row_end = false;
                            this.doc.select(lr.clone());
                            this.drag = DragMode::Line(lr.start, lr.end);
                            cx.emit(EditorViewEvent::SelectionChanged);
                        }
                        _ => {
                            this.select_to(i, e.modifiers.shift, row_end, cx);
                            if !e.modifiers.shift {
                                this.anchor = Some(i);
                            }
                            this.drag = DragMode::Char;
                            this.lab_click_pos = (!e.modifiers.shift
                                && matches!(this.opts.lab, EditorLabView::Marks { .. }))
                            .then_some(e.position);
                        }
                    }
                    if this.opts.active_panel_vid.is_some()
                        && e.click_count == 1
                        && !e.modifiers.shift
                    {
                        cx.emit(EditorViewEvent::ClickedWhilePanelOpen);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    let click_pos = (!this.drag_moved).then_some(this.lab_click_pos).flatten();
                    this.stop_drag_autoscroll();
                    if let Some(pos) = click_pos
                        && let Some((_, offset)) = this.hit_lab_item_at(pos)
                    {
                        cx.emit(EditorViewEvent::ClickedLabPassage { offset });
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.stop_drag_autoscroll();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    this.caret_lead = CaretLead::PointerOrTyping;
                    this.cancel_smooth_scroll();
                    this.clear_hovered_link(cx);
                    this.clear_hovered_review_bar(cx);
                    if this.prepare_context_menu_at(e.position, w, cx) {
                        cx.emit(EditorViewEvent::ContextMenu {
                            position: e.position,
                        });
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if e.dragging() {
                    this.drag_moved = true;
                    this.cancel_smooth_scroll();
                    this.clear_hovered_link(cx);
                    this.clear_hovered_review_bar(cx);
                    this.selection_morph
                        .settle_for_drag(cx.background_executor().now());
                    this.update_drag_autoscroll(e.position, w, cx);
                    this.apply_drag_at(e.position, cx);
                } else {
                    let (i, _) = this.hit_doc(e.position);
                    let hit_link = this.hit_link_at(e.position);
                    let prev_alt = this.effective_hover_alt_at(this.hover);
                    let next_alt = this.effective_hover_alt_at(Some(i));
                    let alt_changed = prev_alt != next_alt;
                    let link_changed = this.hovered_link != hit_link;
                    let bar_changed = this.sync_review_bar_hover(e.position, cx);
                    this.hover = Some(i);
                    if link_changed {
                        this.hovered_link = hit_link;
                        cx.emit(EditorViewEvent::HoveredLinkChanged);
                    }
                    if alt_changed || link_changed || bar_changed {
                        cx.notify();
                    }
                }
            }))
            // Unified document-wide selection underlay (paints BEFORE `doc_list` text, AFTER
            // `doc_list::prepaint` populates `self.cache`, matching `#underlay .selection-layer`).
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        paint_current_line_highlight(&current_line_paint, b, w);
                        paint_editor_selection(&selection_paint, b, w);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(doc_list)
            // IME registration + top/bottom scroll fade masks + animated Lab scan beam.
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, cx| {
                        w.handle_input(
                            &focus_for_ime,
                            ElementInputHandler::new(b, entity.clone()),
                            cx,
                        );
                        last_viewport_out.set(Some(b));
                        let text_bounds = measure_text_bounds(
                            &cache_for_scan,
                            &block_spans_for_scan,
                            b,
                            lab_scope.as_ref(),
                        );
                        last_bounds_out.set(text_bounds);
                        let scoped_band_height = lab_scope
                            .as_ref()
                            .and(text_bounds)
                            .map(|tb| (tb.text_bottom - tb.text_top).max(12.0));
                        if is_smoke {
                            let smoke_frame = if smoke_waiting_scan {
                                text_bounds.map(|tb| {
                                    ScanChoreography::smoke_waiting_frame(
                                        scan_look,
                                        tb,
                                        smoke_scan_progress.unwrap_or(0.52),
                                    )
                                })
                            } else if text_bounds.is_some() || lab_scope.is_none() {
                                scan_handle.borrow().beam_frame()
                            } else {
                                None
                            };
                            if let Some(frame) = smoke_frame {
                                paint_scan_shader(
                                    col_left,
                                    col_w,
                                    vw_total,
                                    &frame,
                                    scoped_band_height,
                                    &palette,
                                    translucent,
                                    w,
                                );
                            }
                        } else {
                            if let Some(tb) = text_bounds {
                                scan_handle.borrow_mut().sync_bounds(tb);
                            }
                            let (frame, animating) = {
                                let s = scan_handle.borrow();
                                let frame = if text_bounds.is_some() || lab_scope.is_none() {
                                    s.beam_frame()
                                } else {
                                    None
                                };
                                (frame, s.is_animating())
                            };
                            if let Some(frame) = frame {
                                paint_scan_shader(
                                    col_left,
                                    col_w,
                                    vw_total,
                                    &frame,
                                    scoped_band_height,
                                    &palette,
                                    translucent,
                                    w,
                                );
                            }
                            if animating {
                                w.request_animation_frame();
                            }
                        }
                        paint_scroll_fade(b, fade_bg, w);
                        // Record the scroll the cache was painted at, then settle any pending
                        // keyboard caret reveal against this frame's fresh layout.
                        let rescroll = entity.update(cx, |ed, _| {
                            ed.painted_scroll_y = ed.scroll_y();
                            if !ed.pending_reveal || is_smoke {
                                return false;
                            }
                            ed.pending_reveal = false;
                            ed.apply_caret_margin() == Some(true)
                        });
                        if rescroll {
                            w.request_animation_frame();
                        }
                        static FIRST_PAINT: AtomicBool = AtomicBool::new(false);
                        if startup_trace::mark_once(&FIRST_PAINT, "first_frame_paint") {
                            cx.spawn(async |_| {
                                startup_trace::mark("first_frame_presented");
                            })
                            .detach();
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
