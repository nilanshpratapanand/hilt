//! Manual check: `cargo run -p hilt-core --example detect_real --release`
//! Lists every game found on this PC and how long each source took.
use hilt_core::detect::{self, Detected};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() {
    let t = Instant::now();
    let mut steam: Vec<Detected> = Vec::new();
    for root in ["C:\\Program Files (x86)\\Steam", "C:\\Program Files\\Steam", "D:\\Steam", "E:\\Steam"] {
        let r = PathBuf::from(root);
        if r.is_dir() {
            for lib in detect::steam_libraries(&r) {
                steam.extend(detect::steam_games(&lib));
            }
        }
    }
    let epic = detect::epic_games(&PathBuf::from("C:\\ProgramData\\Epic\\EpicGamesLauncher\\Data\\Manifests"));
    println!("stores: steam {} epic {} in {:?}", steam.len(), epic.len(), t.elapsed());

    let drives: Vec<PathBuf> = (b'A'..=b'Z').map(|c| PathBuf::from(format!("{}:\\", c as char))).filter(|p| p.is_dir()).collect();
    println!("drives: {:?}", drives);
    let t = Instant::now();
    let cancel = AtomicBool::new(false);
    let scanned = detect::scan(&drives, &cancel, |p| if p.dirs % 50000 == 0 { eprintln!("  {} folders, {} games", p.dirs, p.found) });
    println!("scan: {} games in {:?}", scanned.len(), t.elapsed());

    let all = detect::merge(vec![steam, epic, scanned]);
    println!("\n{} games", all.len());
    for g in &all {
        println!(
            "- {} | {:?} | {:?} | app {:?} | ac {:?}\n    {}\n    exe {}",
            g.name, g.engine, g.sources, g.steam_app_id, g.anti_cheat, g.dir.display(),
            g.exe.as_ref().map(|e| e.display().to_string()).unwrap_or_else(|| "-".into())
        );
    }
}
