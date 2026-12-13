//! Named motion curves and durations matching `ai-artifacts/rewrite/ORIGINAL-BEHAVIOUR.md` §5
//! and `ai-artifacts/rewrite/OPEN-QUESTIONS-ANSWERED.md` §1, §4, §8.

use std::time::Duration;

use gpui::{prelude::*, *};

pub use crate::anim::{
    AI_ROW_ARRIVE, AI_ROW_STAGGER, ASKING_Q1_CYCLE_SECS, CARET_WIDTH_PT, DRAG_AUTOSCROLL_TICK,
    DRAWER_IN, DRAWER_OUT, DRAWER_WIDTH, Easing, PANEL_RETARGET_FADE, REVIEW_CARD_ARRIVE,
    ROW_SHAKE, SELECTION_FRAME, TOOLTIP_DELAY, TOOLTIP_FADE, Tween,
};

/// Command Palette entrance (`150 ms`, `--ease-out`, `popovers.css #palette`).
pub const OVERLAY_PALETTE_IN: Duration = Duration::from_millis(150);
/// Shortcuts & Source/Export card entrance (`180 ms`, `--ease-out`, `popovers.css #card/#source`).
pub const OVERLAY_CARD_IN: Duration = Duration::from_millis(180);
/// Share popover entrance (`160 ms`, `--ease-out`, `popovers.css #sharemenu`).
pub const OVERLAY_SHARE_IN: Duration = Duration::from_millis(160);
/// Share popover exit (`140 ms`, `--ease-out`, `popovers.css #sharemenu`).
pub const OVERLAY_SHARE_OUT: Duration = Duration::from_millis(140);
/// Link popover entrance (`150 ms`, `--ease-out`, `popovers.css #linkpop`).
pub const OVERLAY_LINK_IN: Duration = Duration::from_millis(150);
/// Link popover exit (`130 ms`, `--ease-out`, `popovers.css #linkpop`).
pub const OVERLAY_LINK_OUT: Duration = Duration::from_millis(130);
/// Context menu entrance (`140 ms`, `--ease-out`, `popovers.css #menu`).
pub const OVERLAY_MENU_IN: Duration = Duration::from_millis(140);
/// Settings section cross-fade (`120 ms`, `--ease-out`, `SettingsWindowController.swift:1000`).
pub const SETTINGS_SECTION_FADE: Duration = Duration::from_millis(120);

/// Interpolates a subtle pop-in scale (`start_scale..=1.0`). Returns `1.0` under reduced motion.
pub fn pop_scale(progress: f32, start_scale: f32, reduce_motion: bool) -> f32 {
    if reduce_motion {
        1.0
    } else {
        let p = progress.clamp(0.0, 1.0);
        start_scale + (1.0 - start_scale) * p
    }
}

/// Interpolates a subtle rise/drop pixel offset (`distance..=0.0`). Returns `0.0` under reduced motion.
pub fn pop_offset(progress: f32, distance: f32, reduce_motion: bool) -> f32 {
    if reduce_motion {
        0.0
    } else {
        distance * (1.0 - progress.clamp(0.0, 1.0))
    }
}

/// Maps a transform tween progress (`0..=1`) to a slightly faster opacity curve matching
/// `popovers.css` (e.g. `120 ms` opacity over a `140 ms` transform -> ratio `120/140`).
/// When `exiting` is true, fades opacity out ahead of the transform settling to zero.
pub fn fade_alpha(progress: f32, opacity_ratio: f32, exiting: bool) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    if opacity_ratio <= 0.0 || opacity_ratio >= 1.0 {
        return p;
    }
    if exiting {
        (1.0 - (1.0 - p) / opacity_ratio).clamp(0.0, 1.0)
    } else {
        (p / opacity_ratio).clamp(0.0, 1.0)
    }
}

struct FadeTooltip {
    label: SharedString,
    fade: Tween,
}

impl Render for FadeTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let reduce_motion = cx.reduce_motion();
        let alpha = if reduce_motion {
            1.0
        } else {
            self.fade.value_at(now).clamp(0.0, 1.0)
        };
        if !reduce_motion && self.fade.is_active_at(now) {
            window.request_animation_frame();
        }
        let rise = pop_offset(alpha, 2.0, reduce_motion);
        let palette = crate::design::palette();
        let selector = format!("hover-tooltip:{}", self.label);
        div()
            .debug_selector(move || selector.clone())
            .mt(px(rise))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(crate::chrome::hsla_hex_alpha(palette.panel, 0.96 * alpha))
            .border_1()
            .border_color(crate::chrome::hsla_hex_alpha(palette.edge, 0.85 * alpha))
            .font_family(crate::chrome::MONO_FONT)
            .text_size(px(11.0))
            .text_color(crate::chrome::hsla_hex_alpha(palette.text, alpha))
            .child(self.label.clone())
    }
}

/// Attaches a 3-second delayed (`TOOLTIP_DELAY`), 140 ms ease-out fading tooltip.
pub fn with_tooltip<E: StatefulInteractiveElement>(el: E, label: impl Into<SharedString>) -> E {
    let label: SharedString = label.into();
    el.tooltip_show_delay(TOOLTIP_DELAY).tooltip(move |_, cx| {
        let now = cx.background_executor().now();
        let mut fade = Tween::settled_at(if cx.reduce_motion() { 1.0 } else { 0.0 }, now);
        if !cx.reduce_motion() {
            fade.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, now);
        }
        cx.new(|_| FadeTooltip {
            label: label.clone(),
            fade,
        })
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn pop_helpers_settle_and_respect_reduce_motion() {
        assert_eq!(pop_scale(0.0, 0.96, false), 0.96);
        assert_eq!(pop_scale(1.0, 0.96, false), 1.0);
        assert_eq!(pop_scale(0.0, 0.96, true), 1.0);
        assert_eq!(pop_offset(0.0, 6.0, false), 6.0);
        assert_eq!(pop_offset(1.0, 6.0, false), 0.0);
        assert_eq!(pop_offset(0.0, 6.0, true), 0.0);
    }

    #[test]
    fn fade_alpha_finishes_opacity_ahead_of_transform() {
        let ratio = 120.0 / 140.0;
        assert_eq!(fade_alpha(0.0, ratio, false), 0.0);
        assert_eq!(fade_alpha(ratio, ratio, false), 1.0);
        assert_eq!(fade_alpha(1.0, ratio, false), 1.0);
        assert_eq!(fade_alpha(1.0, ratio, true), 1.0);
        assert_eq!(fade_alpha(1.0 - ratio, ratio, true), 0.0);
        assert_eq!(fade_alpha(0.0, ratio, true), 0.0);
    }
}
