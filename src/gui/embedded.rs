use std::path::{Path, PathBuf};

use anyhow::Result;
use tokio::sync::mpsc::UnboundedSender;

use crate::player;

pub async fn prepare(
    url: &str,
    quality: u32,
    has_ffmpeg: bool,
    dir: &Path,
    progress: UnboundedSender<f32>,
) -> Result<PathBuf> {
    player::prepare_playback(url, quality, has_ffmpeg, dir, progress).await
}
