//! Programmatic range replacement on [`Editor`] (used by Lens typo fixes and Review apply).
//!
//! Unlike [`Editor::insert`], which models interactive typing (refused in Vim Normal/Visual
//! modes, coalesces `"type"` undo bursts, and triggers autoformat), [`Editor::replace_range`]
//! and [`Editor::replace_ranges`] apply explicit UTF-8 byte-range edits atomically in every
//! Vim mode and record a single clean undo step.

use std::ops::Range;

use crate::blocks::{self, Pos};
use crate::editor::Editor;
use crate::model::{Block, BlockKind};

impl Editor {
    /// Replaces UTF-8 byte `range` with `replacement` in one atomic undo step.
    ///
    /// Works in every Vim mode (including Normal, Visual, and VisualLine) without triggering
    /// interactive typing autoformat or coalescing into a typing undo burst.
    pub fn replace_range(&mut self, range: Range<usize>, replacement: &str) -> bool {
        self.replace_ranges(&[(range, replacement)])
    }

    /// Replaces one or more non-overlapping UTF-8 byte ranges with their replacements in
    /// one atomic undo step.
    ///
    /// Works in every Vim mode (including Normal, Visual, and VisualLine). Out-of-bounds,
    /// non-char-boundary, overlapping, or no-op ranges are skipped cleanly.
    pub fn replace_ranges(&mut self, edits: &[(Range<usize>, &str)]) -> bool {
        let text = self.text();
        let text_len = text.len();
        let mut valid: Vec<(Range<usize>, &str)> = edits
            .iter()
            .filter_map(|(r, rep)| {
                if r.start > r.end
                    || r.end > text_len
                    || !text.is_char_boundary(r.start)
                    || !text.is_char_boundary(r.end)
                    || &text[r.clone()] == *rep
                {
                    return None;
                }
                Some((r.clone(), *rep))
            })
            .collect();
        if valid.is_empty() {
            return false;
        }
        // Sort descending by start so mutating later ranges never shifts earlier positions.
        valid.sort_by(|a, b| {
            b.0.start
                .cmp(&a.0.start)
                .then_with(|| b.0.end.cmp(&a.0.end))
        });
        let mut resolved: Vec<(Pos, Pos, String)> = Vec::with_capacity(valid.len());
        let mut next_start = usize::MAX;
        for (r, rep) in valid {
            if r.end > next_start {
                continue;
            }
            next_start = r.start;
            resolved.push((self.pos_of(r.start), self.pos_of(r.end), rep.to_string()));
        }
        if resolved.is_empty() {
            return false;
        }
        let changed = self.change(None, true, |d| {
            let mut last_caret = None;
            for (start, end, rep) in &resolved {
                let caret = apply_single_replacement(&mut d.blocks, *start, *end, rep);
                last_caret = Some(caret);
            }
            if let Some(caret) = last_caret {
                d.selection = Some((caret, caret));
            }
        });
        if changed {
            self.sync_vim_cursor_to_head();
        }
        changed
    }
}

fn apply_single_replacement(blocks: &mut Vec<Block>, start: Pos, end: Pos, rep: &str) -> Pos {
    if start.block == end.block
        && !blocks[start.block].kind.is_table()
        && !rep.contains(['\n', '\r'])
        && !rep.is_empty()
        && start != end
    {
        let block = &blocks[start.block];
        let (left, after_start) = blocks::split_runs(&block.runs, start.offset);
        let (mid, _) = blocks::split_runs(&after_start, end.offset - start.offset);
        let (_, right) = blocks::split_runs(&block.runs, end.offset);
        if mid.len() == 1 {
            let kind = if block.kind == BlockKind::Blank {
                BlockKind::P
            } else {
                block.kind
            };
            let replaced = mid[0].with_text(rep);
            blocks[start.block] = blocks::with_runs(
                kind,
                block.vid.as_ref(),
                [left, vec![replaced], right].concat(),
            );
            return Pos::new(start.block, start.offset + rep.len());
        }
    }
    let mut at = start;
    if start != end {
        let cut = blocks::delete_range(blocks, start, end);
        *blocks = cut.blocks;
        at = cut.caret;
    }
    if !rep.is_empty() {
        let typed = blocks::insert_text(blocks, at, rep);
        *blocks = typed.blocks;
        at = typed.caret;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VimMode;

    #[test]
    fn replace_range_mutates_in_all_vim_modes_and_undoes_cleanly() {
        for mode in [
            VimMode::Off,
            VimMode::Normal,
            VimMode::Visual,
            VimMode::Insert,
        ] {
            let mut ed = Editor::new("I wrote teh wierd sentence.".into());
            match mode {
                VimMode::Off => {}
                VimMode::Normal => ed.set_vim(true),
                VimMode::Visual => {
                    ed.set_vim(true);
                    ed.select(8..11);
                    assert_eq!(ed.vim_mode(), VimMode::Visual);
                }
                VimMode::Insert => {
                    ed.set_vim(true);
                    ed.key("i");
                    assert_eq!(ed.vim_mode(), VimMode::Insert);
                }
                VimMode::VisualLine => {}
            }

            assert!(ed.replace_range(8..11, "the"), "mode={mode:?}");
            assert_eq!(ed.text(), "I wrote the wierd sentence.");
            if matches!(mode, VimMode::Normal | VimMode::Visual) {
                assert_eq!(ed.vim_mode(), VimMode::Normal);
            }

            assert!(ed.undo());
            assert_eq!(ed.text(), "I wrote teh wierd sentence.");
        }
    }

    #[test]
    fn replace_ranges_applies_multiple_length_changing_edits_atomically() {
        let mut ed = Editor::new("I saw the the teh dog and calmly calmly walked.".into());
        ed.set_vim(true);
        let changed = ed.replace_ranges(&[(6..13, "the"), (14..17, "the"), (26..39, "calmly")]);
        assert!(changed);
        assert_eq!(ed.text(), "I saw the the dog and calmly walked.");
        assert_eq!(ed.vim_mode(), VimMode::Normal);

        // Single undo reverts the entire batch atomically.
        assert!(ed.undo());
        assert_eq!(ed.text(), "I saw the the teh dog and calmly calmly walked.");
    }

    #[test]
    fn replace_range_preserves_inline_formatting_and_handles_empty_replacement() {
        let mut ed = Editor::decode("I wrote **teh** very very good draft.");
        ed.set_vim(true);
        let teh = ed.text().find("teh").unwrap();
        assert!(ed.replace_range(teh..teh + 3, "the"));
        assert_eq!(ed.markdown(), "I wrote **the** very very good draft.");

        let dup = ed.text().find("very very").unwrap();
        assert!(ed.replace_range(dup..dup + 5, ""));
        assert_eq!(ed.text(), "I wrote the very good draft.");
    }
}
