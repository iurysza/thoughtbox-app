//! Outside-world effects port: real OS side effects in live sessions, recorded no-ops in
//! hermetic test windows.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gpui::*;

#[cfg(feature = "test-support")]
use super::test_support;

/// Outside-world effects port injected into [`SharedApp`].
///
/// In live desktop sessions this performs real OS side effects (opening URLs, writing prefs,
/// playing audio, opening native file panels, querying network APIs). In hermetic test/smoke
/// windows it never reaches the host OS and records every attempted effect for assertions.
#[derive(Clone)]
pub(crate) enum EffectsPort {
    Live {
        prefs_path: Option<PathBuf>,
    },
    Hermetic {
        clipboard: Arc<Mutex<String>>,
        #[cfg(feature = "test-support")]
        log: Arc<Mutex<Vec<test_support::OutsideEffect>>>,
    },
}

impl EffectsPort {
    pub(crate) fn live(prefs_path: Option<PathBuf>) -> Self {
        Self::Live { prefs_path }
    }

    pub(crate) fn hermetic() -> Self {
        Self::Hermetic {
            clipboard: Arc::default(),
            #[cfg(feature = "test-support")]
            log: Arc::new(Mutex::new(Vec::new())),
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn recorded_effects(&self) -> Vec<test_support::OutsideEffect> {
        match self {
            Self::Live { .. } => Vec::new(),
            Self::Hermetic { log, .. } => log
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        }
    }

    #[cfg(feature = "test-support")]
    fn record(&self, effect: test_support::OutsideEffect) {
        if let Self::Hermetic { log, .. } = self {
            log.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(effect);
        }
    }

    /// Records an AI alternatives request in hermetic mode (returning `true` so callers never
    /// hit the network or overwrite the asking state); returns `false` in live mode.
    pub(crate) fn intercept_ai_request(&self, prompt: &str) -> bool {
        match self {
            Self::Live { .. } => false,
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::AiRequest(prompt.to_string()));
                #[cfg(not(feature = "test-support"))]
                let _unused = prompt;
                true
            }
        }
    }

    pub(crate) fn open_url(&self, url: &str, cx: &mut App) {
        match self {
            Self::Live { .. } => cx.open_url(url),
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::OpenUrl(url.to_string()));
            }
        }
    }

    pub(crate) fn read_clipboard_text(&self, cx: &App) -> String {
        match self {
            Self::Live { .. } => cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default(),
            Self::Hermetic { clipboard, .. } => clipboard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        }
    }

    pub(crate) fn write_clipboard(&self, text: String, item: gpui::ClipboardItem, cx: &mut App) {
        match self {
            Self::Live { .. } => cx.write_to_clipboard(item),
            Self::Hermetic { clipboard, .. } => {
                *clipboard
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = text.clone();
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::WriteClipboard(text));
            }
        }
    }

    pub(crate) fn allow_export(&self, ext: &str, name: Option<&str>) -> bool {
        match self {
            Self::Live { .. } => true,
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::ExportFile {
                    ext: ext.into(),
                    name: name.map(str::to_owned),
                });
                #[cfg(not(feature = "test-support"))]
                let _unused = (ext, name);
                false
            }
        }
    }

    pub(crate) fn write_prefs(&self, json: &str) {
        match self {
            Self::Live { prefs_path } => {
                if let Some(path) = prefs_path {
                    if let Some(parent) = path.parent()
                        && let Err(err) = fs::create_dir_all(parent)
                    {
                        eprintln!("thoughtbox: failed to create prefs dir: {err}");
                    }
                    if let Err(err) = fs::write(path, json) {
                        eprintln!("thoughtbox: failed to write prefs: {err}");
                    }
                }
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::WritePrefs);
            }
        }
    }

    pub(crate) fn sound_backend(&self, enabled: bool) -> crate::sound::Sound {
        match self {
            Self::Live { .. } => crate::sound::Sound::new(enabled),
            Self::Hermetic { .. } => crate::sound::Sound::silent(),
        }
    }

    pub(crate) fn sync_sound_enabled(&self, sound: &mut crate::sound::Sound, enabled: bool) {
        match self {
            Self::Live { .. } => sound.set_enabled(enabled),
            Self::Hermetic { .. } => sound.set_enabled(false),
        }
    }

    pub(crate) fn play_cycle(
        &self,
        prefs: &crate::prefs::Prefs,
        sound: &crate::sound::Sound,
        tone: crate::sound::Tone,
    ) {
        if !prefs.sound {
            return;
        }
        match self {
            Self::Live { .. } => {
                sound.play_cycle(prefs.sound_pack, tone);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                {
                    let name = match (prefs.sound_pack, tone) {
                        (crate::prefs::SoundPack::Classic, crate::sound::Tone::High) => "tick-high",
                        (crate::prefs::SoundPack::Classic, crate::sound::Tone::Low) => "tick-low",
                        (crate::prefs::SoundPack::Wood, crate::sound::Tone::High) => "wood-high",
                        (crate::prefs::SoundPack::Wood, crate::sound::Tone::Low) => "wood-low",
                        (crate::prefs::SoundPack::Glass, crate::sound::Tone::High) => "glass-high",
                        (crate::prefs::SoundPack::Glass, crate::sound::Tone::Low) => "glass-low",
                        (crate::prefs::SoundPack::Mechanical, crate::sound::Tone::High) => {
                            "mech-high"
                        }
                        (crate::prefs::SoundPack::Mechanical, crate::sound::Tone::Low) => {
                            "mech-low"
                        }
                    };
                    self.record(test_support::OutsideEffect::PlaySound(name.to_string()));
                }
            }
        }
    }

    pub(crate) fn play_ghost(&self, prefs: &crate::prefs::Prefs, sound: &crate::sound::Sound) {
        if !prefs.sound {
            return;
        }
        match self {
            Self::Live { .. } => {
                sound.play_ghost(prefs.sound_pack);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                {
                    let name = match prefs.sound_pack {
                        crate::prefs::SoundPack::Classic => "thump",
                        crate::prefs::SoundPack::Wood | crate::prefs::SoundPack::Mechanical => {
                            "ghost-paper"
                        }
                        crate::prefs::SoundPack::Glass => "ghost-veil",
                    };
                    self.record(test_support::OutsideEffect::PlaySound(name.to_string()));
                }
            }
        }
    }

    pub(crate) fn play_revive(&self, prefs: &crate::prefs::Prefs, sound: &crate::sound::Sound) {
        if !prefs.sound {
            return;
        }
        match self {
            Self::Live { .. } => {
                sound.play_revive(prefs.sound_pack);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                {
                    let name = match prefs.sound_pack {
                        crate::prefs::SoundPack::Classic => "thump",
                        crate::prefs::SoundPack::Wood | crate::prefs::SoundPack::Mechanical => {
                            "revive-paper"
                        }
                        crate::prefs::SoundPack::Glass => "revive-veil",
                    };
                    self.record(test_support::OutsideEffect::PlaySound(name.to_string()));
                }
            }
        }
    }

    pub(crate) fn play_boom(&self, prefs: &crate::prefs::Prefs, sound: &crate::sound::Sound) {
        if !prefs.sound {
            return;
        }
        match self {
            Self::Live { .. } => {
                sound.boom();
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::PlaySound("boom".to_string()));
            }
        }
    }

    pub(crate) fn play_typing(&self, prefs: &crate::prefs::Prefs, sound: &crate::sound::Sound) {
        if !prefs.sound || prefs.typing_sound == crate::prefs::TypingSound::Off {
            return;
        }
        match self {
            Self::Live { .. } => {
                sound.play_typing(prefs.typing_sound);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                {
                    let name = match prefs.typing_sound {
                        crate::prefs::TypingSound::Off => return,
                        crate::prefs::TypingSound::Topre => "key-topre",
                        crate::prefs::TypingSound::Felt => "key-felt",
                        crate::prefs::TypingSound::Typewriter => "key-typewriter",
                    };
                    self.record(test_support::OutsideEffect::PlaySound(name.to_string()));
                }
            }
        }
    }

    pub(crate) fn start_scan_bed(&self, prefs: &crate::prefs::Prefs, sound: &crate::sound::Sound) {
        if !prefs.sound {
            return;
        }
        let Some(resolved) = prefs.scan_sound.resolve(prefs.scan_style) else {
            return;
        };
        match self {
            Self::Live { .. } => {
                sound.start_scan_bed(resolved);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::PlaySound(format!(
                    "scan-bed-{}",
                    resolved.label().to_ascii_lowercase().replace(' ', "-")
                )));
            }
        }
    }

    pub(crate) fn preview_scan_bed(
        &self,
        prefs: &crate::prefs::Prefs,
        sound: &crate::sound::Sound,
    ) {
        if !prefs.sound {
            return;
        }
        let Some(resolved) = prefs.scan_sound.resolve(prefs.scan_style) else {
            self.stop_scan_bed(sound);
            return;
        };
        match self {
            Self::Live { .. } => {
                sound.preview_scan_bed(resolved);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::PlaySound(format!(
                    "scan-preview-{}",
                    resolved.label().to_ascii_lowercase().replace(' ', "-")
                )));
            }
        }
    }

    pub(crate) fn stop_scan_bed(&self, sound: &crate::sound::Sound) {
        match self {
            Self::Live { .. } => {
                sound.stop_scan_bed();
            }
            Self::Hermetic { .. } => {}
        }
    }

    pub(crate) fn play_scan_reveal(
        &self,
        prefs: &crate::prefs::Prefs,
        sound: &crate::sound::Sound,
    ) {
        if !prefs.sound {
            return;
        }
        let Some(resolved) = prefs.scan_sound.resolve(prefs.scan_style) else {
            return;
        };
        match self {
            Self::Live { .. } => {
                sound.play_scan_reveal(resolved);
            }
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::PlaySound(format!(
                    "scan-reveal-{}",
                    resolved.label().to_ascii_lowercase().replace(' ', "-")
                )));
            }
        }
    }

    pub(crate) fn ai_client(&self, cfg: &crate::ai_client::AiConfig) -> crate::ai_client::AiClient {
        match self {
            Self::Live { .. } => crate::ai_client::AiClient::from_environment(cfg),
            Self::Hermetic { .. } => crate::ai_client::AiClient::offline(),
        }
    }

    pub(crate) fn allow_update_check(&self) -> bool {
        match self {
            Self::Live { .. } => true,
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::CheckUpdates);
                false
            }
        }
    }

    pub(crate) fn allow_prompt_save(&self) -> bool {
        match self {
            Self::Live { .. } => true,
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::PromptSave);
                false
            }
        }
    }

    pub(crate) fn allow_prompt_open(&self) -> bool {
        match self {
            Self::Live { .. } => true,
            Self::Hermetic { .. } => {
                #[cfg(feature = "test-support")]
                self.record(test_support::OutsideEffect::PromptOpen);
                false
            }
        }
    }
}
