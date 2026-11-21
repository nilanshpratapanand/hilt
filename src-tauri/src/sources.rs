//! Where games are listed outside their own folders: launcher registry keys, Windows' own
//! game list, and the drives to scan. Windows-only; other systems get empty lists.

use hilt_core::detect::{self, Detected, Source};
use std::path::{Path, PathBuf};

/// Steam install folders from the registry, plus the usual default.
pub fn steam_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") {
            if let Ok(p) = k.get_value::<String, _>("SteamPath") {
                out.push(PathBuf::from(p));
            }
        }
        if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\Valve\\Steam") {
            if let Ok(p) = k.get_value::<String, _>("InstallPath") {
                out.push(PathBuf::from(p));
            }
        }
    }
    out.push(PathBuf::from("C:\\Program Files (x86)\\Steam"));
    let mut uniq: Vec<PathBuf> = Vec::new();
    for p in out {
        if p.is_dir() && !uniq.iter().any(|u| hilt_core::games::same_path(u, &p)) {
            uniq.push(p);
        }
    }
    uniq
}

/// GOG Galaxy and the GOG offline installers both write `GOG.com\Games\<id>`.
pub fn gog() -> Vec<Detected> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        if let Ok(games) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\GOG.com\\Games") {
            for id in games.enum_keys().flatten() {
                let Ok(k) = games.open_subkey(&id) else { continue };
                let path: String = k.get_value("path").unwrap_or_default();
                let dir = PathBuf::from(path);
                if !dir.is_dir() {
                    continue;
                }
                let name: Option<String> = k.get_value("gameName").ok();
                let exe: Option<PathBuf> = k.get_value::<String, _>("exe").ok().map(PathBuf::from);
                out.push(detect::describe(&dir, name.as_deref(), exe, Source::Gog));
            }
        }
    }
    out
}

/// Ubisoft Connect installs.
pub fn ubisoft() -> Vec<Detected> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        if let Ok(games) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs") {
            for id in games.enum_keys().flatten() {
                let Ok(k) = games.open_subkey(&id) else { continue };
                let dir = PathBuf::from(k.get_value::<String, _>("InstallDir").unwrap_or_default());
                if dir.is_dir() {
                    out.push(detect::describe(&dir, None, None, Source::Ubisoft));
                }
            }
        }
    }
    out
}

/// Exes Windows itself recognised as games when they ran (Game Bar's list). Covers games
/// started from anywhere, even ones the scan would miss.
pub fn game_bar() -> Vec<Detected> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        if let Ok(children) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("System\\GameConfigStore\\Children") {
            for id in children.enum_keys().flatten() {
                let Ok(k) = children.open_subkey(&id) else { continue };
                let Ok(exe) = k.get_value::<String, _>("MatchedExeFullPath") else { continue };
                let exe = PathBuf::from(exe);
                if !exe.is_file() || is_windows_path(&exe) {
                    continue;
                }
                let dir = game_root_of_exe(&exe);
                out.push(detect::describe(&dir, None, Some(exe), Source::GameBar));
            }
        }
    }
    out
}

fn is_windows_path(p: &Path) -> bool {
    let s = p.to_string_lossy().to_lowercase();
    s.contains("\\windows\\") || s.contains("\\windowsapps\\") || s.contains("\\microsoft\\")
}

/// Unreal's shipping exe lives in `<root>\<Project>\Binaries\Win64`; the game root is three up.
fn game_root_of_exe(exe: &Path) -> PathBuf {
    let dir = exe.parent().unwrap_or(exe).to_path_buf();
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(lower(&dir).as_str(), "win64" | "wingdk" | "win32")
        && dir.parent().map(|p| lower(p) == "binaries").unwrap_or(false)
    {
        if let Some(root) = dir.parent().and_then(Path::parent).and_then(Path::parent) {
            return root.to_path_buf();
        }
    }
    dir
}

/// Every drive letter that exists right now.
pub fn drives() -> Vec<PathBuf> {
    (b'A'..=b'Z').map(|c| PathBuf::from(format!("{}:\\", c as char))).filter(|p| p.is_dir()).collect()
}

/// Steam, Epic, GOG, Ubisoft and Game Bar: all fast (milliseconds).
pub fn fast() -> Vec<Vec<Detected>> {
    let mut steam = Vec::new();
    for root in steam_roots() {
        for lib in detect::steam_libraries(&root) {
            steam.extend(detect::steam_games(&lib));
        }
    }
    let epic = detect::epic_games(Path::new("C:\\ProgramData\\Epic\\EpicGamesLauncher\\Data\\Manifests"));
    vec![steam, epic, gog(), ubisoft(), game_bar()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreal_exe_maps_to_root() {
        let r = game_root_of_exe(Path::new("D:\\Games\\Wukong\\b1\\Binaries\\Win64\\b1-Win64-Shipping.exe"));
        assert_eq!(r, PathBuf::from("D:\\Games\\Wukong"));
        let r = game_root_of_exe(Path::new("C:\\X\\RESIDENT EVIL 4\\re4.exe"));
        assert_eq!(r, PathBuf::from("C:\\X\\RESIDENT EVIL 4"));
    }
}
