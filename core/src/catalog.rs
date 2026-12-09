//! The cheat catalog: which games Hilt has cheats for, and how they run.
//!
//! The catalog is plain files (see `catalog/README.md`): one `engine.toml` per engine and, per
//! game, `game.toml` + `cheats.toml` + a script. The app embeds the folder and hands the files to
//! [`Catalog::from_files`], which checks every rule below so a bad entry fails loudly.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Engine {
    pub id: String,
    pub name: String,
    pub framework: String,
    /// Where the cheat script is installed, relative to the game folder.
    pub script_dir: String,
    /// Where Hilt and the script exchange `cheats.ini` / `cheats_status.json`.
    pub data_dir: String,
    #[serde(default)]
    pub reload_hint: String,
    #[serde(default)]
    pub menu_hint: String,
    /// File type of the installed script: `.lua` (default), `.js`, or `.dll` for a compiled
    /// plugin, which the catalog holds as base64 text (`<name>.dll.b64`).
    #[serde(default)]
    pub script_ext: String,
    /// Who runs the script: empty = a framework inside the game (the script is installed into
    /// the game folder); `memory` = Hilt itself, through the memory engine, while the game runs
    /// (nothing is installed; only `cheats.ini` / `cheats_status.json` live in `data_dir`).
    #[serde(default)]
    pub runtime: String,
    /// Cheats any game on this engine gets when it has no list of its own
    /// (`engines/<id>/pack/`). Loaded and checked by `from_files`.
    #[serde(skip)]
    pub pack: Option<Game>,
}

impl Engine {
    /// Hilt runs this engine's scripts itself through the memory engine.
    pub fn in_hilt(&self) -> bool {
        self.runtime == "memory"
    }

    /// The installed script's file type. RPG Maker plugins are always `.js`.
    pub fn ext(&self) -> &'static str {
        match self.script_ext.as_str() {
            ".dll" => ".dll",
            ".js" => ".js",
            _ if self.id == "rpg-maker" => ".js",
            _ => ".lua",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    /// On/off. Stored as 0 or 1.
    Toggle,
    /// A value typed in or stepped with -/+ (Edit Pesetas, Change FOV).
    Number,
    /// A value dragged along a range (Game Speed, Damage Multiplier).
    Slider,
    /// A one-shot action (Refill Ammo). Stored as a counter the script watches for changes.
    Button,
}

impl Control {
    pub fn has_value(self) -> bool {
        matches!(self, Control::Number | Control::Slider)
    }
}

/// Limits for number and slider cheats.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Args {
    pub min: f64,
    pub max: f64,
    #[serde(default = "one")]
    pub step: f64,
    pub default: f64,
    /// Shown after the value, e.g. "x" or "°".
    #[serde(default)]
    pub unit: String,
}

fn one() -> f64 {
    1.0
}

impl Args {
    /// Clamp into range and snap to the step, counted from `min`.
    pub fn fit(&self, v: f64) -> f64 {
        if !v.is_finite() {
            return self.default;
        }
        let snapped = self.min + ((v - self.min) / self.step).round() * self.step;
        // Avoid 0.30000000000000004 in the ini file.
        let snapped = (snapped * 1e6).round() / 1e6;
        snapped.clamp(self.min, self.max)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Verified,
    Untested,
}

/// A live value the script reports in its status file, shown next to the cheat.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Readout {
    /// `values.<key>` is `[current, max]`.
    Gauge { key: String },
    /// `counters.<key>` is a number; `text` contains `{n}`.
    Counter { key: String, text: String },
    /// `values.<key>` is a number; `text` contains `{n}`.
    Number { key: String, text: String },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Cheat {
    pub id: String,
    pub name: String,
    pub category: String,
    pub control: Control,
    /// F1..F12. Required for toggles and buttons; optional for numbers and sliders.
    #[serde(default)]
    pub hotkey: String,
    /// Required for numbers and sliders, not allowed otherwise.
    #[serde(default)]
    pub args: Option<Args>,
    pub help: String,
    pub status: Status,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tested_builds: Vec<String>,
    #[serde(default)]
    pub readout: Option<Readout>,
}

#[derive(Debug, Clone, Deserialize)]
struct GameToml {
    id: String,
    name: String,
    engine: String,
    exe: Vec<String>,
    #[serde(default)]
    steam_app_id: Option<u32>,
    /// Nexus Mods game domain, e.g. `residentevil42023` (for "find presets/mods on Nexus").
    #[serde(default)]
    nexus_domain: Option<String>,
    anti_cheat: String,
    script: String,
    install_as: String,
    /// Source the cheat ids and keys are checked against, when `script` is compiled.
    #[serde(default)]
    source: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct PackToml {
    name: String,
    script: String,
    install_as: String,
}

#[derive(Debug, Deserialize)]
struct CheatsToml {
    cheat: Vec<Cheat>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub engine: String,
    pub exe: Vec<String>,
    pub steam_app_id: Option<u32>,
    pub nexus_domain: Option<String>,
    /// File name the script gets inside the engine's `script_dir`.
    pub install_as: String,
    #[serde(skip)]
    pub script: String,
    pub cheats: Vec<Cheat>,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub engines: BTreeMap<String, Engine>,
    pub games: BTreeMap<String, Game>,
}

#[derive(Debug, thiserror::Error)]
#[error("cheat catalog: {0}")]
pub struct CatalogError(pub String);

fn bad<T>(msg: impl Into<String>) -> Result<T, CatalogError> {
    Err(CatalogError(msg.into()))
}

/// F1..F12 only for now: the scripts map these to virtual-key codes.
fn valid_hotkey(k: &str) -> bool {
    k.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n))
}

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// A relative path inside the game folder: no `..`, not absolute.
fn safe_rel(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.starts_with('\\')
        && !p.contains(':')
        && p.split(['/', '\\']).all(|part| !part.is_empty() && part != "..")
}

impl Catalog {
    /// Build the catalog from `(relative path, contents)` pairs, paths using `/`.
    pub fn from_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Self, CatalogError> {
        let files: BTreeMap<&str, &str> = files.into_iter().collect();
        let mut cat = Catalog::default();

        for (path, text) in &files {
            let parts: Vec<&str> = path.split('/').collect();
            if let ["engines", dir, "engine.toml"] = parts[..] {
                let e: Engine = toml::from_str(text).map_err(|e| CatalogError(format!("{path}: {e}")))?;
                if e.id != dir {
                    return bad(format!("{path}: id \"{}\" must match its folder \"{dir}\"", e.id));
                }
                if !safe_rel(&e.script_dir) || !safe_rel(&e.data_dir) {
                    return bad(format!("{path}: script_dir and data_dir must be plain relative paths"));
                }
                if !["", ".lua", ".js", ".dll"].contains(&e.script_ext.as_str()) {
                    return bad(format!("{path}: script_ext must be .lua, .js or .dll"));
                }
                if !["", "memory"].contains(&e.runtime.as_str()) || (e.in_hilt() && e.ext() != ".lua") {
                    return bad(format!("{path}: runtime must be empty or \"memory\" (Lua scripts only)"));
                }
                cat.engines.insert(e.id.clone(), e);
            }
        }

        // Engine packs: same files and rules as a game, minus exe names.
        let engine_ids: Vec<String> = cat.engines.keys().cloned().collect();
        for id in engine_ids {
            let base = format!("engines/{id}/pack/");
            let Some(text) = files.get(format!("{base}pack.toml").as_str()) else { continue };
            let p: PackToml = toml::from_str(text).map_err(|e| CatalogError(format!("{base}pack.toml: {e}")))?;
            let suffix = cat.engines[&id].ext();
            if !p.install_as.ends_with(suffix) || !safe_rel(&p.install_as) || p.install_as.contains(['/', '\\']) {
                return bad(format!("{base}pack.toml: install_as must be a plain {suffix} file name"));
            }
            let script = *files
                .get(format!("{base}{}", p.script).as_str())
                .ok_or_else(|| CatalogError(format!("{base}pack.toml: script {} not found", p.script)))?;
            let cheats_path = format!("{base}cheats.toml");
            let cheats_text =
                *files.get(cheats_path.as_str()).ok_or_else(|| CatalogError(format!("{cheats_path} not found")))?;
            let cheats: CheatsToml =
                toml::from_str(cheats_text).map_err(|e| CatalogError(format!("{cheats_path}: {e}")))?;
            check_cheats(&cheats_path, &cheats.cheat, script, false)?;
            let pack = Game {
                id: format!("{id}-pack"),
                name: p.name,
                engine: id.clone(),
                exe: Vec::new(),
                steam_app_id: None,
                nexus_domain: None,
                install_as: p.install_as,
                script: script.replace("\r\n", "\n"),
                cheats: cheats.cheat,
            };
            cat.engines.get_mut(&id).expect("listed above").pack = Some(pack);
        }

        let mut exe_owner: BTreeMap<String, String> = BTreeMap::new();
        for (path, text) in &files {
            let parts: Vec<&str> = path.split('/').collect();
            let ["games", dir, "game.toml"] = parts[..] else { continue };
            let g: GameToml = toml::from_str(text).map_err(|e| CatalogError(format!("{path}: {e}")))?;
            if g.id != dir || !valid_id(&g.id) {
                return bad(format!("{path}: id \"{}\" must be lowercase and match its folder", g.id));
            }
            if !cat.engines.contains_key(&g.engine) {
                return bad(format!("{path}: unknown engine \"{}\"", g.engine));
            }
            if g.anti_cheat != "none" {
                return bad(format!("{path}: games with anti-cheat are not allowed in the catalog"));
            }
            if g.exe.is_empty() {
                return bad(format!("{path}: needs at least one exe name"));
            }
            for exe in &g.exe {
                if let Some(other) = exe_owner.insert(exe.to_lowercase(), g.id.clone()) {
                    return bad(format!("{path}: exe {exe} is already used by {other}"));
                }
            }
            let suffix = cat.engines[&g.engine].ext();
            if !g.install_as.ends_with(suffix) || !safe_rel(&g.install_as) || g.install_as.contains(['/', '\\']) {
                return bad(format!("{path}: install_as must be a plain {suffix} file name"));
            }
            if cat.engines[&g.engine].pack.as_ref().is_some_and(|p| p.install_as.eq_ignore_ascii_case(&g.install_as)) {
                return bad(format!("{path}: install_as clashes with the {} pack's script", g.engine));
            }
            let base = format!("games/{dir}/");
            let script = *files
                .get(format!("{base}{}", g.script).as_str())
                .ok_or_else(|| CatalogError(format!("{path}: script {} not found", g.script)))?;
            let cheats_path = format!("{base}cheats.toml");
            let cheats_text = *files
                .get(cheats_path.as_str())
                .ok_or_else(|| CatalogError(format!("{cheats_path} not found")))?;
            let cheats: CheatsToml =
                toml::from_str(cheats_text).map_err(|e| CatalogError(format!("{cheats_path}: {e}")))?;
            let compiled = suffix == ".dll";
            if compiled != g.source.is_some() {
                return bad(format!("{path}: a compiled script needs `source` (and only a compiled one)"));
            }
            let checked = match &g.source {
                Some(s) => *files
                    .get(format!("{base}{s}").as_str())
                    .ok_or_else(|| CatalogError(format!("{path}: source {s} not found")))?,
                None => script,
            };
            check_cheats(&cheats_path, &cheats.cheat, checked, g.source.as_deref().is_some_and(|s| s.ends_with(".cs")))?;

            cat.games.insert(
                g.id.clone(),
                Game {
                    id: g.id,
                    name: g.name,
                    engine: g.engine,
                    exe: g.exe,
                    steam_app_id: g.steam_app_id,
                    nexus_domain: g.nexus_domain.filter(|d| d.chars().all(|c| c.is_ascii_alphanumeric())),
                    install_as: g.install_as,
                    script: script.replace("\r\n", "\n"),
                    cheats: cheats.cheat,
                },
            );
        }
        Ok(cat)
    }

    pub fn game(&self, id: &str) -> Option<&Game> {
        self.games.get(id)
    }

    pub fn engine_of(&self, game: &Game) -> &Engine {
        // from_files guarantees the engine exists.
        &self.engines[&game.engine]
    }

    pub fn by_exe(&self, file_name: &str) -> Option<&Game> {
        let n = file_name.to_lowercase();
        self.games.values().find(|g| g.exe.iter().any(|e| e.to_lowercase() == n))
    }
}

fn check_cheats(path: &str, cheats: &[Cheat], script: &str, cs: bool) -> Result<(), CatalogError> {
    if cheats.is_empty() {
        return bad(format!("{path}: no cheats"));
    }
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    for c in cheats {
        if !valid_id(&c.id) || c.id == "hotkeys" {
            return bad(format!("{path}: bad cheat id \"{}\"", c.id));
        }
        if !ids.insert(c.id.as_str()) {
            return bad(format!("{path}: duplicate cheat id {}", c.id));
        }
        let needs_key = !c.control.has_value();
        if (needs_key || !c.hotkey.is_empty()) && !valid_hotkey(&c.hotkey) {
            return bad(format!("{path}: {} hotkey must be F1 to F12", c.id));
        }
        if !c.hotkey.is_empty() && !keys.insert(c.hotkey.as_str()) {
            return bad(format!("{path}: hotkey {} used twice", c.hotkey));
        }
        match (&c.args, c.control.has_value()) {
            (None, true) => return bad(format!("{path}: {} needs args (min, max, default)", c.id)),
            (Some(_), false) => return bad(format!("{path}: {} is a {:?} and can't have args", c.id, c.control)),
            (Some(a), true) => {
                // Written so NaN fails every check.
                let ok = a.min < a.max && a.step > 0.0 && a.default >= a.min && a.default <= a.max;
                if !ok {
                    return bad(format!("{path}: {} args need min < max, step > 0 and min <= default <= max", c.id));
                }
            }
            (None, false) => {}
        }
        if c.name.trim().is_empty() || c.category.trim().is_empty() {
            return bad(format!("{path}: {} needs a name and a category", c.id));
        }
        if let Some(Readout::Counter { text, .. } | Readout::Number { text, .. }) = &c.readout
            && !text.contains("{n}")
        {
            return bad(format!("{path}: {} readout text needs {{n}}", c.id));
        }
        // The script must define the same cheat with the same hotkey on one line:
        // Lua `id = "x", key = "F1"`, JS `id: "x", key: "F1"`, C# `("x", KeyCode.F1,`.
        let js = path.starts_with("engines/rpg-maker/");
        let needle = match (cs, js) {
            (true, _) => format!("(\"{}\",", c.id),
            (_, true) => format!("id: \"{}\"", c.id),
            _ => format!("id = \"{}\"", c.id),
        };
        let Some(line) = script.lines().find(|l| l.contains(&needle)) else {
            return bad(format!("{path}: {} is missing from the script", c.id));
        };
        let key = match (cs, js) {
            (true, _) => format!("KeyCode.{},", c.hotkey),
            (_, true) => format!("key: \"{}\"", c.hotkey),
            _ => format!("key = \"{}\"", c.hotkey),
        };
        if !c.hotkey.is_empty() && !line.contains(&key) {
            return bad(format!("{path}: {} hotkey differs from the script", c.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGINE: &str = r#"id = "eng"
name = "Eng"
framework = "Fw"
script_dir = "fw/autorun"
data_dir = "fw/data/hilt"
"#;
    const GAME: &str = r#"id = "g1"
name = "Game One"
engine = "eng"
exe = ["Game.exe"]
anti_cheat = "none"
script = "cheats.lua"
install_as = "hilt_cheats.lua"
"#;
    const CHEATS: &str = r#"[[cheat]]
id = "god"
name = "God"
category = "Player"
control = "toggle"
hotkey = "F1"
help = "h"
status = "verified"
readout = { type = "counter", key = "hits", text = "{n} hits" }
"#;
    const SCRIPT: &str = "local C = {\n  { id = \"god\", vk = 0x70, key = \"F1\" },\n}\n";

    fn build(game: &str, cheats: &str, script: &str) -> Result<Catalog, CatalogError> {
        Catalog::from_files([
            ("engines/eng/engine.toml", ENGINE),
            ("games/g1/game.toml", game),
            ("games/g1/cheats.toml", cheats),
            ("games/g1/cheats.lua", script),
        ])
    }

    #[test]
    fn loads_a_valid_game() {
        let c = build(GAME, CHEATS, SCRIPT).unwrap();
        let g = c.game("g1").unwrap();
        assert_eq!(g.cheats[0].status, Status::Verified);
        assert_eq!(c.engine_of(g).framework, "Fw");
        assert!(c.by_exe("game.EXE").is_some());
        assert!(matches!(g.cheats[0].readout, Some(Readout::Counter { .. })));
    }

    #[test]
    fn rejects_bad_entries() {
        let err = |g: &str, ch: &str, s: &str| build(g, ch, s).unwrap_err().0;
        assert!(err(&GAME.replace("\"none\"", "\"eac\""), CHEATS, SCRIPT).contains("anti-cheat"));
        assert!(err(&GAME.replace("\"eng\"", "\"nope\""), CHEATS, SCRIPT).contains("unknown engine"));
        assert!(err(GAME, CHEATS, "local C = {}\n").contains("missing from the script"));
        assert!(err(GAME, CHEATS, &SCRIPT.replace("F1", "F2")).contains("differs"));
        assert!(err(GAME, &CHEATS.replace("F1", "F13"), SCRIPT).contains("F1 to F12"));
        assert!(err(GAME, &CHEATS.replace("{n} hits", "hits"), SCRIPT).contains("{n}"));
        assert!(err(GAME, &CHEATS.replace("toggle", "slider"), SCRIPT).contains("cheats.toml"));
        assert!(err(&GAME.replace("hilt_cheats.lua", "../x.lua"), CHEATS, SCRIPT).contains("install_as"));
        let twice = format!("{CHEATS}\n{}", CHEATS.replace("\"god\"", "\"god2\""));
        assert!(err(GAME, &twice, SCRIPT).contains("used twice"));
    }

    #[test]
    fn value_controls() {
        let slider = r#"[[cheat]]
id = "speed"
name = "Speed"
category = "Game"
control = "slider"
help = "h"
status = "untested"
args = { min = 0.1, max = 5.0, step = 0.1, default = 1.0, unit = "x" }

[[cheat]]
id = "refill"
name = "Refill"
category = "Game"
control = "button"
hotkey = "F2"
help = "h"
status = "untested"
"#;
        let script = "{ id = \"speed\" },\n{ id = \"refill\", key = \"F2\" },\n";
        let c = build(GAME, slider, script).unwrap();
        let g = c.game("g1").unwrap();
        let a = g.cheats[0].args.as_ref().unwrap();
        assert_eq!(a.fit(2.34), 2.3);
        assert_eq!(a.fit(99.0), 5.0);
        assert_eq!(a.fit(f64::NAN), 1.0);
        assert_eq!(a.fit(0.0), 0.1);

        let err = |ch: &str| build(GAME, ch, script).unwrap_err().0;
        assert!(err(&slider.replace("args = { min = 0.1, max = 5.0, step = 0.1, default = 1.0, unit = \"x\" }\n", "")).contains("needs args"));
        assert!(err(&slider.replace("default = 1.0", "default = 9.0")).contains("min <= default"));
        assert!(err(&slider.replace("hotkey = \"F2\"\n", "")).contains("F1 to F12"));
        let toggle_with_args = CHEATS.replace("readout", "args = { min = 0, max = 1, default = 0 }\nreadout");
        assert!(build(GAME, &toggle_with_args, SCRIPT).unwrap_err().0.contains("can't have args"));
    }

    #[test]
    fn rejects_unsafe_engine_paths() {
        let r = Catalog::from_files([("engines/eng/engine.toml", ENGINE.replace("fw/autorun", "../../x").as_str())]);
        assert!(r.unwrap_err().0.contains("relative"));
    }
}
