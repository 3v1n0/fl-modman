//! Pick game (first run, grilling Q10): detected installs paired with Wine prefixes, plus a
//! folder chosen in the in-app browser. The user always confirms; then init scans the game.

use std::path::{Path, PathBuf};

use eframe::egui::Ui;
use fl_core::detect::{self, Found};

use crate::app::{Act, App, home};
use crate::ui::{self, Row};
use crate::widgets::Browser;

pub const EXE: &str = "FL_2027.exe";

type Candidate = (PathBuf, Option<PathBuf>);

#[derive(Default)]
pub struct Pick {
    games: Vec<Candidate>,
    /// `games` paired with prefixes and ranked, made once per change.
    list: Vec<Candidate>,
    prefixes: Vec<PathBuf>,
    /// The browser, and whether it picks a prefix (else a game folder).
    browse: Option<(bool, Browser)>,
}

impl Pick {
    pub fn browsing(&self) -> bool {
        self.browse.is_some()
    }
}

/// Every game with the prefix it lives in, else with each known prefix, else with none.
pub fn candidates(games: &[Candidate], prefixes: &[PathBuf]) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (g, own) in games {
        match own {
            Some(p) => out.push((g.clone(), Some(p.clone()))),
            None if prefixes.is_empty() => out.push((g.clone(), None)),
            None => out.extend(prefixes.iter().map(|p| (g.clone(), Some(p.clone())))),
        }
    }
    out.dedup();
    out
}

/// The most likely pairs first: a game that already has a workspace, then a game inside its
/// own prefix, then the prefix whose path shares the most folders with the game's
/// (`~/Games/FL27` with `~/Games/FL27-prefix`); otherwise the order found.
pub fn ranked(mut list: Vec<Candidate>, has_workspace: impl Fn(&Path) -> bool) -> Vec<Candidate> {
    let shared = |g: &Path, p: &Path| {
        g.components()
            .zip(p.components())
            .take_while(|(a, b)| a == b)
            .count()
    };
    list.sort_by_cached_key(|(g, p)| {
        let own = p.as_ref().is_some_and(|p| g.starts_with(p));
        let near = p.as_ref().map_or(0, |p| shared(g, p));
        (!has_workspace(g), !own, std::cmp::Reverse(near))
    });
    list
}

pub fn detect(app: &mut App) {
    app.run("Looking for FL27 installs…", || {
        let found = detect::detect(&home(), EXE);
        Ok(Box::new(|app: &mut App| detected(app, found)))
    });
}

/// Searches the whole computer (every drive; on Linux home and the mount points); the user
/// then picks among all the installs listed.
fn search(app: &mut App) {
    let label = format!("Searching this computer for {EXE} (up to a few minutes)…");
    app.run(&label, || {
        let found = detect::search(&home(), EXE);
        Ok(Box::new(|app: &mut App| {
            let (n, early) = (found.games.len(), found.stopped_early);
            detected(app, found);
            match n {
                0 if early => app.error(format!(
                    "The search stopped after {} folders without finding {EXE}: choose its folder.",
                    detect::SEARCH_FOLDERS
                )),
                0 => app.error(format!(
                    "No {EXE} found on this computer: choose its folder."
                )),
                1 => app.info("Found 1 install."),
                n => app.info(format!("Found {n} installs: pick the one to use.")),
            }
        }))
    });
}

/// Merges a detection; opens the workspace directly when exactly one install has one.
pub fn detected(app: &mut App, found: Found) {
    for g in found.games {
        if !app.pick.games.contains(&g) {
            app.pick.games.push(g);
        }
    }
    for p in found.prefixes {
        if !app.pick.prefixes.contains(&p) {
            app.pick.prefixes.push(p);
        }
    }
    let dirs = app.pick.games.iter().map(|g| app.ws_dir_for(&g.0));
    let mut dirs: Vec<PathBuf> = dirs.filter(|d| d.join("state.toml").is_file()).collect();
    dirs.dedup();
    relist(app);
    // Never opened without asking: a planted workspace (a USB stick, a network drive) would
    // send every later apply into the folder its state.toml names. The last one used opens at
    // start (App::new).
    if app.ws_override.is_none() && dirs.len() == 1 {
        let dir = dirs.remove(0);
        let body = format!("Workspace: {}", dir.display());
        app.ask("Open this workspace?", body, "Open", Act::Open(dir));
    }
}

/// Pairs and ranks the installs once, for the list the screen draws every frame.
fn relist(app: &mut App) {
    let has_ws = |g: &Path| app.ws_dir_for(g).join("state.toml").is_file();
    app.pick.list = ranked(candidates(&app.pick.games, &app.pick.prefixes), has_ws);
}

/// Wine prefixes exist only on Linux; on Windows the game's settings live in Documents.
const WINE: bool = cfg!(unix);

/// The actions under the install list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Rescan,
    Search,
    Prefix,
    Folder,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Choice::Rescan => "Scan again",
            Choice::Search => "Search this computer…",
            Choice::Prefix => "Choose a Wine prefix…",
            Choice::Folder => "Choose another folder…",
        }
    }
}

fn show_path(p: Option<&Path>) -> String {
    p.map_or("none (game settings unavailable)".into(), |p| {
        p.display().to_string()
    })
}

fn browse(app: &mut App, ui: &mut Ui) {
    let Some((for_prefix, b)) = &mut app.pick.browse else {
        return;
    };
    let for_prefix = *for_prefix;
    let (title, what) = match for_prefix {
        true => (
            "Choose the Wine prefix (the folder holding drive_c)",
            "the Wine prefix",
        ),
        false => ("Choose the folder holding FL_2027.exe", "the game"),
    };
    ui.heading(title);
    let Some(picked) = b.ui(ui, &mut app.nav, true, &format!("Use as {what}")) else {
        return;
    };
    app.pick.browse = None;
    app.nav.reset();
    match picked {
        Some(p) if for_prefix => {
            app.pick.prefixes.push(p);
            relist(app);
        }
        Some(p) if p.join(EXE).is_file() => {
            app.pick.games.push((p, None));
            relist(app);
        }
        Some(p) => app.error(format!("No {EXE} in {}.", p.display())),
        None => {}
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.pick.browse.is_some() {
        return browse(app, ui);
    }
    ui.heading("Pick your Football Life 2027 install");
    let mut chosen = None;
    ui::body(ui, |ui| {
        let title = if WINE {
            "Game folder and Wine prefix"
        } else {
            "Game folder"
        };
        ui::card(ui, title, |ui| {
            for (g, p) in app.pick.list.clone() {
                let label = match WINE {
                    true => format!("{}\nprefix: {}", g.display(), show_path(p.as_deref())),
                    false => g.display().to_string(),
                };
                let has = app.ws_dir_for(&g).join("state.toml").is_file();
                if Row::new(label, if has { "workspace" } else { "" }).nav(ui, &mut app.nav) {
                    chosen = Some((g, p));
                }
            }
            if app.pick.games.is_empty() {
                ui.weak(if WINE {
                    "No install found in ~/Games or the Steam libraries: search this computer, or \
                     choose its folder."
                } else {
                    "No install found in the usual places (~\\Games, the Desktop, Steam, near each \
                     drive's root): search this computer, or choose its folder."
                });
            }
        })
    });
    let choices: &[Choice] = match WINE {
        true => &[
            Choice::Rescan,
            Choice::Search,
            Choice::Prefix,
            Choice::Folder,
        ],
        false => &[Choice::Rescan, Choice::Search, Choice::Folder],
    };
    let labels: Vec<&str> = choices.iter().map(|c| c.label()).collect();
    match ui::actions(ui, &mut app.nav, &labels).map(|i| choices[i]) {
        Some(Choice::Rescan) => detect(app),
        Some(Choice::Search) => search(app),
        Some(c) => {
            let for_prefix = c == Choice::Prefix;
            app.pick.browse = Some((for_prefix, Browser::new(&home(), false)));
            app.nav.reset();
        }
        None => {}
    }
    let Some((game, prefix)) = chosen else {
        return;
    };
    let dir = app.ws_dir_for(&game);
    if dir.join("state.toml").is_file() {
        let body = format!("Workspace: {}", dir.display());
        return app.ask("Open this workspace?", body, "Open", Act::Open(dir));
    }
    let prefix_line = match WINE {
        true => format!("Prefix:    {}\n", show_path(prefix.as_deref())),
        false => String::new(),
    };
    let body = format!(
        "Game:      {}\n{prefix_line}Workspace: {}\n\nThe first run lists every game file once.\n\
         Nothing in the game is changed.",
        game.display(),
        dir.display()
    );
    let act = Act::Init(game, prefix);
    app.ask("Set up fl-modman here?", body, "Set up", act);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_browser_is_not_the_moment_for_a_question() {
        let mut app = App::default();
        assert!(app.idle());
        app.pick.browse = Some((false, Browser::new(&std::env::temp_dir(), false)));
        assert!(!app.idle());
    }

    #[test]
    fn games_pair_with_their_own_prefix_or_every_known_one() {
        let p = |s: &str| PathBuf::from(s);
        let games = [
            (p("/pfx/drive_c/FL"), Some(p("/pfx"))),
            (p("/Games/FL27"), None),
        ];
        let got = candidates(&games, &[p("/a"), p("/b")]);
        assert_eq!(
            got,
            [
                (p("/pfx/drive_c/FL"), Some(p("/pfx"))),
                (p("/Games/FL27"), Some(p("/a"))),
                (p("/Games/FL27"), Some(p("/b"))),
            ]
        );
        assert_eq!(candidates(&games[1..], &[]), [(p("/Games/FL27"), None)]);
    }

    #[test]
    fn the_likeliest_install_comes_first() {
        let p = |s: &str| PathBuf::from(s);
        let list = vec![
            (p("/home/u/Games/FL27"), Some(p("/data/other-pfx"))),
            (
                p("/home/u/Games/FL27"),
                Some(p("/home/u/Games/FL27-prefix")),
            ),
            (p("/home/u/pfx/drive_c/FL27"), Some(p("/home/u/pfx"))),
            (p("/mnt/old/FL27"), None),
        ];
        let got = ranked(list.clone(), |_| false);
        assert_eq!(got[0], list[2], "inside its own prefix");
        assert_eq!(got[1], list[1], "the nearer prefix before the far one");
        let got = ranked(list.clone(), |g| g == Path::new("/mnt/old/FL27"));
        assert_eq!(got[0], list[3], "an existing workspace first");
    }
}
