use std::fs;
use std::path::PathBuf;
use serde::{Serialize, Deserialize};
use anyhow::Result;

pub fn ffmpeg_available() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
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
}

fn default_true() -> bool { true }
fn default_desc_lines() -> usize { 3 }

impl Default for Config {
    fn default() -> Self {
        Self {
            subscriptions: Vec::new(),
            quality: Some(1080),
            show_info: true,
            desc_lines: 3,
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
            Ok(serde_json::from_str(&content).unwrap_or_default())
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

    pub fn add_subscription(&mut self, channel_id: String) -> Result<()> {
        if !self.subscriptions.contains(&channel_id) {
            self.subscriptions.push(channel_id);
            self.save()?;
        }
        Ok(())
    }

    pub fn remove_subscription(&mut self, channel_id: &str) -> Result<()> {
        let before = self.subscriptions.len();
        self.subscriptions.retain(|id| id != channel_id);
        if self.subscriptions.len() != before {
            self.save()?;
        }
        Ok(())
    }
}