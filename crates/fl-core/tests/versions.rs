//! Mod versions: recognition by SHA-256 and `update`, on archives and a catalog built here.

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use common::*;
use fl_core::catalog::Catalog;
use fl_core::import::{Options, import};
use fl_core::sha256_file;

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

/// Two archives of one mod with different layouts, and a catalog that knows both.
fn focus(name: &str) -> (PathBuf, PathBuf, Catalog) {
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
    let catalog = Catalog::load(&src.join("catalog")).unwrap();
    (v1, v2, catalog)
}

fn known(catalog: &Catalog) -> Options<'_> {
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

    // The newer release while the older one is on: refused, with the command that updates it.
    let err = import(&mut ws, &v2, known(&catalog)).err().unwrap();
    let err = err.to_string();
    assert!(
        err.contains("Focus 1.0 is already in the list as focus-v1"),
        "{err}"
    );
    let cmd = format!("fl-modman import \"{}\" --update focus-v1`", v2.display());
    assert!(err.contains(&cmd), "{err}");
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
