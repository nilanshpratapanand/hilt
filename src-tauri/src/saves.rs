use crate::{
    app::{AppState, GameProfile, hidden, is_running, steam_app_id},
    download_tools::{LUDUSAVI, Result, err},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::Mutex,
};
use tauri::{AppHandle, Manager, State};

static SAVE_OPERATION: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    name: String,
    when: String,
}

pub(crate) fn command(exe: &Path, config: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("--config").arg(config).stdin(Stdio::null());
    hidden(&mut cmd);
    cmd
}
pub(crate) fn json(cmd: &mut Command) -> Result<Value> {
    let out = cmd.output().map_err(err)?;
    let report: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    if !out.status.success() {
        let message = String::from_utf8_lossy(&out.stderr);
        return Err(if message.trim().is_empty() {
            format!(
                "Ludusavi could not complete the operation. {}",
                report.get("errors").unwrap_or(&Value::Null)
            )
        } else {
            message.trim().into()
        });
    }
    if report["games"].is_object() {
        Ok(report)
    } else {
        Err("Ludusavi returned an incomplete report.".into())
    }
}
fn snapshots(exe: &Path, config: &Path, store: &Path, title: &str) -> Result<Vec<Snapshot>> {
    if !store.exists() {
        return Ok(Vec::new());
    }
    let report = json(
        command(exe, config)
            .args(["--no-manifest-update", "backups", "--api", "--path"])
            .arg(store)
            .args(["--", title]),
    )?;
    let Some(list) = report["games"][title]["backups"].as_array() else {
        return Ok(Vec::new());
    };
    let mut result: Vec<Snapshot> = list
        .iter()
        .map(|v| serde_json::from_value(v.clone()).map_err(err))
        .collect::<Result<_>>()?;
    result.sort_by(|a, b| b.when.cmp(&a.when));
    Ok(result)
}

fn operate(
    exe: &Path,
    root: &Path,
    g: &GameProfile,
    action: &str,
    backup: Option<&str>,
) -> Result<Vec<Snapshot>> {
    let config = root.join("config");
    let store = root.join("snapshots");
    fs::create_dir_all(&config).map_err(err)?;
    let title_path = root.join("title.txt");
    let title = if let Ok(title) = fs::read_to_string(&title_path) {
        title
    } else {
        if action == "list" {
            return Ok(Vec::new());
        }
        if action != "backup" {
            return Err("Create a save backup first.".into());
        }
        let mut find = command(exe, &config);
        find.args(["--try-manifest-update", "find", "--api", "--normalized"]);
        if let Some(id) = steam_app_id(g) {
            find.arg("--steam-id").arg(id.to_string());
        }
        let report = json(find.args(["--", &g.name]))
            .map_err(|e| format!("Could not match {} in the save manifest. {e}", g.name))?;
        let title = report["games"]
            .as_object()
            .and_then(|g| g.keys().next())
            .ok_or("No matching game in the save manifest.")?
            .clone();
        hilt_core::paths::write_atomic(&title_path, title.as_bytes()).map_err(err)?;
        title
    };
    if action == "list" {
        return snapshots(exe, &config, &store, &title);
    }
    if is_running(&g.exe) {
        return Err("Close the game before backing up or restoring its saves.".into());
    }
    let mut cmd = command(exe, &config);
    match action {
        "backup" => {
            cmd.args([
                "--try-manifest-update",
                "backup",
                "--format",
                "zip",
                "--full-limit",
                "5",
                "--differential-limit",
                "0",
            ]);
        }
        "restore" => {
            let id = backup.ok_or("Select a backup to restore.")?;
            if !snapshots(exe, &config, &store, &title)?
                .iter()
                .any(|s| s.name == id)
            {
                return Err("The selected backup is unavailable.".into());
            }
            cmd.args(["--no-manifest-update", "restore", "--backup", id]);
        }
        _ => return Err("Unknown save operation.".into()),
    }
    let report = json(
        cmd.args(["--api", "--force", "--no-cloud-sync", "--path"])
            .arg(&store)
            .args(["--", &title]),
    )?;
    if report["games"][&title]["decision"] != "Processed" {
        return Err("No save data was processed for this game.".into());
    }
    snapshots(exe, &config, &store, &title)
}

#[tauri::command]
pub async fn game_saves(
    app: AppHandle,
    st: State<'_, AppState>,
    id: String,
    action: String,
    backup: Option<String>,
) -> Result<Vec<Snapshot>> {
    let game = st.game(&id)?;
    let data = app.path().data_dir().map_err(err)?.join("Hilt");
    let root = data.join("saves").join(&game.id);
    if action == "list" && !root.join("title.txt").exists() {
        return Ok(Vec::new());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = SAVE_OPERATION
            .try_lock()
            .map_err(|_| "Another save operation is in progress.")?;
        let exe = LUDUSAVI.install(&data.join("downloads/tools"))?;
        operate(&exe, &root, &game, &action, backup.as_deref())
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "downloads the pinned Windows Ludusavi release"]
    fn backs_up_and_restores_a_disposable_save() {
        let temp=tempfile::tempdir().unwrap();
        let root=temp.path().join("saves");
        let config=root.join("config");
        fs::create_dir_all(&config).unwrap();
        let live=temp.path().join("fixture.sav");
        fs::write(&live,"checkpoint one").unwrap();
        let game=GameProfile{id:"fixture".into(),name:"Hilt Disposable Fixture".into(),dir:temp.path().into(),exe:temp.path().join("never-started-fixture.exe"),known_id:None};
        let path=live.to_string_lossy().replace('\\',"/");
        fs::write(config.join("config.yaml"),format!("customGames:\n  - name: Hilt Disposable Fixture\n    files:\n      - '{path}'\n")).unwrap();
        fs::write(config.join("manifest.yaml"),"{}\n").unwrap();
        let exe=LUDUSAVI.install(&temp.path().join("tools")).unwrap();
        let list=operate(&exe,&root,&game,"backup",None).unwrap();
        assert_eq!(list.len(),1);
        fs::write(&live,"checkpoint two").unwrap();
        operate(&exe,&root,&game,"restore",Some(&list[0].name)).unwrap();
        assert_eq!(fs::read_to_string(live).unwrap(),"checkpoint one");
    }
}
