//! Unified GPU top & bottom vertical scroll fade-out for all sidebar drawers
//! (`Overflow`, `Alternatives`, and `Review`).
//!
//! Matches original CSS scroll masks (`web/styles/panels.css:76-89, 324-337`,
//! `web/styles/review.css:183-196`) via GPUI's dual-source Metal `paint_vertical_fade`
//! shader (`gpui_apple/src/shaders.metal:1391-1434`), blending smoothly into the exact
//! frosted-glass surface painted by `frosted_panel_backdrop` so opaque dark, opaque light,
//! and translucent frosted-glass themes all dissolve cleanly with zero seam or opaque bar.

use gpui::{Bounds, Hsla, IntoElement, Pixels, Rgba, ScrollHandle, Styled, canvas};

use crate::chrome::ThemePalette;

/// Top smooth fade band height (logical px at `ui_scale = 1.0`).
pub(crate) const TOP_FADE_PX: f32 = 32.0;
/// Bottom smooth fade band height (logical px at `ui_scale = 1.0`, slightly deeper than top
/// to match `panels.css` / `review.css` and dissolve overflowing lines with zero hard cut).
pub(crate) const BOTTOM_FADE_PX: f32 = 38.0;
/// Solid cap at the top clip edge so Retina subpixel glyphs never peek through at `y = 0`.
pub(crate) const TOP_SOLID_PX: f32 = 2.0;
/// Solid cap at the bottom clip edge so descenders never clip hard at `y = bottom`.
pub(crate) const BOTTOM_SOLID_PX: f32 = 3.0;
/// Scroll / remaining-overflow distance (logical px) over which each edge fade ramps `0 -> 1`.
pub(crate) const RAMP_PX: f32 = 16.0;
/// Ignore subpixel layout rounding noise when deciding whether content actually overflows.
const OVERFLOW_EPSILON_PX: f32 = 0.5;
/// Maximum share of viewport height each edge fade may occupy on very short windows.
const MAX_BAND_FRACTION: f32 = 0.28;

/// Computed top/bottom solid and smoothstep-end band sizes (logical px) for `paint_vertical_fade`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SidebarFadeBands {
    pub top_solid: f32,
    pub top_end: f32,
    pub bottom_solid: f32,
    pub bottom_end: f32,
}

impl SidebarFadeBands {
    pub(crate) fn is_empty(self) -> bool {
        self.top_end <= 0.0 && self.bottom_end <= 0.0
    }
}

/// Returns `(top_strength, bottom_strength)` in `0.0..=1.0` for a sidebar scroll container.
///
/// - Non-overflowing lists (`max_scroll <= 0.5`) return `(0.0, 0.0)` so short lists stay crisp.
/// - Overflowing lists at `scrolled_top = 0` return `(0.0, bottom_s)` with full bottom fade.
/// - Mid-scroll lists return `(top_s, bottom_s)` ramping linearly `0 -> 1` over [`RAMP_PX`].
/// - Lists scrolled to the bottom return `(top_s, 0.0)`.
pub(crate) fn fade_strengths(scrolled_top: f32, max_scroll: f32) -> (f32, f32) {
    if !max_scroll.is_finite() || max_scroll <= OVERFLOW_EPSILON_PX {
        return (0.0, 0.0);
    }
    let top = if scrolled_top.is_finite() {
        scrolled_top.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let remaining = (max_scroll - top).max(0.0);
    let top_s = (top / RAMP_PX).clamp(0.0, 1.0);
    let bottom_s = (remaining / RAMP_PX).clamp(0.0, 1.0);
    (top_s, bottom_s)
}

/// Computes top and bottom `paint_vertical_fade` bands in logical pixels.
///
/// Scaling the band height by strength keeps `fade = 1.0` right at the clip boundary for any
/// active scroll offset (preventing half-clipped glyphs during the ramp) while smoothly growing
/// the feather from `0px` to full band height over the first [`RAMP_PX`] pixels of overflow.
pub(crate) fn compute_fade_bands(
    scrolled_top: f32,
    max_scroll: f32,
    viewport_h: f32,
    scale: f32,
) -> SidebarFadeBands {
    if !viewport_h.is_finite() || viewport_h <= 2.0 {
        return SidebarFadeBands::default();
    }
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let (top_s, bottom_s) = fade_strengths(scrolled_top, max_scroll);
    let max_band = (viewport_h * MAX_BAND_FRACTION).floor().max(8.0);

    let (top_solid, top_end) = if top_s > 0.004 {
        let end = (TOP_FADE_PX * scale * top_s).min(max_band);
        let solid = (TOP_SOLID_PX * scale * top_s).min(end);
        (solid, end)
    } else {
        (0.0, 0.0)
    };

    let (bottom_solid, bottom_end) = if bottom_s > 0.004 {
        let end = (BOTTOM_FADE_PX * scale * bottom_s).min(max_band);
        let solid = (BOTTOM_SOLID_PX * scale * bottom_s).min(end);
        (solid, end)
    } else {
        (0.0, 0.0)
    };

    SidebarFadeBands {
        top_solid,
        top_end,
        bottom_solid,
        bottom_end,
    }
}

/// Computes the exact composited frosted-glass surface `Hsla` painted by `frosted_panel_backdrop`
/// over the window ground (`backdrop_blur_fragment`: `saturate(PANEL_SATURATION)` + Porter-Duff
/// source-over of `panel_glass`). Passing this to `Window::paint_vertical_fade` preserves exact
/// premultiplied RGB and alpha in both opaque and translucent windows with zero seam.
pub(crate) fn sidebar_fade_surface(
    palette: &ThemePalette,
    translucent: bool,
    strength: f32,
) -> Hsla {
    if !crate::platform::MACOS {
        // The backdrop there is this colour, opaque.
        return palette.panel_glass_hsla(translucent, strength).alpha(1.0);
    }
    let bg_rgba: Rgba = palette.bg_hsla_translucent(translucent, strength).into();
    let tint_rgba: Rgba = palette.panel_glass_hsla(translucent, strength).into();

    let luma = 0.2126 * bg_rgba.r + 0.7152 * bg_rgba.g + 0.0722 * bg_rgba.b;
    let sat = |c: f32| (luma + (c - luma) * super::PANEL_SATURATION).clamp(0.0, 1.0);
    let bg_premul_r = sat(bg_rgba.r) * bg_rgba.a;
    let bg_premul_g = sat(bg_rgba.g) * bg_rgba.a;
    let bg_premul_b = sat(bg_rgba.b) * bg_rgba.a;

    let inv_tint = 1.0 - tint_rgba.a;
    let out_a = (tint_rgba.a + bg_rgba.a * inv_tint).clamp(0.0, 1.0);
    let out_r = (tint_rgba.r * tint_rgba.a + bg_premul_r * inv_tint).clamp(0.0, 1.0);
    let out_g = (tint_rgba.g * tint_rgba.a + bg_premul_g * inv_tint).clamp(0.0, 1.0);
    let out_b = (tint_rgba.b * tint_rgba.a + bg_premul_b * inv_tint).clamp(0.0, 1.0);

    let (r, g, b) = if out_a > 1e-4 {
        (out_r / out_a, out_g / out_a, out_b / out_a)
    } else {
        (0.0, 0.0, 0.0)
    };
    Rgba { r, g, b, a: out_a }.into()
}

/// Non-interactive (`pointer-events: none`) GPU scroll fade overlay for any sidebar scroll view.
///
/// Place as a sibling directly AFTER the `overflow_y_scroll().track_scroll(scroll)` container
/// and directly BEFORE the scrollbar so content fades cleanly underneath the scrollbar thumb.
pub(crate) fn sidebar_scroll_fade(
    scroll: &ScrollHandle,
    palette: ThemePalette,
    translucent: bool,
    translucent_strength: f32,
    scale: f32,
) -> impl IntoElement + use<> {
    let scroll = scroll.clone();
    let surface = sidebar_fade_surface(&palette, translucent, translucent_strength);
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, w, _| {
            let area = scroll.bounds();
            let viewport = if f32::from(area.size.height) > 2.0 && f32::from(area.size.width) > 2.0
            {
                area
            } else {
                bounds
            };
            let view_h = f32::from(viewport.size.height);
            let scrolled_top = (-f32::from(scroll.offset().y)).max(0.0);
            let max_scroll = f32::from(scroll.max_offset().y).max(0.0);
            let bands = compute_fade_bands(scrolled_top, max_scroll, view_h, scale);
            if bands.is_empty() {
                return;
            }
            let bands = crate::gpu_fx::FadeBands {
                top: (bands.top_solid, bands.top_end),
                bottom: (bands.bottom_solid, bands.bottom_end),
            };
            crate::gpu_fx::vertical_fade(w, viewport, surface, bands);
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::palette_from_theme;
    use crate::prefs::{DEFAULT_TRANSLUCENCY, theme_by_id};

    #[test]
    fn fade_strengths_cover_short_top_mid_bottom_and_partial_ramps() {
        // Short non-overflowing list: both fades off.
        assert_eq!(fade_strengths(0.0, 0.0), (0.0, 0.0));
        // Subpixel rounding noise stays crisp.
        assert_eq!(fade_strengths(0.0, 0.4), (0.0, 0.0));

        // Long list at scroll=0: top crisp, bottom full fade.
        assert_eq!(fade_strengths(0.0, 200.0), (0.0, 1.0));

        // Partial top ramp at half RAMP_PX.
        let (top_half, bottom_full) = fade_strengths(RAMP_PX * 0.5, 200.0);
        assert!((top_half - 0.5).abs() < 1e-5);
        assert_eq!(bottom_full, 1.0);

        // Mid-scroll: both fades fully active.
        assert_eq!(fade_strengths(100.0, 200.0), (1.0, 1.0));

        // Partial bottom ramp when approaching the end.
        let (top_full, bottom_half) = fade_strengths(200.0 - RAMP_PX * 0.5, 200.0);
        assert_eq!(top_full, 1.0);
        assert!((bottom_half - 0.5).abs() < 1e-5);

        // Scrolled all the way to the bottom: top full, bottom off.
        assert_eq!(fade_strengths(200.0, 200.0), (1.0, 0.0));
        // Overscroll past max clamps cleanly.
        assert_eq!(fade_strengths(240.0, 200.0), (1.0, 0.0));

        // Barely overflowing list (8px): top off, bottom ramps smoothly at 0.5.
        let (t_small, b_small) = fade_strengths(0.0, RAMP_PX * 0.5);
        assert_eq!(t_small, 0.0);
        assert!((b_small - 0.5).abs() < 1e-5);
    }

    #[test]
    fn compute_fade_bands_scales_and_clamps_cleanly() {
        // Short list produces empty bands.
        let short = compute_fade_bands(0.0, 0.0, 500.0, 1.0);
        assert!(short.is_empty());

        // Scroll=0 with overflow: only bottom band active at full height.
        let at_top = compute_fade_bands(0.0, 300.0, 500.0, 1.0);
        assert_eq!(at_top.top_solid, 0.0);
        assert_eq!(at_top.top_end, 0.0);
        assert_eq!(at_top.bottom_solid, BOTTOM_SOLID_PX);
        assert_eq!(at_top.bottom_end, BOTTOM_FADE_PX);

        // Mid-scroll at 1.25x ui_scale: both bands scaled proportionally.
        let mid = compute_fade_bands(100.0, 300.0, 600.0, 1.25);
        assert!((mid.top_solid - TOP_SOLID_PX * 1.25).abs() < 1e-4);
        assert!((mid.top_end - TOP_FADE_PX * 1.25).abs() < 1e-4);
        assert!((mid.bottom_solid - BOTTOM_SOLID_PX * 1.25).abs() < 1e-4);
        assert!((mid.bottom_end - BOTTOM_FADE_PX * 1.25).abs() < 1e-4);

        // Scrolled to bottom: only top band active.
        let at_bottom = compute_fade_bands(300.0, 300.0, 500.0, 1.0);
        assert_eq!(at_bottom.top_end, TOP_FADE_PX);
        assert_eq!(at_bottom.bottom_end, 0.0);
        assert_eq!(at_bottom.bottom_solid, 0.0);

        // Very short viewport clamps bands so middle remains readable.
        let tiny = compute_fade_bands(100.0, 300.0, 60.0, 1.0);
        assert!(tiny.top_end <= 60.0 * MAX_BAND_FRACTION);
        assert!(tiny.bottom_end <= 60.0 * MAX_BAND_FRACTION);
    }

    #[test]
    fn sidebar_fade_surface_matches_opaque_and_translucent_frosted_glass() {
        for id in ["thoughtbox", "thoughtbox-light"] {
            let palette = palette_from_theme(theme_by_id(id));

            // Opaque mode must remain fully opaque (a == 1.0).
            let opaque: Rgba = sidebar_fade_surface(&palette, false, DEFAULT_TRANSLUCENCY).into();
            assert!(
                (opaque.a - 1.0).abs() < 1e-4,
                "{id}: opaque surface alpha must be 1.0, got {}",
                opaque.a
            );

            // Translucent mode preserves the exact frosted backdrop alpha (strictly < 1.0).
            let glass: Rgba = sidebar_fade_surface(&palette, true, DEFAULT_TRANSLUCENCY).into();
            let bg_a = palette.bg_hsla_translucent(true, DEFAULT_TRANSLUCENCY).a;
            let tint_a = palette.panel_glass_hsla(true, DEFAULT_TRANSLUCENCY).a;
            let expected_a = tint_a + bg_a * (1.0 - tint_a);
            assert!(
                glass.a < 0.995 && (glass.a - expected_a).abs() < 1e-3,
                "{id}: translucent surface alpha {} must match frosted glass {}",
                glass.a,
                expected_a
            );
        }
    }
}
