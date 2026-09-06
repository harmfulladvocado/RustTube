use tokio::process::Command;
use anyhow::{Result, Context};
use std::process::Stdio;

use crate::config::Config;
use crate::api::{video_info, VideoInfo};
use crate::extractor::push_cookie_args;
use crate::fmt_count;

pub async fn play(url: &str, conf: &Config, has_ffmpeg: bool, show_info: bool) -> Result<()> {
    let quality = conf.quality();

    println!("Resolving stream URL...");

    let format = if has_ffmpeg {
        format!(
            "bestvideo[height<={q}][ext=mp4]+bestaudio[ext=m4a]\
             /bestvideo[height<={q}]+bestaudio/best[height<={q}]",
            q = quality
        )
    } else {
        format!("best[height<={q}][ext=mp4]/best[height<={q}]/best", q = quality)
    };

    let mut get_url_args = vec![
        "-f".to_string(), format,
        "--get-url".to_string(),
        "--no-playlist".to_string(),
    ];
    push_cookie_args(&mut get_url_args);
    get_url_args.push(url.to_string());

    // Fetch info and stream URL concurrently.
    let info_task = if show_info {
        let url_owned = url.to_owned();
        Some(tokio::spawn(async move { video_info(&url_owned).await }))
    } else {
        None
    };

    let output = Command::new("yt-dlp")
        .args(&get_url_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
        .context("Failed to run yt-dlp. Is it installed and on your PATH?")?;

    if !output.status.success() {
        anyhow::bail!(
            "yt-dlp could not resolve a stream URL. \
             Check the video ID and that yt-dlp is up to date (`yt-dlp -U`)."
        );
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let stream_urls: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();

    if stream_urls.is_empty() {
        anyhow::bail!("yt-dlp returned no stream URLs for this video.");
    }

    if let Some(task) = info_task {
        if let Ok(Some(info)) = task.await {
            print_video_info(&info, conf.desc_lines);
        }
    }

    println!("Launching player...");
    launch_player(&stream_urls, has_ffmpeg).await
}

fn print_video_info(info: &VideoInfo, desc_lines: usize) {
    println!();
    println!("  Title:    {}", info.title);
    println!("  Channel:  {}", info.uploader);
    println!("  Date:     {}", info.date_display());
    println!("  Duration: {}", info.duration_string);
    if let Some(v) = info.view_count { println!("  Views:    {}", fmt_count(v)); }
    if let Some(l) = info.like_count { println!("  Likes:    {}", fmt_count(l)); }

    if desc_lines > 0 {
        let lines: Vec<&str> = info.description
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(desc_lines)
            .collect();
        if !lines.is_empty() {
            println!("  Desc:");
            for line in lines {
                let preview: String = line.chars().take(120).collect();
                let ellipsis = if line.chars().count() > 120 { "..." } else { "" };
                println!("    {}{}", preview, ellipsis);
            }
        }
    }
    println!();
}

async fn launch_player(urls: &[&str], has_ffmpeg: bool) -> Result<()> {
    if let Some(mut child) = try_mpv(urls).await {
        println!("Streaming with mpv.");
        let _ = child.wait().await;
        return Ok(());
    }

    if let Some(mut child) = try_vlc(urls, has_ffmpeg).await {
        println!("Streaming with VLC.");
        let _ = child.wait().await;
        return Ok(());
    }

    anyhow::bail!(
        "Could not find MPV or VLC. Install one and ensure it is on your PATH.\n\
         MPV is recommended for best quality (handles separate video+audio streams natively)."
    );
}

async fn try_mpv(urls: &[&str]) -> Option<tokio::process::Child> {
    let mut cmd = Command::new("mpv");
    for url in urls { cmd.arg(url); }
    cmd.arg("--referrer=https://www.youtube.com/");
    cmd.stdout(Stdio::null()).stderr(Stdio::inherit());
    cmd.spawn().ok()
}

async fn try_vlc(urls: &[&str], _has_ffmpeg: bool) -> Option<tokio::process::Child> {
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
        cmd.arg(urls[0]);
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