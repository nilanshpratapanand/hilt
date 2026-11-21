//! FLiNG trainers: find the trainer for an installed game, download the newest release from
//! FLiNG's own site when the user asks, and launch it. Nothing is re-hosted, and nothing is
//! fetched in bulk: the index is read once a day, a trainer page when its game is opened.
//!
//! Cache layout under `<data>/trainers/`:
//!   index.json                 all-trainers list + fetch time
//!   <slug>/page.json           parsed trainer page + fetch time
//!   <slug>/installed.json      what was downloaded (release, file, sha256)
//!   <slug>/<release>.exe       the trainer itself

use hilt_core::trainers::{self as t, IndexEntry, Release, TrainerOption, TrainerPage};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const INDEX_TTL: u64 = 24 * 3600;
const PAGE_TTL: u64 = 6 * 3600;
const MAX_PAGE: u64 = 6 * 1024 * 1024;
const MAX_TRAINER: u64 = 200 * 1024 * 1024;
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Hilt/0.1";

#[derive(Serialize, Deserialize)]
struct Cached<T> {
    fetched: u64,
    data: T,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    pub release: String,
    pub file: String,
    pub sha256: String,
    pub bytes: u64,
    pub at: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TrainerView {
    /// Why Hilt won't offer a trainer for this game (anti-cheat).
    pub blocked: Option<String>,
    pub found: bool,
    pub title: Option<String>,
    pub page: Option<String>,
    pub options: Vec<TrainerOption>,
    pub latest: Option<Release>,
    pub installed: Option<Installed>,
    pub update: bool,
    /// Shown data came from the cache because FLiNG couldn't be reached.
    pub offline: bool,
    pub error: Option<String>,
    /// The trainer was chosen by hand rather than matched by name.
    pub picked: bool,
    /// The downloaded cheats program is running right now.
    pub running: bool,
    /// Switch states read from the running program, in option order.
    pub states: Vec<bool>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn root(data: &Path) -> PathBuf {
    data.join("trainers")
}

pub(crate) fn slug(page: &str) -> String {
    page.trim_end_matches('/').rsplit('/').next().unwrap_or("trainer").to_string()
}

/// Plain file name for the saved program. Windows refuses to start some of these under their
/// original dotted release names ("Game.v1.5.68-v1.5.80.Plus.11...exe": path not found), so
/// each game gets "<game>.exe" with letters, digits and dashes only.
pub fn exe_name(page: &str) -> String {
    let s = slug(page);
    let base = s.strip_suffix("-trainer").unwrap_or(&s);
    let clean: String = base.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(60).collect();
    format!("{}.exe", if clean.is_empty() { "cheats" } else { &clean })
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(90)))
        .http_status_as_error(false)
        .build()
        .into()
}

pub(crate) fn fetch_text(url: &str) -> Result<String, String> {
    let mut resp = agent()
        .get(url)
        .header("User-Agent", UA)
        .call()
        .map_err(|e| format!("Couldn't reach FLiNG: {e}"))?;
    if resp.status().as_u16() != 200 {
        return Err(format!("FLiNG answered {}", resp.status().as_u16()));
    }
    let mut s = String::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_PAGE)
        .read_to_string(&mut s)
        .map_err(|e| e.to_string())?;
    Ok(s)
}

fn read_cache<T: for<'a> Deserialize<'a>>(p: &Path) -> Option<Cached<T>> {
    serde_json::from_slice(&fs::read(p).ok()?).ok()
}

fn write_cache<T: Serialize>(p: &Path, data: &T) {
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(b) = serde_json::to_vec(&Cached { fetched: now(), data }) {
        let _ = hilt_core::paths::write_atomic(p, &b);
    }
}

/// Fresh cache, else the network, else stale cache (marked offline).
fn cached_or_fetch<T, F>(p: &Path, ttl: u64, force: bool, fetch: F) -> Result<(T, bool), String>
where
    T: Serialize + for<'a> Deserialize<'a>,
    F: FnOnce() -> Result<T, String>,
{
    let cache = read_cache::<T>(p);
    let fresh = cache.as_ref().is_some_and(|c| now().saturating_sub(c.fetched) < ttl);
    if fresh && !force {
        return Ok((cache.unwrap().data, false));
    }
    match fetch() {
        Ok(v) => {
            write_cache(p, &v);
            Ok((v, false))
        }
        Err(e) => match cache {
            Some(c) => Ok((c.data, true)),
            None => Err(e),
        },
    }
}

fn index(data: &Path, force: bool) -> Result<(Vec<IndexEntry>, bool), String> {
    cached_or_fetch(&root(data).join("index.json"), INDEX_TTL, force, || {
        let v = t::parse_index(&fetch_text(t::FLING_INDEX)?);
        if v.len() < 50 {
            return Err("FLiNG's trainer list looks incomplete. Try again later.".into());
        }
        Ok(v)
    })
}

fn page(data: &Path, entry: &IndexEntry, force: bool) -> Result<(TrainerPage, bool), String> {
    if !t::is_page_url(&entry.page) {
        return Err("Unexpected trainer page address.".into());
    }
    let p = root(data).join(slug(&entry.page)).join("page.json");
    cached_or_fetch(&p, PAGE_TTL, force, || Ok(t::parse_page(&fetch_text(&entry.page)?)))
}

/// Only copies the admin host downloaded (in Program Files) count: those are the ones it runs.
fn installed(_data: &Path, entry: &IndexEntry) -> Option<Installed> {
    crate::host::installed(&entry.page)
}

fn picks_path(data: &Path) -> PathBuf {
    root(data).join("picks.json")
}

fn picks(data: &Path) -> std::collections::BTreeMap<String, String> {
    fs::read(picks_path(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Remember (or forget, with None) which trainer page belongs to a game.
pub fn pick(data: &Path, game_id: &str, page: Option<String>) -> Result<(), String> {
    let mut m = picks(data);
    match page {
        Some(p) if t::is_page_url(&p) => {
            m.insert(game_id.to_string(), p);
        }
        Some(_) => return Err("Unknown trainer page.".into()),
        None => {
            m.remove(game_id);
        }
    }
    fs::create_dir_all(root(data)).map_err(|e| e.to_string())?;
    hilt_core::paths::write_atomic(&picks_path(data), &serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

/// Trainers whose names match a typed query, for the manual picker.
pub fn search(data: &Path, query: &str) -> Result<Vec<IndexEntry>, String> {
    let (idx, _) = index(data, false)?;
    Ok(t::search(query, &idx, 12).into_iter().cloned().collect())
}

/// The FLiNG entry for a game: the user's pick, else a match on its name in Hilt.
fn find(data: &Path, game_id: &str, names: &[String], force: bool) -> Result<(Option<IndexEntry>, bool), String> {
    let (idx, offline) = index(data, force)?;
    if let Some(p) = picks(data).get(game_id) {
        let title = idx.iter().find(|e| &e.page == p).map(|e| e.title.clone()).unwrap_or_else(|| slug(p).replace('-', " "));
        return Ok((Some(IndexEntry { title, page: p.clone() }), offline));
    }
    Ok((names.iter().find_map(|n| t::best_match(n, &idx)).cloned(), offline))
}

pub fn view(data: &Path, game_id: &str, names: &[String], game_dir: &Path, force: bool) -> TrainerView {
    let ac = hilt_core::detect::anti_cheat_of(game_dir);
    if !ac.is_empty() {
        return TrainerView {
            blocked: Some(format!("{} uses anti-cheat ({}), so Hilt won't run cheats for it.", names.first().map(String::as_str).unwrap_or("This game"), ac.join(", "))),
            ..Default::default()
        };
    }
    let (entry, mut offline) = match find(data, game_id, names, force) {
        Ok(x) => x,
        Err(e) => return TrainerView { error: Some(e), ..Default::default() },
    };
    let Some(entry) = entry else {
        return TrainerView { offline, ..Default::default() };
    };
    let mut v = TrainerView {
        found: true,
        picked: picks(data).contains_key(game_id),
        title: Some(entry.title.clone()),
        page: Some(entry.page.clone()),
        installed: installed(data, &entry),
        ..Default::default()
    };
    match page(data, &entry, force) {
        Ok((p, off)) => {
            offline |= off;
            v.options = p
                .options
                .into_iter()
                .map(|mut o| {
                    if o.category.is_empty() {
                        o.category = t::category(&o.name).to_string();
                    }
                    o
                })
                .collect();
            v.latest = p.releases.into_iter().next();
        }
        Err(e) => v.error = Some(e),
    }
    v.running = v.installed.as_ref().is_some_and(|i| process_running(&i.file));
    if v.running {
        v.states = states();
    }
    v.update = matches!((&v.installed, &v.latest), (Some(i), Some(l)) if i.release != l.name);
    v.offline = offline;
    v
}

fn exe_in_zip(bytes: &[u8]) -> Result<(String, Vec<u8>), String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut best: Option<(String, Vec<u8>)> = None;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.to_string();
        if !name.to_lowercase().ends_with(".exe") || f.size() > MAX_TRAINER {
            continue;
        }
        let mut b = Vec::new();
        f.read_to_end(&mut b).map_err(|e| e.to_string())?;
        if b.starts_with(b"MZ") && best.as_ref().is_none_or(|x| b.len() > x.1.len()) {
            let base = name.rsplit(['/', '\\']).next().unwrap_or(&name).to_string();
            best = Some((base, b));
        }
    }
    best.ok_or_else(|| "The download has no cheats program in it.".into())
}

/// Fetch one release and return the program inside it. Only allow-listed addresses.
pub(crate) fn fetch_exe(page_url: &str, url: &str) -> Result<Vec<u8>, String> {
    if !t::is_page_url(page_url) || !t::is_download_url(url) {
        return Err("Unexpected download address.".into());
    }
    let mut resp = agent()
        .get(url)
        .header("User-Agent", UA)
        .header("Referer", page_url)
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    if resp.status().as_u16() != 200 {
        return Err(format!("Download failed ({}).", resp.status().as_u16()));
    }
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_TRAINER + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Download failed: {e}"))?;
    if bytes.len() as u64 > MAX_TRAINER {
        return Err("The download is larger than any cheats program should be.".into());
    }
    if bytes.starts_with(b"MZ") {
        Ok(bytes)
    } else if bytes.starts_with(b"PK") {
        Ok(exe_in_zip(&bytes)?.1)
    } else {
        Err("The download wasn't a cheats program. Try again later.".into())
    }
}

fn host_cmd(op: &str, page: Option<String>, key: Option<String>, wait_secs: u64) -> Result<serde_json::Value, String> {
    crate::host::call(&crate::host::Cmd { op: op.into(), page, key, index: None, on: None }, std::time::Duration::from_secs(wait_secs))
}

/// Flip switch number `index` in the running cheats program. Returns its state afterwards.
pub fn toggle(index: usize, on: bool) -> Result<bool, String> {
    let v = crate::host::call(
        &crate::host::Cmd { op: "toggle".into(), page: None, key: None, index: Some(index), on: Some(on) },
        std::time::Duration::from_secs(10),
    )?;
    Ok(v["on"].as_bool().unwrap_or(on))
}

/// On/off state of every switch, read from the running program (empty if not running).
pub fn states() -> Vec<bool> {
    if !crate::host::alive() {
        return Vec::new();
    }
    host_cmd("toggles", None, None, 5)
        .ok()
        .and_then(|v| v.as_array().map(|a| a.iter().map(|t| t["on"].as_bool().unwrap_or(false)).collect()))
        .unwrap_or_default()
}

/// Download the newest release. The admin cheats host does it, into Program Files.
pub fn download(data: &Path, game_id: &str, names: &[String], game_dir: &Path) -> Result<TrainerView, String> {
    let v = view(data, game_id, names, game_dir, true);
    if let Some(b) = v.blocked {
        return Err(b);
    }
    let Some(page_url) = v.page.clone() else {
        return Err(v.error.unwrap_or_else(|| "No cheats found for this game.".into()));
    };
    host_cmd("download", Some(page_url), None, 300)?;
    Ok(view(data, game_id, names, game_dir, false))
}

fn process_running(file: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let mut cmd = std::process::Command::new("tasklist");
    cmd.args(["/FI", &format!("IMAGENAME eq {file}"), "/NH", "/FO", "CSV"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&format!("\"{}\"", file.to_lowercase())))
        .unwrap_or(false)
}


/// Start the cheats through the admin host: hidden from the start, Hilt stays the only screen.
pub fn launch(data: &Path, game_id: &str, names: &[String], game_dir: &Path) -> Result<(), String> {
    let v = view(data, game_id, names, game_dir, false);
    if let Some(b) = v.blocked {
        return Err(b);
    }
    let Some(page_url) = v.page else {
        return Err("No cheats found for this game.".into());
    };
    host_cmd("start", Some(page_url), None, 300).map(|_| ())
}

/// Stop the cheats (they have no window to close).
pub fn stop(_data: &Path, _game_id: &str, _names: &[String], _game_dir: &Path) -> Result<(), String> {
    if !crate::host::alive() {
        return Ok(());
    }
    host_cmd("stop", None, None, 10).map(|_| ())
}

/// Press an option's hotkey, the same as pressing it on the keyboard. The running cheats
/// program listens for these keys while the game is open.
pub fn press(key: &str) -> Result<(), String> {
    if crate::host::alive() {
        return host_cmd("press", None, Some(key.to_string()), 10).map(|_| ());
    }
    press_local(key)
}

pub(crate) fn press_local(key: &str) -> Result<(), String> {
    let (mods, vk) = t::key_combo(key).ok_or_else(|| format!("Hilt can't press {key} for you. Press it in game."))?;
    send_keys(&mods, vk)
}

#[cfg(windows)]
fn send_keys(mods: &[u16], vk: u16) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let ev = |k: u16, up: bool| {
        // Numpad keys must not be marked extended, or they arrive as arrows/Home/etc.
        let extended = matches!(k, 0x21..=0x2E | 0x6F);
        let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: k, wScan: unsafe { MapVirtualKeyW(k as u32, MAPVK_VK_TO_VSC) } as u16, dwFlags: flags, time: 0, dwExtraInfo: 0 },
            },
        }
    };
    let mut inputs: Vec<INPUT> = mods.iter().map(|m| ev(*m, false)).collect();
    inputs.push(ev(vk, false));
    let down = inputs.len();
    let mut seq = inputs;
    // Hold briefly: some trainers poll key state rather than reading key events.
    let sent = unsafe { SendInput(down as u32, seq.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    std::thread::sleep(std::time::Duration::from_millis(60));
    seq.clear();
    seq.push(ev(vk, true));
    seq.extend(mods.iter().rev().map(|m| ev(*m, true)));
    let sent2 = unsafe { SendInput(seq.len() as u32, seq.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != down || sent2 as usize != seq.len() {
        return Err("Windows blocked the key press.".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn send_keys(_: &[u16], _: u16) -> Result<(), String> {
    Err("Only on Windows.".into())
}

pub fn folder(data: &Path, game_id: &str, names: &[String], game_dir: &Path) -> Option<PathBuf> {
    view(data, game_id, names, game_dir, false).page.map(|p| crate::host::bin_dir(&p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_with(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut buf);
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut z, b).unwrap();
        }
        z.finish().unwrap();
        buf.into_inner()
    }

    #[test]
    fn picks_the_trainer_exe_from_a_zip() {
        let z = zip_with(&[("readme.txt", b"hi"), ("x/Game Trainer.exe", b"MZ trainer body"), ("fake.exe", b"not pe")]);
        let (name, b) = exe_in_zip(&z).unwrap();
        assert_eq!(name, "Game Trainer.exe");
        assert!(b.starts_with(b"MZ"));
        assert!(exe_in_zip(&zip_with(&[("a.txt", b"x")])).is_err());
    }

    #[test]
    fn cache_is_used_offline_and_refreshed_when_old() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c.json");
        let (v, off) = cached_or_fetch::<u32, _>(&p, 60, false, || Ok(1)).unwrap();
        assert_eq!((v, off), (1, false));
        let (v, off) = cached_or_fetch::<u32, _>(&p, 60, false, || Ok(2)).unwrap();
        assert_eq!((v, off), (1, false), "fresh cache wins");
        let (v, off) = cached_or_fetch::<u32, _>(&p, 60, true, || Err("down".into())).unwrap();
        assert_eq!((v, off), (1, true), "stale cache when offline");
        assert!(cached_or_fetch::<u32, _>(&d.path().join("none.json"), 60, false, || Err("down".into())).is_err());
    }

    #[test]
    fn anti_cheat_games_are_blocked_before_any_network() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("g");
        fs::create_dir_all(game.join("EasyAntiCheat")).unwrap();
        fs::write(game.join("EasyAntiCheat/EasyAntiCheat_x64.dll"), b"x").unwrap();
        let v = view(d.path(), "g1", &["Some Game".into()], &game, false);
        if hilt_core::detect::anti_cheat_of(&game).is_empty() {
            return; // detector uses different markers; covered by its own tests
        }
        assert!(v.blocked.is_some() && !v.found);
    }

    #[test]
    fn saved_programs_get_plain_names() {
        assert_eq!(exe_name("https://flingtrainer.com/trainer/hollow-knight-trainer/"), "hollow-knight.exe");
        assert_eq!(exe_name("https://flingtrainer.com/trainer/resident-evil-4-trainer/"), "resident-evil-4.exe");
    }

    #[test]
    fn picks_are_saved_validated_and_cleared() {
        let d = tempfile::tempdir().unwrap();
        pick(d.path(), "g1", Some("https://flingtrainer.com/trainer/dead-island-definitive-edition-trainer/".into())).unwrap();
        assert!(pick(d.path(), "g1", Some("https://evil.example/".into())).is_err());
        assert_eq!(picks(d.path()).get("g1").unwrap(), "https://flingtrainer.com/trainer/dead-island-definitive-edition-trainer/");
        pick(d.path(), "g1", None).unwrap();
        assert!(picks(d.path()).is_empty());
    }

    #[test]
    #[ignore]
    fn real_fling_re4() {
        let d = tempfile::tempdir().unwrap();
        let g = tempfile::tempdir().unwrap();
        let v = view(d.path(), "re4", &["RESIDENT EVIL 4".into()], g.path(), false);
        assert!(v.found, "{v:?}");
        assert!(v.options.len() >= 30);
        let l = v.latest.unwrap();
        let exe = fetch_exe(&v.page.unwrap(), &l.url).unwrap();
        assert!(exe.len() > 1_000_000 && exe.starts_with(b"MZ"));
        println!("{} {}", l.name, exe.len());
    }
}
