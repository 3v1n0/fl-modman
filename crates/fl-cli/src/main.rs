//! `fl-modman` command line: the engine behind the GUI, and a dev/test tool (grilling Q3).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fl_core::catalog::Catalog;
use fl_core::detect::OVERRIDES;
use fl_core::error::input;
use fl_core::import::{Options, import, printable};
use fl_core::kinds::Kind;
use fl_core::plan::{Plan, human_size};
use fl_core::usage::{ModUsage, Usage};
use fl_core::workspace::Workspace;
use fl_core::{Error, Result, detect, graphics, hash, settings};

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
    /// Import a mod archive (zip, 7z, rar) or folder, enabled at the bottom (it wins); a folder's payload is moved into the workspace. A file fl-modman knows needs no options.
    Import {
        src: PathBuf,
        #[arg(long = "type")]
        kind: Option<Kind>,
        /// Stadium team: <id or name>[,<slot>]; the slot defaults to the mod's bg/stNNN folders,
        /// then the team's row in map_teams.txt; for kits, the team id or name
        #[arg(long)]
        team: Option<String>,
        /// Mod root, relative to the archive; give it more than once to import roots side by
        /// side (a livecpk folder and a Lua module) as one mod.
        #[arg(long)]
        root: Vec<String>,
        /// Use this mod.toml (e.g. catalog/<id>/mod.toml) instead of generating one.
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Replace mod <ID> with this file: it takes <ID>'s place in the list, and <ID> is switched off and kept.
        #[arg(long, value_name = "ID")]
        update: Option<String>,
    },
    /// Show the mod list (the lower mod wins).
    List {
        /// Also show each mod's version, after its id.
        #[arg(long)]
        versions: bool,
    },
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
            eprintln!("{}", refusal(&e).unwrap_or(format!("error: {e}")));
            ExitCode::FAILURE
        }
    }
}

/// `arg` for a shell command line; `None` on Windows when no quoting is safe in both its shells.
fn quote(arg: &str, windows: bool) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if !arg.is_empty() && arg.chars().all(plain) {
        return Some(arg.into());
    }
    if windows {
        // Double quotes are literal in cmd and PowerShell only around these characters.
        let safe = |c: char| c.is_alphanumeric() || " \\/:._-=".contains(c);
        let ok = arg.chars().all(safe) && !arg.ends_with('\\');
        return ok.then(|| format!("\"{arg}\""));
    }
    let shown = |c: char| if c.is_control() { '?' } else { c };
    let arg: String = arg.chars().map(shown).collect();
    Some(format!("'{}'", arg.replace('\'', r"'\''")))
}

/// The command line of this run, before `import` or whole, with `more` after it.
fn command(whole: bool, more: &[&str]) -> String {
    let args = std::env::args_os().skip(1);
    let args: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    command_from(&args, whole, more, cfg!(windows))
}

fn command_from(args: &[String], whole: bool, more: &[&str], windows: bool) -> String {
    // The word `import` after -w is the workspace's name, not the command.
    let value = |i: usize| i > 0 && matches!(args[i - 1].as_str(), "-w" | "--workspace");
    let import = (0..args.len()).find(|&i| args[i] == "import" && !value(i));
    let dashes = args.iter().position(|a| a == "--");
    // Options stop at `--`: what is added goes before it.
    let cut = match whole {
        true => dashes.unwrap_or(args.len()),
        false => import.unwrap_or(args.len()),
    };
    let rest = if whole { &args[cut..] } else { &[] };
    // A workspace option written after `import` still belongs to the other command.
    let end = dashes.map_or(args.len(), |d| d.max(cut));
    let glued = |a: &str| a.starts_with("--workspace=") || (a.starts_with("-w") && a.len() > 2);
    let option = |i: usize| !value(i) && (value(i + 1) || glued(&args[i]));
    // Only the last workspace option counts, as for the run itself.
    let last = (0..end).rev().find(|&i| option(i));
    let keep = |i: &usize| match option(*i) || value(*i) {
        true => !whole && (Some(*i) == last || (value(*i) && Some(*i - 1) == last)),
        false => *i < cut,
    };
    let early = |i: &usize| whole && *i < cut;
    let words = (0..end)
        .filter(|i| early(i) || keep(i))
        .map(|i| args[i].as_str());
    let words = words
        .chain(more.iter().copied())
        .chain(rest.iter().map(String::as_str));
    let words: Option<Vec<String>> = words.map(|w| quote(w, windows)).collect();
    match (words, whole) {
        (Some(words), _) => format!("  fl-modman {}", words.join(" ")),
        // A name no Windows shell takes safely is not printed: the player types the command.
        (None, true) => format!("  the same command again, with {} added", more.join(" ")),
        (None, false) => format!("  fl-modman {} (with the same -w as now)", more.join(" ")),
    }
}

/// An import that stopped for the player to decide: what they have, and the command to run.
fn refusal(e: &Error) -> Option<String> {
    let update = |id: &str| command(true, &["--update", id]);
    Some(match e {
        Error::AlreadyInstalled {
            name, version, id, ..
        } => format!(
            "{name} {version} is already in your list, switched off ({id}).\n\
             To switch it on, run:\n{}",
            command(false, &["enable", id])
        ),
        Error::OtherVersion {
            name,
            have,
            new,
            id,
        } => format!(
            "You have {name} {have} ({id}). This file is {name} {new}.\n\
             To replace it with {name} {new}, run:\n{}",
            update(id)
        ),
        Error::MaybeNewer { name, have, id } => format!(
            "This may be a newer {name} that fl-modman does not know yet: it has the same \
             name or files as {name} {have} ({id}), which you have.\n\
             To replace {name} {have} with this file, run:\n{}\n\
             If it is a different mod, switch {id} off, import this file, and switch {id} on \
             again.",
            update(id)
        ),
        _ => return None,
    })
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
            update,
        } => {
            let roots: Vec<&str> = root.iter().map(String::as_str).collect();
            let (team, manifest) = (team.as_deref(), manifest.as_deref());
            // FL_MODMAN_CATALOG: a catalog folder to use instead of the built-in one.
            let catalog = || match std::env::var_os("FL_MODMAN_CATALOG") {
                Some(dir) => {
                    let dir = Path::new(&dir);
                    eprintln!("FL_MODMAN_CATALOG: using the catalog in {}", dir.display());
                    Catalog::load(dir)
                }
                None => Catalog::builtin(),
            };
            let opt = Options {
                kind,
                team,
                roots: &roots,
                manifest,
                catalog: Some(&catalog),
                update: update.as_deref(),
            };
            let m = match import(&mut ws, &src, opt) {
                // Nothing to do is not a failure.
                Err(e @ Error::AlreadyInstalled { on: true, .. }) => {
                    println!("{e}");
                    return Ok(());
                }
                m => m?,
            };
            if let Some(r) = &m.release {
                let (name, version) = (&r.name, &r.version);
                println!("This is {name} {version}: fl-modman knows this file.");
            }
            let (id, kind, root, n) = (&m.id, m.kind, &m.root, m.files.len());
            let on = if ws.state.disabled.contains(id) {
                "disabled"
            } else {
                "enabled"
            };
            let plain = |v: String| printable(&v);
            let version = |id: &str| ws.manifest(id).ok().and_then(|m| m.version).map(plain);
            let place = match &update {
                Some(old) => match (version(old), version(id)) {
                    (Some(a), Some(b)) => {
                        format!("{on} in place of {old} (now disabled): replaces {a} with {b}")
                    }
                    _ => format!("{on} in place of {old} (now disabled)"),
                },
                None => "enabled last".into(),
            };
            println!("imported {id} ({kind:?}, root {root}): {n} file(s), {place}");
            m.files.iter().take(10).for_each(|f| println!("  + {f}"));
            m.hidden.iter().for_each(|f| println!("  - hide {f}"));
            m.absent
                .iter()
                .for_each(|f| println!("  - hide {f}: already absent"));
            m.map_teams
                .iter()
                .for_each(|r| println!("  map_teams: {r}"));
            m.kit_map.iter().for_each(|r| println!("  kit map: {r}"));
            for c in &m.conflicts {
                let line = format!("  ! {c} (e.g. {})", c.items[0]);
                println!("{}", printable(&line));
            }
            m.notice().iter().for_each(|n| println!("  note: {n}"));
            if m.guessed && !ws.state.disabled.contains(&m.id) {
                println!("  note: if the game then does not start, switch the mod off with:");
                println!("{}", command(false, &["disable", &m.id]));
                println!("{}", command(false, &["apply", "--yes"]));
            }
            if update.is_some() {
                println!("The game is unchanged until you run `fl-modman apply --yes`.");
            }
        }
        Cmd::List { versions } => {
            for (i, m) in ws.state.mods.iter().enumerate() {
                let on = if ws.state.disabled.contains(m) {
                    " "
                } else {
                    "x"
                };
                let version = versions.then(|| ws.manifest(m).ok()?.version);
                let version = version.flatten().unwrap_or_default();
                // A version is free text of a mod.toml: no control characters on the terminal.
                let version = printable(&version);
                match version.is_empty() {
                    true => println!("{i:3}  [{on}] {m}"),
                    false => println!("{i:3}  [{on}] {m}  {version}"),
                }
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
    if u.copies_across_filesystems() {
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

#[cfg(test)]
mod command_tests {
    use super::command_from;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn an_option_goes_before_a_double_dash_and_a_workspace_named_import_is_kept() {
        let a = args(&["import", "--", "-dash v2.zip"]);
        assert_eq!(
            command_from(&a, true, &["--update", "focus-v1"], false),
            "  fl-modman import --update focus-v1 -- '-dash v2.zip'"
        );
        for w in ["-w", "--workspace"] {
            let a = args(&[w, "import", "import", "x.zip"]);
            let want = format!("  fl-modman {w} import enable focus-v1");
            assert_eq!(
                command_from(&a, false, &["enable", "focus-v1"], false),
                want
            );
        }
    }

    #[test]
    fn on_windows_a_name_is_double_quoted_or_left_out_of_the_command() {
        let update =
            |file: &str| command_from(&args(&["import", file]), true, &["--update", "x"], true);
        assert_eq!(
            update("My Mod v2.zip"),
            "  fl-modman import \"My Mod v2.zip\" --update x"
        );
        for file in [
            "Cool\u{2019};calc;\u{2019}.zip",
            "Cool&calc&.zip",
            "a'b.zip",
            "$(calc).zip",
            "%PATH%.zip",
        ] {
            assert_eq!(
                update(file),
                "  the same command again, with --update x added"
            );
        }
        let off = command_from(
            &args(&["-w", "a&b", "import", "x.zip"]),
            false,
            &["disable", "x"],
            true,
        );
        assert_eq!(off, "  fl-modman disable x (with the same -w as now)");
    }

    #[test]
    fn a_workspace_given_after_import_stays_in_the_other_command() {
        for (given, kept) in [
            (&["import", "x.zip", "-w", "my ws"][..], "-w 'my ws'"),
            (&["import", "--workspace", "ws", "x.zip"], "--workspace ws"),
            (&["import", "--workspace=ws", "x.zip"], "'--workspace=ws'"),
            (&["import", "-wws", "x.zip"], "-wws"),
            (&["import", "--", "-w", "x.zip"], ""),
            (&["-w", "a", "import", "x.zip", "-w", "b"], "-w b"),
            (&["--workspace=a", "import", "-wb", "x.zip"], "-wb"),
        ] {
            let want = format!("  fl-modman {kept} disable x").replace("  disable", " disable");
            assert_eq!(
                command_from(&args(given), false, &["disable", "x"], false),
                want
            );
        }
    }
}
