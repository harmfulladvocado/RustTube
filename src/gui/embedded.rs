use anyhow::Result;

use crate::player;

pub async fn resolve(url: &str, quality: u32, has_ffmpeg: bool) -> Result<player::StreamInfo> {
    player::resolve_stream_urls(url, quality, has_ffmpeg).await
}
