//! Composes the overlay: cat, props and effects in logical pixels, upscaled, then the speech
//! bubble in physical pixels. Used by the live window and by `--preview`.

use crate::canvas::{ui, wrap, Canvas, GLYPH_ADV};
use crate::cat::{At, Cat};
use crate::sprites::{critter, hourglass, Anim, Sheet, S};
use fx::{Frame, Fx};

/// Logical pixels under the cat's feet (room for the shadow).
pub const FOOT: i32 = 3;
pub const LH: i32 = 118;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub scale: i32,
    pub text_scale: i32,
    /// logical canvas size
    pub lw: i32,
    pub lh: i32,
}

impl Layout {
    pub fn new(scale: i32, dpi_scale: f32) -> Layout {
        let scale = scale.max(1);
        let text_scale = (2.0 * dpi_scale).round().max(1.0) as i32;
        // wide enough for a readable two-line bubble
        let min_phys = 30 * GLYPH_ADV * text_scale + 24 * text_scale;
        let lw = (min_phys + scale - 1) / scale;
        Layout { scale, text_scale, lw: lw.max(170), lh: LH }
    }
    pub fn phys(&self) -> (i32, i32) {
        (self.lw * self.scale, self.lh * self.scale)
    }
    /// Top-left of the window for a cat whose feet are at (x, y).
    pub fn window_pos(&self, x: f32, y: f32) -> (i32, i32) {
        (x.round() as i32 - self.lw / 2 * self.scale, y.round() as i32 - (self.lh - FOOT) * self.scale)
    }
    pub fn feet(&self) -> (i32, i32) {
        (self.lw / 2, self.lh - FOOT)
    }
    pub fn cat_origin(&self) -> (i32, i32) {
        (self.lw / 2 - S / 2, self.lh - FOOT - S)
    }
    /// Logical coordinates for an effect anchor.
    pub fn anchor(&self, at: At, facing_left: bool, cat_xy: (f32, f32)) -> (f32, f32) {
        let (fx, fy) = self.feet();
        let (fx, fy) = (fx as f32, fy as f32);
        let dir = if facing_left { -1.0 } else { 1.0 };
        match at {
            At::Head => (fx, fy - 44.0),
            At::Nose => (fx + dir * 13.0, fy - 14.0),
            At::Feet => (fx, fy - 1.0),
            At::Front => (fx + dir * 19.0, fy - 12.0),
            At::Center => (fx, fy - 14.0),
            At::World(x, y) => {
                let s = self.scale as f32;
                (fx + (x - cat_xy.0) / s, fy + (y - cat_xy.1) / s)
            }
        }
    }
}

pub struct Bubble {
    pub lines: Vec<String>,
    /// Physical x range of the window that is on screen; the bubble keeps inside it.
    pub bounds: (i32, i32),
}

impl Bubble {
    /// Wrap `text` for the bubble; `None` if it needs the bigger reply panel (more than 2 lines).
    pub fn fit(text: &str, layout: &Layout) -> Option<Bubble> {
        let lines = wrap(text, Self::max_chars(layout));
        if lines.len() > 2 {
            None
        } else {
            Some(Bubble { lines, bounds: (0, i32::MAX) })
        }
    }
    pub fn max_chars(layout: &Layout) -> usize {
        let (pw, _) = layout.phys();
        ((pw - 24 * layout.text_scale) / (GLYPH_ADV * layout.text_scale)).max(8) as usize
    }
}

pub struct Timers {
    /// fraction elapsed of the soonest timer, and how many are running
    pub soonest: Option<f32>,
    pub count: usize,
}

/// Draw everything into `canvas` (resized to the layout). `lf` is a scratch logical frame.
#[allow(clippy::too_many_arguments)]
pub fn draw(canvas: &mut Canvas, lf: &mut Frame, layout: &Layout, cat: &Cat, pose: (Anim, usize), sheet: &Sheet, fx: &Fx, bubble: Option<&Bubble>, timers: &Timers, tick: bool, on_ground: bool) {
    let (pw, ph) = layout.phys();
    canvas.resize(pw, ph);
    canvas.clear();
    if lf.w != layout.lw || lf.h != layout.lh {
        *lf = Frame::new(layout.lw, layout.lh);
    }
    lf.clear();
    let (fx0, fy0) = layout.feet();
    let (anim, frame) = pose;

    // shadow
    if on_ground {
        let w: i32 = if anim == Anim::Sleep || matches!(anim, Anim::Walk | Anim::Carry) { 11 } else { 8 };
        for dx in -w..=w {
            let edge = dx.abs() > w - 2;
            lf.put(fx0 + dx, fy0, if edge { 0x22000000 } else { 0x44000000 });
        }
        for dx in -(w - 3)..=(w - 3) {
            lf.put(fx0 + dx, fy0 + 1, 0x22000000);
        }
    }

    // hourglass beside the cat
    if let Some(level) = timers.soonest {
        let hg = hourglass(level, tick);
        let side = if cat.facing_left { -1 } else { 1 };
        let hx = fx0 + side * 17 - if side < 0 { hg.w } else { 0 };
        lf.blit(&hg, hx, fy0 - hg.h, false);
        if timers.count > 1 {
            for i in 0..(timers.count.min(4) as i32 - 1) {
                lf.put(hx + 2 + i * 2, fy0 - hg.h - 2, 0xFFF2C14E);
            }
        }
    }

    // critter
    if let Some(c) = cat.critter {
        let s = layout.scale as f32;
        let cx = fx0 as f32 + (c.x - cat.x) / s;
        let cy = fy0 as f32 + (c.y - cat.y) / s;
        let f = critter(c.butterfly, (c.t * 8.0) as usize);
        let flee_left = c.x < cat.x;
        lf.blit(&f, cx as i32 - 6, cy as i32 - f.h, !c.butterfly && flee_left);
    }

    // the cat
    let (ox, oy) = layout.cat_origin();
    lf.blit(sheet.frame(anim, frame), ox, oy, cat.facing_left);

    fx.draw(lf);
    canvas.blit_frame(lf, 0, 0, layout.scale);

    if let Some(b) = bubble {
        draw_bubble(canvas, layout, b, anim == Anim::Sleep);
    }
}

fn draw_bubble(c: &mut Canvas, layout: &Layout, b: &Bubble, asleep: bool) {
    let ts = layout.text_scale;
    let u = ts.max(2);
    let pad = 6 * ts;
    let line_h = 10 * ts;
    let pw = c.w;
    let (lo, hi) = (b.bounds.0.max(0), b.bounds.1.min(pw));
    // near a screen edge, re-wrap narrower so the whole bubble stays on screen
    let fit = ((hi - lo - pad * 2 - u) / (GLYPH_ADV * ts)).max(8) as usize;
    let lines: Vec<String> = if b.lines.iter().any(|l| l.chars().count() > fit) { wrap(&b.lines.join(" "), fit) } else { b.lines.clone() };
    let tw = lines.iter().map(|l| l.chars().count() as i32).max().unwrap_or(1) * GLYPH_ADV * ts;
    let w = tw + pad * 2;
    let h = lines.len() as i32 * line_h + pad * 2 - 2 * ts;
    let head_top = (layout.lh - FOOT - S + 2) * layout.scale;
    let tail_h = 4 * u;
    let lift = if asleep { -8 * layout.scale } else { 0 };
    let y = (head_top - h - tail_h + lift).max(0);
    let cx = pw / 2;
    let x = (cx - w / 2).clamp(lo, (hi - w - u).max(lo));
    c.pixel_box(x, y, w, h, u, ui::PAPER, ui::INK);
    // tail
    for i in 0..4 {
        let tw = (4 - i) * u;
        let tx = cx - tw / 2 + i * u / 2;
        c.fill(tx - u, y + h - u + i * u, tw + 2 * u, u, ui::INK);
        c.fill(tx, y + h - u + i * u, tw, u, ui::PAPER);
    }
    for (i, line) in lines.iter().enumerate() {
        c.text(x + pad, y + pad + i as i32 * line_h, line, ts, ui::INK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_fits_a_two_line_bubble() {
        for scale in 2..=5 {
            let l = Layout::new(scale, 1.0);
            assert!(Bubble::max_chars(&l) >= 28, "scale {scale}: {}", Bubble::max_chars(&l));
            assert!(Bubble::fit("Found Resume_Kunal.pdf in Documents.", &l).is_some());
        }
        let l = Layout::new(3, 1.0);
        assert!(Bubble::fit(&"long words here ".repeat(20), &l).is_none());
    }

    #[test]
    fn bubble_stays_on_screen_at_the_edge() {
        let l = Layout::new(3, 1.0);
        let (pw, ph) = l.phys();
        let mut b = Bubble::fit("Hi! I'm Rusty. I do small jobs for you.", &l).unwrap();
        // only the left 420 physical pixels of the window are on the monitor
        b.bounds = (0, 420);
        let mut c = Canvas::new(pw, ph);
        draw_bubble(&mut c, &l, &b, false);
        let drawn_past = (0..ph).any(|y| (420..pw).any(|x| c.get(x, y) != 0));
        assert!(!drawn_past, "bubble drawn off screen");
        let drawn = (0..ph).any(|y| (0..420).any(|x| c.get(x, y) != 0));
        assert!(drawn);
    }

    #[test]
    fn window_follows_the_feet() {
        let l = Layout::new(3, 1.0);
        let (wx, wy) = l.window_pos(1000.0, 800.0);
        let (fx, fy) = l.feet();
        assert_eq!(wx + fx * 3, 1000);
        assert_eq!(wy + fy * 3, 800);
    }
}
