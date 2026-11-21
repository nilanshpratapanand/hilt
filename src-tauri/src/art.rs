//! Game art (cover, hero banner, logo, header) from Steam's public image CDN, by Steam app id.
//! Downloaded once per game into `<data>/art/<appid>/`, then used offline. Fetching only happens
//! when a game page or the library needs art that isn't cached yet.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const CDN: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps";
/// Largest file accepted (hero banners are ~250 KB, 2x covers ~120 KB).
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// (kind, Steam file name, saved name). Order is fallback order inside a kind.
pub const FILES: &[(&str, &str, &str)] = &[
    ("cover", "library_600x900_2x.jpg", "cover.jpg"),
    ("cover", "library_600x900.jpg", "cover.jpg"),
    ("hero", "library_hero.jpg", "hero.jpg"),
    ("logo", "logo.png", "logo.png"),
    ("header", "header.jpg", "header.jpg"),
];

pub fn url(app_id: u32, file: &str) -> String {
    format!("{CDN}/{app_id}/{file}")
}

pub fn dir(data: &Path, app_id: u32) -> PathBuf {
    data.join("art").join(app_id.to_string())
}

/// Marker so a kind Steam doesn't have (404) isn't asked for again on every start.
fn missing_marker(d: &Path, kind: &str) -> PathBuf {
    d.join(format!("{kind}.missing"))
}

fn looks_like_image(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF]) || b.starts_with(b"\x89PNG")
}

/// Download whatever isn't cached yet. Network errors leave things as they are (tried again next
/// time); a 404 is remembered. Returns the folder.
pub fn ensure(data: &Path, app_id: u32) -> PathBuf {
    let d = dir(data, app_id);
    let _ = fs::create_dir_all(&d);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut done_kinds: Vec<&str> = Vec::new();
    for (kind, file, saved) in FILES {
        if done_kinds.contains(kind) || d.join(saved).is_file() || missing_marker(&d, kind).is_file() {
            done_kinds.push(kind);
            continue;
        }
        let Ok(mut resp) = agent.get(&url(app_id, file)).header("User-Agent", "Hilt").call() else { return d };
        let status = resp.status().as_u16();
        if status == 404 {
            // Try the next file of the same kind; mark missing only after the last one.
            let last = !FILES.iter().skip_while(|f| f.1 != *file).skip(1).any(|f| f.0 == *kind);
            if last {
                let _ = fs::write(missing_marker(&d, kind), b"");
            }
            continue;
        }
        if status != 200 {
            continue;
        }
        let mut bytes = Vec::new();
        if resp.body_mut().as_reader().take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_BYTES
            || !looks_like_image(&bytes)
        {
            continue;
        }
        if hilt_core::paths::write_atomic(&d.join(saved), &bytes).is_ok() {
            done_kinds.push(kind);
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_dirs() {
        assert_eq!(url(2050650, "logo.png"), "https://cdn.cloudflare.steamstatic.com/steam/apps/2050650/logo.png");
        assert!(dir(Path::new("D"), 7).ends_with("art/7") || dir(Path::new("D"), 7).ends_with("art\\7"));
        assert!(looks_like_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!looks_like_image(b"<html>"));
    }

    /// Hits Steam's CDN: `cargo test --lib -- --ignored real_art`.
    #[test]
    #[ignore]
    fn real_art() {
        let data = std::env::temp_dir().join("hilt-art-test");
        let d = ensure(&data, 2050650);
        for f in ["cover.jpg", "hero.jpg", "logo.png", "header.jpg"] {
            let n = fs::metadata(d.join(f)).map(|m| m.len()).unwrap_or(0);
            println!("{f} {n} bytes");
            assert!(n > 1000, "{f}");
        }
    }
}
