//! Kits: a team's kit folder is imported with its kit map row, the map is a managed document,
//! and a workspace of format 2 takes the map's text when it is opened.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use fl_core::import::{Options, import};
use fl_core::workspace::Workspace;

const MAP: &str = "SiderAddons/content/kits/map.txt";
const STOCK: &str = "# SP Football life\r\n# teams map\r\n\r\n# end of map";

/// A copy of the fixture game with the stock kit map, and a workspace on it.
fn lab_with_map(name: &str) -> (PathBuf, Workspace) {
    let root = fresh(name);
    let game = root.join("game");
    copy_dir(&fixtures().join("fl27-game"), &game);
    write_files(&game, &[(MAP, STOCK)]);
    let ws = Workspace::init(&root.join("fl-modman"), &game, None).unwrap();
    (game, ws)
}

/// The kit folder of a team: its order files and one kit with the textures of team `id`.
fn kit(team: &str, id: &str) -> Vec<(String, &'static str)> {
    let file = |f: &str| (format!("{team}/{f}"), "x");
    let shirt = format!("p1/u{id}p1.ftex");
    vec![
        file("order.ini"),
        file("gk_order.ini"),
        file(&shirt),
        file("p1/config.txt"),
    ]
}

fn source(name: &str, files: &[(String, &str)]) -> PathBuf {
    let src = fresh(&format!("{name}-src")).join("Kits");
    let files: Vec<(&str, &str)> = files.iter().map(|(f, b)| (f.as_str(), *b)).collect();
    write_files(&src, &files);
    src
}

fn rows(ws: &Workspace, id: &str) -> Vec<String> {
    ws.packages().unwrap()[id].manifest.kit_map.clone()
}

#[test]
fn a_team_folder_is_imported_with_its_row_and_a_plain_folder_name() {
    let (game, mut ws) = lab_with_map("kits-one");
    let src = source("kits-one", &kit("Fenerbahçe", "0197"));
    let done = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Kits");
    assert_eq!(rows(&ws, &done.id), ["197, \"Fenerbah_e\""]);
    assert_eq!(done.kit_map, rows(&ws, &done.id));
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let kits = game.join("SiderAddons/content/kits");
    assert!(kits.join("Fenerbah_e/p1/u0197p1.ftex").is_file());
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, format!("{STOCK}\r\n197, \"Fenerbah_e\""));
    // Switched off, the map is the stock one again, byte for byte.
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    ws.apply(&[], "off", true, true).unwrap();
    assert_eq!(fs::read_to_string(game.join(MAP)).unwrap(), STOCK);
    assert!(!kits.join("Fenerbah_e").exists());
}

#[test]
fn a_league_of_team_folders_is_one_mod_and_leaves_the_packs_own_map_out() {
    let (_, mut ws) = lab_with_map("kits-pack");
    let mut files = Vec::new();
    for (team, id) in [("Arsenal", "0101"), ("Chelsea", "0102")] {
        let inside = kit(team, id).into_iter();
        files.extend(inside.map(|(f, b)| (format!("content/kits/Premier League/{f}"), b)));
    }
    files.push((
        "content/kits/map.txt".into(),
        "101, \"Premier League\\Arsenal\"",
    ));
    files.push(("content/kits/config.txt".into(), "x"));
    let src = source("kits-pack", &files);
    let done = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Kits");
    assert_eq!(
        rows(&ws, &done.id),
        ["101, \"Arsenal\"", "102, \"Chelsea\""]
    );
    assert!(
        done.files
            .iter()
            .all(|f| !f.ends_with("map.txt") && !f.ends_with("kits/config.txt"))
    );
}

#[test]
fn kits_without_a_team_id_in_their_names_ask_for_the_team() {
    let (_, mut ws) = lab_with_map("kits-ask");
    let files = [
        ("Mystery FC/order.ini".to_string(), "x"),
        ("Mystery FC/p1/shirt.ftex".into(), "x"),
    ];
    let src = source("kits-ask", &files);
    let err = import(&mut ws, &src, Options::default()).err().unwrap();
    assert!(err.to_string().contains("pass --team <id>"), "{err}");
    let team = Options {
        team: Some("4365"),
        ..Default::default()
    };
    let done = import(&mut ws, &src, team).unwrap();
    assert_eq!(rows(&ws, &done.id), ["4365, \"Mystery FC\""]);
}

#[test]
fn the_last_kit_mod_of_a_team_replaces_the_rows_of_that_team() {
    let (game, mut ws) = lab_with_map("kits-two");
    fs::write(game.join(MAP), "x").unwrap();
    drop(ws);
    // A game whose map already names team 197.
    let root = fresh("kits-two-b");
    let game = root.join("game");
    copy_dir(&fixtures().join("fl27-game"), &game);
    write_files(&game, &[(MAP, "197, \"Old\\Fener\"\r\n# end\r\n")]);
    ws = Workspace::init(&root.join("fl-modman"), &game, None).unwrap();
    let src = source("kits-two", &kit("Fener", "0197"));
    import(&mut ws, &src, Options::default()).unwrap();
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, "197, \"Fener\"\r\n# end\r\n");
}

/// Turns the workspace at `dir` into what format 2 wrote: no text of the kit map.
fn as_format_2(dir: &Path) {
    let state = fs::read_to_string(dir.join("state.toml")).unwrap();
    assert!(state.contains("format = 3"), "{state}");
    fs::write(
        dir.join("state.toml"),
        state.replace("format = 3", "format = 2"),
    )
    .unwrap();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("base-")
        {
            let mut base: serde_json::Value =
                serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
            assert!(base["docs"].as_object_mut().unwrap().remove(MAP).is_some());
            fs::write(&p, serde_json::to_vec_pretty(&base).unwrap()).unwrap();
        }
    }
}

#[test]
fn a_format_2_workspace_takes_the_kit_maps_text_when_opened() {
    let (game, ws) = lab_with_map("kits-migrate");
    let dir = ws.dir.clone();
    let id = ws.base().unwrap().id;
    drop(ws);
    as_format_2(&dir);
    let mut ws = Workspace::open(&dir).unwrap();
    let base = ws.base().unwrap();
    assert_eq!((ws.state.format, base.id), (3, id));
    assert_eq!(base.docs[MAP].text, STOCK);
    assert!(dir.join("backup-format2/state.toml").is_file());
    let src = source("kits-migrate", &kit("Fener", "0197"));
    import(&mut ws, &src, Options::default()).unwrap();
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, format!("{STOCK}\r\n197, \"Fener\""));
}

#[test]
fn a_kit_map_that_changed_before_the_migration_stays_a_plain_file() {
    let (game, ws) = lab_with_map("kits-changed");
    let dir = ws.dir.clone();
    drop(ws);
    as_format_2(&dir);
    fs::write(game.join(MAP), "5, \"Mine\"\r\n").unwrap();
    let mut ws = Workspace::open(&dir).unwrap();
    assert!(!ws.base().unwrap().docs.contains_key(MAP));
    let src = source("kits-changed", &kit("Fener", "0197"));
    let err = import(&mut ws, &src, Options::default()).err().unwrap();
    let err = err.to_string();
    assert!(
        err.contains("kits cannot be installed in this workspace"),
        "{err}"
    );
    assert_eq!(
        fs::read_to_string(game.join(MAP)).unwrap(),
        "5, \"Mine\"\r\n"
    );
}

#[test]
fn a_kit_map_row_cannot_point_outside_the_kit_folder() {
    let (_, mut ws) = lab_with_map("kits-row");
    let manifest = fresh("kits-row-m").join("mod.toml");
    let toml = "name = \"K\"\nkit_map = ['197, \"..\\..\\modules\"']\n[[put]]\nfrom = \"kits/\"\nto = \"@kits/K/\"\n";
    fs::write(&manifest, toml).unwrap();
    let src = source("kits-row", &kit("Fener", "0197"));
    let opt = Options {
        manifest: Some(&manifest),
        ..Default::default()
    };
    let err = import(&mut ws, &src, opt).err().unwrap().to_string();
    assert!(err.contains("must be inside the kit folder"), "{err}");
}
