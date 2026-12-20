//! Extended Vim motions and editing operations (Batch B Bullet 1).
//!
//! Kept separate from `vim.rs` to stay cleanly under the module size limit while sharing
//! all grapheme and range primitives.

use crate::blocks::{BlockEdit, Pos, delete_range, insert_runs, insert_text, merge_backward};
use crate::chars::{graphemes, is_space, is_vim_word};
use crate::model::{Block, BlockKind, Groups, Run};
use crate::vim::{
    CharClass, Operator, Register, VimEdit, VimRange, char_class, clamp_normal, delete_lines,
    delete_motion_range, first_non_blank, next_grapheme_offset, prev_grapheme_offset, yank_range,
};

fn index_at(segs: &[crate::chars::Grapheme<'_>], offset: usize) -> usize {
    if segs.is_empty() || offset == 0 {
        return 0;
    }
    segs.iter().rposition(|g| g.start <= offset).unwrap_or(0)
}

fn last_grapheme_start(text: &str) -> usize {
    graphemes(text).last().map_or(0, |g| g.start)
}

fn is_blank_block(block: &Block) -> bool {
    block.kind == BlockKind::Blank || block.text().chars().all(is_space)
}

fn is_space_grapheme(g: &str) -> bool {
    g.chars().all(is_space)
}

/// Result of one `W` (WORD forward) step.
pub(crate) struct BigWordStep {
    pub(crate) pos: Pos,
    pub(crate) crossed_from: Option<usize>,
    pub(crate) reached_eol: bool,
}

/// One `W` step: skips contiguous non-whitespace, then whitespace.
pub(crate) fn step_big_word_forward(blocks: &[Block], pos: Pos) -> BigWordStep {
    let text = blocks[pos.block].text();
    let segs = graphemes(&text);
    let last = blocks.len().saturating_sub(1);
    let next_line = |b: usize| {
        let t = blocks[b].text();
        Pos::new(b, if t.is_empty() { 0 } else { first_non_blank(&t) })
    };
    if segs.is_empty() {
        if pos.block < last {
            return BigWordStep {
                pos: next_line(pos.block + 1),
                crossed_from: Some(pos.block),
                reached_eol: false,
            };
        }
        return BigWordStep {
            pos: Pos::new(pos.block, 0),
            crossed_from: None,
            reached_eol: true,
        };
    }
    let mut i = index_at(&segs, pos.offset);
    if !is_space_grapheme(segs[i].text) {
        while i < segs.len() && !is_space_grapheme(segs[i].text) {
            i += 1;
        }
    }
    while i < segs.len() && is_space_grapheme(segs[i].text) {
        i += 1;
    }
    if i < segs.len() {
        return BigWordStep {
            pos: Pos::new(pos.block, segs[i].start),
            crossed_from: None,
            reached_eol: false,
        };
    }
    if pos.block < last {
        return BigWordStep {
            pos: next_line(pos.block + 1),
            crossed_from: Some(pos.block),
            reached_eol: false,
        };
    }
    BigWordStep {
        pos: Pos::new(pos.block, segs[segs.len() - 1].start),
        crossed_from: None,
        reached_eol: true,
    }
}

/// One `B` step: backward to the start of the previous whitespace-delimited WORD.
pub(crate) fn step_big_word_backward(blocks: &[Block], pos: Pos) -> Pos {
    let mut block = pos.block;
    let mut text = blocks[block].text();
    let mut segs = graphemes(&text);
    let mut i: isize = if segs.is_empty() {
        -1
    } else {
        index_at(&segs, pos.offset) as isize - 1
    };
    while i >= 0 && is_space_grapheme(segs[i as usize].text) {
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
        while i >= 0 && is_space_grapheme(segs[i as usize].text) {
            i -= 1;
        }
        if i < 0 {
            return Pos::new(block, 0);
        }
    }
    let mut i = i as usize;
    while i > 0 && !is_space_grapheme(segs[i - 1].text) {
        i -= 1;
    }
    Pos::new(block, segs[i].start)
}

/// One `E` step: forward to the end of the current/next whitespace-delimited WORD.
pub(crate) fn step_big_word_end(blocks: &[Block], pos: Pos) -> Pos {
    let mut block = pos.block;
    let mut text = blocks[block].text();
    let mut segs = graphemes(&text);
    let mut i = if segs.is_empty() {
        0
    } else {
        index_at(&segs, pos.offset) + 1
    };
    loop {
        while i < segs.len() && is_space_grapheme(segs[i].text) {
            i += 1;
        }
        if i < segs.len() {
            break;
        }
        if block + 1 >= blocks.len() {
            return Pos::new(block, segs.last().map_or(0, |g| g.start));
        }
        block += 1;
        text = blocks[block].text();
        segs = graphemes(&text);
        i = 0;
    }
    while i + 1 < segs.len() && !is_space_grapheme(segs[i + 1].text) {
        i += 1;
    }
    Pos::new(block, segs[i].start)
}

/// Operator range for `dW` / `cW` / `yW` (mirrors `dw` / `cw` / `yw` with WORD boundaries).
pub(crate) fn big_word_forward_range(
    blocks: &[Block],
    from: Pos,
    n: usize,
    op: Operator,
) -> Option<VimRange> {
    let text = blocks[from.block].text();
    let segs = graphemes(&text);
    let seg = segs.get(index_at(&segs, from.offset));
    if op == Operator::Change && seg.is_some_and(|g| !is_space_grapheme(g.text)) {
        let mut at = from;
        for _ in 0..n - 1 {
            at = step_big_word_forward(blocks, at).pos;
        }
        let at_text = blocks[at.block].text();
        let at_segs = graphemes(&at_text);
        let idx = index_at(&at_segs, at.offset);
        if !at_segs.is_empty() && !is_space_grapheme(at_segs[idx].text) {
            let mut end = idx;
            while end < at_segs.len() && !is_space_grapheme(at_segs[end].text) {
                end += 1;
            }
            return Some(VimRange::Char {
                start: from,
                end: Pos::new(at.block, at_segs[end - 1].end),
            });
        }
        let target = step_big_word_end(blocks, at);
        let end = Pos::new(
            target.block,
            next_grapheme_offset(&blocks[target.block].text(), target.offset, 1),
        );
        return (end != from).then_some(VimRange::Char { start: from, end });
    }
    let mut at = from;
    let mut last_step = None;
    for _ in 0..n {
        let step = step_big_word_forward(blocks, at);
        at = step.pos;
        last_step = Some(step);
    }
    let step = last_step?;
    if step.reached_eol {
        let end = Pos::new(at.block, blocks[at.block].len());
        return (end != from).then_some(VimRange::Char { start: from, end });
    }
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

/// `}`: jump forward `n` paragraphs (to next blank block, or end of final block).
pub(crate) fn step_paragraph_forward(blocks: &[Block], from: Pos, n: usize) -> Pos {
    let last = blocks.len().saturating_sub(1);
    let mut b = from.block.min(last);
    for _ in 0..n.max(1) {
        if b >= last {
            return Pos::new(last, last_grapheme_start(&blocks[last].text()));
        }
        while b < last && is_blank_block(&blocks[b]) {
            b += 1;
        }
        while b < last && !is_blank_block(&blocks[b]) {
            b += 1;
        }
    }
    if is_blank_block(&blocks[b]) {
        Pos::new(b, 0)
    } else {
        Pos::new(b, last_grapheme_start(&blocks[b].text()))
    }
}

/// `{`: jump backward `n` paragraphs (to previous blank block, or start of block 0).
pub(crate) fn step_paragraph_backward(blocks: &[Block], from: Pos, n: usize) -> Pos {
    let last = blocks.len().saturating_sub(1);
    let mut b = from.block.min(last);
    for _ in 0..n.max(1) {
        if b == 0 {
            return Pos::new(0, 0);
        }
        if !is_blank_block(&blocks[b]) && b > 0 && is_blank_block(&blocks[b - 1]) {
            b -= 1;
        }
        while b > 0 && is_blank_block(&blocks[b]) {
            b -= 1;
        }
        while b > 0 && !is_blank_block(&blocks[b]) {
            b -= 1;
        }
    }
    Pos::new(b, 0)
}

/// Operator range for `{` and `}` (`d}`, `y}`, `d{`, `y{`, etc.).
pub(crate) fn paragraph_operator_range(
    blocks: &[Block],
    from: Pos,
    forward: bool,
    n: usize,
) -> Option<VimRange> {
    let last = blocks.len().saturating_sub(1);
    if forward {
        let target = step_paragraph_forward(blocks, from, n);
        let at_eof_nonblank = target.block == last && !is_blank_block(&blocks[last]);
        if from.offset == 0 {
            if at_eof_nonblank {
                return Some(VimRange::Line {
                    from: from.block,
                    to: last,
                });
            }
            if target.block > from.block {
                return Some(VimRange::Line {
                    from: from.block,
                    to: target.block - 1,
                });
            }
            return None;
        }
        let end = if at_eof_nonblank {
            Pos::new(last, blocks[last].len())
        } else {
            target
        };
        (end > from).then_some(VimRange::Char { start: from, end })
    } else {
        let target = step_paragraph_backward(blocks, from, n);
        if from.offset == 0 && target.block < from.block {
            return Some(VimRange::Line {
                from: target.block,
                to: from.block - 1,
            });
        }
        (target < from).then_some(VimRange::Char {
            start: target,
            end: from,
        })
    }
}

/// Replaces `count` graphemes starting at `pos` on the current block with `replacement`.
/// Never crosses block boundaries: returns `None` when fewer than `count` graphemes remain.
pub fn replace_chars(
    blocks: &[Block],
    pos: Pos,
    count: usize,
    replacement: &str,
) -> Option<VimEdit> {
    let from = clamp_normal(blocks, pos);
    let n = count.max(1);
    let block = blocks.get(from.block)?;
    let text = block.text();
    let segs = graphemes(&text);
    if segs.is_empty() {
        return None;
    }
    let idx = index_at(&segs, from.offset);
    if idx + n > segs.len() {
        return None;
    }
    if block.kind.is_table() && segs[idx..idx + n].iter().any(|g| g.text == "\t") {
        return None;
    }
    let start_byte = segs[idx].start;
    let end_byte = segs[idx + n - 1].end;
    let inserted = replacement.repeat(n);
    let caret_offset = start_byte + replacement.len() * (n - 1);
    let updated_block = replace_block_bytes(block, start_byte, end_byte, &inserted);
    let mut next = blocks.to_vec();
    next[from.block] = updated_block;
    Some(VimEdit {
        blocks: next,
        caret: Pos::new(from.block, caret_offset),
        register: None,
    })
}

/// Replaces every grapheme inside a Visual / VisualLine `range` with `replacement`,
/// preserving block boundaries (newlines) and run marks.
pub fn replace_visual_chars(
    blocks: &[Block],
    range: VimRange,
    replacement: &str,
) -> Option<VimEdit> {
    let (start_pos, end_pos) = match range {
        VimRange::Line { from, to } => (Pos::new(from, 0), Pos::new(to, blocks[to].len())),
        VimRange::Char { start, end } => (start, end),
    };
    let mut next = blocks.to_vec();
    let mut changed = false;
    let last_b = end_pos.block.min(blocks.len().saturating_sub(1));
    for (b, block) in next
        .iter_mut()
        .enumerate()
        .take(last_b + 1)
        .skip(start_pos.block)
    {
        let len = block.len();
        let lo = if b == start_pos.block {
            start_pos.offset.min(len)
        } else {
            0
        };
        let hi = if b == end_pos.block {
            end_pos.offset.min(len)
        } else {
            len
        };
        if lo < hi {
            *block = transform_block_graphemes(block, lo, hi, |_| replacement.to_string());
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    let caret = clamp_normal(&next, start_pos);
    Some(VimEdit {
        blocks: next,
        caret,
        register: None,
    })
}

/// `X`: deletes `count` graphemes immediately before the cursor on the current block.
pub fn delete_chars_before(blocks: &[Block], pos: Pos, count: usize) -> Option<VimEdit> {
    let from = clamp_normal(blocks, pos);
    if from.offset == 0 {
        return None;
    }
    let block = &blocks[from.block];
    let text = block.text();
    let mut start_off = prev_grapheme_offset(&text, from.offset, count.max(1));
    if block.kind.is_table() {
        let cell_start = crate::table::cell_bounds_at(&text, from.offset).start;
        start_off = start_off.max(cell_start);
    }
    if start_off == from.offset {
        return None;
    }
    Some(delete_motion_range(
        blocks,
        VimRange::Char {
            start: Pos::new(from.block, start_off),
            end: from,
        },
        false,
        None,
    ))
}

fn flip_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_uppercase() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        } else if ch.is_lowercase() {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// `~` in Normal mode: toggles case of up to `count` graphemes on the current block,
/// advancing the caret past the last toggled grapheme (clamped to end of line).
pub fn toggle_case_normal(blocks: &[Block], pos: Pos, count: usize) -> Option<VimEdit> {
    let from = clamp_normal(blocks, pos);
    let block = blocks.get(from.block)?;
    let text = block.text();
    let segs = graphemes(&text);
    if segs.is_empty() {
        return None;
    }
    let idx = index_at(&segs, from.offset);
    let end_idx = (idx + count.max(1)).min(segs.len());
    let start_byte = segs[idx].start;
    let end_byte = segs[end_idx - 1].end;
    let updated = transform_block_graphemes(block, start_byte, end_byte, flip_case);
    let updated_text = updated.text();
    let new_segs = graphemes(&updated_text);
    let target_idx = end_idx.min(new_segs.len().saturating_sub(1));
    let caret_off = new_segs.get(target_idx).map_or(0, |g| g.start);
    let mut next = blocks.to_vec();
    next[from.block] = updated;
    Some(VimEdit {
        blocks: next,
        caret: Pos::new(from.block, caret_off),
        register: None,
    })
}

/// `~` in Visual / VisualLine mode: toggles case across the full visual range.
pub fn toggle_case_range(blocks: &[Block], range: VimRange) -> Option<VimEdit> {
    let (start_pos, end_pos) = match range {
        VimRange::Line { from, to } => (Pos::new(from, 0), Pos::new(to, blocks[to].len())),
        VimRange::Char { start, end } => (start, end),
    };
    let mut next = blocks.to_vec();
    let mut touched = false;
    let last_b = end_pos.block.min(blocks.len().saturating_sub(1));
    for (b, block) in next
        .iter_mut()
        .enumerate()
        .take(last_b + 1)
        .skip(start_pos.block)
    {
        let len = block.len();
        let lo = if b == start_pos.block {
            start_pos.offset.min(len)
        } else {
            0
        };
        let hi = if b == end_pos.block {
            end_pos.offset.min(len)
        } else {
            len
        };
        if lo < hi {
            *block = transform_block_graphemes(block, lo, hi, flip_case);
            touched = true;
        }
    }
    if !touched {
        return None;
    }
    let caret = clamp_normal(&next, start_pos);
    Some(VimEdit {
        blocks: next,
        caret,
        register: None,
    })
}

/// `J`: joins `from_block..=to_block` into one block separated by single spaces, stripping
/// leading whitespace from each appended block.
pub fn join_lines(blocks: &[Block], from_block: usize, to_block: usize) -> Option<VimEdit> {
    let last = blocks.len().saturating_sub(1);
    let from = from_block.min(last);
    let to = to_block.min(last);
    if from >= to || blocks[from..=to].iter().any(|b| b.kind.is_table()) {
        return None;
    }
    let mut merged = blocks[from].clone();
    let mut join_caret_offset = merged.len();
    for src in &blocks[from + 1..=to] {
        let trimmed_runs = trim_leading_whitespace_runs(&src.runs);
        let right_has_text = trimmed_runs.iter().any(|r| !r.text.is_empty());
        let left_text = merged.text();
        let left_ends_space = left_text.chars().last().is_some_and(is_space);
        join_caret_offset = left_text.len();
        if !left_text.is_empty() && right_has_text && !left_ends_space {
            merged.runs.push(Run::plain(" "));
        }
        if right_has_text {
            merged.runs.extend(trimmed_runs);
        }
    }
    if merged.kind == BlockKind::Blank && !merged.is_empty() {
        merged.kind = BlockKind::P;
    }
    let mut next = Vec::with_capacity(blocks.len() - (to - from));
    next.extend_from_slice(&blocks[..from]);
    next.push(merged);
    next.extend_from_slice(&blocks[to + 1..]);
    let caret = clamp_normal(&next, Pos::new(from, join_caret_offset));
    Some(VimEdit {
        blocks: next,
        caret,
        register: None,
    })
}

/// Visual `p` / `P`: replaces `range` with `register`, returning `(blocks, caret, groups, replaced_register)`.
pub fn put_visual(
    blocks: &[Block],
    range: VimRange,
    register: &Register,
    groups: &Groups,
) -> (Vec<Block>, Pos, Groups, Register) {
    let overwritten = yank_range(blocks, range, Some(groups));
    match range {
        VimRange::Line { from, to } => {
            let start = from.min(blocks.len().saturating_sub(1));
            let end = to.clamp(start, blocks.len().saturating_sub(1));
            let mut next_groups = groups.clone();
            let added = register_to_blocks(register, &mut next_groups);
            let mut next = Vec::with_capacity(blocks.len() + added.len());
            next.extend_from_slice(&blocks[..start]);
            next.extend(added);
            next.extend_from_slice(&blocks[end + 1..]);
            if next.is_empty() {
                next.push(Block::blank());
            }
            let b = start.min(next.len() - 1);
            let caret = Pos::new(b, first_non_blank(&next[b].text()));
            (next, caret, next_groups, overwritten)
        }
        VimRange::Char { start, end } => {
            let cut = delete_range(blocks, start, end);
            if register.linewise {
                let mut next_groups = groups.clone();
                let added = register_to_blocks(register, &mut next_groups);
                // Split current block at cut.caret so linewise register lands on its own lines.
                let split = crate::blocks::split_block(&cut.blocks, cut.caret);
                let insert_at = if cut.caret.offset == 0 {
                    cut.caret.block
                } else {
                    cut.caret.block + 1
                };
                let mut next = Vec::with_capacity(split.blocks.len() + added.len());
                next.extend_from_slice(&split.blocks[..insert_at]);
                next.extend(added);
                next.extend_from_slice(&split.blocks[insert_at..]);
                let caret = Pos::new(insert_at, first_non_blank(&next[insert_at].text()));
                return (next, caret, next_groups, overwritten);
            }
            let placed = match &register.runs {
                Some(runs) => insert_runs(&cut.blocks, cut.caret, runs),
                None => insert_text(&cut.blocks, cut.caret, &register.text),
            };
            let dest = placed.blocks[placed.caret.block].text();
            let land = if placed.caret.offset > 0 {
                Pos::new(
                    placed.caret.block,
                    prev_grapheme_offset(&dest, placed.caret.offset, 1),
                )
            } else {
                placed.caret
            };
            let caret = clamp_normal(&placed.blocks, land);
            (placed.blocks, caret, groups.clone(), overwritten)
        }
    }
}

/// `Ctrl+W` in Vim Insert mode: deletes one Vim word backward on the current line,
/// or merges with the previous block when at column 0.
pub fn delete_word_backward_insert(blocks: &[Block], pos: Pos) -> Option<BlockEdit> {
    let block = &blocks[pos.block];
    if pos.offset == 0 {
        return merge_backward(blocks, pos.block);
    }
    let text = block.text();
    let cell_start = if block.kind.is_table() {
        crate::table::cell_bounds_at(&text, pos.offset).start
    } else {
        0
    };
    if block.kind.is_table() && pos.offset <= cell_start {
        return None;
    }
    let segs = graphemes(&text[cell_start..pos.offset.min(text.len())]);
    if segs.is_empty() {
        return (!block.kind.is_table())
            .then(|| merge_backward(blocks, pos.block))
            .flatten();
    }
    let mut i = segs.len();
    while i > 0 && char_class(Some(segs[i - 1].text)) == CharClass::Space {
        i -= 1;
    }
    if i > 0 {
        let is_word = segs[i - 1].text.chars().next().is_some_and(is_vim_word);
        let cls = if is_word {
            CharClass::Word
        } else {
            CharClass::Punct
        };
        while i > 0 && char_class(Some(segs[i - 1].text)) == cls {
            i -= 1;
        }
    }
    let start_byte = cell_start + segs.get(i).map_or(0, |g| g.start);
    if start_byte >= pos.offset {
        return None;
    }
    Some(delete_range(blocks, Pos::new(pos.block, start_byte), pos))
}

/// `S` (`cc`) helper: deletes `count` lines starting at `pos.block` in change mode.
pub fn change_lines(
    blocks: &[Block],
    from: usize,
    count: usize,
    groups: Option<&Groups>,
) -> VimEdit {
    let last = blocks.len().saturating_sub(1);
    let to = (from + count.max(1) - 1).min(last);
    delete_lines(blocks, from, to, true, groups)
}

fn replace_block_bytes(block: &Block, start: usize, end: usize, replacement: &str) -> Block {
    let mut runs = Vec::new();
    let mut at = 0usize;
    let mut inserted = false;
    for run in &block.runs {
        let run_end = at + run.text.len();
        if run_end <= start || at >= end {
            runs.push(run.clone());
        } else {
            if at < start {
                runs.push(run.with_text(&run.text[..start - at]));
            }
            if !inserted {
                runs.push(run.with_text(replacement));
                inserted = true;
            }
            if run_end > end {
                runs.push(run.with_text(&run.text[end - at..]));
            }
        }
        at = run_end;
    }
    if !inserted && !replacement.is_empty() {
        runs.push(Run::plain(replacement));
    }
    Block {
        kind: block.kind,
        vid: block.vid.clone(),
        runs,
        table_aligns: block.table_aligns.clone(),
    }
}

fn transform_block_graphemes(
    block: &Block,
    start: usize,
    end: usize,
    mut f: impl FnMut(&str) -> String,
) -> Block {
    let mut runs = Vec::new();
    let mut at = 0usize;
    let is_table = block.kind.is_table();
    for run in &block.runs {
        let run_end = at + run.text.len();
        if run_end <= start || at >= end {
            runs.push(run.clone());
        } else {
            let lo = start.saturating_sub(at);
            let hi = end.min(run_end) - at;
            let mut rebuilt = String::with_capacity(run.text.len());
            rebuilt.push_str(&run.text[..lo]);
            for g in graphemes(&run.text[lo..hi]) {
                if is_table && g.text == "\t" {
                    rebuilt.push('\t');
                } else {
                    rebuilt.push_str(&f(g.text));
                }
            }
            rebuilt.push_str(&run.text[hi..]);
            runs.push(run.with_text(rebuilt));
        }
        at = run_end;
    }
    Block {
        kind: block.kind,
        vid: block.vid.clone(),
        runs,
        table_aligns: block.table_aligns.clone(),
    }
}

fn trim_leading_whitespace_runs(runs: &[Run]) -> Vec<Run> {
    let mut out = Vec::new();
    let mut trimming = true;
    for run in runs {
        if !trimming {
            out.push(run.clone());
            continue;
        }
        let mut skip = 0usize;
        for (i, ch) in run.text.char_indices() {
            if is_space(ch) {
                skip = i + ch.len_utf8();
            } else {
                trimming = false;
                break;
            }
        }
        if skip < run.text.len() {
            out.push(run.with_text(&run.text[skip..]));
        }
    }
    out
}

fn register_to_blocks(register: &Register, active: &mut Groups) -> Vec<Block> {
    if let Some(saved) = &register.blocks {
        return saved
            .iter()
            .map(|b| materialize_block(b, register.groups.as_ref(), active))
            .collect();
    }
    if let Some(runs_list) = &register.runs {
        return runs_list
            .iter()
            .map(|runs| {
                if runs.is_empty() {
                    Block::blank()
                } else {
                    Block::new(BlockKind::P, runs.clone())
                }
            })
            .collect();
    }
    register
        .text
        .split('\n')
        .map(|l| {
            if l.is_empty() {
                Block::blank()
            } else {
                Block::new(BlockKind::P, vec![Run::plain(l)])
            }
        })
        .collect()
}

/// Keep IDs referenced by inactive runs as well as IDs visible in the copied block.
pub(crate) fn restore_nested_groups(
    mut pending: Vec<String>,
    source: &Groups,
    target: &mut Groups,
) {
    while let Some(id) = pending.pop() {
        let Some(group) = source.get(&id) else {
            continue;
        };
        for (_, runs) in &group.saved_runs {
            for id in runs
                .iter()
                .flat_map(|run| [&run.vid, &run.sentence_vid])
                .flatten()
            {
                if !target.contains(id)
                    && let Some(nested) = source.get(id)
                {
                    target.insert(id.clone(), nested.clone());
                    pending.push(id.clone());
                }
            }
        }
    }
}

pub(crate) fn materialize_block(
    saved: &Block,
    source: Option<&Groups>,
    active: &mut Groups,
) -> Block {
    let mut copy = saved.clone();
    let mut claimed = Vec::new();
    let mut take = |reference: &mut Option<String>| {
        let Some(id) = reference.as_ref() else { return };
        if claimed.contains(id) {
            return;
        }
        if let Some(group) = source.and_then(|groups| groups.get(id))
            && !active.contains(id)
        {
            active.insert(id.clone(), group.clone());
            claimed.push(id.clone());
        } else {
            *reference = None;
        }
    };
    take(&mut copy.vid);
    for run in &mut copy.runs {
        take(&mut run.sentence_vid);
        take(&mut run.vid);
    }
    if let Some(source) = source {
        restore_nested_groups(claimed, source, active);
    }
    copy
}

fn open_list_or_blank(block: &Block) -> Block {
    if block.runs.is_empty() {
        return Block::blank();
    }
    match block.kind {
        crate::model::BlockKind::Ul | crate::model::BlockKind::Ol => {
            Block::new(block.kind, Vec::new())
        }
        crate::model::BlockKind::Task(_) => {
            Block::new(crate::model::BlockKind::Task(false), Vec::new())
        }
        _ => Block::blank(),
    }
}

pub(crate) fn open_line_below(blocks: &[Block], pos: Pos) -> (Vec<Block>, Pos) {
    let from = crate::vim::clamp_normal(blocks, pos);
    let inserted = if blocks[from.block].kind.is_table() {
        let ncols = crate::table::cell_count(&blocks[from.block].text());
        crate::table::empty_row(crate::model::BlockKind::TableRow, ncols, Vec::new())
    } else {
        open_list_or_blank(&blocks[from.block])
    };
    let next = [
        &blocks[..=from.block],
        &[inserted],
        &blocks[from.block + 1..],
    ]
    .concat();
    (next, Pos::new(from.block + 1, 0))
}

pub(crate) fn open_line_above(blocks: &[Block], pos: Pos) -> (Vec<Block>, Pos) {
    let from = crate::vim::clamp_normal(blocks, pos);
    let inserted = if blocks[from.block].kind == crate::model::BlockKind::TableRow {
        let ncols = crate::table::cell_count(&blocks[from.block].text());
        crate::table::empty_row(crate::model::BlockKind::TableRow, ncols, Vec::new())
    } else {
        open_list_or_blank(&blocks[from.block])
    };
    let next = [&blocks[..from.block], &[inserted], &blocks[from.block..]].concat();
    (next, Pos::new(from.block, 0))
}
