use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use anyhow::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub enabled: bool,
    pub selected_provider: String,
    pub watch_directories: Vec<String>,
    pub google_drive: GoogleDriveConfig,
    pub auto_upload: bool,
    pub copy_to_clipboard: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleDriveConfig {
    pub enabled: bool,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    pub refresh_token: Option<String>,
    pub folder_id: Option<String>,
}

impl Default for GoogleDriveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: None,
            folder_id: None,
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            selected_provider: "google_drive".to_string(),
            watch_directories: Self::get_default_watch_directories(),
            google_drive: GoogleDriveConfig {
                enabled: false,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: None,
                folder_id: None,
            },
            auto_upload: true,
            copy_to_clipboard: true,
        }
    }
}

impl AppConfig {
    pub fn get_default_watch_directories() -> Vec<String> {
        // Return empty by default - the watcher now uses OS-specific detection
        // Users can add custom directories if needed
        Vec::new()
    }
    
    pub fn ensure_default_directories(&mut self) {
        let defaults = Self::get_default_watch_directories();
        for default_dir in defaults {
            if !self.watch_directories.contains(&default_dir) {
                self.watch_directories.push(default_dir);
            }
        }
    }

    pub fn config_path() -> PathBuf {
        let config_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("clipdrive");
        
        fs::create_dir_all(&config_dir).ok();
        config_dir.join("config.json")
    }
    
    pub fn load() -> Result<Self> {
        let path = Self::config_path();
        if path.exists() {
            let mut config: AppConfig = serde_json::from_str(&fs::read_to_string(path)?)?;
            config.ensure_default_directories();
            Ok(config)
        } else {
            Ok(Self::default())
        }
    }
    
    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        let content = serde_json::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }
}

