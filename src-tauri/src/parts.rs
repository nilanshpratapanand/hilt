//! Split archives: find every piece of a game on a page, keep the pieces in order, and refuse
//! to queue a set with a gap. A RAR set with a hole only fails after hours of downloading,
//! so the gap check runs before anything is queued.

use crate::downloads::DownloadFile;
use crate::hosters::{self, Result};
use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
use tauri::Url;

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub url: String,
    /// File name, or empty when neither the URL nor the link text gives one.
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct PartSet {
    /// Shared stem, e.g. "Some.Game.v1.2".
    pub base: String,
    /// Pieces in the order the extractor needs them.
    pub parts: Vec<Link>,
    /// Piece numbers (1-based, in that order) the page never linked.
    pub missing: Vec<u32>,
}

impl PartSet {
    /// How many pieces the set should have, gaps included.
    pub fn total(&self) -> u32 {
        (self.parts.len() + self.missing.len()) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Style {
    Part,     // name.part01.rar
    Numbered, // name.7z.001, name.zip.001, name.rar.001
    OldRar,   // name.rar, name.r00, name.r01 ...
    SplitZip, // name.z01, name.z02 ... name.zip (last)
}

static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\b[^>]*?\bhref\s*=\s*["']([^"']*)["'][^>]*>(.*?)</a>"#).unwrap()
});
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
static PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?P<base>.+?)(?:\.part(?P<p>\d{1,4})\.rar|\.(?:7z|zip|rar)\.(?P<n>\d{3})|\.r(?P<r>\d{2,3})|\.z(?P<z>\d{2,3}))$",
    )
    .unwrap()
});
static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?P<base>.+)\.(?P<ext>rar|zip)$").unwrap());
static FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\.(rar|zip|7z|exe|bin|iso|r\d{2,3}|z\d{2,3}|\d{3})$").unwrap());

/// Every http(s) link on a page, made absolute, with repeated URLs dropped.
#[allow(dead_code)] // used by the host-window capture, which comes next
pub fn links_in_page(html: &str, page: &Url) -> Vec<Link> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cap in ANCHOR.captures_iter(html) {
        let href = cap[1].trim().replace("&amp;", "&");
        if href.is_empty() || href.starts_with('#') {
            continue;
        }
        let Ok(mut url) = page.join(&href) else { continue };
        if !matches!(url.scheme(), "http" | "https") {
            continue;
        }
        url.set_fragment(None);
        let url = url.to_string();
        if !seen.insert(url.clone()) {
            continue;
        }
        let text = TAG.replace_all(&cap[2], "").replace("&amp;", "&").trim().to_string();
        // Host pages often hide the file name in the URL; fall back to the link text.
        let name = hosters::url_name(&url)
            .filter(|n| FILE.is_match(n))
            .or_else(|| Some(text).filter(|t| FILE.is_match(t)))
            .unwrap_or_default();
        out.push(Link { url, name });
    }
    out
}

/// Give unnamed links their real file name: resolve the host link, then read the name from the
/// server without downloading the file. Links that still have no name stay empty.
#[allow(dead_code)] // used by the host-window capture, which comes next
pub fn fill_names(links: &mut [Link]) {
    for link in links.iter_mut().filter(|l| l.name.is_empty()) {
        if let Ok((direct, referer)) = hosters::resolve(&link.url)
            && let Ok((Some(name), _)) = hosters::inspect(&direct, referer.as_deref())
            && FILE.is_match(&name)
        {
            link.name = name;
        }
    }
}

/// Split links into multi-part sets and everything else (single files, setup.exe, unnamed links).
pub fn group_parts(links: Vec<Link>) -> (Vec<PartSet>, Vec<Link>) {
    let mut sets: BTreeMap<(String, Style), (String, BTreeMap<u32, Link>)> = BTreeMap::new();
    let mut rest = Vec::new();

    for link in links {
        let Some(c) = PART.captures(&link.name) else {
            rest.push(link);
            continue;
        };
        let base = c["base"].to_string();
        let (style, n) = if let Some(m) = c.name("p") {
            (Style::Part, m)
        } else if let Some(m) = c.name("n") {
            (Style::Numbered, m)
        } else if let Some(m) = c.name("r") {
            (Style::OldRar, m)
        } else {
            (Style::SplitZip, c.name("z").unwrap())
        };
        let n: u32 = n.as_str().parse().unwrap_or(0);
        // OldRar: name.rar is piece 1, .r00 is piece 2, ...
        let key = if style == Style::OldRar { n + 2 } else { n };
        let entry = sets.entry((base.to_lowercase(), style)).or_insert_with(|| (base, BTreeMap::new()));
        entry.1.entry(key).or_insert(link); // the same piece from two mirrors: keep the first
    }

    // name.rar opens an OldRar set; name.zip closes a SplitZip set.
    let mut heads = Vec::new();
    rest.retain(|link| {
        let Some(c) = HEAD.captures(&link.name) else { return true };
        let base = c["base"].to_lowercase();
        let style = if c["ext"].eq_ignore_ascii_case("rar") { Style::OldRar } else { Style::SplitZip };
        if sets.contains_key(&(base.clone(), style)) {
            heads.push((base, style, link.clone()));
            false
        } else {
            true
        }
    });

    let mut out = Vec::new();
    for ((key, style), (base, mut parts)) in sets {
        let max = parts.keys().copied().max().unwrap_or(0);
        let head = heads.iter().position(|(b, s, _)| *b == key && *s == style).map(|i| heads.swap_remove(i).2);
        let last = match (style, head) {
            (Style::OldRar, Some(h)) => {
                parts.insert(1, h);
                max.max(1)
            }
            (Style::SplitZip, Some(h)) => {
                parts.insert(max + 1, h);
                max + 1
            }
            (Style::SplitZip, None) => max + 1, // the closing .zip is required
            _ => max,
        };
        let missing = (1..=last).filter(|k| !parts.contains_key(k)).collect();
        out.push(PartSet { base, parts: parts.into_values().collect(), missing });
    }
    (out, rest)
}

/// Plain message for a set with gaps, e.g. "Game: piece 7 of 42 isn't on this page."
pub fn gap_message(set: &PartSet) -> Option<String> {
    let total = set.total();
    match set.missing.as_slice() {
        [] => None,
        [one] => Some(format!("{}: piece {one} of {total} isn't on this page.", set.base)),
        many => Some(format!("{}: pieces {} of {total} aren't on this page.", set.base, list(many))),
    }
}

fn list(nums: &[u32]) -> String {
    let mut words: Vec<String> = nums.iter().take(5).map(|n| n.to_string()).collect();
    if nums.len() > 5 {
        words.push(format!("{} more", nums.len() - 5));
    }
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => words.concat(),
    }
}

/// Refuse a download whose split archives have a gap.
pub fn check_files(files: &[DownloadFile]) -> Result<()> {
    let links = files
        .iter()
        .map(|f| Link { url: f.urls.first().cloned().unwrap_or_default(), name: f.name.clone() })
        .collect();
    let (sets, _) = group_parts(links);
    match sets.iter().find_map(gap_message) {
        Some(message) => Err(message),
        None => Ok(()),
    }
}

/// One download file per piece, in extraction order.
#[allow(dead_code)] // used by the host-window capture, which comes next
pub fn files(set: &PartSet) -> Vec<DownloadFile> {
    set.parts
        .iter()
        .map(|l| DownloadFile { name: hosters::safe_name(&l.name), urls: vec![l.url.clone()], referer: None })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(names: &[&str]) -> Vec<Link> {
        names.iter().map(|n| Link { url: format!("https://host.example/{n}"), name: n.to_string() }).collect()
    }

    fn names(set: &PartSet) -> Vec<&str> {
        set.parts.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn part_set_with_a_gap() {
        let all: Vec<String> = (1..=42).filter(|&n| n != 7).map(|n| format!("Game.part{n:02}.rar")).collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let (sets, rest) = group_parts(links(&all));
        assert!(rest.is_empty());
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].missing, vec![7]);
        assert_eq!(sets[0].parts.len(), 41);
        assert_eq!(gap_message(&sets[0]).as_deref(), Some("Game: piece 7 of 42 isn't on this page."));
    }

    #[test]
    fn numbered_set_in_order() {
        let (sets, _) = group_parts(links(&["Game.7z.003", "Game.7z.001", "Game.7z.002"]));
        assert_eq!(sets.len(), 1);
        assert_eq!(names(&sets[0]), ["Game.7z.001", "Game.7z.002", "Game.7z.003"]);
        assert!(sets[0].missing.is_empty());
        assert_eq!(gap_message(&sets[0]), None);
    }

    #[test]
    fn old_rar_head_first() {
        let (sets, rest) = group_parts(links(&["Game.r01", "Game.rar", "Game.r00", "Game.r02"]));
        assert!(rest.is_empty());
        assert_eq!(names(&sets[0]), ["Game.rar", "Game.r00", "Game.r01", "Game.r02"]);
        assert!(sets[0].missing.is_empty());

        let (sets, _) = group_parts(links(&["Game.r00", "Game.r01", "Game.r02"]));
        assert_eq!(sets[0].missing, vec![1]);
    }

    #[test]
    fn split_zip_needs_its_zip() {
        let (sets, _) = group_parts(links(&["Game.z01", "Game.z02"]));
        assert_eq!(sets[0].missing, vec![3]);

        let (sets, rest) = group_parts(links(&["Game.zip", "Game.z02", "Game.z01"]));
        assert!(rest.is_empty());
        assert_eq!(names(&sets[0]), ["Game.z01", "Game.z02", "Game.zip"]);
        assert!(sets[0].missing.is_empty());
    }

    #[test]
    fn mirrors_keep_one_copy() {
        let mut all = links(&["Game.part1.rar", "Game.part2.rar"]);
        all.push(Link { url: "https://mirror.example/Game.part1.rar".into(), name: "Game.part1.rar".into() });
        let (sets, _) = group_parts(all);
        assert_eq!(sets[0].parts.len(), 2);
        assert_eq!(sets[0].parts[0].url, "https://host.example/Game.part1.rar");
    }

    #[test]
    fn page_links() {
        let page = Url::parse("https://site.example/game/").unwrap();
        let html = r##"
            <a href="#top">Top</a>
            <a class="dl" href="files/Game.part1.rar">Part 1</a>
            <a href="/dl?id=2&amp;f=1"><b>Game.part2.rar</b></a>
            <a href="https://site.example/game/files/Game.part1.rar">Mirror</a>
            <a href="javascript:void(0)">Game.part3.rar</a>
            <a href='https://cdn.example/setup.exe'>Installer</a>
            <a href="https://site.example/about">About</a>
        "##;
        let found = links_in_page(html, &page);
        let urls: Vec<&str> = found.iter().map(|l| l.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://site.example/game/files/Game.part1.rar",
                "https://site.example/dl?id=2&f=1",
                "https://cdn.example/setup.exe",
                "https://site.example/about",
            ]
        );
        assert_eq!(found[1].name, "Game.part2.rar");
        assert_eq!(found[3].name, "");

        let (sets, rest) = group_parts(found);
        assert_eq!(names(&sets[0]), ["Game.part1.rar", "Game.part2.rar"]);
        assert!(rest.iter().any(|l| l.name == "setup.exe"));
    }

    #[test]
    fn queue_check() {
        let file = |name: &str| DownloadFile { name: name.into(), urls: vec![format!("https://host.example/{name}")], referer: None };
        let gap = [file("Game.part1.rar"), file("Game.part3.rar"), file("setup.exe")];
        assert_eq!(check_files(&gap), Err("Game: piece 2 of 3 isn't on this page.".into()));
        assert!(check_files(&[file("Game.part1.rar"), file("Game.part2.rar")]).is_ok());
        assert!(check_files(&[file("Game.zip"), file("setup.exe")]).is_ok());

        let many: Vec<_> = [1, 9].iter().map(|n| file(&format!("Game.part{n}.rar"))).collect();
        assert_eq!(check_files(&many), Err("Game: pieces 2, 3, 4, 5, 6 and 2 more of 9 aren't on this page.".into()));
    }
}
