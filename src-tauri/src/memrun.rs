//! Runs memory-engine cheats (games with no mod framework) from inside Hilt.
//!
//! A watcher looks for running games whose catalog engine has `runtime = "memory"`. For each
//! one it opens the process (read/write only), runs the game's Lua script every 50 ms with the
//! values from `cheats.ini`, reads the cheat hotkeys while the game window is in front, and writes
//! `cheats_status.json` like an in-game script would. When the game exits or Hilt closes, the
//! script's patches are put back.

#[cfg(windows)]
mod imp {
    use crate::app::AppState;
    use hilt_core::memory::Mem;
    use hilt_core::memscript::Runner;
    use hilt_core::process::{Process, find_pids, key_down};
    use std::collections::{BTreeMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Manager};

    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_HOME: i32 = 0x24;

    fn vk(hotkey: &str) -> Option<i32> {
        let n: i32 = hotkey.strip_prefix('F')?.parse().ok()?;
        (1..=12).contains(&n).then_some(0x6F + n)
    }

    pub fn spawn(app: AppHandle) {
        let active: Arc<Mutex<HashSet<String>>> = Arc::default();
        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(1500));
                let games = app.state::<AppState>().games();
                for g in games {
                    if active.lock().unwrap().contains(&g.id) {
                        continue;
                    }
                    let Some((cg, e)) = crate::cheats::entry(&g.dir, g.known_id.as_deref()) else { continue };
                    if !e.in_hilt() {
                        continue;
                    }
                    let mut names: Vec<String> = cg.exe.iter().filter_map(|x| Path::new(x).file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                    names.extend(g.exe.file_name().map(|n| n.to_string_lossy().into_owned()));
                    let Some(pid) = names.iter().flat_map(|n| find_pids(n)).next() else { continue };
                    active.lock().unwrap().insert(g.id.clone());
                    let active = active.clone();
                    let (dir, known) = (g.dir.clone(), g.known_id.clone());
                    let script = cg.script.clone();
                    let keys: Vec<(String, i32)> = cg.cheats.iter().filter_map(|c| Some((c.id.clone(), vk(&c.hotkey)?))).collect();
                    let id = g.id.clone();
                    thread::spawn(move || {
                        run(pid, &dir, known.as_deref(), &script, &keys);
                        active.lock().unwrap().remove(&id);
                    });
                }
            }
        });
    }

    fn write_status(path: &Option<PathBuf>, status: &hilt_core::memscript::Status) {
        if let Some(p) = path
            && let Ok(bytes) = serde_json::to_vec(status)
        {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = hilt_core::paths::write_atomic(p, &bytes);
        }
    }

    fn run(pid: u32, dir: &Path, known: Option<&str>, script: &str, keys: &[(String, i32)]) {
        let status_path = crate::cheats::status_path(dir, known);
        let fail = |msg: String| {
            let mut s = hilt_core::memscript::Status::default();
            s.errors.insert("hilt".into(), serde_json::Value::String(msg));
            write_status(&status_path, &s);
        };
        let (Ok(proc), Ok(front)) = (Process::open(pid), Process::open(pid)) else {
            return fail("Hilt couldn't open the game process.".into());
        };
        // Let the game map its code before patterns are searched.
        thread::sleep(Duration::from_secs(5));
        if !front.alive() {
            return;
        }
        let mut runner = match Runner::new(script, Box::new(proc)) {
            Ok(r) => r,
            Err(e) => return fail(format!("Cheat script failed to start: {e}")),
        };
        let mut held: BTreeMap<i32, bool> = BTreeMap::new();
        let mut last_status = Instant::now() - Duration::from_secs(1);
        RUNNING.fetch_add(1, Ordering::SeqCst);
        while runner.alive() && !STOP.load(Ordering::SeqCst) {
            let cfg = crate::cheats::values(dir, known);
            if front.in_front() {
                let pressed = |k: i32, held: &mut BTreeMap<i32, bool>| {
                    let down = key_down(k);
                    let was = held.insert(k, down).unwrap_or(false);
                    down && !was
                };
                let ctrl = key_down(VK_CONTROL);
                let shift = key_down(VK_SHIFT);
                if pressed(VK_HOME, &mut held) && ctrl && shift {
                    let on = cfg.get("hotkeys").copied().unwrap_or(1.0) != 0.0;
                    let _ = crate::cheats::set(dir, known, "hotkeys", !on);
                }
                for (id, k) in keys {
                    if pressed(*k, &mut held) && !ctrl && cfg.get("hotkeys").copied().unwrap_or(1.0) != 0.0 {
                        let _ = crate::cheats::hotkey(dir, known, id, shift);
                    }
                }
            } else {
                held.clear();
            }
            let status = runner.tick(&crate::cheats::values(dir, known));
            if last_status.elapsed() >= Duration::from_millis(500) {
                write_status(&status_path, &status);
                last_status = Instant::now();
            }
            thread::sleep(Duration::from_millis(50));
        }
        // Hilt closing: switch everything off in the still-running game. Game gone: the writes
        // just fail.
        runner.stop();
        drop(runner);
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }

    pub static STOP: AtomicBool = AtomicBool::new(false);
    static RUNNING: AtomicUsize = AtomicUsize::new(0);

    /// Hilt is closing: ask every runner to put the game back, and wait briefly for them.
    pub fn shutdown() {
        STOP.store(true, Ordering::SeqCst);
        let t = Instant::now();
        while RUNNING.load(Ordering::SeqCst) > 0 && t.elapsed() < Duration::from_millis(800) {
            thread::sleep(Duration::from_millis(20));
        }
    }
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
}

#[cfg(windows)]
pub use imp::{shutdown, spawn};

#[cfg(not(windows))]
pub fn spawn(_app: tauri::AppHandle) {}
#[cfg(not(windows))]
pub fn shutdown() {}
