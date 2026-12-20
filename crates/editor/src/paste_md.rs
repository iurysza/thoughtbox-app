//! Markdown paste parser supporting CommonMark `*` and word-boundary `_` emphasis.

use crate::blocks::merge_runs;
use crate::chars::{is_punctuation, is_space};
use crate::links::safe_href;
use crate::model::{Block, BlockKind, Run};
use crate::paste::{ParsedPaste, blocks_have_formatting, finish_parsed};

// --- Markdown paste parser -> ParsedPaste ----------------------------------------------------

/// Parses plain text that may contain Markdown formatting.
///
/// If no Markdown block or inline structure is detected, returns the exact plain lines untouched
/// so ordinary text (`foo_bar_baz`, `2 * 3 * 4`, Windows paths, prose) is never mangled.
pub fn parse_clipboard_markdown(text: &str) -> ParsedPaste {
    let normalized = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let raw_lines: Vec<&str> = normalized.split('\n').collect();
    let parsed = parse_markdown_lines(&raw_lines);
    if blocks_have_formatting(&parsed) {
        return finish_parsed(parsed);
    }
    if let Some(tsv_blocks) = crate::table::parse_tsv_table(&normalized) {
        return finish_parsed(tsv_blocks);
    }
    // No Markdown structure found: keep literal plain lines verbatim.
    let plain_blocks: Vec<Block> = raw_lines
        .iter()
        .map(|line| {
            if line.is_empty() {
                Block::blank()
            } else {
                Block::new(BlockKind::P, vec![Run::plain(*line)])
            }
        })
        .collect();
    ParsedPaste {
        inline: plain_blocks.len() == 1 && plain_blocks[0].kind == BlockKind::P,
        blocks: plain_blocks,
        rich: false,
    }
}

fn strip_optional_indent(line: &str) -> &str {
    let spaces = line.bytes().take(3).take_while(|&b| b == b' ').count();
    &line[spaces..]
}

fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    let trimmed = strip_optional_indent(line);
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after = &trimmed[hashes..];
    if !after.starts_with(' ') && !after.starts_with('\t') {
        return None;
    }
    let rest = after.trim_start_matches([' ', '\t']);
    // Strip optional CommonMark closing `#` sequence preceded by whitespace.
    let without_trailing_ws = rest.trim_end_matches([' ', '\t']);
    let body = {
        let stripped_hashes = without_trailing_ws.trim_end_matches('#');
        if stripped_hashes.len() < without_trailing_ws.len()
            && (stripped_hashes.is_empty()
                || stripped_hashes.ends_with(' ')
                || stripped_hashes.ends_with('\t'))
        {
            stripped_hashes.trim_end_matches([' ', '\t'])
        } else {
            without_trailing_ws
        }
    };
    Some((hashes as u8, body))
}

fn parse_ol_prefix(line: &str) -> Option<&str> {
    let trimmed = strip_optional_indent(line);
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let rest = &trimmed[digits..];
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

fn parse_ul_prefix(line: &str) -> Option<&str> {
    let trimmed = strip_optional_indent(line);
    let first = trimmed.as_bytes().first()?;
    if matches!(first, b'-' | b'*' | b'+') && trimmed.as_bytes().get(1) == Some(&b' ') {
        Some(&trimmed[2..])
    } else {
        None
    }
}

fn fence_prefix(line: &str) -> Option<(u8, usize)> {
    let trimmed = strip_optional_indent(line);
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

fn parse_markdown_lines(lines: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut fence: Option<(u8, usize, usize)> = None; // (char, len, line_count)

    let mut idx = 0;
    while idx < lines.len() {
        let line = lines[idx];
        idx += 1;
        if let Some((fch, flen, count)) = fence {
            let trimmed = strip_optional_indent(line);
            let close_len = trimmed.bytes().take_while(|&b| b == fch).count();
            if close_len >= flen && trimmed[close_len..].chars().all(is_space) {
                if count == 0 {
                    blocks.push(Block::new(BlockKind::Code, Vec::new()));
                }
                fence = None;
                continue;
            }
            let runs = if line.is_empty() {
                Vec::new()
            } else {
                vec![Run::plain(line)]
            };
            blocks.push(Block::new(BlockKind::Code, runs));
            fence = Some((fch, flen, count + 1));
            continue;
        }

        if let Some((fch, flen)) = fence_prefix(line) {
            fence = Some((fch, flen, 0));
            continue;
        }
        if line.is_empty() {
            blocks.push(Block::blank());
            continue;
        }
        if let Some((table_blocks, consumed)) =
            crate::table::parse_gfm_table(&lines[idx - 1..], read_paste_inline)
        {
            blocks.extend(table_blocks);
            idx += consumed - 1;
            continue;
        }
        if let Some((level, body)) = parse_atx_heading(line) {
            blocks.push(Block::new(BlockKind::H(level), read_paste_inline(body)));
            continue;
        }
        let trimmed = strip_optional_indent(line);
        if let Some(rest) = trimmed.strip_prefix('>') {
            let body = rest.strip_prefix(' ').unwrap_or(rest);
            blocks.push(Block::new(BlockKind::Quote, read_paste_inline(body)));
            continue;
        }
        if let Some((checked, body)) = crate::tasks::parse_gfm_task_prefix_indented(line) {
            blocks.push(Block::new(
                BlockKind::Task(checked),
                read_paste_inline(body),
            ));
            continue;
        }
        if let Some(body) = parse_ul_prefix(line) {
            blocks.push(Block::new(BlockKind::Ul, read_paste_inline(body)));
            continue;
        }
        if let Some(body) = parse_ol_prefix(line) {
            blocks.push(Block::new(BlockKind::Ol, read_paste_inline(body)));
            continue;
        }
        blocks.push(Block::new(BlockKind::P, read_paste_inline(line)));
    }

    if let Some((_, _, 0)) = fence {
        blocks.push(Block::new(BlockKind::Code, Vec::new()));
    }
    blocks
}

// --- Inline Markdown parser with `*` AND CommonMark word-boundary `_` ------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    code: bool,
    href: Option<String>,
}

enum InlineNode {
    Text {
        text: String,
        style: InlineStyle,
    },
    Delim {
        ch: char,
        count: usize,
        size: usize,
        can_open: bool,
        can_close: bool,
        style: InlineStyle,
    },
}

fn find_closing_backticks(line: &[char], from: usize, tick_len: usize) -> Option<usize> {
    let mut i = from;
    while i < line.len() {
        if line[i] != '`' {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < line.len() && line[j] == '`' {
            j += 1;
        }
        if j - i == tick_len {
            return Some(i);
        }
        i = j;
    }
    None
}

fn starts_ci_chars(line: &[char], at: usize, tag: &str) -> bool {
    let tag_chars: Vec<char> = tag.chars().collect();
    at + tag_chars.len() <= line.len()
        && line[at..at + tag_chars.len()]
            .iter()
            .zip(&tag_chars)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
}

fn has_closing_u(line: &[char], from: usize) -> bool {
    let mut i = from;
    while i < line.len() {
        if line[i] == '`' {
            let mut end = i;
            while end < line.len() && line[end] == '`' {
                end += 1;
            }
            i = match find_closing_backticks(line, end, end - i) {
                Some(close) => close + (end - i),
                None => end,
            };
            continue;
        }
        if starts_ci_chars(line, i, "</u>") {
            return true;
        }
        i += 1;
    }
    false
}

struct InlineLink {
    label: String,
    href: String,
    end: usize,
}

fn find_inline_link(line: &[char], open: usize) -> Option<InlineLink> {
    if open > 0 && line[open - 1] == '!' {
        return None;
    }
    let mut close_bracket = None;
    let mut i = open + 1;
    while i < line.len() {
        let ch = line[i];
        if ch == '\\' && i + 1 < line.len() {
            i += 2;
            continue;
        }
        if ch == '`' {
            let mut end = i;
            while end < line.len() && line[end] == '`' {
                end += 1;
            }
            i = match find_closing_backticks(line, end, end - i) {
                Some(close) => close + (end - i),
                None => end,
            };
            continue;
        }
        if ch == '[' {
            return None;
        }
        if ch == ']' {
            close_bracket = Some(i);
            break;
        }
        i += 1;
    }
    let cb = close_bracket?;
    if cb <= open + 1 || line.get(cb + 1) != Some(&'(') {
        return None;
    }
    // Support optional angle brackets `<https://...>` and optional title `"title"`.
    let mut url_start = cb + 2;
    while url_start < line.len() && is_space(line[url_start]) {
        url_start += 1;
    }
    let mut depth = 0usize;
    let mut close_paren = None;
    let mut url_end = None;
    for (k, &ch) in line.iter().enumerate().skip(url_start) {
        if is_space(ch) {
            if url_end.is_none() {
                url_end = Some(k);
            }
            continue;
        }
        if ch == '(' && url_end.is_none() {
            depth += 1;
        } else if ch == ')' {
            if depth == 0 {
                close_paren = Some(k);
                break;
            }
            depth -= 1;
        }
    }
    let cp = close_paren?;
    let ue = url_end.unwrap_or(cp);
    let raw: String = line[url_start..ue].iter().collect();
    let trimmed = raw
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(&raw);
    let href = safe_href(trimmed)?;
    Some(InlineLink {
        label: line[open + 1..cb].iter().collect(),
        href,
        end: cp + 1,
    })
}

/// Parses inline Markdown including `*`/`**`/`***`, CommonMark word-boundary `_`/`__`/`___`,
/// `` `code` ``, `<u>underline</u>`, and `[label](url)`.
pub fn read_paste_inline(text: &str) -> Vec<Run> {
    parse_inline_runs(text, true)
}

/// Shared inline Markdown parser. When `unescape_backslashes` is `false`, backslash-escaped
/// delimiters (`\*`, `\_`, `` \` ``, `\[`, `\]`) stay verbatim so repeated formatting passes
/// remain strictly idempotent.
pub(crate) fn parse_inline_runs(text: &str, unescape_backslashes: bool) -> Vec<Run> {
    if !text.contains(['*', '_', '`', '<', '[']) {
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![Run::plain(text)]
        };
    }
    let line: Vec<char> = text.chars().collect();
    let mut nodes: Vec<InlineNode> = Vec::new();
    let mut buf = String::new();
    let mut underline_depth = 0usize;
    let current = |depth: usize| InlineStyle {
        underline: depth > 0,
        ..InlineStyle::default()
    };
    let flush = |buf: &mut String, nodes: &mut Vec<InlineNode>, depth: usize| {
        if !buf.is_empty() {
            nodes.push(InlineNode::Text {
                text: std::mem::take(buf),
                style: current(depth),
            });
        }
    };

    let mut i = 0;
    while i < line.len() {
        let ch = line[i];
        if ch == '\\' && matches!(line.get(i + 1), Some('*' | '_' | '`' | '[' | ']')) {
            if !unescape_backslashes {
                buf.push('\\');
            }
            buf.push(line[i + 1]);
            i += 2;
            continue;
        }
        if ch == '['
            && let Some(link) = find_inline_link(&line, i)
        {
            flush(&mut buf, &mut nodes, underline_depth);
            let outer = current(underline_depth);
            for inner in parse_inline_runs(&link.label, unescape_backslashes) {
                nodes.push(InlineNode::Text {
                    text: inner.text,
                    style: InlineStyle {
                        bold: inner.bold,
                        italic: inner.italic,
                        underline: outer.underline || inner.underline,
                        code: inner.code,
                        href: Some(link.href.clone()),
                    },
                });
            }
            i = link.end;
            continue;
        }
        if ch == '<' {
            if starts_ci_chars(&line, i, "<u>") && has_closing_u(&line, i + 3) {
                flush(&mut buf, &mut nodes, underline_depth);
                underline_depth += 1;
                i += 3;
                continue;
            }
            if starts_ci_chars(&line, i, "</u>") && underline_depth > 0 {
                flush(&mut buf, &mut nodes, underline_depth);
                underline_depth -= 1;
                i += 4;
                continue;
            }
        }
        if ch == '`' {
            let mut end = i;
            while end < line.len() && line[end] == '`' {
                end += 1;
            }
            let tick_len = end - i;
            if let Some(close) = find_closing_backticks(&line, end, tick_len) {
                flush(&mut buf, &mut nodes, underline_depth);
                let mut raw: Vec<char> = line[end..close].to_vec();
                if raw.len() >= 2
                    && raw[0] == ' '
                    && raw[raw.len() - 1] == ' '
                    && raw.iter().any(|&c| c != ' ')
                {
                    raw = raw[1..raw.len() - 1].to_vec();
                }
                nodes.push(InlineNode::Text {
                    text: raw.into_iter().collect(),
                    style: InlineStyle {
                        code: true,
                        ..current(underline_depth)
                    },
                });
                i = close + tick_len;
                continue;
            }
            buf.extend(&line[i..end]);
            i = end;
            continue;
        }
        if ch != '*' && ch != '_' {
            buf.push(ch);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < line.len() && line[j] == ch {
            j += 1;
        }
        flush(&mut buf, &mut nodes, underline_depth);
        let before = if i > 0 { line[i - 1] } else { ' ' };
        let after = line.get(j).copied().unwrap_or(' ');
        let left_flanking = !is_space(after)
            && (!is_punctuation(after) || is_space(before) || is_punctuation(before));
        let right_flanking = !is_space(before)
            && (!is_punctuation(before) || is_space(after) || is_punctuation(after));
        // CommonMark §6.2: `_` does not open/close intraword (protects `foo_bar_baz`).
        let (can_open, can_close) = if ch == '_' {
            (
                left_flanking && (!right_flanking || is_punctuation(before)),
                right_flanking && (!left_flanking || is_punctuation(after)),
            )
        } else {
            (left_flanking, right_flanking)
        };
        nodes.push(InlineNode::Delim {
            ch,
            count: j - i,
            size: j - i,
            can_open,
            can_close,
            style: current(underline_depth),
        });
        i = j;
    }
    flush(&mut buf, &mut nodes, underline_depth);

    for c in 0..nodes.len() {
        let (closer_ch, closer_size, closer_can_open) = match &nodes[c] {
            InlineNode::Delim {
                ch,
                size,
                can_close: true,
                can_open,
                ..
            } => (*ch, *size, *can_open),
            _ => continue,
        };
        loop {
            let closer_count = match &nodes[c] {
                InlineNode::Delim { count, .. } => *count,
                _ => 0,
            };
            if closer_count == 0 {
                break;
            }
            let mut found = None;
            for o in (0..c).rev() {
                if let InlineNode::Delim {
                    ch,
                    count,
                    size,
                    can_open: true,
                    can_close,
                    ..
                } = &nodes[o]
                {
                    if *ch != closer_ch || *count == 0 {
                        continue;
                    }
                    let both = *can_close || closer_can_open;
                    if both
                        && (size + closer_size) % 3 == 0
                        && !(size % 3 == 0 && closer_size % 3 == 0)
                    {
                        continue;
                    }
                    found = Some(o);
                    break;
                }
            }
            let Some(o) = found else { break };
            let opener_count = match &nodes[o] {
                InlineNode::Delim { count, .. } => *count,
                _ => break,
            };
            let used = if opener_count >= 2 && closer_count >= 2 {
                2
            } else {
                1
            };
            for node in &mut nodes[o + 1..c] {
                match node {
                    InlineNode::Text { style, .. } => {
                        if used == 2 {
                            style.bold = true;
                        } else {
                            style.italic = true;
                        }
                    }
                    InlineNode::Delim {
                        style,
                        can_open,
                        can_close,
                        ..
                    } => {
                        if used == 2 {
                            style.bold = true;
                        } else {
                            style.italic = true;
                        }
                        *can_open = false;
                        *can_close = false;
                    }
                }
            }
            if let InlineNode::Delim { count, .. } = &mut nodes[o] {
                *count -= used;
            }
            if let InlineNode::Delim { count, .. } = &mut nodes[c] {
                *count -= used;
            }
        }
    }

    let runs: Vec<Run> = nodes
        .into_iter()
        .map(|node| {
            let (text, style) = match node {
                InlineNode::Text { text, style } => (text, style),
                InlineNode::Delim {
                    ch, count, style, ..
                } => (ch.to_string().repeat(count), style),
            };
            Run {
                text,
                bold: style.bold,
                italic: style.italic,
                underline: style.underline,
                code: style.code,
                href: style.href,
                ..Run::default()
            }
        })
        .collect();
    merge_runs(&runs)
}
