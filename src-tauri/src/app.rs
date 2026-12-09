//! Tauri commands. Thin layer: all file logic is in `hilt-core`.

use base64::Engine;
use hilt_core::analyze::Kind;
use hilt_core::deploy::{Conflict, DeployState, Deployer, Item};
use hilt_core::detect;
use hilt_core::games::{self, Frameworks};
use hilt_core::library::{self, Library, LibraryMod};
use hilt_core::{framework, paths, refconfig, reshade, vortex};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::webview::DownloadEvent;
use tauri::{AppHandle, Emitter, State};

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------- settings ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameProfile {
    pub id: String,
    pub name: String,
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub known_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Settings {
    games: Vec<GameProfile>,
    selected: Option<String>,
}

pub struct AppState {
    data_dir: PathBuf,
    settings: Mutex<Settings>,
    /// Set by `cancel_detect` to stop a running drive scan.
    scan_cancel: Arc<AtomicBool>,
}

impl AppState {
    pub fn load(data_dir: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&data_dir)?;
        let settings = std::fs::read(data_dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Ok(AppState { data_dir, settings: Mutex::new(settings), scan_cancel: Arc::new(AtomicBool::new(false)) })
    }

    fn save(&self, s: &Settings) -> Res<()> {
        paths::write_atomic(&self.data_dir.join("settings.json"), &serde_json::to_vec_pretty(s).map_err(err)?)
            .map_err(err)
    }

    /// Every game in the library (for the memory-engine watcher).
    pub fn games(&self) -> Vec<GameProfile> {
        self.settings.lock().unwrap().games.clone()
    }

    pub(crate) fn game(&self, id: &str) -> Res<GameProfile> {
        self.settings
            .lock()
            .unwrap()
            .games
            .iter()
            .find(|g| g.id == id)
            .cloned()
            .ok_or_else(|| "That game isn't in Hilt any more.".to_string())
    }

    pub(crate) fn rebase_game(&self, id: &str, old: &Path, new: &Path) -> Res<()> {
        let mut settings = self.settings.lock().unwrap();
        let mut next = settings.clone();
        let game = next.games.iter_mut().find(|g|g.id==id).ok_or("This game is no longer in the library.")?;
        if game.exe.starts_with(new) { return Ok(()); }
        let rel=game.exe.strip_prefix(old).map_err(|_|"Only installations managed by this download can be relocated.")?;
        let exe=new.join(rel);
        if !exe.is_file(){return Err("The relocated game executable is missing.".into());}
        game.dir=exe.parent().ok_or("Invalid game path.")?.into();
        game.exe=exe;
        self.save(&next)?;
        *settings=next;
        Ok(())
    }

    /// Hilt's own data folder (%APPDATA%\Hilt).
    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn game_data(&self, id: &str) -> PathBuf {
        self.data_dir.join("games").join(id)
    }

    fn library(&self, id: &str) -> Library {
        Library::new(self.game_data(id).join("library"))
    }

    pub(crate) fn state_path(&self, id: &str) -> PathBuf {
        self.game_data(id).join("state.json")
    }

    pub(crate) fn backups(&self, id: &str) -> PathBuf {
        self.game_data(id).join("backups")
    }
}

// ---------- helpers ----------

#[cfg(windows)]
pub(crate) fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
pub(crate) fn hidden(cmd: &mut Command) -> &mut Command {
    cmd
}

#[cfg(windows)]
pub(crate) fn is_running(exe: &Path) -> bool {
    hilt_core::process::game_is_running(exe)
}

#[cfg(not(windows))]
pub(crate) fn is_running(_: &Path) -> bool {
    false
}

fn data_url(path: &Path, max_bytes: u64) -> Option<String> {
    let md = std::fs::metadata(path).ok()?;
    if md.len() > max_bytes {
        return None;
    }
    let mime = match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => return None,
    };
    let bytes = std::fs::read(path).ok()?;
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

pub(crate) fn open_in_explorer(path: &Path) -> Res<()> {
    let mut cmd = Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" });
    cmd.arg(path).spawn().map_err(err)?;
    Ok(())
}

// ---------- views ----------

#[derive(Serialize)]
pub struct GameSummary {
    id: String,
    name: String,
    dir: String,
    mods: usize,
    enabled: usize,
}

#[derive(Serialize)]
pub struct Overview {
    games: Vec<GameSummary>,
    selected: Option<String>,
}

#[derive(Serialize)]
pub struct ModView {
    id: String,
    name: String,
    version: Option<String>,
    author: Option<String>,
    description: Option<String>,
    category: Option<String>,
    nexus_id: Option<u32>,
    source: String,
    kinds: Vec<Kind>,
    kind_label: String,
    group: &'static str,
    enabled: bool,
    files: Vec<String>,
    /// Plain-language warnings shown on the row and in the side card.
    warnings: Vec<String>,
    /// Paths that would be (or are) overwritten.
    conflicts: Vec<String>,
    options: Vec<String>,
    option: Option<String>,
    needs_option: bool,
    screenshot: Option<String>,
}

#[derive(Serialize)]
pub struct GameView {
    id: String,
    name: String,
    dir: String,
    exe: String,
    running: bool,
    frameworks: Frameworks,
    mod_sources: Vec<ModSource>,
    mods: Vec<ModView>,
}

fn group_of(kinds: &[Kind]) -> &'static str {
    if kinds.iter().any(|k| matches!(k, Kind::RefPlugin | Kind::RefScript)) {
        "reframework"
    } else if kinds.contains(&Kind::Pak) {
        "pak"
    } else if kinds.contains(&Kind::Natives) {
        "natives"
    } else if kinds.contains(&Kind::RefData) {
        "reframework"
    } else {
        "other"
    }
}

fn label_of(kinds: &[Kind]) -> String {
    let main = [Kind::RefPlugin, Kind::RefScript, Kind::Pak, Kind::Natives, Kind::RootDll, Kind::RefData, Kind::Loose]
        .into_iter()
        .find(|k| kinds.contains(k));
    main.map(|k| k.label().to_string()).unwrap_or_else(|| "Mod".into())
}

/// The install plan for this mod in this game's layout.
fn plan_mod(lib: &Library, m: &LibraryMod, game_dir: &std::path::Path, has_storage: bool) -> hilt_core::Result<hilt_core::analyze::Analysis> {
    let mut a = lib.analysis(m, has_storage)?;
    if game_dir.join("BepInEx").is_dir() {
        hilt_core::analyze::for_bepinex(&mut a, &m.id);
    }
    Ok(a)
}

fn items_for(lib: &Library, m: &LibraryMod, files: &[hilt_core::analyze::PlannedFile]) -> Vec<Item> {
    let root = lib.files_dir(&m.id);
    files.iter().map(|f| Item { src: paths::join(&root, &f.src_rel), target_rel: f.target_rel.clone() }).collect()
}

fn build_game_view(st: &AppState, g: &GameProfile) -> Res<GameView> {
    let fw = frameworks_of(st, g);
    let lib = st.library(&g.id);
    let state = DeployState::load(&st.state_path(&g.id)).map_err(err)?;
    let backups = st.backups(&g.id);
    let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
    let vortex_set = vortex::managed_files(&g.dir);
    let mut mods = Vec::new();

    for m in lib.list().map_err(err)? {
        let a = plan_mod(&lib, &m, &g.dir, fw.storage_dir).map_err(err)?;
        let kinds = a.kinds();
        let enabled = state.is_installed(&m.id);
        let mut warnings = Vec::new();
        let mut conflicts = Vec::new();
        let needs_option = !a.options.is_empty() && m.option.is_none();

        if needs_option {
            warnings.push("This mod has several versions. Pick one before turning it on.".into());
        }
        if kinds.iter().any(|k| matches!(k, Kind::RefPlugin | Kind::RefScript | Kind::RefData)) && !fw.reframework {
            warnings.push("Needs REFramework, which isn't installed in this game folder.".into());
        }
        if kinds.contains(&Kind::Natives) && fw.loose_file_loader != Some(true) {
            warnings.push("Needs REFramework's Loose File Loader. Turn it on under Game status.".into());
        }
        if kinds.contains(&Kind::Pak) && fw.load_pak_directory == Some(false) {
            warnings.push("Needs REFramework's \"Load PAK folder\" setting. Turn it on under Game status.".into());
        }
        if a.guessed {
            warnings.push("Unknown layout. Files will be copied into the game folder as they are in the archive.".into());
        }

        let files: Vec<String> = if enabled {
            state.mods.get(&m.id).map(|i| i.files.clone()).unwrap_or_default()
        } else {
            a.files.iter().map(|f| f.target_rel.clone()).collect()
        };

        if enabled {
            let changed = dep.verify(&state, &m.id);
            if !changed.is_empty() {
                warnings.push(format!("{} file(s) were changed or deleted outside Hilt. Turn the mod off and on to repair.", changed.len()));
            }
            for f in &files {
                if let Some(owner) = state.owner(f)
                    && owner != m.id {
                        conflicts.push(format!("{f} (covered by {owner})"));
                    }
            }
        } else if !needs_option {
            for c in dep.check(&state, &items_for(&lib, &m, &a.files), &vortex_set) {
                conflicts.push(match c {
                    Conflict::OtherMod { rel, mod_id } => format!("{rel} (from {mod_id})"),
                    Conflict::ExistingFile { rel, vortex: true } => format!("{rel} (managed by Vortex)"),
                    Conflict::ExistingFile { rel, vortex: false } => format!("{rel} (already in game folder)"),
                });
            }
        }

        let screenshot = m
            .screenshot
            .as_ref()
            .and_then(|s| data_url(&paths::join(&lib.files_dir(&m.id), s), 4 * 1024 * 1024));

        mods.push(ModView {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            category: m.category.clone(),
            nexus_id: m.nexus_id,
            source: m.source.clone(),
            kind_label: label_of(&kinds),
            group: group_of(&kinds),
            kinds,
            enabled,
            files,
            warnings,
            conflicts,
            options: a.options.clone(),
            option: m.option.clone(),
            needs_option,
            screenshot,
        });
    }

    Ok(GameView {
        id: g.id.clone(),
        name: g.name.clone(),
        dir: g.dir.to_string_lossy().into_owned(),
        exe: g.exe.to_string_lossy().into_owned(),
        running: is_running(&g.exe),
        frameworks: fw,
        mod_sources: mod_sources(&g),
        mods,
    })
}

// ---------- commands ----------

#[tauri::command]
pub async fn overview(st: State<'_, AppState>) -> Res<Overview> {
    prune_missing(&st)?;
    let s = st.settings.lock().unwrap().clone();
    let games = s
        .games
        .iter()
        .map(|g| {
            let mods = st.library(&g.id).list().map(|l| l.len()).unwrap_or(0);
            let enabled = DeployState::load(&st.state_path(&g.id)).map(|s| user_mods(&s)).unwrap_or(0);
            GameSummary { id: g.id.clone(), name: g.name.clone(), dir: g.dir.to_string_lossy().into_owned(), mods, enabled }
        })
        .collect();
    Ok(Overview { games, selected: s.selected })
}

#[tauri::command]
pub async fn select_game(st: State<'_, AppState>, id: Option<String>) -> Res<()> {
    let mut s = st.settings.lock().unwrap();
    s.selected = id;
    st.save(&s)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    name: String,
    /// Empty when no exe was found in the folder (it can't be added until one is picked).
    exe: String,
    dir: String,
    engine: detect::Engine,
    sources: Vec<detect::Source>,
    steam_app_id: Option<u32>,
    anti_cheat: Vec<String>,
    added: bool,
}

/// Result of the last full drive scan, so the next start doesn't have to repeat it.
const DETECT_CACHE: &str = "detect.json";

#[derive(Clone, Serialize)]
struct ScanProgress {
    dirs: u64,
    found: usize,
}

/// Finds games from store manifests and the registry every time (fast), plus a scan of every
/// drive. The scan runs when `rescan` is true or no saved scan exists; otherwise the saved
/// scan is reused, minus folders that have since gone. While scanning it emits
/// `detect-progress`. A cancelled scan returns what it found so far and isn't saved.
#[tauri::command]
pub async fn detect_games(app: AppHandle, st: State<'_, AppState>, rescan: Option<bool>) -> Res<Vec<Detected>> {
    let cache = st.data_dir.join(DETECT_CACHE);
    let rescan = rescan.unwrap_or(false);
    let cancel = st.scan_cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    let all = tauri::async_runtime::spawn_blocking(move || {
        let cached: Option<Vec<detect::Detected>> = if rescan {
            None
        } else {
            std::fs::read(&cache).ok().and_then(|b| serde_json::from_slice(&b).ok())
        };
        let scanned = match cached {
            Some(list) => list.into_iter().filter(|d| d.dir.is_dir()).collect(),
            None => {
                let list = detect::scan(&crate::sources::drives(), &cancel, |p| {
                    let _ = app.emit("detect-progress", ScanProgress { dirs: p.dirs, found: p.found });
                });
                if !cancel.load(Ordering::SeqCst)
                    && let Ok(bytes) = serde_json::to_vec_pretty(&list) {
                        let _ = paths::write_atomic(&cache, &bytes);
                    }
                list
            }
        };
        let mut lists = crate::sources::fast();
        lists.push(scanned);
        detect::merge(lists)
    })
    .await
    .map_err(err)?;
    let s = st.settings.lock().unwrap();
    Ok(all
        .into_iter()
        .map(|d| Detected {
            added: d.exe.as_ref().map(|e| s.games.iter().any(|g| games::same_path(&g.exe, e))).unwrap_or(false)
                || s.games.iter().any(|g| games::same_path(&g.dir, &d.dir)),
            exe: d.exe.map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
            dir: d.dir.to_string_lossy().into_owned(),
            name: d.name,
            engine: d.engine,
            sources: d.sources,
            steam_app_id: d.steam_app_id,
            anti_cheat: d.anti_cheat,
        })
        .collect())
}

/// Stops a running drive scan after the folder it is reading.
#[tauri::command]
pub fn cancel_detect(st: State<'_, AppState>) {
    st.scan_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn add_game(st: State<'_, AppState>, exe: String, name: Option<String>) -> Res<String> {
    register_game(&st, PathBuf::from(exe), name, true)
}

pub(crate) fn register_game(st: &AppState, exe: PathBuf, name: Option<String>, select: bool) -> Res<String> {
    let is_exe = exe.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false);
    if !is_exe || !exe.is_file() {
        return Err("Pick the game's .exe file.".into());
    }
    let dir = exe.parent().ok_or("Bad path")?.to_path_buf();
    let mut s = st.settings.lock().unwrap();
    if let Some(g) = s.games.iter().find(|g| games::same_path(&g.exe, &exe)) {
        let id = g.id.clone();
        if select || s.selected.is_none() { s.selected = Some(id.clone()); }
        st.save(&s)?;
        return Ok(id);
    }
    let known = games::known_by_exe(&exe);
    // Known game > name from detection (store or folder) > the game folder's name > the exe's name.
    let name = known
        .map(|k| k.name.to_string())
        .or(name.filter(|n| !n.trim().is_empty()))
        .or_else(|| crate::identity::installation_title(&exe))
        .or_else(|| {
            let d = detect::describe(&dir, None, Some(exe.clone()), detect::Source::Manual);
            (d.engine != detect::Engine::Unknown).then_some(d.name)
        })
        .unwrap_or_else(|| exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Game".into()));
    let base = known.map(|k| k.id.to_string()).unwrap_or_else(|| library::slug(&name));
    let mut id = base.clone();
    let mut n = 2;
    while s.games.iter().any(|g| g.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    s.games.push(GameProfile { id: id.clone(), name, exe, dir, known_id: known.map(|k| k.id.to_string()) });
    if select || s.selected.is_none() { s.selected = Some(id.clone()); }
    st.save(&s)?;
    Ok(id)
}

#[tauri::command]
pub async fn identify_game(st: State<'_, AppState>, id: String) -> Res<String> {
    let g = st.game(&id)?;
    let local = games::known_by_exe(&g.exe).map(|k| k.name.to_string())
        .or_else(|| crate::identity::installation_title(&g.exe));
    let title = match local {
        Some(name) => name,
        None => {
            let (cache, app_id) = identity_cache(&st, &g);
            let query = crate::identity::lookup_title(&g.name);
            tauri::async_runtime::spawn_blocking(move || crate::identity::resolve(&cache, &query, app_id))
                .await.map_err(err)?.name.ok_or("No matching game title found.")?
        }
    };
    let mut settings = st.settings.lock().unwrap();
    let game = settings.games.iter_mut().find(|game| game.id == id).ok_or("Game removed")?;
    game.name = title.clone();
    st.save(&settings)?;
    Ok(title)
}

#[tauri::command]
pub async fn remove_game(st: State<'_, AppState>, id: String) -> Res<()> {
    let state = DeployState::load(&st.state_path(&id)).map_err(err)?;
    if user_mods(&state) > 0 {
        return Err("Turn off all of this game's mods first, so its folder is left clean.".into());
    }
    if state.is_installed(framework::REFRAMEWORK_ID) {
        return Err("Hilt installed REFramework in this game. Remove it under Game status first, so the folder is left as it was.".into());
    }
    if state.is_installed(framework::BEPINEX_ID) {
        return Err("Hilt installed BepInEx in this game. Remove it under Game status first, so the folder is left as it was.".into());
    }
    if state.is_installed(reshade::RESHADE_ID) {
        return Err("Hilt installed ReShade in this game. Remove it on the Looks tab first, so the folder is left as it was.".into());
    }
    let mut s = st.settings.lock().unwrap();
    s.games.retain(|g| g.id != id);
    if s.selected.as_deref() == Some(id.as_str()) {
        s.selected = s.games.first().map(|g| g.id.clone());
    }
    st.save(&s)
}

/// Take a game out of the library without the clean-folder checks (its files are going away).
pub(crate) fn drop_game(st: &AppState, id: &str) -> Res<()> {
    let mut s = st.settings.lock().unwrap();
    s.games.retain(|g| g.id != id);
    if s.selected.as_deref() == Some(id) {
        s.selected = s.games.first().map(|g| g.id.clone());
    }
    st.save(&s)
}

/// A game whose folder was deleted (or uninstalled) is dropped from the library. A game on a
/// drive that isn't there right now (unplugged USB disk) is kept, so it comes back with the drive.
fn gone(dir: &Path) -> bool {
    if dir.exists() {
        return false;
    }
    // "C:\Games\X" -> "C:\". A path with no drive can't be on a missing drive.
    let drive: PathBuf = dir
        .components()
        .take_while(|c| matches!(c, std::path::Component::Prefix(_) | std::path::Component::RootDir))
        .collect();
    drive.as_os_str().is_empty() || drive.exists()
}

fn prune_missing(st: &AppState) -> Res<()> {
    let mut s = st.settings.lock().unwrap();
    let before = s.games.len();
    s.games.retain(|g| !gone(&g.dir));
    if s.games.len() == before {
        return Ok(());
    }
    if s.selected.as_ref().is_some_and(|id| !s.games.iter().any(|g| &g.id == id)) {
        s.selected = s.games.first().map(|g| g.id.clone());
    }
    st.save(&s)
}

/// What startup recovery did for one game.
#[derive(serde::Serialize)]
pub struct RecoveryNote {
    pub game: String,
    pub mod_id: String,
    pub restored: usize,
    pub removed: usize,
    pub problems: Vec<String>,
}

/// Undo any install that was cut off (crash, power loss, killed process) before it was saved, and
/// drop journals of installs that did finish. Runs once at startup; does nothing when all is well.
#[tauri::command]
pub async fn recover_installs(st: State<'_, AppState>) -> Res<Vec<RecoveryNote>> {
    let games = st.settings.lock().unwrap().games.clone();
    let mut notes = Vec::new();
    for g in games {
        if is_running(&g.exe) {
            continue; // files may be in use; try again next start
        }
        let state = DeployState::load(&st.state_path(&g.id)).map_err(err)?;
        let backups = st.backups(&g.id);
        let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
        match dep.recover(&state) {
            Ok(Some(r)) => notes.push(RecoveryNote {
                game: g.name.clone(),
                mod_id: r.mod_id,
                restored: r.restored,
                removed: r.removed,
                problems: r.problems,
            }),
            Ok(None) => {}
            Err(e) => notes.push(RecoveryNote {
                game: g.name.clone(),
                mod_id: String::new(),
                restored: 0,
                removed: 0,
                problems: vec![e.to_string()],
            }),
        }
    }
    Ok(notes)
}

/// Mods the user turned on. Frameworks Hilt installed (ids starting with `_`) don't count.
fn user_mods(s: &DeployState) -> usize {
    s.mods.keys().filter(|k| !k.starts_with('_')).count()
}

/// What Hilt saved about the REFramework it installed in a game.
fn framework_record(st: &AppState, id: &str) -> PathBuf {
    st.game_data(id).join("reframework.json")
}

/// Frameworks in the game folder, counting a REFramework Hilt installed as present even
/// before the game's first start creates REFramework's own folder.
fn frameworks_of(st: &AppState, g: &GameProfile) -> Frameworks {
    let mut fw = games::frameworks(&g.dir);
    let state = DeployState::load(&st.state_path(&g.id)).ok();
    if fw.bepinex && state.as_ref().is_some_and(|s| s.is_installed(framework::BEPINEX_ID)) {
        fw.hilt_bepinex = Some(framework::BEPINEX_VERSION.to_string());
    }
    let by_hilt = state.is_some_and(|s| s.is_installed(framework::REFRAMEWORK_ID));
    if by_hilt && g.dir.join("dinput8.dll").is_file() {
        fw.reframework = true;
        fw.hilt_reframework = std::fs::read(framework_record(st, &g.id))
            .ok()
            .and_then(|b| serde_json::from_slice::<framework::Installed>(&b).ok())
            .map(|i| i.release)
            .or(Some(String::new()));
    }
    fw
}

/// Install REFramework into an RE Engine game: from `zip` if given, otherwise the latest
/// nightly from GitHub. Only `dinput8.dll` is copied; an existing one is backed up.
#[tauri::command]
pub async fn framework_install(st: State<'_, AppState>, id: String, zip: Option<String>) -> Res<GameView> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game first.".into());
    }
    match detect::engine_of(&g.dir) {
        detect::Engine::ReEngine => {}
        detect::Engine::UnityMono => return install_bepinex(&st, &g, zip).await,
        _ => return Err("Hilt can set up REFramework for RE Engine games and BepInEx for Unity (Mono) games. This game is neither.".into()),
    }
    let cache = st.data_dir.join("downloads");
    let work = st.game_data(&id).join("framework");
    let (zip, release) = tauri::async_runtime::spawn_blocking(move || -> Res<(PathBuf, String)> {
        match zip {
            Some(z) => Ok((PathBuf::from(z), "local".to_string())),
            None => crate::framework_dl::latest(&cache).map(|d| (d.zip, d.release)),
        }
    })
    .await
    .map_err(err)??;
    let dll = framework::extract_reframework_dll(&zip, &work).map_err(err)?;
    let sha256 = framework::sha256_file(&dll).map_err(err)?;
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&id);
    // Save even on failure: a reinstall uninstalls first, so the folder may already have changed.
    let done = framework::install(&Deployer { game_dir: &g.dir, backup_root: &backups }, &mut state, &dll);
    state.save(&state_path).map_err(err)?;
    done.map_err(err)?;
    let rec = framework::Installed {
        release,
        sha256,
        installed_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    };
    paths::write_atomic(&framework_record(&st, &id), &serde_json::to_vec_pretty(&rec).map_err(err)?).map_err(err)?;
    build_game_view(&st, &g)
}

/// Remove the REFramework Hilt installed and put back whatever `dinput8.dll` was there before.
/// REFramework's own `reframework` folder (settings, logs, scripts) is left alone.
#[tauri::command]
pub async fn framework_remove(st: State<'_, AppState>, id: String) -> Res<GameView> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game first.".into());
    }
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&id);
    let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
    if state.is_installed(framework::BEPINEX_ID) {
        // The cheats plugin can't run without BepInEx: take it out too, switched off.
        if crate::cheats::entry(&g.dir, g.known_id.as_deref()).is_some_and(|(_, e)| e.framework == "BepInEx") {
            let _ = crate::cheats::all_off(&g.dir, g.known_id.as_deref());
            crate::cheats::uninstall(&g.dir, g.known_id.as_deref())?;
        }
        let done = framework::uninstall_bepinex(&dep, &mut state);
        state.save(&state_path).map_err(err)?;
        done.map_err(err)?;
        return build_game_view(&st, &g);
    }
    let done = framework::uninstall(&dep, &mut state);
    state.save(&state_path).map_err(err)?;
    done.map_err(err)?;
    let _ = std::fs::remove_file(framework_record(&st, &id));
    build_game_view(&st, &g)
}

/// BepInEx 5 for a Unity (Mono) game: the pinned, hash-checked build (or a zip the user picked,
/// checked for BepInEx's files), installed through the Deployer so every file is tracked and
/// can be taken out again.
async fn install_bepinex(st: &AppState, g: &GameProfile, zip: Option<String>) -> Res<GameView> {
    if !detect::anti_cheat_of(&g.dir).is_empty() {
        return Err("This game ships anti-cheat, so Hilt won't add BepInEx to it.".into());
    }
    let cache = st.data_dir.join("downloads");
    let zip = tauri::async_runtime::spawn_blocking(move || -> Res<PathBuf> {
        match zip {
            Some(z) => Ok(PathBuf::from(z)),
            None => crate::framework_dl::bepinex(&cache),
        }
    })
    .await
    .map_err(err)??;
    let items = framework::extract_bepinex(&zip, &st.game_data(&g.id).join("bepinex")).map_err(err)?;
    let state_path = st.state_path(&g.id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&g.id);
    // Save even on failure: a reinstall uninstalls first, so the folder may already have changed.
    let done = framework::install_bepinex(&Deployer { game_dir: &g.dir, backup_root: &backups }, &mut state, &items);
    state.save(&state_path).map_err(err)?;
    done.map_err(err)?;
    build_game_view(st, g)
}

#[tauri::command]
pub async fn game_view(st: State<'_, AppState>, id: String) -> Res<GameView> {
    let g = st.game(&id)?;
    build_game_view(&st, &g)
}

#[derive(Serialize)]
pub struct Art {
    /// Wide background for the game page (Steam hero, else a Fluffy wallpaper).
    wallpaper: Option<String>,
    logo: Option<String>,
    /// Portrait box art (600x900) for the library grid and sidebar.
    cover: Option<String>,
    /// 460x215 landscape capsule, used where a wide thumbnail fits better.
    header: Option<String>,
}

/// The game's Steam app id: its catalog entry, else Steam/emulator files in its folder.
pub(crate) fn steam_app_id(g: &GameProfile) -> Option<u32> {
    crate::cheats::entry(&g.dir, g.known_id.as_deref())
        .and_then(|(game, _)| game.steam_app_id)
        .or_else(|| detect::steam_app_id_of(&g.dir))
}

#[tauri::command]
pub async fn game_art(st: State<'_, AppState>, id: String) -> Res<Art> {
    let g = st.game(&id)?;
    let (w, l) = games::local_art(&g.dir);
    let cache = identity_cache(&st, &g);
    let g2 = g.clone();
    // Search with the release label removed: "Silksong – v1.0.28324" never matches a store name.
    let ident = tauri::async_runtime::spawn_blocking(move || {
        let inferred = if named_after_exe(&g2) { crate::identity::installation_title(&g2.exe) } else { None };
        let title = crate::identity::lookup_title(&crate::downloads::game_title(inferred.as_deref().unwrap_or(&g2.name)));
        crate::identity::resolve(&cache.0, &title, cache.1)
    }).await.ok();
    if let Some(official) = ident.as_ref().and_then(|i| i.name.clone()) {
        rename_folder_named(&st, &g, &official);
    }
    let steam = match steam_app_id(&g).or(ident.and_then(|i| i.app_id)) {
        Some(app) => {
            let data = st.data_dir.clone();
            tauri::async_runtime::spawn_blocking(move || crate::art::ensure(&data, app)).await.ok()
        }
        None => None,
    };
    let pick = |name: &str, max: u64| steam.as_ref().map(|d| d.join(name)).filter(|p| p.is_file()).and_then(|p| data_url(&p, max));
    Ok(Art {
        wallpaper: pick("hero.jpg", 4 * 1024 * 1024).or_else(|| w.and_then(|p| data_url(&p, 8 * 1024 * 1024))).or_else(|| pick("header.jpg", 1024 * 1024)),
        logo: pick("logo.png", 2 * 1024 * 1024).or_else(|| l.and_then(|p| data_url(&p, 4 * 1024 * 1024))),
        cover: pick("cover.jpg", 2 * 1024 * 1024),
        header: pick("header.jpg", 1024 * 1024),
    })
}

#[derive(Serialize)]
pub struct ImportOutcome {
    source: String,
    ok: bool,
    mod_id: Option<String>,
    name: Option<String>,
    needs_option: bool,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct ArchivePrograms {
    source: String,
    files: usize,
    programs: Vec<String>,
}

/// Programs and scripts inside the picked archives, read without extracting. Archives that
/// can't be listed are left out here; importing them reports why.
#[tauri::command]
pub async fn inspect_archives(paths: Vec<String>) -> Res<Vec<ArchivePrograms>> {
    Ok(paths
        .iter()
        .filter_map(|p| {
            let path = PathBuf::from(p);
            let entries = hilt_core::inventory::list(&path).ok()?;
            let files = entries.len();
            let programs: Vec<String> = entries.into_iter().filter(|e| e.runnable).map(|e| e.path).collect();
            let source = path.file_name()?.to_string_lossy().into_owned();
            (!programs.is_empty()).then_some(ArchivePrograms { source, files, programs })
        })
        .collect())
}

#[tauri::command]
pub async fn import_mods(st: State<'_, AppState>, id: String, paths: Vec<String>) -> Res<Vec<ImportOutcome>> {
    let g = st.game(&id)?;
    let lib = st.library(&id);
    let mut out = Vec::new();
    for p in paths {
        let path = PathBuf::from(&p);
        let source = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(p.clone());
        match lib.import(&path, &g.name) {
            Ok(m) => {
                let needs_option = lib.analysis(&m, false).map(|a| !a.options.is_empty()).unwrap_or(false);
                out.push(ImportOutcome { source, ok: true, mod_id: Some(m.id), name: Some(m.name), needs_option, error: None });
            }
            Err(e) => out.push(ImportOutcome { source, ok: false, mod_id: None, name: None, needs_option: false, error: Some(e.to_string()) }),
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn set_mod_option(st: State<'_, AppState>, id: String, mod_id: String, option: String) -> Res<GameView> {
    let g = st.game(&id)?;
    let state = DeployState::load(&st.state_path(&id)).map_err(err)?;
    if state.is_installed(&mod_id) {
        return Err("Turn the mod off before switching versions.".into());
    }
    st.library(&id).set_option(&mod_id, &option).map_err(err)?;
    build_game_view(&st, &g)
}

#[derive(Serialize)]
pub struct InstallCheck {
    files: usize,
    conflicts: Vec<String>,
    vortex: usize,
}

#[tauri::command]
pub async fn check_install(st: State<'_, AppState>, id: String, mod_id: String) -> Res<InstallCheck> {
    let g = st.game(&id)?;
    let lib = st.library(&id);
    let m = lib.get(&mod_id).map_err(err)?;
    let fw_storage = g.dir.join("_storage_").is_dir();
    let a = plan_mod(&lib, &m, &g.dir, fw_storage).map_err(err)?;
    let state = DeployState::load(&st.state_path(&id)).map_err(err)?;
    let backups = st.backups(&id);
    let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
    let vortex_set = vortex::managed_files(&g.dir);
    let conflicts = dep.check(&state, &items_for(&lib, &m, &a.files), &vortex_set);
    let vortex = conflicts.iter().filter(|c| matches!(c, Conflict::ExistingFile { vortex: true, .. })).count();
    Ok(InstallCheck {
        files: a.files.len(),
        conflicts: conflicts
            .into_iter()
            .map(|c| match c {
                Conflict::OtherMod { rel, mod_id } => format!("{rel} (from {mod_id})"),
                Conflict::ExistingFile { rel, vortex: true } => format!("{rel} (managed by Vortex)"),
                Conflict::ExistingFile { rel, .. } => format!("{rel} (already in the game folder)"),
            })
            .collect(),
        vortex,
    })
}

#[tauri::command]
pub async fn set_mod_enabled(app: AppHandle, st: State<'_, AppState>, id: String, mod_id: String, enabled: bool) -> Res<GameView> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game first. Windows locks mod files while it's running.".into());
    }
    let lib = st.library(&id);
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&id);
    let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
    let done = if enabled {
        let m = lib.get(&mod_id).map_err(err)?;
        let a = plan_mod(&lib, &m, &g.dir, g.dir.join("_storage_").is_dir()).map_err(err)?;
        if !a.options.is_empty() && m.option.is_none() {
            return Err("Pick which version of this mod to use first.".into());
        }
        dep.install(&mut state, &mod_id, &items_for(&lib, &m, &a.files))
    } else {
        dep.uninstall(&mut state, &mod_id)
    };
    // A failed uninstall may already have put some files back: record that before reporting.
    state.save(&state_path).map_err(err)?;
    if let Err(e) = &done && access_denied(&e.to_string()) {
        // The game folder needs administrator rights (for example under Program Files).
        restart_elevated(&app)?;
        return Err("Restarting Hilt as administrator. Try again once it opens.".into());
    }
    done.map_err(err)?;
    build_game_view(&st, &g)
}

#[tauri::command]
pub async fn delete_mod(st: State<'_, AppState>, id: String, mod_id: String) -> Res<GameView> {
    let g = st.game(&id)?;
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    if state.is_installed(&mod_id) {
        if is_running(&g.exe) {
            return Err("Close the game first.".into());
        }
        let backups = st.backups(&id);
        let done = Deployer { game_dir: &g.dir, backup_root: &backups }.uninstall(&mut state, &mod_id);
        state.save(&state_path).map_err(err)?;
        done.map_err(err)?;
    }
    st.library(&id).remove(&mod_id).map_err(err)?;
    build_game_view(&st, &g)
}

#[tauri::command]
pub async fn set_ref_option(st: State<'_, AppState>, id: String, key: String, value: bool) -> Res<GameView> {
    let g = st.game(&id)?;
    if !refconfig::EDITABLE.contains(&key.as_str()) {
        return Err("That setting can't be changed from Hilt.".into());
    }
    if is_running(&g.exe) {
        return Err("Close the game first. REFramework saves its settings when the game exits and would undo this.".into());
    }
    refconfig::set(&g.dir, &key, if value { "true" } else { "false" }).map_err(err)?;
    build_game_view(&st, &g)
}

#[tauri::command]
pub async fn launch_game(st: State<'_, AppState>, id: String) -> Res<()> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("The game is already running.".into());
    }
    match Command::new(&g.exe).current_dir(&g.dir).spawn() {
        Ok(_) => Ok(()),
        // ERROR_ELEVATION_REQUIRED: the UAC prompt starts just this game as administrator.
        Err(e) if needs_elevation(&e) => run_as_admin(&g.exe, &g.dir, false).map(|_| ()),
        Err(e) => Err(format!("Couldn't start the game: {e}")),
    }
}

pub(crate) fn needs_elevation(e: &std::io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(740)
}

/// Windows refused a file change for lack of rights (not because a file is in use).
pub(crate) fn access_denied(message: &str) -> bool {
    message.contains("os error 5") || message.contains("Access is denied")
}

/// Starts a program through the UAC prompt. With `wait` it returns the exit code.
#[cfg(windows)]
pub(crate) fn run_as_admin(exe: &Path, dir: &Path, wait: bool) -> Res<Option<u32>> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError},
        System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
        UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
    };
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, cwd) = (wide(OsStr::new("runas")), wide(exe.as_os_str()), wide(dir.as_os_str()));
    // SAFETY: plain C struct; every pointer set below outlives the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpDirectory = cwd.as_ptr();
    info.nShow = 1;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let e = unsafe { GetLastError() };
        return Err(if e == ERROR_CANCELLED {
            "This needs administrator permission and it was declined. Try again and choose Yes.".into()
        } else {
            format!("Couldn't start it as administrator (Windows error {e}).")
        });
    }
    if info.hProcess.is_null() { return Ok(None); }
    let mut code = 0u32;
    unsafe {
        if wait {
            WaitForSingleObject(info.hProcess, INFINITE);
            GetExitCodeProcess(info.hProcess, &mut code);
        }
        CloseHandle(info.hProcess);
    }
    Ok(wait.then_some(code))
}
#[cfg(not(windows))]
pub(crate) fn run_as_admin(_: &Path, _: &Path, _: bool) -> Res<Option<u32>> {
    Err("Administrator start needs Windows.".into())
}

#[cfg(windows)]
fn is_admin() -> bool {
    use windows_sys::Win32::{Foundation::CloseHandle, Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY}, System::Threading::{GetCurrentProcess, OpenProcessToken}};
    // SAFETY: the token handle is closed before returning and the buffer matches the size passed.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 { return false; }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut n = 0;
        let ok = GetTokenInformation(token, TokenElevation, &mut e as *mut _ as *mut _, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}
#[cfg(not(windows))]
fn is_admin() -> bool { true }

/// Shows the UAC prompt. Hilt only closes once the administrator copy has been allowed to start.
fn restart_elevated(app: &AppHandle) -> Res<()> {
    if is_admin() { return Err("Windows still denied access even with administrator rights. Check the folder's permissions.".into()); }
    let exe = std::env::current_exe().map_err(err)?.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='Stop'; Start-Process -FilePath '{exe}' -Verb RunAs -ArgumentList '--after-pid','{}'",
        std::process::id()
    );
    let status = hidden(&mut Command::new("powershell")).args(["-NoProfile", "-Command", &script]).status().map_err(err)?;
    if !status.success() {
        return Err("This game needs administrator rights. Press Play again and choose Yes.".into());
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn game_running(st: State<'_, AppState>, id: String) -> Res<bool> {
    Ok(is_running(&st.game(&id)?.exe))
}

#[tauri::command]
pub async fn stop_game(st: State<'_, AppState>, id: String) -> Res<()> {
    let game = st.game(&id)?;
    #[cfg(windows)]
    return hilt_core::process::stop_game(&game.exe).map_err(|e| format!("Couldn't stop {}: {e}", game.name));
    #[cfg(not(windows))]
    Err(format!("Stopping {} is only supported on Windows.", game.name))
}

#[tauri::command]
pub async fn open_game_folder(st: State<'_, AppState>, id: String) -> Res<()> {
    open_in_explorer(&st.game(&id)?.dir)
}

#[tauri::command]
pub async fn open_mod_folder(st: State<'_, AppState>, id: String, mod_id: String) -> Res<()> {
    let dir = st.library(&id).files_dir(&mod_id);
    if !dir.is_dir() {
        return Err("Folder not found.".into());
    }
    open_in_explorer(&dir)
}

#[derive(Serialize)]
pub struct FoundArchive {
    path: String,
    name: String,
}

/// Archives in Fluffy's Mods folder that aren't in Hilt's library yet.
#[tauri::command]
pub async fn fluffy_archives(st: State<'_, AppState>, id: String) -> Res<Vec<FoundArchive>> {
    let g = st.game(&id)?;
    let lib = st.library(&id);
    Ok(games::fluffy_archives(&g.dir)
        .into_iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            (!lib.has_source(&name)).then(|| FoundArchive { path: p.to_string_lossy().into_owned(), name })
        })
        .collect())
}

#[derive(Serialize)]
pub(crate) struct ModSource {
    pub(crate) key: &'static str,
    label: &'static str,
    #[serde(skip)]
    pub(crate) url: String,
}

pub(crate) fn mod_sources(game: &GameProfile) -> Vec<ModSource> {
    let inferred = crate::identity::installation_title(&game.exe);
    let title = if named_after_exe(game) { inferred.as_deref().unwrap_or(&game.name) } else { &game.name };
    let normalized = hilt_core::trainers::normalize(title);
    let gta = normalized.strip_prefix("grand theft auto").or_else(|| normalized.strip_prefix("gta"));
    let gta_v = gta.is_some_and(|suffix| matches!(suffix.trim(), "5" | "v" | "5 legacy" | "5 enhanced" | "v legacy" | "v enhanced"));
    let domain = crate::cheats::entry(&game.dir, game.known_id.as_deref())
        .and_then(|(entry, _)| entry.nexus_domain.clone())
        .or_else(|| gta_v.then(|| if normalized.ends_with("enhanced") { "gta5enhanced" } else { "gta5" }.to_owned()));
    let mut sources = vec![ModSource {
        key: "nexus", label: "Nexus Mods (Vortex)",
        url: domain.map(|d| format!("https://www.nexusmods.com/games/{d}/mods"))
            .unwrap_or_else(|| "https://www.nexusmods.com/games".into()),
    }];
    if gta_v {
        sources.push(ModSource { key: "gta5", label: "GTA5-Mods", url: "https://www.gta5-mods.com/all".into() });
    } else if gta.is_some() {
        sources.push(ModSource { key: "gtagarage", label: "GTAGarage", url: "https://www.gtagarage.com/mods/index.php".into() });
    }
    sources
}

#[tauri::command]
pub async fn browse_mod_source(app: AppHandle, st: State<'_, AppState>, id: String, source: String, link: Option<String>) -> Res<()> {
    let game = st.game(&id)?;
    let library = mod_sources(&game).into_iter().find(|s| s.key == source).ok_or("Library unavailable for this game.")?;
    let base = tauri::Url::parse(&library.url).map_err(err)?;
    let page = tauri::Url::parse(link.as_deref().unwrap_or(&library.url)).map_err(err)?;
    if page.origin() != base.origin() { return Err("Invalid mod page.".into()); }
    tauri::WebviewWindowBuilder::new(&app, format!("mod-library-{}", uuid::Uuid::new_v4()), tauri::WebviewUrl::External(page))
        .title(format!("{} · {}", game.name, library.label))
        .inner_size(1160.0, 780.0)
        .on_navigation(|url| url.scheme() == "https")
        // A mod archive the user chose to download is saved for this game and handed to the
        // main window to import. Anything else downloads as usual.
        .on_download({
            let (app, id, folder) = (app.clone(), id.clone(), st.game_data(&id).join("mod-downloads"));
            let pending = Mutex::new(std::collections::HashMap::<String, PathBuf>::new());
            move |_, event| {
                match event {
                    DownloadEvent::Requested { url, destination } => {
                        let Some(name) = destination.file_name().map(|n| n.to_owned()) else { return true };
                        let archive = Path::new(&name).extension().is_some_and(|e| ["zip", "7z", "rar"].iter().any(|x| e.eq_ignore_ascii_case(x)));
                        if !archive { return true; }
                        let dir = folder.join(uuid::Uuid::new_v4().to_string());
                        if std::fs::create_dir_all(&dir).is_err() { return true; }
                        *destination = dir.join(&name);
                        if let Ok(mut map) = pending.lock() { map.insert(url.to_string(), destination.clone()); }
                        let _ = app.emit_to("main", "mod-download", ModDownload { id: id.clone(), name: name.to_string_lossy().into_owned(), path: None, ok: true });
                    }
                    DownloadEvent::Finished { url, success, .. } => {
                        let Some(path) = pending.lock().ok().and_then(|mut map| map.remove(url.as_str())) else { return true };
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let _ = app.emit_to("main", "mod-download", ModDownload { id: id.clone(), name, path: success.then(|| path.to_string_lossy().into_owned()), ok: success });
                    }
                    _ => {}
                }
                true
            }
        })
        .build().map_err(err)?;
    Ok(())
}

#[derive(Serialize, Clone)]
struct ModDownload {
    id: String,
    name: String,
    /// Set once the file is complete.
    path: Option<String>,
    ok: bool,
}

// ---------- ReShade ----------

#[derive(Serialize)]
pub struct ReshadeView {
    #[serde(flatten)]
    state: reshade::State,
    /// Hilt installed ReShade here (so it can remove it again).
    by_hilt: bool,
    /// Nexus page to browse for presets, when the game's Nexus domain is known.
    nexus_url: Option<String>,
    running: bool,
}

pub(crate) fn reshade_view(st: &AppState, g: &GameProfile) -> ReshadeView {
    let by_hilt = DeployState::load(&st.state_path(&g.id)).map(|s| s.is_installed(reshade::RESHADE_ID)).unwrap_or(false);
    let nexus_url = crate::cheats::entry(&g.dir, g.known_id.as_deref())
        .and_then(|(game, _)| game.nexus_domain.clone())
        .map(|d| format!("https://www.nexusmods.com/games/{d}/mods?sort=endorsements&timeRange=allTime"));
    ReshadeView { state: reshade::state(&g.dir), by_hilt, nexus_url, running: is_running(&g.exe) }
}

/// Open a Nexus Mods page in the browser. Only nexusmods.com links are accepted.
#[tauri::command]
pub async fn open_nexus(url: String) -> Res<()> {
    if !url.starts_with("https://www.nexusmods.com/") || url.contains(['"', ' ', '\n']) {
        return Err("Only Nexus Mods links can be opened here.".into());
    }
    hidden(&mut Command::new("explorer")).arg(&url).spawn().map_err(|e| format!("Couldn't open the browser: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn reshade_state(st: State<'_, AppState>, id: String) -> Res<ReshadeView> {
    let g = st.game(&id)?;
    Ok(reshade_view(&st, &g))
}

#[derive(Serialize)]
pub struct ReshadeImport {
    view: ReshadeView,
    imported: reshade::Imported,
}

/// Import a preset .ini, or a .zip/.7z with presets and the shaders they bring.
#[tauri::command]
pub async fn reshade_import(st: State<'_, AppState>, id: String, path: String) -> Res<ReshadeImport> {
    let g = st.game(&id)?;
    let work = st.game_data(&id).join("reshade-import");
    let imported = reshade::import(&g.dir, Path::new(&path), &work).map_err(err)?;
    Ok(ReshadeImport { view: reshade_view(&st, &g), imported })
}

/// Make a preset the one ReShade loads. ReShade re-reads it when the game starts (or on its
/// reload key), so this works with the game open too.
#[tauri::command]
pub async fn reshade_use(st: State<'_, AppState>, id: String, rel: String) -> Res<ReshadeView> {
    let g = st.game(&id)?;
    reshade::use_preset(&g.dir, &rel).map_err(err)?;
    Ok(reshade_view(&st, &g))
}

/// 64-bit game? Reads the PE header's machine field of the exe.
pub(crate) fn exe_is_x64(exe: &Path) -> bool {
    let Ok(b) = std::fs::read(exe).map(|v| v.into_iter().take(4096).collect::<Vec<u8>>()) else { return true };
    if b.len() < 0x40 {
        return true;
    }
    let off = u32::from_le_bytes([b[0x3c], b[0x3d], b[0x3e], b[0x3f]]) as usize;
    if off + 6 > b.len() {
        return true;
    }
    u16::from_le_bytes([b[off + 4], b[off + 5]]) == 0x8664
}

/// Install ReShade from a ReShade_Setup.exe (or ReShade64.dll) the user picked, as dxgi.dll.
#[tauri::command]
pub async fn reshade_install(st: State<'_, AppState>, id: String, setup: String) -> Res<ReshadeView> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game first.".into());
    }
    let dll = reshade::extract_dll(Path::new(&setup), exe_is_x64(&g.exe), &st.game_data(&id).join("reshade")).map_err(err)?;
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&id);
    // Save even on failure: a reinstall uninstalls first, so the folder may already have changed.
    let done = reshade::install(&Deployer { game_dir: &g.dir, backup_root: &backups }, &mut state, &dll, "dxgi.dll");
    state.save(&state_path).map_err(err)?;
    done.map_err(err)?;
    Ok(reshade_view(&st, &g))
}

/// Remove the ReShade DLL Hilt installed (whatever it replaced comes back). Presets, shaders and
/// ReShade.ini stay, so a reinstall picks up where you left off.
#[tauri::command]
pub async fn reshade_remove(st: State<'_, AppState>, id: String) -> Res<ReshadeView> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game first.".into());
    }
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&id);
    reshade::uninstall(&Deployer { game_dir: &g.dir, backup_root: &backups }, &mut state).map_err(err)?;
    state.save(&state_path).map_err(err)?;
    Ok(reshade_view(&st, &g))
}

// ---------- cheats ----------

/// Whether the framework this game's cheats run in is present.
fn framework_ready(fw: &Frameworks, engine: &hilt_core::catalog::Engine) -> bool {
    match engine.framework.as_str() {
        "REFramework" => fw.reframework,
        "BepInEx" => fw.bepinex,
        _ => true,
    }
}

pub(crate) fn cheat_view(st: &AppState, g: &GameProfile) -> crate::cheats::CheatState {
    let fw = frameworks_of(st, g);
    let ready = crate::cheats::entry(&g.dir, g.known_id.as_deref()).is_some_and(|(_, e)| framework_ready(&fw, e));
    crate::cheats::state(&g.dir, g.known_id.as_deref(), ready).with_reports(&crate::cheat_reports::marks(st, g))
}

#[tauri::command]
pub async fn cheat_state(st: State<'_, AppState>, id: String) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    Ok(cheat_view(&st, &g))
}

#[tauri::command]
pub async fn install_cheats(st: State<'_, AppState>, id: String) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    let Some((_, engine)) = crate::cheats::entry(&g.dir, g.known_id.as_deref()) else {
        return Err("Hilt has no cheats for this game yet.".into());
    };
    let fw = frameworks_of(&st, &g);
    if !framework_ready(&fw, engine) {
        return Err(format!("Cheats for this game run inside {}. Install it first.", engine.framework));
    }
    crate::cheats::install(&g.dir, g.known_id.as_deref())?;
    Ok(cheat_view(&st, &g))
}

#[tauri::command]
pub async fn remove_cheats(st: State<'_, AppState>, id: String) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    crate::cheats::all_off(&g.dir, g.known_id.as_deref())?;
    crate::cheats::uninstall(&g.dir, g.known_id.as_deref())?;
    Ok(cheat_view(&st, &g))
}

#[tauri::command]
pub async fn set_cheat_value(st: State<'_, AppState>, id: String, key: String, value: f64) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    crate::cheats::set_value(&g.dir, g.known_id.as_deref(), &key, value)?;
    Ok(cheat_view(&st, &g))
}

#[tauri::command]
pub async fn set_cheat(st: State<'_, AppState>, id: String, key: String, on: bool) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    crate::cheats::set(&g.dir, g.known_id.as_deref(), &key, on)?;
    Ok(cheat_view(&st, &g))
}

// ---------- game identity ----------

fn named_after_exe(game: &GameProfile) -> bool {
    game.exe.file_stem().and_then(|s| s.to_str()).is_some_and(|stem| stem.eq_ignore_ascii_case(&game.name))
}

/// A game still called by its folder name ("DIDE") takes its official name once known.
/// Names the user typed or picked are left alone.
fn rename_folder_named(st: &AppState, g: &GameProfile, official: &str) {
    let folder = g.dir.file_name().map(|f| f.to_string_lossy().to_lowercase());
    // Rename names that came from a folder or from a download's release label, never one the
    // user typed in.
    let release_label = crate::downloads::game_title(&g.name) != g.name;
    if (folder.as_deref() != Some(&g.name.to_lowercase()) && !release_label && !named_after_exe(g)) || g.name == official {
        return;
    }
    let mut s = st.settings.lock().unwrap();
    if let Some(x) = s.games.iter_mut().find(|x| x.id == g.id && x.name == g.name) {
        x.name = official.to_string();
    }
    let _ = st.save(&s);
}

fn identity_cache(st: &AppState, g: &GameProfile) -> (PathBuf, Option<u32>) {
    (st.game_data(&g.id).join("identity.json"), steam_app_id(g))
}

#[cfg(test)]
mod prune_tests {
    use super::gone;
    #[test]
    fn deleted_folder_is_gone_but_missing_drive_is_not() {
        let d = tempfile::tempdir().unwrap();
        assert!(!gone(d.path()));
        assert!(gone(&d.path().join("deleted game")));
        if cfg!(windows) {
            assert!(!gone(std::path::Path::new("Q:\\Games\\Unplugged")) || std::path::Path::new("Q:\\").exists());
        }
    }
}
