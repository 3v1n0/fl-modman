//! `fl-modman` command line: the engine behind the GUI, and a dev/test tool (grilling Q3).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fl_core::detect::OVERRIDES;
use fl_core::error::input;
use fl_core::import::{Options, import};
use fl_core::kinds::Kind;
use fl_core::plan::{Plan, human_size};
use fl_core::usage::{ModUsage, Usage};
use fl_core::workspace::Workspace;
use fl_core::{Result, detect, graphics, hash, settings};

#[derive(Parser)]
#[command(
    name = "fl-modman",
    version,
    about = "Mod manager for SP Football Life 2027 (Linux)"
)]
struct Cli {
    /// Workspace folder [default: $FL_MODMAN; for init: <game-dir>/../fl-modman]
    #[arg(short, long, global = true)]
    workspace: Option<PathBuf>,
    /// Write the changes (apply, rollback, remove --disabled, update); else only show the plan.
    #[arg(long, global = true)]
    yes: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List FL27 installs and Wine prefixes found in the usual places; --all searches the whole computer.
    Detect {
        /// Search every drive (Windows) or home and the mount points (Linux); slower.
        #[arg(long)]
        all: bool,
    },
    /// Create the workspace and take the base snapshot of the game as it is.
    Init {
        game_dir: PathBuf,
        #[arg(long)]
        prefix: Option<PathBuf>,
    },
    /// Import a mod archive (zip, 7z, rar) or folder, enabled at the bottom (it wins).
    Import {
        src: PathBuf,
        #[arg(long = "type")]
        kind: Option<Kind>,
        /// Stadium team: <id>[,<slot>]; the slot defaults to the mod's bg/stNNN folders, then the
        /// team's row in map_teams.txt
        #[arg(long)]
        team: Option<String>,
        /// Mod root, relative to the archive; give it more than once to import roots side by
        /// side (a livecpk folder and a Lua module) as one mod.
        #[arg(long)]
        root: Vec<String>,
        /// Use this mod.toml (e.g. catalog/<id>/mod.toml) instead of generating one.
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Show the mod list (the lower mod wins).
    List,
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    /// Move a mod to a position in the list.
    Move {
        id: String,
        index: usize,
    },
    /// Delete a disabled, unapplied mod; --disabled: all of them and staging/ leftovers (--yes).
    Remove {
        #[arg(required_unless_present = "disabled", conflicts_with = "disabled")]
        id: Option<String>,
        /// Every disabled mod no longer applied, plus staging/ leftovers; lists them without --yes.
        #[arg(long)]
        disabled: bool,
    },
    /// Show the disk usage of the workspace per mod, and what `remove --disabled` frees.
    Usage,
    /// Show the plan; with --yes apply it as a new generation.
    Apply,
    History,
    /// Re-apply generation N (with --yes) and make its mods the list.
    Rollback {
        n: u32,
    },
    /// Finish or roll back an interrupted apply.
    Recover {
        #[arg(
            long,
            required_unless_present = "rollback",
            conflicts_with = "rollback"
        )]
        finish: bool,
        #[arg(long)]
        rollback: bool,
    },
    /// Take files changed outside fl-modman as the new base (apply re-applies the mods).
    AcceptDrift,
    /// Put back what fl-modman placed (the last complete generation).
    Restore,
    /// `settings get` or `settings set key=value ...` (settings.dat and the rendering options).
    Settings {
        #[arg(value_parser = ["get", "set"])]
        action: String,
        pairs: Vec<String>,
    },
    /// Rehash every mod payload and every file fl-modman placed in the game; compare the other
    /// game files by size and mtime. Fails only on files fl-modman placed or the exe; other
    /// changed base files are listed as information.
    Check {
        /// Hash every game file and compare its content (slow; records the base hashes it lacked).
        #[arg(long)]
        full: bool,
    },
    /// Check the Proton launch options FL27 needs.
    Doctor,
    /// Show this version and the latest release on GitHub; with --yes install a newer one.
    Update {
        /// Install exactly this release with --yes, also an older one or a pre-release.
        #[arg(long, value_name = "vX.Y.Z")]
        tag: Option<String>,
    },
}

fn main() -> ExitCode {
    fl_core::update::remove_leftovers();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    fl_core::lap("cli");
    let dir = cli
        .workspace
        .or_else(|| std::env::var_os("FL_MODMAN").map(PathBuf::from));
    let home = std::env::home_dir().unwrap_or_default();
    let (cmd, mut ws) = match (cli.cmd, dir) {
        (Cmd::Detect { all }, _) => return detect_cmd(&home, all),
        (Cmd::Doctor, _) => return doctor(&home),
        (Cmd::Update { tag }, _) => return update(cli.yes, tag),
        (Cmd::Init { game_dir, prefix }, dir) => return init(&game_dir, prefix, dir),
        (_, None) => return Err(input("pass --workspace <dir> or set FL_MODMAN")),
        (cmd, Some(dir)) => (cmd, Workspace::open(&dir)?),
    };
    if let Cmd::Recover { finish, .. } = cmd {
        let n = ws.recover(finish)?;
        println!(
            "generation {n} {}",
            if finish { "finished" } else { "rolled back" }
        );
        return Ok(());
    }
    // Read-only, so it also works after an interrupted apply.
    if let Cmd::Usage = cmd {
        print!("{}", usage_text(&ws.usage()?));
        return Ok(());
    }
    ws.refuse_pending()?;
    match cmd {
        Cmd::Import {
            src,
            kind,
            team,
            root,
            manifest,
        } => {
            let roots: Vec<&str> = root.iter().map(String::as_str).collect();
            let (team, manifest) = (team.as_deref(), manifest.as_deref());
            let opt = Options {
                kind,
                team,
                roots: &roots,
                manifest,
            };
            let m = import(&mut ws, &src, opt)?;
            let (id, kind, root, n) = (&m.id, m.kind, &m.root, m.files.len());
            println!("imported {id} ({kind:?}, root {root}): {n} file(s), enabled last");
            m.files.iter().take(10).for_each(|f| println!("  + {f}"));
            m.hidden.iter().for_each(|f| println!("  - hide {f}"));
            m.absent
                .iter()
                .for_each(|f| println!("  - hide {f}: already absent"));
            m.map_teams
                .iter()
                .for_each(|r| println!("  map_teams: {r}"));
            for c in &m.conflicts {
                println!("  ! {c} (e.g. {})", c.items[0]);
            }
        }
        Cmd::List => {
            for (i, m) in ws.state.mods.iter().enumerate() {
                let on = if ws.state.disabled.contains(m) {
                    " "
                } else {
                    "x"
                };
                println!("{i:3}  [{on}] {m}");
            }
        }
        Cmd::Enable { id } => {
            ws.position(&id)?;
            ws.state.disabled.remove(&id);
            ws.save()?;
        }
        Cmd::Disable { id } => {
            ws.position(&id)?;
            ws.state.disabled.insert(id);
            ws.save()?;
        }
        Cmd::Move { id, index } => {
            let m = ws.state.mods.remove(ws.position(&id)?);
            ws.state.mods.insert(index.min(ws.state.mods.len()), m);
            ws.save()?;
        }
        Cmd::Remove { id: Some(id), .. } => ws.remove(&id)?,
        Cmd::Remove { id: None, .. } => remove_disabled(&mut ws, cli.yes)?,
        Cmd::Apply => report(ws.apply(&ws.enabled(), "apply", cli.yes, true)?),
        Cmd::Rollback { n } => report(ws.rollback(n, cli.yes)?),
        Cmd::Restore => report(ws.restore()?),
        Cmd::AcceptDrift => {
            let drift = ws.accept_drift()?;
            drift.iter().for_each(|p| println!("  accepted {p}"));
            println!(
                "{} file(s) taken into the base; apply re-applies the mods",
                drift.len()
            );
        }
        Cmd::Check { full } => {
            let (n, bad) = ws.check_mods()?;
            bad.iter().for_each(|b| println!("  ! {b}"));
            let m = ws.state.mods.len();
            println!("{m} mod(s), {n} file(s) hashed, {} mismatch(es)", bad.len());
            let (g, game, info) = ws.check_game(full)?;
            game.iter().for_each(|b| println!("  ! {b}"));
            println!("{g} game file(s) checked, {} mismatch(es)", game.len());
            if !info.is_empty() {
                println!(
                    "{} base file(s) changed by the game or by hand, not managed by fl-modman \
                     (apply leaves them):",
                    info.len()
                );
                info.iter().for_each(|b| println!("  - {b}"));
            }
            if !bad.is_empty() {
                return Err(input(
                    "mod payloads differ from their index; re-import them",
                ));
            }
            if !game.is_empty() {
                return Err(input(
                    "files fl-modman placed (or the exe) differ: `restore` puts back what \
                     it placed, `accept-drift` takes the changes to it",
                ));
            }
        }
        Cmd::History => {
            for (n, g) in ws.history()? {
                println!(
                    "{n:04}  {:?}  {}  [{}]",
                    g.status,
                    g.note,
                    g.mods.join(", ")
                );
            }
        }
        Cmd::Settings { action, pairs } => {
            let prefix = ws
                .state
                .prefix
                .as_deref()
                .ok_or_else(|| input("init had no --prefix"))?;
            let docs = settings::fl_docs(prefix)
                .ok_or_else(|| input("no SPGAME/Football Life in the prefix"))?;
            if action == "get" {
                let mut kv = match settings::read_dat(&docs)? {
                    Some(b) => settings::get(&b),
                    None => {
                        let dat = docs.join("settings.dat");
                        eprintln!("no {}: {}", dat.display(), settings::DAT_HINT);
                        Vec::new()
                    }
                };
                let gfx = docs.join(graphics::FILE);
                match gfx.exists() {
                    true => {
                        let g = read(&gfx)?;
                        graphics::check(&g)?;
                        kv.extend(graphics::get(&g));
                    }
                    false => eprintln!("no {}: {}", gfx.display(), settings::GFX_HINT),
                }
                kv.iter().for_each(|(k, v)| println!("{k}={v}"));
            } else {
                ws.refuse_running()?;
                for bak in settings::update(&docs, &ws.dir, &pairs)? {
                    println!("updated (backup {})", bak.display());
                }
            }
        }
        Cmd::Detect { .. }
        | Cmd::Doctor
        | Cmd::Update { .. }
        | Cmd::Init { .. }
        | Cmd::Recover { .. }
        | Cmd::Usage => {
            unreachable!()
        }
    }
    Ok(())
}

/// The usage table, totals, reclaimable and the filesystem warning.
fn usage_text(u: &Usage) -> String {
    let mut s = format!(
        "{:<32} {:<9} {:>7} {:>10} {:>10} {:>10}\n",
        "mod", "state", "files", "size", "shared", "only here"
    );
    for m in &u.mods {
        let state = match (m.enabled, m.applied) {
            (true, true) => "applied",
            (true, false) => "pending",
            (false, true) => "disabled*",
            (false, false) => "disabled",
        };
        s += &format!(
            "{:<32} {state:<9} {:>7} {:>10} {:>10} {:>10}\n",
            m.id,
            m.files,
            human_size(m.bytes),
            human_size(m.shared),
            human_size(m.only_here())
        );
    }
    for (id, b) in &u.orphans {
        s += &format!(
            "{id:<32} {:<9} {:>7} {:>10}\n",
            "orphan",
            "",
            human_size(*b)
        );
    }
    if u.mods.iter().any(|m| !m.enabled && m.applied) {
        s += "disabled* = still in the game until the next apply\n";
    }
    let only: u64 = u.mods.iter().map(ModUsage::only_here).sum();
    s += &format!(
        "\nmods/ {} ({} only in the workspace)   originals/ {}   history/ {}   staging/ {}\n\
         workspace total {}\nreclaimable {} (remove --disabled)\n",
        human_size(u.mods_dir),
        human_size(only),
        human_size(u.originals),
        human_size(u.history),
        human_size(u.staging),
        human_size(u.total),
        human_size(u.reclaimable()),
    );
    for n in &u.notes {
        s += &format!("note: {n}\n");
    }
    if !u.same_fs {
        s += "warning: the workspace and the game are on different filesystems, so apply copies \
              files instead of hardlinking them: every applied byte is stored twice\n";
    }
    s
}

/// Lists what `remove --disabled` would delete; with `yes` deletes exactly that list.
fn remove_disabled(ws: &mut Workspace, yes: bool) -> Result<()> {
    let u = ws.usage()?;
    for m in u.mods.iter().filter(|m| m.removable()) {
        println!("  - {} ({})", m.id, human_size(m.bytes));
    }
    for (id, b) in &u.orphans {
        println!(
            "  - {id} ({}, orphan folder: not in the mod list)",
            human_size(*b)
        );
    }
    let staging = u.staging > 0;
    if staging {
        println!("  - staging/ leftovers ({})", human_size(u.staging));
    }
    for m in u.mods.iter().filter(|m| !m.enabled && m.applied) {
        println!("  kept {}: still applied, apply first", m.id);
    }
    if !yes {
        let size = human_size(u.reclaimable());
        println!("would free {size}; re-run with --yes to delete exactly this list");
        return Ok(());
    }
    let f = ws.remove_disabled(&u.reclaimable_ids(), staging)?;
    f.kept.iter().for_each(|k| println!("  kept {k}"));
    let removed = f.removed.join(", ");
    println!("removed [{removed}], freed {}", human_size(f.bytes));
    match f.kept.is_empty() {
        true => Ok(()),
        false => Err(input(format!(
            "{} item(s) could not be removed",
            f.kept.len()
        ))),
    }
}

fn read(file: &Path) -> Result<Vec<u8>> {
    fs::read(file).map_err(|e| input(format!("{}: {e}", file.display())))
}

fn init(game_dir: &Path, prefix: Option<PathBuf>, dir: Option<PathBuf>) -> Result<()> {
    let game =
        fl_core::canonical(game_dir).map_err(|e| input(format!("{}: {e}", game_dir.display())))?;
    let dir = dir.unwrap_or_else(|| game.parent().unwrap_or(&game).join("fl-modman"));
    let ws = Workspace::init(&dir, &game, prefix)?;
    let b = ws.base()?;
    let (n, size) = (
        b.files.len(),
        human_size(b.files.values().map(|f| f.size).sum()),
    );
    let exe = b.exe_sha256.as_deref().map_or("missing", hash::short);
    println!(
        "workspace {}\nbase {}: {n} files, {size}, exe {exe}",
        ws.dir.display(),
        b.id
    );
    Ok(())
}

fn report((plan, n): (Plan, Option<u32>)) {
    print!("{}", plan.render_text());
    match n {
        Some(n) => println!("applied as generation {n}"),
        None => println!("nothing written; re-run with --yes to apply"),
    }
}

fn detect_cmd(home: &Path, all: bool) -> Result<()> {
    let found = match all {
        true => detect::search(home, "FL_2027.exe"),
        false => detect::detect(home, "FL_2027.exe"),
    };
    if found.games.is_empty() {
        match all {
            true if found.stopped_early => println!(
                "the search stopped after {} folders without finding FL_2027.exe; run: fl-modman init \"<game folder>\"",
                detect::SEARCH_FOLDERS
            ),
            true => println!("no FL_2027.exe found; run: fl-modman init \"<game folder>\""),
            false => {
                println!("no FL_2027.exe found in the usual places: try fl-modman detect --all")
            }
        }
    }
    for (g, p) in &found.games {
        let p = p.as_ref().map_or("-".into(), |p| p.display().to_string());
        println!("game   {}   (inside prefix: {p})", g.display());
    }
    for p in &found.prefixes {
        println!("prefix {}   (has SPGAME/Football Life)", p.display());
    }
    // Windows has no Wine prefix: the settings live in Documents.
    match cfg!(windows) || found.prefixes.is_empty() {
        true => println!("pick one: fl-modman init <game-dir>"),
        false => println!("pick one: fl-modman init <game-dir> --prefix <prefix>"),
    }
    Ok(())
}

/// Reports whether a Steam config holds the overrides; never edits Steam files (Q18).
fn doctor(home: &Path) -> Result<()> {
    if cfg!(windows) {
        println!("ok: on Windows the game needs no launch options");
        return Ok(());
    }
    match detect::overrides_set(home) {
        Some(f) => println!("ok: the overrides are set in {}", f.display()),
        None => println!("the overrides are not in any Steam shortcuts.vdf or localconfig.vdf"),
    }
    println!(
        "\nFL27 under Proton needs these launch options (Steam > the game > Properties):\n\n  \
         WINEDLLOVERRIDES=\"{OVERRIDES}\" %command%\n\n\
         Without them the game stops with \"Unable to create interface ISteamUser\": Proton's\n\
         lsteamclient bridge must be off so the game's own steamclient64/steam_api64 load, and\n\
         winmm=n,b loads Sider. fl-modman never edits Steam files: paste the line yourself."
    );
    Ok(())
}

/// Time limit of `fl-modman update`'s check, in seconds.
const UPDATE_CHECK_SECS: u64 = 30;

/// Compares this version with GitHub's latest release, or takes `tag`; `yes` installs it.
fn update(yes: bool, tag: Option<String>) -> Result<()> {
    use fl_core::release::{Offer, PAGE, Platform, offer, pick};
    use fl_core::update::{CURRENT, Install, install, latest, tagged};
    let platform = Platform::current();
    let d = match tag {
        Some(tag) => {
            let r = tagged(&tag, UPDATE_CHECK_SECS)?;
            let platform = platform.ok_or_else(|| input("no release is built for this system"))?;
            pick(&r, platform)?
        }
        None => match offer(&latest(UPDATE_CHECK_SECS)?, CURRENT, platform) {
            Offer::Install(d) => d,
            Offer::UpToDate => {
                println!("fl-modman {CURRENT} is up to date");
                return Ok(());
            }
            Offer::ByHand(version) => {
                println!("fl-modman {version} is available: {PAGE}");
                return Ok(());
            }
        },
    };
    let version = &d.version;
    let to = match (Install::current(), yes) {
        (Ok(to), true) => to,
        (Ok(_), false) => {
            println!("fl-modman {CURRENT} → {version} is available; re-run with --yes to install");
            return Ok(());
        }
        // A copy that cannot update itself says so here, not only after `--yes`.
        (Err(e), false) => {
            println!("fl-modman {CURRENT} → {version} is available. {e}");
            return Ok(());
        }
        (Err(e), true) => return Err(e),
    };
    println!("Downloading fl-modman {version}…");
    install(&d, &to, &std::sync::atomic::AtomicBool::new(false))?;
    println!("fl-modman {version} is installed. If the GUI is open, restart it.");
    Ok(())
}
