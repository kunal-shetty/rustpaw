//! A logical-pixel frame with a colour buffer and a separate additive light buffer.
//!
//! Colours are straight (non-premultiplied) `0xAARRGGBB`.

#[derive(Clone)]
pub struct Frame {
    pub w: i32,
    pub h: i32,
    pub color: Vec<u32>,
    /// Additive light, per channel, 0..=255 each (saturating).
    pub light: Vec<[u8; 3]>,
}

#[inline]
pub fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

#[inline]
pub fn rgb(hex: u32) -> u32 {
    0xFF00_0000 | (hex & 0x00FF_FFFF)
}

#[inline]
pub fn with_alpha(c: u32, a: f32) -> u32 {
    let base = ((c >> 24) & 0xFF) as f32 / 255.0;
    let na = (base * a.clamp(0.0, 1.0) * 255.0).round() as u32;
    (na << 24) | (c & 0x00FF_FFFF)
}

#[inline]
pub fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let x = ((a >> s) & 0xFF) as f32;
        let y = ((b >> s) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// Blend `src` over `dst`, both straight alpha.
#[inline]
pub fn over(dst: u32, src: u32) -> u32 {
    let sa = (src >> 24) & 0xFF;
    if sa == 255 {
        return src;
    }
    if sa == 0 {
        return dst;
    }
    let da = (dst >> 24) & 0xFF;
    let sa_f = sa as f32 / 255.0;
    let da_f = da as f32 / 255.0;
    let oa = sa_f + da_f * (1.0 - sa_f);
    if oa <= 0.0 {
        return 0;
    }
    let ch = |s: u32| {
        let sc = ((src >> s) & 0xFF) as f32;
        let dc = ((dst >> s) & 0xFF) as f32;
        let c = (sc * sa_f + dc * da_f * (1.0 - sa_f)) / oa;
        (c.round().clamp(0.0, 255.0) as u32) << s
    };
    (((oa * 255.0).round() as u32) << 24) | ch(16) | ch(8) | ch(0)
}

impl Frame {
    pub fn new(w: i32, h: i32) -> Self {
        let n = (w.max(0) * h.max(0)) as usize;
        Frame { w, h, color: vec![0; n], light: vec![[0; 3]; n] }
    }

    pub fn clear(&mut self) {
        self.color.fill(0);
        self.light.fill([0; 3]);
    }

    #[inline]
    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            None
        } else {
            Some((y * self.w + x) as usize)
        }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u32 {
        self.idx(x, y).map(|i| self.color[i]).unwrap_or(0)
    }

    /// Alpha-blend one pixel.
    #[inline]
    pub fn put(&mut self, x: i32, y: i32, c: u32) {
        if let Some(i) = self.idx(x, y) {
            self.color[i] = over(self.color[i], c);
        }
    }

    /// Write one pixel without blending.
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, c: u32) {
        if let Some(i) = self.idx(x, y) {
            self.color[i] = c;
        }
    }

    /// Add light (glow) at a pixel. `c` is 0xRRGGBB, scaled by `k` (0..1).
    #[inline]
    pub fn glow(&mut self, x: i32, y: i32, c: u32, k: f32) {
        if let Some(i) = self.idx(x, y) {
            let k = k.clamp(0.0, 1.0);
            let l = &mut self.light[i];
            l[0] = l[0].saturating_add((((c >> 16) & 0xFF) as f32 * k) as u8);
            l[1] = l[1].saturating_add((((c >> 8) & 0xFF) as f32 * k) as u8);
            l[2] = l[2].saturating_add(((c & 0xFF) as f32 * k) as u8);
        }
    }

    /// A soft glow blob of radius `r` around (x, y).
    pub fn glow_blob(&mut self, x: i32, y: i32, r: i32, c: u32, k: f32) {
        for dy in -r..=r {
            for dx in -r..=r {
                let d2 = (dx * dx + dy * dy) as f32;
                let rr = (r * r).max(1) as f32;
                if d2 <= rr {
                    self.glow(x + dx, y + dy, c, k * (1.0 - d2 / rr) * 0.6);
                }
            }
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, c);
            }
        }
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, c: u32) {
        let rr = r * r + r; // slightly rounder pixel circles
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= rr {
                    self.put(cx + dx, cy + dy, c);
                }
            }
        }
    }

    pub fn ring(&mut self, cx: i32, cy: i32, rx: f32, ry: f32, c: u32) {
        if rx < 0.5 || ry < 0.5 {
            self.put(cx, cy, c);
            return;
        }
        let steps = ((rx.max(ry) * 7.0) as i32).max(12);
        let mut last = (i32::MIN, i32::MIN);
        for i in 0..steps {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            let p = (cx + (a.cos() * rx).round() as i32, cy + (a.sin() * ry).round() as i32);
            if p != last {
                self.put(p.0, p.1, c);
                last = p;
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u32) {
        let (mut x, mut y) = (x0, y0);
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.put(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Draw a bitmap given as rows of chars; `'#'` = colour, `'o'` = outline colour, others transparent.
    pub fn glyph(&mut self, x: i32, y: i32, rows: &[&str], c: u32, outline: u32) {
        for (j, row) in rows.iter().enumerate() {
            for (i, ch) in row.chars().enumerate() {
                match ch {
                    '#' => self.put(x + i as i32, y + j as i32, c),
                    'o' => self.put(x + i as i32, y + j as i32, outline),
                    _ => {}
                }
            }
        }
    }

    /// Copy another frame on top at (x, y), optionally mirrored.
    pub fn blit(&mut self, src: &Frame, x: i32, y: i32, mirror: bool) {
        for sy in 0..src.h {
            for sx in 0..src.w {
                let c = src.color[(sy * src.w + sx) as usize];
                if c >> 24 == 0 {
                    continue;
                }
                let dx = if mirror { src.w - 1 - sx } else { sx };
                self.put(x + dx, y + sy, c);
            }
        }
    }

    /// The final pixel: colour with light added on top. Light also lifts alpha so glows show
    /// over a transparent background.
    #[inline]
    pub fn resolved(&self, i: usize) -> u32 {
        let c = self.color[i];
        let l = self.light[i];
        if l == [0, 0, 0] {
            return c;
        }
        let a = (c >> 24) & 0xFF;
        let add = |s: u32, v: u8| ((((c >> s) & 0xFF) + v as u32).min(255)) << s;
        let lum = l[0].max(l[1]).max(l[2]) as u32;
        let na = a.max(lum.min(220));
        if a == 0 {
            // pure glow: colour is the light itself
            return (na << 24) | ((l[0] as u32) << 16) | ((l[1] as u32) << 8) | l[2] as u32;
        }
        (na << 24) | add(16, l[0]) | add(8, l[1]) | add(0, l[2])
    }

    pub fn is_empty(&self) -> bool {
        self.color.iter().all(|c| c >> 24 == 0) && self.light.iter().all(|l| *l == [0, 0, 0])
    }
}
