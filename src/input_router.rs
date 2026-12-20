//! Keyboard ownership, independent of GPUI. Intercept owns keys that must beat
//! GPUI actions (Context Menu, active Lab, Alternatives with editor focus).
//! Focused overlays and widgets can then handle keys locally. The root only
//! sees unhandled keys; moving its fallback into intercept would change Vim and IME behavior.

use editor::VimMode;

use crate::lab::{
    CardActionKind, LabFamily, LabMenuKey, LabScopeChoice, MENU_PASS_COMMANDS, WalkCommand,
};
use crate::state::FocusTarget;
use crate::ui::DrawerVisibility;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InputKey<'a> {
    pub name: &'a str,
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub function: bool,
}

impl InputKey<'_> {
    pub fn unmodified(self) -> bool {
        !self.cmd && !self.ctrl && !self.alt
    }

    pub fn plain(self) -> bool {
        self.unmodified() && !self.shift
    }

    fn cmd_only(self) -> bool {
        self.cmd && !self.ctrl && !self.alt && !self.shift
    }

    fn ctrl_only(self) -> bool {
        self.ctrl && !self.cmd && !self.alt && !self.shift
    }

    pub fn tab_direction(self) -> Option<Direction> {
        (self.unmodified() && self.name == "tab").then_some(Direction::from_forward(!self.shift))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Previous,
    Next,
}

impl Direction {
    fn from_forward(forward: bool) -> Self {
        if forward { Self::Next } else { Self::Previous }
    }

    pub fn forward(self) -> bool {
        self == Self::Next
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Overlay {
    #[default]
    None,
    Palette,
    ThemePicker,
    FontPicker,
    Shortcuts,
    LabGuide,
    Source,
    Link {
        existing: bool,
    },
    Share,
    ContextMenu,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum LabInput {
    #[default]
    Idle,
    Scanning,
    Failed,
    Proposal {
        family: LabFamily,
        has_items: bool,
        caret_item: Option<usize>,
    },
    Walking(LabFamily),
}

impl LabInput {
    fn active(self) -> bool {
        !matches!(self, Self::Idle)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VimInput {
    pub mode: VimMode,
    pub pending: bool,
}

impl VimInput {
    fn modal(self) -> bool {
        matches!(
            self.mode,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        )
    }

    fn escape_first(self) -> bool {
        self.pending
            || matches!(
                self.mode,
                VimMode::Insert | VimMode::Visual | VimMode::VisualLine
            )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct InputContext<'a> {
    pub overlay: Overlay,
    pub focus: FocusTarget,
    pub vim: VimInput,
    pub lab: LabInput,
    pub lab_menu: bool,
    pub alternatives: bool,
    pub right_drawer: bool,
    pub has_inline_prediction: bool,
    pub composing: bool,
    pub key: InputKey<'a>,
    pub command: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PredictionKey {
    Accept,
    Dismiss,
    Trigger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuKey {
    Step(Direction),
    First,
    Last,
    Activate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkKey {
    Set,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewKey {
    Step(Direction),
    Apply,
    Resolve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputDecision<'a> {
    Pass,
    Consume,
    InsertTab,
    TableTab(Direction),
    Command(&'a str),
    CloseOverlay,
    CloseContextAndPass,
    PickerStep(Direction),
    Menu(MenuKey),
    Link(LinkKey),
    Review(ReviewKey),
    CloseAlternatives,
    CloseRightDrawer,
    OverflowUse,
    CloseLabMenu,
    LabEscape,
    LabAction(CardActionKind),
    LabItem { index: usize, shift: bool },
    Prediction(PredictionKey),
    Vim,
    SettingsEscape,
    SettingsFind,
}

/// Unified popover list navigation (`↑/↓`, `Ctrl+N`/`Ctrl+P`, `Ctrl+J`/`Ctrl+K`) shared
/// across Command Palette, QuickPicker, Lab Menu, Context Menu, and Share Popover.
pub(crate) struct ListNav;

impl ListNav {
    pub fn step(k: InputKey<'_>) -> Option<Direction> {
        if k.plain() {
            match k.name {
                "down" => Some(Direction::Next),
                "up" => Some(Direction::Previous),
                _ => None,
            }
        } else if k.ctrl_only() {
            match k.name {
                "n" | "j" => Some(Direction::Next),
                "p" | "k" => Some(Direction::Previous),
                _ => None,
            }
        } else {
            None
        }
    }

    pub fn step_chord(chord: &str) -> Option<Direction> {
        match chord {
            "Down" | "Ctrl+N" | "Ctrl+J" => Some(Direction::Next),
            "Up" | "Ctrl+P" | "Ctrl+K" => Some(Direction::Previous),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverflowEscAction {
    /// Transition Vim Insert / Visual / VisualLine / pending back to Normal.
    VimEscape,
    /// Clear/collapse an active text selection without closing Overflow.
    ClearSelection,
    /// Close the Overflow sidebar and return focus to the main editor.
    CloseDrawer,
}

pub(crate) struct InputRouter;

impl InputRouter {
    pub fn intercept(ctx: InputContext<'_>) -> InputDecision<'_> {
        use InputDecision::*;
        let k = ctx.key;
        if ctx.overlay == Overlay::ContextMenu {
            return Self::overlay(ctx.overlay, k, ctx.command);
        }
        if ctx.overlay != Overlay::None || ctx.lab_menu {
            return Pass;
        }
        if ctx.alternatives {
            return if !ctx.lab.active()
                && ctx.focus == FocusTarget::Editor
                && k.plain()
                && k.name == "escape"
            {
                CloseAlternatives
            } else {
                Pass
            };
        }
        if !ctx.lab.active() {
            return if ctx.right_drawer
                && ctx.focus == FocusTarget::Editor
                && !ctx.composing
                && k.plain()
                && k.name == "escape"
                && !ctx.vim.escape_first()
                && !(ctx.vim.mode == VimMode::Off && ctx.has_inline_prediction)
            {
                CloseRightDrawer
            } else {
                Pass
            };
        }
        if !matches!(ctx.focus, FocusTarget::Editor | FocusTarget::LabCard) || ctx.composing {
            return Pass;
        }
        let walking = matches!(ctx.lab, LabInput::Walking(_));
        match (ctx.command, ctx.lab) {
            (
                Some("lab.apply"),
                LabInput::Proposal {
                    family: LabFamily::Trim | LabFamily::Typos,
                    ..
                }
                | LabInput::Walking(LabFamily::Trim | LabFamily::Typos),
            ) => return LabAction(CardActionKind::ApplyAll),
            (Some("lab.walk"), LabInput::Proposal { .. }) => {
                return LabAction(CardActionKind::Walk);
            }
            (Some("lab.walk"), LabInput::Walking(_)) => {
                return LabAction(CardActionKind::Step(WalkCommand::Next));
            }
            _ => {}
        }
        let escape = k.name == "escape" && k.plain();
        if !walking && ctx.vim.escape_first() && (escape || k.name == "[" && k.ctrl_only()) {
            return Pass;
        }
        if ctx.vim.modal()
            && k.name == "enter"
            && k.unmodified()
            && let LabInput::Proposal {
                family,
                caret_item: Some(index),
                ..
            } = ctx.lab
            && (!k.shift || family == LabFamily::Typos)
        {
            return LabItem {
                index,
                shift: k.shift,
            };
        }
        if k.unmodified()
            && let LabInput::Walking(family) = ctx.lab
            && let Some(step) = WalkCommand::from_key(k.name, family)
        {
            return LabAction(CardActionKind::Step(step));
        }
        if !k.plain() {
            return Pass;
        }
        if escape {
            return LabEscape;
        }
        match ctx.lab {
            LabInput::Walking(family) => WalkCommand::from_key(k.name, family)
                .map_or(Consume, |step| LabAction(CardActionKind::Step(step))),
            LabInput::Proposal {
                has_items: true, ..
            } if ctx.vim.mode != VimMode::Insert => match k.name {
                "n" => LabAction(CardActionKind::Walk),
                "p" => LabAction(CardActionKind::WalkLast),
                _ => Pass,
            },
            _ => Pass,
        }
    }

    /// Some modified Lab keys reach the root; modified Esc retains its bubble-only behavior.
    pub fn bubble(ctx: InputContext<'_>, walk_key: Option<CardActionKind>) -> InputDecision<'_> {
        use InputDecision::*;
        if ctx.overlay != Overlay::None {
            return Pass;
        }
        if matches!(ctx.lab, LabInput::Walking(_))
            && !ctx.lab_menu
            && !ctx.alternatives
            && matches!(ctx.focus, FocusTarget::Editor | FocusTarget::LabCard)
            && ctx.key.unmodified()
            && let Some(action) = walk_key
        {
            return LabAction(action);
        }
        if ctx.key.name != "escape" {
            return Pass;
        }
        if ctx.lab_menu {
            CloseLabMenu
        } else if ctx.lab.active() {
            LabEscape
        } else if ctx.alternatives {
            CloseAlternatives
        } else if ctx.right_drawer && ctx.key.plain() && ctx.focus != FocusTarget::OverflowField {
            CloseRightDrawer
        } else {
            Pass
        }
    }

    pub fn overlay<'a>(
        overlay: Overlay,
        k: InputKey<'_>,
        command: Option<&'a str>,
    ) -> InputDecision<'a> {
        use InputDecision::*;
        if k.plain() && k.name == "escape" {
            return CloseOverlay;
        }
        match overlay {
            Overlay::Palette | Overlay::ThemePicker | Overlay::FontPicker => {
                if overlay == Overlay::Palette && command == Some("palette") {
                    return CloseOverlay;
                }
                if overlay != Overlay::Palette
                    && let Some(cmd @ ("view.pickTheme" | "view.pickFont" | "palette")) = command
                {
                    return Command(cmd);
                }
                if let Some(dir) = ListNav::step(k) {
                    return PickerStep(dir);
                }
                if command == Some("settings") {
                    return Command("settings");
                }
                return if palette_passthrough(k) {
                    Pass
                } else {
                    Consume
                };
            }
            Overlay::Link { existing } => {
                if command == Some("link") {
                    return CloseOverlay;
                }
                if k.cmd_only() {
                    match k.name {
                        "enter" | "return" => return Link(LinkKey::Set),
                        "backspace" if existing => return Link(LinkKey::Remove),
                        _ => {}
                    }
                }
            }
            Overlay::ContextMenu => {
                if let Some(dir) = ListNav::step(k) {
                    return Menu(MenuKey::Step(dir));
                }
                return if k.plain() && matches!(k.name, "enter" | "return") {
                    Menu(MenuKey::Activate)
                } else {
                    CloseContextAndPass
                };
            }
            Overlay::Share => {
                if let Some(dir) = ListNav::step(k) {
                    return Menu(MenuKey::Step(dir));
                }
                if k.plain() {
                    match k.name {
                        "home" => return Menu(MenuKey::First),
                        "end" => return Menu(MenuKey::Last),
                        "enter" | "return" | "space" => return Menu(MenuKey::Activate),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        match command {
            Some(
                cmd @ ("palette" | "source" | "shortcuts" | "settings" | "read" | "link" | "share"
                | "view.pickTheme" | "view.pickFont"),
            ) => Command(cmd),
            Some(cmd @ ("overflow" | "review" | "lab")) if overlay == Overlay::None => Command(cmd),
            _ => Pass,
        }
    }

    pub fn editor<'a>(
        k: InputKey<'_>,
        vim: VimInput,
        composing: bool,
        has_inline_prediction: bool,
        in_table: bool,
        overflow_drawer: DrawerVisibility,
        command: Option<&'a str>,
    ) -> InputDecision<'a> {
        use InputDecision::*;
        if composing {
            return Pass;
        }
        if !vim.modal() {
            if has_inline_prediction && k.plain() && k.name == "tab" {
                return Prediction(PredictionKey::Accept);
            }
            if has_inline_prediction && vim.mode == VimMode::Off && k.plain() && k.name == "escape"
            {
                return Prediction(PredictionKey::Dismiss);
            }
            if (k.alt && !k.cmd && !k.ctrl && !k.shift && k.name == "escape")
                || (k.plain() && k.name == "f5")
            {
                return Prediction(PredictionKey::Trigger);
            }
        }
        let vim_priority = vim.modal()
            && (k.ctrl_only() && matches!(k.name, "u" | "d" | "r" | "[")
                || k.tab_direction().is_some());
        if !vim_priority && let Some(cmd) = command {
            if cmd == "use" && !overflow_drawer.is_visible() {
                return Consume;
            }
            return Command(cmd);
        }
        if !vim.modal()
            && let Some(dir) = k.tab_direction()
        {
            if in_table {
                return TableTab(dir);
            }
            return if dir.forward() { InsertTab } else { Consume };
        }
        if vim.modal()
            || vim.mode == VimMode::Insert
                && ((k.name == "escape" && k.plain())
                    || k.ctrl_only() && matches!(k.name, "[" | "w"))
        {
            Vim
        } else {
            Pass
        }
    }

    pub fn sidebar<'a>(
        focus: FocusTarget,
        k: InputKey<'_>,
        chord: Option<&str>,
        command: Option<&'a str>,
    ) -> InputDecision<'a> {
        use InputDecision::*;
        if matches!(focus, FocusTarget::AlternativesRow(_)) && k.name == "escape" {
            return CloseAlternatives;
        }
        if focus == FocusTarget::OverflowField && command == Some("use") {
            return OverflowUse;
        }
        if k.unmodified()
            || matches!(
                chord,
                Some("Cmd+A" | "Cmd+C" | "Cmd+V" | "Cmd+X" | "Cmd+Z" | "Cmd+Shift+Z")
            )
        {
            return Pass;
        }
        match command {
            Some(cmd) if cmd != "use" => Command(cmd),
            _ => Pass,
        }
    }

    /// Keyboard routing when the Review sidebar itself has focus (`FocusTarget::ReviewPanel`).
    /// Supports `↑/↓`/`j/k`/`Ctrl+N/P/J/K` card navigation, plain `Return` to apply the active
    /// suggestion (matching the card's `↩` badge), `e` to resolve, `Esc` to close the drawer,
    /// and global commands (including `Cmd+Z` / `Cmd+Shift+Z` undo/redo).
    pub fn review_panel<'a>(k: InputKey<'_>, command: Option<&'a str>) -> InputDecision<'a> {
        use InputDecision::*;
        if k.plain() && k.name == "escape" {
            return CloseRightDrawer;
        }
        if let Some(dir) = ListNav::step(k) {
            return Review(ReviewKey::Step(dir));
        }
        if k.plain() {
            match k.name {
                "j" => return Review(ReviewKey::Step(Direction::Next)),
                "k" => return Review(ReviewKey::Step(Direction::Previous)),
                "enter" | "return" => return Review(ReviewKey::Apply),
                "e" => return Review(ReviewKey::Resolve),
                _ => {}
            }
        }
        match command {
            Some(cmd) if cmd != "use" => Command(cmd),
            _ => Pass,
        }
    }

    pub fn lab_menu(can_toggle_scope: bool, chord: &str, command: Option<&str>) -> LabMenuKey {
        if let Some(dir) = ListNav::step_chord(chord) {
            return LabMenuKey::Row(if dir.forward() { 1 } else { -1 });
        }
        match chord {
            "Escape" => LabMenuKey::Close,
            "Tab" => LabMenuKey::Level(1),
            "Shift+Tab" => LabMenuKey::Level(-1),
            "Left" if can_toggle_scope => LabMenuKey::Scope(LabScopeChoice::Selection),
            "Right" if can_toggle_scope => LabMenuKey::Scope(LabScopeChoice::WholePiece),
            "Return" => LabMenuKey::Run,
            _ => match command {
                Some("lab") => LabMenuKey::Close,
                Some(cmd) if MENU_PASS_COMMANDS.contains(&cmd) => LabMenuKey::Pass,
                _ => LabMenuKey::Block,
            },
        }
    }

    pub fn lab_card<'a>(
        k: InputKey<'_>,
        walk_key: Option<CardActionKind>,
        command: Option<&'a str>,
    ) -> InputDecision<'a> {
        if k.name == "escape" {
            InputDecision::LabEscape
        } else if k.unmodified()
            && let Some(action) = walk_key
        {
            InputDecision::LabAction(action)
        } else {
            command
                .filter(|&cmd| cmd != "use")
                .map_or(InputDecision::Consume, InputDecision::Command)
        }
    }

    pub fn settings(k: InputKey<'_>, shortcuts: bool, chooser: bool) -> InputDecision<'static> {
        if k.name == "escape" && k.plain() && !k.function {
            InputDecision::SettingsEscape
        } else if k.name == "f" && k.cmd_only() && shortcuts {
            InputDecision::SettingsFind
        } else if chooser && k.tab_direction().is_some() {
            InputDecision::Consume
        } else {
            InputDecision::Pass
        }
    }

    pub fn overflow_escape(vim: VimInput, has_selection: bool) -> OverflowEscAction {
        if vim.mode != VimMode::Off {
            if vim.escape_first() {
                OverflowEscAction::VimEscape
            } else if has_selection {
                OverflowEscAction::ClearSelection
            } else {
                OverflowEscAction::CloseDrawer
            }
        } else if has_selection {
            OverflowEscAction::ClearSelection
        } else {
            OverflowEscAction::CloseDrawer
        }
    }

    pub fn shortcut_recording_cancel(k: InputKey<'_>) -> bool {
        k.name == "escape" && k.unmodified()
    }
}

fn palette_passthrough(k: InputKey<'_>) -> bool {
    (k.unmodified() && k.name != "tab")
        || (k.cmd
            && !k.ctrl
            && ((!k.alt
                && matches!(
                    k.name,
                    "q" | "w"
                        | "m"
                        | "h"
                        | "a"
                        | "c"
                        | "v"
                        | "x"
                        | "z"
                        | "left"
                        | "right"
                        | "backspace"
                ))
                || k.alt && k.name == "h"))
        || (k.alt
            && !k.ctrl
            && !k.cmd
            && matches!(k.name, "left" | "right" | "backspace" | "delete"))
        || (k.ctrl_only() && matches!(k.name, "a" | "e" | "w" | "h" | "d" | "b" | "f"))
}

#[cfg(test)]
#[path = "input_router_tests.rs"]
mod tests;
