//! Sound effects: the tick as alternatives change, the boom and the thump.
//!
//! Ported from the original Write On (`web/src/fx/sound.ts`, `web/src/doc/tone.ts`).
//!
//! - [`ToneSession`] decides whether a change of variant ticks high or low. Within a
//!   burst of changes the tick is low only when the text comes back to the variant the
//!   burst began on (its home). A pause longer than the idle time starts a new burst.
//! - [`render`] synthesises each sound in pure Rust, following the original's Web Audio
//!   graphs: a triangle blip for the ticks, a falling sine with band-passed noise for the
//!   boom, a noise swell cut by a low sine for the thump. [`wav`] wraps the samples in a
//!   16-bit mono WAV file.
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
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::thread;

use crate::prefs::{ResolvedScanSound, SoundPack, TypingSound};
use crate::sound_audio::{AudioMixer, StudioAsset};

/// Sample rate of every rendered sound, as in the original.
pub const RATE: u32 = 48_000;
/// How long a pause ends a burst of changes, in milliseconds.
pub const DEFAULT_IDLE_MS: u64 = 1750;
/// Bumped when the synthesis changes, so stale cached WAV files are not played.
#[cfg(test)]
const RENDER_VERSION: u32 = 1;
/// Subtle organic pitch and velocity cadence for rapid typing bursts.
const TYPING_RATES: [f64; 7] = [1.000, 1.015, 0.985, 1.008, 0.992, 1.018, 0.978];
const TYPING_GAINS: [f32; 7] = [0.88, 0.96, 0.82, 0.94, 0.86, 0.95, 0.84];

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
    Thump,
}

impl SoundName {
    pub const ALL: [SoundName; 4] = [
        SoundName::TickHigh,
        SoundName::TickLow,
        SoundName::Boom,
        SoundName::Thump,
    ];

    /// The original's names: `tick-high`, `tick-low`, `boom`, `thump`.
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
            SoundName::Thump => "thump",
        }
    }

    /// Length of the rendered sound.
    pub fn seconds(self) -> f64 {
        match self {
            SoundName::TickHigh | SoundName::TickLow => 0.05,
            SoundName::Boom | SoundName::Thump => 0.7,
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
        SoundName::Thump => thump(frames, &mut Noise::new(0x7407_1E55)),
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

fn thump(frames: usize, noise: &mut Noise) -> Vec<f64> {
    let cut = 0.14;
    let mut out = vec![0.0; frames];

    // The rush: noise between 1 and 3 kHz swelling until the cut.
    let mut band = Band::new(1000.0, 3000.0);
    for (i, sample) in out.iter_mut().enumerate() {
        let t = time(i);
        if t >= cut + 0.01 {
            break;
        }
        let level = if t < cut {
            exponential(t, 0.0, 0.005, cut, 0.5)
        } else {
            0.0
        };
        *sample += level * band.next(noise.signed());
    }

    // The thud at the cut: 98 Hz.
    for (i, sample) in out.iter_mut().enumerate() {
        let t = time(i);
        if t < cut {
            continue;
        }
        if t >= cut + 0.5 {
            break;
        }
        let level = if t < cut + 0.003 {
            linear(t, cut, 0.0, cut + 0.003, 0.93)
        } else {
            decay(t, cut + 0.003, 0.93, 0.055)
        };
        *sample += level * sine(98.0 * (t - cut));
    }
    out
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
    typing_step: Arc<AtomicUsize>,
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
        Sound {
            enabled,
            output,
            typing_step: Arc::new(AtomicUsize::new(0)),
        }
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
                StudioAsset::ClassicThump,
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

    pub fn thump(&self) -> Played {
        self.play(SoundName::Thump)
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

    /// Plays the next round-robin sliced keystroke hit for `typing`.
    pub fn play_typing(&self, typing: TypingSound) -> Played {
        let step = self.typing_step.fetch_add(1, Ordering::Relaxed);
        let Some(asset) = StudioAsset::for_typing(typing, step) else {
            return Played::Muted;
        };
        let rate = TYPING_RATES[step % TYPING_RATES.len()];
        let gain = TYPING_GAINS[step % TYPING_GAINS.len()];
        self.play_asset(asset, rate, gain)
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
        assert_eq!(render(SoundName::Thump).len(), 33_600);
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

    #[test]
    fn the_thump_swells_then_hits_at_the_cut() {
        let thump = render(SoundName::Thump);
        assert!(peak_in(&thump, 0.0, 0.02) < 0.05, "starts quiet");
        assert!(
            peak_in(&thump, 0.10, 0.14) > peak_in(&thump, 0.0, 0.04),
            "the rush swells"
        );
        assert!(peak_in(&thump, 0.14, 0.16) > 0.6, "the thud at the cut");
        assert!(peak_in(&thump, 0.64, 0.7) < 0.01, "faded by the end");
        // The thud alone, after the rush stops: 98 Hz.
        let hz = crossings(&thump, 0.16, 0.30) / 2.0;
        assert!((hz - 98.0).abs() < 10.0, "thud at 98 Hz, got {hz}");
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
        assert_eq!(on.play_typing(TypingSound::Topre), Played::Silent);
        assert_eq!(on.play_typing(TypingSound::Off), Played::Muted);
        assert_eq!(
            on.start_scan_bed(ResolvedScanSound::OpticalGlass),
            Played::Silent
        );
        assert_eq!(
            on.play_scan_reveal(ResolvedScanSound::OpticalGlass),
            Played::Silent
        );
        assert_eq!(on.stop_scan_bed(), Played::Silent);

        let mut muted = Sound::with_output(false, Output::AudioQueue);
        assert_eq!(muted.thump(), Played::Muted);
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
