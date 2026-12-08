//! Messages between the UI thread (the cat) and the brain (tokio thread).
//!
//! The UI never waits on the network: it sends [`Request`]s and receives [`UiEvent`]s.
//! Tools hand the cat a [`Scene`] to play; the real action runs only after the scene's
//! `done` channel fires, i.e. after the animation has reached its target.

use fx::EffectKind;
use tokio::sync::oneshot;

/// What a screen target is, so the cat knows how to approach it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    DesktopIcon,
    Window,
    Taskbar,
    Cat,
    /// Any spot on screen the vision model found; the cat stands right beside it.
    Point,
}

/// A point on screen in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Target {
    pub x: i32,
    pub y: i32,
    pub kind: TargetKind,
}

/// One step of a scene.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Walk along the ground to the target; hop up to it if it is well above the ground.
    WalkTo(Target),
    /// Pounce on whatever is in front of the cat.
    Pounce,
    /// Walk back to where the scene started, carrying `count` tiny file icons (0 = nothing).
    CarryBack { count: u32 },
    /// Tap the target with a paw.
    PawTap,
    /// Sit and "read" until the next reply arrives.
    Read,
    /// Play an effect at the cat (or above it for UI effects).
    Effect(EffectKind),
    /// Play an effect at a screen position (physical pixels).
    EffectAt(EffectKind, i32, i32),
    /// Pause for this many milliseconds.
    Wait(u32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub steps: Vec<Step>,
}

impl Scene {
    pub fn new(steps: Vec<Step>) -> Self {
        Scene { steps }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Happy,
    Neutral,
    /// Could not do it: smoke puff and a shrug.
    Shrug,
}

/// brain → UI
#[derive(Debug)]
pub enum UiEvent {
    /// The model is working (true) or done (false).
    Thinking(bool),
    /// Play a scene, then fire `done`.
    Scene(Scene, oneshot::Sender<()>),
    /// Show a confirm dialog listing exactly what will change.
    Confirm { title: String, lines: Vec<String>, reply: oneshot::Sender<bool> },
    /// The reply so far, while the model streams it.
    Partial(String),
    /// Final short reply (bubble, or a panel if longer than two lines).
    Reply { text: String, mood: Mood },
    /// One clarifying question: the bar opens with it; the user's answer (or `None` if they
    /// close the bar) comes back on `reply`.
    Ask { question: String, options: Vec<String>, reply: oneshot::Sender<Option<String>> },
    /// Start a timer: an hourglass sits beside the cat until it fires.
    Timer { seconds: u64, message: String },
    /// A local UI command (settings, skins, sleep...).
    Ui(UiCommand),
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiCommand {
    Sleep,
    Wake,
    Skin(String),
    Hat(String),
    Size(u32),
    OpenSettings,
    Quit,
    Effect(EffectKind),
    /// Replay the first-run introduction.
    Intro,
    /// Look for a new version now.
    CheckUpdate,
}

/// UI → brain
#[derive(Debug)]
pub enum Request {
    /// A command typed in the bar.
    Command(String),
    /// Undo the last file change.
    Undo,
    /// Clear conversation and command history.
    ClearHistory,
    /// Reload config from disk.
    ReloadConfig,
}
