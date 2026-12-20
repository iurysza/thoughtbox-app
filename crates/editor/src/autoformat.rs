//! Typed Markdown: turning what a writer types into the formatting it stands for, as the
//! original did before 1.4 (`typedEmphasis` and `promoteHeading` in `doc/blocks.ts`).
//!
//! - A closing `**`, `*` or `` ` `` typed after `**words**`, `*words*` or `` `words` `` makes
//!   the words bold, italic or code and drops the markers. The opener stands at the start of
//!   the line or after a space or an opening bracket or quote, so `5 * 3 *` and `snake*case*`
//!   stay as they are, and the words do not start or end with a space.
//! - At the start of a paragraph, `# ` to `###### `, `> `, `- ` (or `* `, `+ `), `1. ` and
//!   ```` ``` ```` turn the line into a heading, quote, bullet, numbered item or code block and
//!   drop the marker.
//!
//! These are pure: the editor applies the edit as its own undo step, so one undo brings the
//! typed markers back.

use crate::blocks::{self, BlockEdit, Mark, Pos};
use crate::chars::is_space;
use crate::model::{Block, BlockKind};

/// Characters whose typing can complete a trigger.
pub fn is_trigger(c: char) -> bool {
    matches!(c, '*' | '`' | ' ')
}

fn opens_after(c: char) -> bool {
    is_space(c) || matches!(c, '(' | '[' | '"' | '\'' | '“' | '‘')
}

fn in_code(block: &Block, start: usize, end: usize) -> bool {
    let mut at = 0;
    for run in &block.runs {
        let stop = at + run.text.len();
        if run.code && stop > start && at < end {
            return true;
        }
        at = stop;
    }
    false
}

/// The edit for a closing `**`, `*` or `` ` `` just typed before the caret at `pos`, or None.
pub fn typed_inline(blocks: &[Block], pos: Pos) -> Option<BlockEdit> {
    let block = blocks.get(pos.block)?;
    if matches!(block.kind, BlockKind::Blank | BlockKind::Code) {
        return None;
    }
    let text = block.text();
    let cell_start = if block.kind.is_table() {
        crate::table::cell_bounds_at(&text, pos.offset).start
    } else {
        0
    };
    let before = text.get(cell_start..pos.offset)?;
    for (mark, marker, fence) in [
        (Mark::Bold, '*', "**"),
        (Mark::Italic, '*', "*"),
        (Mark::Code, '`', "`"),
    ] {
        // Markers are ASCII, so these offsets are on char boundaries.
        let size = fence.len();
        let Some(close) = before.strip_suffix(fence).map(str::len) else {
            continue;
        };
        let Some(last) = before[..close].rfind(marker) else {
            continue;
        };
        let words = last + 1;
        if !before[..words].ends_with(fence) {
            continue;
        }
        let open = words - size;
        let content = &before[words..close];
        let (Some(first), Some(end)) = (content.chars().next(), content.chars().next_back()) else {
            continue;
        };
        if is_space(first) || is_space(end) {
            continue;
        }
        if before[..open]
            .chars()
            .next_back()
            .is_some_and(|c| !opens_after(c))
        {
            continue;
        }
        let abs_open = cell_start + open;
        let abs_words = cell_start + words;
        let abs_close = cell_start + close;
        if in_code(block, abs_open, pos.offset) {
            continue;
        }
        let b = pos.block;
        let marked = blocks::set_mark(
            blocks,
            Pos::new(b, abs_words),
            Pos::new(b, abs_close),
            mark,
            true,
        );
        let closed = blocks::delete_range(&marked, Pos::new(b, abs_close), pos);
        let opened = blocks::delete_range(
            &closed.blocks,
            Pos::new(b, abs_open),
            Pos::new(b, abs_words),
        );
        return Some(BlockEdit {
            blocks: opened.blocks,
            caret: Pos::new(b, pos.offset - 2 * size),
        });
    }
    None
}

/// The task-list kind a checkbox marker stands for on `BlockKind::Ul` (two-step `- ` + `[ ] `).
pub fn ul_task_marker(before: &str) -> Option<BlockKind> {
    match before.strip_suffix(' ')? {
        "[]" | "[ ]" => Some(BlockKind::Task(false)),
        "[x]" | "[X]" => Some(BlockKind::Task(true)),
        _ => None,
    }
}

/// The list or task-list kind a line-start marker stands for on `BlockKind::P`.
pub fn list_marker(before: &str) -> Option<BlockKind> {
    let head = before.strip_suffix(' ')?;
    match head {
        "-" | "*" | "+" => Some(BlockKind::Ul),
        "[]" | "[ ]" | "- []" | "- [ ]" | "* []" | "* [ ]" | "+ []" | "+ [ ]" => {
            Some(BlockKind::Task(false))
        }
        "[x]" | "[X]" | "- [x]" | "- [X]" | "* [x]" | "* [X]" | "+ [x]" | "+ [X]" => {
            Some(BlockKind::Task(true))
        }
        _ => {
            let digits = head.strip_suffix('.')?;
            ((1..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()))
                .then_some(BlockKind::Ol)
        }
    }
}

/// The block kind a line-start marker stands for, when `before` is exactly that marker.
pub fn line_marker(before: &str) -> Option<BlockKind> {
    if before == "```" {
        return Some(BlockKind::Code);
    }
    if let Some(kind) = list_marker(before) {
        return Some(kind);
    }
    let head = before.strip_suffix(' ')?;
    match head {
        ">" => Some(BlockKind::Quote),
        _ if (1..=6).contains(&head.len()) && head.bytes().all(|b| b == b'#') => {
            Some(BlockKind::H(head.len() as u8))
        }
        _ => None,
    }
}

fn promote_prefix(blocks: &[Block], pos: Pos, kind: BlockKind) -> Option<BlockEdit> {
    let block = blocks.get(pos.block)?;
    if in_code(block, 0, pos.offset) {
        return None;
    }
    let cut = blocks::delete_range(blocks, Pos::new(pos.block, 0), pos);
    let mut out = cut.blocks;
    let rest = &out[pos.block];
    out[pos.block] = blocks::with_runs(kind, rest.vid.as_ref(), rest.runs.clone());
    Some(BlockEdit {
        blocks: out,
        caret: Pos::new(pos.block, 0),
    })
}

/// The edit for a list/task prefix just typed before `pos` (only `BlockKind::P` and `BlockKind::Ul`).
pub fn typed_list(blocks: &[Block], pos: Pos) -> Option<BlockEdit> {
    let block = blocks.get(pos.block)?;
    let text = block.text();
    let before = text.get(..pos.offset)?;
    let kind = match block.kind {
        BlockKind::P => list_marker(before)?,
        BlockKind::Ul => ul_task_marker(before)?,
        _ => return None,
    };
    promote_prefix(blocks, pos, kind)
}

/// The edit for a line-start marker just typed before the caret at `pos` in a paragraph or bullet.
pub fn typed_block(blocks: &[Block], pos: Pos) -> Option<BlockEdit> {
    let block = blocks.get(pos.block)?;
    let text = block.text();
    let before = text.get(..pos.offset)?;
    let kind = match block.kind {
        BlockKind::P => line_marker(before)?,
        BlockKind::Ul => ul_task_marker(before)?,
        _ => return None,
    };
    promote_prefix(blocks, pos, kind)
}

/// The typed-Markdown edit for the caret at `pos`, if what is before it completes one.
pub fn typed(blocks: &[Block], pos: Pos) -> Option<BlockEdit> {
    typed_block(blocks, pos).or_else(|| typed_inline(blocks, pos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Run;

    fn para(text: &str) -> Vec<Block> {
        vec![blocks::with_runs(
            BlockKind::P,
            None,
            vec![Run::plain(text)],
        )]
    }

    fn at_end(text: &str) -> Option<BlockEdit> {
        typed(&para(text), Pos::new(0, text.len()))
    }

    #[test]
    fn closing_markers_format_words() {
        let edit = at_end("make **it bold**").unwrap();
        assert_eq!(edit.blocks[0].text(), "make it bold");
        assert!(edit.blocks[0].runs[1].bold);
        assert_eq!(edit.caret, Pos::new(0, 12));
        let edit = at_end("(*soft*").unwrap();
        assert_eq!(edit.blocks[0].text(), "(soft");
        assert!(edit.blocks[0].runs[1].italic);
        let edit = at_end("run `cargo`").unwrap();
        assert!(edit.blocks[0].runs[1].code);
        assert_eq!(edit.blocks[0].text(), "run cargo");
    }

    #[test]
    fn literal_asterisks_stay() {
        for text in [
            "5 * 3 *",
            "snake*case*",
            "** spaced**",
            "**x*",
            "*",
            "``",
            "a **b* c*",
        ] {
            assert!(at_end(text).is_none(), "{text}");
        }
    }

    #[test]
    fn line_markers_change_the_block() {
        for (marker, kind) in [
            ("# ", BlockKind::H(1)),
            ("### ", BlockKind::H(3)),
            ("> ", BlockKind::Quote),
            ("- ", BlockKind::Ul),
            ("12. ", BlockKind::Ol),
            ("```", BlockKind::Code),
        ] {
            let blocks = para(&format!("{marker}rest"));
            let edit = typed(&blocks, Pos::new(0, marker.len())).unwrap();
            assert_eq!(edit.blocks[0].kind, kind, "{marker}");
            assert_eq!(edit.blocks[0].text(), "rest");
            assert_eq!(edit.caret, Pos::new(0, 0));
        }
        assert!(at_end("####### ").is_none());
        assert!(at_end("a # ").is_none());
        let empty = typed(&para("# "), Pos::new(0, 2)).unwrap();
        assert_eq!(empty.blocks[0].kind, BlockKind::H(1));
        assert!(empty.blocks[0].runs.is_empty());
    }
}
