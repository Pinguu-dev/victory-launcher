# VIctory Launcher

A small desktop launcher for **[VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)**: pick your game
folder, set up the F1 menu's settings before the game starts, preload every shader with a progress bar and an
estimate of the time left, and start the game with one click.

> **Built for VIctory-NVIDIA, and for my own private build of it.**
> The launcher was written specifically for [trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)
> and is tested day to day against my own private build of that fork. It also starts other VIctory forks that
> share the same command line (`play`, `clear-shaders`) and the same settings file, but nothing is guaranteed
> there.
>
> **Some settings may do nothing on your build.** Every setting is a `VICTORY_*` switch that the launcher writes
> into VIctory's settings file. Whether a switch has an effect depends entirely on the build you start: a switch
> your build does not know is simply ignored, and switches change or disappear as the forks move on. If a setting
> seems to have no effect, your build most likely does not read it.

The launcher contains **nothing from any game** and is **not a VIctory build**. You need your own VIctory build
and your own copy of the game.

---

## Contents

- [What it does](#what-it-does)
- [Requirements](#requirements)
- [Getting started](#getting-started)
- [Settings](#settings)
- [Preloading shaders](#preloading-shaders)
- [Launcher options](#launcher-options)
- [Where files are kept](#where-files-are-kept)
- [Building from source](#building-from-source)
- [Troubleshooting](#troubleshooting)
- [Credits](#credits)
- [Disclaimer](#disclaimer)

## What it does

- **Checks the game folder** before anything starts: the folder, your VIctory build, the game executable
  (`game_scarlett_master.exe`) and whether you have saved F1 settings.
- **Settings before you start.** The same settings the in-game F1 menu offers, in six groups (Display, Frame
  Generation, Overlays, Controls, Lighting & Image, Advanced), each with a short explanation. Settings marked
  *live* can also be changed in the game.
- **Quick settings** on the home screen for the things you change most (console profile, DLSS, frame
  generation, frame rate cap, ray tracing).
- **Shader preload with an ETA**: builds every shader and pipeline ahead of time, shows the progress and the time
  left, and starts the game when it is done. A stopped preload keeps what it built and continues from there next
  time.
- **One-click play**, with or without VIctory's console window, plus a Stop button.
- **Shortcuts** to the game folder, the settings file, `bindings.ini` (mouse and keyboard) and the log of the last
  start.
- **GPU picker** for PCs with more than one graphics card.
- **Clear the shader cache** when a new build needs a clean start.

## Requirements

- Windows 10 or 11, 64-bit.
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (already installed
  on Windows 11 and on most up-to-date Windows 10 PCs).
- A build of [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA) (or another VIctory fork, see the
  note above), built by you from source.
- Your own copy of the game's Xbox Series build: the folder that holds `game_scarlett_master.exe`.
- For DLSS and DLSS frame generation: an NVIDIA RTX card and NVIDIA's Streamline files, which VIctory-NVIDIA
  fetches with its own `Get-NVIDIA-DLSS.cmd`. The launcher does not download or ship them.

## Getting started

1. Put your VIctory build into the game folder, next to `game_scarlett_master.exe`. The launcher looks for
   `victory-pr.exe` by default; if your build has another name (for example `victory.exe`), change it under
   **Settings → Launcher → Build**.
2. Start `victory-launcher.exe`. If it sits in the game folder, the folder is picked up by itself; otherwise
   choose it with the folder button at the top.
3. Check the four status lines. All of them should be green.
4. Adjust the **Quick settings**, or open **Settings** for everything else.
5. The first time, press **Preload** so the shaders are built before you play. Later, just press **Play**.

## Settings

Everything you change in the launcher is written to VIctory's own settings file, `victory-settings.txt`,
one `VICTORY_NAME=value` line per setting. That is the same file the in-game F1 menu saves to, so the launcher
and the F1 menu always show the same values, and the game applies them at every start.

| Group | What is in it |
|---|---|
| **Display** | Console profile (Series X / Series S), picture size, DLSS mode and model, frame rate cap, borderless fullscreen, GPU, swap chain buffers |
| **Frame Generation** | Off / 2× to 6×, DLSS FG, FSR 3 or FSR 4 (experimental), pause during movies, third-party unlocker mods |
| **Overlays** | FPS line, stats panel (F3), "what limits FPS" advisor (F2) |
| **Controls** | Controller prompts, mouse and keyboard, mouse capture, vehicle camera auto-center, English keyboard layout |
| **Lighting & Image** | Ray tracing, light estimate, shadow lift, probe light, reflections, fog cap, water light, skipped passes |
| **Advanced** | Submission and copy settings (thin lists, async submit, join parts, relay, card steps, indirect batches and more) |

Notes:

- **Not every setting exists in every build.** The list follows my private build of VIctory-NVIDIA. A setting
  that your build does not read is saved but ignored.
- **Advanced settings can break the picture.** Every one of them has a working default; if something looks wrong,
  use **Reset all to defaults**.
- Some options depend on your hardware: DLSS needs an RTX card, 3× and more frame generation needs an RTX 50 card
  (or a mod), and ray tracing needs plenty of video memory.
- **Mods named in the settings** (for example the MFG unlocker) are other people's work. VIctory downloads them
  from their authors when you turn them on; the launcher itself never downloads anything.

## Preloading shaders

On the first start, and after every update that changes the shader translator, VIctory has to translate the
game's shaders and build its GPU pipelines. Done while you play, this causes stutters and long hitches. Done
with **Preload**, it all happens up front:

- The launcher starts your build with `VICTORY_PRELOAD=1` and shows the progress, each step and the estimated
  time left.
- When the preload finishes, the game starts by itself.
- **Run in background** hides the progress window; **Cancel** stops the preload. Whatever was built is kept.
- The estimate is calculated from the progress so far and settles after the first minute.

## Launcher options

Under **Settings → Launcher**:

| Option | What it does |
|---|---|
| **Build** | The file name of the VIctory build in the game folder (default `victory-pr.exe`). |
| **Console window** | Shows VIctory's console window with its log while you play. When off, the output goes to `last-run.log`. |
| **Small caches** | Smaller system-memory caches for PCs with 16-32 GB of RAM (`VICTORY_UPLOAD_POOL_MB=128`, `VICTORY_EXACT_POOL_MB=64`, `VICTORY_BUFFERS_AHEAD=512`, `VICTORY_BUFFER_POOL=0`, `VICTORY_WINDOW_KB=1024`, `VICTORY_WINDOW_TAILS=1`). |
| **Extra arguments** | Anything else to pass to your build, for example `--res 1440 --dlss quality` or `--set VICTORY_SOMETHING=1`. |
| **Files** | Opens the F1 settings file, its folder, and the log of the last start or preload. |
| **Shader cache** | Deletes every translated shader and pipeline (`clear-shaders`). The next start or preload builds them again. |

Started from the launcher, the game runs as:

```text
<build> play <game folder>\game_scarlett_master.exe [small caches] [extra arguments]
```

## Where files are kept

| File | Where |
|---|---|
| Launcher settings | `%LOCALAPPDATA%\VIctoryLauncher\config.json` |
| Log of the last start or preload | `%LOCALAPPDATA%\VIctoryLauncher\last-run.log` |
| Launcher's own log | `%LOCALAPPDATA%\VIctoryLauncher\launcher.log` |
| VIctory's settings (shared with the F1 menu) | `%LOCALAPPDATA%\victory\victory-settings.txt`, or `%VICTORY_HOME%\victory-settings.txt` when `VICTORY_HOME` is set |
| Key bindings | `bindings.ini` next to the settings file (written by the game when mouse and keyboard is turned on) |

Removing the launcher leaves VIctory and your settings untouched; delete `%LOCALAPPDATA%\VIctoryLauncher` to
remove its own files.

## Building from source

You need [Rust](https://rustup.rs) (stable, 2024 edition) and the Visual Studio Build Tools with
*Desktop development with C++*.

```powershell
git clone https://github.com/Pinguu-dev/victory-launcher
cd victory-launcher
cargo build --release
```

The result is a single file, `target\release\victory-launcher.exe`. The interface (`ui\`) is built into the
executable, so nothing else has to be copied. Run the tests with `cargo test`.

How it is put together:

- `src\main.rs`: the window ([tao](https://github.com/tauri-apps/tao)), the WebView2 view
  ([wry](https://github.com/tauri-apps/wry)) and the messages between the page and the launcher.
- `src\game.rs`: the folder check, starting and stopping the build, reading its log, the GPU list.
- `src\settings.rs`: reading and writing `victory-settings.txt` (only `VICTORY_*` lines are accepted).
- `src\config.rs`: the launcher's own settings.
- `ui\`: the interface (HTML, CSS, JavaScript); `ui\items.js` holds the list of settings and their explanations.

Adding a setting for a switch your build has means adding one entry to `ui\items.js`.

## Troubleshooting

- **"… is not in this folder"**: the build or `game_scarlett_master.exe` is missing from the chosen folder, or
  your build has another file name. Set it under **Settings → Launcher → Build**.
- **"… is already running"**: close the game window first. Only one instance can run at a time.
- **A setting has no effect**: your build probably does not read that switch (see the note at the top). Check
  the console window or `last-run.log`: VIctory lists the switches it was started with in the first line.
- **The game exits right away**: open the log of the last start (**Settings → Launcher → Files**) and look at its
  last lines.
- **Stutters after an update**: run **Preload** once. If the picture is wrong after a big update, **Clear cache**
  and preload again.
- **The window stays blank**: install or repair the WebView2 Runtime.

## Credits

- **[VIctory](https://github.com/Marvisak/VIctory)**, the open-source layer that runs the game's Xbox Series build
  natively on Windows, and everyone who works on it.
- **[VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)** by trustno1-coder: DLSS, DLSS frame
  generation, FSR 3, the F1 menu and its settings file that this launcher is built around.
- Built with [wry](https://github.com/tauri-apps/wry), [tao](https://github.com/tauri-apps/tao),
  [rfd](https://github.com/PolyMeilex/rfd) and [serde](https://serde.rs).

All of the work that makes the game run belongs to the VIctory projects. This launcher only starts it.

## Disclaimer

This is an unofficial fan project. It is not affiliated with or endorsed by the game's publisher, Microsoft,
NVIDIA or AMD. It contains no game files, no game code and no VIctory build, and it does not help you obtain
any of them: use only a copy of the game you own. NVIDIA DLSS and Streamline are NVIDIA's and are subject to
NVIDIA's licence terms.
