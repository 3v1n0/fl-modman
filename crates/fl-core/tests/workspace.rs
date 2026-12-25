//! Apply, history, undo, crash recovery and drift on a copy of the fixture game.

mod common;

use std::fs;

use common::*;
use fl_core::import::{Options, import};
use fl_core::workspace::{Generation, Status, Workspace};

const FACE: &str = "SiderAddons/livecpk/Faces Pack/common/character0/face.bin";
const CPK: &str = "download/01_smkdb_fa1.cpk";

fn apply(ws: &mut Workspace) -> fl_core::Result<Option<u32>> {
    let list = ws.enabled();
    ws.apply(&list, "apply", true, true).map(|r| r.1)
}

fn setup(name: &str) -> (std::path::PathBuf, Workspace) {
    let (game, mut ws) = lab(name);
    let (faces, commentary) = sources(&fresh(&format!("{name}-src")));
    import(&mut ws, &faces, Options::default()).unwrap();
    import(&mut ws, &commentary, Options::default()).unwrap();
    (game, ws)
}

#[test]
fn apply_disable_all_and_rollback_round_trip() {
    let (game, mut ws) = setup("ws-round-trip");
    let day0 = tree(&game);
    let (plan, n) = ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    assert_eq!(
        (plan.ops.len(), n),
        (3, None),
        "dry run: two puts and sider.ini"
    );
    assert_eq!(tree(&game), day0);

    assert_eq!(apply(&mut ws).unwrap(), Some(1));
    let gen1 = tree(&game);
    assert_eq!(gen1[CPK], b"new cpk");
    assert_eq!(gen1[FACE], b"face");
    assert!(
        String::from_utf8_lossy(&gen1[SIDER_INI]).contains(r#"cpk.root = ".\livecpk\Faces Pack""#)
    );
    let kept = ws.dir.join("originals").join(CPK);
    assert_eq!(
        fs::read(kept).unwrap(),
        day0[CPK],
        "the base cpk is kept for undo"
    );

    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    assert_eq!(apply(&mut ws).unwrap(), Some(2));
    assert_eq!(
        tree(&game),
        day0,
        "disable all returns to day one, byte for byte"
    );
    assert!(
        !game.join("SiderAddons/livecpk/Faces Pack").exists(),
        "empty folders are pruned"
    );

    ws.rollback(1, true).unwrap();
    assert_eq!(tree(&game), gen1);
    assert!(ws.state.disabled.is_empty());
    let hist = ws.history().unwrap();
    assert_eq!(hist.len(), 3);
    assert!(hist.iter().all(|g| g.1.status == Status::Complete));
    assert_eq!(apply(&mut ws).unwrap(), Some(4), "nothing drifted");
}

#[test]
fn a_put_in_another_case_keeps_and_restores_the_base_file() {
    let (game, mut ws) = lab("ws-case");
    ws.t.case_insensitive = true; // the game on a Windows filesystem
    let day0 = tree(&game);
    let src = fresh("ws-case-src");
    write_files(&src.join("Dll"), &[("x.dll", "mod dll")]);
    let toml = src.join("mod.toml");
    fs::write(
        &toml,
        "[[put]]\nfrom = \"game/x.dll\"\nto = \"@sider/Sider.DLL\"\n",
    )
    .unwrap();
    let opt = Options {
        manifest: Some(&toml),
        ..Options::default()
    };
    import(&mut ws, &src.join("Dll"), opt).unwrap();

    apply(&mut ws).unwrap();
    let dll = "SiderAddons/sider.dll";
    let now = tree(&game);
    assert_eq!(
        now[dll], b"mod dll",
        "the put lands on the base file's spelling"
    );
    assert!(!now.contains_key("SiderAddons/Sider.DLL"));
    let kept = fs::read(ws.dir.join("originals").join(dll)).unwrap();
    assert_eq!(kept, day0[dll], "the base file is kept for undo");

    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    apply(&mut ws).unwrap();
    assert_eq!(tree(&game), day0, "disabling restores the base file");
}

#[cfg(unix)]
#[test]
fn assets_are_symlinked_and_scripts_and_text_are_copied() {
    use std::os::unix::fs::MetadataExt;
    let (game, mut ws) = setup("ws-links");
    let lua = fresh("ws-links-lua");
    write_files(
        &lua,
        &[
            ("Cam/modules/Cam.lua", "return {}"),
            ("Cam/modules/Cam.ini", "a=1"),
        ],
    );
    import(&mut ws, &lua, Options::default()).unwrap();
    apply(&mut ws).unwrap();
    let ino = |p: &std::path::Path| fs::metadata(p).unwrap().ino();
    let mods = ws.dir.join("mods");
    let linked = |game_path: &str, payload: &str, id: &str| {
        let p = game.join(game_path);
        let meta = fs::symlink_metadata(&p).unwrap();
        assert!(meta.file_type().is_symlink(), "{game_path} is a symlink");
        let target = fs::read_link(&p).unwrap();
        assert_eq!(
            target,
            fs::canonicalize(mods.join(id).join(payload)).unwrap(),
            "{game_path} points at its payload"
        );
        assert_eq!(ino(&p), ino(&mods.join(id).join(payload)));
    };
    linked(CPK, CPK, "commentary");
    linked(FACE, "Faces Pack/common/character0/face.bin", "faces");
    for (game_path, payload) in [
        ("SiderAddons/modules/Cam.lua", "modules/Cam.lua"),
        ("SiderAddons/modules/Cam.ini", "modules/Cam.ini"),
    ] {
        let p = game.join(game_path);
        assert!(
            !fs::symlink_metadata(&p).unwrap().file_type().is_symlink(),
            "{game_path} is copied"
        );
        assert_ne!(ino(&p), ino(&mods.join("ws-links-lua").join(payload)));
    }
}

#[cfg(unix)]
#[test]
fn directory_links_are_disabled_and_reenabled_around_the_payload() {
    let (game, mut ws) = lab("ws-dir-off");
    let src = fresh("ws-dir-off-src").join("Pack");
    write_files(
        &src,
        &[("New/common/a.dds", "a"), ("New/common/b.dds", "b")],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    apply(&mut ws).unwrap();
    let dir = game.join("SiderAddons/livecpk/New");
    let payload_dir = ws.dir.join("mods/pack/New/common");
    assert!(fs::symlink_metadata(&dir).unwrap().file_type().is_symlink());

    ws.state.disabled.insert("pack".into());
    apply(&mut ws).unwrap();
    assert!(!dir.exists() && fs::symlink_metadata(&dir).is_err());
    for (name, want) in [("a.dds", b"a"), ("b.dds", b"b")] {
        assert_eq!(
            fs::read(payload_dir.join(name)).unwrap(),
            want,
            "disabling a directory link leaves the payload alone"
        );
    }

    ws.state.disabled.remove("pack");
    apply(&mut ws).unwrap();
    assert!(fs::symlink_metadata(&dir).unwrap().file_type().is_symlink());
    assert_eq!(
        fs::read(game.join("SiderAddons/livecpk/New/common/a.dds")).unwrap(),
        b"a"
    );
}

#[cfg(unix)]
#[test]
fn adding_a_file_below_a_directory_link_expands_it_to_file_links() {
    use std::os::unix::fs::MetadataExt;
    let (game, mut ws) = lab("ws-dir-expand");
    let src = fresh("ws-dir-expand-src");
    write_files(
        &src.join("one"),
        &[("New/common/a.dds", "a"), ("New/common/a2.dds", "a2")],
    );
    write_files(&src.join("two"), &[("New/common/b.dds", "b")]);
    import(&mut ws, &src.join("one"), Options::default()).unwrap();
    apply(&mut ws).unwrap();
    let dir = game.join("SiderAddons/livecpk/New");
    assert!(fs::symlink_metadata(&dir).unwrap().file_type().is_symlink());

    import(&mut ws, &src.join("two"), Options::default()).unwrap();
    apply(&mut ws).unwrap();
    assert!(!fs::symlink_metadata(&dir).unwrap().file_type().is_symlink());
    let a = game.join("SiderAddons/livecpk/New/common/a.dds");
    let b = game.join("SiderAddons/livecpk/New/common/b.dds");
    for (placed, payload) in [
        (&a, ws.dir.join("mods/one/New/common/a.dds")),
        (&b, ws.dir.join("mods/two/New/common/b.dds")),
    ] {
        assert!(
            fs::symlink_metadata(placed)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::metadata(placed).unwrap().ino(),
            fs::metadata(&payload).unwrap().ino()
        );
    }
    assert_eq!(fs::read(&a).unwrap(), b"a");
    assert_eq!(fs::read(&b).unwrap(), b"b");
}

#[cfg(unix)]
#[test]
fn an_old_file_tree_collapses_to_one_directory_link_and_is_reported() {
    use fl_core::plan::DirLink;
    let (game, mut ws) = lab("ws-dir-collapse");
    let src = fresh("ws-dir-collapse-src").join("mod");
    write_files(&src, &[("New/common/a.dds", "a"), ("New/other/b.dds", "b")]);
    import(&mut ws, &src, Options::default()).unwrap();
    let payload = ws.dir.join("mods/mod/New");
    let root = game.join("SiderAddons/livecpk/New");
    fs::create_dir_all(root.join("common")).unwrap();
    std::os::unix::fs::symlink(payload.join("common/a.dds"), root.join("common/a.dds")).unwrap();
    std::os::unix::fs::symlink(payload.join("other"), root.join("other")).unwrap();

    let (plan, n) = ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    assert_eq!(n, None);
    assert_eq!(
        plan.dir_links,
        [DirLink {
            path: "SiderAddons/livecpk/New".into(),
            by: "mod".into(),
            files: 2,
            bytes: 2,
        }]
    );
    let text = plan.render_text();
    assert!(
        text.contains("+ link  SiderAddons/livecpk/New   2 files   2 B   mod"),
        "{text}"
    );
    assert!(
        text.contains("Plan: 0 put (0 B), 1 link (2 files, 2 B),"),
        "{text}"
    );
    assert!(!text.contains("+ put"), "{text}");

    let (_, n) = ws.apply(&ws.enabled(), "apply", true, true).unwrap();
    assert_eq!(n, Some(1));
    assert!(
        fs::symlink_metadata(&root)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::canonicalize(&root).unwrap(),
        fs::canonicalize(&payload).unwrap()
    );
    assert_eq!(
        fs::read(game.join("SiderAddons/livecpk/New/common/a.dds")).unwrap(),
        b"a"
    );
    assert_eq!(
        fs::read(game.join("SiderAddons/livecpk/New/other/b.dds")).unwrap(),
        b"b"
    );
    assert_eq!(fs::read(payload.join("common/a.dds")).unwrap(), b"a");
    assert_eq!(fs::read(payload.join("other/b.dds")).unwrap(), b"b");
}

#[cfg(unix)]
#[test]
fn overwriting_base_files_still_allows_one_root_directory_link() {
    let (game, mut ws) = lab("ws-dir-base");
    let src = fresh("ws-dir-base-src").join("mod");
    write_files(
        &src,
        &[
            ("Next Gen Graphics/common/render/thumbnail.dds", "new"),
            ("Next Gen Graphics/common/render/new.dds", "x"),
        ],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    let root = game.join("SiderAddons/livecpk/Next Gen Graphics");
    let original = fs::read(root.join("common/render/thumbnail.dds")).unwrap();
    let (plan, _) = ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    assert_eq!(plan.dir_links.len(), 1, "{:?}", plan.dir_links);
    assert_eq!(
        plan.dir_links[0].path,
        "SiderAddons/livecpk/Next Gen Graphics"
    );
    assert_eq!(plan.dir_links[0].files, 2);

    apply(&mut ws).unwrap();
    assert!(
        fs::symlink_metadata(&root)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read(root.join("common/render/thumbnail.dds")).unwrap(),
        b"new"
    );
    assert_eq!(fs::read(root.join("common/render/new.dds")).unwrap(), b"x");
    assert_eq!(
        fs::read(
            ws.dir.join(
                "originals/SiderAddons/livecpk/Next Gen Graphics/common/render/thumbnail.dds"
            )
        )
        .unwrap(),
        original,
        "the overwritten base file is kept for undo"
    );

    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    apply(&mut ws).unwrap();
    assert!(
        !fs::symlink_metadata(&root)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read(root.join("common/render/thumbnail.dds")).unwrap(),
        original
    );
    assert!(!root.join("common/render/new.dds").exists());
}

#[cfg(unix)]
#[test]
fn a_copied_script_keeps_its_new_directory_real() {
    use std::os::unix::fs::MetadataExt;
    let (game, mut ws) = lab("ws-dir-mixed");
    let src = fresh("ws-dir-mixed-src").join("mixed");
    write_files(
        &src,
        &[("New/common/a.dds", "a"), ("New/common/b.lua", "b")],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    apply(&mut ws).unwrap();
    let dir = game.join("SiderAddons/livecpk/New");
    assert!(!fs::symlink_metadata(&dir).unwrap().file_type().is_symlink());
    let a = game.join("SiderAddons/livecpk/New/common/a.dds");
    let b = game.join("SiderAddons/livecpk/New/common/b.lua");
    assert!(fs::symlink_metadata(&a).unwrap().file_type().is_symlink());
    assert!(!fs::symlink_metadata(&b).unwrap().file_type().is_symlink());
    assert_ne!(
        fs::metadata(&b).unwrap().ino(),
        fs::metadata(ws.dir.join("mods/mixed/New/common/b.lua"))
            .unwrap()
            .ino()
    );
}

#[cfg(unix)]
#[test]
fn a_static_desktop_ini_does_not_block_whole_folder_link() {
    let (game, mut ws) = lab("ws-dir-desktop-ini");
    let src = fresh("ws-dir-desktop-ini-src").join("mod");
    write_files(
        &src,
        &[
            ("New/common/a.dds", "a"),
            ("New/common/b.dds", "b"),
            ("New/common/desktop.ini", "static"),
        ],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    apply(&mut ws).unwrap();
    let root = game.join("SiderAddons/livecpk/New");
    assert!(
        fs::symlink_metadata(&root)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read(root.join("common/desktop.ini")).unwrap(),
        b"static"
    );
}

#[cfg(unix)]
#[test]
fn the_running_game_is_its_process_name_not_a_mention() {
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    let exe = "fl-test-game.exe";
    let mut game = Command::new("sleep")
        .arg0(format!(r"Z:\games\{exe}"))
        .arg("5")
        .spawn()
        .unwrap();
    let mut tool = Command::new("sh")
        .args(["-c", "sleep 5; true", "fl-test-tool.exe"])
        .spawn()
        .unwrap();
    assert!(fl_core::HOST.game_running(exe));
    assert!(!fl_core::HOST.game_running("fl-test-tool.exe"));
    for p in [&mut game, &mut tool] {
        p.kill().unwrap();
        p.wait().unwrap();
    }
}

/// Writes generation `n` as apply does before it writes the game: in progress, with the paths it
/// is about to place (`files`).
fn interrupt(ws: &Workspace, n: u32, mods: &[&str], files: &[(&str, &str)]) {
    let mods = mods.iter().map(|m| m.to_string()).collect();
    let files = files.iter().map(|(p, body)| {
        let h = fl_core::base::FileHash {
            b3: fl_core::hash::b3_bytes(body.as_bytes()),
            size: body.len() as u64,
            mtime: None,
        };
        (p.to_string(), h)
    });
    let g = Generation {
        status: Status::InProgress,
        mods,
        files: files.collect(),
        ..Default::default()
    };
    fs::write(
        ws.dir.join(format!("history/{n:04}.toml")),
        toml::to_string(&g).unwrap(),
    )
    .unwrap();
}

#[test]
fn an_interrupted_apply_is_finished_or_rolled_back() {
    let (game, mut ws) = setup("ws-crash");
    ws.state.disabled.insert("commentary".into());
    apply(&mut ws).unwrap();
    let gen1 = tree(&game);

    // Crash halfway through generation 2: the base cpk kept, the new one placed, nothing marked
    // complete.
    interrupt(&ws, 2, &["faces", "commentary"], &[(CPK, "new cpk")]);
    let kept = ws.dir.join("originals").join(CPK);
    fs::create_dir_all(kept.parent().unwrap()).unwrap();
    fs::copy(game.join(CPK), kept).unwrap();
    fs::write(game.join(CPK), "new cpk").unwrap();
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(err.contains("generation 2 was interrupted"), "{err}");
    assert_eq!(ws.recover(false).unwrap(), 2);
    assert_eq!(tree(&game), gen1);
    assert_eq!(ws.history().unwrap()[1].1.status, Status::RolledBack);

    interrupt(&ws, 3, &["faces", "commentary"], &[(CPK, "new cpk")]);
    assert_eq!(ws.recover(true).unwrap(), 3);
    assert_eq!(fs::read(game.join(CPK)).unwrap(), b"new cpk");
    ws.state.disabled.clear();
    let (plan, _) = ws.apply(&ws.enabled(), "apply", false, false).unwrap();
    assert!(
        plan.ops.is_empty(),
        "the disk is the finished generation: {:?}",
        plan.ops
    );
}

#[test]
fn plans_read_known_paths_only_and_keep_an_unchanged_cache() {
    let (game, mut ws) = setup("ws-known");
    fs::write(game.join("stray.bin"), "x").unwrap();
    let cache = ws.dir.join("hashes.json");
    let mtime = || fs::metadata(&cache).unwrap().modified().unwrap();
    ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    let before = mtime();
    assert!(!fs::read_to_string(&cache).unwrap().contains("stray.bin"));
    ws.apply(&ws.enabled(), "apply", false, true).unwrap();
    assert_eq!(mtime(), before, "an unchanged cache is not rewritten");
}

#[test]
fn drift_is_refused_then_restored_or_accepted() {
    let (game, mut ws) = setup("ws-drift");
    apply(&mut ws).unwrap();

    // A file the tool placed is edited by hand: refuse, then restore.
    replace_placed(&game, FACE, b"hacked");
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(err.contains(FACE) && err.contains("accept-drift"), "{err}");
    ws.restore().unwrap();
    assert_eq!(fs::read(game.join(FACE)).unwrap(), b"face");

    // A game update rewrites a base file and the exe; an exe-guarded mod is in the list.
    let exe = ws.base().unwrap().exe_sha256.unwrap();
    write_files(
        &ws.dir.join("mods/guarded"),
        &[("mod.toml", &format!("exe = \"{exe}\"\n"))],
    );
    ws.state.mods.push("guarded".into());
    fs::write(game.join("Data/dt41_eng_all.cpk"), "patched").unwrap();
    fs::write(game.join("FL_2027.exe"), "new exe").unwrap();
    // Only the exe is drift: its hash guards mods. No mod touches the cpk.
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(
        err.contains("1 file(s) changed") && err.contains("FL_2027.exe"),
        "{err}"
    );
    ws.restore().unwrap();
    assert_eq!(
        fs::read(game.join("Data/dt41_eng_all.cpk")).unwrap(),
        b"patched",
        "restore leaves a base file no mod placed as it is"
    );

    let accepted = ws.accept_drift().unwrap();
    assert_eq!(accepted, ["FL_2027.exe"]);
    assert_ne!(ws.base().unwrap().exe_sha256.unwrap(), exe);
    let (plan, _) = ws.apply(&ws.enabled(), "apply", true, true).unwrap();
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.starts_with("guarded disabled")),
        "{:?}",
        plan.warnings
    );
    assert_eq!(
        fs::read(game.join("Data/dt41_eng_all.cpk")).unwrap(),
        b"patched"
    );

    // Files Sider modules rewrite at runtime are not drift and keep their edits.
    fs::write(game.join("SiderAddons/modules/camera.ini"), "runtime").unwrap();
    apply(&mut ws).unwrap();
    assert_eq!(
        fs::read(game.join("SiderAddons/modules/camera.ini")).unwrap(),
        b"runtime"
    );
}

/// A base file no mod places, rewritten by the game while it runs (an add-on cache).
const CACHE: &str = "SiderAddons/livecpk/root/common/etc/base.bin";

#[test]
fn a_base_file_no_mod_touches_is_not_drift() {
    let (game, mut ws) = setup("ws-untouched");
    assert_eq!(apply(&mut ws).unwrap(), Some(1));
    let gen1 = tree(&game);

    // The game rewrites a file and deletes another after a match.
    fs::write(game.join(CACHE), "rewritten by the game").unwrap();
    fs::remove_file(game.join("SiderAddons/livecpk/Next Gen Graphics/common/render/thumbnail.dds"))
        .unwrap();
    assert_eq!(
        apply(&mut ws).unwrap(),
        Some(2),
        "apply needs no accept-drift"
    );
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    assert_eq!(apply(&mut ws).unwrap(), Some(3), "disable all + apply");
    assert!(!game.join(FACE).exists());
    assert_eq!(
        fs::read(game.join(CACHE)).unwrap(),
        b"rewritten by the game"
    );

    // History stays usable: rollback to 1 checks and writes only what gen 1 placed.
    ws.rollback(1, true).unwrap();
    let mut now = tree(&game);
    assert_eq!(now.remove(CACHE).unwrap(), b"rewritten by the game");
    let mut want = gen1.clone();
    want.remove(CACHE);
    want.remove("SiderAddons/livecpk/Next Gen Graphics/common/render/thumbnail.dds");
    assert_eq!(now, want);

    // A file fl-modman placed and edited by hand is still drift, and only it.
    replace_placed(&game, FACE, b"hand edit");
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(
        err.contains(FACE) && err.contains("1 file(s) changed"),
        "{err}"
    );
    ws.restore().unwrap();
    assert_eq!(fs::read(game.join(FACE)).unwrap(), b"face");

    // check still reports the game's own changes (informational there).
    let (_, bad, info) = ws.check_game(false).unwrap();
    assert!(info.iter().any(|b| b.contains(CACHE)), "{info:?}");
    assert!(!bad.iter().any(|b| b.contains(CACHE)), "{bad:?}");

    // A rollback still checks every path it writes: a base file restored at generation 3 and
    // changed since is drift for a rollback to 1 (which replaces it).
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    apply(&mut ws).unwrap();
    fs::write(game.join(CPK), "patched").unwrap();
    let err = ws.rollback(1, true).unwrap_err().to_string();
    assert!(err.contains(CPK) && !err.contains(CACHE), "{err}");
    assert!(!game.join(FACE).exists(), "nothing written");
}

#[test]
fn a_base_file_the_plan_replaces_is_still_drift_when_changed() {
    let (game, mut ws) = setup("ws-touched");
    let before = tree(&game);
    fs::write(game.join(CPK), "game update").unwrap();
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(
        err.contains(CPK) && err.contains("1 file(s) changed"),
        "{err}"
    );
    let mut now = tree(&game);
    assert_eq!(
        now.insert(CPK.into(), before[CPK].clone()).unwrap(),
        b"game update"
    );
    assert_eq!(now, before, "nothing written");
    assert!(!ws.dir.join("originals").join(CPK).exists());
}

const PAYLOAD: &str = "mods/faces/Faces Pack/common/character0/face.bin";

#[test]
fn plan_reads_the_index_and_check_rehashes() {
    let (game, mut ws) = setup("ws-index");
    let index = ws.dir.join("mods/faces/index.json");
    let text = fs::read_to_string(&index).unwrap();
    assert!(
        text.contains("Faces Pack/common/character0/face.bin"),
        "{text}"
    );
    assert!(!text.contains("mod.toml"));
    assert_eq!(ws.check_mods().unwrap(), (2, vec![]));

    // Same size, other content: the plan never reads the payload, `check` sees it.
    let before = ws.apply(&ws.enabled(), "apply", false, true).unwrap().0;
    fs::write(ws.dir.join(PAYLOAD), "FACE").unwrap();
    let after = ws.apply(&ws.enabled(), "apply", false, true).unwrap().0;
    assert_eq!(before, after);
    let (_, bad) = ws.check_mods().unwrap();
    let face = "faces: Faces Pack/common/character0/face.bin: content changed";
    assert_eq!(bad, [face]);

    // Apply guards what it places by size only.
    fs::write(ws.dir.join(PAYLOAD), "longer").unwrap();
    let err = apply(&mut ws).unwrap_err().to_string();
    assert!(err.contains("fl-modman check"), "{err}");
    assert!(!game.join(FACE).exists());
}

#[test]
fn a_workspace_without_indexes_gets_them_once() {
    let (_, ws) = setup("ws-migrate");
    let index = ws.dir.join("mods/faces/index.json");
    let want = fs::read(&index).unwrap();
    fs::remove_file(&index).unwrap();
    fs::remove_file(ws.dir.join("mods/commentary/index.json")).unwrap();
    let (_, bad) = ws.check_mods().unwrap();
    assert_eq!(bad, ["faces: no index.json", "commentary: no index.json"]);

    let pkgs = ws.packages().unwrap();
    assert_eq!(pkgs["faces"].puts[FACE].hash.size, 4);
    assert_eq!(fs::read(&index).unwrap(), want);
    assert!(ws.dir.join("mods/commentary/index.json").is_file());
    assert_eq!(ws.check_mods().unwrap().1, Vec::<String>::new());
}

/// Every file and folder under `root` (folders with a trailing `/`).
fn entries(root: &std::path::Path) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if p.is_dir() {
                out.insert(rel + "/");
                todo.push(p);
            } else {
                out.insert(rel);
            }
        }
    }
    out
}

#[test]
fn recover_after_a_failed_apply_leaves_no_temp_file_or_new_folder() {
    let (game, mut ws) = lab("ws-failed-apply");
    let src = fresh("ws-failed-apply-src").join("kit");
    write_files(
        &src,
        &[
            ("Kit/common/a/one.dds", "1"),
            ("Kit/common/b/two.dds", "2"),
            ("Kit/common/c/three.dds", "3"),
        ],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    // A folder in the way of one file: the rename onto it fails ("Access is denied" on Windows).
    let blocked = game.join("SiderAddons/livecpk/Kit/common/b/two.dds");
    fs::create_dir_all(blocked.join("keep")).unwrap();
    let (before, files) = (entries(&game), tree(&game));
    assert!(apply(&mut ws).is_err());
    let tmp = "SiderAddons/livecpk/Kit/common/b/two.dds.flmm-tmp";
    assert!(
        !game.join(tmp).exists(),
        "a failed rename removes its temp file"
    );
    // What a crash in the middle of a write leaves: a temp file in a folder apply created.
    write_files(
        &game,
        &[("SiderAddons/livecpk/Kit/common/c/three.dds.flmm-tmp", "3")],
    );
    assert!(ws.recover(false).is_ok());
    assert_eq!(entries(&game), before);
    assert_eq!(tree(&game), files);
}

/// A folder that was in the game before the apply, empty, is not removed by recover even when
/// the interrupted generation would have put a file in it (but never wrote it).
#[test]
fn recover_keeps_an_empty_folder_the_failed_apply_never_wrote_to() {
    let (game, mut ws) = lab("ws-failed-apply-empty");
    let src = fresh("ws-failed-apply-empty-src").join("kit");
    write_files(
        &src,
        &[
            ("Kit/common/a/one.dds", "1"),
            ("Kit/common/b/two.dds", "2"),
            ("Kit/common/c/three.dds", "3"),
            ("Kit/common/user_empty/four.dds", "4"),
        ],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    let user_empty = game.join("SiderAddons/livecpk/Kit/common/user_empty");
    fs::create_dir_all(&user_empty).unwrap();
    let blocked = game.join("SiderAddons/livecpk/Kit/common/b/two.dds");
    fs::create_dir_all(blocked.join("keep")).unwrap();
    let (before, files) = (entries(&game), tree(&game));
    assert!(apply(&mut ws).is_err());
    assert!(
        game.join("SiderAddons/livecpk/Kit/common/a/one.dds")
            .is_file()
    );
    assert!(!user_empty.join("four.dds").exists());
    write_files(
        &game,
        &[("SiderAddons/livecpk/Kit/common/c/three.dds.flmm-tmp", "3")],
    );
    assert!(ws.recover(false).is_ok());
    assert!(user_empty.is_dir(), "a folder that was there stays");
    assert_eq!(entries(&game), before);
    assert_eq!(tree(&game), files);
}
