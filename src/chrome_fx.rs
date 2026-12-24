//! Pure chrome interaction state machines: hover tooltips (`web/src/features/tooltips.ts`),
//! Runaway LinkedIn gag (`web/src/fx/flee.ts`, `web/src/features/share.ts:416-496`),
//! and document/selection word & character counting (`web/src/features/readmode.ts`).

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, BoxShadow, Div, FontWeight, Pixels, Point, Size, Styled, div, point,
    prelude::*, px,
};

use crate::anim::{CHROME_TOOLTIP_DELAY, Easing, TOOLTIP_FADE, Tween};
use crate::chrome::{
    ALTERNATES_BOTTOM, ALTERNATES_CENTER_OFFSET_X, BOTTOM_LEFT_OFFSET, BOTTOM_RIGHT_OFFSET,
    ICON_SQUARE_SIZE, ICON_WIDE_HEIGHT, ICON_WIDE_WIDTH, LAB_BOTTOM, LAB_CENTER_OFFSET_X,
    LAB_HEIGHT, LAB_WIDTH, LINKEDIN_DEFAULT_CENTER_X, LINKEDIN_DEFAULT_UP, MONO_FONT,
    OVERFLOW_RIGHT, REVIEW_RIGHT, SHARE_LEFT, SHORTCUTS_RIGHT, SHORTCUTS_TOP, TITLEBAR_HEIGHT,
    ThemePalette, WORDCOUNT_LEFT, WORDCOUNT_TOP, hsla_hex, hsla_hex_alpha,
};
use crate::prefs::Keybindings;

/// Interactive window chrome control identifier (`web/index.html:83-156`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeControl {
    WordCount,
    Shortcuts,
    Share,
    Lab,
    Alternates,
    Review,
    Overflow,
}

impl ChromeControl {
    /// Returns the hover tooltip label for a chrome control.
    ///
    /// Uses the primary macOS chord from `prefs.keybindings` whenever bound. `Share` and
    /// `Shortcuts` have no default keybinding so they fall back to their name until bound.
    /// `WordCount` uses no custom `#tooltip`.
    pub fn tip_label(self, bindings: &Keybindings) -> Option<String> {
        let first_key =
            |cmd: &str| -> Option<String> { crate::design::keycap::primary_chord(bindings, cmd) };
        match self {
            Self::WordCount => None,
            Self::Shortcuts => first_key("shortcuts").or_else(|| Some("Shortcuts".to_string())),
            Self::Share => first_key("share").or_else(|| Some("Share".to_string())),
            Self::Lab => first_key("lab"),
            Self::Alternates => first_key("alternates"),
            Self::Review => first_key("review"),
            Self::Overflow => first_key("overflow"),
        }
    }

    /// Logical center point `(x, y)` of this control in window coordinates.
    pub fn anchor_center(self, viewport: Size<Pixels>) -> (f32, f32) {
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        match self {
            Self::WordCount => (WORDCOUNT_LEFT + 72.0, WORDCOUNT_TOP + 12.0),
            Self::Shortcuts => (
                vw - SHORTCUTS_RIGHT - ICON_WIDE_WIDTH * 0.5,
                SHORTCUTS_TOP + ICON_WIDE_HEIGHT * 0.5,
            ),
            Self::Share => (
                SHARE_LEFT + ICON_SQUARE_SIZE * 0.5,
                vh - BOTTOM_LEFT_OFFSET - ICON_SQUARE_SIZE * 0.5,
            ),
            Self::Lab => (
                vw * 0.5 + LAB_CENTER_OFFSET_X + LAB_WIDTH * 0.5,
                vh - LAB_BOTTOM - LAB_HEIGHT * 0.5,
            ),
            Self::Alternates => (
                vw * 0.5 + ALTERNATES_CENTER_OFFSET_X + ICON_WIDE_WIDTH * 0.5,
                vh - ALTERNATES_BOTTOM - ICON_WIDE_HEIGHT * 0.5,
            ),
            Self::Review => (
                vw - REVIEW_RIGHT - ICON_WIDE_WIDTH * 0.5,
                vh - BOTTOM_RIGHT_OFFSET - ICON_WIDE_HEIGHT * 0.5,
            ),
            Self::Overflow => (
                vw - OVERFLOW_RIGHT - ICON_WIDE_WIDTH * 0.5,
                vh - BOTTOM_RIGHT_OFFSET - ICON_WIDE_HEIGHT * 0.5,
            ),
        }
    }
}

/// Skip entrance fade when sweeping between adjacent controls within 200 ms (`tooltips.ts:5`).
pub const TOOLTIP_INSTANT_WINDOW: Duration = Duration::from_millis(200);

#[derive(Clone, Debug)]
struct TooltipNote {
    control: ChromeControl,
    text: String,
    expires_at: Instant,
}

#[derive(Clone, Debug)]
enum TooltipPhase {
    Hidden {
        last_hidden_at: Option<Instant>,
    },
    /// Waiting for `CHROME_TOOLTIP_DELAY` (600 ms) of steady hover before showing the tooltip.
    Pending {
        show_at: Instant,
    },
    Showing {
        instant: bool,
        fade: Tween,
    },
}

/// Resolved tooltip ready to paint and expose on [`crate::ChromeSnapshot`].
#[derive(Clone, Debug, PartialEq)]
pub struct VisibleTooltip {
    pub control: ChromeControl,
    pub text: String,
    pub is_note: bool,
    pub instant: bool,
    pub alpha: f32,
}

/// Pure hover tooltip & status note state machine (`web/src/features/tooltips.ts`).
#[derive(Clone, Debug)]
pub struct TooltipState {
    hovered: Option<ChromeControl>,
    note: Option<TooltipNote>,
    phase: TooltipPhase,
}

impl TooltipState {
    pub fn new(_now: Instant) -> Self {
        Self {
            hovered: None,
            note: None,
            phase: TooltipPhase::Hidden {
                last_hidden_at: None,
            },
        }
    }

    pub fn hovered(&self) -> Option<ChromeControl> {
        self.hovered
    }

    fn prune_expired(&mut self, now: Instant) -> bool {
        if let Some(note) = &self.note
            && now >= note.expires_at
        {
            self.note = None;
            if self.hovered.is_none() || self.hovered == Some(ChromeControl::WordCount) {
                self.phase = TooltipPhase::Hidden {
                    last_hidden_at: None,
                };
            } else {
                self.phase = TooltipPhase::Pending {
                    show_at: now + CHROME_TOOLTIP_DELAY,
                };
            }
            return true;
        }
        false
    }

    fn show_note_phase(&mut self, now: Instant) {
        let mut fade = Tween::settled_at(0.0, now);
        fade.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, now);
        self.phase = TooltipPhase::Showing {
            instant: false,
            fade,
        };
    }

    fn begin_hover_phase(&mut self, now: Instant) {
        let sweep = match self.phase {
            TooltipPhase::Showing { .. } => true,
            TooltipPhase::Pending { show_at } => now >= show_at,
            TooltipPhase::Hidden { last_hidden_at } => last_hidden_at
                .is_some_and(|t| now.saturating_duration_since(t) < TOOLTIP_INSTANT_WINDOW),
        };
        if sweep {
            self.phase = TooltipPhase::Showing {
                instant: true,
                fade: Tween::settled_at(1.0, now),
            };
        } else if CHROME_TOOLTIP_DELAY.is_zero() {
            let mut fade = Tween::settled_at(0.0, now);
            fade.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, now);
            self.phase = TooltipPhase::Showing {
                instant: false,
                fade,
            };
        } else {
            self.phase = TooltipPhase::Pending {
                show_at: now + CHROME_TOOLTIP_DELAY,
            };
        }
    }

    fn hide_if_idle(&mut self, now: Instant) {
        if self.note.is_none() && self.hovered.is_none() {
            let was_visible = match self.phase {
                TooltipPhase::Showing { .. } => true,
                TooltipPhase::Pending { show_at } => now >= show_at,
                TooltipPhase::Hidden { .. } => false,
            };
            if !matches!(self.phase, TooltipPhase::Hidden { .. }) {
                self.phase = TooltipPhase::Hidden {
                    last_hidden_at: was_visible.then_some(now),
                };
            }
        }
    }

    /// Handles pointer enter on `control`. Returns `true` if hover or tooltip state changed.
    pub fn attend_enter(
        &mut self,
        control: ChromeControl,
        bindings: &Keybindings,
        now: Instant,
    ) -> bool {
        let pruned = self.prune_expired(now);
        if self.hovered == Some(control) {
            return pruned;
        }
        self.hovered = Some(control);
        if self.note.is_some() {
            return true;
        }
        if control.tip_label(bindings).is_some() {
            self.begin_hover_phase(now);
        } else if !matches!(self.phase, TooltipPhase::Hidden { .. }) {
            let was_visible = match self.phase {
                TooltipPhase::Showing { .. } => true,
                TooltipPhase::Pending { show_at } => now >= show_at,
                TooltipPhase::Hidden { .. } => false,
            };
            // Hovering a control with no `data-tip` (e.g. WordCount) hides `#tooltip` (`tooltips.ts:29`).
            self.phase = TooltipPhase::Hidden {
                last_hidden_at: was_visible.then_some(now),
            };
        }
        true
    }

    /// Handles pointer leave from `control`. Returns `true` if hover or tooltip state changed.
    pub fn attend_leave(&mut self, control: ChromeControl, now: Instant) -> bool {
        let pruned = self.prune_expired(now);
        if self.hovered != Some(control) {
            return pruned;
        }
        self.hovered = None;
        self.hide_if_idle(now);
        true
    }

    /// Dismisses any visible/pending tooltip or status note on click while keeping `hovered`
    /// synchronized with GPUI's `on_hover` element state so leaving and re-entering stays clean.
    pub fn dismiss_for_click(&mut self, now: Instant) {
        self.prune_expired(now);
        self.note = None;
        self.phase = TooltipPhase::Hidden {
            last_hidden_at: None,
        };
    }

    /// Dismisses only an active status note while resuming any steady hover cleanly.
    pub fn dismiss_note(&mut self, now: Instant) -> bool {
        self.prune_expired(now);
        if self.note.take().is_none() {
            return false;
        }
        if self.hovered.is_none() || self.hovered == Some(ChromeControl::WordCount) {
            self.phase = TooltipPhase::Hidden {
                last_hidden_at: None,
            };
        } else {
            self.phase = TooltipPhase::Pending {
                show_at: now + CHROME_TOOLTIP_DELAY,
            };
        }
        true
    }

    /// Clears any active hover state (e.g. when Read Mode unmounts chrome controls).
    pub fn clear_hover(&mut self, now: Instant) {
        self.prune_expired(now);
        if self.hovered.take().is_some() && self.note.is_none() {
            self.phase = TooltipPhase::Hidden {
                last_hidden_at: None,
            };
        }
    }

    /// Clears hover state only when `control` is the active hover target (e.g. when a right
    /// drawer slides over the top-right Shortcuts icon).
    pub fn clear_hover_control(&mut self, control: ChromeControl, now: Instant) -> bool {
        if self.hovered != Some(control) {
            return false;
        }
        self.clear_hover(now);
        true
    }

    pub fn say(
        &mut self,
        control: ChromeControl,
        text: impl Into<String>,
        duration: Duration,
        now: Instant,
    ) {
        self.prune_expired(now);
        self.note = Some(TooltipNote {
            control,
            text: text.into(),
            expires_at: now + duration,
        });
        self.show_note_phase(now);
    }

    /// Next deadline at which the window must wake to either expire an active status note
    /// or promote a pending hover tooltip to `Showing`.
    pub fn next_wake_at(&self, now: Instant) -> Option<Instant> {
        if let Some(note) = &self.note {
            return (note.expires_at > now).then_some(note.expires_at);
        }
        self.hovered?;
        match self.phase {
            TooltipPhase::Pending { show_at } if show_at > now => Some(show_at),
            _ => None,
        }
    }

    /// Remaining hover delay before a pending chrome tooltip should appear, or `None` when idle.
    #[cfg(test)]
    pub fn pending_delay(&self, now: Instant) -> Option<Duration> {
        if self.note.is_some() || self.hovered.is_none() {
            return None;
        }
        match self.phase {
            TooltipPhase::Pending { show_at } if show_at > now => Some(show_at - now),
            _ => None,
        }
    }

    /// Prunes expired status notes and promotes a due pending hover tooltip to `Showing`.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = self.prune_expired(now);
        if self.note.is_some() || self.hovered.is_none() {
            return changed;
        }
        if let TooltipPhase::Pending { show_at } = self.phase
            && now >= show_at
        {
            let mut fade = Tween::settled_at(0.0, now);
            fade.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, now);
            self.phase = TooltipPhase::Showing {
                instant: false,
                fade,
            };
            changed = true;
        }
        changed
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        match self.phase {
            TooltipPhase::Showing { fade, .. } => fade.is_active_at(now),
            TooltipPhase::Pending { show_at } => {
                now >= show_at && now.saturating_duration_since(show_at) < TOOLTIP_FADE
            }
            TooltipPhase::Hidden { .. } => false,
        }
    }

    /// Computes the currently visible tooltip, applying Read Mode & Share menu suppression
    /// (`chrome.css:253-256`: hover tooltips hide, status notes remain visible).
    pub fn visible_tooltip(
        &self,
        read_mode: bool,
        share_menu: bool,
        bindings: &Keybindings,
        now: Instant,
    ) -> Option<VisibleTooltip> {
        if let Some(note) = &self.note
            && now < note.expires_at
        {
            let (instant, alpha) = match self.phase {
                TooltipPhase::Showing { instant, fade } => {
                    (instant, fade.value_at(now).clamp(0.0, 1.0))
                }
                TooltipPhase::Hidden { .. } | TooltipPhase::Pending { .. } => (false, 1.0),
            };
            return Some(VisibleTooltip {
                control: note.control,
                text: note.text.clone(),
                is_note: true,
                instant,
                alpha,
            });
        }
        if read_mode || share_menu {
            return None;
        }
        let (instant, alpha) = match self.phase {
            TooltipPhase::Showing { instant, fade } => {
                (instant, fade.value_at(now).clamp(0.0, 1.0))
            }
            TooltipPhase::Pending { show_at } => {
                if now < show_at {
                    return None;
                }
                let mut fade = Tween::settled_at(0.0, show_at);
                fade.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, show_at);
                (false, fade.value_at(now).clamp(0.0, 1.0))
            }
            TooltipPhase::Hidden { .. } => return None,
        };
        let control = self.hovered?;
        let text = control.tip_label(bindings)?;
        Some(VisibleTooltip {
            control,
            text,
            is_note: false,
            instant,
            alpha,
        })
    }
}

/// Runaway LinkedIn gag button state machine (`web/src/fx/flee.ts`, `web/src/features/share.ts:416-496`).
const LINKEDIN_ESCAPES: u8 = 6;
const LINKEDIN_NEAR: f32 = 25.0;
const LINKEDIN_JUMP_MIN: f32 = 90.0;
const LINKEDIN_JUMP_MAX: f32 = 120.0;
const LINKEDIN_MARGIN: f32 = 18.0;
const LINKEDIN_HOP_DURATION: Duration = Duration::from_millis(280);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkedInEvent {
    None,
    Fled,
    BlownUp,
}

#[derive(Clone, Debug)]
enum LinkedInPhase {
    Disabled,
    Active {
        escapes: u8,
        hop_x: Tween,
        hop_up: Tween,
        seed: u64,
    },
    BlownUp,
}

#[derive(Clone, Debug)]
pub struct LinkedInGag {
    phase: LinkedInPhase,
}

impl LinkedInGag {
    pub fn new(enabled: bool, now: Instant) -> Self {
        let phase = if enabled {
            Self::fresh_active(now)
        } else {
            LinkedInPhase::Disabled
        };
        Self { phase }
    }

    fn fresh_active(now: Instant) -> LinkedInPhase {
        LinkedInPhase::Active {
            escapes: 0,
            hop_x: Tween::settled_at(LINKEDIN_DEFAULT_CENTER_X, now),
            hop_up: Tween::settled_at(LINKEDIN_DEFAULT_UP, now),
            seed: 0x51a7_9e37_79b9_7f4a,
        }
    }

    pub fn sync_enabled(&mut self, enabled: bool, now: Instant) {
        match (&self.phase, enabled) {
            (LinkedInPhase::Disabled, true) => self.phase = Self::fresh_active(now),
            (LinkedInPhase::Active { .. } | LinkedInPhase::BlownUp, false) => {
                self.phase = LinkedInPhase::Disabled;
            }
            _ => {}
        }
    }

    pub fn is_visible(&self, read_mode: bool) -> bool {
        !read_mode && matches!(self.phase, LinkedInPhase::Active { .. })
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        matches!(
            &self.phase,
            LinkedInPhase::Active { hop_x, hop_up, .. }
                if hop_x.is_active_at(now) || hop_up.is_active_at(now)
        )
    }

    /// Returns `(left, bottom)` for layout, clamped inside the viewport.
    pub fn position(&self, viewport: Size<Pixels>, now: Instant) -> Option<(f32, f32)> {
        let LinkedInPhase::Active { hop_x, hop_up, .. } = &self.phase else {
            return None;
        };
        let vw = f32::from(viewport.width).max(64.0);
        let vh = f32::from(viewport.height).max(64.0);
        let cx = hop_x.value_at(now);
        let up = hop_up.value_at(now);
        let left = (cx - 10.0).clamp(8.0, (vw - 28.0).max(8.0));
        let bottom = (up - 10.0).clamp(8.0, (vh - 28.0).max(8.0));
        Some((left, bottom))
    }

    pub fn on_mouse_move(
        &mut self,
        pointer: Point<Pixels>,
        viewport: Size<Pixels>,
        read_mode: bool,
        reduced_motion: bool,
        now: Instant,
    ) -> LinkedInEvent {
        if read_mode {
            return LinkedInEvent::None;
        }
        let Some((left, bottom)) = self.position(viewport, now) else {
            return LinkedInEvent::None;
        };
        let LinkedInPhase::Active {
            escapes,
            hop_x,
            hop_up,
            seed,
        } = &mut self.phase
        else {
            return LinkedInEvent::None;
        };

        let vw = f32::from(viewport.width).max(64.0);
        let vh = f32::from(viewport.height).max(64.0);
        let cur_x = left + 10.0;
        let cur_y = vh - (bottom + 10.0);
        let px_f = f32::from(pointer.x);
        let py_f = f32::from(pointer.y);
        if (cur_x - px_f).hypot(cur_y - py_f) > LINKEDIN_NEAR {
            return LinkedInEvent::None;
        }

        if *escapes >= LINKEDIN_ESCAPES {
            self.phase = LinkedInPhase::BlownUp;
            return LinkedInEvent::BlownUp;
        }

        *escapes += 1;
        let next_rand = |s: &mut u64| -> f32 {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((*s >> 40) as f32) / ((1u32 << 24) as f32)
        };
        let (to_x, to_y) = flee_to(
            (cur_x, cur_y),
            (px_f, py_f),
            (
                LINKEDIN_MARGIN,
                LINKEDIN_MARGIN,
                vw - LINKEDIN_MARGIN,
                vh - LINKEDIN_MARGIN,
            ),
            &mut || next_rand(seed),
        );
        let to_up = (vh - to_y).clamp(LINKEDIN_MARGIN, (vh - LINKEDIN_MARGIN).max(LINKEDIN_MARGIN));
        hop_x.transition(
            to_x,
            LINKEDIN_HOP_DURATION,
            Easing::EaseOut,
            reduced_motion,
            now,
        );
        hop_up.transition(
            to_up,
            LINKEDIN_HOP_DURATION,
            Easing::EaseOut,
            reduced_motion,
            now,
        );
        LinkedInEvent::Fled
    }
}

fn flee_to(
    at: (f32, f32),
    pointer: (f32, f32),
    bounds: (f32, f32, f32, f32),
    rand: &mut impl FnMut() -> f32,
) -> (f32, f32) {
    let (left, top, right, bottom) = bounds;
    let length = LINKEDIN_JUMP_MIN + rand() * (LINKEDIN_JUMP_MAX - LINKEDIN_JUMP_MIN);
    let dx = at.0 - pointer.0;
    let dy = at.1 - pointer.1;
    let away = if dx == 0.0 && dy == 0.0 {
        rand() * std::f32::consts::TAU
    } else {
        dy.atan2(dx)
    };
    let sway = 10.0_f32.to_radians();
    let turn_step = std::f32::consts::PI / 12.0;
    let heading = away + (rand() * 2.0 - 1.0) * sway;
    let fits = |x: f32, y: f32| x >= left && x <= right && y >= top && y <= bottom;

    for turn in 0..=12 {
        let sides: &[f32] = if turn == 0 { &[1.0] } else { &[1.0, -1.0] };
        for &side in sides {
            let angle = heading + side * (turn as f32) * turn_step;
            let to_x = at.0 + length * angle.cos();
            let to_y = at.1 + length * angle.sin();
            if fits(to_x, to_y) {
                return (to_x, to_y);
            }
        }
    }

    let corners = [(left, top), (left, bottom), (right, top), (right, bottom)];
    let mut best = corners[0];
    let mut best_d = (best.0 - pointer.0).hypot(best.1 - pointer.1);
    for c in &corners[1..] {
        let d = (c.0 - pointer.0).hypot(c.1 - pointer.1);
        if d > best_d {
            best = *c;
            best_d = d;
        }
    }
    best
}

/// Zero-allocation whole-document `(words, chars)` scan directly over block runs.
/// Handles words split across multiple styled runs identically to `b.text().split_whitespace()`.
pub fn count_blocks_zero_alloc(blocks: &[editor::Block]) -> (usize, usize) {
    let mut words = 0usize;
    let mut chars = 0usize;
    for block in blocks {
        let mut in_word = false;
        for run in &block.runs {
            for ch in run.text.chars() {
                if ch != '\n' {
                    chars += 1;
                }
                if ch.is_whitespace() {
                    in_word = false;
                } else if !in_word {
                    words += 1;
                    in_word = true;
                }
            }
        }
    }
    (words, chars)
}

/// Counts `(words, chars, selection_active)` matching `web/src/features/readmode.ts:22-52`.
/// Selection character count excludes newline characters (`\n`).
pub fn count_document_and_selection(doc: &editor::Editor) -> (usize, usize, bool) {
    let sel = doc.selection();
    if !sel.is_empty() {
        let slice = &doc.text()[sel];
        let words = slice.split_whitespace().count();
        let chars = slice.chars().filter(|&c| c != '\n').count();
        (words, chars, true)
    } else {
        let (words, chars) = count_blocks_zero_alloc(doc.blocks());
        (words, chars, false)
    }
}

/// Per-document-revision cache for whole-document `(words, chars)` counts.
///
/// Caret moves, scrolling, hover, and animations reuse the cached whole-document counts in O(1);
/// non-empty selections count only the selected slice without invalidating the document cache.
#[derive(Clone, Copy, Debug, Default)]
pub struct WordCountCache {
    rev: Option<(u64, u64)>,
    words: usize,
    chars: usize,
}

impl WordCountCache {
    pub fn count(&mut self, doc: &editor::Editor) -> (usize, usize, bool) {
        let sel = doc.selection();
        if !sel.is_empty() {
            let slice = &doc.text()[sel];
            let words = slice.split_whitespace().count();
            let chars = slice.chars().filter(|&c| c != '\n').count();
            return (words, chars, true);
        }
        let key = (doc.doc_id(), doc.text_rev());
        if self.rev != Some(key) {
            let (words, chars) = count_blocks_zero_alloc(doc.blocks());
            self.rev = Some(key);
            self.words = words;
            self.chars = chars;
        }
        (self.words, self.chars, false)
    }
}

const TOOLTIP_ABOVE_OFFSET: f32 = 25.5;
const TOOLTIP_EDGE_LEFT: f32 = 12.0;
const TOOLTIP_EDGE_RIGHT: f32 = 21.8;

/// Renders the floating `#tooltip` label (`web/styles/chrome.css:219-256`, `tooltips.ts:26-53`).
pub fn tooltip_view(
    tip: &VisibleTooltip,
    viewport: Size<Pixels>,
    palette: &ThemePalette,
    ui_scale: f32,
) -> Div {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    let is_chord_tip = !tip.is_note && crate::design::keycap::is_chord(&tip.text);
    let font_size = if is_chord_tip {
        11.5 * scale
    } else {
        9.92 * scale
    };
    let line_height = 14.0 * scale;
    let display_len = if is_chord_tip {
        crate::design::keycap::format_chord(&tip.text)
            .chars()
            .count()
    } else {
        tip.text.chars().count()
    };
    let est_width = (display_len as f32 * font_size * 0.72).max(24.0);
    let (cx, cy) = tip.control.anchor_center(viewport);
    let vw = f32::from(viewport.width);
    // Keep tooltips clear of the macOS titlebar: bottom icons place above, top-right Shortcuts below.
    let above = cy - TOOLTIP_ABOVE_OFFSET - line_height * 0.5 >= TITLEBAR_HEIGHT + 4.0;
    let top_center = if above {
        cy - TOOLTIP_ABOVE_OFFSET
    } else {
        cy + TOOLTIP_ABOVE_OFFSET
    };
    let left = (cx - est_width * 0.5).clamp(
        TOOLTIP_EDGE_LEFT,
        (vw - TOOLTIP_EDGE_RIGHT - est_width).max(TOOLTIP_EDGE_LEFT),
    );
    let slide_dy = if tip.instant {
        0.0
    } else {
        let dir = if above { 3.0 } else { -3.0 };
        dir * (1.0 - tip.alpha)
    };
    let color = if tip.is_note {
        palette.lit_icon_hsla()
    } else {
        hsla_hex(palette.tip)
    };
    let base = div()
        .debug_selector(|| "chrome-hover-tooltip".into())
        .absolute()
        .left(px(left))
        .top(px(top_center - line_height * 0.5 + slide_dy))
        .whitespace_nowrap();
    if is_chord_tip {
        base.child(crate::design::keycap::inline(
            &tip.text,
            color.opacity(tip.alpha),
            font_size,
        ))
    } else {
        base.font_family(MONO_FONT)
            .text_size(px(font_size))
            .line_height(px(line_height))
            .text_color(color.opacity(tip.alpha))
            .child(tip.text.clone())
    }
}

/// Floating inline-link URL tooltip (`web/src/features/links.ts:329`), anchored cleanly above
/// (or below if near the top edge) the hovered link's glyph rectangle.
///
/// Renders the formatted URL in `MONO_FONT` paired with a crisp SF Pro (`UI_FONT`) `· ⌘Click`
/// affordance. Uses no `.occlude()` or cursor override so it never steals hover or clicks.
pub fn link_tooltip_view(
    href: &str,
    anchor: Bounds<Pixels>,
    viewport: Size<Pixels>,
    palette: &ThemePalette,
    ui_scale: f32,
) -> Option<AnyElement> {
    let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
        ui_scale
    } else {
        1.0
    };
    let vw = f32::from(viewport.width);
    let vh = f32::from(viewport.height);
    let top_limit = TITLEBAR_HEIGHT + 8.0;
    let bottom_limit = vh - 16.0;
    let a_top = f32::from(anchor.origin.y);
    let a_bottom = f32::from(anchor.bottom());
    if a_bottom < top_limit || a_top > bottom_limit {
        return None;
    }

    let display = crate::editor_view::display_href(href, crate::editor_view::DISPLAY_HREF_MAX_LEN);
    let font_size = 11.5 * scale;
    let line_height = (15.5 * scale).ceil();
    let pad_x = 9.5 * scale;
    let pad_y = 4.5 * scale;
    let gap = 7.0;

    let max_w = (vw - 16.0).max(120.0);
    let url_w = display.chars().count() as f32 * (font_size * 0.62);
    let hint_w = 56.0 * scale;
    let est_w = (url_w + hint_w + pad_x * 2.0 + 12.0).min(max_w);
    let est_h = line_height + pad_y * 2.0 + 2.0;

    let center_x = f32::from(anchor.origin.x + anchor.size.width * 0.5);
    let left = (center_x - est_w * 0.5).clamp(8.0, (vw - 8.0 - est_w).max(8.0));
    let place_above = a_top - gap - est_h >= top_limit;

    let url_fg = hsla_hex_alpha(palette.text, 0.88);
    let dot_fg = hsla_hex_alpha(palette.text, 0.34);
    let hint_fg = hsla_hex_alpha(palette.text, 0.56);

    let mut pill = div()
        .debug_selector(|| "link-hover-tip".into())
        .absolute()
        .left(px(left))
        .max_w(px(max_w))
        .px(px(pad_x))
        .py(px(pad_y))
        .rounded(px(6.5))
        .border_1()
        .border_color(palette.popover_edge_hsla())
        .bg(palette.popover_hsla())
        .shadow(vec![BoxShadow {
            color: palette.shadow_hsla(),
            offset: point(px(0.0), px(5.0)),
            blur_radius: px(14.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .flex()
        .items_center()
        .gap(px(5.5))
        .whitespace_nowrap()
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(font_size))
                .line_height(px(line_height))
                .text_color(url_fg)
                .whitespace_nowrap()
                .child(display),
        )
        .child(
            div()
                .font_family(crate::design::keycap::UI_FONT)
                .text_size(px(font_size))
                .line_height(px(line_height))
                .text_color(dot_fg)
                .child("\u{00b7}"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(1.5))
                .font_family(crate::design::keycap::UI_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(font_size))
                .line_height(px(line_height))
                .text_color(hint_fg)
                .whitespace_nowrap()
                .child(crate::platform::primary_key!(""))
                .child("Click"),
        );

    if place_above {
        pill = pill.bottom(px((vh - a_top + gap).max(8.0)));
    } else {
        let top = (a_bottom + gap).min((bottom_limit - est_h).max(top_limit));
        pill = pill.top(px(top));
    }
    Some(pill.into_any_element())
}

/// Formats the Vim mode badge label with optional pending count/operator (`"NORMAL · d"`).
pub fn format_vim_badge(mode: crate::chrome::VimModeLabel, pending: &str) -> String {
    if pending.is_empty() {
        mode.text().to_string()
    } else {
        format!("{} \u{00b7} {pending}", mode.text())
    }
}

#[cfg(test)]
#[path = "chrome_fx_tests.rs"]
mod chrome_fx_tests;
