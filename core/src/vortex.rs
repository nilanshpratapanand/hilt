//! Read Vortex's `vortex.deployment*.json` manifests so Hilt can warn before
//! touching files that Vortex manages.

use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "targetPath")]
    target_path: String,
    files: Vec<ManifestFile>,
}

#[derive(Deserialize)]
struct ManifestFile {
    #[serde(rename = "relPath")]
    rel_path: String,
}

fn norm(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Lowercase relative paths (inside `game_dir`) that Vortex has deployed.
pub fn managed_files(game_dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let game = norm(&game_dir.to_string_lossy());
    let mut manifests = Vec::new();
    for entry in walkdir::WalkDir::new(game_dir).max_depth(4).into_iter().flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if entry.file_type().is_file() && name.starts_with("vortex.deployment") && name.ends_with(".json") {
            manifests.push(entry.into_path());
        }
    }
    for m in manifests {
        let Ok(text) = fs::read_to_string(&m) else { continue };
        let Ok(man) = serde_json::from_str::<Manifest>(text.trim_start_matches('\u{feff}')) else { continue };
        let target = norm(&man.target_path);
        let prefix = if target == game {
            String::new()
        } else if let Some(rest) = target.strip_prefix(&format!("{game}/")) {
            format!("{rest}/")
        } else {
            continue;
        };
        for f in man.files {
            out.insert(format!("{prefix}{}", norm(&f.rel_path)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_root_and_subfolder_manifests() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path();
        let g = game.to_string_lossy().replace('/', "\\");
        let root = serde_json::json!({ "targetPath": g, "files": [{ "relPath": "dinput8.dll" }, { "relPath": "Data\\Data.pkg" }] });
        fs::write(game.join("vortex.deployment.x.json"), root.to_string()).unwrap();
        fs::create_dir_all(game.join("Games/O/Mods")).unwrap();
        let sub = serde_json::json!({ "targetPath": format!("{g}\\Games\\O\\Mods"), "files": [{ "relPath": "a.zip" }] });
        fs::write(game.join("Games/O/Mods/vortex.deployment.json"), sub.to_string()).unwrap();
        let set = managed_files(game);
        assert!(set.contains("dinput8.dll"));
        assert!(set.contains("data/data.pkg"));
        assert!(set.contains("games/o/mods/a.zip"));
    }
}
