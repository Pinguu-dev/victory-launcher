use std::path::Path;

use serde::Serialize;

use crate::ini;
use crate::layout::Layout;

pub const TEMPLATE: &str = include_str!("../assets/options.ini");
pub const GAME_EXE: &str = "game_scarlett_master.exe";
pub const RESOLUTIONS: [&str; 7] = ["3840x2160", "5120x1440", "3440x1440", "2560x1440", "1920x1080", "1664x936", "1280x720"];
pub const FRAME_RATES: [&str; 3] = ["30", "40", "60"];
pub const ADD_ONS: [(&str, &str); 2] = [("ultimate", "9PN4LLBR8RCH"), ("vicecity", "9PLVSSH8849X")];
pub const KEYS: [&str; 5] = ["game_dir", "resolution", "owned", "frame_rate", "stream_budget"];

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct LaunchOptions {
    pub game_dir: String,
    pub game_dir_from: &'static str,
    pub resolution: String,
    pub owned: String,
    pub frame_rate: String,
    pub stream_budget: String,
    pub file_exists: bool,
    pub problems: Vec<String>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        LaunchOptions {
            game_dir: String::new(),
            game_dir_from: "",
            resolution: "default".into(),
            owned: "none".into(),
            frame_rate: "60".into(),
            stream_budget: "default".into(),
            file_exists: false,
            problems: Vec::new(),
        }
    }
}

pub fn parse(text: &str) -> LaunchOptions {
    let mut options = LaunchOptions { file_exists: true, ..LaunchOptions::default() };
    for line in ini::lines(text) {
        let stripped = line.content.split(';').next().unwrap_or_default().trim_start_matches('\u{feff}').trim();
        if stripped.is_empty() {
            continue;
        }
        let Some((key, value)) = stripped.split_once('=') else {
            options.problems.push(format!("options.ini: keine Option: {stripped}"));
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "game_dir" => {
                options.game_dir = value.trim_matches('"').to_owned();
                options.game_dir_from = "options.ini";
            }
            "resolution" => options.resolution = value.to_ascii_lowercase(),
            "owned" => options.owned = value.to_ascii_lowercase(),
            "frame_rate" => options.frame_rate = value.to_ascii_lowercase(),
            "stream_budget" => options.stream_budget = value.to_ascii_lowercase(),
            _ => options.problems.push(format!("options.ini: keine Option: {stripped}")),
        }
    }
    options
}

pub fn read(layout: &Layout) -> LaunchOptions {
    let mut options = match std::fs::read(layout.options_ini()) {
        Ok(bytes) => parse(&String::from_utf8_lossy(&bytes)),
        Err(_) => LaunchOptions::default(),
    };
    if options.game_dir.is_empty() {
        options.game_dir_from = "";
        let old = std::fs::read_to_string(layout.game_dir_txt()).unwrap_or_default();
        let first = old.lines().next().unwrap_or_default().trim_start_matches('\u{feff}').trim();
        if !first.is_empty() {
            options.game_dir = first.to_owned();
            options.game_dir_from = "game-dir.txt";
        }
    }
    for (key, value) in [
        ("resolution", &options.resolution),
        ("owned", &options.owned),
        ("frame_rate", &options.frame_rate),
        ("stream_budget", &options.stream_budget),
    ] {
        if let Err(reason) = normalize(key, value) {
            options.problems.push(reason);
        }
    }
    options
}

pub fn normalize(key: &str, value: &str) -> Result<String, String> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    match key {
        "game_dir" => {
            let dir = value.trim_matches('"');
            if value.contains(['\r', '\n', ';']) {
                return Err("Der Spielordner darf kein ; enthalten.".into());
            }
            check_game_dir(dir)?;
            Ok(dir.to_owned())
        }
        "resolution" if lower == "default" || RESOLUTIONS.contains(&lower.as_str()) => Ok(lower),
        "resolution" => Err(format!("resolution ist eine von {} oder default, nicht {value}", RESOLUTIONS.join(", "))),
        "frame_rate" if FRAME_RATES.contains(&lower.as_str()) => Ok(lower),
        "frame_rate" => Err(format!("frame_rate ist 30, 40 oder 60, nicht {value}")),
        "stream_budget" if lower == "default" || is_megabytes(&lower) => Ok(lower),
        "stream_budget" => Err(format!("stream_budget ist default oder eine Zahl in MB (etwa 2000), nicht {value}")),
        "owned" => owned_ids(&lower).map(|_| tidy_owned(&lower)),
        _ => Err(format!("keine Option: {key}")),
    }
}

fn is_megabytes(value: &str) -> bool {
    (1..=7).contains(&value.len()) && !value.starts_with('0') && value.bytes().all(|b| b.is_ascii_digit())
}

fn tidy_owned(value: &str) -> String {
    let parts: Vec<&str> = value.split(',').map(str::trim).filter(|p| !p.is_empty() && *p != "none").collect();
    if parts.is_empty() { "none".into() } else { parts.join(", ") }
}

pub fn owned_ids(value: &str) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for part in value.split(',').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty() && p != "none") {
        if let Some((_, id)) = ADD_ONS.iter().find(|(name, _)| *name == part) {
            ids.push((*id).to_owned());
        } else if part.len() == 12 && part.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase()) {
            ids.push(part.to_ascii_uppercase());
        } else {
            return Err(format!("owned ist none oder eine Liste aus ultimate, vicecity und Store-IDs, nicht {part}"));
        }
    }
    Ok(ids)
}

pub fn check_game_dir(dir: &str) -> Result<(), String> {
    if dir.trim().is_empty() {
        return Err("Wähle den Ordner des Spiels (den mit game_scarlett_master.exe).".into());
    }
    let path = Path::new(dir);
    if !path.is_dir() {
        return Err(format!("Den Ordner {dir} gibt es nicht."));
    }
    if !path.join(GAME_EXE).is_file() {
        return Err(format!("In {dir} liegt keine {GAME_EXE}."));
    }
    Ok(())
}

pub fn write(layout: &Layout, key: &str, value: &str) -> Result<String, String> {
    if !KEYS.contains(&key) {
        return Err(format!("keine Option: {key}"));
    }
    let value = normalize(key, value)?;
    let path = layout.options_ini();
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| "options.ini ist nicht in UTF-8 gespeichert; bitte von Hand ändern.".to_string())?,
        Err(_) => TEMPLATE.to_owned(),
    };
    let next = ini::set_value(&text, None, key, &value).unwrap_or_else(|| {
        let ending = ini::line_ending(&text);
        let mut out = text.clone();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(ending);
        }
        out.push_str(&format!("{ending}{key} = {value}{ending}"));
        out
    });
    std::fs::write(&path, next).map_err(|e| format!("options.ini: {e}"))?;
    Ok(value)
}

pub fn launch_problem(options: &LaunchOptions) -> Option<String> {
    if let Some(first) = options.problems.first() {
        return Some(first.clone());
    }
    check_game_dir(&options.game_dir).err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_like_launch_ps1() {
        let options = parse("; c\r\ngame_dir = \"E:\\Game\" ; note\r\nRESOLUTION = 2560X1440\r\nowned = Ultimate\r\nframe_rate = 40\r\n");
        assert_eq!(options.game_dir, "E:\\Game");
        assert_eq!(options.resolution, "2560x1440");
        assert_eq!(options.owned, "ultimate");
        assert_eq!(options.frame_rate, "40");
        assert_eq!(options.stream_budget, "default");
        assert!(options.problems.is_empty());
        assert_eq!(parse("speed = 1\r\nnothing\r\n").problems.len(), 2);
    }

    #[test]
    fn values_are_checked() {
        assert_eq!(normalize("frame_rate", "60").unwrap(), "60");
        assert!(normalize("frame_rate", "50").is_err());
        assert_eq!(normalize("stream_budget", "2000").unwrap(), "2000");
        assert!(normalize("stream_budget", "0200").is_err());
        assert!(normalize("stream_budget", "12345678").is_err());
        assert_eq!(normalize("resolution", "Default").unwrap(), "default");
        assert!(normalize("resolution", "800x600").is_err());
        assert_eq!(normalize("owned", "vicecity, none, abcdefghijk1").unwrap(), "vicecity, abcdefghijk1");
        assert_eq!(normalize("owned", "none").unwrap(), "none");
        assert!(normalize("owned", "everything").is_err());
    }

    #[test]
    fn owned_maps_store_ids() {
        assert_eq!(owned_ids("ultimate, vicecity").unwrap(), ["9PN4LLBR8RCH", "9PLVSSH8849X"]);
        assert_eq!(owned_ids("abcdefghijk1").unwrap(), ["ABCDEFGHIJK1"]);
        assert!(owned_ids("none").unwrap().is_empty());
    }

    #[test]
    fn write_round_trip_keeps_comments() {
        let dir = std::env::temp_dir().join(format!("pinguu-options-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let layout = Layout::new(&dir);
        write(&layout, "frame_rate", "40").unwrap();
        let after = std::fs::read_to_string(layout.options_ini()).unwrap();
        assert_eq!(after, TEMPLATE.replace("frame_rate = 60", "frame_rate = 40"));
        write(&layout, "stream_budget", "2000").unwrap();
        write(&layout, "resolution", "1920x1080").unwrap();
        let options = read(&layout);
        assert_eq!((options.frame_rate.as_str(), options.stream_budget.as_str()), ("40", "2000"));
        assert_eq!(options.resolution, "1920x1080");
        let text = std::fs::read_to_string(layout.options_ini()).unwrap();
        let comments = |t: &str| t.lines().filter(|l| l.starts_with(';')).map(String::from).collect::<Vec<_>>();
        assert_eq!(comments(&text), comments(TEMPLATE));
        std::fs::write(layout.options_ini(), "\u{feff}; mine\r\nframe_rate=30\r\n").unwrap();
        write(&layout, "owned", "ultimate").unwrap();
        assert_eq!(std::fs::read_to_string(layout.options_ini()).unwrap(), "\u{feff}; mine\r\nframe_rate=30\r\n\r\nowned = ultimate\r\n");
        std::fs::write(layout.game_dir_txt(), "E:\\Old\r\n").unwrap();
        assert_eq!(read(&layout).game_dir_from, "game-dir.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
