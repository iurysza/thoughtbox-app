//! Public read-only test seam (`Workspace`, `UiSnapshot`, `LineBox`) and the window shell state.

use std::ops::Range;
use std::time::{Duration, Instant};

#[cfg(feature = "test-support")]
use gpui::{Bounds, Pixels};
use gpui::{Entity, FocusHandle, Subscription, Task, Window};

#[cfg(feature = "test-support")]
use crate::LinkPopoverGeometry;
use crate::app::SharedApp;
use crate::control::review::ReviewItem;
#[cfg(feature = "test-support")]
pub use crate::editor_view::FrameStats;
pub use crate::editor_view::text::LineBox;
pub use crate::editor_view::{BlockSelection, EditorView};
use crate::prefs;
use crate::sound;
use crate::state::{
    ActiveDrawer, ActiveOverlay, AltPanelState, AltScope, ChromeSnapshot, ExportFormat,
    FocusTarget, LabMenu, LabPhase, MenuRow, PaletteRow, PickerRow, RightDrawer, ShareRow,
    SidebarRow, UiState,
};
#[cfg(feature = "test-support")]
use crate::state::{DrawerMotion, OverlayMotion};
use crate::storage;
use crate::text_field::TextField;
use crate::ui::lab::{LabCardView, LabMenuView};
use crate::ui::{AlternativesPanel, OverflowPanel, ReviewPanel};
use crate::ui::{
    context_menu::{self, ContextMenu},
    export::Export,
    lab_guide::LabGuide,
    link::Link,
    overlay::{Kind, Motion},
    palette::Palette,
    picker::QuickPicker,
    share::Share,
    shortcuts::{self, Shortcuts},
};

/// Read-only snapshot of the window's interactive UI state.
///
/// Used by headless GPUI E2E tests (`tests/ui_interactions.rs`) to assert on real
/// focus, overlay, scroll, selection, and layout geometry without touching internals.
#[derive(Debug, Clone, PartialEq)]
pub struct UiSnapshot {
    pub focus: FocusTarget,
    pub overlay: ActiveOverlay,
    pub palette_rows: Vec<PaletteRow>,
    pub picker_rows: Vec<PickerRow>,
    #[cfg(feature = "test-support")]
    pub overlay_motion: OverlayMotion,
    pub share_items: Vec<ShareRow>,
    pub share_button_active: bool,
    pub shortcuts_rows: Vec<(String, String, String)>,
    pub export_stats: Option<String>,
    pub export_scroll_y: Option<f32>,
    #[cfg(feature = "test-support")]
    pub link_popover_geometry: Option<LinkPopoverGeometry>,
    #[cfg(feature = "test-support")]
    pub link_input_selection: Option<Range<usize>>,
    #[cfg(feature = "test-support")]
    pub overlay_controls: Vec<(String, Bounds<Pixels>)>,
    pub context_menu_items: Vec<MenuRow>,
    pub drawer: ActiveDrawer,
    pub left_drawer: Option<AltPanelState>,
    pub right_drawer: RightDrawer,
    pub lab: LabPhase,
    pub lab_menu: Option<LabMenu>,
    /// The bottom-chrome-free status line, if one is showing.
    pub status_message: Option<String>,
    /// Window top edge of the Lab card as painted (`None` while closed).
    pub lab_card_top: Option<f32>,
    /// Hint / reason line currently displayed on the Lab card (`None` while closed).
    pub lab_card_hint: Option<String>,
    /// Floating Lab reason tooltip text currently shown (`None` when hidden).
    pub lab_tooltip: Option<String>,
    /// Floating inline link hover tooltip text currently shown (`None` when hidden),
    /// formatted as `"{display_href} · ⌘Click"`.
    pub link_tooltip: Option<String>,
    pub markdown: String,
    pub selection: Range<usize>,
    pub caret: usize,
    /// Inline predictive ghost text currently shown right after the caret, if any.
    pub inline_prediction: Option<String>,
    pub editor_scroll_y: f32,
    pub overlay_scroll_y: Option<f32>,
    pub sidebar_selected: Option<usize>,
    pub sidebar_controls: Vec<String>,
    pub sidebar_rows: Vec<SidebarRow>,
    pub alternatives_scope: Option<AltScope>,
    pub review_open_count: usize,
    pub active_review_id: Option<String>,
    pub visible_lines: Vec<LineBox>,
    pub block_selection: Option<BlockSelection>,
    #[cfg(feature = "test-support")]
    pub selection_rects: Vec<Bounds<Pixels>>,
    pub selection_animating: bool,
    pub yank_flash_active: bool,
    pub smooth_scroll_active: bool,
    pub caret_alpha: f32,
    pub sidebar_input_text: Option<String>,
    #[cfg(feature = "test-support")]
    pub overflow_preview: Option<String>,
    #[cfg(feature = "test-support")]
    pub overflow_vim_mode: editor::VimMode,
    #[cfg(feature = "test-support")]
    pub overflow_selection: Range<usize>,
    #[cfg(feature = "test-support")]
    pub doc_can_undo: bool,
    #[cfg(feature = "test-support")]
    pub doc_rev: u64,
    #[cfg(feature = "test-support")]
    pub frame_stats: FrameStats,
    #[cfg(feature = "test-support")]
    pub drawer_motion: DrawerMotion,
    pub chrome: ChromeSnapshot,
    pub animating: bool,
}

/// Thin window shell coordinating the pure [`UiState`] machine, the [`EditorView`] entity,
/// focused overlay entities, sidebars, and side effects (disk/sound/AI/workspace).
pub struct AppWindow {
    pub(crate) app: SharedApp,
    pub(crate) window_id: String,
    pub(crate) storage: Option<storage::Storage>,
    pub(crate) draft_pending: bool,
    pub(crate) draft_task: Option<Task<()>>,
    pub(crate) draft_delay: Duration,
    pub(crate) _quit_sub: Subscription,
    pub(crate) word_count_cache: crate::chrome::WordCountCache,
    pub(crate) prefs: prefs::Prefs,
    pub(crate) applied_translucency: bool,
    pub(crate) ui: UiState,
    pub(crate) editor: Entity<EditorView>,
    pub(crate) _editor_sub: Subscription,
    /// Routes keys to the open context menu before editor keybindings see them.
    pub(crate) _context_menu_keys: Subscription,
    pub(crate) overlay_kind: Option<Kind>,
    pub(crate) overlay_return_focus: Option<FocusHandle>,
    pub(crate) settings_focus: FocusHandle,
    pub(crate) palette_view: Entity<Palette>,
    pub(crate) picker_view: Entity<QuickPicker>,
    pub(crate) shortcuts_view: Entity<Shortcuts>,
    pub(crate) lab_guide_view: Entity<LabGuide>,
    pub(crate) export_view: Entity<Export>,
    pub(crate) share_view: Entity<Share>,
    pub(crate) link_view: Entity<Link>,
    pub(crate) context_view: Entity<ContextMenu>,
    pub(crate) palette_recent: Vec<String>,
    pub(crate) export_format: ExportFormat,
    pub(crate) palette_field: Entity<TextField>,
    pub(crate) _palette_sub: Subscription,
    pub(crate) picker_field: Entity<TextField>,
    pub(crate) _picker_sub: Subscription,
    pub(crate) link_field: Entity<TextField>,
    pub(crate) _link_sub: Subscription,
    pub(crate) alternatives_panel: Entity<AlternativesPanel>,
    pub(crate) _alternatives_sub: Subscription,
    pub(crate) overflow_panel: Entity<OverflowPanel>,
    pub(crate) _overflow_sub: Subscription,
    pub(crate) review_panel: Entity<ReviewPanel>,
    pub(crate) _review_sub: Subscription,
    pub(crate) lab_menu_view: Entity<LabMenuView>,
    pub(crate) _lab_menu_sub: Subscription,
    pub(crate) lab_card_view: Entity<LabCardView>,
    pub(crate) _lab_card_sub: Subscription,
    pub(crate) lab_run: u64,
    pub(crate) lab_cancel: Option<crate::ai_client::CancelToken>,
    pub(crate) lab_reading_started_at: Option<Instant>,
    pub(crate) lab_reading_model: Option<String>,
    pub(crate) lab_smoke_elapsed_secs: Option<u64>,
    pub(crate) alt_request_seq: u64,
    pub(crate) alt_cancel: Option<crate::ai_client::CancelToken>,
    pub(crate) alt_ai_task: Option<Task<()>>,
    #[cfg(feature = "test-support")]
    pub(crate) last_alt_request: Option<crate::alt_ai::AltGenerationToken>,
    pub(crate) cached_reviews: Vec<ReviewItem>,
    pub(crate) cached_active_review: Option<String>,
    pub(crate) hovered_review_id: Option<String>,
    pub(crate) overlay_motion: Motion,
    pub(crate) tooltip: crate::chrome::TooltipState,
    pub(crate) _tooltip_timer: Option<gpui::Task<()>>,
    pub(crate) tooltip_wake_at: Option<Instant>,
    pub(crate) linkedin: crate::chrome::LinkedInGag,
    pub(crate) explosions: crate::fx_explosion::ExplosionFx,
    pub(crate) theme_transition: crate::theme_transition::ThemeTransitionState,
    pub(crate) sound: sound::Sound,
    pub(crate) tone: sound::ToneSession<String>,
    pub(crate) tone_vid: Option<String>,
    pub(crate) caret_enabled: bool,
    /// Active floating status note (`#status-message`) with brief (3 s) vs error (10 s) TTL
    /// and hover-pause / click-dismiss support.
    pub(crate) status_note: crate::status_note::StatusNoteState,
    /// Lab walkthrough mark to settle into the viewport's central band, with tries left.
    pub(crate) lab_reveal: Option<(std::ops::Range<usize>, u8)>,
    /// Index of the Lab mark currently under the mouse pointer (`None` when not hovering a mark).
    pub(crate) lab_hovered_mark: Option<usize>,
    /// Lab mark whose reason tooltip a click pinned open (cleared with the pass or on `Esc`).
    pub(crate) lab_pinned_mark: Option<usize>,
}

/// Public name for a Thoughtbox document window entity.
pub type Workspace = AppWindow;

impl Drop for AppWindow {
    fn drop(&mut self) {
        self.cancel_lab_ai();
        self.cancel_alt_ai();
        if matches!(self.ui.lab, LabPhase::Reading { .. }) {
            self.app.effects.stop_scan_bed(&self.sound);
        }
    }
}

impl Workspace {
    /// Trips and clears any in-flight Lab AI request token so its socket/curl stops immediately.
    pub(crate) fn cancel_lab_ai(&mut self) {
        if let Some(cancel) = self.lab_cancel.take() {
            cancel.cancel();
        }
    }

    /// Trips and clears any in-flight Alternatives AI request token and drops its foreground task.
    pub(crate) fn cancel_alt_ai(&mut self) {
        if let Some(cancel) = self.alt_cancel.take() {
            cancel.cancel();
        }
        self.alt_ai_task = None;
    }

    /// Dismisses the left Alternatives drawer when clicking anywhere outside it.
    /// When `focus_editor` is true and no modal overlay is open, returns focus to the main editor.
    pub(crate) fn dismiss_alternatives_on_outside_click(
        &mut self,
        focus_editor: bool,
        w: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.ui.left_drawer.is_none() {
            return;
        }
        self.cancel_alt_ai();
        let fx = if focus_editor && !self.ui.overlay.is_open() {
            self.ui.close_alternatives()
        } else {
            self.ui.close_alternatives_keeping_focus()
        };
        self.apply_effects(fx, w, cx);
        cx.notify();
    }
    pub(crate) fn set_status_note(
        &mut self,
        text: impl Into<String>,
        kind: crate::status_note::StatusNoteKind,
        cx: &mut gpui::Context<Self>,
    ) {
        let now = cx.background_executor().now();
        self.status_note.show(text, kind, now);
        self.schedule_tooltip_wake(cx);
    }

    pub(crate) fn set_brief_note(&mut self, text: impl Into<String>, cx: &mut gpui::Context<Self>) {
        self.set_status_note(text, crate::status_note::StatusNoteKind::Brief, cx);
    }

    pub(crate) fn set_error_note(&mut self, text: impl Into<String>, cx: &mut gpui::Context<Self>) {
        self.set_status_note(text, crate::status_note::StatusNoteKind::Error, cx);
    }

    #[cfg(feature = "test-support")]
    pub fn show_error_status_note(&mut self, text: &str, cx: &mut gpui::Context<Self>) {
        self.set_error_note(text, cx);
        cx.notify();
    }

    #[cfg(feature = "test-support")]
    pub fn lab_card_snapshot(&self, cx: &gpui::App) -> Option<crate::lab::LabCardSnapshot> {
        self.lab_card_view.read(cx).snapshot()
    }

    #[cfg(feature = "test-support")]
    pub fn lab_card_action_bounds(&self, label: &str, cx: &gpui::App) -> Option<Bounds<Pixels>> {
        self.lab_card_view.read(cx).action_bounds(label)
    }

    #[cfg(feature = "test-support")]
    pub fn has_lab_reading_timer(&self) -> bool {
        self.tooltip_wake_at.is_some()
            && self._tooltip_timer.is_some()
            && matches!(self.ui.lab, LabPhase::Reading { .. })
    }

    #[cfg(feature = "test-support")]
    pub fn focus_editor_for_test(&mut self, w: &mut Window, cx: &mut gpui::Context<Self>) {
        self.editor.update(cx, |ed, cx| ed.focus(w, cx));
        cx.notify();
    }

    #[cfg(feature = "test-support")]
    pub fn select_range(&mut self, range: std::ops::Range<usize>, cx: &mut gpui::App) {
        self.editor.update(cx, |ed, cx| {
            ed.doc_mut().select(range);
            cx.notify();
        });
    }

    #[cfg(feature = "test-support")]
    pub fn run_command_for_test(
        &mut self,
        cmd: &str,
        w: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.run_command(cmd, w, cx);
        cx.notify();
    }

    #[cfg(feature = "test-support")]
    pub fn set_overflow_for_test(&mut self, text: String, cx: &mut gpui::Context<Self>) {
        self.editor.update(cx, |ed, _| {
            ed.doc_mut().set_overflow(text);
        });
        self.sync_sidebar_props(cx);
        cx.notify();
    }

    #[cfg(feature = "test-support")]
    pub fn overflow_text_for_test(&self, cx: &gpui::App) -> String {
        self.editor.read(cx).doc().overflow().to_string()
    }

    #[cfg(feature = "test-support")]
    pub fn select_overflow_for_test(&mut self, range: Range<usize>, cx: &mut gpui::Context<Self>) {
        let ovf = self.overflow_panel.read(cx).editor();
        ovf.update(cx, |ed, cx| {
            ed.set_smoke_focus(false, Some(range), false, cx);
            cx.emit(crate::ui::overflow_editor::OverflowEditorEvent::SelectionChanged);
        });
        cx.notify();
    }

    #[cfg(feature = "test-support")]
    pub fn last_alt_request(&self) -> Option<crate::alt_ai::AltGenerationToken> {
        self.last_alt_request.clone()
    }

    #[cfg(feature = "test-support")]
    pub fn deliver_ai_suggestions_for_token(
        &mut self,
        token: &crate::alt_ai::AltGenerationToken,
        texts: &[&str],
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> bool {
        let accepted = self.deliver_ai_suggestions_for_token_inner(token, texts, cx);
        if self
            .ui
            .active_alternatives()
            .is_some_and(|a| !a.is_asking())
        {
            self.alternatives_panel
                .update(cx, |p, cx| p.focus_field(window, cx));
        }
        window.refresh();
        accepted
    }

    #[cfg(feature = "test-support")]
    pub fn review_ids(&self) -> Vec<String> {
        self.cached_reviews.iter().map(|r| r.id.clone()).collect()
    }

    /// Captures a read-only, plain-data snapshot of the current UI state and layout.
    /// Window-space painted checkbox box bounds for block `block` (headless GPUI E2E tests).
    #[cfg(feature = "test-support")]
    pub fn checkbox_bounds(&self, block: usize, cx: &gpui::App) -> Option<Bounds<Pixels>> {
        self.editor.read(cx).checkbox_bounds(block)
    }

    pub fn snapshot(&self, window: &Window, cx: &gpui::App) -> UiSnapshot {
        let ed = self.editor.read(cx);
        let overlay_scroll_y = match &self.ui.overlay {
            ActiveOverlay::Palette(_) => {
                Some(-f32::from(self.palette_view.read(cx).scroll.offset().y))
            }
            ActiveOverlay::QuickPicker(_) => {
                Some(-f32::from(self.picker_view.read(cx).scroll.offset().y))
            }
            ActiveOverlay::Shortcuts => {
                Some(-f32::from(self.shortcuts_view.read(cx).scroll.offset().y))
            }
            ActiveOverlay::LabGuide => {
                Some(-f32::from(self.lab_guide_view.read(cx).scroll.offset().y))
            }
            ActiveOverlay::Source(_) => Some(-f32::from(
                self.export_view
                    .read(cx)
                    .list
                    .scroll_px_offset_for_scrollbar()
                    .y,
            )),
            _ => None,
        };
        let sidebar_selected = if let Some(alt) = &self.ui.left_drawer {
            Some(alt.focused_row)
        } else if self.ui.right_drawer == RightDrawer::Review {
            self.review_panel.read(cx).active_index()
        } else {
            None
        };
        let alt_panel = self.alternatives_panel.read(cx);
        let ovf_panel = self.overflow_panel.read(cx);
        let rev_panel = self.review_panel.read(cx);
        let (sidebar_controls, sidebar_rows) = if self.ui.left_drawer.is_some() {
            (alt_panel.visible_controls(), alt_panel.snapshot_rows(cx))
        } else {
            match self.ui.right_drawer {
                RightDrawer::Overflow => {
                    (ovf_panel.visible_controls(), ovf_panel.snapshot_rows(cx))
                }
                RightDrawer::Review => (rev_panel.visible_controls(), rev_panel.snapshot_rows()),
                RightDrawer::None => (Vec::new(), Vec::new()),
            }
        };
        let alternatives_scope = self.ui.left_drawer.as_ref().and_then(|_| alt_panel.scope());
        let review_open_count = self
            .cached_reviews
            .iter()
            .filter(|r| r.status == crate::control::review::Status::Open)
            .count();
        let active_review_id = self.cached_active_review.clone();
        let focus = self.current_focus_target(window, cx);
        let sidebar_input_text = match focus {
            FocusTarget::AlternativesRow(_) => Some(alt_panel.input_text(cx)),
            FocusTarget::OverflowField => Some(ovf_panel.input_text(cx)),
            _ => None,
        };
        let now = cx.background_executor().now();
        #[cfg(feature = "test-support")]
        let drawer_motion = DrawerMotion {
            alternatives_animating: alt_panel.slide_animating(now),
            overflow_animating: ovf_panel.slide_animating(now),
            review_animating: rev_panel.slide_animating(now),
            width_animating: alt_panel.width_animating(now)
                || ovf_panel.width_animating(now)
                || rev_panel.width_animating(now),
            rows_fading: alt_panel.rows_fading(now),
            ai_row_arriving: alt_panel.ai_row_arriving(now),
            row_shaking: alt_panel.row_shaking(now),
            review_card_arriving: rev_panel.card_arriving(now),
        };
        let yank_flash_active = ed.is_yank_flash_animating(now);
        let smooth_scroll_active = ed.is_smooth_scroll_animating(now);
        let review_flash_active = ed.is_review_flash_animating(now);
        let hover_tint_active = ed.is_hover_tint_animating(now);
        let animating = alt_panel.is_animating(now)
            || ovf_panel.is_animating(now)
            || rev_panel.is_animating(now)
            || self.overlay_motion.animating(now)
            || self.lab_menu_view.read(cx).is_animating(now)
            || self.lab_card_view.read(cx).is_animating(now)
            || self.tooltip.is_animating(now)
            || self.linkedin.is_animating(now)
            || self.explosions.is_active(now)
            || self.theme_transition.is_animating(now)
            || ed.is_lab_scan_animating()
            || yank_flash_active
            || smooth_scroll_active
            || review_flash_active
            || hover_tint_active;
        let (words, chars, selection_active) =
            crate::chrome::count_document_and_selection(ed.doc());
        let wordcount_text =
            crate::chrome::format_wordcount_selection(words, Some(chars), selection_active);
        let vim_badge = if self.ui.read {
            None
        } else {
            let overflow_vim_focused = self.ui.right_drawer == RightDrawer::Overflow
                && focus == FocusTarget::OverflowField
                && self.prefs.vim_mode;
            let (active_vim_mode, active_vim_pending) = if overflow_vim_focused {
                (ovf_panel.vim_mode(cx), ovf_panel.vim_pending(cx))
            } else {
                (ed.doc().vim_mode(), ed.doc().vim_pending())
            };
            let label = match active_vim_mode {
                editor::VimMode::Off => None,
                editor::VimMode::Insert => Some(crate::chrome::VimModeLabel::Insert),
                editor::VimMode::Normal => Some(crate::chrome::VimModeLabel::Normal),
                editor::VimMode::Visual => Some(crate::chrome::VimModeLabel::Visual),
                editor::VimMode::VisualLine => Some(crate::chrome::VimModeLabel::VisualLine),
            };
            label.map(|m| crate::chrome::format_vim_badge(m, &active_vim_pending))
        };
        let share_button_active = matches!(self.ui.overlay, ActiveOverlay::Share { .. });
        let visible_tip = self.tooltip.visible_tooltip(
            self.ui.read,
            share_button_active,
            &self.prefs.keybindings,
            now,
        );
        let chrome = ChromeSnapshot {
            read_mode: self.ui.read,
            chrome_visible: !self.ui.read,
            wordcount_text,
            vim_badge,
            alternates_active: self.ui.alternates_on,
            lab_active: self.ui.lab.is_open() || self.ui.lab_menu.is_some(),
            overflow_active: self.ui.right_drawer == RightDrawer::Overflow,
            review_active: self.ui.right_drawer == RightDrawer::Review,
            review_badge_count: review_open_count,
            tooltip_text: visible_tip.as_ref().map(|t| t.text.clone()),
            tooltip_instant: visible_tip.as_ref().is_some_and(|t| t.instant),
        };
        let palette_rows = self.palette_rows(cx);
        let picker_rows = self.picker_rows();
        let share_items = if share_button_active {
            self.share_rows(cx)
        } else {
            Vec::new()
        };
        let shortcuts_rows = if matches!(self.ui.overlay, ActiveOverlay::Shortcuts) {
            shortcuts::rows(&self.prefs)
        } else {
            Vec::new()
        };
        let export_stats = if let ActiveOverlay::Source(source) = &self.ui.overlay {
            Some(crate::ui::export::stats(ed.doc(), source.format))
        } else {
            None
        };
        let context_menu_items = if let ActiveOverlay::ContextMenu { menu, .. } = &self.ui.overlay {
            context_menu::rows(menu, &self.prefs)
        } else {
            Vec::new()
        };
        #[cfg(feature = "test-support")]
        let link_open = matches!(self.ui.overlay, ActiveOverlay::Link(_));
        UiSnapshot {
            focus,
            overlay: self.ui.overlay.clone(),
            palette_rows,
            picker_rows,
            #[cfg(feature = "test-support")]
            overlay_motion: OverlayMotion {
                palette_animating: self.overlay_motion.animating_kind(Kind::Palette, now),
                card_animating: self.overlay_motion.animating_kind(Kind::Shortcuts, now)
                    || self.overlay_motion.animating_kind(Kind::LabGuide, now),
                source_animating: self.overlay_motion.animating_kind(Kind::Source, now),
                share_animating: self.overlay_motion.animating_kind(Kind::Share, now),
                link_animating: self.overlay_motion.animating_kind(Kind::Link, now),
                menu_animating: self.overlay_motion.animating_kind(Kind::Context, now),
            },
            share_items,
            share_button_active,
            shortcuts_rows,
            export_stats,
            export_scroll_y: matches!(self.ui.overlay, ActiveOverlay::Source(_))
                .then_some(overlay_scroll_y)
                .flatten(),
            #[cfg(feature = "test-support")]
            link_popover_geometry: link_open
                .then(|| self.link_view.read(cx).geometry.borrow().clone()),
            #[cfg(feature = "test-support")]
            link_input_selection: link_open.then(|| self.link_field.read(cx).selection()),
            #[cfg(feature = "test-support")]
            overlay_controls: match &self.ui.overlay {
                ActiveOverlay::QuickPicker(_) => {
                    self.picker_view.read(cx).controls.borrow().clone()
                }
                ActiveOverlay::Source(_) => self.export_view.read(cx).controls.borrow().clone(),
                ActiveOverlay::Share { .. } => self.share_view.read(cx).controls.borrow().clone(),
                ActiveOverlay::Link(_) => self.link_view.read(cx).controls.borrow().clone(),
                ActiveOverlay::ContextMenu { .. } => {
                    self.context_view.read(cx).controls.borrow().clone()
                }
                _ => Vec::new(),
            },
            context_menu_items,
            drawer: self.ui.legacy_drawer(),
            left_drawer: self.ui.left_drawer.clone(),
            right_drawer: self.ui.right_drawer,
            lab: self.ui.lab.clone(),
            lab_menu: self.ui.lab_menu.clone(),
            status_message: self.status_note.text().map(str::to_string),
            lab_card_top: self.lab_card_view.read(cx).painted_top().map(f32::from),
            lab_card_hint: self.lab_card_view.read(cx).hint_text(),
            lab_tooltip: self.active_lab_tip(cx).map(|(text, _)| text),
            link_tooltip: self
                .active_link_tip(cx)
                .map(|link| crate::editor_view::format_link_tooltip(&link.href)),
            markdown: editor::format::blocks_to_markdown(ed.doc().blocks(), true),
            selection: ed.doc().selection(),
            caret: ed.caret_offset(),
            inline_prediction: ed.active_ghost_text(),
            editor_scroll_y: ed.scroll_y(),
            overlay_scroll_y,
            sidebar_selected,
            sidebar_controls,
            sidebar_rows,
            alternatives_scope,
            review_open_count,
            active_review_id,
            visible_lines: ed.visible_lines(),
            block_selection: ed.block_selection(),
            #[cfg(feature = "test-support")]
            selection_rects: ed.selection_rects(),
            selection_animating: ed.is_selection_animating(cx),
            yank_flash_active,
            smooth_scroll_active,
            caret_alpha: ed.caret_alpha(),
            sidebar_input_text,
            #[cfg(feature = "test-support")]
            overflow_preview: ed.overflow_preview_text().map(str::to_string),
            #[cfg(feature = "test-support")]
            overflow_vim_mode: ovf_panel.vim_mode(cx),
            #[cfg(feature = "test-support")]
            overflow_selection: ovf_panel.selection(cx),
            #[cfg(feature = "test-support")]
            doc_can_undo: ed.doc().can_undo(),
            #[cfg(feature = "test-support")]
            doc_rev: ed.doc().doc_revision(),
            #[cfg(feature = "test-support")]
            frame_stats: ed.frame_stats(),
            #[cfg(feature = "test-support")]
            drawer_motion,
            chrome,
            animating,
        }
    }

    /// Injects a deterministic mock [`crate::autocomplete::CompletionProvider`] for headless tests.
    #[cfg(feature = "test-support")]
    pub fn set_completion_provider_for_test(
        &mut self,
        provider: crate::autocomplete::SharedCompletionProvider,
        debounce: Duration,
        cx: &mut gpui::Context<Self>,
    ) {
        self.editor.update(cx, |ed, _| {
            ed.set_completion_provider_for_test(provider, debounce);
        });
    }
}

impl AppWindow {
    pub(crate) fn picker_rows(&self) -> Vec<PickerRow> {
        let ActiveOverlay::QuickPicker(st) = &self.ui.overlay else {
            return Vec::new();
        };
        crate::ui::picker::rows(st.kind, &st.query, &self.prefs)
    }

    pub(crate) fn open_picker(
        &mut self,
        kind: crate::state::PickerKind,
        cur_focus: FocusTarget,
        w: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if matches!(&self.ui.overlay, ActiveOverlay::QuickPicker(st) if st.kind == kind) {
            let fx = self.ui.close_overlay();
            self.apply_effects(fx, w, cx);
            return;
        }
        let rows = crate::ui::picker::rows(kind, "", &self.prefs);
        let selected = crate::ui::picker::initial_selected(&rows);
        self.picker_view.update(cx, |view, _| {
            view.reset_scroll_tracking();
            view.scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
            view.scroll.scroll_to_item(selected);
        });
        self.picker_field.update(cx, |f, cx| {
            f.set_placeholder(crate::ui::picker::placeholder(kind));
            f.set_text_to_end(String::new(), cx);
        });
        let fx = self.ui.open_overlay(
            ActiveOverlay::QuickPicker(crate::state::QuickPickerState::new(kind, selected)),
            cur_focus,
        );
        self.apply_effects(fx, w, cx);
        self.picker_field.update(cx, |f, cx| f.focus_end(w, cx));
    }

    pub(crate) fn step_picker(&mut self, forward: bool, cx: &mut gpui::Context<Self>) {
        let rows = self.picker_rows();
        if let ActiveOverlay::QuickPicker(st) = &mut self.ui.overlay {
            st.selected_index = crate::ui::picker::step(rows.len(), st.selected_index, forward);
            self.picker_view
                .read(cx)
                .scroll
                .scroll_to_item(st.selected_index);
        }
    }

    pub(crate) fn apply_picker_selection(&mut self, w: &mut Window, cx: &mut gpui::Context<Self>) {
        let ActiveOverlay::QuickPicker(st) = &self.ui.overlay else {
            return;
        };
        let index = st.selected_index;
        self.apply_picker_at(index, w, cx);
    }

    pub(crate) fn apply_picker_at(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let ActiveOverlay::QuickPicker(st) = &self.ui.overlay else {
            return;
        };
        let kind = st.kind;
        let rows = self.picker_rows();
        let Some(row) = rows.get(index) else {
            return;
        };
        if let ActiveOverlay::QuickPicker(st) = &mut self.ui.overlay {
            st.selected_index = index;
        }
        match kind {
            crate::state::PickerKind::Theme => {
                let origin = crate::theme_transition::picker_modal_origin(
                    self.picker_view.read(cx).scroll.bounds(),
                    w.viewport_size(),
                );
                self.theme_transition.set_next_origin(origin);
                self.prefs.set_theme(&row.id);
                self.prefs.appearance = match self.prefs.current_theme().kind {
                    crate::prefs::ThemeKind::Light => crate::prefs::Appearance::Light,
                    crate::prefs::ThemeKind::Dark => crate::prefs::Appearance::Dark,
                };
            }
            crate::state::PickerKind::Font => {
                self.prefs.set_font(&row.id);
            }
        }
        self.commit_prefs(w, cx);
        self.picker_field.read(cx).focus_handle().focus(w, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use gpui::{TestAppContext, VisualTestContext, px, size};

    use crate::app::{Launch, init, open_window};
    use crate::prefs::Prefs;
    use crate::storage::Storage;

    static SCRATCH_ID: AtomicU64 = AtomicU64::new(1);

    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "thoughtbox-draft-test-{tag}-{}-{}",
                std::process::id(),
                SCRATCH_ID.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[gpui::test]
    fn debounced_draft_flushes_after_delay_and_explicit_flush_writes_immediately(
        cx: &mut TestAppContext,
    ) {
        cx.update(init);
        let scratch = ScratchDir::new("debounce");
        let root = scratch.0.join("state");
        let doc_path = scratch.0.join("doc.md");
        std::fs::write(&doc_path, "initial").unwrap();
        let (store, _) = Storage::open(Some(doc_path.clone()), root.clone()).unwrap();
        let draft_path = store.draft_path().to_path_buf();

        let handle = cx
            .update(|app| {
                open_window(
                    app,
                    Launch {
                        markdown: "initial".into(),
                        prefs: Prefs::default(),
                        size: size(px(900.0), px(640.0)),
                    },
                )
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // Attach real Storage to the window and edit once.
        handle
            .update(&mut vcx, |win, _w, cx| {
                win.storage = Some(store);
                win.editor.update(cx, |ed, _| {
                    ed.doc_mut().insert(" first");
                });
                win.after_edit(cx);
                assert!(win.draft_pending);
            })
            .unwrap();
        vcx.run_until_parked();
        assert!(
            !draft_path.exists(),
            "debounced draft must not write synchronously on the editing turn"
        );

        // Editing again before 350 ms resets the trailing debounce timer.
        vcx.executor().advance_clock(Duration::from_millis(200));
        vcx.run_until_parked();
        assert!(!draft_path.exists());
        handle
            .update(&mut vcx, |win, _w, cx| {
                win.editor.update(cx, |ed, _| {
                    ed.doc_mut().insert(" second");
                });
                win.after_edit(cx);
                assert!(win.draft_pending);
            })
            .unwrap();

        vcx.executor().advance_clock(Duration::from_millis(200));
        vcx.run_until_parked();
        assert!(
            !draft_path.exists(),
            "timer must have restarted on second edit"
        );

        // Advancing past 350 ms fires the background draft write cleanly.
        vcx.executor().advance_clock(Duration::from_millis(200));
        vcx.run_until_parked();
        assert!(
            draft_path.exists(),
            "debounced draft should exist after delay"
        );
        handle
            .update(&mut vcx, |win, _w, _cx| {
                assert!(!win.draft_pending);
            })
            .unwrap();
        let (_, recovered) = Storage::open(Some(doc_path.clone()), root.clone()).unwrap();
        assert_eq!(recovered.as_deref(), Some("initial first second\n"));

        // Explicit flush writes immediately without waiting for the debounce timer.
        handle
            .update(&mut vcx, |win, _w, cx| {
                win.editor.update(cx, |ed, _| {
                    ed.doc_mut().insert(" flushed");
                });
                win.after_edit(cx);
                assert!(win.draft_pending);
                win.flush_pending_draft(cx);
                assert!(!win.draft_pending);
            })
            .unwrap();
        let (_, recovered) = Storage::open(Some(doc_path.clone()), root.clone()).unwrap();
        assert_eq!(recovered.as_deref(), Some("initial first second flushed\n"));

        // Explicit save writes the target file, drops the draft, and cancels any pending timer.
        handle
            .update(&mut vcx, |win, w, cx| {
                win.editor.update(cx, |ed, _| {
                    ed.doc_mut().insert(" saved");
                });
                win.after_edit(cx);
                assert!(win.draft_pending);
                win.save(w, cx);
                assert!(!win.draft_pending);
            })
            .unwrap();
        vcx.executor().advance_clock(Duration::from_millis(500));
        vcx.run_until_parked();
        assert_eq!(
            std::fs::read_to_string(&doc_path).unwrap(),
            "initial first second flushed saved\n"
        );
        assert!(
            !draft_path.exists(),
            "explicit save must clear draft and not let stale debounce recreate it"
        );
    }

    #[gpui::test]
    fn lab_cancel_token_is_tripped_by_escape_dismiss_edit_rerun_and_drop(cx: &mut TestAppContext) {
        use crate::lab::{CardActionKind, LabKind};

        cx.update(init);
        let handle = cx
            .update(|app| {
                open_window(
                    app,
                    Launch {
                        markdown: "I kind of think the morning run was really good.".into(),
                        prefs: Prefs::default(),
                        size: size(px(900.0), px(640.0)),
                    },
                )
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // 1. lab_escape trips lab_cancel and emits no error/fallback toast.
        let tok1 = handle
            .update(&mut vcx, |win, w, cx| {
                win.start_lab(LabKind::Filler, None, w, cx);
                let tok = win.lab_cancel.clone().expect("active lab_cancel");
                assert!(!tok.is_cancelled());
                win.lab_escape(w, cx);
                assert!(win.lab_cancel.is_none());
                assert!(win.status_note.text().is_none());
                tok
            })
            .unwrap();
        assert!(tok1.is_cancelled(), "lab_escape must trip lab_cancel");

        // 2. CardActionKind::Dismiss trips lab_cancel with no toast.
        let tok2 = handle
            .update(&mut vcx, |win, w, cx| {
                win.start_lab(LabKind::Weak, None, w, cx);
                let tok = win.lab_cancel.clone().expect("active lab_cancel");
                win.lab_card_action(CardActionKind::Dismiss, w, cx);
                assert!(win.lab_cancel.is_none());
                assert!(win.status_note.text().is_none());
                tok
            })
            .unwrap();
        assert!(tok2.is_cancelled(), "Dismiss must trip lab_cancel");

        // 3. lab_after_edit trips lab_cancel when typing during scan.
        let tok3 = handle
            .update(&mut vcx, |win, w, cx| {
                win.start_lab(LabKind::Typos, None, w, cx);
                let tok = win.lab_cancel.clone().expect("active lab_cancel");
                win.editor.update(cx, |ed, _| ed.doc_mut().insert(" extra"));
                win.lab_after_edit(cx);
                assert!(win.lab_cancel.is_none());
                assert!(win.status_note.text().is_none());
                tok
            })
            .unwrap();
        assert!(tok3.is_cancelled(), "lab_after_edit must trip lab_cancel");

        // 4. Re-entrant start_lab trips the previous token and installs a fresh one.
        let (tok4, tok5) = handle
            .update(&mut vcx, |win, w, cx| {
                win.start_lab(LabKind::Filler, None, w, cx);
                let prev = win.lab_cancel.clone().expect("first token");
                win.start_lab(LabKind::Typos, None, w, cx);
                let next = win.lab_cancel.clone().expect("replacement token");
                assert!(
                    prev.is_cancelled(),
                    "re-entrant start_lab must trip prior token"
                );
                assert!(!next.is_cancelled());
                (prev, next)
            })
            .unwrap();
        assert!(tok4.is_cancelled());
        assert!(!tok5.is_cancelled());

        // 5. Closing the window runs AppWindow::drop and trips the active token.
        handle
            .update(&mut vcx, |_win, w, _cx| {
                w.remove_window();
            })
            .unwrap();
        vcx.run_until_parked();
        assert!(tok5.is_cancelled(), "AppWindow::drop must trip lab_cancel");
    }

    #[gpui::test]
    fn lab_mark_click_pins_reason_instead_of_dismissing(cx: &mut TestAppContext) {
        use crate::lab::{CardActionKind, LabKind, LabPhase, LabProposal, Suggestion};

        let text = "I kind of think the morning run was really good.";
        let mark = |range: std::ops::Range<usize>, reason: &str| Suggestion {
            range,
            replacement: String::new(),
            reason: reason.into(),
        };
        let open_marks = |win: &mut super::AppWindow, cx: &mut gpui::Context<super::AppWindow>| {
            win.ui.lab = LabPhase::Proposal(LabProposal::new(
                LabKind::Weak,
                None,
                vec![
                    mark(2..9, "Hedge softens the opening claim."),
                    mark(35..41, "Intensifier props up a plain verdict."),
                ],
                text.into(),
            ));
            win.sync_lab_views(cx);
        };
        let marks_left =
            |win: &super::AppWindow| win.ui.lab.proposal().map_or(0, |p| p.items.len());

        cx.update(init);
        let handle = cx
            .update(|app| {
                open_window(
                    app,
                    Launch {
                        markdown: text.into(),
                        prefs: Prefs::default(),
                        size: size(px(900.0), px(640.0)),
                    },
                )
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        handle
            .update(&mut vcx, |win, w, cx| {
                open_marks(win, cx);
                // First click inspects: tooltip pinned, both marks stay.
                win.on_lab_passage_clicked(4, w, cx);
                assert_eq!(win.lab_pinned_mark, Some(0));
                assert_eq!(marks_left(win), 2, "click must not dismiss a mark");
                // Clicking another mark switches the pinned reason.
                win.on_lab_passage_clicked(36, w, cx);
                assert_eq!(win.lab_pinned_mark, Some(1));
                // Clicking the active mark again keeps everything open.
                win.on_lab_passage_clicked(36, w, cx);
                assert_eq!(win.lab_pinned_mark, Some(1));
                assert_eq!(marks_left(win), 2);
                assert!(win.ui.lab.is_open());
            })
            .unwrap();
        vcx.run_until_parked();
        handle
            .update(&mut vcx, |win, w, cx| {
                let tip = win.active_lab_tip(cx).map(|(text, _)| text);
                assert!(
                    tip.as_deref().is_some_and(|t| t.contains("Intensifier")),
                    "pinned mark must show its reason, got {tip:?}"
                );
                // Escape is the dismissal path.
                win.lab_escape(w, cx);
                assert!(!win.ui.lab.is_open());
                assert_eq!(win.lab_pinned_mark, None);
                // Done closes a pinned pass too.
                open_marks(win, cx);
                win.on_lab_passage_clicked(4, w, cx);
                win.lab_card_action(CardActionKind::Dismiss, w, cx);
                assert!(!win.ui.lab.is_open());
                assert_eq!(win.lab_pinned_mark, None);
                assert!(win.active_lab_tip(cx).is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn alt_cancel_token_is_tripped_by_close_scope_switch_rerun_and_drop(cx: &mut TestAppContext) {
        cx.update(init);
        let handle = cx
            .update(|app| {
                open_window(
                    app,
                    Launch {
                        markdown: "Most writing tools keep the last thing you typed.".into(),
                        prefs: Prefs::default(),
                        size: size(px(900.0), px(640.0)),
                    },
                )
            })
            .unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // 1. Trigger Alternatives AI, verify token is active, then re-run cancels the first.
        let (tok1, tok2) = handle
            .update(&mut vcx, |win, w, cx| {
                win.editor.update(cx, |ed, _| ed.doc_mut().select(5..12));
                win.add_ai_alternatives(w, cx);
                let t1 = win.alt_cancel.clone().expect("active alt_cancel");
                assert!(!t1.is_cancelled());
                win.add_ai_alternatives(w, cx);
                let t2 = win.alt_cancel.clone().expect("replacement alt_cancel");
                assert!(
                    t1.is_cancelled(),
                    "re-running alternatives must cancel prior token"
                );
                assert!(!t2.is_cancelled());
                (t1, t2)
            })
            .unwrap();
        assert!(tok1.is_cancelled());

        // 2. Switching scope tab cancels active alt_cancel.
        handle
            .update(&mut vcx, |win, w, cx| {
                win.run_command("alternatives.scope.sentence", w, cx);
                assert!(win.alt_cancel.is_none());
            })
            .unwrap();
        assert!(tok2.is_cancelled(), "scope switch must trip alt_cancel");

        // 3. Closing drawer via outside click cancels active alt_cancel without error toast.
        let tok3 = handle
            .update(&mut vcx, |win, w, cx| {
                win.add_ai_alternatives(w, cx);
                let t3 = win.alt_cancel.clone().expect("active alt_cancel");
                win.dismiss_alternatives_on_outside_click(true, w, cx);
                assert!(win.status_note.text().is_none());
                t3
            })
            .unwrap();
        assert!(
            tok3.is_cancelled(),
            "outside click dismiss must trip alt_cancel"
        );

        // 4. Closing window trips active alt_cancel via AppWindow::drop.
        let tok4 = handle
            .update(&mut vcx, |win, w, cx| {
                win.editor.update(cx, |ed, _| ed.doc_mut().select(5..12));
                win.add_ai_alternatives(w, cx);
                let t4 = win.alt_cancel.clone().expect("active alt_cancel");
                w.remove_window();
                t4
            })
            .unwrap();
        vcx.run_until_parked();
        assert!(tok4.is_cancelled(), "AppWindow::drop must trip alt_cancel");
    }
}
