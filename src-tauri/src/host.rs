//! The cheats host: a small admin copy of Hilt (`hilt.exe --cheats-host <hilt pid>`), started
//! once per session after one Windows prompt. Trainers ask for admin rights and restart
//! themselves elevated, and Windows doesn't let a normal app hide, key or close an admin
//! window. Started from this host they are admin from the start, so the host can keep their
//! windows hidden, press their keys and stop them, and Hilt stays the only screen.
//!
//! Safety: the host takes commands from a folder any program of this user can write to, so
//! it only ever does harmless things with them. It downloads trainers itself, only from the
//! allow-listed trainer site, into `Program Files\Hilt\cheats` (which normal programs can't
//! change), and only runs files from there. It exits when Hilt exits and stops the trainer.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Cmd {
    pub op: String,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
}

/// Commands and answers go through this folder (per user).
pub fn queue_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Hilt").join("host")
}

/// Where trainers live: only admins can write here.
pub fn bin_root() -> PathBuf {
    std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Program Files")).join("Hilt").join("cheats")
}

pub fn bin_dir(page: &str) -> PathBuf {
    bin_root().join(crate::trainers::slug(page))
}

/// Read by Hilt (not admin) to show what's downloaded.
pub fn installed(page: &str) -> Option<crate::trainers::Installed> {
    let d = bin_dir(page);
    let i: crate::trainers::Installed = serde_json::from_slice(&fs::read(d.join("installed.json")).ok()?).ok()?;
    d.join(&i.file).is_file().then_some(i)
}

fn write_atomic(p: &Path, b: &[u8]) -> std::io::Result<()> {
    hilt_core::paths::write_atomic(p, b)
}

// ---------------- host side (admin) ----------------

struct Running {
    pid: u32,
    handle: usize,
    file: String,
}

pub fn run(parent: u32) {
    let q = queue_dir();
    let _ = fs::create_dir_all(&q);
    let me = std::process::id();
    let _ = write_atomic(&q.join("host.pid"), me.to_string().as_bytes());
    let parent_h = open_process(parent);
    let mut cur: Option<Running> = None;
    let mut last_hide = Instant::now() - Duration::from_secs(5);
    let started = Instant::now();
    loop {
        if parent_h.is_none_or(exited) {
            if let Some(r) = cur.take() {
                kill(&r);
            }
            if fs::read_to_string(q.join("host.pid")).ok().as_deref() == Some(&me.to_string()) {
                let _ = fs::remove_file(q.join("host.pid"));
            }
            return;
        }
        if let Some(r) = &cur
            && exited(r.handle)
        {
            close(r.handle);
            cur = None;
        }
        if let Ok(rd) = fs::read_dir(&q) {
            let mut cmds: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "cmd")).collect();
            cmds.sort();
            for p in cmds {
                let id = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let text = fs::read(&p).ok();
                let _ = fs::remove_file(&p);
                let reply = match text.and_then(|b| serde_json::from_slice::<Cmd>(&b).ok()) {
                    Some(c) => match handle(&c, &mut cur) {
                        Ok(v) => json!({ "ok": true, "data": v }),
                        Err(e) => json!({ "ok": false, "error": e }),
                    },
                    None => json!({ "ok": false, "error": "Unreadable command." }),
                };
                if id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !id.is_empty() {
                    let tmp = q.join(format!("{id}.tmp"));
                    let _ = fs::write(&tmp, reply.to_string());
                    let _ = fs::rename(&tmp, q.join(format!("{id}.res")));
                }
            }
        }
        if let Some(r) = &cur {
            let fast = started.elapsed() < Duration::from_secs(600) && last_hide.elapsed() >= Duration::from_millis(100);
            if fast || last_hide.elapsed() >= Duration::from_secs(1) {
                hide_windows_of(r.pid);
                last_hide = Instant::now();
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn handle(c: &Cmd, cur: &mut Option<Running>) -> Result<Value, String> {
    match c.op.as_str() {
        "ping" => Ok(json!({ "pid": std::process::id() })),
        "status" => Ok(json!({ "running": cur.is_some(), "file": cur.as_ref().map(|r| r.file.clone()) })),
        "download" => {
            let page = c.page.as_deref().ok_or("No page.")?;
            Ok(serde_json::to_value(download(page)?).unwrap_or(Value::Null))
        }
        "start" => {
            let page = c.page.as_deref().ok_or("No page.")?;
            let i = match installed(page) {
                Some(i) => i,
                None => download(page)?,
            };
            let exe = bin_dir(page).join(&i.file);
            let bytes = fs::read(&exe).map_err(|e| e.to_string())?;
            if format!("{:x}", Sha256::digest(&bytes)) != i.sha256 {
                return Err("The cheats program changed since it was downloaded. Get it again.".into());
            }
            if let Some(r) = cur.take() {
                kill(&r);
            }
            kill_by_name(&i.file);
            let (pid, handle) = start_hidden(&exe, &bin_dir(page))?;
            *cur = Some(Running { pid, handle, file: i.file.clone() });
            Ok(json!({ "pid": pid }))
        }
        "stop" => {
            if let Some(r) = cur.take() {
                kill_by_name(&r.file);
                kill(&r);
            }
            Ok(Value::Null)
        }
        "press" => {
            let key = c.key.as_deref().ok_or("No key.")?;
            crate::trainers::press_local(key)?;
            Ok(Value::Null)
        }
        _ => Err("Unknown command.".into()),
    }
}

/// Download the newest release from the trainer site into Program Files. Only page and
/// download addresses on the allow-listed site are accepted.
fn download(page: &str) -> Result<crate::trainers::Installed, String> {
    if !hilt_core::trainers::is_page_url(page) {
        return Err("Unknown trainer page.".into());
    }
    let parsed = hilt_core::trainers::parse_page(&crate::trainers::fetch_text(page)?);
    let latest = parsed.releases.into_iter().next().ok_or("No download listed.")?;
    let exe = crate::trainers::fetch_exe(page, &latest.url)?;
    let dir = bin_dir(page);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = crate::trainers::exe_name(page);
    write_atomic(&dir.join(&file), &exe).map_err(|e| e.to_string())?;
    let rec = crate::trainers::Installed {
        release: latest.name,
        file,
        sha256: format!("{:x}", Sha256::digest(&exe)),
        bytes: exe.len() as u64,
        at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    };
    write_atomic(&dir.join("installed.json"), &serde_json::to_vec_pretty(&rec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(rec)
}

/// Leftover copies of the same program (for example from before the host existed).
fn kill_by_name(file: &str) {
    if !file.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') || !file.ends_with(".exe") {
        return;
    }
    let mut cmd = std::process::Command::new("taskkill");
    cmd.args(["/IM", file, "/F"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd.output();
}

#[cfg(windows)]
fn open_process(pid: u32) -> Option<usize> {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
    let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    (!h.is_null()).then_some(h as usize)
}

#[cfg(windows)]
fn exited(h: usize) -> bool {
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    unsafe { WaitForSingleObject(h as _, 0) == 0 }
}

#[cfg(windows)]
fn close(h: usize) {
    unsafe { windows_sys::Win32::Foundation::CloseHandle(h as _) };
}

#[cfg(windows)]
fn kill(r: &Running) {
    use windows_sys::Win32::System::Threading::TerminateProcess;
    unsafe { TerminateProcess(r.handle as _, 0) };
    close(r.handle);
}

#[cfg(windows)]
fn start_hidden(exe: &Path, dir: &Path) -> Result<(u32, usize), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Threading::GetProcessId;
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let wide = |p: &std::ffi::OsStr| p.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (f, d, verb) = (wide(exe.as_os_str()), wide(dir.as_os_str()), wide("open".as_ref()));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = f.as_ptr();
    info.lpDirectory = d.as_ptr();
    info.nShow = SW_HIDE;
    if unsafe { ShellExecuteExW(&mut info) } == 0 || info.hProcess.is_null() {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return Err(format!("Couldn't start the cheats program (code {code})."));
    }
    let pid = unsafe { GetProcessId(info.hProcess) };
    Ok((pid, info.hProcess as usize))
}

#[cfg(windows)]
pub fn hide_windows_of(pid: u32) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, ShowWindow};
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> i32 {
        let mut owner = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == lp as u32 && IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
        1
    }
    unsafe { EnumWindows(Some(each), pid as LPARAM) };
}

#[cfg(not(windows))]
fn open_process(_: u32) -> Option<usize> { None }
#[cfg(not(windows))]
fn exited(_: usize) -> bool { true }
#[cfg(not(windows))]
fn close(_: usize) {}
#[cfg(not(windows))]
fn kill(_: &Running) {}
#[cfg(not(windows))]
fn start_hidden(_: &Path, _: &Path) -> Result<(u32, usize), String> { Err("Only on Windows.".into()) }
#[cfg(not(windows))]
pub fn hide_windows_of(_: u32) {}

// ---------------- Hilt side (not admin) ----------------

fn host_pid() -> Option<u32> {
    fs::read_to_string(queue_dir().join("host.pid")).ok()?.trim().parse().ok()
}

fn host_alive() -> bool {
    host_pid().and_then(open_process).is_some_and(|h| {
        let alive = !exited(h);
        close(h);
        alive
    })
}

pub fn alive() -> bool {
    host_alive()
}

/// Start the admin host if it isn't running. Windows asks once.
#[cfg(windows)]
fn ensure_host() -> Result<(), String> {
    if host_alive() {
        return Ok(());
    }
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = fs::create_dir_all(queue_dir());
    let _ = fs::remove_file(queue_dir().join("host.pid"));
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let params = format!("--cheats-host {}", std::process::id());
    let (f, p, verb) = (wide(exe.as_os_str()), wide(params.as_ref()), wide("runas".as_ref()));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.lpVerb = verb.as_ptr();
    info.lpFile = f.as_ptr();
    info.lpParameters = p.as_ptr();
    info.nShow = SW_HIDE;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return Err(if code == 1223 {
            "Cheats need admin rights once per session. Approve the Windows prompt to use them.".into()
        } else {
            format!("Couldn't start Hilt's cheats helper (code {code}).")
        });
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        if host_alive() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("Hilt's cheats helper didn't start.".into())
}

#[cfg(not(windows))]
fn ensure_host() -> Result<(), String> {
    Err("Only on Windows.".into())
}

/// Send one command to the host and wait for its answer.
pub fn call(cmd: &Cmd, wait: Duration) -> Result<Value, String> {
    ensure_host()?;
    let q = queue_dir();
    let id = format!("{}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0), std::process::id());
    let tmp = q.join(format!("{id}.part"));
    fs::write(&tmp, serde_json::to_vec(cmd).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&tmp, q.join(format!("{id}.cmd"))).map_err(|e| e.to_string())?;
    let res = q.join(format!("{id}.res"));
    let t = Instant::now();
    while t.elapsed() < wait {
        if let Ok(b) = fs::read(&res) {
            let _ = fs::remove_file(&res);
            let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
            return if v["ok"] == true { Ok(v["data"].clone()) } else { Err(v["error"].as_str().unwrap_or("Cheats helper error.").to_string()) };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = fs::remove_file(q.join(format!("{id}.cmd")));
    Err("Hilt's cheats helper didn't answer.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_and_unknown_ops_are_refused() {
        let c = Cmd { op: "press".into(), page: None, key: Some("Num 1".into()) };
        let b = serde_json::to_vec(&c).unwrap();
        assert_eq!(serde_json::from_slice::<Cmd>(&b).unwrap(), c);
        let mut cur = None;
        assert!(handle(&Cmd { op: "format-c".into(), page: None, key: None }, &mut cur).is_err());
        assert!(handle(&Cmd { op: "start".into(), page: Some("https://evil.example/x".into()), key: None }, &mut cur).is_err());
        assert!(handle(&Cmd { op: "download".into(), page: Some("https://evil.example/x".into()), key: None }, &mut cur).is_err());
    }

    #[test]
    fn trainers_live_under_program_files() {
        let d = bin_dir("https://flingtrainer.com/trainer/hollow-knight-trainer/");
        assert!(d.ends_with("Hilt\\cheats\\hollow-knight-trainer") || d.ends_with("Hilt/cheats/hollow-knight-trainer"));
    }
}
