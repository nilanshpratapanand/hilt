//! Standalone trainers published on public trainer sites (FLiNG first).
//! Pure parsing and matching: no network here, so it can be unit-tested.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const FLING_INDEX: &str = "https://flingtrainer.com/all-trainers/";
const PAGE_PREFIX: &str = "https://flingtrainer.com/trainer/";
const DOWNLOAD_PREFIX: &str = "https://flingtrainer.com/downloads/";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexEntry {
    pub title: String,
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainerOption {
    pub key: String,
    pub name: String,
    pub help: Option<String>,
    /// Section shown in Hilt (Player, Weapons...). Filled from the name.
    #[serde(default)]
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub name: String,
    pub url: String,
    pub date: String,
    pub size: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TrainerPage {
    pub options: Vec<TrainerOption>,
    /// Newest first.
    pub releases: Vec<Release>,
}

fn re(p: &str) -> Regex {
    Regex::new(p).expect("static regex")
}

static TAGS: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<[^>]+>"));
static LINE_BREAK: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)<br\s*/?>|</p>"));
static BACKSLASH: LazyLock<Regex> = LazyLock::new(|| re(r"\\(.)"));
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| re(r"(?is)<script\b.*?</script>"));
static TOOLTIP: LazyLock<Regex> = LazyLock::new(|| re(r"toolTips\('[^']*',\s*'((?:[^'\\]|\\.)*)'\)"));
static INDEX_LINK: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?s)<a href="(https://flingtrainer\.com/trainer/[a-z0-9-]+/)"\s*>\s*([^<]+?)\s*</a>"#));
static ROW: LazyLock<Regex> = LazyLock::new(|| {
    re(r#"(?s)<tr\b.*?<a href="(https://flingtrainer\.com/downloads/[A-Za-z0-9_,-]+)"[^>]*>([^<]+)</a>.*?attachment-date">([^<]*)<.*?attachment-size">([^<]*)<.*?</tr>"#)
});
static OPTION_LINE: LazyLock<Regex> =
    LazyLock::new(|| re(r"^((?:(?:Ctrl|Alt|Shift)\s*\+\s*)*(?:Num\s*[0-9.+\-*/]|F\d{1,2}|Home|End|Insert|Delete|Page\s*(?:Up|Down)|[0-9]))\s*[–—-]\s*(.+)$"));

pub fn unescape(s: &str) -> String {
    let mut out = s
        .replace("&#8211;", "–")
        .replace("&#8212;", "—")
        .replace("&#8217;", "’")
        .replace("&#8216;", "‘")
        .replace("&#8220;", "“")
        .replace("&#8221;", "”")
        .replace("&#038;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    out = out.replace("&amp;", "&");
    out
}

fn clean(s: &str) -> String {
    unescape(&TAGS.replace_all(s, " ")).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every trainer listed on the all-trainers page.
pub fn parse_index(html: &str) -> Vec<IndexEntry> {
    let mut seen = std::collections::BTreeSet::new();
    INDEX_LINK
        .captures_iter(html)
        .filter_map(|c| {
            let page = c[1].to_string();
            let title = clean(&c[2]);
            let title = title.strip_suffix(" Trainer").unwrap_or(&title).trim().to_string();
            (seen.insert(page.clone()) && !title.is_empty()).then_some(IndexEntry { title, page })
        })
        .collect()
}

/// Options and downloads from one trainer page.
pub fn parse_page(html: &str) -> TrainerPage {
    let mut page = TrainerPage::default();
    if let Some(start) = Regex::new(r"(?i)>\s*Options\s*</h[1-6]>").unwrap().find(html) {
        let rest = &html[start.end()..];
        let end = Regex::new(r"(?i)<h[1-6]\b|<table\b").unwrap().find(rest).map_or(rest.len(), |m| m.start());
        // Help text lives in <script> tags that may themselves contain <br>, so pull it
        // out (as a marker) before the block is split into lines.
        let block = SCRIPT.replace_all(&rest[..end], |c: &regex::Captures| {
            TOOLTIP
                .captures(&c[0])
                .map(|t| format!("\u{1}{}\u{1}", TAGS.replace_all(&t[1], " ").replace(['\u{1}', '<', '>'], " ")))
                .unwrap_or_default()
        });
        for raw in LINE_BREAK.split(&block) {
            let mut parts = raw.split('\u{1}');
            let text = parts.next().unwrap_or("");
            let help = parts.next().map(|h| {
                let h = BACKSLASH.replace_all(h, "$1");
                h.split_whitespace().collect::<Vec<_>>().join(" ")
            });
            let line = clean(text);
            if let Some(c) = OPTION_LINE.captures(&line) {
                let key = c[1].split_whitespace().collect::<Vec<_>>().join(" ").replace(" + ", "+");
                let name = c[2].trim().to_string();
                page.options.push(TrainerOption { key, category: category(&name).to_string(), name, help: help.map(|h| unescape(&h)) });
            }
        }
    }
    for c in ROW.captures_iter(html) {
        page.releases.push(Release {
            url: c[1].to_string(),
            name: clean(&c[2]),
            date: clean(&c[3]),
            size: clean(&c[4]),
        });
    }
    page.releases.sort_by(|a, b| b.date.cmp(&a.date));
    page
}

/// Lowercase words only: drops symbols, apostrophes and edition noise.
pub fn normalize(title: &str) -> String {
    let lower = title.to_lowercase().replace(['™', '®', '©', '’', '\''], "");
    let words: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            "ii" => "2".into(),
            "iii" => "3".into(),
            "iv" => "4".into(),
            "v" => "5".into(),
            "vi" => "6".into(),
            "vii" => "7".into(),
            "viii" => "8".into(),
            "and" => "".into(),
            w => w.to_string(),
        })
        .filter(|w| !w.is_empty())
        .collect();
    words.join(" ")
}

const EDITION: &[&str] = &[
    "remake", "remastered", "definitive", "edition", "complete", "goty", "game", "of", "the", "year",
    "deluxe", "enhanced", "directors", "cut", "anniversary", "hd", "ultimate", "gold", "special",
];

fn core_words(n: &str) -> String {
    n.split(' ').filter(|w| !EDITION.contains(w)).collect::<Vec<_>>().join(" ")
}

/// Best index entry for an installed game's name. Exact matches win; otherwise
/// the names must agree once edition words are dropped. Never guesses beyond that.
pub fn best_match<'a>(name: &str, index: &'a [IndexEntry]) -> Option<&'a IndexEntry> {
    let want = normalize(name);
    if want.is_empty() {
        return None;
    }
    if let Some(e) = index.iter().find(|e| normalize(&e.title) == want) {
        return Some(e);
    }
    let core = core_words(&want);
    if core.is_empty() {
        return None;
    }
    let hits: Vec<_> = index.iter().filter(|e| core_words(&normalize(&e.title)) == core).collect();
    (hits.len() == 1).then(|| hits[0])
}

/// Free-text search for the manual picker: entries sharing the most words with the query
/// (prefix matches count, so "dead isl" finds "Dead Island"), best first.
pub fn search<'a>(query: &str, index: &'a [IndexEntry], limit: usize) -> Vec<&'a IndexEntry> {
    let q: Vec<String> = normalize(query).split(' ').filter(|w| !w.is_empty()).map(String::from).collect();
    if q.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, usize, &IndexEntry)> = index
        .iter()
        .filter_map(|e| {
            let n = normalize(&e.title);
            let words: Vec<&str> = n.split(' ').collect();
            let hits = q.iter().filter(|w| words.iter().any(|x| x.starts_with(w.as_str()))).count();
            (hits == q.len()).then_some((hits, n.len(), e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|x| x.2).collect()
}

pub fn is_page_url(url: &str) -> bool {
    url.starts_with(PAGE_PREFIX) && url[PAGE_PREFIX.len()..].trim_end_matches('/').chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn is_download_url(url: &str) -> bool {
    url.starts_with(DOWNLOAD_PREFIX)
        && url.len() > DOWNLOAD_PREFIX.len()
        && url[DOWNLOAD_PREFIX.len()..].chars().all(|c| c.is_ascii_alphanumeric() || "_,-".contains(c))
}

/// Windows virtual-key codes for a trainer hotkey such as "Ctrl+Num 1", "Alt+F3", "PageUp".
/// Returns (modifier keys, main key).
pub fn key_combo(key: &str) -> Option<(Vec<u16>, u16)> {
    let mut mods = Vec::new();
    let parts: Vec<&str> = key.split('+').map(str::trim).collect();
    // "Num +" splits into ["Num", ""]: the last empty part is the plus key itself.
    let (main, mod_parts) = if parts.len() >= 2 && parts[parts.len() - 1].is_empty() && parts[parts.len() - 2].eq_ignore_ascii_case("num") {
        ("Num +".to_string(), &parts[..parts.len() - 2])
    } else {
        (parts.last()?.to_string(), &parts[..parts.len() - 1])
    };
    for m in mod_parts {
        mods.push(match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0x11,
            "alt" => 0x12,
            "shift" => 0x10,
            _ => return None,
        });
    }
    let m = main.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = m.to_ascii_lowercase();
    let vk = if let Some(rest) = lower.strip_prefix("num ") {
        match rest {
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => 0x60 + (d.as_bytes()[0] - b'0') as u16,
            "." => 0x6E,
            "+" => 0x6B,
            "-" => 0x6D,
            "*" => 0x6A,
            "/" => 0x6F,
            _ => return None,
        }
    } else if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        if !(1..=24).contains(&n) {
            return None;
        }
        0x6F + n
    } else {
        match lower.replace(' ', "").as_str() {
            "pageup" => 0x21,
            "pagedown" => 0x22,
            "end" => 0x23,
            "home" => 0x24,
            "insert" => 0x2D,
            "delete" => 0x2E,
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_alphanumeric() => d.to_ascii_uppercase().as_bytes()[0] as u16,
            _ => return None,
        }
    };
    Some((mods, vk))
}

/// A section for a trainer option, from words in its name.
pub fn category(name: &str) -> &'static str {
    let n = name.to_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| n.contains(w));
    if has(&["mercenar", "challenge", "arena", "mode:"]) {
        "Modes"
    } else if has(&["enemy", "enemies", "ai ", "kill", "boss", "npc"]) {
        "Enemies"
    } else if has(&["ammo", "reload", "recoil", "accuracy", "weapon", "durability", "damage", "fire rate", "spread", "grenade", "knife"]) {
        "Weapons"
    } else if has(&["money", "gold", "coin", "cash", "currency", "item", "craft", "resource", "material", "inventory", "shop", "merchant", "pesetas", "spinel", "token", "ticket", "geo", "souls", "credits", "scrap"]) {
        "Inventory"
    } else if has(&["game speed", "time", "save", "unlock", "fov", "day", "weather"]) {
        "Game"
    } else if has(&["health", "god", "stamina", "mana", "energy", "armor", "defense", "speed", "jump", "dash", "exp", "level", "skill", "stat", "invinc", "soul", "oxygen", "hunger", "thirst"]) {
        "Player"
    } else {
        "Other"
    }
}

/// A safe file name for a release.
pub fn file_name(release: &str) -> String {
    let s: String = release.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let s = s.trim_matches(['.', '_']).chars().take(120).collect::<String>();
    if s.is_empty() { "trainer".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"<ul class="az-columns"><li>
<a href="https://flingtrainer.com/trainer/ace-combat-7-skies-unknown-trainer/">
Ace Combat 7: Skies Unknown Trainer									</a>
</li><li>
<a href="https://flingtrainer.com/trainer/resident-evil-4-trainer/">
Resident Evil 4 Trainer	</a></li><li>
<a href="https://flingtrainer.com/trainer/resident-evil-4-trainer/">Resident Evil 4 Trainer</a></li>
<li><a href="https://flingtrainer.com/trainer/marvels-spider-man-remastered-trainer/">Marvel&#8217;s Spider-Man Remastered Trainer</a></li>
<li><a href="https://flingtrainer.com/trainer/final-fantasy-vii-remake-intergrade-trainer/">Final Fantasy VII Remake Intergrade Trainer</a></li>
<li><a href="https://flingtrainer.com/trainer/final-fantasy-vii-rebirth-trainer/">Final Fantasy VII Rebirth Trainer</a></li></ul>"#;

    const PAGE: &str = r#"<p><img src="x.png" /></p>
<h6>Options</h6>
<p style="padding-left: 40px;">Num 1 &#8211; God Mode/Ignore Hits<br />
Num 4 &#8211; Infinite Armor <span class='tooltipsall'><img src="t.png" /></span><script type="text/javascript">jQuery("document").ready(function(){ toolTips('.tooltip_x','If armor is broken before using this option, you still need to repair it\.'); });</script><br />
Num . &#8211; Set AI Movement Speed<br />
Ctrl+Num 1 &#8211; Edit Pesetas</p>
<p>Not an option line</p>
<h5>Notes</h5><p>Num 9 &#8211; should not be parsed</p>
<table class="da-attachments-table"><tbody>
<tr class="zip"><td class="attachment-title"><img src="zip.gif" />
<a href="https://flingtrainer.com/downloads/7P9TVvwROZ1cY8fQzS2UKg,," title="old" class="attachment-link">Resident.Evil.4.v1.0-v20230921.Plus.36.Trainer-FLiNG</a>
</td><td class="attachment-date">2023-09-26 00:16</td><td class="attachment-size">5.37 MB</td><td class="attachment-downloads">1</td></tr>
<tr class="zip"><td class="attachment-title"><img src="zip.gif" />
<a href="https://flingtrainer.com/downloads/9P6maJ_oxleH-v0V3SQQOA,," title="new" class="attachment-link">Resident.Evil.4.v1.0-v20260203.Plus.36.Trainer-FLiNG</a>
</td><td class="attachment-date">2026-02-04 09:23</td><td class="attachment-size">13.24 MB</td><td class="attachment-downloads">2</td></tr>
</tbody></table>"#;

    #[test]
    fn index_titles_and_dedupe() {
        let idx = parse_index(INDEX);
        assert_eq!(idx.len(), 5);
        assert_eq!(idx[0].title, "Ace Combat 7: Skies Unknown");
        assert_eq!(idx[1].page, "https://flingtrainer.com/trainer/resident-evil-4-trainer/");
        assert_eq!(idx[2].title, "Marvel’s Spider-Man Remastered");
    }

    #[test]
    fn page_options_help_and_newest_release_first() {
        let p = parse_page(PAGE);
        let keys: Vec<_> = p.options.iter().map(|o| (o.key.as_str(), o.name.as_str())).collect();
        assert_eq!(keys, [
            ("Num 1", "God Mode/Ignore Hits"),
            ("Num 4", "Infinite Armor"),
            ("Num .", "Set AI Movement Speed"),
            ("Ctrl+Num 1", "Edit Pesetas"),
        ]);
        assert_eq!(p.options[1].help.as_deref(), Some("If armor is broken before using this option, you still need to repair it."));
        assert_eq!(p.releases.len(), 2);
        assert_eq!(p.releases[0].name, "Resident.Evil.4.v1.0-v20260203.Plus.36.Trainer-FLiNG");
        assert_eq!(p.releases[0].size, "13.24 MB");
        assert!(is_download_url(&p.releases[0].url));
    }

    #[test]
    fn matching_is_exact_or_edition_only() {
        let idx = parse_index(INDEX);
        assert_eq!(best_match("RESIDENT EVIL 4", &idx).unwrap().title, "Resident Evil 4");
        assert_eq!(best_match("Resident Evil™ 4", &idx).unwrap().title, "Resident Evil 4");
        assert_eq!(best_match("Marvel's Spider-Man Remastered", &idx).unwrap().title, "Marvel’s Spider-Man Remastered");
        assert_eq!(best_match("Ace Combat VII: Skies Unknown", &idx).unwrap().title, "Ace Combat 7: Skies Unknown");
        // "Final Fantasy VII" alone is ambiguous: no guess.
        assert!(best_match("Final Fantasy VII", &idx).is_none());
        assert!(best_match("Resident Evil 2", &idx).is_none());
        assert!(best_match("", &idx).is_none());
    }

    #[test]
    fn search_finds_by_word_prefixes() {
        let idx = parse_index(INDEX);
        let r: Vec<_> = search("final fan", &idx, 5).iter().map(|e| e.title.as_str()).collect();
        assert_eq!(r, ["Final Fantasy VII Rebirth", "Final Fantasy VII Remake Intergrade"]);
        assert_eq!(search("spider", &idx, 5)[0].title, "Marvel’s Spider-Man Remastered");
        assert!(search("zzz", &idx, 5).is_empty());
        assert!(search("  ", &idx, 5).is_empty());
    }

    #[test]
    fn hotkeys_map_to_virtual_keys() {
        assert_eq!(key_combo("Num 1"), Some((vec![], 0x61)));
        assert_eq!(key_combo("Num 0"), Some((vec![], 0x60)));
        assert_eq!(key_combo("Num ."), Some((vec![], 0x6E)));
        assert_eq!(key_combo("Num +"), Some((vec![], 0x6B)));
        assert_eq!(key_combo("Ctrl+Num +"), Some((vec![0x11], 0x6B)));
        assert_eq!(key_combo("Ctrl+Num 1"), Some((vec![0x11], 0x61)));
        assert_eq!(key_combo("Alt+Shift+F3"), Some((vec![0x12, 0x10], 0x72)));
        assert_eq!(key_combo("PageUp"), Some((vec![], 0x21)));
        assert_eq!(key_combo("Page Down"), Some((vec![], 0x22)));
        assert_eq!(key_combo("F12"), Some((vec![], 0x7B)));
        assert_eq!(key_combo("Win+X"), None);
        assert_eq!(key_combo("Num ?"), None);
    }

    #[test]
    fn options_are_sorted_into_sections() {
        assert_eq!(category("God Mode/Ignore Hits"), "Player");
        assert_eq!(category("Infinite Ammo"), "Weapons");
        assert_eq!(category("Edit Pesetas"), "Inventory");
        assert_eq!(category("Easy Kills"), "Enemies");
        assert_eq!(category("Set Game Speed"), "Game");
        assert_eq!(category("Mercenary Mode: Freeze Timer"), "Modes");
        assert_eq!(category("Infinite Double Jumps"), "Player");
        assert_eq!(category("Infinite Geo"), "Inventory");
    }

    #[test]
    fn urls_and_file_names() {
        assert!(is_page_url("https://flingtrainer.com/trainer/resident-evil-4-trainer/"));
        assert!(!is_page_url("https://evil.example/trainer/x/"));
        assert!(!is_download_url("https://flingtrainer.com/downloads/../x"));
        assert_eq!(file_name("Resident.Evil.4 v1 Plus 36"), "Resident.Evil.4_v1_Plus_36");
        assert_eq!(file_name("../.."), "trainer");
    }
}
