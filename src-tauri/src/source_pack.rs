//! Optional local source descriptions. No site is registered on a fresh install.
use super::{Entry, Result, Sources, err};
use dom_query::Document;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::Path, time::Duration};
use tauri::Url;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Step {
    pub label: Option<String>,
    pub selector: Option<String>,
    pub near: Option<String>,
    pub prefer_near: Option<String>,
    #[serde(default)]
    pub without_dialog: bool,
}
#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Rule {
    pub host: String,
    pub path: String,
    pub steps: Vec<Step>,
}
impl Rule {
    pub fn matches(&self, u: &Url) -> bool {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h.trim_start_matches("www.") == self.host)
            && u.path().starts_with(&self.path)
    }
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Catalog {
    Feed {
        url: String,
        accept: Option<String>,
    },
    PagedLinks {
        url: String,
        links: String,
        #[serde(rename = "pageParameter")]
        page_parameter: Option<String>,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pack {
    hilt_source: u8,
    name: String,
    catalog: Catalog,
    #[serde(default)]
    controls: Vec<Rule>,
    #[serde(default)]
    file_hosts: Vec<String>,
    /// Substrings of source URLs this pack fully supersedes (older, shorter copies of the same
    /// catalogue). Importing removes them, so search never shows a stale list beside the full one.
    #[serde(default)]
    replaces: Vec<String>,
}

fn pack(path: &Path) -> Option<Pack> {
    if fs::metadata(path).ok()?.len() > 64 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice::<Pack>(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .ok()
        .filter(|p| p.hilt_source == 1)
}
fn read(agent: &ureq::Agent, url: &str, accept: &str) -> Result<String> {
    let u = Url::parse(url).map_err(err)?;
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
        return Err("A catalog needs an HTTPS URL.".into());
    }
    let mut res = agent
        .get(url)
        .header("Accept", accept)
        .call()
        .map_err(err)?;
    res.body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .map_err(err)
}
fn page(html: &str, base: &Url, links: &str, param: Option<&str>) -> Result<(Vec<Entry>, usize)> {
    let doc = Document::from(html);
    let items = doc
        .try_select(links)
        .ok_or("Catalog link selector matched no games.")?;
    let mut entries = Vec::new();
    for item in items.iter() {
        let Some(href) = item.attr("href") else {
            continue;
        };
        let Ok(u) = base.join(&href) else { continue };
        let title = item.text().trim().to_owned();
        if title.is_empty() || base.origin() != u.origin() {
            continue;
        }
        entries.push(Entry {
            title,
            uris: vec![u.to_string()],
            uri_groups: vec![],
            file_size: None,
            upload_date: None,
            page: None,
            description_html: None,
        });
    }
    if entries.is_empty() {
        return Err("The catalog page contains no game links.".into());
    }
    let pages = doc
        .select("a[href]")
        .iter()
        .filter_map(|a| base.join(&a.attr("href")?).ok())
        .filter(|u| u.origin() == base.origin())
        .filter_map(|u| match param {
            Some(key) if u.path() == base.path() => u.query_pairs()
                .find(|(k, _)| k == key)
                .and_then(|(_, value)| value.parse::<usize>().ok()),
            None => u.path().strip_prefix(base.path())?
                .strip_prefix("page/")?.trim_end_matches('/').parse().ok(),
            _ => None,
        })
        .max()
        .unwrap_or(1);
    Ok((entries, pages))
}
fn collect(catalog: Catalog) -> Result<Vec<Entry>> {
    let client: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(35)))
        .user_agent("Hilt catalog reader")
        .build()
        .into();
    match catalog {
        Catalog::Feed { url, accept } => super::parse(
            read(
                &client,
                &url,
                accept.as_deref().unwrap_or("application/json"),
            )?
            .as_bytes(),
        )
        .map(|v| v.1),
        Catalog::PagedLinks {
            url,
            links,
            page_parameter,
        } => {
            let base = Url::parse(&url).map_err(err)?;
            let (mut entries, mut last) = page(
                &read(&client, &url, "text/html")?,
                &base,
                &links,
                page_parameter.as_deref(),
            )?;
            let mut seen: HashSet<String> = entries.iter().map(|e| e.uris[0].clone()).collect();
            let mut next = 2;
            while next <= last {
                if last > 2000 {
                    return Err("Catalog pagination exceeds 2,000 pages.".into());
                }
                let end = (next + 3).min(last);
                let batch: Result<Vec<_>> = std::thread::scope(|scope| {
                    let tasks: Vec<_> = (next..=end)
                        .map(|n| {
                            let mut u = base.clone();
                            if let Some(key) = &page_parameter {
                                u.query_pairs_mut().append_pair(key, &n.to_string());
                            } else {
                                u.set_path(&format!("{}page/{n}/", base.path()));
                            }
                            let (agent, links, param) = (&client, &links, page_parameter.as_deref());
                            let catalog_base = &base;
                            scope.spawn(move || {
                                page(&read(agent, u.as_str(), "text/html")?, catalog_base, links, param)
                            })
                        })
                        .collect();
                    tasks
                        .into_iter()
                        .map(|t| t.join().map_err(|_| "Catalog reader stopped.")?)
                        .collect()
                });
                for (rows, count) in batch? {
                    last = last.max(count);
                    if rows.iter().all(|row| seen.contains(&row.uris[0])) {
                        return Err(format!(
                            "Catalog repeated a page near page {next}. Kept the previous index."
                        ));
                    }
                    entries.extend(
                        rows.into_iter()
                            .filter(|row| seen.insert(row.uris[0].clone())),
                    );
                }
                next = end + 1;
            }
            Ok(entries)
        }
    }
}
pub fn load(path: &Path) -> Option<Result<(Option<String>, Vec<Entry>)>> {
    let p = pack(path)?;
    Some(collect(p.catalog).map(|entries| (Some(p.name), entries)))
}
/// Source URLs a local pack says it replaces, without downloading its catalogue.
pub(crate) fn replaces(url: &str) -> Option<Vec<String>> {
    let path = Url::parse(url).ok()?.to_file_path().ok()?;
    let p = pack(&path)?;
    (!p.replaces.is_empty()).then_some(p.replaces)
}
#[derive(Default, Clone)]
pub(crate) struct Workflow {
    pub rules: Vec<Rule>,
    pub file_hosts: Vec<String>,
}
pub(crate) fn workflow(sources: &Sources, urls: &[String]) -> Option<(String, Workflow)> {
    for meta in sources.metas().ok()? {
        let Some(p) = Url::parse(&meta.url)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .and_then(|file| pack(&file))
        else {
            continue;
        };
        // Prefer the publisher's own page when a feed also lists older mirrors.
        for rule in &p.controls {
            if let Some(url) = urls
                .iter()
                .find(|s| Url::parse(s).is_ok_and(|u| rule.matches(&u)))
            {
                return Some((
                    url.clone(),
                    Workflow {
                        rules: p.controls,
                        file_hosts: p.file_hosts,
                    },
                ));
            }
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_catalog_uses_path_pages_and_ignores_sidebar_links() {
        let base = Url::parse("https://www.myabandonware.com/browse/platform/windows/popular/?nsld=1").unwrap();
        let html = r#"<main class="search-games"><a class="c-game-card__title" href="/game/example"> Example </a></main>
            <a href="/game/ad">Elsewhere</a><a href="/browse/platform/windows/popular/page/12/">Last</a>
            <a href="/browse/platform/dos/popular/page/99/">Other catalog</a>"#;
        let (games, pages) = page(html, &base, ".search-games a.c-game-card__title", None).unwrap();
        assert_eq!(pages, 12);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Example");
    }

    #[test]
    fn scoped_page_index() {
        let base = Url::parse("https://source.example/all/").unwrap();
        let (rows,pages)=page(r#"<ul id="games"><li><a href="/game/a">A &amp; B</a></li><li><a href="/game/b">C</a></li></ul><a href="?pg=17">Last</a><a href="https://other.test/all/?pg=100">Ad</a>"#,&base,"#games a",Some("pg")).unwrap();
        assert_eq!(pages, 17);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "A & B");
    }
}
