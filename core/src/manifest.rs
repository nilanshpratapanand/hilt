//! Versioned install manifest. It never carries a path or a command: operations name
//! sources and destinations by ID, and the caller supplies what those IDs mean.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use crate::deploy::Item;
use crate::paths;
use crate::{Error, Result};

pub const SCHEMA_VERSION: u32 = 1;
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub game_id: String,
    pub compatible_builds: Vec<String>,
    /// `sha256:<64 hex>` of the package the operations were written for.
    pub package_hash: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "UPPERCASE", deny_unknown_fields)]
pub enum Operation {
    Copy {
        #[serde(rename = "sourceId")]
        source_id: String,
        #[serde(rename = "destinationId")]
        destination_id: String,
    },
}

/// What is true on this machine, established by Hilt and not by the manifest.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub game_id: &'a str,
    pub build: &'a str,
    pub package_hash: &'a str,
    /// Source ID to extracted file.
    pub sources: &'a BTreeMap<String, PathBuf>,
    /// Destination ID to a path relative to the game folder.
    pub destinations: &'a BTreeMap<String, String>,
}

fn bad(why: impl std::fmt::Display) -> Error {
    Error::msg(format!("This mod's manifest can't be used: {why}"))
}

/// IDs are plain tokens, so a path or an unfilled `{placeholder}` can't pass as one.
fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.contains("..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(bad("it is too large"));
        }
        let m: Manifest = serde_json::from_slice(bytes).map_err(bad)?;
        if m.schema_version != SCHEMA_VERSION {
            return Err(bad(format!("version {} is not supported", m.schema_version)));
        }
        for id in [&m.id, &m.game_id, &m.version].into_iter().chain(&m.dependencies) {
            if !is_id(id) {
                return Err(bad(format!("\"{id}\" is not a valid ID")));
            }
        }
        let hex = m.package_hash.strip_prefix("sha256:").unwrap_or("");
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad("the package hash is not a SHA-256"));
        }
        if m.operations.is_empty() {
            return Err(bad("it has no operations"));
        }
        for Operation::Copy { source_id, destination_id } in &m.operations {
            if !is_id(source_id) || !is_id(destination_id) {
                return Err(bad("an operation has an invalid ID"));
            }
        }
        Ok(m)
    }

    /// Turn the manifest into files to deploy, or refuse it as a whole.
    pub fn resolve(&self, ctx: &Context) -> Result<Vec<Item>> {
        if self.game_id != ctx.game_id {
            return Err(bad("it is for a different game"));
        }
        if !self.compatible_builds.iter().any(|b| b == ctx.build) {
            return Err(bad("it isn't marked compatible with this game build"));
        }
        if !self.package_hash.eq_ignore_ascii_case(ctx.package_hash) {
            return Err(bad("the downloaded package doesn't match it"));
        }
        let mut targets = HashSet::new();
        self.operations
            .iter()
            .map(|Operation::Copy { source_id, destination_id }| {
                let src = ctx.sources.get(source_id).ok_or_else(|| bad(format!("unknown source {source_id}")))?;
                let dest = ctx.destinations.get(destination_id).ok_or_else(|| bad(format!("unknown destination {destination_id}")))?;
                let target_rel = paths::sanitize_rel(dest).ok_or_else(|| bad("a destination leaves the game folder"))?;
                if !targets.insert(paths::key(&target_rel)) {
                    return Err(bad(format!("two operations write {target_rel}")));
                }
                Ok(Item { src: src.clone(), target_rel })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn hash() -> String {
        format!("sha256:{}", "a".repeat(64))
    }

    fn sample() -> Value {
        json!({"schemaVersion": 1, "id": "example.mod", "version": "1.0.0", "gameId": "g",
               "compatibleBuilds": ["b1"], "packageHash": hash(),
               "operations": [{"type": "COPY", "sourceId": "s1", "destinationId": "d1"}]})
    }

    fn parse(v: &Value) -> Result<Manifest> {
        Manifest::parse(&serde_json::to_vec(v).unwrap())
    }

    #[test]
    fn valid_manifest_resolves_to_items() {
        let m = parse(&sample()).unwrap();
        let sources = BTreeMap::from([("s1".to_string(), PathBuf::from("lib/a.dll"))]);
        let destinations = BTreeMap::from([("d1".to_string(), "mods/a.dll".to_string())]);
        let h = hash();
        let ctx = Context { game_id: "g", build: "b1", package_hash: &h, sources: &sources, destinations: &destinations };
        assert_eq!(m.resolve(&ctx).unwrap()[0].target_rel, "mods/a.dll");
        for wrong in [
            Context { game_id: "other", ..ctx },
            Context { build: "b2", ..ctx },
            Context { package_hash: "sha256:00", ..ctx },
        ] {
            assert!(m.resolve(&wrong).is_err());
        }
        let empty = BTreeMap::new();
        assert!(m.resolve(&Context { sources: &empty, ..ctx }).is_err());
        let escape = BTreeMap::from([("d1".to_string(), "../x.dll".to_string())]);
        assert!(m.resolve(&Context { destinations: &escape, ..ctx }).is_err());
        let mut twice = m.clone();
        twice.operations.push(twice.operations[0].clone());
        assert!(twice.resolve(&ctx).is_err());
    }

    #[test]
    fn anything_unexpected_is_rejected() {
        let cases: [(&str, Value); 8] = [
            ("/schemaVersion", json!(2)),
            ("/id", json!("../evil")),
            ("/gameId", json!("{game}")),
            ("/packageHash", json!("sha256:xyz")),
            ("/operations", json!([])),
            ("/operations/0/type", json!("RUN")),
            ("/operations/0/sourceId", json!("C:\\x.exe")),
            ("/operations/0", json!({"type": "COPY", "sourceId": "s1", "destinationId": "d1", "command": "calc"})),
        ];
        for (at, value) in cases {
            let mut v = sample();
            *v.pointer_mut(at).unwrap() = value;
            assert!(parse(&v).is_err(), "accepted bad {at}");
        }
        let mut extra = sample();
        extra["postInstall"] = json!("calc.exe");
        assert!(parse(&extra).is_err());
        assert!(Manifest::parse(&vec![b' '; MAX_BYTES + 1]).is_err());
    }
}
