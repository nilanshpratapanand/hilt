//! Import, install and remove on a copy of any real game folder, with a made-up mod that
//! replaces one of the game's own files and adds a plugin. The game is only read.
//! Run with HILT_E2E_COPY_OF=<game folder>.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use hilt_core::deploy::{DeployState, Deployer, Item};
use hilt_core::library::Library;
use hilt_core::{fingerprint, framework, paths};

fn snapshot(dir: &Path) -> BTreeMap<String, String> {
    walkdir::WalkDir::new(dir)
        .min_depth(1)
        .into_iter()
        .map(|e| {
            let e = e.unwrap();
            let rel = e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
            let hash = if e.file_type().is_file() { framework::sha256_file(e.path()).unwrap() } else { "dir".into() };
            (rel, hash)
        })
        .collect()
}

#[test]
fn mod_round_trip_on_a_copy_of_a_real_game() {
    let Ok(game) = std::env::var("HILT_E2E_COPY_OF") else {
        eprintln!("skipped: set HILT_E2E_COPY_OF");
        return;
    };
    let game = PathBuf::from(game);
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("game");
    let (mut copied, mut skipped) = (0, 0);
    for rel in paths::list_files(&game).unwrap() {
        let src = paths::join(&game, &rel);
        if fs::metadata(&src).unwrap().len() > 64 * 1024 * 1024 {
            skipped += 1;
            continue;
        }
        let dst = paths::join(&copy, &rel);
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::copy(&src, &dst).unwrap();
        copied += 1;
    }
    let exe = fingerprint::candidates(&copy).remove(0);
    println!("copied {copied} files, skipped {skipped} large; {:?}", fingerprint::of(&copy, &exe).unwrap());

    let existing = paths::list_files(&copy)
        .unwrap()
        .into_iter()
        .find(|r| r.contains('/') && fs::metadata(paths::join(&copy, r)).unwrap().len() < 1024 * 1024)
        .expect("a small game file to replace");
    let zip_path = tmp.path().join("Test Mod.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
    for name in [existing.as_str(), "BepInEx/plugins/HiltTest/test.dll"] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"hilt test content").unwrap();
    }
    zip.finish().unwrap();

    let before = snapshot(&copy);
    let lib = Library::new(tmp.path().join("library"));
    let m = lib.import(&zip_path, "Test").unwrap();
    let a = lib.analysis(&m, false).unwrap();
    println!("replacing {existing}; plan: {:?}", a.files);
    let items: Vec<Item> = a
        .files
        .iter()
        .map(|f| Item { src: paths::join(&lib.files_dir(&m.id), &f.src_rel), target_rel: f.target_rel.clone() })
        .collect();
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|i| i.target_rel == existing), "lands where the archive says");

    let backups = tmp.path().join("backups");
    let dep = Deployer { game_dir: &copy, backup_root: &backups };
    let mut state = DeployState::default();
    dep.install(&mut state, &m.id, &items).unwrap();
    assert_eq!(fs::read(paths::join(&copy, &existing)).unwrap(), b"hilt test content");
    dep.uninstall(&mut state, &m.id).unwrap();
    assert_eq!(snapshot(&copy), before, "copy is exactly as before");
}
