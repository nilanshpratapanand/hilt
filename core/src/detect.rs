//! Finding games anywhere on the PC and describing each one.
//!
//! Store manifests (Steam, Epic) are read directly. Everything else is found by what is
//! inside a folder: engine files, Steam API DLLs. Registry sources live in the app crate
//! because they are Windows-only; they feed folders into `describe`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    ReEngine,
    Unreal,
    UnityMono,
    UnityIl2cpp,
    RpgMaker,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Steam,
    Epic,
    Gog,
    Ubisoft,
    GameBar,
    Scan,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detected {
    pub name: String,
    pub dir: PathBuf,
    pub exe: Option<PathBuf>,
    pub engine: Engine,
    pub sources: Vec<Source>,
    pub steam_app_id: Option<u32>,
    pub anti_cheat: Vec<String>,
}

fn lower_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn is_exe(p: &Path) -> bool {
    p.is_file() && p.extension().map(|e| e.eq_ignore_ascii_case("exe")).unwrap_or(false)
}

/// `X_Data` folder next to `UnityPlayer.dll`, returning `X`.
fn unity_data_stem(dir: &Path) -> Option<String> {
    entries(dir).into_iter().find_map(|p| {
        let n = p.file_name()?.to_string_lossy().into_owned();
        (p.is_dir() && n.len() > 5 && n.to_lowercase().ends_with("_data")).then(|| n[..n.len() - 5].to_string())
    })
}

/// Unreal: `<root>/<Project>/Binaries/Win64/<Project>-Win64-Shipping.exe`.
fn unreal_shipping_exe(root: &Path) -> Option<PathBuf> {
    for proj in entries(root).into_iter().filter(|p| p.is_dir()) {
        for arch in ["Win64", "WinGDK", "Win32"] {
            let bin = proj.join("Binaries").join(arch);
            if let Some(exe) = entries(&bin).into_iter().find(|p| {
                is_exe(p) && lower_name(p).contains("-shipping")
            }) {
                return Some(exe);
            }
        }
    }
    None
}

/// The stock desktop MV layout uses www/js; MZ commonly uses js at the root.
pub fn rpg_maker_root(dir: &Path) -> Option<PathBuf> {
    [dir.to_owned(), dir.join("www")].into_iter().find(|root| {
        let js = root.join("js");
        js.join("plugins.js").is_file() && (js.join("rpg_core.js").is_file() || js.join("rmmz_core.js").is_file())
    })
}

pub fn engine_of(dir: &Path) -> Engine {
    if dir.join("re_chunk_000.pak").is_file() {
        return Engine::ReEngine;
    }
    if dir.join("UnityPlayer.dll").is_file() && unity_data_stem(dir).is_some() {
        return if dir.join("GameAssembly.dll").is_file() { Engine::UnityIl2cpp } else { Engine::UnityMono };
    }
    // An editor install has Engine/Binaries but no exe at its root, so it isn't listed.
    if unreal_shipping_exe(dir).is_some() || (dir.join("Engine/Binaries").is_dir() && entries(dir).iter().any(|p| exe_ok(p))) {
        return Engine::Unreal;
    }
    if rpg_maker_root(dir).is_some() { return Engine::RpgMaker; }
    Engine::Unknown
}

/// Names of anti-cheat systems shipped in the folder. Games listed here get no cheats.
pub fn anti_cheat_of(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    };
    let mut check = |d: &Path| {
        for p in entries(d) {
            let n = lower_name(&p);
            if n == "easyanticheat" || n.starts_with("easyanticheat_eos") || n == "eac_launcher.exe" || n == "start_protected_game.exe" {
                add("Easy Anti-Cheat");
            } else if n == "battleye" || n.starts_with("beservice") {
                add("BattlEye");
            } else if n == "gameguard" {
                add("nProtect GameGuard");
            } else if n == "xigncode" || n == "xigncode3" {
                add("XIGNCODE3");
            } else if n == "pb" && p.join("pbsv.dll").exists() {
                add("PunkBuster");
            } else if n == "mhyprot2.sys" || n == "mhyprot3.sys" {
                add("mhyprot");
            } else if n == "ace" && p.is_dir() && entries(&p).iter().any(|q| lower_name(q).starts_with("ace-")) {
                add("ACE");
            }
        }
    };
    check(dir);
    // Unreal keeps EAC under <Project>/Binaries/Win64 too.
    if let Some(exe) = unreal_shipping_exe(dir)
        && let Some(bin) = exe.parent() {
            check(bin);
        }
    out
}

/// Steam app id written next to the game by Steam tools or emulators.
pub fn steam_app_id_of(dir: &Path) -> Option<u32> {
    for f in ["steam_appid.txt", "steam_settings/steam_appid.txt"] {
        if let Ok(t) = fs::read_to_string(dir.join(f))
            && let Ok(id) = t.trim().parse() {
                return Some(id);
            }
    }
    for f in ["steam_emu.ini", "steam_api.ini", "cream_api.ini"] {
        if let Ok(t) = fs::read_to_string(dir.join(f)) {
            for line in t.lines() {
                let l = line.trim();
                if let Some((k, v)) = l.split_once('=')
                    && k.trim().eq_ignore_ascii_case("appid")
                        && let Ok(id) = v.trim().parse() {
                            return Some(id);
                        }
            }
        }
    }
    None
}

const NOT_GAME_EXE: &[&str] = &[
    "unitycrashhandler", "crashreport", "crashhandler", "crashreportclient", "installermessage",
    "unins000", "uninstall", "setup", "vc_redist", "dxsetup", "dxwebsetup", "eac_launcher",
    "start_protected_game", "ue4prereqsetup", "uerprereqsetup", "launcher_helper", "updater",
    "modmanager", "reshade", "steamerrorreporter", "cefprocess", "quicksfv",
];

fn exe_ok(p: &Path) -> bool {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    is_exe(p) && !NOT_GAME_EXE.iter().any(|b| stem.starts_with(b))
}

/// The exe a player would start.
pub fn main_exe(dir: &Path, engine: Engine) -> Option<PathBuf> {
    match engine {
        Engine::UnityMono | Engine::UnityIl2cpp => {
            if let Some(stem) = unity_data_stem(dir) {
                let p = dir.join(format!("{stem}.exe"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        Engine::Unreal => {
            // The small launcher at the root starts the shipping exe; prefer it when present.
            let ship = unreal_shipping_exe(dir);
            if let Some(proj) = ship.as_ref().and_then(|s| s.parent()?.parent()?.parent()?.file_name().map(|n| n.to_string_lossy().into_owned())) {
                let root = dir.join(format!("{proj}.exe"));
                if root.is_file() {
                    return Some(root);
                }
            }
            if ship.is_some() {
                return ship;
            }
        }
        _ => {}
    }
    // Largest plausible exe at the root.
    entries(dir)
        .into_iter()
        .filter(|p| exe_ok(p))
        .max_by_key(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

/// Describe one folder already known to hold a game (from a store or the registry).
pub fn describe(dir: &Path, name: Option<&str>, exe: Option<PathBuf>, source: Source) -> Detected {
    let engine = engine_of(dir);
    let exe = exe.filter(|e| e.is_file()).or_else(|| main_exe(dir, engine));
    Detected {
        name: name.map(str::to_string).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| folder_name(dir)),
        dir: dir.to_path_buf(),
        exe,
        engine,
        sources: vec![source],
        steam_app_id: steam_app_id_of(dir),
        anti_cheat: anti_cheat_of(dir),
    }
}

// ---------- Steam ----------

fn acf_value(text: &str, key: &str) -> Option<String> {
    let re = regex::Regex::new(&format!(r#"(?i)"{key}"\s+"([^"]*)""#)).ok()?;
    re.captures(text).map(|c| c[1].to_string())
}

/// Every `steamapps` folder listed by a Steam install.
pub fn steam_libraries(steam_root: &Path) -> Vec<PathBuf> {
    let main = steam_root.join("steamapps");
    let mut out = vec![main.clone()];
    if let Ok(text) = fs::read_to_string(main.join("libraryfolders.vdf")) {
        let re = regex::Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
        for c in re.captures_iter(&text) {
            let p = PathBuf::from(c[1].replace("\\\\", "\\")).join("steamapps");
            if !out.iter().any(|d| crate::games::same_path(d, &p)) {
                out.push(p);
            }
        }
    }
    out
}

/// Games installed in one `steamapps` folder, from its `appmanifest_*.acf` files.
pub fn steam_games(steamapps: &Path) -> Vec<Detected> {
    let mut out = Vec::new();
    for p in entries(steamapps) {
        let n = lower_name(&p);
        if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let (Some(name), Some(dir)) = (acf_value(&text, "name"), acf_value(&text, "installdir")) else { continue };
        let dir = steamapps.join("common").join(dir);
        if !dir.is_dir() || is_steam_tool(&name) {
            continue;
        }
        let mut d = describe(&dir, Some(&name), None, Source::Steam);
        d.steam_app_id = acf_value(&text, "appid").and_then(|v| v.parse().ok()).or(d.steam_app_id);
        out.push(d);
    }
    out
}

fn is_steam_tool(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("steamworks common redistributables") || n.starts_with("proton ") || n.starts_with("steam linux runtime")
}

// ---------- Epic ----------

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicItem {
    display_name: Option<String>,
    install_location: Option<String>,
    launch_executable: Option<String>,
    #[serde(default)]
    app_categories: Vec<String>,
}

/// Games from the Epic launcher's `*.item` manifests.
pub fn epic_games(manifests_dir: &Path) -> Vec<Detected> {
    let mut out = Vec::new();
    for p in entries(manifests_dir) {
        if !lower_name(&p).ends_with(".item") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let Ok(item) = serde_json::from_str::<EpicItem>(&text) else { continue };
        if !item.app_categories.is_empty() && !item.app_categories.iter().any(|c| c == "games") {
            continue;
        }
        let Some(loc) = item.install_location else { continue };
        let dir = PathBuf::from(loc);
        if !dir.is_dir() {
            continue;
        }
        let exe = item.launch_executable.map(|e| dir.join(e));
        out.push(describe(&dir, item.display_name.as_deref(), exe, Source::Epic));
    }
    out
}

// ---------- Folder scan ----------

const SKIP: &[&str] = &[
    "windows", "$recycle.bin", "system volume information", "windowsapps", "winsxs", "node_modules",
    ".git", ".svn", "playbackengines", "_storage_", "reframework", "natives", "pak_mods", "recovery",
    "msocache", "$windows.~bt", "$windows.~ws", "config.msi", "programdata\\microsoft",
    "appdata\\local\\temp", "appdata\\local\\microsoft", "appdata\\local\\packages", ".cargo", ".rustup",
    "target", "site-packages", ".venv", "venv", "android", ".gradle", ".nuget",
];

fn skip_dir(p: &Path) -> bool {
    let n = lower_name(p);
    if SKIP.iter().any(|s| !s.contains('\\') && *s == n) {
        return true;
    }
    let full = p.to_string_lossy().to_lowercase().replace('/', "\\");
    SKIP.iter().any(|s| s.contains('\\') && full.ends_with(s))
}

/// Bytes of real game data a folder needs before a Steam API DLL alone counts as a game.
/// Keeps out backup folders that hold only an exe, and tools that ship `steam_api.dll`.
pub const MIN_GAME_DATA: u64 = 100 * 1024 * 1024;

/// Sum of files that are not exes, DLLs or copies of an exe (same stem), up to 3 levels deep.
/// Stops as soon as `MIN_GAME_DATA` is reached.
fn has_game_data(dir: &Path) -> bool {
    let exe_stems: Vec<String> = entries(dir)
        .iter()
        .filter(|p| is_exe(p))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .collect();
    let mut total = 0u64;
    for e in walkdir::WalkDir::new(dir).max_depth(3).into_iter().flatten().take(20_000) {
        if !e.file_type().is_file() {
            continue;
        }
        let p = e.path();
        let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "exe" || ext == "dll" || exe_stems.contains(&stem) {
            continue;
        }
        total += e.metadata().map(|m| m.len()).unwrap_or(0);
        if total >= MIN_GAME_DATA {
            return true;
        }
    }
    false
}

/// One folder listing, read once.
struct Listing {
    files: Vec<(String, PathBuf)>,
    dirs: Vec<(String, PathBuf)>,
}

fn list(dir: &Path) -> Option<Listing> {
    let rd = fs::read_dir(dir).ok()?;
    let mut l = Listing { files: Vec::new(), dirs: Vec::new() };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_lowercase();
        // Junctions and symlinks are skipped: they loop and duplicate folders.
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            l.dirs.push((name, e.path()));
        } else if ft.is_file() {
            l.files.push((name, e.path()));
        }
    }
    Some(l)
}

/// The game root this folder belongs to, judged from its own listing.
fn game_root_from(dir: &Path, l: &Listing) -> Option<PathBuf> {
    let has = |n: &str| l.files.iter().any(|(f, _)| f == n);
    if has("re_chunk_000.pak") {
        return Some(dir.to_path_buf());
    }
    if has("unityplayer.dll") && l.dirs.iter().any(|(d, _)| d.len() > 5 && d.ends_with("_data")) {
        return Some(dir.to_path_buf());
    }
    let arch = lower_name(dir);
    if matches!(arch.as_str(), "win64" | "wingdk" | "win32")
        && dir.parent().map(|p| lower_name(p) == "binaries").unwrap_or(false)
        && l.files.iter().any(|(f, _)| f.ends_with(".exe") && f.contains("-shipping"))
    {
        return dir.parent()?.parent()?.parent().map(Path::to_path_buf);
    }
    if (has("steam_api64.dll") || has("steam_api.dll"))
        && l.files.iter().any(|(_, p)| exe_ok(p))
        && has_game_data(dir)
    {
        return Some(dir.to_path_buf());
    }
    None
}

/// Does this folder itself look like a game root?
pub fn looks_like_game(dir: &Path) -> bool {
    if engine_of(dir) != Engine::Unknown {
        return true;
    }
    list(dir).and_then(|l| game_root_from(dir, &l)).is_some()
}

pub struct ScanProgress {
    pub dirs: u64,
    pub found: usize,
}

/// Walk `roots` for game folders. Each folder is listed once. Stops early when `cancel` is
/// set, and never walks inside a folder already recognised as a game. `progress` is called
/// about every 2,000 folders.
pub fn scan(roots: &[PathBuf], cancel: &AtomicBool, mut progress: impl FnMut(&ScanProgress)) -> Vec<Detected> {
    let mut out: Vec<Detected> = Vec::new();
    let mut found_roots: Vec<PathBuf> = Vec::new();
    let mut seen: u64 = 0;
    let mut stack: Vec<PathBuf> = roots.iter().filter(|r| r.is_dir()).cloned().collect();
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if found_roots.iter().any(|r| dir.starts_with(r)) {
            continue;
        }
        seen += 1;
        if seen.is_multiple_of(2000) {
            progress(&ScanProgress { dirs: seen, found: out.len() });
        }
        let Some(l) = list(&dir) else { continue };
        if let Some(root) = game_root_from(&dir, &l) {
            if !found_roots.iter().any(|r| crate::games::same_path(r, &root)) {
                out.push(describe(&root, None, None, Source::Scan));
                found_roots.push(root);
            }
            continue;
        }
        for (_, p) in l.dirs {
            if !skip_dir(&p) {
                stack.push(p);
            }
        }
    }
    progress(&ScanProgress { dirs: seen, found: out.len() });
    out
}

/// Merge lists from all sources, one entry per folder. Store names win over folder names.
pub fn merge(lists: Vec<Vec<Detected>>) -> Vec<Detected> {
    let mut out: Vec<Detected> = Vec::new();
    for list in lists {
        for d in list {
            if let Some(e) = out.iter_mut().find(|e| crate::games::same_path(&e.dir, &d.dir)) {
                for s in d.sources {
                    if !e.sources.contains(&s) {
                        e.sources.push(s);
                    }
                }
                if e.sources.first() == Some(&Source::Scan) && d.name != folder_name(&d.dir) {
                    e.name = d.name;
                }
                e.steam_app_id = e.steam_app_id.or(d.steam_app_id);
                e.exe = e.exe.take().or(d.exe);
            } else {
                out.push(d);
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of `MIN_GAME_DATA` bytes, made without writing them.
    fn big(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::File::create(p).unwrap().set_len(MIN_GAME_DATA).unwrap();
    }

    fn touch(p: &Path, bytes: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; bytes]).unwrap();
    }

    /// RE4 as it sits on the Desktop: no store, emulator ini, ReShade.
    fn re4(root: &Path) -> PathBuf {
        let g = root.join("RESIDENT EVIL 4");
        touch(&g.join("re4.exe"), 4000);
        touch(&g.join("CrashReport.exe"), 9000);
        touch(&g.join("InstallerMessage.exe"), 100);
        touch(&g.join("re_chunk_000.pak"), 10);
        touch(&g.join("steam_api64.dll"), 10);
        fs::write(g.join("steam_emu.ini"), "[Settings]\nAppId=2050650\n").unwrap();
        g
    }

    #[test]
    fn re_engine_folder() {
        let d = tempfile::tempdir().unwrap();
        let g = re4(d.path());
        let x = describe(&g, None, None, Source::Scan);
        assert_eq!(x.engine, Engine::ReEngine);
        assert_eq!(x.name, "RESIDENT EVIL 4");
        assert!(x.exe.unwrap().ends_with("re4.exe"), "crash reporter is bigger but must not win");
        assert_eq!(x.steam_app_id, Some(2050650));
        assert!(x.anti_cheat.is_empty());
    }

    #[test]
    fn unity_mono_and_il2cpp() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("Hollow");
        touch(&g.join("Hollow.exe"), 10);
        touch(&g.join("UnityCrashHandler64.exe"), 99);
        touch(&g.join("UnityPlayer.dll"), 10);
        fs::create_dir_all(g.join("Hollow_Data")).unwrap();
        assert_eq!(engine_of(&g), Engine::UnityMono);
        assert!(main_exe(&g, Engine::UnityMono).unwrap().ends_with("Hollow.exe"));
        touch(&g.join("GameAssembly.dll"), 10);
        assert_eq!(engine_of(&g), Engine::UnityIl2cpp);
    }

    #[test]
    fn unreal_with_eac() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("Shooter");
        touch(&g.join("Shooter.exe"), 10);
        touch(&g.join("Shooter/Binaries/Win64/Shooter-Win64-Shipping.exe"), 500);
        fs::create_dir_all(g.join("Shooter/Binaries/Win64/EasyAntiCheat")).unwrap();
        let x = describe(&g, None, None, Source::Scan);
        assert_eq!(x.engine, Engine::Unreal);
        assert!(x.exe.unwrap().ends_with("Shooter.exe"));
        assert_eq!(x.anti_cheat, vec!["Easy Anti-Cheat".to_string()]);
    }

    #[test]
    fn unreal_editor_is_not_a_game() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("UE_5.4");
        touch(&g.join("Engine/Binaries/Win64/UnrealEditor.exe"), 10);
        assert!(!looks_like_game(&g));
    }

    #[test]
    fn battleye_detected() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("Arma");
        touch(&g.join("arma.exe"), 10);
        fs::create_dir_all(g.join("BattlEye")).unwrap();
        assert_eq!(anti_cheat_of(&g), vec!["BattlEye".to_string()]);
    }

    #[test]
    fn steam_manifests_across_libraries() {
        let d = tempfile::tempdir().unwrap();
        let steam = d.path().join("Steam");
        let lib2 = d.path().join("D_SteamLibrary");
        // Steam writes Windows paths with doubled backslashes; forward slashes keep the test portable.
        let vdf = format!(
            "\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}\n",
            steam.to_string_lossy().replace('\\', "/"),
            lib2.to_string_lossy().replace('\\', "/")
        );
        fs::create_dir_all(steam.join("steamapps")).unwrap();
        fs::write(steam.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        fs::create_dir_all(lib2.join("steamapps/common/Onimusha Way of the Sword")).unwrap();
        touch(&lib2.join("steamapps/common/Onimusha Way of the Sword/OnimushaWotS.exe"), 10);
        fs::write(lib2.join("steamapps/appmanifest_2638890.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"2638890\"\n\t\"name\"\t\t\"Onimusha: Way of the Sword\"\n\t\"installdir\"\t\t\"Onimusha Way of the Sword\"\n}\n").unwrap();
        fs::write(lib2.join("steamapps/appmanifest_228980.acf"),
            "\"AppState\" { \"appid\" \"228980\" \"name\" \"Steamworks Common Redistributables\" \"installdir\" \"Steamworks Shared\" }").unwrap();
        fs::create_dir_all(lib2.join("steamapps/common/Steamworks Shared")).unwrap();
        let libs = steam_libraries(&steam);
        assert_eq!(libs.len(), 2);
        let games: Vec<Detected> = libs.iter().flat_map(|l| steam_games(l)).collect();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].name, "Onimusha: Way of the Sword");
        assert_eq!(games[0].steam_app_id, Some(2638890));
        assert!(games[0].exe.as_ref().unwrap().ends_with("OnimushaWotS.exe"));
    }

    #[test]
    fn epic_manifest() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("Games/Hades");
        touch(&g.join("x64/Hades.exe"), 10);
        let m = d.path().join("Manifests");
        fs::create_dir_all(&m).unwrap();
        let item = serde_json::json!({"DisplayName":"Hades","InstallLocation":g,"LaunchExecutable":"x64/Hades.exe","AppCategories":["public","games","applications"]});
        fs::write(m.join("abc.item"), item.to_string()).unwrap();
        let plugin = serde_json::json!({"DisplayName":"Plugin","InstallLocation":g,"AppCategories":["plugins"]});
        fs::write(m.join("def.item"), plugin.to_string()).unwrap();
        let games = epic_games(&m);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].name, "Hades");
        assert!(games[0].exe.as_ref().unwrap().ends_with("Hades.exe"));
    }

    #[test]
    fn scan_finds_games_anywhere_and_skips_noise() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        re4(&root.join("Users/N/Desktop"));
        let u = root.join("D/Stuff/Old Games/Hollow");
        touch(&u.join("Hollow.exe"), 10);
        touch(&u.join("UnityPlayer.dll"), 10);
        fs::create_dir_all(u.join("Hollow_Data/Managed")).unwrap();
        // Generic Steam game, any engine.
        touch(&root.join("E/Indie/Celeste/Celeste.exe"), 10);
        touch(&root.join("E/Indie/Celeste/steam_api.dll"), 10);
        big(&root.join("E/Indie/Celeste/Content/data.pak"));
        // Backup folder: real exe and Steam DLL, but no game data.
        touch(&root.join("Users/N/Desktop/Crack Backup/RUNE/re4.exe"), 4000);
        touch(&root.join("Users/N/Desktop/Crack Backup/RUNE/re4.rne"), 4000);
        touch(&root.join("Users/N/Desktop/Crack Backup/RUNE/steam_api64.dll"), 10);
        // Unreal game found from deep inside: root is three levels up from Binaries/Win64.
        touch(&root.join("Games/Wukong/b1/Binaries/Win64/b1-Win64-Shipping.exe"), 10);
        touch(&root.join("Games/Wukong/b1.exe"), 10);
        // Noise: a Unity editor folder, node_modules with an exe, Windows.
        touch(&root.join("Hub/Editor/Data/PlaybackEngines/win/UnityPlayer.dll"), 10);
        fs::create_dir_all(root.join("Hub/Editor/Data/PlaybackEngines/win/Variations_Data")).unwrap();
        touch(&root.join("proj/node_modules/electron/dist/steam_api64.dll"), 10);
        touch(&root.join("proj/node_modules/electron/dist/electron.exe"), 10);
        touch(&root.join("Windows/System32/x/steam_api.dll"), 10);
        touch(&root.join("Windows/System32/x/a.exe"), 10);
        // A game nested in another game's folder is not walked.
        touch(&root.join("Users/N/Desktop/RESIDENT EVIL 4/dlc/inner/steam_api.dll"), 10);
        touch(&root.join("Users/N/Desktop/RESIDENT EVIL 4/dlc/inner/inner.exe"), 10);

        let cancel = AtomicBool::new(false);
        let found = scan(&[root.to_path_buf()], &cancel, |_| {});
        let mut names: Vec<_> = found.iter().map(|g| g.name.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["Celeste", "Hollow", "RESIDENT EVIL 4", "Wukong"]);
    }

    #[test]
    fn scan_can_be_cancelled() {
        let d = tempfile::tempdir().unwrap();
        re4(d.path());
        let cancel = AtomicBool::new(true);
        assert!(scan(&[d.path().to_path_buf()], &cancel, |_| {}).is_empty());
    }

    #[test]
    fn merge_keeps_store_name_and_all_sources() {
        let d = tempfile::tempdir().unwrap();
        let g = re4(d.path());
        let scanned = describe(&g, None, None, Source::Scan);
        let steam = describe(&g, Some("Resident Evil 4"), None, Source::Steam);
        let m = merge(vec![vec![scanned], vec![steam]]);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].name, "Resident Evil 4");
        assert_eq!(m[0].sources, vec![Source::Scan, Source::Steam]);
    }
}
