//! The service the app calls for cloud saves: where the cloud folder is, which locations are
//! backed up for each game, and one-call backup, status and restore. All of it works on plain
//! paths so it can be tested without the app; the Tauri commands are thin wrappers.

use crate::fixes::{FixError, Res};
use crate::saves::{self, BackupArgs, BackupOutcome, Candidate, Confidence, GameInfo, RestoreArgs, RestoreReport, SaveRoots, SnapMeta, SyncMarkers, SyncState};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

fn err<T>(m: impl Into<String>) -> Res<T> {
    Err(FixError(m.into()))
}
fn ioe<T>(r: std::io::Result<T>, p: &Path) -> Res<T> {
    r.map_err(|e| FixError(format!("{}: {e}", p.display())))
}

/// Standard Windows folders for one user. `from_process` reads the environment; `derive` builds
/// the usual layout from a profile folder (used by tests and as a fallback).
pub struct Env {
    pub profile: PathBuf,
    pub documents: Option<PathBuf>,
    pub steam_root: Option<PathBuf>,
}

impl Env {
    pub fn derive(profile: &Path, documents: Option<PathBuf>, steam_root: Option<PathBuf>) -> Env {
        Env { profile: profile.to_path_buf(), documents: documents.or_else(|| Some(profile.join("Documents"))), steam_root }
    }
    pub fn from_process(documents: Option<PathBuf>) -> Option<Env> {
        let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
        let steam = std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Steam")).filter(|p| p.join("userdata").is_dir());
        Some(Env::derive(&profile, documents, steam))
    }
    pub fn roots(&self) -> SaveRoots {
        let env_dir = |k: &str, fallback: PathBuf| std::env::var_os(k).map(PathBuf::from).unwrap_or(fallback);
        let live = std::env::var_os("USERPROFILE").map(PathBuf::from).as_deref() == Some(self.profile.as_path());
        let pick = |k: &str, fallback: PathBuf| if live { env_dir(k, fallback) } else { fallback };
        SaveRoots {
            documents: self.documents.clone(),
            public_documents: Some(pick("PUBLIC", PathBuf::from("C:/Users/Public")).join("Documents")).filter(|p| p.is_dir()),
            saved_games: Some(self.profile.join("Saved Games")),
            local_app_data: Some(pick("LOCALAPPDATA", self.profile.join("AppData/Local"))),
            local_low: Some(self.profile.join("AppData/LocalLow")),
            app_data: Some(pick("APPDATA", self.profile.join("AppData/Roaming"))),
            program_data: Some(pick("PROGRAMDATA", PathBuf::from("C:/ProgramData"))),
            steam_userdata: self.steam_root.as_ref().map(|s| s.join("userdata")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudConfig {
    pub folder: Option<PathBuf>,
    pub keep: usize,
    pub device: String,
}
impl Default for CloudConfig {
    fn default() -> Self {
        CloudConfig { folder: None, keep: 10, device: "this-pc".into() }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CandidateView {
    pub path: PathBuf,
    pub confidence: Confidence,
    pub source: String,
    pub files: usize,
    pub bytes: u64,
    /// Pre-ticked in the UI: only the stronger layers.
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SnapView {
    pub id: String,
    pub created_ms: u64,
    pub device: String,
    pub reason: String,
    pub encrypted: bool,
    pub files: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusView {
    pub folder_set: bool,
    pub selection: Vec<PathBuf>,
    pub state: Option<SyncState>,
    pub snapshots: Vec<SnapView>,
    pub encrypted_latest: bool,
}

pub struct Service {
    pub dir: PathBuf,
}

impl Service {
    pub fn new(data_dir: &Path) -> Service {
        Service { dir: data_dir.join("cloud_saves") }
    }

    pub fn config(&self) -> CloudConfig {
        fs::read_to_string(self.dir.join("config.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    fn save_config(&self, c: &CloudConfig) -> Res<()> {
        ioe(fs::create_dir_all(&self.dir), &self.dir)?;
        let p = self.dir.join("config.json");
        ioe(fs::write(&p, serde_json::to_string_pretty(c).unwrap()), &p)
    }

    /// Chooses the cloud folder after proving it can be written to.
    pub fn set_folder(&self, folder: &Path, device: &str) -> Res<()> {
        if !folder.is_dir() {
            return err("that folder does not exist");
        }
        let store = folder.join("Hilt Saves");
        ioe(fs::create_dir_all(&store), &store)?;
        let probe = store.join(".hilt-write-test");
        ioe(fs::write(&probe, b"ok"), &probe)?;
        let _ = fs::remove_file(&probe);
        let mut c = self.config();
        c.folder = Some(folder.to_path_buf());
        if !device.trim().is_empty() {
            c.device = device.trim().chars().take(40).collect();
        }
        self.save_config(&c)
    }

    pub fn store(&self) -> Res<PathBuf> {
        match self.config().folder {
            Some(f) if f.is_dir() => Ok(f.join("Hilt Saves")),
            Some(f) => err(format!("the cloud folder {} is not available right now (is the drive connected?)", f.display())),
            None => err("choose a cloud folder first"),
        }
    }

    fn sel_path(&self, game_id: &str) -> PathBuf {
        self.dir.join("games").join(format!("{game_id}.json"))
    }
    pub fn selection(&self, game_id: &str) -> Vec<PathBuf> {
        fs::read_to_string(self.sel_path(game_id)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Remembers which locations are this game's saves. Refuses drive roots and whole standard
    /// folders such as Documents or AppData.
    pub fn set_selection(&self, info: &GameInfo, roots: &SaveRoots, paths: &[PathBuf]) -> Res<()> {
        let whole: Vec<&PathBuf> = [&roots.documents, &roots.public_documents, &roots.saved_games, &roots.local_app_data, &roots.local_low, &roots.app_data, &roots.program_data, &roots.steam_userdata].into_iter().flatten().collect();
        for p in paths {
            if p.components().count() < 3 || whole.contains(&p) || *p == info.dir {
                return err(format!("{} is too broad to be a save location", p.display()));
            }
            if !p.exists() {
                return err(format!("{} does not exist", p.display()));
            }
        }
        let sp = self.sel_path(&info.id);
        if let Some(d) = sp.parent() {
            ioe(fs::create_dir_all(d), d)?;
        }
        ioe(fs::write(&sp, serde_json::to_string(paths).unwrap()), &sp)
    }

    /// Everything Hilt can find for a game, strongest first. `manifest_json` is Ludusavi's
    /// `--api` output when it is available; `observed` comes from a recorded play session.
    pub fn detect(&self, info: &GameInfo, roots: &SaveRoots, manifest_json: Option<&str>, observed: Vec<Candidate>) -> Vec<CandidateView> {
        let mut layers = vec![saves::find_candidates(info, roots), observed];
        if let Some(j) = manifest_json
            && let Ok(f) = saves::from_ludusavi(j) {
                layers.push(f.candidates);
            }
        let chosen = self.selection(&info.id);
        saves::merge(layers)
            .into_iter()
            .map(|c| CandidateView { selected: chosen.contains(&c.path) || (chosen.is_empty() && c.confidence >= Confidence::Likely), path: c.path, confidence: c.confidence, source: c.source, files: c.files, bytes: c.bytes })
            .collect()
    }

    pub fn status(&self, info: &GameInfo, roots: &SaveRoots) -> StatusView {
        let selection = self.selection(&info.id);
        let Ok(store) = self.store() else {
            return StatusView { folder_set: false, selection, state: None, snapshots: vec![], encrypted_latest: false };
        };
        let snaps = saves::list_snapshots(&store, &info.id);
        let local = if selection.is_empty() { None } else { saves::local_hash(&selection, roots, &info.dir).ok().flatten() };
        let markers = SyncMarkers::load(&self.dir);
        let state = Some(saves::sync_state(&store, &info.id, local.as_deref(), markers.get(&info.id)));
        StatusView {
            folder_set: true,
            selection,
            state,
            encrypted_latest: snaps.last().is_some_and(|s| s.encrypted),
            snapshots: snaps.iter().rev().map(|s: &SnapMeta| SnapView { id: s.id.clone(), created_ms: s.created_ms, device: s.device.clone(), reason: s.reason.clone(), encrypted: s.encrypted, files: s.roots.iter().map(|r| r.files.len()).sum() }).collect(),
        }
    }

    pub fn backup(&self, info: &GameInfo, roots: &SaveRoots, now_ms: u64, reason: &str, passphrase: Option<&str>) -> Res<BackupOutcome> {
        let store = self.store()?;
        let selection = self.selection(&info.id);
        if selection.is_empty() {
            return err("pick this game's save locations first");
        }
        let cfg = self.config();
        let out = saves::backup(&BackupArgs { store: &store, info, selection: &selection, roots, device: &cfg.device, now_ms, reason, keep: cfg.keep, passphrase })?;
        let hash = match &out {
            BackupOutcome::Created(m) => m.content_hash.clone(),
            BackupOutcome::Unchanged(id) => saves::list_snapshots(&store, &info.id).into_iter().find(|s| &s.id == id).map(|s| s.content_hash).unwrap_or_default(),
        };
        SyncMarkers::load(&self.dir).set(&self.dir, &info.id, &hash)?;
        Ok(out)
    }

    pub fn restore(&self, info: &GameInfo, roots: &SaveRoots, snapshot_id: &str, now_ms: u64, passphrase: Option<&str>) -> Res<RestoreReport> {
        let store = self.store()?;
        let cfg = self.config();
        let meta = saves::list_snapshots(&store, &info.id).into_iter().find(|s| s.id == snapshot_id).ok_or_else(|| FixError("that backup is no longer in the cloud folder".into()))?;
        let rep = saves::restore(&RestoreArgs { store: &store, info, snapshot_id, roots, device: &cfg.device, now_ms, allow_abs: false, passphrase })?;
        SyncMarkers::load(&self.dir).set(&self.dir, &info.id, &meta.content_hash)?;
        // Make the restored locations the remembered selection on a PC that had none.
        if self.selection(&info.id).is_empty() {
            let mut sel = Vec::new();
            for r in &meta.roots {
                if let Ok(p) = saves::detokenise(&r.token, roots, &info.dir, false) {
                    sel.push(p);
                }
            }
            if !sel.is_empty() {
                let sp = self.sel_path(&info.id);
                if let Some(d) = sp.parent() {
                    ioe(fs::create_dir_all(d), d)?;
                }
                ioe(fs::write(&sp, serde_json::to_string(&sel).unwrap()), &sp)?;
            }
        }
        Ok(rep)
    }

    /// Games that have backups in the cloud folder, for the "restore after reinstall" list.
    pub fn backed_up_games(&self) -> Vec<(String, String, usize)> {
        let Ok(store) = self.store() else { return vec![] };
        let mut v = Vec::new();
        if let Ok(rd) = fs::read_dir(&store) {
            for e in rd.flatten() {
                let id = e.file_name().to_string_lossy().into_owned();
                let snaps = saves::list_snapshots(&store, &id);
                if let Some(l) = snaps.last() {
                    v.push((id, l.game_name.clone(), snaps.len()));
                }
            }
        }
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(p: &Path, body: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    fn setup(user: &str, d: &Path) -> (Env, SaveRoots, GameInfo) {
        let profile = d.join(user);
        for s in ["Documents", "Saved Games", "AppData/Local", "AppData/LocalLow", "AppData/Roaming"] {
            fs::create_dir_all(profile.join(s)).unwrap();
        }
        let game = profile.join("Games/Cool Game");
        fs::create_dir_all(&game).unwrap();
        let env = Env::derive(&profile, None, None);
        let roots = env.roots();
        let info = GameInfo { id: "cool-game".into(), name: "Cool Game".into(), exe_stem: "CoolGame".into(), publisher: None, dir: game, engine: None, steam_app_id: None };
        (env, roots, info)
    }

    #[test]
    fn full_flow_uninstall_reinstall_on_another_user_account() {
        let d = tempfile::tempdir().unwrap();
        let cloud = d.path().join("OneDrive");
        fs::create_dir_all(&cloud).unwrap();
        let svc = Service::new(&d.path().join("alice-app"));
        let (_e, roots, info) = setup("alice", d.path());
        assert!(!svc.status(&info, &roots).folder_set);
        assert!(svc.backup(&info, &roots, 1, "x", None).is_err(), "needs a folder first");
        svc.set_folder(&cloud, "Alice laptop").unwrap();
        w(&roots.documents.as_ref().unwrap().join("Cool Game/slot1.sav"), "chapter 3");
        w(&roots.documents.as_ref().unwrap().join("Cool Game/slot2.sav"), "chapter 4");
        w(&roots.local_app_data.as_ref().unwrap().join("Cool Game/Cache/junk.bin"), "junk");

        let found = svc.detect(&info, &roots, None, vec![]);
        assert_eq!(found.len(), 1);
        assert!(found[0].selected, "Likely and above are pre-ticked");
        svc.set_selection(&info, &roots, &[found[0].path.clone()]).unwrap();
        assert_eq!(svc.status(&info, &roots).state, Some(SyncState::NoBackupYet));
        assert!(matches!(svc.backup(&info, &roots, 1000, "manual", None).unwrap(), BackupOutcome::Created(_)));
        assert_eq!(svc.status(&info, &roots).state, Some(SyncState::InSync));
        assert!(matches!(svc.backup(&info, &roots, 2000, "manual", None).unwrap(), BackupOutcome::Unchanged(_)));
        w(&roots.documents.as_ref().unwrap().join("Cool Game/slot1.sav"), "chapter 5");
        assert_eq!(svc.status(&info, &roots).state, Some(SyncState::LocalNewer));

        // Different user on a new PC (separate app data), same cloud folder.
        let svc2 = Service::new(&d.path().join("bob-app"));
        let (_e2, roots2, info2) = setup("bob", d.path());
        svc2.set_folder(&cloud, "Bob desktop").unwrap();
        assert_eq!(svc2.backed_up_games(), vec![("cool-game".to_string(), "Cool Game".to_string(), 1)]);
        let st = svc2.status(&info2, &roots2);
        assert!(st.folder_set && st.selection.is_empty());
        let snap = svc2.status(&info2, &roots2).snapshots;
        assert!(snap.is_empty() || snap.len() == 1);
        let id = saves::latest(&svc2.store().unwrap(), "cool-game").unwrap().id;
        svc2.restore(&info2, &roots2, &id, 5000, None).unwrap();
        assert_eq!(fs::read_to_string(roots2.documents.as_ref().unwrap().join("Cool Game/slot2.sav")).unwrap(), "chapter 4");
        assert_eq!(svc2.status(&info2, &roots2).state, Some(SyncState::InSync));
        assert!(!svc2.selection("cool-game").is_empty(), "selection learned from the backup");
    }

    #[test]
    fn selection_rules_and_unavailable_cloud_folder() {
        let d = tempfile::tempdir().unwrap();
        let svc = Service::new(&d.path().join("app"));
        let (_e, roots, info) = setup("alice", d.path());
        assert!(svc.set_selection(&info, &roots, &[roots.documents.clone().unwrap()]).is_err(), "whole Documents");
        assert!(svc.set_selection(&info, &roots, std::slice::from_ref(&info.dir)).is_err(), "whole game folder");
        assert!(svc.set_selection(&info, &roots, &[PathBuf::from("/")]).is_err());
        assert!(svc.set_selection(&info, &roots, &[d.path().join("alice/Documents/missing")]).is_err());
        assert!(svc.set_folder(&d.path().join("nope"), "x").is_err());
        let cloud = d.path().join("usb");
        fs::create_dir_all(&cloud).unwrap();
        svc.set_folder(&cloud, "pc").unwrap();
        fs::remove_dir_all(&cloud).unwrap();
        assert!(svc.store().unwrap_err().0.contains("not available"));
        assert!(!svc.status(&info, &roots).folder_set);
        assert!(svc.backed_up_games().is_empty());
    }

    #[test]
    fn encrypted_flow_and_observed_layer() {
        let d = tempfile::tempdir().unwrap();
        let cloud = d.path().join("Dropbox");
        fs::create_dir_all(&cloud).unwrap();
        let svc = Service::new(&d.path().join("app"));
        let (_e, roots, info) = setup("alice", d.path());
        svc.set_folder(&cloud, "pc").unwrap();
        let before = saves::stamp(&roots, &info.dir);
        std::thread::sleep(std::time::Duration::from_millis(30));
        w(&roots.local_low.as_ref().unwrap().join("Odd Co/Weird/progress.dat"), "xp 99");
        let after = saves::stamp(&roots, &info.dir);
        let observed = saves::changed(&before, &after, &roots, &info.dir);
        let found = svc.detect(&info, &roots, None, observed);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].confidence, Confidence::Observed);
        svc.set_selection(&info, &roots, &[found[0].path.clone()]).unwrap();
        svc.backup(&info, &roots, 1, "manual", Some("secret")).unwrap();
        assert!(svc.status(&info, &roots).encrypted_latest);
        fs::remove_dir_all(&found[0].path).unwrap();
        let id = svc.status(&info, &roots).snapshots[0].id.clone();
        assert!(svc.restore(&info, &roots, &id, 2, None).is_err());
        svc.restore(&info, &roots, &id, 3, Some("secret")).unwrap();
        assert_eq!(fs::read_to_string(found[0].path.join("progress.dat")).unwrap(), "xp 99");
        assert!(svc.restore(&info, &roots, "nope", 4, None).is_err());
    }
}
