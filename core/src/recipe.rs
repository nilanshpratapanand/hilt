//! Recipe trust lifecycle. No cache or registry is implemented yet.

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Stage {
    Draft,
    Validated,
    FixtureTested,
    GameTested,
    Reviewed,
    Published,
    Revoked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipe {
    pub package_hash: String,
    pub game_id: String,
    pub build: String,
    pub stage: Stage,
    /// One note per step taken.
    pub evidence: Vec<String>,
}

impl Recipe {
    /// One step at a time, always with evidence. Game testing may be skipped
    /// when there is no way to run the game.
    pub fn advance(&mut self, to: Stage, evidence: &str) -> Result<()> {
        use Stage::*;
        let allowed = matches!(
            (self.stage, to),
            (Draft, Validated) | (Validated, FixtureTested) | (FixtureTested, GameTested) | (FixtureTested, Reviewed) | (GameTested, Reviewed) | (Reviewed, Published)
        ) || (to == Revoked && self.stage != Revoked);
        if !allowed || evidence.trim().is_empty() {
            return Err(Error::msg(format!("A recipe can't go from {:?} to {to:?} like this", self.stage)));
        }
        self.stage = to;
        self.evidence.push(evidence.to_string());
        Ok(())
    }

    pub fn applies(&self, game_id: &str, build: &str, package_hash: &str) -> bool {
        self.stage != Stage::Revoked
            && self.stage >= Stage::FixtureTested
            && self.game_id == game_id
            && self.build == build
            && self.package_hash.eq_ignore_ascii_case(package_hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_and_staleness() {
        let mut r = Recipe { package_hash: "h".into(), game_id: "g".into(), build: "b".into(), stage: Stage::Draft, evidence: vec![] };
        assert!(r.advance(Stage::Published, "skip").is_err());
        assert!(r.advance(Stage::Validated, " ").is_err());
        r.advance(Stage::Validated, "schema ok").unwrap();
        assert!(!r.applies("g", "b", "h"));
        r.advance(Stage::FixtureTested, "fixture ok").unwrap();
        assert!(r.applies("g", "b", "H"));
        assert!(!r.applies("g", "b2", "h"));
        r.advance(Stage::Revoked, "broke a save").unwrap();
        assert!(!r.applies("g", "b", "h"));
        assert!(r.advance(Stage::Revoked, "again").is_err());
    }
}
