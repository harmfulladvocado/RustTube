use anyhow::{Result, Context};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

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
            "bestvideo[height<={q}][ext=mp4]+bestaudio[ext=m4a]\
             /bestvideo[height<={q}]+bestaudio/best[height<={q}]",
            q = quality
        )
    } else {
        format!("best[height<={q}][ext=mp4]/best[height<={q}]/best", q = quality)
    }
}

/// Builds the common yt-dlp argument list shared by download commands.
fn base_args(output: &str, quality: u32, has_ffmpeg: bool) -> Vec<String> {
    let mut args = vec![
        "-f".to_string(), format_selector(quality, has_ffmpeg),
        "--no-playlist".to_string(),
        "--no-part".to_string(),
        "-o".to_string(), output.to_string(),
    ];
    if has_ffmpeg {
        args.push("--merge-output-format".to_string());
        args.push("mp4".to_string());
    }
    args
}

pub async fn download(url: &str, quality: u32, has_ffmpeg: bool) -> Result<()> {
    if has_ffmpeg {
        println!("Downloading (up to {}p, ffmpeg available)...", quality);
    } else {
        println!("Downloading (up to {}p, no ffmpeg -- install it for 1080p+)...", quality);
    }

    let mut args = base_args("%(title)s.%(ext)s", quality, has_ffmpeg);
    push_cookie_args(&mut args);
    args.push(url.to_string());

    let status = Command::new("yt-dlp")
        .args(&args)
        .status()
        .await
        .context("Failed to launch yt-dlp. Is it installed and on your PATH?")?;

    if !status.success() {
        anyhow::bail!("yt-dlp exited with status: {}", status);
    }

    println!("Download complete!");
    Ok(())
}

/// Downloads the video in the background to `path`.
pub async fn start_download_bg(url: &str, path: PathBuf, quality: u32, has_ffmpeg: bool) -> Result<()> {
    let path_str = path.to_str().context("Invalid temp path")?.to_string();

    let mut args = base_args(&path_str, quality, has_ffmpeg);
    push_cookie_args(&mut args);
    args.push(url.to_string());

    let status = Command::new("yt-dlp")
        .args(&args)
        .stderr(Stdio::inherit())
        .stdout(Stdio::null())
        .status()
        .await
        .context("Failed to launch yt-dlp. Is it installed and on your PATH?")?;

    if !status.success() {
        anyhow::bail!("yt-dlp exited with non-zero status: {}", status);
    }

    Ok(())
}