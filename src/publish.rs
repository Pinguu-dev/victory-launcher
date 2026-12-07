use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::config::write_atomic;
use crate::game::CREATE_NO_WINDOW;
use crate::hashing::{Stamp, sha256_file, stamp};
use crate::layout::Layout;
use crate::manifest::{self, FileEntry, FileMode, LauncherEntry, MANIFEST_NAME, Manifest, SCHEMA};

pub const DEFAULT_EXCLUDES: [&str; 12] = [
    "bench-*.exe",
    "dxgi.dll",
    "menyooStuff/**",
    "mfg-unlocker/**",
    "RTX*MFG*",
    "*.log",
    "*.status.json",
    "*.ini",
    "launch.ps1",
    "configure.ps1",
    "*.off",
    "*.pdb",
];
pub const SHADER_LIST: [&str; 4] = ["created-pipelines.bin", "created-shaders.bin", "drawn-pipelines.txt", "quad-pipelines.txt"];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Github,
    Folder,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PublisherSettings {
    pub source_bin: String,
    pub excludes: Vec<String>,
    pub launcher_exe: String,
    pub launcher_version: String,
    pub ship_shader_list: bool,
    pub source_repo: String,
    pub commit: String,
    pub notes: String,
    pub build: Option<u64>,
    pub target: Target,
    pub repo: String,
    pub folder: String,
}

impl Default for PublisherSettings {
    fn default() -> Self {
        PublisherSettings {
            source_bin: r"E:\PinguuPort\Launch\bin".into(),
            excludes: DEFAULT_EXCLUDES.iter().map(|s| (*s).to_owned()).collect(),
            launcher_exe: std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            launcher_version: env!("CARGO_PKG_VERSION").into(),
            ship_shader_list: false,
            source_repo: r"E:\PinguuPort\Source".into(),
            commit: String::new(),
            notes: String::new(),
            build: None,
            target: Target::Github,
            repo: default_repo(),
            folder: String::new(),
        }
    }
}

fn default_repo() -> String {
    let url = crate::config::default_update_url();
    let rest = url.strip_prefix("https://github.com/").unwrap_or_default();
    rest.split('/').take(2).collect::<Vec<_>>().join("/")
}

impl PublisherSettings {
    pub fn load(layout: &Layout) -> PublisherSettings {
        std::fs::read(layout.publisher_json())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, layout: &Layout) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&layout.publisher_json(), &text)
    }
}

pub fn read_commit(repo: &str) -> Result<String, String> {
    let out = Command::new("git")
        .args(["-C", repo, "rev-parse", "--short", "HEAD"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim().replace('\\', "/").to_lowercase();
    let path = path.replace('\\', "/").to_lowercase();
    if pattern.is_empty() {
        return false;
    }
    let subject = if pattern.contains('/') { path.as_str() } else { path.rsplit('/').next().unwrap_or(&path) };
    glob_bytes(pattern.as_bytes(), subject.as_bytes())
}

fn glob_bytes(pattern: &[u8], subject: &[u8]) -> bool {
    match pattern {
        [] => subject.is_empty(),
        [b'*', b'*', rest @ ..] => {
            let after_slash = rest.strip_prefix(b"/").is_some_and(|tail| glob_bytes(tail, subject));
            after_slash || (0..=subject.len()).any(|i| glob_bytes(rest, &subject[i..]))
        }
        [b'*', rest @ ..] => (0..=subject.len()).take_while(|&i| i == 0 || subject[i - 1] != b'/').any(|i| glob_bytes(rest, &subject[i..])),
        [b'?', rest @ ..] => subject.first().is_some_and(|&c| c != b'/') && glob_bytes(rest, &subject[1..]),
        [c, rest @ ..] => subject.first() == Some(c) && glob_bytes(rest, &subject[1..]),
    }
}

pub fn excluded(excludes: &[String], relative: &str) -> bool {
    excludes.iter().any(|pattern| glob_match(pattern, relative))
}

#[derive(Clone, Debug, Serialize)]
pub struct Listed {
    pub path: String,
    pub size: u64,
    pub excluded: bool,
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf, u64)>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            walk(&entry.path(), &relative, out)?;
        } else if kind.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((relative, entry.path(), size));
        }
    }
    Ok(())
}

pub fn list(settings: &PublisherSettings) -> Result<Vec<Listed>, String> {
    let mut found = Vec::new();
    walk(Path::new(&settings.source_bin), "", &mut found)?;
    let mut listed: Vec<Listed> = found
        .into_iter()
        .map(|(relative, _, size)| Listed { excluded: excluded(&settings.excludes, &relative), path: format!("bin/{relative}"), size })
        .collect();
    for (path, size) in shader_list(settings) {
        listed.push(Listed { path, size, excluded: !settings.ship_shader_list });
    }
    Ok(listed)
}

fn shader_dir(settings: &PublisherSettings) -> Option<PathBuf> {
    Path::new(&settings.source_bin).parent().map(|root| root.join("cache").join("pipelines"))
}

fn shader_list(settings: &PublisherSettings) -> Vec<(String, u64)> {
    let Some(dir) = shader_dir(settings) else { return Vec::new() };
    SHADER_LIST
        .iter()
        .filter_map(|name| stamp(&dir.join(name)).map(|s| (format!("cache/pipelines/{name}"), s.size)))
        .collect()
}

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub path: String,
    pub source: PathBuf,
    pub size: u64,
    pub sha256: String,
    pub mode: FileMode,
    pub stamp: Stamp,
}

fn hashed(path: String, source: PathBuf, mode: FileMode) -> Result<SourceFile, String> {
    let stamp = stamp(&source).ok_or_else(|| format!("{} is missing", source.display()))?;
    let sha256 = sha256_file(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    Ok(SourceFile { path, source, size: stamp.size, sha256, mode, stamp })
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Change {
    pub path: String,
    pub size: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Diff {
    pub added: Vec<Change>,
    pub changed: Vec<Change>,
    pub removed: Vec<Change>,
    pub unchanged: usize,
    pub launcher_changed: bool,
}

#[derive(Clone, Debug)]
pub struct Upload {
    pub sha256: String,
    pub source: PathBuf,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Prepared {
    pub settings: PublisherSettings,
    pub files: Vec<SourceFile>,
    pub launcher: Option<SourceFile>,
    pub previous: Option<Manifest>,
    pub previous_note: String,
    pub manifest: Manifest,
    pub diff: Diff,
    pub uploads: Vec<Upload>,
}

impl Prepared {
    pub fn upload_bytes(&self) -> u64 {
        self.uploads.iter().map(|u| u.size).sum()
    }

    pub fn tag(&self) -> String {
        format!("build-{}", self.manifest.build)
    }
}

#[derive(Serialize)]
pub struct Preview {
    pub build: u64,
    pub previous_build: Option<u64>,
    pub previous_note: String,
    pub commit: String,
    pub target: Target,
    pub destination: String,
    pub files: usize,
    pub total_bytes: u64,
    pub diff: Diff,
    pub uploads: usize,
    pub upload_bytes: u64,
    pub manifest: String,
}

impl Prepared {
    pub fn preview(&self) -> Preview {
        Preview {
            build: self.manifest.build,
            previous_build: self.previous.as_ref().map(|m| m.build),
            previous_note: self.previous_note.clone(),
            commit: self.manifest.commit.clone(),
            target: self.settings.target,
            destination: match self.settings.target {
                Target::Github => format!("github.com/{} Release {}", self.settings.repo, self.tag()),
                Target::Folder => self.settings.folder.clone(),
            },
            files: self.files.len(),
            total_bytes: self.files.iter().map(|f| f.size).sum(),
            diff: self.diff.clone(),
            uploads: self.uploads.len(),
            upload_bytes: self.upload_bytes(),
            manifest: serde_json::to_string_pretty(&self.manifest).unwrap_or_default(),
        }
    }
}

pub fn github_base(repo: &str, tag: &str) -> String {
    format!("https://github.com/{repo}/releases/download/{tag}/")
}

fn previous_manifest(settings: &PublisherSettings, layout: &Layout) -> (Option<Manifest>, String, String) {
    match settings.target {
        Target::Folder => {
            let path = Path::new(&settings.folder).join(MANIFEST_NAME);
            let base = path.to_string_lossy().into_owned();
            match std::fs::read(&path) {
                Ok(bytes) => match manifest::parse(&bytes) {
                    Ok(previous) => (Some(previous), base, String::new()),
                    Err(e) => (None, base, format!("Previous manifest unreadable: {e}")),
                },
                Err(_) => (None, base, "No manifest in this folder yet.".into()),
            }
        }
        Target::Github => {
            let dir = layout.publish_tmp().join("previous");
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            let dir_text = dir.to_string_lossy().into_owned();
            let result = gh(&["release", "download", "--repo", &settings.repo, "--pattern", MANIFEST_NAME, "--dir", &dir_text, "--clobber"]);
            let read = result.and_then(|_| std::fs::read(dir.join(MANIFEST_NAME)).map_err(|e| e.to_string()));
            let _ = std::fs::remove_dir_all(&dir);
            match read.and_then(|bytes| manifest::parse(&bytes)) {
                Ok(previous) => {
                    let base = format!("{}{MANIFEST_NAME}", github_base(&settings.repo, &format!("build-{}", previous.build)));
                    (Some(previous), base, String::new())
                }
                Err(e) => (None, String::new(), format!("No previous manifest in the latest release ({e}).")),
            }
        }
    }
}

pub fn prepare(settings: &PublisherSettings, layout: &Layout, progress: &mut dyn FnMut(usize, usize, &str)) -> Result<Prepared, String> {
    let mut found = Vec::new();
    walk(Path::new(&settings.source_bin), "", &mut found)?;
    found.retain(|(relative, _, _)| !excluded(&settings.excludes, relative));
    if !found.iter().any(|(relative, _, _)| relative.eq_ignore_ascii_case("pinguu.exe")) {
        return Err(format!("{} holds no pinguu.exe", settings.source_bin));
    }
    let mut sources: Vec<(String, PathBuf, FileMode)> = found.into_iter().map(|(relative, path, _)| (format!("bin/{relative}"), path, FileMode::Replace)).collect();
    if settings.ship_shader_list
        && let Some(dir) = shader_dir(settings)
    {
        for name in SHADER_LIST {
            let path = dir.join(name);
            if path.is_file() {
                sources.push((format!("cache/pipelines/{name}"), path, FileMode::Seed));
            }
        }
    }
    for (path, _, mode) in &sources {
        manifest::check_path(path, *mode)?;
    }
    let total = sources.len() + 1;
    let mut files = Vec::with_capacity(sources.len());
    for (index, (path, source, mode)) in sources.into_iter().enumerate() {
        progress(index, total, &path);
        files.push(hashed(path, source, mode)?);
    }
    progress(total - 1, total, "pinguu-launcher.exe");
    let launcher = if settings.launcher_exe.trim().is_empty() {
        None
    } else {
        Some(hashed("pinguu-launcher.exe".into(), PathBuf::from(settings.launcher_exe.trim()), FileMode::Replace)?)
    };
    progress(total, total, "");
    let (previous, previous_base, previous_note) = previous_manifest(settings, layout);
    build(settings, files, launcher, previous, &previous_base, previous_note)
}

pub fn build(
    settings: &PublisherSettings,
    files: Vec<SourceFile>,
    launcher: Option<SourceFile>,
    previous: Option<Manifest>,
    previous_base: &str,
    previous_note: String,
) -> Result<Prepared, String> {
    let previous_build = previous.as_ref().map_or(0, |m| m.build);
    let build = settings.build.unwrap_or(previous_build + 1);
    if build <= previous_build {
        return Err(format!("Build {build} is not greater than the published build {previous_build}"));
    }
    if settings.target == Target::Github && !settings.repo.contains('/') {
        return Err("Give the repository as owner/name".into());
    }
    if settings.target == Target::Folder && settings.folder.trim().is_empty() {
        return Err("Target folder is missing".into());
    }
    let tag = format!("build-{build}");
    let mut known_urls: HashMap<String, String> = HashMap::new();
    if let Some(previous) = &previous {
        for entry in &previous.files {
            known_urls.insert(entry.sha256.clone(), manifest::resolve_url(previous_base, &entry.url));
        }
        if let Some(entry) = &previous.launcher {
            known_urls.insert(entry.sha256.clone(), manifest::resolve_url(previous_base, &entry.url));
        }
    }
    let mut uploads: Vec<Upload> = Vec::new();
    let mut url_for = |file: &SourceFile| -> String {
        match settings.target {
            Target::Folder => {
                let blob = Path::new(&settings.folder).join(&file.sha256);
                let present = stamp(&blob).is_some_and(|s| s.size == file.size);
                if !present && !uploads.iter().any(|u| u.sha256 == file.sha256) {
                    uploads.push(Upload { sha256: file.sha256.clone(), source: file.source.clone(), size: file.size });
                }
                file.sha256.clone()
            }
            Target::Github => match known_urls.get(&file.sha256) {
                Some(url) if manifest::is_remote(url) => url.clone(),
                _ => {
                    if !uploads.iter().any(|u| u.sha256 == file.sha256) {
                        uploads.push(Upload { sha256: file.sha256.clone(), source: file.source.clone(), size: file.size });
                    }
                    format!("{}{}", github_base(&settings.repo, &tag), file.sha256)
                }
            },
        }
    };
    let entries: Vec<FileEntry> = files
        .iter()
        .map(|file| FileEntry { path: file.path.clone(), size: file.size, sha256: file.sha256.clone(), url: url_for(file), mode: file.mode })
        .collect();
    let launcher_entry = launcher.as_ref().map(|file| LauncherEntry {
        version: settings.launcher_version.trim().to_owned(),
        size: file.size,
        sha256: file.sha256.clone(),
        url: url_for(file),
    });
    let manifest = Manifest {
        schema: SCHEMA,
        build,
        commit: settings.commit.trim().to_owned(),
        published: crate::clock::rfc3339_now(),
        notes: settings.notes.trim().to_owned(),
        files: entries,
        launcher: launcher_entry,
    };
    manifest::validate(&manifest)?;
    let diff = diff(previous.as_ref(), &manifest);
    Ok(Prepared { settings: settings.clone(), files, launcher, previous, previous_note, manifest, diff, uploads })
}

pub fn diff(previous: Option<&Manifest>, next: &Manifest) -> Diff {
    let mut diff = Diff::default();
    let before: HashMap<String, &FileEntry> = previous.map(|m| m.files.iter().map(|f| (manifest::key(&f.path), f)).collect()).unwrap_or_default();
    let mut seen = HashSet::new();
    for entry in &next.files {
        let key = manifest::key(&entry.path);
        seen.insert(key.clone());
        let change = Change { path: entry.path.clone(), size: entry.size };
        match before.get(&key) {
            None => diff.added.push(change),
            Some(old) if old.sha256 != entry.sha256 || old.mode != entry.mode => diff.changed.push(change),
            Some(_) => diff.unchanged += 1,
        }
    }
    if let Some(previous) = previous {
        for entry in &previous.files {
            if !seen.contains(&manifest::key(&entry.path)) {
                diff.removed.push(Change { path: entry.path.clone(), size: entry.size });
            }
        }
    }
    let old_launcher = previous.and_then(|m| m.launcher.as_ref()).map(|l| l.sha256.as_str());
    diff.launcher_changed = next.launcher.as_ref().is_some_and(|l| Some(l.sha256.as_str()) != old_launcher);
    diff
}

fn unchanged_sources(prepared: &Prepared) -> Result<(), String> {
    for file in prepared.files.iter().chain(prepared.launcher.iter()) {
        if stamp(&file.source).as_ref() != Some(&file.stamp) {
            return Err(format!("{} changed since the preview: please create a new preview", file.source.display()));
        }
    }
    Ok(())
}

pub fn publish(prepared: &Prepared, layout: &Layout, log: &mut dyn FnMut(String)) -> Result<(), String> {
    unchanged_sources(prepared)?;
    match prepared.settings.target {
        Target::Folder => publish_folder(prepared, log),
        Target::Github => publish_github(prepared, layout, log),
    }
}

fn manifest_bytes(prepared: &Prepared) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(&prepared.manifest).map_err(|e| e.to_string())
}

fn publish_folder(prepared: &Prepared, log: &mut dyn FnMut(String)) -> Result<(), String> {
    let folder = PathBuf::from(&prepared.settings.folder);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for (index, upload) in prepared.uploads.iter().enumerate() {
        log(format!("[{}/{}] {} ({})", index + 1, prepared.uploads.len(), upload.sha256, upload.source.display()));
        let target = folder.join(&upload.sha256);
        let part = folder.join(format!("{}.part", upload.sha256));
        std::fs::copy(&upload.source, &part).map_err(|e| format!("{}: {e}", part.display()))?;
        std::fs::rename(&part, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    }
    write_atomic(&folder.join(MANIFEST_NAME), &manifest_bytes(prepared)?)?;
    log(format!("manifest.json for build {} written: {}", prepared.manifest.build, folder.join(MANIFEST_NAME).display()));
    Ok(())
}

pub fn gh(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gh")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("gh does not start: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_owned();
    if out.status.success() { Ok(text) } else { Err(if text.is_empty() { format!("gh: Exit-Code {:?}", out.status.code()) } else { text }) }
}

pub fn github_steps(prepared: &Prepared, stage: &Path) -> Vec<Vec<String>> {
    let repo = prepared.settings.repo.clone();
    let tag = prepared.tag();
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let mut steps = vec![vec![
        "release".into(),
        "create".into(),
        tag.clone(),
        "--repo".into(),
        repo.clone(),
        "--draft".into(),
        "--title".into(),
        format!("Pinguu Rookery Build {}", prepared.manifest.build),
        "--notes-file".into(),
        text(stage.join("notes.txt")),
    ]];
    for chunk in prepared.uploads.chunks(8) {
        let mut step = vec!["release".into(), "upload".into(), tag.clone(), "--repo".into(), repo.clone(), "--clobber".into()];
        step.extend(chunk.iter().map(|u| text(stage.join(&u.sha256))));
        steps.push(step);
    }
    steps.push(vec!["release".into(), "upload".into(), tag.clone(), "--repo".into(), repo.clone(), "--clobber".into(), text(stage.join(MANIFEST_NAME))]);
    steps.push(vec!["release".into(), "edit".into(), tag, "--repo".into(), repo, "--draft=false".into(), "--latest".into()]);
    steps
}

fn publish_github(prepared: &Prepared, layout: &Layout, log: &mut dyn FnMut(String)) -> Result<(), String> {
    let stage = layout.publish_tmp().join(prepared.tag());
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    log(format!("Staging {} files in {}", prepared.uploads.len(), stage.display()));
    for upload in &prepared.uploads {
        let target = stage.join(&upload.sha256);
        if std::fs::hard_link(&upload.source, &target).is_err() {
            std::fs::copy(&upload.source, &target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    let notes = if prepared.manifest.notes.is_empty() { format!("Build {}", prepared.manifest.build) } else { prepared.manifest.notes.clone() };
    std::fs::write(stage.join("notes.txt"), notes).map_err(|e| e.to_string())?;
    std::fs::write(stage.join(MANIFEST_NAME), manifest_bytes(prepared)?).map_err(|e| e.to_string())?;
    let steps = github_steps(prepared, &stage);
    let count = steps.len();
    for (index, step) in steps.iter().enumerate() {
        let shown: Vec<String> = step.iter().map(|a| a.rsplit(['\\', '/']).next().unwrap_or(a).to_owned()).collect();
        log(format!("[{}/{}] gh {}", index + 1, count, shown.join(" ")));
        let args: Vec<&str> = step.iter().map(String::as_str).collect();
        let output = gh(&args)?;
        for line in output.lines().filter(|l| !l.trim().is_empty()) {
            log(format!("    {line}"));
        }
    }
    let _ = std::fs::remove_dir_all(&stage);
    log(format!("Release {} published and marked latest.", prepared.tag()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_names_and_paths() {
        assert!(glob_match("bench-*.exe", "bench-larp.exe"));
        assert!(!glob_match("bench-*.exe", "pinguu.exe"));
        assert!(glob_match("dxgi.dll", "dxgi.dll"));
        assert!(!glob_match("dxgi.dll", "dxgi.dll.off"));
        assert!(glob_match("*.off", "dxgi.dll.off"));
        assert!(glob_match("menyooStuff\\**", "menyooStuff/Previews/peds/default.png"));
        assert!(glob_match("menyooStuff/**", "menyoostuff/names.json"));
        assert!(!glob_match("menyooStuff/**", "streamline/sl.common.dll"));
        assert!(glob_match("RTX*MFG*", "RTX40MFG-UI-layout.ini"));
        assert!(glob_match("RTX*MFG*", "RTXMFG-pinguu-E612E1DF95E43A39.log"));
        assert!(glob_match("*.status.json", "RTXMFG-Universal.status.json"));
        assert!(glob_match("*.ini", "sub/x.ini"));
        assert!(!glob_match("*.dll", "a/b"));
        assert!(glob_match("a/*/c", "a/b/c"));
        assert!(!glob_match("a/*/c", "a/b/x/c"));
        assert!(glob_match("a/**/c", "a/c"));
        assert!(glob_match("sdl?.dll", "SDL3.dll"));
    }

    fn source(path: &str, sha: char, size: u64) -> SourceFile {
        SourceFile {
            path: path.into(),
            source: PathBuf::from(format!("C:\\src\\{path}")),
            size,
            sha256: sha.to_string().repeat(64),
            mode: if path.starts_with("cache/") { FileMode::Seed } else { FileMode::Replace },
            stamp: Stamp { size, modified: 0 },
        }
    }

    #[test]
    fn github_build_reuses_previous_urls_and_uploads_changes() {
        let settings = PublisherSettings { target: Target::Github, repo: "o/r".into(), ..PublisherSettings::default() };
        let first = build(&settings, vec![source("bin/pinguu.exe", 'a', 10), source("bin/SDL3.dll", 'b', 5)], None, None, "", String::new()).unwrap();
        assert_eq!(first.manifest.build, 1);
        assert_eq!(first.uploads.len(), 2);
        assert_eq!(first.manifest.files[0].url, format!("https://github.com/o/r/releases/download/build-1/{}", "a".repeat(64)));
        let previous_base = format!("{}manifest.json", github_base("o/r", "build-1"));
        let second = build(
            &settings,
            vec![source("bin/pinguu.exe", 'c', 11), source("bin/SDL3.dll", 'b', 5), source("bin/copy.dll", 'c', 11), source("cache/pipelines/created-shaders.bin", 'd', 7)],
            Some(source("pinguu-launcher.exe", 'e', 3)),
            Some(first.manifest.clone()),
            &previous_base,
            String::new(),
        )
        .unwrap();
        assert_eq!(second.manifest.build, 2);
        let uploaded: Vec<char> = second.uploads.iter().map(|u| u.sha256.chars().next().unwrap()).collect();
        assert_eq!(uploaded, ['c', 'd', 'e']);
        assert_eq!(second.manifest.files[1].url, first.manifest.files[1].url);
        assert!(second.manifest.files[0].url.contains("/build-2/"));
        assert_eq!(second.manifest.files[3].mode, FileMode::Seed);
        assert_eq!(second.diff.changed.len(), 1);
        assert_eq!(second.diff.added.len(), 2);
        assert_eq!(second.diff.unchanged, 1);
        assert!(second.diff.launcher_changed);
        let steps = github_steps(&second, Path::new("C:\\stage"));
        assert_eq!(steps[0][..3], ["release", "create", "build-2"]);
        assert!(steps[0].contains(&"--draft".to_string()));
        assert!(steps[steps.len() - 2].last().unwrap().ends_with("manifest.json"));
        assert_eq!(steps.last().unwrap()[..3], ["release", "edit", "build-2"]);
        assert!(steps.last().unwrap().contains(&"--latest".to_string()));
        let older = PublisherSettings { build: Some(1), ..settings };
        assert!(build(&older, vec![source("bin/pinguu.exe", 'a', 10)], None, Some(second.manifest), &previous_base, String::new()).is_err());
    }
}
