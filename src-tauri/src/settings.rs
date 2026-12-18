use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub adblock: bool,
    pub hide_shorts: bool,
    pub sponsorblock: bool,
    pub dearrow: bool,
    pub return_dislike: bool,
    pub background_play: bool,
    pub pip_mode: bool,
    pub custom_filters: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            adblock: true,
            hide_shorts: false,
            sponsorblock: true,
            dearrow: true,
            return_dislike: false,
            background_play: true,
            pip_mode: true,
            custom_filters: String::new(),
        }
    }
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        fs::read_to_string(dir.join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(dir.join("settings.json"), json).map_err(|e| e.to_string())
    }
}
