//! Who a game is: its official name and Steam app id, from several sources in order:
//! 1. files in the game folder (steam_appid.txt, emulator ini files),
//! 2. Steam's app details for that id (official name),
//! 3. Steam's store search by the name in Hilt (when the folder has no id).
//!
//! The result is cached per game, so the network is only asked once a month.

use hilt_core::trainers::normalize;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const FRESH: u64 = 30 * 24 * 3600;
const RETRY: u64 = 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Identity {
    pub app_id: Option<u32>,
    pub name: Option<String>,
    /// For the name in Hilt the lookup was made with.
    #[serde(default)]
    pub asked: String,
    #[serde(default)]
    pub checked: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn get_json(url: &str) -> Option<serde_json::Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut r = agent.get(url).header("User-Agent", "Hilt").call().ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let mut s = String::new();
    r.body_mut().as_reader().take(2 * 1024 * 1024).read_to_string(&mut s).ok()?;
    serde_json::from_str(&s).ok()
}

fn steam_name(app: u32) -> Option<String> {
    let v = get_json(&format!("https://store.steampowered.com/api/appdetails?appids={app}&filters=basic&l=english"))?;
    let d = &v[app.to_string()];
    (d["success"] == true).then(|| d["data"]["name"].as_str().map(str::to_string)).flatten()
}

fn query(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// A store search hit only counts if its name is the same game, not just a similar one.
pub fn pick_hit(name: &str, hits: &[(u32, String)]) -> Option<(u32, String)> {
    let want = normalize(name);
    hits.iter().find(|(_, n)| normalize(n) == want).cloned()
}

fn steam_search(name: &str) -> Option<(u32, String)> {
    let v = get_json(&format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US", query(name)))?;
    let hits: Vec<(u32, String)> = v["items"]
        .as_array()?
        .iter()
        .filter(|i| i["type"] == "app")
        .filter_map(|i| Some((i["id"].as_u64()? as u32, i["name"].as_str()?.to_string())))
        .collect();
    pick_hit(name, &hits)
}

/// Cached identity, refreshed when old. `local_id` is the id found in the game folder.
pub fn resolve(cache: &Path, name: &str, local_id: Option<u32>) -> Identity {
    let old: Option<Identity> = fs::read(cache).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(o) = &old {
        let same_ask = o.asked == name && (local_id.is_none() || o.app_id == local_id);
        let age = now().saturating_sub(o.checked);
        let ttl = if o.name.is_some() { FRESH } else { RETRY };
        if same_ask && age < ttl {
            return o.clone();
        }
    }
    let mut id = Identity { app_id: local_id, name: None, asked: name.to_string(), checked: now() };
    match local_id {
        Some(app) => id.name = steam_name(app),
        None => {
            if let Some((app, n)) = steam_search(name) {
                id.app_id = Some(app);
                id.name = Some(n);
            }
        }
    }
    // Offline: keep what we knew before rather than forgetting it.
    if id.name.is_none()
        && let Some(o) = old
        && o.name.is_some()
    {
        return o;
    }
    if let Some(dir) = cache.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(b) = serde_json::to_vec_pretty(&id) {
        let _ = hilt_core::paths::write_atomic(cache, &b);
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_hits_must_be_the_same_game() {
        let hits = vec![(1, "Hollow Knight: Silksong".to_string()), (367520, "Hollow Knight".to_string())];
        assert_eq!(pick_hit("Hollow Knight", &hits).unwrap().0, 367520);
        assert_eq!(pick_hit("HOLLOW KNIGHT™", &hits).unwrap().0, 367520);
        assert!(pick_hit("DIDE", &hits).is_none());
        assert_eq!(query("Dead Island: DE"), "Dead%20Island%3A%20DE");
    }

    #[test]
    #[ignore]
    fn real_steam_lookups() {
        let d = tempfile::tempdir().unwrap();
        let a = resolve(&d.path().join("a.json"), "Hollow Knight", None);
        assert_eq!(a.app_id, Some(367520));
        let b = resolve(&d.path().join("b.json"), "DIDE", Some(383150));
        assert_eq!(b.name.as_deref(), Some("Dead Island Definitive Edition"));
        println!("{a:?}\n{b:?}");
    }
}
