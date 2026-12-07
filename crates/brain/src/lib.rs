//! Rustpaw's brain. Runs on a tokio thread and never touches the UI directly: it talks to the
//! cat through [`protocol::UiEvent`]s and receives [`protocol::Request`]s.

pub mod agent;
pub mod config;
pub mod docs;
pub mod index;
pub mod llm;
pub mod local;
pub mod os;
pub mod protocol;
pub mod safety;
pub mod secrets;
pub mod store;
pub mod tools;
pub mod vision;

pub use agent::{Brain, UiSink};
pub use config::Config;
pub use protocol::*;

use std::io::Write;

/// Append a line to %APPDATA%\Rustpaw\rustpaw.log (kept under 1 MB). Logs stay on the device.
pub fn log(msg: &str) {
    let path = config::data_dir().join("rustpaw.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
    }
    if cfg!(debug_assertions) {
        eprintln!("{msg}");
    }
}
