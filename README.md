# RustTube

A fast, minimal YouTube CLI written in Rust. Search videos, manage subscriptions, stream directly in MPV or VLC, and download content, all from your terminal.

---

## Features

- Search for videos, playlists, channels, or music with a numbered results table
- Stream any result by number instantly after searching (`play 3`)
- Show video info (title, channel, views, likes, description) before playback
- Subscribe to channels by name or ID
- Unsubscribe by name or ID (aliases: `sub`, `unsub`, `subscriptions`)
- Browse a unified subscription feed or the feed of any individual channel
- Download videos up to your configured quality (default 1080p)
- Automatic 1080p via direct URL streaming (no buffering, no temp files)
- Configurable quality, info display, and description length
- Cookie support for age-restricted or private content
- Windows PATH auto-registration on install

---

## Requirements

- [Rust](https://www.rust-lang.org/tools/install) (to build from source)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp) on your `PATH`
- [ffmpeg](https://ffmpeg.org/download.html) for 1080p and above (highly recommended)
- [MPV](https://mpv.io/) (recommended) or [VLC](https://www.videolan.org/vlc/) for the `play` command

---

## Installation

```bash
git clone https://github.com/your-username/RustTube.git
cd RustTube
cargo build --release
./target/release/RustTube install
```

On Windows, this automatically adds the install directory to your user PATH. On Linux/macOS, the installer prints the directory to add manually.

---

## Usage

```
RustTube <COMMAND>
```

### Commands

| Command | Aliases | Description |
|---|---|---|
| `install` | | Install or update RustTube to your user PATH |
| `config` | | View or change settings |
| `search <query>` | | Search for videos, playlists, channels, or music |
| `play <url/id/#>` | | Stream a video (URL, ID, or search result number) |
| `download <url>` | | Download a video to the current directory |
| `subscribe <id/name>` | `sub` | Subscribe to a channel by ID or name |
| `unsubscribe <id/name>` | `unsub` | Remove a subscription by ID or name |
| `subs` | `subscriptions` | List all subscriptions |
| `feed [channel]` | | Show subscription feed, or feed for a specific channel |

---

## Configuration

Config is stored as JSON:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\RustTube\config.json` |
| Linux / macOS | `~/.config/RustTube/config.json` |

### View current settings

```
RustTube config
```

```
quality:    1080p
ffmpeg:     available
show_info:  on
desc_lines: 3
config:     C:\Users\you\AppData\Roaming\RustTube\config.json
```

### Change settings

```bash
RustTube config quality 1080     # set max video height
RustTube config info on          # show video info before playing
RustTube config info off         # hide video info
RustTube config desc-lines 5     # show 5 description lines (0 = full)
```

Quality controls the maximum video height for both `play` and `download`. With ffmpeg present, RustTube fetches separate video and audio streams and merges them, enabling 1080p, 1440p, 4K, and above. Without ffmpeg, YouTube caps pre-muxed streams at 720p.

---

## Examples

### Search and play by number

```
RustTube search "rust programming tutorial"
```

```
+----+------------------------------------+------------------+-------------+-------+-------+
| #  | title                              | channel          | id          |  time | views |
+----+------------------------------------+------------------+-------------+-------+-------+
|  0 | Rust in 100 Seconds                | Fireship         | 5C_HPTJg1... |  2:33 |  2.4M |
|  1 | Rust Tutorial Full Course          | freeCodeCamp.org | ypiqVYAjTk... |  ...  |  1.1M |
...
+----+------------------------------------+------------------+-------------+-------+-------+
  Tip: `RustTube play <#>` to stream a result by number.
```

```
RustTube play 0
```

This uses the last search result, so you can search once and play any result without copying IDs.

### Play a specific video

```
RustTube play dQw4w9WgXcQ
RustTube play https://www.youtube.com/watch?v=dQw4w9WgXcQ
```

### Video info on play

When `show_info` is on (default), RustTube shows info before launching the player:

```
  Title:    Rust in 100 Seconds
  Channel:  Fireship
  Date:     2021-01-26
  Duration: 2:33
  Views:    2.4M
  Likes:    112K
  Desc:
    Rust is a memory-safe compiled programming language for building ...
```

### Search by type

```
RustTube search "lofi hip hop" --search-type music
RustTube search "fireship" --search-type accounts
RustTube search "rust course" --search-type playlists
```

### Subscribe by name or ID

```
RustTube subscribe "Fireship"
RustTube sub UCVjgV3T7WbKRHGEBWYAQbYQ
```

When you give a name, RustTube searches YouTube and confirms the match before saving.

### Unsubscribe by name or ID

```
RustTube unsubscribe "Fireship"
RustTube unsub fire
RustTube unsub UCVjgV3T7WbKRHGEBWYAQbYQ
```

Partial name matching is case-insensitive. If multiple channels match, they are listed and you are asked to be more specific.

### List subscriptions

```
RustTube subs
RustTube subscriptions
```

### Subscription feed

```
RustTube feed
```

```
   0  2026-09-05  How I built a CLI in Rust  Fireship          xKj3pL...
   1  2026-09-04  Rust is AMAZING            No Boilerplate    k3a1XV...
...
  Tip: `RustTube play <#>` to stream a result by number.
```

### Feed for a specific channel

```
RustTube feed UCVjgV3T7WbKRHGEBWYAQbYQ
RustTube feed "Fireship"
```

### Download a video

```
RustTube download dQw4w9WgXcQ
```

---

## 1080p Streaming

RustTube resolves direct CDN URLs via `yt-dlp --get-url` and passes them straight to your player. No temporary files, no buffering wait. MPV handles separate video+audio streams natively; VLC uses `--input-slave` for the audio track. MPV is recommended for the best experience.

---

## Cookie Support (optional)

For age-restricted or private content, export your browser cookies to a `cookies.txt` file (Netscape format) and place it at:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\RustTube\cookies.txt` |
| Linux / macOS | `~/.config/RustTube/cookies.txt` |

RustTube detects and uses the file automatically.

---

## Contributing

Contributions are welcome. To get started:

1. Fork the repository and create a branch for your feature or fix.
2. Make your changes, keeping the code style consistent with the existing codebase.
3. Test locally (`cargo test`, manual CLI testing).
4. Open a pull request with a clear description of what changed and why.

Open an issue first for significant changes so the approach can be discussed before implementation.

---

## License

<<<<<<< HEAD
MIT License. See [LICENSE](./LICENSE) for details.
=======
This project is licensed under the GNU General Public License v3.0 . See [LICENSE](./LICENSE) for details.
>>>>>>> 237bb112de4f1a11a6400996acf2f581a3b90262

---

## Acknowledgements

- [yt-dlp](https://github.com/yt-dlp/yt-dlp) for video extraction and URL resolution
- [rusty-ytdl](https://github.com/Mithronn/rusty_ytdl) for YouTube search
- [clap](https://github.com/clap-rs/clap) for CLI argument parsing
<<<<<<< HEAD
- [ffmpeg](https://ffmpeg.org) for stream merging
- [MPV](https://mpv.io) and [VLC](https://www.videolan.org/vlc/) for playback
=======
>>>>>>> 237bb112de4f1a11a6400996acf2f581a3b90262
