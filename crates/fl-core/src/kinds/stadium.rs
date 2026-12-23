//! A Stadium Server stadium → `@stadiums/<name>/` + one `map_teams` row for `--team`.

use super::*;
use crate::codec::map_teams::{MapTeams, Team, known, likely, normalize_key};

pub struct Stadium;

impl ModKind for Stadium {
    /// A `stadium*` entry, or livecpk content next to the Stadium Server `AddOn/` folder (above
    /// livecpk, which would otherwise take the stadium's `common/`).
    fn detect(&self, top: &Listing) -> u8 {
        let named = |n: &String| n.to_ascii_lowercase().starts_with("stadium");
        let addon = top.dirs.iter().any(|d| d.eq_ignore_ascii_case("AddOn"));
        let server = addon && livecpk::Livecpk.detect(top) > 0;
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

/// `team, slot, name, folder`; the team is an id, or a name from the base rows or the table; without
/// `--team id,slot` the slot is the one the mod's own
/// `bg/stNNN` folders use, else the team's row in the base.
fn row(root: &Root) -> Result<String> {
    let rows = root.base.docs.get(&root.t.map_teams);
    let map = rows.map(|d| MapTeams::parse(&d.text));
    let Some(team) = root.team else {
        return Err(Error::NeedsTeam(likely(map.as_ref(), root.name)));
    };
    let (id, slot) = team.split_once(',').unwrap_or((team, ""));
    let rows = map.as_ref().map(MapTeams::rows).unwrap_or_default();
    // A name (`--team Inter`) is looked up in the rows' comments, then in the table.
    let named = map.as_ref().map(MapTeams::teams).unwrap_or_default();
    let named = named.into_iter().find(|t| t.name.eq_ignore_ascii_case(id.trim()));
    let id = match named {
        Some(t) => t.id,
        None if id.trim().parse::<u64>().is_err() => {
            let same = |t: &Team| t.name.eq_ignore_ascii_case(id.trim());
            let found: Vec<Team> = known().into_iter().filter(same).collect();
            match found.as_slice() {
                [team] => team.id.clone(),
                [] => return Err(input(format!("no team named {id:?}: use its id"))),
                several => {
                    let ids = several.iter().map(|t| format!("{} ({})", t.id, t.league));
                    let ids = ids.collect::<Vec<_>>().join(", ");
                    return Err(input(format!(
                        "several teams are named {id:?}, use the id: {ids}"
                    )));
                }
            }
        }
        None => id.trim().to_string(),
    };
    let id = id.as_str();
    let slot = match (slot.trim(), rows.into_iter().find(|r| r.key == normalize_key(id))) {
        ("", _) if let Some(s) = bg_slot(root.files) => s,
        ("", Some(r)) => r.fields[1].clone(),
        ("", None) => {
            return Err(input(format!(
                "team {id} has no base row: use --team {id},<slot>"
            )));
        }
        (s, _) => s.into(),
    };
    Ok(format!("{}, {slot}, {n}, {n}", id.trim(), n = root.name))
}

/// The most frequent `NNN` of a `bg/stNNN/` folder in the payload (the lowest on a tie): the
/// stadium slot the mod's models are built for (`model/bg/st009/...`).
fn bg_slot(files: &[String]) -> Option<String> {
    fn slot(s: &str) -> Option<&str> {
        let st = s.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("st"));
        let n = s.get(2..).filter(|d| d.len() == 3 && d.bytes().all(|b| b.is_ascii_digit()));
        n.filter(|_| st)
    }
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
