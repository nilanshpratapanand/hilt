//! Per-game fixes: list what fits a game, switch each on or off, record whether it worked, and
//! (only if the player opted in) share that with the Hilt report server to build the crowd badge.
//! The logic lives in `hilt_core::{fixes, fixreport, fixtrust}`; this file is the app wiring.

use crate::{
    app::{AppState, GameProfile, hidden, is_running, steam_app_id},
    download_tools::{Result, err},
};
use hilt_core::{
    fixes::{self, Facts, FixCatalog, FixState, Roots, Store},
    fixreport::{self, Consent, Draft, Identity, Queue, Request},
    fixtrust::Outcome,
};
use include_dir::{Dir, include_dir};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State};

static FIXES_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../fixes");
const SERVER: &str = "https://hilt-fixes.nilanshpratapanand.workers.dev";
const POW_BITS: u32 = 18;

fn catalog() -> &'static FixCatalog {
    static C: OnceLock<FixCatalog> = OnceLock::new();
    C.get_or_init(|| {
        let files: Vec<(String, String)> = FIXES_DIR
            .files()
            .filter_map(|f| Some((format!("fixes/{}", f.path().file_name()?.to_string_lossy()), f.contents_utf8()?.to_string())))
            .collect();
        FixCatalog::from_files(files.iter().map(|(p, t)| (p.as_str(), t.as_str()))).unwrap_or_else(|e| {
            log::error!("fix catalog is invalid: {e}");
            FixCatalog::default()
        })
    })
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn share_dir(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().data_dir().map_err(err)?.join("Hilt").join("fixes_share"))
}

fn engine_id(dir: &Path) -> Option<String> {
    let v = serde_json::to_value(hilt_core::detect::engine_of(dir)).ok()?;
    v.as_str().filter(|s| *s != "unknown").map(String::from)
}

fn facts(g: &GameProfile) -> Facts {
    Facts { game_id: g.known_id.clone(), engine: engine_id(&g.dir), steam_app_id: steam_app_id(g), dir: g.dir.clone() }
}

fn roots(app: &AppHandle, g: &GameProfile) -> Roots {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    Roots { game: g.dir.clone(), documents: app.path().document_dir().ok(), local_app_data: env("LOCALAPPDATA"), app_data: env("APPDATA"), program_data: env("PROGRAMDATA") }
}

fn store(app: &AppHandle, st: &AppState, g: &GameProfile) -> Result<Store> {
    let dir = st.game_data(&g.id).join("fixes");
    let _ = app;
    Store::open(&dir, &g.id).map_err(err)
}

/// Short fingerprint of this build of the game, so reports for different builds never mix.
fn build_of(g: &GameProfile) -> String {
    let size = std::fs::metadata(&g.exe).map_or(0, |m| m.len());
    let stamp = (|| -> Option<u32> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(&g.exe).ok()?;
        let mut b = [0u8; 4];
        f.seek(SeekFrom::Start(0x3c)).ok()?;
        f.read_exact(&mut b).ok()?;
        let pe = u32::from_le_bytes(b) as u64;
        f.seek(SeekFrom::Start(pe + 8)).ok()?;
        f.read_exact(&mut b).ok()?;
        Some(u32::from_le_bytes(b))
    })()
    .unwrap_or(0);
    fixreport::build_fingerprint(size, stamp, "")
}

/// GPU vendor and Windows generation, asked once. Only a coarse group like `nvidia-win11` is
/// ever reported.
fn hardware() -> &'static str {
    static H: OnceLock<String> = OnceLock::new();
    H.get_or_init(|| {
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", "(Get-CimInstance Win32_VideoController | Select-Object -First 1 -ExpandProperty Name) + '|' + [Environment]::OSVersion.Version.Build"]);
        hidden(&mut cmd);
        let out = cmd.output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let (gpu, build) = out.split_once('|').unwrap_or(("", ""));
        let os = if build.trim().parse::<u32>().is_ok_and(|b| b >= 22000) { "Windows 11" } else { "Windows 10" };
        fixreport::hw_group(gpu, os)
    })
}

#[derive(Serialize)]
pub struct FixRow {
    #[serde(flatten)]
    fix: fixes::Fix,
    state: FixState,
    /// This player's own latest result on this build of the game.
    mine: Option<Outcome>,
    /// The crowd's verdict from the report server, when it has been fetched.
    crowd: Option<Value>,
}

fn crowd_cache(app: &AppHandle) -> Result<PathBuf> {
    Ok(share_dir(app)?.join("crowd.json"))
}

#[tauri::command]
pub async fn game_fixes(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<Vec<FixRow>> {
    let g = st.game(&id)?;
    let r = roots(&app, &g);
    let build = build_of(&g);
    let queue = Queue::open(&share_dir(&app)?).map_err(err)?;
    let cache: BTreeMap<String, Value> = std::fs::read_to_string(crowd_cache(&app)?).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let cat = catalog();
    let mut rows = Vec::new();
    for f in cat.for_game(&facts(&g)) {
        rows.push(FixRow {
            state: fixes::state(f, &r).map_err(err)?,
            mine: queue.mine(&f.id, &build).map(|e| e.draft.outcome),
            crowd: cache.get(&format!("{}:{}", f.id, build)).cloned(),
            fix: f.clone(),
        });
    }
    Ok(rows)
}

fn find<'a>(fix_id: &str) -> Result<&'a fixes::Fix> {
    catalog().fixes.iter().find(|f| f.id == fix_id).ok_or_else(|| "That fix is no longer in Hilt's list.".to_string())
}

#[tauri::command]
pub async fn fix_set(app: AppHandle, st: State<'_, AppState>, id: String, fix_id: String, on: bool) -> Result<FixState> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game before changing a fix.".into());
    }
    let fix = find(&fix_id)?;
    if !fixes::applies(fix, &facts(&g)) {
        return Err("This fix does not fit this game.".into());
    }
    let r = roots(&app, &g);
    let mut s = store(&app, &st, &g)?;
    let done = if on { fixes::apply(fix, &r, &mut s) } else { fixes::revert(fix, &r, &mut s) };
    done.map_err(err)?;
    fixes::state(fix, &r).map_err(err)
}

/// "Did it work?" The player's answer is kept on this PC always, and queued for sharing only if
/// they turned sharing on.
#[tauri::command]
pub async fn fix_outcome(app: AppHandle, st: State<'_, AppState>, id: String, fix_id: String, outcome: Outcome) -> Result<()> {
    let g = st.game(&id)?;
    let fix = find(&fix_id)?;
    let r = roots(&app, &g);
    let applied_ok = matches!(fixes::state(fix, &r).map_err(err)?, FixState::On);
    let dir = share_dir(&app)?;
    let consent = Consent::load(&dir);
    let draft = Draft {
        fix_id,
        game_id: g.known_id.clone().unwrap_or_else(|| g.id.clone()),
        build: build_of(&g),
        outcome,
        applied_ok,
        // Not measured yet, so this counts as "applied" rather than "applied and played".
        ran_secs: 0,
        hw_group: hardware().to_string(),
        play_hours: 0.0,
    };
    Queue::open(&dir).map_err(err)?.record(draft, &consent, now_ms()).map_err(err)
}

#[tauri::command]
pub async fn fix_sharing(app: AppHandle, enable: Option<bool>) -> Result<bool> {
    let dir = share_dir(&app)?;
    let mut c = Consent::load(&dir);
    if let Some(on) = enable {
        c.share_fix_results = on;
        c.save(&dir).map_err(err)?;
        if !on {
            Queue::open(&dir).map_err(err)?.clear_pending().map_err(err)?;
        }
    }
    Ok(c.share_fix_results)
}

fn send(req: &Request) -> std::result::Result<String, String> {
    let url = format!("{SERVER}{}", req.path);
    let mut r = ureq::post(&url).header("content-type", "application/json");
    if let (Some(i), Some(t), Some(s)) = (&req.install, req.ts, &req.sig) {
        r = r.header("x-hilt-install", i).header("x-hilt-ts", &t.to_string()).header("x-hilt-sig", s);
    }
    let mut resp = r.send(req.body.as_bytes()).map_err(|e| e.to_string())?;
    resp.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// Sends queued results (if sharing is on) and refreshes the crowd verdicts for this game's
/// fixes. Safe to call often; it does nothing offline.
#[tauri::command]
pub async fn fix_sync(app: AppHandle, st: State<'_, AppState>, id: String) -> Result<usize> {
    let g = st.game(&id)?;
    let dir = share_dir(&app)?;
    let fix_ids: Vec<String> = catalog().for_game(&facts(&g)).iter().map(|f| f.id.clone()).collect();
    let build = build_of(&g);
    let cache_path = crowd_cache(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<usize> {
        let consent = Consent::load(&dir);
        let mut sent = 0;
        if consent.share_fix_results {
            let ident = Identity::load_or_create(&dir).map_err(err)?;
            let reg = dir.join("registered");
            if !reg.exists() {
                send(&ident.register_request(POW_BITS))?;
                std::fs::write(&reg, b"1").map_err(err)?;
            }
            let mut q = Queue::open(&dir).map_err(err)?;
            let mut done = Vec::new();
            for (i, req) in q.requests(&ident, &consent, now_ms()) {
                if send(&req).is_ok() {
                    done.push(i);
                }
            }
            sent = done.len();
            q.sent(&done).map_err(err)?;
        }
        let mut cache: BTreeMap<String, Value> = std::fs::read_to_string(&cache_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        for f in fix_ids {
            let url = format!("{SERVER}/v1/fix/{f}?build={build}");
            if let Ok(mut r) = ureq::get(&url).call() {
                if let Ok(v) = r.body_mut().read_json::<Value>() {
                    cache.insert(format!("{f}:{build}"), v);
                }
            }
        }
        std::fs::create_dir_all(cache_path.parent().unwrap()).map_err(err)?;
        std::fs::write(&cache_path, serde_json::to_string(&cache).unwrap()).map_err(err)?;
        Ok(sent)
    })
    .await
    .map_err(err)?
}
