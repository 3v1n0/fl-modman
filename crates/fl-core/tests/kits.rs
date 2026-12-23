//! Kits: import with the kit map row, the map as a managed document, the step from format 2.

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
    let src = fresh(&format!("{name}-src")).join(name);
    let files: Vec<(&str, &str)> = files.iter().map(|(f, b)| (f.as_str(), *b)).collect();
    write_files(&src, &files);
    src
}

fn rows(ws: &Workspace, id: &str) -> Vec<String> {
    ws.packages().unwrap()[id].manifest.kit_map.clone()
}

#[test]
fn a_team_folder_is_imported_with_its_row_under_a_name_the_game_reads() {
    let (game, mut ws) = lab_with_map("kits-one");
    let src = source("kits-one", &kit("Fenerbahçe", "0197"));
    let done = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Kits");
    assert_eq!(rows(&ws, &done.id), ["197, \"team 197\""]);
    assert_eq!(done.kit_map, rows(&ws, &done.id));
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let kits = game.join("SiderAddons/content/kits");
    assert!(kits.join("team 197/p1/u0197p1.ftex").is_file());
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, format!("{STOCK}\r\n197, \"team 197\""));
    // Switched off, the map is the stock one again, byte for byte.
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    ws.apply(&[], "off", true, true).unwrap();
    assert_eq!(fs::read_to_string(game.join(MAP)).unwrap(), STOCK);
    assert!(!kits.join("team 197").exists());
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
    assert!(matches!(err, fl_core::Error::NeedsKitTeam(_)), "{err}");
    let team = Options {
        team: Some("4365"),
        ..Default::default()
    };
    let done = import(&mut ws, &src, team).unwrap();
    assert_eq!(rows(&ws, &done.id), ["4365, \"Mystery FC\""]);
}

/// A workspace on a game whose kit map already names team 197.
fn lab_with_a_row(name: &str) -> (PathBuf, Workspace) {
    let root = fresh(name);
    let game = root.join("game");
    copy_dir(&fixtures().join("fl27-game"), &game);
    write_files(&game, &[(MAP, "197, \"Old\\Fener\"\r\n# end\r\n")]);
    let ws = Workspace::init(&root.join("fl-modman"), &game, None).unwrap();
    (game, ws)
}

#[test]
fn a_kit_mod_replaces_the_base_row_of_its_team() {
    let (game, mut ws) = lab_with_a_row("kits-base-row");
    let src = source("kits-base-row", &kit("Fener", "0197"));
    import(&mut ws, &src, Options::default()).unwrap();
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, "197, \"Fener\"\r\n# end\r\n");
}

#[test]
fn the_last_of_two_kit_mods_of_a_team_wins_and_the_clash_is_reported() {
    let (game, mut ws) = lab_with_a_row("kits-two");
    let first = source("kits-two-a", &kit("Fener", "0197"));
    import(&mut ws, &first, Options::default()).unwrap();
    let second = source("kits-two-b", &kit("Fener 2027", "0197"));
    let done = import(&mut ws, &second, Options::default()).unwrap();
    let clash: Vec<&String> = done.conflicts.iter().flat_map(|c| &c.items).collect();
    assert!(clash.iter().any(|i| *i == "kit_map team 197"), "{clash:?}");
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, "197, \"Fener 2027\"\r\n# end\r\n");
}

#[test]
fn two_teams_with_names_the_game_cannot_read_get_a_folder_each() {
    let (_, mut ws) = lab_with_map("kits-names");
    let mut files = kit("Зенит", "0301");
    files.extend(kit("Рубин", "0302"));
    let src = source("kits-names", &files);
    let done = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(
        rows(&ws, &done.id),
        ["301, \"team 301\"", "302, \"team 302\""]
    );
}

/// A mod as older versions imported a kit server pack: it puts its own kit map.
fn legacy_pack(name: &str) -> PathBuf {
    let src = fresh(&format!("{name}-src")).join("Pack");
    let files = [
        ("modules/k.lua", "return {}"),
        ("content/kits/map.txt", "101, \"EPL\\Arsenal\"\r\n"),
        ("content/kits/EPL/Arsenal/order.ini", "x"),
        ("content/kits/EPL/Arsenal/p1/u0101p1.ftex", "x"),
    ];
    write_files(&src, &files);
    src
}

#[test]
fn a_pack_with_a_module_and_its_own_kit_map_still_imports_and_applies_whole() {
    let (game, mut ws) = lab_with_map("kits-legacy");
    let done = import(&mut ws, &legacy_pack("kits-legacy"), Options::default()).unwrap();
    assert_eq!(done.files.len(), 4, "{:?}", done.files);
    let list = ws.enabled();
    ws.apply(&list, "pack", true, true).unwrap();
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, "101, \"EPL\\Arsenal\"\r\n");
    // A kit mod with a row cannot share the map with it; switched off, the stock map is back.
    let src = source("kits-legacy-b", &kit("Fener", "0197"));
    let err = import(&mut ws, &src, Options::default()).err().unwrap();
    let err = err.to_string();
    assert!(err.contains("installs its own kit map"), "{err}");
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    ws.apply(&[], "off", true, true).unwrap();
    assert_eq!(fs::read_to_string(game.join(MAP)).unwrap(), STOCK);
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
            base["files"][MAP].as_object_mut().unwrap().remove("b3");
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
fn a_migrated_workspace_plans_nothing_and_leaves_a_later_edit_of_the_map_alone() {
    let (game, ws) = lab_with_map("kits-quiet");
    let dir = ws.dir.clone();
    drop(ws);
    as_format_2(&dir);
    let mut ws = Workspace::open(&dir).unwrap();
    let fresh_base = ws.base().unwrap();
    assert!(
        !fresh_base.files[MAP].b3.is_empty(),
        "a document's hash is known"
    );
    ws.apply(&[], "nothing", true, true).unwrap();
    assert_eq!(fs::read_to_string(game.join(MAP)).unwrap(), STOCK);
    fs::write(game.join(MAP), "5, \"Mine\"\r\n").unwrap();
    let mut ws = Workspace::open(&dir).unwrap();
    ws.apply(&[], "again", true, true).unwrap();
    assert_eq!(
        fs::read_to_string(game.join(MAP)).unwrap(),
        "5, \"Mine\"\r\n"
    );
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
        err.contains("run accept-drift to take it as it is now"),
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

#[test]
fn a_kit_folder_named_like_the_map_gets_another_name() {
    let (_, mut ws) = lab_with_map("kits-mapname");
    let src = source("kits-mapname", &kit("map.txt", "0197"));
    let done = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(rows(&ws, &done.id), ["197, \"team 197\""]);
}

#[test]
fn a_map_the_player_made_after_init_is_left_alone_without_kit_mods() {
    let (game, mut ws) = lab("kits-own-map");
    write_files(&game, &[(MAP, "7, \"Mine\"\r\n")]);
    ws.apply(&[], "nothing", true, true).unwrap();
    assert_eq!(
        fs::read_to_string(game.join(MAP)).unwrap(),
        "7, \"Mine\"\r\n"
    );
}

#[test]
fn accept_drift_takes_a_kit_map_that_changed_before_the_migration() {
    let (game, ws) = lab_with_map("kits-accept");
    let dir = ws.dir.clone();
    drop(ws);
    as_format_2(&dir);
    fs::write(game.join(MAP), "5, \"Mine\"\r\n").unwrap();
    let mut ws = Workspace::open(&dir).unwrap();
    ws.accept_drift().unwrap();
    let src = source("kits-accept", &kit("Fener", "0197"));
    import(&mut ws, &src, Options::default()).unwrap();
    let list = ws.enabled();
    ws.apply(&list, "kits", true, true).unwrap();
    let map = fs::read_to_string(game.join(MAP)).unwrap();
    assert_eq!(map, "5, \"Mine\"\r\n197, \"Fener\"\r\n");
}

#[test]
fn a_format_2_workspace_is_not_migrated_while_its_game_is_away() {
    let (game, ws) = lab_with_map("kits-away");
    let dir = ws.dir.clone();
    drop(ws);
    as_format_2(&dir);
    let away = game.with_extension("away");
    fs::rename(&game, &away).unwrap();
    let err = Workspace::open(&dir).err().unwrap().to_string();
    assert!(err.contains("the game folder is not reachable"), "{err}");
    assert!(
        !dir.join("backup-format2").exists(),
        "a refused open leaves no backup"
    );
    fs::rename(&away, &game).unwrap();
    let ws = Workspace::open(&dir).unwrap();
    assert_eq!(ws.base().unwrap().docs[MAP].text, STOCK);
}

#[test]
fn a_folder_with_an_order_file_and_other_mod_files_is_no_kit_folder() {
    let (_, mut ws) = lab_with_map("kits-not");
    let src = fresh("kits-not-src").join("Tool");
    write_files(
        &src,
        &[("order.ini", "x"), ("data/a.bin", "x"), ("tool.dll", "x")],
    );
    let done = import(&mut ws, &src, Options::default()).unwrap();
    assert_eq!(done.kind.describe(), "Loose");
}

#[test]
fn restore_never_deletes_a_map_the_player_made() {
    let (game, mut ws) = lab("kits-theirs");
    write_files(&game, &[(MAP, "7, \"Mine\"\r\n")]);
    let src = source("kits-theirs", &kit("Fener", "0197"));
    import(&mut ws, &src, Options::default()).unwrap();
    ws.restore().unwrap();
    assert_eq!(
        fs::read_to_string(game.join(MAP)).unwrap(),
        "7, \"Mine\"\r\n"
    );
}

/// A format 2 workspace with `pack` (it puts or hides the kit map) applied, then a game update.
fn updated_with(name: &str, pack: &Path, manifest: Option<&Path>) -> (PathBuf, Workspace) {
    let (game, mut ws) = lab_with_map(name);
    let opt = Options {
        manifest,
        ..Default::default()
    };
    import(&mut ws, pack, opt).unwrap();
    let list = ws.enabled();
    ws.apply(&list, "pack", true, true).unwrap();
    let dir = ws.dir.clone();
    drop(ws);
    as_format_2(&dir);
    fs::write(game.join("FL_2027.exe"), "updated").unwrap();
    (game, Workspace::open(&dir).unwrap())
}

#[test]
fn accept_drift_keeps_the_stock_map_under_a_mod_that_replaced_it() {
    let (game, mut ws) = updated_with("kits-ad-put", &legacy_pack("kits-ad-put"), None);
    ws.accept_drift().unwrap();
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    ws.apply(&[], "off", true, true).unwrap();
    assert_eq!(fs::read_to_string(game.join(MAP)).unwrap(), STOCK);
}

#[test]
fn accept_drift_works_under_a_mod_that_hides_the_map() {
    let manifest = fresh("kits-ad-hide-m").join("mod.toml");
    let toml = "name = \"H\"\nhide = [\"@sider/content/kits/map.txt\"]\n[[put]]\nfrom = \"modules/\"\nto = \"@modules/\"\n";
    fs::write(&manifest, toml).unwrap();
    let src = fresh("kits-ad-hide-src").join("H");
    write_files(&src, &[("k.lua", "return {}")]);
    let (game, mut ws) = updated_with("kits-ad-hide", &src, Some(&manifest));
    ws.accept_drift().unwrap();
    ws.state.disabled = ws.state.mods.iter().cloned().collect();
    ws.apply(&[], "off", true, true).unwrap();
    assert_eq!(fs::read_to_string(game.join(MAP)).unwrap(), STOCK);
}
