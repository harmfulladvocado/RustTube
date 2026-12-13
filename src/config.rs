use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub fn ffmpeg_available() -> bool {
    crate::tools::ffmpeg_available()
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PlayerKind {
    #[default]
    Mpv,
    Vlc,
}

impl PlayerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mpv => "MPV",
            Self::Vlc => "VLC",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FetchEngine {
    #[default]
    RustyYtdl,
    #[serde(rename = "newpipe")]
    NewPipe,
    YtDlp,
}

impl FetchEngine {
    pub const ALL: [FetchEngine; 3] = [
        FetchEngine::RustyYtdl,
        FetchEngine::NewPipe,
        FetchEngine::YtDlp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::RustyYtdl => "rusty-ytdl",
            Self::NewPipe => "NewPipe",
            Self::YtDlp => "yt-dlp",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SidebarItem {
    Search,
    Feed,
    Subscriptions,
}

impl SidebarItem {
    pub const ALL: [SidebarItem; 3] = [
        SidebarItem::Search,
        SidebarItem::Feed,
        SidebarItem::Subscriptions,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::Feed => "Feed",
            Self::Subscriptions => "Subscriptions",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Search => "\u{2315}",
            Self::Feed => "\u{25a4}",
            Self::Subscriptions => "\u{2605}",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct SidebarLabels {
    pub search: String,
    pub feed: String,
    pub subscriptions: String,
    pub settings: String,
}

impl SidebarLabels {
    pub fn get(&self, item: SidebarItem) -> &str {
        let value = match item {
            SidebarItem::Search => &self.search,
            SidebarItem::Feed => &self.feed,
            SidebarItem::Subscriptions => &self.subscriptions,
        };
        if value.trim().is_empty() {
            item.label()
        } else {
            value
        }
    }

    pub fn settings_label(&self) -> &str {
        if self.settings.trim().is_empty() {
            "Settings"
        } else {
            &self.settings
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct SidebarConfig {
    pub width: f32,
    pub items: Vec<SidebarItem>,
    pub show_header: bool,
    pub show_labels: bool,
    pub title: String,
    pub subtitle: String,
    pub labels: SidebarLabels,
}

impl Default for SidebarConfig {
    fn default() -> Self {
        Self {
            width: 220.0,
            items: SidebarItem::ALL.to_vec(),
            show_header: true,
            show_labels: true,
            title: "RustTube".to_string(),
            subtitle: "Desktop".to_string(),
            labels: SidebarLabels::default(),
        }
    }
}

impl SidebarConfig {
    pub fn width(&self) -> f32 {
        self.width.clamp(170.0, 320.0)
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct SubtitleConfig {
    /// Subtitle font size in pixels.
    pub size: f32,
    /// Font family used for subtitles.
    pub font: String,
    /// Draw a dark background behind subtitles.
    pub background: bool,
}

impl Default for SubtitleConfig {
    fn default() -> Self {
        Self {
            size: 24.0,
            font: "Segoe UI".to_string(),
            background: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Config {
    pub subscriptions: Vec<String>,
    /// Maximum video height in pixels (e.g. 1080, 720, 480).
    pub quality: Option<u32>,
    /// Show video info (title, channel, views, likes, description) before playing.
    #[serde(default = "default_true")]
    pub show_info: bool,
    /// How many description lines to show when show_info is true (0 = full).
    #[serde(default = "default_desc_lines")]
    pub desc_lines: usize,
    /// Load non-selected search categories in the background.
    #[serde(default = "default_true")]
    pub lazy_categories: bool,
    /// Use MPV or VLC instead of the built-in player.
    #[serde(default)]
    pub use_external_player: bool,
    /// Which external player to prefer when external playback is on.
    #[serde(default)]
    pub external_player: PlayerKind,
    /// Where search results and stream links come from.
    #[serde(default)]
    pub fetch_engine: FetchEngine,
    /// Built-in player volume from 0.0 to 1.0.
    #[serde(default = "default_volume")]
    pub volume: f32,
    /// Desktop sidebar layout and labels.
    #[serde(default)]
    pub sidebar: SidebarConfig,
    /// Desktop subtitle appearance.
    #[serde(default)]
    pub subtitles: SubtitleConfig,
    /// Desktop app color palette.
    #[serde(default)]
    pub theme: crate::gui::theme::Theme,
}

fn default_true() -> bool {
    true
}
fn default_desc_lines() -> usize {
    3
}
fn default_volume() -> f32 {
    0.8
}

impl Default for Config {
    fn default() -> Self {
        Self {
            subscriptions: Vec::new(),
            quality: Some(1080),
            show_info: true,
            desc_lines: 3,
            lazy_categories: true,
            use_external_player: false,
            external_player: PlayerKind::Mpv,
            fetch_engine: FetchEngine::RustyYtdl,
            volume: default_volume(),
            sidebar: SidebarConfig::default(),
            subtitles: SubtitleConfig::default(),
            theme: crate::gui::theme::Theme::default(),
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        path.push("RustTube");
        fs::create_dir_all(&path)?;
        path.push("config.json");
        Ok(path)
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if path.exists() {
            let content = fs::read_to_string(path)?;
            let config: Self = serde_json::from_str(&content).unwrap_or_default();
            let mut config = config;
            if config.theme.bg == 0x17181b && config.theme.accent == 0xef5350 {
                config.theme = crate::gui::theme::Theme::default();
            }
            Ok(config)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        let content = serde_json::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }

    pub fn quality(&self) -> u32 {
        self.quality.unwrap_or(1080)
    }
}
