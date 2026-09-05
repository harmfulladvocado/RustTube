# RustTube

A fast, minimal YouTube CLI written in Rust. Search videos, manage subscriptions, stream directly in VLC or MPV, and download content  all from your terminal.

---

## Features

- Search for videos, playlists, channels, or music
- Subscribe to channels and browse a personal feed
- Stream videos instantly via VLC, MPV, or MPlayer
- Download videos to your current directory via `yt-dlp`
- Cookie support for age-restricted or private content
- Windows PATH auto-registration on install

---

## Requirements

- [Rust](https://www.rust-lang.org/tools/install) (to build from source)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp)  must be on your `PATH`
- [VLC](https://www.videolan.org/vlc/), [MPV](https://mpv.io/), or [MPlayer](http://www.mplayerhq.hu/) (for the `play` command)

---

## Installation

### Build from source

```bash
git clone https://github.com/your-username/RustTube.git
cd RustTube
cargo build --release
```

Then run the built binary once to register it on your PATH:

```bash
./target/release/RustTube install
```

On Windows, this automatically adds the install directory to your user PATH. On Linux/macOS, the installer will print the directory to add manually.

---

## Usage

```
RustTube <COMMAND>
```

### Commands

| Command | Description |
|---|---|
| `install` | Install or update RustTube to your user PATH |
| `search <query>` | Search for videos, playlists, channels, or music |
| `subscribe <channel_id>` | Add a channel subscription |
| `unsubscribe <channel_id>` | Remove a channel subscription |
| `subs` | List all your current subscriptions |
| `feed` | Fetch the latest videos from your subscriptions |
| `download <url>` | Download a video to the current directory |
| `play <url>` | Stream a video directly in your media player |
| `help` | Print help for any command |

---

## Examples

### Get help

```
RustTube --help
RustTube subscribe --help
```

```
Usage: RustTube.exe <COMMAND>
Commands:
  install      Install or update RustTube to your user PATH
  search       Search for videos, playlists, or channels
  subscribe    Add a channel subscription
  unsubscribe  Remove a channel subscription
  subs         List all your current subscriptions
  feed         Fetch latest videos from your subscriptions
  download     Download a video to the current directory
  play         Play a video directly in VLC, MPV, or MPlayer
  help         Print this message or the help of the given subcommand(s)
Options:
  -h, --help     Print help
  -V, --version  Print version

For detailed usage of any command, run `RustTube <COMMAND> --help` (e.g. `RustTube subscribe --help`).
```

---

### Search for videos

```
RustTube search "rust programming tutorial"
```

Search for playlists or channels using the `--search-type` flag:

```
RustTube search "lofi hip hop" --search-type music
RustTube search "fireship" --search-type accounts
RustTube search "rust course" --search-type playlists
```

---

### Subscribe and browse your feed

```
RustTube subscribe UCGRryxFxjXbVAtBPE9EbyMg
RustTube feed
```

```
Has Billionaire Company Glaze Gone Too Far? - Joe Bartolozzi (SRRTzT0ustI) [2026-09-05]
How Do Men Rate Themselves 1-100? - Joe Bartolozzi (L2_EiHdtlzs) [2026-09-04]
How Expensive Can Things Get??? - Joe Bartolozzi (XoNnv-kKLfI) [2026-09-01]
...
```

The channel ID is the `UC...` identifier found on a channel's About page, or embedded in its URL (e.g. `youtube.com/channel/UCxxxxxxx`). It is not the `@handle`.

---

### Stream a video

```
RustTube play https://www.youtube.com/watch?v=dQw4w9WgXcQ
```

Or use just the video ID:

```
RustTube play dQw4w9WgXcQ
```

RustTube buffers the video in the background via `yt-dlp` and launches VLC, MPV, or MPlayer automatically once enough data has loaded.

---

### Download a video

```
RustTube download https://www.youtube.com/watch?v=dQw4w9WgXcQ
```

The video is saved as an `.mp4` file.

---

## Cookie Support (optional)

For age-restricted or otherwise gated content, export your browser cookies to a `cookies.txt` file (Netscape format) and place it here:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\RustTube\cookies.txt` |
| Linux / macOS | `~/.config/RustTube/cookies.txt` |

RustTube will detect and use the file automatically.

---

## Subscriptions Storage

Subscriptions are saved as a JSON file:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\RustTube\subscriptions.json` |
| Linux / macOS | `~/.config/RustTube/subscriptions.json` |

---

## Contributing

Contributions are welcome! To get started:

1. Fork the repository and create a new branch for your feature or fix.
2. Make your changes, keeping the code style consistent with the existing codebase.
3. Test your changes locally (`cargo test`, manual CLI testing).
4. Open a pull request with a clear description of what you changed and why.

Please open an issue first for significant changes so the approach can be discussed before implementation.

---

## License

This project is licensed under the MIT License. See [LICENSE](./LICENSE) for details.

---

## Acknowledgements

- [yt-dlp](https://github.com/yt-dlp/yt-dlp) for video extraction
- [rusty-ytdl](https://github.com/Mithronn/rusty_ytdl) for YouTube search
- [clap](https://github.com/clap-rs/clap) for CLI argument parsing