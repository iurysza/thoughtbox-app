//! Structural-sharing snapshots, fast-path single-block commits, and history-free cloning.

use std::sync::Arc;

use super::*;

impl Editor {
    /// Lightweight clone that omits the undo/redo history stack.
    /// Ideal for background draft encoding, Export/Source overlay, and ControlWorkspace sync.
    pub fn clone_without_history(&self) -> Editor {
        Editor {
            doc_id: self.doc_id,
            text_rev: self.text_rev,
            content_rev: self.content_rev,
            blocks: self.blocks.clone(),
            block_arcs: self.block_arcs.clone(),
            groups: self.groups.clone(),
            groups_arc: Arc::clone(&self.groups_arc),
            overflow: self.overflow.clone(),
            overflow_arc: Arc::clone(&self.overflow_arc),
            reviews: self.reviews.clone(),
            text: self.text.clone(),
            starts: self.starts.clone(),
            anchor: self.anchor,
            head: self.head,
            history: History::default(),
            clock: self.clock.clone(),
            rng: self.rng.clone(),
            mode: self.mode,
            vim: self.vim.clone(),
            register: self.register.clone(),
            goal: self.goal,
            goal_x: self.goal_x,
            half_page: self.half_page,
            autoformat: self.autoformat,
            auto_lists: self.auto_lists,
            note: self.note.clone(),
            composition: self.composition.clone(),
            doc_rev: self.doc_rev,
            last_yank: self.last_yank.clone(),
            pending_open_link: self.pending_open_link.clone(),
            last_cycle: self.last_cycle.clone(),
        }
    }

    /// Makes `self` what `source.clone_without_history()` would be, copying only the blocks
    /// that differ. Blocks still sharing their snapshot `Arc` with `source` are left alone, so
    /// following one keystroke copies one block rather than the document.
    pub fn mirror_from(&mut self, source: &Editor) {
        // No `..`: a new field must be handled here before this compiles.
        let Editor {
            doc_id,
            text_rev,
            content_rev,
            blocks,
            block_arcs,
            groups,
            groups_arc,
            overflow,
            overflow_arc,
            reviews,
            text,
            starts,
            anchor,
            head,
            history: _,
            clock,
            rng,
            mode,
            vim,
            register,
            goal,
            goal_x,
            half_page,
            autoformat,
            auto_lists,
            note,
            composition,
            doc_rev,
            last_yank,
            pending_open_link,
            last_cycle,
        } = source;
        self.mirror_blocks(blocks, block_arcs);
        self.doc_id = *doc_id;
        self.text_rev = *text_rev;
        self.content_rev = *content_rev;
        self.groups.clone_from(groups);
        self.groups_arc.clone_from(groups_arc);
        self.overflow.clone_from(overflow);
        self.overflow_arc.clone_from(overflow_arc);
        self.reviews.clone_from(reviews);
        self.text.clone_from(text);
        self.starts.clone_from(starts);
        self.anchor = *anchor;
        self.head = *head;
        self.history = History::default();
        self.clock.clone_from(clock);
        self.rng.clone_from(rng);
        self.mode = *mode;
        self.vim.clone_from(vim);
        self.register.clone_from(register);
        self.goal = *goal;
        self.goal_x = *goal_x;
        self.half_page = *half_page;
        self.autoformat = *autoformat;
        self.auto_lists = *auto_lists;
        self.note.clone_from(note);
        self.composition.clone_from(composition);
        self.doc_rev = *doc_rev;
        self.last_yank.clone_from(last_yank);
        self.pending_open_link.clone_from(pending_open_link);
        self.last_cycle.clone_from(last_cycle);
    }

    fn mirror_blocks(&mut self, blocks: &[Block], arcs: &[Arc<Block>]) {
        let shared = |(a, b): &(&Arc<Block>, &Arc<Block>)| Arc::ptr_eq(a, b);
        let (old_len, new_len) = (self.block_arcs.len(), arcs.len());
        let prefix = self.block_arcs.iter().zip(arcs).take_while(shared).count();
        let suffix = self
            .block_arcs
            .iter()
            .rev()
            .zip(arcs.iter().rev())
            .take(old_len.min(new_len) - prefix)
            .take_while(shared)
            .count();
        let (old, new) = (prefix..old_len - suffix, prefix..new_len - suffix);
        self.blocks
            .splice(old.clone(), blocks[new.clone()].iter().cloned());
        self.block_arcs.splice(old, arcs[new].iter().cloned());
    }

    /// Stable identifier for this editor instance (preserved across `clone_without_history`).
    pub fn doc_id(&self) -> u64 {
        self.doc_id
    }

    /// Monotonic revision bumped whenever `blocks` change.
    pub fn text_rev(&self) -> u64 {
        self.text_rev
    }

    /// Monotonic revision bumped whenever `blocks`, `groups`, `overflow`, or `reviews` change.
    pub fn content_rev(&self) -> u64 {
        self.content_rev
    }

    /// Copies selection and Vim state from `other` (assumed to be at the same content revision).
    pub fn sync_selection_and_mode_from(&mut self, other: &Editor) {
        self.anchor = other.anchor;
        self.head = other.head;
        self.mode = other.mode;
        self.vim = other.vim.clone();
        self.goal = other.goal;
        self.goal_x = other.goal_x;
    }

    pub(crate) fn block_start(&self, block: usize) -> usize {
        self.starts[block]
    }

    pub(crate) fn bump_content_rev(&mut self) {
        self.content_rev = self.content_rev.wrapping_add(1);
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            blocks: self.block_arcs.clone(),
            groups: Arc::clone(&self.groups_arc),
            overflow: Arc::clone(&self.overflow_arc),
            anchor: self.anchor,
            head: self.head,
        }
    }

    pub(crate) fn record_history_lazy(&mut self, key: Option<&str>) {
        let now = self.now();
        let block_arcs = &self.block_arcs;
        let groups_arc = &self.groups_arc;
        let overflow_arc = &self.overflow_arc;
        let (anchor, head) = (self.anchor, self.head);
        self.history.record_with(
            || Snapshot {
                blocks: block_arcs.clone(),
                groups: Arc::clone(groups_arc),
                overflow: Arc::clone(overflow_arc),
                anchor,
                head,
            },
            key,
            now,
        );
    }

    pub(crate) fn apply_blocks_unrecorded(&mut self, new_blocks: Vec<Block>) {
        self.update_block_arcs(&new_blocks);
        self.blocks = new_blocks;
        self.text_rev = self.text_rev.wrapping_add(1);
        self.content_rev = self.content_rev.wrapping_add(1);
    }

    pub(crate) fn restore_snapshot_blocks(&mut self, target: &[Arc<Block>]) {
        let blocks_changed = self.block_arcs.len() != target.len()
            || self
                .block_arcs
                .iter()
                .zip(target)
                .any(|(a, b)| !Arc::ptr_eq(a, b));
        if !blocks_changed {
            return;
        }
        if self.block_arcs.len() == target.len() {
            for (i, (cur_arc, target_arc)) in self.block_arcs.iter().zip(target).enumerate() {
                if !Arc::ptr_eq(cur_arc, target_arc) {
                    self.blocks[i] = (**target_arc).clone();
                }
            }
        } else {
            self.blocks = target.iter().map(|b| (**b).clone()).collect();
        }
        self.block_arcs = target.to_vec();
        self.text_rev = self.text_rev.wrapping_add(1);
    }

    pub(crate) fn update_block_arcs(&mut self, new_blocks: &[Block]) {
        let old_len = self.blocks.len();
        let new_len = new_blocks.len();
        let min_len = old_len.min(new_len);
        let mut prefix = 0;
        while prefix < min_len && self.blocks[prefix] == new_blocks[prefix] {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < (min_len - prefix)
            && self.blocks[old_len - 1 - suffix] == new_blocks[new_len - 1 - suffix]
        {
            suffix += 1;
        }
        let mut next_arcs = Vec::with_capacity(new_len);
        next_arcs.extend(self.block_arcs[..prefix].iter().cloned());
        for block in &new_blocks[prefix..new_len - suffix] {
            next_arcs.push(Arc::new(block.clone()));
        }
        next_arcs.extend(self.block_arcs[old_len - suffix..].iter().cloned());
        self.block_arcs = next_arcs;
    }

    pub(crate) fn commit_single_block(
        &mut self,
        idx: usize,
        new_block: Block,
        caret: Pos,
        key: Option<&str>,
    ) -> bool {
        let same = new_block == self.blocks[idx];
        if !same {
            self.record_history_lazy(key);
            if !self.reviews.is_empty() {
                let texts = (0..self.starts.len()).map(|i| self.line_text(i)).collect();
                self.reviews =
                    review::remap_one_block(&self.reviews, texts, idx, &new_block.text());
            }
            self.blocks[idx] = new_block;
            self.block_arcs[idx] = Arc::new(self.blocks[idx].clone());
            self.doc_rev = self.doc_rev.wrapping_add(1);
            self.text_rev = self.text_rev.wrapping_add(1);
            self.content_rev = self.content_rev.wrapping_add(1);
            self.patch_single_block_text(idx);
        }
        let clamped = self.clamp(caret);
        self.anchor = clamped;
        self.head = clamped;
        !same
    }

    fn patch_single_block_text(&mut self, idx: usize) {
        let start = self.starts[idx];
        let end = self.starts.get(idx + 1).map_or(self.text.len(), |s| s - 1);
        let old_len = end - start;
        let new_text = self.blocks[idx].text();
        let new_len = new_text.len();
        self.text.replace_range(start..end, &new_text);
        if new_len != old_len {
            let delta = new_len as isize - old_len as isize;
            for s in &mut self.starts[idx + 1..] {
                *s = (*s as isize + delta) as usize;
            }
        }
        self.anchor = self.clamp(self.anchor);
        self.head = self.clamp(self.head);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structural_sharing_undo_redo_restores_blocks_marks_alternatives_and_ghost() {
        let mut ed =
            Editor::new("First paragraph here.\nSecond calm line.\nThird plain block.".into());
        ed.set_seed(7);
        ed.set_time_ms(0);

        let snap0 = (
            ed.blocks().to_vec(),
            ed.spans(),
            ed.alternatives(),
            ed.overflow().to_string(),
            ed.encode(),
        );

        // Step 1: bold + italic + link marks on paragraph 0
        ed.set_time_ms(1_000);
        ed.select(0..5);
        assert!(ed.toggle_bold());
        ed.set_time_ms(2_000);
        ed.select(6..15);
        assert!(ed.toggle_italic());
        ed.set_time_ms(3_000);
        ed.select(16..20);
        assert!(ed.set_link(Some("https://example.com")));
        let snap_marks = (ed.blocks().to_vec(), ed.spans(), ed.encode());

        // Step 2: create word alternative (non-undoable singleton) and add variant on paragraph 1
        ed.set_time_ms(4_000);
        let calm = ed.text().find("calm").unwrap();
        ed.select(calm..calm + 4);
        let vid = ed.create_group().unwrap();
        let snap_pre_variant = (ed.blocks().to_vec(), ed.spans(), ed.encode());
        ed.add_variant(&vid, "quiet");
        assert_eq!(ed.alternatives().len(), 1);
        assert_eq!(ed.alternatives()[0].id, vid);
        let snap_alt = (
            ed.blocks().to_vec(),
            ed.spans(),
            ed.alternatives(),
            ed.encode(),
        );

        // Step 3: ghost a word on paragraph 2
        ed.set_time_ms(5_000);
        let plain = ed.text().find("plain").unwrap();
        ed.select(plain..plain + 5);
        assert!(ed.toggle_ghost());
        assert!(ed.spans().iter().any(|s| s.ghost));
        let snap_ghost = (ed.blocks().to_vec(), ed.spans(), ed.encode());

        // Step 4: coalesced single-block typing burst on paragraph 2
        let end = ed.text().len();
        ed.select(end..end);
        ed.set_time_ms(6_000);
        assert!(ed.insert("!"));
        ed.set_time_ms(6_100);
        assert!(ed.insert("?"));
        let snap_typed = (
            ed.blocks().to_vec(),
            ed.spans(),
            ed.alternatives(),
            ed.encode(),
        );

        // Step 5: stash into overflow
        ed.set_time_ms(8_000);
        let third = ed.text().find("Third").unwrap();
        ed.select(third..third + 5);
        assert!(ed.stash_selection());
        assert_eq!(ed.overflow(), "Third");
        let snap_final = (
            ed.blocks().to_vec(),
            ed.spans(),
            ed.alternatives(),
            ed.overflow().to_string(),
            ed.encode(),
        );

        // Verify clone_without_history preserves full doc state while dropping undo stack.
        let light = ed.clone_without_history();
        assert!(!light.can_undo());
        assert_eq!(light.doc_id(), ed.doc_id());
        assert_eq!(light.text_rev(), ed.text_rev());
        assert_eq!(light.content_rev(), ed.content_rev());
        assert_eq!(light.encode(), ed.encode());

        // Undo step-by-step and verify exact restoration at each milestone.
        assert!(ed.undo()); // undo stash
        assert_eq!(
            (
                ed.blocks().to_vec(),
                ed.spans(),
                ed.alternatives(),
                ed.encode()
            ),
            snap_typed
        );
        assert!(ed.overflow().is_empty());

        assert!(ed.undo()); // undo coalesced "!?" burst in one step
        assert_eq!((ed.blocks().to_vec(), ed.spans(), ed.encode()), snap_ghost);

        assert!(ed.undo()); // undo ghost
        assert_eq!(
            (
                ed.blocks().to_vec(),
                ed.spans(),
                ed.alternatives(),
                ed.encode()
            ),
            snap_alt
        );

        assert!(ed.undo()); // undo add_variant
        assert_eq!(
            (ed.blocks().to_vec(), ed.spans(), ed.encode()),
            snap_pre_variant
        );
        assert_eq!(ed.encode(), snap_marks.2);
        assert!(ed.alternatives().is_empty());

        assert!(ed.undo()); // undo link
        assert!(ed.undo()); // undo italic
        assert!(ed.undo()); // undo bold
        assert_eq!(
            (
                ed.blocks().to_vec(),
                ed.spans(),
                ed.alternatives(),
                ed.overflow().to_string(),
                ed.encode()
            ),
            snap0
        );
        assert!(!ed.undo());

        // Redo all the way forward and verify final state matches identically.
        while ed.redo() {}
        assert_eq!(
            (
                ed.blocks().to_vec(),
                ed.spans(),
                ed.alternatives(),
                ed.overflow().to_string(),
                ed.encode()
            ),
            snap_final
        );
    }

    #[test]
    fn mirror_from_matches_a_fresh_clone_after_every_edit() {
        let show = |e: &Editor| {
            let mut e = e.clone();
            e.history = History::default();
            format!("{e:?}")
        };
        let mut ed = Editor::decode("One **bold** line.\n\nTwo.\n\n- item\n\nLast line.");
        ed.set_time_ms(0);
        let mut mirror = Editor::new("An unrelated document".into());
        let edits: [fn(&mut Editor) -> bool; 12] = [
            |e| e.insert("typed"),
            Editor::enter,
            |e| e.insert("two\nlines"),
            Editor::backspace,
            |e| {
                e.select(0..e.text().len() / 2);
                e.toggle_bold()
            },
            |e| e.set_overflow("kept for later".into()),
            Editor::undo,
            Editor::undo,
            Editor::redo,
            |e| {
                e.set_vim(true);
                true
            },
            |e| {
                e.select_all();
                e.cut().is_some()
            },
            Editor::undo,
        ];
        for (i, edit) in edits.iter().enumerate() {
            edit(&mut ed);
            mirror.mirror_from(&ed);
            assert_eq!(show(&mirror), show(&ed.clone_without_history()), "edit {i}");
            assert!(!mirror.can_undo());
        }
    }
}
