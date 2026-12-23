//! Workspace formats (docs/engine.md, "Formats and migrations"). `format` in `state.toml` covers
//! every file fl-modman writes in the workspace; opening a workspace brings an older one to
//! [`FORMAT`] here, so no other code reads an older format. Format 1 is what v0.3.0 writes (base
//! snapshot schema 1, every file hashed), format 2 what v0.4.x writes (schema 2: size and mtime,
//! hashes taken lazily; history `hidden`, mod.toml `hide`), format 3 what v0.6.0 writes (the kit
//! map is a managed document, mod.toml `kit_map`). Formats 1 and 2 did not always write
//! `format`: a `state.toml` without it is told by its base snapshot's schema.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::State;
use crate::adapters::fs::{place, read_json, read_toml, remove_path, write_atomic, write_toml};
use crate::base::Snapshot;
use crate::error::{Result, input, io};

/// The format this build reads and writes.
pub const FORMAT: u32 = 3;

/// `STEPS[i]` turns format `i + 1` into `i + 2`. A step may be re-run on its own output (a crash
/// before `format` is written re-runs it), so it must be idempotent.
const STEPS: [fn(&Path) -> Result<()>; FORMAT as usize - 1] = [base_schema_2, kit_map_text];

/// Brings the workspace at `dir` to [`FORMAT`]. A newer workspace is refused before anything is
/// written. Before the first write the control files are copied to `backup-format<N>/`; if a
/// step fails they are put back, so nothing is left half-migrated.
pub(super) fn run(dir: &Path) -> Result<()> {
    let state_path = dir.join("state.toml");
    let table: toml::Table = read_toml(&state_path)?;
    let stored = table.get("format").map(|v| v.as_integer());
    let from = match stored {
        None => detect(dir, &table)?,
        Some(n) => n
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n >= 1)
            .ok_or_else(|| input(format!("{}: bad format", state_path.display())))?,
    };
    if from > FORMAT {
        return Err(input(format!(
            "this workspace was written by a newer fl-modman (format {from}); update fl-modman"
        )));
    }
    if from == FORMAT {
        // Already current; only a missing `format` (v0.4.x drops it) is written back, no backup.
        if stored.is_none() {
            let mut state: State = read_toml(&state_path)?;
            state.format = FORMAT;
            write_toml(&state_path, &state)?;
        }
        return Ok(());
    }
    // Checked before the backup: a refused open leaves nothing behind.
    if from < 3 {
        game_folder(&table)?;
    }
    let backup = backup(dir, from)?;
    let migrated = STEPS[from as usize - 1..]
        .iter()
        .try_for_each(|step| step(dir))
        .and_then(|_| {
            // Every file is in the current format now, so `State` reads it.
            let mut state: State = read_toml(&state_path)?;
            state.format = FORMAT;
            write_toml(&state_path, &state)
        });
    let Err(e) = migrated else { return Ok(()) };
    let b = backup.display();
    match restore(dir, &backup) {
        Ok(()) => Err(input(format!(
            "migrating the workspace from format {from} failed, nothing was changed (backup in {b}): {e}"
        ))),
        Err(r) => Err(input(format!(
            "migrating the workspace from format {from} failed ({e}) and putting back {b} failed ({r}): \
             copy the files in {b} back by hand"
        ))),
    }
}

/// The `format` in the `state.toml` at `path`; `None` when it has none or cannot be read.
pub(super) fn on_disk(path: &Path) -> Option<u32> {
    #[derive(Deserialize)]
    struct Stored {
        format: Option<u32>,
    }
    let text = fs::read_to_string(path).ok()?;
    toml::from_str::<Stored>(&text).ok()?.format
}

/// The format of a workspace that does not record one: its base snapshot's schema (1 or 2).
fn detect(dir: &Path, state: &toml::Table) -> Result<u32> {
    #[derive(Deserialize)]
    struct Schema {
        schema: u32,
    }
    let base = state
        .get("base")
        .and_then(|b| b.as_str())
        .unwrap_or_default();
    let path = dir.join(base);
    match read_json::<Schema>(&path)? {
        Some(Schema { schema: 1 }) => Ok(1),
        Some(Schema { schema: 2 }) => Ok(2),
        _ => Err(input(format!(
            "{}: missing or unknown snapshot schema",
            path.display()
        ))),
    }
}

/// The files fl-modman writes to describe the workspace, relative to `dir`: `state.toml`,
/// `hashes.json`, every `base-*.json`, `history/*` and `mods/<id>/{mod.toml,index.json}`. Never
/// a mod payload or `originals/`.
fn control_files(dir: &Path) -> Result<Vec<String>> {
    let names = |d: &Path| -> Result<Vec<String>> {
        match fs::read_dir(d) {
            Ok(rd) => rd
                .map(|e| Ok(e.map_err(io(d))?.file_name().to_string_lossy().into_owned()))
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(io(d)(e)),
        }
    };
    let mut out: Vec<String> = names(dir)?
        .into_iter()
        .filter(|n| {
            n == "state.toml"
                || n == "hashes.json"
                || n.starts_with("base-") && n.ends_with(".json")
        })
        .collect();
    out.extend(
        names(&dir.join("history"))?
            .into_iter()
            .map(|n| format!("history/{n}")),
    );
    for id in names(&dir.join("mods"))? {
        out.extend(["mod.toml", "index.json"].map(|f| format!("mods/{id}/{f}")));
    }
    out.retain(|rel| dir.join(rel).is_file());
    out.sort();
    Ok(out)
}

/// Copies the control files to a new `backup-format<from>/` (`-2`, `-3`… if taken: an earlier
/// backup is never overwritten).
fn backup(dir: &Path, from: u32) -> Result<PathBuf> {
    let mut b = dir.join(format!("backup-format{from}"));
    for k in 2.. {
        if !b.exists() {
            break;
        }
        b = dir.join(format!("backup-format{from}-{k}"));
    }
    for rel in control_files(dir)? {
        place(&dir.join(&rel), &b.join(&rel), false)?;
    }
    Ok(b)
}

/// Puts the control files in `backup` back, and deletes control files it does not hold.
fn restore(dir: &Path, backup: &Path) -> Result<()> {
    let kept = control_files(backup)?;
    for rel in control_files(dir)?.iter().filter(|r| !kept.contains(r)) {
        remove_path(&dir.join(rel))?;
    }
    for rel in &kept {
        place(&backup.join(rel), &dir.join(rel), false)?;
    }
    Ok(())
}

/// The game folder of `state.toml`, which the step to format 3 reads.
fn game_folder(state: &toml::Table) -> Result<PathBuf> {
    let game = state.get("game").and_then(|g| g.as_str());
    let reachable = game.map(PathBuf::from).filter(|g| g.is_dir());
    let away = "the game folder is not reachable: open the workspace again when it is";
    reachable.ok_or_else(|| input(away))
}

/// 2 → 3: keeps the kit map's text in each base snapshot that saw the file as it is now.
fn kit_map_text(dir: &Path) -> Result<()> {
    let state: toml::Table = read_toml(&dir.join("state.toml"))?;
    let map = crate::target::Target::fl27().kit_map;
    let file = game_folder(&state)?.join(&map);
    let Ok(bytes) = fs::read(&file) else {
        return Ok(());
    };
    let modified = fs::metadata(&file).and_then(|m| m.modified()).ok();
    let since = modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let mtime = since.map_or(0, |d| d.as_nanos() as u64);
    let b3 = crate::hash::b3_bytes(&bytes);
    let bases = control_files(dir)?;
    for rel in bases.iter().filter(|r| r.starts_with("base-")) {
        let path = dir.join(rel);
        // A snapshot that does not read is not this step's to refuse: older versions skip it.
        let Ok(Some(mut snap)) = read_json::<Snapshot>(&path) else {
            continue;
        };
        let seen = snap.files.get(&map).is_some_and(|f| match f.b3.is_empty() {
            true => f.same_stat(bytes.len() as u64, mtime),
            false => f.b3 == b3,
        });
        if seen && !snap.docs.contains_key(&map) {
            let text = crate::codec::DocText::decode(&bytes);
            snap.docs.insert(map.clone(), text);
            // A document's hash is always known, as when a snapshot is taken.
            if let Some(f) = snap.files.get_mut(&map) {
                f.b3 = b3.clone();
            }
            let json = serde_json::to_string_pretty(&snap).expect("snapshot serializes");
            write_atomic(&path, json.as_bytes())?;
        }
    }
    Ok(())
}

/// 1 → 2: every base snapshot becomes schema 2. A schema-1 snapshot already is valid schema 2
/// (all hashes known, no mtime: such a file is checked through `hashes.json`), so only the
/// number changes; no file is rehashed and no hash dropped.
fn base_schema_2(dir: &Path) -> Result<()> {
    for rel in control_files(dir)?
        .iter()
        .filter(|r| r.starts_with("base-"))
    {
        let path = dir.join(rel);
        let Some(mut snap) = read_json::<Snapshot>(&path)? else {
            continue;
        };
        if snap.schema == 1 {
            snap.schema = 2;
            let json = serde_json::to_string_pretty(&snap).expect("snapshot serializes");
            write_atomic(&path, json.as_bytes())?;
        }
    }
    Ok(())
}
