//! Cloud saves: thin Tauri wrappers over `hilt_core::cloudsaves`. The player picks a folder that
//! OneDrive, Google Drive or Dropbox already syncs; Hilt writes backups there and never uploads
//! anything itself. Passphrases are used for the one call and never stored.

use crate::{
    app::{AppState, is_running, steam_app_id},
    download_tools::{LUDUSAVI, Result, err},
};
use hilt_core::{
    cloudsaves::{CandidateView, CloudConfig, Env, Service, StatusView},
    saves::{self, BackupOutcome, GameInfo, SaveRoots, Stamp},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State};

static RECORDINGS: Mutex<Option<HashMap<String, Stamp>>> = Mutex::new(None);

struct Ctx {
    svc: Service,
    roots: SaveRoots,
    info: GameInfo,
    exe: PathBuf,
    data: PathBuf,
    name: String,
    steam: Option<u32>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn ctx(app: &AppHandle, st: &AppState, id: &str) -> Result<Ctx> {
    let g = st.game(id)?;
    let data = app.path().data_dir().map_err(err)?.join("Hilt");
    let env = Env::from_process(app.path().document_dir().ok()).ok_or("Could not find your user profile folder.")?;
    let steam = steam_app_id(&g);
    // Backups are keyed by something that survives uninstalling and re-adding the game: the Steam
    // app id when known, otherwise the title. Hilt's own game id can change on a reinstall.
    let key = steam.map(|s| format!("steam-{s}")).unwrap_or_else(|| {
        let slug: String = g.name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        slug.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
    });
    let info = GameInfo {
        id: key,
        name: g.name.clone(),
        exe_stem: g.exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        publisher: None,
        dir: g.dir.clone(),
        engine: serde_json::to_value(hilt_core::detect::engine_of(&g.dir)).ok().and_then(|v| v.as_str().map(String::from)),
        steam_app_id: steam,
    };
    Ok(Ctx { svc: Service::new(&data), roots: env.roots(), info, exe: g.exe.clone(), data, name: g.name, steam })
}

/// Ludusavi's idea of where this game keeps saves (needs the tool Hilt already downloads for the
/// older backup feature). Any failure just means this layer is skipped.
fn manifest_json(c: &Ctx) -> Option<String> {
    let exe = LUDUSAVI.install(&c.data.join("downloads/tools")).ok()?;
    let root = c.data.join("saves").join(&c.info.id);
    let config = root.join("config");
    std::fs::create_dir_all(&config).ok()?;
    let mut find = crate::saves::command(&exe, &config);
    find.args(["--try-manifest-update", "find", "--api", "--normalized"]);
    if let Some(id) = c.steam {
        find.arg("--steam-id").arg(id.to_string());
    }
    let report = crate::saves::json(find.args(["--", &c.name])).ok()?;
    let title = report["games"].as_object()?.keys().next()?.clone();
    let mut preview = crate::saves::command(&exe, &config);
    preview.args(["--no-manifest-update", "backup", "--preview", "--api", "--path"]).arg(root.join("preview")).args(["--", &title]);
    crate::saves::json(&mut preview).ok().map(|v| v.to_string())
}

#[derive(Serialize)]
pub struct FolderView {
    folder: Option<String>,
    device: String,
    keep: usize,
}

#[tauri::command]
pub async fn cloud_saves_folder(app: AppHandle) -> Result<FolderView> {
    let data = app.path().data_dir().map_err(err)?.join("Hilt");
    let c: CloudConfig = Service::new(&data).config();
    Ok(FolderView { folder: c.folder.map(|p| p.to_string_lossy().into_owned()), device: c.device, keep: c.keep })
}

#[tauri::command]
pub async fn cloud_saves_set_folder(app: AppHandle, folder: String, device: String) -> Result<()> {
    let data = app.path().data_dir().map_err(err)?.join("Hilt");
    Service::new(&data).set_folder(std::path::Path::new(&folder), &device).map_err(err)
}

#[tauri::command]
pub async fn cloud_saves_status(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<StatusView> {
    let c = ctx(&app, &st, &id)?;
    tauri::async_runtime::spawn_blocking(move || c.svc.status(&c.info, &c.roots)).await.map_err(err)
}

#[tauri::command]
pub async fn cloud_saves_detect(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<Vec<CandidateView>> {
    let c = ctx(&app, &st, &id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let manifest = manifest_json(&c);
        c.svc.detect(&c.info, &c.roots, manifest.as_deref(), Vec::new())
    })
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn cloud_saves_set_selection(app: AppHandle, st: State<'_, AppState>, id: String, paths: Vec<String>) -> Result<()> {
    let c = ctx(&app, &st, &id)?;
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    c.svc.set_selection(&c.info, &c.roots, &paths).map_err(err)
}

#[tauri::command]
pub async fn cloud_saves_record_start(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<()> {
    let c = ctx(&app, &st, &id)?;
    let stamp = tauri::async_runtime::spawn_blocking(move || saves::stamp(&c.roots, &c.info.dir)).await.map_err(err)?;
    RECORDINGS.lock().map_err(err)?.get_or_insert_with(HashMap::new).insert(id, stamp);
    Ok(())
}

/// Compares against the stamp taken at record start and returns everything found, with what
/// changed during play at the top.
#[tauri::command]
pub async fn cloud_saves_record_stop(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<Vec<CandidateView>> {
    let c = ctx(&app, &st, &id)?;
    let before = RECORDINGS.lock().map_err(err)?.as_mut().and_then(|m| m.remove(&id)).ok_or("Start recording before you play.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let after = saves::stamp(&c.roots, &c.info.dir);
        let observed = saves::changed(&before, &after, &c.roots, &c.info.dir);
        c.svc.detect(&c.info, &c.roots, None, observed)
    })
    .await
    .map_err(err)
}

#[derive(Serialize)]
pub struct BackupView {
    created: bool,
    id: String,
}

#[tauri::command]
pub async fn cloud_saves_backup(app: AppHandle, st: State<'_, AppState>, id: String, passphrase: Option<String>) -> Result<BackupView> {
    let c = ctx(&app, &st, &id)?;
    if is_running(&c.exe) {
        return Err("Close the game before backing up its saves.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        match c.svc.backup(&c.info, &c.roots, now_ms(), "manual", passphrase.as_deref()).map_err(err)? {
            BackupOutcome::Created(m) => Ok(BackupView { created: true, id: m.id }),
            BackupOutcome::Unchanged(id) => Ok(BackupView { created: false, id }),
        }
    })
    .await
    .map_err(err)?
}

/// Pro: backup after a game closes. Only for games where the player has already picked what to save.
#[tauri::command]
pub async fn cloud_saves_auto_backup(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<bool> {
    crate::account::require_pro(&app)?;
    if !crate::account::auto_backup_on(&app) {
        return Ok(false);
    }
    let c = ctx(&app, &st, &id)?;
    if is_running(&c.exe) {
        return Ok(false);
    }
    tauri::async_runtime::spawn_blocking(move || {
        match c.svc.backup(&c.info, &c.roots, now_ms(), "auto", None).map_err(err)? {
            BackupOutcome::Created(_) => Ok(true),
            BackupOutcome::Unchanged(_) => Ok(false),
        }
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
pub struct RestoreView {
    restored: usize,
    unchanged: usize,
    safety_snapshot: Option<String>,
}

#[tauri::command]
pub async fn cloud_saves_restore(app: AppHandle, st: State<'_, AppState>, id: String, snapshot: String, passphrase: Option<String>) -> Result<RestoreView> {
    let c = ctx(&app, &st, &id)?;
    if is_running(&c.exe) {
        return Err("Close the game before restoring its saves.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let r = c.svc.restore(&c.info, &c.roots, &snapshot, now_ms(), passphrase.as_deref()).map_err(err)?;
        Ok(RestoreView { restored: r.restored, unchanged: r.unchanged, safety_snapshot: r.safety_snapshot })
    })
    .await
    .map_err(err)?
}

/// Games with backups in the cloud folder: (id, name, snapshots). For "get my saves back" after
/// a reinstall, where the game may not be in the library yet.
#[tauri::command]
pub async fn cloud_saves_games(app: AppHandle) -> Result<Vec<(String, String, usize)>> {
    let data = app.path().data_dir().map_err(err)?.join("Hilt");
    Ok(Service::new(&data).backed_up_games())
}
