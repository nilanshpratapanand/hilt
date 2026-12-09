//! Known games, finding them on disk, and reading what mod tools are installed.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct KnownGame {
    pub id: &'static str,
    pub name: &'static str,
    pub exe: &'static str,
    pub steam_app_id: u32,
}

/// Only games verified on a real install are listed. More RE Engine games come in
/// Phase 5; any other game can still be added by picking its exe.
pub const KNOWN: &[KnownGame] = &[KnownGame {
    id: "onimusha-wots",
    name: "Onimusha: Way of the Sword",
    exe: "OnimushaWotS.exe",
    steam_app_id: 2638890,
}];

pub fn known_by_exe(exe_path: &Path) -> Option<&'static KnownGame> {
    let name = exe_path.file_name()?.to_string_lossy().to_lowercase();
    KNOWN.iter().find(|g| g.exe.to_lowercase() == name)
}

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub known_id: String,
    pub name: String,
    pub exe: PathBuf,
}

const SKIP_DIRS: &[&str] = &[
    "node_modules", ".git", "$recycle.bin", "windows", "appdata", "target", "_storage_",
    "reframework", "natives", "pak_mods", "system volume information",
];

/// Walk `roots` (each with its own depth) looking for known game exes.
pub fn find_known(roots: &[(PathBuf, usize)]) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for (root, depth) in roots {
        if !root.is_dir() {
            continue;
        }
        let walker = walkdir::WalkDir::new(root)
            .max_depth(*depth)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                !(e.file_type().is_dir()
                    && e.depth() > 0
                    && SKIP_DIRS.contains(&e.file_name().to_string_lossy().to_lowercase().as_str()))
            });
        for entry in walker.flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            if let Some(g) = known_by_exe(entry.path()) {
                let exe = entry.into_path();
                if !out.iter().any(|f| same_path(&f.exe, &exe)) {
                    out.push(Found { known_id: g.id.into(), name: g.name.into(), exe });
                }
            }
        }
    }
    out
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().replace('\\', "/").to_lowercase()
        == b.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// Steam library `steamapps/common` folders listed in `libraryfolders.vdf`.
pub fn steam_common_dirs(steam_root: &Path) -> Vec<PathBuf> {
    let vdf = steam_root.join("steamapps").join("libraryfolders.vdf");
    let mut dirs = vec![steam_root.join("steamapps").join("common")];
    if let Ok(text) = fs::read_to_string(vdf) {
        let re = regex::Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
        for c in re.captures_iter(&text) {
            let p = PathBuf::from(c[1].replace("\\\\", "\\")).join("steamapps").join("common");
            if !dirs.iter().any(|d| same_path(d, &p)) {
                dirs.push(p);
            }
        }
    }
    dirs
}

/// Default places to look on this PC.
pub fn default_roots(home: &Path) -> Vec<(PathBuf, usize)> {
    let mut roots = vec![
        (home.join("Desktop"), 4),
        (home.join("Downloads"), 4),
        (home.join("Games"), 3),
    ];
    for drive in ["C", "D", "E", "F"] {
        roots.push((PathBuf::from(format!("{drive}:\\Games")), 3));
        for steam in [format!("{drive}:\\Program Files (x86)\\Steam"), format!("{drive}:\\Steam"), format!("{drive}:\\SteamLibrary")] {
            let steam = PathBuf::from(steam);
            if steam.is_dir() {
                for d in steam_common_dirs(&steam) {
                    roots.push((d, 2));
                }
            }
        }
    }
    roots
}

/// What's installed in the game folder.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Frameworks {
    pub reframework: bool,
    pub reframework_revision: Option<String>,
    pub reshade: bool,
    pub fluffy_version: Option<String>,
    pub vortex_files: usize,
    pub storage_dir: bool,
    pub loose_file_loader: Option<bool>,
    pub load_pak_directory: Option<bool>,
    pub re_engine: bool,
    /// Release tag when Hilt installed REFramework (set by the app, which knows the deploy state).
    pub hilt_reframework: Option<String>,
    /// A Unity game running C# (Mono), where BepInEx plugins work.
    pub unity_mono: bool,
    /// BepInEx 5 is in the folder (its loader `winhttp.dll` and its core).
    pub bepinex: bool,
    /// Version when Hilt installed BepInEx (set by the app).
    pub hilt_bepinex: Option<String>,
}

pub fn frameworks(game_dir: &Path) -> Frameworks {
    let exists = |p: &str| game_dir.join(p).exists();
    let reframework = exists("dinput8.dll") && (exists("reframework") || exists("reframework_revision.txt"));
    let reframework_revision = fs::read_to_string(game_dir.join("reframework_revision.txt"))
        .ok()
        .map(|s| s.trim().chars().take(7).collect::<String>())
        .filter(|s| !s.is_empty());
    let fluffy_version = if exists("Modmanager.exe") {
        fs::read_to_string(game_dir.join("change-log.txt"))
            .ok()
            .and_then(|t| t.lines().next().map(|l| l.split(':').next().unwrap_or("").trim().to_string()))
            .filter(|v| v.starts_with('v'))
            .or_else(|| Some(String::new()))
    } else {
        None
    };
    Frameworks {
        reframework,
        reframework_revision,
        reshade: exists("ReShade.ini") || exists("reshade-shaders"),
        fluffy_version,
        vortex_files: crate::vortex::managed_files(game_dir).len(),
        storage_dir: game_dir.join("_storage_").is_dir(),
        loose_file_loader: crate::refconfig::get_bool(game_dir, crate::refconfig::LOOSE_FILE_LOADER),
        load_pak_directory: crate::refconfig::get_bool(game_dir, crate::refconfig::LOAD_PAK_DIRECTORY),
        re_engine: exists("re_chunk_000.pak"),
        hilt_reframework: None,
        unity_mono: crate::detect::engine_of(game_dir) == crate::detect::Engine::UnityMono,
        bepinex: exists("winhttp.dll") && exists("BepInEx/core/BepInEx.dll"),
        hilt_bepinex: None,
    }
}

/// Fluffy keeps per-game wallpapers and logos in `Games/<code>/Wallpapers|Logo`.
/// Use them as artwork if they exist.
pub fn local_art(game_dir: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut wallpaper = None;
    let mut logo = None;
    let Ok(games) = fs::read_dir(game_dir.join("Games")) else { return (None, None) };
    for g in games.flatten() {
        let pick = |sub: &str| -> Option<PathBuf> {
            fs::read_dir(g.path().join(sub)).ok()?.flatten().map(|e| e.path()).find(|p| {
                matches!(
                    p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(),
                    Some("jpg" | "jpeg" | "png")
                )
            })
        };
        wallpaper = wallpaper.or_else(|| pick("Wallpapers"));
        logo = logo.or_else(|| pick("Logo"));
    }
    (wallpaper, logo)
}

/// Archives sitting in Fluffy's `Games/<code>/Mods` folder.
pub fn fluffy_archives(game_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(games) = fs::read_dir(game_dir.join("Games")) else { return out };
    for g in games.flatten() {
        let Ok(mods) = fs::read_dir(g.path().join("Mods")) else { continue };
        for m in mods.flatten() {
            let p = m.path();
            if p.is_file() && crate::archive::is_supported(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_onimusha_on_desktop_layout() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("Desktop/Onimusha-AnkerGames/Onimusha Way of the Sword");
        fs::create_dir_all(game.join("_storage_")).unwrap();
        fs::write(game.join("OnimushaWotS.exe"), b"").unwrap();
        fs::write(game.join("_storage_/OnimushaWotS.exe"), b"").unwrap();
        let found = find_known(&[(d.path().join("Desktop"), 4)]);
        assert_eq!(found.len(), 1);
        assert!(found[0].exe.ends_with("Onimusha Way of the Sword/OnimushaWotS.exe"));
    }

    #[test]
    fn reads_frameworks() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path();
        fs::create_dir_all(g.join("reframework/plugins")).unwrap();
        fs::write(g.join("dinput8.dll"), b"").unwrap();
        fs::write(g.join("reframework_revision.txt"), "58ce1e8d2a33c95bae1fe5a5d8d811dfa5885111\n").unwrap();
        fs::write(g.join("Modmanager.exe"), b"").unwrap();
        fs::write(g.join("change-log.txt"), "v3.084: (2026-09-22)\n- stuff\n").unwrap();
        fs::write(g.join("re2_fw_config.txt"), "LooseFileLoader_Enabled=false\nIntegrityCheckBypass_LoadPakDirectory=true\n").unwrap();
        let f = frameworks(g);
        assert!(f.reframework);
        assert_eq!(f.reframework_revision.as_deref(), Some("58ce1e8"));
        assert_eq!(f.fluffy_version.as_deref(), Some("v3.084"));
        assert_eq!(f.loose_file_loader, Some(false));
        assert_eq!(f.load_pak_directory, Some(true));
        assert!(!f.reshade);
    }
}
