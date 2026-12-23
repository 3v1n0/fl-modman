//! A team's kit folder (`order.ini`, `p1/`, `g1/`) → `@kits/<team>/` + its kit map row.

use super::*;
use crate::codec::map_teams::normalize_key;

pub struct Kits;

impl ModKind for Kits {
    /// The kit server lists a team's kits in `order.ini` and `gk_order.ini`.
    fn detect(&self, top: &Listing) -> u8 {
        let order = |f: &String| ["order.ini", "gk_order.ini"].contains(&lower(f).as_str());
        // Only its lists and notes at the top: a mod with other files is another kind.
        let plain = |f: &String| order(f) || JUNK.contains(&ext(f).as_str());
        let kits = top.files.iter().any(order) && top.files.iter().all(plain);
        let other = livecpk::Livecpk.detect(top) > 0;
        if kits && !top.dirs.is_empty() && !other { 25 } else { 0 }
    }

    fn contribute(&self, root: &Root) -> Contribution {
        let id = team(root);
        // A name the kit server cannot read whole would be shared by other teams.
        let name = match (&id, folder_name(root.name)) {
            (Ok(id), n) if n != root.name || is_map_file(&n) => format!("team {id}"),
            (_, n) => n,
        };
        let dir = format!("kits/{name}");
        let to = format!("@{dir}/");
        folder(root, &dir, &to, |m| {
            m.kit_map = vec![format!("{}, \"{name}\"", id?)];
            Ok(())
        })
    }

    fn describe(&self) -> &'static str {
        "Kits"
    }
}

/// Whether `name` is a file the kit folder already has.
fn is_map_file(name: &str) -> bool {
    ["map.txt", "map_comp.txt", "dummy.bin"].contains(&lower(name).as_str())
}

fn lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// `name` in plain ASCII: the kit server reads the map with the system's code page.
fn folder_name(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || " -_.".contains(c);
    let name: String = name.chars().map(|c| if plain(c) { c } else { '_' }).collect();
    name.trim_matches([' ', '.']).to_string()
}

/// The team id: `--team`, else the one most texture names carry (`u0197p1.ftex`).
fn team(root: &Root) -> Result<String> {
    if let Some(team) = root.team {
        return stadium::team_id(None, team.trim());
    }
    let mut count = std::collections::BTreeMap::new();
    for f in root.files {
        let name = lower(f.rsplit('/').next().unwrap_or(f));
        let id = name.strip_prefix('u').and_then(|n| n.get(..4).zip(n.get(4..5)));
        if let Some((id, kit)) = id.filter(|(id, _)| id.bytes().all(|b| b.is_ascii_digit()))
            && ["p", "g"].contains(&kit)
        {
            *count.entry(normalize_key(id)).or_insert(0) += 1;
        }
    }
    let id = count.into_iter().rev().max_by_key(|c| c.1).map(|c| c.0);
    id.ok_or_else(|| Error::NeedsKitTeam(crate::codec::map_teams::likely(None, root.name)))
}
