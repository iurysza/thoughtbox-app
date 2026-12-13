//! Lab scan look and motion choices kept in Prefs (`fx/scan-shader.ts`).

use serde::{Deserialize, Serialize};

/// Lab scan shader look (`fx/scan-shader.ts` `SCAN_STYLES`).
/// `prefers-reduced-motion`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Full,
    Reduced,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScanStyle {
    #[default]
    Beam,
    #[serde(alias = "aurora")]
    Liquid,
    Prism,
}

impl ScanStyle {
    /// Shader uniform index matching `web/src/fx/scan-shader.ts:32`.
    pub const fn shader_index(self) -> u32 {
        match self {
            Self::Beam => 0,
            Self::Liquid => 1,
            Self::Prism => 2,
        }
    }

    /// Parses a CLI scan style name (`beam`, `liquid` / `aurora`, `prism`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "beam" => Some(Self::Beam),
            "liquid" | "aurora" => Some(Self::Liquid),
            "prism" => Some(Self::Prism),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScanGlow {
    Subtle,
    #[default]
    #[serde(alias = "usual")]
    Default,
    Vivid,
}

pub type ScanStrength = ScanGlow;

impl ScanGlow {
    pub const fn scale(self) -> f32 {
        match self {
            Self::Subtle => 0.45,
            Self::Default => 1.0,
            Self::Vivid => 1.55,
        }
    }

    /// Half-height (logical px) of the scan strip matching `SCAN_STRIP_HALF` in `scan-shader.ts:22`.
    pub const fn strip_half(self) -> f32 {
        match self {
            Self::Subtle => 28.0,
            Self::Default => 42.0,
            Self::Vivid => 56.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScanSpeed {
    Slow,
    #[default]
    #[serde(alias = "usual")]
    Default,
    Fast,
}

impl ScanSpeed {
    /// Sweep rate in pixels per second.
    pub const fn px_per_sec(self) -> f32 {
        match self {
            Self::Slow => 160.0,
            Self::Default => 260.0,
            Self::Fast => 400.0,
        }
    }

    /// Sweep duration bounds in seconds.
    pub const fn bounds_secs(self) -> (f32, f32) {
        match self {
            Self::Slow => (1.85, 6.5),
            Self::Default => (1.25, 4.5),
            Self::Fast => (0.85, 3.0),
        }
    }
}
