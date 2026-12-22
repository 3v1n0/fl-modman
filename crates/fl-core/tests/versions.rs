//! Mod versions: recognition by SHA-256 and `update`, on archives and a catalog built here.

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use common::*;
use fl_core::catalog::Catalog;
use fl_core::import::{Options, import};
use fl_core::{Error, Result, sha256_file};

const V1: [(&str, &str); 3] = [
    ("Focus_v1/SiderAddons/modules/Focus.lua", "lua one"),
    ("Focus_v1/SiderAddons/modules/Focus.ini", "ini one"),
    ("Focus_v1/README.md", "read me"),
];
const V2: [(&str, &str); 4] = [
    ("Focus_v2/SiderAddons/modules/Focus.lua", "lua two"),
    ("Focus_v2/SiderAddons/modules/Focus.ini", "ini two"),
    ("Focus_v2/SiderAddons/content/focus/focus.dll", "dll two"),
    ("Focus_v2/README.md", "read me"),
];
const MOD_1: &str = "name = \"Focus\"\nlua_module = [\"Focus.lua\"]\n\n\
                     [[put]]\nfrom = \"game/modules/\"\nto = \"@modules/\"\n";
const MOD_2: &str = "[[put]]\nfrom = \"game/content/focus/\"\nto = \"@sider/content/focus/\"\n";
const LUA: &str = "SiderAddons/modules/Focus.lua";
const DLL: &str = "SiderAddons/content/focus/focus.dll";

fn zip(path: &Path, files: &[(&str, &str)]) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, body) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    path.into()
}

fn release(version: &str, archive: &Path, manifest: &str) -> String {
    let (name, sha) = (archive.file_name().unwrap(), sha256_file(archive).unwrap());
    let stem = archive.file_stem().unwrap().to_str().unwrap();
    format!(
        "[[release]]\nversion = \"{version}\"\narchive = {name:?}\nsha256 = \"{sha}\"\n\
         root = [\"{stem}/SiderAddons\"]\ntype = \"loose\"\nmanifest = \"{manifest}\"\n\n"
    )
}

/// Two archives of one mod with different layouts, and the loader of a catalog that knows both.
fn focus(name: &str) -> (PathBuf, PathBuf, impl Fn() -> Result<Catalog>) {
    let src = fresh(name);
    let (v1, v2) = (
        zip(&src.join("Focus_v1.zip"), &V1),
        zip(&src.join("Focus_v2.zip"), &V2),
    );
    let releases = release("1.0", &v1, "mod-1.toml") + &release("2.0", &v2, "mod.toml");
    write_files(
        &src.join("catalog/focus"),
        &[
            ("releases.toml", releases.as_str()),
            ("mod-1.toml", MOD_1),
            ("mod.toml", &format!("{MOD_1}\n{MOD_2}")),
        ],
    );
    (v1, v2, move || Catalog::load(&src.join("catalog")))
}

fn known(catalog: &dyn Fn() -> Result<Catalog>) -> Options<'_> {
    Options {
        catalog: Some(catalog),
        ..Default::default()
    }
}

#[test]
fn a_known_archive_takes_manifest_root_and_type_from_the_catalog() {
    let (_, mut ws) = lab("ver-known");
    let (_, v2, catalog) = focus("ver-known-src");
    let m = import(&mut ws, &v2, known(&catalog)).unwrap();
    let r = m.release.as_ref().unwrap();
    assert_eq!(
        (r.name.as_str(), r.version.as_str(), r.folder.as_str()),
        ("Focus", "2.0", "focus")
    );
    assert_eq!(
        (m.id.as_str(), m.kind.describe(), m.root.as_str()),
        ("focus-v2", "Loose", "Focus_v2/SiderAddons")
    );
    assert_eq!(m.files, [DLL, "SiderAddons/modules/Focus.ini", LUA]);
    let manifest = ws.manifest("focus-v2").unwrap();
    assert_eq!(manifest.version.as_deref(), Some("2.0"));
    assert_eq!(manifest.lua_module, ["Focus.lua"]);
    assert_eq!(ws.enabled(), ["focus-v2"]);
}

#[test]
fn an_unknown_archive_imports_as_without_a_catalog() {
    let (_, _, catalog) = focus("ver-unknown-src");
    let other = zip(
        &fresh("ver-unknown-zip").join("Cams v2.zip"),
        &[("Cams/modules/Cam.lua", "x"), ("Cams/modules/Cam.ini", "y")],
    );
    let mut seen = Vec::new();
    for (lab_name, opt) in [
        ("ver-unknown-a", known(&catalog)),
        ("ver-unknown-b", Options::default()),
    ] {
        let (_, mut ws) = lab(lab_name);
        let m = import(&mut ws, &other, opt).unwrap();
        assert!(m.release.is_none());
        let toml = fs::read_to_string(ws.dir.join("mods/cams-v2/mod.toml")).unwrap();
        seen.push((m.kind.describe(), m.root, m.files, toml, ws.state.mods));
    }
    assert_eq!(seen[0], seen[1]);
    assert_eq!((seen[0].0, seen[0].1.as_str()), ("Lua", "Cams/modules"));
}

const GUESSED: &str = "fl-modman does not know this file: it guessed how to install it, so it may \
                       or may not work";

#[test]
fn an_unknown_archive_gets_a_note_with_its_version_tied_files_and_a_known_one_gets_none() {
    let (v1, _, catalog) = focus("ver-guessed-src");
    let cup = zip(
        &fresh("ver-guessed-zip").join("Cup.zip"),
        &[
            ("Cup/modules/cup.lua", "\x1bLJ\x02compiled"),
            ("Cup/modules/cup_data.lua", "-- plain text"),
            ("Cup/modules/cup.dll", "MZ"),
            ("Cup/modules/cup.luac", "\x1bLua"),
            ("Cup/modules/hook.ASI", "MZ"),
            ("Cup/modules/a\u{202e}b.exe", "MZ"),
            ("Cup/modules/short.lua", "\x1b"),
        ],
    );
    let tied = "often made for one game version; it can fail on another";
    let (_, mut ws) = lab("ver-guessed");
    let m = import(&mut ws, &cup, known(&catalog)).unwrap();
    assert_eq!(
        m.notice(),
        [
            GUESSED.to_string(),
            format!("SiderAddons/modules/ab.exe: a program file, {tied}"),
            format!("SiderAddons/modules/cup.dll: a program file, {tied}"),
            format!("SiderAddons/modules/cup.lua: a compiled Lua file, {tied}"),
            format!("SiderAddons/modules/cup.luac: a compiled Lua file, {tied}"),
            format!("SiderAddons/modules/hook.ASI: a program file, {tied}"),
        ]
    );
    assert!(
        m.files.contains(&"SiderAddons/modules/ab.exe".to_string()),
        "{:?}",
        m.files
    );
    let m = import(&mut ws, &v1, known(&catalog)).unwrap();
    assert!(m.notice().is_empty(), "{:?}", m.notice());
}

// On Windows, zip 9.2.2 panicked when byte 3 of a name fell inside a letter.
#[test]
fn a_zip_with_an_accented_letter_at_the_third_byte_imports() {
    let files = [
        ("Niño Pack/modules/niño.lua", "-- text"),
        ("Niño Pack/modules/grêmio.bin", "x"),
    ];
    let pack = zip(&fresh("ver-accent-zip").join("Niño Pack.zip"), &files);
    let (_, mut ws) = lab("ver-accent");
    let m = import(&mut ws, &pack, Options::default()).unwrap();
    assert_eq!(
        m.files,
        [
            "SiderAddons/modules/grêmio.bin",
            "SiderAddons/modules/niño.lua"
        ]
    );
}

// Windows refuses such a name at extraction, so there is nothing to print there.
#[cfg(unix)]
#[test]
fn control_characters_in_a_file_name_never_reach_the_import_lines() {
    let esc = zip(
        &fresh("ver-esc-zip").join("Esc.zip"),
        &[
            ("Esc/modules/a\x1b[2K\nb.dll", "MZ"),
            ("Esc/modules/esc.lua", "-- text"),
        ],
    );
    let (_, mut ws) = lab("ver-esc");
    let m = import(&mut ws, &esc, Options::default()).unwrap();
    let lines = [m.notice(), m.files.clone()].concat().join("|");
    assert!(lines.contains("SiderAddons/modules/a[2Kb.dll"), "{lines:?}");
    assert!(!lines.contains(char::is_control), "{lines:?}");
}

#[test]
fn parts_of_a_mod_under_three_wrapper_folders_are_all_offered_as_roots() {
    let deep = zip(
        &fresh("ver-deep-zip").join("Deep.zip"),
        &[
            ("Pack/V1/Game/README.txt", "read me"),
            ("Pack/V1/Game/modules/deep.lua", "-- text"),
            ("Pack/V1/Game/livecpk/deep cup/common/a.bin", "x"),
        ],
    );
    let (_, mut ws) = lab("ver-deep");
    let Err(fl_core::Error::AmbiguousRoot(roots)) = import(&mut ws, &deep, Options::default())
    else {
        panic!("expected the two parts as candidates");
    };
    let roots: Vec<_> = roots.iter().map(|(r, k)| format!("{r} {k:?}")).collect();
    assert_eq!(
        roots,
        [
            "Pack/V1/Game/livecpk/deep cup Livecpk",
            "Pack/V1/Game/modules Lua"
        ]
    );
}

#[test]
fn a_deep_folder_of_pictures_is_no_second_root() {
    let files = [
        ("P/modules/a.lua", "-- text"),
        ("P/Shots/2027/Night/More/stadium-1.gif", "gif"),
    ];
    let pack = zip(&fresh("ver-shots-zip").join("Shots.zip"), &files);
    let (_, mut ws) = lab("ver-shots");
    let m = import(&mut ws, &pack, Options::default()).unwrap();
    assert_eq!((m.root.as_str(), m.files.len()), ("P/modules", 1));
}

#[test]
fn a_given_type_keeps_the_wrapper_folder_as_root_despite_a_deep_program_file() {
    let files = [
        ("P/Q/R/shots/1.png", "png"),
        ("P/Q/R/Data/tools/v/h.dll", "MZ"),
    ];
    let pack = zip(&fresh("ver-typed-zip").join("Typed.zip"), &files);
    let (_, mut ws) = lab("ver-typed");
    let typed = Options {
        kind: Some("livecpk".parse().unwrap()),
        ..Options::default()
    };
    let m = import(&mut ws, &pack, typed).unwrap();
    assert_eq!((m.root.as_str(), m.files.len()), ("P/Q/R", 2));
}

#[cfg(unix)]
#[test]
fn control_characters_in_a_folder_name_never_reach_a_refusal() {
    let files = [("P/a\u{1b}[2K/x.lua", "-- text"), ("P/b/y.dll", "MZ")];
    let pack = zip(&fresh("ver-esc-root-zip").join("Esc.zip"), &files);
    let (_, mut ws) = lab("ver-esc-root");
    let Err(e) = import(&mut ws, &pack, Options::default()) else {
        panic!("expected two candidate roots");
    };
    assert!(matches!(e, fl_core::Error::AmbiguousRoot(_)), "{e}");
    assert!(!e.to_string().contains(char::is_control), "{e:?}");
}

#[test]
fn a_given_manifest_gets_no_note_and_a_long_list_of_tied_files_is_cut() {
    let names: Vec<String> = (0..12)
        .map(|i| format!("Many/modules/m{i:02}.dll"))
        .collect();
    let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "MZ")).collect();
    files.push(("Many/modules/many.lua", "-- text"));
    let many = zip(&fresh("ver-many-zip").join("Many.zip"), &files);
    let (_, mut ws) = lab("ver-many");
    let notice = import(&mut ws, &many, Options::default()).unwrap().notice();
    assert_eq!(notice.len(), 10, "{notice:?}");
    assert_eq!(
        (notice[0].as_str(), notice[9].as_str()),
        (GUESSED, "4 more")
    );

    let toml = fresh("ver-many-toml").join("mod.toml");
    fs::write(
        &toml,
        "lua_module = [\"many.lua\"]\n\n[[put]]\nfrom = \"modules/\"\nto = \"@modules/\"\n",
    )
    .unwrap();
    let (_, mut ws) = lab("ver-many-given");
    let given = Options {
        manifest: Some(&toml),
        ..Default::default()
    };
    let m = import(&mut ws, &many, given).unwrap();
    assert!(m.notice().is_empty(), "{:?}", m.notice());
}

#[test]
fn explicit_root_type_or_manifest_win_over_the_catalog() {
    let (v1, v2, catalog) = focus("ver-explicit-src");
    let given = v2.with_file_name("given.toml");
    fs::write(&given, MOD_1.replace("Focus\"", "Mine\"")).unwrap();
    let (_, mut ws) = lab("ver-explicit");
    // --root: detection and a generated manifest, as before the catalog existed.
    let opt = Options {
        roots: &["Focus_v2/SiderAddons/modules"],
        ..known(&catalog)
    };
    let m = import(&mut ws, &v2, opt).unwrap();
    assert!(m.release.is_none());
    assert_eq!(m.kind.describe(), "Lua");
    assert_eq!(m.files, ["SiderAddons/modules/Focus.ini", LUA]);
    assert_eq!(ws.manifest("focus-v2").unwrap().version, None);
    // --type: the catalog's root and manifest are not used either.
    let opt = Options {
        kind: Some("lua".parse().unwrap()),
        ..known(&catalog)
    };
    let m = import(&mut ws, &v1, opt).unwrap();
    assert!(m.release.is_none() && m.kind.describe() == "Lua");
    assert_eq!(ws.manifest("focus-v1").unwrap().version, None);
    // --manifest: that file, byte for byte. A copy under another name has the same SHA-256.
    let copy = v2.with_file_name("Copy.zip");
    fs::copy(&v2, &copy).unwrap();
    let opt = Options {
        manifest: Some(&given),
        roots: &["Focus_v2/SiderAddons"],
        kind: Some("loose".parse().unwrap()),
        ..known(&catalog)
    };
    let m = import(&mut ws, &copy, opt).unwrap();
    assert!(m.release.is_none());
    assert_eq!(
        fs::read_to_string(ws.dir.join("mods/copy/mod.toml")).unwrap(),
        fs::read_to_string(&given).unwrap()
    );
    assert_eq!(ws.enabled(), ["focus-v2", "focus-v1", "copy"]);
}

#[test]
fn two_releases_with_different_layouts_each_get_their_manifest() {
    let (v1, v2, catalog) = focus("ver-layouts-src");
    let (_, mut ws) = lab("ver-layouts");
    let m = import(&mut ws, &v1, known(&catalog)).unwrap();
    assert_eq!(m.release.as_ref().unwrap().manifest_file, "mod-1.toml");
    assert_eq!(m.files, ["SiderAddons/modules/Focus.ini", LUA]);
    let one = ws.manifest("focus-v1").unwrap();
    assert_eq!((one.version.as_deref(), one.put.len()), (Some("1.0"), 1));

    // The newer release while the older one is on: refused, saying which is which.
    let err = import(&mut ws, &v2, known(&catalog)).err().unwrap();
    assert_eq!(
        err.to_string(),
        "You have Focus 1.0 (focus-v1). This file is Focus 2.0. To replace it, switch focus-v1 \
         off and add this file again."
    );
    let Error::OtherVersion { have, new, id, .. } = err else {
        panic!("{err}")
    };
    assert_eq!(
        (have, new, id),
        ("1.0".into(), "2.0".into(), "focus-v1".into())
    );
    assert_eq!(ws.state.mods, ["focus-v1"]);
    assert!(!ws.dir.join("mods/focus-v2").exists());

    // With the older one switched off it is added like any mod, with its own manifest.
    ws.state.disabled.insert("focus-v1".into());
    let m = import(&mut ws, &v2, known(&catalog)).unwrap();
    assert_eq!(m.release.as_ref().unwrap().manifest_file, "mod.toml");
    assert!(m.files.contains(&DLL.to_string()));
    let two = ws.manifest("focus-v2").unwrap();
    assert_eq!((two.version.as_deref(), two.put.len()), (Some("2.0"), 2));
    assert_eq!(ws.state.mods, ["focus-v1", "focus-v2"]);
    assert_eq!(ws.enabled(), ["focus-v2"]);
}

#[test]
fn update_takes_the_old_mods_place_and_rollback_still_reaches_the_old_version() {
    let (v1, v2, catalog) = focus("ver-update-src");
    let (game, mut ws) = lab("ver-update");
    let (faces, commentary) = sources(&fresh("ver-update-mods"));
    import(&mut ws, &faces, Options::default()).unwrap();
    import(&mut ws, &v1, known(&catalog)).unwrap();
    import(&mut ws, &commentary, Options::default()).unwrap();
    ws.apply(&ws.enabled(), "apply", true, true).unwrap();
    let with_v1 = tree(&game);
    assert_eq!(with_v1[LUA], b"lua one");

    let unknown = Options {
        update: Some("nope"),
        ..known(&catalog)
    };
    let err = import(&mut ws, &v2, unknown).err().unwrap().to_string();
    assert!(err.contains("unknown mod \"nope\""), "{err}");
    assert_eq!(ws.state.mods, ["faces", "focus-v1", "commentary"]);

    let update = Options {
        update: Some("focus-v1"),
        ..known(&catalog)
    };
    let m = import(&mut ws, &v2, update).unwrap();
    assert_eq!(m.release.as_ref().unwrap().version, "2.0");
    assert!(m.conflicts.is_empty(), "the old version is off: no overlap");
    assert_eq!(
        ws.state.mods,
        ["faces", "focus-v2", "focus-v1", "commentary"]
    );
    assert_eq!(ws.enabled(), ["faces", "focus-v2", "commentary"]);
    // The old payload is whole: a generation made with it can be applied again.
    let old = tree(&ws.dir.join("mods/focus-v1"));
    assert_eq!(old["game/modules/Focus.lua"], b"lua one");
    assert_eq!(
        ws.manifest("focus-v1").unwrap().version.as_deref(),
        Some("1.0")
    );
    assert!(ws.check_mods().unwrap().1.is_empty());

    ws.apply(&ws.enabled(), "apply", true, true).unwrap();
    let with_v2 = tree(&game);
    assert_eq!(
        (&with_v2[LUA][..], &with_v2[DLL][..]),
        (&b"lua two"[..], &b"dll two"[..])
    );
    let ini = String::from_utf8_lossy(&with_v2[SIDER_INI]).into_owned();
    assert_eq!(ini.matches("Focus.lua").count(), 1, "{ini}");

    ws.rollback(1, true).unwrap();
    assert_eq!(tree(&game), with_v1, "generation 1, byte for byte");
    assert_eq!(ws.enabled(), ["faces", "focus-v1", "commentary"]);
    assert!(ws.state.disabled.contains("focus-v2"));
}

#[test]
fn update_keeps_a_disabled_state_and_survives_a_reused_archive_name() {
    let (v1, v2, catalog) = focus("ver-update-off-src");
    let (_, mut ws) = lab("ver-update-off");
    let (faces, _) = sources(&fresh("ver-update-off-mods"));
    import(&mut ws, &v1, known(&catalog)).unwrap();
    import(&mut ws, &faces, Options::default()).unwrap();
    ws.state.disabled.insert("focus-v1".into());
    // The author kept the file name: the new version cannot take the old one's id.
    let same_name = v2.with_file_name("renamed").join("Focus_v1.zip");
    fs::create_dir_all(same_name.parent().unwrap()).unwrap();
    fs::copy(&v2, &same_name).unwrap();
    let update = Options {
        update: Some("focus-v1"),
        ..known(&catalog)
    };
    let m = import(&mut ws, &same_name, update).unwrap();
    assert_eq!(m.id, "focus-v1-2");
    assert_eq!(
        ws.manifest("focus-v1-2").unwrap().version.as_deref(),
        Some("2.0")
    );
    assert_eq!(ws.state.mods, ["focus-v1-2", "focus-v1", "faces"]);
    assert_eq!(
        ws.enabled(),
        ["faces"],
        "the old one was off: so is the new"
    );
    // Without `update` a taken id is still refused, as before.
    let err = import(&mut ws, &same_name, Options::default())
        .err()
        .unwrap();
    assert!(err.to_string().contains("already exists"), "{err}");
}

#[test]
fn a_bad_release_entry_is_refused_when_the_catalog_loads() {
    let (v1, _, _) = focus("ver-bad-src");
    let good = release("1.0", &v1, "mod.toml");
    let sha = sha256_file(&v1).unwrap();
    let cases = [
        (
            good.replace(&sha, &sha.to_uppercase()),
            "not 64 lowercase hex",
        ),
        (good.replace(&sha, "abc"), "not 64 lowercase hex"),
        (
            good.clone() + &good.replace("1.0", "1.1"),
            "sha256 also in catalog/bad 1.0",
        ),
        (
            good.replace("mod.toml", "mod-9.toml"),
            "no manifest file mod-9.toml",
        ),
        (good.replace("loose", "magic"), "unknown type"),
        (
            good.replace("root = [", "root = [\"..\", "),
            "type takes a single root",
        ),
        (good.replace("archive", "url"), "unknown field `url`"),
        (
            good.replace("\"1.0\"", "\"1.0\\u001b[2K\""),
            "version \"1.0\\u{1b}[2K\" has a control character",
        ),
        (
            good.replace("Focus_v1.zip", "Focus\\nv1.zip"),
            "archive \"Focus\\nv1.zip\" has a control character",
        ),
    ];
    for (releases, why) in cases {
        let dir = fresh("ver-bad-catalog");
        write_files(
            &dir.join("bad"),
            &[("releases.toml", releases.as_str()), ("mod.toml", MOD_1)],
        );
        let err = Catalog::load(&dir).expect_err(why).to_string();
        assert!(
            err.contains(why) && err.contains("catalog/bad/releases.toml"),
            "{err}"
        );
    }
    // Two catalog mods with one name: an update could not tell them apart.
    let dir = fresh("ver-bad-catalog");
    for (id, releases) in [("a", &good), ("b", &good.replace(&sha, &"0".repeat(64)))] {
        write_files(
            &dir.join(id),
            &[("releases.toml", releases.as_str()), ("mod.toml", MOD_1)],
        );
    }
    let err = Catalog::load(&dir).err().unwrap().to_string();
    assert!(err.contains("catalog/a is also named \"Focus\""), "{err}");
    // A name is shown too; and a file name in another letter case is not skipped in silence.
    let dir = fresh("ver-bad-catalog");
    let bell = MOD_1.replace("Focus\"", "Fo\\u0007cus\"");
    write_files(
        &dir.join("bad"),
        &[("releases.toml", good.as_str()), ("mod.toml", &bell)],
    );
    let err = Catalog::load(&dir).err().unwrap().to_string();
    assert!(err.contains("has a control character"), "{err}");
    let dir = fresh("ver-bad-catalog");
    write_files(
        &dir.join("bad"),
        &[("Releases.toml", good.as_str()), ("mod.toml", MOD_1)],
    );
    let err = Catalog::load(&dir).err().unwrap().to_string();
    assert!(err.contains("the file name must be lowercase"), "{err}");
    let err = Catalog::load(&dir.join("missing")).err().unwrap();
    assert!(err.to_string().contains("missing"), "{err}");
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_in_the_catalog_is_refused() {
    use std::os::unix::fs::symlink;
    let (v1, _, _) = focus("ver-link-src");
    let good = release("1.0", &v1, "mod.toml");
    let secret = fresh("ver-link-secret").join("secret.toml");
    fs::write(&secret, "name = \"not for the binary\"\n").unwrap();
    // A linked file beside the releases, and a linked folder.
    let dir = fresh("ver-link-file");
    write_files(
        &dir.join("bad"),
        &[("releases.toml", good.as_str()), ("mod.toml", MOD_1)],
    );
    symlink(&secret, dir.join("bad/extra.toml")).unwrap();
    let other = fresh("ver-link-folder");
    symlink(dir.join("bad"), other.join("linked")).unwrap();
    for catalog in [dir, other] {
        let err = Catalog::load(&catalog).err().unwrap().to_string();
        assert!(err.contains("the catalog takes no symbolic links"), "{err}");
    }
}

#[test]
fn the_same_archive_twice_is_already_installed_and_changes_nothing() {
    let (v1, _, catalog) = focus("ver-twice-src");
    let (_, mut ws) = lab("ver-twice");
    import(&mut ws, &v1, known(&catalog)).unwrap();
    // Under another file name it is still the same release.
    let copy = v1.with_file_name("Again.zip");
    fs::copy(&v1, &copy).unwrap();
    let state = fs::read_to_string(ws.dir.join("state.toml")).unwrap();
    for src in [&v1, &copy] {
        let err = import(&mut ws, src, known(&catalog)).err().unwrap();
        assert_eq!(
            err.to_string(),
            "Focus 1.0 is already installed (focus-v1). Nothing to do."
        );
        assert!(matches!(err, Error::AlreadyInstalled { on: true, .. }));
    }
    ws.state.disabled.insert("focus-v1".into());
    let err = import(&mut ws, &copy, known(&catalog)).err().unwrap();
    assert_eq!(
        err.to_string(),
        "Focus 1.0 is already in your list, switched off (focus-v1). Switch it on instead of \
         importing it again."
    );
    ws.state.disabled.clear();
    assert_eq!(ws.state.mods, ["focus-v1"]);
    assert!(!ws.dir.join("mods/again").exists());
    assert_eq!(
        fs::read_to_string(ws.dir.join("state.toml")).unwrap(),
        state
    );
}

/// A third version the catalog does not list: the old files and one more.
fn unknown_version(dir: &Path) -> PathBuf {
    let files = [
        ("Focus_v3/SiderAddons/modules/Focus.lua", "lua three"),
        ("Focus_v3/SiderAddons/modules/Focus.ini", "ini three"),
        ("Focus_v3/SiderAddons/modules/FocusHud.lua", "hud three"),
    ];
    zip(&dir.join("Focus_v3.zip"), &files)
}

#[test]
fn an_unknown_archive_with_the_files_of_a_known_mod_is_not_added_beside_it() {
    let (v1, _, catalog) = focus("ver-alike-src");
    let (_, mut ws) = lab("ver-alike");
    let (faces, _) = sources(&fresh("ver-alike-mods"));
    import(&mut ws, &v1, known(&catalog)).unwrap();
    let v3 = unknown_version(&fresh("ver-alike-zip"));
    let explicit = Options {
        roots: &["Focus_v3/SiderAddons/modules"],
        ..known(&catalog)
    };
    for opt in [known(&catalog), explicit] {
        let err = import(&mut ws, &v3, opt).err().unwrap();
        assert_eq!(
            err.to_string(),
            "This may be a newer Focus that fl-modman does not know yet: it has the same name or \
             files as Focus 1.0 (focus-v1), which you have. To replace it, switch focus-v1 off and add \
             this file again."
        );
        assert!(matches!(err, Error::MaybeNewer { .. }));
        assert_eq!(ws.state.mods, ["focus-v1"]);
        assert!(!ws.dir.join("mods/focus-v3").exists());
    }
    // A mod with other files is added as always.
    import(&mut ws, &faces, known(&catalog)).unwrap();
    // `update` is the answer the message gives.
    let update = Options {
        update: Some("focus-v1"),
        ..known(&catalog)
    };
    let m = import(&mut ws, &v3, update).unwrap();
    assert!(m.release.is_none());
    assert_eq!(ws.enabled(), ["focus-v3", "faces"]);
    // With the known mod off, nothing looks alike.
    let again = v3.with_file_name("Focus_v4.zip");
    fs::copy(&v3, &again).unwrap();
    ws.state.disabled.insert("focus-v3".into());
    import(&mut ws, &again, known(&catalog)).unwrap();
    assert_eq!(ws.enabled(), ["faces", "focus-v4"]);
}

#[test]
fn update_refuses_another_catalog_mod_and_says_a_downgrade_plainly() {
    let (v1, v2, _) = focus("ver-cross-src");
    let dir = v1.parent().unwrap().to_path_buf();
    let cams = [("Cams/modules/Cam.lua", "x"), ("Cams/modules/Cam.ini", "y")];
    let cams = zip(&dir.join("Cams.zip"), &cams);
    let sha = sha256_file(&cams).unwrap();
    let entry =
        format!("[[release]]\nversion = \"5\"\narchive = \"Cams.zip\"\nsha256 = \"{sha}\"\n");
    let manifest = "name = \"Cams\"\nlua_module = [\"Cam.lua\"]\n\n\
                    [[put]]\nfrom = \"modules/\"\nto = \"@modules/\"\n";
    write_files(
        &dir.join("catalog/cams"),
        &[("releases.toml", entry.as_str()), ("mod.toml", manifest)],
    );
    let catalog = move || Catalog::load(&dir.join("catalog"));
    let (_, mut ws) = lab("ver-cross");
    import(&mut ws, &v2, known(&catalog)).unwrap();
    let onto = |id| Options {
        update: Some(id),
        ..known(&catalog)
    };
    let err = import(&mut ws, &cams, onto("focus-v2")).err().unwrap();
    assert_eq!(
        err.to_string(),
        "focus-v2 is Focus, and this file is Cams 5: --update replaces a mod with another \
         version of the same mod"
    );
    assert_eq!(ws.state.mods, ["focus-v2"]);
    // An older release may replace a newer one: the versions are there for the caller to say.
    let m = import(&mut ws, &v1, onto("focus-v2")).unwrap();
    assert_eq!(m.release.unwrap().version, "1.0");
    assert_eq!(ws.manifest("focus-v2").unwrap().version.unwrap(), "2.0");
    assert_eq!(ws.enabled(), ["focus-v1"]);
    // With a type given the catalog is not asked, and the update still takes the place.
    let typed = Options {
        kind: Some("lua".parse().unwrap()),
        ..onto("focus-v1")
    };
    let m = import(&mut ws, &cams, typed).unwrap();
    assert!(m.release.is_none() && m.kind.describe() == "Lua");
    assert_eq!(ws.state.mods, ["cams", "focus-v1", "focus-v2"]);
    assert_eq!(ws.enabled(), ["cams"]);
}

#[test]
fn the_catalog_is_loaded_only_when_the_import_can_use_it() {
    let (v1, v2, catalog) = focus("ver-lazy-src");
    let loads = std::cell::Cell::new(0);
    let counted = || {
        loads.set(loads.get() + 1);
        catalog()
    };
    let (_, mut ws) = lab("ver-lazy");
    let (faces, commentary) = sources(&fresh("ver-lazy-mods"));
    // A folder, and an archive with its type given: nothing to look up.
    import(&mut ws, &faces, known(&counted)).unwrap();
    let typed = Options {
        kind: Some("livecpk".parse().unwrap()),
        ..known(&counted)
    };
    import(&mut ws, &commentary, typed).unwrap();
    let rooted = Options {
        roots: &["Focus_v2/SiderAddons/modules"],
        ..known(&counted)
    };
    import(&mut ws, &v2, rooted).unwrap();
    assert_eq!(loads.get(), 0);
    ws.state.disabled.insert("focus-v2".into());
    import(&mut ws, &v1, known(&counted)).unwrap();
    assert_eq!(loads.get(), 1, "once per import");
    // A loader that fails is the import's error, not a panic.
    let broken = || Err(fl_core::error::input("catalog/x/releases.toml: broken"));
    let copy = v1.with_file_name("Copy.zip");
    fs::copy(&v1, &copy).unwrap();
    let err = import(&mut ws, &copy, known(&broken)).err().unwrap();
    assert_eq!(err.to_string(), "catalog/x/releases.toml: broken");
}
