//! Rustpaw's brain. Runs on a tokio thread and never touches the UI directly: it talks to the
//! cat through [`protocol::UiEvent`]s and receives [`protocol::Request`]s.

pub mod agent;
pub mod config;
pub mod docs;
pub mod hosted;
pub mod index;
pub mod llm;
pub mod local;
pub mod os;
pub mod phone;
pub mod phone_agent;
pub mod protocol;
pub mod safety;
pub mod secrets;
pub mod store;
pub mod tools;
pub mod vision;

pub use agent::{make_client, Brain, UiSink};
pub use config::Config;
pub use protocol::*;


/// Log a line. The app installs a `tracing` subscriber that writes daily-rotated files to
/// %APPDATA%\Rustpaw\logs (a week is kept); logs stay on the device.
pub fn log(msg: &str) {
    tracing::info!("{msg}");
    if cfg!(debug_assertions) && !tracing::dispatcher::has_been_set() {
        eprintln!("{msg}");
    }
}

/// Where the rotating log files live.
pub fn logs_dir() -> std::path::PathBuf {
    let d = config::data_dir().join("logs");
    let _ = std::fs::create_dir_all(&d);
    d
}
