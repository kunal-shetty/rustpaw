<div align="center">

# 🐾 Rustpaw

**A tiny pixel cat who lives on your Windows desktop and does things for you.**

Written 100% in Rust · ~4 MB exe · ~10 MB RAM · starts in under 300 ms

![Rustpaw on the desktop](docs/rustpaw-widget.png)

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

1. Press **Ctrl+Space** to open the command bar. If another app already uses that shortcut, Rustpaw falls back to **Ctrl+Shift+Space**.
2. Add your free NVIDIA API key from [build.nvidia.com](https://build.nvidia.com):
   ```
   /key nvapi-xxxxxxxx
   ```
   The key is stored in Windows Credential Manager, never in a file. Simple commands work without a key.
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
| `/settings` | Opens `config.toml` |
| `/clear` | Clears his chat history |
| `/quit` | Says bye |

Most of these are also in the **tray icon** menu, along with sounds, cursor chasing, wandering and Start with Windows.

**Mouse:** click Rusty to pet him, double-click to talk, right-click for the menu, or drag him anywhere and let go.

## Configuration

Settings live in `%APPDATA%\Rustpaw\config.toml`, next to the file index, history and log:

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
```

### Screen vision and privacy

Rusty only looks at your screen when a request is about something on it. The first time, he asks permission, and your answer is saved. When he looks, he sends a screenshot (a JPEG of about 160 KB) to NVIDIA's API. Screenshots are never written to disk. Turn screen vision off any time with `/vision off`.

## Build

```bash
cargo build --release -p rustpaw   # target/release/rustpaw.exe
cargo test --workspace             # 50 tests
rustpaw.exe --preview docs         # render the preview images
rustpaw.exe --export-icon app.ico  # export the cat icon
```

The build uses the GNU toolchain. Put MinGW's `bin` folder (gcc, dlltool, windres) on your `PATH`, and make sure that path has no spaces. `windres` embeds the icon; if it's missing, the build still works and the exe gets a generic icon.

### Project layout

```
app/            the desktop app: window, cat, renderer, panels, tray
crates/brain/   commands, AI agent, file index, safety rules, undo
crates/fx/      pixel effects and particles
scripts/        installer
```

## Effects

![Effects](docs/rustpaw-effects.png)

## Credits

Rusty's look comes from the cat in **Paws & Puzzles**. The art for walking, carrying and pouncing was drawn to match.
