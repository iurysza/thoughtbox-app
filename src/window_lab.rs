//! Window shell for The Lab: opens and drives the menu, starts passes (recording the AI
//! request in hermetic windows), delivers results and carries out card actions.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::*;

use crate::AppWindow;
use crate::editor_view::{EditorLabView, LabPaintItem, LabPaintKind};
use crate::lab::{
    CardActionKind, CutDecision, LabCardModel, LabEffect, LabFamily, LabKind, LabMenu, LabMenuKey,
    LabPhase, LabReadingStatus, MenuChoice, MenuScope, ScanLookConfig, WalkCommand,
};
use crate::prefs::{Motion, Prefs};
use crate::state::FocusTarget;
use crate::studio::Suggestion;
use crate::ui::lab::{LabCardEvent, LabMenuEvent};

const EMPTY_TEXT: &str = "Add text before running Lens.";

/// Configured model name hint from `Prefs` (never touches Keychain or network).
pub(crate) fn configured_lab_model(prefs: &Prefs) -> Option<String> {
    let raw = prefs.ai_model.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("offline-studio") {
        return None;
    }
    let clean = crate::ai_client::strip_models_prefix(raw).trim();
    (!clean.is_empty()).then(|| clean.to_string())
}

impl AppWindow {
    /// `Cmd+K`: opens the passive menu, or closes it and restores the editor selection.
    pub(crate) fn toggle_lab_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.ui.lab_menu.is_some() {
            self.close_lab_menu(w, cx);
            return;
        }
        if self.ui.read {
            let fx = self.ui.set_read(false);
            self.apply_effects(fx, w, cx);
            self.sync_read_pref(true, w, cx);
        }
        let (text, sel) = self.editor.read_with(cx, |ed, _| {
            (ed.doc().text().to_string(), ed.doc().selection())
        });
        let scope = MenuScope::from_selection(&text, sel.clone());
        self.ui.lab_menu = Some(LabMenu::open(self.ui.lab.pending_level(), scope, sel));
        self.lab_menu_view.update(cx, |v, cx| v.focus(w, cx));
        self.sync_lab_views(cx);
        cx.notify();
    }

    pub(crate) fn close_lab_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.ui.lab_menu.take() else {
            return;
        };
        self.editor.update(cx, |ed, cx| {
            if menu.restore.end <= ed.doc().text().len() {
                ed.doc_mut().select(menu.restore.clone());
            }
            ed.focus(w, cx);
        });
        self.sync_lab_views(cx);
        self.sync_workspace(cx);
        cx.notify();
    }

    pub(crate) fn on_lab_menu_event(
        &mut self,
        ev: &LabMenuEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.ui.lab_menu.as_mut() else {
            return;
        };
        match ev {
            LabMenuEvent::Key(LabMenuKey::Close, _) | LabMenuEvent::Dismiss => {
                self.close_lab_menu(w, cx);
            }
            LabMenuEvent::RightClickOutside(position) => {
                self.close_lab_menu(w, cx);
                let ready = self
                    .editor
                    .update(cx, |ed, cx| ed.prepare_context_menu_at(*position, w, cx));
                if ready {
                    self.open_context_menu_at(*position, w, cx);
                }
            }
            LabMenuEvent::Key(LabMenuKey::Pass, command) => {
                let command = command.clone();
                self.close_lab_menu(w, cx);
                if let Some(cmd) = command {
                    self.run_command(&cmd, w, cx);
                }
            }
            LabMenuEvent::Key(LabMenuKey::Row(d), _) => menu.move_row(*d),
            LabMenuEvent::Key(LabMenuKey::Level(d), _) => menu.move_level(*d),
            LabMenuEvent::Key(LabMenuKey::Scope(s), _) | LabMenuEvent::Scope(s) => {
                menu.set_scope(*s);
            }
            LabMenuEvent::Key(LabMenuKey::Block, _) => {}
            LabMenuEvent::Key(LabMenuKey::Run, _) => self.run_lab_menu_choice(w, cx),
            LabMenuEvent::HoverRow(i) => menu.hover_row(*i),
            LabMenuEvent::HoverLevel(i) => menu.hover_level(*i),
            LabMenuEvent::RunRow(i) => {
                menu.hover_row(*i);
                self.run_lab_menu_choice(w, cx);
            }
            LabMenuEvent::RunLevel(i) => {
                menu.hover_level(*i);
                self.run_lab_menu_choice(w, cx);
            }
        }
        self.sync_lab_views(cx);
        cx.notify();
    }

    /// `runMenuChoice()`: closes the menu, then runs the row or level under the cursor.
    fn run_lab_menu_choice(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.ui.lab_menu.clone() else {
            return;
        };
        let choice = menu.current_choice();
        let scope = menu.scope.chosen_range();
        self.close_lab_menu(w, cx);
        match choice {
            // `cards.open('lab-guide')`: the guide card, focus returns to the editor on close.
            MenuChoice::Guide => {
                self.lab_guide_view.update(cx, |view, _| {
                    view.scroll.set_offset(point(px(0.0), px(0.0)));
                });
                let fx = self
                    .ui
                    .open_overlay(crate::state::ActiveOverlay::LabGuide, FocusTarget::Editor);
                self.apply_effects(fx, w, cx);
            }
            // "Original" puts an active trim away without asking the model again.
            MenuChoice::Original => {
                if matches!(self.ui.lab.kind(), Some(LabKind::Trim(_))) {
                    self.cancel_lab_ai();
                    self.clear_lab_reading_meta();
                    self.lab_run = self.lab_run.wrapping_add(1);
                    self.ui.lab = LabPhase::Closed;
                    self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                    self.app.effects.stop_scan_bed(&self.sound);
                    self.schedule_tooltip_wake(cx);
                }
            }
            MenuChoice::Trim(level) => self.start_lab(LabKind::Trim(level), scope, w, cx),
            MenuChoice::Idea(kind) => self.start_lab(kind, scope, w, cx),
        }
    }

    /// Starts a pass: `Reading` with the scan running, then the result arrives.
    pub(crate) fn start_lab(
        &mut self,
        kind: LabKind,
        scope: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_lab_ai();
        let text = self.editor.read(cx).doc().text().to_string();
        self.lab_run = self.lab_run.wrapping_add(1);
        if text.trim().is_empty() {
            self.clear_lab_reading_meta();
            self.ui.lab = LabPhase::Failed {
                kind,
                reason: EMPTY_TEXT.to_string(),
            };
            self.sync_lab_views(cx);
            self.schedule_tooltip_wake(cx);
            return;
        }
        let now = cx.background_executor().now();
        let cancel = crate::ai_client::CancelToken::new();
        self.lab_cancel = Some(cancel.clone());
        self.lab_reading_started_at = Some(now);
        self.lab_reading_model = configured_lab_model(&self.prefs);
        self.lab_smoke_elapsed_secs = None;
        self.ui.lab = LabPhase::Reading {
            kind,
            scope: scope.clone(),
        };
        let look = self.scan_look_config();
        let motion = self.prefs.motion;
        self.sync_lab_views(cx);
        self.schedule_tooltip_wake(cx);
        self.app.effects.start_scan_bed(&self.prefs, &self.sound);
        self.editor.update(cx, |ed, cx| {
            ed.start_lab_scan(look, motion, now);
            cx.notify();
        });
        cx.notify();
        let read_text = scope
            .as_ref()
            .and_then(|r| text.get(r.clone()))
            .unwrap_or(&text)
            .to_string();
        if self
            .app
            .effects
            .intercept_ai_request(&format!("lab.{}: {read_text}", kind.id()))
        {
            // Hermetic: stay `Reading` until a test delivers a proposal.
            return;
        }
        let run = self.lab_run;
        let wait = if self.prefs.motion == Motion::Reduced {
            std::time::Duration::ZERO
        } else {
            let sweep_h = self
                .editor
                .read(cx)
                .measure_text_bounds_for_scope(scope.as_ref())
                .map(|tb| tb.waiting_band(self.prefs.scan_speed).height())
                .unwrap_or_else(|| f32::from(w.viewport_size().height));
            std::time::Duration::from_secs_f32(crate::lab::sweep_secs(
                self.prefs.scan_speed,
                sweep_h,
            ))
        };
        let bg = cx.background_executor().clone();
        let cfg = self.ai_config();
        let effects = self.app.effects.clone();
        let percent = match kind {
            LabKind::Trim(level) => level.percent(),
            _ => crate::studio::DEFAULT_TRIM_PERCENT,
        };
        let ask_scope = scope.clone();
        let sweep_timer = bg.timer(wait);
        let resolved_client = bg.spawn(async move {
            if cancel.is_cancelled() {
                return None;
            }
            Some((effects.ai_client_for_runtime(&cfg), cancel))
        });
        cx.spawn_in(w, async move |this, cx| {
            let live_found = match resolved_client.await {
                None => Some(Err(crate::lab_ai::LabRunError::Cancelled)),
                Some((client, cancel)) => {
                    let active_model = client
                        .model()
                        .map(|m| crate::ai_client::strip_models_prefix(m).to_string());
                    if let Err(err) = this.update(cx, |win, cx| {
                        if win.lab_run == run && matches!(win.ui.lab, LabPhase::Reading { .. }) {
                            win.lab_reading_model = active_model;
                            win.sync_lab_views(cx);
                            cx.notify();
                        }
                    }) {
                        eprintln!("thoughtbox: lab model update dropped: {err}");
                    }
                    if !client.is_live() {
                        None
                    } else {
                        bg.spawn(async move {
                            if cancel.is_cancelled() {
                                return Some(Err(crate::lab_ai::LabRunError::Cancelled));
                            }
                            Some(crate::lab_ai::run_with_cancel(
                                &client,
                                &text,
                                kind.id(),
                                percent,
                                ask_scope,
                                &cancel,
                            ))
                        })
                        .await
                    }
                }
            };
            // The scan sweep runs at least once, however fast the answer comes.
            sweep_timer.await;
            if let Err(err) = this.update(cx, |win, cx| {
                if win.lab_run != run {
                    return;
                }
                win.lab_cancel = None;
                let text = win.editor.read(cx).doc().text().to_string();
                let found = match live_found {
                    Some(Ok(found)) => found,
                    Some(Err(crate::lab_ai::LabRunError::Cancelled)) => {
                        if matches!(win.ui.lab, LabPhase::Reading { .. }) {
                            win.clear_lab_reading_meta();
                            win.ui.lab = LabPhase::Closed;
                            win.editor.update(cx, |ed, _| ed.stop_lab_scan());
                            win.app.effects.stop_scan_bed(&win.sound);
                            win.sync_lab_views(cx);
                            win.schedule_tooltip_wake(cx);
                            cx.notify();
                        }
                        return;
                    }
                    Some(Err(crate::lab_ai::LabRunError::Failed(reason))) => {
                        eprintln!("thoughtbox: live Lab pass failed, using offline: {reason}");
                        win.set_error_note(format!("Lens used the offline model. {reason}"), cx);
                        crate::lab::offline_suggestions(&text, kind, scope)
                    }
                    None => crate::lab::offline_suggestions(&text, kind, scope),
                };
                win.deliver_lab(found, cx);
            }) {
                eprintln!("thoughtbox: lab delivery dropped: {err}");
            }
        })
        .detach();
    }

    /// Finishes `Reading` with these suggestions (passages already ghosted are skipped).
    pub(crate) fn deliver_lab(&mut self, found: Vec<Suggestion>, cx: &mut Context<Self>) {
        let (text, ghosts) = self.editor.read_with(cx, |ed, _| {
            let doc = ed.doc();
            let ghosts: Vec<Range<usize>> = doc
                .spans()
                .into_iter()
                .filter(|s| s.ghost)
                .map(|s| s.range)
                .collect();
            (doc.text().to_string(), ghosts)
        });
        let fresh: Vec<Suggestion> = found
            .into_iter()
            .filter(|s| s.range.end <= text.len())
            .filter(|s| {
                !ghosts
                    .iter()
                    .any(|g| s.range.start < g.end && g.start < s.range.end)
            })
            .collect();
        let has_items = !fresh.is_empty();
        self.clear_lab_reading_meta();
        self.ui.lab.deliver(fresh, text);
        self.app.effects.stop_scan_bed(&self.sound);
        if has_items {
            self.app.effects.play_scan_reveal(&self.prefs, &self.sound);
        }
        let motion = if self.app.is_smoke {
            Motion::Reduced
        } else {
            self.prefs.motion
        };
        let now = cx.background_executor().now();
        self.sync_lab_views(cx);
        self.schedule_tooltip_wake(cx);
        self.editor.update(cx, |ed, cx| {
            ed.on_lab_results_arrived(has_items, motion, now);
            cx.notify();
        });
        self.sync_workspace(cx);
        cx.notify();
    }

    pub(crate) fn on_lab_card_event(
        &mut self,
        ev: &LabCardEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            LabCardEvent::Action(kind) => self.lab_card_action(*kind, w, cx),
            LabCardEvent::Escape => self.lab_escape(w, cx),
            LabCardEvent::GlobalCommand(cmd) => {
                let cmd = cmd.clone();
                self.run_command(&cmd, w, cx);
            }
        }
    }

    /// `Esc` with no overlay or menu: walking summarizes, any other pass goes away.
    pub(crate) fn lab_escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let was_walking = matches!(self.ui.lab, LabPhase::Walking { .. });
        self.cancel_lab_ai();
        self.clear_lab_reading_meta();
        self.lab_run = self.lab_run.wrapping_add(1);
        self.lab_hovered_mark = None;
        self.lab_pinned_mark = None;
        self.ui.lab.escape();
        let closed = !self.ui.lab.is_open();
        self.editor.update(cx, |ed, cx| {
            if closed {
                ed.stop_lab_scan();
            }
            if was_walking && ed.doc().vim_mode() == editor::VimMode::Visual {
                let start = ed.doc().selection().start;
                ed.doc_mut().select(start..start);
            }
            ed.focus(w, cx);
        });
        if closed {
            self.app.effects.stop_scan_bed(&self.sound);
        }
        self.sync_lab_views(cx);
        self.schedule_tooltip_wake(cx);
        self.sync_workspace(cx);
        cx.notify();
    }

    pub(crate) fn lab_card_action(
        &mut self,
        kind: CardActionKind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_walking = matches!(self.ui.lab, LabPhase::Walking { .. });
        let fx = match kind {
            CardActionKind::ApplyAll => {
                self.lab_hovered_mark = None;
                self.lab_pinned_mark = None;
                self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                self.app.effects.stop_scan_bed(&self.sound);
                self.ui.lab.apply_all()
            }
            CardActionKind::Walk | CardActionKind::WalkLast => {
                self.lab_hovered_mark = None;
                self.lab_pinned_mark = None;
                self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                self.app.effects.stop_scan_bed(&self.sound);
                let fx = if kind == CardActionKind::WalkLast {
                    self.ui.lab.walk_last()
                } else {
                    self.ui.lab.walk()
                };
                if matches!(self.ui.lab, LabPhase::Walking { .. }) {
                    self.lab_card_view
                        .update(cx, |v, cx| v.focus_handle(cx).focus(w, cx));
                }
                fx
            }
            CardActionKind::Dismiss => {
                self.cancel_lab_ai();
                self.clear_lab_reading_meta();
                self.lab_run = self.lab_run.wrapping_add(1);
                self.lab_hovered_mark = None;
                self.lab_pinned_mark = None;
                self.ui.lab = LabPhase::Closed;
                self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                self.app.effects.stop_scan_bed(&self.sound);
                self.schedule_tooltip_wake(cx);
                LabEffect::None
            }
            CardActionKind::Summarize => {
                self.lab_hovered_mark = None;
                self.lab_pinned_mark = None;
                self.ui.lab.escape();
                LabEffect::None
            }
            CardActionKind::Step(cmd) => self.lab_step(cmd, cx),
        };
        self.run_lab_effect(fx, cx);
        if matches!(self.ui.lab, LabPhase::Walking { .. }) {
            self.lab_card_view
                .update(cx, |v, cx| v.focus_handle(cx).focus(w, cx));
        } else {
            self.editor.update(cx, |ed, cx| {
                if was_walking && ed.doc().vim_mode() == editor::VimMode::Visual {
                    let start = ed.doc().selection().start;
                    ed.doc_mut().select(start..start);
                }
                ed.focus(w, cx);
            });
        }
        self.sync_lab_views(cx);
        self.sync_workspace(cx);
        cx.notify();
    }

    fn lab_step(&mut self, cmd: WalkCommand, cx: &mut Context<Self>) -> LabEffect {
        match self.ui.lab.kind().map(LabKind::family) {
            Some(LabFamily::Trim) => self.ui.lab.choose(cmd),
            Some(LabFamily::Typos) => match self.ui.lab.decide(cmd) {
                LabEffect::Apply(list) => {
                    let LabPhase::Walking { step, .. } = &self.ui.lab else {
                        return LabEffect::None;
                    };
                    let step = *step;
                    let Some(sug) = list.into_iter().next() else {
                        return LabEffect::None;
                    };
                    let (changed, new_text) = self.replace_text(std::slice::from_ref(&sug), cx);
                    let applied = changed.then_some((&sug, new_text));
                    self.ui.lab.drop_item(step, applied);
                    self.after_edit(cx);
                    self.ui.lab.current_reveal()
                }
                other => other,
            },
            Some(LabFamily::Marks) => self.ui.lab.walk_mark(cmd),
            None => LabEffect::None,
        }
    }

    /// Replaces each suggestion's range atomically across every Vim mode and returns
    /// `(changed, new_plain_text)`.
    fn replace_text(&mut self, list: &[Suggestion], cx: &mut Context<Self>) -> (bool, String) {
        let edits: Vec<(Range<usize>, &str)> = list
            .iter()
            .map(|s| (s.range.clone(), s.replacement.as_str()))
            .collect();
        self.editor.update(cx, |ed, cx| {
            let changed = ed.doc_mut().replace_ranges(&edits);
            if changed {
                ed.sync_list_len();
                cx.notify();
            }
            (changed, ed.doc().text().to_string())
        })
    }

    pub(crate) fn run_lab_effect(&mut self, fx: LabEffect, cx: &mut Context<Self>) {
        match fx {
            LabEffect::None => {}
            // Settled over the next frames by `settle_lab_reveal`, once the card has painted
            // and the mark is laid out: into the band above the card, never behind it.
            LabEffect::Reveal(range) => {
                let valid = self.editor.update(cx, |ed, cx| {
                    let len = ed.doc().text().len();
                    if range.start <= range.end && range.end <= len {
                        ed.doc_mut().select(range.clone());
                        cx.notify();
                        true
                    } else {
                        false
                    }
                });
                if valid {
                    self.lab_reveal = Some((range, 8));
                    cx.notify();
                }
            }
            LabEffect::Ghost(mut ranges) => {
                if ranges.is_empty() {
                    return;
                }
                ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
                let count = ranges.len();
                self.editor.update(cx, |ed, cx| {
                    let sel = ed.doc().selection();
                    for r in ranges {
                        if r.end <= ed.doc().text().len() {
                            ed.doc_mut().select(r);
                            ed.doc_mut().toggle_ghost();
                        }
                    }
                    if sel.end <= ed.doc().text().len() {
                        ed.doc_mut().select(sel);
                    }
                    ed.sync_list_len();
                    cx.notify();
                });
                self.app.effects.play_ghost(&self.prefs, &self.sound);
                self.after_edit(cx);
                self.set_brief_note(format!("Ghosted {count} passages"), cx);
            }
            LabEffect::Apply(list) => {
                let count = list.len();
                let (changed, _) = self.replace_text(&list, cx);
                if changed {
                    self.after_edit(cx);
                    self.set_brief_note(format!("Fixed {count}"), cx);
                }
            }
        }
    }

    /// A text edit puts away a pass about the old words (`editor.on('change')`).
    pub(crate) fn lab_after_edit(&mut self, cx: &mut App) {
        let reset = match &self.ui.lab {
            LabPhase::Reading { .. } => true,
            other => !other.still_matches(self.editor.read(cx).doc().text()),
        };
        if reset {
            self.cancel_lab_ai();
            self.clear_lab_reading_meta();
            self.lab_run = self.lab_run.wrapping_add(1);
            self.lab_hovered_mark = None;
            self.lab_pinned_mark = None;
            self.ui.lab = LabPhase::Closed;
            self.editor.update(cx, |ed, _| ed.stop_lab_scan());
            self.app.effects.stop_scan_bed(&self.sound);
        }
    }

    /// `Enter` (dismiss mark / fix typo / toggle trim) and `Shift+Enter` (keep typo) on a
    /// focused Lab proposal item in Vim Normal / Visual / VisualLine mode.
    pub(crate) fn handle_focused_lab_item_enter(
        &mut self,
        idx: usize,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let LabPhase::Proposal(proposal) = &self.ui.lab else {
            return false;
        };
        let family = proposal.kind.family();
        let Some(item) = proposal.items.get(idx).cloned() else {
            return false;
        };
        match (family, shift) {
            (LabFamily::Marks, false) => {
                self.ui.lab.drop_item(idx, None);
            }
            (LabFamily::Trim, false) => {
                if let LabPhase::Proposal(p) = &mut self.ui.lab
                    && let Some(entry) = p.items.get_mut(idx)
                {
                    entry.decision = match entry.decision {
                        CutDecision::Revived => CutDecision::Proposed,
                        _ => CutDecision::Revived,
                    };
                }
            }
            (LabFamily::Typos, false) => {
                let sug = item.suggestion;
                let (changed, new_text) = self.replace_text(std::slice::from_ref(&sug), cx);
                let applied = changed.then_some((&sug, new_text));
                self.ui.lab.drop_item(idx, applied);
                self.after_edit(cx);
            }
            (LabFamily::Typos, true) => {
                self.ui.lab.drop_item(idx, None);
            }
            _ => return false,
        }
        self.lab_hovered_mark = None;
        self.lab_pinned_mark = None;
        if !self.ui.lab.is_open() {
            self.editor.update(cx, |ed, cx| {
                ed.stop_lab_scan();
                ed.focus(w, cx);
            });
        }
        self.sync_lab_views(cx);
        self.sync_workspace(cx);
        cx.notify();
        true
    }

    /// Click directly on a Trim/Typo/Mark passage in the editor:
    /// Trim toggles revive; Typos and Marks pin their reason tooltip (Proposal) or jump the
    /// walk step (Walking). Only `Esc` / Done dismisses marks.
    pub(crate) fn on_lab_passage_clicked(
        &mut self,
        offset: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ui.lab.click(offset) {
            return;
        }
        self.lab_hovered_mark = None;
        self.lab_pinned_mark = match &self.ui.lab {
            LabPhase::Proposal(p) if p.kind.family() != LabFamily::Trim => p.item_at(offset),
            _ => None,
        };
        if matches!(self.ui.lab, LabPhase::Walking { .. }) {
            let fx = self.ui.lab.current_reveal();
            self.run_lab_effect(fx, cx);
            self.lab_card_view
                .update(cx, |v, cx| v.focus_handle(cx).focus(w, cx));
        } else {
            self.editor.update(cx, |ed, cx| ed.focus(w, cx));
        }
        self.sync_lab_views(cx);
        self.sync_workspace(cx);
        cx.notify();
    }

    /// Updates the hovered Lab mark index on pointer motion (Proposal phase only;
    /// notifies only on change).
    pub(crate) fn update_lab_hover(
        &mut self,
        pos: Point<Pixels>,
        dragging: bool,
        cx: &mut Context<Self>,
    ) {
        let next = if !matches!(self.ui.lab, LabPhase::Proposal(_))
            || self.ui.read
            || self.ui.overlay.is_open()
            || self.ui.lab_menu.is_some()
            || dragging
        {
            None
        } else {
            self.editor
                .read(cx)
                .hit_lab_item_at(pos)
                .map(|(idx, _)| idx)
        };
        if next != self.lab_hovered_mark {
            self.lab_hovered_mark = next;
            cx.notify();
        }
    }

    /// Item index under the editor caret/selection in Proposal mode.
    pub(crate) fn lab_caret_item(&self, cx: &App) -> Option<usize> {
        let LabPhase::Proposal(p) = &self.ui.lab else {
            return None;
        };
        let sel = self.editor.read(cx).doc().selection();
        p.item_for_selection(&sel)
    }

    /// Floating Lab reason tooltip `(reason_text, anchor_bounds)` in Proposal: the hovered
    /// mark wins, else the click-pinned one. Walking and caret-focus feedback live on the card.
    pub(crate) fn active_lab_tip(&self, cx: &App) -> Option<(String, Bounds<Pixels>)> {
        if self.ui.read || self.ui.overlay.is_open() || self.ui.lab_menu.is_some() {
            return None;
        }
        let LabPhase::Proposal(proposal) = &self.ui.lab else {
            return None;
        };
        let idx = self.lab_hovered_mark.or(self.lab_pinned_mark)?;
        let item = proposal.items.get(idx)?;
        let reason = proposal.item_tooltip(idx)?;
        let anchor = self
            .editor
            .read(cx)
            .range_rects(item.suggestion.range.clone())
            .into_iter()
            .next()?;
        Some((reason, anchor))
    }

    pub(crate) fn clear_lab_reading_meta(&mut self) {
        self.lab_reading_started_at = None;
        self.lab_reading_model = None;
        self.lab_smoke_elapsed_secs = None;
    }

    /// Next 1s wakeup deadline for updating elapsed seconds while `LabPhase::Reading` is active.
    pub(crate) fn next_lab_reading_wake_at(&self, now: Instant) -> Option<Instant> {
        if self.app.is_smoke || !matches!(self.ui.lab, LabPhase::Reading { .. }) {
            return None;
        }
        let started = self.lab_reading_started_at?;
        let elapsed_secs = now.saturating_duration_since(started).as_secs();
        Some(started + Duration::from_secs(elapsed_secs.saturating_add(1)))
    }

    fn lab_reading_status(&self, now: Instant) -> LabReadingStatus {
        if !matches!(self.ui.lab, LabPhase::Reading { .. }) {
            return LabReadingStatus::default();
        }
        let elapsed_secs = if let Some(forced) = self.lab_smoke_elapsed_secs {
            forced
        } else {
            self.lab_reading_started_at.map_or(0, |started| {
                now.saturating_duration_since(started).as_secs()
            })
        };
        LabReadingStatus {
            model: self.lab_reading_model.clone(),
            elapsed_secs,
        }
    }

    /// Pushes the menu and card models into their entities and the paint view into the editor.
    pub(crate) fn sync_lab_views(&mut self, cx: &mut App) {
        let palette = crate::chrome::palette_from_theme(self.prefs.current_theme());
        let menu = self.ui.lab_menu.clone();
        let focused = self.lab_caret_item(cx);
        let now = cx.background_executor().now();
        let reading = self.lab_reading_status(now);
        let model = LabCardModel::from_phase_with_reading(
            &self.ui.lab,
            focused,
            &self.prefs.keybindings,
            &reading,
        );
        let prefs = self.prefs.clone();
        let instant = self.app.is_smoke;
        self.lab_menu_view.update(cx, |v, cx| {
            v.sync(menu.as_ref(), &prefs, &palette, instant, cx)
        });
        self.lab_card_view
            .update(cx, |v, cx| v.sync(model, &prefs, &palette, instant, cx));
        let lab_view = self.editor_lab_view();
        self.editor
            .update(cx, |ed, _| ed.set_lab_view_silent(lab_view));
    }

    pub(crate) fn scan_look_config(&self) -> ScanLookConfig {
        ScanLookConfig {
            style: self.prefs.scan_style,
            strength: self.prefs.scan_glow,
            speed: self.prefs.scan_speed,
        }
    }

    /// What the editor paints for the pass.
    pub(crate) fn editor_lab_view(&self) -> EditorLabView {
        match &self.ui.lab {
            LabPhase::Reading { scope, .. }
                if self.prefs.motion == Motion::Full || self.app.is_smoke =>
            {
                EditorLabView::Scanning {
                    scope: scope.clone(),
                }
            }
            LabPhase::Proposal(p) | LabPhase::Walking { proposal: p, .. } => {
                let current = match &self.ui.lab {
                    LabPhase::Walking { step, .. } => Some(*step),
                    _ => None,
                };
                let items = p
                    .items
                    .iter()
                    .map(|i| LabPaintItem {
                        range: i.suggestion.range.clone(),
                        kind: match (p.kind.family(), i.decision) {
                            (LabFamily::Trim, CutDecision::Revived) => LabPaintKind::Revived,
                            (LabFamily::Trim, _) => LabPaintKind::Cut,
                            _ => LabPaintKind::Mark,
                        },
                    })
                    .collect();
                EditorLabView::Marks {
                    items,
                    current,
                    scope: p.scope.clone(),
                }
            }
            _ => EditorLabView::Closed,
        }
    }
}

/// Seeds a hovered Lab item index for `--smoke --lab <kind> --lab-hover <idx>` captures
/// after warming up one offscreen layout pass so `range_rects` has real coordinates.
pub(crate) fn seed_smoke_lab_hover(handle: AnyWindowHandle, hover_idx: usize, cx: &mut App) {
    if let Err(err) = handle.update(cx, |root_view, w, cx| {
        if let Err(err) = w.render_offscreen(cx) {
            eprintln!("warmup offscreen render failed: {err}");
        }
        match root_view.downcast::<AppWindow>() {
            Ok(app_win) => {
                app_win.update(cx, |win, cx| {
                    win.lab_hovered_mark = Some(hover_idx);
                    cx.notify();
                });
            }
            Err(_) => {
                eprintln!("lab-hover skipped: window root is not AppWindow");
            }
        }
        w.refresh();
    }) {
        eprintln!("seed lab hover failed: {err}");
    }
}
