//! `hide`: a mod removes a stock game file while it is on (e.g. "remove dt18_all.cpk in Data
//! Folder"); the file is kept in `originals/` and comes back when the mod is off.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use fl_core::import::{Imported, Options, import};
use fl_core::manifest::Package;
use fl_core::workspace::Workspace;

const DT18: &str = "Data/dt18_all.cpk";
const DT13: &str = "Data/dt13_all.cpk";

/// The fixture game plus a stock `Data/dt18_all.cpk`, with a workspace.
fn lab_dt18(name: &str) -> (PathBuf, Workspace) {
    let root = fresh(name);
    let game = root.join("game");
    copy_dir(&fixtures().join("fl27-game"), &game);
    write_files(&game, &[(DT18, "stock dt18")]);
    let ws = Workspace::init(&root.join("fl-modman"), &game, None).unwrap();
    (game, ws)
}

/// Imports a mod folder holding `game/dt13_all.cpk` with the given `mod.toml`.
fn import_with(ws: &mut Workspace, name: &str, toml: &str) -> fl_core::Result<Imported> {
    let src = fresh(name);
    write_files(&src.join("Ignite"), &[("dt13_all.cpk", "mod dt13")]);
    let manifest = src.join("mod.toml");
    fs::write(&manifest, toml).unwrap();
    let opt = Options {
        manifest: Some(&manifest),
        kind: Some("loose".parse().unwrap()),
        ..Options::default()
    };
    import(ws, &src.join("Ignite"), opt)
}

const IGNITE: &str = "hide = [\"@game/Data/dt18_all.cpk\"]\n\
                      [[put]]\nfrom = \"game/dt13_all.cpk\"\nto = \"@data/\"\n";

fn apply(ws: &mut Workspace) -> fl_core::Result<Option<u32>> {
    let list = ws.enabled();
    ws.apply(&list, "apply", true, true).map(|r| r.1)
}

#[test]
fn a_hidden_file_is_kept_removed_and_restored_byte_for_byte() {
    let (game, mut ws) = lab_dt18("hide-round-trip");
    let day0 = tree(&game);
    let m = import_with(&mut ws, "hide-round-trip-src", IGNITE).unwrap();
    assert_eq!(m.hidden, [DT18]);

    let text = ws.apply(&ws.enabled(), "apply", false, true).unwrap().0;
    let text = text.render_text();
    assert!(
        text.contains(&format!("  - hide {DT18}  ignite\n")),
        "{text}"
    );
    assert!(
        !text.contains(&format!("del   {DT18}")),
        "one line per hide: {text}"
    );
    assert_eq!(tree(&game), day0, "a dry run writes nothing");

    assert_eq!(apply(&mut ws).unwrap(), Some(1));
    let gen1 = tree(&game);
    assert!(
        !gen1.contains_key(DT18),
        "the stock file is out of the game"
    );
    assert_eq!(gen1[DT13], b"mod dt13");
    let kept = ws.dir.join("originals").join(DT18);
    assert_eq!(fs::read(kept).unwrap(), b"stock dt18", "kept for undo");
    let (_, bad, info) = ws.check_game(false).unwrap();
    assert_eq!((bad, info), (vec![], vec![]), "absent as expected");
    assert_eq!(ws.check_game(true).unwrap().1, Vec::<String>::new());

    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    assert_eq!(apply(&mut ws).unwrap(), Some(2));
    assert_eq!(tree(&game), day0, "disabling restores it byte for byte");

    ws.rollback(1, true).unwrap();
    assert_eq!(tree(&game), gen1, "rollback hides it again");
    assert_eq!(apply(&mut ws).unwrap(), Some(4), "nothing drifted");
}

#[test]
fn a_hidden_file_put_back_by_hand_is_drift_and_a_check_mismatch() {
    let (game, mut ws) = lab_dt18("hide-drift");
    import_with(&mut ws, "hide-drift-src", IGNITE).unwrap();
    apply(&mut ws).unwrap();
    write_files(&game, &[(DT18, "by hand")]);
    let bad = ws.check_game(false).unwrap().1;
    assert_eq!(bad, [format!("{DT18}: hidden by a mod but present")]);
    match apply(&mut ws) {
        Err(fl_core::Error::Drift(d)) => assert_eq!(d, [DT18]),
        other => panic!("expected drift, got {other:?}"),
    }
    ws.restore().unwrap();
    assert!(!game.join(DT18).exists(), "restore hides it again");
}

#[test]
fn hiding_a_document_or_a_dotdot_path_is_refused() {
    let (_, mut ws) = lab_dt18("hide-refuse");
    for (i, (hide, why)) in [
        ("@sider/sider.ini", "managed document"),
        (
            "@game/SiderAddons/content/stadiums/map_teams.txt",
            "managed document",
        ),
        ("@game/../outside.cpk", ".."),
        ("@nope/x.cpk", "unknown root"),
        ("/etc/passwd", "@<root>"),
    ]
    .iter()
    .enumerate()
    {
        let toml = format!(
            "hide = [\"{hide}\"]\n{}",
            IGNITE.lines().skip(1).collect::<Vec<_>>().join("\n")
        );
        let err = import_with(&mut ws, &format!("hide-refuse-{i}"), &toml)
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(err.contains(why), "{hide}: {err}");
    }
    assert!(ws.state.mods.is_empty(), "nothing was added");
}

#[test]
fn a_stock_file_missing_when_first_hidden_is_drift_then_accept_drift_and_disable_work() {
    let (game, mut ws) = lab_dt18("hide-missing");
    fs::remove_file(game.join(DT18)).unwrap(); // the user followed the readme by hand
    import_with(&mut ws, "hide-missing-src", IGNITE).unwrap();
    let before = tree(&game);
    match apply(&mut ws) {
        Err(fl_core::Error::Drift(d)) => assert_eq!(d, [DT18]),
        other => panic!("expected drift, got {other:?}"),
    }
    assert_eq!(tree(&game), before, "nothing written");
    assert_eq!(ws.accept_drift().unwrap(), [DT18]);
    apply(&mut ws).unwrap();
    assert!(!game.join(DT18).exists());
    assert!(!ws.dir.join("originals").join(DT18).exists());
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    apply(&mut ws).unwrap();
    assert!(!game.join(DT18).exists(), "disabling restores nothing");
    assert!(!game.join(DT13).exists());
}

/// The fixture game without `Data/dt18_all.cpk` (deleted by hand before init), with a workspace.
fn lab_without_dt18(name: &str) -> (PathBuf, Workspace) {
    let root = fresh(name);
    let game = root.join("game");
    copy_dir(&fixtures().join("fl27-game"), &game);
    let ws = Workspace::init(&root.join("fl-modman"), &game, None).unwrap();
    (game, ws)
}

#[test]
fn hiding_a_file_deleted_before_init_is_a_no_op() {
    let (game, mut ws) = lab_without_dt18("hide-absent");
    let day0 = tree(&game);
    let m = import_with(&mut ws, "hide-absent-src", IGNITE).unwrap();
    assert!(m.hidden.is_empty(), "nothing of the base is hidden");
    assert_eq!(m.absent, [DT18]);
    let text = ws.apply(&ws.enabled(), "apply", false, true).unwrap().0;
    let text = text.render_text();
    let line = format!("hide {DT18}: already absent");
    assert_eq!(text.matches(&line).count(), 1, "said once: {text}");
    assert_eq!(apply(&mut ws).unwrap(), Some(1));
    assert!(!game.join(DT18).exists());
    assert_eq!(tree(&game)[DT13], b"mod dt13");
    let (_, bad, info) = ws.check_game(false).unwrap();
    assert_eq!((bad, info), (vec![], vec![]));
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    assert_eq!(apply(&mut ws).unwrap(), Some(2));
    assert_eq!(tree(&game), day0, "disabling restores nothing");
}

#[test]
fn hiding_a_file_in_the_game_but_not_in_the_base_is_refused() {
    let (game, mut ws) = lab_without_dt18("hide-not-base");
    write_files(&game, &[(DT18, "added after init")]);
    let err = import_with(&mut ws, "hide-not-base-src", IGNITE)
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(err.contains("not in the base"), "{err}");
    assert!(ws.state.mods.is_empty(), "nothing was added");

    // Absent at import, back before apply: apply refuses and writes nothing.
    fs::remove_file(game.join(DT18)).unwrap();
    import_with(&mut ws, "hide-not-base-src2", IGNITE).unwrap();
    write_files(&game, &[(DT18, "added after import")]);
    let before = tree(&game);
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(err.contains("not in the base"), "{err}");
    assert_eq!(tree(&game), before);
}

#[test]
fn hiding_the_game_exe_or_version_file_is_refused_in_any_case() {
    let (_, mut ws) = lab_dt18("hide-exe");
    let t = target();
    let (exe, ver) = (t.exe.clone(), t.version_file.clone());
    for (i, name) in [
        exe.clone(),
        exe.to_ascii_lowercase(),
        exe.to_ascii_uppercase(),
        ver.clone(),
        ver.to_ascii_uppercase(),
    ]
    .iter()
    .enumerate()
    {
        let toml = format!(
            "hide = [\"@game/{name}\"]\n{}",
            IGNITE.lines().skip(1).collect::<Vec<_>>().join("\n")
        );
        let err = import_with(&mut ws, &format!("hide-exe-{i}"), &toml)
            .map(|_| ())
            .unwrap_err()
            .to_string();
        assert!(err.contains("game version"), "{name}: {err}");
    }
    assert!(ws.state.mods.is_empty(), "nothing was added");
}

fn hider(group: &str, id: &str, path: &str) -> Package {
    write_pkg(group, id, &format!("hide = [\"{path}\"]\n"), &[])
}

fn putter(group: &str, id: &str, to: &str) -> Package {
    let toml = format!("[[put]]\nfrom = \"x\"\nto = \"{to}\"\n");
    write_pkg(group, id, &toml, &[("x", "new")])
}

#[test]
fn a_put_and_a_hide_of_one_path_conflict_and_the_lower_mod_wins() {
    const CPK: &str = "Data/dt41_eng_all.cpk";
    let p = pkgs(vec![
        putter("hide-conflict", "a", "@data/dt41_eng_all.cpk"),
        hider("hide-conflict", "b", "@data/dt41_eng_all.cpk"),
    ]);
    let b = base();
    let d = built(&b, &p, &["a", "b"]);
    assert!(!d.files.contains_key(CPK), "b is lower: the file is hidden");
    assert_eq!(d.hidden[CPK], "b");
    let c = &d.conflicts[0];
    assert_eq!((c.winner.as_str(), c.loser.as_str()), ("b", "a"));
    assert_eq!(c.items, [CPK]);

    let d = built(&b, &p, &["b", "a"]);
    assert_eq!(
        d.files[CPK].by.as_deref(),
        Some("a"),
        "a is lower: its put wins"
    );
    assert!(d.hidden.is_empty());
    let c = &d.conflicts[0];
    assert_eq!((c.winner.as_str(), c.loser.as_str()), ("a", "b"));
}

#[test]
fn two_mods_hiding_one_file_do_not_conflict() {
    let p = pkgs(vec![
        hider("hide-twice", "a", "@data/dt41_eng_all.cpk"),
        hider("hide-twice", "b", "@data/dt41_eng_all.cpk"),
    ]);
    let d = built(&base(), &p, &["a", "b"]);
    assert!(d.conflicts.is_empty());
    assert!(!d.files.contains_key("Data/dt41_eng_all.cpk"));
}

#[test]
fn hiding_a_file_the_mod_also_puts_is_refused() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hide-self/m");
    let _ = fs::remove_dir_all(&dir);
    write_files(
        &dir,
        &[
            ("x", "new"),
            (
                "mod.toml",
                "hide = [\"@data/dt41_eng_all.cpk\"]\n[[put]]\nfrom = \"x\"\nto = \"@data/dt41_eng_all.cpk\"\n",
            ),
        ],
    );
    let err = Package::load(&dir, &target()).unwrap_err().to_string();
    assert!(err.contains("also puts"), "{err}");
}
