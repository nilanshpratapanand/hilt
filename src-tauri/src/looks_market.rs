//! Looks marketplace: pick a preset, Hilt does the rest.
//!
//! Sources: Hilt's own presets (`catalog/looks`, standard ReShade shaders only) and the SFX preset
//! database (sfx.thelazy.net, searched by the game's name). Applying a preset downloads ReShade
//! (pinned build from reshade.me, hash-checked) if the game doesn't have it, installs it under the
//! DLL name the game's graphics API needs, downloads the preset, installs exactly the shader
//! packages it needs (from ReShade's own package list), and makes it the active preset.
//! Every download comes from the original site; nothing is re-hosted.

use crate::app::{AppState, GameProfile, ReshadeView, exe_is_x64, is_running, reshade_view};
use hilt_core::deploy::{DeployState, Deployer};
use hilt_core::{looks, reshade};
use include_dir::{Dir, include_dir};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager};

static LOOKS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../catalog/looks");

type Res<T> = Result<T, String>;

const SFX_TTL: Duration = Duration::from_secs(12 * 3600);
const PACKAGES_TTL: Duration = Duration::from_secs(24 * 3600);
const SHADER_ZIP_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_PRESET: u64 = 1024 * 1024;
const MAX_ZIP: u64 = 300 * 1024 * 1024;
const MAX_IMAGE: u64 = 800 * 1024;

fn hilt_looks() -> Vec<(looks::HiltLook, &'static str)> {
    let Some(t) = LOOKS.get_file("looks.toml").and_then(|f| f.contents_utf8()) else { return Vec::new() };
    looks::parse_hilt_looks(t).into_iter().filter_map(|x| { let text = LOOKS.get_file(&x.file)?.contents_utf8()?; Some((x, text)) }).collect()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(120))).build().into()
}

/// GET a URL from an allowed host into memory, at most `max` bytes.
fn get(url: &str, max: u64) -> Res<Vec<u8>> {
    let ok = ["https://sfx.thelazy.net/", "https://reshade.me/", "https://github.com/", "https://raw.githubusercontent.com/", "https://codeload.github.com/"];
    if !ok.iter().any(|p| url.starts_with(p)) {
        return Err(format!("Hilt doesn't download from {url}."));
    }
    let mut resp = agent().get(url).header("User-Agent", "Hilt").call().map_err(|e| format!("Couldn't download ({e}). Check your internet and try again."))?;
    let mut bytes = Vec::new();
    resp.body_mut().as_reader().take(max + 1).read_to_end(&mut bytes).map_err(|e| format!("Download failed: {e}"))?;
    if bytes.len() as u64 > max {
        return Err("That download is unexpectedly large, so Hilt stopped.".into());
    }
    Ok(bytes)
}

fn fresh(p: &Path, ttl: Duration) -> bool {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|age| age < ttl)
}

fn cached(path: &Path, ttl: Duration, url: &str, max: u64) -> Res<Vec<u8>> {
    if fresh(path, ttl)
        && let Ok(b) = fs::read(path)
    {
        return Ok(b);
    }
    match get(url, max) {
        Ok(b) => {
            if let Some(p) = path.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = hilt_core::paths::write_atomic(path, &b);
            Ok(b)
        }
        // Offline: an old copy is better than nothing.
        Err(e) => fs::read(path).map_err(|_| e),
    }
}

// ---------- listing ----------

#[derive(Serialize, Clone)]
pub struct MarketPreset {
    /// `hilt:<id>` or `sfx:<id>`.
    key: String,
    source: String,
    title: String,
    author: String,
    description: String,
    added: String,
    downloads: Option<u32>,
    screenshots: u32,
    /// Where the preset comes from, to open in the browser.
    page: Option<String>,
    installed: bool,
    active: bool,
}

#[derive(Serialize)]
pub struct Market {
    presets: Vec<MarketPreset>,
    /// Why community presets couldn't be listed (offline, site down ...).
    sfx_error: Option<String>,
    /// Names the SFX database knows this game by.
    sfx_games: Vec<String>,
    reshade_installed: bool,
    reshade_version: String,
    /// Set when ReShade can't be added automatically (Vulkan-only games).
    blocked: Option<String>,
}

/// The name to search the SFX database with: no ™/®, no edition suffix.
fn search_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !"™®©".contains(*c)).collect();
    // ASCII lowercase keeps byte positions the same as in `n`.
    let lower = n.to_ascii_lowercase();
    let mut cut = n.len();
    for suffix in [" - goty", " goty", " game of the year", " - definitive", " definitive edition", " - complete", " complete edition", " remastered"] {
        if let Some(i) = lower.find(suffix) {
            cut = cut.min(i);
        }
    }
    n[..cut].trim().trim_end_matches(['-', ':']).trim().to_string()
}

/// Lowercase letters and digits only, for comparing game names.
fn alnum(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn installed_file(g: &GameProfile, file: &str) -> (bool, bool) {
    let rel = format!("{}/{}", reshade::PRESET_DIR, file);
    let present = g.dir.join(&rel).is_file();
    let active = present && reshade::presets(&g.dir).iter().any(|p| p.active && p.rel.eq_ignore_ascii_case(&rel));
    (present, active)
}

#[derive(Serialize, Deserialize)]
struct SfxCache {
    games: Vec<looks::SfxGame>,
    presets: Vec<looks::SfxPreset>,
}

fn sfx_for(st: &AppState, g: &GameProfile) -> Res<SfxCache> {
    let cache = st.game_data(&g.id).join("looks").join("sfx.json");
    if fresh(&cache, SFX_TTL)
        && let Some(c) = fs::read(&cache).ok().and_then(|b| serde_json::from_slice::<SfxCache>(&b).ok())
    {
        return Ok(c);
    }
    let name = search_name(&g.name);
    let enc = |s: &str| -> String {
        s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
    };
    let search = |q: &str| -> Res<Vec<looks::SfxGame>> {
        let b = get(&format!("{}/games/game/search/?query={}", looks::SFX, enc(q)), 512 * 1024)?;
        Ok(looks::parse_sfx_search(&String::from_utf8_lossy(&b)))
    };
    // The site matches on parts of names: search with the part before ':' ("Sekiro"), then keep
    // only titles that are the same game once spaces and punctuation are ignored.
    let short = name.split(':').next().unwrap_or(&name).trim().to_string();
    let mut games = search(&short)?;
    let (want, want_short) = (alnum(&name), alnum(&short));
    games.retain(|x| {
        let t = alnum(&search_name(&x.title));
        // Same name, the short name, or a shorter site title ("Sekiro") for our full one. A longer
        // site title ("Dead Island Riptide") is another game.
        t == want || (want != want_short && t == want_short) || (t.len() > 3 && want.starts_with(&t))
    });
    games.truncate(4);
    let mut presets: Vec<looks::SfxPreset> = Vec::new();
    for game in &games {
        let b = get(&format!("{}/games/game/{}/", looks::SFX, game.id), 2 * 1024 * 1024)?;
        for p in looks::parse_sfx_game(&String::from_utf8_lossy(&b)) {
            if looks::sfx_is_reshade(&p) && !presets.iter().any(|x| x.id == p.id) {
                presets.push(p);
            }
        }
    }
    presets.sort_by_key(|p| std::cmp::Reverse(p.downloads));
    presets.truncate(40);
    let c = SfxCache { games, presets };
    if let Some(p) = cache.parent() {
        let _ = fs::create_dir_all(p);
    }
    let _ = hilt_core::paths::write_atomic(&cache, &serde_json::to_vec(&c).unwrap_or_default());
    Ok(c)
}

#[tauri::command]
pub async fn looks_market(app: AppHandle, id: String) -> Res<Market> {
    tauri::async_runtime::spawn_blocking(move || market(app.state::<AppState>().inner(), &id)).await.map_err(|e| e.to_string())?
}

fn market(st: &AppState, id: &str) -> Res<Market> {
    let g = st.game(id)?;
    let mut presets: Vec<MarketPreset> = hilt_looks()
        .into_iter()
        .map(|(l, _)| {
            let (installed, active) = installed_file(&g, &l.file);
            MarketPreset {
                key: format!("hilt:{}", l.id),
                source: "Hilt".into(),
                title: l.title,
                author: "Hilt".into(),
                description: l.description,
                added: String::new(),
                downloads: None,
                screenshots: 0,
                page: None,
                installed,
                active,
            }
        })
        .collect();
    let (sfx, sfx_error) = match sfx_for(st, &g) {
        Ok(c) => (c, None),
        Err(e) => (SfxCache { games: Vec::new(), presets: Vec::new() }, Some(e)),
    };
    for p in &sfx.presets {
        let file = looks::preset_file_name("SFX", &p.id.to_string(), &p.title);
        let (installed, active) = installed_file(&g, &file);
        presets.push(MarketPreset {
            key: format!("sfx:{}", p.id),
            source: "SFX database".into(),
            title: p.title.clone(),
            author: p.author.clone(),
            description: String::new(),
            added: p.added.clone(),
            downloads: Some(p.downloads),
            screenshots: p.screenshots,
            page: Some(format!("{}/games/preset/{}/", looks::SFX, p.id)),
            installed,
            active,
        });
    }
    Ok(Market {
        presets,
        sfx_error,
        sfx_games: sfx.games.iter().map(|x| x.title.clone()).collect(),
        reshade_installed: reshade::state(&g.dir).installed,
        reshade_version: reshade::RESHADE_VERSION.into(),
        blocked: looks::reshade_dll_for(&g.exe).err(),
    })
}

/// Up to three screenshot thumbnails of an SFX preset, as data URLs (cached).
#[tauri::command]
pub async fn looks_preview(app: AppHandle, id: String, key: String) -> Res<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || preview(app.state::<AppState>().inner(), &id, &key)).await.map_err(|e| e.to_string())?
}

fn preview(st: &AppState, id: &str, key: &str) -> Res<Vec<String>> {
    let Some(pid) = key.strip_prefix("sfx:").and_then(|x| x.parse::<u32>().ok()) else { return Ok(Vec::new()) };
    let g = st.game(id)?;
    let dir = st.game_data(&g.id).join("looks").join("thumbs");
    let page = cached(&dir.join(format!("{pid}.html")), SFX_TTL, &format!("{}/games/preset/{pid}/", looks::SFX), 2 * 1024 * 1024)?;
    let mut out = Vec::new();
    for (i, url) in looks::parse_sfx_images(&String::from_utf8_lossy(&page)).into_iter().take(3).enumerate() {
        let ext = if url.ends_with(".png") { "png" } else if url.ends_with(".webp") { "webp" } else { "jpeg" };
        let Ok(b) = cached(&dir.join(format!("{pid}-{i}.{ext}")), SFX_TTL * 14, &url, MAX_IMAGE) else { continue };
        use base64::Engine as _;
        out.push(format!("data:image/{ext};base64,{}", base64::prelude::BASE64_STANDARD.encode(b)));
    }
    Ok(out)
}

// ---------- applying ----------

#[derive(Serialize, Clone)]
struct Progress {
    game: String,
    key: String,
    text: String,
}

#[derive(Serialize, Default)]
pub struct Report {
    /// ReShade was downloaded and installed in this run, under this DLL name.
    reshade_installed: Option<String>,
    preset: String,
    packages: Vec<String>,
    shaders_added: usize,
    /// Effects no known package provides: the preset may show them as missing.
    unknown: Vec<String>,
}

#[derive(Serialize)]
pub struct Applied {
    view: ReshadeView,
    report: Report,
}

/// The pinned ReShade setup, downloaded once into Hilt's cache and checked against its hash.
fn reshade_setup(cache: &Path) -> Res<PathBuf> {
    let path = cache.join(format!("ReShade_Setup_{}.exe", reshade::RESHADE_VERSION));
    let ok = |p: &Path| hilt_core::framework::sha256_file(p).map(|h| h == reshade::RESHADE_SHA256).unwrap_or(false);
    if path.is_file() && ok(&path) {
        return Ok(path);
    }
    let bytes = get(reshade::RESHADE_URL, 64 * 1024 * 1024)?;
    fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("part");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if !ok(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err("The ReShade download didn't match the expected checksum, so it wasn't used.".into());
    }
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Download and install ReShade into the game if it isn't there. Returns the DLL name used when
/// it installed something.
fn ensure_reshade(st: &AppState, g: &GameProfile, say: &dyn Fn(&str)) -> Res<Option<String>> {
    if reshade::state(&g.dir).installed {
        return Ok(None);
    }
    let dll_name = looks::reshade_dll_for(&g.exe)?;
    if is_running(&g.exe) {
        return Err("Close the game first: ReShade has to be added while it isn't running.".into());
    }
    say(&format!("Downloading ReShade {}", reshade::RESHADE_VERSION));
    let setup = reshade_setup(&st.data_dir().join("downloads"))?;
    say("Installing ReShade");
    let dll = reshade::extract_dll(&setup, exe_is_x64(&g.exe), &st.game_data(&g.id).join("reshade")).map_err(|e| e.to_string())?;
    let state_path = st.state_path(&g.id);
    let mut state = DeployState::load(&state_path).map_err(|e| e.to_string())?;
    let backups = st.backups(&g.id);
    // Save even on failure: a reinstall uninstalls first, so the folder may already have changed.
    let done = reshade::install(&Deployer { game_dir: &g.dir, backup_root: &backups }, &mut state, &dll, dll_name);
    state.save(&state_path).map_err(|e| e.to_string())?;
    done.map_err(|e| e.to_string())?;
    Ok(Some(dll_name.to_string()))
}

/// Install every shader package the preset needs. Returns (packages, files added, unknown).
fn ensure_shaders(st: &AppState, g: &GameProfile, preset: &str, say: &dyn Fn(&str)) -> Res<(Vec<String>, usize, Vec<String>)> {
    let cache = st.data_dir().join("downloads").join("shaders");
    let list = cached(&cache.join("EffectPackages.ini"), PACKAGES_TTL, looks::PACKAGES_URL, 1024 * 1024)?;
    let packages = looks::parse_packages(&String::from_utf8_lossy(&list));
    if packages.is_empty() {
        return Err("ReShade's shader list couldn't be read.".into());
    }
    let have_fx = reshade::shaders(&g.dir);
    let have_tech = looks::techniques(&g.dir);
    let need = looks::needs(preset, &packages, &have_fx, &have_tech);
    let mut added = 0;
    for name in &need.packages {
        let p = packages.iter().find(|p| &p.name == name).expect("from the same list");
        say(&format!("Downloading shaders: {}", p.name));
        let safe: String = p.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let zip = cache.join(format!("{safe}.zip"));
        cached(&zip, SHADER_ZIP_TTL, &p.download_url, MAX_ZIP)?;
        added += looks::install_package(&g.dir, p, &zip).map_err(|e| e.to_string())?.added;
    }
    // Anything still not found after installing.
    let fx = reshade::shaders(&g.dir);
    let tech = looks::techniques(&g.dir);
    let unknown = looks::preset_techniques(preset)
        .into_iter()
        .filter_map(|(t, f)| match f {
            Some(f) => (!fx.contains(&f.to_lowercase())).then_some(f),
            None => (!tech.contains(&t.to_lowercase()) && !fx.contains(&format!("{}.fx", t.to_lowercase()))).then_some(t),
        })
        .collect();
    Ok((need.packages, added, unknown))
}

/// The preset's text and the file name it is saved under.
fn fetch_preset(key: &str) -> Res<(String, String)> {
    if let Some(id) = key.strip_prefix("hilt:") {
        let (l, text) = hilt_looks().into_iter().find(|(l, _)| l.id == id).ok_or("That Hilt preset doesn't exist.")?;
        return Ok((l.file, text.to_string()));
    }
    if let Some(id) = key.strip_prefix("sfx:").and_then(|x| x.parse::<u32>().ok()) {
        let b = get(&format!("{}/games/preset/{id}/download/", looks::SFX), MAX_PRESET)?;
        let text = String::from_utf8_lossy(&b).into_owned();
        if !looks::is_preset(&text) {
            return Err("This preset was made for an older ReShade or SweetFX, so it can't be applied.".into());
        }
        return Ok((String::new(), text));
    }
    Err("Unknown preset.".into())
}

#[tauri::command]
pub async fn looks_apply(app: AppHandle, id: String, key: String, title: String) -> Res<Applied> {
    tauri::async_runtime::spawn_blocking(move || apply(&app, &id, &key, &title)).await.map_err(|e| e.to_string())?
}

fn apply(app: &AppHandle, id: &str, key: &str, title: &str) -> Res<Applied> {
    let st2 = app.state::<AppState>();
    let st2 = st2.inner();
    let g = st2.game(id)?;
    {
        let say = |text: &str| {
            let _ = app.emit("looks-progress", Progress { game: id.to_string(), key: key.to_string(), text: text.to_string() });
        };
        let mut report = Report { reshade_installed: ensure_reshade(st2, &g, &say)?, ..Default::default() };
        say("Downloading the preset");
        let (file, text) = fetch_preset(key)?;
        let file = if file.is_empty() {
            let pid = key.trim_start_matches("sfx:");
            looks::preset_file_name("SFX", pid, title)
        } else {
            file
        };
        let (packages, added, unknown) = ensure_shaders(st2, &g, &text, &say)?;
        let rel = format!("{}/{}", reshade::PRESET_DIR, file);
        let path = g.dir.join(&rel);
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        hilt_core::paths::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())?;
        say("Switching to the preset");
        reshade::use_preset(&g.dir, &rel).map_err(|e| e.to_string())?;
        report.preset = rel;
        report.packages = packages;
        report.shaders_added = added;
        report.unknown = unknown;
        Ok(Applied { view: reshade_view(st2, &g), report })
    }
}

/// "Install ReShade" without picking a file: the pinned build, downloaded and checked.
#[tauri::command]
pub async fn looks_install_reshade(app: AppHandle, id: String) -> Res<ReshadeView> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<AppState>();
        let st = st.inner();
        let g = st.game(&id)?;
        let say = |text: &str| {
            let _ = app.emit("looks-progress", Progress { game: id.clone(), key: String::new(), text: text.to_string() });
        };
        ensure_reshade(st, &g, &say)?;
        Ok(reshade_view(st, &g))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hilt_looks_are_valid_presets_using_only_standard_shaders() {
        let looks = hilt_looks();
        assert_eq!(looks.len(), 4);
        let ini = "[00]\nRequired=1\nPackageName=Standard effects\nInstallPath=.\\reshade-shaders\\Shaders\nDownloadUrl=https://github.com/crosire/reshade-shaders/archive/slim.zip\nEffectFiles=Deband.fx\n\n[01]\nPackageName=SweetFX by CeeJay.dk\nInstallPath=.\\reshade-shaders\\Shaders\nDownloadUrl=https://github.com/CeeJayDK/SweetFX/archive/master.zip\nEffectFiles=CAS.fx,Curves.fx,DPX.fx,FilmGrain.fx,LiftGammaGain.fx,Technicolor2.fx,Tonemap.fx,Vibrance.fx,Vignette.fx\n";
        let packages = looks::parse_packages(ini);
        let none = Default::default();
        for (l, text) in looks {
            assert!(looks::is_preset(text), "{}", l.file);
            let n = looks::needs(text, &packages, &none, &none);
            assert!(n.unknown.is_empty(), "{}: {:?}", l.file, n.unknown);
            assert_eq!(n.packages, ["Standard effects", "SweetFX by CeeJay.dk"], "{}", l.file);
            // Every technique has a section with its settings.
            for (_, f) in looks::preset_techniques(text) {
                assert!(text.contains(&format!("[{}]", f.unwrap())), "{}", l.file);
            }
        }
    }

    #[test]
    fn search_names() {
        assert_eq!(search_name("Sekiro™ : Shadows Die Twice - GOTY Edition"), "Sekiro : Shadows Die Twice");
        assert_eq!(search_name("Dead Island Definitive Edition"), "Dead Island");
        assert_eq!(search_name("Hollow Knight"), "Hollow Knight");
    }

    /// The whole apply chain on a temp folder holding a copy of the real sekiro.exe: DLL name from
    /// its imports, ReShade installed through the Deployer, the top Sekiro preset from the SFX
    /// database, its shader packages, then made active. Run on request:
    /// `cargo test -p hilt --lib -- --ignored real_apply_to_sekiro_copy`.
    #[test]
    #[ignore]
    fn real_apply_to_sekiro_copy() {
        let exe = Path::new(r"C:\Users\Nilansh\Desktop\Sekiro\sekiro.exe");
        if !exe.is_file() {
            return;
        }
        let game = tempfile::tempdir().unwrap();
        let g = game.path();
        let copy = g.join("sekiro.exe");
        fs::copy(exe, &copy).unwrap();
        assert_eq!(looks::reshade_dll_for(&copy), Ok("dxgi.dll"), "Sekiro is DirectX 11");
        let cache = tempfile::tempdir().unwrap();
        let dll = reshade::extract_dll(&reshade_setup(cache.path()).unwrap(), exe_is_x64(&copy), cache.path()).unwrap();
        let backups = cache.path().join("backups");
        let mut state = DeployState::default();
        reshade::install(&Deployer { game_dir: g, backup_root: &backups }, &mut state, &dll, "dxgi.dll").unwrap();
        assert!(reshade::state(g).installed);

        let list = get(looks::PACKAGES_URL, 1024 * 1024).unwrap();
        let packages = looks::parse_packages(&String::from_utf8_lossy(&list));
        let (_, text) = fetch_preset("sfx:10282").unwrap();
        let need = looks::needs(&text, &packages, &reshade::shaders(g), &looks::techniques(g));
        assert!(!need.packages.is_empty());
        for name in &need.packages {
            let p = packages.iter().find(|p| &p.name == name).unwrap();
            let zip = cache.path().join(format!("{}.zip", name.len()));
            fs::write(&zip, get(&p.download_url, MAX_ZIP).unwrap()).unwrap();
            looks::install_package(g, p, &zip).unwrap();
        }
        let rel = format!("{}/{}", reshade::PRESET_DIR, looks::preset_file_name("SFX", "10282", "Sekiro GamesReshade"));
        fs::create_dir_all(g.join(reshade::PRESET_DIR)).unwrap();
        fs::write(g.join(&rel), &text).unwrap();
        reshade::use_preset(g, &rel).unwrap();
        let s = reshade::state(g);
        let p = s.presets.iter().find(|p| p.active).expect("active preset");
        eprintln!("packages {:?}; preset effects {:?}; missing {:?}; shader files {}", need.packages, p.effects, p.missing, s.shader_count);
        assert!(p.missing.is_empty(), "missing after install: {:?}", p.missing);
        let ini = fs::read_to_string(g.join("ReShade.ini")).unwrap();
        assert!(ini.contains("PresetPath=.\\reshade-presets\\SFX 10282"), "{ini}");
    }

    /// Hits reshade.me, GitHub and sfx.thelazy.net. Run on request:
    /// `cargo test -p hilt --lib -- --ignored real_market`.
    #[test]
    #[ignore]
    fn real_market() {
        let cache = tempfile::tempdir().unwrap();
        let setup = reshade_setup(cache.path()).unwrap();
        let dll = reshade::extract_dll(&setup, true, cache.path()).unwrap();
        assert!(fs::metadata(dll).unwrap().len() > 1_000_000);
        let list = get(looks::PACKAGES_URL, 1024 * 1024).unwrap();
        let packages = looks::parse_packages(&String::from_utf8_lossy(&list));
        assert!(packages.len() >= 40);
        let b = get(&format!("{}/games/game/search/?query=Sekiro", looks::SFX), 512 * 1024).unwrap();
        assert!(!looks::parse_sfx_search(&String::from_utf8_lossy(&b)).is_empty());
        let (_, text) = fetch_preset("sfx:10282").unwrap();
        assert!(looks::is_preset(&text));
        // Install SweetFX into a fake game and check a Hilt preset is then complete.
        let game = tempfile::tempdir().unwrap();
        let sweet = packages.iter().find(|p| p.name == "SweetFX by CeeJay.dk").unwrap();
        let zip = cache.path().join("sfx.zip");
        fs::write(&zip, get(&sweet.download_url, MAX_ZIP).unwrap()).unwrap();
        assert!(looks::install_package(game.path(), sweet, &zip).unwrap().added > 20);
        let (_, clarity) = fetch_preset("hilt:clarity").unwrap();
        let n = looks::needs(&clarity, &packages, &reshade::shaders(game.path()), &looks::techniques(game.path()));
        assert!(n.packages.is_empty() && n.unknown.is_empty(), "{n:?}");
    }
}
