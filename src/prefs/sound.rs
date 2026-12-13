//! Studio sound pack preferences: alternative cycling/ghost pack, Lab scan bed,
//! and optional keyboard typing feedback.

use serde::{Deserialize, Serialize};

use super::ScanStyle;

/// Cohesive sound pack for alternative cycling and ghosting/reviving.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SoundPack {
    #[default]
    Classic,
    Mechanical,
}

impl<'de> Deserialize<'de> for SoundPack {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "mechanical" => Self::Mechanical,
            _ => Self::Classic,
        })
    }
}

impl SoundPack {
    pub const ALL: [Self; 2] = [Self::Classic, Self::Mechanical];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Mechanical => "Mechanical",
        }
    }
}

/// Ambient bed and reveal chime played while The Lab scans the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScanSound {
    #[default]
    Auto,
    AirySilk,
    PrismCrystal,
    WarmFilament,
    TactileScanner,
    Off,
}

impl<'de> Deserialize<'de> for ScanSound {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "airy-silk" => Self::AirySilk,
            "prism-crystal" => Self::PrismCrystal,
            "warm-filament" => Self::WarmFilament,
            "tactile-scanner" => Self::TactileScanner,
            "off" => Self::Off,
            // Legacy names ("optical-glass", "analog-tape", "liquid-prism", "deep-focus")
            // and any unknown string cleanly fall back to Auto so saved prefs never break.
            _ => Self::Auto,
        })
    }
}

/// Concrete scan bed selected after resolving [`ScanSound::Auto`] against [`ScanStyle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedScanSound {
    AirySilk,
    PrismCrystal,
    WarmFilament,
    TactileScanner,
}

impl ResolvedScanSound {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AirySilk => "Airy Silk",
            Self::PrismCrystal => "Prism Crystal",
            Self::WarmFilament => "Warm Filament",
            Self::TactileScanner => "Tactile Scanner",
        }
    }
}

impl ScanSound {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::AirySilk,
        Self::PrismCrystal,
        Self::WarmFilament,
        Self::TactileScanner,
        Self::Off,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::AirySilk => "Airy Silk",
            Self::PrismCrystal => "Prism Crystal",
            Self::WarmFilament => "Warm Filament",
            Self::TactileScanner => "Tactile Scanner",
            Self::Off => "Off",
        }
    }

    /// Resolves `Auto` against the active Lab [`ScanStyle`], returning `None` for `Off`.
    pub const fn resolve(self, style: ScanStyle) -> Option<ResolvedScanSound> {
        match self {
            Self::Auto => Some(match style {
                ScanStyle::Liquid => ResolvedScanSound::AirySilk,
                ScanStyle::Prism => ResolvedScanSound::PrismCrystal,
                ScanStyle::Comet => ResolvedScanSound::TactileScanner,
                ScanStyle::Beam => ResolvedScanSound::WarmFilament,
            }),
            Self::AirySilk => Some(ResolvedScanSound::AirySilk),
            Self::PrismCrystal => Some(ResolvedScanSound::PrismCrystal),
            Self::WarmFilament => Some(ResolvedScanSound::WarmFilament),
            Self::TactileScanner => Some(ResolvedScanSound::TactileScanner),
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
        assert_eq!(p.scan_style, ScanStyle::Liquid);
        assert_eq!(p.scan_sound, ScanSound::Auto);
        assert_eq!(
            p.scan_sound.resolve(p.scan_style),
            Some(ResolvedScanSound::AirySilk)
        );
        assert_eq!(p.typing_sound, TypingSound::Off);

        assert_eq!(SoundPack::ALL, [SoundPack::Classic, SoundPack::Mechanical]);
        assert_eq!(SoundPack::Classic.label(), "Classic");
        assert_eq!(SoundPack::Mechanical.label(), "Mechanical");
        assert!(p.to_json().contains("\"sound_pack\": \"classic\""));
        assert!(p.to_json().contains("\"scan_style\": \"liquid\""));

        assert_eq!(
            ScanSound::ALL,
            [
                ScanSound::Auto,
                ScanSound::AirySilk,
                ScanSound::PrismCrystal,
                ScanSound::WarmFilament,
                ScanSound::TactileScanner,
                ScanSound::Off,
            ]
        );

        p.sound_pack = SoundPack::Mechanical;
        p.scan_sound = ScanSound::TactileScanner;
        p.typing_sound = TypingSound::Topre;
        let json = p.to_json();
        assert!(json.contains("\"sound_pack\": \"mechanical\""));
        assert!(json.contains("\"scan_sound\": \"tactile-scanner\""));
        assert!(json.contains("\"typing_sound\": \"topre\""));

        let back = Prefs::from_json(&json).unwrap();
        assert_eq!(back.sound_pack, SoundPack::Mechanical);
        assert_eq!(back.scan_sound, ScanSound::TactileScanner);
        assert_eq!(back.typing_sound, TypingSound::Topre);

        for scan in ScanSound::ALL {
            p.scan_sound = scan;
            let round_trip = Prefs::from_json(&p.to_json()).unwrap();
            assert_eq!(round_trip.scan_sound, scan);
        }
    }

    #[test]
    fn legacy_removed_sound_packs_fall_back_to_classic() {
        for legacy_value in ["wood", "glass", "unknown-pack"] {
            let json = format!(r#"{{"sound_pack": "{legacy_value}"}}"#);
            let parsed = Prefs::from_json(&json).unwrap();
            assert_eq!(
                parsed.sound_pack,
                SoundPack::Classic,
                "legacy sound_pack `{legacy_value}` should fall back to Classic"
            );
        }
        assert_eq!(
            Prefs::from_json(r#"{"sound_pack": "classic"}"#)
                .unwrap()
                .sound_pack,
            SoundPack::Classic
        );
        assert_eq!(
            Prefs::from_json(r#"{"sound_pack": "mechanical"}"#)
                .unwrap()
                .sound_pack,
            SoundPack::Mechanical
        );
    }

    #[test]
    fn legacy_removed_scan_sounds_fall_back_to_auto() {
        for legacy_value in [
            "optical-glass",
            "analog-tape",
            "liquid-prism",
            "deep-focus",
            "unknown-scan",
        ] {
            let json = format!(r#"{{"scan_sound": "{legacy_value}"}}"#);
            let parsed = Prefs::from_json(&json).unwrap();
            assert_eq!(
                parsed.scan_sound,
                ScanSound::Auto,
                "legacy scan_sound `{legacy_value}` should fall back to Auto"
            );
        }
        assert_eq!(
            Prefs::from_json(r#"{"scan_sound": "airy-silk"}"#)
                .unwrap()
                .scan_sound,
            ScanSound::AirySilk
        );
        assert_eq!(
            Prefs::from_json(r#"{"scan_sound": "off"}"#)
                .unwrap()
                .scan_sound,
            ScanSound::Off
        );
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
            Some(ResolvedScanSound::PrismCrystal)
        );
    }

    #[test]
    fn auto_scan_sound_maps_every_scan_style() {
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Liquid),
            Some(ResolvedScanSound::AirySilk)
        );
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Prism),
            Some(ResolvedScanSound::PrismCrystal)
        );
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Comet),
            Some(ResolvedScanSound::TactileScanner)
        );
        assert_eq!(
            ScanSound::Auto.resolve(ScanStyle::Beam),
            Some(ResolvedScanSound::WarmFilament)
        );
        assert_eq!(ScanStyle::parse("comet"), Some(ScanStyle::Comet));
        assert_eq!(ScanStyle::Comet.shader_index(), 3);
        assert_eq!(ScanSound::Off.resolve(ScanStyle::Liquid), None);
        assert_eq!(
            ScanSound::WarmFilament.resolve(ScanStyle::Liquid),
            Some(ResolvedScanSound::WarmFilament)
        );
    }
}
