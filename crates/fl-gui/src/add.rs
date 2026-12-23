//! Add mod (grilling Q4): browse to an archive or folder → import → preview (root, type, files,
//! conflicts) → keep (back to the same folder, to add the next) or discard. Ambiguous roots are picked from the candidates (a folder or archive with no mod content stays in the browser with the reason on the banner); a stadium
//! asks its team from the names in the base's `map_teams.txt` (or an id on the numeric picker).
//! Nothing reaches the game until Apply.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{RichText, Ui};
use fl_core::Error;
use fl_core::catalog::Catalog;
use fl_core::codec::map_teams::{MapTeams, Team};
use fl_core::error::input;
use fl_core::import::{Imported, Options, import};
use fl_core::kinds::Kind;
use fl_core::manifest::Package;

use crate::app::{App, Cache, home};
use crate::input::Action;
use crate::ui::{self, Row};
use crate::widgets::{Browser, NumPicker};

pub enum Stage {
    Browse,
    Roots(Vec<(String, Kind)>),
    /// A stadium's team, from the names in the base rows' comments.
    Teams(Vec<Team>),
    /// A stadium's team id, typed.
    Team(NumPicker),
    Preview(Box<Imported>),
}

pub struct Add {
    pub stage: Stage,
    browser: Browser,
    src: Option<PathBuf>,
    /// The roots picked (empty: detect).
    roots: Vec<String>,
}

impl Default for Add {
    fn default() -> Self {
        let downloads = home().join("Downloads");
        let default = if downloads.is_dir() {
            downloads
        } else {
            home()
        };
        let start = crate::theme::saved_folder().unwrap_or(default);
        Add {
            stage: Stage::Browse,
            browser: Browser::new(&start, true),
            src: None,
            roots: Vec::new(),
        }
    }
}

/// The team question of a stadium: the named teams of the base, else the id picker.
pub fn team_stage(cache: Option<&Cache>) -> Stage {
    let doc = cache.and_then(|c| c.base.docs.get(&c.t.map_teams));
    let teams = doc.map(|d| MapTeams::parse(&d.text).teams());
    match teams.filter(|t| !t.is_empty()) {
        Some(t) => Stage::Teams(t),
        None => Stage::Team(NumPicker::new(5, 0)),
    }
}

/// Whether the roots can import as one mod: none nested, and parts of a mod or a livecpk pack.
fn can_combine(roots: &[(String, Kind)]) -> bool {
    let inside = |a: &str, b: &str| a == "." || b.starts_with(&format!("{a}/"));
    let distinct = |key: fn(&(String, Kind)) -> String| {
        let keys: std::collections::BTreeSet<_> = roots.iter().map(key).collect();
        keys.len() == roots.len()
    };
    let name = |r: &(String, Kind)| r.0.rsplit('/').next().unwrap_or_default().to_lowercase();
    let nested = roots
        .iter()
        .any(|a| roots.iter().any(|b| inside(&a.0, &b.0)));
    let pack = same_kind(roots) && roots[0].1.describe() == "Livecpk" && distinct(name);
    roots.len() > 1 && !nested && (distinct(|r| r.1.describe().into()) || pack)
}

/// Whether every root is of one kind: a pack or variants, not the parts of one mod.
fn same_kind(roots: &[(String, Kind)]) -> bool {
    roots
        .iter()
        .all(|r| r.1.describe() == roots[0].1.describe())
}

fn start(app: &mut App, team: Option<String>) {
    let (Some(src), roots) = (app.add.src.clone(), app.add.roots.clone()) else {
        return;
    };
    app.with_ws("Importing…", move |ws| {
        let roots: Vec<&str> = roots.iter().map(String::as_str).collect();
        let (team, roots) = (team.as_deref(), roots.as_slice());
        let opt = Options {
            team,
            roots,
            catalog: Some(&Catalog::builtin),
            ..Default::default()
        };
        let m = import(ws, &src, opt).map_err(|e| short_error(e, &src))?;
        let pkg = Package::load(&ws.dir.join("mods").join(&m.id), &ws.t)?;
        Ok(Box::new(move |app: &mut App| {
            if let Some(c) = &mut app.cache {
                Arc::make_mut(c).pkgs.insert(m.id.clone(), pkg);
            }
            app.add.stage = Stage::Preview(Box::new(m));
        }))
    });
}

/// `e` with the source path cut to its file name: the banner shows no user folder.
fn short_error(e: Error, src: &Path) -> Error {
    match e {
        Error::AmbiguousRoot(_) | Error::NeedsTeam | Error::Drift(_) => e,
        e => {
            let name = src.file_name().unwrap_or(src.as_os_str()).to_string_lossy();
            input(e.to_string().replace(&src.display().to_string(), &name))
        }
    }
}

/// Shows the imported mod; Some(true) to keep it, Some(false) to discard it.
fn preview(app: &mut App, ui: &mut Ui, m: &Imported) -> Option<bool> {
    ui.heading(format!("Imported {}", m.id));
    let conflicts: Vec<String> = m.conflicts.iter().map(ToString::to_string).collect();
    let labels = ["Discard", "Keep"];
    let split = ui::Split::new(ui, &labels);
    // Its own scroll position per mod: neither the file browser's nor the last preview's.
    let body = |ui: &mut Ui| {
        ui.push_id(("preview", &m.id), |ui| {
            split.body(ui, |ui| {
                // First on the screen: the cards below can run past its bottom edge.
                let head =
                    |text: String, color| RichText::new(text).size(ui::BODY).strong().color(color);
                let notice = m.notice();
                if let Some((first, rest)) = notice.split_first() {
                    ui.label(head(format!("⚠ {first}"), ui::WARNING));
                    ui.label(
                        "If the game does not start: switch it off in My mods, then Apply changes.",
                    );
                    let (more, tied): (Vec<_>, Vec<_>) =
                        rest.iter().partition(|n| n.ends_with(" more"));
                    tied.iter().for_each(|n| ui::badge(ui, n));
                    more.iter().for_each(|n| drop(ui.weak(n.as_str())));
                } else if m.release.is_some() {
                    ui.label(head("fl-modman knows this file".into(), ui::ON));
                }
                ui::card(ui, "Preview", |ui| {
                    let (n, kind) = (m.files.len().to_string(), format!("{:?}", m.kind));
                    let known = m.release.as_ref();
                    let known = known.map(|r| format!("{} {}", r.name, r.version));
                    let known = known.iter().map(|k| ("Mod", k));
                    for (k, v) in known.chain([("Type", &kind), ("Root", &m.root), ("Files", &n)]) {
                        Row::new(k, v).show(ui, |_| {});
                    }
                    Row::new("Conflicts", conflicts.len().to_string()).show(ui, |_| {});
                    conflicts.iter().for_each(|c| ui::badge(ui, c));
                    ui.weak("Enabled at the bottom of the list (it wins).");
                });
                ui::card(ui, "Files", |ui| {
                    m.files.iter().take(100).for_each(|f| drop(ui.weak(f)));
                });
            })
        })
    };
    body(ui);
    let pressed = split.actions(ui, &mut app.nav, &labels);
    pressed.map(|i| i == 1)
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let editing = matches!(&app.add.stage, Stage::Team(p) if p.editing);
    let browsing = matches!(app.add.stage, Stage::Browse);
    let cancel = !browsing && !editing && app.nav.take(Action::Back);
    match std::mem::replace(&mut app.add.stage, Stage::Browse) {
        Stage::Browse => {
            ui.heading("Pick an archive (zip, 7z, rar) or a mod folder");
            let picked = app
                .add
                .browser
                .ui(ui, &mut app.nav, false, "Import this folder");
            if let Some(Some(src)) = picked {
                crate::theme::save_folder(&app.add.browser.dir);
                (app.add.src, app.add.roots) = (Some(src), Vec::new());
                start(app, None);
            }
        }
        _ if cancel => app.nav.reset(),
        Stage::Roots(roots) => {
            ui.heading("Where is the mod inside the archive?");
            let mut picked = None;
            ui::body(ui, |ui| {
                ui::card(ui, "Several folders look like a mod root", |ui| {
                    if can_combine(&roots) {
                        let all = roots.iter().map(|r| r.0.clone()).collect();
                        let kinds: Vec<String> =
                            roots.iter().map(|r| format!("{:?}", r.1)).collect();
                        let label =
                            ["Both (one mod)", "All (one mod)"][usize::from(roots.len() > 2)];
                        let detail = match same_kind(&roots) {
                            true => "a pack: install every folder; for variants pick one below",
                            false => &kinds.join(" + "),
                        };
                        if Row::new(label, detail).nav(ui, &mut app.nav) {
                            picked = Some(all);
                        }
                    }
                    for (root, kind) in &roots {
                        if Row::new(root, format!("{kind:?}")).nav(ui, &mut app.nav) {
                            picked = Some(vec![root.clone()]);
                        }
                    }
                })
            });
            match picked {
                Some(r) => {
                    app.add.roots = r;
                    start(app, None);
                }
                None => app.add.stage = Stage::Roots(roots),
            }
        }
        Stage::Teams(teams) => {
            ui.heading("This is a stadium: which team plays there?");
            let mut picked = None;
            ui::body(ui, |ui| {
                ui::card(ui, "Teams in map_teams.txt", |ui| {
                    let typed = Row::new("Type a team id", "a team not in the list");
                    if typed.nav(ui, &mut app.nav) {
                        picked = Some(None);
                    }
                    for t in &teams {
                        let label = format!("{} ({}) - {}", t.name, t.id, t.stadium);
                        if Row::new(label, "").nav(ui, &mut app.nav) {
                            picked = Some(Some(t.id.clone()));
                        }
                    }
                })
            });
            match picked {
                Some(Some(id)) => start(app, Some(id)),
                Some(None) => {
                    app.add.stage = Stage::Team(NumPicker::new(5, 0));
                    app.nav.reset();
                }
                None => app.add.stage = Stage::Teams(teams),
            }
        }
        Stage::Team(mut picker) => {
            ui.heading("This is a stadium: which team plays there?");
            ui::body(ui, |ui| {
                ui::card(ui, "Team id (as in map_teams.txt)", |ui| {
                    picker.ui(ui, &mut app.nav);
                })
            });
            let label = format!("Import for team {}", picker.value());
            if ui::actions(ui, &mut app.nav, &[&label]).is_some() {
                let team = picker.value();
                start(app, Some(team.to_string()));
            } else {
                app.add.stage = Stage::Team(picker);
            }
        }
        Stage::Preview(m) => match preview(app, ui, &m) {
            // Stay in the same folder: mods are often added several in a row.
            // The focus returns to the archive just imported, never to the action column, where
            // Enter would import the whole folder. egui's own keyboard focus is dropped too: Enter
            // clicks the button egui focuses, and the next screen's column may reuse its id.
            Some(true) => {
                app.nav.reset();
                let name = app.add.src.as_ref().and_then(|s| s.file_name());
                if let Some(i) = name.and_then(|n| app.add.browser.index_of(n)) {
                    app.nav.set_focus(i);
                }
                ui.memory_mut(|m| m.focused().map(|id| m.surrender_focus(id)));
                app.info(format!("Added {}.", m.id));
            }
            Some(false) => {
                let id = m.id.clone();
                app.with_ws("Discarding…", move |ws| {
                    ws.state.disabled.insert(id.clone());
                    ws.remove(&id)?;
                    Ok(Box::new(move |app: &mut App| {
                        if let Some(c) = &mut app.cache {
                            Arc::make_mut(c).pkgs.remove(&id);
                        }
                        app.add.stage = Stage::Browse;
                        app.info(format!("Discarded {id}."));
                    }))
                });
            }
            None => app.add.stage = Stage::Preview(m),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fl_core::kinds::KINDS;

    #[test]
    fn an_import_error_names_the_file_not_its_folder() {
        let src = Path::new("/games/mods/Kits.rar");
        let e = input(format!("{}: the archive has a password", src.display()));
        assert_eq!(
            short_error(e, src).to_string(),
            "Kits.rar: the archive has a password"
        );
        assert!(matches!(
            short_error(Error::NeedsTeam, src),
            Error::NeedsTeam
        ));
    }

    #[test]
    fn all_is_offered_for_parts_of_a_mod_and_for_livecpk_packs() {
        let (cpk, lua) = (KINDS[0], KINDS[1]);
        let r = |p: &str, k| (p.to_string(), k);
        assert!(can_combine(&[r("e/livecpk/e", cpk), r("e/modules", lua)]));
        assert!(can_combine(&[r("A", cpk), r("B", cpk)]), "a pack");
        assert!(
            !can_combine(&[r("EN/menu", lua), r("FR/menu2", lua)]),
            "lua"
        );
        assert!(
            !can_combine(&[r("EN/Menu", cpk), r("FR/Menu", cpk)]),
            "same name"
        );
        assert!(!can_combine(&[r("e", cpk), r("e/modules", lua)]), "nested");
        assert!(
            !can_combine(&[r(".", cpk), r("modules", lua)]),
            "top holds all"
        );
        assert!(!can_combine(&[r("e/modules", lua)]));
        assert!(same_kind(&[r("A", cpk), r("B", cpk)]) && !same_kind(&[r("A", cpk), r("m", lua)]));
    }
}
