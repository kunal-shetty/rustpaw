//! First run: Rusty walks in from the edge of the screen, introduces itself, asks how to think
//! (free hosted tier or the user's own key), lets the user pick a hotkey, offers to start with
//! Windows and to connect an Android phone, then opens the bar for a first command.
//! `/intro` or the tray's "Replay the intro" runs it again.

use super::{App, ChoiceFor, PanelWin};
use crate::cat::At;
use crate::panel::{Bar, BarMode, Choice, Kind};
use crate::win;
use brain::{Request, Step as SceneStep, Target, TargetKind};
use fx::EffectKind;
use tokio::sync::oneshot;

pub const HOTKEYS: &[&str] = &["Ctrl+Space", "Ctrl+Shift+Space", "Ctrl+Alt+K", "Alt+Shift+R"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    WalkIn,
    Hello,
    Brain,
    Key,
    AwaitKeyReply,
    Hotkey,
    Autostart,
    Phone,
    Try,
}

pub struct Onboarding {
    step: Step,
    /// The next step and when (app clock) to go to it.
    next: Option<(Step, f32)>,
    walk: Option<oneshot::Receiver<()>>,
    started: f32,
    /// The user asked to see the phone instructions (don't cover them with the bar).
    phone_help: bool,
}

impl App {
    pub(super) fn start_onboarding(&mut self) {
        self.close_panel();
        self.bubble = None;
        let mon = win::monitor_at(self.cat.x as i32, (self.cat.y - 8.0) as i32);
        let ground = mon.work.bottom as f32;
        let home_x = (mon.work.right - 220 * mon.dpi_scale as i32) as f32;
        // start just off the right edge and walk in
        self.cat.teleport(mon.work.right as f32 + 40.0 * self.layout.scale as f32, ground);
        self.cat.facing_left = true;
        let (tx, rx) = oneshot::channel();
        self.cat.play(vec![SceneStep::WalkTo(Target { x: home_x as i32, y: ground as i32, kind: TargetKind::Point }), SceneStep::Effect(EffectKind::Exclaim)], tx);
        self.handle_cat_out();
        self.onboarding = Some(Onboarding { step: Step::WalkIn, next: None, walk: Some(rx), started: self.clock, phone_help: false });
        brain::log("onboarding started");
    }

    pub(super) fn onboard_tick(&mut self) {
        let clock = self.clock;
        // wait while a panel needs an answer; a reply panel is fine to replace
        let busy = matches!(self.panel.as_ref().map(|p| &p.kind), Some(Kind::Bar(_) | Kind::Confirm(_) | Kind::Choice(_)));
        let Some(ob) = self.onboarding.as_mut() else { return };
        if ob.step == Step::WalkIn {
            let arrived = match ob.walk.as_mut() {
                Some(rx) => !matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Empty)),
                None => true,
            };
            if arrived || clock - ob.started > 20.0 {
                ob.walk = None;
                self.onboard_goto(Step::Hello);
            }
            return;
        }
        if let Some((step, at)) = ob.next {
            if clock >= at && !busy {
                ob.next = None;
                self.onboard_goto(step);
            }
        }
    }

    fn onboard_later(&mut self, step: Step, secs: f32) {
        let at = self.clock + secs;
        if let Some(ob) = self.onboarding.as_mut() {
            ob.next = Some((step, at));
        }
    }

    fn onboard_choice(&mut self, step: Step, title: &str, lines: &[&str], options: Vec<String>) {
        self.close_panel();
        self.choice_for = Some(ChoiceFor::Onboard(step));
        self.open_panel(Kind::Choice(Choice { title: title.into(), lines: lines.iter().map(|l| l.to_string()).collect(), options, selected: 0 }));
    }

    fn hosted_available(&self) -> bool {
        !self.cfg.ai.hosted_url.trim().is_empty()
    }

    fn onboard_goto(&mut self, step: Step) {
        if let Some(ob) = self.onboarding.as_mut() {
            ob.step = step;
        }
        match step {
            Step::WalkIn => {}
            Step::Hello => {
                self.say("Hi! I'm Rusty. I do small jobs for you.", 5.0);
                self.spawn_fx(EffectKind::Hearts, At::Head);
                if self.sounds_on() {
                    crate::sound::play(crate::cat::Sound::Meow);
                }
                self.onboard_later(Step::Brain, 4.5);
            }
            Step::Brain => {
                if brain::secrets::api_key().is_some() {
                    return self.onboard_goto(Step::Hotkey);
                }
                let mut opts = Vec::new();
                if self.hosted_available() {
                    opts.push("Free tier: 30 commands a day".to_string());
                }
                opts.push("Use my NVIDIA API key".to_string());
                opts.push("Skip: offline commands only".to_string());
                self.onboard_choice(Step::Brain, "How should I think?", &["I understand you with NVIDIA's", "Nemotron models (keys are free at", "build.nvidia.com)."], opts);
            }
            Step::Key => {
                self.say("Paste your key from build.nvidia.com. It goes in the Windows keychain.", 10.0);
                self.close_panel();
                let bar = Bar { mode: BarMode::Secret, hint: Some("Paste your nvapi-... key".into()), ..Default::default() };
                self.open_panel(Kind::Bar(bar));
            }
            Step::AwaitKeyReply => {}
            Step::Hotkey => {
                let opts = HOTKEYS.iter().map(|h| if *h == self.cfg.hotkey { format!("{h} (now)") } else { h.to_string() }).collect();
                self.onboard_choice(Step::Hotkey, "Pick a hotkey to call me", &["Press it anywhere and the", "command bar pops up."], opts);
            }
            Step::Autostart => {
                if win::autostart_enabled() {
                    return self.onboard_goto(Step::Phone);
                }
                self.onboard_choice(Step::Autostart, "Start me with Windows?", &["Then I'm here whenever you sign in."], vec!["Yes, start when I sign in".into(), "No thanks".into()]);
            }
            Step::Phone => {
                if !self.cfg.phone.device.is_empty() {
                    return self.onboard_goto(Step::Try);
                }
                self.onboard_choice(Step::Phone, "Got an Android phone?", &["I can open apps on it, control music", "and copy photos, over Wi-Fi."], vec!["Show me how to connect it".into(), "Not now".into()]);
            }
            Step::Try => {
                let phone_help = self.onboarding.as_ref().map(|o| o.phone_help).unwrap_or(false);
                self.onboarding = None;
                let _ = self.store.set_meta("onboarded", "1");
                brain::log("onboarding finished");
                self.spawn_fx(EffectKind::Fireworks, At::Head);
                let hk = self.cfg.hotkey.clone();
                if phone_help {
                    self.say(&format!("All set! Press {hk} any time to talk to me."), 8.0);
                } else {
                    self.say(&format!("All set! Press {hk} any time. Try: find my resume"), 8.0);
                    self.open_bar();
                    if let Some(PanelWin { kind: Kind::Bar(b), .. }) = &mut self.panel {
                        b.hint = Some("try: find my resume".into());
                    }
                    self.draw_panel();
                }
            }
        }
    }

    /// An option was picked in an intro choice (None: closed).
    pub(super) fn onboard_pick(&mut self, step: Step, i: Option<usize>) {
        if self.onboarding.is_none() {
            return;
        }
        match step {
            Step::Brain => {
                let hosted = self.hosted_available();
                match (hosted, i) {
                    (true, Some(0)) => {
                        let _ = self.req.send(Request::Command("/mode hosted".into()));
                        self.onboard_later(Step::Hotkey, 3.0);
                    }
                    (true, Some(1)) | (false, Some(0)) => self.onboard_goto(Step::Key),
                    _ => {
                        self.say("No problem: timers, maths, opening apps and finding files work offline. Add a key later with /key.", 7.0);
                        self.onboard_later(Step::Hotkey, 4.0);
                    }
                }
            }
            Step::Hotkey => {
                let Some(spec) = i.and_then(|i| HOTKEYS.get(i)).map(|s| s.to_string()) else {
                    return self.onboard_goto(Step::Autostart);
                };
                if win::register_hotkey(self.overlay.hwnd, &spec) {
                    self.set_cfg(|c| c.hotkey = spec.clone());
                    self.say(&format!("{spec} it is!"), 2.5);
                    self.onboard_later(Step::Autostart, 1.5);
                } else {
                    // put the old one back and ask again
                    win::register_hotkey(self.overlay.hwnd, &self.cfg.hotkey);
                    self.say(&format!("Another app already uses {spec}. Pick another?"), 4.0);
                    self.onboard_later(Step::Hotkey, 1.5);
                }
            }
            Step::Autostart => {
                if i == Some(0) && win::set_autostart(true) {
                    self.say("I'll start with Windows.", 2.5);
                }
                self.onboard_later(Step::Phone, 1.5);
            }
            Step::Phone => {
                if i == Some(0) {
                    if let Some(ob) = self.onboarding.as_mut() {
                        ob.phone_help = true;
                    }
                    let _ = self.req.send(Request::Command("/phone help".into()));
                }
                self.onboard_later(Step::Try, if i == Some(0) { 0.5 } else { 1.0 });
            }
            _ => {}
        }
    }

    /// The key bar was submitted: wait for the brain to check the key.
    pub(super) fn onboard_key_sent(&mut self) {
        if self.onboarding.as_ref().map(|o| o.step == Step::Key).unwrap_or(false) {
            if let Some(ob) = self.onboarding.as_mut() {
                ob.step = Step::AwaitKeyReply;
            }
            // if no reply comes, move on anyway
            self.onboard_later(Step::Hotkey, 20.0);
        }
    }

    /// The key bar was closed without a key.
    pub(super) fn onboard_skip_key(&mut self) {
        if self.onboarding.as_ref().map(|o| o.step == Step::Key).unwrap_or(false) {
            self.onboard_later(Step::Hotkey, 0.5);
        }
    }

    /// A reply arrived (the key check during the intro).
    pub(super) fn onboard_on_reply(&mut self) {
        if self.onboarding.as_ref().map(|o| o.step == Step::AwaitKeyReply).unwrap_or(false) {
            self.onboard_later(Step::Hotkey, 3.5);
        }
    }
}
