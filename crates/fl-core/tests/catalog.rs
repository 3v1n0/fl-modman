//! Every `catalog/<id>/mod.toml` loads through the real manifest code. The catalog ships no
//! payload (mods are not redistributed), so each one gets a synthetic payload with one file per
//! put source, then `Package::load` runs every check (schema, roots, user paths, sider.ini values,
//! map_teams rows). `Catalog::load` checks every `releases.toml` entry.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use fl_core::base::Snapshot;
use fl_core::build::build;
use fl_core::catalog::{Catalog, RELEASES};
use fl_core::manifest::{FILE_NAME, Manifest, Package};
use fl_core::target::Target;

#[test]
fn every_catalog_manifest_loads() {
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog");
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join("catalog");
    let _ = fs::remove_dir_all(&tmp);
    let target = Target::fl27();
    let (mut pkgs, mut folders) = (BTreeMap::new(), 0);
    for entry in fs::read_dir(&catalog).unwrap() {
        let src = entry.unwrap().path();
        if !src.join(FILE_NAME).is_file() {
            continue;
        }
        let folder = src.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            src.join("SOURCE.md").is_file(),
            "{folder}: SOURCE.md missing"
        );
        folders += 1;
        // `mod.toml` keeps the folder's id; a manifest for another layout is `<id>+<file>`.
        let mut files: Vec<String> = fs::read_dir(&src)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|f| f.ends_with(".toml") && f != RELEASES)
            .collect();
        files.sort();
        for file in files {
            let id = match file == FILE_NAME {
                true => folder.clone(),
                false => format!("{folder}+{file}"),
            };
            let text = fs::read_to_string(src.join(&file)).unwrap();
            let manifest: Manifest = toml::from_str(&text).unwrap_or_else(|e| panic!("{id}: {e}"));
            let dir = tmp.join(&id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(FILE_NAME), &text).unwrap();
            for put in &manifest.put {
                let file = if put.from.ends_with('/') {
                    dir.join(&put.from).join("payload.bin")
                } else {
                    dir.join(&put.from)
                };
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, id.as_bytes()).unwrap();
            }
            let pkg = Package::load(&dir, &target).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(!pkg.puts.is_empty(), "{id}: no puts");
            pkgs.insert(id, pkg);
        }
    }
    assert_eq!(folders, 26, "catalog size: {:?}", pkgs.keys());
    // Folders renamed after a release keep their `mod.toml`: published commands name it.
    for old in ["cloth-fx-1-1-rc", "offside-var-1-0-rc"] {
        assert!(pkgs.contains_key(old), "catalog/{old}/mod.toml is gone");
    }
    // All of them enabled at once still build on the synthetic FL27 tree (conflicts are reported).
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fl27-game");
    let base = Snapshot::scan(&game, &target).unwrap();
    let list: Vec<String> = pkgs.keys().cloned().collect();
    build(&target, &base, &pkgs, &list).unwrap();
}

#[test]
fn the_built_in_catalog_is_the_catalog_folder() {
    let disk = Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog")).unwrap();
    let rows = |c: &Catalog| -> Vec<_> {
        let row = |r: &fl_core::catalog::Release| {
            let kind = r.kind.map(|k| k.describe());
            let (id, sha) = (r.folder.clone(), r.sha256.clone());
            (
                id,
                r.version.clone(),
                sha,
                r.roots.clone(),
                kind,
                r.manifest_toml.clone(),
            )
        };
        c.releases.iter().map(row).collect()
    };
    assert_eq!(rows(&Catalog::builtin().unwrap()), rows(&disk));
    let known = "0695ab2d29646e5aecf98cedb2331d5bfea8307281856f814df8a8232e5d25d4";
    let r = disk.recognise(known).unwrap();
    assert_eq!(
        (r.name.as_str(), r.version.as_str()),
        ("Match Focus", "2.1.17")
    );
    assert!(
        r.manifest_toml.contains("version = \"2.1.17\""),
        "{}",
        r.manifest_toml
    );
    assert!(disk.recognise(&"0".repeat(64)).is_none());
    // Every release of one catalog mod has a file name of its own.
    for (i, a) in disk.releases.iter().enumerate() {
        let twin = |b: &&fl_core::catalog::Release| b.folder == a.folder && b.archive == a.archive;
        assert!(
            disk.releases[i + 1..].iter().find(twin).is_none(),
            "{}: {} twice",
            a.folder,
            a.archive
        );
    }
}
