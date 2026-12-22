//! Game discovery (grilling Q10): a bounded scan of the usual places (~/Games for
//! Lutris/Heroic/umu, Steam libraries and their compatdata prefixes; on Windows also `C:\Games`,
//! `D:\Games`, the Desktop and two levels under every drive) for the game exe and for Wine
//! prefixes holding `SPGAME/Football Life`, and [`search`], a deeper scan of the whole computer
//! the user asks for. On Windows the user profile stands in for the prefix. The user always
//! picks, also when several installs are found.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use crate::adapters::fs::canonical;
use crate::settings::wine_docs;

/// The Proton launch options FL27 needs (grilling Q18).
pub const OVERRIDES: &str = "lsteamclient=d;steamclient64=n;steam_api64=n,b;winmm=n,b";

/// The Steam config (`shortcuts.vdf` or `localconfig.vdf`) that holds [`OVERRIDES`], if any.
/// Read only: fl-modman never edits Steam files.
pub fn overrides_set(home: &Path) -> Option<PathBuf> {
    let users = fs::read_dir(home.join(".local/share/Steam/userdata"));
    let config = |u: fs::DirEntry| {
        ["shortcuts.vdf", "localconfig.vdf"].map(|f| u.path().join("config").join(f))
    };
    let set = |f: &PathBuf| {
        fs::read(f).is_ok_and(|b| {
            b.windows(OVERRIDES.len())
                .any(|w| w == OVERRIDES.as_bytes())
        })
    };
    users
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(config)
        .find(set)
}

/// Never descended: system folders, prefix links, nested Steam libraries (the quick scan reads
/// them through `libraryfolders.vdf`), caches. Trash folders too (see [`skipped`]). Folder links
/// are never followed ([`visit`] reads each entry's own type).
const SKIP: [&str; 10] = [
    "windows",
    "dosdevices",
    "shadercache",
    "steamapps",
    "$recycle.bin",
    "system volume information",
    "node_modules",
    ".git",
    ".cache",
    "lost+found",
];

/// `name` (lowercase) is never descended: [`SKIP`], or a trash folder (`~/.local/share/Trash`,
/// `.Trash-1000` on removable drives), where a deleted copy of the game is not an install.
fn skipped(name: &str) -> bool {
    SKIP.contains(&name) || name == "trash" || name.starts_with(".trash")
}

#[derive(Default)]
pub struct Found {
    /// Game folders, with the prefix they live in when they are inside one.
    pub games: Vec<(PathBuf, Option<PathBuf>)>,
    /// Prefixes holding `Documents/SPGAME/Football Life`.
    pub prefixes: Vec<PathBuf>,
    /// [`search`] ran out of folders to read before it saw them all.
    pub stopped_early: bool,
}

pub fn detect(home: &Path, exe: &str) -> Found {
    let steam = [
        ".local/share/Steam",
        ".steam/steam",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        #[cfg(windows)]
        r"C:\Program Files (x86)\Steam",
    ];
    let mut libs: Vec<PathBuf> = steam
        .iter()
        .map(|s| home.join(s).join("steamapps"))
        .collect();
    for s in steam {
        let vdf = fs::read_to_string(home.join(s).join("steamapps/libraryfolders.vdf"));
        for line in vdf.unwrap_or_default().lines() {
            let f: Vec<&str> = line.split('"').collect();
            if f.len() >= 4 && f[1] == "path" {
                libs.push(Path::new(f[3]).join("steamapps"));
            }
        }
    }
    let mut libs: Vec<PathBuf> = libs.iter().filter_map(|l| canonical(l).ok()).collect();
    libs.sort();
    libs.dedup();
    let mut found = Found::default();
    walk(&home.join("Games"), exe, 7, &mut found);
    #[cfg(windows)]
    {
        for d in [r"C:\Games", r"D:\Games"] {
            walk(Path::new(d), exe, 4, &mut found);
        }
        walk(&home.join("Desktop"), exe, 3, &mut found);
        // `D:\FL27`, `E:\Games\FL27`: a game folder near a drive's root.
        for d in local_drives() {
            walk(&d, exe, 2, &mut found);
        }
        if crate::settings::fl_docs(home).is_some() {
            found.prefixes.push(home.into());
        }
    }
    for l in &libs {
        walk(&l.join("common"), exe, 2, &mut found);
        walk(&l.join("compatdata"), exe, 7, &mut found);
    }
    finish(found)
}

/// Sorted, without repeats (a folder reached from two roots or spelled in another case), each
/// game with its prefix.
fn finish(mut found: Found) -> Found {
    for (g, _) in &mut found.games {
        *g = canonical(g).unwrap_or(g.clone());
    }
    for p in &mut found.prefixes {
        *p = canonical(p).unwrap_or(p.clone());
    }
    found.games.sort();
    found.games.dedup();
    found.prefixes.sort();
    found.prefixes.dedup();
    for (g, pfx) in &mut found.games {
        *pfx = g
            .ancestors()
            .find(|a| a.join("drive_c").is_dir())
            .map(Path::to_path_buf);
    }
    found
}

/// Every drive letter Windows has (`C:\` …), read from the drive bitmask without touching the
/// drives, so an offline network drive does not block; none elsewhere. A: and B: are left out.
pub fn drives() -> Vec<PathBuf> {
    drive_list(false)
}

/// The local drives (fixed and removable, an SD card included): the ones detection walks. A
/// network or optical drive is slow to walk; the folder browser still reaches it.
fn local_drives() -> Vec<PathBuf> {
    drive_list(true)
}

#[cfg(windows)]
fn drive_list(local_only: bool) -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    // SAFETY: takes nothing; returns a bitmask of the drive letters in use.
    let mask = unsafe { GetLogicalDrives() };
    let local = |root: &str| {
        let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 root path that outlives the call.
        let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
        // DRIVE_REMOVABLE = 2, DRIVE_FIXED = 3.
        matches!(kind, 2 | 3)
    };
    (2..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|root| !local_only || local(root))
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
fn drive_list(_local_only: bool) -> Vec<PathBuf> {
    Vec::new()
}

/// How deep [`search`] goes under each root.
pub const SEARCH_DEPTH: u32 = 10;
/// How many folders [`search`] reads at most.
pub const SEARCH_FOLDERS: usize = 400_000;

/// Searches the whole computer for `exe`: every local drive on Windows; on Linux the home
/// folder and the places other drives and SD cards are mounted (`/mnt`, `/media`, `/run/media`,
/// `/var/mnt`, `/opt`); plus everything [`detect`] finds (Steam libraries and their prefixes).
/// Slower than [`detect`]; the user asks for it, and picks among what it finds.
pub fn search(home: &Path, exe: &str) -> Found {
    let mut roots = local_drives();
    if !cfg!(windows) {
        roots.push(home.into());
        let mounts = ["/mnt", "/media", "/run/media", "/var/mnt", "/opt"];
        roots.extend(mounts.iter().map(PathBuf::from));
    }
    let mut found = search_in(&roots, exe, SEARCH_DEPTH, SEARCH_FOLDERS);
    let quick = detect(home, exe);
    found.games.extend(quick.games);
    found.prefixes.extend(quick.prefixes);
    finish(found)
}

/// [`search`] over `roots`, at most `depth` levels below each and `folders` folders in all.
pub fn search_in(roots: &[PathBuf], exe: &str, depth: u32, folders: usize) -> Found {
    // One folder reached through two roots (a link like Bazzite's /mnt -> /var/mnt, or a root
    // inside another) is walked once.
    let mut canon: Vec<PathBuf> = roots.iter().filter_map(|r| canonical(r).ok()).collect();
    canon.sort();
    canon.dedup();
    let top: Vec<PathBuf> = canon
        .iter()
        .filter(|r| !canon.iter().any(|o| o != *r && r.starts_with(o)))
        .cloned()
        .collect();
    // Breadth first over every root at once: the shallow folders of every drive come before
    // the deep ones of a big drive, so running out of folders cuts depth, never a whole drive.
    let mut queue: VecDeque<(PathBuf, u32)> = top.into_iter().map(|r| (r, 0)).collect();
    let (mut found, mut left) = (Found::default(), folders);
    while let Some((dir, level)) = queue.pop_front() {
        if left == 0 {
            found.stopped_early = true;
            break;
        }
        left -= 1;
        let subdirs = visit(&dir, exe, &mut found);
        if level < depth {
            queue.extend(subdirs.into_iter().map(|d| (d, level + 1)));
        }
    }
    finish(found)
}

/// Visits `dir` and its subfolders down to `depth`, depth first (the quick scan's few places).
fn walk(dir: &Path, exe: &str, depth: u32, found: &mut Found) {
    let subdirs = visit(dir, exe, found);
    if depth > 0 {
        subdirs.iter().for_each(|d| walk(d, exe, depth - 1, found));
    }
}

/// Reads one folder: records it as a game or a prefix, and returns the subfolders worth
/// reading (none inside an fl-modman workspace).
fn visit(dir: &Path, exe: &str, found: &mut Found) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let (mut subdirs, mut exe_here, mut data) = (Vec::new(), false, false);
    let (mut state, mut mods) = (false, false);
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        exe_here |= name.eq_ignore_ascii_case(exe);
        // `Data` may be a link to another drive (moved to save space): followed for this check
        // only, never descended.
        data |= name == "data" && e.path().is_dir();
        state |= !is_dir && name == "state.toml";
        mods |= is_dir && name == "mods";
        if is_dir && !skipped(&name) {
            subdirs.push(e.path());
        }
    }
    // An fl-modman workspace (`state.toml` beside `mods/`) keeps copies of game files (mods,
    // originals): never a game, never descended.
    if state && mods {
        return Vec::new();
    }
    // A game has its `Data` folder beside the exe; a mod that ships the exe (an update, a
    // modified exe) does not.
    if exe_here && data {
        found.games.push((dir.into(), None));
    }
    if wine_docs(dir).is_some() {
        found.prefixes.push(dir.into());
    }
    subdirs
}
