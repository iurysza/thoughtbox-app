//! Editor typography, layout, and mark metrics sourced directly from the original
//! Thoughtbox stylesheets (`web/styles/base.css`, `web/styles/editor.css`, `web/styles/lab.css`).
//!
//! Every constant cites its exact CSS source line so layout and visual parity never drift
//! into ad-hoc magic numbers.

/// `web/styles/editor.css:37` — `#page { padding: calc(18vh + 0.85px) 0 45vh; }`.
pub const PAGE_TOP_PAD_VH: f32 = 0.18;
pub const PAGE_TOP_PAD_OFFSET_PX: f32 = 0.85;
pub const PAGE_TOP_PAD_MIN_PX: f32 = 80.0;
pub const PAGE_BOTTOM_PAD_VH: f32 = 0.45;
pub const PAGE_BOTTOM_PAD_MIN_PX: f32 = 160.0;

/// `web/styles/editor.css:10-18` — `#scroll` top/bottom mask fade bands.
pub const SCROLL_FADE_SOLID_PX: f32 = 53.0;
pub const SCROLL_FADE_END_PX: f32 = 96.0;

/// `web/styles/editor.css:300-320` — heading font-size scales, line-height multipliers,
/// and negative CSS letter-spacing in `em`.
pub const fn heading_metrics(level: u8) -> (f32, f32, f32) {
    match level {
        1 => (1.5, 1.32, -0.025), // editor.css:300-304
        2 => (1.25, 1.38, -0.02), // editor.css:305-309
        3 => (1.1, 1.45, -0.012), // editor.css:310-314
        0 => (1.0, 1.0, 0.0),     // body text uses prefs.line_height() (base.css:164)
        _ => (1.02, 1.55, -0.02), // editor.css:298, 315-320
    }
}

/// `web/styles/editor.css:347-442` — block indentation & rich block element metrics.
pub const QUOTE_INDENT_PX: f32 = 20.0; // editor.css:395 `padding: 2px 14px 2px 20px`
pub const QUOTE_RIGHT_PAD_PX: f32 = 14.0; // editor.css:395
pub const QUOTE_RAIL_WIDTH_PX: f32 = 2.5; // editor.css:397 `border-left: 2.5px`
pub const UL_INDENT_EM: f32 = 1.55; // editor.css:413
pub const OL_INDENT_EM: f32 = 1.95; // editor.css:427
pub const TASK_INDENT_EM: f32 = 1.65;
pub const CODE_INDENT_PX: f32 = 18.0; // editor.css:364 `padding: 2px 18px`
pub const CODE_BLOCK_FONT_SCALE: f32 = 0.88; // editor.css:361 `font-size: 0.88em`
pub const CODE_BLOCK_LINE_HEIGHT: f32 = 1.65; // editor.css:362 `line-height: 1.65`
pub const CODE_BLOCK_PAD_Y_PX: f32 = 12.0; // editor.css:373, 380
pub const CODE_BLOCK_RADIUS_PX: f32 = 9.0; // editor.css:375-383

/// `web/styles/base.css:129-136` — rich formatting opacity tokens.
pub const CODE_BG_ALPHA: f32 = 0.065;
pub const CODE_EDGE_ALPHA: f32 = 0.11;
pub const CODE_BLOCK_BG_ALPHA: f32 = 0.045;
pub const CODE_BLOCK_EDGE_ALPHA: f32 = 0.10;
pub const QUOTE_RAIL_ALPHA: f32 = 0.52;
pub const QUOTE_BG_ALPHA: f32 = 0.035;
pub const QUOTE_TEXT_ALPHA: f32 = 0.80;
pub const LIST_MARKER_ALPHA: f32 = 0.72;
pub const TASK_CHECKED_TEXT_ALPHA: f32 = 0.48;
pub const TASK_UNCHECKED_BORDER_ALPHA: f32 = 0.36;

/// `web/styles/editor.css:444-445` — `#editor [data-ghost] { opacity: 0.11; }`.
pub const GHOST_OPACITY: f32 = 0.11;

/// `web/styles/lab.css:442-462` — `#editor [data-trim] { opacity: 0.22; }` and
/// `#editor [data-mark] { text-decoration: underline 1.5px var(--lab); }`.
pub const LAB_TRIM_OPACITY: f32 = 0.22;
pub const LAB_UNDERLINE_THICKNESS_PX: f32 = 1.5;

/// Custom selection frame, rail, and pill metrics.
///
/// The blockwise frame uses a calmer middle-ground padding (`10px` × `5px`, `6px` radius)
/// closer to inline pills (`3px`, `4–5px` radius) so transitions between inline pills and
/// blockwise frames stay gentle while keeping `HoverTint::Paragraph` and active-line bands
/// aligned on the same horizontal grid.
pub const SELECTION_FRAME_RADIUS_PX: f32 = 6.0;
pub const SELECTION_FRAME_PAD_X_PX: f32 = 10.0;
pub const SELECTION_FRAME_PAD_Y_PX: f32 = 5.0;
pub const SELECTION_RAIL_WIDTH_PX: f32 = 2.5; // editor.css:76
pub const SELECTION_PILL_PAD_X_PX: f32 = 3.0; // selection-paint.ts:152, 169
pub const SELECTION_PILL_SINGLE_PAD_Y_PX: f32 = 1.5; // selection-paint.ts:153
pub const SELECTION_PILL_RADIUS_PX: f32 = 5.0; // editor.css:106, selection-paint.ts:163
pub const SELECTION_PILL_MULTILINE_RADIUS_PX: f32 = 4.0; // editor.css:112, selection-paint.ts:170

/// Caret vertical height relative to font size (~25pt at 24px body; OPEN-QUESTIONS-ANSWERED §2).
pub const CARET_HEIGHT_RATIO: f32 = 1.22;

/// Exact window ground color passed to `Window::paint_vertical_fade` so both opaque and
/// translucent windows dissolve editor content cleanly into the exact background premultiplied
/// color without a seam or opaque bar.
pub fn scroll_fade_background(
    palette: &crate::chrome::ThemePalette,
    translucent: bool,
    strength: f32,
) -> gpui::Hsla {
    palette.bg_hsla_translucent(translucent, strength)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::palette_from_theme;
    use crate::prefs::{DEFAULT_TRANSLUCENCY, theme_by_id};

    /// Mirrors `vertical_fade_fragment` in `gpui_apple/src/shaders.metal`.
    fn vertical_fade_weight(
        y: f32,
        height: f32,
        top_solid: f32,
        top_end: f32,
        bottom_solid: f32,
        bottom_end: f32,
    ) -> f32 {
        fn smoothstep(t: f32) -> f32 {
            let x = t.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        }
        let top_dist = y;
        let bot_dist = height - y;

        let top_fade = if top_end > 0.0 && top_dist < top_end {
            if top_dist <= top_solid || top_end <= top_solid {
                1.0
            } else {
                1.0 - smoothstep((top_dist - top_solid) / (top_end - top_solid))
            }
        } else {
            0.0
        };

        let bot_fade = if bottom_end > 0.0 && bot_dist < bottom_end {
            if bot_dist <= bottom_solid || bottom_end <= bottom_solid {
                1.0
            } else {
                1.0 - smoothstep((bot_dist - bottom_solid) / (bottom_end - bottom_solid))
            }
        } else {
            0.0
        };

        top_fade.max(bot_fade)
    }

    /// Mirrors dual-source Metal blend: `out = bg_premul * fade + dst * (1 - fade)`.
    fn blend_premul_fade(dst: [f32; 4], bg_premul: [f32; 4], fade: f32) -> [f32; 4] {
        let inv = 1.0 - fade;
        [
            bg_premul[0] * fade + dst[0] * inv,
            bg_premul[1] * fade + dst[1] * inv,
            bg_premul[2] * fade + dst[2] * inv,
            bg_premul[3] * fade + dst[3] * inv,
        ]
    }

    #[test]
    fn vertical_fade_weight_matches_top_middle_and_bottom_bands() {
        let h = 760.0;
        let s = SCROLL_FADE_SOLID_PX;
        let e = SCROLL_FADE_END_PX;

        // Top solid band (0..=53px): 100% faded.
        assert_eq!(vertical_fade_weight(0.0, h, s, e, s, e), 1.0);
        assert_eq!(vertical_fade_weight(25.0, h, s, e, s, e), 1.0);
        assert_eq!(vertical_fade_weight(s, h, s, e, s, e), 1.0);

        // Top smoothstep ramp (53..96px): monotonic 1 -> 0, exact 0.5 at midpoint.
        let top_mid = vertical_fade_weight((s + e) * 0.5, h, s, e, s, e);
        assert!((top_mid - 0.5).abs() < 1e-6, "top_mid={top_mid}");
        assert!(vertical_fade_weight(60.0, h, s, e, s, e) > top_mid);
        assert!(vertical_fade_weight(88.0, h, s, e, s, e) < top_mid);

        // Clear middle (96..H-96): 0% fade.
        assert_eq!(vertical_fade_weight(e, h, s, e, s, e), 0.0);
        assert_eq!(vertical_fade_weight(h * 0.5, h, s, e, s, e), 0.0);
        assert_eq!(vertical_fade_weight(h - e, h, s, e, s, e), 0.0);

        // Bottom smoothstep ramp (H-96..H-53): monotonic 0 -> 1, exact 0.5 at midpoint.
        let bot_mid = vertical_fade_weight(h - (s + e) * 0.5, h, s, e, s, e);
        assert!((bot_mid - 0.5).abs() < 1e-6, "bot_mid={bot_mid}");
        assert!(vertical_fade_weight(h - 88.0, h, s, e, s, e) < bot_mid);
        assert!(vertical_fade_weight(h - 60.0, h, s, e, s, e) > bot_mid);

        // Bottom solid band (H-53..=H): 100% faded.
        assert_eq!(vertical_fade_weight(h - s, h, s, e, s, e), 1.0);
        assert_eq!(vertical_fade_weight(h - 10.0, h, s, e, s, e), 1.0);
        assert_eq!(vertical_fade_weight(h, h, s, e, s, e), 1.0);

        // Tiny viewport where bands overlap stays cleanly in [0, 1].
        for y in 0..=120 {
            let w = vertical_fade_weight(y as f32, 120.0, s, e, s, e);
            assert!((0.0..=1.0).contains(&w));
        }
    }

    #[test]
    fn premul_fade_preserves_translucent_ground_and_matches_css_mask() {
        let bg_rgb = [0.08_f32, 0.11, 0.19];
        let bg_a = 0.78_f32;
        let bg_premul = [bg_rgb[0] * bg_a, bg_rgb[1] * bg_a, bg_rgb[2] * bg_a, bg_a];

        // Empty background: zero seam and exact bg_alpha at every fade weight.
        for step in 0..=10 {
            let fade = step as f32 / 10.0;
            let out = blend_premul_fade(bg_premul, bg_premul, fade);
            for c in 0..4 {
                assert!((out[c] - bg_premul[c]).abs() < 1e-6);
            }
        }

        // Foreground glyph composited over translucent ground, then faded by `fade`:
        // must equal compositing the glyph at `glyph_a * (1 - fade)` over `bg_premul` (CSS mask-image).
        let text_rgb = [0.95_f32, 0.90, 0.84];
        let glyph_a = 0.85_f32;
        let dst = [
            text_rgb[0] * glyph_a + bg_premul[0] * (1.0 - glyph_a),
            text_rgb[1] * glyph_a + bg_premul[1] * (1.0 - glyph_a),
            text_rgb[2] * glyph_a + bg_premul[2] * (1.0 - glyph_a),
            glyph_a + bg_a * (1.0 - glyph_a),
        ];

        for fade in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
            let out = blend_premul_fade(dst, bg_premul, fade);
            let masked_a = glyph_a * (1.0 - fade);
            let expected = [
                text_rgb[0] * masked_a + bg_premul[0] * (1.0 - masked_a),
                text_rgb[1] * masked_a + bg_premul[1] * (1.0 - masked_a),
                text_rgb[2] * masked_a + bg_premul[2] * (1.0 - masked_a),
                masked_a + bg_a * (1.0 - masked_a),
            ];
            for c in 0..4 {
                assert!(
                    (out[c] - expected[c]).abs() < 1e-6,
                    "fade={fade} ch={c} out={} expected={}",
                    out[c],
                    expected[c]
                );
            }
        }
    }

    #[test]
    fn scroll_fade_background_passes_exact_window_ground_alpha() {
        for theme_id in ["thoughtbox", "thoughtbox-light"] {
            let palette = palette_from_theme(theme_by_id(theme_id));
            let opaque = scroll_fade_background(&palette, false, DEFAULT_TRANSLUCENCY);
            assert_eq!(opaque, palette.bg_hsla());
            assert_eq!(opaque.a, 1.0);

            for strength in [0.0_f32, DEFAULT_TRANSLUCENCY, 100.0] {
                let got = scroll_fade_background(&palette, true, strength);
                let expected = palette.bg_hsla_translucent(true, strength);
                assert_eq!(got, expected);
                if strength > 0.0 {
                    assert!(got.a < 1.0 && got.a >= 0.5);
                } else {
                    assert_eq!(got.a, 1.0);
                }
            }
        }
    }
}
