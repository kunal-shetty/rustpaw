//! The second effect set: fireworks, rainbow, lightning, fireflies, bubbles, music notes,
//! falling leaves and a phone signal pulse.

use crate::effects::Effect;
use crate::frame::{lerp_color, with_alpha, Frame};
use crate::particles::{Particle, Particles, Rng, Shape};
use std::f32::consts::TAU;

static FIREWORK: [[u32; 3]; 5] = [
    [0xFFFFFFFF, 0xFFFF5A7A, 0x00A01030],
    [0xFFFFFFFF, 0xFFFFD23A, 0x00C06000],
    [0xFFFFFFFF, 0xFF5AE0FF, 0x001060A0],
    [0xFFFFFFFF, 0xFF8CFF6A, 0x00208020],
    [0xFFFFFFFF, 0xFFD08CFF, 0x006020A0],
];
static TRAIL: [u32; 3] = [0xFFFFF3C0, 0xB0FFB050, 0x00FF6000];
static BUBBLE_POP: [u32; 2] = [0xE0FFFFFF, 0x00C8F0FF];
static LEAVES: [[u32; 2]; 4] = [[0xFFE0782A, 0xFFE0782A], [0xFFC8461E, 0xFFC8461E], [0xFFE8B430, 0xFFE8B430], [0xFF9A5A28, 0xFF9A5A28]];
const RAINBOW: [u32; 6] = [0xFFFF4D4D, 0xFFFF9F3A, 0xFFFFE14D, 0xFF5BD66B, 0xFF4DA6FF, 0xFF9C6BFF];
const NOTE: [&str; 6] = ["..##", "..#.", "..#.", "..#.", "###.", "##.."];
const NOTE2: [&str; 6] = [".####", ".#..#", ".#..#", ".#..#", "##.##", "#..#."];
const LEAF: [&str; 3] = [".##", "###", "#.."];

fn ease_out(k: f32) -> f32 {
    1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(3)
}

// ---------- fireworks ----------

struct Rocket {
    x: f32,
    y: f32,
    vy: f32,
    fuse: f32,
    color: usize,
}

/// Two or three rockets whistle up and burst into coloured stars with crackle.
pub struct Fireworks {
    rockets: Vec<Rocket>,
    p: Particles,
    rng: Rng,
    t: f32,
}

impl Fireworks {
    pub fn new(mut rng: Rng, x: f32, y: f32) -> Self {
        let n = 3;
        let rockets = (0..n)
            .map(|i| Rocket { x: x + (i as f32 - 1.0) * rng.range(8.0, 14.0), y, vy: -rng.range(55.0, 70.0), fuse: 0.45 + i as f32 * 0.22 + rng.range(0.0, 0.1), color: (rng.next_u32() % 5) as usize })
            .collect();
        Fireworks { rockets, p: Particles::new(28.0, 1.4), rng, t: 0.0 }
    }

    fn burst(&mut self, x: f32, y: f32, color: usize) {
        let n = 26;
        let ramp: &'static [u32] = &FIREWORK[color];
        for i in 0..n {
            let a = i as f32 / n as f32 * TAU + self.rng.range(-0.08, 0.08);
            let s = self.rng.range(28.0, 40.0);
            self.p.push(Particle::new(x, y, a.cos() * s, a.sin() * s, self.rng.range(0.8, 1.2), Shape::Dot, ramp).glow(0.7));
        }
        // a few late crackles
        for _ in 0..6 {
            let a = self.rng.range(0.0, TAU);
            let s = self.rng.range(8.0, 20.0);
            self.p.push(Particle::new(x, y, a.cos() * s, a.sin() * s, self.rng.range(0.9, 1.4), Shape::Plus, &crate::effects::GOLD).glow(0.5));
        }
    }
}

impl Effect for Fireworks {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        let mut bursts = Vec::new();
        for r in &mut self.rockets {
            r.fuse -= dt;
            r.y += r.vy * dt;
            r.vy += 40.0 * dt;
            if r.fuse <= 0.0 {
                bursts.push((r.x, r.y, r.color));
            }
        }
        self.rockets.retain(|r| r.fuse > 0.0);
        for (x, y, c) in bursts {
            self.burst(x, y, c);
        }
        // sparks falling off the rockets
        for i in 0..self.rockets.len() {
            if self.rng.f() < 0.6 {
                let (x, y) = (self.rockets[i].x, self.rockets[i].y);
                self.p.push(Particle::new(x + self.rng.range(-0.5, 0.5), y + 1.0, 0.0, 6.0, 0.25, Shape::Dot, &TRAIL));
            }
        }
        self.p.update(dt);
        !self.rockets.is_empty() || self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        for r in &self.rockets {
            let (x, y) = (r.x.round() as i32, r.y.round() as i32);
            f.put(x, y, 0xFFFFFFFF);
            f.put(x, y + 1, 0xFFFFE080);
            f.glow(x, y, 0xFFE0A0, 0.8);
        }
        self.p.draw(f);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        for r in &mut self.rockets {
            r.x += dx;
            r.y += dy;
        }
        self.p.offset(dx, dy);
    }
    fn fps(&self) -> f32 {
        30.0
    }
}

// ---------- rainbow ----------

/// A small rainbow arc sweeps open over the anchor, shimmers, then fades.
pub struct Rainbow {
    x: f32,
    y: f32,
    t: f32,
    dur: f32,
}

impl Rainbow {
    pub fn new(x: f32, y: f32) -> Self {
        Rainbow { x, y, t: 0.0, dur: 1.8 }
    }
}

impl Effect for Rainbow {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        self.t < self.dur
    }
    fn draw(&self, f: &mut Frame) {
        let k = self.t / self.dur;
        let sweep = ease_out(k / 0.35) * std::f32::consts::PI;
        let fade = if k > 0.7 { 1.0 - (k - 0.7) / 0.3 } else { 1.0 };
        let (cx, cy) = (self.x, self.y);
        for (band, c) in RAINBOW.iter().enumerate() {
            let r = 18.0 - band as f32;
            let steps = (r * 4.0) as i32;
            for s in 0..=steps {
                let a = std::f32::consts::PI * s as f32 / steps as f32;
                if a > sweep {
                    break;
                }
                // shimmer: a bright band runs along the arc
                let shine = ((a * 3.0 - self.t * 6.0).sin() * 0.5 + 0.5).powi(4) * 0.5;
                let col = lerp_color(*c, 0xFFFFFFFF, shine);
                let px = (cx - a.cos() * r).round() as i32;
                let py = (cy - a.sin() * r * 0.8).round() as i32;
                f.put(px, py, with_alpha(col, fade));
            }
        }
        // little clouds at both feet
        if fade > 0.0 {
            for side in [-1.0f32, 1.0] {
                let fx = (cx + side * 15.5).round() as i32;
                let fy = cy.round() as i32;
                f.circle(fx, fy, 2, with_alpha(0xFFFFFFFF, fade));
                f.circle(fx + side as i32 * 2, fy + 1, 2, with_alpha(0xFFE8EEF8, fade));
            }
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

// ---------- lightning ----------

/// A jagged lightning bolt strikes down to the anchor with a flash and sparks.
pub struct Zap {
    x: f32,
    y: f32,
    t: f32,
    points: Vec<(f32, f32)>,
    p: Particles,
    sparked: bool,
    rng: Rng,
}

impl Zap {
    pub fn new(mut rng: Rng, x: f32, y: f32) -> Self {
        let mut points = vec![(x + rng.range(-6.0, 6.0), y - 30.0)];
        let segs = 6;
        for i in 1..segs {
            let k = i as f32 / segs as f32;
            points.push((x + rng.range(-5.0, 5.0) * (1.0 - k), y - 30.0 + 30.0 * k));
        }
        points.push((x, y));
        Zap { x, y, t: 0.0, points, p: Particles::new(60.0, 1.0), sparked: false, rng }
    }
}

impl Effect for Zap {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        if !self.sparked && self.t > 0.08 {
            self.sparked = true;
            for _ in 0..12 {
                let a = self.rng.range(-3.0, -0.14);
                let s = self.rng.range(20.0, 45.0);
                self.p.push(Particle::new(self.x, self.y, a.cos() * s, a.sin() * s, self.rng.range(0.25, 0.5), Shape::Dot, &crate::effects::SPARK).glow(0.8));
            }
        }
        self.p.update(dt);
        self.t < 0.55 || self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        // the bolt flickers: on, off, on, then fades
        let visible = self.t < 0.08 || (0.12..0.4).contains(&self.t);
        if visible {
            let a = if self.t < 0.12 { 1.0 } else { 1.0 - (self.t - 0.12) / 0.28 };
            for w in self.points.windows(2) {
                let (x0, y0) = (w[0].0.round() as i32, w[0].1.round() as i32);
                let (x1, y1) = (w[1].0.round() as i32, w[1].1.round() as i32);
                f.line(x0 + 1, y0, x1 + 1, y1, with_alpha(0xFF7AB8FF, a * 0.7));
                f.line(x0, y0, x1, y1, with_alpha(0xFFFFFFFF, a));
                f.glow(x1, y1, 0x9AD0FF, a * 0.6);
            }
            f.glow_blob(self.x.round() as i32, self.y.round() as i32, 6, 0xBFE0FF, a);
        }
        self.p.draw(f);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
        for p in &mut self.points {
            p.0 += dx;
            p.1 += dy;
        }
        self.p.offset(dx, dy);
    }
    fn fps(&self) -> f32 {
        30.0
    }
}

// ---------- fireflies ----------

struct Fly {
    x: f32,
    y: f32,
    phase: f32,
    speed: f32,
    life: f32,
}

/// Fireflies drift and blink around the anchor (looping: evenings and night naps).
pub struct Fireflies {
    x: f32,
    y: f32,
    t: f32,
    flies: Vec<Fly>,
    rng: Rng,
    stopping: bool,
}

impl Fireflies {
    pub fn new(mut rng: Rng, x: f32, y: f32) -> Self {
        let flies = (0..6).map(|_| Fly { x: rng.range(-22.0, 22.0), y: rng.range(-24.0, 0.0), phase: rng.range(0.0, TAU), speed: rng.range(0.6, 1.3), life: 1.0 }).collect();
        Fireflies { x, y, t: 0.0, flies, rng, stopping: false }
    }
}

impl Effect for Fireflies {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        for fl in &mut self.flies {
            fl.x += (self.t * fl.speed + fl.phase).sin() * 6.0 * dt;
            fl.y += (self.t * fl.speed * 1.3 + fl.phase * 2.0).cos() * 4.0 * dt - 0.6 * dt;
            if fl.y < -30.0 {
                fl.y = 0.0;
            }
            if self.stopping {
                fl.life -= dt * (0.6 + fl.speed * 0.3);
            }
        }
        let _ = self.rng.f();
        self.flies.retain(|f| f.life > 0.0);
        !self.flies.is_empty()
    }
    fn draw(&self, f: &mut Frame) {
        for fl in &self.flies {
            let blink = ((self.t * 2.2 * fl.speed + fl.phase).sin() * 0.5 + 0.5).powi(2);
            let a = (0.25 + 0.75 * blink) * fl.life.clamp(0.0, 1.0);
            let (x, y) = ((self.x + fl.x).round() as i32, (self.y + fl.y).round() as i32);
            f.put(x, y, with_alpha(0xFFF4FF8A, a));
            f.glow(x, y, 0xD8FF60, a * 0.9);
            if blink > 0.7 {
                f.glow_blob(x, y, 3, 0xC8FF50, a * 0.5);
            }
        }
    }
    fn stop(&mut self) {
        self.stopping = true;
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

// ---------- bubbles ----------

struct Bubble {
    x: f32,
    y: f32,
    r: f32,
    vy: f32,
    phase: f32,
    life: f32,
}

/// Soap bubbles wobble up and pop: a tidy-up is done.
pub struct Bubbles {
    t: f32,
    bubbles: Vec<Bubble>,
    p: Particles,
}

impl Bubbles {
    pub fn new(mut rng: Rng, x: f32, y: f32) -> Self {
        let bubbles = (0..7)
            .map(|i| Bubble { x: x + rng.range(-10.0, 10.0), y: y + rng.range(-2.0, 4.0), r: rng.range(1.5, 3.8), vy: -rng.range(10.0, 20.0), phase: rng.range(0.0, TAU), life: 0.7 + i as f32 * 0.12 + rng.range(0.0, 0.3) })
            .collect();
        Bubbles { t: 0.0, bubbles, p: Particles::new(0.0, 4.0) }
    }
}

impl Effect for Bubbles {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        let mut pops = Vec::new();
        for b in &mut self.bubbles {
            b.y += b.vy * dt;
            b.x += (self.t * 3.0 + b.phase).sin() * 8.0 * dt;
            b.life -= dt;
            if b.life <= 0.0 {
                pops.push((b.x, b.y, b.r));
            }
        }
        self.bubbles.retain(|b| b.life > 0.0);
        for (x, y, r) in pops {
            for i in 0..6 {
                let a = i as f32 / 6.0 * TAU;
                self.p.push(Particle::new(x + a.cos() * r, y + a.sin() * r, a.cos() * 18.0, a.sin() * 18.0, 0.22, Shape::Dot, &BUBBLE_POP));
            }
        }
        self.p.update(dt);
        !self.bubbles.is_empty() || self.p.alive()
    }
    fn draw(&self, f: &mut Frame) {
        for b in &self.bubbles {
            let (x, y) = (b.x.round() as i32, b.y.round() as i32);
            // iridescent rim that shifts colour
            let hue = (self.t * 2.0 + b.phase).sin() * 0.5 + 0.5;
            let rim = lerp_color(0xD0A8E8FF, 0xD0FFB8F0, hue);
            f.ring(x, y, b.r, b.r, rim);
            f.put(x - (b.r * 0.5) as i32, y - (b.r * 0.5) as i32, 0xFFFFFFFF);
        }
        self.p.draw(f);
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        for b in &mut self.bubbles {
            b.x += dx;
            b.y += dy;
        }
        self.p.offset(dx, dy);
    }
}

// ---------- music notes ----------

struct Note {
    x: f32,
    y: f32,
    phase: f32,
    delay: f32,
    age: f32,
    double: bool,
    color: u32,
}

/// Music notes bob up from the anchor (music on the phone, a happy purr).
pub struct MusicNotes {
    x: f32,
    y: f32,
    t: f32,
    notes: Vec<Note>,
}

impl MusicNotes {
    pub fn new(mut rng: Rng, x: f32, y: f32) -> Self {
        let colors = [0xFFFFD23A, 0xFF7AD0FF, 0xFFFF8AD8, 0xFF8CFF6A];
        let notes = (0..4)
            .map(|i| Note { x: rng.range(-6.0, 6.0), y: 0.0, phase: rng.range(0.0, TAU), delay: i as f32 * 0.28, age: 0.0, double: rng.f() < 0.4, color: colors[i % 4] })
            .collect();
        MusicNotes { x, y, t: 0.0, notes }
    }
}

const NOTE_LIFE: f32 = 1.3;

impl Effect for MusicNotes {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        for n in &mut self.notes {
            if self.t < n.delay {
                continue;
            }
            n.age += dt;
            n.y -= 14.0 * dt;
        }
        self.notes.iter().any(|n| n.age < NOTE_LIFE)
    }
    fn draw(&self, f: &mut Frame) {
        for n in &self.notes {
            if self.t < n.delay || n.age >= NOTE_LIFE {
                continue;
            }
            let k = n.age / NOTE_LIFE;
            let a = if k < 0.15 { k / 0.15 } else { 1.0 - ((k - 0.6) / 0.4).max(0.0) };
            let x = (self.x + n.x + (n.age * 5.0 + n.phase).sin() * 4.0).round() as i32;
            let y = (self.y + n.y).round() as i32;
            let c = with_alpha(n.color, a);
            let rows: &[&str] = if n.double { &NOTE2 } else { &NOTE };
            f.glyph(x - 2, y - 6, rows, c, with_alpha(0xFF201818, a * 0.8));
        }
    }
    fn stop(&mut self) {}
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

// ---------- leaves ----------

struct LeafP {
    x: f32,
    y: f32,
    vy: f32,
    phase: f32,
    color: usize,
}

/// Autumn leaves flutter down the whole screen (looping, seasonal).
pub struct Leaves {
    leaves: Vec<LeafP>,
    rng: Rng,
    w: i32,
    h: i32,
    t: f32,
    acc: f32,
    stopping: bool,
    fade: f32,
}

impl Leaves {
    pub fn new(mut rng: Rng, w: i32, h: i32) -> Self {
        let mut leaves = Vec::new();
        for _ in 0..(w / 40).max(2) {
            leaves.push(LeafP { x: rng.range(0.0, w as f32), y: rng.range(0.0, h as f32), vy: rng.range(8.0, 16.0), phase: rng.range(0.0, TAU), color: (rng.next_u32() % 4) as usize });
        }
        Leaves { leaves, rng, w, h, t: 0.0, acc: 0.0, stopping: false, fade: 1.0 }
    }
}

impl Effect for Leaves {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        for l in &mut self.leaves {
            l.y += l.vy * dt;
            l.x += (self.t * 1.6 + l.phase).sin() * 14.0 * dt;
        }
        let h = self.h as f32;
        self.leaves.retain(|l| l.y < h + 4.0);
        if self.stopping {
            self.fade -= dt * 0.6;
            return self.fade > 0.0 && !self.leaves.is_empty();
        }
        self.acc += dt * self.w as f32 * 0.012;
        while self.acc >= 1.0 {
            self.acc -= 1.0;
            let x = self.rng.range(0.0, self.w as f32);
            let vy = self.rng.range(8.0, 16.0);
            let phase = self.rng.range(0.0, TAU);
            let color = (self.rng.next_u32() % 4) as usize;
            self.leaves.push(LeafP { x, y: -4.0, vy, phase, color });
        }
        true
    }
    fn draw(&self, f: &mut Frame) {
        for l in &self.leaves {
            let c = with_alpha(LEAVES[l.color][0], self.fade.clamp(0.0, 1.0));
            let (x, y) = (l.x.round() as i32, l.y.round() as i32);
            // the leaf flips as it tumbles
            if ((self.t * 2.0 + l.phase).sin()) > 0.0 {
                f.glyph(x, y, &LEAF, c, c);
            } else {
                let flipped: [&str; 3] = ["##.", "###", "..#"];
                f.glyph(x, y, &flipped, c, c);
            }
        }
    }
    fn stop(&mut self) {
        self.stopping = true;
    }
    fn offset(&mut self, _dx: f32, _dy: f32) {}
}

// ---------- signal ----------

/// Wi-Fi style arcs pulse out from the anchor (the phone connected): three pulses, then fades.
pub struct Signal {
    x: f32,
    y: f32,
    t: f32,
    stopping: Option<f32>,
}

impl Signal {
    pub fn new(x: f32, y: f32) -> Self {
        Signal { x, y, t: 0.0, stopping: None }
    }
}

impl Effect for Signal {
    fn update(&mut self, dt: f32) -> bool {
        self.t += dt;
        if self.stopping.is_none() && self.t > 2.4 {
            self.stopping = Some(self.t);
        }
        match self.stopping {
            Some(s) => self.t - s < 0.4,
            None => true,
        }
    }
    fn draw(&self, f: &mut Frame) {
        let fade = self.stopping.map(|s| 1.0 - (self.t - s) / 0.4).unwrap_or(1.0).max(0.0);
        let (cx, cy) = (self.x.round() as i32, self.y.round() as i32);
        f.put(cx, cy, with_alpha(0xFFFFFFFF, fade));
        f.put(cx, cy - 1, with_alpha(0xFFFFFFFF, fade));
        for i in 0..3 {
            // each arc lights up in turn
            let on = ((self.t * 2.5 - i as f32 * 0.33).rem_euclid(1.0) < 0.5) as i32 as f32;
            let a = (0.25 + 0.75 * on) * fade;
            let r = 3.0 + i as f32 * 3.0;
            let steps = (r * 3.0) as i32;
            for s in 0..=steps {
                let ang = -std::f32::consts::FRAC_PI_4 * 3.0 + std::f32::consts::FRAC_PI_2 * s as f32 / steps as f32;
                let px = cx + (ang.cos() * r).round() as i32;
                let py = cy + (ang.sin() * r).round() as i32;
                f.put(px, py, with_alpha(0xFF7AF0A0, a));
            }
            if on > 0.0 {
                f.glow(cx, cy - r as i32, 0x7AF0A0, a * 0.4);
            }
        }
    }
    fn stop(&mut self) {
        if self.stopping.is_none() {
            self.stopping = Some(self.t);
        }
    }
    fn offset(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}
