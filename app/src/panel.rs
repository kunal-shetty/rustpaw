//! The pixel-style panels: command bar, confirm dialog and reply panel. Drawing and keyboard
//! handling are platform-free; the window lives in `win::panel`.

use crate::canvas::{text_width, ui, wrap, Canvas, GLYPH_ADV};
use tokio::sync::oneshot;

pub const BAR_CHARS: usize = 44;
pub const PANEL_CHARS: usize = 40;
pub const PANEL_LINES: usize = 14;

pub enum Kind {
    Bar(Bar),
    Confirm(Confirm),
    Reply(Reply),
}

#[derive(Default)]
pub struct Bar {
    pub input: Vec<char>,
    pub cursor: usize,
    /// what was sent, while the cat works on it
    pub submitted: Option<String>,
    pub thinking_secs: f32,
    pub history: Vec<String>,
    pub hist_pos: Option<usize>,
    pub hint: Option<String>,
}

pub struct Confirm {
    pub title: String,
    pub lines: Vec<String>,
    pub yes_selected: bool,
    pub reply: Option<oneshot::Sender<bool>>,
}

pub struct Reply {
    pub lines: Vec<String>,
    pub scroll: usize,
}

impl Reply {
    pub fn new(text: &str) -> Reply {
        Reply { lines: wrap(text, PANEL_CHARS), scroll: 0 }
    }
}

/// What a key press did.
#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    Redraw,
    Close,
    Submit(String),
    Answer(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Back,
    Delete,
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    Tab,
}

impl Bar {
    pub fn text(&self) -> String {
        self.input.iter().collect()
    }

    pub fn insert_str(&mut self, s: &str) {
        for ch in s.chars().filter(|c| !c.is_control()) {
            if self.input.len() >= 300 {
                break;
            }
            self.input.insert(self.cursor, ch);
            self.cursor += 1;
        }
    }

    pub fn key(&mut self, k: Key) -> Action {
        if self.submitted.is_some() {
            return if k == Key::Esc { Action::Close } else { Action::None };
        }
        match k {
            Key::Char(c) => {
                self.insert_str(&c.to_string());
                self.hint = None;
            }
            Key::Back => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.input.remove(self.cursor);
                }
            }
            Key::Delete => {
                if self.cursor < self.input.len() {
                    self.input.remove(self.cursor);
                }
            }
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.input.len()),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.input.len(),
            Key::Up | Key::Down => {
                if self.history.is_empty() {
                    return Action::None;
                }
                let n = self.history.len().min(5);
                let next = match (self.hist_pos, k) {
                    (None, Key::Up) => Some(0),
                    (Some(i), Key::Up) => Some((i + 1).min(n - 1)),
                    (Some(0), Key::Down) | (None, Key::Down) => None,
                    (Some(i), _) => Some(i - 1),
                    (None, _) => None,
                };
                self.hist_pos = next;
                self.input = next.map(|i| self.history[i].chars().collect()).unwrap_or_default();
                self.cursor = self.input.len();
            }
            Key::Tab => {}
            Key::Esc => return Action::Close,
            Key::Enter => {
                let t = self.text().trim().to_string();
                if t.is_empty() {
                    return Action::Close;
                }
                self.submitted = Some(t.clone());
                return Action::Submit(t);
            }
        }
        Action::Redraw
    }
}

impl Confirm {
    pub fn key(&mut self, k: Key) -> Action {
        match k {
            Key::Char('y') | Key::Char('Y') => Action::Answer(true),
            Key::Char('n') | Key::Char('N') | Key::Esc => Action::Answer(false),
            Key::Left | Key::Right | Key::Tab => {
                self.yes_selected = !self.yes_selected;
                Action::Redraw
            }
            Key::Enter => Action::Answer(self.yes_selected),
            _ => Action::None,
        }
    }
}

impl Reply {
    pub fn key(&mut self, k: Key) -> Action {
        let max = self.lines.len().saturating_sub(PANEL_LINES);
        match k {
            Key::Up => {
                self.scroll = self.scroll.saturating_sub(1);
                Action::Redraw
            }
            Key::Down => {
                self.scroll = (self.scroll + 1).min(max);
                Action::Redraw
            }
            Key::Esc | Key::Enter | Key::Char(' ') => Action::Close,
            _ => Action::None,
        }
    }
}

impl Kind {
    pub fn key(&mut self, k: Key) -> Action {
        match self {
            Kind::Bar(b) => b.key(k),
            Kind::Confirm(c) => c.key(k),
            Kind::Reply(r) => r.key(k),
        }
    }
}

/// A clickable region: (x, y, w, h, answer).
pub type Button = (i32, i32, i32, i32, bool);

fn line_h(ts: i32) -> i32 {
    11 * ts
}

/// Size of the panel in physical pixels.
pub fn size(kind: &Kind, ts: i32) -> (i32, i32) {
    let u = ts.max(2);
    let pad = 8 * ts;
    match kind {
        Kind::Bar(_) => (BAR_CHARS as i32 * GLYPH_ADV * ts + pad * 2 + 18 * ts, 8 * ts + pad * 2 + 12 * ts + u),
        Kind::Confirm(c) => {
            let w = c.lines.iter().chain(std::iter::once(&c.title)).map(|l| l.chars().count()).max().unwrap_or(20).clamp(26, PANEL_CHARS) as i32;
            let rows = c.lines.len() as i32 + 1;
            (w * GLYPH_ADV * ts + pad * 2, rows * line_h(ts) + pad * 3 + 16 * ts + 4 * ts)
        }
        Kind::Reply(r) => {
            let w = r.lines.iter().map(|l| l.chars().count()).max().unwrap_or(20).clamp(24, PANEL_CHARS) as i32;
            let rows = r.lines.len().min(PANEL_LINES) as i32;
            (w * GLYPH_ADV * ts + pad * 2 + 4 * ts, rows * line_h(ts) + pad * 2 + 14 * ts)
        }
    }
}

/// Draw the panel; returns clickable buttons (confirm dialog only).
pub fn draw(c: &mut Canvas, kind: &Kind, ts: i32, t: f32) -> Vec<Button> {
    let (w, h) = size(kind, ts);
    let u = ts.max(2);
    // room for the drop shadow
    c.resize(w + u, h + u);
    c.clear();
    let pad = 8 * ts;
    let mut buttons = Vec::new();
    match kind {
        Kind::Bar(b) => {
            c.pixel_box(0, 0, w, h, u, ui::PAPER, ui::INK);
            // accent strip
            c.fill(u, h - u - 2 * ts, w - 2 * u, 2 * ts, ui::ACCENT);
            let y = pad;
            let mut x = pad;
            // paw prompt
            x = c.text(x, y, ">", ts, ui::ACCENT_DARK) + ts * 2;
            let input_x = x;
            match &b.submitted {
                Some(s) => {
                    let shown: String = s.chars().take(BAR_CHARS - 4).collect();
                    c.text(input_x, y, &shown, ts, ui::MUTED);
                    if b.thinking_secs > 4.0 {
                        draw_spinner(c, w - pad - 8 * ts, y, ts, t);
                    }
                }
                None => {
                    let visible = BAR_CHARS - 3;
                    let start = b.cursor.saturating_sub(visible);
                    let shown: String = b.input.iter().skip(start).take(visible).collect();
                    if b.input.is_empty() {
                        let hint = b.hint.as_deref().unwrap_or("Ask Rusty... (find my resume)");
                        c.text(input_x, y, hint, ts, ui::MUTED);
                    } else {
                        c.text(input_x, y, &shown, ts, ui::INK);
                    }
                    if (t * 2.0) as i32 % 2 == 0 {
                        let cx = input_x + (b.cursor - start) as i32 * GLYPH_ADV * ts;
                        c.fill(cx, y - ts, ts.max(2), 10 * ts, ui::ACCENT_DARK);
                    }
                }
            }
            let foot = "Enter send  Esc close  Up history";
            let fs = (ts / 2).max(1);
            c.text(w - pad - text_width(foot, fs), h - u - 2 * ts - 10 * fs, foot, fs, ui::MUTED);
        }
        Kind::Confirm(cf) => {
            c.pixel_box(0, 0, w, h, u, ui::PAPER, ui::INK);
            c.fill(u, u, w - 2 * u, line_h(ts) + pad / 2, ui::ACCENT);
            c.text(pad, pad / 2 + ts, &cf.title, ts, 0xFFFFFFFF);
            let mut y = pad + line_h(ts) + ts;
            for l in &cf.lines {
                let col = if l.starts_with('+') { ui::OK } else { ui::INK };
                let shown: String = l.chars().take(PANEL_CHARS).collect();
                c.text(pad, y, &shown, ts, col);
                y += line_h(ts);
            }
            // buttons
            let bw = 9 * GLYPH_ADV * ts;
            let bh = 14 * ts;
            let by = h - pad - bh;
            let yes_x = w - pad - bw * 2 - 4 * ts;
            let no_x = w - pad - bw;
            for (bx, label, yes) in [(yes_x, "[Y] Yes", true), (no_x, "[N] No", false)] {
                let selected = cf.yes_selected == yes;
                let fill = if selected { if yes { ui::OK } else { ui::NO } } else { ui::PAPER_DIM };
                let ink = if selected { 0xFFFFFFFF } else { ui::INK };
                c.pixel_box(bx, by, bw, bh, u, fill, ui::INK);
                c.text(bx + (bw - text_width(label, ts)) / 2, by + (bh - 8 * ts) / 2, label, ts, ink);
                buttons.push((bx, by, bw, bh, yes));
            }
        }
        Kind::Reply(r) => {
            c.pixel_box(0, 0, w, h, u, ui::PAPER, ui::INK);
            let mut y = pad;
            for l in r.lines.iter().skip(r.scroll).take(PANEL_LINES) {
                c.text(pad, y, l, ts, ui::INK);
                y += line_h(ts);
            }
            let more = r.lines.len() > PANEL_LINES;
            let fs = (ts / 2).max(1);
            let foot = if more { "Up/Down scroll  Esc close" } else { "Esc or click to close" };
            c.text(w - pad - text_width(foot, fs), h - pad / 2 - 8 * fs, foot, fs, ui::MUTED);
        }
    }
    buttons
}

fn draw_spinner(c: &mut Canvas, x: i32, y: i32, ts: i32, t: f32) {
    let k = (t * 10.0) as i32;
    let pts = [(1, 0), (2, 1), (2, 2), (1, 3), (0, 3), (-1, 2), (-1, 1), (0, 0)];
    for (i, (px, py)) in pts.iter().enumerate() {
        let age = (k - i as i32).rem_euclid(8);
        let a = 255 - age * 28;
        c.fill(x + px * 2 * ts, y + py * 2 * ts, 2 * ts, 2 * ts, ((a.max(40) as u32) << 24) | (ui::ACCENT & 0xFFFFFF));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_history_and_submit() {
        let mut b = Bar { history: vec!["open spotify".into(), "find my resume".into()], ..Default::default() };
        for ch in "hi".chars() {
            b.key(Key::Char(ch));
        }
        b.key(Key::Left);
        b.key(Key::Char('!'));
        assert_eq!(b.text(), "h!i");
        b.key(Key::Up);
        assert_eq!(b.text(), "open spotify");
        b.key(Key::Up);
        assert_eq!(b.text(), "find my resume");
        b.key(Key::Down);
        assert_eq!(b.text(), "open spotify");
        assert_eq!(b.key(Key::Enter), Action::Submit("open spotify".into()));
        // ignores typing while the cat works
        assert_eq!(b.key(Key::Char('x')), Action::None);
    }

    #[test]
    fn confirm_keys() {
        let mut c = Confirm { title: "Move?".into(), lines: vec![], yes_selected: false, reply: None };
        assert_eq!(c.key(Key::Enter), Action::Answer(false));
        c.key(Key::Left);
        assert_eq!(c.key(Key::Enter), Action::Answer(true));
        assert_eq!(c.key(Key::Char('n')), Action::Answer(false));
    }

    #[test]
    fn draws_every_kind() {
        let mut c = Canvas::new(1, 1);
        draw(&mut c, &Kind::Bar(Bar::default()), 2, 0.0);
        assert!(c.w > 300);
        let btns = draw(&mut c, &Kind::Confirm(Confirm { title: "Move 3 items?".into(), lines: vec!["> a.png".into()], yes_selected: false, reply: None }), 2, 0.0);
        assert_eq!(btns.len(), 2);
        draw(&mut c, &Kind::Reply(Reply::new(&"word ".repeat(200))), 2, 0.0);
    }
}
