//! Updates: the check for a newer release at start (a background thread, 5 s at most, silent
//! when it fails), the "Updates" card of the settings screen, the confirmed install as a job and
//! the restart into the new version.

use std::path::Path;

use eframe::egui::Ui;
use fl_core::Result;
use fl_core::error::input;
use fl_core::release::{Asset, PAGE, Platform, offer};
use fl_core::update::{self, CURRENT, Install};

use crate::app::{Act, App, Job};
use crate::nav::Nav;
use crate::ui::{self, Row};

/// Time limit of the check, in seconds: at start it must not keep a player waiting.
const CHECK_SECS: u64 = 5;

/// What the app knows about the latest release.
#[derive(Clone, Default)]
pub enum Latest {
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Newer {
        version: String,
        pkg: Asset,
        sum: Asset,
    },
    /// Downloaded and swapped in; it runs after a restart.
    Installed(String),
    Failed(String),
}

pub struct Updates {
    pub latest: Latest,
    /// A newer release this install can take: ask once the screen is free.
    offer: bool,
    job: Option<Job<Latest>>,
    /// Check at every start (a choice kept like the background's).
    pub at_start: bool,
}

impl Default for Updates {
    fn default() -> Self {
        let at_start = crate::theme::saved_update_check();
        Updates {
            latest: Latest::Unknown,
            offer: false,
            job: None,
            at_start,
        }
    }
}

/// Asks GitHub for the latest release on a background thread.
pub fn check(app: &mut App) {
    app.updates.latest = Latest::Checking;
    app.updates.job = Some(Job::spawn(&app.ctx, "", || {
        let r = update::latest(CHECK_SECS)?;
        Ok(match offer(&r, CURRENT, Platform::current())? {
            None => Latest::UpToDate,
            Some((pkg, sum)) => Latest::Newer {
                version: r.version().into(),
                pkg,
                sum,
            },
        })
    }));
}

/// Takes the check's answer once it came (every frame).
pub fn poll(app: &mut App) {
    if let Some(r) = app.updates.job.as_ref().and_then(Job::poll) {
        app.updates.job = None;
        arrived(app, r, Install::current().is_ok());
    }
    // Asked once, when nothing else is on screen (the mod list loads at start).
    if app.updates.offer && !app.occupied() {
        app.updates.offer = false;
        ask(app);
    }
}

/// A newer release: the question "update now?" when this install can update itself, else a
/// note on the banner (unless a message is showing). A failure only goes to stderr and the
/// card (no network is normal on a handheld).
/// `installable`: this install can update itself ([`Install::current`]).
fn arrived(app: &mut App, r: Result<Latest>, installable: bool) {
    app.updates.latest = match r {
        Ok(l) => l,
        Err(e) => {
            eprintln!("update check: {e}");
            Latest::Failed(e.to_string())
        }
    };
    if let Latest::Newer { version, .. } = &app.updates.latest {
        if installable {
            app.updates.offer = true;
        } else if !app.has_banner() {
            app.info(format!("fl-modman {version} is available: {PAGE}"));
        }
    }
}

/// What the card asks the app to do.
pub enum Press {
    Check,
    Update,
}

/// The "Updates" card: versions, the start-up check toggle and the one action that applies.
pub fn card(ui: &mut Ui, nav: &mut Nav, u: &mut Updates) -> Option<Press> {
    ui::card(ui, "Updates", |ui| {
        let status = match &u.latest {
            Latest::Unknown => "not checked yet".into(),
            Latest::Checking => "checking GitHub…".into(),
            Latest::UpToDate => "up to date".into(),
            Latest::Newer { version, .. } => format!("{version} is available"),
            Latest::Installed(v) => format!("{v} is installed: restart fl-modman to use it"),
            Latest::Failed(e) => e.clone(),
        };
        ui.add(eframe::egui::Label::new(format!("fl-modman {CURRENT} · {status}")).wrap());
        let on = ["off", "on"][usize::from(u.at_start)];
        if ui::stepper(ui, nav, "Check for new versions at start", on, false) != 0 {
            u.at_start = !u.at_start;
            crate::theme::save_update_check(u.at_start);
        }
        match &u.latest {
            Latest::Newer { version, .. } => {
                let row = Row::new(format!("Update now to {version}"), "");
                row.nav(ui, nav).then_some(Press::Update)
            }
            Latest::Unknown | Latest::UpToDate | Latest::Failed(_) => Row::new("Check now", "")
                .nav(ui, nav)
                .then_some(Press::Check),
            Latest::Checking | Latest::Installed(_) => None,
        }
    })
}

/// The card's press: a check, or the confirm before an update.
pub fn pressed(app: &mut App, p: Press) {
    match p {
        Press::Check => check(app),
        Press::Update => ask(app),
    }
}

fn ask(app: &mut App) {
    let Latest::Newer { version, .. } = &app.updates.latest else {
        return;
    };
    if let Err(e) = Install::current() {
        return app.error(e.to_string());
    }
    let body = format!(
        "fl-modman {version} is available (you have {CURRENT}). Update now?\n\n\
         The new version is downloaded from GitHub and checked before it replaces this one. If \
         anything fails, nothing changes. Your mods, workspace and game are not touched. \
         Restart fl-modman afterwards."
    );
    app.ask(
        "A new version is available",
        body,
        "Update now",
        Act::Update,
    );
}

/// The confirmed update as a job; once in, offers the restart.
pub fn install(app: &mut App) {
    let Latest::Newer { version, pkg, sum } = app.updates.latest.clone() else {
        return;
    };
    let to = match Install::current() {
        Ok(to) => to,
        Err(e) => return app.error(e.to_string()),
    };
    app.run(&format!("Downloading fl-modman {version}…"), move || {
        update::install(&pkg, &sum, &to)?;
        let gui = to.gui();
        Ok(Box::new(move |app: &mut App| {
            app.updates.latest = Latest::Installed(version.clone());
            let body = "Restart now to use it. The mod list is saved.".into();
            let title = format!("fl-modman {version} is installed");
            app.ask(&title, body, "Restart now", Act::Restart(gui));
        }))
    });
}

/// Starts the new GUI with no arguments (it reopens the last workspace and picks fullscreen by
/// itself) and this one's environment; the caller then closes this window.
pub fn relaunch(gui: &Path) -> Result<()> {
    match std::process::Command::new(gui).spawn() {
        Ok(_) => Ok(()),
        Err(e) => {
            eprintln!("update: could not start {}: {e}", gui.display());
            Err(input(format!(
                "Couldn't start the new version ({e}). Start fl-modman again yourself."
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn newer() -> Result<Latest> {
        let a = Asset {
            name: "x".into(),
            url: "u".into(),
        };
        let (pkg, sum) = (a.clone(), a);
        Ok(Latest::Newer {
            version: "9.9.9".into(),
            pkg,
            sum,
        })
    }

    #[test]
    fn a_newer_release_is_asked_when_this_install_can_update_itself() {
        let mut app = App::default();
        arrived(&mut app, Ok(Latest::UpToDate), true);
        assert!(!app.has_banner() && !app.updates.offer);
        // The question waits for a free screen.
        arrived(&mut app, newer(), true);
        assert!(app.updates.offer && !app.has_banner());
        assert!(matches!(app.updates.latest, Latest::Newer { .. }));
    }

    #[test]
    fn a_newer_release_is_a_banner_when_this_install_cannot_update_itself() {
        let mut app = App::default();
        arrived(&mut app, newer(), false);
        assert!(!app.updates.offer);
        let text = app.banner_text().unwrap_or_default();
        assert!(
            text.contains("9.9.9 is available") && text.contains(PAGE),
            "{text}"
        );
    }

    #[test]
    fn a_failed_check_stays_off_the_banner() {
        let mut app = App::default();
        arrived(&mut app, Err(input("offline")), true);
        assert!(!app.has_banner() && !app.updates.offer);
        assert!(matches!(app.updates.latest, Latest::Failed(_)));
    }

    #[test]
    fn an_error_on_the_banner_is_not_replaced_by_the_update_news() {
        let mut app = App::default();
        app.error("disk full");
        arrived(&mut app, newer(), false);
        assert_eq!(app.banner_text(), Some("disk full"));
    }
}
