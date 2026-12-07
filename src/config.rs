use serde::{Deserialize, Serialize};

use crate::layout::Layout;

pub const DEFAULT_UPDATE_URL: &str = "https://github.com/Pinguu-dev/victory-launcher/releases/latest/download/manifest.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub update_url: String,
    pub auto_update: bool,
    pub series_s: bool,
    pub intro: bool,
    pub preload_before_play: bool,
    pub preload_fingerprint: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            update_url: DEFAULT_UPDATE_URL.into(),
            auto_update: true,
            series_s: false,
            intro: false,
            preload_before_play: true,
            preload_fingerprint: String::new(),
        }
    }
}

impl Config {
    pub fn load(layout: &Layout) -> Config {
        std::fs::read_to_string(layout.launcher_json())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, layout: &Layout) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&layout.launcher_json(), text.as_bytes())
    }
}

pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = std::path::PathBuf::from(temp);
    std::fs::write(&temp, bytes).map_err(|e| format!("{}: {e}", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("{}: {e}", path.display())
    })
}

pub fn log(layout: &Layout, text: &str) {
    use std::io::Write;
    let dir = layout.logs();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("launcher.log")) {
        let _ = writeln!(file, "{} {text}", crate::clock::rfc3339_now());
    }
}
