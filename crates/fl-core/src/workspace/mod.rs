//! The workspace next to the game (grilling Q11): `state.toml`, the base snapshot, `mods/<id>/`
//! (`index`), `originals/` (base files a mod replaced, for undo), `history/NNNN.toml`
//! (generations) and `hashes.json` (`scan`, which also holds `check_game`). `apply` records an in-progress generation, applies
//! file by file and marks it complete (Q12), behind a drift check against the last complete one
//! (Q9). `import` adds mods, `settings` edits the game's settings files, `usage` measures the
//! workspace on disk.

mod apply;
pub mod import;
pub mod index;
pub mod migrate;
mod scan;
pub mod settings;
pub mod usage;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::HOST;
use crate::adapters::fs::{canonical, read_toml, remove_path, write_atomic, write_toml};
use crate::base::{Snapshot, TreeManifest};
use crate::error::{Result, input, io};
use crate::target::Target;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    /// The workspace format ([`migrate::FORMAT`]); absent before format 2 recorded it.
    #[serde(default)]
    pub format: u32,
    pub game: PathBuf,
    pub prefix: Option<PathBuf>,
    /// Base snapshot file, relative to the workspace.
    pub base: String,
    /// The mod list, ascending priority: the lower mod wins.
    pub mods: Vec<String>,
    pub disabled: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    InProgress,
    #[default]
    Complete,
    RolledBack,
}

/// A generation: the mods in effect and the expected tree, as the base snapshot plus `files`,
/// the paths whose content differs from it, minus `hidden`, the base files its mods hide.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Generation {
    pub status: Status,
    pub note: String,
    pub base: String,
    pub mods: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<String>,
    pub files: TreeManifest,
}

impl Generation {
    /// The expected tree over the base files `base`.
    pub fn expected(&self, base: &TreeManifest) -> TreeManifest {
        let mut out = base.clone();
        out.extend(self.files.clone());
        out.retain(|p, _| !self.hidden.contains(p));
        out
    }

    /// A path this generation placed or hid.
    pub fn owns(&self, p: &str) -> bool {
        self.files.contains_key(p) || self.hidden.contains(p)
    }
}

pub struct Workspace {
    pub dir: PathBuf,
    pub t: Target,
    pub state: State,
}

impl Workspace {
    /// Creates the workspace and records the base snapshot of the game tree as it is (Q8):
    /// sizes and mtimes, the documents and the exe hash, no other file content.
    pub fn init(dir: &Path, game: &Path, prefix: Option<PathBuf>) -> Result<Self> {
        let t = Target::fl27();
        let game = canonical(game).map_err(io(game))?;
        if !game.join(&t.exe).is_file() || dir.join("state.toml").exists() {
            return Err(input(format!(
                "no {} in the game dir, or the workspace exists",
                t.exe
            )));
        }
        for d in ["mods", "originals", "history"] {
            fs::create_dir_all(dir.join(d)).map_err(io(dir))?;
        }
        let dir = canonical(dir).map_err(io(dir))?;
        if dir.starts_with(&game) {
            return Err(input("the workspace must be outside the game tree"));
        }
        // Size and mtime only: hashing every game file took minutes (files are hashed when a
        // plan first touches them).
        let mut skipped = Vec::new();
        let files = scan::scan_files(&game, &t, None, &mut skipped)?.0;
        let snap = Snapshot::from_files(&game, &t, files, skipped)?;
        let state = State {
            format: migrate::FORMAT,
            game,
            prefix,
            ..Default::default()
        };
        let mut ws = Workspace { dir, t, state };
        ws.save_base(&snap)?;
        Ok(ws)
    }

    /// Opens the workspace, first migrating it to the current format (refused if newer).
    pub fn open(dir: &Path) -> Result<Self> {
        migrate::run(dir)?;
        let state = read_toml(&dir.join("state.toml"))?;
        Ok(Workspace {
            dir: dir.into(),
            t: Target::fl27(),
            state,
        })
    }

    pub fn save(&self) -> Result<()> {
        let path = self.dir.join("state.toml");
        // A newer fl-modman migrated the workspace while this one had it open.
        if migrate::on_disk(&path).is_some_and(|f| f > migrate::FORMAT) {
            return Err(input(
                "This workspace was updated by a newer fl-modman. Restart fl-modman.",
            ));
        }
        write_toml(&path, &self.state)
    }

    fn save_base(&mut self, snap: &Snapshot) -> Result<()> {
        self.state.base = format!("base-{}.json", snap.id);
        self.write_base(snap)?;
        self.save()
    }

    /// Rewrites the current base file, e.g. with hashes it did not have (its id stays).
    fn write_base(&self, snap: &Snapshot) -> Result<()> {
        let json = serde_json::to_string_pretty(snap).expect("snapshot serializes");
        write_atomic(&self.dir.join(&self.state.base), json.as_bytes())
    }

    pub fn base(&self) -> Result<Snapshot> {
        Snapshot::load(&self.dir.join(&self.state.base))
    }

    pub fn enabled(&self) -> Vec<String> {
        let on = self
            .state
            .mods
            .iter()
            .filter(|m| !self.state.disabled.contains(*m));
        on.cloned().collect()
    }

    fn gen_path(&self, n: u32) -> PathBuf {
        self.dir.join(format!("history/{n:04}.toml"))
    }

    /// Every generation, oldest first.
    pub fn history(&self) -> Result<Vec<(u32, Generation)>> {
        let dir = self.dir.join("history");
        let mut out = Vec::new();
        for e in fs::read_dir(&dir).map_err(io(&dir))? {
            let p = e.map_err(io(&dir))?.path();
            let n = p.file_stem().and_then(|s| s.to_str()?.parse().ok());
            if let Some(n) = n.filter(|_| p.extension().is_some_and(|x| x == "toml")) {
                out.push((n, read_toml(&p)?));
            }
        }
        out.sort_by_key(|g| g.0);
        Ok(out)
    }

    /// The last complete generation.
    pub fn last(&self) -> Result<Option<Generation>> {
        let mut gens = self.history()?.into_iter().rev().map(|g| g.1);
        Ok(gens.find(|g| g.status == Status::Complete))
    }

    fn next(&self) -> Result<u32> {
        Ok(self.history()?.last().map_or(1, |g| g.0 + 1))
    }

    /// Fails if an interrupted apply left a generation in progress.
    pub fn refuse_pending(&self) -> Result<()> {
        match self
            .history()?
            .iter()
            .find(|g| g.1.status == Status::InProgress)
        {
            Some((n, _)) => Err(input(format!(
                "generation {n} was interrupted: run `fl-modman recover --finish` or `--rollback`"
            ))),
            None => Ok(()),
        }
    }

    pub fn refuse_running(&self) -> Result<()> {
        match HOST.game_running(&self.t.exe) {
            true => Err(input(format!(
                "{} is running; close the game first",
                self.t.exe
            ))),
            false => Ok(()),
        }
    }

    /// The position of `id` in the mod list.
    pub fn position(&self, id: &str) -> Result<usize> {
        let i = self.state.mods.iter().position(|m| m == id);
        i.ok_or_else(|| input(format!("unknown mod {id:?}")))
    }

    /// Deletes a disabled mod that the last complete generation does not use (a symlinked
    /// `mods/<id>` loses only the link). Refused while the game runs or an apply is interrupted.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        check_id(id)?;
        self.refuse_running()?;
        self.refuse_pending()?;
        let i = self.position(id)?;
        if !self.state.disabled.contains(id)
            || self.last()?.is_some_and(|g| g.mods.iter().any(|m| m == id))
        {
            return Err(input(format!("disable {id} and apply first")));
        }
        self.state.mods.remove(i);
        self.state.disabled.remove(id);
        self.save()?;
        remove_path(&self.dir.join("mods").join(id))
    }

    /// The mods [`Workspace::remove`] may delete: disabled and not in the last complete
    /// generation, in list order.
    pub fn removable(&self) -> Result<Vec<String>> {
        self.state.mods.iter().try_for_each(|m| check_id(m))?;
        let applied = self.last()?.map(|g| g.mods).unwrap_or_default();
        let ids = self
            .state
            .mods
            .iter()
            .filter(|m| self.state.disabled.contains(*m) && !applied.contains(m));
        Ok(ids.cloned().collect())
    }
}

/// A mod id is one plain path component (it names `mods/<id>/`): not empty, no separator, no
/// `.` or `..`.
pub fn check_id(id: &str) -> Result<()> {
    let mut parts = Path::new(id).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(n)), None) if n == id => Ok(()),
        _ => Err(input(format!("bad mod id {id:?}"))),
    }
}
