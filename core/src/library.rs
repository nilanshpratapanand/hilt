//! The mod library: every imported mod lives extracted in
//! `<lib>/<mod-id>/files/` with its metadata in `<lib>/<mod-id>/mod.json`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::analyze::{self, Analysis};
use crate::paths::{self, join};
use crate::{archive, modinfo, Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LibraryMod {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub category: Option<String>,
    pub nexus_id: Option<u32>,
    /// File name of the archive or folder it was imported from.
    pub source: String,
    pub imported_at: u64,
    /// Chosen option folder when the archive has alternatives.
    pub option: Option<String>,
    /// Preview image, relative to the mod's `files` folder.
    pub screenshot: Option<String>,
}

pub struct Library {
    pub root: PathBuf,
}

/// What we can tell from a download's file name.
#[derive(Debug, PartialEq)]
pub struct NameParts {
    pub name: String,
    pub version: Option<String>,
    pub nexus_id: Option<u32>,
}

/// Understands Vortex names ("Name 363 1.7.0 2026-11-17T01-11Z nyAZNpwrc") and
/// Nexus download names ("Name-363-1-7-0-1794996195").
pub fn parse_file_name(stem: &str) -> NameParts {
    let vortex = regex::Regex::new(
        r"^(?P<name>.+?) (?P<id>\d+) (?P<ver>\S+) \d{4}-\d{2}-\d{2}T\d{2}-\d{2}Z \S+$",
    )
    .unwrap();
    if let Some(c) = vortex.captures(stem) {
        return NameParts {
            name: c["name"].trim().to_string(),
            version: Some(c["ver"].to_string()),
            nexus_id: c["id"].parse().ok(),
        };
    }
    let nexus = regex::Regex::new(r"^(?P<name>.+?)-(?P<id>\d+)-(?P<ver>\d[0-9a-zA-Z-]*?)-(?P<ts>\d{9,11})$").unwrap();
    if let Some(c) = nexus.captures(stem) {
        return NameParts {
            name: c["name"].replace('_', " ").trim().to_string(),
            version: Some(c["ver"].replace('-', ".")),
            nexus_id: c["id"].parse().ok(),
        };
    }
    NameParts { name: stem.replace('_', " ").trim().to_string(), version: None, nexus_id: None }
}

/// Remove a trailing " - <game name>" that many Nexus mods add.
pub fn tidy_name(name: &str, game_name: &str) -> String {
    let simplify = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    if let Some((head, tail)) = name.rsplit_once(" - ")
        && !head.trim().is_empty() && simplify(tail) == simplify(game_name) {
            return head.trim().to_string();
        }
    name.to_string()
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').chars().take(48).collect::<String>();
    if out.is_empty() { "mod".into() } else { out.trim_end_matches('-').to_string() }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Library {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Library { root: root.into() }
    }

    pub fn mod_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub fn files_dir(&self, id: &str) -> PathBuf {
        self.root.join(id).join("files")
    }

    pub fn list(&self) -> Result<Vec<LibraryMod>> {
        let mut out = Vec::new();
        let Ok(rd) = fs::read_dir(&self.root) else { return Ok(out) };
        for e in rd.flatten() {
            let p = e.path().join("mod.json");
            if let Ok(bytes) = fs::read(&p)
                && let Ok(m) = serde_json::from_slice::<LibraryMod>(&bytes) {
                    out.push(m);
                }
        }
        out.sort_by_key(|a| a.name.to_lowercase());
        Ok(out)
    }

    pub fn get(&self, id: &str) -> Result<LibraryMod> {
        let bytes = fs::read(self.mod_dir(id).join("mod.json"))
            .map_err(|_| Error::msg("That mod isn't in the library any more."))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn save(&self, m: &LibraryMod) -> Result<()> {
        paths::write_atomic(&self.mod_dir(&m.id).join("mod.json"), &serde_json::to_vec_pretty(m)?)?;
        Ok(())
    }

    pub fn has_source(&self, source_name: &str) -> bool {
        self.list().map(|l| l.iter().any(|m| m.source.eq_ignore_ascii_case(source_name))).unwrap_or(false)
    }

    /// Import an archive (.zip/.7z) or an extracted folder.
    pub fn import(&self, src: &Path, game_name: &str) -> Result<LibraryMod> {
        let source = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| Error::msg("Bad path"))?;
        if self.has_source(&source) {
            return Err(Error::msg(format!("\"{source}\" is already in your library.")));
        }
        let is_dir = src.is_dir();
        if !is_dir && !src.is_file() {
            return Err(Error::msg(format!("File not found: {}", src.display())));
        }
        let stem = if is_dir {
            source.clone()
        } else {
            src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| source.clone())
        };
        let parts = parse_file_name(&stem);

        fs::create_dir_all(&self.root)?;
        let mut id = slug(&tidy_name(&parts.name, game_name));
        let base_id = id.clone();
        let mut n = 2;
        while self.mod_dir(&id).exists() {
            id = format!("{base_id}-{n}");
            n += 1;
        }

        let tmp = self.root.join(format!(".importing-{id}"));
        let _ = fs::remove_dir_all(&tmp);
        let extracted = if is_dir {
            archive::copy_folder(src, &tmp.join("files"))
        } else {
            archive::extract(src, &tmp.join("files"))
        };
        match extracted {
            Ok(0) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(Error::msg("That archive is empty."));
            }
            Ok(_) => {}
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(e);
            }
        }
        fs::rename(&tmp, self.mod_dir(&id))?;

        let mut m = LibraryMod {
            id: id.clone(),
            name: tidy_name(&parts.name, game_name),
            version: parts.version,
            author: None,
            description: None,
            category: None,
            nexus_id: parts.nexus_id,
            source,
            imported_at: now(),
            option: None,
            screenshot: None,
        };
        self.refresh_info(&mut m)?;
        self.save(&m)?;
        Ok(m)
    }

    /// Fill name/author/etc. from modinfo.ini and find a preview image, looking in
    /// the chosen option folder (or the mod root).
    pub fn refresh_info(&self, m: &mut LibraryMod) -> Result<()> {
        let files = paths::list_files(&self.files_dir(&m.id))?;
        let a = analyze::analyze(&files, &m.id, m.option.as_deref(), false);
        let base = if a.options.is_empty() || m.option.is_some() { a.base.clone() } else { String::new() };
        let in_dir = |f: &String, dir: &str| -> bool {
            let parent = f.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
            parent == dir
        };
        // modinfo.ini in the base folder, else the archive root.
        let info_rel = [base.as_str(), ""].iter().find_map(|dir| {
            files.iter().find(|f| in_dir(f, dir) && f.rsplit('/').next().unwrap_or("").eq_ignore_ascii_case("modinfo.ini"))
        });
        let mut screenshot: Option<String> = None;
        if let Some(rel) = info_rel {
            let text = fs::read(join(&self.files_dir(&m.id), rel)).map(|b| String::from_utf8_lossy(&b).into_owned())?;
            let info = modinfo::parse(&text);
            if let Some(n) = info.name { m.name = n; }
            if info.version.is_some() { m.version = info.version; }
            m.author = info.author.or(m.author.take());
            m.description = info.description.or(m.description.take());
            m.category = info.category.or(m.category.take());
            if let Some(s) = info.screenshot {
                let dir = rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                let cand = if dir.is_empty() { s } else { format!("{dir}/{s}") };
                if files.iter().any(|f| f.eq_ignore_ascii_case(&cand)) {
                    screenshot = Some(cand);
                }
            }
        }
        if screenshot.is_none() {
            screenshot = [base.as_str(), ""].iter().find_map(|dir| {
                files.iter().find(|f| {
                    let name = f.rsplit('/').next().unwrap_or("").to_lowercase();
                    in_dir(f, dir) && (name == "screenshot.png" || name == "screenshot.jpg" || name == "screenshot.jpeg")
                }).cloned()
            });
        }
        m.screenshot = screenshot;
        Ok(())
    }

    pub fn analysis(&self, m: &LibraryMod, has_storage: bool) -> Result<Analysis> {
        let files = paths::list_files(&self.files_dir(&m.id))?;
        Ok(analyze::analyze(&files, &m.id, m.option.as_deref(), has_storage))
    }

    pub fn set_option(&self, id: &str, option: &str) -> Result<LibraryMod> {
        let mut m = self.get(id)?;
        let a = self.analysis(&m, false)?;
        if !a.options.iter().any(|o| o == option) {
            return Err(Error::msg("That option doesn't exist in this mod."));
        }
        m.option = Some(option.to_string());
        self.refresh_info(&mut m)?;
        self.save(&m)?;
        Ok(m)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let dir = self.mod_dir(id);
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_download_names() {
        assert_eq!(
            parse_file_name("Give Me Everything - Onimusha Way of the Sword 363 1.7.0 2026-11-17T01-11Z nyAZNpwrc"),
            NameParts { name: "Give Me Everything - Onimusha Way of the Sword".into(), version: Some("1.7.0".into()), nexus_id: Some(363) }
        );
        assert_eq!(
            parse_file_name("Aggressive AI-120-1-2-1794996195"),
            NameParts { name: "Aggressive AI".into(), version: Some("1.2".into()), nexus_id: Some(120) }
        );
        assert_eq!(parse_file_name("my_mod").name, "my mod");
        assert_eq!(tidy_name("Give Me Everything - Onimusha Way of the Sword", "Onimusha: Way of the Sword"), "Give Me Everything");
        assert_eq!(tidy_name("A - B", "Onimusha"), "A - B");
        assert_eq!(slug("Give Me Everything!"), "give-me-everything");
        assert_eq!(slug("???"), "mod");
    }

    #[test]
    fn import_zip_with_modinfo_and_duplicate_guard() {
        let d = tempfile::tempdir().unwrap();
        let zpath = d.path().join("Cool Mod-55-2-0-1794996195.zip");
        {
            let mut z = zip::ZipWriter::new(fs::File::create(&zpath).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("Cool/modinfo.ini", o).unwrap();
            z.write_all(b"name=Cool Thing\nauthor=Someone\ndescription=Does stuff\n").unwrap();
            z.start_file("Cool/screenshot.jpg", o).unwrap();
            z.write_all(b"jpg").unwrap();
            z.start_file("Cool/reframework/autorun/cool.lua", o).unwrap();
            z.write_all(b"--").unwrap();
            z.finish().unwrap();
        }
        let lib = Library::new(d.path().join("lib"));
        let m = lib.import(&zpath, "Onimusha: Way of the Sword").unwrap();
        assert_eq!(m.id, "cool-mod");
        assert_eq!(m.name, "Cool Thing");
        assert_eq!(m.author.as_deref(), Some("Someone"));
        assert_eq!(m.version.as_deref(), Some("2.0"));
        assert_eq!(m.nexus_id, Some(55));
        assert_eq!(m.screenshot.as_deref(), Some("Cool/screenshot.jpg"));
        assert_eq!(lib.list().unwrap(), vec![m.clone()]);
        assert!(lib.import(&zpath, "x").is_err(), "same file twice");
        let a = lib.analysis(&m, false).unwrap();
        assert_eq!(a.files.len(), 1);
        lib.remove(&m.id).unwrap();
        assert!(lib.list().unwrap().is_empty());
    }

    #[test]
    fn options_flow() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Outfit");
        for c in ["Red", "Blue"] {
            fs::create_dir_all(src.join(c).join("natives")).unwrap();
            fs::write(src.join(c).join("natives/a.tex"), c).unwrap();
            fs::write(src.join(c).join("modinfo.ini"), format!("name=Outfit {c}")).unwrap();
        }
        let lib = Library::new(d.path().join("lib"));
        let m = lib.import(&src, "Game").unwrap();
        let a = lib.analysis(&m, false).unwrap();
        assert_eq!(a.options, vec!["Blue", "Red"]);
        let m = lib.set_option(&m.id, "Red").unwrap();
        assert_eq!(m.name, "Outfit Red");
        let a = lib.analysis(&m, false).unwrap();
        assert_eq!(a.files[0].target_rel, "natives/a.tex");
        assert!(lib.set_option(&m.id, "Green").is_err());
    }
}
