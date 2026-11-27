# References

What OpenHero has learned from, how each source may be used, and what has
been checked against real game files. No game data is in this repository.

## Rules

- Game files are read from the player's own install at run time. Nothing
  extracted from the game is committed: not samples, not test fixtures.
  Tests build their own made-up files.
- GPL code is read to understand a format and described in our own words.
  It is never copied, since OpenHero is MIT.
- Code with no licence is all rights reserved: read for understanding only.
- Jedipedia is for manual lookups only; its terms forbid copying its content.
- Screenshots of game content are never committed; development checks use
  generic props and numbers.

## Sources

| Source | Licence | Used for |
|---|---|---|
| [SWTOR-Slicers wiki](https://github.com/SWTOR-Slicers/WikiPedia/wiki) | none stated | format notes: `.gr2`, `.jba`, `.clo`, `.mat` |
| [SWTOR-Slicers/Granny2-Plug-In-Blender-2.8x](https://github.com/SWTOR-Slicers/Granny2-Plug-In-Blender-2.8x) | GPL-3.0 | how `.gr2` models are laid out (described, never copied) |
| [UltimaKaosXIII/STE2](https://github.com/UltimaKaosXIII/STE2) | none | how areas, room `.dat` files and heightmaps fit together |
| [ValkovAzranaeth/UE4_SWTOR_SHADERS.MATERIALS.MF](https://github.com/ValkovAzranaeth/UE4_SWTOR_SHADERS.MATERIALS.MF) | none | how SWTOR's shaders combine their texture maps |
| SWTOR Mod Manager 1.0.5 (shared by the owner) | | that archives also live in `swtor/retailclient/`, and that current clients bundle a zstd decoder |
| A dump of the 32-bit client's `.tor` files (shared by the owner) | game data | checking the readers; read in byte ranges, kept out of the repository |

## Checked against real files

Against the 32-bit client's `swtor_en-us_qtr_1.tor`, fetched only in the
byte ranges needed:

- **Archive layout** (`tor_vfs::myp`): header (`MYP\0`, version 5,
  `0xFD23EC43`), the file table chain, entry fields in our order (the
  furthest entry ends exactly at the file's last byte), 36-byte entry
  headers, data where the layout says. `tor check` and `tor ls` read it.
- **Name hash** (`tor_vfs::hash`): lookup3 `hashlittle2` seeded with 0,
  second result high. An earlier guess (seed `0xDEADBEEF`, halves the other
  way) was wrong; the test `matches_the_game` holds the real key.
- **Entry checksum**: not a plain CRC-32 of the stored bytes. Used only as
  a sign that a file changed.
- **`.acb` voice containers** (`fmt_swtor::acb`): worked out from six
  files; every one fits. Their sounds read as Wwise Vorbis `.wem`
  (`fmt_swtor::wwise::read_wem`): mono, 48 kHz.

Against samples of `swtor_main_art_dynamic_mags_1.tor` and
`swtor_main_art_weapon_1.tor` (each table, plus 40 and 30 entries):

- **zlib entries** decode (art archives are almost all zlib, code 1).
- **`.gr2`** (`fmt_swtor::gr2`, written from the Slicers wiki's notes):
  26 skeletons and 13 weapon models read, and all pass `Model::problems`
  (indices in range, vertices inside the stated bounds, normals of unit
  length, pieces adding up). A real skeleton reads as `GrannyRootBone` ->
  `Master` -> `Bip01` -> `Root` -> `FK001`. `tor scan` runs these checks
  on any install.

Against `swtor_main_systemgenerated_gom_1.tor` (whole) and samples of
`swtor_main_global_1.tor` (its three largest buckets and 20 prototypes):

- **GOM** (`fmt_swtor::gom`): the schema `client.gom` reads as 12,670
  `DBLB` records (2,170 classes, 9,618 field definitions, 717 enums), and
  every enum's names decode. Buckets (`PBUK`) read as named objects with
  64-bit ids; in one bucket all 1,093 named records fit the layout and
  1,091 of their fields inflate. Three buckets hold 799 abilities, 736
  items, 463 spawns, 301 NPCs and more; prototypes (`PROT`) read as one
  object each. `tor gom <prefix>` lists them. Object names often end in a
  suffix such as `/24/1`, meaning not yet known.
- **Not yet decoded**: the field values (a tagged stream of 64-bit field
  ids, type bytes and values) and the schema's field and class records.
  Jedipedia's File Reader shows the decoded fields of any object, so it is
  the reference to check against, by hand.

Not yet checked: zstd entries (none seen yet; recognised by their first bytes),
the 64-bit client's archives, and every other format.
