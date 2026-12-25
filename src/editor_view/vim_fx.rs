//! Vim GUI helpers: mode-first key chord routing, grapheme-safe offscreen layout fallback,
//! visual yank flash tween, and smooth half-page `Ctrl+D`/`Ctrl+U` scrolling.

use std::ops::Range;
use std::time::{Duration, Instant};

use editor::chars::graphemes;
use editor::{VimLayout, VimMode, VisualItem, VisualLine};
use gpui::{ClipboardItem, Context, KeyDownEvent, Keystroke, Window, px};

use super::selection::YankFlashPaint;
use super::text::LayoutCache;
use super::view::{CachedBlockSpan, CaretLead, EditorView, EditorViewEvent};
use crate::anim::Easing;
use crate::chrome::{ThemePalette, mix_hex};
use crate::prefs::Motion;

/// Visual yank highlight duration (`220 ms`, cubic ease-out).
pub const YANK_FLASH_DURATION: Duration = Duration::from_millis(220);
/// Peak fill opacity for the visual yank highlight (`0.34 -> 0.0`).
pub const YANK_FLASH_PEAK_ALPHA: f32 = 0.34;
/// Smooth half-page scroll duration for `Ctrl+D` / `Ctrl+U` (`160 ms`, cubic ease-out).
pub const SMOOTH_SCROLL_DURATION: Duration = Duration::from_millis(160);

/// Active visual yank highlight over the yanked byte range.
#[derive(Clone, Debug)]
pub(super) struct YankFlash {
    pub(super) range: Range<usize>,
    pub(super) linewise: bool,
    started: Instant,
    duration: Duration,
    frozen_alpha: Option<f32>,
}

impl YankFlash {
    pub(super) fn start(range: Range<usize>, linewise: bool, now: Instant) -> Self {
        Self {
            range,
            linewise,
            started: now,
            duration: YANK_FLASH_DURATION,
            frozen_alpha: None,
        }
    }

    pub(super) fn frozen(range: Range<usize>, linewise: bool, alpha: f32, now: Instant) -> Self {
        Self {
            range,
            linewise,
            started: now,
            duration: Duration::ZERO,
            frozen_alpha: Some(alpha.clamp(0.0, 1.0)),
        }
    }

    pub(super) fn alpha_at(&self, now: Instant) -> f32 {
        if let Some(a) = self.frozen_alpha {
            return a;
        }
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let dur = self.duration.as_secs_f32().max(1e-5);
        if elapsed >= dur {
            return 0.0;
        }
        let p = Easing::EaseOut.apply(elapsed / dur);
        (YANK_FLASH_PEAK_ALPHA * (1.0 - p)).clamp(0.0, 1.0)
    }

    pub(super) fn is_active_at(&self, now: Instant) -> bool {
        self.frozen_alpha.is_some_and(|a| a > 0.001)
            || (!self.duration.is_zero()
                && now.saturating_duration_since(self.started) < self.duration)
    }
}

/// Active smooth half-page viewport scroll animation (`Ctrl+D` / `Ctrl+U`).
#[derive(Clone, Copy, Debug)]
pub(super) struct SmoothScroll {
    start_y: f32,
    target_y: f32,
    started: Instant,
    duration: Duration,
}

impl SmoothScroll {
    pub(super) fn start(start_y: f32, target_y: f32, now: Instant) -> Self {
        Self {
            start_y,
            target_y: target_y.max(0.0),
            started: now,
            duration: SMOOTH_SCROLL_DURATION,
        }
    }

    pub(super) fn retarget(&self, cur_y: f32, delta_y: f32, now: Instant) -> Self {
        Self::start(cur_y, (self.target_y + delta_y).max(0.0), now)
    }

    /// Returns `(desired_scroll_y, still_animating)` at `now`.
    pub(super) fn sample_at(&self, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let dur = self.duration.as_secs_f32().max(1e-5);
        if elapsed >= dur {
            return (self.target_y, false);
        }
        let p = Easing::EaseOut.apply(elapsed / dur);
        (self.start_y + (self.target_y - self.start_y) * p, true)
    }

    pub(super) fn is_active_at(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < self.duration
    }
}

/// Vim layout adapter over [`LayoutCache`] with a grapheme-based fallback for offscreen blocks
/// so crossing out of the virtualized cache never collapses wrapped lines to column 0.
pub(super) struct CacheVimLayout<'a> {
    pub(super) cache: &'a LayoutCache,
    pub(super) blocks: &'a [CachedBlockSpan],
    pub(super) doc_text: &'a str,
    pub(super) half_page: usize,
    pub(super) wrapped_jk: bool,
    pub(super) char_width: f32,
    pub(super) col_width: f32,
}

impl CacheVimLayout<'_> {
    fn fallback_block_lines(&self, text: &str) -> Vec<VisualLine> {
        let segs = graphemes(text);
        if segs.is_empty() {
            return vec![VisualLine::default()];
        }
        let cw = self.char_width.max(4.0);
        let max_cols = ((self.col_width / cw).floor() as usize).max(1);
        let mut out: Vec<VisualLine> = Vec::new();
        let mut items: Vec<VisualItem> = Vec::new();
        for g in segs {
            if items.len() >= max_cols {
                out.push(VisualLine { left: 0.0, items });
                items = Vec::new();
            }
            let col = items.len();
            items.push(VisualItem {
                offset: g.start,
                left: col as f32 * cw,
                width: cw,
            });
        }
        if !items.is_empty() {
            out.push(VisualLine { left: 0.0, items });
        }
        out
    }
}

impl VimLayout for CacheVimLayout<'_> {
    fn block_lines(&mut self, block: usize) -> Vec<VisualLine> {
        let Some(span) = self.blocks.get(block) else {
            return Vec::new();
        };
        let text = &self.doc_text[span.start..span.end];
        let map = self.cache.borrow();
        let Some(block_layout) = map.get(&block) else {
            return self.fallback_block_lines(text);
        };
        let layout = match block_layout {
            super::text::BlockLayout::TableRow(tr) => {
                return tr.visual_lines_for_vim(text, self.char_width);
            }
            super::text::BlockLayout::Text(t) => t,
        };
        let sorted = layout.rows.is_sorted_by_key(|r| r.range.end);
        let position_for = |index| {
            if sorted {
                layout.position_for_sorted(index)
            } else {
                layout.position_for(index)
            }
        };
        let mut out = Vec::new();
        for r in layout.rows.iter() {
            let mut items = Vec::new();
            let slice_start = r.range.start.min(text.len());
            let slice_end = r.range.end.min(text.len());
            if slice_start <= slice_end {
                for g in graphemes(&text[slice_start..slice_end]) {
                    let byte_offset = slice_start + g.start;
                    let next_b = (slice_start + g.end).min(slice_end);
                    let p0 = position_for(byte_offset);
                    let p1 = position_for(next_b);
                    let left = f32::from(p0.x - layout.bounds.left());
                    let width = if (f32::from(p1.y) - f32::from(p0.y)).abs() < 2.0 {
                        f32::from(p1.x - p0.x).max(1.0)
                    } else {
                        self.char_width
                    };
                    items.push(VisualItem {
                        offset: byte_offset,
                        left,
                        width,
                    });
                }
            }
            let left = items.first().map_or(0.0, |it| it.left);
            out.push(VisualLine { left, items });
        }
        out
    }

    fn half_page_lines(&self) -> usize {
        self.half_page.max(1)
    }

    fn wrapped_jk(&self) -> bool {
        self.wrapped_jk
    }
}

/// Converts a GPUI [`Keystroke`] into the chord string expected by `editor::Editor::key`.
pub(crate) fn keystroke_to_vim_chord(ks: &Keystroke) -> String {
    let m = ks.modifiers;
    let special = match ks.key.as_str() {
        "enter" => Some("Enter"),
        "escape" => Some("Escape"),
        "tab" => Some("Tab"),
        "space" => Some("Space"),
        "backspace" => Some("Backspace"),
        "delete" => Some("Delete"),
        "up" => Some("Up"),
        "down" => Some("Down"),
        "left" => Some("Left"),
        "right" => Some("Right"),
        "home" => Some("Home"),
        "end" => Some("End"),
        _ => None,
    };
    let key = special.unwrap_or(ks.key.as_str());
    if !m.control && !m.platform && !m.alt {
        if let Some(sp) = special {
            return if m.shift {
                format!("Shift+{sp}")
            } else {
                sp.to_string()
            };
        }
        if let Some(ch) = ks
            .key_char
            .as_deref()
            .filter(|s| s.chars().count() == 1 && !s.chars().next().is_some_and(char::is_control))
        {
            return ch.to_string();
        }
        if m.shift && key.chars().count() == 1 {
            return key.to_uppercase();
        }
        if m.shift {
            return format!("Shift+{key}");
        }
        return key.to_string();
    }
    let mut parts: Vec<&str> = Vec::new();
    if m.control {
        parts.push("Ctrl");
    }
    if m.platform {
        parts.push("Cmd");
    }
    if m.alt {
        parts.push("Alt");
    }
    if m.shift {
        parts.push("Shift");
    }
    parts.push(key);
    parts.join("+")
}

/// Returns `Some(true)` for `Ctrl+D` (down), `Some(false)` for `Ctrl+U` (up).
pub(super) fn half_page_scroll_dir(ks: &Keystroke) -> Option<bool> {
    let m = ks.modifiers;
    if m.control && !m.shift && !m.platform && !m.alt {
        match ks.key.as_str() {
            "d" => Some(true),
            "u" => Some(false),
            _ => None,
        }
    } else {
        None
    }
}

impl EditorView {
    pub fn is_yank_flash_animating(&self, now: Instant) -> bool {
        !self.opts.render_mode.is_smoke_snapshot()
            && self
                .yank_flash
                .as_ref()
                .is_some_and(|f| f.is_active_at(now))
    }

    pub fn is_smooth_scroll_animating(&self, now: Instant) -> bool {
        !self.opts.render_mode.is_smoke_snapshot()
            && self
                .smooth_scroll
                .as_ref()
                .is_some_and(|s| s.is_active_at(now))
    }

    pub(super) fn trigger_yank_flash(
        &mut self,
        range: Range<usize>,
        linewise: bool,
        cx: &mut Context<Self>,
    ) {
        if range.is_empty() && !linewise {
            return;
        }
        if self.opts.prefs.motion == Motion::Reduced || self.opts.render_mode.is_smoke_snapshot() {
            self.yank_flash = None;
            return;
        }
        let now = cx.background_executor().now();
        self.yank_flash = Some(YankFlash::start(range, linewise, now));
        cx.notify();
    }

    /// Freezes a mid-flash visual yank highlight for deterministic `--smoke` captures.
    pub fn set_smoke_yank_flash(
        &mut self,
        range: Range<usize>,
        linewise: bool,
        alpha: f32,
        now: Instant,
    ) {
        self.yank_flash = Some(YankFlash::frozen(range, linewise, alpha, now));
    }

    pub(super) fn cancel_smooth_scroll(&mut self) {
        self.smooth_scroll = None;
    }

    pub(super) fn start_half_page_scroll(
        &mut self,
        down: bool,
        count: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vh = {
            let h = f32::from(self.list.viewport_bounds().size.height);
            if h > 1.0 {
                h
            } else {
                f32::from(w.viewport_size().height)
            }
        };
        let delta = (vh * 0.5) * (count.max(1) as f32) * if down { 1.0 } else { -1.0 };
        let cur_y = self.scroll_y();
        if self.opts.prefs.motion == Motion::Reduced || self.opts.render_mode.is_smoke_snapshot() {
            self.smooth_scroll = None;
            let target_y = (cur_y + delta).max(0.0);
            let step = target_y - cur_y;
            if step.abs() >= 0.5 {
                let measured_y = -f32::from(self.list.scroll_px_offset_for_scrollbar().y);
                if (cur_y - measured_y).abs() > 0.5 {
                    self.list.scroll_to_estimated_offset(px(target_y));
                } else {
                    self.list.scroll_by(px(step));
                }
            }
            self.reveal_caret();
            return;
        }
        let now = cx.background_executor().now();
        let next = match self.smooth_scroll {
            Some(existing) if existing.is_active_at(now) => existing.retarget(cur_y, delta, now),
            _ => SmoothScroll::start(cur_y, (cur_y + delta).max(0.0), now),
        };
        let (target_preview, _) = next.sample_at(now + SMOOTH_SCROLL_DURATION);
        if (target_preview - cur_y).abs() < 0.5 {
            self.smooth_scroll = None;
            self.reveal_caret();
            return;
        }
        self.pending_reveal = false;
        self.smooth_scroll = Some(next);
        cx.notify();
    }

    pub(super) fn step_smooth_scroll(&mut self, now: Instant, w: &mut Window) {
        let Some(ss) = self.smooth_scroll else {
            return;
        };
        if self.opts.render_mode.is_smoke_snapshot() {
            self.smooth_scroll = None;
            return;
        }
        let (desired_y, still_active) = ss.sample_at(now);
        let cur_y = self.scroll_y();
        let step = desired_y - cur_y;
        if step.abs() >= 0.25 {
            let measured_y = -f32::from(self.list.scroll_px_offset_for_scrollbar().y);
            if (cur_y - measured_y).abs() > 0.5 {
                self.list.scroll_to_estimated_offset(px(desired_y));
            } else {
                self.list.scroll_by(px(step));
            }
        }
        if still_active {
            w.request_animation_frame();
        } else {
            self.smooth_scroll = None;
            self.pending_reveal = true;
            w.request_animation_frame();
        }
    }

    pub(super) fn sample_yank_flash(
        &mut self,
        palette: &ThemePalette,
        is_smoke: bool,
        now: Instant,
        w: &mut Window,
    ) -> Option<YankFlashPaint> {
        let flash = self.yank_flash.as_ref()?;
        let alpha = flash.alpha_at(now);
        if alpha <= 0.002 {
            self.yank_flash = None;
            return None;
        }
        if !is_smoke && flash.is_active_at(now) {
            w.request_animation_frame();
        }
        Some(YankFlashPaint {
            range: flash.range.clone(),
            linewise: flash.linewise,
            alpha,
            flash_hex: mix_hex(palette.accent, palette.review, 0.30),
        })
    }

    /// Performs a backward delete and refreshes inline predictive text.
    pub(super) fn perform_backspace(&mut self, cx: &mut Context<Self>) {
        self.doc.backspace();
        self.finish_edit(true, cx);
    }

    /// Common post-edit state reset shared by keyboard delete/enter actions.
    pub(crate) fn perform_undo(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.doc.undo() {
            return false;
        }
        self.dismiss_prediction();
        self.anchor = None;
        self.at_row_end = false;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.reveal_caret();
        cx.notify();
        true
    }

    pub(crate) fn perform_redo(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.doc.redo() {
            return false;
        }
        self.dismiss_prediction();
        self.anchor = None;
        self.at_row_end = false;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.reveal_caret();
        cx.notify();
        true
    }

    pub(super) fn finish_edit(&mut self, refresh_prediction: bool, cx: &mut Context<Self>) {
        self.anchor = None;
        self.at_row_end = false;
        self.caret_lead = CaretLead::PointerOrTyping;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        if refresh_prediction {
            self.on_backspace_prediction(cx);
        } else {
            self.dismiss_prediction();
        }
        self.reveal_caret();
        cx.emit(EditorViewEvent::Edited);
        cx.notify();
    }

    pub(super) fn handle_key_down(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vim_mode = self.doc.vim_mode();
        let vim = crate::input_router::VimInput {
            mode: vim_mode,
            pending: false,
        };
        let chord = crate::keystroke_to_chord(&e.keystroke);
        // Vim's Ctrl+W beats the Close it stands for on Linux.
        let vim_word_delete = vim_mode == VimMode::Insert
            && !crate::platform::MACOS
            && chord.as_deref() == Some("Ctrl+W");
        let command = if vim_word_delete {
            None
        } else if self.opts.overflow_drawer.is_visible() {
            crate::window_input::command_for_scope(&self.opts.prefs, &chord, "overflow")
        } else {
            crate::window_input::command_for(&self.opts.prefs, &chord)
        };
        match crate::input_router::InputRouter::editor(
            (&e.keystroke).into(),
            vim,
            self.marked.is_some(),
            self.has_inline_prediction(),
            self.doc.in_table(),
            self.opts.overflow_drawer,
            command,
        ) {
            crate::input_router::InputDecision::Prediction(key) => {
                if self.handle_prediction_key(key, cx) {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }
            crate::input_router::InputDecision::InsertTab => {
                self.dismiss_prediction();
                self.hover = None;
                self.hovered_link = None;
                self.replace_selection(None, "\t", cx);
                w.prevent_default();
                cx.stop_propagation();
            }
            crate::input_router::InputDecision::TableTab(dir) => {
                self.dismiss_prediction();
                self.hover = None;
                self.hovered_link = None;
                let rev_before = self.doc.doc_revision();
                if self.doc.table_tab(!dir.forward()) {
                    if self.doc.doc_revision() != rev_before {
                        self.finish_edit(false, cx);
                    } else {
                        self.anchor = None;
                        self.at_row_end = false;
                        self.caret_lead = CaretLead::KeyboardNav;
                        self.blink.reset_at(cx.background_executor().now());
                        self.reveal_caret();
                        cx.emit(EditorViewEvent::SelectionChanged);
                        cx.notify();
                    }
                }
                w.prevent_default();
                cx.stop_propagation();
            }
            crate::input_router::InputDecision::Consume => {
                w.prevent_default();
                cx.stop_propagation();
            }
            crate::input_router::InputDecision::Command(command) => {
                let command = command.to_owned();
                self.dismiss_prediction();
                self.hover = None;
                self.hovered_link = None;
                cx.emit(EditorViewEvent::InvokeCommand(command));
                w.prevent_default();
                cx.stop_propagation();
            }
            crate::input_router::InputDecision::Vim => {
                self.dismiss_prediction();
                let vim_chord = keystroke_to_vim_chord(&e.keystroke);
                let half_page_dir = (vim_mode != VimMode::Insert)
                    .then(|| half_page_scroll_dir(&e.keystroke))
                    .flatten();
                let scroll_count = half_page_dir.map(|_| self.doc.vim_count().unwrap_or(1));
                let half_page = (f32::from(w.viewport_size().height) * 0.5
                    / self.opts.prefs.line_height().max(12.0))
                .round()
                .max(1.0) as usize;
                let vw = f32::from(w.viewport_size().width);
                let col_width = self
                    .opts
                    .prefs
                    .column_width((vw - crate::chrome::GUTTER_WIDTH * 2.0).max(32.0))
                    .max(32.0);
                let doc_text = self.doc.text().to_string();
                let spans = self.block_spans.clone();
                let mut layout = CacheVimLayout {
                    cache: &self.cache,
                    blocks: &spans,
                    doc_text: &doc_text,
                    half_page,
                    wrapped_jk: self.opts.prefs.vim_wrapped_lines,
                    char_width: self.opts.prefs.font_size * 0.6,
                    col_width,
                };
                let rev_before = self.doc.doc_revision();
                let handled = self.doc.key_with_layout(&vim_chord, &mut layout);
                if !handled {
                    // Never swallow unhandled Cmd+* chords (Cmd+C, Cmd+H, etc.).
                    return;
                }
                self.anchor = None;
                self.at_row_end = false;
                let edited = self.doc.doc_revision() != rev_before;
                if let Some(cycle) = self.doc.take_last_cycle() {
                    self.caret_lead = CaretLead::KeyboardNav;
                    cx.emit(EditorViewEvent::CycleTone {
                        vid: cycle.vid,
                        from: cycle.from,
                        to: cycle.to,
                    });
                }
                if edited {
                    self.sync_list_len();
                    cx.emit(EditorViewEvent::Edited);
                } else {
                    cx.emit(EditorViewEvent::SelectionChanged);
                }
                if let Some(yank) = self.doc.take_last_yank() {
                    cx.write_to_clipboard(ClipboardItem::new_string(yank.text));
                    self.trigger_yank_flash(yank.range, yank.linewise, cx);
                }
                if let Some(href) = self.doc.take_open_link() {
                    cx.emit(EditorViewEvent::OpenLink(href));
                }
                if let Some(down) = half_page_dir {
                    self.start_half_page_scroll(down, scroll_count.unwrap_or(1), w, cx);
                } else {
                    self.cancel_smooth_scroll();
                    self.reveal_caret();
                }
                self.blink.reset_at(cx.background_executor().now());
                self.hover = None;
                self.hovered_link = None;
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
            crate::input_router::InputDecision::Pass => {
                // Standard macOS/Emacs/Vim-Insert Ctrl+H backward delete when unbound by user shortcuts.
                let m = e.keystroke.modifiers;
                if self.marked.is_none()
                    && !matches!(
                        vim_mode,
                        VimMode::Normal | VimMode::Visual | VimMode::VisualLine
                    )
                    && m.control
                    && !m.platform
                    && !m.alt
                    && !m.shift
                    && e.keystroke.key == "h"
                {
                    self.perform_backspace(cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }
}
