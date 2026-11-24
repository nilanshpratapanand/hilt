//! Uninstall a game from the library: the store's uninstaller (Steam), the game's own
//! uninstaller (unins000.exe and friends), or the game folder moved to the Recycle Bin.

use crate::{
    app::{AppState, GameProfile, drop_game, is_running, steam_app_id},
    download_tools::{Result, err},
    downloads::Downloads,
};
use serde::Serialize;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};
use tauri::State;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Plan {
    /// Installed by Steam: Steam's own uninstall dialog.
    Steam { app_id: u32 },
    /// The game ships an uninstaller.
    Uninstaller { exe: PathBuf },
    /// Move this folder to the Recycle Bin.
    Folder { path: PathBuf, bytes: u64, download: bool },
}

#[derive(Serialize)]
pub struct UninstallInfo {
    name: String,
    folder: PathBuf,
    plan: Plan,
}

fn under_steamapps(dir: &Path) -> bool {
    let parts: Vec<String> = dir.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    parts.windows(2).any(|w| w[0] == "steamapps" && w[1] == "common")
}

/// An uninstaller next to the game: Inno Setup (unins000.exe), NSIS (uninstall.exe), etc.
pub fn find_uninstaller(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            n.ends_with(".exe") && (n.starts_with("unins") || n == "uninstall.exe" || n == "uninst.exe")
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Folders that must never be deleted as "the game folder", even if a game points there.
pub fn protected(dir: &Path) -> bool {
    let normal: Vec<String> = dir
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase().trim_end_matches(['\\', '/']).to_string())
        .filter(|s| !s.is_empty())
        .collect();
    // Drive root or one level below it (C:\Games, D:\SteamLibrary ...).
    if normal.len() <= 2 || dir.components().any(|c| matches!(c, Component::ParentDir)) {
        return true;
    }
    let last = normal.last().map(String::as_str).unwrap_or("");
    let bad_names = [
        "windows", "program files", "program files (x86)", "programdata", "users", "desktop", "documents",
        "downloads", "appdata", "local", "roaming", "steamapps", "common", "steamlibrary", "games", "epic games",
        "gog games", "onedrive", "pictures", "music", "videos", "hilt",
    ];
    if bad_names.contains(&last) {
        return true;
    }
    // C:\Users\<name>
    normal.len() == 3 && normal[1] == "users"
}

fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.path().symlink_metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else {
                total += m.len();
            }
        }
    }
    total
}

/// Folder to remove: the whole Hilt download (archives + extracted game) when Hilt downloaded
/// it, else the game folder.
fn target(g: &GameProfile, dl: &Downloads) -> (PathBuf, bool) {
    if let Some((_, folder)) = dl.job_for_game(&g.id)
        && g.dir.starts_with(&folder)
    {
        return (folder, true);
    }
    (g.dir.clone(), false)
}

pub fn plan_for(g: &GameProfile, dl: &Downloads) -> Plan {
    if under_steamapps(&g.dir)
        && let Some(app_id) = steam_app_id(g)
    {
        return Plan::Steam { app_id };
    }
    if let Some(exe) = find_uninstaller(&g.dir) {
        return Plan::Uninstaller { exe };
    }
    let (path, download) = target(g, dl);
    Plan::Folder { bytes: folder_size(&path), path, download }
}

#[tauri::command]
pub async fn uninstall_info(st: State<'_, AppState>, dl: State<'_, Downloads>, id: String) -> Result<UninstallInfo> {
    let g = st.game(&id)?;
    Ok(UninstallInfo { name: g.name.clone(), folder: g.dir.clone(), plan: plan_for(&g, &dl) })
}

#[cfg(windows)]
fn recycle(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };
    // Recycle Bin, no second "are you sure" (Hilt already asked), but Windows still warns
    // before anything too big for the bin would be deleted for good (FOF_WANTNUKEWARNING).
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if op.fAnyOperationsAborted != 0 || path.exists() {
        return Err(if rc == 0 || op.fAnyOperationsAborted != 0 {
            "Uninstall cancelled. The folder is still there.".into()
        } else {
            format!("Windows couldn't move the folder to the Recycle Bin (code {rc}). Close anything using its files and try again.")
        });
    }
    Ok(())
}
#[cfg(not(windows))]
fn recycle(_: &Path) -> Result<()> {
    Err("Uninstall is only supported on Windows.".into())
}

/// Returns what happened, as a sentence for the user.
#[tauri::command]
pub async fn uninstall_game(app: tauri::AppHandle, id: String) -> Result<String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let dl = app.state::<Downloads>();
        let g = st.game(&id)?;
        if is_running(&g.exe) {
            return Err(format!("Close {} first.", g.name));
        }
        match plan_for(&g, &dl) {
            Plan::Steam { app_id } => {
                Command::new("explorer").arg(format!("steam://uninstall/{app_id}")).spawn().map_err(err)?;
                Ok("Steam is asking to confirm. Hilt drops the game from the library once Steam has removed it.".into())
            }
            Plan::Uninstaller { exe } => {
                let status = Command::new(&exe).current_dir(exe.parent().unwrap_or(Path::new("."))).status().map_err(|e| format!("Couldn't start the uninstaller: {e}"))?;
                if g.exe.exists() {
                    return Err(if status.success() { "The uninstaller finished but the game is still there.".into() } else { "Uninstall cancelled.".into() });
                }
                drop_game(&st, &id)?;
                Ok(format!("{} uninstalled.", g.name))
            }
            Plan::Folder { path, download, .. } => {
                if protected(&path) || !g.exe.starts_with(&path) {
                    return Err(format!("Hilt won't delete {} because it isn't only this game's folder. Remove the files yourself, then remove the game from Hilt.", path.display()));
                }
                recycle(&path)?;
                if download
                    && let Some((job, _)) = dl.job_for_game(&id)
                {
                    let _ = dl.forget_job(&job);
                }
                drop_game(&st, &id)?;
                Ok(format!("{} moved to the Recycle Bin.", g.name))
            }
        }
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protects_broad_folders() {
        for p in [r"C:\", r"C:\Games", r"D:\SteamLibrary", r"C:\Users\Nilansh", r"C:\Users\Nilansh\Desktop", r"C:\Program Files", r"C:\Users\Nilansh\Downloads", r"E:\x\steamapps\common", r"C:\Games\..\Windows"] {
            assert!(protected(Path::new(p)), "{p}");
        }
        for p in [r"C:\Games\Hollow Knight", r"C:\Users\Nilansh\Desktop\Sekiro", r"C:\Users\Nilansh\Downloads\Hilt\celeste-1a2b3c4d"] {
            assert!(!protected(Path::new(p)), "{p}");
        }
    }
    #[test]
    fn steam_paths_and_uninstallers() {
        assert!(under_steamapps(Path::new(r"D:\SteamLibrary\steamapps\common\Sekiro")));
        assert!(!under_steamapps(Path::new(r"C:\Games\Sekiro")));
        let d = tempfile::tempdir().unwrap();
        assert_eq!(find_uninstaller(d.path()), None);
        fs::write(d.path().join("game.exe"), b"").unwrap();
        fs::write(d.path().join("unins000.exe"), b"").unwrap();
        assert_eq!(find_uninstaller(d.path()).unwrap().file_name().unwrap(), "unins000.exe");
    }
}
