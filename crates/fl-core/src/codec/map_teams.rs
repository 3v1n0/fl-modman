//! Stadium server `map_teams.txt` codec (F5, F6).
//!
//! A row is `teamId, stadiumSlot, name, folder # comment`. Mirroring `stadiums.lua`: a UTF-8
//! BOM is stripped, everything after the first `#` is a comment, fields are split on `,` and
//! trimmed, and a line is a row only with at least four fields and a non-empty first field.
//! Rows with the same team id form a set (exact duplicates skipped); Sider picks one at random.

use std::sync::LazyLock;

use super::{Eol, Line, dominant_eol, fix_terminators, join_lines, split_lines};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapTeams {
    lines: Vec<Line>,
    rows: Rows,
}

/// What the rows of a map are, and the `mod.toml` field that holds a mod's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rows {
    Stadiums,
    Kits,
}

impl Rows {
    pub fn field(self) -> &'static str {
        match self {
            Rows::Stadiums => "map_teams",
            Rows::Kits => "kit_map",
        }
    }

    /// The fields of a row line, or `None` if the line is not a row.
    pub fn parse(self, line: &str) -> Option<Vec<String>> {
        match self {
            Rows::Stadiums => parse_row(line),
            Rows::Kits => parse_kit_row(line),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    /// Normalized team id (see [`normalize_key`]).
    pub key: String,
    pub fields: Vec<String>,
}

/// A team: named by a map row's trailing comment (`# Inter`), or a row of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    /// Normalized team id.
    pub id: String,
    pub name: String,
    /// The row's stadium name (third field); empty for a team of the table.
    pub stadium: String,
    /// The league in the target's table; empty for a team of the map.
    pub league: String,
}

impl Team {
    /// What tells this team from another of its name: its stadium in the map, else its league.
    pub fn home(&self) -> &str {
        match self.stadium.is_empty() {
            true => &self.league,
            false => &self.stadium,
        }
    }
}

impl MapTeams {
    pub fn parse(text: &str) -> Self {
        let (lines, rows) = (split_lines(text), Rows::Stadiums);
        MapTeams { lines, rows }
    }

    /// The kit server map: its rows are `teamId, "folder"` ([`parse_kit_row`]).
    pub fn kits(text: &str) -> Self {
        let (lines, rows) = (split_lines(text), Rows::Kits);
        MapTeams { lines, rows }
    }

    pub fn render(&self) -> String {
        join_lines(&self.lines)
    }

    pub fn rows(&self) -> Vec<Row> {
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let fields = self.rows.parse(&l.text)?;
                Some(Row {
                    line: i,
                    key: normalize_key(&fields[0]),
                    fields,
                })
            })
            .collect()
    }

    /// The teams the rows name in their comment, one per id (its first row), sorted by name
    /// (case-insensitive). Rows without a comment are left out.
    pub fn teams(&self) -> Vec<Team> {
        let mut teams: Vec<Team> = Vec::new();
        for r in self.rows() {
            let comment = self.lines[r.line].text.split_once('#').map(|c| c.1.trim());
            let Some(name) = comment.filter(|c| !c.is_empty()) else {
                continue;
            };
            if teams.iter().all(|t| t.id != r.key) {
                let stadium = r.fields.get(2).cloned().unwrap_or_default();
                let id = r.key;
                teams.push(Team {
                    id,
                    name: name.into(),
                    stadium,
                    league: String::new(),
                });
            }
        }
        teams.sort_by_key(|t| (t.name.to_lowercase(), t.id.clone()));
        teams
    }

    /// Removes the row lines in `remove` and appends the raw lines `append` after the last
    /// row line (or at the end when there are no rows), so trailing comments stay last.
    pub fn splice(&mut self, remove: &[usize], append: &[&str]) {
        let dominant = dominant_eol(&self.lines);
        let unterminated = self.lines.last().is_some_and(|l| l.eol == Eol::None);
        let anchor = self.rows().last().map(|r| r.line);
        let mut new: Vec<Line> = append
            .iter()
            .map(|r| Line {
                text: r.to_string(),
                eol: dominant,
            })
            .collect();
        let mut out = Vec::with_capacity(self.lines.len() + new.len());
        for (i, line) in self.lines.iter().enumerate() {
            if !remove.contains(&i) {
                out.push(line.clone());
            }
            if Some(i) == anchor {
                out.append(&mut new);
            }
        }
        out.append(&mut new);
        fix_terminators(&mut out, dominant, unterminated);
        self.lines = out;
    }
}

/// Team ids are compared numerically, as `tonumber` does in `stadiums.lua` ("007" == "7").
pub fn normalize_key(field: &str) -> String {
    let f = field.trim_start_matches('\u{feff}').trim();
    f.parse::<u64>()
        .map_or_else(|_| f.to_string(), |n| n.to_string())
}

/// The part of a row that `stadiums.lua` compares for duplicates: slot, name, folder.
pub fn row_identity(fields: &[String]) -> &[String] {
    &fields[1..fields.len().min(4)]
}

/// The team id and folder of a kit map line (`197, "Liga\Team"`), as `kits.lua` reads it.
pub fn parse_kit_row(text: &str) -> Option<Vec<String>> {
    let t = text.trim_start_matches('\u{feff}').trim();
    let (id, path) = t.split_once(',')?;
    let (id, path) = (id.trim(), path.trim());
    let path = match path.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => path,
    };
    let row = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && !path.trim().is_empty();
    row.then(|| vec![id.to_string(), path.trim().to_string()])
}

/// The trimmed fields of a row line, or `None` if the line is not a row.
pub fn parse_row(text: &str) -> Option<Vec<String>> {
    let t = text.trim_start_matches('\u{feff}');
    let data = t.split_once('#').map_or(t, |(d, _)| d);
    let fields: Vec<String> = data.split(',').map(|f| f.trim().to_string()).collect();
    (fields.len() >= 4 && !fields[0].is_empty()).then_some(fields)
}

/// The teams the target's table knows, by league: id, league and name.
pub fn known() -> &'static [Team] {
    const FL27: &str = include_str!("../../targets/fl27-teams.tsv");
    static KNOWN: LazyLock<Vec<Team>> = LazyLock::new(|| {
        let team = |line: &str| {
            let mut fields = line.split('\t');
            Some(Team {
                id: normalize_key(fields.next()?),
                league: fields.next()?.into(),
                name: fields.next()?.into(),
                stadium: String::new(),
            })
        };
        FL27.lines().filter_map(team).collect()
    });
    &KNOWN
}

/// How many teams a stadium's name may point at.
const SUGGESTIONS: usize = 3;

/// The teams a stadium's name points at: those it names whole, then map rows sharing a word.
pub fn likely(map: Option<&MapTeams>, stadium: &str) -> Vec<Team> {
    let (every, telling) = (all_words(stadium), words(stadium));
    let whole = |t: &Team| {
        let name = all_words(&t.name);
        !name.is_empty() && name.iter().all(|w| every.contains(w))
    };
    let shared = |t: &Team| {
        let own = words(&format!("{} {}", t.name, t.stadium));
        telling.iter().filter(|w| own.contains(w)).count()
    };
    let rows = map.map(MapTeams::teams).unwrap_or_default();
    let table = known().iter().filter(|k| rows.iter().all(|r| r.id != k.id));
    let rows = rows.iter().map(|t| (whole(t), shared(t), t));
    let table = table.map(|t| (whole(t), 0, t));
    let mut teams: Vec<_> = rows.chain(table).filter(|t| t.0 || t.1 > 0).collect();
    teams.sort_by_key(|t| std::cmp::Reverse((t.0, t.1)));
    let best = teams.into_iter().take(SUGGESTIONS);
    best.map(|t| t.2.clone()).collect()
}

/// Every word of a name, lowercase.
fn all_words(name: &str) -> Vec<String> {
    let words = name.split(|c: char| !c.is_alphabetic());
    words
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The lowercase words of a name that tell one stadium or team from another.
fn words(name: &str) -> Vec<String> {
    const COMMON: [&str; 12] = [
        "stadium", "stadion", "stadio", "estadio", "estádio", "stade", "arena", "park", "the",
        "edited", "and", "city",
    ];
    let telling = |w: &String| w.chars().count() >= 3 && !COMMON.contains(&w.as_str());
    all_words(name).into_iter().filter(telling).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FL26: &str = include_str!("../../../../tests/fixtures/fl26/map_teams.txt");

    #[test]
    fn likely_teams_share_a_telling_word_with_the_stadium_name() {
        let names = |hint: &str| -> Vec<String> {
            let teams = likely(Some(&MapTeams::parse(FL26)), hint);
            teams.into_iter().map(|t| t.name).collect()
        };
        assert_eq!(names("Anfield_2026_Edited"), ["Liverpool"]);
        assert_eq!(names("Stadio Olimpico by X"), ["Italy NT", "Lazio"]);
        assert_eq!(names("Ajax new home"), ["Ajax"]);
        // Words every stadium has, short words and digits point at no team.
        assert!(names("The Park Stadium 26 v2").is_empty());
    }

    #[test]
    fn fl26_shaped_round_trips() {
        assert_eq!(MapTeams::parse(FL26).render(), FL26);
        let mut m = MapTeams::parse(FL26);
        m.splice(&[], &[]);
        assert_eq!(m.render(), FL26);
    }

    #[test]
    fn fl26_shaped_rows_and_quirks() {
        let rows = MapTeams::parse(FL26).rows();
        // header comments and "#Addons Stadiums:" are not rows
        assert!(rows.iter().all(|r| !r.fields[0].starts_with('#')));
        let camp_nou = rows.iter().find(|r| r.key == "108").unwrap();
        assert_eq!(camp_nou.fields[3], r"common\Camp Nou");
        // tab after the comma on "12,\t006" and a trailing tab before the comment
        let olimpico = rows.iter().find(|r| r.key == "12").unwrap();
        assert_eq!(olimpico.fields[1], "006");
        assert_eq!(olimpico.fields[3], r"common\Stadio Olimpico");
    }

    #[test]
    fn bom_and_numeric_keys() {
        let m = MapTeams::parse("\u{feff}007, 001, A, B\n7, 001, A, B # dup\n");
        let rows = m.rows();
        assert_eq!(rows[0].key, "7");
        assert_eq!(rows[1].key, "7");
        assert_eq!(row_identity(&rows[0].fields), row_identity(&rows[1].fields));
    }

    #[test]
    fn append_after_last_row_before_trailing_comment() {
        let mut m = MapTeams::parse("# head\r\n1, 001, A, A\r\n\r\n# end\r\n");
        m.splice(&[], &["108, 002, Camp Nou, Camp Nou\t# Barcelona"]);
        assert_eq!(
            m.render(),
            "# head\r\n1, 001, A, A\r\n108, 002, Camp Nou, Camp Nou\t# Barcelona\r\n\r\n# end\r\n"
        );
    }

    #[test]
    fn a_known_team_is_likely_only_when_its_whole_name_is_in_the_stadium_name() {
        let names = |s: &str| {
            likely(None, s)
                .into_iter()
                .map(|t| t.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("Pisa_Romeo_Anconetani_Edited"), ["Pisa"]);
        assert_eq!(
            names("Old Trafford 2026"),
            [] as [&str; 0],
            "not Newell's Old Boys"
        );
        assert_eq!(
            names("Manchester_Arena"),
            [] as [&str; 0],
            "not Manchester City"
        );
        assert_eq!(
            names("Estadio Santa Laura"),
            [] as [&str; 0],
            "not Santa Fe"
        );
        assert_eq!(
            names("Old_Trafford_Manchester_United"),
            ["Manchester United"]
        );
        assert_eq!(names("Wembley England"), ["England"]);
        assert_eq!(known().len(), 861);
    }

    #[test]
    fn a_team_named_whole_comes_before_teams_that_share_a_word() {
        let map = MapTeams::parse("1, 001, Roma Park, x # Lazio\n2, 002, Roma Dome, x # Juve\n");
        let teams = likely(Some(&map), "Stadio Roma");
        let names: Vec<_> = teams.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Roma", "Juve", "Lazio"]);
    }

    #[test]
    fn teams_by_name_from_the_row_comments() {
        let text = "119,\t001,\tGiuseppe Meazza, Giuseppe Meazza\t# Inter\n\
                    7, 002, A, A\n\
                    119, 003, Other, Other # Inter\n";
        let mut teams = MapTeams::parse(text).teams();
        let inter = Team {
            id: "119".into(),
            name: "Inter".into(),
            stadium: "Giuseppe Meazza".into(),
            league: String::new(),
        };
        assert_eq!(
            teams,
            [inter],
            "no comment, no entry; one entry per team id"
        );
        teams = MapTeams::parse(FL26).teams();
        let names: Vec<_> = teams
            .iter()
            .map(|t| (t.name.as_str(), t.id.as_str()))
            .collect();
        assert_eq!(
            &names[..3],
            [("Ajax", "116"), ("Barcelona", "108"), ("Italy NT", "12")]
        );
        assert_eq!(teams[1].stadium, "Spotify Camp Nou");
    }

    #[test]
    fn remove_row() {
        let mut m = MapTeams::parse("1, 001, A, A\n2, 002, B, B\n");
        m.splice(&[0], &[]);
        assert_eq!(m.render(), "2, 002, B, B\n");
    }
}
