//! Typography and editor geometry choices shared by Prefs and the Settings controls.

pub const DEFAULT_FONT: &str = "IBM Plex Mono";
/// The curated list under Settings > Appearance > Font.
pub const FONTS: &[&str] = &[
    "IBM Plex Mono",
    "SF Mono",
    "New York",
    "Charter",
    "Iowan Old Style",
    "SF Pro",
    "Avenir Next",
];

pub const DEFAULT_FONT_SIZE: f32 = 20.0;
pub const SMALLEST_FONT_SIZE: f32 = 12.0;
pub const LARGEST_FONT_SIZE: f32 = 40.0;
pub const FONT_SIZE_STEP: f32 = 2.0;
const DEFAULT_LINE: f32 = 36.0;

/// Column width in px. `FULL_WIDTH` (0.0) fills the window inside the gutters.
pub const FULL_WIDTH: f32 = 0.0;
pub const DEFAULT_WIDTH: f32 = 780.0;
/// Narrow, Compact, Default, Wide, Wider, Full.
pub const WIDTHS: &[f32] = &[600.0, 680.0, 780.0, 920.0, 1120.0, FULL_WIDTH];
pub const WIDTH_LABELS: &[&str] = &[
    "Narrow (600 px)",
    "Compact (680 px)",
    "Default (780 px)",
    "Wide (920 px)",
    "Wider (1120 px)",
    "Full",
];

/// Small, Default, Large.
pub const UI_SCALES: &[f32] = &[0.88, 1.0, 1.18];
pub const UI_SCALE_LABELS: &[&str] = &["Small", "Default", "Large"];

/// Alternatives panel width in px: Default, Wide.
pub const SIDEBAR_WIDTHS: &[f32] = &[280.0, 364.0];
/// Review sidebar width paired with each `SIDEBAR_WIDTHS` entry.
pub const REVIEW_WIDTHS: &[f32] = &[330.0, 429.0];

pub const DEFAULT_TRANSLUCENCY: f32 = 50.0;

pub(super) fn snap(value: f32, choices: &[f32], fallback: f32) -> f32 {
    if !value.is_finite() {
        return fallback;
    }
    choices
        .iter()
        .copied()
        .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
        .unwrap_or(fallback)
}

pub(super) fn index_of(value: f32, choices: &[f32]) -> Option<usize> {
    choices.iter().position(|c| (c - value).abs() < 0.001)
}

/// textsize.ts `sizeFrom`: 2px steps from 20, clamped to 12..=40.
pub fn font_size_from(value: f32) -> f32 {
    if !value.is_finite() {
        return DEFAULT_FONT_SIZE;
    }
    let stepped =
        DEFAULT_FONT_SIZE + ((value - DEFAULT_FONT_SIZE) / FONT_SIZE_STEP).round() * FONT_SIZE_STEP;
    stepped.clamp(SMALLEST_FONT_SIZE, LARGEST_FONT_SIZE)
}

/// Line spacing for a text size, whole pixels (36 at 20px).
pub fn line_height_of(font_size: f32) -> f32 {
    (font_size_from(font_size) / DEFAULT_FONT_SIZE * DEFAULT_LINE).round()
}

/// font.ts `nameFrom`: trimmed, 1..=100 chars, no control characters, else the default.
pub fn font_from(name: &str) -> String {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > 100
        || name.chars().any(|c| (c as u32) <= 0x1f || c as u32 == 0x7f)
    {
        DEFAULT_FONT.to_string()
    } else {
        name.to_string()
    }
}
