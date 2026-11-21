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
}

#[derive(Serialize)]
pub struct CheatState {
    supported: bool,
    /// Engine framework name, e.g. "REFramework".
    framework: String,
    /// The framework the script runs in is present in the game folder.
    framework_ok: bool,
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
    let framework_ok = rpg || framework_ok;
    let installed = script.is_some() && (!rpg || p.script.parent().and_then(Path::parent).is_some_and(crate::rpg_party::enabled));
    let outdated = match (&script, e.ext()) {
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
        assert_eq!(g.cheats.len(), 11);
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
}
