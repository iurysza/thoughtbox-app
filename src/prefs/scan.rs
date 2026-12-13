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
