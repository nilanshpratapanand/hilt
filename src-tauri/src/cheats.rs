//! Hilt's own cheats, driven by the cheat catalog (`catalog/` in the repo, embedded at build
//! time). Per game, an engine-side script (for RE Engine: a REFramework Lua autorun) reads
//! `<data_dir>/cheats.ini` and reports what it is doing in `<data_dir>/cheats_status.json`.

use hilt_core::catalog::{Catalog, Cheat, Engine, Game, Readout, Status};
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

/// The catalog entry for a game, if Hilt has cheats for it.
pub fn entry(known_id: Option<&str>) -> Option<(&'static Game, &'static Engine)> {
    let cat = catalog();
    let g = cat.game(known_id?)?;
    Some((g, cat.engine_of(g)))
}

struct Paths {
    script: PathBuf,
    script_rel: String,
    cfg: PathBuf,
    status: PathBuf,
}

fn paths(dir: &Path, g: &Game, e: &Engine) -> Paths {
    let script_rel = format!("{}/{}", e.script_dir, g.install_as);
    Paths {
        script: dir.join(&script_rel),
        script_rel,
        cfg: dir.join(&e.data_dir).join("cheats.ini"),
        status: dir.join(&e.data_dir).join("cheats_status.json"),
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

fn write_cfg(p: &Path, cheats: &[Cheat], map: &BTreeMap<String, String>) -> std::io::Result<()> {
    let mut out = String::from("# Hilt cheats. Written by Hilt and by in-game hotkeys. 1 = on, 0 = off.\n");
    for c in cheats {
        out.push_str(&format!("{}={}\n", c.id, map.get(&c.id).map(String::as_str).unwrap_or("0")));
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
    let Some((g, e)) = entry(known_id) else { return unsupported(framework_ok) };
    let p = paths(dir, g, e);
    let cfg = read_cfg(&p.cfg);
    let script = fs::read_to_string(&p.script).ok();
    let installed = script.is_some();
    let outdated = script.as_deref().map(|s| s.replace("\r\n", "\n") != g.script).unwrap_or(false);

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
                on: cfg.get(&c.id).map(|v| v == "1").unwrap_or(false),
            })
            .collect(),
        values: status.get("values").cloned().unwrap_or(Value::Null),
        counters: status.get("counters").cloned().unwrap_or(Value::Null),
        problems,
    }
}

fn need(known_id: Option<&str>) -> Result<(&'static Game, &'static Engine), String> {
    entry(known_id).ok_or_else(|| "Hilt has no cheats for this game yet.".to_string())
}

pub fn install(dir: &Path, known_id: Option<&str>) -> Result<(), String> {
    let (g, e) = need(known_id)?;
    let p = paths(dir, g, e);
    hilt_core::paths::write_atomic(&p.script, g.script.as_bytes()).map_err(|e| e.to_string())?;
    if !p.cfg.exists() {
        write_cfg(&p.cfg, &g.cheats, &BTreeMap::new()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn uninstall(dir: &Path, known_id: Option<&str>) -> Result<(), String> {
    let (g, e) = need(known_id)?;
    let p = paths(dir, g, e);
    if p.script.exists() {
        fs::remove_file(p.script).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set(dir: &Path, known_id: Option<&str>, key: &str, on: bool) -> Result<(), String> {
    let (g, e) = need(known_id)?;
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
    let (g, e) = need(known_id)?;
    let p = paths(dir, g, e);
    let mut map = read_cfg(&p.cfg);
    for c in &g.cheats {
        map.insert(c.id.clone(), "0".into());
    }
    write_cfg(&p.cfg, &g.cheats, &map).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (_, e) = entry(Some("onimusha-wots")).unwrap();
        assert_eq!(paths(Path::new("G"), g, e).script_rel, "reframework/autorun/hilt_cheats.lua");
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
