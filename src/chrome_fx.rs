//! Pure chrome interaction state machines: hover tooltips (`web/src/features/tooltips.ts`),
//! Runaway LinkedIn gag (`web/src/fx/flee.ts`, `web/src/features/share.ts:416-496`),
//! and document/selection word & character counting (`web/src/features/readmode.ts`).

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, BoxShadow, Div, FontWeight, Pixels, Point, Size, Styled, div, point,
    prelude::*, px,
};

use crate::anim::{Easing, TOOLTIP_FADE, Tween};
use crate::chrome::{
    ALTERNATES_BOTTOM, ALTERNATES_CENTER_OFFSET_X, BOTTOM_LEFT_OFFSET, BOTTOM_RIGHT_OFFSET,
    ICON_SQUARE_SIZE, ICON_WIDE_HEIGHT, ICON_WIDE_WIDTH, LAB_BOTTOM, LAB_CENTER_OFFSET_X,
    LAB_HEIGHT, LAB_WIDTH, LINKEDIN_DEFAULT_CENTER_X, LINKEDIN_DEFAULT_UP, MONO_FONT, OPEN_LEFT,
    OVERFLOW_RIGHT, REVIEW_RIGHT, SAVE_LEFT, SHARE_LEFT, SHORTCUTS_RIGHT, SHORTCUTS_TOP,
    TITLEBAR_HEIGHT, ThemePalette, WORDCOUNT_LEFT, WORDCOUNT_TOP, hsla_hex, hsla_hex_alpha,
};
use crate::prefs::Keybindings;

/// Interactive window chrome control identifier (`web/index.html:83-156`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeControl {
    WordCount,
    Shortcuts,
    Save,
    Open,
    Share,
    Lab,
    Alternates,
    Review,
    Overflow,
}

impl ChromeControl {
    /// Returns the hover tooltip label matching `web/src/features/shortcuts.ts:78-88,295,309-320`.
    ///
    /// Uses `keysFor(cmd)[0]` (first binding). Only Share has a fallback (`"Share"`).
    /// WordCount uses a native title and Shortcuts has no custom `#tooltip`.
    pub fn tip_label(self, bindings: &Keybindings) -> Option<String> {
        let first_key = |cmd: &str| -> Option<String> { bindings.keys_for(cmd).into_iter().next() };
        match self {
            Self::WordCount | Self::Shortcuts => None,
            Self::Save => first_key("save"),
            Self::Open => first_key("open"),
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
            Self::Save => (
                SAVE_LEFT + ICON_SQUARE_SIZE * 0.5,
                vh - BOTTOM_LEFT_OFFSET - ICON_SQUARE_SIZE * 0.5,
            ),
            Self::Open => (
                OPEN_LEFT + ICON_SQUARE_SIZE * 0.5,
                vh - BOTTOM_LEFT_OFFSET - ICON_SQUARE_SIZE * 0.5,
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
    Hidden { last_hidden_at: Option<Instant> },
    Showing { instant: bool, fade: Tween },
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
    /// A right drawer (Review / Overflow) covers the bottom-right corner: the Review and
    /// Overflow keybinding tips would land on top of its controls & key hint, so they hide.
    corner: CornerCover,
}

/// Whether a right drawer currently covers the bottom-right chrome corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CornerCover {
    Clear,
    Drawer,
}

impl TooltipState {
    pub fn new(_now: Instant) -> Self {
        Self {
            hovered: None,
            note: None,
            phase: TooltipPhase::Hidden {
                last_hidden_at: None,
            },
            corner: CornerCover::Clear,
        }
    }

    pub fn set_right_drawer_open(&mut self, open: bool) {
        self.corner = if open {
            CornerCover::Drawer
        } else {
            CornerCover::Clear
        };
    }

    /// Hover tips for controls sitting under an open right drawer are suppressed so they
    /// never fight Review's Next/Apply/Resolve row or its key hint.
    fn hover_tip_suppressed(&self, control: ChromeControl) -> bool {
        self.corner == CornerCover::Drawer
            && matches!(control, ChromeControl::Review | ChromeControl::Overflow)
    }

    pub fn hovered(&self) -> Option<ChromeControl> {
        self.hovered
    }

    fn prune_expired(&mut self, now: Instant) {
        if let Some(note) = &self.note
            && now >= note.expires_at
        {
            let expired_at = note.expires_at;
            self.note = None;
            if self.hovered.is_none() && matches!(self.phase, TooltipPhase::Showing { .. }) {
                self.phase = TooltipPhase::Hidden {
                    last_hidden_at: Some(expired_at),
                };
            }
        }
    }

    fn show_phase(&mut self, now: Instant) {
        let sweep = match self.phase {
            TooltipPhase::Showing { .. } => true,
            TooltipPhase::Hidden { last_hidden_at } => last_hidden_at
                .is_some_and(|t| now.saturating_duration_since(t) < TOOLTIP_INSTANT_WINDOW),
        };
        let fade = if sweep {
            Tween::settled_at(1.0, now)
        } else {
            let mut tw = Tween::settled_at(0.0, now);
            tw.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, now);
            tw
        };
        self.phase = TooltipPhase::Showing {
            instant: sweep,
            fade,
        };
    }

    fn hide_if_idle(&mut self, now: Instant) {
        if self.note.is_none()
            && self.hovered.is_none()
            && matches!(self.phase, TooltipPhase::Showing { .. })
        {
            self.phase = TooltipPhase::Hidden {
                last_hidden_at: Some(now),
            };
        }
    }

    pub fn attend_enter(&mut self, control: ChromeControl, bindings: &Keybindings, now: Instant) {
        self.prune_expired(now);
        if self.hovered == Some(control) {
            return;
        }
        self.hovered = Some(control);
        if self.note.is_some() || control.tip_label(bindings).is_some() {
            self.show_phase(now);
        } else if matches!(self.phase, TooltipPhase::Showing { .. }) {
            // Hovering a control with no `data-tip` (e.g. WordCount or Shortcuts) hides `#tooltip` (`tooltips.ts:29`).
            self.phase = TooltipPhase::Hidden {
                last_hidden_at: Some(now),
            };
        }
    }

    pub fn attend_leave(&mut self, control: ChromeControl, now: Instant) {
        self.prune_expired(now);
        if self.hovered != Some(control) {
            return;
        }
        self.hovered = None;
        self.hide_if_idle(now);
    }

    /// Clears any active hover state (e.g. when Read Mode unmounts all chrome controls).
    pub fn clear_hover(&mut self, now: Instant) {
        self.prune_expired(now);
        if self.hovered.take().is_some() {
            self.hide_if_idle(now);
        }
    }

    /// Clears hover state only if it points at `control` (e.g. Shortcuts unmounting when a right drawer opens).
    pub fn clear_hover_if(&mut self, control: ChromeControl, now: Instant) {
        if self.hovered == Some(control) {
            self.clear_hover(now);
        }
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
        self.show_phase(now);
    }

    pub fn clear_note(&mut self, now: Instant) {
        self.prune_expired(now);
        if self.note.take().is_some() {
            self.hide_if_idle(now);
        }
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        matches!(self.phase, TooltipPhase::Showing { fade, .. } if fade.is_active_at(now))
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
        let (instant, alpha) = match self.phase {
            TooltipPhase::Showing { instant, fade } => {
                (instant, fade.value_at(now).clamp(0.0, 1.0))
            }
            TooltipPhase::Hidden { .. } => return None,
        };
        if let Some(note) = &self.note
            && now < note.expires_at
        {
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
        let control = self.hovered?;
        if self.hover_tip_suppressed(control) {
            return None;
        }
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
    let above = cy - TOOLTIP_ABOVE_OFFSET - line_height * 0.5 >= 0.0;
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
                .child("\u{2318}")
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
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn tip_label_matches_shortcuts_ts_rules() {
        let bindings = Keybindings::default();
        // WordCount and Shortcuts never show `#tooltip`.
        assert_eq!(ChromeControl::WordCount.tip_label(&bindings), None);
        assert_eq!(ChromeControl::Shortcuts.tip_label(&bindings), None);
        // Save/Open use keysFor[0] (first binding, e.g. Ctrl+S / Ctrl+O), not Cmd-preferred.
        assert_eq!(
            ChromeControl::Save.tip_label(&bindings),
            bindings.keys_for("save").into_iter().next()
        );
        // Only Share has a fallback ("Share") when unbound.
        assert_eq!(
            ChromeControl::Share.tip_label(&bindings).as_deref(),
            Some("Share")
        );
        // Unbinding a non-Share control yields None (no invented fallback).
        let mut custom = Keybindings::default();
        custom.set("save", &[]).expect("unbind save");
        assert_eq!(ChromeControl::Save.tip_label(&custom), None);
    }

    #[test]
    fn right_drawer_hides_corner_tips_that_collide_with_review_controls() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);
        tip.attend_enter(ChromeControl::Review, &bindings, t0);
        assert!(tip.visible_tooltip(false, false, &bindings, t0).is_some());
        tip.set_right_drawer_open(true);
        assert!(tip.visible_tooltip(false, false, &bindings, t0).is_none());
        tip.attend_leave(ChromeControl::Review, t0);
        tip.attend_enter(ChromeControl::Overflow, &bindings, t0);
        assert!(tip.visible_tooltip(false, false, &bindings, t0).is_none());
        // Controls outside the drawer keep their tips.
        tip.attend_leave(ChromeControl::Overflow, t0);
        tip.attend_enter(ChromeControl::Save, &bindings, t0);
        assert!(tip.visible_tooltip(false, false, &bindings, t0).is_some());
        tip.set_right_drawer_open(false);
        tip.attend_leave(ChromeControl::Save, t0);
        tip.attend_enter(ChromeControl::Review, &bindings, t0);
        assert!(tip.visible_tooltip(false, false, &bindings, t0).is_some());
    }

    #[test]
    fn tooltip_state_instant_sweep_expiry_and_suppression() {
        let bindings = Keybindings::default();
        let t0 = Instant::now();
        let mut tip = TooltipState::new(t0);

        tip.attend_enter(ChromeControl::Save, &bindings, t0);
        let v1 = tip
            .visible_tooltip(false, false, &bindings, t0)
            .expect("hover tooltip");
        assert!(!v1.instant);

        // Leave and re-enter another control within 200 ms -> instant sweep.
        tip.attend_leave(ChromeControl::Save, t0 + Duration::from_millis(20));
        tip.attend_enter(
            ChromeControl::Open,
            &bindings,
            t0 + Duration::from_millis(100),
        );
        let v2 = tip
            .visible_tooltip(false, false, &bindings, t0 + Duration::from_millis(100))
            .expect("sweep tooltip");
        assert!(v2.instant);

        // Suppressed in Read Mode & Share menu, while status notes survive both.
        assert!(
            tip.visible_tooltip(true, false, &bindings, t0 + Duration::from_millis(110))
                .is_none()
        );
        assert!(
            tip.visible_tooltip(false, true, &bindings, t0 + Duration::from_millis(110))
                .is_none()
        );
        tip.say(
            ChromeControl::Share,
            "Too long",
            Duration::from_secs(4),
            t0 + Duration::from_millis(120),
        );
        let note = tip
            .visible_tooltip(true, true, &bindings, t0 + Duration::from_millis(130))
            .expect("status note survives read mode and share menu");
        assert!(note.is_note);
        assert_eq!(note.text, "Too long");

        // After note expires + >200 ms gap, a new hover must NOT be forced instant.
        tip.clear_hover(t0 + Duration::from_millis(140));
        let after_expiry = t0 + Duration::from_secs(5);
        tip.attend_enter(ChromeControl::Save, &bindings, after_expiry);
        let v3 = tip
            .visible_tooltip(false, false, &bindings, after_expiry)
            .expect("fresh hover after note expiry");
        assert!(!v3.instant);
    }

    #[test]
    fn linkedin_gag_flees_six_times_then_blows_up_and_respects_reduced_motion() {
        let t0 = Instant::now();
        let vp = size(px(1280.0), px(807.0));
        let mut li = LinkedInGag::new(true, t0);
        assert!(li.is_visible(false));
        assert!(!li.is_visible(true));

        let mut now = t0;
        for step in 0..LINKEDIN_ESCAPES {
            let (left, bottom) = li.position(vp, now).expect("visible before blowup");
            let pt = point(px(left + 10.0), px(807.0 - bottom - 10.0));
            let ev = li.on_mouse_move(pt, vp, false, false, now);
            assert_eq!(ev, LinkedInEvent::Fled, "escape #{step}");
            assert!(li.is_animating(now));
            now += Duration::from_millis(320);
        }
        let (left, bottom) = li.position(vp, now).expect("visible on final approach");
        let pt = point(px(left + 10.0), px(807.0 - bottom - 10.0));
        assert_eq!(
            li.on_mouse_move(pt, vp, false, false, now),
            LinkedInEvent::BlownUp
        );
        assert!(!li.is_visible(false));

        // Reduced motion snaps position without starting a hop tween.
        let mut li_rm = LinkedInGag::new(true, t0);
        let (left, bottom) = li_rm.position(vp, t0).expect("visible");
        let pt = point(px(left + 10.0), px(807.0 - bottom - 10.0));
        assert_eq!(
            li_rm.on_mouse_move(pt, vp, false, true, t0),
            LinkedInEvent::Fled
        );
        assert!(!li_rm.is_animating(t0));
    }

    fn reference_count(doc: &editor::Editor) -> (usize, usize, bool) {
        let sel = doc.selection();
        if !sel.is_empty() {
            let slice = &doc.text()[sel];
            let words = slice.split_whitespace().count();
            let chars = slice.chars().filter(|&c| c != '\n').count();
            (words, chars, true)
        } else {
            let words: usize = doc
                .blocks()
                .iter()
                .map(|b| b.text().split_whitespace().count())
                .sum();
            let chars: usize = doc
                .blocks()
                .iter()
                .map(|b| b.text().chars().filter(|&c| c != '\n').count())
                .sum();
            (words, chars, false)
        }
    }

    #[test]
    fn word_count_cache_matches_reference_across_split_runs_edits_and_selections() {
        let mut cache = WordCountCache::default();
        let mut doc = editor::Editor::new(String::new());
        assert_eq!(cache.count(&doc), (0, 0, false));
        assert_eq!(cache.count(&doc), reference_count(&doc));
        assert_eq!(cache.count(&doc), count_document_and_selection(&doc));

        // Multi-paragraph text with a word split mid-word across styled runs ("hel" + bold "lo").
        doc = editor::Editor::new("hello world\nsecond   line — café\n\nlast".into());
        doc.select(3..5);
        assert!(doc.toggle_bold());
        doc.select(0..0);
        let expected = reference_count(&doc);
        assert_eq!(expected, (7, 35, false));
        assert_eq!(cache.count(&doc), expected);
        assert_eq!(count_document_and_selection(&doc), expected);

        // Moving caret without editing hits cache and still matches.
        doc.select(5..5);
        assert_eq!(cache.count(&doc), expected);

        // Multi-line selection excludes '\n' from char count and does not corrupt doc cache.
        doc.select(6..18);
        assert_eq!(cache.count(&doc), reference_count(&doc));
        assert_eq!(cache.count(&doc), count_document_and_selection(&doc));

        // Collapsing selection returns exact whole-document count.
        doc.select(0..0);
        assert_eq!(cache.count(&doc), reference_count(&doc));

        // Edits, enter, backspace, undo, and redo all invalidate cache via text_rev.
        doc.set_time_ms(1_000);
        doc.insert("prefix ");
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.set_time_ms(2_000);
        doc.enter();
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.set_time_ms(3_000);
        doc.backspace();
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.undo();
        assert_eq!(cache.count(&doc), reference_count(&doc));
        doc.redo();
        assert_eq!(cache.count(&doc), reference_count(&doc));
    }
}
