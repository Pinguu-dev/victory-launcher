use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use crate::hashing::sha256_bytes;
use crate::layout::Layout;
use crate::publish::{self, PublisherSettings, Target};
use crate::update::{self, Checked, Ready};

fn serve(dir: PathBuf) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                    break;
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
            seen.lock().unwrap().push(path.clone());
            let name = path.trim_start_matches('/');
            let safe = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
            let body = if safe { std::fs::read(dir.join(name)).ok() } else { None };
            let response = match body {
                Some(body) => {
                    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                    out.extend(body);
                    out
                }
                None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            };
            let _ = stream.write_all(&response);
            let _ = stream.flush();
        }
    });
    (format!("http://{address}"), requests)
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

fn ready(layout: &Layout, url: &str) -> Ready {
    match update::check(layout, url, None) {
        Checked::Ready(ready) => *ready,
        other => panic!("check failed: {other:?}"),
    }
}

fn install(layout: &Layout, ready: &Ready) -> Result<usize, String> {
    update::install(layout, ready, &AtomicBool::new(false), &|| false, &mut |_| {})
}

fn publish_now(settings: &PublisherSettings, layout: &Layout) -> publish::Prepared {
    let prepared = publish::prepare(settings, layout, &mut |_, _, _| {}).unwrap();
    publish::publish(&prepared, layout, &mut |_| {}).unwrap();
    prepared
}

#[test]
fn folder_publish_then_update_downloads_only_what_changed() {
    let base = std::env::temp_dir().join(format!("pinguu-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let source = base.join("source");
    let bin = source.join("bin");
    write(&bin.join("pinguu.exe"), b"pinguu build one");
    write(&bin.join("SDL3.dll"), b"sdl");
    write(&bin.join("dlss").join("nvngx_dlss.dll"), b"dlss");
    write(&bin.join("gone.dll"), b"gone soon");
    write(&bin.join("bench-pinguu.exe"), b"bench");
    write(&bin.join("RTXMFG-pinguu.log"), b"log");
    write(&bin.join("menyooStuff").join("names.json"), b"{}");
    write(&source.join("cache").join("pipelines").join("created-shaders.bin"), &[b'a'; 100]);
    write(&source.join("cache").join("pipelines").join("drawn-pipelines.txt"), b"drawn");
    let launcher = base.join("pinguu-launcher.exe");
    write(&launcher, b"launcher one");
    let site = base.join("site");
    let publisher = Layout::new(base.join("publisher"));
    let mut settings = PublisherSettings {
        source_bin: bin.to_string_lossy().into_owned(),
        launcher_exe: launcher.to_string_lossy().into_owned(),
        ship_shader_list: true,
        target: Target::Folder,
        folder: site.to_string_lossy().into_owned(),
        commit: "abc1234".into(),
        notes: "first".into(),
        ..PublisherSettings::default()
    };

    let first = publish_now(&settings, &publisher);
    assert_eq!(first.manifest.build, 1);
    let mut paths: Vec<&str> = first.manifest.files.iter().map(|f| f.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        ["bin/SDL3.dll", "bin/dlss/nvngx_dlss.dll", "bin/gone.dll", "bin/pinguu.exe", "cache/pipelines/created-shaders.bin", "cache/pipelines/drawn-pipelines.txt"]
    );
    assert!(site.join("manifest.json").is_file());

    let (url, requests) = serve(site.clone());
    let manifest_url = format!("{url}/manifest.json");
    let root = base.join("root");
    write(&root.join("bin").join("dxgi.dll"), b"a user's mod");
    write(&root.join("cache").join("pipelines").join("created-shaders.bin"), &[b'z'; 500]);
    write(&root.join("cache").join("shaders").join("x.bin"), b"translated");
    write(&root.join("data").join("7952987A").join("settings.ini"), b"; mine\r\nx = 1\r\n");
    write(&root.join("logs").join("play.log"), b"old log");
    let layout = Layout::new(&root);

    let fresh = ready(&layout, &manifest_url);
    assert!(fresh.fresh);
    assert_eq!(fresh.plan.downloads.len(), 5);
    assert!(fresh.plan.downloads.iter().all(|f| f.path != "cache/pipelines/created-shaders.bin"));
    install(&layout, &fresh).unwrap();
    assert_eq!(read(&root.join("bin").join("pinguu.exe")), b"pinguu build one");
    assert_eq!(read(&root.join("bin").join("dlss").join("nvngx_dlss.dll")), b"dlss");
    assert_eq!(read(&root.join("cache").join("pipelines").join("drawn-pipelines.txt")), b"drawn");
    assert_eq!(read(&root.join("cache").join("pipelines").join("created-shaders.bin")), vec![b'z'; 500]);
    assert!(!root.join("bin").join("bench-pinguu.exe").exists());
    assert!(!root.join("update-tmp").exists());

    write(&bin.join("pinguu.exe"), b"pinguu build two");
    std::fs::remove_file(bin.join("gone.dll")).unwrap();
    settings.notes = "second".into();
    let second = publish_now(&settings, &publisher);
    assert_eq!(second.manifest.build, 2);
    assert_eq!(second.uploads.len(), 1);
    assert_eq!(second.diff.changed.len(), 1);
    assert_eq!(second.diff.removed.len(), 1);

    requests.lock().unwrap().clear();
    let next = ready(&layout, &manifest_url);
    assert_eq!(next.installed_build, Some(1));
    assert_eq!(next.plan.downloads.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["bin/pinguu.exe"]);
    assert_eq!(next.plan.removals, ["bin/gone.dll"]);
    install(&layout, &next).unwrap();
    let fetched = requests.lock().unwrap().clone();
    assert_eq!(fetched, ["/manifest.json".to_string(), format!("/{}", sha256_bytes(b"pinguu build two"))]);
    assert_eq!(read(&root.join("bin").join("pinguu.exe")), b"pinguu build two");
    assert!(!root.join("bin").join("gone.dll").exists());
    assert_eq!(read(&root.join("bin").join("dxgi.dll")), b"a user's mod");
    assert_eq!(read(&root.join("cache").join("shaders").join("x.bin")), b"translated");
    assert_eq!(read(&root.join("cache").join("pipelines").join("created-shaders.bin")), vec![b'z'; 500]);
    assert_eq!(read(&root.join("data").join("7952987A").join("settings.ini")), b"; mine\r\nx = 1\r\n");
    assert_eq!(read(&root.join("logs").join("play.log")), b"old log");
    assert_eq!(update::Installed::load(&layout).manifest.unwrap().build, 2);

    assert!(ready(&layout, &manifest_url).plan.is_empty());

    write(&bin.join("SDL3.dll"), b"sdl three");
    settings.notes = "third".into();
    let third = publish_now(&settings, &publisher);
    std::fs::remove_file(site.join(&third.uploads[0].sha256)).unwrap();
    let broken = ready(&layout, &manifest_url);
    assert!(install(&layout, &broken).is_err());
    assert_eq!(read(&root.join("bin").join("SDL3.dll")), b"sdl");
    assert_eq!(read(&root.join("bin").join("pinguu.exe")), b"pinguu build two");
    assert_eq!(update::Installed::load(&layout).manifest.unwrap().build, 2);

    match update::check(&layout, &format!("{url}/missing/manifest.json"), None) {
        Checked::Unreachable(reason) => assert!(reason.contains("404"), "{reason}"),
        other => panic!("expected unreachable, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&base);
}
