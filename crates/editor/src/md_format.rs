//! Pure zero-dependency Markdown formatter for Thoughtbox's structured `Block`/`Run` document.
//!
//! Promotes literal raw Markdown block and inline syntax into typed `BlockKind` / `Run` marks,
//! cleans horizontal whitespace and redundant heading closing `#`s, and normalizes blank lines
//! per markdownlint (MD012, MD022, MD031, MD032, MD058 + Quote) while strictly preserving
//! 3-layer Alternatives (`Block.vid`, `Run.sentence_vid`, `Run.vid`, `saved_runs`), ghost runs,
//! Review anchors, and Vim/caret state in a single atomic undo step.

use crate::blocks::{self, Pos};
use crate::chars::is_space;
use crate::editor::Editor;
use crate::model::{Block, BlockKind, Run};
use crate::paste;
use crate::table;

/// Formats a slice of blocks into canonical Thoughtbox Markdown structure.
///
/// Pure and strictly idempotent: `format_blocks(&format_blocks(b)) == format_blocks(b)`.
pub fn format_blocks(blocks: &[Block]) -> Vec<Block> {
    format_blocks_tracked(blocks).blocks
}

impl Editor {
    /// Formats the entire document's Markdown structure in one atomic undo step.
    ///
    /// Returns `true` if the document changed, or `false` (recording no undo entry) when the
    /// document is already cleanly formatted.
    pub fn format_markdown(&mut self) -> bool {
        let old_anchor = self.anchor;
        let old_head = self.head;
        let changed = self.change(None, true, |d| {
            let formatted = format_blocks_tracked(&d.blocks);
            if formatted.blocks != d.blocks {
                let new_sel = (formatted.remap(old_anchor), formatted.remap(old_head));
                d.blocks = formatted.blocks;
                d.selection = Some(new_sel);
            }
        });
        if changed {
            self.sync_vim_cursor_to_head();
        }
        changed
    }
}

struct TrackedBlock {
    block: Block,
    /// `(old_block_index, leading_bytes_removed)` pairs mapping original blocks here.
    origins: Vec<(usize, usize)>,
}

struct FormattedDoc {
    blocks: Vec<Block>,
    /// Indexed by original block index: `(new_block_index, leading_bytes_removed)`.
    origin_map: Vec<(usize, usize)>,
}

impl FormattedDoc {
    fn remap(&self, pos: Pos) -> Pos {
        let Some(&(new_block, lead_removed)) = self.origin_map.get(pos.block) else {
            return Pos::default();
        };
        Pos::new(new_block, pos.offset.saturating_sub(lead_removed))
    }
}

fn format_blocks_tracked(input: &[Block]) -> FormattedDoc {
    // Pass 1: Multi-line raw Markdown promotion (fenced code blocks and GFM pipe tables).
    let mut tracked = promote_multiline_blocks(input);

    // Pass 2: Single-line block promotion on BlockKind::P (headings, quotes, lists).
    for item in &mut tracked {
        promote_single_line_block(item);
    }

    // Pass 3: Inline raw Markdown promotion on non-Code blocks.
    for item in &mut tracked {
        promote_inline_block(&mut item.block);
    }

    // Pass 4: Closing heading `#` cleanup, horizontal whitespace trimming, whitespace-only P -> Blank.
    for item in &mut tracked {
        cleanup_whitespace_and_headings(item);
    }

    // Pass 5: Blank-line normalization (MD012 / MD022 / MD031 / MD032 / MD058 + Quote).
    let normalized = normalize_blank_lines(tracked);

    let mut origin_map = vec![(0usize, 0usize); input.len()];
    let mut blocks = Vec::with_capacity(normalized.len());
    for (new_idx, item) in normalized.into_iter().enumerate() {
        for (orig_idx, lead_removed) in item.origins {
            if let Some(slot) = origin_map.get_mut(orig_idx) {
                *slot = (new_idx, lead_removed);
            }
        }
        blocks.push(item.block);
    }
    table::normalize_table_blocks(&mut blocks);
    FormattedDoc { blocks, origin_map }
}

// --- Safety predicates -----------------------------------------------------------------------

fn has_vid_or_ghost(block: &Block) -> bool {
    block.vid.is_some() || block.runs.iter().any(|r| r.any_vid() || r.ghost)
}

fn is_unmarked_p(block: &Block) -> bool {
    block.kind == BlockKind::P && block.vid.is_none() && block.runs.iter().all(|r| !r.is_marked())
}

fn is_thematic_break(trimmed: &str) -> bool {
    let mut marker: Option<u8> = None;
    let mut count = 0usize;
    for b in trimmed.bytes() {
        if b == b' ' || b == b'\t' {
            continue;
        }
        if !matches!(b, b'-' | b'*' | b'_') {
            return false;
        }
        match marker {
            None => {
                marker = Some(b);
                count = 1;
            }
            Some(m) if m == b => count += 1,
            Some(_) => return false,
        }
    }
    count >= 3
}

// --- Pass 1: Fenced code blocks & GFM pipe tables --------------------------------------------

fn fence_open(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let ch = *trimmed.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    if count < 3 {
        return None;
    }
    if ch == b'`' && trimmed[count..].contains('`') {
        return None;
    }
    Some((ch, count))
}

fn is_fence_close(line: &str, ch: u8, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let count = trimmed.bytes().take_while(|&b| b == ch).count();
    count >= min_len && trimmed[count..].chars().all(is_space)
}

fn try_promote_fence(blocks: &[Block], start: usize) -> Option<(Vec<TrackedBlock>, usize)> {
    if !is_unmarked_p(&blocks[start]) {
        return None;
    }
    let open_text = blocks[start].text();
    let (fch, flen) = fence_open(&open_text)?;

    let mut close_idx = None;
    for (j, blk) in blocks.iter().enumerate().skip(start + 1) {
        if is_unmarked_p(blk) && is_fence_close(&blk.text(), fch, flen) {
            close_idx = Some(j);
            break;
        }
        if !matches!(blk.kind, BlockKind::P | BlockKind::Blank) || has_vid_or_ghost(blk) {
            return None;
        }
    }
    let close = close_idx?;
    let consumed = close + 1 - start;
    let open_len = blocks[start].len();
    let close_len = blocks[close].len();

    if close == start + 1 {
        return Some((
            vec![TrackedBlock {
                block: Block::new(BlockKind::Code, Vec::new()),
                origins: vec![(start, open_len), (close, close_len)],
            }],
            consumed,
        ));
    }

    let mut out = Vec::with_capacity(close - start - 1);
    for (k, blk) in blocks.iter().enumerate().take(close).skip(start + 1) {
        let text = blk.text();
        let runs = if text.is_empty() {
            Vec::new()
        } else {
            vec![Run::plain(text)]
        };
        out.push(TrackedBlock {
            block: Block::new(BlockKind::Code, runs),
            origins: vec![(k, 0)],
        });
    }
    if let Some(first) = out.first_mut() {
        first.origins.push((start, open_len));
    }
    if let Some(last) = out.last_mut() {
        last.origins.push((close, close_len));
    }
    Some((out, consumed))
}

fn interrupts_table_line(line: &str) -> bool {
    let trimmed = line.trim_start_matches([' ', '\t']);
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        return true;
    }
    if trimmed.starts_with("> ") || trimmed.starts_with(">\t") {
        return true;
    }
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && matches!(trimmed.as_bytes().get(hashes), Some(b' ' | b'\t')) {
        return true;
    }
    if trimmed.starts_with(['-', '*', '+'])
        && matches!(trimmed.as_bytes().get(1), Some(b' ' | b'\t'))
    {
        return true;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0
        && (trimmed[digits..].starts_with(". ")
            || trimmed[digits..].starts_with(") ")
            || trimmed[digits..].starts_with(".\t")
            || trimmed[digits..].starts_with(")\t"))
}

fn find_closing_ticks(chars: &[char], from: usize, ticks: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && chars[j] == '`' {
            j += 1;
        }
        if j - i == ticks {
            return Some(i);
        }
        i = j;
    }
    None
}

/// Splits a row's runs on unescaped GFM `|` separators outside `code`/`href` runs and inline
/// backtick spans. Preserves existing style marks (bold/italic/underline/code/href) on cells.
fn split_pipe_row_runs(runs: &[Run]) -> Option<Vec<Vec<Run>>> {
    if runs.iter().all(|r| !r.is_marked()) {
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        let cells = table::split_pipe_row(&text)?;
        return Some(
            cells
                .into_iter()
                .map(|c| {
                    if c.is_empty() {
                        Vec::new()
                    } else {
                        vec![Run::plain(c)]
                    }
                })
                .collect(),
        );
    }

    let mut cells: Vec<Vec<Run>> = vec![Vec::new()];
    let mut found_pipe = false;
    let mut first_non_ws_was_pipe = false;
    let mut seen_non_ws = false;
    let mut last_non_ws_was_pipe = false;

    for run in runs {
        if run.code || run.href.is_some() {
            if !run.text.is_empty() {
                if !run.text.bytes().all(|b| b == b' ' || b == b'\t') {
                    seen_non_ws = true;
                    last_non_ws_was_pipe = false;
                }
                if let Some(cur) = cells.last_mut() {
                    cur.push(run.clone());
                }
            }
            continue;
        }
        let chars: Vec<char> = run.text.chars().collect();
        let mut buf = String::new();
        let mut i = 0usize;
        let mut code_ticks = 0usize;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '\\' {
                let mut bs = 1;
                while i + bs < chars.len() && chars[i + bs] == '\\' {
                    bs += 1;
                }
                if i + bs < chars.len() && chars[i + bs] == '|' {
                    for _ in 0..(bs - 1) {
                        buf.push('\\');
                    }
                    if bs % 2 == 1 {
                        buf.push('|');
                        seen_non_ws = true;
                        last_non_ws_was_pipe = false;
                        i += bs + 1;
                        continue;
                    }
                    buf.push('\\');
                    seen_non_ws = true;
                    last_non_ws_was_pipe = false;
                    i += bs;
                    continue;
                }
            }
            if ch == '`' {
                let mut ticks = 0;
                while i + ticks < chars.len() && chars[i + ticks] == '`' {
                    ticks += 1;
                }
                if code_ticks == 0 {
                    if find_closing_ticks(&chars, i + ticks, ticks).is_some() {
                        code_ticks = ticks;
                    }
                } else if ticks == code_ticks {
                    code_ticks = 0;
                }
                for _ in 0..ticks {
                    buf.push('`');
                }
                seen_non_ws = true;
                last_non_ws_was_pipe = false;
                i += ticks;
                continue;
            }
            if ch == '|' && code_ticks == 0 {
                if !buf.is_empty()
                    && let Some(cur) = cells.last_mut()
                {
                    cur.push(run.with_text(std::mem::take(&mut buf)));
                }
                if !seen_non_ws {
                    first_non_ws_was_pipe = true;
                }
                seen_non_ws = true;
                last_non_ws_was_pipe = true;
                found_pipe = true;
                cells.push(Vec::new());
                i += 1;
                continue;
            }
            if ch != ' ' && ch != '\t' {
                seen_non_ws = true;
                last_non_ws_was_pipe = false;
            }
            buf.push(ch);
            i += 1;
        }
        if !buf.is_empty()
            && let Some(cur) = cells.last_mut()
        {
            cur.push(run.with_text(buf));
        }
    }

    if !found_pipe {
        return None;
    }
    if first_non_ws_was_pipe
        && cells.first().is_some_and(|c| {
            c.iter()
                .all(|r| r.text.bytes().all(|b| b == b' ' || b == b'\t'))
        })
    {
        cells.remove(0);
    }
    if last_non_ws_was_pipe
        && cells.last().is_some_and(|c| {
            c.iter()
                .all(|r| r.text.bytes().all(|b| b == b' ' || b == b'\t'))
        })
    {
        cells.pop();
    }
    if cells.is_empty() {
        return None;
    }
    for cell in &mut cells {
        trim_runs_horizontal(cell, false);
    }
    Some(cells)
}

fn try_promote_table(blocks: &[Block], start: usize) -> Option<(Vec<TrackedBlock>, usize)> {
    let head_blk = blocks.get(start)?;
    let delim_blk = blocks.get(start + 1)?;
    if head_blk.kind != BlockKind::P || !is_unmarked_p(delim_blk) {
        return None;
    }
    let aligns = table::parse_delimiter_row(&delim_blk.text())?;
    if has_vid_or_ghost(head_blk) {
        return None;
    }
    let mut header_cells = split_pipe_row_runs(&head_blk.runs)?;
    if header_cells.len() != aligns.len() || header_cells.is_empty() {
        return None;
    }

    let ncols = aligns.len();
    let mut body: Vec<(usize, Vec<Vec<Run>>)> = Vec::new();
    for (k, blk) in blocks.iter().enumerate().skip(start + 2) {
        if blk.kind != BlockKind::P {
            break;
        }
        let text = blk.text();
        if interrupts_table_line(&text) {
            break;
        }
        let Some(mut cells) = split_pipe_row_runs(&blk.runs) else {
            break;
        };
        if has_vid_or_ghost(blk) {
            // Skip promoting the entire table when any body line carries a vid or ghost run.
            return None;
        }
        cells.truncate(ncols);
        cells.resize_with(ncols, Vec::new);
        body.push((k, cells));
    }

    header_cells.truncate(ncols);
    header_cells.resize_with(ncols, Vec::new);
    let mut out = Vec::with_capacity(1 + body.len());
    out.push(TrackedBlock {
        block: Block {
            kind: BlockKind::TableHeader,
            vid: None,
            runs: table::join_cell_runs(header_cells),
            table_aligns: aligns,
        },
        origins: vec![(start, 0), (start + 1, delim_blk.len())],
    });
    let consumed = 2 + body.len();
    for (k, cells) in body {
        out.push(TrackedBlock {
            block: Block {
                kind: BlockKind::TableRow,
                vid: None,
                runs: table::join_cell_runs(cells),
                table_aligns: Vec::new(),
            },
            origins: vec![(k, 0)],
        });
    }
    Some((out, consumed))
}

fn promote_multiline_blocks(blocks: &[Block]) -> Vec<TrackedBlock> {
    let mut out: Vec<TrackedBlock> = Vec::with_capacity(blocks.len());
    let mut i = 0usize;
    while i < blocks.len() {
        if let Some((promoted, consumed)) = try_promote_fence(blocks, i) {
            // Keep a newly promoted fenced block distinct from an immediately preceding Code block.
            if out.last().is_some_and(|b| b.block.kind == BlockKind::Code) {
                out.push(TrackedBlock {
                    block: Block::blank(),
                    origins: Vec::new(),
                });
            }
            out.extend(promoted);
            i += consumed;
            // Also keep distinct from an immediately following pre-existing Code block.
            if blocks.get(i).is_some_and(|b| b.kind == BlockKind::Code) {
                out.push(TrackedBlock {
                    block: Block::blank(),
                    origins: Vec::new(),
                });
            }
            continue;
        }
        if let Some((promoted, consumed)) = try_promote_table(blocks, i) {
            out.extend(promoted);
            i += consumed;
            continue;
        }
        out.push(TrackedBlock {
            block: blocks[i].clone(),
            origins: vec![(i, 0)],
        });
        i += 1;
    }
    out
}

// --- Pass 2: Single-line block promotion on BlockKind::P -------------------------------------

fn match_block_prefix(full_text: &str, unmarked_len: usize) -> Option<(BlockKind, usize)> {
    let prefix_slice = &full_text[..unmarked_len];
    let ws_len = prefix_slice.len() - prefix_slice.trim_start_matches([' ', '\t']).len();
    let rest = &prefix_slice[ws_len..];
    if rest.is_empty() {
        return None;
    }

    // 1. ATX heading: `# `..`###### ` (or tab).
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && matches!(rest.as_bytes().get(hashes), Some(b' ' | b'\t')) {
        return Some((BlockKind::H(hashes as u8), ws_len + hashes + 1));
    }

    // 2. Blockquote: `> ` (or `>\t`).
    if rest.starts_with("> ") || rest.starts_with(">\t") {
        return Some((BlockKind::Quote, ws_len + 2));
    }

    // 3. Task list: `- [ ] `, `- [x] `, `- [X] ` (before unordered list!).
    if let Some((checked, consumed)) = crate::tasks::match_raw_task_prefix(rest) {
        return Some((BlockKind::Task(checked), ws_len + consumed));
    }

    // 4. Unordered list: `- `, `* `, `+ ` (skipping thematic breaks like `* * *` / `- - -`).
    if matches!(rest.as_bytes().first(), Some(b'-' | b'*' | b'+'))
        && matches!(rest.as_bytes().get(1), Some(b' ' | b'\t'))
        && !is_thematic_break(full_text.trim_matches([' ', '\t']))
    {
        return Some((BlockKind::Ul, ws_len + 2));
    }

    // 4. Ordered list: `1. `, `1) ` (up to 9 digits per CommonMark).
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let after = &rest[digits..];
        if after.starts_with(". ")
            || after.starts_with(") ")
            || after.starts_with(".\t")
            || after.starts_with(")\t")
        {
            return Some((BlockKind::Ol, ws_len + digits + 2));
        }
    }

    None
}

fn promote_single_line_block(tb: &mut TrackedBlock) {
    if tb.block.kind != BlockKind::P {
        return;
    }
    let unmarked_len: usize = tb
        .block
        .runs
        .iter()
        .take_while(|r| !r.is_marked())
        .map(|r| r.text.len())
        .sum();
    if unmarked_len == 0 {
        return;
    }
    let full_text = tb.block.text();
    let Some((new_kind, strip_len)) = match_block_prefix(&full_text, unmarked_len) else {
        return;
    };
    let (_, remaining) = blocks::split_runs(&tb.block.runs, strip_len);
    let remaining = blocks::merge_runs(&remaining);
    if tb.block.vid.is_some() && remaining.is_empty() {
        // Never empty a block carrying a paragraph alternative group.
        return;
    }
    tb.block.kind = new_kind;
    tb.block.runs = remaining;
    for (_, lead) in &mut tb.origins {
        *lead = lead.saturating_add(strip_len);
    }
}

// --- Pass 3: Inline raw Markdown promotion ---------------------------------------------------

fn promote_inline_runs_list(runs: &[Run]) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        if run.code || run.href.is_some() || !run.text.contains(['*', '_', '`', '<', '[']) {
            out.push(run.clone());
            continue;
        }
        let parsed = paste::parse_inline_runs(&run.text, false);
        if parsed.is_empty() && (run.any_vid() || run.ghost) {
            out.push(run.clone());
            continue;
        }
        for sub in parsed {
            out.push(Run {
                text: sub.text,
                vid: run.vid.clone(),
                sentence_vid: run.sentence_vid.clone(),
                ghost: run.ghost,
                bold: run.bold || sub.bold,
                italic: run.italic || sub.italic,
                underline: run.underline || sub.underline,
                code: run.code || sub.code,
                href: sub.href.or_else(|| run.href.clone()),
            });
        }
    }
    blocks::merge_runs(&out)
}

fn promote_inline_block(block: &mut Block) {
    match block.kind {
        BlockKind::Code | BlockKind::Blank => {}
        BlockKind::TableHeader | BlockKind::TableRow => {
            let cells = table::cell_runs_of(&block.runs)
                .into_iter()
                .map(|cell| promote_inline_runs_list(&cell))
                .collect();
            block.runs = table::join_cell_runs(cells);
        }
        _ => {
            block.runs = promote_inline_runs_list(&block.runs);
        }
    }
}

// --- Pass 4: Heading closing-# cleanup & horizontal whitespace trimming ----------------------

fn strip_one_closing_hash_seq(block: &mut Block) -> bool {
    let Some(last) = block.runs.last() else {
        return false;
    };
    if last.is_marked() {
        return false;
    }
    let without_ws = last.text.trim_end_matches([' ', '\t']);
    let without_hashes = without_ws.trim_end_matches('#');
    if without_hashes.len() == without_ws.len() {
        return false;
    }
    let preceded_by_ws_or_start = if without_hashes.is_empty() {
        match block
            .runs
            .len()
            .checked_sub(2)
            .and_then(|i| block.runs.get(i))
        {
            None => true,
            Some(prev) => prev.text.ends_with([' ', '\t']),
        }
    } else {
        without_hashes.ends_with([' ', '\t'])
    };
    if !preceded_by_ws_or_start {
        return false;
    }
    let trimmed_len = without_hashes.trim_end_matches([' ', '\t']).len();
    if block.vid.is_some() && trimmed_len == 0 && block.runs.len() == 1 {
        return false;
    }
    if trimmed_len == 0 {
        block.runs.pop();
    } else if let Some(last_mut) = block.runs.last_mut() {
        last_mut.text.truncate(trimmed_len);
    }
    true
}

fn strip_closing_heading_hashes(block: &mut Block) {
    while strip_one_closing_hash_seq(block) {}
}

/// Trims leading and trailing horizontal whitespace (`' '`, `'\t'`) from `runs`, returning the
/// number of leading bytes removed. Never trims inside `code` runs, never empties a run that
/// carries a `vid` / `sentence_vid` / `ghost`, and never empties `runs` when `keep_non_empty`.
fn trim_runs_horizontal(runs: &mut Vec<Run>, keep_non_empty: bool) -> usize {
    if keep_non_empty
        && runs
            .iter()
            .all(|r| !r.code && r.text.bytes().all(|b| b == b' ' || b == b'\t'))
    {
        return 0;
    }

    let mut lead_removed = 0usize;
    while let Some(first) = runs.first_mut() {
        if first.code {
            break;
        }
        let ws = first.text.len() - first.text.trim_start_matches([' ', '\t']).len();
        if ws == 0 {
            break;
        }
        if ws == first.text.len() {
            if first.any_vid() || first.ghost || (keep_non_empty && runs.len() == 1) {
                break;
            }
            runs.remove(0);
            lead_removed += ws;
        } else {
            first.text.drain(..ws);
            lead_removed += ws;
            break;
        }
    }

    while let Some(last) = runs.last_mut() {
        if last.code {
            break;
        }
        let trimmed_len = last.text.trim_end_matches([' ', '\t']).len();
        if trimmed_len == last.text.len() {
            break;
        }
        if trimmed_len == 0 {
            if last.any_vid() || last.ghost || (keep_non_empty && runs.len() == 1) {
                break;
            }
            runs.pop();
        } else {
            last.text.truncate(trimmed_len);
            break;
        }
    }

    *runs = blocks::merge_runs(runs);
    lead_removed
}

fn cleanup_whitespace_and_headings(tb: &mut TrackedBlock) {
    match tb.block.kind {
        BlockKind::Code | BlockKind::Blank => {}
        BlockKind::TableHeader | BlockKind::TableRow => {
            let mut cells = table::cell_runs_of(&tb.block.runs);
            let mut cell0_lead = 0usize;
            for (ci, cell) in cells.iter_mut().enumerate() {
                let lead = trim_runs_horizontal(cell, false);
                if ci == 0 {
                    cell0_lead = lead;
                }
            }
            tb.block.runs = table::join_cell_runs(cells);
            if cell0_lead > 0 {
                for (_, lead) in &mut tb.origins {
                    *lead = lead.saturating_add(cell0_lead);
                }
            }
        }
        BlockKind::H(_) => {
            strip_closing_heading_hashes(&mut tb.block);
            let keep_non_empty = tb.block.vid.is_some();
            let lead = trim_runs_horizontal(&mut tb.block.runs, keep_non_empty);
            if lead > 0 {
                for (_, l) in &mut tb.origins {
                    *l = l.saturating_add(lead);
                }
            }
        }
        BlockKind::P => {
            if !has_vid_or_ghost(&tb.block)
                && !tb.block.runs.iter().any(|r| r.code)
                && tb
                    .block
                    .runs
                    .iter()
                    .all(|r| r.text.bytes().all(|b| b == b' ' || b == b'\t'))
            {
                tb.block = Block::blank();
                return;
            }
            let keep_non_empty = tb.block.vid.is_some();
            let lead = trim_runs_horizontal(&mut tb.block.runs, keep_non_empty);
            if lead > 0 {
                for (_, l) in &mut tb.origins {
                    *l = l.saturating_add(lead);
                }
            }
            if tb.block.runs.is_empty() && tb.block.vid.is_none() {
                tb.block = Block::blank();
            }
        }
        BlockKind::Quote | BlockKind::Ul | BlockKind::Ol | BlockKind::Task(_) => {
            let keep_non_empty = tb.block.vid.is_some();
            let lead = trim_runs_horizontal(&mut tb.block.runs, keep_non_empty);
            if lead > 0 {
                for (_, l) in &mut tb.origins {
                    *l = l.saturating_add(lead);
                }
            }
        }
    }
}

// --- Pass 5: Blank-line normalization (MD012 / MD022 / MD031 / MD032 / MD058 + Quote) --------

fn needs_blank_between(prev: BlockKind, next: BlockKind) -> bool {
    !matches!(
        (prev, next),
        (BlockKind::P, BlockKind::P)
            | (BlockKind::Code, BlockKind::Code)
            | (BlockKind::Ul, BlockKind::Ul)
            | (BlockKind::Ol, BlockKind::Ol)
            | (BlockKind::Task(_), BlockKind::Task(_))
            | (BlockKind::Quote, BlockKind::Quote)
            | (
                BlockKind::TableHeader | BlockKind::TableRow,
                BlockKind::TableRow
            )
    )
}

fn normalize_blank_lines(items: Vec<TrackedBlock>) -> Vec<TrackedBlock> {
    let mut leading_origins = Vec::new();
    let mut first_non_blank = 0usize;
    while first_non_blank < items.len() && items[first_non_blank].block.kind == BlockKind::Blank {
        leading_origins.extend(items[first_non_blank].origins.iter().map(|&(i, _)| (i, 0)));
        first_non_blank += 1;
    }

    if first_non_blank == items.len() {
        return vec![TrackedBlock {
            block: Block::blank(),
            origins: leading_origins,
        }];
    }

    let mut last_non_blank = items.len();
    let mut trailing_origins = Vec::new();
    while last_non_blank > first_non_blank
        && items[last_non_blank - 1].block.kind == BlockKind::Blank
    {
        last_non_blank -= 1;
        trailing_origins.extend(items[last_non_blank].origins.iter().map(|&(i, _)| (i, 0)));
    }

    let mut out: Vec<TrackedBlock> = Vec::with_capacity(last_non_blank - first_non_blank + 8);
    for item in items.into_iter().take(last_non_blank).skip(first_non_blank) {
        if item.block.kind == BlockKind::Blank {
            if let Some(last) = out.last_mut()
                && last.block.kind == BlockKind::Blank
            {
                last.origins
                    .extend(item.origins.into_iter().map(|(i, _)| (i, 0)));
                continue;
            }
            out.push(item);
            continue;
        }
        if let Some(prev) = out.last()
            && prev.block.kind != BlockKind::Blank
            && needs_blank_between(prev.block.kind, item.block.kind)
        {
            out.push(TrackedBlock {
                block: Block::blank(),
                origins: Vec::new(),
            });
        }
        out.push(item);
    }

    if let Some(first) = out.first_mut() {
        first.origins.extend(leading_origins);
    }
    if let Some(last) = out.last_mut() {
        last.origins.extend(trailing_origins);
    }
    out
}
