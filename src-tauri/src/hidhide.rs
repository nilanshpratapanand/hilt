//! Optional "hide the real pad from games" switch, built on HidHide (https://github.com/nefarius/HidHide).
//!
//! HidHide is a driver that makes chosen HID devices invisible to every program except an allow list. Hilt puts itself
//! on that list, so it keeps reading the physical pad while games only see the virtual Xbox pad it feeds.
//! Hilt never takes over HidHide's settings: it adds and removes only its own pad's entries and leaves the rest alone.
//! The pad is un-hidden when Hilt closes or the mapper is switched off, so a closed Hilt never leaves you without a controller.

use serde::Serialize;

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct HideStatus {
    /// HidHide's command line tool was found.
    pub installed: bool,
    /// This pad is on HidHide's hide list right now.
    pub hidden: bool,
}

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct HideResult {
    /// The pad's device stack was restarted so the change applies at once. When false, unplug and replug the pad.
    pub applied_now: bool,
}

// ------------------------------------------------------------------ pure helpers (unit tested)

/// `0079:0006` -> `VID_0079&PID_0006`.
pub fn vid_pid_tag(key: &str) -> Option<String> {
    let (v, p) = key.split_once(':')?;
    if v.len() != 4 || p.len() != 4 || !v.chars().all(|c| c.is_ascii_hexdigit()) || !p.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("VID_{}&PID_{}", v.to_ascii_uppercase(), p.to_ascii_uppercase()))
}

/// Walks HidHide's `--dev-gaming` JSON and returns the `HID\` instance paths of the device with this VID/PID.
/// Only the HID node is returned: hiding the USB parent of a generic pad can hide every function of a composite device.
/// The Xbox vendor (045E) is refused so the virtual pad Hilt creates can never be hidden by mistake.
pub fn pad_paths(json: &str, key: &str) -> Vec<String> {
    let Some(tag) = vid_pid_tag(key) else { return Vec::new() };
    if tag.starts_with("VID_045E") {
        return Vec::new();
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    fn walk(v: &serde_json::Value, tag: &str, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m {
                    if k.eq_ignore_ascii_case("deviceInstancePath") {
                        if let Some(s) = x.as_str() {
                            let up = s.to_ascii_uppercase();
                            if up.starts_with("HID\\") && up.contains(tag) && !out.iter().any(|o| o.eq_ignore_ascii_case(s)) {
                                out.push(s.to_string());
                            }
                        }
                    } else {
                        walk(x, tag, out);
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, tag, out)),
            _ => {}
        }
    }
    walk(&v, &tag, &mut out);
    out
}

/// Pulls the quoted paths out of `--dev-list` output (`--dev-hide "HID\..."` lines) that belong to this VID/PID.
pub fn listed_paths(list: &str, key: &str) -> Vec<String> {
    let Some(tag) = vid_pid_tag(key) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for line in list.lines() {
        let line = line.trim();
        if !line.starts_with("--dev-hide") {
            continue;
        }
        if let (Some(a), Some(b)) = (line.find('"'), line.rfind('"')) {
            if b > a {
                let p = &line[a + 1..b];
                if p.to_ascii_uppercase().contains(&tag) && !out.iter().any(|o| o.eq_ignore_ascii_case(p)) {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

fn any_listed(list: &str) -> bool {
    list.lines().any(|l| l.trim().starts_with("--dev-hide"))
}

// ------------------------------------------------------------------ Windows side

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::Mutex;

    const NO_WINDOW: u32 = 0x0800_0000;
    /// HidHide allows one process on its control device at a time, so every call goes through this lock.
    static GATE: Mutex<()> = Mutex::new(());

    pub fn cli_path() -> Option<PathBuf> {
        let pf = std::env::var_os("ProgramFiles")?;
        let base = PathBuf::from(pf).join("Nefarius Software Solutions").join("HidHide");
        [base.join("HidHideCLI.exe"), base.join("x64").join("HidHideCLI.exe")].into_iter().find(|p| p.exists())
    }

    pub fn run(args: &[&str]) -> Result<String, String> {
        let cli = cli_path().ok_or_else(|| "HidHide is not installed".to_string())?;
        let _g = GATE.lock().unwrap_or_else(|e| e.into_inner());
        let out = Command::new(cli).args(args).creation_flags(NO_WINDOW).output().map_err(|e| format!("Could not run HidHide: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let msg = if err.trim().is_empty() { text.trim().to_string() } else { err.trim().to_string() };
            return Err(format!("HidHide said: {}", if msg.is_empty() { "the change was refused".into() } else { msg }));
        }
        Ok(text)
    }

    pub fn status(key: &str) -> HideStatus {
        if cli_path().is_none() {
            return HideStatus::default();
        }
        let hidden = run(&["--dev-list"]).map(|l| !listed_paths(&l, key).is_empty()).unwrap_or(false);
        HideStatus { installed: true, hidden }
    }

    /// Restarting the HID node makes the hide list apply without a replug. Needs admin; failure just means "replug it".
    fn restart(paths: &[String]) -> bool {
        if paths.is_empty() {
            return false;
        }
        paths.iter().all(|p| {
            Command::new("pnputil").args(["/restart-device", p]).creation_flags(NO_WINDOW).output().map(|o| o.status.success()).unwrap_or(false)
        })
    }

    pub fn hide(key: &str) -> Result<HideResult, String> {
        let gaming = run(&["--dev-gaming"])?;
        let paths = pad_paths(&gaming, key);
        if paths.is_empty() {
            return Err("HidHide cannot see this controller right now. Plug it in and try again.".into());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe = exe.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let mut args: Vec<&str> = vec!["--inv-off", "--app-reg", &exe];
        for p in &paths {
            args.push("--dev-hide");
            args.push(p);
        }
        args.push("--cloak-on");
        run(&args)?;
        Ok(HideResult { applied_now: restart(&paths) })
    }

    pub fn unhide(key: &str) -> Result<HideResult, String> {
        let list = run(&["--dev-list"])?;
        let paths = listed_paths(&list, key);
        if !paths.is_empty() {
            let mut args: Vec<&str> = Vec::new();
            for p in &paths {
                args.push("--dev-unhide");
                args.push(p);
            }
            run(&args)?;
            // Hiding switches off only when nothing else of the user's is on the list.
            if !any_listed(&run(&["--dev-list"]).unwrap_or_default()) {
                let _ = run(&["--cloak-off"]);
            }
        }
        Ok(HideResult { applied_now: restart(&paths) })
    }

    /// Downloads HidHide's official installer from its GitHub release, checks it is signed by its publisher, then runs it.
    pub fn install() -> Result<String, String> {
        let mut resp = ureq::get("https://api.github.com/repos/nefarius/HidHide/releases/latest")
            .header("User-Agent", "Hilt")
            .call()
            .map_err(|e| format!("Could not reach GitHub: {e}"))?;
        let rel: serde_json::Value = resp.body_mut().read_json().map_err(|e| format!("Unexpected answer from GitHub: {e}"))?;
        let assets = rel["assets"].as_array().ok_or("The HidHide release has no downloads")?;
        let asset = assets
            .iter()
            .find(|a| {
                let n = a["name"].as_str().unwrap_or("").to_ascii_lowercase();
                n.ends_with(".exe") && n.contains("x64")
            })
            .ok_or("No 64-bit HidHide installer in the latest release")?;
        let url = asset["browser_download_url"].as_str().ok_or("Missing download link")?;
        if !url.starts_with("https://github.com/nefarius/HidHide/") {
            return Err("The download link is not from HidHide's official repository, so it was not used.".into());
        }
        let name = asset["name"].as_str().unwrap_or("HidHide_x64.exe");
        let dest = std::env::temp_dir().join(name);
        let mut dl = ureq::get(url).header("User-Agent", "Hilt").call().map_err(|e| format!("Download failed: {e}"))?;
        let mut file = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
        std::io::copy(&mut dl.body_mut().as_reader(), &mut file).map_err(|e| format!("Download failed: {e}"))?;
        drop(file);

        let d = dest.to_string_lossy().replace('\'', "''");
        let sig = Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("(Get-AuthenticodeSignature -LiteralPath '{d}').Status.ToString() + '|' + (Get-AuthenticodeSignature -LiteralPath '{d}').SignerCertificate.Subject")])
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        let sig = String::from_utf8_lossy(&sig.stdout).to_string();
        if !(sig.starts_with("Valid|") && sig.contains("Nefarius")) {
            let _ = std::fs::remove_file(&dest);
            return Err(format!("The downloaded installer is not signed by Nefarius Software Solutions ({}), so it was deleted.", sig.trim()));
        }
        // The installer asks for administrator rights itself. Its own window shows, so you see exactly what it does.
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("Start-Process -FilePath '{d}' -Verb RunAs -Wait")])
            .creation_flags(NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if cli_path().is_some() {
            Ok("HidHide is installed. Windows may ask for a restart before hiding works.".into())
        } else {
            Err("HidHide was not installed (the installer was closed or refused). Nothing was changed.".into())
        }
    }
}

// ------------------------------------------------------------------ commands and lifecycle

#[tauri::command]
pub async fn hidhide_status(key: String) -> Result<HideStatus, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || win::status(&key)).await.map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        Ok(HideStatus::default())
    }
}

/// Turns hiding on or off for one pad and remembers the choice. While the mapper is off nothing is hidden, but the choice is kept.
#[tauri::command]
pub async fn hidhide_set(key: String, on: bool) -> Result<HideResult, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let enabled = crate::mapper::mapper_enabled();
            let r = if on && enabled { win::hide(&key) } else if on { Ok(HideResult::default()) } else { win::unhide(&key) };
            // Remember the choice only when it worked (or hiding is merely waiting for the mapper to be switched on).
            let r = r?;
            crate::mapper::set_hide_flag(&key, on)?;
            Ok(r)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (key, on);
        Err("Hiding the real pad is only available on Windows".into())
    }
}

#[tauri::command]
pub async fn hidhide_install() -> Result<String, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(win::install).await.map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        Err("HidHide is only available on Windows".into())
    }
}

/// Brings the hide list in line with the saved choices: hidden while the mapper is on, shown again when it is off.
pub fn sync() {
    #[cfg(windows)]
    {
        std::thread::spawn(|| {
            if win::cli_path().is_none() {
                return;
            }
            let enabled = crate::mapper::mapper_enabled();
            for key in crate::mapper::hide_keys() {
                let _ = if enabled { win::hide(&key).map(|_| ()) } else { win::unhide(&key).map(|_| ()) };
            }
        });
    }
}

/// Called when Hilt exits: every pad Hilt hid is made visible again, so closing Hilt never leaves a pad that no game can see.
pub fn release() {
    #[cfg(windows)]
    {
        if win::cli_path().is_none() {
            return;
        }
        for key in crate::mapper::hide_keys() {
            let _ = win::unhide(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAMING: &str = r#"[{"friendlyName":"USB Joystick","devices":[{"present":true,"gamingDevice":true,
      "deviceInstancePath":"HID\\VID_0079&PID_0006\\7&1a2b3c4d&0&0000",
      "baseContainerDeviceInstancePath":"USB\\VID_0079&PID_0006\\5&abc&0&2","xusbDeviceInstancePath":""}]},
      {"friendlyName":"Controller (XBOX 360 For Windows)","devices":[{"deviceInstancePath":"HID\\VID_045E&PID_028E\\1&2&0&0000"}]}]"#;

    #[test]
    fn key_becomes_hid_tag() {
        assert_eq!(vid_pid_tag("0079:0006").as_deref(), Some("VID_0079&PID_0006"));
        assert_eq!(vid_pid_tag("045e:028e").as_deref(), Some("VID_045E&PID_028E"));
        assert_eq!(vid_pid_tag("nonsense"), None);
    }

    #[test]
    fn only_the_hid_node_of_the_right_pad() {
        let p = pad_paths(GAMING, "0079:0006");
        assert_eq!(p, vec![r"HID\VID_0079&PID_0006\7&1a2b3c4d&0&0000".to_string()]);
        assert!(pad_paths(GAMING, "1234:5678").is_empty());
    }

    #[test]
    fn the_virtual_xbox_pad_is_never_hidden() {
        assert!(pad_paths(GAMING, "045E:028E").is_empty());
    }

    #[test]
    fn dev_list_parsing() {
        let list = "--dev-hide \"HID\\VID_0079&PID_0006\\7&1a2b3c4d&0&0000\"\n--dev-hide \"HID\\VID_054C&PID_0CE6\\6&1\"\n--cloak-on\n";
        assert_eq!(listed_paths(list, "0079:0006"), vec![r"HID\VID_0079&PID_0006\7&1a2b3c4d&0&0000".to_string()]);
        assert!(any_listed(list));
        assert!(!any_listed("--cloak-off\n"));
    }

    #[test]
    fn bad_json_is_empty() {
        assert!(pad_paths("not json", "0079:0006").is_empty());
    }
}
