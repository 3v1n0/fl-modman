# Engine: core + CLI (slices 1 and 2)

Linux only, FL27 only, one install, one ordered mod list where the **lower mod wins** (`grilling.md`). The CLI is the
engine behind the future GUI and a dev/test tool, not a polished user interface.

## On-disk layout

`fl-modman init <game>` creates the workspace next to the game (`<game>/../fl-modman`, or `-w <dir>`):

| Path | Contents |
|---|---|
| `state.toml` | `format` (see [Formats and migrations](#formats-and-migrations)), `game`, `prefix`, `base` (snapshot file), `mods` (ordered list), `disabled` (set). |
| `base-<id>.json` | Base snapshot (schema 2): path → size + mtime, plus a BLAKE3 once the file was hashed; `sider.ini`/`map_teams.txt`/kit `map.txt` text (and hash), exe SHA-256. Taken as-is at init without reading other file contents (58,601 files took 462 s when init hashed them all); hand-installed mods are frozen into it (Q8). A plan hashes the base files it replaces or removes, and apply saves those hashes into the same file (the id stays). `accept-drift` writes a new one. Size and mtime come from the directory entry (`read_dir` at init, `FindFirstFileW` for a single path on Windows, `lstat` on Linux), so init and plans read the same value and on Windows no file is opened (Defender scans each open). Schema 1 (every file hashed, no mtime, format 1) is turned into schema 2 when the workspace is opened. |
| `mods/<id>/` | Payload + `mod.toml` (`docs/mod-toml.md`). The id is the folder name. Immutable once imported. |
| `mods/<id>/index.json` | Payload index: path → BLAKE3 + size, written at import (Q20a). Plan, conflicts and the GUI read it and never rehash payloads; a mod without one gets it built once on first load. |
| `originals/<path>` | A base file, kept once just before a mod first replaces or hides it. Undo copies it back. |
| `history/NNNN.toml` | A generation: `status` (`in-progress`, `complete`, `rolled-back`), `note`, `base`, `mods` (the mods in effect), `files` (paths whose expected content differs from the base), `hidden` (base files its mods hide). Base + `files` − `hidden` = the full expected tree. |
| `hashes.json` | Hash cache: path → size, mtime, BLAKE3 of the known paths a plan hashed. Files are rehashed only when size or mtime change; rewritten only when it changed. Init does not write it. |
| `staging/` | Import scratch space. Deleted after a successful import. A folder import moves its payload files here instead of copying them. |
| `settings.dat.bak-<ms>`, `GRAPHICS000000.bak-<ms>` | A copy of each file a `settings set` changes, taken before it writes. |

## Commands

```sh
fl-modman detect [--all]                 # candidates: game folders (FL_2027.exe) and prefixes with SPGAME/Football Life;
                                         # --all searches every drive (Windows) or home and the mount points (Linux)
fl-modman init <game> [--prefix <pfx>]   # workspace + base snapshot
export FL_MODMAN=<workspace>             # or pass -w <workspace> to every command below
fl-modman import <archive|dir> [--type livecpk|lua|faces|kits|stadium|download|loose] [--team <id|name>[,<slot>]] [--root <path>]...
                 [--manifest <mod.toml>]  # e.g. catalog/<id>/mod.toml instead of a generated one
                 [--update <id>]          # the new version of <id>: takes its place, <id> is switched off
fl-modman list [--versions]              # position, on/off, id; --versions adds each mod's version
fl-modman enable <id> | disable <id> | move <id> <index> | remove <id>
fl-modman usage                          # disk usage per mod, totals, reclaimable, filesystem warning
fl-modman remove --disabled [--yes]      # every disabled, unapplied mod + staging/ leftovers
fl-modman apply [--yes]                  # without --yes: print the plan only
fl-modman history | rollback <N> [--yes]
fl-modman recover --finish | --rollback  # after an interrupted apply
fl-modman accept-drift | restore
fl-modman check [--full]                 # mod payloads and placed files by hash, the rest of the game by size + mtime
fl-modman settings get | settings set key=value ...
fl-modman doctor                         # Proton launch options (never edits Steam files)
fl-modman update [--yes]                 # this version and the latest release; --yes installs a newer one
fl-modman update --tag vX.Y.Z [--yes]    # that release, also an older one or a pre-release (rehearsal, going back)
```

**Update.** `releases/latest` of the GitHub API (`releases/tags/vX.Y.Z` for `update --tag`), through the system
`curl`: on Windows `%SystemRoot%\System32\curl.exe` when it exists, else `curl.exe` (Windows looks for a bare name
beside the exe first, where anyone may have put one). curl gets `-q -g -fsSL --max-redirs 5`: the user's `.curlrc`
is ignored, the URL is taken literally (no `[]{}` ranges), https only, also after redirects (five at most); connect
15 s, fails under 1 KiB/s for 30 s, plus an overall limit of 5 s for the GUI check at start, 30 s for "Check now"
and the CLI check, 60 s for the `.sha256`, 1800 s for the package. curl runs as a child looked at every 100 ms and
is killed when the download is cancelled; it writes to its standard output and never gets a file path, so a path
it cannot spell or a link planted at it cannot matter. Only URLs under
`https://api.github.com/repos/NoRoboto/fl-modman/` and `https://github.com/NoRoboto/fl-modman/releases/download/`
are fetched, plus the page `https://github.com/NoRoboto/fl-modman/releases/latest` when the API does not answer
(it allows 60 requests an hour per address): curl asks for its headers only (`-I --suppress-connect-headers`, no
redirect followed), must exit 0, and the `location` of the last header block must be
`…/releases/tag/vX.Y.Z`, so a proxy's own headers cannot name a version. The release is then offered for install
only when this platform's `.sha256` is there; otherwise the player is sent to the page. A download URL is built here as `<downloads>/<tag>/<asset name>` from the tag (it must be
`vX.Y.Z`) and the name this build expects; the release only has to list that name. GitHub's
`browser_download_url` is never given to curl: curl resolves `%2e%2e` like `..`, so such a URL could leave the
release folder.

`release::offer` decides for the GUI and the CLI alike, with three outcomes. *Up to date*: the tag is not
`vX.Y.Z`, or it is a draft or a pre-release, or it is not strictly newer than the running version (never a
downgrade). *Install*: newer, and the release lists this system's package and its `.sha256`. *By hand*: newer, but
there is no package for this system or it is not listed under the expected name; the GUI shows
`fl-modman X is available: <releases page>` on the banner and on the Updates card, the CLI prints it and exits 0.
`update --tag vX.Y.Z` (CLI only) takes that release whatever its age or state: it skips those tests and only
needs the package and its `.sha256`.

What the player reads never holds curl's or a parser's own words (they go to stderr), and says that nothing was
changed: by curl's exit code, 22 "GitHub refused the request (too many from this network?). Try again in an
hour.", 28 "The connection is too slow.", 23 "fl-modman couldn't save the download (is the disk full?). Free some
space and try again." (the same when fl-modman's own write of an unpacked exe finds the disk full), anything else
"Couldn't get the update from GitHub. … Check the connection and try again later."; no curl at all: "Download the
new version from <releases page> (this copy needs curl to update itself)."

`--yes` (or **Update now**) downloads the package to a new file `<name>.<pid>.flmm-update` next to the install
(`create_new`, never an existing file or link), has it written to the disk (`sync_all`: after a power cut a
renamed file must not be empty), deletes it when its SHA-256 differs (both hashes go to stderr), then swaps. A
cancel counts until the swap starts; the swap always runs to its end. The AppImage is made executable and renamed
over the old one, so it keeps its file name. On Windows:

1. Refused before any change while a `<exe>.flmm-new` younger than 5 minutes exists (another fl-modman may be
   swapping) or a `<exe>.flmm-old` of an earlier update cannot be deleted ("Another fl-modman is still running the
   old version. Close it and try again."). Deleting those first also means a `.flmm-old` beside a `.flmm-new` is
   always the same swap's.
2. `fl-modman.exe` and `fl-modman-gui.exe` are extracted to `<exe>.flmm-new`, then `sync_all`. A stale leftover
   is removed first and each file is made with `create_new`, strictly: one that exists by then is another
   fl-modman's (two updates that passed step 1 together), so this update stops and removes only the files it
   made itself.
3. Each old exe is renamed to `<exe>.flmm-old` (a running exe can be renamed, not overwritten) and the new one
   moved in. On a failure each old exe is renamed back over the new one in one step, so an exe is never missing in
   between; an old one somebody removed meanwhile cannot come back, and the new one stays.

The names end in `.flmm-old`, `.flmm-new` and `.flmm-update` so nothing of the player's is touched (a
`fl-modman.exe.old` backup stays). At each start of either program, and when **Restart now** could not start the
new GUI, the folder is tidied, safely beside another fl-modman that is updating:

- a `<exe>.flmm-new` younger than 5 minutes: a swap may be running, nothing is touched;
- else any `<exe>.flmm-new`: a swap stopped half-way (a crash, a power cut). Every `<exe>.flmm-old` is renamed back
  over its exe, so the CLI and the GUI are never of different versions, then the `.flmm-new` files are deleted;
  they are kept when an exe could not go back (it is the one running), so the next start tries again;
- else an exe that is missing gets its `<exe>.flmm-old` back, and an exe that is there has it deleted (Windows
  frees a running exe only once it exits);
- downloads (`fl-modman-*.flmm-update`) are deleted once older than 35 minutes: the package's time limit plus 5
  minutes, not 5 minutes, because Windows may date a file only when its writer closes it, so a slow download
  still running can look as old as its start.

A copy that cannot update itself says why (`Install::current`), in the GUI when **Update now** is pressed and in
the CLI also without `--yes`: a build from source (on Linux anything but the AppImage: `$APPIMAGE` counts only
when the running exe is inside `$APPDIR`, both set by the AppImage runtime and both absolute paths, an empty
`$APPDIR` holding every path; on Windows an exe in `target\release` or `target\debug`), a Windows exe that was
renamed, a Windows exe under the temporary folder ("opened straight from the zip?"; only when `TMP` or `TEMP` is
set: without them Windows names the user's profile as the temporary folder), and an AppImage whose file was moved
or renamed while it runs.

The GUI checks at start on a background thread (a failure is only printed to stderr and shown in Game settings >
Updates) and keeps two choices in `$XDG_CONFIG_HOME/fl-modman/` (`%APPDATA%\fl-modman\` on Windows):
`update-check` ("Check for new versions at start": `off` turns it off) and `update-declined` (the version answered
with **Later**). It asks "A new version is available" once per version, only when the player is in the middle of
nothing (no job, question, interrupted apply, drift screen, move mode, digit picker, folder browser or Add mod
screen; the list of games does take it, since a workspace this copy cannot open may be what needs the update),
takes no input for 0.7 s after a question came up by itself (this one, and the restart question after the job)
and starts on **Later**; the card offers the version however it was answered. The install is a job that B
cancels until the swap starts; a window close during it is refused and cancels the download instead. Then
**Restart now** starts the new GUI with no arguments (it reopens the last workspace and picks fullscreen by
itself; the environment is kept) and closes the old one. No workspace file is read or written.

**Release contract.** Once a version is installed its updater cannot be fixed, so every release keeps all of
these (`scripts/release.sh <version>` checks the ones a script can):

- versions only grow, and a published version is never re-tagged, re-created or re-uploaded (a copy may be
  half-way through downloading it, and its checksum is already out);
- the tag is `v` + the Cargo version, which is also the version in the asset names (`.github/workflows/windows.yml`
  fails a tag build when they differ); no pre-release is ever marked Latest;
- the four assets go up in one `gh release create`, so no copy ever sees a release without them:
  `fl-modman-X.Y.Z-x86_64.AppImage`, `fl-modman-X.Y.Z-windows-x86_64.zip` and a `<name>.sha256` for each, ASCII,
  holding `<hex>  <name>` as `sha256sum` writes it;
- the Windows zip holds `fl-modman.exe` and `fl-modman-gui.exe` at its top, compressed with Deflate only, and the
  two are self-contained forever: the updater takes nothing else out of the zip, so anything more a version needs
  is created by the exe at its first start;
- an old copy jumps straight to Latest, whatever it is: every release carries the assets under these names, and
  `workspace/migrate.rs` keeps every step from every format ever released;
- the repository and its owner keep serving `NoRoboto/fl-modman` (GitHub's redirect after a rename is not
  enough: a URL outside that path is refused);
- a release without the asset under this name is the "download it by hand" signal: older copies then show
  `fl-modman X is available: <releases page>` instead of updating. It is the only way out of this contract, to be
  used on purpose (a packaging change);
- the host has `curl` (Windows 10 and later ship it);
- the AppImage keeps its file name on disk after an update, whatever version it holds;
- the GUI starts with no arguments after an update, so it must keep opening the last workspace on its own.

**Publishing a release.** With the tree clean at tag `vX.Y.Z`, put the four files in `dist/`: the AppImage and
its `.sha256` from `scripts/build-appimage.sh`, the zip and its `.sha256` from the `windows` workflow run of the
tag (artifact `fl-modman-windows`). Then run `scripts/release.sh X.Y.Z` (needs git, cargo, sha256sum, unzip). It
checks that the tree is clean and HEAD is the tag, that the Cargo version is `X.Y.Z`, that the four files are
there under their exact names, that each `.sha256` is one ASCII line `<hex>  <name>` (no BOM, no CR) and
`sha256sum -c` accepts it, and that the zip has both exes at its top and is Deflate only. It publishes nothing:
it prints the one `gh release create vX.Y.Z --verify-tag … <the four files>` command to run.

**If a release is bad.** `gh release edit vX.Y.Z --prerelease` takes it out of Latest at once: `releases/latest`
falls back to the release before it, so no more copies are offered it (the ones that took it stay on it: an
update never downgrades). Then publish the next version with the fix; never re-upload. To rehearse a release
before it is Latest, publish it as a pre-release and run `fl-modman update --tag vX.Y.Z --yes` on a test install;
the same command with an older tag puts a copy back by hand.

**Import.** zip, 7z and rar in process only (rar with `rars`, RAR 1.5 to 7); no system extractor is ever run, since
none would be held to the limits. A password-protected rar or 7z (also with encrypted headers) is refused with "the
archive has a password: extract it with 7-Zip or WinRAR, then add the folder". Any other extension, or an archive
the in-process code cannot open (a 7z renamed to `.rar`), is refused with "could not open <file name>: extract it
with 7-Zip or WinRAR and add the folder". An archive that would unpack to more than 64 GiB or 200,000 entries is
refused (declared sizes first, then the bytes actually written). Root detection
descends single wrapper folders, ignores readme/image files, and stops at the first level that looks like one of the
kinds (Q7; faces, kits and the one-slot stadium rule are described below), case-insensitively, the most confident kind winning: `download/*.cpk` names present in the base →
download; `.lua` files → lua module (every top-level `.lua` becomes a `lua.module`); a `stadium*` entry, or livecpk
folders next to a Stadium Server `AddOn/` → stadium (needs `--team`, an id or a team name from the base rows' `# Name`
comments or the team table; the slot defaults to the most frequent `bg/stNNN/`
folder in the mod, e.g. `model/bg/st009/`, then to the team's base `map_teams` row; import prints the row); a livecpk top folder (`targets/fl27.toml` `livecpk_dirs`) → livecpk; a `.dll`/`.asi` or a file named like a
game-root file → loose. Otherwise it searches up to four levels below the folder where the single wrapper folders end (with `--type`, four levels below the archive top, so the wrapper folder stays the root); a candidate holding only documentation or media is dropped while another one exists; one candidate root is used (the output names it) only when everything beside it on the way down is documentation, media or the mod's own install scripts (`.txt .md .pdf .doc .docx .rtf .html .htm .url`, `.png .jpg .jpeg .gif .bmp .webp`, `.bat .cmd .ps1 .sh`, or folders of only those, or a video file `.mp4 .mkv .avi .mov .webm` lying there; fl-modman does what the scripts do), else import refuses, naming the candidate and the entries it would leave out and pointing to `--root` (repeatable) and `--manifest`; the parts of one Sider layout import together (next paragraph); other sets of several candidates fail with the candidates for `--root`, and none fails with the entries it saw (the first 8) and a pointer to `--type` and `catalog/EXCLUDED.md`; `--type` without `--root` then takes the folder the wrapper folders lead to. `--root` given more than once imports
roots that do not overlap as one mod (e.g. `eFutsal/livecpk/efutsal` + `eFutsal/modules`): each root is laid out by its
own kind and the `mod.toml` holds the union of their `put`, `cpk_root`, `lua_module`, `map_teams` and `kit_map`, the shape of the
catalog's multi-part mods (`catalog/referee-kit-server-2526/mod.toml`); two roots putting the same path are refused. `--team` on anything but a generated
stadium or kits manifest is an error. `--manifest` copies the given `mod.toml` instead of generating one; it must load against
the payload as staged (every `put.from` matches a file; a folder of loose files is staged under `game/`), and when a `from` matches nothing the error lists the staged top folders. The mod is built in `staging/` and moved to `mods/` only once its
`mod.toml` loads; it is enabled at the bottom of the list. An imported folder is moved, not copied: its payload files are renamed into
`staging/` (copying and deleting only when the source is on another filesystem), a failed package validation or import puts every moved file back in the source, and after success the emptied source folders are removed. Documentation, readme files and roots that were not selected stay where they were. Archives keep their payload moving out of `staging/archive/` into the package.

**Sider layout.** Without `--root` or `--type`, candidates that are the parts of one Sider layout import together as one
mod. The layout is one folder holding `modules/` (a Lua candidate), `livecpk/<name>/` folders (livecpk candidates) and
`content/`, in any letter case, with at least two parts and at least one of `modules/` or `content/`; everything else in
that folder and beside its wrapper folders must be documentation, media or a tutorial video. `content/` is installed whole
to `SiderAddons/content/`, its top-level text and pictures included. It is not a layout, and import asks as before, when:
a part is of another kind (a `.dll` in `modules/`, a `stadium*` name anywhere in `content/`), a livecpk folder is named like a layout
folder, a layout folder appears in two spellings, a layout folder is a link, or only livecpk folders are there (they may
be variants). If the layout does not build or load, import does what it did before the rule: it takes the single
candidate, or asks with the candidate list. The output names the roots and says the install was guessed.

**Team of a stadium.** Without `--team`, the refusal ends with up to three teams the stadium's folder name points at
("its name points at: Liverpool (103, Anfield)"). First come the teams whose whole name is in the folder name, every
word of it ("Pisa_Romeo_Anconetani" gives Pisa, 4241; "Manchester_Arena" does not give Manchester City): named teams
of the base `map_teams.txt`, then teams of the bundled table. After them come the named teams of the base whose name
or current stadium shares a word with the folder name, most shared words first; there, words of fewer than three
letters, digits and words every stadium has ("stadium", "arena", "park") do not count. It is a suggestion: the team is
never chosen without the player. `--team <name>` takes a name from the base rows (the first row of that name), then
one from the table; a name two teams of the table share is refused with both ids. The slot comes from the mod's
`bg/stNNN` folders, then from the team's base row, then from `--team <team>,<slot>`; with none of them import stops
with `NeedsSlot` and the GUI asks for the slot. A folder name with `,` or `#` is refused: it would break the row.

**The team table.** `crates/fl-core/targets/fl27-teams.tsv` has one team per line, tab-separated: id, league, name
(861 teams, national teams under "National Teams"). It was derived on 2026-12-22 from a community kitserver team map
(`<id>, "<league>\<name>"` lines) for a patch on the same base game; 79 ids were checked against the game's
`map_teams.txt` and a second mod and all agreed, the others are unchecked. To refresh it, take such a map for FL27,
keep the first line of each id, and write the three fields. The table does not know stadium names ("Fratton Park"
points at no team).

**Load order from the readme.** A guessed import that registers two or more Lua modules reads `.txt` and `.md` files
for `lua.module = "name"` lines: the files beside the path from the top down to each root, then those inside the
roots (32 files, 256 KB each at most, a file named `read*` first in its folder). Folders that are not picked, such as
another variant, are not read. The modules those lines name trade places among themselves into the order written;
every other module stays where it was, so a readme that names one module changes nothing. The lines add no module and
remove none.

**Faces.** A root holding only folders named by a player id (2 to 7 digits), one of them with a `#Win/` folder, is
`Faces`: its folders go to `@livecpk/Faces/Asset/model/character/face/real/` and the mod adds
`cpk.root = ".\livecpk\Faces"`, the layout the catalog's face mods use.

**Kits.** A folder with `order.ini` or `gk_order.ini`, at least one folder, no other file than notes and no livecpk content is a team's kits. It goes to
`@kits/<folder>/` (`SiderAddons/content/kits/`), with the folder name in plain ASCII (other characters become `_`): the
game's `common\kits.lua` reads the map with the system code page; a name that had such characters becomes `team <id>`, so
two teams never share a folder. The mod adds the kit map row `<teamId>, "<folder>"`.
The team id is the one most texture names carry (`u0197p1.ftex` is team 197), else `--team <id|name>` (a name of the
bundled team table); the GUI asks with the team picker. The league folder
around the teams is dropped. A pack's own `map.txt` and `config.txt` beside the team folders are left out: the row is
written by fl-modman. As with stadiums, the last kit mod of a team replaces every other row of that team.
A mod may still put the kit map file itself, as packs imported by older versions do (a Sider layout with
`content/kits/map.txt` imports whole, as before): while such a mod is enabled the map is that mod's file, and a mod
with `kit_map` rows is refused with "<mod> installs its own kit map: switch it off to install kits".
A kit map the player made after `init`, in a game that had none, is not fl-modman's until a mod with `kit_map` rows is
in the list: without one it is never planned, checked or deleted. A folder named like a file of the kit folder
(`map.txt`) is installed as `team <id>`, and no put may go below a managed document's path.

**Faces or kits in several folders** (a facepack with a folder per player, a league of team folders) import as one
mod with no question, each folder a root (also with `--type faces` or `--type kits`). Notes and pictures beside
those folders are left out; any other content beside them refuses the import and names it, as for a single root.

**A stadium without `AddOn/`.** Livecpk content with the models of exactly one stadium slot
(`Asset/model/bg/stNNN/`) and no player models (`Asset/model/character/`) is a Stadium Server stadium and asks for
its team; with several slots, or inside the `livecpk/` folder of a Sider layout, it stays a livecpk. `--type livecpk` installs it as a livecpk.

**Archives in archives.** When the extracted archive holds only archives (zip, 7z, rar), notes, pictures and macOS metadata (`__MACOSX/`, `._*`), each inner
archive is extracted into a folder of its name beside it and removed, one level down, at most 500. The inner archives
share the limits of the outer one (64 GiB, 200,000 entries: every archive is charged the entries and bytes it writes, folders and overwritten entries included) and get the same
check for links. An archive that also holds mod files keeps its inner archives as files.

**Choices and variants.** When import asks, it also works out what the player can pick: each candidate root, or the
folder of a whole Sider layout (`EN/` holding `livecpk/<name>/` + `modules/`), which `--root EN` then imports with all
its parts (a given `--root` folder that is no mod root itself is searched like an archive). A choice is a variant when at
least half of the game files it replaces are replaced by another choice too, compared by the place in the game
without letter case; for a livecpk folder that is the path inside it (its own name does not count, nor a readme or
picture in it), also when loose files bring the folder. Names play no
part: `Black/` and `Purple/` holding the same paths are variants, `Red/` and `Blue/` holding different ones are a pack.
The choice on the other side of a variant is one too, and each stadium has a folder of its own. The message lists the variants after "these replace the same files, so pick one". Limit: variants are not
grouped, so two separate sets of variants are listed together.

**A file fl-modman does not know.** When neither the catalog nor a given `mod.toml` says how a mod installs, import
installs it by its detected type and says the install was guessed: `Imported::notice` returns the lines the CLI
prints as `note:` and the GUI shows in the preview. It labels each program file (`.dll`, `.exe`, `.asi`) and each
compiled Lua file (first bytes `1B 4C`, whatever its name) in the package, at most eight, since those are often
built for one game version and can fail on another. The labels are hints, not a guarantee: plain Lua can load code
from any file. Each front end then says how to step back in its own words: the CLI prints the `disable` and `apply`
commands when the mod is on, the GUI names the switch and the button. File names are printed without control
characters or direction overrides. A known archive or a given manifest gets no note; an archive the catalog knows
still gets one when `--root` or `--type` overrides its recipe, because the install is then a guess. The note is not
saved: it shows only at import.

**Mod versions.** Version 1 and version 2 of a mod are two mods to the engine: each import is its own immutable
`mods/<id>/` with its own `mod.toml`, so a generation made with version 1 keeps rolling back to it. Three things
sit on top of that; `state.toml`, `mod.toml` and `history/` are unchanged.

- *The catalog knows releases.* `catalog/<id>/releases.toml` (fields: `catalog/README.md`, "Releases") lists each
  published archive of a mod: version, file name, SHA-256, the `--root` value(s) and `--type` its import needs,
  and which manifest file of the folder fits it. Releases with one layout share a manifest; a release that
  installs more, or elsewhere, names its own (`mod-<version>.toml`). `crates/fl-core/build.rs` embeds the `.toml`
  files of every folder that has a `releases.toml` (`include_str!`, no dependency), and `Catalog::builtin` parses
  them; `Catalog::load(<dir>)` reads the same shape from disk (`FL_MODMAN_CATALOG=<dir>` makes the CLI use it, and
  the CLI says so on stderr). Both list the folders with `catalog/files.rs`: a symbolic link anywhere it looks, or a
  folder it cannot read, is an error, so the build fails instead of embedding a file from outside the catalog or
  an empty catalog. Loading checks every entry: 64 lowercase hex digits, a hash listed once in the whole catalog,
  an existing manifest that parses, a known type with a single root, normalized roots, one `name` per catalog mod
  and no name shared by two, and no control character in a version, name or archive name (they are printed). A bad
  entry is an error of the import that needed the catalog, never a panic. The import takes a loader
  (`Options::catalog`) and calls it at most once, only when the catalog can change the outcome: an archive with
  none of `--manifest`, `--root`, `--type`, or an import that looks like another version of an installed mod
  (below). `list` prints versions only with `--versions`: its plain lines are what earlier releases printed.
- *Recognition.* `import <archive>` with none of `--manifest`, `--root`, `--type` hashes the archive (SHA-256, the
  hash `sha256sum` prints) and looks it up. A known archive is imported with the release's roots, type and
  manifest, the manifest's `version` set to the release's, and the CLI prints `This is <name> <version>:
  fl-modman knows this file.` first. With any of the three flags the catalog is not consulted and nothing is hashed; an unknown
  archive, and a folder, import as before. `FL_MODMAN_TIMING=1` prints the hash time (`recognise`).
- *Update.* `import <archive> --update <id>` imports the archive as a new mod, inserts it at the position of
  `<id>`, gives it the on/off state `<id>` had, and switches `<id>` off. Nothing of `<id>` is touched: its payload
  stays for rollback until `remove --disabled` (which deletes a mod once it is off and the last complete generation
  does not use it). The import-time conflict check runs on the list as it will be, so the two versions never
  count as overlapping. If the archive's name gives an id that is taken (the author kept the file name), the new
  mod is `<id>-2`, `-3`, …; without `--update` a taken id is still refused. `--update` works for any archive or
  folder, recognised or not, and with `--type`, `--root` or `--manifest`. It is refused when the archive is a
  release of one catalog mod and `<id>` is another (`<id> is <name>, and this file is …`). An older release may
  replace a newer one; the CLI says `replaces 2.0 with 1.0`, then that the game is unchanged until `apply`.
- *No silent duplicate.* Three refusals, each a typed error (`Error::AlreadyInstalled`, `OtherVersion`,
  `MaybeNewer`) whose text names no command; `fl-cli` adds the command to run, built from the command line it was
  given, with every argument that is not plain letters, digits, `-` or `_` in single quotes (a file name cannot
  run as shell when pasted; on Windows the quoting is PowerShell's). The GUI shows the text on its banner.
  - A recognised archive whose version is in the list and on: `Focus 1.0 is already installed (focus-v1). Nothing
    to do.` (exit 0). The same when that version is switched off and no other is on: it says to switch it on.
  - A recognised archive while another version of that catalog mod is on:
    `You have Focus 1.0 (focus-v1). This file is Focus 2.0.`, then `To replace it with Focus 2.0, run:` and the
    `--update` command on its own line. Switch the old one off first to keep both in the list.
  - An archive or folder that is not recognised, when an enabled mod has its manifest `name`, or shares at least
    half of the files of the larger of the two, and that mod's `name` is a catalog mod's: `This may be a newer
    Focus that fl-modman does not know yet: …`, the `--update` command, and what to do if it is a different mod
    (switch the other off, import, switch it on again). This check also runs with `--root`, `--type` or
    `--manifest`, which an unknown version usually needs.

  "Same catalog mod" means the installed `mod.toml` has the `name` of that catalog mod's manifests (so a mod
  imported earlier with `--manifest catalog/<id>/mod.toml` counts too; a mod imported by detection has a generated
  name and does not).

Why this shape: `mod.toml` refuses unknown keys and is copied into workspaces, so release data (hashes, roots,
type) cannot live in it without a format change; a file beside it can. Rejected: one catalog folder per version
(the previous `cloth-fx-1-1-rc`): it repeats `SOURCE.md` and the manifest for every build of a mod that changes
weekly, and nothing ties the folders together, so "this archive is a newer version of that installed mod" cannot
be said. Also rejected: recording the catalog id of a mod in `state.toml` or a new file in `mods/<id>/` (a format
change for something the manifest `name` already tells).

**Hide.** A mod that asks the user to remove a stock file ("remove dt18_all.cpk in Data Folder") says so in its
`mod.toml`: `hide = ["@data/dt18_all.cpk"]` (any `@root/path`). A managed document or user file, a folder, a path
with `..` or not under a root, a file the mod also puts and the target's `exe` and `version_file` (`FL_2027.exe`,
`version.ini`, in any case: fl-modman reads them to tell the game version) are refused. A path the base snapshot does not have (the
user deleted the file by hand before `init`) is a no-op while the game lacks it too: import prints `- hide <path>:
already absent` and the plan `? hide <path>: already absent`, nothing is kept and disabling the mod restores nothing.
If the game has that file, import and apply refuse the hide, as no original could be kept. Apply keeps the file in `originals/` (hashed
first, like a replaced file) and removes it; disabling the mod, rolling back to a generation without it and disable
all put it back byte for byte. A hide is an overlap like a put: a put and a hide of one path conflict and the lower
mod wins (the file is placed, or hidden), reported like any conflict; two mods hiding one file agree. The plan lists
`- hide <path>  <mod>` (the GUI confirm text shows it as a warning) and import prints `- hide <path>`. Every path a
mod hides is a drift path: a hidden file that is back is drift, and a stock file already missing when the hide is first
applied (the user followed the readme by hand) is drift before anything is written; `accept-drift` takes it out of
the base, the hide is then a no-op and disabling the mod restores nothing. `check` expects a hidden path absent.

**Apply.** Refuses while an `in-progress` generation exists (every command does), while the game runs (a process
whose name or argv[0] file name is `FL_2027.exe`), and on drift. Then: check every source exists with the size the
plan expects (a stat, not a hash; a full rehash is `check`), write
`history/NNNN.toml` as `in-progress`, apply deletes → puts → documents file by file, mark `complete`. Every write is
temp file (`<path>.flmm-tmp`) + rename, never in place (the LAB instance shares files with the stable install); a
rename that fails (a folder in the way) removes its temp file. `recover` (both ways) first removes the temp files of
the interrupted generation's paths and the last complete one's, and after it the empty folders above the files the
interrupted generation actually wrote (on disk at recover time, or as a temp file) that hold no base file. An empty
folder that was already in the game and that the apply never wrote to stays. On Unix, a file a mod puts is a
symlink to its payload file in `mods/<id>/` (with an absolute target, made with a temp symlink and rename), so the
bytes are never copied regardless of filesystem. Runtime-rewritten files stay copies: `.lua` and any path matching
a target's `drift_ignore` globs (the module `.ini` files); other static `.ini` data such as `desktop.ini` is
linked like any asset. When one mod maps two or more linkable payload files one-to-one into
a destination folder wholly owned by that mod (every file below it comes from this mod or is a base file this mod
overwrites and keeps in `originals/` first; no doc, hide, other mod content or extra path), the folder itself is
one directory symlink to its payload folder instead. An existing per-file tree is collapsed into that directory
link on apply; the plan reports it as `+ link  <path>  <N> files  <size>  <mod>` and counts it as one `link`
rather than its files. If a later apply deletes, replaces or adds a file below a managed directory link, `realize`
removes the whole link, skips deleting its files one by one, and recreates only the files still desired there;
deleting or replacing a single-file link acts on the link itself. Operations therefore never delete or write
through to the payload. A base file restored from `originals/` is copied (or hardlinked for `hardlink_ext`) rather than
symlinked, so the kept original is never the live game file. On Windows, `hardlink_ext` files (`.cpk .acb .awb .ftex .dll` for FL27) are hardlinked when on one
filesystem; everything else is copied; no symlinks. Folders emptied by a delete are removed.

**Drift.** Only the paths that matter to the operation are checked, as Mod Organizer 2 and Vortex track only what
they deploy: every path the last complete generation placed (its `files`, the documents included when they differ from
the base), every path the plan would write, replace or remove, and the exe (its hash guards exe-bound mods). A game
path apply symlinked is statted and hashed through the link, so its payload content is what drift compares. A base file
no mod placed and the plan leaves alone (a cache, log or add-on file the game rewrites while it runs) is not drift and
is not put back: apply, rollback, restore and recover leave it as it is, so a match never blocks apply nor costs the
history. `check` lists it as information. A base file without a hash matches while its size and mtime equal the snapshot's
(not read; mtimes at 100 ns, and an mtime exactly one hour off counts as equal: FAT keeps local time, so
Windows reports it an hour off across a DST change); a change to either is drift, as there is no content to compare. A file with a known hash is compared by
hash through `hashes.json` (a new mtime over the same content is not drift). A base file the plan replaces or removes
is hashed before apply writes anything, so `originals/` keeps content with a known hash, and one changed since the base
(a game update) is drift before anything is written. Recover also puts back the files an interrupted generation
recorded. Plans stat only the paths fl-modman knows (base, last generation, every mod's puts, the documents),
never walking folders: files added by hand outside them are not seen (and never deleted). `FL_MODMAN_TIMING=1`
prints the time of each phase to stderr. `drift_ignore` globs (Sider module `.ini` files rewritten at runtime) are never drift and keep their
runtime content while the wanted content does not change. `accept-drift` takes the drifted files as the new base
(their stale `originals/` are dropped; a hidden file that is back is taken as the new base file, and the next apply hides it again) and records an `accept-drift` generation; the next apply re-applies the mods. A
new exe hash disables exe-guarded mods with a warning. `restore` re-applies the last complete generation; it fails
for changed base files that were never kept (use `accept-drift`).

**Check.** `check` verifies the whole game: it rehashes every mod payload against its `index.json` and every file the
last complete generation placed (ignoring `hashes.json`), and compares every other expected game file as drift does (size + mtime; hashed
through the cache when those moved and a hash is known). `check --full` hashes every expected game file, so it also
catches a same-size, same-mtime edit of a file with a known hash, and records in the base the hashes it lacked (its
only write; the base id stays). A hidden file is expected absent: present, it is a mismatch. Both exit non-zero only when a file the last generation
placed is missing or different, a hidden file is present, or the exe changed; a base file no mod placed that is missing or changed is listed as information ("changed
by the game or by hand, not managed by fl-modman") and exits 0, as apply does not block on it; `drift_ignore` files are
skipped.

**Undo.** `rollback N` re-applies generation N's mods through apply (with the drift check on every path it writes or
removes) and makes them the list, the other mods disabled. Generations made before an `accept-drift` cannot be rolled back to.

**Settings.** `{prefix}/drive_c/users/*/Documents/SPGAME/Football Life/settings.dat` (`crates/fl-core/src/codec/settings_dat.rs`):
`resolution=WxH fullscreen fps_game=30|60 fps_replay vsync=off|on1|on2 hdr sound_buffer xinput p2p udp_port auto_udp
voice_chat` (flags are `on|off`). Magic `WECF` is checked; every other byte is kept. The in-game rendering options are
`2027/save/GRAPHICS000000` next to it (`crates/fl-core/src/codec/graphics.rs`, 19 bytes, checked): `preset=low|medium|high|custom
render_scale=50..100 texture_filtering ambient_occlusion surroundings grass spectators=low|medium|high
shadows lens effects goal_nets=low|high depth_of_field motion_blur bloom postprocessing cloth=on|off`. Like the game, a preset writes
its whole row and any other field sets `custom`; bytes 0–2 are never written. `get` prints settings.dat keys, then
these (or says the file is missing: the game writes it once its rendering menu was opened); `set` takes keys of both,
checks every pair before writing either file, and refuses render keys while the file is missing. A missing
`settings.dat` (the game writes it the first time its Settings.exe runs, or once a match was started) is not an
error: `get` says so and prints the rendering options, `set` still writes render keys and refuses only
`settings.dat` keys, and the GUI's Game settings explains it in place of the fields.

**Usage.** `Workspace::usage` (`workspace/usage.rs`) walks the workspace with `symlink_metadata` only: no hashing,
symlinked workspace folders never followed. Per mod: files and bytes under `mods/<id>/`, and **shared** bytes: a
payload file whose file at its tree path in the game is that payload's file, i.e. a Unix symlink (or a file below a
directory symlink) whose target resolves to the same (device, inode), or a Windows hardlink with the same
(device, inode). Only applied mods are checked (one extra `lstat` per put, plus one `stat` for a symlink). `nlink > 1` was not used: it would also count
links fl-modman did not make, and a payload another mod overrides. `only_here = bytes - shared` is therefore what
the workspace adds on top of the game: copied files (`.lua`, and any `drift_ignore` path such as runtime-written
module `.ini` settings; on Windows also every file outside `hardlink_ext`), payload files a
lower mod overrides (not placed at all), and every unapplied mod. Totals for `mods/`, `originals/`, `history/`,
`staging/` and the whole folder; **orphans** are real folders under `mods/` that are not in the list. A symlinked or
missing mod folder, a mod whose `mod.toml` does not load (shared = 0) and a missing game folder (`same_fs` assumed)
become `notes`, not errors. **Reclaimable** = mods that are disabled and not in the last complete generation (the
`remove` rule, `Workspace::removable`), orphans and `staging/`. `same_fs` compares the `st_dev` of the workspace and
the game. On Windows different filesystems (btrfs subvolumes count as different) make hardlinks fall back to copies,
so every applied byte is stored twice and `usage` warns; on Unix symlinks work across filesystems and the warning
is not shown. Usage works during an interrupted apply (the CLI allows it before the pending check).

**Remove.** Mod ids must be one plain path component. `remove <id>` and `remove --disabled`
(`Workspace::remove_disabled`) are refused while the game runs or an apply is interrupted. `--disabled` without
`--yes` prints the list (mods, orphans, staging); with `--yes` it deletes exactly the ids it printed: each is checked
again and kept with a reason if it no longer qualifies, a failure keeps that item and the rest go on, and the
command exits non-zero if anything was kept. A symlink (`mods/<id>`, `staging`) loses only the link. `staging/` is
not wiped, and an orphan folder is neither listed nor deleted (a note says so), while anything in it changed in
the last 10 minutes (`QUIET`: an import may be running).

## Formats and migrations

`format` in `state.toml` is one number for every file fl-modman writes in the workspace (`state.toml`, `base-*.json`,
`history/`, `mods/<id>/mod.toml` and `index.json`, `hashes.json`). A new version never breaks a workspace made by a
published one.

| Format | Written by | Differences |
|---|---|---|
| 1 | v0.3.0 | Base snapshot schema 1: every file hashed, no mtime. `init` writes `hashes.json`. |
| 2 | v0.4.x to v0.5.x | Base snapshot schema 2: size and mtime, a hash once a plan touched the file. Optional `hidden` in history, `hide` in `mod.toml`; `index.json` entries must have a hash. |
| 3 | v0.6.0 | The kit map (`SiderAddons/content/kits/map.txt`) is a managed document: base snapshots hold its text, `mod.toml` may have `kit_map`. The step from 2 reads the map from the game and keeps its text and hash in each base snapshot that saw the file as it is now (same hash, or same size and mtime when it was never hashed). The step refuses to run while the game folder is not reachable. A map that changed since stays a plain file and importing kits is refused until `accept-drift` takes the map as it is now. A base snapshot that does not read is skipped. |

v0.3.0 and v0.4.x did not write `format`: a `state.toml` without it gets the schema of its base snapshot (1 or 2).

- Opening a workspace (`Workspace::open`: every command and the GUI) runs `workspace/migrate.rs`: the ordered steps
  from the workspace's format to the current one, then writes `format`. Code outside `migrate` reads only the current
  format.
- Before the first write the control files above (never mod payloads or `originals/`) are copied to
  `<workspace>/backup-format<N>/` (`-2`, `-3`, … if one exists; a backup is never overwritten), so a migration can
  be undone by hand. If a step fails, the control files are put back from it and the error says so. Steps are
  idempotent: a crash before `format` is written runs them again.
- Format 1 → 2 only renumbers each base snapshot to schema 2: the full hashes of a schema-1 base stay as known
  hashes, nothing is rehashed.
- A workspace whose `format` is newer than the app is refused before anything is written: "this workspace was
  written by a newer fl-modman (format N); update fl-modman". The GUI shows the same error.
- A workspace that is already open is not saved over a newer one either (`Workspace::save`): when the `format`
  in the `state.toml` on disk is above this build's (after an update, the new fl-modman migrated it while the old
  one was still open), saving fails with "This workspace was updated by a newer fl-modman. Restart fl-modman." A
  missing or unreadable `state.toml` does not block saving.

Rules for a change to any of these files:

- Additive where possible: a new field is optional with a default. Never rename, remove or repurpose a field.
- Any other change bumps `FORMAT` in `workspace/migrate.rs` and adds a step there, plus a frozen fixture in
  `crates/fl-core/tests/data/workspace-<version>/` made by the released binary (see its README) and opened by
  `tests/migrate.rs`.

## Code

Hexagonal, in `crates/fl-core/src` (grilling Q20b). The CLI (`fl-cli`) and the GUI (`fl-gui`) are thin adapters over
it. The public API stays flat (`fl_core::{build, plan, manifest, import, settings, ...}` re-export the layers).

| Layer | Files | Contents |
|---|---|---|
| `catalog.rs`, `build.rs` | | The catalog's releases: `releases.toml` parsing and checks, lookup by SHA-256, the copy embedded at build time. |
| `domain/` | `paths target base build plan manifest hash release` | Pure model: no filesystem, no processes. `targets/fl27.toml`, tree manifests and the base snapshot type, `mod.toml` → `Package` (`Package::new` validates), build (desired tree, documents, conflicts), plan; the release JSON, version order and package per platform. |
| `kinds/` | `livecpk lua face kits stadium download loose` | One `ModKind` per mod type: `detect` (confidence that an extracted root is this kind), `contribute` (payload layout, puts, `cpk_root`/`lua_module`/`map_teams`/`kit_map`), `describe` (label, `--type` value). `KINDS` is a static registry; no runtime loading. |
| `codec/` | `sider_ini map_teams settings_dat graphics` | Byte-exact codecs (`render(parse(x)) == x`; binary files write only documented bytes). |
| `ports.rs` | | `Host`: the game-running check and archive extraction, the two things a Windows build would replace. |
| `adapters/` | `linux fs detect update` | The Linux `Host` (`/proc`, in-process zip/7z/rar), the filesystem edge (atomic writes, hardlink-or-copy, Unix symlinks, moves, walk, hashing: plain functions, `std::fs` is already portable), game discovery, the update download (`curl`) and file swap. |
| `workspace/` | `mod migrate apply scan index import settings usage` | State, history and generations; format migrations; apply/recover/restore/rollback/accept-drift with the drift check; cached scans and the base snapshot; `index.json` and package loading; import; `settings.dat` + `GRAPHICS000000` files; disk usage. |

**Add a mod kind:** write `kinds/<kind>.rs` with a unit struct implementing `ModKind` (`detect` returns 0 or a
confidence: download 50, lua 40, stadium 30, faces 25, kits 25, livecpk 20, loose 10; `contribute` usually calls `folder`), add
`<kind>::<Kind>` to the `registry!` list in `kinds/mod.rs`, and add an import test. Build, plan and apply need no change.

```sh
cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check
```

Tests run on synthetic trees copied into the cargo tmpdir (never a real game): codec round trips, fixture plans,
conflicts, T5/T7 property tests (seeded xorshift), import of each type (wrappers, ambiguity, zip, 7z, a Stadium Server folder, `--team` misuse, `--manifest`), mod versions (recognition by hash, explicit flags, two layouts of one mod, `--update`, rollback to the old version; synthetic archives and catalog), apply →
disable all → rollback byte-identical round trip, crash recovery, drift refuse/restore/accept, a base file no mod touches changing without blocking apply or rollback, symlink vs copy (and Windows hardlink vs copy), folder import moves and rollback, the
running-game check, a synthetic 612-byte `settings.dat` and 19-byte `GRAPHICS000000` (the spec's preset rows byte for byte), discovery on a synthetic home, the payload index (plan unchanged by a same-size payload edit that `check` reports,
lazy index migration), the lazy base (init reads no file contents, touched base files hashed and kept, size/mtime
drift, `check` vs `check --full`), workspaces frozen from the v0.3.0 and v0.4.1 binaries migrated and then applying,
rolling back and disabling all byte for byte (a failed migration changes nothing; a newer format is refused, also when saving), the
updater offline (the offer's three outcomes, URLs built locally, each curl exit code's message, the cancel of a
running child, each refusal of a copy that cannot update itself, the Windows swap and its way back, each state the
start-up tidy can find), and one CLI end-to-end run. `cargo test --release -p fl-core --test bench -- --ignored --nocapture` times plan on a synthetic 16,000-file /
1 GiB mod (`FL_BENCH_FILES`, `FL_BENCH_KIB`) and init on a 20,000-file game (`FL_BENCH_GAME_FILES`; 60 ms on Linux).

## Removed earlier (grilling Q13)

before/after constraints, capabilities, params/`when`, seeds, `[opaque]`, `[[delete]]`, refusal kinds, multiple
targets/instances/loadouts, `manifest check`. `hide` (2026-12) brings back only the part of `[[delete]]` real mods
need: removing a stock file of the base, kept for undo; a mod still cannot delete folders, other mods' files or
document lines. Slice 2 also dropped the slice-1 `scan`/`plan --json` commands
(`apply` without `--yes` prints the plan) and `loadout.toml`.

## Known issues (found on device 2026-11-02)
- `import --manifest` still demands `--type` when detection is unsure; it should take the kind from the manifest.
- `import --root <wrapper> --manifest catalog/boot-root-october-2026/mod.toml` fails with `from "boot-root/" matches no file`; the payload layout under `--root` and the catalog manifests disagree. `catalog/boot-root-october-2026/SOURCE.md` also omits the archive wrapper folder `boot-root october. 2026/`.
- Failed imports leave the extracted archive in `staging/`; they should clean up (it saved the user once, but it is accidental).

## Where the space goes

What the Storage tab and `fl-modman usage` count, and why.

- **Mods you switch off keep their files** in the workspace until you remove them. Switching a mod
  off and applying takes it out of the game, not off the disk.
- **Mod payloads are linked, not copied.** On Linux, apply symlinks every placed file to its payload
  in `mods/<id>/`, so the game reads the workspace copy directly even across filesystems. A new
  folder holding two or more linkable files of one mod is linked as a single directory symlink; if
  a later change touches a file below it, apply removes the whole link and recreates only the
  desired files there. Files the game or a Sider module rewrites at runtime stay copies so a write
  never reaches the immutable payload: `.lua`, and `drift_ignore` paths such as
  `SiderAddons/modules/*.ini` and `SiderAddons/modules/*/*.ini` in
  [`targets/fl27.toml`](../crates/fl-core/targets/fl27.toml). Static `.ini` data is linked.
  Editing or deleting a file inside a directory symlink directly in the game folder reaches the
  payload, as with any symlink. On Windows, symlinks are not used;
  apply hardlinks the `hardlink_ext` assets (`.cpk`, `.acb`, `.awb`, `.ftex`, `.dll`) when the
  workspace and game are on the same drive and copies everything else. On different drives Windows
  copies every applied file and the Storage tab warns. Keep a Windows workspace next to the game
  (the default) to avoid that.
- **Imported folders are moved.** Adding a folder moves its payload into
  `mods/<id>/` instead of keeping a second copy in Downloads; files fl-modman does not install
  (readme files, pictures, unselected variants) and the source folder holding them stay. A failed
  import moves the payload back.
- **"Only here" is what the workspace adds on top of the game.** It is the sum of three things: the
  copied files above, files a mod lower in the list overrides (they are never placed, so they are
  not shared), and every mod that is switched off. For example, an 8.7 GiB graphics pack with
  5.8 GiB shared and 2.9 GiB only here can mean another pack overrides hundreds of its files. A mod
  that another mod overrides almost completely is a good candidate to switch off and free.
- **Your downloaded archives are never deleted.** After an import you can delete the zip or rar
  yourself; fl-modman keeps its own copy. For an extracted folder, the payload has moved into the
  workspace; docs and unselected files stay behind.
