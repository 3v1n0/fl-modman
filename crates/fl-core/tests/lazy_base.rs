//! The lazy base snapshot: init records size and mtime only; content hashes are taken for the
//! files a plan touches, by `check` for placed files, and by `check --full` for every file.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use common::*;
use fl_core::Error;
use fl_core::import::{Options, import};
use fl_core::workspace::Workspace;

const CPK: &str = "download/01_smkdb_fa1.cpk";
const FACE: &str = "SiderAddons/livecpk/Faces Pack/common/character0/face.bin";
const NETS: &str = "SiderAddons/modules/nets.lua";

fn mtime(p: &Path) -> SystemTime {
    fs::metadata(p).unwrap().modified().unwrap()
}

fn set_mtime(p: &Path, t: SystemTime) {
    let f = fs::File::options().write(true).open(p).unwrap();
    f.set_modified(t).unwrap();
}

/// Rewrites `p` with `bytes` (same length) and puts its mtime back.
fn edit_in_place(p: &Path, bytes: &[u8]) {
    let t = mtime(p);
    assert_eq!(fs::metadata(p).unwrap().len(), bytes.len() as u64);
    fs::write(p, bytes).unwrap();
    set_mtime(p, t);
}

fn apply(ws: &mut Workspace) -> fl_core::Result<Option<u32>> {
    ws.apply(&ws.enabled(), "apply", true, true).map(|r| r.1)
}

/// The faces pack, the commentary cpk (replaces a base `.cpk`, hardlinked) and a Lua module that
/// replaces the base `nets.lua` (copied).
fn import_mods(ws: &mut Workspace, name: &str) {
    let root = fresh(&format!("{name}-src"));
    let (faces, commentary) = sources(&root);
    write_files(&root.join("Nets"), &[("nets.lua", "return 'new nets'")]);
    import(ws, &faces, Options::default()).unwrap();
    import(ws, &commentary, Options::default()).unwrap();
    import(ws, &root.join("Nets"), Options::default()).unwrap();
}

#[cfg(unix)]
#[test]
fn init_records_size_and_mtime_without_reading_contents() {
    use std::os::unix::fs::PermissionsExt;
    let root = fresh("lazy-init");
    let game = root.join("game");
    copy_dir(&fixtures().join("fl27-game"), &game);
    // A file nobody may read: hashing it at init would fail.
    let secret = game.join("Data/locked.cpk");
    fs::write(&secret, "locked").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let ws = Workspace::init(&root.join("fl-modman"), &game, None);
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();
    let base = ws.unwrap().base().unwrap();

    let locked = &base.files["Data/locked.cpk"];
    assert!(!locked.known() && locked.size == 6 && locked.mtime.is_some());
    assert!(!base.files["Data/dt41_eng_all.cpk"].known());
    // The documents are read anyway, so their hashes are known.
    assert!(base.files[SIDER_INI].known() && base.files[MAP_TEAMS].known());
    assert!(base.exe_sha256.is_some());
}

#[test]
fn a_plan_hashes_the_base_files_it_replaces_and_keeps_them() {
    let (game, mut ws) = lab("lazy-touch");
    import_mods(&mut ws, "lazy-touch");
    let day0 = tree(&game);
    ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    let cache = fs::read_to_string(ws.dir.join("hashes.json")).unwrap();
    assert!(cache.contains(CPK) && cache.contains(NETS), "{cache}");
    assert!(
        !cache.contains("dt41_eng_all"),
        "untouched files are not hashed"
    );

    assert_eq!(apply(&mut ws).unwrap(), Some(1));
    let base = ws.base().unwrap();
    assert!(base.files[CPK].known() && base.files[NETS].known());
    assert!(!base.files["Data/dt41_eng_all.cpk"].known());
    let kept = ws.dir.join("originals");
    assert_eq!(fs::read(kept.join(CPK)).unwrap(), day0[CPK]);
    assert_eq!(fs::read(kept.join(NETS)).unwrap(), day0[NETS]);

    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    assert_eq!(apply(&mut ws).unwrap(), Some(2));
    assert_eq!(tree(&game), day0, "disable all returns to day one");
    ws.rollback(1, true).unwrap();
    assert_eq!(fs::read(game.join(NETS)).unwrap(), b"return 'new nets'");
    assert_eq!(apply(&mut ws).unwrap(), Some(4), "nothing drifted");
}

#[test]
fn a_base_file_whose_size_or_mtime_moved_is_drift() {
    let (game, mut ws) = lab("lazy-drift");
    import_mods(&mut ws, "lazy-drift");

    // Same bytes, newer mtime, on a file the plan replaces: no hash to compare, so it changed.
    let cpk = game.join(CPK);
    set_mtime(&cpk, mtime(&cpk) + Duration::from_secs(60));
    match apply(&mut ws) {
        Err(Error::Drift(paths)) => assert_eq!(paths, [CPK]),
        other => panic!("{other:?}"),
    }
    assert!(!game.join(FACE).exists(), "nothing written");
    assert_eq!(ws.accept_drift().unwrap(), [CPK]);
    assert!(ws.base().unwrap().files[CPK].known());

    // Same size, other bytes, on a base file no mod touches: not drift (apply leaves it), but
    // `check` reports it.
    let dt = game.join("Data/dt41_eng_all.cpk");
    let len = fs::metadata(&dt).unwrap().len() as usize;
    fs::write(&dt, vec![b'x'; len]).unwrap();
    set_mtime(&dt, mtime(&dt) + Duration::from_secs(60));
    apply(&mut ws).unwrap();
    assert_eq!(fs::read(&dt).unwrap(), vec![b'x'; len]);
    let (_, bad, info) = ws.check_game(false).unwrap();
    assert_eq!(bad, Vec::<String>::new());
    assert_eq!(info, ["Data/dt41_eng_all.cpk: content changed"]);

    // A base file with a known hash whose mtime moved is hashed to confirm: not drift.
    for p in [game.join(MAP_TEAMS), dt] {
        set_mtime(&p, mtime(&p) + Duration::from_secs(60));
    }
    assert!(apply(&mut ws).is_ok(), "same content, newer mtime");
}

#[test]
fn a_schema_1_workspace_still_applies_and_rolls_back() {
    let (game, mut ws) = lab("lazy-schema1");
    // A fully hashed base snapshot written by the schema-1 engine for the fixture game.
    let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/base-schema1.json");
    fs::remove_file(ws.dir.join(&ws.state.base)).unwrap();
    fs::copy(&old, ws.dir.join("base-21b2ffccbad55221.json")).unwrap();
    ws.state.base = "base-21b2ffccbad55221.json".into();
    ws.save().unwrap();
    let base = ws.base().unwrap();
    assert_eq!(base.schema, 1);
    assert!(base.files.values().all(|f| f.known() && f.mtime.is_none()));

    import_mods(&mut ws, "lazy-schema1");
    let day0 = tree(&game);
    assert_eq!(apply(&mut ws).unwrap(), Some(1));
    let gen1 = tree(&game);
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    assert_eq!(apply(&mut ws).unwrap(), Some(2));
    assert_eq!(tree(&game), day0);
    ws.rollback(1, true).unwrap();
    assert_eq!(tree(&game), gen1);
    assert_eq!(apply(&mut ws).unwrap(), Some(4), "nothing drifted");
    assert_eq!(ws.check_game(false).unwrap().1, Vec::<String>::new());
    assert_eq!(ws.check_game(true).unwrap().1, Vec::<String>::new());
    let after = ws.base().unwrap();
    assert_eq!((after.schema, &after.files), (1, &base.files));
    assert_eq!(ws.state.base, "base-21b2ffccbad55221.json");
}

#[test]
fn check_hashes_placed_files_and_check_full_hashes_everything() {
    let (game, mut ws) = lab("lazy-check");
    import_mods(&mut ws, "lazy-check");
    apply(&mut ws).unwrap();
    assert_eq!(ws.check_game(false).unwrap().1, Vec::<String>::new());

    // A placed file edited in place: plain check rehashes placed files.
    edit_in_place(&game.join(FACE), b"FACE");
    let bad = ws.check_game(false).unwrap().1;
    assert_eq!(bad, [format!("{FACE}: content changed")]);
    edit_in_place(&game.join(FACE), b"face");

    // A base file with a known hash, edited in place after a plan cached its hash: plain check
    // trusts size and mtime, --full reads it.
    ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    let ini = game.join(MAP_TEAMS);
    let (old, mut bytes) = (fs::read(&ini).unwrap(), fs::read(&ini).unwrap());
    bytes[0] = if bytes[0] == b'#' { b';' } else { b'#' };
    edit_in_place(&ini, &bytes);
    assert_eq!(ws.check_game(false).unwrap().1, Vec::<String>::new());
    assert!(!ws.base().unwrap().files["Data/dt41_eng_all.cpk"].known());
    let info = ws.check_game(true).unwrap().2;
    assert_eq!(info, [format!("{MAP_TEAMS}: content changed")]);
    edit_in_place(&ini, &old);
    // --full also records the hashes the base did not have (runtime-rewritten files aside).
    let base = ws.base().unwrap();
    let unhashed = base.files.iter().filter(|(_, f)| !f.known());
    let unhashed: Vec<_> = unhashed.map(|(p, _)| p.as_str()).collect();
    assert_eq!(unhashed, ["SiderAddons/modules/camera.ini"]);

    // A missing base file and a base file whose size moved.
    fs::remove_file(game.join("Data/dt41_eng_all.cpk")).unwrap();
    fs::write(game.join("SiderAddons/sider.dll"), "bigger than before").unwrap();
    let mut info = ws.check_game(false).unwrap().2;
    info.sort();
    assert_eq!(
        info,
        [
            "Data/dt41_eng_all.cpk: missing",
            "SiderAddons/sider.dll: content changed"
        ]
    );
}
