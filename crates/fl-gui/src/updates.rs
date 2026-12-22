//! Updates: the check for a newer release at start (a background thread, 5 s at most, silent
//! when it fails), the "Updates" card of the settings screen, the confirmed install as a job and
//! the restart into the new version.

use std::path::Path;

use eframe::egui::Ui;
use fl_core::Result;
use fl_core::error::input;
use fl_core::release::{Asset, Platform, pick};
use fl_core::update::{self, CURRENT, Install};

use crate::app::{Act, App, Job};
use crate::nav::Nav;
use crate::ui::{self, Row};

/// What the app knows about the latest release.
#[derive(Clone, Default)]
pub enum Latest {
    #[default]
    Unknown,
    Checking,
    UpToDate(String),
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
        let r = update::latest(5)?;
        if !r.newer_than(CURRENT) {
            return Ok(Latest::UpToDate(r.tag_name));
        }
        let platform = Platform::current().ok_or_else(|| input("no release for this system"))?;
        let (pkg, sum) = pick(&r, platform)?;
        let version = r.version().into();
        Ok(Latest::Newer { version, pkg, sum })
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
            let msg =
                format!("fl-modman {version} is available: github.com/NoRoboto/fl-modman/releases");
            app.info(msg);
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
            Latest::UpToDate(tag) => format!("latest release {tag}: up to date"),
            Latest::Newer { version, .. } => format!("fl-modman {version} is out"),
            Latest::Installed(v) => format!("{v} is installed: restart fl-modman to use it"),
            Latest::Failed(e) => format!("could not check: {e}"),
        };
        ui.add(eframe::egui::Label::new(format!("This version {CURRENT} · {status}")).wrap());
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
            Latest::Unknown | Latest::UpToDate(_) | Latest::Failed(_) => Row::new("Check now", "")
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
    let Latest::Newer { version, pkg, .. } = &app.updates.latest else {
        return;
    };
    let to = match Install::current() {
        Ok(to) => to,
        Err(e) => return app.error(e.to_string()),
    };
    let what = match &to {
        Install::Folder(d) => format!("fl-modman.exe and fl-modman-gui.exe in {}", d.display()),
        Install::AppImage(p) => p.display().to_string(),
    };
    let body = format!(
        "fl-modman {version} is available (you have {CURRENT}).\n\
         Do you want to update now?\n\n\
         fl-modman downloads {} from GitHub, checks it against the release's SHA-256 and\n\
         then replaces {what}.\n\
         If anything fails, this version stays as it is. Your mods, the workspace and the game\n\
         are not touched. Restart fl-modman afterwards to use the new version.",
        pkg.name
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

/// Starts the new GUI with this one's arguments; the caller then closes this window.
pub fn relaunch(gui: &Path) -> Result<()> {
    let args = std::env::args_os().skip(1);
    match std::process::Command::new(gui).args(args).spawn() {
        Ok(_) => Ok(()),
        Err(e) => Err(input(format!(
            "could not start {}: {e}; start fl-modman again yourself",
            gui.display()
        ))),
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
    fn a_newer_release_is_asked_when_installable_else_a_banner_and_a_failure_stays_quiet() {
        let mut app = App::default();
        arrived(&mut app, Ok(Latest::UpToDate("v0.4.3".into())), true);
        assert!(!app.has_banner() && !app.updates.offer);
        arrived(&mut app, Err(input("offline")), true);
        assert!(
            !app.has_banner(),
            "a failed check is not shown on the banner"
        );
        assert!(matches!(app.updates.latest, Latest::Failed(_)));
        // This install can update itself: the question waits for a free screen.
        arrived(&mut app, newer(), true);
        assert!(app.updates.offer && !app.has_banner());
        assert!(matches!(app.updates.latest, Latest::Newer { .. }));
        // It cannot (a source build): a note on the banner instead.
        let mut app = App::default();
        arrived(&mut app, newer(), false);
        assert!(app.has_banner() && !app.updates.offer);
        // An error on the banner is never replaced by the update news.
        let mut app = App::default();
        app.error("disk full");
        arrived(&mut app, newer(), false);
        assert_eq!(app.banner_text(), Some("disk full"));
    }
}
