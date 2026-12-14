//! Atomic single-undo Overflow operations on [`Editor`] (`web/src/features/overflow.ts`).
//!
//! Moving text between the document body and Overflow records ONE shared history entry
//! so a single `Cmd+Z` from either surface restores both the page and Overflow together.

use crate::blocks;
use crate::editor::Editor;

impl Editor {
    pub fn overflow(&self) -> &str {
        &self.overflow
    }

    pub fn set_overflow(&mut self, overflow: String) -> bool {
        self.change(None, true, |d| d.overflow = overflow)
    }

    /// Removes the current selection and prepends it to Overflow as one atomic undo step.
    /// Returns `true` when non-whitespace text was stashed.
    pub fn stash_selection(&mut self) -> bool {
        let Some(copied) = self.copy() else {
            return false;
        };
        let trimmed = copied.trim();
        if trimmed.is_empty() {
            return false;
        }
        let existing = self.overflow.trim();
        let next_overflow = if existing.is_empty() {
            trimmed.to_string()
        } else {
            format!("{trimmed}\n\n{existing}")
        };
        let (start, end) = self.ordered();
        let edit = blocks::delete_range(&self.blocks, start, end);
        let changed = self.change(None, true, |d| {
            d.blocks = edit.blocks;
            d.overflow = next_overflow;
            d.selection = Some((edit.caret, edit.caret));
        });
        if changed {
            self.sync_vim_cursor_to_head();
        }
        changed
    }

    /// Replaces Overflow with `remaining` and inserts `taken` at the current selection as one
    /// atomic undo step.
    pub fn apply_overflow_use(&mut self, taken: &str, remaining: String) -> bool {
        if taken.is_empty() {
            return false;
        }
        let (start, end) = self.ordered();
        let (base_blocks, insert_pos) = if start != end {
            let del = blocks::delete_range(&self.blocks, start, end);
            (del.blocks, del.caret)
        } else {
            (self.blocks.clone(), start)
        };
        let edit = blocks::insert_text(&base_blocks, insert_pos, taken);
        let changed = self.change(None, true, |d| {
            d.blocks = edit.blocks;
            d.overflow = remaining;
            d.selection = Some((edit.caret, edit.caret));
        });
        if changed {
            self.sync_vim_cursor_to_head();
        }
        changed
    }
}
