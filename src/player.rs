use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

use rustypipe::param::StreamFilter;

use crate::api;
use crate::config::{Config, FetchEngine, PlayerKind};
use crate::extractor::{format_selector, push_cookie_args};

// keep console tools from flashing a terminal window
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn no_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Resolves the stream and launches the external player without waiting for it.
pub async fn play_background(url: &str, conf: &Config, has_ffmpeg: bool) -> Result<()> {
    let stream = resolve_stream_urls(url, conf.quality(), has_ffmpeg, conf.fetch_engine).await?;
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
    let selector = format_selector(quality, has_ffmpeg);
    run_download(url, &selector, &output_template, progress).await
}

/// Downloads and merges a video into `dir`, returning the merged file path.
pub async fn prepare_playback(
    url: &str,
    quality: u32,
    has_ffmpeg: bool,
    dir: &Path,
    progress: UnboundedSender<f32>,
) -> Result<PathBuf> {
    let output_template = dir.join("media.%(ext)s");
    let selector = format_selector(quality, has_ffmpeg);
    run_download(url, &selector, &output_template, progress).await?;

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if !name.starts_with("media.") || name.ends_with(".part") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
            newest = Some((modified, path));
        }
    }
    newest
        .map(|(_, path)| path)
        .context("yt-dlp did not produce a playable file.")
}

async fn run_download(
    url: &str,
    selector: &str,
    output_template: &Path,
    progress: UnboundedSender<f32>,
) -> Result<()> {
    let mut args = vec![
        "-f".to_string(),
        selector.to_string(),
        "--no-playlist".to_string(),
        "--newline".to_string(),
        "--progress-template".to_string(),
        "download:%(progress._percent_str)s".to_string(),
        "-o".to_string(),
        output_template.to_string_lossy().into_owned(),
    ];
    push_cookie_args(&mut args);
    args.push(url.to_string());

    let mut command = Command::new(crate::tools::yt_dlp());
    command
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.kill_on_drop(true);
    let mut child = no_window(&mut command)
        .spawn()
        .context("Failed to run yt-dlp. Is it installed and on your PATH?")?;

    let stdout = child.stdout.take().context("yt-dlp stdout unavailable")?;
    let stderr = child.stderr.take().context("yt-dlp stderr unavailable")?;
    let progress_out = progress.clone();

    // yt-dlp writes progress to stdout, but parse stderr too for safety
    let progress_task = tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(percent) = parse_progress(&line) {
                let _ = progress_out.send(percent);
            }
        }
    });

    let mut tail: Vec<String> = Vec::with_capacity(6);
    let mut lines = BufReader::new(stderr).lines();
    while let Some(line) = lines.next_line().await? {
        if let Some(percent) = parse_progress(&line) {
            let _ = progress.send(percent);
        } else if !line.trim().is_empty() {
            if tail.len() == 6 {
                tail.remove(0);
            }
            tail.push(line);
        }
    }

    let status = child.wait().await?;
    let _ = progress_task.await;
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

// parses a "download: 42.3%" line into 0.0..=1.0
fn parse_progress(line: &str) -> Option<f32> {
    let value = line.strip_prefix("download:")?;
    let percent = value
        .trim()
        .trim_end_matches('%')
        .trim()
        .parse::<f32>()
        .ok()?;
    Some((percent / 100.0).clamp(0.0, 1.0))
}

pub(crate) struct StreamInfo {
    pub urls: Vec<String>,
    pub _duration: Option<f64>,
}

pub(crate) async fn resolve_stream_urls(
    url: &str,
    quality: u32,
    has_ffmpeg: bool,
    engine: FetchEngine,
) -> Result<StreamInfo> {
    match engine {
        FetchEngine::NewPipe => resolve_newpipe_stream(url, quality).await,
        FetchEngine::RustyYtdl | FetchEngine::YtDlp => {
            resolve_stream(url, format_selector(quality, has_ffmpeg)).await
        }
    }
}

async fn resolve_newpipe_stream(url: &str, quality: u32) -> Result<StreamInfo> {
    let video_id = video_id(url).context("Could not find a video ID in the URL.")?;
    let player = api::rustypipe()?
        .query()
        .player(video_id)
        .await
        .map_err(|err| anyhow!("NewPipe could not resolve a stream.\n{err}"))?;

    let filter = StreamFilter::new().video_max_res(quality);
    let (video, audio) = player.select_video_audio_stream(&filter);

    let mut urls = Vec::with_capacity(2);
    if let Some(video) = video {
        urls.push(video.url.clone());
    }
    if let Some(audio) = audio {
        urls.push(audio.url.clone());
    }
    if urls.is_empty() {
        anyhow::bail!("NewPipe returned no stream URLs for this video.");
    }

    Ok(StreamInfo {
        urls,
        _duration: Some(f64::from(player.details.duration)),
    })
}

fn video_id(url: &str) -> Option<&str> {
    let id = url.split("watch?v=").nth(1)?;
    Some(id.split(['&', '#']).next().unwrap_or(id))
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

    let mut command = Command::new(crate::tools::yt_dlp());
    command
        .args(&get_url_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = no_window(&mut command)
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
    no_window(&mut cmd).spawn().ok()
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
        cmd.arg(&urls[0]);
        if urls.len() > 1 {
            cmd.arg(format!("--input-slave={}", urls[1]));
        }
        cmd.arg("--no-video-title-show");
        cmd.stdout(Stdio::null()).stderr(Stdio::inherit());
        if let Ok(child) = no_window(&mut cmd).spawn() {
            return Some(child);
        }
    }
    None
}
