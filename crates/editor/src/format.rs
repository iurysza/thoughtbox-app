//! The document on disk (the original's `doc/format.ts`).
//!
//! A saved file is Markdown that any tool can read, followed by two HTML comments:
//!
//! ```text
//! # Heading
//!
//! One paragraph per line.
//!
//! <!-- overflow -->
//!
//! Overflow text.
//!
//! <!-- thoughtbox {"version":1,"html":"<p># …</p>","groups":{…}} -->
//! ```
//!
//! `html` is the editor's own record: one `<p>` per block, `<p><br></p>` for a blank line,
//! headings as `<p># …</p>`, inline groups as `<span data-vid="id">`, paragraph groups as
//! `<p data-vid="id">`, ghost runs as `<span data-ghost>`, bold as `<strong>`, italic as `<em>`.

#[path = "format_html.rs"]
mod format_html;
pub use format_html::runs_to_html;

use crate::blocks::clear_group;
use crate::chars::{is_letter_or_number, trim_end};
use crate::emphasis::{read_emphasis, reading_of, write_emphasis};
use crate::json::{self, Json};
use crate::links::safe_href;
use crate::model::{Block, BlockKind, Groups, Run, VariantGroup, is_id};
use crate::review::{self, ReviewItem};

const OVERFLOW_MARK: &str = "<!-- overflow -->";
const META_OPEN: &str = "<!-- thoughtbox ";
const LEGACY_META_OPEN: &str = "<!-- write_on ";
const META_CLOSE: &str = " -->";

/// A document as the file holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct DocState {
    pub blocks: Vec<Block>,
    pub groups: Groups,
    pub overflow: String,
    /// Review comments and suggestions, saved in the `thoughtbox` record.
    pub reviews: Vec<ReviewItem>,
}

impl Default for DocState {
    fn default() -> DocState {
        DocState {
            blocks: vec![Block::blank()],
            groups: Groups::default(),
            overflow: String::new(),
            reviews: Vec::new(),
        }
    }
}

// --- html <-> blocks -------------------------------------------------------------------------

pub(crate) fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let name_len = after.find(';').filter(|&semi| {
            let name = &after[..semi];
            !name.is_empty()
                && (name.bytes().all(|b| b.is_ascii_alphabetic())
                    || (name.len() > 1
                        && name.starts_with('#')
                        && name[1..].bytes().all(|b| b.is_ascii_digit()))
                    || (name.len() > 2
                        && (name.starts_with("#x") || name.starts_with("#X"))
                        && name[2..].bytes().all(|b| b.is_ascii_hexdigit())))
        });
        let Some(len) = name_len else {
            out.push('&');
            rest = after;
            continue;
        };
        let name = &after[..len];
        let decoded = if let Some(num) = name.strip_prefix('#') {
            let code = if num.starts_with(['x', 'X']) {
                u32::from_str_radix(&num[1..], 16).ok()
            } else {
                num.parse::<u32>().ok()
            };
            code.filter(|&c| c > 0 && c <= 0x10ffff)
                .and_then(char::from_u32)
                .map(String::from)
        } else {
            match name.to_ascii_lowercase().as_str() {
                "amp" => Some("&".into()),
                "lt" => Some("<".into()),
                "gt" => Some(">".into()),
                "quot" => Some("\"".into()),
                "apos" => Some("'".into()),
                "nbsp" => Some("\u{a0}".into()),
                _ => None,
            }
        };
        match decoded {
            Some(d) => out.push_str(&d),
            None => {
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
        }
        rest = &after[len + 1..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\u{a0}', "&nbsp;")
}

fn attributes(source: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = source.chars().collect();
    let mut found: Vec<(String, String)> = Vec::new();
    let name_start = |c: char| c.is_ascii_alphabetic() || c == '_' || c == ':';
    let name_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.');
    let mut i = 0;
    while i < chars.len() {
        if !name_start(chars[i]) {
            i += 1;
            continue;
        }
        let s = i;
        while i < chars.len() && name_char(chars[i]) {
            i += 1;
        }
        let name: String = chars[s..i].iter().collect::<String>().to_ascii_lowercase();
        let mut j = i;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        let mut value = String::new();
        if j < chars.len() && chars[j] == '=' {
            let mut k = j + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k < chars.len() && (chars[k] == '"' || chars[k] == '\'') {
                let q = chars[k];
                if let Some(close) = chars[k + 1..].iter().position(|c| *c == q) {
                    value = chars[k + 1..k + 1 + close].iter().collect();
                    i = k + 2 + close;
                }
            } else if k < chars.len()
                && !chars[k].is_whitespace()
                && !matches!(chars[k], '"' | '\'' | '>')
            {
                let vs = k;
                while k < chars.len()
                    && !chars[k].is_whitespace()
                    && !matches!(chars[k], '"' | '\'' | '>')
                {
                    k += 1;
                }
                value = chars[vs..k].iter().collect();
                i = k;
            }
        }
        let value = decode_entities(&value);
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => found.push((name, value)),
        }
    }
    found
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

#[derive(Clone, Copy, PartialEq)]
enum Parsed {
    Auto,
    Plain,
    Kind(BlockKind),
}

fn finish_block(
    kind: Parsed,
    vid: Option<String>,
    runs: Vec<Run>,
    table_aligns: Vec<crate::model::TableAlign>,
) -> Block {
    let mut merged: Vec<Run> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        match merged.last_mut() {
            Some(last) if last.same_marks(&run) => last.text.push_str(&run.text),
            _ => merged.push(run),
        }
    }
    let mut block = match kind {
        Parsed::Kind(
            k @ (BlockKind::Code
            | BlockKind::Quote
            | BlockKind::Ul
            | BlockKind::Ol
            | BlockKind::H(_)
            | BlockKind::TableHeader
            | BlockKind::TableRow),
        ) => Block {
            kind: k,
            vid: None,
            runs: merged,
            table_aligns: if k == BlockKind::TableHeader {
                table_aligns
            } else {
                Vec::new()
            },
        },
        _ if merged.is_empty() => return Block::blank(),
        Parsed::Plain => Block::new(BlockKind::P, merged),
        _ => {
            let text: String = merged.iter().map(|r| r.text.as_str()).collect();
            match heading_marker(&text) {
                Some(level) if merged[0].text.len() > level as usize => {
                    merged[0].text.drain(..level as usize + 1);
                    if merged[0].text.is_empty() {
                        merged.remove(0);
                    }
                    Block::new(BlockKind::H(level), merged)
                }
                _ => Block::new(BlockKind::P, merged),
            }
        }
    };
    if vid.is_some() && !block.runs.is_empty() {
        block.vid = vid;
    }
    block
}

/// The level of a `#{1,6} ` marker at the start of `text`.
fn heading_marker(text: &str) -> Option<u8> {
    let hashes = text.bytes().take_while(|b| *b == b'#').count();
    ((1..=6).contains(&hashes) && text.as_bytes().get(hashes) == Some(&b' '))
        .then_some(hashes as u8)
}

struct OpenSpan {
    vid: Option<String>,
    ghost: bool,
}

/// Reads the editor's html record into blocks. Ids that are not valid go into `unread`.
#[allow(unused_assignments)]
pub fn html_to_blocks(html: &str, mut unread: Option<&mut Vec<String>>) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut open = false;
    let mut kind = Parsed::Auto;
    let mut block_vid: Option<String> = None;
    let mut table_aligns: Vec<crate::model::TableAlign> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut spans: Vec<OpenSpan> = Vec::new();
    let mut links: Vec<Option<String>> = Vec::new();
    let (mut bold, mut italic, mut underline, mut code) = (0usize, 0usize, 0usize, 0usize);
    let id_of =
        |attrs: &[(String, String)], unread: &mut Option<&mut Vec<String>>| -> Option<String> {
            let value = attr(attrs, "data-vid").filter(|v| !v.is_empty())?;
            if is_id(value) {
                return Some(value.to_string());
            }
            if let Some(list) = unread.as_mut()
                && !list.iter().any(|v| v == value)
            {
                list.push(value.to_string());
            }
            None
        };
    macro_rules! close {
        () => {{
            blocks.push(finish_block(
                kind,
                block_vid.take(),
                std::mem::take(&mut runs),
                std::mem::take(&mut table_aligns),
            ));
            open = false;
            kind = Parsed::Auto;
            spans.clear();
            links.clear();
            bold = 0;
            italic = 0;
            underline = 0;
            code = 0;
        }};
    }
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // A tag: `<` `/`? letter alnum* [^>]* `>`.
        if bytes[i] == b'<' {
            let mut j = i + 1;
            let closing = bytes.get(j) == Some(&b'/');
            if closing {
                j += 1;
            }
            if bytes.get(j).is_some_and(u8::is_ascii_alphabetic) {
                let name_start = j;
                while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                    j += 1;
                }
                if let Some(gt) = html[j..].find('>') {
                    let tag = html[name_start..j].to_ascii_lowercase();
                    let raw_attrs = &html[j..j + gt];
                    i = j + gt + 1;
                    let heading_tag = tag.len() == 2
                        && tag.starts_with('h')
                        && matches!(tag.as_bytes()[1], b'1'..=b'6');
                    if tag == "p" || tag == "div" || heading_tag {
                        if open {
                            close!();
                        }
                        if !closing {
                            open = true;
                            let attrs = attributes(raw_attrs);
                            block_vid = id_of(&attrs, &mut unread);
                            let list = attr(&attrs, "data-list");
                            let h_attr = attr(&attrs, "data-h")
                                .and_then(|v| crate::chars::trim(v).parse::<f64>().ok())
                                .unwrap_or(0.0);
                            let table = attr(&attrs, "data-table");
                            table_aligns = attr(&attrs, "data-align")
                                .map(crate::table::decode_aligns)
                                .unwrap_or_default();
                            kind = if table == Some("header") {
                                Parsed::Kind(BlockKind::TableHeader)
                            } else if table == Some("row") {
                                Parsed::Kind(BlockKind::TableRow)
                            } else if attr(&attrs, "data-code").is_some() {
                                Parsed::Kind(BlockKind::Code)
                            } else if attr(&attrs, "data-quote").is_some() {
                                Parsed::Kind(BlockKind::Quote)
                            } else if list == Some("ul") {
                                Parsed::Kind(BlockKind::Ul)
                            } else if list == Some("ol") {
                                Parsed::Kind(BlockKind::Ol)
                            } else if (1.0..=6.0).contains(&h_attr) && h_attr.fract() == 0.0 {
                                Parsed::Kind(BlockKind::H(h_attr as u8))
                            } else if heading_tag {
                                Parsed::Kind(BlockKind::H(tag.as_bytes()[1] - b'0'))
                            } else if attr(&attrs, "data-plain").is_some() {
                                Parsed::Plain
                            } else {
                                Parsed::Auto
                            };
                        }
                    } else if tag == "span" {
                        if closing {
                            spans.pop();
                        } else {
                            let attrs = attributes(raw_attrs);
                            spans.push(OpenSpan {
                                vid: id_of(&attrs, &mut unread),
                                ghost: attr(&attrs, "data-ghost").is_some(),
                            });
                            open = true;
                        }
                    } else if tag == "a" {
                        if closing {
                            links.pop();
                        } else {
                            let attrs = attributes(raw_attrs);
                            links.push(safe_href(attr(&attrs, "href").unwrap_or("")));
                            open = true;
                        }
                    } else {
                        let counter = match tag.as_str() {
                            "strong" | "b" => Some(&mut bold),
                            "em" | "i" => Some(&mut italic),
                            "u" => Some(&mut underline),
                            "code" => Some(&mut code),
                            _ => None,
                        };
                        if let Some(c) = counter {
                            *c = if closing { c.saturating_sub(1) } else { *c + 1 };
                        }
                    }
                    continue;
                }
            }
        }
        // Text up to the next `<`, or a stray `<`.
        let (raw, next) = if bytes[i] == b'<' {
            ("<", i + 1)
        } else {
            let end = html[i..].find('<').map_or(html.len(), |k| i + k);
            (&html[i..end], end)
        };
        i = next;
        let value = decode_entities(raw);
        if !open {
            if !crate::chars::has_non_space(&value) {
                continue;
            }
            open = true;
        }
        let mut vids: Vec<String> = Vec::new();
        for s in &spans {
            if let Some(v) = &s.vid
                && !vids.contains(v)
            {
                vids.push(v.clone());
            }
        }
        let (vid, sentence_vid) = match vids.len() {
            0 => (None, None),
            1 => (Some(vids.remove(0)), None),
            _ => {
                let inner = vids.pop();
                let outer = vids.pop();
                (inner, outer)
            }
        };
        let ghost = spans.iter().any(|s| s.ghost);
        let href = links.iter().rev().find_map(|h| h.clone());
        let mut text = String::with_capacity(value.len());
        let mut in_break = false;
        for c in value.chars() {
            if c == '\r' || c == '\n' {
                if !in_break {
                    text.push(' ');
                }
                in_break = true;
            } else {
                text.push(c);
                in_break = false;
            }
        }
        runs.push(Run {
            text,
            vid,
            sentence_vid,
            ghost,
            bold: bold > 0,
            italic: italic > 0,
            underline: underline > 0,
            code: code > 0,
            href,
        });
    }
    if open {
        close!();
    }
    blocks
}

fn block_to_html(block: &Block) -> String {
    let attr = block
        .vid
        .as_ref()
        .map(|v| format!(" data-vid=\"{}\"", escape_attribute(v)))
        .unwrap_or_default();
    let inner = || {
        if block.runs.is_empty() {
            "<br>".to_string()
        } else {
            runs_to_html(&block.runs)
        }
    };
    match block.kind {
        BlockKind::Blank => format!("<p{attr}><br></p>"),
        BlockKind::H(level) => format!(
            "<p{attr}>{} {}</p>",
            "#".repeat(level as usize),
            runs_to_html(&block.runs)
        ),
        BlockKind::Code => format!("<p data-code{attr}>{}</p>", inner()),
        BlockKind::Quote => format!("<p data-quote{attr}>{}</p>", inner()),
        BlockKind::Ul => format!("<p data-list=\"ul\"{attr}>{}</p>", inner()),
        BlockKind::Ol => format!("<p data-list=\"ol\"{attr}>{}</p>", inner()),
        BlockKind::TableHeader => {
            let align = crate::table::encode_aligns(&block.table_aligns);
            format!(
                "<p data-table=\"header\" data-align=\"{align}\"{attr}>{}</p>",
                inner()
            )
        }
        BlockKind::TableRow => format!("<p data-table=\"row\"{attr}>{}</p>", inner()),
        BlockKind::P => {
            let plain = if heading_marker(&block.text()).is_some() {
                " data-plain"
            } else {
                ""
            };
            format!("<p{plain}{attr}>{}</p>", runs_to_html(&block.runs))
        }
    }
}

pub fn blocks_to_html(blocks: &[Block]) -> String {
    blocks.iter().map(block_to_html).collect()
}

// --- blocks <-> markdown ---------------------------------------------------------------------

fn opens_after(text: &str) -> bool {
    // `(^|[.!?…]["'”’)\]]*)$`
    let t = text.trim_end_matches(['"', '\'', '”', '’', ')', ']']);
    text.is_empty() || t.ends_with(['.', '!', '?', '…'])
}

fn capitalized(text: &str) -> String {
    // `^(\s*["'“‘([]*)(\p{Ll})(\p{L}*)`: capitalize the first letter unless the word has capitals.
    let spaces = text.len() - text.trim_start_matches(crate::chars::is_space).len();
    let after = &text[spaces..];
    let lead_len = spaces
        + (after.len()
            - after
                .trim_start_matches(['"', '\'', '“', '‘', '(', '['])
                .len());
    let rest = &text[lead_len..];
    let mut chars = rest.chars();
    let Some(first) = chars.next() else {
        return text.to_string();
    };
    if !first.is_lowercase() {
        return text.to_string();
    }
    let word_end = rest[first.len_utf8()..]
        .char_indices()
        .find(|(_, c)| !crate::chars::is_letter(*c))
        .map_or(rest.len(), |(i, _)| i + first.len_utf8());
    if rest[first.len_utf8()..word_end]
        .chars()
        .any(char::is_uppercase)
    {
        return text.to_string();
    }
    format!(
        "{}{}{}",
        &text[..lead_len],
        first.to_uppercase(),
        &rest[first.len_utf8()..]
    )
}

/// A block's runs, with ghost text taken out and the seams tidied when `without_ghost`.
pub fn block_pieces(block: &Block, without_ghost: bool) -> Vec<Run> {
    if !without_ghost {
        return block.runs.clone();
    }
    let mut pieces: Vec<Run> = Vec::new();
    let trim_pieces_end = |pieces: &mut Vec<Run>| {
        while let Some(last) = pieces.last_mut() {
            let kept = trim_end(&last.text).to_string();
            if !kept.is_empty() {
                last.text = kept;
                return;
            }
            pieces.pop();
        }
    };
    let space = crate::chars::is_space;
    let mut text = String::new();
    let (mut dropped, mut spaced, mut opened) = (false, false, false);
    for run in &block.runs {
        if run.ghost {
            if text.is_empty() {
                opened = true;
            }
            dropped = true;
            spaced = spaced || run.text.starts_with(space) || run.text.ends_with(space);
            continue;
        }
        let mut next = run.text.clone();
        if dropped {
            if opens_after(trim_end(&text)) {
                next = capitalized(&next);
            }
            if text.ends_with(space) && next.starts_with(space) {
                next = crate::chars::trim_start(&next).to_string();
            }
            if next.starts_with([',', '.', ';', ':', '!', '?']) {
                text = trim_end(&text).to_string();
                trim_pieces_end(&mut pieces);
            } else if spaced
                && !text.is_empty()
                && !text.ends_with(space)
                && !next.starts_with(space)
            {
                text.push(' ');
                pieces.push(Run::plain(" "));
            }
            dropped = false;
            spaced = false;
        }
        text.push_str(&next);
        pieces.push(run.with_text(next));
    }
    trim_pieces_end(&mut pieces);
    if !opened {
        return pieces;
    }
    while pieces
        .first()
        .is_some_and(|p| crate::chars::trim_start(&p.text).is_empty())
    {
        pieces.remove(0);
    }
    if let Some(first) = pieces.first_mut() {
        first.text = crate::chars::trim_start(&first.text).to_string();
    }
    pieces
}

fn block_text(block: &Block, without_ghost: bool) -> String {
    block_pieces(block, without_ghost)
        .iter()
        .map(|p| p.text.as_str())
        .collect()
}

fn digits_then(text: &str, then: &str) -> Option<usize> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0 && text[digits..].starts_with(then)).then_some(digits)
}

/// Escapes block-level Markdown prefixes on plain paragraphs so they stay plain on reopen.
fn escape_block_start(text: &str) -> String {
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
fn unescape_block_start(line: &str) -> String {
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

fn code_fence_for(lines: &[String]) -> String {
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

#[derive(Clone, Copy, Default)]
struct LineOptions {
    without_ghost: bool,
    no_heading_marker: bool,
    markdown: bool,
    drop_empty: bool,
}

fn serialize_blocks(blocks: &[Block], o: LineOptions) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut ol = 0;
    let mut code_run: Vec<String> = Vec::new();
    let mut table_run: Vec<&Block> = Vec::new();
    let flush = |lines: &mut Vec<String>, code_run: &mut Vec<String>| {
        if code_run.is_empty() {
            return;
        }
        if o.drop_empty && code_run.iter().all(String::is_empty) {
            code_run.clear();
            return;
        }
        if o.markdown {
            let fence = code_fence_for(code_run);
            lines.push(fence.clone());
            lines.append(code_run);
            lines.push(fence);
        } else {
            lines.append(code_run);
        }
    };
    let flush_table = |lines: &mut Vec<String>, table_run: &mut Vec<&Block>| {
        if table_run.is_empty() {
            return;
        }
        lines.extend(crate::table::serialize_table_markdown(
            table_run,
            |b| block_pieces(b, o.without_ghost),
            o.markdown,
        ));
        table_run.clear();
    };
    for block in blocks {
        if block.kind.is_table() {
            flush(&mut lines, &mut code_run);
            ol = 0;
            table_run.push(block);
            continue;
        }
        flush_table(&mut lines, &mut table_run);
        if block.kind == BlockKind::Code {
            ol = 0;
            let raw = block_text(block, o.without_ghost);
            if o.drop_empty && !block.runs.is_empty() && raw.is_empty() {
                continue;
            }
            code_run.push(raw);
            continue;
        }
        flush(&mut lines, &mut code_run);
        if block.kind != BlockKind::Ol {
            ol = 0;
        }
        if block.kind == BlockKind::Blank {
            if o.drop_empty && lines.last().is_some_and(String::is_empty) {
                continue;
            }
            lines.push(String::new());
            continue;
        }
        let pieces = block_pieces(block, o.without_ghost);
        let raw: String = pieces.iter().map(|p| p.text.as_str()).collect();
        if o.drop_empty && raw.is_empty() {
            continue;
        }
        let text = if o.markdown {
            write_emphasis(&pieces)
        } else {
            raw
        };
        let md = |prefix: &str| {
            if o.markdown {
                prefix.to_string()
            } else {
                String::new()
            }
        };
        match block.kind {
            BlockKind::H(level) => lines.push(if o.no_heading_marker {
                text
            } else {
                format!("{} {text}", "#".repeat(level as usize))
            }),
            BlockKind::Quote => lines.push(md("> ") + &text),
            BlockKind::Ul => lines.push(md("- ") + &text),
            BlockKind::Ol => {
                ol += 1;
                lines.push(md(&format!("{ol}. ")) + &text);
            }
            _ => lines.push(if o.markdown {
                escape_block_start(&text)
            } else {
                text
            }),
        }
    }
    flush(&mut lines, &mut code_run);
    flush_table(&mut lines, &mut table_run);
    lines
}

/// Blocks as Markdown, nothing trimmed. `marks: false` writes no inline markers or escapes.
pub fn blocks_to_markdown(blocks: &[Block], marks: bool) -> String {
    serialize_blocks(
        blocks,
        LineOptions {
            markdown: marks,
            ..LineOptions::default()
        },
    )
    .join("\n")
}

/// `(.*)$` in JavaScript: the rest of the line holds no line terminators.
fn single_line(s: &str) -> bool {
    !s.contains(['\r', '\n', '\u{2028}', '\u{2029}'])
}

fn to_runs(text: &str) -> Vec<Run> {
    read_emphasis(text)
}

pub fn markdown_to_blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut fence_len = 0;
    let mut fence_lines = 0;
    let ticks = |line: &str| line.bytes().take_while(|b| *b == b'`').count();
    let lines: Vec<&str> = markdown.split('\n').collect();
    let mut idx = 0;
    while idx < lines.len() {
        let line = lines[idx];
        idx += 1;
        if fence_len > 0 {
            let t = ticks(line);
            if t >= 3 && line[t..].chars().all(crate::chars::is_space) && t >= fence_len {
                if fence_lines == 0 {
                    blocks.push(Block::new(BlockKind::Code, Vec::new()));
                }
                fence_len = 0;
                fence_lines = 0;
                continue;
            }
            let runs = if line.is_empty() {
                Vec::new()
            } else {
                vec![Run::plain(line)]
            };
            blocks.push(Block::new(BlockKind::Code, runs));
            fence_lines += 1;
            continue;
        }
        let t = ticks(line);
        if t >= 3 && !line[t..].contains('`') {
            fence_len = t;
            fence_lines = 0;
            continue;
        }
        if line.is_empty() {
            blocks.push(Block::blank());
            continue;
        }
        if let Some((table_blocks, consumed)) =
            crate::table::parse_gfm_table(&lines[idx - 1..], to_runs)
        {
            blocks.extend(table_blocks);
            idx += consumed - 1;
            continue;
        }
        if let Some(level) = heading_marker(line) {
            let rest = &line[level as usize + 1..];
            if single_line(rest) {
                blocks.push(Block::new(BlockKind::H(level), to_runs(rest)));
                continue;
            }
        }
        if let Some(rest) = line.strip_prefix('>') {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            if single_line(rest) {
                blocks.push(Block::new(BlockKind::Quote, to_runs(rest)));
                continue;
            }
        }
        if line.starts_with(['-', '*', '+'])
            && line[1..].starts_with(' ')
            && single_line(&line[2..])
        {
            blocks.push(Block::new(BlockKind::Ul, to_runs(&line[2..])));
            continue;
        }
        if let Some(d) = digits_then(line, ". ")
            && single_line(&line[d + 2..])
        {
            blocks.push(Block::new(BlockKind::Ol, to_runs(&line[d + 2..])));
            continue;
        }
        blocks.push(Block::new(
            BlockKind::P,
            to_runs(&unescape_block_start(line)),
        ));
    }
    if fence_len > 0 && fence_lines == 0 {
        blocks.push(Block::new(BlockKind::Code, Vec::new()));
    }
    blocks
}

fn kind_tag(block: &Block) -> String {
    match block.kind {
        BlockKind::P => "p".into(),
        BlockKind::H(l) => format!("h{l}"),
        BlockKind::Code => "code".into(),
        BlockKind::Quote => "quote".into(),
        BlockKind::Ul => "ul".into(),
        BlockKind::Ol => "ol".into(),
        BlockKind::TableHeader => {
            format!("th:{}", crate::table::encode_aligns(&block.table_aligns))
        }
        BlockKind::TableRow => "tr".into(),
        BlockKind::Blank => "blank".into(),
    }
}

fn same_reading(a: &[Block], b: &[Block]) -> bool {
    let reading = |blocks: &[Block]| {
        blocks
            .iter()
            .map(|bl| format!("{}|{}", kind_tag(bl), reading_of(&bl.runs)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    reading(a) == reading(b)
}

fn trim_blank_end(text: &str) -> &str {
    // `(?:\n[ \t]*)+$`
    let mut end = text.len();
    loop {
        let body = text[..end].trim_end_matches([' ', '\t']);
        match body.strip_suffix('\n') {
            Some(rest) => end = rest.len(),
            None => return &text[..end],
        }
    }
}

fn trim_blank_lines(text: &str) -> &str {
    // `^(?:[ \t]*\n)+`
    let mut start = 0;
    loop {
        let rest = text[start..].trim_start_matches([' ', '\t']);
        match rest.strip_prefix('\n') {
            Some(after) => start = text.len() - after.len(),
            None => break,
        }
    }
    trim_blank_end(&text[start..])
}

fn trim_blank_blocks(blocks: &[Block]) -> &[Block] {
    let start = blocks
        .iter()
        .position(|b| b.kind != BlockKind::Blank)
        .unwrap_or(blocks.len());
    let end = blocks
        .iter()
        .rposition(|b| b.kind != BlockKind::Blank)
        .map_or(start, |i| i + 1);
    &blocks[start..end.max(start)]
}

fn groups_in_document_order(blocks: &[Block], groups: &Groups) -> Groups {
    let mut ordered = Groups::default();
    let mut take = |vid: Option<&String>| {
        if let Some(v) = vid
            && let Some(g) = groups.get(v)
            && !ordered.contains(v)
        {
            ordered.insert(v.clone(), g.tidy());
        }
    };
    for block in blocks {
        take(block.vid.as_ref());
        for run in &block.runs {
            take(run.sentence_vid.as_ref());
            take(run.vid.as_ref());
        }
    }
    Groups(json::js_key_order(ordered.0))
}

struct Layout {
    blocks: Vec<Block>,
    groups: Groups,
    reviews: Vec<ReviewItem>,
    body: String,
    overflow: String,
    plain: bool,
}

fn layout(state: &DocState, include_reviews: bool) -> Layout {
    let mut blocks = html_to_blocks(&blocks_to_html(&state.blocks), None);
    // A group of one is the panel looking at a word, not something to keep.
    for (vid, group) in state.groups.iter() {
        if group.variants.len() == 1 {
            blocks = clear_group(&blocks, vid);
        }
    }
    let groups = groups_in_document_order(&blocks, &state.groups);
    let reviews = if include_reviews {
        review::dedupe(state.reviews.clone())
    } else {
        Vec::new()
    };
    let raw_overflow = state.overflow.replace("\r\n", "\n").replace('\r', "\n");
    let overflow = if crate::chars::has_non_space(&raw_overflow) {
        trim_blank_lines(&raw_overflow).to_string()
    } else {
        String::new()
    };
    let has_marks = !groups.is_empty()
        || !reviews.is_empty()
        || blocks
            .iter()
            .any(|b| b.vid.is_some() || b.runs.iter().any(|r| r.ghost || r.any_vid()));
    let exact = blocks_to_markdown(&blocks, true);
    let framed = trim_blank_end(&exact).to_string();
    let syntax_start = |t: &str| {
        heading_marker(t).is_some()
            || t.starts_with('>')
            || (t.starts_with(['-', '*', '+']) && t[1..].starts_with(' '))
            || digits_then(t, ". ").is_some()
            || t.starts_with("```")
    };
    let styled = blocks.iter().any(|b| {
        !matches!(b.kind, BlockKind::P | BlockKind::Blank)
            || b.runs.iter().any(|r| {
                r.bold
                    || r.italic
                    || r.underline
                    || r.code
                    || r.href.is_some()
                    || r.text.contains(['*', '`', '\\', '[', ']'])
                    || {
                        let lower = r.text.to_ascii_lowercase();
                        lower.contains("<u>") || lower.contains("</u>")
                    }
            })
            || syntax_start(&block_text(b, false))
    });
    let plain = !has_marks
        && (if !overflow.is_empty() || styled {
            same_reading(
                &markdown_to_blocks(if overflow.is_empty() { &exact } else { &framed }),
                &blocks,
            )
        } else {
            true
        });
    let body = if plain && overflow.is_empty() {
        exact
    } else {
        framed
    };
    Layout {
        blocks,
        groups,
        reviews,
        body,
        overflow,
        plain,
    }
}

fn guard_comment(json: &str) -> String {
    json.replace("--!>", "--!\\u003e")
        .replace("-->", "--\\u003e")
}

fn groups_json(groups: &Groups) -> Json {
    Json::Object(
        groups
            .iter()
            .map(|(k, g)| (k.to_string(), g.to_json()))
            .collect(),
    )
}

fn parts(state: &DocState, pretty: bool) -> Vec<String> {
    let Layout {
        blocks,
        groups,
        reviews,
        body,
        overflow,
        plain,
    } = layout(state, !pretty);
    let mut list = vec![body];
    if !overflow.is_empty() {
        list.push(OVERFLOW_MARK.to_string());
        list.push(overflow);
    }
    if plain {
        return list;
    }
    if !pretty {
        let mut record = vec![
            ("version".to_string(), Json::Number(1.0)),
            ("html".to_string(), Json::String(blocks_to_html(&blocks))),
            ("groups".to_string(), groups_json(&groups)),
        ];
        if !reviews.is_empty() {
            record.push(("reviews".to_string(), review::reviews_to_json(&reviews)));
        }
        list.push(format!(
            "{META_OPEN}{}{META_CLOSE}",
            guard_comment(&json::stringify(&Json::Object(record)))
        ));
        return list;
    }
    let html = blocks
        .iter()
        .map(|b| format!("    {}", block_to_html(b)))
        .collect::<Vec<_>>()
        .join("\n");
    let group_lines = json::stringify_pretty(&groups_json(&groups), 2)
        .split('\n')
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                l.to_string()
            } else {
                format!("  {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    list.push(format!("{META_OPEN}{{\n  \"version\": 1,\n  \"html\": \"\n{html}\n  \",\n  \"groups\": {group_lines}\n}}{META_CLOSE}"));
    list
}

/// The file text for a document.
pub fn serialize(state: &DocState) -> String {
    format!("{}\n", parts(state, false).join("\n\n"))
}

/// The file laid out for reading (Source view's Readable tab).
pub fn readable(state: &DocState) -> String {
    format!("{}\n", parts(state, true).join("\n\n"))
}

struct FileMeta {
    html: String,
    groups: Option<Json>,
    reviews: Option<Json>,
}

enum Meta {
    None,
    Damaged,
    Read(FileMeta),
}

fn find_meta_open(text: &str) -> Option<(usize, &'static str)> {
    [META_OPEN, LEGACY_META_OPEN]
        .into_iter()
        .filter_map(|tag| {
            text.rfind(&format!("\n{tag}"))
                .map(|at| (at + 1, tag))
                .or_else(|| text.starts_with(tag).then_some((0, tag)))
        })
        .max_by_key(|(start, _)| *start)
}

fn split_meta(text: &str) -> (String, Meta) {
    let Some((start, open)) = find_meta_open(text) else {
        return (text.to_string(), Meta::None);
    };
    let rest = text[..start].to_string();
    let body_start = start + open.len();
    let end = text[body_start..].find("-->").map(|e| e + body_start);
    let tail_ok = end.is_some_and(|e| crate::chars::trim(&text[e + 3..]).is_empty());
    if !tail_ok {
        let after = &text[body_start..];
        let looks_ours = after
            .strip_prefix('{')
            .is_some_and(|a| crate::chars::trim_start(a).starts_with("\"version\""));
        return if looks_ours {
            (rest, Meta::Damaged)
        } else {
            (text.to_string(), Meta::None)
        };
    }
    let Some(end) = end else {
        return (text.to_string(), Meta::None);
    };
    match json::parse(&text[body_start..end]) {
        Some(value) => match value.get("html").and_then(Json::as_str) {
            Some(html) if value.is_object() => (
                rest,
                Meta::Read(FileMeta {
                    html: html.to_string(),
                    groups: value.get("groups").cloned(),
                    reviews: value.get("reviews").cloned(),
                }),
            ),
            _ => (rest, Meta::Damaged),
        },
        None => (rest, Meta::Damaged),
    }
}

fn split_overflow(text: &str) -> (String, Option<String>) {
    let lines: Vec<&str> = text.split('\n').collect();
    match lines.iter().rposition(|l| *l == OVERFLOW_MARK) {
        None => (text.to_string(), None),
        Some(at) => (
            lines[..at].join("\n"),
            Some(trim_blank_lines(&lines[at + 1..].join("\n")).to_string()),
        ),
    }
}

fn recorded_group(groups: &Option<Json>, vid: &str) -> Option<VariantGroup> {
    match groups.as_ref()? {
        Json::Object(_) => VariantGroup::from_json(groups.as_ref()?.get(vid)?),
        Json::Array(items) => VariantGroup::from_json(items.get(vid.parse::<usize>().ok()?)?),
        _ => None,
    }
}

fn keep_valid_groups(blocks: &mut [Block], groups: &Option<Json>) -> (Groups, usize) {
    let mut kept = Groups::default();
    let mut bad: Vec<String> = Vec::new();
    let mut dropped = 0;
    let mut check = |vid: &str, kept: &mut Groups| -> bool {
        if kept.contains(vid) {
            return true;
        }
        match recorded_group(groups, vid) {
            Some(g) => {
                kept.insert(vid.to_string(), g.tidy());
                true
            }
            None => {
                dropped += 1;
                bad.push(vid.to_string());
                false
            }
        }
    };
    for block in blocks.iter_mut() {
        if let Some(v) = block.vid.clone()
            && !check(&v, &mut kept)
        {
            block.vid = None;
        }
        for run in block.runs.iter_mut() {
            if let Some(v) = run.sentence_vid.clone()
                && !check(&v, &mut kept)
            {
                run.sentence_vid = None;
            }
            if let Some(v) = run.vid.clone()
                && !check(&v, &mut kept)
            {
                run.vid = None;
            }
        }
    }
    (kept, dropped)
}

fn find_whole(text: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let edge = |c: Option<char>| c.is_none_or(|c| !is_letter_or_number(c));
    let mut from = 0;
    while let Some(i) = text[from..].find(needle) {
        let at = from + i;
        if edge(text[..at].chars().next_back()) && edge(text[at + needle.len()..].chars().next()) {
            return Some(at);
        }
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

fn reattach(blocks: &mut [Block], vid: &str, group: &VariantGroup, preferred: isize) -> bool {
    let active = group.shown().to_string();
    let mut order: Vec<usize> = Vec::new();
    if preferred >= 0 && (preferred as usize) < blocks.len() {
        order.push(preferred as usize);
    }
    let first = order.first().copied();
    order.extend((0..blocks.len()).filter(|i| first != Some(*i)));
    for index in order {
        let block = &mut blocks[index];
        if block.kind == BlockKind::Blank {
            continue;
        }
        if group.scope == crate::model::Scope::Paragraph {
            if block.vid.is_none()
                && block.runs.len() == 1
                && block.runs[0].vid.is_none()
                && block.runs[0].text == active
            {
                block.vid = Some(vid.to_string());
                return true;
            }
            continue;
        }
        if block.vid.is_some() {
            continue;
        }
        for r in 0..block.runs.len() {
            let run = block.runs[r].clone();
            if run.vid.is_some() {
                continue;
            }
            let Some(at) = find_whole(&run.text, &active) else {
                continue;
            };
            let styled = |text: &str, vid: Option<String>| Run {
                vid,
                ghost: false,
                ..run.with_text(text)
            };
            let pieces: Vec<Run> = [
                styled(&run.text[..at], None),
                styled(&active, Some(vid.to_string())),
                styled(&run.text[at + active.len()..], None),
            ]
            .into_iter()
            .filter(|p| !p.text.is_empty())
            .collect();
            block.runs.splice(r..=r, pieces);
            return true;
        }
    }
    false
}

/// What reading a file found.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedFile {
    pub state: DocState,
    /// What could not be read, or None when the file was read whole.
    pub note: Option<String>,
}

/// Reads a file. Never fails: anything that cannot be understood is left out and described
/// in `note`.
pub fn parse(file_text: &str) -> ParsedFile {
    let text = file_text
        .strip_prefix('\u{feff}')
        .unwrap_or(file_text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let (rest, meta) = split_meta(&text);
    let (body, overflow) = split_overflow(&rest);
    let damaged = matches!(meta, Meta::Damaged);
    let framed = matches!(meta, Meta::Read(_)) || damaged || overflow.is_some();
    let text = if framed {
        trim_blank_end(&body).to_string()
    } else {
        body.strip_suffix('\n').unwrap_or(&body).to_string()
    };
    let mut blocks = markdown_to_blocks(&text);
    let mut groups = Groups::default();
    let mut reviews = Vec::new();
    let mut note = damaged.then(|| {
        "The alternatives saved in this file could not be read. The text is intact.".to_string()
    });
    if let Meta::Read(meta) = meta {
        let mut unread = Vec::new();
        let mut recorded = html_to_blocks(&meta.html, Some(&mut unread));
        let loaded_reviews = review::tidy_reviews(meta.reviews.as_ref());
        let mut ids: Vec<&String> = Vec::new();
        for b in &recorded {
            for v in std::iter::once(&b.vid)
                .chain(b.runs.iter().flat_map(|r| [&r.sentence_vid, &r.vid]))
                .flatten()
            {
                if !ids.contains(&v) {
                    ids.push(v);
                }
            }
        }
        let total = ids.len() + unread.len();
        let matches = |marks: bool| {
            trim_blank_lines(&blocks_to_markdown(&recorded, marks)) == trim_blank_lines(&text)
        };
        if matches(true) || matches(false) {
            let (kept, dropped) = keep_valid_groups(&mut recorded, &meta.groups);
            blocks = recorded;
            groups = kept;
            reviews = loaded_reviews;
            let lost = dropped + unread.len();
            if lost > 0 {
                note = Some(format!(
                    "{lost} of {total} alternatives in this file could not be read."
                ));
            }
        } else {
            // The Markdown was edited in another tool: it wins. Groups are kept where their
            // showing text can still be found, looking first in the paragraph they were in.
            let first_text = |list: &[Block]| {
                list.iter()
                    .position(|b| b.kind != BlockKind::Blank)
                    .unwrap_or(0) as isize
            };
            let shift = first_text(&blocks) - first_text(&recorded);
            let mut position: Vec<(String, isize)> = Vec::new();
            for (index, block) in recorded.iter().enumerate() {
                for v in std::iter::once(&block.vid)
                    .chain(block.runs.iter().flat_map(|r| [&r.sentence_vid, &r.vid]))
                    .flatten()
                {
                    if !position.iter().any(|(p, _)| p == v) {
                        position.push((v.clone(), index as isize + shift));
                    }
                }
            }
            let mut kept_count = 0;
            for (vid, index) in position {
                let Some(group) = recorded_group(&meta.groups, &vid) else {
                    continue;
                };
                if reattach(&mut blocks, &vid, &group.tidy(), index) {
                    groups.insert(vid, group.tidy());
                    kept_count += 1;
                }
            }
            reviews = review::remap_reviews_blocks(&loaded_reviews, &recorded, &blocks);
            note = Some(format!(
                "The text was changed outside Thoughtbox, so it was read as it is now. {kept_count} of {total} alternatives were kept."
            ));
        }
    }
    if blocks.is_empty() {
        blocks = vec![Block::blank()];
    }
    let blocks = html_to_blocks(&blocks_to_html(&blocks), None);
    let blocks = if blocks.is_empty() {
        vec![Block::blank()]
    } else {
        blocks
    };
    ParsedFile {
        state: DocState {
            blocks,
            groups,
            overflow: overflow.unwrap_or_default(),
            reviews,
        },
        note,
    }
}

/// The piece as text: headings with their marker unless `heading_marker` is false, ghost text
/// out when `without_ghost`, Markdown marks when `markdown`.
pub fn plain_text(
    blocks: &[Block],
    without_ghost: bool,
    heading_marker: bool,
    markdown: bool,
) -> String {
    let lines = serialize_blocks(
        trim_blank_blocks(blocks),
        LineOptions {
            without_ghost,
            no_heading_marker: !heading_marker,
            markdown,
            drop_empty: true,
        },
    );
    trim_blank_lines(&lines.join("\n")).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_entities_and_stray_brackets() {
        assert_eq!(
            decode_entities("a &amp; b &lt; &#x1F44D; &bogus; &"),
            "a & b < 👍 &bogus; &"
        );
        let blocks = html_to_blocks("<p>a < b</p>", None);
        assert_eq!(blocks[0].text(), "a < b");
    }
}
