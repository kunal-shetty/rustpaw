//! A physical-pixel canvas (straight ARGB) with pixel-art helpers: nearest-neighbour upscaling of
//! logical frames, pixel frames for bubbles and panels, and an 8×8 pixel font.

use font8x8::UnicodeFonts;
use fx::{over, Frame};

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// The UI colours shared by bubbles and panels.
pub mod ui {
    pub const INK: u32 = 0xFF3B1F12;
    pub const PAPER: u32 = 0xFFFFF6E6;
    pub const PAPER_DIM: u32 = 0xFFF3E3C8;
    pub const ACCENT: u32 = 0xFFF08A2C;
    pub const ACCENT_DARK: u32 = 0xFFC4561C;
    pub const MUTED: u32 = 0xFF9A7A62;
    pub const SHADOW: u32 = 0x55000000;
    pub const OK: u32 = 0xFF3FA34D;
    pub const NO: u32 = 0xFFD9483B;
}

pub const GLYPH_ADV: i32 = 7;

fn glyph(c: char) -> [u8; 8] {
    font8x8::BASIC_FONTS
        .get(c)
        .or_else(|| font8x8::LATIN_FONTS.get(c))
        .or_else(|| match c {
            '\u{2018}' | '\u{2019}' => font8x8::BASIC_FONTS.get('\''),
            '\u{201C}' | '\u{201D}' => font8x8::BASIC_FONTS.get('"'),
            '\u{2013}' | '\u{2014}' => font8x8::BASIC_FONTS.get('-'),
            '\u{2026}' => font8x8::BASIC_FONTS.get('~'),
            '\u{20B9}' => font8x8::BASIC_FONTS.get('R'),
            _ => font8x8::BASIC_FONTS.get('?'),
        })
        .unwrap_or([0; 8])
}

pub fn text_width(s: &str, scale: i32) -> i32 {
    s.chars().count() as i32 * GLYPH_ADV * scale
}

/// Greedy word wrap to `max_chars` per line; honours newlines.
pub fn wrap(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(4);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let mut word = word.to_string();
            while word.chars().count() > max_chars {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let head: String = word.chars().take(max_chars).collect();
                word = word.chars().skip(max_chars).collect();
                lines.push(head);
            }
            let need = line.chars().count() + if line.is_empty() { 0 } else { 1 } + word.chars().count();
            if need > max_chars && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&word);
        }
        lines.push(line);
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) && lines.len() > 1 {
        lines.pop();
    }
    lines
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        Canvas { w, h, px: vec![0; (w.max(1) * h.max(1)) as usize] }
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        if w != self.w || h != self.h {
            *self = Canvas::new(w, h);
        }
    }

    pub fn clear(&mut self) {
        self.px.fill(0);
    }

    #[inline]
    pub fn put(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let i = (y * self.w + x) as usize;
            self.px[i] = over(self.px[i], c);
        }
    }

    pub fn get(&self, x: i32, y: i32) -> u32 {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize]
        } else {
            0
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        let opaque = c >> 24 == 0xFF;
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            for xx in x0..x1 {
                let i = row + xx as usize;
                self.px[i] = if opaque { c } else { over(self.px[i], c) };
            }
        }
    }

    /// Nearest-neighbour upscale of a logical frame (colour + light) at (dx, dy).
    pub fn blit_frame(&mut self, f: &Frame, dx: i32, dy: i32, scale: i32) {
        for ly in 0..f.h {
            for lx in 0..f.w {
                let c = f.resolved((ly * f.w + lx) as usize);
                if c >> 24 == 0 {
                    continue;
                }
                self.fill(dx + lx * scale, dy + ly * scale, scale, scale, c);
            }
        }
    }

    /// A pixel-art box: notched corners, `u`-thick outline, drop shadow.
    pub fn pixel_box(&mut self, x: i32, y: i32, w: i32, h: i32, u: i32, fill: u32, outline: u32) {
        // shadow
        self.fill(x + u, y + h, w - u, u, ui::SHADOW);
        self.fill(x + w, y + u, u, h - u, ui::SHADOW);
        // outline (notched)
        self.fill(x + u, y, w - 2 * u, u, outline);
        self.fill(x + u, y + h - u, w - 2 * u, u, outline);
        self.fill(x, y + u, u, h - 2 * u, outline);
        self.fill(x + w - u, y + u, u, h - 2 * u, outline);
        // fill
        self.fill(x + u, y + u, w - 2 * u, h - 2 * u, fill);
        // inner highlight
        self.fill(x + u, y + u, w - 2 * u, u, 0x40FFFFFF);
    }

    pub fn text(&mut self, x: i32, y: i32, s: &str, scale: i32, c: u32) -> i32 {
        let mut cx = x;
        for ch in s.chars() {
            let g = glyph(ch);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..8 {
                    if bits & (1 << col) != 0 {
                        self.fill(cx + col * scale, y + row as i32 * scale, scale, scale, c);
                    }
                }
            }
            cx += GLYPH_ADV * scale;
        }
        cx
    }

    /// Text with a 1-scale drop shadow, for readability on any wallpaper.
    pub fn text_shadow(&mut self, x: i32, y: i32, s: &str, scale: i32, c: u32, shadow: u32) -> i32 {
        self.text(x + scale.max(1), y + scale.max(1), s, scale, shadow);
        self.text(x, y, s, scale, c)
    }

    /// Premultiplied BGRA for UpdateLayeredWindow.
    pub fn write_premultiplied(&self, out: &mut [u32]) {
        for (o, &c) in out.iter_mut().zip(self.px.iter()) {
            let a = c >> 24;
            *o = if a == 255 {
                c
            } else if a == 0 {
                0
            } else {
                let m = |s: u32| ((((c >> s) & 0xFF) * a + 127) / 255) << s;
                (a << 24) | m(16) | m(8) | m(0)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_words() {
        assert_eq!(wrap("Found Resume_Kunal.pdf in Documents.", 20), vec!["Found", "Resume_Kunal.pdf in", "Documents."]);
        assert_eq!(wrap("a\nb", 10), vec!["a", "b"]);
        assert_eq!(wrap("abcdefghijkl", 5), vec!["abcde", "fghij", "kl"]);
    }

    #[test]
    fn premultiplies() {
        let mut c = Canvas::new(1, 1);
        c.px[0] = 0x80FF0000;
        let mut out = [0u32];
        c.write_premultiplied(&mut out);
        assert_eq!(out[0], 0x80800000);
    }
}
