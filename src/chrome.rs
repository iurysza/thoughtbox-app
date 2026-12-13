//! Native GPUI UI chrome and theme constants matching Thoughtbox (`~/dev/oss/thoughtbox-app`).
//!
//! Layout coordinates, typography, SVG vector paths, and dark/light theme palettes
//! follow `web/styles/base.css`, `web/styles/chrome.css`, `web/index.html`,
//! `web/themes/write-on.json`, `web/themes/write-on-light.json`, and `web/src/theme.ts`.

#![allow(dead_code)]

use gpui::{
    Bounds, Div, FontWeight, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point,
    StrokeOptions, Styled, Window, canvas, div, point, prelude::*, px, relative, rgb, rgba,
};

// ---------------------------------------------------------------------------
// Typography & layout geometry constants (logical pixels)
// ---------------------------------------------------------------------------

pub const MONO_FONT: &str = "IBM Plex Mono";
pub const HAND_FONT: &str = "Caveat";

pub const REF_WINDOW_WIDTH: f32 = 1548.0;
pub const REF_WINDOW_HEIGHT: f32 = 976.0;
pub const MIN_WINDOW_WIDTH: f32 = 720.0;
pub const MIN_WINDOW_HEIGHT: f32 = 480.0;
pub const TITLEBAR_HEIGHT: f32 = 28.0;

pub const COLUMN_WIDTH: f32 = 780.0;
pub const GUTTER_WIDTH: f32 = 44.0;
pub const BODY_FONT_SIZE: f32 = 20.0;
pub const BODY_LINE_HEIGHT: f32 = 36.0;
pub const SIDEBAR_WIDTH: f32 = 280.0;
pub const REVIEW_WIDTH: f32 = 330.0;

pub const WORDCOUNT_LEFT: f32 = 16.0;
pub const WORDCOUNT_TOP: f32 = TITLEBAR_HEIGHT + 20.0;
pub const WORDCOUNT_FONT_SIZE: f32 = 10.72;
pub const WORDCOUNT_LINE_HEIGHT: f32 = 16.0;

pub const SHORTCUTS_RIGHT: f32 = 22.0;
pub const SHORTCUTS_TOP: f32 = TITLEBAR_HEIGHT + 23.0;

pub const SAVE_LEFT: f32 = 21.0;
pub const OPEN_LEFT: f32 = 55.0;
pub const SHARE_LEFT: f32 = 91.0;
pub const BOTTOM_LEFT_OFFSET: f32 = 22.0;

pub const LAB_CENTER_OFFSET_X: f32 = -23.0;
pub const LAB_BOTTOM: f32 = 13.0;
pub const LAB_WIDTH: f32 = 46.0;
pub const LAB_HEIGHT: f32 = 26.0;

pub const ALTERNATES_CENTER_OFFSET_X: f32 = 37.0;
pub const ALTERNATES_BOTTOM: f32 = 17.0;

pub const REVIEW_RIGHT: f32 = 60.0;
pub const OVERFLOW_RIGHT: f32 = 22.0;
pub const BOTTOM_RIGHT_OFFSET: f32 = 23.0;

pub const ICON_SQUARE_SIZE: f32 = 20.0;
pub const ICON_WIDE_WIDTH: f32 = 26.0;
pub const ICON_WIDE_HEIGHT: f32 = 18.0;

const ICON_STROKE_WIDTH: f32 = 1.72;
const KAPPA: f32 = 0.552_284_8;

// ---------------------------------------------------------------------------
// Theme color constants (24-bit sRGB hex)
// ---------------------------------------------------------------------------

pub const BG_DARK: u32 = 0x050a1c;
pub const TEXT_DARK: u32 = 0xf5d1c0;
pub const ACCENT_DARK: u32 = 0x817cd4;
pub const SENTENCE_DOT_DARK: u32 = 0xc29abe;
pub const PARAGRAPH_DOT_DARK: u32 = 0xc88d6c;
pub const LAB_DARK: u32 = 0xc81042;
pub const PANEL_DARK: u32 = 0x0a0f1f;
pub const POPOVER_DARK: u32 = 0x121522;
pub const POPOVER_EDGE_DARK: u32 = 0x232735;
pub const EDGE_DARK: u32 = 0x1f2334;
pub const DIM_ICON_DARK: u32 = 0x635b62;
pub const DIM_TEXT_DARK: u32 = 0x857b82;
pub const FAINT_DARK: u32 = 0x26293c;
pub const FAINT_LIT_DARK: u32 = 0x575763;
pub const TIP_DARK: u32 = 0x5a5b6a;
pub const LAB_LABEL_DARK: u32 = 0x847c83;
pub const LAB_DASH_DARK: u32 = 0x605f69;
pub const HOVER_DARK: u32 = 0x98a8e2;
pub const PARAGRAPH_BAR_DARK: u32 = 0x805448;
pub const RING_DARK: u32 = 0x6c6879;
pub const REVIEW_DARK: u32 = 0xe8b356;
pub const REVIEW_INS_DARK: u32 = 0x74c68a;

pub const BG_LIGHT: u32 = 0xf6f1ea;
pub const TEXT_LIGHT: u32 = 0x2a2438;
pub const ACCENT_LIGHT: u32 = 0x5a54c4;
pub const SENTENCE_DOT_LIGHT: u32 = 0x8f4f88;
pub const PARAGRAPH_DOT_LIGHT: u32 = 0xb0683f;
pub const LAB_LIGHT: u32 = 0xc81042;
pub const PANEL_LIGHT: u32 = 0xefe9e0;
pub const POPOVER_LIGHT: u32 = 0xfbf8f3;
pub const POPOVER_EDGE_LIGHT: u32 = 0xddd5c9;
pub const EDGE_LIGHT: u32 = 0xded8d5;
pub const DIM_ICON_LIGHT: u32 = 0x989398;
pub const DIM_TEXT_LIGHT: u32 = 0x78727c;
pub const FAINT_LIGHT: u32 = 0xd9d4d1;
pub const FAINT_LIT_LIGHT: u32 = 0xb1abad;
pub const TIP_LIGHT: u32 = 0xada7aa;
pub const LAB_LABEL_LIGHT: u32 = 0x78727c;
pub const LAB_DASH_LIGHT: u32 = 0xa8a3a6;
pub const HOVER_LIGHT: u32 = 0x5a54c4;
pub const PARAGRAPH_BAR_LIGHT: u32 = 0xcc9f83;
pub const RING_LIGHT: u32 = 0xa09b9f;
pub const REVIEW_LIGHT: u32 = 0xb87210;
pub const REVIEW_INS_LIGHT: u32 = 0x268048;

/// Complete theme token set matching `web/src/theme.ts` and `web/styles/base.css`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemePalette {
    pub dark: bool,
    pub bg: u32,
    pub text: u32,
    pub accent: u32,
    pub sentence_dot: u32,
    pub paragraph_dot: u32,
    pub lab: u32,
    pub panel: u32,
    pub popover: u32,
    pub popover_edge: u32,
    pub edge: u32,
    pub dim_icon: u32,
    pub dim_text: u32,
    pub faint: u32,
    pub faint_lit: u32,
    pub tip: u32,
    pub lab_label: u32,
    pub lab_dash: u32,
    pub hover: u32,
    pub paragraph_bar: u32,
    pub ring: u32,
    pub review: u32,
    pub review_ins: u32,
}

pub const WRITE_ON_DARK: ThemePalette = ThemePalette {
    dark: true,
    bg: BG_DARK,
    text: TEXT_DARK,
    accent: ACCENT_DARK,
    sentence_dot: SENTENCE_DOT_DARK,
    paragraph_dot: PARAGRAPH_DOT_DARK,
    lab: LAB_DARK,
    panel: PANEL_DARK,
    popover: POPOVER_DARK,
    popover_edge: POPOVER_EDGE_DARK,
    edge: EDGE_DARK,
    dim_icon: DIM_ICON_DARK,
    dim_text: DIM_TEXT_DARK,
    faint: FAINT_DARK,
    faint_lit: FAINT_LIT_DARK,
    tip: TIP_DARK,
    lab_label: LAB_LABEL_DARK,
    lab_dash: LAB_DASH_DARK,
    hover: HOVER_DARK,
    paragraph_bar: PARAGRAPH_BAR_DARK,
    ring: RING_DARK,
    review: REVIEW_DARK,
    review_ins: REVIEW_INS_DARK,
};

pub const WRITE_ON_LIGHT: ThemePalette = ThemePalette {
    dark: false,
    bg: BG_LIGHT,
    text: TEXT_LIGHT,
    accent: ACCENT_LIGHT,
    sentence_dot: SENTENCE_DOT_LIGHT,
    paragraph_dot: PARAGRAPH_DOT_LIGHT,
    lab: LAB_LIGHT,
    panel: PANEL_LIGHT,
    popover: POPOVER_LIGHT,
    popover_edge: POPOVER_EDGE_LIGHT,
    edge: EDGE_LIGHT,
    dim_icon: DIM_ICON_LIGHT,
    dim_text: DIM_TEXT_LIGHT,
    faint: FAINT_LIGHT,
    faint_lit: FAINT_LIT_LIGHT,
    tip: TIP_LIGHT,
    lab_label: LAB_LABEL_LIGHT,
    lab_dash: LAB_DASH_LIGHT,
    hover: HOVER_LIGHT,
    paragraph_bar: PARAGRAPH_BAR_LIGHT,
    ring: RING_LIGHT,
    review: REVIEW_LIGHT,
    review_ins: REVIEW_INS_LIGHT,
};

/// Returns the Write On dark or light palette.
pub const fn theme(dark: bool) -> &'static ThemePalette {
    if dark {
        &WRITE_ON_DARK
    } else {
        &WRITE_ON_LIGHT
    }
}

/// Builds a [`ThemePalette`] from any of the 12 bundled themes in `prefs`.
pub fn palette_from_theme(t: &crate::prefs::Theme) -> ThemePalette {
    let c = t.colors();
    let dark = t.kind == crate::prefs::ThemeKind::Dark;
    ThemePalette {
        dark,
        bg: c.bg,
        text: c.text,
        accent: c.accent,
        sentence_dot: c.sentence_dot,
        paragraph_dot: c.paragraph_dot,
        lab: c.lab,
        panel: c.panel,
        popover: c.popover,
        popover_edge: c.popover_edge,
        edge: c.edge,
        dim_icon: c.dim_icon,
        dim_text: c.dim_text,
        faint: c.faint,
        faint_lit: c.faint_lit,
        tip: c.tip,
        lab_label: c.lab_label,
        lab_dash: c.lab_dash,
        hover: c.hover,
        paragraph_bar: c.paragraph_bar,
        ring: c.ring,
        review: if dark { REVIEW_DARK } else { REVIEW_LIGHT },
        review_ins: if dark {
            REVIEW_INS_DARK
        } else {
            REVIEW_INS_LIGHT
        },
    }
}

/// Converts a 24-bit `0xRRGGBB` color to opaque GPUI `Hsla`.
pub fn hsla_hex(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Converts a 24-bit `0xRRGGBB` color and `0.0..=1.0` alpha to GPUI `Hsla`.
pub fn hsla_hex_alpha(hex: u32, alpha: f32) -> Hsla {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgba((hex << 8) | a).into()
}

impl ThemePalette {
    pub fn bg_hsla(&self) -> Hsla {
        hsla_hex(self.bg)
    }

    /// Background color with WCAG-contrast-preserving translucency matching
    /// `web/src/theme.ts:groundAt`. When `translucent` is false, returns the
    /// opaque ground color; when true, `strength` in `0.0..=100.0` interpolates
    /// from solid (`1.0`) down to the thinnest readable alpha (`>= 0.5`).
    pub fn bg_hsla_translucent(&self, translucent: bool, strength: f32) -> Hsla {
        if !translucent {
            return self.bg_hsla();
        }
        hsla_hex_alpha(self.bg, self.translucent_ground_alpha(strength))
    }

    /// How solid the ground of a translucent window stays (`0.5..=1.0`) at
    /// `strength` in `0.0..=100.0`, keeping text at >= 4.5:1 WCAG contrast
    /// even over white (dark theme) or black (light theme).
    pub fn translucent_ground_alpha(&self, strength: f32) -> f32 {
        const READABLE: f32 = 4.5;
        const LEAST_GROUND: f32 = 0.5;

        let behind = if self.dark {
            [255.0_f32, 255.0, 255.0]
        } else {
            [0.0_f32, 0.0, 0.0]
        };
        let bg = rgb_channels(self.bg);
        let text = rgb_channels(self.text);
        let target = READABLE.min(wcag_contrast(text, bg));
        let readable = |alpha: f32| wcag_contrast(text, mix_rgb(behind, bg, alpha)) >= target;

        let mut thin = LEAST_GROUND;
        if !readable(thin) {
            let mut solid = 1.0_f32;
            for _ in 0..24 {
                let middle = (thin + solid) * 0.5;
                if readable(middle) {
                    solid = middle;
                } else {
                    thin = middle;
                }
            }
            thin = solid;
        }

        let share = if strength.is_finite() {
            strength.clamp(0.0, 100.0) / 100.0
        } else {
            0.0
        };
        ((1.0 - (1.0 - thin) * share) * 1000.0).round() / 1000.0
    }

    pub fn text_hsla(&self) -> Hsla {
        hsla_hex(self.text)
    }

    pub fn accent_hsla(&self) -> Hsla {
        hsla_hex(self.accent)
    }

    pub fn panel_hsla(&self) -> Hsla {
        hsla_hex(self.panel)
    }

    /// `--panel-glass`: `rgba(var(--panel-rgb), 0.84)`.
    pub fn panel_glass_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.panel, 0.84)
    }

    pub fn popover_hsla(&self) -> Hsla {
        hsla_hex(self.popover)
    }

    pub fn popover_edge_hsla(&self) -> Hsla {
        hsla_hex(self.popover_edge)
    }

    pub fn edge_hsla(&self) -> Hsla {
        hsla_hex(self.edge)
    }

    pub fn dim_icon_hsla(&self) -> Hsla {
        hsla_hex(self.dim_icon)
    }

    pub fn dim_text_hsla(&self) -> Hsla {
        hsla_hex(self.dim_text)
    }

    pub fn lit_icon_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.text, 0.56)
    }

    pub fn faint_hsla(&self) -> Hsla {
        hsla_hex(self.faint)
    }

    pub fn faint_lit_hsla(&self) -> Hsla {
        hsla_hex(self.faint_lit)
    }

    pub fn tip_hsla(&self) -> Hsla {
        hsla_hex(self.tip)
    }

    pub fn lab_hsla(&self) -> Hsla {
        hsla_hex(self.lab)
    }

    pub fn lab_label_hsla(&self) -> Hsla {
        hsla_hex(self.lab_label)
    }

    pub fn lab_dash_hsla(&self) -> Hsla {
        hsla_hex(self.lab_dash)
    }

    pub fn review_hsla(&self) -> Hsla {
        hsla_hex(self.review)
    }

    pub fn review_ins_hsla(&self) -> Hsla {
        hsla_hex(self.review_ins)
    }

    /// `--row-lit`: `rgba(var(--text-rgb), 0.09)`.
    pub fn row_lit_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.text, 0.09)
    }

    /// `--card-surface`: `rgba(var(--text-rgb), 0.035)`.
    pub fn card_surface_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.text, 0.035)
    }

    /// `--card-divider`: `rgba(var(--text-rgb), 0.08)`.
    pub fn card_divider_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.text, 0.08)
    }

    /// `--keycap-bg`: `rgba(var(--text-rgb), 0.06)`.
    pub fn keycap_bg_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.text, 0.06)
    }

    /// `--keycap-edge`: `rgba(var(--text-rgb), 0.15)`.
    pub fn keycap_edge_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.text, 0.15)
    }

    /// `--shadow-deep`: `rgba(0,0,0,0.45)` on dark themes, `0.16` on light.
    pub fn shadow_deep_hsla(&self) -> Hsla {
        hsla_hex_alpha(0x000000, if self.dark { 0.45 } else { 0.16 })
    }

    /// `--shadow`: `rgba(0,0,0,0.40)` on dark themes, `0.13` on light.
    pub fn shadow_hsla(&self) -> Hsla {
        hsla_hex_alpha(0x000000, if self.dark { 0.40 } else { 0.13 })
    }

    /// `--heading-color`: `color-mix(in srgb, var(--text) 82%, var(--accent) 18%)`.
    pub fn heading_hsla(&self) -> Hsla {
        hsla_hex(mix_hex(self.text, self.accent, 0.18))
    }

    /// `--selection`: `rgba(var(--accent-rgb), 0.28)`.
    pub fn selection_hsla(&self) -> Hsla {
        hsla_hex_alpha(self.accent, 0.28)
    }
}

fn rgb_channels(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xff) as f32,
        ((hex >> 8) & 0xff) as f32,
        (hex & 0xff) as f32,
    ]
}

fn mix_rgb(under: [f32; 3], over: [f32; 3], amount: f32) -> [f32; 3] {
    [
        under[0] + (over[0] - under[0]) * amount,
        under[1] + (over[1] - under[1]) * amount,
        under[2] + (over[2] - under[2]) * amount,
    ]
}

fn wcag_luminance(rgb: [f32; 3]) -> f32 {
    let lin = |part: f32| {
        let share = (part / 255.0).clamp(0.0, 1.0);
        if share <= 0.03928 {
            share / 12.92
        } else {
            ((share + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
}

fn wcag_contrast(one: [f32; 3], other: [f32; 3]) -> f32 {
    let first = wcag_luminance(one);
    let second = wcag_luminance(other);
    let light = first.max(second);
    let dark = first.min(second);
    (light + 0.05) / (dark + 0.05)
}

/// Linearly mixes two 24-bit sRGB colors matching `web/src/theme.ts:mix` + `Math.round`.
pub const fn mix_hex(under: u32, over: u32, amount: f32) -> u32 {
    let r0 = ((under >> 16) & 0xff) as f32;
    let g0 = ((under >> 8) & 0xff) as f32;
    let b0 = (under & 0xff) as f32;
    let r1 = ((over >> 16) & 0xff) as f32;
    let g1 = ((over >> 8) & 0xff) as f32;
    let b1 = (over & 0xff) as f32;

    let r = (r0 + (r1 - r0) * amount + 0.5) as u32;
    let g = (g0 + (g1 - g0) * amount + 0.5) as u32;
    let b = (b0 + (b1 - b0) * amount + 0.5) as u32;
    ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
}

// ---------------------------------------------------------------------------
// Chrome state & public GPUI builders
// ---------------------------------------------------------------------------

/// Vim mode indicator state shown below `#wordcount` when Vim mode is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimModeLabel {
    Insert,
    Normal,
    Visual,
    VisualLine,
}

impl VimModeLabel {
    pub const fn text(self) -> &'static str {
        match self {
            Self::Insert => "INSERT",
            Self::Normal => "NORMAL",
            Self::Visual => "VISUAL",
            Self::VisualLine => "V-LINE",
        }
    }

    pub const fn is_accent(self) -> bool {
        matches!(self, Self::Normal | Self::Visual | Self::VisualLine)
    }
}

/// Full visual state of the Thoughtbox window chrome overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromeState {
    pub dark: bool,
    pub read: bool,
    pub words: usize,
    pub chars: Option<usize>,
    pub alternates_on: bool,
    pub lab_open: bool,
    pub review_open: bool,
    pub review_open_count: usize,
    pub overflow_open: bool,
    pub vim_mode: Option<VimModeLabel>,
    pub ui_scale: f32,
}

impl ChromeState {
    pub const fn from_toolbar(dark: bool, read: bool, words: usize) -> Self {
        Self {
            dark,
            read,
            words,
            chars: None,
            alternates_on: true,
            lab_open: false,
            review_open: false,
            review_open_count: 0,
            overflow_open: false,
            vim_mode: None,
            ui_scale: 1.0,
        }
    }
}

/// Formats the word/character counter text matching `web/src/features/readmode.ts`.
pub fn format_wordcount(words: usize, chars: Option<usize>) -> String {
    let w_unit = if words == 1 { "word" } else { "words" };
    match chars {
        Some(c) => {
            let c_unit = if c == 1 { "char" } else { "chars" };
            format!("{words} {w_unit} {c} {c_unit}")
        }
        None => format!("{words} {w_unit}"),
    }
}

/// Renders the native GPUI UI chrome overlay matching the original Thoughtbox app.
///
/// In read mode (`read == true`), only the top-left word counter is shown.
/// In edit mode (`read == false`), all seven chrome controls appear at their
/// exact original corner and bottom-center positions.
pub fn toolbar(dark: bool, read: bool, words: usize) -> Div {
    chrome(&ChromeState::from_toolbar(dark, read, words))
}

/// Renders the full Thoughtbox chrome overlay for the given [`ChromeState`].
pub fn chrome(state: &ChromeState) -> Div {
    chrome_with_palette(state, theme(state.dark))
}

/// Renders the full Thoughtbox chrome overlay using an explicit [`ThemePalette`].
pub fn chrome_with_palette(state: &ChromeState, palette: &ThemePalette) -> Div {
    let scale = if state.ui_scale.is_finite() && state.ui_scale > 0.0 {
        state.ui_scale
    } else {
        1.0
    };

    let mut root =
        div()
            .absolute()
            .inset_0()
            .child(wordcount_el(palette, state.words, state.chars, scale));

    if state.read {
        return root;
    }

    if let Some(mode) = state.vim_mode {
        root = root.child(vim_mode_el(palette, mode, scale));
    }

    let dim_icon = palette.dim_icon_hsla();
    let accent = palette.accent_hsla();

    let alternates_color = if state.alternates_on {
        accent
    } else {
        dim_icon
    };
    let lab_label_color = if state.lab_open {
        accent
    } else {
        palette.lab_label_hsla()
    };
    let lab_dash_color = if state.lab_open {
        accent
    } else {
        palette.lab_dash_hsla()
    };
    let review_color = if state.review_open {
        palette.review_hsla()
    } else if state.review_open_count > 0 {
        palette.lit_icon_hsla()
    } else {
        dim_icon
    };
    let overflow_color = if state.overflow_open {
        accent
    } else {
        dim_icon
    };

    if !state.review_open && !state.overflow_open {
        root = root.child(shortcuts_button(dim_icon));
    }

    root.child(save_button(dim_icon))
        .child(open_button(dim_icon))
        .child(share_button(dim_icon))
        .child(lab_button(lab_label_color, lab_dash_color))
        .child(alternates_button(alternates_color))
        .child(review_button(
            review_color,
            palette,
            state.review_open_count,
        ))
        .child(overflow_button(overflow_color))
}

// ---------------------------------------------------------------------------
// Individual chrome controls
// ---------------------------------------------------------------------------

fn wordcount_el(palette: &ThemePalette, words: usize, chars: Option<usize>, scale: f32) -> Div {
    div()
        .absolute()
        .left(px(WORDCOUNT_LEFT))
        .top(px(WORDCOUNT_TOP))
        .pt(px(3.5))
        .pr(px(8.0))
        .pb(px(4.5))
        .pl(px(8.0))
        .font_family(MONO_FONT)
        .text_size(px(WORDCOUNT_FONT_SIZE * scale))
        .line_height(px(WORDCOUNT_LINE_HEIGHT * scale))
        .text_color(palette.faint_hsla())
        .whitespace_nowrap()
        .child(format_wordcount(words, chars))
}

fn vim_mode_el(palette: &ThemePalette, mode: VimModeLabel, scale: f32) -> Div {
    let color = if mode.is_accent() {
        palette.accent_hsla()
    } else {
        palette.faint_lit_hsla()
    };
    div()
        .absolute()
        .left(px(WORDCOUNT_LEFT))
        .top(px(TITLEBAR_HEIGHT + 22.0 + 20.0 * scale))
        .py(px(2.0))
        .px(px(8.0))
        .font_family(MONO_FONT)
        .text_size(px(WORDCOUNT_FONT_SIZE * scale))
        .line_height(px(WORDCOUNT_LINE_HEIGHT * scale))
        .text_color(color)
        .whitespace_nowrap()
        .child(mode.text())
}

fn shortcuts_button(color: Hsla) -> Div {
    div()
        .absolute()
        .right(px(SHORTCUTS_RIGHT))
        .top(px(SHORTCUTS_TOP))
        .w(px(ICON_WIDE_WIDTH))
        .h(px(ICON_WIDE_HEIGHT))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_shortcuts_icon(bounds, color, window),
            )
            .size_full(),
        )
}

fn save_button(color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(SAVE_LEFT))
        .bottom(px(BOTTOM_LEFT_OFFSET))
        .w(px(ICON_SQUARE_SIZE))
        .h(px(ICON_SQUARE_SIZE))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_save_icon(bounds, color, window),
            )
            .size_full(),
        )
}

fn open_button(color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(OPEN_LEFT))
        .bottom(px(BOTTOM_LEFT_OFFSET))
        .w(px(ICON_SQUARE_SIZE))
        .h(px(ICON_SQUARE_SIZE))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_open_icon(bounds, color, window),
            )
            .size_full(),
        )
}

fn share_button(color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(SHARE_LEFT))
        .bottom(px(BOTTOM_LEFT_OFFSET))
        .w(px(ICON_SQUARE_SIZE))
        .h(px(ICON_SQUARE_SIZE))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_share_icon(bounds, color, window),
            )
            .size_full(),
        )
}

fn lab_button(label_color: Hsla, dash_color: Hsla) -> Div {
    div()
        .absolute()
        .left(relative(0.5))
        .ml(px(LAB_CENTER_OFFSET_X))
        .bottom(px(LAB_BOTTOM))
        .w(px(LAB_WIDTH))
        .h(px(LAB_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_lab_border(bounds, dash_color, window),
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(1.74))
                .pt(px(0.5))
                .font_family(MONO_FONT)
                .text_size(px(10.0))
                .line_height(px(12.0))
                .text_color(label_color)
                .child("L")
                .child("A")
                .child("B"),
        )
}

fn alternates_button(color: Hsla) -> Div {
    div()
        .absolute()
        .left(relative(0.5))
        .ml(px(ALTERNATES_CENTER_OFFSET_X))
        .bottom(px(ALTERNATES_BOTTOM))
        .w(px(ICON_WIDE_WIDTH))
        .h(px(ICON_WIDE_HEIGHT))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_alternates_icon(bounds, color, window),
            )
            .size_full(),
        )
}

fn review_button(color: Hsla, palette: &ThemePalette, open_count: usize) -> Div {
    let mut btn = div()
        .absolute()
        .right(px(REVIEW_RIGHT))
        .bottom(px(BOTTOM_RIGHT_OFFSET))
        .w(px(ICON_WIDE_WIDTH))
        .h(px(ICON_WIDE_HEIGHT))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_review_icon(bounds, color, window),
            )
            .size_full(),
        );

    if open_count > 0 {
        btn = btn.child(
            div()
                .absolute()
                .right(px(-6.0))
                .top(px(-6.0))
                .min_w(px(14.0))
                .h(px(14.0))
                .px(px(3.5))
                .rounded(px(7.0))
                .bg(palette.review_hsla())
                .text_color(palette.bg_hsla())
                .font_family(MONO_FONT)
                .font_weight(FontWeight::BOLD)
                .text_size(px(8.5))
                .line_height(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .child(open_count.to_string()),
        );
    }

    btn
}

fn overflow_button(color: Hsla) -> Div {
    div()
        .absolute()
        .right(px(OVERFLOW_RIGHT))
        .bottom(px(BOTTOM_RIGHT_OFFSET))
        .w(px(ICON_WIDE_WIDTH))
        .h(px(ICON_WIDE_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_wide_frame(bounds, color, window),
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .font_family(MONO_FONT)
                .font_weight(FontWeight::BOLD)
                .text_size(px(10.0))
                .line_height(px(10.0))
                .text_color(color)
                .whitespace_nowrap()
                .child("XYZ"),
        )
}

// ---------------------------------------------------------------------------
// Native GPUI vector icon painters (exact SVG geometry from web/index.html)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ViewBox {
    origin: Point<Pixels>,
    min_x: f32,
    min_y: f32,
    scale_x: f32,
    scale_y: f32,
}

impl ViewBox {
    fn new(bounds: Bounds<Pixels>, min_x: f32, min_y: f32, w: f32, h: f32) -> Self {
        Self {
            origin: bounds.origin,
            min_x,
            min_y,
            scale_x: f32::from(bounds.size.width) / w,
            scale_y: f32::from(bounds.size.height) / h,
        }
    }

    fn pt(self, x: f32, y: f32) -> Point<Pixels> {
        point(
            self.origin.x + px((x - self.min_x) * self.scale_x),
            self.origin.y + px((y - self.min_y) * self.scale_y),
        )
    }

    fn stroke_width(self, width: f32) -> f32 {
        width * 0.5 * (self.scale_x + self.scale_y)
    }
}

fn round_stroke(width: f32) -> PathBuilder {
    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

fn paint_builder(pb: PathBuilder, color: Hsla, window: &mut Window) {
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn add_rounded_rect(pb: &mut PathBuilder, vb: ViewBox, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = r * KAPPA;

    pb.move_to(vb.pt(x + r, y));
    pb.line_to(vb.pt(x + w - r, y));
    pb.cubic_bezier_to(
        vb.pt(x + w, y + r),
        vb.pt(x + w - r + k, y),
        vb.pt(x + w, y + r - k),
    );
    pb.line_to(vb.pt(x + w, y + h - r));
    pb.cubic_bezier_to(
        vb.pt(x + w - r, y + h),
        vb.pt(x + w, y + h - r + k),
        vb.pt(x + w - r + k, y + h),
    );
    pb.line_to(vb.pt(x + r, y + h));
    pb.cubic_bezier_to(
        vb.pt(x, y + h - r),
        vb.pt(x + r - k, y + h),
        vb.pt(x, y + h - r + k),
    );
    pb.line_to(vb.pt(x, y + r));
    pb.cubic_bezier_to(vb.pt(x + r, y), vb.pt(x, y + r - k), vb.pt(x + r - k, y));
    pb.close();
}

fn add_circle(pb: &mut PathBuilder, vb: ViewBox, cx: f32, cy: f32, r: f32) {
    let k = r * KAPPA;
    pb.move_to(vb.pt(cx + r, cy));
    pb.cubic_bezier_to(
        vb.pt(cx, cy + r),
        vb.pt(cx + r, cy + k),
        vb.pt(cx + k, cy + r),
    );
    pb.cubic_bezier_to(
        vb.pt(cx - r, cy),
        vb.pt(cx - k, cy + r),
        vb.pt(cx - r, cy + k),
    );
    pb.cubic_bezier_to(
        vb.pt(cx, cy - r),
        vb.pt(cx - r, cy - k),
        vb.pt(cx - k, cy - r),
    );
    pb.cubic_bezier_to(
        vb.pt(cx + r, cy),
        vb.pt(cx + k, cy - r),
        vb.pt(cx + r, cy - k),
    );
    pb.close();
}

fn add_rect(pb: &mut PathBuilder, vb: ViewBox, x: f32, y: f32, w: f32, h: f32) {
    pb.move_to(vb.pt(x, y));
    pb.line_to(vb.pt(x + w, y));
    pb.line_to(vb.pt(x + w, y + h));
    pb.line_to(vb.pt(x, y + h));
    pb.close();
}

fn paint_wide_frame(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    let mut pb = round_stroke(vb.stroke_width(ICON_STROKE_WIDTH));
    add_rounded_rect(&mut pb, vb, -11.37, -7.59, 22.74, 15.18, 2.65);
    paint_builder(pb, color, window);
}

fn paint_shortcuts_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    paint_wide_frame(bounds, color, window);

    let mut solid = PathBuilder::fill();
    for (cx, cy) in [
        (-6.47, -3.0),
        (-2.8, -3.0),
        (0.87, -3.0),
        (4.53, -3.0),
        (-6.49, 0.49),
        (-2.79, 0.49),
        (0.86, 0.49),
        (3.73, 0.49),
        (6.52, 0.49),
    ] {
        add_circle(&mut solid, vb, cx, cy, 0.79);
    }
    add_rect(&mut solid, vb, -4.98, 3.25, 10.05, 1.73);
    paint_builder(solid, color, window);
}

fn paint_save_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -10.0, -10.0, 20.0, 20.0);
    let mut pb = round_stroke(vb.stroke_width(ICON_STROKE_WIDTH));

    pb.move_to(vb.pt(-7.58, -7.62));
    pb.line_to(vb.pt(3.53, -7.62));
    pb.line_to(vb.pt(7.58, -3.57));
    pb.line_to(vb.pt(7.58, 7.62));
    pb.line_to(vb.pt(-7.58, 7.62));
    pb.close();

    pb.move_to(vb.pt(-3.46, -7.62));
    pb.line_to(vb.pt(-3.46, -2.78));
    pb.line_to(vb.pt(2.73, -2.78));
    pb.line_to(vb.pt(2.73, -7.62));

    pb.move_to(vb.pt(-4.89, 7.62));
    pb.line_to(vb.pt(-4.89, 2.06));
    pb.line_to(vb.pt(4.88, 2.06));
    pb.line_to(vb.pt(4.88, 7.62));

    paint_builder(pb, color, window);
}

fn paint_open_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -10.5, -10.0, 20.0, 20.0);
    let mut pb = round_stroke(vb.stroke_width(ICON_STROKE_WIDTH));

    pb.move_to(vb.pt(-7.59, -7.62));
    pb.line_to(vb.pt(-1.96, -7.62));
    pb.line_to(vb.pt(0.79, -4.87));
    pb.line_to(vb.pt(7.57, -4.87));
    pb.line_to(vb.pt(7.57, 7.62));
    pb.line_to(vb.pt(-7.59, 7.62));
    pb.close();

    paint_builder(pb, color, window);
}

fn paint_share_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -10.0, -10.0, 20.0, 20.0);
    let mut pb = round_stroke(vb.stroke_width(ICON_STROKE_WIDTH));

    pb.move_to(vb.pt(0.0, 1.8));
    pb.line_to(vb.pt(0.0, -7.2));
    pb.move_to(vb.pt(-3.5, -3.7));
    pb.line_to(vb.pt(0.0, -7.2));
    pb.line_to(vb.pt(3.5, -3.7));

    let k = 1.6 * KAPPA;
    pb.move_to(vb.pt(-3.4, -1.6));
    pb.line_to(vb.pt(-5.6, -1.6));
    pb.cubic_bezier_to(vb.pt(-7.2, 0.0), vb.pt(-5.6 - k, -1.6), vb.pt(-7.2, -k));
    pb.line_to(vb.pt(-7.2, 5.6));
    pb.cubic_bezier_to(vb.pt(-5.6, 7.2), vb.pt(-7.2, 5.6 + k), vb.pt(-5.6 - k, 7.2));
    pb.line_to(vb.pt(5.6, 7.2));
    pb.cubic_bezier_to(vb.pt(7.2, 5.6), vb.pt(5.6 + k, 7.2), vb.pt(7.2, 5.6 + k));
    pb.line_to(vb.pt(7.2, 0.0));
    pb.cubic_bezier_to(vb.pt(5.6, -1.6), vb.pt(7.2, -k), vb.pt(5.6 + k, -1.6));
    pb.line_to(vb.pt(3.4, -1.6));

    paint_builder(pb, color, window);
}

fn paint_lab_border(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, 0.0, 0.0, 46.0, 26.0);
    let stroke_w = vb.stroke_width(1.0);
    let mut pb = PathBuilder::stroke(px(stroke_w))
        .with_style(PathStyle::Stroke(StrokeOptions {
            line_width: stroke_w,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Round,
            ..Default::default()
        }))
        .dash_array(&[px(vb.stroke_width(3.0)), px(vb.stroke_width(2.035))]);
    add_rounded_rect(&mut pb, vb, 0.9, 0.5, 44.4, 25.0, 4.6);
    paint_builder(pb, color, window);
}

fn paint_alternates_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);

    let mut rings = round_stroke(vb.stroke_width(1.75));
    add_circle(&mut rings, vb, -8.15, -4.15, 2.58);
    add_circle(&mut rings, vb, 8.15, -4.15, 2.58);
    paint_builder(rings, color, window);

    let mut center_dot = PathBuilder::fill();
    add_circle(&mut center_dot, vb, 0.0, -4.15, 3.43);
    paint_builder(center_dot, color, window);

    let mut baseline = round_stroke(vb.stroke_width(1.66));
    baseline.move_to(vb.pt(-11.37, 7.58));
    baseline.line_to(vb.pt(11.37, 7.58));
    paint_builder(baseline, color, window);
}

fn paint_review_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    paint_wide_frame(bounds, color, window);

    let mut lines = round_stroke(vb.stroke_width(ICON_STROKE_WIDTH));
    lines.move_to(vb.pt(-6.4, -2.1));
    lines.line_to(vb.pt(6.4, -2.1));
    lines.move_to(vb.pt(-6.4, 2.4));
    lines.line_to(vb.pt(2.4, 2.4));
    paint_builder(lines, color, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_match_original_themes() {
        assert_eq!(theme(true).bg, 0x050a1c);
        assert_eq!(theme(true).text, 0xf5d1c0);
        assert_eq!(theme(true).accent, 0x817cd4);
        assert_eq!(theme(true).faint, 0x26293c);
        assert_eq!(theme(true).dim_icon, 0x635b62);

        assert_eq!(theme(false).bg, 0xf6f1ea);
        assert_eq!(theme(false).text, 0x2a2438);
        assert_eq!(theme(false).accent, 0x5a54c4);
        assert_eq!(theme(false).edge, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.12));
        assert_eq!(theme(false).dim_icon, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.46));
        assert_eq!(theme(false).dim_text, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.62));
        assert_eq!(theme(false).faint, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.14));
        assert_eq!(theme(false).faint_lit, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.34));
        assert_eq!(theme(false).tip, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.36));
        assert_eq!(theme(false).lab_label, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.62));
        assert_eq!(theme(false).lab_dash, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.38));
        assert_eq!(
            theme(false).paragraph_bar,
            mix_hex(BG_LIGHT, PARAGRAPH_DOT_LIGHT, 0.6)
        );
        assert_eq!(theme(false).ring, mix_hex(BG_LIGHT, TEXT_LIGHT, 0.42));
    }

    #[test]
    fn wordcount_formatting_matches_readmode_ts() {
        assert_eq!(format_wordcount(0, None), "0 words");
        assert_eq!(format_wordcount(1, None), "1 word");
        assert_eq!(format_wordcount(175, None), "175 words");
        assert_eq!(format_wordcount(175, Some(901)), "175 words 901 chars");
        assert_eq!(format_wordcount(1, Some(1)), "1 word 1 char");
    }

    #[test]
    fn toolbar_constructs_div_for_all_modes() {
        let _dark_read: Div = toolbar(true, true, 175);
        let _dark_edit: Div = toolbar(true, false, 175);
        let _light_read: Div = toolbar(false, true, 43);
        let _light_edit: Div = toolbar(false, false, 43);
    }

    #[test]
    fn translucent_ground_alpha_preserves_readability() {
        let dark = theme(true);
        let light = theme(false);
        assert_eq!(dark.translucent_ground_alpha(0.0), 1.0);
        assert_eq!(light.translucent_ground_alpha(0.0), 1.0);
        let d50 = dark.translucent_ground_alpha(50.0);
        let d100 = dark.translucent_ground_alpha(100.0);
        assert!(d50 > d100 && d100 >= 0.5 && d50 < 1.0);
        assert_eq!(dark.bg_hsla_translucent(false, 50.0).a, 1.0);
        assert!(dark.bg_hsla_translucent(true, 50.0).a < 1.0);
        assert_eq!(dark.translucent_ground_alpha(f32::NAN), 1.0);
    }
}
