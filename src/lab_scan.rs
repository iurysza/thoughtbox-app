//! Pure Lab scan choreography state machine (`Waiting -> FadingBeforeReveal -> Revealing -> FadingOut -> Idle`).
//!
//! Pure core module (no GPUI or UI-shell imports). The editor view measures actual laid-out text
//! vertical bounds (`ScanTextBounds`) each frame and feeds them into [`ScanChoreography`], which
//! produces both the GPU beam frame ([`BeamFrame`]) and per-row progressive reveal progress
//! ([`LabRevealState`]).

use std::f32::consts::PI;
use std::time::Instant;

use crate::anim::Easing;
use crate::prefs::{Motion, ScanSpeed, ScanStrength, ScanStyle};

/// Smooth fade-in duration when the waiting ping-pong scan starts (~180 ms).
pub const WAITING_FADE_IN_SECS: f32 = 0.18;
/// Smooth fade-out duration for the waiting beam once AI results arrive (~220 ms).
pub const FADE_BEFORE_REVEAL_SECS: f32 = 0.22;
/// Soft fade-in at the top of the final reveal sweep (~90 ms).
pub const REVEAL_FADE_IN_SECS: f32 = 0.09;
/// Trailing ease-out window behind the reveal beam Y for each line's trims & marks (~220 ms).
pub const REVEAL_TRAIL_SECS: f32 = 0.22;
/// Smooth fade-out duration at the bottom of the reveal sweep (~240 ms, >= trail so bottom lines settle).
pub const FADE_OUT_SECS: f32 = 0.24;

/// Final reveal travel speed (~1050–1150 ms across typical paragraphs).
pub const REVEAL_PX_PER_SEC: f32 = 360.0;
pub const REVEAL_MIN_SECS: f32 = 1.05;
pub const REVEAL_MAX_SECS: f32 = 1.50;
/// Minimum vertical thickness fraction at the end of Shrink-to-Hairline dissolve (~1.5–2 px thread).
pub const SHRINK_HAIRLINE_MIN_SCALE: f32 = 0.06;

/// Minimum vertical sweep span so single-line docs never divide by zero.
const MIN_SWEEP_SPAN_PX: f32 = 12.0;
/// Elastic-pendulum velocity profile (`0.15 + 0.85 * sin(pi * u)^0.75`): crisp deceleration
/// right onto the top/bottom text lines with lively spring turnaround back through the middle.
const TURNAROUND_FLOOR: f32 = 0.15;
const TURNAROUND_AMPLITUDE: f32 = 1.0 - TURNAROUND_FLOOR;
const TURNAROUND_POWER: f32 = 0.75;
/// Analytical mean of `0.15 + 0.85 * sin(pi * u)^0.75` over `u in [0, 1]`.
const TURNAROUND_MEAN: f32 = 0.7486;
/// Fixed integration sub-step so 60 Hz, 120 Hz, and coarse test ticks share identical motion.
const SUBSTEP_SECS: f32 = 1.0 / 120.0;
/// Cap any single tick delta to avoid runaway integration after process suspension.
const MAX_TICK_DT_SECS: f32 = 5.0;

/// Visual configuration of the Lab scan shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanLookConfig {
    pub style: ScanStyle,
    pub strength: ScanStrength,
    pub speed: ScanSpeed,
}

/// Current vertical travel direction of the ping-pong waiting beam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepDir {
    Down,
    Up,
}

impl SweepDir {
    pub const fn flip(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
        }
    }

    pub const fn sign(self) -> f32 {
        match self {
            Self::Down => 1.0,
            Self::Up => -1.0,
        }
    }
}

/// Vertical window-space band (`top..=bottom`) swept by the scan beam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepBand {
    pub top: f32,
    pub bottom: f32,
}

impl SweepBand {
    pub fn new(top: f32, bottom: f32) -> Self {
        let bottom = bottom.max(top + MIN_SWEEP_SPAN_PX);
        Self { top, bottom }
    }

    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(MIN_SWEEP_SPAN_PX)
    }

    pub fn lerp(self, t: f32) -> f32 {
        self.top + (self.bottom - self.top) * t.clamp(0.0, 1.0)
    }
}

/// Measured laid-out text bounds inside the editor viewport (window Y coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScanTextBounds {
    /// Top Y of the highest laid-out text line (may be `< viewport_top` when partially scrolled).
    pub text_top: f32,
    /// Bottom Y of the lowest laid-out text line (may be `> viewport_bottom` when partially scrolled).
    pub text_bottom: f32,
    /// Top Y of the visible editor viewport.
    pub viewport_top: f32,
    /// Bottom Y of the visible editor viewport.
    pub viewport_bottom: f32,
    /// True when non-empty document blocks exist above the visible laid-out blocks.
    pub has_blocks_above: bool,
    /// True when non-empty document blocks exist below the visible laid-out blocks.
    pub has_blocks_below: bool,
}

impl ScanTextBounds {
    /// Computes the waiting ping-pong sweep band.
    ///
    /// Short documents stay strictly bounded to `[text_top, text_bottom]`. When text extends past
    /// either viewport edge, that edge overshoots by at most [`waiting_overshoot_px`] so the beam
    /// glides softly off-screen and returns within ~1.0–1.6 s (never vanishing for many seconds).
    pub fn waiting_band(self, speed: ScanSpeed) -> SweepBand {
        let overshoot = waiting_overshoot_px(speed);
        let top = if self.has_blocks_above {
            self.viewport_top - overshoot
        } else if self.text_top < self.viewport_top {
            self.text_top.max(self.viewport_top - overshoot)
        } else {
            self.text_top
        };
        let bottom = if self.has_blocks_below {
            self.viewport_bottom + overshoot
        } else if self.text_bottom > self.viewport_bottom {
            self.text_bottom.min(self.viewport_bottom + overshoot)
        } else {
            self.text_bottom
        };
        SweepBand::new(top, bottom)
    }

    /// Computes the visible text band for the single top-to-bottom progressive reveal pass.
    pub fn reveal_band(self) -> SweepBand {
        let top = self.text_top.clamp(self.viewport_top, self.viewport_bottom);
        let bottom = self
            .text_bottom
            .clamp(self.viewport_top, self.viewport_bottom);
        if bottom > top + 1.0 {
            SweepBand::new(top, bottom)
        } else {
            SweepBand::new(self.viewport_top, self.viewport_bottom)
        }
    }
}

/// Small off-screen overshoot (logical px) past a clipped viewport edge during waiting sweeps.
///
/// Scaled from `speed.px_per_sec()` so the total off-screen dwell (out + turnaround + back)
/// stays around 1.2–1.6 s across Slow, Default, and Fast speeds (always strictly `<= 2.0 s`).
pub fn waiting_overshoot_px(speed: ScanSpeed) -> f32 {
    (speed.px_per_sec() * 0.32).clamp(46.0, 128.0)
}

/// Duration (seconds) of the final top-to-bottom progressive reveal pass (`0.90..=1.60 s`).
pub fn reveal_duration_secs(height: f32) -> f32 {
    (height.max(1.0) / REVEAL_PX_PER_SEC).clamp(REVEAL_MIN_SECS, REVEAL_MAX_SECS)
}

/// Computes progressive reveal progress `t` in `0.0..=1.0` for a visual row spanning
/// `[row_top, row_bottom]` while the reveal beam sweeps `band` over `duration_secs`.
///
/// - Rows completely above or below `band` (off-screen) settle cleanly to `1.0`.
/// - Rows below the beam's current Y return `0.0` (completely untouched).
/// - Rows above the beam's current Y ease smoothly `0.0 -> 1.0` over [`REVEAL_TRAIL_SECS`].
pub fn reveal_t_for_row(
    row_top: f32,
    row_bottom: f32,
    band: SweepBand,
    duration_secs: f32,
    elapsed_secs: f32,
) -> f32 {
    if row_bottom < band.top - 1.0 || row_top > band.bottom + 1.0 {
        return 1.0;
    }
    let y = ((row_top + row_bottom) * 0.5).clamp(band.top, band.bottom);
    let span = band.height();
    let progress_y = ((y - band.top) / span).clamp(0.0, 1.0);
    let trigger_secs = progress_y * duration_secs.max(1e-4);
    if elapsed_secs <= trigger_secs {
        return 0.0;
    }
    let local = ((elapsed_secs - trigger_secs) / REVEAL_TRAIL_SECS).clamp(0.0, 1.0);
    Easing::EaseOut.apply(local)
}

/// Interpolates trim-cut text opacity from `1.0` (untouched) down to `target_opacity` (`0.22`).
pub fn trim_opacity_for_reveal(reveal_t: f32, target_opacity: f32) -> f32 {
    let t = reveal_t.clamp(0.0, 1.0);
    1.0 - (1.0 - target_opacity) * t
}

/// Waiting beam spatial state before vs after the first measured text layout arrives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaitingPosition {
    PendingStart,
    Active {
        beam_y: f32,
        dir: SweepDir,
        band: SweepBand,
    },
}

/// What follows once [`ScanState::FadingBeforeReveal`] finishes dissolving to alpha `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealAfterFade {
    StartReveal,
    Stop,
}

/// Reveal sweep band before vs after locking onto the visible text band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RevealBand {
    Pending,
    Locked(SweepBand),
}

/// Explicit lifecycle state machine for the Lab scan & progressive reveal choreography.
#[derive(Clone, Debug, PartialEq)]
pub enum ScanState {
    Idle,
    Waiting {
        look: ScanLookConfig,
        position: WaitingPosition,
        fade_in_secs: f32,
        shader_time: f32,
        last_tick: Instant,
    },
    FadingBeforeReveal {
        look: ScanLookConfig,
        beam_y: f32,
        dir: SweepDir,
        band: SweepBand,
        start_alpha: f32,
        elapsed_secs: f32,
        shader_time: f32,
        then_reveal: RevealAfterFade,
        last_tick: Instant,
    },
    Revealing {
        look: ScanLookConfig,
        band: RevealBand,
        duration_secs: f32,
        elapsed_secs: f32,
        shader_time: f32,
        last_tick: Instant,
    },
    FadingOut {
        look: ScanLookConfig,
        beam_y: f32,
        band: SweepBand,
        reveal_duration_secs: f32,
        reveal_elapsed_secs: f32,
        fade_elapsed_secs: f32,
        shader_time: f32,
        last_tick: Instant,
    },
}

/// Snapshot of the GPU beam parameters to paint for the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeamFrame {
    pub y: f32,
    pub alpha: f32,
    pub time: f32,
    pub look: ScanLookConfig,
    /// Travel direction sign (`+1.0` moving down, `-1.0` moving up) for directional wake shaders.
    pub dir: f32,
    /// Normalized instantaneous speed (`0.0..=1.0`) modulating directional wake length.
    pub vel_norm: f32,
    /// Vertical strip thickness multiplier (`1.0` full, compressing toward `0.06` during Shrink-to-Hairline).
    pub thickness_scale: f32,
    /// Brief optical luminance concentration (`0.0..=0.55`) as the beam narrows into a hairline.
    pub bloom_boost: f32,
}

/// Per-frame progressive reveal query passed into text layout & mark painting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LabRevealState {
    #[default]
    Settled,
    Unrevealed,
    Sweeping {
        band: SweepBand,
        duration_secs: f32,
        elapsed_secs: f32,
    },
}

impl LabRevealState {
    pub const fn is_settled(self) -> bool {
        matches!(self, Self::Settled)
    }

    pub fn reveal_t_for_row(self, row_top: f32, row_bottom: f32) -> f32 {
        match self {
            Self::Settled => 1.0,
            Self::Unrevealed => 0.0,
            Self::Sweeping {
                band,
                duration_secs,
                elapsed_secs,
            } => reveal_t_for_row(row_top, row_bottom, band, duration_secs, elapsed_secs),
        }
    }
}

/// Stateful controller driving [`ScanState`] across frames and Lab lifecycle events.
#[derive(Clone, Debug)]
pub struct ScanChoreography {
    state: ScanState,
}

impl Default for ScanChoreography {
    fn default() -> Self {
        Self::new()
    }
}

fn waiting_fade_in_alpha(fade_in_secs: f32) -> f32 {
    Easing::EaseOut.apply((fade_in_secs / WAITING_FADE_IN_SECS).clamp(0.0, 1.0))
}

fn pass_secs_for(speed: ScanSpeed, span: f32) -> f32 {
    let (lo, hi) = speed.bounds_secs();
    (span.max(1.0) / speed.px_per_sec()).clamp(lo, hi)
}

fn waiting_velocity_norm(band: SweepBand, beam_y: f32) -> f32 {
    let span = band.height();
    let u = ((beam_y - band.top) / span).clamp(0.0, 1.0);
    let sine = (PI * u).sin().max(0.0).powf(TURNAROUND_POWER);
    (TURNAROUND_FLOOR + TURNAROUND_AMPLITUDE * sine).clamp(0.0, 1.0)
}

fn waiting_velocity(speed: ScanSpeed, band: SweepBand, beam_y: f32) -> f32 {
    let span = band.height();
    let pass_secs = pass_secs_for(speed, span);
    let avg_speed = span / pass_secs;
    let peak_speed = avg_speed / TURNAROUND_MEAN;
    peak_speed * waiting_velocity_norm(band, beam_y)
}

/// Shrink-to-Hairline dissolve curve: smoothly compresses vertical strip thickness toward a
/// crisp 1 px thread while concentrating luminance slightly as alpha dissolves to zero.
fn shrink_to_hairline(progress: f32, start_alpha: f32) -> (f32, f32, f32) {
    let p = progress.clamp(0.0, 1.0);
    let alpha = (start_alpha * (1.0 - p.powf(1.6))).clamp(0.0, 1.0);
    let thickness_scale = (1.0 - (1.0 - SHRINK_HAIRLINE_MIN_SCALE) * Easing::EaseOut.apply(p))
        .max(SHRINK_HAIRLINE_MIN_SCALE);
    let bloom_boost = (p * PI).sin() * 0.55;
    (alpha, thickness_scale, bloom_boost)
}

/// Advances a waiting ping-pong beam by `dt` seconds with smooth turnaround easing and
/// jump-free live tracking whenever `band` changes due to user scrolling.
fn step_waiting_beam(
    beam_y: &mut f32,
    dir: &mut SweepDir,
    band: SweepBand,
    speed: ScanSpeed,
    dt: f32,
) {
    let span = band.height();
    let mut rem = dt.max(0.0);
    while rem > 1e-6 {
        let step = rem.min(SUBSTEP_SECS);
        rem -= step;

        // If user scrolling moved the active text band past the beam's current position,
        // flip smoothly back toward the band instead of teleporting `beam_y`.
        match *dir {
            SweepDir::Down if *beam_y > band.bottom => {
                *dir = SweepDir::Up;
            }
            SweepDir::Up if *beam_y < band.top => {
                *dir = SweepDir::Down;
            }
            _ => {}
        }

        let vel = waiting_velocity(speed, band, *beam_y);
        match *dir {
            SweepDir::Down => {
                let next = *beam_y + vel * step;
                if next >= band.bottom {
                    let over = (next - band.bottom).min(span);
                    *beam_y = band.bottom - over;
                    *dir = SweepDir::Up;
                } else {
                    *beam_y = next;
                }
            }
            SweepDir::Up => {
                let next = *beam_y - vel * step;
                if next <= band.top {
                    let over = (band.top - next).min(span);
                    *beam_y = band.top + over;
                    *dir = SweepDir::Down;
                } else {
                    *beam_y = next;
                }
            }
        }
    }
}

impl ScanChoreography {
    pub const fn new() -> Self {
        Self {
            state: ScanState::Idle,
        }
    }

    pub const fn state(&self) -> &ScanState {
        &self.state
    }

    pub const fn is_animating(&self) -> bool {
        !matches!(self.state, ScanState::Idle)
    }

    /// Updates live scan preferences (style/strength/speed) and cancels immediately under Reduced Motion.
    pub fn sync_look(&mut self, look: ScanLookConfig, motion: Motion) {
        if motion == Motion::Reduced {
            self.state = ScanState::Idle;
            return;
        }
        match &mut self.state {
            ScanState::Idle => {}
            ScanState::Waiting { look: cur, .. }
            | ScanState::FadingBeforeReveal { look: cur, .. }
            | ScanState::Revealing { look: cur, .. }
            | ScanState::FadingOut { look: cur, .. } => {
                *cur = look;
            }
        }
    }

    /// Starts the smooth ping-pong waiting scan for `LabPhase::Reading`.
    pub fn start_waiting(&mut self, look: ScanLookConfig, motion: Motion, now: Instant) {
        if motion == Motion::Reduced {
            self.state = ScanState::Idle;
            return;
        }
        self.state = ScanState::Waiting {
            look,
            position: WaitingPosition::PendingStart,
            fade_in_secs: 0.0,
            shader_time: 0.0,
            last_tick: now,
        };
    }

    /// Transitions cleanly when AI results arrive.
    ///
    /// - Under `Motion::Reduced`: skips animation so marks appear settled immediately.
    /// - From `Waiting` with active beam: smoothly fades out the waiting beam (`FadingBeforeReveal`),
    ///   then starts the single top-to-bottom progressive reveal sweep (or stops if no items).
    /// - From `Waiting` before the first frame painted: begins `Revealing` directly if `has_items`.
    pub fn on_results_arrived(&mut self, has_items: bool, motion: Motion, now: Instant) {
        if motion == Motion::Reduced {
            self.state = ScanState::Idle;
            return;
        }
        let then_reveal = if has_items {
            RevealAfterFade::StartReveal
        } else {
            RevealAfterFade::Stop
        };
        let prev = std::mem::replace(&mut self.state, ScanState::Idle);
        self.state = match prev {
            ScanState::Waiting {
                look,
                position: WaitingPosition::Active { beam_y, dir, band },
                fade_in_secs,
                shader_time,
                ..
            } => ScanState::FadingBeforeReveal {
                look,
                beam_y,
                dir,
                band,
                start_alpha: waiting_fade_in_alpha(fade_in_secs),
                elapsed_secs: 0.0,
                shader_time,
                then_reveal,
                last_tick: now,
            },
            ScanState::Waiting {
                look,
                position: WaitingPosition::PendingStart,
                shader_time,
                ..
            } if has_items => ScanState::Revealing {
                look,
                band: RevealBand::Pending,
                duration_secs: REVEAL_MIN_SECS,
                elapsed_secs: 0.0,
                shader_time,
                last_tick: now,
            },
            _ => ScanState::Idle,
        };
    }

    /// Immediately stops any in-flight scan or reveal (e.g., Lab dismissed, Esc, text edited, or Walk).
    pub fn stop(&mut self) {
        self.state = ScanState::Idle;
    }

    /// Seeds the waiting band immediately from freshly measured text bounds without advancing time.
    pub fn sync_bounds(&mut self, bounds: ScanTextBounds) {
        match &mut self.state {
            ScanState::Waiting { look, position, .. } => {
                let next_band = bounds.waiting_band(look.speed);
                match position {
                    WaitingPosition::PendingStart => {
                        *position = WaitingPosition::Active {
                            beam_y: next_band.top,
                            dir: SweepDir::Down,
                            band: next_band,
                        };
                    }
                    WaitingPosition::Active { band, .. } => {
                        *band = next_band;
                    }
                }
            }
            ScanState::Revealing {
                band,
                duration_secs,
                ..
            } if matches!(band, RevealBand::Pending) => {
                let locked = bounds.reveal_band();
                *duration_secs = reveal_duration_secs(locked.height());
                *band = RevealBand::Locked(locked);
            }
            _ => {}
        }
    }

    /// Advances the choreography state machine to `now` using the latest measured text bounds.
    pub fn tick(&mut self, now: Instant, bounds: Option<ScanTextBounds>) {
        if let Some(b) = bounds {
            self.sync_bounds(b);
        }
        let dt = match &self.state {
            ScanState::Idle => return,
            ScanState::Waiting { last_tick, .. }
            | ScanState::FadingBeforeReveal { last_tick, .. }
            | ScanState::Revealing { last_tick, .. }
            | ScanState::FadingOut { last_tick, .. } => now
                .saturating_duration_since(*last_tick)
                .as_secs_f32()
                .min(MAX_TICK_DT_SECS),
        };
        self.advance_state(dt, now, bounds);
    }

    fn advance_state(&mut self, mut dt: f32, now: Instant, bounds: Option<ScanTextBounds>) {
        // Loop so a coarse test tick can cleanly cascade across state boundaries.
        for _ in 0..4 {
            match &mut self.state {
                ScanState::Idle => return,
                ScanState::Waiting {
                    look,
                    position,
                    fade_in_secs,
                    shader_time,
                    last_tick,
                } => {
                    *last_tick = now;
                    *fade_in_secs = (*fade_in_secs + dt).min(WAITING_FADE_IN_SECS);
                    *shader_time += dt;
                    if let WaitingPosition::Active { beam_y, dir, band } = position {
                        if let Some(b) = bounds {
                            *band = b.waiting_band(look.speed);
                        }
                        step_waiting_beam(beam_y, dir, *band, look.speed, dt);
                    }
                    return;
                }
                ScanState::FadingBeforeReveal {
                    look,
                    beam_y,
                    dir,
                    band,
                    elapsed_secs,
                    shader_time,
                    then_reveal,
                    last_tick,
                    ..
                } => {
                    *last_tick = now;
                    let remaining_fade = (FADE_BEFORE_REVEAL_SECS - *elapsed_secs).max(0.0);
                    let step = dt.min(remaining_fade);
                    // Drift gently at decelerating velocity while fading out so motion stays organic.
                    let progress =
                        ((*elapsed_secs + step * 0.5) / FADE_BEFORE_REVEAL_SECS).clamp(0.0, 1.0);
                    let drift_scale = (1.0 - progress) * 0.45;
                    if step > 0.0 {
                        let vel = waiting_velocity(look.speed, *band, *beam_y) * drift_scale;
                        match *dir {
                            SweepDir::Down => {
                                *beam_y = (*beam_y + vel * step).min(band.bottom);
                            }
                            SweepDir::Up => {
                                *beam_y = (*beam_y - vel * step).max(band.top);
                            }
                        }
                    }
                    *elapsed_secs += step;
                    *shader_time += step;
                    dt -= step;
                    if *elapsed_secs + 1e-5 >= FADE_BEFORE_REVEAL_SECS {
                        let next_look = *look;
                        let next_time = *shader_time;
                        let action = *then_reveal;
                        self.state = match action {
                            RevealAfterFade::Stop => ScanState::Idle,
                            RevealAfterFade::StartReveal => {
                                let (rev_band, duration_secs) = match bounds {
                                    Some(b) => {
                                        let rb = b.reveal_band();
                                        (RevealBand::Locked(rb), reveal_duration_secs(rb.height()))
                                    }
                                    None => (RevealBand::Pending, REVEAL_MIN_SECS),
                                };
                                ScanState::Revealing {
                                    look: next_look,
                                    band: rev_band,
                                    duration_secs,
                                    elapsed_secs: 0.0,
                                    shader_time: next_time,
                                    last_tick: now,
                                }
                            }
                        };
                        if dt > 1e-6 {
                            continue;
                        }
                    }
                    return;
                }
                ScanState::Revealing {
                    look,
                    band,
                    duration_secs,
                    elapsed_secs,
                    shader_time,
                    last_tick,
                } => {
                    *last_tick = now;
                    let RevealBand::Locked(locked_band) = *band else {
                        *shader_time += dt;
                        return;
                    };
                    let remaining = (*duration_secs - *elapsed_secs).max(0.0);
                    let step = dt.min(remaining);
                    *elapsed_secs += step;
                    *shader_time += step;
                    dt -= step;
                    if *elapsed_secs + 1e-5 >= *duration_secs {
                        let next_look = *look;
                        let next_time = *shader_time;
                        let rev_dur = *duration_secs;
                        let rev_elapsed = *elapsed_secs;
                        self.state = ScanState::FadingOut {
                            look: next_look,
                            beam_y: locked_band.bottom,
                            band: locked_band,
                            reveal_duration_secs: rev_dur,
                            reveal_elapsed_secs: rev_elapsed,
                            fade_elapsed_secs: 0.0,
                            shader_time: next_time,
                            last_tick: now,
                        };
                        if dt > 1e-6 {
                            continue;
                        }
                    }
                    return;
                }
                ScanState::FadingOut {
                    reveal_elapsed_secs,
                    fade_elapsed_secs,
                    shader_time,
                    last_tick,
                    ..
                } => {
                    *last_tick = now;
                    let remaining = (FADE_OUT_SECS - *fade_elapsed_secs).max(0.0);
                    let step = dt.min(remaining);
                    *fade_elapsed_secs += step;
                    *reveal_elapsed_secs += step;
                    *shader_time += step;
                    if *fade_elapsed_secs + 1e-5 >= FADE_OUT_SECS {
                        self.state = ScanState::Idle;
                    }
                    return;
                }
            }
        }
    }

    /// Returns the GPU beam frame to render right now, or `None` when idle/invisible.
    pub fn beam_frame(&self) -> Option<BeamFrame> {
        match &self.state {
            ScanState::Idle => None,
            ScanState::Waiting {
                look,
                position: WaitingPosition::Active { beam_y, dir, band },
                fade_in_secs,
                shader_time,
                ..
            } => {
                let alpha = waiting_fade_in_alpha(*fade_in_secs);
                (alpha > 0.001).then_some(BeamFrame {
                    y: *beam_y,
                    alpha,
                    time: *shader_time,
                    look: *look,
                    dir: dir.sign(),
                    vel_norm: waiting_velocity_norm(*band, *beam_y),
                    thickness_scale: 1.0,
                    bloom_boost: 0.0,
                })
            }
            ScanState::Waiting {
                position: WaitingPosition::PendingStart,
                ..
            } => None,
            ScanState::FadingBeforeReveal {
                look,
                beam_y,
                dir,
                band,
                start_alpha,
                elapsed_secs,
                shader_time,
                ..
            } => {
                let p = (*elapsed_secs / FADE_BEFORE_REVEAL_SECS).clamp(0.0, 1.0);
                let (alpha, thickness_scale, bloom_boost) = shrink_to_hairline(p, *start_alpha);
                (alpha > 0.001).then_some(BeamFrame {
                    y: *beam_y,
                    alpha,
                    time: *shader_time,
                    look: *look,
                    dir: dir.sign(),
                    vel_norm: waiting_velocity_norm(*band, *beam_y) * (1.0 - p),
                    thickness_scale,
                    bloom_boost,
                })
            }
            ScanState::Revealing {
                look,
                band: RevealBand::Locked(band),
                duration_secs,
                elapsed_secs,
                shader_time,
                ..
            } => {
                let p = (*elapsed_secs / duration_secs.max(1e-4)).clamp(0.0, 1.0);
                let fade_in =
                    Easing::EaseOut.apply((*elapsed_secs / REVEAL_FADE_IN_SECS).clamp(0.0, 1.0));
                (fade_in > 0.001).then_some(BeamFrame {
                    y: band.lerp(p),
                    alpha: fade_in,
                    time: *shader_time,
                    look: *look,
                    dir: 1.0,
                    vel_norm: 0.85,
                    thickness_scale: 1.0,
                    bloom_boost: 0.0,
                })
            }
            ScanState::Revealing {
                band: RevealBand::Pending,
                ..
            } => None,
            ScanState::FadingOut {
                look,
                beam_y,
                fade_elapsed_secs,
                shader_time,
                ..
            } => {
                let p = (*fade_elapsed_secs / FADE_OUT_SECS).clamp(0.0, 1.0);
                let (alpha, thickness_scale, bloom_boost) = shrink_to_hairline(p, 1.0);
                (alpha > 0.001).then_some(BeamFrame {
                    y: *beam_y,
                    alpha,
                    time: *shader_time,
                    look: *look,
                    dir: 1.0,
                    vel_norm: 0.25 * (1.0 - p),
                    thickness_scale,
                    bloom_boost,
                })
            }
        }
    }

    /// Returns the progressive reveal query for text layout and Lab mark painting.
    pub fn reveal_state(&self) -> LabRevealState {
        match &self.state {
            ScanState::Idle | ScanState::Waiting { .. } => LabRevealState::Settled,
            ScanState::FadingBeforeReveal {
                then_reveal: RevealAfterFade::StartReveal,
                ..
            }
            | ScanState::Revealing {
                band: RevealBand::Pending,
                ..
            } => LabRevealState::Unrevealed,
            ScanState::FadingBeforeReveal {
                then_reveal: RevealAfterFade::Stop,
                ..
            } => LabRevealState::Settled,
            ScanState::Revealing {
                band: RevealBand::Locked(band),
                duration_secs,
                elapsed_secs,
                ..
            } => LabRevealState::Sweeping {
                band: *band,
                duration_secs: *duration_secs,
                elapsed_secs: *elapsed_secs,
            },
            ScanState::FadingOut {
                band,
                reveal_duration_secs,
                reveal_elapsed_secs,
                ..
            } => LabRevealState::Sweeping {
                band: *band,
                duration_secs: *reveal_duration_secs,
                elapsed_secs: *reveal_elapsed_secs,
            },
        }
    }

    /// Deterministic beam frame for `--smoke --scan` captures inside the measured text bounds.
    pub fn smoke_waiting_frame(
        look: ScanLookConfig,
        bounds: ScanTextBounds,
        progress: f32,
    ) -> BeamFrame {
        let band = bounds.waiting_band(look.speed);
        BeamFrame {
            y: band.lerp(progress.clamp(0.0, 1.0)),
            alpha: 1.0,
            time: 0.88,
            look,
            dir: 1.0,
            vel_norm: 0.88,
            thickness_scale: 1.0,
            bloom_boost: 0.0,
        }
    }

    /// Places the choreography directly at a deterministic reveal progress for `--smoke --scan-reveal`.
    ///
    /// - `0.0..=1.0`: mid-reveal at that fraction of the reveal band (`Revealing`).
    /// - `1.0..=1.2`: bottom fade-out (`FadingOut`).
    /// - `> 1.2`: settled (`Idle`).
    pub fn set_smoke_reveal(
        &mut self,
        look: ScanLookConfig,
        bounds: ScanTextBounds,
        progress: f32,
        now: Instant,
    ) {
        let band = bounds.reveal_band();
        let duration_secs = reveal_duration_secs(band.height());
        if progress > 1.2 {
            self.state = ScanState::Idle;
        } else if progress > 1.0 {
            let fade_p = ((progress - 1.0) / 0.2).clamp(0.0, 1.0);
            let fade_elapsed = fade_p * FADE_OUT_SECS;
            self.state = ScanState::FadingOut {
                look,
                beam_y: band.bottom,
                band,
                reveal_duration_secs: duration_secs,
                reveal_elapsed_secs: duration_secs + fade_elapsed,
                fade_elapsed_secs: fade_elapsed,
                shader_time: 0.88,
                last_tick: now,
            };
        } else {
            let p = progress.clamp(0.0, 1.0);
            // Keep beam alpha full for visual verification snapshots even at small progress.
            let elapsed_secs = (p * duration_secs).max(REVEAL_FADE_IN_SECS.min(duration_secs * p));
            self.state = ScanState::Revealing {
                look,
                band: RevealBand::Locked(band),
                duration_secs,
                elapsed_secs,
                shader_time: 0.88,
                last_tick: now,
            };
        }
    }
}
