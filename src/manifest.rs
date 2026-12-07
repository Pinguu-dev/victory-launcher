use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::hashing::is_sha256;

pub const SCHEMA: u32 = 1;
pub const MANIFEST_NAME: &str = "manifest.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub schema: u32,
    pub build: u64,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub notes: String,
    pub files: Vec<FileEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<LauncherEntry>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileMode {
    #[default]
    Replace,
    Seed,
}

impl FileMode {
    pub fn is_replace(&self) -> bool {
        *self == FileMode::Replace
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "FileMode::is_replace")]
    pub mode: FileMode,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LauncherEntry {
    pub version: String,
    pub size: u64,
    pub sha256: String,
    pub url: String,
}

pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("Manifest unlesbar: {e}"))?;
    validate(&manifest)?;
    Ok(manifest)
}

pub fn validate(manifest: &Manifest) -> Result<(), String> {
    if manifest.schema != SCHEMA {
        return Err(format!("Manifest-Schema {} wird von diesem Launcher nicht unterstützt", manifest.schema));
    }
    let mut seen = HashSet::new();
    for file in &manifest.files {
        check_path(&file.path, file.mode)?;
        if !is_sha256(&file.sha256) {
            return Err(format!("{}: sha256 ist kein Hex-Wert", file.path));
        }
        if file.url.trim().is_empty() {
            return Err(format!("{}: url fehlt", file.path));
        }
        if !seen.insert(file.path.to_ascii_lowercase()) {
            return Err(format!("{} steht zweimal im Manifest", file.path));
        }
    }
    if let Some(launcher) = &manifest.launcher
        && (!is_sha256(&launcher.sha256) || launcher.url.trim().is_empty())
    {
        return Err("launcher: sha256 oder url ungültig".into());
    }
    Ok(())
}

pub fn check_path(path: &str, mode: FileMode) -> Result<(), String> {
    let bad = path.is_empty()
        || path.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        || path.starts_with('/')
        || path.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.ends_with(['.', ' ']));
    if bad {
        return Err(format!("Pfad im Manifest nicht erlaubt: {path}"));
    }
    let allowed = match mode {
        FileMode::Replace => path.starts_with("bin/"),
        FileMode::Seed => path.starts_with("cache/"),
    };
    if !allowed {
        return Err(format!("Pfad im Manifest nicht erlaubt: {path}"));
    }
    Ok(())
}

pub fn is_remote(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub fn resolve_url(base: &str, url: &str) -> String {
    if is_remote(url) {
        return url.to_owned();
    }
    if !is_remote(base) {
        let base = base.strip_prefix("file:///").unwrap_or(base);
        let dir = match base.rfind(['/', '\\']) {
            Some(at) => &base[..at],
            None => ".",
        };
        return format!("{dir}\\{}", url.replace('/', "\\"));
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let path_start = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    let origin = &base[..path_start];
    let (url_path, suffix) = match url.find(['?', '#']) {
        Some(at) => (&url[..at], &url[at..]),
        None => (url, ""),
    };
    if url_path.starts_with("//") {
        return format!("{}{url}", &base[..scheme_end - 2]);
    }
    let joined = if url_path.starts_with('/') {
        url_path.to_owned()
    } else {
        let base_path = &base[path_start..];
        let dir = base_path.rfind('/').map_or("/", |at| &base_path[..=at]);
        format!("{dir}{url_path}")
    };
    let mut parts: Vec<&str> = Vec::new();
    let segments: Vec<&str> = joined.split('/').collect();
    for (index, segment) in segments.iter().enumerate() {
        match *segment {
            "." => {}
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            "" if index > 0 && index + 1 < segments.len() => {}
            other => parts.push(other),
        }
    }
    let ends_dir = matches!(segments.last(), Some(&"." | &".."));
    let mut path = parts.join("/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    if ends_dir && !path.ends_with('/') {
        path.push('/');
    }
    format!("{origin}{path}{suffix}")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalFile {
    pub size: u64,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub downloads: Vec<FileEntry>,
    pub removals: Vec<String>,
    pub download_bytes: u64,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.downloads.is_empty() && self.removals.is_empty()
    }
}

pub fn key(path: &str) -> String {
    path.to_ascii_lowercase()
}

pub fn wanted(entry: &FileEntry, local: Option<&LocalFile>) -> bool {
    match (entry.mode, local) {
        (_, None) => true,
        (FileMode::Seed, Some(local)) => local.size < entry.size,
        (FileMode::Replace, Some(local)) => local.size != entry.size || local.sha256.as_deref() != Some(entry.sha256.as_str()),
    }
}

pub fn plan(next: &Manifest, previous: Option<&Manifest>, local: &HashMap<String, LocalFile>) -> Plan {
    let mut plan = Plan::default();
    for entry in &next.files {
        if wanted(entry, local.get(&key(&entry.path))) {
            plan.download_bytes += entry.size;
            plan.downloads.push(entry.clone());
        }
    }
    let kept: HashSet<String> = next.files.iter().map(|f| key(&f.path)).collect();
    if let Some(previous) = previous {
        for entry in &previous.files {
            let lower = key(&entry.path);
            if entry.mode == FileMode::Replace && !kept.contains(&lower) && local.contains_key(&lower) && check_path(&entry.path, entry.mode).is_ok() {
                plan.removals.push(entry.path.clone());
            }
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, size: u64, sha: char, mode: FileMode) -> FileEntry {
        FileEntry { path: path.into(), size, sha256: sha.to_string().repeat(64), url: sha.to_string().repeat(64), mode }
    }

    fn manifest(files: Vec<FileEntry>) -> Manifest {
        Manifest { schema: 1, build: 1, commit: String::new(), published: String::new(), notes: String::new(), files, launcher: None }
    }

    fn local(size: u64, sha: char) -> LocalFile {
        LocalFile { size, sha256: Some(sha.to_string().repeat(64)) }
    }

    #[test]
    fn plan_downloads_only_changed_files() {
        let next = manifest(vec![
            entry("bin/pinguu.exe", 10, 'a', FileMode::Replace),
            entry("bin/SDL3.dll", 5, 'b', FileMode::Replace),
            entry("bin/new.dll", 3, 'c', FileMode::Replace),
        ]);
        let previous = manifest(vec![
            entry("bin/pinguu.exe", 10, 'd', FileMode::Replace),
            entry("bin/SDL3.dll", 5, 'b', FileMode::Replace),
            entry("bin/gone.dll", 1, 'e', FileMode::Replace),
            entry("bin/gone-already.dll", 1, 'e', FileMode::Replace),
        ]);
        let mut have = HashMap::new();
        have.insert(key("bin/pinguu.exe"), local(10, 'd'));
        have.insert(key("bin/sdl3.dll"), local(5, 'b'));
        have.insert(key("bin/gone.dll"), local(1, 'e'));
        have.insert(key("bin/dxgi.dll"), local(9, 'f'));
        let plan = plan(&next, Some(&previous), &have);
        let names: Vec<&str> = plan.downloads.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["bin/pinguu.exe", "bin/new.dll"]);
        assert_eq!(plan.download_bytes, 13);
        assert_eq!(plan.removals, ["bin/gone.dll"]);
    }

    #[test]
    fn seed_files_never_shrink_a_local_list() {
        let seed = entry("cache/pipelines/created-shaders.bin", 100, 'a', FileMode::Seed);
        assert!(wanted(&seed, None));
        assert!(wanted(&seed, Some(&LocalFile { size: 50, sha256: None })));
        assert!(!wanted(&seed, Some(&LocalFile { size: 100, sha256: None })));
        assert!(!wanted(&seed, Some(&LocalFile { size: 500, sha256: None })));
        let next = manifest(vec![]);
        let previous = manifest(vec![seed.clone()]);
        let mut have = HashMap::new();
        have.insert(key(&seed.path), LocalFile { size: 100, sha256: None });
        assert!(plan(&next, Some(&previous), &have).removals.is_empty());
    }

    #[test]
    fn paths_stay_inside_bin_and_cache() {
        assert!(check_path("bin/dlss/nvngx_dlss.dll", FileMode::Replace).is_ok());
        assert!(check_path("bin/../options.ini", FileMode::Replace).is_err());
        assert!(check_path("data/x", FileMode::Replace).is_err());
        assert!(check_path("cache/pipelines/x.bin", FileMode::Replace).is_err());
        assert!(check_path("cache/pipelines/x.bin", FileMode::Seed).is_ok());
        assert!(check_path("bin\\x.dll", FileMode::Replace).is_err());
        assert!(check_path("/bin/x.dll", FileMode::Replace).is_err());
        assert!(check_path("C:/bin/x", FileMode::Replace).is_err());
    }

    #[test]
    fn parse_checks_schema_and_mode() {
        let text = br#"{"schema":1,"build":3,"commit":"abc","published":"2026-12-07T00:00:00Z","notes":"n","files":[{"path":"cache/pipelines/a.bin","size":1,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","url":"x","mode":"seed"}]}"#;
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.files[0].mode, FileMode::Seed);
        let newer = String::from_utf8(text.to_vec()).unwrap().replace("\"schema\":1", "\"schema\":2");
        assert!(parse(newer.as_bytes()).is_err());
        let round = serde_json::to_string(&manifest(vec![entry("bin/a", 1, 'a', FileMode::Replace)])).unwrap();
        assert!(!round.contains("mode"));
    }

    #[test]
    fn urls_resolve_against_the_manifest() {
        let base = "https://github.com/o/r/releases/latest/download/manifest.json";
        assert_eq!(resolve_url(base, "abc"), "https://github.com/o/r/releases/latest/download/abc");
        assert_eq!(resolve_url(base, "../../download/build-2/abc"), "https://github.com/o/r/releases/download/build-2/abc");
        assert_eq!(resolve_url(base, "/x/y"), "https://github.com/x/y");
        assert_eq!(resolve_url(base, "https://cdn.example/z"), "https://cdn.example/z");
        assert_eq!(resolve_url(base, "//cdn.example/z"), "https://cdn.example/z");
        assert_eq!(resolve_url("http://127.0.0.1:8000/manifest.json?x=1", "f/abc?y"), "http://127.0.0.1:8000/f/abc?y");
        assert_eq!(resolve_url("http://127.0.0.1:8000", "abc"), "http://127.0.0.1:8000/abc");
        assert_eq!(resolve_url(r"D:\site\manifest.json", "abc"), r"D:\site\abc");
        assert_eq!(resolve_url("file:///D:/site/manifest.json", "sub/abc"), r"D:/site\sub\abc");
    }
}
