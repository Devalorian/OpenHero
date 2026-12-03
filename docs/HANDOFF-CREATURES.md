# Handoff: stalls, body types and non-humanoids

This note records where the work stood when it paused on 2 December 2026.
It covers the first-combat stall fix, what was measured about each body
type's animations, and the two open problems: NPCs that stretch in
conversations, and non-humanoid NPCs.

## Done and merged

### First-combat and first-ability stalls

The game stalled for a moment the first time the player used an ability,
and for several seconds when combat first started.

- Animation clips load the first time a body needs them. Each clip read
  took about 83 ms, because every read opened and parsed its folder's
  whole bone-name library (`anim_library.mph`) again.
- A body that enters combat asks for about 45 clips at once: draws,
  sheathes, hurts, knockdowns, get-ups, 30 deaths and the combat moves.
  With several bodies in a fight, that added up to several seconds.
- `swtor_world::clips::network_names` now keeps each folder's library
  after the first read. A clip now reads in about 1 ms. In a measured
  fight, 170 clips took 68 ms in all, where they had taken about 14
  seconds.

### Enemy spawner stalls

Placing an enemy from the spawner stalled for 2.9 seconds.

- Finding a spot flooded the floor with up to 2,400 walk probes, and
  each probe is 45 capsule steps. It took about a second. The spawner now
  walks straight out from the player in 16 directions, the camera's own
  direction first, and takes the first spot that works. It takes about
  1 ms.
- Dressing the first enemy of a look takes about 1.6 seconds, almost all
  of it decoding that look's textures. Later enemies of the same look take
  about 0.2 seconds. Moving the decoding to a background thread would
  remove the rest of the stall; that is not done.

### Measuring stalls

`OPENHERO_HITCHES=1` logs every clip read with its time, every frame that
took longer than 40 ms, and the time of each step of a spawn. The two long
frames at start-up (about 13 and 7 to 12 seconds) are area loading behind
the loading screen, not combat.

### Probe tools

Three example programs in `crates/swtor_world/examples` answer questions
about body types without opening a window:

- `body_types_probe [extra body types]` lists every animation folder the
  install's animation lists name, with its clip count, and checks which
  body types have a skeleton.
- `clip_fit_probe <skeleton> <clip query>...` compares each clip track's
  position at time 0 with the skeleton's rest position, and lists the bones
  that are furthest off. A clip made for the skeleton is within about
  1 cm.
- `face_fit_probe <skeleton> <conversation> <node> <body type> <class>`
  compares a spoken line's face keys with the skeleton's face bones, in
  turn and in place.

Build them with
`cargo build --release -p swtor_world --example <name>` inside the
`kjk-dev` container, as for every other build.

## What the data says about body types

- All eight humanoid body types (bfa, bfb, bfn, bfs, bma, bmf, bmn, bms)
  have their own skeleton (`spec/<type>new_skeleton.gr2`) and their own
  clip folder (`humanoid/<type>new/`). The folders hold between 4,283 and
  5,990 clips. bfn holds 5,160 and bfs 4,514, so the smaller folders lack
  some clips that bfn has.
- The install's animation lists name only 28 non-humanoid folders:
  - 18 creature folders, such as acklay, rakghoul, rancor and wampa,
    with 31 to 105 clips each;
  - 6 droid folders: battle, battle_warbot_rakata_boss,
    battledroidboss, protocol, walker and walkerhw;
  - 4 NPC species folders: dwarf, eshka, geonosian and ithorian, each
    with about 4,250 clips, the size of a humanoid folder.
- The astromech has a skeleton (`spec/astromech_skeleton.gr2`) but no clip
  folder in those lists. The probe droid has neither; the spawner refuses
  it with "no idle clip under probe/". The animation lists we read are
  therefore not the whole set of creature animations. Finding where the
  rest are named is the first step for non-humanoids.

## Fixed: stretched NPCs in conversations

The user reported that Kira Carsen and Treek distort in conversations. Both
had the same cause, and both are fixed on the branch `stretch-fix`
(3 December 2026).

### The cause

Many clips in the install carry bone positions made for a bigger
skeleton than the one they play on. The viewer used the clip's positions
for every bone, so the body took on the clip's bone lengths.

`clip_fit_probe <skeleton> --folder <animation folder>` measures a whole
folder. On the 2026 install:

- In `npc/dwarf`, 3,877 of 4,317 clips do not fit the dwarf skeleton. Their
  legs are 2.30 times the dwarf's, so they are human clips. 440 clips were
  made for the dwarf, such as `mv_walk_forward`. The idle
  `cc_stand_idle_1` is one of the human ones, which is why Treek stood on
  stretched legs about twice his height.
- In `humanoid/bfnnew`, 2,099 of 5,160 clips do not fit the bfn skeleton.
  They are about 1.2 times longer in the shoulders and arms and 3% longer in
  the legs, which looks like the male skeleton's lengths. Kira's
  conversation gesture `dl_2hand_04` is one of them. Her neck and head sat
  too high above her collar.
- In `humanoid/bmnnew`, 5,956 of 5,990 clips fit.

So the game must play a clip's turns on the skeleton's own bone lengths.

### The fix

`swtor_world::retarget` measures a clip against its skeleton when the clip
loads. A clip fits when no more than 20% of the bones it drives sit more
than 2 cm from their rest offset. A clip that does not fit keeps its
turns. Each bone goes to the skeleton's rest offset, and keeps its own
movement through the clip, scaled down. The hip bone (`Root`) is scaled as a
whole, so its height fits the skeleton and a crouch stays a crouch. The
scale is the leg's length from the hip to `LeftAnkle` in the clip over the
skeleton's. A skeleton without that chain uses the off bones' summed
lengths instead.

The viewer calls it in the four places it loads clips: `ClipBank::clip`
in `viewer_bodies/src/driven.rs`, and `body_type_set`, `load_gesture_clip`
and the player's preset clips in `viewer_bodies/src/lib.rs`.

Checked with the ship demo at frame 500
(`OPENHERO_DEMO_SHIP=1 OPENHERO_TALK_TO=treek_rep_updated` or
`kira_carsen`), against the release build of 2 December. Treek stands at
an Ewok's height and the camera frames his face. Kira's neck and head sit
at their normal height. The user has not looked at it in a window yet.

Still worth checking: whether any clip's own bone movement (not its rest
lengths) was meant to stretch, such as a squash in a creature's attack.

## Open problem 2: non-humanoid NPCs and enemies

Not started beyond the measurements above. The spawner refuses any enemy
that cannot be dressed, and the log says so. Planned order:

1. Find where the install names the creature and droid clips that the
   animation lists do not, starting with the astromech (it has a skeleton
   and no clips in the lists) and the probe droid.
2. Dress one droid and one creature: a whole-body model on its own
   skeleton, idling.
3. Give them their movement and combat clips through the same driver the
   humanoids use. Their folders name clips differently (for example
   `po_crate_sit_idle_01` and `cc_stand_idle_1` in the dwarf folder), so
   the clip roles need a per-folder table.

Step 4 of the data-driven abilities, reading the animation networks, ties
in here: the networks are what pick a body's clip for each action, and
creatures depend on them more than humanoids.
