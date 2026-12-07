use std::path::Path;

use serde::Serialize;

use crate::ini;
use crate::layout::Layout;

pub const TEMPLATE: &str = include_str!("../assets/options.ini");
pub const GAME_EXE: &str = "game_scarlett_master.exe";
pub const ADD_ONS: [(&str, &str); 2] = [("ultimate", "9PN4LLBR8RCH"), ("vicecity", "9PLVSSH8849X")];
pub const KEYS: [&str; 3] = ["game_dir", "owned", "stream_budget"];
pub const MOVED_TO_SETTINGS: [&str; 2] = ["resolution", "frame_rate"];

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct LaunchOptions {
    pub game_dir: String,
    pub game_dir_from: &'static str,
    pub owned: String,
    pub stream_budget: String,
    pub file_exists: bool,
    pub problems: Vec<String>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        LaunchOptions {
            game_dir: String::new(),
            game_dir_from: "",
            owned: "none".into(),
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
            options.problems.push(format!("options.ini: not an option: {stripped}"));
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "game_dir" => {
                options.game_dir = value.trim_matches('"').to_owned();
                options.game_dir_from = "options.ini";
            }
            "owned" => options.owned = value.to_ascii_lowercase(),
            "resolution" | "frame_rate" => {}
            "stream_budget" => options.stream_budget = value.to_ascii_lowercase(),
            _ => options.problems.push(format!("options.ini: not an option: {stripped}")),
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
        ("owned", &options.owned),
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
                return Err("The game folder must not contain a ;.".into());
            }
            check_game_dir(dir)?;
            Ok(dir.to_owned())
        }
        "stream_budget" if lower == "default" || is_megabytes(&lower) => Ok(lower),
        "stream_budget" => Err(format!("stream_budget is default or a number in MB (about 2000), not {value}")),
        "owned" => owned_ids(&lower).map(|_| tidy_owned(&lower)),
        _ => Err(format!("not an option: {key}")),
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
            return Err(format!("owned is none or a list of ultimate, vicecity and store ids, not {part}"));
        }
    }
    Ok(ids)
}

pub fn check_game_dir(dir: &str) -> Result<(), String> {
    if dir.trim().is_empty() {
        return Err("Choose the game folder (the one with game_scarlett_master.exe).".into());
    }
    let path = Path::new(dir);
    if !path.is_dir() {
        return Err(format!("The folder {dir} does not exist."));
    }
    if !path.join(GAME_EXE).is_file() {
        return Err(format!("There is no {GAME_EXE} in {dir}."));
    }
    Ok(())
}

pub fn write(layout: &Layout, key: &str, value: &str) -> Result<String, String> {
    if !KEYS.contains(&key) {
        return Err(format!("not an option: {key}"));
    }
    let value = normalize(key, value)?;
    let path = layout.options_ini();
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| "options.ini is not saved as UTF-8; please edit it by hand.".to_string())?,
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

pub fn move_to_settings(layout: &Layout) -> Vec<String> {
    let mut said = Vec::new();
    let path = layout.options_ini();
    let Ok(bytes) = std::fs::read(&path) else { return said };
    let Ok(text) = String::from_utf8(bytes) else { return said };
    let settings = layout.game_settings_ini();
    let current = crate::game_settings::load(&settings);
    if !current.exists {
        return said;
    }
    let value_in_settings = |key: &str| {
        current
            .sections
            .iter()
            .filter(|s| s.name.eq_ignore_ascii_case("picture"))
            .flat_map(|s| s.settings.iter())
            .find(|s| s.key.eq_ignore_ascii_case(key))
            .map(|s| s.value.clone())
    };
    let lines = ini::lines(&text);
    let mut drop = vec![false; lines.len()];
    for (i, line) in lines.iter().enumerate() {
        let Some(found) = ini::key_line(line.content) else { continue };
        let key = found.key.to_ascii_lowercase();
        if !MOVED_TO_SETTINGS.contains(&key.as_str()) {
            continue;
        }
        let value = found.value.trim().to_ascii_lowercase();
        if value != "default" && !value.is_empty() && value_in_settings(&key).as_deref() == Some("default") {
            match crate::game_settings::set(&settings, "picture", &key, &value) {
                Ok(()) => said.push(format!("options.ini: {key} = {value} moved to settings.ini")),
                Err(reason) => said.push(format!("options.ini: {key} = {value} not moved to settings.ini: {reason}")),
            }
        } else {
            said.push(format!("options.ini: {key} = {value} dropped; settings.ini decides"));
        }
        drop[i] = true;
        let mut j = i;
        while j > 0 && ini::is_comment(lines[j - 1].content) {
            j -= 1;
            drop[j] = true;
        }
        if j > 0 && ini::is_blank(lines[j - 1].content) {
            drop[j - 1] = true;
        }
    }
    if !drop.contains(&true) {
        return said;
    }
    let kept: String = lines.iter().zip(&drop).filter(|(_, gone)| !**gone).map(|(line, _)| format!("{}{}", line.content, line.ending)).collect();
    if let Err(e) = std::fs::write(&path, kept) {
        said.push(format!("options.ini: {e}"));
    }
    said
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
        assert_eq!(options.owned, "ultimate");
        assert_eq!(options.stream_budget, "default");
        assert!(options.problems.is_empty());
        assert_eq!(parse("speed = 1\r\nnothing\r\n").problems.len(), 2);
    }

    #[test]
    fn values_are_checked() {
        assert!(normalize("frame_rate", "60").is_err());
        assert!(normalize("resolution", "2560x1440").is_err());
        assert_eq!(normalize("stream_budget", "2000").unwrap(), "2000");
        assert!(normalize("stream_budget", "0200").is_err());
        assert!(normalize("stream_budget", "12345678").is_err());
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
        write(&layout, "stream_budget", "2000").unwrap();
        let after = std::fs::read_to_string(layout.options_ini()).unwrap();
        assert_eq!(after, TEMPLATE.replace("stream_budget = default", "stream_budget = 2000"));
        assert!(write(&layout, "frame_rate", "40").is_err());
        assert_eq!(read(&layout).stream_budget, "2000");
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

    #[test]
    fn resolution_and_frame_rate_move_to_settings_ini() {
        let dir = std::env::temp_dir().join(format!("pinguu-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let layout = Layout::new(&dir);
        let old = "; Folder.\r\ngame_dir = E:\\G\r\n\r\n; Size.\r\n; More.\r\nresolution = 2560x1440\r\n\r\n; Cap.\r\nframe_rate = 60\r\n\r\n; Owned.\r\nowned = none\r\n";
        std::fs::write(layout.options_ini(), old).unwrap();
        assert!(move_to_settings(&layout).is_empty());
        assert_eq!(std::fs::read_to_string(layout.options_ini()).unwrap(), old);
        let ini = "[picture]\r\n\r\n; Resolution. Size.\r\n; Values: default, 3840x2160, 2560x1440. At start.\r\nresolution = default\r\n\r\n; Frame-rate cap. Cap.\r\n; Values: default, 30, 40, 60, unlimited. At once.\r\nframe_rate = unlimited\r\n";
        std::fs::create_dir_all(layout.game_settings_ini().parent().unwrap()).unwrap();
        std::fs::write(layout.game_settings_ini(), ini).unwrap();
        assert_eq!(move_to_settings(&layout).len(), 2);
        assert_eq!(std::fs::read_to_string(layout.options_ini()).unwrap(), "; Folder.\r\ngame_dir = E:\\G\r\n\r\n; Owned.\r\nowned = none\r\n");
        let settings = std::fs::read_to_string(layout.game_settings_ini()).unwrap();
        assert!(settings.contains("resolution = 2560x1440") && settings.contains("frame_rate = unlimited"));
        assert!(move_to_settings(&layout).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
