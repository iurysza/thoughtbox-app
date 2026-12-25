//! GPUI adapters: snapshot live state, ask the pure router, then apply effects.

use gpui::{App, Context, Keystroke, Window};

use crate::input_router::{
    InputContext, InputDecision, InputKey, InputRouter, LabInput, LinkKey, MenuKey, Overlay,
    VimInput,
};
use crate::lab::LabPhase;
use crate::panels::PanelAction;
use crate::platform_input;
use crate::prefs::Prefs;
use crate::state::{ActiveOverlay, PickerKind, RightDrawer};
use crate::{AppWindow, keystroke_to_chord};

impl<'a> From<&'a Keystroke> for InputKey<'a> {
    fn from(ks: &'a Keystroke) -> Self {
        let m = ks.modifiers;
        let (cmd, ctrl) = platform_input::router_modifiers(ks);
        Self {
            name: &ks.key,
            cmd,
            ctrl,
            alt: m.alt,
            shift: m.shift,
            function: m.function,
        }
    }
}

/// Resolve a configurable binding before crossing the pure router boundary.
pub(crate) fn command_for<'a>(prefs: &'a Prefs, chord: &Option<String>) -> Option<&'a str> {
    command_for_scope(prefs, chord, "global")
}

/// Resolve a configurable binding preferring a specific modal/drawer scope (`"lab"`, `"overflow"`).
pub(crate) fn command_for_scope<'a>(
    prefs: &'a Prefs,
    chord: &Option<String>,
    scope: &str,
) -> Option<&'a str> {
    platform_input::command_for_scope(&prefs.keybindings, chord.as_deref()?, scope)
}

impl From<&ActiveOverlay> for Overlay {
    fn from(overlay: &ActiveOverlay) -> Self {
        match overlay {
            ActiveOverlay::None => Self::None,
            ActiveOverlay::Palette(_) => Self::Palette,
            ActiveOverlay::QuickPicker(st) => match st.kind {
                PickerKind::Theme => Self::ThemePicker,
                PickerKind::Font => Self::FontPicker,
            },
            ActiveOverlay::Shortcuts => Self::Shortcuts,
            ActiveOverlay::LabGuide => Self::LabGuide,
            ActiveOverlay::Source(_) => Self::Source,
            ActiveOverlay::Link(st) => Self::Link {
                existing: st.has_existing_link,
            },
            ActiveOverlay::Share { .. } => Self::Share,
            ActiveOverlay::ContextMenu { .. } => Self::ContextMenu,
        }
    }
}

impl AppWindow {
    fn input_context<'a>(
        &self,
        key: InputKey<'a>,
        command: Option<&'a str>,
        w: &Window,
        cx: &App,
    ) -> InputContext<'a> {
        let ed = self.editor.read(cx);
        let lab = match &self.ui.lab {
            LabPhase::Closed => LabInput::Idle,
            LabPhase::Reading { .. } => LabInput::Scanning,
            LabPhase::Failed { .. } => LabInput::Failed,
            LabPhase::Proposal(p) => LabInput::Proposal {
                family: p.kind.family(),
                has_items: !p.items.is_empty(),
                caret_item: (key.name == "enter")
                    .then(|| self.lab_caret_item(cx))
                    .flatten(),
            },
            LabPhase::Walking { proposal, .. } => LabInput::Walking(proposal.kind.family()),
        };
        InputContext {
            overlay: (&self.ui.overlay).into(),
            focus: self.current_focus_target(w, cx),
            vim: VimInput {
                mode: ed.doc().vim_mode(),
                pending: matches!(key.name, "escape" | "[") && !ed.doc().vim_pending().is_empty(),
            },
            lab,
            lab_menu: self.ui.lab_menu.is_some(),
            alternatives: self.ui.left_drawer.is_some(),
            right_drawer: self.ui.right_drawer != RightDrawer::None,
            has_inline_prediction: ed.has_inline_prediction(),
            composing: ed.has_marked_text(),
            key,
            command,
        }
    }

    pub(crate) fn intercept_input(
        &mut self,
        ks: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Avoid a full focus snapshot for keys that cannot have a window intercept.
        let overlay = Overlay::from(&self.ui.overlay);
        if overlay != Overlay::ContextMenu
            && !self.ui.lab.is_open()
            && self.ui.left_drawer.is_none()
            && self.ui.right_drawer == RightDrawer::None
        {
            return;
        }
        let chord = self
            .ui
            .lab
            .is_open()
            .then(|| keystroke_to_chord(ks))
            .flatten();
        let cmd = command_for_scope(&self.prefs, &chord, "lab").map(str::to_owned);
        let decision = InputRouter::intercept(self.input_context(ks.into(), cmd.as_deref(), w, cx));
        if overlay == Overlay::ContextMenu {
            self.apply_overlay_input(decision, w, cx);
        } else if self.apply_window_input(decision, w, cx) {
            consume(w, cx);
        }
    }

    pub(crate) fn bubble_input(&mut self, ks: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        if !self.ui.lab.is_open()
            && self.ui.lab_menu.is_none()
            && self.ui.left_drawer.is_none()
            && self.ui.right_drawer == RightDrawer::None
        {
            return;
        }
        let walk_key = self.lab_card_view.read(cx).walk_key(&ks.key);
        let decision = InputRouter::bubble(self.input_context(ks.into(), None, w, cx), walk_key);
        if self.apply_window_input(decision, w, cx) {
            consume(w, cx);
        }
    }

    fn apply_window_input(
        &mut self,
        decision: InputDecision<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match decision {
            InputDecision::Consume => {}
            InputDecision::CloseAlternatives => {
                self.cancel_alt_ai();
                let effects = self.ui.close_alternatives();
                self.apply_effects(effects, w, cx);
                self.sync_workspace(cx);
                cx.notify();
            }
            InputDecision::CloseRightDrawer => {
                let cur_focus = self.current_focus_target(w, cx);
                let effects = self.ui.close_right_drawer(cur_focus);
                self.apply_effects(effects, w, cx);
                self.sync_workspace(cx);
                cx.notify();
            }
            InputDecision::CloseLabMenu => self.close_lab_menu(w, cx),
            InputDecision::LabEscape => self.lab_escape(w, cx),
            InputDecision::LabAction(action) => self.lab_card_action(action, w, cx),
            InputDecision::LabItem { index, shift } => {
                return self.handle_focused_lab_item_enter(index, shift, w, cx);
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn handle_overlay_key(
        &mut self,
        ks: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chord = keystroke_to_chord(ks);
        let cmd = command_for_scope(&self.prefs, &chord, "lab").map(str::to_owned);
        let decision = InputRouter::overlay((&self.ui.overlay).into(), ks.into(), cmd.as_deref());
        self.apply_overlay_input(decision, w, cx);
    }

    fn apply_overlay_input(
        &mut self,
        decision: InputDecision<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use InputDecision::*;
        match decision {
            Pass => return,
            Consume => {}
            Command(cmd) => {
                self.run_command(cmd, w, cx);
            }
            decision @ (CloseOverlay | CloseContextAndPass) => {
                self.handle_panel_action(PanelAction::CloseOverlays, w, cx);
                if decision == CloseContextAndPass {
                    return;
                }
            }
            PickerStep(dir) => {
                if matches!(self.ui.overlay, ActiveOverlay::Palette(_)) {
                    self.step_palette(dir.forward(), cx);
                } else {
                    self.step_picker(dir.forward(), cx);
                }
                cx.notify();
            }
            Link(key) => {
                if let ActiveOverlay::Link(st) = &self.ui.overlay {
                    let action = match key {
                        LinkKey::Set => PanelAction::SetLink(st.url.clone()),
                        LinkKey::Remove => PanelAction::RemoveLink,
                    };
                    self.handle_panel_action(action, w, cx);
                }
            }
            Menu(key) => {
                if !self.apply_overlay_menu_key(key, w, cx) {
                    return;
                }
            }
            _ => return,
        }
        consume(w, cx);
    }

    fn apply_overlay_menu_key(
        &mut self,
        key: MenuKey,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match &mut self.ui.overlay {
            ActiveOverlay::ContextMenu { menu, selected } => {
                let enabled = [
                    menu.has_target,
                    menu.has_target,
                    menu.can_ghost,
                    menu.can_stash,
                ];
                match key {
                    MenuKey::Step(dir) => {
                        if let Some(next) =
                            crate::design::menu::step(enabled, *selected, dir.forward())
                        {
                            *selected = next;
                        }
                        cx.notify();
                    }
                    MenuKey::Activate => {
                        if let Some((&cmd, true)) = crate::ui::context_menu::COMMANDS
                            .get(*selected)
                            .zip(enabled.get(*selected).copied())
                        {
                            self.handle_panel_action(PanelAction::RunCommand(cmd.into()), w, cx);
                        }
                    }
                    _ => return false,
                }
                true
            }
            ActiveOverlay::Share { selected } => {
                let selected = *selected;
                let rows = self.share_rows(cx);
                let next = match key {
                    MenuKey::Step(dir) => crate::design::menu::step(
                        rows.iter().map(|row| row.enabled),
                        selected,
                        dir.forward(),
                    ),
                    MenuKey::First => rows.iter().position(|row| row.enabled),
                    MenuKey::Last => rows.iter().rposition(|row| row.enabled),
                    MenuKey::Activate => {
                        if let Some(row) = rows.get(selected).filter(|row| row.enabled) {
                            if row.id == "export" {
                                self.run_command("source", w, cx);
                            } else {
                                self.handle_panel_action(
                                    PanelAction::ShareTo(row.id.clone()),
                                    w,
                                    cx,
                                );
                            }
                        }
                        return true;
                    }
                };
                if let Some(next) = next {
                    self.ui.overlay = ActiveOverlay::Share { selected: next };
                    cx.notify();
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

fn consume(w: &mut Window, cx: &mut App) {
    w.prevent_default();
    cx.stop_propagation();
}
