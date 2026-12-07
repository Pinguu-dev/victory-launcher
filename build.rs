use std::time::{SystemTime, UNIX_EPOCH};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    println!("cargo:rerun-if-changed=update-token.txt");
    println!("cargo:rerun-if-env-changed=PINGUU_UPDATE_TOKEN");
    let token = std::fs::read_to_string("update-token.txt")
        .ok()
        .or_else(|| std::env::var("PINGUU_UPDATE_TOKEN").ok())
        .map(|t| t.trim().to_owned())
        .unwrap_or_default();
    if token.is_empty() {
        return;
    }
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9e37_79b9_7f4a_7c15) ^ u64::from(std::process::id());
    let key: Vec<u8> = (0..32)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 24) as u8
        })
        .collect();
    let masked: Vec<u8> = token.bytes().zip(key.iter().cycle()).map(|(t, k)| t ^ k).collect();
    println!("cargo:rustc-env=PINGUU_UPDATE_TOKEN_X={}", hex(&masked));
    println!("cargo:rustc-env=PINGUU_UPDATE_TOKEN_K={}", hex(&key));
}
