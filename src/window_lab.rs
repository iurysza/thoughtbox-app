//! Window shell for The Lab: opens and drives the menu, starts passes (recording the AI
//! request in hermetic windows), delivers results and carries out card actions.

use std::ops::Range;

use gpui::*;

use crate::AppWindow;
use crate::editor_view::{EditorLabView, LabPaintItem, LabPaintKind};
use crate::lab::{
    CardActionKind, CutDecision, LabCardModel, LabEffect, LabFamily, LabKind, LabMenu, LabMenuKey,
    LabPhase, MenuChoice, MenuScope, ScanLookConfig, WalkCommand,
};
use crate::prefs::Motion;
use crate::state::FocusTarget;
use crate::studio::Suggestion;
use crate::ui::lab::{LabCardEvent, LabMenuEvent};

const EMPTY_TEXT: &str = "Add text before running The Lab.";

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
                    self.ui.lab = LabPhase::Closed;
                    self.editor.update(cx, |ed, _| ed.stop_lab_scan());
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
        let text = self.editor.read(cx).doc().text().to_string();
        self.lab_run = self.lab_run.wrapping_add(1);
        if text.trim().is_empty() {
            self.ui.lab = LabPhase::Failed {
                kind,
                reason: EMPTY_TEXT.to_string(),
            };
            self.sync_lab_views(cx);
            return;
        }
        self.ui.lab = LabPhase::Reading {
            kind,
            scope: scope.clone(),
        };
        let now = cx.background_executor().now();
        let look = self.scan_look_config();
        let motion = self.prefs.motion;
        self.editor.update(cx, |ed, cx| {
            ed.start_lab_scan(look, motion, now);
            cx.notify();
        });
        self.sync_lab_views(cx);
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
                .last_text_bounds()
                .map(|tb| tb.waiting_band(self.prefs.scan_speed).height())
                .unwrap_or_else(|| f32::from(w.viewport_size().height));
            std::time::Duration::from_secs_f32(crate::lab::sweep_secs(
                self.prefs.scan_speed,
                sweep_h,
            ))
        };
        let bg = cx.background_executor().clone();
        let client = self.ai_client();
        let live = client.is_live();
        let percent = match kind {
            LabKind::Trim(level) => level.percent(),
            _ => crate::studio::DEFAULT_TRIM_PERCENT,
        };
        let ask_scope = scope.clone();
        // Live: ask the service off the UI thread; offline or on error, the offline model.
        let asked = bg.spawn(async move {
            if !live {
                return None;
            }
            Some(crate::lab_ai::run(
                &client,
                &text,
                kind.id(),
                percent,
                ask_scope,
            ))
        });
        cx.spawn_in(w, async move |this, cx| {
            // The scan sweep runs at least once, however fast the answer comes.
            bg.timer(wait).await;
            let live_found = asked.await;
            if let Err(err) = this.update(cx, |win, cx| {
                if win.lab_run != run {
                    return;
                }
                let text = win.editor.read(cx).doc().text().to_string();
                let found = match live_found {
                    Some(Ok(found)) => found,
                    Some(Err(reason)) => {
                        eprintln!("thoughtbox: live Lab pass failed, using offline: {reason}");
                        win.message = format!("Lab used the offline model. {reason}");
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
        self.ui.lab.deliver(fresh, text);
        let motion = if self.app.is_smoke {
            Motion::Reduced
        } else {
            self.prefs.motion
        };
        let now = cx.background_executor().now();
        self.editor.update(cx, |ed, cx| {
            ed.on_lab_results_arrived(has_items, motion, now);
            cx.notify();
        });
        self.sync_lab_views(cx);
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
        self.lab_run = self.lab_run.wrapping_add(1);
        self.ui.lab.escape();
        if !self.ui.lab.is_open() {
            self.editor.update(cx, |ed, _| ed.stop_lab_scan());
        }
        self.editor.update(cx, |ed, cx| ed.focus(w, cx));
        self.sync_lab_views(cx);
        cx.notify();
    }

    pub(crate) fn lab_card_action(
        &mut self,
        kind: CardActionKind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fx = match kind {
            CardActionKind::ApplyAll => {
                self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                self.ui.lab.apply_all()
            }
            CardActionKind::Walk => {
                self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                let fx = self.ui.lab.walk();
                if matches!(self.ui.lab, LabPhase::Walking { .. }) {
                    self.lab_card_view
                        .update(cx, |v, cx| v.focus_handle(cx).focus(w, cx));
                }
                fx
            }
            CardActionKind::Dismiss => {
                self.lab_run = self.lab_run.wrapping_add(1);
                self.ui.lab = LabPhase::Closed;
                self.editor.update(cx, |ed, _| ed.stop_lab_scan());
                LabEffect::None
            }
            CardActionKind::Summarize => {
                self.ui.lab.escape();
                LabEffect::None
            }
            CardActionKind::Step(cmd) => self.lab_step(cmd, cx),
        };
        self.run_lab_effect(fx, cx);
        if !matches!(self.ui.lab, LabPhase::Walking { .. }) {
            self.editor.update(cx, |ed, cx| ed.focus(w, cx));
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
                    let new_text = self.replace_text(std::slice::from_ref(&sug), cx);
                    self.ui.lab.drop_item(step, Some((&sug, new_text)));
                    self.after_edit(cx);
                    self.ui.lab.current_reveal()
                }
                other => other,
            },
            _ => LabEffect::None,
        }
    }

    /// Replaces each suggestion's range (last first) and returns the new plain text.
    fn replace_text(&mut self, list: &[Suggestion], cx: &mut Context<Self>) -> String {
        let mut sorted = list.to_vec();
        sorted.sort_by_key(|s| std::cmp::Reverse(s.range.start));
        self.editor.update(cx, |ed, cx| {
            for sug in sorted {
                if sug.range.end <= ed.doc().text().len()
                    && ed.doc().text()[sug.range.clone()] != sug.replacement
                {
                    ed.doc_mut().select(sug.range);
                    ed.doc_mut().insert(&sug.replacement);
                }
            }
            ed.sync_list_len();
            cx.notify();
            ed.doc().text().to_string()
        })
    }

    pub(crate) fn run_lab_effect(&mut self, fx: LabEffect, cx: &mut Context<Self>) {
        match fx {
            LabEffect::None => {}
            // Settled over the next frames by `settle_lab_reveal`, once the card has painted
            // and the mark is laid out: into the band above the card, never behind it.
            LabEffect::Reveal(range) => {
                if range.end <= self.editor.read(cx).doc().text().len() {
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
                self.after_edit(cx);
                self.message = format!("Ghosted {count} passages");
            }
            LabEffect::Apply(list) => {
                let count = list.len();
                self.replace_text(&list, cx);
                self.after_edit(cx);
                self.message = format!("Fixed {count}");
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
            self.lab_run = self.lab_run.wrapping_add(1);
            self.ui.lab = LabPhase::Closed;
            self.editor.update(cx, |ed, _| ed.stop_lab_scan());
        }
    }

    /// Walking keys reach the pass from wherever focus is in the page (`LAB_WALK` keymap).
    pub(crate) fn lab_walk_key(
        &self,
        e: &KeyDownEvent,
        w: &Window,
        cx: &App,
    ) -> Option<CardActionKind> {
        if !matches!(self.ui.lab, LabPhase::Walking { .. })
            || self.ui.overlay.is_open()
            || self.ui.lab_menu.is_some()
            || self.ui.left_drawer.is_some()
        {
            return None;
        }
        let focus = self.current_focus_target(w, cx);
        if !matches!(focus, FocusTarget::Editor | FocusTarget::LabCard) {
            return None;
        }
        let m = e.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return None;
        }
        self.lab_card_view.read(cx).walk_key(&e.keystroke.key)
    }

    /// Pushes the menu and card models into their entities and the paint view into the editor.
    pub(crate) fn sync_lab_views(&mut self, cx: &mut App) {
        let palette = crate::chrome::palette_from_theme(self.prefs.current_theme());
        let menu = self.ui.lab_menu.clone();
        let model = LabCardModel::from_phase(&self.ui.lab);
        let prefs = self.prefs.clone();
        let instant = self.app.is_smoke;
        self.lab_menu_view.update(cx, |v, cx| {
            v.sync(menu.as_ref(), &prefs, &palette, instant, cx)
        });
        self.lab_card_view
            .update(cx, |v, cx| v.sync(model, &prefs, &palette, cx));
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
