use anyhow::{Result, Context};
use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

/// Returns the path to a manually exported cookies.txt if it exists.
fn cookies_file() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var("APPDATA").ok()?;
    #[cfg(not(windows))]
    let base = format!("{}/.config", std::env::var("HOME").ok()?);

    let path = PathBuf::from(base).join("RustTube").join("cookies.txt");
    if path.exists() { Some(path) } else { None }
}

/// Builds the cookie args: uses cookies.txt if present, otherwise passes no cookies.
fn cookies_arg() -> Vec<String> {
    if let Some(path) = cookies_file() {
        println!("Using cookies from: {}", path.display());
        return vec!["--cookies".to_string(), path.to_str().unwrap().to_string()];
    }

    vec![]
}

pub async fn download(url: &str) -> Result<()> {
    println!("Fetching video info via yt-dlp...");

    let cookie_args = cookies_arg();
    let mut args: Vec<&str> = vec![
        "--extractor-args", "youtube:player_client=ios,android,tv,web",
        "-f", "bestvideo[ext=mp4]+bestaudio[ext=m4a]/best[ext=mp4]/best",
        "--merge-output-format", "mp4",
        "--no-playlist",
        "--no-part",
        "-o", "%(title)s.%(ext)s",
    ];
    let cookie_refs: Vec<&str> = cookie_args.iter().map(String::as_str).collect();
    args.extend_from_slice(&cookie_refs);
    args.push(url);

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

/// Downloads the video in the background to `path`, streaming progress to stderr.
/// Called by player.rs; aborted via the task handle when the player closes.
pub async fn start_download_bg(url: &str, path: PathBuf) -> Result<()> {
    let path_str = path.to_str().context("Invalid temp path")?;
    let cookie_args = cookies_arg();

    let mut args: Vec<&str> = vec![
        "--extractor-args", "youtube:player_client=ios,android,tv,web",
        "-f", "bestvideo[ext=mp4]+bestaudio[ext=m4a]/best[ext=mp4]/best",
        "--merge-output-format", "mp4",
        "--no-playlist",
        "--no-part",
        "-o", path_str,
    ];
    let cookie_refs: Vec<&str> = cookie_args.iter().map(String::as_str).collect();
    args.extend_from_slice(&cookie_refs);
    args.push(url);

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