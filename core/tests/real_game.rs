//! End-to-end check against a real game folder and a real mod archive.
//! Skipped unless HILT_E2E_GAME and HILT_E2E_ARCHIVE are set.
//!
//! The game folder is never modified: its small files (< 64 MB) are copied to a
//! temp folder and the install/uninstall runs there.

use hilt_core::deploy::{DeployState, Deployer, Item};
use hilt_core::library::Library;
use hilt_core::{games, paths};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn snapshot(dir: &Path) -> BTreeMap<String, (u64, u64)> {
    paths::list_files(dir)
        .unwrap()
        .into_iter()
        .map(|r| {
            let bytes = fs::read(paths::join(dir, &r)).unwrap();
            // cheap content fingerprint
            let mut h: u64 = 1469598103934665603;
            for b in &bytes {
                h = (h ^ *b as u64).wrapping_mul(1099511628211);
            }
            (r, (bytes.len() as u64, h))
        })
        .chain(
            walkdir::WalkDir::new(dir).min_depth(1).into_iter().flatten().filter(|e| e.file_type().is_dir()).map(|e| {
                (format!("{}/", e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/")), (0, 0))
            }),
        )
        .collect()
}

#[test]
fn install_and_remove_on_copy_of_real_game() {
    let (Ok(game), Ok(archive)) = (std::env::var("HILT_E2E_GAME"), std::env::var("HILT_E2E_ARCHIVE")) else {
        eprintln!("skipped: set HILT_E2E_GAME and HILT_E2E_ARCHIVE");
        return;
    };
    let game = PathBuf::from(game);
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("game");
    let mut skipped = 0;
    for rel in paths::list_files(&game).unwrap() {
        let src = paths::join(&game, &rel);
        if fs::metadata(&src).unwrap().len() > 64 * 1024 * 1024 {
            skipped += 1;
            continue;
        }
        let dst = paths::join(&copy, &rel);
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::copy(&src, &dst).unwrap();
    }
    // keep empty folders that matter
    fs::create_dir_all(copy.join("reframework/plugins")).unwrap();
    println!("copied game (skipped {skipped} big files)");

    let fw = games::frameworks(&copy);
    println!("frameworks: {fw:?}");
    assert!(fw.reframework, "REFramework should be detected");
    assert!(fw.storage_dir, "_storage_ should be detected");

    let before = snapshot(&copy);

    let lib = Library::new(tmp.path().join("library"));
    let m = lib.import(Path::new(&archive), "Onimusha: Way of the Sword").unwrap();
    println!("imported: {} ({}) v{:?}", m.name, m.id, m.version);
    let a = lib.analysis(&m, fw.storage_dir).unwrap();
    println!("plan: {:#?}", a.files);
    assert!(a.options.is_empty());
    assert!(!a.guessed);

    let items: Vec<Item> = a
        .files
        .iter()
        .map(|f| Item { src: paths::join(&lib.files_dir(&m.id), &f.src_rel), target_rel: f.target_rel.clone() })
        .collect();
    let backups = tmp.path().join("backups");
    let dep = Deployer { game_dir: &copy, backup_root: &backups };
    let mut state = DeployState::default();
    let conflicts = dep.check(&state, &items, &Default::default());
    println!("conflicts: {conflicts:?}");

    dep.install(&mut state, &m.id, &items).unwrap();
    for f in &a.files {
        let installed = fs::read(paths::join(&copy, &f.target_rel)).unwrap();
        let source = fs::read(paths::join(&lib.files_dir(&m.id), &f.src_rel)).unwrap();
        assert_eq!(installed, source, "{} matches the archive", f.target_rel);
    }
    assert!(dep.verify(&state, &m.id).is_empty());
    let state_file = tmp.path().join("state.json");
    state.save(&state_file).unwrap();
    let mut state = DeployState::load(&state_file).unwrap();

    dep.uninstall(&mut state, &m.id).unwrap();
    let after = snapshot(&copy);
    assert_eq!(before, after, "game folder (files and folders) is back to exactly how it was");
    println!("OK: installed {} files, removed them, folder identical", a.files.len());
}
