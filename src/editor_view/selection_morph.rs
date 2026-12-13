//! Smooth inline-pills <-> blockwise-frame selection morph state machine.
//!
//! Tracks transitions between `Empty`, `Inline`, and `Blockwise` selection presentation
//! so toggling between inline pills and a unified blockwise frame (e.g. Vim `v` <-> `V`,
//! double-click -> triple-click, or Shift-expanding to a full paragraph) morphs smoothly
//! over `motion::SELECTION_FRAME` (~90 ms ease-out) while staying rock-steady (`t = 1.0`,
//! zero animation) during consecutive `Blockwise -> Blockwise` steps (`V` + `j`/`k`).

use std::ops::Range;
use std::time::Instant;

use editor::{Line, VimMode};
use gpui::Window;

use super::selection::blockwise_selection_span;
use crate::anim::{Easing, Tween};
use crate::design::motion;

/// Three-state presentation mode for the editor selection underlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SelectionPaintMode {
    #[default]
    Empty,
    Inline,
    Blockwise,
}

/// Per-frame morph parameters fed into [`super::selection::EditorSelectionPaint`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SelectionMorphSample {
    pub(super) t: f32,
    pub(super) cross_fade_pills: bool,
    pub(super) morph_block_span: Option<(usize, usize)>,
}

/// Stateful tween controller for inline <-> blockwise selection transitions.
pub(super) struct SelectionMorphState {
    anim: Tween,
    last_mode: SelectionPaintMode,
    last_block_span: Option<(usize, usize)>,
    cross_fade: bool,
    smoke_morph_t: Option<f32>,
}

impl SelectionMorphState {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            anim: Tween::settled_at(0.0, now),
            last_mode: SelectionPaintMode::Empty,
            last_block_span: None,
            cross_fade: false,
            smoke_morph_t: None,
        }
    }

    pub(super) fn set_smoke_morph(&mut self, t: Option<f32>) {
        self.smoke_morph_t = t.map(|v| v.clamp(0.0, 1.0));
    }

    #[cfg(feature = "test-support")]
    pub(super) fn value_at(&self, now: Instant) -> f32 {
        self.anim.value_at(now)
    }

    pub(super) fn is_active_at(&self, now: Instant) -> bool {
        self.anim.is_active_at(now)
    }

    pub(super) fn settle_for_drag(&mut self, now: Instant) {
        self.cross_fade = false;
        let target = if self.last_mode == SelectionPaintMode::Blockwise {
            1.0
        } else {
            0.0
        };
        self.anim.set_settled_at(target, now);
    }

    pub(super) fn sync(
        &mut self,
        sel: &Range<usize>,
        lines: &[Line],
        vim_mode: VimMode,
        instant: bool,
        now: Instant,
        w: &mut Window,
    ) -> SelectionMorphSample {
        let current_block_sel = blockwise_selection_span(sel, lines, vim_mode);
        let next_mode = if current_block_sel.is_some() {
            SelectionPaintMode::Blockwise
        } else if !sel.is_empty() {
            SelectionPaintMode::Inline
        } else {
            SelectionPaintMode::Empty
        };

        if let Some(forced_t) = self.smoke_morph_t {
            let t = forced_t.clamp(0.0, 1.0);
            if current_block_sel.is_some() {
                self.last_block_span = current_block_sel;
            }
            self.last_mode = next_mode;
            self.anim.set_settled_at(t, now);
            return SelectionMorphSample {
                t,
                cross_fade_pills: true,
                morph_block_span: self.last_block_span,
            };
        }

        if instant {
            let settled_t = if next_mode == SelectionPaintMode::Blockwise {
                1.0
            } else {
                0.0
            };
            self.last_mode = next_mode;
            self.last_block_span = current_block_sel;
            self.cross_fade = false;
            self.anim.set_settled_at(settled_t, now);
            return SelectionMorphSample {
                t: settled_t,
                cross_fade_pills: false,
                morph_block_span: self.last_block_span,
            };
        }

        let prev_mode = self.last_mode;
        if next_mode != prev_mode {
            self.last_mode = next_mode;
            match (prev_mode, next_mode) {
                (SelectionPaintMode::Empty, SelectionPaintMode::Blockwise) => {
                    self.cross_fade = false;
                    self.anim.set_settled_at(0.0, now);
                    self.anim
                        .animate_to_at(1.0, motion::SELECTION_FRAME, Easing::EaseOut, now);
                }
                (SelectionPaintMode::Inline, SelectionPaintMode::Blockwise) => {
                    self.cross_fade = true;
                    self.anim
                        .animate_to_at(1.0, motion::SELECTION_FRAME, Easing::EaseOut, now);
                }
                (SelectionPaintMode::Blockwise, SelectionPaintMode::Inline) => {
                    self.cross_fade = true;
                    self.anim
                        .animate_to_at(0.0, motion::SELECTION_FRAME, Easing::EaseOut, now);
                }
                (_, SelectionPaintMode::Empty) => {
                    self.cross_fade = false;
                    self.last_block_span = None;
                    self.anim.set_settled_at(0.0, now);
                }
                (SelectionPaintMode::Empty, SelectionPaintMode::Inline) => {
                    self.cross_fade = false;
                    self.anim.set_settled_at(0.0, now);
                }
                _ => {}
            }
        }

        if let Some(span) = current_block_sel {
            self.last_block_span = Some(span);
        }

        if self.anim.is_active_at(now) {
            w.request_animation_frame();
        } else {
            self.cross_fade = false;
            if next_mode != SelectionPaintMode::Blockwise {
                self.last_block_span = None;
            }
        }
        SelectionMorphSample {
            t: self.anim.value_at(now),
            cross_fade_pills: self.cross_fade,
            morph_block_span: self.last_block_span,
        }
    }
}
