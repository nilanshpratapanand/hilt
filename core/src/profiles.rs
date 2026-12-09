//! Named, ordered mod sets and the steps to move between them. Not yet used by the app.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    /// Lowest priority first. Vanilla is an empty list.
    pub mods: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct Switch {
    /// In the order to run them.
    pub uninstall: Vec<String>,
    pub install: Vec<String>,
}

/// Keeps the shared lower layers; everything above the first difference is redone
/// so that file priority ends up exactly as the target lists it.
pub fn switch(installed: &[String], target: &Profile) -> Switch {
    let keep = installed.iter().zip(&target.mods).take_while(|(a, b)| a == b).count();
    Switch {
        uninstall: installed[keep..].iter().rev().cloned().collect(),
        install: target.mods[keep..].to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_preserves_priority() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let got = switch(&s(&["a", "b", "c"]), &Profile { name: "p".into(), mods: s(&["a", "c", "b"]) });
        assert_eq!(got, Switch { uninstall: s(&["c", "b"]), install: s(&["c", "b"]) });
        let vanilla = switch(&s(&["a", "b"]), &Profile::default());
        assert_eq!(vanilla, Switch { uninstall: s(&["b", "a"]), install: vec![] });
    }
}
