# Abilities

Where an ability's facts come from, and what is ours rather than the game's.
There is no list of abilities in this repository: names, tooltips and numbers
are the game's own content and are read from the player's install.

## Read from your install, at run time

`swtor_world::abilities` reads one ability from the `abl.*` objects in your
install. An ability's identity is the id the install gives it — its `abl.…`
name, hashed once (`play::rotation::ability`) — so a binding survives a patch
that renames or renumbers. Its numbers are the GOM fields checked against real
abilities in `fmt_swtor::gom::known` (`docs/REFERENCES.md`):

| Fact | Field |
|---|---|
| cooldown, seconds | `cooldown` |
| Force cost | `force_cost` |
| class resource cost (Focus, Rage, …) | `action_point_cost` |
| maximum range, in units of 10 m | `max_range` |
| the animation it plays | `animation` |
| direct damage | its rank's damage actions (type 91): coefficient, standard-health share, amount modifier |
| the standard-health amount it multiplies | the damage or healing table at the level the ability is trainable at (the `/<level>/<rank>` suffix), read by `swtor_world::combat` |

`tor ability <abl.…|short name|id>` prints all of it for one ability, and
`--json` prints the same numbers for a script or a diff between two patches;
its animation is the key a motion is bound by (see below). `tor combat
<abl.…|short name|id>` goes one step further: it reads the standard-health
table at the ability's trainable level and prints the range its numbers come
to, with a character's bonus damage added in.
`tor ability <abl.…|short name|id> --fields` prints the record itself: every
field with its id, its type and its value, indented by depth. That is how a
field id gets settled on one real ability instead of a walk of the whole GOM;
the candidate ids for cast time, channel time, global cooldown and the target
rule are in `docs/REFERENCES.md` with the commands, and an id
`fmt_swtor::gom::known` has named shows its name beside the id.
Nothing is copied into the repo, and no test holds game data: the reader's
tests build their own records.

### Not identified yet

These are `[verify]` work against a real install, looked up by hand the way the
numbers above were. The catalog does not guess them:

- whether it is instant, cast, channelled or passive (`ablCastingTime`,
  `ablChannelingTime` and `effGCD`, with `ablGlobalCooldownTime` beside them);
- its tooltip text, which is where an effect's shape is said in words;
- a healing or damage-over-time action's type number. The reader keeps every
  action a rank holds with all its parameters, and `tor ability <name>
  --actions` prints them, so one that heals is found by reading an ability
  that does, then named in `fmt_swtor::gom::known::ActionKinds`. Until then no
  action is claimed as a heal rather than read as damage;
- which standard-damage table key an attacker uses. The install's tables hold
  ten keys and no record says whose they are, so this is a setting
  (`data/combat/standard_keys.txt`, `$OPENHERO_STANDARD_KEYS`) instead of a
  constant, and `tor combat` prints every key at the levels abilities train
  at so one tooltip settles it.

The umbrella groups of `docs/DESIGN.md` §16 are filled in from these once they
are known, by our own classification of what the fields say — never by a
written list of abilities.

## Class, discipline and level come from the packages

An ability record does not name a class. The packages do. Each
`apc.<class>.base`, `apc.<class>.<advanced>.base` and
`apc.<class>.<advanced>.<discipline>` record holds `ablPackageAbilitiesList`, a
map from an ability's object id to an entry naming the level it is granted at.
`apc.….<discipline>_mods` holds the discipline path's tiers, and
`apc.<class>.<advanced>.utility` the utility pool.

`crates/swtor_world/examples/ability_map.rs` reads all of them and prints each
ability with the level it unlocks at, its record name and its name from the
English `str.abl` table. The walk runs in about six seconds. It is an example,
not part of the catalog: no engine code reads a class from a package yet on
this branch.

The field ids, the string-table trap, the checks made against the install and
the commands to reproduce all of it are in
[`ABILITY-PACKAGES.md`](ABILITY-PACKAGES.md), written for the ability reader
that comes next.

## Ours: the motion vocabulary

`data/abilities/motions.txt` (`play::motion`) is the one ability-adjacent file
that ships, and it holds no game content. It names the small set of body
motions abilities share — one overhead chop plays for a dozen abilities — so a
clip can be bound once and played by every ability that shares the motion.

- **The motions and what the body does** are our own design and our own words.
- **A motion's clip** comes from the player's install and is never shipped.
- **A motion is bound to an animation, once.** Each `abl.…` record carries the
  animation it plays, and one binding covers every ability that plays it, on
  both factions. `tor motions` groups your install's abilities by that field
  and prints the groups — animation, how many abilities play it, and the
  motion already bound to it — so the animation is chosen from what your files
  hold rather than typed from memory (`--all` lists each group's abilities,
  `--json` prints the same for a script).
- **A motion's abilities are then filled in from the install**, keyed by the
  id it gives each one, and are never written down. The shipped file binds no
  animation at all.
- **Your own motions file is read over the compiled one**, motion by motion: a
  motion it names replaces the shipped entry whole (its clip and animations),
  so a binding works without a rebuild. Put it at `$OPENHERO_MOTIONS`, or at
  `motions.txt` in OpenHero's settings folder (`$OPENHERO_SETTINGS`, else the
  platform's data folder). A broken file is reported and the compiled
  vocabulary is used for that run. `tor motions` and `tor ability` both read
  your file this way, so `tor ability` shows the motion an ability's animation
  is bound to.

Casts, channels and instants are properties of an ability, not the motion:
most motions can be used by any of the three, and the clip is what decides how
long it runs.

## Not in the repo

- No ability names, tooltips or effect lists.
- No boss or encounter mechanics, and no written "answers": a fight's
  mechanics are the abilities its units cast, which are in the install, and a
  strategy is not ours to copy from a guide.
- No companion roster or role kits: the roster is the install's own
  `npc.companion.*` records (`swtor_world::companions`, `tor companions`), and
  what a companion can do is the game's own ability data.
