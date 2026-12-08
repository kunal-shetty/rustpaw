//! The UI thread: owns the cat, its window, the panels and the tray, and talks to the brain
//! over channels. It never waits on the network.

mod onboard;

use crate::canvas::Canvas;
use crate::cat::{At, Cat, Out, Sound, World};
use crate::panel::{self, Action, Bar, BarMode, Button, Choice, Confirm, Key, Kind, Reply};
use crate::updater::Found;
use crate::render::{self, Bubble, Layout, Timers};
use crate::sprites::{self, Anim, Sheet};
use crate::win::{self, Layered, MenuItem, Tray, WinEvent};
use brain::{Config, Mood, Request, UiCommand, UiEvent};
use fx::{EffectKind, Frame, Fx};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{mpsc::UnboundedSender, oneshot};

/// Timers use the wall clock, so they still fire on time after the PC sleeps.
struct Timer {
    ends: SystemTime,
    total: f32,
    message: String,
}

/// What an open choice panel is for.
enum ChoiceFor {
    /// The brain's clarifying question; the options are sent back as text.
    Ask(Vec<String>),
    /// A step of the first-run introduction.
    Onboard(onboard::Step),
}

struct Drag {
    start: (i32, i32),
    offset: (f32, f32),
    moved: bool,
}

struct PanelWin {
    win: Layered,
    kind: Kind,
    pos: (i32, i32),
    buttons: Vec<Button>,
    close_at: Option<f32>,
}

#[derive(PartialEq, Clone)]
struct Sig {
    anim: (Anim, usize),
    facing: bool,
    bubble: u64,
    /// The part of the window on screen, so the bubble stays readable at a screen edge.
    bubble_bounds: (i32, i32),
    timer: i32,
    critter: Option<(i32, i32, usize)>,
    layout: Layout,
    ground: bool,
}

pub struct App {
    cfg: Config,
    store: Arc<brain::store::Store>,
    req: UnboundedSender<Request>,
    rx: Receiver<UiEvent>,
    overlay: Layered,
    tray: Tray,
    panel: Option<PanelWin>,
    confirms: VecDeque<(String, Vec<String>, oneshot::Sender<bool>)>,
    cat: Cat,
    sheet: Sheet,
    fx: Fx,
    layout: Layout,
    canvas: Canvas,
    lf: Frame,
    pcanvas: Canvas,
    bubble: Option<(Bubble, f32, u64)>,
    bubble_seq: u64,
    timers: Vec<Timer>,
    thinking_since: Option<Instant>,
    last: Instant,
    clock: f32,
    last_sig: Option<Sig>,
    last_pos: (i32, i32),
    cursor_prev: (i32, i32),
    cursor_speed: f32,
    next_poll: f32,
    drag: Option<Drag>,
    perch_hwnd: Option<windows::Win32::Foundation::HWND>,
    perch_check: f32,
    fx_active: bool,
    next_raise: f32,
    snowing: bool,
    quit: bool,
    /// The session is locked: no drawing, no cursor polling.
    locked: bool,
    waker: win::Waker,
    /// The brain is waiting for an answer to a question.
    pending_ask: Option<oneshot::Sender<Option<String>>>,
    choice_for: Option<ChoiceFor>,
    onboarding: Option<onboard::Onboarding>,
    update_tx: Sender<Found>,
    update_rx: Receiver<Found>,
    /// A verified update waiting for a quiet moment.
    pending_update: Option<Box<cargo_packager_updater::Update>>,
    update_manual: bool,
    next_update_check: f32,
    next_ram_log: f32,
    /// When the night-time fireflies stop (None: not this nap yet).
    fireflies_until: Option<f32>,
    /// Recent pets (app clock), for the purring song.
    pets: Vec<f32>,
}

fn month() -> u32 {
    use chrono::Datelike;
    chrono::Local::now().month()
}

/// The weather that falls while Rusty is calm, by month.
fn seasonal_weather(month: u32) -> Option<EffectKind> {
    match month {
        10 | 11 => Some(EffectKind::Leaves),
        12 => Some(EffectKind::Snow),
        _ => None,
    }
}

fn is_night() -> bool {
    use chrono::Timelike;
    let h = chrono::Local::now().hour();
    !(6..20).contains(&h)
}

impl App {
    pub fn new(cfg: Config, store: Arc<brain::store::Store>, req: UnboundedSender<Request>, rx: Receiver<UiEvent>, overlay: Layered, waker: win::Waker, restarted: bool) -> App {
        let (cx, cy) = win::cursor_pos();
        let mon = win::monitor_at(cx, cy);
        let scale = (cfg.cat.size.clamp(2, 5) as f32 * mon.dpi_scale).round() as i32;
        let layout = Layout::new(scale, mon.dpi_scale);
        // start near the right of the taskbar
        let start_x = (mon.work.right - 220 * mon.dpi_scale as i32) as f32;
        let cat = Cat::new(start_x, mon.work.bottom as f32, std::process::id());
        let sheet = Sheet::build(&cfg.cat.skin, &cfg.cat.hat);
        let icon = sprites::icon_frame(&cfg.cat.skin);
        let hicon = win::make_icon(&icon.color, icon.w, icon.h).unwrap_or_default();
        let tray = Tray::add(overlay.hwnd, hicon, "Rustpaw: Rusty the cat");
        let now = Instant::now();
        let (update_tx, update_rx) = std::sync::mpsc::channel();
        let mut app = App {
            cfg,
            store,
            req,
            rx,
            overlay,
            tray,
            panel: None,
            confirms: VecDeque::new(),
            cat,
            sheet,
            fx: Fx::new(),
            layout,
            canvas: Canvas::new(1, 1),
            lf: Frame::new(1, 1),
            pcanvas: Canvas::new(1, 1),
            bubble: None,
            bubble_seq: 0,
            timers: Vec::new(),
            thinking_since: None,
            last: now,
            clock: 0.0,
            last_sig: None,
            last_pos: (i32::MIN, i32::MIN),
            cursor_prev: (cx, cy),
            cursor_speed: 0.0,
            next_poll: 0.0,
            drag: None,
            perch_hwnd: None,
            perch_check: 0.0,
            fx_active: false,
            next_raise: 5.0,
            snowing: false,
            quit: false,
            locked: false,
            waker,
            pending_ask: None,
            choice_for: None,
            onboarding: None,
            update_tx,
            update_rx,
            pending_update: None,
            update_manual: false,
            // first update check a minute after start, then daily
            next_update_check: 60.0,
            next_ram_log: 30.0,
            fireflies_until: None,
            pets: Vec::new(),
        };
        let hk = app.cfg.hotkey.clone();
        if !win::register_hotkey(app.overlay.hwnd, &hk) {
            // Ctrl+Space is often taken by input methods: fall back
            if win::register_hotkey(app.overlay.hwnd, "Ctrl+Shift+Space") {
                app.say(&format!("{hk} is taken, so use Ctrl+Shift+Space to talk to me."), 6.0);
            } else {
                app.say("I couldn't get a hotkey. Click the tray icon to talk to me.", 6.0);
            }
        } else if restarted {
            app.say("Oops, I tripped. I'm back!", 4.0);
        } else if app.store.meta("onboarded").is_some() {
            app.say("Meow! I'm here.", 2.5);
        }
        app.overlay.show(false);
        if app.store.meta("onboarded").is_none() && !restarted {
            app.start_onboarding();
        } else {
            app.spawn_fx(EffectKind::Poof, At::Center);
        }
        app
    }

    pub fn run(mut self) {
        loop {
            let timeout = self.timeout_ms();
            if !win::pump(timeout) {
                break;
            }
            for e in win::take_events() {
                self.on_win(e);
            }
            while let Ok(ev) = self.rx.try_recv() {
                self.on_brain(ev);
            }
            if self.quit {
                break;
            }
            self.tick();
        }
        // dismiss
        self.close_panel();
    }

    fn timeout_ms(&self) -> u32 {
        if self.locked {
            return 1000; // only timers matter while the screen is locked
        }
        let mut next: f32 = 1.0 / 30.0; // the 30 Hz cursor check
        if self.drag.is_some() {
            next = 1.0 / 60.0;
        }
        if let Some(f) = self.cat.next_frame_in() {
            next = next.min(f);
        }
        if self.fx_active {
            next = next.min(1.0 / self.fx.fps().max(1.0));
        }
        (next * 1000.0).clamp(1.0, 1000.0) as u32
    }

    // ---------------- helpers ----------------

    fn sounds_on(&self) -> bool {
        self.cfg.sounds && !self.cfg.is_quiet_now()
    }

    fn spawn_fx(&mut self, k: EffectKind, at: At) {
        let (x, y) = self.layout.anchor(at, self.cat.facing_left, (self.cat.x, self.cat.y));
        self.fx.spawn(k, x, y, self.layout.lw, self.layout.lh);
        self.fx_active = true;
        // effect sounds
        let sound = match k {
            EffectKind::Glint | EffectKind::PickupPop | EffectKind::CoinSpin => Some(Sound::Ding),
            EffectKind::Poof | EffectKind::PortalSwirl => Some(Sound::Whoosh),
            _ => None,
        };
        if let Some(snd) = sound {
            if self.sounds_on() {
                crate::sound::play(snd);
            }
        }
    }

    /// Show streamed text in the bubble: the whole of it if it fits, else its tail.
    fn say_partial(&mut self, text: &str) {
        let max = Bubble::max_chars(&self.layout) * 2 - 4;
        let n = text.chars().count();
        let shown = if n > max { format!("...{}", text.chars().skip(n - max + 3).collect::<String>()) } else { text.to_string() };
        if let Some(b) = Bubble::fit(&shown, &self.layout) {
            self.bubble_seq += 1;
            self.bubble = Some((b, self.clock + 30.0, self.bubble_seq));
            self.cat.say_for(1.0);
        }
    }

    /// Put the cat back on a screen if its monitor went away.
    fn ensure_on_screen(&mut self) {
        if win::on_some_monitor(self.cat.x as i32, (self.cat.y - 8.0) as i32) {
            return;
        }
        let mon = win::primary_monitor();
        let x = (mon.work.right - 220 * mon.dpi_scale as i32) as f32;
        brain::log(&format!("cat was off screen at {:.0},{:.0}; moving it to {x:.0}", self.cat.x, self.cat.y));
        self.perch_hwnd = None;
        self.cat.teleport(x, mon.work.bottom as f32);
        self.relayout();
        self.last_sig = None;
        self.spawn_fx(EffectKind::Poof, At::Center);
    }

    fn say(&mut self, text: &str, secs: f32) {
        match Bubble::fit(text, &self.layout) {
            Some(b) => {
                self.bubble_seq += 1;
                self.bubble = Some((b, self.clock + secs, self.bubble_seq));
                self.cat.say_for(secs.min(3.0));
            }
            None => self.show_reply_panel(text),
        }
    }

    fn handle_cat_out(&mut self) {
        let outs: Vec<Out> = std::mem::take(&mut self.cat.out);
        for o in outs {
            match o {
                Out::Fx(k, at) => self.spawn_fx(k, at),
                Out::StopFx(k) => self.fx.stop(k),
                Out::Sound(s) => {
                    if self.sounds_on() {
                        crate::sound::play(s);
                    }
                }
            }
        }
    }

    fn world(&self) -> World {
        let mon = win::monitor_at(self.cat.x as i32, (self.cat.y - 8.0) as i32);
        let (vl, _, vr, _) = win::virtual_screen();
        World {
            ground: mon.work.bottom as f32,
            left: vl as f32,
            right: vr as f32,
            cursor: (self.cursor_prev.0 as f32, self.cursor_prev.1 as f32),
            cursor_speed: self.cursor_speed,
            // no napping mid-introduction or while a panel waits for the user
            idle_input_secs: if self.onboarding.is_some() || self.panel.is_some() { 0.0 } else { win::idle_secs() },
            quiet: self.cfg.is_quiet_now(),
            chase_cursor: self.cfg.cat.chase_cursor,
            wander: self.cfg.cat.wander,
            sleep_after_secs: self.cfg.cat.sleep_after_minutes.max(1) as f32 * 60.0,
            scale: self.layout.scale as f32,
        }
    }

    fn relayout(&mut self) {
        let mon = win::monitor_at(self.cat.x as i32, (self.cat.y - 8.0) as i32);
        let scale = (self.cfg.cat.size.clamp(2, 5) as f32 * mon.dpi_scale).round() as i32;
        let l = Layout::new(scale, mon.dpi_scale);
        if l != self.layout {
            self.layout = l;
            self.fx.stop_all();
            self.last_sig = None;
            if let Some((b, until, _)) = self.bubble.take() {
                let text = b.lines.join(" ");
                self.say(&text, (until - self.clock).max(1.0));
            }
        }
    }

    /// Is the cursor over a visible pixel of the cat (with a small margin)?
    fn cursor_over_cat(&self, cx: i32, cy: i32) -> bool {
        let (wx, wy) = self.layout.window_pos(self.cat.x, self.cat.y);
        let s = self.layout.scale;
        let (lx, ly) = ((cx - wx) as f32 / s as f32, (cy - wy) as f32 / s as f32);
        let (ox, oy) = self.layout.cat_origin();
        let (a, i) = self.cat.anim();
        let f = self.sheet.frame(a, i);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let mut sx = lx.floor() as i32 - ox + dx;
                let sy = ly.floor() as i32 - oy + dy;
                if self.cat.facing_left {
                    sx = f.w - 1 - sx;
                }
                if f.get(sx, sy) >> 24 != 0 {
                    return true;
                }
            }
        }
        false
    }

    // ---------------- per-frame work ----------------

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.clock += dt;

        if self.clock > self.next_ram_log {
            self.next_ram_log = self.clock + 600.0;
            if let Some(mb) = brain::os::process_ram_mb() {
                brain::log(&format!("ram {mb:.1} MB, fx {}, timers {}", self.fx_active, self.timers.len()));
            }
        }
        self.update_tick();
        if self.locked {
            self.fire_timers();
            return;
        }
        if self.onboarding.is_some() {
            self.onboard_tick();
        }

        // 30 Hz cursor check: speed, hit-testing, dragging
        if self.clock >= self.next_poll || self.drag.is_some() {
            let poll_dt = (self.clock - self.next_poll + 1.0 / 30.0).max(1e-3);
            self.next_poll = self.clock + 1.0 / 30.0;
            let (cx, cy) = win::cursor_pos();
            let d = (((cx - self.cursor_prev.0).pow(2) + (cy - self.cursor_prev.1).pow(2)) as f32).sqrt();
            let inst = d / poll_dt.max(1.0 / 60.0);
            self.cursor_speed = self.cursor_speed * 0.5 + inst * 0.5;
            self.cursor_prev = (cx, cy);
            if let Some(drag) = &mut self.drag {
                if !win::mouse_down() {
                    // the button went up outside our window
                    let moved = drag.moved;
                    self.drag = None;
                    unsafe {
                        let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                    }
                    if moved {
                        self.cat.drop();
                    }
                } else {
                    if !drag.moved && ((cx - drag.start.0).abs() > 5 || (cy - drag.start.1).abs() > 5) {
                        drag.moved = true;
                        self.perch_hwnd = None;
                        self.cat.start_drag();
                    }
                    if drag.moved {
                        let (ox, oy) = drag.offset;
                        self.cat.drag_to(cx as f32 + ox, cy as f32 + oy);
                    }
                }
            }
            let over = self.drag.is_some() || self.cursor_over_cat(cx, cy);
            self.overlay.set_click_through(!over);
        }

        let w = self.world();
        self.cat.update(dt, &w);
        self.handle_cat_out();

        // perching on title bars
        if self.cat.perch_request {
            self.cat.perch_request = false;
            if self.cfg.cat.perch_on_windows {
                let mon = win::monitor_at(self.cat.x as i32, (self.cat.y - 8.0) as i32);
                let own: Vec<_> = std::iter::once(self.overlay.hwnd).chain(self.panel.as_ref().map(|p| p.win.hwnd)).collect();
                if let Some((h, r)) = win::perch_candidate(&own, mon.work) {
                    let x = (self.cat.x as i32).clamp(r.left + 40, r.right - 40) as f32;
                    self.cat.hop_to(x, r.top as f32);
                    self.perch_hwnd = Some(h);
                    self.perch_check = self.clock + 0.6;
                }
            }
        }
        if let Some(h) = self.perch_hwnd {
            if self.clock > self.perch_check {
                self.perch_check = self.clock + 0.4;
                let still = win::window_frame(h).map(|r| self.cat.perch.map(|py| (r.top as f32 - py).abs() < 3.0 && self.cat.x >= r.left as f32 && self.cat.x <= r.right as f32).unwrap_or(false)).unwrap_or(false);
                if !still || self.cat.perch.is_none() {
                    self.perch_hwnd = None;
                    self.cat.unperch();
                }
            }
        }

        self.fire_timers();

        // bubble expiry
        if let Some((_, until, _)) = &self.bubble {
            if self.clock > *until {
                self.bubble = None;
            }
        }

        // seasonal weather while the cat is calm: leaves in autumn, snow in December
        let calm = !self.cat.busy() && !self.cat.thinking && !(self.cat.is_asleep() && self.cat.next_frame_in().is_none());
        let weather = seasonal_weather(month());
        let want_weather = self.cfg.seasonal && weather.is_some() && calm && !self.cfg.is_quiet_now();
        if want_weather != self.snowing {
            self.snowing = want_weather;
            if let Some(k) = weather {
                if want_weather {
                    self.fx.spawn(k, 0.0, 0.0, self.layout.lw, self.layout.lh);
                } else {
                    self.fx.stop(k);
                }
            }
        }

        // fireflies for the first minute of a nap after dark
        if self.cat.is_asleep() {
            if self.fireflies_until.is_none() && is_night() && !self.locked {
                self.fireflies_until = Some(self.clock + 60.0);
                self.spawn_fx(EffectKind::Fireflies, At::Head);
            } else if self.fireflies_until.is_some_and(|u| self.clock > u) && self.fx.running(EffectKind::Fireflies) {
                self.fx.stop(EffectKind::Fireflies);
            }
        } else if self.fireflies_until.take().is_some() {
            self.fx.stop(EffectKind::Fireflies);
        }

        if self.fx.is_active() {
            self.fx.update(dt);
        }
        let was_active = self.fx_active;
        self.fx_active = self.fx.is_active();

        // the command bar: close after submit, spinner, caret
        let mut close_panel = false;
        let mut redraw_panel = false;
        if let Some(p) = &mut self.panel {
            if let Kind::Bar(b) = &mut p.kind {
                if b.submitted.is_some() {
                    b.thinking_secs = self.thinking_since.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
                    redraw_panel = b.thinking_secs > 4.0;
                    if let Some(at) = p.close_at {
                        if self.clock > at && self.thinking_since.is_none() {
                            close_panel = true;
                        }
                    }
                } else {
                    // caret blink
                    redraw_panel = ((self.clock * 2.0) as i32) != (((self.clock - dt) * 2.0) as i32);
                }
            }
        }
        if close_panel {
            self.close_panel();
        } else if redraw_panel {
            self.draw_panel();
        }

        if self.clock > self.next_raise {
            self.next_raise = self.clock + 5.0;
            self.overlay.raise();
            self.relayout();
        }

        self.render(was_active);
    }

    fn fire_timers(&mut self) {
        let nowi = SystemTime::now();
        let mut fired = Vec::new();
        self.timers.retain(|t| {
            if nowi >= t.ends {
                fired.push(t.message.clone());
                false
            } else {
                true
            }
        });
        for msg in fired {
            self.cat.wake();
            self.spawn_fx(EffectKind::Exclaim, At::Head);
            self.spawn_fx(EffectKind::Hearts, At::Head);
            if self.cfg.sounds {
                // timers ring even in quiet hours: the user asked for them
                crate::sound::play(Sound::Chime);
                crate::sound::play(Sound::Meow);
            }
            self.say(&format!("Meow! {msg}"), 8.0);
        }
    }

    // ---------------- updates ----------------

    fn check_updates(&mut self, manual: bool) {
        self.update_manual = manual;
        let waker = self.waker;
        crate::updater::check_in_background(self.cfg.updates.channel.clone(), self.update_tx.clone(), move || waker.wake());
    }

    fn update_tick(&mut self) {
        if self.clock > self.next_update_check {
            self.next_update_check = self.clock + 24.0 * 3600.0;
            if self.cfg.updates.auto_update && crate::updater::pubkey().is_some() {
                self.check_updates(false);
            }
        }
        while let Ok(found) = self.update_rx.try_recv() {
            match found {
                Found::Update(u) => {
                    let v = u.version.clone();
                    if self.update_manual || !self.cfg.updates.auto_update {
                        self.say(&format!("Version {v} is out! Installing it now; I'll be right back."), 5.0);
                        self.pending_update = Some(u);
                        self.install_update_now();
                    } else {
                        brain::log(&format!("update {v} ready; installing at the next quiet moment"));
                        self.pending_update = Some(u);
                    }
                }
                Found::UpToDate if self.update_manual => self.say(&format!("I'm up to date (v{}).", env!("CARGO_PKG_VERSION")), 4.0),
                Found::Unavailable(e) if self.update_manual => self.say(&format!("No update: {e}."), 5.0),
                _ => {}
            }
            self.update_manual = false;
        }
        // auto-install when nobody is using the PC or the cat
        if self.pending_update.is_some() && win::idle_secs() > 180.0 && !self.cat.busy() && self.panel.is_none() && self.timers.is_empty() && self.thinking_since.is_none() {
            self.install_update_now();
        }
    }

    fn install_update_now(&mut self) {
        let Some(u) = self.pending_update.take() else { return };
        brain::log(&format!("installing update {}", u.version));
        crate::session_end();
        let _ = std::thread::Builder::new().name("update-install".into()).spawn(move || {
            // on success the installer takes over and this process exits
            if let Err(e) = crate::updater::install(&u) {
                brain::log(&format!("update failed: {e}"));
            }
        });
    }

    fn render(&mut self, fx_was_active: bool) {
        let timers = self.timer_view();
        let pos = self.layout.window_pos(self.cat.x, self.cat.y);
        let mut bubble_bounds = (0, 0);
        if let Some(b) = self.bubble.as_mut() {
            let mon = win::monitor_at(self.cat.x as i32, (self.cat.y - 8.0) as i32);
            let pw = self.layout.lw * self.layout.scale;
            bubble_bounds = ((mon.work.left - pos.0).clamp(0, pw), (mon.work.right - pos.0).clamp(0, pw));
            b.0.bounds = bubble_bounds;
        }
        let sig = Sig {
            anim: self.cat.anim(),
            facing: self.cat.facing_left,
            bubble: self.bubble.as_ref().map(|b| b.2).unwrap_or(0),
            bubble_bounds,
            timer: timers.soonest.map(|l| (l * 30.0) as i32).unwrap_or(-1) + timers.count as i32 * 100,
            critter: self.cat.critter.map(|c| (c.x as i32, c.y as i32, (c.t * 8.0) as usize)),
            layout: self.layout,
            ground: self.cat.perch.is_none() && !matches!(self.cat.state, crate::cat::State::Hop { .. } | crate::cat::State::Fall { .. } | crate::cat::State::Dragged),
        };
        let content_changed = self.fx_active || fx_was_active || self.last_sig.as_ref() != Some(&sig);
        if content_changed {
            render::draw(
                &mut self.canvas,
                &mut self.lf,
                &self.layout,
                &self.cat,
                sig.anim,
                &self.sheet,
                &self.fx,
                self.bubble.as_ref().map(|b| &b.0),
                &timers,
                (self.clock * 2.0) as i32 % 2 == 0,
                sig.ground,
            );
            if let Err(e) = self.overlay.present(&self.canvas, pos.0, pos.1) {
                brain::log(&format!("present failed: {e}"));
            }
            self.last_sig = Some(sig);
            self.last_pos = pos;
        } else if pos != self.last_pos {
            self.overlay.move_to(pos.0, pos.1);
            self.last_pos = pos;
        }
    }

    fn timer_view(&self) -> Timers {
        let soonest = self.timers.iter().min_by_key(|t| t.ends).map(|t| {
            let left = t.ends.duration_since(SystemTime::now()).unwrap_or_default().as_secs_f32();
            (1.0 - left / t.total.max(1.0)).clamp(0.0, 1.0)
        });
        Timers { soonest, count: self.timers.len() }
    }

    // ---------------- windows events ----------------

    fn on_win(&mut self, e: WinEvent) {
        match e {
            WinEvent::Hotkey | WinEvent::Summon => self.open_bar(),
            WinEvent::Wake => {}
            WinEvent::TrayClick { right } => {
                if right {
                    self.menu();
                } else {
                    self.open_bar();
                }
            }
            WinEvent::CatDown => {
                let (cx, cy) = win::cursor_pos();
                self.drag = Some(Drag { start: (cx, cy), offset: (self.cat.x - cx as f32, self.cat.y - cy as f32), moved: false });
                unsafe {
                    windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(self.overlay.hwnd);
                }
            }
            WinEvent::CatUp => {
                if let Some(d) = self.drag.take() {
                    unsafe {
                        let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                    }
                    if d.moved {
                        self.cat.drop();
                    } else {
                        self.pet();
                    }
                }
            }
            WinEvent::CatDouble => self.open_bar(),
            WinEvent::CatRight => self.menu(),
            WinEvent::PanelKey(k) => self.panel_key(k),
            WinEvent::PanelPaste => {
                let hwnd = self.panel.as_ref().map(|p| p.win.hwnd);
                if let (Some(h), Some(p)) = (hwnd, self.panel.as_mut()) {
                    if let (Kind::Bar(b), Some(text)) = (&mut p.kind, win::clipboard_text(h)) {
                        b.insert_str(&text.replace(['\r', '\n'], " "));
                    }
                }
                self.draw_panel();
            }
            WinEvent::PanelClick { x, y } => self.panel_click(x, y),
            WinEvent::PanelInactive => {
                // questions and the intro stay open until answered
                let close = matches!(self.panel.as_ref().map(|p| &p.kind), Some(Kind::Bar(b)) if b.submitted.is_none() && b.mode == BarMode::Command) || matches!(self.panel.as_ref().map(|p| &p.kind), Some(Kind::Reply(_)));
                if close {
                    self.close_panel();
                }
            }
            WinEvent::TaskbarCreated => self.tray.readd("Rustpaw: Rusty the cat"),
            WinEvent::DisplayChanged => {
                self.relayout();
                self.ensure_on_screen();
                self.last_sig = None;
            }
            WinEvent::Power { resumed } => {
                brain::log(if resumed { "resumed from sleep" } else { "going to sleep" });
                if resumed {
                    self.last = Instant::now();
                    self.relayout();
                    self.ensure_on_screen();
                    self.tray.readd("Rustpaw: Rusty the cat");
                    if !win::register_hotkey(self.overlay.hwnd, &self.cfg.hotkey) {
                        brain::log("hotkey lost after resume");
                    }
                    self.overlay.raise();
                    self.last_sig = None;
                } else {
                    self.cat.sleep_now();
                    self.handle_cat_out();
                }
            }
            WinEvent::Session { locked } => {
                brain::log(if locked { "session locked" } else { "session unlocked" });
                self.locked = locked;
                if locked {
                    self.fx.stop_all();
                    self.snowing = false;
                    self.cat.sleep_now();
                    self.handle_cat_out();
                } else {
                    self.last = Instant::now();
                    self.relayout();
                    self.ensure_on_screen();
                    self.overlay.raise();
                    self.last_sig = None;
                }
            }
            WinEvent::Reload => self.reload(),
            WinEvent::ClearHistory => {
                let _ = self.req.send(Request::ClearHistory);
                self.say("History cleared.", 2.0);
            }
            WinEvent::EndSession => {
                brain::log("Windows is signing out");
                self.quit = true;
            }
        }
    }

    fn pet(&mut self) {
        self.cat.pet();
        self.handle_cat_out();
        // keep petting and he starts to sing
        self.pets.retain(|t| self.clock - t < 4.0);
        self.pets.push(self.clock);
        if self.pets.len() == 3 {
            self.spawn_fx(EffectKind::MusicNotes, At::Head);
        }
        // seasonal petting effects
        match month() {
            10 | 11 => self.spawn_fx(EffectKind::Sparklers, At::Feet),
            3 => self.spawn_fx(EffectKind::ColorBurst, At::Center),
            _ => {}
        }
    }

    // ---------------- brain events ----------------

    fn on_brain(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Thinking(on) => {
                self.thinking_since = if on { Some(Instant::now()) } else { None };
                self.cat.set_thinking(on);
                self.handle_cat_out();
            }
            UiEvent::Scene(scene, done) => {
                self.finish_submitted_bar();
                self.cat.set_thinking(false);
                self.cat.play(scene.steps, done);
                self.handle_cat_out();
            }
            UiEvent::Confirm { title, lines, reply } => {
                self.cat.set_thinking(false);
                self.handle_cat_out();
                self.confirms.push_back((title, lines, reply));
                self.show_next_confirm();
            }
            UiEvent::Partial(text) => {
                self.thinking_since = None;
                self.finish_submitted_bar();
                self.cat.set_thinking(false);
                self.say_partial(&text);
                self.handle_cat_out();
            }
            UiEvent::Ask { question, options, reply } => {
                self.thinking_since = None;
                self.cat.set_thinking(false);
                self.handle_cat_out();
                self.ask(question, options, reply);
            }
            UiEvent::Reply { text, mood } => {
                self.thinking_since = None;
                self.finish_submitted_bar();
                self.cat.set_thinking(false);
                self.onboard_on_reply();
                let secs = (2.5 + text.chars().count() as f32 * 0.06).min(9.0);
                self.say(&text, secs);
                match mood {
                    Mood::Happy => self.spawn_fx(EffectKind::Confetti, At::Head),
                    Mood::Shrug => self.cat.shrug(),
                    Mood::Neutral => {}
                }
                self.handle_cat_out();
            }
            UiEvent::Timer { seconds, message } => {
                self.timers.push(Timer { ends: SystemTime::now() + Duration::from_secs(seconds), total: seconds as f32, message });
                self.spawn_fx(EffectKind::SparkleBurst, At::Feet);
            }
            UiEvent::Ui(cmd) => self.ui_command(cmd),
        }
    }

    fn ui_command(&mut self, cmd: UiCommand) {
        self.finish_submitted_bar();
        match cmd {
            UiCommand::Sleep => {
                self.cat.sleep_now();
                self.handle_cat_out();
            }
            UiCommand::Wake => {
                self.cat.wake();
                self.handle_cat_out();
            }
            UiCommand::Skin(s) => {
                if sprites::SKINS.contains(&s.as_str()) {
                    self.cfg.cat.skin = s;
                    self.rebuild_sheet();
                    self.say("New coat!", 2.0);
                } else {
                    self.say(&format!("Skins: {}", sprites::SKINS.join(", ")), 5.0);
                }
            }
            UiCommand::Hat(h) => {
                if sprites::HATS.contains(&h.as_str()) {
                    self.cfg.cat.hat = h;
                    self.rebuild_sheet();
                    self.say("How do I look?", 2.0);
                } else {
                    self.say(&format!("Hats: {}", sprites::HATS.join(", ")), 5.0);
                }
            }
            UiCommand::Size(n) => {
                self.cfg.cat.size = n;
                self.relayout();
                self.spawn_fx(EffectKind::Poof, At::Center);
            }
            UiCommand::OpenSettings => self.open_settings(),
            UiCommand::Quit => self.dismiss(),
            UiCommand::Intro => self.start_onboarding(),
            UiCommand::CheckUpdate => {
                self.say("Checking for a new version...", 3.0);
                self.check_updates(true);
            }
            UiCommand::Effect(k) => {
                let at = match k {
                    EffectKind::PawRipple | EffectKind::Shockwave | EffectKind::Sparklers => At::Feet,
                    EffectKind::PortalSwirl | EffectKind::Glint | EffectKind::CoinSpin => At::Front,
                    EffectKind::Snow | EffectKind::Rain | EffectKind::Leaves => At::World(0.0, 0.0),
                    EffectKind::Bubbles => At::Feet,
                    _ => At::Head,
                };
                self.spawn_fx(k, at);
            }
        }
    }

    fn open_settings(&mut self) {
        if !win::spawn_self(&["--settings"]) {
            win::open_in_editor(&brain::config::config_path());
        }
    }

    /// The brain asked a question: a choice panel if it gave options, else the bar.
    fn ask(&mut self, question: String, options: Vec<String>, reply: oneshot::Sender<Option<String>>) {
        if let Some(old) = self.pending_ask.take() {
            let _ = old.send(None);
        }
        self.pending_ask = Some(reply);
        if self.sounds_on() {
            crate::sound::play(Sound::Meow);
        }
        if options.is_empty() {
            self.say(&question, 8.0);
            self.close_panel();
            self.cat.wake();
            let bar = Bar { mode: BarMode::Answer, hint: Some(question), ..Default::default() };
            self.open_panel(Kind::Bar(bar));
            self.spawn_fx(EffectKind::Question, At::Head);
        } else {
            let mut opts = options.clone();
            opts.truncate(4);
            self.close_panel();
            self.choice_for = Some(ChoiceFor::Ask(opts.clone()));
            self.open_panel(Kind::Choice(Choice { title: "Rusty asks".into(), lines: crate::canvas::wrap(&question, panel::PANEL_CHARS), options: opts, selected: 0 }));
        }
    }

    fn answer_ask(&mut self, answer: Option<String>) {
        if let Some(r) = self.pending_ask.take() {
            let _ = r.send(answer);
        }
    }

    fn rebuild_sheet(&mut self) {
        self.sheet = Sheet::build(&self.cfg.cat.skin, &self.cfg.cat.hat);
        self.last_sig = None;
        self.spawn_fx(EffectKind::Poof, At::Center);
    }

    fn dismiss(&mut self) {
        self.bubble = None;
        self.fx.stop_all();
        self.spawn_fx(EffectKind::Poof, At::Center);
        // let the poof play, then quit
        let end = Instant::now() + Duration::from_millis(450);
        while Instant::now() < end {
            let _ = win::pump(16);
            self.cat.out.clear();
            self.tick();
        }
        self.quit = true;
        win::post_quit();
    }

    // ---------------- panels ----------------

    fn finish_submitted_bar(&mut self) {
        if let Some(p) = &mut self.panel {
            if let Kind::Bar(b) = &p.kind {
                if b.submitted.is_some() {
                    p.close_at = Some(self.clock);
                }
            }
        }
    }

    fn open_bar(&mut self) {
        if let Some(p) = &self.panel {
            if matches!(p.kind, Kind::Bar(_)) {
                p.win.show(true);
                return;
            }
            if matches!(p.kind, Kind::Confirm(_) | Kind::Choice(_)) {
                p.win.show(true);
                return;
            }
        }
        self.close_panel();
        self.cat.wake();
        let bar = Bar { history: self.store.recent_history(5), ..Default::default() };
        self.open_panel(Kind::Bar(bar));
        self.spawn_fx(EffectKind::SparkleBurst, At::Head);
        if self.sounds_on() {
            crate::sound::play(Sound::Pop);
        }
    }

    fn show_reply_panel(&mut self, text: &str) {
        if matches!(self.panel.as_ref().map(|p| &p.kind), Some(Kind::Confirm(_) | Kind::Choice(_))) {
            return;
        }
        self.close_panel();
        self.open_panel(Kind::Reply(Reply::new(text)));
        self.cat.say_for(2.5);
    }

    fn show_next_confirm(&mut self) {
        if matches!(self.panel.as_ref().map(|p| &p.kind), Some(Kind::Confirm(_) | Kind::Choice(_))) {
            return;
        }
        let Some((title, lines, reply)) = self.confirms.pop_front() else { return };
        self.close_panel();
        self.open_panel(Kind::Confirm(Confirm { title, lines, yes_selected: false, reply: Some(reply) }));
        if self.sounds_on() {
            crate::sound::play(Sound::Meow);
        }
    }

    fn open_panel(&mut self, kind: Kind) {
        let win = match Layered::create(true) {
            Ok(w) => w,
            Err(e) => {
                brain::log(&format!("panel window failed: {e}"));
                return;
            }
        };
        let ts = self.layout.text_scale;
        let (w, h) = panel::size(&kind, ts);
        let mon = win::monitor_at(self.cat.x as i32, (self.cat.y - 8.0) as i32);
        let above = (render::LH - render::FOOT - 34) * self.layout.scale;
        let x = (self.cat.x as i32 - w / 2).clamp(mon.work.left + 8, (mon.work.right - w - 8).max(mon.work.left));
        let want = self.cat.y as i32 - above - h - 8 * self.layout.text_scale;
        // not enough room above a perched cat: put the panel below it
        let want = if want < mon.work.top + 8 { self.cat.y as i32 + 8 * self.layout.text_scale } else { want };
        let y = want.clamp(mon.work.top + 8, (mon.work.bottom - h - 8).max(mon.work.top));
        self.panel = Some(PanelWin { win, kind, pos: (x, y), buttons: vec![], close_at: None });
        self.draw_panel();
        if let Some(p) = &self.panel {
            p.win.show(true);
        }
    }

    fn draw_panel(&mut self) {
        let ts = self.layout.text_scale;
        let clock = self.clock;
        if let Some(p) = &mut self.panel {
            p.buttons = panel::draw(&mut self.pcanvas, &p.kind, ts, clock);
            let _ = p.win.present(&self.pcanvas, p.pos.0, p.pos.1);
        }
    }

    fn close_panel(&mut self) {
        if let Some(mut p) = self.panel.take() {
            match &mut p.kind {
                Kind::Confirm(c) => {
                    if let Some(r) = c.reply.take() {
                        let _ = r.send(false);
                    }
                }
                // closing a question without answering
                Kind::Bar(b) if b.mode == BarMode::Answer && b.submitted.is_none() => self.answer_ask(None),
                Kind::Bar(b) if b.mode == BarMode::Secret && b.submitted.is_none() => self.onboard_skip_key(),
                Kind::Choice(_) => match self.choice_for.take() {
                    Some(ChoiceFor::Ask(_)) => self.answer_ask(None),
                    Some(ChoiceFor::Onboard(step)) => self.onboard_pick(step, None),
                    None => {}
                },
                _ => {}
            }
            drop(p);
        }
        if !self.confirms.is_empty() {
            self.show_next_confirm();
        }
    }

    fn answer_confirm(&mut self, yes: bool) {
        if let Some(p) = &mut self.panel {
            if let Kind::Confirm(c) = &mut p.kind {
                if let Some(r) = c.reply.take() {
                    let _ = r.send(yes);
                }
            }
        }
        if yes {
            self.spawn_fx(EffectKind::SparkleBurst, At::Head);
        }
        self.close_panel();
    }

    fn panel_key(&mut self, k: Key) {
        let Some(p) = &mut self.panel else { return };
        let mode = match &p.kind {
            Kind::Bar(b) => b.mode,
            _ => BarMode::Command,
        };
        match p.kind.key(k) {
            Action::None => {}
            Action::Redraw => self.draw_panel(),
            Action::Close => self.close_panel(),
            Action::Answer(yes) => self.answer_confirm(yes),
            Action::Pick(i) => self.pick(i),
            Action::Submit(text) => match mode {
                BarMode::Command => {
                    p.close_at = Some(self.clock + 0.6);
                    let _ = self.req.send(Request::Command(text));
                    self.draw_panel();
                }
                BarMode::Answer => {
                    self.answer_ask(Some(text));
                    self.close_panel();
                }
                BarMode::Secret => {
                    let _ = self.req.send(Request::Command(format!("/key {text}")));
                    self.close_panel();
                    self.onboard_key_sent();
                }
            },
        }
    }

    /// A choice panel option was picked (None: dismissed).
    fn pick(&mut self, i: Option<usize>) {
        let what = self.choice_for.take();
        // close without triggering the "dismissed" path
        self.panel = None;
        match what {
            Some(ChoiceFor::Ask(opts)) => {
                let answer = i.and_then(|i| opts.get(i).cloned());
                self.answer_ask(answer);
            }
            Some(ChoiceFor::Onboard(step)) => self.onboard_pick(step, i),
            None => {}
        }
        if !self.confirms.is_empty() {
            self.show_next_confirm();
        }
    }

    fn panel_click(&mut self, x: i32, y: i32) {
        let Some(p) = &self.panel else { return };
        match &p.kind {
            Kind::Confirm(_) => {
                let hit = p.buttons.iter().find(|(bx, by, bw, bh, _)| x >= *bx && x < bx + bw && y >= *by && y < by + bh).map(|b| b.4);
                if let Some(yes) = hit {
                    self.answer_confirm(yes == 1);
                }
            }
            Kind::Choice(_) => {
                let hit = p.buttons.iter().find(|(bx, by, bw, bh, _)| x >= *bx && x < bx + bw && y >= *by && y < by + bh).map(|b| b.4);
                if let Some(i) = hit {
                    self.pick(Some(i));
                }
            }
            Kind::Reply(_) => self.close_panel(),
            Kind::Bar(_) => {}
        }
    }

    // ---------------- tray menu ----------------

    fn menu(&mut self) {
        let asleep = self.cat.is_asleep();
        let skins = sprites::SKINS.iter().enumerate().map(|(i, s)| MenuItem::Item(10 + i as u32, cap(s), self.cfg.cat.skin == *s)).collect();
        let hats = sprites::HATS.iter().enumerate().map(|(i, s)| MenuItem::Item(20 + i as u32, cap(s), self.cfg.cat.hat == *s)).collect();
        let sizes = (2..=5).map(|n| MenuItem::Item(30 + n, format!("{n}x"), self.cfg.cat.size == n)).collect();
        let items = vec![
            MenuItem::Item(1, format!("Talk to Rusty\t{}", self.cfg.hotkey), false),
            MenuItem::Item(2, "Undo last file change".into(), false),
            MenuItem::Item(51, "Activity log".into(), false),
            MenuItem::Item(4, "Pet Rusty".into(), false),
            MenuItem::Item(3, if asleep { "Wake up".into() } else { "Nap time".into() }, false),
            MenuItem::Sep,
            MenuItem::Sub("Skin".into(), skins),
            MenuItem::Sub("Hat".into(), hats),
            MenuItem::Sub("Size".into(), sizes),
            MenuItem::Item(44, "Sounds".into(), self.cfg.sounds),
            MenuItem::Item(45, "Chase the cursor".into(), self.cfg.cat.chase_cursor),
            MenuItem::Item(47, "Wander around".into(), self.cfg.cat.wander),
            MenuItem::Item(43, "Start with Windows".into(), win::autostart_enabled()),
            MenuItem::Sep,
            MenuItem::Sub(
                "Phone".into(),
                vec![
                    MenuItem::Item(54, if self.cfg.phone.device.is_empty() { "How to connect...".into() } else { format!("{} status", if self.cfg.phone.name.is_empty() { "Phone" } else { &self.cfg.phone.name }) }, false),
                    MenuItem::Item(58, "Reconnect".into(), false),
                ],
            ),
            MenuItem::Sub(
                "Beta".into(),
                vec![
                    MenuItem::Item(53, "Send feedback...".into(), false),
                    MenuItem::Item(52, "My stats".into(), false),
                    MenuItem::Item(57, "Open logs folder".into(), false),
                    MenuItem::Item(56, "Replay the intro".into(), false),
                ],
            ),
            MenuItem::Item(50, "Settings...".into(), false),
            MenuItem::Item(40, "Edit config.toml".into(), false),
            MenuItem::Item(41, "Reload settings".into(), false),
            MenuItem::Item(42, "Clear history".into(), false),
            MenuItem::Item(55, "Check for updates".into(), false),
            MenuItem::Sep,
            MenuItem::Item(99, "Quit Rustpaw".into(), false),
        ];
        let id = win::popup_menu(self.overlay.hwnd, &items);
        match id {
            1 => self.open_bar(),
            2 => {
                let _ = self.req.send(Request::Undo);
            }
            3 => {
                if asleep {
                    self.cat.wake();
                } else {
                    self.cat.sleep_now();
                }
                self.handle_cat_out();
            }
            4 => self.pet(),
            10..=15 => {
                let s = sprites::SKINS[(id - 10) as usize].to_string();
                self.set_cfg(|c| c.cat.skin = s.clone());
                self.rebuild_sheet();
            }
            20..=24 => {
                let h = sprites::HATS[(id - 20) as usize].to_string();
                self.set_cfg(|c| c.cat.hat = h.clone());
                self.rebuild_sheet();
            }
            32..=35 => {
                self.set_cfg(|c| c.cat.size = id - 30);
                self.relayout();
            }
            40 => win::open_in_editor(&brain::config::config_path()),
            41 => self.reload(),
            42 => {
                let _ = self.req.send(Request::ClearHistory);
                self.say("History cleared.", 2.0);
            }
            43 => {
                let on = !win::autostart_enabled();
                if win::set_autostart(on) {
                    self.say(if on { "I'll start with Windows." } else { "I won't start with Windows." }, 3.0);
                }
            }
            44 => self.set_cfg(|c| c.sounds = !c.sounds),
            45 => self.set_cfg(|c| c.cat.chase_cursor = !c.cat.chase_cursor),
            47 => self.set_cfg(|c| c.cat.wander = !c.cat.wander),
            50 => self.open_settings(),
            51 => {
                let _ = self.req.send(Request::Command("/audit".into()));
            }
            52 => {
                let _ = self.req.send(Request::Command("/stats".into()));
            }
            53 => {
                self.open_bar();
                if let Some(PanelWin { kind: Kind::Bar(b), .. }) = &mut self.panel {
                    b.insert_str("/feedback ");
                }
                self.draw_panel();
            }
            54 => {
                let _ = self.req.send(Request::Command(if self.cfg.phone.device.is_empty() { "/phone help".into() } else { "/phone".into() }));
            }
            58 => {
                let _ = self.req.send(Request::Command("/phone connect".into()));
            }
            55 => {
                self.say("Checking for a new version...", 3.0);
                self.check_updates(true);
            }
            56 => self.start_onboarding(),
            57 => win::open_in_editor(&brain::logs_dir()),
            99 => self.dismiss(),
            _ => {}
        }
        self.handle_cat_out();
    }

    fn set_cfg(&mut self, f: impl FnOnce(&mut Config)) {
        f(&mut self.cfg);
        let _ = self.cfg.save();
        let _ = self.req.send(Request::ReloadConfig);
    }

    fn reload(&mut self) {
        let old_hotkey = self.cfg.hotkey.clone();
        self.cfg = Config::load();
        let _ = self.req.send(Request::ReloadConfig);
        self.rebuild_sheet();
        self.relayout();
        if self.cfg.hotkey != old_hotkey && !win::register_hotkey(self.overlay.hwnd, &self.cfg.hotkey) {
            self.say(&format!("{} is taken or invalid.", self.cfg.hotkey), 4.0);
            win::register_hotkey(self.overlay.hwnd, &old_hotkey);
        } else {
            self.say("Settings reloaded.", 2.0);
        }
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
