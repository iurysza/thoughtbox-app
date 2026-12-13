//! Editor typography, layout, and mark metrics sourced directly from the original
//! Thought Box stylesheets (`web/styles/base.css`, `web/styles/editor.css`, `web/styles/lab.css`).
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
pub const SCROLL_FADE_STEPS: usize = 16;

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

/// Alternative underline vertical position ratios inside line height.
pub const ALT_UNDERLINE_HEADING_Y_FACTOR: f32 = 0.92;
pub const ALT_UNDERLINE_BODY_Y_FACTOR: f32 = 0.80;

/// `web/styles/editor.css:444-445` — `#editor [data-ghost] { opacity: 0.11; }`.
pub const GHOST_OPACITY: f32 = 0.11;

/// `web/styles/lab.css:442-462` — `#editor [data-trim] { opacity: 0.22; }` and
/// `#editor [data-mark] { text-decoration: underline 1.5px var(--lab); }`.
pub const LAB_TRIM_OPACITY: f32 = 0.22;
pub const LAB_UNDERLINE_THICKNESS_PX: f32 = 1.5;

/// `web/styles/editor.css:57-114` & `web/src/editor/selection-paint.ts:152-225, 334-351` —
/// custom selection frame, rail, and pill metrics.
pub const SELECTION_FRAME_RADIUS_PX: f32 = 10.0; // editor.css:59
pub const SELECTION_FRAME_PAD_X_PX: f32 = 14.0; // selection-paint.ts:334
pub const SELECTION_FRAME_PAD_Y_PX: f32 = 7.0; // selection-paint.ts:335
pub const SELECTION_RAIL_WIDTH_PX: f32 = 2.5; // editor.css:76
pub const SELECTION_PILL_PAD_X_PX: f32 = 3.0; // selection-paint.ts:152, 169
pub const SELECTION_PILL_SINGLE_PAD_Y_PX: f32 = 1.5; // selection-paint.ts:153
pub const SELECTION_PILL_RADIUS_PX: f32 = 5.0; // editor.css:106, selection-paint.ts:163
pub const SELECTION_PILL_MULTILINE_RADIUS_PX: f32 = 4.0; // editor.css:112, selection-paint.ts:170

/// Caret vertical height relative to font size (~25pt at 24px body; OPEN-QUESTIONS-ANSWERED §2).
pub const CARET_HEIGHT_RATIO: f32 = 1.22;
