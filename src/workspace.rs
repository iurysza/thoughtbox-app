//! Public read-only test seam (`Workspace`, `UiSnapshot`, `LineBox`) and the window shell state.

use std::ops::Range;
use std::time::Instant;

use gpui::{Entity, FocusHandle, ScrollHandle, Subscription, Window};

use crate::anim::Tween;
use crate::app::SharedApp;
use crate::control::review::ReviewItem;
use crate::design::dialog::DialogFocus;
#[cfg(feature = "test-support")]
pub use crate::editor_view::FrameStats;
pub use crate::editor_view::text::LineBox;
pub use crate::editor_view::{BlockSelection, EditorView};
use crate::panels::AlternativesPanelState;
use crate::prefs;
use crate::sound;
use crate::state::{ActiveDrawer, ActiveOverlay, FocusTarget, LabPhase, UiState};
use crate::storage;
use crate::text_field::TextField;

/// Read-only snapshot of the window's interactive UI state.
///
/// Used by headless GPUI E2E tests (`tests/ui_interactions.rs`) to assert on real
/// focus, overlay, scroll, selection, and layout geometry without touching internals.
#[derive(Debug, Clone, PartialEq)]
pub struct UiSnapshot {
    pub focus: FocusTarget,
    pub overlay: ActiveOverlay,
    pub drawer: ActiveDrawer,
    pub lab: LabPhase,
    pub markdown: String,
    pub selection: Range<usize>,
    pub caret: usize,
    pub editor_scroll_y: f32,
    pub overlay_scroll_y: Option<f32>,
    pub sidebar_selected: Option<usize>,
    pub visible_lines: Vec<LineBox>,
    pub block_selection: Option<BlockSelection>,
    pub selection_animating: bool,
    pub caret_alpha: f32,
    pub sidebar_input_text: Option<String>,
    #[cfg(feature = "test-support")]
    pub frame_stats: FrameStats,
    pub animating: bool,
}

/// Thin window shell coordinating the pure [`UiState`] machine, the [`EditorView`] entity,
/// focus-trapped overlays (`DialogFocus`), sidebars, and side effects (disk/sound/AI/workspace).
pub struct AppWindow {
    pub(crate) app: SharedApp,
    pub(crate) window_id: String,
    pub(crate) storage: Option<storage::Storage>,
    pub(crate) prefs: prefs::Prefs,
    pub(crate) ui: UiState,
    pub(crate) editor: Entity<EditorView>,
    pub(crate) _editor_sub: Subscription,
    pub(crate) overlay_focus: DialogFocus,
    pub(crate) drawer_focus: FocusHandle,
    pub(crate) palette_scroll: ScrollHandle,
    pub(crate) palette_field: Entity<TextField>,
    pub(crate) _palette_sub: Subscription,
    pub(crate) link_field: Entity<TextField>,
    pub(crate) _link_sub: Subscription,
    pub(crate) alt_field: Entity<TextField>,
    pub(crate) _alt_sub: Subscription,
    pub(crate) overflow_field: Entity<TextField>,
    pub(crate) _overflow_sub: Subscription,
    pub(crate) cached_reviews: Vec<ReviewItem>,
    pub(crate) cached_active_review: Option<String>,
    pub(crate) selected_overflow: Option<usize>,
    pub(crate) alts_state: AlternativesPanelState,
    pub(crate) lab_scan_started: Instant,
    pub(crate) panel_anim: Tween,
    pub(crate) overflow_anim: Tween,
    pub(crate) review_anim: Tween,
    pub(crate) overlay_anim: Tween,
    pub(crate) last_overlay_kind: &'static str,
    pub(crate) sound: sound::Sound,
    pub(crate) tone: sound::ToneSession<String>,
    pub(crate) caret_enabled: bool,
    pub(crate) message: String,
}

/// Public name for a Thought Box document window entity.
pub type Workspace = AppWindow;

impl Workspace {
    /// Captures a read-only, plain-data snapshot of the current UI state and layout.
    pub fn snapshot(&self, window: &Window, cx: &gpui::App) -> UiSnapshot {
        let ed = self.editor.read(cx);
        let overlay_scroll_y = match &self.ui.overlay {
            ActiveOverlay::Palette(_) => Some(-f32::from(self.palette_scroll.offset().y)),
            _ => None,
        };
        let sidebar_selected = match &self.ui.drawer {
            ActiveDrawer::Overflow => self.selected_overflow,
            ActiveDrawer::Alternatives(alt) => Some(alt.focused_row),
            _ => None,
        };
        let focus = self.current_focus_target(window, cx);
        let sidebar_input_text = match focus {
            FocusTarget::AlternativesRow(_) => Some(self.alt_field.read(cx).text().to_string()),
            FocusTarget::OverflowField => Some(self.overflow_field.read(cx).text().to_string()),
            _ => None,
        };
        let now = cx.background_executor().now();
        let animating = self.panel_anim.is_active_at(now)
            || self.overflow_anim.is_active_at(now)
            || self.review_anim.is_active_at(now)
            || self.overlay_anim.is_active_at(now);
        UiSnapshot {
            focus,
            overlay: self.ui.overlay.clone(),
            drawer: self.ui.drawer.clone(),
            lab: self.ui.lab.clone(),
            markdown: ed.doc().text().to_string(),
            selection: ed.doc().selection(),
            caret: ed.caret_offset(),
            editor_scroll_y: ed.scroll_y(),
            overlay_scroll_y,
            sidebar_selected,
            visible_lines: ed.visible_lines(),
            block_selection: ed.block_selection(),
            selection_animating: ed.is_selection_animating(cx),
            caret_alpha: ed.caret_alpha(window, cx),
            sidebar_input_text,
            #[cfg(feature = "test-support")]
            frame_stats: ed.frame_stats(),
            animating,
        }
    }
}
