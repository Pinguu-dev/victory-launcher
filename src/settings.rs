use std::path::PathBuf;

use serde_json::{Map, Value};

const HEADER: &str = "# Saved by the F1 menu; applied over the play settings at every start (an empty value: unset).";

pub fn path() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("VICTORY_HOME")
        .map(|home| home.join("victory-settings.txt"))
        .or_else(|| set("LOCALAPPDATA").map(|base| base.join("victory").join("victory-settings.txt")))
}

pub fn home() -> Option<PathBuf> {
    path().and_then(|p| p.parent().map(PathBuf::from))
}

fn valid(key: &str) -> bool {
    key.starts_with("VICTORY_") && key.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn parse(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .filter(|(k, _)| valid(k))
        .collect()
}

fn read_pairs() -> Vec<(String, String)> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn read() -> Value {
    let mut map = Map::new();
    for (k, v) in read_pairs() {
        map.insert(k, Value::String(v));
    }
    Value::Object(map)
}

pub fn exists() -> bool {
    path().is_some_and(|p| p.is_file())
}

pub fn set(key: &str, value: &str) -> Result<(), String> {
    if !valid(key) || value.contains(['\r', '\n']) {
        return Err(format!("Refused setting {key}"));
    }
    let path = path().ok_or("No folder for the settings file")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut kept = read_pairs();
    kept.retain(|(k, _)| k != key);
    kept.push((key.to_owned(), value.to_owned()));
    let mut text = format!("{HEADER}\r\n");
    for (k, v) in &kept {
        text.push_str(&format!("{k}={v}\r\n"));
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())
}

pub fn reset() -> Result<(), String> {
    match path() {
        Some(p) if p.is_file() => std::fs::remove_file(p).map_err(|e| e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_only_victory_switches() {
        let pairs = parse("# note\r\nVICTORY_MENU_DLSS=balanced\r\nOTHER=1\r\nVICTORY_X = \r\nvictory_low=1\r\n");
        assert_eq!(pairs, [("VICTORY_MENU_DLSS".into(), "balanced".into()), ("VICTORY_X".into(), String::new())]);
    }
}
