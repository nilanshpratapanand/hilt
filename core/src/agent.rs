//! Permission rules for outside agents. No MCP server is implemented yet.

use std::collections::BTreeSet;

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tool {
    GetGameInfo,
    InspectArchive,
    ProposePlan,
    Simulate,
    SubmitPlan,
    Rollback,
}

impl Tool {
    pub fn changes_files(self) -> bool {
        matches!(self, Tool::SubmitPlan | Tool::Rollback)
    }
}

#[derive(Debug, Default)]
pub struct Grant {
    pub games: BTreeSet<String>,
    pub may_change: bool,
}

/// `approved` is the person's yes for this one call, collected by Hilt itself.
pub fn authorize(grant: &Grant, tool: Tool, game_id: &str, approved: bool) -> Result<()> {
    if !grant.games.contains(game_id) {
        return Err(Error::msg("This client has no access to that game"));
    }
    if tool.changes_files() && !(grant.may_change && approved) {
        return Err(Error::msg("This change needs your approval"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_need_scope_and_approval() {
        let mut g = Grant { games: BTreeSet::from(["a".to_string()]), may_change: false };
        assert!(authorize(&g, Tool::Simulate, "a", false).is_ok());
        assert!(authorize(&g, Tool::Simulate, "b", true).is_err());
        assert!(authorize(&g, Tool::SubmitPlan, "a", true).is_err());
        g.may_change = true;
        assert!(authorize(&g, Tool::SubmitPlan, "a", false).is_err());
        assert!(authorize(&g, Tool::Rollback, "a", true).is_ok());
    }
}
