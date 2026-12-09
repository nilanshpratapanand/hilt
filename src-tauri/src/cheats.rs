//! Hilt's own cheats, driven by the cheat catalog (`catalog/` in the repo, embedded at build
//! time). Per game, an engine-side script (for RE Engine: a REFramework Lua autorun) reads
//! `<data_dir>/cheats.ini` and reports what it is doing in `<data_dir>/cheats_status.json`.

use hilt_core::catalog::{Args, Catalog, Cheat, Control, Engine, Game, Readout, Status};
use include_dir::{Dir, include_dir};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

static CATALOG_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../catalog");

fn collect<'a>(dir: &'a Dir<'a>, out: &mut Vec<(String, &'a str)>) {
    for f in dir.files() {
        if let Some(text) = f.contents_utf8() {
            out.push((f.path().to_string_lossy().replace('\\', "/"), text));
        }
    }
    for d in dir.dirs() {
        collect(d, out);
    }
}

/// The embedded catalog. A broken catalog is caught by `cargo test` (see below); at run time it
/// is reported as "no cheats" rather than crashing the app.
pub fn catalog() -> &'static Catalog {
    static CAT: OnceLock<Catalog> = OnceLock::new();
    CAT.get_or_init(|| {
        let mut files = Vec::new();
        collect(&CATALOG_DIR, &mut files);
        Catalog::from_files(files.iter().map(|(p, t)| (p.as_str(), *t))).unwrap_or_else(|e| {
            eprintln!("{e}");
            Catalog::default()
        })
    })
}

/// Every game Hilt has its own cheat list for, for the all-games pages.
#[tauri::command]
pub fn catalog_games() -> Vec<&'static Game> {
    catalog().games.values().collect()
}

/// The cheat list for a game: its own catalog entry if Hilt has one, otherwise the pack for
/// the engine found in its folder (any RE Engine game gets the RE Engine pack).
pub fn entry(dir: &Path, known_id: Option<&str>) -> Option<(&'static Game, &'static Engine)> {
    let cat = catalog();
    if let Some(g) = known_id.and_then(|id| cat.game(id)) {
        return Some((g, cat.engine_of(g)));
    }
    // A game added by hand or by detection: match the catalog by an exe in its folder.
    if let Some(g) = cat.games.values().find(|g| g.exe.iter().any(|e| dir.join(e).is_file())) {
        return Some((g, cat.engine_of(g)));
    }
    let engine_id = match hilt_core::detect::engine_of(dir) {
        hilt_core::detect::Engine::ReEngine => "re-engine",
        hilt_core::detect::Engine::RpgMaker if hilt_core::detect::anti_cheat_of(dir).is_empty() => "rpg-maker",
        _ => return None,
    };
    let e = cat.engines.get(engine_id)?;
    Some((e.pack.as_ref()?, e))
}

/// The bytes that get installed: the script text, or for a compiled plugin the DLL the catalog
/// holds as base64.
fn payload(g: &Game, e: &Engine) -> Result<Vec<u8>, String> {
    if e.ext() != ".dll" {
        return Ok(g.script.as_bytes().to_vec());
    }
    use base64::Engine as _;
    let text: String = g.script.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::prelude::BASE64_STANDARD.decode(text).map_err(|e| format!("{}: bad plugin data ({e})", g.id))?;
    if bytes.len() < 1024 || &bytes[..2] != b"MZ" {
        return Err(format!("{}: the plugin in the catalog isn't a DLL", g.id));
    }
    Ok(bytes)
}

struct Paths {
    script: PathBuf,
    script_rel: String,
    cfg: PathBuf,
    status: PathBuf,
}

fn paths(dir: &Path, g: &Game, e: &Engine) -> Paths {
    let base = if e.id == "rpg-maker" { hilt_core::detect::rpg_maker_root(dir).unwrap_or_else(|| dir.to_owned()) } else { dir.to_owned() };
    let script = base.join(&e.script_dir).join(&g.install_as);
    let script_rel = script.strip_prefix(dir).unwrap_or(&script).to_string_lossy().replace('\\', "/");
    Paths {
        script,
        script_rel,
        cfg: base.join(&e.data_dir).join("cheats.ini"),
        status: base.join(&e.data_dir).join("cheats_status.json"),
    }
}

#[derive(Serialize)]
pub struct CheatRow {
    id: String,
    label: String,
    key: String,
    help: String,
    category: String,
    verified: bool,
    notes: String,
    readout: Option<Readout>,
    control: Control,
    args: Option<Args>,
    /// Toggle: 0/1. Number/slider: the value. Button: how many times it was pressed.
    value: f64,
    /// Toggle on, or a number/slider away from its default.
    on: bool,
    /// What the player said after trying it: "works" or "broken" (cheat_reports.rs).
    report: Option<String>,
    /// The report was made on a different game build than the one installed now.
    report_old_build: bool,
}

impl CheatState {
    /// Fill in the player's own works / doesn't-work marks: id -> (result, same build?).
    pub fn with_reports(mut self, reports: &BTreeMap<String, (String, bool)>) -> Self {
        for c in &mut self.cheats {
            if let Some((result, same_build)) = reports.get(&c.id) {
                c.report = Some(result.clone());
                c.report_old_build = !same_build;
            }
        }
        self
    }

    pub fn has_cheat(&self, id: &str) -> bool {
        self.cheats.iter().any(|c| c.id == id)
    }
}

#[derive(Serialize)]
pub struct CheatState {
    supported: bool,
    /// Engine framework name, e.g. "REFramework".
    framework: String,
    /// The framework the script runs in is present in the game folder.
    framework_ok: bool,
    /// Hilt runs the script itself (memory engine); nothing is installed into the game.
    in_hilt: bool,
    script_path: String,
    reload_hint: String,
    menu_hint: String,
    installed: bool,
    outdated: bool,
    /// Status file written by the script in the last few seconds.
    live: bool,
    in_game: bool,
    hotkeys: bool,
    cheats: Vec<CheatRow>,
    values: Value,
    counters: Value,
    problems: Vec<String>,
}

fn read_cfg(p: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Ok(text) = fs::read_to_string(p) {
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    map
}

/// What a cheat holds when nothing has been set: off, or its default value.
fn default_value(c: &Cheat) -> f64 {
    c.args.as_ref().map(|a| a.default).unwrap_or(0.0)
}

fn value_of(c: &Cheat, map: &BTreeMap<String, String>) -> f64 {
    let v = map.get(&c.id).and_then(|s| s.parse::<f64>().ok());
    match (&c.args, v) {
        (Some(a), Some(v)) => a.fit(v),
        (None, Some(v)) => v,
        (_, None) => default_value(c),
    }
}

/// Numbers without a trailing `.0`, so `1`, `2.5`, `-15`.
fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v}") }
}

fn write_cfg(p: &Path, cheats: &[Cheat], map: &BTreeMap<String, String>) -> std::io::Result<()> {
    let mut out = String::from(
        "# Hilt cheats. Written by Hilt and by in-game hotkeys.\n# Switches: 1 = on, 0 = off. Numbers and sliders: the value. Buttons: a counter.\n",
    );
    for c in cheats {
        out.push_str(&format!("{}={}\n", c.id, fmt_num(value_of(c, map))));
    }
    out.push_str(&format!("hotkeys={}\n", map.get("hotkeys").map(String::as_str).unwrap_or("1")));
    hilt_core::paths::write_atomic(p, out.as_bytes())
}

fn unsupported(framework_ok: bool) -> CheatState {
    CheatState {
        supported: false,
        framework: String::new(),
        framework_ok,
        in_hilt: false,
        script_path: String::new(),
        reload_hint: String::new(),
        menu_hint: String::new(),
        installed: false,
        outdated: false,
        live: false,
        in_game: false,
        hotkeys: true,
        cheats: Vec::new(),
        values: Value::Null,
        counters: Value::Null,
        problems: Vec::new(),
    }
}

pub fn state(dir: &Path, known_id: Option<&str>, framework_ok: bool) -> CheatState {
    let Some((g, e)) = entry(dir, known_id) else { return unsupported(framework_ok) };
    let p = paths(dir, g, e);
    let cfg = read_cfg(&p.cfg);
    let script = fs::read(&p.script).ok();
    let rpg = e.id == "rpg-maker";
    // Memory-engine games: Hilt runs the script itself, nothing goes into the game folder.
    let framework_ok = rpg || e.in_hilt() || framework_ok;
    let installed = e.in_hilt()
        || (script.is_some() && (!rpg || p.script.parent().and_then(Path::parent).is_some_and(crate::rpg_party::enabled)));
    let outdated = match (&script, e.ext()) {
        _ if e.in_hilt() => false,
        (None, _) => false,
        (Some(b), ".dll") => payload(g, e).map(|want| *b != want).unwrap_or(false),
        (Some(b), _) => String::from_utf8_lossy(b).replace("\r\n", "\n") != g.script,
    };

    let fresh = fs::metadata(&p.status)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .map(|age| age.as_secs_f32() < 4.0)
        .unwrap_or(false);
    let status: Value = if fresh {
        fs::read_to_string(&p.status).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    let mut problems = Vec::new();
    if let Some(hooks) = status.get("hooks").and_then(Value::as_object) {
        for (k, v) in hooks {
            if v.as_str() != Some("ok") {
                problems.push(format!("Hook {k}: {}", v.as_str().unwrap_or("?")));
            }
        }
    }
    if let Some(errs) = status.get("errors").and_then(Value::as_object) {
        for (k, v) in errs {
            problems.push(format!("{k}: {}", v.as_str().unwrap_or("?")));
        }
    }

    CheatState {
        supported: true,
        framework: e.framework.clone(),
        framework_ok,
        in_hilt: e.in_hilt(),
        script_path: p.script_rel,
        reload_hint: e.reload_hint.clone(),
        menu_hint: e.menu_hint.clone(),
        installed,
        outdated,
        live: fresh,
        in_game: status.get("in_game").and_then(Value::as_bool).unwrap_or(false),
        hotkeys: cfg.get("hotkeys").map(|v| v == "1").unwrap_or(true),
        cheats: g
            .cheats
            .iter()
            .map(|c| CheatRow {
                id: c.id.clone(),
                label: c.name.clone(),
                key: c.hotkey.clone(),
                help: c.help.clone(),
                category: c.category.clone(),
                verified: c.status == Status::Verified,
                notes: c.notes.clone(),
                readout: c.readout.clone(),
                control: c.control,
                args: c.args.clone(),
                value: value_of(c, &cfg),
                on: match c.control {
                    Control::Toggle => value_of(c, &cfg) == 1.0,
                    Control::Number | Control::Slider => (value_of(c, &cfg) - default_value(c)).abs() > 1e-9,
                    Control::Button => false,
                },
                report: None,
                report_old_build: false,
            })
            .collect(),
        values: status.get("values").cloned().unwrap_or(Value::Null),
        counters: status.get("counters").cloned().unwrap_or(Value::Null),
        problems,
    }
}

fn need(dir: &Path, known_id: Option<&str>) -> Result<(&'static Game, &'static Engine), String> {
    entry(dir, known_id).ok_or_else(|| "Hilt has no cheats for this game yet.".to_string())
}

pub fn install(dir: &Path, known_id: Option<&str>) -> Result<(), String> {
    let (g, e) = need(dir, known_id)?;
    let p = paths(dir, g, e);
    if e.id == "rpg-maker" {
        let _lock = crate::rpg_party::REGISTRY_EDIT.lock().map_err(|e| e.to_string())?;
        let js = p.script.parent().and_then(Path::parent).ok_or("Missing plugin directory.")?;
        crate::rpg_party::check_script(&p.script)?;
        let existed = p.script.exists();
        if !p.cfg.exists() { write_cfg(&p.cfg, &g.cheats, &BTreeMap::new()).map_err(|e| e.to_string())?; }
        hilt_core::paths::write_atomic(&p.script,g.script.as_bytes()).map_err(|e| e.to_string())?;
        if let Err(err) = crate::rpg_party::register(js,true) {
            if !existed { fs::remove_file(&p.script).map_err(|e| e.to_string())?; }
            return Err(err);
        }
        return Ok(());
    }
    if e.in_hilt() {
        if !p.cfg.exists() {
            write_cfg(&p.cfg, &g.cheats, &BTreeMap::new()).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    // A game-specific script replaces the engine pack's (both would fight over cheats.ini).
    if let Some(pack) = e.pack.as_ref().filter(|pk| pk.install_as != g.install_as) {
        let old = dir.join(&e.script_dir).join(&pack.install_as);
        if old.exists() {
            fs::remove_file(&old).map_err(|e| e.to_string())?;
        }
    }
    hilt_core::paths::write_atomic(&p.script, &payload(g, e)?).map_err(|e| e.to_string())?;
    if !p.cfg.exists() {
        write_cfg(&p.cfg, &g.cheats, &BTreeMap::new()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn uninstall(dir: &Path, known_id: Option<&str>) -> Result<(), String> {
    let (g, e) = need(dir, known_id)?;
    if e.in_hilt() {
        return Ok(());
    }
    let p = paths(dir, g, e);
    let _lock = if e.id == "rpg-maker" { Some(crate::rpg_party::REGISTRY_EDIT.lock().map_err(|e| e.to_string())?) } else { None };
    if e.id == "rpg-maker" {
        crate::rpg_party::check_script(&p.script)?;
        crate::rpg_party::register(p.script.parent().and_then(Path::parent).ok_or("Missing plugin directory.")?, false)?;
    }
    if p.script.exists() {
        fs::remove_file(p.script).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Set a number or slider (clamped and snapped to its limits), switch a toggle (non-zero = on),
/// or press a button (its counter goes up by one; the script acts once per change).
pub fn set_value(dir: &Path, known_id: Option<&str>, key: &str, value: f64) -> Result<(), String> {
    let (g, e) = need(dir, known_id)?;
    let c = g.cheats.iter().find(|c| c.id == key).ok_or("Unknown cheat.")?;
    let p = paths(dir, g, e);
    let mut map = read_cfg(&p.cfg);
    let new = match c.control {
        Control::Toggle => if value != 0.0 { 1.0 } else { 0.0 },
        Control::Number | Control::Slider => c.args.as_ref().map(|a| a.fit(value)).unwrap_or(value),
        Control::Button => value_of(c, &map) + 1.0,
    };
    map.insert(key.to_string(), fmt_num(new));
    write_cfg(&p.cfg, &g.cheats, &map).map_err(|e| e.to_string())
}

pub fn set(dir: &Path, known_id: Option<&str>, key: &str, on: bool) -> Result<(), String> {
    let (g, e) = need(dir, known_id)?;
    if key != "hotkeys" && !g.cheats.iter().any(|c| c.id == key) {
        return Err("Unknown cheat.".into());
    }
    let p = paths(dir, g, e);
    let mut map = read_cfg(&p.cfg);
    map.insert(key.to_string(), if on { "1" } else { "0" }.to_string());
    write_cfg(&p.cfg, &g.cheats, &map).map_err(|e| e.to_string())
}

/// Turn every cheat off (used before removing the script).
pub fn all_off(dir: &Path, known_id: Option<&str>) -> Result<(), String> {
    let (g, e) = need(dir, known_id)?;
    let p = paths(dir, g, e);
    let mut map = read_cfg(&p.cfg);
    for c in &g.cheats {
        // Buttons keep their counter so the script doesn't see a press.
        if c.control != Control::Button {
            map.insert(c.id.clone(), fmt_num(default_value(c)));
        }
    }
    write_cfg(&p.cfg, &g.cheats, &map).map_err(|e| e.to_string())
}

// ---------- for Hilt's own memory-engine runner (memrun.rs) ----------

/// Every cheat's current value (clamped), plus `hotkeys` (1 = in-game keys on).
pub fn values(dir: &Path, known_id: Option<&str>) -> BTreeMap<String, f64> {
    let Some((g, e)) = entry(dir, known_id) else { return BTreeMap::new() };
    let map = read_cfg(&paths(dir, g, e).cfg);
    let mut out: BTreeMap<String, f64> = g.cheats.iter().map(|c| (c.id.clone(), value_of(c, &map))).collect();
    out.insert("hotkeys".into(), if map.get("hotkeys").map(|v| v == "1").unwrap_or(true) { 1.0 } else { 0.0 });
    out
}

/// A cheat's hotkey was pressed in game: flip a toggle, press a button, or step a number or
/// slider up (down with Shift).
pub fn hotkey(dir: &Path, known_id: Option<&str>, key: &str, shift: bool) -> Result<(), String> {
    let (g, e) = need(dir, known_id)?;
    let c = g.cheats.iter().find(|c| c.id == key).ok_or("Unknown cheat.")?;
    let map = read_cfg(&paths(dir, g, e).cfg);
    let v = value_of(c, &map);
    match (c.control, &c.args) {
        (Control::Toggle, _) => set(dir, known_id, key, v == 0.0),
        (Control::Button, _) => set_value(dir, known_id, key, 1.0),
        (_, Some(a)) => set_value(dir, known_id, key, if shift { v - a.step } else { v + a.step }),
        (_, None) => Ok(()),
    }
}

/// Where the runner writes what the script reported (the same file in-game scripts write).
pub fn status_path(dir: &Path, known_id: Option<&str>) -> Option<PathBuf> {
    let (g, e) = entry(dir, known_id)?;
    Some(paths(dir, g, e).status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpg_maker_pack_installs_sends_commands_and_uninstalls() {
        for (base,core) in [("www","rpg_core.js"),("","rmmz_core.js")] {
            let folder=tempfile::tempdir().unwrap();
            let dir=folder.path();
            let js=dir.join(base).join("js");
            fs::create_dir_all(&js).unwrap();
            fs::write(js.join(core),"").unwrap();
            let original="// plugins\nvar $plugins =\n[{\"name\":\"Other\",\"status\":true,\"parameters\":{}}];\n";
            fs::write(js.join("plugins.js"),original).unwrap();
            install(dir,None).unwrap();
            install(dir,None).unwrap();
            let s=state(dir,None,false);
            assert!(s.supported && s.installed && s.framework_ok && !s.outdated);
            assert_eq!(s.cheats.len(),4);
            set_value(dir,None,"party_gold",1.).unwrap();
            assert!(fs::read_to_string(dir.join(base).join("hilt/cheats.ini")).unwrap().contains("party_gold=1"));
            assert_eq!(fs::read_to_string(js.join("plugins.js.before-hilt-party")).unwrap(),original);
            uninstall(dir,None).unwrap();
            assert!(!state(dir,None,false).installed);
            let registry=fs::read_to_string(js.join("plugins.js")).unwrap();
            assert!(registry.contains("Other") && !registry.contains("HiltPartyTools"));
        }
    }

    #[test]
    fn re_engine_game_without_entry_gets_the_pack() {
        let d = tempfile::tempdir().unwrap();
        assert!(entry(d.path(), None).is_none());
        fs::write(d.path().join("re_chunk_000.pak"), b"").unwrap();
        let (g, e) = entry(d.path(), None).expect("pack");
        assert_eq!(g.id, "re-engine-pack");
        assert_eq!(e.id, "re-engine");
        assert!(g.cheats.iter().any(|c| c.id == "game_speed"));
        // A known game keeps its own list.
        let (g, _) = entry(d.path(), Some("onimusha-wots")).unwrap();
        assert_eq!(g.id, "onimusha-wots");
    }

    #[test]
    fn catalog_game_found_by_exe_in_folder() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("re_chunk_000.pak"), b"").unwrap();
        fs::write(d.path().join("re4.exe"), b"").unwrap();
        let (g, _) = entry(d.path(), None).expect("re4");
        assert_eq!(g.id, "re4");
        assert_eq!(g.cheats.len(), 12);
    }

    #[test]
    fn values_are_clamped_and_written() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("re_chunk_000.pak"), b"").unwrap();
        install(d.path(), None).unwrap();
        set_value(d.path(), None, "game_speed", 2.34).unwrap();
        set_value(d.path(), None, "fov_add", 500.0).unwrap();
        let ini = fs::read_to_string(d.path().join("reframework/data/hilt/cheats.ini")).unwrap();
        assert!(ini.contains("game_speed=2.3\n"), "{ini}");
        assert!(ini.contains("fov_add=60\n"), "{ini}");
        let st = state(d.path(), None, true);
        let speed = st.cheats.iter().find(|c| c.id == "game_speed").unwrap();
        assert_eq!(speed.value, 2.3);
        assert!(speed.on);
        all_off(d.path(), None).unwrap();
        let st = state(d.path(), None, true);
        assert!(st.cheats.iter().all(|c| !c.on));
        assert!(set_value(d.path(), None, "nope", 1.0).is_err());
    }

    #[test]
    fn game_script_replaces_pack_script() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("re_chunk_000.pak"), b"").unwrap();
        install(d.path(), None).unwrap();
        let pack_script = d.path().join("reframework/autorun/hilt_engine.lua");
        assert!(pack_script.exists());
        install(d.path(), Some("onimusha-wots")).unwrap();
        assert!(!pack_script.exists());
        assert!(d.path().join("reframework/autorun/hilt_cheats.lua").exists());
    }

    #[test]
    fn embedded_catalog_is_valid() {
        let mut files = Vec::new();
        collect(&CATALOG_DIR, &mut files);
        let cat = Catalog::from_files(files.iter().map(|(p, t)| (p.as_str(), *t))).expect("catalog must load");
        let g = cat.game("onimusha-wots").expect("Onimusha is in the catalog");
        assert_eq!(g.cheats.len(), 11);
        // Same ids, hotkeys and file names as before the catalog, so existing installs keep working.
        let keys: Vec<_> = g.cheats.iter().map(|c| (c.id.as_str(), c.hotkey.as_str())).collect();
        for want in [
            ("god_mode", "F1"),
            ("inf_health", "F2"),
            ("inf_rikido", "F3"),
            ("max_oni_power", "F4"),
            ("max_oni_form", "F5"),
            ("max_ultimate", "F6"),
            ("max_skill", "F7"),
            ("oni_vision", "F8"),
            ("fast_bow", "F9"),
            ("inf_buffs", "F10"),
            ("auto_absorb", "F11"),
        ] {
            assert!(keys.contains(&want), "{want:?}");
        }
        let (_, e) = entry(Path::new("G"), Some("onimusha-wots")).unwrap();
        assert_eq!(paths(Path::new("G"), g, e).script_rel, "reframework/autorun/hilt_cheats.lua");
    }

    #[test]
    fn hollow_knight_installs_the_plugin_dll() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("hollow_knight.exe"), b"").unwrap();
        let (g, e) = entry(d.path(), None).expect("found by exe");
        assert_eq!((g.id.as_str(), e.id.as_str(), e.ext()), ("hollow-knight", "unity-bepinex", ".dll"));
        assert_eq!(g.cheats.len(), 12);
        install(d.path(), None).unwrap();
        let dll = d.path().join("BepInEx/plugins/HiltHollowKnight.dll");
        let bytes = fs::read(&dll).unwrap();
        assert_eq!(&bytes[..2], b"MZ");
        let s = state(d.path(), None, true);
        assert!(s.supported && s.installed && !s.outdated, "fresh install is current");
        assert_eq!(s.script_path, "BepInEx/plugins/HiltHollowKnight.dll");
        fs::write(&dll, [b"MZ".as_slice(), &[0u8; 2000]].concat()).unwrap();
        assert!(state(d.path(), None, true).outdated, "a different DLL is outdated");
        set_value(d.path(), None, "run_speed", 1.6).unwrap();
        let ini = fs::read_to_string(d.path().join("hilt/cheats.ini")).unwrap();
        assert!(ini.contains("run_speed=1.5\n"), "{ini}");
        uninstall(d.path(), None).unwrap();
        assert!(!dll.exists());
    }

    #[test]
    fn cfg_roundtrip() {
        let id = Some("onimusha-wots");
        let d = std::env::temp_dir().join(format!("hilt-cheat-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        install(&d, id).unwrap();
        assert!(d.join("reframework/autorun/hilt_cheats.lua").exists());
        assert!(d.join("reframework/data/hilt/cheats.ini").exists());
        set(&d, id, "god_mode", true).unwrap();
        set(&d, id, "hotkeys", false).unwrap();
        assert!(set(&d, id, "nope", true).is_err());
        let s = state(&d, id, true);
        assert!(s.supported && s.installed && !s.outdated && !s.live);
        assert!(s.cheats.iter().find(|c| c.id == "god_mode").unwrap().on);
        assert!(!s.hotkeys);
        all_off(&d, id).unwrap();
        assert!(state(&d, id, true).cheats.iter().all(|c| !c.on));
        uninstall(&d, id).unwrap();
        assert!(!d.join("reframework/autorun/hilt_cheats.lua").exists());
        assert!(!state(&d, Some("other-game"), true).supported);
        assert!(install(&d, None).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn memory_engine_game_installs_nothing_and_takes_hotkeys() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("sekiro.exe"), b"").unwrap();
        let (g, e) = entry(d.path(), None).expect("found by exe");
        assert_eq!((g.id.as_str(), e.id.as_str()), ("sekiro", "memory"));
        assert!(e.in_hilt());
        let s = state(d.path(), None, false);
        assert!(s.supported && s.installed && s.framework_ok && !s.outdated);
        install(d.path(), None).unwrap();
        assert!(!d.path().join("hilt/cheats.lua").exists(), "the script stays in Hilt");
        hotkey(d.path(), None, "inf_items", false).unwrap();
        hotkey(d.path(), None, "game_speed", false).unwrap();
        hotkey(d.path(), None, "game_speed", false).unwrap();
        hotkey(d.path(), None, "player_speed", true).unwrap();
        let v = values(d.path(), None);
        assert_eq!((v["inf_items"], v["game_speed"], v["player_speed"], v["hotkeys"]), (1.0, 1.2, 0.9, 1.0));
        hotkey(d.path(), None, "inf_items", false).unwrap();
        assert_eq!(values(d.path(), None)["inf_items"], 0.0);
        assert!(status_path(d.path(), None).unwrap().ends_with("hilt/cheats_status.json"));
        uninstall(d.path(), None).unwrap();
    }

    /// Map a PE file the way Windows loads it (headers + sections at their RVAs).
    fn map_pe(file: &[u8]) -> Vec<u8> {
        let u16_at = |o: usize| u16::from_le_bytes([file[o], file[o + 1]]) as usize;
        let u32_at = |o: usize| u32::from_le_bytes(file[o..o + 4].try_into().unwrap()) as usize;
        let pe = u32_at(0x3C);
        let (nsec, opt) = (u16_at(pe + 6), u16_at(pe + 20));
        let size_of_image = u32_at(pe + 24 + 56);
        let headers = u32_at(pe + 24 + 60);
        let mut img = vec![0u8; size_of_image];
        img[..headers].copy_from_slice(&file[..headers]);
        for i in 0..nsec {
            let s = pe + 24 + opt + i * 40;
            let (va, raw_size, raw) = (u32_at(s + 12), u32_at(s + 16), u32_at(s + 20));
            let n = raw_size.min(file.len().saturating_sub(raw)).min(size_of_image - va);
            img[va..va + n].copy_from_slice(&file[raw..raw + n]);
        }
        img
    }

    /// The Sekiro script against the user's real sekiro.exe, mapped into a fake process: every
    /// pattern must be found, and the switches must land on the addresses the research found for
    /// v1.06. Skipped when the exe isn't on this PC (set HILT_SEKIRO_EXE to point at it).
    #[test]
    fn sekiro_script_against_the_real_exe() {
        let path = std::env::var("HILT_SEKIRO_EXE").unwrap_or_else(|_| r"C:\Users\Nilansh\Desktop\Sekiro\sekiro.exe".into());
        let Ok(file) = fs::read(&path) else {
            eprintln!("skipped: {path} not found");
            return;
        };
        let base = 0x1_4000_0000u64;
        let mut img = map_pe(&file);
        // A player object behind WorldChrMan, as in game, so the player-speed chain resolves:
        // [wcm]+0x88 -> player; player+0x1FF8 -> modules; modules+0x28 -> behaviour; +0xD00 speed.
        let (wcm, player, modules, behave) = (0x3D7A1E0usize, 0x10_0000u64, 0x20_0000u64, 0x30_0000u64);
        let fake_obj = 0x40_0000u64;
        img[wcm..wcm + 8].copy_from_slice(&fake_obj.to_le_bytes());
        let mut extra = vec![(fake_obj, vec![0u8; 0x100]), (player, vec![0u8; 0x2000]), (modules, vec![0u8; 0x40]), (behave, vec![0u8; 0xD10])];
        extra[0].1[0x88..0x90].copy_from_slice(&player.to_le_bytes());
        extra[1].1[0x1FF8..0x2000].copy_from_slice(&modules.to_le_bytes());
        extra[2].1[0x28..0x30].copy_from_slice(&behave.to_le_bytes());
        extra[3].1[0xD00..0xD04].copy_from_slice(&1.0f32.to_le_bytes());

        let g = catalog().game("sekiro").unwrap();
        let size = img.len() as u64;
        let mut regions = vec![(base, img)];
        regions.extend(extra);
        let mem = std::rc::Rc::new(hilt_core::memory::FakeMem::with(regions).module("sekiro.exe", base, size));
        let byte = |a: u64| {
            let mut b = [0u8; 1];
            assert!(hilt_core::memory::Mem::read(&*mem, a, &mut b));
            b[0]
        };
        let mut r = hilt_core::memscript::Runner::new(&g.script, Box::new(mem.clone())).unwrap();
        assert_eq!(r.unsupported, None);
        let mut cfg: BTreeMap<String, f64> = g.cheats.iter().map(|c| (c.id.clone(), default_value(c))).collect();
        let s = r.tick(&cfg);
        assert!(s.in_game && s.errors.is_empty(), "{s:?}");
        assert_eq!(s.values["player_speed"], serde_json::json!(1.0));
        cfg.insert("inf_items".into(), 1.0);
        cfg.insert("stealth".into(), 1.0);
        cfg.insert("player_speed".into(), 1.5);
        let s = r.tick(&cfg);
        assert!(s.errors.is_empty(), "{s:?}");
        assert_eq!(s.values["player_speed"], serde_json::json!(1.5));
        // The switches landed on the v1.06 addresses from the research (practice tool table).
        let flags = base + 0x3D7A369;
        assert_eq!((byte(flags), byte(flags + 6), byte(flags + 7)), (1, 1, 1));
        assert_eq!((byte(flags - 3), byte(flags + 1)), (0, 0), "other switches untouched");
        cfg.insert("inf_items".into(), 0.0);
        cfg.insert("player_speed".into(), 1.0);
        let s = r.tick(&cfg);
        assert_eq!(s.values["player_speed"], serde_json::json!(1.0), "back to normal");
        assert_eq!(byte(flags), 0, "switch put back");
        r.stop();
        assert_eq!((byte(flags + 6), byte(flags + 7)), (0, 0), "stop puts every switch back");
    }
}
