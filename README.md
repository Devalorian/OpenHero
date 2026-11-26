# OpenHero

An open-source engine, in Rust, for games built on **HeroEngine**. It reads
the game's files straight from an install you own and rebuilds the world
from them.

- **No game data is included**, here or in any release. Installs are only
  ever read, never changed.
- **Nothing is extracted.** Archives are read in place: memory-mapped, each
  file decoded only when it is needed, in memory.
- **Built to survive game updates.** Patches are detected at start-up,
  unknown file versions are reported rather than misread, and caches are
  keyed by file contents, not by where a file sits.
- **Mods through an override folder.** Loose files there replace the
  game's own, without touching the install (below).
- **Play your way.** Keyboard and mouse or gamepad (or both), a classic
  tab-target camera or an action camera with a reticle, and an optional
  one-button rotation helper.

The design rules are in [`docs/DESIGN.md`](docs/DESIGN.md).

## Status

Early. The archive reader, input, cameras, targeting, the rotation helper and
a deterministic combat simulation are in place and tested. There is no
renderer yet.

## Building

```bash
cargo test
OPENHERO_GAME_DIR="/path/to/the/game" cargo run -p cli -- check
OPENHERO_GAME_DIR="/path/to/the/game" cargo run -p cli -- ls .stb --names hashes.txt
```

`check` reads every archive's file table and reports patches, unknown
versions and mod problems. `ls` lists files (with names from a hash
dictionary, if you have one). `extract` copies one file out, for looking at
by hand only.

## Mods: the override folder

Put loose files in OpenHero's override folder and they replace the game's
own, as an `Override` folder does in older BioWare games. The folder is
`OPENHERO_OVERRIDE` if set, else:

- Windows: `%APPDATA%\OpenHero\override`
- macOS: `~/Library/Application Support/OpenHero/override`
- Linux: `~/.local/share/OpenHero/override`

A file can say what it replaces in three ways:

| How | Example | Notes |
|---|---|---|
| Flat | `override/x.dds` | Replaces the game file named `x.dds`, if only one has that name. If several do, `check` lists them; use a nested path instead. |
| Nested | `override/resources/art/.../x.dds` | The same path as in the game's archives. Always exact. A path the game doesn't have adds a new file. |
| By hash | `override/0123456789abcdef.dds` | The file's name hash in 16 hex digits, for files with no known name. |

Removing a file from the folder brings the original back. Co-op players are
told when their mods differ.

## Layout

| crate | role |
|---|---|
| `tor_vfs` | finds the install, reads archives in place, the override folder, patch fingerprints |
| `fmt_*`, `*_prep` | file formats parsed from bytes (materials, animations, lip sync, audio, scene marks) |
| `input` | keyboard, mouse and gamepad to actions; gamepad bars by trigger chords; saved control schemes |
| `play` | intents, classic and action cameras, tab and reticle targeting, hold-to-attack, one-button rotation |
| `sim` | the deterministic world: abilities, global cooldown, casts, cooldowns, resources, buffs |
| `cli` | the `tor` command: `check`, `ls`, `hash`, `extract` |

Some pieces are adapted from [kjk](https://github.com/kjk-engine/kjk) (MIT).

## Licence

MIT.
