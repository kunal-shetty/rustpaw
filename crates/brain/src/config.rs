//! User settings, stored as TOML in the app data folder.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const NVIDIA_BASE_URL: &str = "https://integrate.api.nvidia.com/v1";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub cat: CatConfig,
    pub ai: AiConfig,
    pub safety: SafetyConfig,
    /// Global hotkey for the command bar, e.g. "Ctrl+Space" or "Alt+Shift+K".
    pub hotkey: String,
    /// "HH:MM-HH:MM": no sounds, no wandering, no critters.
    pub quiet_hours: String,
    pub sounds: bool,
    /// Seasonal weather effects (snow in December).
    pub seasonal: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CatConfig {
    /// Pixel scale, 2..=5.
    pub size: u32,
    /// orange, black, gray, white, calico, siamese
    pub skin: String,
    /// none, party, santa, crown, bow
    pub hat: String,
    pub chase_cursor: bool,
    /// Allow the cat to hop onto window title bars.
    pub perch_on_windows: bool,
    /// Wander around when idle.
    pub wander: bool,
    /// Minutes without input before the cat sleeps.
    pub sleep_after_minutes: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AiConfig {
    /// Any OpenAI-compatible endpoint.
    pub base_url: String,
    /// Small, fast model for most commands.
    pub model_fast: String,
    /// Larger model for multi-step plans.
    pub model_smart: String,
    /// Seconds before the cat gives up with a shrug.
    pub timeout_secs: u64,
    pub max_steps: usize,
    /// Vision model that looks at screenshots to find things on screen.
    pub model_vision: String,
    /// Screen vision: "ask" (confirm once), "on" or "off".
    pub screen_vision: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SafetyConfig {
    /// Tools that need a confirm dialog. create_folder, move_files and rename_file are always
    /// confirm-tier unless removed here.
    pub confirm: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            cat: CatConfig::default(),
            ai: AiConfig::default(),
            safety: SafetyConfig::default(),
            hotkey: "Ctrl+Space".into(),
            quiet_hours: "23:00-08:00".into(),
            sounds: true,
            seasonal: true,
        }
    }
}

impl Default for CatConfig {
    fn default() -> Self {
        CatConfig {
            size: 3,
            skin: "orange".into(),
            hat: "none".into(),
            chase_cursor: true,
            perch_on_windows: true,
            wander: true,
            sleep_after_minutes: 5,
        }
    }
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig {
            base_url: NVIDIA_BASE_URL.into(),
            model_fast: "nvidia/nemotron-3.5-bolt-e4b".into(),
            model_smart: "nvidia/nemotron-3-super-120b-a12b".into(),
            timeout_secs: 15,
            max_steps: 5,
            model_vision: "nvidia/nemotron-nano-12b-v2-vl".into(),
            screen_vision: "ask".into(),
        }
    }
}

impl Default for SafetyConfig {
    fn default() -> Self {
        SafetyConfig { confirm: vec!["create_folder".into(), "move_files".into(), "rename_file".into()] }
    }
}

/// %APPDATA%\Rustpaw (or the platform equivalent).
pub fn data_dir() -> PathBuf {
    let d = dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("Rustpaw");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

impl Config {
    /// Load the config, writing defaults on first run.
    pub fn load() -> Config {
        let p = config_path();
        match std::fs::read_to_string(&p) {
            Ok(s) => toml::from_str(&s).unwrap_or_else(|e| {
                crate::log(&format!("config.toml is invalid, using defaults: {e}"));
                Config::default()
            }),
            Err(_) => {
                let c = Config::default();
                let _ = c.save();
                c
            }
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let body = toml::to_string_pretty(self)?;
        let header = "# Rustpaw settings. Edit and choose \"Reload settings\" from the tray.\n\
                      # The API key is not stored here: it lives in the OS keychain (type /key <key> in the command bar).\n\n";
        std::fs::write(config_path(), format!("{header}{body}"))?;
        Ok(())
    }

    /// Whether `now` (minutes since midnight) falls inside quiet hours.
    pub fn is_quiet_at(&self, minutes: u32) -> bool {
        let Some((a, b)) = self.quiet_hours.split_once('-') else { return false };
        let parse = |s: &str| -> Option<u32> {
            let (h, m) = s.trim().split_once(':')?;
            Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
        };
        let (Some(a), Some(b)) = (parse(a), parse(b)) else { return false };
        if a <= b {
            minutes >= a && minutes < b
        } else {
            minutes >= a || minutes < b
        }
    }

    pub fn is_quiet_now(&self) -> bool {
        use chrono::Timelike;
        let now = chrono::Local::now();
        self.is_quiet_at(now.hour() * 60 + now.minute())
    }

    pub fn needs_confirm(&self, tool: &str) -> bool {
        self.safety.confirm.iter().any(|t| t == tool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_wrap_midnight() {
        let c = Config::default();
        assert!(c.is_quiet_at(23 * 60 + 30));
        assert!(c.is_quiet_at(2 * 60));
        assert!(!c.is_quiet_at(12 * 60));
        assert!(!c.is_quiet_at(8 * 60));
    }

    #[test]
    fn round_trips_and_fills_missing_fields() {
        let c: Config = toml::from_str("hotkey = \"Alt+K\"\n[cat]\nsize = 4\n").unwrap();
        assert_eq!(c.hotkey, "Alt+K");
        assert_eq!(c.cat.size, 4);
        assert_eq!(c.cat.skin, "orange");
        let s = toml::to_string(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&s).unwrap(), c);
    }
}
