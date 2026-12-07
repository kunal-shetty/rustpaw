//! A tiny particle system shared by most effects.

use crate::frame::{lerp_color, with_alpha, Frame};

/// xorshift32: small, fast and deterministic per effect.
#[derive(Clone)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.max(1))
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// 0.0..1.0
    pub fn f(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    pub fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[(self.next_u32() as usize) % xs.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Dot,
    /// 3x3 plus sign, centre brighter
    Plus,
    /// size x size square
    Square(u8),
    /// filled circle with radius
    Circle(u8),
    Heart,
    Star,
    /// a 1x2 / 2x1 confetti strip that flips with `spin`
    Strip,
    /// a short vertical line of length n (rain)
    Streak(u8),
}

#[derive(Clone)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32,
    pub max_life: f32,
    pub shape: Shape,
    /// colour ramp, sampled by age fraction
    pub ramp: &'static [u32],
    pub glow: f32,
    pub sway: f32,
    pub phase: f32,
    /// grows the circle radius over life (for smoke)
    pub grow: f32,
}

impl Particle {
    pub fn new(x: f32, y: f32, vx: f32, vy: f32, life: f32, shape: Shape, ramp: &'static [u32]) -> Self {
        Particle { x, y, vx, vy, life, max_life: life, shape, ramp, glow: 0.0, sway: 0.0, phase: 0.0, grow: 0.0 }
    }
    pub fn glow(mut self, g: f32) -> Self {
        self.glow = g;
        self
    }
    pub fn sway(mut self, s: f32, phase: f32) -> Self {
        self.sway = s;
        self.phase = phase;
        self
    }
    pub fn grow(mut self, g: f32) -> Self {
        self.grow = g;
        self
    }
    pub fn age(&self) -> f32 {
        1.0 - (self.life / self.max_life).clamp(0.0, 1.0)
    }
    pub fn color(&self) -> u32 {
        sample_ramp(self.ramp, self.age())
    }
}

pub fn sample_ramp(ramp: &[u32], t: f32) -> u32 {
    if ramp.is_empty() {
        return 0;
    }
    if ramp.len() == 1 {
        return ramp[0];
    }
    let t = t.clamp(0.0, 0.9999) * (ramp.len() - 1) as f32;
    let i = t.floor() as usize;
    lerp_color(ramp[i], ramp[(i + 1).min(ramp.len() - 1)], t.fract())
}

pub const HEART: [&str; 4] = ["#.#", "###", "###", ".#."];
pub const HEART_BIG: [&str; 4] = [".#.#.", "#####", ".###.", "..#.."];
pub const STAR: [&str; 5] = ["..#..", ".###.", "#####", ".###.", ".#.#."];

#[derive(Clone)]
pub struct Particles {
    pub ps: Vec<Particle>,
    pub gravity: f32,
    pub drag: f32,
    pub t: f32,
}

impl Particles {
    pub fn new(gravity: f32, drag: f32) -> Self {
        Particles { ps: Vec::with_capacity(32), gravity, drag, t: 0.0 }
    }

    pub fn push(&mut self, p: Particle) {
        self.ps.push(p);
    }

    pub fn update(&mut self, dt: f32) {
        self.t += dt;
        let g = self.gravity;
        let drag = (1.0 - self.drag * dt).clamp(0.0, 1.0);
        let t = self.t;
        self.ps.retain_mut(|p| {
            p.life -= dt;
            p.vy += g * dt;
            p.vx *= drag;
            p.vy *= drag;
            p.x += (p.vx + p.sway * (t * 6.0 + p.phase).sin()) * dt;
            p.y += p.vy * dt;
            p.life > 0.0
        });
    }

    pub fn alive(&self) -> bool {
        !self.ps.is_empty()
    }

    pub fn offset(&mut self, dx: f32, dy: f32) {
        for p in &mut self.ps {
            p.x += dx;
            p.y += dy;
        }
    }

    pub fn draw(&self, f: &mut Frame) {
        for p in &self.ps {
            let c = p.color();
            let x = p.x.round() as i32;
            let y = p.y.round() as i32;
            match p.shape {
                Shape::Dot => f.put(x, y, c),
                Shape::Plus => {
                    f.put(x, y, c);
                    let dim = with_alpha(c, 0.65);
                    f.put(x - 1, y, dim);
                    f.put(x + 1, y, dim);
                    f.put(x, y - 1, dim);
                    f.put(x, y + 1, dim);
                }
                Shape::Square(s) => f.fill_rect(x, y, s as i32, s as i32, c),
                Shape::Circle(r) => {
                    let r = (r as f32 + p.grow * p.age()).round() as i32;
                    f.circle(x, y, r, c)
                }
                Shape::Heart => f.glyph(x - 1, y - 1, &HEART, c, c),
                Shape::Star => f.glyph(x - 2, y - 2, &STAR, c, c),
                Shape::Strip => {
                    if ((self.t * 10.0 + p.phase) as i32) % 2 == 0 {
                        f.fill_rect(x, y, 2, 1, c)
                    } else {
                        f.fill_rect(x, y, 1, 2, c)
                    }
                }
                Shape::Streak(n) => {
                    for i in 0..n as i32 {
                        f.put(x, y - i, with_alpha(c, 1.0 - i as f32 / n as f32 * 0.6));
                    }
                }
            }
            if p.glow > 0.0 {
                f.glow(x, y, c & 0xFFFFFF, p.glow * (1.0 - p.age()));
            }
        }
    }
}
