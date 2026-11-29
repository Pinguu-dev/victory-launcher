use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Instant, UNIX_EPOCH};

use serde::Serialize;

use crate::config::Config;

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const GAME: &str = "game_scarlett_master.exe";
const SMALL_CACHES: &[&str] = &[
    "VICTORY_UPLOAD_POOL_MB=128",
    "VICTORY_EXACT_POOL_MB=64",
    "VICTORY_BUFFERS_AHEAD=512",
    "VICTORY_BUFFER_POOL=0",
    "VICTORY_WINDOW_KB=1024",
    "VICTORY_WINDOW_TAILS=1",
];

#[derive(Serialize)]
pub struct Check {
    label: &'static str,
    ok: bool,
    note: String,
}

#[derive(Serialize, Default)]
pub struct Build {
    pub found: bool,
    pub name: String,
    pub size_mb: f64,
    pub modified: u64,
}

#[derive(Serialize, Default)]
pub struct Scan {
    pub ok: bool,
    pub problem: String,
    pub build: Build,
    pub checks: Vec<Check>,
}

pub fn scan(dir: &str, build: &str) -> Scan {
    let mut scan = Scan::default();
    let path = Path::new(dir);
    let folder = !dir.is_empty() && path.is_dir();
    let exe = path.join(build);
    let meta = if folder { std::fs::metadata(&exe).ok().filter(|m| m.is_file()) } else { None };
    scan.build = Build {
        found: meta.is_some(),
        name: build.to_owned(),
        size_mb: meta.as_ref().map_or(0.0, |m| m.len() as f64 / 1_048_576.0),
        modified: meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs()),
    };
    let game = folder && path.join(GAME).is_file();
    let settings = crate::settings::exists();
    scan.checks = vec![
        Check { label: "Game folder", ok: folder, note: if folder { "Found".into() } else { "Missing".into() } },
        Check { label: "VIctory build", ok: scan.build.found, note: build.to_owned() },
        Check { label: "Game executable", ok: game, note: GAME.into() },
        Check { label: "F1 settings", ok: true, note: if settings { "Saved".into() } else { "Defaults".into() } },
    ];
    scan.problem = if !folder {
        "Choose the folder that holds the game.".into()
    } else if !scan.build.found {
        format!("{build} is not in this folder.")
    } else if !game {
        format!("{GAME} is not in this folder.")
    } else {
        String::new()
    };
    scan.ok = scan.problem.is_empty();
    scan
}

pub fn already_running(build: &str) -> bool {
    Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {build}"), "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).to_ascii_lowercase().contains(&build.to_ascii_lowercase()))
        .unwrap_or(false)
}

pub fn open(target: &Path) {
    let _ = Command::new("explorer").arg(target).spawn();
}

pub fn edit(target: &Path) {
    let _ = Command::new("notepad").arg(target).spawn();
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Play,
    Preload,
    Clear,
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

    pub fn lines(&mut self) -> Vec<String> {
        let mut chunk = Vec::new();
        if self.file.seek(SeekFrom::Start(self.at)).is_err() || self.file.read_to_end(&mut chunk).is_err() {
            return Vec::new();
        }
        self.at += chunk.len() as u64;
        self.rest.push_str(&String::from_utf8_lossy(&chunk));
        let mut out = Vec::new();
        while let Some(end) = self.rest.find('\n') {
            let line: String = self.rest.drain(..=end).collect();
            let line = line.trim_end_matches(['\r', '\n']).to_owned();
            if !line.trim().is_empty() {
                out.push(line);
            }
        }
        out
    }
}

pub struct Session {
    pub kind: Kind,
    child: Child,
    started: Instant,
    pub tail: Option<Tail>,
}

impl Session {
    pub fn start(kind: Kind, config: &Config) -> Result<Session, String> {
        let dir = Path::new(&config.game_dir);
        let mut command = Command::new(dir.join(&config.build));
        command.current_dir(dir).stdin(Stdio::null());
        match kind {
            Kind::Clear => {
                command.arg("clear-shaders");
            }
            Kind::Play | Kind::Preload => {
                command.args(arguments(config, &dir.join(GAME).to_string_lossy()));
            }
        }
        if kind == Kind::Preload {
            command.env("VICTORY_PRELOAD", "1");
        }
        let logged = kind != Kind::Play || !config.show_console;
        let log = run_log();
        if logged {
            let log = log.as_ref().ok_or("No folder for the log file")?;
            let out = File::create(log).map_err(|e| format!("Log file: {e}"))?;
            let err = out.try_clone().map_err(|e| format!("Log file: {e}"))?;
            command.creation_flags(CREATE_NO_WINDOW).stdout(Stdio::from(out)).stderr(Stdio::from(err));
        } else {
            command.creation_flags(CREATE_NEW_CONSOLE);
        }
        let child = command.spawn().map_err(|e| format!("{} did not start: {e}", config.build))?;
        let tail = if logged { log.as_deref().and_then(Tail::open) } else { None };
        Ok(Session { kind, child, started: Instant::now(), tail })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn uptime(&self) -> std::time::Duration {
        self.started.elapsed()
    }

    pub fn finished(&mut self) -> Option<i32> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
            Ok(None) => None,
            Err(_) => Some(-1),
        }
    }

    pub fn kill(&mut self) {
        let _ = Command::new("taskkill")
            .args(["/PID", &self.pid().to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = self.child.kill();
    }
}

pub fn run_log() -> Option<PathBuf> {
    let dir = crate::config::data_dir()?;
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("last-run.log"))
}

pub struct GpuProbe {
    child: Child,
}

impl GpuProbe {
    pub fn start() -> Option<GpuProbe> {
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", "(Get-CimInstance Win32_VideoController).Name"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()
            .map(|child| GpuProbe { child })
    }

    pub fn done(&mut self) -> Option<Vec<String>> {
        match self.child.try_wait() {
            Ok(None) => None,
            _ => {
                let mut text = String::new();
                if let Some(out) = self.child.stdout.as_mut() {
                    let _ = out.read_to_string(&mut text);
                }
                let skip = ["microsoft", "virtual", "parsec", "remote", "meta ", "basic"];
                Some(
                    text.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && !skip.iter().any(|s| l.to_ascii_lowercase().contains(s)))
                        .map(String::from)
                        .collect(),
                )
            }
        }
    }
}

fn arguments(config: &Config, game: &str) -> Vec<String> {
    let mut args = vec!["play".to_string(), game.to_string()];
    if config.small_caches {
        for switch in SMALL_CACHES {
            args.extend(["--set".into(), (*switch).into()]);
        }
    }
    args.extend(config.extra_args.split_whitespace().map(String::from));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_launch_like_the_play_script() {
        let config = Config { game_dir: String::new(), ..Config::default() };
        assert_eq!(arguments(&config, "g.exe"), ["play", "g.exe"]);
    }

    #[test]
    fn small_caches_and_extra_args_follow_the_game() {
        let config = Config { small_caches: true, extra_args: "--set VICTORY_X=1".into(), ..Config::default() };
        let args = arguments(&config, "g.exe").join(" ");
        assert!(args.starts_with("play g.exe --set VICTORY_UPLOAD_POOL_MB=128"));
        assert!(args.ends_with("--set VICTORY_WINDOW_TAILS=1 --set VICTORY_X=1"));
    }
}
