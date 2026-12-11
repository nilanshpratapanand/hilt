//! Download sources in Hydra's JSON format, added by the user.
//!   { "name": "...", "downloads": [ { "title", "uris": [..], "uriGroups"?: [[..]], "fileSize", "uploadDate" } ] }
//! Hilt ships with no sources. Each entry's uris are alternatives for the same release;
//! a uriGroup is one release split into parts on one host.

use crate::{
    download_speed,
    download_tools::{Result, err},
    downloads::DownloadFile,
    hosters::{self, Kind},
};
use hilt_core::paths;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::PathBuf,
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State, Url};

#[path = "dl_browse.rs"]
pub mod browse;
#[path = "source_pack.rs"] pub(crate) mod pack;

const MAX_FEED: u64 = 256 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Entry {
    pub title: String,
    #[serde(default)]
    pub uris: Vec<String>,
    #[serde(default, rename = "uriGroups")]
    pub uri_groups: Vec<Vec<String>>,
    #[serde(default, rename = "fileSize")]
    pub file_size: Option<String>,
    #[serde(default, rename = "uploadDate")]
    pub upload_date: Option<String>,
    /// The release's page, when the source names it (FitGirl feeds: `repackLinkSource`;
    /// AnkerGames: a link in `descriptionHtml`). Folded into `uris` by `tidy`, never stored.
    #[serde(default, rename = "repackLinkSource", skip_serializing)]
    page: Option<String>,
    #[serde(default, rename = "descriptionHtml", skip_serializing)]
    description_html: Option<String>,
}

/// Hosts that serve web pages about a download rather than the file: torrent index pages and
/// paste sites (FitGirl's pastes are encrypted in the browser).
const NOT_FILES: &[&str] = &["1337x.to", "1337x.st", "1337x.gd", "tapochek.net", "rutor.info", "rutor.is", "rutor.org",
    "pastefg.hermietkreeft.site", "paste.fitgirl-repacks.site", "privatebin.net"];

fn tidy(mut e: Entry) -> Entry {
    let page = e.page.take().or_else(|| {
        let html = e.description_html.as_deref()?;
        let (_, rest) = html.split_once("href=\"")?;
        rest.split_once('"').map(|(href, _)| href.to_string())
    });
    e.description_html = None;
    let page = page.filter(|p| Url::parse(p).is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host().is_some()));
    let keep = |u: &String| {
        if u.starts_with("magnet:") { return true; }
        let host = Url::parse(u).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase)).unwrap_or_default();
        !NOT_FILES.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
    };
    e.uris.retain(keep);
    for g in &mut e.uri_groups {
        g.retain(keep);
    }
    e.uri_groups.retain(|g| !g.is_empty());
    if let Some(p) = page && !e.uris.contains(&p) {
        e.uris.push(p);
    }
    e
}

#[derive(Deserialize)]
struct Feed {
    #[serde(default)]
    name: Option<String>,
    downloads: Vec<Entry>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    pub url: String,
    pub name: String,
    pub count: usize,
    pub fetched: u64,
}

struct Loaded {
    meta: Source,
    entries: Vec<Entry>,
    games: browse::GameIndex,
}

pub struct Sources {
    dir: PathBuf,
    list: Mutex<Option<Vec<Loaded>>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn file_key(url: &str) -> String {
    // FNV-1a, enough to name a cache file.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}.json")
}

impl Sources {
    pub fn new(dir: PathBuf) -> Self {
        Sources { dir, list: Mutex::new(None) }
    }
    fn index(&self) -> PathBuf {
        self.dir.join("index.json")
    }
    fn metas(&self) -> Result<Vec<Source>> {
        match fs::read(self.index()) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(err),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(err(e)),
        }
    }
    fn with<T>(&self, f: impl FnOnce(&mut Vec<Loaded>) -> T) -> T {
        let mut guard = self.list.lock().unwrap();
        let list = guard.get_or_insert_with(Vec::new);
        if let Ok(metas) = self.metas() {
            list.retain(|item| metas.iter().any(|m| m == &item.meta));
            for meta in metas {
                if list.iter().any(|item| item.meta == meta) { continue; }
                if let Some(entries) = fs::read(self.dir.join(file_key(&meta.url))).ok()
                    .and_then(|b| serde_json::from_slice::<Vec<Entry>>(&b).ok()) {
                    list.push(Loaded { games: browse::index(&entries), meta, entries });
                }
            }
        }
        f(list)
    }
    fn lock_index(&self) -> Result<fs::File> {
        fs::create_dir_all(&self.dir).map_err(err)?;
        let file = fs::File::options().create(true).truncate(false).read(true).write(true)
            .open(self.dir.join("sources.lock")).map_err(err)?;
        file.lock().map_err(err)?;
        Ok(file)
    }
    fn persist(&self, metas: &[Source]) -> Result<()> {
        paths::write_atomic(&self.index(), &serde_json::to_vec_pretty(metas).map_err(err)?).map_err(err)
    }
    fn save_feed(&self, url: &str, name: Option<String>, entries: Vec<Entry>) -> Result<Source> {
        let meta = Source { name: name.unwrap_or_else(|| host_name(url)), count: entries.len(), fetched: now(), url: url.to_owned() };
        self.with(|list| -> Result<()> {
            let _lock = self.lock_index()?;
            let mut metas = self.metas()?;
            self.store(url, &entries)?;
            metas.retain(|m| m.url != url);
            metas.push(meta.clone());
            self.persist(&metas)?;
            list.retain(|entry| entry.meta.url != url);
            list.push(Loaded { games: browse::index(&entries), meta: meta.clone(), entries });
            Ok(())
        })?;
        Ok(meta)
    }
    fn store(&self, url: &str, entries: &[Entry]) -> Result<()> {
        fs::create_dir_all(&self.dir).map_err(err)?;
        paths::write_atomic(&self.dir.join(file_key(url)), &serde_json::to_vec(entries).map_err(err)?).map_err(err)
    }
    pub(crate) fn remove_source(&self, url: &str) -> Result<()> {
        self.with(|list| {
            let _lock = self.lock_index()?;
            let mut metas = self.metas()?;
            metas.retain(|m| m.url != url);
            self.persist(&metas)?;
            list.retain(|s| s.meta.url != url);
            let _ = fs::remove_file(self.dir.join(file_key(url)));
            Ok(())
        })
    }
}

/// Every http(s) link in pasted text (one per line, or separated by spaces/commas).
pub fn links_in(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '"' || c == '\'' || c == '<' || c == '>' || c == '(' || c == '[')
        .map(|s| s.trim_end_matches([')', ']', '.']))
        .flat_map(|s| {
            let mut urls = Vec::new();
            if let Ok(link) = Url::parse(s) {
                match link.scheme() {
                    "http" | "https" => urls.push(s.to_owned()),
                    "hydralauncher" if link.host_str() == Some("install-source") => {
                        for (_, value) in link.query_pairs().filter(|(key, _)| key == "urls") {
                            urls.extend(value.split(',').map(str::to_owned));
                        }
                    }
                    _ => {}
                }
            }
            urls
        })
        .filter(|s| Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "https" | "http") && u.host().is_some()))
        .filter(|s| seen.insert(s.clone()))
        .collect()
}

/// Parse a feed and drop entries with nothing downloadable.
pub fn parse(bytes: &[u8]) -> Result<(Option<String>, Vec<Entry>)> {
    let feed: Feed = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).map_err(|_| "Not a download source (expected Hydra's JSON format with a \"downloads\" list).".to_string())?;
    let entries: Vec<Entry> = feed
        .downloads
        .into_iter()
        .map(tidy)
        .filter(|e| !e.title.trim().is_empty() && (e.uris.iter().any(|u| !u.is_empty()) || e.uri_groups.iter().any(|g| !g.is_empty())))
        .collect();
    if entries.is_empty() {
        return Err("This source has no downloads in it.".into());
    }
    Ok((feed.name.filter(|n| !n.trim().is_empty()), entries))
}

fn fetch(url: &str) -> Result<(Option<String>, Vec<Entry>)> {
    let parsed = Url::parse(url).map_err(err)?;
    if parsed.scheme() == "file" {
        let path = parsed.to_file_path().map_err(|_| "Invalid source file path.")?;
        if let Some(result) = pack::load(&path) { return result; }
        return read_feed(fs::File::open(path).map_err(err)?);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_global(Some(Duration::from_secs(600)))
        .user_agent("Hilt")
        .build()
        .into();
    let mut resp = agent.get(url).header("Accept", "application/json").call().map_err(|e| match e {
        ureq::Error::StatusCode(403) => "The source refused the background request (403). Open the source in your browser, save its JSON, then use Import JSON.".to_owned(),
        e => e.to_string(),
    })?;
    read_feed(resp.body_mut().as_reader())
}

fn read_feed(reader: impl Read) -> Result<(Option<String>, Vec<Entry>)> {
    let mut bytes = Vec::new();
    reader.take(MAX_FEED + 1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64 > MAX_FEED {
        return Err("Source is larger than 256 MiB.".into());
    }
    parse(&bytes)
}

fn host_name(url: &str) -> String {
    Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_else(|| url.into())
}

#[derive(Serialize)]
pub struct AddReport {
    added: Vec<Source>,
    failed: Vec<(String, String)>,
}

fn add_many(st: &Sources, urls: Vec<String>, replace: bool) -> AddReport {
    // A local pack may name older, shorter copies of its catalogue that it supersedes. Drop
    // those first: otherwise a search shows a stale AnkerGames/FitGirl list next to the full
    // one, and the game the user is looking for can appear to be missing.
    let current: Vec<Source> = st.with(|l| l.iter().map(|s| s.meta.clone()).collect());
    let mut superseded: Vec<String> = Vec::new();
    for url in &urls {
        if let Some(aliases) = pack::replaces(url) {
            for meta in &current {
                if meta.url != *url && aliases.iter().any(|a| meta.url.contains(a.as_str())) {
                    superseded.push(meta.url.clone());
                }
            }
        }
    }
    superseded.sort();
    superseded.dedup();
    for url in superseded { let _ = st.remove_source(&url); }

    let existing: HashSet<String> = st.with(|l| l.iter().map(|s| s.meta.url.clone()).collect());
    let todo: Vec<String> = urls.into_iter().filter(|u| replace || !existing.contains(u)).collect();
    let mut report = AddReport { added: Vec::new(), failed: Vec::new() };
    for batch in todo.chunks(4) {
        thread::scope(|scope| {
            let jobs: Vec<_> = batch.iter().map(|url| (url, scope.spawn(move || fetch(url)))).collect();
            for (url, job) in jobs {
                let result = job.join().unwrap_or_else(|_| Err("Stopped while reading the feed.".into()))
                    .and_then(|(name, entries)| {
                        st.save_feed(url, name, entries)
                    });
                match result {
                    Ok(meta) => report.added.push(meta),
                    Err(error) => report.failed.push((url.clone(), error)),
                }
            }
        });
    }
    report
}

#[tauri::command]
pub fn download_sources(st: State<'_, Sources>) -> Vec<Source> {
    st.with(|l| l.iter().map(|s| s.meta.clone()).collect())
}

#[tauri::command]
pub async fn add_download_sources(app: tauri::AppHandle, text: String) -> Result<AddReport> {
    let urls = links_in(&text);
    if urls.is_empty() {
        return Err("Paste at least one source link (https://…/something.json).".into());
    }
    tauri::async_runtime::spawn_blocking(move || add_many(&app.state::<Sources>(), urls, false)).await.map_err(err)
}

#[tauri::command]
pub async fn import_source_files(app: tauri::AppHandle, paths: Vec<PathBuf>) -> Result<AddReport> {
    let urls = paths.into_iter().map(|p| {
        if !p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            return Err("Choose a JSON source file.".to_string());
        }
        Url::from_file_path(p).map(|u| u.to_string()).map_err(|_| "Invalid source path.".to_string())
    }).collect::<Result<Vec<_>>>()?;
    tauri::async_runtime::spawn_blocking(move || add_many(&app.state::<Sources>(), urls, true)).await.map_err(err)
}

#[tauri::command]
pub async fn refresh_download_sources(app: tauri::AppHandle) -> Result<AddReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<Sources>();
        let urls = st.with(|l| l.iter().map(|s| s.meta.url.clone()).collect());
        add_many(&st, urls, true)
    })
    .await
    .map_err(err)
}

#[tauri::command]
pub fn remove_download_source(st: State<'_, Sources>, url: String) -> Result<()> {
    st.remove_source(&url)
}

#[derive(Serialize, Clone)]
pub struct Mirror {
    /// Host name shown to the user.
    host: String,
    kind: Kind,
    uris: Vec<String>,
}

#[derive(Serialize)]
pub struct Hit {
    title: String,
    source: String,
    size: Option<String>,
    date: Option<String>,
    mirrors: Vec<Mirror>,
}

pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

pub fn mirrors_of(e: &Entry) -> Vec<Mirror> {
    let mut out: Vec<Mirror> = Vec::new();
    for u in e.uris.iter().filter(|u| !u.is_empty()) {
        // A single part is not an alternative to the complete archive.
        if e.uri_groups.iter().any(|g| g.len() > 1 && g.contains(u)) {
            continue;
        }
        let (kind, host) = hosters::classify(u);
        out.push(Mirror { host, kind, uris: vec![u.clone()] });
    }
    for g in e.uri_groups.iter().filter(|g| !g.is_empty()) {
        let (kind, host) = hosters::classify(&g[0]);
        out.push(Mirror { host, kind, uris: g.clone() });
    }
    out
}

/// Ranked search. Every query word must appear in the title.
pub fn search_in<'a>(sources: impl Iterator<Item = (&'a str, &'a [Entry])>, query: &str, limit: usize) -> Vec<Hit> {
    let q = words(query);
    let mut hits = Vec::new();
    for (name, entries) in sources {
        for e in entries {
            let t = if q.is_empty() { Vec::new() } else { words(&e.title) };
            if !q.iter().all(|w| t.iter().any(|x| x.starts_with(w.as_str()))) {
                continue;
            }
            // Titles that start with the query and are short rank first.
            let exact = q.iter().zip(t.iter()).take_while(|(a, b)| a == b).count() as i64;
            let score = exact * 1000 - e.title.chars().count() as i64;
            hits.push((score, e, name));
        }
    }
    if q.is_empty() {
        hits.sort_by(|a, b| b.1.upload_date.cmp(&a.1.upload_date));
    } else {
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.upload_date.cmp(&a.1.upload_date)));
    }
    hits.into_iter().take(limit).map(|(_, e, name)| Hit { title: e.title.clone(), source: name.into(), size: e.file_size.clone(), date: e.upload_date.clone(), mirrors: mirrors_of(e) }).collect()
}

#[tauri::command]
pub async fn search_downloads(app: tauri::AppHandle, query: String) -> Result<Vec<Hit>> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<Sources>();
        st.with(|l| search_in(l.iter().map(|s| (s.meta.name.as_str(), s.entries.as_slice())), &query, 80))
    })
    .await
    .map_err(err)
}

#[derive(Serialize)]
pub struct Probe {
    host: String,
    kind: Kind,
    /// Bytes per second measured on a 1 MiB sample. None for torrents and failed links.
    speed: Option<u64>,
    size: Option<u64>,
    /// Ready-to-queue files (names read from the server).
    files: Vec<DownloadFile>,
    error: Option<String>,
}

fn fitgirl_parts(page: &Url, html: &str) -> Result<Vec<DownloadFile>> {
    let document = scraper::Html::parse_document(html);
    let selector = scraper::Selector::parse("a[href]").expect("valid anchor selector");
    let anchors = document
        .select(&selector)
        .filter_map(|a| {
            let url = page.join(a.value().attr("href")?).ok()?;
            if url.scheme() != "https"
                || url.port().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
                || !matches!(
                    url.host_str(),
                    Some(
                        "fuckingfast.net"
                            | "fuckingfast.co"
                            | "www.fuckingfast.net"
                            | "www.fuckingfast.co"
                    )
                )
            {
                return None;
            }
            Some((url.to_string(), a.text().collect::<String>()))
        })
        .collect::<Vec<_>>();
    if anchors.len() > 5000 {
        return Err("This page exceeds the 5,000-link limit. Open it to choose files.".into());
    }
    let list = crate::parts::page_files_with_minimum(page, &anchors, 1).ok_or(
        "No multipart FuckingFast download was found. Use Open page to inspect the links.",
    )?;
    let mut files = Vec::new();
    for set in list.sets {
        if let Some(message) = set.missing {
            return Err(message);
        }
        for part in set.parts {
            files.push(DownloadFile {
                name: part.name,
                urls: vec![part.url],
                referer: Some(page.to_string()),
            });
        }
    }
    for extra in list.extras {
        files.push(DownloadFile {
            name: extra.name,
            urls: vec![extra.url],
            referer: Some(page.to_string()),
        });
    }
    Ok(files)
}

#[tauri::command]
pub async fn fitgirl_files(uri: String) -> Result<Vec<DownloadFile>> {
    tauri::async_runtime::spawn_blocking(move || {
        let page = Url::parse(&uri).map_err(err)?;
        if page.scheme() != "https"
            || !matches!(
                page.host_str(),
                Some("fitgirl-repacks.site" | "www.fitgirl-repacks.site")
            )
            || page.port().is_some()
            || !page.username().is_empty()
            || page.password().is_some()
        {
            return Err("Expected an HTTPS FitGirl catalog page.".into());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(25)))
            .max_redirects(0)
            .build()
            .into();
        let mut response = agent.get(page.as_str()).call().map_err(err)?;
        if !response.status().is_success() {
            return Err("The catalog page moved. Use Open page to check it.".into());
        }
        let html = response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(err)?;
        fitgirl_parts(&page, &html)
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
#[test]
fn catalog_download_orders_parts_and_refuses_gaps() {
    let page = Url::parse("https://fitgirl-repacks.site/example/").unwrap();
    let html = r#"<a href="https://fuckingfast.net/b">Demo.part2.rar</a>
        <a href="https://example.org/c">Demo.part3.rar</a>
        <a href="https://fuckingfast.net/a">Demo.part1.rar</a>
        <a href="https://fuckingfast.net/a">Demo.part1.rar</a>"#;
    let files = fitgirl_parts(&page, html).unwrap();
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["Demo.part1.rar", "Demo.part2.rar"]
    );
    assert!(fitgirl_parts(&page, &html.replace("part2", "part3")).is_err());
}

fn probe_one(m: &Mirror) -> Probe {
    let mut p = Probe { host: m.host.clone(), kind: m.kind, speed: None, size: None, files: Vec::new(), error: None };
    if m.kind == Kind::Torrent {
        p.files = vec![DownloadFile { name: "torrent".into(), urls: vec![m.uris[0].clone()], referer: None }];
        return p;
    }
    if m.kind == Kind::Unsupported {
        p.error = Some(format!("{} needs a browser. Hilt can't fetch it directly.", m.host));
        return p;
    }
    let mut total = 0u64;
    for (i, uri) in m.uris.iter().enumerate() {
        // Source groups usually publish archive filenames. Only the first part is
        // measured. Resolve each remaining page when its turn in the queue arrives.
        if i > 0 && let Some(name) = hosters::url_name(uri).or_else(|| {
            let page = Url::parse(uri).ok()?;
            let fragment = page.fragment()?;
            hosters::url_name(&format!("https://filename.invalid/{fragment}"))
        }) {
            p.files.push(DownloadFile { name: hosters::safe_name(&name), urls: vec![uri.clone()], referer: None });
            continue;
        }
        let (direct, referer) = match hosters::resolve(uri) {
            Ok(r) => r,
            Err(e) => {
                p.error = Some(e);
                return p;
            }
        };
        let (name, size) = match hosters::inspect(&direct, referer.as_deref()) {
            Ok(x) => x,
            Err(e) => {
                p.error = Some(e);
                return p;
            }
        };
        if i == 0 {
            p.speed = download_speed::sample(&direct, referer.as_deref());
            if p.speed.is_none() {
                p.error = Some("The server didn't send any data.".into());
            }
        }
        total += size.unwrap_or(0);
        let name = hosters::safe_name(&name.unwrap_or_else(|| format!("part{}.bin", i + 1)));
        // Keep the host's page link: hoster links are unlocked again when the download starts.
        p.files.push(DownloadFile { name, urls: vec![uri.clone()], referer });
    }
    // Duplicate names in a group (some hosts name every part "file") get numbered.
    let mut seen = HashSet::new();
    for (i, f) in p.files.iter_mut().enumerate() {
        if !seen.insert(f.name.to_lowercase()) {
            f.name = format!("{}.{}", i + 1, f.name);
        }
    }
    p.size = (total > 0 && m.uris.len() == 1).then_some(total);
    p
}

#[derive(Serialize)]
pub struct Probes {
    probes: Vec<Probe>,
    /// Index of the mirror Hilt recommends: fastest measured HTTP mirror, else a torrent.
    recommended: Option<usize>,
}

pub fn recommend(p: &[(Kind, Option<u64>, bool)]) -> Option<usize> {
    p.iter()
        .enumerate()
        .filter(|(_, (_, s, ok))| *ok && s.is_some())
        .max_by_key(|(_, (_, s, _))| *s)
        .map(|(i, _)| i)
        .or_else(|| p.iter().position(|(k, _, ok)| *k == Kind::Torrent && *ok))
}

#[tauri::command]
pub async fn probe_mirrors(mirrors: Vec<serde_json::Value>) -> Result<Probes> {
    let mirrors: Vec<Mirror> = mirrors
        .into_iter()
        .map(|v| {
            let uris: Vec<String> = v["uris"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            let (kind, host) = hosters::classify(uris.first().map(String::as_str).unwrap_or(""));
            Mirror { host, kind, uris }
        })
        .filter(|m| !m.uris.is_empty())
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
        let mut probes = Vec::new();
        for batch in mirrors.chunks(6) {
            thread::scope(|s| {
                let js: Vec<_> = batch.iter().map(|m| s.spawn(move || probe_one(m))).collect();
                for j in js {
                    probes.push(j.join().unwrap());
                }
            });
        }
        let keys: Vec<_> = probes.iter().map(|p| (p.kind, p.speed, p.error.is_none() && !p.files.is_empty())).collect();
        Probes { recommended: recommend(&keys), probes }
    })
    .await
    .map_err(err)
}

#[cfg(test)]
mod tests {
    #[test]
    fn feeds_get_release_pages_and_lose_dead_links() {
        let feed = br##"{"name":"Fitgirl","downloads":[
          {"title":"#BLUD","repackLinkSource":"https://fitgirl-repacks.site/blud/","uris":[
            "https://1337x.to/torrent/6258219/BLUD/","magnet:?xt=urn:btih:abc","https://pastefg.hermietkreeft.site/?x#y",
            "https://fuckingfast.co/a#BLUD.part1.rar"]},
          {"title":"Only torrent","repackLinkSource":"https://fitgirl-repacks.site/only/","uris":["magnet:?xt=urn:btih:def"]},
          {"title":"Police Chief Simulator","uris":["https://datanodes.to/y6/P.zip"],
           "descriptionHtml":"<a href=\"https://ankergames.net/game/police-chief-simulator\">Website</a>"},
          {"title":"Other","uris":["magnet:?xt=urn:btih:keep"]}
        ]}"##;
        let (_, e) = parse(feed).unwrap();
        assert_eq!(e[0].uris, ["magnet:?xt=urn:btih:abc", "https://fuckingfast.co/a#BLUD.part1.rar", "https://fitgirl-repacks.site/blud/"]);
        assert_eq!(e[1].uris, ["magnet:?xt=urn:btih:def", "https://fitgirl-repacks.site/only/"]);
        assert_eq!(e[2].uris, ["https://datanodes.to/y6/P.zip", "https://ankergames.net/game/police-chief-simulator"]);
        // Magnets from other sources stay.
        assert_eq!(e[3].uris, ["magnet:?xt=urn:btih:keep"]);
        assert_eq!(crate::hosters::classify("https://fitgirl-repacks.site/blud/").1, "FitGirl page");
        // Stored entries don't carry the raw fields.
        assert!(!serde_json::to_string(&e[2]).unwrap().contains("descriptionHtml"));
    }

    /// The AnkerGames catalogue publishes no links at all: every entry carries only a
    /// `descriptionHtml` anchor to the game's page. That page is the only way to reach the
    /// download, so it must survive tidying *and* be searchable. Regression for "Call of Duty
    /// World at War" (2,243-entry feed) missing from Hilt while present on ankergames.net.
    #[test]
    fn entry_with_only_a_page_link_is_searchable() {
        let feed = br#"{"downloads":[
          {"title":"Call of Duty World at War - V 1.7 / Build 252004","uris":[],"fileSize":"8 GB",
           "uploadDate":"2026-09-05T09:44:04Z",
           "descriptionHtml":"<a href=\"https://ankergames.net/game/call-of-duty-world-at-war\">Website with instructions for launching the game</a>"}
        ]}"#;
        let (_, e) = parse(feed).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].uris, ["https://ankergames.net/game/call-of-duty-world-at-war"]);
        let hits = search_in([("Anker", e.as_slice())].into_iter(), "call of duty world at war", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].size.as_deref(), Some("8 GB"));
        assert_eq!(hits[0].mirrors.len(), 1);
        assert_eq!(hits[0].mirrors[0].host, "AnkerGames page");
        assert_eq!(hits[0].mirrors[0].uris, ["https://ankergames.net/game/call-of-duty-world-at-war"]);
    }

    use super::*;
    const FEED: &str = r#"{"name":"Test feed","downloads":[
      {"title":"Hollow Knight v1.5","uris":["https://pixeldrain.com/u/abc","magnet:?xt=urn:btih:123"],"fileSize":"1.2 GB","uploadDate":"2026-01-02T00:00:00Z"},
      {"title":"Hollow Knight Silksong","uris":["https://a.example/p1.rar","https://a.example/p2.rar"],"uriGroups":[["https://a.example/p1.rar","https://a.example/p2.rar"]],"fileSize":"7 GB","uploadDate":"2026-09-04"},
      {"title":"Empty","uris":[]},
      {"title":"Celeste","uris":["https://gofile.io/d/x"]}]}"#;

    #[test]
    fn parses_feed_and_drops_empty() {
        let (name, e) = parse(FEED.as_bytes()).unwrap();
        assert_eq!(name.as_deref(), Some("Test feed"));
        assert_eq!(e.len(), 3);
        assert!(parse(b"{\"downloads\":[]}").is_err());
        assert!(parse(b"<html>").is_err());
    }
    #[test]
    fn groups_replace_their_individual_parts() {
        let (_, e) = parse(FEED.as_bytes()).unwrap();
        let m = mirrors_of(&e[1]);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].uris.len(), 2);
        let m = mirrors_of(&e[0]);
        assert_eq!(m.iter().map(|m| m.kind).collect::<Vec<_>>(), vec![Kind::Hoster, Kind::Torrent]);
    }
    #[test]
    fn search_ranks_and_filters() {
        let (_, e) = parse(FEED.as_bytes()).unwrap();
        let hits = search_in([("F", e.as_slice())].into_iter(), "hollow knight", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Hollow Knight v1.5");
        assert_eq!(search_in([("F", e.as_slice())].into_iter(), "silk", 10).len(), 1);
        assert_eq!(search_in([("F", e.as_slice())].into_iter(), "zelda", 10).len(), 0);
        assert_eq!(search_in([("F", e.as_slice())].into_iter(), "", 10)[0].title, "Hollow Knight Silksong");
    }
    #[test]
    fn pasted_links() {
        let t = "https://a.example/s.json\nhttps://b.example/x.json, https://a.example/s.json  junk  (https://c.example/y.json)";
        assert_eq!(links_in(t), vec!["https://a.example/s.json", "https://b.example/x.json", "https://c.example/y.json"]);
        assert_eq!(links_in("hydralauncher://install-source?urls=https%3A%2F%2Fa.example%2Fs.json%3Fv%3D1%26x%3D2"), vec!["https://a.example/s.json?v=1&x=2"]);
        assert!(links_in("hydralauncher://install-source?urls=file%3A%2F%2F%2FC%3A%2Fbad.json").is_empty());
    }
    #[test]
    fn imported_json_refreshes_and_survives_an_unavailable_origin() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved source.json");
        fs::write(&path, [b"\xef\xbb\xbf".as_slice(), FEED.as_bytes()].concat()).unwrap();
        let url = Url::from_file_path(&path).unwrap().to_string();
        let cache = dir.path().join("cache");
        let state = Sources::new(cache.clone());
        assert_eq!(add_many(&state, vec![url.clone()], true).added[0].count, 3);
        fs::write(&path, FEED.replace("Celeste", "Updated game")).unwrap();
        assert!(add_many(&state, vec![url.clone()], true).failed.is_empty());
        fs::remove_file(path).unwrap();
        assert_eq!(add_many(&state, vec![url], true).failed.len(), 1);
        Sources::new(cache).with(|list| {
            assert_eq!(list.len(), 1);
            assert_eq!(search_in([("feed", list[0].entries.as_slice())].into_iter(), "Updated", 1)[0].title, "Updated game");
        });
    }
    #[test]
    fn recommends_fastest_then_torrent() {
        assert_eq!(recommend(&[(Kind::Direct, Some(5), true), (Kind::Hoster, Some(9), true), (Kind::Torrent, None, true)]), Some(1));
        assert_eq!(recommend(&[(Kind::Direct, Some(50), false), (Kind::Torrent, None, true)]), Some(1));
        assert_eq!(recommend(&[(Kind::Unsupported, None, false)]), None);
    }

    #[test]
    fn two_windows_keep_each_others_sources() {
        let dir = tempfile::tempdir().unwrap();
        let first = Sources::new(dir.path().into());
        let second = Sources::new(dir.path().into());
        second.with(|list| assert!(list.is_empty()));
        for (state, url) in [(&first, "https://a.example/feed"), (&second, "https://b.example/feed")] {
            let (name, entries) = parse(FEED.as_bytes()).unwrap();
            state.save_feed(url, name, entries).unwrap();
        }
        first.with(|list| assert_eq!(list.len(), 2));
        Sources::new(dir.path().into()).with(|list| assert_eq!(list.len(), 2));
    }

    #[test]
    #[ignore = "set HILT_FEED_FIXTURES to a directory of downloaded Hydra JSON feeds"]
    fn published_feed_compatibility() {
        let dir = std::env::var_os("HILT_FEED_FIXTURES").expect("fixture directory");
        let mut counts = (0, 0);
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "json") { continue; }
            let (name, entries) = read_feed(fs::File::open(&path).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let hits = search_in([(name.as_deref().unwrap_or("feed"), entries.as_slice())].into_iter(), "", 1);
            assert!(!hits[0].mirrors.is_empty(), "{}", path.display());
            counts.0 += 1;
            counts.1 += entries.len();
        }
        assert!(counts.0 > 0);
        eprintln!("Parsed and searched {} feeds containing {} releases.", counts.0, counts.1);
    }

    /// Real network: feed served locally, real mirrors (OpenTTD, GPL), speed probe, recommendation.
    #[test]
    #[ignore = "network"]
    fn real_feed_probe() {
        use std::io::Write;
        let feed = r#"{"name":"Free games","downloads":[{"title":"OpenTTD 15.3","fileSize":"60 MB","uploadDate":"2026-04-04",
          "uris":["https://cdn.openttd.org/openttd-releases/15.3/openttd-15.3-windows-win64.zip",
                  "https://github.com/OpenTTD/OpenTTD/releases/download/15.3/openttd-15.3-windows-win64.zip",
                  "https://gofile.io/d/notreal"]}]}"#;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/free.json", l.local_addr().unwrap());
        thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", feed.len(), feed).unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let st = Sources::new(dir.path().to_path_buf());
        let r = add_many(&st, links_in(&format!("{url}\n{url}")), false);
        assert_eq!(r.added.len(), 1, "{:?}", r.failed);
        assert_eq!(r.added[0].name, "Free games");
        // Reloads from disk.
        let st2 = Sources::new(dir.path().to_path_buf());
        let hits = st2.with(|l| search_in(l.iter().map(|s| (s.meta.name.as_str(), s.entries.as_slice())), "openttd", 10));
        assert_eq!(hits.len(), 1);
        let probes: Vec<Probe> = hits[0].mirrors.iter().map(probe_one).collect();
        for p in &probes {
            eprintln!("{} {:?} speed={:?} size={:?} files={:?} err={:?}", p.host, p.kind, p.speed, p.size, p.files.iter().map(|f| &f.name).collect::<Vec<_>>(), p.error);
        }
        let keys: Vec<_> = probes.iter().map(|p| (p.kind, p.speed, p.error.is_none() && !p.files.is_empty())).collect();
        let best = recommend(&keys).expect("a working mirror");
        assert!(probes[best].speed.unwrap() > 0);
        assert_eq!(probes[best].files[0].name, "openttd-15.3-windows-win64.zip");
        assert!(probes[2].error.is_some());
    }
}

/// Where to find community source lists. Opens in the default browser.
pub const SOURCE_DIRECTORY: &str = "https://library.hydra.wiki/sources/";

#[tauri::command]
pub fn open_source_directory() -> Result<()> {
    std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(SOURCE_DIRECTORY).spawn().map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn open_source_link(url: String) -> Result<()> {
    let parsed = Url::parse(&url).map_err(err)?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none()
        || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Choose an HTTP or HTTPS link.".into());
    }
    std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" })
        .arg(parsed.as_str()).spawn().map_err(err)?;
    Ok(())
}

/// Read JSON after the user completes any verification on the source's own page.
/// The remote window has no Hilt capabilities and cannot navigate to the app.
#[tauri::command]
pub async fn import_source_in_browser(app: tauri::AppHandle, url: String) -> Result<Source> {
    use tauri::{WebviewUrl, WebviewWindowBuilder, webview::{NewWindowResponse, PageLoadEvent}};
    use std::sync::mpsc;

    let page = Url::parse(&url).map_err(err)?;
    if page.scheme() != "https" || !page.username().is_empty() || page.password().is_some()
        || page.host_str().is_none_or(|h| h == "localhost" || h.ends_with(".localhost")) {
        return Err("Browser import requires an HTTPS source.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (send, receive) = mpsc::channel::<Result<String>>();
        let origin = page.origin();
        let label = format!("source-{}", uuid::Uuid::new_v4());
        let closed = send.clone();
        let expected_path = page.path().to_owned();
        let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::External(page.clone()))
            .title(format!("Import source from {}", page.host_str().unwrap_or_default()))
            .on_navigation(move |u| u.origin() == origin)
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_page_load(move |window, load| {
                if load.event() != PageLoadEvent::Finished || load.url().path() != expected_path { return; }
                let send = send.clone();
                let _ = window.eval_with_callback(
                    "(() => { const t = (document.querySelector('pre') || document.body)?.textContent?.trimStart(); return t?.startsWith('{') && t.length <= 268435456 ? t : null; })()",
                    move |encoded| {
                        if let Ok(json) = serde_json::from_str::<String>(&encoded) {
                            let _ = send.send(Ok(json));
                        }
                    },
                );
            })
            .build().map_err(err)?;
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let _ = closed.send(Err("Source window closed.".into()));
            }
        });
        let result = receive.recv_timeout(Duration::from_secs(300));
        let _ = window.close();
        let json = result.map_err(|_| "The browser did not receive JSON. You can also import a saved JSON file.")??;
        let (name, entries) = read_feed(json.as_bytes())?;
        let st = app.state::<Sources>();
        let meta = st.save_feed(&url, name, entries)?;
        Ok(meta)
    }).await.map_err(err)?
}

#[tauri::command]
pub async fn verify_download_host(uri: String) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || hosters::verify_host(&uri)).await.map_err(err)?
}

/// Import through the same cache and index lock used by Downloads → Sources.
pub fn import_local_cli(path:&std::path::Path)->Result<String>{
    let path=std::fs::canonicalize(path).map_err(err)?;
    if path.extension().is_none_or(|ext|!ext.eq_ignore_ascii_case("json")){return Err("Choose a JSON source.".into());}
    let dir=std::path::PathBuf::from(std::env::var_os("APPDATA").ok_or("Windows app data unavailable.")?).join("Hilt/downloads/sources");
    let uri=Url::from_file_path(path).map_err(|_|"Invalid source path.")?.to_string();
    let report=add_many(&Sources::new(dir),vec![uri],true);
    if let Some((_,e))=report.failed.into_iter().next(){return Err(e);}
    let item=report.added.first().ok_or("No source was added.")?;
    Ok(format!("{}: {} releases",item.name,item.count))
}
