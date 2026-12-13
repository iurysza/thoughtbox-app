//! Studio sound pack preferences: alternative cycling/ghost pack, Lab scan bed,
//! and optional keyboard typing feedback.

use serde::{Deserialize, Serialize};

use super::ScanStyle;

/// Cohesive sound pack for alternative cycling and ghosting/reviving.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SoundPack {
    #[default]
    Classic,
    Wood,
    Glass,
    Mechanical,
}

impl SoundPack {
    pub const ALL: [Self; 4] = [Self::Classic, Self::Wood, Self::Glass, Self::Mechanical];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Wood => "Wood",
            Self::Glass => "Glass",
            Self::Mechanical => "Mechanical",
        }
    }
}

/// Ambient bed and reveal chime played while The Lab scans the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScanSound {
    #[default]
    Auto,
    OpticalGlass,
    AnalogTape,
    LiquidPrism,
    DeepFocus,
    Off,
}

/// Concrete scan bed selected after resolving [`ScanSound::Auto`] against [`ScanStyle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedScanSound {
    OpticalGlass,
    AnalogTape,
    LiquidPrism,
    DeepFocus,
}

impl ResolvedScanSound {
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpticalGlass => "Optical Glass",
            Self::AnalogTape => "Analog Tape",
            Self::LiquidPrism => "Liquid Prism",
            Self::DeepFocus => "Deep Focus",
        }
    }
}

impl ScanSound {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::OpticalGlass,
        Self::AnalogTape,
        Self::LiquidPrism,
        Self::DeepFocus,
        Self::Off,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::OpticalGlass => "Optical Glass",
            Self::AnalogTape => "Analog Tape",
            Self::LiquidPrism => "Liquid Prism",
            Self::DeepFocus => "Deep Focus",
            Self::Off => "Off",
        }
    }

    /// Resolves `Auto` against the active Lab [`ScanStyle`], returning `None` for `Off`.
    pub const fn resolve(self, style: ScanStyle) -> Option<ResolvedScanSound> {
        match self {
            Self::Auto => Some(match style {
                ScanStyle::Beam => ResolvedScanSound::AnalogTape,
                ScanStyle::Liquid => ResolvedScanSound::LiquidPrism,
                ScanStyle::Prism => ResolvedScanSound::OpticalGlass,
                ScanStyle::Comet => ResolvedScanSound::OpticalGlass,
            }),
            Self::OpticalGlass => Some(ResolvedScanSound::OpticalGlass),
            Self::AnalogTape => Some(ResolvedScanSound::AnalogTape),
            Self::LiquidPrism => Some(ResolvedScanSound::LiquidPrism),
            Self::DeepFocus => Some(ResolvedScanSound::DeepFocus),
            Self::Off => None,
        }
    }
}

/// Optional tactile keystroke sound while typing in the editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TypingSound {
    #[default]
    Off,
    Topre,
    Felt,
    Typewriter,
}

impl TypingSound {
    pub const ALL: [Self; 4] = [Self::Off, Self::Topre, Self::Felt, Self::Typewriter];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Topre => "Topre",
            Self::Felt => "Felt",
            Self::Typewriter => "Typewriter",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;

    #[test]
    fn sound_prefs_default_and_round_trip() {
        let mut p = Prefs::default();
        assert_eq!(p.sound_pack, SoundPack::Classic);
        assert_eq!(p.scan_sound, ScanSound::Auto);
        assert_eq!(p.typing_sound, TypingSound::Off);

        p.sound_pack = SoundPack::Wood;
        p.scan_sound = ScanSound::DeepFocus;
        p.typing_sound = TypingSound::Topre;
        let json = p.to_json();
        assert!(json.contains("\"sound_pack\": \"wood\""));
        assert!(json.contains("\"scan_sound\": \"deep-focus\""));
        assert!(json.contains("\"typing_sound\": \"topre\""));

        let back = Prefs::from_json(&json).unwrap();
        assert_eq!(back.sound_pack, SoundPack::Wood);
        assert_eq!(back.scan_sound, ScanSound::DeepFocus);
        assert_eq!(back.typing_sound, TypingSound::Topre);
    }

    #[test]
    fn legacy_prefs_json_without_sound_fields_uses_defaults() {
        let legacy = r#"{"sound": true, "scan_style": "prism"}"#;
        let parsed = Prefs::from_json(legacy).unwrap();
        assert!(parsed.sound);
        assert_eq!(parsed.sound_pack, SoundPack::Classic);
        assert_eq!(parsed.scan_sound, ScanSound::Auto);
        assert_eq!(parsed.typing_sound, TypingSound::Off);
        assert_eq!(
            parsed.scan_sound.resolve(parsed.scan_style),
            Some(ResolvedScanSound::OpticalGlass)
        );
    }

    #[test]
    fn auto_scan_sound_maps_every_scan_style() {
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Beam),
            Some(ResolvedScanSound::AnalogTape)
        );
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Liquid),
            Some(ResolvedScanSound::LiquidPrism)
        );
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Prism),
            Some(ResolvedScanSound::OpticalGlass)
        );
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Comet),
            Some(ResolvedScanSound::OpticalGlass)
        );
        assert_eq!(ScanStyle::parse("comet"), Some(ScanStyle::Comet));
        assert_eq!(ScanStyle::Comet.shader_index(), 3);
        assert_eq!(ScanSound::Off.resolve(ScanStyle::Beam), None);
        assert_eq!(
            ScanSound::DeepFocus.resolve(ScanStyle::Liquid),
            Some(ResolvedScanSound::DeepFocus)
        );
    }
}
