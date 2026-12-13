//! Block rendering, inline marks, focus-scoped action bindings, and viewport overlays
//! for [`EditorView`].

use std::ops::Range;
use std::rc::Rc;

use editor::{GroupSpan, Line, LineKind, Scope, Span, VimMode};
use gpui::{prelude::*, *};

use super::keymap as k;
use super::text::{AltMark, LabMark, ReviewMark, RichTextElement, StyledRun, TextSpec};
use super::view::{DragMode, EditorLabView, EditorView, EditorViewEvent};
use crate::anim;
use crate::chrome::{self, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::control::review::Status as ReviewStatus;
use crate::prefs;

fn paint_scan_beam(x: f32, width: f32, beam_y: f32, lab_hex: u32, w: &mut Window) {
    let layers: &[(f32, f32)] = &[
        (34.0, 0.06),
        (22.0, 0.12),
        (12.0, 0.22),
        (6.0, 0.40),
        (2.0, 0.88),
    ];
    for &(h, alpha) in layers {
        w.paint_quad(fill(
            Bounds::new(point(px(x), px(beam_y - h * 0.5)), size(px(width), px(h))),
            hsla_hex_alpha(lab_hex, alpha),
        ));
    }
}

fn paint_scroll_fade(b: Bounds<Pixels>, bg_hex: u32, w: &mut Window) {
    let solid_h = 53.0_f32;
    let fade_h = 43.0_f32;
    let steps = 16usize;
    let x = b.origin.x;
    let width = b.size.width;
    let top_y = f32::from(b.origin.y);
    let bottom_y = f32::from(b.origin.y + b.size.height);

    w.paint_quad(fill(
        Bounds::new(point(x, px(top_y)), size(width, px(solid_h))),
        hsla_hex(bg_hex),
    ));
    let step_h = fade_h / (steps as f32);
    for i in 0..steps {
        let t = (i as f32 + 0.5) / (steps as f32);
        w.paint_quad(fill(
            Bounds::new(
                point(x, px(top_y + solid_h + (i as f32) * step_h)),
                size(width, px(step_h + 0.5)),
            ),
            hsla_hex_alpha(bg_hex, 1.0 - t),
        ));
    }

    w.paint_quad(fill(
        Bounds::new(point(x, px(bottom_y - solid_h)), size(width, px(solid_h))),
        hsla_hex(bg_hex),
    ));
    for i in 0..steps {
        let t = (i as f32 + 0.5) / (steps as f32);
        w.paint_quad(fill(
            Bounds::new(
                point(x, px(bottom_y - solid_h - fade_h + (i as f32) * step_h)),
                size(width, px(step_h + 0.5)),
            ),
            hsla_hex_alpha(bg_hex, t),
        ));
    }
}

struct BlockRenderCtx<'a> {
    palette: &'a ThemePalette,
    lines: &'a [Line],
    spans: &'a [Span],
    groups: &'a [GroupSpan],
    review_spans: &'a [(Range<usize>, bool)],
    active_panel_range: Option<&'a Range<usize>>,
    hovered_alt: Option<&'a Range<usize>>,
    caret_alpha: f32,
    block_sel_t: f32,
    editor_focused: bool,
}

impl EditorView {
    fn build_block_element(&self, block_idx: usize, ctx: &BlockRenderCtx<'_>) -> AnyElement {
        let palette = ctx.palette;
        let review_spans = ctx.review_spans;
        let active_panel_range = ctx.active_panel_range;
        let hovered_alt = ctx.hovered_alt;
        let caret_alpha = ctx.caret_alpha;
        let editor_focused = ctx.editor_focused;
        let Some(block) = ctx.lines.get(block_idx) else {
            return div().into_any_element();
        };
        let start = block.range.start;
        let block_end = block.range.end;
        let text = &self.doc.text()[block.range.clone()];
        let spans = ctx.spans;
        let groups = ctx.groups;
        let selection = self.doc.selection();
        let show_alts = !self.opts.mode.is_read_only() && self.opts.marks.is_shown();
        let vim_mode = self.doc.vim_mode();
        let block_caret = matches!(vim_mode, VimMode::Normal);
        // Whole-paragraph selection (triple-click or Vim VisualLine) paints blockwise frame + rail
        // matching `web/src/editor/selection-paint.ts:56-72` & `03-after-triple-click-orig.png`.
        let is_blockwise_sel = matches!(vim_mode, VimMode::VisualLine)
            || (!selection.is_empty()
                && selection.start <= start
                && selection.end >= block_end
                && !text.is_empty());

        let level = match block.kind {
            LineKind::Heading(n) => n,
            _ => 0,
        };
        let is_quote = matches!(block.kind, LineKind::Quote);
        let is_code = matches!(block.kind, LineKind::Code);
        let indent = match block.kind {
            LineKind::Quote => 18.0,
            LineKind::Bullet | LineKind::Numbered(_) => 24.0,
            LineKind::Code => 12.0,
            _ => 0.0,
        };
        let scale = match level {
            1 => 1.5,
            2 => 1.25,
            3 => 1.1,
            0 => 1.0,
            _ => 1.02,
        };
        let fs = self.opts.prefs.font_size * scale;
        let lh = if level == 0 {
            self.opts.prefs.line_height()
        } else {
            (fs * match level {
                1 => 1.32,
                2 => 1.38,
                3 => 1.45,
                _ => 1.55,
            })
            .floor()
        };

        let base_font = font(self.opts.prefs.font.clone());
        let text_hsla = palette.text_hsla();
        let heading_hsla = palette.heading_hsla();
        let accent_hsla = palette.accent_hsla();
        let panel_t = self.opts.panel_dim_t;
        let block_has_panel_target =
            active_panel_range.is_some_and(|r| r.start < block_end && start < r.end);

        // Build intact styled runs (NEVER split for selection/review/lab backgrounds!).
        let mut runs: Vec<StyledRun> = Vec::new();
        let mut span_idx = 0usize;
        while spans.get(span_idx).is_some_and(|s| s.range.end <= start) {
            span_idx += 1;
        }
        for (i, ch) in text.char_indices() {
            let at = start + i;
            while spans.get(span_idx).is_some_and(|s| s.range.end <= at) {
                span_idx += 1;
            }
            let mut face = base_font.clone();
            let mut color = if level > 0 {
                face.weight = FontWeight::BOLD;
                heading_hsla
            } else {
                text_hsla
            };
            if is_code {
                face.family = chrome::MONO_FONT.into();
            }
            if is_quote {
                face.style = FontStyle::Italic;
            }
            let mut underline: Option<UnderlineStyle> = None;
            if let Some(s) = spans.get(span_idx).filter(|s| s.range.contains(&at)) {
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
                    color = accent_hsla;
                    underline = Some(UnderlineStyle {
                        thickness: px(1.5),
                        color: Some(accent_hsla),
                        ..Default::default()
                    });
                }
                if s.ghost {
                    color = color.opacity(0.32);
                }
                if s.underline && underline.is_none() {
                    underline = Some(UnderlineStyle {
                        thickness: px(1.5),
                        color: None,
                        ..Default::default()
                    });
                }
            }
            if let Some(target_range) = active_panel_range {
                let dim = if target_range.contains(&at) {
                    1.0
                } else if block_has_panel_target {
                    1.0 - 0.34 * panel_t
                } else {
                    1.0 - 0.64 * panel_t
                };
                if dim < 0.999 {
                    color = color.opacity(dim);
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

        let mut spec = TextSpec::from_palette(palette, self.opts.prefs.font.clone(), fs, lh);
        spec.color = if level > 0 { heading_hsla } else { text_hsla };
        if level > 0 {
            spec.weight = FontWeight::BOLD;
        }
        if is_quote {
            spec.italic = true;
        }
        if is_code {
            spec.font_family = chrome::MONO_FONT.into();
        }

        let mut el = RichTextElement::plain(block_idx, text.to_owned(), spec, self.cache.clone());
        el.runs = runs;
        el.heading_level = level;
        el.block_selection_out = Some(self.block_selection_geom.clone());
        #[cfg(feature = "test-support")]
        {
            el.shaped_counter = Some(self.frame_blocks_shaped.clone());
        }

        // Selection slice for this block
        if !selection.is_empty() && selection.end > start && selection.start <= block_end {
            let lo = selection.start.saturating_sub(start).min(text.len());
            let hi = selection.end.saturating_sub(start).min(text.len());
            el.selection = Some(lo..hi);
            el.selection_multiline_context = selection.start < start || selection.end > block_end;
            el.line_select = is_blockwise_sel;
            el.line_select_t = ctx.block_sel_t;
        }

        // Caret
        if self.opts.caret.is_shown()
            && editor_focused
            && selection.is_empty()
            && (start..=block_end).contains(&selection.start)
        {
            el.caret = Some(selection.start - start);
            el.caret_row_end = self.at_row_end;
            el.caret_alpha = caret_alpha;
            el.block_caret = block_caret;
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

        // Hover tint on alternative span
        if let Some(hr) = hovered_alt
            && hr.end > start
            && hr.start < block_end
        {
            let lo = hr.start.saturating_sub(start).min(text.len());
            let hi = hr.end.saturating_sub(start).min(text.len());
            el.hover_tint = Some((lo..hi, hsla_hex_alpha(palette.hover, 0.11)));
        }

        // Alternative underlines + dots
        if show_alts {
            let word_line_color = hsla_hex_alpha(palette.accent, prefs::strength::WORD_LINE);
            let sentence_line_color =
                hsla_hex_alpha(palette.sentence_dot, prefs::strength::SENTENCE_LINE);
            for g in groups {
                if matches!(g.scope, Scope::Paragraph)
                    || g.range.end <= start
                    || g.range.start >= block_end
                {
                    continue;
                }
                let lo = g.range.start.saturating_sub(start).min(text.len());
                let hi = g.range.end.saturating_sub(start).min(text.len());
                let (line_color, dot_color) = match g.scope {
                    Scope::Word => (word_line_color, accent_hsla),
                    Scope::Sentence => (sentence_line_color, hsla_hex(palette.sentence_dot)),
                    Scope::Paragraph => continue,
                };
                el.alts.push(AltMark {
                    range: lo..hi,
                    scope: g.scope,
                    variants: g.variants,
                    active: g.active,
                    line_color,
                    dot_color,
                    ring_color: hsla_hex(palette.ring),
                });
            }
        }

        // Review highlights
        for (rr, is_active) in review_spans {
            if rr.end <= start || rr.start >= block_end {
                continue;
            }
            let lo = rr.start.saturating_sub(start).min(text.len());
            let hi = rr.end.saturating_sub(start).min(text.len());
            el.reviews.push(ReviewMark {
                range: lo..hi,
                wash: hsla_hex_alpha(palette.review, if *is_active { 0.26 } else { 0.14 }),
                line: hsla_hex_alpha(palette.review, if *is_active { 0.95 } else { 0.62 }),
            });
        }

        // Lab highlights
        if let EditorLabView::Active { suggestions } = &self.opts.lab {
            let lab_wash = hsla_hex_alpha(palette.lab, prefs::strength::LAB_WASH);
            let lab_col = hsla_hex(palette.lab);
            for sug in suggestions {
                if sug.range.end <= start || sug.range.start >= block_end {
                    continue;
                }
                let lo = sug.range.start.saturating_sub(start).min(text.len());
                let hi = sug.range.end.saturating_sub(start).min(text.len());
                el.lab_marks.push(LabMark {
                    range: lo..hi,
                    wash: lab_wash,
                    stroke: lab_col,
                    strikethrough: sug.replacement.is_empty(),
                });
            }
        }

        let has_para_alt = show_alts
            && block
                .group
                .as_deref()
                .is_some_and(|id| self.doc.groups().multi(Some(id)));
        let review_bar_state = review_spans
            .iter()
            .find(|(r, _)| r.start < block_end && start < r.end)
            .map(|(_, active)| *active);

        let mut row = div()
            .relative()
            .w_full()
            .pl(px(indent))
            .when(is_code, |d| d.bg(hsla_hex(palette.panel)).rounded(px(4.0)))
            .child(el);

        if is_quote {
            row = row.child(
                div()
                    .absolute()
                    .left(px(4.0))
                    .top(px(4.0))
                    .bottom(px(4.0))
                    .w(px(3.0))
                    .bg(hsla_hex(palette.edge)),
            );
        }
        if matches!(block.kind, LineKind::Bullet) {
            row = row.child(
                div()
                    .absolute()
                    .left(px(8.0))
                    .top(px(lh * 0.44))
                    .w(px(4.5))
                    .h(px(4.5))
                    .rounded(px(2.25))
                    .bg(hsla_hex(palette.dim_text)),
            );
        }
        if let LineKind::Numbered(n) = block.kind {
            row = row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .font_family(self.opts.prefs.font.clone())
                    .text_size(px(fs * 0.85))
                    .line_height(px(lh))
                    .text_color(hsla_hex(palette.dim_text))
                    .child(format!("{n}.")),
            );
        }
        if has_para_alt {
            row = row.child(
                div()
                    .absolute()
                    .left(px(-14.0))
                    .top(px(4.0))
                    .bottom(px(4.0))
                    .w(px(2.0))
                    .bg(hsla_hex(palette.paragraph_bar)),
            );
        }
        if let Some(is_active) = review_bar_state {
            row = row.child(
                div()
                    .absolute()
                    .left(px(-10.0))
                    .top(px(4.0))
                    .bottom(px(4.0))
                    .w(px(2.5))
                    .bg(hsla_hex_alpha(
                        palette.review,
                        if is_active { 0.94 } else { 0.58 },
                    )),
            );
        }

        row.into_any_element()
    }
}

impl Render for EditorView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cached_doc = self.ensure_doc_cache();
        let (doc_lines, doc_spans, groups) =
            (cached_doc.lines, cached_doc.spans, cached_doc.groups);
        self.cache.borrow_mut().clear();
        #[cfg(feature = "test-support")]
        {
            self.frame_blocks_shaped.set(0);
            self.frame_full_doc_scans = self.pending_doc_scans;
            self.pending_doc_scans = 0;
        }
        self.block_selection_geom.set(None);

        let now = cx.background_executor().now();
        let palette = chrome::palette_from_theme(self.opts.prefs.current_theme());
        let is_smoke = self.opts.render_mode.is_smoke_snapshot();
        let editor_focused = self.focus.is_focused(w) || is_smoke;
        if !is_smoke
            && editor_focused
            && self.opts.caret.is_shown()
            && self.doc.selection().is_empty()
        {
            match self.blink.next_wake(now) {
                None => {
                    self.blink_task = None;
                    w.request_animation_frame();
                }
                Some(wait) => {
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
                }
            }
        } else {
            self.blink_task = None;
        }
        let caret_alpha = self.compute_caret_alpha(editor_focused, now);
        let block_sel_t = self.sync_block_selection_anim(&doc_lines, now, w);
        let lab_scan_started = match self.opts.lab {
            EditorLabView::Scanning { started } => Some(started),
            EditorLabView::Closed | EditorLabView::Active { .. } => None,
        };
        if lab_scan_started.is_some() && !is_smoke {
            w.request_animation_frame();
        }

        let vw_total = f32::from(w.viewport_size().width);
        let vh_total = f32::from(w.viewport_size().height);
        let left_inset = self.opts.left_inset;
        let right_inset = self.opts.right_inset;
        let viewport_w = (vw_total - left_inset - right_inset).max(240.0);
        let available = (viewport_w - chrome::GUTTER_WIDTH * 2.0).max(32.0);
        let col_w = self.opts.prefs.column_width(available).max(32.0);
        let col_left = left_inset + ((viewport_w - col_w) * 0.5).max(chrome::GUTTER_WIDTH * 0.5);

        let top_pad = (vh_total * 0.18).max(80.0);
        let bottom_pad = (vh_total * 0.45).max(160.0);

        let doc_text = self.doc.text();
        let review_spans: Rc<Vec<(Range<usize>, bool)>> =
            Rc::new(if !self.opts.mode.is_read_only() {
                self.opts
                    .reviews
                    .iter()
                    .filter(|r| {
                        r.status == ReviewStatus::Open
                            || self.opts.active_review.as_deref() == Some(r.id.as_str())
                    })
                    .filter_map(|r| {
                        let quote = &r.anchor.as_ref()?.quote;
                        if quote.is_empty() {
                            return None;
                        }
                        let pos = doc_text.find(quote.as_str())?;
                        let active = self.opts.active_review.as_deref() == Some(r.id.as_str());
                        Some((pos..pos + quote.len(), active))
                    })
                    .collect()
            } else {
                Vec::new()
            });

        let selection = self.doc.selection();
        let active_panel_range: Option<Range<usize>> = if self.opts.panel_dim_t > 0.01 {
            self.opts
                .active_panel_vid
                .as_deref()
                .and_then(|vid| groups.iter().find(|g| g.id == vid))
                .or_else(|| {
                    groups.iter().find(|g| {
                        g.range.start <= selection.start && selection.start <= g.range.end
                    })
                })
                .map(|g| g.range.clone())
        } else {
            None
        };
        let hovered_alt: Option<Range<usize>> = if !self.opts.mode.is_read_only()
            && self.opts.marks.is_shown()
            && self.opts.panel_dim_t < 0.01
        {
            self.hover.and_then(|h| {
                groups
                    .iter()
                    .find(|g| {
                        !matches!(g.scope, Scope::Paragraph)
                            && g.range.start <= h
                            && h < g.range.end
                    })
                    .map(|g| g.range.clone())
            })
        } else {
            None
        };

        let key_ctx = match self.doc.vim_mode() {
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => "EditorVim",
            _ => "Editor",
        };

        let entity = cx.entity();
        let entity_for_list = entity.clone();
        let focus_for_ime = self.focus.clone();
        let block_count = self.block_spans.len().max(1);
        let review_spans_list = review_spans.clone();
        let doc_lines_list = doc_lines.clone();
        let doc_spans_list = doc_spans.clone();
        let groups_list = groups.clone();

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
                review_spans: &review_spans_list,
                active_panel_range: active_panel_range.as_ref(),
                hovered_alt: hovered_alt.as_ref(),
                caret_alpha,
                block_sel_t,
                editor_focused,
            };
            let row_el = entity_for_list.read(cx).build_block_element(bi, &row_ctx);
            div()
                .w_full()
                .pl(px(col_left))
                .child(div().w(px(col_w)).child(row_el))
                .into_any_element()
        })
        .size_full();

        let translucent = self.opts.prefs.translucent;

        div()
            .relative()
            .size_full()
            .cursor_text()
            .track_focus(&self.focus)
            .key_context(key_ctx)
            .on_key_down(cx.listener(Self::handle_key_down))
            // Focus-scoped GPUI actions (ONLY fire when EditorView has focus!).
            .on_action(cx.listener(|this, _: &k::MoveLeft, _, cx| {
                if this.try_hover_cycle(-1, cx) {
                    return;
                }
                let r = this.doc.selection();
                if !r.is_empty() {
                    this.go(r.start, false, false, cx);
                } else {
                    let i = this.caret_byte();
                    let left = this.doc.text()[..i]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(x, _)| x);
                    this.go(left, false, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &k::MoveRight, _, cx| {
                if this.try_hover_cycle(1, cx) {
                    return;
                }
                let r = this.doc.selection();
                if !r.is_empty() {
                    this.go(r.end, false, false, cx);
                } else {
                    let i = this.caret_byte();
                    let right = this.doc.text()[i..]
                        .chars()
                        .next()
                        .map_or(i, |c| i + c.len_utf8());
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
                let h = w.viewport_size().height * 0.75;
                this.list.scroll_by(h);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::PageDown, w, cx| {
                let h = w.viewport_size().height * 0.75;
                this.list.scroll_by(-h);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Backspace, _, cx| {
                this.doc.backspace();
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Delete, _, cx| {
                this.doc.delete_forward();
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
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Enter, _, cx| {
                this.doc.enter();
                this.blink.reset_at(cx.background_executor().now());
                this.sync_list_len();
                this.reveal_caret();
                cx.emit(EditorViewEvent::Edited);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::SelectAll, _, cx| {
                this.doc.select_all();
                this.anchor = Some(0);
                cx.emit(EditorViewEvent::SelectionChanged);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &k::Copy, _, cx| {
                let r = this.doc.selection();
                if !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.doc.text()[r].to_string(),
                    ));
                }
            }))
            .on_action(cx.listener(|this, _: &k::Cut, _, cx| {
                let r = this.doc.selection();
                if !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.doc.text()[r].to_string(),
                    ));
                    this.replace_selection(None, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &k::Paste, _, cx| {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    this.doc.paste(&clip);
                    this.blink.reset_at(cx.background_executor().now());
                    this.sync_list_len();
                    this.reveal_caret();
                    cx.emit(EditorViewEvent::Edited);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &k::Undo, _, cx| {
                if this.doc.undo() {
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
                            this.go(i, e.modifiers.shift, row_end, cx);
                            if !e.modifiers.shift {
                                this.anchor = Some(i);
                            }
                            this.drag = DragMode::Char;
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
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.stop_drag_autoscroll();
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
                    this.focus.focus(w, cx);
                    let (i, row_end) = this.hit_doc(e.position);
                    if this.doc.selection().is_empty() {
                        this.go(i, false, row_end, cx);
                    }
                    cx.emit(EditorViewEvent::ContextMenu {
                        position: e.position,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if e.dragging() {
                    this.drag_moved = true;
                    this.block_sel_anim
                        .set_settled_at(1.0, cx.background_executor().now());
                    this.update_drag_autoscroll(e.position, w, cx);
                    this.apply_drag_at(e.position, cx);
                } else {
                    let (i, _) = this.hit_doc(e.position);
                    if this.hover != Some(i) {
                        this.hover = Some(i);
                        cx.notify();
                    }
                }
            }))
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
                        if let Some(started) = lab_scan_started {
                            let progress = if is_smoke {
                                0.52
                            } else {
                                anim::scan_beam_progress(started, now)
                            };
                            let top = f32::from(b.origin.y) + 96.0;
                            let span = (f32::from(b.size.height) - 192.0).max(80.0);
                            paint_scan_beam(col_left, col_w, top + span * progress, palette.lab, w);
                        }
                        if !translucent {
                            paint_scroll_fade(b, palette.bg, w);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
