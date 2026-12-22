# Catalog

`mod.toml` files for public mods. Links to the author's page and manifests only: never mod files or direct download links. Download each mod from its author's
page.

Each folder has a `mod.toml` and a `SOURCE.md` (author, link, archive name, what goes where, and the import command
when the mod needs `--root` or `--type`). Import with:

```sh
fl-modman import <downloaded archive> --manifest catalog/<id>/mod.toml
```

A folder with a `releases.toml` ([Releases](#releases)) lists the mod's versions. An archive whose SHA-256 is in it
needs no flags: `fl-modman import <downloaded archive>` says `This is <name> <version>: fl-modman knows this file.`
and uses the right manifest, root and type. These folders are compiled into the binary, so this works without the
repository. `cloth-fx-1-1-rc` and `offside-var-1-0-rc` are the former names of `cloth-fx` and `offside-var`: they keep
their `mod.toml` so the `--manifest` commands published with those paths still work.

FL27 column:

- verified: imported and applied with fl-modman on SP Football Life 2027 (ROG Ally, Bazzite).
- claimed: the mod page says it works with SP Football Life (sometimes an older FL).
- unknown: the page does not say, or the mod needs something FL27 may not ship.

| Mod | Type | FL27 | Source |
|---|---|---|---|
| [Cloth FX](cloth-fx) (1.1-rc) | Lua module + DLL | verified | [video](https://youtu.be/y8AvOylMSQk) |
| [Offside VAR](offside-var) (1.0-rc) | Lua module + livecpk + ReShade add-on | verified | [video](https://www.youtube.com/watch?v=RPtgnXa21W4) |
| [Next Gen Graphics 2026](next-gen-graphics) | livecpk | verified | [pesmodding](https://www.pesmodding.com/2026/04/pes-2021-next-gen-graphics-2026-by.html) |
| [Spotify Camp Nou 2026](spotify-camp-nou-2026) | stadium | verified | [pesmodding](https://www.pesmodding.com/2026/10/pes-2021-spotify-camp-nou-2026.html) |
| [Machete Immersive indicators](machete-immersive-indicators) | livecpk | verified | no public page |
| [Mariano Closs V5 (English slot)](mariano-closs-v5-eng) | livecpk | verified | no public page |
| [PS9 Ignite Soccer V15 Ultra F1](ps9-ignite-soccer) | exe + cpk + livecpk + Lua modules | verified | [evoweb](https://evoweb.uk/threads/%F0%9F%91%91-ps9-ignite-soccer-v15-ultra-basefile-fx21-sim33-fl_2026-2027-cpy-steam.107318/) |
| [Machete Immersive camera angles](machete-immersive-camera) | Lua module | claimed | no public page |
| [Match Focus](match-focus) (2.1.17, recognised) | Lua module + DLL | claimed | no public page recorded |
| [Boots & Gloves Pack October 2026](boot-root-october-2026) | livecpk | claimed | [pesmodding](https://www.pesmodding.com/2026/10/pes-2021-boots-gloves-pack-boot-root.html) |
| [Christian Pulisic face](christian-pulisic-face) | livecpk (faces) | claimed | [pesmodding](https://www.pesmodding.com/2026/10/pes-2021-christian-pulisic-face-ac.html) |
| [Erling Haaland face](erling-haaland-face) | livecpk (faces) | claimed | [pesmodding](https://www.pesmodding.com/2026/10/pes-2021fl-2026-erling-haaland-short.html) |
| [Premier League 2027 Facepack Vol.1](premier-league-2027-facepack-vol1) | livecpk (faces) | claimed | [pesmodding](https://www.pesmodding.com/2026/08/pes-2021-premier-league-2027-facepack.html) |
| [Real Faces FL26/27 (SmokePatch)](smokepatch-real-faces-fl2627) | `download/*.cpk` | claimed | [pessmokepatch](https://www.pessmokepatch.com/2025/10/faces2627.html) |
| [eFootball 2026 Soundtrack](soundtrack-efootball-2026) | `download/*.cpk` | claimed | [pes-files](https://pes-files.com/efootball-2026-soundtrack-for-pes-2021/) |
| [Referee Kit Server 2025/26](referee-kit-server-2526) | livecpk + Lua module | claimed | [pesmodding](https://www.pesmodding.com/2025/12/referee-kit-server-season-202526-pes.html) |
| [Graphic Menu FC Barcelona 2027](menu-barcelona-2027) | livecpk + Lua module | claimed (FL26) | [pesmodding](https://www.pesmodding.com/2026/07/graphic-menu-fc-barcelona-2027-sp.html) |
| [Graphic Menu FC Bayern 2027](menu-bayern-2027) | livecpk + Lua module | claimed (FL26) | [pesmodding](https://www.pesmodding.com/2026/08/graphic-menu-fc-bayern-munchen-2027-sp.html) |
| [Football Life 2026 Menu (MenuC1987)](menu-c1987-fl26) | livecpk + Lua module | claimed (FL26) | [pesmodding](https://www.pesmodding.com/2025/10/new-football-life-2026-menu-mod-intro.html) |
| [English Callnames v20](english-callnames-v20) | livecpk | claimed (older FL) | [pes-files](https://pes-files.com/pes-2021-commentary-english-callnames-v20/) |
| [Custom Commentary Server 2026](custom-commentary-server-2026) | Lua module | unknown | [pes-files](https://pes-files.com/pes-2021-custom-commentary-server-2026-v1/) |
| [Realistic EPL Camera 2026](realistic-epl-camera-2026) | Lua module | unknown | [pes-files](https://pes-files.com/pes-2021-realistic-epl-camera-mod-2026/) |
| [Realistic TV ReShade preset](realistic-tv-reshade) | loose file | unknown | [pesmodding](https://www.pesmodding.com/2024/01/pes-2021-realistic-tv-broadcast-reshade.html) |
| [ultra_hdgraphic](ultra-hdgraphic) | livecpk | unknown | no public page |

Mods fl-modman will not install (opaque `.exe` installers, whole `sider.ini` files, save-folder edits) are in
[EXCLUDED.md](EXCLUDED.md) with the reason.

To add a mod, see [For AI agents](../README.md#for-ai-agents) in the main README.

## Releases

One catalog folder is one mod, whatever its version. `releases.toml` beside `mod.toml` has one `[[release]]` per
archive the author published:

```toml
[[release]]
version = "2.1.17"                          # written into the imported mod.toml; `fl-modman list --versions` shows it
archive = "MatchFocus_v2.1.17.zip"          # the file name as downloaded, for people (never a link)
sha256 = "0695ab2d…"                        # sha256sum <archive>: 64 lowercase hex digits; this is what is recognised
root = ["MatchFocus_v2.1.17/SiderAddons"]   # optional: the --root value(s); without it the root is detected
type = "loose"                              # optional: the --type value (one root only)
manifest = "mod.toml"                       # optional: the manifest file in this folder, default mod.toml
```

To add a release:

1. `sha256sum <archive>` and add a `[[release]]` with it. The same archive under another file name is the same
   release; two different files of one version (the author repacked it) are two entries. Before merging an entry
   someone else sent, the maintainer downloads the archive from the author's own page and runs `sha256sum` on it:
   the hash in the entry must be that one. A hash only the contributor has seen is not merged, because fl-modman
   would present a repacked archive as the author's release.
2. Same layout as an existing release: name the same `manifest`. The wrapper folder usually carries the version, so
   put it in `root` and keep the manifest's `from` paths free of it. A release may leave `sha256` out until someone
   has the archive: it documents the root and type, and is not recognised.
3. Different layout (a new DLL, files that moved): `mod.toml` becomes the manifest of the newest layout and the
   older one is kept as `mod-<version>.toml`, named by the older releases' `manifest`. `from` paths follow the
   staged payload (`type = "loose"` stages the root under `game/`), as with `--manifest`.
4. Every manifest of the folder has the same `name`, and no other catalog folder uses it: an installed mod is known
   to come from this catalog mod by that name. Leave `version` out of a manifest: the release sets it.
5. `cargo test -p fl-core --test catalog` checks every entry (hash format, a hash listed once, the manifest file
   exists and loads, type, roots, names, no control characters in a version, name or archive name). The build
   refuses a symbolic link in `catalog/`. To try a release without rebuilding:
   `FL_MODMAN_CATALOG=catalog fl-modman import <archive>` (it says which catalog it used).

When the new version must replace files the old one placed elsewhere (old ReShade files next to the exe, say),
nothing extra is needed: the old version is its own mod, and switching it off removes exactly what it placed.
