//! Native GFM task-list (`BlockKind::Task(bool)`) parsing, HTML codec, and toggle helpers.

use crate::blocks;
use crate::model::{Block, BlockKind, Run};

/// Parses a GFM task-list item prefix (`- [ ] `, `- [x] `, `- [X] `, `*`/`+`, or bare
/// `- [ ]` / `- [x]` at end of line). Returns `(checked, remainder)`.
pub fn parse_gfm_task_prefix(line: &str) -> Option<(bool, &str)> {
    let b = line.as_bytes();
    if b.len() < 5
        || !matches!(b[0], b'-' | b'*' | b'+')
        || b[1] != b' '
        || b[2] != b'['
        || b[4] != b']'
    {
        return None;
    }
    let checked = match b[3] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    if b.len() == 5 {
        Some((checked, ""))
    } else if b[5] == b' ' {
        Some((checked, &line[6..]))
    } else {
        None
    }
}

/// Parses a GFM task-list item prefix after up to 3 optional leading spaces (for Markdown paste).
pub fn parse_gfm_task_prefix_indented(line: &str) -> Option<(bool, &str)> {
    let spaces = line.bytes().take(3).take_while(|&b| b == b' ').count();
    parse_gfm_task_prefix(&line[spaces..])
}

/// Matches a raw GFM task prefix in `rest` (already trimmed of leading spaces/tabs) for
/// `md_format`: accepts space or tab after marker and after `]`, or end-of-slice.
/// Returns `(checked, bytes_consumed)`.
pub fn match_raw_task_prefix(rest: &str) -> Option<(bool, usize)> {
    let b = rest.as_bytes();
    if b.len() < 5
        || !matches!(b[0], b'-' | b'*' | b'+')
        || !matches!(b[1], b' ' | b'\t')
        || b[2] != b'['
        || b[4] != b']'
    {
        return None;
    }
    let checked = match b[3] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    if b.len() == 5 {
        Some((checked, 5))
    } else if matches!(b[5], b' ' | b'\t') {
        Some((checked, 6))
    } else {
        None
    }
}

/// Flips `BlockKind::Task(c)` to `BlockKind::Task(!c)` on block `index`, preserving runs and vid.
pub fn toggle_task_checked(blocks: &[Block], index: usize) -> Option<Vec<Block>> {
    let BlockKind::Task(checked) = blocks.get(index)?.kind else {
        return None;
    };
    let mut out = blocks.to_vec();
    out[index].kind = BlockKind::Task(!checked);
    Some(out)
}

/// Flips checked state on any `BlockKind::Task(_)` blocks in `from..=to`; if no blocks in the
/// range are tasks, converts the range to `BlockKind::Task(false)` via `toggle_block_kind`.
pub fn toggle_task_checked_range(blocks: &[Block], from: usize, to: usize) -> Vec<Block> {
    if blocks.is_empty() {
        return Vec::new();
    }
    let from = from.min(blocks.len() - 1);
    let to = to.min(blocks.len() - 1);
    let has_task = blocks[from..=to]
        .iter()
        .any(|b| matches!(b.kind, BlockKind::Task(_)));
    if !has_task {
        return blocks::toggle_block_kind(blocks, from, to, BlockKind::Task(false));
    }
    let all_checked = blocks[from..=to]
        .iter()
        .filter_map(|b| match b.kind {
            BlockKind::Task(c) => Some(c),
            _ => None,
        })
        .all(|c| c);
    let target = !all_checked;
    let mut out = blocks.to_vec();
    for block in &mut out[from..=to] {
        if matches!(block.kind, BlockKind::Task(_)) {
            block.kind = BlockKind::Task(target);
        }
    }
    out
}

/// Toggles `kind` on `from..=to`, treating any `BlockKind::Task(_)` as task-equivalent.
pub(crate) fn toggle_kind(blocks: &[Block], from: usize, to: usize, kind: BlockKind) -> Vec<Block> {
    let from = from.min(blocks.len() - 1);
    let to = to.min(blocks.len() - 1);
    let slice = &blocks[from..=to];
    let non_blank: Vec<&Block> = slice
        .iter()
        .filter(|b| b.kind != BlockKind::Blank)
        .collect();
    let targets: Vec<&Block> = if from == to || non_blank.is_empty() {
        slice.iter().collect()
    } else {
        non_blank.clone()
    };
    let already = targets.iter().all(|b| {
        b.kind == kind
            || (matches!(b.kind, BlockKind::Task(_)) && matches!(kind, BlockKind::Task(_)))
    });
    let mut out = blocks.to_vec();
    for i in from..=to {
        let block = &blocks[i];
        if from < to && !non_blank.is_empty() && block.kind == BlockKind::Blank {
            continue;
        }
        let next = if already {
            BlockKind::P
        } else if matches!(kind, BlockKind::Task(_)) && matches!(block.kind, BlockKind::Task(_)) {
            block.kind
        } else {
            kind
        };
        out[i] = blocks::with_runs(next, block.vid.as_ref(), block.runs.clone());
    }
    out
}

/// Serializes consecutive `BlockKind::Task(_)` blocks (`start..end`) as semantic HTML.
pub fn serialize_task_semantic_html(
    blocks: &[Block],
    start: usize,
    end: usize,
    runs_to_html: fn(&[Run]) -> String,
) -> String {
    let mut out = String::from("<ul data-task-list>");
    for block in &blocks[start..end] {
        let checked = matches!(block.kind, BlockKind::Task(true));
        let attr = if checked { "true" } else { "false" };
        let input = if checked {
            "<input type=\"checkbox\" disabled checked>"
        } else {
            "<input type=\"checkbox\" disabled>"
        };
        let body = runs_to_html(&block.runs);
        if body.is_empty() {
            out.push_str(&format!("<li data-checked=\"{attr}\">{input}</li>"));
        } else {
            out.push_str(&format!("<li data-checked=\"{attr}\">{input} {body}</li>"));
        }
    }
    out.push_str("</ul>");
    out
}

/// Parses `data-checked="true|false"` on an HTML `<li>` attribute list.
pub fn html_li_task_checked(attrs: &[(String, String)]) -> Option<bool> {
    attrs.iter().find_map(|(k, v)| {
        if k == "data-checked" {
            let low = v.trim().to_ascii_lowercase();
            match low.as_str() {
                "true" | "1" | "checked" => Some(true),
                "false" | "0" | "" => Some(false),
                _ => None,
            }
        } else {
            None
        }
    })
}

/// Parses `<input type="checkbox" [checked]>` attribute list into `Some(checked)`.
pub fn html_input_checkbox_checked(attrs: &[(String, String)]) -> Option<bool> {
    let is_checkbox = attrs
        .iter()
        .any(|(k, v)| k == "type" && v.trim().eq_ignore_ascii_case("checkbox"));
    if !is_checkbox {
        return None;
    }
    let checked = attrs
        .iter()
        .find(|(k, _)| k == "checked")
        .is_some_and(|(_, v)| !v.trim().eq_ignore_ascii_case("false"));
    Some(checked)
}
