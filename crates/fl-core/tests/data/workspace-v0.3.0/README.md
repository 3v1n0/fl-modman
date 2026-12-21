# Workspace written by fl-modman v0.3.0 (format 1)

Frozen fixture for `tests/migrate.rs`. Do not edit or regenerate it with a newer build: it must
stay what the released binary wrote.

Made with the `fl-modman` CLI built from tag `v0.3.0` (`cargo build --release -p fl-cli` in a
separate git worktree), on a copy of `tests/fixtures/fl27-game`:

1. `fl-modman init <game>`
2. `fl-modman import --manifest tests/fixtures/mods/camera-epl/mod.toml <copy of camera-epl without mod.toml>`
3. the same for `machete-cursor`
4. `fl-modman import Nets`, a folder holding one `nets.lua` (`return 'fixture nets'`), which
   replaces the base `SiderAddons/modules/nets.lua` (so `originals/` is used)
5. `fl-modman apply --yes` (generation 1), then `fl-modman disable nets` and `fl-modman apply --yes`
   (generation 2)

| Path | Contents |
|---|---|
| `fl-modman/` | The workspace as the binary left it. In `state.toml` the absolute game path was replaced by `@GAME@`; the test substitutes it. |
| `game/` | The game tree after generation 2. |
| `game-gen1/` | The game tree after generation 1. |
