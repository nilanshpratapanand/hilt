//! A made-up game, taken through the whole chain: archive, fingerprint, manifest,
//! install, uninstall. Needs no real game.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;

use hilt_core::deploy::{DeployState, Deployer};
use hilt_core::manifest::{Context, Manifest};
use hilt_core::{archive, fingerprint, framework, paths};

#[test]
fn archive_to_install_and_back() {
    let d = tempfile::tempdir().unwrap();
    let game = d.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("Mock.exe"), b"MZ mock build 1").unwrap();
    fs::write(game.join("config.ini"), b"original").unwrap();

    let zip_path = d.path().join("mod.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
    for (name, body) in [("config.ini", "modded"), ("mods/a.txt", "a")] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let out = d.path().join("extracted");
    archive::extract(&zip_path, &out).unwrap();

    let exe = fingerprint::candidates(&game).remove(0);
    let build = fingerprint::of(&game, &exe).unwrap().build;
    let hash = format!("sha256:{}", framework::sha256_file(&zip_path).unwrap());
    let json = serde_json::json!({
        "schemaVersion": 1, "id": "mock.mod", "version": "1.0", "gameId": "mock",
        "compatibleBuilds": [build], "packageHash": hash,
        "operations": [
            {"type": "COPY", "sourceId": "cfg", "destinationId": "cfg"},
            {"type": "COPY", "sourceId": "a", "destinationId": "a"}
        ]
    });
    let manifest = Manifest::parse(json.to_string().as_bytes()).unwrap();
    let sources = BTreeMap::from([
        ("cfg".to_string(), paths::join(&out, "config.ini")),
        ("a".to_string(), paths::join(&out, "mods/a.txt")),
    ]);
    let destinations =
        BTreeMap::from([("cfg".to_string(), "config.ini".to_string()), ("a".to_string(), "mods/a.txt".to_string())]);
    let ctx = Context { game_id: "mock", build: &build, package_hash: &hash, sources: &sources, destinations: &destinations };
    let items = manifest.resolve(&ctx).unwrap();

    let backups = d.path().join("backups");
    let deployer = Deployer { game_dir: &game, backup_root: &backups };
    let mut state = DeployState::default();
    deployer.install(&mut state, &manifest.id, &items).unwrap();
    assert_eq!(fs::read(game.join("config.ini")).unwrap(), b"modded");
    deployer.uninstall(&mut state, &manifest.id).unwrap();
    assert_eq!(fs::read(game.join("config.ini")).unwrap(), b"original");
    assert!(!game.join("mods").exists());

    // A game update changes the build, so the same manifest is refused.
    fs::write(&exe, b"MZ mock build 2").unwrap();
    let updated = fingerprint::of(&game, &exe).unwrap().build;
    assert!(manifest.resolve(&Context { build: &updated, ..ctx }).is_err());
}
