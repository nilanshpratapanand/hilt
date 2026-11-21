//! A portable data pack. Its manifest is data, and archives are revealed in Explorer.
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager};

const INDEX: &str = "Hilt-Library.json";

fn preference(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().data_dir().map_err(|e| e.to_string())?.join("Hilt/assist-library-path.txt"))
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    if let Ok(path) = fs::read_to_string(preference(app)?) {
        let folder = PathBuf::from(path);
        if folder.join(INDEX).is_file() { return Ok(folder); }
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe.parent().ok_or("Can't locate the Hilt executable.")?;
    if folder.join(INDEX).is_file() { return Ok(folder.to_path_buf()); }
    Err(format!("Choose {INDEX} from the extracted Hilt library pack."))
}

#[tauri::command]
pub async fn read_assist_library(app: AppHandle, manifest: Option<PathBuf>) -> Result<String, String> {
    let picked = manifest.is_some();
    let file = match manifest {
        Some(file) if file.is_absolute() && file.file_name().and_then(|s| s.to_str()) == Some(INDEX) => file,
        Some(_) => return Err(format!("Choose a file named {INDEX}.")),
        None => root(&app)?.join(INDEX),
    };
    if fs::metadata(&file).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
        return Err("This library index exceeds the supported size.".into());
    }
    let json = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    if picked {
        let data: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        if data.get("schema").and_then(|x| x.as_u64()) != Some(1) || !data["entries"].is_array() {
            return Err("Unrecognized Hilt library format.".into());
        }
        let folder = file.parent().ok_or("Missing pack folder.")?;
        hilt_core::paths::write_atomic(&preference(&app)?, folder.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(json)
}

fn archive_path(folder: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = Path::new(relative);
    if relative.contains([':', '"', '\0']) || !rel.components().all(|c| matches!(c, Component::Normal(_))) ||
        !matches!(rel.extension().and_then(|s| s.to_str()), Some("zip" | "rar" | "7z")) {
        return Err("Invalid archive name.".into());
    }
    let path = folder.join(rel);
    let canonical = path.canonicalize().map_err(|_| "Archive missing. Extract the whole library ZIP and try again.")?;
    if !canonical.starts_with(folder.canonicalize().map_err(|e| e.to_string())?) || !canonical.is_file() {
        return Err("Archive is outside this pack.".into());
    }
    Ok(path)
}

#[tauri::command]
pub async fn reveal_assist_archive(app: AppHandle, relative: String) -> Result<(), String> {
    let path = archive_path(&root(&app)?, &relative)?;
    Command::new("explorer.exe").arg("/select,").arg(path).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn open_assist_source(url: String) -> Result<(), String> {
    let parsed = tauri::Url::parse(&url).map_err(|_| "Invalid publisher URL.")?;
    let allowed = matches!(parsed.host_str(),Some("wand.com" | "www.wemod.com" | "flingtrainer.com" |
        "archive.flingtrainer.com" | "www.cheatbook.de" | "www.chaos-cheatbase.com" |
        "www.curseforge.com" | "github.com"));
    if !allowed || parsed.scheme() != "https" || !parsed.username().is_empty() ||
        parsed.password().is_some() || parsed.port().is_some() { return Err("Unknown publisher URL.".into()); }
    Command::new("explorer.exe").arg(parsed.as_str()).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reveals_only_archives_inside_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("trainer.zip"), b"test").unwrap();
        assert!(archive_path(root, "trainer.zip").is_ok());
        for name in ["../trainer.zip", "trainer.exe", "file.zip:script", "missing.rar"] {
            assert!(archive_path(root, name).is_err());
        }
    }
}
