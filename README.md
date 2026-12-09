# RustTube

RustTube is a YouTube desktop client built with [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). Running the executable opens the app directly.

![Rust v1.97.0](https://img.shields.io/badge/Rust-v1.97.0-orange)
![Edition 2021](https://img.shields.io/badge/Edition-2021-orange)
![GPUI v0.2.2](https://img.shields.io/badge/GPUI-v0.2.2-blue)
![RustTube v2.0.0](https://img.shields.io/badge/RustTube-v2.0.0-red)

## Table of contents

- [Features](#features)
- [Installation](#installation)
- [Requirements](#requirements)
- [Build from source](#build-from-source)
- [Configuration](#configuration)
- [Desktop app](#desktop-app)
  - [Keyboard shortcuts](#keyboard-shortcuts)
- [Project structure](#project-structure)
- [Development](#development)
- [Troubleshooting](#troubleshooting)
- [License](#license)

## Features

- Desktop app with thumbnails, channel avatars, subscription feed, settings, and a built-in player
- Search for videos, music, playlists, and channels
- Built-in player (libvlc) with seek, volume, subtitles, and fullscreen
- External playback through MPV or VLC
- Save/download videos with yt-dlp and live progress
- Quality limit; ffmpeg support enables 1080p and above by merging video and audio
- Optional `cookies.txt` support for private or age-restricted content
- JSON config for playback, sidebar, subtitles, and theme colors
- Automatic discovery of yt-dlp and ffmpeg even when they are missing from `PATH`
- One-time NVIDIA App overlay opt-out on Windows

## Installation

Prebuilt binaries and installers are attached to every [GitHub Release](https://github.com/harmfulladvocado/RustTube/releases).

### Windows

1. Open the [Releases](https://github.com/harmfulladvocado/RustTube/releases) page and download the latest `RustTube-windows-x86_64-setup.exe`.
2. Run the installer. It installs per user (into `%LOCALAPPDATA%\Programs\RustTube`), so administrator rights are not required. It can optionally create a desktop shortcut and add the install folder to your user `PATH`.
3. Launch RustTube from the Start menu or the desktop shortcut.

The executable is not code-signed, so Windows SmartScreen may show a warning on first run. Choose **More info** and then **Run anyway**.

### Linux

A self-extracting Linux installer and a standalone binary are attached to every release. The installer installs per user, so it does not need root access.

1. Download `RustTube-linux-x86_64-setup.run` from the [Releases](https://github.com/harmfulladvocado/RustTube/releases) page.
2. Make it executable and run it.

```bash
chmod +x ./RustTube-linux-x86_64-setup.run
./RustTube-linux-x86_64-setup.run
```

The installer places the app in `~/.local/share/RustTube`, adds a `RustTube` launcher to `~/.local/bin`, creates a desktop entry, and adds `~/.local/bin` to your `PATH` in `~/.profile`. Restart your shell after installing so the changes take effect.

Installer options:

- `--desktop-icon`: also create a desktop shortcut.
- `--no-path`: do not add `~/.local/bin` to your `PATH`.
- `--uninstall`: remove a previous installation.

To uninstall later, run `~/.local/share/RustTube/uninstall.sh`.

Alternatively, download the standalone binary `RustTube-linux-x86_64`, make it executable, and run it.

```bash
chmod +x ./RustTube-linux-x86_64
./RustTube-linux-x86_64
```

Native Linux packages (AppImage, `.deb`, `.rpm`) are not built yet. Use the installer, the standalone binary, or build from source. The embedded player currently looks for the Windows `libvlc.dll`; on Linux, external playback through MPV or VLC is the reliable option for now.

### Runtime tools

After installing, make sure these tools are available:

- **yt-dlp** (required for playback and downloads)
- **VLC** (required for the built-in player, which loads `libvlc`)
- **ffmpeg** (optional; required for 1080p and above)
- **MPV** or **VLC** (optional; only for external playback)

RustTube searches next to its executable, on `PATH`, and in common install locations (WinGet, pip, scoop, chocolatey, `C:\ffmpeg\bin`, and similar), so the tools do not need to be on the `PATH` of the launched app. You can also point at them explicitly with the `RUSTTUBE_YTDLP` and `RUSTTUBE_FFMPEG` environment variables.

## Requirements

Build requirements:

- [Rust and Cargo](https://www.rust-lang.org/tools/install), built with Rust v1.97.0
- [Inno Setup 6+](https://jrsoftware.org/isinfo.php) only when building the Windows installer
- On Linux, GPUI's native build dependencies (X11/Wayland, Vulkan/EGL/GBM, xkbcommon, fontconfig/freetype, and SSL dev headers). Building on Windows via WSL2/Docker, or in the Ubuntu CI job, is recommended.

Runtime requirements are listed under [Runtime tools](#runtime-tools).

## Build from source

1. Clone the repository and build the release binary:

```bash
git clone https://github.com/harmfulladvocado/RustTube.git
cd RustTube
cargo build --release
```

2. Run the binary.

```bash
./target/release/RustTube
```

On Windows:

```powershell
.\target\release\RustTube.exe
```

### Windows installer

1. Build the release binary.

```powershell
cargo build --release
```

2. Compile the Inno Setup script. The output is `dist\RustTube-windows-x86_64-setup.exe`.

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe" "installer\RustTube.iss"
```

If Inno Setup 6 is installed system-wide, use `"C:\Program Files (x86)\Inno Setup 6\ISCC.exe"` instead.

The `Cross.toml` file configures `cross` for Linux builds. The release workflow in `.github/workflows/release.yml` builds and uploads the Windows installer and Linux binary on every `v*` tag.

## Configuration

Settings are stored as JSON:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\RustTube\config.json` |
| Linux | `~/.config/RustTube/config.json` |

The config controls the quality limit, external player choice, built-in player volume, sidebar layout and labels, subtitle appearance, subscriptions, and theme colors. Changes made in the Settings tab are saved here.

### Cookies

For age-restricted or private content, export browser cookies as a Netscape-format `cookies.txt` file and place it next to the config:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\RustTube\cookies.txt` |
| Linux | `~/.config/RustTube/cookies.txt` |

RustTube detects the file automatically and passes it to yt-dlp.

### NVIDIA overlay (Windows)

NVIDIA hooks GPU-accelerated processes and can show its overlay over RustTube. On first launch, RustTube applies a one-time NVIDIA driver profile that disables the overlay for its executable. Writing the profile requires administrator rights, so a single UAC prompt appears the first time. A marker is written to `%APPDATA%\RustTube\nvidia_overlay_disabled` afterwards.

To apply it manually (for example, from an elevated terminal):

```powershell
& ".\RustTube.exe" --disable-nvidia-overlay
```

## Desktop app

The app has Search, Feed, Subscriptions, and Settings tabs. Search covers videos, music, playlists, and channels. Click a video to play it, use Save to download it, or use Subscribe on channel results. The Subscriptions tab lists your channels with their avatars.

The built-in player opens in the content area with the sidebar still visible. Controls are overlaid on the video and centered on it. The seek bar supports dragging, controls fade out during playback and return when you move the mouse, and fullscreen hides the sidebar. In **Settings**, **Sidebar** lets you rename, reorder, and hide navigation items. **Subtitles** changes the subtitle size, font, and background.

The built-in player needs VLC installed (it loads `libvlc`). ffmpeg enables 1080p and above by merging separate video and audio streams; without it, playback falls back to a pre-muxed stream (typically capped at 720p). If external playback is enabled, the app opens MPV or VLC instead. Subtitles are fetched in English when available.

### Keyboard shortcuts

| Keys | Action |
|---|---|
| `Ctrl+F` | Focus search |
| `Ctrl+R` | Refresh current tab |
| `Ctrl+Q` | Quit |
| `Ctrl+1` to `Ctrl+4` | Switch tabs |
| `Space` or `K` | Pause or play |
| `J` / `L` | Seek back or forward 10 seconds |
| `Left` / `Right` | Seek back or forward 5 seconds |
| `Up` / `Down` | Change volume |
| `M` | Mute or unmute |
| `F` | Toggle fullscreen |
| `C` | Toggle subtitles |
| `Escape` | Exit fullscreen or close player |

## Project structure

```text
.
├── .github/workflows/release.yml  Build and release workflow (Windows, Linux)
├── Cargo.toml                     Package metadata and dependencies
├── Cargo.lock                     Locked dependency versions
├── Cross.toml                     Cross build image settings for Linux
├── LICENSE                        GPLv3 license text
├── README.md                      Project documentation
├── TODO.md                        Outstanding work
├── installer/RustTube.iss         Inno Setup script for the Windows installer
├── examples/vlc_probe.rs          Standalone libvlc playback probe
├── vendor/                        Vendored proc-macro-error2 patch
└── src/
    ├── main.rs                    App entry point and CLI flags
    ├── api.rs                     Search, feed, channel avatar, and subscriber requests
    ├── config.rs                  Config loading, defaults, and saving
    ├── extractor.rs               yt-dlp format and cookie arguments
    ├── nvidia.rs                  NVIDIA App overlay opt-out (NVAPI)
    ├── player.rs                  Stream resolution, download, and external playback
    ├── tools.rs                   yt-dlp and ffmpeg discovery
    ├── util.rs                    Shared formatting helpers
    ├── gui.rs                     Main window, tabs, lists, and settings UI
    └── gui/
        ├── embedded.rs            Embedded stream resolution helper
        ├── libvlc.rs              libvlc bindings and video frames
        ├── text_input.rs          Single-line text input widget
        └── theme.rs               Runtime color palette
```

`dist/` holds the compiled installer after a Windows release build.

## Development

Run unit tests.

```bash
cargo test
```

Build and run the app.

```bash
cargo build --release
cargo run --release
```

Probe the embedded player's libvlc loading with the example.

```bash
cargo run --example vlc_probe -- "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
```

## Troubleshooting

- **"yt-dlp could not resolve a stream URL"**: install or update yt-dlp (`yt-dlp -U`). If it is installed but not on `PATH`, set `RUSTTUBE_YTDLP` to the full executable path.
- **1080p or higher unavailable**: install ffmpeg, or set `RUSTTUBE_FFMPEG`. Without ffmpeg RustTube uses a pre-muxed stream capped around 720p.
- **"VLC's libvlc could not be loaded"**: install VLC matching the app architecture (64-bit) or set `RUSTTUBE_VLC_DIR` / `VLC_LIB_DIR`.
- **NVIDIA overlay still appears**: run RustTube (or `RustTube.exe --disable-nvidia-overlay`) from an elevated terminal and accept the UAC prompt.
- **SmartScreen warning on Windows**: the installer is unsigned; choose **More info**, then **Run anyway**.

## License

See the [LICENSE](./LICENSE) file for details.
