use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const UPDATE_URL: &str = "https://github.com/Pinguu-dev/pinguu-updates/releases/latest/download/manifest.json";

fn res_entry(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    res.extend([0xff, 0xff]);
    res.extend(kind.to_le_bytes());
    res.extend([0xff, 0xff]);
    res.extend(id.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(flags.to_le_bytes());
    res.extend(0u16.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(data);
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}

fn ico_to_res(ico: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(ico.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(ico.get(at..at + 4)?.try_into().ok()?) as usize);
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return None;
    }
    let count = u16_at(4)?;
    let mut res = Vec::new();
    res_entry(&mut res, 0, 0, 0, &[]);
    let mut group = Vec::new();
    group.extend(0u16.to_le_bytes());
    group.extend(1u16.to_le_bytes());
    group.extend(count.to_le_bytes());
    for index in 0..count {
        let at = 6 + 16 * usize::from(index);
        let (size, offset) = (u32_at(at + 8)?, u32_at(at + 12)?);
        res_entry(&mut res, 3, index + 1, 0x1010, ico.get(offset..offset + size)?);
        group.extend(ico.get(at..at + 4)?);
        group.extend(ico.get(at + 4..at + 8)?);
        group.extend((size as u32).to_le_bytes());
        group.extend((index + 1).to_le_bytes());
    }
    res_entry(&mut res, 14, 1, 0x1030, &group);
    Some(res)
}

fn icon() {
    println!("cargo:rerun-if-changed=assets/pinguu.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = std::fs::read("assets/pinguu.ico").expect("assets/pinguu.ico");
    let res = ico_to_res(&ico).expect("assets/pinguu.ico is not an icon file");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("pinguu-icon.res");
    std::fs::write(&out, res).expect("pinguu-icon.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

fn main() {
    icon();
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
