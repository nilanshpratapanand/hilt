use hilt_kb::{tokenize, Kb};
use std::path::Path;

fn kb() -> Kb {
    Kb::load(Path::new("tests/fixtures/um-index-a34eae7.json")).expect("fixture loads")
}

#[test]
fn imports_every_note_from_frozen_index() {
    // Count taken from the index itself at commit a34eae7 (395 notes).
    assert_eq!(kb().len(), 395);
}

#[test]
fn gta_returns_both_gta_notes_and_nothing_else() {
    let k = kb();
    let hits = k.search("gta", 10);
    let paths: Vec<_> = hits.iter().map(|h| h.note.path.as_str()).collect();
    assert_eq!(hits.len(), 2, "got {paths:?}");
    assert!(paths.iter().any(|p| p.contains("gta-v/")));
    assert!(paths.iter().any(|p| p.contains("grand-theft-auto-iv/")));
}

#[test]
fn gta_v_returns_gta_v_only_not_gta_iv() {
    let k = kb();
    let hits = k.search("gta v", 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].note.game, "Grand Theft Auto V");
}

#[test]
fn full_name_works_the_same_as_alias() {
    let k = kb();
    assert_eq!(k.search("grand theft auto v", 10).len(), 1);
    assert_eq!(k.search("Grand-Theft-Auto IV", 10)[0].note.game, "Grand Theft Auto IV");
}

#[test]
fn unity_bepinex_returns_only_unity_notes_with_bepinex() {
    let k = kb();
    let hits = k.search("unity bepinex", 100);
    assert!(hits.len() >= 10, "only {} hits", hits.len());
    for h in &hits {
        let n = h.note;
        let unity = n.engine.contains("unity") || n.tags.iter().any(|t| t == "unity");
        let bep = n.tags.iter().any(|t| t.contains("bepinex"))
            || n.tools.iter().any(|t| t.to_lowercase().contains("bepinex"));
        assert!(unity && bep, "{} does not match both words", n.path);
    }
}

#[test]
fn results_are_deterministic_and_sorted() {
    let k = kb();
    let a: Vec<_> = k.search("unity", 50).iter().map(|h| (h.note.path.clone(), h.score)).collect();
    let b: Vec<_> = k.search("unity", 50).iter().map(|h| (h.note.path.clone(), h.score)).collect();
    assert_eq!(a, b);
    assert!(a.windows(2).all(|w| w[0].1 >= w[1].1));
}

#[test]
fn nonsense_and_empty_queries_return_nothing() {
    let k = kb();
    assert!(k.search("", 10).is_empty());
    assert!(k.search("   ---  ", 10).is_empty());
    assert!(k.search("zzzqqq xyzzy", 10).is_empty());
}

#[test]
fn limit_is_respected() {
    assert_eq!(kb().search("unity", 3).len(), 3);
}

#[test]
fn attribution_fields_are_kept() {
    let k = kb();
    let n = k.search("gta v", 1)[0].note;
    assert!(!n.agents.is_empty() || !n.humans.is_empty(), "attribution lost");
    assert!(!n.path.is_empty());
}

#[test]
fn bad_json_is_an_error_not_a_panic() {
    assert!(Kb::from_json("not json").is_err());
    assert!(Kb::from_json("{\"a\":1}").is_err());
    assert!(Kb::load(Path::new("tests/fixtures/missing.json")).is_err());
}

#[test]
fn tokenizer_splits_on_punctuation() {
    assert_eq!(tokenize("Re-Engine_v2.0"), vec!["re", "engine", "v2", "0"]);
}
