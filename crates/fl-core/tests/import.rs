//! Import: root detection for each of the five types, wrapper folders, ambiguity, archives.

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;

use common::*;
use fl_core::import::{Imported, Options, import};
use fl_core::workspace::Workspace;

fn team_opt(team: Option<&str>) -> Options<'_> {
    Options {
        team,
        ..Default::default()
    }
}

fn with(manifest: &Path) -> Options<'_> {
    Options {
        manifest: Some(manifest),
        ..Default::default()
    }
}

fn import_dir(ws: &mut Workspace, src: &Path, team: Option<&str>) -> Imported {
    import(ws, src, team_opt(team)).unwrap_or_else(|e| panic!("{}: {e}", src.display()))
}

#[test]
fn each_type_is_detected_through_wrapper_folders() {
    let (_, mut ws) = lab("imp-types");
    let src = fresh("imp-types-src");
    let (faces, commentary) = sources(&src);
    write_files(
        &src.join("cams"),
        &[
            ("Cams v2/modules/Cam.lua", "x"),
            ("Cams v2/modules/Cam.ini", "y"),
        ],
    );
    write_files(
        &src.join("nou"),
        &[
            ("Camp Nou 2026/stadium.fpk", "s"),
            ("Camp Nou 2026/shot.jpg", ""),
        ],
    );
    write_files(
        &src.join("reshade"),
        &[
            ("ReShade/dxgi.dll", "d"),
            ("ReShade/reshade-shaders/a.fx", "f"),
        ],
    );

    let m = import_dir(&mut ws, &faces, None);
    assert_eq!(
        (m.kind.describe(), m.root.as_str()),
        ("Livecpk", "Faces Pack")
    );
    assert_eq!(
        m.files,
        ["SiderAddons/livecpk/Faces Pack/common/character0/face.bin"],
        "readme skipped"
    );
    let m = import_dir(&mut ws, &commentary, None);
    assert_eq!(
        (m.kind.describe(), m.files.as_slice()),
        (
            "Download",
            ["download/01_smkdb_fa1.cpk".to_string()].as_slice()
        )
    );
    let m = import_dir(&mut ws, &src.join("cams"), None);
    assert_eq!(
        (m.kind.describe(), m.root.as_str()),
        ("Lua", "Cams v2/modules")
    );
    let m = import_dir(&mut ws, &src.join("nou"), Some("108,002"));
    assert_eq!(m.kind.describe(), "Stadium");
    assert_eq!(
        m.files,
        ["SiderAddons/content/stadiums/Camp Nou 2026/stadium.fpk"]
    );
    let m = import_dir(&mut ws, &src.join("reshade"), None);
    assert_eq!(m.kind.describe(), "Loose");
    assert!(
        m.files.contains(&"reshade-shaders/a.fx".to_string())
            && m.files.contains(&"dxgi.dll".to_string())
    );

    let pkgs = ws.packages().unwrap();
    assert_eq!(pkgs["faces"].manifest.cpk_root, [r".\livecpk\Faces Pack"]);
    assert_eq!(pkgs["cams"].manifest.lua_module, ["Cam.lua"]);
    assert_eq!(
        pkgs["nou"].manifest.map_teams,
        ["108, 002, Camp Nou 2026, Camp Nou 2026"]
    );
    assert_eq!(
        ws.enabled(),
        ["faces", "commentary", "cams", "nou", "reshade"]
    );
}

/// Imports a stadium folder named `name` with `team`; the error text, or the `map_teams` rows.
fn stadium(name: &str, team: Option<&str>) -> std::result::Result<Vec<String>, String> {
    let tag = format!("imp-st-{name}-{}", team.unwrap_or("none"));
    let tag = tag.to_lowercase().replace([' ', '_', ','], "-");
    let (_, mut ws) = lab(&tag);
    let src = fresh(&format!("{tag}-src")).join("s");
    write_files(&src, &[(&format!("{name}/stadium.fpk"), "s")]);
    let done = import(&mut ws, &src, team_opt(team)).map_err(|e| e.to_string())?;
    Ok(ws.packages().unwrap()[&done.id].manifest.map_teams.clone())
}

#[test]
fn a_stadium_named_after_a_team_of_the_table_gets_it_suggested() {
    let err = stadium("Pisa_Romeo_Anconetani", None).unwrap_err();
    assert!(
        err.ends_with("its name points at: Pisa (4241, Serie A Enilive)"),
        "{err}"
    );
}

#[test]
fn a_team_name_from_the_table_works_as_its_id() {
    let rows = stadium("Pisa_Romeo_Anconetani", Some("pisa,009")).unwrap();
    assert_eq!(
        rows,
        ["4241, 009, Pisa_Romeo_Anconetani, Pisa_Romeo_Anconetani"]
    );
    let rows = stadium("Nuevo Mirandilla", Some("Spain,006")).unwrap();
    assert_eq!(rows, ["7, 006, Nuevo Mirandilla, Nuevo Mirandilla"]);
}

#[test]
fn a_name_two_teams_of_the_table_share_is_refused_with_both_ids() {
    let err = stadium("Goodison", Some("Everton,009")).unwrap_err();
    let want = "several teams are named \"Everton\", use the id: 177 (Premier League), \
                2208 (Campeonato Itau)";
    assert_eq!(err, want);
}

#[test]
fn a_stadium_folder_with_a_comma_in_its_name_is_refused() {
    let err = stadium("Anfield, 5", Some("103")).unwrap_err();
    assert!(err.contains("cannot have , or #"), "{err}");
}

#[cfg(unix)]
#[test]
fn a_mod_root_behind_a_link_is_refused() {
    let (_, mut ws) = lab("imp-link-root");
    let src = fresh("imp-link-root-src");
    write_files(&src.join("outside"), &[("common/a.dds", "1")]);
    std::fs::create_dir_all(src.join("mod")).unwrap();
    std::os::unix::fs::symlink(src.join("outside"), src.join("mod/Kit")).unwrap();
    let opt = Options {
        roots: &["Kit"],
        ..Default::default()
    };
    let err = import(&mut ws, &src.join("mod"), opt).err().unwrap();
    assert!(err.to_string().contains("behind a link"), "{err}");
    assert!(ws.packages().unwrap().is_empty());
}

#[test]
fn a_team_without_a_row_or_a_slot_asks_for_the_slot() {
    let (_, mut ws) = lab("imp-st-slot");
    let src = fresh("imp-st-slot-src").join("s");
    write_files(&src, &[("Fratton Park/stadium.fpk", "s")]);
    let err = import(&mut ws, &src, team_opt(Some("Portsmouth")))
        .err()
        .unwrap();
    assert!(
        matches!(&err, fl_core::Error::NeedsSlot(id) if id == "4365"),
        "{err}"
    );
    assert_eq!(
        err.to_string(),
        "team 4365 has no base row: use --team 4365,<slot>"
    );
}

#[test]
fn stadium_slot_comes_from_the_base_row_or_must_be_given() {
    let (_, mut ws) = lab("imp-stadium");
    let src = fresh("imp-stadium-src");
    write_files(&src.join("anfield"), &[("Anfield 2026/stadium.fpk", "s")]);
    let err = import(&mut ws, &src.join("anfield"), Options::default())
        .err()
        .unwrap();
    let err = err.to_string();
    assert!(err.contains("--team <id>"), "{err}");
    // The stadium's name shares a word with a base row: that team is suggested.
    assert!(
        err.ends_with("its name points at: Liverpool (103, Anfield)"),
        "{err}"
    );
    let err = import(&mut ws, &src.join("anfield"), team_opt(Some("999")))
        .err()
        .unwrap();
    assert!(err.to_string().contains("--team 999,<slot>"), "{err}");
    import_dir(&mut ws, &src.join("anfield"), Some("103"));
    let rows = &ws.packages().unwrap()["anfield"].manifest.map_teams;
    assert_eq!(rows, &["103, 004, Anfield 2026, Anfield 2026"]);
    // A team name from the base rows' comments works as its id; an unknown name says so.
    write_files(
        &src.join("anfield two"),
        &[("Anfield 2026/stadium.fpk", "s")],
    );
    let err = import(
        &mut ws,
        &src.join("anfield two"),
        team_opt(Some("Nowhere FC")),
    );
    assert!(err.err().unwrap().to_string().contains("no team named"));
    import_dir(&mut ws, &src.join("anfield two"), Some("liverpool"));
    let rows = &ws.packages().unwrap()["anfield-two"].manifest.map_teams;
    assert_eq!(rows, &["103, 004, Anfield 2026, Anfield 2026"]);
}

#[test]
fn stadium_slot_comes_from_the_mods_bg_folders_first() {
    let (_, mut ws) = lab("imp-stadium-bg");
    let src = fresh("imp-stadium-bg-src");
    let tama = src.join("tama");
    let make = || {
        write_files(
            &tama,
            &[
                ("Lawson Tama/stadium.fpk", "s"),
                ("Lawson Tama/Asset/model/bg/st009/a/a.fmdl", "a"),
                ("Lawson Tama/Asset/model/bg/st009/b/b.ftex", "b"),
                ("Lawson Tama/Asset/model/bg/ST009/c.fmdl", "c"),
                ("Lawson Tama/Asset/model/bg/st001/d.fmdl", "d"),
                ("Lawson Tama/Asset/model/bg/st002/e.fmdl", "e"),
                ("Lawson Tama/common/st003/not-bg.dds", "f"),
            ],
        )
    };
    make();
    // Team 103's base row says slot 004; the mod is built on 009.
    import_dir(&mut ws, &tama, Some("103"));
    let rows = &ws.packages().unwrap()["tama"].manifest.map_teams;
    assert_eq!(rows, &["103, 009, Lawson Tama, Lawson Tama"]);
    // A team without a base row needs no slot either, and --team id,slot still wins.
    ws.state.disabled.insert("tama".into());
    ws.remove("tama").unwrap();
    make();
    import_dir(&mut ws, &tama, Some("999"));
    let rows = &ws.packages().unwrap()["tama"].manifest.map_teams;
    assert_eq!(rows, &["999, 009, Lawson Tama, Lawson Tama"]);
    ws.state.disabled.insert("tama".into());
    ws.remove("tama").unwrap();
    make();
    import_dir(&mut ws, &tama, Some("103,001"));
    let rows = &ws.packages().unwrap()["tama"].manifest.map_teams;
    assert_eq!(rows, &["103, 001, Lawson Tama, Lawson Tama"]);
}

#[test]
fn an_ambiguous_archive_lists_candidates_and_takes_a_root() {
    let (_, mut ws) = lab("imp-ambiguous");
    let src = fresh("imp-ambiguous-src").join("pack");
    write_files(
        &src,
        &[
            ("Pack/A/common/x.dds", "a"),
            ("Pack/B/common/y.dds", "b"),
            ("info.txt", ""),
        ],
    );
    let err = import(&mut ws, &src, Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("Pack/A (Livecpk), Pack/B (Livecpk)") && err.contains("--root"),
        "{err}"
    );
    assert!(!ws.dir.join("mods/pack").exists() && ws.state.mods.is_empty());
    let m = import(
        &mut ws,
        &src,
        Options {
            roots: &["Pack/B"],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(m.files, ["SiderAddons/livecpk/B/common/y.dds"]);
    let err = import(&mut ws, &src, Options::default()).err().unwrap();
    assert!(err.to_string().contains("already exists"), "{err}");
}

#[test]
fn a_livecpk_and_a_lua_module_side_by_side_import_as_one_mod() {
    let (_, mut ws) = lab("imp-both");
    let src = fresh("imp-both-src").join("eFutsal");
    write_files(
        &src,
        &[
            ("eFutsal/livecpk/efutsal/common/ball.dds", "b"),
            ("eFutsal/modules/efutsal.lua", "return {}"),
            ("eFutsal/modules/efutsal.ini", "x=1"),
        ],
    );
    // Overlapping roots are refused.
    let roots = ["eFutsal/livecpk", "eFutsal/livecpk/efutsal"];
    let opt = |roots| Options {
        roots,
        ..Default::default()
    };
    let err = import(&mut ws, &src, opt(&roots)).err().unwrap();
    assert!(err.to_string().contains("overlap"), "{err}");
    // The standard Sider layout needs no --root.
    let m = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(m.root, "eFutsal/livecpk/efutsal + eFutsal/modules");
    assert_eq!(
        m.files,
        [
            "SiderAddons/livecpk/efutsal/common/ball.dds",
            "SiderAddons/modules/efutsal.ini",
            "SiderAddons/modules/efutsal.lua",
        ]
    );
    let pkg = &ws.packages().unwrap()["efutsal"];
    assert_eq!(pkg.manifest.cpk_root, [r".\livecpk\efutsal"]);
    assert_eq!(pkg.manifest.lua_module, ["efutsal.lua"]);
    assert_eq!(pkg.manifest.put.len(), 2);
    assert_eq!(pkg.manifest.name.as_deref(), Some("eFutsal"));
}

#[test]
fn a_sider_layout_imports_as_one_mod_without_roots() {
    let (_, mut ws) = lab("imp-layout");
    let src = fresh("imp-layout-src").join("Theme");
    write_files(
        &src,
        &[
            ("Theme/SiderAddons/livecpk/Theme/common/a.dds", "a"),
            ("Theme/SiderAddons/livecpk/UIColors/common/b.dds", "b"),
            ("Theme/SiderAddons/modules/theme.lua", "return {}"),
            ("Theme/SiderAddons/content/theme/pic.png", "p"),
            ("Theme/readme.txt", ""),
            ("Theme/Tutorial.mp4", ""),
        ],
    );
    let m = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(
        m.files,
        [
            "SiderAddons/content/theme/pic.png",
            "SiderAddons/livecpk/Theme/common/a.dds",
            "SiderAddons/livecpk/UIColors/common/b.dds",
            "SiderAddons/modules/theme.lua",
        ]
    );
    assert!(m.guessed && m.root.contains(" + "), "{}", m.root);
    let pkg = &ws.packages().unwrap()["theme"];
    assert_eq!(
        pkg.manifest.cpk_root,
        [r".\livecpk\Theme", r".\livecpk\UIColors"]
    );
    assert_eq!(pkg.manifest.lua_module, ["theme.lua"]);
    assert_eq!(pkg.manifest.name.as_deref(), Some("Theme"));
}

#[test]
fn a_pack_of_folders_imports_as_one_mod_with_a_root_each() {
    let (_, mut ws) = lab("imp-pack");
    let src = fresh("imp-pack-src").join("Balls");
    write_files(
        &src,
        &[
            ("Balls/Red/common/x.dds", "a"),
            ("Balls/Blue/common/y.dds", "b"),
            ("Balls/tutorial.mp4", ""),
        ],
    );
    let err = import(&mut ws, &src, Options::default()).err().unwrap();
    let err = err.to_string();
    assert!(err.contains("repeat it to install several"), "{err}");
    let roots = ["Balls/Red", "Balls/Blue"];
    let opt = Options {
        roots: &roots,
        ..Default::default()
    };
    let m = import(&mut ws, &src, opt).unwrap();
    assert_eq!(
        m.files,
        [
            "SiderAddons/livecpk/Blue/common/y.dds",
            "SiderAddons/livecpk/Red/common/x.dds",
        ]
    );
}

#[test]
fn a_module_takes_the_content_folder_beside_it() {
    let (_, mut ws) = lab("imp-layout-content");
    let src = fresh("imp-layout-content-src").join("KitPos");
    write_files(
        &src,
        &[
            ("KitPos/sider/modules/kitpos.lua", "return {}"),
            ("KitPos/sider/content/kitpos/map.txt", "m"),
        ],
    );
    let m = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(
        m.files,
        [
            "SiderAddons/content/kitpos/map.txt",
            "SiderAddons/modules/kitpos.lua",
        ]
    );
}

/// The error of importing `files` as a folder named `name`, with no options.
fn refused(name: &str, files: &[(&str, &str)]) -> String {
    let (_, mut ws) = lab(&format!("imp-{name}"));
    let src = fresh(&format!("imp-{name}-src")).join(name);
    write_files(&src, files);
    let err = import(&mut ws, &src, Options::default()).err();
    assert!(ws.state.mods.is_empty(), "{name} was imported");
    err.unwrap().to_string()
}

#[test]
fn two_layouts_in_one_archive_still_ask() {
    let files = [
        ("EN/livecpk/Menu/common/a.dds", "a"),
        ("EN/modules/menu.lua", "return {}"),
        ("FR/livecpk/Menu/common/a.dds", "a"),
        ("FR/modules/menu.lua", "return {}"),
    ];
    let err = refused("two-layouts", &files);
    assert!(err.contains("cannot tell the mod root"), "{err}");
}

#[test]
fn a_layout_with_other_content_beside_it_still_asks() {
    let files = [
        ("livecpk/Menu/common/a.dds", "a"),
        ("modules/menu.lua", "return {}"),
        ("extras/tool.bin", "x"),
    ];
    let err = refused("layout-extra", &files);
    assert!(err.contains("cannot tell the mod root"), "{err}");
}

#[test]
fn a_layout_part_of_the_wrong_kind_still_asks() {
    let asks = |name: &str, files: &[(&str, &str)]| {
        let err = refused(name, files);
        let asked = err.contains("cannot tell the mod root") || err.contains("would leave out");
        assert!(asked, "{name}: {err}");
    };
    // A program file where a module or a livecpk folder belongs would go to the game folder.
    let cpk = ("livecpk/A/common/x.dds", "a");
    asks("kind-dll-module", &[cpk, ("modules/hook.dll", "x")]);
    let lua = ("modules/m.lua", "return {}");
    asks("kind-dll-cpk", &[cpk, ("livecpk/gfx/dxgi.dll", "x"), lua]);
    // A stadium needs its team, so it is never taken as plain content.
    asks(
        "kind-stadium",
        &[lua, ("content/stadiums/Nou/common/a.bin", "x")],
    );
    let deep = ("content/a/b/c/d/stadium.fpk", "x");
    asks("kind-stadium-deep", &[lua, deep]);
    let nou = ("content/stadiums/Nou/s.fpk", "x");
    asks("kind-stadium-lua", &[lua, ("content/init.lua", "x"), nou]);
    // A livecpk folder named like a layout folder would mix with it in the package.
    asks("kind-named", &[("livecpk/modules/common/x.dds", "a"), lua]);
    // Livecpk folders alone may be variants of one mod.
    let variants = [
        ("livecpk/2K/common/x.dds", "a"),
        ("livecpk/4K/common/x.dds", "a"),
    ];
    asks("kind-variants", &variants);
}

#[cfg(unix)]
#[test]
fn a_layout_with_two_spellings_or_a_linked_folder_still_asks() {
    let lua = ("modules/m.lua", "return {}");
    let files = [lua, ("Content/k/a.bin", "a"), ("content/k/b.bin", "b")];
    let err = refused("layout-spellings", &files);
    assert!(err.contains("would leave out"), "{err}");
    let (_, mut ws) = lab("imp-layout-link");
    let root = fresh("imp-layout-link-src");
    write_files(
        &root,
        &[("Mod/modules/m.lua", "return {}"), ("out/secret.key", "s")],
    );
    std::os::unix::fs::symlink(root.join("out"), root.join("Mod/content")).unwrap();
    let err = import(&mut ws, &root.join("Mod"), Options::default()).err();
    assert!(err.is_some() && ws.state.mods.is_empty(), "{err:?}");
    // A linked `modules` or livecpk folder is no part either.
    write_files(&root, &[("lua/m.lua", "x"), ("cpk/common/x.dds", "x")]);
    for (name, file, link, to) in [
        ("M1", "M1/content/k/a.bin", "M1/modules", "lua"),
        ("M2", "M2/modules/m.lua", "M2/livecpk/A", "cpk"),
    ] {
        write_files(&root, &[(file, "x")]);
        std::fs::create_dir_all(root.join(link).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(root.join(to), root.join(link)).unwrap();
        let err = import(&mut ws, &root.join(name), Options::default()).err();
        assert!(err.is_some() && ws.state.mods.is_empty(), "{name}: {err:?}");
    }
}

#[test]
fn a_layout_that_does_not_build_falls_back_to_what_import_did_before() {
    // One candidate: it is imported alone, as before the layout rule.
    let (_, mut ws) = lab("imp-layout-fallback");
    let src = fresh("imp-layout-fallback-src").join("Map");
    let files = [
        ("modules/k.lua", "return {}"),
        ("content/stadiums/map_teams.txt", ""),
    ];
    write_files(&src, &files);
    let m = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!((m.root.as_str(), m.files.len()), ("modules", 1));
    // Several candidates: the question, not the build error.
    let files = [
        ("livecpk/A/common/x.dds", "a"),
        ("modules/k.lua", "return {}"),
        ("content/stadiums/map_teams.txt", ""),
    ];
    let err = refused("layout-fallback-ask", &files);
    assert!(err.contains("cannot tell the mod root"), "{err}");
}

#[test]
fn content_of_a_layout_keeps_its_top_level_text_and_pictures() {
    let (_, mut ws) = lab("imp-layout-raw");
    let src = fresh("imp-layout-raw-src").join("Maps");
    let files = [
        ("modules/m.lua", "return {}"),
        ("content/map.txt", "m"),
        ("content/logo.png", "p"),
    ];
    write_files(&src, &files);
    let m = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(
        m.files,
        [
            "SiderAddons/content/logo.png",
            "SiderAddons/content/map.txt",
            "SiderAddons/modules/m.lua",
        ]
    );
}

#[test]
fn a_video_is_a_tutorial_only_beside_the_mod_root() {
    let files = [("Red/common/x.dds", "a"), ("Vid/common/y.mp4", "v")];
    let err = refused("video-payload", &files);
    assert!(err.contains("cannot tell the mod root"), "{err}");
}

#[test]
fn a_root_and_the_folder_around_it_overlap_by_the_names_given() {
    let files = [
        ("W/Mod/livecpk/A/common/a.dds", "1"),
        ("W/Mod/modules/m.lua", "return {}"),
    ];
    let (_, mut ws) = lab("imp-overlap-given");
    let src = fresh("imp-overlap-given-src").join("Pack");
    write_files(&src, &files);
    let opt = Options {
        roots: &["W/Mod", "W"],
        ..Default::default()
    };
    let err = import(&mut ws, &src, opt).err().unwrap().to_string();
    assert!(err.contains("the roots W/Mod and W overlap"), "{err}");
}

#[test]
fn modules_load_in_the_order_the_readme_lists_them() {
    let (_, mut ws) = lab("imp-order");
    let src = fresh("imp-order-src").join("Scores");
    let readme = "Lines to add to sider\r\n  lua.module = \"team-alias.lua\"\r\n\
                  lua.module=\"Scoreboard.lua\"\r\nlua.module = \"missing.lua\"\r\n";
    write_files(
        &src,
        &[
            ("READ ME.txt", readme),
            ("modules/Animation.lua", "return {}"),
            ("modules/extra.lua", "return {}"),
            ("modules/scoreboard.lua", "return {}"),
            ("modules/team-alias.lua", "return {}"),
        ],
    );
    import(&mut ws, &src, Options::default()).unwrap();
    let pkg = &ws.packages().unwrap()["scores"];
    // Listed modules trade places in the readme's order; the others stay where they were.
    let want = [
        "Animation.lua",
        "extra.lua",
        "team-alias.lua",
        "scoreboard.lua",
    ];
    assert_eq!(pkg.manifest.lua_module, want);
}

#[test]
fn the_readme_of_another_variant_does_not_order_the_modules() {
    let (_, mut ws) = lab("imp-order-variant");
    let src = fresh("imp-order-variant-src").join("Pack");
    let line = |a: &str, b: &str| format!("lua.module = \"{a}.lua\"\nlua.module = \"{b}.lua\"\n");
    let (en, fr) = (line("a", "b"), line("b", "a"));
    let files = [
        ("EN/readme.txt", en.as_str()),
        ("EN/modules/a.lua", "return {}"),
        ("EN/modules/b.lua", "return {}"),
        ("FR/readme.txt", fr.as_str()),
        ("FR/modules/a.lua", "return {}"),
        ("FR/modules/b.lua", "return {}"),
    ];
    write_files(&src, &files);
    let opt = Options {
        roots: &["FR/modules"],
        ..Default::default()
    };
    import(&mut ws, &src, opt).unwrap();
    let pkg = &ws.packages().unwrap()["pack"];
    assert_eq!(pkg.manifest.lua_module, ["b.lua", "a.lua"]);
}

#[test]
fn a_readme_that_starts_with_a_byte_order_mark_keeps_its_first_line() {
    let (_, mut ws) = lab("imp-order-bom");
    let src = fresh("imp-order-bom-src").join("Cams");
    let readme = "\u{feff}lua.module = \"b.lua\"\nlua.module = \"a.lua\"\n";
    let files = [
        ("readme.txt", readme),
        ("modules/a.lua", "return {}"),
        ("modules/b.lua", "return {}"),
    ];
    write_files(&src, &files);
    import(&mut ws, &src, Options::default()).unwrap();
    let pkg = &ws.packages().unwrap()["cams"];
    assert_eq!(pkg.manifest.lua_module, ["b.lua", "a.lua"]);
}

#[test]
fn modules_keep_their_order_without_lines_in_a_readme() {
    let (_, mut ws) = lab("imp-order-none");
    let src = fresh("imp-order-none-src").join("Cams");
    let files = [
        (
            "readme.txt",
            "copy the modules folder\n# lua.module = \"b.lua\"\n",
        ),
        ("modules/a.lua", "return {}"),
        ("modules/b.lua", "return {}"),
    ];
    write_files(&src, &files);
    import(&mut ws, &src, Options::default()).unwrap();
    let pkg = &ws.packages().unwrap()["cams"];
    assert_eq!(pkg.manifest.lua_module, ["a.lua", "b.lua"]);
}

/// The choices import offers for `files` as a folder named `name`: root, kinds, variant.
fn offered(name: &str, files: &[(&str, &str)]) -> Vec<(String, String, bool)> {
    let (_, mut ws) = lab(&format!("imp-{name}"));
    let src = fresh(&format!("imp-{name}-src")).join(name);
    write_files(&src, files);
    let Err(fl_core::Error::AmbiguousRoot { choices, .. }) =
        import(&mut ws, &src, Options::default())
    else {
        panic!("{name}: expected a question");
    };
    let row = |c: fl_core::Choice| (c.root, c.kinds.join("+"), c.variant);
    choices.into_iter().map(row).collect()
}

#[test]
fn folders_that_replace_the_same_files_are_variants_whatever_their_names() {
    let files = [
        ("Kit/Black/common/ref/a.dds", "1"),
        ("Kit/Purple/common/ref/a.dds", "2"),
        ("Kit/Bonus Ball/common/ball/b.dds", "3"),
    ];
    let got = offered("variants", &files);
    let row = |root: &str, variant| (root.to_string(), "Livecpk".to_string(), variant);
    let want = [
        row("Kit/Black", true),
        row("Kit/Bonus Ball", false),
        row("Kit/Purple", true),
    ];
    assert_eq!(got, want);
    let err = refused("variants-msg", &files);
    assert!(
        err.contains("replace the same files, so pick one: Kit/Black, Kit/Purple"),
        "{err}"
    );
    // A pack shares no game file (a readme in each folder is none): no variants.
    let pack = [
        ("P/Red/common/r.dds", "1"),
        ("P/Red/common/readme.txt", ""),
        ("P/Red/common/preview.jpg", ""),
        ("P/Blue/common/b.dds", "2"),
        ("P/Blue/common/readme.txt", ""),
        ("P/Blue/common/preview.jpg", ""),
    ];
    assert!(offered("pack-plain", &pack).iter().all(|c| !c.2));
    assert!(!refused("pack-msg", &pack).contains("pick one"));
}

#[test]
fn loose_packs_are_no_variants_for_sharing_a_readme_inside_a_livecpk_folder() {
    let files = [
        ("Red/red.dll", "r"),
        ("Red/SiderAddons/livecpk/Red/common/red.dds", "r"),
        ("Red/SiderAddons/livecpk/Red/common/readme.txt", "r"),
        ("Red/SiderAddons/livecpk/Red/common/preview.jpg", "r"),
        ("Blue/blue.dll", "b"),
        ("Blue/SiderAddons/livecpk/Blue/common/blue.dds", "b"),
        ("Blue/SiderAddons/livecpk/Blue/common/readme.txt", "b"),
        ("Blue/SiderAddons/livecpk/Blue/common/preview.jpg", "b"),
    ];
    let rows = offered("var-loose-docs", &files);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|c| !c.2), "{rows:?}");
}

#[test]
fn variants_are_marked_on_both_sides_and_never_against_themselves() {
    let variants_of = |name: &str, files: &[(&str, &str)]| -> Vec<(String, bool)> {
        let rows = offered(name, files);
        rows.into_iter().map(|c| (c.0, c.2)).collect()
    };
    let r = |root: &str, variant| (root.to_string(), variant);
    // The small one shares all it has; the big one is its variant too.
    let files = [
        ("Lite/common/a.dds", "1"),
        ("Full/common/a.dds", "2"),
        ("Full/common/b.dds", "2"),
        ("Full/common/c.dds", "2"),
    ];
    assert_eq!(
        variants_of("var-sides", &files),
        [r("Full", true), r("Lite", true)]
    );
    // Two livecpk folders of one layout share a path: the layout is no variant of itself.
    let files = [
        ("EN/livecpk/A/common/x.dds", "1"),
        ("EN/livecpk/B/common/x.dds", "2"),
        ("EN/modules/m.lua", "return {}"),
        ("Bonus/common/ball.dds", "3"),
    ];
    assert_eq!(
        variants_of("var-self", &files),
        [r("Bonus", false), r("EN", false)]
    );
    // Three files each, one in common: under half, so a pack.
    let files = [
        ("A/common/x.dds", "1"),
        ("A/common/a1.dds", "1"),
        ("A/common/a2.dds", "1"),
        ("B/common/x.dds", "2"),
        ("B/common/b1.dds", "2"),
        ("B/common/b2.dds", "2"),
    ];
    assert_eq!(
        variants_of("var-under-half", &files),
        [r("A", false), r("B", false)]
    );
    // A Lua module and loose files that place the same module are variants.
    let files = [
        ("Lite/modules/cam.lua", "return {}"),
        ("Full/dxgi.dll", "MZ"),
        ("Full/SiderAddons/modules/cam.lua", "return {}"),
    ];
    let got = variants_of("var-kinds", &files);
    assert!(got.len() == 2 && got.iter().all(|c| c.1), "{got:?}");
    // Two stadiums have a folder each.
    let files = [("Camp Nou/stadium.fpk", "1"), ("Anfield/stadium.fpk", "2")];
    assert_eq!(
        variants_of("var-stadiums", &files),
        [r("Anfield", false), r("Camp Nou", false)]
    );
}

#[test]
fn whole_layouts_are_offered_as_one_choice_each_and_import_by_their_folder() {
    let files = [
        ("EN/livecpk/Menu/common/a.dds", "en"),
        ("EN/modules/menu.lua", "return {}"),
        ("EN/content/menu/t.txt", "en"),
        ("FR/livecpk/Menu/common/a.dds", "fr"),
        ("FR/modules/menu.lua", "return {}"),
    ];
    let got = offered("layouts", &files);
    let want = [
        ("EN".to_string(), "Livecpk+Lua+Content".to_string(), true),
        ("FR".to_string(), "Livecpk+Lua".to_string(), true),
    ];
    assert_eq!(got, want);
    let (_, mut ws) = lab("imp-layouts-pick");
    let src = fresh("imp-layouts-pick-src").join("Menu");
    write_files(&src, &files);
    let opt = Options {
        roots: &["EN"],
        ..Default::default()
    };
    let m = import(&mut ws, &src, opt).unwrap();
    assert_eq!(
        m.files,
        [
            "SiderAddons/content/menu/t.txt",
            "SiderAddons/livecpk/Menu/common/a.dds",
            "SiderAddons/modules/menu.lua",
        ]
    );
}

/// A RAR5 archive of `files`, written at test time (no third-party archives in the repo).
fn rar(path: &std::path::Path, files: &[(&str, &str)], password: Option<&str>) {
    let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .password(password.map(|p| p.as_bytes().to_vec()));
    for (name, body) in files {
        b.add_bytes(
            name.as_bytes().to_vec(),
            body.as_bytes().to_vec(),
            None,
            None,
        )
        .unwrap();
    }
    b.write_to_path(path, None).unwrap();
}

#[test]
fn rar_archives_are_extracted_in_process() {
    let (_, mut ws) = lab("imp-rar");
    let src = fresh("imp-rar-src");
    let path = src.join("Ref Cam.rar");
    rar(
        &path,
        &[("RefCam/Asset/model/c.ftex", "c"), ("Readme.txt", "r")],
        None,
    );
    let m = import(&mut ws, &path, Options::default()).unwrap();
    assert_eq!((m.id.as_str(), m.kind.describe()), ("ref-cam", "Livecpk"));
    assert_eq!(m.files, ["SiderAddons/livecpk/RefCam/Asset/model/c.ftex"]);
}

#[test]
fn a_rar_with_a_password_says_so() {
    let (_, mut ws) = lab("imp-rar-pw");
    let src = fresh("imp-rar-pw-src");
    let path = src.join("locked.rar");
    rar(
        &path,
        &[("Locked/common/render/c.dds", "c")],
        Some("secret"),
    );
    let err = import(&mut ws, &path, Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("password"), "{err}");
    assert!(!ws.dir.join("staging/archive").exists());
}

/// `password.7z` and `password-header.7z` hold `Mod/common/c.dds`, made with
/// `7z a -pfl27 [-mhe=on]`: AES with plain and with encrypted headers.
#[test]
fn a_7z_with_a_password_says_so() {
    let (_, mut ws) = lab("imp-7z-pw");
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    for name in ["password.7z", "password-header.7z"] {
        let err = import(&mut ws, &data.join(name), Options::default())
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("the archive has a password: extract it with 7-Zip or WinRAR"),
            "{name}: {err}"
        );
        assert!(!ws.dir.join("staging/archive").exists());
    }
}

#[test]
fn zip_and_7z_archives_are_extracted() {
    let (_, mut ws) = lab("imp-archives");
    let src = fresh("imp-archives-src");
    let zip_path = src.join("Machete Cursors v1.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
    for (name, body) in [
        ("Wrapper/Machete/common/render/c.dds", "c"),
        ("Wrapper/readme.txt", "r"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let m = import(&mut ws, &zip_path, Options::default()).unwrap();
    assert_eq!(
        (m.id.as_str(), m.root.as_str()),
        ("machete-cursors-v1", "Wrapper/Machete")
    );
    assert_eq!(m.files, ["SiderAddons/livecpk/Machete/common/render/c.dds"]);
    assert!(!ws.dir.join("staging").exists());

    write_files(&src.join("7z-in"), &[("Cam/modules/Cam.lua", "x")]);
    let seven = src.join("cam.7z");
    sevenz_rust2::compress_to_path(src.join("7z-in"), &seven).unwrap();
    let m = import(&mut ws, &seven, Options::default()).unwrap();
    assert_eq!(
        (m.kind.describe(), m.files.as_slice()),
        (
            "Lua",
            ["SiderAddons/modules/Cam.lua".to_string()].as_slice()
        )
    );

    let err = import(&mut ws, &src.join("broken.zip"), Options::default())
        .err()
        .unwrap();
    assert!(err.to_string().contains("broken.zip"), "{err}");
}

#[test]
fn a_stadium_server_folder_is_a_stadium_and_a_team_is_never_ignored() {
    let (_, mut ws) = lab("imp-stadium-server");
    let src = fresh("imp-stadium-server-src");
    let nou = src.join("spotify-nou");
    write_files(
        &nou,
        &[
            ("Camp Nou/AddOn/Turf/t.ftex", "t"),
            ("Camp Nou/Asset/model/bg/s.fmdl", "s"),
            ("Camp Nou/common/render/c.dds", "c"),
        ],
    );
    let err = import(&mut ws, &nou, Options::default()).err().unwrap();
    assert!(err.to_string().contains("--team"), "{err}");
    let m = import_dir(&mut ws, &nou, Some("108,002"));
    assert_eq!(
        (m.kind.describe(), m.root.as_str()),
        ("Stadium", "Camp Nou")
    );
    assert!(
        m.files
            .contains(&"SiderAddons/content/stadiums/Camp Nou/common/render/c.dds".into())
    );
    let rows = &ws.packages().unwrap()["spotify-nou"].manifest.map_teams;
    assert_eq!(rows, &["108, 002, Camp Nou, Camp Nou"]);

    // A team on anything that is not a stadium fails, detected or forced.
    write_files(&src.join("faces"), &[("Faces/common/f.dds", "f")]);
    let err = import(&mut ws, &src.join("faces"), team_opt(Some("108")));
    let err = err.err().unwrap().to_string();
    assert!(
        err.contains("--team is for stadiums") && err.contains("Livecpk"),
        "{err}"
    );
    let lua: fl_core::kinds::Kind = "LUA".parse().unwrap();
    let opt = Options {
        kind: Some(lua),
        team: Some("108"),
        ..Default::default()
    };
    let err = import(&mut ws, &src.join("faces"), opt)
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("this mod is Lua"), "{err}");
    assert!(!ws.dir.join("mods/faces").exists());
    assert_eq!(ws.state.mods, ["spotify-nou"]);
}

#[test]
fn a_given_manifest_replaces_the_generated_one_and_is_checked() {
    let (_, mut ws) = lab("imp-manifest");
    let src = fresh("imp-manifest-src");
    let closs = src.join("Closs V5");
    write_files(
        &closs,
        &[
            ("Closs V5/ags/sound/acb/t.acb", "a"),
            ("Closs V5/mex/string/all.str", "m"),
        ],
    );
    let toml = "name = \"Closs (English slot)\"\ncpk_root = ['.\\livecpk\\Closs V5']\n\n\
                [[put]]\nfrom = \"Closs V5/ags/sound/\"\nto = \"@livecpk/Closs V5/eng/sound/\"\n";
    let bad = toml.replace("ags/sound", "nope");
    fs::write(src.join("bad.toml"), &bad).unwrap();
    let good = src.join("mod.toml");
    fs::write(&good, toml).unwrap();

    let err = import(&mut ws, &closs, with(&src.join("bad.toml")));
    let err = err.err().unwrap().to_string();
    assert!(err.contains("matches no file in the package"), "{err}");
    // The error names the package's top folders, so a hand-written manifest can be fixed.
    assert!(err.contains("the package holds: Closs V5/"), "{err}");
    assert!(ws.state.mods.is_empty() && !ws.dir.join("mods/closs-v5").exists());
    // A field this build does not know (a manifest for a newer fl-modman) says to update.
    fs::write(src.join("newer.toml"), format!("requires = \"x\"\n{toml}")).unwrap();
    let err = import(&mut ws, &closs, with(&src.join("newer.toml")));
    let err = err.err().unwrap().to_string();
    assert!(err.contains("unknown field `requires`"), "{err}");
    assert!(
        err.contains("written for a newer fl-modman; update fl-modman"),
        "{err}"
    );
    assert!(ws.state.mods.is_empty());
    let opt = Options {
        team: Some("108"),
        ..with(&good)
    };
    let err = import(&mut ws, &closs, opt).err().unwrap();
    assert!(err.to_string().contains("--team does nothing"), "{err}");

    let m = import(&mut ws, &closs, with(&good)).unwrap();
    assert_eq!(
        (m.kind.describe(), m.root.as_str()),
        ("Livecpk", "Closs V5")
    );
    assert_eq!(
        m.files,
        ["SiderAddons/livecpk/Closs V5/eng/sound/acb/t.acb"]
    );
    let dir = ws.dir.join("mods/closs-v5");
    assert_eq!(fs::read_to_string(dir.join("mod.toml")).unwrap(), toml);
    assert!(dir.join("index.json").is_file() && dir.join("Closs V5/mex/string/all.str").is_file());
    assert_eq!(ws.enabled(), ["closs-v5"]);
}

#[test]
fn an_archive_with_a_symlink_is_refused_and_leaves_nothing() {
    let (_, mut ws) = lab("imp-symlink");
    let src = fresh("imp-symlink-src");
    // An escaping target (refused by the zip reader) and one inside the archive, which the zip
    // reader creates and the post-extract check must refuse.
    for (name, target, why) in [
        ("escape", "/etc/passwd", "escapes"),
        ("inner", "render/c.dds", "is a link"),
    ] {
        let zip_path = src.join(format!("{name}.zip"));
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("Evil/common/render/c.dds", opts).unwrap();
        zip.write_all(b"c").unwrap();
        zip.add_symlink("Evil/common/link", target, opts).unwrap();
        zip.finish().unwrap();
        let err = import(&mut ws, &zip_path, Options::default())
            .err()
            .expect("a symlink entry must be refused")
            .to_string();
        // On Windows the zip reader refuses both with its own "Invalid symlink target path".
        let refused = err.contains(why) || (cfg!(windows) && err.contains("symlink"));
        assert!(refused, "{name}: {err}");
        assert!(!ws.dir.join("staging/archive").exists(), "{name}");
        assert!(!ws.dir.join("mods").join(name).exists(), "{name}");
    }
}

#[test]
fn a_single_candidate_root_is_used_even_beside_other_entries() {
    let (_, mut ws) = lab("imp-single");
    let src = fresh("imp-single-src").join("FirstPerson_v1.7");
    write_files(
        &src,
        &[
            ("FirstPerson/SiderAddons/modules/FirstPerson.lua", "x"),
            ("FirstPerson/SiderAddons/modules/FirstPerson.ini", "y"),
            ("FirstPerson/Screenshots/shot.jpg", ""),
            ("FirstPerson/Install guide.docx", ""),
            ("FirstPerson/readme.txt", ""),
            ("Guide.pdf", ""),
        ],
    );
    let m = import(&mut ws, &src, Options::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(m.root, "FirstPerson/SiderAddons/modules");
    assert_eq!(format!("{:?}", m.kind), "Lua");
    assert_eq!(m.files.len(), 2, "{:?}", m.files);
}

#[test]
fn an_archive_with_no_mod_content_says_so_and_lists_what_it_saw() {
    let (_, mut ws) = lab("imp-none");
    let src = fresh("imp-none-src").join("Setup pack");
    write_files(
        &src,
        &[
            ("Pack/Setup.exe", "x"),
            ("Pack/Extras/notes.dat", "y"),
            ("Pack/readme.txt", ""),
        ],
    );
    let err = import(&mut ws, &src, Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("no mod content recognised"), "{err}");
    assert!(
        err.contains("Pack/Extras/") && err.contains("Pack/Setup.exe"),
        "{err}"
    );
    assert!(!err.contains("candidates"), "{err}");
    assert!(
        err.contains("--type livecpk|lua|stadium|download|loose")
            && err.contains("catalog/EXCLUDED.md"),
        "{err}"
    );
    // --type alone then takes the folder the wrappers led to.
    let lua = Options {
        kind: Some("lua".parse().unwrap()),
        ..Default::default()
    };
    let m = import(&mut ws, &src, lua).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(m.root, "Pack");
}

/// Every file under `root`, relative to it.
fn files_under(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push(p.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    out.sort();
    out
}

/// No system extractor is tried: a 7z renamed to `.rar` (which `rars` cannot read) and an
/// unknown extension are refused before anything reaches the workspace.
#[test]
fn an_archive_the_in_process_extractors_cannot_open_is_refused() {
    let (_, mut ws) = lab("imp-unopenable");
    let src = fresh("imp-unopenable-src");
    write_files(&src.join("7z-in"), &[("Mod/common/c.dds", "c")]);
    let seven = src.join("real.7z");
    sevenz_rust2::compress_to_path(src.join("7z-in"), &seven).unwrap();
    let before = files_under(&ws.dir);
    for name in ["lie.rar", "x.pack"] {
        fs::copy(&seven, src.join(name)).unwrap();
        let err = import(&mut ws, &src.join(name), Options::default())
            .err()
            .unwrap_or_else(|| panic!("{name} must be refused"))
            .to_string();
        let want =
            format!("could not open {name}: extract it with 7-Zip or WinRAR and add the folder");
        assert!(err.contains(&want), "{name}: {err}");
        assert!(!ws.dir.join("staging/archive").exists(), "{name}");
        assert_eq!(files_under(&ws.dir), before, "{name}");
    }
}

#[test]
fn a_lone_candidate_beside_other_mod_content_is_refused() {
    let (_, mut ws) = lab("imp-lone-partial");
    let src = fresh("imp-lone-partial-src").join("laya");
    write_files(
        &src,
        &[
            ("modules/FooA.lua", "x"),
            ("extras/FooA/data.bin", "d"),
            ("extras/FooA/tex.dds", "t"),
        ],
    );
    let err = import(&mut ws, &src, Options::default())
        .err()
        .expect("a partial import must be refused")
        .to_string();
    assert!(err.contains("modules"), "{err}");
    assert!(err.contains("extras/"), "{err}");
    assert!(err.contains("--root") && err.contains("mod.toml"), "{err}");
    assert!(!ws.dir.join("mods/laya").exists());
}

#[test]
fn a_lone_candidate_beside_only_docs_and_screenshots_is_imported() {
    let (_, mut ws) = lab("imp-lone-docs");
    let src = fresh("imp-lone-docs-src").join("cam");
    write_files(
        &src,
        &[
            ("modules/Cam.lua", "x"),
            ("readme.pdf", ""),
            ("screenshots/one.jpg", ""),
            ("screenshots/two.jpg", ""),
        ],
    );
    let m = import(&mut ws, &src, Options::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(m.root, "modules");
    assert_eq!(m.files, ["SiderAddons/modules/Cam.lua"]);
}

#[test]
fn a_lone_candidate_beside_the_mods_own_installer_scripts_is_imported() {
    let (_, mut ws) = lab("imp-lone-installer");
    let src = fresh("imp-lone-installer-src").join("fp");
    write_files(
        &src,
        &[
            ("Fp/SiderAddons/modules/fp.lua", "x"),
            ("Fp/INSTALL.bat", ""),
            ("Fp/UNINSTALL.bat", ""),
            ("Fp/installer.ps1", ""),
            ("Fp/README.txt", ""),
        ],
    );
    let m = import(&mut ws, &src, Options::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(m.root, "Fp/SiderAddons/modules");
    assert_eq!(m.files, ["SiderAddons/modules/fp.lua"]);
}

/// Imports `files` as a folder and returns the kind, the puts and the `cpk.root` values.
fn laid_out(name: &str, files: &[(&str, &str)]) -> (String, Vec<(String, String)>, Vec<String>) {
    let (_, mut ws) = lab(name);
    let src = fresh(&format!("{name}-src")).join("m");
    write_files(&src, files);
    let done = import_dir(&mut ws, &src, None);
    let m = ws.packages().unwrap()[&done.id].manifest.clone();
    let puts = m.put.into_iter().map(|p| (p.from, p.to)).collect();
    (done.kind.describe().to_string(), puts, m.cpk_root)
}

const FACES: &str = "@livecpk/Faces/Asset/model/character/face/real/";

#[test]
fn a_face_folder_named_by_a_player_id_goes_to_the_faces_livecpk() {
    let files = [
        ("Zion Suzuki/135615/#Win/face.fpk", "f"),
        ("Zion Suzuki/135615/sourceimages/#windx11/skin.ftex", "t"),
        ("Zion Suzuki/preview.jpg", ""),
    ];
    let (kind, puts, roots) = laid_out("imp-face", &files);
    assert_eq!(kind, "Faces");
    assert_eq!(puts, [("faces/".to_string(), FACES.to_string())]);
    assert_eq!(roots, [r".\livecpk\Faces"]);
}

#[test]
fn faces_in_several_folders_import_as_one_mod() {
    let files = [
        ("Pack/Player One/101/#Win/face.fpk", "a"),
        ("Pack/Player Two/202/#Win/face.fpk", "b"),
    ];
    let (kind, puts, roots) = laid_out("imp-face-pack", &files);
    assert_eq!(kind, "Faces");
    assert_eq!(puts, [("faces/".to_string(), FACES.to_string())]);
    assert_eq!(roots, [r".\livecpk\Faces"]);
}

#[test]
fn numbered_folders_without_a_face_inside_are_no_faces() {
    let err = refused("imp-face-not", &[("Stuff/2024/notes.bin", "x")]);
    assert!(err.contains("no mod content recognised"), "{err}");
}

#[test]
fn a_stadium_built_for_one_slot_asks_for_its_team_without_an_addon_folder() {
    let (_, mut ws) = lab("imp-st-bare");
    let src = fresh("imp-st-bare-src").join("s");
    let files = [
        ("Practice Arena/Asset/model/bg/st009/scenes/a.fmdl", "m"),
        ("Practice Arena/common/bg/model/bg/tv/a.ftex", "t"),
    ];
    write_files(&src, &files);
    let err = import(&mut ws, &src, Options::default()).err().unwrap();
    assert!(matches!(err, fl_core::Error::NeedsTeam(_)), "{err}");
    let done = import_dir(&mut ws, &src, Some("103"));
    assert_eq!(done.kind.describe(), "Stadium");
    let rows = &ws.packages().unwrap()[&done.id].manifest.map_teams;
    assert_eq!(rows, &["103, 009, Practice Arena, Practice Arena"]);
}

#[test]
fn a_livecpk_with_several_stadium_slots_stays_a_livecpk() {
    let files = [
        ("Arena Pack/Asset/model/bg/st009/a.fmdl", "m"),
        ("Arena Pack/Asset/model/bg/st031/a.fmdl", "m"),
    ];
    assert_eq!(laid_out("imp-st-pack", &files).0, "Livecpk");
}

/// A zip at `path` with `files` (name, bytes).
fn zip_of(path: &Path, files: &[(&str, Vec<u8>)]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, body) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(body).unwrap();
    }
    z.finish().unwrap();
}

/// The bytes of a zip with `files`.
fn zip_bytes(name: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let path = fresh(name).join("inner.zip");
    let files: Vec<_> = files
        .iter()
        .map(|(n, b)| (*n, b.as_bytes().to_vec()))
        .collect();
    zip_of(&path, &files);
    fs::read(path).unwrap()
}

#[test]
fn an_archive_of_archives_is_opened_one_level_down() {
    let (_, mut ws) = lab("imp-nested");
    let one = zip_bytes("imp-nested-1", &[("101/#Win/face.fpk", "a")]);
    let two = zip_bytes("imp-nested-2", &[("202/#Win/face.fpk", "b")]);
    let outer = fresh("imp-nested-src").join("Facepack.zip");
    let files = [
        ("Player One.zip", one),
        ("Player Two.zip", two),
        ("readme.txt", b"hi".to_vec()),
    ];
    zip_of(&outer, &files);
    let done = import(&mut ws, &outer, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Faces");
    let dir = ws.dir.join("mods").join(&done.id);
    assert!(dir.join("faces/101/#Win/face.fpk").is_file());
    assert!(dir.join("faces/202/#Win/face.fpk").is_file());
}

#[test]
fn an_archive_beside_mod_files_is_not_opened() {
    let (_, mut ws) = lab("imp-nested-not");
    let inner = zip_bytes("imp-nested-not-1", &[("101/#Win/face.fpk", "a")]);
    let outer = fresh("imp-nested-not-src").join("Kit.zip");
    zip_of(
        &outer,
        &[
            ("Kit/common/a.dds", b"1".to_vec()),
            ("Kit/common/extra.zip", inner),
        ],
    );
    let done = import(&mut ws, &outer, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Livecpk");
    assert!(
        ws.dir
            .join("mods")
            .join(&done.id)
            .join("Kit/common/extra.zip")
            .is_file()
    );
}

#[test]
fn a_layout_whose_livecpk_touches_one_stadium_slot_still_imports_as_one_mod() {
    let files = [
        ("modules/t.lua", "x"),
        ("livecpk/Turf/common/b.bin", "x"),
        ("livecpk/Turf/Asset/model/bg/st001/a.fpk", "x"),
    ];
    let (kind, puts, _) = laid_out("layout-slot", &files);
    assert_eq!(kind, "Livecpk");
    assert_eq!(puts.len(), 2, "{puts:?}");
}

#[test]
fn a_livecpk_with_player_models_and_one_stadium_slot_stays_a_livecpk() {
    let files = [
        ("Big Patch/common/b.bin", "x"),
        ("Big Patch/Asset/model/character/face/real/1/a.bin", "x"),
        ("Big Patch/Asset/model/bg/st001/a.fpk", "x"),
    ];
    let (kind, _, _) = laid_out("patch-slot", &files);
    assert_eq!(kind, "Livecpk");
}

#[test]
fn a_facepack_with_a_folder_it_cannot_place_is_refused_whole() {
    let (_, mut ws) = lab("faces-partial");
    let src = fresh("faces-partial-src").join("Pack");
    let files = [
        ("Arsenal/1001/#Win/a.bin", "x"),
        ("Spurs/3001/#Win/a.bin", "x"),
        ("Chelsea/2001/#Win/a.bin", "x"),
        ("Chelsea/preview/a.dds", "x"),
    ];
    write_files(&src, &files);
    let err = import(&mut ws, &src, Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("Chelsea/"), "{err}");
}

#[test]
fn an_archive_of_archives_made_on_a_mac_is_opened() {
    let (_, mut ws) = lab("nested-mac");
    let inner = zip_bytes("nested-mac-1", &[("1001/#Win/a.bin", "x")]);
    let dir = fresh("nested-mac-src");
    let outer = dir.join("Pack.zip");
    let entries = [
        ("Pack/A.zip", inner),
        ("__MACOSX/Pack/._A.zip", b"mac".to_vec()),
        ("Pack/._A.zip", b"mac".to_vec()),
        ("Pack/preview.gif", b"gif".to_vec()),
    ];
    zip_of(&outer, &entries);
    let done = import(&mut ws, &outer, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Faces");
}

#[test]
fn importing_a_folder_moves_its_payload_out_of_the_source() {
    let (_, mut ws) = lab("imp-move");
    let src = fresh("imp-move-src").join("Solo");
    write_files(&src, &[("01_SMKDB_FA1.CPK", "new cpk")]);
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(src.join("01_SMKDB_FA1.CPK")).unwrap().ino()
    };
    let done = import(&mut ws, &src, Options::default()).unwrap();
    let placed = ws
        .dir
        .join("mods")
        .join(&done.id)
        .join("download")
        .join("01_smkdb_fa1.cpk");
    assert!(placed.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            fs::metadata(&placed).unwrap().ino(),
            ino,
            "the payload file was moved, not copied"
        );
    }
    assert!(!src.exists(), "the emptied source folder is removed");

    // A folder beside docs keeps its docs, while the payload is moved.
    let with_docs = fresh("imp-move-docs-src").join("Mod");
    write_files(
        &with_docs,
        &[("Mod/common/a.dds", "a"), ("Mod/readme.txt", "read me")],
    );
    import(&mut ws, &with_docs, Options::default()).unwrap();
    let mod_dir = ws.dir.join("mods/mod/Mod");
    assert!(mod_dir.join("common/a.dds").is_file());
    assert!(!with_docs.join("Mod/common/a.dds").exists());
    assert_eq!(
        fs::read_to_string(with_docs.join("Mod/readme.txt")).unwrap(),
        "read me",
        "docs stay in the source folder"
    );
}

#[test]
fn a_failed_folder_import_puts_the_moved_payload_back() {
    let (_, mut ws) = lab("imp-move-fail");
    let src = fresh("imp-move-fail-src");
    let dir = src.join("Closs");
    write_files(&dir, &[("Closs/ags/sound/t.acb", "a")]);
    let manifest = src.join("bad.toml");
    fs::write(
        &manifest,
        "[[put]]\nfrom = \"nope/\"\nto = \"@livecpk/Closs/\"\n",
    )
    .unwrap();
    let err = import(&mut ws, &dir, with(&manifest)).err().unwrap();
    assert!(err.to_string().contains("matches no file"), "{err}");
    assert_eq!(
        fs::read(dir.join("Closs/ags/sound/t.acb")).unwrap(),
        b"a",
        "the source folder is intact after a failed import"
    );
    assert!(!ws.dir.join("mods/closs").exists());
}

#[test]
fn many_numbered_folders_are_listed_once_each() {
    let (_, mut ws) = lab("faces-many");
    let src = fresh("faces-many-src").join("Pack");
    for n in 0..3000 {
        fs::create_dir_all(src.join(format!("{}", 1_000_000 + n))).unwrap();
    }
    write_files(&src, &[("9999999/#Win/a.bin", "x")]);
    let started = std::time::Instant::now();
    import(&mut ws, &src, Options::default()).unwrap();
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}
