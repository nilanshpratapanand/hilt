//! Tauri commands. Thin layer: all file logic is in `hilt-core`.

use base64::Engine;
use hilt_core::analyze::Kind;
use hilt_core::deploy::{Conflict, DeployState, Deployer, Item};
use hilt_core::games::{self, Frameworks};
use hilt_core::library::{self, Library, LibraryMod};
use hilt_core::{paths, refconfig, vortex};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use tauri::State;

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
}

impl AppState {
    pub fn load(data_dir: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&data_dir)?;
        let settings = std::fs::read(data_dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Ok(AppState { data_dir, settings: Mutex::new(settings) })
    }

    fn save(&self, s: &Settings) -> Res<()> {
        paths::write_atomic(&self.data_dir.join("settings.json"), &serde_json::to_vec_pretty(s).map_err(err)?)
            .map_err(err)
    }

    fn game(&self, id: &str) -> Res<GameProfile> {
        self.settings
            .lock()
            .unwrap()
            .games
            .iter()
            .find(|g| g.id == id)
            .cloned()
            .ok_or_else(|| "That game isn't in Hilt any more.".to_string())
    }

    fn game_data(&self, id: &str) -> PathBuf {
        self.data_dir.join("games").join(id)
    }

    fn library(&self, id: &str) -> Library {
        Library::new(self.game_data(id).join("library"))
    }

    fn state_path(&self, id: &str) -> PathBuf {
        self.game_data(id).join("state.json")
    }

    fn backups(&self, id: &str) -> PathBuf {
        self.game_data(id).join("backups")
    }
}

// ---------- helpers ----------

#[cfg(windows)]
fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn hidden(cmd: &mut Command) -> &mut Command {
    cmd
}

/// Is a process with this exe name running?
fn is_running(exe: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Some(name) = exe.file_name().map(|n| n.to_string_lossy().into_owned()) else { return false };
    let out = hidden(Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {name}"), "/NH", "/FO", "CSV"])).output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&format!("\"{}\"", name.to_lowercase())),
        Err(_) => false,
    }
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

fn open_in_explorer(path: &Path) -> Res<()> {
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

fn items_for(lib: &Library, m: &LibraryMod, files: &[hilt_core::analyze::PlannedFile]) -> Vec<Item> {
    let root = lib.files_dir(&m.id);
    files.iter().map(|f| Item { src: paths::join(&root, &f.src_rel), target_rel: f.target_rel.clone() }).collect()
}

fn build_game_view(st: &AppState, g: &GameProfile) -> Res<GameView> {
    let fw = games::frameworks(&g.dir);
    let lib = st.library(&g.id);
    let state = DeployState::load(&st.state_path(&g.id)).map_err(err)?;
    let backups = st.backups(&g.id);
    let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
    let vortex_set = vortex::managed_files(&g.dir);
    let mut mods = Vec::new();

    for m in lib.list().map_err(err)? {
        let a = lib.analysis(&m, fw.storage_dir).map_err(err)?;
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
                if let Some(owner) = state.owner(f) {
                    if owner != m.id {
                        conflicts.push(format!("{f} (covered by {owner})"));
                    }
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
        mods,
    })
}

// ---------- commands ----------

#[tauri::command]
pub async fn overview(st: State<'_, AppState>) -> Res<Overview> {
    let s = st.settings.lock().unwrap().clone();
    let games = s
        .games
        .iter()
        .map(|g| {
            let mods = st.library(&g.id).list().map(|l| l.len()).unwrap_or(0);
            let enabled = DeployState::load(&st.state_path(&g.id)).map(|s| s.mods.len()).unwrap_or(0);
            GameSummary { id: g.id.clone(), name: g.name.clone(), dir: g.dir.to_string_lossy().into_owned(), mods, enabled }
        })
        .collect();
    Ok(Overview { games, selected: s.selected })
}

#[tauri::command]
pub async fn select_game(st: State<'_, AppState>, id: Option<String>) -> Res<()> {
    let mut s = st.settings.lock().unwrap();
    s.selected = id;
    let copy = s.clone();
    drop(s);
    st.save(&copy)
}

#[derive(Serialize)]
pub struct Detected {
    name: String,
    exe: String,
    added: bool,
}

#[tauri::command]
pub async fn detect_games(st: State<'_, AppState>) -> Res<Vec<Detected>> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let found = games::find_known(&games::default_roots(&home));
    let s = st.settings.lock().unwrap();
    Ok(found
        .into_iter()
        .map(|f| Detected {
            added: s.games.iter().any(|g| games::same_path(&g.exe, &f.exe)),
            name: f.name,
            exe: f.exe.to_string_lossy().into_owned(),
        })
        .collect())
}

#[tauri::command]
pub async fn add_game(st: State<'_, AppState>, exe: String) -> Res<String> {
    let exe = PathBuf::from(exe);
    let is_exe = exe.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false);
    if !is_exe || !exe.is_file() {
        return Err("Pick the game's .exe file.".into());
    }
    let dir = exe.parent().ok_or("Bad path")?.to_path_buf();
    let mut s = st.settings.lock().unwrap();
    if let Some(g) = s.games.iter().find(|g| games::same_path(&g.exe, &exe)) {
        let id = g.id.clone();
        s.selected = Some(id.clone());
        let copy = s.clone();
        drop(s);
        st.save(&copy)?;
        return Ok(id);
    }
    let known = games::known_by_exe(&exe);
    let name = known
        .map(|k| k.name.to_string())
        .unwrap_or_else(|| exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Game".into()));
    let base = known.map(|k| k.id.to_string()).unwrap_or_else(|| library::slug(&name));
    let mut id = base.clone();
    let mut n = 2;
    while s.games.iter().any(|g| g.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    s.games.push(GameProfile { id: id.clone(), name, exe, dir, known_id: known.map(|k| k.id.to_string()) });
    s.selected = Some(id.clone());
    let copy = s.clone();
    drop(s);
    st.save(&copy)?;
    Ok(id)
}

#[tauri::command]
pub async fn remove_game(st: State<'_, AppState>, id: String) -> Res<()> {
    let state = DeployState::load(&st.state_path(&id)).map_err(err)?;
    if !state.mods.is_empty() {
        return Err("Turn off all of this game's mods first, so its folder is left clean.".into());
    }
    let mut s = st.settings.lock().unwrap();
    s.games.retain(|g| g.id != id);
    if s.selected.as_deref() == Some(id.as_str()) {
        s.selected = s.games.first().map(|g| g.id.clone());
    }
    let copy = s.clone();
    drop(s);
    st.save(&copy)
}

#[tauri::command]
pub async fn game_view(st: State<'_, AppState>, id: String) -> Res<GameView> {
    let g = st.game(&id)?;
    build_game_view(&st, &g)
}

#[derive(Serialize)]
pub struct Art {
    wallpaper: Option<String>,
    logo: Option<String>,
}

#[tauri::command]
pub async fn game_art(st: State<'_, AppState>, id: String) -> Res<Art> {
    let g = st.game(&id)?;
    let (w, l) = games::local_art(&g.dir);
    Ok(Art {
        wallpaper: w.and_then(|p| data_url(&p, 8 * 1024 * 1024)),
        logo: l.and_then(|p| data_url(&p, 4 * 1024 * 1024)),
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
    let a = lib.analysis(&m, fw_storage).map_err(err)?;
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
                Conflict::OtherMod { rel, mod_id } => format!("{rel} — from {mod_id}"),
                Conflict::ExistingFile { rel, vortex: true } => format!("{rel} — managed by Vortex"),
                Conflict::ExistingFile { rel, .. } => format!("{rel} — already in the game folder"),
            })
            .collect(),
        vortex,
    })
}

#[tauri::command]
pub async fn set_mod_enabled(st: State<'_, AppState>, id: String, mod_id: String, enabled: bool) -> Res<GameView> {
    let g = st.game(&id)?;
    if is_running(&g.exe) {
        return Err("Close the game first. Windows locks mod files while it's running.".into());
    }
    let lib = st.library(&id);
    let state_path = st.state_path(&id);
    let mut state = DeployState::load(&state_path).map_err(err)?;
    let backups = st.backups(&id);
    let dep = Deployer { game_dir: &g.dir, backup_root: &backups };
    if enabled {
        let m = lib.get(&mod_id).map_err(err)?;
        let a = lib.analysis(&m, g.dir.join("_storage_").is_dir()).map_err(err)?;
        if !a.options.is_empty() && m.option.is_none() {
            return Err("Pick which version of this mod to use first.".into());
        }
        dep.install(&mut state, &mod_id, &items_for(&lib, &m, &a.files)).map_err(err)?;
    } else {
        dep.uninstall(&mut state, &mod_id).map_err(err)?;
    }
    state.save(&state_path).map_err(err)?;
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
        Deployer { game_dir: &g.dir, backup_root: &backups }.uninstall(&mut state, &mod_id).map_err(err)?;
        state.save(&state_path).map_err(err)?;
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
    Command::new(&g.exe).current_dir(&g.dir).spawn().map_err(|e| format!("Couldn't start the game: {e}"))?;
    Ok(())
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

// ---------- cheats ----------

fn cheat_view(g: &GameProfile) -> crate::cheats::CheatState {
    let fw = games::frameworks(&g.dir);
    crate::cheats::state(&g.dir, g.known_id.as_deref(), fw.reframework)
}

#[tauri::command]
pub async fn cheat_state(st: State<'_, AppState>, id: String) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    Ok(cheat_view(&g))
}

#[tauri::command]
pub async fn install_cheats(st: State<'_, AppState>, id: String) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    let Some((_, engine)) = crate::cheats::entry(g.known_id.as_deref()) else {
        return Err("Hilt has no cheats for this game yet.".into());
    };
    let fw = games::frameworks(&g.dir);
    if engine.id == "re-engine" && !fw.reframework {
        return Err("Cheats need REFramework (dinput8.dll) in the game folder.".into());
    }
    crate::cheats::install(&g.dir, g.known_id.as_deref())?;
    Ok(cheat_view(&g))
}

#[tauri::command]
pub async fn remove_cheats(st: State<'_, AppState>, id: String) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    crate::cheats::all_off(&g.dir, g.known_id.as_deref())?;
    crate::cheats::uninstall(&g.dir, g.known_id.as_deref())?;
    Ok(cheat_view(&g))
}

#[tauri::command]
pub async fn set_cheat(st: State<'_, AppState>, id: String, key: String, on: bool) -> Res<crate::cheats::CheatState> {
    let g = st.game(&id)?;
    crate::cheats::set(&g.dir, g.known_id.as_deref(), &key, on)?;
    Ok(cheat_view(&g))
}
