use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: u128,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    Some(Stamp { size: meta.len(), modified })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Known {
    pub size: u64,
    pub modified: u128,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HashCache {
    #[serde(default)]
    pub files: BTreeMap<String, Known>,
}

impl HashCache {
    pub fn sha256(&mut self, key: &str, path: &Path) -> Option<String> {
        let now = stamp(path)?;
        if let Some(known) = self.files.get(key)
            && known.size == now.size
            && known.modified == now.modified
        {
            return Some(known.sha256.clone());
        }
        let sha256 = sha256_file(path).ok()?;
        self.files.insert(key.to_owned(), Known { size: now.size, modified: now.modified, sha256: sha256.clone() });
        Some(sha256)
    }

    pub fn remember(&mut self, key: &str, path: &Path, sha256: &str) {
        if let Some(now) = stamp(path) {
            self.files.insert(key.to_owned(), Known { size: now.size, modified: now.modified, sha256: sha256.to_owned() });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hashes_known_text() {
        assert_eq!(super::sha256_bytes(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(super::is_sha256("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert!(!super::is_sha256("BA7816BF"));
    }
}
