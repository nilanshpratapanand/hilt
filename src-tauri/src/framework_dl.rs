//! Getting REFramework: latest nightly from praydog's GitHub, checked against the SHA-256
//! GitHub publishes for the asset, cached under Hilt's data folder.
//! This and the update check are the only network calls Hilt makes, and only on a click.

use serde::Deserialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const RELEASES: &str = "https://api.github.com/repos/praydog/REFramework-nightly/releases/latest";
/// Since late 2026 one zip works for every supported RE Engine game.
const ASSET: &str = "REFramework.zip";
/// Real downloads are a few MB; anything bigger is refused.
const MAX_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    /// `sha256:<hex>`; GitHub fills this for assets uploaded since mid-2025.
    digest: Option<String>,
}

pub struct Downloaded {
    pub zip: PathBuf,
    pub release: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .into()
}

/// Download (or reuse the cached copy of) the latest REFramework.zip into `cache_dir`.
pub fn latest(cache_dir: &Path) -> Result<Downloaded, String> {
    let a = agent();
    let rel: Release = a
        .get(RELEASES)
        .header("User-Agent", "Hilt")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Couldn't reach GitHub ({e}). Check your internet, or pick a REFramework zip you downloaded."))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("GitHub sent something unexpected: {e}"))?;
    let asset = rel
        .assets
        .iter()
        .find(|x| x.name.eq_ignore_ascii_case(ASSET))
        .ok_or_else(|| format!("The latest REFramework release ({}) has no {ASSET}.", rel.tag_name))?;
    if asset.size > MAX_BYTES {
        return Err("The REFramework download is unexpectedly large, so Hilt stopped.".into());
    }
    let want = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_lowercase);

    fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let safe_tag: String = rel.tag_name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
    let path = cache_dir.join(format!("REFramework-{safe_tag}.zip"));
    if path.is_file() && matches_hash(&path, want.as_deref()) {
        return Ok(Downloaded { zip: path, release: rel.tag_name });
    }

    let mut resp = a
        .get(&asset.browser_download_url)
        .header("User-Agent", "Hilt")
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Download failed: {e}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("The REFramework download is unexpectedly large, so Hilt stopped.".into());
    }
    let tmp = path.with_extension("part");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if !matches_hash(&tmp, want.as_deref()) {
        let _ = fs::remove_file(&tmp);
        return Err("The downloaded REFramework didn't match the checksum GitHub lists, so it wasn't used.".into());
    }
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(Downloaded { zip: path, release: rel.tag_name })
}

/// Download (or reuse) the one BepInEx build Hilt installs, refused unless it matches the
/// pinned SHA-256.
pub fn bepinex(cache_dir: &Path) -> Result<PathBuf, String> {
    use hilt_core::framework::{BEPINEX_SHA256, BEPINEX_URL, BEPINEX_VERSION};
    fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let path = cache_dir.join(format!("BepInEx_win_x64_{BEPINEX_VERSION}.zip"));
    if path.is_file() && matches_hash(&path, Some(BEPINEX_SHA256)) {
        return Ok(path);
    }
    let mut resp = agent()
        .get(BEPINEX_URL)
        .header("User-Agent", "Hilt")
        .call()
        .map_err(|e| format!("Couldn't download BepInEx ({e}). Check your internet and try again."))?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Download failed: {e}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("The BepInEx download is unexpectedly large, so Hilt stopped.".into());
    }
    let tmp = path.with_extension("part");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if !matches_hash(&tmp, Some(BEPINEX_SHA256)) {
        let _ = fs::remove_file(&tmp);
        return Err("The BepInEx download didn't match the expected checksum, so it wasn't used.".into());
    }
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// True when there's no published hash to compare, or the file matches it.
fn matches_hash(p: &Path, want: Option<&str>) -> bool {
    match want {
        None => true,
        Some(w) => hilt_core::framework::sha256_file(p).map(|h| h == w).unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    /// Hits GitHub. Run on request: `cargo test --lib -- --ignored real_download`.
    #[test]
    #[ignore]
    fn real_download() {
        let d = std::env::temp_dir().join("hilt-ref-test");
        let got = super::latest(&d).expect("download");
        println!("release {} -> {}", got.release, got.zip.display());
        let dll = hilt_core::framework::extract_reframework_dll(&got.zip, &d.join("out")).expect("dll in zip");
        println!("dinput8.dll {} bytes, sha256 {}", std::fs::metadata(&dll).unwrap().len(), hilt_core::framework::sha256_file(&dll).unwrap());
        // Second call reuses the cached zip.
        let again = super::latest(&d).expect("cached");
        assert_eq!(again.zip, got.zip);
    }

    /// Hits GitHub. `cargo test --lib -- --ignored real_bepinex`.
    #[test]
    #[ignore]
    fn real_bepinex() {
        let d = std::env::temp_dir().join("hilt-bepinex-test");
        let zip = super::bepinex(&d).expect("download");
        let items = hilt_core::framework::extract_bepinex(&zip, &d.join("out")).expect("BepInEx zip");
        println!("{} files", items.len());
        assert_eq!(super::bepinex(&d).expect("cached"), zip);
    }
}
