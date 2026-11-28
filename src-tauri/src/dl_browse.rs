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

/// The store name to look artwork up by. Release labels use scene-style dots, build numbers,
/// regions and languages ("(Japan) (En,Ja)"), bundles ("+ Blood Dragon") and edition suffixes;
/// only artwork uses this, the chooser keeps the full label.
pub(crate) fn art_name(title: &str) -> String {
    static ART_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(
        r"(?i)(?:[ .]+v\.?\d|[ .]+(?:repack|multi\d+|build[ ._-]*\d)|\s*\(|\s*\[|\s+\+\s|\s*[:–—-]\s*(?:digital\s+)?(?:deluxe|gold|complete|ultimate|definitive|standard|enhanced|goty|game of the year)\s+edition\b|\s+[–—-]\s+collection$).*"
    ).unwrap());
    let clean = ART_SUFFIX.replace(title.trim(), "");
    let spaced = if !clean.contains(' ') { clean.replace('.', " ") } else { clean.into_owned() };
    spaced.trim().trim_end_matches([':', '-', '–', '—']).trim().to_string()
}

pub(crate) fn display_name(raw: &str) -> &str {
    let name = raw[..RELEASE.find(raw).map_or(raw.len(), |m| m.start())].trim_end_matches([' ', '-', '–', '—']);
    if name.is_empty() { raw } else { name }
}

pub struct IndexedGame {
    title: String,
    /// Every release of this game in the source, newest first: FitGirl's "Digital Deluxe
    /// Edition + Blood Dragon" and Redump's "(Japan)" disc sit under one "Far Cry 3".
    entries: Vec<usize>,
}
pub type GameIndex = HashMap<String, IndexedGame>;

/// The name a release is grouped under: its display name without region tags, bundles,
/// versions or edition suffixes. Falls back to the display name if that would leave nothing.
fn group_name(raw: &str) -> String {
    let shown = display_name(raw);
    let base = art_name(shown);
    let base = if words(&base).is_empty() { shown.to_string() } else { base };
    let base = EDITION.replace(&base, "").into_owned();
    FEATURED.iter().find(|(n, _)| n.eq_ignore_ascii_case(&base)).map_or(base, |(n, _)| n.to_string())
}

pub fn index(entries: &[Entry]) -> GameIndex {
    let mut games = GameIndex::new();
    for (i, e) in entries.iter().enumerate() {
        let title = group_name(&e.title);
        let key = words(&title).join(" ");
        if key.is_empty() { continue; }
        games.entry(key).or_insert_with(|| IndexedGame { title, entries: vec![] }).entries.push(i);
    }
    for g in games.values_mut() {
        g.entries.sort_by(|&a, &b| entries[b].upload_date.cmp(&entries[a].upload_date));
    }
    games
}

/// The console a disc dump is for, read from its archive.org collection ("PS3-Redump-2024-...").
fn platform(e: &Entry) -> Option<String> {
    static COLLECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/download/([A-Za-z0-9]+)-Redump").unwrap());
    e.uris.iter().find_map(|u| COLLECTION.captures(u).map(|c| c[1].to_string()))
}

/// Disc dumps carry a region in brackets ("Far Cry 3 (USA) (En,Fr)"); list PC releases first.
fn disc_dump(release: &str) -> bool {
    static REGION: LazyLock<Regex> = LazyLock::new(|| Regex::new(
        r"(?i)\((?:[^)]*,\s*)?(?:usa|europe|japan|world|asia|korea|russia|germany|france|italy|spain|australia|brazil|china|uk)(?:\s*,[^)]*)?\)"
    ).unwrap());
    REGION.is_match(release)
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

const PAGE_SIZE: usize = 18;

#[derive(Serialize)]
pub struct Shelf {
    total: usize,
    offset: usize,
    games: Vec<Game>,
}

fn browse(sources: &[Loaded], query: &str, recent: bool, provider: Option<&str>, offset: usize) -> Shelf {
    let sources: Vec<_> = sources.iter().filter(|s| provider.is_none_or(|url| s.meta.url == url)).collect();
    let q = words(query);
    let wanted = q.join(" ");
    let mut candidates = HashMap::new();
    for source in &sources {
        for (key, game) in &source.games {
            if !q.iter().all(|w| key.split_whitespace().any(|p| p.starts_with(w))) { continue; }
            let date = source.entries[game.entries[0]].upload_date.as_deref().unwrap_or("");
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
    let total = ordered.len();
    let offset = offset.min(total.saturating_sub(1)) / PAGE_SIZE * PAGE_SIZE;
    let games = ordered.into_iter().skip(offset).take(PAGE_SIZE).map(|(key,_)| {
        let mut result = Game { title: String::new(), providers: vec![], app_id: featured.get(key).map(|f| f.1), mirrors: vec![] };
        for source in &sources {
            let Some(game) = source.games.get(key) else { continue };
            if result.title.is_empty() { result.title.clone_from(&game.title); }
            result.providers.push(source.meta.name.clone());
            for &i in game.entries.iter().take(12) {
                let e = &source.entries[i];
                let release = match platform(e) {
                    Some(p) => format!("{} · {p} disc", e.title),
                    None => e.title.clone(),
                };
                result.mirrors.extend(mirrors_of(e).into_iter().map(|mirror| Choice {
                    mirror, provider: source.meta.name.clone(), release: release.clone(), size: e.file_size.clone(),
                }));
            }
        }
        // PC releases before region-tagged disc dumps; otherwise keep source order.
        result.mirrors.sort_by_key(|c| disc_dump(&c.release));
        if result.mirrors.first().is_some_and(|c| !disc_dump(&c.release))
            && let Some(p) = result.mirrors.first().map(|c| c.provider.clone())
        {
            result.providers.retain(|x| *x != p);
            result.providers.insert(0, p);
        }
        result
    }).collect();
    Shelf { total, offset, games }
}

#[tauri::command]
pub async fn browse_download_games(app: tauri::AppHandle, query: String, recent: bool, provider: Option<String>, offset: Option<usize>) -> Result<Shelf> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Sources>().with(|list| {
        browse(list, &query, recent, provider.as_deref(), offset.unwrap_or_default())
    })).await.map_err(err)
}

#[tauri::command]
pub async fn download_game_banner(app: tauri::AppHandle, title: String, app_id: Option<u32>) -> Result<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let sources = app.state::<Sources>();
        let dir = sources.dir.join("banners");
        let path = dir.join(super::file_key(&title));
        if let Ok(file) = std::fs::read_to_string(&path)
            && std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 604800) {
            return Some(file);
        }
        let spaced = crate::identity::lookup_title(&title);
        let store_name = spaced.as_str();
        let id = app_id.or_else(|| match store_name.to_lowercase().as_str() {
            "asylum" => Some(230210),
            "call of duty: black ops 6" => Some(4384550),
            "cities: skylines" => Some(255710),
            _ => crate::identity::resolve(&dir.join("ids").join(super::file_key(store_name)), store_name, None).app_id,
        })?;
        let response = crate::identity::get_json(&format!("https://store.steampowered.com/api/appdetails?appids={id}&filters=basic&l=english"))?;
        let url = response[id.to_string()]["data"]["header_image"].as_str()?;
        let parsed = Url::parse(url).ok()?;
        if parsed.scheme() != "https" || !parsed.host_str()?.ends_with(".steamstatic.com") { return None; }
        let _ = hilt_core::paths::write_atomic(&path, url.as_bytes());
        Some(url.to_string())
    }).await.map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Source;
    #[test]
    fn filtered_pages_cover_the_catalog() {
        let source = |url: &str, n: usize| {
            let entries: Vec<Entry> = (0..n).map(|i| serde_json::from_value(
                serde_json::json!({ "title": format!("Game {i}") })
            ).unwrap()).collect();
            Loaded { games: index(&entries), entries, meta: Source {
                url: url.into(), name: url.into(), count: n, fetched: 0,
            }}
        };
        let sources = [source("first", 101), source("second", 20)];
        let mut titles = std::collections::HashSet::new();
        for offset in (0..101).step_by(PAGE_SIZE) {
            let page = browse(&sources, "game", false, Some("first"), offset);
            assert_eq!((page.total, page.offset), (101, offset));
            for game in page.games {
                assert_eq!(game.providers, ["first"]);
                assert!(titles.insert(game.title));
            }
        }
        assert_eq!(titles.len(), 101);
        assert_eq!(browse(&sources, "", true, Some("second"), 999).offset, 18);
        assert_eq!(browse(&sources, "", false, None, 0).total, 101);
        assert_eq!(browse(&sources, "missing", false, Some("first"), 0).total, 0);
    }
    #[test]
    fn publisher_urls_and_release_names() {
        assert_eq!(publisher_id("https://steamrip.com/top-games/"), Some(2));
        assert_eq!(publisher_id("https://fitgirl-repacks.site/page/2/"), Some(5));
        assert_eq!(publisher_id("https://unrelated.com/"), None);
        assert_eq!(display_name("Cyberpunk 2077 Free Download (v2.3)"), "Cyberpunk 2077");
        assert_eq!(display_name("Hollow Knight: Silksong – v1.2.1"), "Hollow Knight: Silksong");
        assert_eq!(display_name("Portal 2"), "Portal 2");
        assert_eq!(art_name("Far Cry 3 (Japan) (En,Ja)"), "Far Cry 3");
        assert_eq!(art_name("Far Cry 3: Digital Deluxe Edition + Blood Dragon"), "Far Cry 3");
        assert_eq!(art_name("Far Cry 3 + Far Cry 4 - Double Pack (Russia) (En,Pl,Ru)"), "Far Cry 3");
        assert_eq!(art_name("Cities.Skylines.v1.17-RePack"), "Cities Skylines");
        assert_eq!(art_name("Hollow Knight: Silksong"), "Hollow Knight: Silksong");
        assert_eq!(art_name("Dead Island Definitive Edition"), "Dead Island Definitive Edition");
        assert_eq!(group_name("Far Cry 3: Digital Deluxe Edition + Blood Dragon v1.05/v1.02 + All DLCs"), "Far Cry 3");
        assert_eq!(group_name("Far Cry 3 (Japan) (En,Ja)"), "Far Cry 3");
        assert_eq!(group_name("Far Cry 3: Blood Dragon"), "Far Cry 3: Blood Dragon");
        assert_eq!(group_name("Hollow Knight: Silksong – v1.2.1"), "Hollow Knight: Silksong");
        assert!(disc_dump("Far Cry 3 (Europe, Asia) (En,Pl,Ru)"));
        assert!(disc_dump("Far Cry 3 (USA) (En,Fr,Es,Pt)"));
        assert!(!disc_dump("Far Cry 3: Digital Deluxe Edition + Blood Dragon v1.05"));
    }
}
