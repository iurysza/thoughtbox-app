//! Pure UI state machines (Functional Core, zero GPUI dependencies).
//!
//! Replaces parallel boolean flags (`panel_open`, `overflow_open`, `review_open`,
//! `palette_open`, `shortcuts_open`, `settings_open`, `source_open`, `share_open`,
//! `link_open`, `context_menu`, `lab_open`, `lab_scanning`) with explicit
//! discriminated unions so invalid UI states are unrepresentable.

use crate::studio::Suggestion;

/// Settings modal navigation tabs matching `32-settings-general.png` through `35-settings-appearance.png`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    General,
    Appearance,
    Ai,
    Shortcuts,
}

impl SettingsTab {
    pub const ALL: [Self; 4] = [Self::General, Self::Appearance, Self::Ai, Self::Shortcuts];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Ai => "AI",
            Self::Shortcuts => "Shortcuts",
        }
    }
}

/// UI state for the tabbed Settings modal.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsState {
    pub tab: SettingsTab,
    pub sound_enabled: bool,
    pub recording_command: Option<String>,
    pub ai_provider: String,
    pub ai_model: String,
    pub ai_endpoint: String,
    pub ai_key_configured: bool,
    pub ai_status: Option<String>,
    pub update_status: Option<String>,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            tab: SettingsTab::General,
            sound_enabled: true,
            recording_command: None,
            ai_provider: "offline".to_string(),
            ai_model: "offline-studio".to_string(),
            ai_endpoint: "https://api.openai.com/v1".to_string(),
            ai_key_configured: false,
            ai_status: None,
            update_status: None,
        }
    }
}

/// UI state for the left-hand Alternatives sidebar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlternativesPanelState {
    pub draft_input: String,
    pub ai_loading: bool,
    pub status_message: Option<String>,
}

/// UI state for The Lab floating bar, walk-through card, and scan beam.
#[derive(Clone, Debug, PartialEq)]
pub struct LabState {
    pub mode: String,
    pub trim_percent: u32,
    pub suggestions: Vec<Suggestion>,
    pub walk_index: Option<usize>,
    pub scanning: bool,
    pub scan_y: f32,
    pub scope_words: Option<usize>,
    pub total_words: usize,
}

impl Default for LabState {
    fn default() -> Self {
        Self {
            mode: "trim".to_string(),
            trim_percent: 10,
            suggestions: Vec::new(),
            walk_index: None,
            scanning: false,
            scan_y: 260.0,
            scope_words: None,
            total_words: 0,
        }
    }
}

/// UI state for the Command Palette modal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected_index: usize,
}

/// UI state for the inline Link popover (`10-links.png`).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkPopoverState {
    pub url: String,
    pub has_existing_link: bool,
    pub x: f32,
    pub y: f32,
    pub error: Option<String>,
}

impl Default for LinkPopoverState {
    fn default() -> Self {
        Self {
            url: String::new(),
            has_existing_link: false,
            x: 320.0,
            y: 200.0,
            error: None,
        }
    }
}

/// Active export preview format tab (`15-export.png`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFormat {
    #[default]
    Markdown,
    PlainText,
    RichText,
}

/// UI state for the Export / Source overlay (`15-export.png`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceOverlayState {
    pub format: ExportFormat,
    pub copied: bool,
    pub trimmed: bool,
}

/// UI state for the right-click Context Menu.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuState {
    pub x: f32,
    pub y: f32,
    pub target_label: Option<String>,
    pub has_target: bool,
    pub is_ghosted: bool,
    pub can_ghost: bool,
    pub can_stash: bool,
}

impl Default for ContextMenuState {
    fn default() -> Self {
        Self {
            x: 240.0,
            y: 240.0,
            target_label: None,
            has_target: false,
            is_ghosted: false,
            can_ghost: false,
            can_stash: false,
        }
    }
}

/// Mutually exclusive side drawer state (matches original `panels.css` / `review.css`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ActiveDrawer {
    #[default]
    None,
    Alternatives(AltPanelState),
    Overflow,
    Review,
}

/// Pure state machine for the Alternatives sidebar (matches `web/src/doc/panel-state.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AltPanelState {
    pub vid: String,
    pub phase: AltPanelPhase,
    pub draft_row: bool,
    pub focused_row: usize,
    pub status_message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltPanelPhase {
    Browsing,
    AskingAi,
}

impl AltPanelState {
    pub fn open(vid: String, single_variant: bool) -> Self {
        Self {
            vid,
            phase: AltPanelPhase::Browsing,
            draft_row: single_variant,
            focused_row: usize::from(single_variant),
            status_message: None,
        }
    }

    pub fn is_asking(&self) -> bool {
        self.phase == AltPanelPhase::AskingAi
    }

    /// Moves focused row by `delta` (`-1` or `+1`), clamping to `0..row_count` without wrapping.
    pub fn step_row(&mut self, delta: isize, row_count: usize) -> usize {
        let max_idx = row_count.saturating_sub(1);
        let next = if delta < 0 {
            self.focused_row.saturating_sub(delta.unsigned_abs())
        } else {
            self.focused_row.saturating_add(delta as usize).min(max_idx)
        };
        self.focused_row = next;
        next
    }
}

/// Key-routing policy enforced by an open overlay (`ORIGINAL-BEHAVIOUR.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKeyPolicy {
    /// Command Palette: swallows all keys except native `Cmd+Q/W/,/M/H` and Palette's own controls.
    SwallowExceptNative,
    /// Cards / Export / Share / Link / ContextMenu: Esc closes, global keymap still runs.
    AllowGlobals,
}

/// Mutually exclusive modal/popover overlay (matches `web/src/doc/overlays.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ActiveOverlay {
    #[default]
    None,
    Palette(CommandPaletteState),
    Shortcuts,
    SettingsModal(SettingsState),
    Source(SourceOverlayState),
    Share {
        selected: usize,
    },
    Link(LinkPopoverState),
    ContextMenu {
        menu: ContextMenuState,
        selected: usize,
    },
}

impl ActiveOverlay {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn key_policy(&self) -> OverlayKeyPolicy {
        match self {
            Self::Palette(_) => OverlayKeyPolicy::SwallowExceptNative,
            Self::None
            | Self::Shortcuts
            | Self::SettingsModal(_)
            | Self::Source(_)
            | Self::Share { .. }
            | Self::Link(_)
            | Self::ContextMenu { .. } => OverlayKeyPolicy::AllowGlobals,
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Palette(_) => "palette",
            Self::Shortcuts => "shortcuts",
            Self::SettingsModal(_) => "settings",
            Self::Source(_) => "source",
            Self::Share { .. } => "share",
            Self::Link(_) => "link",
            Self::ContextMenu { .. } => "context",
        }
    }
}

/// Explicit state machine for The Lab (closed, scanning, showing marks, or walking suggestions).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LabPhase {
    #[default]
    Closed,
    Scanning {
        mode: String,
        trim_percent: u32,
    },
    Active {
        mode: String,
        trim_percent: u32,
        suggestions: Vec<Suggestion>,
        walk_index: Option<usize>,
        scope_words: Option<usize>,
        total_words: usize,
    },
}

impl LabPhase {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn is_scanning(&self) -> bool {
        matches!(self, Self::Scanning { .. })
    }

    pub fn mode(&self) -> &str {
        match self {
            Self::Closed => "trim",
            Self::Scanning { mode, .. } | Self::Active { mode, .. } => mode.as_str(),
        }
    }

    pub fn trim_percent(&self) -> u32 {
        match self {
            Self::Closed => 10,
            Self::Scanning { trim_percent, .. } | Self::Active { trim_percent, .. } => {
                *trim_percent
            }
        }
    }

    pub fn suggestions(&self) -> &[Suggestion] {
        match self {
            Self::Active { suggestions, .. } => suggestions.as_slice(),
            _ => &[],
        }
    }

    pub fn walk_index(&self) -> Option<usize> {
        match self {
            Self::Active { walk_index, .. } => *walk_index,
            _ => None,
        }
    }
}

/// Logical focus owner across the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusTarget {
    #[default]
    Editor,
    AlternativesRow(usize),
    OverflowField,
    PaletteField,
    LinkField,
    OverlayCard,
}

/// Single coherent UI state for one document window.
#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    pub read: bool,
    pub alternates_on: bool,
    pub drawer: ActiveDrawer,
    pub overlay: ActiveOverlay,
    pub lab: LabPhase,
    /// Focus target remembered before an overlay opened, restored when it closes.
    pub saved_focus: FocusTarget,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            read: false,
            alternates_on: true,
            drawer: ActiveDrawer::None,
            overlay: ActiveOverlay::None,
            lab: LabPhase::Closed,
            saved_focus: FocusTarget::Editor,
        }
    }
}

/// Side effect requested by a pure state transition (executed by the shell).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiEffect {
    Focus(FocusTarget),
    ReleaseSingletonGroup(String),
}

impl UiState {
    pub fn set_read(&mut self, read: bool) -> Vec<UiEffect> {
        self.read = read;
        let mut effects = Vec::new();
        if read {
            if let ActiveDrawer::Alternatives(alt) =
                std::mem::replace(&mut self.drawer, ActiveDrawer::None)
            {
                effects.push(UiEffect::ReleaseSingletonGroup(alt.vid));
            }
            self.lab = LabPhase::Closed;
            if matches!(self.overlay, ActiveOverlay::Share { .. }) {
                self.overlay = ActiveOverlay::None;
            }
            effects.push(UiEffect::Focus(FocusTarget::Editor));
        }
        effects
    }

    pub fn open_alternatives(&mut self, vid: String, single_variant: bool) -> Vec<UiEffect> {
        let mut effects = Vec::new();
        if let ActiveDrawer::Alternatives(prev) = &self.drawer
            && prev.vid != vid
        {
            effects.push(UiEffect::ReleaseSingletonGroup(prev.vid.clone()));
        }
        self.read = false;
        self.overlay = ActiveOverlay::None;
        self.drawer = ActiveDrawer::Alternatives(AltPanelState::open(vid, single_variant));
        let target = if single_variant {
            FocusTarget::AlternativesRow(1)
        } else {
            FocusTarget::AlternativesRow(0)
        };
        effects.push(UiEffect::Focus(target));
        effects
    }

    pub fn close_drawer(&mut self) -> Vec<UiEffect> {
        let mut effects = Vec::new();
        if let ActiveDrawer::Alternatives(alt) =
            std::mem::replace(&mut self.drawer, ActiveDrawer::None)
        {
            effects.push(UiEffect::ReleaseSingletonGroup(alt.vid));
        }
        effects.push(UiEffect::Focus(FocusTarget::Editor));
        effects
    }

    pub fn toggle_overflow(&mut self) -> Vec<UiEffect> {
        if matches!(self.drawer, ActiveDrawer::Overflow) {
            self.drawer = ActiveDrawer::None;
            return Vec::new();
        }
        let mut effects = Vec::new();
        if let ActiveDrawer::Alternatives(alt) = &self.drawer {
            effects.push(UiEffect::ReleaseSingletonGroup(alt.vid.clone()));
            effects.push(UiEffect::Focus(FocusTarget::Editor));
        }
        self.read = false;
        self.drawer = ActiveDrawer::Overflow;
        // Per ORIGINAL-BEHAVIOUR.md §1, opening Overflow does NOT move focus away from Editor.
        effects
    }

    pub fn toggle_review(&mut self) -> Vec<UiEffect> {
        if matches!(self.drawer, ActiveDrawer::Review) {
            self.drawer = ActiveDrawer::None;
            return Vec::new();
        }
        let mut effects = Vec::new();
        if let ActiveDrawer::Alternatives(alt) = &self.drawer {
            effects.push(UiEffect::ReleaseSingletonGroup(alt.vid.clone()));
            effects.push(UiEffect::Focus(FocusTarget::Editor));
        }
        self.read = false;
        self.drawer = ActiveDrawer::Review;
        effects
    }

    pub fn open_overlay(
        &mut self,
        next: ActiveOverlay,
        current_focus: FocusTarget,
    ) -> Vec<UiEffect> {
        if !self.overlay.is_open() {
            self.saved_focus = current_focus;
        }
        self.overlay = next;
        // Overlay focus entry is owned by `design::focus::Scope` + `autofocus`,
        // avoiding any competing `UiEffect::Focus` race with the focus trap.
        Vec::new()
    }

    pub fn close_overlay(&mut self) -> Vec<UiEffect> {
        if !self.overlay.is_open() {
            return Vec::new();
        }
        self.overlay = ActiveOverlay::None;
        let restore = match &self.drawer {
            ActiveDrawer::Alternatives(_) => match self.saved_focus {
                FocusTarget::AlternativesRow(i) => FocusTarget::AlternativesRow(i),
                _ => FocusTarget::AlternativesRow(0),
            },
            ActiveDrawer::Overflow => match self.saved_focus {
                FocusTarget::OverflowField => FocusTarget::OverflowField,
                _ => FocusTarget::Editor,
            },
            _ => FocusTarget::Editor,
        };
        vec![UiEffect::Focus(restore)]
    }

    pub fn active_alternatives(&self) -> Option<&AltPanelState> {
        match &self.drawer {
            ActiveDrawer::Alternatives(s) => Some(s),
            _ => None,
        }
    }

    pub fn active_alternatives_mut(&mut self) -> Option<&mut AltPanelState> {
        match &mut self.drawer {
            ActiveDrawer::Alternatives(s) => Some(s),
            _ => None,
        }
    }

    pub fn settings_tab(&self) -> SettingsTab {
        match &self.overlay {
            ActiveOverlay::SettingsModal(s) => s.tab,
            _ => SettingsTab::General,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawers_are_strictly_mutually_exclusive_and_release_singletons() {
        let mut ui = UiState::default();
        let fx = ui.open_alternatives("g1".into(), true);
        assert!(matches!(ui.drawer, ActiveDrawer::Alternatives(_)));
        assert_eq!(fx, vec![UiEffect::Focus(FocusTarget::AlternativesRow(1))]);

        let fx2 = ui.toggle_overflow();
        assert_eq!(ui.drawer, ActiveDrawer::Overflow);
        assert_eq!(
            fx2,
            vec![
                UiEffect::ReleaseSingletonGroup("g1".into()),
                UiEffect::Focus(FocusTarget::Editor)
            ]
        );

        let fx3 = ui.toggle_review();
        assert_eq!(ui.drawer, ActiveDrawer::Review);
        assert!(fx3.is_empty());
    }

    #[test]
    fn alternatives_row_step_clamps_without_wrapping() {
        let mut alt = AltPanelState::open("g1".into(), true);
        assert_eq!(alt.focused_row, 1);
        assert_eq!(alt.step_row(-1, 2), 0);
        assert_eq!(alt.step_row(-1, 2), 0);
        assert_eq!(alt.step_row(1, 2), 1);
        assert_eq!(alt.step_row(1, 2), 1);
    }

    #[test]
    fn overlays_save_and_restore_previous_focus() {
        let mut ui = UiState::default();
        ui.open_alternatives("g1".into(), false);

        let fx = ui.open_overlay(
            ActiveOverlay::Palette(CommandPaletteState::default()),
            FocusTarget::AlternativesRow(2),
        );
        assert!(fx.is_empty());
        assert_eq!(ui.overlay.kind_name(), "palette");

        // Opening another overlay replaces the first without clobbering saved_focus.
        let fx2 = ui.open_overlay(ActiveOverlay::Shortcuts, FocusTarget::PaletteField);
        assert!(fx2.is_empty());
        assert_eq!(ui.overlay.kind_name(), "shortcuts");

        let fx3 = ui.close_overlay();
        assert!(!ui.overlay.is_open());
        assert_eq!(fx3, vec![UiEffect::Focus(FocusTarget::AlternativesRow(2))]);
    }

    #[test]
    fn read_mode_closes_drawers_and_lab() {
        let mut ui = UiState::default();
        ui.open_alternatives("g9".into(), true);
        ui.lab = LabPhase::Scanning {
            mode: "trim".into(),
            trim_percent: 20,
        };

        let fx = ui.set_read(true);
        assert!(ui.read);
        assert_eq!(ui.drawer, ActiveDrawer::None);
        assert_eq!(ui.lab, LabPhase::Closed);
        assert_eq!(
            fx,
            vec![
                UiEffect::ReleaseSingletonGroup("g9".into()),
                UiEffect::Focus(FocusTarget::Editor)
            ]
        );
    }

    #[test]
    fn overflow_and_review_never_steal_editor_focus() {
        let mut ui = UiState::default();
        assert!(ui.toggle_overflow().is_empty());
        assert_eq!(ui.drawer, ActiveDrawer::Overflow);
        assert!(ui.toggle_review().is_empty());
        assert_eq!(ui.drawer, ActiveDrawer::Review);
        assert!(ui.toggle_review().is_empty());
        assert_eq!(ui.drawer, ActiveDrawer::None);
    }
}
