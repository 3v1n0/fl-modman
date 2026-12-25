<div align="center">

# fl-modman

**Mods for SP Football Life 2027 on Linux and Windows, without the mess.** You keep one list of mods.
fl-modman works out what to place or copy and which `sider.ini` lines to add, shows you the plan,
applies it, and can undo any apply. Made to be driven with a gamepad, from Steam Gaming Mode.

[![Linux](media/badges/linux.svg)](#install)
[![Windows](media/badges/windows.svg)](#install)
[![Proton](media/badges/proton.svg)](#install)
[![FL27 only](media/badges/fl27.svg)](#tested-on)
[![Rust](media/badges/rust.svg)](Cargo.toml)
[![MIT](media/badges/mit.svg)](LICENSE)
[![Release](media/badges/release.svg)](https://github.com/NoRoboto/fl-modman/releases/latest)

[Tested on](#tested-on) ·
[My mods](#one-list-the-lower-mod-wins) ·
[Add a mod](#add-a-mod) ·
[History](#every-apply-can-be-undone) ·
[Game settings](#game-settings) ·
[Storage](#storage) ·
[Install](#install) ·
[Controls](#controls) ·
[CLI](#cli) ·
[FAQ](#faq) ·
[For AI agents](#for-ai-agents) ·
[Safety](#safety)

</div>

<img src="media/tour.webp" width="100%" alt="A tour on Bazzite: the focus walks the load order and the pitch follows it, overlap arcs between two mods, the apply confirm, History and Storage">

## Tested on

> [!IMPORTANT]
> fl-modman is built for **SP Football Life 2027** and tested **only** with it, on an ASUS ROG Ally
> with Bazzite (Steam Gaming Mode, Proton) and with Windows 11. Other PES 2021 mods, other games and other distros are not
> supported. It may work, but nobody has checked.

## One list, the lower mod wins

<img src="media/my-mods.webp" width="100%" alt="My mods on Bazzite in Steam Gaming Mode: 23 mods as coloured strips with the game base first, 12 switched on as players on the pitch by kind, 11 on the bench, and Apply">

**Every mod you add goes on one ordered list.** When two mods touch the same file, the lower one
wins. The pitch beside the list shows every switched-on mod as a player and the switched-off ones
on the bench; an arc joins two mods that overlap, red or green with the number of files for the
mod you are on. Switch a mod off, move it up or down, press **Start** (or **Apply changes**):
nothing is written until you see the plan.

It knows seven kinds of FL27 mod: livecpk folders, Lua modules, faces, kits, stadiums, `download/*.cpk`
replacements and loose files in the game folder.

## Add a mod

<img src="media/add-mod.webp" width="100%" alt="Add mod: a file picker in a Downloads folder with zip and rar mods, and the Up one folder and Import this folder buttons">

Pick a zip, 7z or rar, or a folder you already extracted. fl-modman finds the mod inside, works out
its type and adds it at the bottom of the list. An imported folder is moved into the workspace, not
copied, so you do not keep a second copy in Downloads; readme files, pictures and other files
fl-modman does not install stay in the source folder. After Keep you stay in the same folder for
the next one, and the picker opens there on the next start. Mods with odd layouts take a small
[`mod.toml`](docs/mod-toml.md); [`catalog/`](catalog) has ready-made ones for some public mods
(links only, no mod files). fl-modman knows the archives the catalog lists and then needs no
`mod.toml` from you ([CLI](#cli)).

Some mods ask you to remove a stock game file ("remove dt18_all.cpk in Data Folder"). Don't move
it by hand: a line `hide = ["@data/dt18_all.cpk"]` in the mod's `mod.toml` takes it out of the game
while the mod is on, keeps it for undo and puts it back when you switch the mod off. Only files
the game came with can be hidden; if you already removed it, the hide does nothing.

## Every apply can be undone

<img src="media/history.webp" width="100%" alt="History: generations 23, 22 and 21, each with the mods it applied and how long ago, and Go back to this">

**Each Apply is a numbered generation.** Pick one and press **Go back to this** to return to it,
files and mod list included. Like Mod Organizer 2 and Vortex, fl-modman watches only the files it
placed and the files it is about to change: a game update or a hand edit to one of those is detected
as drift, and fl-modman asks before it touches anything. Files the game rewrites while you play
(caches, logs) do not block an apply or a rollback; `fl-modman check` lists them as
information and fails only on files fl-modman placed or the exe.

## Game settings

<img src="media/settings.webp" width="100%" alt="Game settings: the Look card (palette and background), then the game display settings: resolution 1280x720, fullscreen on, HDR off">

Resolution, fullscreen, HDR, frame rates and the rendering options, edited straight in the game's
`settings.dat`, so you don't need the Windows settings tool under Proton. A backup is made first. A fresh install
has no `settings.dat` until the game's Settings.exe runs once (or a match is started); the screen says so and still
shows the rendering options.

**Updates.** At start fl-modman asks GitHub for the latest release (5 seconds at most, in the background; switch it
off in Game settings > Updates). When a newer one is available, it asks "A new version is available", once per
version: **Update now** downloads it from GitHub (about 12 MB; B cancels), checks it and puts it in place of this
one; if anything fails, nothing changes. Then **Restart now**. **Later** leaves it for Game settings > Updates, where
**Update now** and **Check now** stay. Your mods, workspace and game are not touched. A copy that cannot update
itself (built from source, renamed, run straight from the zip) or a release it cannot install shows the releases
page instead.

## Storage

<img src="media/storage.webp" width="100%" alt="Storage: 15.0 GiB of mods, 7.6 GiB only in the workspace, 2.8 GiB that can be freed, and each mod with its size and the part it shares with the game">

The **Storage** tab (and `fl-modman usage`) shows how much space each mod takes, how much of it is
shared with the game, and what the workspace holds in total. **Free** lists the mods that are
switched off and no longer applied, plus leftovers of failed imports, and after you confirm deletes
exactly that list (the same rule as `fl-modman remove --disabled`). Nothing is deleted while the
game runs.

Switched-off mods keep their files until you free them. On Linux the game files are symlinks to
the mod's payload in the workspace, so mods take no extra space in the game folder and work even
when the workspace is on another drive; a new folder holding several of one mod's files is linked
as one directory symlink. Runtime-written `.ini` files and `.lua` scripts are copied; static `.ini` data is linked. On Windows,
asset files are hardlinked when both are on the same drive, and copied otherwise. Details in
[docs/engine.md](docs/engine.md#where-the-space-goes).

## Install

1. Download `fl-modman-<version>-x86_64.AppImage` from
   [Releases](https://github.com/NoRoboto/fl-modman/releases/latest), and check it with
   `sha256sum -c fl-modman-<version>-x86_64.AppImage.sha256`.
2. `chmod +x fl-modman-*.AppImage`
3. Run it. For Gaming Mode, add it to Steam as a non-Steam game.

On the first run it looks for FL27 installs, lets you pick one and takes a snapshot of the game as
it is: the name, size and date of every file, in a few seconds. That snapshot is your base.

zip, 7z and rar work out of the box (rar through the bundled [rars](https://crates.io/crates/rars)).
An archive with a password, or one in another format, is not opened: extract it with 7-Zip or
WinRAR and add the folder. No system extractor is ever run on a downloaded archive.

### Windows

1. Download `fl-modman-<version>-windows-x86_64.zip` from
   [Releases](https://github.com/NoRoboto/fl-modman/releases/latest) and check it in PowerShell:
   `(Get-FileHash fl-modman-<version>-windows-x86_64.zip).Hash` must match the `.sha256` file.
2. Extract it anywhere and run `fl-modman-gui.exe`. `fl-modman.exe` is the CLI. The GUI needs
   OpenGL 2.0 or newer, which any GPU driver provides; a VM with only the basic display adapter
   can still use the CLI.

Detection looks in `~\Games`, `C:\Games`, `D:\Games`, the Desktop and the Steam libraries; you can
also browse to the game folder yourself. Game settings are read from
`Documents\SPGAME\Football Life`. Nothing else to install: rar opens without 7-Zip.
The Proton launch options (`fl-modman doctor`) are only for Linux.

## Controls

| Gamepad | Keyboard | |
|:-:|:-:|---|
| <kbd>L1</kbd> <kbd>R1</kbd> | <kbd>Q</kbd> <kbd>E</kbd> | switch tabs |
| <kbd>A</kbd> | <kbd>Enter</kbd> | open, accept |
| <kbd>A</kbd> on My mods | <kbd>Space</kbd> | switch a mod on or off |
| <kbd>Y</kbd> | <kbd>M</kbd> | move a mod |
| <kbd>X</kbd> | <kbd>F</kbd> | show all, only on, only off |
| <kbd>Start</kbd> on My mods | <kbd>S</kbd> | apply (shows what changes first) |
| <kbd>LT</kbd> <kbd>RT</kbd> | <kbd>[</kbd> <kbd>]</kbd> | a page up or down |
| <kbd>L3</kbd> | <kbd>G</kbd> | next background photograph (palettes and backgrounds: Game settings > Look) |
| <kbd>B</kbd> | <kbd>Esc</kbd> | back, quit |

More in [docs/gui.md](docs/gui.md).

## CLI

The AppImage runs the CLI when `cli` is the first argument (`./fl-modman.AppImage cli --help`).
From a source build the binary is `fl-modman`.

```sh
fl-modman detect                          # list FL27 installs and Wine prefixes (--all: whole computer)
fl-modman init ~/Games/FL27               # workspace in ~/Games/fl-modman + base snapshot
export FL_MODMAN=~/Games/fl-modman        # or pass -w <workspace> to each command

fl-modman import ~/Downloads/some-mod.zip # added at the bottom of the list (it wins)
fl-modman import ~/Downloads/mod-v2.zip --update mod-v1   # new version: takes mod-v1's place, mod-v1 is switched off
fl-modman list                            # position, on/off, id (--versions: and its version)
fl-modman apply                           # show the plan only
fl-modman apply --yes                     # write it as a new generation

fl-modman history                         # list generations
fl-modman rollback 1 --yes                # go back to generation 1
fl-modman check                           # placed files by content, the rest by size and date
fl-modman check --full                    # read every game file (slow)

fl-modman update                          # this version and the latest release
fl-modman update --yes                    # download, check and install a newer one
fl-modman update --tag v0.5.0 --yes       # install exactly that release (to go back, or to try a pre-release)
```

Stadiums need a team: `fl-modman import <src> --team <id>[,<slot>]` (or the team name as in
`map_teams.txt` or in the bundled table of 861 teams, e.g. `--team Inter`, `--team Portsmouth`). Without `--team`, the message names the teams the
stadium's name points at, when a team or its current stadium shares a word with it. Without a slot, fl-modman takes the
one the stadium's own `bg/stNNN` folders use, then the team's current stadium.
All commands: `fl-modman --help` and [docs/engine.md](docs/engine.md).

An archive that the built-in [catalog](catalog/README.md#releases) knows is imported with the
right manifest, root and type on its own: `This is Match Focus 2.1.17: fl-modman knows this file.`
`--manifest`, `--root` or `--type` turn that off. The same file again answers
`… is already installed (<id>). Nothing to do.` If another version of the same mod is on, the
import stops, says which version you have and which this file is, and prints the `--update`
command to run. It stops the same way for a file it does not know that has the name or the files
of a known mod that is on ("This may be a newer …"). After `--update` the old version stays in the
workspace, switched off, so `rollback` to a generation that used it still works.
`remove --disabled` deletes it, and after that those generations can no longer be rolled back to.

A file fl-modman does not know is still installed, by its detected type, with a `note:` that says
the install was guessed. The note names the files that often depend on the game version (program
files, compiled Lua) and, when the mod is on, prints the two commands that switch it off if the game
stops starting.

Mods you installed by hand before `init` stay in place, but fl-modman does not manage them.
Re-import them to manage them.

`update --yes` replaces the AppImage (`./fl-modman.AppImage cli update --yes`; the file keeps its name) or, on
Windows, `fl-modman.exe` and `fl-modman-gui.exe` in their folder. It needs `curl` (Windows 10 and later have it).
A build from source does not update itself, nor does a renamed exe or one run straight from the zip: `update` says
why. `update --tag vX.Y.Z --yes` installs that release whatever its age.

## FAQ

<details>
<summary><b>I already have mods installed. What happens to them?</b></summary>

They stay as they are. `init` records the game as it is, hand-installed mods included, and the GUI
shows them under **Already in the game**. They sit below every mod fl-modman installs, and they
cannot be switched off or moved, because fl-modman does not know which files belong to which mod.
To manage one, import its archive again.
</details>

<details>
<summary><b>It does not find my game. Can I give the folder myself?</b></summary>

Yes. On the first screen, **Choose another folder…** opens a folder browser: on Windows press **Up one
folder** until you see your drives (C:, D:…), then open the folder that has `FL_2027.exe`. **Search this
computer…** looks for the game on every drive (Windows), or in your home folder, SD card and other drives
(Linux, Steam Deck, ROG Ally). It only reads folder names, needs no admin rights, sends nothing anywhere, and
skips folders it may not open. When it finds several installs, you pick one. CLI: `fl-modman detect --all`,
then `fl-modman init "<game folder>"`.
</details>

<details>
<summary><b>Does it download mods?</b></summary>

No. You download each mod from its author's page and import the archive (zip, 7z, rar) or folder.
The [catalog](catalog/) has install instructions (`mod.toml`) for some popular mods and links to
their authors' pages, never direct downloads.
</details>

<details>
<summary><b>Can it break my game?</b></summary>

Every apply can be undone from **History**, and a game file a mod replaces is saved first. fl-modman
refuses to apply while the game is running, and shows the plan before it writes anything. It does
not check what a mod does: `.lua` and `.dll` files run in the game (see [Safety](#safety)).
</details>

<details>
<summary><b>The game updated, or I changed a file by hand. Now what?</b></summary>

fl-modman notices it (drift) and asks before touching anything: keep the changed files as the new
base (`fl-modman accept-drift`, or **Accept as new base** in the GUI) or put back what fl-modman
placed (`fl-modman restore`).
</details>

<details>
<summary><b>Does it send anything over the internet?</b></summary>

No telemetry. The only network traffic is the update check: one request to the GitHub API for the latest release,
at start or when you press **Check now** or run `fl-modman update`, plus the download when you choose to update.
Nothing about you, your mods or your game is sent; GitHub sees your IP address, like any website you open.

To turn the check off: Game settings > Updates > "Check for new versions at start". To have it off before the
first start, create a text file named `update-check` containing `off` in fl-modman's own folder:
`%APPDATA%\fl-modman\` on Windows, `~/.config/fl-modman/` on Linux and the Steam Deck. fl-modman works the same
offline; only the update check and the update need the internet.
</details>

<details>
<summary><b>How do updates work? Does the AppImage change its name?</b></summary>

**Update now** downloads the new version from this project's GitHub releases, checks it against the release's
SHA-256 and only then replaces the program; if anything fails, nothing changes, and your mods, workspace and game
are never touched. The AppImage keeps the file name it has on your disk (a shortcut or a Steam entry keeps
working), whatever version it holds; on Windows the two exes are replaced in their folder. If a release cannot be
installed by your copy, fl-modman shows the releases page so you can download it by hand.
</details>

<details>
<summary><b>Does it work on the Steam Deck?</b></summary>

It should, since it runs the same way as on the ROG Ally with Bazzite, but it has not been tested on
a Deck yet. Reports are welcome.
</details>

<details>
<summary><b>A mod needs <code>sider.ini</code> lines. Do I have to write them?</b></summary>

fl-modman adds the `cpk.root` and `lua.module` lines it can work out from the archive. When a mod
needs more, a `mod.toml` describes it: take one from the [catalog](catalog/), or let an AI agent
write one with [the manifest skill](skills/fl-modman-manifest/SKILL.md), then
`fl-modman import <archive> --manifest mod.toml`. A pull request with a working `mod.toml` helps
the next person.
</details>

## Safety

> [!WARNING]
> **Mods can contain code.** `.lua` modules run inside the game through Sider, `.addon64` files are
> ReShade add-ons (native code), and some mods ship `.exe` or `.dll` files. Install only mods from
> sources you trust. fl-modman places or copies files; it does not scan or sandbox them.

- fl-modman refuses to apply while the game is running.
- A workspace made by an older version is upgraded when opened, after a copy of its control files
  in `<workspace>/backup-format<N>/`; one made by a newer version is refused untouched.
- A game file a mod replaces is saved first, in `<workspace>/originals/`, so undo can restore it.
  This covers only files that were in the base snapshot taken at `init`. A file is read and its
  hash recorded the first time a mod replaces it; until then a change in size or date counts as
  changed.
- Archives are extracted into an empty folder and rejected if they hold symlinks or paths that
  point outside it. Folder imports move payload files into the workspace and put them back if the
  import fails.
- fl-modman does not edit Steam files. `fl-modman doctor` prints the Proton launch options to paste
  yourself.

## For AI agents

This section is for an LLM or coding agent that has to add something to fl-modman. Read it whole before acting.

**Add a mod to someone's setup.** Use the CLI, never copy files into the game yourself.

1. `fl-modman import <archive|dir>`. zip, 7z and rar open in process. If it stops on two candidate roots, or on one that would leave other content out, pass
   `--root <path inside the archive>` (repeat it to install several folders as one mod, e.g. every ball of a pack; when the message says some "replace the same files", they are variants, so pick one; a `livecpk/` + `modules/` + `content/` layout needs no `--root`); if the kind is wrong, or it says no mod content was recognised, pass `--type livecpk|lua|stadium|download|loose`.
   Stadiums need `--team <id>[,<slot>]`.
2. If the mod needs `sider.ini` lines or a `map_teams.txt` entry, write a `mod.toml` with the skill in
   [skills/fl-modman-manifest/SKILL.md](skills/fl-modman-manifest/SKILL.md) and import with `--manifest <mod.toml>`.
3. `fl-modman apply` shows the plan. Run `fl-modman apply --yes` only when the user says so and the game is closed.
   `fl-modman rollback <n> --yes` undoes it.

A password-protected archive is refused: the user extracts it and imports the folder. Never ask for the password.

**Add a mod to the catalog.** One folder `catalog/<id>/` (the mod, without its version) with a `mod.toml` and a
`SOURCE.md` (author, link, archive name, the import command when it needs `--root` or `--type`), plus one row in
[catalog/README.md](catalog/README.md). With the archive at hand, add a `releases.toml`
([Releases](catalog/README.md#releases)): the archive's SHA-256 there makes `fl-modman import <archive>` work with no flags, and a new
version of the mod is one more `[[release]]`, with its own manifest file only when its layout changed.
Links and manifests only, never mod files. Mark it `verified` only after it was imported and applied on FL27; a mod
fl-modman cannot install goes in [catalog/EXCLUDED.md](catalog/EXCLUDED.md) with the reason.

**Change the code.**

| Where | What |
|---|---|
| `crates/fl-core/src/domain` | Pure types: manifests, snapshots, plans. No I/O. |
| `crates/fl-core/src/kinds` | One module per mod kind: livecpk, lua, stadium, download, loose. |
| `crates/fl-core/src/codec` | `sider.ini`, `map_teams.txt`, `settings.dat` and graphics settings readers and writers. |
| `crates/fl-core/src/workspace` | Import, apply, history, usage: the workspace on disk ([docs/engine.md](docs/engine.md)). |
| `crates/fl-core/src/ports.rs`, `adapters/` | What changes per OS (archives, game running, paths, detect). |
| `crates/fl-cli` | The `fl-modman` command. |
| `crates/fl-gui` | The egui app: one file per tab (`mods.rs`, `add.rs`, `history.rs`, `settings.rs`, `storage.rs`), input in `input.rs`, look in `theme.rs` and `ui.rs`. |

Before a change is done: `cargo fmt --all`, `cargo clippy --workspace --all-targets` with no warnings, and
`cargo test --workspace` green, with a test for the new behavior. For Windows code, also
`cargo clippy --target x86_64-pc-windows-msvc`; CI builds and tests Windows on every push. A new command, option
or message updates `--help`, this README and [docs/engine.md](docs/engine.md). Commits follow Conventional Commits.

Never put personal data in the repo, in screenshots or in a build: no e-mail, account names, home folders or Steam
IDs. Release builds use `scripts/build-appimage.sh`, which strips local paths from the binaries. Before publishing,
`scripts/release.sh <version>` checks the tag and the four release files and prints the one `gh release create`
command to run; the rules every release keeps are in [docs/engine.md](docs/engine.md) ("Release contract").

## Build from source

Rust 1.96+: `cargo build --release`, or `scripts/build-appimage.sh` for the AppImage.

## License

MIT. See [LICENSE](LICENSE). Not affiliated with Konami or SmokePatch.
