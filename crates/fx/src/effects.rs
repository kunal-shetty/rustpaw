//! The v1 effect set. Every effect is a struct with `update(dt)` and `draw(frame)`, mirroring the
//! update/draw model of the pixelfx effects library (MIT). Effects are drawn live so they can
//! follow the cat or the cursor.

use crate::extra;
use crate::frame::{rgb, with_alpha, Frame};
use crate::particles::{Particle, Particles, Rng, Shape, HEART_BIG, STAR};
use std::f32::consts::TAU;

pub trait Effect: Send {
    /// Advance by `dt` seconds. Return false once finished.
    fn update(&mut self, dt: f32) -> bool;
    fn draw(&self, f: &mut Frame);
    /// Ask a looping effect to wind down (it may still play out).
    fn stop(&mut self);
    /// Move the effect's anchor (used when an effect follows something).
    fn offset(&mut self, dx: f32, dy: f32);
    /// Preferred frame rate while this effect is running.
    fn fps(&self) -> f32 {
        20.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectKind {
    /// magic: command bar opens
    SparkleBurst,
    /// magic: model thinking (looping)
    OrbitStars,
    /// UI: "..." thought bubble (looping)
    ThinkingDots,
    /// pickups: file grabbed
    Glint,
    /// pickups: coin-style pickup pop
    PickupPop,
    /// UI: task done
    Confetti,
    /// UI: petting
    Hearts,
    /// explosions (small): error / not found
    SmokePuff,
    /// transitions: opening a URL
    PortalSwirl,
    /// transitions: summon / dismiss
    Poof,
    /// weather (looping)
    Snow,
    /// weather (looping)
    Rain,
    /// sleeping (looping)
    Zzz,
    /// UI: surprise
    Exclaim,
    /// UI: question (looping)
    Question,
    /// UI: paw tap ripple
    PawRipple,
    /// seasonal: Diwali sparklers
    Sparklers,
    /// seasonal: Holi colours
    ColorBurst,
    /// pickups: spinning coin
    CoinSpin,
    /// impact: landing shockwave
    Shockwave,
    /// celebration: rockets burst into coloured stars
    Fireworks,
    /// celebration: a rainbow arc sweeps open
    Rainbow,
    /// impact: a lightning bolt strikes
    Zap,
    /// ambient: blinking fireflies (looping)
    Fireflies,
    /// cleanup: soap bubbles rise and pop
    Bubbles,
    /// music: notes bob upwards
    MusicNotes,
    /// weather: autumn leaves (looping)
    Leaves,
    /// phone: Wi-Fi arcs pulse (connected)
    Signal,
}

impl EffectKind {
    pub const ALL: [EffectKind; 28] = [
        EffectKind::SparkleBurst,
        EffectKind::OrbitStars,
        EffectKind::ThinkingDots,
        EffectKind::Glint,
        EffectKind::PickupPop,
        EffectKind::Confetti,
        EffectKind::Hearts,
        EffectKind::SmokePuff,
        EffectKind::PortalSwirl,
        EffectKind::Poof,
        EffectKind::Snow,
        EffectKind::Rain,
        EffectKind::Zzz,
        EffectKind::Exclaim,
        EffectKind::Question,
        EffectKind::PawRipple,
        EffectKind::Sparklers,
        EffectKind::ColorBurst,
        EffectKind::CoinSpin,
        EffectKind::Shockwave,
        EffectKind::Fireworks,
        EffectKind::Rainbow,
        EffectKind::Zap,
        EffectKind::Fireflies,
        EffectKind::Bubbles,
        EffectKind::MusicNotes,
        EffectKind::Leaves,
        EffectKind::Signal,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EffectKind::SparkleBurst => "sparkle_burst",
            EffectKind::OrbitStars => "orbit_stars",
            EffectKind::ThinkingDots => "thinking_dots",
            EffectKind::Glint => "glint",
            EffectKind::PickupPop => "pickup_pop",
            EffectKind::Confetti => "confetti",
            EffectKind::Hearts => "hearts",
            EffectKind::SmokePuff => "smoke_puff",
            EffectKind::PortalSwirl => "portal_swirl",
            EffectKind::Poof => "poof",
            EffectKind::Snow => "snow",
            EffectKind::Rain => "rain",
            EffectKind::Zzz => "zzz",
            EffectKind::Exclaim => "exclaim",
            EffectKind::Question => "question",
            EffectKind::PawRipple => "paw_ripple",
            EffectKind::Sparklers => "sparklers",
            EffectKind::ColorBurst => "color_burst",
            EffectKind::CoinSpin => "coin_spin",
            EffectKind::Shockwave => "shockwave",
            EffectKind::Fireworks => "fireworks",
            EffectKind::Rainbow => "rainbow",
            EffectKind::Zap => "zap",
            EffectKind::Fireflies => "fireflies",
            EffectKind::Bubbles => "bubbles",
            EffectKind::MusicNotes => "music_notes",
            EffectKind::Leaves => "leaves",
            EffectKind::Signal => "signal",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == s)
    }

    /// Build the effect anchored at (x, y) in a frame of size (w, h).
    pub fn spawn(self, x: f32, y: f32, w: i32, h: i32, seed: u32) -> Box<dyn Effect> {
        let mut rng = Rng::new(seed.wrapping_mul(2654435761).wrapping_add(self as u32 * 97 + 1));
        match self {
            EffectKind::SparkleBurst => Box::new(burst(&mut rng, x, y, 18, 40.0, 0.7, Shape::Plus, &GOLD, 0.9, 30.0)),
            EffectKind::Glint => Box::new(Glint { x, y, t: 0.0, dur: 0.6 }),
            EffectKind::PickupPop => Box::new(PickupPop::new(&mut rng, x, y)),
            EffectKind::Confetti => Box::new(confetti(&mut rng, x, y)),
            EffectKind::Hearts => Box::new(hearts(&mut rng, x, y)),
            EffectKind::SmokePuff => Box::new(smoke(&mut rng, x, y, 6, &SMOKE, 0.9)),
            EffectKind::Poof => Box::new(poof(&mut rng, x, y)),
            EffectKind::PortalSwirl => Box::new(Portal { x, y, t: 0.0, dur: 1.4, rng }),
            EffectKind::OrbitStars => Box::new(Orbit { x, y, t: 0.0, stopping: None }),
            EffectKind::ThinkingDots => Box::new(Dots { x, y, t: 0.0, stopping: false }),
            EffectKind::Snow => Box::new(Weather::snow(rng, w, h)),
            EffectKind::Rain => Box::new(Weather::rain(rng, w, h)),
            EffectKind::Zzz => Box::new(Zzz { x, y, t: 0.0, stopping: false, zs: Vec::new(), next: 0.0 }),
            EffectKind::Exclaim => Box::new(Mark { x, y, t: 0.0, dur: Some(0.9), rows: &EXCLAIM, stopping: false }),
            EffectKind::Question => Box::new(Mark { x, y, t: 0.0, dur: None, rows: &QUESTION, stopping: false }),
            EffectKind::PawRipple => Box::new(Ripple { x, y, t: 0.0, dur: 0.45, max: 9.0, color: 0xFFFFFF, flat: 0.45 }),
            EffectKind::Shockwave => Box::new(shockwave(&mut rng, x, y)),
            EffectKind::Sparklers => Box::new(Fountain { x, y, t: 0.0, dur: 1.6, p: Particles::new(70.0, 0.5), rng, acc: 0.0 }),
            EffectKind::ColorBurst => Box::new(holi(&mut rng, x, y)),
            EffectKind::CoinSpin => Box::new(Coin { x, y, t: 0.0, dur: 0.9 }),
            EffectKind::Fireworks => Box::new(extra::Fireworks::new(rng, x, y)),
            EffectKind::Rainbow => Box::new(extra::Rainbow::new(x, y)),
            EffectKind::Zap => Box::new(extra::Zap::new(rng, x, y)),
            EffectKind::Fireflies => Box::new(extra::Fireflies::new(rng, x, y)),
            EffectKind::Bubbles => Box::new(extra::Bubbles::new(rng, x, y)),
            EffectKind::MusicNotes => Box::new(extra::MusicNotes::new(rng, x, y)),
            EffectKind::Leaves => Box::new(extra::Leaves::new(rng, w, h)),
            EffectKind::Signal => Box::new(extra::Signal::new(x, y)),
        }
    }
}

// ---------- palettes ----------

pub static GOLD: [u32; 4] = [0xFFFFFFFF, 0xFFFFF3A0, 0xFFFFC23A, 0x00E07A10];
pub static PINK: [u32; 3] = [0xFFFF6B8B, 0xFFFF9AB0, 0x00FFC0D0];
pub static SMOKE: [u32; 3] = [0xE0C8C8C8, 0xA0909090, 0x00606060];
pub static CLOUD: [u32; 3] = [0xFFFFFFFF, 0xD0E8E8F0, 0x00C0C0D0];
pub static SPARK: [u32; 4] = [0xFFFFFFFF, 0xFFFFE680, 0xFFFF9A2A, 0x00B03000];
pub static SNOW: [u32; 2] = [0xF0FFFFFF, 0xF0FFFFFF];
pub static RAIN: [u32; 2] = [0xB09CC8FF, 0xB09CC8FF];
pub static WHITE: [u32; 2] = [0xFFFFFFFF, 0x00FFFFFF];
static CONFETTI: [[u32; 2]; 6] = [
    [0xFFFF5A5A, 0x00FF5A5A],
    [0xFFFFD23A, 0x00FFD23A],
    [0xFF4ADE80, 0x004ADE80],
    [0xFF5AB4FF, 0x005AB4FF],
    [0xFFC07AFF, 0x00C07AFF],
    [0xFFFF8AD8, 0x00FF8AD8],
];
static HOLI: [[u32; 3]; 5] = [
    [0xFFFF2D87, 0xB0FF2D87, 0x00FF2D87],
    [0xFFFFD000, 0xB0FFD000, 0x00FFD000],
    [0xFF00C2A8, 0xB000C2A8, 0x0000C2A8],
    [0xFF7A3CFF, 0xB07A3CFF, 0x007A3CFF],
    [0xFFFF7A00, 0xB0FF7A00, 0x00FF7A00],
];

const EXCLAIM: [&str; 9] = ["ooo", "o#o", "o#o", "o#o", "o#o", "ooo", "ooo", "o#o", "ooo"];
const QUESTION: [&str; 9] = [
    "ooooo.", "o###oo", "oooo#o", "..o##o", ".o#oo.", ".o#o..", ".ooo..", ".o#o..", ".ooo..",
];
const ZGLYPH: [&str; 4] = ["####", "..#.", ".#..", "####"];
const ZSMALL: [&str; 3] = ["###", ".#.", "###"];

// ---------- generic particle effect ----------

pub struct Burst {
    pub p: Particles,
}

impl Effect for Burst {
    fn update(&mut self, dt: f32) -> bool {
        self.p.update(dt);
        self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        self.p.draw(f)
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.p.offset(dx, dy)
    }
}

#[allow(clippy::too_many_arguments)]
fn burst(rng: &mut Rng, x: f32, y: f32, n: usize, speed: f32, life: f32, shape: Shape, ramp: &'static [u32], glow: f32, gravity: f32) -> Burst {
    let mut p = Particles::new(gravity, 2.0);
    for i in 0..n {
        let a = i as f32 / n as f32 * TAU + rng.range(-0.2, 0.2);
        let s = speed * rng.range(0.4, 1.0);
        p.push(Particle::new(x, y, a.cos() * s, a.sin() * s, life * rng.range(0.6, 1.0), shape, ramp).glow(glow));
    }
    Burst { p }
}

fn confetti(rng: &mut Rng, x: f32, y: f32) -> Burst {
    let mut p = Particles::new(60.0, 1.6);
    for _ in 0..34 {
        let a = rng.range(-2.6, -0.5);
        let s = rng.range(35.0, 80.0);
        let ramp: &'static [u32] = &CONFETTI[(rng.next_u32() % 6) as usize];
        p.push(Particle::new(x, y, a.cos() * s, a.sin() * s, rng.range(1.1, 1.8), Shape::Strip, ramp).sway(6.0, rng.range(0.0, 6.0)));
    }
    Burst { p }
}

fn hearts(rng: &mut Rng, x: f32, y: f32) -> Burst {
    let mut p = Particles::new(-6.0, 0.4);
    for i in 0..5 {
        let mut q = Particle::new(x + rng.range(-8.0, 8.0), y + rng.range(-2.0, 4.0), 0.0, -rng.range(10.0, 18.0), 1.2 + i as f32 * 0.12, Shape::Heart, &PINK)
            .sway(5.0, rng.range(0.0, 6.0))
            .glow(0.25);
        q.life += i as f32 * 0.05;
        p.push(q);
    }
    Burst { p }
}

fn smoke(rng: &mut Rng, x: f32, y: f32, n: usize, ramp: &'static [u32], life: f32) -> Burst {
    let mut p = Particles::new(-12.0, 1.5);
    for _ in 0..n {
        p.push(
            Particle::new(x + rng.range(-3.0, 3.0), y + rng.range(-2.0, 2.0), rng.range(-8.0, 8.0), rng.range(-14.0, -4.0), life * rng.range(0.6, 1.0), Shape::Circle(1), ramp)
                .grow(rng.range(1.0, 2.5)),
        );
    }
    Burst { p }
}

fn poof(rng: &mut Rng, x: f32, y: f32) -> Burst {
    let mut p = Particles::new(0.0, 5.0);
    for i in 0..10 {
        let a = i as f32 / 10.0 * TAU;
        let s = rng.range(25.0, 40.0);
        p.push(Particle::new(x, y, a.cos() * s, a.sin() * s * 0.6, rng.range(0.35, 0.55), Shape::Circle(2), &CLOUD).grow(1.5));
    }
    p.push(Particle::new(x, y, 0.0, 0.0, 0.3, Shape::Circle(4), &CLOUD).grow(2.0));
    Burst { p }
}

fn holi(rng: &mut Rng, x: f32, y: f32) -> Burst {
    let mut p = Particles::new(-4.0, 2.2);
    for _ in 0..26 {
        let a = rng.range(0.0, TAU);
        let s = rng.range(15.0, 55.0);
        let ramp: &'static [u32] = &HOLI[(rng.next_u32() % 5) as usize];
        p.push(Particle::new(x, y, a.cos() * s, a.sin() * s * 0.7, rng.range(0.8, 1.3), Shape::Circle(1), ramp).grow(rng.range(0.5, 2.0)));
    }
    Burst { p }
}

fn shockwave(rng: &mut Rng, x: f32, y: f32) -> Burst {
    let mut p = Particles::new(80.0, 3.0);
    for _ in 0..8 {
        let dir = if rng.f() < 0.5 { -1.0 } else { 1.0 };
        p.push(Particle::new(x + dir * rng.range(2.0, 5.0), y, dir * rng.range(15.0, 35.0), -rng.range(8.0, 25.0), rng.range(0.3, 0.5), Shape::Dot, &SMOKE));
    }
    Burst { p }
}

// ---------- custom effects ----------

/// A four-point star that flares and fades.
struct Glint {
    x: f32,
    y: f32,
    t: f32,
    dur: f32,
}

impl Effect for Glint {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.t < self.dur
    }
    fn draw(&self, f: &mut Frame) {
        let k = self.t / self.dur;
        let len = ((1.0 - (2.0 * k - 1.0).abs()) * 6.0).round() as i32;
        let (x, y) = (self.x.round() as i32, self.y.round() as i32);
        let c = with_alpha(0xFFFFFFFF, 1.0 - k * 0.5);
        let warm = with_alpha(0xFFFFE680, 1.0 - k * 0.5);
        f.put(x, y, c);
        for i in 1..=len {
            let cc = if i > len / 2 { warm } else { c };
            f.put(x + i, y, cc);
            f.put(x - i, y, cc);
            f.put(x, y + i, cc);
            f.put(x, y - i, cc);
        }
        for i in 1..=len / 3 {
            f.put(x + i, y + i, warm);
            f.put(x - i, y - i, warm);
            f.put(x + i, y - i, warm);
            f.put(x - i, y + i, warm);
        }
        f.glow_blob(x, y, 4, 0xFFF0B0, 1.0 - k);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        24.0
    }
}

/// Expanding ring plus a few rising sparkles.
struct PickupPop {
    x: f32,
    y: f32,
    t: f32,
    p: Particles,
}

impl PickupPop {
    fn new(rng: &mut Rng, x: f32, y: f32) -> Self {
        let mut p = Particles::new(-20.0, 1.0);
        for _ in 0..7 {
            p.push(Particle::new(x + rng.range(-5.0, 5.0), y + rng.range(-2.0, 2.0), rng.range(-6.0, 6.0), -rng.range(14.0, 30.0), rng.range(0.5, 0.8), Shape::Plus, &GOLD).glow(0.8));
        }
        PickupPop { x, y, t: 0.0, p }
    }
}

impl Effect for PickupPop {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.p.update(dt);
        self.t < 0.8 || self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        if self.t < 0.35 {
            let k = self.t / 0.35;
            let r = 2.0 + k * 9.0;
            f.ring(self.x as i32, self.y as i32, r, r, with_alpha(0xFFFFE07A, 1.0 - k));
        }
        self.p.draw(f);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        self.p.offset(dx, dy);
    }
}

/// A swirling oval portal: spiral particles drawn inward, with a glowing rim.
struct Portal {
    x: f32,
    y: f32,
    t: f32,
    dur: f32,
    rng: Rng,
}

impl Effect for Portal {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        let _ = self.rng.f();
        self.t < self.dur
    }
    fn draw(&self, f: &mut Frame) {
        let k = self.t / self.dur;
        let open = if k < 0.25 { k / 0.25 } else if k > 0.8 { (1.0 - k) / 0.2 } else { 1.0 };
        let rx = 9.0 * open;
        let ry = 13.0 * open;
        let (cx, cy) = (self.x.round() as i32, self.y.round() as i32);
        // filled dark core
        for dy in -(ry as i32)..=(ry as i32) {
            for dx in -(rx as i32)..=(rx as i32) {
                let e = (dx as f32 / rx.max(0.1)).powi(2) + (dy as f32 / ry.max(0.1)).powi(2);
                if e <= 1.0 {
                    let c = if e > 0.7 { 0xE07A3CFF } else if e > 0.4 { 0xD03A1C8F } else { 0xC0140A3A };
                    f.put(cx + dx, cy + dy, c);
                }
            }
        }
        f.ring(cx, cy, rx, ry, 0xFFB8F2FF);
        f.ring(cx, cy, rx + 1.0, ry + 1.0, 0x80C07AFF);
        // spiral arms
        for arm in 0..3 {
            for i in 0..10 {
                let r = i as f32 / 10.0;
                let a = self.t * 7.0 + arm as f32 * TAU / 3.0 + r * 4.0;
                let px = cx + (a.cos() * rx * r) as i32;
                let py = cy + (a.sin() * ry * r) as i32;
                f.put(px, py, with_alpha(0xFF9AF0FF, 1.0 - r * 0.5));
            }
        }
        f.glow_blob(cx, cy, (rx + 3.0) as i32, 0x7A3CFF, open * 0.7);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        24.0
    }
}

/// Three stars orbiting an anchor; loops until stopped.
struct Orbit {
    x: f32,
    y: f32,
    t: f32,
    stopping: Option<f32>,
}

impl Effect for Orbit {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        match &mut self.stopping {
            Some(s) => {
                *s -= dt;
                *s > 0.0
            }
            None => true,
        }
    }
    fn draw(&self, f: &mut Frame) {
        let fade = self.stopping.map(|s| (s / 0.3).clamp(0.0, 1.0)).unwrap_or(1.0);
        for i in 0..3 {
            let a = self.t * 3.0 + i as f32 * TAU / 3.0;
            let px = self.x + a.cos() * 13.0;
            let py = self.y + a.sin() * 4.0;
            let front = a.sin() > 0.0;
            let c = if front { 0xFFFFE680 } else { 0xA0FFC23A };
            if front {
                f.glyph(px as i32 - 2, py as i32 - 2, &STAR, with_alpha(c, fade), with_alpha(c, fade));
            } else {
                f.put(px as i32, py as i32, with_alpha(c, fade));
                f.put(px as i32 + 1, py as i32, with_alpha(c, fade * 0.6));
            }
            f.glow(px as i32, py as i32, 0xFFE680, 0.8 * fade);
        }
    }
    fn stop(&mut self) {
        if self.stopping.is_none() {
            self.stopping = Some(0.3);
        }
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        15.0
    }
}

/// A small thought cloud with three bouncing dots.
struct Dots {
    x: f32,
    y: f32,
    t: f32,
    stopping: bool,
}

impl Effect for Dots {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        !self.stopping
    }
    fn draw(&self, f: &mut Frame) {
        let (x, y) = (self.x.round() as i32, self.y.round() as i32);
        let w = 15;
        let h = 7;
        let ol = 0xFF3B1F12;
        f.fill_rect(x - w / 2, y - h / 2, w, h, 0xFFFFFFFF);
        // outline with notched corners
        for i in (x - w / 2 + 1)..(x + w / 2) {
            f.put(i, y - h / 2 - 1, ol);
            f.put(i, y + h / 2 + 1, ol);
        }
        for j in (y - h / 2)..=(y + h / 2) {
            f.put(x - w / 2 - 1, j, ol);
            f.put(x + w / 2 + 1, j, ol);
        }
        f.put(x - w / 2, y - h / 2, ol);
        f.put(x + w / 2, y - h / 2, ol);
        f.put(x - w / 2, y + h / 2, ol);
        f.put(x + w / 2, y + h / 2, ol);
        // little trailing bubbles
        f.fill_rect(x - 3, y + h / 2 + 3, 2, 2, 0xFFFFFFFF);
        f.put(x - 5, y + h / 2 + 6, 0xFFFFFFFF);
        for i in 0..3 {
            let bounce = ((self.t * 6.0 - i as f32 * 0.8).sin() * 1.5).round() as i32;
            f.fill_rect(x - 5 + i * 4, y - 1 + bounce.min(0), 2, 2, ol);
        }
    }
    fn stop(&mut self) {
        self.stopping = true;
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        12.0
    }
}

/// Snow or rain across the whole frame.
struct Weather {
    p: Particles,
    rng: Rng,
    w: i32,
    h: i32,
    rain: bool,
    acc: f32,
    stopping: bool,
}

impl Weather {
    fn snow(rng: Rng, w: i32, h: i32) -> Self {
        let mut s = Weather { p: Particles::new(0.0, 0.0), rng, w, h, rain: false, acc: 0.0, stopping: false };
        for _ in 0..(w / 10) {
            let y = s.rng.range(0.0, h as f32);
            s.flake(y);
        }
        s
    }
    fn rain(rng: Rng, w: i32, h: i32) -> Self {
        Weather { p: Particles::new(0.0, 0.0), rng, w, h, rain: true, acc: 0.0, stopping: false }
    }
    fn flake(&mut self, y: f32) {
        let x = self.rng.range(0.0, self.w as f32);
        if self.rain {
            self.p.push(Particle::new(x, y, -8.0, self.rng.range(110.0, 150.0), 3.0, Shape::Streak(3), &RAIN));
        } else {
            let shape = if self.rng.f() < 0.2 { Shape::Plus } else { Shape::Dot };
            self.p.push(Particle::new(x, y, 0.0, self.rng.range(6.0, 13.0), 30.0, shape, &SNOW).sway(4.0, self.rng.range(0.0, 6.0)));
        }
    }
}

impl Effect for Weather {
    fn update(&mut self, dt: f32) -> bool {
        self.p.update(dt);
        let h = self.h as f32;
        self.p.ps.retain(|q| q.y < h + 2.0);
        if !self.stopping {
            let rate = if self.rain { self.w as f32 * 0.25 } else { self.w as f32 * 0.025 };
            self.acc += dt * rate;
            while self.acc >= 1.0 {
                self.acc -= 1.0;
                self.flake(-2.0);
            }
        }
        !self.stopping || self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        self.p.draw(f)
    }
    fn stop(&mut self) {
        self.stopping = true;
        // let what is on screen melt away within a couple of seconds
        for (i, p) in self.p.ps.iter_mut().enumerate() {
            p.life = p.life.min(0.5 + (i % 7) as f32 * 0.25);
        }
    }
    fn offset(&mut self, _dx: f32, _dy: f32) {}
    fn fps(&self) -> f32 {
        if self.rain {
            15.0
        } else {
            8.0
        }
    }
}

/// Zzz letters drifting up and right.
struct Zzz {
    x: f32,
    y: f32,
    t: f32,
    stopping: bool,
    zs: Vec<(f32, f32, f32, bool)>,
    next: f32,
}

impl Effect for Zzz {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.next -= dt;
        if self.next <= 0.0 && !self.stopping {
            let big = self.zs.len() % 2 == 0;
            self.zs.push((self.x, self.y, 0.0, big));
            self.next = 1.1;
        }
        for z in &mut self.zs {
            z.2 += dt;
            z.0 += 5.0 * dt;
            z.1 -= 7.0 * dt;
        }
        self.zs.retain(|z| z.2 < 2.4);
        !self.stopping || !self.zs.is_empty()
    }
    fn draw(&self, f: &mut Frame) {
        for (x, y, age, big) in &self.zs {
            let a = 1.0 - (age / 2.4);
            let wob = ((age * 3.0).sin() * 1.5) as i32;
            let c = with_alpha(0xFFFFFFFF, a);
            let o = with_alpha(0xFF3B5A8F, a);
            let rows: &[&str] = if *big { &ZGLYPH } else { &ZSMALL };
            // dark backing so it reads on light wallpapers
            for (j, row) in rows.iter().enumerate() {
                for (i, ch) in row.chars().enumerate() {
                    if ch == '#' {
                        f.put(*x as i32 + wob + i as i32 + 1, *y as i32 + j as i32 + 1, o);
                    }
                }
            }
            f.glyph(*x as i32 + wob, *y as i32, rows, c, c);
        }
    }
    fn stop(&mut self) {
        self.stopping = true;
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        for z in &mut self.zs {
            z.0 += dx;
            z.1 += dy;
        }
    }
    fn fps(&self) -> f32 {
        6.0
    }
}

/// "!" or "?" popping above the cat.
struct Mark {
    x: f32,
    y: f32,
    t: f32,
    dur: Option<f32>,
    rows: &'static [&'static str],
    stopping: bool,
}

impl Effect for Mark {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        if self.stopping {
            return false;
        }
        self.dur.map(|d| self.t < d).unwrap_or(true)
    }
    fn draw(&self, f: &mut Frame) {
        let pop = if self.t < 0.12 { -4 } else if self.t < 0.2 { -1 } else { 0 };
        let bob = if self.dur.is_none() { ((self.t * 4.0).sin() * 1.2).round() as i32 } else { 0 };
        let w = self.rows[0].len() as i32;
        let c = if self.rows.len() == EXCLAIM.len() && w == 3 { rgb(0xFF4A4A) } else { rgb(0xFFFFFF) };
        f.glyph(self.x as i32 - w / 2, self.y as i32 + pop + bob, self.rows, c, 0xFF3B1F12);
    }
    fn stop(&mut self) {
        self.stopping = true;
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        12.0
    }
}

/// A flat expanding ripple on the ground.
struct Ripple {
    x: f32,
    y: f32,
    t: f32,
    dur: f32,
    max: f32,
    color: u32,
    flat: f32,
}

impl Effect for Ripple {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.t < self.dur
    }
    fn draw(&self, f: &mut Frame) {
        let k = self.t / self.dur;
        let r = 1.0 + k * self.max;
        let c = with_alpha(0xFF000000 | self.color, 1.0 - k);
        f.ring(self.x as i32, self.y as i32, r, r * self.flat, c);
        if k < 0.6 {
            f.ring(self.x as i32, self.y as i32, r * 0.5, r * 0.5 * self.flat, with_alpha(c, 0.6));
        }
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        24.0
    }
}

/// Diwali sparkler: a fountain of gold sparks.
struct Fountain {
    x: f32,
    y: f32,
    t: f32,
    dur: f32,
    p: Particles,
    rng: Rng,
    acc: f32,
}

impl Effect for Fountain {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        if self.t < self.dur {
            self.acc += dt * 60.0;
            while self.acc >= 1.0 {
                self.acc -= 1.0;
                let a = self.rng.range(-2.3, -0.85);
                let s = self.rng.range(25.0, 55.0);
                self.p.push(Particle::new(self.x, self.y, a.cos() * s, a.sin() * s, self.rng.range(0.3, 0.7), Shape::Dot, &SPARK).glow(1.0));
            }
        }
        self.p.update(dt);
        self.t < self.dur || self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        if self.t < self.dur {
            f.glow_blob(self.x as i32, self.y as i32, 3, 0xFFD070, 1.0);
            f.put(self.x as i32, self.y as i32, 0xFFFFFFFF);
        }
        self.p.draw(f);
    }
    fn stop(&mut self) {
        self.t = self.t.max(self.dur);
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        self.p.offset(dx, dy);
    }
    fn fps(&self) -> f32 {
        24.0
    }
}

/// A coin that spins as it rises and fades.
struct Coin {
    x: f32,
    y: f32,
    t: f32,
    dur: f32,
}

impl Effect for Coin {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.t < self.dur
    }
    fn draw(&self, f: &mut Frame) {
        let k = self.t / self.dur;
        let y = (self.y - k * 14.0) as i32;
        let half = ((self.t * 12.0).cos().abs() * 3.0).round() as i32;
        let a = if k > 0.7 { (1.0 - k) / 0.3 } else { 1.0 };
        let x = self.x as i32;
        for dy in -3i32..=3 {
            let wy = if dy.abs() == 3 { (half - 1).max(0) } else { half };
            for dx in -wy..=wy {
                let edge = dx.abs() == wy || dy.abs() == 3;
                let c = if edge { 0xFFB07A10 } else if dx < 0 { 0xFFFFE680 } else { 0xFFFFC23A };
                f.put(x + dx, y + dy, with_alpha(c, a));
            }
        }
        f.glow_blob(x, y, 4, 0xFFD060, 0.6 * a);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
    fn fps(&self) -> f32 {
        24.0
    }
}

/// A big pixel heart, used by skins/packs that want a single heart pop.
pub fn draw_big_heart(f: &mut Frame, x: i32, y: i32, c: u32) {
    f.glyph(x, y, &HEART_BIG, c, c);
}

#[allow(dead_code)]
fn _white() -> &'static [u32] {
    &WHITE
}
