//! Rusty's state machine. Platform-free: positions are physical screen pixels (the point between
//! the cat's feet), and the UI feeds in a [`World`] each tick. The cat reports effects and sounds
//! through `out`.

use crate::sprites::Anim;
use brain::{Step, Target, TargetKind};
use fx::{EffectKind, Rng};
use std::collections::VecDeque;
use tokio::sync::oneshot;

/// Where an effect should appear, relative to the cat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Head,
    Nose,
    Feet,
    Front,
    Center,
    /// A world position (physical screen pixels).
    World(f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    Meow,
    Purr,
    Chime,
    Pop,
    /// effect sound: glints and pickups
    Ding,
    /// effect sound: poofs and portals
    Whoosh,
}

#[derive(Debug, PartialEq)]
pub enum Out {
    Fx(EffectKind, At),
    StopFx(EffectKind),
    Sound(Sound),
}

pub struct World {
    pub ground: f32,
    pub left: f32,
    pub right: f32,
    pub cursor: (f32, f32),
    pub cursor_speed: f32,
    pub idle_input_secs: f32,
    pub quiet: bool,
    pub chase_cursor: bool,
    pub wander: bool,
    pub sleep_after_secs: f32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Idle,
    Sit,
    Walk { to_x: f32, speed: f32 },
    Hop { x0: f32, y0: f32, x1: f32, y1: f32, t: f32, dur: f32 },
    Fall { vy: f32 },
    Pounce,
    PawTap,
    Sleep,
    Dragged,
    Chase,
    Read,
    Shrug,
    Wait(f32),
}

#[derive(Clone, Copy, Debug)]
pub struct Critter {
    pub x: f32,
    pub y: f32,
    pub butterfly: bool,
    pub t: f32,
    pub caught: bool,
}

struct Job {
    steps: VecDeque<Step>,
    done: Option<oneshot::Sender<()>>,
}

pub struct Cat {
    pub x: f32,
    pub y: f32,
    pub facing_left: bool,
    pub state: State,
    state_t: f32,
    anim_t: f32,
    pub carry: u32,
    pub thinking: bool,
    talk_until: f32,
    pub critter: Option<Critter>,
    pub out: Vec<Out>,
    rng: Rng,
    clock: f32,
    next_choice: f32,
    next_critter: f32,
    chase_cooldown: f32,
    sleep_frozen: bool,
    // scenes
    jobs: VecDeque<Job>,
    current: Option<Job>,
    step_phase: u8,
    home: (f32, f32),
    /// floor height while perched on a window (set by the UI)
    pub perch: Option<f32>,
    /// hop target the UI asked for (title bars)
    pub perch_request: bool,
}

impl Cat {
    pub fn new(x: f32, y: f32, seed: u32) -> Self {
        Cat {
            x,
            y,
            facing_left: false,
            state: State::Idle,
            state_t: 0.0,
            anim_t: 0.0,
            carry: 0,
            thinking: false,
            talk_until: 0.0,
            critter: None,
            out: Vec::new(),
            rng: Rng::new(seed),
            clock: 0.0,
            next_choice: 6.0,
            next_critter: 200.0,
            chase_cooldown: 0.0,
            sleep_frozen: false,
            jobs: VecDeque::new(),
            current: None,
            step_phase: 0,
            home: (x, y),
            perch: None,
            perch_request: false,
        }
    }

    fn set(&mut self, s: State) {
        self.state = s;
        self.state_t = 0.0;
        self.anim_t = 0.0;
    }

    pub fn busy(&self) -> bool {
        self.current.is_some() || !self.jobs.is_empty() || matches!(self.state, State::Dragged)
    }

    pub fn is_asleep(&self) -> bool {
        self.state == State::Sleep
    }

    /// The animation and frame index to draw.
    pub fn anim(&self) -> (Anim, usize) {
        let a = match self.state {
            State::Idle if self.talking() => Anim::Talk,
            State::Sit if self.talking() => Anim::Talk,
            State::Idle => Anim::Idle,
            State::Sit => Anim::Sit,
            State::Walk { .. } | State::Chase => {
                if self.carry > 0 {
                    Anim::Carry
                } else {
                    Anim::Walk
                }
            }
            State::Hop { .. } | State::Fall { .. } => {
                return (Anim::Pounce, 2);
            }
            State::Pounce => Anim::Pounce,
            State::PawTap => Anim::PawTap,
            State::Sleep => Anim::Sleep,
            State::Dragged => Anim::Dragged,
            State::Read => Anim::Read,
            State::Shrug => Anim::Shrug,
            State::Wait(_) => {
                if self.carry > 0 {
                    return (Anim::Carry, 0);
                }
                Anim::Idle
            }
        };
        let mut fps = a.fps();
        if matches!(self.state, State::Chase) || matches!(self.state, State::Walk { speed, .. } if speed > 200.0) {
            fps *= 1.5;
        }
        let n = (self.anim_t * fps) as usize;
        let frame = match a {
            Anim::Pounce => n.min(4),
            // idle: mostly frame 0, with blinks and tail flicks now and then
            Anim::Idle => [0, 0, 0, 2, 0, 0, 1, 0, 0, 3, 0, 0][n % 12],
            Anim::Sit => [0, 0, 0, 0, 1, 1, 0, 0, 2, 0][n % 10],
            _ => n,
        };
        (a, frame)
    }

    fn talking(&self) -> bool {
        self.clock < self.talk_until
    }

    pub fn say_for(&mut self, secs: f32) {
        self.talk_until = self.clock + secs;
        if matches!(self.state, State::Read | State::Shrug) {
            self.set(State::Idle);
        }
    }

    pub fn shrug(&mut self) {
        if !self.busy() {
            self.set(State::Shrug);
        }
        self.out.push(Out::Fx(EffectKind::SmokePuff, At::Center));
    }

    pub fn set_thinking(&mut self, on: bool) {
        if on == self.thinking {
            return;
        }
        self.thinking = on;
        if on {
            self.wake_quietly();
            self.out.push(Out::Fx(EffectKind::Question, At::Head));
            self.out.push(Out::Fx(EffectKind::OrbitStars, At::Head));
            if matches!(self.state, State::Walk { .. } | State::Chase) && self.current.is_none() {
                self.set(State::Idle);
            }
        } else {
            self.out.push(Out::StopFx(EffectKind::Question));
            self.out.push(Out::StopFx(EffectKind::OrbitStars));
        }
    }

    fn wake_quietly(&mut self) {
        if self.state == State::Sleep {
            self.out.push(Out::StopFx(EffectKind::Zzz));
            self.set(State::Idle);
        }
        self.sleep_frozen = false;
    }

    pub fn wake(&mut self) {
        if self.state == State::Sleep {
            self.wake_quietly();
            self.out.push(Out::Fx(EffectKind::Exclaim, At::Head));
        }
    }

    pub fn sleep_now(&mut self) {
        if !self.busy() {
            self.set(State::Sleep);
            self.out.push(Out::Fx(EffectKind::Zzz, At::Head));
        }
    }

    pub fn pet(&mut self) {
        self.wake();
        self.out.push(Out::Fx(EffectKind::Hearts, At::Head));
        self.out.push(Out::Sound(Sound::Purr));
        self.say_for(1.2);
        self.next_choice = self.clock + 8.0;
    }

    pub fn start_drag(&mut self) {
        self.wake_quietly();
        self.perch = None;
        self.set(State::Dragged);
        self.out.push(Out::Sound(Sound::Meow));
    }

    pub fn drag_to(&mut self, x: f32, y: f32) {
        if self.state == State::Dragged {
            self.x = x;
            self.y = y;
        }
    }

    pub fn drop(&mut self) {
        if self.state == State::Dragged {
            self.set(State::Fall { vy: 0.0 });
        }
    }

    /// Put the cat somewhere else at once (its monitor was unplugged, or the intro walk-in).
    pub fn teleport(&mut self, x: f32, y: f32) {
        self.x = x;
        self.y = y;
        self.perch = None;
        self.home = (x, y);
        if !matches!(self.state, State::Sleep | State::Dragged) {
            self.set(State::Idle);
        }
    }

    /// Hop onto a window's title bar at (x, y).
    pub fn hop_to(&mut self, x: f32, y: f32) {
        self.facing_left = x < self.x;
        let dur = 0.55;
        self.set(State::Hop { x0: self.x, y0: self.y, x1: x, y1: y, t: 0.0, dur });
        self.perch = Some(y);
    }

    pub fn unperch(&mut self) {
        if self.perch.take().is_some() && !matches!(self.state, State::Dragged | State::Hop { .. }) {
            self.set(State::Fall { vy: 0.0 });
        }
    }

    pub fn spawn_critter(&mut self, w: &World) {
        let butterfly = self.rng.f() < 0.5;
        let side = if self.rng.f() < 0.5 { -1.0 } else { 1.0 };
        let x = (self.x + side * 70.0 * w.scale).clamp(w.left + 20.0, w.right - 20.0);
        let y = if butterfly { self.ground_of(w) - 30.0 * w.scale } else { self.ground_of(w) };
        self.critter = Some(Critter { x, y, butterfly, t: 0.0, caught: false });
        self.out.push(Out::Fx(EffectKind::Exclaim, At::Head));
    }

    pub fn play(&mut self, steps: Vec<Step>, done: oneshot::Sender<()>) {
        self.wake_quietly();
        self.critter = None;
        self.jobs.push_back(Job { steps: steps.into(), done: Some(done) });
    }

    fn ground_of(&self, w: &World) -> f32 {
        self.perch.unwrap_or(w.ground)
    }

    /// Advance by `dt` seconds.
    pub fn update(&mut self, dt: f32, w: &World) {
        self.clock += dt;
        self.state_t += dt;
        if !(self.state == State::Sleep && self.sleep_frozen) {
            self.anim_t += dt;
        }
        self.chase_cooldown = (self.chase_cooldown - dt).max(0.0);
        let ground = self.ground_of(w);

        // scenes come first
        if self.current.is_none() {
            if let Some(job) = self.jobs.pop_front() {
                self.home = (self.x, self.y);
                self.current = Some(job);
                self.step_phase = 0;
                if matches!(self.state, State::Sleep | State::Read | State::Shrug | State::Sit | State::Chase) {
                    self.set(State::Idle);
                }
            }
        }
        if self.current.is_some() && !matches!(self.state, State::Dragged) {
            self.run_scene(dt, w);
        } else {
            self.run_free(dt, w);
        }

        // physics shared by both
        match self.state {
            State::Walk { to_x, speed } => {
                let d = to_x - self.x;
                let stepx = speed * dt;
                self.facing_left = d < 0.0;
                if d.abs() <= stepx {
                    self.x = to_x;
                } else {
                    self.x += stepx * d.signum();
                }
                if self.perch.is_none() {
                    self.y = ground;
                }
            }
            State::Hop { x0, y0, x1, y1, dur, .. } => {
                let t = (self.state_t / dur).min(1.0);
                self.x = x0 + (x1 - x0) * t;
                let peak = 24.0 * w.scale;
                self.y = y0 + (y1 - y0) * t - peak * 4.0 * t * (1.0 - t);
                if t >= 1.0 {
                    self.y = y1;
                    self.out.push(Out::Fx(EffectKind::Shockwave, At::Feet));
                    if self.current.is_some() {
                        self.set(State::Wait(0.0));
                    } else {
                        self.set(State::Sit);
                        self.next_choice = self.clock + 12.0 + self.rng.range(0.0, 20.0);
                    }
                }
            }
            State::Fall { vy } => {
                let nvy = vy + 2600.0 * (w.scale / 3.0) * dt;
                self.y += nvy * dt;
                if self.y >= ground {
                    self.y = ground;
                    self.out.push(Out::Fx(EffectKind::Shockwave, At::Feet));
                    self.set(if self.current.is_some() { State::Wait(0.05) } else { State::Idle });
                } else {
                    self.state = State::Fall { vy: nvy };
                }
            }
            State::Dragged => {}
            _ => {
                if !matches!(self.state, State::Hop { .. }) && self.current.is_none() {
                    // settle onto the floor if it moved (taskbar resize, monitor change)
                    if self.y < ground - 2.0 * w.scale && self.perch.is_none() {
                        self.set(State::Fall { vy: 0.0 });
                    } else if self.y > ground {
                        self.y = ground;
                    }
                }
            }
        }
        let margin = 18.0 * w.scale;
        self.x = self.x.clamp(w.left + margin, (w.right - margin).max(w.left + margin));
        self.update_critter(dt, w);
    }

    fn finish_step(&mut self) {
        if let Some(job) = &mut self.current {
            job.steps.pop_front();
        }
        self.step_phase = 0;
    }

    fn run_scene(&mut self, _dt: f32, w: &World) {
        let Some(step) = self.current.as_ref().and_then(|j| j.steps.front().cloned()) else {
            if let Some(mut job) = self.current.take() {
                if let Some(d) = job.done.take() {
                    let _ = d.send(());
                }
            }
            if !matches!(self.state, State::Read | State::Fall { .. }) {
                self.set(State::Idle);
            }
            return;
        };
        let ground = self.ground_of(w);
        let fast = |dist: f32| (170.0 * w.scale).max(dist / 1.6);
        match step {
            Step::WalkTo(t) => {
                let target = self.stand_point(t, w);
                match self.step_phase {
                    0 => {
                        // come down first if perched
                        if self.y < w.ground - 4.0 && target.1 >= w.ground - 4.0 {
                            self.perch = None;
                            self.set(State::Fall { vy: 0.0 });
                            self.step_phase = 1;
                            return;
                        }
                        self.step_phase = 1;
                    }
                    1 => {
                        if matches!(self.state, State::Fall { .. }) {
                            return;
                        }
                        let dist = (target.0 - self.x).abs();
                        self.set(State::Walk { to_x: target.0, speed: fast(dist) });
                        self.step_phase = 2;
                    }
                    2 => {
                        if (self.x - target.0).abs() < 1.0 {
                            if target.1 < ground - 30.0 * w.scale {
                                self.hop_to(target.0, target.1);
                                self.step_phase = 3;
                            } else {
                                self.facing_left = (t.x as f32) < self.x;
                                self.set(State::Wait(0.0));
                                self.finish_step();
                            }
                        }
                    }
                    _ => {
                        if !matches!(self.state, State::Hop { .. }) {
                            self.facing_left = (t.x as f32) < self.x;
                            self.finish_step();
                        }
                    }
                }
            }
            Step::Pounce => {
                if self.step_phase == 0 {
                    self.set(State::Pounce);
                    self.step_phase = 1;
                } else if self.state_t >= 5.0 / 12.0 {
                    self.out.push(Out::Fx(EffectKind::Shockwave, At::Nose));
                    self.set(State::Wait(0.0));
                    self.finish_step();
                }
            }
            Step::CarryBack { count } => match self.step_phase {
                0 => {
                    self.carry = count;
                    if self.y < w.ground - 4.0 {
                        self.perch = None;
                        self.set(State::Fall { vy: 0.0 });
                    }
                    self.step_phase = 1;
                }
                1 => {
                    if matches!(self.state, State::Fall { .. }) {
                        return;
                    }
                    let to = self.home.0;
                    let dist = (to - self.x).abs();
                    self.set(State::Walk { to_x: to, speed: fast(dist) });
                    self.step_phase = 2;
                }
                _ => {
                    if (self.x - self.home.0).abs() < 1.0 {
                        self.carry = 0;
                        self.facing_left = false;
                        self.out.push(Out::Fx(EffectKind::PickupPop, At::Front));
                        self.out.push(Out::Sound(Sound::Pop));
                        self.set(State::Wait(0.0));
                        self.finish_step();
                    }
                }
            },
            Step::PawTap => {
                if self.step_phase == 0 {
                    self.set(State::PawTap);
                    self.step_phase = 1;
                } else if self.step_phase == 1 && self.state_t > 0.25 {
                    self.out.push(Out::Fx(EffectKind::PawRipple, At::Feet));
                    self.out.push(Out::Sound(Sound::Pop));
                    self.step_phase = 2;
                } else if self.state_t > 0.5 {
                    self.set(State::Wait(0.0));
                    self.finish_step();
                }
            }
            Step::Read => {
                self.set(State::Read);
                self.finish_step();
                // the read pose lasts until a reply (say_for) or a later step
                if let Some(job) = &self.current {
                    if job.steps.is_empty() {
                        if let Some(mut job) = self.current.take() {
                            if let Some(d) = job.done.take() {
                                let _ = d.send(());
                            }
                        }
                    }
                }
            }
            Step::Effect(k) => {
                let at = match k {
                    EffectKind::PortalSwirl | EffectKind::Glint | EffectKind::PickupPop => At::Front,
                    EffectKind::SmokePuff | EffectKind::Poof => At::Center,
                    EffectKind::PawRipple | EffectKind::Shockwave | EffectKind::Sparklers | EffectKind::Bubbles => At::Feet,
                    _ => At::Head,
                };
                self.out.push(Out::Fx(k, at));
                if k == EffectKind::SmokePuff && self.state != State::Read {
                    self.set(State::Shrug);
                }
                self.finish_step();
            }
            Step::EffectAt(k, x, y) => {
                self.out.push(Out::Fx(k, At::World(x as f32, y as f32)));
                self.finish_step();
            }
            Step::Wait(ms) => {
                if self.step_phase == 0 {
                    self.set(State::Wait(ms as f32 / 1000.0));
                    self.step_phase = 1;
                } else if self.state_t >= ms as f32 / 1000.0 {
                    self.finish_step();
                }
            }
        }
    }

    /// Where to stand for a target: beside a desktop icon, in front of a taskbar button.
    fn stand_point(&self, t: Target, w: &World) -> (f32, f32) {
        let tx = t.x as f32;
        let side = if tx < self.x { 1.0 } else { -1.0 };
        let x = tx + side * 14.0 * w.scale;
        let y = match t.kind {
            TargetKind::DesktopIcon => (t.y as f32 + 22.0 * w.scale).min(w.ground),
            // feet just below the spot, so the raised paw lands on it
            TargetKind::Point => (t.y as f32 + 10.0 * w.scale).min(w.ground),
            _ => w.ground,
        };
        (x.clamp(w.left + 18.0 * w.scale, w.right - 18.0 * w.scale), y)
    }

    fn run_free(&mut self, _dt: f32, w: &World) {
        // sleep and wake
        if self.state == State::Sleep {
            if w.idle_input_secs < 1.5 && self.state_t > 1.0 {
                self.wake();
            } else if self.state_t > 10.0 && !self.sleep_frozen {
                // no redraws while asleep
                self.sleep_frozen = true;
                self.out.push(Out::StopFx(EffectKind::Zzz));
            }
            return;
        }
        if matches!(self.state, State::Dragged | State::Fall { .. } | State::Hop { .. } | State::Read) {
            if self.state == State::Read && self.state_t > 25.0 {
                self.set(State::Idle);
            }
            return;
        }
        if !self.thinking && w.idle_input_secs > w.sleep_after_secs {
            self.sleep_now();
            return;
        }
        if matches!(self.state, State::Shrug) && self.state_t > 1.6 {
            self.set(State::Idle);
        }
        if matches!(self.state, State::Wait(_)) {
            self.set(State::Idle);
        }
        if self.state == State::Pounce && self.state_t > 0.45 {
            self.set(State::Idle);
        }
        if self.state == State::PawTap && self.state_t > 0.5 {
            self.set(State::Idle);
        }

        // chase a fast cursor that whizzes past
        let near = (w.cursor.0 - self.x).abs() < 320.0 && (w.cursor.1 - self.y).abs() < 260.0;
        if w.chase_cursor && !w.quiet && !self.thinking && self.chase_cooldown <= 0.0 && near && w.cursor_speed > 1800.0 && self.perch.is_none() {
            self.set(State::Chase);
            self.out.push(Out::Fx(EffectKind::Exclaim, At::Head));
            self.chase_cooldown = 20.0;
        }
        if self.state == State::Chase {
            let target = if let Some(c) = self.critter { c.x } else { w.cursor.0 };
            let d = target - self.x;
            self.facing_left = d < 0.0;
            let sp = 130.0 * w.scale;
            self.x += d.signum() * (sp * _dt).min(d.abs());
            self.y = w.ground;
            if let Some(c) = &mut self.critter {
                if d.abs() < 10.0 * w.scale && self.state_t > 1.0 {
                    c.caught = true;
                    self.set(State::Pounce);
                    self.out.push(Out::Fx(EffectKind::Poof, At::Front));
                    self.out.push(Out::Fx(EffectKind::Hearts, At::Head));
                    self.out.push(Out::Sound(Sound::Meow));
                    self.critter = None;
                    self.next_choice = self.clock + 10.0;
                } else if self.state_t > 9.0 {
                    self.critter = None;
                    self.set(State::Sit);
                }
            } else if self.state_t > 1.6 || d.abs() < 6.0 {
                self.set(State::Sit);
                self.next_choice = self.clock + 6.0;
            }
            return;
        }

        // critters
        if self.critter.is_some() && !matches!(self.state, State::Chase) && self.perch.is_none() && !self.thinking {
            if self.critter.map(|c| c.t > 1.2).unwrap_or(false) {
                self.set(State::Chase);
            }
            return;
        }
        if !w.quiet && w.wander && !self.thinking && self.clock > self.next_critter && self.perch.is_none() {
            self.next_critter = self.clock + self.rng.range(180.0, 480.0);
            self.spawn_critter(w);
            return;
        }

        // idle choices
        if let State::Walk { to_x, .. } = self.state {
            if (self.x - to_x).abs() < 1.0 {
                let next = if self.rng.f() < 0.5 { State::Sit } else { State::Idle };
                self.set(next);
            }
            return;
        }
        if self.clock < self.next_choice || self.thinking || self.talking() {
            return;
        }
        self.next_choice = self.clock + self.rng.range(8.0, 22.0);
        if w.quiet || !w.wander {
            let next = if self.rng.f() < 0.5 { State::Sit } else { State::Idle };
                self.set(next);
            return;
        }
        let r = self.rng.f();
        if self.perch.is_some() {
            if r < 0.5 {
                self.unperch();
            }
            return;
        }
        if r < 0.45 {
            let dx = self.rng.range(-360.0, 360.0) * (w.scale / 3.0);
            let to = (self.x + dx).clamp(w.left + 40.0, w.right - 40.0);
            self.set(State::Walk { to_x: to, speed: 32.0 * w.scale });
        } else if r < 0.75 {
            self.set(State::Sit);
        } else if r < 0.88 {
            self.set(State::Idle);
        } else {
            self.perch_request = true;
        }
    }

    fn update_critter(&mut self, dt: f32, w: &World) {
        let Some(c) = &mut self.critter else { return };
        c.t += dt;
        let range = 80.0 * w.scale;
        let d = c.x - self.x;
        if c.butterfly {
            c.y = w.ground - (26.0 + (c.t * 3.0).sin() * 8.0) * w.scale;
            c.x += (c.t * 1.7).cos() * 25.0 * w.scale * dt;
        } else {
            c.y = w.ground;
        }
        // flee when the cat gets close, but stay within reach
        if d.abs() < 30.0 * w.scale && c.t > 1.2 {
            c.x += d.signum() * 90.0 * w.scale * dt;
        }
        c.x = c.x.clamp(self.x - range, self.x + range).clamp(w.left + 10.0, w.right - 10.0);
        if c.t > 20.0 {
            self.critter = None;
        }
    }

    /// Seconds until the next frame change or movement, for frame pacing. `None` = nothing
    /// animates (asleep and still).
    pub fn next_frame_in(&self) -> Option<f32> {
        if self.state == State::Sleep && self.sleep_frozen {
            return None;
        }
        if self.critter.is_some() {
            return Some(1.0 / 12.0);
        }
        let moving = matches!(self.state, State::Walk { .. } | State::Hop { .. } | State::Fall { .. } | State::Chase | State::Dragged);
        if moving {
            return Some(1.0 / 30.0);
        }
        let (a, _) = self.anim();
        Some(1.0 / a.fps())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        World {
            ground: 1000.0,
            left: 0.0,
            right: 1920.0,
            cursor: (0.0, 0.0),
            cursor_speed: 0.0,
            idle_input_secs: 0.0,
            quiet: false,
            chase_cursor: true,
            wander: true,
            sleep_after_secs: 300.0,
            scale: 3.0,
        }
    }

    fn run(cat: &mut Cat, w: &World, secs: f32) {
        let mut t = 0.0;
        while t < secs {
            cat.update(1.0 / 30.0, w);
            t += 1.0 / 30.0;
        }
    }

    #[test]
    fn walks_up_to_a_point_the_vision_model_found() {
        let w = world();
        let mut cat = Cat::new(1500.0, 1000.0, 7);
        let (tx, mut rx) = oneshot::channel();
        let spot = Target { x: 600, y: 400, kind: TargetKind::Point };
        cat.play(vec![Step::WalkTo(spot), Step::PawTap, Step::EffectAt(EffectKind::Glint, 600, 400), Step::Wait(500), Step::CarryBack { count: 0 }], tx);
        let mut closest = f32::MAX;
        for _ in 0..30 * 15 {
            cat.update(1.0 / 30.0, &w);
            closest = closest.min(((cat.x - 600.0).powi(2) + (cat.y - 430.0).powi(2)).sqrt());
            if rx.try_recv().is_ok() {
                break;
            }
        }
        assert!(closest < 50.0, "never reached the spot (closest {closest})");
        assert!(cat.out.contains(&Out::Fx(EffectKind::Glint, At::World(600.0, 400.0))));
        assert!((cat.x - 1500.0).abs() < 2.0 && cat.y == 1000.0, "didn't come home");
    }

    #[test]
    fn hero_scene_walks_pounces_and_carries_back() {
        let w = world();
        let mut cat = Cat::new(1500.0, 1000.0, 7);
        let (tx, mut rx) = oneshot::channel();
        let icon = Target { x: 100, y: 300, kind: TargetKind::DesktopIcon };
        cat.play(vec![Step::WalkTo(icon), Step::Pounce, Step::Effect(EffectKind::Glint), Step::CarryBack { count: 1 }], tx);
        let mut reached_icon = false;
        let mut carried = false;
        for _ in 0..30 * 12 {
            cat.update(1.0 / 30.0, &w);
            if (cat.x - 142.0).abs() < 2.0 && cat.y < 500.0 {
                reached_icon = true;
            }
            carried |= cat.carry == 1 && matches!(cat.state, State::Walk { .. });
            if rx.try_recv().is_ok() {
                break;
            }
        }
        assert!(reached_icon, "never hopped up to the icon");
        assert!(carried, "never carried the file");
        assert!((cat.x - 1500.0).abs() < 2.0, "didn't come home: {}", cat.x);
        assert_eq!(cat.y, 1000.0);
        assert!(cat.out.contains(&Out::Fx(EffectKind::Glint, At::Front)));
    }

    #[test]
    fn falls_asleep_without_input_and_stops_redrawing() {
        let mut w = world();
        w.wander = false;
        w.idle_input_secs = 400.0;
        let mut cat = Cat::new(500.0, 1000.0, 1);
        run(&mut cat, &w, 12.0);
        assert!(cat.is_asleep());
        assert_eq!(cat.next_frame_in(), None);
        w.idle_input_secs = 0.0;
        run(&mut cat, &w, 0.5);
        assert!(!cat.is_asleep());
    }

    #[test]
    fn dropped_cat_falls_to_the_ground() {
        let w = world();
        let mut cat = Cat::new(500.0, 1000.0, 1);
        cat.start_drag();
        cat.drag_to(600.0, 200.0);
        cat.drop();
        run(&mut cat, &w, 2.0);
        assert_eq!(cat.y, 1000.0);
        assert_eq!(cat.state, State::Idle);
    }

    #[test]
    fn chases_a_whizzing_cursor() {
        let mut w = world();
        w.wander = false;
        let mut cat = Cat::new(500.0, 1000.0, 1);
        w.cursor = (700.0, 900.0);
        w.cursor_speed = 4000.0;
        cat.update(1.0 / 30.0, &w);
        assert_eq!(cat.state, State::Chase);
        run(&mut cat, &w, 0.5);
        assert!(cat.x > 500.0);
    }

    #[test]
    fn critters_get_caught() {
        let mut w = world();
        w.wander = false;
        let mut cat = Cat::new(500.0, 1000.0, 3);
        cat.spawn_critter(&w);
        run(&mut cat, &w, 12.0);
        assert!(cat.critter.is_none());
    }
}
