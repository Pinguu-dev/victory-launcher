use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::hashing::hex;
use crate::manifest::is_remote;

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(new_agent);

fn agent() -> ureq::Agent {
    AGENT.clone()
}

fn new_agent() -> ureq::Agent {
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
            return Err(format!("{} is too large", path.display()));
        }
        return std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()));
    }
    let mut response = open_remote(url)?;
    response.body_mut().with_config().limit(limit).read_to_vec().map_err(describe)
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

pub fn unmask(masked: &str) -> Option<String> {
    let masked = unhex(masked)?;
    let key = unhex(env!("PINGUU_MASK_K"))?;
    if key.is_empty() {
        return None;
    }
    let bytes: Vec<u8> = masked.iter().zip(key.iter().cycle()).map(|(a, b)| a ^ b).collect();
    String::from_utf8(bytes).ok()
}

fn built_in_token() -> Option<String> {
    unmask(option_env!("PINGUU_UPDATE_TOKEN_X")?)
}

fn token() -> Option<String> {
    std::env::var("PINGUU_UPDATE_TOKEN").ok().or_else(built_in_token).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

pub fn has_built_in_token() -> bool {
    built_in_token().is_some_and(|t| !t.trim().is_empty())
}

#[derive(Debug, PartialEq)]
struct GithubAsset {
    repo: String,
    tag: Option<String>,
    name: String,
}

fn github_asset(url: &str) -> Option<GithubAsset> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.splitn(3, '/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    let tail = parts.next()?.strip_prefix("releases/")?;
    let (tag, name) = match tail.strip_prefix("latest/download/") {
        Some(name) => (None, name),
        None => {
            let (tag, name) = tail.strip_prefix("download/")?.split_once('/')?;
            (Some(tag.to_owned()), name)
        }
    };
    if owner.is_empty() || repo.is_empty() || name.is_empty() || name.contains('/') || tag.as_deref() == Some("") {
        return None;
    }
    Some(GithubAsset { repo: format!("{owner}/{repo}"), tag, name: name.to_owned() })
}

type Assets = HashMap<String, String>;

static RELEASES: LazyLock<Mutex<HashMap<String, (Instant, Assets)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn github_get(url: &str, accept: &str, token: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    agent()
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", accept)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(describe)
}

fn release_assets(repo: &str, tag: Option<&str>, token: &str) -> Result<Assets, String> {
    let key = format!("{repo}@{}", tag.unwrap_or_default());
    if let Some((at, assets)) = RELEASES.lock().map_err(|e| e.to_string())?.get(&key)
        && (tag.is_some() || at.elapsed() < Duration::from_secs(60))
    {
        return Ok(assets.clone());
    }
    let url = match tag {
        Some(tag) => format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
        None => format!("https://api.github.com/repos/{repo}/releases/latest"),
    };
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        url: String,
    }
    #[derive(Deserialize)]
    struct Release {
        assets: Vec<Asset>,
    }
    let mut response = github_get(&url, "application/vnd.github+json", token)?;
    let body = response.body_mut().with_config().limit(16 << 20).read_to_vec().map_err(describe)?;
    let release: Release = serde_json::from_slice(&body).map_err(|e| format!("{url}: {e}"))?;
    let assets: Assets = release.assets.into_iter().map(|a| (a.name, a.url)).collect();
    RELEASES.lock().map_err(|e| e.to_string())?.insert(key, (Instant::now(), assets.clone()));
    Ok(assets)
}

fn open_remote(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    if let Some(asset) = github_asset(url)
        && let Some(token) = token()
    {
        let assets = release_assets(&asset.repo, asset.tag.as_deref(), &token)?;
        let api = assets.get(&asset.name).ok_or_else(|| format!("{} is not in the release", asset.name))?;
        return github_get(api, "application/octet-stream", &token);
    }
    agent().get(url).call().map_err(describe)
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
        let response = open_remote(url).map_err(|e| format!("{url}: {e}"))?;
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
            return Err("cancelled".into());
        }
        let read = reader.read(&mut buffer).map_err(|e| format!("{url}: {e}"))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > expected.size {
            return Err(format!("{url}: larger than the manifest says"));
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(|e| format!("{}: {e}", partial.display()))?;
        progress(read as u64);
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    if total != expected.size {
        return Err(format!("{url}: {total} instead of {} bytes", expected.size));
    }
    let sha = hex(&hasher.finalize());
    if sha != expected.sha256 {
        return Err(format!("{url}: checksum does not match"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_urls() {
        assert_eq!(
            github_asset("https://github.com/o/r/releases/latest/download/manifest.json"),
            Some(GithubAsset { repo: "o/r".into(), tag: None, name: "manifest.json".into() })
        );
        assert_eq!(
            github_asset("https://github.com/o/r/releases/download/build-3/abc"),
            Some(GithubAsset { repo: "o/r".into(), tag: Some("build-3".into()), name: "abc".into() })
        );
        assert_eq!(github_asset("https://github.com/o/r/archive/main.zip"), None);
        assert_eq!(github_asset("https://example.com/o/r/releases/latest/download/x"), None);
        assert_eq!(github_asset("https://github.com/o/r/releases/download//x"), None);
    }

    #[test]
    fn token_mask() {
        assert_eq!(unhex("0aff"), Some(vec![0x0a, 0xff]));
        assert_eq!(unhex("0af"), None);
    }
}
