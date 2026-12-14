//! Native GPUI document editor entity ported from `refs/quiet-md/src/editor/{view,render}.rs`,
//! driving the pure [`editor::Editor`] document model.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use editor::{Editor, GroupSpan, Line, Scope, Span, VimMode};
use gpui::{prelude::*, *};

use super::links::HoveredLink;
use super::paint_marks::{CaretTintQuery, resolve_hover_target};
use super::review_fx::{PaintedReviewBar, ReviewFlash};
use super::selection_morph::{SelectionMorphSample, SelectionMorphState};
use super::shaped_cache::{ShapedBlockCache, compute_list_splice, new_shaped_block_cache};
use super::text::{LayoutCache, LineBox, hit_test};
use super::vim_fx::{SmoothScroll, YankFlash};
use crate::anim::{CaretBlink, Tween};
use crate::control::review::ReviewItem;
use crate::design::motion;
use crate::prefs::Prefs;
use crate::text_field::{from16, to16};

/// Window-coordinate geometry of a painted whole-paragraph blockwise selection frame and rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockSelection {
    pub frame: Bounds<Pixels>,
    pub rail: Bounds<Pixels>,
}

/// Per-frame shaping & document-scan counters exposed on `UiSnapshot` for virtualization proofs.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub blocks_shaped: usize,
    pub full_doc_scans: usize,
}

/// Recorded inline alternative underline/dot mark painted in the most recent frame (test probe).
#[cfg(feature = "test-support")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintedInlineAlt {
    pub id: String,
    pub range: Range<usize>,
    pub scope: Scope,
    pub variants: usize,
}

#[derive(Clone)]
pub(super) struct CachedDoc {
    pub(super) rev: u64,
    pub(super) lines: Rc<Vec<Line>>,
    pub(super) spans: Rc<Vec<Span>>,
    pub(super) groups: Rc<Vec<GroupSpan>>,
}

#[derive(Clone, Debug)]
pub enum EditorViewEvent {
    Edited,
    SelectionChanged,
    ContextMenu {
        position: Point<Pixels>,
    },
    InvokeCommand(String),
    CycleTone {
        vid: String,
        from: String,
        to: String,
    },
    ClickedWhilePanelOpen,
    ClickedLabPassage {
        offset: usize,
    },
    HoveredLinkChanged,
    OpenLink(String),
    HoveredReviewChanged(Option<String>),
    ClickedReviewBar(String),
}

/// Visual chrome/decor mode for [`EditorView`].
///
/// Thoughtbox's Read Mode (`ReadMode`) is a distraction-free writing canvas: it hides
/// alternative marks/hover, review bars/underlays, active-line highlight, and the
/// context menu, while keeping the document fully editable (typing, backspace, delete,
/// enter, cut/paste, undo/redo, Vim, and inline predictive text all stay active).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorMode {
    #[default]
    Edit,
    ReadMode,
}

impl EditorMode {
    pub const fn is_read_mode(self) -> bool {
        matches!(self, Self::ReadMode)
    }
}

/// Visibility of inline alternative underlines & dots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlternateMarks {
    #[default]
    Shown,
    Hidden,
}

impl AlternateMarks {
    pub const fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }
}

/// Caret visibility policy for [`EditorView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaretVisibility {
    #[default]
    Shown,
    Hidden,
}

impl CaretVisibility {
    pub const fn is_shown(self) -> bool {
        matches!(self, Self::Shown)
    }
}

/// Clipboard read backend: hermetic GPUI test clipboard vs live macOS `NSPasteboard`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardMode {
    #[default]
    Hermetic,
    Live,
}

impl ClipboardMode {
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Live)
    }
}

/// Interactive rendering vs frozen single-frame `--smoke` PNG capture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderMode {
    #[default]
    Interactive,
    SmokeSnapshot,
}

impl RenderMode {
    pub const fn is_smoke_snapshot(self) -> bool {
        matches!(self, Self::SmokeSnapshot)
    }
}

/// How one Lab passage is painted (`lab.css:442-475`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabPaintKind {
    /// Trim cut proposed or ghosting: faded to 0.22.
    Cut,
    /// Trim cut the writer revived: plain text.
    Revived,
    /// Typo, weak sentence, tone, filler and so on: crimson underline.
    Mark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabPaintItem {
    pub range: std::ops::Range<usize>,
    pub kind: LabPaintKind,
}

/// Discriminated union for Lab overlays painted inside [`EditorView`].
#[derive(Clone, Debug, Default)]
pub enum EditorLabView {
    #[default]
    Closed,
    Scanning {
        scope: Option<Range<usize>>,
    },
    Marks {
        items: Vec<LabPaintItem>,
        /// Item under review while walking through.
        current: Option<usize>,
        scope: Option<Range<usize>>,
    },
}

impl EditorLabView {
    pub fn scope(&self) -> Option<&Range<usize>> {
        match self {
            Self::Scanning { scope } | Self::Marks { scope, .. } => scope.as_ref(),
            Self::Closed => None,
        }
    }
}

#[derive(Clone, Default)]
pub struct EditorViewOptions {
    pub prefs: Prefs,
    pub mode: EditorMode,
    pub marks: AlternateMarks,
    pub active_panel_vid: Option<String>,
    pub active_panel_rows: usize,
    pub panel_dim_t: f32,
    pub reviews: Vec<ReviewItem>,
    pub active_review: Option<String>,
    pub hovered_review: Option<String>,
    pub lab: EditorLabView,
    pub caret: CaretVisibility,
    pub render_mode: RenderMode,
    pub clipboard: ClipboardMode,
    pub predictions: super::autocomplete::PredictionPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DragMode {
    None,
    Char,
    Word(usize, usize),
    Line(usize, usize),
}

/// Whether the line caret arrived via keyboard navigation/cycling vs pointer click or typing
/// (`web/src/features/alternatives.ts:553-664`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CaretLead {
    #[default]
    PointerOrTyping,
    KeyboardNav,
}

#[derive(Clone)]
pub(super) struct CachedBlockSpan {
    pub(super) start: usize,
    pub(super) end: usize,
}

pub struct EditorView {
    pub(super) focus: FocusHandle,
    pub(super) doc: Editor,
    pub(super) opts: EditorViewOptions,
    pub(super) list: ListState,
    pub(super) list_item_count: usize,
    pub(super) cache: LayoutCache,
    pub(super) shaped_cache: ShapedBlockCache,
    pub(super) block_spans: Vec<CachedBlockSpan>,
    pub(super) anchor: Option<usize>,
    pub(super) at_row_end: bool,
    pub(super) drag: DragMode,
    pub(super) drag_moved: bool,
    pub(super) drag_pointer: Option<Point<Pixels>>,
    pub(super) drag_scroll_task: Option<Task<()>>,
    pub(super) lab_click_pos: Option<Point<Pixels>>,
    /// Caret reveal requested by a keyboard/Vim/edit move; re-checked against the fresh
    /// layout at paint so the scroll margin also holds when the caret's block was off-screen.
    pub(super) pending_reveal: bool,
    /// `scroll_y()` at the moment `cache` was painted, so stale cache positions can be
    /// converted to content coordinates even after `scroll_by` calls between frames.
    pub(super) painted_scroll_y: f32,
    pub(super) hover: Option<usize>,
    pub(super) hovered_link: Option<HoveredLink>,
    pub(super) hovered_review_bar: Option<String>,
    pub(super) review_bars: Rc<RefCell<Vec<PaintedReviewBar>>>,
    pub(super) review_flashes: Vec<ReviewFlash>,
    pub(super) caret_lead: CaretLead,
    pub(super) last_hover_tint_key: Option<(Range<usize>, Scope)>,
    pub(super) hover_tint_anim: Tween,
    #[cfg(feature = "test-support")]
    pub(super) painted_inline_alts_geom: Rc<RefCell<Vec<PaintedInlineAlt>>>,
    pub(super) marked: Option<Range<usize>>,
    pub(super) blink: CaretBlink,
    pub(super) blink_task: Option<Task<()>>,
    pub(super) last_caret_alpha: f32,
    pub(super) selection_morph: SelectionMorphState,
    pub(super) yank_flash: Option<YankFlash>,
    pub(super) smooth_scroll: Option<SmoothScroll>,
    pub(super) scan: Rc<RefCell<crate::lab_scan::ScanChoreography>>,
    pub(super) last_text_bounds: Rc<Cell<Option<crate::lab_scan::ScanTextBounds>>>,
    pub(super) last_viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) smoke_scan_progress: Option<f32>,
    pub(super) doc_rev: u64,
    pub(super) cached_doc: Option<CachedDoc>,
    #[cfg(feature = "test-support")]
    pub(super) frame_blocks_shaped: Rc<Cell<usize>>,
    #[cfg(feature = "test-support")]
    pub(super) pending_doc_scans: usize,
    #[cfg(feature = "test-support")]
    pub(super) frame_full_doc_scans: usize,
    #[cfg(test)]
    pub(super) render_count: usize,
    #[cfg(feature = "test-support")]
    pub(super) selection_rects_geom: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    #[cfg(feature = "test-support")]
    pub(super) current_line_geom: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) block_selection_geom: Rc<Cell<Option<BlockSelection>>>,
    pub(super) painted_inline_pills: Rc<RefCell<Vec<super::inline_pill::EnclosingPill>>>,
    pub(super) autocomplete: super::autocomplete::AutocompleteState,
}

impl EventEmitter<EditorViewEvent> for EditorView {}

impl EditorView {
    /// Window-space `(top, height)` of the scrolling document viewport (test probes).
    #[cfg(feature = "test-support")]
    pub fn viewport_top_and_height(&self) -> (f32, f32) {
        let vb = self.list.viewport_bounds();
        (f32::from(vb.top()), f32::from(vb.size.height))
    }

    pub fn new(doc: Editor, opts: EditorViewOptions, cx: &mut Context<Self>) -> Self {
        let block_count = doc.lines().len().max(1);
        // Item 0 = top spacer (18vh), Items 1..=N = blocks, Item N+1 = bottom spacer (45vh)
        let total = block_count + 2;
        let live_autocomplete = opts.clipboard.is_live() && !opts.render_mode.is_smoke_snapshot();
        Self {
            focus: cx.focus_handle(),
            doc,
            opts,
            list: ListState::new(total, ListAlignment::Top, px(240.0)),
            list_item_count: total,
            cache: Rc::new(RefCell::new(HashMap::new())),
            shaped_cache: new_shaped_block_cache(),
            block_spans: Vec::new(),
            anchor: None,
            at_row_end: false,
            drag: DragMode::None,
            drag_moved: false,
            drag_pointer: None,
            drag_scroll_task: None,
            lab_click_pos: None,
            pending_reveal: false,
            painted_scroll_y: 0.0,
            hover: None,
            hovered_link: None,
            hovered_review_bar: None,
            review_bars: Rc::new(RefCell::new(Vec::new())),
            review_flashes: Vec::new(),
            caret_lead: CaretLead::PointerOrTyping,
            last_hover_tint_key: None,
            hover_tint_anim: Tween::settled_at(0.0, cx.background_executor().now()),
            #[cfg(feature = "test-support")]
            painted_inline_alts_geom: Rc::new(RefCell::new(Vec::new())),
            marked: None,
            blink: CaretBlink::new_at(cx.background_executor().now()),
            blink_task: None,
            last_caret_alpha: 1.0,
            selection_morph: SelectionMorphState::new(cx.background_executor().now()),
            yank_flash: None,
            smooth_scroll: None,
            scan: Rc::new(RefCell::new(crate::lab_scan::ScanChoreography::new())),
            last_text_bounds: Rc::new(Cell::new(None)),
            last_viewport: Rc::new(Cell::new(None)),
            smoke_scan_progress: None,
            doc_rev: 1,
            cached_doc: None,
            #[cfg(feature = "test-support")]
            frame_blocks_shaped: Rc::new(Cell::new(0)),
            #[cfg(feature = "test-support")]
            pending_doc_scans: 0,
            #[cfg(feature = "test-support")]
            frame_full_doc_scans: 0,
            #[cfg(test)]
            render_count: 0,
            #[cfg(feature = "test-support")]
            selection_rects_geom: Rc::new(RefCell::new(Vec::new())),
            #[cfg(feature = "test-support")]
            current_line_geom: Rc::new(Cell::new(None)),
            block_selection_geom: Rc::new(Cell::new(None)),
            painted_inline_pills: Rc::new(RefCell::new(Vec::new())),
            autocomplete: super::autocomplete::AutocompleteState::new(if live_autocomplete {
                crate::autocomplete::platform_provider()
            } else {
                crate::autocomplete::null_provider()
            }),
        }
    }

    pub fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w)
    }

    pub fn focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        self.blink.reset_at(cx.background_executor().now());
        cx.notify();
    }

    pub fn doc(&self) -> &Editor {
        &self.doc
    }

    pub fn doc_mut(&mut self) -> &mut Editor {
        self.doc_rev = self.doc_rev.wrapping_add(1);
        &mut self.doc
    }

    pub(super) fn ensure_doc_cache(&mut self) -> CachedDoc {
        if let Some(cached) = &self.cached_doc
            && cached.rev == self.doc_rev
        {
            return cached.clone();
        }
        let prev_lines = self.cached_doc.as_ref().map(|c| Rc::clone(&c.lines));
        let lines = Rc::new(self.doc.lines());
        let spans = Rc::new(self.doc.spans());
        let groups = Rc::new(self.doc.alternatives());
        self.block_spans = lines
            .iter()
            .map(|l| CachedBlockSpan {
                start: l.range.start,
                end: l.range.end,
            })
            .collect();
        let wanted = self.block_spans.len().max(1) + 2;
        if wanted != self.list_item_count {
            let (old_range, new_mid) = compute_list_splice(
                prev_lines.as_deref().map(Vec::as_slice),
                &lines,
                self.list_item_count,
            );
            self.list.splice(old_range, new_mid);
            self.list_item_count = wanted;
        }
        #[cfg(feature = "test-support")]
        {
            self.pending_doc_scans += 1;
        }
        let cached = CachedDoc {
            rev: self.doc_rev,
            lines,
            spans,
            groups,
        };
        self.cached_doc = Some(cached.clone());
        cached
    }

    pub fn set_options_silent(&mut self, opts: EditorViewOptions) {
        if opts.lab.scope() != self.opts.lab.scope() {
            self.last_text_bounds.set(None);
        }
        self.opts = opts;
        self.sync_prediction_policy();
    }

    pub fn set_lab_view_silent(&mut self, lab: EditorLabView) {
        if lab.scope() != self.opts.lab.scope() {
            self.last_text_bounds.set(None);
        }
        self.opts.lab = lab;
    }

    pub fn scroll_y(&self) -> f32 {
        f32::from(self.list.estimated_scroll_metrics().0)
    }

    pub fn scroll_to_y(&mut self, y: f32) {
        self.smooth_scroll = None;
        self.pending_reveal = false;
        self.list.scroll_to_estimated_offset(px(y.max(0.0)));
    }

    pub fn caret_offset(&self) -> usize {
        self.caret_byte()
    }

    pub(super) fn compute_caret_alpha(&self, editor_focused: bool, now: Instant) -> f32 {
        if !self.opts.caret.is_shown() || self.opts.active_panel_vid.is_some() {
            return 0.0;
        }
        if self.opts.render_mode.is_smoke_snapshot() {
            return 1.0;
        }
        let vim_block_caret = matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        );
        if editor_focused && (self.doc.selection().is_empty() || vim_block_caret) {
            if self.opts.prefs.blink_caret {
                self.blink.alpha(now)
            } else {
                1.0
            }
        } else {
            0.0
        }
    }

    /// Resets the caret blink phase so toggling blinking on starts from a visible ON pulse.
    pub fn reset_caret_blink(&mut self, now: Instant) {
        self.blink.reset_at(now);
        self.blink_task = None;
    }

    /// True while a caret blink wake timer is scheduled on this editor.
    #[cfg(feature = "test-support")]
    pub fn has_blink_timer(&self) -> bool {
        self.blink_task.is_some()
    }

    /// Returns the caret alpha painted by the most recent [`EditorView::render`] frame.
    pub fn caret_alpha(&self) -> f32 {
        self.last_caret_alpha
    }

    #[cfg(feature = "test-support")]
    pub fn frame_stats(&self) -> FrameStats {
        FrameStats {
            blocks_shaped: self.frame_blocks_shaped.get(),
            full_doc_scans: self.frame_full_doc_scans,
        }
    }

    /// Returns the exact frame + rail bounds painted by [`EditorView`] for a whole-paragraph
    /// blockwise selection, or `None` for word/character pill selections.
    pub fn block_selection(&self) -> Option<BlockSelection> {
        self.block_selection_geom.get()
    }

    /// Returns the painted active-line highlight band bounds from the most recent frame, if any.
    #[cfg(feature = "test-support")]
    pub fn current_line_highlight(&self) -> Option<Bounds<Pixels>> {
        self.current_line_geom.get()
    }

    /// Returns the painted inline selection rectangles from the most recent frame, top to bottom.
    #[cfg(feature = "test-support")]
    pub fn selection_rects(&self) -> Vec<Bounds<Pixels>> {
        let mut rects = self.selection_rects_geom.borrow().clone();
        rects.sort_by(|a, b| {
            f32::from(a.origin.y)
                .total_cmp(&f32::from(b.origin.y))
                .then_with(|| f32::from(a.origin.x).total_cmp(&f32::from(b.origin.x)))
        });
        rects
    }

    /// Freezes the selection morph progress in `0.0..=1.0` for deterministic `--smoke` captures.
    pub fn set_smoke_selection_morph(&mut self, t: Option<f32>) {
        self.selection_morph.set_smoke_morph(t);
    }

    /// Current selection morph progress (`0.0` = pure inline pills, `1.0` = pure blockwise frame).
    #[cfg(feature = "test-support")]
    pub fn selection_mode_t(&self, cx: &App) -> f32 {
        self.selection_morph
            .value_at(cx.background_executor().now())
    }

    /// True while the 90 ms ease-out inline <-> blockwise selection morph is in flight
    /// (always false during active pointer dragging, reduced motion, and smoke-snapshot mode).
    pub fn is_selection_animating(&self, cx: &App) -> bool {
        !self.opts.render_mode.is_smoke_snapshot()
            && !self.drag_moved
            && self.opts.prefs.motion != crate::prefs::Motion::Reduced
            && self
                .selection_morph
                .is_active_at(cx.background_executor().now())
    }

    pub(super) fn sync_block_selection_anim(
        &mut self,
        lines: &[Line],
        now: Instant,
        w: &mut Window,
    ) -> SelectionMorphSample {
        let sel = self.doc.selection();
        let vim_mode = self.doc.vim_mode();
        let instant = self.opts.render_mode.is_smoke_snapshot()
            || self.drag_moved
            || self.opts.prefs.motion == crate::prefs::Motion::Reduced;
        self.selection_morph
            .sync(&sel, lines, vim_mode, instant, now, w)
    }

    pub fn visible_lines(&self) -> Vec<LineBox> {
        let map = self.cache.borrow();
        let mut keys: Vec<usize> = map.keys().copied().collect();
        keys.sort_unstable();
        let mut out = Vec::new();
        for bi in keys {
            if let Some(layout) = map.get(&bi) {
                for row in layout.rows.iter() {
                    out.push(LineBox {
                        origin: point(layout.bounds.origin.x, layout.bounds.origin.y + row.y),
                        size: size(layout.bounds.size.width, row.h),
                    });
                }
            }
        }
        out
    }

    #[cfg(feature = "test-support")]
    pub fn simulate_ime_mark(&mut self, preedit: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.replace_and_mark_text_in_range(None, preedit, None, w, cx);
    }

    #[cfg(feature = "test-support")]
    pub fn simulate_ime_commit(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, text, w, cx);
    }

    pub(super) fn apply_drag_at(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let (i, row_end) = self.hit_doc(pos);
        match self.drag {
            DragMode::Char => {
                self.select_to(i, true, row_end, cx);
            }
            DragMode::Word(a, b) => {
                let wr = self.doc.word_range_at(i);
                let lo = a.min(wr.start);
                let hi = b.max(wr.end);
                self.anchor = Some(if i < a { b } else { a });
                self.doc.select(lo..hi);
                cx.emit(EditorViewEvent::SelectionChanged);
                cx.notify();
            }
            DragMode::Line(a, b) => {
                let lr = self.doc.line_range_at(i);
                let lo = a.min(lr.start);
                let hi = b.max(lr.end);
                self.anchor = Some(if i < a { b } else { a });
                self.doc.select(lo..hi);
                cx.emit(EditorViewEvent::SelectionChanged);
                cx.notify();
            }
            DragMode::None => {}
        }
    }

    pub(super) fn update_drag_autoscroll(
        &mut self,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_pointer = Some(pos);
        let vh = f32::from(w.viewport_size().height);
        let py = f32::from(pos.y);
        let edge_delta = if py < 64.0 {
            Some(-18.0_f32)
        } else if py > vh - 64.0 {
            Some(18.0_f32)
        } else {
            None
        };
        let Some(step) = edge_delta else {
            self.drag_scroll_task = None;
            return;
        };
        self.list.scroll_by(px(step));
        if self.drag_scroll_task.is_none() {
            self.drag_scroll_task = Some(cx.spawn_in(w, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(motion::DRAG_AUTOSCROLL_TICK)
                        .await;
                    let keep_going = this
                        .update_in(cx, |ed, w, cx| {
                            if ed.drag == DragMode::None {
                                ed.drag_scroll_task = None;
                                return false;
                            }
                            let Some(ptr) = ed.drag_pointer else {
                                ed.drag_scroll_task = None;
                                return false;
                            };
                            let vh = f32::from(w.viewport_size().height);
                            let py = f32::from(ptr.y);
                            let step = if py < 64.0 {
                                -18.0_f32
                            } else if py > vh - 64.0 {
                                18.0_f32
                            } else {
                                ed.drag_scroll_task = None;
                                return false;
                            };
                            ed.list.scroll_by(px(step));
                            ed.apply_drag_at(ptr, cx);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            }));
        }
    }

    pub(super) fn stop_drag_autoscroll(&mut self) {
        self.drag = DragMode::None;
        self.drag_moved = false;
        self.drag_pointer = None;
        self.drag_scroll_task = None;
        self.lab_click_pos = None;
    }

    pub fn caret_window_position(&self) -> Option<Point<Pixels>> {
        let byte = self.caret_byte();
        let (bi, local) = self.block_local(byte)?;
        let map = self.cache.borrow();
        let layout = map.get(&bi)?;
        Some(if self.at_row_end {
            layout.position_at_row_end(local)
        } else {
            layout.position_for(local)
        })
    }

    /// Actual window bounds of a link or word in a shaped block.
    pub(crate) fn text_bounds(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let (block, start) = self.block_local(range.start)?;
        let (end_block, end) = self.block_local(range.end)?;
        let map = self.cache.borrow();
        let layout = map.get(&block)?;
        let a = layout.position_for(start);
        let b = if block == end_block {
            layout.position_at_row_end(end)
        } else {
            a
        };
        Some(Bounds::new(
            point(a.x.min(b.x), a.y),
            size(
                (a.x - b.x).abs().max(px(1.0)),
                b.y - a.y + layout.line_height,
            ),
        ))
    }

    /// Keyboard / Vim / edit caret reveal with a generous scroll margin (`editor.css:9`
    /// `scroll-padding-block`): the viewport follows BEFORE the caret reaches the edge and
    /// keeps the active line away from the top/bottom bands.
    pub fn reveal_caret(&mut self) {
        self.pending_reveal = true;
        if self.apply_caret_margin().is_none() {
            let byte = self.caret_byte();
            if let Some((bi, _)) = self.block_local(byte) {
                let vh = f32::from(self.list.viewport_bounds().size.height);
                if vh > 1.0 {
                    let top_item = self.list.logical_scroll_top().item_ix;
                    let lh = self.opts.prefs.line_height();
                    let margin = caret_scroll_margin(vh, lh);
                    let target_y = if bi + 1 < top_item {
                        margin
                    } else {
                        (vh - margin).max(margin)
                    };
                    self.list.keep_at(bi + 1, 0.5, px(target_y));
                } else {
                    self.list.scroll_to_reveal_item(bi + 1);
                }
            }
        }
    }

    /// Scroll so the caret row sits inside `[top + margin, bottom - margin]` of the list
    /// viewport. Returns `None` when the caret's block has no painted layout yet (off-screen),
    /// `Some(true)` when it scrolled and `Some(false)` when the caret was already inside.
    pub(super) fn apply_caret_margin(&mut self) -> Option<bool> {
        let vb = self.list.viewport_bounds();
        let vh = f32::from(vb.size.height);
        if vh <= 1.0 {
            return None;
        }
        let byte = self.caret_byte();
        let (bi, local) = self.block_local(byte)?;
        let (caret_y, block_top, block_h, lh) = {
            let map = self.cache.borrow();
            let layout = map.get(&bi)?;
            let p = if self.at_row_end {
                layout.position_at_row_end(local)
            } else {
                layout.position_for(local)
            };
            (
                f32::from(p.y),
                f32::from(layout.bounds.top()),
                f32::from(layout.bounds.size.height).max(1.0),
                f32::from(layout.line_height),
            )
        };
        // Content-space caret top, independent of scrolls since the cache was painted.
        let content_y = caret_y - f32::from(vb.top()) + self.painted_scroll_y;
        let margin = caret_scroll_margin(vh, lh);
        let cur = self.scroll_y();
        let top_limit = cur + margin;
        let bottom_limit = cur + vh - margin;
        let (delta, keep_target) = if content_y < top_limit {
            let share = ((caret_y - block_top) / block_h).clamp(0.0, 1.0);
            (content_y - top_limit, Some((share, margin)))
        } else if content_y + lh > bottom_limit {
            let share = ((caret_y + lh - block_top) / block_h).clamp(0.0, 1.0);
            (content_y + lh - bottom_limit, Some((share, vh - margin)))
        } else {
            (0.0, None)
        };
        let delta = if cur + delta < 0.0 { -cur } else { delta };
        if delta.abs() < 0.5 {
            return Some(false);
        }
        let measured_y = -f32::from(self.list.scroll_px_offset_for_scrollbar().y);
        let has_unmeasured_above = (cur - measured_y).abs() > 0.5;
        if has_unmeasured_above && let Some((share, target_y)) = keep_target {
            self.list.keep_at(bi + 1, share, px(target_y));
        } else {
            self.list.scroll_by(px(delta));
        }
        Some(true)
    }

    pub fn replace_selection(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        cx: &mut Context<Self>,
    ) {
        let marked = self.marked.take();
        let replaced_range = range.is_some() || marked.is_some();
        if let Some(r) = range.map(|r| from16(self.doc.text(), r)).or(marked) {
            self.doc.select(r);
        }
        self.doc.insert(s);
        self.caret_lead = CaretLead::PointerOrTyping;
        self.anchor = None;
        self.at_row_end = false;
        self.hover = None;
        self.hovered_link = None;
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.on_typed_text(s, replaced_range, cx);
        self.reveal_caret();
        cx.emit(EditorViewEvent::Edited);
        cx.notify();
    }

    pub fn sync_list_len(&mut self) {
        self.doc_rev = self.doc_rev.wrapping_add(1);
        drop(self.ensure_doc_cache());
    }

    pub(super) fn caret_byte(&self) -> usize {
        if matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            return self.doc.vim_cursor();
        }
        let r = self.doc.selection();
        if self.anchor == Some(r.end) && !r.is_empty() {
            r.start
        } else if self.anchor == Some(r.start) && !r.is_empty() {
            r.end
        } else {
            self.doc.caret()
        }
    }

    pub(super) fn block_local(&self, byte: usize) -> Option<(usize, usize)> {
        if self.block_spans.is_empty() {
            let lines = self.doc.lines();
            for (i, l) in lines.iter().enumerate() {
                if byte >= l.range.start && byte <= l.range.end {
                    return Some((i, byte - l.range.start));
                }
            }
            return None;
        }
        let idx = self.block_spans.partition_point(|s| s.end < byte);
        if let Some(s) = self.block_spans.get(idx)
            && byte >= s.start
        {
            return Some((idx, byte - s.start));
        }
        self.block_spans
            .last()
            .map(|s| (self.block_spans.len() - 1, s.end - s.start))
    }

    pub(super) fn hit_doc(&self, p: Point<Pixels>) -> (usize, bool) {
        let Some((bi, local, row_end)) = hit_test(&self.cache, p) else {
            return (0, false);
        };
        if let Some(span) = self.block_spans.get(bi) {
            let raw = (span.start + local).min(span.end);
            (self.doc.text().floor_char_boundary(raw), row_end)
        } else {
            (0, false)
        }
    }

    /// Pointer caret move: the caret lands under the mouse, so never margin-scroll the page
    /// away from it (drag edge auto-scroll owns scrolling during drags).
    pub(super) fn select_to(
        &mut self,
        i: usize,
        extend: bool,
        row_end: bool,
        cx: &mut Context<Self>,
    ) {
        let i = self
            .doc
            .text()
            .floor_char_boundary(i.min(self.doc.text().len()));
        let a = if extend {
            *self.anchor.get_or_insert(self.doc.selection().start)
        } else {
            self.anchor = None;
            i
        };
        self.at_row_end = row_end;
        self.doc.select(a.min(i)..a.max(i));
        self.dismiss_prediction();
        self.blink.reset_at(cx.background_executor().now());
        cx.emit(EditorViewEvent::SelectionChanged);
        cx.notify();
    }

    /// Keyboard caret move: select, then reveal the caret with the scroll margin.
    pub(super) fn go(&mut self, i: usize, extend: bool, row_end: bool, cx: &mut Context<Self>) {
        self.caret_lead = CaretLead::KeyboardNav;
        self.select_to(i, extend, row_end, cx);
        self.reveal_caret();
    }

    pub(super) fn try_hover_cycle(&mut self, delta: i32, cx: &mut Context<Self>) -> bool {
        let Some(h) = self.hover else {
            return false;
        };
        if self.opts.mode.is_read_mode() || !self.opts.marks.is_shown() {
            return false;
        }
        let saved = self.doc.selection();
        self.doc.select(h..h);
        if self.doc.cycle(delta) {
            let next_start = self.doc.selection().start;
            self.hover = Some(next_start);
            if let Some(cycle) = self.doc.take_last_cycle() {
                cx.emit(EditorViewEvent::CycleTone {
                    vid: cycle.vid,
                    from: cycle.from,
                    to: cycle.to,
                });
            }
            self.sync_list_len();
            cx.emit(EditorViewEvent::Edited);
            cx.notify();
            return true;
        }
        self.doc.select(saved);
        false
    }

    pub(super) fn move_vertical(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let byte = self.caret_byte();
        let target: Option<(usize, bool)> = (|| {
            let (bi, local) = self.block_local(byte)?;
            let map = self.cache.borrow();
            let cur_layout = map.get(&bi)?;
            let ri = cur_layout.row_index_for_caret(local, self.at_row_end);
            let cur_pos = if self.at_row_end {
                cur_layout.position_at_row_end(local)
            } else {
                cur_layout.position_for(local)
            };
            if down {
                if ri + 1 < cur_layout.rows.len() {
                    let (ix, end) = cur_layout.caret_in_row(ri + 1, cur_pos.x);
                    return Some((self.block_spans[bi].start + ix, end));
                }
                let next_bi = bi + 1;
                if next_bi < self.block_spans.len() {
                    if let Some(nl) = map.get(&next_bi)
                        && !nl.rows.is_empty()
                    {
                        let (ix, end) = nl.caret_in_row(0, cur_pos.x);
                        return Some((self.block_spans[next_bi].start + ix, end));
                    }
                    return Some((self.block_spans[next_bi].start, false));
                }
            } else {
                if ri > 0 {
                    let (ix, end) = cur_layout.caret_in_row(ri - 1, cur_pos.x);
                    return Some((self.block_spans[bi].start + ix, end));
                }
                if bi > 0 {
                    let prev_bi = bi - 1;
                    if let Some(pl) = map.get(&prev_bi)
                        && !pl.rows.is_empty()
                    {
                        let (ix, end) = pl.caret_in_row(pl.rows.len() - 1, cur_pos.x);
                        return Some((self.block_spans[prev_bi].start + ix, end));
                    }
                    return Some((self.block_spans[prev_bi].end, false));
                }
            }
            None
        })();

        if let Some((ix, end)) = target {
            self.go(ix, extend, end, cx);
        }
    }

    /// Effective hovered alternative group for `hover_byte`, matching the guard in `render()`.
    pub(super) fn effective_hover_alt_at(
        &self,
        hover_byte: Option<usize>,
    ) -> Option<(Range<usize>, Scope)> {
        if self.opts.mode.is_read_mode()
            || !self.opts.marks.is_shown()
            || self.opts.panel_dim_t >= 0.01
        {
            return None;
        }
        let groups = match &self.cached_doc {
            Some(c) if c.rev == self.doc_rev => c.groups.as_slice(),
            _ => return None,
        };
        resolve_hover_target(groups, hover_byte, CaretTintQuery::None)
    }

    /// Moves focus and caret (preserving an existing selection that contains `position`)
    /// before opening the editor context menu (`web/src/features/contextmenu.ts:122-135`).
    pub fn prepare_context_menu_at(
        &mut self,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.opts.mode.is_read_mode() {
            return false;
        }
        self.focus.focus(w, cx);
        let (i, row_end) = self.hit_doc(position);
        let selection = self.doc.selection();
        if selection.is_empty() || i < selection.start || i > selection.end {
            self.select_to(i, false, row_end, cx);
        }
        true
    }
}

pub use super::lab_hit::BandScroll;

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.doc.text();
        let br = from16(s, r);
        *actual = Some(to16(s, br.clone()));
        Some(s[br].to_owned())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.doc.text().encode_utf16().count())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let sel = self.doc.selection();
        Some(UTF16Selection {
            range: to16(self.doc.text(), sel.clone()),
            reversed: self.anchor == Some(sel.end) && !sel.is_empty(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| to16(self.doc.text(), r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.dismiss_prediction();
        if self.doc.composition_cancel() {
            self.sync_list_len();
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            return;
        }
        if self.doc.composition_range().is_some() {
            let br = r.map(|r| from16(self.doc.text(), r));
            let changed = self.doc.composition_commit(br, s);
            self.caret_lead = CaretLead::PointerOrTyping;
            self.marked = None;
            self.dismiss_prediction();
            self.anchor = None;
            self.at_row_end = false;
            self.hover = None;
            self.hovered_link = None;
            self.blink.reset_at(cx.background_executor().now());
            self.sync_list_len();
            self.reveal_caret();
            if changed {
                cx.emit(EditorViewEvent::Edited);
            }
            cx.notify();
            return;
        }
        self.replace_selection(r, s, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.doc.vim_mode(),
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            return;
        }
        let br = r.map(|r| from16(self.doc.text(), r));
        let marked = self.doc.composition_update(br, s);
        self.dismiss_prediction();
        self.caret_lead = CaretLead::PointerOrTyping;
        self.anchor = None;
        self.at_row_end = false;
        self.hover = None;
        self.clear_hovered_link(cx);
        self.blink.reset_at(cx.background_executor().now());
        self.sync_list_len();
        self.reveal_caret();
        self.marked = marked.clone();
        if let (Some(m), Some(sel16)) = (marked, sel) {
            let sr = from16(s, sel16);
            self.doc.select(m.start + sr.start..m.start + sr.end);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let br = from16(self.doc.text(), r);
        let (bi, local_a) = self.block_local(br.start)?;
        let (_, local_b) = self.block_local(br.end)?;
        let map = self.cache.borrow();
        let layout = map.get(&bi)?;
        let p0 = layout.position_for(local_a);
        let p1 = layout.position_for(local_b);
        Some(Bounds::new(
            p0,
            size((p1.x - p0.x).max(px(1.0)), layout.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (i, _) = self.hit_doc(p);
        Some(to16(self.doc.text(), i..i).start)
    }
}

/// Scroll margin kept between the caret row and the viewport edges: ~22% of the viewport,
/// never less than the scroll fade band plus one line, never more than ~40%.
pub(super) fn caret_scroll_margin(viewport_h: f32, line_h: f32) -> f32 {
    let fade = super::metrics::SCROLL_FADE_END_PX + line_h;
    (viewport_h * 0.22).max(fade).min(viewport_h * 0.4)
}
