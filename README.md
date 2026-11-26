# OpenHero

A standalone Rust engine that reads a SWTOR install you own and rebuilds its
world from those files, instead of converting SWTOR into KOTOR formats for kjk.
No game data is included. Installs are only ever read.

The rules this is built by are in [`docs/DESIGN.md`](docs/DESIGN.md).

## Layout (mirrors kjk's)

| crate | role | kjk equivalent |
|---|---|---|
| `tor_vfs` | find the install, memory-map every `.tor`, read entries in place (nothing extracted), patch fingerprints | `vfs` |
| `fmt_swtor` | parse each format from bytes; opens no files, draws nothing | `fmt_odyssey` |
| `swtor_prep` | from the "KJK/Remote session recovery" session: `.jba` animations, FaceFX lip sync, `.mat` materials, Wwise containers, camera and actor marks, mark-convention finder, stats, dialogue wheel, combat mechanics (106 tests) | none (was KJK's planned SWTOR layer) |
| `cli` (`tor`) | `hash`, `ls`, `check` (patches, versions), `extract` (one file, by hand); later `dump`, `view` | `kjk ls/extract/check` |
| `input` | keyboard, mouse and gamepad to actions; trigger chords for gamepad bars | parts of `game`'s input |
| `sim` | deterministic world at 40 ticks a second: units, GCD, casts, cooldowns, resources, debuffs; the rotation reads it through `World::view` | `sim` |
| `play` | intents, classic and action cameras, tab and reticle targeting, one-button rotation | parts of `sim`/`ui` |
| *next:* `asset_swtor` | formats to engine-neutral meshes, materials, skeletons, clips | `asset_odyssey` |
| *next:* `game` | Bevy app: area view, camera, conversation playback | `game` |

## Borrow from kjk (MIT) as each step needs it

- **Take whole:** `audio` (kira mixer), `ui` draw-list and input layer, the Bevy/wgpu
  render setup in `game` (TAA, lighting passes), `collision` + `rapier3d`, the
  `approved_tests` / `xtask` workflow, `vfs`'s install finding (Steam/GOG/env).
- **Take the pattern only:** `sim`/`session`/`net` (KOTOR rules are baked in;
  SWTOR has no client-side rules to port, so its gameplay is ours to write).
- **Leave:** `fmt_odyssey`, `asset_odyssey`, `script_ncs`, saves, everything that
  targets KOTOR or Jedi Academy data.

## Move in from the SWTOR-into-KJK slices (on the owner's computer)

Slices 1-4 already read SWTOR data (string tables, GOM nodes, conversations
with camera actions, stage records with camera and actor marks, C2-N2 on the
Republic ships). Move each reader into its `fmt_swtor` module and drop its
step that converts to 2DA/GFF/DLG. The camera work becomes simpler here: a
"Move Camera To Mark" pan is just an animated camera, with no KOTOR limit.

## Using `swtor_prep` here

It was written to feed KJK, so some outputs are shaped for KOTOR (GIT
`CameraList` entries, DLG camera fields, KJK's combat `Sheet`). The readers
(`jba`, `facefx`, `mat`, `wwise`) and the maths (`camera::stage_origin`,
`place_actor`, `conventions::find`, `combat`, `wheel`) are engine-neutral and
should move into `fmt_swtor` and the future `game` crate as they are used.
The KOTOR-shaped adapters (`placed_camera`, `clip_numbers`, `stats::sheet_fields`)
are not needed here: a "Move Camera To Mark" can play as a real camera move.
Its `[verify]` settings still need checking on a real install. The whole plan
from that session is `docs/kjk-swtor-plan.html`. Its rules stand: no extracted
SWTOR data committed, GPL references described never copied, Jedipedia for
manual lookups only.

## Unverified in this scaffold

Written without an install. `myp.rs` (entry field order) and `hash.rs` (seed,
which half is primary) follow community documentation from memory. The
lookup3 function itself passes the published test vector. Check both against
the slice-1 reader on a real `.tor` before building on them.

## Milestones

1. `tor ls` / `extract` on a real install, names from a hash dictionary.
2. `tor dump` for GOM nodes and string tables (port from slices).
3. `.gr2` to glTF, then a model viewer.
4. One room with its materials, then a whole area you can walk.
5. Conversations with SWTOR's own cameras and actor marks.
6. Our own gameplay (movement and combat from kjk's JA-style rules).
7. Later: import a player's SWTOR interface layouts and hotbars (`docs/DESIGN.md` §5).

```bash
cargo test
SWTOR_DIR="/path/to/Star Wars - The Old Republic" cargo run -p cli -- ls .stb --names hashes_filename.txt
```
