use std::path::PathBuf;

/// Returns the path to a manually exported cookies.txt if it exists.
pub fn cookies_file() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var("APPDATA").ok()?;
    #[cfg(not(windows))]
    let base = format!("{}/.config", std::env::var("HOME").ok()?);

    let path = PathBuf::from(base).join("RustTube").join("cookies.txt");
    path.exists().then_some(path)
}

/// Appends `--cookies <path>` to `args` if a cookies.txt is present.
pub fn push_cookie_args(args: &mut Vec<String>) {
    if let Some(path) = cookies_file() {
        println!("Using cookies from: {}", path.display());
        args.push("--cookies".to_string());
        args.push(path.to_string_lossy().into_owned());
    }
}

/// Builds the yt-dlp format selector for the given quality and ffmpeg availability.
///
/// With ffmpeg: fetches separate video + audio streams and merges them (enables 1080p+).
/// Without ffmpeg: falls back to a pre-muxed single stream (capped at 720p by YouTube).
pub fn format_selector(quality: u32, has_ffmpeg: bool) -> String {
    if has_ffmpeg {
        format!(
            "bestvideo[height<={q}][vcodec^=avc1]+bestaudio[ext=m4a]\
             /bestvideo[height<={q}][ext=mp4]+bestaudio[ext=m4a]\
             /bestvideo[height<={q}]+bestaudio/best[height<={q}]",
            q = quality
        )
    } else {
        format!(
            "best[height<={q}][vcodec^=avc1][ext=mp4]\
             /best[height<={q}][ext=mp4]/best[height<={q}]/best",
            q = quality
        )
    }
}
