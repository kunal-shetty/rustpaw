//! The agent: local keyword parser first, then the Nemotron tool-calling loop.
//!
//! 1. Send the system prompt, the last 6 turns and the tool list.
//! 2. If the reply has tool_calls, run each tool in Rust. Each tool first plays a scene (the cat
//!    walks to the screen target and acts); the real action runs after the scene is done.
//! 3. Repeat, at most `max_steps` times, then show the final short reply in a bubble.

use crate::config::Config;
use crate::index::{parse_within, FileIndex};
use crate::llm::{Client, LlmError, Message};
use crate::local::{self, Local};
use crate::os::{self, App};
use crate::protocol::*;
use crate::safety::{self, check_path, display, risk_of, Risk};
use crate::store::{AuditEntry, CommandRecord, Store};
use crate::tools::{self, Plan};
use crate::vision;
use fx::EffectKind;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Matcher, Utf32Str};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, OnceCell};

/// How the brain reaches the UI thread.
pub trait UiSink: Send + Sync + 'static {
    fn send(&self, ev: UiEvent);
}

const HISTORY_TURNS: usize = 6;

pub struct Brain {
    pub(crate) cfg: RwLock<Config>,
    pub(crate) store: Arc<Store>,
    index: Arc<FileIndex>,
    pub(crate) ui: Arc<dyn UiSink>,
    pub(crate) client: RwLock<Client>,
    history: Mutex<Vec<Message>>,
    apps: OnceCell<Vec<App>>,
    pub(crate) home: PathBuf,
    pub(crate) phone: crate::phone_agent::PhoneLink,
    /// State of the command being handled (one at a time).
    pub(crate) turn: Mutex<Turn>,
}

/// Per-command bookkeeping.
#[derive(Default)]
pub(crate) struct Turn {
    /// ask_user was used (at most one question per command)
    pub asked: bool,
    pub tools: Vec<String>,
    pub last_mood: Option<Mood>,
}

/// The outcome of one tool call.
pub(crate) struct ToolResult {
    pub value: Value,
    pub ok: bool,
}

impl ToolResult {
    pub fn ok(v: Value) -> Self {
        ToolResult { value: v, ok: true }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        ToolResult { value: json!({ "ok": false, "error": msg.into() }), ok: false }
    }
}

/// The right client for the config: the user's own key, or the hosted free tier.
pub fn make_client(cfg: &Config) -> Client {
    let own = crate::secrets::api_key();
    if cfg.use_hosted(own.is_some()) {
        Client::new(&cfg.ai.hosted_url, crate::secrets::device_token())
    } else {
        Client::new(&cfg.ai.base_url, own)
    }
}

fn command_id() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{n:x}-{:x}", std::process::id())
}

/// Jobs done together worth celebrating with fireworks.
pub(crate) fn is_milestone(n: u64) -> bool {
    matches!(n, 10 | 50 | 100 | 250 | 500) || (n > 0 && n % 1000 == 0)
}

fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}...")
    } else {
        t
    }
}

pub fn system_prompt(home: &std::path::Path) -> String {
    let now = chrono::Local::now().format("%A %Y-%m-%d %H:%M");
    let desktop = os::desktop_dirs().first().map(|d| display(d)).unwrap_or_default();
    let downloads = dirs::download_dir().map(|d| display(&d)).unwrap_or_default();
    format!(
        "You are Rusty, a small orange pixel cat who lives on the user's Windows desktop. \
Reply in one or two short sentences, playful but clear. Prefer a tool over guessing. \
Never claim you did something a tool did not confirm. Ask one short question when the target is ambiguous. \
You cannot run shell commands or delete files. File changes are limited to the user's home folder.\n\
To find a file use find_file; it also reveals it (then='open' if the user wants it opened). \
To move several files, use wildcards in move_files paths (e.g. '{desktop}\\Screenshot*.png'). \
For summaries, call summarize_file then answer from its text in at most 6 short lines.\n\
For anything visible on screen (a button, a window, an icon, some text, \"go to X\", \"what's on my screen\") \
call look_at_screen: it finds the spot from a screenshot and you walk right up to it. Files on disk still use find_file.\n\
If the user mentions their phone (\"on my phone\", \"my phone's\"), use the phone_* tools: they control their Android phone over wireless debugging. \
If a request is ambiguous, call ask_user once with a short question instead of guessing.\n\
Now: {now}. Home: {}. Desktop: {desktop}. Downloads: {downloads}.",
        display(home)
    )
}

/// Commands that likely need several chained tool calls go to the larger model.
pub fn looks_multi_step(text: &str) -> bool {
    let l = text.to_lowercase();
    ["organise", "organize", "all ", "every", "each ", " and then", "clean up", "sort my", "tidy"].iter().any(|k| l.contains(k))
}

/// Pick the app whose name best matches `query`.
pub fn best_app<'a>(apps: &'a [App], query: &str) -> Option<&'a App> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let alias = match q.as_str() {
        "vscode" | "vs code" | "code" => "visual studio code",
        "chrome" => "google chrome",
        "edge" => "microsoft edge",
        "word" => "word",
        "excel" => "excel",
        "terminal" | "cmd" => "terminal",
        "files" | "explorer" | "file explorer" => "file explorer",
        "calc" => "calculator",
        "settings" => "settings",
        other => other,
    };
    let words: Vec<&str> = alias.split_whitespace().collect();
    // strict matches first: exact, contains, word prefixes, acronym
    let strict = |a: &App| -> Option<u32> {
        let n = a.name.to_lowercase();
        if n == alias {
            return Some(1000);
        }
        if n.starts_with(alias) {
            return Some(800 - n.len() as u32);
        }
        if n.contains(alias) {
            return Some(600 - n.len() as u32);
        }
        let nw: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if words.iter().all(|w| nw.iter().any(|x| x.starts_with(w))) {
            return Some(500 - n.len() as u32);
        }
        let acronym: String = nw.iter().filter_map(|w| w.chars().next()).collect();
        if alias.len() >= 2 && acronym == alias.replace(' ', "") {
            return Some(400);
        }
        None
    };
    if let Some(a) = apps.iter().filter_map(|a| strict(a).map(|s| (s, a))).max_by_key(|(s, _)| *s).map(|(_, a)| a) {
        return Some(a);
    }
    let mut m = Matcher::new(nucleo_matcher::Config::DEFAULT);
    let pat = Pattern::new(alias, CaseMatching::Ignore, Normalization::Smart, AtomKind::Fuzzy);
    let mut buf = Vec::new();
    let min = (alias.len() as u32) * 14;
    apps.iter()
        .filter_map(|a| pat.score(Utf32Str::new(&a.name, &mut buf), &mut m).filter(|s| *s >= min).map(|s| (s, a)))
        .max_by_key(|(s, _)| *s)
        .map(|(_, a)| a)
}

fn arg_str<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

fn fmt_duration(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min", (secs + 30) / 60)
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 {
            format!("{h} h")
        } else {
            format!("{h} h {m} min")
        }
    }
}

/// Match an answer ("2", "the second", "Resume_2024.pdf") to one of the options.
pub fn pick_option(answer: &str, options: &[String]) -> Option<usize> {
    let a = answer.trim().to_lowercase();
    let ordinals = [("1", "first"), ("2", "second"), ("3", "third"), ("4", "fourth")];
    for (i, (d, w)) in ordinals.iter().enumerate().take(options.len()) {
        if a == *d || a.contains(w) {
            return Some(i);
        }
    }
    if let Some(i) = options.iter().position(|o| o.to_lowercase() == a) {
        return Some(i);
    }
    options.iter().position(|o| {
        let o = o.to_lowercase();
        o.contains(&a) || a.contains(o.split(" (").next().unwrap_or(&o))
    })
}

pub const HELP: &str = "Things I can do:\n\
- find my resume / where is the tax pdf\n\
- open spotify / open leetcode / go to github.com\n\
- remind me in 25 min to stretch\n\
- what's 18% of 2400\n\
- move all screenshots on my desktop to a folder\n\
- what's in this pdf (after finding it)\n\
- point at the play button / go to the close button (I look at your screen)\n\
- open whatsapp on my phone / phone: volume up / lock my phone\n\
- undo\n\
Phone: /phone pair <ip:port> <code>, /phone connect, /phone\n\
Beta: /feedback <text>, /audit, /stats, /mode auto|byok|hosted, /intro, /update\n\
Settings: /look <thing>, /vision on|off, /key <nvidia key>, /model <id>, /models, /skin orange|black|gray|white|calico|siamese, /hat none|party|santa|crown|bow, /size 2-5, /settings, /clear, /sleep, /quit";

impl Brain {
    pub fn new(cfg: Config, store: Arc<Store>, index: Arc<FileIndex>, ui: Arc<dyn UiSink>) -> Arc<Self> {
        let client = make_client(&cfg);
        Arc::new(Brain {
            cfg: RwLock::new(cfg),
            store,
            index,
            ui,
            client: RwLock::new(client),
            history: Mutex::new(Vec::new()),
            apps: OnceCell::new(),
            home: safety::home(),
            phone: Default::default(),
            turn: Default::default(),
        })
    }

    /// For tests: a brain with a given client and home folder.
    pub fn with_client(cfg: Config, store: Arc<Store>, index: Arc<FileIndex>, ui: Arc<dyn UiSink>, client: Client, home: PathBuf) -> Arc<Self> {
        Arc::new(Brain {
            cfg: RwLock::new(cfg),
            store,
            index,
            ui,
            client: RwLock::new(client),
            history: Mutex::new(Vec::new()),
            apps: OnceCell::new(),
            home,
            phone: Default::default(),
            turn: Default::default(),
        })
    }

    pub fn config(&self) -> Config {
        self.cfg.read().unwrap().clone()
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// Serve requests from the UI, one command at a time.
    pub async fn run(self: Arc<Self>, mut rx: mpsc::UnboundedReceiver<Request>) {
        // warm the app list in the background so "open spotify" is instant
        let me = self.clone();
        tokio::spawn(async move {
            let _ = me.apps().await;
        });
        // reconnect the phone, send pending opt-in reports
        let me = self.clone();
        tokio::spawn(async move { me.startup_tasks().await });
        while let Some(req) = rx.recv().await {
            match req {
                Request::Command(text) => self.handle(&text).await,
                Request::Undo => self.undo().await,
                Request::ClearHistory => self.clear_history(),
                Request::ReloadConfig => {
                    let c = Config::load();
                    *self.client.write().unwrap() = make_client(&c);
                    *self.cfg.write().unwrap() = c;
                }
            }
        }
    }

    pub(crate) fn reply(&self, text: impl Into<String>, mood: Mood) {
        self.turn.lock().unwrap().last_mood = Some(mood);
        self.ui.send(UiEvent::Reply { text: text.into(), mood });
    }

    /// Log a tool action for the audit log viewer.
    pub(crate) fn audit(&self, tool: &str, summary: impl Into<String>, ok: bool) {
        self.turn.lock().unwrap().tools.push(tool.to_string());
        let e = AuditEntry { ts: now_ts(), tool: tool.to_string(), summary: summary.into(), ok };
        if let Err(err) = self.store.push_audit(&e) {
            crate::log(&format!("audit log failed: {err}"));
        }
    }

    async fn apps(&self) -> &Vec<App> {
        self.apps.get_or_init(|| async { tokio::task::spawn_blocking(os::list_apps).await.unwrap_or_default() }).await
    }

    /// Play a scene and wait until the cat has finished it.
    pub(crate) async fn play(&self, steps: Vec<Step>) {
        let (tx, rx) = oneshot::channel();
        self.ui.send(UiEvent::Scene(Scene::new(steps), tx));
        let _ = tokio::time::timeout(Duration::from_secs(25), rx).await;
    }

    async fn confirm(&self, plan: &Plan) -> bool {
        let (title, lines) = plan.describe();
        self.confirm_lines(title, lines).await
    }

    /// Show a confirm dialog listing exactly what will change.
    pub(crate) async fn confirm_lines(&self, title: String, lines: Vec<String>) -> bool {
        let (tx, rx) = oneshot::channel();
        self.ui.send(UiEvent::Confirm { title, lines, reply: tx });
        matches!(tokio::time::timeout(Duration::from_secs(120), rx).await, Ok(Ok(true)))
    }

    fn clear_history(&self) {
        self.history.lock().unwrap().clear();
        let _ = self.store.clear_history();
    }

    pub async fn handle(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if !text.starts_with("/key") {
            let _ = self.store.push_history(text);
        }
        *self.turn.lock().unwrap() = Turn::default();
        let started = Instant::now();
        let mut route = "model";
        let parsed = local::parse(text);
        // settings and slash commands aren't "commands" for the success-rate metric
        let counted = !text.starts_with('/') || matches!(parsed, Some(Local::Look(_)) | Some(Local::Phone(_)));
        let mut done = false;
        if let Some(l) = parsed {
            if self.run_local(l, text).await {
                route = "local";
                done = true;
            }
        }
        if !done {
            self.agent(text).await;
        }
        if counted {
            let t = std::mem::take(&mut *self.turn.lock().unwrap());
            let rec = CommandRecord { ts: now_ts(), route: route.into(), ok: t.last_mood != Some(Mood::Shrug), ms: started.elapsed().as_millis() as u64, tools: t.tools };
            crate::log(&format!("command route={} ok={} ms={} tools={:?}", rec.route, rec.ok, rec.ms, rec.tools));
            if self.store.counter("first_success_ts") == 0 && rec.ok {
                let _ = self.store.set_meta("first_success_ts", &now_ts().to_string());
            }
            let _ = self.store.push_command(&rec);
            if rec.ok && is_milestone(self.store.bump("successes")) {
                self.play(vec![Step::Effect(EffectKind::Fireworks)]).await;
            }
        }
    }

    /// Run a locally parsed command. Returns false if it should go to the model instead.
    async fn run_local(&self, l: Local, original: &str) -> bool {
        match l {
            Local::Answer(a) => self.reply(a, Mood::Neutral),
            Local::Timer { seconds, message } => {
                self.set_timer(seconds, &message).await;
                self.reply(format!("Hourglass set for {}.", fmt_duration(seconds)), Mood::Happy);
            }
            Local::OpenUrl(u) => {
                let r = self.open_url(&u).await;
                self.finish_local(r, "Opened!");
            }
            Local::Open(name) => {
                let found = best_app(self.apps().await, &name).cloned();
                if let Some(app) = found {
                    let r = self.launch(&app).await;
                    self.finish_local(r, &format!("Opened {}!", app.name));
                } else if let Some(site) = local::known_site(&name) {
                    let r = self.open_url(site).await;
                    self.finish_local(r, "Opened!");
                } else if self.client.read().unwrap().has_key() {
                    return false; // let the model work out what "open X" means
                } else {
                    let r = self.open_url(&local::normalize_url(&name)).await;
                    self.finish_local(r, "Opened!");
                }
            }
            Local::Find { query, then_open } => {
                let r = self.find_file(&json!({ "query": query, "then": if then_open { "open" } else { "reveal" } })).await;
                if r.value["found"] == json!(true) {
                    let name = r.value["best"]["name"].as_str().unwrap_or("it");
                    let place = r.value["best"]["folder_name"].as_str().unwrap_or("your files");
                    let verb = if then_open { "Opened" } else { "Found" };
                    self.reply(format!("{verb} {name} in {place}."), Mood::Happy);
                } else if self.client.read().unwrap().has_key() && !r.value["searched"].is_null() {
                    return false; // maybe the model can rephrase the search
                } else {
                    let msg = r.value["error"].as_str().map(String::from).unwrap_or_else(|| format!("I couldn't find \"{query}\"."));
                    self.reply(msg, Mood::Shrug);
                }
            }
            Local::Undo => self.undo().await,
            Local::Help => self.reply(HELP, Mood::Neutral),
            Local::SetKey(k) => self.set_key(&k).await,
            Local::SetModel(m) => {
                if m.is_empty() {
                    let c = self.config();
                    self.reply(format!("Fast model: {}\nSmart model: {}", c.ai.model_fast, c.ai.model_smart), Mood::Neutral);
                } else {
                    let mut c = self.cfg.write().unwrap();
                    c.ai.model_fast = m.clone();
                    let _ = c.save();
                    drop(c);
                    self.reply(format!("I'll think with {m} now."), Mood::Happy);
                }
            }
            Local::Models => {
                let client = self.client.read().unwrap().clone();
                match client.list_models().await {
                    Ok(ms) => {
                        let mut list: Vec<String> = ms.into_iter().filter(|m| m.to_lowercase().contains("nemotron")).collect();
                        list.sort();
                        let body = if list.is_empty() { "No Nemotron models on this endpoint.".to_string() } else { list.join("\n") };
                        self.reply(format!("Nemotron models:\n{body}"), Mood::Neutral);
                    }
                    Err(e) => self.reply(format!("Couldn't list models: {e}."), Mood::Shrug),
                }
            }
            Local::Clear => {
                self.clear_history();
                self.reply("History cleared. Fresh start!", Mood::Happy);
            }
            Local::Settings => self.ui.send(UiEvent::Ui(UiCommand::OpenSettings)),
            Local::Skin(s) => {
                self.update_cfg(|c| c.cat.skin = s.clone());
                self.ui.send(UiEvent::Ui(UiCommand::Skin(s)));
            }
            Local::Hat(h) => {
                self.update_cfg(|c| c.cat.hat = h.clone());
                self.ui.send(UiEvent::Ui(UiCommand::Hat(h)));
            }
            Local::Size(n) => {
                let n = n.clamp(2, 5);
                self.update_cfg(|c| c.cat.size = n);
                self.ui.send(UiEvent::Ui(UiCommand::Size(n)));
            }
            Local::Effect(name) => match EffectKind::from_name(&name) {
                Some(k) => self.ui.send(UiEvent::Ui(UiCommand::Effect(k))),
                None => {
                    let names: Vec<&str> = EffectKind::ALL.iter().map(|k| k.name()).collect();
                    self.reply(format!("Effects: {}", names.join(", ")), Mood::Neutral)
                }
            },
            Local::Sleep => self.ui.send(UiEvent::Ui(UiCommand::Sleep)),
            Local::Wake => self.ui.send(UiEvent::Ui(UiCommand::Wake)),
            Local::Quit => self.ui.send(UiEvent::Ui(UiCommand::Quit)),
            Local::Look(what) => {
                if what.trim().is_empty() {
                    self.reply("Tell me what to look for, like /look the play button.", Mood::Neutral);
                } else {
                    self.ui.send(UiEvent::Thinking(true));
                    let r = self.look(Some(&what), None, true).await;
                    self.ui.send(UiEvent::Thinking(false));
                    if r.value["found"] == json!(true) {
                        let what_is = r.value["what"].as_str().filter(|s| !s.is_empty()).unwrap_or(&what).to_string();
                        self.reply(format!("Here: {what_is}."), Mood::Happy);
                    } else {
                        self.reply(r.value["error"].as_str().unwrap_or("I couldn't spot that.").to_string(), Mood::Shrug);
                    }
                }
            }
            Local::Vision(v) => match v {
                Some(on) => {
                    self.update_cfg(|c| c.ai.screen_vision = if on { "on".into() } else { "off".into() });
                    let msg = if on { "Eyes open! I'll look at your screen when you ask about something on it." } else { "Eyes closed. I won't look at your screen." };
                    self.reply(msg, Mood::Happy);
                }
                None => {
                    let c = self.config();
                    self.reply(format!("Screen vision: {} (model {}). Use /vision on or /vision off.", c.ai.screen_vision, c.ai.model_vision), Mood::Neutral);
                }
            },
            Local::Phone(cmd) => return self.run_phone_local(cmd, original).await,
            Local::Feedback(text) => self.feedback(&text).await,
            Local::Audit => self.show_audit(),
            Local::Stats => self.show_stats(),
            Local::Mode(m) => self.set_mode(&m).await,
            Local::Intro => self.ui.send(UiEvent::Ui(UiCommand::Intro)),
            Local::Update => self.ui.send(UiEvent::Ui(UiCommand::CheckUpdate)),
        }
        true
    }

    fn show_audit(&self) {
        let entries = self.store.recent_audit(15);
        if entries.is_empty() {
            return self.reply("Nothing in the activity log yet.", Mood::Neutral);
        }
        let mut lines = vec!["Activity log (newest first):".to_string()];
        for e in entries {
            let when = chrono::DateTime::from_timestamp(e.ts, 0).map(|d| d.with_timezone(&chrono::Local).format("%d %b %H:%M").to_string()).unwrap_or_default();
            lines.push(format!("{when} {} {}", if e.ok { "ok" } else { "x " }, short(&e.summary, 34)));
        }
        lines.push("Undo the last file change with: undo".into());
        self.reply(lines.join("\n"), Mood::Neutral);
    }

    pub fn stats_text(&self) -> String {
        let week = self.store.stats_since(now_ts() - 7 * 86_400);
        let all = self.store.stats_since(0);
        let sessions = self.store.counter("sessions");
        let crashes = self.store.counter("crashes");
        let crash_free = if sessions == 0 { 100.0 } else { 100.0 * (sessions.saturating_sub(crashes)) as f32 / sessions as f32 };
        let ram = os::process_ram_mb().map(|m| format!("{m:.1} MB")).unwrap_or_else(|| "?".into());
        format!(
            "Last 7 days: {} commands, {:.0}% done without a shrug.\n\
Median reply {} ms (model {} ms), {:.0}% handled offline.\n\
All time: {} commands, {:.0}% success.\n\
Crash-free sessions: {crash_free:.0}% of {sessions}. RAM now: {ram}.",
            week.commands,
            week.success_rate * 100.0,
            week.median_ms,
            week.median_model_ms,
            week.local_share * 100.0,
            all.commands,
            all.success_rate * 100.0,
        )
    }

    fn show_stats(&self) {
        self.reply(self.stats_text(), Mood::Neutral);
    }

    async fn set_mode(&self, m: &str) {
        let m = match m.trim() {
            "own" | "key" | "mine" | "nvidia" => "byok",
            "cloud" | "free" | "rustpaw" => "hosted",
            other => other,
        };
        if !m.is_empty() {
            if !["auto", "byok", "hosted"].contains(&m) {
                return self.reply("Modes: auto (your key if set, else the free tier), own (your key only), cloud (the free tier).", Mood::Neutral);
            }
            if m == "hosted" && self.config().ai.hosted_url.trim().is_empty() {
                return self.reply("This build has no Rustpaw cloud set up, so use your own key: /key nvapi-...", Mood::Shrug);
            }
            self.update_cfg(|c| c.ai.mode = m.to_string());
            let c = make_client(&self.config());
            *self.client.write().unwrap() = c;
        }
        let cfg = self.config();
        let hosted = cfg.use_hosted(crate::secrets::api_key().is_some());
        let mut msg = format!("Mode: {}. I think with {}.", cfg.ai.mode, if hosted { "the free Rustpaw cloud" } else { "your own NVIDIA key" });
        if hosted {
            if let Some(t) = crate::secrets::device_token() {
                if let Ok((used, limit)) = crate::hosted::quota(&cfg.ai.hosted_url, &t).await {
                    msg.push_str(&format!(" Today: {used} of {limit} free commands."));
                }
            }
        }
        self.reply(msg, Mood::Neutral);
    }

    async fn feedback(&self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return self.reply("Tell me what to pass on, like: /feedback the cat walked off my second screen", Mood::Neutral);
        }
        let cfg = self.config();
        let week = self.store.stats_since(now_ts() - 7 * 86_400);
        let body = json!({
            "text": text,
            "app_version": crate::hosted::APP_VERSION,
            "os": std::env::consts::OS,
            "stats": { "commands_7d": week.commands, "success_rate_7d": week.success_rate, "median_ms_7d": week.median_ms },
        });
        let base = cfg.ai.hosted_url.clone();
        let sent = if base.trim().is_empty() {
            Err("no cloud".to_string())
        } else {
            match crate::hosted::ensure_device_token(&base).await {
                Ok(t) => crate::hosted::send_feedback(&base, &t, &body).await,
                Err(e) => Err(e),
            }
        };
        match sent {
            Ok(()) => {
                self.audit("feedback", format!("sent feedback: {}", short(text, 30)), true);
                self.reply("Thanks! Your feedback is on its way to the Rustpaw team.", Mood::Happy);
            }
            Err(e) => {
                let path = crate::config::data_dir().join("feedback.jsonl");
                let line = format!("{}\n", json!({ "ts": now_ts(), "body": body }));
                let saved = std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
                crate::log(&format!("feedback not sent ({e}), saved locally: {}", saved.is_ok()));
                self.reply(format!("I couldn't send it right now, so I saved it in {}. Thanks!", display(&path)), Mood::Neutral);
            }
        }
    }

    /// Once at startup: reconnect the phone and send opt-in reports.
    async fn startup_tasks(&self) {
        let cfg = self.config();
        if cfg.phone.enabled && !cfg.phone.device.is_empty() {
            let _ = self.phone_device(false).await;
        }
        let base = cfg.ai.hosted_url.clone();
        if base.trim().is_empty() {
            return;
        }
        let crash = crate::config::data_dir().join("crash").join("last_crash.txt");
        if cfg.privacy.crash_reports && crash.exists() {
            if let (Ok(report), Ok(t)) = (std::fs::read_to_string(&crash), crate::hosted::ensure_device_token(&base).await) {
                let body = json!({ "app_version": crate::hosted::APP_VERSION, "report": short(&report, 8000) });
                if crate::hosted::send_crash(&base, &t, &body).await.is_ok() {
                    let _ = std::fs::rename(&crash, crash.with_extension("sent.txt"));
                }
            }
        }
        if cfg.privacy.telemetry {
            let last = self.store.meta("heartbeat_ts").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            if now_ts() - last > 20 * 3600 {
                if let Ok(t) = crate::hosted::ensure_device_token(&base).await {
                    let day = self.store.stats_since(now_ts() - 86_400);
                    let body = json!({
                        "app_version": crate::hosted::APP_VERSION,
                        "sessions": self.store.counter("sessions"),
                        "crashes": self.store.counter("crashes"),
                        "commands_24h": day.commands,
                        "success_rate_24h": day.success_rate,
                        "median_ms_24h": day.median_ms,
                        "ram_mb": os::process_ram_mb(),
                    });
                    if crate::hosted::send_heartbeat(&base, &t, &body).await.is_ok() {
                        let _ = self.store.set_meta("heartbeat_ts", &now_ts().to_string());
                    }
                }
            }
        }
    }

    fn finish_local(&self, r: ToolResult, ok_text: &str) {
        if r.ok {
            self.reply(ok_text, Mood::Happy);
        } else {
            self.reply(r.value["error"].as_str().unwrap_or("That didn't work.").to_string(), Mood::Shrug);
        }
    }

    pub(crate) fn update_cfg(&self, f: impl FnOnce(&mut Config)) {
        let mut c = self.cfg.write().unwrap();
        f(&mut c);
        let _ = c.save();
    }

    async fn set_key(&self, key: &str) {
        if let Err(e) = crate::secrets::set_api_key(key) {
            self.reply(format!("Couldn't save the key to the keychain: {e}"), Mood::Shrug);
            return;
        }
        let cfg = self.config();
        *self.client.write().unwrap() = make_client(&cfg);
        if key.trim().is_empty() {
            self.reply("Key removed from the keychain.", Mood::Neutral);
            return;
        }
        let client = Client::new(&cfg.ai.base_url, crate::secrets::api_key());
        match tokio::time::timeout(Duration::from_secs(10), client.list_models()).await {
            Ok(Ok(_)) => self.reply("Key saved in your keychain. My brain is on!", Mood::Happy),
            Ok(Err(LlmError::Auth)) => self.reply("Saved, but NVIDIA rejected that key. Check it at build.nvidia.com.", Mood::Shrug),
            _ => self.reply("Key saved. I couldn't reach the API to check it yet.", Mood::Neutral),
        }
    }

    async fn undo(&self) {
        let batch = match self.store.pop_undo() {
            Ok(Some(b)) => b,
            Ok(None) => return self.reply("Nothing to undo.", Mood::Neutral),
            Err(e) => return self.reply(format!("Undo failed: {e}"), Mood::Shrug),
        };
        let label = batch.label.clone();
        self.play(vec![Step::Effect(EffectKind::Poof)]).await;
        let r = tokio::task::spawn_blocking(move || tools::undo(&batch)).await;
        self.audit("undo", format!("undid: {label}"), matches!(r, Ok(Ok(_))));
        match r {
            Ok(Ok(n)) => self.reply(format!("Undone ({label}): put back {n} item{}.", if n == 1 { "" } else { "s" }), Mood::Happy),
            Ok(Err(e)) => self.reply(format!("Undo failed: {e}"), Mood::Shrug),
            Err(e) => self.reply(format!("Undo failed: {e}"), Mood::Shrug),
        }
    }

    // ---------- the model loop ----------

    /// The client for the next model call, registering with the hosted tier on first use.
    async fn ready_client(&self) -> Result<Client, String> {
        let cfg = self.config();
        let client = self.client.read().unwrap().clone();
        if client.has_key() {
            return Ok(client);
        }
        if cfg.use_hosted(crate::secrets::api_key().is_some()) {
            crate::hosted::ensure_device_token(&cfg.ai.hosted_url).await?;
            let c = make_client(&cfg);
            *self.client.write().unwrap() = c.clone();
            return Ok(c);
        }
        Err("I need an NVIDIA API key for that. Get one at build.nvidia.com, then type /key nvapi-...".into())
    }

    async fn agent(&self, text: &str) {
        let cfg = self.config();
        self.ui.send(UiEvent::Thinking(true));
        let client = match self.ready_client().await {
            Ok(c) => c.for_command(&command_id()),
            Err(e) => {
                self.ui.send(UiEvent::Thinking(false));
                self.reply(e, Mood::Neutral);
                return;
            }
        };
        let mut messages = vec![Message::system(system_prompt(&self.home))];
        messages.extend(self.history.lock().unwrap().iter().cloned());
        messages.push(Message::user(text));
        let mut model = if looks_multi_step(text) { cfg.ai.model_smart.clone() } else { cfg.ai.model_fast.clone() };
        let tools = tools::definitions_for(self.phone_offered());
        let timeout = Duration::from_secs(cfg.ai.timeout_secs.max(3));
        let mut any_ok = false;
        let mut any_failed = false;
        let ui = self.ui.clone();
        let mut on_text = move |t: &str| ui.send(UiEvent::Partial(t.to_string()));

        for _step in 0..cfg.ai.max_steps.max(1) {
            let call = if cfg.ai.stream { client.chat_stream(&model, &messages, &tools, timeout, &mut on_text).await } else { client.chat(&model, &messages, &tools, timeout).await };
            let reply = match call {
                Ok(m) => m,
                Err(e) => {
                    crate::log(&format!("model error: {e}"));
                    self.ui.send(UiEvent::Thinking(false));
                    let msg = match e {
                        LlmError::Timeout => "That took too long, my whiskers timed out. Try again?".to_string(),
                        LlmError::Auth if cfg.use_hosted(crate::secrets::api_key().is_some()) => {
                            // the device token was revoked or the server reset: register again next time
                            let _ = crate::secrets::set_device_token("");
                            *self.client.write().unwrap() = make_client(&cfg);
                            "Rustpaw cloud didn't know me. Try again and I'll sign in fresh.".to_string()
                        }
                        LlmError::Auth => "NVIDIA rejected my API key. Set a new one with /key.".to_string(),
                        LlmError::RateLimited => "I'm being rate limited. Give me a minute.".to_string(),
                        LlmError::Quota(m) => format!("{m} Add your own free NVIDIA key with /key for unlimited commands."),
                        other => format!("I couldn't reach my brain ({other})."),
                    };
                    self.reply(msg, Mood::Shrug);
                    return;
                }
            };
            let calls = reply.tool_calls.clone().unwrap_or_default();
            if calls.is_empty() {
                self.ui.send(UiEvent::Thinking(false));
                let answer = reply.content.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Done!".into());
                self.remember(text, &answer);
                let mood = if any_ok { Mood::Happy } else if any_failed { Mood::Shrug } else { Mood::Neutral };
                self.reply(answer, mood);
                return;
            }
            messages.push(reply);
            for call in calls {
                let args: Value = serde_json::from_str(&call.function.arguments).unwrap_or(json!({}));
                crate::log(&format!("tool {} {}", call.function.name, call.function.arguments));
                let r = self.run_tool(&call.function.name, &args).await;
                any_ok |= r.ok;
                if !r.ok {
                    any_failed = true;
                    // escalate to the larger model after a failed step
                    model = cfg.ai.model_smart.clone();
                }
                messages.push(Message::tool(&call.id, r.value.to_string()));
            }
        }
        self.ui.send(UiEvent::Thinking(false));
        let msg = if any_ok { "Done, though that took me a few tries." } else { "I got a bit lost on that one. Can you say it another way?" };
        self.remember(text, msg);
        self.reply(msg, if any_ok { Mood::Happy } else { Mood::Shrug });
    }

    fn remember(&self, user: &str, assistant: &str) {
        let mut h = self.history.lock().unwrap();
        h.push(Message::user(user));
        h.push(Message::assistant(assistant));
        let keep = HISTORY_TURNS * 2;
        if h.len() > keep {
            let cut = h.len() - keep;
            h.drain(..cut);
        }
    }

    async fn run_tool(&self, name: &str, args: &Value) -> ToolResult {
        if risk_of(name) == Risk::NotOffered {
            return ToolResult::err(format!("{name} is not available"));
        }
        if name.starts_with("phone_") {
            return self.phone_tool(name, args).await;
        }
        match name {
            "ask_user" => self.ask_user(args).await,
            "find_file" => self.find_file(args).await,
            "open_file" | "reveal_file" => {
                let Some(p) = arg_str(args, "path") else { return ToolResult::err("path is required") };
                self.open_path(p, name == "reveal_file").await
            }
            "open_app" => {
                let Some(n) = arg_str(args, "name") else { return ToolResult::err("name is required") };
                match best_app(self.apps().await, n).cloned() {
                    Some(app) => self.launch(&app).await,
                    None => match local::known_site(n) {
                        Some(url) => self.open_url(url).await,
                        None => ToolResult::err(format!("no installed app matches '{n}'")),
                    },
                }
            }
            "open_url" => {
                let Some(u) = arg_str(args, "url") else { return ToolResult::err("url is required") };
                self.open_url(&local::normalize_url(u)).await
            }
            "summarize_file" => {
                let Some(p) = arg_str(args, "path") else { return ToolResult::err("path is required") };
                self.summarize(p).await
            }
            "set_timer" | "remind" => {
                let minutes = args.get("minutes").and_then(|m| m.as_f64()).unwrap_or(0.0);
                if !(minutes > 0.0 && minutes <= 24.0 * 60.0) {
                    return ToolResult::err("minutes must be between 0 and 1440");
                }
                let msg = arg_str(args, "message").unwrap_or("Time's up!").to_string();
                let secs = (minutes * 60.0).round() as u64;
                self.set_timer(secs, &msg).await;
                ToolResult::ok(json!({ "ok": true, "timer_set_for": fmt_duration(secs), "message": msg }))
            }
            "create_folder" | "move_files" | "rename_file" => self.change_files(name, args).await,
            "look_at_screen" => {
                let target = arg_str(args, "target");
                let question = arg_str(args, "question");
                if target.is_none() && question.is_none() {
                    return ToolResult::err("give a target or a question");
                }
                let go = arg_str(args, "then").map(|t| t != "none").unwrap_or(true);
                self.look(target, question, go && target.is_some()).await
            }
            _ => ToolResult::err(format!("unknown tool {name}")),
        }
    }

    /// One clarifying question per command.
    async fn ask_user(&self, args: &Value) -> ToolResult {
        let Some(q) = arg_str(args, "question") else { return ToolResult::err("question is required") };
        let options: Vec<String> = args.get("options").and_then(|o| o.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).take(4).collect()).unwrap_or_default();
        match self.ask(q, options).await {
            Some(a) => ToolResult::ok(json!({ "answer": a })),
            None => ToolResult { value: json!({ "answer": null, "error": "the user didn't answer; make a sensible choice or stop" }), ok: false },
        }
    }

    /// Ask the user a question in the bar. `None` if they already got one this command, or
    /// didn't answer.
    pub(crate) async fn ask(&self, question: &str, options: Vec<String>) -> Option<String> {
        {
            let mut t = self.turn.lock().unwrap();
            if t.asked {
                return None;
            }
            t.asked = true;
        }
        self.ui.send(UiEvent::Thinking(false));
        let (tx, rx) = oneshot::channel();
        self.ui.send(UiEvent::Ask { question: question.to_string(), options, reply: tx });
        let answer = match tokio::time::timeout(Duration::from_secs(120), rx).await {
            Ok(Ok(Some(a))) if !a.trim().is_empty() => Some(a.trim().to_string()),
            _ => None,
        };
        self.ui.send(UiEvent::Thinking(answer.is_some()));
        answer
    }

    /// Screen vision is opt-in: ask once, remember the answer.
    pub(crate) async fn vision_allowed(&self) -> bool {
        let c = self.config();
        match c.ai.screen_vision.as_str() {
            "on" => true,
            "off" => false,
            _ => {
                let (tx, rx) = oneshot::channel();
                self.ui.send(UiEvent::Confirm {
                    title: "Can I look at your screen?".into(),
                    lines: vec![
                        "I'd send a screenshot (of this screen".into(),
                        "or your phone's) to NVIDIA's".into(),
                        format!("vision model ({})", c.ai.model_vision.rsplit('/').next().unwrap_or("")),
                        "to find things on it. Nothing is".into(),
                        "saved. Turn off any time: /vision off".into(),
                    ],
                    reply: tx,
                });
                let yes = matches!(tokio::time::timeout(Duration::from_secs(120), rx).await, Ok(Ok(true)));
                self.update_cfg(|c| c.ai.screen_vision = if yes { "on".into() } else { "off".into() });
                yes
            }
        }
    }

    /// Look at the screen for `target` (and/or answer `question`); walk to it when `go`.
    async fn look(&self, target: Option<&str>, question: Option<&str>, go: bool) -> ToolResult {
        let (client, cfg) = (self.client.read().unwrap().clone(), self.config());
        if !client.has_key() {
            return ToolResult::err("I need an NVIDIA API key to see. Type /key nvapi-...");
        }
        if !self.vision_allowed().await {
            return ToolResult::err("Screen vision is off. Turn it on with /vision on.");
        }
        let model = cfg.ai.model_vision.clone();
        let timeout = Duration::from_secs(cfg.ai.timeout_secs.max(30));
        let (dl, dt, dw, dh) = vision::desktop_rect();
        let shot = match tokio::task::spawn_blocking(move || vision::shot(dl, dt, dw, dh, 1280)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return ToolResult::err(e),
            Err(_) => return ToolResult::err("screen capture failed"),
        };
        let ask = |shot: vision::Shot, prompt: String| {
            let (client, model) = (client.clone(), model.clone());
            async move {
                let reply = client.vision(&model, &shot.jpeg_b64, &prompt, timeout).await;
                (shot, reply)
            }
        };
        let prompt = vision::prompt(target, question, shot.w, shot.h, false);
        let (shot, reply) = ask(shot, prompt).await;
        let text = match reply {
            Ok(t) => t,
            Err(e) => {
                crate::log(&format!("vision error: {e}"));
                return ToolResult::err(match e {
                    LlmError::Timeout => "Looking took too long. Try again?".to_string(),
                    LlmError::Auth => "NVIDIA rejected my key. Set a new one with /key.".to_string(),
                    other => format!("I couldn't see ({other}). Check the vision model with /vision."),
                });
            }
        };
        crate::log(&format!("vision: {}", text.chars().take(300).collect::<String>()));
        let Some(seen) = vision::parse_seen(&text, shot.w, shot.h) else {
            // no JSON: treat it as a plain answer about the screen
            let t = crate::llm::strip_thinking(&text);
            return ToolResult { value: json!({ "found": false, "answer": t }), ok: question.is_some() };
        };
        if target.is_none() || !seen.found {
            if target.is_some() {
                self.play(vec![Step::Effect(EffectKind::Question)]).await;
            }
            let err = if target.is_some() { format!("I couldn't spot that on screen{}.", if seen.what.is_empty() { String::new() } else { format!(" (I see {})", seen.what) }) } else { String::new() };
            return ToolResult { value: json!({ "found": seen.found, "what": seen.what, "answer": seen.answer, "error": err }), ok: target.is_none() };
        }
        let (mut x, mut y) = shot.to_screen(seen.x, seen.y);
        let mut what = seen.what.clone();
        // second look: a full-resolution crop around the first guess
        if shot.src_w > shot.w as i32 + 8 {
            let side = 480.min(dw).min(dh);
            let cl = (x - side / 2).clamp(dl, dl + dw - side);
            let ct = (y - side / 2).clamp(dt, dt + dh - side);
            if let Ok(Ok(crop)) = tokio::task::spawn_blocking(move || vision::shot(cl, ct, side, side, side as usize)).await {
                let prompt = vision::prompt(target, None, crop.w, crop.h, true);
                let (crop, reply) = ask(crop, prompt).await;
                if let Some(fine) = reply.ok().and_then(|t| vision::parse_seen(&t, crop.w, crop.h)).filter(|s| s.found) {
                    (x, y) = crop.to_screen(fine.x, fine.y);
                    if !fine.what.is_empty() {
                        what = fine.what;
                    }
                }
            }
        }
        if go {
            let spot = Target { x, y, kind: TargetKind::Point };
            self.play(vec![
                Step::WalkTo(spot),
                Step::PawTap,
                Step::EffectAt(EffectKind::Glint, x, y),
                Step::EffectAt(EffectKind::PawRipple, x, y),
                Step::Wait(2500),
                Step::CarryBack { count: 0 },
            ])
            .await;
        }
        ToolResult::ok(json!({ "found": true, "x": x, "y": y, "what": what, "answer": seen.answer }))
    }

    async fn set_timer(&self, seconds: u64, message: &str) {
        self.audit("set_timer", format!("timer {} \"{}\"", fmt_duration(seconds), short(message, 24)), true);
        self.ui.send(UiEvent::Timer { seconds, message: message.to_string() });
    }

    async fn find_file(&self, args: &Value) -> ToolResult {
        let Some(query) = arg_str(args, "query").map(String::from) else { return ToolResult::err("query is required") };
        let kind = arg_str(args, "kind").map(String::from);
        let within = arg_str(args, "modified_within").and_then(parse_within);
        let then = arg_str(args, "then").unwrap_or("reveal").to_string();
        let idx = self.index.clone();
        let q = query.clone();
        let hits = tokio::task::spawn_blocking(move || idx.search(&q, kind.as_deref(), within, 5)).await.unwrap_or_default();
        if hits.is_empty() {
            self.play(vec![Step::Effect(EffectKind::SmokePuff)]).await;
            let note = if self.index.is_scanning() { " (I'm still indexing your files, try again in a minute)" } else { "" };
            return ToolResult { value: json!({ "found": false, "searched": query, "error": format!("I couldn't find \"{query}\"{note}.") }), ok: false };
        }
        let mut best = hits[0].clone();
        // two near-equal matches with different names: ask which one (once per command)
        let close: Vec<&crate::index::Hit> = hits.iter().filter(|h| h.score * 100 >= hits[0].score * 97).take(4).collect();
        if close.len() >= 2 && close.iter().any(|h| h.name != hits[0].name) {
            let options: Vec<String> = close.iter().map(|h| format!("{} ({})", h.name, PathBuf::from(&h.path).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default())).collect();
            if let Some(answer) = self.ask(&format!("I found {} like that. Which one?", close.len()), options.clone()).await {
                if let Some(i) = pick_option(&answer, &options) {
                    best = close[i].clone();
                }
            }
        }
        let path = PathBuf::from(&best.path);
        let p2 = path.clone();
        let target = tokio::task::spawn_blocking(move || os::locate(&p2)).await.unwrap_or_else(|_| os::taskbar_target());
        self.play(vec![Step::WalkTo(target), Step::Pounce, Step::Effect(EffectKind::Glint), Step::CarryBack { count: 1 }]).await;
        let action = match then.as_str() {
            "open" => os::shell_open(&best.path),
            "none" => Ok(()),
            _ => {
                let p = path.clone();
                tokio::task::spawn_blocking(move || os::reveal(&p)).await.unwrap_or(Err("reveal failed".into()))
            }
        };
        let folder_name = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut v = json!({
            "found": true,
            "best": { "path": best.path, "name": best.name, "folder_name": folder_name, "modified": best.modified, "is_folder": best.folder },
            "others": hits.iter().filter(|h| h.path != best.path).map(|h| json!({"path": h.path, "modified": h.modified})).collect::<Vec<_>>(),
            "action": then,
            "target": target,
        });
        self.audit("find_file", format!("{} {}", if then == "open" { "opened" } else { "found" }, best.name), action.is_ok());
        if let Err(e) = action {
            v["action_error"] = json!(e);
        }
        ToolResult::ok(v)
    }

    async fn open_path(&self, p: &str, reveal: bool) -> ToolResult {
        let path = match check_path(&safety::resolve_user_path(p, &self.home), &self.home) {
            Ok(p) => p,
            Err(e) => return ToolResult::err(e),
        };
        if !path.exists() {
            return ToolResult::err(format!("{} doesn't exist", display(&path)));
        }
        let p2 = path.clone();
        let target = tokio::task::spawn_blocking(move || os::locate(&p2)).await.unwrap_or_else(|_| os::taskbar_target());
        self.play(vec![Step::WalkTo(target), Step::PawTap, Step::Effect(EffectKind::SparkleBurst)]).await;
        let disp = display(&path);
        let r = if reveal { tokio::task::spawn_blocking(move || os::reveal(&path)).await.unwrap_or(Err("failed".into())) } else { os::shell_open(&disp) };
        self.audit(if reveal { "reveal_file" } else { "open_file" }, format!("{} {}", if reveal { "showed" } else { "opened" }, short(&disp, 40)), r.is_ok());
        match r {
            Ok(()) => ToolResult::ok(json!({ "ok": true, "path": disp, "target": target })),
            Err(e) => ToolResult::err(e),
        }
    }

    async fn launch(&self, app: &App) -> ToolResult {
        let target = os::taskbar_target();
        self.play(vec![Step::WalkTo(target), Step::PawTap, Step::Effect(EffectKind::SparkleBurst)]).await;
        let r = os::shell_open(&app.launch);
        self.audit("open_app", format!("opened {}", app.name), r.is_ok());
        match r {
            Ok(()) => ToolResult::ok(json!({ "ok": true, "opened": app.name, "target": target })),
            Err(e) => ToolResult::err(e),
        }
    }

    async fn open_url(&self, url: &str) -> ToolResult {
        let lower = url.to_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return ToolResult::err("only http and https links can be opened");
        }
        self.play(vec![Step::PawTap, Step::Effect(EffectKind::PortalSwirl), Step::Wait(500)]).await;
        let r = os::shell_open(url);
        self.audit("open_url", format!("opened {}", short(url, 40)), r.is_ok());
        match r {
            Ok(()) => ToolResult::ok(json!({ "ok": true, "opened": url })),
            Err(e) => ToolResult::err(e),
        }
    }

    async fn summarize(&self, p: &str) -> ToolResult {
        let path = match check_path(&safety::resolve_user_path(p, &self.home), &self.home) {
            Ok(p) => p,
            Err(e) => return ToolResult::err(e),
        };
        if !path.is_file() {
            return ToolResult::err(format!("{} isn't a file I can read", display(&path)));
        }
        self.play(vec![Step::Read]).await;
        self.audit("summarize_file", format!("read {} (text sent to the model)", short(&display(&path), 40)), true);
        let p2 = path.clone();
        match tokio::task::spawn_blocking(move || crate::docs::extract(&p2)).await {
            Ok(Ok(e)) => ToolResult::ok(json!({ "file": display(&path), "pages_read": e.pages, "truncated": e.truncated, "text": e.text })),
            Ok(Err(e)) => ToolResult::err(e.to_string()),
            Err(e) => ToolResult::err(e.to_string()),
        }
    }

    async fn change_files(&self, name: &str, args: &Value) -> ToolResult {
        let home = self.home.clone();
        let a = args.clone();
        let n = name.to_string();
        let plan = tokio::task::spawn_blocking(move || match n.as_str() {
            "move_files" => {
                let paths: Vec<String> = match a.get("paths") {
                    Some(Value::Array(xs)) => xs.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                    Some(Value::String(s)) => vec![s.clone()],
                    _ => vec![],
                };
                if paths.is_empty() {
                    return Err("paths is required".to_string());
                }
                tools::plan_move(&paths, arg_str(&a, "dest").ok_or("dest is required")?, &home)
            }
            "rename_file" => tools::plan_rename(arg_str(&a, "path").ok_or("path is required")?, arg_str(&a, "new_name").ok_or("new_name is required")?, &home),
            _ => tools::plan_create(arg_str(&a, "parent").ok_or("parent is required")?, arg_str(&a, "name").ok_or("name is required")?, &home),
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let plan = match plan {
            Ok(p) => p,
            Err(e) => return ToolResult::err(e),
        };
        if self.config().needs_confirm(name) && !self.confirm(&plan).await {
            self.audit(name, format!("declined: {}", plan.describe().0), false);
            self.play(vec![Step::Effect(EffectKind::SmokePuff)]).await;
            return ToolResult { value: json!({ "ok": false, "declined": true, "error": "the user said no" }), ok: false };
        }
        // scene: for moves, carry icons one by one while the files move
        let scene = match &plan {
            Plan::Move { files, dest, .. } => {
                let (src, dst) = {
                    let f = files[0].clone();
                    let d = dest.clone();
                    tokio::task::spawn_blocking(move || (os::locate(&f), os::locate(&d))).await.unwrap_or((os::taskbar_target(), os::taskbar_target()))
                };
                let dst = if (dst.x - src.x).abs() < 80 { Target { x: dst.x + 160, ..dst } } else { dst };
                let mut steps = Vec::new();
                for _ in 0..files.len().min(3) {
                    steps.extend([Step::WalkTo(src), Step::Pounce, Step::WalkTo(dst), Step::Effect(EffectKind::PickupPop)]);
                }
                if files.len() >= 3 {
                    // a real tidy-up: bubbles and a rainbow
                    steps.extend([Step::Effect(EffectKind::Bubbles), Step::Effect(EffectKind::Rainbow)]);
                }
                steps
            }
            _ => vec![Step::PawTap, Step::Effect(EffectKind::SparkleBurst)],
        };
        let p2 = plan.clone();
        let (_, applied) = tokio::join!(self.play(scene), tokio::task::spawn_blocking(move || p2.apply()));
        match applied {
            Ok(Ok(batch)) => {
                let label = batch.label.clone();
                if let Err(e) = self.store.push_undo(&batch) {
                    crate::log(&format!("undo log failed: {e}"));
                }
                self.audit(name, label.clone(), true);
                ToolResult::ok(json!({ "ok": true, "done": label, "undo": "say 'undo' to reverse" }))
            }
            Ok(Err(e)) => {
                self.audit(name, format!("failed: {}", short(&e, 40)), false);
                ToolResult::err(e)
            }
            Err(e) => ToolResult::err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn milestones_are_rare() {
        let hits: Vec<u64> = (1..=3000).filter(|n| is_milestone(*n)).collect();
        assert_eq!(hits, vec![10, 50, 100, 250, 500, 1000, 2000, 3000]);
    }

    /// A UI that finishes every scene at once and answers confirms with `yes`.
    struct FakeUi {
        events: Mutex<Vec<String>>,
        yes: bool,
    }
    impl UiSink for FakeUi {
        fn send(&self, ev: UiEvent) {
            let label = match ev {
                UiEvent::Scene(s, done) => {
                    let _ = done.send(());
                    format!("scene {:?}", s.steps.first())
                }
                UiEvent::Confirm { title, reply, .. } => {
                    let _ = reply.send(self.yes);
                    format!("confirm {title}")
                }
                UiEvent::Reply { text, mood } => format!("reply {mood:?} {text}"),
                UiEvent::Partial(t) => format!("partial {t}"),
                UiEvent::Ask { question, options, reply } => {
                    // pick the second option, or answer "2"
                    let _ = reply.send(Some(options.get(1).cloned().unwrap_or_else(|| "2".into())));
                    format!("ask {question}")
                }
                UiEvent::Timer { seconds, .. } => format!("timer {seconds}"),
                UiEvent::Thinking(b) => format!("thinking {b}"),
                UiEvent::Ui(c) => format!("ui {c:?}"),
            };
            self.events.lock().unwrap().push(label);
        }
    }

    /// Serve canned chat-completions replies, one per request.
    async fn mock_server(replies: Vec<Value>) -> String {
        mock_server_raw(replies.into_iter().map(|b| (200, "application/json", b.to_string())).collect()).await
    }

    /// Serve (status, content-type, body) replies, one per request.
    async fn mock_server_raw(replies: Vec<(u16, &'static str, String)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, ctype, b) in replies {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 65536];
                let mut got = 0;
                // read headers + body
                loop {
                    let n = sock.read(&mut buf[got..]).await.unwrap();
                    got += n;
                    let s = String::from_utf8_lossy(&buf[..got]);
                    if let Some(h) = s.find("\r\n\r\n") {
                        let len = s.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                        if got >= h + 4 + len {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let resp = format!("HTTP/1.1 {status} X\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", b.len(), b);
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });
        format!("http://{addr}/v1")
    }

    fn tool_call(name: &str, args: Value) -> Value {
        json!({"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":name,"arguments":args.to_string()}}]}}]})
    }
    fn text(s: &str) -> Value {
        json!({"choices":[{"message":{"role":"assistant","content":s}}]})
    }

    fn setup(dir: &std::path::Path, base: &str, yes: bool) -> (Arc<Brain>, Arc<FakeUi>, PathBuf) {
        let home = dir.join("home");
        std::fs::create_dir_all(home.join("Desktop")).unwrap();
        let store = Arc::new(Store::open(&dir.join("db.redb")).unwrap());
        let index = FileIndex::new(store.clone(), home.clone());
        let ui = Arc::new(FakeUi { events: Mutex::new(vec![]), yes });
        let brain = Brain::with_client(Config::default(), store, index, ui.clone(), Client::new(base, Some("test".into())), home.clone());
        (brain, ui, home)
    }

    #[tokio::test]
    async fn tool_loop_runs_a_timer_then_replies() {
        let dir = tempfile::tempdir().unwrap();
        let base = mock_server(vec![tool_call("set_timer", json!({"minutes": 25, "message": "stretch"})), text("Hourglass is set!")]).await;
        let (brain, ui, _) = setup(dir.path(), &base, true);
        brain.handle("could you nudge me in twenty-five minutes about stretching").await;
        let ev = ui.events.lock().unwrap().clone();
        assert!(ev.contains(&"timer 1500".to_string()), "{ev:?}");
        assert_eq!(ev.last().unwrap(), "reply Happy Hourglass is set!");
    }

    #[tokio::test]
    async fn declined_move_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (brain, ui, home) = {
            let home = dir.path().join("home");
            let desk = home.join("Desktop");
            std::fs::create_dir_all(&desk).unwrap();
            std::fs::write(desk.join("Screenshot 1.png"), "x").unwrap();
            let paths = json!({"paths": [format!("{}\\Screenshot*.png", desk.display())], "dest": format!("{}\\Shots", desk.display())});
            let base = mock_server(vec![tool_call("move_files", paths), text("Okay, I left them alone.")]).await;
            setup(dir.path(), &base, false)
        };
        brain.handle("move all screenshots to a folder").await;
        assert!(home.join("Desktop/Screenshot 1.png").exists());
        assert!(!home.join("Desktop/Shots").exists());
        let ev = ui.events.lock().unwrap().clone();
        assert!(ev.iter().any(|e| e.starts_with("confirm Move 1 item")), "{ev:?}");
    }

    #[tokio::test]
    async fn approved_move_is_undoable() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let desk = home.join("Desktop");
        std::fs::create_dir_all(&desk).unwrap();
        std::fs::write(desk.join("Screenshot 1.png"), "x").unwrap();
        std::fs::write(desk.join("Screenshot 2.png"), "x").unwrap();
        let paths = json!({"paths": [format!("{}\\Screenshot*.png", desk.display())], "dest": format!("{}\\Shots", desk.display())});
        let base = mock_server(vec![tool_call("move_files", paths), text("Moved them!")]).await;
        let (brain, _ui, home) = setup(dir.path(), &base, true);
        brain.handle("move all screenshots to a folder").await;
        assert!(home.join("Desktop/Shots/Screenshot 2.png").exists());
        brain.handle("undo").await;
        assert!(home.join("Desktop/Screenshot 2.png").exists());
        assert!(!home.join("Desktop/Shots").exists());
    }

    #[tokio::test]
    async fn local_commands_skip_the_model() {
        let dir = tempfile::tempdir().unwrap();
        // no server: any model call would fail
        let (brain, ui, _) = setup(dir.path(), "http://127.0.0.1:9/v1", true);
        brain.handle("what's 18% of 2400").await;
        brain.handle("remind me in 25 min").await;
        let ev = ui.events.lock().unwrap().clone();
        assert!(ev.contains(&"reply Neutral 432".to_string()), "{ev:?}");
        assert!(ev.contains(&"timer 1500".to_string()));
    }

    #[tokio::test]
    async fn streams_the_reply_into_the_bubble() {
        let dir = tempfile::tempdir().unwrap();
        let sse = [r#"data: {"choices":[{"delta":{"content":"18% of 2400 "}}]}"#, r#"data: {"choices":[{"delta":{"content":"is 432."}}]}"#, "data: [DONE]", ""].join("\n\n");
        let base = mock_server_raw(vec![(200, "text/event-stream", sse)]).await;
        let (brain, ui, _) = setup(dir.path(), &base, true);
        brain.handle("tell me eighteen percent of twenty four hundred").await;
        let ev = ui.events.lock().unwrap().clone();
        // the mock sends the whole stream in one packet, so one partial carries all of it
        assert!(ev.contains(&"partial 18% of 2400 is 432.".to_string()), "{ev:?}");
        assert_eq!(ev.last().unwrap(), "reply Neutral 18% of 2400 is 432.");
        let rec = &brain.store().recent_commands(1)[0];
        assert_eq!(rec.route, "model");
        assert!(rec.ok);
    }

    #[tokio::test]
    async fn hosted_quota_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let body = json!({"error": {"code": "quota_exceeded", "message": "You've used today's 30 free commands."}}).to_string();
        let base = mock_server_raw(vec![(429, "application/json", body)]).await;
        let (brain, ui, _) = setup(dir.path(), &base, true);
        brain.handle("tell me a cat fact").await;
        let ev = ui.events.lock().unwrap().clone();
        let last = ev.last().unwrap();
        assert!(last.starts_with("reply Shrug You've used today's 30 free commands."), "{last}");
        assert!(!brain.store().recent_commands(1)[0].ok);
    }

    #[tokio::test]
    async fn asks_which_file_when_two_match() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let docs = home.join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        for n in ["Resume 2024.pdf", "Resume 2023.pdf"] {
            std::fs::write(docs.join(n), "x").unwrap();
        }
        let base = mock_server(vec![tool_call("find_file", json!({"query": "resume", "then": "none"})), text("Got it.")]).await;
        let (brain, ui, _) = setup(dir.path(), &base, true);
        let now = crate::index::now_secs();
        let a = docs.join("Resume 2024.pdf").to_string_lossy().to_string();
        let b = docs.join("Resume 2023.pdf").to_string_lossy().to_string();
        brain.store().index_put_many(&[(a, now, 1), (b, now, 1)]).unwrap();
        brain.handle("grab the resume pdf for me please").await;
        let ev = ui.events.lock().unwrap().clone();
        let asked = ev.iter().find(|e| e.starts_with("ask ")).expect("asked which file");
        assert!(asked.starts_with("ask I found 2"), "{asked}");
        // FakeUi picks the second option; the audit log names the file the cat fetched
        let audit = brain.store().recent_audit(5);
        let fetched: Vec<_> = audit.iter().filter(|a| a.tool == "find_file").collect();
        assert_eq!(fetched.len(), 1);
        assert!(fetched[0].summary.starts_with("found Resume 202"), "{}", fetched[0].summary);
    }

    #[test]
    fn options_match_answers() {
        let opts = vec!["Resume 2024.pdf (Documents)".to_string(), "Resume 2023.pdf (Desktop)".to_string()];
        assert_eq!(pick_option("2", &opts), Some(1));
        assert_eq!(pick_option("the first one", &opts), Some(0));
        assert_eq!(pick_option("Resume 2023.pdf", &opts), Some(1));
        assert_eq!(pick_option("banana", &opts), None);
    }

    #[tokio::test]
    async fn local_commands_are_audited_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        let (brain, _ui, _) = setup(dir.path(), "http://127.0.0.1:9/v1", true);
        brain.handle("remind me in 10 min to stretch").await;
        brain.handle("/skin black").await;
        let recs = brain.store().recent_commands(10);
        assert_eq!(recs.len(), 1, "slash commands aren't counted");
        assert_eq!(recs[0].route, "local");
        assert_eq!(recs[0].tools, vec!["set_timer".to_string()]);
        assert!(brain.store().recent_audit(1)[0].summary.starts_with("timer 10 min"));
    }

    #[test]
    fn app_matching() {
        let apps = vec![
            App { name: "Spotify".into(), launch: "a".into() },
            App { name: "Google Chrome".into(), launch: "b".into() },
            App { name: "Visual Studio Code".into(), launch: "c".into() },
            App { name: "Speech Recognition".into(), launch: "d".into() },
        ];
        assert_eq!(best_app(&apps, "spotify").unwrap().launch, "a");
        assert_eq!(best_app(&apps, "chrome").unwrap().launch, "b");
        assert_eq!(best_app(&apps, "vscode").unwrap().launch, "c");
        assert_eq!(best_app(&apps, "vsc").unwrap().launch, "c");
        assert!(best_app(&apps, "leetcode").is_none());
    }

    #[test]
    fn multi_step_detection() {
        assert!(looks_multi_step("organise my downloads"));
        assert!(!looks_multi_step("find my resume"));
    }
}
