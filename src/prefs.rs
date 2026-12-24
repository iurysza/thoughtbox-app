//! Appearance and keyboard preferences: themes, fonts, text size and width, UI scale,
//! sidebar width, the toggles under Settings and the configurable shortcut table.
//!
//! Pure data and rules. No file or platform access: callers read and write the JSON.

use crate::platform::{MACOS, chord_name, copy};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Themes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeKind {
    Light,
    Dark,
}

/// One bundled theme, as in `web/themes/<id>.json`. Colors are `0xRRGGBB`.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ThemeKind,
    pub source: &'static str,
    pub license: &'static str,
    pub bg: u32,
    pub text: u32,
    pub accent: u32,
    pub sentence_dot: u32,
    pub paragraph_dot: u32,
    pub lab: u32,
    /// Optional colors the theme file gives; the rest are mixed from the six above.
    pub overrides: &'static [(&'static str, u32)],
}

/// Every color a theme resolves to, required and derived. `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeColors {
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
}

pub const DEFAULT_THEME: &str = "thoughtbox";
pub const DEFAULT_LIGHT_THEME: &str = "thoughtbox-light";

const MIT: &str = "MIT";

/// The bundled themes in the order the user guide lists them.
pub const THEMES: &[Theme] = &[
    Theme {
        id: "thoughtbox",
        name: "Thoughtbox",
        kind: ThemeKind::Dark,
        source: "Thoughtbox's own colors",
        license: MIT,
        bg: 0x050a1c,
        text: 0xf5d1c0,
        accent: 0x817cd4,
        sentence_dot: 0xc29abe,
        paragraph_dot: 0xc88d6c,
        lab: 0xc81042,
        overrides: &[
            ("panel", 0x0a0f1f),
            ("popover", 0x121522),
            ("popover-edge", 0x232735),
            ("edge", 0x1f2334),
            ("dim-icon", 0x635b62),
            ("dim-text", 0x857b82),
            ("faint", 0x26293c),
            ("faint-lit", 0x575763),
            ("tip", 0x5a5b6a),
            ("lab-label", 0x847c83),
            ("lab-dash", 0x605f69),
            ("hover", 0x98a8e2),
            ("paragraph-bar", 0x805448),
            ("ring", 0x6c6879),
        ],
    },
    Theme {
        id: "thoughtbox-light",
        name: "Thoughtbox Light",
        kind: ThemeKind::Light,
        source: "Thoughtbox's colors adapted for a light ground",
        license: MIT,
        bg: 0xf6f1ea,
        text: 0x2a2438,
        accent: 0x5a54c4,
        sentence_dot: 0x8f4f88,
        paragraph_dot: 0xb0683f,
        lab: 0xc81042,
        overrides: &[
            ("panel", 0xefe9e0),
            ("popover", 0xfbf8f3),
            ("popover-edge", 0xddd5c9),
        ],
    },
    Theme {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        kind: ThemeKind::Dark,
        source: "Catppuccin: https://github.com/catppuccin/palette (palette.json, Mocha)",
        license: MIT,
        bg: 0x1e1e2e,
        text: 0xcdd6f4,
        accent: 0xcba6f7,
        sentence_dot: 0xf5c2e7,
        paragraph_dot: 0xfab387,
        lab: 0xf38ba8,
        overrides: &[
            ("panel", 0x181825),
            ("popover", 0x313244),
            ("popover-edge", 0x45475a),
        ],
    },
    Theme {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        kind: ThemeKind::Light,
        source: "Catppuccin: https://github.com/catppuccin/palette (palette.json, Latte)",
        license: MIT,
        bg: 0xeff1f5,
        text: 0x4c4f69,
        accent: 0x1e66f5,
        sentence_dot: 0x8839ef,
        paragraph_dot: 0xe64553,
        lab: 0xd20f39,
        overrides: &[
            ("panel", 0xe6e9ef),
            ("popover", 0xdce0e8),
            ("popover-edge", 0xbcc0cc),
            ("dim-text", 0x5c5f77),
            ("lab-label", 0x5c5f77),
        ],
    },
    Theme {
        id: "gruvbox-dark",
        name: "Gruvbox Dark",
        kind: ThemeKind::Dark,
        source: "gruvbox, by Pavel Pertsev: https://github.com/morhetz/gruvbox (colors/gruvbox.vim)",
        license: MIT,
        bg: 0x282828,
        text: 0xebdbb2,
        accent: 0x83a598,
        sentence_dot: 0xd3869b,
        paragraph_dot: 0xfe8019,
        lab: 0xfb4934,
        overrides: &[
            ("panel", 0x32302f),
            ("popover", 0x3c3836),
            ("popover-edge", 0x504945),
        ],
    },
    Theme {
        id: "gruvbox-light",
        name: "Gruvbox Light",
        kind: ThemeKind::Light,
        source: "gruvbox, by Pavel Pertsev: https://github.com/morhetz/gruvbox (colors/gruvbox.vim)",
        license: MIT,
        bg: 0xfbf1c7,
        text: 0x3c3836,
        accent: 0x076678,
        sentence_dot: 0x8f3f71,
        paragraph_dot: 0xaf3a03,
        lab: 0x9d0006,
        overrides: &[
            ("panel", 0xf2e5bc),
            ("popover", 0xebdbb2),
            ("popover-edge", 0xd5c4a1),
            ("dim-text", 0x7c6f64),
        ],
    },
    Theme {
        id: "nord",
        name: "Nord",
        kind: ThemeKind::Dark,
        source: "Nord, by Sven Greb and contributors: https://github.com/nordtheme/nord (src/nord.css)",
        license: MIT,
        bg: 0x2e3440,
        text: 0xd8dee9,
        accent: 0x88c0d0,
        sentence_dot: 0xb48ead,
        paragraph_dot: 0xd08770,
        lab: 0xbf616a,
        overrides: &[("popover", 0x3b4252), ("popover-edge", 0x4c566a)],
    },
    Theme {
        id: "rose-pine",
        name: "Rosé Pine",
        kind: ThemeKind::Dark,
        source: "Rosé Pine: https://github.com/rose-pine/palette (palette.json, main)",
        license: MIT,
        bg: 0x191724,
        text: 0xe0def4,
        accent: 0xc4a7e7,
        sentence_dot: 0xebbcba,
        paragraph_dot: 0xf6c177,
        lab: 0xeb6f92,
        overrides: &[("panel", 0x1f1d2e), ("popover", 0x26233a)],
    },
    Theme {
        id: "solarized-dark",
        name: "Solarized Dark",
        kind: ThemeKind::Dark,
        source: "Solarized, by Ethan Schoonover: https://github.com/altercation/solarized (text is base2, a step brighter than the scheme's body text, to stay readable under a selection)",
        license: MIT,
        bg: 0x002b36,
        text: 0xeee8d5,
        accent: 0x268bd2,
        sentence_dot: 0x859900,
        paragraph_dot: 0xcb4b16,
        lab: 0xdc322f,
        overrides: &[("popover", 0x073642)],
    },
    Theme {
        id: "solarized-light",
        name: "Solarized Light",
        kind: ThemeKind::Light,
        source: "Solarized, by Ethan Schoonover: https://github.com/altercation/solarized (text is base02, a step darker than the scheme's body text, to stay readable under a selection)",
        license: MIT,
        bg: 0xfdf6e3,
        text: 0x073642,
        accent: 0x268bd2,
        sentence_dot: 0xd33682,
        paragraph_dot: 0xcb4b16,
        lab: 0xdc322f,
        overrides: &[("popover", 0xeee8d5)],
    },
    Theme {
        id: "tokyo-night",
        name: "Tokyo Night",
        kind: ThemeKind::Dark,
        source: "Tokyo Night, by enkia: https://github.com/tokyo-night/tokyo-night-vscode-theme (README)",
        license: MIT,
        bg: 0x1a1b26,
        text: 0xc0caf5,
        accent: 0x7aa2f7,
        sentence_dot: 0xbb9af7,
        paragraph_dot: 0xff9e64,
        lab: 0xf7768e,
        overrides: &[("popover", 0x24283b), ("popover-edge", 0x414868)],
    },
    Theme {
        id: "tokyo-night-light",
        name: "Tokyo Night Light",
        kind: ThemeKind::Light,
        source: "Tokyo Night, by enkia: https://github.com/tokyo-night/tokyo-night-vscode-theme (README, Tokyo Night Light)",
        license: MIT,
        bg: 0xe6e7ed,
        text: 0x343b58,
        accent: 0x2959aa,
        sentence_dot: 0x5a3e8e,
        paragraph_dot: 0x965027,
        lab: 0x8c4351,
        overrides: &[("dim-text", 0x6c6e75), ("lab-label", 0x6c6e75)],
    },
];

fn normalize_theme_id(id: &str) -> &str {
    match id {
        "write-on" => DEFAULT_THEME,
        "write-on-light" => DEFAULT_LIGHT_THEME,
        other => other,
    }
}

/// The theme with this id (accepting legacy aliases), or Thoughtbox when there is none.
pub fn theme_by_id(id: &str) -> &'static Theme {
    THEMES
        .iter()
        .find(|t| t.id == normalize_theme_id(id))
        .unwrap_or(&THEMES[0])
}

fn channels(c: u32) -> [f32; 3] {
    [
        ((c >> 16) & 0xff) as f32,
        ((c >> 8) & 0xff) as f32,
        (c & 0xff) as f32,
    ]
}

/// `under` with `amount` of `over` mixed in, rounded to whole channels (theme.ts `mix` + `hexOf`).
pub fn mix(under: u32, over: u32, amount: f32) -> u32 {
    let (u, o) = (channels(under), channels(over));
    let ch = |i: usize| (u[i] + (o[i] - u[i]) * amount).round().clamp(0.0, 255.0) as u32;
    (ch(0) << 16) | (ch(1) << 8) | ch(2)
}

/// `#rrggbb` or `#rgb` to `0xRRGGBB`.
pub fn parse_hex(hex: &str) -> Option<u32> {
    let s = hex.trim().strip_prefix('#')?;
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match s.len() {
        6 => u32::from_str_radix(s, 16).ok(),
        3 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            Some((r * 17) << 16 | (g * 17) << 8 | (b * 17))
        }
        _ => None,
    }
}

pub fn hex_of(c: u32) -> String {
    format!("#{:06x}", c & 0xff_ffff)
}

impl Theme {
    fn given(&self, name: &str) -> Option<u32> {
        self.overrides
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| *c)
    }

    /// All colors, deriving what the file leaves out as theme.ts `DERIVED` does.
    pub fn colors(&self) -> ThemeColors {
        let d = |name: &str, from: u32, amount: f32| {
            self.given(name)
                .unwrap_or_else(|| mix(self.bg, from, amount))
        };
        ThemeColors {
            bg: self.bg,
            text: self.text,
            accent: self.accent,
            sentence_dot: self.sentence_dot,
            paragraph_dot: self.paragraph_dot,
            lab: self.lab,
            panel: d("panel", self.text, 0.03),
            popover: d("popover", self.text, 0.07),
            popover_edge: d("popover-edge", self.text, 0.16),
            edge: d("edge", self.text, 0.12),
            dim_icon: d("dim-icon", self.text, 0.46),
            dim_text: d("dim-text", self.text, 0.62),
            faint: d("faint", self.text, 0.14),
            faint_lit: d("faint-lit", self.text, 0.34),
            tip: d("tip", self.text, 0.36),
            lab_label: d("lab-label", self.text, 0.62),
            lab_dash: d("lab-dash", self.text, 0.38),
            hover: d("hover", self.accent, 1.0),
            paragraph_bar: d("paragraph-bar", self.paragraph_dot, 0.6),
            ring: d("ring", self.text, 0.42),
        }
    }
}

/// How strongly overlays tint the ground (theme.ts `STRENGTH`).
pub mod strength {
    pub const SELECTION: f32 = 0.28;
    pub const WORD_LINE: f32 = 0.5;
    pub const SENTENCE_LINE: f32 = 0.45;
    pub const HOVER: f32 = 0.1;
    pub const LAB_WASH: f32 = 0.22;
    pub const BLOCK_CARET: f32 = 0.32;
    pub const GHOST: f32 = 0.11;
    pub const TRIM: f32 = 0.22;
    pub const ROW: f32 = 0.09;
}

/// Settings > Appearance > Theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    #[default]
    Dark,
    System,
}

mod scan;
mod sound;
mod typography;
pub use scan::*;
pub use sound::*;
pub use typography::*;
use typography::{index_of, snap};

fn default_true() -> bool {
    true
}

fn valid_theme_id(id: &str) -> bool {
    THEMES.iter().any(|t| t.id == normalize_theme_id(id))
}

// ---------------------------------------------------------------------------
// Prefs
// ---------------------------------------------------------------------------

/// Everything Settings keeps across launches. Serialize with `to_json` / `from_json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub font: String,
    pub font_size: f32,
    /// Column width in px; `FULL_WIDTH` (0.0) fills the window.
    pub width: f32,
    pub ui_scale: f32,
    /// Alternatives panel width in px; see `review_width` for the Review sidebar.
    pub sidebar_width: f32,
    /// The theme on screen, a `THEMES` id.
    pub theme: String,
    /// The pick for the light look.
    pub light_theme: String,
    /// The pick for the dark look.
    pub dark_theme: String,
    pub appearance: Appearance,
    /// Remembered Read Mode flag (`web/src/main.ts:49` `REMEMBERED = ['read', ...]`).
    /// Defaults to `true` on a fresh install (`web/src/state.ts:22`) and persists once toggled.
    pub read_mode: bool,
    pub vim_mode: bool,
    pub vim_wrapped_lines: bool,
    pub translucent: bool,
    /// 0..=100, how much shows through when `translucent`.
    pub translucent_strength: f32,
    pub highlight_current_line: bool,
    pub blink_caret: bool,
    #[serde(default = "default_true")]
    pub predictive_text: bool,
    pub spell_check: bool,
    pub autocorrect: bool,
    pub smart_quotes: bool,
    pub sound: bool,
    pub sound_pack: SoundPack,
    pub scan_sound: ScanSound,
    pub share_threads: bool,
    pub share_linkedin: bool,
    pub linkedin_joke: bool,
    pub share_obsidian: bool,
    pub obsidian_vault: String,
    pub obsidian_subfolder: String,
    pub obsidian_folder: Option<std::path::PathBuf>,
    pub scan_style: ScanStyle,
    pub scan_glow: ScanGlow,
    pub scan_speed: ScanSpeed,
    pub check_updates: bool,
    pub ai_provider: String,
    pub ai_model: String,
    pub ai_endpoint: String,
    pub ai_format: Option<String>,
    #[serde(default = "default_true")]
    pub ai_local_fallback: bool,
    pub keybindings: Keybindings,
    pub motion: Motion,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            font: DEFAULT_FONT.to_string(),
            font_size: DEFAULT_FONT_SIZE,
            width: DEFAULT_WIDTH,
            ui_scale: 1.0,
            sidebar_width: SIDEBAR_WIDTHS[0],
            theme: DEFAULT_THEME.to_string(),
            light_theme: DEFAULT_LIGHT_THEME.to_string(),
            dark_theme: DEFAULT_THEME.to_string(),
            appearance: Appearance::Dark,
            read_mode: true,
            vim_mode: false,
            vim_wrapped_lines: false,
            // Not every Linux compositor blurs, and sharp windows behind text are distracting.
            translucent: MACOS,
            translucent_strength: DEFAULT_TRANSLUCENCY,
            highlight_current_line: false,
            blink_caret: false,
            predictive_text: true,
            spell_check: false,
            autocorrect: false,
            smart_quotes: false,
            sound: true,
            sound_pack: SoundPack::default(),
            scan_sound: ScanSound::default(),
            share_threads: false,
            share_linkedin: false,
            linkedin_joke: false,
            share_obsidian: false,
            obsidian_vault: String::new(),
            obsidian_subfolder: String::new(),
            obsidian_folder: None,
            scan_style: ScanStyle::default(),
            scan_glow: ScanGlow::default(),
            scan_speed: ScanSpeed::default(),
            check_updates: false,
            ai_provider: "gemini".to_string(),
            ai_model: String::new(),
            ai_endpoint: String::new(),
            ai_format: None,
            ai_local_fallback: true,
            keybindings: Keybindings::default(),
            motion: Motion::Full,
        }
    }
}

impl Prefs {
    /// Parses saved prefs. Missing or unknown fields take defaults; out-of-range values are
    /// snapped to the nearest allowed choice. Fails only when the text is not a JSON object.
    pub fn from_json(text: &str) -> Result<Prefs, serde_json::Error> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        if !value.is_object() {
            return Err(serde::de::Error::custom("prefs have to be one JSON object"));
        }
        let mut prefs: Prefs = serde_json::from_value(value)?;
        prefs.sanitize();
        Ok(prefs)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("prefs always serialize")
    }

    /// Brings every field into its allowed set.
    pub fn sanitize(&mut self) {
        self.font = font_from(&self.font);
        self.font_size = font_size_from(self.font_size);
        self.width = snap(self.width, WIDTHS, DEFAULT_WIDTH);
        self.ui_scale = snap(self.ui_scale, UI_SCALES, 1.0);
        self.sidebar_width = snap(self.sidebar_width, SIDEBAR_WIDTHS, SIDEBAR_WIDTHS[0]);
        self.dark_theme = normalize_theme_id(&self.dark_theme).to_string();
        if !valid_theme_id(&self.dark_theme)
            || theme_by_id(&self.dark_theme).kind != ThemeKind::Dark
        {
            self.dark_theme = DEFAULT_THEME.to_string();
        }
        self.light_theme = normalize_theme_id(&self.light_theme).to_string();
        if !valid_theme_id(&self.light_theme)
            || theme_by_id(&self.light_theme).kind != ThemeKind::Light
        {
            self.light_theme = DEFAULT_LIGHT_THEME.to_string();
        }
        self.theme = normalize_theme_id(&self.theme).to_string();
        if !valid_theme_id(&self.theme) {
            self.theme = match self.appearance {
                Appearance::Light => self.light_theme.clone(),
                _ => self.dark_theme.clone(),
            };
        }
        self.translucent_strength = if self.translucent_strength.is_finite() {
            self.translucent_strength.clamp(0.0, 100.0).round()
        } else {
            DEFAULT_TRANSLUCENCY
        };
        normalize_ai_prefs(self);
    }

    pub fn current_theme(&self) -> &'static Theme {
        theme_by_id(&self.theme)
    }

    /// `(bg, fg, accent)` of the theme on screen, `0xRRGGBB`.
    pub fn colors(&self) -> (u32, u32, u32) {
        let t = self.current_theme();
        (t.bg, t.text, t.accent)
    }

    pub fn theme_colors(&self) -> ThemeColors {
        self.current_theme().colors()
    }

    /// Steps to the next bundled theme, wrapping, and records it as the pick for its look.
    pub fn next_theme(&mut self) {
        let i = THEMES
            .iter()
            .position(|t| t.id == self.theme)
            .map_or(0, |i| (i + 1) % THEMES.len());
        self.set_theme(THEMES[i].id);
    }

    /// Puts a theme on screen and records it as the light or dark pick. Unknown ids are ignored.
    pub fn set_theme(&mut self, id: &str) {
        if !valid_theme_id(id) {
            return;
        }
        let theme = theme_by_id(id);
        self.theme = theme.id.to_string();
        match theme.kind {
            ThemeKind::Light => self.light_theme = theme.id.to_string(),
            ThemeKind::Dark => self.dark_theme = theme.id.to_string(),
        }
    }

    /// Sets Light, Dark or System and puts the matching pick on screen.
    /// `system_dark` is the macOS look, read only for `System`.
    pub fn set_appearance(&mut self, appearance: Appearance, system_dark: bool) {
        self.appearance = appearance;
        self.apply_system_look(system_dark);
    }

    /// Re-resolves the theme on screen after the macOS look changes.
    pub fn apply_system_look(&mut self, system_dark: bool) {
        let dark = match self.appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => system_dark,
        };
        self.theme = if dark {
            self.dark_theme.clone()
        } else {
            self.light_theme.clone()
        };
    }

    /// Steps through the curated fonts, wrapping. A custom font steps to the first.
    pub fn next_font(&mut self) {
        let i = FONTS
            .iter()
            .position(|f| *f == self.font)
            .map_or(0, |i| (i + 1) % FONTS.len());
        self.font = FONTS[i].to_string();
    }

    pub fn set_font(&mut self, name: &str) {
        self.font = font_from(name);
    }

    pub fn larger_text(&mut self) {
        self.font_size = font_size_from(font_size_from(self.font_size) + FONT_SIZE_STEP);
    }

    pub fn smaller_text(&mut self) {
        self.font_size = font_size_from(font_size_from(self.font_size) - FONT_SIZE_STEP);
    }

    pub fn reset_text(&mut self) {
        self.font_size = DEFAULT_FONT_SIZE;
    }

    pub fn line_height(&self) -> f32 {
        line_height_of(self.font_size)
    }

    /// Narrow → Compact → Default → Wide → Wider → Full → Narrow.
    pub fn next_width(&mut self) {
        let i = index_of(self.width, WIDTHS).map_or(0, |i| (i + 1) % WIDTHS.len());
        self.width = WIDTHS[i];
    }

    /// The column width to lay out: the chosen px clamped to `available`, or all of it for Full.
    pub fn column_width(&self, available: f32) -> f32 {
        if self.width == FULL_WIDTH {
            available
        } else {
            self.width.min(available)
        }
    }

    pub fn next_ui_scale(&mut self) {
        let i = index_of(self.ui_scale, UI_SCALES).map_or(1, |i| (i + 1) % UI_SCALES.len());
        self.ui_scale = UI_SCALES[i];
    }

    pub fn next_sidebar_width(&mut self) {
        let i = index_of(self.sidebar_width, SIDEBAR_WIDTHS)
            .map_or(0, |i| (i + 1) % SIDEBAR_WIDTHS.len());
        self.sidebar_width = SIDEBAR_WIDTHS[i];
    }

    /// Review sidebar width paired with `sidebar_width`.
    pub fn review_width(&self) -> f32 {
        REVIEW_WIDTHS[index_of(self.sidebar_width, SIDEBAR_WIDTHS).unwrap_or(0)]
    }
}

// ---------------------------------------------------------------------------
// Chords
// ---------------------------------------------------------------------------

const ORDER: [&str; 4] = ["Ctrl", "Cmd", "Alt", "Shift"];

fn modifier_name(part: &str) -> Option<&'static str> {
    Some(match part.to_lowercase().as_str() {
        "ctrl" | "control" | "⌃" => "Ctrl",
        "cmd" | "command" | "meta" | "⌘" => "Cmd",
        "alt" | "option" | "opt" | "⌥" => "Alt",
        "shift" | "⇧" => "Shift",
        _ => return None,
    })
}

fn key_name(key: &str) -> Option<String> {
    let lower = key.to_lowercase();
    let named = match lower.as_str() {
        "return" | "enter" => "Return",
        "escape" | "esc" => "Escape",
        "tab" => "Tab",
        "space" => "Space",
        "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        _ => {
            let n: u32 = lower.strip_prefix('f')?.parse().ok()?;
            return (1..=12).contains(&n).then(|| format!("F{n}"));
        }
    };
    Some(named.to_string())
}

/// What Shift makes of a key on a US keyboard: `Ctrl+?` is `Ctrl+Shift+/`.
fn unshifted(c: char) -> Option<char> {
    let pairs = "!1@2#3$4%5^6&7*8(9)0_-+={[}]|\\:;\"'<,>.?/~`";
    let chars: Vec<char> = pairs.chars().collect();
    chars.chunks(2).find(|p| p[0] == c).map(|p| p[1])
}

fn spell(held: &[&str], key: &str) -> String {
    let mut parts: Vec<&str> = ORDER.iter().copied().filter(|m| held.contains(m)).collect();
    parts.push(key);
    parts.join("+")
}

/// One chord in its canonical spelling (chord.ts `parseChord`). With Ctrl, Cmd or Alt the
/// key is the key itself and Shift is stated (`Ctrl+Shift+R`); without them it is the
/// character typed (`G`, `?`).
pub fn parse_chord(text: &str) -> Result<String, String> {
    let written = text.trim();
    if written.is_empty() {
        return Err("a key is text, like \"Ctrl+B\"".into());
    }
    if written == "++" {
        return Err(format!("\"{written}\" is not a key"));
    }
    let plus = written == "+" || written.ends_with("++");
    let body = if plus {
        written[..written.len() - 1].trim_end_matches('+')
    } else {
        written
    };
    let mut parts: Vec<&str> = body.split('+').collect();
    if parts.len() == 1 && parts[0].is_empty() {
        parts.clear();
    }
    let key = if plus { Some("+") } else { parts.pop() };
    let key = match key {
        Some(k) if !k.trim().is_empty() && parts.iter().all(|p| !p.trim().is_empty()) => k.trim(),
        _ => return Err(format!("\"{written}\" is not a key")),
    };
    let mut held: Vec<&str> = Vec::new();
    for part in &parts {
        let name = modifier_name(part.trim()).ok_or_else(|| {
            format!(
                "\"{}\" in \"{written}\" is not Ctrl, Cmd, Alt or Shift",
                part.trim()
            )
        })?;
        if !held.contains(&name) {
            held.push(name);
        }
    }
    let mut chars = key.chars();
    let (first, rest) = (chars.next(), chars.next());
    let c = match (first, rest) {
        (Some(c), None) => c,
        _ => {
            let name =
                key_name(key).ok_or_else(|| format!("\"{key}\" in \"{written}\" is not a key"))?;
            return Ok(spell(&held, &name));
        }
    };
    let heavy = held.iter().any(|m| matches!(*m, "Ctrl" | "Cmd" | "Alt"));
    if heavy {
        let base = match unshifted(c) {
            Some(u) => {
                if !held.contains(&"Shift") {
                    held.push("Shift");
                }
                u
            }
            None => c,
        };
        return Ok(spell(&held, &base.to_uppercase().to_string()));
    }
    if held.contains(&"Shift") {
        if c.to_lowercase().eq(c.to_uppercase()) {
            return Err(format!(
                "\"{written}\": write the character that Shift gives instead"
            ));
        }
        return Ok(c.to_uppercase().to_string());
    }
    Ok(c.to_string())
}

/// A whole binding: one chord, or several presses separated by spaces (`g g`).
pub fn parse_keys(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("a key is text, like \"Ctrl+B\"".into());
    }
    let chords: Result<Vec<String>, String> = text.split_whitespace().map(parse_chord).collect();
    Ok(chords?.join(" "))
}

pub fn has_heavy_modifier(chord: &str) -> bool {
    ["Ctrl+", "Cmd+", "Alt+"]
        .iter()
        .any(|m| chord.starts_with(m))
}

fn is_function_key(chord: &str) -> bool {
    chord
        .strip_prefix('F')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=12).contains(&n) && chord == format!("F{n}"))
}

// ---------------------------------------------------------------------------
// Commands and keybindings
// ---------------------------------------------------------------------------

/// A global command, its default keys and its label (keys/defaults.ts).
#[derive(Clone, Copy, Debug)]
pub struct CommandDef {
    pub command: &'static str,
    pub keys: &'static [&'static str],
    pub label: &'static str,
}

const fn cmd(
    command: &'static str,
    keys: &'static [&'static str],
    label: &'static str,
) -> CommandDef {
    CommandDef {
        command,
        keys,
        label,
    }
}

// Where Ctrl stands in for Cmd, a `Ctrl` default would shadow the `Cmd` command it equals.
const REVIEW_NEXT: &[&str] = &[copy("Ctrl+Shift+]", "Cmd+Shift+]")];
const REVIEW_PREVIOUS: &[&str] = &[copy("Ctrl+Shift+[", "Cmd+Shift+[")];
const REVIEW_APPLY: &[&str] = &[copy("Ctrl+Shift+Return", "Alt+Shift+Return")];
const REVIEW_RESOLVE: &[&str] = &[copy("Ctrl+Shift+E", "Alt+Shift+E")];

pub const DEFAULT_COMMANDS: &[CommandDef] = &[
    cmd("read", &["Cmd+Shift+R"], "Read Mode"),
    cmd("alternatives", &["Cmd+Shift+A"], "Alternatives"),
    cmd("ai-alternatives", &["Cmd+Shift+G"], "AI Alternatives"),
    cmd("alternatives.next", &["Alt+]"], "Next Alternative"),
    cmd("alternatives.previous", &["Alt+["], "Previous Alternative"),
    cmd("ghost", &["Cmd+/"], "Ghost or Revive"),
    cmd("bold", &["Cmd+B"], "Bold"),
    cmd("italic", &["Cmd+I"], "Italic"),
    cmd("underline", &["Cmd+U"], "Underline"),
    cmd("code", &["Cmd+E"], "Inline Code"),
    cmd("link", &["Cmd+L"], "Link"),
    cmd("heading.1", &["Cmd+1"], "Heading 1"),
    cmd("heading.2", &["Cmd+2"], "Heading 2"),
    cmd("heading.3", &["Cmd+3"], "Heading 3"),
    cmd("codeblock", &["Cmd+Shift+`"], "Code Block"),
    cmd("quote", &["Cmd+Shift+9"], "Blockquote"),
    cmd("list.bullet", &["Cmd+Shift+8"], "Bulleted List"),
    cmd("list.number", &["Cmd+Shift+7"], "Numbered List"),
    cmd("list.task", &["Cmd+Shift+6"], "Checklist"),
    cmd("task.toggle", &["Cmd+Shift+L"], "Toggle Checkbox"),
    cmd("format.markdown", &["Alt+Shift+F"], "Format Markdown"),
    cmd("stash", &["Cmd+Shift+X"], "Stash in Overflow"),
    cmd("overflow", &["Cmd+Shift+D"], "Overflow"),
    cmd("review", &["Cmd+Shift+C"], "Review Sidebar"),
    cmd("review.next", REVIEW_NEXT, "Review: Next Note"),
    cmd("review.previous", REVIEW_PREVIOUS, "Review: Previous Note"),
    cmd("review.apply", REVIEW_APPLY, "Review: Apply Suggestion"),
    cmd("review.resolve", REVIEW_RESOLVE, "Review: Resolve Note"),
    cmd("review.copySkill", &[], "Review: Copy Agent Skill"),
    cmd("source", &["Cmd+Shift+E"], "Export"),
    cmd("save", &["Cmd+S"], "Save"),
    cmd("open", &["Cmd+O"], "Open"),
    cmd("post", &[], "Post to Twitter"),
    cmd("export.obsidian", &["Cmd+Shift+O"], "Export to Obsidian"),
    cmd("post.threads", &[], "Post to Threads"),
    cmd("post.linkedin", &[], "Post to LinkedIn"),
    cmd("share", &[], "Share"),
    cmd("use", &["Cmd+Return"], "Use Overflow Selection"),
    cmd("alternates", &["Cmd+Shift+M"], "Show Alternative Marks"),
    cmd("lab", &["Cmd+K"], "Lens"),
    cmd("lab.apply", &["Cmd+Return"], "Lens: Apply All"),
    cmd("lab.walk", &["Cmd+Shift+Return"], "Lens: Walk Through"),
    cmd("palette", &["Cmd+P"], "Command Palette"),
    cmd("shortcuts", &[], "Keyboard Shortcuts"),
    cmd("view.fontLarger", &["Cmd+="], "Larger Text"),
    cmd("view.fontSmaller", &["Cmd+-"], "Smaller Text"),
    cmd("view.fontReset", &["Cmd+0"], "Default Text Size"),
    cmd("view.pickTheme", &[], "Pick Theme"),
    cmd("view.pickFont", &[], "Pick Font"),
    cmd("save-as", &["Cmd+Shift+S"], "Save As"),
    cmd("undo", &["Cmd+Z"], "Undo"),
    cmd("redo", &["Cmd+Shift+Z"], "Redo"),
    cmd("paste.plain", &["Cmd+Shift+V"], "Paste as Plain Text"),
    cmd("new", &["Cmd+N"], "New Window"),
    cmd("close", &["Cmd+W"], "Close Window"),
    cmd("settings", &["Cmd+,"], "Settings"),
    cmd("minimize", &["Cmd+M"], "Minimize Window"),
    cmd("quit", &["Cmd+Q"], "Quit"),
    cmd("vim.toggle", &[], "Toggle Vim Mode"),
];

/// Chords only Quit, Close, Settings and Minimize may hold, and those four must keep a key.
const COMMAND_OWNED: &[(&str, &str, &str)] = &[
    ("Cmd+Q", "quit", "Quit"),
    ("Cmd+W", "close", "Close"),
    ("Cmd+,", "settings", "Settings"),
    ("Cmd+M", "minimize", "Minimize"),
];

/// Chords macOS or fixed menu items own.
const SYSTEM_RESERVED: &[(&str, &str)] = &[
    ("Cmd+X", "Edit ▸ Cut"),
    ("Cmd+C", "Edit ▸ Copy"),
    ("Cmd+V", "Edit ▸ Paste"),
    ("Cmd+A", "Edit ▸ Select All"),
    ("Cmd+H", "Thoughtbox ▸ Hide Thoughtbox"),
    ("Cmd+Alt+H", "Thoughtbox ▸ Hide Others"),
    ("Cmd+Tab", "macOS (switch apps)"),
    ("Cmd+Shift+Tab", "macOS (switch apps)"),
    ("Cmd+Space", "macOS"),
    ("Cmd+`", "macOS (switch windows)"),
    ("Cmd+Alt+Escape", "macOS (Force Quit)"),
    ("Ctrl+Cmd+Q", "macOS (lock screen)"),
    ("Cmd+Shift+/", "macOS (Help menu)"),
    ("Cmd+Shift+3", "macOS (screenshots)"),
    ("Cmd+Shift+4", "macOS (screenshots)"),
    ("Cmd+Shift+5", "macOS (screenshots)"),
];

/// Scope for modal/drawer commands that may legally share a chord with a different scope
/// (for example `"use"` in Overflow and `"lab.apply"` in The Lab both default to `Cmd+Return`).
pub fn command_scope(command: &str) -> &'static str {
    match command {
        "use" => "overflow",
        "lab.apply" | "lab.walk" => "lab",
        _ => "global",
    }
}

/// True when two commands live in distinct non-global scopes and may share the same chord.
pub fn scopes_compatible(a: &str, b: &str) -> bool {
    let (sa, sb) = (command_scope(a), command_scope(b));
    sa != "global" && sb != "global" && sa != sb
}

/// Transparent keyboard-layout equivalence during chord lookup (e.g. `Cmd+Shift+=` / `Cmd++`
/// matches `Cmd+=` for zoom in without exposing a second slot in Settings).
pub fn equivalent_lookup_chord(chord: &str) -> Option<&'static str> {
    match chord {
        "Cmd+Shift+=" => Some("Cmd+="),
        _ => None,
    }
}

pub fn command_def(command: &str) -> Option<&'static CommandDef> {
    DEFAULT_COMMANDS.iter().find(|c| c.command == command)
}

fn must_keep_key(command: &str) -> Option<&'static str> {
    COMMAND_OWNED
        .iter()
        .find(|(_, c, _)| *c == command)
        .map(|(_, _, l)| *l)
}

/// Why a chord cannot be recorded for `command` in Settings > Shortcuts, or `None`.
pub fn reserved_reason(chord: &str, command: &str) -> Option<String> {
    if let Some((_, owner)) = SYSTEM_RESERVED
        .iter()
        .find(|(c, owner)| *c == chord && (MACOS || owner.starts_with("Edit")))
    {
        return Some(format!("{} is reserved by {owner}.", chord_name(chord)));
    }
    if let Some((_, owner_cmd, owner)) = COMMAND_OWNED.iter().find(|(c, _, _)| *c == chord)
        && *owner_cmd != command
    {
        return Some(format!("{} is reserved by {owner}.", chord_name(chord)));
    }
    let first = chord.split(' ').next().unwrap_or(chord);
    if !has_heavy_modifier(first) && !is_function_key(first) {
        return Some(format!(
            "{} needs {}, or a function key.",
            chord_name(chord),
            copy("Control, Command, Option", "Ctrl, Alt")
        ));
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    UnknownCommand(String),
    BadChord(String),
    Reserved(String),
    /// Another command holds the key; `set_replacing` moves it.
    Conflict {
        key: String,
        owner: String,
    },
    MustKeepKey(String),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::UnknownCommand(c) => write!(f, "\"{c}\" is not a command"),
            KeyError::BadChord(m) | KeyError::Reserved(m) => f.write_str(m),
            KeyError::Conflict { key, owner } => write!(f, "{key} is used by \"{owner}\""),
            KeyError::MustKeepKey(l) => write!(f, "{l} must keep a shortcut"),
        }
    }
}

impl std::error::Error for KeyError {}

/// The global shortcut table as overrides on top of `DEFAULT_COMMANDS`, in the shape of
/// `keybindings.json`: `{ "keys": { command: [chords] } }`.
/// Legacy unknown fields (such as `"modes"`) deserialize cleanly and are ignored.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keybindings {
    pub keys: BTreeMap<String, Vec<String>>,
}

impl Keybindings {
    /// The active keys of a command: its own entry, or its defaults minus keys another
    /// incompatible command's entry has taken.
    pub fn keys_for(&self, command: &str) -> Vec<String> {
        if let Some(own) = self.keys.get(command) {
            return own.clone();
        }
        let Some(def) = command_def(command) else {
            return Vec::new();
        };
        def.keys
            .iter()
            .map(|k| k.to_string())
            .filter(|k| {
                !self
                    .keys
                    .iter()
                    .any(|(other, v)| !scopes_compatible(command, other) && v.contains(k))
            })
            .collect()
    }

    fn exact_commands_for(&self, wanted: &str) -> Vec<&'static str> {
        let mut matches = Vec::new();
        for def in DEFAULT_COMMANDS {
            if self.keys_for(def.command).iter().any(|k| k == wanted) {
                matches.push(def.command);
            }
        }
        matches
    }

    /// All commands bound to `keys` (supporting distinct modal scopes and layout-equivalent
    /// normalization such as `Cmd+Shift+=` -> `Cmd+=`).
    pub fn commands_for(&self, keys: &str) -> Vec<&'static str> {
        let Ok(wanted) = parse_keys(keys) else {
            return Vec::new();
        };
        let exact = self.exact_commands_for(&wanted);
        if !exact.is_empty() {
            return exact;
        }
        if let Some(equiv) = equivalent_lookup_chord(&wanted) {
            return self.exact_commands_for(equiv);
        }
        Vec::new()
    }

    /// Resolves the command for `keys`, preferring a command matching `preferred_scope`
    /// (`"global"`, `"overflow"`, or `"lab"`) when distinct modal scopes share a chord.
    pub fn command_for_scope(&self, keys: &str, preferred_scope: &str) -> Option<&'static str> {
        let matches = self.commands_for(keys);
        matches
            .iter()
            .copied()
            .find(|cmd| command_scope(cmd) == preferred_scope)
            .or_else(|| {
                matches
                    .iter()
                    .copied()
                    .find(|cmd| command_scope(cmd) == "global")
            })
            .or_else(|| matches.first().copied())
    }

    /// The command a whole binding (`Cmd+B`, `g g`) runs, if any.
    pub fn command_for(&self, keys: &str) -> Option<&str> {
        self.command_for_scope(keys, "global")
    }

    /// Every command with its active keys, in `DEFAULT_COMMANDS` order.
    pub fn all(&self) -> Vec<(&'static CommandDef, Vec<String>)> {
        DEFAULT_COMMANDS
            .iter()
            .map(|d| (d, self.keys_for(d.command)))
            .collect()
    }

    fn validate(&self, command: &str, keys: &[&str]) -> Result<Vec<String>, KeyError> {
        if command_def(command).is_none() {
            return Err(KeyError::UnknownCommand(command.into()));
        }
        let mut parsed: Vec<String> = Vec::new();
        for k in keys {
            let chord = parse_keys(k).map_err(KeyError::BadChord)?;
            if let Some(why) = reserved_reason(&chord, command) {
                return Err(KeyError::Reserved(why));
            }
            if !parsed.contains(&chord) {
                parsed.push(chord);
            }
        }
        if parsed.is_empty()
            && let Some(label) = must_keep_key(command)
        {
            return Err(KeyError::MustKeepKey(label.into()));
        }
        Ok(parsed)
    }

    fn conflict(&self, command: &str, chord: &str) -> Option<String> {
        DEFAULT_COMMANDS
            .iter()
            .filter(|d| d.command != command && !scopes_compatible(command, d.command))
            .find_map(|d| {
                self.keys_for(d.command)
                    .iter()
                    .any(|e| {
                        e == chord
                            || e.starts_with(&format!("{chord} "))
                            || chord.starts_with(&format!("{e} "))
                    })
                    .then(|| d.command.to_string())
            })
    }

    /// Gives a command exactly these keys (empty unbinds), as Settings > Shortcuts records.
    /// Refuses reserved keys and keys another command holds.
    pub fn set(&mut self, command: &str, keys: &[&str]) -> Result<(), KeyError> {
        let parsed = self.validate(command, keys)?;
        for chord in &parsed {
            if let Some(owner) = self.conflict(command, chord) {
                return Err(KeyError::Conflict {
                    key: chord.clone(),
                    owner,
                });
            }
        }
        self.store(command, parsed);
        Ok(())
    }

    /// Like `set`, but moves keys away from commands that hold them (the Replace button).
    pub fn set_replacing(&mut self, command: &str, keys: &[&str]) -> Result<(), KeyError> {
        let parsed = self.validate(command, keys)?;
        for chord in &parsed {
            while let Some(owner) = self.conflict(command, chord) {
                if let Some(label) = must_keep_key(&owner)
                    && self.keys_for(&owner).len() <= 1
                {
                    return Err(KeyError::MustKeepKey(label.into()));
                }
                let kept: Vec<String> = self
                    .keys_for(&owner)
                    .into_iter()
                    .filter(|e| {
                        !(e == chord
                            || e.starts_with(&format!("{chord} "))
                            || chord.starts_with(&format!("{e} ")))
                    })
                    .collect();
                self.store(&owner, kept);
            }
        }
        self.store(command, parsed);
        Ok(())
    }

    fn store(&mut self, command: &str, keys: Vec<String>) {
        let defaults: Vec<String> = command_def(command)
            .map(|d| d.keys.iter().map(|k| k.to_string()).collect())
            .unwrap_or_default();
        self.keys.insert(command.to_string(), keys);
        // Drop an entry that only restates the defaults and takes nothing from others.
        if self.keys.get(command) == Some(&defaults) {
            self.keys.remove(command);
            if self.keys_for(command) != defaults {
                self.keys.insert(command.to_string(), defaults);
            }
        }
    }

    /// Back to the default keys for one command.
    pub fn reset(&mut self, command: &str) {
        self.keys.remove(command);
    }

    pub fn reset_all(&mut self) {
        self.keys.clear();
    }

    /// Reads `keybindings.json` (comments and trailing commas allowed). Entries that cannot
    /// be used are left out and described in the returned problems; the rest hold.
    pub fn from_json(text: &str) -> (Keybindings, Vec<String>) {
        let mut problems = Vec::new();
        let mut out = Keybindings::default();
        let plain = plain_json(text);
        if plain.trim().is_empty() {
            return (out, problems);
        }
        if let Err(e) = serde_json::from_str::<serde_json::Value>(&plain) {
            problems.push(format!("The file is not JSON, so none of it is used: {e}"));
            return (out, problems);
        }
        // File order decides who keeps a duplicated key, so read objects in order.
        let Ok(Ordered(top)) = serde_json::from_str::<Ordered<Node>>(&plain) else {
            problems.push("The file has to be one { } with \"keys\" in it.".into());
            return (out, problems);
        };
        let mut keys = None;
        for (name, node) in top {
            match (name.as_str(), node) {
                ("keys", Node::Map(Ordered(entries))) => keys = Some(entries),
                ("keys", Node::Other(_)) => problems
                    .push("\"keys\" has to be a list of commands and their keys, in { }.".into()),
                ("modes", _) => {}
                (other, _) => problems.push(format!(
                    "\"{other}\" is not something the file can say: it has \"keys\"."
                )),
            }
        }
        let Some(keys) = keys else {
            return (out, problems);
        };
        let mut taken: BTreeMap<String, Vec<String>> = BTreeMap::new();
        'entries: for (command, value) in &keys {
            if command_def(command).is_none() {
                problems.push(format!("\"keys\": \"{command}\" is not a command."));
                continue;
            }
            let written: Vec<&serde_json::Value> = match value {
                serde_json::Value::Null => Vec::new(),
                serde_json::Value::Array(a) => a.iter().collect(),
                v => vec![v],
            };
            let mut parsed = Vec::new();
            for w in written {
                match w.as_str().map(parse_keys) {
                    Some(Ok(chord)) => {
                        if let Some((_, owner_cmd, owner)) =
                            COMMAND_OWNED.iter().find(|(c, _, _)| *c == chord)
                            && *owner_cmd != command
                        {
                            problems.push(format!("\"keys\", \"{command}\": {chord} is reserved for {owner}. Ignored in keybindings.json; default kept."));
                            continue 'entries;
                        }
                        parsed.push(chord);
                    }
                    Some(Err(e)) => problems.push(format!("\"keys\", \"{command}\": {e}")),
                    None => problems.push(format!(
                        "\"keys\", \"{command}\": a key is text, like \"Cmd+B\""
                    )),
                }
            }
            let mut kept = Vec::new();
            for chord in parsed {
                let clash = taken
                    .get(&chord)
                    .and_then(|owners| owners.iter().find(|o| !scopes_compatible(o, command)));
                if let Some(first) = clash {
                    problems.push(format!("\"keys\": {chord} is given to \"{first}\" and to \"{command}\". The first has it."));
                } else {
                    taken
                        .entry(chord.clone())
                        .or_default()
                        .push(command.clone());
                    if !kept.contains(&chord) {
                        kept.push(chord);
                    }
                }
            }
            if let Some(label) = must_keep_key(command)
                && kept.is_empty()
            {
                problems.push(format!("\"keys\", \"{command}\": {label} must keep a shortcut. Ignored in keybindings.json; default kept."));
                continue;
            }
            out.keys.insert(command.clone(), kept);
        }
        (out, problems)
    }

    /// `keybindings.json` text for these overrides.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("keybindings always serialize")
    }
}

/// A JSON object read in file order.
struct Ordered<V>(Vec<(String, V)>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for Ordered<V> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visit<V>(std::marker::PhantomData<V>);
        impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Visit<V> {
            type Value = Ordered<V>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry::<String, V>()? {
                    out.push(entry);
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(Visit(std::marker::PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Node {
    Map(Ordered<serde_json::Value>),
    Other(#[allow(dead_code)] serde_json::Value),
}

/// JSON with `//` and `/* */` comments, a BOM and trailing commas removed (config.ts `plainJSON`).
pub fn plain_json(text: &str) -> String {
    let src = text.strip_prefix('\u{feff}').unwrap_or(text);
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            out.push(c);
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                out.push(chars[i]);
                if chars[i] == '\\' && i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 1;
                }
                i += 1;
            }
            if i < chars.len() {
                out.push('"');
                i += 1;
            }
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                out.push(if chars[i] == '\n' { '\n' } else { ' ' });
                i += 1;
            }
            i = (i + 2).min(chars.len());
        } else if c == ','
            && chars[i + 1..]
                .iter()
                .find(|c| !c.is_whitespace())
                .is_some_and(|c| *c == '}' || *c == ']')
        {
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Migrates legacy `ai_provider` / `ai_model` values (such as `"offline"` / `"offline-studio"`)
/// without discarding saved custom endpoints, models, or Keychain credentials.
fn normalize_ai_prefs(prefs: &mut Prefs) {
    if prefs.ai_model.trim().eq_ignore_ascii_case("offline-studio") {
        prefs.ai_model.clear();
    }
    let normalized = match prefs.ai_provider.trim().to_ascii_lowercase().as_str() {
        "openrouter" | "open-router" => "openrouter",
        "gemini" | "google" | "google-gemini" => "gemini",
        "openai" | "open-ai" => "openai",
        "anthropic" => "anthropic",
        "gateway" | "lunaroute" => "gateway",
        "custom" => "custom",
        "local" | "ollama" | "lmstudio" | "lm-studio" => "local",
        _ => {
            let endpoint = prefs.ai_endpoint.trim().to_ascii_lowercase();
            if endpoint.is_empty() {
                "gemini"
            } else if endpoint.contains("127.0.0.1")
                || endpoint.contains("localhost")
                || endpoint.contains("[::1]")
            {
                "local"
            } else if endpoint.contains("openrouter.ai") {
                "openrouter"
            } else if endpoint.contains("generativelanguage.googleapis.com") {
                "gemini"
            } else if endpoint.contains("api.openai.com") {
                "openai"
            } else if endpoint.contains("api.anthropic.com") {
                "anthropic"
            } else if endpoint.contains("lunaroute.com") {
                "gateway"
            } else {
                "custom"
            }
        }
    };
    if prefs.ai_provider != normalized {
        prefs.ai_provider = normalized.to_string();
    }
}

#[cfg(test)]
#[path = "prefs_tests.rs"]
mod prefs_tests;
