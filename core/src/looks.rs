//! Looks marketplace: everything needed to apply a ReShade preset in one click, without the user
//! picking files. No network here (the app downloads); this module parses what was downloaded and
//! puts it in the game folder.
//!
//! - ReShade's own shader package list (`EffectPackages.ini`, used by its installer).
//! - Which packages a preset needs, from its `Techniques=` line.
//! - Installing a package zip's `Shaders/` and `Textures/` (never replacing existing files).
//! - The SFX preset database (sfx.thelazy.net): game search, preset table, screenshots.
//! - The DLL name ReShade must use for a game, from the graphics API its exe imports.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Where ReShade's installer reads its package list.
pub const PACKAGES_URL: &str = "https://raw.githubusercontent.com/crosire/reshade-shaders/list/EffectPackages.ini";

/// Packages installed when a preset names techniques Hilt can't place: the ones most presets use.
pub const COMMON: &[&str] = &[
    "Standard effects",
    "SweetFX by CeeJay.dk",
    "Legacy effects",
    "Color effects by prod80",
    "qUINT by Marty McFly",
    "iMMERSE by Marty McFly",
    "OtisFX by Otis_Inf",
    "AstrayFX by BlueSkyDefender",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    pub description: String,
    /// Relative to the game folder, `/` separators, e.g. `reshade-shaders/Shaders/qUINT`.
    pub install_path: String,
    pub texture_path: String,
    pub download_url: String,
    pub repository_url: String,
    pub effect_files: Vec<String>,
    pub deny_files: Vec<String>,
    pub required: bool,
}

fn clean_rel(p: &str) -> Option<String> {
    let p = p.trim().trim_start_matches(".\\").trim_start_matches("./").replace('\\', "/");
    let p = p.trim_end_matches('/').to_string();
    crate::paths::sanitize_rel(&p)
}

fn list(v: &str) -> Vec<String> {
    v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Parse `EffectPackages.ini`. Packages whose paths aren't plain relative paths, or whose download
/// isn't a GitHub https zip, are dropped.
pub fn parse_packages(ini: &str) -> Vec<Package> {
    let mut out = Vec::new();
    let mut cur: Option<Package> = None;
    let push = |p: Option<Package>, out: &mut Vec<Package>| {
        if let Some(p) = p
            && !p.name.is_empty()
            && !p.install_path.is_empty()
            && p.download_url.starts_with("https://github.com/")
        {
            out.push(p);
        }
    };
    for line in ini.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            push(cur.take(), &mut out);
            cur = Some(Package {
                name: String::new(),
                description: String::new(),
                install_path: String::new(),
                texture_path: String::new(),
                download_url: String::new(),
                repository_url: String::new(),
                effect_files: Vec::new(),
                deny_files: Vec::new(),
                required: false,
            });
            continue;
        }
        let (Some(p), Some((k, v))) = (cur.as_mut(), t.split_once('=')) else { continue };
        let v = v.trim();
        match k.trim() {
            "PackageName" => p.name = v.to_string(),
            "PackageDescription" => p.description = v.to_string(),
            "InstallPath" => p.install_path = clean_rel(v).unwrap_or_default(),
            "TextureInstallPath" => p.texture_path = clean_rel(v).unwrap_or_default(),
            "DownloadUrl" => p.download_url = v.to_string(),
            "RepositoryUrl" => p.repository_url = v.to_string(),
            "EffectFiles" => p.effect_files = list(v),
            "DenyEffectFiles" => p.deny_files = list(v),
            "Required" => p.required = v == "1",
            _ => {}
        }
    }
    push(cur, &mut out);
    out
}

/// A preset's techniques: `(technique, Some(file))` for `Name@File.fx`, `(technique, None)` for
/// the older bare `Name` form. Empty if the text isn't a ReShade 3+ preset.
pub fn preset_techniques(text: &str) -> Vec<(String, Option<String>)> {
    let line = text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        k.trim().eq_ignore_ascii_case("Techniques").then(|| v.trim().to_string())
    });
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for t in line.unwrap_or_default().split(',') {
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        let item = match t.split_once('@') {
            Some((n, f)) => (n.trim().to_string(), Some(f.trim().to_string())),
            None => (t.to_string(), None),
        };
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// True for a ReShade 3+ preset (has a `Techniques=` line).
pub fn is_preset(text: &str) -> bool {
    text.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("Techniques")))
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Needs {
    /// Package names to install (in package-list order), only ones not already satisfied.
    pub packages: Vec<String>,
    /// Effect files or techniques no package provides.
    pub unknown: Vec<String>,
}

/// Which packages a preset needs, given the effect files (`have_fx`, lowercase) and techniques
/// (`have_tech`, lowercase) already in the game.
pub fn needs(preset: &str, packages: &[Package], have_fx: &BTreeSet<String>, have_tech: &BTreeSet<String>) -> Needs {
    let mut want: BTreeSet<usize> = BTreeSet::new();
    let mut n = Needs::default();
    let mut common = false;
    let find = |file: &str| packages.iter().position(|p| p.effect_files.iter().any(|f| f.eq_ignore_ascii_case(file)));
    for (tech, file) in preset_techniques(preset) {
        match file {
            Some(f) => {
                if have_fx.contains(&f.to_lowercase()) {
                    continue;
                }
                match find(&f) {
                    Some(i) => {
                        want.insert(i);
                    }
                    None => n.unknown.push(f),
                }
            }
            None => {
                if have_tech.contains(&tech.to_lowercase()) || have_fx.contains(&format!("{}.fx", tech.to_lowercase())) {
                    continue;
                }
                // Old presets name only the technique; it is usually also the file's name.
                match find(&format!("{tech}.fx")) {
                    Some(i) => {
                        want.insert(i);
                    }
                    None => {
                        common = true;
                        n.unknown.push(tech);
                    }
                }
            }
        }
    }
    if common {
        for (i, p) in packages.iter().enumerate() {
            if COMMON.contains(&p.name.as_str()) {
                want.insert(i);
            }
        }
    }
    if !want.is_empty() {
        for (i, p) in packages.iter().enumerate() {
            if p.required {
                want.insert(i);
            }
        }
    }
    n.packages = want.into_iter().map(|i| packages[i].name.clone()).collect();
    n
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Added {
    pub added: usize,
    pub kept: usize,
}

/// Install a package zip (a GitHub archive: `<repo>-<branch>/Shaders/...`, `.../Textures/...`)
/// into the game. Existing files are kept, never replaced; denied effect files are skipped.
pub fn install_package(game: &Path, pkg: &Package, zip_path: &Path) -> Result<Added> {
    let f = fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|_| Error::msg(format!("{}: download isn't a zip", pkg.name)))?;
    let mut res = Added::default();
    let entry_name = |e: &zip::read::ZipFile<'_, _>| e.name().map(|n| n.to_string()).unwrap_or_default();
    let has_shaders = (0..z.len()).any(|i| z.by_index(i).map(|e| entry_name(&e).split('/').any(|s| s.eq_ignore_ascii_case("Shaders"))).unwrap_or(false));
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| Error::msg(e.to_string()))?;
        if e.is_dir() {
            continue;
        }
        let parts: Vec<String> = entry_name(&e).split('/').map(String::from).collect();
        let pos = |want: &str| parts.iter().position(|s| s.eq_ignore_ascii_case(want));
        let file = parts.last().cloned().unwrap_or_default();
        let lfile = file.to_lowercase();
        let dest = if let Some(i) = pos("Shaders") {
            Some((pkg.install_path.clone(), parts[i + 1..].join("/")))
        } else if let Some(i) = pos("Textures") {
            Some((if pkg.texture_path.is_empty() { "reshade-shaders/Textures".into() } else { pkg.texture_path.clone() }, parts[i + 1..].join("/")))
        } else if !has_shaders && (lfile.ends_with(".fx") || lfile.ends_with(".fxh")) {
            Some((pkg.install_path.clone(), file.clone()))
        } else {
            None
        };
        let Some((base, rest)) = dest else { continue };
        if pkg.deny_files.iter().any(|d| d.eq_ignore_ascii_case(&file)) {
            continue;
        }
        let Some(rest) = crate::paths::sanitize_rel(&rest) else { continue };
        let target = game.join(&base).join(&rest);
        if target.exists() {
            res.kept += 1;
            continue;
        }
        if let Some(p) = target.parent() {
            fs::create_dir_all(p)?;
        }
        let mut bytes = Vec::new();
        e.read_to_end(&mut bytes)?;
        fs::write(&target, bytes)?;
        res.added += 1;
    }
    if res.added + res.kept == 0 {
        return Err(Error::msg(format!("{}: no shader files in the download", pkg.name)));
    }
    Ok(res)
}

/// Technique names declared in every .fx file under the game's shader folder (lowercase).
pub fn techniques(game: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let re = regex::Regex::new(r"(?m)^\s*technique\s+([A-Za-z_][A-Za-z0-9_]*)").expect("valid");
    for e in walkdir::WalkDir::new(game.join("reshade-shaders")).max_depth(8).into_iter().flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if e.file_type().is_file() && n.ends_with(".fx") {
            let text = fs::read(e.path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            for c in re.captures_iter(&text) {
                out.insert(c[1].to_lowercase());
            }
        }
    }
    out
}

/// One of Hilt's own presets (`catalog/looks/looks.toml`).
#[derive(Debug, Clone, Deserialize)]
pub struct HiltLook {
    pub id: String,
    pub file: String,
    pub title: String,
    pub description: String,
}

pub fn parse_hilt_looks(text: &str) -> Vec<HiltLook> {
    #[derive(Deserialize)]
    struct F {
        look: Vec<HiltLook>,
    }
    toml::from_str::<F>(text).map(|f| f.look).unwrap_or_default()
}

// ---------- graphics API ----------

fn imports_of(bytes: &[u8]) -> Vec<String> {
    let u16_at = |o: usize| bytes.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut out = Vec::new();
    let Some(pe) = u32_at(0x3C) else { return out };
    if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
        return out;
    }
    let (Some(nsec), Some(opt_size)) = (u16_at(pe + 6), u16_at(pe + 20)) else { return out };
    let opt = pe + 24;
    let dirs = match u16_at(opt) {
        Some(0x20b) => opt + 112,
        Some(0x10b) => opt + 96,
        _ => return out,
    };
    let sections: Vec<(usize, usize, usize)> = (0..nsec)
        .filter_map(|i| {
            let s = opt + opt_size + i * 40;
            Some((u32_at(s + 12)?, u32_at(s + 8)?.max(u32_at(s + 16)?), u32_at(s + 20)?))
        })
        .collect();
    let off = |rva: usize| sections.iter().find(|(va, size, _)| rva >= *va && rva < va + size).map(|(va, _, raw)| rva - va + raw);
    let name_at = |rva: usize| {
        let o = off(rva)?;
        let end = bytes.get(o..)?.iter().position(|&c| c == 0)?;
        Some(String::from_utf8_lossy(&bytes[o..o + end]).to_lowercase())
    };
    // Import directory (1): 20-byte descriptors, name RVA at +12. Delay imports (13): 32 bytes, +4.
    for (dir, size, name_off) in [(1usize, 20usize, 12usize), (13, 32, 4)] {
        let Some(rva) = u32_at(dirs + dir * 8).filter(|&r| r != 0) else { continue };
        let Some(mut o) = off(rva) else { continue };
        for _ in 0..512 {
            match u32_at(o + name_off) {
                Some(0) | None => break,
                Some(n) => {
                    if let Some(s) = name_at(n) {
                        out.push(s);
                    }
                }
            }
            o += size;
        }
    }
    out
}

/// The file name ReShade must have in this game's folder, from the graphics API the exe uses.
/// `Err` for a Vulkan-only game, where ReShade needs its own installer (it registers a layer).
pub fn reshade_dll_for(exe: &Path) -> std::result::Result<&'static str, String> {
    let bytes = fs::read(exe).unwrap_or_default();
    let imports = imports_of(&bytes);
    let has = |n: &str| imports.iter().any(|i| i == n);
    // DirectX 10-12 first: many DX11 games also import d3d9.dll for small helpers (Sekiro does).
    if ["d3d11.dll", "d3d12.dll", "dxgi.dll", "d3d10.dll", "d3d10_1.dll"].iter().any(|n| has(n)) {
        return Ok("dxgi.dll");
    }
    if has("d3d9.dll") {
        return Ok("d3d9.dll");
    }
    if has("opengl32.dll") {
        return Ok("opengl32.dll");
    }
    if has("vulkan-1.dll") {
        return Err("This game draws with Vulkan. ReShade needs its own installer for Vulkan games.".into());
    }
    Ok("dxgi.dll")
}

// ---------- SFX preset database (sfx.thelazy.net) ----------

pub const SFX: &str = "https://sfx.thelazy.net";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SfxGame {
    pub id: u32,
    pub title: String,
}

/// `/games/game/search/?query=` answers `{"Games": [{"title": ..., "url": "/games/game/2480/"}]}`.
pub fn parse_sfx_search(json: &str) -> Vec<SfxGame> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let mut out = Vec::new();
    for g in v.get("Games").and_then(|g| g.as_array()).into_iter().flatten() {
        let title = g.get("title").and_then(|t| t.as_str()).unwrap_or_default();
        let url = g.get("url").and_then(|u| u.as_str()).unwrap_or_default();
        if let Some(id) = url.strip_prefix("/games/game/").and_then(|r| r.trim_end_matches('/').parse().ok()) {
            out.push(SfxGame { id, title: html_text(title) });
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SfxPreset {
    pub id: u32,
    pub title: String,
    pub added: String,
    pub author: String,
    pub screenshots: u32,
    pub downloads: u32,
    /// The shader the preset is for, as the site names it ("ReShade", "SweetFX 2.0", "eFX" ...).
    pub shader: String,
}

/// Decode the few HTML entities the site uses.
fn html_text(s: &str) -> String {
    s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&#x27;", "'").replace("&lt;", "<").replace("&gt;", ">").trim().to_string()
}

/// Rows of a game page's preset table.
pub fn parse_sfx_game(html: &str) -> Vec<SfxPreset> {
    let re = regex::Regex::new(
        r#"(?s)<tr>\s*<td><a href="/games/preset/(\d+)/">([^<]*)</a></td>\s*<td>([^<]*)</td>\s*<td>(?:<a href="[^"]*">)?([^<]*)(?:</a>)?\s*</td>\s*<td>(\d+)</td>\s*<td>(\d+)</td>\s*<td>(?:<a href="[^"]*">)?([^<]*)"#,
    )
    .expect("valid");
    re.captures_iter(html)
        .filter_map(|c| {
            Some(SfxPreset {
                id: c[1].parse().ok()?,
                title: html_text(&c[2]),
                added: html_text(&c[3]),
                author: html_text(&c[4]),
                screenshots: c[5].parse().unwrap_or(0),
                downloads: c[6].parse().unwrap_or(0),
                shader: html_text(&c[7]),
            })
        })
        .collect()
}

/// Only ReShade presets can be applied (SweetFX 1/2, eFX and others need their own injectors).
pub fn sfx_is_reshade(p: &SfxPreset) -> bool {
    p.shader.to_lowercase().contains("reshade")
}

/// Screenshot thumbnails on a preset page, as absolute URLs (at most 6).
pub fn parse_sfx_images(html: &str) -> Vec<String> {
    let re = regex::Regex::new(r#""(/media/smallthumb/[^"<>\s]+\.(?:jpg|jpeg|png|webp))""#).expect("valid");
    let mut out: Vec<String> = Vec::new();
    for c in re.captures_iter(html) {
        let u = format!("{SFX}{}", &c[1]);
        if !out.contains(&u) {
            out.push(u);
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

/// A safe file name for a downloaded preset, e.g. `SFX 10282 - Sekiro GamesReshade.ini`.
pub fn preset_file_name(source: &str, id: &str, title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_()".contains(c) { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clean: String = clean.chars().take(60).collect();
    format!("{source} {id} - {}.ini", if clean.is_empty() { "Preset".into() } else { clean })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const INI: &str = "[00]\r\nEnabled=1\r\nRequired=1\r\nPackageName=Standard effects\r\nInstallPath=.\\reshade-shaders\\Shaders\r\nTextureInstallPath=.\\reshade-shaders\\Textures\r\nDownloadUrl=https://github.com/crosire/reshade-shaders/archive/slim.zip\r\nEffectFiles=Deband.fx,UIMask.fx\r\n\r\n[01]\r\nPackageName=SweetFX by CeeJay.dk\r\nInstallPath=.\\reshade-shaders\\Shaders\r\nTextureInstallPath=.\\reshade-shaders\\Textures\r\nDownloadUrl=https://github.com/CeeJayDK/SweetFX/archive/master.zip\r\nEffectFiles=Vibrance.fx,Levels.fx,Curves.fx\r\nDenyEffectFiles=Template.fx\r\n\r\n[02]\r\nPackageName=Legacy effects\r\nInstallPath=.\\reshade-shaders\\Shaders\r\nDownloadUrl=https://github.com/crosire/reshade-shaders/archive/legacy.zip\r\nEffectFiles=Colourfulness.fx\r\n\r\n[03]\r\nPackageName=qUINT by Marty McFly\r\nInstallPath=.\\reshade-shaders\\Shaders\\qUINT\r\nTextureInstallPath=.\\reshade-shaders\\Textures\\qUINT\r\nDownloadUrl=https://github.com/martymcmodding/qUINT/archive/master.zip\r\nEffectFiles=qUINT_mxao.fx\r\n\r\n[04]\r\nPackageName=Evil\r\nInstallPath=..\\..\\Windows\r\nDownloadUrl=https://github.com/x/y.zip\r\n\r\n[05]\r\nPackageName=Not GitHub\r\nInstallPath=.\\reshade-shaders\\Shaders\r\nDownloadUrl=http://example.com/a.zip\r\n";

    #[test]
    fn parses_packages_and_drops_unsafe_ones() {
        let p = parse_packages(INI);
        assert_eq!(p.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Standard effects", "SweetFX by CeeJay.dk", "Legacy effects", "qUINT by Marty McFly"]);
        assert!(p[0].required && !p[1].required);
        assert_eq!(p[3].install_path, "reshade-shaders/Shaders/qUINT");
        assert_eq!(p[3].texture_path, "reshade-shaders/Textures/qUINT");
        assert_eq!(p[1].deny_files, ["Template.fx"]);
        assert_eq!(p[1].effect_files.len(), 3);
    }

    #[test]
    fn works_out_which_packages_a_preset_needs() {
        let pk = parse_packages(INI);
        let none = BTreeSet::new();
        // New form, one known file, one unknown file.
        let n = needs("Techniques=MXAO@qUINT_mxao.fx,Vibrance@Vibrance.fx,X@Mystery.fx\n", &pk, &none, &none);
        assert_eq!(n.packages, ["Standard effects", "SweetFX by CeeJay.dk", "qUINT by Marty McFly"]);
        assert_eq!(n.unknown, ["Mystery.fx"]);
        // Already installed: nothing to do (and no Required package dragged in).
        let have: BTreeSet<String> = ["vibrance.fx".to_string()].into();
        assert_eq!(needs("Techniques=Vibrance@Vibrance.fx\n", &pk, &have, &none), Needs::default());
        // Old form: technique names; known by file name, unknown pulls the common bundle.
        let n = needs("Techniques=Levels,Colourfulness\n", &pk, &none, &none);
        assert_eq!(n.packages, ["Standard effects", "SweetFX by CeeJay.dk", "Legacy effects"]);
        let n = needs("Techniques=Levels,Clarity\n", &pk, &none, &none);
        assert!(n.packages.contains(&"qUINT by Marty McFly".to_string()) && n.unknown == ["Clarity"], "{n:?}");
        let tech: BTreeSet<String> = ["clarity".to_string(), "levels".to_string()].into();
        assert_eq!(needs("Techniques=Levels,Clarity\n", &pk, &none, &tech), Needs::default());
        assert!(preset_techniques("KeyX=1\n").is_empty() && !is_preset("Foo=1\n") && is_preset("techniques=A\n"));
    }

    fn zip_with(files: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
        let f = tempfile::Builder::new().suffix(".zip").tempfile().unwrap();
        let mut z = zip::ZipWriter::new(f.reopen().unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
        f
    }

    #[test]
    fn installs_a_package_without_replacing_files() {
        let pk = parse_packages(INI);
        let d = tempfile::tempdir().unwrap();
        let g = d.path();
        fs::create_dir_all(g.join("reshade-shaders/Shaders/qUINT")).unwrap();
        fs::write(g.join("reshade-shaders/Shaders/qUINT/qUINT_common.fxh"), b"mine").unwrap();
        let z = zip_with(&[
            ("qUINT-master/README.md", b"x"),
            ("qUINT-master/Shaders/qUINT_mxao.fx", b"technique MXAO\n{ }"),
            ("qUINT-master/Shaders/qUINT_common.fxh", b"theirs"),
            ("qUINT-master/Shaders/../../evil.fx", b"no"),
            ("qUINT-master/Textures/noise.png", b"png"),
        ]);
        let r = install_package(g, &pk[3], z.path()).unwrap();
        assert_eq!(r, Added { added: 2, kept: 1 });
        assert_eq!(fs::read(g.join("reshade-shaders/Shaders/qUINT/qUINT_common.fxh")).unwrap(), b"mine");
        assert!(g.join("reshade-shaders/Textures/qUINT/noise.png").is_file());
        assert!(!g.join("evil.fx").exists() && !d.path().parent().unwrap().join("evil.fx").exists());
        assert!(techniques(g).contains("mxao"));
        // Denied files are skipped; a zip with no shaders is an error.
        let z = zip_with(&[("SweetFX-master/Shaders/Template.fx", b"t"), ("SweetFX-master/Shaders/Vibrance.fx", b"v")]);
        assert_eq!(install_package(g, &pk[1], z.path()).unwrap().added, 1);
        assert!(!g.join("reshade-shaders/Shaders/Template.fx").exists());
        let z = zip_with(&[("x/readme.txt", b"t")]);
        assert!(install_package(g, &pk[1], z.path()).is_err());
    }

    /// A minimal PE32+ that imports the given DLLs.
    fn pe_importing(dlls: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // one section
        b[0x94..0x96].copy_from_slice(&240u16.to_le_bytes()); // optional header size
        let opt = 0x98;
        b[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        // Import directory at RVA 0x1000 (= file 0x200).
        b[opt + 112 + 8..opt + 112 + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        let s = opt + 240;
        b[s + 8..s + 12].copy_from_slice(&0x200u32.to_le_bytes());
        b[s + 12..s + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        b[s + 16..s + 20].copy_from_slice(&0x200u32.to_le_bytes());
        b[s + 20..s + 24].copy_from_slice(&0x200u32.to_le_bytes());
        let mut name_rva = 0x1100u32;
        for (i, d) in dlls.iter().enumerate() {
            let desc = 0x200 + i * 20;
            b[desc + 12..desc + 16].copy_from_slice(&name_rva.to_le_bytes());
            let o = (name_rva - 0x1000 + 0x200) as usize;
            b[o..o + d.len()].copy_from_slice(d.as_bytes());
            name_rva += 0x20;
        }
        b
    }

    #[test]
    fn picks_the_reshade_dll_from_imports() {
        let d = tempfile::tempdir().unwrap();
        let check = |dlls: &[&str]| {
            let p = d.path().join("g.exe");
            fs::write(&p, pe_importing(dlls)).unwrap();
            reshade_dll_for(&p)
        };
        assert_eq!(check(&["KERNEL32.dll", "d3d11.dll"]), Ok("dxgi.dll"));
        assert_eq!(check(&["d3d9.dll", "d3d11.dll"]), Ok("dxgi.dll"), "DX11 game with a d3d9 helper (Sekiro)");
        assert_eq!(check(&["d3d9.dll"]), Ok("d3d9.dll"));
        assert_eq!(check(&["OPENGL32.dll", "user32.dll"]), Ok("opengl32.dll"));
        assert!(check(&["vulkan-1.dll"]).is_err());
        assert_eq!(check(&["kernel32.dll"]), Ok("dxgi.dll"), "unknown: DirectX 10-12 is the common case");
        assert_eq!(imports_of(&pe_importing(&["A.dll", "b.DLL"])), ["a.dll", "b.dll"]);
    }

    /// The real files saved during research (research-local is git-ignored; skipped without it).
    #[test]
    fn real_package_list_and_pages() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../research-local/looks");
        let Ok(ini) = fs::read_to_string(dir.join("EffectPackages.ini")) else { return };
        let p = parse_packages(&ini);
        assert!(p.len() >= 40, "{}", p.len());
        for name in COMMON {
            assert!(p.iter().any(|x| x.name == *name), "{name} missing from ReShade's list");
        }
        assert_eq!(p.iter().filter(|x| x.required).count(), 1);
        if let Ok(html) = fs::read_to_string(dir.join("pages/game864.html")) {
            let rows = parse_sfx_game(&html);
            assert!(rows.len() >= 5 && rows.iter().any(sfx_is_reshade), "{}", rows.len());
        }
    }

    #[test]
    fn parses_the_sfx_site() {
        let s = parse_sfx_search(r#"{"Games": [{"title": "Sekiro: Shadows Die Twice", "url": "/games/game/2480/"}, {"title": "Bad", "url": "/x/"}]}"#);
        assert_eq!(s, [SfxGame { id: 2480, title: "Sekiro: Shadows Die Twice".into() }]);
        let html = r#"<table class="list"><tr><th>Preset</th></tr>
            <tr>
                <td><a href="/games/preset/10282/">Sekiro &amp; Co</a></td>
                
                <td>Dec. 29, 2019</td>
                <td><a href="/users/u/GamesReshade/">GamesReshade</a>
</td>
                <td>5</td>
                <td>2268</td>
                <td><a href="/games/shader/21/">ReShade</a></td>
            </tr>
            <tr>
                <td><a href="/games/preset/11280/">7days</a></td>
                <td>March 6, 2021</td>
                <td><a href="/users/u/p90bot/">p90bot</a></td>
                <td>0</td>
                <td>1093</td>
                <td><a href="/games/shader/19/">SweetFX 2.0</a></td>
            </tr></table>"#;
        let p = parse_sfx_game(html);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].id, p[0].title.as_str(), p[0].author.as_str(), p[0].downloads, p[0].screenshots), (10282, "Sekiro & Co", "GamesReshade", 2268, 5));
        assert!(sfx_is_reshade(&p[0]) && !sfx_is_reshade(&p[1]));
        let imgs = parse_sfx_images(r#"<img src="/static/logo.png"><a href="/media/smallthumb/2020/09/22/a.png"><img src="/media/smallthumb/2020/09/22/a.png">"#);
        assert_eq!(imgs, ["https://sfx.thelazy.net/media/smallthumb/2020/09/22/a.png"]);
        assert_eq!(preset_file_name("SFX", "10282", "✅ Sekiro: Games/Reshade"), "SFX 10282 - Sekiro Games Reshade.ini");
        assert_eq!(preset_file_name("SFX", "1", "///"), "SFX 1 - Preset.ini");
    }
}
