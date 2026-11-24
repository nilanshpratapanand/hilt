//! The player's own verdict on each cheat: after trying it in game they tick "Works" or
//! "Doesn't work", and that is what marks the cheat as checked. Saved per game in Hilt's data
//! folder (`games/<id>/cheat-reports.json`) with the game build it was checked on, so a game
//! update shows which marks may be out of date. Later the same file is what testers send in.

use crate::app::{AppState, GameProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Report {
    /// "works" or "broken".
    pub result: String,
    /// Unix seconds.
    pub at: u64,
    /// Game exe size and modified time when it was checked, e.g. "67799112-1604575334".
    pub build: String,
}

fn path(st: &AppState, g: &GameProfile) -> PathBuf {
    st.game_data(&g.id).join("cheat-reports.json")
}

/// A cheap fingerprint of the installed game build.
pub fn build_of(exe: &Path) -> String {
    let Ok(m) = fs::metadata(exe) else { return String::new() };
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    format!("{}-{t}", m.len())
}

pub fn load(file: &Path) -> BTreeMap<String, Report> {
    fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Set (`Some("works" | "broken")`) or clear (`None`) the mark for one cheat.
pub fn set(file: &Path, cheat: &str, result: Option<&str>, build: &str) -> Result<(), String> {
    let mut all = load(file);
    match result {
        Some(r @ ("works" | "broken")) => {
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            all.insert(cheat.to_string(), Report { result: r.to_string(), at, build: build.to_string() });
        }
        Some(other) => return Err(format!("Unknown result \"{other}\".")),
        None => {
            all.remove(cheat);
        }
    }
    if let Some(p) = file.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    hilt_core::paths::write_atomic(file, &serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// id -> (result, made on the build installed now?)
pub fn marks(st: &AppState, g: &GameProfile) -> BTreeMap<String, (String, bool)> {
    let now = build_of(&g.exe);
    load(&path(st, g)).into_iter().map(|(k, r)| (k, (r.result, r.build == now))).collect()
}

#[tauri::command]
pub async fn report_cheat(st: tauri::State<'_, AppState>, id: String, key: String, result: Option<String>) -> Result<crate::cheats::CheatState, String> {
    let g = st.game(&id)?;
    let view = crate::app::cheat_view(&st, &g);
    if !view.has_cheat(&key) {
        return Err("Unknown cheat.".into());
    }
    set(&path(&st, &g), &key, result.as_deref(), &build_of(&g.exe))?;
    Ok(crate::app::cheat_view(&st, &g))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_saved_changed_and_cleared() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("g/cheat-reports.json");
        set(&f, "inf_items", Some("works"), "1-2").unwrap();
        set(&f, "one_hit", Some("broken"), "1-2").unwrap();
        assert_eq!(load(&f)["inf_items"].result, "works");
        set(&f, "inf_items", Some("broken"), "1-3").unwrap();
        assert_eq!((load(&f)["inf_items"].result.as_str(), load(&f)["inf_items"].build.as_str()), ("broken", "1-3"));
        set(&f, "one_hit", None, "1-2").unwrap();
        assert!(!load(&f).contains_key("one_hit"));
        assert!(set(&f, "x", Some("maybe"), "").is_err());
        let exe = d.path().join("game.exe");
        fs::write(&exe, b"1234").unwrap();
        assert!(build_of(&exe).starts_with("4-"));
    }
}
