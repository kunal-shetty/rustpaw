//! Meows, purrs and chimes, synthesised at startup into in-memory WAVs (no audio files to ship)
//! and played with PlaySound.

use crate::cat::Sound;
use std::sync::OnceLock;

const RATE: u32 = 22_050;

fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(RATE * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        v.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    v
}

fn synth(secs: f32, mut f: impl FnMut(f32, f32) -> f32) -> Vec<f32> {
    let n = (secs * RATE as f32) as usize;
    (0..n).map(|i| f(i as f32 / RATE as f32, i as f32 / n as f32)).collect()
}

fn env(p: f32, attack: f32, release: f32) -> f32 {
    if p < attack {
        p / attack
    } else if p > 1.0 - release {
        ((1.0 - p) / release).max(0.0)
    } else {
        1.0
    }
}

pub fn meow() -> Vec<u8> {
    use std::f32::consts::TAU;
    let mut phase = 0.0f32;
    let s = synth(0.5, |t, p| {
        // "mi-aow": rise then fall, with a little vibrato
        let f = if p < 0.35 { 480.0 + 420.0 * (p / 0.35) } else { 900.0 - 380.0 * ((p - 0.35) / 0.65) };
        let f = f * (1.0 + 0.015 * (t * 30.0 * TAU).sin());
        phase += f / RATE as f32 * TAU;
        // brighter in the middle (the "a")
        let bright = 0.25 + 0.5 * (p * std::f32::consts::PI).sin();
        let v = phase.sin() + bright * 0.6 * (2.0 * phase).sin() + bright * 0.35 * (3.0 * phase).sin() + 0.12 * (4.0 * phase).sin();
        v * 0.22 * env(p, 0.08, 0.35)
    });
    wav(&s)
}

pub fn purr() -> Vec<u8> {
    let mut rng = fx::Rng::new(77);
    let mut lp = 0.0f32;
    let s = synth(1.1, |t, p| {
        let noise = rng.f() * 2.0 - 1.0;
        lp += (noise - lp) * 0.06;
        let am = 0.5 + 0.5 * (t * 26.0 * std::f32::consts::TAU).sin().max(0.0);
        let hum = (t * 52.0 * std::f32::consts::TAU).sin() * 0.3;
        (lp * 2.2 + hum) * am * 0.35 * env(p, 0.15, 0.3)
    });
    wav(&s)
}

pub fn chime() -> Vec<u8> {
    use std::f32::consts::TAU;
    let s = synth(0.9, |t, _| {
        let a = (t * 880.0 * TAU).sin() * (-t * 5.0).exp();
        let b = if t > 0.15 { ((t - 0.15) * 1318.5 * TAU).sin() * (-(t - 0.15) * 4.5).exp() } else { 0.0 };
        (a + b) * 0.25
    });
    wav(&s)
}

pub fn pop() -> Vec<u8> {
    use std::f32::consts::TAU;
    let mut phase = 0.0f32;
    let s = synth(0.07, |_, p| {
        let f = 700.0 - 450.0 * p;
        phase += f / RATE as f32 * TAU;
        phase.sin() * 0.25 * (1.0 - p)
    });
    wav(&s)
}

/// A bright two-note "ding" for glints and pickups.
pub fn ding() -> Vec<u8> {
    use std::f32::consts::TAU;
    let s = synth(0.45, |t, _| {
        let a = (t * 1568.0 * TAU).sin() * (-t * 9.0).exp();
        let b = if t > 0.06 { ((t - 0.06) * 2093.0 * TAU).sin() * (-(t - 0.06) * 8.0).exp() } else { 0.0 };
        (a * 0.6 + b) * 0.16
    });
    wav(&s)
}

/// Filtered noise sweeping up then down: poofs and portals.
pub fn whoosh() -> Vec<u8> {
    let mut rng = fx::Rng::new(4242);
    let mut lp = 0.0f32;
    let s = synth(0.35, |_, p| {
        let noise = rng.f() * 2.0 - 1.0;
        let cut = 0.02 + 0.25 * (p * std::f32::consts::PI).sin();
        lp += (noise - lp) * cut;
        lp * 0.5 * env(p, 0.25, 0.5)
    });
    wav(&s)
}

static MEOW: OnceLock<Vec<u8>> = OnceLock::new();
static PURR: OnceLock<Vec<u8>> = OnceLock::new();
static CHIME: OnceLock<Vec<u8>> = OnceLock::new();
static POP: OnceLock<Vec<u8>> = OnceLock::new();
static DING: OnceLock<Vec<u8>> = OnceLock::new();
static WHOOSH: OnceLock<Vec<u8>> = OnceLock::new();

pub fn play(s: Sound) {
    let data: &'static [u8] = match s {
        Sound::Meow => MEOW.get_or_init(meow),
        Sound::Purr => PURR.get_or_init(purr),
        Sound::Chime => CHIME.get_or_init(chime),
        Sound::Pop => POP.get_or_init(pop),
        Sound::Ding => DING.get_or_init(ding),
        Sound::Whoosh => WHOOSH.get_or_init(whoosh),
    };
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        let _ = PlaySoundW(windows::core::PCWSTR(data.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
    #[cfg(not(windows))]
    let _ = data;
}

#[cfg(test)]
mod tests {
    #[test]
    fn wavs_are_well_formed() {
        for w in [super::meow(), super::purr(), super::chime(), super::pop(), super::ding(), super::whoosh()] {
            assert_eq!(&w[0..4], b"RIFF");
            assert_eq!(u32::from_le_bytes([w[40], w[41], w[42], w[43]]) as usize, w.len() - 44);
        }
    }
}
