use std::path::Path;

use serde::Serialize;

use crate::ini;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Setting {
    pub key: String,
    pub value: String,
    pub title: String,
    pub about: String,
    pub values: Vec<String>,
    pub effect: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub name: String,
    pub about: String,
    pub settings: Vec<Setting>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct GameSettings {
    pub path: String,
    pub exists: bool,
    pub header: String,
    pub sections: Vec<Section>,
    pub error: String,
}

pub fn load(path: &Path) -> GameSettings {
    let mut settings = GameSettings { path: path.to_string_lossy().into_owned(), ..GameSettings::default() };
    match std::fs::read(path) {
        Ok(bytes) => {
            settings.exists = true;
            let (header, sections) = parse(&String::from_utf8_lossy(&bytes));
            settings.header = header;
            settings.sections = sections;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => settings.error = e.to_string(),
    }
    settings
}

pub fn parse(text: &str) -> (String, Vec<Section>) {
    let mut header = String::new();
    let mut sections = vec![Section::default()];
    let mut block: Vec<String> = Vec::new();
    let mut seen_content = false;
    for line in ini::lines(text) {
        if let Some(comment) = ini::comment_text(line.content) {
            block.push(comment.to_owned());
        } else if ini::is_blank(line.content) {
            if !seen_content && header.is_empty() && !block.is_empty() {
                header = join_paragraphs(&block);
            }
            block.clear();
        } else if let Some(name) = ini::section(line.content) {
            seen_content = true;
            sections.push(Section { name: name.to_owned(), about: join_paragraphs(&block), settings: Vec::new() });
            block.clear();
        } else if let Some(parsed) = ini::key_line(line.content) {
            seen_content = true;
            let mut setting = describe(&block);
            setting.key = parsed.key.to_owned();
            setting.value = parsed.value.to_owned();
            if setting.key.eq_ignore_ascii_case("frame_rate") && !setting.values.is_empty() && !setting.values.iter().any(|v| v == "unlimited") {
                setting.values.push("unlimited".to_owned());
            }
            if setting.title.is_empty() {
                setting.title = parsed.key.to_owned();
            }
            if let Some(section) = sections.last_mut() {
                section.settings.push(setting);
            }
            block.clear();
        } else {
            block.clear();
        }
    }
    sections.retain(|s| !s.name.is_empty() || !s.settings.is_empty());
    (header, sections)
}

fn join_paragraphs(block: &[String]) -> String {
    let mut out = String::new();
    for line in block {
        if line.is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(line);
        }
    }
    out.trim().to_owned()
}

fn describe(block: &[String]) -> Setting {
    let mut setting = Setting::default();
    let mut rest = Vec::new();
    for line in block {
        if let Some(values) = line.strip_prefix("Values:") {
            let (list, effect) = split_sentence(values.trim());
            setting.values = expand_values(&list);
            setting.effect = effect;
        } else if setting.title.is_empty() && !line.is_empty() {
            let (title, about) = split_sentence(line);
            setting.title = title;
            if !about.is_empty() {
                rest.push(about);
            }
        } else {
            rest.push(line.clone());
        }
    }
    setting.about = join_paragraphs(&rest);
    setting
}

fn split_sentence(text: &str) -> (String, String) {
    match text.find(". ") {
        Some(at) => (text[..at].trim().to_owned(), text[at + 2..].trim().to_owned()),
        None => (text.trim().strip_suffix('.').unwrap_or(text.trim()).to_owned(), String::new()),
    }
}

fn expand_values(list: &str) -> Vec<String> {
    let mut values = Vec::new();
    for item in list.split(',').map(str::trim).filter(|v| !v.is_empty()) {
        let range = item.split_once(" to ").and_then(|(a, b)| Some((a.trim().parse::<i64>().ok()?, b.trim().parse::<i64>().ok()?)));
        match range {
            Some((low, high)) if low <= high && high - low <= 400 => values.extend((low..=high).map(|n| n.to_string())),
            _ => values.push(item.to_owned()),
        }
    }
    values
}

pub fn set(path: &Path, section: &str, key: &str, value: &str) -> Result<(), String> {
    if value.contains(['\r', '\n', ';']) || value.trim() != value || value.is_empty() {
        return Err(format!("Invalid value for {key}"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("settings.ini: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "settings.ini is not saved as UTF-8.".to_string())?;
    let (_, sections) = parse(&text);
    let setting = sections
        .iter()
        .filter(|s| s.name.eq_ignore_ascii_case(section))
        .flat_map(|s| s.settings.iter())
        .find(|s| s.key.eq_ignore_ascii_case(key))
        .ok_or_else(|| format!("{key} is not in [{section}]"))?;
    if !setting.values.is_empty() && !setting.values.iter().any(|v| v == value) && setting.value != value {
        return Err(format!("{value} is not an allowed value for {key}"));
    }
    let next = ini::set_value(&text, Some(section), key, value).ok_or_else(|| format!("{key} is not in [{section}]"))?;
    let temp = path.with_extension("ini.launcher-tmp");
    std::fs::write(&temp, &next).map_err(|e| format!("settings.ini: {e}"))?;
    if std::fs::rename(&temp, path).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&temp);
    std::fs::write(path, next).map_err(|e| format!("settings.ini: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "; The layer's settings.\r\n;\r\n; `default` leaves it.\r\n\r\n; Settings read in code.\r\n[picture]\r\n\r\n; Resolution. Output size the title renders at.\r\n; Values: default, 3840x2160, 1280x720. Takes effect at the next start. PINGUU_RESOLUTION wins over it.\r\nresolution = 2560x1440\r\n\r\n; Frame-rate cap. Frames a second.\r\n; Values: default, 30, 40, 60. Takes effect at once. PINGUU_FRAME_RATE wins over it.\r\nframe_rate = unlimited\r\n\r\n; Gamma. The picture's gamma.\r\n; Values: default, 0 to 3. Takes effect at once.\r\ngamma = default\r\nmouse_keyboard = on\r\n\r\n; Untested: quality levels:\r\n; low, high.\r\n[untested]\r\n\r\n; Texture distance, high mat.. Scale, high-detail materials.\r\n; Values: default, 0.0625, 0.125, 1. Takes effect at once.\r\ntex_lod_scale_mat_high = default\r\n\r\n; Sharpening strength (adv.). A second one.\r\n; Values: default, -0.5, 0, 1.\r\nsharpen_intensity = default\r\n";

    #[test]
    fn parse_builds_sections_from_comments() {
        let (header, sections) = parse(SAMPLE);
        assert_eq!(header, "The layer's settings.\n`default` leaves it.");
        assert_eq!(sections.len(), 2);
        let picture = &sections[0];
        assert_eq!((picture.name.as_str(), picture.about.as_str()), ("picture", "Settings read in code."));
        let resolution = &picture.settings[0];
        assert_eq!(resolution.title, "Resolution");
        assert_eq!(resolution.about, "Output size the title renders at.");
        assert_eq!(resolution.values, ["default", "3840x2160", "1280x720"]);
        assert_eq!(resolution.effect, "Takes effect at the next start. PINGUU_RESOLUTION wins over it.");
        assert_eq!(picture.settings[1].value, "unlimited");
        assert_eq!(picture.settings[2].values, ["default", "0", "1", "2", "3"]);
        let free = &picture.settings[3];
        assert_eq!((free.key.as_str(), free.title.as_str(), free.values.len()), ("mouse_keyboard", "mouse_keyboard", 0));
        let untested = &sections[1];
        assert_eq!(untested.about, "Untested: quality levels: low, high.");
        assert_eq!(untested.settings[0].title, "Texture distance, high mat.");
        assert_eq!(untested.settings[0].values, ["default", "0.0625", "0.125", "1"]);
        assert_eq!(untested.settings[1].title, "Sharpening strength (adv.)");
        assert_eq!(untested.settings[1].values, ["default", "-0.5", "0", "1"]);
        assert_eq!(untested.settings[1].effect, "");
    }

    #[test]
    fn set_changes_only_the_value() {
        let dir = std::env::temp_dir().join(format!("pinguu-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.ini");
        std::fs::write(&path, SAMPLE).unwrap();
        set(&path, "picture", "frame_rate", "40").unwrap();
        set(&path, "untested", "sharpen_intensity", "-0.5").unwrap();
        set(&path, "picture", "mouse_keyboard", "off").unwrap();
        let expected = SAMPLE
            .replace("frame_rate = unlimited", "frame_rate = 40")
            .replace("sharpen_intensity = default", "sharpen_intensity = -0.5")
            .replace("mouse_keyboard = on", "mouse_keyboard = off");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        assert!(set(&path, "picture", "frame_rate", "50").is_err());
        assert!(set(&path, "picture", "sharpen_intensity", "0").is_err());
        assert!(set(&path, "picture", "gamma", "1\r\nx = 2").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_the_real_file_when_present() {
        let real = Path::new(r"E:\PinguuPort\Launch\data\7952987A\settings.ini");
        let Ok(text) = std::fs::read_to_string(real) else { return };
        let (_, sections) = parse(&text);
        let all: Vec<&Setting> = sections.iter().flat_map(|s| s.settings.iter()).collect();
        assert!(all.len() > 50);
        let gamma = all.iter().find(|s| s.key == "gamma").unwrap();
        assert_eq!(gamma.values.len(), 32);
        assert!(all.iter().filter(|s| s.key != "mouse_keyboard").all(|s| !s.values.is_empty() && s.values[0] == "default"));
    }
}
