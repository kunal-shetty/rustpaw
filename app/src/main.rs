//! Rustpaw: Rusty, a pixel-art cat that lives on your desktop and does what you tell it.
//!
//! One binary, two threads: the UI thread draws the cat and runs its state machine; a tokio
//! thread talks to Nemotron and runs tools. They talk over channels.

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
mod win;

use std::sync::{mpsc, Arc, Mutex};

const HELP: &str = "rustpaw [--preview <dir>] [--version]\n\
  (no arguments)     start Rusty on the desktop\n\
  --preview <dir>    render PNG previews of the cat, effects and widget\n\
  --export-icon <f>  write the cat icon as a .ico\n\
  --version          print the version";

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
    #[cfg(windows)]
    if let Err(e) = run() {
        brain::log(&format!("fatal: {e:#}"));
        win::message_box(&format!("Rustpaw couldn't start:\n{e:#}"));
    }
    #[cfg(not(windows))]
    eprintln!("Rustpaw v1 runs on Windows; macOS is next.");
}

#[cfg(windows)]
fn run() -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    if !win::claim_single_instance() {
        return Ok(());
    }
    win::set_dpi_aware();
    win::register_classes()?;

    let cfg = brain::Config::load();
    let store = Arc::new(brain::store::Store::open(&brain::config::data_dir().join("rustpaw.redb"))?);
    let index = brain::index::FileIndex::new(store.clone(), brain::safety::home());
    index.start_background();

    let overlay = win::Layered::create(false)?;
    let (ui_tx, ui_rx) = mpsc::channel();
    let (req_tx, req_rx) = tokio::sync::mpsc::unbounded_channel();
    let sink = Arc::new(ChannelSink { tx: Mutex::new(ui_tx), waker: win::Waker(overlay.hwnd.0 as isize) });
    let brain = brain::Brain::new(cfg.clone(), store.clone(), index, sink);

    std::thread::Builder::new().name("brain".into()).spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).max_blocking_threads(4).enable_all().build().expect("tokio runtime");
        rt.block_on(brain.run(req_rx));
    })?;

    let app = app::App::new(cfg, store, req_tx, ui_rx, overlay);
    brain::log(&format!("started in {:?}", started.elapsed()));
    app.run();
    Ok(())
}
