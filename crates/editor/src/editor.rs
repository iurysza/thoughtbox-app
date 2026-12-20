//! The editor: the document, its selection, history, alternatives, formatting and Vim, driven
//! through a small API. Offsets in this API are UTF-8 byte offsets into `text()`, the visible
//! text: one line per block, joined by `\n`, without Markdown markers.

#[path = "alternatives_edit.rs"]
mod alternatives_edit;
#[path = "link_edit.rs"]
mod link_edit;
#[path = "snapshot.rs"]
mod snapshot;
#[path = "vim_mode.rs"]
mod vim_mode;

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DOC_ID: AtomicU64 = AtomicU64::new(1);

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
    /// A GFM task-list checkbox item (`true` when checked).
    Task(bool),
    TableHeader,
    TableRow,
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

/// Recorded whenever a Vim yank (`y<motion>`, `yy`, `Y`, Visual `y`) captures text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YankEvent {
    pub range: Range<usize>,
    pub text: String,
    pub linewise: bool,
}

/// Recorded whenever an alternative group switches from one active variant to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleEvent {
    pub vid: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snapshot {
    pub(crate) blocks: Vec<Arc<Block>>,
    pub(crate) groups: Arc<Groups>,
    pub(crate) overflow: Arc<String>,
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
    pending_r: bool,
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

/// The Thoughtbox editor.
#[derive(Clone, Debug)]
pub struct Editor {
    doc_id: u64,
    text_rev: u64,
    content_rev: u64,
    pub(crate) blocks: Vec<Block>,
    block_arcs: Vec<Arc<Block>>,
    pub(crate) groups: Groups,
    pub(crate) groups_arc: Arc<Groups>,
    pub(crate) overflow: String,
    pub(crate) overflow_arc: Arc<String>,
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
    auto_lists: bool,
    note: Option<String>,
    pub(crate) composition: Option<crate::composition::Composition>,
    doc_rev: u64,
    last_yank: Option<YankEvent>,
    pending_open_link: Option<String>,
    pub(crate) last_cycle: Option<CycleEvent>,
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

    /// Reads a saved file (Markdown with its optional `thoughtbox` or legacy `write_on` record).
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
        let block_arcs: Vec<Arc<Block>> = blocks.iter().cloned().map(Arc::new).collect();
        let groups_arc = Arc::new(groups.clone());
        let overflow_arc = Arc::new(state.overflow.clone());
        let mut editor = Editor {
            doc_id: NEXT_DOC_ID.fetch_add(1, Ordering::Relaxed),
            text_rev: 1,
            content_rev: 1,
            blocks,
            block_arcs,
            groups,
            groups_arc,
            overflow: state.overflow,
            overflow_arc,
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
            auto_lists: true,
            note,
            composition: None,
            doc_rev: 0,
            last_yank: None,
            pending_open_link: None,
            last_cycle: None,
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

    pub(crate) fn pos_of(&self, offset: usize) -> Pos {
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

    /// Monotonic counter incremented ONLY when document content actually changes (never on motions).
    pub fn doc_revision(&self) -> u64 {
        self.doc_rev
    }

    /// Takes the most recent Vim yank event (`y<motion>`, `yy`, `Y`, Visual `y`), if any.
    pub fn take_last_yank(&mut self) -> Option<YankEvent> {
        self.last_yank.take()
    }

    /// Takes the most recent `gd` open-link target URL, if any.
    pub fn take_open_link(&mut self) -> Option<String> {
        self.pending_open_link.take()
    }

    /// Takes the most recent alternative-cycling event (`cycle`), if any.
    pub fn take_last_cycle(&mut self) -> Option<CycleEvent> {
        self.last_cycle.take()
    }

    /// Link URL under the current Vim cursor (Normal / Visual) or caret, if any.
    pub fn link_href_at_caret(&self) -> Option<String> {
        let byte = self.vim_cursor();
        if let Some(span) = self
            .spans()
            .into_iter()
            .find(|s| s.href.is_some() && s.range.start <= byte && byte < s.range.end)
        {
            return span.href;
        }
        self.link_target().and_then(|(_, href)| href)
    }

    /// Active byte offset of the Vim cursor (`visual.cursor` in Visual / VisualLine,
    /// caret in Normal / Insert / Off).
    pub fn vim_cursor(&self) -> usize {
        self.offset_of(self.cursor_pos())
    }

    /// Active cursor position as `(block, byte offset within block)`.
    pub fn cursor_pos(&self) -> Pos {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                vim::clamp_normal(&self.blocks, self.vim.cursor)
            }
            VimMode::Normal => vim::clamp_normal(&self.blocks, self.ordered().0),
            _ => self.head,
        }
    }

    /// Converts a UTF-8 byte offset in `text()` to a safely clamped [`Pos`].
    pub fn pos_for_byte(&self, offset: usize) -> Pos {
        self.pos_of(offset)
    }

    /// Restores a collapsed cursor at `pos` (safely clamped to current blocks and UTF-8
    /// boundaries), clearing any active selection. When `force_vim_normal` is true and Vim mode
    /// is enabled, resets cleanly to `VimMode::Normal` (exiting Insert/Visual/pending).
    pub fn restore_cursor_pos(&mut self, pos: Pos, force_vim_normal: bool) {
        let clamped = self.clamp(pos);
        if (clamped, clamped) != (self.anchor, self.head) {
            self.history.break_group();
        }
        self.goal = None;
        self.goal_x = None;
        if self.mode != VimMode::Off && (force_vim_normal || self.mode != VimMode::Insert) {
            let at = vim::clamp_normal(&self.blocks, clamped);
            if self.mode == VimMode::Insert {
                self.history.break_group();
            }
            self.mode = VimMode::Normal;
            self.vim = VimState {
                cursor: at,
                anchor: at,
                ..VimState::default()
            };
            self.anchor = at;
            self.head = at;
        } else {
            self.clear_pending();
            self.anchor = clamped;
            self.head = clamped;
        }
    }

    /// Exits Vim Visual / VisualLine mode back to Normal mode at the visual cursor.
    pub fn exit_vim_visual(&mut self) {
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            self.exit_visual(true);
        }
    }

    /// Syncs Vim Normal cursor/anchor to `self.head` (exiting Visual if active) after an
    /// out-of-band edit such as Overflow stash or use.
    pub(crate) fn sync_vim_cursor_to_head(&mut self) {
        if matches!(
            self.mode,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            let clamped = vim::clamp_normal(&self.blocks, self.head);
            self.mode = VimMode::Normal;
            self.vim = VimState {
                cursor: clamped,
                anchor: clamped,
                ..VimState::default()
            };
            self.anchor = clamped;
            self.head = clamped;
        }
    }

    /// True when the active selection (or Visual span) crosses more than one block.
    pub fn selection_spans_multiple_blocks(&self) -> bool {
        let (s, e) = match self.mode {
            VimMode::Visual | VimMode::VisualLine => self.visual_span(),
            _ => self.ordered(),
        };
        s.block != e.block
    }

    /// The selection as a byte range into `text()`, start before end.
    pub fn selection(&self) -> Range<usize> {
        let (s, e) = self.ordered();
        self.offset_of(s)..self.offset_of(e)
    }

    /// The selection's moving end, as a byte offset.
    pub fn caret(&self) -> usize {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                self.offset_of(vim::clamp_normal(&self.blocks, self.vim.cursor))
            }
            _ => self.offset_of(self.head),
        }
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
        if changed {
            self.content_rev = self.content_rev.wrapping_add(1);
        }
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
                    BlockKind::Task(checked) => LineKind::Task(checked),
                    BlockKind::TableHeader => LineKind::TableHeader,
                    BlockKind::TableRow => LineKind::TableRow,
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
                    group: run
                        .vid
                        .clone()
                        .or_else(|| run.sentence_vid.clone())
                        .or_else(|| block.vid.clone()),
                });
                at = end;
            }
        }
        spans
    }

    /// Groups with more than one version, in document order.
    pub fn alternatives(&self) -> Vec<GroupSpan> {
        if self.groups.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<GroupSpan> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for (i, block) in self.blocks.iter().enumerate() {
            if block.vid.is_none() && !block.runs.iter().any(crate::model::Run::any_vid) {
                continue;
            }
            let start = self.starts[i];
            if let Some(id) = &block.vid
                && seen.insert(id.as_str())
                && let Some(group) = self.groups.get(id)
                && group.variants.len() >= 2
            {
                found.push(GroupSpan {
                    id: id.clone(),
                    range: start..(start + block.len()),
                    scope: group.scope,
                    variants: group.variants.len(),
                    active: group.active,
                    ai: group.is_ai(group.active),
                });
            }
            // Single O(runs) pass over this block to locate every inline group in discovery order.
            let mut inline: Vec<(&str, usize, usize, bool)> = Vec::new();
            let mut at = 0usize;
            for run in &block.runs {
                let run_end = at + run.text.len();
                for entry in &mut inline {
                    if !entry.3 && !run.has_vid(entry.0) {
                        entry.3 = true;
                    }
                }
                for v in [&run.sentence_vid, &run.vid].into_iter().flatten() {
                    if let Some(entry) = inline.iter_mut().find(|e| e.0 == v.as_str()) {
                        if !entry.3 {
                            entry.2 = run_end;
                        }
                    } else {
                        inline.push((v.as_str(), at, run_end, false));
                    }
                }
                at = run_end;
            }
            for (id, rel_start, rel_end, _) in inline {
                if !seen.insert(id) {
                    continue;
                }
                let Some(group) = self.groups.get(id) else {
                    continue;
                };
                if group.variants.len() < 2 {
                    continue;
                }
                found.push(GroupSpan {
                    id: id.to_string(),
                    range: (start + rel_start)..(start + rel_end),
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

    /// Whether typed Markdown turns into formatting (off by default): see `autoformat`.
    pub fn set_autoformat(&mut self, on: bool) {
        self.autoformat = on;
    }

    pub fn autoformat_enabled(&self) -> bool {
        self.autoformat
    }

    /// Whether typing `- `, `1. `, `[ ] `, etc. at line start converts to a list or task item.
    pub fn set_auto_lists(&mut self, on: bool) {
        self.auto_lists = on;
    }

    pub fn auto_lists_enabled(&self) -> bool {
        self.auto_lists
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
        let blocks_same = blocks == self.blocks;
        let groups_same = groups == self.groups;
        let overflow_same = draft.overflow == self.overflow;
        let same = blocks_same && groups_same && overflow_same;
        if !same {
            if record {
                self.record_history_lazy(key);
            }
            if !blocks_same {
                if !self.reviews.is_empty() {
                    self.reviews =
                        review::remap_reviews_blocks(&self.reviews, &self.blocks, &blocks);
                }
                self.update_block_arcs(&blocks);
                self.blocks = blocks;
                self.text_rev = self.text_rev.wrapping_add(1);
            }
            if !groups_same {
                self.groups = groups;
                self.groups_arc = Arc::new(self.groups.clone());
            }
            if !overflow_same {
                self.overflow = draft.overflow;
                self.overflow_arc = Arc::new(self.overflow.clone());
            }
            self.doc_rev = self.doc_rev.wrapping_add(1);
            self.content_rev = self.content_rev.wrapping_add(1);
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
                self.clear_pending();
                let at = vim::clamp_normal(&self.blocks, anchor);
                self.anchor = at;
                self.head = at;
            }
            _ => {
                self.clear_pending();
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
        let pos = self.pos_of(byte);
        let start = self.starts[pos.block];
        start..(start + self.blocks[pos.block].len())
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
        if changed
            && typing
            && ((self.autoformat && text.ends_with(crate::autoformat::is_trigger))
                || (self.auto_lists && text.ends_with(' ')))
        {
            self.apply_autoformat();
        }
        changed
    }

    /// Turns the Markdown just typed before the caret into formatting, as its own undo step,
    /// so one undo brings the typed markers back.
    fn apply_autoformat(&mut self) -> bool {
        let (start, end) = self.ordered();
        if start != end || self.composition.is_some() {
            return false;
        }
        let edit = if self.autoformat {
            crate::autoformat::typed(&self.blocks, start)
        } else if self.auto_lists {
            crate::autoformat::typed_list(&self.blocks, start)
        } else {
            None
        };
        self.step(None, edit)
    }

    /// Pastes plain `text` literally over the selection without Markdown/HTML parsing:
    /// one atomic undo step. Supports normal mode, Vim Insert, and Vim Visual replace.
    pub fn paste(&mut self, text: &str) -> bool {
        self.paste_plain(text)
    }

    /// Pastes plain `text` literally without Markdown/HTML conversion: one atomic undo step.
    pub fn paste_plain(&mut self, text: &str) -> bool {
        if text.is_empty() || self.mode == VimMode::Normal {
            return false;
        }
        let was_visual = matches!(self.mode, VimMode::Visual | VimMode::VisualLine);
        let (start, end) = if was_visual {
            self.visual_span()
        } else {
            self.ordered()
        };
        if !was_visual {
            return self.replace(text, None);
        }
        let text = text.to_string();
        let changed = self.change(None, true, |d| {
            let cut = blocks::delete_range(&d.blocks, start, end);
            let typed = blocks::insert_text(&cut.blocks, cut.caret, &text);
            d.blocks = typed.blocks;
            let caret = vim::clamp_normal(&d.blocks, typed.caret);
            d.selection = Some((caret, caret));
        });
        if changed {
            self.mode = VimMode::Normal;
            self.vim.cursor = self.head;
        }
        changed
    }

    /// Accepts an inline predictive-text completion as its own atomic undo step (`⌘Z` reverts
    /// only the completion and restores the caret right where it was before accepting).
    pub fn accept_completion(&mut self, replace_len: usize, text: &str) -> bool {
        if text.is_empty()
            || matches!(
                self.mode,
                VimMode::Normal | VimMode::Visual | VimMode::VisualLine
            )
        {
            return false;
        }
        let (start, end) = self.ordered();
        if start != end {
            return false;
        }
        let from = if replace_len == 0 {
            end
        } else {
            let block_text = self.blocks[end.block].text();
            let offset = block_text.floor_char_boundary(end.offset.saturating_sub(replace_len));
            blocks::Pos {
                block: end.block,
                offset,
            }
        };
        let text = text.to_string();
        self.change(None, true, |d| {
            let cut = if from < end {
                blocks::delete_range(&d.blocks, from, end)
            } else {
                blocks::BlockEdit {
                    blocks: d.blocks.clone(),
                    caret: end,
                }
            };
            let typed = blocks::insert_text(&cut.blocks, cut.caret, &text);
            d.blocks = typed.blocks;
            d.selection = Some((typed.caret, typed.caret));
        })
    }

    /// Pastes a clipboard payload (HTML or Markdown / plain text) seamlessly as formatted
    /// Thoughtbox blocks/runs in one atomic undo step.
    pub fn paste_rich(&mut self, payload: &crate::paste::ClipboardPayload) -> bool {
        if payload.is_empty() || self.mode == VimMode::Normal {
            return false;
        }
        let Some(parsed) = crate::paste::parse_clipboard_payload(payload) else {
            return false;
        };
        self.paste_parsed(&parsed)
    }

    /// Inserts pre-parsed blocks/runs over the active selection in one atomic undo step.
    pub fn paste_parsed(&mut self, parsed: &crate::paste::ParsedPaste) -> bool {
        if parsed.blocks.is_empty() || self.mode == VimMode::Normal {
            return false;
        }
        let was_visual = matches!(self.mode, VimMode::Visual | VimMode::VisualLine);
        let (start, end) = if was_visual {
            self.visual_span()
        } else {
            self.ordered()
        };
        let changed = self.change(None, true, |d| {
            let mut at = start;
            if start != end {
                let cut = blocks::delete_range(&d.blocks, start, end);
                d.blocks = cut.blocks;
                at = cut.caret;
            }
            let inserted = crate::paste::insert_blocks(&d.blocks, at, parsed);
            d.blocks = inserted.blocks;
            let caret = if was_visual {
                vim::clamp_normal(&d.blocks, inserted.caret)
            } else {
                inserted.caret
            };
            d.selection = Some((caret, caret));
        });
        if changed && was_visual {
            self.mode = VimMode::Normal;
            self.vim.cursor = self.head;
        }
        changed
    }

    pub(crate) fn replace(&mut self, text: &str, key: Option<&str>) -> bool {
        let (start, end) = self.ordered();
        if start.block == end.block
            && !text.contains(['\n', '\r'])
            && self.reviews.is_empty()
            && !block_has_groups(&self.blocks[start.block])
            && !self.blocks[start.block].kind.is_table()
        {
            let block = &self.blocks[start.block];
            let base = if start != end {
                let (left, _) = blocks::split_runs(&block.runs, start.offset);
                let (_, right) = blocks::split_runs(&block.runs, end.offset);
                blocks::with_runs(block.kind, block.vid.as_ref(), [left, right].concat())
            } else {
                block.clone()
            };
            let marks = blocks::marks_at(&base, start.offset);
            let (left, right) = blocks::split_runs(&base.runs, start.offset);
            let kind = if base.kind == BlockKind::Blank {
                BlockKind::P
            } else {
                base.kind
            };
            let typed = blocks::with_runs(
                kind,
                base.vid.as_ref(),
                [left, vec![marks.with_text(text)], right].concat(),
            );
            let caret = Pos::new(start.block, start.offset + text.len());
            return self.commit_single_block(start.block, typed, caret, key);
        }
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

    fn delete_within_single_block(&mut self, from: Pos, to: Pos) -> bool {
        let block = &self.blocks[from.block];
        let (left, _) = blocks::split_runs(&block.runs, from.offset);
        let (_, right) = blocks::split_runs(&block.runs, to.offset);
        let updated = blocks::with_runs(block.kind, block.vid.as_ref(), [left, right].concat());
        self.commit_single_block(from.block, updated, from, Some("delete"))
    }

    fn delete_selection(&mut self) -> bool {
        let (start, end) = self.ordered();
        if start == end {
            return false;
        }
        if start.block == end.block
            && self.reviews.is_empty()
            && !block_has_groups(&self.blocks[start.block])
            && !self.blocks[start.block].kind.is_table()
        {
            return self.delete_within_single_block(start, end);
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
        let block = &self.blocks[start.block];
        let text = block.text();
        if block.kind.is_table() && text.as_bytes().get(start.offset - 1) == Some(&b'\t') {
            return false;
        }
        let from = Pos::new(
            start.block,
            vim::prev_grapheme_offset(&text, start.offset, 1),
        );
        if self.reviews.is_empty() && !block_has_groups(block) && !block.kind.is_table() {
            return self.delete_within_single_block(from, start);
        }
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
        let block = &self.blocks[start.block];
        let len = block.len();
        if start.offset >= len {
            return self.step(None, blocks::merge_forward(&self.blocks, start.block));
        }
        let text = block.text();
        if block.kind.is_table() && text.as_bytes().get(start.offset) == Some(&b'\t') {
            return false;
        }
        let to = Pos::new(
            start.block,
            vim::next_grapheme_offset(&text, start.offset, 1),
        );
        if self.reviews.is_empty() && !block_has_groups(block) && !block.kind.is_table() {
            return self.delete_within_single_block(start, to);
        }
        self.step(
            Some("delete"),
            Some(blocks::delete_range(&self.blocks, start, to)),
        )
    }

    /// True when the caret sits inside a Markdown table block.
    pub fn in_table(&self) -> bool {
        let pos = match self.mode {
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => self.vim.cursor,
            _ => self.head,
        };
        self.blocks
            .get(pos.block)
            .is_some_and(|b| b.kind.is_table())
    }

    /// Moves to the next (`backward == false`) or previous (`backward == true`) table cell.
    /// Tabbing past the last cell of the last row appends a new empty `TableRow`.
    pub fn table_tab(&mut self, backward: bool) -> bool {
        let pos = self.head;
        let Some(edit) = crate::table::tab_navigate(&self.blocks, pos, backward) else {
            return false;
        };
        if edit.blocks.len() != self.blocks.len() {
            return self.step(None, Some(edit));
        }
        self.history.break_group();
        self.anchor = edit.caret;
        self.head = edit.caret;
        true
    }

    /// Inserts an empty starter table (`cols` columns × `rows` total rows) at the caret.
    pub fn insert_table(&mut self, cols: usize, rows: usize) -> bool {
        if self.mode == VimMode::Normal {
            return false;
        }
        let table = crate::table::starter_table(cols, rows);
        let parsed = crate::paste::ParsedPaste {
            blocks: table,
            inline: false,
            rich: true,
        };
        let start_block = self.ordered().0.block;
        if !self.paste_parsed(&parsed) {
            return false;
        }
        // Place caret in the first header cell of the newly inserted table.
        if let Some(idx) = self
            .blocks
            .iter()
            .enumerate()
            .skip(start_block)
            .find_map(|(i, b)| (b.kind == BlockKind::TableHeader).then_some(i))
        {
            let pos = Pos::new(idx, 0);
            self.anchor = pos;
            self.head = pos;
        }
        true
    }

    /// The selected text, or None for a caret.
    pub fn copy(&self) -> Option<String> {
        let (start, end) = match self.mode {
            VimMode::Visual | VimMode::VisualLine => self.visual_span(),
            _ => self.ordered(),
        };
        (start != end).then(|| blocks::extract_text(&self.blocks, start, end))
    }

    /// The selected range serialized as both Markdown/plain text and semantic HTML.
    pub fn copy_rich(&self) -> Option<crate::paste::CopiedSelection> {
        let (start, end) = match self.mode {
            VimMode::Visual | VimMode::VisualLine => self.visual_span(),
            _ => self.ordered(),
        };
        crate::paste::extract_copied_selection(&self.blocks, start, end)
    }

    pub fn cut(&mut self) -> Option<String> {
        let copied = self.copy()?;
        let was_visual = matches!(self.mode, VimMode::Visual | VimMode::VisualLine);
        let (start, end) = if was_visual {
            self.visual_span()
        } else {
            self.ordered()
        };
        self.step(None, Some(blocks::delete_range(&self.blocks, start, end)));
        if was_visual {
            self.mode = VimMode::Normal;
            let clamped = vim::clamp_normal(&self.blocks, self.head);
            self.anchor = clamped;
            self.head = clamped;
            self.vim.cursor = clamped;
        }
        Some(copied)
    }

    /// Cuts the selection and returns both Markdown/plain text and semantic HTML.
    pub fn cut_rich(&mut self) -> Option<crate::paste::CopiedSelection> {
        let copied = self.copy_rich()?;
        let was_visual = matches!(self.mode, VimMode::Visual | VimMode::VisualLine);
        let (start, end) = if was_visual {
            self.visual_span()
        } else {
            self.ordered()
        };
        self.step(None, Some(blocks::delete_range(&self.blocks, start, end)));
        if was_visual {
            self.mode = VimMode::Normal;
            let clamped = vim::clamp_normal(&self.blocks, self.head);
            self.anchor = clamped;
            self.head = clamped;
            self.vim.cursor = clamped;
        }
        Some(copied)
    }

    fn travel(&mut self, undo: bool) -> bool {
        self.clear_pending();
        if undo && !self.history.can_undo() {
            return false;
        }
        if !undo && !self.history.can_redo() {
            return false;
        }
        let current = self.snapshot();
        let entry = if undo {
            self.history.undo_shared(current)
        } else {
            self.history.redo_shared(current)
        };
        let Some(state) = entry else { return false };
        let blocks_changed = self.block_arcs.len() != state.blocks.len()
            || self
                .block_arcs
                .iter()
                .zip(&state.blocks)
                .any(|(a, b)| !Arc::ptr_eq(a, b));
        if blocks_changed {
            if !self.reviews.is_empty() {
                let next_blocks: Vec<Block> = state.blocks.iter().map(|b| (**b).clone()).collect();
                self.reviews =
                    review::remap_reviews_blocks(&self.reviews, &self.blocks, &next_blocks);
                self.blocks = next_blocks;
                self.block_arcs = state.blocks.clone();
                self.text_rev = self.text_rev.wrapping_add(1);
            } else {
                self.restore_snapshot_blocks(&state.blocks);
            }
        }
        if !Arc::ptr_eq(&self.groups_arc, &state.groups) {
            self.groups = (*state.groups).clone();
            self.groups_arc = Arc::clone(&state.groups);
        }
        if !Arc::ptr_eq(&self.overflow_arc, &state.overflow) {
            self.overflow = (*state.overflow).clone();
            self.overflow_arc = Arc::clone(&state.overflow);
        }
        self.content_rev = self.content_rev.wrapping_add(1);
        self.anchor = state.anchor;
        self.head = state.head;
        self.doc_rev = self.doc_rev.wrapping_add(1);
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
    pub fn toggle_task_list(&mut self) -> bool {
        self.toggle_kind(BlockKind::Task(false))
    }
    /// Toggles the checked state of a single task block as an atomic undo step, preserving caret/selection.
    pub fn toggle_task_checked(&mut self, block_idx: usize) -> bool {
        let Some(next) = crate::tasks::toggle_task_checked(&self.blocks, block_idx) else {
            return false;
        };
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = next;
            d.selection = Some((anchor, head));
        })
    }
    /// Flips checked state on selected task blocks; if no tasks are selected, converts the selection to unchecked tasks.
    pub fn toggle_task_checked_at_selection(&mut self) -> bool {
        let (from, to) = self.selected_lines();
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = crate::tasks::toggle_task_checked_range(&d.blocks, from, to);
            d.selection = Some((anchor, head));
        })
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
        self.last_cycle = None;
        let (k, name) = parse_chord(chord);
        let name = name.as_str();
        let is_escape = (name == "Escape" && !k.ctrl && !k.cmd && !k.alt)
            || (k.ctrl && !k.cmd && !k.alt && !k.shift && name == "[");
        match self.mode {
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => {
                return self.normal_key(k, name, layout);
            }
            VimMode::Insert if is_escape => {
                self.enter_normal(true);
                return true;
            }
            VimMode::Insert if k.ctrl && !k.cmd && !k.alt && !k.shift && name == "w" => {
                let (start, end) = self.ordered();
                if start != end {
                    self.delete_selection();
                } else {
                    let edit = crate::vim_ops::delete_word_backward_insert(&self.blocks, start);
                    self.step(Some("delete"), edit);
                }
                return true;
            }
            _ => {}
        }
        let plain = !k.ctrl && !k.cmd && !k.alt;
        match name {
            "Enter" if plain => self.enter(),
            "Backspace" if plain => self.backspace(),
            "Delete" if plain => self.delete_forward(),
            "Tab" if plain && !k.shift => {
                if self.in_table() {
                    return self.table_tab(false);
                }
                // A tab character over the selection, as one undo step.
                self.replace("\t", None);
                true
            }
            "Tab" if plain => {
                if self.in_table() {
                    return self.table_tab(true);
                }
                true
            }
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

fn block_has_groups(block: &Block) -> bool {
    block.vid.is_some() || block.runs.iter().any(crate::model::Run::any_vid)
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

#[cfg(test)]
mod completion_tests {
    use super::*;

    #[test]
    fn accept_completion_is_atomic_undo_for_suffix_and_replacement() {
        let mut ed = Editor::new(String::new());
        ed.insert("meeti");
        assert!(ed.accept_completion(0, "ng"));
        assert_eq!(ed.text(), "meeting");
        assert_eq!(ed.caret(), 7);

        // One undo reverts ONLY the accepted completion, leaving the typed prefix intact.
        assert!(ed.undo());
        assert_eq!(ed.text(), "meeti");
        assert_eq!(ed.caret(), 5);

        // Second undo reverts the typed prefix.
        assert!(ed.undo());
        assert_eq!(ed.text(), "");

        // System text replacement (`omw` -> `On my way!`) replaces preceding bytes atomically.
        ed.insert("omw");
        assert!(ed.accept_completion(3, "On my way!"));
        assert_eq!(ed.text(), "On my way!");
        assert_eq!(ed.caret(), "On my way!".len());
        assert!(ed.undo());
        assert_eq!(ed.text(), "omw");
        assert_eq!(ed.caret(), 3);

        // Refused in Vim Normal mode.
        ed.set_vim(true);
        assert_eq!(ed.vim_mode(), VimMode::Normal);
        assert!(!ed.accept_completion(0, "x"));
        assert_eq!(ed.text(), "omw");
    }
}
