use crate::install_status::{Revision, free_bytes, revision};
use crate::{
    app::{AppState, hidden, open_in_explorer, register_game},
    download_speed::{self, Measurement, Package},
    download_tools::{ARIA, HATCH, Result, err},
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
    enqueue(&st, name, packages, files, base, engine)
}

fn enqueue(
    st: &Downloads,
    name: &str,
    packages: Vec<Package>,
    files: Vec<DownloadFile>,
    base: PathBuf,
    engine: Engine,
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
pub fn control_download(st: State<'_, Downloads>, id: String, action: String) -> Result<()> {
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
        return Ok(());
    }
    st.edit(&id, |j| {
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
        j.game = Some(register_game(&library, exe, Some(j.name.clone()), false)?);
        j.stage = Stage::Complete;
        j.detail.clear();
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

pub fn spawn(app: AppHandle) {
    thread::spawn(move || {
        let st = app.state::<Downloads>();
        if st.owner().is_err(){return;}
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
            let saved = st.edit(&job.id, |j| {
                match result {
                    Ok(Some(game)) => {
                        j.stage = Stage::Complete;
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

fn game_executable(root: &Path) -> Result<Option<PathBuf>> {
    let files = walk_files(root)?;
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
            && files.contains(&exe)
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
    if job.received < job.files.len() && job.engine == Engine::Idm {
        idm_download(st, job, &incoming)?;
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
    let mut archives: Vec<_> = walk_files(&incoming)?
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
            let staging = job.folder.join("Unpacking");
            let hatch = HATCH.install(&cache)?;
            let out = hidden(
                Command::new(hatch)
                    .args(["extract", "--keep-archive", "--quiet", "--output"])
                    .arg(&staging)
                    .args(&archives),
            )
            .stdin(Stdio::null())
            .output()
            .map_err(err)?;
            if !out.status.success() {
                return Err(format!(
                    "HatchZip: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            fs::rename(staging, &game).map_err(err)?;
        }
        &game
    };
    st.phase(&job.id, Stage::Importing)?;
    game_executable(root)?
        .map(|exe| register_game(library, exe, Some(job.name.clone()), false))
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
    fn setup_only_needs_installed_exe() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("setup.exe"), b"fixture").unwrap();
        let redist = root.path().join("_CommonRedist");
        fs::create_dir(&redist).unwrap();
        fs::write(redist.join("helper.exe"), b"fixture").unwrap();
        assert_eq!(game_executable(root.path()).unwrap(), None);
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
            stream.write_all(&bytes).unwrap();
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
            packages: Vec::new(),
            scores: Vec::new(),
            selected: None,
            received: 0,
            revisions: Vec::new(),
            detail: String::new(),
            game: None,
            engine: Engine::Hilt,
            idm_sent: false,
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

/// Hand the files to IDM (its documented command line: /d URL /p folder /f name /n /a, then /s),
/// then wait until each file sits finished in the folder. Extraction and the library step
/// carry on in Hilt as usual.
fn idm_download(st: &Downloads, job: &Job, incoming: &Path) -> Result<()> {
    let idm = idm_exe().ok_or("Internet Download Manager isn't installed.")?;
    st.phase(&job.id, Stage::Downloading)?;
    if !job.idm_sent {
        for file in &job.files {
            let file = unlock(file)?;
            let mut cmd = Command::new(&idm);
            cmd.arg("/d").arg(&file.urls[0]).arg("/p").arg(incoming).arg("/f").arg(&file.name).args(["/n", "/a"]);
            if let Some(r) = &file.referer {
                cmd.arg("/r").arg(r);
            }
            let ok = cmd.status().map_err(|e| format!("Couldn't start IDM: {e}"))?;
            if !ok.success() {
                return Err("IDM refused the link.".into());
            }
        }
        Command::new(&idm).arg("/s").spawn().map_err(|e| format!("Couldn't start IDM: {e}"))?;
        // IDM lists every download it accepts under HKCU\Software\DownloadManager\<n> (Url0).
        // Some IDM installs ignore command-line links; don't wait forever on those.
        let wanted: Vec<String> = job.files.iter().filter_map(|f| unlock(f).ok().map(|u| u.urls[0].clone())).collect();
        let mut accepted = false;
        for _ in 0..20 {
            if wanted.iter().all(|u| idm_has(u)) {
                accepted = true;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(500));
        }
        if !accepted {
            return Err("IDM didn't accept the link (it isn't in IDM's list). Check that IDM is running and not showing a dialog, or switch \"Download with\" to Hilt.".into());
        }
        st.edit(&job.id, |j| {
            j.idm_sent = true;
            j.detail = "Downloading in Internet Download Manager.".into();
            Ok(())
        })?;
    }
    let mut last: Vec<u64> = Vec::new();
    loop {
        let sizes: Vec<u64> = job.files.iter().map(|f| fs::metadata(incoming.join(&f.name)).map(|m| m.len()).unwrap_or(0)).collect();
        let present = sizes.iter().filter(|&&n| n > 0).count();
        {
            let mut jobs = st.jobs.lock().unwrap();
            let Some(j) = jobs.iter_mut().find(|j| j.id == job.id) else { return Err("Removed".into()) };
            if j.stage == Stage::Pausing {
                return Err("Paused".into());
            }
            j.progress = Progress { done: sizes.iter().sum(), ..Default::default() };
            j.received = present.min(job.files.len().saturating_sub(1));
        }
        // IDM builds the file in its temp folder and moves it here when done; a size that
        // holds still across two checks means the move finished.
        if present == job.files.len() && sizes == last {
            break;
        }
        last = sizes;
        thread::sleep(std::time::Duration::from_secs(3));
    }
    st.edit(&job.id, |j| {
        j.received = j.files.len();
        j.detail.clear();
        Ok(())
    })
}
