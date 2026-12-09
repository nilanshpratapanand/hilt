//! One-click per-game FPS cap through RivaTuner Statistics Server's profile API.
use crate::app::AppState;
use tauri::State;

#[cfg(windows)]
fn profile(exe: &str, set: Option<u32>) -> Result<u32, String> {
    use std::{ffi::CString, os::windows::ffi::OsStrExt, sync::Mutex};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    // RTSS keeps one "current profile" per process, so calls must not interleave.
    static LOCK: Mutex<()> = Mutex::new(());
    let _lock = LOCK.lock().map_err(|e| e.to_string())?;
    let dll = std::path::PathBuf::from(std::env::var_os("ProgramFiles(x86)").ok_or("Program Files not found.")?)
        .join("RivaTuner Statistics Server").join("RTSSHooks64.dll");
    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
    let name = CString::new(exe).map_err(|e| e.to_string())?;
    let key = c"FramerateLimit".as_ptr().cast::<u8>();
    unsafe {
        let lib = LoadLibraryW(wide.as_ptr());
        if lib.is_null() {
            return Err("RivaTuner Statistics Server isn't installed.".into());
        }
        macro_rules! import {
            ($n:literal, $t:ty) => {
                std::mem::transmute::<_, $t>(GetProcAddress(lib, concat!($n, "\0").as_ptr()).ok_or("This RTSS version isn't supported.")?)
            };
        }
        let load: unsafe extern "C" fn(*const u8) = import!("LoadProfile", unsafe extern "C" fn(*const u8));
        let save: unsafe extern "C" fn(*const u8) = import!("SaveProfile", unsafe extern "C" fn(*const u8));
        let get: unsafe extern "C" fn(*const u8, *mut u32, u32) -> i32 = import!("GetProfileProperty", unsafe extern "C" fn(*const u8, *mut u32, u32) -> i32);
        let put: unsafe extern "C" fn(*const u8, *const u32, u32) -> i32 = import!("SetProfileProperty", unsafe extern "C" fn(*const u8, *const u32, u32) -> i32);
        let update: unsafe extern "C" fn() = import!("UpdateProfiles", unsafe extern "C" fn());
        let exe_name = name.as_ptr().cast::<u8>();
        load(exe_name);
        if let Some(fps) = set {
            if put(key, &fps, 4) == 0 {
                return Err("RTSS rejected the frame limit.".into());
            }
            save(exe_name);
            update();
            load(exe_name);
        }
        let mut now = 0u32;
        get(key, &mut now, 4);
        match set {
            Some(fps) if now != fps => Err("The cap wasn't saved. Run Hilt as administrator and try again.".into()),
            _ => Ok(now),
        }
    }
}
#[cfg(not(windows))]
fn profile(_: &str, _: Option<u32>) -> Result<u32, String> {
    Err("FPS caps need Windows.".into())
}

/// Reads the game's cap, or sets it when `fps` is given (0 = no cap).
#[tauri::command]
pub async fn smooth_cap(st: State<'_, AppState>, id: String, fps: Option<u32>) -> Result<u32, String> {
    if fps.is_some_and(|f| ![0, 15, 30, 40, 60, 70, 90, 100, 120, 144].contains(&f)) {
        return Err("Unsupported frame limit.".into());
    }
    let game = st.game(&id)?;
    let exe = std::path::Path::new(&game.exe).file_name().and_then(|n| n.to_str()).ok_or("Game exe not found.")?;
    profile(exe, fps)
}
