//! Rich clipboard (HTML & Markdown) parsing and semantic copy serialization.
//!
//! Pure, zero-dependency module:
//! - Converts clipboard HTML (Safari, Chrome, Google Docs, Notion, Apple Notes, Word, Slack,
//!   and Thoughtbox itself) into `Vec<Block>` with headings, bold, italic, underline, code,
//!   blockquotes, lists, and validated links (`safe_href`).
//! - Detects syntax-highlighted code-editor / terminal HTML (VS Code, Cursor, Zed, JetBrains,
//!   monospace `<div>` / `<pre>` wrappers without semantic formatting) and falls through to
//!   Markdown parsing so copied Markdown renders formatted rather than as raw syntax.
//! - Parses Markdown pasted as plain text (`# `..`###### `, `**bold**`, `__bold__`, `*italic*`,
//!   `_italic_`, `` `code` ``, `[label](url)`, quotes, lists, fenced code) while leaving ordinary
//!   plain text (`foo_bar_baz`, `2 * 3 * 4`, paths, prose) untouched.
//! - Serializes selections on Copy/Cut to both clean Markdown/plain text and semantic HTML.

use crate::blocks::{BlockEdit, Pos, extract_text, marks_at, split_runs, with_runs};
use crate::format::blocks_to_markdown;
use crate::model::{Block, BlockKind, Run};

#[path = "paste_html.rs"]
mod paste_html;
#[path = "paste_md.rs"]
mod paste_md;

pub use paste_html::{blocks_to_semantic_html, parse_clipboard_html};
pub(crate) use paste_md::parse_inline_runs;
pub use paste_md::{parse_clipboard_markdown, read_paste_inline};

use paste_html::{
    THOUGHTBOX_CLIP_MARK, clean_runs_to_html, is_bare_pre_code_html, is_code_editor_or_mono_html,
};

pub(crate) fn trim_block_runs(runs: &mut Vec<Run>, preserve_ws: bool) {
    if preserve_ws {
        return;
    }
    while let Some(first) = runs.first_mut() {
        let trimmed = first.text.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() {
            runs.remove(0);
        } else {
            if trimmed.len() != first.text.len() {
                first.text = trimmed.to_string();
            }
            break;
        }
    }
    while let Some(last) = runs.last_mut() {
        let trimmed = last.text.trim_end_matches([' ', '\t']);
        if trimmed.is_empty() {
            runs.pop();
        } else {
            if trimmed.len() != last.text.len() {
                last.text = trimmed.to_string();
            }
            break;
        }
    }
    for run in runs.iter_mut() {
        if run.text.contains('\u{a0}') {
            run.text = run.text.replace('\u{a0}', " ");
        }
    }
}

/// Clipboard flavors read at the platform boundary (or seeded hermetically in tests).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipboardPayload {
    pub plain: Option<String>,
    pub html: Option<String>,
}

impl ClipboardPayload {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            plain: Some(text.into()),
            html: None,
        }
    }

    pub fn with_html(plain: impl Into<String>, html: impl Into<String>) -> Self {
        Self {
            plain: Some(plain.into()),
            html: Some(html.into()),
        }
    }

    pub fn html_only(html: impl Into<String>) -> Self {
        Self {
            plain: None,
            html: Some(html.into()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.plain.as_deref().is_none_or(str::is_empty)
            && self.html.as_deref().is_none_or(str::is_empty)
    }
}

/// Serialized selection placed onto the clipboard on Copy / Cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedSelection {
    /// Markdown when the selection contains formatting, or exact plain text otherwise.
    pub plain: String,
    /// Semantic HTML fragment for rich-text targets and lossless Thoughtbox round-trips.
    pub html: String,
}

/// Result of parsing a clipboard payload for insertion into the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedPaste {
    pub blocks: Vec<Block>,
    /// True when the paste is a single plain/styled inline paragraph fragment that merges into
    /// the current block at the caret rather than splitting block structure.
    pub inline: bool,
    /// True when the paste contains any rich block kind or inline formatting mark.
    pub rich: bool,
}

// --- Copy / Cut serialization ----------------------------------------------------------------

/// Extracts the selected range as clean plain/Markdown text plus semantic HTML.
pub fn extract_copied_selection(blocks: &[Block], start: Pos, end: Pos) -> Option<CopiedSelection> {
    if start >= end || start.block >= blocks.len() || end.block >= blocks.len() {
        return None;
    }
    let single_block = start.block == end.block;
    let partial_inline = single_block
        && (start.offset > 0 || end.offset < blocks[start.block].len())
        && (!blocks[start.block].kind.is_table()
            || !blocks[start.block].text()[start.offset..end.offset].contains('\t'));

    let mut sliced: Vec<Block> = Vec::new();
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
            .into_iter()
            .map(|r| Run {
                vid: None,
                sentence_vid: None,
                ghost: false,
                ..r
            })
            .collect();
        let kind = if partial_inline || (i == start.block && from > 0 && !block.kind.is_table()) {
            BlockKind::P
        } else if i == end.block && to == 0 && !single_block {
            BlockKind::Blank
        } else {
            block.kind
        };
        let mut made = with_runs(kind, None, cleaned);
        if block.kind.is_table() && !partial_inline {
            if sliced.last().is_none_or(|b| !b.kind.is_table()) {
                made.kind = BlockKind::TableHeader;
                made.table_aligns = crate::table::table_aligns_at(blocks, i);
            } else {
                made.kind = BlockKind::TableRow;
            }
        }
        sliced.push(made);
    }
    crate::table::normalize_table_blocks(&mut sliced);

    let formatted = blocks_have_formatting(&sliced);
    let plain = if formatted {
        blocks_to_markdown(&sliced, true)
    } else {
        extract_text(blocks, start, end)
    };
    let html = if partial_inline {
        format!(
            "{THOUGHTBOX_CLIP_MARK}<span>{}</span>",
            clean_runs_to_html(&sliced[0].runs)
        )
    } else {
        format!("{THOUGHTBOX_CLIP_MARK}{}", blocks_to_semantic_html(&sliced))
    };
    Some(CopiedSelection { plain, html })
}

pub fn blocks_have_formatting(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| {
        !matches!(b.kind, BlockKind::P | BlockKind::Blank)
            || b.runs
                .iter()
                .any(|r| r.bold || r.italic || r.underline || r.code || r.href.is_some())
    })
}

// --- Top-level clipboard payload parser ------------------------------------------------------

/// Parses a clipboard payload into blocks ready for insertion.
///
/// Chooses rich HTML when it carries real semantic formatting; falls back to Markdown / plain
/// text when the HTML is unstyled or came from a code editor / terminal wrapper.
pub fn parse_clipboard_payload(payload: &ClipboardPayload) -> Option<ParsedPaste> {
    let plain = payload.plain.as_deref().filter(|s| !s.is_empty());
    let html = payload.html.as_deref().filter(|s| !s.trim().is_empty());

    if let Some(html_str) = html {
        let code_editor = is_code_editor_or_mono_html(html_str);
        if code_editor {
            if let Some(plain_str) = plain {
                let md = parse_clipboard_markdown(plain_str);
                if md.rich || !is_bare_pre_code_html(html_str) {
                    return Some(md);
                }
            }
            let html_blocks = parse_clipboard_html(html_str);
            if !html_blocks.is_empty() {
                return Some(finish_parsed(html_blocks));
            }
        } else {
            let html_blocks = parse_clipboard_html(html_str);
            if !html_blocks.is_empty() {
                let html_formatted = blocks_have_formatting(&html_blocks);
                if html_formatted || plain.is_none() {
                    if !html_formatted {
                        let fallback_text = html_blocks
                            .iter()
                            .map(Block::text)
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !fallback_text.is_empty() {
                            return Some(parse_clipboard_markdown(&fallback_text));
                        }
                    }
                    return Some(finish_parsed(html_blocks));
                }
            }
        }
    }

    plain.map(parse_clipboard_markdown)
}

pub(crate) fn finish_parsed(blocks: Vec<Block>) -> ParsedPaste {
    let rich = blocks_have_formatting(&blocks);
    let inline = blocks.len() == 1 && blocks[0].kind == BlockKind::P;
    ParsedPaste {
        blocks,
        inline,
        rich,
    }
}

// --- Atomic block insertion ------------------------------------------------------------------

fn splice_blocks(blocks: &[Block], from: usize, count: usize, items: Vec<Block>) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len() + items.len());
    out.extend_from_slice(&blocks[..from]);
    out.extend(items);
    out.extend_from_slice(&blocks[(from + count).min(blocks.len())..]);
    out
}

/// Inserts parsed blocks at `pos` (assuming any active selection was already deleted), returning
/// the updated document blocks and the caret position at the exact end of the pasted content.
pub fn insert_blocks(blocks: &[Block], pos: Pos, parsed: &ParsedPaste) -> BlockEdit {
    if parsed.blocks.is_empty() || pos.block >= blocks.len() {
        return BlockEdit {
            blocks: blocks.to_vec(),
            caret: pos,
        };
    }

    let cur = &blocks[pos.block];
    let (left, right) = split_runs(&cur.runs, pos.offset);

    // Inline single-paragraph paste: merge runs directly into the current block at the caret.
    if parsed.inline && parsed.blocks.len() == 1 && parsed.blocks[0].kind == BlockKind::P {
        let piece = &parsed.blocks[0];
        let mut inserted_runs: Vec<Run> = if parsed.rich {
            piece.runs.clone()
        } else {
            let marks = marks_at(cur, pos.offset);
            piece
                .runs
                .iter()
                .map(|r| marks.with_text(&r.text))
                .collect()
        };
        if cur.kind.is_table() {
            for r in &mut inserted_runs {
                if r.text.contains(['\t', '\n', '\r']) {
                    r.text = crate::table::sanitize_cell_insert(&r.text);
                }
            }
        }
        let inserted_len: usize = inserted_runs.iter().map(|r| r.text.len()).sum();
        let kind = if cur.kind == BlockKind::Blank {
            BlockKind::P
        } else {
            cur.kind
        };
        let mut updated = with_runs(
            kind,
            cur.vid.as_ref(),
            [left, inserted_runs, right].concat(),
        );
        if cur.kind == BlockKind::TableHeader {
            updated.table_aligns = cur.table_aligns.clone();
        }
        return BlockEdit {
            blocks: splice_blocks(blocks, pos.block, 1, vec![updated]),
            caret: Pos::new(pos.block, pos.offset + inserted_len),
        };
    }

    // Multi-block paste while caret is inside a table cell: collapse non-table paste into cell
    // or insert pasted table cleanly right after the current row if pasting a table.
    if cur.kind.is_table() {
        let pasting_table = parsed.blocks.iter().any(|b| b.kind.is_table());
        if pasting_table {
            let mut made = Vec::with_capacity(parsed.blocks.len() + 1);
            made.push(cur.clone());
            made.extend(parsed.blocks.clone());
            let last_idx = pos.block + parsed.blocks.len();
            let last_len = parsed.blocks.last().map_or(0, Block::len);
            return BlockEdit {
                blocks: splice_blocks(blocks, pos.block, 1, made),
                caret: Pos::new(last_idx, last_len),
            };
        }
        let mut flat: Vec<Run> = Vec::new();
        for (idx, b) in parsed.blocks.iter().enumerate() {
            if idx > 0 {
                flat.push(Run::plain(" "));
            }
            for r in &b.runs {
                flat.push(r.with_text(crate::table::sanitize_cell_insert(&r.text)));
            }
        }
        let inserted_len: usize = flat.iter().map(|r| r.text.len()).sum();
        let mut updated = with_runs(cur.kind, cur.vid.as_ref(), [left, flat, right].concat());
        if cur.kind == BlockKind::TableHeader {
            updated.table_aligns = cur.table_aligns.clone();
        }
        return BlockEdit {
            blocks: splice_blocks(blocks, pos.block, 1, vec![updated]),
            caret: Pos::new(pos.block, pos.offset + inserted_len),
        };
    }

    // Empty current block: replace it directly without leaving stray blank lines.
    if cur.is_empty() {
        let last_idx = pos.block + parsed.blocks.len() - 1;
        let last_len = parsed.blocks.last().map_or(0, Block::len);
        return BlockEdit {
            blocks: splice_blocks(blocks, pos.block, 1, parsed.blocks.clone()),
            caret: Pos::new(last_idx, last_len),
        };
    }

    let left_empty = left.iter().all(|r| r.text.is_empty());
    let right_empty = right.iter().all(|r| r.text.is_empty());
    let first = &parsed.blocks[0];
    let last = &parsed.blocks[parsed.blocks.len() - 1];

    // Caret at start of a non-empty block.
    if left_empty && !right_empty {
        let mut made = parsed.blocks.clone();
        let last_pasted_len = last.len();
        if last.kind == BlockKind::P && cur.kind == BlockKind::P {
            let merged = with_runs(
                BlockKind::P,
                cur.vid.as_ref(),
                [last.runs.clone(), right].concat(),
            );
            if let Some(slot) = made.last_mut() {
                *slot = merged;
            }
            return BlockEdit {
                blocks: splice_blocks(blocks, pos.block, 1, made),
                caret: Pos::new(pos.block + parsed.blocks.len() - 1, last_pasted_len),
            };
        }
        made.push(with_runs(cur.kind, cur.vid.as_ref(), right));
        return BlockEdit {
            blocks: splice_blocks(blocks, pos.block, 1, made),
            caret: Pos::new(pos.block + parsed.blocks.len() - 1, last_pasted_len),
        };
    }

    // Caret at end of a non-empty block.
    if !left_empty && right_empty {
        if first.kind == BlockKind::P {
            let mut made = Vec::with_capacity(parsed.blocks.len());
            let head = with_runs(
                cur.kind,
                cur.vid.as_ref(),
                [left, first.runs.clone()].concat(),
            );
            let head_len = head.len();
            made.push(head);
            made.extend_from_slice(&parsed.blocks[1..]);
            let caret = if parsed.blocks.len() == 1 {
                Pos::new(pos.block, head_len)
            } else {
                Pos::new(pos.block + parsed.blocks.len() - 1, last.len())
            };
            return BlockEdit {
                blocks: splice_blocks(blocks, pos.block, 1, made),
                caret,
            };
        }
        let mut made = Vec::with_capacity(parsed.blocks.len() + 1);
        made.push(with_runs(cur.kind, cur.vid.as_ref(), left));
        made.extend(parsed.blocks.iter().cloned());
        return BlockEdit {
            blocks: splice_blocks(blocks, pos.block, 1, made),
            caret: Pos::new(pos.block + parsed.blocks.len(), last.len()),
        };
    }

    // Caret in the middle of a non-empty block (`!left_empty && !right_empty`).
    if first.kind == BlockKind::P {
        let mut made = Vec::with_capacity(parsed.blocks.len() + 1);
        let head = with_runs(
            cur.kind,
            cur.vid.as_ref(),
            [left, first.runs.clone()].concat(),
        );
        made.push(head);
        if parsed.blocks.len() > 2 {
            made.extend_from_slice(&parsed.blocks[1..parsed.blocks.len() - 1]);
        }
        let last_pasted_len = last.len();
        if parsed.blocks.len() > 1 {
            if last.kind == BlockKind::P {
                made.push(with_runs(
                    BlockKind::P,
                    None,
                    [last.runs.clone(), right].concat(),
                ));
                return BlockEdit {
                    blocks: splice_blocks(blocks, pos.block, 1, made),
                    caret: Pos::new(pos.block + parsed.blocks.len() - 1, last_pasted_len),
                };
            }
            made.push(last.clone());
            made.push(with_runs(BlockKind::P, None, right));
            return BlockEdit {
                blocks: splice_blocks(blocks, pos.block, 1, made),
                caret: Pos::new(pos.block + parsed.blocks.len() - 1, last_pasted_len),
            };
        }
        // Single-block P in middle (already handled by inline path, defensive fallback).
        let caret = Pos::new(pos.block, pos.offset + first.len());
        if let Some(slot) = made.last_mut() {
            *slot = with_runs(
                slot.kind,
                slot.vid.as_ref(),
                [slot.runs.clone(), right].concat(),
            );
        }
        return BlockEdit {
            blocks: splice_blocks(blocks, pos.block, 1, made),
            caret,
        };
    }

    // Non-paragraph leading block (e.g. Heading/List/Quote/Code) pasted mid-paragraph.
    let mut made = Vec::with_capacity(parsed.blocks.len() + 2);
    made.push(with_runs(cur.kind, cur.vid.as_ref(), left));
    made.extend(parsed.blocks.iter().cloned());
    made.push(with_runs(BlockKind::P, None, right));
    BlockEdit {
        blocks: splice_blocks(blocks, pos.block, 1, made),
        caret: Pos::new(pos.block + parsed.blocks.len(), last.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_markdown_headings_emphasis_and_links() {
        let md = "# Title\n\n## Subheading\n\nBody with **bold**, __also bold__, *italic*, _also italic_, ***both***, `code`, and [link](https://example.com).";
        let parsed = parse_clipboard_markdown(md);
        assert!(parsed.rich);
        assert!(!parsed.inline);
        assert_eq!(parsed.blocks.len(), 5);
        assert_eq!(parsed.blocks[0].kind, BlockKind::H(1));
        assert_eq!(parsed.blocks[0].text(), "Title");
        assert_eq!(parsed.blocks[1].kind, BlockKind::Blank);
        assert_eq!(parsed.blocks[2].kind, BlockKind::H(2));
        assert_eq!(parsed.blocks[2].text(), "Subheading");
        assert_eq!(parsed.blocks[3].kind, BlockKind::Blank);
        assert_eq!(parsed.blocks[4].kind, BlockKind::P);

        let runs = &parsed.blocks[4].runs;
        assert!(runs.iter().any(|r| r.text == "bold" && r.bold && !r.italic));
        assert!(
            runs.iter()
                .any(|r| r.text == "also bold" && r.bold && !r.italic)
        );
        assert!(
            runs.iter()
                .any(|r| r.text == "italic" && r.italic && !r.bold)
        );
        assert!(
            runs.iter()
                .any(|r| r.text == "also italic" && r.italic && !r.bold)
        );
        assert!(runs.iter().any(|r| r.text == "both" && r.bold && r.italic));
        assert!(runs.iter().any(|r| r.text == "code" && r.code));
        assert!(
            runs.iter()
                .any(|r| r.text == "link" && r.href.as_deref() == Some("https://example.com"))
        );
    }

    #[test]
    fn plain_text_identifiers_and_math_stay_literal() {
        for raw in [
            "foo_bar_baz and my_var_name",
            "2 * 3 * 4 = 24",
            "Just plain prose with #hashtag and C:\\Users\\name.",
            "https://example.com/path_with_underscores",
        ] {
            let parsed = parse_clipboard_markdown(raw);
            assert!(!parsed.rich, "should remain plain: {raw}");
            assert!(parsed.inline);
            assert_eq!(parsed.blocks.len(), 1);
            assert_eq!(parsed.blocks[0].text(), raw);
        }
    }

    #[test]
    fn parses_rich_html_and_strips_unsafe_content() {
        let html = r#"<html><head><style>body{color:red}</style><script>alert(1)</script></head><body><!--StartFragment--><h1>Main &amp; Title</h1><p>With <strong>bold</strong>, <span style="font-weight:700;font-style:italic">both</span>, <a href="https://example.com">safe</a>, <a href="javascript:alert(1)">unsafe</a>&nbsp;end.</p><ul><li>One</li><li>Two</li></ul><!--EndFragment--></body></html>"#;
        let blocks = parse_clipboard_html(html);
        assert_eq!(blocks[0].kind, BlockKind::H(1));
        assert_eq!(blocks[0].text(), "Main & Title");
        assert_eq!(blocks[1].kind, BlockKind::Blank);
        assert_eq!(blocks[2].kind, BlockKind::P);
        assert!(blocks[2].runs.iter().any(|r| r.text == "bold" && r.bold));
        assert!(
            blocks[2]
                .runs
                .iter()
                .any(|r| r.text == "both" && r.bold && r.italic)
        );
        assert!(
            blocks[2]
                .runs
                .iter()
                .any(|r| r.text == "safe" && r.href.as_deref() == Some("https://example.com"))
        );
        assert!(
            blocks[2]
                .runs
                .iter()
                .any(|r| r.text.contains("unsafe") && r.href.is_none())
        );
        assert!(!blocks[2].text().contains("alert(1)"));
        assert!(!blocks[2].text().contains("color:red"));
        assert_eq!(blocks[3].kind, BlockKind::Blank);
        assert_eq!(blocks[4].kind, BlockKind::Ul);
        assert_eq!(blocks[4].text(), "One");
        assert_eq!(blocks[5].kind, BlockKind::Ul);
        assert_eq!(blocks[5].text(), "Two");
    }

    #[test]
    fn google_docs_normal_weight_b_wrapper_does_not_bold_everything() {
        let html = r#"<b style="font-weight:normal;" id="docs-internal-guid-1"><p><span>Normal </span><span style="font-weight:700;">Bold</span></p></b>"#;
        let blocks = parse_clipboard_html(html);
        assert_eq!(blocks.len(), 1);
        assert!(
            blocks[0]
                .runs
                .iter()
                .any(|r| r.text == "Normal " && !r.bold)
        );
        assert!(blocks[0].runs.iter().any(|r| r.text == "Bold" && r.bold));
    }

    #[test]
    fn vscode_syntax_highlighted_markdown_falls_through_to_markdown_parser() {
        let html = r#"<meta charset='utf-8'><div style="color: #d4d4d4; background-color: #1e1e1e; font-family: Menlo, Monaco, 'Courier New', monospace; font-size: 12px; line-height: 18px; white-space: pre;"><div><span style="color: #569cd6; font-weight: bold;"># Hello</span></div><div><span style="color: #d4d4d4;">A </span><span style="font-weight: bold;">**world**</span></div></div>"#;
        let plain = "# Hello\n\nA **world**";
        let payload = ClipboardPayload::with_html(plain, html);
        let parsed = parse_clipboard_payload(&payload).expect("parsed");
        assert!(parsed.rich);
        assert_eq!(parsed.blocks[0].kind, BlockKind::H(1));
        assert_eq!(parsed.blocks[0].text(), "Hello");
        assert_eq!(parsed.blocks[2].kind, BlockKind::P);
        assert!(
            parsed.blocks[2]
                .runs
                .iter()
                .any(|r| r.text == "world" && r.bold)
        );
    }

    #[test]
    fn unstyled_browser_html_falls_through_to_markdown() {
        let html = "<span>Check **this** and [docs](https://example.com)</span>";
        let plain = "Check **this** and [docs](https://example.com)";
        let parsed =
            parse_clipboard_payload(&ClipboardPayload::with_html(plain, html)).expect("parsed");
        assert!(parsed.rich);
        assert!(parsed.inline);
        assert!(
            parsed.blocks[0]
                .runs
                .iter()
                .any(|r| r.text == "this" && r.bold)
        );
        assert!(
            parsed.blocks[0]
                .runs
                .iter()
                .any(|r| r.text == "docs" && r.href.as_deref() == Some("https://example.com"))
        );
    }

    #[test]
    fn semantic_html_round_trips_thoughtbox_copy() {
        let src = parse_clipboard_markdown(
            "# Heading\n\nPara with **bold**, *italic*, and [link](https://example.com).",
        );
        let copied = extract_copied_selection(
            &src.blocks,
            Pos::new(0, 0),
            Pos::new(2, src.blocks[2].len()),
        )
        .expect("copied");
        assert!(copied.html.contains("<h1>Heading</h1>"));
        assert!(copied.html.contains("<strong>bold</strong>"));
        assert!(copied.html.contains("<em>italic</em>"));
        assert!(
            copied
                .html
                .contains("<a href=\"https://example.com\">link</a>")
        );

        let reparsed =
            parse_clipboard_payload(&ClipboardPayload::with_html(copied.plain, copied.html))
                .expect("reparsed");
        assert_eq!(reparsed.blocks, src.blocks);
    }

    #[test]
    fn paste_markdown_onto_empty_doc_has_no_leading_blank_and_undoes_in_one_step() {
        let mut ed = crate::Editor::new(String::new());
        let md =
            "# Heading\n\n## Sub\n\nBody with **bold**, *italic*, and [link](https://example.com).";
        assert!(ed.paste_rich(&ClipboardPayload::plain(md)));
        assert_eq!(ed.blocks()[0].kind, BlockKind::H(1));
        assert_eq!(ed.blocks()[0].text(), "Heading");
        assert_eq!(ed.blocks()[1].kind, BlockKind::Blank);
        assert_eq!(ed.blocks()[2].kind, BlockKind::H(2));
        assert_eq!(ed.blocks()[2].text(), "Sub");
        assert_eq!(ed.blocks()[4].kind, BlockKind::P);
        assert_eq!(ed.markdown(), md);
        assert!(!ed.text().contains('#'));
        assert!(!ed.text().contains("**"));

        // Single atomic Cmd+Z restores exact empty document.
        assert!(ed.undo());
        assert_eq!(ed.text(), "");
        assert_eq!(ed.blocks().len(), 1);
        assert_eq!(ed.blocks()[0].kind, BlockKind::Blank);
    }

    #[test]
    fn inline_markdown_paste_mid_sentence_merges_and_preserves_surrounding_text() {
        let mut ed = crate::Editor::new("Hello world".to_string());
        ed.select(6..6);
        assert!(ed.paste_rich(&ClipboardPayload::plain(
            "**very** [bright](https://example.com) "
        )));
        assert_eq!(ed.blocks().len(), 1);
        assert_eq!(ed.blocks()[0].kind, BlockKind::P);
        assert_eq!(ed.text(), "Hello very bright world");
        assert_eq!(
            ed.markdown(),
            "Hello **very** [bright](https://example.com) world"
        );
        assert_eq!(ed.caret(), "Hello very bright ".len());
        assert!(ed.undo());
        assert_eq!(ed.text(), "Hello world");
    }

    #[test]
    fn multi_block_markdown_paste_mid_paragraph_splits_cleanly_and_undoes_atomically() {
        let mut ed = crate::Editor::new("Before After".to_string());
        ed.select(7..7);
        assert!(ed.paste_rich(&ClipboardPayload::plain("# Title\n\nInserted **body**")));
        assert_eq!(ed.blocks()[0].kind, BlockKind::P);
        assert_eq!(ed.blocks()[0].text(), "Before ");
        assert_eq!(ed.blocks()[1].kind, BlockKind::H(1));
        assert_eq!(ed.blocks()[1].text(), "Title");
        assert_eq!(ed.blocks()[2].kind, BlockKind::Blank);
        assert_eq!(ed.blocks()[3].kind, BlockKind::P);
        assert_eq!(ed.blocks()[3].text(), "Inserted body");
        assert_eq!(ed.blocks()[4].kind, BlockKind::P);
        assert_eq!(ed.blocks()[4].text(), "After");

        assert!(ed.undo());
        assert_eq!(ed.text(), "Before After");
        assert_eq!(ed.blocks().len(), 1);
    }

    #[test]
    fn paste_plain_keeps_raw_markdown_syntax_literal() {
        let mut ed = crate::Editor::new(String::new());
        let raw = "# Heading\n\n**bold** and [link](https://example.com)";
        assert!(ed.paste_plain(raw));
        assert_eq!(ed.blocks()[0].kind, BlockKind::P);
        assert_eq!(ed.blocks()[0].text(), "# Heading");
        assert_eq!(
            ed.blocks()[2].text(),
            "**bold** and [link](https://example.com)"
        );
        assert!(
            ed.blocks()
                .iter()
                .all(|b| b.runs.iter().all(|r| !r.bold && r.href.is_none()))
        );
    }

    #[test]
    fn vim_insert_and_visual_replace_support_rich_paste_with_single_undo() {
        let mut ed = crate::Editor::new("alpha beta gamma".to_string());
        ed.set_vim(true);
        // Normal mode ignores rich paste cleanly.
        assert!(!ed.paste_rich(&ClipboardPayload::plain("**nope**")));
        assert_eq!(ed.text(), "alpha beta gamma");

        // Enter Insert mode at end and paste styled inline Markdown.
        ed.key("$");
        ed.key("a");
        assert!(ed.paste_rich(&ClipboardPayload::plain(" **delta**")));
        assert_eq!(ed.text(), "alpha beta gamma delta");
        assert_eq!(ed.markdown(), "alpha beta gamma **delta**");
        ed.key("Escape");

        // Visually select "beta" and replace via rich paste.
        ed.key("0");
        ed.key("w");
        ed.key("v");
        ed.key("e");
        assert!(ed.paste_rich(&ClipboardPayload::plain("*BETA*")));
        assert_eq!(ed.vim_mode(), crate::VimMode::Normal);
        assert_eq!(ed.text(), "alpha BETA gamma delta");
        assert_eq!(ed.markdown(), "alpha *BETA* gamma **delta**");
        assert!(ed.undo());
        assert_eq!(ed.text(), "alpha beta gamma delta");
    }

    #[test]
    fn parses_cocoa_style_classes_entities_quotes_lists_and_code() {
        let html = concat!(
            "<html><head><style>",
            "span.s1 { text-decoration: underline; } ",
            "span.s2 { font-weight: 700; font-style: italic; }",
            "</style></head><body>",
            "<h2>Notes &mdash; 2026</h2>",
            "<blockquote><p>Quoted <span class=\"s2\">thought</span></p></blockquote>",
            "<ol><li>First <span class=\"s1\">item</span></li><li>Second &#x1F44D;</li></ol>",
            "<pre><code>let x = 1;\nlet y = 2;</code></pre>",
            "</body></html>"
        );
        let blocks = parse_clipboard_html(html);
        assert_eq!(blocks[0].kind, BlockKind::H(2));
        assert_eq!(blocks[0].text(), "Notes \u{2014} 2026");
        assert!(blocks.iter().any(|b| {
            b.kind == BlockKind::Quote
                && b.runs
                    .iter()
                    .any(|r| r.text == "thought" && r.bold && r.italic)
        }));
        assert!(
            blocks.iter().any(|b| b.kind == BlockKind::Ol
                && b.runs.iter().any(|r| r.text == "item" && r.underline))
        );
        assert!(
            blocks
                .iter()
                .any(|b| b.kind == BlockKind::Ol && b.text().contains("👍"))
        );
        let code_lines: Vec<String> = blocks
            .iter()
            .filter(|b| b.kind == BlockKind::Code)
            .map(Block::text)
            .collect();
        assert_eq!(code_lines, vec!["let x = 1;", "let y = 2;"]);
    }

    #[test]
    fn bare_pre_code_with_source_code_stays_code_while_raw_markdown_converts() {
        let rust_code = "fn main() {\n    let x = 2 * 3;\n}";
        let rust_html = format!("<pre><code>{rust_code}</code></pre>");
        let parsed_code =
            parse_clipboard_payload(&ClipboardPayload::with_html(rust_code, rust_html))
                .expect("parsed");
        assert!(parsed_code.blocks.iter().all(|b| b.kind == BlockKind::Code));

        let md_in_pre = "# Heading\n\nBody with **bold**";
        let md_html = format!("<pre><code>{md_in_pre}</code></pre>");
        let parsed_md = parse_clipboard_payload(&ClipboardPayload::with_html(md_in_pre, md_html))
            .expect("parsed");
        assert_eq!(parsed_md.blocks[0].kind, BlockKind::H(1));
        assert_eq!(parsed_md.blocks[0].text(), "Heading");
        assert!(
            parsed_md.blocks[2]
                .runs
                .iter()
                .any(|r| r.text == "bold" && r.bold)
        );
    }

    #[test]
    fn round_trip_copy_and_paste_inside_editor_preserves_partial_and_full_formatting() {
        let mut src = crate::Editor::new(String::new());
        src.paste_rich(&ClipboardPayload::plain(
            "# Heading\n\nKeep **bold**, *italic*, and [docs](https://example.com) intact.",
        ));
        // Full document copy -> paste into fresh editor.
        src.select_all();
        let full = src.copy_rich().expect("full copy");
        let mut dst = crate::Editor::new(String::new());
        assert!(dst.paste_rich(&ClipboardPayload::with_html(full.plain, full.html)));
        assert_eq!(dst.blocks(), src.blocks());

        // Partial inline copy ("bold**, *italic") -> paste mid-sentence.
        let text = src.text().to_string();
        let start = text.find("bold").expect("bold");
        let end = text.find("italic").expect("italic") + "italic".len();
        src.select(start..end);
        let partial = src.copy_rich().expect("partial copy");
        let mut mid = crate::Editor::new("Start  End".to_string());
        mid.select(6..6);
        assert!(mid.paste_rich(&ClipboardPayload::with_html(partial.plain, partial.html)));
        assert_eq!(mid.blocks().len(), 1);
        assert_eq!(mid.markdown(), "Start **bold**, *italic* End");
    }
}
