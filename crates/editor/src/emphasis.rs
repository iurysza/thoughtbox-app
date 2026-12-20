//! Bold, italic, underline, inline code and links in a line of Markdown (the original's
//! `doc/emphasis.ts`): `**bold**`, `*italic*`, `<u>underline</u>`, `` `code` ``,
//! `[label](url)`, and `\*` / `` \` `` / `\[` / `\]` for literal markers. Only `*` is read and
//! written for emphasis. Reading follows CommonMark's rules for code spans, links and `*`.

use crate::chars::{is_punctuation, is_space};
use crate::links::safe_href;
use crate::model::Run;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    code: bool,
    href: Option<String>,
}

enum Node {
    Text {
        text: String,
        style: Style,
    },
    Stars {
        count: usize,
        size: usize,
        can_open: bool,
        can_close: bool,
        style: Style,
    },
}

/// The text as it reads: what is bold, italic, underlined, code or linked (spaces only
/// matter inside code).
pub fn reading_of(runs: &[Run]) -> String {
    let mut out = String::new();
    for run in runs {
        let link = run
            .href
            .as_ref()
            .map(|h| format!("\u{5}{h}\u{6}"))
            .unwrap_or_default();
        for ch in run.text.chars() {
            out.push(ch);
            if !is_space(ch) {
                if run.bold {
                    out.push('\u{1}');
                }
                if run.italic {
                    out.push('\u{2}');
                }
                if run.underline {
                    out.push('\u{4}');
                }
            }
            if run.code {
                out.push('\u{3}');
            }
            out.push_str(&link);
        }
    }
    out
}

fn same_style(a: &Run, b: &Run) -> bool {
    a.bold == b.bold
        && a.italic == b.italic
        && a.underline == b.underline
        && a.code == b.code
        && a.href == b.href
}

fn merge(runs: &[Run]) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        match merged.last_mut() {
            Some(last) if same_style(last, run) => last.text.push_str(&run.text),
            _ => merged.push(Run {
                text: run.text.clone(),
                bold: run.bold,
                italic: run.italic,
                underline: run.underline,
                code: run.code,
                href: run.href.clone(),
                ..Run::default()
            }),
        }
    }
    merged
}

fn find_closing_ticks(line: &[char], from: usize, tick_len: usize) -> Option<usize> {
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

fn format_code_span(text: &str) -> String {
    let mut longest = 0;
    let mut current = 0;
    for c in text.chars() {
        if c == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    let fence = "`".repeat(longest + 1);
    let edge_tick = text.starts_with('`') || text.ends_with('`');
    let padded = text.chars().count() >= 2
        && text.starts_with(' ')
        && text.ends_with(' ')
        && text.chars().any(|c| c != ' ');
    if edge_tick || padded {
        format!("{fence} {text} {fence}")
    } else {
        format!("{fence}{text}{fence}")
    }
}

fn starts_ci(line: &[char], at: usize, tag: &str) -> bool {
    let tag: Vec<char> = tag.chars().collect();
    at + tag.len() <= line.len()
        && line[at..at + tag.len()]
            .iter()
            .zip(&tag)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
}

fn has_closing_underline(line: &[char], from: usize) -> bool {
    let mut i = from;
    while i < line.len() {
        if line[i] == '`' {
            let mut tick_end = i;
            while tick_end < line.len() && line[tick_end] == '`' {
                tick_end += 1;
            }
            i = match find_closing_ticks(line, tick_end, tick_end - i) {
                Some(close) => close + (tick_end - i),
                None => tick_end,
            };
            continue;
        }
        if starts_ci(line, i, "</u>") {
            return true;
        }
        i += 1;
    }
    false
}

struct ParsedLink {
    label: String,
    href: String,
    end: usize,
}

fn find_markdown_link_at(line: &[char], open: usize) -> Option<ParsedLink> {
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
            let mut tick_end = i;
            while tick_end < line.len() && line[tick_end] == '`' {
                tick_end += 1;
            }
            i = match find_closing_ticks(line, tick_end, tick_end - i) {
                Some(close) => close + (tick_end - i),
                None => tick_end,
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
    let mut depth = 0;
    let mut close_paren = None;
    for (k, &ch) in line.iter().enumerate().skip(cb + 2) {
        if is_space(ch) {
            return None;
        }
        if ch == '(' {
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
    let raw: String = line[cb + 2..cp].iter().collect();
    let href = safe_href(&raw)?;
    Some(ParsedLink {
        label: line[open + 1..cb].iter().collect(),
        href,
        end: cp + 1,
    })
}

/// A line of Markdown read into runs. Markers that do not pair up stay as text.
pub fn read_emphasis(text: &str) -> Vec<Run> {
    if !text.contains(['*', '`', '\\', '<', '[']) {
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![Run::plain(text)]
        };
    }
    let line: Vec<char> = text.chars().collect();
    let mut nodes: Vec<Node> = Vec::new();
    let mut buf = String::new();
    let mut underline_depth = 0usize;
    let current = |depth: usize| Style {
        underline: depth > 0,
        ..Style::default()
    };
    let flush = |buf: &mut String, nodes: &mut Vec<Node>, depth: usize| {
        if !buf.is_empty() {
            nodes.push(Node::Text {
                text: std::mem::take(buf),
                style: current(depth),
            });
        }
    };
    let mut i = 0;
    while i < line.len() {
        let ch = line[i];
        if ch == '\\' && matches!(line.get(i + 1), Some('*' | '`' | '[' | ']')) {
            buf.push(line[i + 1]);
            i += 2;
            continue;
        }
        if ch == '['
            && let Some(link) = find_markdown_link_at(&line, i)
        {
            flush(&mut buf, &mut nodes, underline_depth);
            let outer = current(underline_depth);
            for inner in read_emphasis(&link.label) {
                let style = Style {
                    bold: inner.bold,
                    italic: inner.italic,
                    underline: outer.underline || inner.underline,
                    code: inner.code,
                    href: Some(link.href.clone()),
                };
                nodes.push(Node::Text {
                    text: inner.text,
                    style,
                });
            }
            i = link.end;
            continue;
        }
        if ch == '<' {
            if starts_ci(&line, i, "<u>") && has_closing_underline(&line, i + 3) {
                flush(&mut buf, &mut nodes, underline_depth);
                underline_depth += 1;
                i += 3;
                continue;
            }
            if starts_ci(&line, i, "</u>") && underline_depth > 0 {
                flush(&mut buf, &mut nodes, underline_depth);
                underline_depth -= 1;
                i += 4;
                continue;
            }
        }
        if ch == '`' {
            let mut tick_end = i;
            while tick_end < line.len() && line[tick_end] == '`' {
                tick_end += 1;
            }
            let tick_len = tick_end - i;
            if let Some(close) = find_closing_ticks(&line, tick_end, tick_len) {
                flush(&mut buf, &mut nodes, underline_depth);
                let mut raw: Vec<char> = line[tick_end..close].to_vec();
                if raw.len() >= 2
                    && raw[0] == ' '
                    && raw[raw.len() - 1] == ' '
                    && raw.iter().any(|c| *c != ' ')
                {
                    raw = raw[1..raw.len() - 1].to_vec();
                }
                nodes.push(Node::Text {
                    text: raw.into_iter().collect(),
                    style: Style {
                        code: true,
                        ..current(underline_depth)
                    },
                });
                i = close + tick_len;
                continue;
            }
            buf.extend(&line[i..tick_end]);
            i = tick_end;
            continue;
        }
        if ch != '*' {
            buf.push(ch);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < line.len() && line[j] == '*' {
            j += 1;
        }
        flush(&mut buf, &mut nodes, underline_depth);
        let before = if i > 0 { line[i - 1] } else { ' ' };
        let after = line.get(j).copied().unwrap_or(' ');
        let left = !is_space(after)
            && (!is_punctuation(after) || is_space(before) || is_punctuation(before));
        let right = !is_space(before)
            && (!is_punctuation(before) || is_space(after) || is_punctuation(after));
        nodes.push(Node::Stars {
            count: j - i,
            size: j - i,
            can_open: left,
            can_close: right,
            style: current(underline_depth),
        });
        i = j;
    }
    flush(&mut buf, &mut nodes, underline_depth);

    for c in 0..nodes.len() {
        let (closer_size, closer_can_open) = match &nodes[c] {
            Node::Stars {
                size,
                can_close: true,
                can_open,
                ..
            } => (*size, *can_open),
            _ => continue,
        };
        loop {
            let closer_count = match &nodes[c] {
                Node::Stars { count, .. } => *count,
                _ => 0,
            };
            if closer_count == 0 {
                break;
            }
            let mut found = None;
            for o in (0..c).rev() {
                if let Node::Stars {
                    count,
                    size,
                    can_open: true,
                    can_close,
                    ..
                } = &nodes[o]
                {
                    if *count == 0 {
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
                Node::Stars { count, .. } => *count,
                _ => break,
            };
            let used = if opener_count >= 2 && closer_count >= 2 {
                2
            } else {
                1
            };
            for node in &mut nodes[o + 1..c] {
                match node {
                    Node::Text { style, .. } => {
                        if used == 2 {
                            style.bold = true
                        } else {
                            style.italic = true
                        }
                    }
                    Node::Stars {
                        style,
                        can_open,
                        can_close,
                        ..
                    } => {
                        if used == 2 {
                            style.bold = true
                        } else {
                            style.italic = true
                        }
                        *can_open = false;
                        *can_close = false;
                    }
                }
            }
            if let Node::Stars { count, .. } = &mut nodes[o] {
                *count -= used;
            }
            if let Node::Stars { count, .. } = &mut nodes[c] {
                *count -= used;
            }
        }
    }

    let runs: Vec<Run> = nodes
        .into_iter()
        .map(|node| {
            let (text, style) = match node {
                Node::Text { text, style } => (text, style),
                Node::Stars { count, style, .. } => ("*".repeat(count), style),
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
    merge(&runs)
}

#[derive(Clone)]
struct Unit {
    raw: String,
    is_code: bool,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Flag {
    Bold,
    Italic,
    Underline,
}

fn flag_of(u: &Unit, flag: Flag) -> bool {
    match flag {
        Flag::Bold => u.bold,
        Flag::Italic => u.italic,
        Flag::Underline => u.underline,
    }
}

fn emit(units: &[Unit], escape: &dyn Fn(&Unit) -> String) -> String {
    let is_sp = |u: &Unit| {
        !u.is_code && u.raw.chars().next().is_some_and(is_space) && u.raw.chars().count() == 1
    };
    let stretches = |flag: Flag, part: &dyn Fn(usize) -> (isize, isize)| -> Vec<(usize, usize)> {
        let mut found = Vec::new();
        let mut i = 0;
        while i < units.len() {
            if !flag_of(&units[i], flag) {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < units.len() && flag_of(&units[j], flag) && part(j) == part(i) {
                j += 1;
            }
            let (mut start, mut end) = (i, j);
            while start < end && is_sp(&units[start]) {
                start += 1;
            }
            while end > start && is_sp(&units[end - 1]) {
                end -= 1;
            }
            if start < end {
                found.push((start, end));
            }
            i = j;
        }
        found
    };
    let find = |list: &[(usize, usize)], i: usize| {
        list.iter()
            .position(|&(s, e)| i >= s && i < e)
            .map_or(-1, |p| p as isize)
    };
    let bold = stretches(Flag::Bold, &|_| (0, 0));
    let italic = stretches(Flag::Italic, &|i| (find(&bold, i), 0));
    let underline = stretches(Flag::Underline, &|i| (find(&bold, i), find(&italic, i)));
    let mut opens = vec![String::new(); units.len() + 1];
    let mut closes = vec![String::new(); units.len() + 1];
    for &(s, e) in &bold {
        opens[s].push_str("**");
        closes[e] = format!("{}**", closes[e]);
    }
    for &(s, e) in &italic {
        opens[s].push('*');
        closes[e] = format!("*{}", closes[e]);
    }
    for &(s, e) in &underline {
        opens[s].push_str("<u>");
        closes[e] = format!("</u>{}", closes[e]);
    }
    let mut line = String::new();
    for i in 0..=units.len() {
        line.push_str(&closes[i]);
        line.push_str(&opens[i]);
        if i < units.len() {
            line.push_str(&escape(&units[i]));
        }
    }
    line
}

fn needs_writing(runs: &[Run]) -> bool {
    runs.iter()
        .any(|r| r.bold || r.italic || r.underline || r.code || r.text.contains(['*', '`', '[']))
}

fn write_unlinked(runs: &[Run], escape_brackets: bool) -> String {
    let merged = merge(runs);
    if !escape_brackets && !needs_writing(&merged) {
        return merged.iter().map(|r| r.text.as_str()).collect();
    }
    let mut units = Vec::new();
    for run in &merged {
        if run.code {
            units.push(Unit {
                raw: format_code_span(&run.text),
                is_code: true,
                bold: run.bold,
                italic: run.italic,
                underline: run.underline,
            });
        } else {
            for c in run.text.chars() {
                units.push(Unit {
                    raw: c.to_string(),
                    is_code: false,
                    bold: run.bold,
                    italic: run.italic,
                    underline: run.underline,
                });
            }
        }
    }
    let bracket_safe = |u: &Unit| {
        if escape_brackets && !u.is_code && (u.raw == "[" || u.raw == "]") {
            format!("\\{}", u.raw)
        } else {
            u.raw.clone()
        }
    };
    let wanted = reading_of(&merged);
    let reads = |s: &str| reading_of(&read_emphasis(s)) == wanted;
    let raw = emit(&units, &bracket_safe);
    if reads(&raw) {
        return raw;
    }
    let ticks = emit(&units, &|u| {
        if !u.is_code && u.raw == "`" {
            "\\`".into()
        } else {
            bracket_safe(u)
        }
    });
    if reads(&ticks) {
        return ticks;
    }
    let stars = emit(&units, &|u| {
        if !u.is_code && u.raw == "*" {
            "\\*".into()
        } else {
            bracket_safe(u)
        }
    });
    if reads(&stars) {
        return stars;
    }
    let open = emit(&units, &|u| {
        if !u.is_code && u.raw == "[" {
            "\\[".into()
        } else {
            bracket_safe(u)
        }
    });
    if reads(&open) {
        return open;
    }
    emit(&units, &|u| {
        if !u.is_code && matches!(u.raw.as_str(), "*" | "`" | "[" | "]") {
            format!("\\{}", u.raw)
        } else {
            u.raw.clone()
        }
    })
}

fn encode_link_destination(href: &str) -> String {
    let mut depth = 0i32;
    let mut balanced = true;
    for ch in href.chars() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            if depth == 0 {
                balanced = false;
                break;
            }
            depth -= 1;
        }
    }
    if balanced && depth == 0 {
        href.to_string()
    } else {
        href.replace('(', "%28").replace(')', "%29")
    }
}

/// Runs written as one line of Markdown that reads back as the same runs.
pub fn write_emphasis(runs: &[Run]) -> String {
    if !runs.iter().any(|r| r.href.is_some()) && !needs_writing(runs) {
        return runs.iter().map(|r| r.text.as_str()).collect();
    }
    let merged = merge(runs);
    if !merged.iter().any(|r| r.href.is_some()) {
        return write_unlinked(&merged, false);
    }
    let mut groups: Vec<(Option<String>, Vec<Run>)> = Vec::new();
    for run in merged {
        match groups.last_mut() {
            Some((href, list)) if *href == run.href => list.push(run),
            _ => groups.push((run.href.clone(), vec![run])),
        }
    }
    let mut out = String::new();
    for (href, list) in groups {
        match href {
            None => out.push_str(&write_unlinked(&list, false)),
            Some(href) => {
                let stripped: Vec<Run> =
                    list.into_iter().map(|r| Run { href: None, ..r }).collect();
                out.push_str(&format!(
                    "[{}]({})",
                    write_unlinked(&stripped, true),
                    encode_link_destination(&href)
                ));
            }
        }
    }
    out
}

/// The level of a `#{1,6} ` marker at the start of `text`.
pub(crate) fn heading_marker(text: &str) -> Option<u8> {
    let hashes = text.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&hashes) && text.as_bytes().get(hashes) == Some(&b' '))
        .then_some(hashes as u8)
}

pub(crate) fn digits_then(text: &str, then: &str) -> Option<usize> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0 && text[digits..].starts_with(then)).then_some(digits)
}

/// Escapes block-level Markdown prefixes on plain paragraphs so they stay plain on reopen.
pub(crate) fn escape_block_start(text: &str) -> String {
    if heading_marker(text).is_some()
        || text.starts_with("> ")
        || text == ">"
        || text.starts_with(['-', '*', '+']) && text[1..].starts_with(' ')
        || text.starts_with("```")
    {
        return format!("\\{text}");
    }
    if let Some(d) = digits_then(text, ". ") {
        return format!("{}\\{}", &text[..d], &text[d..]);
    }
    text.to_string()
}

/// Reverses block-start escapes (leaving `\*` and `` \` `` for `read_emphasis`).
pub(crate) fn unescape_block_start(line: &str) -> String {
    if let Some(rest) = line.strip_prefix('\\')
        && (heading_marker(rest).is_some()
            || rest.starts_with("> ")
            || rest == ">"
            || rest.starts_with("- ")
            || rest.starts_with("+ "))
    {
        return rest.to_string();
    }
    if let Some(d) = digits_then(line, "\\. ") {
        return format!("{}{}", &line[..d], &line[d + 1..]);
    }
    line.to_string()
}

pub(crate) fn code_fence_for(lines: &[String]) -> String {
    let mut longest = 2;
    for line in lines {
        let mut run = 0;
        for c in line.chars() {
            if c == '`' {
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
        }
    }
    "`".repeat(longest + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str, bold: bool, italic: bool) -> Run {
        Run {
            text: text.into(),
            bold,
            italic,
            ..Run::default()
        }
    }

    #[test]
    fn reads_and_writes_marks() {
        assert_eq!(
            read_emphasis("A **bold** *move*"),
            vec![
                r("A ", false, false),
                r("bold", true, false),
                r(" ", false, false),
                r("move", false, true)
            ]
        );
        assert_eq!(read_emphasis("5 * 3"), vec![Run::plain("5 * 3")]);
        assert_eq!(
            write_emphasis(&[r("A ", false, false), r("bold", true, false)]),
            "A **bold**"
        );
        assert_eq!(write_emphasis(&[Run::plain("a *b* c")]), "a \\*b\\* c");
        let code = read_emphasis("use `x*y` now");
        assert!(code[1].code && code[1].text == "x*y");
        let link = read_emphasis("see [the *site*](https://example.com) ok");
        assert_eq!(link[1].href.as_deref(), Some("https://example.com"));
        assert!(link[2].italic);
        assert_eq!(
            write_emphasis(&link),
            "see [the *site*](https://example.com) ok"
        );
        let u = read_emphasis("<u>under</u> line");
        assert!(u[0].underline);
        assert_eq!(write_emphasis(&u), "<u>under</u> line");
    }
}
