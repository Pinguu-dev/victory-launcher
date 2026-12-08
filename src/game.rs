use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::config::Config;
use crate::layout::{Layout, canonical};
use crate::options::{self, GAME_EXE, LaunchOptions};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Play,
    Preload,
}

impl Kind {
    pub fn log_name(self) -> &'static str {
        match self {
            Kind::Play => "play.log",
            Kind::Preload => "preload.log",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct StartPlan {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub log: PathBuf,
}

pub fn arguments(game_dir: &str, series_s: bool, stream_budget: &str, intro: bool) -> Vec<String> {
    let title = Path::new(game_dir).join(GAME_EXE);
    let mut args = vec!["run".to_string(), title.to_string_lossy().into_owned(), "--execute".into()];
    if series_s {
        args.extend(["--console".into(), "series-s".into()]);
    }
    if stream_budget != "default" {
        args.extend(["--stream-budget".into(), stream_budget.to_owned()]);
    }
    args.push("--".into());
    if !intro {
        args.push("-skipToIIS".into());
    }
    args
}

pub fn environment(layout: &Layout, options: &LaunchOptions) -> Result<Vec<(String, String)>, String> {
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let mut env = vec![
        ("PINGUU_CACHE_DIR".to_string(), text(layout.cache())),
        ("PINGUU_DATA_DIR".to_string(), text(layout.data())),
        ("PINGUU_DLSS_PATH".to_string(), text(layout.bin().join("dlss"))),
        ("PINGUU_FSR_PATH".to_string(), text(layout.bin().join("fsr"))),
    ];
    let owned = options::owned_ids(&options.owned)?;
    if !owned.is_empty() {
        env.push(("PINGUU_OWNED".into(), owned.join(",")));
    }
    Ok(env)
}

pub fn plan(layout: &Layout, options: &LaunchOptions, config: &Config, kind: Kind) -> Result<StartPlan, String> {
    for line in options::move_to_settings(layout) {
        crate::config::log(layout, &line);
    }
    if let Some(problem) = options::launch_problem(options) {
        return Err(problem);
    }
    let exe = layout.pinguu_exe();
    if !exe.is_file() {
        return Err("bin\\pinguu.exe is missing: update first.".into());
    }
    let mut env = environment(layout, options)?;
    if kind == Kind::Preload {
        env.push(("PINGUU_PRELOAD".into(), "1".into()));
    }
    Ok(StartPlan {
        exe,
        args: arguments(&options.game_dir, config.series_s, &options.stream_budget, config.intro),
        env,
        cwd: layout.root.clone(),
        log: layout.logs().join(kind.log_name()),
    })
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub enum SessionEvent {
    Lines(Vec<String>),
    Progress(PreloadProgress),
    Ended { code: i32, seconds: u64, preload_done: bool },
}

pub fn spawn(layout: &Layout, plan: StartPlan, kind: Kind, mut report: impl FnMut(SessionEvent) + Send + 'static) -> Result<u32, String> {
    for dir in [layout.cache(), layout.data(), layout.logs()] {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let err_path = sibling(&plan.log, ".err");
    let out = File::create(&plan.log).map_err(|e| format!("{}: {e}", plan.log.display()))?;
    let err = File::create(&err_path).map_err(|e| format!("{}: {e}", err_path.display()))?;
    let mut command = Command::new(&plan.exe);
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .creation_flags(CREATE_NO_WINDOW);
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if upper.starts_with("PINGUU_") || upper.starts_with("LARP_") {
            command.env_remove(&name);
        }
    }
    for (name, value) in &plan.env {
        command.env(name, value);
    }
    let mut child = command.spawn().map_err(|e| format!("pinguu.exe does not start: {e}"))?;
    let pid = child.id();
    let log = plan.log.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut tail = Tail::open(&err_path);
        let mut preload_done = false;
        let mut pump = |tail: &mut Option<Tail>, preload_done: &mut bool| {
            let lines = tail.as_mut().map(Tail::lines).unwrap_or_default();
            if lines.is_empty() {
                return;
            }
            let mut latest = None;
            for line in &lines {
                match parse_preload_line(line) {
                    Some(PreloadLine::Progress(progress)) => latest = Some(progress),
                    Some(PreloadLine::Done) => *preload_done = true,
                    None => {}
                }
            }
            if kind == Kind::Preload
                && let Some(progress) = latest
            {
                report(SessionEvent::Progress(progress));
            }
            let skip = lines.len().saturating_sub(12);
            report(SessionEvent::Lines(lines.into_iter().skip(skip).collect()));
        };
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code().unwrap_or(-1),
                Ok(None) => {}
                Err(_) => break -1,
            }
            if tail.is_none() {
                tail = Tail::open(&err_path);
            }
            pump(&mut tail, &mut preload_done);
            std::thread::sleep(Duration::from_millis(400));
        };
        pump(&mut tail, &mut preload_done);
        drop(tail);
        fold_err(&log);
        report(SessionEvent::Ended { code, seconds: started.elapsed().as_secs(), preload_done });
    });
    Ok(pid)
}

pub fn fold_err(log: &Path) {
    use std::io::Write;
    let err_path = sibling(log, ".err");
    let Ok(bytes) = std::fs::read(&err_path) else { return };
    let appended = std::fs::OpenOptions::new().create(true).append(true).open(log).and_then(|mut file| file.write_all(&bytes));
    if appended.is_ok() {
        let _ = std::fs::remove_file(&err_path);
    }
}

pub fn fold_leftovers(layout: &Layout) {
    for kind in [Kind::Play, Kind::Preload] {
        fold_err(&layout.logs().join(kind.log_name()));
    }
}

pub struct Tail {
    file: File,
    at: u64,
    rest: String,
}

impl Tail {
    fn open(path: &Path) -> Option<Tail> {
        File::open(path).ok().map(|file| Tail { file, at: 0, rest: String::new() })
    }

    fn lines(&mut self) -> Vec<String> {
        let mut chunk = Vec::new();
        if self.file.seek(SeekFrom::Start(self.at)).is_err() || self.file.read_to_end(&mut chunk).is_err() {
            return Vec::new();
        }
        self.at += chunk.len() as u64;
        self.rest.push_str(&String::from_utf8_lossy(&chunk));
        let mut out = Vec::new();
        while let Some(end) = self.rest.find('\n') {
            let line: String = self.rest.drain(..=end).collect();
            let line = strip_ansi(line.trim_end_matches(['\r', '\n']));
            if !line.trim().is_empty() {
                out.push(line);
            }
        }
        out
    }
}

pub fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PreloadProgress {
    pub made: u64,
    pub of: u64,
    pub listed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PreloadLine {
    Progress(PreloadProgress),
    Done,
}

pub fn parse_preload_line(line: &str) -> Option<PreloadLine> {
    let line = strip_ansi(line);
    if line.contains("splash: preload done") {
        return Some(PreloadLine::Done);
    }
    let at = line.find("splash: preload progress")?;
    let rest = &line[at..];
    let field = |name: &str| {
        rest.split_whitespace()
            .find_map(|word| word.strip_prefix(name).and_then(|v| v.strip_prefix('=')))
            .map(|v| v.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_owned())
    };
    let made = field("made")?.parse().ok()?;
    let of = field("of")?.parse().ok()?;
    let listed = field("listed").is_some_and(|v| v == "true");
    Some(PreloadLine::Progress(PreloadProgress { made, of, listed }))
}

pub fn running_pids(exe: &Path) -> Vec<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};

    let Some(name) = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return Vec::new() };
    let wanted = canonical(exe);
    let mut pids = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return pids;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase() == name {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !process.is_null() {
                    let mut buffer = [0u16; 1024];
                    let mut size = buffer.len() as u32;
                    if QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) != 0 {
                        let path = PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize]));
                        if canonical(&path) == wanted {
                            pids.push(entry.th32ProcessID);
                        }
                    }
                    CloseHandle(process);
                }
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    pids
}

pub fn has_window(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible};
    struct Search {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> windows_sys::core::BOOL {
        let search = unsafe { &mut *(lparam as *mut Search) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
        if owner == search.pid && unsafe { IsWindowVisible(hwnd) } != 0 && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
            search.found = true;
            return 0;
        }
        1
    }
    let mut search = Search { pid, found: false };
    unsafe { EnumWindows(Some(each), std::ptr::from_mut(&mut search) as LPARAM) };
    search.found
}

pub fn kill(pids: &[u32]) {
    for pid in pids {
        let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(CREATE_NO_WINDOW).output();
    }
}

pub fn open(target: &Path) {
    let _ = Command::new("explorer").arg(target).spawn();
}

pub fn edit(target: &Path) {
    let _ = Command::new("notepad").arg(target).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_match_launch_ps1() {
        assert_eq!(arguments("E:\\G", false, "default", false), ["run", "E:\\G\\game_scarlett_master.exe", "--execute", "--", "-skipToIIS"]);
        assert_eq!(
            arguments("E:\\G", true, "2000", true),
            ["run", "E:\\G\\game_scarlett_master.exe", "--execute", "--console", "series-s", "--stream-budget", "2000", "--"]
        );
    }

    #[test]
    fn environment_matches_launch_ps1() {
        let layout = Layout::new("C:\\P");
        let options = LaunchOptions { owned: "ultimate, abcdefghijk1".into(), ..LaunchOptions::default() };
        let env = environment(&layout, &options).unwrap();
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("PINGUU_CACHE_DIR"), Some("C:\\P\\cache"));
        assert_eq!(get("PINGUU_DATA_DIR"), Some("C:\\P\\data"));
        assert_eq!(get("PINGUU_FRAME_RATE"), None);
        assert_eq!(get("PINGUU_DLSS_PATH"), Some("C:\\P\\bin\\dlss"));
        assert_eq!(get("PINGUU_FSR_PATH"), Some("C:\\P\\bin\\fsr"));
        assert_eq!(get("PINGUU_RESOLUTION"), None);
        assert_eq!(get("PINGUU_OWNED"), Some("9PN4LLBR8RCH,ABCDEFGHIJK1"));
        let plain = environment(&layout, &LaunchOptions::default()).unwrap();
        assert!(plain.iter().all(|(n, _)| n != "PINGUU_RESOLUTION" && n != "PINGUU_OWNED"));
    }

    #[test]
    fn preload_lines_parse_with_and_without_colour() {
        let plain = "2026-12-07T10:00:00.1Z  INFO pinguu_gpu::splash: splash: preload progress made=120 of=4031 listed=true";
        assert_eq!(parse_preload_line(plain), Some(PreloadLine::Progress(PreloadProgress { made: 120, of: 4031, listed: true })));
        let coloured = "\u{1b}[2m2026\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \u{1b}[2mpinguu_gpu::splash\u{1b}[0m\u{1b}[2m:\u{1b}[0m splash: preload progress \u{1b}[3mmade\u{1b}[0m\u{1b}[2m=\u{1b}[0m7 \u{1b}[3mof\u{1b}[0m\u{1b}[2m=\u{1b}[0m9 \u{1b}[3mlisted\u{1b}[0m\u{1b}[2m=\u{1b}[0mfalse";
        assert_eq!(parse_preload_line(coloured), Some(PreloadLine::Progress(PreloadProgress { made: 7, of: 9, listed: false })));
        assert_eq!(parse_preload_line("INFO x: splash: preload done, every listed pipeline is made made=9 ms=20"), Some(PreloadLine::Done));
        assert_eq!(parse_preload_line("INFO splash: something else made=1 of=2"), None);
        assert_eq!(parse_preload_line("splash: preload progress made=x of=2 listed=true"), None);
    }

    #[test]
    fn running_check_ignores_other_paths() {
        assert!(running_pids(Path::new("C:\\nowhere\\pinguu.exe")).is_empty());
    }
}
