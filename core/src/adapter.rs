//! Per-game rules for what a manifest may write. Anything not listed is refused.

use crate::deploy::Item;
use crate::paths;
use crate::{Error, Result};

#[derive(Debug)]
pub struct Adapter {
    pub game_id: &'static str,
    /// Folders (lower case) mods may write into.
    folders: &'static [&'static str],
    /// File names (lower case) mods may put directly in the game folder or `_storage_`.
    root_files: &'static [&'static str],
}

pub const ADAPTERS: &[Adapter] = &[Adapter {
    game_id: "hollow-knight",
    folders: &["bepinex"],
    root_files: &[],
}, Adapter {
    game_id: "onimusha-wots",
    folders: &["reframework", "natives", "pak_mods"],
    root_files: &["dinput8.dll", "dxgi.dll"],
}];

pub fn for_game(game_id: &str) -> Option<&'static Adapter> {
    ADAPTERS.iter().find(|a| a.game_id == game_id)
}

impl Adapter {
    pub fn allows(&self, target_rel: &str) -> bool {
        let Some(rel) = paths::sanitize_rel(target_rel) else { return false };
        // Windows drops trailing dots and spaces, which would change the name after this check.
        if rel.split('/').any(|c| c.ends_with('.') || c.ends_with(' ')) {
            return false;
        }
        let rel = paths::key(&rel);
        let root = |name: &str| self.root_files.contains(&name);
        match rel.split_once('/') {
            None => root(&rel),
            Some(("_storage_", rest)) => root(rest),
            Some((top, _)) => self.folders.contains(&top),
        }
    }

    /// Refuse the whole set if any file would land outside the allowed places.
    pub fn check(&self, items: &[Item]) -> Result<()> {
        match items.iter().find(|i| !self.allows(&i.target_rel)) {
            Some(i) => Err(Error::msg(format!("{} isn't a place mods may write in this game.", i.target_rel))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hollow_knight_mods_stay_inside_bepinex() {
        let a = for_game("hollow-knight").unwrap();
        assert!(a.allows("BepInEx/plugins/x/x.dll"));
        assert!(!a.allows("hollow_knight.exe") && !a.allows("hollow_knight_Data/Managed/Assembly-CSharp.dll"));
    }

    #[test]
    fn only_listed_places_are_writable() {
        let a = for_game("onimusha-wots").unwrap();
        for ok in ["reframework/plugins/x.dll", "Natives/stm/a.tex", "pak_mods/m/x.pak", "dinput8.dll", "_storage_/DXGI.dll"] {
            assert!(a.allows(ok), "{ok}");
        }
        for no in [
            "OnimushaWotS.exe", "steam_api64.dll", "_storage_/steam_api64.dll", "reframework", "saves/a.sav",
            "natives/../OnimushaWotS.exe", "C:\\x.dll", "_storage_/sub/dxgi.dll", "natives./a", "natives/a.tex.",
        ] {
            assert!(!a.allows(no), "{no}");
        }
        assert!(for_game("unknown").is_none());
        let items = [Item { src: "a".into(), target_rel: "natives/a".into() }, Item { src: "b".into(), target_rel: "game.exe".into() }];
        assert!(a.check(&items).is_err());
        assert!(a.check(&items[..1]).is_ok());
    }
}
