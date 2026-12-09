//! Game controllers: what is connected, whether the x360ce engine (a patched fork shipped under
//! `third_party/x360ce`, LGPL-3.0) is installed and running, and a rescan that makes Windows look for
//! pads again after one dropped out mid-game.

use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize, Clone, Default)]
pub struct Pad {
    pub id: u32,
    pub name: String,
    /// A pad this machine's x360ce feeds (or a real Xbox pad), as opposed to a generic DirectInput device.
    pub xbox: bool,
}

#[derive(Serialize, Default)]
pub struct ControllerState {
    pub pads: Vec<Pad>,
    /// XInput slots 1-4 that currently hold a controller.
    pub xinput: Vec<bool>,
    pub engine_installed: bool,
    pub engine_running: bool,
    pub engine_dir: String,
    pub bus_installed: bool,
}

fn engine_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("dev.nilansh.hilt").join("x360ce")
}

fn engine_exe() -> PathBuf {
    engine_dir().join("x360ce.exe")
}

#[cfg(windows)]
fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}

#[cfg(windows)]
pub(crate) fn oem_name(reg_key: &str) -> Option<String> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    if reg_key.is_empty() {
        return None;
    }
    let path = format!(
        r"System\CurrentControlSet\Control\MediaProperties\PrivateProperties\Joystick\OEM\{reg_key}"
    );
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(path).ok()?.get_value::<String, _>("OEMName").ok()
}

/// Windows names almost every generic pad "Microsoft PC-joystick driver"; say what it really is.
pub(crate) fn friendly(name: String, vid: u16, pid: u16) -> String {
    if name.to_lowercase().contains("pc-joystick driver") || name.trim().is_empty() {
        if vid == 0x045E && pid == 0x028E {
            "Xbox 360 pad (virtual, sent by Hilt mapper)".to_string()
        } else {
            format!("Generic USB controller ({vid:04X}:{pid:04X})")
        }
    } else {
        name
    }
}

#[cfg(windows)]
pub(crate) fn read_pads() -> Vec<Pad> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Media::Multimedia::{
        JOYCAPSW, JOYERR_NOERROR, JOYINFOEX, joyGetDevCapsW, joyGetNumDevs, joyGetPosEx,
    };
    let mut pads = Vec::new();
    unsafe {
        for id in 0..joyGetNumDevs() {
            let mut info: JOYINFOEX = zeroed();
            info.dwSize = size_of::<JOYINFOEX>() as u32;
            info.dwFlags = 0xFF; // JOY_RETURNALL
            if joyGetPosEx(id, &mut info) != JOYERR_NOERROR {
                continue;
            }
            let mut caps: JOYCAPSW = zeroed();
            let _ = joyGetDevCapsW(id as usize, &mut caps, size_of::<JOYCAPSW>() as u32);
            let wide = |s: &[u16]| {
                let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                String::from_utf16_lossy(&s[..end])
            };
            let reg_key = caps.szRegKey;
            let pname = caps.szPname;
            let reg = wide(&reg_key);
            let name = oem_name(&reg).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| wide(&pname));
            let (vid, pid) = (caps.wMid, caps.wPid);
            let name = friendly(name, vid, pid);
            let lower = name.to_lowercase();
            pads.push(Pad { id, xbox: vid == 0x045E || lower.contains("xbox") || lower.contains("xinput"), name });
        }
    }
    pads
}

#[cfg(windows)]
fn read_xinput() -> Vec<bool> {
    use std::mem::zeroed;
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    (0..4u32)
        .map(|slot| unsafe {
            let mut state: XINPUT_STATE = zeroed();
            XInputGetState(slot, &mut state) == 0
        })
        .collect()
}

#[cfg(windows)]
fn bus_installed() -> bool {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    ["ViGEmBus", "nefarius_ViGEm_Emulation_Bus"]
        .iter()
        .any(|svc| hklm.open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{svc}")).is_ok())
        || hklm.open_subkey(r"SYSTEM\CurrentControlSet\Services\ViGEmBus").is_ok()
}

#[cfg(windows)]
fn engine_running() -> bool {
    let mut cmd = std::process::Command::new("tasklist");
    cmd.args(["/FI", "IMAGENAME eq x360ce.exe", "/NH"]);
    no_window(&mut cmd)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("x360ce.exe"))
        .unwrap_or(false)
}

#[tauri::command]
pub async fn controllers_status() -> Result<ControllerState, String> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(windows)]
        {
            ControllerState {
                pads: read_pads(),
                xinput: read_xinput(),
                engine_installed: engine_exe().is_file(),
                engine_running: engine_running(),
                engine_dir: engine_dir().display().to_string(),
                bus_installed: bus_installed(),
            }
        }
        #[cfg(not(windows))]
        {
            ControllerState::default()
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Asks Windows to look for devices again, which is what makes a pad that dropped out mid-game show up.
#[tauri::command]
pub async fn controllers_rescan() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(windows)]
        {
            let mut cmd = std::process::Command::new("pnputil");
            cmd.arg("/scan-devices");
            no_window(&mut cmd).output().map_err(|e| format!("Could not ask Windows to rescan: {e}"))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Opens the x360ce window (mapping, profiles, test) from the engine folder.
#[tauri::command]
pub fn controllers_open_engine() -> Result<(), String> {
    let exe = engine_exe();
    if !exe.is_file() {
        return Err(format!(
            "The controller engine is not installed yet. Run tools/stage-x360ce.ps1 to build it into {}.",
            engine_dir().display()
        ));
    }
    match std::process::Command::new(&exe).current_dir(engine_dir()).spawn() {
        Ok(_) => Ok(()),
        Err(e) if crate::app::needs_elevation(&e) => crate::app::run_as_admin(&exe, &engine_dir(), false).map(|_| ()),
        Err(e) => Err(format!("Could not start x360ce: {e}")),
    }
}

/// True when Hilt was started with --big-picture (the Big Picture shortcut).
#[tauri::command]
pub fn launch_flags() -> bool {
    std::env::args().any(|a| a == "--big-picture")
}
