//! Build the game browser exclusively from the user's installed feeds.
use super::{Entry, Loaded, Mirror, Sources, Result, err, mirrors_of, words};
use regex::Regex;
use serde::Serialize;
use std::{collections::HashMap, sync::LazyLock};
use tauri::{Manager, Url};

pub fn publisher_id(input: &str) -> Option<usize> {
    let url = Url::parse(input).ok()?;
    if url.path().ends_with(".json") { return None; }
    match url.host_str()?.trim_start_matches("www.") {
        "steamrip.com" => Some(2), "fitgirl-repacks.site" => Some(5), "online-fix.me" => Some(7),
        "dodi-repacks.site" => Some(3), "freegogpcgames.com" => Some(14), "byxatab.com" => Some(9),
        "rexagames.com" => Some(87), "romsportugues.com" => Some(126), "kaoskrew.org" => Some(6),
        "tiny-repacks.win" => Some(8), "ankergames.net" => Some(103),
        _ => None,
    }
}

// Editorial ordering and public artwork IDs. Availability always comes from local feeds.
const FEATURED: &[(&str, u32)] = &[
    ("Cyberpunk 2077",1091500), ("Red Dead Redemption 2",1174180), ("Elden Ring",1245620),
    ("Ghost of Tsushima",2215430), ("Grand Theft Auto V",271590), ("Hollow Knight",367520),
    ("Sekiro: Shadows Die Twice",814380), ("The Witcher 3: Wild Hunt",292030),
    ("Baldur's Gate 3",1086940), ("Hades",1145360), ("Stardew Valley",413150),
    ("Hollow Knight: Silksong",1030300), ("Death Stranding",1190460), ("Cuphead",268910),
];
static RELEASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)\s+(?:free download\b|[\[(]?(?:v\.?\s*\d+(?:\.\d+)+|build[\s._-]*\d+|multi\d+|from \d+\s*(?:gb|mb)|\d+(?:\.\d+)?\s*gb\b)|\[(?:fitgirl|dodi|repack|steamrip)\b|[–—-]\s*(?:v\d|build\b|update\b|multi\d)|\+\s*\d+\s*dlcs?)"
).unwrap());
static EDITION: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)(?:\s*[:–-]?\s+)(?:ultimate edition|game of the year edition|director[’']s cut)$"
).unwrap());

fn display_name(raw: &str) -> &str {
    let name = raw[..RELEASE.find(raw).map_or(raw.len(), |m| m.start())].trim_end_matches([' ', '-', '–', '—']);
    if name.is_empty() { raw } else { name }
}

pub struct IndexedGame {
    title: String,
    entry: usize,
}
pub type GameIndex = HashMap<String, IndexedGame>;

pub fn index(entries: &[Entry]) -> GameIndex {
    let mut games = GameIndex::new();
    for (i, e) in entries.iter().enumerate() {
        let mut title = display_name(&e.title);
        let base = EDITION.replace(title, "");
        if let Some((featured, _)) = FEATURED.iter().find(|(n, _)| n.eq_ignore_ascii_case(&base)) { title = featured; }
        let key = words(title).join(" ");
        let game = games.entry(key).or_insert_with(|| IndexedGame { title: title.into(), entry: i });
        if e.upload_date > entries[game.entry].upload_date { game.entry = i; }
    }
    games
}

#[derive(Serialize)]
pub struct Choice {
    #[serde(flatten)]
    mirror: Mirror,
    provider: String,
    release: String,
    size: Option<String>,
}
#[derive(Serialize)]
pub struct Game {
    title: String,
    providers: Vec<String>,
    app_id: Option<u32>,
    mirrors: Vec<Choice>,
}

fn browse(sources: &[Loaded], query: &str, recent: bool) -> Vec<Game> {
    let q = words(query);
    let wanted = q.join(" ");
    let mut candidates = HashMap::new();
    for source in sources {
        for (key, game) in &source.games {
            if !q.iter().all(|w| key.split_whitespace().any(|p| p.starts_with(w))) { continue; }
            let date = source.entries[game.entry].upload_date.as_deref().unwrap_or("");
            let latest = candidates.entry(key.as_str()).or_insert(date);
            if date > *latest { *latest = date; }
        }
    }
    let featured: HashMap<_, _> = FEATURED.iter().enumerate().map(|(i,(n,id))| (words(n).join(" "), (i,*id))).collect();
    let mut ordered: Vec<_> = candidates.into_iter().collect();
    ordered.sort_unstable_by_key(|&(key, date)| (
        !wanted.is_empty() && key != wanted, !key.starts_with(&wanted),
        if recent || !q.is_empty() { 0 } else { featured.get(key).map_or(usize::MAX, |f| f.0) },
        if q.is_empty() { 0 } else { key.len() }, std::cmp::Reverse(date), key
    ));
    ordered.into_iter().take(80).map(|(key,_)| {
        let mut result = Game { title: String::new(), providers: vec![], app_id: featured.get(key).map(|f| f.1), mirrors: vec![] };
        for source in sources {
            let Some(game) = source.games.get(key) else { continue };
            let e = &source.entries[game.entry];
            if result.title.is_empty() { result.title.clone_from(&game.title); }
            result.providers.push(source.meta.name.clone());
            result.mirrors.extend(mirrors_of(e).into_iter().map(|mirror| Choice {
                mirror, provider: source.meta.name.clone(), release: e.title.clone(), size: e.file_size.clone(),
            }));
        }
        result
    }).collect()
}

#[tauri::command]
pub async fn browse_download_games(app: tauri::AppHandle, query: String, recent: bool) -> Result<Vec<Game>> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Sources>().with(|list| browse(list, &query, recent))).await.map_err(err)
}

#[tauri::command]
pub async fn download_game_art_id(app: tauri::AppHandle, title: String) -> Result<Option<u32>> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = &app.state::<Sources>().dir.join("identities");
        crate::identity::resolve(&dir.join(super::file_key(&title)), &title, None).app_id
    }).await.map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn publisher_urls_and_release_names() {
        assert_eq!(publisher_id("https://steamrip.com/top-games/"), Some(2));
        assert_eq!(publisher_id("https://fitgirl-repacks.site/page/2/"), Some(5));
        assert_eq!(publisher_id("https://unrelated.com/"), None);
        assert_eq!(display_name("Cyberpunk 2077 Free Download (v2.3)"), "Cyberpunk 2077");
        assert_eq!(display_name("Hollow Knight: Silksong – v1.2.1"), "Hollow Knight: Silksong");
        assert_eq!(display_name("Portal 2"), "Portal 2");
    }
}
