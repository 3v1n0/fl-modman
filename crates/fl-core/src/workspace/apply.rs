//! Apply and its relatives: plan a mod list against the disk with the drift check (Q9), realize
//! it as a generation (Q12), and recover, restore, roll back or accept the drift.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use super::{Generation, Status, Workspace, scan};
#[cfg(unix)]
use crate::adapters::fs::{canonical, symlink_file};
use crate::adapters::fs::{place, tmp_path, write_atomic, write_toml};
use crate::base::{FileHash, Snapshot, TreeManifest};
use crate::build::{Desired, build};
use crate::error::{Error, Result, input, io};
use crate::manifest::{Package, fold_case};
use crate::plan::{Op, Plan, plan};

/// A mod list planned against the disk, and the paths that drifted from the expected tree.
struct Check {
    base: Snapshot,
    pkgs: BTreeMap<String, Package>,
    desired: Desired,
    cur: TreeManifest,
    plan: Plan,
    drift: Vec<String>,
    /// `base` gained hashes of files the plan touches; realize saves it.
    hashed: bool,
}

impl Workspace {
    /// Plans `list` against the disk; drift is every path fl-modman placed or hid (the last
    /// complete generation's files and hides), every path the plan touches or hides and the exe (its hash guards mods),
    /// whose content differs from the expected tree. A base file no mod placed and the plan leaves as
    /// it is (a cache the game rewrites) is neither restored nor drift, as in MO2 and Vortex.
    /// Only the paths fl-modman knows (base, last generation, every mod's puts, the documents)
    /// are stat'ed: no folder walk. An unhashed base file is unchanged while its size and mtime
    /// are, and is hashed (once, through `hashes.json`) when the plan touches it.
    fn check(&self, list: &[String]) -> Result<Check> {
        crate::lap("start");
        let mut base = self.base()?;
        crate::lap("base");
        let mut pkgs = self.packages()?;
        if self.t.case_insensitive {
            fold_case(&mut pkgs, &base.files);
        }
        crate::lap("packages");
        let desired = build(&self.t, &base, &pkgs, list)?;
        self.refuse_unkept_hides(&base, &pkgs, &desired.mods)?;
        crate::lap("build");
        let last = self.last()?.unwrap_or_default();
        let expected = last.expected(&base.files);
        // An interrupted generation may have written (or hidden) files too (recover undoes them).
        let pending = self.history()?.into_iter().map(|g| g.1);
        let pending = pending.filter(|g| g.status == Status::InProgress);
        let owned = pending.flat_map(|g| g.files.into_keys().chain(g.hidden));
        let owned: BTreeSet<String> = owned.collect();
        crate::lap("history");
        let puts = pkgs.values().flat_map(|p| p.puts.keys());
        let docs = crate::plan::managed(&self.t, &base, &pkgs);
        // Base keys too: a hidden file is expected absent, but must be seen if it is back.
        let known = base
            .files
            .keys()
            .chain(expected.keys())
            .chain(puts)
            .chain(docs);
        let known: BTreeSet<&str> = known.map(String::as_str).collect();
        let (game, cache) = (&self.state.game, scan::load_cache(&self.dir));
        let (mut cur, mut fresh) = scan::scan_paths(game, known, &cache, &scan::lazy(&expected))?;
        crate::lap("scan");
        let mut plan = plan(&self.t, &base, &pkgs, &desired, &cur);
        crate::lap("plan");
        let (want, t) = (desired.manifest(), &self.t);
        let b3 = |m: &TreeManifest, p: &str| m.get(p).map(|h| h.b3.clone());
        // Runtime-rewritten files keep their edits while we want what we wanted last time, and
        // a base file fl-modman never placed is not put back when the game changed it.
        plan.ops.retain(|op| {
            let p = op.path();
            let ignored = t.drift_ignored(p) && cur.contains_key(p);
            let owned = last.owns(p) || owned.contains(p);
            let untouched = !owned && base.files.contains_key(p);
            // A kit map fl-modman never wrote is the player's: it is never deleted.
            let theirs = matches!(op, Op::Del { .. }) && p == t.kit_map && !owned;
            let theirs = theirs && !base.files.contains_key(p);
            !theirs && !((ignored || untouched) && b3(&expected, p) == b3(&want, p))
        });
        let touched = plan.ops.iter().map(Op::path);
        // Every hide is a drift path: a stock file already missing when first hidden is drift
        // (accept-drift takes it out of the base), never a hide with no original kept.
        let placed = last
            .files
            .keys()
            .chain(&last.hidden)
            .chain(desired.hidden.keys());
        let paths = placed.map(String::as_str).chain(touched);
        let paths: BTreeSet<&str> = paths.chain([t.exe.as_str()]).collect();
        let drift = paths
            .into_iter()
            .filter(|p| !t.drift_ignored(p) && b3(&cur, p) != b3(&expected, p));
        let drift = drift.map(String::from).collect();
        crate::lap("drift");
        // Base files the plan replaces or removes are hashed now: originals/ keeps that content.
        let unread = plan.ops.iter().map(Op::path);
        let unread = unread.filter(|p| cur.get(*p).is_some_and(|h| !h.known()));
        let (read, f) = scan::scan_paths(game, unread, &cache, &TreeManifest::new())?;
        fresh.extend(f);
        for (p, h) in &read {
            cur.insert(p.clone(), h.clone());
            if let Some(b) = base.files.get_mut(p) {
                b.b3 = h.b3.clone();
            }
        }
        scan::save_cache(&self.dir, &cache, &fresh)?;
        crate::lap("hash");
        Ok(Check {
            base,
            pkgs,
            desired,
            cur,
            plan,
            drift,
            hashed: !read.is_empty(),
        })
    }

    /// Refuses a hide (by one of `mods`) of a file the game has but the base lacks: there is no
    /// original to keep for undo. A hide of a path the game lacks too is a no-op.
    pub(super) fn refuse_unkept_hides(
        &self,
        base: &Snapshot,
        pkgs: &BTreeMap<String, Package>,
        mods: &[String],
    ) -> Result<()> {
        let hides = mods
            .iter()
            .flat_map(|m| pkgs[m].hides.iter().map(move |p| (m, p)));
        let mut hides = hides.filter(|(_, p)| !base.files.contains_key(*p));
        match hides.find(|(_, p)| fs::symlink_metadata(self.state.game.join(p)).is_ok()) {
            Some((m, p)) => Err(input(format!(
                "{m}: hide {p}: the file is in the game but not in the base snapshot, so no \
                 original could be kept (remove it by hand, or `accept-drift` after init)"
            ))),
            None => Ok(()),
        }
    }

    /// Plans `list`; with `write`, records it as an in-progress generation, applies it file by
    /// file and marks it complete. Refuses on drift (if `drift_check`) or while the game runs.
    pub fn apply(
        &mut self,
        list: &[String],
        note: &str,
        write: bool,
        drift_check: bool,
    ) -> Result<(Plan, Option<u32>)> {
        self.refuse_pending()?;
        let c = self.check(list)?;
        if drift_check && !c.drift.is_empty() {
            return Err(Error::Drift(c.drift));
        }
        if !write {
            return Ok((c.plan, None));
        }
        self.refuse_running()?;
        let (n, base, mods) = (
            self.next()?,
            self.state.base.clone(),
            c.desired.mods.clone(),
        );
        let files = c.desired.manifest().into_iter();
        let files = files
            .filter(|(p, h)| c.base.files.get(p).is_none_or(|b| b.b3 != h.b3))
            .collect();
        let g = Generation {
            status: Status::InProgress,
            note: note.into(),
            base,
            mods,
            hidden: c.desired.hidden.keys().cloned().collect(),
            files,
        };
        self.realize(&c, Some((n, g)))?;
        Ok((c.plan, Some(n)))
    }

    /// Executes a plan, recorded as generation `g` (in progress, then complete) once every
    /// source is known to exist. A base file is kept in `originals/` (once) before it is replaced
    /// or removed (a hide).
    fn realize(&self, c: &Check, mut g: Option<(u32, Generation)>) -> Result<()> {
        let (game, orig) = (&self.state.game, self.dir.join("originals"));
        let source = |op: &Op| match op {
            Op::Put {
                path, by: Some(m), ..
            } => Some(c.pkgs[m].dir.join(&c.pkgs[m].puts[path].source)),
            Op::Put { path, .. } => Some(orig.join(path)),
            _ => None,
        };
        let place_put =
            |src: &std::path::Path, dst: &std::path::Path, path: &str, from_mod: bool| {
                #[cfg(not(unix))]
                let _ = from_mod;
                #[cfg(unix)]
                if from_mod && self.t.symlink(path) {
                    let target = canonical(src).map_err(io(src))?;
                    return symlink_file(&target, dst);
                }
                let link = self.t.hardlink(path);
                place(src, dst, link)
            };
        // A cheap guard on the indexes: every source exists with the size the plan expects.
        let bad = |op: &Op| match (op, source(op)) {
            (Op::Put { size, .. }, Some(s)) => {
                // symlink_metadata: a source that is a link is not followed, it fails the check.
                let ok = fs::symlink_metadata(&s).is_ok_and(|m| m.is_file() && m.len() == *size);
                (!ok).then_some(s)
            }
            _ => None,
        };
        if let Some(s) = c.plan.ops.iter().find_map(bad) {
            let s = s.display();
            return Err(input(format!(
                "{s} is missing or changed (no copy kept): run `fl-modman check` (mods) or `accept-drift`"
            )));
        }
        if c.hashed {
            self.write_base(&c.base)?;
        }
        if let Some((n, g)) = &g {
            write_toml(&self.gen_path(*n), g)?;
        }
        for op in &c.plan.ops {
            let path = op.path();
            let link = self.t.hardlink(path);
            let (dst, kept) = (game.join(path), orig.join(path));
            if c.base.files.contains_key(path) && dst.is_file() && !kept.exists() {
                place(&dst, &kept, link)?;
            }
            match op {
                Op::Del { .. } => {
                    fs::remove_file(&dst).map_err(io(&dst))?;
                    let mut dir = dst.parent();
                    while let Some(d) = dir.filter(|d| d != game && fs::remove_dir(d).is_ok()) {
                        dir = d.parent();
                    }
                }
                Op::Put { by, .. } => {
                    let s = source(op).expect("put");
                    place_put(&s, &dst, path, by.is_some())?
                }
                Op::Doc { .. } => write_atomic(&dst, &c.desired.docs[path].bytes)?,
            }
        }
        if let Some((n, g)) = &mut g {
            g.status = Status::Complete;
            write_toml(&self.gen_path(*n), g)?;
        }
        Ok(())
    }

    /// Finishes an interrupted generation, or rolls back to the last complete one.
    pub fn recover(&mut self, finish: bool) -> Result<u32> {
        self.refuse_running()?;
        let mut pending = self
            .history()?
            .into_iter()
            .filter(|g| g.1.status == Status::InProgress);
        let (n, mut g) = pending
            .next_back()
            .ok_or_else(|| input("nothing to recover"))?;
        let last = self.last()?.unwrap_or_default();
        let list = if finish { g.mods.clone() } else { last.mods };
        // What the interrupted generation wrote: its files on disk now, or their temp files.
        // Only folders above these may be pruned: an empty folder it never wrote to stays.
        let game = &self.state.game;
        let written: Vec<String> = g
            .files
            .keys()
            .filter(|p| game.join(p).is_file() || tmp_path(&game.join(p)).is_file())
            .cloned()
            .collect();
        // The temp files an interrupted write left, then the folders it created and left empty.
        let paths = g.files.keys().chain(last.files.keys());
        for p in paths {
            let _ = fs::remove_file(tmp_path(&game.join(p)));
        }
        let c = self.check(&list)?;
        self.realize(&c, None)?;
        self.prune(&c.base, written.iter().map(String::as_str));
        g.status = if finish {
            Status::Complete
        } else {
            Status::RolledBack
        };
        write_toml(&self.gen_path(n), &g)?;
        Ok(n)
    }

    /// Removes the empty folders above `paths` (files an interrupted apply wrote) that hold no
    /// base file. A folder with anything in it, or one the base has files in, stays.
    fn prune<'a>(&self, base: &Snapshot, paths: impl IntoIterator<Item = &'a str>) {
        // Lowercase: never removes a base folder that differs only in case (Windows).
        let kept: BTreeSet<String> = base
            .files
            .keys()
            .flat_map(|p| parents(p))
            .map(str::to_lowercase)
            .collect();
        for p in paths {
            for d in parents(p) {
                if kept.contains(&d.to_lowercase())
                    || fs::remove_dir(self.state.game.join(d)).is_err()
                {
                    break;
                }
            }
        }
    }

    /// Re-applies the last complete generation over the drift.
    pub fn restore(&mut self) -> Result<(Plan, Option<u32>)> {
        let list = self.last()?.unwrap_or_default().mods;
        self.apply(&list, "restore", true, false)
    }

    /// Re-applies generation `n` through apply and makes its mods the list (others disabled).
    pub fn rollback(&mut self, n: u32, write: bool) -> Result<(Plan, Option<u32>)> {
        let mut hist = self.history()?.into_iter();
        let g = hist.find(|g| g.0 == n && g.1.status == Status::Complete);
        let g = g
            .ok_or_else(|| input(format!("no complete generation {n}")))?
            .1;
        if g.base != self.state.base {
            return Err(input(format!("generation {n} predates an accepted drift")));
        }
        let out = self.apply(&g.mods, &format!("rollback to {n}"), write, true)?;
        if write {
            let rest = self.state.mods.iter().filter(|m| !g.mods.contains(m));
            self.state.disabled = rest.cloned().collect();
            self.state.mods = g.mods.iter().chain(&self.state.disabled).cloned().collect();
            self.save()?;
        }
        Ok(out)
    }

    /// Takes the drifted files as they are on disk into a new base and records the new expected
    /// tree; the next apply re-applies the mods. Returns the drifted paths.
    pub fn accept_drift(&mut self) -> Result<Vec<String>> {
        self.refuse_pending()?;
        let mut c = self.check(&self.enabled())?;
        for p in &c.drift {
            match c.cur.get(p) {
                Some(h) => c.base.files.insert(p.clone(), h.clone()),
                None => c.base.files.remove(p),
            };
            let _ = fs::remove_file(self.dir.join("originals").join(p));
        }
        // A kit map whose text was never kept is taken as it is now too.
        let map = &self.t.kit_map.clone();
        let unkept = c.base.files.contains_key(map) && !c.base.docs.contains_key(map);
        // Not while a mod puts or hides it: the game's file is then that mod's, or absent.
        let owns = |p: &Package| p.puts.contains_key(map) || p.hides.contains(map);
        let unkept = unkept && !self.packages()?.values().any(owns);
        let size = fs::metadata(self.state.game.join(map)).map(|m| m.len());
        if let (true, Ok(size)) = (unkept, &size) {
            let size = *size;
            let taken = FileHash {
                size,
                ..Default::default()
            };
            c.base.files.insert(map.clone(), taken);
        }
        let unkept = unkept && size.is_ok();
        let changed = |p: &str| c.drift.iter().any(|d| d == p) || (unkept && p == map);
        c.base.refresh(&self.state.game, &self.t, changed)?;
        self.save_base(&c.base)?;
        let mut g = self.last()?.unwrap_or_default();
        g.files.retain(|p, _| !changed(p));
        g.hidden.retain(|p| !changed(p));
        (g.note, g.base) = ("accept-drift".into(), self.state.base.clone());
        write_toml(&self.gen_path(self.next()?), &g)?;
        Ok(c.drift)
    }
}

/// The folders above tree path `p`, deepest first.
fn parents(p: &str) -> impl Iterator<Item = &str> {
    p.rmatch_indices('/').map(move |(i, _)| &p[..i])
}
