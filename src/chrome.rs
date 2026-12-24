//! Native GPUI UI chrome and theme constants matching Thoughtbox (`~/dev/oss/thoughtbox-app`).
//!
//! Layout coordinates, typography, SVG vector paths, and dark/light theme palettes
//! follow `web/styles/base.css`, `web/styles/chrome.css`, `web/index.html`,
//! Theme palette and chrome styling for Thoughtbox.

pub use crate::chrome_fx::{
    ChromeControl, LinkedInEvent, LinkedInGag, TooltipState, WordCountCache,
    count_document_and_selection, format_vim_badge, link_tooltip_view, tooltip_view,
};
use crate::chrome_icons::{
    paint_alternates_icon, paint_lens_aperture_icon, paint_linkedin_icon, paint_overflow_icon,
    paint_review_icon, paint_share_icon, paint_shortcuts_icon,
};
use crate::state::{LabPhase, RightDrawer};
use gpui::{
    Div, Font, FontFallbacks, FontWeight, Hsla, SharedString, Styled, canvas, div, prelude::*, px,
    relative, rgb, rgba,
};

// ---------------------------------------------------------------------------
// Typography & layout geometry constants (logical pixels)
// ---------------------------------------------------------------------------

pub const MONO_FONT: &str = "Paper Mono";
pub const HAND_FONT: &str = "Caveat";

/// Shared macOS symbol fallback chain for editor runs, inline code spans, and UI keycaps.
///
/// `Paper Mono` ships crisp native glyphs for all six macOS modifier/return symbols
/// (`⌥`, `⇧`, `⌘`, `↵`, `↩`, `⌃`) plus editing/arrow symbols, followed by `.AppleSystemUIFont`
/// (SF Pro), so switching the editor to Geist Mono, Geist, Newsreader, New York, or Charter
/// never drops back to chunky Lucida Grande or Menlo symbol glyphs.
pub fn symbol_font_fallbacks() -> FontFallbacks {
    static FALLBACKS: std::sync::OnceLock<FontFallbacks> = std::sync::OnceLock::new();
    FALLBACKS
        .get_or_init(|| {
            FontFallbacks::from_fonts(vec![
                MONO_FONT.to_string(),
                crate::design::keycap::UI_FONT.to_string(),
            ])
        })
        .clone()
}

/// Builds a GPUI [`Font`] for `family` carrying [`symbol_font_fallbacks`].
pub fn font_with_symbol_fallbacks(family: impl Into<SharedString>) -> Font {
    Font {
        family: family.into(),
        fallbacks: Some(symbol_font_fallbacks()),
        ..Default::default()
    }
}

pub const REF_WINDOW_WIDTH: f32 = 1548.0;
pub const REF_WINDOW_HEIGHT: f32 = 976.0;
pub const TITLEBAR_HEIGHT: f32 = 28.0;

pub const GUTTER_WIDTH: f32 = 44.0;

pub const WORDCOUNT_LEFT: f32 = 16.0;
pub const WORDCOUNT_TOP: f32 = TITLEBAR_HEIGHT + 20.0;
pub const WORDCOUNT_FONT_SIZE: f32 = 10.72;
pub const WORDCOUNT_LINE_HEIGHT: f32 = 16.0;

pub const SHORTCUTS_RIGHT: f32 = 22.0;
pub const SHORTCUTS_TOP: f32 = TITLEBAR_HEIGHT + 23.0;

pub const SHARE_LEFT: f32 = 21.0;
pub const LINKEDIN_DEFAULT_CENTER_X: f32 = 66.0;
pub const LINKEDIN_DEFAULT_UP: f32 = 32.0;
pub const BOTTOM_LEFT_OFFSET: f32 = 22.0;

pub const LAB_CENTER_OFFSET_X: f32 = -32.0;
pub const LAB_BOTTOM: f32 = 14.0;
pub const LAB_WIDTH: f32 = 64.0;
pub const LAB_HEIGHT: f32 = 24.0;
pub const LENS_PILL_LABEL: &str = "Lens";

pub const ALTERNATES_CENTER_OFFSET_X: f32 = 44.0;
pub const ALTERNATES_BOTTOM: f32 = 17.0;

pub const REVIEW_RIGHT: f32 = 60.0;
pub const OVERFLOW_RIGHT: f32 = 22.0;
pub const BOTTOM_RIGHT_OFFSET: f32 = 23.0;

pub const ICON_SQUARE_SIZE: f32 = 20.0;
pub const ICON_WIDE_WIDTH: f32 = 26.0;
pub const ICON_WIDE_HEIGHT: f32 = 18.0;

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

pub const THOUGHTBOX_DARK: ThemePalette = ThemePalette {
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

pub const PANEL_GLASS_ALPHA: f32 = 0.84;

/// Converts a 24-bit `0xRRGGBB` color to normalized `[r, g, b]` in `0.0..=1.0`.
pub fn rgb_f32(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
    ]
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

    /// Frosted-glass tint for the Alternatives / Overflow / Review sidebars (`--panel-glass`).
    /// Paired with native Metal `paint_backdrop_blur` (`blur(24px) saturate(1.25)`), keeping
    /// sidebar text crisp and legible whether window translucency is ON or OFF.
    pub fn panel_glass_hsla(&self, translucent: bool, strength: f32) -> Hsla {
        let alpha = if translucent {
            self.translucent_ground_alpha(strength).clamp(0.72, 0.86)
        } else {
            PANEL_GLASS_ALPHA
        };
        hsla_hex_alpha(self.panel, alpha)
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

    pub fn lab_hsla(&self) -> Hsla {
        hsla_hex(self.lab)
    }

    pub fn lab_label_hsla(&self) -> Hsla {
        hsla_hex(self.lab_label)
    }

    pub fn review_hsla(&self) -> Hsla {
        hsla_hex(self.review)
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
            Self::VisualLine => "VISUAL LINE",
        }
    }

    pub const fn is_accent(self) -> bool {
        matches!(self, Self::Normal | Self::Visual | Self::VisualLine)
    }
}

/// Full visual state of the Thoughtbox window chrome overlay.
#[derive(Clone, Debug, PartialEq)]
pub struct ChromeState {
    pub dark: bool,
    pub translucent: bool,
    pub read: bool,
    pub words: usize,
    pub chars: Option<usize>,
    pub selection_active: bool,
    pub alternates_on: bool,
    pub share_active: bool,
    pub right_drawer: RightDrawer,
    pub overflow_has_content: bool,
    pub lab: LabPhase,
    pub lab_menu_active: bool,
    pub review_open_count: usize,
    pub vim_mode: Option<VimModeLabel>,
    pub vim_pending: String,
    pub hovered: Option<ChromeControl>,
    pub ui_scale: f32,
}

/// Formats the word/character counter text matching `web/src/features/readmode.ts`.
pub fn format_wordcount_selection(words: usize, chars: Option<usize>, selected: bool) -> String {
    let w_unit = if words == 1 { "word" } else { "words" };
    let suffix = if selected { " selected" } else { "" };
    match chars {
        Some(c) => {
            let c_unit = if c == 1 { "char" } else { "chars" };
            format!("{words} {w_unit} {c} {c_unit}{suffix}")
        }
        None => format!("{words} {w_unit}{suffix}"),
    }
}

/// Visibility alpha (`0.0..=1.0`) for the top-right Shortcuts icon (`⌨`) as a right-hand
/// sidebar (`Review` / `Overflow`) slides across it from the right edge.
///
/// Reaches `0.0` as soon as the sidebar edge crosses the icon so translucent frosted glass
/// never bleeds or double-ghosts `⌨` through the drawer.
pub fn shortcuts_visibility_alpha(right_drawer_visible_width: f32) -> f32 {
    if !right_drawer_visible_width.is_finite() || right_drawer_visible_width <= SHORTCUTS_RIGHT {
        return 1.0;
    }
    let covered_end = SHORTCUTS_RIGHT + ICON_WIDE_WIDTH;
    if right_drawer_visible_width >= covered_end {
        return 0.0;
    }
    1.0 - (right_drawer_visible_width - SHORTCUTS_RIGHT) / ICON_WIDE_WIDTH
}

/// Renders ONLY the top-right Shortcuts icon (`⌨`), mounted behind right sidebars (`Layer 0.5`)
/// so opening Review or Overflow cleanly covers it without pushing editor prose left.
pub fn shortcuts_layer(state: &ChromeState, palette: &ThemePalette, opacity: f32) -> Option<Div> {
    if state.read || !opacity.is_finite() || opacity <= 0.001 {
        return None;
    }
    let base = if state.hovered == Some(ChromeControl::Shortcuts) {
        palette.lit_icon_hsla()
    } else {
        palette.dim_icon_hsla()
    };
    Some(
        div()
            .absolute()
            .inset_0()
            .child(shortcuts_button(base.opacity(opacity.clamp(0.0, 1.0)))),
    )
}

/// Renders the full Thoughtbox chrome overlay using an explicit [`ThemePalette`].
pub fn chrome_with_palette(state: &ChromeState, palette: &ThemePalette) -> Div {
    let scale = if state.ui_scale.is_finite() && state.ui_scale > 0.0 {
        state.ui_scale
    } else {
        1.0
    };

    let wordcount_hovered = !state.read && state.hovered == Some(ChromeControl::WordCount);
    let mut root = div().absolute().inset_0().child(wordcount_el(
        palette,
        state.words,
        state.chars,
        state.selection_active,
        wordcount_hovered,
        scale,
    ));

    if state.read {
        return root;
    }

    if let Some(mode) = state.vim_mode {
        root = root.child(vim_mode_el(palette, mode, &state.vim_pending, scale));
    }

    let dim_icon = palette.dim_icon_hsla();
    let lit_icon = palette.lit_icon_hsla();
    let accent = palette.accent_hsla();

    let review_active = state.right_drawer == RightDrawer::Review;
    let overflow_active = state.right_drawer == RightDrawer::Overflow;

    let icon_color = |ctl: ChromeControl, active: bool| -> Hsla {
        if active {
            accent
        } else if state.hovered == Some(ctl) {
            lit_icon
        } else {
            dim_icon
        }
    };

    let share_color = icon_color(ChromeControl::Share, state.share_active);
    let alternates_color = if state.alternates_on {
        if state.hovered == Some(ChromeControl::Alternates) {
            hsla_hex(mix_hex(palette.accent, palette.text, 0.18))
        } else {
            accent
        }
    } else if state.hovered == Some(ChromeControl::Alternates) {
        lit_icon
    } else {
        dim_icon
    };
    let lab_pill_style = resolve_lab_pill_style(
        palette,
        &state.lab,
        state.lab_menu_active,
        state.hovered == Some(ChromeControl::Lab),
        state.translucent,
    );
    let review_color = if review_active {
        palette.review_hsla()
    } else if state.review_open_count > 0 || state.hovered == Some(ChromeControl::Review) {
        lit_icon
    } else {
        dim_icon
    };
    let overflow_color = icon_color(ChromeControl::Overflow, overflow_active);
    let overflow_pane_fill = overflow_active.then(|| hsla_hex_alpha(palette.accent, 0.26));
    let overflow_dot_visible = !overflow_active && state.overflow_has_content;

    root.child(share_button(share_color))
        .child(lab_button(lab_pill_style))
        .child(alternates_button(alternates_color, state.alternates_on))
        .child(review_button(
            review_color,
            palette,
            state.review_open_count,
        ))
        .child(overflow_button(
            overflow_color,
            overflow_pane_fill,
            overflow_dot_visible,
            palette,
        ))
}

/// Renders the Runaway LinkedIn gag toolbar icon (`web/index.html:130-136`, `chrome.css:140-146`).
pub fn linkedin_button(left: f32, bottom: f32, color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(left))
        .bottom(px(bottom))
        .w(px(ICON_SQUARE_SIZE))
        .h(px(ICON_SQUARE_SIZE))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_linkedin_icon(bounds, color, window),
            )
            .size_full(),
        )
}

// ---------------------------------------------------------------------------
// Individual chrome controls
// ---------------------------------------------------------------------------

fn wordcount_el(
    palette: &ThemePalette,
    words: usize,
    chars: Option<usize>,
    selected: bool,
    hovered: bool,
    scale: f32,
) -> Div {
    let color = if hovered {
        palette.faint_lit_hsla()
    } else if !palette.dark {
        // Light theme CoreText glyph thinning reduces perceived contrast of `#faint` (`14-light-theme.png`).
        hsla_hex(mix_hex(palette.faint, palette.text, 0.06))
    } else {
        palette.faint_hsla()
    };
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
        .text_color(color)
        .whitespace_nowrap()
        .child(format_wordcount_selection(words, chars, selected))
}

fn vim_mode_el(palette: &ThemePalette, mode: VimModeLabel, pending: &str, scale: f32) -> Div {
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
        .child(format_vim_badge(mode, pending))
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct LabPillStyle {
    bg: Hsla,
    border: Hsla,
    glyph: Hsla,
    glyph_halo: Option<Hsla>,
    label: Hsla,
}

fn resolve_lab_pill_style(
    palette: &ThemePalette,
    phase: &LabPhase,
    menu_active: bool,
    hovered: bool,
    translucent: bool,
) -> LabPillStyle {
    let base_alpha = if translucent { 0.76 } else { 0.88 };
    let active_alpha = if translucent { 0.86 } else { 0.94 };
    let accent = palette.accent_hsla();
    let lab_err = palette.lab_hsla();

    match phase {
        LabPhase::Reading { .. } => LabPillStyle {
            bg: hsla_hex_alpha(mix_hex(palette.panel, palette.accent, 0.16), active_alpha),
            border: hsla_hex_alpha(palette.accent, 0.85),
            glyph: accent,
            glyph_halo: Some(hsla_hex_alpha(palette.accent, 0.24)),
            label: palette.text_hsla(),
        },
        LabPhase::Proposal(_) | LabPhase::Walking { .. } => LabPillStyle {
            bg: hsla_hex_alpha(mix_hex(palette.panel, palette.accent, 0.16), active_alpha),
            border: hsla_hex_alpha(palette.accent, 0.82),
            glyph: accent,
            glyph_halo: None,
            label: palette.text_hsla(),
        },
        LabPhase::Failed { .. } => LabPillStyle {
            bg: hsla_hex_alpha(mix_hex(palette.panel, palette.lab, 0.14), active_alpha),
            border: hsla_hex_alpha(palette.lab, 0.78),
            glyph: lab_err,
            glyph_halo: None,
            label: lab_err,
        },
        LabPhase::Closed if menu_active => LabPillStyle {
            bg: hsla_hex_alpha(mix_hex(palette.panel, palette.accent, 0.14), active_alpha),
            border: hsla_hex_alpha(palette.accent, 0.76),
            glyph: accent,
            glyph_halo: None,
            label: accent,
        },
        LabPhase::Closed if hovered => LabPillStyle {
            bg: hsla_hex_alpha(mix_hex(palette.panel, palette.accent, 0.08), active_alpha),
            border: hsla_hex_alpha(palette.accent, 0.52),
            glyph: accent,
            glyph_halo: None,
            label: accent,
        },
        LabPhase::Closed => LabPillStyle {
            bg: hsla_hex_alpha(palette.panel, base_alpha),
            border: hsla_hex_alpha(palette.edge, 0.92),
            glyph: palette.dim_icon_hsla(),
            glyph_halo: None,
            label: palette.lab_label_hsla(),
        },
    }
}

fn lab_button(style: LabPillStyle) -> Div {
    let glyph_color = style.glyph;
    let aperture = div().w(px(12.0)).h(px(12.0)).flex_shrink_0().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| paint_lens_aperture_icon(bounds, glyph_color, window),
        )
        .size_full(),
    );
    let glyph_el = if let Some(halo) = style.glyph_halo {
        div()
            .w(px(14.0))
            .h(px(14.0))
            .rounded_full()
            .bg(halo)
            .flex()
            .items_center()
            .justify_center()
            .child(aperture)
    } else {
        aperture
    };

    div()
        .absolute()
        .left(relative(0.5))
        .ml(px(LAB_CENTER_OFFSET_X))
        .bottom(px(LAB_BOTTOM))
        .w(px(LAB_WIDTH))
        .h(px(LAB_HEIGHT))
        .pl(px(8.0))
        .pr(px(10.0))
        .rounded(px(12.0))
        .bg(style.bg)
        .border_1()
        .border_color(style.border)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.5))
        .child(glyph_el)
        .child(
            div()
                .font_family(MONO_FONT)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(11.0))
                .line_height(px(12.0))
                .text_color(style.label)
                .whitespace_nowrap()
                .child(LENS_PILL_LABEL),
        )
}

fn alternates_button(color: Hsla, active: bool) -> Div {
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
                move |bounds, _, window, _| paint_alternates_icon(bounds, color, active, window),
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
                .right(px(-2.5))
                .top(px(-5.5))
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

fn overflow_button(
    color: Hsla,
    active_pane_fill: Option<Hsla>,
    show_content_dot: bool,
    palette: &ThemePalette,
) -> Div {
    let mut btn = div()
        .absolute()
        .right(px(OVERFLOW_RIGHT))
        .bottom(px(BOTTOM_RIGHT_OFFSET))
        .w(px(ICON_WIDE_WIDTH))
        .h(px(ICON_WIDE_HEIGHT))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_overflow_icon(bounds, color, active_pane_fill, window)
                },
            )
            .size_full(),
        );

    if show_content_dot {
        btn = btn.child(
            div()
                .absolute()
                .right(px(2.5))
                .top(px(-1.0))
                .w(px(4.5))
                .h(px(4.5))
                .rounded_full()
                .bg(palette.accent_hsla()),
        );
    }

    btn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_match_original_themes() {
        let dark = palette_from_theme(crate::prefs::theme_by_id("thoughtbox"));
        let light = palette_from_theme(crate::prefs::theme_by_id("thoughtbox-light"));

        assert_eq!(dark.bg, 0x050a1c);
        assert_eq!(dark.text, 0xf5d1c0);
        assert_eq!(dark.accent, 0x817cd4);
        assert_eq!(dark.faint, 0x26293c);
        assert_eq!(dark.dim_icon, 0x635b62);

        assert_eq!(light.bg, 0xf6f1ea);
        assert_eq!(light.text, 0x2a2438);
        assert_eq!(light.accent, 0x5a54c4);
        assert_eq!(light.edge, mix_hex(0xf6f1ea, 0x2a2438, 0.12));
        assert_eq!(light.dim_icon, mix_hex(0xf6f1ea, 0x2a2438, 0.46));
        assert_eq!(light.dim_text, mix_hex(0xf6f1ea, 0x2a2438, 0.62));
        assert_eq!(light.faint, mix_hex(0xf6f1ea, 0x2a2438, 0.14));
        assert_eq!(light.faint_lit, mix_hex(0xf6f1ea, 0x2a2438, 0.34));
        assert_eq!(light.tip, mix_hex(0xf6f1ea, 0x2a2438, 0.36));
        assert_eq!(light.lab_label, mix_hex(0xf6f1ea, 0x2a2438, 0.62));
        assert_eq!(light.lab_dash, mix_hex(0xf6f1ea, 0x2a2438, 0.38));
        assert_eq!(light.paragraph_bar, mix_hex(0xf6f1ea, 0xb0683f, 0.6));
        assert_eq!(light.ring, mix_hex(0xf6f1ea, 0x2a2438, 0.42));
    }

    #[test]
    fn wordcount_formatting_matches_readmode_ts() {
        assert_eq!(format_wordcount_selection(0, None, false), "0 words");
        assert_eq!(format_wordcount_selection(1, None, false), "1 word");
        assert_eq!(format_wordcount_selection(175, None, false), "175 words");
        assert_eq!(
            format_wordcount_selection(175, Some(901), false),
            "175 words 901 chars"
        );
        assert_eq!(
            format_wordcount_selection(31, Some(197), true),
            "31 words 197 chars selected"
        );
    }

    #[test]
    fn toolbar_constructs_div_for_all_modes() {
        let dark = palette_from_theme(crate::prefs::theme_by_id("thoughtbox"));
        let light = palette_from_theme(crate::prefs::theme_by_id("thoughtbox-light"));
        for (p, read) in [
            (&dark, true),
            (&dark, false),
            (&light, true),
            (&light, false),
        ] {
            let st = ChromeState {
                dark: p.dark,
                translucent: false,
                read,
                words: 175,
                chars: Some(901),
                selection_active: false,
                alternates_on: true,
                share_active: false,
                right_drawer: RightDrawer::None,
                overflow_has_content: false,
                lab: LabPhase::Closed,
                lab_menu_active: false,
                review_open_count: 0,
                vim_mode: None,
                vim_pending: String::new(),
                hovered: None,
                ui_scale: 1.0,
            };
            let _: Div = chrome_with_palette(&st, p);
        }
    }

    #[test]
    fn translucent_ground_alpha_preserves_readability() {
        let dark = palette_from_theme(crate::prefs::theme_by_id("thoughtbox"));
        let light = palette_from_theme(crate::prefs::theme_by_id("thoughtbox-light"));
        assert_eq!(dark.translucent_ground_alpha(0.0), 1.0);
        assert_eq!(light.translucent_ground_alpha(0.0), 1.0);
        let d50 = dark.translucent_ground_alpha(50.0);
        let d100 = dark.translucent_ground_alpha(100.0);
        assert!(d50 > d100 && d100 >= 0.5 && d50 < 1.0);
        assert_eq!(dark.bg_hsla_translucent(false, 50.0).a, 1.0);
        assert!(dark.bg_hsla_translucent(true, 50.0).a < 1.0);
        assert_eq!(dark.translucent_ground_alpha(f32::NAN), 1.0);
    }

    #[test]
    fn lens_pill_style_is_neutral_when_idle_and_illuminates_when_scanning() {
        let dark = palette_from_theme(crate::prefs::theme_by_id("thoughtbox"));
        let light = palette_from_theme(crate::prefs::theme_by_id("thoughtbox-light"));
        for palette in [&dark, &light] {
            let idle = resolve_lab_pill_style(palette, &LabPhase::Closed, false, false, false);
            let hovered = resolve_lab_pill_style(palette, &LabPhase::Closed, false, true, false);
            let menu = resolve_lab_pill_style(palette, &LabPhase::Closed, true, false, false);
            let reading = resolve_lab_pill_style(
                palette,
                &LabPhase::Reading {
                    kind: crate::lab::LabKind::Typos,
                    scope: None,
                },
                false,
                false,
                false,
            );
            let failed = resolve_lab_pill_style(
                palette,
                &LabPhase::Failed {
                    kind: crate::lab::LabKind::Typos,
                    reason: "offline".into(),
                },
                false,
                false,
                false,
            );
            let translucent_idle =
                resolve_lab_pill_style(palette, &LabPhase::Closed, false, false, true);

            // Idle Lens pill uses a neutral aperture glyph (zero crimson alert dot).
            assert_eq!(idle.glyph, palette.dim_icon_hsla());
            assert_ne!(idle.glyph, palette.lab_hsla());
            assert_eq!(idle.label, palette.lab_label_hsla());
            assert!(idle.glyph_halo.is_none());

            // Hover & open menu illuminate with theme accent.
            assert_eq!(hovered.glyph, palette.accent_hsla());
            assert_eq!(hovered.label, palette.accent_hsla());
            assert_eq!(menu.glyph, palette.accent_hsla());
            assert_eq!(menu.label, palette.accent_hsla());

            // Active scan illuminates aperture + halo + primary text contrast with accent.
            assert_eq!(reading.glyph, palette.accent_hsla());
            assert!(reading.glyph_halo.is_some());
            assert_eq!(reading.label, palette.text_hsla());

            // Only actual failure uses crimson error tone.
            assert_eq!(failed.glyph, palette.lab_hsla());
            assert_eq!(failed.label, palette.lab_hsla());
            assert!(translucent_idle.bg.a < idle.bg.a);
        }
        assert_eq!(LENS_PILL_LABEL, "Lens");
    }

    #[test]
    fn shortcuts_visibility_alpha_hides_behind_right_drawer() {
        assert_eq!(shortcuts_visibility_alpha(0.0), 1.0);
        assert_eq!(shortcuts_visibility_alpha(SHORTCUTS_RIGHT), 1.0);
        let mid = shortcuts_visibility_alpha(SHORTCUTS_RIGHT + ICON_WIDE_WIDTH * 0.5);
        assert!((mid - 0.5).abs() < 1e-4);
        assert_eq!(
            shortcuts_visibility_alpha(SHORTCUTS_RIGHT + ICON_WIDE_WIDTH),
            0.0
        );
        assert_eq!(shortcuts_visibility_alpha(340.0), 0.0);
    }
}
