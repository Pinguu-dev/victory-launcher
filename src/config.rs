use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub game_dir: String,
    pub build: String,
    pub show_console: bool,
    pub small_caches: bool,
    pub extra_args: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            game_dir: default_dir(),
            build: "victory-pr.exe".into(),
            show_console: true,
            small_caches: false,
            extra_args: String::new(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let mut config: Config = file()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        if config.build.trim().is_empty() {
            config.build = "victory-pr.exe".into();
        }
        config
    }

    pub fn save(&self) {
        let Some(path) = file() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("VIctoryLauncher"))
}

pub fn log(text: &str) {
    use std::io::Write;
    let Some(dir) = data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("launcher.log")) {
        let _ = writeln!(file, "{text}");
    }
}

fn file() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("config.json"))
}

fn default_dir() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .filter(|dir| dir.join("game_scarlett_master.exe").is_file())
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default()
}
