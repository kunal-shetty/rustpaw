# Rustpaw

Rusty is a pixel cat who lives on your Windows desktop. He walks, perches on windows, chases your cursor and naps. Press **Ctrl+Space** and tell him what to do: open apps and sites, find and move files, set timers, do quick math. Written 100% in Rust.

![sprites](docs/rustpaw-sprites.png)

## Install (one click)

Double-click **`Install Rustpaw.cmd`**. It:

- builds a release binary
- installs it to `%LOCALAPPDATA%\Rustpaw`
- adds Desktop and Start Menu shortcuts
- turns on "Start with Windows" (you can switch this off from the tray menu)
- launches Rusty

Uninstall: `powershell -ExecutionPolicy Bypass -File install.ps1 -Uninstall`

## First run

Press Ctrl+Space and type `/key nvapi-...` to store your NVIDIA API key in Windows Credential Manager. Local commands work without a key:

- `open spotify`
- `youtube`
- `find resume pdf`
- `timer 10m tea`
- `18% of 2400`
- `undo`
- `/help`

## Settings

Change settings from the tray icon (skins, hats, size, sounds, chase, wander, autostart), or with `/settings`, which opens `%APPDATA%\Rustpaw\config.toml`.

## Build

```
cargo build --release -p rustpaw     # needs the x86_64-pc-windows-gnu toolchain + MinGW (windres embeds the icon)
cargo test --workspace
rustpaw.exe --preview <dir>          # render the PNG previews in docs/
```

The cat art is from Paws & Puzzles (`tools/gen_cat.py` in that repo); the side-view walk, carry and pounce poses were drawn to match.
