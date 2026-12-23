//! A Stadium Server stadium → `@stadiums/<name>/` + one `map_teams` row for `--team`.

use super::*;
use crate::codec::map_teams::{MapTeams, Team, known, likely, normalize_key};

pub struct Stadium;

impl ModKind for Stadium {
    /// A `stadium*` entry, or livecpk content with `AddOn/` or one slot's models (docs/engine.md).
    fn detect(&self, top: &Listing) -> u8 {
        let named = |n: &String| n.to_ascii_lowercase().starts_with("stadium");
        let addon = top.dirs.iter().any(|d| d.eq_ignore_ascii_case("AddOn"));
        let livecpk = livecpk::Livecpk.detect(top) > 0;
        let slots = || (top.below)("Asset/model/bg").iter().filter(|d| slot(d).is_some()).count();
        let players = || (top.below)("Asset/model").iter().any(|d| d.eq_ignore_ascii_case("character"));
        let server = livecpk && (addon || slots() == 1 && !players());
        let hit = top.files.iter().chain(&top.dirs).any(named) || server;
        if hit { 30 } else { 0 }
    }

    fn contribute(&self, root: &Root) -> Contribution {
        let to = format!("@stadiums/{}/", root.name);
        folder(root, root.name, &to, |m| {
            m.map_teams = vec![row(root)?];
            Ok(())
        })
    }

    fn describe(&self) -> &'static str {
        "Stadium"
    }
}

/// The `team, slot, name, folder` row of a stadium; how the team and slot are found: docs/engine.md.
fn row(root: &Root) -> Result<String> {
    let rows = root.base.docs.get(&root.t.map_teams);
    let map = rows.map(|d| MapTeams::parse(&d.text));
    let Some(team) = root.team else {
        return Err(Error::NeedsTeam(likely(map.as_ref(), root.name)));
    };
    if root.name.contains([',', '#']) {
        let name = root.name;
        return Err(input(format!("a stadium folder cannot have , or # in its name: {name:?}")));
    }
    let (team, slot) = team.split_once(',').unwrap_or((team, ""));
    let id = team_id(map.as_ref(), team.trim())?;
    let rows = map.as_ref().map(MapTeams::rows).unwrap_or_default();
    let slot = match (slot.trim(), rows.into_iter().find(|r| r.key == normalize_key(&id))) {
        ("", _) if let Some(s) = bg_slot(root.files) => s,
        ("", Some(r)) => r.fields[1].clone(),
        ("", None) => return Err(Error::NeedsSlot(id)),
        (s, _) => s.into(),
    };
    Ok(format!("{id}, {slot}, {n}, {n}", n = root.name))
}

/// The id `team` stands for: an id, the name of a map row (the first wins), or one of the table.
pub(super) fn team_id(map: Option<&MapTeams>, team: &str) -> Result<String> {
    if team.parse::<u64>().is_ok() {
        return Ok(team.to_string());
    }
    let same = |t: &&Team| t.name.eq_ignore_ascii_case(team);
    let rows = map.map(MapTeams::teams).unwrap_or_default();
    if let Some(row) = rows.iter().find(same) {
        return Ok(row.id.clone());
    }
    let found: Vec<&Team> = known().iter().filter(same).collect();
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => Err(input(format!("no team named {team:?}: use its id"))),
        several => {
            let ids = several.iter().map(|t| format!("{} ({})", t.id, t.league));
            let ids = ids.collect::<Vec<_>>().join(", ");
            Err(input(format!("several teams are named {team:?}, use the id: {ids}")))
        }
    }
}

/// The `NNN` of a stadium slot folder name (`st009`).
fn slot(s: &str) -> Option<&str> {
    let st = s.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("st"));
    let n = s.get(2..).filter(|d| d.len() == 3 && d.bytes().all(|b| b.is_ascii_digit()));
    n.filter(|_| st)
}

/// The most frequent `NNN` of a `bg/stNNN/` folder in the payload (the lowest on a tie): the
/// stadium slot the mod's models are built for (`model/bg/st009/...`).
fn bg_slot(files: &[String]) -> Option<String> {
    let mut count = std::collections::BTreeMap::new();
    for f in files {
        let parts: Vec<&str> = f.split('/').collect();
        // windows(3): `stNNN` must be a folder, not the file name.
        let hit = parts.windows(3).find_map(|w| slot(w[1]).filter(|_| w[0].eq_ignore_ascii_case("bg")));
        if let Some(n) = hit {
            *count.entry(n.to_string()).or_insert(0) += 1;
        }
    }
    count.into_iter().rev().max_by_key(|c| c.1).map(|c| c.0)
}
