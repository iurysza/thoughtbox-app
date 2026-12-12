//! Editing the document as data (the original's `doc/blocks.ts`, `doc/ghost.ts` and
//! `doc/target.ts`). Every function returns new blocks and leaves its input alone.

use crate::chars::has_non_space;
use crate::model::{Block, BlockKind, Groups, Run, Scope};
use crate::text::{fix_article, scope_of_selection, sentence_at, trailing_article, word_at};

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
        BlockKind::H(_) | BlockKind::Code | BlockKind::Quote | BlockKind::Ul | BlockKind::Ol => {
            kind
        }
        _ if merged.is_empty() => BlockKind::Blank,
        _ => BlockKind::P,
    };
    Block {
        kind,
        vid: vid.cloned(),
        runs: merged,
    }
}

fn like(block: &Block, runs: Vec<Run>) -> Block {
    with_runs(block.kind, block.vid.as_ref(), runs)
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
    let next = blocks.get(index + 1)?;
    if block.kind == BlockKind::Blank {
        return Some(BlockEdit {
            blocks: replace(blocks, index, 1, vec![]),
            caret: Pos::new(index, 0),
        });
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
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let block = &blocks[pos.block];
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
    map_range(blocks, Pos::new(index, start), Pos::new(index, end), |r| {
        Run {
            vid: Some(vid.to_string()),
            ..r.clone()
        }
    })
}

pub fn set_block_group(blocks: &[Block], index: usize, vid: &str) -> Vec<Block> {
    let block = &blocks[index];
    let mut made = like(
        block,
        block
            .runs
            .iter()
            .map(|r| Run {
                vid: None,
                ..r.clone()
            })
            .collect(),
    );
    made.vid = Some(vid.to_string());
    replace(blocks, index, 1, vec![made])
}

pub fn clear_group(blocks: &[Block], vid: &str) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| {
            let marked = block.vid.as_deref() == Some(vid)
                || block.runs.iter().any(|r| r.vid.as_deref() == Some(vid));
            if !marked {
                return block.clone();
            }
            let runs = block
                .runs
                .iter()
                .map(|r| {
                    if r.vid.as_deref() == Some(vid) {
                        Run {
                            vid: None,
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
            if piece.vid.as_deref() == Some(vid) {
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

/// `start..end` grown to take in every inline group it touches.
pub fn expand_to_groups(block: &Block, start: usize, end: usize) -> (usize, usize) {
    let (mut from, mut to) = (start, end);
    let mut at = 0;
    let mut spans: Vec<(String, usize, usize)> = Vec::new();
    for piece in &block.runs {
        let piece_end = at + piece.text.len();
        if let Some(vid) = &piece.vid {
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

pub fn set_group_text(blocks: &[Block], vid: &str, text: &str) -> Vec<Block> {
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
        return replace(
            blocks,
            place.block,
            1,
            vec![like(block, vec![style(block.runs.first())])],
        );
    }
    let (before, rest) = split_runs(&block.runs, place.start);
    let (inside, after) = split_runs(&rest, place.end - place.start);
    let ghost = inside.iter().all(|r| r.ghost);
    let shown = Run {
        vid: Some(vid.to_string()),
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
    let Some(place) = locate_group(blocks, vid) else {
        return (blocks.to_vec(), None);
    };
    let mut shown = set_group_text(blocks, vid, text);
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

/// Puts the document back in order after an edit: each group keeps one place, groups do not
/// nest, marks without a group go, each group's showing variant is re-read from its text, and
/// groups with no text left are forgotten.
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
        let mut previous: Option<String> = None;
        let mut runs = Vec::with_capacity(block.runs.len());
        for piece in &block.runs {
            let mut vid = piece.vid.clone();
            if let Some(v) = &vid {
                let continues = previous.as_deref() == Some(v.as_str());
                let group = groups.get(v);
                if block_vid.is_some()
                    || group.is_none()
                    || group.is_some_and(|g| g.scope == Scope::Paragraph)
                    || (has(&seen, v) && !continues)
                {
                    vid = None;
                }
            }
            previous = vid.clone();
            if let Some(v) = &vid {
                match seen.iter_mut().find(|(s, _)| s == v) {
                    Some((_, text)) => text.push_str(&piece.text),
                    None => seen.push((v.clone(), piece.text.clone())),
                }
            }
            runs.push(Run {
                vid,
                ..piece.clone()
            });
        }
        let kind = if block.kind == BlockKind::Blank {
            BlockKind::P
        } else {
            block.kind
        };
        let mut cleaned = with_runs(kind, None, runs);
        if let Some(v) = block_vid {
            seen.push((v.clone(), cleaned.text()));
            cleaned.vid = Some(v);
        }
        out.push(cleaned);
    }
    let mut kept = Groups::default();
    for (vid, text) in seen {
        if let Some(group) = groups.get(&vid) {
            let mut group = group.tidy();
            let active = group.active;
            group.set_text(active, &text);
            kept.insert(vid, group.tidy());
        }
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
    if caret || !has_non_space(&extract_text(blocks, start, end)) {
        return None;
    }
    Some((false, vec![(start, end)]))
}

// --- targets ---------------------------------------------------------------------------------

/// What the alternatives panel would work on: an existing group, or a fresh word, sentence
/// or paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub vid: Option<String>,
    pub scope: Scope,
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

fn inline_group_at(block: &Block, groups: &Groups, offset: usize) -> Option<String> {
    let mut at = 0;
    for piece in &block.runs {
        let end = at + piece.text.len();
        if let Some(v) = &piece.vid
            && groups.contains(v)
            && at <= offset
            && offset <= end
        {
            return Some(v.clone());
        }
        at = end;
    }
    None
}

fn inline_group_over(block: &Block, groups: &Groups, start: usize, end: usize) -> Option<String> {
    let mut at = 0;
    let mut found: Option<String> = None;
    for piece in &block.runs {
        let piece_end = at + piece.text.len();
        if piece_end > start && at < end {
            match &piece.vid {
                Some(v) if groups.contains(v) && found.as_ref().is_none_or(|f| f == v) => {
                    found = Some(v.clone())
                }
                _ => return None,
            }
        }
        at = piece_end;
    }
    let found = found?;
    (expand_to_groups(block, start, end) == (start, end)).then_some(found)
}

pub fn resolve_target(
    blocks: &[Block],
    groups: &Groups,
    start: Pos,
    end: Pos,
    scope: Option<Scope>,
) -> Option<Target> {
    if start.block != end.block {
        return None;
    }
    let index = start.block;
    let block = blocks.get(index)?;
    if block.runs.is_empty() {
        return None;
    }
    let text = block.text();
    let existing = |vid: &str| -> Option<Target> {
        let place = locate_group(blocks, vid)?;
        Some(Target {
            vid: Some(vid.to_string()),
            scope: groups.get(vid)?.scope,
            block: index,
            start: place.start,
            end: place.end,
            text: text[place.start..place.end].to_string(),
        })
    };
    let fresh = |kind: Scope, s: usize, e: usize| Target {
        vid: None,
        scope: kind,
        block: index,
        start: s,
        end: e,
        text: text[s..e].to_string(),
    };
    let paragraph_group = block.vid.clone().filter(|v| groups.contains(v));
    if scope == Some(Scope::Paragraph) {
        return match paragraph_group {
            Some(v) => existing(&v),
            None => Some(fresh(Scope::Paragraph, 0, text.len())),
        };
    }
    if let Some(v) = paragraph_group {
        return existing(&v);
    }
    let (mut from, mut to) = (start.offset, end.offset);
    if let Some(scope) = scope {
        let around = if scope == Scope::Sentence {
            sentence_at(&text, from)
        } else {
            word_at(&text, from)
        }?;
        let grown = expand_to_groups(block, around.start, around.end);
        if let Some(v) = inline_group_over(block, groups, grown.0, grown.1)
            && groups.get(&v).is_some_and(|g| g.scope >= scope)
        {
            return existing(&v);
        }
        return Some(fresh(scope, grown.0, grown.1));
    }
    if from == to {
        if let Some(v) = inline_group_at(block, groups, from) {
            return existing(&v);
        }
        let word = word_at(&text, from)?;
        return Some(fresh(Scope::Word, word.start, word.end));
    }
    let selected = &text[from..to];
    from += selected.len() - crate::chars::trim_start(selected).len();
    to = from + crate::chars::trim(selected).len();
    if to <= from {
        return None;
    }
    let grown = expand_to_groups(block, from, to);
    if let Some(v) = inline_group_over(block, groups, grown.0, grown.1) {
        return existing(&v);
    }
    match scope_of_selection(&text, grown.0, grown.1) {
        Scope::Paragraph => Some(fresh(Scope::Paragraph, 0, text.len())),
        kind => Some(fresh(kind, grown.0, grown.1)),
    }
}

/// The group under a caret. `on_character`: only a group whose text the caret stands in
/// front of or inside counts (the block caret of Vim and the one Ctrl+N looks at).
pub fn group_at_caret(
    blocks: &[Block],
    groups: &Groups,
    position: Pos,
    on_character: bool,
) -> Option<String> {
    let block = blocks.get(position.block)?;
    if let Some(v) = &block.vid
        && groups.contains(v)
    {
        return Some(v.clone());
    }
    if !on_character {
        return inline_group_at(block, groups, position.offset);
    }
    let mut at = 0;
    for piece in &block.runs {
        let end = at + piece.text.len();
        if let Some(v) = &piece.vid
            && groups.contains(v)
            && at <= position.offset
            && position.offset < end
        {
            return Some(v.clone());
        }
        at = end;
    }
    None
}

/// The one multi-version group a selection picks out, or None when it touches none or several.
pub fn group_for_selection(
    blocks: &[Block],
    groups: &Groups,
    start: Pos,
    end: Pos,
    cursor: Option<Pos>,
) -> Option<String> {
    if blocks.is_empty() {
        return None;
    }
    let (start, end) = if end < start {
        (end, start)
    } else {
        (start, end)
    };
    let to_block = end.block.min(blocks.len() - 1);
    if start.block > to_block {
        return None;
    }
    if start == end {
        let vid = group_at_caret(blocks, groups, cursor.unwrap_or(start), true);
        return vid.filter(|v| groups.multi(Some(v)));
    }
    if start.block == end.block {
        let block = &blocks[start.block];
        let exact = inline_group_over(block, groups, start.offset, end.offset);
        if groups.multi(exact.as_deref()) {
            return exact;
        }
        if groups.multi(block.vid.as_deref()) && start.offset == 0 && end.offset == block.len() {
            return block.vid.clone();
        }
    }
    let mut intersecting: Vec<String> = Vec::new();
    let add = |v: &String, list: &mut Vec<String>| -> bool {
        if !list.contains(v) {
            list.push(v.clone());
        }
        list.len() > 1
    };
    for (b, block) in blocks
        .iter()
        .enumerate()
        .take(to_block + 1)
        .skip(start.block)
    {
        let len = block.len();
        let bs = if b == start.block { start.offset } else { 0 };
        let be = if b == end.block {
            end.offset.min(len)
        } else {
            len
        };
        if let Some(v) = &block.vid
            && groups.multi(Some(v))
            && (len == 0 || be > bs)
            && add(v, &mut intersecting)
        {
            return None;
        }
        if be <= bs {
            continue;
        }
        let mut at = 0;
        for piece in &block.runs {
            let pe = at + piece.text.len();
            if let Some(v) = &piece.vid
                && pe > bs
                && at < be
                && groups.multi(Some(v))
                && add(v, &mut intersecting)
            {
                return None;
            }
            at = pe;
        }
    }
    if intersecting.len() == 1 {
        intersecting.pop()
    } else {
        None
    }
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
