//! ReShade: presets, the shaders they need, and installing ReShade itself.
//!
//! A preset is an .ini whose `Techniques=` line lists `Technique@File.fx` entries; ReShade loads
//! the file named by `PresetPath=` in ReShade.ini and looks for the .fx files in
//! `EffectSearchPaths`. Imported presets live in `<game>/reshade-presets/`. Shaders bundled with
//! a preset are added to `reshade-shaders/` only when the file isn't there yet, so a user's own
//! shaders are never replaced.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::deploy::{DeployState, Deployer, Item};
use crate::{Error, Result};

pub const RESHADE_ID: &str = "_framework_reshade";
/// The ReShade build Hilt downloads by itself (from reshade.me, checked against this hash).
pub const RESHADE_VERSION: &str = "6.8.0";
pub const RESHADE_URL: &str = "https://reshade.me/downloads/ReShade_Setup_6.8.0.exe";
pub const RESHADE_SHA256: &str = "207aea16205fbf952bc8fe1879966672454cf04002e7ad34237c7990a5b3c0b4";
pub const PRESET_DIR: &str = "reshade-presets";
const SHADER_DIR: &str = "reshade-shaders/Shaders";
const TEXTURE_DIR: &str = "reshade-shaders/Textures";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Preset {
    /// File name without .ini.
    pub name: String,
    /// Relative to the game folder, `/` separators.
    pub rel: String,
    /// Effect files the preset turns on, e.g. `Colourfulness.fx`.
    pub effects: Vec<String>,
    /// Effects whose .fx file isn't in any shader folder.
    pub missing: Vec<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct State {
    /// ReShade.ini present and a ReShade DLL next to the exe.
    pub installed: bool,
    /// Which DLL name ReShade sits under (dxgi.dll, d3d11.dll ...).
    pub dll: Option<String>,
    pub shader_count: usize,
    pub presets: Vec<Preset>,
}

const DLL_NAMES: &[&str] = &["dxgi.dll", "d3d11.dll", "d3d12.dll", "d3d9.dll", "opengl32.dll", "dinput8.dll"];

/// True if the file contains ReShade's name (ReShade's DLLs do; other dxgi.dll wrappers don't).
fn is_reshade_dll(p: &Path) -> bool {
    let Ok(bytes) = fs::read(p) else { return false };
    bytes.windows(7).any(|w| w == b"ReShade")
}

fn read_ini(p: &Path) -> String {
    fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn ini_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
    })
}

/// Effect files named in a preset's `Techniques=` line.
pub fn preset_effects(text: &str) -> Option<Vec<String>> {
    let line = ini_value(text, "Techniques")?;
    let mut out: Vec<String> = Vec::new();
    for t in line.split(',') {
        if let Some((_, file)) = t.trim().split_once('@') {
            let f = file.trim().to_string();
            if !f.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&f)) {
                out.push(f);
            }
        }
    }
    Some(out)
}

fn rel_of(game: &Path, p: &Path) -> String {
    p.strip_prefix(game).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Every .fx file ReShade can see, lowercase file names.
pub fn shaders(game: &Path) -> BTreeSet<String> {
    let ini = read_ini(&game.join("ReShade.ini"));
    let mut dirs: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(v) = ini_value(&ini, "EffectSearchPaths") {
        for part in v.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let recursive = part.ends_with("**");
            let clean = part.trim_end_matches('*').trim_end_matches(['\\', '/']).trim_start_matches(".\\").trim_start_matches("./");
            let p = PathBuf::from(clean.replace('\\', "/"));
            dirs.push((if p.is_absolute() { p } else { game.join(p) }, recursive));
        }
    }
    dirs.push((game.join(SHADER_DIR), true));
    let mut out = BTreeSet::new();
    for (d, rec) in dirs {
        let depth = if rec { 8 } else { 1 };
        for e in walkdir::WalkDir::new(&d).max_depth(depth).into_iter().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if e.file_type().is_file() && n.ends_with(".fx") {
                out.insert(n);
            }
        }
    }
    out
}

fn active_preset(game: &Path) -> Option<String> {
    let v = ini_value(&read_ini(&game.join("ReShade.ini")), "PresetPath")?;
    let v = v.trim_start_matches(".\\").trim_start_matches("./").replace('\\', "/");
    Some(v.to_lowercase())
}

/// Preset files: .ini files in the game folder and in reshade-presets/ that have `Techniques=`.
pub fn presets(game: &Path) -> Vec<Preset> {
    let fx = shaders(game);
    // Older presets name only techniques (`Techniques=Levels,Clarity`): look those up in the
    // techniques the installed .fx files declare.
    let mut tech: Option<BTreeSet<String>> = None;
    let active = active_preset(game);
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = fs::read_dir(game) {
        files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_file()));
    }
    for e in walkdir::WalkDir::new(game.join(PRESET_DIR)).max_depth(3).into_iter().flatten() {
        if e.file_type().is_file() {
            files.push(e.into_path());
        }
    }
    let mut out = Vec::new();
    for p in files {
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !name.ends_with(".ini") || name == "reshade.ini" {
            continue;
        }
        let text = read_ini(&p);
        let Some(mut effects) = preset_effects(&text) else { continue };
        let rel = rel_of(game, &p);
        let mut missing: Vec<String> = effects.iter().filter(|e| !fx.contains(&e.to_lowercase())).cloned().collect();
        for (t, file) in crate::looks::preset_techniques(&text) {
            if file.is_some() {
                continue;
            }
            effects.push(t.clone());
            let known = tech.get_or_insert_with(|| crate::looks::techniques(game));
            if !known.contains(&t.to_lowercase()) && !fx.contains(&format!("{}.fx", t.to_lowercase())) {
                missing.push(t);
            }
        }
        out.push(Preset {
            name: p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            active: active.as_deref() == Some(rel.to_lowercase().as_str()),
            rel,
            effects,
            missing,
        });
    }
    out.sort_by(|a, b| b.active.cmp(&a.active).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

pub fn state(game: &Path) -> State {
    let dll = DLL_NAMES.iter().find(|n| {
        let p = game.join(n);
        p.is_file() && is_reshade_dll(&p)
    });
    State {
        installed: dll.is_some() && game.join("ReShade.ini").is_file(),
        dll: dll.map(|s| s.to_string()),
        shader_count: shaders(game).len(),
        presets: presets(game),
    }
}

/// Set `key=value` in a section of an .ini, adding the section or key if needed. Other lines stay.
fn ini_set(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_sec = false;
    let mut done = false;
    let mut saw_sec = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_sec && !done {
                out.push(format!("{key}={value}"));
                done = true;
            }
            in_sec = t.eq_ignore_ascii_case(&format!("[{section}]"));
            saw_sec |= in_sec;
        } else if in_sec && !done && t.split_once('=').map(|(k, _)| k.trim().eq_ignore_ascii_case(key)).unwrap_or(false) {
            out.push(format!("{key}={value}"));
            done = true;
            continue;
        }
        out.push(line.to_string());
    }
    if !done {
        if !saw_sec {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(format!("[{section}]"));
        }
        out.push(format!("{key}={value}"));
    }
    out.join("\r\n") + "\r\n"
}

/// Make `rel` the preset ReShade loads, and make sure the shader folder is searched.
pub fn use_preset(game: &Path, rel: &str) -> Result<()> {
    let target = crate::paths::sanitize_rel(rel).ok_or_else(|| Error::msg("Bad preset path."))?;
    if !game.join(&target).is_file() {
        return Err(Error::msg("That preset file is gone."));
    }
    let ini_path = game.join("ReShade.ini");
    let mut text = read_ini(&ini_path);
    text = ini_set(&text, "GENERAL", "PresetPath", &format!(".\\{}", target.replace('/', "\\")));
    let search = ini_value(&text, "EffectSearchPaths").unwrap_or_default();
    if !search.to_lowercase().contains("reshade-shaders\\shaders") && !search.to_lowercase().contains("reshade-shaders/shaders") {
        let v = if search.is_empty() { ".\\reshade-shaders\\Shaders\\**".to_string() } else { format!("{search},.\\reshade-shaders\\Shaders\\**") };
        text = ini_set(&text, "GENERAL", "EffectSearchPaths", &v);
    }
    if ini_value(&text, "TextureSearchPaths").is_none() {
        text = ini_set(&text, "GENERAL", "TextureSearchPaths", ".\\reshade-shaders\\Textures\\**");
    }
    crate::paths::write_atomic(&ini_path, text.as_bytes())?;
    Ok(())
}

#[derive(Debug, Default, Serialize)]
pub struct Imported {
    pub presets: Vec<String>,
    pub shaders_added: usize,
    /// Shader files that already existed and were left as they were.
    pub shaders_kept: usize,
}

fn unique_target(dir: &Path, file_name: &str) -> PathBuf {
    let p = dir.join(file_name);
    if !p.exists() {
        return p;
    }
    let stem = Path::new(file_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{stem} ({n}).ini"))).find(|p| !p.exists()).unwrap()
}

/// Import a preset: a single .ini, or a .zip/.7z (presets plus any bundled Shaders/Textures).
/// `work` is a scratch folder Hilt owns.
pub fn import(game: &Path, src: &Path, work: &Path) -> Result<Imported> {
    let mut rep = Imported::default();
    let pdir = game.join(PRESET_DIR);
    fs::create_dir_all(&pdir)?;
    let ext = crate::archive::extension(src);
    if ext == "ini" {
        let text = read_ini(src);
        if preset_effects(&text).is_none() {
            return Err(Error::msg("This .ini isn't a ReShade preset (no Techniques= line)."));
        }
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Preset.ini".into());
        let to = unique_target(&pdir, &name);
        fs::copy(src, &to)?;
        rep.presets.push(rel_of(game, &to));
        return Ok(rep);
    }
    let _ = fs::remove_dir_all(work);
    crate::archive::extract(src, work)?;
    for e in walkdir::WalkDir::new(work).into_iter().flatten() {
        if !e.file_type().is_file() {
            continue;
        }
        let p = e.path();
        let rel = p.strip_prefix(work).unwrap_or(p).to_string_lossy().replace('\\', "/");
        let lower = rel.to_lowercase();
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let lname = name.to_lowercase();
        // Shaders/Textures keep their sub-folders below the "Shaders"/"Textures" folder.
        let parts: Vec<&str> = rel.split('/').collect();
        let pos = |want: &str| parts.iter().position(|s| s.eq_ignore_ascii_case(want));
        let dest = if let Some(i) = pos("Shaders") {
            Some(game.join(SHADER_DIR).join(parts[i + 1..].join("/")))
        } else if let Some(i) = pos("Textures") {
            Some(game.join(TEXTURE_DIR).join(parts[i + 1..].join("/")))
        } else if lname.ends_with(".fx") || lname.ends_with(".fxh") {
            Some(game.join(SHADER_DIR).join(&name))
        } else if lname.ends_with(".ini") && lname != "reshade.ini" && preset_effects(&read_ini(p)).is_some() {
            let to = unique_target(&pdir, &name);
            fs::copy(p, &to)?;
            rep.presets.push(rel_of(game, &to));
            None
        } else {
            let _ = lower;
            None
        };
        if let Some(d) = dest {
            if d.exists() {
                rep.shaders_kept += 1;
            } else {
                if let Some(parent) = d.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(p, &d)?;
                rep.shaders_added += 1;
            }
        }
    }
    let _ = fs::remove_dir_all(work);
    if rep.presets.is_empty() {
        return Err(Error::msg("No ReShade preset (.ini with Techniques=) was found in that file."));
    }
    Ok(rep)
}

/// Pull `ReShade64.dll` (or 32) out of a ReShade_Setup.exe (it's a zip) or take a DLL as is.
pub fn extract_dll(setup: &Path, x64: bool, out_dir: &Path) -> Result<PathBuf> {
    let want = if x64 { "ReShade64.dll" } else { "ReShade32.dll" };
    let bytes = if setup.extension().map(|e| e.eq_ignore_ascii_case("dll")).unwrap_or(false) {
        fs::read(setup)?
    } else {
        let f = fs::File::open(setup)?;
        let mut z = zip::ZipArchive::new(std::io::BufReader::new(f))
            .map_err(|_| Error::msg("That file isn't a ReShade setup (couldn't read it as one)."))?;
        let mut entry = z.by_name(want).map_err(|_| Error::msg(format!("{want} isn't in that ReShade setup.")))?;
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut b)?;
        b
    };
    if bytes.len() < 1024 || &bytes[..2] != b"MZ" || !bytes.windows(7).any(|w| w == b"ReShade") {
        return Err(Error::msg("That isn't a ReShade DLL."));
    }
    fs::create_dir_all(out_dir)?;
    let out = out_dir.join(want);
    fs::write(&out, bytes)?;
    Ok(out)
}

/// Install ReShade as `dll_name` (dxgi.dll for DirectX 10-12). Writes a starter ReShade.ini if
/// there's none. Through Deployer, so an existing DLL is backed up and comes back on uninstall.
pub fn install(dep: &Deployer, state: &mut DeployState, dll: &Path, dll_name: &str) -> Result<()> {
    if state.is_installed(RESHADE_ID) {
        dep.uninstall(state, RESHADE_ID)?;
    }
    dep.install(state, RESHADE_ID, &[Item { src: dll.to_path_buf(), target_rel: dll_name.to_string() }])?;
    let ini = dep.game_dir.join("ReShade.ini");
    if !ini.exists() {
        let text = "[GENERAL]\r\nEffectSearchPaths=.\\reshade-shaders\\Shaders\\**\r\nTextureSearchPaths=.\\reshade-shaders\\Textures\\**\r\nPresetPath=.\\ReShadePreset.ini\r\n\r\n[INPUT]\r\nKeyOverlay=36,0,0,0\r\n";
        crate::paths::write_atomic(&ini, text.as_bytes())?;
    }
    fs::create_dir_all(dep.game_dir.join(SHADER_DIR))?;
    fs::create_dir_all(dep.game_dir.join(TEXTURE_DIR))?;
    Ok(())
}

pub fn uninstall(dep: &Deployer, state: &mut DeployState) -> Result<()> {
    if !state.is_installed(RESHADE_ID) {
        return Err(Error::msg("ReShade wasn't installed by Hilt in this game."));
    }
    dep.uninstall(state, RESHADE_ID)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn game() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let g = d.path();
        fs::create_dir_all(g.join("reshade-shaders/Shaders")).unwrap();
        fs::write(g.join("reshade-shaders/Shaders/Colourfulness.fx"), "x").unwrap();
        fs::write(g.join("reshade-shaders/Shaders/LUT.fx"), "x").unwrap();
        fs::write(g.join("ReShade.ini"), "[GENERAL]\r\nEffectSearchPaths=.\\reshade-shaders\\Shaders\\**\r\nPresetPath=.\\ReShadePreset.ini\r\nNoDebugInfo=1\r\n\r\n[INPUT]\r\nKeyOverlay=36,0,0,0\r\n").unwrap();
        fs::write(g.join("ReShadePreset.ini"), "Techniques=Colourfulness@Colourfulness.fx\r\n\r\n[Colourfulness.fx]\r\ncolourfulness=1.27\r\n").unwrap();
        fs::write(g.join("local_config.ini"), "[Render]\r\nCapability=DirectX12\r\n").unwrap();
        d
    }

    #[test]
    fn finds_presets_and_active_and_missing() {
        let d = game();
        let g = d.path();
        fs::create_dir_all(g.join(PRESET_DIR)).unwrap();
        fs::write(g.join("reshade-presets/OLED Pop.ini"), "Techniques=Clarity@qUINT_lightroom.fx,Colourfulness@Colourfulness.fx,LUT@LUT.fx\r\n").unwrap();
        let ps = presets(g);
        assert_eq!(ps.len(), 2, "{ps:?}");
        assert!(ps[0].active && ps[0].name == "ReShadePreset");
        let oled = ps.iter().find(|p| p.name == "OLED Pop").unwrap();
        assert_eq!(oled.effects.len(), 3);
        assert_eq!(oled.missing, vec!["qUINT_lightroom.fx".to_string()]);
        assert_eq!(oled.rel, "reshade-presets/OLED Pop.ini");
    }

    #[test]
    fn use_preset_rewrites_only_preset_path() {
        let d = game();
        let g = d.path();
        fs::create_dir_all(g.join(PRESET_DIR)).unwrap();
        fs::write(g.join("reshade-presets/A.ini"), "Techniques=LUT@LUT.fx\r\n").unwrap();
        use_preset(g, "reshade-presets/A.ini").unwrap();
        let ini = read_ini(&g.join("ReShade.ini"));
        assert!(ini.contains("PresetPath=.\\reshade-presets\\A.ini"));
        assert!(ini.contains("NoDebugInfo=1") && ini.contains("KeyOverlay=36,0,0,0"));
        assert_eq!(ini.matches("PresetPath=").count(), 1);
        assert!(presets(g).iter().find(|p| p.name == "A").unwrap().active);
        assert!(use_preset(g, "../x.ini").is_err());
        assert!(use_preset(g, "reshade-presets/nope.ini").is_err());
    }

    #[test]
    fn import_zip_with_bundled_shaders_never_overwrites() {
        let d = game();
        let g = d.path();
        let z = d.path().join("pack.zip");
        let mut w = zip::ZipWriter::new(fs::File::create(&z).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, c) in [
            ("OLED Colour Pop/OLED Colour Pop.ini", "Techniques=Vib@Vibrance.fx,C@Colourfulness.fx\r\n"),
            ("OLED Colour Pop/reshade-shaders/Shaders/Vibrance.fx", "new"),
            ("OLED Colour Pop/reshade-shaders/Shaders/Colourfulness.fx", "theirs"),
            ("OLED Colour Pop/reshade-shaders/Textures/lut.png", "png"),
            ("OLED Colour Pop/readme.txt", "hi"),
        ] {
            w.start_file(n, o).unwrap();
            w.write_all(c.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        let rep = import(g, &z, &d.path().join("work")).unwrap();
        assert_eq!(rep.presets, vec!["reshade-presets/OLED Colour Pop.ini".to_string()]);
        assert_eq!((rep.shaders_added, rep.shaders_kept), (2, 1));
        assert_eq!(fs::read_to_string(g.join("reshade-shaders/Shaders/Colourfulness.fx")).unwrap(), "x");
        assert!(g.join("reshade-shaders/Textures/lut.png").is_file());
        assert!(presets(g).iter().find(|p| p.name == "OLED Colour Pop").unwrap().missing.is_empty());
        // Same name again gets a new file, the first stays.
        let rep2 = import(g, &z, &d.path().join("work")).unwrap();
        assert_eq!(rep2.presets, vec!["reshade-presets/OLED Colour Pop (2).ini".to_string()]);
    }

    #[test]
    fn import_rejects_non_presets() {
        let d = game();
        let g = d.path();
        assert!(import(g, &g.join("local_config.ini"), &d.path().join("w")).is_err());
    }

    #[test]
    fn install_from_setup_and_uninstall_restores() {
        let d = game();
        let g = d.path();
        // A fake ReShade setup: zip with a DLL that has the MZ header and the ReShade name.
        let setup = d.path().join("ReShade_Setup_6.7.3.exe");
        let mut w = zip::ZipWriter::new(fs::File::create(&setup).unwrap());
        let mut dll = b"MZ".to_vec();
        dll.resize(2048, 0);
        dll.extend_from_slice(b"ReShade by crosire");
        w.start_file("ReShade64.dll", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&dll).unwrap();
        w.finish().unwrap();
        let out = extract_dll(&setup, true, &d.path().join("x")).unwrap();
        fs::write(g.join("dxgi.dll"), b"MZ other wrapper").unwrap();
        let backups = d.path().join("b");
        let dep = Deployer { game_dir: g, backup_root: &backups };
        let mut st = DeployState::default();
        install(&dep, &mut st, &out, "dxgi.dll").unwrap();
        let s = state(g);
        assert!(s.installed);
        assert_eq!(s.dll.as_deref(), Some("dxgi.dll"));
        uninstall(&dep, &mut st).unwrap();
        assert_eq!(fs::read(g.join("dxgi.dll")).unwrap(), b"MZ other wrapper");
        assert!(!state(g).installed);
        assert!(extract_dll(&g.join("ReShade.ini"), true, &d.path().join("y")).is_err());
    }

    /// Real installer: `HILT_RESHADE_SETUP=<path> cargo test -p hilt-core reshade -- --ignored`.
    #[test]
    #[ignore]
    fn real_setup_exe() {
        let Ok(p) = std::env::var("HILT_RESHADE_SETUP") else { return };
        let d = tempfile::tempdir().unwrap();
        let dll = extract_dll(Path::new(&p), true, d.path()).expect("ReShade64.dll");
        println!("ReShade64.dll {} bytes", fs::metadata(&dll).unwrap().len());
        assert!(fs::metadata(&dll).unwrap().len() > 1_000_000);
    }
}
