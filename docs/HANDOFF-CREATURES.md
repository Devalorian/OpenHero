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

## Open problem 1: stretched NPCs in conversations

The user reported that Kira Carsen and Treek distort in conversations.
Both are reproduced with the ship demo:
`OPENHERO_DEMO_SHIP=1 OPENHERO_TALK_TO=kira_carsen` (or
`treek_rep_updated`), with a screenshot at frame 500.

### Treek (cause found)

Treek's look is body type `dwarf`, one part (`dwarf_ewok_a02.gr2`). The
viewer plays the `npc/dwarf` clips on `spec/dwarf_skeleton.gr2`.
`clip_fit_probe` shows that those clips do not fit that skeleton:

- the dwarf idle (`cc_stand_idle_1`) places the knees and ankles 34 cm from
  where the skeleton has them, on bones only 2 to 3 cm long at rest;
- it raises the root 70 cm, on a root whose rest offset is 5 cm.

The dwarf clips seem to carry human-sized bone positions. The game must
use only their turns, with the skeleton's own bone lengths. The planned
fix is to retarget a clip that does not fit its skeleton, once, when the
clip is loaded:

1. Check the fit when a clip is loaded: compare each driven bone's
   position at time 0 with the skeleton's rest position. Humanoid clips on
   their own skeleton are within about 1 cm, so they are left alone.
2. For a clip that does not fit, keep its turns, but replace every bone's
   position with the skeleton's rest position, except the root.
3. Scale the root's movement by the skeleton's hip height over the clip's
   hip height, measured once per folder from its idle.

The clips load in three places, and all three would need this:
`ClipBank::clip` in `viewer_bodies/src/driven.rs`, `body_type_set` and
`load_gesture_clip` in `viewer_bodies/src/lib.rs`.

### Kira (cause not found yet)

While Kira speaks in her own conversation, her head tilts back with the
chin up and the jaw open, and her neck looks stretched. The following were
measured and are not the cause:

- Her body type is bfn. Her gestures (`dl_2hand_04`,
  `cd_turn_180_normal_ccw_1`) come from `humanoid/bfnnew/` and fit her
  skeleton within about 1 cm.
- Her face keys (`bfn_base.fxa`, node 534) move each face bone by less
  than 1 mm and turn none by more than 17 degrees from rest.
- The conversation head turn (`head_look_angles`) is 0 for both her and
  the player in that scene.
- A gesture replaces the idle pose; it is not added on top of it.

The next test was about to run: one capture with the face animation off
and one with the gestures off, to see which of the two makes the stretch.
That needs two temporary switches around `face_keys` and the gesture
branch in the body pose system in `viewer_bodies/src/lib.rs`. The switches
were taken out again before the merge.

Two other leads are worth checking:

- the head-look turn is applied in the clip's own space, which faces the
  opposite way from the world, so an up or down tilt would come out
  reversed (it is 0 in this scene, so it does not explain this case);
- the player's preset still names bfn clips and the bfn skeleton
  (`data/defaults.txt`, `data/demo/ship.txt`). A saved character of
  another body type is dressed with its own set, as the log shows for the
  user's bmn character, but the preset lines should name no body type.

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
