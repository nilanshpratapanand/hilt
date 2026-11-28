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
    #[serde(default)]
    pub lookup_version: u8,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub(crate) fn get_json(url: &str) -> Option<serde_json::Value> {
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

/// Use the installation title when its words or initials explain the executable stem.
pub fn installation_title(exe: &Path) -> Option<String> {
    let stem = exe.file_stem()?.to_str()?.to_lowercase();
    let mut key = stem.as_str();
    for suffix in ["-win64-shipping", "-win32-shipping", "_x64", "launcher"] {
        key = key.strip_suffix(suffix).unwrap_or(key).trim_end_matches(['-', '_', ' ']);
    }
    for folder in exe.ancestors().skip(1).take(4) {
        let title = folder.file_name()?.to_str()?.replace(['_', '.'], " ");
        let words = normalize(&title);
        if matches!(words.as_str(), "bin" | "binaries" | "win64" | "win32" | "x64" | "x86") {
            continue;
        }
        // Keep sequel numbers whole, including multi-character Roman numerals.
        let abbreviate = |roman: bool| {
            title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|word| {
                let normalized = normalize(word);
                if normalized.bytes().all(|b| b.is_ascii_digit()) {
                    if roman { word.to_lowercase() } else { normalized }
                } else {
                    word.chars().take(1).collect::<String>().to_lowercase()
                }
            }).collect::<String>()
        };
        let compact = normalize(key).replace(' ', "");
        if !compact.is_empty() && (compact == words.replace(' ', "") ||
            (compact.len() >= 3 && (compact == abbreviate(false) || compact == abbreviate(true)))) {
            return Some(title);
        }
        break;
    }
    None
}

pub fn lookup_title(title: &str) -> String {
    static PROVIDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)[\s._–—-]+(?:ankergames|fitgirl(?:[ -]repacks?)?|steamrip|dodi(?:[ -]repacks?)?)$").unwrap()
    });
    static BUILD_LABEL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\s+[–—-]\s*v\s*\d+[\d.]*\s*/?\s*$").unwrap()
    });
    let title = BUILD_LABEL.replace(title.trim(), "");
    let base = PROVIDER.replace(&title, "");
    let clean = crate::dl_sources::browse::art_name(&base);
    clean.split(['–', '—']).flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ")
}

// Standalone releases that Steam search omits after delisting or renaming.
fn legacy_app(name: &str) -> Option<u32> {
    match normalize(name).as_str() {
        "grand theft auto 5" | "grand theft auto 5 legacy" => Some(271590),
        "hitman" => Some(236870),
        "hitman 2" => Some(863550),
        "hitman 3" => Some(1659040),
        _ => None,
    }
}

fn steam_search(name: &str) -> Option<(u32, String)> {
    let wanted = normalize(name).replace(" the definitive edition", " definitive edition");
    let term = wanted.strip_suffix(" definitive edition").unwrap_or(name);
    let v = get_json(&format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US", query(term)))?;
    let hits: Vec<(u32, String)> = v["items"]
        .as_array()?
        .iter()
        .filter(|i| i["type"] == "app")
        .filter_map(|i| Some((i["id"].as_u64()? as u32, i["name"].as_str()?.to_string())))
        .collect();
    pick_hit(name, &hits).or_else(|| {

        hits.into_iter().find(|(_, title)| {
            let key = normalize(title).replace(" the definitive edition", " definitive edition");
            key == wanted || key.strip_suffix(" definitive edition") == Some(wanted.as_str())
        })
    })
}

/// Cached identity, refreshed when old. `local_id` is the id found in the game folder.
pub fn resolve(cache: &Path, name: &str, local_id: Option<u32>) -> Identity {
    let local_id = local_id.or_else(|| legacy_app(name));
    let old: Option<Identity> = fs::read(cache).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(o) = &old {
        let same_ask = o.asked == name && (local_id.is_none() || o.app_id == local_id);
        let age = now().saturating_sub(o.checked);
        let ttl = if o.name.is_some() { FRESH } else { RETRY };
        if same_ask && age < ttl && (o.app_id.is_some() || o.lookup_version == 2) {
            return o.clone();
        }
    }
    let mut id = Identity { app_id: local_id, name: None, asked: name.to_string(), checked: now(), lookup_version: 2 };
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
        && o.asked == name && local_id.is_none_or(|app| o.app_id == Some(app))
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
    fn launcher_names_match_installation_titles() {
        for exe in ["Grand Theft Auto V/GTAVLauncher.exe", "Grand Theft Auto V/GTA5.exe",
                    "Grand Theft Auto V/Binaries/Win64/GTAV-Win64-Shipping.exe"] {
            assert_eq!(installation_title(Path::new(exe)).as_deref(), Some("Grand Theft Auto V"));
        }
        assert_eq!(installation_title(Path::new("Grand Theft Auto IV/GTAIV.exe")).as_deref(), Some("Grand Theft Auto IV"));
        assert_eq!(installation_title(Path::new("Grand Theft Auto IV/GTA5.exe")), None);
        assert_eq!(installation_title(Path::new("Games/Launcher.exe")), None);
    }

    #[test]
    fn search_hits_must_be_the_same_game() {
        assert_eq!(lookup_title("Far Cry 4 AnkerGames"), "Far Cry 4");
        assert_eq!(lookup_title("Far Cry 3 – Blood Dragon"), "Far Cry 3 Blood Dragon");
        assert_eq!(legacy_app("Grand Theft Auto V"), Some(271590));
        assert_eq!(legacy_app("Grand Theft Auto V Enhanced"), None);
        assert_eq!(legacy_app("HITMAN 2"), Some(863550));
        assert_eq!(legacy_app("Hitman 2: Silent Assassin"), None);
        let hits = vec![(1, "Hollow Knight: Silksong".to_string()), (367520, "Hollow Knight".to_string())];
        assert_eq!(pick_hit("Hollow Knight", &hits).unwrap().0, 367520);
        assert_eq!(pick_hit("HOLLOW KNIGHT™", &hits).unwrap().0, 367520);
        assert!(pick_hit("DIDE", &hits).is_none());
        assert_eq!(query("Dead Island: DE"), "Dead%20Island%3A%20DE");
    }

    #[test]
    #[ignore]
    fn real_banner_identities() {
        let d = tempfile::tempdir().unwrap();
        for (name, expected) in [
            ("Don't Starve Together – V 763928 /", 322330), ("Grand Theft Auto San Andreas Definitive Edition", 1547000),
            ("Far Cry 4 AnkerGames", 298110), ("Far Cry 3 – Blood Dragon", 233270),
            ("HITMAN", 236870), ("HITMAN 2", 863550), ("HITMAN 3", 1659040), ("Hitman GO", 427820),
        ] {
            let title = lookup_title(name);
            assert_eq!(resolve(&d.path().join(expected.to_string()), &title, None).app_id, Some(expected), "{name}");
        }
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
