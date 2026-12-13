//! Explicit IME composition state machine on [`Editor`].
//!
//! Preedit updates mutate the live blocks from a saved pre-composition [`Snapshot`] without
//! pushing to undo history or triggering autoformat, so updating or cancelling composition
//! never coalesces with or erases earlier typing. Committing restores the snapshot and records
//! the committed text as exactly one isolated undo step.

use std::ops::Range;
use std::sync::Arc;

use crate::blocks;
use crate::editor::{Editor, Snapshot, VimMode};

#[derive(Clone, Debug)]
pub(crate) struct Composition {
    base: Snapshot,
    range: Range<usize>,
}

impl Editor {
    /// Begins an IME composition by snapshotting the pre-composition document if none is active.
    pub fn composition_begin(&mut self) {
        if self.composition.is_none() {
            let sel = self.selection();
            self.composition = Some(Composition {
                base: self.snapshot(),
                range: sel,
            });
        }
    }

    /// Updates the live IME preedit string without writing undo history or running autoformat.
    ///
    /// Restores the saved pre-composition snapshot before inserting `preedit`, so repeated
    /// preedit steps never stack undo entries and never touch earlier typing.
    /// Returns the UTF-8 byte range of the marked preedit text, or `None` if empty.
    pub fn composition_update(
        &mut self,
        range: Option<Range<usize>>,
        preedit: &str,
    ) -> Option<Range<usize>> {
        if matches!(
            self.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            return None;
        }
        let base = if let Some(comp) = self.composition.take() {
            self.restore_composition_base(&comp.base);
            comp.base
        } else {
            self.snapshot()
        };

        if let Some(r) = range {
            self.select(r);
        }

        if preedit.is_empty() {
            self.refresh();
            return None;
        }

        let start = self.selection().start;
        let (sel_start, sel_end) = self.ordered();
        let mut at = sel_start;
        let base_blocks = if sel_start != sel_end {
            let cut = blocks::delete_range(&self.blocks, sel_start, sel_end);
            at = cut.caret;
            cut.blocks
        } else {
            self.blocks.clone()
        };
        let typed = blocks::insert_text(&base_blocks, at, preedit);
        self.apply_blocks_unrecorded(typed.blocks);
        self.anchor = typed.caret;
        self.head = typed.caret;
        self.refresh();

        let end = (start + preedit.len()).min(self.text().len());
        let marked = start..end;
        self.composition = Some(Composition {
            base,
            range: marked.clone(),
        });
        Some(marked)
    }

    /// Commits IME text over the active composition as one isolated undo step.
    ///
    /// Restores the pre-composition snapshot first (never calling `undo()`). If `text` is empty,
    /// acts as a cancel and leaves earlier typing and undo history untouched.
    pub fn composition_commit(&mut self, range: Option<Range<usize>>, text: &str) -> bool {
        if matches!(
            self.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            return false;
        }
        let had_comp = if let Some(comp) = self.composition.take() {
            self.restore_composition_base(&comp.base);
            self.refresh();
            true
        } else {
            false
        };

        if text.is_empty() && had_comp && range.is_none() {
            return false;
        }

        if let Some(r) = range {
            self.select(r);
        }

        self.break_undo_group();
        let changed = self.replace(text, None);
        self.break_undo_group();
        changed
    }

    /// Cancels any active IME composition, restoring the exact pre-composition snapshot.
    pub fn composition_cancel(&mut self) -> bool {
        let Some(comp) = self.composition.take() else {
            return false;
        };
        self.restore_composition_base(&comp.base);
        self.refresh();
        true
    }

    /// Returns the UTF-8 byte range of the active IME preedit, if any.
    pub fn composition_range(&self) -> Option<Range<usize>> {
        self.composition.as_ref().map(|c| c.range.clone())
    }

    fn restore_composition_base(&mut self, base: &Snapshot) {
        self.restore_snapshot_blocks(&base.blocks);
        if !Arc::ptr_eq(&self.groups_arc, &base.groups) {
            self.groups = (*base.groups).clone();
            self.groups_arc = Arc::clone(&base.groups);
        }
        if !Arc::ptr_eq(&self.overflow_arc, &base.overflow) {
            self.overflow = (*base.overflow).clone();
            self.overflow_arc = Arc::clone(&base.overflow);
        }
        self.bump_content_rev();
        self.anchor = base.anchor;
        self.head = base.head;
    }
}
