use tokio::process::Command;
use anyhow::Result;
use std::env;
use std::path::PathBuf;

pub async fn play(url: &str) -> Result<()> {
    println!("Resolving native stream and buffering...");

    // Store in OS temp directory (/tmp/RustTube on Linux, AppData\Local\Temp\RustTube on Windows)
    let temp_dir = env::temp_dir().join("RustTube");
    let _ = std::fs::create_dir_all(&temp_dir);

    // Create a unique file path using PID to prevent file locking collisions
    let pid = std::process::id();
    let temp_path = temp_dir.join(format!("stream_{}.mp4", pid));

    let _ = std::fs::remove_file(&temp_path);

    let download_url = url.to_string();
    let download_path = temp_path.clone();

    // Spawn background download task
    let mut download_child = Command::new("yt-dlp")
        .args([
            "--extractor-args", "youtube:player_client=ios,android,tv,web",
            "-f", "bestvideo[ext=mp4]+bestaudio[ext=m4a]/best[ext=mp4]/best",
            "--merge-output-format", "mp4",
            "--no-playlist",
            "--no-part",
            "-o", download_path.to_str().unwrap(),
            &download_url,
        ])
        .stderr(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::null())
        .spawn()?;

    // Poll for up to 40 × 500ms = 20 seconds for buffer to reach at least 500 KB
    let mut ready = false;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        let size = std::fs::metadata(&temp_path).map(|m| m.len()).unwrap_or(0);
        if size > 500_000 {
            ready = true;
            break;
        }
    }

    if !ready {
        let _ = download_child.kill().await;
        let _ = std::fs::remove_file(&temp_path);
        anyhow::bail!(
            "Stream buffer timed out. Check that yt-dlp is installed (`yt-dlp --version`) \
             and that the video ID is correct."
        );
    }

    println!("Launching player...");

    #[cfg(windows)]
    let paths = [
        "vlc",
        "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe",
        "C:\\Program Files (x86)\\VideoLAN\\VLC\\vlc.exe",
        "mpv",
    ];

    #[cfg(not(windows))]
    let paths = ["vlc", "mpv", "mplayer"];

    let mut spawned = false;
    for path in paths {
        let mut cmd = Command::new(path);
        cmd.arg(&temp_path);

        if let Ok(mut child) = cmd.spawn() {
            println!("Successfully started streaming with {}!", path);
            spawned = true;
            let _ = child.wait().await;
            break;
        }
    }

    // Kill background yt-dlp process when media player exits
    let _ = download_child.kill().await;

    // Small delay to let the OS release file descriptors
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    if let Err(e) = std::fs::remove_file(&temp_path) {
        eprintln!("Failed to remove temporary file {}: {}", temp_path.display(), e);
    } else {
        println!("Temporary stream file cleaned up successfully.");
    }

    if !spawned {
        anyhow::bail!("Error: Could not find VLC, MPV, or MPlayer installed.");
    }

    Ok(())
}