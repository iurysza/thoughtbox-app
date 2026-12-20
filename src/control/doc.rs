//! Read-only view of an `editor::Editor` as the original app's indexed blocks.
//!
//! The editor owns parsing and serialization. This module only reports its blocks the way
//! the original page did: one block per line, offsets and lengths in UTF-16 code units
//! (what a JavaScript string counts). Text stays UTF-8 and offsets convert at the JSON edge.

use editor::{BlockKind, Editor};
use serde_json::{Map, Value, json};

/// One line of the document: its kind, its visible text, and where that text starts in
/// `Editor::text()` (a UTF-8 byte offset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    pub start: usize,
}

pub fn tag(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::P => "p",
        BlockKind::H(_) => "h",
        BlockKind::Code => "code",
        BlockKind::Quote => "quote",
        BlockKind::Ul => "ul",
        BlockKind::Ol => "ol",
        BlockKind::Task(_) => "task",
        BlockKind::TableHeader => "table-header",
        BlockKind::TableRow => "table-row",
        BlockKind::Blank => "blank",
    }
}

/// The editor's blocks with their text, in document order.
pub fn blocks(editor: &Editor) -> Vec<Block> {
    let mut start = 0;
    editor
        .blocks()
        .iter()
        .map(|block| {
            let text: String = block.runs.iter().map(|run| run.text.as_str()).collect();
            let entry = Block {
                kind: block.kind,
                text,
                start,
            };
            start += entry.text.len() + 1;
            entry
        })
        .collect()
}

/// Clean Markdown (`markdown: true`) or plain text of the showing versions, without ghost
/// text, as the original `plainText` for `doc.read`.
pub fn serialize(editor: &Editor, markdown: bool) -> String {
    editor::format::plain_text(editor.blocks(), true, markdown, markdown)
}

/// Number of UTF-16 code units in `text`, the unit every offset on the wire uses.
pub fn utf16_len(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    }
}

/// UTF-16 offset of the UTF-8 byte offset `byte` in `text` (clamped to a char boundary).
pub fn utf16_offset(text: &str, byte: usize) -> usize {
    let mut at = byte.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    utf16_len(&text[..at])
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

/// `{ index, kind, text, length, level? }` for `doc.read`.
pub fn block_json(index: usize, block: &Block) -> Value {
    let mut entry = Map::new();
    entry.insert("index".into(), json!(index));
    entry.insert("kind".into(), json!(tag(block.kind)));
    entry.insert("text".into(), json!(block.text));
    entry.insert("length".into(), json!(utf16_len(&block.text)));
    if let BlockKind::H(level) = block.kind {
        entry.insert("level".into(), json!(level));
    }
    if let BlockKind::Task(checked) = block.kind {
        entry.insert("checked".into(), json!(checked));
    }
    Value::Object(entry)
}

/// The block and UTF-16 offset inside its text of a byte offset in `Editor::text()`.
pub fn position_of(blocks: &[Block], byte: usize) -> Option<(usize, usize)> {
    let index = blocks.iter().rposition(|block| block.start <= byte)?;
    let block = &blocks[index];
    let inside = (byte - block.start).min(block.text.len());
    Some((index, utf16_offset(&block.text, inside)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_original_cli_fixture() {
        let md = "# CLI Integration Draft\n\nThis clear opening.\n\nThe closing.";
        let editor = Editor::decode(md);
        let blocks = blocks(&editor);
        let kinds: Vec<_> = blocks.iter().map(|b| tag(b.kind)).collect();
        assert_eq!(kinds, ["h", "blank", "p", "blank", "p"]);
        assert_eq!(blocks[0].kind, BlockKind::H(1));
        assert_eq!(blocks[0].text, "CLI Integration Draft");
        assert_eq!(serialize(&editor, true), md);
        assert!(serialize(&editor, false).starts_with("CLI Integration Draft\n\nThis"));
    }

    #[test]
    fn rich_blocks_keep_their_kinds() {
        let editor = Editor::decode("> quoted\n- item\n1. one\n2. two\n```\nlet x = 1;\n```");
        let kinds: Vec<_> = blocks(&editor).iter().map(|b| tag(b.kind)).collect();
        assert_eq!(kinds, ["quote", "ul", "ol", "ol", "code"]);
        assert_eq!(
            serialize(&editor, false),
            "quoted\nitem\none\ntwo\nlet x = 1;"
        );
    }

    #[test]
    fn offsets_are_utf16() {
        let editor = Editor::decode("# Olá 😀 mundo\n\nSecond");
        let blocks = blocks(&editor);
        assert_eq!(block_json(0, &blocks[0])["length"], 12);
        let text = editor.text();
        assert_eq!(
            position_of(&blocks, text.find(" mundo").unwrap()),
            Some((0, 6))
        );
        assert_eq!(
            position_of(&blocks, text.find("Second").unwrap()),
            Some((2, 0))
        );
        assert_eq!(position_of(&blocks, text.len()), Some((2, 6)));
    }
}
