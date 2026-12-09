#[path = "ddl.rs"]
mod ddl;
use crate::install_status::{Revision, free_bytes, revision};
use crate::{
    app::{AppState, hidden, open_in_explorer, register_game},
    download_speed::{self, Measurement, Package},
    download_tools::{ARIA, HATCH, INNO, Result, err},
    hosters,
    transfer::{self, Progress},
};
use hilt_core::{detect, library, paths};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State, Url};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub struct DownloadFile {
    pub name: String,
    pub urls: Vec<String>,
    pub referer: Option<String>,
}

/// Who moves the bytes: Hilt's own segmented engine (aria2), or Internet Download Manager.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    Hilt,
    Idm,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Moving,
    Queued,
    Preparing,
    Downloading,
    Pausing,
    Paused,
    Extracting,
    Importing,
    Ready,
    Complete,
    Failed,
}

#[derive(Clone, Serialize, Deserialize)]
struct Job {
    #[serde(default)] moving_to:Option<PathBuf>,
    /// Files are being moved to another folder: nothing else may touch this job.
    #[serde(skip)]
    relocating: bool,
    /// Archive relative to Files, saved before HatchZip starts consuming it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extracting_archive: Option<PathBuf>,
    id: String,
    name: String,
    folder: PathBuf,
    files: Vec<DownloadFile>,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    scores: Vec<Measurement>,
    #[serde(default)]
    selected: Option<usize>,
    stage: Stage,
    received: usize,
    #[serde(default)]
    revisions: Vec<Option<Revision>>,
    detail: String,
    game: Option<String>,
    #[serde(default)]
    engine: Engine,
    /// IDM already has these files in its queue (don't add them twice on resume).
    #[serde(default)]
    idm_sent: bool,
    /// Run a game's installer unattended instead of showing it (Guided is the default).
    #[serde(default)]
    silent: bool,
    #[serde(skip)]
    progress: Progress,
}

#[derive(Serialize)]
pub struct DownloadView {
    id: String,
    name: String,
    folder: PathBuf,
    stage: Stage,
    detail: String,
    game: Option<String>,
    progress: Progress,
    part: usize,
    parts: usize,
    mirrors: usize,
    source: Option<String>,
    scores: Vec<Measurement>,
    engine: Engine,
}

pub struct Downloads {
    lease: Option<fs::File>,
    root: PathBuf,
    jobs: Mutex<Vec<Job>>,
    wake: Condvar,
}

impl Downloads {
    pub fn load(root: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&root)?;
        let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).read(true).open(root.join("manager.lock"))?;
        let lease = match lock.try_lock() {
            Ok(()) => Some(lock), Err(std::fs::TryLockError::WouldBlock) => None,
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        };
        let mut jobs: Vec<Job> = match fs::read(root.join("queue.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        for j in &mut jobs {
            if matches!(
                j.stage,
                Stage::Preparing
                    | Stage::Downloading
                    | Stage::Pausing
                    | Stage::Extracting
                    | Stage::Importing
            ) {
                j.stage = Stage::Paused;
                j.detail = "Interrupted. Resume to continue.".into();
            }
        }
        Ok(Self {
            lease,
            root,
            jobs: Mutex::new(jobs),
            wake: Condvar::new(),
        })
    }
    fn save(&self, jobs: &[Job]) -> Result<()> {
        self.owner()?;
        paths::write_atomic(
            &self.root.join("queue.json"),
            &serde_json::to_vec(jobs).map_err(err)?,
        )
        .map_err(err)
    }
    fn owner(&self)->Result<()> {
        self.lease.as_ref().map(|_|()).ok_or_else(|| "Downloads are managed in the first open Hilt window.".into())
    }
    fn edit(&self, id: &str, change: impl FnOnce(&mut Job) -> Result<()>) -> Result<()> {
        let mut jobs = self.jobs.lock().unwrap();
        let j = jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or("Download not found.")?;
        let prev = j.clone();
        change(j)?;
        if let Err(e) = self.save(&jobs) {
            *jobs.iter_mut().find(|j| j.id == id).unwrap() = prev;
            return Err(e);
        }
        self.wake.notify_one();
        Ok(())
    }
    fn phase(&self, id: &str, stage: Stage) -> Result<()> {
        self.edit(id, |j| {
            if j.stage == Stage::Pausing {
                return Err("Paused".into());
            }
            j.stage = stage;
            j.progress = Progress::default();
            Ok(())
        })
    }
}

impl Downloads {
    /// The download that installed this game: (job id, job folder).
    pub(crate) fn job_for_game(&self, game: &str) -> Option<(String, PathBuf)> {
        self.jobs.lock().unwrap().iter().find(|j| j.game.as_deref() == Some(game) && j.stage == Stage::Complete).map(|j| (j.id.clone(), j.folder.clone()))
    }
    pub(crate) fn forget_job(&self, id: &str) -> Result<()> {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.retain(|j| j.id != id);
        self.save(&jobs)
    }
}

#[tauri::command]
pub fn list_downloads(st: State<'_, Downloads>) -> Result<Vec<DownloadView>> {
    st.owner()?;
    Ok(st.jobs
        .lock()
        .unwrap()
        .iter()
        .rev()
        .map(|j| DownloadView {
            id: j.id.clone(),
            name: j.name.clone(),
            stage: j.stage,
            detail: j.detail.clone(),
            folder: j.folder.clone(),
            game: j.game.clone(),
            progress: j.progress.clone(),
            part: (j.received + 1).min(j.files.len()),
            parts: j.files.len(),
            mirrors: j.files.get(j.received).map_or(0, |f| f.urls.len()),
            source: j
                .selected
                .and_then(|i| j.packages.get(i))
                .map(|p| p.source.clone()),
            scores: j.scores.clone(),
            engine: j.engine,
        })
        .collect())
}

fn valid_name(name: &str) -> bool {
    let device = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && name.len() < 220
        && !name.starts_with('.')
        && !name.ends_with([' ', '.'])
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !matches!(
            device.as_str(),
            "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|s| {
            device
                .strip_prefix(s)
                .is_some_and(|n| n.len() <= 2 && n.chars().all(char::is_numeric))
        })
        && !name.to_lowercase().ends_with(".aria2")
}

fn web_url(value: &str) -> bool {
    !value.chars().any(char::is_control)
        && Url::parse(value).is_ok_and(|u| {
            matches!(u.scheme(), "https" | "http")
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

fn validate_files(files: &[DownloadFile]) -> Result<()> {
    if files.is_empty() {
        return Err("Add a download link.".into());
    }
    let mut names = HashSet::new();
    for f in files {
        if !valid_name(&f.name) || !names.insert(f.name.to_lowercase()) {
            return Err("Each file needs a unique Windows filename.".into());
        }
        let magnet = f.urls.len() == 1
            && f.urls[0].starts_with("magnet:?")
            && f.urls[0].contains("xt=urn:btih:");
        if !magnet && (f.urls.is_empty() || !f.urls.iter().all(|url| web_url(url))) {
            return Err("Use an HTTP(S) file link or a BitTorrent magnet link.".into());
        }
        if f.referer.as_deref().is_some_and(|r| !web_url(r)) {
            return Err("Invalid source page.".into());
        }
    }
    if files.len() > 1
        && files.iter().any(|f| {
            f.name.to_lowercase().ends_with(".torrent") || f.urls[0].starts_with("magnet:")
        })
    {
        return Err("Queue each torrent as a separate download.".into());
    }
    Ok(())
}

#[tauri::command]
pub fn queue_download(
    app: AppHandle,
    st: State<'_, Downloads>,
    name: String,
    packages: Vec<Package>,
    destination: Option<PathBuf>,
    engine: Option<Engine>,
    silent: Option<bool>,
) -> Result<()> {
    let files = packages
        .first()
        .ok_or("Add at least one download source.")?
        .files
        .clone();
    for package in &packages {
        validate_files(&package.files)?;
        crate::parts::check_files(&package.files)?;
    }
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter the game name.".into());
    }
    let engine = engine.unwrap_or_default();
    if engine == Engine::Idm {
        idm_exe().ok_or("Internet Download Manager isn't installed (IDMan.exe not found).")?;
        if files.iter().any(|f| f.urls[0].starts_with("magnet:")) {
            return Err("IDM can't download torrents. Use Hilt for this one.".into());
        }
    }
    let base = destination.unwrap_or(app.path().download_dir().map_err(err)?.join("Hilt"));
    enqueue(&st, name, packages, files, base, engine, silent.unwrap_or(false))
}

fn enqueue(
    st: &Downloads,
    name: &str,
    packages: Vec<Package>,
    files: Vec<DownloadFile>,
    base: PathBuf,
    engine: Engine,
    silent: bool,
) -> Result<()> {
    st.owner()?;
    if !base.is_absolute() {
        return Err("Choose a destination folder.".into());
    }
    fs::create_dir_all(&base).map_err(err)?;
    let id = Uuid::new_v4().simple().to_string();
    let folder = base.join(format!("{}-{}", library::slug(name), &id[..8]));
    fs::create_dir(&folder).map_err(err)?;
    let mut jobs = st.jobs.lock().unwrap();
    jobs.push(Job {
        moving_to:None,
        relocating: false,
        extracting_archive: None,
        id,
        name: name.into(),
        folder,
        files,
        packages,
        scores: Vec::new(),
        selected: None,
        stage: Stage::Queued,
        received: 0,
        revisions: Vec::new(),
        detail: String::new(),
        game: None,
        engine,
        idm_sent: false,
        silent,
        progress: Progress::default(),
    });
    if let Err(e) = st.save(&jobs) {
        if let Some(j)=jobs.pop(){ let _=fs::remove_dir(j.folder); }
        return Err(e);
    }
    st.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub fn control_download(st: State<'_, Downloads>, library: State<'_, AppState>, id: String, action: String) -> Result<()> {
    st.owner()?;
    if action == "update" {
        let job = st
            .jobs
            .lock()
            .unwrap()
            .iter()
            .find(|j| j.id == id && matches!(j.stage, Stage::Complete | Stage::Ready))
            .cloned()
            .ok_or("Installation not found.")?;
        let package = Package {
            source: job
                .selected
                .and_then(|i| job.packages.get(i))
                .map(|p| p.source.clone())
                .unwrap_or_else(|| "Direct links".into()),
            files: job.files.clone(),
        };
        return enqueue(
            &st,
            &job.name,
            vec![package],
            job.files,
            job.folder
                .parent()
                .ok_or("Installation folder unavailable.")?
                .to_owned(),
            job.engine,
            job.silent,
        );
    }
    if action == "folder" {
        let jobs = st.jobs.lock().unwrap();
        let job = jobs
            .iter()
            .find(|j| j.id == id)
            .ok_or("Download not found.")?;
        return open_in_explorer(&job.folder);
    }
    if action == "forget" {
        let mut jobs = st.jobs.lock().unwrap();
        let index = jobs
            .iter()
            .position(|j| j.id == id)
            .ok_or("Download not found.")?;
        if jobs[index].relocating {
            return Err("Wait for the files to finish moving.".into());
        }
        if !matches!(
            jobs[index].stage,
            Stage::Paused | Stage::Failed | Stage::Queued | Stage::Ready | Stage::Complete
        ) {
            return Err("Pause the download first.".into());
        }
        let job = jobs.remove(index);
        if let Err(e) = st.save(&jobs) {
            jobs.insert(index, job);
            return Err(e);
        }
        drop(jobs);
        // Removing a download removes everything it put on disk: parts, unpacked files and any
        // half-finished install. Only a game already added to the library is kept; the game
        // menu's Uninstall handles that one.
        let in_library = job.game.as_deref().is_some_and(|g| library.game(g).is_ok());
        if !in_library && matches!(job.stage, Stage::Paused | Stage::Failed | Stage::Queued | Stage::Ready | Stage::Complete) && own_folder(&job) {
            thread::spawn(move || { remove_tree(&job.folder); });
        }
        return Ok(());
    }
    st.edit(&id, |j| {
        if j.relocating {
            return Err("Wait for the files to finish moving.".into());
        }
        match (action.as_str(), j.stage) {
            ("pause", Stage::Queued) => j.stage = Stage::Paused,
            ("pause", Stage::Downloading | Stage::Preparing) => j.stage = Stage::Pausing,
            ("resume", Stage::Paused | Stage::Failed) => {
                j.stage = Stage::Queued;
                j.detail.clear();
            }
            _ => return Err("That action is unavailable at this stage.".into()),
        }
        Ok(())
    })
}

#[tauri::command]
pub async fn check_download_update(st: State<'_, Downloads>, id: String) -> Result<bool> {
    let job = st
        .jobs
        .lock()
        .unwrap()
        .iter()
        .find(|j| j.id == id)
        .cloned()
        .ok_or("Installation not found.")?;
    let mut unknown = false;
    for (i, file) in job.files.iter().enumerate() {
        let Some(before) = job.revisions.get(i).and_then(Option::as_ref) else {
            unknown = true;
            continue;
        };
        let now = revision(&file.urls[0], file.referer.as_deref())?;
        match before.changed(&now) {
            Some(true) => return Ok(true),
            Some(false) => (),
            None => unknown = true,
        }
    }
    if unknown {
        return Err("This host does not publish enough version information. Check the source listing for a newer release.".into());
    }
    Ok(false)
}

#[tauri::command]
pub fn link_download(
    st: State<'_, Downloads>,
    library: State<'_, AppState>,
    id: String,
    exe: PathBuf,
) -> Result<()> {
    st.owner()?;
    st.edit(&id, |j| {
        if j.stage != Stage::Ready {
            return Err("This download is not ready to add.".into());
        }
        j.game = Some(register_game(&library, exe.clone(), Some(game_title(&j.name)), false)?);
        j.stage = Stage::Complete;
        j.detail = freed_note(clean_job(&j.folder, &exe));
        Ok(())
    })
}

fn finish_move(st:&Downloads,library:&AppState,j:&Job)->Result<()>{
    let new=j.moving_to.as_ref().ok_or("Missing relocation destination.")?;
    if new.is_dir(){
        library.rebase_game(j.game.as_deref().ok_or("Missing game.")?,&j.folder,new)?;
        st.edit(&j.id,|entry|{
            if entry.folder.is_dir(){entry.detail=format!("Previous copy kept at {}",entry.folder.display());}
            else{entry.detail.clear();}
            entry.folder=new.clone();entry.stage=Stage::Complete;entry.moving_to=None;Ok(())
        })
    }else if j.folder.is_dir(){
        st.edit(&j.id,|entry|{entry.stage=Stage::Complete;entry.moving_to=None;Ok(())})
    }else{Err("Reconnect the installation drive to finish relocation.".into())}
}

#[tauri::command]
pub async fn relocate_download(app:AppHandle,id:String,destination:PathBuf)->Result<()>{
    tauri::async_runtime::spawn_blocking(move||{
        let st=app.state::<Downloads>();st.owner()?;
        let library=app.state::<AppState>();
        let mut job=st.jobs.lock().unwrap().iter().find(|j|j.id==id).cloned().ok_or("Installation not found.")?;
        if job.stage==Stage::Moving{return finish_move(&st,&library,&job);}
        if job.stage!=Stage::Complete{return Err("Only a completed installation can be relocated.".into());}
        let new=crate::relocate::target(&job.folder,&destination)?;
        st.edit(&id,|j|{
            if j.stage!=Stage::Complete{return Err("The installation is busy.".into());}
            j.stage=Stage::Moving;j.moving_to=Some(new.clone());Ok(())
        })?;
        job.moving_to=Some(new.clone());
        if let Err(e)=crate::relocate::transfer(&library,job.game.as_deref().ok_or("Missing game.")?,&job.folder,&new){
            st.edit(&id,|j|{j.stage=Stage::Complete;j.moving_to=None;Ok(())})?;
            return Err(e);
        }
        finish_move(&st,&library,&job)
    }).await.map_err(err)?
}

/// Copy a folder tree (used when a move crosses drives).
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(err)?;
    for entry in fs::read_dir(from).map_err(err)? {
        let entry = entry.map_err(err)?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(err)?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(err)?;
        }
    }
    Ok(())
}

/// Move a download that isn't finished (paused, failed or waiting) to another folder or drive,
/// keeping every part already downloaded, then queue it again so it continues there. This is how
/// a download that ran out of space carries on somewhere with room.
#[tauri::command]
pub async fn relocate_unfinished(app: AppHandle, id: String, destination: PathBuf) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<Downloads>();
        st.owner()?;
        let job = st.jobs.lock().unwrap().iter().find(|j| j.id == id).cloned().ok_or("Download not found.")?;
        if job.relocating || !matches!(job.stage, Stage::Paused | Stage::Failed | Stage::Queued) || job.game.is_some() {
            return Err("Pause the download first.".into());
        }
        if !own_folder(&job) {
            return Err("This download's folder can't be moved.".into());
        }
        let new = destination.join(job.folder.file_name().ok_or("This download has no folder.")?);
        if new == job.folder {
            return Ok(());
        }
        if new.starts_with(&job.folder) {
            return Err("Choose a folder outside the download's own folder.".into());
        }
        // A half-joined file left by an older version can't be continued (no record of how far it
        // got), and the segments are all still there: drop it before moving, so it isn't copied.
        if let Ok(parts) = fs::read_dir(job.folder.join("Files")) {
            for part in parts.flatten() {
                let dir = part.path();
                if dir.join("assembled").is_file() && !dir.join("merge.json").is_file() {
                    let _ = fs::remove_file(dir.join("assembled"));
                }
            }
        }
        st.edit(&id, |j| {
            j.relocating = true;
            j.stage = Stage::Paused;
            j.detail = "Moving files to the new folder…".into();
            Ok(())
        })?;
        let undo = |msg: String| {
            let _ = st.edit(&id, |j| {
                j.relocating = false;
                j.detail = msg.clone();
                Ok(())
            });
            msg
        };
        // A half-finished earlier move left a partial copy under this job's own name.
        if new.exists() {
            remove_tree(&new);
        }
        if let Err(e) = fs::create_dir_all(&destination).map_err(err) {
            return Err(undo(e));
        }
        if fs::rename(&job.folder, &new).is_err() {
            // Another drive: copy, and only drop the original once the copy is complete.
            if let Err(e) = copy_tree(&job.folder, &new) {
                remove_tree(&new);
                return Err(undo(format!("Couldn't move the files: {e}")));
            }
            let old = job.folder.clone();
            thread::spawn(move || { remove_tree(&old); });
        }
        st.edit(&id, |j| {
            j.relocating = false;
            j.folder = new.clone();
            j.stage = Stage::Queued;
            j.detail.clear();
            Ok(())
        })
    })
    .await
    .map_err(err)?
}

pub fn spawn(app: AppHandle) {
    thread::spawn(move || {
        let st = app.state::<Downloads>();
        if st.owner().is_err(){return;}
        // Older versions left completed offline installers at "Files ready".
        let ready: Vec<_> = st.jobs.lock().unwrap().iter().filter(|j| j.stage == Stage::Ready).cloned().collect();
        for job in ready {
            if [job.folder.join("Files"), job.folder.join("Game")].iter()
                .any(|root| source_installer(root).ok().flatten().is_some()) {
                let _ = st.edit(&job.id, |j| { j.stage = Stage::Queued; j.detail.clear(); Ok(()) });
            }
        }
        let done: Vec<_> = st.jobs.lock().unwrap().iter().filter(|j| j.stage == Stage::Complete).cloned().collect();
        for job in done {
            if let Some(g) = job.game.as_deref().and_then(|g| app.state::<AppState>().game(g).ok()) {
                clean_job(&job.folder, &g.exe);
            }
        }
        let interrupted:Vec<_>=st.jobs.lock().unwrap().iter().filter(|j|j.stage==Stage::Moving).cloned().collect();
        for j in interrupted{
            let _=finish_move(&st,&app.state::<AppState>(),&j);
        }
        loop {
            let jobs = st.jobs.lock().unwrap();
            let mut jobs = st
                .wake
                .wait_while(jobs, |js| !js.iter().any(|j| j.stage == Stage::Queued))
                .unwrap();
            let job = jobs.iter_mut().find(|j| j.stage == Stage::Queued).unwrap();
            job.stage = Stage::Preparing;
            let job = job.clone();
            drop(jobs);
            if job.engine == Engine::Idm {
                // IDM moves the bytes; waiting for it mustn't hold up Hilt's own queue.
                let app = app.clone();
                thread::spawn(move || {
                    let st = app.state::<Downloads>();
                    let result = run(&st, &app.state::<AppState>(), &job);
                    settle(&app, &st, &job, result);
                });
                continue;
            }
            let result = run(&st, &app.state::<AppState>(), &job);
            settle(&app, &st, &job, result);
        }
    });
}

fn settle(app: &AppHandle, st: &Downloads, job: &Job, result: Result<Option<String>>) {
            let freed = match &result {
                Ok(Some(game)) => app.state::<AppState>().game(game).map(|g| clean_job(&job.folder, &g.exe)).unwrap_or(0),
                _ => 0,
            };
            let saved = st.edit(&job.id, |j| {
                match result {
                    Ok(Some(game)) => {
                        j.stage = Stage::Complete;
                        j.detail = freed_note(freed);
                        j.game = Some(game);
                    }
                    Ok(None) => {
                        j.stage = Stage::Ready;
                        j.detail = "Choose the game executable after installation.".into();
                    }
                    Err(_) if j.stage == Stage::Pausing => j.stage = Stage::Paused,
                    Err(e) => {
                        j.stage = Stage::Failed;
                        j.detail = e;
                    }
                }
                j.progress.speed = 0;
                Ok(())
            });
            if let Err(e) = saved {
                eprintln!("Could not save download status: {e}");
            }
            let _ = app.emit_to("main", "downloads-updated", ());
}

/// The game's name without the release label ("Hollow Knight: Silksong – v1.0.28324" ->
/// "Hollow Knight: Silksong"), so the library shows it cleanly and Steam art matches it.
pub(crate) fn game_title(release: &str) -> String {
    crate::dl_sources::browse::display_name(release.trim()).to_string()
}

/// Delete a folder and everything in it. A scanner or a process that just exited can hold a file
/// for a moment, so try again for several seconds. True when the folder is gone.
fn remove_tree(dir: &Path) -> bool {
    for _ in 0..10 {
        if !dir.exists() { return true; }
        let _ = fs::remove_dir_all(dir);
        if !dir.exists() { return true; }
        thread::sleep(Duration::from_secs(1));
    }
    false
}

/// A folder Hilt made for this job (`<slug>-<id prefix>`), so deleting it can't hit anything else.
fn own_folder(job: &Job) -> bool {
    job.folder.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&format!("-{}", &job.id[..8.min(job.id.len())])))
}

/// After a game is installed, delete what the job left behind: the downloaded archives or
/// installer (`Files`), the unpacked repack once its setup was extracted into `Installed`
/// (`Game`), and interrupted extractions (`Unpacking`, `.tmp*`). The top-level folder the game
/// runs from is kept whichever it is; in it only transfer bookkeeping goes. Returns bytes freed.
fn clean_job(folder: &Path, exe: &Path) -> u64 {
    let keep = exe.strip_prefix(folder).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_owned());
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    let size = |p: &Path| walk_files(p).unwrap_or_default().iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum::<u64>();
    let mut freed = 0;
    for e in entries.flatten() {
        let name = e.file_name();
        if keep.as_deref() == Some(name.as_os_str()) || !e.file_type().is_ok_and(|t| t.is_dir()) { continue; }
        let n = name.to_string_lossy();
        if !matches!(n.as_ref(), "Files" | "Game" | "Unpacking") && !n.starts_with(".tmp") { continue; }
        let bytes = size(&e.path());
        if fs::remove_dir_all(e.path()).is_ok() { freed += bytes; }
    }
    if let Some(Ok(entries)) = keep.map(|k| fs::read_dir(folder.join(k))) {
        for e in entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())) {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            let bookkeeping = n.ends_with(".aria2") || n == "idm-sent" || (n.starts_with(".part-") && n.ends_with(".done"));
            if bookkeeping && let Ok(m) = e.metadata() && fs::remove_file(e.path()).is_ok() { freed += m.len(); }
        }
    }
    freed
}

fn freed_note(freed: u64) -> String {
    if freed < 1 << 20 { return String::new(); }
    let gb = freed as f64 / (1u64 << 30) as f64;
    if gb >= 1.0 { format!("Freed {gb:.1} GB of download files.") } else { format!("Freed {} MB of download files.", freed >> 20) }
}

/// Loose .bin files a repack's setup reads from its own folder (FitGirl's fg-optional and
/// fg-selective files) go next to the unpacked setup.exe. Hard links: no extra disk space, and
/// the downloaded copies stay where a resumed download checks them.
fn place_extras(files: &[DownloadFile], incoming: &Path, game: &Path) -> Result<()> {
    let dir = source_installer(game)?.and_then(|s| s.parent().map(Path::to_path_buf)).unwrap_or_else(|| game.to_path_buf());
    for f in files.iter().filter(|f| f.name.to_ascii_lowercase().ends_with(".bin")) {
        let (from, to) = (incoming.join(&f.name), dir.join(&f.name));
        if from.is_file() && !to.exists() && fs::hard_link(&from, &to).is_err() {
            fs::copy(&from, &to).map_err(err)?;
        }
    }
    Ok(())
}

fn is_archive(p: &Path) -> bool {
    let name = p
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if let Some((_, tail)) = name.rsplit_once(".part") {
        if let Some(num) = tail
            .strip_suffix(".rar")
            .and_then(|s| s.parse::<u32>().ok())
        {
            // Accept both part1.rar and part01.rar (zero-padded) as volume one.
            return num == 1;
        }
    }
    [
        ".zip", ".rar", ".7z", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".tar.zst", ".7z.001",
        ".zip.001",
    ]
    .iter()
    .any(|ext| name.ends_with(ext))
}

/// Bytes under a folder; 0 while it doesn't exist yet.
fn tree_bytes(dir: &Path) -> u64 {
    walk_files(dir).unwrap_or_default().iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum()
}

/// How much an unpack or install will write: exact for one zip, otherwise `guess` times the
/// bytes already on disk in `source`. The bool says whether it is exact.
fn expected_size(archives: &[PathBuf], source: &Path, guess: f64) -> (u64, bool) {
    if let [one] = archives
        && one.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        && let Ok(f) = fs::File::open(one)
        && let Ok(mut z) = zip::ZipArchive::new(f)
    {
        let total: u64 = (0..z.len()).filter_map(|i| z.by_index_raw(i).ok().map(|e| e.size())).sum();
        if total > 0 {
            return (total, true);
        }
    }
    ((tree_bytes(source) as f64 * guess) as u64, false)
}

/// The total to show. A guess never reaches 100% and grows when it was too low.
fn shown_total(done: u64, total: u64, exact: bool) -> u64 {
    if exact {
        total.max(done)
    } else if done.saturating_mul(100) >= total.saturating_mul(97) {
        done.saturating_mul(100) / 97 + 1
    } else {
        total
    }
}

/// Publish how much `dir` has grown, as this job's progress.
fn report_growth(st: &Downloads, id: &str, dir: &Path, total: u64, exact: bool, phase: &'static str, prev: &mut (Instant, u64)) {
    let done = tree_bytes(dir);
    let speed = (done.saturating_sub(prev.1) as f64 / prev.0.elapsed().as_secs_f64().max(0.001)) as u64;
    *prev = (Instant::now(), done);
    let mut jobs = st.jobs.lock().unwrap();
    if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
        j.progress = Progress { done, total: shown_total(done, total, exact), speed, estimated: !exact, phase, ..Default::default() };
    }
}

/// HatchZip's exit codes in words: 3 means it checked the free space first and changed nothing.
fn unpack_error(code: Option<i32>, stderr: &str) -> String {
    match code {
        Some(3) => "DISK_FULL: Not enough free space to unpack on this drive. Nothing was changed. Press Change folder and pick a drive with more space, or free some space, then retry.".into(),
        Some(4) => "The downloaded archive is damaged. Remove it and download it again.".into(),
        Some(5) => "The archive is password-protected.".into(),
        _ => format!("HatchZip: {}", stderr.trim()),
    }
}

/// Run a hidden child to the end while `dir` is measured for the progress bar.
/// Returns (exit code, stderr).
fn run_watched(st: &Downloads, id: &str, cmd: &mut Command, dir: &Path, total: u64, exact: bool) -> Result<(Option<i32>, String)> {
    let mut child = hidden(cmd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(err)?;
    let mut pipe = child.stderr.take();
    let reader = thread::spawn(move || {
        let mut text = String::new();
        if let Some(p) = pipe.as_mut() {
            let _ = std::io::Read::read_to_string(p, &mut text);
        }
        text
    });
    let mut prev = (Instant::now(), tree_bytes(dir));
    report_growth(st, id, dir, total, exact, "unpack", &mut prev);
    let status = loop {
        if let Some(s) = child.try_wait().map_err(err)? {
            break s;
        }
        thread::sleep(Duration::from_millis(700));
        report_growth(st, id, dir, total, exact, "unpack", &mut prev);
    };
    Ok((status.code(), reader.join().unwrap_or_default()))
}

fn walk_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).map_err(err)? {
            let entry = entry.map_err(err)?;
            let ty = entry.file_type().map_err(err)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if entry
                    .path()
                    .symlink_metadata()
                    .map_err(err)?
                    .file_attributes()
                    & 0x400
                    != 0
                {
                    continue;
                }
            }
            if ty.is_dir() {
                dirs.push(entry.path());
            }
            if ty.is_file() {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}

fn is_setup(p: &Path) -> bool {
    let name = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    name.ends_with(".exe") && (name == "setup.exe" || name.starts_with("setup_") || name.starts_with("setup-"))
}

fn source_installer(root: &Path) -> Result<Option<PathBuf>> {
    let mut installers = walk_files(root)?.into_iter().filter(|p| is_setup(p))
        .filter(|p| !p.strip_prefix(root).unwrap_or(p).components().any(|c| {
            let s = c.as_os_str().to_string_lossy().to_ascii_lowercase();
            ["redist", "directx", "prereq", "support"].iter().any(|word| s.contains(word))
        })).collect::<Vec<_>>();
    installers.sort_by_key(|p| p.components().count());
    Ok(installers.first().filter(|first| installers.get(1).is_none_or(|next| next.components().count() > first.components().count())).cloned())
}

fn gog_launch(files: &[PathBuf]) -> Option<PathBuf> {
    for path in files.iter().filter(|p| p.extension().is_some_and(|x| x == "info") && p.file_name().unwrap_or_default().to_string_lossy().starts_with("goggame-")) {
        let Ok(bytes) = fs::read(path) else { continue };
        let Ok(info) = serde_json::from_slice::<serde_json::Value>(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)) else { continue };
        let Some(tasks) = info["playTasks"].as_array() else { continue };
        for task in tasks.iter().filter(|t| t["isPrimary"] == true && t["type"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("FileTask"))) {
            let Some(rel) = task["path"].as_str().map(Path::new) else { continue };
            if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) { continue; }
            let exe = path.parent()?.join(rel);
            if exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && !is_setup(&exe) && files.contains(&exe) { return Some(exe); }
        }
    }
    None
}

fn installed_exe(st: &Downloads, job: &Job, source: &Path, cache: &Path) -> Result<Option<PathBuf>> {
    let dest = job.folder.join("Installed");
    if dest.is_dir() && let Some(exe) = game_executable(&dest)? { return Ok(Some(exe)); }
    if let Some(exe) = game_executable(source)? { return Ok(Some(exe)); }
    let Some(setup) = source_installer(source)? else { return Ok(None) };
    st.phase(&job.id, Stage::Extracting)?;
    st.edit(&job.id, |j| { j.detail = "Installing game files…".into(); Ok(()) })?;
    // 1. Unpack the installer without running it: GOG offline installers, no admin prompt.
    if !dest.exists() && let Some(exe) = inno_unpack(cache, &job.folder, &setup, &dest)? {
        return Ok(Some(exe));
    }
    // 2. Repacks (FitGirl, DODI, ...) keep the game in their own compressed archives that only
    //    their setup can read: run it unattended into Installed.
    let kind = setup_kind(&setup);
    let log = job.folder.join("install.log");
    let dir = setup.parent().unwrap_or(source);
    if !job.silent {
        // Guided: the installer's own window (options, music toggle, progress), already pointed at
        // Installed. Hilt waits and adds the game when it closes.
        st.edit(&job.id, |j| { j.detail = "The installer is open. Choose its options and finish it there; Hilt adds the game when it closes.".into(); Ok(()) })?;
        let args = match kind {
            Some(SetupKind::Inno) => format!(r#"/DIR="{}" /LANG=english /LOG="{}""#, dest.display(), log.display()),
            Some(SetupKind::Nsis) => format!("/D={}", dest.display()),
            None => String::new(),
        };
        let (total, exact) = expected_size(&[], source, 2.2);
        let mut prev = (Instant::now(), tree_bytes(&dest));
        report_growth(st, &job.id, &dest, total, exact, "install", &mut prev);
        let code = run_installer(&setup, &args, dir, true, || report_growth(st, &job.id, &dest, total, exact, "install", &mut prev))?;
        if code != 0 {
            return Err("The installer was closed before it finished. Retry to open it again.".into());
        }
        st.edit(&job.id, |j| { j.detail.clear(); Ok(()) })?;
        // Installed somewhere else: the user points Hilt at the game.
        return game_executable(&dest).or(Ok(None));
    }
    let Some(kind) = kind else { return Ok(None) };
    st.edit(&job.id, |j| { j.detail = "Installing in the background. Windows may ask for permission once.".into(); Ok(()) })?;
    let args = match kind {
        SetupKind::Inno => format!(r#"/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /NOCANCEL /LANG=english /DIR="{}" /LOG="{}""#, dest.display(), log.display()),
        // NSIS wants /D last and unquoted.
        SetupKind::Nsis => format!("/S /D={}", dest.display()),
    };
    let (total, exact) = expected_size(&[], source, 2.2);
    let mut prev = (Instant::now(), tree_bytes(&dest));
    report_growth(st, &job.id, &dest, total, exact, "install", &mut prev);
    let code = run_installer(&setup, &args, dir, false, || report_growth(st, &job.id, &dest, total, exact, "install", &mut prev))?;
    if code != 0 {
        return Err(format!("The installer stopped with code {code}.{}", if log.is_file() { format!(" Its log: {}", log.display()) } else { String::new() }));
    }
    let exe = game_executable(&dest)?.ok_or("The installer finished but no game executable was found. Use Choose game .exe.")?;
    st.edit(&job.id, |j| { j.detail.clear(); Ok(()) })?;
    Ok(Some(exe))
}

/// innoextract into a temp folder; kept as Installed only if it holds a game.
fn inno_unpack(cache: &Path, folder: &Path, setup: &Path, dest: &Path) -> Result<Option<PathBuf>> {
    let tool = INNO.install(cache)?;
    let temp = tempfile::tempdir_in(folder).map_err(err)?;
    let output = hidden(Command::new(tool).args(["--extract", "--gog", "--exclude-temp", "--silent", "--output-dir"])
        .arg(temp.path()).arg(setup)).output().map_err(err)?;
    if !output.status.success() {
        return Ok(None);
    }
    let Some(exe) = game_executable(temp.path())? else { return Ok(None) };
    let target = dest.join(exe.strip_prefix(temp.path()).map_err(err)?);
    fs::rename(temp.path(), dest).map_err(err)?;
    Ok(Some(target))
}

#[derive(Debug, PartialEq)]
enum SetupKind { Inno, Nsis }

/// Which installer framework built a setup.exe, from the markers in its first 32 MB.
fn setup_kind(setup: &Path) -> Option<SetupKind> {
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(setup).ok()?.take(32 << 20).read_to_end(&mut head).ok()?;
    let has = |m: &[u8]| head.windows(m.len()).any(|w| w == m);
    if has(b"Inno Setup") { Some(SetupKind::Inno) } else if has(b"Nullsoft") { Some(SetupKind::Nsis) } else { None }
}

/// Start an installer the way Explorer would (so its admin manifest gets the UAC prompt, which
/// CreateProcess can't do), shown or hidden, and wait for it, calling `tick` every few seconds.
/// Returns its exit code.
#[cfg(windows)]
fn run_installer(exe: &Path, args: &str, dir: &Path, show: bool, mut tick: impl FnMut()) -> Result<u32> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_TIMEOUT},
        System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
    };
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, params, cwd) = (wide(OsStr::new("open")), wide(exe.as_os_str()), wide(OsStr::new(args)), wide(dir.as_os_str()));
    // SAFETY: plain C struct; every pointer set below outlives the call.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.lpDirectory = cwd.as_ptr();
    info.nShow = if show { 1 } else { 0 }; // SW_SHOWNORMAL / SW_HIDE
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let e = unsafe { GetLastError() };
        return Err(if e == ERROR_CANCELLED {
            "The installer needs administrator permission and it was declined. Retry to ask again.".into()
        } else {
            format!("Couldn't start the installer (Windows error {e}).")
        });
    }
    if info.hProcess.is_null() {
        return Err("The installer started, but Hilt can't follow it. Use Choose game .exe when it finishes.".into());
    }
    let mut code = 0u32;
    unsafe {
        while WaitForSingleObject(info.hProcess, 3000) == WAIT_TIMEOUT {
            tick();
        }
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
    }
    Ok(code)
}
#[cfg(not(windows))]
fn run_installer(_: &Path, _: &str, _: &Path, _: bool, _: impl FnMut()) -> Result<u32> {
    Err("Installing needs Windows.".into())
}

fn game_executable(root: &Path) -> Result<Option<PathBuf>> {
    let files = walk_files(root)?;
    if let Some(exe) = gog_launch(&files) { return Ok(Some(exe)); }
    let mut dirs: Vec<_> = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        .filter_map(|p| p.parent())
        .filter(|dir| {
            !dir.strip_prefix(root).unwrap_or(dir).components().any(|c| {
                let name = c.as_os_str().to_string_lossy().to_lowercase();
                [
                    "redist",
                    "support",
                    "prereq",
                    "directx",
                    "crashreport",
                    "installer",
                ]
                .iter()
                .any(|s| name.contains(s))
            })
        })
        .collect();
    dirs.sort_by_key(|dir| (dir.components().count(), *dir));
    dirs.dedup();
    let mut candidates = Vec::new();
    for dir in dirs {
        let engine = detect::engine_of(dir);
        if let Some(exe) = detect::main_exe(dir, engine)
            && !is_setup(&exe) && files.contains(&exe)
        {
            if engine != detect::Engine::Unknown {
                return Ok(Some(exe));
            }
            candidates.push(exe);
        }
    }
    Ok((candidates.len() == 1).then(|| candidates.remove(0)))
}

fn run(st: &Downloads, library: &AppState, job: &Job) -> Result<Option<String>> {
    if job.packages.is_empty() {
        return run_package(st, library, job);
    }
    let scores = if job.scores.is_empty() {
        download_speed::rank(&job.packages)
    } else {
        job.scores.clone()
    };
    let mut order = scores.clone();
    // Keep a partially transferred package on resume. Its byte offsets belong to that edition.
    if let Some(i) = job.selected {
        order.sort_by_key(|s| s.package != i);
    }
    let mut failures = Vec::new();
    for score in order {
        let mut active = job.clone();
        active.selected = Some(score.package);
        active.files = job.packages[score.package].files.clone();
        if job.selected != active.selected {
            active.received = 0;
        }
        let urls = &mut active.files[0].urls;
        if score.mirror < urls.len() {
            urls.swap(0, score.mirror);
        }
        st.edit(&job.id, |j| {
            if j.stage == Stage::Pausing {
                return Err("Paused".into());
            }
            j.files = active.files.clone();
            j.received = active.received;
            j.revisions.truncate(active.received);
            j.selected = active.selected;
            j.scores = scores.clone();
            Ok(())
        })?;
        match run_package(st, library, &active) {
            Err(e) if e.starts_with("Download failed.") => {
                failures.push(format!("{}: {e}", score.source))
            }
            result => return result,
        }
    }
    Err(failures.join("\n"))
}

fn run_package(st: &Downloads, library: &AppState, job: &Job) -> Result<Option<String>> {
    let cache = st.root.join("tools");
    let incoming = match job.selected {
        Some(i) if job.packages.len() > 1 => {
            job.folder.join("Files").join(format!("source-{}", i + 1))
        }
        _ => job.folder.join("Files"),
    };
    fs::create_dir_all(&incoming).map_err(err)?;
    let direct = job.files.iter().all(|f| f.urls.first().is_some_and(|u| web_url(u)) && !f.name.to_ascii_lowercase().ends_with(".torrent"));
    if let Some(archive) = &job.extracting_archive {
        if !archive.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return Err("Invalid extraction checkpoint.".into());
        }
        return finish_progressive(st, library, job, &incoming, &incoming.join(archive), &cache);
    }
    if direct {
        ddl::download(st, job, &incoming)?;
    } else if job.received < job.files.len() {
        let _ = st.edit(&job.id, |j| {
            j.detail = "Getting ready…".into();
            Ok(())
        });
        let aria = ARIA.install(&cache)?;
        let _ = st.edit(&job.id, |j| {
            j.detail.clear();
            Ok(())
        });
        for (i, file) in job.files.iter().enumerate().skip(job.received) {
            st.phase(&job.id, Stage::Downloading)?;
            let file = &unlock(file)?;
            let mut space_error = None;
            let result = transfer::fetch(
                &aria,
                &st.root.join("servers.txt"),
                &incoming,
                file,
                |p| {
                    if let Ok(free) = free_bytes(&incoming)
                        && p.total.saturating_sub(p.done) > free
                    {
                        space_error = Some(format!(
                            "Free more space on the destination drive. {} MiB available, {} MiB remaining.",
                            free / 1048576,
                            (p.total - p.done) / 1048576
                        ));
                        return false;
                    }
                    let mut jobs = st.jobs.lock().unwrap();
                    let j = jobs.iter_mut().find(|j| j.id == job.id).unwrap();
                    j.progress = p;
                    j.stage != Stage::Pausing
                },
            );
            if let Some(e) = space_error {
                return Err(e);
            }
            result?;
            let stamp = if web_url(&file.urls[0]) {
                revision(&file.urls[0], file.referer.as_deref()).ok()
            } else {
                None
            };
            st.edit(&job.id, |j| {
                j.received = i + 1;
                j.revisions.resize(i + 1, None);
                j.revisions[i] = stamp;
                Ok(())
            })?;
        }
    }
    let paths = if direct { job.files.iter().map(|f| incoming.join(&f.name)).collect() } else { walk_files(&incoming)? };
    let mut archives: Vec<_> = paths
        .into_iter()
        .filter(|p| is_archive(p))
        .collect();
    archives.sort();
    let game = job.folder.join("Game");
    let root = if archives.is_empty() {
        &incoming
    } else {
        st.phase(&job.id, Stage::Extracting)?;
        if !game.exists() {
            // Gate: every volume must exist on disk, be non-zero, and match its receipt size,
            // before we hand the set to HatchZip. Part N (1-based) is in job.files[N-1].
            // The receipt for file i sits at .part-{i+1}.done and records the expected size.
            let files_dir = &incoming;
            let bad_indices: Vec<usize> = archives
                .iter()
                .enumerate()
                .filter_map(|(seq, vol_path)| {
                    // Find which job.files entry corresponds to this volume by name.
                    let vol_name = vol_path.file_name().unwrap_or_default().to_string_lossy();
                    let (file_idx, _file) = job.files.iter().enumerate()
                        .find(|(_, f)| f.name.eq_ignore_ascii_case(&*vol_name))
                        .or_else(|| {
                            // Also accept part01.rar == part1.rar equivalence by position.
                            job.files.get(seq).map(|f| (seq, f))
                        })?;
                    let receipt_path = files_dir.join(format!(".part-{}.done", file_idx + 1));
                    let expected: Option<u64> = fs::read(&receipt_path).ok()
                        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                        .and_then(|v| v["size"].as_u64());
                    let actual = fs::metadata(vol_path).ok().map(|m| m.len()).unwrap_or(0);
                    if actual == 0 || expected.is_some_and(|e| e != actual) {
                        Some(file_idx + 1)
                    } else {
                        None
                    }
                })
                .collect();
            if !bad_indices.is_empty() {
                let list: Vec<String> = bad_indices.iter().map(|n| n.to_string()).collect();
                return Err(format!("PartsIncomplete: volumes {} are missing or the wrong size. Retry to re-download them.", list.join(", ")));
            }
            let staging = job.folder.join("Unpacking");
            let hatch = HATCH.install(&cache)?;
            // Keep legacy extractions in their original mode. HatchZip resumes with
            // the same output directory and journal, including after a Hilt restart.
            if let [archive] = archives.as_slice()
                && archive.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("7z"))
                && !staging.try_exists().map_err(err)?
                && !archive.with_added_extension("hatchzip").try_exists().map_err(err)?
            {
                let relative = archive.strip_prefix(&incoming).map_err(err)?.to_owned();
                st.edit(&job.id, |j| {
                    j.extracting_archive = Some(relative);
                    Ok(())
                })?;
                return finish_progressive(st, library, job, &incoming, archive, &cache);
            }
            let (total, exact) = expected_size(&archives, &incoming, 2.0);
            let (code, stderr) = run_watched(
                st,
                &job.id,
                Command::new(hatch)
                    .args(["extract", "--keep-archive", "--quiet", "--output"])
                    .arg(&staging)
                    .args(&archives),
                &staging,
                total,
                exact,
            )?;
            if code != Some(0) {
                return Err(unpack_error(code, &stderr));
            }
            fs::rename(staging, &game).map_err(err)?;
        }
        &game
    };
    finish_install(st, library, job, &incoming, root, &cache)
}

fn finish_progressive(st: &Downloads, library: &AppState, job: &Job, incoming: &Path, archive: &Path, cache: &Path) -> Result<Option<String>> {
    let staging = job.folder.join("Unpacking");
    let game = job.folder.join("Game");
    st.phase(&job.id, Stage::Extracting)?;
    if !game.try_exists().map_err(err)? {
        if archive.try_exists().map_err(err)? || archive.with_added_extension("hatchzip").try_exists().map_err(err)? {
            let hatch = HATCH.install(cache)?;
            st.edit(&job.id, |j| {
                j.detail = "Extracting and freeing archive space...".into();
                Ok(())
            })?;
            let (total, exact) = expected_size(std::slice::from_ref(&archive.to_owned()), incoming, 2.0);
            let (code, stderr) = run_watched(
                st,
                &job.id,
                Command::new(hatch).args(["extract", "--yes", "--verify-first", "--quiet", "--output"]).arg(&staging).arg(archive),
                &staging,
                total,
                exact,
            )?;
            if code != Some(0) {
                return Err(unpack_error(code, &stderr));
            }
        }
        // HatchZip removes the archive after completion. A restart can land
        // between that removal and this same-volume publication of the game.
        fs::rename(&staging, &game).map_err(err)?;
    }
    finish_install(st, library, job, incoming, &game, cache)
}

fn finish_install(st: &Downloads, library: &AppState, job: &Job, incoming: &Path, root: &Path, cache: &Path) -> Result<Option<String>> {
    if root == job.folder.join("Game") {
        place_extras(&job.files, incoming, root)?;
    }
    let exe = installed_exe(st, job, root, cache)?;
    st.phase(&job.id, Stage::Importing)?;
    exe
        .map(|exe| register_game(library, exe, Some(game_title(&job.name)), false))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn shown_total_never_hits_100_on_a_guess() {
        assert_eq!(shown_total(50, 100, false), 100);
        assert_eq!(shown_total(50, 100, true), 100);
        assert_eq!(shown_total(150, 100, true), 150);
        let t = shown_total(150, 100, false);
        assert!(t > 150 && 150 * 100 / t <= 97);
        let t = shown_total(97, 100, false);
        assert!(97 * 100 / t <= 97 && t > 97);
    }

    #[test]
    fn expected_size_is_exact_for_one_zip() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("x.bin", o).unwrap();
        z.write_all(&[0u8; 1000]).unwrap();
        z.start_file("y.bin", o).unwrap();
        z.write_all(&[0u8; 24]).unwrap();
        z.finish().unwrap();
        assert_eq!(expected_size(&[path.clone()], dir.path(), 2.0), (1024, true));
        let (guess, exact) = expected_size(&[], dir.path(), 2.0);
        assert!(!exact && guess > 0);
        assert_eq!(tree_bytes(&dir.path().join("missing")), 0);
    }

    #[test]
    fn download_paths_and_volumes() {
        for name in [
            "../bad.zip",
            "a:b",
            "nul.zip",
            "AUX",
            "file.aria2",
            "COM1.txt",
            "foo.",
        ] {
            assert!(!valid_name(name));
        }
        assert!(valid_name("Game Pack.part01.rar"));
        assert!(is_archive(Path::new("Game.part01.rar")));
        assert!(!is_archive(Path::new("Game.part02.rar")));
        assert!(is_archive(Path::new("Game.7z.001")));
        assert!(!is_archive(Path::new("Game.7z.002")));
    }

    #[test]
    fn gog_install_uses_primary_game_and_rejects_setup_as_launcher() {
        let root = tempfile::tempdir().unwrap();
        let setup = root.path().join("setup_limbo_3.0.exe");
        fs::write(&setup, b"fixture").unwrap();
        assert_eq!(source_installer(root.path()).unwrap(), Some(setup));
        assert!(game_executable(root.path()).unwrap().is_none());
        let game = root.path().join("LIMBO.exe");
        fs::write(&game, b"fixture").unwrap();
        fs::write(root.path().join("Settings.exe"), b"fixture").unwrap();
        fs::write(root.path().join("goggame-1.info"), br#"{"playTasks":[{"type":"FileTask","path":"Settings.exe"},{"type":"FileTask","isPrimary":true,"path":"LIMBO.exe"}]}"#).unwrap();
        assert_eq!(game_executable(root.path()).unwrap(), Some(game));
    }

    #[test]
    #[ignore = "set HILT_INNO_FIXTURE to an Inno installer containing Game.exe"]
    fn offline_installer_to_library() {
        let root = tempfile::tempdir().unwrap();
        let st = Downloads::load(root.path().join("downloads")).unwrap();
        let library = AppState::load(root.path().join("library")).unwrap();
        let file = DownloadFile { name: "setup_fixture.exe".into(), urls: vec!["https://example.test/setup.exe".into()], referer: None };
        enqueue(&st, "Offline fixture", vec![], vec![file], root.path().to_owned(), Engine::Hilt, true).unwrap();
        let mut job = st.jobs.lock().unwrap()[0].clone();
        job.received = 1;
        let incoming = job.folder.join("Files");
        fs::create_dir_all(&incoming).unwrap();
        fs::copy(std::env::var_os("HILT_INNO_FIXTURE").unwrap(), incoming.join("setup_fixture.exe")).unwrap();
        let id = run(&st, &library, &job).unwrap().unwrap();
        let exe = library.game(&id).unwrap().exe;
        assert!(exe.starts_with(job.folder.join("Installed")));
        assert_eq!(exe.file_name().unwrap(), "Game.exe");
        assert_eq!(run(&st, &library, &job).unwrap(), Some(id));
        assert_eq!(library.games().len(), 1);
    }

    #[test]
    fn cleanup_keeps_the_game_and_drops_download_scratch() {
        let root = tempfile::tempdir().unwrap();
        let f = root.path();
        for d in ["Files", "Game/redist", "Installed/bin", "Unpacking", ".tmpAbc", "Saves"] { fs::create_dir_all(f.join(d)).unwrap(); }
        fs::write(f.join("Files/game.part1.rar"), vec![0u8; 2 << 20]).unwrap();
        fs::write(f.join("Game/setup.exe"), b"x").unwrap();
        fs::write(f.join("Installed/bin/Game.exe"), b"x").unwrap();
        fs::write(f.join("Installed/x.aria2"), b"x").unwrap();
        fs::write(f.join("Saves/slot1"), b"x").unwrap();
        let freed = clean_job(f, &f.join("Installed/bin/Game.exe"));
        assert!(freed >= 2 << 20);
        assert_eq!(freed_note(freed), "Freed 2 MB of download files.");
        assert!(f.join("Installed/bin/Game.exe").exists() && f.join("Saves/slot1").exists());
        for gone in ["Files", "Game", "Unpacking", ".tmpAbc", "Installed/x.aria2"] { assert!(!f.join(gone).exists(), "{gone}"); }

        // Portable game straight from Files: Files stays, only its bookkeeping goes.
        let root = tempfile::tempdir().unwrap();
        let f = root.path();
        fs::create_dir_all(f.join("Files/Game")).unwrap();
        fs::write(f.join("Files/Game/Game.exe"), b"x").unwrap();
        fs::write(f.join("Files/.part-1.done"), b"{}").unwrap();
        clean_job(f, &f.join("Files/Game/Game.exe"));
        assert!(f.join("Files/Game/Game.exe").exists() && !f.join("Files/.part-1.done").exists());
    }

    #[test]
    fn repack_extras_go_next_to_setup() {
        let root = tempfile::tempdir().unwrap();
        let (incoming, game) = (root.path().join("Files"), root.path().join("Game"));
        fs::create_dir_all(game.join("Repack")).unwrap();
        fs::create_dir_all(&incoming).unwrap();
        fs::write(game.join("Repack/setup.exe"), b"x").unwrap();
        fs::write(incoming.join("fg-selective-english.bin"), b"bin").unwrap();
        fs::write(incoming.join("Game.part1.rar"), b"rar").unwrap();
        let f = |n: &str| DownloadFile { name: n.into(), urls: vec![], referer: None };
        place_extras(&[f("Game.part1.rar"), f("fg-selective-english.bin"), f("fg-missing.bin")], &incoming, &game).unwrap();
        assert_eq!(fs::read(game.join("Repack/fg-selective-english.bin")).unwrap(), b"bin");
        assert!(incoming.join("fg-selective-english.bin").is_file());
        assert!(!game.join("Repack/Game.part1.rar").exists());
    }

    #[test]
    fn installer_kinds() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("setup.exe");
        fs::write(&p, b"MZ....Inno Setup Setup Data (6.2.0)....").unwrap();
        assert_eq!(setup_kind(&p), Some(SetupKind::Inno));
        fs::write(&p, b"MZ....Nullsoft Install System v3.08").unwrap();
        assert_eq!(setup_kind(&p), Some(SetupKind::Nsis));
        fs::write(&p, b"MZ....").unwrap();
        assert_eq!(setup_kind(&p), None);
    }

    #[test]
    fn setup_only_needs_installed_exe() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("setup.exe"), b"fixture").unwrap();
        let redist = root.path().join("_CommonRedist");
        fs::create_dir(&redist).unwrap();
        fs::write(redist.join("helper.exe"), b"fixture").unwrap();
        assert_eq!(game_executable(root.path()).unwrap(), None);
    }

    #[test]
    #[ignore = "uses the pinned HatchZip release"]
    fn progressive_zip_resumes_after_archive_removal() {
        use zip::{ZipWriter, write::SimpleFileOptions};
        let root = tempfile::tempdir().unwrap();
        let queue = root.path().join("downloads");
        let st = Downloads::load(queue.clone()).unwrap();
        // A previously downloaded tool can seed this isolated fixture on offline machines.
        // Tool::install still validates its executable hash before use.
        if let Some(tools) = std::env::var_os("HILT_TEST_DOWNLOAD_TOOLS") {
            let tools = PathBuf::from(tools);
            for entry in fs::read_dir(tools).unwrap() {
                let entry = entry.unwrap();
                let executable = entry.path().join("hatchzip.exe");
                if executable.is_file() {
                    let dir = queue.join("tools").join(entry.file_name());
                    fs::create_dir_all(&dir).unwrap();
                    fs::copy(executable, dir.join("hatchzip.exe")).unwrap();
                }
            }
        }
        let library = AppState::load(root.path().join("library")).unwrap();
        let file = DownloadFile {
            name: "fixture.zip".into(), urls: vec!["https://example.invalid/fixture.zip".into()], referer: None,
        };
        enqueue(&st, "Fixture", vec![], vec![file.clone()], root.path().to_owned(), Engine::Hilt, false).unwrap();
        let job = st.jobs.lock().unwrap()[0].clone();
        let incoming = job.folder.join("Files");
        fs::create_dir(&incoming).unwrap();
        let archive = incoming.join(&file.name);
        let mut zip = ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("Portable/Game.exe", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"portable fixture").unwrap();
        drop(zip.finish().unwrap());
        let receipt = serde_json::json!({
            "name": file.name, "size": archive.metadata().unwrap().len(),
            "source": file.urls, "direct": file.urls[0]
        });
        fs::write(incoming.join(".part-1.done"), receipt.to_string()).unwrap();
        run(&st, &library, &job).unwrap().unwrap();
        assert!(!archive.exists());
        let game = job.folder.join("Game");
        assert_eq!(fs::read(game.join("Portable/Game.exe")).unwrap(), b"portable fixture");
        // Simulate stopping after HatchZip removed the archive, before Hilt published Game.
        fs::rename(&game, job.folder.join("Unpacking")).unwrap();
        drop(st);
        let st = Downloads::load(queue).unwrap();
        let resumed = st.jobs.lock().unwrap()[0].clone();
        assert_eq!(resumed.extracting_archive.as_deref(), Some(Path::new("fixture.zip")));
        run(&st, &library, &resumed).unwrap().unwrap();
        assert_eq!(fs::read(game.join("Portable/Game.exe")).unwrap(), b"portable fixture");
    }

    #[test]
    #[ignore = "downloads the pinned Windows helpers from their GitHub releases"]
    fn transfer_extract_and_register() {
        use zip::{ZipWriter, write::SimpleFileOptions};
        let root = tempfile::tempdir().unwrap();
        let mut z = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("Portable/Game.exe", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"non-executable test fixture").unwrap();
        let bytes = z.finish().unwrap().into_inner();
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/game.zip", server.local_addr().unwrap());
        let serving = thread::spawn(move || {
            for _ in 0..4 {
            let (mut stream, _) = server.accept().unwrap();
            let mut headers = BufReader::new(&stream);
            loop {
                let mut line = String::new();
                headers.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            let _ = stream.write_all(&bytes);
            }
        });
        let st = Downloads::load(root.path().join("downloads")).unwrap();
        let library = AppState::load(root.path().join("library")).unwrap();
        let job = Job {
            id: "test".into(),
            name: "Portable fixture".into(),
            folder: root.path().join("installed"),
            files: vec![DownloadFile {
                name: "Game.zip".into(),
                urls: vec![url],
                referer: None,
            }],
            stage: Stage::Preparing,
            moving_to:None,
            relocating: false,
            extracting_archive: None,
            packages: Vec::new(),
            scores: Vec::new(),
            selected: None,
            received: 0,
            revisions: Vec::new(),
            detail: String::new(),
            game: None,
            engine: Engine::Hilt,
            idm_sent: false,
            silent: false,
            progress: Progress::default(),
        };
        st.jobs.lock().unwrap().push(job.clone());
        let id = run(&st, &library, &job).unwrap().unwrap();
        serving.join().unwrap();
        let profile = &library.games()[0];
        assert_eq!(profile.id, id);
        assert_eq!(
            fs::read(&profile.exe).unwrap(),
            b"non-executable test fixture"
        );
        assert_eq!(profile.exe, job.folder.join("Game/Portable/Game.exe"));
        let recovered = Downloads::load(st.root.clone()).unwrap();
        assert!(recovered.jobs.lock().unwrap()[0].stage == Stage::Paused);
    }
}

/// File-host page links (Pixeldrain, MediaFire) become direct links right before a transfer,
/// because their direct links expire.
fn unlock(file: &DownloadFile) -> Result<DownloadFile> {
    let mut out = file.clone();
    let mut urls = Vec::new();
    let mut last = None;
    for u in &file.urls {
        match hosters::resolve(u) {
            Ok((direct, referer)) => {
                if out.referer.is_none() {
                    out.referer = referer;
                }
                urls.push(direct);
            }
            Err(e) => last = Some(e),
        }
    }
    if urls.is_empty() {
        return Err(format!("Download failed. {}", last.unwrap_or_default()));
    }
    out.urls = urls;
    Ok(out)
}

#[tauri::command]
pub fn idm_available() -> bool {
    idm_exe().is_some()
}

/// Whether IDM's download list holds this URL.
#[cfg(windows)]
fn idm_has(url: &str) -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\DownloadManager") else { return false };
    root.enum_keys().flatten().filter(|k| k.chars().all(|c| c.is_ascii_digit())).any(|k| {
        root.open_subkey(&k).ok().and_then(|s| s.get_value::<String, _>("Url0").ok()).is_some_and(|u| u == url)
    })
}
#[cfg(not(windows))]
fn idm_has(_: &str) -> bool {
    false
}

/// IDMan.exe, wherever IDM was installed.
pub fn idm_exe() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\DownloadManager")
            && let Ok(p) = k.get_value::<String, _>("ExePath")
            && let Some(d) = Path::new(&p).parent()
        {
            dirs.insert(0, d.to_path_buf());
        }
    }
    dirs.into_iter()
        .map(|d| if d.ends_with("Internet Download Manager") { d.join("IDMan.exe") } else { d.join("Internet Download Manager").join("IDMan.exe") })
        .find(|p| p.is_file())
}

#[cfg(test)]
mod title_tests {
    #[test]
    fn release_labels_come_off() {
        assert_eq!(super::game_title("Hollow Knight: Silksong – v1.0.28324"), "Hollow Knight: Silksong");
        assert_eq!(super::game_title("Stardew Valley Free Download (v1.6.15)"), "Stardew Valley");
        assert_eq!(super::game_title("Far Cry 3 [FitGirl Repack]"), "Far Cry 3");
        assert_eq!(super::game_title("Portal 2"), "Portal 2");
    }
}
