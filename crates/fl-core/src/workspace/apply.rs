//! Apply and its relatives: plan a mod list against the disk with the drift check (Q9), realize
//! it as a generation (Q12), and recover, restore, roll back or accept the drift.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use super::{Generation, Status, Workspace, scan};
#[cfg(unix)]
use std::ops::Bound;

#[cfg(unix)]
use crate::adapters::fs::{canonical, symlink_dir, symlink_file, walk_files};
use crate::adapters::fs::{place, tmp_path, write_atomic, write_toml};
use crate::base::{FileHash, Snapshot, TreeManifest};
use crate::build::{Desired, build};
use crate::error::{Error, Result, input, io};
use crate::manifest::{Package, fold_case};
use crate::plan::{DirLink, Op, Plan, plan};

#[cfg(unix)]
#[derive(Debug, Clone)]
struct PlannedDirLink {
    path: String,
    target: std::path::PathBuf,
    by: String,
    files: usize,
    bytes: u64,
}

/// A mod list planned against the disk, and the paths that drifted from the expected tree.
struct Check {
    base: Snapshot,
    pkgs: BTreeMap<String, Package>,
    desired: Desired,
    cur: TreeManifest,
    plan: Plan,
    #[cfg(unix)]
    dir_links: Vec<PlannedDirLink>,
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
            #[cfg(unix)]
            dir_links: Vec::new(),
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
        let mut c = self.check(list)?;
        #[cfg(unix)]
        self.plan_links(&mut c)?;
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
        #[cfg(unix)]
        let (broken, dir_links) = {
            let planned: Vec<&str> = c.dir_links.iter().map(|l| l.path.as_str()).collect();
            let touched: Vec<&str> = c
                .plan
                .ops
                .iter()
                .map(Op::path)
                .filter(|p| !planned.iter().any(|d| is_under(d, p)))
                .collect();
            let mods_path = self.dir.join("mods");
            let mods = canonical(&mods_path).map_err(io(&mods_path))?;
            let broken = self.break_managed_links(&touched, &mods)?;
            (broken, self.realize_dir_links(c)?)
        };
        #[cfg(not(unix))]
        let (broken, dir_links): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        let in_dir_link = |path: &str| dir_links.iter().any(|d| is_under(d, path));
        let in_broken = |path: &str| broken.iter().any(|d| is_under(d, path));
        for op in &c.plan.ops {
            let path = op.path();
            if matches!(op, Op::Put { .. }) && in_dir_link(path) {
                continue;
            }
            if matches!(op, Op::Del { .. }) && in_broken(path) {
                continue;
            }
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
        #[cfg(unix)]
        {
            let ops_paths: BTreeSet<&str> = c.plan.ops.iter().map(Op::path).collect();
            self.restore_broken_links(c, &broken, &ops_paths)?;
        }
        if let Some((n, g)) = &mut g {
            g.status = Status::Complete;
            write_toml(&self.gen_path(*n), g)?;
        }
        Ok(())
    }

    /// Removes each managed directory symlink above `paths`, without touching its payload.
    #[cfg(unix)]
    fn break_managed_links(&self, paths: &[&str], mods: &std::path::Path) -> Result<Vec<String>> {
        let game = &self.state.game;
        let mut links: BTreeSet<String> = BTreeSet::new();
        let mut checked: BTreeSet<String> = BTreeSet::new();
        for path in paths {
            let mut dirs: Vec<&str> = parents(path).collect();
            dirs.reverse();
            if dirs.iter().any(|d| links.contains(*d)) {
                continue;
            }
            let mut found = None;
            for d in dirs {
                if checked.contains(d) {
                    continue;
                }
                let p = game.join(d);
                let Ok(m) = fs::symlink_metadata(&p) else {
                    checked.insert(d.to_string());
                    continue;
                };
                if m.file_type().is_symlink() {
                    let Ok(raw) = fs::read_link(&p) else {
                        continue;
                    };
                    let raw = if raw.is_absolute() {
                        raw
                    } else {
                        p.parent().unwrap_or(game).join(raw)
                    };
                    if let Ok(target) = canonical(&raw)
                        && target.starts_with(mods)
                        && target.is_dir()
                    {
                        found = Some(d.to_string());
                        break;
                    }
                }
                checked.insert(d.to_string());
            }
            if let Some(d) = found {
                links.insert(d);
            }
        }
        for d in &links {
            let p = game.join(d);
            fs::remove_file(&p).map_err(io(&p))?;
        }
        Ok(links.into_iter().collect())
    }

    /// Recreates the desired files that were only visible through removed directory links
    /// and were unchanged by the plan.
    #[cfg(unix)]
    fn restore_broken_links(
        &self,
        c: &Check,
        broken: &[String],
        ops_paths: &BTreeSet<&str>,
    ) -> Result<()> {
        use std::ops::Bound::{Included, Unbounded};

        let (game, orig) = (&self.state.game, self.dir.join("originals"));
        for d in broken {
            let prefix = format!("{d}/");
            let files = c
                .desired
                .files
                .range::<str, _>((Included(prefix.as_str()), Unbounded))
                .take_while(|(k, _)| k.starts_with(&prefix));
            for (path, prov) in files {
                if ops_paths.contains(path.as_str()) {
                    continue;
                }
                let (src, mod_file) = match &prov.by {
                    Some(m) => (c.pkgs[m].dir.join(&c.pkgs[m].puts[path].source), true),
                    None => (orig.join(path), false),
                };
                let dst = game.join(path);
                if mod_file && self.t.symlink(path) {
                    let target = canonical(&src).map_err(io(&src))?;
                    symlink_file(&target, &dst)?;
                } else {
                    place(&src, &dst, self.t.hardlink(path))?;
                }
            }
            let broken_path = game.join(d);
            let mut dir = broken_path.parent();
            while let Some(dd) = dir.filter(|dd| dd != game && fs::remove_dir(dd).is_ok()) {
                dir = dd.parent();
            }
        }
        Ok(())
    }

    /// Plans the directory symlinks for the check, for both the report and realization.
    #[cfg(unix)]
    fn plan_links(&self, c: &mut Check) -> Result<()> {
        let links = self.planned_dir_links(c)?;
        c.plan.dir_links = links
            .iter()
            .map(|l| DirLink {
                path: l.path.clone(),
                by: l.by.clone(),
                files: l.files,
                bytes: l.bytes,
            })
            .collect();
        c.dir_links = links;
        Ok(())
    }

    /// One link for each new or expandable wholly-owned linkable payload subtree.
    #[cfg(unix)]
    fn planned_dir_links(&self, c: &Check) -> Result<Vec<PlannedDirLink>> {
        let game = &self.state.game;
        let mut candidates: BTreeSet<(String, String, String)> = BTreeSet::new();
        for (dest, prov) in &c.desired.files {
            let Some(m) = &prov.by else {
                continue;
            };
            let Some(put) = c.pkgs[m].puts.get(dest) else {
                continue;
            };
            let sp: Vec<&str> = put.source.split('/').collect();
            let dp: Vec<&str> = dest.split('/').collect();
            for n in 1..=sp.len().min(dp.len()) {
                if sp[sp.len() - n..] != dp[dp.len() - n..] {
                    break;
                }
                let sdir = sp[..sp.len() - n].join("/");
                let ddir = dp[..dp.len() - n].join("/");
                if !sdir.is_empty() && !ddir.is_empty() {
                    candidates.insert((m.clone(), sdir, ddir));
                }
            }
        }
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_by(|a, b| {
            let depth = |(_, _, d): &(String, String, String)| d.matches('/').count();
            depth(a)
                .cmp(&depth(b))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut plan_ops: Vec<(&str, &Op)> = c.plan.ops.iter().map(|op| (op.path(), op)).collect();
        plan_ops.sort_by_key(|(p, _)| *p);
        let mut links: Vec<PlannedDirLink> = Vec::new();
        for (m, sdir, ddir) in candidates {
            if links
                .iter()
                .any(|l| l.path == ddir || is_under(&l.path, &ddir))
                || has_symlink_ancestor(game, &ddir)
            {
                continue;
            }
            let dest_path = game.join(&ddir);
            let prefix = format!("{ddir}/");
            let existing = match fs::symlink_metadata(&dest_path) {
                Ok(m) if m.file_type().is_symlink() => {
                    if ops_under(&plan_ops, &prefix).is_empty() {
                        continue;
                    }
                    true
                }
                Ok(m) if m.is_dir() => true,
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(io(&dest_path)(e)),
            };
            let Some(rels) = self.dir_link_files(c, &m, &sdir, &ddir) else {
                continue;
            };
            if rels.len() < 2 {
                continue;
            }
            let src_dir = c.pkgs[&m].dir.join(&sdir);
            if !fs::symlink_metadata(&src_dir).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            let mut actual = BTreeSet::new();
            let mut skipped: Vec<String> = Vec::new();
            let walked = walk_files(
                &src_dir,
                "",
                &mut |rel, _, _| {
                    actual.insert(rel.to_string());
                    Ok(())
                },
                &mut skipped,
            );
            if walked.is_err() || !skipped.is_empty() || actual != rels {
                continue;
            }
            if existing {
                if !dir_tree_fits(&dest_path, &rels) {
                    continue;
                }
            } else {
                let ops = ops_under(&plan_ops, &prefix);
                let all_puts = ops.len() == rels.len()
                    && ops.iter().all(|(p, op)| match op {
                        Op::Put { by: Some(bm), .. } if bm == &m => p
                            .strip_prefix(&prefix)
                            .is_some_and(|rel| rels.contains(rel)),
                        _ => false,
                    });
                if !all_puts {
                    continue;
                }
            }
            let target = canonical(&src_dir).map_err(io(&src_dir))?;
            let mut bytes = 0u64;
            for rel in &rels {
                let dest = format!("{ddir}/{rel}");
                if let Some(prov) = c.desired.files.get(&dest) {
                    bytes += prov.hash.size;
                }
            }
            links.push(PlannedDirLink {
                path: ddir,
                target,
                by: m,
                files: rels.len(),
                bytes,
            });
        }
        Ok(links)
    }

    #[cfg(unix)]
    fn realize_dir_links(&self, c: &Check) -> Result<Vec<String>> {
        use std::ops::Bound::{Included, Unbounded};

        let (game, orig) = (&self.state.game, self.dir.join("originals"));
        let mut links = Vec::new();
        for l in &c.dir_links {
            let dst = game.join(&l.path);
            let prefix = format!("{}/", l.path);
            let bases = c
                .base
                .files
                .range::<str, _>((Included(prefix.as_str()), Unbounded))
                .take_while(|(k, _)| k.starts_with(&prefix));
            for (path, _) in bases {
                let (from, kept) = (game.join(path), orig.join(path));
                if !kept.exists() && fs::symlink_metadata(&from).is_ok_and(|m| m.is_file()) {
                    place(&from, &kept, self.t.hardlink(path))?;
                }
            }
            match fs::symlink_metadata(&dst) {
                Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {
                    fs::remove_dir_all(&dst).map_err(io(&dst))?;
                }
                Ok(_) => fs::remove_file(&dst).map_err(io(&dst))?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io(&dst)(e)),
            }
            symlink_dir(&l.target, &dst)?;
            links.push(l.path.clone());
        }
        Ok(links)
    }

    /// The payload files a directory symlink `ddir` → package folder `sdir` would cover, if
    /// every file maps one-to-one, is linkable, and touches no base file or other content.
    #[cfg(unix)]
    fn dir_link_files(
        &self,
        c: &Check,
        m: &str,
        sdir: &str,
        ddir: &str,
    ) -> Option<BTreeSet<String>> {
        let pkg = c.pkgs.get(m)?;
        let sp = format!("{sdir}/");
        let dp = format!("{ddir}/");
        let mut docs = c
            .desired
            .docs
            .range::<str, _>((Bound::Included(dp.as_str()), Bound::Unbounded));
        if docs.next().is_some_and(|(k, _)| k.starts_with(&dp)) {
            return None;
        }
        if first_under(&c.desired.hidden, &dp) {
            return None;
        }
        let mut rels = BTreeSet::new();
        let range = pkg
            .payload
            .range::<str, _>((Bound::Included(sp.as_str()), Bound::Unbounded));
        for (k, _) in range.take_while(|(k, _)| k.starts_with(&sp)) {
            let rel = k.strip_prefix(&sp)?;
            let dest = format!("{ddir}/{rel}");
            let prov = c.desired.files.get(&dest)?;
            if prov.by.as_deref() != Some(m) {
                return None;
            }
            let put = pkg.puts.get(&dest)?;
            if put.source != *k || !self.t.symlink(&dest) {
                return None;
            }
            rels.insert(rel.to_string());
        }
        if rels.is_empty() {
            return None;
        }
        let count = c
            .desired
            .files
            .range::<str, _>((Bound::Included(dp.as_str()), Bound::Unbounded))
            .take_while(|(k, _)| k.starts_with(&dp))
            .count();
        (count == rels.len()).then_some(rels)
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
        let paths: BTreeSet<&str> = g
            .files
            .keys()
            .chain(last.files.keys())
            .map(String::as_str)
            .collect();
        for p in &paths {
            if paths.contains(format!("{p}.flmm-tmp").as_str()) {
                continue;
            }
            let _ = fs::remove_file(tmp_path(&game.join(p)));
        }
        let mut c = self.check(&list)?;
        #[cfg(unix)]
        self.plan_links(&mut c)?;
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

fn is_under(dir: &str, path: &str) -> bool {
    path.len() > dir.len() && path.starts_with(dir) && path.as_bytes()[dir.len()] == b'/'
}

#[cfg(unix)]
fn first_under<V>(map: &BTreeMap<String, V>, prefix: &str) -> bool {
    map.range::<str, _>((Bound::Included(prefix), Bound::Unbounded))
        .next()
        .is_some_and(|(k, _)| k.starts_with(prefix))
}

/// Whether an ancestor of tree path `rel` is already a symlink.
#[cfg(unix)]
fn has_symlink_ancestor(game: &std::path::Path, rel: &str) -> bool {
    let mut dirs: Vec<&str> = parents(rel).collect();
    dirs.reverse();
    dirs.into_iter()
        .any(|d| fs::symlink_metadata(game.join(d)).is_ok_and(|m| m.file_type().is_symlink()))
}

#[cfg(unix)]
fn ops_under<'a>(ops: &'a [(&'a str, &'a Op)], prefix: &str) -> &'a [(&'a str, &'a Op)] {
    let lo = ops.partition_point(|(p, _)| *p < prefix);
    let hi = ops[lo..].partition_point(|(p, _)| p.starts_with(prefix));
    &ops[lo..lo + hi]
}

/// Whether every entry under `dir` belongs to the expected payload paths `rels`, so the
/// directory can be replaced by one link without losing anything else.
#[cfg(unix)]
fn dir_tree_fits(dir: &std::path::Path, rels: &BTreeSet<String>) -> bool {
    fn visit(dir: &std::path::Path, prefix: &str, rels: &BTreeSet<String>) -> bool {
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for e in entries {
            let Ok(e) = e else {
                return false;
            };
            let Ok(name) = e.file_name().into_string() else {
                return false;
            };
            let rel = match prefix.is_empty() {
                true => name,
                false => format!("{prefix}/{name}"),
            };
            let p = e.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                return false;
            };
            if m.file_type().is_symlink() {
                let prefix = format!("{rel}/");
                let wanted = rels.contains(&rel) || has_prefix(rels, &prefix);
                if !wanted {
                    return false;
                }
            } else if m.is_dir() {
                let prefix = format!("{rel}/");
                if !has_prefix(rels, &prefix) || !visit(&p, &rel, rels) {
                    return false;
                }
            } else if !rels.contains(&rel) {
                return false;
            }
        }
        true
    }
    visit(dir, "", rels)
}

/// Whether any expected path starts with `prefix`.
#[cfg(unix)]
fn has_prefix(rels: &BTreeSet<String>, prefix: &str) -> bool {
    rels.range::<str, _>((Bound::Included(prefix), Bound::Unbounded))
        .next()
        .is_some_and(|r| r.starts_with(prefix))
}
