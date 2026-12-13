//! Particle explosion FX ported from Thoughtbox (`web/src/fx/explosion.ts`).
//!
//! Combines a deterministic, time-parameterized physics engine (shockwave ring,
//! radial flash, incandescent fireballs, elliptical heat glow, sparks, embers,
//! tumbling ballistic pieces & debris with drag + gravity + heat cooling,
//! expanding smoke puffs, multi-burst support, and reduced-motion fallback)
//! with a non-interactive GPUI canvas overlay painter.

use std::time::Instant;

use gpui::{
    BorderStyle, Bounds, BoxShadow, Canvas, Corners, Edges, Hsla, LineCap, LineJoin, PathBuilder,
    PathStyle, Pixels, Point, Rgba, StrokeOptions, Styled, Window, canvas, point, px, quad, size,
    transparent_black,
};

/// Full explosion lifetime in milliseconds (`explosion.ts:51`); fire settles by 330 ms.
pub const DURATION_MS: f32 = 1300.0;
/// Reduced-motion fallback lifetime in milliseconds: gentle flash + ring without flying debris.
pub const REDUCED_DURATION_MS: f32 = 240.0;

const CREAM: [f32; 3] = [245.0, 222.0, 205.0];
const YELLOW: [f32; 3] = [255.0, 228.0, 135.0];
const ORANGE: [f32; 3] = [255.0, 150.0, 50.0];
const RUST: [f32; 3] = [190.0, 70.0, 25.0];

/// Screen-space target rectangle for a burst (`explosion.ts:BurstLine`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BurstLine {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug)]
struct Shard {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    delay: f32,
    life: f32,
    size: f32,
    angle: f32,
    spin: f32,
}

#[derive(Clone, Copy, Debug)]
struct Ball {
    x: f32,
    y: f32,
    radius: f32,
    delay: f32,
    drift: f32,
}

#[derive(Clone, Copy, Debug)]
struct Glow {
    x: f32,
    y: f32,
    rx: f32,
    ry: f32,
}

#[derive(Clone, Copy, Debug)]
struct Shockwave {
    x: f32,
    y: f32,
    from_radius: f32,
    to_radius: f32,
    life: f32,
    peak_alpha: f32,
}

#[derive(Clone, Copy, Debug)]
struct Spark {
    x: f32,
    y: f32,
    cos: f32,
    sin: f32,
    speed: f32,
    life: f32,
    length: f32,
}

#[derive(Clone, Copy, Debug)]
struct Ember {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    start: f32,
    life: f32,
    radius: f32,
}

#[derive(Clone, Copy, Debug)]
struct Smoke {
    x: f32,
    y: f32,
    start: f32,
    life: f32,
    vx: f32,
    vy: f32,
    from: f32,
    to: f32,
}

#[derive(Clone, Debug, Default)]
struct Burst {
    pieces: Vec<Shard>,
    balls: Vec<Ball>,
    glows: Vec<Glow>,
    shockwaves: Vec<Shockwave>,
    sparks: Vec<Spark>,
    debris: Vec<Shard>,
    embers: Vec<Ember>,
    smoke: Vec<Smoke>,
    flashes: Vec<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BurstMode {
    Full,
    Reduced,
}

#[derive(Clone, Debug)]
struct ActiveBurst {
    burst: Burst,
    began: Instant,
    mode: BurstMode,
}

impl ActiveBurst {
    fn duration_ms(&self) -> f32 {
        match self.mode {
            BurstMode::Full => DURATION_MS,
            BurstMode::Reduced => REDUCED_DURATION_MS,
        }
    }

    fn elapsed_ms(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.began).as_secs_f32() * 1000.0
    }

    fn is_alive(&self, now: Instant) -> bool {
        self.elapsed_ms(now) < self.duration_ms()
    }
}

/// Deterministic FNV-1a + Mulberry32 PRNG matching `web/src/editor/wobble.ts:seededRandom`.
struct SeededRng {
    state: u32,
}

impl SeededRng {
    fn from_seed(seed: &str) -> Self {
        let mut h: u32 = 0x811c_9dc5;
        for unit in seed.encode_utf16() {
            h ^= u32::from(unit);
            h = h.wrapping_mul(0x0100_0193);
        }
        Self { state: h }
    }

    fn next_f32(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64 / 4_294_967_296.0) as f32
    }

    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next_f32()
    }
}

fn ease_out(x: f32) -> f32 {
    let clamped = x.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped) * (1.0 - clamped)
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    let at = k.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * at,
        a[1] + (b[1] - a[1]) * at,
        a[2] + (b[2] - a[2]) * at,
    ]
}

fn heat(t_ms: f32) -> [f32; 3] {
    if t_ms < 120.0 {
        mix_rgb(CREAM, YELLOW, t_ms / 120.0)
    } else if t_ms < 280.0 {
        mix_rgb(YELLOW, ORANGE, (t_ms - 120.0) / 160.0)
    } else {
        mix_rgb(ORANGE, RUST, (t_ms - 280.0) / 420.0)
    }
}

fn thrown(x: f32, y: f32, vx: f32, vy: f32, s: f32, drag: f32, gravity: f32) -> (f32, f32) {
    let reach = drag * (1.0 - (-s / drag).exp());
    (x + vx * reach, y + vy * reach + 0.5 * gravity * s * s)
}

fn build_burst(lines: &[BurstLine], mode: BurstMode) -> Burst {
    let seed = lines
        .iter()
        .map(|l| {
            format!(
                "{},{},{}",
                l.left.round() as i32,
                l.top.round() as i32,
                (l.right - l.left).round() as i32
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    let mut rng = SeededRng::from_seed(&seed);
    let mut burst = Burst::default();
    let share = lines.len().max(1) as f32;

    for line in lines {
        let width = (line.right - line.left).max(1.0);
        let height = (line.bottom - line.top).max(1.0);
        let cx = line.left + width * 0.5;
        let cy = line.top + height * 0.56;
        let base_r = width.max(height) * 0.5;

        if mode == BurstMode::Reduced {
            burst.shockwaves.push(Shockwave {
                x: cx,
                y: cy,
                from_radius: base_r * 0.6,
                to_radius: base_r + 22.0,
                life: REDUCED_DURATION_MS,
                peak_alpha: 0.45,
            });
            burst.flashes.push((cx, cy));
            continue;
        }

        let star_x = line.left + width * 0.6;
        let star_y = cy;

        let cell_count = ((width * 1.4).round() as usize).clamp(1, 420);
        let keep = (700.0 / share / cell_count as f32).min(1.0);
        for _ in 0..cell_count {
            let x = rng.between(0.0, width);
            let y = height * rng.between(0.34, 0.8);
            if rng.next_f32() > keep {
                continue;
            }
            let px_pos = line.left + x + rng.between(-0.6, 0.6);
            let outward = (px_pos - cx) / (width * 0.5);
            burst.pieces.push(Shard {
                x: px_pos,
                y: line.top + y + rng.between(-0.6, 0.6),
                vx: outward * rng.between(60.0, 300.0) + rng.between(-70.0, 70.0),
                vy: rng.between(-170.0, 70.0),
                delay: rng.between(20.0, 90.0),
                life: rng.between(260.0, 720.0),
                size: if rng.next_f32() < 0.75 { 2.0 } else { 1.5 },
                angle: rng.between(0.0, std::f32::consts::TAU),
                spin: rng.between(-9.0, 9.0),
            });
        }

        let ball_count = ((width / 16.0).round() as usize).clamp(4, 12);
        for i in 0..ball_count {
            let ball = Ball {
                x: line.left + ((i as f32 + rng.between(0.0, 1.0)) / ball_count as f32) * width,
                y: cy + rng.between(-9.0, 9.0),
                radius: rng.between(13.0, 33.0),
                delay: rng.between(0.0, 30.0),
                drift: rng.between(-5.0, 5.0),
            };
            burst.balls.push(ball);

            for _ in 0..2 {
                burst.embers.push(Ember {
                    x: ball.x + rng.between(-9.0, 9.0),
                    y: ball.y + rng.between(-8.0, 6.0),
                    vx: rng.between(-12.0, 12.0),
                    vy: rng.between(-36.0, -18.0),
                    start: rng.between(170.0, 260.0),
                    life: rng.between(220.0, 360.0),
                    radius: rng.between(3.0, 5.5),
                });
            }

            for _ in 0..2 {
                burst.smoke.push(Smoke {
                    x: ball.x + rng.between(-14.0, 14.0),
                    y: cy - rng.between(8.0, 26.0),
                    start: rng.between(170.0, 330.0),
                    life: rng.between(700.0, 930.0),
                    vy: rng.between(-22.0, -10.0),
                    vx: rng.between(-6.0, 6.0),
                    from: rng.between(8.0, 12.0),
                    to: rng.between(20.0, 28.0),
                });
            }
        }

        burst.glows.push(Glow {
            x: cx,
            y: cy,
            rx: width * 0.5 + 26.0,
            ry: 30.0,
        });
        burst.shockwaves.push(Shockwave {
            x: cx,
            y: cy,
            from_radius: base_r * 0.4,
            to_radius: base_r + 56.0,
            life: 280.0,
            peak_alpha: 0.72,
        });
        burst.flashes.push((star_x, star_y));

        let spark_count = ((14.0 + width / 40.0).round() as usize).min(26);
        for k in 0..spark_count {
            let angle =
                ((k as f32 + rng.between(-0.4, 0.4)) / spark_count as f32) * std::f32::consts::TAU;
            burst.sparks.push(Spark {
                x: star_x,
                y: star_y,
                cos: angle.cos(),
                sin: angle.sin(),
                speed: rng.between(260.0, 640.0),
                life: rng.between(200.0, 380.0),
                length: rng.between(5.0, 12.0),
            });
        }

        let debris_count = ((24.0 + width / 5.0).round() as usize).min(90);
        for _ in 0..debris_count {
            let along = if rng.next_f32() < 0.6 {
                if rng.next_f32() < 0.5 {
                    rng.between(0.0, 0.25)
                } else {
                    rng.between(0.75, 1.0)
                }
            } else {
                rng.next_f32()
            };
            let x = line.left + along * width;
            let side = if x < cx { -1.0 } else { 1.0 };
            let angle = rng.between(-0.8, 0.5).atan2(side * rng.between(0.3, 1.0));
            let speed = rng.between(60.0, 330.0);
            burst.debris.push(Shard {
                x,
                y: cy + rng.between(-6.0, 6.0),
                vx: angle.cos() * speed,
                vy: angle.sin() * speed,
                delay: rng.between(30.0, 130.0),
                life: rng.between(350.0, 950.0),
                size: rng.between(1.5, 2.5),
                angle: rng.between(0.0, std::f32::consts::TAU),
                spin: rng.between(-11.0, 11.0),
            });
        }
    }

    burst
}

// ---------------------------------------------------------------------------
// Pure evaluated frame primitives (unit-testable + directly painted by GPUI)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftBlob {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftEllipse {
    pub x: f32,
    pub y: f32,
    pub rx: f32,
    pub ry: f32,
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShockwaveSample {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub stroke_width: f32,
    pub color: [f32; 3],
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShardSample {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub angle: f32,
    pub color: [f32; 3],
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SparkSample {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub color: [f32; 3],
    pub alpha: f32,
}

/// Complete evaluated frame of all active explosion bursts at a point in time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameSnapshot {
    pub smoke: Vec<SoftBlob>,
    pub glows: Vec<SoftEllipse>,
    pub shockwaves: Vec<ShockwaveSample>,
    pub fireballs: Vec<SoftBlob>,
    pub embers: Vec<SoftBlob>,
    pub flashes: Vec<SoftBlob>,
    pub shards: Vec<ShardSample>,
    pub sparks: Vec<SparkSample>,
}

struct ShardPhysics {
    wait_delay: bool,
    drag: f32,
    gravity: f32,
    fade_at: f32,
    heat_offset: f32,
}

const PIECE_PHYSICS: ShardPhysics = ShardPhysics {
    wait_delay: false,
    drag: 0.4,
    gravity: 300.0,
    fade_at: 0.6,
    heat_offset: 0.0,
};
const DEBRIS_PHYSICS: ShardPhysics = ShardPhysics {
    wait_delay: true,
    drag: 0.5,
    gravity: 260.0,
    fade_at: 0.5,
    heat_offset: 60.0,
};

fn eval_shard(shard: &Shard, t: f32, p: &ShardPhysics, out: &mut Vec<ShardSample>) {
    let clock = if p.wait_delay { t - shard.delay } else { t };
    if clock < 0.0 || clock > shard.life {
        return;
    }
    let s = if p.wait_delay {
        clock / 1000.0
    } else {
        (t - shard.delay).max(0.0) / 1000.0
    };
    let (x, y) = thrown(shard.x, shard.y, shard.vx, shard.vy, s, p.drag, p.gravity);
    let fade_start = shard.life * p.fade_at;
    let alpha = if clock < fade_start {
        1.0
    } else {
        (1.0 - (clock - fade_start) / (shard.life - fade_start)).clamp(0.0, 1.0)
    };
    if alpha > 0.002 {
        out.push(ShardSample {
            x,
            y,
            size: shard.size,
            angle: shard.angle + shard.spin * s,
            color: heat(t + p.heat_offset),
            alpha,
        });
    }
}

fn evaluate_burst(burst: &Burst, mode: BurstMode, t: f32, out: &mut FrameSnapshot) {
    let limit = match mode {
        BurstMode::Full => DURATION_MS,
        BurstMode::Reduced => REDUCED_DURATION_MS,
    };
    if t < 0.0 || t >= limit {
        return;
    }

    for puff in &burst.smoke {
        let age = t - puff.start;
        if age < 0.0 || age > puff.life {
            continue;
        }
        let fade_in = age / 160.0;
        let fade_out = 1.0 - (age - 160.0) / (puff.life - 160.0).max(1.0);
        let strength = (0.3 * fade_in.min(fade_out)).clamp(0.0, 1.0);
        if strength <= 0.002 {
            continue;
        }
        let s = age / 1000.0;
        out.smoke.push(SoftBlob {
            x: puff.x + puff.vx * s,
            y: puff.y + puff.vy * s,
            radius: puff.from + (puff.to - puff.from) * ease_out(age / puff.life),
            alpha: strength,
        });
    }

    if t < 330.0 {
        let strength = (t / 25.0).min(1.0)
            * if t < 160.0 {
                1.0
            } else {
                1.0 - (t - 160.0) / 170.0
            };
        if strength > 0.002 {
            for glow in &burst.glows {
                out.glows.push(SoftEllipse {
                    x: glow.x,
                    y: glow.y,
                    rx: glow.rx,
                    ry: glow.ry,
                    alpha: (0.42 * strength).clamp(0.0, 1.0),
                });
            }
        }
    }

    for wave in &burst.shockwaves {
        if t < 0.0 || t >= wave.life {
            continue;
        }
        let p = (t / wave.life).clamp(0.0, 1.0);
        let inv = 1.0 - p;
        let alpha = wave.peak_alpha * inv * inv;
        if alpha <= 0.002 {
            continue;
        }
        out.shockwaves.push(ShockwaveSample {
            x: wave.x,
            y: wave.y,
            radius: wave.from_radius + (wave.to_radius - wave.from_radius) * ease_out(p),
            stroke_width: 2.4 * (1.0 - 0.72 * p),
            color: mix_rgb(CREAM, ORANGE, p),
            alpha,
        });
    }

    for ball in &burst.balls {
        let age = t - ball.delay;
        if age <= 0.0 || age >= 330.0 {
            continue;
        }
        let strength = (age / 12.0).min(1.0)
            * if age < 200.0 {
                1.0
            } else {
                1.0 - (age - 200.0) / 130.0
            };
        if strength <= 0.002 {
            continue;
        }
        let expand = 0.2 + 0.8 * ease_out(age / 70.0);
        let shrink = if age < 170.0 {
            1.0
        } else {
            1.0 - 0.6 * ((age - 170.0) / 160.0)
        };
        let frac = age / 330.0;
        let rise = 16.0 * frac * frac;
        out.fireballs.push(SoftBlob {
            x: ball.x + ball.drift * frac,
            y: ball.y - rise,
            radius: ball.radius * expand * shrink,
            alpha: strength.clamp(0.0, 1.0),
        });
    }

    for ember in &burst.embers {
        let age = t - ember.start;
        if age < 0.0 || age > ember.life {
            continue;
        }
        let strength = (0.6
            * (age / 40.0)
                .min(1.0)
                .min((ember.life - age) / (ember.life * 0.6).max(1.0)))
        .clamp(0.0, 1.0);
        if strength <= 0.002 {
            continue;
        }
        let s = age / 1000.0;
        out.embers.push(SoftBlob {
            x: ember.x + ember.vx * s,
            y: ember.y + ember.vy * s,
            radius: ember.radius,
            alpha: strength,
        });
    }

    let flash_spec = match mode {
        BurstMode::Full if (8.0..70.0).contains(&t) => {
            let p = (t - 8.0) / 62.0;
            Some((5.0 + 14.0 * p, (1.0 - p).clamp(0.0, 1.0)))
        }
        BurstMode::Reduced if t < 200.0 => {
            let p = (t / 200.0).clamp(0.0, 1.0);
            Some((8.0 + 10.0 * ease_out(p), (0.55 * (1.0 - p)).clamp(0.0, 1.0)))
        }
        _ => None,
    };
    if let Some((radius, alpha)) = flash_spec {
        for &(x, y) in &burst.flashes {
            out.flashes.push(SoftBlob {
                x,
                y,
                radius,
                alpha,
            });
        }
    }

    for piece in &burst.pieces {
        eval_shard(piece, t, &PIECE_PHYSICS, &mut out.shards);
    }
    for bit in &burst.debris {
        eval_shard(bit, t, &DEBRIS_PHYSICS, &mut out.shards);
    }

    for spark in &burst.sparks {
        let age = t - 25.0;
        if age < 0.0 || t > spark.life {
            continue;
        }
        let frac = (t / spark.life).clamp(0.0, 1.0);
        let reach = spark.speed * 0.24 * (1.0 - (-age / 240.0).exp());
        let tail = (reach - spark.length * (1.0 - 0.6 * frac)).max(0.0);
        let alpha = ((age / 20.0).min(1.0) * (1.0 - frac * frac)).clamp(0.0, 1.0);
        if alpha <= 0.002 {
            continue;
        }
        out.sparks.push(SparkSample {
            x0: spark.x + spark.cos * tail,
            y0: spark.y + spark.sin * tail,
            x1: spark.x + spark.cos * reach,
            y1: spark.y + spark.sin * reach,
            color: mix_rgb([255.0, 255.0, 255.0], [255.0, 238.0, 195.0], frac),
            alpha,
        });
    }
}

/// Multi-burst explosion particle state engine.
#[derive(Clone, Debug, Default)]
pub struct ExplosionFx {
    bursts: Vec<ActiveBurst>,
}

impl ExplosionFx {
    pub fn new() -> Self {
        Self { bursts: Vec::new() }
    }

    /// Triggers a new burst over `lines` at `now` (supports concurrent overlapping bursts).
    pub fn burst(&mut self, lines: &[BurstLine], reduced_motion: bool, now: Instant) {
        if lines.is_empty() {
            return;
        }
        let mode = if reduced_motion {
            BurstMode::Reduced
        } else {
            BurstMode::Full
        };
        self.bursts.push(ActiveBurst {
            burst: build_burst(lines, mode),
            began: now,
            mode,
        });
    }

    /// Removes all bursts that have completed by `now`.
    pub fn prune(&mut self, now: Instant) {
        self.bursts.retain(|entry| entry.is_alive(now));
    }

    /// Returns true while any burst is still running at `now`.
    pub fn is_active(&self, now: Instant) -> bool {
        self.bursts.iter().any(|entry| entry.is_alive(now))
    }

    /// Evaluates every live burst at `now` into a pure render snapshot.
    pub fn sample_frame(&self, now: Instant) -> FrameSnapshot {
        let mut frame = FrameSnapshot::default();
        for entry in &self.bursts {
            let t = entry.elapsed_ms(now);
            if t < entry.duration_ms() {
                evaluate_burst(&entry.burst, entry.mode, t, &mut frame);
            }
        }
        frame
    }
}

// ---------------------------------------------------------------------------
// Non-interactive GPUI canvas overlay painter
// ---------------------------------------------------------------------------

fn rgb_alpha(rgb: [f32; 3], alpha: f32) -> Hsla {
    Rgba {
        r: (rgb[0] / 255.0).clamp(0.0, 1.0),
        g: (rgb[1] / 255.0).clamp(0.0, 1.0),
        b: (rgb[2] / 255.0).clamp(0.0, 1.0),
        a: alpha.clamp(0.0, 1.0),
    }
    .into()
}

fn paint_path(pb: PathBuilder, color: Hsla, window: &mut Window) {
    let Ok(path) = pb.build() else {
        return;
    };
    window.paint_path(path, color);
}

fn glow_shadow(color: Hsla, blur_radius: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(blur_radius.max(0.5)),
        spread_radius: px(0.0),
        inset: false,
    }
}

fn centered_bounds(origin: Point<Pixels>, cx: f32, cy: f32, rx: f32, ry: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(
            px(f32::from(origin.x) + cx - rx),
            px(f32::from(origin.y) + cy - ry),
        ),
        size(px(rx * 2.0), px(ry * 2.0)),
    )
}

fn paint_soft_ellipse(glow: &SoftEllipse, origin: Point<Pixels>, window: &mut Window) {
    if glow.rx <= 0.0 || glow.ry <= 0.0 || glow.alpha <= 0.002 {
        return;
    }
    let rx = (glow.rx * 0.65).max(1.0);
    let ry = (glow.ry * 0.55).max(1.0);
    window.paint_drop_shadows(
        centered_bounds(origin, glow.x, glow.y, rx, ry),
        Corners::all(px(rx.min(ry))),
        &[
            glow_shadow(
                rgb_alpha([200.0, 40.0, 5.0], glow.alpha * 0.55),
                glow.ry * 0.75,
            ),
            glow_shadow(rgb_alpha([255.0, 80.0, 15.0], glow.alpha), glow.ry * 0.4),
        ],
    );
}

fn paint_shockwave(wave: &ShockwaveSample, origin: Point<Pixels>, window: &mut Window) {
    if wave.radius <= 0.0 || wave.stroke_width <= 0.0 || wave.alpha <= 0.002 {
        return;
    }
    let r = wave.radius;
    window.paint_quad(quad(
        centered_bounds(origin, wave.x, wave.y, r, r),
        Corners::all(px(r)),
        transparent_black(),
        Edges::all(px(wave.stroke_width)),
        rgb_alpha(wave.color, wave.alpha),
        BorderStyle::Solid,
    ));
}

fn paint_layers(
    blob: &SoftBlob,
    layers: &[(f32, f32, [f32; 3], f32)],
    origin: Point<Pixels>,
    window: &mut Window,
) {
    if blob.radius <= 0.0 || blob.alpha <= 0.002 {
        return;
    }
    for &(core_k, blur_k, rgb, alpha_k) in layers {
        let core = blob.radius * core_k;
        let color = rgb_alpha(rgb, blob.alpha * alpha_k);
        if core <= 0.0 || color.a <= 0.002 {
            continue;
        }
        window.paint_drop_shadows(
            centered_bounds(origin, blob.x, blob.y, core, core),
            Corners::all(px(core)),
            &[glow_shadow(color, blob.radius * blur_k)],
        );
    }
}

const SMOKE_LAYERS: [(f32, f32, [f32; 3], f32); 1] = [(0.55, 0.65, [140.0, 112.0, 100.0], 1.0)];
const EMBER_LAYERS: [(f32, f32, [f32; 3], f32); 1] = [(0.55, 0.60, [255.0, 170.0, 70.0], 1.0)];
const FIREBALL_LAYERS: [(f32, f32, [f32; 3], f32); 3] = [
    (0.62, 0.55, [215.0, 50.0, 10.0], 0.52),
    (0.44, 0.36, [255.0, 150.0, 35.0], 0.88),
    (0.24, 0.20, [255.0, 248.0, 210.0], 1.0),
];
const FLASH_LAYERS: [(f32, f32, [f32; 3], f32); 2] = [
    (0.55, 0.65, [255.0, 235.0, 160.0], 0.65),
    (0.28, 0.28, [255.0, 255.0, 245.0], 1.0),
];

fn paint_shard(shard: &ShardSample, origin: Point<Pixels>, window: &mut Window) {
    if shard.alpha <= 0.002 || shard.size <= 0.0 {
        return;
    }
    let color = rgb_alpha(shard.color, shard.alpha);
    let half = shard.size * 0.5;
    let cx = f32::from(origin.x) + shard.x;
    let cy = f32::from(origin.y) + shard.y;
    let (sin_a, cos_a) = shard.angle.sin_cos();
    let dx1 = half * cos_a - half * sin_a;
    let dy1 = half * sin_a + half * cos_a;
    let dx2 = -half * cos_a - half * sin_a;
    let dy2 = -half * sin_a + half * cos_a;
    let mut pb = PathBuilder::fill();
    pb.move_to(point(px(cx + dx1), px(cy + dy1)));
    pb.line_to(point(px(cx + dx2), px(cy + dy2)));
    pb.line_to(point(px(cx - dx1), px(cy - dy1)));
    pb.line_to(point(px(cx - dx2), px(cy - dy2)));
    pb.close();
    paint_path(pb, color, window);
}

fn paint_spark(spark: &SparkSample, origin: Point<Pixels>, window: &mut Window) {
    if spark.alpha <= 0.002 {
        return;
    }
    let ox = f32::from(origin.x);
    let oy = f32::from(origin.y);
    let mut pb = PathBuilder::stroke(px(1.3)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: 1.3,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }));
    pb.move_to(point(px(ox + spark.x0), px(oy + spark.y0)));
    pb.line_to(point(px(ox + spark.x1), px(oy + spark.y1)));
    paint_path(pb, rgb_alpha(spark.color, spark.alpha), window);
}

fn paint_frame(frame: &FrameSnapshot, bounds: Bounds<Pixels>, window: &mut Window) {
    let origin = bounds.origin;
    window.paint_layer(|window| {
        for puff in &frame.smoke {
            paint_layers(puff, &SMOKE_LAYERS, origin, window);
        }
        for glow in &frame.glows {
            paint_soft_ellipse(glow, origin, window);
        }
        for wave in &frame.shockwaves {
            paint_shockwave(wave, origin, window);
        }
        for ball in &frame.fireballs {
            paint_layers(ball, &FIREBALL_LAYERS, origin, window);
        }
        for ember in &frame.embers {
            paint_layers(ember, &EMBER_LAYERS, origin, window);
        }
        for flash in &frame.flashes {
            paint_layers(flash, &FLASH_LAYERS, origin, window);
        }
        for shard in &frame.shards {
            paint_shard(shard, origin, window);
        }
        for spark in &frame.sparks {
            paint_spark(spark, origin, window);
        }
    });
}

/// Returns a full-window non-interactive GPUI canvas element painting `frame`.
///
/// `Canvas` installs no hitbox, so pointer and keyboard events pass straight through.
pub fn overlay_view(frame: FrameSnapshot) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_frame(&frame, bounds, window),
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn sample_line() -> BurstLine {
        BurstLine {
            left: 126.0,
            top: 765.0,
            right: 146.0,
            bottom: 785.0,
        }
    }

    #[test]
    fn spawns_all_particle_layers_and_ignores_empty_lines() {
        let t0 = Instant::now();
        let mut fx = ExplosionFx::new();
        assert!(!fx.is_active(t0));

        // Empty lines must not create a phantom burst.
        fx.burst(&[], false, t0);
        assert!(!fx.is_active(t0));

        fx.burst(&[sample_line()], false, t0);
        assert!(fx.is_active(t0));
        assert_eq!(fx.bursts.len(), 1);
        let b = &fx.bursts[0].burst;
        assert!(!b.pieces.is_empty(), "expected thrown pieces");
        assert!(b.balls.len() >= 4, "expected fireballs");
        assert!(!b.glows.is_empty(), "expected heat glow");
        assert!(!b.shockwaves.is_empty(), "expected shockwave ring");
        assert!(!b.sparks.is_empty(), "expected radial sparks");
        assert!(!b.debris.is_empty(), "expected debris shards");
        assert!(!b.embers.is_empty(), "expected rising embers");
        assert!(!b.smoke.is_empty(), "expected smoke puffs");
        assert!(!b.flashes.is_empty(), "expected radial flash");
    }

    #[test]
    fn physics_step_over_time_advances_shockwave_flash_shards_sparks_embers_and_smoke() {
        let t0 = Instant::now();
        let mut fx = ExplosionFx::new();
        fx.burst(&[sample_line()], false, t0);

        // At 30 ms: flash active, shockwave expanding, fireballs & sparks alive, smoke not started yet.
        let f30 = fx.sample_frame(t0 + Duration::from_millis(30));
        assert_eq!(f30.flashes.len(), 1, "flash should be active in 8..70 ms");
        assert_eq!(f30.shockwaves.len(), 1);
        assert!(!f30.fireballs.is_empty());
        assert!(!f30.sparks.is_empty());
        assert!(!f30.shards.is_empty());
        assert!(f30.smoke.is_empty(), "smoke starts at 170..330 ms");

        // At 120 ms: flash finished, shockwave expanded and faded, shards moved & rotated.
        let f120 = fx.sample_frame(t0 + Duration::from_millis(120));
        assert!(f120.flashes.is_empty());
        assert_eq!(f120.shockwaves.len(), 1);
        assert!(f120.shockwaves[0].radius > f30.shockwaves[0].radius);
        assert!(f120.shockwaves[0].alpha < f30.shockwaves[0].alpha);
        assert_ne!(f120.shards[0].x, f30.shards[0].x);
        assert_ne!(f120.shards[0].angle, f30.shards[0].angle);

        // At 350 ms: fireballs & glows finished (>330 ms), embers & smoke puffs rising.
        let f350 = fx.sample_frame(t0 + Duration::from_millis(350));
        assert!(f350.fireballs.is_empty() && f350.glows.is_empty());
        assert!(!f350.embers.is_empty() && !f350.smoke.is_empty());

        // At 600 ms: smoke puffs have expanded & risen compared to 350 ms.
        let f600 = fx.sample_frame(t0 + Duration::from_millis(600));
        assert!(!f600.smoke.is_empty());
        let avg_y_350: f32 = f350.smoke.iter().map(|s| s.y).sum::<f32>() / f350.smoke.len() as f32;
        let avg_y_600: f32 = f600.smoke.iter().map(|s| s.y).sum::<f32>() / f600.smoke.len() as f32;
        let avg_r_350: f32 =
            f350.smoke.iter().map(|s| s.radius).sum::<f32>() / f350.smoke.len() as f32;
        let avg_r_600: f32 =
            f600.smoke.iter().map(|s| s.radius).sum::<f32>() / f600.smoke.len() as f32;
        assert!(avg_y_600 < avg_y_350, "smoke must rise upward");
        assert!(avg_r_600 > avg_r_350, "smoke puffs must expand");
    }

    #[test]
    fn ballistic_thrown_physics_applies_drag_and_gravity() {
        let (x1, y1) = thrown(100.0, 200.0, 200.0, -100.0, 0.1, 0.4, 300.0);
        let (x2, y2) = thrown(100.0, 200.0, 200.0, -100.0, 0.5, 0.4, 300.0);
        // Drag reduces horizontal speed below linear 200 * s.
        assert!(x1 > 100.0 && x1 < 100.0 + 200.0 * 0.1);
        assert!(x2 > x1 && x2 < 100.0 + 200.0 * 0.5);
        // Gravity bends upward launch back down over time.
        assert!(y1 < 200.0);
        assert!(y2 > y1);
    }

    #[test]
    fn reduced_motion_uses_minimal_non_flying_fallback_and_finishes_quickly() {
        let t0 = Instant::now();
        let mut fx = ExplosionFx::new();
        fx.burst(&[sample_line()], true, t0);

        assert!(fx.is_active(t0));
        let f50 = fx.sample_frame(t0 + Duration::from_millis(50));
        assert_eq!(f50.shockwaves.len(), 1);
        assert_eq!(f50.flashes.len(), 1);
        assert!(f50.shards.is_empty() && f50.sparks.is_empty());
        assert!(f50.fireballs.is_empty() && f50.smoke.is_empty() && f50.embers.is_empty());

        let settled = t0 + Duration::from_millis(REDUCED_DURATION_MS as u64 + 10);
        assert!(!fx.is_active(settled));
        fx.prune(settled);
        assert!(fx.bursts.is_empty());
    }

    #[test]
    fn multi_burst_and_clean_auto_expiry() {
        let t0 = Instant::now();
        let mut fx = ExplosionFx::new();
        fx.burst(&[sample_line()], false, t0);
        fx.burst(
            &[BurstLine {
                left: 400.0,
                top: 300.0,
                right: 460.0,
                bottom: 324.0,
            }],
            false,
            t0 + Duration::from_millis(500),
        );
        assert_eq!(fx.bursts.len(), 2);

        // At 1400 ms: first burst expired (>1300 ms), second burst (900 ms old) still active.
        let t1 = t0 + Duration::from_millis(1400);
        assert!(fx.is_active(t1));
        fx.prune(t1);
        assert_eq!(fx.bursts.len(), 1);

        // At 1900 ms: second burst expired (1400 ms old); engine settles cleanly.
        let t2 = t0 + Duration::from_millis(1900);
        assert!(!fx.is_active(t2));
        let empty = fx.sample_frame(t2);
        assert_eq!(empty, FrameSnapshot::default());
        fx.prune(t2);
        assert!(fx.bursts.is_empty());
    }

    #[gpui::test]
    fn overlay_view_paints_all_explosion_phases_and_linkedin_blowup_triggers_fx(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{
            Context, IntoElement, Modifiers, MouseMoveEvent, Render, VisualTestContext, Window,
            div, prelude::*,
        };

        // 1. Exercise every GPUI paint helper (flash, shockwave, glow, fireballs, shards, sparks,
        //    embers, smoke) through a real GPUI window paint pass.
        struct FxHarness {
            frame: FrameSnapshot,
        }
        impl Render for FxHarness {
            fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .relative()
                    .size_full()
                    .child(overlay_view(self.frame.clone()))
            }
        }

        let t0 = Instant::now();
        let mut fx = ExplosionFx::new();
        fx.burst(&[sample_line()], false, t0);

        let harness_window = cx.add_window(|_w, _cx| FxHarness {
            frame: fx.sample_frame(t0 + Duration::from_millis(30)),
        });
        let mut vcx = VisualTestContext::from_window(harness_window.into(), cx);
        vcx.run_until_parked();

        for ms in [180_u64, 380] {
            let next_frame = fx.sample_frame(t0 + Duration::from_millis(ms));
            harness_window
                .update(&mut vcx, |view, _w, cx| {
                    view.frame = next_frame;
                    cx.notify();
                })
                .expect("update fx harness");
            vcx.run_until_parked();
        }

        // 2. Drive the real Runaway LinkedIn button through 6 flees + blowup in AppWindow and
        //    verify ExplosionFx activates at the button's position and settles after DURATION_MS.
        cx.update(crate::app::init);
        let prefs = crate::prefs::Prefs {
            sound: false,
            linkedin_joke: true,
            ..Default::default()
        };
        let win_w = 1280.0_f32;
        let win_h = 807.0_f32;
        let win = cx
            .update(|app_cx| {
                crate::app::open_window(
                    app_cx,
                    crate::app::Launch {
                        markdown: "LinkedIn boom test.".into(),
                        prefs,
                        size: size(px(win_w), px(win_h)),
                    },
                )
            })
            .expect("app window should open");
        let mut app_vcx = VisualTestContext::from_window(win.into(), cx);
        app_vcx.run_until_parked();

        // Chase the LinkedIn button through 6 escapes, then a 7th approach triggers BlownUp -> ExplosionFx.
        for step in 0..7 {
            let pos = win
                .update(&mut app_vcx, |view, w, cx| {
                    let now = cx.background_executor().now();
                    view.linkedin.position(w.viewport_size(), now)
                })
                .expect("read linkedin pos")
                .expect("linkedin visible before blowup");
            app_vcx.simulate_event(MouseMoveEvent {
                position: point(px(pos.0 + 10.0), px(win_h - pos.1 - 10.0)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            });
            app_vcx.run_until_parked();
            if step < 6 {
                app_vcx.executor().advance_clock(Duration::from_millis(320));
                app_vcx.run_until_parked();
            }
        }

        let (active_now, animating_now, visible_after) = win
            .update(&mut app_vcx, |view, w, cx| {
                let now = cx.background_executor().now();
                (
                    view.explosions.is_active(now),
                    view.snapshot(w, cx).animating,
                    view.linkedin.is_visible(false),
                )
            })
            .expect("inspect after blowup");
        assert!(active_now, "explosion FX must be active on blowup");
        assert!(
            animating_now,
            "window must report animating during explosion"
        );
        assert!(!visible_after, "LinkedIn button must hide after blowup");

        // Advance past DURATION_MS (1300 ms): explosion expires and stops cleanly.
        app_vcx
            .executor()
            .advance_clock(Duration::from_millis(1400));
        app_vcx.run_until_parked();
        let (active_later, animating_later) = win
            .update(&mut app_vcx, |view, w, cx| {
                let now = cx.background_executor().now();
                (
                    view.explosions.is_active(now),
                    view.snapshot(w, cx).animating,
                )
            })
            .expect("inspect after settle");
        assert!(!active_later, "explosion FX must expire after 1300 ms");
        assert!(!animating_later, "window must stop animating once settled");
    }
}
