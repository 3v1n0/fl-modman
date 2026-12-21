//! End-to-end runs of the `fl-modman` binary on a copy of the fixture game.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fresh(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let p = e.unwrap().path();
        let to = dst.join(p.file_name().unwrap());
        if p.is_dir() {
            copy_dir(&p, &to)
        } else {
            fs::copy(&p, &to).map(drop).unwrap()
        }
    }
}

/// Runs the binary with `HOME` set to `home`; returns (success, stdout + stderr).
fn fl(home: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_fl-modman"))
        .env("HOME", home)
        .env("USERPROFILE", home) // home_dir() on Windows
        .env_remove("FL_MODMAN")
        .args(args)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    (o.status.success(), out)
}

#[test]
fn init_import_apply_history_settings() {
    let root = fresh("cli-flow");
    let game = root.join("Games/FL27");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fl27-game"),
        &game,
    );
    let docs = root.join("pfx/drive_c/users/steamuser/Documents/SPGAME/Football Life");
    fs::create_dir_all(&docs).unwrap();
    let mut dat = vec![0u8; 612];
    dat[..4].copy_from_slice(b"WECF");
    dat[8..12].copy_from_slice(&0x87eu32.to_le_bytes());
    fs::write(docs.join("settings.dat"), &dat).unwrap();
    let src = root.join("src/Machete Cursors");
    fs::create_dir_all(src.join("Machete/common")).unwrap();
    fs::write(src.join("Machete/common/c.dds"), "c").unwrap();
    let (g, s, w) = (
        game.to_str().unwrap(),
        src.to_str().unwrap(),
        root.join("Games/fl-modman"),
    );
    let ws = w.to_str().unwrap();

    let (ok, out) = fl(
        &root,
        &["init", g, "--prefix", root.join("pfx").to_str().unwrap()],
    );
    assert!(ok && out.contains("base "), "{out}");
    let (ok, out) = fl(&root, &["list"]);
    assert!(!ok && out.contains("--workspace"), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "import", s]);
    assert!(
        ok && out.contains("imported machete-cursors (Livecpk, root Machete)"),
        "{out}"
    );
    let (ok, out) = fl(&root, &["-w", ws, "check"]);
    assert!(
        ok && out.contains("1 mod(s), 1 file(s) hashed, 0 mismatch")
            && out.contains("16 game file(s) checked, 0 mismatch"),
        "{out}"
    );
    let (ok, out) = fl(&root, &["-w", ws, "check", "--full"]);
    assert!(
        ok && out.contains("game file(s) checked, 0 mismatch"),
        "{out}"
    );
    let (ok, out) = fl(&root, &["check", "--help"]);
    assert!(
        ok && out.contains("--full") && out.contains("size and mtime"),
        "{out}"
    );
    let (gone, away) = (game.join("SiderAddons/sider.dll"), root.join("sider.dll"));
    fs::rename(&gone, &away).unwrap();
    // A base file no mod placed: information only, exit 0.
    let (ok, out) = fl(&root, &["-w", ws, "check"]);
    assert!(
        ok && out.contains("SiderAddons/sider.dll: missing")
            && out.contains("not managed by fl-modman"),
        "{out}"
    );
    let (ok, out) = fl(&root, &["-w", ws, "check", "--full"]);
    assert!(
        ok && out.contains("SiderAddons/sider.dll: missing"),
        "{out}"
    );
    fs::rename(&away, &gone).unwrap(); // keeps the mtime: unchanged again
    let (ok, out) = fl(&root, &["-w", ws, "apply"]);
    assert!(
        ok && out.contains("re-run with --yes")
            && !game.join("SiderAddons/livecpk/Machete").exists(),
        "{out}"
    );
    let (ok, out) = fl(&root, &["-w", ws, "apply", "--yes"]);
    assert!(ok && out.contains("applied as generation 1"), "{out}");
    let placed = game.join("SiderAddons/livecpk/Machete/common/c.dds");
    assert!(placed.is_file());
    // A file fl-modman placed, missing: check fails.
    let kept = root.join("c.dds");
    fs::rename(&placed, &kept).unwrap();
    let (ok, out) = fl(&root, &["-w", ws, "check"]);
    assert!(
        !ok && out.contains("livecpk/Machete/common/c.dds: missing") && out.contains("restore"),
        "{out}"
    );
    fs::rename(&kept, &placed).unwrap();
    let (ok, out) = fl(&root, &["-w", ws, "disable", "machete-cursors"]);
    assert!(ok, "{out}");
    let (_, out) = fl(&root, &["-w", ws, "list"]);
    assert_eq!(out, "  0  [ ] machete-cursors\n");
    let (ok, out) = fl(&root, &["-w", ws, "remove", "machete-cursors"]);
    assert!(!ok && out.contains("apply first"), "{out}");
    // An id or --disabled, never both, never neither.
    for args in [
        &["remove", "machete-cursors", "--disabled"][..],
        &["remove"],
    ] {
        let (ok, out) = fl(&root, &[&["-w", ws][..], args].concat());
        assert!(
            !ok && out.replace(".exe", "").contains("Usage: fl-modman remove"),
            "{args:?}: {out}"
        );
    }
    let (ok, out) = fl(&root, &["-w", ws, "remove", "--disabled"]);
    assert!(
        ok && out.contains("kept machete-cursors: still applied"),
        "{out}"
    );
    assert!(fl(&root, &["-w", ws, "apply", "--yes"]).0);
    let (ok, out) = fl(&root, &["-w", ws, "usage"]);
    assert!(
        ok && out.contains("machete-cursors") && out.contains("reclaimable"),
        "{out}"
    );
    assert!(!out.contains("different filesystems"), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "remove", "--disabled"]);
    assert!(
        ok && out.contains("- machete-cursors") && out.contains("--yes"),
        "{out}"
    );
    assert!(
        w.join("mods/machete-cursors").is_dir(),
        "a dry run deletes nothing"
    );
    let (_, out) = fl(&root, &["-w", ws, "history"]);
    assert!(
        out.contains("0001  Complete  apply  [machete-cursors]")
            && out.contains("0002  Complete  apply  []"),
        "{out}"
    );
    let (ok, out) = fl(&root, &["-w", ws, "remove", "--disabled", "--yes"]);
    assert!(
        ok && out.contains("removed [machete-cursors], freed"),
        "{out}"
    );
    assert!(!w.join("mods/machete-cursors").exists());
    assert_eq!(fl(&root, &["-w", ws, "list"]).1, "");

    let (ok, out) = fl(
        &root,
        &["-w", ws, "settings", "set", "fullscreen=on", "vsync=off"],
    );
    assert!(ok && out.contains("backup"), "{out}");
    let (_, out) = fl(&root, &["-w", ws, "settings", "get"]);
    assert!(
        out.contains("fullscreen=on\n") && out.contains("vsync=off\n"),
        "{out}"
    );
    assert!(out.contains("rendering options menu once"), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "settings", "set", "grass=low"]);
    assert!(!ok && out.contains("rendering options menu once"), "{out}");
    fs::create_dir_all(docs.join("2027/save")).unwrap();
    fs::write(docs.join("2027/save/GRAPHICS000000"), [50u8; 19]).unwrap();
    let pairs = ["preset=low", "shadows=high", "hdr=on"];
    let (ok, out) = fl(
        &root,
        &[&["-w", ws, "settings", "set"][..], &pairs].concat(),
    );
    assert!(ok && out.contains("GRAPHICS000000.bak-"), "{out}");
    let (_, out) = fl(&root, &["-w", ws, "settings", "get"]);
    assert!(out.contains("hdr=on\npreset=custom\n"), "{out}");
    assert!(
        out.contains("render_scale=80\n") && out.contains("shadows=high\n"),
        "{out}"
    );

    let (ok, out) = fl(&root, &["doctor"]);
    #[cfg(windows)]
    assert!(ok && out.contains("no launch options"), "{out}");
    #[cfg(not(windows))]
    assert!(ok && out.contains(r#"WINEDLLOVERRIDES="lsteamclient=d;steamclient64=n;steam_api64=n,b;winmm=n,b" %command%"#), "{out}");
    let (ok, out) = fl(&root, &["detect"]);
    let g = g.replace('/', std::path::MAIN_SEPARATOR_STR); // detection prints OS separators
    assert!(ok && out.contains(&format!("game   {g}")), "{out}");
}

#[cfg(not(windows))]
#[test]
fn detect_with_a_wine_prefix_hints_init_with_it() {
    let root = fresh("cli-detect-prefix");
    let docs = "Games/pfx/drive_c/users/steamuser/Documents/SPGAME/Football Life";
    fs::create_dir_all(root.join(docs)).unwrap();
    let (ok, out) = fl(&root, &["detect"]);
    assert!(
        ok && out.contains("prefix ")
            && out.ends_with("pick one: fl-modman init <game-dir> --prefix <prefix>\n"),
        "{out}"
    );
}

#[test]
fn detect_without_a_prefix_hints_init_without_one() {
    let root = fresh("cli-detect-no-prefix");
    let (ok, out) = fl(&root, &["detect"]);
    assert!(
        ok && out.ends_with("pick one: fl-modman init <game-dir>\n"),
        "{out}"
    );
}

#[test]
fn import_with_a_catalog_manifest_and_a_misplaced_team() {
    let root = fresh("cli-manifest");
    let game = root.join("Games/FL27");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fl27-game"),
        &game,
    );
    let src = root.join("src/Boot Root");
    fs::create_dir_all(src.join("boot-root/common")).unwrap();
    fs::write(src.join("boot-root/common/b.dds"), "b").unwrap();
    let manifest = root.join("mod.toml");
    let toml = "name = \"Boot root\"\ncpk_root = ['.\\livecpk\\boot-root']\n\n[[put]]\n\
                from = \"boot-root/\"\nto = \"@livecpk/boot-root/\"\n";
    fs::write(&manifest, toml).unwrap();
    let (g, s, m) = (
        game.to_str().unwrap(),
        src.to_str().unwrap(),
        manifest.to_str(),
    );
    let ws = root.join("Games/fl-modman");
    let ws = ws.to_str().unwrap();
    assert!(fl(&root, &["init", g]).0);

    let (ok, out) = fl(&root, &["-w", ws, "import", s, "--team", "108"]);
    assert!(!ok && out.contains("--team is for stadiums"), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "import", s, "--manifest", m.unwrap()]);
    assert!(
        ok && out.contains("imported boot-root (Livecpk, root boot-root)"),
        "{out}"
    );
    let dir = root.join("Games/fl-modman/mods/boot-root");
    assert_eq!(fs::read_to_string(dir.join("mod.toml")).unwrap(), toml);

    // A stadium's inferred slot is shown.
    let tama = root.join("src/Tama");
    fs::create_dir_all(tama.join("Tama/Asset/model/bg/st009/a")).unwrap();
    fs::write(tama.join("Tama/stadium.fpk"), "s").unwrap();
    fs::write(tama.join("Tama/Asset/model/bg/st009/a/a.fmdl"), "a").unwrap();
    let (ok, out) = fl(
        &root,
        &["-w", ws, "import", tama.to_str().unwrap(), "--team", "103"],
    );
    assert!(
        ok && out.contains("map_teams: 103, 009, Tama, Tama"),
        "{out}"
    );
}

#[test]
fn import_a_manifest_that_hides_a_stock_file_and_apply_it() {
    let root = fresh("cli-hide");
    let game = root.join("Games/FL27");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fl27-game"),
        &game,
    );
    fs::write(game.join("Data/dt18_all.cpk"), "stock dt18").unwrap();
    let src = root.join("src/Ignite");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("dt13_all.cpk"), "mod dt13").unwrap();
    let manifest = root.join("mod.toml");
    let toml = "hide = [\"@game/Data/dt18_all.cpk\"]\n\n[[put]]\n\
                from = \"game/dt13_all.cpk\"\nto = \"@data/\"\n";
    fs::write(&manifest, toml).unwrap();
    let (g, s, m) = (
        game.to_str().unwrap(),
        src.to_str().unwrap(),
        manifest.to_str().unwrap(),
    );
    let ws = root.join("Games/fl-modman");
    let ws = ws.to_str().unwrap();
    assert!(fl(&root, &["init", g]).0);

    let import = ["-w", ws, "import", s, "--type", "loose", "--manifest", m];
    let (ok, out) = fl(&root, &import);
    assert!(ok && out.contains("  - hide Data/dt18_all.cpk"), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "apply"]);
    assert!(
        ok && out.contains("  - hide Data/dt18_all.cpk  ignite"),
        "{out}"
    );
    let (ok, out) = fl(&root, &["-w", ws, "apply", "--yes"]);
    assert!(ok && !game.join("Data/dt18_all.cpk").exists(), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "check"]);
    assert!(ok && out.contains("0 mismatch"), "{out}");
    assert!(fl(&root, &["-w", ws, "disable", "ignite"]).0);
    let (ok, out) = fl(&root, &["-w", ws, "apply", "--yes"]);
    let back = fs::read(game.join("Data/dt18_all.cpk")).unwrap();
    assert!(ok && back == b"stock dt18", "{out}");
}

#[test]
fn a_stock_file_deleted_by_hand_before_its_hide_is_drift_and_disable_still_works() {
    let root = fresh("cli-hide-missing");
    let game = root.join("Games/FL27");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fl27-game"),
        &game,
    );
    fs::write(game.join("Data/dt18_all.cpk"), "stock dt18").unwrap();
    let src = root.join("src/Ignite");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("dt13_all.cpk"), "mod dt13").unwrap();
    let manifest = root.join("mod.toml");
    let toml = "hide = [\"@data/dt18_all.cpk\"]\n\n[[put]]\n\
                from = \"game/dt13_all.cpk\"\nto = \"@data/\"\n";
    fs::write(&manifest, toml).unwrap();
    let (g, s, m) = (
        game.to_str().unwrap(),
        src.to_str().unwrap(),
        manifest.to_str().unwrap(),
    );
    let ws = root.join("Games/fl-modman");
    let ws = ws.to_str().unwrap();
    assert!(fl(&root, &["init", g]).0);
    fs::remove_file(game.join("Data/dt18_all.cpk")).unwrap();
    let import = ["-w", ws, "import", s, "--type", "loose", "--manifest", m];
    assert!(fl(&root, &import).0);

    let (ok, out) = fl(&root, &["-w", ws, "apply", "--yes"]);
    assert!(
        !ok && out.contains("changed outside fl-modman") && out.contains("Data/dt18_all.cpk"),
        "{out}"
    );
    assert!(!game.join("Data/dt13_all.cpk").exists(), "nothing written");
    let (ok, out) = fl(&root, &["-w", ws, "accept-drift"]);
    assert!(ok && out.contains("1 file(s) taken into the base"), "{out}");
    let (ok, out) = fl(&root, &["-w", ws, "apply", "--yes"]);
    assert!(ok && game.join("Data/dt13_all.cpk").exists(), "{out}");
    assert!(fl(&root, &["-w", ws, "disable", "ignite"]).0);
    let (ok, out) = fl(&root, &["-w", ws, "apply", "--yes"]);
    assert!(ok, "{out}");
    assert!(!game.join("Data/dt18_all.cpk").exists());
    assert!(!game.join("Data/dt13_all.cpk").exists());
}
