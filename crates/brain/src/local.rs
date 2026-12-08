//! The local keyword parser: common commands work offline, in milliseconds, at no cost.

#[derive(Clone, Debug, PartialEq)]
pub enum Local {
    /// "open X": an app, a site, or a file ("open my resume").
    Open(String),
    OpenUrl(String),
    Find { query: String, then_open: bool },
    Timer { seconds: u64, message: String },
    Answer(String),
    Undo,
    Sleep,
    Wake,
    Help,
    SetKey(String),
    SetModel(String),
    Models,
    Clear,
    Settings,
    Skin(String),
    Hat(String),
    Size(u32),
    Effect(String),
    /// /look <thing>: find something on screen and point at it.
    Look(String),
    /// /vision on|off (None: show the current setting).
    Vision(Option<bool>),
    /// Something for the Android phone.
    Phone(PhoneCmd),
    /// /feedback <text>: goes to the beta team.
    Feedback(String),
    /// /audit: the log of everything Rusty changed or opened.
    Audit,
    /// /stats: success rate, reply time, RAM.
    Stats,
    /// /mode auto|byok|hosted (empty: show the current one and today's free quota).
    Mode(String),
    /// /intro: replay the first-run introduction.
    Intro,
    /// /update: check for a new version now.
    Update,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PhoneCmd {
    /// /phone: is it connected?
    Status,
    /// /phone pair <ip:port> <code>
    Pair { addr: String, code: String },
    /// /phone connect [ip:port]
    Connect(Option<String>),
    Disconnect,
    Help,
    OpenApp(String),
    OpenUrl(String),
    /// A named key (see `phone::keycode`), pressed `times` times.
    Key(String, u32),
    Screenshot,
}

impl Local {
    /// A short name for the route, used by the eval set ("find", "phone:key", ...).
    pub fn kind(&self) -> String {
        match self {
            Local::Open(_) => "open",
            Local::OpenUrl(_) => "open_url",
            Local::Find { .. } => "find",
            Local::Timer { .. } => "timer",
            Local::Answer(_) => "answer",
            Local::Undo => "undo",
            Local::Sleep => "sleep",
            Local::Wake => "wake",
            Local::Help => "help",
            Local::Look(_) => "look",
            Local::Phone(p) => {
                return format!(
                    "phone:{}",
                    match p {
                        PhoneCmd::Status => "status",
                        PhoneCmd::Pair { .. } => "pair",
                        PhoneCmd::Connect(_) => "connect",
                        PhoneCmd::Disconnect => "disconnect",
                        PhoneCmd::Help => "help",
                        PhoneCmd::OpenApp(_) => "open_app",
                        PhoneCmd::OpenUrl(_) => "open_url",
                        PhoneCmd::Key(..) => "key",
                        PhoneCmd::Screenshot => "screenshot",
                    }
                )
            }
            _ => "setting",
        }
        .to_string()
    }
}

fn strip_prefixes<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let lower = s.to_lowercase();
    for p in prefixes {
        if lower.starts_with(p) {
            let rest = s[p.len()..].trim();
            if !rest.is_empty() || p.ends_with(' ') {
                return Some(rest);
            }
        }
    }
    None
}

/// Parse a command. `None` means "ask the model".
pub fn parse(input: &str) -> Option<Local> {
    let s = input.trim().trim_end_matches(['.', '!', '?']).trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_lowercase();

    // slash commands
    if let Some(rest) = s.strip_prefix('/') {
        let (cmd, arg) = rest.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
        return Some(match cmd.to_lowercase().as_str() {
            "key" => Local::SetKey(arg.to_string()),
            "model" => Local::SetModel(arg.to_string()),
            "models" => Local::Models,
            "clear" => Local::Clear,
            "settings" | "config" => Local::Settings,
            "skin" => Local::Skin(arg.to_lowercase()),
            "hat" => Local::Hat(arg.to_lowercase()),
            "size" => Local::Size(arg.parse().unwrap_or(3)),
            "fx" | "effect" => Local::Effect(arg.to_lowercase()),
            "undo" => Local::Undo,
            "sleep" => Local::Sleep,
            "wake" => Local::Wake,
            "quit" | "exit" => Local::Quit,
            "look" | "point" => Local::Look(arg.to_string()),
            "vision" => Local::Vision(match arg.to_lowercase().as_str() {
                "on" | "yes" | "true" => Some(true),
                "off" | "no" | "false" => Some(false),
                _ => None,
            }),
            "phone" | "adb" => Local::Phone(parse_phone_slash(arg)),
            "feedback" | "bug" => Local::Feedback(arg.to_string()),
            "audit" | "log" | "activity" => Local::Audit,
            "stats" => Local::Stats,
            "mode" => Local::Mode(arg.to_lowercase()),
            "cloud" => Local::Mode("hosted".into()),
            "intro" | "onboard" | "welcome" => Local::Intro,
            "update" | "updates" => Local::Update,
            _ => Local::Help,
        });
    }

    match lower.as_str() {
        "undo" | "undo that" | "undo last" | "revert" => return Some(Local::Undo),
        "sleep" | "go to sleep" | "nap" | "take a nap" => return Some(Local::Sleep),
        "wake up" | "wake" => return Some(Local::Wake),
        "help" | "what can you do" | "commands" => return Some(Local::Help),
        _ => {}
    }

    if let Some(p) = parse_phone(s) {
        return Some(Local::Phone(p));
    }
    if let Some(t) = parse_timer(&lower, s) {
        return Some(t);
    }
    if let Some(v) = parse_math(&lower) {
        return Some(Local::Answer(v));
    }

    if let Some(rest) = strip_prefixes(s, &["go to ", "visit ", "browse to "]) {
        return Some(Local::OpenUrl(normalize_url(rest)));
    }
    if let Some(rest) = strip_prefixes(s, &["where is ", "where's ", "wheres ", "find ", "search for ", "look for ", "locate "]) {
        // "find a file that I edited yesterday about taxes" needs the model
        if rest.split_whitespace().count() <= 4 {
            return Some(Local::Find { query: rest.to_string(), then_open: false });
        }
        return None;
    }
    if let Some(rest) = strip_prefixes(s, &["open ", "launch ", "start ", "run "]) {
        let rl = rest.to_lowercase();
        if rest.split_whitespace().count() > 4 {
            return None;
        }
        if looks_like_url(&rl) {
            return Some(Local::OpenUrl(normalize_url(rest)));
        }
        if rl.starts_with("my ") || has_file_ext(&rl) {
            return Some(Local::Find { query: rest.to_string(), then_open: true });
        }
        return Some(Local::Open(rest.to_string()));
    }
    None
}

fn parse_phone_slash(arg: &str) -> PhoneCmd {
    let parts: Vec<&str> = arg.split_whitespace().collect();
    match parts.first().map(|p| p.to_lowercase()).as_deref() {
        None | Some("status") | Some("devices") => PhoneCmd::Status,
        Some("pair") if parts.len() >= 3 => PhoneCmd::Pair { addr: parts[1].to_string(), code: parts[2..].concat() },
        Some("connect") => PhoneCmd::Connect(parts.get(1).map(|s| s.to_string())),
        Some("disconnect") | Some("forget") => PhoneCmd::Disconnect,
        Some("open") if parts.len() >= 2 => PhoneCmd::OpenApp(parts[1..].join(" ")),
        Some("screenshot") | Some("shot") => PhoneCmd::Screenshot,
        _ => PhoneCmd::Help,
    }
}

/// "open whatsapp on my phone", "phone: volume up", "lock my phone", "pause my phone".
/// `None`: not about the phone, or too complex for the keyword parser.
pub fn parse_phone(s: &str) -> Option<PhoneCmd> {
    let lower = s.to_lowercase();
    let mut rest: Option<String> = None;
    for suffix in [" on my phone", " on the phone", " on phone", " on my mobile", " on mobile"] {
        if let Some(r) = lower.strip_suffix(suffix) {
            rest = Some(r.trim().to_string());
        }
    }
    if rest.is_none() {
        for prefix in ["phone: ", "phone, ", "phone "] {
            if let Some(r) = lower.strip_prefix(prefix) {
                rest = Some(r.trim().to_string());
            }
        }
    }
    if rest.is_none() {
        // "lock my phone", "mute my phone", "screenshot my phone"
        if let Some(r) = lower.strip_suffix(" my phone").or_else(|| lower.strip_suffix(" the phone")) {
            if r.split_whitespace().count() <= 2 {
                rest = Some(r.trim().to_string());
            }
        }
    }
    let rest = rest?;
    if rest.is_empty() {
        return Some(PhoneCmd::Status);
    }
    let key = |k: &str| Some(PhoneCmd::Key(k.to_string(), 1));
    match rest.as_str() {
        "volume up" | "louder" | "turn it up" | "turn up the volume" => return Some(PhoneCmd::Key("volume_up".into(), 3)),
        "volume down" | "quieter" | "turn it down" | "turn down the volume" => return Some(PhoneCmd::Key("volume_down".into(), 3)),
        "mute" | "silence" => return key("mute"),
        "pause" | "play" | "resume" | "pause music" | "play music" | "pause the music" | "resume music" | "pause the song" | "play pause" => return key("play_pause"),
        "next" | "skip" | "next song" | "skip song" | "next track" | "skip this song" => return key("next"),
        "previous" | "previous song" | "last song" | "previous track" => return key("previous"),
        "lock" | "lock screen" | "turn off the screen" | "screen off" => return key("lock"),
        "wake" | "wake up" | "unlock" | "turn on the screen" | "screen on" => return key("wake"),
        "go home" | "home" | "home screen" => return key("home"),
        "go back" | "back" => return key("back"),
        "show notifications" | "notifications" | "open notifications" => return key("notifications"),
        "screenshot" | "take a screenshot" | "take screenshot" | "capture the screen" => return Some(PhoneCmd::Screenshot),
        "status" | "connect" | "is it connected" => return Some(PhoneCmd::Status),
        _ => {}
    }
    if let Some(app) = strip_prefixes(&rest, &["open ", "launch ", "start ", "run "]) {
        if app.split_whitespace().count() > 4 || app.is_empty() {
            return None;
        }
        if looks_like_url(app) {
            return Some(PhoneCmd::OpenUrl(normalize_url(app)));
        }
        return Some(PhoneCmd::OpenApp(app.to_string()));
    }
    if let Some(site) = strip_prefixes(&rest, &["go to ", "visit ", "browse to "]) {
        return Some(PhoneCmd::OpenUrl(normalize_url(site)));
    }
    None
}

pub fn looks_like_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://") || (s.contains('.') && !s.contains(' ') && !has_file_ext(s))
}

fn has_file_ext(s: &str) -> bool {
    const EXTS: &[&str] = &[".pdf", ".docx", ".doc", ".txt", ".png", ".jpg", ".jpeg", ".xlsx", ".pptx", ".csv", ".md", ".zip", ".mp4", ".mp3"];
    EXTS.iter().any(|e| s.ends_with(e))
}

pub fn normalize_url(s: &str) -> String {
    let s = s.trim();
    if s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
    } else if s.contains('.') {
        format!("https://{s}")
    } else {
        format!("https://www.{}.com", s.to_lowercase().replace(' ', ""))
    }
}

/// Well-known sites, for "open leetcode" when there is no app of that name.
pub fn known_site(name: &str) -> Option<&'static str> {
    Some(match name.trim().to_lowercase().replace(' ', "").as_str() {
        "leetcode" => "https://leetcode.com",
        "youtube" | "yt" => "https://www.youtube.com",
        "github" => "https://github.com",
        "gmail" | "mail" => "https://mail.google.com",
        "google" => "https://www.google.com",
        "chatgpt" => "https://chatgpt.com",
        "claude" => "https://claude.ai",
        "codeforces" => "https://codeforces.com",
        "reddit" => "https://www.reddit.com",
        "twitter" | "x" => "https://x.com",
        "instagram" | "insta" => "https://www.instagram.com",
        "linkedin" => "https://www.linkedin.com",
        "netflix" => "https://www.netflix.com",
        "amazon" => "https://www.amazon.in",
        "maps" | "googlemaps" => "https://maps.google.com",
        "drive" | "googledrive" => "https://drive.google.com",
        "calendar" => "https://calendar.google.com",
        "whatsappweb" => "https://web.whatsapp.com",
        "stackoverflow" => "https://stackoverflow.com",
        "wikipedia" | "wiki" => "https://www.wikipedia.org",
        "nvidia" | "buildnvidia" => "https://build.nvidia.com",
        _ => return None,
    })
}

// ---------- timers ----------

fn word_number(w: &str) -> Option<f64> {
    Some(match w {
        "a" | "an" | "one" => 1.0,
        "two" => 2.0,
        "three" => 3.0,
        "four" => 4.0,
        "five" => 5.0,
        "ten" => 10.0,
        "fifteen" => 15.0,
        "twenty" => 20.0,
        "thirty" => 30.0,
        "half" => 0.5,
        _ => w.parse().ok()?,
    })
}

fn unit_secs(u: &str) -> Option<f64> {
    let u = u.trim_end_matches(['.', ',']);
    Some(match u {
        "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
        _ => return None,
    })
}

/// "remind me in 25 min to stretch", "timer 10 minutes", "set a timer for 1 hour"
fn parse_timer(lower: &str, original: &str) -> Option<Local> {
    let is_timer = lower.starts_with("remind") || lower.contains("timer") || lower.starts_with("wake me") || lower.starts_with("alarm");
    if !is_timer {
        return None;
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let mut secs = None;
    let mut end = 0;
    for i in 0..words.len() {
        // "25min" in one word
        let w = words[i];
        let split = w.find(|c: char| c.is_alphabetic()).filter(|&k| k > 0);
        if let Some(k) = split {
            if let (Some(n), Some(u)) = (w[..k].parse::<f64>().ok(), unit_secs(&w[k..])) {
                secs = Some(n * u);
                end = i + 1;
                break;
            }
        }
        if let Some(n) = word_number(w) {
            // "an hour", "half an hour", "25 min"
            let mut j = i + 1;
            if n == 0.5 && words.get(j).map(|w| *w == "an" || *w == "a").unwrap_or(false) {
                j += 1;
            }
            if let Some(u) = words.get(j).and_then(|u| unit_secs(u)) {
                secs = Some(n * u);
                end = j + 1;
                break;
            }
        }
    }
    let secs = secs?;
    // message: text after "to"/"that"/"about" following the time, or before "in"
    let orig_words: Vec<&str> = original.split_whitespace().collect();
    let tail: Vec<&str> = orig_words.iter().skip(end).copied().collect();
    let msg = match tail.first().map(|w| w.to_lowercase()) {
        Some(w) if w == "to" || w == "that" || w == "about" => tail[1..].join(" "),
        _ => {
            // "remind me to stretch in 25 min"
            let l = lower.find(" to ").and_then(|a| lower[a + 4..].find(" in ").map(|b| (a + 4, a + 4 + b)));
            match l {
                Some((a, b)) => original[a..b].to_string(),
                None => String::new(),
            }
        }
    };
    let message = if msg.trim().is_empty() { "Time's up!".to_string() } else { msg.trim().to_string() };
    Some(Local::Timer { seconds: secs.round().max(1.0) as u64, message })
}

// ---------- math ----------

/// "what's 18% of 2400", "12 * 7", "what is (3+4)^2"
pub fn parse_math(lower: &str) -> Option<String> {
    let mut e = lower.to_string();
    for p in ["what's ", "whats ", "what is ", "calculate ", "calc ", "compute ", "how much is "] {
        if let Some(r) = e.strip_prefix(p) {
            e = r.to_string();
        }
    }
    let e = e.trim().trim_end_matches(['?', '=']).trim().to_string();
    if !e.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    // "18% of 2400"
    if let Some((a, b)) = e.split_once("% of ") {
        let a = eval(a)?;
        let b = eval(b)?;
        return Some(fmt_num(a / 100.0 * b));
    }
    let expr = e.replace(" x ", " * ").replace('×', "*").replace('÷', "/").replace("plus", "+").replace("minus", "-").replace("times", "*").replace("divided by", "/");
    if !expr.chars().all(|c| c.is_ascii_digit() || " .+-*/^()%,".contains(c)) {
        return None;
    }
    if !expr.chars().any(|c| "+-*/^%".contains(c)) {
        return None;
    }
    eval(&expr).map(fmt_num)
}

pub fn fmt_num(v: f64) -> String {
    if v.is_nan() || v.is_infinite() {
        return "that's not a number I can count to".into();
    }
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// A small recursive-descent evaluator: + - * / ^ % (as percent) and parentheses.
pub fn eval(s: &str) -> Option<f64> {
    let toks: Vec<char> = s.chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    let mut p = Parser { t: &toks, i: 0 };
    let v = p.expr()?;
    if p.i == toks.len() {
        Some(v)
    } else {
        None
    }
}

struct Parser<'a> {
    t: &'a [char],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.t.get(self.i).copied()
    }
    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(c) = self.peek() {
            match c {
                '+' => {
                    self.i += 1;
                    v += self.term()?
                }
                '-' => {
                    self.i += 1;
                    v -= self.term()?
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn term(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(c) = self.peek() {
            match c {
                '*' => {
                    self.i += 1;
                    v *= self.power()?
                }
                '/' => {
                    self.i += 1;
                    v /= self.power()?
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        let b = self.unary()?;
        if self.peek() == Some('^') {
            self.i += 1;
            let e = self.power()?;
            return Some(b.powf(e));
        }
        Some(b)
    }
    fn unary(&mut self) -> Option<f64> {
        if self.peek() == Some('-') {
            self.i += 1;
            return Some(-self.unary()?);
        }
        if self.peek() == Some('+') {
            self.i += 1;
        }
        let mut v = self.atom()?;
        if self.peek() == Some('%') {
            self.i += 1;
            v /= 100.0;
        }
        Some(v)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.peek() == Some('(') {
            self.i += 1;
            let v = self.expr()?;
            if self.peek() != Some(')') {
                return None;
            }
            self.i += 1;
            return Some(v);
        }
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '.') {
            self.i += 1;
        }
        if start == self.i {
            return None;
        }
        self.t[start..self.i].iter().collect::<String>().parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math() {
        assert_eq!(parse_math("what's 18% of 2400"), Some("432".into()));
        assert_eq!(parse_math("12 * 7"), Some("84".into()));
        assert_eq!(parse_math("what is (3+4)^2?"), Some("49".into()));
        assert_eq!(parse_math("10 / 4"), Some("2.5".into()));
        assert_eq!(parse_math("2,400 x 3"), Some("7200".into()));
        assert_eq!(parse_math("what's up"), None);
        assert_eq!(parse_math("open 7zip"), None);
    }

    #[test]
    fn timers() {
        assert_eq!(parse("remind me in 25 min"), Some(Local::Timer { seconds: 1500, message: "Time's up!".into() }));
        assert_eq!(parse("remind me in 10 minutes to stretch"), Some(Local::Timer { seconds: 600, message: "stretch".into() }));
        assert_eq!(parse("remind me to drink water in 1 hour"), Some(Local::Timer { seconds: 3600, message: "drink water".into() }));
        assert_eq!(parse("set a timer for half an hour"), Some(Local::Timer { seconds: 1800, message: "Time's up!".into() }));
        assert_eq!(parse("timer 90s"), Some(Local::Timer { seconds: 90, message: "Time's up!".into() }));
    }

    #[test]
    fn opens_and_finds() {
        assert_eq!(parse("open spotify"), Some(Local::Open("spotify".into())));
        assert_eq!(parse("open github.com"), Some(Local::OpenUrl("https://github.com".into())));
        assert_eq!(parse("open my resume"), Some(Local::Find { query: "my resume".into(), then_open: true }));
        assert_eq!(parse("where is my resume?"), Some(Local::Find { query: "my resume".into(), then_open: false }));
        assert_eq!(parse("open report.pdf"), Some(Local::Find { query: "report.pdf".into(), then_open: true }));
        assert_eq!(known_site("LeetCode"), Some("https://leetcode.com"));
        assert_eq!(parse("move all screenshots to a folder"), None);
        assert_eq!(parse("what's in this pdf"), None);
    }

    #[test]
    fn phone_phrases() {
        assert_eq!(parse("open whatsapp on my phone"), Some(Local::Phone(PhoneCmd::OpenApp("whatsapp".into()))));
        assert_eq!(parse("phone: volume up"), Some(Local::Phone(PhoneCmd::Key("volume_up".into(), 3))));
        assert_eq!(parse("lock my phone"), Some(Local::Phone(PhoneCmd::Key("lock".into(), 1))));
        assert_eq!(parse("pause music on my phone"), Some(Local::Phone(PhoneCmd::Key("play_pause".into(), 1))));
        assert_eq!(parse("open youtube.com on my phone"), Some(Local::Phone(PhoneCmd::OpenUrl("https://youtube.com".into()))));
        assert_eq!(parse("take a screenshot on my phone"), Some(Local::Phone(PhoneCmd::Screenshot)));
        assert_eq!(parse("/phone pair 192.168.1.7:37123 482 913"), Some(Local::Phone(PhoneCmd::Pair { addr: "192.168.1.7:37123".into(), code: "482913".into() })));
        assert_eq!(parse("/phone connect 192.168.1.7:41234"), Some(Local::Phone(PhoneCmd::Connect(Some("192.168.1.7:41234".into())))));
        assert_eq!(parse("/phone"), Some(Local::Phone(PhoneCmd::Status)));
        // too fuzzy for keywords: the model handles it
        assert_eq!(parse("reply to mom on whatsapp on my phone"), None);
        assert_eq!(parse("open spotify"), Some(Local::Open("spotify".into())));
    }

    #[test]
    fn slash_commands() {
        assert_eq!(parse("/key nvapi-abc"), Some(Local::SetKey("nvapi-abc".into())));
        assert_eq!(parse("/skin Black"), Some(Local::Skin("black".into())));
        assert_eq!(parse("undo"), Some(Local::Undo));
        assert_eq!(parse("/look the play button"), Some(Local::Look("the play button".into())));
        assert_eq!(parse("/vision off"), Some(Local::Vision(Some(false))));
        assert_eq!(parse("/feedback the cat is cute"), Some(Local::Feedback("the cat is cute".into())));
        assert_eq!(parse("/audit"), Some(Local::Audit));
        assert_eq!(parse("/mode hosted"), Some(Local::Mode("hosted".into())));
    }
}
