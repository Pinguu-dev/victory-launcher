use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Instant;

use crate::config::Config;
use crate::game::{self, Kind, SessionEvent};
use crate::hashing;
use crate::layout::Layout;
use crate::options;
use crate::publish::{self, PublisherSettings, Target};
use crate::update::{self, Checked};

pub fn wanted(args: &[String]) -> Option<String> {
    let at = args.iter().position(|a| a == "--cli")?;
    Some(args.get(at + 1).cloned().unwrap_or_default())
}

fn value_after(args: &[String], name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).cloned()
}

pub fn run(command: &str, args: &[String], layout: &Layout) -> i32 {
    if let Ok(exe) = std::env::current_exe() {
        update::remove_old_exe(&exe);
    }
    let result = match command {
        "update" => update_now(layout),
        "preload" => preload(layout).map(|_| ()),
        "play" => play(layout),
        "publish" => publish_now(args, layout),
        other => Err(format!("unknown --cli command {other:?}: update, preload, play or publish")),
    };
    match result {
        Ok(()) => 0,
        Err(reason) => {
            println!("error: {reason}");
            1
        }
    }
}

fn update_now(layout: &Layout) -> Result<(), String> {
    let config = Config::load(layout);
    let exe = std::env::current_exe().ok();
    println!("update token built in: {}", crate::fetch::has_built_in_token());
    let ready = match update::check(layout, &config.update_url, exe.as_deref()) {
        Checked::Unreachable(reason) => return Err(format!("update source not reachable: {reason}")),
        Checked::Invalid(reason) => return Err(format!("update source invalid: {reason}")),
        Checked::Ready(ready) => ready,
    };
    println!("build {} at {}, installed {:?}", ready.manifest.build, ready.manifest_url, ready.installed_build);
    if !ready.has_files() && ready.self_update().is_none() {
        println!("up to date");
        return Ok(());
    }
    let cancel = AtomicBool::new(false);
    let pinguu = layout.pinguu_exe();
    let running = move || !game::running_pids(&pinguu).is_empty();
    let mut last = Instant::now();
    let mut report = |progress: &update::Progress| {
        if last.elapsed().as_millis() >= 1000 || progress.files_done == progress.files_total {
            last = Instant::now();
            println!(
                "{} {}/{} files, {}/{} bytes {}",
                progress.phase, progress.files_done, progress.files_total, progress.done_bytes, progress.total_bytes, progress.file
            );
        }
    };
    if ready.has_files() {
        let changed = update::install(layout, &ready, &cancel, &running, &mut report)?;
        println!("installed: {changed} files");
    }
    if ready.self_update().is_some() {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        update::self_update(layout, &ready, &exe, &cancel, &mut report)?;
        println!("launcher replaced: start it again");
    }
    Ok(())
}

fn fingerprint(layout: &Layout) -> String {
    hashing::sha256_file(&layout.pinguu_exe()).unwrap_or_default()
}

fn session(layout: &Layout, kind: Kind) -> Result<(i32, bool), String> {
    if !game::running_pids(&layout.pinguu_exe()).is_empty() {
        return Err("pinguu.exe is running already".into());
    }
    let config = Config::load(layout);
    let launch = options::read(layout);
    let plan = game::plan(layout, &launch, &config, kind)?;
    let (send, receive) = mpsc::channel();
    let pid = game::spawn(layout, plan, kind, move |event| {
        let _ = send.send(event);
    })?;
    println!("{kind:?} started, pid {pid}");
    let started = Instant::now();
    for event in receive {
        match event {
            SessionEvent::Progress(progress) => {
                let seconds = started.elapsed().as_secs_f64().max(1.0);
                println!("preload {}/{} ({:.0}/s)", progress.made, progress.of, progress.made as f64 / seconds);
            }
            SessionEvent::Lines(_) => {}
            SessionEvent::Ended { code, seconds, preload_done } => {
                println!("{kind:?} ended: exit {code} after {seconds} s, preload done {preload_done}");
                return Ok((code, preload_done));
            }
        }
    }
    Err("the session ended without a report".into())
}

fn preload(layout: &Layout) -> Result<String, String> {
    let print = fingerprint(layout);
    let (code, done) = session(layout, Kind::Preload)?;
    if code != 0 || !done {
        return Err(format!("preload did not finish (exit {code})"));
    }
    let mut config = Config::load(layout);
    config.preload_fingerprint = print.clone();
    config.save(layout)?;
    Ok(print)
}

fn play(layout: &Layout) -> Result<(), String> {
    let config = Config::load(layout);
    if config.preload_before_play && fingerprint(layout) != config.preload_fingerprint {
        println!("this build was not preloaded yet: preloading first");
        preload(layout)?;
    } else {
        println!("preload not needed");
    }
    let (code, _) = session(layout, Kind::Play)?;
    println!("game exited with {code}");
    Ok(())
}

fn publish_now(args: &[String], layout: &Layout) -> Result<(), String> {
    let mut settings = PublisherSettings::load(layout);
    if let Some(folder) = value_after(args, "--folder") {
        settings.target = Target::Folder;
        settings.folder = folder;
    }
    if let Some(repo) = value_after(args, "--repo") {
        settings.target = Target::Github;
        settings.repo = repo;
    }
    if let Some(source) = value_after(args, "--source") {
        settings.source_bin = source;
    }
    if let Some(exe) = value_after(args, "--launcher") {
        settings.launcher_exe = exe;
    }
    if let Some(notes) = value_after(args, "--notes") {
        settings.notes = notes;
    }
    if settings.commit.trim().is_empty()
        && let Ok(commit) = publish::read_commit(&settings.source_repo)
    {
        settings.commit = commit;
    }
    if !Path::new(&settings.source_bin).is_dir() {
        return Err(format!("no source folder {}", settings.source_bin));
    }
    let mut last = Instant::now();
    let prepared = publish::prepare(&settings, layout, &mut |done, total, _| {
        if last.elapsed().as_millis() >= 2000 || done == total {
            last = Instant::now();
            println!("hashing {done}/{total}");
        }
    })?;
    println!("{}", serde_json::to_string_pretty(&prepared.preview()).unwrap_or_default());
    if !args.iter().any(|a| a == "--yes") {
        println!("preview only: add --yes to publish");
        return Ok(());
    }
    publish::publish(&prepared, layout, &mut |line| println!("{line}"))
}
