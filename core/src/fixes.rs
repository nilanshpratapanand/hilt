//! Per-game fixes: small, reversible changes a player would otherwise make by hand (a launch
//! argument, a value in a settings file). Each fix is data (`fixes/*.toml`), not code.
//!
//! Rules this module keeps:
//! - A fix only touches the one file it names, inside a known folder (the game folder,
//!   Documents, AppData ...). Paths with `..` or a drive letter are refused.
//! - Files are read as UTF-8 text. Anything else is left alone and reported.
//! - Whether a fix is on is read from the file itself, not from Hilt's notes, so a toggle never
//!   lies after the user edits the file by hand. The notes (the [`Store`]) only remember what was
//!   there before, so "off" can put it back.
//! - Guide fixes are steps for the player. Hilt never applies them.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_FILE: u64 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixError(pub String);

impl fmt::Display for FixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for FixError {}

pub type Res<T> = Result<T, FixError>;

fn err<T>(m: impl Into<String>) -> Res<T> {
    Err(FixError(m.into()))
}

fn io<T>(r: std::io::Result<T>, p: &Path) -> Res<T> {
    r.map_err(|e| FixError(format!("{}: {e}", p.display())))
}

// ---------------------------------------------------------------- data model

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    #[default]
    Game,
    Documents,
    LocalAppData,
    AppData,
    ProgramData,
}

/// Where each [`Root`] is on this PC.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    pub game: PathBuf,
    pub documents: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub app_data: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
}

impl Roots {
    pub fn resolve(&self, root: Root, rel: &str) -> Res<PathBuf> {
        if !safe_rel(rel) {
            return err(format!("unsafe path \"{rel}\""));
        }
        let base = match root {
            Root::Game => Some(self.game.as_path()),
            Root::Documents => self.documents.as_deref(),
            Root::LocalAppData => self.local_app_data.as_deref(),
            Root::AppData => self.app_data.as_deref(),
            Root::ProgramData => self.program_data.as_deref(),
        };
        let Some(base) = base else { return err(format!("{root:?} folder is not known on this PC")) };
        let mut p = base.to_path_buf();
        for part in rel.replace('\\', "/").split('/') {
            p.push(part);
        }
        Ok(p)
    }
}

/// A relative path made only of plain names: no `..`, no drive, no leading slash.
pub fn safe_rel(rel: &str) -> bool {
    let norm = rel.replace('\\', "/");
    !norm.is_empty()
        && !norm.starts_with('/')
        && norm.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains(':') && !p.contains(['*', '?', '"', '<', '>', '|']))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Safe in single player and online.
    #[default]
    Any,
    /// Can get an account flagged or blocked online. Shown with a warning.
    SinglePlayer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    #[default]
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Untested,
    Verified,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// One entry per line in a command-line file (`commandline.txt`). An entry may hold
    /// several words (`-width 3440`).
    LaunchArg {
        #[serde(default = "default_cmdline")]
        file: String,
        #[serde(default)]
        root: Root,
        args: Vec<String>,
    },
    /// `key=value` in an ini-style file, optionally inside `[section]`.
    IniValue {
        file: String,
        #[serde(default)]
        root: Root,
        #[serde(default)]
        section: String,
        key: String,
        value: String,
    },
    /// An attribute of one XML element, e.g. `<VSync value="1"/>`. Exactly one such element must
    /// exist, otherwise nothing is changed.
    XmlAttr {
        file: String,
        #[serde(default)]
        root: Root,
        element: String,
        #[serde(default = "default_attr")]
        attr: String,
        value: String,
    },
    /// Steps for the player. Hilt shows them and never applies anything.
    Guide {
        steps: Vec<String>,
        #[serde(default)]
        link: String,
    },
}

fn default_cmdline() -> String {
    "commandline.txt".into()
}
fn default_attr() -> String {
    "value".into()
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Fix {
    pub id: String,
    pub title: String,
    /// What the player sees go wrong, in plain words.
    pub problem: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub risk: Risk,
    #[serde(default)]
    pub status: Status,
    /// Where this came from (a tool's own page, own testing) and when it was last checked.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub checked: String,
    /// Limits. Empty = no limit. Engine ids are the catalog's (`re-engine`, `unreal` ...).
    #[serde(default)]
    pub engines: Vec<String>,
    #[serde(default)]
    pub games: Vec<String>,
    #[serde(default)]
    pub steam_app_ids: Vec<u32>,
    /// Files that must exist in the game folder, e.g. to tell one edition from another.
    #[serde(default)]
    pub requires_file: Vec<String>,
    #[serde(flatten)]
    pub change: Change,
}

#[derive(Debug, Default, Deserialize)]
struct FixFile {
    #[serde(default)]
    fix: Vec<Fix>,
}

#[derive(Debug, Default, Clone)]
pub struct FixCatalog {
    pub fixes: Vec<Fix>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn check_fix(f: &Fix) -> Res<()> {
    let id = &f.id;
    if !valid_id(id) {
        return err(format!("fix \"{id}\": id must be lowercase letters, digits, - or _"));
    }
    if f.title.trim().is_empty() || f.problem.trim().is_empty() {
        return err(format!("fix {id}: title and problem are required"));
    }
    if f.status == Status::Verified && f.notes.trim().is_empty() {
        return err(format!("fix {id}: a verified fix must say in notes what was seen"));
    }
    for r in &f.requires_file {
        if !safe_rel(r) {
            return err(format!("fix {id}: requires_file \"{r}\" is not a plain relative path"));
        }
    }
    match &f.change {
        Change::LaunchArg { file, args, .. } => {
            if !safe_rel(file) {
                return err(format!("fix {id}: unsafe file path"));
            }
            if args.is_empty() || args.iter().any(|a| a.trim().is_empty() || a.contains(['\n', '\r'])) {
                return err(format!("fix {id}: args must be non-empty single lines"));
            }
        }
        Change::IniValue { file, section, key, value, .. } => {
            if !safe_rel(file) {
                return err(format!("fix {id}: unsafe file path"));
            }
            if key.trim().is_empty() || key.contains(['=', '\n', '\r']) || section.contains(['[', ']', '\n', '\r']) || value.contains(['\n', '\r']) {
                return err(format!("fix {id}: bad ini key, section or value"));
            }
        }
        Change::XmlAttr { file, element, attr, value, .. } => {
            let name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'));
            if !safe_rel(file) || !name(element) || !name(attr) || value.contains(['"', '<', '>', '\n', '\r']) {
                return err(format!("fix {id}: bad xml file, element, attribute or value"));
            }
        }
        Change::Guide { steps, .. } => {
            if steps.is_empty() || steps.iter().any(|s| s.trim().is_empty()) {
                return err(format!("fix {id}: a guide needs at least one step"));
            }
        }
    }
    Ok(())
}

impl FixCatalog {
    /// Reads every `fixes/<name>.toml` it is given and checks all of it, so a bad entry fails the
    /// tests rather than the player's game.
    pub fn from_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Res<Self> {
        let mut out = FixCatalog::default();
        let mut seen = HashSet::new();
        let files: BTreeMap<&str, &str> = files.into_iter().collect();
        for (path, text) in files {
            if !(path.starts_with("fixes/") && path.ends_with(".toml")) {
                continue;
            }
            let file: FixFile = toml::from_str(text).map_err(|e| FixError(format!("{path}: {e}")))?;
            for f in file.fix {
                check_fix(&f).map_err(|e| FixError(format!("{path}: {e}")))?;
                if !seen.insert(f.id.clone()) {
                    return err(format!("{path}: fix id \"{}\" is used twice", f.id));
                }
                out.fixes.push(f);
            }
        }
        Ok(out)
    }

    /// The fixes that fit this game, in file order.
    pub fn for_game<'a>(&'a self, facts: &Facts) -> Vec<&'a Fix> {
        self.fixes.iter().filter(|f| applies(f, facts)).collect()
    }
}

/// What Hilt knows about a game when it asks which fixes fit.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub game_id: Option<String>,
    /// Catalog engine id (`re-engine`, `unreal`, `unity-mono`, `unity-il2cpp`, `rpg-maker`).
    pub engine: Option<String>,
    pub steam_app_id: Option<u32>,
    pub dir: PathBuf,
}

pub fn applies(f: &Fix, facts: &Facts) -> bool {
    let engine_ok = f.engines.is_empty() || facts.engine.as_ref().is_some_and(|e| f.engines.contains(e));
    let game_ok = f.games.is_empty() || facts.game_id.as_ref().is_some_and(|g| f.games.contains(g));
    let steam_ok = f.steam_app_ids.is_empty() || facts.steam_app_id.is_some_and(|s| f.steam_app_ids.contains(&s));
    let files_ok = f.requires_file.iter().all(|r| safe_rel(r) && facts.dir.join(r.replace('\\', "/")).exists());
    engine_ok && game_ok && steam_ok && files_ok
}

// ---------------------------------------------------------------- state

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixState {
    Off,
    On,
    /// Some of a launch-argument fix's entries are present.
    Partial,
    /// A guide: nothing for Hilt to switch.
    Manual,
}

/// Is this fix on right now? Read from the file, not from Hilt's notes.
pub fn state(fix: &Fix, roots: &Roots) -> Res<FixState> {
    match &fix.change {
        Change::Guide { .. } => Ok(FixState::Manual),
        Change::LaunchArg { file, root, args } => {
            let path = roots.resolve(*root, file)?;
            let doc = read_doc(&path)?.unwrap_or_default();
            let have = args.iter().filter(|a| doc.has_arg(a)).count();
            Ok(if have == args.len() {
                FixState::On
            } else if have == 0 {
                FixState::Off
            } else {
                FixState::Partial
            })
        }
        Change::IniValue { file, root, section, key, value } => {
            let path = roots.resolve(*root, file)?;
            let doc = read_doc(&path)?.unwrap_or_default();
            let cur = ini_get(&doc.lines, section, key);
            Ok(if cur.as_deref().map(str::trim) == Some(value.trim()) { FixState::On } else { FixState::Off })
        }
        Change::XmlAttr { file, root, element, attr, value } => {
            let path = roots.resolve(*root, file)?;
            let Some(doc) = read_doc(&path)? else { return Ok(FixState::Off) };
            let text = doc.render_raw();
            Ok(match xml_get(&text, element, attr)? {
                Some(cur) if cur == *value => FixState::On,
                _ => FixState::Off,
            })
        }
    }
}

// ---------------------------------------------------------------- notes (what to put back)

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Record {
    path: String,
    existed: bool,
    #[serde(default)]
    added: Vec<String>,
    #[serde(default)]
    previous: Option<String>,
    #[serde(default)]
    had_key: bool,
    #[serde(default)]
    created_section: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoreData {
    applied: BTreeMap<String, Record>,
}

/// Hilt's notes for one game: what each applied fix replaced, so turning it off puts it back.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    data: StoreData,
}

impl Store {
    pub fn open(dir: &Path, game_key: &str) -> Res<Store> {
        let name: String = game_key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        let path = dir.join(format!("{name}.json"));
        let data = match fs::read_to_string(&path) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| FixError(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => StoreData::default(),
            Err(e) => return err(format!("{}: {e}", path.display())),
        };
        Ok(Store { path, data })
    }

    fn save(&self) -> Res<()> {
        let text = serde_json::to_string_pretty(&self.data).map_err(|e| FixError(e.to_string()))?;
        write_atomic(&self.path, &text)
    }

    pub fn has(&self, fix_id: &str) -> bool {
        self.data.applied.contains_key(fix_id)
    }
}

// ---------------------------------------------------------------- text files

#[derive(Debug, Default, Clone)]
struct Doc {
    lines: Vec<String>,
    crlf: bool,
    bom: bool,
}

impl Doc {
    fn parse(text: &str) -> Doc {
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(b) => (true, b),
            None => (false, text),
        };
        Doc { crlf: body.contains("\r\n"), bom, lines: body.lines().map(String::from).collect() }
    }

    fn render(&self) -> String {
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let mut s = String::new();
        if self.bom {
            s.push('\u{feff}');
        }
        for l in &self.lines {
            s.push_str(l);
            s.push_str(eol);
        }
        s
    }

    fn render_raw(&self) -> String {
        self.lines.join("\n")
    }

    fn has_arg(&self, arg: &str) -> bool {
        let want = norm_ws(arg);
        self.lines.iter().any(|l| format!(" {} ", norm_ws(l)).contains(&format!(" {want} ")))
    }
}

fn norm_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_doc(path: &Path) -> Res<Option<Doc>> {
    match fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE => return err(format!("{} is larger than 1 MB; not touching it", path.display())),
        Ok(m) if !m.is_file() => return err(format!("{} is not a file", path.display())),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return err(format!("{}: {e}", path.display())),
    }
    let bytes = io(fs::read(path), path)?;
    let text = String::from_utf8(bytes).map_err(|_| FixError(format!("{} is not UTF-8 text; not touching it", path.display())))?;
    Ok(Some(Doc::parse(&text)))
}

fn write_atomic(path: &Path, text: &str) -> Res<()> {
    if let Some(parent) = path.parent() {
        io(fs::create_dir_all(parent), parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".hilt-tmp");
    let tmp = PathBuf::from(tmp);
    io(fs::write(&tmp, text), &tmp)?;
    io(fs::rename(&tmp, path), path)
}

// ---------------------------------------------------------------- ini

fn section_header(line: &str) -> Option<String> {
    let t = line.trim();
    (t.starts_with('[') && t.ends_with(']') && t.len() >= 2).then(|| t[1..t.len() - 1].trim().to_string())
}

/// Line range `[start, end)` holding a section's entries (not its header). The empty name is the
/// part before the first header.
fn section_range(lines: &[String], section: &str) -> Option<(usize, usize)> {
    if section.is_empty() {
        let end = lines.iter().position(|l| section_header(l).is_some()).unwrap_or(lines.len());
        return Some((0, end));
    }
    let start = lines.iter().position(|l| section_header(l).is_some_and(|h| h.eq_ignore_ascii_case(section)))? + 1;
    let end = lines[start..].iter().position(|l| section_header(l).is_some()).map_or(lines.len(), |p| start + p);
    Some((start, end))
}

fn ini_key_of(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') || section_header(t).is_some() {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((k.trim(), v))
}

fn ini_find(lines: &[String], section: &str, key: &str) -> Option<usize> {
    let (s, e) = section_range(lines, section)?;
    (s..e).find(|&i| ini_key_of(&lines[i]).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)))
}

fn ini_get(lines: &[String], section: &str, key: &str) -> Option<String> {
    ini_find(lines, section, key).and_then(|i| ini_key_of(&lines[i]).map(|(_, v)| v.trim().to_string()))
}

/// Sets a value. Returns (previous value, whether the section was created).
fn ini_set(lines: &mut Vec<String>, section: &str, key: &str, value: &str) -> (Option<String>, bool) {
    if let Some(i) = ini_find(lines, section, key) {
        let line = lines[i].clone();
        let eq = line.find('=').unwrap_or(0);
        let after = &line[eq + 1..];
        let pad: String = after.chars().take_while(|c| c.is_whitespace()).collect();
        let prev = ini_key_of(&line).map(|(_, v)| v.trim().to_string());
        lines[i] = format!("{}={}{}", &line[..eq], pad, value);
        return (prev, false);
    }
    match section_range(lines, section) {
        Some((s, e)) => {
            let mut at = e;
            while at > s && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            lines.insert(at, format!("{key}={value}"));
            (None, false)
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{section}]"));
            lines.push(format!("{key}={value}"));
            (None, true)
        }
    }
}

fn ini_remove(lines: &mut Vec<String>, section: &str, key: &str, drop_section: bool) {
    if let Some(i) = ini_find(lines, section, key) {
        lines.remove(i);
    }
    if drop_section && !section.is_empty()
        && let Some((s, e)) = section_range(lines, section)
        && lines[s..e].iter().all(|l| l.trim().is_empty())
    {
        lines.drain(s - 1..e);
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
    }
}

// ---------------------------------------------------------------- xml

fn xml_regex(element: &str, attr: &str) -> Res<Regex> {
    let pat = format!(r#"(<\s*{}\b[^>]*?\b{}\s*=\s*")([^"]*)(")"#, regex::escape(element), regex::escape(attr));
    Regex::new(&pat).map_err(|e| FixError(e.to_string()))
}

fn xml_get(text: &str, element: &str, attr: &str) -> Res<Option<String>> {
    let re = xml_regex(element, attr)?;
    let found: Vec<_> = re.captures_iter(text).collect();
    match found.len() {
        0 => Ok(None),
        1 => Ok(Some(found[0][2].to_string())),
        n => err(format!("{n} <{element}> elements have {attr}; expected exactly one, so nothing was changed")),
    }
}

fn xml_set(text: &str, element: &str, attr: &str, value: &str) -> Res<(String, String)> {
    let Some(prev) = xml_get(text, element, attr)? else {
        return err(format!("no <{element}> element with {attr} in the file"));
    };
    let re = xml_regex(element, attr)?;
    let out = re.replace(text, |c: &regex::Captures| format!("{}{}{}", &c[1], value, &c[3])).into_owned();
    Ok((out, prev))
}

// ---------------------------------------------------------------- apply / revert

fn now_ok(fix: &Fix) -> Res<()> {
    if matches!(fix.change, Change::Guide { .. }) {
        return err(format!("\"{}\" is a guide; follow its steps yourself", fix.title));
    }
    Ok(())
}

/// Turns a fix on. Does nothing if it already is. Changes only the file it names.
pub fn apply(fix: &Fix, roots: &Roots, store: &mut Store) -> Res<()> {
    now_ok(fix)?;
    if state(fix, roots)? == FixState::On {
        return Ok(());
    }
    let rec = match &fix.change {
        Change::LaunchArg { file, root, args } => {
            let path = roots.resolve(*root, file)?;
            let existing = read_doc(&path)?;
            let existed = existing.is_some();
            let mut doc = existing.unwrap_or_default();
            let mut added = Vec::new();
            for a in args {
                if !doc.has_arg(a) {
                    doc.lines.push(a.trim().to_string());
                    added.push(a.trim().to_string());
                }
            }
            write_atomic(&path, &doc.render())?;
            Record { path: path.to_string_lossy().into_owned(), existed, added, ..Default::default() }
        }
        Change::IniValue { file, root, section, key, value } => {
            let path = roots.resolve(*root, file)?;
            let existing = read_doc(&path)?;
            let existed = existing.is_some();
            let mut doc = existing.unwrap_or_default();
            let (prev, created) = ini_set(&mut doc.lines, section, key, value);
            write_atomic(&path, &doc.render())?;
            Record { path: path.to_string_lossy().into_owned(), existed, previous: prev.clone(), had_key: prev.is_some(), created_section: created, ..Default::default() }
        }
        Change::XmlAttr { file, root, element, attr, value } => {
            let path = roots.resolve(*root, file)?;
            let Some(bytes) = (match fs::read(&path) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return err(format!("{}: {e}", path.display())),
            }) else {
                return err(format!("{} does not exist yet; start the game once so it is created", path.display()));
            };
            if bytes.len() as u64 > MAX_FILE {
                return err(format!("{} is larger than 1 MB; not touching it", path.display()));
            }
            let text = String::from_utf8(bytes).map_err(|_| FixError(format!("{} is not UTF-8 text; not touching it", path.display())))?;
            let (out, prev) = xml_set(&text, element, attr, value)?;
            write_atomic(&path, &out)?;
            Record { path: path.to_string_lossy().into_owned(), existed: true, previous: Some(prev), had_key: true, ..Default::default() }
        }
        Change::Guide { .. } => unreachable!(),
    };
    store.data.applied.insert(fix.id.clone(), rec);
    store.save()
}

/// Turns a fix off and puts back what was there.
pub fn revert(fix: &Fix, roots: &Roots, store: &mut Store) -> Res<()> {
    now_ok(fix)?;
    let rec = store.data.applied.get(&fix.id).cloned();
    match &fix.change {
        Change::LaunchArg { file, root, args } => {
            let path = roots.resolve(*root, file)?;
            let Some(mut doc) = read_doc(&path)? else {
                store.data.applied.remove(&fix.id);
                return store.save();
            };
            // With no notes, take out every entry the fix names; with notes, only what Hilt added.
            let remove: Vec<String> = match &rec {
                Some(r) => r.added.iter().map(|a| norm_ws(a)).collect(),
                None => args.iter().map(|a| norm_ws(a)).collect(),
            };
            doc.lines.retain(|l| !remove.contains(&norm_ws(l)));
            let created_by_us = rec.as_ref().is_some_and(|r| !r.existed);
            if doc.lines.iter().all(|l| l.trim().is_empty()) && created_by_us {
                io(fs::remove_file(&path), &path)?;
            } else {
                write_atomic(&path, &doc.render())?;
            }
        }
        Change::IniValue { file, root, section, key, .. } => {
            let Some(r) = rec.clone() else {
                return err("Hilt has no record of what was there before, so it cannot put it back. Edit the file by hand.");
            };
            let path = roots.resolve(*root, file)?;
            let Some(mut doc) = read_doc(&path)? else {
                store.data.applied.remove(&fix.id);
                return store.save();
            };
            match (&r.previous, r.had_key) {
                (Some(prev), true) => {
                    ini_set(&mut doc.lines, section, key, prev);
                }
                _ => ini_remove(&mut doc.lines, section, key, r.created_section),
            }
            if doc.lines.iter().all(|l| l.trim().is_empty()) && !r.existed {
                io(fs::remove_file(&path), &path)?;
            } else {
                write_atomic(&path, &doc.render())?;
            }
        }
        Change::XmlAttr { file, root, element, attr, .. } => {
            let Some(prev) = rec.as_ref().and_then(|r| r.previous.clone()) else {
                return err("Hilt has no record of what was there before, so it cannot put it back. Edit the file by hand.");
            };
            let path = roots.resolve(*root, file)?;
            let text = io(fs::read_to_string(&path), &path)?;
            let (out, _) = xml_set(&text, element, attr, &prev)?;
            write_atomic(&path, &out)?;
        }
        Change::Guide { .. } => unreachable!(),
    }
    store.data.applied.remove(&fix.id);
    store.save()
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    struct Env {
        _t: TempDir,
        game: PathBuf,
        docs: PathBuf,
        state: PathBuf,
        roots: Roots,
    }

    fn env() -> Env {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        let docs = t.path().join("docs");
        let state = t.path().join("state");
        for d in [&game, &docs, &state] {
            fs::create_dir_all(d).unwrap();
        }
        let roots = Roots { game: game.clone(), documents: Some(docs.clone()), ..Default::default() };
        Env { _t: t, game, docs, state, roots }
    }

    fn one(toml: &str) -> Fix {
        FixCatalog::from_files([("fixes/t.toml", toml)]).unwrap().fixes.remove(0)
    }

    const ARGS: &str = r#"
[[fix]]
id = "skip-installers"
title = "Skip installers"
problem = "A permission prompt appears on every launch."
kind = "launch_arg"
args = ["-skipInstallers"]
"#;

    #[test]
    fn parses_and_rejects_bad_entries() {
        let cat = FixCatalog::from_files([("fixes/a.toml", ARGS)]).unwrap();
        assert_eq!(cat.fixes.len(), 1);
        assert_eq!(cat.fixes[0].scope, Scope::Any);
        let bad_path = ARGS.replace("args = [\"-skipInstallers\"]", "file = \"../x.txt\"\nargs = [\"-a\"]");
        assert!(FixCatalog::from_files([("fixes/a.toml", bad_path.as_str())]).is_err());
        assert!(FixCatalog::from_files([("fixes/a.toml", ARGS), ("fixes/b.toml", ARGS)]).is_err(), "duplicate id");
        let verified = ARGS.replace("kind =", "status = \"verified\"\nkind =");
        assert!(FixCatalog::from_files([("fixes/a.toml", verified.as_str())]).is_err(), "verified needs notes");
        let empty = ARGS.replace("[\"-skipInstallers\"]", "[]");
        assert!(FixCatalog::from_files([("fixes/a.toml", empty.as_str())]).is_err());
        assert!(!safe_rel("C:/x") && !safe_rel("/x") && !safe_rel("a/../b") && safe_rel("a\\b.ini"));
    }

    #[test]
    fn launch_arg_creates_then_removes_file() {
        let e = env();
        let fix = one(ARGS);
        let mut st = Store::open(&e.state, "g").unwrap();
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::Off);
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(e.game.join("commandline.txt")).unwrap(), "-skipInstallers\n");
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::On);
        revert(&fix, &e.roots, &mut st).unwrap();
        assert!(!e.game.join("commandline.txt").exists(), "a file Hilt created is removed");
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::Off);
        assert!(!st.has(&fix.id));
    }

    #[test]
    fn launch_arg_keeps_other_lines_and_survives_reopen() {
        let e = env();
        let fix = one(ARGS);
        fs::write(e.game.join("commandline.txt"), "-nobattleye\r\n-width 3440\r\n").unwrap();
        let mut st = Store::open(&e.state, "g").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(e.game.join("commandline.txt")).unwrap(), "-nobattleye\r\n-width 3440\r\n-skipInstallers\r\n");
        drop(st);
        let mut st = Store::open(&e.state, "g").unwrap();
        assert!(st.has("skip-installers"));
        revert(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(e.game.join("commandline.txt")).unwrap(), "-nobattleye\r\n-width 3440\r\n");
    }

    #[test]
    fn launch_arg_partial_and_multiword() {
        let e = env();
        let fix = one(&ARGS.replace("[\"-skipInstallers\"]", "[\"-borderless\", \"-width 3440\"]"));
        fs::write(e.game.join("commandline.txt"), "-borderless\n").unwrap();
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::Partial);
        let mut st = Store::open(&e.state, "g").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::On);
        revert(&fix, &e.roots, &mut st).unwrap();
        // -borderless was already there, so it stays; only what Hilt added goes.
        assert_eq!(fs::read_to_string(e.game.join("commandline.txt")).unwrap(), "-borderless\n");
    }

    const INI: &str = r#"
[[fix]]
id = "no-vsync"
title = "Turn off vsync"
problem = "Frame rate is locked."
kind = "ini_value"
root = "documents"
file = "Game/settings.ini"
section = "Video"
key = "VSync"
value = "0"
"#;

    #[test]
    fn ini_changes_and_restores_value_keeping_style() {
        let e = env();
        let fix = one(INI);
        let p = e.docs.join("Game/settings.ini");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "; hi\r\n[Video]\r\nVSync = 1\r\nFov=90\r\n[Audio]\r\nVSync=5\r\n").unwrap();
        let mut st = Store::open(&e.state, "g").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "; hi\r\n[Video]\r\nVSync = 0\r\nFov=90\r\n[Audio]\r\nVSync=5\r\n");
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::On);
        revert(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "; hi\r\n[Video]\r\nVSync = 1\r\nFov=90\r\n[Audio]\r\nVSync=5\r\n");
    }

    #[test]
    fn ini_adds_missing_key_and_section_then_removes_them() {
        let e = env();
        let fix = one(INI);
        let p = e.docs.join("Game/settings.ini");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "[Audio]\nVol=3\n").unwrap();
        let mut st = Store::open(&e.state, "g").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "[Audio]\nVol=3\n\n[Video]\nVSync=0\n");
        revert(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "[Audio]\nVol=3\n");
        // key missing inside an existing section
        fs::write(&p, "[Video]\nFov=90\n\n[Audio]\nVol=3\n").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "[Video]\nFov=90\nVSync=0\n\n[Audio]\nVol=3\n");
        revert(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "[Video]\nFov=90\n\n[Audio]\nVol=3\n");
    }

    #[test]
    fn ini_new_file_is_removed_on_revert_and_no_record_is_refused() {
        let e = env();
        let fix = one(INI);
        let p = e.docs.join("Game/settings.ini");
        let mut st = Store::open(&e.state, "g").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert!(p.exists());
        revert(&fix, &e.roots, &mut st).unwrap();
        assert!(!p.exists());
        // value set by hand, no record: Hilt refuses to guess
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "[Video]\nVSync=0\n").unwrap();
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::On);
        assert!(revert(&fix, &e.roots, &mut st).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "[Video]\nVSync=0\n");
    }

    const XML: &str = r#"
[[fix]]
id = "msaa-off"
title = "MSAA off"
problem = "Frame rate is low."
kind = "xml_attr"
root = "documents"
file = "settings.xml"
element = "MSAA"
value = "0"
"#;

    #[test]
    fn xml_attr_changes_one_element_and_refuses_ambiguity() {
        let e = env();
        let fix = one(XML);
        let p = e.docs.join("settings.xml");
        let mut st = Store::open(&e.state, "g").unwrap();
        assert!(apply(&fix, &e.roots, &mut st).is_err(), "no file yet");
        fs::write(&p, "<?xml version=\"1.0\"?>\n<settings>\n  <MSAA value=\"4\" />\n  <VSync value=\"1\"/>\n</settings>\n").unwrap();
        apply(&fix, &e.roots, &mut st).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "<?xml version=\"1.0\"?>\n<settings>\n  <MSAA value=\"0\" />\n  <VSync value=\"1\"/>\n</settings>\n");
        assert_eq!(state(&fix, &e.roots).unwrap(), FixState::On);
        revert(&fix, &e.roots, &mut st).unwrap();
        assert!(fs::read_to_string(&p).unwrap().contains("<MSAA value=\"4\" />"));
        fs::write(&p, "<s><MSAA value=\"4\"/><MSAA value=\"2\"/></s>").unwrap();
        assert!(apply(&fix, &e.roots, &mut st).is_err(), "two matches");
        assert_eq!(fs::read_to_string(&p).unwrap(), "<s><MSAA value=\"4\"/><MSAA value=\"2\"/></s>");
    }

    #[test]
    fn refuses_binary_and_huge_files_and_guides() {
        let e = env();
        let fix = one(ARGS);
        fs::write(e.game.join("commandline.txt"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
        let mut st = Store::open(&e.state, "g").unwrap();
        assert!(apply(&fix, &e.roots, &mut st).is_err());
        assert_eq!(fs::read(e.game.join("commandline.txt")).unwrap(), vec![0xff, 0xfe, 0x00, 0x80]);
        fs::write(e.game.join("commandline.txt"), vec![b'a'; 1_100_000]).unwrap();
        assert!(apply(&fix, &e.roots, &mut st).is_err());
        let guide = one("[[fix]]\nid=\"g\"\ntitle=\"t\"\nproblem=\"p\"\nkind=\"guide\"\nsteps=[\"do a\"]\n");
        assert_eq!(state(&guide, &e.roots).unwrap(), FixState::Manual);
        assert!(apply(&guide, &e.roots, &mut st).is_err());
    }

    #[test]
    fn applies_by_engine_steam_id_and_files() {
        let e = env();
        let toml = format!("{ARGS}engines=[\"unreal\"]\nsteam_app_ids=[271590]\nrequires_file=[\"gta5.exe\"]\n");
        let fix = one(&toml);
        let mut f = Facts { engine: Some("unreal".into()), steam_app_id: Some(271590), dir: e.game.clone(), ..Default::default() };
        assert!(!applies(&fix, &f), "exe missing");
        fs::write(e.game.join("gta5.exe"), "x").unwrap();
        assert!(applies(&fix, &f));
        f.steam_app_id = Some(1);
        assert!(!applies(&fix, &f));
        f.steam_app_id = Some(271590);
        f.engine = Some("re-engine".into());
        assert!(!applies(&fix, &f));
        let cat = FixCatalog::from_files([("fixes/a.toml", ARGS)]).unwrap();
        assert_eq!(cat.for_game(&Facts::default()).len(), 1, "no limits fits every game");
    }

    #[test]
    fn unknown_folder_is_an_error_not_a_guess() {
        let e = env();
        let fix = one(&ARGS.replace("kind =", "root = \"app_data\"\nkind ="));
        assert!(state(&fix, &e.roots).is_err());
    }
}
