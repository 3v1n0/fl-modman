//! Import (grilling Q4): archive or folder → staging → mod root (single wrapper folders are
//! descended, readme/images ignored, FL layout matched case-insensitively) → a kind (`kinds`) →
//! `mods/<id>/` with its `mod.toml`, generated or given, enabled at the bottom of the list.
//! Archives the catalog knows, and `update`: docs/engine.md, "Mod versions".

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::Workspace;
use super::index::write_index;
use crate::HOST;
use crate::adapters::fs::{move_file, remove_path, sha256_file, walk_files};
use crate::base::Snapshot;
use crate::build::{Conflict, build};
use crate::catalog::{Catalog, Loader, Release};
use crate::error::{Choice, Error, Result, input, io};
use crate::kinds::{self, JUNK, Kind, Listing, Root};
use crate::manifest::{FILE_NAME, INDEX, Manifest, Package, PutFile, fold_case};
use crate::paths::{self, ext};
use crate::target::Target;

/// What to import with; every field is optional.
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    /// `--type`: the kind, instead of detecting it.
    pub kind: Option<Kind>,
    /// `--team <id>[,<slot>]`: the team of a stadium.
    pub team: Option<&'a str>,
    /// `--root` (repeatable): the mod roots, relative to the archive; several roots that do not
    /// overlap (a livecpk folder and a Lua module side by side) import as one mod.
    pub roots: &'a [&'a str],
    /// `--manifest`: a `mod.toml` (from `catalog/`) to use instead of a generated one.
    pub manifest: Option<&'a Path>,
    /// Loads the catalog of known archives; called only when the import can use it.
    pub catalog: Option<Loader<'a>>,
    /// `--update <id>`: take that mod's place and on/off state; that mod is disabled.
    pub update: Option<&'a str>,
}

type Packages = BTreeMap<String, Package>;

pub struct Imported {
    pub id: String,
    /// The mod root, relative to the archive (roots joined with ` + `).
    pub root: String,
    /// The kind of the (first) root.
    pub kind: Kind,
    /// Tree paths the mod puts.
    pub files: Vec<String>,
    /// Base files the mod hides.
    pub hidden: Vec<String>,
    /// Paths the mod hides that neither the base nor the game has (a no-op).
    pub absent: Vec<String>,
    /// The `map_teams` rows the mod adds (a stadium's team and slot).
    pub map_teams: Vec<String>,
    /// The kit map rows the mod adds (a team and its kit folder).
    pub kit_map: Vec<String>,
    /// Conflicts with the enabled mods; the new mod is the lowest, so it wins.
    pub conflicts: Vec<Conflict>,
    /// The catalog release the archive was recognised as.
    pub release: Option<Release>,
    /// Files that tie a guessed mod to one game version, labelled for the player.
    pub tied: Vec<String>,
    /// The install was guessed: no catalog release and no given `mod.toml`.
    pub guessed: bool,
}

impl Imported {
    /// Lines for the player when the install was guessed; empty otherwise.
    pub fn notice(&self) -> Vec<String> {
        if !self.guessed {
            return Vec::new();
        }
        let head = "fl-modman does not know this file: it guessed how to install it, so it may or \
                    may not work";
        let mut out = vec![head.to_string()];
        out.extend(cap(self.tied.clone()));
        out
    }
}

/// `text` without control characters and direction overrides, safe to print.
pub fn printable(text: &str) -> String {
    let hidden =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    text.chars().filter(|c| !hidden(*c)).collect()
}

/// A label for each program file and compiled Lua file of a package.
fn tied(dir: &Path, pkg: &Package) -> Vec<String> {
    let kind = |(path, put): (&String, &PutFile)| {
        let program =
            ["dll", "exe", "asi"].contains(&ext(path.trim_end_matches(['.', ' '])).as_str());
        let mut head = [0u8; 2];
        let file = fs::File::open(dir.join(&put.source));
        let lua = file.and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == *b"\x1bL";
        let what = match (program, lua) {
            (true, _) => "a program file",
            (false, true) => "a compiled Lua file",
            (false, false) => return None,
        };
        let path = printable(path);
        Some(format!(
            "{path}: {what}, often made for one game version; it can fail on another"
        ))
    };
    pkg.puts.iter().filter_map(kind).collect()
}

/// The entries of `dir` that matter for detection.
fn listing<'a>(dir: &Path, base: &'a Snapshot, t: &'a Target) -> Result<Listing<'a>> {
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for e in fs::read_dir(dir).map_err(io(dir))? {
        let (e, name) = e.map(|e| (e.path(), e.file_name())).map_err(io(dir))?;
        let name = name.to_string_lossy().into_owned();
        if e.is_dir() && name != "__MACOSX" {
            dirs.push(name);
        } else if e.is_file() && !JUNK.contains(&ext(&name).as_str()) {
            files.push(name);
        }
    }
    files.sort();
    dirs.sort();
    let at = dir.to_path_buf();
    Ok(Listing {
        files,
        dirs,
        base,
        t,
        below: Box::new(move |sub| folders_below(&at, sub)),
    })
}

/// The folder names inside `dir/sub`, each part of `sub` matched whatever its case.
fn folders_below(dir: &Path, sub: &str) -> Vec<String> {
    let real = |p: &PathBuf| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let mut at = dir.to_path_buf();
    for part in sub.split('/') {
        // The exact name first: listing the folder for each of many names would be quadratic.
        let exact = at.join(part);
        let named = |e: &PathBuf| real(e) && file_name(e).eq_ignore_ascii_case(part);
        let other = || sorted(&at).unwrap_or_default().into_iter().find(named);
        match Some(exact).filter(real).or_else(other) {
            Some(next) => at = next,
            None => return Vec::new(),
        }
    }
    let inside = sorted(&at).unwrap_or_default();
    inside
        .iter()
        .filter(|e| real(e))
        .map(|e| file_name(e))
        .collect()
}

/// How many folders below the start the search for mod roots goes.
const SEARCH_DEPTH: usize = 4;

/// Roots, each with the kind its place gives it (else it is detected).
type Parts = Vec<(PathBuf, Option<Kind>)>;

/// The roots of an import.
struct Roots {
    dirs: Parts,
    /// What import does if the Sider layout it guessed does not build: one root, or a refusal.
    fallback: Option<Result<PathBuf>>,
}

impl Roots {
    fn one(dir: PathBuf) -> Self {
        let dirs = vec![(dir, None)];
        Self {
            dirs,
            fallback: None,
        }
    }
}

/// The folder names of a Sider layout.
const LAYOUT: [&str; 3] = ["modules", "livecpk", "content"];

/// The folder `root` is a layout part of: the path above its `modules`, `livecpk` or `content`.
fn layout_parent(root: &str) -> Option<String> {
    let parts: Vec<&str> = root.split('/').collect();
    let named = |p: &&str| LAYOUT.iter().any(|l| l.eq_ignore_ascii_case(p));
    let i = parts.iter().position(named)?;
    let fits = match parts[i].to_ascii_lowercase().as_str() {
        "modules" => i + 1 == parts.len(),
        "livecpk" => i + 2 == parts.len(),
        // content/ is taken whole, so a candidate inside it is fine.
        _ => true,
    };
    fits.then(|| parts[..i].join("/"))
}

/// The parts of the Sider layout the candidates `found` make, if they are all its folder holds.
fn sider_layout(
    top: &Path,
    found: &[(String, Kind)],
    whole_archive: bool,
) -> Result<Option<Parts>> {
    let mut parents = found.iter().map(|(r, _)| layout_parent(r));
    let Some(Some(p)) = parents.next() else {
        return Ok(None);
    };
    // Other content beside the layout's folder would be left out, unless it is another choice.
    let partial = whole_archive && !p.is_empty() && !left_out(top, &p)?.is_empty();
    if parents.any(|q| q.as_ref() != Some(&p)) || partial {
        return Ok(None);
    }
    let dir = top.join(&p);
    let kinds: BTreeMap<PathBuf, Kind> = found.iter().map(|(r, k)| (top.join(r), *k)).collect();
    let part = |d: &Path, want: &str| kinds.get(d).filter(|k| k.describe() == want).copied();
    let real_dir = |d: &Path| fs::symlink_metadata(d).is_ok_and(|m| m.is_dir());
    let (mut parts, mut module, mut content) = (Vec::new(), None, None);
    let mut seen = BTreeSet::new();
    for e in sorted(&dir)? {
        let name = file_name(&e).to_ascii_lowercase();
        // Two spellings of one layout folder would overwrite each other.
        if LAYOUT.contains(&name.as_str()) && !seen.insert(name.clone()) {
            return Ok(None);
        }
        match name.as_str() {
            "modules" => match part(&e, "Lua").filter(|_| real_dir(&e)) {
                Some(k) => module = Some((e, Some(k))),
                None => return Ok(None),
            },
            "content" if real_dir(&e) => {
                // A stadium needs its team, at any depth; a link is for the old path to refuse.
                let stadium = |f: &String| f.split('/').any(|p| lower(p).starts_with("stadium"));
                match payload(&e, true) {
                    Ok(files) if files.is_empty() => {}
                    Ok(files) if !files.iter().any(stadium) => {
                        content = Some((e, Some(kinds::CONTENT)));
                    }
                    _ => return Ok(None),
                }
            }
            "livecpk" if real_dir(&e) => {
                for c in sorted(&e)? {
                    let taken = LAYOUT.contains(&file_name(&c).to_ascii_lowercase().as_str());
                    // Inside `livecpk/` a folder with one stadium slot is a livecpk of the layout.
                    let own = part(&c, "Stadium").filter(|_| !names_stadium(&c));
                    let as_livecpk = part(&c, "Livecpk").or(own.map(|_| kinds::LIVECPK));
                    match (as_livecpk, is_doc(&c)?) {
                        (Some(k), _) if !taken && real_dir(&c) => parts.push((c, Some(k))),
                        (None, true) => {}
                        _ => return Ok(None),
                    }
                }
            }
            _ if name == "__macosx" || beside(&e)? => {}
            _ => return Ok(None),
        }
    }
    // Livecpk folders alone may be variants: the player picks. Livecpk first: it names the kind.
    let others = module.is_some() || content.is_some();
    parts.extend(module);
    parts.extend(content);
    Ok((others && parts.len() > 1).then_some(parts))
}

/// Whether `dir` holds an entry a Stadium Server stadium has: `stadium*` or `AddOn`.
fn names_stadium(dir: &Path) -> bool {
    let named = |p: PathBuf| {
        let name = lower(&file_name(&p));
        name.starts_with("stadium") || name == "addon"
    };
    sorted(dir).is_ok_and(|entries| entries.into_iter().any(named))
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// The name of the last part of `p`.
fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// What the player can pick among `found`: each root, or the folder of a whole Sider layout.
fn choices(top: &Path, found: &[(String, Kind)]) -> Result<Vec<Choice>> {
    let mut by_folder: BTreeMap<String, Vec<(String, Kind)>> = BTreeMap::new();
    for c in found {
        let folder = layout_parent(&c.0).filter(|p| !p.is_empty());
        let members = by_folder.entry(folder.unwrap_or(c.0.clone())).or_default();
        members.push(c.clone());
    }
    let mut picks: Vec<(String, Vec<(PathBuf, Kind)>)> = Vec::new();
    for (root, members) in by_folder {
        let layout = match members[0].0 != root {
            true => sider_layout(top, &members, false)?,
            false => None,
        };
        match layout {
            Some(parts) => {
                let parts = parts.into_iter().filter_map(|(d, k)| Some((d, k?)));
                picks.push((root, parts.collect()));
            }
            None => picks.extend(members.into_iter().map(|(r, k)| {
                let dir = top.join(&r);
                (r, vec![(dir, k)])
            })),
        }
    }
    let replaced = |parts: &Vec<(PathBuf, Kind)>| -> BTreeSet<String> {
        let files = parts.iter().flat_map(|(d, k)| replaced_files(d, *k));
        files.collect()
    };
    let replaced: Vec<_> = picks.iter().map(|p| replaced(&p.1)).collect();
    let choices = picks.into_iter().zip(variants(&replaced));
    Ok(choices
        .map(|((root, parts), variant)| {
            let mut kinds: Vec<_> = parts.iter().map(|p| p.1.describe()).collect();
            kinds.dedup();
            Choice {
                root,
                kinds,
                variant,
            }
        })
        .collect())
}

/// The game files a mod root replaces, as the lowercase game path, or `cpk/<path>` inside a livecpk.
fn replaced_files(dir: &Path, kind: Kind) -> Vec<String> {
    let kind = kind.describe();
    // A folder with a link lists nothing here; it is refused when picked.
    let files = payload(dir, kind == "Content").unwrap_or_default();
    let files = files.iter().map(|f| lower(f));
    let place = |f: String| match kind {
        "Livecpk" => format!("cpk/{f}"),
        "Lua" => format!("sideraddons/modules/{f}"),
        "Content" => format!("sideraddons/content/{f}"),
        "Stadium" => format!(
            "sideraddons/content/stadiums/{}/{f}",
            lower(&file_name(dir))
        ),
        "Download" => format!("download/{f}"),
        // Loose files name their own place; inside a livecpk folder, its name does not count.
        _ => match f
            .strip_prefix("sideraddons/livecpk/")
            .and_then(|r| r.split_once('/'))
        {
            Some((_, inner)) => format!("cpk/{inner}"),
            None => f,
        },
    };
    // A livecpk holds no readme or preview picture: those shared by a pack are no game file.
    let beside = |f: &String| f.starts_with("cpk/") && NOT_CPK.contains(&ext(f).as_str());
    files.map(place).filter(|f| !beside(f)).collect()
}

/// Which choices are variants: at least half of what one replaces, another replaces too.
fn variants(replaced: &[BTreeSet<String>]) -> Vec<bool> {
    let mut times_replaced: BTreeMap<&str, usize> = BTreeMap::new();
    for f in replaced.iter().flatten() {
        *times_replaced.entry(f).or_default() += 1;
    }
    let shared = |f: &&String| times_replaced[f.as_str()] > 1;
    let mostly_shared = |files: &&BTreeSet<String>| {
        let n = files.iter().filter(shared).count();
        n > 0 && n * 2 >= files.len()
    };
    let contested: BTreeSet<&String> = replaced.iter().filter(mostly_shared).flatten().collect();
    // The other side of a variant is one too, however much more it holds.
    let variant = |files: &BTreeSet<String>| files.iter().any(|f| contested.contains(f));
    replaced.iter().map(variant).collect()
}

/// The modules of `wanted` (lowercase) that the text files of the roots list, in the order written.
fn listed_modules(top: &Path, roots: &[PathBuf], wanted: &BTreeSet<String>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for file in readmes(top, roots) {
        let bytes = fs::read(&file).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        for name in text.lines().filter_map(module_line) {
            if wanted.contains(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// The text files a mod's notes are in: beside the path down to each root, then inside it.
fn readmes(top: &Path, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    let mut dirs = std::collections::VecDeque::new();
    for root in roots {
        let above = root.ancestors().skip(1).take_while(|a| a.starts_with(top));
        dirs.extend(above.map(|a| (a.to_path_buf(), SEARCH_DEPTH)));
        dirs.push_back((root.clone(), 0));
    }
    while let Some((dir, depth)) = dirs.pop_front() {
        if !seen.insert((dir.clone(), depth >= SEARCH_DEPTH)) {
            continue;
        }
        let mut here = Vec::new();
        for e in sorted(&dir).unwrap_or_default() {
            let Ok(m) = fs::symlink_metadata(&e) else {
                continue;
            };
            let text = ["txt", "md"].contains(&ext(&file_name(&e)).as_str());
            if m.is_dir() && depth < SEARCH_DEPTH {
                dirs.push_back((e, depth + 1));
            } else if m.is_file() && text && m.len() <= README_MAX {
                here.push(e);
            }
        }
        // A file named like a readme is read before a changelog or a credits file.
        here.sort_by_key(|f| !lower(&file_name(f)).starts_with("read"));
        files.extend(here);
    }
    files.truncate(READMES_MAX);
    files
}

/// The module a `lua.module = "name"` line names, lowercase.
fn module_line(line: &str) -> Option<String> {
    let line = line.trim_start_matches('\u{feff}').trim();
    let value = line.strip_prefix("lua.module")?.trim_start();
    let name = value.strip_prefix('=')?.trim_start().strip_prefix('"')?;
    name.split_once('"').map(|(name, _)| lower(name))
}

/// How many text files of a mod are read for its `lua.module` lines, and how large each may be.
const READMES_MAX: usize = 32;
const README_MAX: u64 = 256 * 1024;

/// The entries of `dir`, sorted.
fn sorted(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).map_err(io(dir))? {
        out.push(e.map_err(io(dir))?.path());
    }
    out.sort();
    Ok(out)
}

/// Finds the mod root, or the parts of one Sider layout.
fn find_root(top: &Path, base: &Snapshot, t: &Target, kind: Option<Kind>) -> Result<Roots> {
    let (mut dir, mut wrappers) = (top.to_path_buf(), 0);
    loop {
        let l = listing(&dir, base, t)?;
        if kinds::detect(&l).is_some() {
            return Ok(Roots::one(dir));
        }
        match (l.files.is_empty(), l.dirs.as_slice()) {
            (true, [only]) => dir.push(only),
            _ => break,
        }
        wrappers += 1;
    }
    let reached = dir;
    // Depth counts from where the wrappers end, so a deeply wrapped mod keeps every part;
    // with a given type it counts from the top, as in 0.5.0, so the wrapper stays the root.
    let start = if kind.is_some() { wrappers } else { 0 };
    let (mut found, mut todo) = (Vec::new(), vec![(reached.clone(), start)]);
    while let Some((dir, depth)) = todo.pop() {
        let l = listing(&dir, base, t)?;
        match kinds::detect(&l) {
            Some(k) => found.push((rel(top, &dir), k)),
            None if depth < SEARCH_DEPTH => {
                todo.extend(l.dirs.iter().map(|d| (dir.join(d), depth + 1)));
            }
            None => {}
        }
    }
    // A folder of pictures can look like a stadium: it is no root while a real one exists.
    let mut real = Vec::new();
    for (root, k) in &found {
        if !is_doc(&top.join(root))? {
            real.push((root.clone(), *k));
        }
    }
    if !real.is_empty() {
        found = real;
    }
    // Faces or kits in several folders are one mod: each folder has its own player or team.
    let set = |name: &str| found.iter().all(|(_, k)| k.describe() == name);
    let wanted = kind.is_none_or(|k| set(k.describe()));
    if wanted && found.len() > 1 && (set("Faces") || set("Kits")) {
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let left = beside_roots(top, &found)?;
        if !left.is_empty() {
            return Err(Error::PartialRoot(found[0].0.clone(), cap(left)));
        }
        let dirs = found.iter().map(|(r, k)| (top.join(r), Some(*k))).collect();
        let fallback = None;
        return Ok(Roots { dirs, fallback });
    }
    let layout = match kind {
        None => sider_layout(top, &found, true)?,
        Some(_) => None,
    };
    // One candidate is the root when everything beside it on the way down is documentation or
    // media (a screenshots folder, an install guide); else importing it would drop content.
    let single = if let [(root, _)] = found.as_slice() {
        let left = left_out(top, root)?;
        match left.is_empty() {
            true => Ok(top.join(root)),
            false => Err(Error::PartialRoot(root.clone(), cap(left))),
        }
    } else if !found.is_empty() {
        found.sort_by(|a, b| a.0.cmp(&b.0));
        // With a given type the roots mean something else: no choices to suggest.
        let choices = match kind {
            None => choices(top, &found)?,
            Some(_) => Vec::new(),
        };
        Err(Error::AmbiguousRoot {
            candidates: found,
            choices,
        })
    } else if kind.is_some() {
        Ok(reached)
    } else {
        Err(Error::NoModContent(entries(top, &reached)?))
    };
    match layout {
        Some(dirs) => Ok(Roots {
            dirs,
            fallback: Some(single),
        }),
        None => single.map(Roots::one),
    }
}

/// Readme, licence, changelog and guide files, images, and the mod's own install scripts
/// (fl-modman does their job): what a mod ships but does not need.
const DOCS: [&str; 19] = [
    "txt", "md", "pdf", "doc", "docx", "rtf", "html", "htm", "url", "png", "jpg", "jpeg", "gif",
    "bmp", "webp", "bat", "cmd", "ps1", "sh",
];

/// Files a mod ships inside a livecpk folder that the game never reads from there.
const NOT_CPK: [&str; 16] = [
    "txt", "md", "pdf", "doc", "docx", "rtf", "html", "htm", "url", "png", "jpg", "jpeg", "gif",
    "bmp", "nfo", "db",
];

/// Video files: a tutorial when one lies beside a mod root, payload anywhere else.
const VIDEO: [&str; 5] = ["mp4", "mkv", "avi", "mov", "webm"];

/// Whether `p`, beside a mod root, is documentation, media or a tutorial video.
fn beside(p: &Path) -> Result<bool> {
    let video = p.is_file() && VIDEO.contains(&ext(&file_name(p)).as_str());
    Ok(video || is_doc(p)?)
}

/// Whether `p` is a documentation or media file, or a folder holding only such files.
fn is_doc(p: &Path) -> Result<bool> {
    let mut open = vec![p.to_path_buf()];
    while let Some(p) = open.pop() {
        let m = fs::symlink_metadata(&p).map_err(io(&p))?;
        if m.is_dir() {
            open.extend(sorted(&p)?);
        } else if !m.is_file() || !DOCS.contains(&ext(&file_name(&p)).as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The entries beside the path from `top` down to the candidate `root` that are not
/// documentation or media (folders with a trailing `/`), sorted.
fn left_out(top: &Path, root: &str) -> Result<Vec<String>> {
    let (mut out, mut dir) = (Vec::new(), top.to_path_buf());
    for part in root.split('/').filter(|p| *p != ".") {
        for e in fs::read_dir(&dir).map_err(io(&dir))? {
            let e = e.map_err(io(&dir))?;
            let name = e.file_name();
            if name == part || name == "__MACOSX" || beside(&e.path())? {
                continue;
            }
            out.push(rel(top, &e.path()) + if e.path().is_dir() { "/" } else { "" });
        }
        dir.push(part);
    }
    out.sort();
    Ok(out)
}

/// The entries of `dir` (folders with a trailing `/`), relative to `top`: the first 8, sorted.
fn entries(top: &Path, dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).map_err(io(dir))? {
        let e = e.map_err(io(dir))?.path();
        out.push(rel(top, &e) + if e.is_dir() { "/" } else { "" });
    }
    out.sort();
    Ok(cap(out))
}

/// What importing every root of `found` would leave out, sorted.
fn beside_roots(top: &Path, found: &[(String, Kind)]) -> Result<Vec<String>> {
    let mut out = BTreeSet::new();
    for (root, _) in found {
        out.extend(left_out(top, root)?);
    }
    let holds_root = |e: &String| {
        let dir = e.trim_end_matches('/');
        let inside = |r: &str| {
            r.strip_prefix(dir)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        found.iter().any(|(r, _)| inside(r))
    };
    Ok(out.into_iter().filter(|e| !holds_root(e)).collect())
}

/// The first 8 of `out`, then how many more there are.
fn cap(mut out: Vec<String>) -> Vec<String> {
    if out.len() > 8 {
        let more = out.len() - 8;
        out.truncate(8);
        out.push(format!("{more} more"));
    }
    out
}

/// `dir` relative to `top`, with `/` between parts on every OS ("." for `top` itself).
fn rel(top: &Path, dir: &Path) -> String {
    let r = dir.strip_prefix(top).unwrap_or(dir).components();
    let parts: Vec<_> = r.map(|c| c.as_os_str().to_string_lossy()).collect();
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// The payload files under `dir` (readme and image files at its top and `__MACOSX` left out);
/// a link or special file is an error.
fn payload(dir: &Path, all: bool) -> Result<Vec<String>> {
    let mut files = Vec::new();
    let mut add = |rel: &str, _: &Path, _: &fs::Metadata| {
        let junk = !all && !rel.contains('/') && JUNK.contains(&ext(rel).as_str());
        if !junk && !rel.starts_with("__MACOSX/") {
            files.push(rel.to_string());
        }
        Ok(())
    };
    let mut skipped = Vec::new();
    walk_files(dir, "", &mut add, &mut skipped)?;
    match skipped.first() {
        Some(s) => Err(input(format!(
            "the archive holds a link or special file: {s}"
        ))),
        None => Ok(files),
    }
}

/// One manifest with the puts and document entries of every root's, in order (the shape of the
/// catalog's multi-part mods).
fn merge(parts: Vec<Result<Manifest>>) -> Result<Manifest> {
    let mut all = Manifest::default();
    for m in parts {
        let m = m?;
        // Several roots of one kind share their put and their `cpk.root`.
        for put in m.put {
            if !all.put.iter().any(|p| p.from == put.from && p.to == put.to) {
                all.put.push(put);
            }
        }
        for root in m.cpk_root {
            if !all.cpk_root.contains(&root) {
                all.cpk_root.push(root);
            }
        }
        all.lua_module.extend(m.lua_module);
        all.map_teams.extend(m.map_teams);
        all.kit_map.extend(m.kit_map);
    }
    Ok(all)
}

/// The catalog of an import, loaded when first needed.
struct Lazy<'a> {
    load: Option<Loader<'a>>,
    cell: OnceCell<Catalog>,
}

impl Lazy<'_> {
    fn get(&self) -> Result<Option<&Catalog>> {
        if let (None, Some(load)) = (self.cell.get(), self.load) {
            let _ = self.cell.set(load()?);
            crate::lap("catalog");
        }
        Ok(self.cell.get())
    }
}

/// The name of `src` without its extension, and the mod id its words make.
fn name_and_id(src: &Path) -> (String, String) {
    let stem = if src.is_dir() {
        src.file_name()
    } else {
        src.file_stem()
    };
    let stem = stem.map_or(String::new(), |s| s.to_string_lossy().into_owned());
    let words = stem.to_lowercase();
    let words = words.split(|c: char| !c.is_alphanumeric());
    let id: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let id = id.join("-");
    (stem, id)
}

/// The release the archive `src` is; none for a folder or with a kind, roots or manifest given.
fn recognise(src: &Path, opt: &Options, catalog: &Lazy) -> Result<Option<Release>> {
    let explicit = opt.kind.is_some() || !opt.roots.is_empty() || opt.manifest.is_some();
    if explicit || !src.is_file() {
        return Ok(None);
    }
    match catalog.get()? {
        Some(c) => Ok(c.recognise(&sha256_file(src)?).cloned()),
        None => Ok(None),
    }
}

/// The version of a mod as a message shows it: free text of a `mod.toml`, so no control characters.
fn shown(version: Option<&String>) -> String {
    let plain = |v: &String| printable(v);
    version.map_or("(version not recorded)".into(), plain)
}

impl Workspace {
    /// Refuses a known file whose mod is in the list: that version, or another one that is on.
    fn refuse_installed(&self, r: &Release) -> Result<()> {
        let (name, version) = (r.name.clone(), r.version.clone());
        // The mods of this catalog mod, lowest first: id, version, on.
        let mut mods = Vec::new();
        for id in self.state.mods.iter().rev() {
            if let Some(m) = self
                .manifest(id)
                .ok()
                .filter(|m| m.name.as_ref() == Some(&name))
            {
                mods.push((id.clone(), m.version, !self.state.disabled.contains(id)));
            }
        }
        let same = |on| {
            mods.iter()
                .find(|m| m.2 == on && m.1.as_ref() == Some(&version))
        };
        let other = mods.iter().find(|m| m.2);
        // Switched off, it is the answer only when no version is on.
        let off = same(false).filter(|_| other.is_none());
        if let Some((id, _, on)) = same(true).or(off) {
            let (id, on) = (id.clone(), *on);
            return Err(Error::AlreadyInstalled {
                name,
                version,
                id,
                on,
            });
        }
        match other {
            Some((id, have, _)) => Err(Error::OtherVersion {
                name,
                have: shown(have.as_ref()),
                new: version,
                id: id.clone(),
            }),
            None => Ok(()),
        }
    }

    /// Refuses `--update old` with a known file of another catalog mod than `old` is.
    fn refuse_other_mod(&self, old: &str, r: Option<&Release>, catalog: &Lazy) -> Result<()> {
        self.position(old)?;
        let (Some(r), Some(c)) = (r, catalog.get()?) else {
            return Ok(());
        };
        match self.manifest(old).ok().and_then(|m| m.name) {
            Some(name) if name != r.name && c.names(&name) => Err(input(format!(
                "{old} is {name}, and this file is {} {}: --update replaces a mod with another \
                 version of the same mod",
                r.name, r.version
            ))),
            _ => Ok(()),
        }
    }

    /// `id`, or `id-2`, `id-3`, … when a mod has it: an update often keeps the archive's name.
    fn free_id(&self, id: String) -> String {
        let taken = |id: &str| self.dir.join("mods").join(id).exists() || self.position(id).is_ok();
        if id.is_empty() || !taken(&id) {
            return id;
        }
        let free = |n| Some(format!("{id}-{n}")).filter(|c| !taken(c));
        (2..).find_map(free).expect("a free id")
    }

    /// Refuses mod `new` when an enabled mod the catalog knows has its name or mostly its files.
    fn refuse_look_alike(&self, new: &str, pkgs: &Packages, catalog: &Lazy) -> Result<()> {
        let new = &pkgs[new];
        for id in self.enabled().iter().rev() {
            let Some((old, name)) = pkgs
                .get(id)
                .and_then(|p| Some((p, p.manifest.name.as_ref()?)))
            else {
                continue;
            };
            let shared = new.puts.keys().filter(|k| old.puts.contains_key(*k));
            let files = shared.count() * 2 >= new.puts.len().max(old.puts.len()).max(1);
            let named = new.manifest.name.as_ref();
            let named = named.is_some_and(|n| n.eq_ignore_ascii_case(name));
            if (named || files) && catalog.get()?.is_some_and(|c| c.names(name)) {
                return Err(Error::MaybeNewer {
                    name: name.clone(),
                    have: shown(old.manifest.version.as_ref()),
                    id: id.clone(),
                });
            }
        }
        Ok(())
    }
}

/// What `stage` needs to know about the import.
struct Source<'a> {
    /// The extracted archive, or the folder.
    top: &'a Path,
    /// The name of the archive or folder, without extension.
    stem: &'a str,
    /// The release the archive is, when the catalog knows it.
    known: Option<&'a Release>,
}

/// Builds the package of `roots` in `out` (payload, `mod.toml`, index); the roots and first kind.
fn stage(
    ws: &Workspace,
    base: &Snapshot,
    src: &Source,
    out: &Path,
    opt: &Options,
    roots: Parts,
    moved: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(Vec<PathBuf>, Kind)> {
    let (top, stem) = (src.top, src.stem);
    let placed: Vec<Option<Kind>> = roots.iter().map(|d| d.1).collect();
    let dirs: Vec<PathBuf> = roots.into_iter().map(|d| d.0).collect();
    if dirs.len() > 1 && opt.kind.is_some() {
        return Err(input("--type takes a single --root"));
    }
    let (t, team) = (&ws.t, opt.team);
    let (mut found, mut copies, mut manifests) = (Vec::new(), Vec::new(), Vec::new());
    for (dir, placed) in dirs.iter().zip(placed) {
        // A link below the folder given would bring files from outside it.
        let below = dir.ancestors().take_while(|a| *a != top);
        if below.into_iter().any(|a| a.is_symlink()) {
            let root = rel(top, dir);
            return Err(input(format!(
                "the mod root {root} is behind a link: import the real folder"
            )));
        }
        let kind = opt
            .kind
            .or(placed)
            .or(kinds::detect(&listing(dir, base, t)?));
        let kind = kind.ok_or_else(|| input("cannot tell the mod type; pass --type"))?;
        let name = dir.file_name().filter(|_| dir != top);
        let name = name.map_or(stem.to_string(), |n| n.to_string_lossy().into_owned());
        let files = payload(dir, placed.is_some_and(|k| k.describe() == "Content"))?;
        let (name, files) = (name.as_str(), files.as_slice());
        let c = kind.contribute(&Root {
            name,
            files,
            base,
            t,
            team,
        });
        copies.extend(c.files.into_iter().map(|(from, to)| (dir.join(from), to)));
        manifests.push(c.manifest);
        found.push(kind);
    }
    let mut seen = BTreeSet::new();
    if let Some((_, to)) = copies
        .iter()
        .find(|(_, to)| !seen.insert(to.to_lowercase()))
    {
        return Err(input(format!("two roots hold {to}")));
    }
    let manifest = match manifests.len() {
        1 => manifests.remove(0),
        _ => merge(manifests).map(|m| Manifest {
            name: Some(stem.to_string()),
            ..m
        }),
    };
    // The modules the author's `lua.module` lines name trade places into the order written.
    let manifest = manifest.map(|mut m| {
        let wanted: BTreeSet<String> = m.lua_module.iter().map(|n| lower(n)).collect();
        let listed = match wanted.len() {
            0 | 1 => Vec::new(),
            _ => listed_modules(top, &dirs, &wanted),
        };
        let place = |name: &String| listed.iter().position(|l| *l == lower(name));
        let mut named: Vec<String> = m
            .lua_module
            .iter()
            .filter(|n| place(n).is_some())
            .cloned()
            .collect();
        named.sort_by_key(place);
        let mut named = named.into_iter();
        for module in m.lua_module.iter_mut().filter(|n| place(n).is_some()) {
            *module = named.next().unwrap_or_default();
        }
        m
    });
    let kind = found[0];
    let given = match (opt.manifest, src.known) {
        (Some(m), _) => Some(fs::read_to_string(m).map_err(io(m))?),
        (None, r) => r.map(|r| r.manifest_toml.clone()),
    };
    let toml = match (given, team) {
        (Some(_), Some(_)) => {
            return Err(input(
                "--team does nothing with --manifest or a catalog manifest (its rows are used)",
            ));
        }
        (Some(text), None) => text,
        (None, _) => {
            let m = manifest?;
            if team.is_some() && m.map_teams.is_empty() && m.kit_map.is_empty() {
                return Err(input(format!(
                    "--team is for stadiums and kits, and this mod is {kind:?}: pass --type stadium if it is one"
                )));
            }
            toml::to_string(&m).expect("manifest serializes")
        }
    };
    for (from, to) in &copies {
        let to = out.join(to);
        fs::create_dir_all(to.parent().expect("file")).map_err(io(out))?;
        move_file(from, &to)?;
        moved.push((from.clone(), to));
    }
    fs::write(out.join(FILE_NAME), toml).map_err(io(out))?;
    write_index(out)?;
    Ok((dirs, kind))
}

/// Puts every file a failed import moved back where it came from, then drops the staged package.
fn restore_moves(moved: &mut Vec<(PathBuf, PathBuf)>, out: &Path) {
    for (src, staged) in moved.drain(..).rev() {
        if let Some(parent) = src.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = move_file(&staged, &src);
    }
    let _ = fs::remove_dir_all(out);
}

/// Removes the folders an imported folder left empty, up to and including `top`.
fn clean_source_dirs(top: &Path, moved: &[(PathBuf, PathBuf)]) {
    for (src, _) in moved {
        let mut dir = src.parent();
        while let Some(d) = dir.filter(|d| d.starts_with(top)) {
            if fs::remove_dir(d).is_err() || d == top {
                break;
            }
            dir = d.parent();
        }
    }
}

/// Imports an archive or folder as `mods/<id>/` (id from its name) and enables it at the
/// bottom of the list. The mod is built in `staging/` and moved into `mods/` only once it loads;
/// a given manifest must find every `put.from` in the payload.
pub fn import(ws: &mut Workspace, src: &Path, opt: Options) -> Result<Imported> {
    let (stem, id) = name_and_id(src);
    let catalog = Lazy {
        load: opt.catalog,
        cell: OnceCell::new(),
    };
    let known = recognise(src, &opt, &catalog)?;
    crate::lap("recognise");
    let id = match (opt.update, &known) {
        (Some(old), r) => {
            ws.refuse_other_mod(old, r.as_ref(), &catalog)?;
            ws.free_id(id)
        }
        (None, Some(r)) => ws.refuse_installed(r).map(|()| id)?,
        (None, None) => id,
    };
    // A known archive takes its roots and type from its release.
    let roots: Vec<&str> = match &known {
        Some(r) => r.roots.iter().map(String::as_str).collect(),
        None => opt.roots.to_vec(),
    };
    let kind = opt.kind.or(known.as_ref().and_then(|r| r.kind));
    let opt = Options {
        kind,
        roots: &roots,
        ..opt
    };
    let (staging, dest) = (ws.dir.join("staging"), ws.dir.join("mods").join(&id));
    if id.is_empty() || dest.exists() || ws.state.mods.contains(&id) {
        return Err(input(format!("mod {id:?} already exists or has no name")));
    }
    // Leftovers of an earlier archive would become part of this mod.
    remove_path(&staging)?;
    let (top, out) = (staging.join("archive"), staging.join("mod").join(&id));
    let is_folder = src.is_dir();
    let top = if is_folder {
        src.to_path_buf()
    } else {
        HOST.extract(src, &top).map(|()| top)?
    };
    let base = &ws.base()?;
    let source = Source {
        top: &top,
        stem: &stem,
        known: known.as_ref(),
    };
    let roots = match opt.roots {
        [] => find_root(&top, base, &ws.t, opt.kind)?,
        roots => {
            let mut given = Vec::new();
            for r in roots {
                given.push(top.join(paths::normalize(r)?));
            }
            for (i, a) in given.iter().enumerate() {
                let over = |b: &&PathBuf| a.starts_with(b) || b.starts_with(a);
                if let Some(b) = given[i + 1..].iter().find(over) {
                    let (a, b) = (rel(&top, a), rel(&top, b));
                    return Err(input(format!("the roots {a} and {b} overlap")));
                }
            }
            let mut dirs = Vec::new();
            for dir in given {
                // A given folder that is no mod root itself is searched: a whole Sider layout.
                let real = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
                let plain = opt.kind.is_some() || !real;
                match plain || kinds::detect(&listing(&dir, base, &ws.t)?).is_some() {
                    true => dirs.push((dir, None)),
                    false => match find_root(&dir, base, &ws.t, None) {
                        Ok(found) => dirs.extend(found.dirs),
                        Err(_) => dirs.push((dir, None)),
                    },
                }
            }
            let fallback = None;
            Roots { dirs, fallback }
        }
    };
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let package = |roots: Parts, moved: &mut Vec<(PathBuf, PathBuf)>| {
        let _ = fs::remove_dir_all(&out);
        moved.clear();
        let built = (|| {
            let (dirs, kind) = stage(ws, base, &source, &out, &opt, roots, moved)?;
            let pkg = Package::load(&out, &ws.t).map_err(|e| {
                match opt.manifest.is_some() || known.is_some() {
                    // A given manifest's `from` paths follow the staged layout: name it.
                    true => input(format!("{e}; the package holds: {}", top_entries(&out))),
                    false => e,
                }
            })?;
            Ok((dirs, kind, pkg))
        })();
        if built.is_err() {
            restore_moves(moved, &out);
        }
        built
    };
    let result = (|| -> Result<(Vec<PathBuf>, Kind, Packages, Vec<Conflict>)> {
        let (dirs, kind, pkg) = match (package(roots.dirs, &mut moved), roots.fallback) {
            (Err(_), Some(Ok(dir))) => package(vec![(dir, None)], &mut moved),
            (Err(_), Some(Err(refusal))) => Err(refusal),
            (built, _) => built,
        }?;
        let mut pkgs = ws.packages()?;
        pkgs.insert(id.clone(), pkg);
        if ws.t.case_insensitive {
            fold_case(&mut pkgs, &base.files);
        }
        if opt.update.is_none() && known.is_none() {
            ws.refuse_look_alike(&id, &pkgs, &catalog)?;
        }
        let on = ws.enabled().into_iter();
        let list: Vec<String> = match opt.update {
            Some(old) if !ws.state.disabled.contains(old) => {
                on.map(|m| if m == old { id.clone() } else { m }).collect()
            }
            _ => on.chain([id.clone()]).collect(),
        };
        let desired = build(&ws.t, base, &pkgs, &list)?;
        ws.refuse_unkept_hides(base, &pkgs, &desired.mods)?;
        let conflicts = desired.conflicts.into_iter();
        let conflicts = conflicts
            .filter(|c| c.winner == id || c.loser == id)
            .collect();
        fs::rename(&out, &dest).map_err(io(&dest))?;
        Ok((dirs, kind, pkgs, conflicts))
    })();
    let (dirs, kind, pkgs, conflicts) = match result {
        Ok(done) => done,
        Err(e) => {
            restore_moves(&mut moved, &out);
            return Err(e);
        }
    };
    let _ = fs::remove_dir_all(&staging);
    match opt.update {
        Some(old) => {
            ws.state.mods.insert(ws.position(old)?, id.clone());
            // `insert` is false when the old mod was already disabled: the new one is too.
            if !ws.state.disabled.insert(old.into()) {
                ws.state.disabled.insert(id.clone());
            }
        }
        None => ws.state.mods.push(id.clone()),
    }
    ws.save()?;
    if is_folder {
        clean_source_dirs(&top, &moved);
    }
    let root: Vec<String> = dirs.iter().map(|d| rel(&top, d)).collect();
    let (files, root) = (pkgs[&id].puts.keys().cloned().collect(), root.join(" + "));
    let map_teams = pkgs[&id].manifest.map_teams.clone();
    let kit_map = pkgs[&id].manifest.kit_map.clone();
    let (hidden, absent) = pkgs[&id]
        .hides
        .iter()
        .cloned()
        .partition(|p| base.files.contains_key(p));
    let guessed = known.is_none() && opt.manifest.is_none();
    let tied = match guessed {
        true => tied(&dest, &pkgs[&id]),
        false => Vec::new(),
    };
    let clean = |names: Vec<String>| names.iter().map(|n| printable(n)).collect();
    let (files, hidden, absent, map_teams) =
        (clean(files), clean(hidden), clean(absent), clean(map_teams));
    let kit_map = clean(kit_map);
    Ok(Imported {
        tied,
        guessed,
        id,
        root: printable(&root),
        kind,
        files,
        hidden,
        absent,
        map_teams,
        kit_map,
        conflicts,
        release: known,
    })
}

/// The top folders and files of a staged package (without its `mod.toml`), for an error.
fn top_entries(out: &Path) -> String {
    let mut names: Vec<String> = fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name() != FILE_NAME && e.file_name() != INDEX)
        .map(|e| {
            let slash = if e.path().is_dir() { "/" } else { "" };
            format!("{}{slash}", e.file_name().to_string_lossy())
        })
        .collect();
    names.sort();
    names.join(", ")
}

#[cfg(test)]
mod shown_tests {
    #[test]
    fn a_version_reaches_a_message_without_control_characters() {
        let v = "1.0\u{1b}[31mRED\u{7}".to_string();
        assert_eq!(super::shown(Some(&v)), "1.0[31mRED");
    }
}
