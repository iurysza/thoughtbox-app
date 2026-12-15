//! Vim motions and edits on blocks (the original's `doc/vim.ts`). Offsets are UTF-8 bytes and
//! steps go by grapheme.

use crate::blocks::{Pos, delete_range, extract_runs, extract_text, insert_runs, insert_text};
use crate::chars::{Grapheme, graphemes, is_space, is_vim_word};
use crate::model::{Block, Groups, Run};
use crate::vim_ops::{materialize_block, restore_nested_groups};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Down,
    Up,
    LineStart,
    FirstNonBlank,
    LineEnd,
    WordForward,
    WordBackward,
    WordEnd,
    BigWordForward,
    BigWordBackward,
    BigWordEnd,
    ParagraphForward,
    ParagraphBackward,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimRange {
    Char { start: Pos, end: Pos },
    Line { from: usize, to: usize },
}

/// A yanked or deleted stretch. Linewise registers keep the blocks and their groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub runs: Option<Vec<Vec<Run>>>,
    pub linewise: bool,
    pub blocks: Option<Vec<Block>>,
    pub groups: Option<Groups>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VimEdit {
    pub blocks: Vec<Block>,
    pub caret: Pos,
    pub register: Option<Register>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CharClass {
    Space,
    Word,
    Punct,
}

/// `None` stands for "the end of the line" (Vim's `$` column).
pub type GoalCol = Option<usize>;

pub fn char_class(g: Option<&str>) -> CharClass {
    let Some(g) = g else { return CharClass::Space };
    if g.chars().all(is_space) {
        return CharClass::Space;
    }
    if g.chars().next().is_some_and(is_vim_word) {
        return CharClass::Word;
    }
    CharClass::Punct
}

fn index_at(segs: &[Grapheme], offset: usize) -> usize {
    if segs.is_empty() || offset == 0 {
        return 0;
    }
    segs.iter().rposition(|g| g.start <= offset).unwrap_or(0)
}

pub fn next_grapheme_offset(text: &str, offset: usize, steps: usize) -> usize {
    let segs = graphemes(text);
    if segs.is_empty() {
        return 0;
    }
    if offset >= text.len() {
        return text.len();
    }
    let next = index_at(&segs, offset) + steps.max(1);
    segs.get(next).map_or(text.len(), |g| g.start)
}

pub fn prev_grapheme_offset(text: &str, offset: usize, steps: usize) -> usize {
    let segs = graphemes(text);
    if segs.is_empty() || offset == 0 {
        return 0;
    }
    let n = steps.max(1);
    if offset >= text.len() {
        return segs[segs.len().saturating_sub(n)].start;
    }
    let idx = index_at(&segs, offset);
    let target = if segs[idx].start < offset {
        idx as isize - (n as isize - 1)
    } else {
        idx as isize - n as isize
    };
    segs[target.max(0) as usize].start
}

fn last_grapheme_start(text: &str) -> usize {
    graphemes(text).last().map_or(0, |g| g.start)
}

pub fn first_non_blank(text: &str) -> usize {
    graphemes(text)
        .iter()
        .find(|g| char_class(Some(g.text)) != CharClass::Space)
        .map_or(0, |g| g.start)
}

pub fn clamp_normal(blocks: &[Block], pos: Pos) -> Pos {
    if blocks.is_empty() {
        return Pos::default();
    }
    let block = pos.block.min(blocks.len() - 1);
    let text = blocks[block].text();
    let segs = graphemes(&text);
    if segs.is_empty() {
        return Pos::new(block, 0);
    }
    Pos::new(block, segs[index_at(&segs, pos.offset)].start)
}

pub fn clamp_insert(blocks: &[Block], pos: Pos) -> Pos {
    if blocks.is_empty() {
        return Pos::default();
    }
    let block = pos.block.min(blocks.len() - 1);
    let text = blocks[block].text();
    if pos.offset >= text.len() {
        return Pos::new(block, text.len());
    }
    let segs = graphemes(&text);
    Pos::new(block, segs[index_at(&segs, pos.offset)].start)
}

fn col_of(text: &str, offset: usize) -> usize {
    let segs = graphemes(text);
    if segs.is_empty() {
        0
    } else {
        index_at(&segs, offset)
    }
}

fn offset_at_col(text: &str, col: GoalCol) -> usize {
    let segs = graphemes(text);
    if segs.is_empty() {
        return 0;
    }
    match col {
        None => segs[segs.len() - 1].start,
        Some(c) => segs[c.min(segs.len() - 1)].start,
    }
}

struct WordStep {
    pos: Pos,
    crossed_from: Option<usize>,
    reached_eol: bool,
}

fn step_word_forward(blocks: &[Block], pos: Pos) -> WordStep {
    let text = blocks[pos.block].text();
    let segs = graphemes(&text);
    let last = blocks.len() - 1;
    let next_line = |b: usize| {
        let t = blocks[b].text();
        Pos::new(b, if t.is_empty() { 0 } else { first_non_blank(&t) })
    };
    if segs.is_empty() {
        if pos.block < last {
            return WordStep {
                pos: next_line(pos.block + 1),
                crossed_from: Some(pos.block),
                reached_eol: false,
            };
        }
        return WordStep {
            pos: Pos::new(pos.block, 0),
            crossed_from: None,
            reached_eol: true,
        };
    }
    let mut i = index_at(&segs, pos.offset);
    let cls = char_class(Some(segs[i].text));
    if cls != CharClass::Space {
        while i < segs.len() && char_class(Some(segs[i].text)) == cls {
            i += 1;
        }
    }
    while i < segs.len() && char_class(Some(segs[i].text)) == CharClass::Space {
        i += 1;
    }
    if i < segs.len() {
        return WordStep {
            pos: Pos::new(pos.block, segs[i].start),
            crossed_from: None,
            reached_eol: false,
        };
    }
    if pos.block < last {
        return WordStep {
            pos: next_line(pos.block + 1),
            crossed_from: Some(pos.block),
            reached_eol: false,
        };
    }
    WordStep {
        pos: Pos::new(pos.block, segs[segs.len() - 1].start),
        crossed_from: None,
        reached_eol: true,
    }
}

fn step_word_backward(blocks: &[Block], pos: Pos) -> Pos {
    let mut block = pos.block;
    let mut text = blocks[block].text();
    let mut segs = graphemes(&text);
    let mut i: isize = if segs.is_empty() {
        -1
    } else {
        index_at(&segs, pos.offset) as isize - 1
    };
    while i >= 0 && char_class(Some(segs[i as usize].text)) == CharClass::Space {
        i -= 1;
    }
    if i < 0 {
        if block == 0 {
            return Pos::new(0, 0);
        }
        block -= 1;
        text = blocks[block].text();
        segs = graphemes(&text);
        if segs.is_empty() {
            return Pos::new(block, 0);
        }
        i = segs.len() as isize - 1;
        while i >= 0 && char_class(Some(segs[i as usize].text)) == CharClass::Space {
            i -= 1;
        }
        if i < 0 {
            return Pos::new(block, 0);
        }
    }
    let mut i = i as usize;
    let cls = char_class(Some(segs[i].text));
    while i > 0 && char_class(Some(segs[i - 1].text)) == cls {
        i -= 1;
    }
    Pos::new(block, segs[i].start)
}

fn step_word_end(blocks: &[Block], pos: Pos) -> Pos {
    let mut block = pos.block;
    let mut text = blocks[block].text();
    let mut segs = graphemes(&text);
    let mut i = if segs.is_empty() {
        0
    } else {
        index_at(&segs, pos.offset) + 1
    };
    loop {
        while i < segs.len() && char_class(Some(segs[i].text)) == CharClass::Space {
            i += 1;
        }
        if i < segs.len() {
            break;
        }
        if block >= blocks.len() - 1 {
            return Pos::new(block, segs.last().map_or(0, |g| g.start));
        }
        block += 1;
        text = blocks[block].text();
        segs = graphemes(&text);
        i = 0;
    }
    let cls = char_class(Some(segs[i].text));
    while i + 1 < segs.len() && char_class(Some(segs[i + 1].text)) == cls {
        i += 1;
    }
    Pos::new(block, segs[i].start)
}

/// Where a motion lands from `pos`, and the column to keep for vertical moves.
pub fn apply_motion(
    blocks: &[Block],
    pos: Pos,
    motion: Motion,
    count: Option<usize>,
    goal: Option<GoalCol>,
) -> (Pos, GoalCol) {
    let from = clamp_normal(blocks, pos);
    let n = count.unwrap_or(1).max(1);
    let last = blocks.len().saturating_sub(1);
    let text = blocks[from.block].text();
    let col_at = |p: Pos| Some(col_of(&blocks[p.block].text(), p.offset));
    match motion {
        Motion::Left => {
            let next = Pos::new(from.block, prev_grapheme_offset(&text, from.offset, n));
            (next, col_at(next))
        }
        Motion::Right => {
            let segs = graphemes(&text);
            if segs.is_empty() {
                return (Pos::new(from.block, 0), Some(0));
            }
            let idx = (index_at(&segs, from.offset) + n).min(segs.len() - 1);
            (Pos::new(from.block, segs[idx].start), Some(idx))
        }
        Motion::Down | Motion::Up => {
            let want = goal.unwrap_or_else(|| Some(col_of(&text, from.offset)));
            let block = if motion == Motion::Down {
                (from.block + n).min(last)
            } else {
                from.block.saturating_sub(n)
            };
            (
                Pos::new(block, offset_at_col(&blocks[block].text(), want)),
                want,
            )
        }
        Motion::LineStart => (Pos::new(from.block, 0), Some(0)),
        Motion::FirstNonBlank => {
            let p = Pos::new(from.block, first_non_blank(&text));
            (p, col_at(p))
        }
        Motion::LineEnd => {
            let block = (from.block + n - 1).min(last);
            (
                Pos::new(block, last_grapheme_start(&blocks[block].text())),
                None,
            )
        }
        Motion::WordForward => {
            let mut at = from;
            for _ in 0..n {
                at = step_word_forward(blocks, at).pos;
            }
            (at, col_at(at))
        }
        Motion::WordBackward => {
            let mut at = from;
            for _ in 0..n {
                at = step_word_backward(blocks, at);
            }
            (at, col_at(at))
        }
        Motion::WordEnd => {
            let mut at = from;
            for _ in 0..n {
                at = step_word_end(blocks, at);
            }
            (at, col_at(at))
        }
        Motion::BigWordForward => {
            let mut at = from;
            for _ in 0..n {
                at = crate::vim_ops::step_big_word_forward(blocks, at).pos;
            }
            (at, col_at(at))
        }
        Motion::BigWordBackward => {
            let mut at = from;
            for _ in 0..n {
                at = crate::vim_ops::step_big_word_backward(blocks, at);
            }
            (at, col_at(at))
        }
        Motion::BigWordEnd => {
            let mut at = from;
            for _ in 0..n {
                at = crate::vim_ops::step_big_word_end(blocks, at);
            }
            (at, col_at(at))
        }
        Motion::ParagraphForward => {
            let at = crate::vim_ops::step_paragraph_forward(blocks, from, n);
            (at, col_at(at))
        }
        Motion::ParagraphBackward => {
            let at = crate::vim_ops::step_paragraph_backward(blocks, from, n);
            (at, col_at(at))
        }
        Motion::Top | Motion::Bottom => {
            let block = match (motion, count) {
                (Motion::Top, c) => c.unwrap_or(1).saturating_sub(1).min(last),
                (_, Some(c)) => c.saturating_sub(1).min(last),
                _ => last,
            };
            let p = Pos::new(block, first_non_blank(&blocks[block].text()));
            (p, col_at(p))
        }
    }
}

/// The range an operator with `motion` covers, or None when it covers nothing.
pub fn operator_range(
    blocks: &[Block],
    pos: Pos,
    motion: Motion,
    count: Option<usize>,
    op: Operator,
) -> Option<VimRange> {
    let from = clamp_normal(blocks, pos);
    let n = count.unwrap_or(1).max(1);
    let last = blocks.len().saturating_sub(1);
    let text = blocks[from.block].text();
    let ordered = |a: Pos, b: Pos| if b < a { (b, a) } else { (a, b) };
    match motion {
        Motion::Down => Some(VimRange::Line {
            from: from.block,
            to: (from.block + n).min(last),
        }),
        Motion::Up => Some(VimRange::Line {
            from: from.block.saturating_sub(n),
            to: from.block,
        }),
        Motion::Top | Motion::Bottom => {
            let target = match (motion, count) {
                (Motion::Top, c) => c.unwrap_or(1).saturating_sub(1).min(last),
                (_, Some(c)) => c.saturating_sub(1).min(last),
                _ => last,
            };
            Some(VimRange::Line {
                from: from.block.min(target),
                to: from.block.max(target),
            })
        }
        Motion::Left => (from.offset > 0).then(|| VimRange::Char {
            start: Pos::new(from.block, prev_grapheme_offset(&text, from.offset, n)),
            end: from,
        }),
        Motion::Right => {
            if text.is_empty() {
                return None;
            }
            let end = next_grapheme_offset(&text, from.offset, n);
            (end > from.offset).then(|| VimRange::Char {
                start: from,
                end: Pos::new(from.block, end),
            })
        }
        Motion::LineStart => (from.offset > 0).then(|| VimRange::Char {
            start: Pos::new(from.block, 0),
            end: from,
        }),
        Motion::FirstNonBlank => {
            let target = Pos::new(from.block, first_non_blank(&text));
            if target == from {
                return None;
            }
            let (start, end) = ordered(from, target);
            Some(VimRange::Char { start, end })
        }
        Motion::LineEnd => {
            if blocks[from.block].kind.is_table() && n == 1 {
                let cell = crate::table::cell_bounds_at(&text, from.offset);
                let end = Pos::new(from.block, cell.end);
                return (end > from).then_some(VimRange::Char { start: from, end });
            }
            let block = (from.block + n - 1).min(last);
            let end = Pos::new(block, blocks[block].len());
            (end != from).then_some(VimRange::Char { start: from, end })
        }
        Motion::WordBackward => {
            let (target, _) = apply_motion(blocks, from, Motion::WordBackward, Some(n), None);
            (target != from).then_some(VimRange::Char {
                start: target,
                end: from,
            })
        }
        Motion::WordEnd => {
            if text.is_empty() && from.block == last {
                return None;
            }
            let (target, _) = apply_motion(blocks, from, Motion::WordEnd, Some(n), None);
            let end = Pos::new(
                target.block,
                next_grapheme_offset(&blocks[target.block].text(), target.offset, 1),
            );
            (end > from).then_some(VimRange::Char { start: from, end })
        }
        Motion::BigWordBackward => {
            let (target, _) = apply_motion(blocks, from, Motion::BigWordBackward, Some(n), None);
            (target != from).then_some(VimRange::Char {
                start: target,
                end: from,
            })
        }
        Motion::BigWordEnd => {
            if text.is_empty() && from.block == last {
                return None;
            }
            let (target, _) = apply_motion(blocks, from, Motion::BigWordEnd, Some(n), None);
            let end = Pos::new(
                target.block,
                next_grapheme_offset(&blocks[target.block].text(), target.offset, 1),
            );
            (end > from).then_some(VimRange::Char { start: from, end })
        }
        Motion::BigWordForward => crate::vim_ops::big_word_forward_range(blocks, from, n, op),
        Motion::ParagraphForward => crate::vim_ops::paragraph_operator_range(blocks, from, true, n),
        Motion::ParagraphBackward => {
            crate::vim_ops::paragraph_operator_range(blocks, from, false, n)
        }
        Motion::WordForward => {
            let segs = graphemes(&text);
            let seg = segs.get(index_at(&segs, from.offset));
            // `cw` on a word changes to its end, keeping trailing spaces (like `ce`).
            if op == Operator::Change
                && seg.is_some_and(|g| char_class(Some(g.text)) != CharClass::Space)
            {
                let mut at = from;
                for _ in 0..n - 1 {
                    at = step_word_forward(blocks, at).pos;
                }
                let at_text = blocks[at.block].text();
                let at_segs = graphemes(&at_text);
                let idx = index_at(&at_segs, at.offset);
                if !at_segs.is_empty() && char_class(Some(at_segs[idx].text)) != CharClass::Space {
                    let cls = char_class(Some(at_segs[idx].text));
                    let mut end = idx;
                    while end < at_segs.len() && char_class(Some(at_segs[end].text)) == cls {
                        end += 1;
                    }
                    return Some(VimRange::Char {
                        start: from,
                        end: Pos::new(at.block, at_segs[end - 1].end),
                    });
                }
                let target = step_word_end(blocks, at);
                let end = Pos::new(
                    target.block,
                    next_grapheme_offset(&blocks[target.block].text(), target.offset, 1),
                );
                return (end != from).then_some(VimRange::Char { start: from, end });
            }
            let mut at = from;
            let mut last_step = None;
            for _ in 0..n {
                let step = step_word_forward(blocks, at);
                at = step.pos;
                last_step = Some(step);
            }
            let step = last_step?;
            if step.reached_eol {
                let end = Pos::new(at.block, blocks[at.block].len());
                return (end != from).then_some(VimRange::Char { start: from, end });
            }
            // When the last step crosses onto a new line, stop at the end of the line it left.
            if let Some(prev) = step.crossed_from {
                let end = Pos::new(prev, blocks[prev].len());
                return Some(VimRange::Char {
                    start: from,
                    end: if end == from { at } else { end },
                });
            }
            (at != from).then_some(VimRange::Char {
                start: from,
                end: at,
            })
        }
    }
}

pub fn visual_range(blocks: &[Block], anchor: Pos, cursor: Pos, linewise: bool) -> VimRange {
    let a = clamp_normal(blocks, anchor);
    let c = clamp_normal(blocks, cursor);
    if linewise {
        return VimRange::Line {
            from: a.block.min(c.block),
            to: a.block.max(c.block),
        };
    }
    let (start, last) = if c < a { (c, a) } else { (a, c) };
    let text = blocks[last.block].text();
    let end = if text.is_empty() {
        0
    } else {
        next_grapheme_offset(&text, last.offset, 1)
    };
    VimRange::Char {
        start,
        end: Pos::new(last.block, end),
    }
}

pub fn range_span(blocks: &[Block], range: VimRange) -> (Pos, Pos) {
    match range {
        VimRange::Line { from, to } => (Pos::new(from, 0), Pos::new(to, blocks[to].len())),
        VimRange::Char { start, end } => (start, end),
    }
}

fn lines_of(blocks: &[Block], from: usize, to: usize, groups: Option<&Groups>) -> Register {
    let mut saved = Vec::new();
    let mut runs = Vec::new();
    let mut texts = Vec::new();
    let mut saved_groups = Groups::default();
    for b in from..=to {
        let block = &blocks[b];
        saved.push(block.clone());
        if let Some(groups) = groups {
            for v in std::iter::once(&block.vid)
                .chain(block.runs.iter().flat_map(|r| [&r.sentence_vid, &r.vid]))
                .flatten()
            {
                if let Some(g) = groups.get(v) {
                    saved_groups.insert(v.clone(), g.clone());
                }
            }
        }
        runs.push(extract_runs(blocks, Pos::new(b, 0), Pos::new(b, block.len())).remove(0));
        texts.push(block.text());
    }
    if let Some(groups) = groups {
        let visible = saved_groups.iter().map(|(id, _)| id.to_owned()).collect();
        restore_nested_groups(visible, groups, &mut saved_groups);
    }
    Register {
        text: texts.join("\n"),
        runs: Some(runs),
        linewise: true,
        blocks: Some(saved),
        groups: Some(saved_groups),
    }
}

pub fn yank_range(blocks: &[Block], range: VimRange, groups: Option<&Groups>) -> Register {
    match range {
        VimRange::Line { from, to } => lines_of(blocks, from, to, groups),
        VimRange::Char { start, end } => Register {
            text: extract_text(blocks, start, end),
            runs: Some(extract_runs(blocks, start, end)),
            linewise: false,
            blocks: None,
            groups: None,
        },
    }
}

pub fn delete_lines(
    blocks: &[Block],
    from: usize,
    to: usize,
    for_change: bool,
    groups: Option<&Groups>,
) -> VimEdit {
    let start = from.min(blocks.len() - 1);
    let end = to.clamp(start, blocks.len() - 1);
    let register = lines_of(blocks, start, end, groups);
    if for_change {
        let replacement = if blocks[start].kind.is_table() {
            let ncols = crate::table::cell_count(&blocks[start].text());
            crate::table::empty_row(
                blocks[start].kind,
                ncols,
                blocks[start].table_aligns.clone(),
            )
        } else {
            Block::blank()
        };
        let next = [&blocks[..start], &[replacement], &blocks[end + 1..]].concat();
        return VimEdit {
            blocks: next,
            caret: Pos::new(start, 0),
            register: Some(register),
        };
    }
    let mut remaining = [&blocks[..start], &blocks[end + 1..]].concat();
    if blocks[start].kind == crate::model::BlockKind::TableHeader
        && let Some(promoted) = remaining.get_mut(start)
        && promoted.kind == crate::model::BlockKind::TableRow
    {
        promoted.kind = crate::model::BlockKind::TableHeader;
        promoted.table_aligns = blocks[start].table_aligns.clone();
    }
    if remaining.is_empty() {
        return VimEdit {
            blocks: vec![Block::blank()],
            caret: Pos::default(),
            register: Some(register),
        };
    }
    let block = start.min(remaining.len() - 1);
    let caret = Pos::new(block, first_non_blank(&remaining[block].text()));
    VimEdit {
        blocks: remaining,
        caret,
        register: Some(register),
    }
}

pub fn delete_motion_range(
    blocks: &[Block],
    range: VimRange,
    for_change: bool,
    groups: Option<&Groups>,
) -> VimEdit {
    match range {
        VimRange::Line { from, to } => delete_lines(blocks, from, to, for_change, groups),
        VimRange::Char { start, end } => {
            let register = yank_range(blocks, range, groups);
            let cut = delete_range(blocks, start, end);
            let caret = if for_change {
                cut.caret
            } else {
                clamp_normal(&cut.blocks, cut.caret)
            };
            VimEdit {
                blocks: cut.blocks,
                caret,
                register: Some(register),
            }
        }
    }
}

pub fn delete_chars(blocks: &[Block], pos: Pos, count: usize) -> Option<VimEdit> {
    let from = clamp_normal(blocks, pos);
    let block = &blocks[from.block];
    let text = block.text();
    if text.is_empty() {
        return None;
    }
    if block.kind.is_table() {
        if text.as_bytes().get(from.offset) == Some(&b'\t') {
            return None;
        }
        let cell_end = crate::table::cell_bounds_at(&text, from.offset).end;
        let end_off = next_grapheme_offset(&text, from.offset, count.max(1)).min(cell_end);
        if end_off <= from.offset {
            return None;
        }
        return Some(delete_motion_range(
            blocks,
            VimRange::Char {
                start: from,
                end: Pos::new(from.block, end_off),
            },
            false,
            None,
        ));
    }
    let end = Pos::new(
        from.block,
        next_grapheme_offset(&text, from.offset, count.max(1)),
    );
    Some(delete_motion_range(
        blocks,
        VimRange::Char { start: from, end },
        false,
        None,
    ))
}

/// `p` / `P`. Returns the blocks, the caret and, for linewise puts, the groups with any the
/// register brought back.
pub fn put_register(
    blocks: &[Block],
    pos: Pos,
    register: &Register,
    before: bool,
    count: usize,
    groups: &Groups,
) -> (Vec<Block>, Pos, Groups) {
    let from = clamp_normal(blocks, pos);
    let n = count.max(1);
    if register.linewise {
        let mut next_groups = groups.clone();
        let mut added = Vec::new();
        for _ in 0..n {
            match &register.blocks {
                Some(saved) => added.extend(
                    saved
                        .iter()
                        .map(|b| materialize_block(b, register.groups.as_ref(), &mut next_groups)),
                ),
                None => {
                    let lines: Vec<Vec<Run>> = register.runs.clone().unwrap_or_else(|| {
                        register
                            .text
                            .split('\n')
                            .map(|l| {
                                if l.is_empty() {
                                    vec![]
                                } else {
                                    vec![Run::plain(l)]
                                }
                            })
                            .collect()
                    });
                    added.extend(lines.into_iter().map(|runs| {
                        if runs.is_empty() {
                            Block::blank()
                        } else {
                            Block::new(crate::model::BlockKind::P, runs)
                        }
                    }));
                }
            }
        }
        let at = if before { from.block } else { from.block + 1 };
        let next = [&blocks[..at], &added[..], &blocks[at..]].concat();
        let caret = Pos::new(at, first_non_blank(&next[at].text()));
        return (next, caret, next_groups);
    }
    let text = blocks[from.block].text();
    let insert_at = if before || text.is_empty() {
        from
    } else {
        Pos::new(from.block, next_grapheme_offset(&text, from.offset, 1))
    };
    let mut next = blocks.to_vec();
    let mut caret = insert_at;
    for _ in 0..n {
        let placed = match &register.runs {
            Some(runs) => insert_runs(&next, caret, runs),
            None => insert_text(&next, caret, &register.text),
        };
        next = placed.blocks;
        caret = placed.caret;
    }
    let dest = next[caret.block].text();
    let land = if caret.offset > 0 {
        Pos::new(caret.block, prev_grapheme_offset(&dest, caret.offset, 1))
    } else {
        caret
    };
    let caret = clamp_normal(&next, land);
    (next, caret, groups.clone())
}

pub fn open_line_below(blocks: &[Block], pos: Pos) -> (Vec<Block>, Pos) {
    let from = clamp_normal(blocks, pos);
    let inserted = if blocks[from.block].kind.is_table() {
        let ncols = crate::table::cell_count(&blocks[from.block].text());
        crate::table::empty_row(crate::model::BlockKind::TableRow, ncols, Vec::new())
    } else {
        Block::blank()
    };
    let next = [
        &blocks[..=from.block],
        &[inserted],
        &blocks[from.block + 1..],
    ]
    .concat();
    (next, Pos::new(from.block + 1, 0))
}

pub fn open_line_above(blocks: &[Block], pos: Pos) -> (Vec<Block>, Pos) {
    let from = clamp_normal(blocks, pos);
    let inserted = if blocks[from.block].kind == crate::model::BlockKind::TableRow {
        let ncols = crate::table::cell_count(&blocks[from.block].text());
        crate::table::empty_row(crate::model::BlockKind::TableRow, ncols, Vec::new())
    } else {
        Block::blank()
    };
    let next = [&blocks[..from.block], &[inserted], &blocks[from.block..]].concat();
    (next, Pos::new(from.block, 0))
}

// --- wrapped lines ----------------------------------------------------------------------------

/// One character box on a laid-out line: its UTF-8 byte offset in the block's text and where
/// it sits across the line, in any unit the layout uses (pixels in the app).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualItem {
    pub offset: usize,
    pub left: f32,
    pub width: f32,
}

/// One wrapped line of a block as laid out on screen. `left` is where an empty line starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualLine {
    pub left: f32,
    pub items: Vec<VisualItem>,
}

/// A character box with its vertical place, as a layout measures it, for `group_visual_lines`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualBox {
    pub offset: usize,
    pub left: f32,
    pub width: f32,
    pub top: f32,
    pub height: f32,
}

/// The page layout Vim's wrapped-line motions read (`gj`, `gk`, `Ctrl+D`, `Ctrl+U`, and `j`
/// and `k` when they follow wrapped lines). The app implements it over its text layout.
pub trait VimLayout {
    /// The wrapped lines of block `block` as laid out now, top to bottom. Offsets are UTF-8
    /// bytes into the block's text. An empty list reads as one empty line.
    fn block_lines(&mut self, block: usize) -> Vec<VisualLine>;

    /// How many lines `Ctrl+D` and `Ctrl+U` move: half the visible page.
    fn half_page_lines(&self) -> usize;

    /// Whether plain `j` and `k` move by wrapped lines too (the original's Vim visual lines
    /// setting). Operators and Visual Line mode keep whole lines either way.
    fn wrapped_jk(&self) -> bool {
        false
    }
}

/// Groups character boxes into lines: a box whose top is within half a line of the previous
/// line's joins it (the original's `groupVisualLines`).
pub fn group_visual_lines(items: &[VisualBox]) -> Vec<VisualLine> {
    if items.is_empty() {
        return vec![VisualLine::default()];
    }
    let mut lines: Vec<(f32, f32, VisualLine)> = Vec::new();
    for item in items {
        let entry = VisualItem {
            offset: item.offset,
            left: item.left,
            width: item.width,
        };
        match lines.last_mut() {
            Some((top, height, line))
                if (item.top - *top).abs() <= height.max(item.height) * 0.5 =>
            {
                line.items.push(entry);
            }
            _ => lines.push((
                item.top,
                item.height,
                VisualLine {
                    left: item.left,
                    items: vec![entry],
                },
            )),
        }
    }
    lines.into_iter().map(|(_, _, line)| line).collect()
}

/// The offset on `line` nearest `target_x` (by box centre); infinity is the last box.
pub fn pick_visual_line_offset(line: Option<&VisualLine>, target_x: f32) -> usize {
    let Some(items) = line.map(|l| &l.items).filter(|i| !i.is_empty()) else {
        return 0;
    };
    if target_x == f32::INFINITY {
        return items[items.len() - 1].offset;
    }
    let centre = |i: &VisualItem| (i.left + i.width / 2.0 - target_x).abs();
    let mut best = &items[0];
    for item in &items[1..] {
        if centre(item) < centre(best) - 1e-6 {
            best = item;
        }
    }
    best.offset
}

/// A block as one unwrapped line with each grapheme one unit wide: what wrapped-line motions
/// see with no layout, where they act like `j` and `k`.
pub fn logical_lines(block: &Block) -> Vec<VisualLine> {
    let text = block.text();
    vec![VisualLine {
        left: 0.0,
        items: graphemes(&text)
            .iter()
            .enumerate()
            .map(|(col, g)| VisualItem {
                offset: g.start,
                left: col as f32,
                width: 1.0,
            })
            .collect(),
    }]
}

/// Where `count` wrapped lines down (or up) from `pos` lands, and the x to keep for the next
/// vertical move (the original's `applyVisualVerticalMotion`). `goal_x` infinity keeps to
/// the line end, as after `$`.
pub fn apply_visual_vertical_motion(
    blocks: &[Block],
    pos: Pos,
    down: bool,
    count: Option<usize>,
    goal_x: Option<f32>,
    measure: &mut dyn FnMut(usize) -> Vec<VisualLine>,
) -> (Pos, f32) {
    let from = clamp_normal(blocks, pos);
    let n = count.unwrap_or(1).max(1);
    let mut cache: Vec<(usize, Vec<VisualLine>)> = Vec::new();
    let mut lines_of = |block: usize| -> Vec<VisualLine> {
        if let Some((_, lines)) = cache.iter().find(|(b, _)| *b == block) {
            return lines.clone();
        }
        let mut lines = measure(block);
        if lines.is_empty() {
            lines.push(VisualLine::default());
        }
        cache.push((block, lines.clone()));
        lines
    };
    let mut block = from.block;
    let mut lines = lines_of(block);
    let mut line_idx = 0;
    let mut current: Option<VisualItem> = None;
    'exact: for (i, line) in lines.iter().enumerate() {
        for item in &line.items {
            if item.offset == from.offset {
                line_idx = i;
                current = Some(*item);
                break 'exact;
            }
        }
    }
    if current.is_none() {
        for (i, line) in lines.iter().enumerate() {
            for item in &line.items {
                if item.offset <= from.offset {
                    line_idx = i;
                    current = Some(*item);
                }
            }
        }
    }
    let want_x = goal_x.unwrap_or_else(|| match current {
        Some(item) => item.left + item.width / 2.0,
        None => lines.get(line_idx).map_or(0.0, |l| l.left),
    });
    let mut moved = false;
    for _ in 0..n {
        if down {
            if line_idx + 1 < lines.len() {
                line_idx += 1;
            } else if block + 1 < blocks.len() {
                block += 1;
                lines = lines_of(block);
                line_idx = 0;
            } else {
                break;
            }
        } else if line_idx > 0 {
            line_idx -= 1;
        } else if block > 0 {
            block -= 1;
            lines = lines_of(block);
            line_idx = lines.len() - 1;
        } else {
            break;
        }
        moved = true;
    }
    if !moved {
        return (from, want_x);
    }
    let offset = pick_visual_line_offset(lines.get(line_idx), want_x);
    (clamp_normal(blocks, Pos::new(block, offset)), want_x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::with_runs;
    use crate::model::BlockKind;

    fn doc(lines: &[&str]) -> Vec<Block> {
        lines
            .iter()
            .map(|l| with_runs(BlockKind::P, None, vec![Run::plain(*l)]))
            .collect()
    }

    #[test]
    fn word_motions() {
        let blocks = doc(&["one two-three", "four"]);
        let (p, _) = apply_motion(&blocks, Pos::new(0, 0), Motion::WordForward, None, None);
        assert_eq!(p, Pos::new(0, 4));
        let (p, _) = apply_motion(&blocks, Pos::new(0, 4), Motion::WordForward, Some(3), None);
        assert_eq!(p, Pos::new(1, 0));
        let (p, _) = apply_motion(&blocks, Pos::new(0, 4), Motion::WordEnd, None, None);
        assert_eq!(p, Pos::new(0, 6));
        assert_eq!(
            operator_range(
                &blocks,
                Pos::new(0, 8),
                Motion::WordForward,
                None,
                Operator::Delete
            ),
            Some(VimRange::Char {
                start: Pos::new(0, 8),
                end: Pos::new(0, 13)
            })
        );
        assert_eq!(
            operator_range(
                &blocks,
                Pos::new(0, 0),
                Motion::WordForward,
                None,
                Operator::Change
            ),
            Some(VimRange::Char {
                start: Pos::new(0, 0),
                end: Pos::new(0, 3)
            })
        );
    }

    /// "aaaa bbbb" wrapped after "aaaa " into two lines of five units.
    fn wrapped(block: &Block) -> Vec<VisualLine> {
        let text = block.text();
        let g = graphemes(&text);
        let mut lines = vec![VisualLine::default(), VisualLine::default()];
        for (i, seg) in g.iter().enumerate() {
            let (line, col) = (i / 5, i % 5);
            lines[line.min(1)].items.push(VisualItem {
                offset: seg.start,
                left: col as f32,
                width: 1.0,
            });
        }
        lines.retain(|l| !l.items.is_empty());
        lines
    }

    #[test]
    fn wrapped_line_motions() {
        let blocks = doc(&["aaaa bbbb", "cc", ""]);
        let mut measure = |b: usize| wrapped(&blocks[b]);
        let (p, x) =
            apply_visual_vertical_motion(&blocks, Pos::new(0, 2), true, None, None, &mut measure);
        assert_eq!((p, x), (Pos::new(0, 7), 2.5));
        let (p, x) = apply_visual_vertical_motion(&blocks, p, true, None, Some(x), &mut measure);
        assert_eq!((p, x), (Pos::new(1, 1), 2.5));
        let (p, _) =
            apply_visual_vertical_motion(&blocks, p, false, Some(2), Some(x), &mut measure);
        assert_eq!(p, Pos::new(0, 2));
        let (p, _) = apply_visual_vertical_motion(
            &blocks,
            Pos::new(0, 0),
            true,
            Some(9),
            None,
            &mut measure,
        );
        assert_eq!(p, Pos::new(2, 0));
        let (p, _) =
            apply_visual_vertical_motion(&blocks, Pos::new(0, 0), false, None, None, &mut measure);
        assert_eq!(p, Pos::new(0, 0));
        let (p, _) = apply_visual_vertical_motion(
            &blocks,
            Pos::new(1, 0),
            false,
            None,
            Some(f32::INFINITY),
            &mut measure,
        );
        assert_eq!(p, Pos::new(0, 8));
    }

    #[test]
    fn grouping_boxes_into_lines() {
        let b = |offset, left, top| VisualBox {
            offset,
            left,
            width: 10.0,
            top,
            height: 20.0,
        };
        let lines = group_visual_lines(&[b(0, 0.0, 0.0), b(1, 10.0, 2.0), b(2, 0.0, 24.0)]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].items[0].offset, 2);
        assert_eq!(pick_visual_line_offset(lines.first(), 14.0), 1);
        assert_eq!(pick_visual_line_offset(lines.first(), f32::INFINITY), 1);
        assert_eq!(pick_visual_line_offset(None, 3.0), 0);
    }
}
