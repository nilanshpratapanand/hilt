//! A running game process on Windows, as a [`Mem`]. Opened with read/write access only (no
//! debugging, no injection, no admin): the same rights any program of the same user has.

use crate::memory::Mem;
use std::ffi::c_void;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Diagnostics::Debug::{FlushInstructionCache, ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, PROCESSENTRY32W, Process32FirstW,
    Process32NextW, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS, VirtualProtectEx};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_VM_OPERATION, PROCESS_VM_READ,
    PROCESS_TERMINATE, PROCESS_VM_WRITE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

fn wide_name(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Process ids of every running process with this exe file name (case-insensitive).
pub fn find_pids(exe_name: &str) -> Vec<u32> {
    try_find_pids(exe_name).unwrap_or_default()
}

fn try_find_pids(exe_name: &str) -> io::Result<Vec<u32>> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            if wide_name(&e.szExeFile).eq_ignore_ascii_case(exe_name) {
                out.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        let end = io::Error::last_os_error();
        CloseHandle(snap);
        if end.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
            return Err(end);
        }
    }
    Ok(out)
}

/// Verify the image path on the same handle used for the operation, in case a PID was reused.
fn game_handle(pid: u32, exe: &Path, access: u32) -> io::Result<Option<OwnedHandle>> {
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | access, 0, pid) };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(None); // Exited after the snapshot.
        }
        return Err(error);
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    if unsafe { QueryFullProcessImageNameW(raw, 0, path.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let image = PathBuf::from(OsString::from_wide(&path[..len as usize]));
    Ok((image.canonicalize()? == exe).then_some(handle))
}

pub fn game_is_running(exe: &Path) -> bool {
    let Some(name) = exe.file_name() else { return false };
    let pids = find_pids(&name.to_string_lossy());
    if pids.is_empty() { return false; }
    // Keep game-file edits locked if Windows denies inspection of a matching process.
    let Ok(exe) = exe.canonicalize() else { return true };
    pids.into_iter().any(|pid| !matches!(game_handle(pid, &exe, 0), Ok(None)))
}

pub fn stop_game(exe: &Path) -> io::Result<()> {
    let exe = exe.canonicalize()?;
    let name = exe.file_name().ok_or_else(|| io::Error::other("Missing game executable name"))?;
    for pid in try_find_pids(&name.to_string_lossy())? {
        let Some(handle) = game_handle(pid, &exe, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)? else { continue };
        let raw = handle.as_raw_handle();
        if unsafe { TerminateProcess(raw, 1) } == 0 {
            let error = io::Error::last_os_error();
            if unsafe { WaitForSingleObject(raw, 0) } != WAIT_OBJECT_0 {
                return Err(error);
            }
        }
        match unsafe { WaitForSingleObject(raw, 5000) } {
            WAIT_OBJECT_0 => (),
            WAIT_TIMEOUT => return Err(io::Error::new(io::ErrorKind::TimedOut, "The game is still stopping")),
            _ => return Err(io::Error::last_os_error()),
        }
    }
    Ok(())
}

pub struct Process {
    pub pid: u32,
    h: HANDLE,
}

// The handle is only a kernel object reference; using it from another thread is fine.
unsafe impl Send for Process {}

impl Process {
    pub fn open(pid: u32) -> Result<Process, String> {
        let access =
            PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        let h = unsafe { OpenProcess(access, 0, pid) };
        if h.is_null() {
            let code = std::io::Error::last_os_error();
            return Err(format!("Hilt can't open the game process ({code}). If the game runs as administrator, run Hilt the same way."));
        }
        Ok(Process { pid, h })
    }

    /// The game's window is the one in front (hotkeys only count then).
    pub fn in_front(&self) -> bool {
        unsafe {
            let w = GetForegroundWindow();
            if w.is_null() {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(w, &mut pid);
            pid == self.pid
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.h) };
    }
}

impl Mem for Process {
    fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
        let mut n = 0usize;
        let ok = unsafe { ReadProcessMemory(self.h, addr as *const c_void, buf.as_mut_ptr() as *mut c_void, buf.len(), &mut n) };
        ok != 0 && n == buf.len()
    }

    fn write(&self, addr: u64, bytes: &[u8]) -> bool {
        unsafe {
            let mut old: PAGE_PROTECTION_FLAGS = 0;
            let p = addr as *const c_void;
            let unprotected = VirtualProtectEx(self.h, p, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) != 0;
            let mut n = 0usize;
            let ok = WriteProcessMemory(self.h, p, bytes.as_ptr() as *const c_void, bytes.len(), &mut n) != 0 && n == bytes.len();
            if unprotected {
                let mut tmp: PAGE_PROTECTION_FLAGS = 0;
                VirtualProtectEx(self.h, p, bytes.len(), old, &mut tmp);
            }
            FlushInstructionCache(self.h, p, bytes.len());
            ok
        }
    }

    fn module(&self, name: Option<&str>) -> Option<(u64, u64)> {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, self.pid);
            if snap == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut e: MODULEENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
            let mut ok = Module32FirstW(snap, &mut e) != 0;
            let mut found = None;
            while ok {
                // The first module in the snapshot is the exe itself.
                if name.is_none_or(|n| wide_name(&e.szModule).eq_ignore_ascii_case(n)) {
                    found = Some((e.modBaseAddr as u64, e.modBaseSize as u64));
                    break;
                }
                ok = Module32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
            found
        }
    }

    fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.h, 0) == WAIT_TIMEOUT }
    }
}

/// The key is held down right now (virtual-key code).
pub fn key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_targets_only_the_selected_installation() {
        use std::process::{Command, Stdio};

        let selected = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let name = format!("hilt-stop-test-{}.exe", std::process::id());
        let spawn = |dir: &Path| {
            let exe = dir.join(&name);
            std::fs::copy(std::env::var_os("ComSpec").unwrap(), &exe).unwrap();
            let child = Command::new(&exe).args(["/d", "/q"]).stdin(Stdio::piped())
                .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            (exe, child)
        };
        let (selected_exe, mut game) = spawn(selected.path());
        let (other_exe, mut other_game) = spawn(other.path());
        assert!(game_is_running(&selected_exe));
        stop_game(&selected_exe).unwrap();
        assert!(game.try_wait().unwrap().is_some());
        // The process list can lag a moment behind the exit.
        let gone = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            !game_is_running(&selected_exe)
        });
        assert!(gone);
        stop_game(&selected_exe).unwrap();
        assert!(game_is_running(&other_exe));
        assert!(other_game.try_wait().unwrap().is_none());
        other_game.kill().unwrap();
        other_game.wait().unwrap();
    }

    /// Hilt's own test process stands in for a game: read and write a local through the API.
    #[test]
    fn reads_and_writes_own_process() {
        let me = std::env::current_exe().unwrap();
        let name = me.file_name().unwrap().to_string_lossy().into_owned();
        assert!(find_pids(&name).contains(&std::process::id()));
        let p = Process::open(std::process::id()).unwrap();
        assert!(p.alive());
        let (base, size) = p.module(None).unwrap();
        assert!(base > 0 && size > 0x1000);
        let mut mz = [0u8; 2];
        assert!(p.read(base, &mut mz));
        assert_eq!(&mz, b"MZ");

        let target = Box::new(0x1122_3344u32);
        let addr = &*target as *const u32 as u64;
        let mut b = [0u8; 4];
        assert!(p.read(addr, &mut b));
        assert_eq!(u32::from_le_bytes(b), 0x1122_3344);
        assert!(p.write(addr, &0x55u32.to_le_bytes()));
        assert_eq!(unsafe { std::ptr::read_volatile(&*target) }, 0x55);
        assert!(!p.read(0, &mut b));
    }
}
