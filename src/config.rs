use std::fs;
use std::path::PathBuf;
use serde::{Serialize, Deserialize};
use anyhow::Result;

#[derive(Serialize, Deserialize, Default)]
pub struct Config {
    pub subscriptions: Vec<String>,
}

impl Config {
    fn path() -> Result<PathBuf> {
        let mut path = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        path.push("RustTube");
        fs::create_dir_all(&path)?;
        path.push("subscriptions.json");
        Ok(path)
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if path.exists() {
            let content = fs::read_to_string(path)?;
            let config = serde_json::from_str(&content).unwrap_or_default();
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

    pub fn add_subscription(&mut self, channel_id: String) -> Result<()> {
        if !self.subscriptions.contains(&channel_id) {
            self.subscriptions.push(channel_id);
            self.save()?;
        }
        Ok(())
    }

    pub fn remove_subscription(&mut self, channel_id: &str) -> Result<()> {
        self.subscriptions.retain(|id| id != channel_id);
        self.save()?;
        Ok(())
    }
}
