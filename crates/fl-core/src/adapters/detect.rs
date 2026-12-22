//! Game discovery (grilling Q10): a bounded scan of the usual places (~/Games for
//! Lutris/Heroic/umu, Steam libraries and their compatdata prefixes; on Windows also `C:\Games`,
//! `D:\Games`, the Desktop and two levels under every drive) for the game exe and for Wine
//! prefixes holding `SPGAME/Football Life`, and [`search`], a deeper scan of the whole computer
//! the user asks for. On Windows the user profile stands in for the prefix. The user always
//! picks, also when several installs are found.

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

/// Never descended: system and trash folders, prefix links, nested Steam libraries, caches.
/// Folder links are never followed either ([`walk`] reads the entry's own type).
const SKIP: [&str; 13] = [
    "windows",
    "dosdevices",
    "shadercache",
    "steamapps",
    "$recycle.bin",
    "system volume information",
    "proc",
    "sys",
    "node_modules",
    ".git",
    ".cache",
    ".trash",
    "lost+found",
];

#[derive(Default)]
pub struct Found {
    /// Game folders, with the prefix they live in when they are inside one.
    pub games: Vec<(PathBuf, Option<PathBuf>)>,
    /// Prefixes holding `Documents/SPGAME/Football Life`.
    pub prefixes: Vec<PathBuf>,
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
    let mut unbounded = usize::MAX;
    let left = &mut unbounded;
    walk(&home.join("Games"), exe, 7, &mut found, left);
    #[cfg(windows)]
    {
        for d in [r"C:\Games", r"D:\Games"] {
            walk(Path::new(d), exe, 4, &mut found, left);
        }
        walk(&home.join("Desktop"), exe, 3, &mut found, left);
        // `D:\FL27`, `E:\Games\FL27`: a game folder near a drive's root.
        for d in drives() {
            walk(&d, exe, 2, &mut found, left);
        }
        if crate::settings::fl_docs(home).is_some() {
            found.prefixes.push(home.into());
        }
    }
    for l in &libs {
        walk(&l.join("common"), exe, 2, &mut found, left);
        walk(&l.join("compatdata"), exe, 7, &mut found, left);
    }
    finish(found)
}

/// Sorted, without repeats (a folder reached from two roots), each game with its prefix.
fn finish(mut found: Found) -> Found {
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

/// The drive roots that exist (`C:\` … `Z:\`) on Windows; none elsewhere.
pub fn drives() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    // From C: on: A: and B: are floppy letters, slow to probe when mapped.
    let roots = (b'C'..=b'Z').map(|c| PathBuf::from(format!("{}:\\", c as char)));
    roots.filter(|d| d.is_dir()).collect()
}

/// How deep [`search`] goes under each root, and how many folders it visits at most.
pub const SEARCH_DEPTH: u32 = 8;
pub const SEARCH_FOLDERS: usize = 400_000;

/// Searches the whole computer for `exe`: every drive on Windows; on Linux the home folder,
/// the Steam libraries' and other mount points (`/mnt`, `/media`, `/run/media`, `/var/mnt`,
/// `/opt`). Slower than [`detect`]; the user asks for it, and picks among what it finds.
pub fn search(home: &Path, exe: &str) -> Found {
    let mut roots = drives();
    if !cfg!(windows) {
        roots.push(home.into());
        let mounts = ["/mnt", "/media", "/run/media", "/var/mnt", "/opt"];
        roots.extend(mounts.iter().map(PathBuf::from));
    }
    search_in(&roots, exe, SEARCH_DEPTH, SEARCH_FOLDERS)
}

/// [`search`] over `roots`, at most `depth` levels and `folders` folders in all.
pub fn search_in(roots: &[PathBuf], exe: &str, depth: u32, folders: usize) -> Found {
    let (mut found, mut left) = (Found::default(), folders);
    for r in roots {
        walk(r, exe, depth, &mut found, &mut left);
    }
    finish(found)
}

/// Visits `dir` and its subfolders down to `depth`, collecting game folders and prefixes;
/// every folder read takes one from `left`, and at zero the walk stops.
fn walk(dir: &Path, exe: &str, depth: u32, found: &mut Found, left: &mut usize) {
    if *left == 0 {
        return;
    }
    *left -= 1;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let (mut subdirs, mut exe_here, mut data, mut workspace) = (Vec::new(), false, false, false);
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        exe_here |= name.eq_ignore_ascii_case(exe);
        data |= is_dir && name == "data";
        workspace |= !is_dir && name == "state.toml";
        if is_dir && !SKIP.contains(&name.as_str()) {
            subdirs.push(e.path());
        }
    }
    // An fl-modman workspace keeps copies of game files (mods, originals): never a game.
    if workspace {
        return;
    }
    // A game has its `Data` folder beside the exe; a mod that ships the exe (an update, a
    // modified exe) does not.
    if exe_here && data {
        found.games.push((dir.into(), None));
    }
    if wine_docs(dir).is_some() {
        found.prefixes.push(dir.into());
    }
    if depth > 0 {
        subdirs
            .iter()
            .for_each(|d| walk(d, exe, depth - 1, found, left));
    }
}
