//! Game logs: which files count as logs, the tail of one, and the snapshots that keep them
//! after the game rewrites them (sider.log is rewritten at every game start).

mod common;

use std::fs;
use std::path::Path;

use common::*;
use fl_core::logs::{self, KEEP};

fn game(name: &str) -> std::path::PathBuf {
    let g = fresh(name);
    write_files(
        &g,
        &[
            ("ReShade.log", "reshade ok\n"),
            ("fl27_pk_guess.log", "guess\n"),
            ("readme.txt", "not a log\n"),
            ("SiderAddons/sider.log", "sider start\nerror: boom\n"),
            ("SiderAddons/efutsal_log/2026.txt", "futsal\n"),
            ("SiderAddons/mod/notes.txt", "not a log\n"),
            ("SiderAddons/a/b/two.log", "two levels down\n"),
            ("SiderAddons/a/b/c/deep.log", "too deep\n"),
            ("content/patch.log", "not walked\n"),
        ],
    );
    g
}

fn rels(files: &[logs::LogFile]) -> Vec<&str> {
    files.iter().map(|f| f.rel.as_str()).collect()
}

#[test]
fn find_lists_the_game_logs_with_size_and_time() {
    let g = game("logs-find");
    let found = logs::find(&g);
    assert_eq!(
        rels(&found),
        [
            "ReShade.log",
            "SiderAddons/a/b/two.log",
            "SiderAddons/efutsal_log/2026.txt",
            "SiderAddons/sider.log",
            "fl27_pk_guess.log",
        ]
    );
    let sider = found
        .iter()
        .find(|f| f.rel == "SiderAddons/sider.log")
        .unwrap();
    assert_eq!(sider.size, 24);
    assert_eq!(sider.path, g.join("SiderAddons/sider.log"));
    assert!(sider.modified.elapsed().unwrap().as_secs() < 600);
    assert!(logs::find(&g.join("missing")).is_empty());
}

#[test]
fn tail_returns_the_last_lines() {
    let d = fresh("logs-tail");
    let text: String = (1..=10).map(|i| format!("line {i}\r\n")).collect();
    fs::write(d.join("a.log"), format!("{text}last, no newline")).unwrap();
    let t = logs::tail(&d.join("a.log"), 3).unwrap();
    assert_eq!(t, ["line 9", "line 10", "last, no newline"]);
    // Not UTF-8 (a Windows code page) still reads.
    fs::write(d.join("b.log"), b"caf\xe9\n").unwrap();
    assert_eq!(logs::tail(&d.join("b.log"), 5).unwrap(), ["caf\u{fffd}"]);
    assert!(logs::tail(&d.join("missing.log"), 5).is_err());
}

fn tree_of(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<_> = tree(root).into_iter().collect();
    v.sort();
    v
}

#[test]
fn snapshot_copies_changed_logs_and_never_writes_in_the_game() {
    let g = game("logs-snap-game");
    let ws = fresh("logs-snap-ws");
    let before = tree_of(&g);

    let first = logs::snapshot(&g, &ws).unwrap().expect("first snapshot");
    assert_eq!(
        fs::read_to_string(first.join("SiderAddons/sider.log")).unwrap(),
        "sider start\nerror: boom\n"
    );
    assert!(
        logs::snapshot(&g, &ws).unwrap().is_none(),
        "nothing changed"
    );

    // The game starts again and rewrites sider.log: the crash log stays in the first snapshot.
    fs::write(g.join("SiderAddons/sider.log"), "new start\n").unwrap();
    let second = logs::snapshot(&g, &ws).unwrap().expect("changed");
    assert_ne!(first, second);
    assert_eq!(
        fs::read_to_string(first.join("SiderAddons/sider.log")).unwrap(),
        "sider start\nerror: boom\n"
    );

    let sessions = logs::sessions(&ws);
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].dir, second, "newest first");
    assert_eq!(rels(&sessions[1].files), rels(&logs::find(&g)));

    let mut after = tree_of(&g);
    after.retain(|f| f.0 != "SiderAddons/sider.log");
    let mut expected = before;
    expected.retain(|f| f.0 != "SiderAddons/sider.log");
    assert_eq!(after, expected, "the game folder is only read");
}

#[test]
fn snapshot_keeps_the_newest_sessions() {
    let g = game("logs-keep-game");
    let ws = fresh("logs-keep-ws");
    let mut made = Vec::new();
    for i in 0..KEEP + 3 {
        fs::write(g.join("ReShade.log"), "x".repeat(i + 1)).unwrap();
        made.push(logs::snapshot(&g, &ws).unwrap().unwrap());
    }
    let kept: Vec<_> = logs::sessions(&ws).into_iter().map(|s| s.dir).collect();
    let newest: Vec<_> = made.iter().rev().take(KEEP).cloned().collect();
    assert_eq!(kept, newest);
    assert!(!made[0].exists());
}

#[test]
fn no_logs_no_snapshot() {
    let g = fresh("logs-none-game");
    let ws = fresh("logs-none-ws");
    assert!(logs::snapshot(&g, &ws).unwrap().is_none());
    assert!(logs::sessions(&ws).is_empty());
}

#[test]
fn a_snapshot_keeps_only_the_end_of_a_huge_log() {
    let g = fresh("logs-huge");
    let mut big = vec![b'a'; 20 << 20];
    big.extend_from_slice(b"\nthe end\n");
    fs::create_dir_all(&g).unwrap();
    fs::write(g.join("huge.log"), &big).unwrap();
    let ws = fresh("logs-huge-ws");
    let dir = logs::snapshot(&g, &ws).unwrap().expect("a snapshot");
    let kept = fs::read(dir.join("huge.log")).unwrap();
    assert_eq!(kept.len(), 16 << 20);
    assert!(kept.ends_with(b"\nthe end\n"));
}
