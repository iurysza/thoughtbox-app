//! Pure GFM Markdown table helpers for Thoughtbox's 1D block model.
//!
//! A table is a contiguous run `[BlockKind::TableHeader, BlockKind::TableRow*]`.
//! Each block is one row whose cells are delimited by unmarked `'\t'` runs in `Block.runs`,
//! preserving every 1D invariant (`Pos { block, offset }`, `starts`, `text()`, `Arc<Block>` undo,
//! `Alternatives`, `Review`, `Lab`, and `ListState` virtualization).

use std::ops::Range;

use crate::blocks::{BlockEdit, Pos, merge_runs, split_runs};
use crate::chars::is_space;
use crate::emphasis::write_emphasis;
use crate::model::{Block, BlockKind, Run, TableAlign};

// --- Cell geometry & run splitting -----------------------------------------------------------

/// Byte ranges `start..end` of every cell in a `'\t'`-delimited row string.
/// Always returns at least one range (empty string -> `[0..0]`).
pub fn cell_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\t' {
            ranges.push(start..idx);
            start = idx + 1;
        }
    }
    ranges.push(start..text.len());
    ranges
}

/// Number of cells (`'\t'` count + 1) in a row's text.
pub fn cell_count(text: &str) -> usize {
    text.bytes().filter(|&b| b == b'\t').count() + 1
}

/// Zero-based column index owning `offset` (counts `'\t'` bytes strictly before `offset`).
/// An offset sitting on a `'\t'` byte belongs to the end of the preceding cell.
pub fn cell_index_at(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    text.as_bytes()[..clamped]
        .iter()
        .filter(|&&b| b == b'\t')
        .count()
}

/// Byte range `start..end` of the cell containing `offset`.
pub fn cell_bounds_at(text: &str, offset: usize) -> Range<usize> {
    let bytes = text.as_bytes();
    let clamped = offset.min(bytes.len());
    let start = bytes[..clamped]
        .iter()
        .rposition(|&b| b == b'\t')
        .map_or(0, |p| p + 1);
    let end = bytes[clamped..]
        .iter()
        .position(|&b| b == b'\t')
        .map_or(bytes.len(), |p| clamped + p);
    start..end
}

/// True when every cell in `block` has zero characters (all bytes are `'\t'`).
pub fn row_is_empty(block: &Block) -> bool {
    block
        .runs
        .iter()
        .all(|r| r.text.bytes().all(|b| b == b'\t'))
}

/// Contiguous `start..end` (exclusive) block range of the table containing `index`.
pub fn table_span(blocks: &[Block], index: usize) -> Option<Range<usize>> {
    if !blocks.get(index)?.kind.is_table() {
        return None;
    }
    let mut start = index;
    while start > 0 && blocks[start - 1].kind.is_table() {
        start -= 1;
    }
    let mut end = index + 1;
    while end < blocks.len() && blocks[end].kind.is_table() {
        end += 1;
    }
    Some(start..end)
}

/// Column alignments for the table containing `index`, falling back to `TableAlign::Left`.
pub fn table_aligns_at(blocks: &[Block], index: usize) -> Vec<TableAlign> {
    let Some(span) = table_span(blocks, index) else {
        return Vec::new();
    };
    let header = &blocks[span.start];
    let ncols = cell_count(&header.text()).max(1);
    let mut aligns = header.table_aligns.clone();
    aligns.resize(ncols, TableAlign::Left);
    aligns
}

/// Builds an empty table header or body row with `ncols` empty cells.
pub fn empty_row(kind: BlockKind, ncols: usize, aligns: Vec<TableAlign>) -> Block {
    let cols = ncols.max(1);
    let runs = if cols > 1 {
        vec![Run::plain("\t".repeat(cols - 1))]
    } else {
        Vec::new()
    };
    let table_aligns = if kind == BlockKind::TableHeader {
        let mut a = aligns;
        a.resize(cols, TableAlign::Left);
        a
    } else {
        Vec::new()
    };
    Block {
        kind,
        vid: None,
        runs,
        table_aligns,
    }
}

/// Splits a row's runs on `'\t'` boundaries into one `Vec<Run>` per cell.
pub fn cell_runs_of(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut cells: Vec<Vec<Run>> = vec![Vec::new()];
    for run in runs {
        let mut start = 0;
        for (idx, b) in run.text.bytes().enumerate() {
            if b == b'\t' {
                if idx > start
                    && let Some(cur) = cells.last_mut()
                {
                    cur.push(run.with_text(&run.text[start..idx]));
                }
                cells.push(Vec::new());
                start = idx + 1;
            }
        }
        if start < run.text.len()
            && let Some(cur) = cells.last_mut()
        {
            cur.push(run.with_text(&run.text[start..]));
        }
    }
    cells.into_iter().map(|c| merge_runs(&c)).collect()
}

/// Joins cell run lists with plain unmarked `'\t'` delimiters. Any literal `'\t'` inside a cell
/// run is replaced with `' '` so cell boundaries stay exact.
pub fn join_cell_runs(cells: Vec<Vec<Run>>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for (ci, cell) in cells.into_iter().enumerate() {
        if ci > 0 {
            out.push(Run::plain("\t"));
        }
        for run in cell {
            if run.text.is_empty() {
                continue;
            }
            if run.text.contains('\t') {
                out.push(run.with_text(run.text.replace('\t', " ")));
            } else {
                out.push(run);
            }
        }
    }
    merge_runs(&out)
}

/// Strips all inline/group/ghost marks from `'\t'` characters in `runs` so cell separators are
/// always plain unmarked runs.
pub fn sanitize_table_runs(runs: &[Run]) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        if !run.text.contains('\t') {
            out.push(run.clone());
            continue;
        }
        if !run.is_marked() {
            out.push(run.clone());
            continue;
        }
        let mut start = 0;
        for (idx, b) in run.text.bytes().enumerate() {
            if b == b'\t' {
                if idx > start {
                    out.push(run.with_text(&run.text[start..idx]));
                }
                out.push(Run::plain("\t"));
                start = idx + 1;
            }
        }
        if start < run.text.len() {
            out.push(run.with_text(&run.text[start..]));
        }
    }
    merge_runs(&out)
}

/// Enforces all table structural invariants across `blocks`:
/// 1. Every contiguous table run starts with `TableHeader` followed by `TableRow`s.
/// 2. Every row in a table run has the exact same column count (`ncols >= 1`).
/// 3. `TableHeader.table_aligns.len() == ncols`; all other blocks have empty `table_aligns`.
/// 4. Every `'\t'` inside a table row is an unmarked plain run.
pub fn normalize_table_blocks(blocks: &mut [Block]) {
    let mut i = 0;
    while i < blocks.len() {
        if !blocks[i].kind.is_table() {
            blocks[i].table_aligns.clear();
            i += 1;
            continue;
        }
        let start = i;
        while i < blocks.len() && blocks[i].kind.is_table() {
            i += 1;
        }
        let end = i;

        let mut ncols = 1usize;
        for b in &blocks[start..end] {
            ncols = ncols.max(cell_count(&b.text()));
        }
        let mut aligns = blocks[start].table_aligns.clone();
        aligns.resize(ncols, TableAlign::Left);

        for (offset, b) in blocks[start..end].iter_mut().enumerate() {
            if offset == 0 {
                b.kind = BlockKind::TableHeader;
                b.table_aligns = aligns.clone();
            } else {
                b.kind = BlockKind::TableRow;
                b.table_aligns.clear();
            }
            let mut runs = sanitize_table_runs(&b.runs);
            let have = runs
                .iter()
                .map(|r| r.text.bytes().filter(|&c| c == b'\t').count())
                .sum::<usize>()
                + 1;
            if have < ncols {
                runs.push(Run::plain("\t".repeat(ncols - have)));
                runs = merge_runs(&runs);
            }
            b.runs = runs;
        }
    }
}

// --- Alignment HTML attribute helpers --------------------------------------------------------

pub fn encode_aligns(aligns: &[TableAlign]) -> String {
    aligns
        .iter()
        .map(|a| match a {
            TableAlign::Left => "l",
            TableAlign::Center => "c",
            TableAlign::Right => "r",
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn decode_aligns(raw: &str) -> Vec<TableAlign> {
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split(',')
        .map(|s| match s.trim() {
            "c" | "center" => TableAlign::Center,
            "r" | "right" => TableAlign::Right,
            _ => TableAlign::Left,
        })
        .collect()
}

// --- GFM pipe-table parser & serializer ------------------------------------------------------

fn has_unescaped_pipe(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == '`' {
            let mut ticks = 0;
            while i + ticks < chars.len() && chars[i + ticks] == '`' {
                ticks += 1;
            }
            if let Some(close) = find_closing_ticks(&chars, i + ticks, ticks) {
                i = close + ticks;
                continue;
            }
            i += ticks;
            continue;
        }
        if chars[i] == '|' {
            return true;
        }
        i += 1;
    }
    false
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

/// Splits one GFM pipe-table row into trimmed cell strings, respecting `\|` escapes and
/// backtick code spans (so `` `a | b` `` never splits into two cells).
pub fn split_pipe_row(line: &str) -> Option<Vec<String>> {
    if !has_unescaped_pipe(line) {
        return None;
    }
    let trimmed = line.trim_matches(|c| c == ' ' || c == '\t');
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.is_empty() {
        return None;
    }

    let start = usize::from(chars.first() == Some(&'|'));
    let mut end = chars.len();
    if end > start && chars[end - 1] == '|' {
        let mut bs = 0;
        let mut k = end - 1;
        while k > start && chars[k - 1] == '\\' {
            bs += 1;
            k -= 1;
        }
        if bs % 2 == 0 {
            end -= 1;
        }
    }

    let mut cells: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut i = start;
    let mut code_ticks: usize = 0;

    while i < end {
        let ch = chars[i];
        if ch == '\\' {
            // Count consecutive backslashes to distinguish `\|` from `\\|`.
            let mut bs = 1;
            while i + bs < end && chars[i + bs] == '\\' {
                bs += 1;
            }
            if i + bs < end && chars[i + bs] == '|' {
                for _ in 0..(bs - 1) {
                    cur.push('\\');
                }
                if bs % 2 == 1 {
                    // Odd backslashes: the final `\` escapes `|`.
                    cur.push('|');
                    i += bs + 1;
                    continue;
                }
                // Even backslashes: keep all backslashes and let `|` be handled next.
                cur.push('\\');
                i += bs;
                continue;
            }
        }
        if ch == '`' {
            let mut run = 0;
            while i + run < end && chars[i + run] == '`' {
                run += 1;
            }
            if code_ticks == 0 {
                if find_closing_ticks(&chars[..end], i + run, run).is_some() {
                    code_ticks = run;
                }
            } else if run == code_ticks {
                code_ticks = 0;
            }
            for _ in 0..run {
                cur.push('`');
            }
            i += run;
            continue;
        }
        if ch == '|' && code_ticks == 0 {
            cells.push(cur.trim_matches(|c| c == ' ' || c == '\t').to_string());
            cur.clear();
            i += 1;
            continue;
        }
        cur.push(ch);
        i += 1;
    }
    cells.push(cur.trim_matches(|c| c == ' ' || c == '\t').to_string());
    if cells.is_empty() {
        return None;
    }
    Some(cells)
}

/// Parses a GFM delimiter row (`| --- | :---: | ---: |`) into per-column alignments.
pub fn parse_delimiter_row(line: &str) -> Option<Vec<TableAlign>> {
    if !line.contains('|') {
        return None;
    }
    let cells = split_pipe_row(line)?;
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in &cells {
        let c = cell.trim_matches(|ch| ch == ' ' || ch == '\t');
        if c.is_empty() {
            return None;
        }
        let left = c.starts_with(':');
        let right = c.ends_with(':');
        let inner = c
            .strip_prefix(':')
            .unwrap_or(c)
            .strip_suffix(':')
            .unwrap_or(c.strip_prefix(':').unwrap_or(c));
        if inner.is_empty() || !inner.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => TableAlign::Center,
            (false, true) => TableAlign::Right,
            _ => TableAlign::Left,
        });
    }
    Some(aligns)
}

fn interrupts_table(line: &str) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        return true;
    }
    if trimmed.starts_with('>') {
        return true;
    }
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
        return true;
    }
    if trimmed.starts_with(['-', '*', '+']) && trimmed.as_bytes().get(1) == Some(&b' ') {
        return true;
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && trimmed[digits..].starts_with(". ")
}

/// Parses a GFM pipe table starting at `lines[0]`, returning `(blocks, lines_consumed)`.
pub fn parse_gfm_table(
    lines: &[&str],
    parse_inline: impl Fn(&str) -> Vec<Run>,
) -> Option<(Vec<Block>, usize)> {
    let head_line = *lines.first()?;
    let delim_line = *lines.get(1)?;
    let aligns = parse_delimiter_row(delim_line)?;
    let header_cells = split_pipe_row(head_line)?;
    if header_cells.len() != aligns.len() || header_cells.is_empty() {
        return None;
    }
    let ncols = aligns.len();
    let build_row = |cells: Vec<String>, kind: BlockKind, row_aligns: Vec<TableAlign>| -> Block {
        let mut cell_runs = Vec::with_capacity(ncols);
        for c in 0..ncols {
            let raw = cells.get(c).map_or("", String::as_str);
            cell_runs.push(parse_inline(raw));
        }
        Block {
            kind,
            vid: None,
            runs: join_cell_runs(cell_runs),
            table_aligns: row_aligns,
        }
    };

    let mut out = vec![build_row(header_cells, BlockKind::TableHeader, aligns)];
    let mut consumed = 2;
    while let Some(&line) = lines.get(consumed) {
        if interrupts_table(line) {
            break;
        }
        let Some(cells) = split_pipe_row(line) else {
            break;
        };
        out.push(build_row(cells, BlockKind::TableRow, Vec::new()));
        consumed += 1;
    }
    Some((out, consumed))
}

fn escape_table_cell_pipes(md: &str) -> String {
    if !md.contains('|') {
        return md.to_string();
    }
    let mut out = String::with_capacity(md.len() + 4);
    for ch in md.chars() {
        if ch == '|' {
            out.push_str("\\|");
        } else {
            out.push(ch);
        }
    }
    out
}

/// Serializes a contiguous table slice `[TableHeader, TableRow*]` into GFM Markdown lines.
pub fn serialize_table_markdown(
    rows: &[&Block],
    pieces_of: impl Fn(&Block) -> Vec<Run>,
    markdown: bool,
) -> Vec<String> {
    let Some(header) = rows.first() else {
        return Vec::new();
    };
    if !markdown {
        return rows
            .iter()
            .map(|b| {
                pieces_of(b)
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<String>()
            })
            .collect();
    }
    let ncols = rows
        .iter()
        .map(|b| cell_count(&b.text()))
        .max()
        .unwrap_or(1)
        .max(1);
    let mut aligns = header.table_aligns.clone();
    aligns.resize(ncols, TableAlign::Left);

    let format_row = |b: &Block| -> String {
        let mut cells = cell_runs_of(&pieces_of(b));
        cells.resize_with(ncols, Vec::new);
        let mut line = String::from("|");
        for cell in cells {
            let md = escape_table_cell_pipes(&write_emphasis(&cell));
            line.push(' ');
            line.push_str(&md);
            line.push_str(" |");
        }
        line
    };

    let mut out = Vec::with_capacity(rows.len() + 1);
    out.push(format_row(header));
    let mut delim = String::from("|");
    for align in &aligns {
        delim.push(' ');
        delim.push_str(match align {
            TableAlign::Left => "---",
            TableAlign::Center => ":---:",
            TableAlign::Right => "---:",
        });
        delim.push_str(" |");
    }
    out.push(delim);
    for row in &rows[1..] {
        out.push(format_row(row));
    }
    out
}

// --- TSV spreadsheet paste parser ------------------------------------------------------------

/// Parses tab-separated spreadsheet data (2+ rows, uniform 2+ columns, respecting `"..."` quotes)
/// into `[TableHeader, TableRow*]`. Returns `None` for single-line text or tab-indented code.
pub fn parse_tsv_table(text: &str) -> Option<Vec<Block>> {
    let trimmed = text.strip_suffix('\n').unwrap_or(text);
    if !trimmed.contains('\t') || !trimmed.contains('\n') {
        return None;
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut chars = trimmed.chars().peekable();
    let mut at_cell_start = true;
    while let Some(c) = chars.next() {
        match c {
            '"' if at_cell_start => {
                while let Some(q) = chars.next() {
                    match q {
                        '"' if chars.peek() == Some(&'"') => {
                            chars.next();
                            cell.push('"');
                        }
                        '"' => break,
                        '\r' => {}
                        '\n' => cell.push(' '),
                        other => cell.push(other),
                    }
                }
                at_cell_start = false;
            }
            '\t' => {
                row.push(std::mem::take(&mut cell));
                at_cell_start = true;
            }
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                at_cell_start = true;
            }
            '\r' => {}
            other => {
                cell.push(other);
                at_cell_start = false;
            }
        }
    }
    row.push(cell);
    rows.push(row);

    // Drop trailing completely empty rows.
    while rows
        .last()
        .is_some_and(|r| r.iter().all(|c| c.trim().is_empty()))
    {
        rows.pop();
    }
    if rows.len() < 2 {
        return None;
    }
    let ncols = rows[0].len();
    if ncols < 2 || rows.iter().any(|r| r.len() != ncols) {
        return None;
    }
    // Avoid misclassifying tab-indented code (`\tfoo\n\tbar`) as a 2-column table.
    if rows.iter().all(|r| r[0].trim().is_empty()) {
        return None;
    }
    let mut blocks = Vec::with_capacity(rows.len());
    for (ri, r) in rows.into_iter().enumerate() {
        let cell_runs: Vec<Vec<Run>> = r
            .into_iter()
            .map(|c| {
                let t = c.trim();
                if t.is_empty() {
                    Vec::new()
                } else {
                    vec![Run::plain(t)]
                }
            })
            .collect();
        let kind = if ri == 0 {
            BlockKind::TableHeader
        } else {
            BlockKind::TableRow
        };
        let table_aligns = if ri == 0 {
            vec![TableAlign::Left; ncols]
        } else {
            Vec::new()
        };
        blocks.push(Block {
            kind,
            vid: None,
            runs: join_cell_runs(cell_runs),
            table_aligns,
        });
    }
    Some(blocks)
}

// --- Cell-preserving editing helpers ---------------------------------------------------------

/// Clears all non-`'\t'` characters in `from..to` of `block`, preserving every `'\t'` separator.
pub fn clear_row_range_preserving_tabs(block: &Block, from: usize, to: usize) -> Block {
    let len = block.len();
    let lo = from.min(len);
    let hi = to.clamp(lo, len);
    if lo == hi {
        return block.clone();
    }
    let (before, rest) = split_runs(&block.runs, lo);
    let (middle, after) = split_runs(&rest, hi - lo);
    let tabs = middle
        .iter()
        .map(|r| r.text.bytes().filter(|&b| b == b'\t').count())
        .sum::<usize>();
    let mut runs = before;
    if tabs > 0 {
        runs.push(Run::plain("\t".repeat(tabs)));
    }
    runs.extend(after);
    Block {
        kind: block.kind,
        vid: block.vid.clone(),
        runs: merge_runs(&runs),
        table_aligns: block.table_aligns.clone(),
    }
}

/// Inserts text into a single table cell, sanitizing `'\t'` and newlines to `' '` so cell
/// boundaries and row structure stay intact.
pub fn sanitize_cell_insert(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' | '\t' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// Navigation target for `Tab` / `Shift+Tab` inside a table.
/// Returns `Some(BlockEdit)` when the caret is in a table (appending a new row if tabbing forward
/// from the last cell of the last row), or `None` when not in a table.
pub fn tab_navigate(blocks: &[Block], pos: Pos, backward: bool) -> Option<BlockEdit> {
    let span = table_span(blocks, pos.block)?;
    let text = blocks[pos.block].text();
    let ranges = cell_ranges(&text);
    let ncols = ranges.len().max(1);
    let col = cell_index_at(&text, pos.offset).min(ncols - 1);

    if backward {
        if col > 0 {
            return Some(BlockEdit {
                blocks: blocks.to_vec(),
                caret: Pos::new(pos.block, ranges[col - 1].end),
            });
        }
        if pos.block > span.start {
            let prev_block = pos.block - 1;
            let prev_ranges = cell_ranges(&blocks[prev_block].text());
            let target = prev_ranges.last().map_or(0, |r| r.end);
            return Some(BlockEdit {
                blocks: blocks.to_vec(),
                caret: Pos::new(prev_block, target),
            });
        }
        return Some(BlockEdit {
            blocks: blocks.to_vec(),
            caret: Pos::new(pos.block, 0),
        });
    }

    if col + 1 < ncols {
        return Some(BlockEdit {
            blocks: blocks.to_vec(),
            caret: Pos::new(pos.block, ranges[col + 1].end),
        });
    }
    if pos.block + 1 < span.end {
        let next_block = pos.block + 1;
        let next_ranges = cell_ranges(&blocks[next_block].text());
        let target = next_ranges.first().map_or(0, |r| r.end);
        return Some(BlockEdit {
            blocks: blocks.to_vec(),
            caret: Pos::new(next_block, target),
        });
    }

    // Last cell of last row: append a new empty TableRow and jump to its first cell.
    let new_row = empty_row(BlockKind::TableRow, ncols, Vec::new());
    let mut next_blocks = Vec::with_capacity(blocks.len() + 1);
    next_blocks.extend_from_slice(&blocks[..span.end]);
    next_blocks.push(new_row);
    next_blocks.extend_from_slice(&blocks[span.end..]);
    Some(BlockEdit {
        blocks: next_blocks,
        caret: Pos::new(span.end, 0),
    })
}

/// Builds a starter empty table (`cols` columns × `rows` total rows, minimum 1×2).
pub fn starter_table(cols: usize, rows: usize) -> Vec<Block> {
    let cols = cols.max(1);
    let rows = rows.max(2);
    let mut out = Vec::with_capacity(rows);
    out.push(empty_row(
        BlockKind::TableHeader,
        cols,
        vec![TableAlign::Left; cols],
    ));
    for _ in 1..rows {
        out.push(empty_row(BlockKind::TableRow, cols, Vec::new()));
    }
    out
}

/// Deletes `start..end` when at least one touched block is a table block, preserving all
/// `'\t'` cell separators for partial/in-table ranges and cleanly removing whole tables when
/// selected in full.
pub fn delete_table_range(blocks: &[Block], start: Pos, end: Pos) -> BlockEdit {
    let replace_slice = |from: usize, count: usize, items: Vec<Block>| -> Vec<Block> {
        let mut out = Vec::with_capacity(blocks.len() + items.len());
        out.extend_from_slice(&blocks[..from]);
        out.extend(items);
        out.extend_from_slice(&blocks[(from + count).min(blocks.len())..]);
        if out.is_empty() {
            out.push(Block::blank());
        }
        out
    };

    if start.block == end.block {
        let updated =
            clear_row_range_preserving_tabs(&blocks[start.block], start.offset, end.offset);
        return BlockEdit {
            blocks: replace_slice(start.block, 1, vec![updated]),
            caret: start,
        };
    }

    let first = &blocks[start.block];
    let last = &blocks[end.block];

    // Selection entirely within a single contiguous table.
    if first.kind.is_table()
        && last.kind.is_table()
        && let Some(span) = table_span(blocks, start.block)
        && end.block < span.end
    {
        let covers_whole_table = start.block == span.start
            && start.offset == 0
            && end.block + 1 == span.end
            && end.offset >= last.len();
        if covers_whole_table {
            return BlockEdit {
                blocks: replace_slice(
                    start.block,
                    end.block - start.block + 1,
                    vec![Block::blank()],
                ),
                caret: Pos::new(start.block, 0),
            };
        }
        // Clear selected cell contents across touched rows, keeping grid structure intact.
        let mut updated = Vec::with_capacity(end.block - start.block + 1);
        for (i, block) in blocks
            .iter()
            .enumerate()
            .take(end.block + 1)
            .skip(start.block)
        {
            let lo = if i == start.block { start.offset } else { 0 };
            let hi = if i == end.block {
                end.offset
            } else {
                block.len()
            };
            updated.push(clear_row_range_preserving_tabs(block, lo, hi));
        }
        return BlockEdit {
            blocks: replace_slice(start.block, end.block - start.block + 1, updated),
            caret: start,
        };
    }

    // Selection crosses a table boundary (prose -> table, table -> prose, or wraps a whole table).
    let mut kept = Vec::new();
    let caret;
    if !first.kind.is_table() && !last.kind.is_table() {
        let (left, _) = split_runs(&first.runs, start.offset);
        let (_, right) = split_runs(&last.runs, end.offset);
        let runs = merge_runs(&[left, right].concat());
        let joined = if runs.is_empty() {
            Block::blank()
        } else {
            let src = if start.offset == 0 { last } else { first };
            crate::blocks::with_runs(src.kind, src.vid.as_ref(), runs)
        };
        kept.push(joined);
        caret = start;
    } else {
        // Keep surviving prefix of `first`.
        if first.kind.is_table() {
            if start.offset > 0 {
                kept.push(clear_row_range_preserving_tabs(
                    first,
                    start.offset,
                    first.len(),
                ));
                caret = start;
            } else {
                caret = Pos::new(start.block, 0);
            }
        } else {
            let (left, _) = split_runs(&first.runs, start.offset);
            if start.offset > 0 || !left.is_empty() {
                kept.push(crate::blocks::with_runs(
                    first.kind,
                    first.vid.as_ref(),
                    left,
                ));
                caret = start;
            } else {
                caret = Pos::new(start.block, 0);
            }
        }
        // Keep surviving suffix of `last`.
        if last.kind.is_table() {
            if end.offset < last.len() {
                kept.push(clear_row_range_preserving_tabs(last, 0, end.offset));
            }
        } else {
            let (_, right) = split_runs(&last.runs, end.offset);
            if !right.is_empty() || kept.is_empty() {
                kept.push(crate::blocks::with_runs(
                    last.kind,
                    last.vid.as_ref(),
                    right,
                ));
            }
        }
        if kept.is_empty() {
            kept.push(Block::blank());
        }
    }
    let next_blocks = replace_slice(start.block, end.block - start.block + 1, kept);
    let caret_block = caret.block.min(next_blocks.len().saturating_sub(1));
    let caret_off = caret.offset.min(next_blocks[caret_block].len());
    BlockEdit {
        blocks: next_blocks,
        caret: Pos::new(caret_block, caret_off),
    }
}

/// Serializes a contiguous table slice into semantic HTML `<table><thead>...<tbody>...</table>`.
pub fn serialize_table_semantic_html(
    blocks: &[Block],
    start: usize,
    end: usize,
    runs_html: impl Fn(&[Run]) -> String,
) -> String {
    let aligns = table_aligns_at(blocks, start);
    let align_attr = |col: usize| match aligns.get(col).copied().unwrap_or_default() {
        TableAlign::Left => "",
        TableAlign::Center => " style=\"text-align:center\"",
        TableAlign::Right => " style=\"text-align:right\"",
    };
    let mut out = String::from("<table><thead><tr>");
    for (c, cell) in cell_runs_of(&blocks[start].runs).iter().enumerate() {
        out.push_str(&format!("<th{}>{}</th>", align_attr(c), runs_html(cell)));
    }
    out.push_str("</tr></thead>");
    if end > start + 1 {
        out.push_str("<tbody>");
        for row in &blocks[start + 1..end] {
            out.push_str("<tr>");
            for (c, cell) in cell_runs_of(&row.runs).iter().enumerate() {
                out.push_str(&format!("<td{}>{}</td>", align_attr(c), runs_html(cell)));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbody>");
    }
    out.push_str("</table>");
    out
}

/// Parses HTML `align` / `style="text-align:..."` attributes for a `<th>`/`<td>` cell.
pub fn parse_html_cell_align(align_attr: Option<&str>, style_attr: Option<&str>) -> TableAlign {
    if let Some(a) = align_attr {
        match a.trim().to_ascii_lowercase().as_str() {
            "center" => return TableAlign::Center,
            "right" => return TableAlign::Right,
            _ => {}
        }
    }
    if let Some(style) = style_attr {
        for decl in style.split(';') {
            let Some((prop, val)) = decl.split_once(':') else {
                continue;
            };
            if prop.trim().eq_ignore_ascii_case("text-align") {
                return match val.trim().to_ascii_lowercase().as_str() {
                    "center" => TableAlign::Center,
                    "right" | "end" => TableAlign::Right,
                    _ => TableAlign::Left,
                };
            }
        }
    }
    TableAlign::Left
}

/// Converts parsed HTML table rows into `[TableHeader, TableRow*]` blocks.
pub fn build_html_table_blocks(rows: Vec<Vec<Vec<Run>>>, aligns: Vec<TableAlign>) -> Vec<Block> {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return Vec::new();
    }
    let mut aligns = aligns;
    aligns.resize(ncols, TableAlign::Left);
    rows.into_iter()
        .enumerate()
        .map(|(ri, mut row)| {
            row.resize_with(ncols, Vec::new);
            Block {
                kind: if ri == 0 {
                    BlockKind::TableHeader
                } else {
                    BlockKind::TableRow
                },
                vid: None,
                runs: join_cell_runs(row),
                table_aligns: if ri == 0 { aligns.clone() } else { Vec::new() },
            }
        })
        .collect()
}

/// Handles `Enter` (`split_block`) inside a table row.
pub fn split_table_row(blocks: &[Block], pos: Pos) -> BlockEdit {
    let block = &blocks[pos.block];
    let span = table_span(blocks, pos.block);
    let ncols = cell_count(&block.text());
    let is_empty_last_body = block.kind == BlockKind::TableRow
        && span.is_some_and(|s| pos.block + 1 == s.end)
        && row_is_empty(block);
    let mut out = Vec::with_capacity(blocks.len() + 1);
    if is_empty_last_body {
        out.extend_from_slice(&blocks[..pos.block]);
        out.push(Block::blank());
        out.extend_from_slice(&blocks[pos.block + 1..]);
        return BlockEdit {
            blocks: out,
            caret: Pos::new(pos.block, 0),
        };
    }
    out.extend_from_slice(&blocks[..=pos.block]);
    out.push(empty_row(BlockKind::TableRow, ncols, Vec::new()));
    out.extend_from_slice(&blocks[pos.block + 1..]);
    BlockEdit {
        blocks: out,
        caret: Pos::new(pos.block + 1, 0),
    }
}

/// Handles `Backspace` at column 0 (`merge_backward`) inside a table row.
pub fn merge_table_backward(blocks: &[Block], index: usize) -> Option<BlockEdit> {
    let block = &blocks[index];
    if !row_is_empty(block) {
        return None;
    }
    let mut out = Vec::with_capacity(blocks.len());
    if block.kind == BlockKind::TableRow && index > 0 {
        let prev_len = blocks[index - 1].len();
        out.extend_from_slice(&blocks[..index]);
        out.extend_from_slice(&blocks[index + 1..]);
        return Some(BlockEdit {
            blocks: out,
            caret: Pos::new(index - 1, prev_len),
        });
    }
    if table_span(blocks, index).is_some_and(|s| s.len() == 1) {
        out.extend_from_slice(&blocks[..index]);
        out.push(Block::blank());
        out.extend_from_slice(&blocks[index + 1..]);
        return Some(BlockEdit {
            blocks: out,
            caret: Pos::new(index, 0),
        });
    }
    None
}

/// First non-blank byte offset inside the cell containing `offset`, or `cell.start` if empty.
pub fn cell_first_non_blank(text: &str, offset: usize) -> usize {
    let cell = cell_bounds_at(text, offset);
    let slice = &text[cell.clone()];
    for (i, ch) in slice.char_indices() {
        if !is_space(ch) {
            return cell.start + i;
        }
    }
    cell.start
}
