//! The brain's phone side: finding and reconnecting the phone, pairing, and running the
//! phone_* tools. Low-level adb plumbing and validation live in [`crate::phone`].

use crate::agent::{Brain, ToolResult};
use crate::local::PhoneCmd;
use crate::phone::{self, sh_quote, Adb, Device};
use crate::protocol::{Mood, Step, UiEvent};
use crate::safety::{check_path, display, resolve_user_path};
use crate::store::{UndoBatch, UndoOp};
use crate::vision;
use fx::EffectKind;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(10);

pub const HOW_TO_PAIR: &str = "To connect your phone: on Android 11+, open Settings > Developer options > Wireless debugging (same Wi-Fi as this PC), tap \"Pair device with pairing code\", then type:\n/phone pair <IP:port> <code>\nAfter that I reconnect by myself.";

/// The adb handle (found once) and the phone in use.
#[derive(Default)]
pub struct PhoneLink {
    adb: Mutex<Option<Arc<Adb>>>,
}

fn arg_str<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

impl Brain {
    /// Phone tools go to the model only once a phone has been paired.
    pub(crate) fn phone_offered(&self) -> bool {
        let c = self.config();
        c.phone.enabled && !c.phone.device.is_empty()
    }

    fn adb(&self) -> Result<Arc<Adb>, String> {
        let mut slot = self.phone.adb.lock().unwrap();
        if let Some(a) = slot.as_ref() {
            return Ok(a.clone());
        }
        let cfg = self.config();
        let path = phone::find_adb(&cfg.phone.adb_path).ok_or_else(|| {
            "I can't find adb. Install Android SDK Platform-Tools (developer.android.com/tools/releases/platform-tools) and put it on PATH, or set phone.adb_path in settings.".to_string()
        })?;
        let a = Arc::new(Adb::new(path));
        *slot = Some(a.clone());
        Ok(a)
    }

    /// The connected phone, reconnecting over wireless debugging if needed.
    pub(crate) async fn phone_device(&self, quiet: bool) -> Result<(Arc<Adb>, Device), String> {
        let cfg = self.config();
        if !cfg.phone.enabled {
            return Err("Phone control is off. Turn it on in settings (phone.enabled).".into());
        }
        let adb = self.adb()?;
        let pick = |ds: Vec<Device>| -> Option<Device> {
            let ready: Vec<Device> = ds.into_iter().filter(|d| d.state == "device").collect();
            ready.iter().find(|d| !cfg.phone.device.is_empty() && d.serial == cfg.phone.device).or_else(|| ready.iter().find(|d| d.is_wireless())).or_else(|| ready.first()).cloned()
        };
        if let Some(d) = pick(adb.devices().await) {
            return Ok((adb, d));
        }
        // try the last address, then whatever wireless-debugging phones adb sees on the network
        let mut tried = Vec::new();
        if phone::valid_host_port(&cfg.phone.device) {
            tried.push(cfg.phone.device.clone());
            let _ = adb.connect(&cfg.phone.device).await;
        }
        if pick(adb.devices().await).is_none() {
            for svc in adb.mdns().await.into_iter().filter(|s| s.kind.starts_with("_adb-tls-connect")) {
                if !tried.contains(&svc.addr) && adb.connect(&svc.addr).await.is_ok() {
                    tried.push(svc.addr.clone());
                    break;
                }
            }
        }
        match pick(adb.devices().await) {
            Some(d) => {
                if d.is_wireless() && phone::valid_host_port(&d.serial) && d.serial != cfg.phone.device {
                    let (serial, name) = (d.serial.clone(), d.label());
                    self.update_cfg(|c| {
                        c.phone.device = serial;
                        if c.phone.name.is_empty() {
                            c.phone.name = name;
                        }
                    });
                }
                Ok((adb, d))
            }
            None => {
                if !quiet {
                    crate::log("phone: no device after reconnect attempts");
                }
                Err(if cfg.phone.device.is_empty() {
                    HOW_TO_PAIR.to_string()
                } else {
                    format!("I can't reach {}. Is Wireless debugging on, and are you on the same Wi-Fi? If its address changed, type /phone connect <IP:port>.", if cfg.phone.name.is_empty() { "your phone" } else { &cfg.phone.name })
                })
            }
        }
    }

    fn phone_name(&self, d: &Device) -> String {
        let n = self.config().phone.name;
        if n.is_empty() {
            d.label()
        } else {
            n
        }
    }

    /// Run a locally parsed phone command. Returns false to hand it to the model instead.
    pub(crate) async fn run_phone_local(&self, cmd: PhoneCmd, _original: &str) -> bool {
        match cmd {
            PhoneCmd::Help => self.reply(format!("{HOW_TO_PAIR}\nThen try: open spotify on my phone, phone: volume up, lock my phone, take a screenshot on my phone."), Mood::Neutral),
            PhoneCmd::Status => {
                self.ui.send(UiEvent::Thinking(true));
                let r = self.phone_status().await;
                self.ui.send(UiEvent::Thinking(false));
                self.finish_phone(r, None);
            }
            PhoneCmd::Pair { addr, code } => self.phone_pair(&addr, &code).await,
            PhoneCmd::Connect(addr) => self.phone_connect(addr.as_deref()).await,
            PhoneCmd::Disconnect => {
                if let Ok(adb) = self.adb() {
                    let dev = self.config().phone.device;
                    adb.disconnect(if dev.is_empty() { None } else { Some(&dev) }).await;
                }
                self.update_cfg(|c| {
                    c.phone.device.clear();
                    c.phone.name.clear();
                });
                self.audit("phone", "disconnected the phone", true);
                self.reply("Phone disconnected. Pair again any time with /phone pair.", Mood::Neutral);
            }
            PhoneCmd::OpenApp(name) => {
                let r = self.phone_tool("phone_open_app", &json!({ "name": name })).await;
                self.finish_phone(r, Some("Opened it on your phone!"));
            }
            PhoneCmd::OpenUrl(url) => {
                let r = self.phone_tool("phone_open_url", &json!({ "url": url })).await;
                self.finish_phone(r, Some("Opened on your phone!"));
            }
            PhoneCmd::Key(key, times) => {
                let r = self.phone_tool("phone_key", &json!({ "key": key, "times": times })).await;
                self.finish_phone(r, Some("Done!"));
            }
            PhoneCmd::Screenshot => {
                let r = self.phone_tool("phone_screenshot", &json!({})).await;
                let saved = r.value["saved"].as_str().map(|p| format!("Saved the phone screenshot to {p}."));
                self.finish_phone(r, saved.as_deref());
            }
        }
        true
    }

    fn finish_phone(&self, r: ToolResult, ok_text: Option<&str>) {
        if r.ok {
            let text = ok_text.map(String::from).or_else(|| r.value["summary"].as_str().map(String::from)).unwrap_or_else(|| "Done!".into());
            self.reply(text, Mood::Happy);
        } else {
            self.reply(r.value["error"].as_str().unwrap_or("That didn't work on the phone.").to_string(), Mood::Shrug);
        }
    }

    async fn phone_pair(&self, addr: &str, code: &str) {
        let adb = match self.adb() {
            Ok(a) => a,
            Err(e) => return self.reply(e, Mood::Shrug),
        };
        self.ui.send(UiEvent::Thinking(true));
        let paired = adb.pair(addr, code).await;
        if let Err(e) = paired {
            self.ui.send(UiEvent::Thinking(false));
            self.audit("phone", format!("pairing failed: {e}"), false);
            return self.reply(format!("Pairing didn't work: {e}. Check the code and the IP:port on the pairing screen (they change each time)."), Mood::Shrug);
        }
        // the connect port differs from the pairing port; adb finds it over mDNS
        let host = addr.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
        let mut connected = None;
        for _ in 0..3 {
            for svc in adb.mdns().await.into_iter().filter(|s| s.kind.starts_with("_adb-tls-connect") && s.addr.starts_with(&format!("{host}:"))) {
                if adb.connect(&svc.addr).await.is_ok() {
                    connected = Some(svc.addr);
                    break;
                }
            }
            if connected.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(800)).await;
        }
        self.ui.send(UiEvent::Thinking(false));
        match connected {
            Some(a) => {
                let label = adb.devices().await.into_iter().find(|d| d.serial == a).map(|d| d.label()).unwrap_or_else(|| "your phone".into());
                let (a2, l2) = (a.clone(), label.clone());
                self.update_cfg(|c| {
                    c.phone.device = a2;
                    c.phone.name = l2;
                    c.phone.enabled = true;
                });
                self.audit("phone", format!("paired and connected {label}"), true);
                self.play(vec![Step::PawTap, Step::Effect(EffectKind::Zap), Step::Effect(EffectKind::Signal)]).await;
                self.reply(format!("Paired with {label}! Try: open spotify on my phone."), Mood::Happy);
            }
            None => {
                self.audit("phone", "paired (not connected yet)", true);
                self.reply("Paired! Now type /phone connect <IP:port> using the address shown at the top of the Wireless debugging screen.", Mood::Neutral);
            }
        }
    }

    async fn phone_connect(&self, addr: Option<&str>) {
        self.ui.send(UiEvent::Thinking(true));
        let result = match addr {
            Some(a) => match self.adb() {
                Ok(adb) => match adb.connect(a).await {
                    Ok(()) => {
                        let a2 = a.to_string();
                        let label = adb.devices().await.into_iter().find(|d| d.serial == a).map(|d| d.label()).unwrap_or_default();
                        self.update_cfg(|c| {
                            c.phone.device = a2;
                            if !label.is_empty() {
                                c.phone.name = label;
                            }
                            c.phone.enabled = true;
                        });
                        self.phone_device(false).await
                    }
                    Err(e) => Err(format!("{e}. If you haven't paired this PC yet: {HOW_TO_PAIR}")),
                },
                Err(e) => Err(e),
            },
            None => self.phone_device(false).await,
        };
        self.ui.send(UiEvent::Thinking(false));
        match result {
            Ok((_, d)) => {
                let name = self.phone_name(&d);
                self.audit("phone", format!("connected {name}"), true);
                self.play(vec![Step::Effect(EffectKind::Zap), Step::Effect(EffectKind::Signal)]).await;
                self.reply(format!("Connected to {name}!"), Mood::Happy);
            }
            Err(e) => self.reply(e, Mood::Shrug),
        }
    }

    async fn phone_status(&self) -> ToolResult {
        let (adb, d) = match self.phone_device(false).await {
            Ok(x) => x,
            Err(e) => return ToolResult::err(e),
        };
        let battery = adb.shell(&d.serial, "dumpsys battery", SHORT).await.ok().and_then(|o| phone::parse_battery(&o.text));
        let name = self.phone_name(&d);
        let summary = match battery {
            Some((lvl, charging)) => format!("{name} is connected. Battery {lvl}%{}.", if charging { ", charging" } else { "" }),
            None => format!("{name} is connected."),
        };
        ToolResult::ok(json!({ "connected": true, "phone": name, "battery": battery.map(|b| b.0), "charging": battery.map(|b| b.1), "wireless": d.is_wireless(), "summary": summary }))
    }

    /// Run one phone_* tool. The tier check already happened in `run_tool` (or the local parser
    /// called a safe one directly); confirm-tier tools ask here.
    pub(crate) async fn phone_tool(&self, name: &str, args: &Value) -> ToolResult {
        if name == "phone_status" {
            return self.phone_status().await;
        }
        let (adb, d) = match self.phone_device(false).await {
            Ok(x) => x,
            Err(e) => return ToolResult::err(e),
        };
        let serial = d.serial.clone();
        let phone_name = self.phone_name(&d);
        let r = match name {
            "phone_open_app" => self.phone_open_app(&adb, &serial, arg_str(args, "name").unwrap_or("")).await,
            "phone_open_url" => {
                let url = crate::local::normalize_url(arg_str(args, "url").unwrap_or(""));
                let lower = url.to_lowercase();
                if !(lower.starts_with("https://") || lower.starts_with("http://")) || url.chars().any(char::is_whitespace) {
                    return ToolResult::err("only http and https links can be opened");
                }
                self.play(vec![Step::PawTap, Step::Effect(EffectKind::PortalSwirl)]).await;
                let o = adb.shell(&serial, &format!("am start -a android.intent.action.VIEW -d {}", sh_quote(&url)), SHORT).await;
                am_result(o, &format!("opened {url} on the phone"))
            }
            "phone_key" => {
                let key = arg_str(args, "key").unwrap_or("").to_lowercase();
                let times = args.get("times").and_then(|t| t.as_u64()).unwrap_or(1).clamp(1, 10) as usize;
                let line = match key.as_str() {
                    "notifications" => "cmd statusbar expand-notifications".to_string(),
                    "quick_settings" => "cmd statusbar expand-settings".to_string(),
                    "collapse" => "cmd statusbar collapse".to_string(),
                    k => match phone::keycode(k) {
                        Some(code) => format!("input keyevent {}", vec![code; times].join(" ")),
                        None => return ToolResult::err(format!("unknown key '{k}'; use one of {}", phone::KEY_NAMES.join(", "))),
                    },
                };
                let music = ["play", "pause", "next", "previous", "media", "stop"].iter().any(|m| key.contains(m));
                self.play(vec![Step::PawTap, Step::Effect(if music { EffectKind::MusicNotes } else { EffectKind::PawRipple })]).await;
                match adb.shell(&serial, &line, SHORT).await {
                    Ok(o) if o.ok => Ok(format!("pressed {key}{} on the phone", if times > 1 { format!(" x{times}") } else { String::new() })),
                    Ok(o) => Err(phone::first_line(&o.text, "the phone ignored that")),
                    Err(e) => Err(e),
                }
            }
            "phone_scroll" => {
                let dir = arg_str(args, "direction").unwrap_or("down").to_lowercase();
                let (w, h) = adb.shell(&serial, "wm size", SHORT).await.ok().and_then(|o| phone::parse_wm_size(&o.text)).unwrap_or((1080, 2400));
                let (cx, cy) = (w / 2, h / 2);
                let (dx, dy) = (w * 35 / 100, h * 30 / 100);
                // "scroll down" = content moves up = finger swipes up
                let (x1, y1, x2, y2) = match dir.as_str() {
                    "up" => (cx, cy - dy, cx, cy + dy),
                    "left" => (cx - dx, cy, cx + dx, cy),
                    "right" => (cx + dx, cy, cx - dx, cy),
                    _ => (cx, cy + dy, cx, cy - dy),
                };
                self.play(vec![Step::PawTap]).await;
                match adb.shell(&serial, &format!("input swipe {x1} {y1} {x2} {y2} 250"), SHORT).await {
                    Ok(o) if o.ok => Ok(format!("scrolled {dir} on the phone")),
                    Ok(o) => Err(phone::first_line(&o.text, "scroll failed")),
                    Err(e) => Err(e),
                }
            }
            "phone_screenshot" => return self.phone_screenshot(&adb, &serial).await,
            "phone_look" => return self.phone_look(&adb, &serial, None, arg_str(args, "question")).await,
            "phone_tap" => {
                if !self.config().phone.allow_input {
                    return ToolResult::err("Tapping on the phone is turned off in settings (phone.allow_input).");
                }
                let Some(target) = arg_str(args, "target") else { return ToolResult::err("target is required") };
                let found = self.phone_look(&adb, &serial, Some(target), None).await;
                if found.value["found"] != json!(true) {
                    return found;
                }
                let (x, y) = (found.value["x"].as_i64().unwrap_or(0), found.value["y"].as_i64().unwrap_or(0));
                let what = found.value["what"].as_str().unwrap_or(target).to_string();
                if !self.confirm_lines(format!("Tap on {phone_name}?"), vec![format!("> {what}"), format!("  at {x},{y} on the screen")]).await {
                    self.audit(name, format!("declined: tap {}", short(&what, 30)), false);
                    return ToolResult { value: json!({ "ok": false, "declined": true, "error": "the user said no" }), ok: false };
                }
                self.play(vec![Step::PawTap, Step::Effect(EffectKind::PawRipple)]).await;
                match adb.shell(&serial, &format!("input tap {x} {y}"), SHORT).await {
                    Ok(o) if o.ok => Ok(format!("tapped {} on the phone", short(&what, 30))),
                    Ok(o) => Err(phone::first_line(&o.text, "tap failed")),
                    Err(e) => Err(e),
                }
            }
            "phone_type" => {
                if !self.config().phone.allow_input {
                    return ToolResult::err("Typing on the phone is turned off in settings (phone.allow_input).");
                }
                let text = args.get("text").and_then(|t| t.as_str()).unwrap_or("");
                let submit = args.get("submit").and_then(|s| s.as_bool()).unwrap_or(false);
                let quoted = match phone::input_text_arg(text) {
                    Ok(q) => q,
                    Err(e) => return ToolResult::err(e),
                };
                let mut lines = vec![format!("> \"{}\"", short(text, 34))];
                if submit {
                    lines.push("  then press Enter".into());
                }
                if !self.confirm_lines(format!("Type on {phone_name}?"), lines).await {
                    self.audit(name, "declined: type text", false);
                    return ToolResult { value: json!({ "ok": false, "declined": true, "error": "the user said no" }), ok: false };
                }
                self.play(vec![Step::PawTap, Step::PawTap]).await;
                let mut line = format!("input text {quoted}");
                if submit {
                    line.push_str(" && input keyevent KEYCODE_ENTER");
                }
                match adb.shell(&serial, &line, Duration::from_secs(20)).await {
                    Ok(o) if o.ok => Ok(format!("typed {} characters on the phone", text.chars().count())),
                    Ok(o) => Err(phone::first_line(&o.text, "typing failed")),
                    Err(e) => Err(e),
                }
            }
            "phone_dial" => {
                let Some(num) = arg_str(args, "number").and_then(phone::clean_phone_number) else { return ToolResult::err("that isn't a phone number") };
                self.play(vec![Step::PawTap, Step::Effect(EffectKind::SparkleBurst)]).await;
                let o = adb.shell(&serial, &format!("am start -a android.intent.action.DIAL -d {}", sh_quote(&format!("tel:{num}"))), SHORT).await;
                am_result(o, &format!("opened the dialer with {num} (you press call)"))
            }
            "phone_sms_draft" => {
                let Some(num) = arg_str(args, "number").and_then(phone::clean_phone_number) else { return ToolResult::err("that isn't a phone number") };
                let text = args.get("text").and_then(|t| t.as_str()).unwrap_or("");
                if text.chars().count() > 1000 {
                    return ToolResult::err("that message is too long");
                }
                self.play(vec![Step::PawTap, Step::Effect(EffectKind::SparkleBurst)]).await;
                let line = format!("am start -a android.intent.action.SENDTO -d {} --es sms_body {}", sh_quote(&format!("sms:{num}")), sh_quote(text));
                am_result(adb.shell(&serial, &line, SHORT).await, &format!("drafted a text to {num} (you press send)"))
            }
            "phone_send_file" => return self.phone_send_file(&adb, &serial, &phone_name, arg_str(args, "path").unwrap_or("")).await,
            "phone_get_photos" => {
                let n = args.get("count").and_then(|c| c.as_u64()).unwrap_or(5).clamp(1, 30) as usize;
                return self.phone_get_photos(&adb, &serial, &phone_name, n).await;
            }
            other => return ToolResult::err(format!("unknown phone tool {other}")),
        };
        match r {
            Ok(summary) => {
                self.audit(name, summary.clone(), true);
                ToolResult::ok(json!({ "ok": true, "done": summary, "phone": phone_name }))
            }
            Err(e) => {
                self.audit(name, format!("failed: {}", short(&e, 40)), false);
                self.play(vec![Step::Effect(EffectKind::SmokePuff)]).await;
                ToolResult::err(e)
            }
        }
    }

    async fn phone_open_app(&self, adb: &Adb, serial: &str, name: &str) -> Result<String, String> {
        if name.is_empty() {
            return Err("which app?".into());
        }
        let packages = adb.packages(serial).await;
        let pkg = phone::best_package(&packages, name).map(String::from);
        self.play(vec![Step::PawTap, Step::Effect(EffectKind::SparkleBurst)]).await;
        if let Some(pkg) = &pkg {
            let o = adb.shell(serial, &format!("monkey -p {} -c android.intent.category.LAUNCHER 1", sh_quote(pkg)), SHORT).await?;
            if o.text.contains("Events injected: 1") {
                return Ok(format!("opened {pkg} on the phone"));
            }
        }
        if let Some(action) = phone::intent_for(name) {
            let o = adb.shell(serial, &format!("am start -a {action}"), SHORT).await;
            return am_result(o, &format!("opened {name} on the phone"));
        }
        Err(match pkg {
            Some(p) => format!("{p} is installed but wouldn't open"),
            None => format!("I couldn't find an app called '{name}' on the phone"),
        })
    }

    fn phone_dest_dir(&self) -> Result<PathBuf, String> {
        let dir = resolve_user_path(&self.config().phone.photos_dir, &self.home);
        check_path(&dir, &self.home)
    }

    async fn phone_screenshot(&self, adb: &Adb, serial: &str) -> ToolResult {
        let dir = match self.phone_dest_dir() {
            Ok(d) => d,
            Err(e) => return ToolResult::err(e),
        };
        self.play(vec![Step::PawTap]).await;
        let png = match adb.exec_out(serial, "screencap -p", Duration::from_secs(20)).await {
            Ok(b) if b.starts_with(&[0x89, b'P', b'N', b'G']) => b,
            Ok(_) => return ToolResult::err("the phone sent something that isn't a picture (is the screen on?)"),
            Err(e) => return ToolResult::err(e),
        };
        let mut ops = Vec::new();
        if !dir.exists() {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return ToolResult::err(e.to_string());
            }
            ops.push(UndoOp::Created { path: dir.to_string_lossy().to_string() });
        }
        let path = crate::tools::free_name(&dir, &format!("Phone_{}.png", chrono::Local::now().format("%Y%m%d_%H%M%S")));
        if let Err(e) = std::fs::write(&path, &png) {
            return ToolResult::err(e.to_string());
        }
        ops.push(UndoOp::Copied { path: path.to_string_lossy().to_string() });
        let _ = self.store.push_undo(&UndoBatch { label: "phone screenshot".into(), ops });
        self.play(vec![Step::Effect(EffectKind::Glint), Step::CarryBack { count: 1 }]).await;
        let p2 = path.clone();
        let _ = tokio::task::spawn_blocking(move || crate::os::reveal(&p2)).await;
        let saved = crate::tools::short(&path);
        self.audit("phone_screenshot", format!("saved {saved}"), true);
        ToolResult::ok(json!({ "ok": true, "saved": saved }))
    }

    /// Look at the phone's screen: find `target` (phone pixel coordinates) and/or answer `question`.
    async fn phone_look(&self, adb: &Adb, serial: &str, target: Option<&str>, question: Option<&str>) -> ToolResult {
        if target.is_none() && question.is_none() {
            return ToolResult::err("give a target or a question");
        }
        if !self.vision_allowed().await {
            return ToolResult::err("Screen vision is off. Turn it on with /vision on.");
        }
        let client = self.client.read().unwrap().clone();
        if !client.has_key() {
            return ToolResult::err("I need an NVIDIA API key (or the free tier) to see. Type /key nvapi-...");
        }
        self.play(vec![Step::Read]).await;
        let raw = match adb.exec_out(serial, "screencap", Duration::from_secs(25)).await {
            Ok(b) => b,
            Err(e) => return ToolResult::err(e),
        };
        let shot = match tokio::task::spawn_blocking(move || -> Result<vision::Shot, String> {
            let (bgra, w, h) = phone::raw_screencap_to_bgra(&raw)?;
            let (jpeg_b64, ew, eh) = vision::encode(&bgra, w, h, 720, vision::INLINE_LIMIT)?;
            Ok(vision::Shot { jpeg_b64, w: ew, h: eh, left: 0, top: 0, src_w: w as i32, src_h: h as i32 })
        })
        .await
        {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return ToolResult::err(e),
            Err(_) => return ToolResult::err("couldn't read the phone's screen"),
        };
        let cfg = self.config();
        let prompt = vision::prompt(target, question, shot.w, shot.h, false).replace("screenshot", "phone screenshot");
        let reply = client.vision(&cfg.ai.model_vision, &shot.jpeg_b64, &prompt, Duration::from_secs(cfg.ai.timeout_secs.max(30))).await;
        let text = match reply {
            Ok(t) => t,
            Err(e) => return ToolResult::err(format!("I couldn't see ({e})")),
        };
        self.audit("phone_look", format!("looked at the phone screen{}", target.or(question).map(|t| format!(": {}", short(t, 30))).unwrap_or_default()), true);
        let Some(seen) = vision::parse_seen(&text, shot.w, shot.h) else {
            return ToolResult { value: json!({ "found": false, "answer": crate::llm::strip_thinking(&text) }), ok: question.is_some() };
        };
        if target.is_some() && seen.found {
            let (x, y) = shot.to_screen(seen.x, seen.y);
            return ToolResult::ok(json!({ "found": true, "x": x, "y": y, "what": seen.what, "answer": seen.answer }));
        }
        let err = if target.is_some() { "I couldn't spot that on the phone screen." } else { "" };
        ToolResult { value: json!({ "found": seen.found, "what": seen.what, "answer": seen.answer, "error": err }), ok: target.is_none() }
    }

    async fn phone_send_file(&self, adb: &Adb, serial: &str, phone_name: &str, p: &str) -> ToolResult {
        let path = match check_path(&resolve_user_path(p, &self.home), &self.home) {
            Ok(p) => p,
            Err(e) => return ToolResult::err(e),
        };
        if !path.is_file() {
            return ToolResult::err(format!("{} isn't a file", display(&path)));
        }
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size > 2 * 1024 * 1024 * 1024 {
            return ToolResult::err("that file is over 2 GB");
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !self.confirm_lines(format!("Send to {phone_name}?"), vec![format!("> {name}"), format!("+ Download/{name}"), format!("  {:.1} MB", size as f64 / 1_048_576.0)]).await {
            self.audit("phone_send_file", format!("declined: send {name}"), false);
            return ToolResult { value: json!({ "ok": false, "declined": true, "error": "the user said no" }), ok: false };
        }
        let target = crate::os::locate(&path);
        self.play(vec![Step::WalkTo(target), Step::Pounce, Step::Effect(EffectKind::Glint)]).await;
        let r = adb.push(serial, &path, &format!("/sdcard/Download/{name}")).await;
        self.play(vec![Step::Effect(if r.is_ok() { EffectKind::PortalSwirl } else { EffectKind::SmokePuff })]).await;
        self.audit("phone_send_file", format!("sent {} to the phone", short(&name, 30)), r.is_ok());
        match r {
            Ok(()) => ToolResult::ok(json!({ "ok": true, "sent": name, "to": "Download" })),
            Err(e) => ToolResult::err(e),
        }
    }

    async fn phone_get_photos(&self, adb: &Adb, serial: &str, phone_name: &str, n: usize) -> ToolResult {
        let dir = match self.phone_dest_dir() {
            Ok(d) => d,
            Err(e) => return ToolResult::err(e),
        };
        let listing = match adb.shell(serial, "ls -t /sdcard/DCIM/Camera", SHORT).await {
            Ok(o) => o.text,
            Err(e) => return ToolResult::err(e),
        };
        let names = phone::parse_media_listing(&listing, n);
        if names.is_empty() {
            return ToolResult::err("I didn't find any photos in the phone's camera folder");
        }
        let mut lines: Vec<String> = names.iter().take(8).map(|f| format!("> {f}")).collect();
        if names.len() > 8 {
            lines.push(format!("...and {} more", names.len() - 8));
        }
        lines.push(format!("+ into {}", crate::tools::short(&dir)));
        if !self.confirm_lines(format!("Copy {} from {phone_name}?", if names.len() == 1 { "1 photo".to_string() } else { format!("{} photos", names.len()) }), lines).await {
            self.audit("phone_get_photos", "declined: copy photos", false);
            return ToolResult { value: json!({ "ok": false, "declined": true, "error": "the user said no" }), ok: false };
        }
        let mut ops = Vec::new();
        if !dir.exists() {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return ToolResult::err(e.to_string());
            }
            ops.push(UndoOp::Created { path: dir.to_string_lossy().to_string() });
        }
        self.play(vec![Step::PawTap, Step::Effect(EffectKind::PortalSwirl)]).await;
        let mut copied = Vec::new();
        let mut failed = None;
        for name in &names {
            let local = crate::tools::free_name(&dir, name);
            match adb.pull(serial, &format!("/sdcard/DCIM/Camera/{name}"), &local).await {
                Ok(()) => {
                    ops.push(UndoOp::Copied { path: local.to_string_lossy().to_string() });
                    copied.push(local);
                }
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        if !ops.is_empty() {
            let _ = self.store.push_undo(&UndoBatch { label: format!("copied {} from the phone", copied.len()), ops });
        }
        self.play(vec![Step::Effect(EffectKind::Glint), Step::CarryBack { count: copied.len().min(3) as u32 }]).await;
        if let Some(first) = copied.first().cloned() {
            let _ = tokio::task::spawn_blocking(move || crate::os::reveal(&first)).await;
        }
        self.audit("phone_get_photos", format!("copied {} photos from the phone", copied.len()), failed.is_none());
        match failed {
            None => ToolResult::ok(json!({ "ok": true, "copied": copied.len(), "folder": crate::tools::short(&dir), "undo": "say 'undo' to remove them" })),
            Some(e) => ToolResult { value: json!({ "ok": false, "copied": copied.len(), "error": e }), ok: !copied.is_empty() },
        }
    }
}

fn am_result(o: Result<phone::AdbOut, String>, ok: &str) -> Result<String, String> {
    match o {
        Ok(o) if o.ok && !o.text.contains("Error:") && !o.text.contains("Exception") => Ok(ok.to_string()),
        Ok(o) => Err(phone::first_line(o.text.lines().find(|l| l.contains("Error")).unwrap_or(&o.text), "the phone couldn't do that")),
        Err(e) => Err(e),
    }
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}...")
    } else {
        t
    }
}
