use anyhow::{Context, Result};
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{Config, PlayerKind};
use crate::extractor::{format_selector, push_cookie_args};

/// Resolves the stream and launches the external player without waiting for it.
pub async fn play_background(url: &str, conf: &Config, has_ffmpeg: bool) -> Result<()> {
    let stream = resolve_stream_urls(url, conf.quality(), has_ffmpeg).await?;
    spawn_player(&stream.urls, has_ffmpeg, conf.external_player)?;
    Ok(())
}

/// Downloads a video with yt-dlp, reporting progress from 0.0 to 1.0.
pub async fn download_video(
    url: &str,
    quality: u32,
    has_ffmpeg: bool,
    output_dir: &Path,
    progress: UnboundedSender<f32>,
) -> Result<()> {
    let output_template = output_dir.join("%(title)s [%(id)s].%(ext)s");
    let mut args = vec![
        "-f".to_string(),
        format_selector(quality, has_ffmpeg),
        "--no-playlist".to_string(),
        "--newline".to_string(),
        "--progress-template".to_string(),
        "download:%(progress._percent_str)s".to_string(),
        "-o".to_string(),
        output_template.to_string_lossy().into_owned(),
    ];
    push_cookie_args(&mut args);
    args.push(url.to_string());

    let mut child = Command::new(crate::tools::yt_dlp())
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to run yt-dlp. Is it installed and on your PATH?")?;

    let stderr = child.stderr.take().context("yt-dlp stderr unavailable")?;
    let mut lines = BufReader::new(stderr).lines();
    let mut tail: Vec<String> = Vec::with_capacity(6);
    while let Some(line) = lines.next_line().await? {
        if let Some(value) = line.strip_prefix("download:") {
            if let Ok(percent) = value.trim().trim_end_matches('%').trim().parse::<f32>() {
                // receiver gone if download canceled
                let _ = progress.send((percent / 100.0).clamp(0.0, 1.0));
            }
        } else if !line.trim().is_empty() {
            if tail.len() == 6 {
                tail.remove(0);
            }
            tail.push(line);
        }
    }

    let status = child.wait().await?;
    if !status.success() {
        anyhow::bail!(
            "yt-dlp could not download the video.\n{}",
            if tail.is_empty() {
                "Check that yt-dlp is up to date (`yt-dlp -U`).".to_string()
            } else {
                tail.join("\n")
            }
        );
    }
    Ok(())
}

pub(crate) struct StreamInfo {
    pub urls: Vec<String>,
    pub _duration: Option<f64>,
}

pub(crate) async fn resolve_stream_urls(
    url: &str,
    quality: u32,
    has_ffmpeg: bool,
) -> Result<StreamInfo> {
    resolve_stream(url, format_selector(quality, has_ffmpeg)).await
}

async fn resolve_stream(url: &str, selector: String) -> Result<StreamInfo> {
    let mut get_url_args = vec![
        "-f".to_string(),
        selector,
        "--get-url".to_string(),
        "--print".to_string(),
        "duration".to_string(),
        "--no-playlist".to_string(),
    ];
    push_cookie_args(&mut get_url_args);
    get_url_args.push(url.to_string());

    let output = Command::new(crate::tools::yt_dlp())
        .args(&get_url_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .context("Failed to run yt-dlp. Is it installed and on your PATH?")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr
            .lines()
            .filter(|line| !line.trim().is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::bail!(
            "yt-dlp could not resolve a stream URL.\n{}",
            if detail.is_empty() {
                "Check the video ID and that yt-dlp is up to date (`yt-dlp -U`).".to_string()
            } else {
                detail
            }
        );
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    let mut duration = None;
    let mut urls = Vec::new();
    for line in lines {
        if line.starts_with("http") {
            urls.push(line.to_owned());
        } else if duration.is_none() {
            duration = line.parse::<f64>().ok();
        }
    }

    if urls.is_empty() {
        anyhow::bail!("yt-dlp returned no stream URLs for this video.");
    }

    Ok(StreamInfo {
        urls,
        _duration: duration,
    })
}

fn spawn_player(
    urls: &[String],
    has_ffmpeg: bool,
    preferred: PlayerKind,
) -> Result<tokio::process::Child> {
    let first = match preferred {
        PlayerKind::Mpv => try_mpv(urls),
        PlayerKind::Vlc => try_vlc(urls, has_ffmpeg),
    };
    if let Some(child) = first {
        println!("Streaming with {}.", preferred.label());
        return Ok(child);
    }

    let fallback = match preferred {
        PlayerKind::Mpv => PlayerKind::Vlc,
        PlayerKind::Vlc => PlayerKind::Mpv,
    };
    let second = match fallback {
        PlayerKind::Mpv => try_mpv(urls),
        PlayerKind::Vlc => try_vlc(urls, has_ffmpeg),
    };
    if let Some(child) = second {
        println!("Streaming with {}.", fallback.label());
        return Ok(child);
    }

    anyhow::bail!(
        "Could not find MPV or VLC. Install one and ensure it is on your PATH.\n\
         MPV is recommended for best quality (handles separate video+audio streams natively)."
    );
}

fn try_mpv(urls: &[String]) -> Option<tokio::process::Child> {
    let mut cmd = Command::new("mpv");
    for url in urls {
        cmd.arg(url);
    }
    cmd.arg("--referrer=https://www.youtube.com/");
    cmd.stdout(Stdio::null()).stderr(Stdio::inherit());
    cmd.spawn().ok()
}

fn try_vlc(urls: &[String], _has_ffmpeg: bool) -> Option<tokio::process::Child> {
    #[cfg(windows)]
    let vlc_paths = &[
        "vlc",
        "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe",
        "C:\\Program Files (x86)\\VideoLAN\\VLC\\vlc.exe",
    ][..];
    #[cfg(not(windows))]
    let vlc_paths = &["vlc"][..];

    for vlc in vlc_paths {
        let mut cmd = Command::new(vlc);
        cmd.arg("--quiet");
        cmd.arg("--no-plugins-cache");
        cmd.arg(&urls[0]);
        if urls.len() > 1 {
            cmd.arg(format!("--input-slave={}", urls[1]));
        }
        cmd.arg("--no-video-title-show");
        cmd.stdout(Stdio::null()).stderr(Stdio::inherit());
        if let Ok(child) = cmd.spawn() {
            return Some(child);
        }
    }
    None
}
