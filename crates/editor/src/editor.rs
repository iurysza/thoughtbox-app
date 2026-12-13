//! The editor: the document, its selection, history, alternatives, formatting and Vim, driven
//! through a small API. Offsets in this API are UTF-8 byte offsets into `text()`, the visible
//! text: one line per block, joined by `\n`, without Markdown markers.

use std::ops::Range;

use crate::blocks::{self, BlockEdit, Mark, Pos};
use crate::chars::floor_boundary;
use crate::format::{self, DocState};
use crate::history::History;
use crate::model::{Block, BlockKind, Groups, Rng, Scope, VariantGroup, new_id};
use crate::review::{self, ReviewItem};
use crate::vim::{self, GoalCol, Motion, Operator, Register, VimLayout, VimRange};

/// Lines `Ctrl+D` and `Ctrl+U` move when no layout says how tall the page is.
pub const DEFAULT_HALF_PAGE: usize = 10;

/// How a line shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Paragraph,
    Heading(u8),
    Code,
    Quote,
    Bullet,
    /// A numbered list item and the number it shows.
    Numbered(u32),
    Blank,
}

/// One line of `text()`. `range` excludes the `\n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub range: Range<usize>,
    pub kind: LineKind,
    /// The paragraph group on this line.
    pub group: Option<String>,
}

/// A run of text with its marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub code: bool,
    pub ghost: bool,
    pub href: Option<String>,
    pub group: Option<String>,
}

/// A group with more than one version, where it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupSpan {
    pub id: String,
    pub range: Range<usize>,
    pub scope: Scope,
    pub variants: usize,
    pub active: usize,
    /// The showing version is one the AI wrote.
    pub ai: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimMode {
    Off,
    Normal,
    Insert,
    Visual,
    VisualLine,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snapshot {
    pub(crate) blocks: Vec<Block>,
    pub(crate) groups: Groups,
    pub(crate) overflow: String,
    pub(crate) anchor: Pos,
    pub(crate) head: Pos,
}

#[derive(Clone, Debug)]
pub(crate) struct Draft {
    pub(crate) blocks: Vec<Block>,
    pub(crate) groups: Groups,
    pub(crate) overflow: String,
    pub(crate) selection: Option<(Pos, Pos)>,
}

#[derive(Clone, Debug)]
enum Clock {
    Real(std::time::Instant),
    Manual(u64),
}

#[derive(Clone, Debug, Default)]
struct VimState {
    count: String,
    op_count: String,
    pending_op: Option<Operator>,
    pending_g: bool,
    anchor: Pos,
    cursor: Pos,
}

#[derive(Clone, Copy, Debug, Default)]
struct Keys {
    ctrl: bool,
    cmd: bool,
    alt: bool,
    shift: bool,
}

/// The Thought Box editor.
#[derive(Clone, Debug)]
pub struct Editor {
    pub(crate) blocks: Vec<Block>,
    pub(crate) groups: Groups,
    pub(crate) overflow: String,
    reviews: Vec<ReviewItem>,
    text: String,
    starts: Vec<usize>,
    pub(crate) anchor: Pos,
    pub(crate) head: Pos,
    history: History<Snapshot>,
    clock: Clock,
    rng: Rng,
    mode: VimMode,
    vim: VimState,
    register: Option<Register>,
    goal: Option<GoalCol>,
    /// The x a run of wrapped-line moves keeps to (the original's `goalX`).
    goal_x: Option<f32>,
    half_page: usize,
    autoformat: bool,
    note: Option<String>,
    pub(crate) composition: Option<crate::composition::Composition>,
}

impl Default for Editor {
    fn default() -> Editor {
        Editor::new(String::new())
    }
}

impl Editor {
    /// An editor holding plain `text`, one paragraph per line, caret at the end.
    pub fn new(text: String) -> Editor {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let blocks: Vec<Block> = normalized
            .split('\n')
            .map(|l| {
                if l.is_empty() {
                    Block::blank()
                } else {
                    blocks::with_runs(BlockKind::P, None, vec![crate::model::Run::plain(l)])
                }
            })
            .collect();
        let mut editor = Editor::from_state(
            DocState {
                blocks,
                ..DocState::default()
            },
            None,
        );
        editor.select_end();
        editor
    }

    /// Reads a saved file (the original's Markdown with its `write_on` record).
    pub fn decode(file: &str) -> Editor {
        let parsed = format::parse(file);
        let mut editor = Editor::from_state(parsed.state, parsed.note);
        editor.select_end();
        editor
    }

    /// The file text to save, in the original app's format.
    pub fn encode(&self) -> String {
        format::serialize(&self.state())
    }

    /// The file as Source view's Readable tab shows it.
    pub fn encode_readable(&self) -> String {
        format::readable(&self.state())
    }

    /// Clean Markdown of the showing versions, without ghost text, overflow or record.
    pub fn markdown(&self) -> String {
        format::plain_text(&self.blocks, true, true, true)
    }

    fn from_state(state: DocState, note: Option<String>) -> Editor {
        let (blocks, groups) = blocks::normalize_blocks(&state.blocks, &state.groups);
        let mut editor = Editor {
            blocks,
            groups,
            overflow: state.overflow,
            reviews: review::dedupe(state.reviews),
            text: String::new(),
            starts: Vec::new(),
            anchor: Pos::default(),
            head: Pos::default(),
            history: History::default(),
            clock: Clock::Real(std::time::Instant::now()),
            rng: Rng::from_time(),
            mode: VimMode::Off,
            vim: VimState::default(),
            register: None,
            goal: None,
            goal_x: None,
            half_page: DEFAULT_HALF_PAGE,
            // `web/src/editor/editor.ts:317-335, 500-516`: typed text stays literal by default
            // so mid-word `**bold**` does not autoformat or split the `type` undo burst.
            autoformat: false,
            note,
            composition: None,
        };
        editor.refresh();
        editor
    }

    fn state(&self) -> DocState {
        DocState {
            blocks: self.blocks.clone(),
            groups: self.groups.clone(),
            overflow: self.overflow.clone(),
            reviews: self.reviews.clone(),
        }
    }

    fn select_end(&mut self) {
        let last = self.blocks.len() - 1;
        let end = Pos::new(last, self.blocks[last].len());
        self.anchor = end;
        self.head = end;
    }

    pub(crate) fn refresh(&mut self) {
        self.text.clear();
        self.starts.clear();
        for (i, block) in self.blocks.iter().enumerate() {
            if i > 0 {
                self.text.push('\n');
            }
            self.starts.push(self.text.len());
            for run in &block.runs {
                self.text.push_str(&run.text);
            }
        }
        self.anchor = self.clamp(self.anchor);
        self.head = self.clamp(self.head);
    }

    fn clamp(&self, pos: Pos) -> Pos {
        let block = pos.block.min(self.blocks.len() - 1);
        let text = self.line_text(block);
        Pos::new(block, floor_boundary(text, pos.offset))
    }

    fn line_text(&self, block: usize) -> &str {
        let start = self.starts[block];
        let end = self
            .starts
            .get(block + 1)
            .map_or(self.text.len(), |s| s - 1);
        &self.text[start..end]
    }

    fn pos_of(&self, offset: usize) -> Pos {
        let offset = floor_boundary(&self.text, offset);
        let block = self
            .starts
            .partition_point(|s| *s <= offset)
            .saturating_sub(1);
        self.clamp(Pos::new(block, offset - self.starts[block]))
    }

    fn offset_of(&self, pos: Pos) -> usize {
        self.starts[pos.block] + pos.offset
    }

    pub(crate) fn ordered(&self) -> (Pos, Pos) {
        if self.head < self.anchor {
            (self.head, self.anchor)
        } else {
            (self.anchor, self.head)
        }
    }

    fn now(&self) -> u64 {
        match &self.clock {
            Clock::Real(start) => start.elapsed().as_millis() as u64,
            Clock::Manual(ms) => *ms,
        }
    }

    // --- reading ---------------------------------------------------------------------------

    /// The visible text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The selection as a byte range into `text()`, start before end.
    pub fn selection(&self) -> Range<usize> {
        let (s, e) = self.ordered();
        self.offset_of(s)..self.offset_of(e)
    }

    /// The selection's moving end, as a byte offset.
    pub fn caret(&self) -> usize {
        self.offset_of(self.head)
    }

    /// What could not be read when the file was decoded, if anything.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn groups(&self) -> &Groups {
        &self.groups
    }

    /// The review comments and suggestions, anchored to the text as it is now.
    pub fn reviews(&self) -> &[ReviewItem] {
        &self.reviews
    }

    /// Replaces the review items (repeated ids keep their first). Like the original's
    /// `setReviews`, this is not an undo step. Returns whether anything changed.
    pub fn set_reviews(&mut self, reviews: Vec<ReviewItem>) -> bool {
        let next = review::dedupe(reviews);
        let changed = next != self.reviews;
        self.reviews = next;
        changed
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn word_count(&self) -> usize {
        crate::text::count_words(&format::plain_text(&self.blocks, true, false, false))
    }

    /// One entry per line of `text()`.
    pub fn lines(&self) -> Vec<Line> {
        let mut number = 0;
        self.blocks
            .iter()
            .enumerate()
            .map(|(i, block)| {
                number = if block.kind == BlockKind::Ol {
                    number + 1
                } else {
                    0
                };
                let kind = match block.kind {
                    BlockKind::P => LineKind::Paragraph,
                    BlockKind::H(l) => LineKind::Heading(l),
                    BlockKind::Code => LineKind::Code,
                    BlockKind::Quote => LineKind::Quote,
                    BlockKind::Ul => LineKind::Bullet,
                    BlockKind::Ol => LineKind::Numbered(number),
                    BlockKind::Blank => LineKind::Blank,
                };
                let start = self.starts[i];
                Line {
                    range: start..start + block.len(),
                    kind,
                    group: block.vid.clone(),
                }
            })
            .collect()
    }

    /// Every run of text with its marks, in order.
    pub fn spans(&self) -> Vec<Span> {
        let mut spans = Vec::new();
        for (i, block) in self.blocks.iter().enumerate() {
            let mut at = self.starts[i];
            for run in &block.runs {
                let end = at + run.text.len();
                spans.push(Span {
                    range: at..end,
                    bold: run.bold,
                    italic: run.italic,
                    underline: run.underline,
                    code: run.code,
                    ghost: run.ghost,
                    href: run.href.clone(),
                    group: run.vid.clone().or_else(|| block.vid.clone()),
                });
                at = end;
            }
        }
        spans
    }

    /// Groups with more than one version, in document order.
    pub fn alternatives(&self) -> Vec<GroupSpan> {
        let mut found: Vec<GroupSpan> = Vec::new();
        for (i, block) in self.blocks.iter().enumerate() {
            let mut ids: Vec<&String> = Vec::new();
            for v in std::iter::once(&block.vid)
                .chain(block.runs.iter().map(|r| &r.vid))
                .flatten()
            {
                if !ids.contains(&v) {
                    ids.push(v);
                }
            }
            for id in ids {
                let Some(group) = self.groups.get(id) else {
                    continue;
                };
                if group.variants.len() < 2 || found.iter().any(|g| &g.id == id) {
                    continue;
                }
                let Some(place) = blocks::locate_group(&self.blocks, id) else {
                    continue;
                };
                let start = self.starts[i];
                found.push(GroupSpan {
                    id: id.clone(),
                    range: start + place.start..start + place.end,
                    scope: group.scope,
                    variants: group.variants.len(),
                    active: group.active,
                    ai: group.is_ai(group.active),
                });
            }
        }
        found
    }

    // --- settings --------------------------------------------------------------------------

    /// Use a manual clock (milliseconds) for undo coalescing, for reproducible runs.
    pub fn set_time_ms(&mut self, ms: u64) {
        self.clock = Clock::Manual(ms);
    }

    /// Seed the source of new group ids.
    pub fn set_seed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
    }

    /// Whether typed Markdown turns into formatting (on by default): see `autoformat`.
    pub fn set_autoformat(&mut self, on: bool) {
        self.autoformat = on;
    }

    pub fn autoformat_enabled(&self) -> bool {
        self.autoformat
    }

    /// Lines `Ctrl+D` and `Ctrl+U` move when `key` is used without a layout.
    pub fn set_vim_half_page(&mut self, lines: usize) {
        self.half_page = lines.max(1);
    }

    /// Ends the current run of typing, so the next edit is its own undo step.
    pub fn break_undo_group(&mut self) {
        self.history.break_group();
    }

    // --- changing --------------------------------------------------------------------------

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            blocks: self.blocks.clone(),
            groups: self.groups.clone(),
            overflow: self.overflow.clone(),
            anchor: self.anchor,
            head: self.head,
        }
    }

    pub(crate) fn change(
        &mut self,
        key: Option<&str>,
        record: bool,
        f: impl FnOnce(&mut Draft),
    ) -> bool {
        let mut draft = Draft {
            blocks: self.blocks.clone(),
            groups: self.groups.clone(),
            overflow: self.overflow.clone(),
            selection: None,
        };
        f(&mut draft);
        let (blocks, groups) = blocks::normalize_blocks(&draft.blocks, &draft.groups);
        let same =
            blocks == self.blocks && groups == self.groups && draft.overflow == self.overflow;
        if !same {
            if record {
                let now = self.now();
                self.history.record(self.snapshot(), key, now);
            }
            if !self.reviews.is_empty() {
                self.reviews = review::remap_reviews_blocks(&self.reviews, &self.blocks, &blocks);
            }
            self.blocks = blocks;
            self.groups = groups;
            self.overflow = draft.overflow;
            self.refresh();
        }
        if let Some((start, end)) = draft.selection {
            self.anchor = self.clamp(start);
            self.head = self.clamp(end);
        }
        !same
    }

    fn step(&mut self, key: Option<&str>, edit: Option<BlockEdit>) -> bool {
        let Some(edit) = edit else { return false };
        self.change(key, true, |d| {
            d.blocks = edit.blocks;
            d.selection = Some((edit.caret, edit.caret));
        })
    }

    /// Sets the selection (UTF-8 byte offsets into `text()`; `end < start` puts the caret at
    /// `end`). In Vim normal mode a range becomes a visual selection.
    pub fn select(&mut self, range: Range<usize>) {
        let anchor = self.pos_of(range.start);
        let head = self.pos_of(range.end);
        if (anchor, head) != (self.anchor, self.head) {
            self.history.break_group();
        }
        self.goal = None;
        self.goal_x = None;
        match self.mode {
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine if anchor != head => {
                let text = self.blocks[head.block.max(anchor.block)].text();
                let (s, e) = if head < anchor {
                    (head, anchor)
                } else {
                    (anchor, head)
                };
                let last = Pos::new(
                    e.block,
                    vim::prev_grapheme_offset(&text, e.offset, 1).max(if e.block == s.block {
                        s.offset
                    } else {
                        0
                    }),
                );
                self.vim = VimState {
                    anchor: s,
                    cursor: last,
                    ..VimState::default()
                };
                if self.mode == VimMode::Normal {
                    self.mode = VimMode::Visual;
                }
                self.paint_visual();
            }
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => {
                self.mode = VimMode::Normal;
                let at = vim::clamp_normal(&self.blocks, anchor);
                self.anchor = at;
                self.head = at;
            }
            _ => {
                self.anchor = anchor;
                self.head = head;
            }
        }
    }

    /// Word range containing `byte` (for double-click selection), staying within one line.
    pub fn word_range_at(&self, byte: usize) -> Range<usize> {
        let s = self.text.as_str();
        if s.is_empty() {
            return 0..0;
        }
        let line = self.line_range_at(byte);
        let slice = &s[line.clone()];
        if slice.is_empty() {
            return line;
        }
        let rel = byte.saturating_sub(line.start).min(slice.len());
        let rel = crate::chars::floor_boundary(slice, rel);
        // Pick the character under or just before the click.
        let picked = if rel < slice.len() {
            slice[rel..].chars().next().map(|c| (rel, c))
        } else {
            slice.char_indices().next_back()
        };
        let Some((idx, ch)) = picked else {
            return line;
        };
        let class = |c: char| -> u8 {
            if crate::chars::is_word_char(c) || c == '_' || c == '\'' || c == '\u{2019}' {
                1
            } else if crate::chars::is_space(c) {
                2
            } else {
                3
            }
        };
        let target = class(ch);
        let mut start = idx;
        for (i, c) in slice[..idx].char_indices().rev() {
            if class(c) != target {
                break;
            }
            start = i;
        }
        let mut end = idx + ch.len_utf8();
        for c in slice[end..].chars() {
            if class(c) != target {
                break;
            }
            end += c.len_utf8();
        }
        if target == 1 {
            while let Some(c @ ('\'' | '\u{2019}')) = slice[start..end].chars().next() {
                start += c.len_utf8();
            }
            while let Some(c @ ('\'' | '\u{2019}')) = slice[start..end].chars().next_back() {
                end -= c.len_utf8();
            }
            if start >= end {
                (start, end) = (idx, idx + ch.len_utf8());
            }
        }
        (line.start + start)..(line.start + end)
    }

    /// Byte range of the block/paragraph containing `byte` (for triple-click selection).
    pub fn line_range_at(&self, byte: usize) -> Range<usize> {
        let clamped = crate::chars::floor_boundary(&self.text, byte);
        for line in self.lines() {
            if clamped <= line.range.end {
                return line.range;
            }
        }
        self.text.len()..self.text.len()
    }

    /// Previous macOS word boundary (Option+Left / Option+Backspace).
    pub fn prev_word_boundary(&self, byte: usize) -> usize {
        let s = self.text.as_str();
        let mut at = crate::chars::floor_boundary(s, byte);
        if at == 0 {
            return 0;
        }
        // If right after a newline, cross that single newline.
        if s[..at].ends_with('\n') {
            return at - 1;
        }
        // Skip spaces/punctuation backwards, then skip word chars backwards.
        let mut iter = s[..at].char_indices().rev().peekable();
        while let Some(&(i, c)) = iter.peek() {
            if c == '\n' {
                return at;
            }
            if crate::chars::is_word_char(c) || c == '_' {
                break;
            }
            at = i;
            iter.next();
        }
        while let Some(&(i, c)) = iter.peek() {
            if !(crate::chars::is_word_char(c) || c == '_') {
                break;
            }
            at = i;
            iter.next();
        }
        at
    }

    /// Next macOS word boundary (Option+Right / Option+Delete).
    pub fn next_word_boundary(&self, byte: usize) -> usize {
        let s = self.text.as_str();
        let mut at = crate::chars::floor_boundary(s, byte);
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
            if crate::chars::is_word_char(c) || c == '_' {
                break;
            }
            at += c.len_utf8();
            iter.next();
        }
        let base = at;
        for (rel, c) in s[base..].char_indices() {
            if !(crate::chars::is_word_char(c) || c == '_') {
                return base + rel;
            }
            at = base + rel + c.len_utf8();
        }
        at
    }

    pub fn select_all(&mut self) {
        self.select(0..self.text.len());
    }

    /// Types `text` over the selection, as one burst of typing with the edits around it.
    /// A lone `\n` is Return. Refused (false) in Vim normal and visual mode, where keys are
    /// commands.
    pub fn insert(&mut self, text: &str) -> bool {
        if matches!(
            self.mode,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            return false;
        }
        if text == "\n" || text == "\r\n" || text == "\r" {
            return self.enter();
        }
        if text.is_empty() {
            return self.delete_selection();
        }
        let typing = !text.contains(['\n', '\r']);
        let key = typing.then_some("type");
        let changed = self.replace(text, key);
        if changed && typing && text.ends_with(crate::autoformat::is_trigger) {
            self.apply_autoformat();
        }
        changed
    }

    /// Turns the Markdown just typed before the caret into formatting, as its own undo step,
    /// so one undo brings the typed markers back.
    fn apply_autoformat(&mut self) -> bool {
        let (start, end) = self.ordered();
        if !self.autoformat || start != end {
            return false;
        }
        let edit = crate::autoformat::typed(&self.blocks, start);
        self.step(None, edit)
    }

    /// Pastes `text` over the selection: its own undo step.
    pub fn paste(&mut self, text: &str) -> bool {
        if text.is_empty()
            || matches!(
                self.mode,
                VimMode::Normal | VimMode::Visual | VimMode::VisualLine
            )
        {
            return false;
        }
        self.replace(text, None)
    }

    pub(crate) fn replace(&mut self, text: &str, key: Option<&str>) -> bool {
        let (start, end) = self.ordered();
        let text = text.to_string();
        self.change(key, true, |d| {
            let mut at = start;
            if start != end {
                let cut = blocks::delete_range(&d.blocks, start, end);
                d.blocks = cut.blocks;
                at = cut.caret;
            }
            let typed = blocks::insert_text(&d.blocks, at, &text);
            d.blocks = typed.blocks;
            d.selection = Some((typed.caret, typed.caret));
        })
    }

    /// Return.
    pub fn enter(&mut self) -> bool {
        let (start, end) = self.ordered();
        self.change(None, true, |d| {
            let mut at = start;
            if start != end {
                let cut = blocks::delete_range(&d.blocks, start, end);
                d.blocks = cut.blocks;
                at = cut.caret;
            }
            let split = blocks::split_block(&d.blocks, at);
            d.blocks = split.blocks;
            d.selection = Some((split.caret, split.caret));
        })
    }

    fn delete_selection(&mut self) -> bool {
        let (start, end) = self.ordered();
        if start == end {
            return false;
        }
        self.step(
            Some("delete"),
            Some(blocks::delete_range(&self.blocks, start, end)),
        )
    }

    /// Backspace.
    pub fn backspace(&mut self) -> bool {
        let (start, end) = self.ordered();
        if start != end {
            return self.delete_selection();
        }
        if start.offset == 0 {
            return self.step(None, blocks::merge_backward(&self.blocks, start.block));
        }
        let text = self.blocks[start.block].text();
        let from = Pos::new(
            start.block,
            vim::prev_grapheme_offset(&text, start.offset, 1),
        );
        self.step(
            Some("delete"),
            Some(blocks::delete_range(&self.blocks, from, start)),
        )
    }

    /// Forward delete.
    pub fn delete_forward(&mut self) -> bool {
        let (start, end) = self.ordered();
        if start != end {
            return self.delete_selection();
        }
        let len = self.blocks[start.block].len();
        if start.offset >= len {
            return self.step(None, blocks::merge_forward(&self.blocks, start.block));
        }
        let text = self.blocks[start.block].text();
        let to = Pos::new(
            start.block,
            vim::next_grapheme_offset(&text, start.offset, 1),
        );
        self.step(
            Some("delete"),
            Some(blocks::delete_range(&self.blocks, start, to)),
        )
    }

    /// The selected text, or None for a caret.
    pub fn copy(&self) -> Option<String> {
        let (start, end) = self.ordered();
        (start != end).then(|| blocks::extract_text(&self.blocks, start, end))
    }

    pub fn cut(&mut self) -> Option<String> {
        let copied = self.copy()?;
        let (start, end) = self.ordered();
        self.step(None, Some(blocks::delete_range(&self.blocks, start, end)));
        Some(copied)
    }

    fn travel(&mut self, undo: bool) -> bool {
        let current = self.snapshot();
        let entry = if undo {
            self.history.undo(current)
        } else {
            self.history.redo(current)
        };
        let Some(state) = entry else { return false };
        if !self.reviews.is_empty() {
            self.reviews = review::remap_reviews_blocks(&self.reviews, &self.blocks, &state.blocks);
        }
        self.blocks = state.blocks;
        self.groups = state.groups;
        self.overflow = state.overflow;
        self.anchor = state.anchor;
        self.head = state.head;
        self.refresh();
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            self.mode = VimMode::Normal;
        }
        if self.mode == VimMode::Normal {
            let (s, _) = self.ordered();
            let at = vim::clamp_normal(&self.blocks, s);
            self.anchor = at;
            self.head = at;
        }
        true
    }

    pub fn undo(&mut self) -> bool {
        self.travel(true)
    }

    pub fn redo(&mut self) -> bool {
        self.travel(false)
    }

    // --- formatting ------------------------------------------------------------------------

    fn toggle_mark(&mut self, mark: Mark) -> bool {
        let (start, end) = self.ordered();
        let Some((s, e, on)) = blocks::mark_plan(&self.blocks, start, end, mark) else {
            return false;
        };
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = blocks::set_mark(&d.blocks, s, e, mark, on);
            d.selection = Some((anchor, head));
        })
    }

    pub fn toggle_bold(&mut self) -> bool {
        self.toggle_mark(Mark::Bold)
    }
    pub fn toggle_italic(&mut self) -> bool {
        self.toggle_mark(Mark::Italic)
    }
    pub fn toggle_underline(&mut self) -> bool {
        self.toggle_mark(Mark::Underline)
    }
    pub fn toggle_code(&mut self) -> bool {
        self.toggle_mark(Mark::Code)
    }

    /// Links the selection (or the word at the caret) to `href`, or unlinks it with None.
    pub fn set_link(&mut self, href: Option<&str>) -> bool {
        let (mut start, mut end) = self.ordered();
        if start.block != end.block {
            return false;
        }
        let href = match href {
            Some(h) => match crate::links::normalize_link_href(h, true) {
                Some(ok) => Some(ok),
                None => return false,
            },
            None => None,
        };
        if start == end {
            let Some(word) = crate::text::word_at(&self.blocks[start.block].text(), start.offset)
            else {
                return false;
            };
            start.offset = word.start;
            end.offset = word.end;
        }
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = blocks::set_link(&d.blocks, start, end, href.as_deref());
            d.selection = Some((anchor, head));
        })
    }

    /// Ghosts the selection (or the word at the caret), or revives ghost text it touches.
    pub fn toggle_ghost(&mut self) -> bool {
        let (start, end) = self.ordered();
        let Some((revive, ranges)) = blocks::ghost_plan(&self.blocks, start, end) else {
            return false;
        };
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            for (s, e) in ranges {
                d.blocks = blocks::set_ghost(&d.blocks, s, e, !revive);
            }
            d.selection = Some((anchor, head));
        })
    }

    fn selected_lines(&self) -> (usize, usize) {
        let (s, e) = self.ordered();
        (s.block, e.block)
    }

    /// Heading `level` (1 to 6) on the selected lines, or back to paragraphs.
    pub fn toggle_heading(&mut self, level: u8) -> bool {
        let (from, to) = self.selected_lines();
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = blocks::toggle_heading(&d.blocks, from, to, level);
            d.selection = Some((anchor, head));
        })
    }

    fn toggle_kind(&mut self, kind: BlockKind) -> bool {
        let (from, to) = self.selected_lines();
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = blocks::toggle_block_kind(&d.blocks, from, to, kind);
            d.selection = Some((anchor, head));
        })
    }

    pub fn toggle_code_block(&mut self) -> bool {
        self.toggle_kind(BlockKind::Code)
    }
    pub fn toggle_quote(&mut self) -> bool {
        self.toggle_kind(BlockKind::Quote)
    }
    pub fn toggle_bullet_list(&mut self) -> bool {
        self.toggle_kind(BlockKind::Ul)
    }
    pub fn toggle_numbered_list(&mut self) -> bool {
        self.toggle_kind(BlockKind::Ol)
    }

    // --- alternatives ----------------------------------------------------------------------

    fn selection_for_target(&self) -> (Pos, Pos) {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => self.visual_span(),
            _ => self.ordered(),
        }
    }

    /// What the alternatives panel would work on now.
    pub fn target(&self) -> Option<blocks::Target> {
        let (s, e) = self.selection_for_target();
        blocks::resolve_target(&self.blocks, &self.groups, s, e, None)
    }

    /// Ctrl+Shift+A: makes the target a group (with the text there as its one version) and
    /// returns its id. A group of one is not saved until it has a second version.
    pub fn create_group(&mut self) -> Option<String> {
        self.create_group_inner(None)
    }

    /// Creates or resolves an alternative group at the current caret/selection for a specific scope.
    pub fn create_group_with_scope(&mut self, scope: Scope) -> Option<String> {
        self.create_group_inner(Some(scope))
    }

    fn create_group_inner(&mut self, force_scope: Option<Scope>) -> Option<String> {
        let (s, e) = self.selection_for_target();
        let target = blocks::resolve_target(&self.blocks, &self.groups, s, e, force_scope)?;
        if let Some(vid) = target.vid {
            return Some(vid);
        }
        let made = new_id(&mut || self.rng.next_f64());
        let block = &self.blocks[target.block];
        let mut at = 0;
        let mut swallows = false;
        for piece in &block.runs {
            let end = at + piece.text.len();
            if piece.vid.is_some()
                && (target.scope == Scope::Paragraph || (end > target.start && at < target.end))
            {
                swallows = true;
            }
            at = end;
        }
        let id = made.clone();
        self.change(None, swallows, |d| {
            d.groups.insert(
                id.clone(),
                VariantGroup::new(target.scope, target.text.clone()),
            );
            d.blocks = if target.scope == Scope::Paragraph {
                blocks::set_block_group(&d.blocks, target.block, &id)
            } else {
                blocks::wrap_inline(&d.blocks, target.block, target.start, target.end, &id)
            };
        });
        Some(made)
    }

    /// Releases a single-variant group so closing or rescoping the panel leaves no orphan group.
    pub fn release_singleton_group(&mut self, id: &str) -> bool {
        let Some(group) = self.groups.get(id) else {
            return false;
        };
        if group.variants.len() > 1 {
            return false;
        }
        let id_owned = id.to_string();
        self.change(None, false, |d| {
            d.groups.remove(&id_owned);
            for block in &mut d.blocks {
                if block.vid.as_deref() == Some(id_owned.as_str()) {
                    block.vid = None;
                }
                for run in &mut block.runs {
                    if run.vid.as_deref() == Some(id_owned.as_str()) {
                        run.vid = None;
                    }
                }
            }
        });
        true
    }

    /// Edits the text of version `index` in group `id` live; if it's active, updates the page.
    pub fn edit_variant(&mut self, id: &str, index: usize, text: &str) -> bool {
        let value = crate::chars::trim(text);
        if value.is_empty() {
            return false;
        }
        let Some(group) = self.groups.get(id) else {
            return false;
        };
        if index >= group.variants.len() || group.variants[index] == value {
            return false;
        }
        if group
            .variants
            .iter()
            .enumerate()
            .any(|(i, other)| i != index && other == value)
        {
            return false;
        }
        let is_active = group.active == index;
        let agree = group.scope == Scope::Word;
        let key = format!("edit:{id}:{index}");
        let value_owned = value.to_string();
        self.change(Some(&key), true, |d| {
            if let Some(g) = d.groups.get_mut(id) {
                g.set_text(index, &value_owned);
            }
            if is_active {
                d.blocks = blocks::show_variant(&d.blocks, id, &value_owned, agree).0;
            }
        });
        true
    }

    /// Adds a version to group `id` and shows it. Returns its index, or None when the text is
    /// empty or already a version.
    pub fn add_variant(&mut self, id: &str, text: &str) -> Option<usize> {
        self.add_variant_with(id, text, false, true)
    }

    /// `add_variant` with control over the AI flag and whether the new version shows.
    pub fn add_variant_with(
        &mut self,
        id: &str,
        text: &str,
        ai: bool,
        show: bool,
    ) -> Option<usize> {
        let group = self.groups.get(id)?;
        let count = group.variants.len();
        let mut index = None;
        let key = format!("edit:{id}:{count}");
        self.change(Some(&key), true, |d| {
            let Some(grown) = d.groups.get_mut(id) else {
                return;
            };
            index = grown.add(text, ai);
            let Some(i) = index else { return };
            if !show {
                return;
            }
            grown.set_active(i);
            let shown = grown.variants[i].clone();
            let agree = grown.scope == Scope::Word;
            d.blocks = blocks::show_variant(&d.blocks, id, &shown, agree).0;
        });
        index
    }

    /// Removes version `index` of group `id` (never the last one).
    pub fn remove_variant(&mut self, id: &str, index: usize) -> Option<String> {
        let group = self.groups.get(id)?;
        if group.variants.len() < 2 || index >= group.variants.len() {
            return None;
        }
        let showing = index == group.active;
        let mut removed = None;
        self.change(None, true, |d| {
            let Some(kept) = d.groups.get_mut(id) else {
                return;
            };
            removed = kept.remove(index);
            if showing {
                let shown = kept.shown().to_string();
                let agree = kept.scope == Scope::Word;
                d.blocks = blocks::show_variant(&d.blocks, id, &shown, agree).0;
            }
        });
        removed
    }

    /// Shows version `index` of group `id`. Like the original, which version shows is the
    /// document's state rather than an edit, so this is an undo step only when the swap would
    /// lose ghost text.
    pub fn activate(&mut self, id: &str, index: usize) -> bool {
        let Some(group) = self.groups.get(id) else {
            return false;
        };
        if index >= group.variants.len() || index == group.active {
            return false;
        }
        let to = group.variants[index].clone();
        let agree = group.scope == Scope::Word;
        let Some(was) = blocks::locate_group(&self.blocks, id) else {
            return false;
        };
        let length = self.blocks[was.block].len();
        let loses = self.blocks[was.block]
            .runs
            .iter()
            .any(|r| r.ghost && (was.whole || r.vid.as_deref() == Some(id)));
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, loses, |d| {
            if let Some(g) = d.groups.get_mut(id) {
                g.set_active(index);
            }
            let (shown, end) = blocks::show_variant(&d.blocks, id, &to, agree);
            let grew = shown[was.block].len() as isize - length as isize;
            d.blocks = shown;
            if let Some(end) = end {
                d.selection = Some((
                    blocks::carry_caret(anchor, was, end, grew),
                    blocks::carry_caret(head, was, end, grew),
                ));
            }
        });
        true
    }

    /// Ctrl+N / Ctrl+P: shows the next (`delta` > 0) or previous version of the group at the
    /// caret or picked out by the selection, wrapping around. A caret moves to the end of the
    /// new text (to its start in Vim normal mode); a selection selects the new text.
    pub fn cycle(&mut self, delta: i32) -> bool {
        let Some(vid) = self.stepped_group() else {
            return false;
        };
        let Some(group) = self.groups.get(&vid) else {
            return false;
        };
        let count = group.variants.len() as i64;
        if count < 2 {
            return false;
        }
        let index = (group.active as i64 + delta as i64).rem_euclid(count) as usize;
        let selected = self.mode_has_selection();
        if !self.activate(&vid, index) {
            return false;
        }
        let Some(place) = blocks::locate_group(&self.blocks, &vid) else {
            return true;
        };
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                let text = self.blocks[place.block].text();
                let last = vim::prev_grapheme_offset(&text, place.end, 1).max(place.start);
                self.mode = VimMode::Visual;
                self.vim = VimState {
                    anchor: Pos::new(place.block, place.start),
                    cursor: Pos::new(place.block, last),
                    ..VimState::default()
                };
                self.paint_visual();
            }
            VimMode::Normal => {
                let at = Pos::new(place.block, place.start);
                self.anchor = at;
                self.head = at;
            }
            _ if selected => {
                self.anchor = Pos::new(place.block, place.start);
                self.head = Pos::new(place.block, place.end);
            }
            _ => {}
        }
        true
    }

    fn mode_has_selection(&self) -> bool {
        self.anchor != self.head
    }

    fn stepped_group(&self) -> Option<String> {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                let (s, e) = self.visual_span();
                blocks::group_for_selection(
                    &self.blocks,
                    &self.groups,
                    s,
                    e,
                    Some(vim::clamp_normal(&self.blocks, self.vim.cursor)),
                )
            }
            VimMode::Normal => blocks::group_at_caret(&self.blocks, &self.groups, self.head, true)
                .filter(|v| self.groups.multi(Some(v))),
            _ => {
                let (s, e) = self.ordered();
                if s == e {
                    blocks::group_at_caret(&self.blocks, &self.groups, s, false)
                        .filter(|v| self.groups.multi(Some(v)))
                } else {
                    blocks::group_for_selection(&self.blocks, &self.groups, s, e, None)
                }
            }
        }
    }

    // --- Vim -------------------------------------------------------------------------------

    pub fn vim_mode(&self) -> VimMode {
        self.mode
    }

    /// Turns Vim mode on (in normal mode) or off.
    pub fn set_vim(&mut self, on: bool) {
        if on == (self.mode != VimMode::Off) {
            return;
        }
        self.vim = VimState::default();
        self.goal = None;
        self.goal_x = None;
        if on {
            self.mode = VimMode::Insert;
            self.enter_normal(false);
        } else {
            self.mode = VimMode::Off;
        }
    }

    /// The count and operator typed so far, as the mode indicator shows them.
    pub fn vim_pending(&self) -> String {
        let op = match self.vim.pending_op {
            Some(Operator::Delete) => "d",
            Some(Operator::Change) => "c",
            Some(Operator::Yank) => "y",
            None => "",
        };
        let g = if self.vim.pending_g { "g" } else { "" };
        format!("{}{op}{}{g}", self.vim.op_count, self.vim.count)
    }

    /// The text in the Vim register, and whether it is whole lines.
    pub fn vim_register(&self) -> Option<(&str, bool)> {
        self.register
            .as_ref()
            .map(|r| (r.text.as_str(), r.linewise))
    }

    fn enter_normal(&mut self, step_back: bool) {
        self.goal = None;
        self.goal_x = None;
        let (s, e) = self.ordered();
        let target = if step_back && s == e && s.offset > 0 {
            Pos::new(
                s.block,
                vim::prev_grapheme_offset(&self.blocks[s.block].text(), s.offset, 1),
            )
        } else {
            s
        };
        let at = vim::clamp_normal(&self.blocks, target);
        self.anchor = at;
        self.head = at;
        if self.mode == VimMode::Insert {
            self.history.break_group();
        }
        self.mode = VimMode::Normal;
        self.clear_pending();
    }

    fn enter_insert(&mut self, at: Option<Pos>) {
        self.goal = None;
        self.goal_x = None;
        if let Some(at) = at {
            let at = self.clamp(at);
            self.anchor = at;
            self.head = at;
        }
        if self.mode != VimMode::Insert {
            self.history.break_group();
        }
        self.mode = VimMode::Insert;
        self.clear_pending();
    }

    fn clear_pending(&mut self) {
        self.vim.count.clear();
        self.vim.op_count.clear();
        self.vim.pending_op = None;
        self.vim.pending_g = false;
    }

    fn consume_count(&mut self) -> Option<usize> {
        let n = self.vim.count.parse::<usize>().ok();
        self.clear_pending();
        n
    }

    fn effective_count(&mut self) -> Option<usize> {
        let a = self.vim.op_count.parse::<usize>().ok();
        let b = self.vim.count.parse::<usize>().ok();
        self.clear_pending();
        match (a, b) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1) * b.unwrap_or(1)),
        }
    }

    fn current_pos(&self) -> Pos {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                vim::clamp_normal(&self.blocks, self.vim.cursor)
            }
            _ => vim::clamp_normal(&self.blocks, self.ordered().0),
        }
    }

    fn visual_range(&self) -> VimRange {
        vim::visual_range(
            &self.blocks,
            self.vim.anchor,
            self.vim.cursor,
            self.mode == VimMode::VisualLine,
        )
    }

    fn visual_span(&self) -> (Pos, Pos) {
        vim::range_span(&self.blocks, self.visual_range())
    }

    fn paint_visual(&mut self) {
        let (s, e) = self.visual_span();
        self.anchor = s;
        self.head = e;
    }

    fn move_to(&mut self, pos: Pos) {
        let pos = self.clamp(pos);
        self.anchor = pos;
        self.head = pos;
    }

    fn exit_visual(&mut self, collapse: bool) {
        let at = vim::clamp_normal(&self.blocks, self.vim.cursor);
        self.mode = VimMode::Normal;
        self.clear_pending();
        if collapse {
            self.move_to(at);
        }
    }

    fn toggle_visual(&mut self, linewise: bool) {
        if self.cancel_pending_op() {
            return;
        }
        self.consume_count();
        let wanted = if linewise {
            VimMode::VisualLine
        } else {
            VimMode::Visual
        };
        match self.mode {
            m if m == wanted => self.exit_visual(true),
            VimMode::Visual | VimMode::VisualLine => {
                self.mode = wanted;
                self.paint_visual();
            }
            _ => {
                let at = self.current_pos();
                self.vim.anchor = at;
                self.vim.cursor = at;
                self.mode = wanted;
                self.paint_visual();
            }
        }
    }

    fn cancel_pending_op(&mut self) -> bool {
        if self.mode != VimMode::Normal || self.vim.pending_op.is_none() {
            return false;
        }
        self.clear_pending();
        true
    }

    fn change_blocks(&mut self, blocks: Vec<Block>, caret: Pos, groups: Option<Groups>) -> bool {
        self.change(None, true, |d| {
            d.blocks = blocks;
            if let Some(g) = groups {
                d.groups = g;
            }
            d.selection = Some((caret, caret));
        })
    }

    fn run_operator_on_range(&mut self, op: Operator, range: Option<VimRange>) {
        let Some(range) = range else { return };
        if op == Operator::Yank {
            self.register = Some(vim::yank_range(&self.blocks, range, Some(&self.groups)));
            let start = match range {
                VimRange::Line { from, .. } => {
                    Pos::new(from, vim::first_non_blank(&self.blocks[from].text()))
                }
                VimRange::Char { start, .. } => start,
            };
            let at = vim::clamp_normal(&self.blocks, start);
            self.move_to(at);
            return;
        }
        let for_change = op == Operator::Change;
        let edit = vim::delete_motion_range(&self.blocks, range, for_change, Some(&self.groups));
        self.register = edit.register;
        self.goal = None;
        self.goal_x = None;
        self.change_blocks(edit.blocks, edit.caret, None);
        if for_change {
            self.enter_insert(None);
        }
    }

    fn run_motion(&mut self, motion: Motion) {
        self.goal_x = None;
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            let n = self.consume_count();
            let vertical = matches!(motion, Motion::Down | Motion::Up);
            let (pos, goal) = vim::apply_motion(
                &self.blocks,
                self.current_pos(),
                motion,
                n,
                if vertical { self.goal } else { None },
            );
            self.goal = Some(goal);
            self.vim.cursor = pos;
            self.paint_visual();
            return;
        }
        let pos = self.current_pos();
        if let Some(op) = self.vim.pending_op {
            let n = self.effective_count();
            let range = vim::operator_range(&self.blocks, pos, motion, n, op);
            self.run_operator_on_range(op, range);
            return;
        }
        let n = self.consume_count();
        let keep = matches!(motion, Motion::Down | Motion::Up);
        let (moved, goal) = vim::apply_motion(
            &self.blocks,
            pos,
            motion,
            n,
            if keep { self.goal } else { None },
        );
        self.goal = Some(goal);
        self.move_to(moved);
    }

    fn run_operator(&mut self, op: Operator) {
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            let range = self.visual_range();
            self.mode = VimMode::Normal;
            self.clear_pending();
            self.run_operator_on_range(op, Some(range));
            return;
        }
        match self.vim.pending_op {
            Some(pending) if pending == op => {
                let n = self.effective_count().unwrap_or(1);
                let pos = self.current_pos();
                let to = (pos.block + n - 1).min(self.blocks.len() - 1);
                if op == Operator::Yank {
                    self.register = Some(vim::yank_range(
                        &self.blocks,
                        VimRange::Line {
                            from: pos.block,
                            to,
                        },
                        Some(&self.groups),
                    ));
                } else {
                    let for_change = op == Operator::Change;
                    let edit = vim::delete_lines(
                        &self.blocks,
                        pos.block,
                        to,
                        for_change,
                        Some(&self.groups),
                    );
                    self.register = edit.register;
                    self.goal = None;
                    self.goal_x = None;
                    self.change_blocks(edit.blocks, edit.caret, None);
                    if for_change {
                        self.enter_insert(None);
                    }
                }
            }
            Some(_) => self.clear_pending(),
            None => {
                self.vim.op_count = std::mem::take(&mut self.vim.count);
                self.vim.pending_op = Some(op);
                self.vim.pending_g = false;
            }
        }
    }

    fn run_edit(&mut self) -> Option<(Pos, usize)> {
        if self.cancel_pending_op() {
            return None;
        }
        let n = self.consume_count().unwrap_or(1);
        Some((self.current_pos(), n))
    }

    /// `gj`/`gk`, and `j`/`k` when they follow wrapped lines. Operators and Visual Line mode
    /// keep whole lines, as in the original.
    fn run_wrapped(&mut self, down: bool, layout: Option<&mut dyn VimLayout>) {
        if self.vim.pending_op.is_some() || self.mode == VimMode::VisualLine {
            self.run_motion(if down { Motion::Down } else { Motion::Up });
            return;
        }
        let n = self.consume_count();
        self.wrapped_move(down, n, layout);
    }

    /// `Ctrl+D` / `Ctrl+U`: half a page of wrapped lines down or up, times the count.
    fn run_page(&mut self, down: bool, layout: Option<&mut dyn VimLayout>) {
        if self.cancel_pending_op() {
            return;
        }
        let n = self.consume_count().unwrap_or(1);
        let half = layout
            .as_ref()
            .map_or(self.half_page, |l| l.half_page_lines())
            .max(1);
        self.wrapped_move(down, Some(half.saturating_mul(n)), layout);
    }

    fn wrapped_move(&mut self, down: bool, n: Option<usize>, layout: Option<&mut dyn VimLayout>) {
        let goal = self.goal_x.or(match self.goal {
            Some(None) => Some(f32::INFINITY),
            _ => None,
        });
        let from = self.current_pos();
        let blocks = &self.blocks;
        let (pos, x) = match layout {
            Some(layout) => {
                vim::apply_visual_vertical_motion(blocks, from, down, n, goal, &mut |b| {
                    layout.block_lines(b)
                })
            }
            None => vim::apply_visual_vertical_motion(blocks, from, down, n, goal, &mut |b| {
                vim::logical_lines(&blocks[b])
            }),
        };
        self.goal_x = Some(x);
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            self.vim.cursor = pos;
            self.paint_visual();
        } else {
            self.move_to(pos);
        }
    }

    /// The count typed so far in Vim normal or visual mode (operator count times motion
    /// count), without using it up. The app reads it before a wrapped-line move of its own.
    pub fn vim_count(&self) -> Option<usize> {
        let a = self.vim.op_count.parse::<usize>().ok();
        let b = self.vim.count.parse::<usize>().ok();
        match (a, b) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1) * b.unwrap_or(1)),
        }
    }

    /// Moves the Vim cursor to `byte` in `text()` as a vertical motion would, for an app that
    /// measures wrapped lines itself: it uses up the count, extends a visual selection, and
    /// with a pending operator (`dj`, `yk`) acts on the whole lines from the cursor to there.
    /// Outside normal and visual mode it moves the caret. The kept column stays as it was, so
    /// the app keeps its own x for a run of moves.
    pub fn vim_move_to_byte(&mut self, byte: usize) -> bool {
        let at = self.pos_of(byte);
        match self.mode {
            VimMode::Off | VimMode::Insert => {
                self.history.break_group();
                self.move_to(at);
            }
            VimMode::Visual | VimMode::VisualLine => {
                self.consume_count();
                self.vim.cursor = vim::clamp_normal(&self.blocks, at);
                self.paint_visual();
            }
            VimMode::Normal => {
                let target = vim::clamp_normal(&self.blocks, at);
                if let Some(op) = self.vim.pending_op {
                    self.effective_count();
                    let from = self.current_pos().block;
                    let range = VimRange::Line {
                        from: from.min(target.block),
                        to: from.max(target.block),
                    };
                    self.run_operator_on_range(op, Some(range));
                } else {
                    self.consume_count();
                    self.move_to(target);
                }
            }
        }
        true
    }

    fn normal_key(&mut self, k: Keys, name: &str, layout: Option<&mut dyn VimLayout>) -> bool {
        let visual = matches!(self.mode, VimMode::Visual | VimMode::VisualLine);
        let plain = !k.ctrl && !k.cmd && !k.alt;
        // Counts.
        if plain && name.len() == 1 {
            let ch = name.as_bytes()[0];
            if (b'1'..=b'9').contains(&ch) || (ch == b'0' && !self.vim.count.is_empty()) {
                if self.vim.count.len() < 4 {
                    self.vim.count.push(ch as char);
                }
                return true;
            }
        }
        if self.vim.pending_g {
            self.vim.pending_g = false;
            if plain && name == "g" {
                self.run_motion(Motion::Top);
                return true;
            }
            if plain && (name == "j" || name == "k") {
                self.run_wrapped(name == "j", layout);
                return true;
            }
            self.clear_pending();
            return name != "Escape";
        }
        if k.ctrl && !k.shift && !k.cmd && !k.alt && (name == "d" || name == "u") {
            self.run_page(name == "d", layout);
            return true;
        }
        if plain && (name == "j" || name == "k") && layout.as_ref().is_some_and(|l| l.wrapped_jk())
        {
            self.run_wrapped(name == "j", layout);
            return true;
        }
        let motion = if plain {
            match name {
                "h" | "Left" => Some(Motion::Left),
                "j" | "Down" => Some(Motion::Down),
                "k" | "Up" => Some(Motion::Up),
                "l" | "Right" => Some(Motion::Right),
                "w" => Some(Motion::WordForward),
                "b" => Some(Motion::WordBackward),
                "e" => Some(Motion::WordEnd),
                "0" | "Home" => Some(Motion::LineStart),
                "^" => Some(Motion::FirstNonBlank),
                "$" | "End" => Some(Motion::LineEnd),
                "G" => Some(Motion::Bottom),
                _ => None,
            }
        } else {
            None
        };
        if let Some(m) = motion {
            self.run_motion(m);
            return true;
        }
        if plain && name == "g" {
            self.vim.pending_g = true;
            return true;
        }
        let versions =
            (plain && (name == "Tab")) || (k.ctrl && !k.shift && (name == "n" || name == "p"));
        if versions || (k.shift && name == "Tab" && !k.ctrl && !k.cmd) {
            let delta = if name == "p" || (name == "Tab" && k.shift) {
                -1
            } else {
                1
            };
            self.clear_pending();
            self.cycle(delta);
            return true;
        }
        if name == "Escape" && plain {
            if visual {
                self.exit_visual(true);
            } else {
                self.clear_pending();
            }
            return true;
        }
        if plain {
            match name {
                "d" => self.run_operator(Operator::Delete),
                "x" if visual => self.run_operator(Operator::Delete),
                "c" => self.run_operator(Operator::Change),
                "y" => self.run_operator(Operator::Yank),
                "v" => self.toggle_visual(false),
                "V" => self.toggle_visual(true),
                _ if visual => return self.has_pending_then_clear(),
                "i" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let at = self.current_pos();
                        self.enter_insert(Some(at));
                    }
                }
                "a" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let pos = self.current_pos();
                        let text = self.blocks[pos.block].text();
                        let offset = if text.is_empty() {
                            0
                        } else {
                            vim::next_grapheme_offset(&text, pos.offset, 1)
                        };
                        self.enter_insert(Some(Pos::new(pos.block, offset)));
                    }
                }
                "I" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let pos = self.current_pos();
                        let offset = vim::first_non_blank(&self.blocks[pos.block].text());
                        self.enter_insert(Some(Pos::new(pos.block, offset)));
                    }
                }
                "A" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let pos = self.current_pos();
                        let len = self.blocks[pos.block].len();
                        self.enter_insert(Some(Pos::new(pos.block, len)));
                    }
                }
                "o" | "O" => {
                    if let Some((pos, _)) = self.run_edit() {
                        let (blocks, caret) = if name == "o" {
                            vim::open_line_below(&self.blocks, pos)
                        } else {
                            vim::open_line_above(&self.blocks, pos)
                        };
                        self.change_blocks(blocks, caret, None);
                        self.enter_insert(None);
                    }
                }
                "x" => {
                    if let Some((pos, n)) = self.run_edit()
                        && let Some(edit) = vim::delete_chars(&self.blocks, pos, n)
                    {
                        self.register = edit.register;
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(edit.blocks, edit.caret, None);
                    }
                }
                "p" | "P" => {
                    if let Some((pos, n)) = self.run_edit()
                        && let Some(register) = self.register.clone()
                    {
                        let (blocks, caret, groups) = vim::put_register(
                            &self.blocks,
                            pos,
                            &register,
                            name == "P",
                            n,
                            &self.groups,
                        );
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(blocks, caret, Some(groups));
                    }
                }
                "u" => {
                    if let Some((_, n)) = self.run_edit() {
                        for _ in 0..n {
                            if !self.undo() {
                                break;
                            }
                        }
                        self.goal = None;
                        self.goal_x = None;
                    }
                }
                _ => return self.has_pending_then_clear(),
            }
            return true;
        }
        if k.ctrl && !k.shift && name == "r" && !visual {
            if let Some((_, n)) = self.run_edit() {
                for _ in 0..n {
                    if !self.redo() {
                        break;
                    }
                }
                self.goal = None;
                self.goal_x = None;
            }
            return true;
        }
        if k.ctrl && k.shift && (name == "a" || name == "g") {
            return self.create_group().is_some();
        }
        // Anything else that would type is swallowed: keys are commands here.
        self.global_key(k, name) || (!k.ctrl && !k.cmd)
    }

    fn has_pending_then_clear(&mut self) -> bool {
        self.clear_pending();
        true
    }

    /// Keys the app handles whatever the mode.
    fn global_key(&mut self, k: Keys, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        let cmd_or_ctrl = k.cmd || k.ctrl;
        match () {
            _ if cmd_or_ctrl && !k.alt && n == "z" => {
                if k.shift {
                    self.redo()
                } else {
                    self.undo()
                };
                true
            }
            _ if k.ctrl && !k.shift && !k.alt && n == "/" => {
                self.toggle_ghost();
                true
            }
            _ if cmd_or_ctrl && !k.shift && !k.alt && n == "b" => {
                self.toggle_bold();
                true
            }
            _ if cmd_or_ctrl && !k.shift && !k.alt && n == "i" => {
                self.toggle_italic();
                true
            }
            _ if k.cmd && !k.shift && !k.alt && n == "u" => {
                self.toggle_underline();
                true
            }
            _ if k.cmd && !k.shift && !k.alt && n == "e" => {
                self.toggle_code();
                true
            }
            _ if k.cmd && k.alt && matches!(n.as_str(), "1" | "2" | "3") => {
                self.toggle_heading(n.as_bytes()[0] - b'0');
                true
            }
            _ if k.cmd && k.alt && n == "c" => {
                self.toggle_code_block();
                true
            }
            _ if k.cmd && k.alt && n == "b" => {
                self.toggle_quote();
                true
            }
            _ if k.cmd && k.alt && n == "u" => {
                self.toggle_bullet_list();
                true
            }
            _ if k.cmd && k.alt && n == "o" => {
                self.toggle_numbered_list();
                true
            }
            _ if k.ctrl && k.shift && (n == "a" || n == "g") => {
                self.create_group();
                true
            }
            _ if k.cmd && !k.shift && n == "a" => {
                self.select_all();
                true
            }
            _ => false,
        }
    }

    fn move_caret(&mut self, k: Keys, name: &str) -> bool {
        let (s, e) = self.ordered();
        let head = self.head;
        let text = self.blocks[head.block].text();
        let target = match name {
            "Left" if !k.shift && s != e => s,
            "Right" if !k.shift && s != e => e,
            "Left" if head.offset == 0 => Pos::new(
                head.block.saturating_sub(1),
                if head.block == 0 {
                    0
                } else {
                    self.blocks[head.block - 1].len()
                },
            ),
            "Left" => Pos::new(head.block, vim::prev_grapheme_offset(&text, head.offset, 1)),
            "Right" if head.offset >= text.len() => {
                if head.block + 1 < self.blocks.len() {
                    Pos::new(head.block + 1, 0)
                } else {
                    head
                }
            }
            "Right" => Pos::new(head.block, vim::next_grapheme_offset(&text, head.offset, 1)),
            "Up" | "Down" => {
                let col = crate::chars::graphemes(&text[..head.offset]).len();
                let block = if name == "Up" {
                    head.block.checked_sub(1)
                } else {
                    (head.block + 1 < self.blocks.len()).then_some(head.block + 1)
                };
                match block {
                    None if name == "Up" => Pos::new(0, 0),
                    None => Pos::new(head.block, text.len()),
                    Some(b) => {
                        let t = self.blocks[b].text();
                        let g = crate::chars::graphemes(&t);
                        Pos::new(b, g.get(col).map_or(t.len(), |x| x.start))
                    }
                }
            }
            "Home" => Pos::new(head.block, 0),
            "End" => Pos::new(head.block, text.len()),
            _ => return false,
        };
        self.history.break_group();
        if k.shift {
            self.head = target;
        } else {
            self.anchor = target;
            self.head = target;
        }
        true
    }

    /// A key press, named like `"a"`, `"Shift+Tab"`, `"Ctrl+N"`, `"Cmd+Shift+Z"`, `"Escape"`,
    /// `"Enter"`, `"Backspace"`, `"Delete"`, `"Left"`. Returns whether the editor used it.
    pub fn key(&mut self, chord: &str) -> bool {
        self.key_in(chord, None)
    }

    /// `key`, with the page layout for Vim's wrapped-line motions: `gj`, `gk`, `Ctrl+D`,
    /// `Ctrl+U`, and `j`/`k` when `layout.wrapped_jk()`. Without a layout (`key`) each block
    /// is one line and a half page is `set_vim_half_page` lines.
    pub fn key_with_layout(&mut self, chord: &str, layout: &mut dyn VimLayout) -> bool {
        self.key_in(chord, Some(layout))
    }

    fn key_in(&mut self, chord: &str, layout: Option<&mut dyn VimLayout>) -> bool {
        let (k, name) = parse_chord(chord);
        let name = name.as_str();
        match self.mode {
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => {
                return self.normal_key(k, name, layout);
            }
            VimMode::Insert if name == "Escape" && !k.ctrl && !k.cmd => {
                self.enter_normal(true);
                return true;
            }
            _ => {}
        }
        if self.global_key(k, name) {
            return true;
        }
        let plain = !k.ctrl && !k.cmd && !k.alt;
        match name {
            "Enter" if plain => self.enter(),
            "Backspace" if plain => self.backspace(),
            "Delete" if plain => self.delete_forward(),
            "Tab" if plain && !k.shift => {
                // A tab character over the selection, as one undo step.
                self.replace("\t", None);
                true
            }
            "Tab" if plain => true,
            "n" | "p" if k.ctrl && !k.shift && !k.cmd => {
                let delta = if name == "n" { 1 } else { -1 };
                if !self.cycle(delta) {
                    self.move_caret(Keys::default(), if delta > 0 { "Down" } else { "Up" });
                }
                true
            }
            "Left" | "Right" | "Up" | "Down" | "Home" | "End" if !k.ctrl && !k.cmd => {
                self.move_caret(k, name)
            }
            "Space" if plain => self.insert(" "),
            _ if plain && name.chars().count() == 1 => self.insert(name),
            _ => false,
        }
    }
}

fn parse_chord(chord: &str) -> (Keys, String) {
    let mut k = Keys::default();
    if chord == "+" || chord.chars().count() == 1 {
        return (k, chord.to_string());
    }
    let mut parts: Vec<&str> = chord.split('+').collect();
    let mut name = parts.pop().unwrap_or("").to_string();
    if name.is_empty() && chord.ends_with("++") {
        parts.pop();
        name = "+".into();
    }
    for p in parts {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => k.ctrl = true,
            "cmd" | "meta" | "command" | "super" => k.cmd = true,
            "alt" | "option" | "opt" => k.alt = true,
            "shift" => k.shift = true,
            _ => {}
        }
    }
    let canonical = match name.to_ascii_lowercase().as_str() {
        "esc" | "escape" => "Escape".to_string(),
        "enter" | "return" => "Enter".to_string(),
        "backspace" => "Backspace".to_string(),
        "delete" | "del" => "Delete".to_string(),
        "tab" => "Tab".to_string(),
        "left" | "arrowleft" => "Left".to_string(),
        "right" | "arrowright" => "Right".to_string(),
        "up" | "arrowup" => "Up".to_string(),
        "down" | "arrowdown" => "Down".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "space" => "Space".to_string(),
        _ if name.chars().count() == 1 => {
            if k.ctrl || k.cmd || k.alt {
                name.to_lowercase()
            } else if k.shift {
                name.to_uppercase()
            } else {
                name.clone()
            }
        }
        _ => name.clone(),
    };
    (k, canonical)
}
