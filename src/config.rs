//! 配置持久化：只在本地写一个 JSON，不做任何联网。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::crop::{AspectPreset, NormRect};
use crate::ffmpeg::AudioMode;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub out_dir: Option<PathBuf>,
    pub suffix: String,
    pub crf: u8,
    pub preset: String,
    pub audio: AudioMode,
    pub ext: String,
    pub overwrite: bool,
    pub recursive: bool,
    pub aspect: AspectPreset,
    pub crop: NormRect,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            out_dir: None,
            suffix: "_crop".into(),
            crf: 20,
            preset: "medium".into(),
            audio: AudioMode::Copy,
            ext: "mp4".into(),
            overwrite: false,
            recursive: true,
            aspect: AspectPreset::Free,
            crop: NormRect::full(),
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join(crate::APP_NAME).join("config.json"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library/Application Support")
                .join(crate::APP_NAME)
                .join("config.json")
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("videocrop").join("config.json"))
    }
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = config_path() else { return };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            std::fs::write(path, text).ok();
        }
    }
}
