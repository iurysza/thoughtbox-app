//! Editing the document as data (the original's `doc/blocks.ts`, `doc/ghost.ts` and
//! `doc/target.ts`). Every function returns new blocks and leaves its input alone.

use crate::chars::has_non_space;
use crate::model::{Block, BlockKind, Groups, Run, Scope};
use crate::text::{contains_complete_word, fix_article, trailing_article, word_at};

#[path = "targets.rs"]
mod targets;
pub use targets::{
    Target, group_at_caret, group_at_caret_filtered, group_for_selection, resolve_target,
};

/// A place in the document: a block and a UTF-8 byte offset into its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub block: usize,
    pub offset: usize,
}

impl Pos {
    pub fn new(block: usize, offset: usize) -> Pos {
        Pos { block, offset }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockEdit {
    pub blocks: Vec<Block>,
    pub caret: Pos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupPlace {
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub whole: bool,
}

/// The inline marks the formatting commands set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Code,
}

fn mark_of(run: &Run, mark: Mark) -> bool {
    match mark {
        Mark::Bold => run.bold,
        Mark::Italic => run.italic,
        Mark::Underline => run.underline,
        Mark::Code => run.code,
    }
}

fn set_mark_of(run: &mut Run, mark: Mark, on: bool) {
    match mark {
        Mark::Bold => run.bold = on,
        Mark::Italic => run.italic = on,
        Mark::Underline => run.underline = on,
        Mark::Code => run.code = on,
    }
}

pub fn merge_runs(runs: &[Run]) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::new();
    for piece in runs {
        if piece.text.is_empty() {
            continue;
        }
        match merged.last_mut() {
            Some(last) if last.same_marks(piece) => last.text.push_str(&piece.text),
            _ => merged.push(piece.clone()),
        }
    }
    merged
}

pub fn split_runs(runs: &[Run], offset: usize) -> (Vec<Run>, Vec<Run>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut at = 0;
    for piece in runs {
        let end = at + piece.text.len();
        if end <= offset {
            left.push(piece.clone());
        } else if at >= offset {
            right.push(piece.clone());
        } else {
            let cut = crate::chars::floor_boundary(&piece.text, offset - at);
            left.push(piece.with_text(&piece.text[..cut]));
            right.push(piece.with_text(&piece.text[cut..]));
        }
        at = end;
    }
    (left, right)
}

/// A block of kind `kind` with paragraph group `vid` holding `runs`.
pub fn with_runs(kind: BlockKind, vid: Option<&String>, runs: Vec<Run>) -> Block {
    let merged = merge_runs(&runs);
    let kind = match kind {
        BlockKind::H(_)
        | BlockKind::Code
        | BlockKind::Quote
        | BlockKind::Ul
        | BlockKind::Ol
        | BlockKind::TableHeader
        | BlockKind::TableRow => kind,
        _ if merged.is_empty() => BlockKind::Blank,
        _ => BlockKind::P,
    };
    Block {
        kind,
        vid: vid.cloned(),
        runs: merged,
        table_aligns: Vec::new(),
    }
}

fn like(block: &Block, runs: Vec<Run>) -> Block {
    let mut out = with_runs(block.kind, block.vid.as_ref(), runs);
    if block.kind == BlockKind::TableHeader {
        out.table_aligns = block.table_aligns.clone();
    }
    out
}

fn plain(runs: Vec<Run>) -> Block {
    with_runs(BlockKind::P, None, runs)
}

fn replace(blocks: &[Block], from: usize, count: usize, items: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len() + items.len());
    out.extend_from_slice(&blocks[..from]);
    out.extend(items);
    out.extend_from_slice(&blocks[(from + count).min(blocks.len())..]);
    out
}

fn marks_only(run: &Run) -> Run {
    run.with_text("")
}

/// The marks typing at `offset` takes on.
pub fn marks_at(block: &Block, offset: usize) -> Run {
    let mut at = 0;
    let mut left = None;
    let mut right = None;
    for piece in &block.runs {
        let end = at + piece.text.len();
        if at < offset && offset < end {
            return marks_only(piece);
        }
        if end == offset {
            left = Some(piece);
        }
        if at == offset && right.is_none() {
            right = Some(piece);
        }
        at = end;
    }
    let mut marks = Run::default();
    if let (Some(l), Some(r)) = (left, right) {
        if l.vid.is_some() && l.vid == r.vid {
            marks.vid = l.vid.clone();
        }
        if l.sentence_vid.is_some() && l.sentence_vid == r.sentence_vid {
            marks.sentence_vid = l.sentence_vid.clone();
        }
        if l.href.is_some() && l.href == r.href {
            marks.href = l.href.clone();
        }
        marks.ghost = l.ghost && r.ghost;
        marks.bold = l.bold && r.bold;
        marks.italic = l.italic && r.italic;
        marks.underline = l.underline && r.underline;
        marks.code = l.code && r.code;
    }
    marks
}

pub fn at_marked_edge(block: &Block, offset: usize) -> bool {
    let mut at = 0;
    for piece in &block.runs {
        let end = at + piece.text.len();
        if (offset == at || offset == end) && piece.is_marked() {
            return true;
        }
        at = end;
    }
    false
}

// --- structure -------------------------------------------------------------------------------

/// Return. In a code block, quote or list a non-empty line continues the kind and an empty one
/// exits to a plain paragraph. Elsewhere the text after the caret moves to a new paragraph.
pub fn split_block(blocks: &[Block], pos: Pos) -> BlockEdit {
    let block = &blocks[pos.block];
    if block.kind.is_table() {
        return crate::table::split_table_row(blocks, pos);
    }
    if block.kind.is_rich() {
        if block.runs.is_empty() {
            return BlockEdit {
                blocks: replace(blocks, pos.block, 1, vec![Block::blank()]),
                caret: Pos::new(pos.block, 0),
            };
        }
        if pos.offset == 0 {
            let empty = Block {
                kind: block.kind,
                vid: None,
                runs: Vec::new(),
                table_aligns: Vec::new(),
            };
            return BlockEdit {
                blocks: replace(blocks, pos.block, 0, vec![empty]),
                caret: Pos::new(pos.block + 1, 0),
            };
        }
        let (left, right) = split_runs(&block.runs, pos.offset);
        return BlockEdit {
            blocks: replace(
                blocks,
                pos.block,
                1,
                vec![like(block, left), with_runs(block.kind, None, right)],
            ),
            caret: Pos::new(pos.block + 1, 0),
        };
    }
    if pos.offset == 0 && block.kind != BlockKind::Blank {
        return BlockEdit {
            blocks: replace(blocks, pos.block, 0, vec![Block::blank()]),
            caret: Pos::new(pos.block + 1, 0),
        };
    }
    let (left, right) = split_runs(&block.runs, pos.offset);
    BlockEdit {
        blocks: replace(blocks, pos.block, 1, vec![like(block, left), plain(right)]),
        caret: Pos::new(pos.block + 1, 0),
    }
}

/// Backspace at the start of block `index`.
pub fn merge_backward(blocks: &[Block], index: usize) -> Option<BlockEdit> {
    let block = &blocks[index];
    if block.kind.is_table() {
        return crate::table::merge_table_backward(blocks, index);
    }
    if matches!(block.kind, BlockKind::H(_)) || block.kind.is_rich() {
        let demoted = with_runs(BlockKind::P, block.vid.as_ref(), block.runs.clone());
        return Some(BlockEdit {
            blocks: replace(blocks, index, 1, vec![demoted]),
            caret: Pos::new(index, 0),
        });
    }
    if index == 0 {
        return None;
    }
    let previous = &blocks[index - 1];
    if previous.kind.is_table() {
        if block.kind == BlockKind::Blank {
            return Some(BlockEdit {
                blocks: replace(blocks, index, 1, vec![]),
                caret: Pos::new(index - 1, previous.len()),
            });
        }
        return None;
    }
    if previous.kind == BlockKind::Blank {
        return Some(BlockEdit {
            blocks: replace(blocks, index - 1, 1, vec![]),
            caret: Pos::new(index - 1, 0),
        });
    }
    let caret = Pos::new(index - 1, previous.len());
    if block.kind == BlockKind::Blank {
        return Some(BlockEdit {
            blocks: replace(blocks, index, 1, vec![]),
            caret,
        });
    }
    let runs = [previous.runs.clone(), block.runs.clone()].concat();
    Some(BlockEdit {
        blocks: replace(blocks, index - 1, 2, vec![like(previous, runs)]),
        caret,
    })
}

/// Delete at the end of block `index`.
pub fn merge_forward(blocks: &[Block], index: usize) -> Option<BlockEdit> {
    let block = &blocks[index];
    if block.kind.is_table() {
        return None;
    }
    let next = blocks.get(index + 1)?;
    if block.kind == BlockKind::Blank {
        return Some(BlockEdit {
            blocks: replace(blocks, index, 1, vec![]),
            caret: Pos::new(index, 0),
        });
    }
    if next.kind.is_table() {
        return None;
    }
    let caret = Pos::new(index, block.len());
    if next.kind == BlockKind::Blank {
        return Some(BlockEdit {
            blocks: replace(blocks, index + 1, 1, vec![]),
            caret,
        });
    }
    let runs = [block.runs.clone(), next.runs.clone()].concat();
    Some(BlockEdit {
        blocks: replace(blocks, index, 2, vec![like(block, runs)]),
        caret,
    })
}

pub fn delete_range(blocks: &[Block], start: Pos, end: Pos) -> BlockEdit {
    if blocks[start.block..=end.block]
        .iter()
        .any(|b| b.kind.is_table())
    {
        return crate::table::delete_table_range(blocks, start, end);
    }
    let first = &blocks[start.block];
    let last = &blocks[end.block];
    let (left, _) = split_runs(&first.runs, start.offset);
    let (_, right) = split_runs(&last.runs, end.offset);
    let runs = [left, right].concat();
    let joined = if start.block == end.block {
        like(first, runs)
    } else if merge_runs(&runs).is_empty() {
        Block::blank()
    } else {
        // A block deleted from its start does not pass on its kind.
        like(if start.offset == 0 { last } else { first }, runs)
    };
    BlockEdit {
        blocks: replace(
            blocks,
            start.block,
            end.block - start.block + 1,
            vec![joined],
        ),
        caret: start,
    }
}

pub fn insert_text(blocks: &[Block], pos: Pos, text: &str) -> BlockEdit {
    let block = &blocks[pos.block];
    if block.kind.is_table() {
        let safe = crate::table::sanitize_cell_insert(text);
        let marks = marks_at(block, pos.offset);
        let (left, right) = split_runs(&block.runs, pos.offset);
        let typed = like(block, [left, vec![marks.with_text(&safe)], right].concat());
        return BlockEdit {
            blocks: replace(blocks, pos.block, 1, vec![typed]),
            caret: Pos::new(pos.block, pos.offset + safe.len()),
        };
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let marks = marks_at(block, pos.offset);
    let (left, right) = split_runs(&block.runs, pos.offset);
    let (kind, vid) = if block.kind == BlockKind::Blank {
        (BlockKind::P, block.vid.as_ref())
    } else {
        (block.kind, block.vid.as_ref())
    };
    if lines.len() == 1 {
        let typed = with_runs(
            kind,
            vid,
            [left, vec![marks.with_text(lines[0])], right].concat(),
        );
        return BlockEdit {
            blocks: replace(blocks, pos.block, 1, vec![typed]),
            caret: Pos::new(pos.block, pos.offset + lines[0].len()),
        };
    }
    let last_line = lines[lines.len() - 1];
    let continuation = if block.kind == BlockKind::Code {
        BlockKind::Code
    } else {
        BlockKind::P
    };
    let mut made = vec![with_runs(
        kind,
        vid,
        [left, vec![marks.with_text(lines[0])]].concat(),
    )];
    for line in &lines[1..lines.len() - 1] {
        made.push(with_runs(continuation, None, vec![Run::plain(*line)]));
    }
    made.push(with_runs(
        continuation,
        None,
        [vec![Run::plain(last_line)], right].concat(),
    ));
    BlockEdit {
        blocks: replace(blocks, pos.block, 1, made),
        caret: Pos::new(pos.block + lines.len() - 1, last_line.len()),
    }
}

pub fn extract_text(blocks: &[Block], start: Pos, end: Pos) -> String {
    let mut lines = Vec::new();
    for (i, block) in blocks
        .iter()
        .enumerate()
        .take(end.block + 1)
        .skip(start.block)
    {
        let text = block.text();
        let from = if i == start.block { start.offset } else { 0 };
        let to = if i == end.block {
            end.offset
        } else {
            text.len()
        };
        lines.push(text[from.min(to)..to].to_string());
    }
    lines.join("\n")
}

/// The text between two positions as runs, one list per block, with inline marks and links.
pub fn extract_runs(blocks: &[Block], start: Pos, end: Pos) -> Vec<Vec<Run>> {
    let mut lines = Vec::new();
    for (i, block) in blocks
        .iter()
        .enumerate()
        .take(end.block + 1)
        .skip(start.block)
    {
        let from = if i == start.block { start.offset } else { 0 };
        let to = if i == end.block {
            end.offset
        } else {
            block.len()
        };
        let (_, rest) = split_runs(&block.runs, from);
        let (inside, _) = split_runs(&rest, to.saturating_sub(from));
        let cleaned: Vec<Run> = inside
            .iter()
            .map(|p| Run {
                vid: None,
                sentence_vid: None,
                ghost: false,
                ..p.clone()
            })
            .collect();
        lines.push(merge_runs(&cleaned));
    }
    lines
}

/// Inserts runs from `extract_runs` at `pos`, each with its own marks and link.
pub fn insert_runs(blocks: &[Block], pos: Pos, lines: &[Vec<Run>]) -> BlockEdit {
    let text = lines
        .iter()
        .map(|l| l.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    let typed = insert_text(blocks, pos, &text);
    let mut made = typed.blocks;
    for (k, line) in lines.iter().enumerate() {
        let block = pos.block + k;
        let mut offset = if k == 0 { pos.offset } else { 0 };
        for piece in line {
            let from = Pos::new(block, offset);
            let to = Pos::new(block, offset + piece.text.len());
            made = map_range(&made, from, to, |r| Run {
                bold: piece.bold,
                italic: piece.italic,
                underline: piece.underline,
                code: piece.code,
                href: piece.href.clone(),
                ..r.clone()
            });
            offset = to.offset;
        }
    }
    BlockEdit {
        blocks: made,
        caret: typed.caret,
    }
}

fn map_range(blocks: &[Block], start: Pos, end: Pos, change: impl Fn(&Run) -> Run) -> Vec<Block> {
    let mut out = blocks.to_vec();
    for i in start.block..=end.block.min(blocks.len().saturating_sub(1)) {
        let block = &blocks[i];
        let from = if i == start.block { start.offset } else { 0 };
        let to = if i == end.block {
            end.offset
        } else {
            block.len()
        };
        if to <= from {
            continue;
        }
        let (before, rest) = split_runs(&block.runs, from);
        let (inside, after) = split_runs(&rest, to - from);
        out[i] = like(
            block,
            [before, inside.iter().map(&change).collect(), after].concat(),
        );
    }
    out
}

pub fn set_ghost(blocks: &[Block], start: Pos, end: Pos, on: bool) -> Vec<Block> {
    map_range(blocks, start, end, |r| Run {
        ghost: on,
        ..r.clone()
    })
}

pub fn set_mark(blocks: &[Block], start: Pos, end: Pos, mark: Mark, on: bool) -> Vec<Block> {
    map_range(blocks, start, end, |r| {
        let mut made = r.clone();
        set_mark_of(&mut made, mark, on);
        made
    })
}

pub fn set_link(blocks: &[Block], start: Pos, end: Pos, href: Option<&str>) -> Vec<Block> {
    map_range(blocks, start, end, |r| Run {
        href: href.filter(|h| !h.is_empty()).map(str::to_string),
        ..r.clone()
    })
}

/// What a mark command acts on (the selection, or the word at a caret) and whether it sets
/// the mark (`true`) or clears it.
pub fn mark_plan(blocks: &[Block], start: Pos, end: Pos, mark: Mark) -> Option<(Pos, Pos, bool)> {
    let (mut start, mut end) = (start, end);
    if start == end {
        let word = word_at(&blocks[start.block].text(), start.offset)?;
        end = Pos::new(start.block, word.end);
        start = Pos::new(start.block, word.start);
    }
    if !has_non_space(&extract_text(blocks, start, end)) {
        return None;
    }
    let mut all = true;
    for (i, block) in blocks
        .iter()
        .enumerate()
        .take(end.block + 1)
        .skip(start.block)
    {
        let from = if i == start.block { start.offset } else { 0 };
        let to = if i == end.block {
            end.offset
        } else {
            block.len()
        };
        let mut at = 0;
        for piece in &block.runs {
            let piece_end = at + piece.text.len();
            let lo = from.max(at).min(piece_end) - at;
            let hi = to.min(piece_end).max(at) - at;
            if !mark_of(piece, mark) && lo < hi && has_non_space(&piece.text[lo..hi]) {
                all = false;
            }
            at = piece_end;
        }
    }
    Some((start, end, !all))
}

fn toggle_kind(blocks: &[Block], from: usize, to: usize, kind: BlockKind) -> Vec<Block> {
    let from = from.min(blocks.len() - 1);
    let to = to.min(blocks.len() - 1);
    let slice = &blocks[from..=to];
    let non_blank: Vec<&Block> = slice
        .iter()
        .filter(|b| b.kind != BlockKind::Blank)
        .collect();
    let targets: Vec<&Block> = if from == to || non_blank.is_empty() {
        slice.iter().collect()
    } else {
        non_blank.clone()
    };
    let already = targets.iter().all(|b| b.kind == kind);
    let mut out = blocks.to_vec();
    for i in from..=to {
        let block = &blocks[i];
        if from < to && !non_blank.is_empty() && block.kind == BlockKind::Blank {
            continue;
        }
        let next = if already { BlockKind::P } else { kind };
        out[i] = with_runs(next, block.vid.as_ref(), block.runs.clone());
    }
    out
}

/// Heading `level` on the selected blocks, or back to paragraphs when they all have it.
pub fn toggle_heading(blocks: &[Block], from: usize, to: usize, level: u8) -> Vec<Block> {
    toggle_kind(blocks, from, to, BlockKind::H(level.clamp(1, 6)))
}

/// Code, quote or list on the selected blocks, or back to paragraphs when they all have it.
pub fn toggle_block_kind(blocks: &[Block], from: usize, to: usize, kind: BlockKind) -> Vec<Block> {
    toggle_kind(blocks, from, to, kind)
}

// --- groups ----------------------------------------------------------------------------------

pub fn wrap_inline(
    blocks: &[Block],
    index: usize,
    start: usize,
    end: usize,
    vid: &str,
) -> Vec<Block> {
    wrap_inline_scope(blocks, index, start, end, vid, Scope::Word)
}

/// Wraps `start..end` in block `index` with an inline group of `scope` (`Word` or `Sentence`),
/// preserving any group at the other inline scope so nested Word/Sentence groups coexist.
pub fn wrap_inline_scope(
    blocks: &[Block],
    index: usize,
    start: usize,
    end: usize,
    vid: &str,
    scope: Scope,
) -> Vec<Block> {
    map_range(blocks, Pos::new(index, start), Pos::new(index, end), |r| {
        if scope == Scope::Sentence {
            Run {
                sentence_vid: Some(vid.to_string()),
                ..r.clone()
            }
        } else {
            Run {
                vid: Some(vid.to_string()),
                ..r.clone()
            }
        }
    })
}

/// Marks block `index` with paragraph group `vid` while preserving any inner Word/Sentence groups.
pub fn set_block_group(blocks: &[Block], index: usize, vid: &str) -> Vec<Block> {
    let block = &blocks[index];
    let mut made = like(block, block.runs.clone());
    made.vid = Some(vid.to_string());
    replace(blocks, index, 1, vec![made])
}

pub fn clear_group(blocks: &[Block], vid: &str) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| {
            let marked =
                block.vid.as_deref() == Some(vid) || block.runs.iter().any(|r| r.has_vid(vid));
            if !marked {
                return block.clone();
            }
            let runs = block
                .runs
                .iter()
                .map(|r| {
                    if r.has_vid(vid) {
                        Run {
                            vid: if r.vid.as_deref() == Some(vid) {
                                None
                            } else {
                                r.vid.clone()
                            },
                            sentence_vid: if r.sentence_vid.as_deref() == Some(vid) {
                                None
                            } else {
                                r.sentence_vid.clone()
                            },
                            ..r.clone()
                        }
                    } else {
                        r.clone()
                    }
                })
                .collect();
            let mut cleared = like(block, runs);
            if block.vid.as_deref() == Some(vid) {
                cleared.vid = None;
            }
            cleared
        })
        .collect()
}

pub fn locate_group(blocks: &[Block], vid: &str) -> Option<GroupPlace> {
    for (i, block) in blocks.iter().enumerate() {
        if block.vid.as_deref() == Some(vid) {
            return Some(GroupPlace {
                block: i,
                start: 0,
                end: block.len(),
                whole: true,
            });
        }
        let mut at = 0;
        let mut start = None;
        for piece in &block.runs {
            if piece.has_vid(vid) {
                start.get_or_insert(at);
            } else if let Some(s) = start {
                return Some(GroupPlace {
                    block: i,
                    start: s,
                    end: at,
                    whole: false,
                });
            }
            at += piece.text.len();
        }
        if let Some(s) = start {
            return Some(GroupPlace {
                block: i,
                start: s,
                end: at,
                whole: false,
            });
        }
    }
    None
}

/// Snapshots the runs currently inside `vid` (preserving nested Word/Sentence marks) so they
/// can be restored when switching back to that variant.
pub fn extract_group_runs(blocks: &[Block], vid: &str) -> Option<Vec<Run>> {
    let place = locate_group(blocks, vid)?;
    let block = &blocks[place.block];
    if place.whole {
        return Some(block.runs.clone());
    }
    let (_, rest) = split_runs(&block.runs, place.start);
    let (inside, _) = split_runs(&rest, place.end - place.start);
    Some(inside)
}

/// `start..end` grown to take in every inline group it touches.
pub fn expand_to_groups(block: &Block, start: usize, end: usize) -> (usize, usize) {
    let (mut from, mut to) = (start, end);
    let mut at = 0;
    let mut spans: Vec<(String, usize, usize)> = Vec::new();
    for piece in &block.runs {
        let piece_end = at + piece.text.len();
        for vid in [&piece.sentence_vid, &piece.vid].into_iter().flatten() {
            match spans.iter_mut().find(|(v, _, _)| v == vid) {
                Some(span) => span.2 = piece_end,
                None => spans.push((vid.clone(), at, piece_end)),
            }
        }
        at = piece_end;
    }
    for (_, s, e) in spans {
        if s < to && e > from {
            from = from.min(s);
            to = to.max(e);
        }
    }
    (from, to)
}

pub(crate) fn expand_to_groups_for_scope(
    block: &Block,
    groups: &Groups,
    start: usize,
    end: usize,
    max_scope: Scope,
) -> (usize, usize) {
    let (mut from, mut to) = (start, end);
    let mut at = 0;
    let mut spans: Vec<(String, usize, usize)> = Vec::new();
    for piece in &block.runs {
        let piece_end = at + piece.text.len();
        for vid in [&piece.sentence_vid, &piece.vid].into_iter().flatten() {
            if groups.get(vid).is_some_and(|g| g.scope <= max_scope) {
                match spans.iter_mut().find(|(v, _, _)| v == vid) {
                    Some(span) => span.2 = piece_end,
                    None => spans.push((vid.clone(), at, piece_end)),
                }
            }
        }
        at = piece_end;
    }
    for (_, s, e) in spans {
        if s < to && e > from {
            from = from.min(s);
            to = to.max(e);
        }
    }
    (from, to)
}

pub fn set_group_text(blocks: &[Block], vid: &str, text: &str) -> Vec<Block> {
    set_group_text_with_runs(blocks, vid, None, text, None)
}

pub fn set_group_text_with_runs(
    blocks: &[Block],
    vid: &str,
    scope: Option<Scope>,
    text: &str,
    restored_runs: Option<&[Run]>,
) -> Vec<Block> {
    let Some(place) = locate_group(blocks, vid) else {
        return blocks.to_vec();
    };
    let block = &blocks[place.block];
    // The new text takes the inline marks and link of the group's first character.
    let style = |first: Option<&Run>| Run {
        text: text.to_string(),
        bold: first.is_some_and(|r| r.bold),
        italic: first.is_some_and(|r| r.italic),
        underline: first.is_some_and(|r| r.underline),
        code: first.is_some_and(|r| r.code),
        href: first.and_then(|r| r.href.clone()),
        ..Run::default()
    };
    if place.whole {
        let next_runs = match restored_runs {
            Some(runs) if !runs.is_empty() => runs.to_vec(),
            _ => vec![style(block.runs.first())],
        };
        return replace(blocks, place.block, 1, vec![like(block, next_runs)]);
    }
    let (before, rest) = split_runs(&block.runs, place.start);
    let (inside, after) = split_runs(&rest, place.end - place.start);
    let is_sentence = scope == Some(Scope::Sentence)
        || (scope.is_none()
            && inside
                .iter()
                .any(|r| r.sentence_vid.as_deref() == Some(vid)));
    if is_sentence {
        if let Some(runs) = restored_runs
            && !runs.is_empty()
        {
            let stamped: Vec<Run> = runs
                .iter()
                .map(|r| Run {
                    sentence_vid: Some(vid.to_string()),
                    ..r.clone()
                })
                .collect();
            return replace(
                blocks,
                place.block,
                1,
                vec![like(block, [before, stamped, after].concat())],
            );
        }
        let ghost = inside.iter().all(|r| r.ghost);
        let shown = Run {
            vid: None,
            sentence_vid: Some(vid.to_string()),
            ghost,
            ..style(inside.first())
        };
        return replace(
            blocks,
            place.block,
            1,
            vec![like(block, [before, vec![shown], after].concat())],
        );
    }
    let ghost = inside.iter().all(|r| r.ghost);
    let enclosing_sentence = inside.first().and_then(|r| r.sentence_vid.clone());
    let shown = Run {
        vid: Some(vid.to_string()),
        sentence_vid: enclosing_sentence,
        ghost,
        ..style(inside.first())
    };
    replace(
        blocks,
        place.block,
        1,
        vec![like(block, [before, vec![shown], after].concat())],
    )
}

/// Shows `text` in group `vid`; for word groups `agree_article` fixes a preceding "a"/"an".
/// Returns the blocks and where the shown text ends.
pub fn show_variant(
    blocks: &[Block],
    vid: &str,
    text: &str,
    agree_article: bool,
) -> (Vec<Block>, Option<Pos>) {
    show_variant_with_runs(blocks, vid, None, text, agree_article, None)
}

pub fn show_variant_with_runs(
    blocks: &[Block],
    vid: &str,
    scope: Option<Scope>,
    text: &str,
    agree_article: bool,
    restored_runs: Option<&[Run]>,
) -> (Vec<Block>, Option<Pos>) {
    let Some(place) = locate_group(blocks, vid) else {
        return (blocks.to_vec(), None);
    };
    let mut shown = set_group_text_with_runs(blocks, vid, scope, text, restored_runs);
    let mut start = place.start;
    if agree_article && !place.whole {
        let block = shown[place.block].clone();
        let full = block.text();
        let before = &full[..start];
        if let Some((from, article)) = trailing_article(before) {
            let agreed = fix_article(before, text);
            if agreed != before {
                let (left, rest) = split_runs(&block.runs, from);
                let (old, right) = split_runs(&rest, article.len());
                if !old.iter().any(|r| r.vid.is_some()) {
                    let new_article = &agreed[from..agreed.len() - 1];
                    let made = old
                        .first()
                        .map(|r| r.with_text(new_article))
                        .unwrap_or_else(|| Run::plain(new_article));
                    shown = replace(
                        &shown,
                        place.block,
                        1,
                        vec![like(&block, [left, vec![made], right].concat())],
                    );
                    start = start + new_article.len() - article.len();
                }
            }
        }
    }
    (shown, Some(Pos::new(place.block, start + text.len())))
}

pub fn carry_caret(position: Pos, was: GroupPlace, end: Pos, grew: isize) -> Pos {
    if position.block != was.block {
        return position;
    }
    if was.whole || (position.offset >= was.start && position.offset <= was.end) {
        return end;
    }
    if position.offset > was.end {
        return Pos::new(
            position.block,
            (position.offset as isize + grew).max(0) as usize,
        );
    }
    position
}

/// Puts the document back in order after an edit: each group keeps one place, scopes can
/// cleanly nest (`Word` inside `Sentence` inside `Paragraph`), marks without a group go, each
/// group's showing variant is re-read from its text, and unreachable groups are forgotten.
pub fn normalize_blocks(blocks: &[Block], groups: &Groups) -> (Vec<Block>, Groups) {
    let mut seen: Vec<(String, String)> = Vec::new();
    let has = |seen: &Vec<(String, String)>, vid: &str| seen.iter().any(|(v, _)| v == vid);
    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        let mut block_vid = block.vid.clone();
        if let Some(v) = &block_vid {
            let ok = groups.get(v).is_some_and(|g| g.scope == Scope::Paragraph)
                && !has(&seen, v)
                && !block.runs.is_empty();
            if !ok {
                block_vid = None;
            }
        }
        let mut prev_sentence: Option<String> = None;
        let mut prev_word: Option<String> = None;
        let mut runs = Vec::with_capacity(block.runs.len());
        for piece in &block.runs {
            let mut sentence_vid = piece.sentence_vid.clone();
            let mut vid = piece.vid.clone();
            // Normalize any Sentence-scoped id parsed into `piece.vid` into `sentence_vid`.
            if let Some(v) = &vid
                && groups.get(v).is_some_and(|g| g.scope == Scope::Sentence)
            {
                if sentence_vid.is_none() {
                    sentence_vid = Some(v.clone());
                }
                vid = None;
            }
            if let Some(v) = &sentence_vid {
                let continues = prev_sentence.as_deref() == Some(v.as_str());
                let valid = groups.get(v).is_some_and(|g| g.scope == Scope::Sentence)
                    && (!has(&seen, v) || continues);
                if !valid {
                    sentence_vid = None;
                }
            }
            if let Some(v) = &vid {
                let continues = prev_word.as_deref() == Some(v.as_str());
                let valid = groups.get(v).is_some_and(|g| g.scope.is_sub_sentence())
                    && (!has(&seen, v) || continues);
                if !valid {
                    vid = None;
                }
            }
            prev_sentence = sentence_vid.clone();
            prev_word = vid.clone();
            if let Some(v) = &sentence_vid {
                match seen.iter_mut().find(|(s, _)| s == v) {
                    Some((_, text)) => text.push_str(&piece.text),
                    None => seen.push((v.clone(), piece.text.clone())),
                }
            }
            if let Some(v) = &vid {
                match seen.iter_mut().find(|(s, _)| s == v) {
                    Some((_, text)) => text.push_str(&piece.text),
                    None => seen.push((v.clone(), piece.text.clone())),
                }
            }
            runs.push(Run {
                vid,
                sentence_vid,
                ..piece.clone()
            });
        }
        let kind = if block.kind == BlockKind::Blank {
            BlockKind::P
        } else {
            block.kind
        };
        let mut cleaned = with_runs(kind, None, runs);
        if kind == BlockKind::TableHeader {
            cleaned.table_aligns = block.table_aligns.clone();
        }
        if let Some(v) = block_vid {
            seen.push((v.clone(), cleaned.text()));
            cleaned.vid = Some(v);
        }
        out.push(cleaned);
    }
    crate::table::normalize_table_blocks(&mut out);
    let mut kept = Groups::default();
    for (vid, text) in seen {
        if let Some(group) = groups.get(&vid) {
            let mut group = group.tidy();
            let active = group.active;
            group.set_text(active, &text);
            kept.insert(vid, group.tidy());
        }
    }
    // Preserve inner groups referenced by inactive variants' `saved_runs` of kept outer groups.
    let mut cursor = 0usize;
    while cursor < kept.0.len() {
        let mut extra: Vec<String> = Vec::new();
        for (_, runs) in &kept.0[cursor].1.saved_runs {
            for r in runs {
                for v in [&r.sentence_vid, &r.vid].into_iter().flatten() {
                    if !kept.contains(v) && groups.contains(v) && !extra.contains(v) {
                        extra.push(v.clone());
                    }
                }
            }
        }
        for v in extra {
            if let Some(g) = groups.get(&v) {
                kept.insert(v, g.tidy());
            }
        }
        cursor += 1;
    }
    if out.is_empty() {
        out.push(Block::blank());
    }
    (out, kept)
}

// --- ghost -----------------------------------------------------------------------------------

fn ghost_stretches(block: &Block) -> Vec<(usize, usize)> {
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    let mut open = false;
    for piece in &block.runs {
        let end = at + piece.text.len();
        if !piece.ghost {
            open = false;
        } else if open {
            if let Some(last) = found.last_mut() {
                last.1 = end;
            }
        } else {
            found.push((at, end));
            open = true;
        }
        at = end;
    }
    found
}

fn selection_has_complete_word(blocks: &[Block], start: Pos, end: Pos) -> bool {
    for (i, block) in blocks
        .iter()
        .enumerate()
        .take(end.block + 1)
        .skip(start.block)
    {
        let text = block.text();
        let from = if i == start.block { start.offset } else { 0 };
        let to = if i == end.block {
            end.offset
        } else {
            text.len()
        };
        if contains_complete_word(&text, from, to) {
            return true;
        }
    }
    false
}

/// Ctrl+/: which stretches to ghost or revive, and whether it revives.
pub fn ghost_plan(blocks: &[Block], start: Pos, end: Pos) -> Option<(bool, Vec<(Pos, Pos)>)> {
    let (mut start, mut end) = (start, end);
    if start == end
        && let Some(word) = word_at(&blocks[start.block].text(), start.offset)
    {
        end = Pos::new(start.block, word.end);
        start = Pos::new(start.block, word.start);
    }
    let caret = start == end;
    let mut touched = Vec::new();
    for (i, block) in blocks
        .iter()
        .enumerate()
        .take(end.block + 1)
        .skip(start.block)
    {
        let from = if i == start.block { start.offset } else { 0 };
        let to = if i == end.block {
            end.offset
        } else {
            usize::MAX
        };
        for (s, e) in ghost_stretches(block) {
            let touches = if caret {
                s < from && from < e
            } else {
                s < to && e > from
            };
            if touches {
                touched.push((Pos::new(i, s), Pos::new(i, e)));
            }
        }
    }
    if !touched.is_empty() {
        return Some((true, touched));
    }
    if caret || !selection_has_complete_word(blocks, start, end) {
        return None;
    }
    Some((false, vec![(start, end)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Block {
        with_runs(BlockKind::P, None, vec![Run::plain(text)])
    }

    #[test]
    fn split_merge_and_delete() {
        let blocks = vec![p("Hello world")];
        let split = split_block(&blocks, Pos::new(0, 5));
        assert_eq!(
            split.blocks.iter().map(Block::text).collect::<Vec<_>>(),
            vec!["Hello", " world"]
        );
        let joined = merge_backward(&split.blocks, 1).unwrap();
        assert_eq!(joined.blocks, blocks);
        assert_eq!(joined.caret, Pos::new(0, 5));
        let cut = delete_range(&split.blocks, Pos::new(0, 2), Pos::new(1, 3));
        assert_eq!(cut.blocks[0].text(), "Herld");
    }

    #[test]
    fn insert_keeps_marks_inside_a_bold_run() {
        let blocks = set_mark(
            &[p("abc")],
            Pos::new(0, 0),
            Pos::new(0, 3),
            Mark::Bold,
            true,
        );
        let typed = insert_text(&blocks, Pos::new(0, 1), "X");
        assert!(typed.blocks[0].runs[0].bold && typed.blocks[0].text() == "aXbc");
    }
}
