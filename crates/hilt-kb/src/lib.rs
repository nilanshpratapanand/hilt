//! hilt-kb (G1): offline import and search of the universal-modder field-note index.
//! Pure Rust, no network, no SQLite: the index is ~400 notes, so an in-memory scan is instant
//! and removes the "is FTS5 enabled in Hilt's build" risk from the plan.

use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct Note {
    pub path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub games_also: Vec<String>,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub anti_cheat: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Attribution fields are kept verbatim (see plan section 6).
    #[serde(default)]
    pub agents: Vec<String>,
    #[serde(default)]
    pub humans: Vec<String>,
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default)]
    pub date: String,
}

#[derive(Debug)]
pub enum KbError {
    Io(std::io::Error),
    Parse(serde_json::Error),
}
impl std::fmt::Display for KbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KbError::Io(e) => write!(f, "cannot read index: {e}"),
            KbError::Parse(e) => write!(f, "index is not valid: {e}"),
        }
    }
}
impl std::error::Error for KbError {}

pub struct Kb {
    notes: Vec<Note>,
}

#[derive(Debug, Clone)]
pub struct Hit<'a> {
    pub note: &'a Note,
    pub score: u32,
}

/// Short forms people type, mapped to the words used in note titles/games.
const ALIASES: &[(&str, &[&str])] = &[
    ("gta", &["grand", "theft", "auto"]),
    ("re", &["resident", "evil"]),
    ("bepinex", &["bepinex"]),
    ("ue", &["unreal"]),
    ("ue4", &["unreal"]),
    ("ue5", &["unreal"]),
];

/// Lowercase alphanumeric tokens. Dashes, dots and underscores split words.
pub fn tokenize(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

fn expand(query_tokens: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for t in query_tokens {
        match ALIASES.iter().find(|(k, _)| *k == t) {
            Some((_, words)) => out.extend(words.iter().map(|w| w.to_string())),
            None => out.push(t),
        }
    }
    out
}

impl Kb {
    pub fn from_json(json: &str) -> Result<Kb, KbError> {
        let notes: Vec<Note> = serde_json::from_str(json).map_err(KbError::Parse)?;
        Ok(Kb { notes })
    }

    pub fn load(path: &Path) -> Result<Kb, KbError> {
        let s = std::fs::read_to_string(path).map_err(KbError::Io)?;
        Kb::from_json(&s)
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Search. Every query word must match somewhere (AND), so a vague query returns
    /// fewer results rather than noise. Higher score = better. Ties break on status
    /// (working first), then path, so results are deterministic.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit<'_>> {
        let q = expand(tokenize(query));
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<Hit> = Vec::new();
        for note in &self.notes {
            if let Some(score) = score_note(note, &q) {
                hits.push(Hit { note, score });
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| (b.note.status == "working").cmp(&(a.note.status == "working")))
                .then_with(|| a.note.path.cmp(&b.note.path))
        });
        hits.truncate(limit);
        hits
    }
}

fn set(words: impl Iterator<Item = String>) -> HashSet<String> {
    words.collect()
}

fn score_note(n: &Note, q: &[String]) -> Option<u32> {
    let game = set(tokenize(&n.game).into_iter().chain(n.games_also.iter().flat_map(|g| tokenize(g))));
    let path_game = set(tokenize(&n.path).into_iter());
    let title = set(tokenize(&n.title).into_iter());
    let engine = set(tokenize(&n.engine).into_iter());
    let tags = set(n.tags.iter().flat_map(|t| tokenize(t)));
    let tools = set(n.tools.iter().flat_map(|t| tokenize(t)));

    let mut total = 0u32;
    for w in q {
        let mut best = 0u32;
        let fields: [(&HashSet<String>, u32); 6] = [
            (&game, 10),
            (&title, 6),
            (&tags, 5),
            (&engine, 4),
            (&tools, 3),
            (&path_game, 2),
        ];
        for (f, weight) in fields {
            if f.contains(w) {
                best = best.max(weight);
            }
        }
        if best == 0 {
            return None; // AND semantics
        }
        total += best;
    }
    // Exact phrase bonus: all query words appear in the game name together.
    if q.len() > 1 && q.iter().all(|w| game.contains(w)) {
        total += 5;
    }
    Some(total)
}
