//! Rustpaw: Rusty, a pixel-art cat that lives on your desktop and does what you tell it.
//!
//! One binary, two threads: the UI thread draws the cat and runs its state machine; a tokio
//! thread talks to Nemotron and runs tools. They talk over channels. The settings window is
//! the same binary run as `rustpaw --settings`, in its own process.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod canvas;
mod cat;
mod panel;
mod png;
mod preview;
mod render;
mod sound;
mod sprites;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod updater;
#[cfg(windows)]
mod win;

use std::sync::{mpsc, Arc, Mutex};

#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const HELP: &str = "rustpaw [--preview <dir>] [--version]\n\
  (no arguments)     start Rusty on the desktop\n\
  --settings         open the settings window\n\
  --preview <dir>    render PNG previews of the cat, effects and widget\n\
  --export-icon <f>  write the cat icon as a .ico\n\
  --version          print the version";

/// At most this many automatic restarts after crashes within ten minutes.
const MAX_RESTARTS: usize = 3;

#[cfg(windows)]
struct ChannelSink {
    tx: Mutex<mpsc::Sender<brain::UiEvent>>,
    waker: win::Waker,
}

#[cfg(windows)]
impl brain::UiSink for ChannelSink {
    fn send(&self, ev: brain::UiEvent) {
        if self.tx.lock().map(|t| t.send(ev)).is_ok() {
            self.waker.wake();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("rustpaw {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--export-icon") {
        let path = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| "rustpaw.ico".into());
        if let Err(e) = preview::icon(&path) {
            eprintln!("icon export failed: {e}");
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| ".".into());
        match preview::all(&dir) {
            Ok(files) => files.iter().for_each(|p| println!("{}", p.display())),
            Err(e) => eprintln!("preview failed: {e}"),
        }
        return;
    }
    init_logging(if args.iter().any(|a| a == "--settings") { "settings" } else { "rustpaw" });
    #[cfg(windows)]
    if args.iter().any(|a| a == "--settings") {
        win::set_dpi_aware();
        if let Err(e) = settings::run() {
            brain::log(&format!("settings: {e:#}"));
            win::message_box(&format!("The settings window couldn't open:\n{e:#}\n\nYou can still edit config.toml from the tray menu."));
        }
        return;
    }
    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();
    install_panic_hook();
    #[cfg(windows)]
    if let Err(e) = run(args.iter().any(|a| a == "--restarted")) {
        brain::log(&format!("fatal: {e:#}"));
        win::message_box(&format!("Rustpaw couldn't start:\n{e:#}"));
    }
    #[cfg(not(windows))]
    eprintln!("Rustpaw v1 runs on Windows.");
}

/// Daily-rotated log files in %APPDATA%\Rustpaw\logs, a week kept.
fn init_logging(prefix: &str) {
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(prefix)
        .filename_suffix("log")
        .max_log_files(7)
        .build(brain::logs_dir());
    if let Ok(a) = appender {
        let _ = tracing_subscriber::fmt().with_writer(a).with_ansi(false).with_target(false).try_init();
    }
}

fn crash_dir() -> std::path::PathBuf {
    let d = brain::config::data_dir().join("crash");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Marks a running session; a marker left over at startup means the last run didn't exit cleanly.
fn session_marker() -> std::path::PathBuf {
    brain::config::data_dir().join("session.lock")
}

/// The session ended cleanly (quit, or Windows signing out).
pub fn session_end() {
    let _ = std::fs::remove_file(session_marker());
}

/// Log any panic with a backtrace, keep it for an opt-in crash report, and bring the cat back.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let report = format!("rustpaw {} panicked on thread '{thread}' at {}:\n{info}\n\n{bt}", env!("CARGO_PKG_VERSION"), chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let _ = std::fs::write(crash_dir().join("last_crash.txt"), &report);
        brain::log(&format!("PANIC on '{thread}': {info}"));
        // restart, unless it keeps crashing
        let log = crash_dir().join("restarts.txt");
        let now = chrono::Utc::now().timestamp();
        let mut recent: Vec<i64> = std::fs::read_to_string(&log).unwrap_or_default().lines().filter_map(|l| l.trim().parse().ok()).filter(|t| now - t < 600).collect();
        if recent.len() < MAX_RESTARTS {
            recent.push(now);
            let _ = std::fs::write(&log, recent.iter().map(|t| t.to_string()).collect::<Vec<_>>().join("\n"));
            #[cfg(windows)]
            {
                let ok = win::spawn_self(&["--restarted"]);
                brain::log(&format!("restarting after the crash: {ok}"));
            }
        } else {
            brain::log("crashed too often; not restarting");
        }
        // one thread dying must not leave a half-working cat: end the whole process
        std::process::abort();
    }));
}

#[cfg(windows)]
fn run(restarted: bool) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    // after a crash, wait for the old process to finish exiting
    if !win::claim_single_instance(if restarted { 10_000 } else { 0 }) {
        return Ok(());
    }
    win::set_dpi_aware();
    win::register_classes()?;

    let cfg = brain::Config::load();
    let store = Arc::new(brain::store::Store::open(&brain::config::data_dir().join("rustpaw.redb"))?);
    // crash-free sessions: a leftover marker means the last session died
    let marker = session_marker();
    if marker.exists() {
        store.bump("crashes");
        brain::log("the last session didn't exit cleanly");
    }
    store.bump("sessions");
    let _ = std::fs::write(&marker, std::process::id().to_string());
    if store.meta("installed_ts").is_none() {
        let _ = store.set_meta("installed_ts", &chrono::Utc::now().timestamp().to_string());
    }

    let index = brain::index::FileIndex::new(store.clone(), brain::safety::home());
    index.start_background();

    let overlay = win::Layered::create(false)?;
    win::watch_session(overlay.hwnd);
    let (ui_tx, ui_rx) = mpsc::channel();
    let (req_tx, req_rx) = tokio::sync::mpsc::unbounded_channel();
    let waker = win::Waker(overlay.hwnd.0 as isize);
    let sink = Arc::new(ChannelSink { tx: Mutex::new(ui_tx), waker });
    let brain = brain::Brain::new(cfg.clone(), store.clone(), index, sink);

    std::thread::Builder::new().name("brain".into()).spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).max_blocking_threads(4).enable_all().build().expect("tokio runtime");
        rt.block_on(brain.run(req_rx));
    })?;

    let app = app::App::new(cfg, store, req_tx, ui_rx, overlay, waker, restarted);
    brain::log(&format!("started v{} in {:?}{}", env!("CARGO_PKG_VERSION"), started.elapsed(), if restarted { " (after a crash)" } else { "" }));
    app.run();
    session_end();
    brain::log("clean exit");
    Ok(())
}
