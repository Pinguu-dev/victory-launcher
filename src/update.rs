use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::config::write_atomic;
use crate::fetch::{self, Expected};
use crate::hashing::HashCache;
use crate::layout::Layout;
use crate::manifest::{self, FileEntry, FileMode, LauncherEntry, LocalFile, Manifest, Plan};

pub const GAME_RUNNING: &str = "The game is running: the update is installed once it has quit.";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Installed {
    #[serde(default)]
    pub manifest: Option<Manifest>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub installed_at: String,
    #[serde(default)]
    pub hashes: HashCache,
}

impl Installed {
    pub fn load(layout: &Layout) -> Installed {
        std::fs::read(layout.installed_json())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, layout: &Layout) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&layout.installed_json(), &text)
    }
}

#[derive(Clone, Debug)]
pub struct Ready {
    pub manifest: Manifest,
    pub manifest_url: String,
    pub plan: Plan,
    pub launcher: Option<LauncherEntry>,
    pub launcher_allowed: bool,
    pub installed_build: Option<u64>,
    pub fresh: bool,
}

impl Ready {
    pub fn has_files(&self) -> bool {
        !self.plan.is_empty()
    }

    pub fn self_update(&self) -> Option<&LauncherEntry> {
        self.launcher.as_ref().filter(|_| self.launcher_allowed)
    }
}

#[derive(Clone, Debug)]
pub enum Checked {
    Unreachable(String),
    Invalid(String),
    Ready(Box<Ready>),
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub file: String,
}

pub fn check(layout: &Layout, source: &str, own_exe: Option<&Path>) -> Checked {
    if source.trim().is_empty() {
        return Checked::Unreachable("no update source set".into());
    }
    let url = fetch::manifest_location(source);
    let bytes = match fetch::get_bytes(&url, 16 << 20) {
        Ok(bytes) => bytes,
        Err(reason) => return Checked::Unreachable(reason),
    };
    let next = match manifest::parse(&bytes) {
        Ok(next) => next,
        Err(reason) => return Checked::Invalid(reason),
    };
    let mut installed = Installed::load(layout);
    repair_leftovers(layout, [Some(&next), installed.manifest.as_ref()]);
    let local = local_files(layout, &next, installed.manifest.as_ref(), &mut installed.hashes);
    let plan = manifest::plan(&next, installed.manifest.as_ref(), &local);
    if plan.is_empty() && installed.manifest.as_ref().map(|m| (m.build, &m.published)) != Some((next.build, &next.published)) {
        installed.manifest = Some(next.clone());
        installed.source = url.clone();
        installed.installed_at = crate::clock::rfc3339_now();
    }
    let _ = installed.save(layout);
    let own_sha = own_exe.and_then(|exe| installed.hashes.sha256(&exe.to_string_lossy().to_ascii_lowercase(), exe));
    let launcher = next.launcher.clone().filter(|entry| own_sha.as_deref() != Some(entry.sha256.as_str()));
    let launcher_allowed = own_exe.is_some_and(crate::layout::may_replace_exe);
    Checked::Ready(Box::new(Ready {
        installed_build: installed.manifest.as_ref().map(|m| m.build),
        fresh: !layout.pinguu_exe().is_file(),
        manifest: next,
        manifest_url: url,
        plan,
        launcher,
        launcher_allowed,
    }))
}

fn local_files(layout: &Layout, next: &Manifest, previous: Option<&Manifest>, hashes: &mut HashCache) -> HashMap<String, LocalFile> {
    let mut local = HashMap::new();
    let entries = next.files.iter().chain(previous.map(|m| m.files.as_slice()).unwrap_or_default());
    for entry in entries {
        let key = manifest::key(&entry.path);
        if local.contains_key(&key) || manifest::check_path(&entry.path, entry.mode).is_err() {
            continue;
        }
        let path = layout.file(&entry.path);
        let Some(stamp) = crate::hashing::stamp(&path) else { continue };
        let sha256 = match entry.mode {
            FileMode::Seed => None,
            FileMode::Replace => hashes.sha256(&key, &path),
        };
        local.insert(key, LocalFile { size: stamp.size, sha256 });
    }
    local
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub fn repair_leftovers<'a>(layout: &Layout, manifests: impl IntoIterator<Item = Option<&'a Manifest>>) {
    for manifest in manifests.into_iter().flatten() {
        for entry in &manifest.files {
            if manifest::check_path(&entry.path, entry.mode).is_err() {
                continue;
            }
            let target = layout.file(&entry.path);
            let _ = std::fs::remove_file(sibling(&target, ".new"));
            let old = sibling(&target, ".old");
            if old.is_file() {
                if target.exists() {
                    let _ = std::fs::remove_file(&old);
                } else {
                    let _ = std::fs::rename(&old, &target);
                }
            }
        }
    }
}

pub fn install(
    layout: &Layout,
    ready: &Ready,
    cancel: &AtomicBool,
    game_running: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&Progress),
) -> Result<usize, String> {
    let temp = layout.update_tmp();
    std::fs::create_dir_all(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
    let mut unique: Vec<&FileEntry> = Vec::new();
    for entry in &ready.plan.downloads {
        if !unique.iter().any(|u| u.sha256 == entry.sha256) {
            unique.push(entry);
        }
    }
    let mut state = Progress {
        phase: "download",
        total_bytes: unique.iter().map(|e| e.size).sum(),
        files_total: unique.len(),
        ..Progress::default()
    };
    progress(&state);
    download_all(&unique, &ready.manifest_url, &temp, cancel, &mut state, progress)?;
    if game_running() {
        return Err(GAME_RUNNING.into());
    }
    state.phase = "install";
    state.files_done = 0;
    state.files_total = ready.plan.downloads.len() + ready.plan.removals.len();
    progress(&state);
    let mut installed = Installed::load(layout);
    let mut placed = 0;
    for entry in &ready.plan.downloads {
        state.file = entry.path.clone();
        progress(&state);
        let target = layout.file(&entry.path);
        let still_wanted = match entry.mode {
            FileMode::Seed => manifest::wanted(entry, crate::hashing::stamp(&target).map(|s| LocalFile { size: s.size, sha256: None }).as_ref()),
            FileMode::Replace => true,
        };
        if still_wanted {
            place(&temp.join(&entry.sha256), &target)?;
            if entry.mode == FileMode::Replace {
                installed.hashes.remember(&manifest::key(&entry.path), &target, &entry.sha256);
            }
            placed += 1;
        }
        state.files_done += 1;
    }
    for path in &ready.plan.removals {
        let target = layout.file(path);
        state.file = path.clone();
        progress(&state);
        if target.is_file() {
            std::fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
        installed.hashes.files.remove(&manifest::key(path));
        state.files_done += 1;
    }
    installed.manifest = Some(ready.manifest.clone());
    installed.source = ready.manifest_url.clone();
    installed.installed_at = crate::clock::rfc3339_now();
    installed.save(layout)?;
    let _ = std::fs::remove_dir_all(&temp);
    state.phase = "done";
    state.file.clear();
    progress(&state);
    Ok(placed)
}

const PARALLEL_DOWNLOADS: usize = 6;

enum Event {
    Started(String),
    Bytes(u64),
    Finished(u64),
    Failed(String),
}

fn download_all(
    entries: &[&FileEntry],
    manifest_url: &str,
    temp: &Path,
    cancel: &AtomicBool,
    state: &mut Progress,
    progress: &mut dyn FnMut(&Progress),
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (sender, receiver) = mpsc::channel::<Event>();
    let mut failure: Option<String> = None;
    std::thread::scope(|scope| {
        for _ in 0..PARALLEL_DOWNLOADS.min(entries.len()) {
            let sender = sender.clone();
            let (next, stop) = (&next, &stop);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                    let Some(entry) = entries.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    let _ = sender.send(Event::Started(entry.path.clone()));
                    let url = manifest::resolve_url(manifest_url, &entry.url);
                    let expected = Expected { size: entry.size, sha256: &entry.sha256 };
                    let mut got = 0u64;
                    let result = fetch::download(&url, &temp.join(&entry.sha256), &expected, cancel, &mut |bytes| {
                        got += bytes;
                        let _ = sender.send(Event::Bytes(bytes));
                    });
                    match result {
                        Ok(()) => {
                            let _ = sender.send(Event::Finished(entry.size.saturating_sub(got)));
                        }
                        Err(reason) => {
                            stop.store(true, Ordering::Relaxed);
                            let _ = sender.send(Event::Failed(reason));
                            break;
                        }
                    }
                }
            });
        }
        drop(sender);
        let mut last = Instant::now();
        for event in receiver {
            let mut now = false;
            match event {
                Event::Started(path) => state.file = path,
                Event::Bytes(bytes) => state.done_bytes = (state.done_bytes + bytes).min(state.total_bytes),
                Event::Finished(rest) => {
                    state.done_bytes = (state.done_bytes + rest).min(state.total_bytes);
                    state.files_done += 1;
                    now = state.files_done == state.files_total;
                }
                Event::Failed(reason) => {
                    failure.get_or_insert(reason);
                }
            }
            if now || last.elapsed().as_millis() >= 200 {
                last = Instant::now();
                progress(state);
            }
        }
    });
    match failure {
        Some(reason) => Err(reason),
        None if cancel.load(Ordering::Relaxed) => Err("cancelled".into()),
        None => Ok(()),
    }
}

fn place(source: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = sibling(target, ".new");
    std::fs::copy(source, &fresh).map_err(|e| format!("{}: {e}", fresh.display()))?;
    let old = sibling(target, ".old");
    let had = target.exists();
    if had {
        let _ = std::fs::remove_file(&old);
        if let Err(e) = std::fs::rename(target, &old) {
            let _ = std::fs::remove_file(&fresh);
            return Err(format!("{}: {e}", target.display()));
        }
    }
    if let Err(e) = std::fs::rename(&fresh, target) {
        if had {
            let _ = std::fs::rename(&old, target);
        }
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("{}: {e}", target.display()));
    }
    if had {
        let _ = std::fs::remove_file(&old);
    }
    Ok(())
}

pub fn self_update(layout: &Layout, ready: &Ready, exe: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(&Progress)) -> Result<(), String> {
    let entry = ready.self_update().ok_or("no launcher update")?;
    let temp = layout.update_tmp();
    std::fs::create_dir_all(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
    let dest = temp.join(format!("launcher-{}.exe", entry.sha256));
    let mut state = Progress { phase: "launcher", total_bytes: entry.size, files_total: 1, file: "pinguu-launcher.exe".into(), ..Progress::default() };
    progress(&state);
    let url = manifest::resolve_url(&ready.manifest_url, &entry.url);
    let mut last = std::time::Instant::now();
    fetch::download(&url, &dest, &Expected { size: entry.size, sha256: &entry.sha256 }, cancel, &mut |bytes| {
        state.done_bytes = (state.done_bytes + bytes).min(entry.size);
        if last.elapsed().as_millis() >= 200 {
            last = std::time::Instant::now();
            progress(&state);
        }
    })?;
    let old = sibling(exe, ".old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| format!("{}: {e}", exe.display()))?;
    if let Err(e) = std::fs::rename(&dest, exe).or_else(|_| std::fs::copy(&dest, exe).map(|_| ())) {
        let _ = std::fs::rename(&old, exe);
        return Err(format!("{}: {e}", exe.display()));
    }
    let _ = std::fs::remove_file(&dest);
    let _ = std::fs::remove_dir(&temp);
    Ok(())
}

pub fn remove_old_exe(exe: &Path) {
    let old = sibling(exe, ".old");
    for _ in 0..40 {
        if !old.exists() || std::fs::remove_file(&old).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}
