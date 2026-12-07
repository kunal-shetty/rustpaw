//! Screen vision: grab the screen, shrink it, JPEG it, and ask a vision model where something is.
//!
//! Coordinates are physical screen pixels, the same space the cat walks in. A first look at the
//! whole (downscaled) screen gives a rough spot; a second look at a full-resolution crop around
//! that spot pins it down.

use base64::Engine;
use serde_json::Value;

/// A captured, encoded screenshot and how to map its pixels back to the screen.
#[derive(Clone, Debug)]
pub struct Shot {
    pub jpeg_b64: String,
    /// Size of the encoded image.
    pub w: u32,
    pub h: u32,
    /// Screen rectangle it covers (physical pixels).
    pub left: i32,
    pub top: i32,
    pub src_w: i32,
    pub src_h: i32,
}

impl Shot {
    /// Image pixel → screen pixel.
    pub fn to_screen(&self, x: f64, y: f64) -> (i32, i32) {
        let sx = self.left as f64 + x * self.src_w as f64 / self.w as f64;
        let sy = self.top as f64 + y * self.src_h as f64 / self.h as f64;
        (sx.round() as i32, sy.round() as i32)
    }
}

/// Inline images on NVIDIA's hosted API must stay under about 180 KB of base64.
pub const INLINE_LIMIT: usize = 175_000;

/// Box-filter downscale of a BGRA buffer to RGB.
fn shrink(bgra: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    let mut out = vec![0u8; nw * nh * 3];
    for y in 0..nh {
        let y0 = y * h / nh;
        let y1 = ((y + 1) * h / nh).max(y0 + 1).min(h);
        for x in 0..nw {
            let x0 = x * w / nw;
            let x1 = ((x + 1) * w / nw).max(x0 + 1).min(w);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for yy in y0..y1 {
                let row = &bgra[(yy * w + x0) * 4..(yy * w + x1) * 4];
                for p in row.chunks_exact(4) {
                    b += p[0] as u32;
                    g += p[1] as u32;
                    r += p[2] as u32;
                    n += 1;
                }
            }
            let o = (y * nw + x) * 3;
            out[o] = (r / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (b / n) as u8;
        }
    }
    out
}

/// Encode a BGRA capture as base64 JPEG no wider than `max_w`, shrinking until it fits `limit`.
pub fn encode(bgra: &[u8], w: usize, h: usize, max_w: usize, limit: usize) -> Result<(String, u32, u32), String> {
    let mut scale = (max_w as f64 / w as f64).min(1.0);
    for _ in 0..8 {
        let nw = ((w as f64 * scale).round() as usize).max(16);
        let nh = ((h as f64 * scale).round() as usize).max(16);
        let rgb = shrink(bgra, w, h, nw, nh);
        for q in [82u8, 70, 58] {
            let mut buf = Vec::new();
            jpeg_encoder::Encoder::new(&mut buf, q)
                .encode(&rgb, nw as u16, nh as u16, jpeg_encoder::ColorType::Rgb)
                .map_err(|e| e.to_string())?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
            if b64.len() <= limit {
                return Ok((b64, nw as u32, nh as u32));
            }
        }
        scale *= 0.8;
    }
    Err("screenshot too large to send".into())
}

/// Capture a screen rectangle (physical pixels) as BGRA.
#[cfg(windows)]
pub fn grab(left: i32, top: i32, w: i32, h: i32) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dib = match CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(d) => d,
            Err(e) => {
                let _ = DeleteDC(mem);
                ReleaseDC(None, screen);
                return Err(e.to_string());
            }
        };
        let old = SelectObject(mem, dib.into());
        let ok = BitBlt(mem, 0, 0, w, h, Some(screen), left, top, SRCCOPY).is_ok();
        let out = if ok { Some(std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec()) } else { None };
        SelectObject(mem, old);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out.ok_or_else(|| "couldn't capture the screen".to_string())
    }
}

#[cfg(not(windows))]
pub fn grab(_left: i32, _top: i32, _w: i32, _h: i32) -> Result<Vec<u8>, String> {
    Err("screen capture isn't supported on this platform yet".into())
}

/// The whole desktop (all monitors), in physical pixels.
#[cfg(windows)]
pub fn desktop_rect() -> (i32, i32, i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

#[cfg(not(windows))]
pub fn desktop_rect() -> (i32, i32, i32, i32) {
    (0, 0, 1920, 1080)
}

/// Screenshot of a screen rectangle, ready to send.
pub fn shot(left: i32, top: i32, w: i32, h: i32, max_w: usize) -> Result<Shot, String> {
    let bgra = grab(left, top, w, h)?;
    let (jpeg_b64, iw, ih) = encode(&bgra, w as usize, h as usize, max_w, INLINE_LIMIT)?;
    Ok(Shot { jpeg_b64, w: iw, h: ih, left, top, src_w: w, src_h: h })
}

/// What the vision model said.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub found: bool,
    /// Image pixel coordinates.
    pub x: f64,
    pub y: f64,
    pub what: String,
    pub answer: String,
}

pub fn prompt(target: Option<&str>, question: Option<&str>, w: u32, h: u32, zoomed: bool) -> String {
    let view = if zoomed { "a zoomed-in part of a Windows screen" } else { "a screenshot of a Windows desktop" };
    let mut p = format!(
        "This image is {view}, {w}x{h} pixels. Ignore the small orange pixel-art cat, it is the assistant.\n"
    );
    if let Some(t) = target.filter(|t| !t.trim().is_empty()) {
        p += &format!(
            "Find: {t}\nGive the pixel coordinates of the CENTER of it in this image, x from the left (0..{w}) and y from the top (0..{h}).\n"
        );
    }
    if let Some(q) = question.filter(|q| !q.trim().is_empty()) {
        p += &format!("Also answer briefly: {q}\n");
    }
    p += "Reply with only one JSON object and nothing else, like \
{\"found\": true, \"x\": 640, \"y\": 360, \"what\": \"short description of what is there\", \"answer\": \"\"}. \
If it is not visible, use \"found\": false and say in \"what\" what you see instead.";
    p
}

/// Pull the JSON object out of a model reply and read the point, accepting the coordinate
/// styles models tend to use: pixels, 0..1 fractions, or 0..1000 per-mille.
pub fn parse_seen(reply: &str, w: u32, h: u32) -> Option<Seen> {
    let text = crate::llm::strip_thinking(reply);
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let v: Value = serde_json::from_str(&text[start..=end]).ok()?;
    let num = |k: &str| v.get(k).and_then(|n| n.as_f64().or_else(|| n.as_str().and_then(|s| s.trim().parse().ok())));
    let (mut x, mut y) = match (num("x"), num("y")) {
        (Some(x), Some(y)) => (x, y),
        _ => match v.get("point").or_else(|| v.get("center")).and_then(|p| p.as_array()) {
            Some(a) if a.len() >= 2 => (a[0].as_f64()?, a[1].as_f64()?),
            _ => (-1.0, -1.0),
        },
    };
    if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) && (x > 0.0 || y > 0.0) {
        x *= w as f64;
        y *= h as f64;
    } else if (x > w as f64 || y > h as f64) && x <= 1000.0 && y <= 1000.0 {
        x = x / 1000.0 * w as f64;
        y = y / 1000.0 * h as f64;
    }
    let inside = x >= 0.0 && y >= 0.0 && x <= w as f64 && y <= h as f64;
    let found = v.get("found").and_then(|f| f.as_bool()).unwrap_or(inside) && inside;
    let s = |k: &str| v.get(k).and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
    Some(Seen { found, x, y, what: s("what"), answer: s("answer") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pixels_fractions_and_permille() {
        let s = parse_seen(r#"Sure! {"found": true, "x": 100, "y": 50, "what": "play button"}"#, 1280, 720).unwrap();
        assert!(s.found);
        assert_eq!((s.x, s.y), (100.0, 50.0));
        assert_eq!(s.what, "play button");
        let s = parse_seen(r#"{"found": true, "x": 0.5, "y": 0.25}"#, 1000, 800).unwrap();
        assert_eq!((s.x, s.y), (500.0, 200.0));
        let s = parse_seen(r#"{"x": 900, "y": 900}"#, 640, 360).unwrap();
        assert!(s.found);
        assert!((s.x - 576.0).abs() < 0.01 && (s.y - 324.0).abs() < 0.01);
        let s = parse_seen("<think>hmm</think>```json\n{\"found\": false, \"what\": \"a code editor\"}\n```", 640, 360).unwrap();
        assert!(!s.found);
        assert_eq!(s.what, "a code editor");
        assert!(parse_seen("no json here", 10, 10).is_none());
    }

    #[test]
    fn encodes_within_the_inline_limit_and_maps_back() {
        let (w, h) = (1920usize, 1080usize);
        let mut bgra = vec![0u8; w * h * 4];
        for (i, p) in bgra.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % w, i / w);
            p[0] = (x * 7 % 256) as u8;
            p[1] = (y * 3 % 256) as u8;
            p[2] = ((x ^ y) % 256) as u8;
            p[3] = 255;
        }
        let (b64, iw, ih) = encode(&bgra, w, h, 1280, INLINE_LIMIT).unwrap();
        assert!(b64.len() <= INLINE_LIMIT);
        assert!(iw <= 1280 && ih <= 720);
        let shot = Shot { jpeg_b64: b64, w: iw, h: ih, left: -1920, top: 0, src_w: w as i32, src_h: h as i32 };
        let (sx, sy) = shot.to_screen(iw as f64 / 2.0, ih as f64 / 2.0);
        assert!((sx + 960).abs() <= 2 && (sy - 540).abs() <= 2, "{sx},{sy}");
    }
}

#[cfg(all(test, windows))]
mod live {
    /// Captures the real screen (nothing is sent anywhere). Run with --ignored.
    #[test]
    #[ignore]
    fn grabs_the_real_screen() {
        let (l, t, w, h) = super::desktop_rect();
        let t0 = std::time::Instant::now();
        let s = super::shot(l, t, w, h, 1280).unwrap();
        eprintln!("screen {w}x{h} at ({l},{t}) -> {}x{} jpeg, {} KB base64, {:?}", s.w, s.h, s.jpeg_b64.len() / 1024, t0.elapsed());
        assert!(s.jpeg_b64.len() <= super::INLINE_LIMIT);
    }
}
