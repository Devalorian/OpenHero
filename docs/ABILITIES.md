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

`tor ability <abl.…|short name|id>` prints all of it for one ability, and
`--json` prints the same numbers for a script or a diff between two patches.
Nothing is copied into the repo, and no test holds game data: the reader's
tests build their own records.

### Not identified yet

These are `[verify]` work against a real install, looked up by hand the way the
numbers above were. The catalog does not guess them:

- an ability's class and discipline;
- whether it is instant, cast, channelled or passive;
- its tooltip text, which is where an effect's shape is said in words;
- which standard-damage table key an attacker uses (already on the queue in
  `docs/DESIGN.md`).

The umbrella groups of `docs/DESIGN.md` §16 are filled in from these once they
are known, by our own classification of what the fields say — never by a
written list of abilities.

## Ours: the motion vocabulary

`data/abilities/motions.txt` (`play::motion`) is the one ability-adjacent file
that ships, and it holds no game content. It names the small set of body
motions abilities share — one overhead chop plays for a dozen abilities — so a
clip can be bound once and played by every ability that shares the motion.

- **The motions and what the body does** are our own design and our own words.
- **A motion's clip** comes from the player's install and is never shipped.
- **A motion's abilities** are the ids the install gives them: `abl.…` names,
  bound from your own files and hashed on load, so a motion is keyed by the id
  the install gives an ability rather than by a name typed from memory. The
  shipped file binds none. Mirror abilities on the other faction share the
  motion, so bind one side or both.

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
