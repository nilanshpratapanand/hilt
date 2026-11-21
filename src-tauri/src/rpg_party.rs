use hilt_core::paths::write_atomic;
use serde_json::{Value, json};
use std::{fs, path::Path, sync::Mutex};

const NAME: &str = "HiltPartyTools";
const MARKER: &str = "/* Hilt stock RPG Maker party tools,";
pub static REGISTRY_EDIT: Mutex<()> = Mutex::new(());

fn registry(js: &Path) -> Result<(String, usize, usize, Vec<Value>), String> {
    let raw = fs::read_to_string(js.join("plugins.js")).map_err(|e| e.to_string())?;
    let prefix = raw.find("var $plugins").ok_or("Unsupported RPG Maker plugin registry.")?;
    let after = &raw[prefix + "var $plugins".len()..];
    let json = after.trim_start().strip_prefix('=').ok_or("Missing plugin assignment.")?.trim_start();
    let start = raw.len()-json.len();
    let mut stream = serde_json::Deserializer::from_str(json).into_iter::<Vec<Value>>();
    let rows = stream.next().ok_or("Empty plugin registry.")?.map_err(|e| e.to_string())?;
    if rows.iter().any(|r| !r.is_object() || !r["name"].is_string()) { return Err("Unsupported plugin registry entry.".into()); }
    let end = start + stream.byte_offset();
    Ok((raw,start,end,rows))
}

pub fn enabled(js: &Path) -> bool {
    registry(js).is_ok_and(|(_,_,_,rows)| rows.iter().any(|r| r["name"] == NAME && r["status"] == true))
}

pub fn check_script(file: &Path) -> Result<(), String> {
    if file.exists() && !fs::read_to_string(file).map_err(|e| e.to_string())?.starts_with(MARKER) {
        return Err("A different plugin already uses HiltPartyTools.js.".into());
    }
    Ok(())
}

pub fn register(js: &Path, enable: bool) -> Result<(), String> {
    let (mut raw,start,end,mut rows) = registry(js)?;
    let matches = rows.iter().filter(|r| r["name"] == NAME).count();
    if matches > 1 { return Err("The plugin registry has duplicate Hilt entries.".into()); }
    if enable {
        if let Some(entry) = rows.iter_mut().find(|r| r["name"] == NAME) {
            if entry["status"] == true { return Ok(()); }
            entry["status"] = json!(true);
        } else {
            rows.push(json!({"name":NAME,"status":true,"description":"Hilt party controls","parameters":{}}));
        }
    } else {
        if matches == 0 { return Ok(()); }
        rows.retain(|r| r["name"] != NAME);
    }
    let backup = js.join("plugins.js.before-hilt-party");
    if !backup.exists() {
        use std::io::Write;
        fs::OpenOptions::new().write(true).create_new(true).open(backup)
            .and_then(|mut f| f.write_all(raw.as_bytes())).map_err(|e| e.to_string())?;
    }
    raw.replace_range(start..end,&serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?);
    write_atomic(&js.join("plugins.js"),raw.as_bytes()).map_err(|e| e.to_string())
}
