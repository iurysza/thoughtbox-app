//! Window side-effect services: prefs sync, workspace sync, Lab scanning/apply,
//! disk open/save, AI alternatives, Overflow stash/use, and Review mutations.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use editor::VimMode;
use gpui::*;

/// Trailing debounce delay before encoding & writing `.draft` off the UI thread.
pub(crate) const DRAFT_DEBOUNCE: Duration = Duration::from_millis(350);

use crate::control::review::{ReviewItem, Status as ReviewStatus};
use crate::state::{ActiveOverlay, FocusTarget, RightDrawer, UiEffect, take_overflow_selection};
use crate::ui::overlay::Kind;
use crate::ui::{AlternativesProps, DrawerVisibility, OverflowProps, ReviewProps};
use crate::{AppWindow, ai_client, chrome, open_document_window, prefs, sound, studio};

impl AppWindow {
    pub(crate) fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }

    pub(crate) fn play_cycle_tick(&mut self, from: String, to: &str) {
        let tone = self.tone.change(from, &to.to_string(), Self::now_ms());
        self.app.effects.play_cycle(&self.prefs, &self.sound, tone);
    }

    pub(crate) fn play_typing_key(&self) {
        self.app.effects.play_typing(&self.prefs, &self.sound);
    }

    pub(crate) fn ai_client(&self) -> ai_client::AiClient {
        let cfg = crate::ui::settings::ai_config(&self.prefs);
        self.app.effects.ai_client(&cfg)
    }

    pub(crate) fn current_focus_target(&self, w: &Window, cx: &App) -> FocusTarget {
        if self.palette_field.read(cx).focus_handle().is_focused(w) {
            FocusTarget::PaletteField
        } else if self.link_field.read(cx).focus_handle().is_focused(w) {
            FocusTarget::LinkField
        } else if self.alternatives_panel.read(cx).is_focused(w, cx) {
            match &self.ui.left_drawer {
                Some(alt) => FocusTarget::AlternativesRow(alt.focused_row),
                None => FocusTarget::Editor,
            }
        } else if self.overflow_panel.read(cx).is_focused(w, cx) {
            FocusTarget::OverflowField
        } else if self.lab_menu_view.read(cx).is_focused(w) {
            FocusTarget::LabMenu
        } else if self.lab_card_view.read(cx).is_focused(w) {
            FocusTarget::LabCard
        } else if self.editor.read(cx).is_focused(w) {
            FocusTarget::Editor
        } else {
            FocusTarget::OverlayCard
        }
    }

    pub(crate) fn apply_effects(
        &mut self,
        effects: Vec<UiEffect>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut focus_targets = Vec::new();
        for fx in effects {
            match fx {
                UiEffect::ReleaseSingletonGroup(vid) => {
                    self.editor.update(cx, |ed, cx| {
                        if ed.doc_mut().release_singleton_group(&vid) {
                            cx.notify();
                        }
                    });
                }
                UiEffect::Focus(target) => focus_targets.push(target),
            }
        }
        // Push updated sidebar props BEFORE syncing field text so `AlternativesPanel::sync_props`
        // clears any previous group's `draft_buffer` on `vid` change instead of leaking it into
        // the newly targeted scope's empty draft row.
        self.sync_sidebar_props(cx);
        for target in focus_targets {
            match target {
                FocusTarget::Editor => {
                    self.editor.update(cx, |ed, cx| ed.focus(w, cx));
                }
                FocusTarget::PaletteField => {
                    self.palette_field.update(cx, |f, cx| f.focus_end(w, cx));
                }
                FocusTarget::LinkField => {
                    self.link_field.update(cx, |f, cx| f.focus_end(w, cx));
                }
                FocusTarget::OverlayCard => self.settings_focus.focus(w, cx),
                FocusTarget::AlternativesRow(row) => {
                    if let Some(prev) = self.overlay_return_focus.take()
                        && Kind::from_state(&self.ui.overlay).is_none()
                    {
                        prev.focus(w, cx);
                        continue;
                    }
                    if let Some(alt) = self.ui.active_alternatives_mut() {
                        alt.focused_row = row;
                    }
                    self.sync_alt_field_text(cx);
                    self.alternatives_panel
                        .update(cx, |p, cx| p.focus_field(w, cx));
                }
                FocusTarget::OverflowField => {
                    if let Some(prev) = self.overlay_return_focus.take()
                        && Kind::from_state(&self.ui.overlay).is_none()
                    {
                        prev.focus(w, cx);
                        continue;
                    }
                    self.overflow_panel.update(cx, |p, cx| p.focus_field(w, cx));
                }
                FocusTarget::LabMenu => {
                    self.lab_menu_view.update(cx, |v, cx| v.focus(w, cx));
                }
                FocusTarget::LabCard => {
                    self.lab_card_view
                        .update(cx, |v, cx| v.focus_handle(cx).focus(w, cx));
                }
            }
        }
        self.sync_overlay(w, cx);
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn sync_alternatives_after_history(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(vid) = self.ui.active_alternatives().map(|a| a.vid.clone()) else {
            self.sync_sidebar_props(cx);
            return;
        };
        let group_state = self
            .editor
            .read(cx)
            .doc()
            .groups()
            .get(&vid)
            .map(|g| (g.variants.len(), g.active));
        match group_state {
            None => {
                let fx = self.ui.close_alternatives();
                self.apply_effects(fx, w, cx);
            }
            Some((variant_count, active)) => {
                if let Some(alt) = self.ui.active_alternatives_mut() {
                    if variant_count <= 1 {
                        alt.has_draft = true;
                        alt.focused_row = variant_count;
                    } else {
                        let max_row = variant_count
                            .saturating_add(usize::from(alt.has_draft))
                            .saturating_sub(1);
                        if alt.focused_row > max_row {
                            alt.focused_row = active.min(max_row);
                        }
                    }
                }
                self.sync_alt_spot(cx);
                self.sync_sidebar_props(cx);
                self.sync_alt_field_text(cx);
            }
        }
    }

    pub(crate) fn sync_alt_spot(&mut self, cx: &App) {
        let Some(alt) = self.ui.active_alternatives() else {
            return;
        };
        let vid = alt.vid.clone();
        let current_spot = alt.spot;
        let (is_word, place) = {
            let ed = self.editor.read(cx);
            let doc = ed.doc();
            let is_word = doc
                .groups()
                .get(&vid)
                .is_some_and(|g| g.scope == editor::Scope::Word);
            (is_word, doc.group_place(&vid))
        };
        // Only adjust `spot` for Word-scope edits (e.g. `agree_article` shifting "a " -> "an "
        // before the word). Sentence/Paragraph edits may temporarily shrink the block below the
        // anchored word offset; keeping `spot` intact lets returning to variant 0 re-target the
        // original inner word.
        if is_word && let Some(place) = place {
            let needs_snap = match current_spot {
                None => true,
                Some(s) => s.block != place.block || s.offset < place.start || s.offset > place.end,
            };
            if needs_snap && let Some(alt) = self.ui.active_alternatives_mut() {
                alt.spot = Some(editor::Pos::new(place.block, place.start));
            }
        }
    }

    pub(crate) fn sync_alt_field_text(&mut self, cx: &mut App) {
        let text = if let Some(alt) = self.ui.active_alternatives() {
            let vid = alt.vid.clone();
            let row = alt.focused_row;
            let variant = self
                .editor
                .read(cx)
                .doc()
                .groups()
                .get(&vid)
                .and_then(|g| g.variants.get(row))
                .cloned();
            match variant {
                Some(t) => t,
                None => self.alternatives_panel.read(cx).draft_buffer().to_string(),
            }
        } else {
            String::new()
        };
        self.alternatives_panel
            .update(cx, |p, cx| p.set_field_text(text, cx));
    }

    pub(crate) fn sync_sidebar_props(&mut self, cx: &mut App) {
        self.tooltip
            .set_right_drawer_open(self.ui.right_drawer != RightDrawer::None && !self.ui.read);
        let now = cx.background_executor().now();
        let alt_want_open = self.ui.left_drawer.is_some() && !self.ui.read;
        let alt_active = alt_want_open || {
            let p = self.alternatives_panel.read(cx);
            p.is_visible(now) || p.is_animating(now)
        };
        let ovf_want_open = self.ui.right_drawer == RightDrawer::Overflow && !self.ui.read;
        let ovf_active = ovf_want_open || {
            let p = self.overflow_panel.read(cx);
            p.is_visible(now) || p.is_animating(now)
        };
        let rev_want_open = self.ui.right_drawer == RightDrawer::Review && !self.ui.read;
        let rev_active = rev_want_open || {
            let p = self.review_panel.read(cx);
            p.is_visible(now) || p.is_animating(now)
        };
        if !alt_active && !ovf_active && !rev_active {
            return;
        }

        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        let is_smoke = self.app.is_smoke;
        let (alt_props, overflow_text, review_data) = {
            let ed = self.editor.read(cx);
            let doc = ed.doc();
            let alt_props = alt_active.then(|| match &self.ui.left_drawer {
                Some(alt) if !self.ui.read => {
                    let group = doc.groups().get(&alt.vid);
                    let variants = group.map(|g| g.variants.clone()).unwrap_or_default();
                    let ai_flags = group
                        .map(|g| (0..g.variants.len()).map(|i| g.is_ai(i)).collect())
                        .unwrap_or_default();
                    let active_variant = group.map_or(0, |g| g.active);
                    let scope = group.map(|g| g.scope);
                    AlternativesProps {
                        visibility: DrawerVisibility::Open,
                        is_smoke,
                        prefs: self.prefs.clone(),
                        palette,
                        vid: Some(alt.vid.clone()),
                        scope,
                        variants,
                        ai_flags,
                        active_variant,
                        focused_row: alt.focused_row,
                        has_draft: alt.has_draft,
                        asking: alt.is_asking(),
                        status_message: alt.status_message.clone(),
                    }
                }
                _ => AlternativesProps {
                    visibility: DrawerVisibility::Closed,
                    is_smoke,
                    prefs: self.prefs.clone(),
                    palette,
                    ..AlternativesProps::default()
                },
            });
            let overflow_text = ovf_active.then(|| doc.overflow().to_string());
            let review_data = rev_active.then(|| {
                // `web/src/features/review.ts:344`: 1-based non-blank paragraph ordinal per raw block.
                let lines = doc.lines();
                let mut ordinal = 0usize;
                let para_map: Vec<usize> = lines
                    .iter()
                    .map(|l| {
                        if l.kind != editor::LineKind::Blank {
                            ordinal += 1;
                        }
                        ordinal.max(1)
                    })
                    .collect();
                let mut apply_guards = std::collections::HashMap::new();
                let full_text = doc.text();
                for item in &self.cached_reviews {
                    if item.status != ReviewStatus::Open
                        || item.kind != crate::control::review::Kind::Suggestion
                    {
                        continue;
                    }
                    if let Some(a) = &item.anchor {
                        if a.detached {
                            apply_guards.insert(
                                item.id.clone(),
                                "Quote detached after the paragraph changed".to_string(),
                            );
                        } else if let Some(line) = lines.get(a.block) {
                            if !a.quote.is_empty()
                                && !full_text[line.range.clone()].contains(&a.quote)
                            {
                                apply_guards.insert(
                                    item.id.clone(),
                                    "Quote no longer matches this paragraph".to_string(),
                                );
                            }
                        } else {
                            apply_guards.insert(
                                item.id.clone(),
                                "Target paragraph no longer exists".to_string(),
                            );
                        }
                    }
                }
                (para_map, apply_guards)
            });
            (alt_props, overflow_text, review_data)
        };
        if let Some(alt_props) = alt_props {
            self.alternatives_panel
                .update(cx, |p, cx| p.sync_props(alt_props, cx));
        }
        if let Some(text) = overflow_text {
            let overflow_props = OverflowProps {
                visibility: DrawerVisibility::from_open(ovf_want_open),
                is_smoke,
                prefs: self.prefs.clone(),
                palette,
                text,
            };
            self.overflow_panel
                .update(cx, |p, cx| p.sync_props(overflow_props, cx));
        }
        if let Some((para_map, apply_guards)) = review_data {
            let review_props = ReviewProps {
                visibility: DrawerVisibility::from_open(rev_want_open),
                is_smoke,
                prefs: self.prefs.clone(),
                palette,
                reviews: self.cached_reviews.clone(),
                active_id: self.cached_active_review.clone(),
                para_map,
                apply_guards,
            };
            self.review_panel
                .update(cx, |p, cx| p.sync_props(review_props, cx));
        }
    }

    pub(crate) fn sync_overlay(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let next = Kind::from_state(&self.ui.overlay);
        if next == self.overlay_kind {
            return;
        }
        if self.overlay_kind.is_none() {
            self.overlay_return_focus = w.focused(cx);
        }
        self.overlay_motion.change(
            self.overlay_kind,
            next,
            cx.background_executor().now(),
            self.app.is_smoke,
        );
        self.overlay_kind = next;
        let handle = match next {
            Some(Kind::Palette) => self.palette_field.read(cx).focus_handle(),
            Some(Kind::Link) => self.link_field.read(cx).focus_handle(),
            Some(Kind::Shortcuts) => self.shortcuts_view.read(cx).frame.focus.clone(),
            Some(Kind::LabGuide) => self.lab_guide_view.read(cx).frame.focus.clone(),
            Some(Kind::Source) => self.export_view.read(cx).frame.focus.clone(),
            Some(Kind::Share) => self.share_view.read(cx).frame.focus.clone(),
            // Context-menu keys are routed in window capture so the remainder of the
            // same key event still reaches the editor when dismissing the menu.
            Some(Kind::Context) => return,
            None => {
                self.overlay_return_focus = None;
                return;
            }
        };
        handle.focus(w, cx);
    }

    pub(crate) fn apply_shared_prefs(&mut self, next: &prefs::Prefs, cx: &mut Context<Self>) {
        let vim_changed = self.prefs.vim_mode != next.vim_mode;
        let highlight_changed = self.prefs.highlight_current_line != next.highlight_current_line;
        let blink_changed = self.prefs.blink_caret != next.blink_caret;
        let prev_bed = self.prefs.scan_sound.resolve(self.prefs.scan_style);
        let next_bed = next.scan_sound.resolve(next.scan_style);
        let was_sound = self.prefs.sound;
        self.prefs = next.clone();
        self.app
            .effects
            .sync_sound_enabled(&mut self.sound, next.sound);
        if matches!(self.ui.lab, crate::state::LabPhase::Reading { .. })
            && (prev_bed != next_bed || was_sound != next.sound)
        {
            if !next.sound || next_bed.is_none() {
                self.app.effects.stop_scan_bed(&self.sound);
            } else {
                self.app.effects.start_scan_bed(&self.prefs, &self.sound);
            }
        }
        let now = cx.background_executor().now();
        self.linkedin.sync_enabled(next.linkedin_joke, now);
        if vim_changed || highlight_changed || blink_changed {
            self.editor.update(cx, |ed, cx| {
                if vim_changed {
                    ed.doc_mut().set_vim(next.vim_mode);
                }
                if blink_changed {
                    ed.reset_caret_blink(now);
                }
                cx.notify();
            });
        }
        self.style_fields(cx);
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn style_fields(&mut self, cx: &mut Context<Self>) {
        let palette = chrome::palette_from_theme(self.prefs.current_theme());
        let scale = self.prefs.ui_scale.max(0.5);
        let blink_caret = self.prefs.blink_caret;
        self.palette_field.update(cx, |f, cx| {
            f.set_blink_caret(blink_caret, cx);
            f.apply_palette(
                &palette,
                chrome::MONO_FONT,
                14.0 * scale,
                22.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
        });
        self.link_field.update(cx, |f, cx| {
            f.set_blink_caret(blink_caret, cx);
            f.apply_palette(
                &palette,
                chrome::MONO_FONT,
                12.5 * scale,
                20.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
        });
    }

    pub(crate) fn commit_prefs(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let updated = self.prefs.clone();
        self.apply_shared_prefs(&updated, cx);
        self.app.sync_all_windows(cx.entity_id(), &updated, cx);
    }

    /// Persists `read_mode` whenever a user action flips Read Mode (`web/src/main.ts:49,103`).
    pub(crate) fn sync_read_pref(
        &mut self,
        was_read: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ui.read != was_read && self.prefs.read_mode != self.ui.read {
            self.prefs.read_mode = self.ui.read;
            self.commit_prefs(w, cx);
        }
    }

    /// Opens the editor context menu at `position` (`web/src/features/contextmenu.ts:122-135`),
    /// activating an unfocused live window so arrow/Return/Esc navigation reaches the menu.
    pub(crate) fn open_context_menu_at(
        &mut self,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ui.read {
            return;
        }
        if self.app.is_live() && !w.is_window_active() {
            cx.activate(true);
            w.activate_window();
        }
        let cur_focus = self.current_focus_target(w, cx);
        // `web/src/features/contextmenu.ts:47-60`, `doc/ghost.ts:32-66`, `doc/overflow.ts:27-47`.
        let (target_label, has_target, is_ghosted, can_ghost, can_stash) =
            self.editor.read_with(cx, |ed, _| {
                let doc = ed.doc();
                let sel = doc.selection();
                let has_sel = !sel.is_empty();
                let i = sel.start;
                let ghost = doc.ghost_will_revive();
                let target = doc.target();
                let non_blank_block = doc.lines().into_iter().any(|l| {
                    l.range.start <= i
                        && i <= l.range.end
                        && doc.text()[l.range.clone()]
                            .chars()
                            .any(|c| !c.is_whitespace())
                });
                let sel_non_ws =
                    has_sel && doc.text()[sel.clone()].chars().any(|c| !c.is_whitespace());
                // Multi-word/ranged selections use generic " for selection" (`target_label: None`).
                let label = if has_sel {
                    None
                } else {
                    target.as_ref().map(|t| t.text.clone())
                };
                (
                    label,
                    target.is_some(),
                    ghost == Some(true),
                    ghost.is_some(),
                    sel_non_ws || (!has_sel && non_blank_block),
                )
            });
        let menu = crate::state::ContextMenuState {
            x: f32::from(position.x),
            y: f32::from(position.y),
            target_label,
            has_target,
            is_ghosted,
            can_ghost,
            can_stash,
        };
        let enabled = [has_target, has_target, can_ghost, can_stash];
        let selected = enabled.iter().position(|&e| e).unwrap_or(0);
        let fx = self
            .ui
            .open_overlay(ActiveOverlay::ContextMenu { menu, selected }, cur_focus);
        self.apply_effects(fx, w, cx);
    }

    pub(crate) fn sync_workspace(&self, cx: &App) {
        let ed = self.editor.read(cx);
        let doc = ed.doc();
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.sync_from_editor(doc);
            win.ui.read = self.ui.read;
            win.ui.alternates = self.ui.alternates_on;
            win.ui.panel = self.ui.left_drawer.is_some();
            win.ui.overflow = self.ui.right_drawer == RightDrawer::Overflow;
            win.ui.review = self.ui.right_drawer == RightDrawer::Review;
            win.ui.lab = self.ui.lab.is_open();
            win.ui.source = matches!(self.ui.overlay, ActiveOverlay::Source(_));
            win.ui.vim = doc.vim_mode() != VimMode::Off;
        }
    }

    pub(crate) fn pull_workspace_reviews(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<ReviewItem>, Option<String>) {
        let pulled = self.app.workspace.lock().ok().and_then(|ws| {
            ws.window(&self.window_id)
                .map(|win| (win.ui.review, win.reviews.clone(), win.active_id.clone()))
        });
        if let Some((want_review, reviews, active)) = pulled {
            let mut changed = reviews != self.cached_reviews || active != self.cached_active_review;
            if want_review && self.ui.right_drawer != RightDrawer::Review {
                self.ui.read = false;
                self.ui.right_drawer = RightDrawer::Review;
                changed = true;
            }
            self.editor.update(cx, |ed, _| {
                if reviews != ed.doc().reviews() {
                    ed.doc_mut().set_reviews(reviews.clone());
                }
            });
            self.cached_reviews = reviews.clone();
            self.cached_active_review = active.clone();
            if changed {
                self.sync_sidebar_props(cx);
            }
            return (reviews, active);
        }
        (
            self.cached_reviews.clone(),
            self.cached_active_review.clone(),
        )
    }

    pub(crate) fn schedule_draft(&mut self, cx: &mut Context<Self>) {
        let Some(storage) = &self.storage else {
            return;
        };
        storage.invalidate_inflight_draft();
        self.draft_pending = true;
        let delay = self.draft_delay;
        let bg = cx.background_executor().clone();
        self.draft_task = Some(cx.spawn(async move |this, cx| {
            bg.timer(delay).await;
            let work = match this.update(cx, |win, cx| {
                if !win.draft_pending {
                    return None;
                }
                let target = win.storage.as_ref()?.draft_target();
                let doc = win.editor.read(cx).doc().clone_without_history();
                Some((doc, target))
            }) {
                Ok(work) => work,
                Err(err) => {
                    eprintln!("thoughtbox: debounced draft skipped (window closed): {err}");
                    return;
                }
            };
            let Some((doc, target)) = work else {
                return;
            };
            let target_bg = target.clone();
            let result = bg
                .spawn(async move {
                    if !target_bg.is_current() {
                        return Ok(false);
                    }
                    let encoded = doc.encode();
                    target_bg.write_draft_if_current(&encoded)
                })
                .await;
            if let Err(err) = this.update(cx, |win, cx| match result {
                Ok(true) => {
                    if target.is_current() {
                        win.draft_pending = false;
                    }
                }
                Ok(false) => {}
                Err(err) => {
                    win.message = format!("Draft failed: {err}");
                    cx.notify();
                }
            }) {
                eprintln!("thoughtbox: debounced draft completion skipped: {err}");
            }
        }));
    }

    /// Synchronously flushes any pending debounced draft to disk so Save, Save As,
    /// Open, New, Window close, and App quit never lose unsaved edits.
    pub(crate) fn flush_pending_draft(&mut self, cx: &App) {
        self.draft_task = None;
        if !self.draft_pending {
            return;
        }
        self.draft_pending = false;
        let Some(storage) = &mut self.storage else {
            return;
        };
        let encoded = self.editor.read(cx).doc().encode();
        if let Err(err) = storage.draft(&encoded) {
            self.message = format!("Draft failed: {err}");
        }
    }

    pub(crate) fn after_edit(&mut self, cx: &mut Context<Self>) {
        let _ = self.pull_workspace_reviews(cx);
        self.sync_sidebar_props(cx);
        self.schedule_draft(cx);
        self.lab_after_edit(cx);
        self.sync_lab_views(cx);
        self.sync_workspace(cx);
    }

    pub(crate) fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.pull_workspace_reviews(cx);
        let needs_save_as = match &self.storage {
            Some(storage) => storage.path().is_none(),
            None => return,
        };
        if needs_save_as {
            self.flush_pending_draft(cx);
            self.save_as_dialog(w, cx);
            return;
        }
        self.draft_task = None;
        self.draft_pending = false;
        let encoded = self.editor.read(cx).doc().encode();
        if let Some(storage) = &mut self.storage {
            self.message = match storage.save(&encoded) {
                Ok(()) => "Saved".into(),
                Err(err) => err.to_string(),
            };
        }
    }

    pub(crate) fn save_as_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.flush_pending_draft(cx);
        let existing_path = self
            .storage
            .as_ref()
            .and_then(crate::storage::Storage::path);
        let dir = existing_path
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
                PathBuf::from(home).join("Documents")
            });
        let suggested = existing_path
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.md".to_string());
        if !self.app.effects.allow_prompt_save() {
            return;
        }
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(w, async move |this, cx| {
            let Some(dest) = rx.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            if let Err(err) = this.update(cx, |win, cx| {
                let _ = win.pull_workspace_reviews(cx);
                win.draft_task = None;
                win.draft_pending = false;
                let encoded = win.editor.read(cx).doc().encode();
                if let Some(storage) = &mut win.storage {
                    win.message = match storage.save_as(dest.clone(), &encoded) {
                        Ok(()) => {
                            if let Ok(mut ws) = win.app.workspace.lock()
                                && let Some(w_state) = ws.window_mut(&win.window_id)
                            {
                                w_state.path = Some(dest);
                            }
                            "Saved".into()
                        }
                        Err(err) => err.to_string(),
                    };
                }
                cx.notify();
            }) {
                eprintln!("thoughtbox: save_as window closed: {err}");
            }
        })
        .detach();
    }

    pub(crate) fn open_file_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.flush_pending_draft(cx);
        if !self.app.effects.allow_prompt_open() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
            extensions: Some(vec!["md".into(), "markdown".into(), "txt".into()]),
        });
        let app = self.app.clone();
        cx.spawn_in(w, async move |_this, cx| {
            let Some(paths) = rx.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            if let Err(err) = cx.update(|_w, cx| {
                open_document_window(app, Some(path), false, cx);
            }) {
                eprintln!("thoughtbox: open_file_dialog window closed: {err}");
            }
        })
        .detach();
    }

    pub(crate) fn add_ai_alternatives(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // Refuse `Ctrl+Shift+G` on multi-block Vim Visual selections (`alternatives.ts`).
        let multi_block_visual = self.editor.read_with(cx, |ed, _| {
            matches!(ed.doc().vim_mode(), VimMode::Visual | VimMode::VisualLine)
                && ed.doc().selection_spans_multiple_blocks()
        });
        if multi_block_visual {
            return;
        }
        // Immediately open (or retarget) the Alternatives sidebar BEFORE spawning the LLM call
        // so the user sees the drawer slide in and the animated `??` indicator right away.
        let panel_focused = self.alternatives_panel.read(cx).is_focused(w, cx);
        let current_vid = self.ui.active_alternatives().map(|a| a.vid.clone());
        let reuse_existing = match &current_vid {
            Some(vid) => {
                let exists = self.editor.read(cx).doc().groups().get(vid).is_some();
                if !exists {
                    false
                } else if panel_focused {
                    true
                } else {
                    self.editor.read_with(cx, |ed, _| match ed.doc().target() {
                        None => true,
                        Some(t) => t.vid.as_deref() == Some(vid.as_str()),
                    })
                }
            }
            None => false,
        };

        let target_vid = if reuse_existing {
            self.editor.update(cx, |ed, _| {
                ed.doc_mut().exit_vim_visual();
            });
            current_vid
        } else {
            let created = self.editor.update(cx, |ed, cx| {
                let id = ed.doc_mut().create_group()?;
                let (scope, single, active) = ed
                    .doc()
                    .groups()
                    .get(&id)
                    .map_or((editor::Scope::Word, true, 0), |g| {
                        (g.scope, g.variants.len() == 1, g.active)
                    });
                let spot = ed
                    .doc()
                    .group_place(&id)
                    .map(|p| editor::Pos::new(p.block, p.start));
                ed.doc_mut().exit_vim_visual();
                ed.sync_list_len();
                cx.notify();
                Some((id, scope, single, active, spot))
            });
            let Some((vid, scope, single, active, spot)) = created else {
                return;
            };
            let fx = self
                .ui
                .open_alternatives_at(vid.clone(), single, active, spot);
            if let Some(alt) = self.ui.active_alternatives_mut() {
                alt.set_scope_vid(scope, vid.clone());
            }
            self.apply_effects(fx, w, cx);
            Some(vid)
        };

        let Some(vid) = target_vid else {
            return;
        };

        let (text, sel, target_phrase, variant_count) = self.editor.read_with(cx, |ed, _| {
            let doc = ed.doc();
            let text = doc.text().to_string();
            let sel = doc.selection();
            let group = doc.groups().get(&vid);
            let variant_count = group.map_or(0, |g| g.variants.len());
            let phrase = group
                .and_then(|g| g.variants.get(g.active).cloned())
                .or_else(|| doc.target().map(|t| t.text))
                .unwrap_or_else(|| text[sel.clone()].to_string());
            (text, sel, phrase, variant_count)
        });

        if let Some(alt) = self.ui.active_alternatives_mut() {
            alt.set_asking();
            alt.focused_row = variant_count;
        }
        self.alternatives_panel.update(cx, |p, cx| {
            p.clear_draft_buffer();
            p.set_field_text("", cx);
        });
        self.sync_sidebar_props(cx);
        self.sync_workspace(cx);
        cx.notify();

        if self.app.effects.intercept_ai_request(&target_phrase) {
            // In hermetic windows the outside request is recorded and the panel remains in
            // `AltPanelPhase::AskingAi` until synthetic suggestions are delivered.
            return;
        }

        let client = self.ai_client();
        let bg_task = cx.background_executor().spawn(async move {
            match client.alternatives(&text, sel.clone()) {
                Ok(res) => res.suggestions,
                Err(_) => studio::scoped_suggestions(&text, "alternatives", sel),
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let alts = bg_task.await;
            if let Err(err) = this.update_in(cx, |win, w, cx| {
                // Ignore stale results if the user closed or retargeted the sidebar while waiting.
                let still_asking_same = win
                    .ui
                    .active_alternatives()
                    .is_some_and(|a| a.vid == vid && a.is_asking());
                if !still_asking_same {
                    return;
                }
                if alts.is_empty() {
                    if let Some(alt) = win.ui.active_alternatives_mut() {
                        alt.finish_asking(Some("No AI alternatives for selection".into()));
                    }
                    win.message = "No AI alternatives for selection".into();
                    win.sync_sidebar_props(cx);
                    cx.notify();
                    return;
                }
                let (added_count, active_idx) = win.editor.update(cx, |ed, cx| {
                    let mut added = 0usize;
                    for sug in alts {
                        if ed
                            .doc_mut()
                            .add_variant_with(&vid, &sug.replacement, true, false)
                            .is_some()
                        {
                            added += 1;
                        }
                    }
                    if added > 0 {
                        ed.sync_list_len();
                        cx.notify();
                    }
                    let active = ed.doc().groups().get(&vid).map_or(0, |g| g.active);
                    (added, active)
                });
                if added_count == 0 {
                    if let Some(alt) = win.ui.active_alternatives_mut() {
                        alt.finish_asking(Some("No AI alternatives for selection".into()));
                    }
                    win.message = "No AI alternatives for selection".into();
                    win.sync_sidebar_props(cx);
                    cx.notify();
                    return;
                }
                if let Some(alt) = win.ui.active_alternatives_mut() {
                    alt.finish_asking(None);
                    alt.has_draft = false;
                    alt.focused_row = active_idx;
                }
                win.sync_sidebar_props(cx);
                win.sync_alt_field_text(cx);
                win.alternatives_panel
                    .update(cx, |p, cx| p.focus_field(w, cx));
                win.app
                    .effects
                    .play_cycle(&win.prefs, &win.sound, sound::Tone::High);
                win.after_edit(cx);
                cx.notify();
            }) {
                eprintln!("thoughtbox: async AI alternatives window closed: {err}");
            }
        })
        .detach();
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn deliver_ai_suggestion_text(&mut self, text: &str, cx: &mut App) {
        self.deliver_ai_suggestions_texts(&[text], cx);
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn deliver_ai_suggestions_texts(&mut self, texts: &[&str], cx: &mut App) {
        let Some(vid) = self.ui.active_alternatives().map(|a| a.vid.clone()) else {
            return;
        };
        let next_draft_row = self.editor.update(cx, |ed, cx| {
            for text in texts {
                ed.doc_mut().add_variant_with(&vid, text, true, false);
            }
            ed.sync_list_len();
            cx.notify();
            ed.doc().groups().get(&vid).map_or(0, |g| g.variants.len())
        });
        if let Some(alt) = self.ui.active_alternatives_mut() {
            alt.finish_asking(None);
            alt.has_draft = true;
            alt.focused_row = next_draft_row;
        }
        self.sync_sidebar_props(cx);
        self.sync_alt_field_text(cx);
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn seed_review_items(
        &mut self,
        items: Vec<crate::app::test_support::SeedReview>,
        cx: &mut App,
    ) {
        if let Ok(mut ws) = self.app.workspace.lock() {
            for item in items {
                let mut params = serde_json::Map::new();
                params.insert("body".into(), serde_json::json!(item.body));
                if let Some(author) = item.author {
                    params.insert("author".into(), serde_json::json!(author));
                }
                let (method, params) = if let Some(quote) = item.quote {
                    params.insert("quote".into(), serde_json::json!(quote));
                    if let Some(replace) = item.replace {
                        params.insert("replace".into(), serde_json::json!(replace));
                        ("review.suggest", params)
                    } else {
                        ("review.comment", params)
                    }
                } else {
                    ("review.note", params)
                };
                if let Err(err) = ws.handle(method, &params) {
                    eprintln!("thoughtbox: seed_review_items {method} failed: {err:?}");
                }
            }
            if let Some(win) = ws.window(&self.window_id) {
                self.cached_reviews = win.reviews.clone();
                self.cached_active_review = win.active_id.clone();
            }
        }
        let reviews = self.cached_reviews.clone();
        self.editor.update(cx, |ed, cx| {
            ed.doc_mut().set_reviews(reviews);
            cx.notify();
        });
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn stash_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let stashed = self.editor.update(cx, |ed, cx| {
            let ok = ed.doc_mut().stash_selection();
            if ok {
                ed.sync_list_len();
                cx.notify();
            }
            ok
        });
        if stashed {
            if self.ui.right_drawer != RightDrawer::Overflow {
                let cur_focus = self.current_focus_target(w, cx);
                let fx = self.ui.toggle_overflow(cur_focus);
                self.apply_effects(fx, w, cx);
            }
            self.sync_sidebar_props(cx);
            self.after_edit(cx);
        }
    }

    pub(crate) fn use_overflow_selection(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let used = self.editor.update(cx, |ed, cx| {
            let Some((taken, remaining)) = take_overflow_selection(ed.doc().overflow(), range)
            else {
                return false;
            };
            let ok = ed.doc_mut().apply_overflow_use(&taken, remaining);
            if ok {
                ed.sync_list_len();
                ed.reveal_caret();
                cx.notify();
            }
            ok
        });
        if used {
            self.editor.update(cx, |ed, cx| ed.focus(w, cx));
            self.sync_sidebar_props(cx);
            self.after_edit(cx);
        }
    }

    pub(crate) fn apply_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let apply_info = if let Ok(ws) = self.app.workspace.lock()
            && let Some(win) = ws.window(&self.window_id)
        {
            win.reviews
                .iter()
                .find(|r| r.id == id && r.status == ReviewStatus::Open)
                .and_then(|r| {
                    let rep = r.suggestion.clone()?;
                    let quote = r.anchor.as_ref()?.quote.clone();
                    Some((r.id.clone(), quote, rep))
                })
        } else {
            None
        };
        if let Some((rid, quote, replacement)) = apply_info {
            let applied = self.editor.update(cx, |ed, cx| {
                let Some(pos) = ed.doc().text().find(&quote) else {
                    return false;
                };
                ed.doc_mut().select(pos..pos + quote.len());
                ed.doc_mut().insert(&replacement);
                ed.sync_list_len();
                cx.notify();
                true
            });
            if applied {
                if let Ok(mut ws) = self.app.workspace.lock()
                    && let Some(win) = ws.window_mut(&self.window_id)
                {
                    for item in &mut win.reviews {
                        if item.id == rid {
                            item.status = ReviewStatus::Applied;
                        }
                    }
                    if win.active_id.as_deref() == Some(rid.as_str()) {
                        win.active_id = win
                            .reviews
                            .iter()
                            .find(|r| r.status == ReviewStatus::Open)
                            .map(|r| r.id.clone());
                    }
                }
                self.after_edit(cx);
                self.sync_sidebar_props(cx);
            }
        }
    }

    pub(crate) fn resolve_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            for item in &mut win.reviews {
                if item.id == id {
                    item.status = ReviewStatus::Resolved;
                }
            }
            if win.active_id.as_deref() == Some(id) {
                win.active_id = win
                    .reviews
                    .iter()
                    .find(|r| r.status == ReviewStatus::Open)
                    .map(|r| r.id.clone());
            }
        }
        self.after_edit(cx);
        self.sync_sidebar_props(cx);
    }

    pub(crate) fn delete_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.reviews.retain(|item| item.id != id);
            if win.active_id.as_deref() == Some(id) {
                win.active_id = win.reviews.first().map(|r| r.id.clone());
            }
        }
        self.after_edit(cx);
    }

    pub(crate) fn focus_review_by_id(&mut self, id: &str, cx: &mut Context<Self>) {
        let quote = if let Ok(mut ws) = self.app.workspace.lock()
            && let Some(win) = ws.window_mut(&self.window_id)
        {
            win.active_id = Some(id.to_string());
            win.reviews
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.anchor.as_ref().map(|a| a.quote.clone()))
        } else {
            None
        };
        if let Some(quote) = quote {
            self.editor.update(cx, |ed, cx| {
                if let Some(pos) = ed.doc().text().find(&quote) {
                    ed.doc_mut().select(pos..pos + quote.len());
                    ed.reveal_caret();
                    cx.notify();
                }
            });
        }
        self.ui.read = false;
        self.ui.right_drawer = RightDrawer::Review;
        self.cached_active_review = Some(id.to_string());
        self.sync_sidebar_props(cx);
        self.sync_workspace(cx);
    }
}
