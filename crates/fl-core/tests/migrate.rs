//! Workspace formats: frozen workspaces written by the released binaries (`tests/data/workspace-*`)
//! open with the current code, are migrated once (with a backup of the control files) and still
//! apply, roll back and disable everything byte for byte.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use common::*;
use fl_core::base::Snapshot;
use fl_core::workspace::Workspace;
use fl_core::workspace::migrate::FORMAT;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// The control files of a workspace dir: every file but mod payloads, `originals/` and backups.
fn control(ws: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut t = tree(ws);
    t.retain(|p, _| {
        let parts: Vec<&str> = p.split('/').collect();
        match parts[..] {
            ["mods", _, f] => f == "index.json" || f == "mod.toml",
            [first, ..] => first != "originals" && !first.starts_with("backup-") && first != "mods",
            _ => false,
        }
    });
    t
}

/// Copies the frozen workspace `fixture` and its game tree (after generation 2) to a fresh
/// folder, points `state.toml` at the copy and gives the game files the mtimes the base recorded.
fn unpack(fixture: &str, name: &str) -> (PathBuf, PathBuf) {
    let root = fresh(name);
    let (game, ws) = (root.join("game"), root.join("fl-modman"));
    copy_dir(&data(fixture).join("game"), &game);
    copy_dir(&data(fixture).join("fl-modman"), &ws);
    let game = fs::canonicalize(&game).unwrap();
    let state = fs::read_to_string(ws.join("state.toml")).unwrap();
    let state = state.replace("@GAME@", &game.to_string_lossy().replace('\\', "\\\\"));
    fs::write(ws.join("state.toml"), state).unwrap();
    for e in fs::read_dir(&ws).unwrap() {
        let p = e.unwrap().path();
        if !p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("base-")
        {
            continue;
        }
        let base: serde_json::Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
        for (rel, f) in base["files"].as_object().unwrap() {
            if let Some(ns) = f["mtime"].as_u64() {
                let t = SystemTime::UNIX_EPOCH + Duration::from_nanos(ns);
                let file = fs::File::options()
                    .write(true)
                    .open(game.join(rel))
                    .unwrap();
                file.set_modified(t).unwrap();
            }
        }
    }
    (game, ws)
}

fn migrates_and_keeps_working(fixture: &str, from: u32) {
    let (game, dir) = unpack(fixture, &format!("migrate-{fixture}"));
    let before = control(&dir);
    let old_base: Vec<Snapshot> = before
        .iter()
        .filter(|(p, _)| p.starts_with("base-"))
        .map(|(_, b)| serde_json::from_slice(b).unwrap())
        .collect();

    let mut ws = Workspace::open(&dir).unwrap();
    assert_eq!(ws.state.format, FORMAT);
    let backup = dir.join(format!("backup-format{from}"));
    if from < FORMAT {
        assert_eq!(tree(&backup), before, "the backup holds every control file");
    } else {
        // Already current (v0.4.x only lacks `format`): nothing to migrate, so no backup.
        assert!(!backup.exists(), "no backup when nothing is migrated");
    }
    // Known hashes are kept, nothing is rehashed or dropped; the base is in the current schema.
    let base = ws.base().unwrap();
    assert_eq!(base.schema, fl_core::base::SCHEMA);
    let old = old_base.iter().find(|b| b.id == base.id).unwrap();
    assert_eq!(base.files, old.files);

    // Opening a migrated workspace again does nothing.
    let migrated = tree(&dir);
    Workspace::open(&dir).unwrap();
    assert_eq!(tree(&dir), migrated);

    let gen2 = tree(&data(fixture).join("game"));
    assert_eq!(tree(&game), gen2);
    let list = ws.enabled();
    ws.apply(&list, "apply", true, true).unwrap();
    assert_eq!(
        tree(&game),
        gen2,
        "re-applying the same list changes nothing"
    );
    assert_eq!(ws.check_game(false).unwrap().1, Vec::<String>::new());

    ws.rollback(1, true).unwrap();
    assert_eq!(tree(&game), tree(&data(fixture).join("game-gen1")));

    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    ws.save().unwrap();
    let list = ws.enabled();
    ws.apply(&list, "disable all", true, true).unwrap();
    assert_eq!(tree(&game), tree(&fixtures().join("fl27-game")));
    assert_eq!(ws.check_game(true).unwrap().1, Vec::<String>::new());
}

#[test]
fn a_v0_3_0_workspace_is_migrated_and_keeps_working() {
    migrates_and_keeps_working("workspace-v0.3.0", 1);
}

#[test]
fn a_v0_4_1_workspace_is_migrated_and_keeps_working() {
    migrates_and_keeps_working("workspace-v0.4.1", 2);
}

#[test]
fn a_workspace_from_a_newer_fl_modman_is_refused_untouched() {
    let (game, dir) = unpack("workspace-v0.4.1", "migrate-newer");
    let state = fs::read_to_string(dir.join("state.toml")).unwrap();
    fs::write(dir.join("state.toml"), format!("format = 99\n{state}")).unwrap();
    let (ws_before, game_before) = (tree(&dir), tree(&game));
    let err = Workspace::open(&dir).err().expect("refused");
    assert_eq!(
        err.to_string(),
        "this workspace was written by a newer fl-modman (format 99); update fl-modman"
    );
    assert_eq!(tree(&dir), ws_before);
    assert_eq!(tree(&game), game_before);
}

#[test]
fn an_open_workspace_a_newer_fl_modman_migrated_is_not_saved_over() {
    let (_, mut ws) = lab("migrate-save-newer");
    let path = ws.dir.join("state.toml");
    ws.state.disabled.insert("some-mod".into());
    ws.save().unwrap();
    // The newer fl-modman (after an update, this one still open) rewrote the state.
    let state = fs::read_to_string(&path).unwrap();
    let current = format!("format = {FORMAT}\n");
    assert!(state.starts_with(&current), "{state}");
    let newer = state.replacen(&current, "format = 99\nadded_by_99 = true\n", 1);
    fs::write(&path, &newer).unwrap();
    let before = tree(&ws.dir);
    ws.state.disabled.clear();
    let err = ws.save().unwrap_err().to_string();
    assert_eq!(
        err,
        "This workspace was updated by a newer fl-modman. Restart fl-modman."
    );
    assert_eq!(tree(&ws.dir), before, "nothing written");
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    // A state file that is missing, unreadable or without `format` does not block saving.
    for on_disk in [
        None,
        Some("{ not toml"),
        Some("format = \"two\"\n"),
        Some("mods = []\n"),
    ] {
        match on_disk {
            Some(text) => fs::write(&path, text).unwrap(),
            None => fs::remove_file(&path).unwrap(),
        }
        ws.save().unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with(&current), "{on_disk:?}: {saved}");
    }
    // The current format, or an older one, saves as before.
    fs::write(&path, "format = 1\n").unwrap();
    ws.save().unwrap();
}

#[test]
fn a_new_workspace_is_written_in_the_current_format() {
    let (_, ws) = lab("migrate-new");
    let state = fs::read_to_string(ws.dir.join("state.toml")).unwrap();
    assert!(
        state.starts_with(&format!("format = {FORMAT}\n")),
        "{state}"
    );
    let again = tree(&ws.dir);
    Workspace::open(&ws.dir).unwrap();
    assert_eq!(tree(&ws.dir), again, "nothing to migrate, no backup");
}

#[test]
fn a_failed_migration_leaves_the_workspace_as_it_was() {
    let (_, dir) = unpack("workspace-v0.3.0", "migrate-fail");
    // Sorted after the good base: the step rewrites that one first, then fails on this one.
    fs::write(dir.join("base-zzzzzzzzzzzzzzzz.json"), "{ not json").unwrap();
    let before = tree(&dir);
    assert!(Workspace::open(&dir).is_err());
    let mut after = tree(&dir);
    after.retain(|p, _| !p.starts_with("backup-"));
    assert_eq!(after, before);
    let backup = tree(&dir.join("backup-format1"));
    assert_eq!(
        backup,
        control(&dir),
        "the backup is kept for undoing by hand"
    );
}
