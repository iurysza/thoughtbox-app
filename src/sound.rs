//! Sound effects: the tick as alternatives change, the boom, and the smooth ghost/revive pair.
//!
//! Ported from the original Write On (`web/src/fx/sound.ts`, `web/src/doc/tone.ts`).
//!
//! - [`ToneSession`] decides whether a change of variant ticks high or low. Within a
//!   burst of changes the tick is low only when the text comes back to the variant the
//!   burst began on (its home). A pause longer than the idle time starts a new burst.
//! - [`render`] synthesises each classic sound in pure Rust: a triangle blip for the ticks,
//!   a falling sine with band-passed noise for the boom, and a symmetrical soft-felt air
//!   and warm-harmonic brush pair for ghost/revive. [`wav`] wraps samples in a 16-bit mono WAV.
//! - [`Sound`] plays both classic synthesized effects and embedded studio sound packs
//!   through a persistent native macOS AudioToolbox low-latency mixer, off the calling
//!   thread, only when sound is enabled. Under `cargo test`, with `THOUGHTBOX_SILENT` or
//!   `THOUGHTBOX_SMOKE` set, or off macOS, it stays [`Output::Silent`] and never opens audio.

use std::fmt;
#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::io::{self, Write};
#[cfg(test)]
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::thread;

use crate::prefs::{ResolvedScanSound, SoundPack};
use crate::sound_audio::{AudioMixer, StudioAsset};

/// Sample rate of every rendered sound, as in the original.
pub const RATE: u32 = 48_000;
/// How long a pause ends a burst of changes, in milliseconds.
pub const DEFAULT_IDLE_MS: u64 = 1750;
/// Bumped when the synthesis changes, so stale cached WAV files are not played.
#[cfg(test)]
const RENDER_VERSION: u32 = 1;

// ---------------------------------------------------------------------------------------
// Tone session (`web/src/doc/tone.ts`)

/// Which tick a change makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    High,
    Low,
}

impl Tone {
    /// The sound for this tick.
    pub fn sound(self) -> SoundName {
        match self {
            Tone::High => SoundName::TickHigh,
            Tone::Low => SoundName::TickLow,
        }
    }
}

/// A tone session: no burst running, or a burst whose home is `home`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToneState<K> {
    Inactive,
    Active { home: K, last_change: u64 },
}

/// Tracks the variant a burst of changes began on. Times are milliseconds on any
/// monotonic clock the caller keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToneSession<K> {
    idle_ms: u64,
    state: ToneState<K>,
}

impl<K: Clone + PartialEq> Default for ToneSession<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + PartialEq> ToneSession<K> {
    /// A session whose bursts end after [`DEFAULT_IDLE_MS`].
    pub fn new() -> Self {
        Self::with_idle_ms(DEFAULT_IDLE_MS)
    }

    /// A session whose bursts end after `idle_ms`. `u64::MAX` never ends one, as the
    /// alternatives panel wants.
    pub fn with_idle_ms(idle_ms: u64) -> Self {
        ToneSession {
            idle_ms,
            state: ToneState::Inactive,
        }
    }

    pub fn state(&self) -> &ToneState<K> {
        &self.state
    }

    /// The variant the running burst began on.
    pub fn home(&self) -> Option<&K> {
        match &self.state {
            ToneState::Active { home, .. } => Some(home),
            ToneState::Inactive => None,
        }
    }

    /// Starts a burst at `home`, whatever was running.
    pub fn begin(&mut self, home: K, now: u64) {
        self.state = ToneState::Active {
            home,
            last_change: now,
        };
    }

    /// The text changes from `from` to `to`. Low when `to` is the burst's home.
    pub fn change(&mut self, from: K, to: &K, now: u64) -> Tone {
        let home = match &self.state {
            ToneState::Active { home, last_change }
                if now.saturating_sub(*last_change) <= self.idle_ms =>
            {
                home.clone()
            }
            _ => from,
        };
        let tone = if *to == home { Tone::Low } else { Tone::High };
        self.state = ToneState::Active {
            home,
            last_change: now,
        };
        tone
    }

    /// The home variant was edited from `from` to `to`; it stays home.
    pub fn rename(&mut self, from: &K, to: K) {
        if let ToneState::Active { home, .. } = &mut self.state
            && home == from
        {
            *home = to;
        }
    }

    pub fn end(&mut self) {
        self.state = ToneState::Inactive;
    }
}

// ---------------------------------------------------------------------------------------
// Synthesis (`web/src/fx/sound.ts`)

/// The sounds the app makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundName {
    TickHigh,
    TickLow,
    Boom,
    Ghost,
    Revive,
}

impl SoundName {
    pub const ALL: [SoundName; 5] = [
        SoundName::TickHigh,
        SoundName::TickLow,
        SoundName::Boom,
        SoundName::Ghost,
        SoundName::Revive,
    ];

    /// Classic sound names: `tick-high`, `tick-low`, `boom`, `ghost`, `revive`.
    pub fn parse(name: &str) -> Option<SoundName> {
        SoundName::ALL.into_iter().find(|s| s.as_str() == name)
    }

    /// The tick for a tone given as text: low for `"low"`, high for anything else.
    pub fn tick(tone: Option<&str>) -> SoundName {
        if tone == Some("low") {
            SoundName::TickLow
        } else {
            SoundName::TickHigh
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SoundName::TickHigh => "tick-high",
            SoundName::TickLow => "tick-low",
            SoundName::Boom => "boom",
            SoundName::Ghost => "ghost",
            SoundName::Revive => "revive",
        }
    }

    /// Length of the rendered sound.
    pub fn seconds(self) -> f64 {
        match self {
            SoundName::TickHigh | SoundName::TickLow => 0.05,
            SoundName::Boom => 0.7,
            SoundName::Ghost | SoundName::Revive => 0.19,
        }
    }

    /// Number of samples [`render`] returns at [`RATE`].
    pub fn frames(self) -> usize {
        (self.seconds() * f64::from(RATE)).ceil() as usize
    }
}

impl fmt::Display for SoundName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Renders a sound as mono samples at [`RATE`], deterministically (the noise and the
/// boom's random pitch come from a fixed seed).
pub fn render(name: SoundName) -> Vec<f32> {
    let frames = name.frames();
    let samples = match name {
        SoundName::TickHigh => tick(1900.0, frames),
        SoundName::TickLow => tick(1500.0, frames),
        SoundName::Boom => boom(frames, &mut Noise::new(0x5EED_B00B)),
        SoundName::Ghost => velvet_brush(frames, BrushDirection::GhostOut, 0xC1A5_51D2),
        SoundName::Revive => velvet_brush(frames, BrushDirection::ReviveIn, 0xC1A5_51D3),
    };
    samples.into_iter().map(|s| s as f32).collect()
}

/// A rendered sound as a WAV file.
#[cfg(test)]
pub fn render_wav(name: SoundName) -> Vec<u8> {
    wav(&render(name), RATE)
}

/// Mono 16-bit PCM WAV bytes. Samples are clamped to -1..=1.
#[cfg(test)]
pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let s = if s.is_nan() { 0.0 } else { s.clamp(-1.0, 1.0) };
        out.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

fn time(i: usize) -> f64 {
    i as f64 / f64::from(RATE)
}

/// `linearRampToValueAtTime` between two points.
fn linear(t: f64, t0: f64, v0: f64, t1: f64, v1: f64) -> f64 {
    v0 + (v1 - v0) * (t - t0) / (t1 - t0)
}

/// `exponentialRampToValueAtTime` between two points.
fn exponential(t: f64, t0: f64, v0: f64, t1: f64, v1: f64) -> f64 {
    v0 * (v1 / v0).powf((t - t0) / (t1 - t0))
}

/// `setTargetAtTime` towards zero.
fn decay(t: f64, t0: f64, v0: f64, tau: f64) -> f64 {
    v0 * (-(t - t0) / tau).exp()
}

/// Web Audio's triangle oscillator, phase in cycles.
fn triangle(phase: f64) -> f64 {
    let p = phase.fract();
    if p < 0.25 {
        4.0 * p
    } else if p < 0.75 {
        2.0 - 4.0 * p
    } else {
        4.0 * p - 4.0
    }
}

fn sine(phase: f64) -> f64 {
    (std::f64::consts::TAU * phase).sin()
}

fn tick(hz: f64, frames: usize) -> Vec<f64> {
    (0..frames)
        .map(|i| {
            let t = time(i);
            let level = if t < 0.003 {
                linear(t, 0.0, 0.0, 0.003, 0.3)
            } else if t < 0.03 {
                exponential(t, 0.003, 0.3, 0.03, 0.001)
            } else if t < 0.034 {
                linear(t, 0.03, 0.001, 0.034, 0.0)
            } else {
                0.0
            };
            if t >= 0.036 {
                0.0
            } else {
                level * triangle(hz * t)
            }
        })
        .collect()
}

fn boom(frames: usize, noise: &mut Noise) -> Vec<f64> {
    let rest = 83.0 + noise.unit() * 15.0;
    let mut out = vec![0.0; frames];

    // The thud: a sine falling from 230 Hz to `rest` in 10 ms.
    let mut phase = 0.0;
    for (i, sample) in out.iter_mut().enumerate() {
        let t = time(i);
        if t >= 0.65 {
            break;
        }
        let level = if t < 0.008 {
            linear(t, 0.0, 0.0, 0.008, 0.88)
        } else {
            decay(t, 0.008, 0.88, 0.07)
        };
        *sample += level * sine(phase);
        let hz = if t < 0.01 {
            exponential(t, 0.0, 230.0, 0.01, rest)
        } else {
            rest
        };
        phase += hz / f64::from(RATE);
    }

    // The crackle: noise between 1 and 3.5 kHz.
    let mut band = Band::new(1000.0, 3500.0);
    for (i, sample) in out.iter_mut().enumerate() {
        let t = time(i);
        if t >= 0.5 {
            break;
        }
        let level = if t < 0.04 {
            linear(t, 0.0, 0.0, 0.04, 0.36)
        } else {
            decay(t, 0.04, 0.36, 0.075)
        };
        *sample += level * band.next(noise.signed());
    }
    out
}

#[derive(Clone, Copy)]
enum BrushDirection {
    /// Smoothly tuck a word away: warm D/G felt-harmonic roll dimming decisively into silence.
    GhostOut,
    /// Smoothly bring a word back: mirror upward felt-harmonic bloom with a feather-soft settle.
    ReviveIn,
}

/// Smooth asymmetric silk bell with zero-slope start and end.
fn silk_env(u: f64, peak_u: f64, decay_pow: f64) -> f64 {
    if u <= 0.0 || u >= 1.0 {
        return 0.0;
    }
    if u < peak_u {
        let x = u / peak_u;
        (0.5 * std::f64::consts::PI * x).sin().powi(2)
    } else {
        let x = (u - peak_u) / (1.0 - peak_u);
        (0.5 * std::f64::consts::PI * x).cos().powf(decay_pow)
    }
}

/// Smooth `sin^2` sub-window active on `[start, end]`, zero outside.
fn sub_window(u: f64, start: f64, end: f64) -> f64 {
    if u <= start || u >= end {
        return 0.0;
    }
    let x = (u - start) / (end - start);
    (std::f64::consts::PI * x).sin().powi(2)
}

/// Synthesises the Classic pack's calm, warm, tactile Ghost <-> Revive pair:
/// overlapping static quartal/fifth felt-harmonics in the warm D/G register (`D5/A4` <-> `G4/D4`,
/// zero pitch bend) layered with a feather-light wide silk air halo (non-resonant 1-pole filters,
/// zero low-mid noise mud).
fn velvet_brush(frames: usize, direction: BrushDirection, seed: u64) -> Vec<f64> {
    if frames < 2 {
        return vec![0.0; frames];
    }
    const HI_MAIN: f64 = 587.33; // D5
    const HI_FIFTH: f64 = 440.0; // A4
    const LO_MAIN: f64 = 392.0; // G4
    const LO_WARM: f64 = 293.66; // D4
    const AIR_HP_HZ: f64 = 1250.0;
    const TONE_GAIN: f64 = 0.19;
    const AIR_GAIN: f64 = 0.032;

    let is_revive = matches!(direction, BrushDirection::ReviveIn);
    let mut noise = Noise::new(seed);
    let mut hp = OnePoleHp::default();
    let mut lp1 = OnePoleLp::default();
    let mut lp2 = OnePoleLp::default();

    // Prime the high-pass filter so frame 0 has zero cold-start transient.
    for _ in 0..128 {
        hp.next(noise.gaussian(), AIR_HP_HZ);
    }

    let mut out = vec![0.0_f64; frames];
    let denom = (frames - 1) as f64;
    let rate = f64::from(RATE);

    for (i, sample) in out.iter_mut().enumerate() {
        let u = i as f64 / denom;
        let t = i as f64 / rate;

        // Ghost blooms gently early and tucks away decisively; Revive swells and settles softly.
        let master = if is_revive {
            silk_env(u, 0.62, 2.0)
        } else {
            silk_env(u, 0.32, 2.6)
        };

        let hi_voice = 0.62 * sine(HI_MAIN * t) + 0.38 * sine(HI_FIFTH * t);
        let lo_voice = 0.68 * sine(LO_MAIN * t) + 0.32 * sine(LO_WARM * t);

        let harm = if is_revive {
            let w_first = sub_window(u, 0.04, 0.68);
            let w_second = sub_window(u, 0.22, 1.0);
            // Gentle upper-harmonic warmth on Revive's crest gives clear directional lift.
            let sheen =
                w_second * (0.13 * sine(HI_MAIN * 2.0 * t) + 0.06 * sine(HI_FIFTH * 2.0 * t));
            w_first * lo_voice + w_second * hi_voice + sheen
        } else {
            let w_first = sub_window(u, 0.0, 0.58);
            let w_second = sub_window(u, 0.14, 0.94);
            // Ghost rolls off upper harmonics early so the tail dissolves purely into warmth.
            let sheen = w_first * 0.04 * sine(HI_MAIN * 2.0 * t);
            w_first * hi_voice + w_second * lo_voice + sheen
        };

        // Feather-light wide silk air halo (1250 Hz HP eliminates low-mid boxiness completely).
        let glide = 0.5 * (1.0 - (std::f64::consts::PI * u).cos());
        let lp_hz = if is_revive {
            1350.0 * (3900.0_f64 / 1350.0).powf(glide)
        } else {
            3000.0 * (1150.0_f64 / 3000.0).powf(glide)
        };
        let x = hp.next(noise.gaussian(), AIR_HP_HZ);
        let air = lp2.next(lp1.next(x, lp_hz), lp_hz * 1.2);

        *sample = master * (TONE_GAIN * harm + AIR_GAIN * air);
    }

    let dc = out.iter().sum::<f64>() / frames as f64;
    for s in &mut out {
        *s -= dc;
    }
    let edge = ((RATE as usize * 6) / 1000).min(frames / 4);
    for i in 0..edge {
        let g = 0.5 * (1.0 - (std::f64::consts::PI * i as f64 / edge as f64).cos());
        out[i] *= g;
        out[frames - 1 - i] *= g;
    }
    out
}

/// Non-resonant 1-pole smoothing low-pass filter (6 dB/oct, zero resonance).
#[derive(Default)]
struct OnePoleLp {
    y: f64,
}

impl OnePoleLp {
    fn next(&mut self, x: f64, cutoff_hz: f64) -> f64 {
        let clamped = cutoff_hz.clamp(20.0, f64::from(RATE) * 0.42);
        let a = 1.0 - (-std::f64::consts::TAU * clamped / f64::from(RATE)).exp();
        self.y += a * (x - self.y);
        self.y
    }
}

/// Non-resonant 1-pole high-pass filter derived from [`OnePoleLp`].
#[derive(Default)]
struct OnePoleHp {
    lp: OnePoleLp,
}

impl OnePoleHp {
    fn next(&mut self, x: f64, cutoff_hz: f64) -> f64 {
        x - self.lp.next(x, cutoff_hz)
    }
}

/// A small deterministic noise source (xorshift64*).
struct Noise(u64);

impl Noise {
    fn new(seed: u64) -> Noise {
        Noise(seed.max(1))
    }

    /// Uniform in 0..1.
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let bits = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11;
        bits as f64 / (1u64 << 53) as f64
    }

    /// Uniform in -1..1, as `Math.random() * 2 - 1`.
    fn signed(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }

    /// Smooth CLT Gaussian approximation (mean 0, std ~1) for silky, non-grainy air texture.
    fn gaussian(&mut self) -> f64 {
        let sum = self.unit() + self.unit() + self.unit() + self.unit() + self.unit() + self.unit();
        (sum - 3.0) * std::f64::consts::SQRT_2
    }
}

/// A Web Audio `BiquadFilterNode` (RBJ cookbook). Its `Q` for low- and high-pass is in
/// decibels, so the original's 0.707 is a resonance of 10^(0.707/20).
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(highpass: bool, hz: f64, q_db: f64) -> Biquad {
        let w0 = std::f64::consts::TAU * hz / f64::from(RATE);
        let q = 10f64.powf(q_db / 20.0);
        let alpha = w0.sin() / (2.0 * q);
        let cos = w0.cos();
        let a0 = 1.0 + alpha;
        let (b0, b1) = if highpass {
            ((1.0 + cos) / 2.0, -(1.0 + cos))
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos)
        };
        Biquad {
            b: [b0 / a0, b1 / a0, b0 / a0],
            a: [-2.0 * cos / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// High-pass then low-pass, as the original's `band`.
struct Band(Biquad, Biquad);

impl Band {
    fn new(from: f64, to: f64) -> Band {
        Band(
            Biquad::new(true, from, 0.707),
            Biquad::new(false, to, 0.707),
        )
    }

    fn next(&mut self, x: f64) -> f64 {
        self.1.next(self.0.next(x))
    }
}

// ---------------------------------------------------------------------------------------
// Playback

/// Where sounds go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Native macOS AudioToolbox low-latency AudioQueue mixer.
    AudioQueue,
    /// Nowhere: tests, smoke runs and non-macOS platforms.
    Silent,
}

impl Output {
    /// Silent under `cargo test`, when `THOUGHTBOX_SILENT` or `THOUGHTBOX_SMOKE` is set
    /// (to anything but `0` or empty), or off macOS; `AudioQueue` otherwise.
    pub fn detect() -> Output {
        let flagged = |name: &str| std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0");
        if cfg!(test)
            || !cfg!(target_os = "macos")
            || flagged("THOUGHTBOX_SILENT")
            || flagged("THOUGHTBOX_SMOKE")
        {
            Output::Silent
        } else {
            Output::AudioQueue
        }
    }
}

/// What a request to play did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Played {
    /// Queued on the low-latency audio mixer thread.
    Started,
    /// Sound is turned off in Settings.
    Muted,
    /// The output is silent.
    Silent,
}

/// Plays the app's sounds when enabled. Cheap to clone; never blocks the caller.
#[derive(Debug, Clone)]
pub struct Sound {
    enabled: bool,
    output: Output,
}

impl Sound {
    /// Sound with the detected output.
    pub fn new(enabled: bool) -> Sound {
        Sound::with_output(enabled, Output::detect())
    }

    /// Sound that never plays.
    pub fn silent() -> Sound {
        Sound::with_output(false, Output::Silent)
    }

    pub fn with_output(enabled: bool, output: Output) -> Sound {
        Sound { enabled, output }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled && self.output == Output::AudioQueue {
            AudioMixer::live().stop_all();
        }
    }

    pub fn output(&self) -> Output {
        self.output
    }

    /// Prewarms the classic synthesis clips ahead of time so the first sound is immediate.
    pub fn prepare(&self) -> Played {
        let ready = self.ready();
        if ready == Played::Started {
            AudioMixer::live().prewarm(vec![
                StudioAsset::ClassicTickHigh,
                StudioAsset::ClassicTickLow,
                StudioAsset::ClassicBoom,
                StudioAsset::ClassicGhost,
                StudioAsset::ClassicRevive,
            ]);
        }
        ready
    }

    pub fn tick(&self, tone: Tone) -> Played {
        self.play(tone.sound())
    }

    pub fn boom(&self) -> Played {
        self.play(SoundName::Boom)
    }

    /// Plays `name` on the low-latency mixer and returns at once.
    pub fn play(&self, name: SoundName) -> Played {
        self.play_asset(StudioAsset::from_classic(name), 1.0, 1.0)
    }

    /// Plays the active [`SoundPack`]'s High/Low cycle sound.
    pub fn play_cycle(&self, pack: SoundPack, tone: Tone) -> Played {
        let (asset, rate, gain) = StudioAsset::for_cycle(pack, tone);
        self.play_asset(asset, rate, gain)
    }

    /// Plays the active [`SoundPack`]'s ghost (dismiss) sound.
    pub fn play_ghost(&self, pack: SoundPack) -> Played {
        self.play_asset(StudioAsset::for_ghost(pack), 1.0, 0.92)
    }

    /// Plays the active [`SoundPack`]'s revive (restore) sound.
    pub fn play_revive(&self, pack: SoundPack) -> Played {
        self.play_asset(StudioAsset::for_revive(pack), 1.0, 0.92)
    }

    /// Starts (or smoothly crossfades into) the seamless looping Lab scan beam bed.
    pub fn start_scan_bed(&self, scan: ResolvedScanSound) -> Played {
        let ready = self.ready();
        if ready == Played::Started {
            AudioMixer::live().start_bed(StudioAsset::for_scan_bed(scan), 0.72, None);
        }
        ready
    }

    /// Plays a short fade-in -> sustain -> fade-out audition of a Lab scan bed (for Settings).
    pub fn preview_scan_bed(&self, scan: ResolvedScanSound) -> Played {
        let ready = self.ready();
        if ready == Played::Started {
            AudioMixer::live().start_bed(StudioAsset::for_scan_bed(scan), 0.72, Some(650));
        }
        ready
    }

    /// Smoothly fades out the looping Lab scan beam bed (~300 ms).
    pub fn stop_scan_bed(&self) -> Played {
        if self.output == Output::AudioQueue {
            AudioMixer::live().stop_bed();
        }
        self.ready()
    }

    /// Plays the paired Lab reveal lock-in sting as the reveal sweep begins.
    pub fn play_scan_reveal(&self, scan: ResolvedScanSound) -> Played {
        self.play_asset(StudioAsset::for_scan_reveal(scan), 1.0, 0.88)
    }

    fn play_asset(&self, asset: StudioAsset, rate: f64, gain: f32) -> Played {
        let ready = self.ready();
        if ready == Played::Started {
            AudioMixer::live().play_one_shot(asset, rate, gain);
        }
        ready
    }

    fn ready(&self) -> Played {
        match (self.enabled, self.output) {
            (false, _) => Played::Muted,
            (true, Output::Silent) => Played::Silent,
            (true, Output::AudioQueue) => Played::Started,
        }
    }
}

/// The WAV file for `name` in `cache`, written once (atomically) and reused.
#[cfg(test)]
pub fn cached_wav(cache: &Path, name: SoundName) -> io::Result<PathBuf> {
    let file = cache.join(format!("{name}-v{RENDER_VERSION}.wav"));
    if file.is_file() {
        return Ok(file);
    }
    fs::create_dir_all(cache)?;
    let temp = cache.join(format!(
        ".{name}-{}-{:?}.tmp",
        std::process::id(),
        thread::current().id()
    ));
    let written = (|| {
        let mut out = fs::File::create(&temp)?;
        out.write_all(&render_wav(name))?;
        out.sync_all()?;
        fs::rename(&temp, &file)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written.map(|()| file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay<K: Clone + PartialEq>(
        session: &mut ToneSession<K>,
        start: K,
        steps: &[(u64, K)],
    ) -> Vec<Tone> {
        let mut showing = start;
        let mut now = 0;
        steps
            .iter()
            .map(|(gap, to)| {
                now += gap;
                let tone = session.change(showing.clone(), to, now);
                showing = to.clone();
                tone
            })
            .collect()
    }

    use Tone::{High as H, Low as L};

    #[test]
    fn low_only_on_returning_to_where_the_burst_began() {
        let tones = replay(
            &mut ToneSession::new(),
            2,
            &[(0, 1), (545, 0), (555, 1), (628, 2)],
        );
        assert_eq!(tones, [H, H, H, L]);
    }

    #[test]
    fn landing_on_the_first_variant_is_not_a_return() {
        let tones = replay(&mut ToneSession::new(), 2, &[(0, 1), (500, 0)]);
        assert_eq!(tones, [H, H]);
    }

    #[test]
    fn a_pause_starts_a_new_burst() {
        let tones = replay(
            &mut ToneSession::with_idle_ms(1750),
            0,
            &[(0, 1), (1300, 2), (900, 0), (2700, 1), (2070, 2), (3300, 0)],
        );
        assert_eq!(tones, [H, H, L, H, H, H]);
    }

    #[test]
    fn gaps_up_to_the_idle_time_keep_the_burst() {
        let tones = replay(
            &mut ToneSession::new(),
            0,
            &[
                (0, 1),
                (600, 2),
                (650, 3),
                (1250, 4),
                (1450, 3),
                (460, 2),
                (700, 1),
                (530, 0),
            ],
        );
        assert_eq!(tones, [H, H, H, H, H, H, H, L]);
        // Exactly the idle time still counts as the same burst.
        let mut session = ToneSession::with_idle_ms(100);
        assert_eq!(session.change(0, &1, 0), H);
        assert_eq!(session.change(1, &0, 100), L);
        assert_eq!(session.change(0, &1, 201), H);
        assert_eq!(session.home(), Some(&0));
    }

    #[test]
    fn ending_makes_the_next_change_start_a_new_session() {
        let mut session = ToneSession::new();
        assert_eq!(session.change(0, &1, 0), H);
        session.end();
        assert_eq!(session.change(1, &0, 100), H);
        assert_eq!(session.change(0, &1, 200), L);
    }

    #[test]
    fn the_panel_keeps_its_home_however_long_ago() {
        let mut session = ToneSession::with_idle_ms(u64::MAX);
        session.begin(0, 0);
        let tones = replay(
            &mut session,
            0,
            &[
                (2200, 6),
                (1800, 7),
                (4900, 6),
                (650, 5),
                (600, 4),
                (700, 3),
                (550, 2),
                (600, 1),
                (550, 0),
                (850, 1),
            ],
        );
        assert_eq!(tones, [H, H, H, H, H, H, H, H, L, H]);
    }

    #[test]
    fn removing_a_typed_variant_returns_home_low() {
        let mut session = ToneSession::with_idle_ms(u64::MAX);
        session.begin("dominates", 0);
        assert_eq!(session.change("dominates", &"O", 3000), H);
        assert_eq!(session.change("O", &"dominates", 4100), L);
    }

    #[test]
    fn renaming_home_keeps_it_home() {
        let mut session = ToneSession::with_idle_ms(u64::MAX);
        session.begin("tension".to_string(), 0);
        session.rename(&"tension".to_string(), "tensions".to_string());
        assert_eq!(
            session.change("tensions".into(), &"pressure".to_string(), 10),
            H
        );
        assert_eq!(
            session.change("pressure".into(), &"tensions".to_string(), 20),
            L
        );
    }

    #[test]
    fn the_session_is_an_explicit_state() {
        let mut s = ToneSession::with_idle_ms(1000);
        assert_eq!(s.state(), &ToneState::Inactive);
        assert_eq!(s.home(), None);
        s.begin('a', 10);
        assert_eq!(
            s.state(),
            &ToneState::Active {
                home: 'a',
                last_change: 10
            }
        );
        assert_eq!(s.change('a', &'b', 500), H);
        assert_eq!(
            s.state(),
            &ToneState::Active {
                home: 'a',
                last_change: 500
            }
        );
        s.rename(&'a', 'A');
        assert_eq!(s.home(), Some(&'A'));
        s.rename(&'z', 'q');
        assert_eq!(s.home(), Some(&'A'));
        assert_eq!(s.change('b', &'A', 2000), H);
        assert_eq!(
            s.state(),
            &ToneState::Active {
                home: 'b',
                last_change: 2000
            }
        );
        s.end();
        assert_eq!(s.state(), &ToneState::Inactive);
        s.rename(&'b', 'c');
        assert_eq!(s.state(), &ToneState::Inactive);
        assert_eq!(s.change('x', &'x', 3000), L);
        assert_eq!(
            s.state(),
            &ToneState::Active {
                home: 'x',
                last_change: 3000
            }
        );
    }

    #[test]
    fn a_clock_going_backwards_keeps_the_burst() {
        let mut s = ToneSession::with_idle_ms(10);
        s.begin(1, 1000);
        assert_eq!(s.change(2, &1, 500), L);
    }

    #[test]
    fn names_round_trip_and_ticks_follow_the_tone() {
        for name in SoundName::ALL {
            assert_eq!(SoundName::parse(name.as_str()), Some(name));
            assert_eq!(name.to_string(), name.as_str());
        }
        assert_eq!(SoundName::parse("chime"), None);
        assert_eq!(SoundName::tick(Some("low")), SoundName::TickLow);
        assert_eq!(SoundName::tick(Some("high")), SoundName::TickHigh);
        assert_eq!(SoundName::tick(Some("other")), SoundName::TickHigh);
        assert_eq!(SoundName::tick(None), SoundName::TickHigh);
        assert_eq!(Tone::Low.sound(), SoundName::TickLow);
        assert_eq!(Tone::High.sound(), SoundName::TickHigh);
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    fn peak_in(samples: &[f32], from: f64, to: f64) -> f32 {
        let a = (from * f64::from(RATE)) as usize;
        let b = ((to * f64::from(RATE)) as usize).min(samples.len());
        peak(&samples[a..b])
    }

    /// Zero crossings per second, a rough pitch.
    fn crossings(samples: &[f32], from: f64, to: f64) -> f64 {
        let a = (from * f64::from(RATE)) as usize;
        let b = (to * f64::from(RATE)) as usize;
        let n = samples[a..b]
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        n as f64 / (to - from)
    }

    #[test]
    fn renders_have_the_original_lengths_and_are_deterministic() {
        assert_eq!(render(SoundName::TickHigh).len(), 2400);
        assert_eq!(render(SoundName::TickLow).len(), 2400);
        assert_eq!(render(SoundName::Boom).len(), 33_600);
        assert_eq!(render(SoundName::Ghost).len(), 9_120);
        assert_eq!(render(SoundName::Revive).len(), 9_120);
        for name in SoundName::ALL {
            let a = render(name);
            assert_eq!(a, render(name), "{name} is deterministic");
            assert!(a.iter().all(|s| s.is_finite()), "{name} is finite");
            assert!(peak(&a) <= 1.0, "{name} does not clip");
            assert!(peak(&a) > 0.05, "{name} is audible");
        }
    }

    #[test]
    fn ticks_are_short_quiet_blips_at_their_pitch() {
        let high = render(SoundName::TickHigh);
        let low = render(SoundName::TickLow);
        for tick in [&high, &low] {
            assert_eq!(tick[0], 0.0, "starts from silence");
            assert!(peak(tick) <= 0.3 + 1e-6, "subtle: at most 0.3");
            assert!(peak_in(tick, 0.0, 0.01) > 0.15, "a sharp attack");
            assert_eq!(peak_in(tick, 0.036, 0.05), 0.0, "stopped at 36 ms");
            assert!(peak_in(tick, 0.025, 0.03) < 0.01, "decayed by 30 ms");
        }
        // A triangle crosses zero twice a cycle.
        let hz = |t: &[f32]| crossings(t, 0.0, 0.03) / 2.0;
        assert!((hz(&high) - 1900.0).abs() < 100.0, "high is 1.9 kHz");
        assert!((hz(&low) - 1500.0).abs() < 100.0, "low is 1.5 kHz");
    }

    #[test]
    fn the_boom_falls_to_a_low_rumble_and_fades() {
        let boom = render(SoundName::Boom);
        assert!(peak_in(&boom, 0.0, 0.05) > 0.5, "a loud start");
        assert!(peak_in(&boom, 0.6, 0.7) < 0.01, "faded by the end");
        assert!(peak_in(&boom, 0.65, 0.7) < 1e-3, "stopped at 650 ms");
    }

    fn energy_centroid(samples: &[f32]) -> f64 {
        let mut weighted = 0.0_f64;
        let mut total = 0.0_f64;
        let denom = (samples.len().saturating_sub(1)).max(1) as f64;
        for (i, &s) in samples.iter().enumerate() {
            let e = f64::from(s) * f64::from(s);
            weighted += (i as f64 / denom) * e;
            total += e;
        }
        weighted / total.max(1e-12)
    }

    #[test]
    fn classic_ghost_and_revive_are_smooth_symmetrical_and_zero_dc() {
        let ghost = render(SoundName::Ghost);
        let revive = render(SoundName::Revive);
        assert_eq!(ghost.len(), revive.len());
        assert_ne!(ghost, revive, "ghost and revive must be distinct");

        for (label, samples) in [("ghost", &ghost), ("revive", &revive)] {
            assert_eq!(samples[0], 0.0, "{label} starts silently");
            assert_eq!(samples[samples.len() - 1], 0.0, "{label} ends silently");
            let p = peak(samples);
            assert!((0.08..=0.45).contains(&p), "{label} peak={p} out of range");
            let dc =
                (samples.iter().map(|&s| f64::from(s)).sum::<f64>() / samples.len() as f64).abs();
            assert!(dc < 1e-4, "{label} DC offset too high: {dc:.2e}");
        }

        let c_ghost = energy_centroid(&ghost);
        let c_revive = energy_centroid(&revive);
        assert!(
            c_ghost < 0.46,
            "ghost blooms early and glides out: {c_ghost:.3}"
        );
        assert!(
            c_revive > 0.52,
            "revive swells in and settles softly: {c_revive:.3}"
        );
        assert!(
            ((c_ghost + c_revive) - 1.0).abs() < 0.12,
            "ghost ({c_ghost:.3}) and revive ({c_revive:.3}) should mirror around 0.5"
        );

        // Ghost dims downward in frequency; Revive brightens upward.
        assert!(
            crossings(&ghost, 0.02, 0.07) > crossings(&ghost, 0.11, 0.16),
            "ghost should glide downward in brightness"
        );
        assert!(
            crossings(&revive, 0.11, 0.16) > crossings(&revive, 0.02, 0.07),
            "revive should glide upward in brightness"
        );
    }

    #[test]
    fn the_biquad_band_passes_its_band() {
        let tone = |hz: f64| {
            let mut band = Band::new(1000.0, 3000.0);
            let out: Vec<f64> = (0..4800).map(|i| band.next(sine(hz * time(i)))).collect();
            out[2400..].iter().fold(0.0f64, |m, s| m.max(s.abs()))
        };
        assert!(tone(1800.0) > 0.7, "inside the band");
        assert!(tone(100.0) < 0.05, "below the band");
        assert!(tone(15000.0) < 0.1, "above the band");
    }

    #[test]
    fn wav_files_have_a_valid_header_and_clamped_samples() {
        let bytes = wav(&[0.0, 1.0, -1.0, 2.0, -3.0, 0.5, f32::NAN], 48_000);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 36 + 14);
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 1, "PCM");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1, "mono");
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            48_000
        );
        assert_eq!(
            u32::from_le_bytes(bytes[28..32].try_into().unwrap()),
            96_000
        );
        assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16);
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 14);
        let samples: Vec<i16> = bytes[44..]
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(samples, [0, 32767, -32767, 32767, -32767, 16384, 0]);
        let tick = render_wav(SoundName::TickHigh);
        assert_eq!(tick.len(), 44 + 2400 * 2);
    }

    #[test]
    fn playback_is_gated_and_silent_in_tests() {
        assert_eq!(Output::detect(), Output::Silent, "never audible under test");
        let on = Sound::new(true);
        assert_eq!(on.output(), Output::Silent);
        assert_eq!(on.tick(Tone::High), Played::Silent);
        assert_eq!(on.boom(), Played::Silent);
        assert_eq!(on.prepare(), Played::Silent);
        assert_eq!(
            on.play_cycle(SoundPack::Mechanical, Tone::High),
            Played::Silent
        );
        assert_eq!(on.play_ghost(SoundPack::Classic), Played::Silent);
        assert_eq!(on.play_revive(SoundPack::Mechanical), Played::Silent);
        assert_eq!(
            on.start_scan_bed(ResolvedScanSound::AirySilk),
            Played::Silent
        );
        assert_eq!(
            on.play_scan_reveal(ResolvedScanSound::AirySilk),
            Played::Silent
        );
        assert_eq!(on.stop_scan_bed(), Played::Silent);

        let mut muted = Sound::with_output(false, Output::AudioQueue);
        assert_eq!(muted.play_ghost(SoundPack::Classic), Played::Muted);
        assert_eq!(muted.play_revive(SoundPack::Classic), Played::Muted);
        assert_eq!(muted.prepare(), Played::Muted);
        assert_eq!(
            muted.play_cycle(SoundPack::Mechanical, Tone::Low),
            Played::Muted
        );
        muted.set_enabled(true);
        assert!(muted.enabled());
        assert_eq!(Sound::silent().tick(Tone::Low), Played::Muted);
    }

    #[test]
    fn wav_files_are_cached_once() {
        let cache =
            std::env::temp_dir().join(format!("thoughtbox-sound-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&cache);
        let first = cached_wav(&cache, SoundName::TickLow).unwrap();
        assert_eq!(fs::read(&first).unwrap(), render_wav(SoundName::TickLow));
        let again = cached_wav(&cache, SoundName::TickLow).unwrap();
        assert_eq!(first, again);
        assert_eq!(
            fs::read_dir(&cache).unwrap().count(),
            1,
            "no stray temp files"
        );
        fs::remove_dir_all(&cache).unwrap();
    }
}
