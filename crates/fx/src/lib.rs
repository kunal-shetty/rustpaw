//! Rustpaw's pixel effects engine.
//!
//! Effects work in logical pixels on a [`Frame`], which has a colour buffer and a separate
//! additive light buffer. The [`Fx`] manager owns the live effects, steps them with `update(dt)`
//! and draws them with `draw(frame)`.
//!
//! The update/draw model and the colour + light split follow the pixelfx effects library
//! (MIT License). The effects here are written for Rustpaw; the Patch Pixel font is not used.

pub mod effects;
pub mod extra;
pub mod frame;
pub mod particles;

pub use effects::{Effect, EffectKind};
pub use frame::{argb, lerp_color, over, rgb, with_alpha, Frame};
pub use particles::Rng;

struct Live {
    kind: EffectKind,
    effect: Box<dyn Effect>,
}

/// Owns and runs the live effects.
pub struct Fx {
    live: Vec<Live>,
    seed: u32,
}

impl Default for Fx {
    fn default() -> Self {
        Self::new()
    }
}

impl Fx {
    pub fn new() -> Self {
        Fx { live: Vec::new(), seed: 0x9E37_79B9 }
    }

    /// Start an effect at (x, y) in a frame of size (w, h).
    pub fn spawn(&mut self, kind: EffectKind, x: f32, y: f32, w: i32, h: i32) {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.live.push(Live { kind, effect: kind.spawn(x, y, w, h, self.seed) });
    }

    /// Start an effect only if one of the same kind is not already running.
    pub fn ensure(&mut self, kind: EffectKind, x: f32, y: f32, w: i32, h: i32) {
        if !self.running(kind) {
            self.spawn(kind, x, y, w, h);
        }
    }

    /// Ask every effect of this kind to wind down.
    pub fn stop(&mut self, kind: EffectKind) {
        for l in self.live.iter_mut().filter(|l| l.kind == kind) {
            l.effect.stop();
        }
    }

    pub fn stop_all(&mut self) {
        for l in &mut self.live {
            l.effect.stop();
        }
    }

    pub fn running(&self, kind: EffectKind) -> bool {
        self.live.iter().any(|l| l.kind == kind)
    }

    /// Move effects of these kinds by (dx, dy), e.g. to follow the cat.
    pub fn offset(&mut self, kinds: &[EffectKind], dx: f32, dy: f32) {
        for l in self.live.iter_mut().filter(|l| kinds.contains(&l.kind)) {
            l.effect.offset(dx, dy);
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.live.retain_mut(|l| l.effect.update(dt));
    }

    pub fn draw(&self, f: &mut Frame) {
        for l in &self.live {
            l.effect.draw(f);
        }
    }

    pub fn is_active(&self) -> bool {
        !self.live.is_empty()
    }

    pub fn len(&self) -> usize {
        self.live.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// The highest frame rate any live effect wants, or 0 when idle.
    pub fn fps(&self) -> f32 {
        self.live.iter().map(|l| l.effect.fps()).fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_draws_and_one_shots_finish() {
        let looping = [
            EffectKind::OrbitStars,
            EffectKind::ThinkingDots,
            EffectKind::Snow,
            EffectKind::Rain,
            EffectKind::Zzz,
            EffectKind::Question,
            EffectKind::Fireflies,
            EffectKind::Leaves,
        ];
        for kind in EffectKind::ALL {
            let mut fx = Fx::new();
            let mut f = Frame::new(120, 80);
            fx.spawn(kind, 60.0, 40.0, 120, 80);
            let mut drew = false;
            for _ in 0..12 {
                fx.update(1.0 / 20.0);
                f.clear();
                fx.draw(&mut f);
                drew |= !f.is_empty();
            }
            assert!(drew, "{} drew nothing", kind.name());
            if looping.contains(&kind) {
                assert!(fx.is_active(), "{} should loop", kind.name());
                fx.stop(kind);
            }
            for _ in 0..200 {
                fx.update(1.0 / 20.0);
            }
            assert!(!fx.is_active(), "{} never finished", kind.name());
        }
    }

    #[test]
    fn names_round_trip() {
        for k in EffectKind::ALL {
            assert_eq!(EffectKind::from_name(k.name()), Some(k));
        }
    }

    #[test]
    fn over_blends() {
        assert_eq!(over(0, 0xFF112233), 0xFF112233);
        assert_eq!(over(0xFF112233, 0), 0xFF112233);
        let half = over(0xFF000000, 0x80FFFFFF);
        assert_eq!(half >> 24, 0xFF);
        assert!(((half >> 16) & 0xFF) > 100);
    }
}
