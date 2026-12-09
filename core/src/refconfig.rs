//! Read and change single keys in REFramework's `re2_fw_config.txt`
//! (`Key=value` lines), keeping every other line as it was.

use std::fs;
use std::path::{Path, PathBuf};

use crate::Result;

pub const CONFIG_FILE: &str = "re2_fw_config.txt";
pub const LOOSE_FILE_LOADER: &str = "LooseFileLoader_Enabled";
pub const LOAD_PAK_DIRECTORY: &str = "IntegrityCheckBypass_LoadPakDirectory";

/// Keys the UI is allowed to change.
pub const EDITABLE: &[&str] = &[LOOSE_FILE_LOADER, LOAD_PAK_DIRECTORY];

pub fn path(game_dir: &Path) -> PathBuf {
    game_dir.join(CONFIG_FILE)
}

pub fn get(game_dir: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(path(game_dir)).ok()?;
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().to_string())
    })
}

pub fn get_bool(game_dir: &Path, key: &str) -> Option<bool> {
    get(game_dir, key).map(|v| v.eq_ignore_ascii_case("true"))
}

/// Set `key=value`. Adds the line if missing. Fails if REFramework has never
/// written its config (that means REFramework isn't set up yet).
pub fn set(game_dir: &Path, key: &str, value: &str) -> Result<()> {
    let p = path(game_dir);
    let text = fs::read_to_string(&p).map_err(|_| {
        crate::Error::msg("REFramework's config file wasn't found. Start the game once with REFramework installed, then try again.")
    })?;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut found = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| match l.split_once('=') {
            Some((k, _)) if k.trim() == key => {
                found = true;
                format!("{key}={value}")
            }
            _ => l.to_string(),
        })
        .collect();
    if !found {
        lines.push(format!("{key}={value}"));
    }
    let mut out = lines.join(newline);
    out.push_str(newline);
    crate::paths::write_atomic(&p, out.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_keeps_other_lines() {
        let d = tempfile::tempdir().unwrap();
        fs::write(path(d.path()), "A=1\r\nLooseFileLoader_Enabled=false\r\nB=2\r\n").unwrap();
        assert_eq!(get_bool(d.path(), LOOSE_FILE_LOADER), Some(false));
        set(d.path(), LOOSE_FILE_LOADER, "true").unwrap();
        set(d.path(), "New_Key", "true").unwrap();
        let t = fs::read_to_string(path(d.path())).unwrap();
        assert_eq!(t, "A=1\r\nLooseFileLoader_Enabled=true\r\nB=2\r\nNew_Key=true\r\n");
        assert_eq!(get_bool(d.path(), LOOSE_FILE_LOADER), Some(true));
    }

    #[test]
    fn set_without_config_fails() {
        let d = tempfile::tempdir().unwrap();
        assert!(set(d.path(), LOOSE_FILE_LOADER, "true").is_err());
    }
}
