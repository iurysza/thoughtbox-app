//! Reusable GPUI `TextField` entity ported from `refs/quiet-md/src/input.rs` (MIT),
//! built directly on [`crate::editor_view::text::RichTextElement`] and scoped with
//! `KeyContext("TextField")` + GPUI `actions!(field, [...])`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::*;

use crate::anim::CaretBlink;
use crate::chrome::ThemePalette;
use crate::editor_view::text::{LayoutCache, RichTextElement, TextSpec};

actions!(
    field,
    [
        Backspace,
        DeleteToHome,
        DeleteWordBack,
        DeleteWordForward,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        Home,
        End,
        SelectHome,
        SelectEnd,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Submit,
        ShiftSubmit,
        Cancel,
        Up,
        Down,
        Undo,
        Redo,
        Tab,
        ShiftTab,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let c = Some("TextField");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("cmd-backspace", DeleteToHome, c),
        KeyBinding::new("alt-backspace", DeleteWordBack, c),
        KeyBinding::new("alt-delete", DeleteWordForward, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("alt-left", WordLeft, c),
        KeyBinding::new("alt-right", WordRight, c),
        KeyBinding::new("alt-shift-left", SelectWordLeft, c),
        KeyBinding::new("alt-shift-right", SelectWordRight, c),
        KeyBinding::new("cmd-left", Home, c),
        KeyBinding::new("cmd-right", End, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("cmd-shift-left", SelectHome, c),
        KeyBinding::new("cmd-shift-right", SelectEnd, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("cmd-a", SelectAll, c),
        KeyBinding::new("cmd-c", Copy, c),
        KeyBinding::new("cmd-x", Cut, c),
        KeyBinding::new("cmd-v", Paste, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("shift-enter", ShiftSubmit, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("tab", Tab, c),
        KeyBinding::new("shift-tab", ShiftTab, c),
        KeyBinding::new("cmd-z", Undo, c),
        KeyBinding::new("cmd-shift-z", Redo, c),
    ]);
    for ctx in ["Palette > TextField", "QuickPicker > TextField"] {
        let ctx = Some(ctx);
        cx.bind_keys([
            KeyBinding::new("ctrl-a", Home, ctx),
            KeyBinding::new("ctrl-e", End, ctx),
            KeyBinding::new("ctrl-w", DeleteWordBack, ctx),
            KeyBinding::new("ctrl-b", Left, ctx),
            KeyBinding::new("ctrl-f", Right, ctx),
            KeyBinding::new("ctrl-h", Backspace, ctx),
            KeyBinding::new("ctrl-d", Delete, ctx),
        ]);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    Changed(String),
    Submit,
    ShiftSubmit,
    Cancel,
    Up,
    Down,
    Tab,
    ShiftTab,
    BackspaceEmpty,
    FocusIn,
    Undo,
    Redo,
}

/// Controls whether `Cmd+Z` / `Cmd+Shift+Z` pop the field's local undo stack or delegate to the
/// enclosing owner (e.g. Overflow routing Undo/Redo through the shared document history).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UndoPolicy {
    #[default]
    Local,
    DelegateToOwner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragMode {
    None,
    Char,
    Word(usize, usize),
    Line(usize, usize),
}

pub fn clamp_range(s: &str, r: Range<usize>) -> Range<usize> {
    let e = s.floor_char_boundary(r.end.min(s.len()));
    s.floor_char_boundary(r.start.min(e))..e
}

pub fn from16(s: &str, r: Range<usize>) -> Range<usize> {
    let conv = |n: usize| {
        let mut units = 0usize;
        for (i, c) in s.char_indices() {
            units += c.len_utf16();
            if units > n {
                return i;
            }
        }
        s.len()
    };
    let a = conv(r.start);
    a..conv(r.end.max(r.start))
}

pub fn to16(s: &str, r: Range<usize>) -> Range<usize> {
    let conv = |i: usize| {
        s[..s.floor_char_boundary(i.min(s.len()))]
            .encode_utf16()
            .count()
    };
    conv(r.start)..conv(r.end)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_range_in(s: &str, byte: usize) -> Range<usize> {
    if s.is_empty() {
        return 0..0;
    }
    let at = s.floor_char_boundary(byte.min(s.len()));
    let (idx, ch) = if at < s.len() {
        (at, s[at..].chars().next().unwrap_or(' '))
    } else {
        s.char_indices().next_back().unwrap_or((0, ' '))
    };
    let class = |c: char| -> u8 {
        if is_word(c) || c == '\'' || c == '\u{2019}' {
            1
        } else if c.is_whitespace() {
            2
        } else {
            3
        }
    };
    let k = class(ch);
    let mut start = idx;
    for (i, c) in s[..idx].char_indices().rev() {
        if c == '\n' || class(c) != k {
            break;
        }
        start = i;
    }
    let mut end = idx + ch.len_utf8();
    for c in s[end..].chars() {
        if c == '\n' || class(c) != k {
            break;
        }
        end += c.len_utf8();
    }
    start..end
}

fn line_range_in(s: &str, byte: usize) -> Range<usize> {
    let at = s.floor_char_boundary(byte.min(s.len()));
    let start = s[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = s[at..].find('\n').map_or(s.len(), |i| at + i);
    start..end
}

fn prev_word_in(s: &str, byte: usize) -> usize {
    let mut at = s.floor_char_boundary(byte.min(s.len()));
    if at == 0 {
        return 0;
    }
    if s[..at].ends_with('\n') {
        return at - 1;
    }
    let mut iter = s[..at].char_indices().rev().peekable();
    while let Some(&(i, c)) = iter.peek() {
        if c == '\n' {
            return at;
        }
        if is_word(c) {
            break;
        }
        at = i;
        iter.next();
    }
    while let Some(&(i, c)) = iter.peek() {
        if !is_word(c) {
            break;
        }
        at = i;
        iter.next();
    }
    at
}

fn next_word_in(s: &str, byte: usize) -> usize {
    let mut at = s.floor_char_boundary(byte.min(s.len()));
    if at >= s.len() {
        return s.len();
    }
    if s[at..].starts_with('\n') {
        return at + 1;
    }
    let mut iter = s[at..].char_indices().peekable();
    while let Some(&(rel, c)) = iter.peek() {
        if c == '\n' {
            return at + rel;
        }
        if is_word(c) {
            break;
        }
        at += c.len_utf8();
        iter.next();
    }
    let base = at;
    for (rel, c) in s[base..].char_indices() {
        if !is_word(c) {
            return base + rel;
        }
        at = base + rel + c.len_utf8();
    }
    at
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    sel: Range<usize>,
    reversed: bool,
    at_row_end: bool,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    placeholder_color: Hsla,
    spec: TextSpec,
    multiline: bool,
    cache: LayoutCache,
    hscroll: Rc<Cell<Pixels>>,
    drag: DragMode,
    undo: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    undo_policy: UndoPolicy,
    blink: CaretBlink,
    blink_enabled: bool,
    blink_task: Option<Task<()>>,
    was_focused: bool,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl TextField {
    pub fn new(palette: &ThemePalette, cx: &mut Context<Self>) -> Self {
        let mut spec = TextSpec::from_palette(palette, "IBM Plex Mono", 14.0, 22.0);
        spec.caret_color = palette.accent_hsla();
        Self {
            focus: cx.focus_handle().tab_stop(true),
            text: String::new(),
            sel: 0..0,
            reversed: false,
            at_row_end: false,
            marked: None,
            placeholder: SharedString::default(),
            placeholder_color: palette.dim_text_hsla(),
            spec,
            multiline: false,
            cache: Rc::new(RefCell::new(HashMap::new())),
            hscroll: Rc::new(Cell::new(px(0.0))),
            drag: DragMode::None,
            undo: Vec::new(),
            redo: Vec::new(),
            undo_policy: UndoPolicy::Local,
            blink: CaretBlink::new_at(cx.background_executor().now()),
            blink_enabled: false,
            blink_task: None,
            was_focused: false,
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn focus_end(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let len = self.text.len();
        self.sel = len..len;
        self.reversed = false;
        self.at_row_end = false;
        self.focus.focus(w, cx);
        self.blink.reset_at(cx.background_executor().now());
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selection(&self) -> Range<usize> {
        self.sel.clone()
    }

    pub fn set_text_to_end(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        self.text = next.into();
        let len = self.text.len();
        self.sel = len..len;
        self.reversed = false;
        self.at_row_end = false;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
        cx.notify();
    }

    pub(crate) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.sel = 0..self.text.len();
        self.reversed = false;
        self.at_row_end = false;
        cx.notify();
    }

    /// Caret byte offset plus its painted window-space `(top, line_height)` from the last frame.
    pub fn caret_paint_y(&self) -> Option<(usize, f32, f32)> {
        let cache = self.cache.borrow();
        let layout = cache.get(&0)?;
        let c = self.caret();
        let p = if self.at_row_end {
            layout.position_at_row_end(c)
        } else {
            layout.position_for(c)
        };
        Some((c, f32::from(p.y), f32::from(layout.line_height)))
    }

    pub fn set_placeholder(&mut self, ph: impl Into<SharedString>) {
        self.placeholder = ph.into();
    }

    pub fn set_multiline(&mut self, multiline: bool) {
        self.multiline = multiline;
    }

    pub fn set_undo_policy(&mut self, policy: UndoPolicy) {
        self.undo_policy = policy;
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.spec.wrap = wrap;
    }

    pub fn set_blink_caret(&mut self, blink: bool, cx: &mut Context<Self>) {
        if self.blink_enabled != blink {
            self.blink_enabled = blink;
            self.blink.reset_at(cx.background_executor().now());
            self.blink_task = None;
            cx.notify();
        }
    }

    pub fn apply_palette(
        &mut self,
        palette: &ThemePalette,
        font_family: impl Into<SharedString>,
        size: f32,
        line_height: f32,
        text_color: Hsla,
        placeholder_color: Hsla,
    ) {
        let wrap = self.spec.wrap;
        let mut spec = TextSpec::from_palette(palette, font_family, size, line_height);
        spec.wrap = wrap;
        spec.color = text_color;
        spec.caret_color = palette.accent_hsla();
        self.spec = spec;
        self.placeholder_color = placeholder_color;
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    fn anchor(&self) -> usize {
        if self.reversed {
            self.sel.end
        } else {
            self.sel.start
        }
    }

    fn set_cursor(&mut self, at: usize, extend: bool, row_end: bool, cx: &Context<Self>) {
        let at = self.text.floor_char_boundary(at.min(self.text.len()));
        if extend {
            let a = self.anchor();
            self.reversed = at < a;
            self.sel = a.min(at)..a.max(at);
        } else {
            self.reversed = false;
            self.sel = at..at;
        }
        self.at_row_end = row_end;
        self.blink.reset_at(cx.background_executor().now());
    }

    fn push_undo(&mut self) {
        if self.undo.len() >= 100 {
            self.undo.remove(0);
        }
        self.undo.push((self.text.clone(), self.sel.clone()));
        self.redo.clear();
    }

    fn edit_range(&mut self, range: Range<usize>, insert: &str, cx: &mut Context<Self>) {
        let cleaned = if self.multiline {
            insert.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            insert.replace(['\r', '\n'], " ")
        };
        let r = clamp_range(&self.text, range);
        self.push_undo();
        self.text.replace_range(r.clone(), &cleaned);
        let end = r.start + cleaned.len();
        self.sel = end..end;
        self.reversed = false;
        self.at_row_end = false;
        self.blink.reset_at(cx.background_executor().now());
        cx.emit(TextFieldEvent::Changed(self.text.clone()));
        cx.notify();
    }

    fn caret_for_point(&self, p: Point<Pixels>) -> (usize, bool) {
        let cache = self.cache.borrow();
        let Some(layout) = cache.get(&0) else {
            return (0, false);
        };
        let (ix, end) = layout.caret_for(p);
        (self.text.floor_char_boundary(ix.min(self.text.len())), end)
    }

    fn vertical_move(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let next = {
            let cache = self.cache.borrow();
            cache.get(&0).and_then(|layout| {
                let c = self.caret();
                let ri = layout.row_index_for_caret(c, self.at_row_end);
                let target_ri = if down { ri + 1 } else { ri.checked_sub(1)? };
                if target_ri >= layout.rows.len() {
                    return None;
                }
                let cur_p = if self.at_row_end {
                    layout.position_at_row_end(c)
                } else {
                    layout.position_for(c)
                };
                Some(layout.caret_in_row(target_ri, cur_p.x))
            })
        };
        if let Some((ix, end)) = next {
            self.set_cursor(ix, extend, end, cx);
            cx.notify();
        }
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let br = clamp_range(&self.text, from16(&self.text, r));
        *actual = Some(to16(&self.text, br.clone()));
        Some(self.text[br].to_owned())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: to16(&self.text, self.sel.clone()),
            reversed: self.reversed && !self.sel.is_empty(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| to16(&self.text, r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.marked.take();
        let target = r
            .map(|ur| from16(&self.text, ur))
            .or(marked)
            .unwrap_or_else(|| self.sel.clone());
        self.edit_range(target, s, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.marked.take();
        let target = r
            .map(|ur| from16(&self.text, ur))
            .or(marked)
            .unwrap_or_else(|| self.sel.clone());
        let start = self
            .text
            .floor_char_boundary(target.start.min(self.text.len()));
        self.edit_range(target, s, cx);
        let end = self.sel.end;
        self.marked = (!s.is_empty()).then_some(start..end);
        if let Some(sel16) = sel {
            let br = from16(s, sel16);
            self.sel = clamp_range(&self.text, (start + br.start)..(start + br.end));
            self.reversed = false;
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let br = clamp_range(&self.text, from16(&self.text, r));
        let cache = self.cache.borrow();
        let layout = cache.get(&0)?;
        let p0 = layout.position_for(br.start);
        let p1 = layout.position_for(br.end);
        Some(Bounds::new(
            p0,
            size((p1.x - p0.x).max(px(1.0)), layout.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (ix, _) = self.caret_for_point(p);
        Some(to16(&self.text, ix..ix).start)
    }
}

impl Render for TextField {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let focused = self.focus.is_focused(w);
        if focused && !self.was_focused {
            self.blink.reset_at(now);
            cx.emit(TextFieldEvent::FocusIn);
        }
        self.was_focused = focused;

        let caret_alpha = if focused && self.sel.is_empty() {
            if self.blink_enabled {
                let wait = self.blink.next_wake(now);
                if self.blink_task.is_none() {
                    self.blink_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(wait).await;
                        if let Some(entity) = this.upgrade() {
                            entity.update(cx, |f, cx| {
                                f.blink_task = None;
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

        let mut rt =
            RichTextElement::plain(0, self.text.clone(), self.spec.clone(), self.cache.clone());
        rt.placeholder = (!self.placeholder.is_empty())
            .then(|| (self.placeholder.clone(), self.placeholder_color));
        rt.selection = (!self.sel.is_empty()).then(|| self.sel.clone());
        rt.caret = focused.then(|| self.caret());
        rt.caret_row_end = self.at_row_end;
        rt.caret_alpha = caret_alpha;
        rt.marked = self.marked.clone();
        rt.hscroll_state = (!self.spec.wrap).then(|| self.hscroll.clone());

        let entity = cx.entity();
        let focus = self.focus.clone();

        div()
            .w_full()
            .min_h(px(self.spec.line_height))
            .cursor_text()
            .track_focus(&self.focus)
            .key_context("TextField")
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                if this.text.is_empty() {
                    cx.emit(TextFieldEvent::BackspaceEmpty);
                    return;
                }
                let r = if !this.sel.is_empty() {
                    this.sel.clone()
                } else {
                    let c = this.caret();
                    let prev = this.text[..c]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(i, _)| i);
                    prev..c
                };
                if !r.is_empty() {
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteToHome, _, cx| {
                let r = if !this.sel.is_empty() {
                    this.sel.clone()
                } else {
                    let c = this.caret();
                    line_range_in(&this.text, c).start..c
                };
                if !r.is_empty() {
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteWordBack, _, cx| {
                let r = if !this.sel.is_empty() {
                    this.sel.clone()
                } else {
                    let c = this.caret();
                    prev_word_in(&this.text, c)..c
                };
                if !r.is_empty() {
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteWordForward, _, cx| {
                let r = if !this.sel.is_empty() {
                    this.sel.clone()
                } else {
                    let c = this.caret();
                    c..next_word_in(&this.text, c)
                };
                if !r.is_empty() {
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                let r = if !this.sel.is_empty() {
                    this.sel.clone()
                } else {
                    let c = this.caret();
                    let next = this.text[c..]
                        .chars()
                        .next()
                        .map_or(c, |ch| c + ch.len_utf8());
                    c..next
                };
                if !r.is_empty() {
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| {
                let t = if !this.sel.is_empty() {
                    this.sel.start
                } else {
                    let c = this.caret();
                    this.text[..c]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(i, _)| i)
                };
                this.set_cursor(t, false, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Right, _, cx| {
                let t = if !this.sel.is_empty() {
                    this.sel.end
                } else {
                    let c = this.caret();
                    this.text[c..]
                        .chars()
                        .next()
                        .map_or(c, |ch| c + ch.len_utf8())
                };
                this.set_cursor(t, false, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| {
                let c = this.caret();
                let t = this.text[..c]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i);
                this.set_cursor(t, true, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| {
                let c = this.caret();
                let t = this.text[c..]
                    .chars()
                    .next()
                    .map_or(c, |ch| c + ch.len_utf8());
                this.set_cursor(t, true, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| {
                let t = prev_word_in(&this.text, this.caret());
                this.set_cursor(t, false, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| {
                let t = next_word_in(&this.text, this.caret());
                this.set_cursor(t, false, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectWordLeft, _, cx| {
                let t = prev_word_in(&this.text, this.caret());
                this.set_cursor(t, true, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectWordRight, _, cx| {
                let t = next_word_in(&this.text, this.caret());
                this.set_cursor(t, true, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Home, _, cx| {
                let t = line_range_in(&this.text, this.caret()).start;
                this.set_cursor(t, false, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &End, _, cx| {
                let t = line_range_in(&this.text, this.caret()).end;
                this.set_cursor(t, false, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectHome, _, cx| {
                let t = line_range_in(&this.text, this.caret()).start;
                this.set_cursor(t, true, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectEnd, _, cx| {
                let t = line_range_in(&this.text, this.caret()).end;
                this.set_cursor(t, true, false, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.sel = 0..this.text.len();
                this.reversed = false;
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &crate::menubar::SelectAllAction, _, cx| {
                    this.sel = 0..this.text.len();
                    this.reversed = false;
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if !this.sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.text[this.sel.clone()].to_string(),
                    ));
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::CopyAction, _, cx| {
                if !this.sel.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.text[this.sel.clone()].to_string(),
                    ));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, _, cx| {
                if !this.sel.is_empty() {
                    let r = this.sel.clone();
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.text[r.clone()].to_string(),
                    ));
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::CutAction, _, cx| {
                if !this.sel.is_empty() {
                    let r = this.sel.clone();
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        this.text[r.clone()].to_string(),
                    ));
                    this.edit_range(r, "", cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let r = this.sel.clone();
                    this.edit_range(r, &clip, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menubar::PasteAction, _, cx| {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let r = this.sel.clone();
                    this.edit_range(r, &clip, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::menubar::PastePlainAction, _, cx| {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        let r = this.sel.clone();
                        this.edit_range(r, &clip, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                if this.undo_policy == UndoPolicy::DelegateToOwner {
                    cx.emit(TextFieldEvent::Undo);
                    return;
                }
                if let Some((txt, sel)) = this.undo.pop() {
                    this.redo.push((this.text.clone(), this.sel.clone()));
                    this.text = txt;
                    this.sel = sel;
                    this.reversed = false;
                    cx.emit(TextFieldEvent::Changed(this.text.clone()));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                if this.undo_policy == UndoPolicy::DelegateToOwner {
                    cx.emit(TextFieldEvent::Redo);
                    return;
                }
                if let Some((txt, sel)) = this.redo.pop() {
                    this.undo.push((this.text.clone(), this.sel.clone()));
                    this.text = txt;
                    this.sel = sel;
                    this.reversed = false;
                    cx.emit(TextFieldEvent::Changed(this.text.clone()));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Submit, _, cx| {
                if this.multiline {
                    let r = this.sel.clone();
                    this.edit_range(r, "\n", cx);
                } else {
                    cx.emit(TextFieldEvent::Submit);
                }
            }))
            .on_action(cx.listener(|_, _: &ShiftSubmit, _, cx| {
                cx.emit(TextFieldEvent::ShiftSubmit);
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| {
                cx.emit(TextFieldEvent::Cancel);
            }))
            .on_action(cx.listener(|this, _: &Up, _, cx| {
                if this.multiline {
                    this.vertical_move(false, false, cx);
                } else {
                    cx.emit(TextFieldEvent::Up);
                }
            }))
            .on_action(cx.listener(|this, _: &Down, _, cx| {
                if this.multiline {
                    this.vertical_move(true, false, cx);
                } else {
                    cx.emit(TextFieldEvent::Down);
                }
            }))
            .on_action(cx.listener(|_, _: &Tab, _, cx| {
                cx.emit(TextFieldEvent::Tab);
            }))
            .on_action(cx.listener(|_, _: &ShiftTab, _, cx| {
                cx.emit(TextFieldEvent::ShiftTab);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    this.focus.focus(w, cx);
                    this.blink.reset_at(cx.background_executor().now());
                    let (i, end) = this.caret_for_point(e.position);
                    match e.click_count {
                        2 => {
                            let wr = word_range_in(&this.text, i);
                            this.sel = wr.clone();
                            this.reversed = false;
                            this.at_row_end = false;
                            this.drag = DragMode::Word(wr.start, wr.end);
                        }
                        c if c >= 3 => {
                            let lr = if this.multiline {
                                line_range_in(&this.text, i)
                            } else {
                                0..this.text.len()
                            };
                            this.sel = lr.clone();
                            this.reversed = false;
                            this.at_row_end = false;
                            this.drag = DragMode::Line(lr.start, lr.end);
                        }
                        _ => {
                            this.set_cursor(i, e.modifiers.shift, end, cx);
                            this.drag = DragMode::Char;
                        }
                    }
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
                        cx.notify();
                    }
                    DragMode::Word(a, b) => {
                        let wr = word_range_in(&this.text, i);
                        let lo = a.min(wr.start);
                        let hi = b.max(wr.end);
                        this.reversed = i < a;
                        this.sel = lo..hi;
                        cx.notify();
                    }
                    DragMode::Line(a, b) => {
                        let lr = if this.multiline {
                            line_range_in(&this.text, i)
                        } else {
                            0..this.text.len()
                        };
                        let lo = a.min(lr.start);
                        let hi = b.max(lr.end);
                        this.reversed = i < a;
                        this.sel = lo..hi;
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

#[cfg(test)]
mod tests {
    use super::{from16, line_range_in, to16, word_range_in};

    #[test]
    fn utf16_conversion_round_trips_multibyte_and_emoji() {
        let s = "aé🚀b";
        let full = to16(s, 0..s.len());
        assert_eq!(full, 0..5);
        assert_eq!(from16(s, full), 0..s.len());
        // Emoji occupies UTF-16 indices 2..4 -> UTF-8 bytes 3..7.
        assert_eq!(from16(s, 2..4), 3..7);
        assert_eq!(to16(s, 3..7), 2..4);
    }

    #[test]
    fn word_and_line_ranges_match_boundaries() {
        let s = "hello world\nsecond line";
        assert_eq!(word_range_in(s, 2), 0..5);
        assert_eq!(word_range_in(s, 7), 6..11);
        assert_eq!(line_range_in(s, 2), 0..11);
        assert_eq!(line_range_in(s, 14), 12..s.len());
    }
}
