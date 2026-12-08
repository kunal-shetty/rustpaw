//! `rustpaw --preview <dir>` renders PNGs of the cat, every effect, and the widget on a mock
//! desktop, without opening any windows. Handy for art review and for the README.

use crate::canvas::{ui, Canvas};
use crate::cat::{At, Cat, World};
use crate::panel::{self, Bar, Confirm, Kind, Reply};
use crate::render::{self, Bubble, Layout, Timers};
use crate::sprites::{Anim, Sheet, HATS, SKINS};
use fx::{EffectKind, Frame, Fx};
use std::path::Path;

fn save(c: &Canvas, path: &Path) -> std::io::Result<()> {
    std::fs::write(path, crate::png::encode(c.w as u32, c.h as u32, &c.px))
}

fn checker(c: &mut Canvas, cell: i32) {
    for y in 0..c.h {
        for x in 0..c.w {
            let dark = ((x / cell) + (y / cell)) % 2 == 0;
            c.px[(y * c.w + x) as usize] = if dark { 0xFF2A2D3A } else { 0xFF323646 };
        }
    }
}

/// Every animation frame, then every skin and hat.
pub fn sprite_sheet(path: &Path) -> std::io::Result<()> {
    let sc = 4;
    let cell = 32 * sc + 8;
    let anims = [
        (Anim::Idle, "idle"),
        (Anim::Walk, "walk"),
        (Anim::Sit, "sit"),
        (Anim::Sleep, "sleep"),
        (Anim::Pounce, "pounce"),
        (Anim::Carry, "carry"),
        (Anim::Talk, "talk"),
        (Anim::Dragged, "dragged"),
        (Anim::PawTap, "paw tap"),
        (Anim::Read, "read"),
        (Anim::Shrug, "shrug"),
    ];
    let label_w = 110;
    let rows = anims.len() as i32 + 2;
    let mut c = Canvas::new(label_w + cell * 6 + 8, rows * cell + 8);
    checker(&mut c, 8);
    let sheet = Sheet::build("orange", "none");
    for (r, (a, name)) in anims.iter().enumerate() {
        let y = 4 + r as i32 * cell;
        c.text_shadow(8, y + cell / 2 - 8, name, 2, 0xFFFFFFFF, 0xFF000000);
        for (i, f) in sheet.frames(*a).iter().enumerate() {
            c.blit_frame(f, label_w + i as i32 * cell, y + 4, sc);
        }
    }
    let y = 4 + anims.len() as i32 * cell;
    c.text_shadow(8, y + cell / 2 - 8, "skins", 2, 0xFFFFFFFF, 0xFF000000);
    for (i, s) in SKINS.iter().enumerate() {
        c.blit_frame(Sheet::build(s, "none").frame(Anim::Idle, 0), label_w + i as i32 * cell, y + 4, sc);
    }
    let y = y + cell;
    c.text_shadow(8, y + cell / 2 - 8, "hats", 2, 0xFFFFFFFF, 0xFF000000);
    for (i, h) in HATS.iter().enumerate().skip(1) {
        c.blit_frame(Sheet::build("orange", h).frame(Anim::Idle, 0), label_w + (i as i32 - 1) * cell, y + 4, sc);
    }
    c.blit_frame(Sheet::build("orange", "party").frame(Anim::Walk, 1), label_w + 4 * cell, y + 4, sc);
    c.blit_frame(Sheet::build("calico", "santa").frame(Anim::Sit, 1), label_w + 5 * cell, y + 4, sc);
    save(&c, path)
}

/// All 20 effects, each caught mid-animation.
pub fn effects_sheet(path: &Path) -> std::io::Result<()> {
    let (lw, lh, sc) = (80, 64, 3);
    let cols = 5;
    let cell_w = lw * sc + 8;
    let cell_h = lh * sc + 30;
    let rows = (EffectKind::ALL.len() as i32 + cols - 1) / cols;
    let mut c = Canvas::new(cols * cell_w + 8, rows * cell_h + 8);
    checker(&mut c, 8);
    for (i, k) in EffectKind::ALL.iter().enumerate() {
        let mut fx = Fx::new();
        fx.spawn(*k, lw as f32 / 2.0, lh as f32 / 2.0 + 6.0, lw, lh);
        let t = match k {
            EffectKind::Snow | EffectKind::Rain | EffectKind::Leaves => 2.0,
            EffectKind::Fireworks => 0.75,
            EffectKind::Rainbow => 0.9,
            EffectKind::Zap => 0.05,
            EffectKind::Fireflies | EffectKind::Signal => 0.6,
            EffectKind::Bubbles | EffectKind::MusicNotes => 0.5,
            EffectKind::Zzz => 1.5,
            EffectKind::Confetti | EffectKind::Sparklers => 0.45,
            EffectKind::Hearts => 0.6,
            EffectKind::Glint | EffectKind::PawRipple | EffectKind::Shockwave => 0.15,
            EffectKind::Poof | EffectKind::PickupPop => 0.12,
            _ => 0.35,
        };
        let mut s = 0.0;
        while s < t {
            fx.update(1.0 / 30.0);
            s += 1.0 / 30.0;
        }
        let mut f = Frame::new(lw, lh);
        fx.draw(&mut f);
        let x = 4 + (i as i32 % cols) * cell_w;
        let y = 4 + (i as i32 / cols) * cell_h;
        c.fill(x, y, lw * sc, lh * sc, 0x30000000);
        c.blit_frame(&f, x, y, sc);
        c.text_shadow(x + 4, y + lh * sc + 6, k.name(), 2, 0xFFFFFFFF, 0xFF000000);
    }
    save(&c, path)
}

fn world(ground: f32, right: f32) -> World {
    World {
        ground,
        left: 0.0,
        right,
        cursor: (0.0, 0.0),
        cursor_speed: 0.0,
        idle_input_secs: 0.0,
        quiet: false,
        chase_cursor: false,
        wander: false,
        sleep_after_secs: 1e9,
        scale: 3.0,
    }
}

/// Paste `src` onto `dst` at (x, y).
fn paste(dst: &mut Canvas, src: &Canvas, x: i32, y: i32) {
    for sy in 0..src.h {
        for sx in 0..src.w {
            let p = src.px[(sy * src.w + sx) as usize];
            if p >> 24 != 0 {
                dst.put(x + sx, y + sy, p);
            }
        }
    }
}

struct Shot<'a> {
    x: f32,
    anim: Option<(Anim, usize)>,
    bubble: Option<&'a str>,
    fx: Vec<(EffectKind, At, f32)>,
    timer: Option<f32>,
    skin: &'a str,
    hat: &'a str,
    facing_left: bool,
}

/// The widget on a mock 1600×900 desktop: the hero flow, thinking, the command bar, a confirm
/// dialog and a reply panel.
pub fn widget(path: &Path) -> std::io::Result<()> {
    let (w, h) = (1600, 900);
    let taskbar = 48;
    let ground = (h - taskbar) as f32;
    let mut c = Canvas::new(w, h);
    // wallpaper: dusk gradient with a few pixel stars
    for y in 0..h {
        let t = y as f32 / h as f32;
        let col = fx::lerp_color(0xFF1B2A4A, 0xFFE58A6E, t.powf(1.6));
        for x in 0..w {
            c.px[(y * w + x) as usize] = col;
        }
    }
    let mut rng = fx::Rng::new(42);
    for _ in 0..90 {
        let (x, y) = ((rng.f() * w as f32) as i32, (rng.f() * h as f32 * 0.5) as i32);
        c.fill(x, y, 2, 2, 0xA0FFFFFF);
    }
    // desktop icons
    for (i, name) in ["Resume_Kunal.pdf", "Screenshots", "notes.txt"].iter().enumerate() {
        let (ix, iy) = (28, 30 + i as i32 * 110);
        let col = if i == 1 { 0xFFF2C14E } else { 0xFFFFFFFF };
        c.fill(ix + 14, iy, 40, 50, col);
        c.fill(ix + 14, iy + 50, 40, 3, 0x40000000);
        if i == 0 {
            c.fill(ix + 22, iy + 14, 24, 4, 0xFFD9483B);
            c.fill(ix + 22, iy + 24, 24, 3, 0xFF9AA8BC);
            c.fill(ix + 22, iy + 32, 18, 3, 0xFF9AA8BC);
        }
        c.text_shadow(ix + 34 - crate::canvas::text_width(name, 1) / 2, iy + 60, name, 1, 0xFFFFFFFF, 0xC0000000);
    }
    // a window
    c.fill(430, 70, 500, 300, 0xFFF4F5F8);
    c.fill(430, 70, 500, 30, 0xFFDDE1EA);
    c.text(444, 81, "Documents - File Explorer", 1, 0xFF333333);
    for i in 0..6 {
        c.fill(450, 120 + i * 40, 22, 26, 0xFF5A8FD8);
        c.fill(482, 130 + i * 40, 180, 6, 0xFFB8C0CC);
    }
    c.fill(930, 76, 8, 300, 0x30000000);
    // taskbar
    c.fill(0, h - taskbar, w, taskbar, 0xF0202534);
    for i in 0..7 {
        let x = w / 2 - 7 * 26 + i * 52;
        c.fill(x, h - taskbar + 10, 30, 28, if i == 3 { 0xFF1DB954 } else { 0xFF5A6478 });
    }
    c.text(w - 120, h - 30, "6:40 PM", 2, 0xFFFFFFFF);

    let shots = [
        // 1. hero flow: found the file, carrying it back, confetti and reply bubble
        Shot { x: 260.0, anim: Some((Anim::Talk, 1)), bubble: Some("Found Resume_Kunal.pdf in Documents."), fx: vec![(EffectKind::Confetti, At::Head, 0.55)], timer: None, skin: "orange", hat: "none", facing_left: false },
        // 2. thinking, with an hourglass running beside it
        Shot { x: 1340.0, anim: Some((Anim::Idle, 0)), bubble: None, fx: vec![(EffectKind::OrbitStars, At::Head, 0.6), (EffectKind::Question, At::Head, 0.3)], timer: Some(0.35), skin: "orange", hat: "santa", facing_left: true },
    ];
    let l = Layout::new(3, 1.0);
    let sheet_cache = |skin: &str, hat: &str| Sheet::build(skin, hat);
    for s in &shots {
        let mut cat = Cat::new(s.x, ground, 9);
        cat.facing_left = s.facing_left;
        let wld = world(ground, w as f32);
        cat.update(0.0, &wld);
        let sheet = sheet_cache(s.skin, s.hat);
        let mut fxm = Fx::new();
        for (k, at, t) in &s.fx {
            let (ax, ay) = l.anchor(*at, cat.facing_left, (cat.x, cat.y));
            fxm.spawn(*k, ax, ay, l.lw, l.lh);
            let mut tt = 0.0;
            while tt < *t {
                fxm.update(1.0 / 30.0);
                tt += 1.0 / 30.0;
            }
        }
        let bubble = s.bubble.and_then(|b| Bubble::fit(b, &l));
        let timers = Timers { soonest: s.timer, count: if s.timer.is_some() { 1 } else { 0 } };
        let mut canvas = Canvas::new(1, 1);
        let mut lf = Frame::new(1, 1);
        // force a specific pose for the picture
        let forced = s.anim;
        render_forced(&mut canvas, &mut lf, &l, &cat, &sheet, &fxm, bubble.as_ref(), &timers, forced);
        let (wx, wy) = l.window_pos(cat.x, cat.y);
        paste(&mut c, &canvas, wx, wy);
    }

    // 3. a cat walking with the file in its mouth (mid-flow)
    {
        let sheet = Sheet::build("orange", "none");
        let mut lf = Frame::new(40, 40);
        lf.blit(sheet.frame(Anim::Carry, 2), 4, 4, true);
        let mut fxm = Fx::new();
        fxm.spawn(EffectKind::Glint, 8.0, 22.0, 40, 40);
        fxm.update(0.2);
        fxm.draw(&mut lf);
        let mut cc = Canvas::new(120, 120);
        cc.blit_frame(&lf, 0, 0, 3);
        paste(&mut c, &cc, 150 - 12, 210);
    }

    // 4. command bar above a cat
    let ts = 2;
    let mut bar = Bar::default();
    bar.insert_str("where is my resume");
    let mut pc = Canvas::new(1, 1);
    panel::draw(&mut pc, &Kind::Bar(bar), ts, 0.0);
    let bar_x = 270;
    let bar_y = 440;
    paste(&mut c, &pc, bar_x, bar_y);
    {
        let sheet = Sheet::build("orange", "none");
        let cat = Cat::new(bar_x as f32 + pc.w as f32 / 2.0, ground, 1);
        let mut fxm = Fx::new();
        let (ax, ay) = l.anchor(At::Head, false, (cat.x, cat.y));
        fxm.spawn(EffectKind::SparkleBurst, ax, ay - 6.0, l.lw, l.lh);
        fxm.update(0.25);
        let mut canvas = Canvas::new(1, 1);
        let mut lf = Frame::new(1, 1);
        render_forced(&mut canvas, &mut lf, &l, &cat, &sheet, &fxm, None, &Timers { soonest: None, count: 0 }, Some((Anim::Sit, 0)));
        let (wx, wy) = l.window_pos(cat.x, cat.y);
        paste(&mut c, &canvas, wx, wy);
    }

    // 5. confirm dialog
    let cf = Confirm {
        title: "Move 3 items to ~\\Desktop\\Screenshots?".into(),
        lines: vec!["+ new folder C:\\Users\\you\\Desktop\\Screenshots".into(), "> Screenshot 2026-12-01 101010.png".into(), "> Screenshot 2026-12-03 184522.png".into(), "> Screenshot 2026-12-06 093000.png".into()],
        yes_selected: true,
        reply: None,
    };
    let mut cc = Canvas::new(1, 1);
    panel::draw(&mut cc, &Kind::Confirm(cf), ts, 0.0);
    paste(&mut c, &cc, 990, 60);

    // 6. reply panel (summary)
    let rp = Reply::new("Resume_Kunal.pdf, 2 pages:\n- Final-year CS student, Mumbai\n- Built Paws & Puzzles (Android, 10k+ installs)\n- Rust, Kotlin, TypeScript, SQL\n- Hackathon winner 2025\nWant me to open it?");
    let mut rc = Canvas::new(1, 1);
    panel::draw(&mut rc, &Kind::Reply(rp), ts, 0.0);
    paste(&mut c, &rc, 990, 380);

    // captions
    let cap = |c: &mut Canvas, x: i32, y: i32, s: &str| {
        c.text_shadow(x, y, s, 2, 0xFFFFE680, 0xFF000000);
    };
    cap(&mut c, 40, 640, "1. find my resume");
    cap(&mut c, 270, 410, "2. Ctrl+Space command bar");
    cap(&mut c, 990, 30, "3. confirm before file changes");
    cap(&mut c, 990, 350, "4. long replies open a panel");
    cap(&mut c, 1100, 700, "5. thinking + timer");
    let _ = ui::INK;
    save(&c, path)
}

#[allow(clippy::too_many_arguments)]
fn render_forced(canvas: &mut Canvas, lf: &mut Frame, l: &Layout, cat: &Cat, sheet: &Sheet, fxm: &Fx, bubble: Option<&Bubble>, timers: &Timers, pose: Option<(Anim, usize)>) {
    let pose = pose.unwrap_or_else(|| cat.anim());
    render::draw(canvas, lf, l, cat, pose, sheet, fxm, bubble, timers, false, true);
}

pub fn all(dir: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let a = dir.join("rustpaw-sprites.png");
    let b = dir.join("rustpaw-effects.png");
    let c = dir.join("rustpaw-widget.png");
    sprite_sheet(&a)?;
    effects_sheet(&b)?;
    widget(&c)?;
    Ok(vec![a, b, c])
}

/// A multi-size .ico (PNG entries) of the idle cat, for shortcuts and installers.
pub fn icon(path: &Path) -> std::io::Result<()> {
    let f = crate::sprites::icon_frame("orange");
    let mut entries = Vec::new();
    for size in [16i32, 32, 48, 64, 128, 256] {
        let mut px = vec![0u32; (size * size) as usize];
        for y in 0..size {
            for x in 0..size {
                px[(y * size + x) as usize] = f.get(x * 32 / size, y * 32 / size);
            }
        }
        entries.push((size, crate::png::encode(size as u32, size as u32, &px)));
    }
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * entries.len() as u32;
    for (size, data) in &entries {
        let b = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[b, b, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &entries {
        out.extend_from_slice(data);
    }
    std::fs::write(path, out)
}
