//! Alternative group creation, editing, activation, cycling, and multi-scope preservation.

use super::*;

impl Editor {
    fn selection_for_target(&self) -> (Pos, Pos) {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => self.visual_span(),
            _ => self.ordered(),
        }
    }

    /// What the alternatives panel would work on now.
    pub fn target(&self) -> Option<blocks::Target> {
        let (s, e) = self.selection_for_target();
        blocks::resolve_target(&self.blocks, &self.groups, s, e, None)
    }

    /// Location of group `id` (singleton or multi-variant) in block coordinates.
    pub fn group_place(&self, id: &str) -> Option<blocks::GroupPlace> {
        blocks::locate_group(&self.blocks, id)
    }

    /// Byte range of group `id` (singleton or multi-variant) in `text()`.
    pub fn group_range(&self, id: &str) -> Option<Range<usize>> {
        let place = blocks::locate_group(&self.blocks, id)?;
        let start = self.starts[place.block];
        Some((start + place.start)..(start + place.end))
    }

    /// Ctrl+Shift+A: makes the target a group (with the text there as its one version) and
    /// returns its id. A group of one is not saved until it has a second version.
    pub fn create_group(&mut self) -> Option<String> {
        let (s, e) = self.selection_for_target();
        self.create_group_inner(s, e, None)
    }

    /// Creates or resolves an alternative group at the current caret/selection for a specific scope.
    pub fn create_group_with_scope(&mut self, scope: Scope) -> Option<String> {
        let (s, e) = self.selection_for_target();
        self.create_group_inner(s, e, Some(scope))
    }

    /// Creates or resolves an alternative group at `pos` for `scope` (used when cycling tabs
    /// around the anchor spot where the panel opened).
    pub fn create_group_at_with_scope(&mut self, pos: Pos, scope: Scope) -> Option<String> {
        let clamped = self.clamp(pos);
        self.create_group_inner(clamped, clamped, Some(scope))
    }

    /// Creates or resolves an alternative group over an explicit span `(start, end)` for `scope`
    /// (used when returning to a remembered `Phrase` selection from a wider tab).
    pub fn create_group_span_with_scope(
        &mut self,
        start: Pos,
        end: Pos,
        scope: Scope,
    ) -> Option<String> {
        let s = self.clamp(start);
        let e = self.clamp(end);
        self.create_group_inner(s, e, Some(scope))
    }

    fn create_group_inner(
        &mut self,
        start: Pos,
        end: Pos,
        force_scope: Option<Scope>,
    ) -> Option<String> {
        let target = blocks::resolve_target(&self.blocks, &self.groups, start, end, force_scope)?;
        if let Some(vid) = target.vid {
            return Some(vid);
        }
        let made = new_id(&mut || self.rng.next_f64());
        let id = made.clone();
        // Multi-scope layers (`Word` inside `Sentence` inside `Paragraph`) coexist without
        // destroying inner groups, so inspecting a scope is never a destructive undo step.
        self.change(None, false, |d| {
            d.groups.insert(
                id.clone(),
                VariantGroup::new(target.scope, target.text.clone()),
            );
            d.blocks = if target.scope == Scope::Paragraph {
                blocks::set_block_group(&d.blocks, target.block, &id)
            } else {
                blocks::wrap_inline_scope(
                    &d.blocks,
                    target.block,
                    target.start,
                    target.end,
                    &id,
                    target.scope,
                )
            };
        });
        Some(made)
    }

    /// Releases a single-variant group so closing or rescoping the panel leaves no orphan group.
    pub fn release_singleton_group(&mut self, id: &str) -> bool {
        let Some(group) = self.groups.get(id) else {
            return false;
        };
        if group.variants.len() > 1 {
            return false;
        }
        let id_owned = id.to_string();
        self.change(None, false, |d| {
            d.groups.remove(&id_owned);
            d.blocks = blocks::clear_group(&d.blocks, &id_owned);
        });
        true
    }

    fn preserve_inner_runs(blocks: &[Block], groups: &mut Groups, id: &str, old_active: usize) {
        let Some(scope) = groups.get(id).map(|g| g.scope) else {
            return;
        };
        if scope.is_sub_sentence() {
            return;
        }
        let Some(raw_runs) = blocks::extract_group_runs(blocks, id) else {
            return;
        };
        // Strip transient single-variant inner ids so only real multi-variant nested groups are
        // frozen into `saved_runs`.
        let runs: Vec<crate::model::Run> = raw_runs
            .into_iter()
            .map(|r| crate::model::Run {
                vid: r.vid.filter(|v| groups.multi(Some(v.as_str()))),
                sentence_vid: r
                    .sentence_vid
                    .filter(|v| v == id || groups.multi(Some(v.as_str()))),
                ..r
            })
            .collect();
        let has_nested = match scope {
            Scope::Paragraph => runs.iter().any(crate::model::Run::any_vid),
            Scope::Sentence => runs.iter().any(|r| r.vid.is_some()),
            Scope::Word | Scope::Phrase => false,
        };
        if let Some(group) = groups.get_mut(id) {
            if has_nested {
                group.save_runs(old_active, runs);
            } else {
                group.clear_saved_runs(old_active);
            }
        }
    }

    /// Edits the text of version `index` in group `id` live; if it's active, updates the page.
    pub fn edit_variant(&mut self, id: &str, index: usize, text: &str) -> bool {
        let value = crate::chars::trim(text);
        if value.is_empty() {
            return false;
        }
        let Some(group) = self.groups.get(id) else {
            return false;
        };
        if index >= group.variants.len() || group.variants[index] == value {
            return false;
        }
        if group
            .variants
            .iter()
            .enumerate()
            .any(|(i, other)| i != index && other == value)
        {
            return false;
        }
        let is_active = group.active == index;
        let scope = group.scope;
        let agree = scope.is_sub_sentence();
        let key = format!("edit:{id}:{index}");
        let value_owned = value.to_string();
        self.change(Some(&key), true, |d| {
            if let Some(g) = d.groups.get_mut(id) {
                g.set_text(index, &value_owned);
            }
            if is_active {
                d.blocks = blocks::show_variant_with_runs(
                    &d.blocks,
                    id,
                    Some(scope),
                    &value_owned,
                    agree,
                    None,
                )
                .0;
            }
        });
        true
    }

    /// Adds a version to group `id` and shows it. Returns its index, or None when the text is
    /// empty or already a version.
    pub fn add_variant(&mut self, id: &str, text: &str) -> Option<usize> {
        self.add_variant_with(id, text, false, true)
    }

    /// `add_variant` with control over the AI flag and whether the new version shows.
    pub fn add_variant_with(
        &mut self,
        id: &str,
        text: &str,
        ai: bool,
        show: bool,
    ) -> Option<usize> {
        let group = self.groups.get(id)?;
        let count = group.variants.len();
        let mut index = None;
        let key = format!("edit:{id}:{count}");
        self.change(Some(&key), true, |d| {
            let old_active = match d.groups.get(id) {
                Some(g) => g.active,
                None => return,
            };
            index = d.groups.get_mut(id).and_then(|g| g.add(text, ai));
            let Some(i) = index else { return };
            if !show {
                return;
            }
            Self::preserve_inner_runs(&d.blocks, &mut d.groups, id, old_active);
            let Some(grown) = d.groups.get_mut(id) else {
                return;
            };
            grown.set_active(i);
            let shown = grown.variants[i].clone();
            let scope = grown.scope;
            let agree = scope.is_sub_sentence();
            d.blocks =
                blocks::show_variant_with_runs(&d.blocks, id, Some(scope), &shown, agree, None).0;
        });
        index
    }

    /// Removes version `index` of group `id` (never the last one).
    pub fn remove_variant(&mut self, id: &str, index: usize) -> Option<String> {
        let group = self.groups.get(id)?;
        if group.variants.len() < 2 || index >= group.variants.len() {
            return None;
        }
        let showing = index == group.active;
        let mut removed = None;
        self.change(None, true, |d| {
            let Some(kept) = d.groups.get_mut(id) else {
                return;
            };
            removed = kept.remove(index);
            if showing {
                let shown = kept.shown().to_string();
                let scope = kept.scope;
                let agree = scope.is_sub_sentence();
                let restored = kept.saved_runs_for(kept.active, &shown).map(Vec::from);
                d.blocks = blocks::show_variant_with_runs(
                    &d.blocks,
                    id,
                    Some(scope),
                    &shown,
                    agree,
                    restored.as_deref(),
                )
                .0;
            }
        });
        removed
    }

    /// Shows version `index` of group `id`. Like the original, which version shows is the
    /// document's state rather than an edit, so this is an undo step only when the swap would
    /// lose ghost text.
    pub fn activate(&mut self, id: &str, index: usize) -> bool {
        self.activate_cycle(id, index).is_some()
    }

    /// Like [`Editor::activate`], returning the transitioned `(vid, from, to)` variants when
    /// the active version actually changed.
    pub fn activate_cycle(&mut self, id: &str, index: usize) -> Option<CycleEvent> {
        let group = self.groups.get(id)?;
        if index >= group.variants.len() || index == group.active {
            return None;
        }
        let from = group.variants[group.active].clone();
        let to = group.variants[index].clone();
        let scope = group.scope;
        let agree = scope.is_sub_sentence();
        let was = blocks::locate_group(&self.blocks, id)?;
        let length = self.blocks[was.block].len();
        let loses = self.blocks[was.block]
            .runs
            .iter()
            .any(|r| r.ghost && (was.whole || r.has_vid(id)));
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, loses, |d| {
            let mut restored: Option<Vec<crate::model::Run>> = None;
            if let Some(old_active) = d.groups.get(id).map(|g| g.active) {
                Self::preserve_inner_runs(&d.blocks, &mut d.groups, id, old_active);
                if let Some(g) = d.groups.get_mut(id) {
                    g.set_active(index);
                    restored = g.saved_runs_for(index, &to).map(Vec::from);
                }
            }
            let (shown, end) = blocks::show_variant_with_runs(
                &d.blocks,
                id,
                Some(scope),
                &to,
                agree,
                restored.as_deref(),
            );
            let grew = shown[was.block].len() as isize - length as isize;
            d.blocks = shown;
            if let Some(end) = end {
                d.selection = Some((
                    blocks::carry_caret(anchor, was, end, grew),
                    blocks::carry_caret(head, was, end, grew),
                ));
            }
        });
        Some(CycleEvent {
            vid: id.to_string(),
            from,
            to,
        })
    }

    /// Ctrl+N / Ctrl+P: shows the next (`delta` > 0) or previous version of the group at the
    /// caret or picked out by the selection, wrapping around. A caret moves to the end of the
    /// new text (to its start in Vim normal mode); a selection selects the new text.
    pub fn cycle(&mut self, delta: i32) -> bool {
        self.last_cycle = None;
        let Some(vid) = self.stepped_group() else {
            return false;
        };
        let Some(group) = self.groups.get(&vid) else {
            return false;
        };
        let count = group.variants.len() as i64;
        if count < 2 {
            return false;
        }
        let index = (group.active as i64 + delta as i64).rem_euclid(count) as usize;
        let selected = self.mode_has_selection();
        let Some(ev) = self.activate_cycle(&vid, index) else {
            return false;
        };
        self.last_cycle = Some(ev);
        let Some(place) = blocks::locate_group(&self.blocks, &vid) else {
            return true;
        };
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                let text = self.blocks[place.block].text();
                let last = vim::prev_grapheme_offset(&text, place.end, 1).max(place.start);
                self.mode = VimMode::Visual;
                self.vim = VimState {
                    anchor: Pos::new(place.block, place.start),
                    cursor: Pos::new(place.block, last),
                    ..VimState::default()
                };
                self.paint_visual();
            }
            VimMode::Normal => {
                let at = Pos::new(place.block, place.start);
                self.anchor = at;
                self.head = at;
            }
            _ if selected => {
                self.anchor = Pos::new(place.block, place.start);
                self.head = Pos::new(place.block, place.end);
            }
            _ => {}
        }
        true
    }

    fn mode_has_selection(&self) -> bool {
        self.anchor != self.head
    }

    fn stepped_group(&self) -> Option<String> {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                let (s, e) = self.visual_span();
                blocks::group_for_selection(
                    &self.blocks,
                    &self.groups,
                    s,
                    e,
                    Some(vim::clamp_normal(&self.blocks, self.vim.cursor)),
                )
            }
            VimMode::Normal => {
                blocks::group_at_caret_filtered(&self.blocks, &self.groups, self.head, true, true)
            }
            _ => {
                let (s, e) = self.ordered();
                if s == e {
                    blocks::group_at_caret_filtered(&self.blocks, &self.groups, s, false, true)
                } else {
                    blocks::group_for_selection(&self.blocks, &self.groups, s, e, None)
                }
            }
        }
    }
}
