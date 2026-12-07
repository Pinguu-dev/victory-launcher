use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::hashing::hex;
use crate::manifest::is_remote;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .user_agent(concat!("pinguu-launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn local_path(source: &str) -> PathBuf {
    let trimmed = source.strip_prefix("file:///").unwrap_or(source);
    PathBuf::from(trimmed)
}

pub fn manifest_location(source: &str) -> String {
    let source = source.trim();
    if is_remote(source) {
        return source.to_owned();
    }
    let path = local_path(source);
    if path.is_dir() { path.join(crate::manifest::MANIFEST_NAME).to_string_lossy().into_owned() } else { path.to_string_lossy().into_owned() }
}

pub fn get_bytes(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    if !is_remote(url) {
        let path = local_path(url);
        let meta = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.len() > limit {
            return Err(format!("{} ist zu groß", path.display()));
        }
        return std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()));
    }
    let mut response = agent().get(url).call().map_err(describe)?;
    response.body_mut().with_config().limit(limit).read_to_vec().map_err(describe)
}

fn describe(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        other => other.to_string(),
    }
}

pub struct Expected<'a> {
    pub size: u64,
    pub sha256: &'a str,
}

pub fn verify(path: &Path, expected: &Expected) -> bool {
    let size_ok = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == expected.size);
    size_ok && crate::hashing::sha256_file(path).is_ok_and(|sha| sha == expected.sha256)
}

pub fn download(url: &str, dest: &Path, expected: &Expected, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    if verify(dest, expected) {
        progress(expected.size);
        return Ok(());
    }
    let mut partial = dest.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let result = stream(url, &partial, expected, cancel, progress);
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(dest);
            std::fs::rename(&partial, dest).map_err(|e| format!("{}: {e}", dest.display()))
        }
        Err(reason) => {
            let _ = std::fs::remove_file(&partial);
            Err(reason)
        }
    }
}

fn stream(url: &str, partial: &Path, expected: &Expected, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut reader: Box<dyn Read> = if is_remote(url) {
        let response = agent().get(url).call().map_err(|e| format!("{url}: {}", describe(e)))?;
        Box::new(response.into_body().into_reader())
    } else {
        let path = local_path(url);
        Box::new(std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?)
    };
    let mut file = std::fs::File::create(partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("abgebrochen".into());
        }
        let read = reader.read(&mut buffer).map_err(|e| format!("{url}: {e}"))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > expected.size {
            return Err(format!("{url}: größer als im Manifest angegeben"));
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(|e| format!("{}: {e}", partial.display()))?;
        progress(read as u64);
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    if total != expected.size {
        return Err(format!("{url}: {total} statt {} Bytes", expected.size));
    }
    let sha = hex(&hasher.finalize());
    if sha != expected.sha256 {
        return Err(format!("{url}: Prüfsumme stimmt nicht"));
    }
    Ok(())
}
