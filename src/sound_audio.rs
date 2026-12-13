//! Embedded studio audio catalog, pure-Rust stereo PCM mixer with seamless loop
//! fade envelopes, and native macOS AudioToolbox low-latency playback.
//!
//! All live AudioQueue hardware access lives behind `AudioMixer::live()` and is never
//! invoked when [`crate::sound::Output::Silent`] is active (tests, smoke renders, CI).

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use crate::prefs::{ResolvedScanSound, SoundPack, TypingSound};
use crate::sound::{RATE, SoundName, Tone, render as render_classic};

/// Output sample rate for all clips and the real-time mixer (48 kHz stereo).
pub const MIXER_RATE: u32 = RATE;
/// 250 ms smooth fade-in for the Lab scan beam bed.
pub const BED_FADE_IN_FRAMES: usize = (MIXER_RATE as usize * 250) / 1000;
/// 300 ms smooth fade-out for the Lab scan beam bed.
pub const BED_FADE_OUT_FRAMES: usize = (MIXER_RATE as usize * 300) / 1000;
/// Short 20 ms wrap-around seam smooth applied to decoded AAC loop beds.
const LOOP_SEAM_FRAMES: usize = (MIXER_RATE as usize * 20) / 1000;
/// Maximum simultaneous one-shot voices before stealing the oldest voice.
const MAX_VOICES: usize = 24;
/// Auto-pause the hardware queue after this much continuous silence.
const IDLE_PAUSE_TIMEOUT: Duration = Duration::from_secs(12);

/// Every sound clip the mixer can play: classic synthesis plus 25 embedded studio assets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StudioAsset {
    ClassicTickHigh,
    ClassicTickLow,
    ClassicBoom,
    ClassicThump,
    CycleWoodClick,
    CycleGlassDrop,
    CycleMechTick,
    GhostPaperBrush,
    RevivePaperBrush,
    GhostSoftVeil,
    ReviveSoftVeil,
    BeamOpticalGlass,
    BeamAnalogTape,
    BeamLiquidPrism,
    BeamDeepFocus,
    RevealChime,
    RevealVelvet,
    KeyTopre(u8),
    KeyFelt(u8),
    KeyTypewriter(u8),
}

impl StudioAsset {
    /// Resolves a `(SoundPack, Tone)` cycle action into `(asset, pitch_rate, gain)`.
    pub const fn for_cycle(pack: SoundPack, tone: Tone) -> (Self, f64, f32) {
        let rate = match tone {
            Tone::High => 1.072,
            Tone::Low => 0.891,
        };
        match pack {
            SoundPack::Classic => match tone {
                Tone::High => (Self::ClassicTickHigh, 1.0, 1.0),
                Tone::Low => (Self::ClassicTickLow, 1.0, 1.0),
            },
            SoundPack::Wood => (Self::CycleWoodClick, rate, 0.92),
            SoundPack::Glass => (Self::CycleGlassDrop, rate, 0.90),
            SoundPack::Mechanical => (Self::CycleMechTick, rate, 0.92),
        }
    }

    /// Resolves a ghost (dismiss) sound for `pack`.
    pub const fn for_ghost(pack: SoundPack) -> Self {
        match pack {
            SoundPack::Classic => Self::ClassicThump,
            SoundPack::Wood | SoundPack::Mechanical => Self::GhostPaperBrush,
            SoundPack::Glass => Self::GhostSoftVeil,
        }
    }

    /// Resolves a revive (restore) sound for `pack`.
    pub const fn for_revive(pack: SoundPack) -> Self {
        match pack {
            SoundPack::Classic => Self::ClassicThump,
            SoundPack::Wood | SoundPack::Mechanical => Self::RevivePaperBrush,
            SoundPack::Glass => Self::ReviveSoftVeil,
        }
    }

    /// Resolves the seamless looping Lab scan beam bed.
    pub const fn for_scan_bed(scan: ResolvedScanSound) -> Self {
        match scan {
            ResolvedScanSound::OpticalGlass => Self::BeamOpticalGlass,
            ResolvedScanSound::AnalogTape => Self::BeamAnalogTape,
            ResolvedScanSound::LiquidPrism => Self::BeamLiquidPrism,
            ResolvedScanSound::DeepFocus => Self::BeamDeepFocus,
        }
    }

    /// Resolves the paired Lab reveal lock-in sting.
    pub const fn for_scan_reveal(scan: ResolvedScanSound) -> Self {
        match scan {
            ResolvedScanSound::OpticalGlass | ResolvedScanSound::LiquidPrism => Self::RevealChime,
            ResolvedScanSound::AnalogTape | ResolvedScanSound::DeepFocus => Self::RevealVelvet,
        }
    }

    /// Resolves a round-robin sliced keystroke hit (`index` wraps over 4 distinct hits).
    pub const fn for_typing(typing: TypingSound, index: usize) -> Option<Self> {
        let slot = (index % 4) as u8;
        match typing {
            TypingSound::Off => None,
            TypingSound::Topre => Some(Self::KeyTopre(slot)),
            TypingSound::Felt => Some(Self::KeyFelt(slot)),
            TypingSound::Typewriter => Some(Self::KeyTypewriter(slot)),
        }
    }

    pub const fn from_classic(name: SoundName) -> Self {
        match name {
            SoundName::TickHigh => Self::ClassicTickHigh,
            SoundName::TickLow => Self::ClassicTickLow,
            SoundName::Boom => Self::ClassicBoom,
            SoundName::Thump => Self::ClassicThump,
        }
    }

    const fn is_loop_bed(self) -> bool {
        matches!(
            self,
            Self::BeamOpticalGlass
                | Self::BeamAnalogTape
                | Self::BeamLiquidPrism
                | Self::BeamDeepFocus
        )
    }

    fn embedded_wav(self) -> Option<&'static [u8]> {
        Some(match self {
            Self::CycleWoodClick => include_bytes!("../assets/sounds/cycle_wood_click.wav"),
            Self::CycleGlassDrop => include_bytes!("../assets/sounds/cycle_glass_drop.wav"),
            Self::CycleMechTick => include_bytes!("../assets/sounds/cycle_mech_tick.wav"),
            Self::KeyTopre(0) => include_bytes!("../assets/sounds/key_topre_1.wav"),
            Self::KeyTopre(1) => include_bytes!("../assets/sounds/key_topre_2.wav"),
            Self::KeyTopre(2) => include_bytes!("../assets/sounds/key_topre_3.wav"),
            Self::KeyTopre(_) => include_bytes!("../assets/sounds/key_topre_4.wav"),
            Self::KeyFelt(0) => include_bytes!("../assets/sounds/key_felt_1.wav"),
            Self::KeyFelt(1) => include_bytes!("../assets/sounds/key_felt_2.wav"),
            Self::KeyFelt(2) => include_bytes!("../assets/sounds/key_felt_3.wav"),
            Self::KeyFelt(_) => include_bytes!("../assets/sounds/key_felt_4.wav"),
            Self::KeyTypewriter(0) => include_bytes!("../assets/sounds/key_typewriter_1.wav"),
            Self::KeyTypewriter(1) => include_bytes!("../assets/sounds/key_typewriter_2.wav"),
            Self::KeyTypewriter(2) => include_bytes!("../assets/sounds/key_typewriter_3.wav"),
            Self::KeyTypewriter(_) => include_bytes!("../assets/sounds/key_typewriter_4.wav"),
            _ => return None,
        })
    }

    fn embedded_m4a(self) -> Option<&'static [u8]> {
        Some(match self {
            Self::BeamOpticalGlass => {
                include_bytes!("../assets/sounds/beam_optical_glass_loop.m4a")
            }
            Self::BeamAnalogTape => include_bytes!("../assets/sounds/beam_analog_tape_loop.m4a"),
            Self::BeamLiquidPrism => include_bytes!("../assets/sounds/beam_liquid_prism_loop.m4a"),
            Self::BeamDeepFocus => include_bytes!("../assets/sounds/beam_deep_focus_loop.m4a"),
            Self::RevealChime => include_bytes!("../assets/sounds/beam_reveal_chime.m4a"),
            Self::RevealVelvet => include_bytes!("../assets/sounds/beam_reveal_velvet.m4a"),
            Self::GhostPaperBrush => include_bytes!("../assets/sounds/ghost_paper_brush.m4a"),
            Self::RevivePaperBrush => include_bytes!("../assets/sounds/revive_paper_brush.m4a"),
            Self::GhostSoftVeil => include_bytes!("../assets/sounds/ghost_soft_veil.m4a"),
            Self::ReviveSoftVeil => include_bytes!("../assets/sounds/revive_soft_veil.m4a"),
            _ => return None,
        })
    }
}

/// Decoded interleaved stereo 48 kHz floating-point PCM buffer.
#[derive(Debug, Clone)]
pub struct PcmClip {
    /// Interleaved stereo samples `[L0, R0, L1, R1, ...]`.
    pub samples: Vec<f32>,
}

impl PcmClip {
    pub fn from_mono(mono: &[f32]) -> Self {
        let mut samples = Vec::with_capacity(mono.len() * 2);
        for &s in mono {
            samples.push(s);
            samples.push(s);
        }
        Self { samples }
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    /// Reads an interpolated stereo frame at fractional index `pos`.
    fn sample_linear(&self, pos: f64, wrap: bool) -> (f32, f32) {
        let n = self.frames();
        if n == 0 {
            return (0.0, 0.0);
        }
        let i0 = (pos.floor() as usize).min(n - 1);
        let i1 = if wrap {
            (i0 + 1) % n
        } else {
            (i0 + 1).min(n - 1)
        };
        let frac = (pos - pos.floor()) as f32;
        let inv = 1.0 - frac;
        let l = self.samples[i0 * 2] * inv + self.samples[i1 * 2] * frac;
        let r = self.samples[i0 * 2 + 1] * inv + self.samples[i1 * 2 + 1] * frac;
        (l, r)
    }
}

/// Decodes a standard 16-bit PCM WAV (mono or stereo) into interleaved stereo `f32`.
pub fn decode_wav_pcm16_to_stereo(bytes: &[u8]) -> Option<PcmClip> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut offset = 12usize;
    let mut channels: u16 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut audio_format: u16 = 0;
    let mut data: Option<&[u8]> = None;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let payload_start = offset + 8;
        let payload_end = payload_start.checked_add(size)?.min(bytes.len());
        let payload = &bytes[payload_start..payload_end];
        if id == b"fmt " && payload.len() >= 16 {
            audio_format = u16::from_le_bytes([payload[0], payload[1]]);
            channels = u16::from_le_bytes([payload[2], payload[3]]);
            bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);
        } else if id == b"data" {
            data = Some(payload);
            break;
        }
        offset = payload_start.checked_add(size + (size & 1))?;
    }
    if audio_format != 1 || bits_per_sample != 16 || (channels != 1 && channels != 2) {
        return None;
    }
    let raw = data?;
    let scale = 1.0 / 32768.0_f32;
    let samples = if channels == 1 {
        let mut out = Vec::with_capacity(raw.len());
        for &chunk in raw.as_chunks::<2>().0 {
            let s = i16::from_le_bytes(chunk) as f32 * scale;
            out.push(s);
            out.push(s);
        }
        out
    } else {
        let mut out = Vec::with_capacity(raw.len() / 2);
        for &chunk in raw.as_chunks::<2>().0 {
            out.push(i16::from_le_bytes(chunk) as f32 * scale);
        }
        out
    };
    Some(PcmClip { samples })
}

/// Applies a short equal-power wrap-around crossfade at the end->start boundary so decoded
/// AAC loop beds wrap with zero audible discontinuity.
pub fn seam_smooth_loop(clip: &mut PcmClip, crossfade_frames: usize) {
    let n = clip.frames();
    if n < crossfade_frames * 3 || crossfade_frames == 0 {
        return;
    }
    let new_len = n - crossfade_frames;
    let half_pi = 0.5 * PI;
    for i in 0..crossfade_frames {
        let u = i as f32 / crossfade_frames as f32;
        let w_in = (half_pi * u).sin();
        let w_out = (half_pi * u).cos();
        let head = i * 2;
        let tail = (new_len + i) * 2;
        clip.samples[head] = clip.samples[tail] * w_out + clip.samples[head] * w_in;
        clip.samples[head + 1] = clip.samples[tail + 1] * w_out + clip.samples[head + 1] * w_in;
    }
    clip.samples.truncate(new_len * 2);
}

/// Decodes any [`StudioAsset`] into stereo 48 kHz PCM.
pub fn decode_asset(asset: StudioAsset) -> Option<PcmClip> {
    match asset {
        StudioAsset::ClassicTickHigh => {
            Some(PcmClip::from_mono(&render_classic(SoundName::TickHigh)))
        }
        StudioAsset::ClassicTickLow => {
            Some(PcmClip::from_mono(&render_classic(SoundName::TickLow)))
        }
        StudioAsset::ClassicBoom => Some(PcmClip::from_mono(&render_classic(SoundName::Boom))),
        StudioAsset::ClassicThump => Some(PcmClip::from_mono(&render_classic(SoundName::Thump))),
        other => {
            if let Some(wav_bytes) = other.embedded_wav() {
                decode_wav_pcm16_to_stereo(wav_bytes)
            } else if let Some(m4a_bytes) = other.embedded_m4a() {
                let mut clip = platform::decode_m4a_to_stereo(m4a_bytes)?;
                if other.is_loop_bed() {
                    seam_smooth_loop(&mut clip, LOOP_SEAM_FRAMES);
                }
                Some(clip)
            } else {
                None
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Pure-Rust Loop Bed Fade Envelope & Stereo Mixer
// ---------------------------------------------------------------------------------------

/// Explicit lifecycle state of a looping scan bed's gain envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BedFadePhase {
    Stopped,
    FadingIn,
    Sustaining,
    FadingOut,
}

/// Click-free raised-cosine fade envelope for the seamless looping Lab scan bed.
///
/// Reversing direction mid-fade (e.g., cancelling a scan 100 ms into fade-in) continues
/// smoothly from the current `progress` with zero amplitude discontinuity.
#[derive(Debug, Clone)]
pub struct BedEnvelope {
    phase: BedFadePhase,
    /// Monotonic normalized position in `0.0..=1.0`, mapped via raised-cosine to gain.
    progress: f64,
    step_in: f64,
    step_out: f64,
    /// Optional finite sustain budget used by Settings audition previews.
    sustain_remaining: Option<usize>,
}

impl BedEnvelope {
    pub fn new(fade_in_frames: usize, fade_out_frames: usize) -> Self {
        Self {
            phase: BedFadePhase::Stopped,
            progress: 0.0,
            step_in: 1.0 / fade_in_frames.max(1) as f64,
            step_out: 1.0 / fade_out_frames.max(1) as f64,
            sustain_remaining: None,
        }
    }

    #[cfg(test)]
    pub fn phase(&self) -> BedFadePhase {
        self.phase
    }

    pub fn is_active(&self) -> bool {
        self.phase != BedFadePhase::Stopped
    }

    pub fn start_fade_in(&mut self, sustain_frames: Option<usize>) {
        self.phase = BedFadePhase::FadingIn;
        self.sustain_remaining = sustain_frames;
    }

    pub fn start_fade_out(&mut self) {
        if self.phase != BedFadePhase::Stopped {
            self.phase = BedFadePhase::FadingOut;
            self.sustain_remaining = None;
        }
    }

    /// Current raised-cosine gain in `0.0..=1.0`.
    #[cfg(test)]
    pub fn gain(&self) -> f32 {
        raised_cosine(self.progress as f32)
    }

    /// Advances one sample frame and returns the gain to apply.
    pub fn next_gain(&mut self) -> f32 {
        match self.phase {
            BedFadePhase::Stopped => 0.0,
            BedFadePhase::FadingIn => {
                self.progress = (self.progress + self.step_in).min(1.0);
                if self.progress >= 1.0 - 1e-9 {
                    self.progress = 1.0;
                    self.phase = BedFadePhase::Sustaining;
                }
                raised_cosine(self.progress as f32)
            }
            BedFadePhase::Sustaining => {
                if let Some(rem) = &mut self.sustain_remaining {
                    if *rem == 0 {
                        self.phase = BedFadePhase::FadingOut;
                        self.sustain_remaining = None;
                    } else {
                        *rem -= 1;
                    }
                }
                1.0
            }
            BedFadePhase::FadingOut => {
                self.progress = (self.progress - self.step_out).max(0.0);
                if self.progress <= 1e-9 {
                    self.progress = 0.0;
                    self.phase = BedFadePhase::Stopped;
                }
                raised_cosine(self.progress as f32)
            }
        }
    }
}

fn raised_cosine(t: f32) -> f32 {
    0.5 * (1.0 - (PI * t.clamp(0.0, 1.0)).cos())
}

struct Voice {
    clip: Arc<PcmClip>,
    pos: f64,
    rate: f64,
    gain: f32,
}

struct LoopBed {
    clip: Arc<PcmClip>,
    frame: usize,
    gain: f32,
    env: BedEnvelope,
}

impl LoopBed {
    fn new(clip: Arc<PcmClip>, gain: f32, sustain_frames: Option<usize>) -> Self {
        let mut env = BedEnvelope::new(BED_FADE_IN_FRAMES, BED_FADE_OUT_FRAMES);
        env.start_fade_in(sustain_frames);
        Self {
            clip,
            frame: 0,
            gain,
            env,
        }
    }

    fn mix_into(&mut self, out: &mut [f32]) -> bool {
        let n = self.clip.frames();
        if n == 0 || !self.env.is_active() {
            return false;
        }
        let frames = out.len() / 2;
        for f in 0..frames {
            let env_g = self.env.next_gain();
            if env_g > 0.0 {
                let g = env_g * self.gain;
                let idx = self.frame * 2;
                out[f * 2] += self.clip.samples[idx] * g;
                out[f * 2 + 1] += self.clip.samples[idx + 1] * g;
            }
            self.frame += 1;
            if self.frame >= n {
                self.frame = 0;
            }
            if !self.env.is_active() {
                break;
            }
        }
        self.env.is_active()
    }
}

/// Pure real-time stereo PCM mixer shared between the control thread and AudioQueue callback.
pub struct MixerCore {
    voices: Vec<Voice>,
    active_bed: Option<LoopBed>,
    retiring_bed: Option<LoopBed>,
}

impl Default for MixerCore {
    fn default() -> Self {
        Self::new()
    }
}

impl MixerCore {
    pub fn new() -> Self {
        Self {
            voices: Vec::with_capacity(MAX_VOICES),
            active_bed: None,
            retiring_bed: None,
        }
    }

    pub fn push_voice(&mut self, clip: Arc<PcmClip>, rate: f64, gain: f32) {
        if clip.frames() == 0 {
            return;
        }
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice {
            clip,
            pos: 0.0,
            rate: rate.clamp(0.25, 4.0),
            gain,
        });
    }

    pub fn start_bed(&mut self, clip: Arc<PcmClip>, gain: f32, sustain_frames: Option<usize>) {
        if let Some(mut prev) = self.active_bed.take() {
            prev.env.start_fade_out();
            self.retiring_bed = Some(prev);
        }
        self.active_bed = Some(LoopBed::new(clip, gain, sustain_frames));
    }

    pub fn stop_bed(&mut self) {
        if let Some(bed) = &mut self.active_bed {
            bed.env.start_fade_out();
        }
    }

    pub fn stop_all(&mut self) {
        self.voices.clear();
        self.active_bed = None;
        self.retiring_bed = None;
    }

    /// Mixes all active voices and loop beds into `out` (interleaved stereo `f32`).
    /// Returns `true` while any sound remains active.
    pub fn render_into(&mut self, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let frames = out.len() / 2;

        self.voices.retain_mut(|voice| {
            let max_pos = voice.clip.frames() as f64;
            for f in 0..frames {
                if voice.pos >= max_pos {
                    return false;
                }
                let (l, r) = voice.clip.sample_linear(voice.pos, false);
                out[f * 2] += l * voice.gain;
                out[f * 2 + 1] += r * voice.gain;
                voice.pos += voice.rate;
            }
            voice.pos < max_pos
        });

        if let Some(bed) = &mut self.active_bed
            && !bed.mix_into(out)
        {
            self.active_bed = None;
        }
        if let Some(bed) = &mut self.retiring_bed
            && !bed.mix_into(out)
        {
            self.retiring_bed = None;
        }

        // Gentle soft limiter above 0.92 so overlapping rapid keystrokes + bed never hard-clip.
        for s in out.iter_mut() {
            let x = *s;
            if x.abs() > 0.92 {
                *s = x.signum() * (0.92 + 0.08 * ((x.abs() - 0.92) / 0.08).tanh());
            }
        }

        !self.voices.is_empty() || self.active_bed.is_some() || self.retiring_bed.is_some()
    }
}

// ---------------------------------------------------------------------------------------
// Live Persistent Mixer Thread
// ---------------------------------------------------------------------------------------

enum MixerCmd {
    PlayOneShot {
        asset: StudioAsset,
        rate: f64,
        gain: f32,
    },
    StartBed {
        asset: StudioAsset,
        gain: f32,
        preview_sustain_ms: Option<u32>,
    },
    StopBed,
    StopAll,
    Prewarm(Vec<StudioAsset>),
}

/// Process-wide non-blocking handle to the native low-latency audio mixer thread.
#[derive(Clone)]
pub struct AudioMixer {
    tx: mpsc::Sender<MixerCmd>,
}

static LIVE_MIXER: OnceLock<AudioMixer> = OnceLock::new();

impl AudioMixer {
    /// Returns the shared live mixer, spawning the background audio thread on first call.
    pub fn live() -> &'static Self {
        LIVE_MIXER.get_or_init(Self::spawn)
    }

    fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<MixerCmd>();
        let spawned = thread::Builder::new()
            .name("thoughtbox-audio".to_string())
            .spawn(move || mixer_thread(rx));
        if let Err(err) = spawned {
            eprintln!("thoughtbox: audio mixer thread failed to start: {err}");
        }
        Self { tx }
    }

    pub fn play_one_shot(&self, asset: StudioAsset, rate: f64, gain: f32) {
        self.send(MixerCmd::PlayOneShot { asset, rate, gain });
    }

    pub fn start_bed(&self, asset: StudioAsset, gain: f32, preview_sustain_ms: Option<u32>) {
        self.send(MixerCmd::StartBed {
            asset,
            gain,
            preview_sustain_ms,
        });
    }

    pub fn stop_bed(&self) {
        self.send(MixerCmd::StopBed);
    }

    pub fn stop_all(&self) {
        self.send(MixerCmd::StopAll);
    }

    pub fn prewarm(&self, assets: Vec<StudioAsset>) {
        self.send(MixerCmd::Prewarm(assets));
    }

    fn send(&self, cmd: MixerCmd) {
        if let Err(err) = self.tx.send(cmd) {
            eprintln!("thoughtbox: audio mixer channel closed: {err}");
        }
    }
}

fn lock_core(core: &Mutex<MixerCore>) -> std::sync::MutexGuard<'_, MixerCore> {
    match core.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn cached_clip(
    cache: &mut HashMap<StudioAsset, Arc<PcmClip>>,
    asset: StudioAsset,
) -> Option<Arc<PcmClip>> {
    if let Some(existing) = cache.get(&asset) {
        return Some(Arc::clone(existing));
    }
    let decoded = Arc::new(decode_asset(asset)?);
    cache.insert(asset, Arc::clone(&decoded));
    Some(decoded)
}

fn mixer_thread(rx: mpsc::Receiver<MixerCmd>) {
    let shared = Arc::new(CallbackState {
        core: Mutex::new(MixerCore::new()),
        active: AtomicBool::new(false),
    });
    let mut cache: HashMap<StudioAsset, Arc<PcmClip>> = HashMap::new();
    let mut queue: Option<platform::LiveQueue> = None;
    let mut queue_failed = false;

    loop {
        let cmd = match rx.recv_timeout(IDLE_PAUSE_TIMEOUT) {
            Ok(cmd) => cmd,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !shared.active.load(Ordering::Relaxed)
                    && let Some(q) = &mut queue
                {
                    q.pause();
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        let needs_audio = matches!(
            cmd,
            MixerCmd::PlayOneShot { .. } | MixerCmd::StartBed { .. }
        );
        if needs_audio && queue.is_none() && !queue_failed {
            match platform::LiveQueue::open(Arc::clone(&shared)) {
                Ok(q) => queue = Some(q),
                Err(err) => {
                    eprintln!("thoughtbox: AudioToolbox output unavailable, muting audio: {err}");
                    queue_failed = true;
                }
            }
        }

        match cmd {
            MixerCmd::PlayOneShot { asset, rate, gain } => {
                if let Some(clip) = cached_clip(&mut cache, asset) {
                    lock_core(&shared.core).push_voice(clip, rate, gain);
                    shared.active.store(true, Ordering::Relaxed);
                    if let Some(q) = &mut queue {
                        q.ensure_running();
                    }
                }
            }
            MixerCmd::StartBed {
                asset,
                gain,
                preview_sustain_ms,
            } => {
                if let Some(clip) = cached_clip(&mut cache, asset) {
                    let sustain =
                        preview_sustain_ms.map(|ms| (MIXER_RATE as usize * ms as usize) / 1000);
                    lock_core(&shared.core).start_bed(clip, gain, sustain);
                    shared.active.store(true, Ordering::Relaxed);
                    if let Some(q) = &mut queue {
                        q.ensure_running();
                    }
                }
            }
            MixerCmd::StopBed => {
                lock_core(&shared.core).stop_bed();
            }
            MixerCmd::StopAll => {
                lock_core(&shared.core).stop_all();
                shared.active.store(false, Ordering::Relaxed);
                if let Some(q) = &mut queue {
                    q.pause();
                }
            }
            MixerCmd::Prewarm(assets) => {
                for asset in assets {
                    if cached_clip(&mut cache, asset).is_none() {
                        eprintln!("thoughtbox: failed to prewarm sound asset {asset:?}");
                    }
                }
            }
        }
    }
}

mod platform;

struct CallbackState {
    core: Mutex<MixerCore>,
    active: AtomicBool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bed_envelope_fades_in_sustains_and_fades_out_smoothly() {
        let mut env = BedEnvelope::new(100, 120);
        assert_eq!(env.phase(), BedFadePhase::Stopped);
        assert_eq!(env.gain(), 0.0);
        assert_eq!(env.next_gain(), 0.0);

        env.start_fade_in(None);
        assert_eq!(env.phase(), BedFadePhase::FadingIn);
        let mut prev = 0.0;
        for _ in 0..100 {
            let g = env.next_gain();
            assert!(g >= prev - 1e-6, "fade-in must be monotonic");
            assert!((0.0..=1.0).contains(&g));
            prev = g;
        }
        assert_eq!(env.phase(), BedFadePhase::Sustaining);
        assert!((prev - 1.0).abs() < 1e-5);
        assert_eq!(env.next_gain(), 1.0);

        env.start_fade_out();
        assert_eq!(env.phase(), BedFadePhase::FadingOut);
        let mut prev = 1.0;
        for _ in 0..120 {
            let g = env.next_gain();
            assert!(g <= prev + 1e-6, "fade-out must be monotonic");
            assert!((0.0..=1.0).contains(&g));
            prev = g;
        }
        assert_eq!(env.phase(), BedFadePhase::Stopped);
        assert!(prev <= 1e-5);
        assert!(!env.is_active());
    }

    #[test]
    fn bed_envelope_mid_fade_reversal_has_no_click() {
        let mut env = BedEnvelope::new(100, 100);
        env.start_fade_in(None);
        let mut at_half = 0.0;
        for _ in 0..50 {
            at_half = env.next_gain();
        }
        assert!((at_half - 0.5).abs() < 0.05);
        env.start_fade_out();
        let next = env.next_gain();
        assert!(
            (at_half - next).abs() < 0.03,
            "mid-fade reversal jumped from {at_half} to {next}"
        );
        for _ in 0..60 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::Stopped);
    }

    #[test]
    fn bed_envelope_preview_auto_fades_out_after_sustain() {
        let mut env = BedEnvelope::new(20, 20);
        env.start_fade_in(Some(15));
        for _ in 0..20 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::Sustaining);
        for _ in 0..16 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::FadingOut);
        for _ in 0..20 {
            env.next_gain();
        }
        assert_eq!(env.phase(), BedFadePhase::Stopped);
    }

    #[test]
    fn mixer_core_loops_bed_crossfades_and_mixes_one_shots() {
        // Constant 0.5 stereo loop of 100 frames.
        let bed_clip = Arc::new(PcmClip {
            samples: vec![0.5; 200],
        });
        let hit_clip = Arc::new(PcmClip {
            samples: vec![0.25; 20],
        });
        let mut mixer = MixerCore::new();
        mixer.start_bed(Arc::clone(&bed_clip), 1.0, None);
        mixer.push_voice(hit_clip, 1.0, 1.0);

        let mut buf = vec![0.0_f32; 512];
        assert!(mixer.render_into(&mut buf));
        // First sample has hit (0.25) + tiny bed fade-in.
        assert!(buf[0] > 0.24 && buf[0] < 0.30);

        // Render past the 250ms fade-in (12,000 frames) -> bed wraps smoothly and hits 0.5.
        let mut block = vec![0.0_f32; 2048];
        for _ in 0..14 {
            assert!(mixer.render_into(&mut block));
        }
        assert!((block[block.len() - 1] - 0.5).abs() < 1e-4);

        // Stop bed -> fades out to complete silence within ~300ms (14,400 frames).
        mixer.stop_bed();
        let mut still = true;
        for _ in 0..20 {
            still = mixer.render_into(&mut block);
        }
        assert!(!still, "mixer should become idle after bed fade-out");
    }

    #[test]
    fn sound_pack_and_typing_asset_selection_is_cohesive() {
        assert_eq!(
            StudioAsset::for_cycle(SoundPack::Classic, Tone::High).0,
            StudioAsset::ClassicTickHigh
        );
        assert_eq!(
            StudioAsset::for_cycle(SoundPack::Classic, Tone::Low).0,
            StudioAsset::ClassicTickLow
        );
        let (wood_hi, hi_rate, _) = StudioAsset::for_cycle(SoundPack::Wood, Tone::High);
        let (wood_lo, lo_rate, _) = StudioAsset::for_cycle(SoundPack::Wood, Tone::Low);
        assert_eq!(wood_hi, StudioAsset::CycleWoodClick);
        assert_eq!(wood_lo, StudioAsset::CycleWoodClick);
        assert!(hi_rate > lo_rate, "High cadence must be pitched above Low");

        assert_eq!(
            StudioAsset::for_ghost(SoundPack::Wood),
            StudioAsset::GhostPaperBrush
        );
        assert_eq!(
            StudioAsset::for_revive(SoundPack::Wood),
            StudioAsset::RevivePaperBrush
        );
        assert_eq!(
            StudioAsset::for_ghost(SoundPack::Glass),
            StudioAsset::GhostSoftVeil
        );
        assert_eq!(
            StudioAsset::for_revive(SoundPack::Glass),
            StudioAsset::ReviveSoftVeil
        );
        assert_eq!(StudioAsset::for_typing(TypingSound::Off, 0), None);
        assert_eq!(
            StudioAsset::for_typing(TypingSound::Topre, 5),
            Some(StudioAsset::KeyTopre(1))
        );
        assert_eq!(
            StudioAsset::for_scan_reveal(ResolvedScanSound::OpticalGlass),
            StudioAsset::RevealChime
        );
        assert_eq!(
            StudioAsset::for_scan_reveal(ResolvedScanSound::AnalogTape),
            StudioAsset::RevealVelvet
        );
    }

    #[test]
    fn embedded_wav_hits_decode_cleanly() {
        let wav_assets = [
            StudioAsset::CycleWoodClick,
            StudioAsset::CycleGlassDrop,
            StudioAsset::CycleMechTick,
            StudioAsset::KeyTopre(0),
            StudioAsset::KeyTopre(1),
            StudioAsset::KeyTopre(2),
            StudioAsset::KeyTopre(3),
            StudioAsset::KeyFelt(0),
            StudioAsset::KeyFelt(1),
            StudioAsset::KeyFelt(2),
            StudioAsset::KeyFelt(3),
            StudioAsset::KeyTypewriter(0),
            StudioAsset::KeyTypewriter(1),
            StudioAsset::KeyTypewriter(2),
            StudioAsset::KeyTypewriter(3),
        ];
        for asset in wav_assets {
            let clip = decode_asset(asset).expect("embedded WAV decodes");
            assert!(clip.frames() >= 1000, "{asset:?} has non-trivial length");
            assert!(clip.samples.iter().all(|s| s.is_finite()));
            let peak = clip.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.1 && peak <= 1.0, "{asset:?} peak={peak}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn embedded_m4a_assets_decode_in_memory_without_hardware() {
        let m4a_assets = [
            StudioAsset::BeamOpticalGlass,
            StudioAsset::BeamAnalogTape,
            StudioAsset::BeamLiquidPrism,
            StudioAsset::BeamDeepFocus,
            StudioAsset::RevealChime,
            StudioAsset::RevealVelvet,
            StudioAsset::GhostPaperBrush,
            StudioAsset::RevivePaperBrush,
            StudioAsset::GhostSoftVeil,
            StudioAsset::ReviveSoftVeil,
        ];
        for asset in m4a_assets {
            let clip = decode_asset(asset).expect("embedded M4A decodes via ExtAudioFile");
            assert!(
                clip.frames() >= 10_000,
                "{asset:?} decoded frames={}",
                clip.frames()
            );
            assert!(clip.samples.iter().all(|s| s.is_finite()));
            let peak = clip.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05 && peak <= 1.05, "{asset:?} peak={peak}");
        }
    }
}
