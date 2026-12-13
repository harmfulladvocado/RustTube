use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use rusty_ytdl::search::{
    SearchOptions, SearchResult as YtSearchResult, SearchType as YtSearchType, YouTube,
};
use rustypipe::client::RustyPipe;
use rustypipe::model::{Thumbnail, YouTubeItem};
use rustypipe::param::search_filter::{ItemType, SearchFilter};
use serde_json::Value;
use tokio::process::Command;

use crate::config::FetchEngine;
use crate::extractor::push_cookie_args;

#[derive(Clone, Copy, Default, Debug)]
pub enum SearchType {
    #[default]
    Videos,
    Playlists,
    Accounts,
    Music,
}

pub struct SearchResult {
    pub title: String,
    pub author: Option<String>,
    pub video_id: Option<String>,
    pub playlist_id: Option<String>,
    pub author_id: Option<String>,
    pub author_icon: Option<String>,
    pub subscribers: Option<u64>,
    pub duration: Option<String>,
    pub views: Option<u64>,
}

pub async fn search(
    query: &str,
    search_type: &SearchType,
    engine: FetchEngine,
) -> Result<Vec<SearchResult>> {
    match engine {
        FetchEngine::RustyYtdl => search_rusty_ytdl(query, search_type).await,
        FetchEngine::NewPipe => search_newpipe(query, search_type).await,
        FetchEngine::YtDlp => search_ytdlp(query, search_type).await,
    }
}

async fn search_rusty_ytdl(query: &str, search_type: &SearchType) -> Result<Vec<SearchResult>> {
    let yt = YouTube::new()?;
    let yt_search_type = match search_type {
        SearchType::Videos => YtSearchType::Video,
        SearchType::Playlists => YtSearchType::Playlist,
        SearchType::Accounts => YtSearchType::Channel,
        SearchType::Music => YtSearchType::Video,
    };

    let q: std::borrow::Cow<str> = if matches!(search_type, SearchType::Music) {
        format!("{} music", query).into()
    } else {
        query.into()
    };

    let options = SearchOptions {
        limit: 15,
        search_type: yt_search_type,
        safe_search: false,
    };
    let results = yt.search(q.as_ref(), Some(&options)).await?;

    let mut mapped: Vec<SearchResult> = Vec::with_capacity(results.len());
    let mut channel_ids: Vec<(usize, String)> = Vec::new();

    for res in results {
        match res {
            YtSearchResult::Video(v) => {
                let duration = (v.duration > 0).then(|| {
                    let secs = v.duration / 1000;
                    let h = secs / 3600;
                    let m = (secs % 3600) / 60;
                    let s = secs % 60;
                    if h > 0 {
                        format!("{}:{:02}:{:02}", h, m, s)
                    } else {
                        format!("{}:{:02}", m, s)
                    }
                });
                let views = (v.views > 0).then_some(v.views);
                mapped.push(SearchResult {
                    title: v.title,
                    author: Some(v.channel.name),
                    video_id: Some(v.id),
                    playlist_id: None,
                    author_id: None,
                    author_icon: None,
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
                    author_icon: None,
                    subscribers: None,
                    duration: None,
                    views: None,
                });
            }
            YtSearchResult::Channel(c) => {
                let idx = mapped.len();
                // rusty-ytdl rarely returns subscriber counts; enrich below.
                let subs_from_search = (c.subscribers > 0).then_some(c.subscribers);
                let icon = c
                    .icon
                    .iter()
                    .max_by_key(|icon| icon.width)
                    .map(|icon| normalize_url(&icon.url));
                channel_ids.push((idx, c.id.clone()));
                mapped.push(SearchResult {
                    title: c.name.clone(),
                    author: Some(c.name),
                    video_id: None,
                    playlist_id: None,
                    author_id: Some(c.id),
                    author_icon: icon,
                    subscribers: subs_from_search,
                    duration: None,
                    views: None,
                });
            }
        }
    }

    // rusty-ytdl almost never fills this in, so scrape channel pages in parallel.
    if !channel_ids.is_empty() {
        let client = http_client();
        let enriched: Vec<(usize, Option<u64>)> =
            futures::future::join_all(channel_ids.iter().map(|(idx, id)| {
                let id = id.clone();
                async move { (*idx, fetch_subscriber_count(client, &id).await) }
            }))
            .await;
        for (idx, subs) in enriched {
            if let Some(s) = subs {
                mapped[idx].subscribers = Some(s);
            }
        }
    }

    Ok(mapped)
}

async fn search_newpipe(query: &str, search_type: &SearchType) -> Result<Vec<SearchResult>> {
    let item_type = match search_type {
        SearchType::Videos | SearchType::Music => ItemType::Video,
        SearchType::Playlists => ItemType::Playlist,
        SearchType::Accounts => ItemType::Channel,
    };
    let query = if matches!(search_type, SearchType::Music) {
        format!("{query} music")
    } else {
        query.to_owned()
    };

    let filter = SearchFilter::new().item_type(item_type);
    let result = rustypipe()?
        .query()
        .search_filter::<YouTubeItem, _>(&query, &filter)
        .await
        .map_err(|err| anyhow!("NewPipe search failed: {err}"))?;

    Ok(result
        .items
        .items
        .into_iter()
        .take(15)
        .map(map_newpipe_item)
        .collect())
}

fn map_newpipe_item(item: YouTubeItem) -> SearchResult {
    match item {
        YouTubeItem::Video(video) => {
            let channel = video.channel;
            SearchResult {
                title: video.name,
                author: channel.as_ref().map(|ch| ch.name.clone()),
                video_id: Some(video.id),
                playlist_id: None,
                author_id: channel.as_ref().map(|ch| ch.id.clone()),
                author_icon: channel.as_ref().and_then(|ch| best_thumbnail(&ch.avatar)),
                subscribers: channel.as_ref().and_then(|ch| ch.subscriber_count),
                duration: video.duration.map(|secs| format_duration(secs.into())),
                views: video.view_count,
            }
        }
        YouTubeItem::Playlist(playlist) => {
            let channel = playlist.channel;
            SearchResult {
                title: playlist.name,
                author: channel.as_ref().map(|ch| ch.name.clone()),
                video_id: None,
                playlist_id: Some(playlist.id),
                author_id: channel.as_ref().map(|ch| ch.id.clone()),
                author_icon: channel.as_ref().and_then(|ch| best_thumbnail(&ch.avatar)),
                subscribers: channel.as_ref().and_then(|ch| ch.subscriber_count),
                duration: None,
                views: None,
            }
        }
        YouTubeItem::Channel(channel) => SearchResult {
            title: channel.name.clone(),
            author: Some(channel.name),
            video_id: None,
            playlist_id: None,
            author_id: Some(channel.id),
            author_icon: best_thumbnail(&channel.avatar),
            subscribers: channel.subscriber_count,
            duration: None,
            views: None,
        },
    }
}

async fn search_ytdlp(query: &str, search_type: &SearchType) -> Result<Vec<SearchResult>> {
    // yt-dlp only searches videos, so other categories keep the old backend
    if matches!(search_type, SearchType::Playlists | SearchType::Accounts) {
        return search_rusty_ytdl(query, search_type).await;
    }

    let query = if matches!(search_type, SearchType::Music) {
        format!("{query} music")
    } else {
        query.to_owned()
    };

    let mut args = vec![
        "--flat-playlist".to_string(),
        "--dump-json".to_string(),
        format!("ytsearch15:{query}"),
    ];
    push_cookie_args(&mut args);

    let mut command = Command::new(crate::tools::yt_dlp());
    command
        .args(&args)
        .stdin(Stdio::null())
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
            "yt-dlp could not search.\n{}",
            if detail.is_empty() {
                "Check that yt-dlp is up to date (`yt-dlp -U`).".to_string()
            } else {
                detail
            }
        );
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    Ok(raw
        .lines()
        .filter_map(parse_ytdlp_search_line)
        .take(15)
        .collect())
}

fn parse_ytdlp_search_line(line: &str) -> Option<SearchResult> {
    let value: Value = serde_json::from_str(line).ok()?;
    let id = value.get("id")?.as_str()?.to_owned();
    let title = value.get("title")?.as_str()?.to_owned();
    let author = value
        .get("channel")
        .and_then(Value::as_str)
        .or_else(|| value.get("uploader").and_then(Value::as_str))
        .map(str::to_owned);
    let duration = value
        .get("duration")
        .and_then(Value::as_f64)
        .map(|secs| format_duration(secs.max(0.0) as u64));

    Some(SearchResult {
        title,
        author,
        video_id: Some(id),
        playlist_id: None,
        author_id: value
            .get("channel_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        author_icon: None,
        subscribers: None,
        duration,
        views: value.get("view_count").and_then(Value::as_u64),
    })
}

fn format_duration(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn best_thumbnail(thumbs: &[Thumbnail]) -> Option<String> {
    thumbs
        .iter()
        .max_by_key(|thumb| thumb.width)
        .map(|thumb| normalize_url(&thumb.url))
}

pub(crate) fn rustypipe() -> Result<&'static RustyPipe> {
    static CLIENT: OnceLock<Result<RustyPipe, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let dir = rustypipe_dir();
            std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
            RustyPipe::builder()
                .storage_dir(dir)
                .build()
                .map_err(|err| format!("Could not start the NewPipe engine: {err}"))
        })
        .as_ref()
        .map_err(|err| anyhow!(err.clone()))
}

fn rustypipe_dir() -> PathBuf {
    let mut dir = dirs::cache_dir().unwrap_or_else(|| PathBuf::from("."));
    dir.push("RustTube");
    dir.push("rustypipe");
    dir
}

#[cfg(windows)]
fn no_window(command: &mut Command) -> &mut Command {
    command.creation_flags(0x0800_0000);
    command
}

#[cfg(not(windows))]
fn no_window(command: &mut Command) -> &mut Command {
    command
}

/// Scrapes a channel's about page for its subscriber count.
async fn fetch_subscriber_count(client: &reqwest::Client, channel_id: &str) -> Option<u64> {
    let url = format!("https://www.youtube.com/channel/{}/about", channel_id);
    let text = client.get(&url).send().await.ok()?.text().await.ok()?;
    parse_subscriber_count(&text)
}

fn parse_subscriber_count(html: &str) -> Option<u64> {
    // "subscriberCountText":{"simpleText":"1.23M subscribers"}
    let marker = "\"subscriberCountText\":{\"simpleText\":\"";
    if let Some(pos) = html.find(marker) {
        let rest = &html[pos + marker.len()..];
        if let Some(end) = rest.find('"') {
            return parse_count_str(&rest[..end]);
        }
    }
    // "subscriberCountText":{"runs":[{"text":"1.23M"}
    let marker2 = "\"subscriberCountText\":{\"runs\":[{\"text\":\"";
    if let Some(pos) = html.find(marker2) {
        let rest = &html[pos + marker2.len()..];
        if let Some(end) = rest.find('"') {
            return parse_count_str(&rest[..end]);
        }
    }
    None
}

fn parse_count_str(s: &str) -> Option<u64> {
    // ignore the trailing word, like " subscribers"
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

// YouTube returns some image URLs protocol-relative (`//yt3...`), which reqwest
// cannot parse, so make them absolute.
fn normalize_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else if url.starts_with('/') {
        format!("https://www.youtube.com{url}")
    } else {
        url.to_owned()
    }
}

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

/// Shared client so requests reuse connections and TLS sessions.
pub(crate) fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Channel name and avatar resolved from a single page load.
pub struct ChannelInfo {
    pub name: Option<String>,
    pub avatar: Option<String>,
}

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
    let end = text[start..].find(close_tag)?;
    Some(text[start..start + end].trim())
}

#[inline]
fn parse_author(text: &str) -> Option<&str> {
    let author_start = text.find("<author>")?;
    extract_tag(&text[author_start..], "<name>", "</name>")
}

pub async fn channel_name(channel_id: &str) -> Option<String> {
    let url = format!(
        "https://www.youtube.com/feeds/videos.xml?channel_id={}",
        channel_id
    );
    let text = http_client()
        .get(&url)
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    parse_author(&text).map(str::to_owned)
}

/// Reads a channel's name and avatar from a single page load.
pub async fn channel_info(channel_id: &str) -> ChannelInfo {
    let mut info = ChannelInfo {
        name: None,
        avatar: None,
    };
    if let Some(html) = channel_page(channel_id).await {
        info.name = parse_channel_name(&html);
        info.avatar = parse_channel_avatar(&html).map(|url| normalize_url(&url));
    }
    // fall back to the RSS feed if the page had no usable name
    if info.name.is_none() {
        info.name = channel_name(channel_id).await;
    }
    info
}

// the SOCS=CAI cookie skips YouTube's consent page for first-time visitors
async fn channel_page(channel_id: &str) -> Option<String> {
    let url = format!("https://www.youtube.com/channel/{channel_id}");
    http_client()
        .get(&url)
        .header("Cookie", "SOCS=CAI")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()
}

fn parse_channel_name(html: &str) -> Option<String> {
    let marker = "\"channelMetadataRenderer\":{\"title\":\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn parse_channel_avatar(html: &str) -> Option<String> {
    let start = html.find("\"channelMetadataRenderer\":{")?;
    let section = &html[start..];
    let marker = "\"avatar\":{\"thumbnails\":[{\"url\":\"";
    let pos = section.find(marker)?;
    let rest = &section[pos + marker.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Resolves a channel name or ID to a UC... channel ID.
pub async fn resolve_channel_id(name_or_id: &str) -> Option<String> {
    if name_or_id.starts_with("UC") && name_or_id.len() > 20 {
        return Some(name_or_id.to_owned());
    }
    let yt = YouTube::new().ok()?;
    let options = SearchOptions {
        limit: 1,
        search_type: YtSearchType::Channel,
        safe_search: false,
    };
    let results = yt.search(name_or_id, Some(&options)).await.ok()?;
    for res in results {
        if let YtSearchResult::Channel(c) = res {
            return Some(c.id);
        }
    }
    None
}

pub async fn feed(channel_ids: &[String]) -> Result<Vec<ChannelVideo>> {
    let client = http_client();

    let texts: Vec<_> = futures::future::join_all(channel_ids.iter().map(|id| {
        let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={}", id);
        async move { client.get(&url).send().await?.text().await }
    }))
    .await;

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
                _ => {
                    remaining = &remaining[entry_end..];
                    continue;
                }
            };

            let title = extract_tag(entry, "<title>", "</title>")
                .unwrap_or("Unknown")
                .to_owned();
            let published = extract_tag(entry, "<published>", "</published>")
                .unwrap_or("")
                .to_owned();

            all_videos.push(ChannelVideo {
                title,
                author: author.to_owned(),
                video_id,
                published,
            });
            remaining = &remaining[entry_end..];
        }
    }

    all_videos.sort_unstable_by(|a, b| b.published.cmp(&a.published));
    Ok(all_videos)
}
