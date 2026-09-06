use anyhow::Result;
use crate::SearchType as CliSearchType;
use rusty_ytdl::search::{YouTube, SearchOptions, SearchType as YtSearchType, SearchResult as YtSearchResult};

pub struct SearchResult {
    pub title: String,
    pub author: Option<String>,
    pub video_id: Option<String>,
    pub playlist_id: Option<String>,
    pub author_id: Option<String>,
    pub subscribers: Option<u64>,
    pub duration: Option<String>,
    pub views: Option<u64>,
}

pub async fn search(query: &str, search_type: &CliSearchType) -> Result<Vec<SearchResult>> {
    let yt = YouTube::new()?;
    let yt_search_type = match search_type {
        CliSearchType::Videos    => YtSearchType::Video,
        CliSearchType::Playlists => YtSearchType::Playlist,
        CliSearchType::Accounts  => YtSearchType::Channel,
        CliSearchType::Music     => YtSearchType::Video,
    };

    let q: std::borrow::Cow<str> = if matches!(search_type, CliSearchType::Music) {
        format!("{} music", query).into()
    } else {
        query.into()
    };

    let options = SearchOptions { limit: 15, search_type: yt_search_type, safe_search: false };
    let results = yt.search(q.as_ref(), Some(&options)).await?;

    let mut mapped: Vec<SearchResult> = Vec::with_capacity(results.len());
    let mut channel_ids: Vec<(usize, String)> = Vec::new(); // (index, channel_id) for sub enrichment

    for res in results {
        match res {
            YtSearchResult::Video(v) => {
                let duration = (v.duration > 0).then(|| {
                    let secs = v.duration / 1000;
                    let h = secs / 3600;
                    let m = (secs % 3600) / 60;
                    let s = secs % 60;
                    if h > 0 { format!("{}:{:02}:{:02}", h, m, s) }
                    else      { format!("{}:{:02}", m, s) }
                });
                let views = (v.views > 0).then_some(v.views);
                mapped.push(SearchResult {
                    title: v.title,
                    author: Some(v.channel.name),
                    video_id: Some(v.id),
                    playlist_id: None,
                    author_id: None,
                    subscribers: (v.channel.subscribers > 0).then_some(v.channel.subscribers),
                    duration,
                    views,
                });
            }
            YtSearchResult::Playlist(p) => {
                mapped.push(SearchResult {
                    title: p.name,
                    author: Some(p.channel.name),
                    video_id: None,
                    playlist_id: Some(p.id),
                    author_id: None,
                    subscribers: None,
                    duration: None,
                    views: None,
                });
            }
            YtSearchResult::Channel(c) => {
                let idx = mapped.len();
                // rusty-ytdl rarely returns subscriber counts; enrich below.
                let subs_from_search = (c.subscribers > 0).then_some(c.subscribers);
                channel_ids.push((idx, c.id.clone()));
                mapped.push(SearchResult {
                    title: c.name.clone(),
                    author: Some(c.name),
                    video_id: None,
                    playlist_id: None,
                    author_id: Some(c.id),
                    subscribers: subs_from_search,
                    duration: None,
                    views: None,
                });
            }
        }
    }

    // Enrich channel subscriber counts in parallel when the search returned channels.
    // rusty-ytdl almost never populates this field, so we scrape the channel page.
    if !channel_ids.is_empty() {
        let client = build_client(8);
        let enriched: Vec<(usize, Option<u64>)> = futures::future::join_all(
            channel_ids.iter().map(|(idx, id)| {
                let client = client.clone();
                let id = id.clone();
                async move { (*idx, fetch_subscriber_count(&client, &id).await) }
            })
        ).await;
        for (idx, subs) in enriched {
            if let Some(s) = subs {
                mapped[idx].subscribers = Some(s);
            }
        }
    }

    Ok(mapped)
}

// ─── Subscriber count scraping ───────────────────────────────────────────────

/// Fetches subscriber count for a channel by scraping the channel's about page.
/// YouTube embeds it as a JSON blob: "subscriberCountText":{"simpleText":"1.23M subscribers"}
/// Falls back to the RSS feed (which has no subs) then returns None.
async fn fetch_subscriber_count(client: &reqwest::Client, channel_id: &str) -> Option<u64> {
    let url = format!("https://www.youtube.com/channel/{}/about", channel_id);
    let text = client.get(&url).send().await.ok()?.text().await.ok()?;
    parse_subscriber_count(&text)
}

/// Parses subscriber count from the YouTube channel page HTML.
/// Handles formats like "1.23M subscribers", "456K subscribers", "789 subscribers".
fn parse_subscriber_count(html: &str) -> Option<u64> {
    // Pattern 1: "subscriberCountText":{"simpleText":"1.23M subscribers"}
    let marker = "\"subscriberCountText\":{\"simpleText\":\"";
    if let Some(pos) = html.find(marker) {
        let rest = &html[pos + marker.len()..];
        if let Some(end) = rest.find('"') {
            return parse_count_str(&rest[..end]);
        }
    }
    // Pattern 2: "subscriberCountText":{"runs":[{"text":"1.23M"}
    let marker2 = "\"subscriberCountText\":{\"runs\":[{\"text\":\"";
    if let Some(pos) = html.find(marker2) {
        let rest = &html[pos + marker2.len()..];
        if let Some(end) = rest.find('"') {
            return parse_count_str(&rest[..end]);
        }
    }
    None
}

/// Converts "1.23M subscribers" / "456K" / "789" to a u64.
fn parse_count_str(s: &str) -> Option<u64> {
    // Strip trailing text like " subscribers"
    let s = s.split_whitespace().next().unwrap_or(s);
    if let Some(n) = s.strip_suffix('B').or_else(|| s.strip_suffix('b')) {
        return n.parse::<f64>().ok().map(|f| (f * 1_000_000_000.0) as u64);
    }
    if let Some(n) = s.strip_suffix('M').or_else(|| s.strip_suffix('m')) {
        return n.parse::<f64>().ok().map(|f| (f * 1_000_000.0) as u64);
    }
    if let Some(n) = s.strip_suffix('K').or_else(|| s.strip_suffix('k')) {
        return n.parse::<f64>().ok().map(|f| (f * 1_000.0) as u64);
    }
    s.replace(',', "").parse::<u64>().ok()
}

// ─── Shared HTTP client builder ──────────────────────────────────────────────

fn build_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .expect("failed to build HTTP client")
}

// ─── Video info (fetched via yt-dlp --dump-json) ─────────────────────────────

pub struct VideoInfo {
    pub title: String,
    pub uploader: String,
    pub description: String,
    pub duration_string: String,
    pub view_count: Option<u64>,
    pub like_count: Option<u64>,
    pub upload_date: String,
}

impl VideoInfo {
    pub fn date_display(&self) -> String {
        if self.upload_date.len() == 8 {
            format!("{}-{}-{}", &self.upload_date[..4], &self.upload_date[4..6], &self.upload_date[6..8])
        } else {
            self.upload_date.clone()
        }
    }
}

pub async fn video_info(url: &str) -> Option<VideoInfo> {
    let output = tokio::process::Command::new("yt-dlp")
        .args(["--dump-json", "--no-playlist", url])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .await
        .ok()?;

    if !output.status.success() { return None; }

    let text = String::from_utf8(output.stdout).ok()?;
    parse_video_info_json(&text)
}

fn parse_video_info_json(json: &str) -> Option<VideoInfo> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;

    let title = v["title"].as_str().unwrap_or("Unknown").to_owned();
    let uploader = v["uploader"].as_str()
        .or_else(|| v["channel"].as_str())
        .unwrap_or("Unknown")
        .to_owned();
    let description = v["description"].as_str().unwrap_or("").to_owned();
    let duration_string = v["duration_string"].as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            v["duration"].as_f64().map(|d| {
                let d = d as u64;
                let h = d / 3600;
                let m = (d % 3600) / 60;
                let s = d % 60;
                if h > 0 { format!("{}:{:02}:{:02}", h, m, s) } else { format!("{}:{:02}", m, s) }
            }).unwrap_or_default()
        });
    let view_count  = v["view_count"].as_u64();
    let like_count  = v["like_count"].as_u64();
    let upload_date = v["upload_date"].as_str().unwrap_or("").to_owned();

    Some(VideoInfo { title, uploader, description, duration_string, view_count, like_count, upload_date })
}

// ─── Channel feed & name resolution ──────────────────────────────────────────

pub struct ChannelVideo {
    pub title: String,
    pub author: String,
    pub video_id: String,
    pub published: String,
}

impl ChannelVideo {
    pub fn published_date(&self) -> &str {
        self.published.get(..10).unwrap_or(self.published.as_str())
    }
}

#[inline]
fn extract_tag<'a>(text: &'a str, open_tag: &str, close_tag: &str) -> Option<&'a str> {
    let start = text.find(open_tag)? + open_tag.len();
    let end   = text[start..].find(close_tag)?;
    Some(text[start..start + end].trim())
}

#[inline]
fn parse_author(text: &str) -> Option<&str> {
    let author_start = text.find("<author>")?;
    extract_tag(&text[author_start..], "<name>", "</name>")
}

pub async fn channel_name(channel_id: &str) -> Option<String> {
    let client = build_client(8);
    let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={}", channel_id);
    let text = client.get(&url).send().await.ok()?.text().await.ok()?;
    parse_author(&text).map(str::to_owned)
}

/// Resolves a channel name or ID to a UC... channel ID.
pub async fn resolve_channel_id(name_or_id: &str) -> Option<String> {
    if name_or_id.starts_with("UC") && name_or_id.len() > 20 {
        return Some(name_or_id.to_owned());
    }
    let yt = YouTube::new().ok()?;
    let options = SearchOptions { limit: 1, search_type: YtSearchType::Channel, safe_search: false };
    let results = yt.search(name_or_id, Some(&options)).await.ok()?;
    for res in results {
        if let YtSearchResult::Channel(c) = res {
            return Some(c.id);
        }
    }
    None
}

pub async fn feed(channel_ids: &[String]) -> Result<Vec<ChannelVideo>> {
    let client = build_client(10);

    let texts: Vec<_> = futures::future::join_all(
        channel_ids.iter().map(|id| {
            let client = client.clone();
            let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={}", id);
            async move { client.get(&url).send().await?.text().await }
        })
    ).await;

    let mut all_videos: Vec<ChannelVideo> = Vec::with_capacity(channel_ids.len() * 15);

    for text in texts.into_iter().flatten() {
        let author = parse_author(&text).unwrap_or("Unknown");
        let mut remaining = text.as_str();

        while let Some(entry_pos) = remaining.find("<entry>") {
            remaining = &remaining[entry_pos + 7..];
            let entry_end = remaining.find("</entry>").unwrap_or(remaining.len());
            let entry = &remaining[..entry_end];

            let video_id = match extract_tag(entry, "<yt:videoId>", "</yt:videoId>") {
                Some(id) if !id.is_empty() => id.to_owned(),
                _ => { remaining = &remaining[entry_end..]; continue; }
            };

            let title     = extract_tag(entry, "<title>",     "</title>").unwrap_or("Unknown").to_owned();
            let published = extract_tag(entry, "<published>", "</published>").unwrap_or("").to_owned();

            all_videos.push(ChannelVideo { title, author: author.to_owned(), video_id, published });
            remaining = &remaining[entry_end..];
        }
    }

    all_videos.sort_unstable_by(|a, b| b.published.cmp(&a.published));
    Ok(all_videos)
}