//! The app: the workspace, background jobs (long operations never block the UI thread), tabs,
//! the dismissable banner, the confirm dialog and the frame loop.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{CentralPanel, Context, Frame, Margin, Panel, RichText, Ui};
use fl_core::Result;
use fl_core::base::Snapshot;
use fl_core::build::{Conflict, build};
use fl_core::error::{Error, input};
use fl_core::manifest::Package;
use fl_core::target::Target;
use fl_core::workspace::{Status, Workspace};

use crate::add::Stage;
use crate::input::{Action, Input};
use crate::nav::Nav;
use crate::ui::{self, A, B, Hint, S1, S2, S3, S4, WARNING, Y};
use crate::{add, history, mods, pick, settings, storage};

/// What the mod list needs to compute conflicts without touching the disk.
#[derive(Clone)]
pub struct Cache {
    pub t: Target,
    pub base: Snapshot,
    pub pkgs: BTreeMap<String, Package>,
}

impl Cache {
    pub fn load(ws: &Workspace) -> Result<Self> {
        let (t, base, pkgs) = (ws.t.clone(), ws.base()?, ws.packages()?);
        Ok(Cache { t, base, pkgs })
    }

    /// What the base already carries (hand-installed before fl-modman, Q8), as (name, type):
    /// one line per livecpk folder, mapped stadium team and ReShade.
    pub fn installed(&self) -> Vec<(String, &'static str)> {
        use fl_core::codec::{map_teams::MapTeams, sider_ini::SiderIni};
        let doc = |p: &str| self.base.docs.get(p).map(|d| d.text.as_str()).unwrap_or("");
        let mut out: Vec<(String, &str)> = SiderIni::parse(doc(&self.t.sider_ini))
            .entries("cpk.root")
            .iter()
            .filter_map(|e| e.value.trim_end_matches('\\').rsplit('\\').next())
            .filter(|name| !name.eq_ignore_ascii_case("root"))
            .map(|name| (name.to_owned(), "Livecpk"))
            .collect();
        let teams = MapTeams::parse(doc(&self.t.map_teams)).rows();
        let teams = teams.iter().filter_map(|r| r.fields.get(2));
        out.extend(teams.map(|n| (n.trim().to_owned(), "Stadium")));
        if self.base.files.contains_key("dxgi.dll") {
            out.push(("ReShade (dxgi.dll)".into(), "Loose"));
        }
        out
    }

    /// "Livecpk · 12 file(s)": the type a managed mod looks like and the files it puts.
    pub fn meta(&self, id: &str) -> String {
        let Some(p) = self.pkgs.get(id) else {
            return String::new();
        };
        let (m, puts) = (&p.manifest, &p.puts);
        let kind = match () {
            _ if !m.map_teams.is_empty() => "Stadium",
            _ if !m.kit_map.is_empty() => "Kits",
            _ if !m.lua_module.is_empty() => "Lua",
            _ if !m.cpk_root.is_empty() => "Livecpk",
            _ if puts.keys().all(|k| k.starts_with("download/")) && !puts.is_empty() => "Download",
            _ => "Loose",
        };
        format!("{kind} · {} file(s)", puts.len())
    }
}

/// What a finished background job does to the app (on the UI thread).
pub type Then = Box<dyn FnOnce(&mut App) + Send>;

/// A job result that only reports `msg` on the banner.
pub fn done(msg: String) -> Result<Then> {
    Ok(Box::new(move |app: &mut App| app.info(msg)))
}

fn opened(ws: Workspace) -> Result<Then> {
    let cache = Arc::new(Cache::load(&ws)?);
    // Before the game can start again and rewrite its logs (the last crash's sider.log).
    let saved = fl_core::logs::snapshot(&ws.state.game, &ws.dir);
    Ok(Box::new(move |app: &mut App| {
        crate::theme::save_workspace(&ws.dir);
        (app.ws, app.cache) = (Some(ws), Some(cache));
        app.goto(Tab::Mods);
        if let Err(e) = saved {
            app.error(crate::logs::snapshot_error(e));
        }
    }))
}

pub struct Job<T> {
    label: String,
    started: Instant,
    rx: Receiver<Result<T>>,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(
        ctx: &Context,
        label: &str,
        f: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
        let (label, started) = (label.into(), Instant::now());
        Job { label, started, rx }
    }

    /// The result once the job ended; a job that died without one reports an error.
    pub fn poll(&self) -> Option<Result<T>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(input("the background task stopped"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Mods,
    Add,
    History,
    Settings,
    Storage,
    Logs,
}

const TABS: [(Tab, &str); 6] = [
    (Tab::Mods, "My mods"),
    (Tab::Add, "Add mod"),
    (Tab::History, "History"),
    (Tab::Settings, "Game settings"),
    (Tab::Storage, "Storage"),
    (Tab::Logs, "Logs"),
];

/// What a confirmed dialog does.
pub enum Act {
    Init(PathBuf, Option<PathBuf>),
    Open(PathBuf),
    Apply,
    Rollback(u32),
    SaveSettings,
    /// The listed mod ids and orphan folders, and whether staging/ was listed.
    Free(Vec<String>, bool),
    /// Download and install the newer release.
    Update,
    /// Start this GUI (the updated one) and quit.
    Restart(PathBuf),
    Quit,
}

pub struct Confirm {
    title: String,
    body: String,
    /// The first button's label.
    pub no: String,
    yes: String,
    act: Act,
    back_focus: usize,
    /// No input counts before this time (a question that came up unasked).
    pub quiet_until: Option<Instant>,
}

impl Confirm {
    fn quiet(&self) -> bool {
        self.quiet_until.is_some_and(|t| Instant::now() < t)
    }
}

/// The home folder (`$HOME`, or the user profile on Windows), where detection and the folder
/// browsers start.
pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

#[derive(Default)]
pub struct App {
    pub ctx: Context,
    pub ws_override: Option<PathBuf>,
    scale: f32,
    pub ws: Option<Workspace>,
    pub cache: Option<Arc<Cache>>,
    pub tab: Tab,
    pub nav: Nav,
    input: Input,
    busy: Option<Job<Then>>,
    analysis: Option<Job<Vec<Conflict>>>,
    /// The list changed since the last analysis started.
    dirty: bool,
    pub conflicts: Vec<Conflict>,
    banner: Option<(String, bool)>,
    confirm: Option<Confirm>,
    pub drift: Option<Vec<String>>,
    pub pending: Option<u32>,
    pub pick: pick::Pick,
    pub mods: mods::Mods,
    pub add: add::Add,
    pub history: history::History,
    pub settings: settings::Settings,
    pub storage: storage::Storage,
    pub logs: crate::logs::Logs,
    pub updates: crate::updates::Updates,
    backdrop: crate::theme::Backdrop,
    /// The background photograph (index into [`crate::theme::BACKGROUNDS`]).
    pub bg: usize,
    /// The colour palette (index into [`crate::ui::PALETTES`]).
    pub palette: usize,
    /// The last complete generation and the mods it applied, for the score bug and the
    /// substitution board.
    pub applied: Option<(u32, Vec<String>)>,
}

impl App {
    pub fn new(ctx: Context, ws_override: Option<PathBuf>, scale: f32) -> Self {
        let mut app = App {
            ctx,
            ws_override,
            scale,
            bg: crate::theme::saved_background(),
            palette: crate::theme::saved_palette(),
            ..Default::default()
        };
        match (app.ws_override.clone(), crate::theme::saved_workspace()) {
            (Some(d), _) if d.join("state.toml").is_file() => app.open(d),
            (None, Some(d)) => app.open(d),
            _ => pick::detect(&mut app),
        }
        crate::ui::set_palette(app.palette);
        if app.updates.at_start {
            crate::updates::check_at_start(&mut app);
        }
        app
    }

    pub fn run(&mut self, label: &str, f: impl FnOnce() -> Result<Then> + Send + 'static) {
        self.busy = Some(Job::spawn(&self.ctx, label, f));
    }

    /// Runs `f` on a fresh copy of the workspace (state is saved on every change).
    pub fn with_ws(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Workspace) -> Result<Then> + Send + 'static,
    ) {
        if let Some(dir) = self.ws.as_ref().map(|w| w.dir.clone()) {
            self.run(label, move || f(&mut Workspace::open(&dir)?));
        }
    }

    pub fn open(&mut self, dir: PathBuf) {
        self.run("Loading the mod list…", move || {
            opened(Workspace::open(&dir)?)
        });
    }

    /// The workspace of a game: `-w` / `$FL_MODMAN`, else `<game>/../fl-modman` (as the CLI).
    pub fn ws_dir_for(&self, game: &Path) -> PathBuf {
        let game = fl_core::canonical(game).unwrap_or(game.into());
        let next_to = game.parent().unwrap_or(&game).join("fl-modman");
        self.ws_override.clone().unwrap_or(next_to)
    }

    pub fn ask(&mut self, title: &str, body: String, yes: &str, act: Act) {
        self.question(title, body, yes, act);
    }

    /// [`App::ask`], returning the question so its first button and quiet time can be set.
    pub fn question(&mut self, title: &str, body: String, yes: &str, act: Act) -> &mut Confirm {
        let (title, yes, back_focus) = (title.into(), yes.into(), self.nav.focus);
        self.nav.reset();
        self.confirm.insert(Confirm {
            title,
            body,
            no: "Cancel".into(),
            yes,
            act,
            back_focus,
            quiet_until: None,
        })
    }

    pub fn info(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), false));
    }

    pub fn error(&mut self, msg: impl Into<String>) {
        self.banner = Some((msg.into(), true));
    }

    pub fn has_banner(&self) -> bool {
        self.banner.is_some()
    }

    /// A question is on screen, or a job runs: not the moment for another question.
    pub fn occupied(&self) -> bool {
        self.confirm.is_some() || self.busy.is_some()
    }

    /// Nothing the player is in the middle of: the moment for a question nobody asked for.
    pub fn idle(&self) -> bool {
        let picking = self.pick.browsing() || self.ws.is_some() && self.tab == Tab::Add;
        let midway = self.pending.is_some() || self.drift.is_some() || self.mods.moving;
        !(self.occupied() || picking || midway || self.editing_digits())
    }

    #[cfg(test)]
    pub fn banner_text(&self) -> Option<&str> {
        self.banner.as_ref().map(|b| b.0.as_str())
    }

    /// Saves the mod list after an edit and schedules a conflict analysis.
    pub fn changed(&mut self) {
        if let Some(Err(e)) = self.ws.as_ref().map(Workspace::save) {
            self.error(e.to_string());
        }
        self.dirty = true;
    }

    pub fn goto(&mut self, tab: Tab) {
        self.tab = tab;
        self.nav.reset();
        self.load_tab();
        // Measured on open only: `load_tab` also runs after every job.
        match tab {
            Tab::Storage => storage::load(self),
            Tab::Logs => crate::logs::load(self),
            _ => {}
        }
    }

    fn load_tab(&mut self) {
        match self.tab {
            Tab::History => history::load(self),
            Tab::Settings => settings::load(self),
            Tab::Mods | Tab::Add | Tab::Storage | Tab::Logs => {}
        }
    }

    fn finish(&mut self, r: Result<Then>) {
        // The update touches no workspace: nothing is re-read, unsaved settings edits stay.
        if self.updates.installing() {
            return crate::updates::finished(self, r);
        }
        self.nav.reset();
        match r {
            Ok(then) => then(self),
            Err(Error::Drift(files)) => {
                self.drift = Some(files);
                self.tab = Tab::Mods;
            }
            // Only a real choice opens the root picker; no candidate is a banner on the browser.
            Err(Error::AmbiguousRoot {
                candidates,
                choices,
            }) if candidates.len() > 1 && !choices.is_empty() => {
                self.add.stage = add::Stage::Roots(choices)
            }
            Err(Error::NeedsTeam(likely)) => {
                self.add.kits = false;
                self.add.stage = add::team_stage(self.cache.as_deref(), likely)
            }
            Err(Error::NeedsKitTeam(likely)) => {
                self.add.kits = true;
                self.add.stage = add::team_stage(self.cache.as_deref(), likely)
            }
            Err(Error::NeedsSlot(team)) => self.add.stage = add::slot_stage(team),
            Err(e) => self.error(e.to_string()),
        }
        self.refresh();
    }

    /// Re-reads the workspace from disk after a job and checks for an interrupted apply.
    fn refresh(&mut self) {
        let Some(dir) = self.ws.as_ref().map(|w| w.dir.clone()) else {
            return;
        };
        match Workspace::open(&dir) {
            Ok(ws) => {
                let hist = ws.history().unwrap_or_default();
                let complete = hist.iter().rev().find(|g| g.1.status == Status::Complete);
                self.applied = complete.map(|g| (g.0, g.1.mods.clone()));
                let mut pending = hist.iter().filter(|g| g.1.status == Status::InProgress);
                self.pending = pending.next_back().map(|g| g.0);
                self.ws = Some(ws);
            }
            Err(e) => self.error(e.to_string()),
        }
        self.dirty = true;
        self.load_tab();
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Init(game, prefix) => {
                let dir = self.ws_dir_for(&game);
                let label = "Scanning the game: listing its files (a few seconds)…";
                self.run(label, move || opened(Workspace::init(&dir, &game, prefix)?));
            }
            Act::Open(dir) => self.open(dir),
            Act::Apply => self.with_ws("Applying the mods…", |ws| {
                let list = ws.enabled();
                let n = ws.apply(&list, "apply", true, true)?.1.unwrap_or(0);
                done(format!("Applied as generation {n}."))
            }),
            Act::Rollback(n) => self.with_ws("Going back…", move |ws| {
                let m = ws.rollback(n, true)?.1.unwrap_or(0);
                let msg = format!("Back to generation {n} (recorded as generation {m}).");
                done(msg)
            }),
            Act::SaveSettings => settings::save(self),
            Act::Free(ids, staging) => storage::free(self, ids, staging),
            Act::Update => crate::updates::install(self),
            Act::Restart(gui) => match crate::updates::relaunch(&gui) {
                Ok(()) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => self.error(e.to_string()),
            },
            Act::Quit => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    /// Recomputes the conflicts in the background whenever the list changed.
    fn analyze(&mut self) {
        if let Some(r) = self.analysis.as_ref().and_then(Job::poll) {
            self.analysis = None;
            match r {
                Ok(c) if !self.dirty => self.conflicts = c,
                Ok(_) => {}
                Err(e) => self.error(e.to_string()),
            }
        }
        if let (true, None, Some(ws), Some(c)) = (self.dirty, &self.analysis, &self.ws, &self.cache)
        {
            let (c, list) = (c.clone(), ws.enabled());
            self.dirty = false;
            self.analysis = Some(Job::spawn(&self.ctx, "", move || {
                Ok(build(&c.t, &c.base, &c.pkgs, &list)?.conflicts)
            }));
        }
    }

    /// The bottom dock: the tab bar (L1/R1, the current tab a white pill) over the legend of
    /// the current screen's controls.
    fn dock(&mut self, ui: &mut Ui, hints: &[Hint]) {
        use crate::theme::{display, glyph};
        if self.ws.is_some() && self.confirm.is_none() && self.busy.is_none() {
            let i = TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0);
            let mut to = None;
            if self.nav.take(Action::PrevTab) {
                to = Some(TABS[(i + TABS.len() - 1) % TABS.len()].0);
            }
            if self.nav.take(Action::NextTab) {
                to = Some(TABS[(i + 1) % TABS.len()].0);
            }
            let frame = Frame::new()
                .fill(crate::ui::surface())
                .corner_radius(20)
                .inner_margin(4);
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    let h = 32.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(44.0, h), egui::Sense::hover());
                    glyph(ui.painter(), r.center(), "L1", ui::TEXT2, 24.0);
                    let w = (ui.available_width() - 48.0) / TABS.len() as f32;
                    for (t, title) in TABS {
                        let (r, resp) =
                            ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
                        let current = self.tab == t;
                        if current {
                            ui.painter().rect_filled(r, h / 2.0, ui::ACCENT);
                        }
                        let color = if current { ui::ACCENT_INK } else { ui::TEXT };
                        let mut g = ui
                            .painter()
                            .layout_no_wrap(title.into(), display(19.0), color);
                        // Six tabs on a narrow screen (1280x800 at 1.6): shrink, never overlap.
                        if g.size().x > w - 12.0 {
                            let size = (19.0 * (w - 12.0) / g.size().x).max(12.0);
                            g = ui
                                .painter()
                                .layout_no_wrap(title.into(), display(size), color);
                        }
                        ui.painter().galley(r.center() - g.size() / 2.0, g, color);
                        if resp.clicked() {
                            to = Some(t);
                        }
                    }
                    let (r, _) = ui.allocate_exact_size(egui::vec2(44.0, h), egui::Sense::hover());
                    glyph(ui.painter(), r.center(), "R1", ui::TEXT2, 24.0);
                });
            });
            if let Some(t) = to {
                self.goto(t);
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for (keys, what) in hints {
                legend_keys(ui, keys);
                ui.label(
                    RichText::new(*what)
                        .font(crate::theme::semi(14.0))
                        .color(ui::TEXT2),
                );
                ui.add_space(S2);
            }
            let credit = crate::theme::BACKGROUNDS[self.bg % crate::theme::BACKGROUNDS.len()].1;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("Photograph: {credit}"))
                        .size(11.0)
                        .color(ui::MUTED),
                );
            });
        });
    }

    fn banner(&mut self, ui: &mut Ui) {
        let Some((msg, is_error)) = &self.banner else {
            return;
        };
        let mut close = self.nav.take(Action::Back);
        let (icon, color) = match is_error {
            true => ("⚠", WARNING),
            false => ("ℹ", ui.visuals().text_color()),
        };
        let frame = Frame::new()
            .fill(crate::ui::surface())
            .corner_radius(ui::RADIUS);
        // Dismiss first from the right, then the text wraps in the width left: a long message
        // never widens the screen (which pushed the action column out of view).
        frame.inner_margin(S2).show(ui, |ui| {
            let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Min), |ui| {
                close |= ui.small_button("Dismiss").clicked();
                let text = RichText::new(format!("{icon} {msg}")).color(color);
                ui.add(egui::Label::new(text).wrap());
            });
        });
        ui.add_space(S2);
        if close {
            self.banner = None;
        }
    }

    fn confirm(&mut self, ui: &mut Ui) {
        let Some(c) = &self.confirm else {
            return;
        };
        let back = self.nav.take(Action::Back);
        ui.heading(&c.title);
        ui.add_space(S2);
        ui::body(ui, |ui| ui::card(ui, "", |ui| ui.monospace(&c.body)));
        // Deleting files starts on Cancel, and so does the update question (it comes up unasked).
        let focus = usize::from(!matches!(c.act, Act::Free(..) | Act::Update));
        let pressed = ui::actions_focus(ui, &mut self.nav, &[&c.no, &c.yes], focus);
        if c.quiet() {
            // A tap counts no more than a key, and must not leave the focus on its button.
            self.nav.set_focus(focus);
            return self.ctx.request_repaint_after(Duration::from_millis(100));
        }
        let yes = pressed == Some(1);
        if yes || back || pressed.is_some() {
            let c = self.confirm.take().expect("confirm shown");
            self.nav.set_focus(c.back_focus);
            match (yes, c.act) {
                (true, act) => self.act(act),
                (false, Act::Update) => crate::updates::declined(self),
                (false, _) => {}
            }
        }
    }

    /// The controls of the current screen, for the hint bar.
    pub fn hints(&self) -> Vec<Hint> {
        let (ud, lr) = ("⏶⏷", "◀▶");
        let mut h: Vec<Hint> = match (&self.ws, self.tab) {
            _ if self.updates.installing() => return vec![(B, "Cancel")],
            _ if self.busy.is_some() => return Vec::new(),
            _ if self.confirm.is_some() => return vec![(A, "Select"), (B, "Cancel")],
            (None, _) if self.pick.browsing() => vec![(A, "Open"), (B, "Up one folder")],
            (None, _) => vec![(A, "Select"), (B, "Quit")],
            (_, Tab::Mods) if self.pending.is_some() => vec![(A, "Select"), (B, "Quit")],
            (_, Tab::Mods) if self.drift.is_some() => vec![(A, "Select"), (B, "Close")],
            (_, Tab::Mods) if self.mods.moving => vec![(ud, "Carry"), ("[A]/[B]/[Y]", "Drop")],
            (_, Tab::Mods) => vec![(A, "Switch"), (Y, "Move"), ("[X]", "Filter"), (B, "Quit")],
            (_, Tab::Settings | Tab::Add) if self.editing_digits() => {
                vec![(lr, "Digit"), (ud, "Change"), (A, "Done")]
            }
            (_, Tab::Add) => match self.add.stage {
                Stage::Browse => vec![(A, "Open"), (B, "Up one folder")],
                Stage::Preview(_) => vec![(A, "Select"), (B, "Back")],
                _ => vec![(A, "Select"), (B, "Cancel")],
            },
            (_, Tab::History) => vec![(A, "Go back"), (B, "Quit")],
            (_, Tab::Settings) => vec![("[A]/◀▶", "Change"), (B, "Quit")],
            (_, Tab::Storage) => vec![(A, "Select"), (B, "Quit")],
            (_, Tab::Logs) if self.logs.viewing() => {
                let x = ["Errors only", "All lines"][usize::from(self.logs.errors_only())];
                vec![(ud, "Scroll"), ("[X]", x), (B, "Back")]
            }
            (_, Tab::Logs) => vec![(A, "Open"), (B, "Quit")],
        };
        if self.banner.is_some() {
            h.retain(|k| k.0 != B);
            h.push((B, "Dismiss"));
        }
        // The last frame drew an action column (a long list's buttons, on the right).
        let mods = self.tab == Tab::Mods && self.ws.is_some();
        if self.nav.has_column() && !self.editing_digits() && !self.mods.moving && !mods {
            h.push(("▶/[Start]", "Actions"));
        }
        h
    }

    fn editing_digits(&self) -> bool {
        let team = matches!(&self.add.stage, Stage::Team(p) if p.editing);
        team && self.tab == Tab::Add || self.settings.editing() && self.tab == Tab::Settings
    }

    fn frame(&mut self, ui: &mut Ui) {
        if let Some(job) = &self.busy {
            ui.add_space(ui.available_height() / 3.0);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(S4));
                ui.add_space(S2);
                ui.label(&job.label);
                let s = job.started.elapsed().as_secs();
                ui.weak(format!("{}:{:02}", s / 60, s % 60));
                crate::updates::overlay(ui, &mut self.nav, &self.updates);
            });
            self.ctx.request_repaint_after(Duration::from_millis(500));
            return;
        }
        if self.confirm.is_some() {
            return self.confirm(ui);
        }
        if let Some(ws) = &self.ws {
            let on = ws.enabled().len();
            let off = ws.state.mods.len() - on;
            crate::theme::bug(ui, on, off, self.applied.as_ref().map(|a| a.0));
            ui.add_space(S1);
        }
        self.banner(ui);
        match (&self.ws, self.tab) {
            (None, _) => pick::show(self, ui),
            (_, Tab::Mods) => mods::show(self, ui),
            (_, Tab::Add) => add::show(self, ui),
            (_, Tab::History) => history::show(self, ui),
            (_, Tab::Settings) => settings::show(self, ui),
            (_, Tab::Storage) => storage::show(self, ui),
            (_, Tab::Logs) => crate::logs::show(self, ui),
        }
        // B that no screen used: ask before quitting (handhelds have no window close button).
        if self.nav.take(Action::Back) {
            let body = "The mod list is saved; unapplied changes stay pending.".into();
            self.ask("Quit fl-modman?", body, "Quit", Act::Quit);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if self.ctx.pixels_per_point() != self.scale {
            self.ctx.set_pixels_per_point(self.scale);
        }
        let actions = self.input.poll(&self.ctx);
        if self.input.gilrs.is_some() {
            self.ctx.request_repaint_after(Duration::from_millis(30));
        }
        if let Some(r) = self.busy.as_ref().and_then(Job::poll) {
            self.busy = None;
            self.finish(r);
        }
        self.analyze();
        crate::updates::poll(self);
        // A close while the update swaps the exes could leave none: it cancels the download.
        if self.updates.installing() && self.ctx.input(|i| i.viewport().close_requested()) {
            self.ctx
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.updates.cancel_download();
        }
        let quiet = self.confirm.as_ref().is_some_and(Confirm::quiet);
        self.nav
            .begin(match (self.busy.is_some(), self.updates.installing()) {
                _ if quiet => Vec::new(),
                (false, _) => actions,
                // B cancels the download.
                (true, true) => actions.into_iter().filter(|a| *a == Action::Back).collect(),
                (true, false) => Vec::new(),
            });
        if self.nav.take(Action::Background) {
            self.bg = (self.bg + 1) % crate::theme::BACKGROUNDS.len();
            crate::theme::save_background(self.bg);
            let (name, credit, _) = crate::theme::BACKGROUNDS[self.bg];
            self.info(format!("Background: {name} (photograph: {credit})"));
        }
        self.backdrop.paint(&self.ctx, self.bg);
        let hints = self.hints();
        let bar = Frame::new().inner_margin(Margin {
            left: S3 as i8,
            right: S3 as i8,
            top: 0,
            bottom: S1 as i8,
        });
        Panel::bottom("dock")
            .frame(bar)
            .resizable(false)
            .show_separator_line(false)
            .show(ui, |ui| self.dock(ui, &hints));
        // Top 32: the Ally's Gaming Mode overlay covers the first pixels.
        let margin = Margin {
            left: S3 as i8,
            right: S3 as i8,
            top: 32,
            bottom: S1 as i8,
        };
        let panel = Frame::central_panel(ui.style()).inner_margin(margin);
        CentralPanel::default()
            .frame(panel)
            .show(ui, |ui| self.frame(ui));
        self.nav.end();
    }
}

/// The keys of one legend entry: `[A]` style names become pad glyphs in the button's colour,
/// anything else (arrows, `L1/R1`) stays text.
fn legend_keys(ui: &mut Ui, keys: &str) {
    for k in keys.split('/') {
        match k.strip_prefix('[').and_then(|k| k.strip_suffix(']')) {
            Some(name) => {
                let color = match name {
                    "A" => ui::PAD_A,
                    "B" => ui::PAD_B,
                    "Y" => ui::PAD_Y,
                    _ => ui::TEXT2,
                };
                let w = if name.len() > 1 {
                    14.0 + 8.0 * name.len() as f32
                } else {
                    20.0
                };
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), egui::Sense::hover());
                crate::theme::glyph(ui.painter(), r.center(), name, color, 20.0);
            }
            None => drop(ui.label(RichText::new(k).color(ui::TEXT2))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::NumPicker;
    fn hint_text(h: &[Hint]) -> String {
        let parts: Vec<String> = h.iter().map(|(k, v)| format!("{k} {v}")).collect();
        parts.join("    ")
    }

    #[test]
    fn a_question_says_cancel_and_takes_input_at_once_unless_told_otherwise() {
        let mut app = App::default();
        app.ask("Quit?", String::new(), "Quit", Act::Quit);
        let c = app.confirm.as_ref().unwrap();
        assert_eq!((c.no.as_str(), c.quiet()), ("Cancel", false));
        let c = app.question("Update?", String::new(), "Update now", Act::Update);
        c.no = "Later".into();
        c.quiet_until = Some(Instant::now() + Duration::from_secs(3600));
        assert!(c.quiet());
        c.quiet_until = Some(Instant::now() - Duration::from_millis(1));
        assert!(!c.quiet() && c.no == "Later");
    }

    #[test]
    fn the_hint_bar_lists_the_controls_of_each_screen() {
        let mut app = App::default();
        let hints = |app: &App| hint_text(&app.hints());
        assert_eq!(hints(&app), "[A] Select    [B] Quit");
        let (dir, t, state) = (PathBuf::new(), Target::fl27(), Default::default());
        app.ws = Some(Workspace { dir, t, state });
        // The dock shows L1/R1 on the tab bar, so the legend no longer lists them.
        let tabs = "";
        assert_eq!(
            hints(&app),
            "[A] Switch    [Y] Move    [X] Filter    [B] Quit"
        );
        app.mods.moving = true;
        assert_eq!(hints(&app), format!("⏶⏷ Carry    [A]/[B]/[Y] Drop{tabs}"));
        app.tab = Tab::Add;
        assert_eq!(hints(&app), format!("[A] Open    [B] Up one folder{tabs}"));
        let mut picker = NumPicker::new(5, 0);
        picker.editing = true;
        app.add.stage = Stage::Team(picker);
        let digits = format!("◀▶ Digit    ⏶⏷ Change    [A] Done{tabs}");
        assert_eq!(hints(&app), digits);
        app.tab = Tab::Settings;
        assert_eq!(hints(&app), format!("[A]/◀▶ Change    [B] Quit{tabs}"));
        app.tab = Tab::Storage;
        assert_eq!(hints(&app), format!("[A] Select    [B] Quit{tabs}"));
        app.tab = Tab::Logs;
        assert_eq!(hints(&app), "[A] Open    [B] Quit");
        app.tab = Tab::Storage;
        app.mods.moving = false;
        app.nav.begin(Vec::new());
        app.nav.column();
        app.nav.register(false);
        app.nav.end();
        let column = "    ▶/[Start] Actions";
        assert_eq!(hints(&app), format!("[A] Select    [B] Quit{column}{tabs}"));
        app.nav.begin(Vec::new());
        app.nav.end();
        app.banner = Some(("saved".into(), false));
        assert_eq!(hints(&app), format!("[A] Select    [B] Dismiss{tabs}"));
        app.ask("Quit?", String::new(), "Quit", Act::Quit);
        assert_eq!(hints(&app), "[A] Select    [B] Cancel");
    }
}
