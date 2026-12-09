//! A proposed install plan (from a person, a recipe or a model) is only data. It
//! becomes files to deploy solely through this check and manifest resolution.
//! No model provider is implemented yet.

use serde::Deserialize;
use std::collections::BTreeSet;

use crate::deploy::Item;
use crate::manifest::{Context, Manifest, Operation, SCHEMA_VERSION};
use crate::{Error, Result};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedCopy {
    pub source_id: String,
    pub destination_id: String,
    /// Which retrieved instruction supports this step.
    pub evidence_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub operations: Vec<ProposedCopy>,
}

pub fn validate(json: &str, ctx: &Context, evidence: &BTreeSet<String>) -> Result<Vec<Item>> {
    let p: Proposal = serde_json::from_str(json)?;
    if p.operations.is_empty() {
        return Err(Error::msg("The plan does nothing"));
    }
    if let Some(op) = p.operations.iter().find(|o| !evidence.contains(&o.evidence_id)) {
        return Err(Error::msg(format!("The plan cites unknown evidence: {}", op.evidence_id)));
    }
    Manifest {
        schema_version: SCHEMA_VERSION,
        id: "proposal".into(),
        version: "0".into(),
        game_id: ctx.game_id.into(),
        compatible_builds: vec![ctx.build.into()],
        package_hash: ctx.package_hash.into(),
        dependencies: vec![],
        operations: p.operations.into_iter().map(|o| Operation::Copy { source_id: o.source_id, destination_id: o.destination_id }).collect(),
    }
    .resolve(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[test]
    fn invented_things_are_refused() {
        let sources = BTreeMap::from([("s1".to_string(), PathBuf::from("a.dll"))]);
        let destinations = BTreeMap::from([("d1".to_string(), "mods/a.dll".to_string())]);
        let ctx = Context { game_id: "g", build: "b", package_hash: "sha256:x", sources: &sources, destinations: &destinations };
        let ev = BTreeSet::from(["e1".to_string()]);
        let op = |s: &str, d: &str, e: &str| format!(r#"{{"operations":[{{"sourceId":"{s}","destinationId":"{d}","evidenceId":"{e}"}}]}}"#);
        assert_eq!(validate(&op("s1", "d1", "e1"), &ctx, &ev).unwrap().len(), 1);
        for bad in [op("s2", "d1", "e1"), op("s1", "d2", "e1"), op("s1", "d1", "e9"), r#"{"operations":[]}"#.into(), r#"{"operations":[],"run":"calc"}"#.into(), "not json".into()] {
            assert!(validate(&bad, &ctx, &ev).is_err(), "{bad}");
        }
    }
}
