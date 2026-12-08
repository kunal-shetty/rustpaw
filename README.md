<div align="center">

# 🐾 Rustpaw

**A tiny pixel cat who lives on your Windows desktop and does things for you.**

Written 100% in Rust · ~4 MB exe · ~10 MB RAM · starts in under 300 ms

</div>

---

Rusty walks along your taskbar, perches on window title bars, chases your cursor, hunts the odd butterfly and naps when you're away. Press **Ctrl+Space** and tell him what you need in plain English. He finds files, opens apps and sites, moves things around, sets timers and reads documents, acting each step out on screen as he goes.

## Features

- **Lives on your desktop.** A transparent, click-through window. Clicks pass through everywhere except the cat himself.
- **Plain-English commands.** Uses NVIDIA Nemotron tool calling, with a fast local parser so everyday commands work instantly and offline.
- **Sees your screen.** Ask for anything visible ("point at the play button", "go to the close button") and Rusty walks right up to it. A Nemotron vision model locates it from a screenshot: one look at the whole screen, then a zoomed look to pin the spot down.
- **Finds your files.** A home-folder index that stays current and has fuzzy search (about 90k files in roughly 10 s). Everything stays on your PC.
- **Safe by design.**
  - File actions are limited to your home folder.
  - Never deletes anything.
  - Never runs shell commands.
  - Asks before moving or renaming anything.
  - Everything can be undone.
- **20 pixel effects.** Sparkles, confetti, portals, hearts, snow in December, and more.
- **Make him yours.** 7 coat colours, hats, 4 sizes, sounds, and quiet hours.
- **Light.** No Electron and no webview: raw Win32 with a layered window and per-pixel alpha.

## Install

Double-click **`scripts/Install Rustpaw.cmd`**. It:

1. builds a release binary
2. installs it to `%LOCALAPPDATA%\Rustpaw`
3. adds **Desktop** and **Start Menu** shortcuts
4. turns on **Start with Windows** (you can switch this off from the tray menu)
5. launches Rusty

```powershell
# the same thing, by hand (or with options)
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 [-Autostart] [-NoBuild]

# remove it
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Uninstall
```

Building needs Rust with the `x86_64-pc-windows-gnu` toolchain and MinGW (see [Build](#build)).

## Getting started

The first time Rusty starts, he walks in from the edge of the screen, introduces himself and asks
a few questions: how he should think (the free tier or your own key), which hotkey you want, and
whether to start with Windows. Replay it any time with `/intro`.

1. Press **Ctrl+Space** to open the command bar. If another app already uses that shortcut, Rustpaw falls back to **Ctrl+Shift+Space**.
2. Add your free NVIDIA API key from [build.nvidia.com](https://build.nvidia.com):
   ```
   /key nvapi-xxxxxxxx
   ```
   The key is stored in Windows Credential Manager, never in a file. Simple commands work without a key.
   Builds that include a Rustpaw cloud address also offer a free tier of 30 commands a day with no key (`/mode cloud`).
3. Try one of these:

| Say | Rusty |
|---|---|
| `find my resume` | Walks to the file and reveals it in Explorer |
| `open spotify` · `go to github.com` | Paw-taps the taskbar and opens it |
| `remind me in 25 min to stretch` | Sets a timer and shows an hourglass beside him |
| `what's 18% of 2400` | Answers `432` |
| `move all screenshots on my desktop to a folder` | Shows the plan, asks, then carries the files over |
| `what's in this pdf` | Reads it and sums it up |
| `point at the spotify play button` | Looks at your screen and walks right up to it |
| `undo` | Reverts the last file change |
| `lock my phone` · `open youtube on my phone` | Controls your Android phone (see below) |

Replies stream into the bubble as they arrive. When a request is unclear, for example two files
match equally well, Rusty asks one short question first.

## Commands

| Command | Does |
|---|---|
| `/help` | Lists what Rusty can do |
| `/key <key>` | Stores your NVIDIA API key |
| `/model <id>` · `/models` | Sets the AI model or lists the available ones |
| `/look <thing>` | Finds something on screen and walks to it |
| `/vision on\|off` | Turns screen vision on or off |
| `/skin orange\|black\|gray\|white\|calico\|siamese\|tuxedo` | Changes his coat |
| `/hat none\|party\|santa\|crown\|bow` | Gives him a hat |
| `/size 2-5` | Sets his size |
| `/sleep` · `/wake` | Nap time, or wake him up |
| `/phone` | Phone status; `/phone pair <ip:port> <code>`, `/phone connect [ip:port]`, `/phone disconnect`, `/phone help` |
| `/mode auto\|own\|cloud` | Thinks with your key, the free tier, or whichever is available |
| `/audit` | Shows the activity log: every action Rusty took and whether it worked |
| `/stats` | Commands, success rate and reply time this week |
| `/feedback <text>` | Sends feedback to the Rustpaw team (saved locally if offline) |
| `/update` | Checks for a new version |
| `/intro` | Replays the first-run introduction |
| `/settings` | Opens the settings window |
| `/clear` | Clears his chat history, activity log and stats |
| `/quit` | Says bye |

Most of these are also in the **tray icon** menu, along with sounds, cursor chasing, wandering, Start with Windows, the activity log, undo and the phone.

**Mouse:** click Rusty to pet him, double-click to talk, right-click for the menu, or drag him anywhere and let go.

## Android phone

Rusty can control an Android phone (Android 11 or newer) over Wi-Fi with ADB Wireless debugging.
The PC needs [Android SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
(`adb.exe` is found on `PATH`, in the Android SDK, or at `phone.adb_path`).

1. On the phone, turn on **Developer options**, then **Wireless debugging**, and tap **Pair device with pairing code**.
2. In Rusty's bar: `/phone pair 192.168.1.7:37123 123456` (the address and code the phone shows).
3. Rusty remembers the phone and reconnects by itself, finding its new port on the network if it changed.

| Say | Rusty |
|---|---|
| `open whatsapp on my phone` · `open youtube.com on my phone` | Opens the app or page |
| `lock my phone` · `pause the music on my phone` · `volume up on my phone` | Presses the button |
| `phone battery` · `/phone` | Shows the model, Android version and battery |
| `take a screenshot of my phone` | Saves it to `Pictures\Phone` and shows it |
| `what's on my phone screen?` | Looks at the phone's screen |
| `call 555 0142` · `text 555 0142 running late` | Opens the dialer or a drafted text: **you** press call or send |
| `copy today's photos from my phone` | Copies them to `Pictures\Phone` (asks first; undo removes them) |
| `send this pdf to my phone` | Copies a file to the phone's Download folder (asks first) |
| `tap the like button on my phone` · `type hello on my phone` | Taps or types (asks first every time; turn off with `phone.allow_input = false`) |

Rusty never runs arbitrary shell commands on the phone: each phone tool runs one fixed `adb`
command, with every value quoted.

## Configuration

Most settings are in the settings window (tray menu, **Settings...**, or `/settings`). They live in
`%APPDATA%\Rustpaw\config.toml`, next to the file index, history and logs:

```toml
hotkey = "Ctrl+Space"
quiet_hours = "23:00-08:00"   # no sounds or wandering
sounds = true

[cat]
size = 3
skin = "orange"
hat = "none"
chase_cursor = true
perch_on_windows = true

[ai]
base_url = "https://integrate.api.nvidia.com/v1"
timeout_secs = 15
max_steps = 5
model_vision = "nvidia/nemotron-nano-12b-v2-vl"
screen_vision = "ask"          # ask once, then "on" or "off"
mode = "auto"                  # auto | byok | hosted
stream = true

[safety]
confirm = ["open_app"]         # extra tools that ask first (moving files always asks)

[phone]
enabled = true
allow_input = true             # let Rusty tap and type on the phone (asks every time)
photos_dir = "Pictures/Phone"

[privacy]
telemetry = false              # anonymous daily heartbeat
crash_reports = false

[updates]
auto_update = true
channel = "stable"             # or "beta" for weekly builds
```

### Screen vision and privacy

Rusty only looks at your screen when a request is about something on it. The first time, he asks permission, and your answer is saved. When he looks, he sends a screenshot (a JPEG of about 160 KB) to NVIDIA's API. Screenshots are never written to disk. Turn screen vision off any time with `/vision off`.

### Safety

- Moving, renaming and creating files, and tapping, typing or copying files on the phone, always show a confirm dialog first. Add more tools to `safety.confirm`.
- Rusty never deletes files and never runs shell commands. File changes stay inside your home folder.
- Every action goes in the activity log (`/audit`, or **Activity log** in the tray). Undo the last file change with `undo` or from the tray.

### Telemetry, crash reports and logs

Nothing is sent unless you turn it on (Settings, **Privacy**). The heartbeat sends the app version,
session and crash counts, success rate, median reply time and memory use, once a day, tied to an
anonymous device token. Crash reports send the panic message and backtrace. Logs stay on your PC
in `%APPDATA%\Rustpaw\logs` (one file a day, a week kept). If Rusty crashes, he logs it and
restarts himself (at most three times in ten minutes).

## Build

```bash
cargo build --release -p rustpaw   # target/release/rustpaw.exe
cargo test --workspace             # unit tests, the routing eval set and the server
cargo run -p brain --example eval  # live eval: 50 commands against the model (needs a key)
cargo run -p rustpaw --features dhat-heap  # heap profile, written to dhat-heap.json on exit
rustpaw.exe --preview docs         # render the preview images
rustpaw.exe --export-icon app.ico  # export the cat icon
```

The build works with the MSVC toolchain (used in CI) or the GNU toolchain. For GNU, put MinGW's `bin` folder (gcc, dlltool, windres) on your `PATH`, and make sure that path has no spaces. The resource compiler embeds the icon; if it's missing, the build still works and the exe gets a generic icon.

`scripts/soak.ps1` samples memory and CPU of a running Rusty for 48 hours to catch leaks.

### Releases

Tagging `v0.2.0` runs `.github/workflows/release.yml`: it builds the MSI and NSIS installers with
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager), signs them, writes the
updater manifest `latest.json` and publishes a GitHub Release. Every Monday the same workflow
publishes a beta build of `main` to the `beta` pre-release, which the in-app updater reads on the
beta channel. Set these in the repository settings:

| Name | Kind | Purpose |
|---|---|---|
| `UPDATER_PUBLIC_KEY` | variable | Baked into the app; updates are checked against it (`cargo packager signer generate`) |
| `UPDATER_PRIVATE_KEY`, `UPDATER_PRIVATE_KEY_PASSWORD` | secrets | Sign the installers for the updater |
| `SIGN_CERT_PFX_BASE64`, `SIGN_CERT_PASSWORD` | secrets | Authenticode code signing (optional) |
| `RUSTPAW_HOSTED_URL` | variable | The Rustpaw cloud base URL, ending in `/v1` (optional) |

Builds without an updater key never update themselves; builds without a cloud URL have no free tier.
The landing page in `site/` deploys to GitHub Pages.

### Rustpaw cloud

`server/` is the hosted backend (axum, sqlx and Postgres): an OpenAI-compatible proxy to NVIDIA
that gives each anonymous device 30 free commands a day (a command counts once however many model
calls it takes), with per-device rate limits and model cost tracked per user. It also takes
`/feedback`, the opt-in heartbeat and crash reports, and serves the phase metrics (D1/D7
retention, crash-free sessions, success rate, reply time, cost per user) at `/admin/metrics`.

```bash
docker build -f server/Dockerfile -t rustpaw-server .
docker run -p 8080:8080 -e DATABASE_URL=postgres://... -e UPSTREAM_KEY=nvapi-... -e ADMIN_TOKEN=... rustpaw-server
```

The other settings (`DAILY_LIMIT`, `ALLOWED_MODELS`, `PRICE_IN_PER_M`, `PRICE_OUT_PER_M`,
`MAX_TOKENS`, `TRUST_PROXY`) are described in `server/src/main.rs`. Without `DATABASE_URL` it
runs in memory for local tries.

### Project layout

```
app/            the desktop app: window, cat, renderer, panels, tray, settings, updater
crates/brain/   commands, AI agent, phone control, file index, safety rules, undo
crates/brain/eval/  the 50-command eval set
crates/fx/      pixel effects and particles
server/         Rustpaw cloud: free tier, feedback, telemetry
site/           landing page
scripts/        installer, signing, release manifest, soak test
```

## Effects

![Effects](docs/rustpaw-effects.png)

## Credits

Rusty's look comes from the cat in **Paws & Puzzles**. The art for walking, carrying and pouncing was drawn to match.
