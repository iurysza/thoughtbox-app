//! Read-only view of a Markdown document as the original app's indexed blocks.
//!
//! The original page keeps one block per line (`p`, `h`, `quote`, `ul`, `ol`, `code`,
//! `blank`) and reports offsets and lengths in UTF-16 code units, because that is what a
//! JavaScript string counts. Here text stays UTF-8 and offsets convert at the JSON edge.

use serde_json::{Map, Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    Quote,
    Bullet,
    Numbered,
    Code,
    Blank,
}

impl BlockKind {
    pub fn tag(self) -> &'static str {
        match self {
            BlockKind::Paragraph => "p",
            BlockKind::Heading(_) => "h",
            BlockKind::Quote => "quote",
            BlockKind::Bullet => "ul",
            BlockKind::Numbered => "ol",
            BlockKind::Code => "code",
            BlockKind::Blank => "blank",
        }
    }
}

/// One line of the document. `text` excludes the block marker (`# `, `> `, `- `, `1. `).
/// `source` is the byte range of the whole line in the Markdown, `content` the byte offset
/// in the Markdown where `text` starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    pub line_start: usize,
    pub content_start: usize,
    pub line_end: usize,
}

/// Number of UTF-16 code units in `text`, the unit every offset on the wire uses.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// UTF-16 offset of the UTF-8 byte offset `byte` in `text` (clamped to a char boundary).
pub fn utf16_offset(text: &str, byte: usize) -> usize {
    let mut at = byte.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    utf16_len(&text[..at])
}

fn heading(line: &str) -> Option<(u8, usize)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
        return Some((hashes as u8, hashes + 1));
    }
    None
}

fn numbered(line: &str) -> Option<usize> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        return Some(digits + 2);
    }
    None
}

fn fence_len(line: &str) -> usize {
    line.bytes().take_while(|b| *b == b'`').count()
}

/// Splits Markdown into blocks with the same rules as the original `markdownToBlocks`.
pub fn parse_blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut fence = 0usize;
    let mut fence_lines = 0usize;
    let mut fence_at = 0usize;
    let mut offset = 0usize;

    for line in markdown.split('\n') {
        let start = offset;
        let end = start + line.len();
        offset = end + 1;
        let push = |blocks: &mut Vec<Block>, kind: BlockKind, skip: usize| {
            blocks.push(Block {
                kind,
                text: line[skip..].to_string(),
                line_start: start,
                content_start: start + skip,
                line_end: end,
            });
        };

        if fence > 0 {
            let close = fence_len(line);
            if close >= 3 && close >= fence && line[close..].trim().is_empty() {
                if fence_lines == 0 {
                    blocks.push(Block {
                        kind: BlockKind::Code,
                        text: String::new(),
                        line_start: fence_at,
                        content_start: fence_at,
                        line_end: fence_at,
                    });
                }
                fence = 0;
                fence_lines = 0;
                continue;
            }
            push(&mut blocks, BlockKind::Code, 0);
            fence_lines += 1;
            continue;
        }

        let open = fence_len(line);
        if open >= 3 && !line[open..].contains('`') {
            fence = open;
            fence_lines = 0;
            fence_at = start;
            continue;
        }

        if line.is_empty() {
            push(&mut blocks, BlockKind::Blank, 0);
        } else if let Some((level, skip)) = heading(line) {
            push(&mut blocks, BlockKind::Heading(level), skip);
        } else if let Some(rest) = line.strip_prefix('>') {
            let skip = 1 + usize::from(rest.starts_with(' '));
            push(&mut blocks, BlockKind::Quote, skip);
        } else if line.len() >= 2 && matches!(&line[..2], "- " | "* " | "+ ") {
            push(&mut blocks, BlockKind::Bullet, 2);
        } else if let Some(skip) = numbered(line) {
            push(&mut blocks, BlockKind::Numbered, skip);
        } else {
            let skip = usize::from(is_escaped_block_start(line));
            push(&mut blocks, BlockKind::Paragraph, skip);
        }
    }

    if fence > 0 && fence_lines == 0 {
        blocks.push(Block {
            kind: BlockKind::Code,
            text: String::new(),
            line_start: fence_at,
            content_start: fence_at,
            line_end: fence_at,
        });
    }
    blocks
}

fn is_escaped_block_start(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('\\') else {
        return false;
    };
    heading(rest).is_some()
        || rest == ">"
        || rest.starts_with("> ")
        || rest.starts_with("- ")
        || rest.starts_with("+ ")
}

/// Whitespace-separated word count, as the original `countWords`.
pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub words: usize,
    pub chars: usize,
}

pub fn stats(blocks: &[Block]) -> Stats {
    blocks
        .iter()
        .fold(Stats { words: 0, chars: 0 }, |acc, block| Stats {
            words: acc.words + count_words(&block.text),
            chars: acc.chars + utf16_len(&block.text),
        })
}

/// The document as Markdown (`markdown: true`) or plain text, with blank lines collapsed and
/// trimmed, as the original `plainText`.
pub fn serialize(blocks: &[Block], markdown: bool) -> String {
    let first = blocks.iter().position(|b| b.kind != BlockKind::Blank);
    let last = blocks.iter().rposition(|b| b.kind != BlockKind::Blank);
    let (Some(first), Some(last)) = (first, last) else {
        return String::new();
    };

    let mut lines: Vec<String> = Vec::new();
    let mut code: Vec<&str> = Vec::new();
    let mut counter = 0usize;
    let flush = |lines: &mut Vec<String>, code: &mut Vec<&str>| {
        if code.is_empty() {
            return;
        }
        if code.iter().all(|line| line.is_empty()) {
            code.clear();
            return;
        }
        if markdown {
            let fence = fence_for(code);
            lines.push(fence.clone());
            lines.extend(code.iter().map(|line| (*line).to_string()));
            lines.push(fence);
        } else {
            lines.extend(code.iter().map(|line| (*line).to_string()));
        }
        code.clear();
    };

    for block in &blocks[first..=last] {
        if block.kind == BlockKind::Code {
            counter = 0;
            code.push(&block.text);
            continue;
        }
        flush(&mut lines, &mut code);
        if block.kind != BlockKind::Numbered {
            counter = 0;
        }
        if block.kind == BlockKind::Blank {
            if lines.last().is_some_and(String::is_empty) {
                continue;
            }
            lines.push(String::new());
            continue;
        }
        if block.text.is_empty() {
            continue;
        }
        let text = &block.text;
        let line = match block.kind {
            BlockKind::Heading(level) if markdown => format!("{} {text}", "#".repeat(level.into())),
            BlockKind::Quote if markdown => format!("> {text}"),
            BlockKind::Bullet if markdown => format!("- {text}"),
            BlockKind::Numbered => {
                counter += 1;
                if markdown {
                    format!("{counter}. {text}")
                } else {
                    text.clone()
                }
            }
            BlockKind::Paragraph if markdown => escape_block_start(text),
            _ => text.clone(),
        };
        lines.push(line);
    }
    flush(&mut lines, &mut code);
    lines.join("\n").trim_matches('\n').to_string()
}

fn fence_for(lines: &[&str]) -> String {
    let mut longest = 2;
    for line in lines {
        let mut run = 0;
        for ch in line.chars() {
            if ch == '`' {
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
        }
    }
    "`".repeat(longest + 1)
}

fn escape_block_start(text: &str) -> String {
    let needs = heading(text).is_some()
        || text.starts_with('>')
        || text.starts_with("- ")
        || text.starts_with("* ")
        || text.starts_with("+ ")
        || numbered(text).is_some()
        || text.starts_with("```");
    if needs {
        format!("\\{text}")
    } else {
        text.to_string()
    }
}

/// `{ index, kind, text, length, level? }` for `doc.read`.
pub fn block_json(index: usize, block: &Block) -> Value {
    let mut entry = Map::new();
    entry.insert("index".into(), json!(index));
    entry.insert("kind".into(), json!(block.kind.tag()));
    entry.insert("text".into(), json!(block.text));
    entry.insert("length".into(), json!(utf16_len(&block.text)));
    if let BlockKind::Heading(level) = block.kind {
        entry.insert("level".into(), json!(level));
    }
    Value::Object(entry)
}

/// The block and UTF-16 offset inside its text of a UTF-8 byte offset in the Markdown.
pub fn position_of(blocks: &[Block], byte: usize) -> Option<(usize, usize)> {
    if blocks.is_empty() {
        return None;
    }
    let index = blocks
        .iter()
        .rposition(|block| block.line_start <= byte)
        .unwrap_or(0);
    let block = &blocks[index];
    let inside = byte.clamp(block.content_start, block.line_end) - block.content_start;
    Some((index, utf16_offset(&block.text, inside)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_original_cli_fixture() {
        let md = "# CLI Integration Draft\n\nThis clear opening.\n\nThe closing.";
        let blocks = parse_blocks(md);
        let kinds: Vec<_> = blocks.iter().map(|b| b.kind.tag()).collect();
        assert_eq!(kinds, ["h", "blank", "p", "blank", "p"]);
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert_eq!(blocks[0].text, "CLI Integration Draft");
        assert_eq!(serialize(&blocks, true), md);
        assert!(serialize(&blocks, false).starts_with("CLI Integration Draft\n\nThis"));
    }

    #[test]
    fn rich_blocks_and_fences() {
        let md = "> quoted\n- item\n3. one\n4. two\n```\nlet x = 1;\n```\n#nospace";
        let blocks = parse_blocks(md);
        let kinds: Vec<_> = blocks.iter().map(|b| b.kind.tag()).collect();
        assert_eq!(kinds, ["quote", "ul", "ol", "ol", "code", "p"]);
        assert_eq!(blocks[2].text, "one");
        assert_eq!(
            serialize(&blocks, true),
            "> quoted\n- item\n1. one\n2. two\n```\nlet x = 1;\n```\n#nospace"
        );
        assert_eq!(
            serialize(&blocks, false),
            "quoted\nitem\none\ntwo\nlet x = 1;\n#nospace"
        );
    }

    #[test]
    fn blank_runs_collapse_and_trim() {
        let blocks = parse_blocks("\n\nA\n\n\n\nB\n\n");
        assert_eq!(serialize(&blocks, true), "A\n\nB");
    }

    #[test]
    fn offsets_are_utf16() {
        let blocks = parse_blocks("# Olá 😀 mundo");
        assert_eq!(block_json(0, &blocks[0])["length"], 12);
        let md = "# Olá 😀 mundo";
        let after_emoji = md.find(" mundo").unwrap();
        assert_eq!(position_of(&blocks, after_emoji), Some((0, 6)));
        assert_eq!(position_of(&blocks, 0), Some((0, 0)));
    }
}
