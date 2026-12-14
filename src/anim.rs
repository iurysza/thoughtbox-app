//! Lightweight frame-driven UI animation primitives for Thoughtbox.
//!
//! Cubic-bezier curves mirror `web/styles/base.css`:
//! - `--ease-out: cubic-bezier(0.23, 1, 0.32, 1)`
//! - `--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1)`
//! - `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)`

use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Named motion constants (ORIGINAL-BEHAVIOUR.md §5 & OPEN-QUESTIONS-ANSWERED.md §1, §8)
// ---------------------------------------------------------------------------

/// Drawer slide-in duration (`220 ms`, `--ease-drawer`).
pub const DRAWER_IN: Duration = Duration::from_millis(220);
/// Drawer slide-out duration (`160 ms`, `--ease-drawer`).
pub const DRAWER_OUT: Duration = Duration::from_millis(160);
/// Drawer width transition (`180 ms`, `--ease-drawer`).
pub const DRAWER_WIDTH: Duration = Duration::from_millis(180);
/// Alternatives panel rows fade-in on retarget (`130 ms`, `--ease-out`).
pub const PANEL_RETARGET_FADE: Duration = Duration::from_millis(130);
/// AI suggestion row arrival (`160 ms`, `--ease-out`).
pub const AI_ROW_ARRIVE: Duration = Duration::from_millis(160);
/// Per-item stagger delay when a batch of AI suggestions arrives (`65 ms`).
pub const AI_ROW_STAGGER: Duration = Duration::from_millis(65);
/// Duplicate/rejected alternatives row shake (`280 ms`, `--ease-in-out`).
pub const ROW_SHAKE: Duration = Duration::from_millis(280);
/// Review card arrival (`160 ms`, `--ease-out`).
pub const REVIEW_CARD_ARRIVE: Duration = Duration::from_millis(160);
/// Hover/caret tint opacity fade-in (`120 ms`, `ease`, `editor.css:125`).
pub const HOVER_TINT_FADE: Duration = Duration::from_millis(120);
/// Review item focus pulse (`280 ms` normal / `180 ms` reduced motion, `decor.ts:734`).
pub const REVIEW_PULSE_FOCUS: Duration = Duration::from_millis(280);
pub const REVIEW_PULSE_FOCUS_REDUCED: Duration = Duration::from_millis(180);
/// Applied review suggestion flash (`260 ms` normal / `160 ms` reduced motion, `decor.ts:785`).
pub const REVIEW_APPLIED_FLASH: Duration = Duration::from_millis(260);
pub const REVIEW_APPLIED_FLASH_REDUCED: Duration = Duration::from_millis(160);
/// Animated `???` asking glyph wave cycle (`0.9 s`).
pub const ASKING_Q1_CYCLE_SECS: f32 = 0.9;
/// Hover tooltip show delay (`3 s`) for Settings / long-label `with_tooltip` popovers.
pub const TOOLTIP_DELAY: Duration = Duration::from_secs(3);
/// Main-window chrome icon keybinding hover dwell (`600 ms`, native macOS tooltip cadence):
/// quiet when crossing corner icons, reliable every time the pointer pauses on an icon.
pub const CHROME_TOOLTIP_DELAY: Duration = Duration::from_millis(600);
/// Tooltip fade-in duration (`140 ms`, `--ease-out`, per `OPEN-QUESTIONS-ANSWERED.md` §4).
pub const TOOLTIP_FADE: Duration = Duration::from_millis(140);
/// Inline pills <-> blockwise frame selection morph duration (`90 ms`, `--ease-out`).
pub const SELECTION_FRAME: Duration = Duration::from_millis(90);
/// Edge auto-scroll and scrollbar fade tick interval (`16 ms`, ~60 Hz).
pub const DRAG_AUTOSCROLL_TICK: Duration = Duration::from_millis(16);

/// Caret bar width in logical points (`2.0 pt`, measured 4 px at 2x Retina).
pub const CARET_WIDTH_PT: f32 = 2.0;
/// Caret blink total cycle period (`1000 ms`: ~600 ms ON, ~400 ms OFF).
pub const CARET_BLINK_PERIOD: Duration = Duration::from_millis(1000);
/// Solid ON duration within each caret blink period (`600 ms`).
pub const CARET_BLINK_ON: Duration = Duration::from_millis(600);
/// Smooth fade ramp duration at ON->OFF and OFF->ON transitions (`100 ms`).
pub const CARET_BLINK_FADE: Duration = Duration::from_millis(100);

/// Evaluates a 1D cubic-bezier curve `B(u)` for control points `(0, p1, p2, 1)`.
fn cubic_bezier_sample(p1: f32, p2: f32, u: f32) -> f32 {
    let inv = 1.0 - u;
    3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
}

/// Solves cubic-bezier(x1, y1, x2, y2) at time `t` in `0.0..=1.0`.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // Binary search for parameter u where X(u) = t (monotone for valid easing curves).
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        if cubic_bezier_sample(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic_bezier_sample(y1, y2, 0.5 * (lo + hi))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Ease,
    EaseOut,
    Drawer,
    EaseInOut,
}

impl Easing {
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Ease => cubic_bezier(0.25, 0.1, 0.25, 1.0, t),
            Self::EaseOut => cubic_bezier(0.23, 1.0, 0.32, 1.0, t),
            Self::Drawer => cubic_bezier(0.32, 0.72, 0.0, 1.0, t),
            Self::EaseInOut => cubic_bezier(0.77, 0.0, 0.175, 1.0, t),
        }
    }
}

/// Smoothly interpolated scalar value (e.g. drawer progress, opacity, scroll offset).
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
    easing: Easing,
}

impl Tween {
    pub fn settled_at(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            started: now,
            duration: Duration::ZERO,
            easing: Easing::EaseOut,
        }
    }

    pub fn set_settled_at(&mut self, value: f32, now: Instant) {
        self.from = value;
        self.to = value;
        self.started = now;
        self.duration = Duration::ZERO;
    }

    /// Transitions to `target`, snapping immediately when `instant` is true (frozen smoke render).
    pub fn transition(
        &mut self,
        target: f32,
        duration: Duration,
        easing: Easing,
        instant: bool,
        now: Instant,
    ) {
        if instant {
            self.set_settled_at(target, now);
        } else {
            self.animate_to_at(target, duration, easing, now);
        }
    }

    pub fn animate_to_at(&mut self, target: f32, duration: Duration, easing: Easing, now: Instant) {
        if (self.to - target).abs() < 1e-4 && self.duration > Duration::ZERO {
            return;
        }
        let cur = self.value_at(now);
        if (cur - target).abs() < 1e-4 || duration.is_zero() {
            self.from = target;
            self.to = target;
            self.started = now;
            self.duration = Duration::ZERO;
            self.easing = easing;
            return;
        }
        self.from = cur;
        self.to = target;
        self.started = now;
        self.duration = duration;
        self.easing = easing;
    }

    pub fn value_at(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let dur = self.duration.as_secs_f32().max(1e-5);
        if elapsed >= dur {
            return self.to;
        }
        let p = self.easing.apply(elapsed / dur);
        self.from + (self.to - self.from) * p
    }

    pub fn is_active_at(&self, now: Instant) -> bool {
        !self.duration.is_zero() && now.saturating_duration_since(self.started) < self.duration
    }
}

/// Caret blink clock: solid for `HOLD_MS` after any input, then smooth fade blink.
/// Time is always passed in from GPUI's executor clock so animations stay deterministic under tests.
#[derive(Clone, Copy, Debug)]
pub struct CaretBlink {
    last_activity: Instant,
}

impl CaretBlink {
    pub fn new_at(now: Instant) -> Self {
        Self { last_activity: now }
    }

    pub fn reset_at(&mut self, now: Instant) {
        self.last_activity = now;
    }

    /// Returns caret opacity in `0.0..=1.0` matching measured macOS cadence:
    /// ~1000 ms period, ~600 ms ON, ~400 ms OFF, with ~100 ms fade edges.
    pub fn alpha(&self, now: Instant) -> f32 {
        let period = CARET_BLINK_PERIOD.as_secs_f32();
        let on = CARET_BLINK_ON.as_secs_f32();
        let fade = CARET_BLINK_FADE.as_secs_f32();
        let elapsed = now
            .saturating_duration_since(self.last_activity)
            .as_secs_f32();
        let phase = elapsed % period;
        let fade_out_start = (on - fade).max(0.0);
        let fade_in_start = (period - fade).max(on);
        if phase < fade_out_start {
            1.0
        } else if phase < on {
            (1.0 - (phase - fade_out_start) / fade).clamp(0.0, 1.0)
        } else if phase < fade_in_start {
            0.0
        } else {
            ((phase - fade_in_start) / fade).clamp(0.0, 1.0)
        }
    }

    /// Returns the delay until the next caret opacity change: sleeps across the flat ON/OFF
    /// plateaus (avoiding idle 60fps spin) and steps at `DRAG_AUTOSCROLL_TICK` (16 ms) across
    /// the 100 ms fade edges so both live frames and executor-clock tests paint every phase.
    pub fn next_wake(&self, now: Instant) -> Duration {
        let period = CARET_BLINK_PERIOD.as_secs_f32();
        let on = CARET_BLINK_ON.as_secs_f32();
        let fade = CARET_BLINK_FADE.as_secs_f32();
        let elapsed = now
            .saturating_duration_since(self.last_activity)
            .as_secs_f32();
        let phase = elapsed % period;
        let fade_out_start = (on - fade).max(0.0);
        let fade_in_start = (period - fade).max(on);
        if phase < fade_out_start {
            Duration::from_secs_f32((fade_out_start - phase).max(0.008))
        } else if phase < on {
            DRAG_AUTOSCROLL_TICK.min(Duration::from_secs_f32((on - phase).max(0.004)))
        } else if phase < fade_in_start {
            Duration::from_secs_f32((fade_in_start - phase).max(0.008))
        } else {
            DRAG_AUTOSCROLL_TICK.min(Duration::from_secs_f32((period - phase).max(0.004)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_bezier_endpoints_and_monotonicity() {
        assert_eq!(Easing::Drawer.apply(0.0), 0.0);
        assert_eq!(Easing::Drawer.apply(1.0), 1.0);
        let a = Easing::EaseOut.apply(0.25);
        let b = Easing::EaseOut.apply(0.5);
        let c = Easing::EaseOut.apply(0.75);
        assert!(a > 0.25 && b > a && c > b && c < 1.0);
    }

    #[test]
    fn tween_reaches_target() {
        let start = Instant::now();
        let mut tw = Tween::settled_at(0.0, start);
        tw.animate_to_at(1.0, Duration::from_millis(100), Easing::Drawer, start);
        assert!(tw.is_active_at(start));
        let later = start + Duration::from_millis(120);
        assert!(!tw.is_active_at(later));
        assert!((tw.value_at(later) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn caret_blink_follows_measured_cadence_and_sleeps_between_fades() {
        let t0 = Instant::now();
        let blink = CaretBlink::new_at(t0);
        assert_eq!(blink.alpha(t0), 1.0);
        assert!(blink.next_wake(t0) >= Duration::from_millis(400));
        // Mid fade-out (550 ms)
        let fade_out = t0 + Duration::from_millis(550);
        assert!(blink.alpha(fade_out) > 0.1 && blink.alpha(fade_out) < 0.9);
        assert!(blink.next_wake(fade_out) <= DRAG_AUTOSCROLL_TICK);
        // Solid OFF (700 ms)
        let off = t0 + Duration::from_millis(700);
        assert_eq!(blink.alpha(off), 0.0);
        assert!(blink.next_wake(off) >= Duration::from_millis(150));
        // Back ON after 1000 ms period
        assert_eq!(blink.alpha(t0 + Duration::from_millis(1050)), 1.0);
    }

    #[test]
    fn tooltip_delay_is_three_seconds() {
        assert_eq!(TOOLTIP_DELAY, Duration::from_secs(3));
        assert_eq!(CHROME_TOOLTIP_DELAY, Duration::from_millis(600));
    }
}
