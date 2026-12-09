//! Installing a mod framework (REFramework for RE Engine games) into a game folder.
//!
//! The framework goes in through `Deployer` like any mod, under a reserved id, so it is
//! backed up, tracked and removed by "Restore game files" the same way.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::deploy::{DeployState, Deployer, Item};
use crate::{Error, Result};

/// Deploy id used for REFramework. Starts with `_` so it can't clash with a library mod id.
pub const REFRAMEWORK_ID: &str = "_framework_reframework";

/// What Hilt installed, saved next to the game's deploy state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Installed {
    /// Release tag the DLL came from, e.g. `nightly-01394-ec6c81f…`, or `local` for a picked zip.
    pub release: String,
    /// SHA-256 of the installed `dinput8.dll`, hex.
    pub sha256: String,
    pub installed_at: u64,
}

/// Copy `dinput8.dll` out of a REFramework zip into `out_dir`. Only that file: the
/// REFramework readme says the other files are for VR and break anti-aliasing otherwise.
/// Prefers the DLL at the zip's root; refuses anything that isn't a PE file.
pub fn extract_reframework_dll(zip_path: &Path, out_dir: &Path) -> Result<PathBuf> {
    let file = File::open(zip_path)?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|e| Error::Archive(e.to_string()))?;
    let mut best: Option<(usize, usize)> = None; // (index, depth)
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| Error::Archive(e.to_string()))?;
        let name = entry.name().map_err(|e| Error::Archive(e.to_string()))?.replace('\\', "/");
        let base = name.rsplit('/').next().unwrap_or("");
        if !entry.is_dir() && base.eq_ignore_ascii_case("dinput8.dll") {
            let depth = name.matches('/').count();
            if best.map(|(_, d)| depth < d).unwrap_or(true) {
                best = Some((i, depth));
            }
        }
    }
    let (idx, _) = best.ok_or_else(|| Error::msg("This zip has no dinput8.dll. Is it a REFramework download?"))?;
    let mut entry = zip.by_index(idx).map_err(|e| Error::Archive(e.to_string()))?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    if bytes.len() < 1024 || &bytes[..2] != b"MZ" {
        return Err(Error::msg("The dinput8.dll in this zip isn't a Windows DLL."));
    }
    fs::create_dir_all(out_dir)?;
    let out = out_dir.join("dinput8.dll");
    fs::write(&out, &bytes)?;
    Ok(out)
}

/// Install REFramework's DLL. An existing `dinput8.dll` (another framework or an older
/// REFramework not installed by Hilt) is backed up and comes back on `uninstall`.
pub fn install(dep: &Deployer, state: &mut DeployState, dll: &Path) -> Result<()> {
    if state.is_installed(REFRAMEWORK_ID) {
        dep.uninstall(state, REFRAMEWORK_ID)?;
    }
    dep.install(state, REFRAMEWORK_ID, &[Item { src: dll.to_path_buf(), target_rel: "dinput8.dll".into() }])
}

pub fn uninstall(dep: &Deployer, state: &mut DeployState) -> Result<()> {
    if !state.is_installed(REFRAMEWORK_ID) {
        return Err(Error::msg("REFramework wasn't installed by Hilt in this game."));
    }
    dep.uninstall(state, REFRAMEWORK_ID)
}

/// Deploy id used for BepInEx (Unity Mono games).
pub const BEPINEX_ID: &str = "_framework_bepinex";
/// The one BepInEx build Hilt installs: 5.x, the line Unity Mono plugins are written for.
/// Pinned by hash so a changed or tampered file is refused.
pub const BEPINEX_VERSION: &str = "5.4.23.5";
pub const BEPINEX_URL: &str =
    "https://github.com/BepInEx/BepInEx/releases/download/v5.4.23.5/BepInEx_win_x64_5.4.23.5.zip";
pub const BEPINEX_SHA256: &str = "82f9878551030f54657792c0740d9d51a09500eeae1fba21106b0c441e6732c4";

/// Unpack every file of a BepInEx zip into `out_dir` and return them as deploy items.
/// Refuses paths that would leave the folder, and zips without BepInEx's loader and core.
pub fn extract_bepinex(zip_path: &Path, out_dir: &Path) -> Result<Vec<Item>> {
    let file = File::open(zip_path)?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|e| Error::Archive(e.to_string()))?;
    if out_dir.exists() {
        fs::remove_dir_all(out_dir)?;
    }
    let mut items = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| Error::Archive(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let rel = entry.enclosed_name().ok_or_else(|| Error::msg("This zip has a file path that leaves its folder."))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let out = out_dir.join(&rel);
        if let Some(p) = out.parent() {
            fs::create_dir_all(p)?;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        fs::write(&out, &bytes)?;
        items.push(Item { src: out, target_rel: rel_str });
    }
    let has = |n: &str| items.iter().any(|i| i.target_rel.eq_ignore_ascii_case(n));
    if !has("winhttp.dll") || !has("BepInEx/core/BepInEx.dll") {
        return Err(Error::msg("This zip isn't BepInEx 5 for Windows (no winhttp.dll or BepInEx/core)."));
    }
    Ok(items)
}

/// Install BepInEx's files. Files already in the game folder are backed up and come back
/// on `uninstall_bepinex`. Folders BepInEx makes when it runs (config, logs) are left alone.
pub fn install_bepinex(dep: &Deployer, state: &mut DeployState, items: &[Item]) -> Result<()> {
    if state.is_installed(BEPINEX_ID) {
        dep.uninstall(state, BEPINEX_ID)?;
    }
    dep.install(state, BEPINEX_ID, items)
}

pub fn uninstall_bepinex(dep: &Deployer, state: &mut DeployState) -> Result<()> {
    if !state.is_installed(BEPINEX_ID) {
        return Err(Error::msg("BepInEx wasn't installed by Hilt in this game."));
    }
    dep.uninstall(state, BEPINEX_ID)
}

/// Lowercase hex SHA-256 of a file.
pub fn sha256_file(p: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut f = File::open(p)?;
    io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fake_dll(tag: u8) -> Vec<u8> {
        let mut v = b"MZ".to_vec();
        v.resize(4096, tag);
        v
    }

    fn make_zip(path: &Path, files: &[(&str, Vec<u8>)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn takes_only_root_dinput8() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("REFramework.zip");
        make_zip(&z, &[
            ("openvr_api.dll", fake_dll(1)),
            ("old/dinput8.dll", fake_dll(2)),
            ("dinput8.dll", fake_dll(3)),
            ("reframework/plugins/x.dll", fake_dll(4)),
        ]);
        let out = extract_reframework_dll(&z, &d.path().join("x")).unwrap();
        assert_eq!(fs::read(&out).unwrap()[100], 3);
        assert_eq!(fs::read_dir(d.path().join("x")).unwrap().count(), 1);
    }

    #[test]
    fn rejects_zip_without_dll_or_with_fake_dll() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("a.zip");
        make_zip(&z, &[("readme.txt", b"hi".to_vec())]);
        assert!(extract_reframework_dll(&z, d.path()).is_err());
        make_zip(&z, &[("dinput8.dll", b"not a dll".to_vec())]);
        assert!(extract_reframework_dll(&z, d.path()).is_err());
    }

    #[test]
    fn install_backs_up_existing_and_uninstall_restores() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("re4.exe"), b"exe").unwrap();
        fs::write(game.join("dinput8.dll"), b"someone else's").unwrap();
        let dll = d.path().join("dinput8.dll");
        fs::write(&dll, fake_dll(9)).unwrap();
        let backups = d.path().join("backups");
        let dep = Deployer { game_dir: &game, backup_root: &backups };
        let mut st = DeployState::default();

        install(&dep, &mut st, &dll).unwrap();
        assert_eq!(fs::read(game.join("dinput8.dll")).unwrap(), fake_dll(9));
        // Reinstall (update) replaces cleanly.
        install(&dep, &mut st, &dll).unwrap();
        uninstall(&dep, &mut st).unwrap();
        assert_eq!(fs::read(game.join("dinput8.dll")).unwrap(), b"someone else's");
        assert!(uninstall(&dep, &mut st).is_err());
    }

    #[test]
    fn bepinex_installs_all_files_and_uninstall_restores() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("BepInEx.zip");
        make_zip(&z, &[
            ("winhttp.dll", fake_dll(1)),
            ("doorstop_config.ini", b"[General]".to_vec()),
            ("BepInEx/core/BepInEx.dll", fake_dll(2)),
            ("BepInEx/core/0Harmony.dll", fake_dll(3)),
        ]);
        let game = d.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("doorstop_config.ini"), b"theirs").unwrap();
        let items = extract_bepinex(&z, &d.path().join("work")).unwrap();
        assert_eq!(items.len(), 4);
        let backups = d.path().join("backups");
        let dep = Deployer { game_dir: &game, backup_root: &backups };
        let mut st = DeployState::default();
        install_bepinex(&dep, &mut st, &items).unwrap();
        assert_eq!(fs::read(game.join("BepInEx/core/0Harmony.dll")).unwrap(), fake_dll(3));
        assert_eq!(fs::read(game.join("doorstop_config.ini")).unwrap(), b"[General]");
        // Something BepInEx writes while running stays.
        fs::create_dir_all(game.join("BepInEx/config")).unwrap();
        fs::write(game.join("BepInEx/config/BepInEx.cfg"), b"cfg").unwrap();
        uninstall_bepinex(&dep, &mut st).unwrap();
        assert!(!game.join("winhttp.dll").exists());
        assert!(!game.join("BepInEx/core/BepInEx.dll").exists());
        assert_eq!(fs::read(game.join("doorstop_config.ini")).unwrap(), b"theirs");
        assert!(game.join("BepInEx/config/BepInEx.cfg").exists());
        assert!(uninstall_bepinex(&dep, &mut st).is_err());
    }

    #[test]
    fn bepinex_rejects_other_zips_and_escaping_paths() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("a.zip");
        make_zip(&z, &[("winhttp.dll", fake_dll(1))]);
        assert!(extract_bepinex(&z, &d.path().join("w")).is_err());
        make_zip(&z, &[("../evil.dll", fake_dll(1)), ("winhttp.dll", fake_dll(1)), ("BepInEx/core/BepInEx.dll", fake_dll(2))]);
        assert!(extract_bepinex(&z, &d.path().join("w")).is_err());
        assert!(!d.path().join("evil.dll").exists());
    }

    #[test]
    fn hash_is_stable() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
