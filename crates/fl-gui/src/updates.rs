//! Updates: the release check at start, the "Updates" card, the install job and the restart.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::Ui;
use fl_core::Result;
use fl_core::error::input;
use fl_core::release::{Download, Offer, PAGE, Platform, offer};
use fl_core::update::{self, CANCELLED, CURRENT, Install};

use crate::app::{Act, App, Job, Then};
use crate::input::Action;
use crate::nav::Nav;
use crate::ui::{self, Row};

/// Time limit of the check at start, in seconds: it must not keep a player waiting.
const START_SECS: u64 = 5;
const MANUAL_SECS: u64 = 30;
/// How long a question that came up by itself takes no input: a press meant for the screen.
const QUIET: Duration = Duration::from_millis(700);

/// What the app knows about the latest release.
#[derive(Clone, Default)]
pub enum Latest {
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Newer(Download),
    /// Newer, but this copy cannot install it: the version to get from the releases page.
    ByHand(String),
    /// Downloaded and swapped in; `gui` runs it after a restart.
    Installed {
        version: String,
        gui: PathBuf,
    },
    Failed(String),
}

pub struct Updates {
    pub latest: Latest,
    /// A newer release this install can take: ask once the screen is free.
    offer: bool,
    job: Option<Job<Latest>>,
    /// Check at every start (a choice kept like the background's).
    pub at_start: bool,
    /// The version answered with "Later": not asked about again, still offered on the card.
    declined: Option<String>,
    /// Here while the install job runs; set to cancel the download.
    cancel: Option<Arc<AtomicBool>>,
}

impl Default for Updates {
    fn default() -> Self {
        Updates {
            latest: Latest::Unknown,
            offer: false,
            job: None,
            at_start: crate::theme::saved_update_check(),
            declined: crate::theme::saved_declined_update(),
            cancel: None,
        }
    }
}

impl Updates {
    pub fn installing(&self) -> bool {
        self.cancel.is_some()
    }

    /// Stops the install job's download; once the swap started it runs to its end.
    pub fn cancel_download(&self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// "Later" to the version on offer: returns it, to be kept for the next start.
    fn decline(&mut self) -> Option<&str> {
        if let Latest::Newer(d) = &self.latest {
            self.declined = Some(d.version.clone());
        }
        self.declined.as_deref()
    }
}

pub fn check_at_start(app: &mut App) {
    check(app, START_SECS);
}

/// Asks GitHub for the latest release on a background thread.
fn check(app: &mut App, max_secs: u64) {
    app.updates.latest = Latest::Checking;
    app.updates.job = Some(Job::spawn(&app.ctx, "", move || {
        let r = update::latest(max_secs)?;
        Ok(match offer(&r, CURRENT, Platform::current()) {
            Offer::UpToDate => Latest::UpToDate,
            Offer::Install(d) => Latest::Newer(d),
            Offer::ByHand(version) => Latest::ByHand(version),
        })
    }));
}

/// Takes the check's answer once it came (every frame).
pub fn poll(app: &mut App) {
    if let Some(r) = app.updates.job.as_ref().and_then(Job::poll) {
        app.updates.job = None;
        arrived(app, r, Install::current().is_ok());
    }
    if app.updates.offer && app.idle() {
        app.updates.offer = false;
        ask(app, true);
    }
}

/// The check's answer; `installable`: this install can update itself ([`Install::current`]).
fn arrived(app: &mut App, r: Result<Latest>, installable: bool) {
    app.updates.latest = match r {
        Ok(l) => l,
        // No network is normal on a handheld: stderr and the card only.
        Err(e) => {
            eprintln!("update check: {e}");
            Latest::Failed(e.to_string())
        }
    };
    let by_hand = match &app.updates.latest {
        Latest::Newer(d) if installable => {
            app.updates.offer = app.updates.declined.as_deref() != Some(&d.version);
            return;
        }
        Latest::Newer(d) => &d.version,
        Latest::ByHand(version) => version,
        _ => return,
    };
    if !app.has_banner() {
        app.info(format!("fl-modman {by_hand} is available: {PAGE}"));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Check,
    Update,
    Restart,
}

fn status(l: &Latest) -> String {
    match l {
        Latest::Unknown => format!("You have {CURRENT} · not checked yet"),
        Latest::Checking => format!("You have {CURRENT} · checking…"),
        Latest::UpToDate => format!("You have {CURRENT} · up to date"),
        Latest::Newer(d) => format!("You have {CURRENT} · {} is available", d.version),
        Latest::ByHand(version) => format!("fl-modman {version} is available: {PAGE}"),
        Latest::Installed { version, .. } => format!("{version} is installed · restart to use it"),
        Latest::Failed(e) => e.clone(),
    }
}

/// The card's rows (`None`: inert); never empty, so the focus cannot fall onto the next card.
fn rows(l: &Latest) -> Vec<(String, Option<Press>)> {
    let check = ("Check now".to_owned(), Some(Press::Check));
    match l {
        Latest::Checking => vec![("Checking…".into(), None)],
        Latest::Newer(d) => {
            let update = format!("Update now to {}", d.version);
            vec![(update, Some(Press::Update)), check]
        }
        Latest::Installed { .. } => vec![("Restart now".into(), Some(Press::Restart))],
        Latest::Unknown | Latest::UpToDate | Latest::ByHand(_) | Latest::Failed(_) => vec![check],
    }
}

pub fn card(ui: &mut Ui, nav: &mut Nav, u: &mut Updates) -> Option<Press> {
    ui::card(ui, "Updates", |ui| {
        ui.add(eframe::egui::Label::new(status(&u.latest)).wrap());
        let on = ["off", "on"][usize::from(u.at_start)];
        if ui::stepper(ui, nav, "Check for new versions at start", on, false) != 0 {
            u.at_start = !u.at_start;
            crate::theme::save_update_check(u.at_start);
        }
        let mut pressed = None;
        for (label, press) in rows(&u.latest) {
            let mut row = Row::new(label, "");
            row.muted = press.is_none();
            if row.nav(ui, nav) {
                pressed = pressed.or(press);
            }
        }
        pressed
    })
}

pub fn pressed(app: &mut App, p: Press) {
    match p {
        Press::Check => {
            // "Check now" under "Update now": the one "Checking…" row is a row higher.
            if matches!(app.updates.latest, Latest::Newer(_)) {
                app.nav.set_focus(app.nav.focus.saturating_sub(1));
            }
            check(app, MANUAL_SECS);
        }
        Press::Update => ask(app, false),
        Press::Restart => offer_restart(app, false),
    }
}

/// The update question's text; `unasked`: it came up by itself, so it says how to stop it.
fn question(version: &str, unasked: bool) -> String {
    let stop = match unasked {
        true => " To stop this question: Game settings > Updates.",
        false => "",
    };
    format!(
        "fl-modman {version} is available (you have {CURRENT}). Update now?\n\n\
         It is downloaded from GitHub (about 12 MB) and checked first. If anything fails, \
         nothing changes. Your mods, workspace and game are not touched.{stop}"
    )
}

fn ask(app: &mut App, unasked: bool) {
    let Latest::Newer(d) = &app.updates.latest else {
        return;
    };
    if let Err(e) = Install::current() {
        return app.error(e.to_string());
    }
    let body = question(&d.version, unasked);
    let c = app.question(
        "A new version is available",
        body,
        "Update now",
        Act::Update,
    );
    c.no = "Later".into();
    c.quiet_until = unasked.then(|| Instant::now() + QUIET);
}

/// "Later" to the update question: that version is not asked about again.
pub fn declined(app: &mut App) {
    if let Some(version) = app.updates.decline() {
        crate::theme::save_declined_update(version);
    }
}

/// The confirmed update as a job; once in, offers the restart.
pub fn install(app: &mut App) {
    let Latest::Newer(d) = app.updates.latest.clone() else {
        return;
    };
    let to = match Install::current() {
        Ok(to) => to,
        Err(e) => return app.error(e.to_string()),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    app.updates.cancel = Some(cancel.clone());
    app.run(
        &format!("Downloading fl-modman {}…", d.version),
        move || {
            update::install(&d, &to, &cancel)?;
            let (version, gui) = (d.version, to.gui());
            Ok(Box::new(move |app: &mut App| {
                app.updates.latest = Latest::Installed { version, gui };
                offer_restart(app, true);
            }))
        },
    );
}

/// The install job's part of the busy overlay: what to expect, and B or the button cancels.
pub fn overlay(ui: &mut Ui, nav: &mut Nav, u: &Updates) {
    if !u.installing() {
        return;
    }
    ui.label("About 12 MB. Nothing changes until it is complete.");
    if nav.take(Action::Back) | ui.small_button("Cancel").clicked() {
        u.cancel_download();
    }
}

/// The install job ended: the restart question, or why nothing was changed.
pub fn finished(app: &mut App, r: Result<Then>) {
    app.updates.cancel = None;
    match r {
        Ok(then) => then(app),
        Err(e) if e.to_string() == CANCELLED => app.info(CANCELLED),
        Err(e) => app.error(e.to_string()),
    }
}

/// The restart question's text; `unsaved`: the settings screen holds edits not saved yet.
fn restart_body(unsaved: bool) -> String {
    let lost = match unsaved {
        true => " Unsaved Game settings changes will be lost.",
        false => "",
    };
    format!(
        "Restart now to use it. If fl-modman does not come back, start it again from Steam or \
         your shortcut.{lost}"
    )
}

/// The restart question; `unasked`: it follows the job, so a press meant for that waits.
fn offer_restart(app: &mut App, unasked: bool) {
    let Latest::Installed { version, gui } = &app.updates.latest else {
        return;
    };
    let (title, gui) = (format!("fl-modman {version} is installed"), gui.clone());
    let body = restart_body(app.settings.unsaved());
    let c = app.question(&title, body, "Restart now", Act::Restart(gui));
    c.no = "Later".into();
    c.quiet_until = unasked.then(|| Instant::now() + QUIET);
}

/// Starts the new GUI with no arguments and this one's environment; the caller then closes.
pub fn relaunch(gui: &Path) -> Result<()> {
    match std::process::Command::new(gui).spawn() {
        Ok(_) => Ok(()),
        Err(e) => {
            eprintln!("update: could not start {}: {e}", gui.display());
            // Puts an exe back where the update left none.
            update::remove_leftovers();
            Err(input(
                "Couldn't start the new version. Start fl-modman again yourself.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use fl_core::target::Target;
    use fl_core::workspace::Workspace;

    use super::*;
    use crate::app::Tab;

    fn download(version: &str) -> Download {
        Download {
            version: version.into(),
            name: "x".into(),
            url: "u".into(),
            sum_url: "s".into(),
        }
    }

    fn newer() -> Result<Latest> {
        Ok(Latest::Newer(download("9.9.9")))
    }

    /// An app with nothing saved from earlier runs, whatever this machine's config holds.
    fn app() -> App {
        let mut app = App::default();
        app.updates.declined = None;
        app
    }

    /// An app with a workspace open on My mods.
    fn open_app() -> App {
        let (dir, t, state) = (PathBuf::new(), Target::fl27(), Default::default());
        let mut app = app();
        app.ws = Some(Workspace { dir, t, state });
        app
    }

    #[test]
    fn a_newer_release_is_asked_when_this_install_can_update_itself() {
        let mut app = app();
        arrived(&mut app, Ok(Latest::UpToDate), true);
        assert!(!app.has_banner() && !app.updates.offer);
        // The question waits for a free screen.
        arrived(&mut app, newer(), true);
        assert!(app.updates.offer && !app.has_banner());
        assert!(matches!(app.updates.latest, Latest::Newer(_)));
    }

    #[test]
    fn a_declined_version_is_not_asked_again_but_the_next_one_is() {
        let mut app = app();
        arrived(&mut app, newer(), true);
        assert!(app.updates.offer);
        // "Later".
        assert_eq!(app.updates.decline(), Some("9.9.9"));
        app.updates.offer = false;
        arrived(&mut app, newer(), true);
        assert!(!app.updates.offer && !app.has_banner());
        // The card still offers it.
        assert!(matches!(app.updates.latest, Latest::Newer(_)));
        assert_eq!(rows(&app.updates.latest)[0].1, Some(Press::Update));
        // A newer version is asked about again.
        arrived(&mut app, Ok(Latest::Newer(download("9.9.10"))), true);
        assert!(app.updates.offer);
    }

    #[test]
    fn the_question_waits_until_the_player_is_in_the_middle_of_nothing() {
        assert!(
            app().idle(),
            "the list of games: a workspace it cannot open may need the update"
        );
        let mut app = open_app();
        assert!(app.idle());
        type Enter = fn(&mut App);
        let held: [(&str, Enter); 6] = [
            ("an interrupted apply", |a| a.pending = Some(3)),
            ("the drift screen", |a| a.drift = Some(Vec::new())),
            ("move mode", |a| a.mods.moving = true),
            ("the Add mod browser", |a| a.tab = Tab::Add),
            ("another question", |a| {
                a.ask("Quit?", String::new(), "Quit", Act::Quit)
            }),
            ("a job", |a| {
                a.run("Working…", || crate::app::done("ok".into()))
            }),
        ];
        for (what, enter) in held {
            let mut app = open_app();
            enter(&mut app);
            assert!(!app.idle(), "{what}");
        }
        // The offer stays pending while held, and is asked once the screen is free.
        app.updates.latest = newer().unwrap();
        app.updates.offer = true;
        app.mods.moving = true;
        poll(&mut app);
        assert!(app.updates.offer && !app.occupied());
        app.mods.moving = false;
        poll(&mut app);
        // A build from source cannot install: the offer is spent on its plain refusal instead.
        assert!(!app.updates.offer);
        assert!(app.occupied() || app.has_banner());
    }

    #[test]
    fn the_unasked_question_reads_as_agreed() {
        let asked = question("0.5.0", true);
        let agreed = format!(
            "fl-modman 0.5.0 is available (you have {CURRENT}). Update now?\n\nIt is downloaded \
             from GitHub (about 12 MB) and checked first. If anything fails, nothing changes. \
             Your mods, workspace and game are not touched. To stop this question: Game \
             settings > Updates."
        );
        assert_eq!(asked, agreed);
        // Asked from the card, there is no question to stop.
        let from_card = question("0.5.0", false);
        assert!(asked.starts_with(&from_card) && !from_card.contains("To stop"));
    }

    #[test]
    fn the_restart_question_warns_only_about_unsaved_settings() {
        let plain = "Restart now to use it. If fl-modman does not come back, start it again \
                     from Steam or your shortcut.";
        assert_eq!(restart_body(false), plain);
        assert_eq!(
            restart_body(true),
            format!("{plain} Unsaved Game settings changes will be lost.")
        );
        let mut app = open_app();
        let gui = PathBuf::from("fl-modman-gui.exe");
        let version = "9.9.9".to_owned();
        app.updates.latest = Latest::Installed { version, gui };
        pressed(&mut app, Press::Restart);
        assert!(app.occupied(), "the restart is a question first");
    }

    #[test]
    fn a_newer_release_is_a_banner_when_this_install_cannot_update_itself() {
        let mut app = app();
        arrived(&mut app, newer(), false);
        assert!(!app.updates.offer);
        let text = app.banner_text().unwrap_or_default();
        assert_eq!(text, format!("fl-modman 9.9.9 is available: {PAGE}"));
    }

    #[test]
    fn a_release_this_copy_cannot_install_is_a_banner_and_a_line_on_the_card() {
        for installable in [true, false] {
            let mut app = app();
            arrived(&mut app, Ok(Latest::ByHand("9.9.9".into())), installable);
            assert!(!app.updates.offer, "never the question");
            let said = format!("fl-modman 9.9.9 is available: {PAGE}");
            assert_eq!(app.banner_text(), Some(&*said));
            assert_eq!(status(&app.updates.latest), said);
            assert_eq!(rows(&app.updates.latest)[0].1, Some(Press::Check));
        }
    }

    #[test]
    fn a_failed_check_stays_off_the_banner() {
        let mut app = app();
        arrived(&mut app, Err(input("offline")), true);
        assert!(!app.has_banner() && !app.updates.offer);
        assert!(matches!(app.updates.latest, Latest::Failed(_)));
        assert_eq!(status(&app.updates.latest), "offline");
    }

    #[test]
    fn an_error_on_the_banner_is_not_replaced_by_the_update_news() {
        let mut app = app();
        app.error("disk full");
        arrived(&mut app, newer(), false);
        assert_eq!(app.banner_text(), Some("disk full"));
    }

    #[test]
    fn the_card_always_has_a_row_and_says_where_this_copy_stands() {
        let (version, gui) = ("9.9.9".to_owned(), PathBuf::new());
        let states = [
            (Latest::Unknown, "not checked yet", vec!["Check now"]),
            (Latest::Checking, "checking…", vec!["Checking…"]),
            (Latest::UpToDate, "up to date", vec!["Check now"]),
            (
                newer().unwrap(),
                "9.9.9 is available",
                vec!["Update now to 9.9.9", "Check now"],
            ),
            (
                Latest::Installed { version, gui },
                "9.9.9 is installed · restart to use it",
                vec!["Restart now"],
            ),
            (Latest::Failed("no".into()), "no", vec!["Check now"]),
        ];
        for (latest, line, labels) in states {
            let (said, rows) = (status(&latest), rows(&latest));
            assert!(said.ends_with(line), "{said}");
            let have = said.starts_with(&format!("You have {CURRENT} · "));
            let own_line = matches!(latest, Latest::Installed { .. } | Latest::Failed(_));
            assert_eq!(have, !own_line, "{said}");
            let shown: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
            assert_eq!(shown, labels);
            // Only "Checking…" does nothing when pressed.
            let inert = rows.iter().filter(|r| r.1.is_none()).count();
            assert_eq!(inert, usize::from(matches!(latest, Latest::Checking)));
        }
    }

    #[test]
    fn a_cancelled_download_is_news_and_a_failed_one_an_error() {
        let mut app = open_app();
        app.updates.cancel = Some(Default::default());
        assert!(app.updates.installing());
        assert_eq!(crate::ui::B, app.hints()[0].0);
        assert_eq!(app.hints(), [(crate::ui::B, "Cancel")]);
        finished(&mut app, Err(input(CANCELLED)));
        assert!(!app.updates.installing());
        assert_eq!(
            app.banner_text(),
            Some("Update cancelled. Nothing was changed.")
        );
        app.updates.cancel = Some(Default::default());
        finished(&mut app, Err(input("The connection is too slow.")));
        assert_eq!(app.banner_text(), Some("The connection is too slow."));
        assert!(!app.updates.installing());
    }

    #[test]
    fn a_restart_that_cannot_start_the_new_version_says_so_plainly() {
        let err = relaunch(Path::new("/no/such/fl-modman-gui")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Couldn't start the new version. Start fl-modman again yourself."
        );
    }
}
