//! My mods (main screen): the ordered list where the lower mod wins (grilling Q5), toggles,
//! move mode (Y + D-pad) and mouse drag, conflict badges, and Apply with a plan summary. An
//! interrupted apply or drift replaces the list with the choices the engine allows.

use std::collections::BTreeMap;

use eframe::egui::epaint::QuadraticBezierShape;
use eframe::egui::{
    Align, Button, Color32, Frame, Label, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use fl_core::build::Conflict;
use fl_core::plan::{Op, Plan, human_size};

use crate::app::{Act, App, done};
use crate::formation;
use crate::input::Action;
use crate::theme;
use crate::ui::{self, ACCENT_INK, MUTED, S1, S2, WARNING};

#[derive(Default)]
pub struct Mods {
    pub moving: bool,
    /// The "Already installed" card is expanded (collapsed by default).
    base_open: bool,
    pub filter: Filter,
    /// How many focus indexes the base rows take this frame (they come first).
    base_rows: usize,
    /// The mod the board caption shows and since when (for its fade).
    shown: Option<(String, std::time::Instant)>,
}

/// The collapsed / expanded header of the base card: (label, meta).
pub fn base_header(n: usize, open: bool) -> (String, String) {
    let arrow = if open { "⏷" } else { "▶" };
    (format!("{arrow}  Already in the game"), format!("{n}"))
}

/// The files `id` wins over other mods and loses to them, summed over its conflicts.
pub fn overlap(id: &str, conflicts: &[Conflict]) -> (usize, usize) {
    let sum = |f: &dyn Fn(&Conflict) -> bool| {
        conflicts
            .iter()
            .filter(|c| f(c))
            .map(|c| c.items.len())
            .sum()
    };
    (sum(&|c| c.winner == id), sum(&|c| c.loser == id))
}

/// The plan as the confirm dialog shows it.
pub fn plan_summary(plan: &Plan) -> String {
    let (mut puts, mut bytes, mut dels, mut docs) = (0, 0, 0, Vec::new());
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    let in_link = |p: &str| {
        plan.dir_links.iter().any(|l| {
            p.len() > l.path.len() && p.starts_with(&l.path) && p.as_bytes()[l.path.len()] == b'/'
        })
    };
    for op in &plan.ops {
        match op {
            Op::Put {
                path,
                size,
                by: who,
                ..
            } => {
                if in_link(path) {
                    continue;
                }
                (puts, bytes) = (puts + 1, bytes + size);
                *by.entry(who.as_deref().unwrap_or("game (restored)"))
                    .or_default() += 1;
            }
            Op::Del { .. } => dels += 1,
            Op::Doc { path, .. } => docs.push(path.rsplit('/').next().unwrap_or(path)),
        }
    }
    let mut s = String::new();
    if !plan.dir_links.is_empty() {
        let files: usize = plan.dir_links.iter().map(|l| l.files).sum();
        let size: u64 = plan.dir_links.iter().map(|l| l.bytes).sum();
        s += &format!(
            "Link {} folder(s) ({files} file(s), {})\n",
            plan.dir_links.len(),
            human_size(size)
        );
        let mut link_by: BTreeMap<&str, usize> = BTreeMap::new();
        for l in &plan.dir_links {
            *link_by.entry(&l.by).or_default() += 1;
        }
        for (who, n) in link_by {
            s += &format!("    {n} folder(s) from {who}\n");
        }
    }
    if puts > 0 || plan.dir_links.is_empty() {
        s += &format!("Place {puts} file(s), {}\n", human_size(bytes));
        for (who, n) in by {
            s += &format!("    {n} from {who}\n");
        }
    }
    s += &format!("Remove {dels} file(s)\nUpdate {} document(s)", docs.len());
    if !docs.is_empty() {
        s += &format!(": {}", docs.join(", "));
    }
    let n = plan.conflicts.len();
    s += &format!("\n{n} conflict(s), the lower mod wins\n");
    for c in &plan.conflicts {
        s += &format!("    {c}\n");
    }
    for w in &plan.warnings {
        // A hide travels as a warning (`hide <path>  <mod>`); show it as what it is.
        match w.strip_prefix("hide ") {
            Some(h) => s += &format!("Hide {h}\n"),
            None => s += &format!("Warning: {w}\n"),
        }
    }
    s
}

fn pending(app: &mut App, ui: &mut Ui, n: u32) {
    ui.heading(RichText::new(format!("Generation {n} was interrupted")).color(WARNING));
    ui::body(ui, |ui| {
        ui.label("An apply stopped halfway: finish it, or roll back to the last complete one.");
    });
    if let Some(i) = ui::actions(ui, &mut app.nav, &["Roll back", "Finish"]) {
        let finish = i == 1;
        app.with_ws("Recovering…", move |ws| {
            let n = ws.recover(finish)?;
            let how = if finish { "finished" } else { "rolled back" };
            done(format!("Generation {n} {how}."))
        });
    }
}

fn drift(app: &mut App, ui: &mut Ui, files: &[String]) {
    let title = format!("{} file(s) changed outside fl-modman", files.len());
    ui.heading(RichText::new(title).color(WARNING));
    let back = app.nav.take(Action::Back);
    let labels = ["Close", "Restore", "Accept as new base"];
    let split = ui::Split::new(ui, &labels);
    split.body(ui, |ui| {
        ui.label(
            "A game update or a hand edit changed them. Accept them as the new base (the next \
             Apply re-applies your mods), or restore what fl-modman placed.",
        );
        ui::card(ui, "Changed files", |ui| {
            files.iter().take(200).for_each(|f| drop(ui.weak(f)));
        });
    });
    let pressed = split.actions(ui, &mut app.nav, &labels);
    if back || pressed.is_some() {
        app.drift = None;
    }
    if pressed == Some(2) {
        app.with_ws("Taking the changed files into the base…", |ws| {
            let n = ws.accept_drift()?.len();
            done(format!(
                "{n} file(s) taken into the base; press Apply changes to re-apply the mods."
            ))
        });
    }
    if pressed == Some(1) {
        app.with_ws("Restoring…", |ws| {
            ws.restore()?;
            done("Restored what fl-modman placed.".into())
        });
    }
}

/// Which mods the list shows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    On,
    Off,
}

impl Filter {
    fn next(self) -> Self {
        match self {
            Filter::All => Filter::On,
            Filter::On => Filter::Off,
            Filter::Off => Filter::All,
        }
    }
}

/// The kind of a managed mod ("Lua", "Livecpk", …), from the cache's meta line.
fn kind(app: &App, id: &str) -> String {
    let meta = app.cache.as_ref().map(|c| c.meta(id)).unwrap_or_default();
    meta.split(" · ").next().unwrap_or("Loose").to_string()
}

/// The lines of the pitch, attack first.
const LINES: [&str; 6] = ["Stadium", "Kits", "Lua", "Livecpk", "Download", "Loose"];
const PAGE: usize = 6;
const ROW: f32 = 40.0;
const CUT: f32 = 14.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    if let Some(n) = app.pending {
        return pending(app, ui, n);
    }
    if let Some(files) = app.drift.clone() {
        return drift(app, ui, &files);
    }
    let Some(ws) = &app.ws else {
        return;
    };
    let (list, disabled) = (ws.state.mods.clone(), ws.state.disabled.clone());
    let enabled = ws.enabled();
    let applied = app
        .applied
        .as_ref()
        .map(|a| a.1.clone())
        .unwrap_or_default();
    let changes = formation::changes(&enabled, &applied);
    let n = list.len();

    let mut moving = app.mods.moving;
    if app.nav.take(Action::Filter) && !moving {
        app.mods.filter = app.mods.filter.next();
        app.nav.set_focus(0);
    }
    if moving {
        app.mods.filter = Filter::All;
    }
    let shown = |i: &usize| match app.mods.filter {
        Filter::All => true,
        Filter::On => !disabled.contains(&list[*i]),
        Filter::Off => disabled.contains(&list[*i]),
    };
    let visible: Vec<usize> = (0..n).filter(shown).collect();
    // The base comes first (it is the bottom layer: every mod loads over it); its rows take the
    // first focus indexes, so a mod's index is the focus minus `off`.
    let cache = app.cache.clone();
    let installed = cache.as_ref().map(|c| c.installed()).unwrap_or_default();
    let show_base = !installed.is_empty() && app.mods.filter == Filter::All;
    let off = match (show_base, app.mods.base_open) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 1 + installed.len(),
    };
    app.mods.base_rows = off;
    let focus = app.nav.focus;
    if app.nav.take(Action::PageUp) {
        app.nav.set_focus(focus.saturating_sub(PAGE));
    }
    if app.nav.take(Action::PageDown) {
        app.nav
            .set_focus((focus + PAGE).min((off + visible.len()).saturating_sub(1)));
    }
    let mfocus = app
        .nav
        .focus
        .checked_sub(off)
        .filter(|f| *f < visible.len());
    moving &= mfocus.is_some();
    let mut swap = None;
    if let (true, Some(focus)) = (moving, mfocus) {
        if app.nav.take(Action::Up) && focus > 0 {
            swap = Some((focus, focus - 1));
        } else if app.nav.take(Action::Down) && focus + 1 < n {
            swap = Some((focus, focus + 1));
        }
        moving &= !(app.nav.take(Action::Back) || app.nav.take(Action::Accept));
    }
    // Start applies from anywhere on this screen (Right still reaches the button).
    let mut apply = !moving && app.nav.take(Action::Column);

    let full = ui.available_rect_before_wrap();
    let gap = S2;
    let plan_w = (full.width() * 0.26).clamp(230.0, 330.0);
    let with_board = full.width() >= 820.0;
    let rest = full.width() - plan_w - gap * if with_board { 2.0 } else { 1.0 };
    let list_w = if with_board { rest * 0.5 } else { rest };
    let list_r = Rect::from_min_size(full.min, vec2(list_w, full.height()));
    let board_r = Rect::from_min_size(
        pos2(list_r.right() + gap, full.top()),
        vec2(rest - list_w, full.height()),
    );
    let plan_r = Rect::from_min_max(pos2(full.right() - plan_w, full.top()), full.max);

    // List: strips in load order
    let (mut toggle, mut drop_on) = (None, None);
    let mut lu = ui.new_child(UiBuilder::new().id_salt("list").max_rect(list_r));
    let filter_click = list_header(&mut lu, app.mods.filter, n, enabled.len());
    if let Some(f) = filter_click {
        app.mods.filter = f;
        app.nav.set_focus(0);
    }
    let area = ScrollArea::vertical()
        .auto_shrink([false; 2])
        .max_height(lu.available_height());
    area.show(&mut lu, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        if show_base {
            let (r, resp) =
                ui.allocate_exact_size(vec2(ui.available_width() - S1, ROW), Sense::click());
            let focused = app.nav.focus == app.nav.next_index();
            base_strip(ui, r, installed.len(), app.mods.base_open, focused);
            if app.nav.item_quiet(ui, &resp).0 {
                app.mods.base_open ^= true;
            }
            for (name, kind) in installed.iter().filter(|_| app.mods.base_open) {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width() - S1, ROW), Sense::click());
                let focused = app.nav.focus == app.nav.next_index();
                base_item(ui, r, name, kind, focused);
                app.nav.item_quiet(ui, &resp);
            }
            ui.add_space(S1);
        }
        for (vi, &li) in visible.iter().enumerate() {
            let id = &list[li];
            let on = !disabled.contains(id);
            let pending =
                changes.off.contains(id) || changes.on.contains(id) || changes.moved.contains(id);
            let hot = moving && Some(vi) == mfocus;
            let (r, resp) = ui.allocate_exact_size(
                vec2(ui.available_width() - S1, ROW),
                Sense::click_and_drag(),
            );
            let focused = app.nav.focus == app.nav.next_index();
            strip(ui, r, li + 1, id, &kind(app, id), on, pending, hot, focused);
            resp.dnd_set_drag_payload(li);
            if let Some(src) = resp.dnd_release_payload::<usize>() {
                drop_on = Some((*src, li));
            }
            if app.nav.item_quiet(ui, &resp).0 || app.nav.on_focused(Action::Toggle) {
                toggle = Some(li);
            }
            if app.nav.on_focused(Action::Move) {
                moving = !moving;
            }
        }
        if n == 0 {
            ui.weak("No managed mods yet: add one in Add mod.");
        }
    });

    // Board: the focused mod, the pitch and the bench
    let focused = mfocus
        .and_then(|f| visible.get(f))
        .map(|&li| list[li].clone());
    if with_board {
        let mut bu = ui.new_child(UiBuilder::new().id_salt("board").max_rect(board_r));
        if let Some(li) = board(
            app,
            &mut bu,
            board_r,
            &list,
            &disabled,
            &changes,
            focused.as_deref(),
        ) {
            match visible.iter().position(|v| *v == li) {
                Some(vi) => app.nav.set_focus(off + vi),
                None => {
                    // Shown again with every mod: the base rows come first.
                    app.mods.filter = Filter::All;
                    let base = usize::from(!installed.is_empty());
                    let open = if app.mods.base_open {
                        installed.len()
                    } else {
                        0
                    };
                    app.nav.set_focus(base + open * base + li);
                }
            }
        }
    }

    // Plan: the substitution board and Apply
    let mut pu = ui.new_child(UiBuilder::new().id_salt("plan").max_rect(plan_r));
    subs(&mut pu, &changes, &list);
    let btn = Rect::from_min_max(pos2(plan_r.left(), plan_r.bottom() - 52.0), plan_r.max);
    app.nav.column();
    let resp = pu.allocate_rect(btn, Sense::click());
    apply_button(&pu, btn, changes.count());
    apply |= app.nav.item(&pu, &resp);
    ui.advance_cursor_after_rect(full);

    app.mods.moving = moving;
    let Some(ws) = &mut app.ws else {
        return;
    };
    if let Some(i) = toggle.filter(|_| !moving) {
        let id = &ws.state.mods[i];
        if !ws.state.disabled.remove(id) {
            ws.state.disabled.insert(id.clone());
        }
        app.changed();
    } else if let Some((from, to)) = swap.or(drop_on).filter(|(a, b)| a != b) {
        let m = ws.state.mods.remove(from);
        ws.state.mods.insert(to, m);
        app.nav.set_focus(off + to);
        app.changed();
    }
    if apply {
        let summary = change_lines(&changes);
        app.with_ws("Checking the game files…", move |ws| {
            ws.refuse_running()?;
            let list = ws.enabled();
            let plan = ws.apply(&list, "apply", false, true)?.0;
            Ok(Box::new(move |app: &mut App| match plan.ops.is_empty() {
                true => app.info("Nothing to change: the game already matches the list."),
                false => app.ask(
                    "Apply to the game?",
                    format!("{summary}{}", plan_summary(&plan)),
                    "Apply",
                    Act::Apply,
                ),
            }))
        });
    }
}

/// "Off: a, b" / "On: c" / "Moved: d", one line each, for the confirm.
pub fn change_lines(c: &formation::Changes) -> String {
    let mut s = String::new();
    for (label, ids) in [("Off", &c.off), ("On", &c.on), ("Moved", &c.moved)] {
        if !ids.is_empty() {
            s += &format!("{label}: {}\n", ids.join(", "));
        }
    }
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// "Load order" on a plate and the All / On / Off pills; the pill clicked, if any.
fn list_header(ui: &mut Ui, f: Filter, total: usize, on: usize) -> Option<Filter> {
    let mut picked = None;
    ui.horizontal(|ui| {
        let g = ui
            .painter()
            .layout_no_wrap("Load order".into(), theme::display(18.0), ACCENT_INK);
        let (r, _) =
            ui.allocate_exact_size(vec2(g.size().x + 2.0 * S2 + CUT, 30.0), Sense::hover());
        theme::plate(ui.painter(), r, ui::ACCENT, CUT, false);
        ui.painter().galley(
            pos2(r.left() + S2, r.center().y - g.size().y / 2.0),
            g,
            ACCENT_INK,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let pills = [
                (Filter::Off, "Off", total - on),
                (Filter::On, "On", on),
                (Filter::All, "All", total),
            ];
            for (which, label, count) in pills {
                let current = f == which;
                let text = RichText::new(format!("{label} {count}")).font(theme::display(15.0));
                let text = text.color(if current { ACCENT_INK } else { ui::TEXT2 });
                let b = Button::new(text)
                    .fill(if current { ui::ACCENT } else { ui::plate() })
                    .corner_radius(12);
                if ui.add(b.stroke(Stroke::NONE)).clicked() {
                    picked = Some(which);
                }
            }
        });
    });
    ui.add_space(S1);
    picked
}

/// The base header strip: a block with the count, "Already in the game", open or closed.
fn base_strip(ui: &Ui, r: Rect, n: usize, open: bool, focused: bool) {
    let p = ui.painter();
    let fill = if focused { ui::ACCENT } else { ui::panel_hi() };
    theme::plate(p, r, fill, CUT, false);
    let block = Rect::from_min_size(r.min, vec2(40.0, r.height()));
    p.rect_filled(block, 0.0, ui::TEXT2);
    let (text, count) = base_header(n, open);
    let g = p.layout_no_wrap(count, theme::display(18.0), ACCENT_INK);
    p.galley(block.center() - g.size() / 2.0, g, ACCENT_INK);
    let color = if focused { ACCENT_INK } else { ui::TEXT };
    let g = p.layout_no_wrap(text, theme::display(18.0), color);
    p.galley(
        pos2(block.right() + S2, r.center().y - g.size().y / 2.0),
        g,
        color,
    );
}

/// A base item: the kind's colour as a thin edge, the name in full colour, "in game" on the
/// right. Not switchable: fl-modman did not install it.
fn base_item(ui: &Ui, r: Rect, name: &str, kind: &str, focused: bool) {
    let p = ui.painter();
    let r = r.with_min_x(r.left() + S2);
    theme::plate(
        p,
        r,
        if focused { ui::ACCENT } else { ui::plate() },
        CUT,
        false,
    );
    p.rect_filled(
        Rect::from_min_size(r.min, vec2(5.0, r.height())),
        0.0,
        ui::kind_color(kind),
    );
    let tag = p.layout_no_wrap(format!("{kind}, in game"), theme::semi(13.0), MUTED);
    let tag_x = r.right() - CUT - S1 - tag.size().x;
    p.galley(pos2(tag_x, r.center().y - tag.size().y / 2.0), tag, MUTED);
    let name_color = if focused { ACCENT_INK } else { ui::TEXT2 };
    let g = p.layout_no_wrap(name.to_owned(), theme::display(17.0), name_color);
    let clip = Rect::from_min_max(
        pos2(r.left() + 5.0 + S2, r.top()),
        pos2(tag_x - S1, r.bottom()),
    );
    p.with_clip_rect(clip).galley(
        pos2(clip.left(), r.center().y - g.size().y / 2.0),
        g,
        ui::TEXT2,
    );
}

/// One strip: the position block in the kind colour (grey when off), the name, a lime underline
/// while the mod has an unapplied change, the focus-lime fill while it is being moved.
#[allow(clippy::too_many_arguments)]
fn strip(
    ui: &Ui,
    r: Rect,
    pos: usize,
    id: &str,
    kind: &str,
    on: bool,
    pending: bool,
    hot: bool,
    focused: bool,
) {
    let p = ui.painter();
    let fill = match () {
        _ if hot => ui::focus_color(),
        _ if focused => ui::ACCENT,
        _ => ui::plate(),
    };
    theme::plate(p, r, fill, CUT, false);
    let block = Rect::from_min_size(r.min, vec2(40.0, r.height()));
    p.rect_filled(
        block,
        0.0,
        if on {
            ui::kind_color(kind)
        } else {
            ui::panel_hi()
        },
    );
    let num_color = if on { ACCENT_INK } else { ui::TEXT2 };
    let g = p.layout_no_wrap(pos.to_string(), theme::display(18.0), num_color);
    p.galley(block.center() - g.size() / 2.0, g, num_color);
    let color = match () {
        _ if hot || focused => ACCENT_INK,
        _ if on => ui::TEXT,
        _ => ui::TEXT2,
    };
    let max_w = r.width() - 40.0 - 2.0 * S2 - CUT;
    let g = p.layout(id.to_owned(), theme::display(18.0), color, f32::INFINITY);
    let clip = Rect::from_min_size(pos2(block.right() + S2, r.top()), vec2(max_w, r.height()));
    p.with_clip_rect(clip)
        .galley(pos2(clip.left(), r.center().y - g.size().y / 2.0), g, color);
    if pending {
        let y = r.bottom() - 1.5;
        p.line_segment(
            [pos2(r.left(), y), pos2(r.right() - CUT, y)],
            Stroke::new(3.0, ui::focus_color()),
        );
    }
}

/// The chalkboard: the focused mod's caption, the switched-on mods on the pitch in lines by
/// kind, the switched-off ones on the bench. The list index of a token clicked, if any.
fn board(
    app: &mut App,
    ui: &mut Ui,
    r: Rect,
    list: &[String],
    disabled: &std::collections::BTreeSet<String>,
    changes: &formation::Changes,
    focused: Option<&str>,
) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    p.rect_filled(r, ui::RADIUS, ui::slate());
    let inner = r.shrink(S2);
    // Caption, fading in when the focused mod changes
    let now = std::time::Instant::now();
    if app.mods.shown.as_ref().map(|s| s.0.as_str()) != focused {
        app.mods.shown = focused.map(|f| (f.to_string(), now));
    }
    let alpha = app
        .mods
        .shown
        .as_ref()
        .map_or(1.0, |s| (now - s.1).as_secs_f32() / 0.2)
        .min(1.0);
    if alpha < 1.0 {
        ctx.request_repaint();
    }
    let cap_h = 64.0;
    if focused.is_none() && app.nav.focus < app.mods.base_rows {
        let n = app.cache.as_ref().map_or(0, |c| c.installed().len());
        let g = p.layout_no_wrap("Already in the game".into(), theme::display(24.0), ui::TEXT);
        p.galley(inner.min, g, ui::TEXT);
        let text = format!("{n} item(s) fl-modman did not install. They stay under every mod.");
        let g = p.layout(text, theme::semi(14.0), ui::TEXT2, inner.width());
        p.galley(pos2(inner.left(), inner.top() + 32.0), g, ui::TEXT2);
    }
    if let Some(id) = focused {
        let li = list.iter().position(|m| m == id).unwrap_or(0);
        let k = kind(app, id);
        let tint = |c: Color32| c.gamma_multiply(alpha);
        let no = p.layout_no_wrap(
            (li + 1).to_string(),
            theme::display(46.0),
            tint(ui::kind_color(&k)),
        );
        let no_w = no.size().x;
        p.galley(pos2(inner.left(), inner.top()), no, Color32::WHITE);
        let x = inner.left() + no_w + S2;
        let name = p.layout_no_wrap(id.to_owned(), theme::display(24.0), tint(ui::TEXT));
        p.with_clip_rect(Rect::from_min_max(
            pos2(x, inner.top()),
            pos2(inner.right(), inner.top() + 30.0),
        ))
        .galley(pos2(x, inner.top()), name, Color32::WHITE);
        let meta = app.cache.as_ref().map(|c| c.meta(id)).unwrap_or_default();
        let (won, lost) = overlap(id, &app.conflicts);
        let mut line = meta;
        if won > 0 {
            line += &format!("    wins {won} files");
        }
        if lost > 0 {
            line += &format!("    loses {lost} files");
        }
        let g = p.layout(line, theme::semi(14.0), tint(ui::TEXT2), inner.right() - x);
        p.galley(pos2(x, inner.top() + 32.0), g, Color32::WHITE);
    }
    // Pitch and bench
    // The bench grows to a second row when the switched-off mods need it.
    const BENCH_D: f32 = 26.0;
    const BENCH_CELL: f32 = 76.0;
    const BENCH_ROW: f32 = BENCH_D + 20.0;
    let off_n = list.iter().filter(|m| disabled.contains(*m)).count();
    let bench_per_row = (((inner.width() - 64.0) / (BENCH_CELL + 6.0)).floor() as usize).max(1);
    let bench_rows = off_n.div_ceil(bench_per_row).clamp(1, 2);
    let bench_h = 16.0 + bench_rows as f32 * BENCH_ROW;
    let pitch = Rect::from_min_max(
        pos2(inner.left(), inner.top() + cap_h + S1),
        pos2(inner.right(), inner.bottom() - bench_h - S1),
    );
    let chalk = Stroke::new(2.0, ui::CHALK);
    p.rect_stroke(pitch, 6.0, chalk, StrokeKind::Inside);
    p.line_segment(
        [
            pos2(pitch.left(), pitch.center().y),
            pos2(pitch.right(), pitch.center().y),
        ],
        chalk,
    );
    p.circle_stroke(
        pitch.center(),
        pitch.width().min(pitch.height()) * 0.17,
        chalk,
    );

    let kinds: Vec<String> = list.iter().map(|m| kind(app, m)).collect();
    let on: Vec<usize> = (0..list.len())
        .filter(|i| !disabled.contains(&list[*i]))
        .collect();
    let groups: Vec<Vec<usize>> = LINES
        .iter()
        .map(|l| {
            on.iter()
                .copied()
                .filter(|i| kinds[*i] == *l)
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect();
    // How many play now (switched on) and how many the game has (the last apply), so an empty
    // or changed pitch never reads as lost mods.
    let in_game = app.applied.as_ref().map_or(0, |a| a.1.len());
    let small = theme::semi(13.0);
    let g = p.layout_no_wrap(
        format!("{} on the pitch", on.len()),
        small.clone(),
        ui::TEXT2,
    );
    p.galley(pitch.min + vec2(S1, 6.0), g, ui::TEXT2);
    let g = p.layout_no_wrap(format!("{in_game} in the game"), small, ui::TEXT2);
    p.galley(
        pos2(pitch.right() - S1 - g.size().x, pitch.top() + 6.0),
        g,
        ui::TEXT2,
    );
    if on.is_empty() {
        let g = p.layout_no_wrap("No mods on the pitch".into(), theme::display(18.0), MUTED);
        p.galley(
            pitch.center() - g.size() / 2.0 + vec2(0.0, -pitch.height() * 0.25),
            g,
            MUTED,
        );
    }
    // The field below the corner counts; lines take the height their rows need, with the
    // spare height shared out between them.
    let field = pitch.with_min_y(pitch.top() + 24.0);
    let f = formation::fit(
        &groups.iter().map(Vec::len).collect::<Vec<_>>(),
        field.width() - S2,
        field.height() - S1,
    );
    let mut clicked = None;
    let per_row = (((field.width() - S2 + 8.0) / (f.cell + 8.0)).floor() as usize).max(1);
    let row_h = f.d + 22.0;
    let shown: Vec<Vec<usize>> = groups
        .iter()
        .map(|g| cap(g, f.cap, list, focused))
        .collect();
    let total_rows: usize = shown.iter().map(|g| g.len().div_ceil(per_row)).sum();
    let spare = (field.height() - total_rows as f32 * row_h).max(0.0) / (shown.len() + 1) as f32;
    let mut top = field.top() + spare;
    let mut placed: Vec<(usize, Pos2)> = Vec::new();
    for g in &shown {
        for (k, t) in g.iter().enumerate() {
            let (row, col) = (k / per_row, k % per_row);
            let in_row = (g.len() - row * per_row).min(per_row);
            let x0 = field.center().x - (in_row as f32 * (f.cell + 8.0) - 8.0) / 2.0;
            let c = pos2(
                x0 + col as f32 * (f.cell + 8.0) + f.cell / 2.0,
                top + row as f32 * row_h + f.d / 2.0,
            );
            placed.push((*t, c));
        }
        top += g.len().div_ceil(per_row) as f32 * row_h + spare;
    }
    // Overlaps: a faint chalk line for every conflict; the focused mod's in green (it wins) or
    // red (it loses), with the number of files halfway along.
    let at = |id: &str| {
        let li = list.iter().position(|m| m == id)?;
        placed.iter().find(|(t, _)| *t == li).map(|(_, c)| *c)
    };
    for c in &app.conflicts {
        let (Some(a), Some(b)) = (at(&c.winner), at(&c.loser)) else {
            continue;
        };
        // An arc bowing upwards, so the line never runs over the tokens between the two.
        let along = b - a;
        let mut bend = vec2(-along.y, along.x).normalized();
        if bend.y > 0.0 {
            bend = -bend;
        }
        let ctrl = a + along / 2.0 + bend * (along.length() * 0.3 + f.d);
        let arc = |stroke: Stroke| {
            QuadraticBezierShape::from_points_stroke(
                [a, ctrl, b],
                false,
                Color32::TRANSPARENT,
                stroke,
            )
        };
        let mine = focused.is_some_and(|f| f == c.winner || f == c.loser);
        if !mine {
            p.add(arc(Stroke::new(1.5, ui::CHALK)));
            continue;
        }
        let color = if focused == Some(c.winner.as_str()) {
            ui::ON
        } else {
            ui::OFF
        };
        p.add(arc(Stroke::new(3.0, color)));
        let mid = pos2(
            0.25 * a.x + 0.5 * ctrl.x + 0.25 * b.x,
            0.25 * a.y + 0.5 * ctrl.y + 0.25 * b.y,
        );
        let g = p.layout_no_wrap(c.items.len().to_string(), theme::display(14.0), ACCENT_INK);
        let pill = Rect::from_center_size(mid, g.size() + vec2(12.0, 4.0));
        p.rect_filled(pill, pill.height() / 2.0, color);
        p.galley(pill.center() - g.size() / 2.0, g, ACCENT_INK);
    }
    for (t, c) in placed {
        let fill = kinds.get(t).map_or(ui::TEXT2, |k| ui::kind_color(k));
        if let Some(li) = token(
            ui, &ctx, t, c, f.d, list, changes, focused, true, fill, f.cell,
        ) {
            clicked = Some(li);
        }
    }
    let bench = Rect::from_min_max(pos2(inner.left(), inner.bottom() - bench_h), inner.max);
    p.rect_filled(bench, 6.0, ui::plate());
    let label = p.layout_no_wrap("Bench".into(), theme::display(13.0), MUTED);
    p.galley(
        pos2(bench.left() + S1, bench.center().y - label.size().y / 2.0),
        label,
        MUTED,
    );
    let off: Vec<usize> = (0..list.len())
        .filter(|i| disabled.contains(&list[*i]))
        .collect();
    let (d, cell, per_row) = (BENCH_D, BENCH_CELL, bench_per_row);
    let shown = cap(&off, per_row * 2, list, focused);
    for (k, t) in shown.iter().enumerate() {
        let (row, col) = (k / per_row, k % per_row);
        let c = pos2(
            bench.left() + 56.0 + col as f32 * (cell + 6.0) + cell / 2.0,
            bench.top() + 8.0 + row as f32 * BENCH_ROW + d / 2.0,
        );
        if let Some(li) = token(
            ui,
            &ctx,
            *t,
            c,
            d,
            list,
            changes,
            focused,
            false,
            ui::panel_hi(),
            cell,
        ) {
            clicked = Some(li);
        }
    }
    clicked
}

/// A line's tokens, at most `cap`: the last slot becomes "+N" (`usize::MAX`), and the focused
/// mod stays visible even past the cap.
fn cap(g: &[usize], cap: usize, list: &[String], focused: Option<&str>) -> Vec<usize> {
    if g.len() <= cap {
        return g.to_vec();
    }
    let mut keep: Vec<usize> = g[..cap - 1].to_vec();
    if let Some(fi) = g
        .iter()
        .position(|i| Some(list[*i].as_str()) == focused)
        .filter(|fi| *fi >= cap - 1)
    {
        keep[cap - 2] = g[fi];
    }
    keep.push(usize::MAX - (g.len() - keep.len()));
    keep
}

/// One token: a disc in the kind colour (grey on the bench) with the position; the name shows
/// on the focused token and on tokens with a change. It slides to a new place. The list index
/// when clicked.
#[allow(clippy::too_many_arguments)]
fn token(
    ui: &mut Ui,
    ctx: &eframe::egui::Context,
    li: usize,
    target: Pos2,
    d: f32,
    list: &[String],
    changes: &formation::Changes,
    focused: Option<&str>,
    on_pitch: bool,
    fill: Color32,
    label_w: f32,
) -> Option<usize> {
    let p = ui.painter().clone();
    if li > list.len() {
        // "+N"
        let more = usize::MAX - li;
        p.circle_filled(target, d / 2.0, ui::panel_hi());
        let g = p.layout_no_wrap(
            format!("+{more}"),
            theme::display((d * 0.42).max(11.0)),
            ui::TEXT,
        );
        p.galley(target - g.size() / 2.0, g, ui::TEXT);
        return None;
    }
    let id = &list[li];
    let x = ctx.animate_value_with_time(ui.make_persistent_id(("tok-x", id)), target.x, 0.22);
    let y = ctx.animate_value_with_time(ui.make_persistent_id(("tok-y", id)), target.y, 0.22);
    let c = pos2(x, y);
    let fill = if on_pitch { fill } else { ui::panel_hi() };
    p.circle_filled(c, d / 2.0, fill);
    let ring = match () {
        _ if Some(id.as_str()) == focused => Some(ui::focus_color()),
        _ if changes.on.contains(id) => Some(ui::ON),
        _ if changes.off.contains(id) => Some(ui::OFF),
        _ if changes.moved.contains(id) => Some(ui::focus_color()),
        _ => None,
    };
    if let Some(color) = ring {
        p.circle_stroke(c, d / 2.0 + 2.5, Stroke::new(2.5, color));
    }
    let small = d < 24.0;
    if !small || Some(id.as_str()) == focused {
        let color = if on_pitch { ACCENT_INK } else { ui::TEXT2 };
        let g = p.layout_no_wrap(
            (li + 1).to_string(),
            theme::display((d * 0.46).max(11.0)),
            color,
        );
        p.galley(c - g.size() / 2.0, g, color);
    }
    if ring.is_some() {
        let g = fitted(
            &p,
            &formation::short(id),
            theme::semi(11.0),
            ui::TEXT,
            label_w,
        );
        p.galley(
            pos2(c.x - g.size().x / 2.0, c.y + d / 2.0 + 3.0),
            g,
            ui::TEXT,
        );
    }
    let r = Rect::from_center_size(c, vec2(d + 6.0, d + 6.0));
    let resp = ui.interact(r, ui.make_persistent_id(("tok", id)), Sense::click());
    resp.on_hover_text(id).clicked().then_some(li)
}

/// `text` on one line, cut with "…" to `max_w`.
fn fitted(
    p: &eframe::egui::Painter,
    text: &str,
    font: eframe::egui::FontId,
    color: Color32,
    max_w: f32,
) -> std::sync::Arc<eframe::egui::Galley> {
    let g = p.layout_no_wrap(text.to_owned(), font.clone(), color);
    if g.size().x <= max_w {
        return g;
    }
    let mut t: Vec<char> = text.chars().collect();
    while t.len() > 1 {
        t.pop();
        let s: String = t.iter().collect::<String>() + "…";
        let g = p.layout_no_wrap(s, font.clone(), color);
        if g.size().x <= max_w {
            return g;
        }
    }
    p.layout_no_wrap("…".into(), font, color)
}

/// The substitution board: Off, On and Moved, each only when it has a mod.
fn subs(ui: &mut Ui, c: &formation::Changes, list: &[String]) {
    let pos = |id: &String| list.iter().position(|m| m == id).map_or(0, |i| i + 1);
    let mut any = false;
    for (label, color, ids) in [
        ("Off", ui::OFF, &c.off),
        ("On", ui::ON, &c.on),
        ("Moved", ui::focus_color(), &c.moved),
    ] {
        if ids.is_empty() {
            continue;
        }
        any = true;
        Frame::new()
            .fill(ui::plate())
            .inner_margin(Margin::symmetric(S2 as i8, S1 as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new(label).font(theme::display(15.0)).color(color));
                for id in ids {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(pos(id).to_string())
                                .font(theme::display(20.0))
                                .color(color),
                        );
                        ui.add(
                            Label::new(
                                RichText::new(id).font(theme::display(20.0)).color(ui::TEXT),
                            )
                            .truncate(),
                        );
                    });
                }
            });
        ui.add_space(3.0);
    }
    if !any {
        ui.label(RichText::new("Nothing to apply.").color(MUTED));
    }
}

/// The Apply pill: white, the Start glyph, the number of changes.
fn apply_button(ui: &Ui, r: Rect, n: usize) {
    let p = ui.painter();
    p.rect_filled(r, r.height() / 2.0, ui::ACCENT);
    let label = if n > 0 {
        format!("Apply changes ({n})")
    } else {
        "Apply changes".into()
    };
    let g = p.layout_no_wrap(label, theme::display(19.0), ACCENT_INK);
    let glyph_w = 50.0;
    let x = r.center().x - (g.size().x + glyph_w) / 2.0;
    theme::glyph(p, pos2(x + 20.0, r.center().y), "Start", ACCENT_INK, 22.0);
    p.galley(
        pos2(x + glyph_w, r.center().y - g.size().y / 2.0),
        g,
        ACCENT_INK,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use fl_core::plan::Replaces;

    fn conflict(winner: &str, loser: &str, n: usize) -> Conflict {
        let items = (0..n).map(|i| format!("f{i}")).collect();
        let (winner, loser) = (winner.into(), loser.into());
        Conflict {
            winner,
            loser,
            items,
        }
    }

    #[test]
    fn the_base_card_starts_collapsed_with_a_count() {
        assert!(!Mods::default().base_open);
        let (label, meta) = base_header(12, false);
        assert_eq!(
            (label.as_str(), meta.as_str()),
            ("▶  Already in the game", "12")
        );
        assert!(base_header(12, true).0.starts_with('⏷'));
    }

    #[test]
    fn overlap_sums_the_files_won_and_lost() {
        let c = [
            conflict("b", "a", 3),
            conflict("c", "b", 1),
            conflict("b", "d", 2),
        ];
        assert_eq!(overlap("b", &c), (5, 1));
        assert_eq!(overlap("a", &c), (0, 3));
        assert_eq!(overlap("x", &c), (0, 0));
    }

    #[test]
    fn plan_summary_reports_a_directory_link_instead_of_its_files() {
        use fl_core::plan::DirLink;
        let put = |path: &str| Op::Put {
            path: path.into(),
            b3: String::new(),
            size: 1024,
            by: Some("a".into()),
            replaces: Replaces::Nothing,
        };
        let plan = Plan {
            target: "fl27".into(),
            base_snapshot: String::new(),
            exe_sha256: None,
            version: None,
            mods: vec!["a".into()],
            ops: vec![put("Pack/a.dds"), put("Pack/b.dds")],
            dir_links: vec![DirLink {
                path: "Pack".into(),
                by: "a".into(),
                files: 2,
                bytes: 2048,
            }],
            conflicts: vec![],
            warnings: vec![],
        };
        assert_eq!(
            plan_summary(&plan),
            "Link 1 folder(s) (2 file(s), 2.0 KiB)\n    1 folder(s) from a\n\
             Remove 0 file(s)\nUpdate 0 document(s)\n0 conflict(s), the lower mod wins\n"
        );
    }

    #[test]
    fn plan_summary_counts_puts_dels_docs_and_conflicts() {
        let put = |path: &str, by: Option<&str>| Op::Put {
            path: path.into(),
            b3: String::new(),
            size: 1024,
            by: by.map(String::from),
            replaces: Replaces::Nothing,
        };
        let plan = Plan {
            target: "fl27".into(),
            base_snapshot: String::new(),
            exe_sha256: None,
            version: None,
            mods: vec!["a".into(), "b".into()],
            dir_links: Vec::new(),
            ops: vec![
                Op::Del {
                    path: "x".into(),
                    size: 1,
                },
                put("p1", Some("b")),
                put("p2", Some("b")),
                put("p3", None),
                Op::Doc {
                    path: "SiderAddons/sider.ini".into(),
                    b3: String::new(),
                    size: 0,
                    changes: vec![],
                },
            ],
            conflicts: vec![conflict("b", "a", 2)],
            warnings: vec!["w".into(), "hide Data/dt18_all.cpk  ignite".into()],
        };
        assert_eq!(
            plan_summary(&plan),
            "Place 3 file(s), 3.0 KiB\n    2 from b\n    1 from game (restored)\nRemove 1 file(s)\n\
             Update 1 document(s): sider.ini\n1 conflict(s), the lower mod wins\n    \
             b overrides 2 file(s) of a\nWarning: w\nHide Data/dt18_all.cpk  ignite\n"
        );
    }
}
