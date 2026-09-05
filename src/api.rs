use anyhow::Result;
use crate::SearchType as CliSearchType;
use rusty_ytdl::search::{YouTube, SearchOptions, SearchType as YtSearchType, SearchResult as YtSearchResult};

pub struct SearchResult {
    pub title: String,
    pub author: Option<String>,
    pub video_id: Option<String>,
    pub playlist_id: Option<String>,
    pub author_id: Option<String>,
}

pub async fn search(query: &str, search_type: &CliSearchType) -> Result<Vec<SearchResult>> {
    let yt = YouTube::new()?;
    let yt_search_type = match search_type {
        CliSearchType::Videos => YtSearchType::Video,
        CliSearchType::Playlists => YtSearchType::Playlist,
        CliSearchType::Accounts => YtSearchType::Channel,
        CliSearchType::Music => YtSearchType::Video,
    };

    let mut q = query.to_string();
    if matches!(search_type, CliSearchType::Music) {
        q.push_str(" music");
    }

    let options = SearchOptions {
        limit: 15,
        search_type: yt_search_type,
        safe_search: false,
    };

    let results = yt.search(&q, Some(&options)).await?;
    let mut mapped = Vec::new();

    for res in results {
        match res {
            YtSearchResult::Video(v) => {
                mapped.push(SearchResult {
                    title: v.title.clone(),
                    author: Some(v.channel.name.clone()),
                    video_id: Some(v.id.clone()),
                    playlist_id: None,
                    author_id: None,
                });
            }
            YtSearchResult::Playlist(p) => {
                mapped.push(SearchResult {
                    title: p.name.clone(),
                    author: Some(p.channel.name.clone()),
                    video_id: None,
                    playlist_id: Some(p.id.clone()),
                    author_id: None,
                });
            }
            YtSearchResult::Channel(c) => {
                mapped.push(SearchResult {
                    title: c.name.clone(),
                    author: Some(c.name.clone()),
                    video_id: None,
                    playlist_id: None,
                    author_id: Some(c.id.clone()),
                });
            }
        }
    }

    Ok(mapped)
}

pub struct ChannelVideo {
    pub title: String,
    pub author: String,
    pub video_id: String,
    pub published_text: String,
}

/// Fetches the display name for a single channel ID via its RSS feed.
/// Returns `None` if the request fails or the name cannot be parsed.
pub async fn channel_name(channel_id: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0")
        .build()
        .ok()?;

    let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={}", channel_id);
    let text = client.get(&url).send().await.ok()?.text().await.ok()?;

    // The feed formats <author> across multiple lines, so search for <name>
    // inside the <author> block rather than the concatenated "<author><name>".
    let author_start = text.find("<author>")?;
    let author_block = &text[author_start..];
    let name_start = author_block.find("<name>")? + 6;
    let name_end = author_block[name_start..].find("</name>")?;
    Some(author_block[name_start..name_start + name_end].trim().to_string())
}

pub async fn feed(channel_ids: &[String]) -> Result<Vec<ChannelVideo>> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0")
        .build()?;

    let mut all_videos = Vec::new();

    for id in channel_ids {
        let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={}", id);
        if let Ok(res) = client.get(&url).send().await {
            if let Ok(text) = res.text().await {
                let mut author = "Unknown".to_string();
                if let Some(a_start) = text.find("<author>") {
                    let block = &text[a_start..];
                    if let Some(n_start) = block.find("<name>") {
                        let rest = &block[n_start + 6..];
                        if let Some(n_end) = rest.find("</name>") {
                            author = rest[..n_end].trim().to_string();
                        }
                    }
                }

                let parts: Vec<&str> = text.split("<entry>").collect();
                for part in parts.iter().skip(1) {
                    let mut title = "Unknown".to_string();
                    let mut video_id = String::new();
                    let mut published = String::new();

                    if let Some(start) = part.find("<title>") {
                        if let Some(end) = part[start..].find("</title>") {
                            title = part[start + 7..start + end].to_string();
                        }
                    }
                    if let Some(start) = part.find("<yt:videoId>") {
                        if let Some(end) = part[start..].find("</yt:videoId>") {
                            video_id = part[start + 12..start + end].to_string();
                        }
                    }
                    if let Some(start) = part.find("<published>") {
                        if part[start..].contains("</published>") {
                            published = part[start + 11..start + 21].to_string();
                        }
                    }

                    if !video_id.is_empty() {
                        all_videos.push(ChannelVideo {
                            title,
                            author: author.clone(),
                            video_id,
                            published_text: published,
                        });
                    }
                }
            }
        }
    }

    Ok(all_videos)
}