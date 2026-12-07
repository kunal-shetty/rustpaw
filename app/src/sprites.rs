//! Rusty's pixel art: the Paws & Puzzles cat.
//!
//! The front-facing poses come straight from the Paws & Puzzles text art (`tools/gen_cat.py` in
//! the game repo): the same 32x32 chibi body, big green eyes, swishing tail, breeds and hats.
//! The side view for walking, carrying and pouncing is new work, drawn in the same style and
//! palette. All art is built in code at startup, so it is embedded in the binary.

use fx::Frame;
use std::collections::HashMap;

pub const S: i32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anim {
    Idle,
    Walk,
    Sit,
    Sleep,
    Pounce,
    Carry,
    Talk,
    Dragged,
    PawTap,
    Read,
    Shrug,
}

impl Anim {
    pub fn fps(self) -> f32 {
        match self {
            Anim::Idle => 4.0,
            Anim::Walk | Anim::Carry => 12.0,
            Anim::Sit => 3.0,
            Anim::Sleep => 2.0,
            Anim::Pounce => 12.0,
            Anim::Talk => 8.0,
            Anim::Dragged => 4.0,
            Anim::PawTap => 8.0,
            Anim::Read => 1.5,
            Anim::Shrug => 4.0,
        }
    }
}

// ---------------- the Paws & Puzzles palette ----------------

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

pub const INK: u32 = rgb(11, 8, 32);
pub const FUR: u32 = rgb(255, 170, 84);
pub const STRIPE: u32 = rgb(226, 124, 52);
pub const LIT: u32 = rgb(255, 205, 140);
pub const MUZZLE: u32 = rgb(255, 246, 232);
pub const NOSE: u32 = rgb(255, 139, 167);
pub const EYE: u32 = rgb(72, 196, 158);
const WHITE: u32 = rgb(255, 255, 255);

fn pal(c: char) -> u32 {
    match c {
        'k' => INK,
        'o' => FUR,
        'd' => STRIPE,
        'h' => LIT,
        'w' => MUZZLE,
        'p' => NOSE,
        'b' => EYE,
        'W' => WHITE,
        'g' => rgb(255, 211, 77),
        'G' => rgb(196, 138, 18),
        'y' => rgb(255, 241, 176),
        'r' => rgb(255, 107, 139),
        'R' => rgb(184, 58, 94),
        's' => rgb(98, 198, 255),
        'S' => rgb(46, 127, 191),
        'v' => rgb(140, 104, 220),
        'V' => rgb(88, 70, 163),
        'n' => rgb(37, 29, 74),
        'c' => rgb(150, 98, 60),
        'C' => rgb(98, 62, 40),
        'e' => rgb(167, 155, 214),
        _ => 0,
    }
}

/// Paint text art onto `f` at (x0, y0); '.' is transparent.
fn art(f: &mut Frame, x0: i32, y0: i32, rows: &[&str]) {
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch != '.' {
                f.set(x0 + x as i32, y0 + y as i32, pal(ch));
            }
        }
    }
}

const BODY: [&str; 32] = [
    "................................",
    "................................",
    "................................",
    "................................",
    "................................",
    "................................",
    "................................",
    "......kk..............kk........",
    ".....kook............kook.......",
    ".....koppk..........kppok.......",
    ".....kopppkkkkkkkkkkpppok.......",
    ".....kohhoooddooddooohhok.......",
    "....kohhooooddooddoooohhok......",
    "....kohoooooooooooooooohok......",
    "....koooooooooooooooooooook.....",
    "...kdoooooooooooooooooooodk.....",
    "...kdoooooooooooooooooooodk.....",
    "...koooooooooooooooooooooook....",
    "...koooooooowwwwwwoooooooook....",
    "...koooooowwwwppwwwwoooooook....",
    "...kdooooowwwwwwwwwwooooodk.....",
    "....kooooooowwwwwwooooooook.....",
    "....kkoooooooooooooooooookk.....",
    ".....kkkooooooooooooooookk......",
    "......kooookkkkkkkkkoooook......",
    "......koodoowwwwwwoodoook.......",
    "......koodoowwwwwwoodoook.......",
    ".....kooooowwwwwwwwooooook......",
    ".....kooooowwwwwwwwooooook......",
    ".....kkwwwkkkkkkkkkkwwwkk.......",
    "......kkkkk........kkkkk........",
    "................................",
];

#[derive(Clone, Copy, PartialEq)]
enum Eyes {
    Open,
    Closed,
    Happy,
    Wince,
    Wide,
}

fn eyes(f: &mut Frame, e: Eyes) {
    let two = |f: &mut Frame, rows: &[&str]| {
        art(f, 8, 15, rows);
        art(f, 18, 15, rows);
    };
    match e {
        Eyes::Open => two(f, &["kkkk", "kWbk", "kbbk", "kkkk"]),
        Eyes::Closed => two(f, &["....", "....", "kkkk", "...."]),
        Eyes::Happy => two(f, &["....", ".kk.", "k..k", "...."]),
        Eyes::Wide => two(f, &["kkkk", "kWWk", "kWbk", "kkkk"]),
        Eyes::Wince => {
            art(f, 8, 15, &["k...", ".kk.", "..kk", ".kk.", "k..."]);
            art(f, 18, 15, &["...k", ".kk.", "kk..", ".kk.", "...k"]);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mouth {
    Smile,
    Open,
    Small,
}

fn face(f: &mut Frame, m: Mouth) {
    // whiskers
    art(f, 4, 19, &["kk....................kk", "........................", "kk......................kk"]);
    match m {
        Mouth::Smile => art(f, 13, 20, &["..kk..", "kk..kk"]),
        Mouth::Open => art(f, 13, 20, &[".kkkk.", ".kppk.", "..kk.."]),
        Mouth::Small => art(f, 13, 20, &["..kk..", "......"]),
    }
}

const TAILS: [(i32, i32, [&str; 12]); 3] = [
    (24, 14, ["....kkk.", "....kook", "....kodk", "...kook.", "...kook.", "..koodk.", "kkoodok.", "koooook.", "kooook..", "kkkkk...", "........", "........"]),
    (24, 15, ["......kk", ".....kok", "....kook", "....kodk", "....kook", "...kodk.", "...kook.", "..koodk.", "kkoodok.", "koooook.", "kooook..", "kkkkk..."]),
    (24, 13, ["...kkk..", "...kook.", "...kodk.", "...kook.", "...kodk.", "...kook.", "...kook.", "...kodk.", "..koook.", "kkoodok.", "koooook.", "kkkkkk.."]),
];

fn tail(f: &mut Frame, i: usize) {
    let (x, y, rows) = &TAILS[i % 3];
    art(f, *x, *y, rows);
}

#[derive(Clone, Copy)]
struct Front {
    eyes: Eyes,
    mouth: Mouth,
    tail: Option<usize>,
    /// 0 none, 1 right paw raised, 2 paw tapping down, 3 both paws out (shrug)
    paws: u8,
    book: Option<bool>,
}

impl Default for Front {
    fn default() -> Self {
        Front { eyes: Eyes::Open, mouth: Mouth::Smile, tail: Some(0), paws: 0, book: None }
    }
}

fn paw(f: &mut Frame, x: i32, y: i32) {
    art(f, x, y, &[".kkk.", "koook", "koook", "kwwwk", ".kkk."]);
}

fn front(p: Front) -> Frame {
    let mut f = Frame::new(S, S);
    if let Some(t) = p.tail {
        tail(&mut f, t);
    }
    art(&mut f, 0, 0, &BODY);
    eyes(&mut f, p.eyes);
    face(&mut f, p.mouth);
    match p.paws {
        1 => paw(&mut f, 23, 17),
        2 => paw(&mut f, 21, 25),
        3 => {
            paw(&mut f, 0, 19);
            paw(&mut f, 27, 19);
        }
        _ => {}
    }
    if let Some(flip) = p.book {
        art(
            &mut f,
            8,
            22,
            &[
                "kkkkkkkkkkkkkkkk",
                "kWWWWWWkkWWWWWWk",
                "kWeeeeWkkWeeeeWk",
                "kWWWWWWkkWWWWWWk",
                "kWeeeWWkkWeeeWWk",
                "kWWWWWWkkWWWWWWk",
                "kccccccccccccccC",
                "kkkkkkkkkkkkkkkk",
            ],
        );
        if flip {
            art(&mut f, 16, 21, &["kkkkk", "kWWWk", "kWeWk", "kWWWk", "kWWk.", "kkk.."]);
        }
        paw(&mut f, 5, 23);
        paw(&mut f, 22, 23);
    }
    f
}

/// Copy rows so the head nods down by `dy` (sleep breathing).
fn nod(src: &Frame, until_row: i32, dy: i32) -> Frame {
    let mut f = src.clone();
    for y in (0..=until_row).rev() {
        for x in 0..S {
            let c = if y - dy >= 0 { src.get(x, y - dy) } else { 0 };
            f.set(x, y, c);
        }
    }
    f
}

/// Stretch the body by repeating rows (dangling when dragged), feet swaying.
fn stretch(src: &Frame, sway: i32) -> Frame {
    let mut f = Frame::new(S, S);
    // rows 7..=23 move up 3, row 24 repeated, then the rest
    let mut out_y = 4;
    for y in 7..S {
        let reps = if (24..=26).contains(&y) { 2 } else { 1 };
        for _ in 0..reps {
            if out_y < S {
                let dx = if y >= 27 { sway } else { 0 };
                for x in 0..S {
                    let c = src.get(x - dx, y);
                    if c >> 24 != 0 {
                        f.set(x, out_y, c);
                    }
                }
            }
            out_y += 1;
        }
    }
    f
}

// ---------------- side view (new work, same style) ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum M {
    None,
    Fur,
    Stripe,
    Lit,
    Muzzle,
    Pink,
    Ink,
    Prop(u32),
}

struct Grid {
    m: [[M; S as usize]; S as usize],
}

impl Grid {
    fn new() -> Self {
        Grid { m: [[M::None; S as usize]; S as usize] }
    }
    fn set(&mut self, x: i32, y: i32, m: M) {
        if (0..S).contains(&x) && (0..S).contains(&y) {
            self.m[y as usize][x as usize] = m;
        }
    }
    fn get(&self, x: i32, y: i32) -> M {
        if (0..S).contains(&x) && (0..S).contains(&y) {
            self.m[y as usize][x as usize]
        } else {
            M::None
        }
    }
    fn over(&mut self, x: i32, y: i32, m: M) {
        if !matches!(self.get(x, y), M::None) {
            self.set(x, y, m);
        }
    }
    fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, m: M) {
        for y in (cy - ry).floor() as i32..=(cy + ry).ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (x as f32 - cx) / rx.max(0.5);
                let dy = (y as f32 - cy) / ry.max(0.5);
                if dx * dx + dy * dy <= 1.05 {
                    self.set(x, y, m);
                }
            }
        }
    }
    fn ellipse_over(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, m: M) {
        for y in (cy - ry).floor() as i32..=(cy + ry).ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let dx = (x as f32 - cx) / rx.max(0.5);
                let dy = (y as f32 - cy) / ry.max(0.5);
                if dx * dx + dy * dy <= 1.0 {
                    self.over(x, y, m);
                }
            }
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, m: M) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, m);
            }
        }
    }
    fn tri(&mut self, a: (i32, i32), b: (i32, i32), c: (i32, i32), m: M) {
        let (minx, maxx) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
        let (miny, maxy) = (a.1.min(b.1).min(c.1), a.1.max(b.1).max(c.1));
        let edge = |p: (i32, i32), q: (i32, i32), x: i32, y: i32| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0);
        for y in miny..=maxy {
            for x in minx..=maxx {
                let e1 = edge(a, b, x, y);
                let e2 = edge(b, c, x, y);
                let e3 = edge(c, a, x, y);
                if (e1 >= 0 && e2 >= 0 && e3 >= 0) || (e1 <= 0 && e2 <= 0 && e3 <= 0) {
                    self.set(x, y, m);
                }
            }
        }
    }
    fn path(&mut self, pts: &[(i32, i32)], thick: i32, m: M) {
        for w in pts.windows(2) {
            let (x0, y0) = w[0];
            let (x1, y1) = w[1];
            let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
            for i in 0..=n {
                let x = x0 + (x1 - x0) * i / n;
                let y = y0 + (y1 - y0) * i / n;
                self.rect(x - thick / 2, y - thick / 2, thick, thick, m);
            }
        }
    }
    /// Colour it in the base (orange) palette and add the ink outline.
    fn render(&self) -> Frame {
        let mut f = Frame::new(S, S);
        for y in 0..S {
            for x in 0..S {
                let c = match self.get(x, y) {
                    M::None => continue,
                    M::Fur => FUR,
                    M::Stripe => STRIPE,
                    M::Lit => LIT,
                    M::Muzzle => MUZZLE,
                    M::Pink => NOSE,
                    M::Ink => INK,
                    M::Prop(c) => c,
                };
                f.set(x, y, c);
            }
        }
        for y in 0..S {
            for x in 0..S {
                if self.get(x, y) != M::None {
                    continue;
                }
                let near = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| !matches!(self.get(x + dx, y + dy), M::None | M::Ink));
                if near {
                    f.set(x, y, INK);
                }
            }
        }
        f
    }
}

#[derive(Clone, Copy, Default)]
struct Side {
    /// per leg (x offset, lift): back-far, back-near, front-far, front-near
    legs: [(i32, i32); 4],
    bob: i32,
    tail: i32,
    carry: bool,
    body_dy: i32,
    head_dy: i32,
    leap: bool,
    stretch: f32,
}

fn file_icon(f: &mut Frame, x: i32, y: i32) {
    art(f, x, y, &["kkkkk.", "kWWWkk", "kWssWk", "kWeeWk", "kWeeWk", "kkkkkk"]);
}

/// Returns the frame and the hat offset relative to the front-view head.
fn side(p: Side) -> (Frame, (i32, i32)) {
    let mut g = Grid::new();
    let by = 20 + p.bob + p.body_dy; // body centre line
    let hip = by + 2;
    // tail: rises from the rump and curls at the tip
    let t = p.tail;
    g.path(&[(6, by), (4, by - 2), (3, by - 5), (3 + t, by - 8), (5 + t, by - 10)], 2, M::Fur);
    g.over(3, by - 5, M::Stripe);
    g.over(4 + t, by - 9, M::Stripe);
    // one leg: from the hip to a little white paw on the ground
    let leg = |g: &mut Grid, hx: i32, (dx, lift): (i32, i32), m: M| {
        let (fx, fy) = if p.leap {
            (hx + dx, hip + 4)
        } else {
            (hx + dx, 29 - lift)
        };
        g.path(&[(hx, hip), (hx + dx / 2, (hip + fy) / 2), (fx, fy - 1)], 2, m);
        g.rect(fx - 1, fy - 1, 3, 2, M::Muzzle);
    };
    // far legs first, a shade darker
    leg(&mut g, 8, p.legs[0], M::Stripe);
    leg(&mut g, 17, p.legs[2], M::Stripe);
    // slim body
    let rx = 7.5 * p.stretch.max(0.8);
    g.ellipse(13.0, by as f32, rx, 3.6, M::Fur);
    g.ellipse_over(14.0, by as f32 + 2.6, rx - 3.0, 1.2, M::Muzzle);
    for sx in [9, 12, 15] {
        g.over(sx, by - 3, M::Stripe);
        g.over(sx, by - 2, M::Stripe);
    }
    // near legs
    leg(&mut g, 10, p.legs[1], M::Fur);
    leg(&mut g, 19, p.legs[3], M::Fur);
    // big round head (the cute part)
    let hx = 22;
    let hy = 13 + p.bob + p.body_dy + p.head_dy;
    g.tri((hx - 5, hy - 3), (hx - 4, hy - 9), (hx - 1, hy - 5), M::Fur);
    g.tri((hx + 1, hy - 5), (hx + 4, hy - 9), (hx + 5, hy - 3), M::Fur);
    g.tri((hx - 4, hy - 4), (hx - 4, hy - 7), (hx - 2, hy - 5), M::Pink);
    g.tri((hx + 2, hy - 5), (hx + 4, hy - 7), (hx + 4, hy - 4), M::Pink);
    g.ellipse(hx as f32, hy as f32, 6.5, 5.5, M::Fur);
    g.ellipse_over(hx as f32 - 2.5, hy as f32 - 3.5, 2.5, 1.0, M::Lit);
    for sx in [hx - 2, hx, hx + 2] {
        g.over(sx, hy - 5, M::Stripe);
    }
    g.ellipse_over(hx as f32 + 4.0, hy as f32 + 2.5, 2.8, 2.0, M::Muzzle);
    let mut f = g.render();
    art(&mut f, hx + 1, hy - 3, &["kkkk", "kWbk", "kbbk", "kkkk"]);
    art(&mut f, hx + 6, hy + 1, &["p"]);
    art(&mut f, hx + 4, hy + 3, &["k.k", ".k."]);
    art(&mut f, hx + 8, hy + 2, &["kk"]);
    if p.carry {
        file_icon(&mut f, hx + 3, hy + 3);
    }
    (f, (hx - 16, hy - 15))
}

fn walk(i: usize, carry: bool) -> Side {
    // four frames of stance (paw slides back), two of swing (paw lifts and steps forward)
    const DX: [i32; 6] = [2, 1, 0, -1, -1, 1];
    const LIFT: [i32; 6] = [0, 0, 0, 0, 2, 2];
    // diagonal pairs move together: back-near with front-far, back-far with front-near
    let phase = [3usize, 0, 0, 3];
    let mut legs = [(0, 0); 4];
    for (k, ph) in phase.iter().enumerate() {
        let f = (i + ph) % 6;
        legs[k] = (DX[f], LIFT[f]);
    }
    let bob = if i == 1 || i == 4 { -1 } else { 0 };
    Side { legs, bob, tail: [0, 1, 1, 0, -1, -1][i], carry, stretch: 1.0, ..Default::default() }
}

fn pounce(i: usize) -> Side {
    let stand = Side { stretch: 1.0, ..Default::default() };
    match i {
        // wiggle down, crouch, leap with legs stretched, land
        0 => Side { body_dy: 2, head_dy: 1, tail: 1, legs: [(-1, 0), (-1, 0), (1, 0), (1, 0)], ..stand },
        1 => Side { body_dy: 3, head_dy: 1, tail: -1, legs: [(-2, 0), (-2, 0), (2, 0), (2, 0)], ..stand },
        2 => Side { body_dy: -4, stretch: 1.15, leap: true, tail: 2, legs: [(-5, 0), (-4, 0), (4, 0), (5, 0)], ..stand },
        3 => Side { body_dy: 1, head_dy: 1, legs: [(-2, 1), (-2, 1), (2, 0), (2, 0)], ..stand },
        _ => stand,
    }
}

// ---------------- breeds ----------------

pub const SKINS: [&str; 7] = ["orange", "black", "gray", "white", "calico", "siamese", "tuxedo"];
pub const HATS: [&str; 5] = ["none", "party", "santa", "crown", "bow"];

/// Recolour fur in place, like the game's breed swaps.
fn recolor(f: &mut Frame, skin: &str) {
    let swap: &[(u32, u32)] = match skin {
        "tuxedo" => &[(FUR, rgb(46, 44, 64)), (STRIPE, rgb(34, 32, 50)), (LIT, rgb(74, 72, 98))],
        "white" | "snow" => &[(FUR, rgb(248, 244, 240)), (STRIPE, rgb(224, 218, 216)), (LIT, rgb(255, 255, 255)), (MUZZLE, rgb(255, 255, 255))],
        "black" => &[(FUR, rgb(42, 36, 66)), (STRIPE, rgb(28, 24, 48)), (LIT, rgb(72, 64, 106)), (MUZZLE, rgb(84, 76, 120))],
        "gray" | "grey" => &[(FUR, rgb(152, 158, 178)), (STRIPE, rgb(104, 110, 132)), (LIT, rgb(194, 200, 214))],
        "siamese" => &[(FUR, rgb(240, 222, 190)), (STRIPE, rgb(116, 82, 60)), (LIT, rgb(250, 238, 214))],
        _ => &[],
    };
    for y in 0..f.h {
        for x in 0..f.w {
            let c = f.get(x, y);
            if skin == "calico" {
                if c == FUR || c == STRIPE || c == LIT {
                    let patch = (x / 6 + y / 5) % 3;
                    f.set(x, y, [rgb(245, 236, 224), rgb(232, 142, 68), rgb(62, 50, 58)][patch as usize]);
                }
            } else if let Some((_, to)) = swap.iter().find(|(from, _)| *from == c) {
                f.set(x, y, *to);
            }
        }
    }
}

// ---------------- hats (from the game's accessories) ----------------

fn hat(f: &mut Frame, which: &str, dx: i32, dy: i32) {
    match which {
        "party" => art(f, 10 + dx, dy, &["....gg....", "....ky....", "...krsk...", "...krsk...", "..ksrrsk..", "..ksrrsk..", ".krrssrrk.", ".krrssrrk.", "ksrrrrrrsk", "ksssrrsssk", "kkkkkkkkkk"]),
        "santa" => art(f, 6 + dx, 2 + dy, &["..............kWk.", ".........kkkkkkk..", "......kkkrrrrrk...", "....kkrrrrrrrrrk..", "...krrrrrrrrrrrk..", "..krrrrrrrrrrrrrk.", ".kWWWWWWWWWWWWWWWk", ".kWWWWWWWWWWWWWWWk", "..kkkkkkkkkkkkkkk."]),
        "crown" => art(f, 9 + dx, 4 + dy, &["k...k....k...k", "kgk.kgk.kgk.gk", "kgkkgggkgggkgk", "kggggggggggggk", "kgggrggsggrggk", "kGGGGGGGGGGGGk", "kkkkkkkkkkkkkk"]),
        "bow" => art(f, 9 + dx, 7 + dy, &["kkk...kkk", "krrk.krrk", "krrrkrrrk", "krRrgrRrk", "krrrkrrrk", "krrk.krrk", "kkk...kkk"]),
        _ => {}
    }
}

/// All of the cat's frames for one breed and hat.
pub struct Sheet {
    frames: HashMap<Anim, Vec<Frame>>,
}

impl Sheet {
    pub fn build(skin: &str, hat_name: &str) -> Sheet {
        let fin_front = |mut f: Frame, dy: i32| {
            recolor(&mut f, skin);
            hat(&mut f, hat_name, 0, dy);
            f
        };
        let fin_side = |(mut f, (ax, ay)): (Frame, (i32, i32))| {
            recolor(&mut f, skin);
            // hats are drawn for the front head; side() says how far to shift them
            hat(&mut f, hat_name, ax, ay);
            f
        };
        let d = Front::default();
        let mut frames = HashMap::new();
        frames.insert(
            Anim::Idle,
            vec![
                fin_front(front(d), 0),
                fin_front(front(Front { eyes: Eyes::Closed, ..d }), 0),
                fin_front(front(Front { tail: Some(1), ..d }), 0),
                fin_front(front(Front { tail: Some(2), ..d }), 0),
            ],
        );
        frames.insert(
            Anim::Sit,
            vec![
                fin_front(front(Front { tail: Some(1), ..d }), 0),
                fin_front(front(Front { tail: Some(1), eyes: Eyes::Happy, ..d }), 0),
                fin_front(front(Front { tail: Some(0), eyes: Eyes::Closed, ..d }), 0),
            ],
        );
        frames.insert(
            Anim::Talk,
            vec![
                fin_front(front(Front { mouth: Mouth::Smile, ..d }), 0),
                fin_front(front(Front { mouth: Mouth::Open, ..d }), 0),
                fin_front(front(Front { mouth: Mouth::Open, eyes: Eyes::Happy, tail: Some(1), ..d }), 0),
            ],
        );
        let asleep = front(Front { eyes: Eyes::Closed, mouth: Mouth::Small, tail: Some(1), ..d });
        frames.insert(
            Anim::Sleep,
            vec![fin_front(nod(&asleep, 22, 1), 1), fin_front(nod(&asleep, 22, 2), 2), fin_front(nod(&asleep, 22, 2), 2), fin_front(nod(&asleep, 22, 1), 1)],
        );
        let dangling = front(Front { eyes: Eyes::Wide, mouth: Mouth::Open, tail: None, ..d });
        frames.insert(Anim::Dragged, vec![fin_front(stretch(&dangling, -1), -3), fin_front(stretch(&dangling, 1), -3)]);
        frames.insert(Anim::PawTap, vec![fin_front(front(Front { paws: 1, eyes: Eyes::Happy, ..d }), 0), fin_front(front(Front { paws: 2, mouth: Mouth::Open, ..d }), 0)]);
        frames.insert(
            Anim::Read,
            vec![fin_front(front(Front { book: Some(false), eyes: Eyes::Closed, mouth: Mouth::Small, ..d }), 0), fin_front(front(Front { book: Some(true), eyes: Eyes::Closed, mouth: Mouth::Small, ..d }), 0)],
        );
        frames.insert(Anim::Shrug, vec![fin_front(front(Front { paws: 3, eyes: Eyes::Wince, mouth: Mouth::Small, ..d }), 0), fin_front(front(Front { paws: 3, eyes: Eyes::Closed, mouth: Mouth::Small, ..d }), 0)]);
        frames.insert(Anim::Walk, (0..6).map(|i| fin_side(side(walk(i, false)))).collect());
        frames.insert(Anim::Carry, (0..6).map(|i| fin_side(side(walk(i, true)))).collect());
        frames.insert(Anim::Pounce, (0..5).map(|i| fin_side(side(pounce(i)))).collect());
        Sheet { frames }
    }

    pub fn frames(&self, a: Anim) -> &[Frame] {
        &self.frames[&a]
    }

    pub fn frame(&self, a: Anim, i: usize) -> &Frame {
        let v = &self.frames[&a];
        &v[i % v.len()]
    }

    #[allow(dead_code)]
    pub fn total_frames(&self) -> usize {
        self.frames.values().map(|v| v.len()).sum()
    }
}

// ---------------- small props drawn beside the cat ----------------

/// A 9×12 hourglass; `level` 0..1 is how much sand has fallen.
pub fn hourglass(level: f32, tick: bool) -> Frame {
    let mut g = Grid::new();
    let wood = M::Prop(rgb(150, 98, 60));
    let glass = M::Prop(rgb(206, 240, 255));
    let sand = M::Prop(rgb(255, 211, 77));
    g.rect(1, 1, 7, 1, wood);
    g.rect(1, 10, 7, 1, wood);
    for (y, w) in [(2, 5), (3, 5), (4, 3), (5, 1), (6, 1), (7, 3), (8, 5), (9, 5)] {
        g.rect(4 - w / 2, y, w, 1, glass);
    }
    let top = ((1.0 - level) * 3.0).round() as i32;
    for (i, (y, w)) in [(4, 3), (3, 5), (2, 5)].iter().enumerate() {
        if (i as i32) < top {
            g.rect(4 - w / 2, *y, *w, 1, sand);
        }
    }
    let bottom = (level * 3.0).round() as i32;
    for (i, (y, w)) in [(9, 5), (8, 5), (7, 3)].iter().enumerate() {
        if (i as i32) < bottom {
            g.rect(4 - w / 2, *y, *w, 1, sand);
        }
    }
    if tick && level < 1.0 {
        g.set(4, 6, sand);
    }
    let f = g.render();
    let mut out = Frame::new(9, 12);
    for y in 0..12 {
        for x in 0..9 {
            out.set(x, y, f.get(x, y));
        }
    }
    out
}

/// Critters the cat chases: a mouse or a butterfly, two frames each.
pub fn critter(butterfly: bool, frame: usize) -> Frame {
    let mut g = Grid::new();
    if butterfly {
        let wing = M::Prop(rgb(140, 104, 220));
        let wing2 = M::Prop(rgb(255, 211, 77));
        if frame % 2 == 0 {
            g.rect(2, 1, 3, 3, wing);
            g.rect(7, 1, 3, 3, wing);
            g.rect(3, 4, 2, 2, wing2);
            g.rect(7, 4, 2, 2, wing2);
        } else {
            g.rect(4, 1, 1, 4, wing);
            g.rect(7, 1, 1, 4, wing);
        }
        g.rect(5, 1, 2, 5, M::Prop(rgb(37, 29, 74)));
    } else {
        let fur = M::Prop(rgb(167, 155, 214));
        g.ellipse(5.0, 5.0, 3.5, 2.0, fur);
        g.ellipse(9.0, 4.0, 1.8, 1.6, fur);
        g.set(8, 2, M::Prop(NOSE));
        g.set(10, 4, M::Ink);
        g.path(&[(1, 5), (0, 3 + (frame as i32 % 2))], 1, M::Prop(NOSE));
    }
    let f = g.render();
    let mut out = Frame::new(12, 9);
    for y in 0..9 {
        for x in 0..12 {
            out.set(x, y, f.get(x, y));
        }
    }
    out
}

/// The tray / shortcut icon: the idle cat.
pub fn icon_frame(skin: &str) -> Frame {
    Sheet::build(skin, "none").frame(Anim::Idle, 0).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_counts_match_the_prd() {
        let s = Sheet::build("orange", "none");
        assert_eq!(s.frames(Anim::Idle).len(), 4);
        assert_eq!(s.frames(Anim::Walk).len(), 6);
        assert_eq!(s.frames(Anim::Sit).len(), 3);
        assert_eq!(s.frames(Anim::Sleep).len(), 4);
        assert_eq!(s.frames(Anim::Pounce).len(), 5);
        assert_eq!(s.frames(Anim::Carry).len(), 6);
        assert_eq!(s.frames(Anim::Talk).len(), 3);
        assert_eq!(s.frames(Anim::Dragged).len(), 2);
    }

    #[test]
    fn every_skin_and_hat_builds_and_frames_touch_the_ground() {
        for skin in SKINS {
            for h in HATS {
                let s = Sheet::build(skin, h);
                for a in [Anim::Idle, Anim::Walk, Anim::Sit, Anim::Sleep, Anim::Talk] {
                    for f in s.frames(a) {
                        let bottom = (0..S).any(|x| (28..S).any(|y| f.get(x, y) >> 24 != 0));
                        assert!(bottom, "{skin}/{h}/{a:?} floats");
                    }
                }
            }
        }
    }

    #[test]
    fn body_art_is_32_wide() {
        for row in BODY {
            assert!(row.len() >= 32, "{row}");
        }
    }

    #[test]
    fn frames_differ() {
        let s = Sheet::build("orange", "none");
        let w = s.frames(Anim::Walk);
        assert_ne!(w[0].color, w[3].color);
        let i = s.frames(Anim::Idle);
        assert_ne!(i[0].color, i[1].color);
    }
}
