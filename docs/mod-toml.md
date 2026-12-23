# mod.toml

A mod is a folder `mods/<id>/`: the folder name is the id, `mod.toml` describes the mod, and every other file is
payload. Unknown keys are an error; the message adds that the file may be written for a newer
fl-modman. Schema for slice 1 (grilling Q7, Q13):

```toml
name = "Camp Nou 2026"        # optional, display name (defaults to the id)
version = "1.0.0"             # optional, free text; `fl-modman list --versions` shows it, a catalog release sets it
exe = "<sha256 hex>"          # optional guard: on any other FL_2027.exe the mod is disabled with a warning

cpk_root = ['.\livecpk\Camp Nou']           # sider.ini cpk.root lines; must start with .\
lua_module = ["Camp.lua"]                   # sider.ini lua.module lines
map_teams = ["108, 002, Camp Nou, Camp Nou # Barcelona"]   # map_teams.txt rows, one per team id
kit_map = ['197, "Fenerbahce"']                           # kit map rows: team id, folder under @kits
hide = ["@data/dt18_all.cpk"]               # stock game files the mod removes (kept for undo); before any [[put]]

[[put]]                       # copy a file, or a folder when `from` ends in /
from = "Camp Nou/"            # relative to the mod folder
to = "@stadiums/Camp Nou/"    # @root/path; a `to` ending in / is a folder
```

Roots (`targets/fl27.toml`): `@game`, `@sider`, `@livecpk`, `@modules`, `@stadiums`, `@download`, `@data`.

## The five mod types

| Type | Manifest |
|---|---|
| livecpk | `[[put]]` folder → `@livecpk/<Name>/`, plus `cpk_root = ['.\livecpk\<Name>']` |
| Lua module | `[[put]]` `.lua`/`.ini` files → `@modules/`, plus `lua_module = [...]` |
| Stadium | `[[put]]` folder → `@stadiums/<Name>/`, plus one `map_teams` row with the team id |
| Kits | `[[put]]` folder → `@kits/<Team>/`, plus one `kit_map` row with the team id |
| Faces | `[[put]]` folder → `@livecpk/Faces/Asset/model/character/face/real/`, plus `cpk_root` |
| `download/*.cpk` replacement | `[[put]]` file → `@download/<file>.cpk` (the base file is the original kept for undo) |
| Loose files in the game root | `[[put]]` file → `@game/<file>` (e.g. ReShade's `dxgi.dll`) |

## Rules

- The mod list is ordered; on any conflict **the lower mod in the list wins**, and the plan reports it as
  "X overrides N file(s) of Y". Conflicts are: the same file from two mods with different bytes, the same team id in
  `map_teams`, and the same virtual path served by two mods' `cpk_root` folders (new roots go first in `sider.ini`,
  lowest mod first, because Sider's lookup is first-wins).
- New `lua.module` lines go after the base ones, in list order. A `cpk_root` or `lua_module` value already present
  (case-insensitive, `/` = `\`) is left where it is.
- A `map_teams` row replaces every other row of its team, base rows included (Sider would pick one at random). A base
  row equal to it (same slot, name and folder) stays in place.
- A `kit_map` row replaces every other row of its team in the kit map, base rows included; its folder must be inside
  `@kits` (no `..`, no drive).
- A put may not target `sider.ini`, `map_teams.txt` or a user path; a put on the kit `map.txt` is kept for mods of
  older versions and cannot be combined with `kit_map` rows of another mod (logs, caches, `ReShade.ini`, …).
- `hide` removes stock game files (files of the base snapshot) while the mod is on: the original is kept in
  `originals/` and comes back when the mod is switched off. It may not name a managed document, a folder, a path
  the same mod puts, or the game exe or version file (`FL_2027.exe`, `version.ini`, any case). A path the game did not have at init is a no-op ("already absent") while it is still absent; if
  the game has it now, the hide is refused (no original could be kept). A base file already deleted by hand when the
  hide is first applied is drift: `accept-drift`, then apply. A put and a hide of one path conflict like
  two puts.
