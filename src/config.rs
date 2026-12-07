use serde::{Deserialize, Serialize};

use crate::layout::Layout;

pub fn default_update_url() -> String {
    crate::fetch::unmask(env!("PINGUU_UPDATE_URL_X")).unwrap_or_default()
}

fn is_default_url(url: &str) -> bool {
    url == default_update_url()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    #[serde(skip_serializing_if = "is_default_url")]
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
            update_url: default_update_url(),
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
        let text = std::fs::read_to_string(layout.launcher_json()).unwrap_or_default();
        let config: Config = serde_json::from_str(&text).unwrap_or_default();
        if text.contains("\"update_url\"") && is_default_url(&config.update_url) {
            let _ = config.save(layout);
        }
        config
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
        let _ = writeln!(file, "{} {}", crate::clock::rfc3339_now(), hide_urls(text));
    }
}

pub fn hide_urls(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            let at = word.find("https://").or_else(|| word.find("http://"));
            match at {
                Some(at) => {
                    let url = &word[at..];
                    let tail = &url[url.trim_end_matches([':', ')', ',', ';']).len()..];
                    format!("{}the update server{tail}", &word[..at])
                }
                None => word.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_urls() {
        assert_eq!(hide_urls("https://github.com/o/r/releases/latest/download/manifest.json: HTTP 404"), "the update server: HTTP 404");
        assert_eq!(hide_urls("no update source set"), "no update source set");
        assert_eq!(hide_urls("(https://api.github.com/x) failed"), "(the update server) failed");
    }

    #[test]
    fn default_url_stays_out_of_the_file() {
        assert!(default_update_url().starts_with("https://github.com/") && default_update_url().ends_with("/manifest.json"));
        let text = serde_json::to_string(&Config::default()).unwrap();
        assert!(!text.contains("update_url") && !text.contains("github"));
        let other = Config { update_url: "https://example.com/m.json".into(), ..Config::default() };
        assert!(serde_json::to_string(&other).unwrap().contains("example.com"));
        let read: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(read.update_url, default_update_url());
    }
}
