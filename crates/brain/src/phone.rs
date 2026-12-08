//! Android phone control over ADB (wireless debugging).
//!
//! Rusty runs on Windows, but can reach an Android phone that has Wireless debugging turned on
//! (Settings → Developer options → Wireless debugging). Pair once with the six-digit code, then
//! the phone reconnects by itself (adb finds it over mDNS on the local network).
//!
//! The model never gets a shell. Every phone tool maps to a fixed command line built here, and
//! every value that reaches the phone's shell is validated and single-quoted first.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Where adb lives: the configured path, then PATH, then the usual SDK folders.
pub fn find_adb(configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        return p.exists().then_some(p);
    }
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut roots: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    if let Some(local) = dirs::data_local_dir() {
        roots.push(local.join("Android").join("Sdk"));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("AppData").join("Local").join("Android").join("Sdk"));
    }
    roots.into_iter().map(|r| r.join("platform-tools").join(exe)).find(|p| p.is_file())
}

/// Quote one argument for the phone's `sh`: 'it'\''s'.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// `host:port` with a sane host and a port number. Accepts IPv4, hostnames and `[v6]`.
pub fn valid_host_port(s: &str) -> bool {
    let Some((host, port)) = s.trim().rsplit_once(':') else { return false };
    let port_ok = port.parse::<u16>().map(|p| p > 0).unwrap_or(false);
    let host_ok = !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-[]:".contains(c));
    port_ok && host_ok
}

/// A Java package name, e.g. `com.spotify.music`.
pub fn valid_package(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() >= 2
        && s.len() <= 200
        && parts.iter().all(|p| !p.is_empty() && p.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// A phone number for the dialer: digits, spaces, dashes, brackets and one leading `+`.
pub fn clean_phone_number(s: &str) -> Option<String> {
    let s = s.trim();
    let digits: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
    let ok = s.chars().all(|c| c.is_ascii_digit() || " -()+".contains(c)) && digits.chars().filter(|c| c.is_ascii_digit()).count() >= 3 && digits.rfind('+').map(|i| i == 0).unwrap_or(true);
    ok.then_some(digits)
}

/// Text for `input text`: printable ASCII only (that's all `input` can type), spaces as `%s`.
pub fn input_text_arg(s: &str) -> Result<String, String> {
    if s.is_empty() {
        return Err("nothing to type".into());
    }
    if s.chars().count() > 500 {
        return Err("that's too much to type at once (500 characters max)".into());
    }
    if let Some(c) = s.chars().find(|c| !(c.is_ascii_graphic() || *c == ' ')) {
        return Err(format!("I can only type plain English letters, numbers and symbols on the phone (not '{c}')"));
    }
    Ok(sh_quote(&s.replace(' ', "%s")))
}

/// Named keys the model may press.
pub fn keycode(name: &str) -> Option<&'static str> {
    Some(match name.trim().to_lowercase().replace([' ', '-'], "_").as_str() {
        "home" => "KEYCODE_HOME",
        "back" => "KEYCODE_BACK",
        "recents" | "recent_apps" | "app_switch" | "overview" => "KEYCODE_APP_SWITCH",
        "volume_up" | "louder" => "KEYCODE_VOLUME_UP",
        "volume_down" | "quieter" => "KEYCODE_VOLUME_DOWN",
        "mute" | "volume_mute" => "KEYCODE_VOLUME_MUTE",
        "play_pause" | "play" | "pause" => "KEYCODE_MEDIA_PLAY_PAUSE",
        "next" | "next_track" | "skip" => "KEYCODE_MEDIA_NEXT",
        "previous" | "previous_track" | "prev" => "KEYCODE_MEDIA_PREVIOUS",
        "lock" | "sleep" | "screen_off" => "KEYCODE_SLEEP",
        "wake" | "wakeup" | "screen_on" | "unlock" => "KEYCODE_WAKEUP",
        "power" => "KEYCODE_POWER",
        "enter" => "KEYCODE_ENTER",
        "camera" => "KEYCODE_CAMERA",
        "search" => "KEYCODE_SEARCH",
        "brightness_up" => "KEYCODE_BRIGHTNESS_UP",
        "brightness_down" => "KEYCODE_BRIGHTNESS_DOWN",
        _ => return None,
    })
}

pub const KEY_NAMES: &[&str] = &[
    "home", "back", "recents", "volume_up", "volume_down", "mute", "play_pause", "next", "previous", "lock", "wake", "power", "enter", "camera", "search", "brightness_up", "brightness_down", "notifications", "quick_settings", "collapse",
];

/// Common app names → package (or a special launch intent for system apps that differ per brand).
pub fn known_app(name: &str) -> Option<&'static str> {
    Some(match name.trim().to_lowercase().replace(' ', "").as_str() {
        "whatsapp" => "com.whatsapp",
        "whatsappbusiness" => "com.whatsapp.w4b",
        "instagram" | "insta" => "com.instagram.android",
        "youtube" | "yt" => "com.google.android.youtube",
        "youtubemusic" | "ytmusic" => "com.google.android.apps.youtube.music",
        "spotify" => "com.spotify.music",
        "chrome" | "googlechrome" => "com.android.chrome",
        "gmail" | "mail" => "com.google.android.gm",
        "maps" | "googlemaps" => "com.google.android.apps.maps",
        "photos" | "googlephotos" | "gallery" => "com.google.android.apps.photos",
        "drive" | "googledrive" => "com.google.android.apps.docs",
        "calendar" => "com.google.android.calendar",
        "messages" | "sms" => "com.google.android.apps.messaging",
        "playstore" | "play" | "googleplay" => "com.android.vending",
        "settings" => "com.android.settings",
        "telegram" => "org.telegram.messenger",
        "snapchat" | "snap" => "com.snapchat.android",
        "twitter" | "x" => "com.twitter.android",
        "netflix" => "com.netflix.mediaclient",
        "linkedin" => "com.linkedin.android",
        "discord" => "com.discord",
        "reddit" => "com.reddit.frontpage",
        "facebook" | "fb" => "com.facebook.katana",
        "messenger" => "com.facebook.orca",
        "zoom" => "us.zoom.videomeetings",
        "teams" | "microsoftteams" => "com.microsoft.teams",
        "outlook" => "com.microsoft.office.outlook",
        "phonepe" => "com.phonepe.app",
        "gpay" | "googlepay" => "com.google.android.apps.nbu.paisa.user",
        "paytm" => "net.one97.paytm",
        "swiggy" => "in.swiggy.android",
        "zomato" => "com.application.zomato",
        "amazon" => "in.amazon.mShop.android.shopping",
        "flipkart" => "com.flipkart.android",
        "uber" => "com.ubercab",
        "ola" => "com.olacabs.customer",
        "keep" | "googlekeep" => "com.google.android.keep",
        "clock" => "com.google.android.deskclock",
        "calculator" => "com.google.android.calculator",
        "files" | "filesbygoogle" => "com.google.android.apps.nbu.files",
        "contacts" => "com.google.android.contacts",
        "phone" | "dialer" => "com.google.android.dialer",
        _ => return None,
    })
}

/// Apps that are better opened with an intent than a package (the package differs per brand).
pub fn intent_for(name: &str) -> Option<&'static str> {
    Some(match name.trim().to_lowercase().replace(' ', "").as_str() {
        "camera" => "android.media.action.STILL_IMAGE_CAMERA",
        "video" | "videocamera" => "android.media.action.VIDEO_CAMERA",
        "settings" => "android.settings.SETTINGS",
        "wifi" | "wifisettings" => "android.settings.WIFI_SETTINGS",
        "bluetooth" => "android.settings.BLUETOOTH_SETTINGS",
        "battery" => "android.intent.action.POWER_USAGE_SUMMARY",
        "dialer" | "phone" => "android.intent.action.DIAL",
        _ => return None,
    })
}

/// Pick the installed package that best matches a spoken app name.
pub fn best_package<'a>(packages: &'a [String], name: &str) -> Option<&'a str> {
    if let Some(pkg) = known_app(name) {
        if let Some(p) = packages.iter().find(|p| p.as_str() == pkg) {
            return Some(p);
        }
    }
    let n = name.trim().to_lowercase();
    if valid_package(&n) {
        return packages.iter().find(|p| p.as_str() == n).map(|s| s.as_str());
    }
    let words: Vec<String> = n.split_whitespace().map(|w| w.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return None;
    }
    let joined = words.concat();
    const NOISE: &[&str] = &["com", "android", "google", "apps", "app", "org", "net", "in", "co", "mobile", "client"];
    let mut best: Option<(i32, &str)> = None;
    for p in packages {
        let segs: Vec<&str> = p.split('.').filter(|s| !NOISE.contains(s)).collect();
        if segs.is_empty() {
            continue;
        }
        let lp = p.to_lowercase();
        let mut score = 0;
        if segs.iter().any(|s| *s == joined) {
            score = 100;
        } else if segs.iter().any(|s| s.starts_with(&joined)) {
            score = 80;
        } else if words.iter().all(|w| segs.iter().any(|s| s.contains(w.as_str()))) {
            score = 60;
        } else if joined.len() >= 4 && lp.contains(&joined) {
            score = 40;
        }
        if score == 0 {
            continue;
        }
        // shorter packages are more often the main app ("com.spotify.music" over "com.spotify.lite.plugin")
        score -= (p.len() as i32 / 8).min(15);
        // user apps over system overlays
        if p.starts_with("com.android.") || p.contains(".overlay") || p.contains("auto_generated") {
            score -= 20;
        }
        if best.map(|(s, _)| score > s).unwrap_or(true) {
            best = Some((score, p));
        }
    }
    best.filter(|(s, _)| *s > 20).map(|(_, p)| p)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub serial: String,
    pub state: String,
    pub model: String,
}

impl Device {
    pub fn is_wireless(&self) -> bool {
        self.serial.contains(':') || self.serial.contains("._adb-tls-connect")
    }
    pub fn label(&self) -> String {
        if self.model.is_empty() {
            self.serial.clone()
        } else {
            self.model.replace('_', " ")
        }
    }
}

/// Parse `adb devices -l`.
pub fn parse_devices(out: &str) -> Vec<Device> {
    out.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let serial = parts.next()?.to_string();
            let state = parts.next()?.to_string();
            let model = parts.find_map(|p| p.strip_prefix("model:")).unwrap_or("").to_string();
            Some(Device { serial, state, model })
        })
        .collect()
}

/// One entry of `adb mdns services`.
#[derive(Clone, Debug, PartialEq)]
pub struct MdnsService {
    pub name: String,
    pub kind: String,
    pub addr: String,
}

/// Parse `adb mdns services`: lines like "adb-R5CT3-xyz `<tab>` _adb-tls-connect._tcp `<tab>` 192.168.1.7:37005".
pub fn parse_mdns(out: &str) -> Vec<MdnsService> {
    out.lines()
        .filter_map(|l| {
            let parts: Vec<&str> = l.split_whitespace().collect();
            if parts.len() < 3 || !parts[1].starts_with("_adb") {
                return None;
            }
            Some(MdnsService { name: parts[0].to_string(), kind: parts[1].trim_end_matches('.').to_string(), addr: parts[2].to_string() })
        })
        .collect()
}

/// Battery level and charging state from `dumpsys battery`.
pub fn parse_battery(out: &str) -> Option<(u32, bool)> {
    let mut level = None;
    let mut charging = false;
    for l in out.lines().map(str::trim) {
        if let Some(v) = l.strip_prefix("level:") {
            level = v.trim().parse().ok();
        }
        if let Some(v) = l.strip_prefix("status:") {
            // 2 = charging, 5 = full
            charging = matches!(v.trim(), "2" | "5");
        }
    }
    level.map(|l| (l, charging))
}

/// Screen size from `wm size` ("Physical size: 1080x2400", maybe an "Override size").
pub fn parse_wm_size(out: &str) -> Option<(u32, u32)> {
    let line = out.lines().find(|l| l.starts_with("Override size")).or_else(|| out.lines().find(|l| l.contains("size:")))?;
    let (w, h) = line.rsplit(':').next()?.trim().split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// A raw `screencap` frame (no `-p`): 12- or 16-byte header, then RGBA8888 rows.
/// Returns BGRA (what the vision encoder wants) and the size.
pub fn raw_screencap_to_bgra(raw: &[u8]) -> Result<(Vec<u8>, usize, usize), String> {
    if raw.len() < 16 {
        return Err("the phone sent an empty screenshot (is the screen on?)".into());
    }
    let w = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as usize;
    let h = u32::from_le_bytes(raw[4..8].try_into().unwrap()) as usize;
    let format = u32::from_le_bytes(raw[8..12].try_into().unwrap());
    if w == 0 || h == 0 || w > 10_000 || h > 10_000 {
        return Err("the phone's screenshot had a strange size".into());
    }
    if format != 1 && format != 2 {
        // 1 = RGBA_8888, 2 = RGBX_8888
        return Err(format!("the phone uses a screen format I can't read ({format})"));
    }
    let px = w * h * 4;
    let header = match raw.len().checked_sub(px) {
        Some(12) => 12,
        Some(16) => 16,
        _ => return Err("the phone's screenshot was cut short".into()),
    };
    let mut out = raw[header..header + px].to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    Ok((out, w, h))
}

/// Newest-first camera file names from `ls -t`, only plain photo/video names.
pub fn parse_media_listing(out: &str, limit: usize) -> Vec<String> {
    const EXTS: &[&str] = &["jpg", "jpeg", "png", "heic", "webp", "mp4", "gif", "dng"];
    out.lines()
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.contains('/') && !n.starts_with('.') && !n.contains(['\'', '"', '`', '$', '\\']))
        .filter(|n| n.rsplit_once('.').map(|(_, e)| EXTS.contains(&e.to_lowercase().as_str())).unwrap_or(false))
        .take(limit)
        .map(String::from)
        .collect()
}

// ---------------- running adb ----------------

#[derive(Debug)]
pub struct AdbOut {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub text: String,
}

/// A handle on the adb binary and the phone it talks to.
pub struct Adb {
    pub path: PathBuf,
    packages: Mutex<Option<(String, Instant, Vec<String>)>>,
}

impl Adb {
    pub fn new(path: PathBuf) -> Adb {
        Adb { path, packages: Mutex::new(None) }
    }

    /// Run adb with plain arguments (never through a local shell).
    pub async fn run(&self, args: &[&str], timeout: Duration) -> Result<AdbOut, String> {
        let mut cmd = tokio::process::Command::new(&self.path);
        cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        {
            // no console window flashing up
            cmd.creation_flags(0x0800_0000);
        }
        let child = cmd.spawn().map_err(|e| format!("couldn't start adb ({e})"))?;
        let out = match tokio::time::timeout(timeout, child.wait_with_output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => return Err(format!("adb failed ({e})")),
            Err(_) => return Err("the phone took too long to answer".into()),
        };
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        if !out.stderr.is_empty() {
            text.push_str(&String::from_utf8_lossy(&out.stderr));
        }
        Ok(AdbOut { ok: out.status.success(), stdout: out.stdout, text })
    }

    pub async fn devices(&self) -> Vec<Device> {
        match self.run(&["devices", "-l"], Duration::from_secs(8)).await {
            Ok(o) => parse_devices(&o.text),
            Err(_) => vec![],
        }
    }

    pub async fn mdns(&self) -> Vec<MdnsService> {
        match self.run(&["mdns", "services"], Duration::from_secs(6)).await {
            Ok(o) => parse_mdns(&o.text),
            Err(_) => vec![],
        }
    }

    /// `adb pair host:port code`.
    pub async fn pair(&self, addr: &str, code: &str) -> Result<String, String> {
        if !valid_host_port(addr) {
            return Err("that doesn't look like an address. It's shown under \"Pair device with pairing code\", like 192.168.1.7:37123".into());
        }
        let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
        if code.len() != 6 {
            return Err("the pairing code is the 6 digits on the phone's pairing screen".into());
        }
        let o = self.run(&["pair", addr, &code], Duration::from_secs(20)).await?;
        if o.text.to_lowercase().contains("successfully paired") {
            Ok(o.text.trim().to_string())
        } else {
            Err(first_line(&o.text, "pairing failed"))
        }
    }

    /// `adb connect host:port`.
    pub async fn connect(&self, addr: &str) -> Result<(), String> {
        if !valid_host_port(addr) {
            return Err("that doesn't look like an address (e.g. 192.168.1.7:41234)".into());
        }
        let o = self.run(&["connect", addr], Duration::from_secs(12)).await?;
        let t = o.text.to_lowercase();
        if t.contains("connected to") && !t.contains("failed") && !t.contains("cannot") {
            Ok(())
        } else {
            Err(first_line(&o.text, "couldn't connect"))
        }
    }

    pub async fn disconnect(&self, addr: Option<&str>) {
        let mut args = vec!["disconnect"];
        if let Some(a) = addr.filter(|a| valid_host_port(a)) {
            args.push(a);
        }
        let _ = self.run(&args, Duration::from_secs(6)).await;
    }

    /// Run a fixed command line on the phone. Every piece must already be safe for the
    /// phone's shell (constants, or values passed through [`sh_quote`]).
    pub async fn shell(&self, serial: &str, line: &str, timeout: Duration) -> Result<AdbOut, String> {
        self.run(&["-s", serial, "shell", line], timeout).await
    }

    /// Raw bytes from `exec-out` (screenshots).
    pub async fn exec_out(&self, serial: &str, line: &str, timeout: Duration) -> Result<Vec<u8>, String> {
        let o = self.run(&["-s", serial, "exec-out", line], timeout).await?;
        if !o.ok {
            return Err(first_line(&o.text, "the phone didn't answer"));
        }
        Ok(o.stdout)
    }

    pub async fn pull(&self, serial: &str, remote: &str, local: &Path) -> Result<(), String> {
        let l = local.to_string_lossy().to_string();
        let o = self.run(&["-s", serial, "pull", "-a", remote, &l], Duration::from_secs(120)).await?;
        if o.ok {
            Ok(())
        } else {
            Err(first_line(&o.text, "copy from the phone failed"))
        }
    }

    pub async fn push(&self, serial: &str, local: &Path, remote: &str) -> Result<(), String> {
        let l = local.to_string_lossy().to_string();
        let o = self.run(&["-s", serial, "push", &l, remote], Duration::from_secs(300)).await?;
        if o.ok {
            Ok(())
        } else {
            Err(first_line(&o.text, "copy to the phone failed"))
        }
    }

    /// Installed packages, cached for ten minutes per device.
    pub async fn packages(&self, serial: &str) -> Vec<String> {
        if let Some((s, at, list)) = self.packages.lock().unwrap().as_ref() {
            if s == serial && at.elapsed() < Duration::from_secs(600) {
                return list.clone();
            }
        }
        let list: Vec<String> = match self.shell(serial, "pm list packages", Duration::from_secs(15)).await {
            Ok(o) => o.text.lines().filter_map(|l| l.trim().strip_prefix("package:")).filter(|p| valid_package(p)).map(String::from).collect(),
            Err(_) => vec![],
        };
        if !list.is_empty() {
            *self.packages.lock().unwrap() = Some((serial.to_string(), Instant::now(), list.clone()));
        }
        list
    }
}

pub fn first_line(s: &str, fallback: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.trim_start_matches("error: ").to_string()).unwrap_or_else(|| fallback.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_keeps_values_inert() {
        assert_eq!(sh_quote("hello"), "'hello'");
        assert_eq!(sh_quote("it's; rm -rf /"), r"'it'\''s; rm -rf /'");
        assert_eq!(input_text_arg("hi there").unwrap(), "'hi%sthere'");
        assert_eq!(input_text_arg("a'b").unwrap(), r"'a'\''b'");
        assert!(input_text_arg("नमस्ते").is_err());
        assert!(input_text_arg("").is_err());
    }

    #[test]
    fn validation() {
        assert!(valid_host_port("192.168.1.7:37123"));
        assert!(valid_host_port("pixel.local:5555"));
        assert!(!valid_host_port("192.168.1.7"));
        assert!(!valid_host_port("1.2.3.4:99999"));
        assert!(!valid_host_port("a b:5555"));
        assert!(!valid_host_port("x;reboot:5555"));
        assert!(valid_package("com.spotify.music"));
        assert!(!valid_package("spotify"));
        assert!(!valid_package("com.x;reboot"));
        assert_eq!(clean_phone_number("+91 98765-43210").as_deref(), Some("+919876543210"));
        assert_eq!(clean_phone_number("call mom"), None);
        assert_eq!(clean_phone_number("12+34"), None);
        assert_eq!(keycode("Volume Up"), Some("KEYCODE_VOLUME_UP"));
        assert_eq!(keycode("reboot"), None);
    }

    #[test]
    fn parses_adb_output() {
        let d = parse_devices("List of devices attached\n192.168.1.7:41234 device product:x model:Pixel_8 device:shiba transport_id:3\nemulator-5554 offline\n\n");
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].label(), "Pixel 8");
        assert!(d[0].is_wireless());
        assert_eq!(d[1].state, "offline");
        let m = parse_mdns("List of discovered mdns services\nadb-R5CT-abc\t_adb-tls-connect._tcp\t192.168.1.7:41234\nadb-R5CT-abc\t_adb-tls-pairing._tcp\t192.168.1.7:37123\n");
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].kind, "_adb-tls-connect._tcp");
        assert_eq!(m[1].addr, "192.168.1.7:37123");
        assert_eq!(parse_battery("Current Battery Service state:\n  AC powered: false\n  status: 2\n  level: 76\n"), Some((76, true)));
        assert_eq!(parse_wm_size("Physical size: 1080x2400\n"), Some((1080, 2400)));
        assert_eq!(parse_wm_size("Physical size: 1440x3120\nOverride size: 1080x2340\n"), Some((1080, 2340)));
        let files = parse_media_listing("PXL_2.jpg\n.thumb\nPXL_1.mp4\nnotes.txt\nbad'name.jpg\n", 5);
        assert_eq!(files, vec!["PXL_2.jpg", "PXL_1.mp4"]);
    }

    #[test]
    fn package_matching() {
        let pkgs: Vec<String> = ["com.spotify.music", "com.whatsapp", "com.google.android.youtube", "com.android.chrome", "org.telegram.messenger", "com.duolingo", "com.android.settings", "com.spotify.lite"].iter().map(|s| s.to_string()).collect();
        assert_eq!(best_package(&pkgs, "Spotify"), Some("com.spotify.music"));
        assert_eq!(best_package(&pkgs, "whatsapp"), Some("com.whatsapp"));
        assert_eq!(best_package(&pkgs, "duolingo"), Some("com.duolingo"));
        assert_eq!(best_package(&pkgs, "telegram"), Some("org.telegram.messenger"));
        assert_eq!(best_package(&pkgs, "candy crush"), None);
    }

    #[test]
    fn raw_screencap() {
        let mut raw = vec![];
        raw.extend_from_slice(&2u32.to_le_bytes());
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes()); // colour space (Android 9+)
        raw.extend_from_slice(&[10, 20, 30, 255, 40, 50, 60, 255]);
        let (bgra, w, h) = raw_screencap_to_bgra(&raw).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(&bgra[..4], &[30, 20, 10, 255]);
        assert!(raw_screencap_to_bgra(&raw[..18]).is_err());
    }
}
