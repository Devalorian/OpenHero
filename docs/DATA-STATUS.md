# What the engine does with the install's data

This report says, for every file format and every kind of game object the
audit counted, whether a reader takes it and whether the engine then uses
what the reader returns. It also gives a percentage for each item and an
overall figure.

It is an interpretation of two surveys made on 2026-12-03 and checked
against the code at `f3e3a98`, on the `data-implementation` branch. That
branch reads each texture's sampler state, which the first survey found
missing. The `qst` row is checked again at `c55b0f2`, where the mission
reader takes thirty of that kind's fields instead of ten. The surveys are `docs/census/fields-report.txt`
and `docs/census/xml-report.txt`, with the per-kind field lists in
`docs/census/fields-by-kind.txt`. The whole-file census is
`docs/DATA-UNKNOWNS.md`.

> **Update (2026-12-06, `main`):** `data-implementation` has been merged into `main`, and subsequent commits (`PR #1`, `PR #4`, `PR #5`) also read `.hms` heightfields, terrain palettes/weights, terrain detail grass, `basewater.wtr` water bodies, `AlphaMode::Full`/`Multiply`, and `pth.` looping placeable paths. The survey counts below have not been re-run since `2026-12-03`.

## The headline

| what was counted | share implemented | how it was counted |
|---|---|---|
| File formats | 95% | weighted by file count, 812,754 files |
| Game object kinds | 16% | mean of each kind's read fields, the 41 kinds below |
| Game object fields | 4% | 155 field ids read of 3,904 |
| XML items | 33% | 1,028 elements and attributes read of 3,087 |
| Overall | 37% | the mean of the four rows above |

The format figure is high because four families hold most of the files.
Textures, models, clips and string tables are read and drawn, and they come
to 727,647 of the 812,754 entries. The object and field figures are low
because most records describe systems the engine has not built yet. Items,
conditions, crafting, achievements, phases and the effect system are the
large ones.

The same four rows weighted by how much data each item carries give 42%. The
two figures say different things and both are true. The engine handles most
of the install by volume, and it handles few of the distinct things the
install describes.

## How the percentages are defined

A format scores:

- 100 when a reader takes every file of the family and the engine uses what
  it returns.
- 50 when a reader takes the family and no part of the engine uses it, or
  when the engine reads the data through another path and the reader is
  spare.
- 25 when only part of the family is read, such as a header alone.
- 0 when nothing reads the family.

An object kind's percentage is the share of its fields that the field
census found mentioned in OpenHero's source or data. That is the census's
own measure, and it is loose in both directions. A mentioned field may be
read only in part, and a field that a reader takes by its position does not
count at all. Read the percentage beside the "engine use" column rather
than on its own.

A field percentage counts a field as implemented when its id or name
appears in the tree, which is the census's test. It is not a statement that
the field is interpreted correctly.

## File formats

The file counts are the census's own groups. A few families share a
container with another, so the rows are not meant to be added together.
The `nodeWClasses`, `Appearance` and `EnvironmentMaterial` files sit inside
the UTF-16 XML group.

| files | format | reader | engine use | % |
|---|---|---|---|---|
| 309,512 | textures (DDS) | `dds` | used by materials, UI art and lighting | 100 |
| 133,111 | models and skeletons (GR2) | `gr2` | used for geometry, skinning, collision | 100 |
| 113,422 | XML, UTF-8 | `mat::read_xml` | used for materials, indexes, colour tables | 100 |
| 91,109 | skeletal clips (JBA) | `jba` | used for animation and combat | 100 |
| 21,240 | voice containers (ACB) | `acb` | used for dialogue voice and lip sync | 100 |
| 18,664 | Morpheme networks (MPH) | `mph` | used for clip sets and names | 100 |
| 15,208 | animation cue lists (AMX) | `amx` | used for clip naming | 100 |
| 10,752 | game object prototypes | `gom::prototype` | used by the whole conversation system | 100 |
| 6,051 | string tables (STB) | `stb` | used for ability text and paraphrases | 100 |
| 4,480 | FaceFX | `facefx` | used for baked face animation | 100 |
| 2,252 | cloth (CLO) | `clo` | used for hair, skirts, capes and lekku | 100 |
| 997 | game object buckets | `gom::bucket` | used for every record outside conversations | 100 |
| 849 | Wwise banks | `wwise` | used for sound effects and music | 100 |
| 5 | GUI profiles | `flash_hud::parse_profile` | used by the Flash HUD | 100 |
| 43,360 | XML, UTF-16 | `appearance_xml`, `ui_xml`, `fxnode` | not used; effect scripts arrive through GOM `epp`, and `envmat` only through `tor` reports | 50 |
| 36,833 | particle specifications (`.prt`, `.fxspec`) | `fxspec` | used by combat visual effects, area FX lights (`\engine\fxplaceable.fxp`) and effect sounds | 100 |
| 357 | character specifications | `charspec` | used for each body type's animation folder | 100 |
| 22,595 | effect node definitions (`nodeWClasses`) | `fxnode` | not used | 50 |
| 5,930 | texture sampler state (`.tex`) | `tex` | used for each diffuse's sampler | 100 |
| 646 | palette definitions | `palette` | used for each garment dye's numbers | 100 |
| 2,404 | RIFF streams (Wwise Vorbis) | `swtor_world::music` | used for area playlists and cutscene music, converted to Ogg Vorbis | 100 |
| 359 | animation export settings | `animsettings` | not used | 50 |
| 269 | map notes | `mapnotes` | not used; there is no map | 50 |
| 52 | interface controls | `ui_xml` | not used | 50 |
| 1,196 | SCPT | `scpt` | header only; the payload is unidentified | 25 |
| 448 | Scaleform interface movies (CFX) | `gfx`, `flash_hud::convert` | used by the Flash HUD, converted to plain SWF with their texture regions cut out | 100 |
| ~50 | client indexes and one-offs | none | not used | 25 |

Terrain is not in the table because it is not a file family. A room
places each terrain tile as an instance of `\engine\heightmap.hms`, and the
tile's height grid is a compressed blob inside that instance. The `hms`
reader decodes the grid and its triangles, and `swtor_world::terrain` lays
out an area's tiles. In Tython 309 of 310 tiles decode. The viewer now renders
`.hms` terrain tiles with `viewer::terrain_hms` (blending up to three `.emt`
material layers and switching to coarser LOD meshes beyond 100 metres) and
walks on them with heightfield colliders (`f6b5c3f` and `4d88b3f`).

Each family the engine reads has its own path, and none of them needed a
shared loader: `Library::sampler` reads a texture's `.tex`,
`appearance::dye_palette` reads a garment dye's `<Palette>`, and
`library_clip` reads a body's clip library. The shared loader file
`crates/swtor_world/src/extras.rs` therefore had no callers, and this
branch deletes it rather than leave it to imply one.

A format can also be used without its `fmt_swtor` reader. The Flash HUD
parses the real GUI profile with its own function, and `sfx.rs` scans
`.fxspec` text for sound event names. Those two work, and the two readers
beside them do not.

## Game object kinds

The install holds 726,494 objects in the kinds below. The read-field row is
the census's count of that kind's fields mentioned in OpenHero.

| kind | objects | fields | read | % | engine use |
|---|---|---|---|---|---|
| `abl` | 144,065 | 147 | 40 | 27 | used for abilities and their scripts |
| `itm` | 131,396 | 97 | 5 | 5 | not used; only item model names are read from equipment lists |
| `spn` | 81,329 | 50 | 3 | 6 | used for placement; idle, entry and encounter fields unread |
| `ipp` | 63,190 | 14 | 6 | 43 | not used |
| `npc` | 54,464 | 75 | 16 | 21 | partly; appearance and equipment only |
| `hyd` | 34,823 | 45 | 17 | 38 | not used; client settings tree |
| `plc` | 23,309 | 54 | 5 | 9 | used for placeables |
| `npp` | 21,581 | 19 | 8 | 42 | used for NPC looks |
| `epp` | 20,655 | 24 | 7 | 29 | used for ability effect scripts |
| `cnd` | 20,153 | 113 | 3 | 3 | not used; conversation conditions are read from `cnv` instead |
| `schem` | 17,764 | 35 | 0 | 0 | not used; crafting |
| `mpn` | 15,953 | 23 | 3 | 13 | not used; world map notes |
| `dyn` | 13,698 | 30 | 0 | 0 | not used |
| `enc` | 12,201 | 25 | 1 | 4 | partly; aggro and music unread |
| `cnv` | 10,752 | 162 | 42 | 26 | used for the conversation system |
| `qst` | 9,463 | 221 | 30 | 14 | used for missions: title, level, steps, tasks and objectives |
| `stg` | 7,991 | 40 | 16 | 40 | used for cutscene stages |
| `ach` | 7,539 | 45 | 3 | 7 | not used |
| `cos` | 7,146 | 12 | 3 | 25 | not used; costume variants |
| `apn` | 4,840 | 14 | 9 | 64 | one reference; package nodes |
| `dec` | 4,615 | 26 | 0 | 0 | one reference; stronghold decorations |
| `cdx` | 3,963 | 14 | 3 | 21 | not used; codex |
| `pth` | 2,460 | 8 | 0 | 0 | not used; patrol paths |
| `phs` | 2,172 | 33 | 0 | 0 | not used; area phases |
| `class` | 2,120 | 27 | 3 | 11 | used for class kits |
| `apc` | 1,749 | 28 | 11 | 39 | used for ability packages and levels |
| `tal` | 1,210 | 25 | 3 | 12 | not used; talent tree |
| `dynamic` | 1,152 | 13 | 0 | 0 | not used |
| `table` | 846 | 2,285 | 3 | 0 | not used; large numeric tables |
| `tax` | 625 | 11 | 0 | 0 | not used; taxi routes |
| `world` | 445 | 38 | 3 | 8 | partly |
| `emt` | 361 | 23 | 0 | 0 | not used; emotes |
| `lky` | 219 | 11 | 3 | 27 | not used; deep links |
| `pcs` | 214 | 21 | 7 | 33 | not used |
| `nco` | 187 | 24 | 3 | 13 | not used; companion influence |
| `mrp` | 174 | 26 | 0 | 0 | not used; item morphs |
| `spvp` | 143 | 60 | 0 | 0 | not used; space PvP |
| `svy` | 78 | 18 | 3 | 17 | not used; survey nodes |
| `dth` | 68 | 4 | 0 | 0 | not used; space death effects |
| `dis` | 48 | 17 | 0 | 0 | not used; discipline role data |
| `cam` | 44 | 12 | 8 | 67 | used for the camera table |

Beyond these, the report lists 484 single-object space-combat tables and
nine kinds of five objects or fewer. Each space-combat table reads one
field of twelve to fifteen. None of them is worth work until space combat
is built.

The mean across the 41 kinds above is 16%, and weighting each kind by its
field count gives 6%.

## Fields inside game objects

The survey found 3,904 distinct field ids and read all 726,494 objects.

| fields | what they are | % |
|---|---|---|
| 155 | mentioned by OpenHero, 29,117,322 uses | 4 |
| 3,641 | named by the emu's field list, read by nothing, 54,245,305 uses | 0 |
| 108 | no name at all, 97,825 uses | 0 |

The rows are the survey's own counts, and they add up to the 3,904 distinct
fields it found. OpenHero names 175 field ids today, twenty more than the
survey saw, because the mission reader takes twenty more `qst` fields. The
field figure stays at 4%.

Weighted by how often a field is read, 35% of all field reads are fields we
mention. The rest is the gap.

The 108 unnamed fields are small. Eighty-seven of them sit in single
tables. Three matter:

- `4000004932daa370` is a five-entry map on every one of the 81,329
  spawners.
- `40000045908ae8d2` is a flag that is true on 9,373 missions.
- The 35 `chase` objects carry ten unnamed numbers that look like chase
  camera tuning.

The named fields that block work already planned:

- **Body and animation.** `npcIdleAnimationClass` on 31,422 NPCs,
  `npcTemplateVisualDataScaleAdjustment` on 54,463, `spnIdleAnimationIndices`,
  `spnEntryAnimation`.
- **Sound.** `nppMovementSoundsetOverride`, `nppSoundPackage`,
  `nppArmorSoundsetOverride`.
- **Levels and fight endings.** `npcMaxLevel`, `npcLevelOffset`,
  `npcLevelScalingMinLevel`, `npcLevelScalingMaxLevel`, `npcAggressive`,
  `spnEncounterAggroDelayMin`, `spnEncounterAggroDelayMax`,
  `spnEncounterMusicCombatMain`.
- **Abilities.** The effect parameter maps on 86,552 effects and
  `effConditionName`.

## Fields inside XML

The XML survey read 156,852 files and counts every element and attribute as
an item.

| kind | files | items | read | % |
|---|---|---|---|---|
| `TextureObject` | 85,373 | 15 | 1 | 7 |
| `Material` | 26,958 | 17 | 8 | 47 |
| `nodeWClasses` | 22,595 | 439 | 22 | 5 |
| `Appearance` | 20,655 | 120 | 14 | 12 |
| `Palette` | 696 | 14 | 10 | 71 |
| map notes | 269 | 3 | 3 | 100 |
| `aam` | 76 | 95 | 70 | 74 |
| `SurveyInstance` | 59 | 62 | 8 | 13 |
| `createControlType` | 52 | 664 | 318 | 48 |
| `EnvironmentMaterial` | 51 | 14 | 12 | 86 |
| `Assets` | 18 | 52 | 40 | 77 |
| `GUIProfile` | 5 | 1,408 | 482 | 34 |
| `blocked` | 5 | 10 | 4 | 40 |
| `Root` | 3 | 134 | 27 | 20 |
| `DataTable` | 2 | 40 | 9 | 23 |
| all listed roots | 156,852 | 3,087 | 1,028 | 33 |

The `Appearance` family is the one that matters most. Its 20,655 files are
the ability effect scripts, one per `epp` object. Each action names the
caster's and target's animation, the part of the clip to play, the
animation network's inputs, the effect file and the bone it hangs on.
OpenHero reads the game-object form of these scripts and only some of the
items. The XML form is read by `appearance_xml` and used by nothing.

## Binary formats with holes

- Textures. A sample of 7,626 found DXT1, DXT5 and uncompressed 32-bit, and
  every sample decoded whole. No DX10, cube map or BC7 texture appeared.
- Models. All 133,111 files read, and 20 report a problem in their own data.
- FaceFX. 21 actors and 4,458 animation sets read, and one file reads as
  neither.
- String tables. Three variants, 256, 258 and 260, are still unconfirmed.
- Game object indexes. The four bytes after each header's version word and
  the single byte at each file's end are not known, and nothing separates
  kind 2 from kind 3.
- SCPT. Only the magic and the version pair are understood.

## What to wire next

Character specifications, sampler state and dye palettes are wired. What
is left:

1. **Items and item appearances.** `itm` and `ipp` are the largest unread
   kinds and they block equipment, loot, stats and gear looks. The GOM
   decoder already takes both, so this is a field map and a stat model.
2. **Conditions.** Twenty thousand `cnd` objects gate conversation choices
   and quests. Without them a conversation looks right and branches wrong.
3. **Environment materials as a drawn layer.** Fifty-one files describe the
   second layer over floors and walls. The `tor` command reads them and the
   viewer draws neither layer.
4. **Particles.** `fxnode` is read and 1.79 GB of effect graph waits for a
   renderer. This is the largest visual gain left, and it needs the `.prt`
   path data as well as the XML.
5. **Terrain in the viewer.** The reader and the tile layout work, so this
   is drawing work and not format work. The viewer needs a mesh per tile
   and the tile's texture layers.
6. **Phases, achievements and the codex.** Missions are read and advance:
   a conversation's start node follows the step, a kill or an interaction
   ticks a task, and `tor quest` prints and walks one. What a mission's own
   events run (its Hydra hooks), its rewards and its contacts are not read
   for use. Area phases (`phs`), achievements (`ach`) and the codex
   (`cdx`) wait on a journal and its screen, which another session builds.

Housekeeping: `crates/swtor_world/src/extras.rs` is deleted on this branch.
A second, unused path to the same XML makes a format look wired when it is
not.

## Repeating the survey

```
OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example readers
OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example fields -- \
    <swtor-dx12-emu GomFields.kt> <OpenHero checkout> <output folder>
OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example xmlfields -- \
    <OpenHero checkout> <output folder>
```

`readers` prints a verdict for each format family in a few minutes.
`fields` reads all 726,494 objects in about twenty seconds. `xmlfields`
reads all XML in about nine minutes. The CSV files the last two write are
not committed. They contain stray binary bytes, so search them with
`grep -a`.

The reports in `docs/census/` are from the 2026-12-03 install. Rerun all
three after a game patch, because both the counts and the field ids move.
