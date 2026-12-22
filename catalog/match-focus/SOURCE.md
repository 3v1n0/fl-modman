# Match Focus

- Author: Kris1982 (readme credits: YouTube @Kris1982-Qin). Public URL not recorded [U].
- Download: from the author's page (no direct link kept here).
- Type: Lua module + native DLL (`content/bodycam/bodycam_dx.dll`). FL27: **claimed** (the readme names
  SP Football Life 2027; the manifest was imported on the synthetic test game only, not applied on a real one).
- Releases: [releases.toml](releases.toml). 2.1.17 is recognised by its SHA-256, so it imports with no flags.

## Original instructions (brief)

> Extract the ZIP into the game root. In sider.ini, after the nesalib line: `lua.module = "MatchFocus.lua"`
> (after `offside.lua` or `goalreplay.lua` when they are used). Needs `luajit.ext.enabled = 1` and nesalib
> (FL27 ships it). Updating from 1.x: restart the game so the DLL loads.

## Mapping

- `SiderAddons/modules/MatchFocus.lua` + `MatchFocus.ini` to `@modules/`, one `lua_module` line.
- `SiderAddons/content/bodycam/` (the DLL) to `@sider/content/bodycam/`.
- `README.md` is not installed.
- The module runs native code (the DLL) and rewrites `MatchFocus.ini`.
- 1.x was the two files in `modules/` only. Its archive is not recorded here; when it is, it gets its own
  manifest file (see catalog/README.md, "Releases").

## Import

```sh
fl-modman import MatchFocus_v2.1.17.zip
fl-modman import MatchFocus_v2.1.17.zip --update <id of the older Match Focus in the list>
```
