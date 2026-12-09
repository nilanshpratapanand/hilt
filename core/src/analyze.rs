//! Work out where each file of an extracted mod should go in an RE Engine game.
//!
//! Rules (see docs/PLAN.md §3):
//! - `reframework/...`  -> `<game>/reframework/...`
//! - `natives/...`      -> `<game>/natives/...` (needs REFramework Loose File Loader)
//! - `*.pak`            -> `<game>/pak_mods/<mod-id>/...` (REFramework "Load Pak Directory")
//! - root `*.dll`       -> `<game>/` and `<game>/_storage_/` when that folder exists
//! - anything else      -> relative to the game folder (flagged as guessed)

use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    RefPlugin,
    RefScript,
    RefData,
    Pak,
    Natives,
    RootDll,
    Loose,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::RefPlugin => "Plugin",
            Kind::RefScript => "Script",
            Kind::RefData => "Data",
            Kind::Pak => "PAK",
            Kind::Natives => "Loose",
            Kind::RootDll => "DLL",
            Kind::Loose => "Files",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlannedFile {
    /// Path inside the mod's extracted files.
    pub src_rel: String,
    /// Path inside the game folder.
    pub target_rel: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Analysis {
    /// Folder inside the archive that maps onto the game folder ("" = archive root).
    pub base: String,
    pub files: Vec<PlannedFile>,
    /// Files that are only for the manager (modinfo.ini, screenshots, readmes).
    pub skipped: Vec<String>,
    /// When the archive holds several alternative versions, their folders. The user
    /// must pick one; `files` is empty until they do.
    pub options: Vec<String>,
    /// True when no known folder was found and placement is a guess.
    pub guessed: bool,
}

impl Analysis {
    pub fn kinds(&self) -> Vec<Kind> {
        let set: BTreeSet<Kind> = self.files.iter().map(|f| f.kind).collect();
        set.into_iter().collect()
    }
}

/// Proxy DLL names that loaders (REFramework, ReShade, ASI loaders) use.
const ROOT_DLLS: &[&str] = &[
    "dinput8.dll", "dxgi.dll", "d3d11.dll", "d3d12.dll", "winmm.dll", "version.dll",
    "xinput1_3.dll", "xinput1_4.dll", "dsound.dll", "winhttp.dll",
];

fn is_meta_file(name_lower: &str) -> bool {
    name_lower == "modinfo.ini"
        || name_lower.starts_with("screenshot.")
        || name_lower.starts_with("readme")
        || name_lower.starts_with("changelog")
        || name_lower.starts_with("license")
        || name_lower.ends_with(".url")
        || name_lower.ends_with(".md")
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}

fn file_name(rel: &str) -> &str {
    rel.rsplit_once('/').map(|(_, f)| f).unwrap_or(rel)
}

fn is_under(path: &str, dir: &str) -> bool {
    dir.is_empty() || path.len() > dir.len() && path.starts_with(dir) && path.as_bytes()[dir.len()] == b'/'
}

/// Where the mod's "game folder" starts, judged by one file. `None` if the file
/// gives no hint.
fn anchor_of(rel: &str) -> Option<String> {
    let comps: Vec<&str> = rel.split('/').collect();
    for (i, c) in comps.iter().enumerate().take(comps.len() - 1) {
        let l = c.to_ascii_lowercase();
        if l == "reframework" || l == "natives" {
            return Some(comps[..i].join("/"));
        }
    }
    let name = file_name(rel).to_ascii_lowercase();
    if ROOT_DLLS.contains(&name.as_str()) {
        return Some(parent(rel).to_string());
    }
    None
}

/// Folders that are alternatives of each other: several folders that each have a
/// `modinfo.ini` (Fluffy's convention), or several separate anchor folders.
fn find_options(files: &[String]) -> Vec<String> {
    let mut info_dirs: BTreeSet<String> = files
        .iter()
        .filter(|f| file_name(f).eq_ignore_ascii_case("modinfo.ini"))
        .map(|f| parent(f).to_string())
        .collect();
    // A modinfo at the archive root describes the whole archive, not an option.
    info_dirs.remove("");
    let anchors: BTreeSet<String> = files.iter().filter_map(|f| anchor_of(f)).collect();
    let candidates = if info_dirs.len() >= 2 { info_dirs } else { anchors };
    if candidates.len() < 2 {
        return Vec::new();
    }
    let list: Vec<String> = candidates.into_iter().collect();
    // Only real alternatives: none may contain another.
    for a in &list {
        for b in &list {
            if a != b && (a.is_empty() || is_under(b, a)) {
                return Vec::new();
            }
        }
    }
    list
}

/// No anchor found: if every file sits inside one wrapper folder that has its own
/// `modinfo.ini`, treat that folder as the mod root.
fn wrapper_with_modinfo(in_scope: &[&String], scope: &str) -> Option<String> {
    let strip = |f: &str| -> String {
        if scope.is_empty() { f.to_string() } else { f[scope.len() + 1..].to_string() }
    };
    let tops: BTreeSet<String> = in_scope
        .iter()
        .map(|f| strip(f).split('/').next().unwrap_or("").to_string())
        .collect();
    if tops.len() != 1 || !in_scope.iter().all(|f| strip(f).contains('/')) {
        return None;
    }
    let top = tops.into_iter().next()?;
    let wrapper = if scope.is_empty() { top } else { format!("{scope}/{top}") };
    in_scope
        .iter()
        .any(|f| parent(f) == wrapper && file_name(f).eq_ignore_ascii_case("modinfo.ini"))
        .then_some(wrapper)
}

/// Analyse a mod. `files` are relative paths of the extracted mod, `mod_id` names
/// its `pak_mods` folder, `option` is the user's pick when there are options, and
/// `has_storage` says whether the game has an AnkerGames-style `_storage_` folder.
pub fn analyze(files: &[String], mod_id: &str, option: Option<&str>, has_storage: bool) -> Analysis {
    let mut out = Analysis::default();

    let options = find_options(files);
    let scope: String = match option {
        Some(o) if options.iter().any(|x| x == o) => o.to_string(),
        _ if !options.is_empty() => {
            out.options = options;
            return out;
        }
        _ => String::new(),
    };
    out.options = options;

    let in_scope: Vec<&String> = files.iter().filter(|f| is_under(f, &scope)).collect();

    // Shallowest anchor wins.
    let base = in_scope
        .iter()
        .filter_map(|f| anchor_of(f))
        .min_by_key(|a| if a.is_empty() { 0 } else { a.split('/').count() })
        .or_else(|| wrapper_with_modinfo(&in_scope, &scope))
        .unwrap_or_else(|| scope.clone());

    let mut any_anchor = in_scope.iter().any(|f| anchor_of(f).is_some());
    let mut seen: HashMap<String, usize> = HashMap::new();

    for f in &in_scope {
        if !is_under(f, &base) {
            // A file outside the chosen base (e.g. a readme next to the wrapper folder).
            out.skipped.push((*f).clone());
            continue;
        }
        let rel = if base.is_empty() { f.as_str() } else { &f[base.len() + 1..] };
        let name_lower = file_name(rel).to_ascii_lowercase();
        if !rel.contains('/') && is_meta_file(&name_lower) {
            out.skipped.push((*f).clone());
            continue;
        }
        let first = rel.split('/').next().unwrap_or("").to_ascii_lowercase();
        let rest = rel.split_once('/').map(|(_, r)| r).unwrap_or("");

        let mut push = |target_rel: String, kind: Kind, out: &mut Analysis| {
            let k = crate::paths::key(&target_rel);
            let pf = PlannedFile { src_rel: (*f).clone(), target_rel, kind };
            // Two files mapping to the same target: the later one wins.
            if let Some(&i) = seen.get(&k) {
                out.files[i] = pf;
            } else {
                seen.insert(k, out.files.len());
                out.files.push(pf);
            }
        };

        if name_lower.ends_with(".pak") {
            // REFramework only loads lowercase ".pak" from pak_mods.
            let stem = &rel[..rel.len() - 4];
            push(format!("pak_mods/{mod_id}/{stem}.pak"), Kind::Pak, &mut out);
            any_anchor = true;
        } else if first == "reframework" && !rest.is_empty() {
            let sub = rest.split('/').next().unwrap_or("").to_ascii_lowercase();
            let kind = match sub.as_str() {
                "plugins" => Kind::RefPlugin,
                "autorun" => Kind::RefScript,
                _ => Kind::RefData,
            };
            push(format!("reframework/{rest}"), kind, &mut out);
        } else if first == "natives" && !rest.is_empty() {
            push(format!("natives/{rest}"), Kind::Natives, &mut out);
        } else if !rel.contains('/') && (name_lower.ends_with(".dll") || name_lower.ends_with(".asi")) {
            push(rel.to_string(), Kind::RootDll, &mut out);
            if has_storage && name_lower.ends_with(".dll") {
                push(format!("_storage_/{rel}"), Kind::RootDll, &mut out);
            }
        } else {
            push(rel.to_string(), Kind::Loose, &mut out);
        }
    }

    out.base = base;
    out.guessed = !any_anchor && !out.files.is_empty();
    out
}

/// Re-place a plan for a Unity game that loads mods through BepInEx. Files already laid out
/// for the game keep their place; anything else is a plugin and goes in its own plugin folder,
/// because BepInEx never looks in the game's top folder.
pub fn for_bepinex(a: &mut Analysis, mod_id: &str) {
    for f in &mut a.files {
        let parts: Vec<&str> = f.src_rel.split('/').collect();
        let laid_out = parts[..parts.len() - 1]
            .iter()
            .position(|c| c.eq_ignore_ascii_case("bepinex") || c.to_ascii_lowercase().ends_with("_data"));
        let name = file_name(&f.src_rel).to_ascii_lowercase();
        if let Some(i) = laid_out {
            f.target_rel = parts[i..].join("/");
        } else if name != "winhttp.dll" && name != "doorstop_config.ini" {
            let rel = if a.base.is_empty() { f.src_rel.as_str() } else { &f.src_rel[a.base.len() + 1..] };
            f.target_rel = format!("BepInEx/plugins/{mod_id}/{rel}");
        }
        f.kind = if name == "winhttp.dll" { Kind::RootDll } else { Kind::Loose };
    }
    a.guessed = false;
}

#[cfg(test)]
mod bepinex_tests {
    use super::*;

    #[test]
    fn plugins_land_where_bepinex_loads_them() {
        let files: Vec<String> = [
            "Cool.dll",
            "assets/icon.png",
            "Wrap/BepInEx/plugins/Other.dll",
            "hollow_knight_Data/Managed/x.dll",
            "winhttp.dll",
            "readme.txt",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut a = analyze(&files, "m", None, false);
        for_bepinex(&mut a, "m");
        let mut got: Vec<&str> = a.files.iter().map(|f| f.target_rel.as_str()).collect();
        got.sort();
        assert_eq!(
            got,
            [
                "BepInEx/plugins/Other.dll",
                "BepInEx/plugins/m/Cool.dll",
                "BepInEx/plugins/m/assets/icon.png",
                "hollow_knight_Data/Managed/x.dll",
                "winhttp.dll",
            ]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    fn targets(a: &Analysis) -> Vec<(&str, Kind)> {
        a.files.iter().map(|f| (f.target_rel.as_str(), f.kind)).collect()
    }

    #[test]
    fn give_me_everything_layout() {
        let a = analyze(
            &v(&[
                "reframework/data/GiveMeEverything/GiveMeEverything-licenses.txt",
                "reframework/plugins/GiveMeEverything.dll",
            ]),
            "give-me-everything",
            None,
            true,
        );
        assert!(a.options.is_empty());
        assert_eq!(a.base, "");
        assert!(!a.guessed);
        assert_eq!(
            targets(&a),
            vec![
                ("reframework/data/GiveMeEverything/GiveMeEverything-licenses.txt", Kind::RefData),
                ("reframework/plugins/GiveMeEverything.dll", Kind::RefPlugin),
            ]
        );
        assert_eq!(a.kinds(), vec![Kind::RefPlugin, Kind::RefData]);
    }

    #[test]
    fn strips_wrapper_and_skips_meta() {
        let a = analyze(
            &v(&[
                "Cool Mod/modinfo.ini",
                "Cool Mod/screenshot.png",
                "Cool Mod/reframework/autorun/cool.lua",
                "readme.txt",
            ]),
            "cool",
            None,
            false,
        );
        assert_eq!(a.base, "Cool Mod");
        assert_eq!(targets(&a), vec![("reframework/autorun/cool.lua", Kind::RefScript)]);
        assert_eq!(a.skipped.len(), 3);
    }

    #[test]
    fn pak_goes_to_pak_mods_lowercased() {
        let a = analyze(&v(&["MyMod/Outfit.PAK", "MyMod/modinfo.ini"]), "my-mod", None, false);
        assert_eq!(a.base, "MyMod");
        assert_eq!(targets(&a), vec![("pak_mods/my-mod/Outfit.pak", Kind::Pak)]);
    }

    #[test]
    fn natives_and_root_dll_with_storage() {
        let a = analyze(
            &v(&["natives/STM/x.tex.123", "dinput8.dll", "reframework_revision.txt"]),
            "refw",
            None,
            true,
        );
        assert_eq!(
            targets(&a),
            vec![
                ("natives/STM/x.tex.123", Kind::Natives),
                ("dinput8.dll", Kind::RootDll),
                ("_storage_/dinput8.dll", Kind::RootDll),
                ("reframework_revision.txt", Kind::Loose),
            ]
        );
        assert!(!a.guessed);
    }

    #[test]
    fn options_need_a_pick() {
        let files = v(&[
            "Red/modinfo.ini",
            "Red/natives/a.tex",
            "Blue/modinfo.ini",
            "Blue/natives/a.tex",
        ]);
        let a = analyze(&files, "outfit", None, false);
        assert_eq!(a.options, vec!["Blue".to_string(), "Red".to_string()]);
        assert!(a.files.is_empty());
        let b = analyze(&files, "outfit", Some("Red"), false);
        assert_eq!(b.base, "Red");
        assert_eq!(targets(&b), vec![("natives/a.tex", Kind::Natives)]);
    }

    #[test]
    fn unknown_layout_is_guessed() {
        let a = analyze(&v(&["config/thing.ini"]), "x", None, false);
        assert!(a.guessed);
        assert_eq!(targets(&a), vec![("config/thing.ini", Kind::Loose)]);
    }
}
