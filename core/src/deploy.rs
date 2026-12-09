//! Install and uninstall mods into a game folder.
//!
//! Every target path keeps a stack of "layers", one per installed mod that wrote
//! it. Each layer remembers whether something existed at that path before the
//! mod wrote it; if so, that content is kept in `backups/<mod>/<path>`.
//! That lets mods be removed in any order and the folder always ends up exactly
//! as it was before.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths::{self, join, key};
use crate::{Error, Result};

const STATE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DeployState {
    pub version: u32,
    pub mods: BTreeMap<String, InstalledMod>,
    /// Keyed by lowercase relative path.
    pub paths: BTreeMap<String, PathEntry>,
    /// Folders Hilt created. They are removed again once they are empty, so the
    /// game folder ends up exactly as it was (no leftover empty folders).
    #[serde(default)]
    pub created_dirs: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InstalledMod {
    pub installed_at: u64,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PathEntry {
    pub rel: String,
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Layer {
    pub mod_id: String,
    /// Something existed at this path before this layer; it's in this mod's backup folder.
    pub has_backup: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Conflict {
    /// Another Hilt mod already wrote this file. It will be covered, and restored on uninstall.
    OtherMod { rel: String, mod_id: String },
    /// A file not installed by Hilt exists here. It will be backed up and restored.
    ExistingFile { rel: String, vortex: bool },
}

const JOURNAL_VERSION: u32 = 1;
const JOURNAL_FILE: &str = "_journal.json";
const UNDO_JOURNAL_FILE: &str = "_uninstall.json";
const UNDO_DIR: &str = "_uninstall";

/// What an install would do (the dry run). Nothing has been changed when you hold one.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Plan {
    pub files: usize,
    pub bytes: u64,
    pub new_dirs: Vec<String>,
    pub conflicts: Vec<Conflict>,
    /// Problems that make the install impossible as planned.
    pub blockers: Vec<String>,
}

/// Saved before an install writes anything, so an interrupted install can be undone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Journal {
    pub version: u32,
    pub op: String,
    pub mod_id: String,
    pub started_at: u64,
    pub entries: Vec<JournalEntry>,
    pub new_dirs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JournalEntry {
    pub rel: String,
    /// A file was already here and is backed up.
    pub existed: bool,
    /// SHA-256 of that backup, checked before it is ever copied back.
    pub backup_sha256: Option<String>,
}

/// Saved before an uninstall changes anything: a copy of every file it may touch.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct UninstallJournal {
    version: u32,
    mod_id: String,
    files: Vec<Saved>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Saved {
    /// In the backup folder, otherwise in the game folder.
    in_backups: bool,
    rel: String,
    /// SHA-256 of the saved copy; `None` if there was no file.
    sha256: Option<String>,
}

/// Result of undoing an interrupted install or uninstall.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Recovery {
    pub mod_id: String,
    pub restored: usize,
    pub removed: usize,
    pub problems: Vec<String>,
}

const LOCK_FILE: &str = "_lock";
/// Room left over on a drive after an install, so it is never filled completely.
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;

/// Free bytes on the drive holding `path`; `None` if the system can't say.
#[cfg(windows)]
fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = path.ancestors().find(|p| p.is_dir())?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is NUL-terminated and `free` outlives the call; unused outputs are null.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(not(windows))]
fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

fn require_space(path: &Path, needed: u64, free: Option<u64>) -> Result<()> {
    let needed = needed.saturating_add(SPACE_MARGIN);
    match free {
        Some(f) if f < needed => Err(Error::msg(format!(
            "Not enough free space on the drive with {}: {} MB needed, {} MB free.",
            path.display(),
            needed.div_ceil(1024 * 1024),
            f / (1024 * 1024)
        ))),
        _ => Ok(()),
    }
}

fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// Test-only crash simulation: panic right before writing file number N.
#[cfg(test)]
thread_local! {
    static FAULT_ABORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAULT_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn fault_point(n: usize) {
    if FAULT_AT.with(|f| f.get()) == Some(n) {
        if FAULT_ABORT.with(|f| f.get()) {
            std::process::abort();
        }
        panic!("injected crash before file {n}");
    }
}

impl DeployState {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => {
                let s: DeployState = serde_json::from_slice(&bytes)?;
                Ok(s)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(DeployState { version: STATE_VERSION, ..Default::default() }),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        paths::write_atomic(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn is_installed(&self, mod_id: &str) -> bool {
        self.mods.contains_key(mod_id)
    }

    /// Which mod currently owns (is the top layer of) a path.
    pub fn owner(&self, rel: &str) -> Option<&str> {
        self.paths.get(&key(rel))?.layers.last().map(|l| l.mod_id.as_str())
    }
}

/// One file to deploy: absolute source path and target relative to the game folder.
#[derive(Debug, Clone)]
pub struct Item {
    pub src: PathBuf,
    pub target_rel: String,
}

pub struct Deployer<'a> {
    pub game_dir: &'a Path,
    /// `<data>/games/<id>/backups`
    pub backup_root: &'a Path,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Deployer<'_> {
    fn backup_path(&self, mod_id: &str, rel: &str) -> PathBuf {
        join(&self.backup_root.join(mod_id), rel)
    }

    /// One change at a time per game, across threads and processes. Released when dropped
    /// (the system also releases it if the process dies).
    fn lock(&self) -> Result<fs::File> {
        fs::create_dir_all(self.backup_root)?;
        let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.backup_root.join(LOCK_FILE))?;
        file.try_lock().map_err(|_| Error::msg("Hilt is already changing this game's mods. Wait for it to finish."))?;
        Ok(file)
    }

    /// Backups land on the backup drive, mod files on the game drive; check both before writing.
    fn check_space(&self, items: &[Item]) -> Result<()> {
        let (mut incoming, mut originals) = (0u64, 0u64);
        let mut seen = HashSet::new();
        for it in items {
            if !seen.insert(key(&it.target_rel)) {
                continue;
            }
            incoming = incoming.saturating_add(fs::metadata(&it.src).map(|m| m.len()).unwrap_or(0));
            originals = originals.saturating_add(fs::metadata(join(self.game_dir, &it.target_rel)).map(|m| m.len()).unwrap_or(0));
        }
        // Counting both on each drive covers the case where they are the same drive.
        let total = incoming.saturating_add(originals);
        require_space(self.game_dir, total, free_bytes(self.game_dir))?;
        require_space(self.backup_root, originals, free_bytes(self.backup_root))
    }

    /// What installing `items` would overwrite. Nothing is changed.
    pub fn check(&self, state: &DeployState, items: &[Item], vortex: &BTreeSet<String>) -> Vec<Conflict> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for it in items {
            let k = key(&it.target_rel);
            if !seen.insert(k.clone()) {
                continue;
            }
            if let Some(owner) = state.owner(&it.target_rel) {
                out.push(Conflict::OtherMod { rel: it.target_rel.clone(), mod_id: owner.to_string() });
            } else if join(self.game_dir, &it.target_rel).exists() {
                out.push(Conflict::ExistingFile { rel: it.target_rel.clone(), vortex: vortex.contains(&k) });
            }
        }
        out
    }

    /// What installing `items` would do, without changing anything: the dry run.
    pub fn plan(&self, state: &DeployState, items: &[Item], vortex: &BTreeSet<String>) -> Plan {
        let mut plan = Plan { conflicts: self.check(state, items, vortex), ..Plan::default() };
        let mut seen = HashSet::new();
        let mut new_dirs = Vec::new();
        for it in items {
            if !seen.insert(key(&it.target_rel)) {
                continue;
            }
            plan.files += 1;
            plan.bytes += fs::metadata(&it.src).map(|m| m.len()).unwrap_or(0);
            if join(self.game_dir, &it.target_rel).is_dir() {
                plan.blockers.push(format!("A folder is in the way: {}", it.target_rel));
            }
            if !it.src.is_file() {
                plan.blockers.push(format!("Source file is missing: {}", it.target_rel));
            }
            self.note_new_dirs(&it.target_rel, &mut new_dirs);
        }
        plan.new_dirs = new_dirs;
        plan
    }

    /// Copy the mod's files into the game. Before the first byte is written, the original of every
    /// file that will be replaced is backed up and an install journal is saved. If this fails, or
    /// the process dies part-way, [`Deployer::recover`] puts the folder back. On success the caller
    /// saves `state`; the leftover journal is dropped on the next `recover`, `install` or `uninstall`.
    pub fn install(&self, state: &mut DeployState, mod_id: &str, items: &[Item]) -> Result<()> {
        let _lock = self.lock()?;
        if state.is_installed(mod_id) {
            return Err(Error::msg("This mod is already installed."));
        }
        if items.is_empty() {
            return Err(Error::msg("This mod has no files to install."));
        }
        // An earlier install that never reached its commit is undone first.
        if let Some(rec) = self.recover_locked(state)? {
            if !rec.problems.is_empty() {
                return Err(Error::msg(format!(
                    "An earlier install was interrupted and some files couldn't be put back: {}",
                    rec.problems.join("; ")
                )));
            }
        }

        self.check_space(items)?;

        // Pass 1: decide, back up, and write the journal. Nothing in the game folder changes yet.
        let mut entries: Vec<JournalEntry> = Vec::new();
        let mut new_dirs: Vec<String> = Vec::new();
        let mut sources: Vec<(&Item, String)> = Vec::new();
        let mut seen = HashSet::new();
        let prep: Result<()> = (|| {
            for it in items {
                let k = key(&it.target_rel);
                if !seen.insert(k.clone()) {
                    continue;
                }
                let target = join(self.game_dir, &it.target_rel);
                if target.is_dir() {
                    return Err(Error::msg(format!("A folder is in the way: {}", it.target_rel)));
                }
                self.note_new_dirs(&it.target_rel, &mut new_dirs);
                let existed = target.exists();
                let backup_sha256 = if existed {
                    let b = self.backup_path(mod_id, &it.target_rel);
                    if let Some(p) = b.parent() {
                        fs::create_dir_all(p)?;
                    }
                    fs::copy(&target, &b)?;
                    Some(sha256_file(&b)?)
                } else {
                    None
                };
                entries.push(JournalEntry { rel: it.target_rel.clone(), existed, backup_sha256 });
                sources.push((it, k));
            }
            let journal = Journal {
                version: JOURNAL_VERSION,
                op: "install".into(),
                mod_id: mod_id.to_string(),
                started_at: now(),
                entries: entries.clone(),
                new_dirs: new_dirs.clone(),
            };
            fs::create_dir_all(self.backup_root)?;
            paths::write_atomic(&self.journal_path(), &serde_json::to_vec_pretty(&journal)?)?;
            Ok(())
        })();
        if let Err(e) = prep {
            // Nothing was written to the game folder; drop any backups already taken.
            let _ = fs::remove_dir_all(self.backup_root.join(mod_id));
            return Err(e);
        }
        let journal = Journal {
            version: JOURNAL_VERSION,
            op: "install".into(),
            mod_id: mod_id.to_string(),
            started_at: now(),
            entries: entries.clone(),
            new_dirs: new_dirs.clone(),
        };

        // Pass 2: write the files.
        let mut layers: Vec<(String, String, Layer)> = Vec::new();
        let result: Result<()> = (|| {
            for (n, (it, k)) in sources.iter().enumerate() {
                #[cfg(test)]
                fault_point(n);
                let _ = n;
                let target = join(self.game_dir, &it.target_rel);
                let size = paths::replace_with_copy(&it.src, &target).map_err(|e| {
                    Error::msg(format!("Couldn't write {} ({e}). Is the game running?", it.target_rel))
                })?;
                let existed = entries[layers.len()].existed;
                layers.push((k.clone(), it.target_rel.clone(), Layer { mod_id: mod_id.to_string(), has_backup: existed, size }));
            }
            Ok(())
        })();

        if let Err(e) = result {
            let rec = self.undo(&journal);
            if !rec.problems.is_empty() {
                return Err(Error::msg(format!("{e} Some files couldn't be put back: {}", rec.problems.join("; "))));
            }
            return Err(e);
        }

        let mut files = Vec::new();
        for (k, rel, layer) in layers {
            files.push(rel.clone());
            state.paths.entry(k).or_insert_with(|| PathEntry { rel, layers: Vec::new() }).layers.push(layer);
        }
        state.created_dirs.extend(new_dirs);
        state.mods.insert(mod_id.to_string(), InstalledMod { installed_at: now(), files });
        state.version = STATE_VERSION;
        Ok(())
    }

    fn journal_path(&self) -> PathBuf {
        self.backup_root.join(JOURNAL_FILE)
    }

    fn pending_any(&self) -> Option<Journal> {
        let bytes = fs::read(self.journal_path()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Is there an install that was interrupted before it was finished? (`state` is the saved state.)
    pub fn pending(&self, state: &DeployState) -> Option<Journal> {
        let bytes = fs::read(self.journal_path()).ok()?;
        let j: Journal = serde_json::from_slice(&bytes).ok()?;
        (!state.is_installed(&j.mod_id)).then_some(j)
    }

    /// Put the game folder back as it was before an interrupted install. Safe to run again.
    ///
    /// The commit point of an install is the caller saving `state` with the mod in it. If the saved
    /// `state` already lists the journal's mod, the install finished and the journal is only
    /// leftover, so it is dropped. Otherwise the install never committed and is always undone,
    /// never resumed. Returns `None` when there was nothing to do.
    pub fn recover(&self, state: &DeployState) -> Result<Option<Recovery>> {
        if !self.backup_root.is_dir() {
            return Ok(None);
        }
        let _lock = self.lock()?;
        self.recover_locked(state)
    }

    fn recover_locked(&self, state: &DeployState) -> Result<Option<Recovery>> {
        if let Some(rec) = self.recover_uninstall(state)? {
            return Ok(Some(rec));
        }
        let path = self.journal_path();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let journal: Journal = serde_json::from_slice(&bytes).map_err(|e| {
            Error::msg(format!("The install journal is unreadable ({e}); nothing was changed. Verify the game files."))
        })?;
        if state.is_installed(&journal.mod_id) {
            let _ = fs::remove_file(&path);
            return Ok(None);
        }
        Ok(Some(self.undo(&journal)))
    }

    /// Undo `journal`: restore backed-up originals, delete files the install created, remove
    /// folders it created. A backup that is missing or doesn't match its recorded hash is never
    /// copied over the game file; the problem is reported and the journal is kept.
    fn undo(&self, journal: &Journal) -> Recovery {
        let mut rec = Recovery { mod_id: journal.mod_id.clone(), restored: 0, removed: 0, problems: Vec::new() };
        for e in journal.entries.iter().rev() {
            let target = join(self.game_dir, &e.rel);
            if e.existed {
                // Never replaced (the write failed or never started): nothing to restore.
                if sha256_file(&target).ok() == e.backup_sha256 {
                    continue;
                }
                let b = self.backup_path(&journal.mod_id, &e.rel);
                match sha256_file(&b) {
                    Ok(h) if Some(&h) == e.backup_sha256.as_ref() => match paths::replace_with_copy(&b, &target) {
                        Ok(_) => rec.restored += 1,
                        Err(err) => rec.problems.push(format!("{}: {err}", e.rel)),
                    },
                    _ => rec.problems.push(format!("{}: backup is missing or changed, left as it is", e.rel)),
                }
            } else if target.is_file() {
                match fs::remove_file(&target) {
                    Ok(()) => rec.removed += 1,
                    Err(err) => rec.problems.push(format!("{}: {err}", e.rel)),
                }
            }
        }
        self.remove_empty_dirs(journal.new_dirs.clone().into_iter());
        if rec.problems.is_empty() {
            let _ = fs::remove_dir_all(self.backup_root.join(&journal.mod_id));
            let _ = fs::remove_file(self.journal_path());
        }
        rec
    }

    /// An uninstall commits when the caller saves `state` without the mod. Until then, undo it.
    fn recover_uninstall(&self, state: &DeployState) -> Result<Option<Recovery>> {
        let bytes = match fs::read(self.backup_root.join(UNDO_JOURNAL_FILE)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let journal: UninstallJournal = serde_json::from_slice(&bytes).map_err(|e| {
            Error::msg(format!("The uninstall journal is unreadable ({e}); nothing was changed. Verify the game files."))
        })?;
        if !state.is_installed(&journal.mod_id) {
            self.drop_uninstall_journal();
            return Ok(None);
        }
        Ok(Some(self.undo_uninstall(&journal)))
    }

    fn drop_uninstall_journal(&self) {
        // Journal first: copies without a journal are harmless, the reverse is not.
        let _ = fs::remove_file(self.backup_root.join(UNDO_JOURNAL_FILE));
        let _ = fs::remove_dir_all(self.backup_root.join(UNDO_DIR));
    }

    fn root_of(&self, in_backups: bool) -> &Path {
        if in_backups { self.backup_root } else { self.game_dir }
    }

    fn save_for_undo(&self, state: &DeployState, mod_id: &str, files: &[String]) -> Result<UninstallJournal> {
        // (in_backups, path relative to that root)
        let mut targets: Vec<(bool, String)> = Vec::new();
        for rel in files {
            let Some(entry) = state.paths.get(&key(rel)) else { continue };
            let Some(idx) = entry.layers.iter().position(|l| l.mod_id == mod_id) else { continue };
            targets.push((true, format!("{mod_id}/{rel}")));
            match entry.layers.get(idx + 1) {
                Some(above) => targets.push((true, format!("{}/{rel}", above.mod_id))),
                None => targets.push((false, rel.clone())),
            }
        }
        let _ = fs::remove_dir_all(self.backup_root.join(UNDO_DIR));
        let mut saved = Vec::new();
        for (n, (in_backups, rel)) in targets.into_iter().enumerate() {
            let source = join(self.root_of(in_backups), &rel);
            let sha256 = if source.is_file() {
                let copy = self.backup_root.join(UNDO_DIR).join(n.to_string());
                fs::create_dir_all(self.backup_root.join(UNDO_DIR))?;
                fs::copy(&source, &copy)?;
                Some(sha256_file(&copy)?)
            } else {
                None
            };
            saved.push(Saved { in_backups, rel, sha256 });
        }
        let journal = UninstallJournal { version: JOURNAL_VERSION, mod_id: mod_id.to_string(), files: saved };
        fs::create_dir_all(self.backup_root)?;
        paths::write_atomic(&self.backup_root.join(UNDO_JOURNAL_FILE), &serde_json::to_vec_pretty(&journal)?)?;
        Ok(journal)
    }

    /// Put everything an unfinished uninstall touched back. Safe to run again.
    fn undo_uninstall(&self, journal: &UninstallJournal) -> Recovery {
        let mut rec = Recovery { mod_id: journal.mod_id.clone(), restored: 0, removed: 0, problems: Vec::new() };
        for (n, f) in journal.files.iter().enumerate() {
            let target = join(self.root_of(f.in_backups), &f.rel);
            let result = match &f.sha256 {
                Some(want) => {
                    if sha256_file(&target).is_ok_and(|h| &h == want) {
                        continue; // never touched
                    }
                    let copy = self.backup_root.join(UNDO_DIR).join(n.to_string());
                    if !sha256_file(&copy).is_ok_and(|h| &h == want) {
                        rec.problems.push(format!("{}: saved copy is missing or changed, left as it is", f.rel));
                        continue;
                    }
                    paths::replace_with_copy(&copy, &target).map(|_| rec.restored += 1)
                }
                None if target.is_file() => fs::remove_file(&target).map(|_| rec.removed += 1),
                None => continue,
            };
            if let Err(e) = result {
                rec.problems.push(format!("{}: {e}", f.rel));
            }
        }
        if rec.problems.is_empty() {
            self.drop_uninstall_journal();
        }
        rec
    }

    /// Remove a mod's files and put back whatever they covered. Journaled: on error, or if the
    /// process dies before the caller saves `state`, the mod is left installed as it was.
    pub fn uninstall(&self, state: &mut DeployState, mod_id: &str) -> Result<()> {
        let _lock = self.lock()?;
        if let Some(rec) = self.recover_locked(state)? {
            if !rec.problems.is_empty() {
                return Err(Error::msg(format!(
                    "An earlier change was interrupted and some files couldn't be put back: {}",
                    rec.problems.join("; ")
                )));
            }
        }
        let Some(m) = state.mods.get(mod_id).cloned() else {
            return Err(Error::msg("This mod isn't installed."));
        };
        // A leftover journal from this mod's (committed) install must not outlive the mod: once the
        // mod is gone, its journal would look like an unfinished install pointing at deleted backups.
        if self.pending_any().is_some_and(|j| j.mod_id == mod_id) {
            let _ = fs::remove_file(self.journal_path());
        }
        // Check every top-layer file can be removed before changing anything.
        for rel in &m.files {
            let target = join(self.game_dir, rel);
            if state.owner(rel) == Some(mod_id) && target.exists() {
                fs::OpenOptions::new().write(true).open(&target).map_err(|e| {
                    Error::msg(format!("Couldn't remove {rel} ({e}). Close the game and try again."))
                })?;
            }
        }

        let journal = self.save_for_undo(state, mod_id, &m.files)?;
        let mut next = state.clone();
        if let Err(e) = self.remove_mod(&mut next, mod_id, &m) {
            let rec = self.undo_uninstall(&journal);
            if !rec.problems.is_empty() {
                return Err(Error::msg(format!("{e} Some files couldn't be put back: {}", rec.problems.join("; "))));
            }
            return Err(e);
        }
        *state = next;
        Ok(())
    }

    fn remove_mod(&self, state: &mut DeployState, mod_id: &str, m: &InstalledMod) -> Result<()> {
        for (n, rel) in m.files.iter().enumerate() {
            #[cfg(test)]
            fault_point(n);
            let _ = n;
            let k = key(rel);
            let Some(entry) = state.paths.get_mut(&k) else { continue };
            let Some(idx) = entry.layers.iter().position(|l| l.mod_id == mod_id) else { continue };
            let target = join(self.game_dir, rel);
            let my_backup = self.backup_path(mod_id, rel);

            if idx + 1 == entry.layers.len() {
                // Top layer: the file on disk is ours.
                if target.exists() {
                    fs::remove_file(&target)?;
                }
                if entry.layers[idx].has_backup {
                    paths::replace_with_copy(&my_backup, &target)?;
                }
            } else {
                // Covered by a later mod: hand our "before" content to the layer above.
                let above = entry.layers[idx + 1].mod_id.clone();
                let above_backup = self.backup_path(&above, rel);
                if entry.layers[idx].has_backup {
                    paths::replace_with_copy(&my_backup, &above_backup)?;
                    entry.layers[idx + 1].has_backup = true;
                } else {
                    if above_backup.exists() {
                        fs::remove_file(&above_backup)?;
                    }
                    entry.layers[idx + 1].has_backup = false;
                }
            }
            entry.layers.remove(idx);
            if entry.layers.is_empty() {
                state.paths.remove(&k);
            }
        }
        let _ = fs::remove_dir_all(self.backup_root.join(mod_id));
        state.mods.remove(mod_id);
        let remaining = self.remove_empty_dirs(std::mem::take(&mut state.created_dirs).into_iter());
        state.created_dirs = remaining;
        Ok(())
    }

    /// Parent folders of `rel` that don't exist yet (they'll be created by the copy).
    fn note_new_dirs(&self, rel: &str, out: &mut Vec<String>) {
        let parts: Vec<&str> = rel.split('/').collect();
        for i in 1..parts.len() {
            let dir = parts[..i].join("/");
            if !join(self.game_dir, &dir).exists() && !out.iter().any(|d| key(d) == key(&dir)) {
                out.push(dir);
            }
        }
    }

    /// Remove the given folders if they are empty, deepest first. Returns the ones
    /// that still exist (not empty yet).
    fn remove_empty_dirs(&self, dirs: impl Iterator<Item = String>) -> BTreeSet<String> {
        let mut list: Vec<String> = dirs.collect();
        list.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
        let mut kept = BTreeSet::new();
        for d in list {
            let p = join(self.game_dir, &d);
            if !p.is_dir() {
                continue;
            }
            let empty = fs::read_dir(&p).map(|mut r| r.next().is_none()).unwrap_or(false);
            if !(empty && fs::remove_dir(&p).is_ok()) {
                kept.insert(d);
            }
        }
        kept
    }

    /// Files of an installed mod that are missing or were changed since install.
    pub fn verify(&self, state: &DeployState, mod_id: &str) -> Vec<String> {
        let Some(m) = state.mods.get(mod_id) else { return Vec::new() };
        m.files
            .iter()
            .filter(|rel| {
                let Some(entry) = state.paths.get(&key(rel)) else { return true };
                let Some(top) = entry.layers.last() else { return true };
                if top.mod_id != mod_id {
                    return false; // covered by another mod, that's expected
                }
                match fs::metadata(join(self.game_dir, rel)) {
                    Ok(md) => md.len() != top.size,
                    Err(_) => true,
                }
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Env {
        _d: tempfile::TempDir,
        game: PathBuf,
        backups: PathBuf,
        lib: PathBuf,
    }

    fn env() -> Env {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("game");
        let backups = d.path().join("backups");
        let lib = d.path().join("lib");
        fs::create_dir_all(game.join("reframework/plugins")).unwrap();
        fs::write(game.join("dinput8.dll"), b"REF").unwrap();
        Env { game, backups, lib, _d: d }
    }

    fn item(e: &Env, m: &str, rel: &str, content: &[u8]) -> Item {
        let src = join(&e.lib.join(m), rel);
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        fs::write(&src, content).unwrap();
        Item { src, target_rel: rel.to_string() }
    }

    /// Every file with its content, plus every folder (with an empty marker).
    fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = paths::list_files(dir).unwrap().into_iter().map(|r| {
            let c = fs::read(join(dir, &r)).unwrap();
            (r, c)
        }).collect();
        for e in walkdir::WalkDir::new(dir).min_depth(1).into_iter().flatten() {
            if e.file_type().is_dir() {
                let r = e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                out.push((format!("{r}/"), Vec::new()));
            }
        }
        out.sort();
        out
    }

    /// Run `install` and "kill the process" right before file `n` is written: the panic skips every
    /// in-process cleanup, so only what was already on disk (journal, backups) can repair the folder.
    fn crash_install(d: &Deployer, st: &DeployState, id: &str, items: &[Item], n: usize) {
        FAULT_AT.with(|f| f.set(Some(n)));
        let mut scratch = st.clone();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = d.install(&mut scratch, id, items);
        }));
        FAULT_AT.with(|f| f.set(None));
        assert!(r.is_err(), "fault {n} did not fire");
    }

    #[test]
    fn crash_at_every_file_boundary_is_undone_exactly() {
        let e = env();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let st = DeployState::default();
        // One file replaces an existing original, two are new, in a folder that doesn't exist yet.
        let items = vec![
            item(&e, "m", "dinput8.dll", b"NEW"),
            item(&e, "m", "reframework/plugins/A.dll", b"A"),
            item(&e, "m", "natives/stm/b.tex", b"B"),
        ];
        for n in 0..items.len() {
            crash_install(&d, &st, "m", &items, n);
            assert!(d.pending(&st).is_some(), "journal must be on disk after crash at {n}");
            let rec = d.recover(&st).unwrap().expect("something to recover");
            assert!(rec.problems.is_empty(), "{:?}", rec.problems);
            assert_eq!(snapshot(&e.game), before, "folder identical after crash at file {n}");
            assert!(!e.backups.join("m").exists() && !e.backups.join(JOURNAL_FILE).exists());
            // Running recovery again does nothing.
            assert!(d.recover(&st).unwrap().is_none());
        }
    }

    #[test]
    fn crash_after_all_writes_but_before_state_saved_is_undone() {
        let e = env();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let saved = DeployState::default();
        let items = vec![item(&e, "m", "dinput8.dll", b"NEW"), item(&e, "m", "natives/a.tex", b"A")];
        let mut mem = saved.clone();
        d.install(&mut mem, "m", &items).unwrap(); // process dies before `mem` is saved
        assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"NEW");
        assert!(d.recover(&saved).unwrap().is_some());
        assert_eq!(snapshot(&e.game), before);
    }

    #[test]
    fn saved_state_means_committed_so_journal_is_just_dropped() {
        let e = env();
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        d.install(&mut st, "m", &[item(&e, "m", "natives/a.tex", b"A")]).unwrap();
        assert!(d.pending(&DeployState::default()).is_some());
        assert!(d.pending(&st).is_none(), "state with the mod saved = committed");
        assert!(d.recover(&st).unwrap().is_none());
        assert_eq!(fs::read(e.game.join("natives/a.tex")).unwrap(), b"A", "committed install untouched");
        assert!(!e.backups.join(JOURNAL_FILE).exists());
    }

    #[test]
    fn tampered_backup_is_never_copied_over_the_game_file() {
        let e = env();
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let st = DeployState::default();
        let items = vec![item(&e, "m", "dinput8.dll", b"NEW"), item(&e, "m", "natives/a.tex", b"A")];
        crash_install(&d, &st, "m", &items, 1);
        fs::write(e.backups.join("m").join("dinput8.dll"), b"CORRUPT").unwrap();
        let rec = d.recover(&st).unwrap().unwrap();
        assert_eq!(rec.problems.len(), 1, "{:?}", rec.problems);
        assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"NEW", "left for the user, not overwritten");
        assert!(d.pending(&st).is_some(), "journal kept until resolved");
    }

    #[test]
    fn uninstalling_a_committed_mod_leaves_no_stale_journal_to_undo_later() {
        let e = env();
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        d.install(&mut st, "m", &[item(&e, "m", "dinput8.dll", b"NEW")]).unwrap();
        d.uninstall(&mut st, "m").unwrap();
        assert!(!e.backups.join(JOURNAL_FILE).exists());
        assert!(d.recover(&st).unwrap().is_none());
        assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"REF");
    }

    #[test]
    fn crash_during_uninstall_is_undone_exactly() {
        let e = env();
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        let a = vec![item(&e, "a", "dinput8.dll", b"A-DLL"), item(&e, "a", "natives/x.tex", b"A"), item(&e, "a", "natives/y.tex", b"Y")];
        d.install(&mut st, "a", &a).unwrap();
        d.install(&mut st, "b", &[item(&e, "b", "natives/x.tex", b"B")]).unwrap();
        let (game, backups) = (snapshot(&e.game), snapshot(&e.backups.join("a")));
        let above = snapshot(&e.backups.join("b"));
        // 0..3 die before file n; 3 means every file was removed but `state` was never saved.
        for n in 0..=a.len() {
            let mut scratch = st.clone();
            FAULT_AT.with(|f| f.set(Some(n)));
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = d.uninstall(&mut scratch, "a");
            }));
            FAULT_AT.with(|f| f.set(None));
            assert_eq!(r.is_err(), n < a.len());
            let rec = d.recover(&st).unwrap().expect("something to recover");
            assert!(rec.problems.is_empty(), "{:?}", rec.problems);
            assert_eq!(snapshot(&e.game), game, "game after fault {n}");
            assert_eq!(snapshot(&e.backups.join("a")), backups, "own backups after fault {n}");
            assert_eq!(snapshot(&e.backups.join("b")), above, "upper backups after fault {n}");
            assert!(d.recover(&st).unwrap().is_none());
        }
        d.uninstall(&mut st, "a").unwrap();
        assert!(d.recover(&st).unwrap().is_none(), "committed uninstall is not undone");
        assert!(!e.backups.join(UNDO_JOURNAL_FILE).exists() && !e.backups.join(UNDO_DIR).exists());
    }

    #[test]
    fn low_disk_space_is_refused_with_margin() {
        let p = Path::new("x");
        assert!(require_space(p, 10, Some(SPACE_MARGIN + 9)).is_err());
        assert!(require_space(p, 10, Some(SPACE_MARGIN + 10)).is_ok());
        assert!(require_space(p, u64::MAX, Some(1)).is_err(), "no overflow");
        assert!(require_space(p, 10, None).is_ok(), "unknown free space doesn't block");
        #[cfg(windows)]
        assert!(free_bytes(&std::env::temp_dir().join("not-yet-there")).is_some_and(|f| f > 0));
    }

    #[test]
    fn a_second_change_is_refused_while_one_runs() {
        let e = env();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        let items = vec![item(&e, "m", "natives/a.tex", b"A")];
        let held = d.lock().unwrap();
        assert!(d.install(&mut st, "m", &items).is_err());
        assert!(d.recover(&st).is_err());
        assert_eq!(snapshot(&e.game), before);
        drop(held);
        d.install(&mut st, "m", &items).unwrap();
    }

    /// Child half of the kill test: dies with no unwinding and no cleanup.
    #[test]
    fn killed_install_child() {
        let Ok(root) = std::env::var("HILT_KILL_TEST_DIR") else { return };
        let root = PathBuf::from(root);
        let (game, backups, lib) = (root.join("game"), root.join("backups"), root.join("lib"));
        let items = [
            Item { src: lib.join("new.dll"), target_rel: "dinput8.dll".into() },
            Item { src: lib.join("a.tex"), target_rel: "natives/a.tex".into() },
        ];
        FAULT_ABORT.with(|f| f.set(true));
        FAULT_AT.with(|f| f.set(Some(1)));
        let d = Deployer { game_dir: &game, backup_root: &backups };
        let _ = d.install(&mut DeployState::default(), "m", &items);
    }

    #[test]
    fn a_really_killed_process_is_recovered() {
        let e = env();
        fs::create_dir_all(&e.lib).unwrap();
        fs::write(e.lib.join("new.dll"), b"NEW").unwrap();
        fs::write(e.lib.join("a.tex"), b"A").unwrap();
        let before = snapshot(&e.game);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "deploy::tests::killed_install_child", "--test-threads=1"])
            .env("HILT_KILL_TEST_DIR", e.game.parent().unwrap())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "child must have died");
        assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"NEW", "died after the first write");
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let rec = d.recover(&DeployState::default()).unwrap().expect("something to recover");
        assert!(rec.problems.is_empty(), "{:?}", rec.problems);
        assert_eq!(snapshot(&e.game), before);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_cannot_be_replaced_rolls_back_cleanly() {
        let e = env();
        fs::write(e.game.join("locked.dll"), b"KEEP").unwrap();
        // Held open without delete sharing, as a running game holds its files.
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(e.game.join("locked.dll")).unwrap();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        let items = vec![item(&e, "m", "natives/a.tex", b"A"), item(&e, "m", "locked.dll", b"NEW")];
        let msg = d.install(&mut st, "m", &items).unwrap_err().to_string();
        assert!(!msg.contains("couldn't be put back"), "{msg}");
        assert_eq!(snapshot(&e.game), before);
        assert!(!e.backups.join(JOURNAL_FILE).exists(), "nothing left to recover");
        drop(held);
        d.install(&mut st, "m", &items).unwrap();
    }

    #[test]
    fn garbage_journal_changes_nothing() {
        let e = env();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        fs::create_dir_all(&e.backups).unwrap();
        fs::write(e.backups.join(JOURNAL_FILE), b"{ not json").unwrap();
        assert!(d.recover(&DeployState::default()).is_err());
        assert_eq!(snapshot(&e.game), before);
    }

    #[test]
    fn plan_is_a_dry_run() {
        let e = env();
        fs::create_dir_all(e.game.join("blocked")).unwrap();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let items = vec![
            item(&e, "m", "dinput8.dll", b"NEW"),
            item(&e, "m", "natives/a.tex", b"AAAA"),
            item(&e, "m", "blocked", b"x"),
        ];
        let p = d.plan(&DeployState::default(), &items, &BTreeSet::new());
        assert_eq!(p.files, 3);
        assert_eq!(p.bytes, 3 + 4 + 1);
        assert_eq!(p.new_dirs, vec!["natives".to_string()]);
        assert_eq!(p.conflicts.len(), 2, "dinput8.dll exists, and so does the folder named like a file");
        assert_eq!(p.blockers, vec!["A folder is in the way: blocked".to_string()]);
        assert_eq!(snapshot(&e.game), before, "plan changed nothing");
        assert!(!e.backups.exists());
    }

    #[test]
    fn install_uninstall_restores_folder_exactly() {
        let e = env();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        let items = vec![
            item(&e, "gme", "reframework/plugins/GiveMeEverything.dll", b"PLUGIN"),
            item(&e, "gme", "reframework/data/GiveMeEverything/l.txt", b"L"),
        ];
        assert!(d.check(&st, &items, &BTreeSet::new()).is_empty());
        d.install(&mut st, "gme", &items).unwrap();
        assert_eq!(fs::read(e.game.join("reframework/plugins/GiveMeEverything.dll")).unwrap(), b"PLUGIN");
        assert!(d.verify(&st, "gme").is_empty());
        d.uninstall(&mut st, "gme").unwrap();
        assert_eq!(snapshot(&e.game), before);
        assert!(!e.game.join("reframework/data").exists(), "folder Hilt created is gone");
        assert!(e.game.join("reframework/plugins").exists(), "kept REFramework folder");
        assert!(st.created_dirs.is_empty());
        assert!(st.mods.is_empty() && st.paths.is_empty());
        assert!(!e.backups.join("gme").exists());
    }

    #[test]
    fn overwrite_existing_is_backed_up_and_restored() {
        let e = env();
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        let items = vec![item(&e, "newref", "dinput8.dll", b"NEWREF")];
        let mut vortex = BTreeSet::new();
        vortex.insert("dinput8.dll".to_string());
        assert_eq!(
            d.check(&st, &items, &vortex),
            vec![Conflict::ExistingFile { rel: "dinput8.dll".into(), vortex: true }]
        );
        d.install(&mut st, "newref", &items).unwrap();
        assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"NEWREF");
        d.uninstall(&mut st, "newref").unwrap();
        assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"REF");
    }

    #[test]
    fn layered_mods_any_removal_order() {
        for remove_lower_first in [true, false] {
            let e = env();
            let before = snapshot(&e.game);
            let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
            let mut st = DeployState::default();
            let a = vec![item(&e, "a", "natives/x.tex", b"A"), item(&e, "a", "dinput8.dll", b"A-DLL")];
            let b = vec![item(&e, "b", "natives/x.tex", b"B")];
            d.install(&mut st, "a", &a).unwrap();
            assert_eq!(
                d.check(&st, &b, &BTreeSet::new()),
                vec![Conflict::OtherMod { rel: "natives/x.tex".into(), mod_id: "a".into() }]
            );
            d.install(&mut st, "b", &b).unwrap();
            assert_eq!(fs::read(e.game.join("natives/x.tex")).unwrap(), b"B");
            assert!(d.verify(&st, "a").is_empty());
            if remove_lower_first {
                d.uninstall(&mut st, "a").unwrap();
                assert_eq!(fs::read(e.game.join("natives/x.tex")).unwrap(), b"B");
                assert_eq!(fs::read(e.game.join("dinput8.dll")).unwrap(), b"REF");
                d.uninstall(&mut st, "b").unwrap();
            } else {
                d.uninstall(&mut st, "b").unwrap();
                assert_eq!(fs::read(e.game.join("natives/x.tex")).unwrap(), b"A");
                d.uninstall(&mut st, "a").unwrap();
            }
            assert_eq!(snapshot(&e.game), before, "order lower_first={remove_lower_first}");
            assert!(!e.game.join("natives").exists());
            assert!(st.paths.is_empty() && st.mods.is_empty());
        }
    }

    #[test]
    fn failed_install_rolls_back() {
        let e = env();
        let before = snapshot(&e.game);
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        let good = item(&e, "m", "dinput8.dll", b"X");
        let missing = Item { src: e.lib.join("does-not-exist.dll"), target_rel: "reframework/plugins/y.dll".into() };
        assert!(d.install(&mut st, "m", &[good, missing]).is_err());
        assert_eq!(snapshot(&e.game), before);
        assert_eq!(st, DeployState::default());
    }

    #[test]
    fn verify_spots_changed_files_and_state_roundtrips() {
        let e = env();
        let d = Deployer { game_dir: &e.game, backup_root: &e.backups };
        let mut st = DeployState::default();
        d.install(&mut st, "m", &[item(&e, "m", "natives/a.tex", b"AAAA")]).unwrap();
        fs::write(e.game.join("natives/a.tex"), b"changed!").unwrap();
        assert_eq!(d.verify(&st, "m"), vec!["natives/a.tex".to_string()]);
        let p = e.backups.join("../state.json");
        st.save(&p).unwrap();
        assert_eq!(DeployState::load(&p).unwrap(), st);
    }
}
