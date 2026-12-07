use std::time::{SystemTime, UNIX_EPOCH};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const UPDATE_URL: &str = "https://github.com/Pinguu-dev/pinguu-updates/releases/latest/download/manifest.json";

fn main() {
    println!("cargo:rerun-if-changed=update-token.txt");
    println!("cargo:rerun-if-env-changed=PINGUU_UPDATE_TOKEN");
    let token = std::fs::read_to_string("update-token.txt")
        .ok()
        .or_else(|| std::env::var("PINGUU_UPDATE_TOKEN").ok())
        .map(|t| t.trim().to_owned())
        .unwrap_or_default();
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9e37_79b9_7f4a_7c15) ^ u64::from(std::process::id());
    let key: Vec<u8> = (0..32)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 24) as u8
        })
        .collect();
    let mask = |text: &str| hex(&text.bytes().zip(key.iter().cycle()).map(|(t, k)| t ^ k).collect::<Vec<u8>>());
    println!("cargo:rustc-env=PINGUU_MASK_K={}", hex(&key));
    println!("cargo:rustc-env=PINGUU_UPDATE_URL_X={}", mask(UPDATE_URL));
    if !token.is_empty() {
        println!("cargo:rustc-env=PINGUU_UPDATE_TOKEN_X={}", mask(&token));
    }
}
