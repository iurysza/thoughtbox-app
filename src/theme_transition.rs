//! Native GPU Radial Iris Bloom theme transition (`340 ms`, expo-out deceleration from
//! the trigger origin, adaptive feather `0.28 -> 0.44`, soft luminous halo sheen).
//!
//! Pure timing, easing, origin, and state-machine logic live alongside a thin GPUI
//! non-interactive `Canvas` overlay that invokes `Window::paint_theme_transition`.
//! When idle, zero GPU snapshot textures are held and zero animation frames are requested.

use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, App, Bounds, Canvas, Pixels, Point, Size, Styled, Window, canvas};

use crate::prefs::{Motion, Prefs, Theme, ThemeKind, theme_by_id};
use crate::workspace::AppWindow;

/// Radial Iris Bloom total duration (`340 ms`).
pub const DURATION: Duration = Duration::from_millis(340);

/// Window-center fallback origin when triggered from Settings, menu bar, or system look sync.
pub const DEFAULT_ORIGIN_UV: [f32; 2] = [0.5, 0.5];

/// Centered upper-third origin matching the Command Palette / Pick Theme overlay position.
pub const PALETTE_ORIGIN_UV: [f32; 2] = [0.5, 0.30];

/// Default origin inside the Settings window (Appearance theme grid center).
pub const SETTINGS_ORIGIN_UV: [f32; 2] = [0.58, 0.36];

/// Snapshot of one Radial Iris Bloom frame passed directly to `Window::paint_theme_transition`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrisFrame {
    pub progress: f32,
    pub origin_uv: [f32; 2],
    pub accent_rgb: [f32; 3],
    pub dark_to_light: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ActiveIris {
    started: Instant,
    duration: Duration,
    origin_uv: [f32; 2],
    accent_rgb: [f32; 3],
    dark_to_light: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Active(ActiveIris),
    Frozen(IrisFrame),
}

#[derive(Clone, Debug, PartialEq)]
struct ThemeKey {
    theme_id: String,
    translucent: bool,
    translucent_strength: f32,
}

impl ThemeKey {
    fn from_prefs(prefs: &Prefs) -> Self {
        Self {
            theme_id: prefs.theme.clone(),
            translucent: prefs.translucent,
            translucent_strength: prefs.translucent_strength,
        }
    }

    fn differs_from(&self, next: &Prefs, include_translucency: bool) -> bool {
        if self.theme_id != next.theme {
            return true;
        }
        if !include_translucency {
            return false;
        }
        self.translucent != next.translucent
            || (next.translucent
                && (self.translucent_strength - next.translucent_strength).abs() > 1e-4)
    }
}

/// Explicit state machine owning a window's Radial Iris Bloom lifecycle and GPU snapshot
/// capture/release handshakes.
#[derive(Clone, Debug)]
pub struct ThemeTransitionState {
    last: ThemeKey,
    phase: Phase,
    pending_origin_uv: Option<[f32; 2]>,
    needs_snapshot: bool,
    needs_release: bool,
    snapshot_held: bool,
}

impl ThemeTransitionState {
    pub fn new(initial: &Prefs) -> Self {
        Self {
            last: ThemeKey::from_prefs(initial),
            phase: Phase::Idle,
            pending_origin_uv: None,
            needs_snapshot: false,
            needs_release: false,
            snapshot_held: false,
        }
    }

    /// Sets the normalized top-down origin UV `(0..1, 0..1)` for the next theme change.
    pub fn set_next_origin(&mut self, uv: [f32; 2]) {
        self.pending_origin_uv = Some(clamp_uv(uv));
    }

    /// Compares `next` against this window's previously observed theme state and arms a fresh
    /// 340 ms Radial Iris Bloom whenever theme colors (or, when `include_translucency` is set,
    /// window translucency) change — unless Reduced Motion or smoke mode is active.
    ///
    /// Tracking the last observed theme internally ensures callers that mutate `self.prefs`
    /// before calling `commit_prefs` (e.g. `ToggleTranslucent`, Pick Theme) still trigger cleanly.
    /// Rapid mid-transition retargets re-arm `needs_snapshot` so the GPU captures the current
    /// composited mid-transition frame as the new starting snapshot with zero jump or flash.
    pub fn sync_prefs(
        &mut self,
        next: &Prefs,
        include_translucency: bool,
        fallback_origin_uv: [f32; 2],
        reduce_motion: bool,
        is_smoke: bool,
        now: Instant,
    ) {
        if matches!(self.phase, Phase::Frozen(_)) {
            return;
        }
        let changed = self.last.differs_from(next, include_translucency);
        let from_kind = theme_by_id(&self.last.theme_id).kind;
        if changed {
            self.last = ThemeKey::from_prefs(next);
        }
        if next.motion == Motion::Reduced || reduce_motion || is_smoke {
            self.pending_origin_uv = None;
            self.cancel();
            return;
        }
        if !changed {
            return;
        }
        let origin_uv = clamp_uv(self.pending_origin_uv.take().unwrap_or(fallback_origin_uv));
        let to_theme = next.current_theme();
        self.phase = Phase::Active(ActiveIris {
            started: now,
            duration: DURATION,
            origin_uv,
            accent_rgb: hex_to_rgb_f32(to_theme.accent),
            dark_to_light: dark_to_light_factor(from_kind, to_theme.kind),
        });
        self.needs_snapshot = true;
        self.needs_release = false;
    }

    /// Cancels any active transition immediately and schedules GPU snapshot release if held.
    pub fn cancel(&mut self) {
        self.phase = Phase::Idle;
        self.needs_snapshot = false;
        if self.snapshot_held {
            self.needs_release = true;
        }
    }

    /// Locks the shader to a deterministic progress in `0.0..=1.0` for `--smoke` captures.
    pub fn freeze_for_smoke(
        &mut self,
        progress: f32,
        origin_uv: [f32; 2],
        from_kind: ThemeKind,
        to_theme: &Theme,
    ) {
        self.phase = Phase::Frozen(IrisFrame {
            progress: progress.clamp(0.0, 1.0),
            origin_uv: clamp_uv(origin_uv),
            accent_rgb: hex_to_rgb_f32(to_theme.accent),
            dark_to_light: dark_to_light_factor(from_kind, to_theme.kind),
        });
        self.needs_snapshot = false;
        self.needs_release = false;
        self.snapshot_held = true;
    }

    /// Returns whether an interactive (non-frozen) Radial Iris Bloom is currently running.
    pub fn is_animating(&self, now: Instant) -> bool {
        match self.phase {
            Phase::Active(active) => {
                now.saturating_duration_since(active.started) < active.duration
            }
            Phase::Idle | Phase::Frozen(_) => false,
        }
    }

    /// Purely evaluates the shader frame at `now` without mutating GPU state.
    pub fn sample_at(&self, now: Instant) -> Option<IrisFrame> {
        match self.phase {
            Phase::Idle => None,
            Phase::Frozen(frame) => Some(frame),
            Phase::Active(active) => {
                let elapsed = now.saturating_duration_since(active.started).as_secs_f32();
                let dur = active.duration.as_secs_f32().max(1e-5);
                let progress = (elapsed / dur).clamp(0.0, 1.0);
                if progress >= 1.0 {
                    None
                } else {
                    Some(IrisFrame {
                        progress,
                        origin_uv: active.origin_uv,
                        accent_rgb: active.accent_rgb,
                        dark_to_light: active.dark_to_light,
                    })
                }
            }
        }
    }

    /// Synchronizes GPU snapshot capture/release at the top of `Render::render` (before any
    /// `set_background_appearance` change so translucency toggles capture the prior appearance)
    /// and returns the active [`IrisFrame`] to paint at the end of the frame, if any.
    pub fn prepare_frame(&mut self, w: &mut Window, now: Instant) -> Option<IrisFrame> {
        if self.needs_snapshot {
            self.needs_snapshot = false;
            if w.capture_theme_snapshot() {
                self.snapshot_held = true;
            } else {
                // First frame before any scene exists, or non-Metal test backend: skip cleanly.
                self.phase = Phase::Idle;
                if self.snapshot_held {
                    w.release_theme_snapshot();
                    self.snapshot_held = false;
                }
                self.needs_release = false;
                return None;
            }
        }

        match self.phase {
            Phase::Idle => {
                if self.needs_release || self.snapshot_held {
                    w.release_theme_snapshot();
                    self.snapshot_held = false;
                    self.needs_release = false;
                }
                None
            }
            Phase::Frozen(frame) => Some(frame),
            Phase::Active(_) => match self.sample_at(now) {
                Some(frame) => Some(frame),
                None => {
                    self.phase = Phase::Idle;
                    if self.snapshot_held {
                        w.release_theme_snapshot();
                        self.snapshot_held = false;
                    }
                    self.needs_release = false;
                    None
                }
            },
        }
    }

    #[cfg(test)]
    fn needs_snapshot(&self) -> bool {
        self.needs_snapshot
    }

    #[cfg(test)]
    fn needs_release(&self) -> bool {
        self.needs_release
    }

    #[cfg(test)]
    fn set_snapshot_held_for_test(&mut self, held: bool) {
        self.snapshot_held = held;
    }
}

/// Non-interactive fullscreen GPU canvas that blends the captured old-theme snapshot into
/// the newly rendered frame via `Window::paint_theme_transition`.
pub fn overlay_view(frame: IrisFrame) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, w, _| {
            w.paint_theme_transition(
                bounds,
                frame.progress,
                frame.origin_uv,
                frame.accent_rgb,
                frame.dark_to_light,
            );
        },
    )
    .absolute()
    .inset_0()
}

/// Returns whether a prefs change alters the rendered theme palette or window translucency.
#[cfg(test)]
pub fn theme_visually_changed(prev: &Prefs, next: &Prefs) -> bool {
    ThemeKey::from_prefs(prev).differs_from(next, true)
}

/// Normalizes a window-local click/anchor point into top-down UV coordinates `(0..1, 0..1)`.
pub fn normalize_origin(position: Point<Pixels>, viewport: Size<Pixels>) -> [f32; 2] {
    let w = f32::from(viewport.width).max(1.0);
    let h = f32::from(viewport.height).max(1.0);
    clamp_uv([f32::from(position.x) / w, f32::from(position.y) / h])
}

/// Computes the top-down normalized center UV of the Pick Theme modal, preferring its live
/// painted list bounds when available and falling back to the modal's layout geometry.
pub fn picker_modal_origin(list_bounds: Bounds<Pixels>, viewport: Size<Pixels>) -> [f32; 2] {
    if f32::from(list_bounds.size.width) > 2.0 && f32::from(list_bounds.size.height) > 2.0 {
        return normalize_origin(list_bounds.center(), viewport);
    }
    let vh = f32::from(viewport.height).max(1.0);
    let top = (vh * 0.18).min(140.0);
    let list_max = 360.0_f32.min((vh - top - 116.0).max(0.0));
    let center_y = top + 46.0 + list_max * 0.5;
    clamp_uv([0.5, center_y / vh])
}

/// Maps theme polarity transitions to the shader's `dark_to_light` scalar:
/// `1.0` for dark -> light, `0.0` for light -> dark, `0.5` for same-polarity switches.
pub fn dark_to_light_factor(from: ThemeKind, to: ThemeKind) -> f32 {
    match (from, to) {
        (ThemeKind::Dark, ThemeKind::Light) => 1.0,
        (ThemeKind::Light, ThemeKind::Dark) => 0.0,
        _ => 0.5,
    }
}

/// Converts a 24-bit RGB hex value into normalized `[r, g, b]` floats in `0.0..=1.0`.
pub fn hex_to_rgb_f32(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
    ]
}

/// Exact CPU mirror of the Radial Iris Bloom easing curve in `shaders.metal`.
#[cfg(test)]
pub fn ease_iris(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    let s = smoothstep(0.0, 1.0, p);
    let expo_out = 1.0 - (1.0 - p).powf(2.35);
    mix(s, expo_out, 0.62)
}

/// Exact CPU mirror of the adaptive feather width (`0.28 -> 0.44`) in `shaders.metal`.
#[cfg(test)]
pub fn adaptive_feather(eased_t: f32) -> f32 {
    mix(0.28, 0.44, eased_t.clamp(0.0, 1.0))
}

/// Exact CPU mirror of the normalized radial frontier in `shaders.metal`.
#[cfg(test)]
pub fn iris_frontier(eased_t: f32) -> f32 {
    let t = eased_t.clamp(0.0, 1.0);
    let feather = adaptive_feather(t);
    mix(-feather * 0.45, 1.0 + feather * 0.55, t)
}

/// Exact CPU mirror of the Radial Iris Bloom blend mask at normalized top-down UV `uv`.
#[cfg(test)]
pub fn iris_mask_at(uv: [f32; 2], origin_uv: [f32; 2], aspect: f32, progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    if p <= 0.0001 {
        return 0.0;
    }
    if p >= 0.9999 {
        return 1.0;
    }
    let aspect = aspect.max(0.001);
    let t = ease_iris(p);
    let dx = (uv[0] - origin_uv[0]) * aspect;
    let dy = uv[1] - origin_uv[1];
    let dist = dx.hypot(dy);

    let max_x = origin_uv[0].max(1.0 - origin_uv[0]) * aspect;
    let max_y = origin_uv[1].max(1.0 - origin_uv[1]);
    let max_dist = max_x.hypot(max_y).max(0.001);
    let norm_dist = dist / max_dist;

    let feather = adaptive_feather(t);
    let frontier = iris_frontier(t);
    1.0 - smoothstep(
        frontier - feather * 0.5,
        frontier + feather * 0.5,
        norm_dist,
    )
}

/// Exact CPU mirror of the halo envelope `sin(progress * PI)` (0 at endpoints, 1 at midpoint).
#[cfg(test)]
pub fn iris_halo_envelope(progress: f32) -> f32 {
    (progress.clamp(0.0, 1.0) * std::f32::consts::PI).sin()
}

/// Picks a high-contrast default starting theme for `--smoke --theme-transition-preview`
/// when `--theme-transition-from` is omitted.
pub(crate) fn default_preview_from_theme(target_theme_id: &str) -> &'static str {
    match theme_by_id(target_theme_id).kind {
        ThemeKind::Light => "thoughtbox",
        ThemeKind::Dark => "thoughtbox-light",
    }
}

/// Captures a real Metal snapshot of the window's initial (old) theme, switches the window to
/// `target_theme_id`, and freezes the Radial Iris Bloom shader at `progress` for `--smoke`.
pub(crate) fn seed_smoke_preview(
    handle: AnyWindowHandle,
    target_theme_id: &str,
    progress: f32,
    origin_override: Option<[f32; 2]>,
    cx: &mut App,
) {
    let target_id = target_theme_id.to_owned();
    if let Err(err) = handle.update(cx, |root_view, w, cx| {
        if let Err(err) = w.render_offscreen(cx) {
            eprintln!("theme-transition warmup offscreen render failed: {err}");
            return;
        }
        if !w.capture_theme_snapshot() {
            eprintln!("theme-transition snapshot capture returned false");
            return;
        }
        match root_view.downcast::<AppWindow>() {
            Ok(app_win) => {
                app_win.update(cx, |win, cx| {
                    let from_kind = win.prefs.current_theme().kind;
                    let origin = origin_override.unwrap_or_else(|| {
                        if matches!(win.ui.overlay, crate::state::ActiveOverlay::QuickPicker(_)) {
                            picker_modal_origin(
                                win.picker_view.read(cx).scroll.bounds(),
                                w.viewport_size(),
                            )
                        } else {
                            PALETTE_ORIGIN_UV
                        }
                    });
                    let mut next = win.prefs.clone();
                    next.set_theme(&target_id);
                    win.apply_shared_prefs(&next, cx);
                    let to_theme = win.prefs.current_theme();
                    win.theme_transition
                        .freeze_for_smoke(progress, origin, from_kind, to_theme);
                    cx.notify();
                });
            }
            Err(_) => {
                eprintln!("theme-transition preview skipped: window root is not AppWindow");
            }
        }
        w.refresh();
    }) {
        eprintln!("seed theme-transition preview failed: {err}");
    }
}

fn clamp_uv(uv: [f32; 2]) -> [f32; 2] {
    [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)]
}

#[cfg(test)]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_iris_and_adaptive_feather_match_shader_blueprint() {
        assert_eq!(ease_iris(0.0), 0.0);
        assert_eq!(ease_iris(1.0), 1.0);
        let q1 = ease_iris(0.25);
        let mid = ease_iris(0.5);
        let q3 = ease_iris(0.75);
        // Expo-out deceleration: fast early lift, smooth settle toward 1.0.
        assert!(q1 > 0.25 && mid > q1 && q3 > mid && q3 < 1.0);

        assert!((adaptive_feather(0.0) - 0.28).abs() < 1e-6);
        assert!((adaptive_feather(1.0) - 0.44).abs() < 1e-6);
        assert!(adaptive_feather(mid) > 0.28 && adaptive_feather(mid) < 0.44);

        assert!(iris_halo_envelope(0.0).abs() < 1e-6);
        assert!((iris_halo_envelope(0.5) - 1.0).abs() < 1e-6);
        assert!(iris_halo_envelope(1.0).abs() < 1e-5);
    }

    #[test]
    fn iris_mask_expands_radially_from_origin_to_farthest_corner() {
        let origin = PALETTE_ORIGIN_UV;
        let aspect = 16.0 / 10.0;

        // At t = 0: every pixel is still 100% old theme.
        assert_eq!(iris_mask_at(origin, origin, aspect, 0.0), 0.0);
        assert_eq!(iris_mask_at([0.0, 1.0], origin, aspect, 0.0), 0.0);

        // Mid-transition (t = 0.42): origin is well inside the new theme, far corner is old,
        // and intermediate radius sits inside the wide feathered transition band.
        let at_origin = iris_mask_at(origin, origin, aspect, 0.42);
        let at_mid_ring = iris_mask_at([0.2, 0.72], origin, aspect, 0.42);
        let at_far_corner = iris_mask_at([0.0, 1.0], origin, aspect, 0.42);
        assert!(
            at_origin > 0.95,
            "expected origin mostly new, got {at_origin}"
        );
        assert!(
            at_mid_ring > 0.05 && at_mid_ring < 0.95,
            "expected wide feathered mid band, got {at_mid_ring}"
        );
        assert!(
            at_far_corner < 0.35,
            "expected far corner mostly old at t=0.42, got {at_far_corner}"
        );
        assert!(at_origin > at_mid_ring && at_mid_ring > at_far_corner);

        // At t = 1: every pixel (including farthest corner) is 100% new theme.
        assert_eq!(iris_mask_at(origin, origin, aspect, 1.0), 1.0);
        assert_eq!(iris_mask_at([0.0, 1.0], origin, aspect, 1.0), 1.0);
    }

    #[test]
    fn state_machine_starts_advances_and_settles_at_340ms() {
        let t0 = Instant::now();
        let prev = Prefs::default();
        let mut st = ThemeTransitionState::new(&prev);
        let mut next = prev.clone();
        next.set_theme("thoughtbox-light");

        st.sync_prefs(&next, true, PALETTE_ORIGIN_UV, false, false, t0);
        assert!(st.needs_snapshot());
        assert!(st.is_animating(t0));

        // Repeated idempotent sync on render must not reset progress or re-arm snapshot.
        st.needs_snapshot = false;
        st.sync_prefs(
            &next,
            true,
            DEFAULT_ORIGIN_UV,
            false,
            false,
            t0 + Duration::from_millis(50),
        );
        assert!(!st.needs_snapshot());

        let f0 = st.sample_at(t0).expect("active at t=0");
        assert_eq!(f0.progress, 0.0);
        assert_eq!(f0.origin_uv, PALETTE_ORIGIN_UV);
        assert_eq!(f0.dark_to_light, 1.0);

        let f_mid = st
            .sample_at(t0 + Duration::from_millis(170))
            .expect("active at 170ms");
        assert!((f_mid.progress - 0.5).abs() < 0.01);

        let t_done = t0 + DURATION;
        assert!(!st.is_animating(t_done));
        assert!(st.sample_at(t_done).is_none());
    }

    #[test]
    fn rapid_retarget_rearms_snapshot_and_restarts_from_new_origin() {
        let t0 = Instant::now();
        let p0 = Prefs::default();
        let mut st = ThemeTransitionState::new(&p0);
        let mut p1 = p0.clone();
        p1.set_theme("thoughtbox-light");
        let mut p2 = p1.clone();
        p2.set_theme("catppuccin-mocha");

        st.sync_prefs(&p1, true, PALETTE_ORIGIN_UV, false, false, t0);
        st.needs_snapshot = false;
        st.set_snapshot_held_for_test(true);

        // Rapid second switch at 120 ms with a custom origin.
        let t1 = t0 + Duration::from_millis(120);
        st.set_next_origin([0.75, 0.25]);
        st.sync_prefs(&p2, true, DEFAULT_ORIGIN_UV, false, false, t1);

        assert!(
            st.needs_snapshot(),
            "rapid retarget must re-arm GPU snapshot capture of the mid-transition frame"
        );
        let f1 = st.sample_at(t1).expect("fresh transition active at t1");
        assert_eq!(f1.progress, 0.0);
        assert_eq!(f1.origin_uv, [0.75, 0.25]);
        assert_eq!(f1.dark_to_light, 0.0);
        // Must stay active for a full 340 ms after t1.
        assert!(st.is_animating(t1 + Duration::from_millis(300)));
        assert!(!st.is_animating(t1 + DURATION));
    }

    #[test]
    fn motion_reduced_and_smoke_skip_transition_and_release_snapshot() {
        let t0 = Instant::now();
        let prev = Prefs::default();
        let mut next = prev.clone();
        next.set_theme("thoughtbox-light");

        // Smoke mode never starts a live transition.
        let mut smoke_st = ThemeTransitionState::new(&prev);
        smoke_st.sync_prefs(&next, true, PALETTE_ORIGIN_UV, false, true, t0);
        assert!(!smoke_st.is_animating(t0));
        assert!(!smoke_st.needs_snapshot());

        // Motion::Reduced never starts a live transition.
        let mut reduced_next = next.clone();
        reduced_next.motion = Motion::Reduced;
        let mut reduced_st = ThemeTransitionState::new(&prev);
        reduced_st.sync_prefs(&reduced_next, true, PALETTE_ORIGIN_UV, false, false, t0);
        assert!(!reduced_st.is_animating(t0));
        assert!(!reduced_st.needs_snapshot());

        // Enabling Motion::Reduced mid-transition cancels and schedules snapshot release.
        let mut active_st = ThemeTransitionState::new(&prev);
        active_st.sync_prefs(&next, true, PALETTE_ORIGIN_UV, false, false, t0);
        active_st.set_snapshot_held_for_test(true);
        active_st.sync_prefs(
            &reduced_next,
            true,
            PALETTE_ORIGIN_UV,
            false,
            false,
            t0 + Duration::from_millis(50),
        );
        assert!(!active_st.is_animating(t0 + Duration::from_millis(50)));
        assert!(active_st.needs_release());
    }

    #[test]
    fn translucent_change_triggers_transition_while_unrelated_prefs_do_not() {
        let base = Prefs::default();

        let mut sound_only = base.clone();
        sound_only.sound = !base.sound;
        assert!(!theme_visually_changed(&base, &sound_only));

        let mut translucent = base.clone();
        translucent.translucent = !base.translucent;
        assert!(theme_visually_changed(&base, &translucent));

        let mut strength = translucent.clone();
        strength.translucent_strength = (translucent.translucent_strength + 0.1).min(1.0);
        assert!(theme_visually_changed(&translucent, &strength));
    }

    #[test]
    fn dark_to_light_factor_covers_all_polarity_pairs() {
        assert_eq!(dark_to_light_factor(ThemeKind::Dark, ThemeKind::Light), 1.0);
        assert_eq!(dark_to_light_factor(ThemeKind::Light, ThemeKind::Dark), 0.0);
        assert_eq!(dark_to_light_factor(ThemeKind::Dark, ThemeKind::Dark), 0.5);
        assert_eq!(
            dark_to_light_factor(ThemeKind::Light, ThemeKind::Light),
            0.5
        );
    }

    #[test]
    fn picker_modal_origin_uses_live_bounds_or_layout_center() {
        let viewport = gpui::size(gpui::px(960.0), gpui::px(640.0));
        let painted = gpui::Bounds::new(
            gpui::point(gpui::px(220.0), gpui::px(160.0)),
            gpui::size(gpui::px(520.0), gpui::px(320.0)),
        );
        let from_painted = picker_modal_origin(painted, viewport);
        assert!((from_painted[0] - 0.5).abs() < 1e-4);
        assert!((from_painted[1] - 0.5).abs() < 1e-4);

        let fallback = picker_modal_origin(gpui::Bounds::default(), viewport);
        assert!((fallback[0] - 0.5).abs() < 1e-4);
        assert!(fallback[1] > 0.35 && fallback[1] < 0.65);
    }
}
