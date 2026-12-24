//! Vim-capable multiline scratchpad editor entity for the Overflow sidebar.
//!
//! Backed directly by [`editor::Editor`] so Overflow supports Thoughtbox's full Vim mode
//! (Normal / Insert / Visual / VisualLine, motions, operators, counts, `wrapped_jk`, `u`/`Ctrl+R`,
//! concentric block caret + inline selection pills) while honoring smart `Esc` dismissal and
//! live-updating the main-page Overflow landing preview on every cursor/selection change.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use editor::chars::graphemes;
use editor::{Editor, Line, VimLayout, VimMode, VisualItem, VisualLine};
use gpui::*;

use crate::anim::CaretBlink;
use crate::chrome::ThemePalette;
use crate::editor_view::keystroke_to_vim_chord;
use crate::editor_view::text::{LayoutCache, RichTextElement, TextSpec};
use crate::input_router::{InputRouter, OverflowEscAction, VimInput};
use crate::prefs::Prefs;
use crate::text_field::{self as tf, clamp_range, from16, to16};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverflowEditorEvent {
    Changed(String),
    SelectionChanged,
    FocusChanged,
    CloseDrawer,
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragMode {
    None,
    Char,
    Word(usize, usize),
    Line(usize, usize),
}

struct OverflowVimLayout<'a> {
    cache: &'a LayoutCache,
    lines: &'a [Line],
    doc_text: &'a str,
    half_page: usize,
    wrapped_jk: bool,
    char_width: f32,
    col_width: f32,
}

impl OverflowVimLayout<'_> {
    fn fallback_block_lines(&self, text: &str) -> Vec<VisualLine> {
        let segs = graphemes(text);
        if segs.is_empty() {
            return vec![VisualLine::default()];
        }
        let cw = self.char_width.max(4.0);
        let max_cols = ((self.col_width / cw).floor() as usize).max(1);
        let mut out = Vec::new();
        let mut items = Vec::new();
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

impl VimLayout for OverflowVimLayout<'_> {
    fn block_lines(&mut self, block: usize) -> Vec<VisualLine> {
        let Some(line) = self.lines.get(block) else {
            return Vec::new();
        };
        let span = line.range.clone();
        let text = &self.doc_text[span.clone()];
        let map = self.cache.borrow();
        let Some(layout) = map.get(&0).and_then(|b| b.as_text()) else {
            return self.fallback_block_lines(text);
        };
        let mut out = Vec::new();
        for r in layout.rows.iter() {
            let belongs = if span.is_empty() {
                r.range.start == span.start && r.range.end == span.start
            } else {
                r.range.start >= span.start && r.range.end <= span.end && !r.range.is_empty()
            };
            if !belongs {
                continue;
            }
            let mut items = Vec::new();
            let slice_start = r.range.start.clamp(span.start, span.end);
            let slice_end = r.range.end.clamp(span.start, span.end);
            if slice_start <= slice_end {
                for g in graphemes(&self.doc_text[slice_start..slice_end]) {
                    let abs = slice_start + g.start;
                    let next_abs = (slice_start + g.end).min(slice_end);
                    let p0 = layout.position_for(abs);
                    let p1 = layout.position_for(next_abs);
                    let left = f32::from(p0.x - layout.bounds.left());
                    let width = if (f32::from(p1.y) - f32::from(p0.y)).abs() < 2.0 {
                        f32::from(p1.x - p0.x).max(1.0)
                    } else {
                        self.char_width
                    };
                    items.push(VisualItem {
                        offset: abs - span.start,
                        left,
                        width,
                    });
                }
            }
            let left = items.first().map_or(0.0, |it| it.left);
            out.push(VisualLine { left, items });
        }
        if out.is_empty() {
            self.fallback_block_lines(text)
        } else {
            out
        }
    }

    fn half_page_lines(&self) -> usize {
        self.half_page.max(1)
    }

    fn wrapped_jk(&self) -> bool {
        self.wrapped_jk
    }
}

pub struct OverflowEditor {
    focus: FocusHandle,
    doc: Editor,
    vim_wrapped_lines: bool,
    anchor: Option<usize>,
    at_row_end: bool,
    marked: Option<Range<usize>>,
    spec: TextSpec,
    cache: LayoutCache,
    drag: DragMode,
    blink: CaretBlink,
    blink_enabled: bool,
    blink_task: Option<Task<()>>,
    was_focused: bool,
    smoke_focused: bool,
    remembered_cursor: Option<editor::Pos>,
}

impl EventEmitter<OverflowEditorEvent> for OverflowEditor {}

impl OverflowEditor {
    pub fn new(
        prefs: &Prefs,
        palette: &ThemePalette,
        initial_text: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let scale = if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
            prefs.ui_scale
        } else {
            1.0
        };
        let mut doc = Editor::new(initial_text);
        doc.set_auto_lists(false);
        doc.set_vim(prefs.vim_mode);
        doc.restore_cursor_pos(editor::Pos::new(0, 0), true);
        let mut spec = TextSpec::from_palette(
            palette,
            crate::prefs::resolve_font_family(&prefs.font),
            15.0 * scale,
            22.0 * scale,
        );
        spec.wrap = true;
        spec.caret_color = palette.accent_hsla();
        Self {
            focus: cx.focus_handle().tab_stop(true),
            doc,
            vim_wrapped_lines: prefs.vim_wrapped_lines,
            anchor: None,
            at_row_end: false,
            marked: None,
            spec,
            cache: Rc::new(RefCell::new(HashMap::new())),
            drag: DragMode::None,
            blink: CaretBlink::new_at(cx.background_executor().now()),
            blink_enabled: prefs.blink_caret,
            blink_task: None,
            was_focused: false,
            smoke_focused: false,
            remembered_cursor: None,
        }
    }

    pub fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w) || self.smoke_focused
    }

    pub fn text(&self) -> &str {
        self.doc.text()
    }

    pub fn selection(&self) -> Range<usize> {
        self.doc.selection()
    }

    pub fn vim_mode(&self) -> VimMode {
        self.doc.vim_mode()
    }

    pub fn vim_pending(&self) -> String {
        self.doc.vim_pending()
    }

    fn current_cursor_pos(&self) -> editor::Pos {
        if self.is_block_caret() {
            self.doc.cursor_pos()
        } else {
            self.doc.pos_for_byte(self.caret_byte())
        }
    }

    pub fn remember_cursor(&mut self) {
        self.remembered_cursor = Some(self.current_cursor_pos());
    }

    /// Focuses Overflow on open: starts at block 0, col 0 on first open, or restores the
    /// remembered `(block, offset)` clamped to current bounds, clears any stale selection,
    /// and resets Vim mode cleanly to Normal when Vim mode is enabled.
    pub fn focus_for_open(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.remembered_cursor.unwrap_or(editor::Pos::new(0, 0));
        self.doc.restore_cursor_pos(target, true);
        self.remembered_cursor = Some(self.doc.cursor_pos());
        self.anchor = None;
        self.at_row_end = false;
        self.marked = None;
        self.focus.focus(w, cx);
        self.blink.reset_at(cx.background_executor().now());
        cx.emit(OverflowEditorEvent::FocusChanged);
        cx.emit(OverflowEditorEvent::SelectionChanged);
        cx.notify();
    }

    pub fn focus_keep_cursor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(w) {
            self.focus.focus(w, cx);
            self.blink.reset_at(cx.background_executor().now());
            cx.emit(OverflowEditorEvent::FocusChanged);
            cx.notify();
        }
    }

    pub fn apply_style_and_prefs(
        &mut self,
        prefs: &Prefs,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) {
        let scale = if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
            prefs.ui_scale
        } else {
            1.0
        };
        let mut spec = TextSpec::from_palette(
            palette,
            crate::prefs::resolve_font_family(&prefs.font),
            15.0 * scale,
            22.0 * scale,
        );
        spec.wrap = true;
        spec.color = palette.text_hsla();
        spec.caret_color = palette.accent_hsla();
        self.spec = spec;
        self.vim_wrapped_lines = prefs.vim_wrapped_lines;
        if self.blink_enabled != prefs.blink_caret {
            self.blink_enabled = prefs.blink_caret;
            self.blink.reset_at(cx.background_executor().now());
            self.blink_task = None;
        }
        let was_vim = self.doc.vim_mode() != VimMode::Off;
        if was_vim != prefs.vim_mode {
            self.doc.set_vim(prefs.vim_mode);
            self.anchor = None;
            self.at_row_end = false;
            self.blink.reset_at(cx.background_executor().now());
            cx.emit(OverflowEditorEvent::SelectionChanged);
            cx.notify();
        }
    }

    pub fn set_external_text(&mut self, next: String, cx: &mut Context<Self>) {
        let was_vim = self.doc.vim_mode() != VimMode::Off;
        let target = self.remembered_cursor.unwrap_or(editor::Pos::new(0, 0));
        let mut doc = Editor::new(next);
        doc.set_auto_lists(false);
        if was_vim {
            doc.set_vim(true);
        }
        doc.restore_cursor_pos(target, was_vim);
        self.doc = doc;
        self.anchor = None;
        self.at_row_end = false;
        self.marked = None;
        cx.notify();
    }

    /// Deterministic smoke helper: focus Overflow and optionally set selection/Visual state.
    pub fn set_smoke_focus(
        &mut self,
        focused: bool,
        selection: Option<Range<usize>>,
        visual_line: bool,
        cx: &mut Context<Self>,
    ) {
        self.smoke_focused = focused;
        if let Some(sel) = selection {
            let clamped = clamp_range(self.doc.text(), sel);
            self.doc.select(clamped);
            if visual_line && self.doc.vim_mode() != VimMode::Off {
                self.doc.exit_vim_visual();
                let lines = self.doc.lines();
                let doc_text = self.doc.text().to_string();
                let mut layout = OverflowVimLayout {
                    cache: &self.cache,
                    lines: &lines,
                    doc_text: &doc_text,
                    half_page: 10,
                    wrapped_jk: self.vim_wrapped_lines,
                    char_width: self.spec.size * 0.6,
                    col_width: 236.0,
                };
                self.doc.key_with_layout("V", &mut layout);
            }
            self.remember_cursor();
        }
        cx.notify();
    }

    pub fn caret_paint_y(&self) -> Option<(usize, f32, f32)> {
        let cache = self.cache.borrow();
        let layout = cache.get(&0)?;
        let c = self.caret_byte();
        let p = if !self.is_block_caret() && self.at_row_end {
            layout.position_at_row_end(c)
        } else {
            layout.position_for(c)
        };
        Some((c, f32::from(p.y), f32::from(layout.line_height())))
    }

    fn is_block_caret(&self) -> bool {
        matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        )
    }

    fn caret_byte(&self) -> usize {
        if self.is_block_caret() {
            return self.doc.vim_cursor();
        }
        let r = self.doc.selection();
        if self.anchor == Some(r.end) && !r.is_empty() {
            r.start
        } else if self.anchor == Some(r.start) && !r.is_empty() {
            r.end
        } else {
            self.doc.caret()
        }
    }

    fn set_cursor(&mut self, at: usize, extend: bool, row_end: bool, cx: &mut Context<Self>) {
        let i = self
            .doc
            .text()
            .floor_char_boundary(at.min(self.doc.text().len()));
        let a = if extend {
            *self.anchor.get_or_insert(self.doc.selection().start)
        } else {
            self.anchor = None;
            i
        };
        self.at_row_end = row_end;
        self.doc.select(a.min(i)..a.max(i));
        self.remember_cursor();
        self.blink.reset_at(cx.background_executor().now());
        cx.emit(OverflowEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn caret_for_point(&self, p: Point<Pixels>) -> (usize, bool) {
        let cache = self.cache.borrow();
        let Some(layout) = cache.get(&0) else {
            return (0, false);
        };
        let (ix, end) = layout.caret_for(p);
        (
            self.doc
                .text()
                .floor_char_boundary(ix.min(self.doc.text().len())),
            end,
        )
    }

    fn vertical_move(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let next = {
            let cache = self.cache.borrow();
            cache.get(&0).and_then(|b| b.as_text()).and_then(|layout| {
                let c = self.caret_byte();
                let ri = layout.row_index_for_caret(c, !self.is_block_caret() && self.at_row_end);
                let target_ri = if down { ri + 1 } else { ri.checked_sub(1)? };
                if target_ri >= layout.rows.len() {
                    return None;
                }
                let cur_p = if !self.is_block_caret() && self.at_row_end {
                    layout.position_at_row_end(c)
                } else {
                    layout.position_for(c)
                };
                Some(layout.caret_in_row(target_ri, cur_p.x))
            })
        };
        if let Some((ix, end)) = next {
            self.set_cursor(ix, extend, end, cx);
        }
    }

    fn finish_edit(&mut self, cx: &mut Context<Self>) {
        self.anchor = None;
        self.at_row_end = false;
        self.remember_cursor();
        self.blink.reset_at(cx.background_executor().now());
        cx.emit(OverflowEditorEvent::Changed(self.doc.text().to_string()));
        cx.emit(OverflowEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn run_vim_chord(&mut self, chord: &str, w: &Window) -> (bool, bool) {
        let half_page = (f32::from(w.viewport_size().height) * 0.35
            / self.spec.line_height.max(12.0))
        .round()
        .max(1.0) as usize;
        let col_width = self
            .cache
            .borrow()
            .get(&0)
            .map_or(236.0, |l| f32::from(l.bounds().size.width).max(32.0));
        let lines = self.doc.lines();
        let doc_text = self.doc.text().to_string();
        let mut layout = OverflowVimLayout {
            cache: &self.cache,
            lines: &lines,
            doc_text: &doc_text,
            half_page,
            wrapped_jk: self.vim_wrapped_lines,
            char_width: self.spec.size * 0.6,
            col_width,
        };
        let rev_before = self.doc.doc_revision();
        let handled = self.doc.key_with_layout(chord, &mut layout);
        let edited = self.doc.doc_revision() != rev_before;
        (handled, edited)
    }

    fn handle_escape(&mut self, w: &Window, cx: &mut Context<Self>) {
        let vim = VimInput {
            mode: self.doc.vim_mode(),
            pending: !self.doc.vim_pending().is_empty(),
        };
        match InputRouter::overflow_escape(vim, !self.doc.selection().is_empty()) {
            OverflowEscAction::VimEscape => {
                let (_, edited) = self.run_vim_chord("Escape", w);
                self.anchor = None;
                self.at_row_end = false;
                self.remember_cursor();
                self.blink.reset_at(cx.background_executor().now());
                if edited {
                    cx.emit(OverflowEditorEvent::Changed(self.doc.text().to_string()));
                }
                cx.emit(OverflowEditorEvent::SelectionChanged);
                cx.notify();
            }
            OverflowEscAction::ClearSelection => {
                let c = self.caret_byte();
                self.set_cursor(c, false, false, cx);
            }
            OverflowEscAction::CloseDrawer => {
                cx.emit(OverflowEditorEvent::CloseDrawer);
            }
        }
    }

    fn handle_key_down(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let ks = &e.keystroke;
        let m = ks.modifiers;
        let plain = !m.platform && !m.control && !m.alt && !m.shift;
        let ctrl_only = m.control && !m.platform && !m.alt && !m.shift;
        let cmd_only = m.platform && !m.control && !m.alt && !m.shift;

        // 1. Smart Esc cascade for Overflow (Vim mode ON vs OFF).
        if plain && ks.key == "escape" {
            self.handle_escape(w, cx);
            w.prevent_default();
            cx.stop_propagation();
            return;
        }

        let vim_mode = self.doc.vim_mode();
        let modal = matches!(
            vim_mode,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        );

        // 2. Standard Cmd clipboard/select/undo shortcuts when in modal Vim context ("OverflowVim").
        if modal && crate::platform_input::primary_held(&m) && !m.alt {
            match (m.shift, ks.key.as_str()) {
                (false, "a") => {
                    self.doc.select_all();
                    self.anchor = Some(0);
                    cx.emit(OverflowEditorEvent::SelectionChanged);
                    cx.notify();
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                (false, "c") => {
                    let sel = self.doc.selection();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.doc.text()[sel].to_string(),
                        ));
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                (false, "z") => {
                    cx.emit(OverflowEditorEvent::Undo);
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                (true, "z") => {
                    cx.emit(OverflowEditorEvent::Redo);
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }

        // 3. Full Vim mode dispatch (Normal / Visual / VisualLine + Insert Ctrl+[/Ctrl+W).
        let is_vim_key = modal
            || (vim_mode == VimMode::Insert && ctrl_only && matches!(ks.key.as_str(), "[" | "w"));
        if is_vim_key {
            // In Normal mode with empty pending, `u` / `Ctrl+R` undo/redo locally first, then
            // fall back to shared document history so `u` after `stash` restores seamlessly.
            if vim_mode == VimMode::Normal
                && self.doc.vim_pending().is_empty()
                && ((plain && ks.key == "u") || (ctrl_only && ks.key == "r"))
            {
                let chord = if plain { "u" } else { "Ctrl+r" };
                let (_, edited) = self.run_vim_chord(chord, w);
                if edited {
                    self.finish_edit(cx);
                } else if plain {
                    cx.emit(OverflowEditorEvent::Undo);
                } else {
                    cx.emit(OverflowEditorEvent::Redo);
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            if cmd_only {
                return;
            }
            let vim_chord = keystroke_to_vim_chord(ks);
            let (handled, edited) = self.run_vim_chord(&vim_chord, w);
            if !handled {
                return;
            }
            self.anchor = None;
            self.at_row_end = false;
            self.remember_cursor();
            if let Some(yank) = self.doc.take_last_yank() {
                cx.write_to_clipboard(ClipboardItem::new_string(yank.text));
            }
            if edited {
                cx.emit(OverflowEditorEvent::Changed(self.doc.text().to_string()));
            }
            cx.emit(OverflowEditorEvent::SelectionChanged);
            self.blink.reset_at(cx.background_executor().now());
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // 4. Non-modal / Insert Ctrl+H backward delete.
        if ctrl_only && ks.key == "h" {
            self.doc.backspace();
            self.finish_edit(cx);
            w.prevent_default();
            cx.stop_propagation();
        }
    }
}

impl EntityInputHandler for OverflowEditor {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.doc.text();
        let br = clamp_range(s, from16(s, r));
        *actual = Some(to16(s, br.clone()));
        Some(s[br].to_owned())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.doc.text().encode_utf16().count())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let sel = self.doc.selection();
        Some(UTF16Selection {
            range: to16(self.doc.text(), sel.clone()),
            reversed: self.anchor == Some(sel.end) && !sel.is_empty(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| to16(self.doc.text(), r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        if self.doc.composition_cancel() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_block_caret() {
            return;
        }
        let cleaned = s.replace("\r\n", "\n").replace('\r', "\n");
        if self.doc.composition_range().is_some() {
            let br = r.map(|ur| from16(self.doc.text(), ur));
            let changed = self.doc.composition_commit(br, &cleaned);
            self.marked = None;
            if changed {
                self.finish_edit(cx);
            } else {
                cx.notify();
            }
            return;
        }
        let marked = self.marked.take();
        if let Some(target) = r.map(|ur| from16(self.doc.text(), ur)).or(marked) {
            self.doc.select(clamp_range(self.doc.text(), target));
        }
        self.doc.insert(&cleaned);
        self.finish_edit(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_block_caret() {
            return;
        }
        let br = r.map(|ur| from16(self.doc.text(), ur));
        let marked = self.doc.composition_update(br, s);
        self.anchor = None;
        self.at_row_end = false;
        self.blink.reset_at(cx.background_executor().now());
        self.marked = marked.clone();
        if let (Some(m), Some(sel16)) = (marked, sel) {
            let sr = from16(s, sel16);
            self.doc.select(m.start + sr.start..m.start + sr.end);
        }
        self.remember_cursor();
        cx.emit(OverflowEditorEvent::Changed(self.doc.text().to_string()));
        cx.emit(OverflowEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let br = clamp_range(self.doc.text(), from16(self.doc.text(), r));
        let cache = self.cache.borrow();
        let layout = cache.get(&0)?;
        let p0 = layout.position_for(br.start);
        let p1 = layout.position_for(br.end);
        Some(Bounds::new(
            p0,
            size((p1.x - p0.x).max(px(1.0)), layout.line_height()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (ix, _) = self.caret_for_point(p);
        Some(to16(self.doc.text(), ix..ix).start)
    }
}

impl Render for OverflowEditor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let focused = self.is_focused(w);
        if focused != self.was_focused {
            self.was_focused = focused;
            if focused {
                self.blink.reset_at(now);
            } else {
                self.remember_cursor();
            }
            cx.emit(OverflowEditorEvent::FocusChanged);
        }

        let block_caret = self.is_block_caret();
        let sel = self.doc.selection();
        let show_caret_now = focused && (block_caret || sel.is_empty());
        let caret_alpha = if show_caret_now {
            if self.blink_enabled && !self.smoke_focused {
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
                self.blink.alpha(now)
            } else {
                self.blink_task = None;
                1.0
            }
        } else {
            self.blink_task = None;
            0.0
        };

        let mut rt = RichTextElement::plain(
            0,
            self.doc.text().to_owned(),
            self.spec.clone(),
            self.cache.clone(),
        );
        rt.selection = (!sel.is_empty()).then_some(sel);
        rt.caret = show_caret_now.then(|| self.caret_byte());
        rt.block_caret = block_caret;
        rt.caret_row_end = !block_caret && self.at_row_end;
        rt.caret_alpha = caret_alpha;
        rt.marked = self.marked.clone();

        let entity = cx.entity();
        let focus = self.focus.clone();
        let key_ctx = if block_caret {
            "OverflowVim"
        } else if self.doc.vim_mode() == VimMode::Insert {
            "TextField VimInsert"
        } else {
            "TextField"
        };

        div()
            .w_full()
            .min_h(px(self.spec.line_height))
            .cursor_text()
            .track_focus(&self.focus)
            .key_context(key_ctx)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_action(cx.listener(|this, _: &tf::Backspace, _, cx| {
                this.doc.backspace();
                this.finish_edit(cx);
            }))
            .on_action(cx.listener(|this, _: &tf::DeleteToHome, _, cx| {
                if !this.doc.selection().is_empty() {
                    this.doc.backspace();
                } else {
                    let c = this.caret_byte();
                    let lr = this.doc.line_range_at(c);
                    if lr.start < c {
                        this.doc.select(lr.start..c);
                        this.doc.backspace();
                    }
                }
                this.finish_edit(cx);
            }))
            .on_action(cx.listener(|this, _: &tf::DeleteWordBack, _, cx| {
                if !this.doc.selection().is_empty() {
                    this.doc.backspace();
                } else {
                    let c = this.caret_byte();
                    let prev = this.doc.prev_word_boundary(c);
                    if prev < c {
                        this.doc.select(prev..c);
                        this.doc.backspace();
                    }
                }
                this.finish_edit(cx);
            }))
            .on_action(cx.listener(|this, _: &tf::DeleteWordForward, _, cx| {
                if !this.doc.selection().is_empty() {
                    this.doc.delete_forward();
                } else {
                    let c = this.caret_byte();
                    let next = this.doc.next_word_boundary(c);
                    if next > c {
                        this.doc.select(c..next);
                        this.doc.delete_forward();
                    }
                }
                this.finish_edit(cx);
            }))
            .on_action(cx.listener(|this, _: &tf::Delete, _, cx| {
                this.doc.delete_forward();
                this.finish_edit(cx);
            }))
            .on_action(cx.listener(|this, _: &tf::Left, _, cx| {
                let r = this.doc.selection();
                let t = if !r.is_empty() {
                    r.start
                } else {
                    let c = this.caret_byte();
                    this.doc.text()[..c]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(i, _)| i)
                };
                this.set_cursor(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::Right, _, cx| {
                let r = this.doc.selection();
                let t = if !r.is_empty() {
                    r.end
                } else {
                    let c = this.caret_byte();
                    this.doc.text()[c..]
                        .chars()
                        .next()
                        .map_or(c, |ch| c + ch.len_utf8())
                };
                this.set_cursor(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectLeft, _, cx| {
                let c = this.caret_byte();
                let t = this.doc.text()[..c]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i);
                this.set_cursor(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectRight, _, cx| {
                let c = this.caret_byte();
                let t = this.doc.text()[c..]
                    .chars()
                    .next()
                    .map_or(c, |ch| c + ch.len_utf8());
                this.set_cursor(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::WordLeft, _, cx| {
                let t = this.doc.prev_word_boundary(this.caret_byte());
                this.set_cursor(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::WordRight, _, cx| {
                let t = this.doc.next_word_boundary(this.caret_byte());
                this.set_cursor(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectWordLeft, _, cx| {
                let t = this.doc.prev_word_boundary(this.caret_byte());
                this.set_cursor(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectWordRight, _, cx| {
                let t = this.doc.next_word_boundary(this.caret_byte());
                this.set_cursor(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::Home, _, cx| {
                let t = this.doc.line_range_at(this.caret_byte()).start;
                this.set_cursor(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::End, _, cx| {
                let t = this.doc.line_range_at(this.caret_byte()).end;
                this.set_cursor(t, false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectHome, _, cx| {
                let t = this.doc.line_range_at(this.caret_byte()).start;
                this.set_cursor(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectEnd, _, cx| {
                let t = this.doc.line_range_at(this.caret_byte()).end;
                this.set_cursor(t, true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectAll, _, cx| {
                this.doc.select_all();
                this.anchor = Some(0);
                cx.emit(OverflowEditorEvent::SelectionChanged);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &crate::menubar::SelectAllAction, _, cx| {
                    this.doc.select_all();
                    this.anchor = Some(0);
                    cx.emit(OverflowEditorEvent::SelectionChanged);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &tf::Copy, _, cx| {
                let sel = this.doc.selection();
                if !sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.doc.text()[sel].to_string(),
                    ));
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::CopyAction, _, cx| {
                let sel = this.doc.selection();
                if !sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.doc.text()[sel].to_string(),
                    ));
                }
            }))
            .on_action(cx.listener(|this, _: &tf::Cut, _, cx| {
                let sel = this.doc.selection();
                if !sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.doc.text()[sel].to_string(),
                    ));
                    this.doc.backspace();
                    this.finish_edit(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::CutAction, _, cx| {
                let sel = this.doc.selection();
                if !sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.doc.text()[sel].to_string(),
                    ));
                    this.doc.backspace();
                    this.finish_edit(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &tf::Paste, _, cx| {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let cleaned = clip.replace("\r\n", "\n").replace('\r', "\n");
                    this.doc.insert(&cleaned);
                    this.finish_edit(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::PasteAction, _, cx| {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let cleaned = clip.replace("\r\n", "\n").replace('\r', "\n");
                    this.doc.insert(&cleaned);
                    this.finish_edit(cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::menubar::PastePlainAction, _, cx| {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        let cleaned = clip.replace("\r\n", "\n").replace('\r', "\n");
                        this.doc.insert(&cleaned);
                        this.finish_edit(cx);
                    }
                }),
            )
            .on_action(cx.listener(|_, _: &tf::Undo, _, cx| {
                cx.emit(OverflowEditorEvent::Undo);
            }))
            .on_action(cx.listener(|_, _: &tf::Redo, _, cx| {
                cx.emit(OverflowEditorEvent::Redo);
            }))
            .on_action(cx.listener(|this, _: &tf::Submit, _, cx| {
                this.doc.enter();
                this.finish_edit(cx);
            }))
            .on_action(cx.listener(|this, _: &tf::Cancel, w, cx| {
                if this.marked.is_none() {
                    this.handle_escape(w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &tf::Up, _, cx| {
                this.vertical_move(false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::Down, _, cx| {
                this.vertical_move(true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectUp, _, cx| {
                this.vertical_move(false, true, cx);
            }))
            .on_action(cx.listener(|this, _: &tf::SelectDown, _, cx| {
                this.vertical_move(true, true, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    let was_focused = this.focus.is_focused(w);
                    this.focus.focus(w, cx);
                    this.blink.reset_at(cx.background_executor().now());
                    let (i, end) = this.caret_for_point(e.position);
                    match e.click_count {
                        2 => {
                            let wr = this.doc.word_range_at(i);
                            this.anchor = Some(wr.start);
                            this.at_row_end = false;
                            this.doc.select(wr.clone());
                            this.drag = DragMode::Word(wr.start, wr.end);
                        }
                        c if c >= 3 => {
                            let lr = this.doc.line_range_at(i);
                            this.anchor = Some(lr.start);
                            this.at_row_end = false;
                            this.doc.select(lr.clone());
                            this.drag = DragMode::Line(lr.start, lr.end);
                        }
                        _ => {
                            this.set_cursor(i, e.modifiers.shift, end, cx);
                            if !e.modifiers.shift {
                                this.anchor = Some(i);
                            }
                            this.drag = DragMode::Char;
                            if !was_focused {
                                cx.emit(OverflowEditorEvent::FocusChanged);
                            }
                            return;
                        }
                    }
                    if !was_focused {
                        cx.emit(OverflowEditorEvent::FocusChanged);
                    }
                    this.remember_cursor();
                    cx.emit(OverflowEditorEvent::SelectionChanged);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| {
                    this.drag = DragMode::None;
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if !e.dragging() {
                    this.drag = DragMode::None;
                    return;
                }
                cx.stop_propagation();
                let (i, end) = this.caret_for_point(e.position);
                match this.drag {
                    DragMode::Char => {
                        this.set_cursor(i, true, end, cx);
                    }
                    DragMode::Word(a, b) => {
                        let wr = this.doc.word_range_at(i);
                        let lo = a.min(wr.start);
                        let hi = b.max(wr.end);
                        this.anchor = Some(if i < a { b } else { a });
                        this.doc.select(lo..hi);
                        cx.emit(OverflowEditorEvent::SelectionChanged);
                        cx.notify();
                    }
                    DragMode::Line(a, b) => {
                        let lr = this.doc.line_range_at(i);
                        let lo = a.min(lr.start);
                        let hi = b.max(lr.end);
                        this.anchor = Some(if i < a { b } else { a });
                        this.doc.select(lo..hi);
                        cx.emit(OverflowEditorEvent::SelectionChanged);
                        cx.notify();
                    }
                    DragMode::None => {}
                }
            }))
            .child(rt)
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(b, entity.clone()), cx);
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
