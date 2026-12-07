Rustpaw — Product Requirements Document
Dec 7, 2026 · @Kunal Shetty · Status: Draft v0.1 · Working title
Overview
Rustpaw is Rusty, a pixel-art cat that lives on your desktop and does what you tell it. Press a hotkey, type "find my resume", and the cat walks to the file, grabs it and brings it to you, with pixel effects along the way. It is a small, native Rust app that idles under 30 MB of RAM, uses NVIDIA Nemotron for its brain, and reuses the cat from Paws & Puzzles.
Problem. Desktop assistants are either invisible (a search bar) or heavy (an Electron app at 200+ MB). Neither is fun. People already install desktop pets for joy; none of the popular ones are useful. The one that is (FurEverDock) uses realistic video cats and is strongest on Mac.
Bet. A cute companion that actually does small jobs gets kept, shared on reels and paid for in skins.
Key decisions
Area
Decision
Platform
Windows first, macOS second
Language
100% Rust, including UI framework, effects engine, search and tooling; no webview, no Electron
Character
The Paws & Puzzles orange pixel cat, ~32×32 source, scaled 3–4× nearest-neighbour
Effects
pixelfx (MIT), ported to our own Rust effects engine
AI
NVIDIA Nemotron through the OpenAI-compatible API at build.nvidia.com, with tool calling
Business
Free app with the base cat; paid skins, hats and effect packs
Goals, users and competition
v1 succeeds if the cat is charming enough to keep running all day and useful enough to be asked for something daily.
Goals
1.  A cat that feels alive: idles, wanders, sleeps and reacts without being asked.
2.  Natural-language commands that finish common desktop jobs in under 5 seconds.
3.  Light enough for an 8 GB laptop: under 30 MB RAM and near 0% CPU when idle.
4.  Shareable moments: every action has a visible animation and a pixel effect worth recording.
Non-goals for v1
• Full computer-use control of any app (arbitrary clicking and typing).
• Linux support.
• Local LLM inference.
• Multiplayer cats or social features.
• Realistic or 3D pets.
Target users
Segment
Why they install
What keeps them
Students (18–25)
Cute desk companion seen on reels
Finding files, timers, quick answers
Developers and creators
Fun plus a launcher they talk to
Open apps, URLs, folders by voice or text
Paws & Puzzles players
Same cat, cross-promoted
Shared skins across both apps
Competition
Product
What it is
Our angle
FurEverDock
Realistic video-cat desktop pet with AI commands, Windows and Mac
Pixel art with effects, far lighter, own character, cheaper
Classic desktop pets (Shimeji, Desktop Goose, BonziBuddy-style)
Animated characters, little or no utility
Actually does tasks
Spotlight, PowerToys Run, Raycast
Fast launchers, no character
Personality, and natural language instead of exact names
Experience and features
Every command runs as a small scene: the cat reacts, walks to the target, acts, and a pixel effect marks the result. The real action happens only after the animation reaches its target.
Hero flow: "where is my resume"
1.  User presses Ctrl+Space. A pixel-style command bar pops up above the cat with a sparkle effect.
2.  User types the request and presses Enter. The cat shows a "?" bubble and a thinking effect while the model works.
3.  The model calls find_file. The cat turns, walks to the file's icon on the desktop (or to the Explorer window it opens).
4.  The cat pounces, a glint effect plays, and it walks back carrying a tiny file icon in its mouth.
5.  The file opens or is revealed. A short reply appears in a speech bubble: "Found Resume_Kunal.pdf in Documents."
The cat
State
Frames
Trigger
Idle (blink, tail flick)
4
Default
Walk (side view, mirrored for left)
6
Moving to a target or wandering
Sit
3
Random, or on a window's title bar
Sleep with Zzz
4
No mouse or keyboard input for 5 minutes
Pounce / grab
5
Reaching a target
Carry
6
Bringing a file back
Talk
3
While a reply bubble is shown
Chase
reuses Walk
Cursor moves fast near the cat, or a pixel critter appears
Dragged (dangling)
2
User drags the cat
Art is made in Aseprite at the Paws & Puzzles grid size. The front-facing cat already exists; the side view for walking is new work. Hats and accessories sit on their own layer so they become skins.
Command bar and replies
• Global hotkey (default Ctrl+Space, configurable).
• Pixel font, rounded pixel frame, last 5 commands with Up arrow.
• Replies longer than 2 lines open a small pixel panel instead of a bubble.
• v1.1: push-to-talk voice input.
What the cat can do (v1)
Command example
Tool
Cat animation
"find my resume"
find_file
Walk to icon, pounce, carry back
"open spotify"
open_app
Paw-tap the taskbar, sparkle
"open leetcode"
open_url
Paw-tap, portal effect
"move all screenshots to a folder"
move_files (confirm first)
Carry several icons, one by one
"what's in this pdf"
summarize_file
Sits and "reads", reply panel
"remind me in 25 min"
set_timer
Sets an hourglass beside itself; wakes and meows when done
"what's 18% of 2400"
answers directly
Talk animation
Pixel effects
Effects come from pixelfx: 244 MIT-licensed effects in 21 categories, exportable as PNG sprite sheets with Aseprite-style JSON. We pick about 20 for v1 and port them to Rust.
Moment
Effect idea
pixelfx category
Command bar opens
Sparkle burst
magic
Model thinking
Orbiting stars or "..." bubble
UI, magic
File grabbed
Glint and coin-style pickup pop
pickups
Task done
Confetti or hearts
UI
Error or not found
Small smoke puff, cat shrugs
explosions (small)
Opening a URL
Portal swirl
transitions
Idle play
A pixel mouse or butterfly the cat chases
critters
Seasonal
Snow in December, rain on rainy days
weather
Petting the cat (click)
Floating hearts
UI
Summon or dismiss
Poof cloud
transitions
Skins and settings
• Skins: colour variants, hats (party hat from Paws & Puzzles), seasonal outfits, effect packs.
• Settings: size (2× to 5×), allowed screen edges, quiet hours, chase cursor on/off, which actions need confirmation, API key (bring your own) or Rustpaw cloud.
AI: Nemotron brain
A small, fast Nemotron model handles almost every command; a larger one is called only for multi-step plans or screen understanding. All models are reached through NVIDIA's OpenAI-compatible endpoint (https://integrate.api.nvidia.com/v1), so the Rust client is a plain chat-completions call with tools.
Role
Model
Why
Default (most commands)
Nemotron 3.5 Bolt E4B
Compact model built for reasoning, tool calling and agentic chat; lowest latency
Multi-step plans
Nemotron 3 Super 120B-A12B
Higher accuracy for chained tool calls ("organise my downloads")
Screen understanding (v2)
Nemotron 3.5 Super VL (early access on build.nvidia.com)
Vision for "what's on my screen"
Tool-calling loop
1.  Send the system prompt, the last 6 turns, and the tool list.
2.  If the reply has tool_calls, run each tool in Rust and return the result. Each result also carries a screen target {x, y, kind} so the cat knows where to walk.
3.  The UI plays the matching animation and effect, then the action runs.
4.  Repeat, at most 5 steps per command. Then show the final short reply in a bubble.
Bolt E4B supports asynchronous tool calls (an immediate "pending" result, completed later). We use this for slow jobs such as moving many files, so the cat keeps animating instead of freezing.
Tools in v1
Tool
Arguments
Risk tier
find_file
query, kind?, modified_within?
Safe
open_file / reveal_file
path
Safe
open_app
name
Safe
open_url
url
Safe
summarize_file
path (PDF, DOCX, TXT, up to 20 pages)
Safe, sends text to the model
set_timer / remind
minutes, message
Safe
create_folder
parent, name
Confirm
move_files / rename_file
paths, dest
Confirm, undoable
delete_file
—
Not offered in v1
Persona prompt (summary). You are a small orange pixel cat on the user's desktop. Reply in one or two short sentences, playful but clear. Prefer a tool over guessing. Never claim you did something a tool did not confirm. Ask one short question when the target is ambiguous.
Fallbacks. If the API is slow (over 4 s) the cat keeps a "thinking" loop and the bar shows a spinner; after 15 s it gives up with a shrug. Simple commands like "open chrome" are matched locally by a small keyword parser first, so they work offline and cost nothing. Users may switch to any OpenAI-compatible endpoint in settings.
Technical architecture
One Rust binary with two threads: the UI thread draws the cat and runs its state machine, and a tokio thread talks to Nemotron and runs tools. They talk over channels; the UI never waits on the network.
A command flows from the bar to the agent loop; tool results come back to the cat as a walk target before the real action reaches the OS.
Crates
Everything is Rust: app code, UI framework, effects engine, AI client, search index, storage and build tooling. The only non-Rust code is the operating system itself, reached through Rust bindings. No Node, no C SQLite, no OpenSSL, no webview.
Layer
Rust crate or tool
Replaces
Overlay window (transparent, borderless, always on top)
winit
Electron / Tauri
Sprite drawing (CPU)
softbuffer + tiny-skia
Canvas, WebGL
UI framework for command bar, settings, dialogs
egui (via eframe), only while a panel is open
React / HTML
Pixel effects engine
Own fx crate: a Rust port of the chosen pixelfx effects (MIT) with a small particle system
pixelfx JS + Node export step
Art loading
asefile (reads .aseprite directly), image
Exported JSON pipelines
Async runtime
tokio
—
AI client
async-openai pointed at NVIDIA's base URL
Python / JS SDKs
HTTP and TLS
reqwest with rustls
OpenSSL
JSON and config
serde, serde_json, toml
—
File search index
walkdir first scan, notify for live changes, nucleo for fuzzy name matching, tantivy for content search
Everything SDK (C)
Embedded storage (history, index, undo log)
redb
SQLite (C)
Document text
lopdf / pdf-extract, docx-rs
—
Global hotkey and tray
global-hotkey, tray-icon
—
Secrets
keyring (OS keychain)
—
Sound (meows, effect sounds)
rodio
—
Voice, v1.1
candle (Rust ML) running Whisper tiny, or cloud speech-to-text
whisper.cpp
OS bindings
windows (Microsoft), objc2 + objc2-app-kit
—
Build, test, ship
cargo, clippy, cargo-nextest, cargo-packager (MSI / DMG installers), cargo-dist (release builds)
npm, electron-builder
Art is drawn in Aseprite; the app reads its files natively, so there is no export script in between.
Key mechanics
• Click-through with a clickable cat. The overlay ignores the mouse by default. A 30 Hz check reads the global cursor (GetCursorPos); when it is over a non-transparent pixel of the current sprite, hit-testing turns on so the cat can be clicked or dragged.
• Frame pacing. 12 fps for walking, 4 fps for idle, and no redraws while asleep (ControlFlow::WaitUntil). Effects run at their own frame rate, then the loop sleeps again.
• Finding targets on screen. Desktop icons: IShellWindows → IFolderView::GetItemPosition on Windows, Finder AppleScript on macOS. Windows and title bars: EnumWindows + GetWindowRect. Taskbar: SHAppBarMessage.
• Multi-monitor and DPI. One overlay per monitor; the cat crosses between them by handing its state over. All positions in physical pixels, scaled per monitor DPI.
• Effects in Rust. Each chosen pixelfx effect is ported to the fx crate as a Rust struct with update(dt) and draw(frame), mirroring pixelfx's own update/draw model and its separate colour and light buffers. Effects run live, so they can follow the cat or the cursor. The MIT notice is kept; the Patch Pixel font is not used, since its licence is separate.
• File search. A background task builds the index on first run (home folder only), notify keeps it fresh, and nucleo ranks fuzzy name matches in milliseconds. The index lives in redb.
• Undo. Every file move or rename is logged in redb with its old path, so "undo" from the tray or the bar reverts the last action.
Performance, privacy and safety
Rustpaw must be invisible to the machine's resources: it is built and tested on an 8 GB laptop, and any build that breaks these limits does not ship.
Performance budget
Metric
Target
How we hold it
RAM, idle
< 30 MB
CPU sprite drawing, no webview, command bar window destroyed when closed
RAM, peak (summarizing a PDF)
< 80 MB
Stream text, cap at 20 pages
CPU, asleep
~0%
No redraws, 30 Hz cursor check only
CPU, walking
< 2% of one core
12 fps, dirty-rectangle redraw
Startup
< 300 ms
All art embedded with include_bytes!
Installer
< 15 MB
Single exe, sprite sheets only
Local command ("open chrome")
< 200 ms
Keyword parser, no API call
Model command
< 3 s median
Bolt E4B, short prompts, 6-turn history
Privacy
• No telemetry without opt-in. Crash reports are opt-in.
• File search runs locally. Only file names and the user's text are sent to the model; file contents are sent only for summarize_file, after showing which file.
• The API key is stored in the OS keychain (Windows Credential Manager, macOS Keychain).
• History stays on the device and can be cleared from settings.
Safety
• Three risk tiers (safe, confirm, not offered), set per tool in Rust, never by the model.
• Confirm-tier actions show a pixel dialog listing exactly what will change.
• File actions are limited to the user's home folder; system folders are blocked.
• Every change is logged and undoable.
• The model cannot run shell commands in v1.
Business, roadmap and metrics
The app is free with the base cat; money comes from cosmetics and an optional hosted-AI plan. Bring-your-own-key users pay nothing for the brain.
Monetization
Offer
Price (INR)
Notes
Base app + orange cat + 20 effects
Free
Bring your own NVIDIA key, or 30 free commands a day on hosted AI
Skin or hat
₹49 each
Shared with Paws & Puzzles where possible
Effect pack (10 effects)
₹79
Seasonal packs for festivals (Diwali sparklers, Holi colours)
Pro
₹99 / month
Unlimited hosted AI commands, all seasonal effects
Prices are starting guesses to test with the first 100 users.
Roadmap
Phases run in order, part-time around college; a phase starts only after the previous gate (yellow diamond) passes. Phase 3 is the core bet.
Success metrics
Metric
Target 30 days after launch
Installs
1,000
Day-7 retention (app still running)
35%
Commands per active user per day
3
Command success rate (no shrug)
85%
Free to paid conversion
2%
Idle RAM on test laptop
< 30 MB
Risks and open questions
The biggest risk is the hosted Nemotron endpoint: build.nvidia.com is governed by NVIDIA's API Trial Terms, so a paid launch needs a production host.
Risk
Impact
Mitigation
Trial API terms or rate limits block a public launch
High
Before beta, move hosted AI to a paid NIM deployment or a third-party host of the open Nemotron weights; keep BYOK and any OpenAI-compatible endpoint
Desktop icon positions fail (hidden icons, OneDrive desktop, auto-arrange)
Medium
Fall back to opening the containing folder and walking to the Explorer window
Click-through flicker or missed clicks
Medium
Per-pixel hit test with a 2 px margin; test on 100%, 125%, 150% DPI
Antivirus flags a new unsigned exe that reads files and simulates input
High
Code-sign the installer; no input simulation in v1
Art takes longer than code (~45 frames + skins)
Medium
Ship with 5 core animations; add skins after launch
FurEverDock copies pixel style or undercuts price
Low
Own character, Paws & Puzzles cross-promotion, lighter app
Small model picks the wrong tool
Medium
Local keyword parser for common commands; escalate to Super after one failed step
Open questions
[ ] Confirm the name Rustpaw (cat: Rusty) after a trademark, Play Store and domain check. Backups: Purrbit, Mochi, Pixpurr.
[ ] Does the cat's grid size stay 32×32, or go to 48×48 for more expressive walking?
[ ] Hosted AI: which paid provider, and the cost per 1,000 commands?
[ ] Can skins sync with Paws & Puzzles accounts, or stay separate in v1?
[ ] macOS: same release, or v1.1?