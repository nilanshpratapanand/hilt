//! Save-file detection and backup into a folder the player already syncs (OneDrive, Google
//! Drive, Dropbox, anything). Hilt never uploads saves anywhere itself.
//!
//! Detection layers, strongest first:
//! * Observed: files that changed while the game ran (compare two stamps).
//! * Known: Steam Cloud's local copy, and (stage 2) manifest entries.
//! * Likely: engine rules (Unity company/product, Unreal SaveGames), exact-name folders,
//!   save folders inside the game directory.
//! * Guess: partial name matches. Shown, never pre-ticked.
//!
//! Backups are plain folders: `<store>/<game id>/<snapshot id>/meta.json` plus `data/`.
//! Paths are stored as tokens like `<documents>/My Games/X` so a restore works on a PC with
//! a different user name or drive layout.

use crate::fixes::{safe_rel, FixError, Res};
use serde::{Deserialize, Serialize};
use chacha20poly1305::{aead::{Aead, KeyInit}, XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

fn err<T>(m: impl Into<String>) -> Res<T> {
    Err(FixError(m.into()))
}
fn ioe<T>(r: std::io::Result<T>, p: &Path) -> Res<T> {
    r.map_err(|e| FixError(format!("{}: {e}", p.display())))
}

pub const MAX_FILE_BYTES: u64 = 2 << 30;
pub const MAX_TOTAL_BYTES: u64 = 4 << 30;
const MAX_FILES: usize = 50_000;

const SAVE_EXT: &[&str] = &["sav", "save", "sl2", "sgd", "savegame", "rpgsave", "rvdata2", "lsd"];
const SAVE_DIRS: &[&str] = &["save", "saves", "savedata", "savegame", "savegames", "gamesaves"];
const NOISE: &[&str] = &[
    "cache", "shadercache", "gpucache", "code cache", "crashes", "crashdumps", "crash reports", "logs", "log", "temp", "tmp",
    "webcache", "d3dscache", "dxcache", "glcache", "microsoft", "packages", "google", "mozilla", "nvidia", "nvidia corporation",
    "amd", "intel", "programs", "discord", "spotify", "slack", "chrome", "edge", "pip", "npm", "electron",
];
const NOISE_EXT: &[&str] = &["log", "tmp", "dmp", "etl", "cache", "lock", "bak~"];

fn is_noise(name: &str) -> bool {
    NOISE.contains(&name.to_ascii_lowercase().as_str())
}
fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}
fn mtime_ms(p: &Path) -> u64 {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}
fn children(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}
fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}
fn is_real_file(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.is_file()).unwrap_or(false)
}
fn fname(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ---------------------------------------------------------------- roots and tokens

#[derive(Debug, Clone, Default)]
pub struct SaveRoots {
    pub documents: Option<PathBuf>,
    pub public_documents: Option<PathBuf>,
    pub saved_games: Option<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub local_low: Option<PathBuf>,
    pub app_data: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    pub steam_userdata: Option<PathBuf>,
}

impl SaveRoots {
    fn list(&self, game_dir: &Path) -> Vec<(&'static str, PathBuf)> {
        let mut v = vec![("game", game_dir.to_path_buf())];
        let opt = [
            ("documents", &self.documents),
            ("public_documents", &self.public_documents),
            ("saved_games", &self.saved_games),
            ("local", &self.local_app_data),
            ("local_low", &self.local_low),
            ("roaming", &self.app_data),
            ("program_data", &self.program_data),
            ("steam_userdata", &self.steam_userdata),
        ];
        for (n, p) in opt {
            if let Some(p) = p {
                v.push((n, p.clone()));
            }
        }
        v
    }
}

pub fn tokenise(path: &Path, roots: &SaveRoots, game_dir: &Path) -> String {
    let best = roots.list(game_dir).into_iter().filter(|(_, r)| path.starts_with(r)).max_by_key(|(_, r)| r.components().count());
    match best {
        Some((name, root)) => {
            let rest: Vec<String> = path.strip_prefix(&root).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            if rest.is_empty() { format!("<{name}>") } else { format!("<{name}>/{}", rest.join("/")) }
        }
        None => format!("abs:{}", path.display()),
    }
}

pub fn detokenise(tok: &str, roots: &SaveRoots, game_dir: &Path, allow_abs: bool) -> Res<PathBuf> {
    if let Some(p) = tok.strip_prefix("abs:") {
        return if allow_abs { Ok(PathBuf::from(p)) } else { err(format!("{p} is a fixed path that may not exist on this PC; choose where to restore it")) };
    }
    let Some(inner) = tok.strip_prefix('<') else { return err(format!("unreadable location {tok}")) };
    let Some((name, rest)) = inner.split_once('>') else { return err(format!("unreadable location {tok}")) };
    let root = roots.list(game_dir).into_iter().find(|(n, _)| *n == name).map(|(_, p)| p);
    let Some(root) = root else { return err(format!("this PC has no {name} folder")) };
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() {
        return Ok(root);
    }
    if !safe_rel(rest) {
        return err(format!("refusing unsafe path {rest}"));
    }
    Ok(rest.split('/').fold(root, |a, c| a.join(c)))
}

// ---------------------------------------------------------------- detection

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Confidence {
    Guess,
    Likely,
    Known,
    Observed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub path: PathBuf,
    pub confidence: Confidence,
    pub source: String,
    pub files: usize,
    pub bytes: u64,
    pub newest_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GameInfo {
    pub id: String,
    pub name: String,
    pub exe_stem: String,
    pub publisher: Option<String>,
    pub dir: PathBuf,
    pub engine: Option<String>,
    pub steam_app_id: Option<u32>,
}

fn stats(p: &Path) -> (usize, u64, u64) {
    fn go(p: &Path, acc: &mut (usize, u64, u64), depth: u32) {
        if acc.0 >= MAX_FILES || depth > 12 {
            return;
        }
        if is_real_file(p) {
            if p.extension().is_some_and(|e| NOISE_EXT.contains(&e.to_string_lossy().to_ascii_lowercase().as_str())) {
                return;
            }
            acc.0 += 1;
            acc.1 += fs::metadata(p).map_or(0, |m| m.len());
            acc.2 = acc.2.max(mtime_ms(p));
        } else if is_real_dir(p) {
            for c in children(p) {
                // Caches and logs inside a save folder do not make it a save folder.
                if is_real_dir(&c) && is_noise(&fname(&c)) {
                    continue;
                }
                go(&c, acc, depth + 1);
            }
        }
    }
    let mut a = (0, 0, 0);
    go(p, &mut a, 0);
    a
}

fn cand(path: PathBuf, confidence: Confidence, source: &str) -> Option<Candidate> {
    let (files, bytes, newest_ms) = stats(&path);
    (files > 0 && bytes > 0).then(|| Candidate { path, confidence, source: source.into(), files, bytes, newest_ms })
}

pub fn find_candidates(info: &GameInfo, roots: &SaveRoots) -> Vec<Candidate> {
    let name_n = norm(&info.name);
    let exe_n = norm(&info.exe_stem);
    let pub_n = info.publisher.as_deref().map(norm).filter(|p| p.len() >= 3);
    let matcher = |dirname: &str| -> Option<Confidence> {
        let d = norm(dirname);
        if d.is_empty() || is_noise(dirname) {
            return None;
        }
        if (!name_n.is_empty() && d == name_n) || (exe_n.len() >= 4 && d == exe_n) {
            Some(Confidence::Likely)
        } else if name_n.len() >= 5 && (d.contains(&name_n) || (d.len() >= 6 && name_n.contains(&d))) {
            Some(Confidence::Guess)
        } else {
            None
        }
    };
    let mut out: Vec<Candidate> = Vec::new();
    let mut push = |c: Option<Candidate>| {
        if let Some(c) = c {
            out.push(c)
        }
    };

    // Shallow roots: <root>/<Game>, plus <root>/<Publisher>/<Game>.
    let mut shallow: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(d) = &roots.documents {
        shallow.push((d.clone(), "Documents"));
        shallow.push((d.join("My Games"), "Documents/My Games"));
    }
    if let Some(d) = &roots.saved_games {
        shallow.push((d.clone(), "Saved Games"));
    }
    if let Some(d) = &roots.public_documents {
        shallow.push((d.clone(), "Public Documents"));
    }
    if let Some(d) = &roots.program_data {
        shallow.push((d.clone(), "ProgramData"));
    }
    for (root, label) in &shallow {
        for d1 in children(root).into_iter().filter(|p| is_real_dir(p)) {
            if let Some(c) = matcher(&fname(&d1)) {
                push(cand(d1.clone(), c, &format!("name match in {label}")));
            } else if pub_n.as_ref().is_some_and(|p| norm(&fname(&d1)).contains(p.as_str())) {
                for d2 in children(&d1).into_iter().filter(|p| is_real_dir(p)) {
                    if let Some(c) = matcher(&fname(&d2)) {
                        push(cand(d2, c, &format!("publisher/game folder in {label}")));
                    }
                }
            }
        }
    }

    // AppData-style roots: <root>/<Game> or <root>/<Company>/<Game>.
    let unity = info.engine.as_deref().is_some_and(|e| e.to_ascii_lowercase().contains("unity"));
    for (root, label, unity_root) in [(&roots.local_app_data, "AppData/Local", false), (&roots.local_low, "AppData/LocalLow", true), (&roots.app_data, "AppData/Roaming", false)] {
        let Some(root) = root else { continue };
        for d1 in children(root).into_iter().filter(|p| is_real_dir(p)) {
            let n1 = fname(&d1);
            if is_noise(&n1) {
                continue;
            }
            // Unreal keeps saves under <project>/Saved/SaveGames; take just that, not logs and config.
            let sg = d1.join("Saved").join("SaveGames");
            let n1n = norm(&n1);
            if label == "AppData/Local" && is_real_dir(&sg) && (matcher(&n1).is_some() || (n1n.len() >= 4 && exe_n.contains(&n1n))) {
                push(cand(sg, Confidence::Likely, "Unreal SaveGames folder"));
                continue;
            }
            if let Some(c) = matcher(&n1) {
                push(cand(d1.clone(), c, &format!("name match in {label}")));
                continue;
            }
            for d2 in children(&d1).into_iter().filter(|p| is_real_dir(p)) {
                if let Some(mut c) = matcher(&fname(&d2)) {
                    let mut src = format!("company/game folder in {label}");
                    if unity && unity_root {
                        c = c.max(Confidence::Likely);
                        src = "Unity save folder (company/product)".into();
                    }
                    push(cand(d2, c, &src));
                }
            }
        }
    }

    // Steam Cloud's local copy.
    if let (Some(ud), Some(app)) = (&roots.steam_userdata, info.steam_app_id) {
        for user in children(ud).into_iter().filter(|p| is_real_dir(p)) {
            let remote = user.join(app.to_string()).join("remote");
            if is_real_dir(&remote) {
                push(cand(remote, Confidence::Known, "Steam Cloud local copy"));
            }
        }
    }

    // Inside the game folder.
    fn in_game(dir: &Path, depth: u32, out: &mut Vec<PathBuf>, files: &mut Vec<PathBuf>) {
        for c in children(dir) {
            let n = fname(&c);
            if is_real_dir(&c) {
                if is_noise(&n) {
                    continue;
                }
                if SAVE_DIRS.contains(&n.to_ascii_lowercase().as_str()) {
                    out.push(c);
                } else if depth < 3 {
                    in_game(&c, depth + 1, out, files);
                }
            } else if depth == 0 && c.extension().is_some_and(|e| SAVE_EXT.contains(&e.to_string_lossy().to_ascii_lowercase().as_str())) {
                files.push(c);
            }
        }
    }
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    in_game(&info.dir, 0, &mut dirs, &mut files);
    for d in dirs {
        push(cand(d, Confidence::Likely, "save folder in the game directory"));
    }
    for f in files {
        push(cand(f, Confidence::Likely, "save file in the game directory"));
    }

    merge(vec![out])
}

/// Combines candidates from several layers: same path keeps the strongest confidence and joins
/// the sources; a folder inside another is dropped when the outer one is at least as strong.
pub fn merge(layers: Vec<Vec<Candidate>>) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = layers.into_iter().flatten().collect();
    all.sort_by(|a, b| a.path.components().count().cmp(&b.path.components().count()).then(b.confidence.cmp(&a.confidence)));
    let mut kept: Vec<Candidate> = Vec::new();
    for c in all {
        if let Some(k) = kept.iter_mut().find(|k| k.path == c.path) {
            if !k.source.contains(&c.source) {
                k.source = format!("{}; {}", k.source, c.source);
            }
            continue;
        }
        if kept.iter().any(|k| c.path.starts_with(&k.path) && k.confidence >= c.confidence) {
            continue;
        }
        kept.push(c);
    }
    kept.sort_by(|a, b| b.confidence.cmp(&a.confidence).then(b.newest_ms.cmp(&a.newest_ms)).then(a.path.cmp(&b.path)));
    kept
}

/// What Ludusavi's `backup --preview --api` (or `find --api`) reported for a game: folders that
/// hold the files it knows about, and how many registry keys it also tracks. Registry saves
/// cannot be copied by this module; the existing Ludusavi backup covers those.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ManifestFound {
    pub title: Option<String>,
    pub candidates: Vec<Candidate>,
    pub registry_keys: usize,
}

pub fn from_ludusavi(json: &str) -> Res<ManifestFound> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| FixError(format!("unreadable Ludusavi output: {e}")))?;
    let games = v.get("games").and_then(|g| g.as_object()).ok_or_else(|| FixError("Ludusavi output has no games".into()))?;
    let mut found = ManifestFound::default();
    let mut dirs: BTreeMap<PathBuf, ()> = BTreeMap::new();
    for (title, g) in games {
        found.title.get_or_insert_with(|| title.clone());
        if let Some(files) = g.get("files").and_then(|f| f.as_object()) {
            for (path, f) in files {
                let bad = f.get("ignored").and_then(|x| x.as_bool()).unwrap_or(false) || f.get("failed").and_then(|x| x.as_bool()).unwrap_or(false) || f.get("change").and_then(|x| x.as_str()) == Some("Removed");
                if bad || path.is_empty() {
                    continue;
                }
                if let Some(parent) = Path::new(path).parent() {
                    dirs.insert(parent.to_path_buf(), ());
                }
            }
        }
        found.registry_keys += g.get("registry").and_then(|r| r.as_object()).map_or(0, |r| r.len());
    }
    found.candidates = dirs.into_keys().filter_map(|d| cand(d, Confidence::Known, "save manifest (Ludusavi)")).collect();
    Ok(found)
}

// ---------------------------------------------------------------- observing a play session

pub type Stamp = HashMap<PathBuf, (u64, u64)>;

/// Records size and modified time of files under the places saves live. Take one before the
/// game starts and one after it closes.
pub fn stamp(roots: &SaveRoots, game_dir: &Path) -> Stamp {
    fn go(p: &Path, depth: u32, out: &mut Stamp) {
        if out.len() >= 300_000 || depth > 7 {
            return;
        }
        for c in children(p) {
            if is_real_dir(&c) {
                if !is_noise(&fname(&c)) {
                    go(&c, depth + 1, out);
                }
            } else if is_real_file(&c)
                && let Ok(m) = fs::metadata(&c) {
                    out.insert(c.clone(), (m.len(), mtime_ms(&c)));
                }
        }
    }
    let mut s = Stamp::new();
    for (name, root) in roots.list(game_dir) {
        if name == "game" {
            // The game folder can be huge; only save-looking places count.
            fn game(p: &Path, depth: u32, out: &mut Stamp) {
                for c in children(p) {
                    if is_real_dir(&c) {
                        if SAVE_DIRS.contains(&fname(&c).to_ascii_lowercase().as_str()) {
                            go(&c, 0, out);
                        } else if depth < 3 && !is_noise(&fname(&c)) {
                            game(&c, depth + 1, out);
                        }
                    } else if depth == 0 && c.extension().is_some_and(|e| SAVE_EXT.contains(&e.to_string_lossy().to_ascii_lowercase().as_str()))
                        && let Ok(m) = fs::metadata(&c) {
                            out.insert(c.clone(), (m.len(), mtime_ms(&c)));
                        }
                }
            }
            game(&root, 0, &mut s);
        } else {
            go(&root, 0, &mut s);
        }
    }
    s
}

/// Folders (or files) holding anything that changed between two stamps.
pub fn changed(before: &Stamp, after: &Stamp, roots: &SaveRoots, game_dir: &Path) -> Vec<Candidate> {
    let list = roots.list(game_dir);
    let mut anchors: BTreeMap<PathBuf, ()> = BTreeMap::new();
    for (p, v) in after {
        if before.get(p) == Some(v) {
            continue;
        }
        if p.extension().is_some_and(|e| NOISE_EXT.contains(&e.to_string_lossy().to_ascii_lowercase().as_str())) {
            continue;
        }
        let Some((name, root)) = list.iter().filter(|(_, r)| p.starts_with(r)).max_by_key(|(_, r)| r.components().count()) else { continue };
        let rel: Vec<PathBuf> = p.strip_prefix(root).unwrap().components().map(|c| PathBuf::from(c.as_os_str())).collect();
        if rel.is_empty() {
            continue;
        }
        let take = match *name {
            "local" | "local_low" | "roaming" | "steam_userdata" => 2,
            "game" => {
                // Anchor on the save-looking folder, or the file itself.
                let at = rel[..rel.len() - 1].iter().position(|c| SAVE_DIRS.contains(&c.to_string_lossy().to_ascii_lowercase().as_str()));
                at.map_or(rel.len(), |i| i + 1)
            }
            _ if fname(&rel[0]).eq_ignore_ascii_case("my games") => 2,
            _ => 1,
        }
        .min(rel.len());
        if rel[..take].iter().any(|c| is_noise(&c.to_string_lossy())) {
            continue;
        }
        let anchor = rel[..take].iter().fold(root.clone(), |a, c| a.join(c));
        anchors.insert(anchor, ());
    }
    let mut v: Vec<Candidate> = anchors.into_keys().filter_map(|a| cand(a, Confidence::Observed, "changed while the game ran")).collect();
    v.sort_by(|a, b| b.newest_ms.cmp(&a.newest_ms).then(a.path.cmp(&b.path)));
    v
}

// ---------------------------------------------------------------- encryption

const MAX_ENCRYPTED_FILE: u64 = 256 << 20;

fn derive(pass: &str, salt: &[u8]) -> Res<[u8; 32]> {
    let params = argon2::Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| FixError(e.to_string()))?;
    let mut key = [0u8; 32];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params).hash_password_into(pass.as_bytes(), salt, &mut key).map_err(|e| FixError(e.to_string()))?;
    Ok(key)
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Res<Vec<u8>> {
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).map_err(|e| FixError(format!("no randomness available: {e}")))?;
    let ct = XChaCha20Poly1305::new(key.into()).encrypt(XNonce::from_slice(&nonce), plain).map_err(|_| FixError("encryption failed".into()))?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(out)
}

fn unseal(key: &[u8; 32], blob: &[u8]) -> Res<Vec<u8>> {
    if blob.len() < 24 + 16 {
        return err("encrypted file is too short");
    }
    XChaCha20Poly1305::new(key.into()).decrypt(XNonce::from_slice(&blob[..24]), &blob[24..]).map_err(|_| FixError("wrong passphrase, or the encrypted backup is damaged".into()))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}
fn sha_hex(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

// ---------------------------------------------------------------- snapshots

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapFile {
    pub rel: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapRoot {
    pub token: String,
    pub is_file: bool,
    pub files: Vec<SnapFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapMeta {
    pub id: String,
    pub game_id: String,
    pub game_name: String,
    pub created_ms: u64,
    pub device: String,
    pub reason: String,
    pub content_hash: String,
    pub roots: Vec<SnapRoot>,
    /// File contents are XChaCha20-Poly1305 encrypted (key from the passphrase and `salt`).
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub salt: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BackupOutcome {
    Created(SnapMeta),
    Unchanged(String),
}

fn hash_file(p: &Path) -> Res<String> {
    use std::io::Read;
    let mut f = ioe(fs::File::open(p), p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = ioe(f.read(&mut buf), p)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') && !s.starts_with('.')
}

/// Every regular file under `p` as (relative path with `/`, absolute path, size).
fn collect(p: &Path) -> Res<Vec<(String, PathBuf, u64)>> {
    fn go(base: &Path, p: &Path, out: &mut Vec<(String, PathBuf, u64)>, depth: u32) -> Res<()> {
        if depth > 16 {
            return err(format!("{} is nested too deeply", p.display()));
        }
        for c in children(p) {
            if is_real_dir(&c) {
                go(base, &c, out, depth + 1)?;
            } else if is_real_file(&c) {
                let size = ioe(fs::metadata(&c), &c)?.len();
                if size > MAX_FILE_BYTES {
                    return err(format!("{} is larger than 2 GB, not a save file", c.display()));
                }
                let rel = c.strip_prefix(base).unwrap().components().map(|x| x.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
                out.push((rel, c, size));
                if out.len() > MAX_FILES {
                    return err("too many files to back up as saves");
                }
            }
        }
        Ok(())
    }
    if is_real_file(p) {
        return Ok(vec![(fname(p), p.to_path_buf(), ioe(fs::metadata(p), p)?.len())]);
    }
    if !is_real_dir(p) {
        return err(format!("{} does not exist", p.display()));
    }
    let mut v = Vec::new();
    go(p, p, &mut v, 0)?;
    v.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(v)
}

struct Gathered {
    token: String,
    is_file: bool,
    files: Vec<(String, PathBuf, u64, String)>,
}

fn gather(selection: &[PathBuf], roots: &SaveRoots, game_dir: &Path) -> Res<Vec<Gathered>> {
    let mut sel: Vec<&PathBuf> = selection.iter().collect();
    sel.sort();
    sel.dedup();
    let mut total = 0u64;
    let mut out = Vec::new();
    for p in sel {
        let is_file = is_real_file(p);
        let mut files = Vec::new();
        for (rel, abs, size) in collect(p)? {
            total += size;
            if total > MAX_TOTAL_BYTES {
                return err("saves add up to more than 4 GB; check the selection");
            }
            let h = hash_file(&abs)?;
            files.push((rel, abs, size, h));
        }
        out.push(Gathered { token: tokenise(p, roots, game_dir), is_file, files });
    }
    out.sort_by(|a, b| a.token.cmp(&b.token));
    Ok(out)
}

fn content_hash(g: &[Gathered]) -> String {
    let mut h = Sha256::new();
    for r in g {
        h.update(r.token.as_bytes());
        h.update([0]);
        for (rel, _, size, sha) in &r.files {
            h.update(format!("{rel}\0{size}\0{sha}\n").as_bytes());
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Fingerprint of what is on this PC right now (None if nothing exists).
pub fn local_hash(selection: &[PathBuf], roots: &SaveRoots, game_dir: &Path) -> Res<Option<String>> {
    let existing: Vec<PathBuf> = selection.iter().filter(|p| p.exists()).cloned().collect();
    let g = gather(&existing, roots, game_dir)?;
    Ok(if g.iter().all(|r| r.files.is_empty()) { None } else { Some(content_hash(&g)) })
}

pub fn list_snapshots(store: &Path, game_id: &str) -> Vec<SnapMeta> {
    if !safe_id(game_id) {
        return Vec::new();
    }
    let mut v: Vec<SnapMeta> = children(&store.join(game_id))
        .into_iter()
        .filter_map(|d| fs::read_to_string(d.join("meta.json")).ok())
        .filter_map(|t| serde_json::from_str::<SnapMeta>(&t).ok())
        .collect();
    v.sort_by(|a, b| a.created_ms.cmp(&b.created_ms).then(a.id.cmp(&b.id)));
    v
}

pub fn latest(store: &Path, game_id: &str) -> Option<SnapMeta> {
    list_snapshots(store, game_id).pop()
}

pub struct BackupArgs<'a> {
    pub store: &'a Path,
    pub info: &'a GameInfo,
    pub selection: &'a [PathBuf],
    pub roots: &'a SaveRoots,
    pub device: &'a str,
    pub now_ms: u64,
    pub reason: &'a str,
    pub keep: usize,
    pub passphrase: Option<&'a str>,
}

pub fn backup(a: &BackupArgs) -> Res<BackupOutcome> {
    if !safe_id(&a.info.id) {
        return err("game id contains characters that are not allowed");
    }
    if a.selection.is_empty() {
        return err("no save locations selected");
    }
    let g = gather(a.selection, a.roots, &a.info.dir)?;
    if g.iter().all(|r| r.files.is_empty()) {
        return err("the selected locations hold no files");
    }
    let hash = content_hash(&g);
    if let Some(l) = latest(a.store, &a.info.id)
        && l.content_hash == hash {
            return Ok(BackupOutcome::Unchanged(l.id));
        }
    let dev: String = a.device.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let id = format!("{:013}-{}", a.now_ms, dev);
    let dir = a.store.join(&a.info.id);
    let final_dir = dir.join(&id);
    if final_dir.exists() {
        return err(format!("snapshot {id} already exists"));
    }
    let tmp = dir.join(format!("{id}.partial"));
    let _ = fs::remove_dir_all(&tmp);
    let (key, salt) = match a.passphrase.filter(|p| !p.is_empty()) {
        Some(p) => {
            let mut salt = [0u8; 16];
            getrandom::fill(&mut salt).map_err(|e| FixError(format!("no randomness available: {e}")))?;
            (Some(derive(p, &salt)?), hex(&salt))
        }
        None => (None, String::new()),
    };
    for (i, r) in g.iter().enumerate() {
        for (rel, abs, _, _) in &r.files {
            let to = tmp.join("data").join(i.to_string()).join(rel);
            if let Some(p) = to.parent() {
                ioe(fs::create_dir_all(p), p)?;
            }
            match &key {
                Some(k) => {
                    if fs::metadata(abs).map_or(0, |m| m.len()) > MAX_ENCRYPTED_FILE {
                        let _ = fs::remove_dir_all(&tmp);
                        return err(format!("{} is too large to encrypt", abs.display()));
                    }
                    let plain = ioe(fs::read(abs), abs)?;
                    ioe(fs::write(&to, seal(k, &plain)?), &to)?;
                }
                None => {
                    ioe(fs::copy(abs, &to), &to)?;
                }
            }
        }
    }
    let meta = SnapMeta {
        id: id.clone(),
        game_id: a.info.id.clone(),
        game_name: a.info.name.clone(),
        created_ms: a.now_ms,
        device: dev,
        reason: a.reason.into(),
        content_hash: hash,
        encrypted: key.is_some(),
        salt,
        roots: g.iter().map(|r| SnapRoot { token: r.token.clone(), is_file: r.is_file, files: r.files.iter().map(|(rel, _, size, sha)| SnapFile { rel: rel.clone(), size: *size, sha256: sha.clone() }).collect() }).collect(),
    };
    ioe(fs::create_dir_all(&tmp), &tmp)?;
    let mp = tmp.join("meta.json");
    ioe(fs::write(&mp, serde_json::to_string_pretty(&meta).unwrap()), &mp)?;
    ioe(fs::rename(&tmp, &final_dir), &final_dir)?;
    prune(a.store, &a.info.id, a.keep.max(1))?;
    Ok(BackupOutcome::Created(meta))
}

/// Keeps the newest `keep` snapshots (never fewer than one).
pub fn prune(store: &Path, game_id: &str, keep: usize) -> Res<usize> {
    let all = list_snapshots(store, game_id);
    let drop = all.len().saturating_sub(keep);
    for m in all.iter().take(drop) {
        let d = store.join(game_id).join(&m.id);
        ioe(fs::remove_dir_all(&d), &d)?;
    }
    Ok(drop)
}

#[derive(Debug, PartialEq, Eq)]
pub struct RestoreReport {
    pub restored: usize,
    pub unchanged: usize,
    pub safety_snapshot: Option<String>,
}

pub struct RestoreArgs<'a> {
    pub store: &'a Path,
    pub info: &'a GameInfo,
    pub snapshot_id: &'a str,
    pub roots: &'a SaveRoots,
    pub device: &'a str,
    pub now_ms: u64,
    /// Where `abs:` locations may be restored; other fixed paths are refused.
    pub allow_abs: bool,
    pub passphrase: Option<&'a str>,
}

pub fn restore(a: &RestoreArgs) -> Res<RestoreReport> {
    if !safe_id(&a.info.id) || !safe_id(a.snapshot_id) {
        return err("unsafe snapshot or game id");
    }
    let sdir = a.store.join(&a.info.id).join(a.snapshot_id);
    let mp = sdir.join("meta.json");
    let meta: SnapMeta = serde_json::from_str(&ioe(fs::read_to_string(&mp), &mp)?).map_err(|e| FixError(format!("{}: {e}", mp.display())))?;
    let key = if meta.encrypted {
        let Some(p) = a.passphrase.filter(|p| !p.is_empty()) else { return err("this backup is encrypted; enter its passphrase") };
        let salt = unhex(&meta.salt).ok_or_else(|| FixError("backup has an unreadable salt".into()))?;
        Some(derive(p, &salt)?)
    } else {
        None
    };
    // Plan everything and verify the backup before touching the PC.
    let mut plan: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    let mut roots_to_save: Vec<PathBuf> = Vec::new();
    for (i, r) in meta.roots.iter().enumerate() {
        let target = detokenise(&r.token, a.roots, &a.info.dir, a.allow_abs)?;
        roots_to_save.push(target.clone());
        for f in &r.files {
            if !safe_rel(&f.rel) {
                return err(format!("backup contains an unsafe path: {}", f.rel));
            }
            let src = sdir.join("data").join(i.to_string()).join(&f.rel);
            if !is_real_file(&src) {
                return err(format!("backup is incomplete: {} is missing", f.rel));
            }
            let good = match &key {
                Some(k) => sha_hex(&unseal(k, &ioe(fs::read(&src), &src)?)?) == f.sha256,
                None => hash_file(&src)? == f.sha256,
            };
            if !good {
                return err(format!("backup is damaged: {} does not match its checksum", f.rel));
            }
            let dest = if r.is_file { target.clone() } else { f.rel.split('/').fold(target.clone(), |p, c| p.join(c)) };
            plan.push((src, dest, f.sha256.clone()));
        }
    }
    let differs = |dest: &Path, sha: &str| -> Res<bool> { Ok(!is_real_file(dest) || hash_file(dest)? != sha) };
    let mut overwrite = false;
    for (_, dest, sha) in &plan {
        if is_real_file(dest) && differs(dest, sha)? {
            overwrite = true;
        }
    }
    let mut safety = None;
    if overwrite {
        let existing: Vec<PathBuf> = roots_to_save.iter().filter(|p| p.exists()).cloned().collect();
        let args = BackupArgs { store: a.store, info: a.info, selection: &existing, roots: a.roots, device: a.device, now_ms: a.now_ms, reason: "before restore", keep: 50, passphrase: a.passphrase };
        if let BackupOutcome::Created(m) = backup(&args)? {
            safety = Some(m.id);
        }
    }
    let (mut restored, mut unchanged) = (0, 0);
    for (src, dest, sha) in plan {
        if !differs(&dest, &sha)? {
            unchanged += 1;
            continue;
        }
        if let Some(p) = dest.parent() {
            ioe(fs::create_dir_all(p), p)?;
        }
        let tmp = dest.with_file_name(format!("{}.hilt-tmp", fname(&dest)));
        match &key {
            Some(k) => ioe(fs::write(&tmp, unseal(k, &ioe(fs::read(&src), &src)?)?), &tmp)?,
            None => {
                ioe(fs::copy(&src, &tmp), &tmp)?;
            }
        }
        if hash_file(&tmp)? != sha {
            let _ = fs::remove_file(&tmp);
            return err(format!("copy to {} did not verify", dest.display()));
        }
        ioe(fs::rename(&tmp, &dest), &dest)?;
        restored += 1;
    }
    Ok(RestoreReport { restored, unchanged, safety_snapshot: safety })
}

// ---------------------------------------------------------------- sync state

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncState {
    NothingAnywhere,
    NoBackupYet,
    InSync,
    LocalNewer,
    /// Backup exists and this PC has no saves, or only the backup changed: offer restore.
    CloudNewer,
    /// Both changed since the last sync (or never synced and they differ): ask the player.
    Diverged,
}

/// `last_synced` is the content hash this PC last backed up or restored (kept locally, not in
/// the cloud folder).
pub fn sync_state(store: &Path, game_id: &str, local: Option<&str>, last_synced: Option<&str>) -> SyncState {
    match (latest(store, game_id), local) {
        (None, None) => SyncState::NothingAnywhere,
        (None, Some(_)) => SyncState::NoBackupYet,
        (Some(_), None) => SyncState::CloudNewer,
        (Some(s), Some(l)) if s.content_hash == l => SyncState::InSync,
        (Some(s), Some(l)) => match last_synced {
            Some(m) if m == s.content_hash => SyncState::LocalNewer,
            Some(m) if m == l => SyncState::CloudNewer,
            _ => SyncState::Diverged,
        },
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SyncMarkers(pub BTreeMap<String, String>);

impl SyncMarkers {
    pub fn load(dir: &Path) -> SyncMarkers {
        fs::read_to_string(dir.join("save_markers.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn set(&mut self, dir: &Path, game_id: &str, hash: &str) -> Res<()> {
        self.0.insert(game_id.into(), hash.into());
        ioe(fs::create_dir_all(dir), dir)?;
        let p = dir.join("save_markers.json");
        ioe(fs::write(&p, serde_json::to_string(self).unwrap()), &p)
    }
    pub fn get(&self, game_id: &str) -> Option<&str> {
        self.0.get(game_id).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(p: &Path, body: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    struct Pc {
        _d: tempfile::TempDir,
        base: PathBuf,
        roots: SaveRoots,
        game: PathBuf,
    }
    fn pc(user: &str) -> Pc {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join(user);
        let roots = SaveRoots {
            documents: Some(base.join("Documents")),
            public_documents: Some(base.join("Public")),
            saved_games: Some(base.join("Saved Games")),
            local_app_data: Some(base.join("AppData/Local")),
            local_low: Some(base.join("AppData/LocalLow")),
            app_data: Some(base.join("AppData/Roaming")),
            program_data: Some(base.join("ProgramData")),
            steam_userdata: Some(base.join("Steam/userdata")),
        };
        for r in [&roots.documents, &roots.public_documents, &roots.saved_games, &roots.local_app_data, &roots.local_low, &roots.app_data, &roots.program_data, &roots.steam_userdata] {
            fs::create_dir_all(r.as_ref().unwrap()).unwrap();
        }
        let game = base.join("Games/Cool Game");
        fs::create_dir_all(&game).unwrap();
        Pc { _d: d, base, roots, game }
    }
    fn info(pc: &Pc) -> GameInfo {
        GameInfo { id: "cool-game".into(), name: "Cool Game".into(), exe_stem: "CoolGame".into(), publisher: Some("Tiny Studio".into()), dir: pc.game.clone(), engine: Some("Unity".into()), steam_app_id: Some(4242) }
    }

    #[test]
    fn finds_saves_from_every_layer_and_ignores_noise() {
        let pc = pc("alice");
        let r = &pc.roots;
        w(&r.documents.as_ref().unwrap().join("My Games/Cool Game/slot1.sav"), "a");
        w(&r.local_low.as_ref().unwrap().join("Tiny Studio/Cool Game/profile.json"), "b");
        w(&r.local_app_data.as_ref().unwrap().join("CoolGame/Saved/SaveGames/x.sav"), "c");
        w(&r.steam_userdata.as_ref().unwrap().join("1234/4242/remote/save.dat"), "d");
        w(&pc.game.join("save/file1.rpgsave"), "e");
        w(&pc.game.join("quick.sav"), "f");
        w(&r.documents.as_ref().unwrap().join("Cool Game Mods Backup/readme.txt"), "g");
        w(&r.local_app_data.as_ref().unwrap().join("Cool Game/Cache/blob.bin"), "h");
        w(&r.local_app_data.as_ref().unwrap().join("NVIDIA/Cool Game/shader.bin"), "i");
        w(&r.documents.as_ref().unwrap().join("Other Game/slot.sav"), "j");
        let c = find_candidates(&info(&pc), r);
        let by = |s: &str| c.iter().find(|x| x.path.to_string_lossy().replace('\\', "/").contains(s));
        assert_eq!(by("My Games/Cool Game").unwrap().confidence, Confidence::Likely);
        assert!(by("LocalLow/Tiny Studio/Cool Game").unwrap().source.contains("Unity"));
        assert!(by("Saved/SaveGames").is_some());
        assert_eq!(by("4242/remote").unwrap().confidence, Confidence::Known);
        assert!(by("Games/Cool Game/save").is_some());
        assert!(by("quick.sav").is_some());
        assert_eq!(by("Cool Game Mods Backup").unwrap().confidence, Confidence::Guess, "partial name is a guess only");
        assert!(by("Other Game").is_none());
        assert!(by("NVIDIA").is_none());
        // The whole of AppData/Local/Cool Game holds only a cache, so it must not appear.
        assert!(c.iter().all(|x| !x.path.to_string_lossy().contains("Cache")));
        assert_eq!(c[0].confidence, Confidence::Known, "strongest first");
    }

    #[test]
    fn nested_candidates_collapse_into_the_stronger_outer_folder() {
        let pc = pc("alice");
        w(&pc.roots.documents.as_ref().unwrap().join("Cool Game/Saves/a.sav"), "a");
        w(&pc.roots.documents.as_ref().unwrap().join("Cool Game/b.cfg"), "b");
        let c = find_candidates(&info(&pc), &pc.roots);
        assert_eq!(c.len(), 1);
        assert!(c[0].path.ends_with("Cool Game"));
        assert_eq!(c[0].files, 2);
    }

    #[test]
    fn observes_what_changed_while_the_game_ran() {
        let pc = pc("alice");
        let r = &pc.roots;
        w(&r.documents.as_ref().unwrap().join("Weird Name/old.sav"), "old");
        w(&r.local_app_data.as_ref().unwrap().join("Unrelated/keep.txt"), "same");
        let before = stamp(r, &pc.game);
        std::thread::sleep(std::time::Duration::from_millis(30));
        w(&r.documents.as_ref().unwrap().join("Weird Name/slot2.sav"), "new save");
        w(&r.local_low.as_ref().unwrap().join("Odd Co/Odd Game/data.bin"), "x");
        w(&r.local_app_data.as_ref().unwrap().join("Odd Co2/Logs/run.log"), "noise");
        w(&r.local_app_data.as_ref().unwrap().join("Temp/zzz.dat"), "noise");
        w(&pc.game.join("Data/world/chunk.dat"), "big game data that changed");
        w(&pc.game.join("Saves/profile1.dat"), "p");
        let after = stamp(r, &pc.game);
        let c = changed(&before, &after, r, &pc.game);
        let names: Vec<String> = c.iter().map(|x| x.path.to_string_lossy().replace('\\', "/")).collect();
        assert!(names.iter().any(|n| n.ends_with("Documents/Weird Name")), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with("LocalLow/Odd Co/Odd Game")), "{names:?}");
        assert!(names.iter().any(|n| n.ends_with("Games/Cool Game/Saves")), "{names:?}");
        // The test folder itself lives under the system Temp directory, so compare below it.
        let base = pc.base.to_string_lossy().replace('\\', "/");
        let names: Vec<String> = names.iter().map(|n| n.replace(&base, "")).collect();
        assert!(names.iter().all(|n| !n.contains("Logs") && !n.contains("Temp") && !n.contains("Data/world")), "{names:?}");
        assert!(c.iter().all(|x| x.confidence == Confidence::Observed));
    }

    fn setup_backup(pc: &Pc) -> (PathBuf, Vec<PathBuf>) {
        let docs = pc.roots.documents.as_ref().unwrap().join("My Games/Cool Game");
        w(&docs.join("slot1.sav"), "level 5");
        w(&docs.join("sub/slot2.sav"), "level 9");
        let loose = pc.game.join("quick.sav");
        w(&loose, "quick");
        (pc.base.join("cloud"), vec![docs, loose])
    }
    fn bargs<'a>(pc: &'a Pc, store: &'a Path, sel: &'a [PathBuf], info: &'a GameInfo, now: u64) -> BackupArgs<'a> {
        BackupArgs { store, info, selection: sel, roots: &pc.roots, device: "my pc", now_ms: now, reason: "manual", keep: 3, passphrase: None }
    }

    #[test]
    fn backup_skips_when_nothing_changed_and_prunes_old_snapshots() {
        let pc = pc("alice");
        let i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        assert!(matches!(backup(&bargs(&pc, &store, &sel, &i, 1000)).unwrap(), BackupOutcome::Created(_)));
        assert!(matches!(backup(&bargs(&pc, &store, &sel, &i, 2000)).unwrap(), BackupOutcome::Unchanged(_)));
        for n in 0..5u64 {
            w(&sel[0].join("slot1.sav"), &format!("level {}", 10 + n));
            backup(&bargs(&pc, &store, &sel, &i, 3000 + n)).unwrap();
        }
        let l = list_snapshots(&store, "cool-game");
        assert_eq!(l.len(), 3, "keeps the newest three");
        assert_eq!(l.last().unwrap().created_ms, 3004);
        assert!(!store.join("cool-game").read_dir().unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".partial")));
    }

    #[test]
    fn reinstall_on_a_pc_with_a_different_user_name_gets_the_saves_back() {
        let old = pc("alice");
        let i_old = info(&old);
        let (store, sel) = setup_backup(&old);
        backup(&bargs(&old, &store, &sel, &i_old, 1000)).unwrap();
        // New PC, new user name, game reinstalled in another place, no saves yet.
        let new = pc("bob");
        let i_new = info(&new);
        let id = latest(&store, "cool-game").unwrap().id;
        let rep = restore(&RestoreArgs { store: &store, info: &i_new, snapshot_id: &id, roots: &new.roots, device: "new pc", now_ms: 9000, allow_abs: false, passphrase: None }).unwrap();
        assert_eq!(rep.restored, 3);
        assert_eq!(rep.safety_snapshot, None, "nothing was overwritten");
        let docs = new.roots.documents.as_ref().unwrap().join("My Games/Cool Game");
        assert_eq!(fs::read_to_string(docs.join("slot1.sav")).unwrap(), "level 5");
        assert_eq!(fs::read_to_string(docs.join("sub/slot2.sav")).unwrap(), "level 9");
        assert_eq!(fs::read_to_string(new.game.join("quick.sav")).unwrap(), "quick");
        // Restoring again changes nothing.
        let again = restore(&RestoreArgs { store: &store, info: &i_new, snapshot_id: &id, roots: &new.roots, device: "new pc", now_ms: 9100, allow_abs: false, passphrase: None }).unwrap();
        assert_eq!((again.restored, again.unchanged), (0, 3));
    }

    #[test]
    fn restore_over_existing_saves_keeps_a_safety_copy_first() {
        let pc = pc("alice");
        let i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        backup(&bargs(&pc, &store, &sel, &i, 1000)).unwrap();
        let id = latest(&store, "cool-game").unwrap().id;
        w(&sel[0].join("slot1.sav"), "level 99 played since");
        let rep = restore(&RestoreArgs { store: &store, info: &i, snapshot_id: &id, roots: &pc.roots, device: "my pc", now_ms: 5000, allow_abs: false, passphrase: None }).unwrap();
        assert_eq!(rep.restored, 1);
        let safety = rep.safety_snapshot.expect("safety snapshot");
        assert_eq!(fs::read_to_string(sel[0].join("slot1.sav")).unwrap(), "level 5");
        // The newer progress can still be recovered.
        restore(&RestoreArgs { store: &store, info: &i, snapshot_id: &safety, roots: &pc.roots, device: "my pc", now_ms: 6000, allow_abs: false, passphrase: None }).unwrap();
        assert_eq!(fs::read_to_string(sel[0].join("slot1.sav")).unwrap(), "level 99 played since");
    }

    #[test]
    fn damaged_or_tampered_backups_are_refused_before_anything_is_written() {
        let pc = pc("alice");
        let i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        backup(&bargs(&pc, &store, &sel, &i, 1000)).unwrap();
        let m = latest(&store, "cool-game").unwrap();
        let sdir = store.join("cool-game").join(&m.id);
        fs::remove_file(sel[0].join("slot1.sav")).unwrap();
        // Corrupt one backed-up file.
        let victim = fs::read_dir(sdir.join("data")).unwrap().flatten().find_map(|d| { let p = d.path().join("slot1.sav"); p.exists().then_some(p) }).unwrap();
        fs::write(&victim, "corrupted by the cloud").unwrap();
        let e = restore(&RestoreArgs { store: &store, info: &i, snapshot_id: &m.id, roots: &pc.roots, device: "d", now_ms: 2, allow_abs: false, passphrase: None }).unwrap_err();
        assert!(e.0.contains("damaged"), "{e}");
        assert!(!sel[0].join("slot1.sav").exists(), "nothing restored");
        // A meta.json with a path escaping the folder is refused.
        let mut meta = m.clone();
        meta.roots[0].files[0].rel = "../../escape.txt".into();
        fs::write(sdir.join("meta.json"), serde_json::to_string(&meta).unwrap()).unwrap();
        let e = restore(&RestoreArgs { store: &store, info: &i, snapshot_id: &m.id, roots: &pc.roots, device: "d", now_ms: 3, allow_abs: false, passphrase: None }).unwrap_err();
        assert!(e.0.contains("unsafe"), "{e}");
        assert!(restore(&RestoreArgs { store: &store, info: &i, snapshot_id: "../x", roots: &pc.roots, device: "d", now_ms: 3, allow_abs: false, passphrase: None }).is_err());
    }

    #[test]
    fn tokens_round_trip_and_fixed_paths_need_permission() {
        let pc = pc("alice");
        let p = pc.roots.documents.as_ref().unwrap().join("My Games/X");
        let t = tokenise(&p, &pc.roots, &pc.game);
        assert_eq!(t, "<documents>/My Games/X");
        assert_eq!(detokenise(&t, &pc.roots, &pc.game, false).unwrap(), p);
        let t = tokenise(Path::new("/somewhere/else/save.sav"), &pc.roots, &pc.game);
        assert!(t.starts_with("abs:"));
        assert!(detokenise(&t, &pc.roots, &pc.game, false).is_err());
        assert!(detokenise(&t, &pc.roots, &pc.game, true).is_ok());
        assert!(detokenise("<documents>/../../etc", &pc.roots, &pc.game, false).is_err());
        assert!(detokenise("<nosuchroot>/x", &pc.roots, &pc.game, false).is_err());
    }

    #[test]
    fn sync_state_covers_new_pc_in_sync_and_conflicts() {
        let pc = pc("alice");
        let i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        let lh = |pc: &Pc| local_hash(&sel, &pc.roots, &pc.game).unwrap();
        assert_eq!(sync_state(&store, "cool-game", None, None), SyncState::NothingAnywhere);
        let h0 = lh(&pc).unwrap();
        assert_eq!(sync_state(&store, "cool-game", Some(&h0), None), SyncState::NoBackupYet);
        backup(&bargs(&pc, &store, &sel, &i, 1000)).unwrap();
        assert_eq!(sync_state(&store, "cool-game", Some(&h0), Some(&h0)), SyncState::InSync);
        // Play: local changes.
        w(&sel[0].join("slot1.sav"), "level 6");
        let h1 = lh(&pc).unwrap();
        assert_eq!(sync_state(&store, "cool-game", Some(&h1), Some(&h0)), SyncState::LocalNewer);
        // Another PC uploads, this one hasn't played since sync.
        w(&sel[0].join("slot1.sav"), "level 5");
        let local = lh(&pc).unwrap();
        w(&sel[0].join("slot1.sav"), "level 50 elsewhere");
        backup(&bargs(&pc, &store, &sel, &i, 2000)).unwrap();
        w(&sel[0].join("slot1.sav"), "level 5");
        assert_eq!(sync_state(&store, "cool-game", Some(&local), Some(&local)), SyncState::CloudNewer);
        // Both changed since last sync.
        w(&sel[0].join("slot1.sav"), "level 7 here");
        let h = lh(&pc).unwrap();
        assert_eq!(sync_state(&store, "cool-game", Some(&h), Some(&h0)), SyncState::Diverged);
        assert_eq!(sync_state(&store, "cool-game", Some(&h), None), SyncState::Diverged, "never synced and different: ask");
        // Fresh install: nothing local.
        assert_eq!(sync_state(&store, "cool-game", None, None), SyncState::CloudNewer);
        let d = tempfile::tempdir().unwrap();
        let mut m = SyncMarkers::load(d.path());
        m.set(d.path(), "cool-game", "abc").unwrap();
        assert_eq!(SyncMarkers::load(d.path()).get("cool-game"), Some("abc"));
    }

    #[test]
    fn rejects_bad_ids_empty_selection_and_oversize_free_input() {
        let pc = pc("alice");
        let mut i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        i.id = "../evil".into();
        assert!(backup(&bargs(&pc, &store, &sel, &i, 1)).is_err());
        let i = info(&pc);
        assert!(backup(&bargs(&pc, &store, &[], &i, 1)).is_err());
        assert!(backup(&bargs(&pc, &store, &[pc.base.join("nope")], &i, 1)).is_err());
        assert!(list_snapshots(&store, "../x").is_empty());
    }

    #[test]
    fn reads_ludusavi_output_as_known_locations() {
        let pc = pc("alice");
        let docs = pc.roots.documents.as_ref().unwrap().join("Odd Place/Saves");
        w(&docs.join("a.sav"), "a");
        w(&docs.join("b.sav"), "b");
        let gone = pc.base.join("nope/never.sav");
        let json = serde_json::json!({
            "overall": {"totalGames": 1},
            "games": {"Cool Game": {
                "change": "New", "decision": "Processed", "dump": {"registry": null},
                "files": {
                    docs.join("a.sav").to_string_lossy(): {"bytes": 1, "change": "New", "duplicatedBy": [], "failed": false, "ignored": false},
                    docs.join("b.sav").to_string_lossy(): {"bytes": 1, "change": "New", "duplicatedBy": [], "failed": false, "ignored": false},
                    gone.to_string_lossy(): {"bytes": 1, "change": "New", "duplicatedBy": [], "failed": false, "ignored": false},
                    docs.join("skip.sav").to_string_lossy(): {"bytes": 1, "change": "New", "duplicatedBy": [], "failed": false, "ignored": true}
                },
                "registry": {"HKEY_CURRENT_USER/Software/Odd": {"change": "New", "duplicatedBy": [], "failed": false, "ignored": false, "values": {}}}
            }}
        })
        .to_string();
        let f = from_ludusavi(&json).unwrap();
        assert_eq!(f.title.as_deref(), Some("Cool Game"));
        assert_eq!(f.registry_keys, 1);
        assert_eq!(f.candidates.len(), 1, "the missing path is dropped");
        assert_eq!(f.candidates[0].confidence, Confidence::Known);
        assert_eq!(f.candidates[0].path, docs);
        assert!(from_ludusavi("not json").is_err());
        assert!(from_ludusavi("{}").is_err());
    }

    #[test]
    fn merging_layers_keeps_the_strongest_and_joins_sources() {
        let pc = pc("alice");
        let p = pc.roots.documents.as_ref().unwrap().join("Cool Game");
        w(&p.join("Saves/a.sav"), "a");
        let mk = |path: PathBuf, c, src: &str| cand(path, c, src).unwrap();
        let merged = merge(vec![
            vec![mk(p.clone(), Confidence::Guess, "name guess")],
            vec![mk(p.clone(), Confidence::Known, "manifest")],
            vec![mk(p.join("Saves"), Confidence::Observed, "changed while the game ran")],
        ]);
        assert_eq!(merged.len(), 2, "stronger inner folder stays alongside the outer one");
        assert_eq!(merged[0].confidence, Confidence::Observed);
        let outer = merged.iter().find(|c| c.path == p).unwrap();
        assert_eq!(outer.confidence, Confidence::Known);
        assert!(outer.source.contains("manifest") || outer.source.contains("name guess"));
    }

    #[test]
    fn encrypted_backups_round_trip_and_need_the_right_passphrase() {
        let pc = pc("alice");
        let i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        let mut a = bargs(&pc, &store, &sel, &i, 1000);
        a.passphrase = Some("correct horse");
        let BackupOutcome::Created(m) = backup(&a).unwrap() else { panic!() };
        assert!(m.encrypted && m.salt.len() == 32);
        // Contents on disk are not the plain text.
        let on_disk: Vec<u8> = fs::read_dir(store.join("cool-game").join(&m.id).join("data")).unwrap().flatten().flat_map(|d| walk_bytes(&d.path())).collect();
        assert!(!String::from_utf8_lossy(&on_disk).contains("level 5"));
        fs::remove_file(sel[0].join("slot1.sav")).unwrap();
        let ra = |p: Option<&'static str>| RestoreArgs { store: &store, info: &i, snapshot_id: &m.id, roots: &pc.roots, device: "d", now_ms: 7, allow_abs: false, passphrase: p };
        assert!(restore(&ra(None)).unwrap_err().0.contains("encrypted"));
        assert!(restore(&ra(Some("wrong"))).unwrap_err().0.contains("wrong passphrase"));
        assert!(!sel[0].join("slot1.sav").exists(), "nothing written on a wrong passphrase");
        restore(&ra(Some("correct horse"))).unwrap();
        assert_eq!(fs::read_to_string(sel[0].join("slot1.sav")).unwrap(), "level 5");
    }

    fn walk_bytes(p: &Path) -> Vec<u8> {
        if p.is_dir() {
            fs::read_dir(p).unwrap().flatten().flat_map(|d| walk_bytes(&d.path())).collect()
        } else {
            fs::read(p).unwrap()
        }
    }

    #[test]
    fn tampered_encrypted_file_is_detected() {
        let pc = pc("alice");
        let i = info(&pc);
        let (store, sel) = setup_backup(&pc);
        let mut a = bargs(&pc, &store, &sel, &i, 1000);
        a.passphrase = Some("pw");
        let BackupOutcome::Created(m) = backup(&a).unwrap() else { panic!() };
        let sdir = store.join("cool-game").join(&m.id).join("data");
        let victim = fs::read_dir(&sdir).unwrap().flatten().find_map(|d| { let p = d.path().join("slot1.sav"); p.exists().then_some(p) }).unwrap();
        let mut b = fs::read(&victim).unwrap();
        let last = b.len() - 1;
        b[last] ^= 1;
        fs::write(&victim, b).unwrap();
        let e = restore(&RestoreArgs { store: &store, info: &i, snapshot_id: &m.id, roots: &pc.roots, device: "d", now_ms: 7, allow_abs: false, passphrase: Some("pw") }).unwrap_err();
        assert!(e.0.contains("wrong passphrase") || e.0.contains("damaged"), "{e}");
    }
}
