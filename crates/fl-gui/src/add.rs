//! Add mod (grilling Q4): browse to an archive or folder → import → preview (root, type, files,
//! conflicts) → keep (back to the same folder, to add the next) or discard. Ambiguous roots are picked from the candidates (a folder or archive with no mod content stays in the browser with the reason on the banner); a stadium
//! asks its team from the names in the base's `map_teams.txt` (or an id on the numeric picker).
//! Nothing reaches the game until Apply.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{RichText, Ui};
use std::collections::BTreeSet;

use fl_core::Choice;
use fl_core::Error;
use fl_core::catalog::Catalog;
use fl_core::codec::map_teams::{MapTeams, Team, known};
use fl_core::error::input;
use fl_core::import::{Imported, Options, import, printable};
use fl_core::manifest::Package;

use crate::app::{App, Cache, home};
use crate::input::Action;
use crate::ui::{self, Row};
use crate::widgets::{Browser, NumPicker};

pub enum Stage {
    Browse,
    Roots(Vec<Choice>),
    /// A stadium's team: those its name points at, then the teams of the base rows or of a league.
    Teams {
        suggested: Vec<Team>,
        others: Vec<Team>,
    },
    /// The leagues of the team table: one opens its teams.
    Leagues,
    /// A stadium's team id, typed.
    Team(NumPicker),
    /// The stadium slot, typed, for a team id that has no row to take it from.
    Slot(String, NumPicker),
    Preview(Box<Imported>),
}

/// What a row of the team list picks: a team id, or another way to choose.
enum Pick {
    Team(String),
    Leagues,
    Typed,
}

pub struct Add {
    pub stage: Stage,
    browser: Browser,
    src: Option<PathBuf>,
    /// The roots picked (empty: detect).
    roots: Vec<String>,
    /// The team question is about kits, not a stadium.
    pub kits: bool,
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
            kits: false,
        }
    }
}

/// The team question of a stadium: the suggested teams, then the named teams of the base.
pub fn team_stage(cache: Option<&Cache>, likely: Vec<Team>) -> Stage {
    let doc = cache.and_then(|c| c.base.docs.get(&c.t.map_teams));
    let teams = doc.map(|d| MapTeams::parse(&d.text).teams());
    let mut teams = teams.unwrap_or_default();
    teams.retain(|t| !likely.contains(t));
    Stage::Teams {
        suggested: likely,
        others: teams,
    }
}

fn team_question(kits: bool) -> &'static str {
    match kits {
        true => "These are kits: which team wears them?",
        false => "This is a stadium: which team plays there?",
    }
}

/// The slot question of a stadium whose team `id` has no base row.
pub fn slot_stage(id: String) -> Stage {
    Stage::Slot(id, NumPicker::new(3, 1))
}

/// Whether the choices can import as one mod: no variants, none nested, parts or a livecpk pack.
fn can_combine(choices: &[Choice]) -> bool {
    let inside = |a: &str, b: &str| a == "." || b.starts_with(&format!("{a}/"));
    let distinct = |v: Vec<String>| v.iter().collect::<BTreeSet<_>>().len() == v.len();
    let name = |c: &Choice| c.root.rsplit('/').next().unwrap_or_default().to_lowercase();
    let nested = |a: &Choice| choices.iter().any(|b| inside(&a.root, &b.root));
    let names = distinct(choices.iter().map(name).collect());
    let pack = same_kind(choices) && choices[0].kinds == ["Livecpk"] && names;
    let free = !choices.iter().any(|c| c.variant || nested(c));
    // Parts of one mod: no kind comes twice.
    let kinds = choices.iter().flat_map(|c| &c.kinds).map(|k| k.to_string());
    let parts = distinct(kinds.collect());
    choices.len() > 1 && free && (parts || pack)
}

/// Whether every choice is of one kind: a pack or variants, not the parts of one mod.
fn same_kind(choices: &[Choice]) -> bool {
    choices.iter().all(|c| c.kinds == choices[0].kinds)
}

/// What a choice's row says beside its folder: its kinds, and that it is a variant.
fn detail(c: &Choice) -> String {
    let kinds = c.kinds.join(" + ");
    match c.variant {
        true => format!("{kinds}, replaces the same files as another: pick one"),
        false => kinds,
    }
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
        Error::AmbiguousRoot { .. } | Error::NeedsTeam(_) | Error::NeedsSlot(_) => e,
        Error::NeedsKitTeam(_) => e,
        Error::Drift(_) => e,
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
    let editing = matches!(&app.add.stage, Stage::Team(p) | Stage::Slot(_, p) if p.editing);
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
                        let all = roots.iter().map(|c| c.root.clone()).collect();
                        let kinds: Vec<String> =
                            roots.iter().map(|c| c.kinds.join(" + ")).collect();
                        let label =
                            ["Both (one mod)", "All (one mod)"][usize::from(roots.len() > 2)];
                        let detail = match same_kind(&roots) {
                            true => "a pack: install every folder",
                            false => &kinds.join(" + "),
                        };
                        if Row::new(label, detail).nav(ui, &mut app.nav) {
                            picked = Some(all);
                        }
                    }
                    for c in &roots {
                        if Row::new(printable(&c.root), detail(c)).nav(ui, &mut app.nav) {
                            picked = Some(vec![c.root.clone()]);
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
        Stage::Teams { suggested, others } => {
            ui.heading(team_question(app.add.kits));
            let row = |t: &Team, detail| {
                let label = format!("{} ({}) - {}", t.name, t.id, t.home());
                (label, detail, Pick::Team(t.id.clone()))
            };
            // The teams the name points at, the other ways to pick, then every other team.
            let mut rows: Vec<(String, &str, Pick)> = Vec::new();
            rows.extend(
                suggested
                    .iter()
                    .map(|t| row(t, "matches the folder's name")),
            );
            let leagues = "every team of the game";
            rows.push(("Pick by league".into(), leagues, Pick::Leagues));
            rows.push(("Type a team id".into(), "a team in no list", Pick::Typed));
            rows.extend(others.iter().map(|t| row(t, "")));
            let mut picked = None;
            ui::body(ui, |ui| {
                ui::card(ui, "Teams", |ui| {
                    for (label, detail, pick) in rows {
                        if Row::new(printable(&label), detail).nav(ui, &mut app.nav) {
                            picked = Some(pick);
                        }
                    }
                })
            });
            let next = match picked {
                Some(Pick::Team(id)) => return start(app, Some(id)),
                Some(Pick::Leagues) => Stage::Leagues,
                Some(Pick::Typed) => Stage::Team(NumPicker::new(5, 0)),
                None => {
                    app.add.stage = Stage::Teams { suggested, others };
                    return;
                }
            };
            app.add.stage = next;
            app.nav.reset();
        }
        Stage::Leagues => {
            ui.heading("Which league does the team play in?");
            let leagues: BTreeSet<&str> = known().iter().map(|t| t.league.as_str()).collect();
            let mut picked = None;
            ui::body(ui, |ui| {
                ui::card(ui, "Leagues", |ui| {
                    for league in leagues {
                        if Row::new(league, "").nav(ui, &mut app.nav) {
                            picked = Some(league.to_string());
                        }
                    }
                })
            });
            app.add.stage = match picked {
                Some(league) => {
                    app.nav.reset();
                    let of = known().iter().filter(|t| t.league == league);
                    Stage::Teams {
                        suggested: Vec::new(),
                        others: of.cloned().collect(),
                    }
                }
                None => Stage::Leagues,
            };
        }
        Stage::Team(mut picker) => {
            ui.heading(team_question(app.add.kits));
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
        Stage::Slot(team, mut picker) => {
            ui.heading("Which stadium slot does it replace?");
            ui::body(ui, |ui| {
                ui::card(
                    ui,
                    "Stadium slot (the NNN its readme or bg/stNNN names)",
                    |ui| {
                        picker.ui(ui, &mut app.nav);
                    },
                )
            });
            let label = format!("Import for slot {:03}", picker.value());
            if ui::actions(ui, &mut app.nav, &[&label]).is_some() {
                start(app, Some(format!("{team},{:03}", picker.value())));
            } else {
                app.add.stage = Stage::Slot(team, picker);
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

    #[test]
    fn an_import_error_names_the_file_not_its_folder() {
        let src = Path::new("/games/mods/Kits.rar");
        let e = input(format!("{}: the archive has a password", src.display()));
        assert_eq!(
            short_error(e, src).to_string(),
            "Kits.rar: the archive has a password"
        );
        assert!(matches!(
            short_error(Error::NeedsTeam(Vec::new()), src),
            Error::NeedsTeam(_)
        ));
        let kits = short_error(Error::NeedsKitTeam(Vec::new()), src);
        assert!(matches!(kits, Error::NeedsKitTeam(_)));
        // The slot question opens its own screen too.
        let slot = short_error(Error::NeedsSlot("4365".into()), src);
        assert!(matches!(slot, Error::NeedsSlot(_)));
    }

    #[test]
    fn all_is_offered_for_parts_of_a_mod_and_for_livecpk_packs_without_variants() {
        let c = |root: &str, kinds: &[&'static str], variant| Choice {
            root: root.into(),
            kinds: kinds.to_vec(),
            variant,
        };
        let (cpk, lua) = (&["Livecpk"][..], &["Lua"][..]);
        assert!(can_combine(&[
            c("e/livecpk/e", cpk, false),
            c("e/modules", lua, false)
        ]));
        assert!(
            can_combine(&[c("A", cpk, false), c("B", cpk, false)]),
            "a pack"
        );
        assert!(
            !can_combine(&[c("A", cpk, true), c("B", cpk, true)]),
            "variants"
        );
        assert!(
            !can_combine(&[c("EN/m", lua, false), c("FR/n", lua, false)]),
            "lua"
        );
        assert!(
            !can_combine(&[c("EN/M", cpk, false), c("FR/M", cpk, false)]),
            "one name"
        );
        assert!(
            !can_combine(&[c("e", cpk, false), c("e/modules", lua, false)]),
            "nested"
        );
        assert!(
            !can_combine(&[c(".", cpk, false), c("modules", lua, false)]),
            "top"
        );
        assert!(!can_combine(&[c("e/modules", lua, false)]));
        let two_lua = [
            c("New", &["Livecpk", "Lua"], false),
            c("Old/modules", lua, false),
        ];
        assert!(!can_combine(&two_lua), "two Lua sets");
        assert_eq!(
            detail(&c("EN", &["Livecpk", "Lua"], false)),
            "Livecpk + Lua"
        );
        assert!(detail(&c("A", cpk, true)).contains("pick one"));
    }
}
