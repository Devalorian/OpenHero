# Abilities

Every combat ability of the eight classes, what it does mechanically, and what
the character's body actually does when it fires. Written as a reference for
matching the game's animation clips to abilities in the sim.

## How to read this

- **Effect** is the tooltip, compressed: damage, control, resources, durations.
  It is the 5.x-7.x wording; later patches retune numbers, so treat magnitudes
  as illustrative and the shape of the effect as the fact.
- **Animation** is what you see on screen: the stance, the limb that moves, the
  weapon arc, what the effect looks like leaving the character. It is written
  from the game, not from the files, so it is a description to match clips
  against rather than data. Body type changes reach and follow-through, and
  dual-wield abilities read differently with a single blade (the off-hand
  strike is simply missing).
- **Names** are given Republic first, Imperial second, when the two factions
  have mirrored abilities. Mirrors are the same ability with a different name
  and colour: they share the animation, so the pair is listed once.
- **Not listed**: passive discipline trees, utility rows, and the many
  rank-up perks. Only abilities with a button and an animation are covered,
  plus the passives that define a discipline's rotation.
- Where an ability *replaces* another, it is noted; the replaced ability no
  longer exists for that discipline.
- The machine-readable form of this list is `data/abilities/catalog.txt`
  (parsed by `play::catalog`), with the shared body motions and their clip
  slots in `data/abilities/motions.txt`. Keep the two in step with this page: it
  explains, they are what the code reads.

## Jedi Knight

Class kit, shared by Guardian and Sentinel. Mirrors are Sith Warrior.

| Ability | Effect | Animation |
|---|---|---|
| Strike / Assault | Weapon damage, builds 2 Focus. Basic builder. | Three quick alternating diagonal chops from a two-handed guard, feet planted, no step. |
| Slash / Vicious Slash | Moderate weapon damage, costs 2 Focus. | One horizontal cut across the body with a short step in; saber ends low on the far side. |
| Blade Barrage / Ravage | A series of lightsaber strikes; the Knight's long channel. | Roots in place and delivers four rapid overhead and diagonal chops, ending in a held low follow-through. |
| Blade Storm / Force Scream | Kinetic wave at range; stuns weak and standard for 4 s. | Off hand thrusts forward while the saber is swept back; a ripple of Force crosses the gap. The Sith version is the same gesture behind a scream. |
| Force Sweep / Smash | Kinetic damage to up to 8 enemies within 5 m; stuns weak and standard 2 s. | Small hop, then drives the saber point-first into the ground; a ring shockwave rolls outward. |
| Cyclone Slash / Sweeping Slash | Weapon damage to 8 enemies in front, 5 m. | Full turn on the spot with the saber held straight out at waist height, arm locked. |
| Dispatch / Vicious Throw | Saber throw, energy damage; only at or below 30% health. | Hurls the saber end over end, off hand extended; the blade returns to the hand on the recovery. |
| Force Leap / Force Charge | Jumps 10-30 m to the target, weapon damage, immobilizes 2 s, interrupts, builds 3 Focus. | Deep crouch, high arcing leap, lands with the saber driven down and forward; the target staggers back a step. |
| Force Kick / Disruption | Interrupt, locks the ability for 4 s. | Snap kick into the target's midsection. The Sith animation is a shoulder-first barge. |
| Force Stasis / Force Choke | Channel: stuns 4 s, kinetic damage, 3 Focus over the duration; may be channelled while moving. | Saber drops to the side and the free hand closes into a claw; the target is held and lifted, twitching. Can be held while strafing. |
| Saber Ward | +50% melee and ranged defence, absorbs 25% of Force and tech damage, 12 s. | Saber brought up vertically in front of the face, off hand braced against the blade; a blue shimmer sits on the guard. |
| Awe / Intimidating Roar | Incapacitates up to 8 nearby enemies for 6 s; damage breaks it. | Arms flung wide, head back, chest out. The Knight pushes both palms out; the Sith roars. |
| Resolute / Unleash | Purges incapacitating and movement-impairing effects. | Sharp shrug and outward sweep of both arms with a white-red flash. |
| Blade Blitz / Mad Dash | Rushes 20 m forward, damages enemies in the path, +100% defence while moving. | Low forward dash with the saber trailing behind, torso almost horizontal. |
| Force Might / Unnatural Might | 60-minute group buff to bonus damage and healing. | Brief salute: saber raised, then lowered, with a soft pulse. |
| Heroic Moment | Restores 2% max health every 3 s for 60 s; needs an active companion. | Fist clenched against the chest, head down, then a flare of light. |
| Shii-Cho Form | Passive: +3% damage dealt, -3% damage taken. | No animation; the idle stance changes very slightly. |

### Jedi Guardian

| Ability | Effect | Animation |
|---|---|---|
| Sundering Strike / Sundering Assault | Builds 5 Focus, weapon damage, -20% armour for 45 s. | Heavy two-handed downward chop that ends with the saber scraping the ground; sparks off the impact point. |
| Warding Strike / Aegis Assault | Defense only, replaces Sundering Strike: +3% damage reduction 20 s, 6 Focus, light damage. | Two short chops followed by a shoulder-squared guard, saber held across the chest. |
| Guardian Slash / Crushing Blow | Defense only: heavy damage, enables Riposte, impairs the target (-5% Force/tech damage) 45 s, splashes to 7 more enemies while Warding Strike is up, knocks down weak and standard. | Long overhead wind-up with both hands, then a full-body smash; the ground cracks under the target and the shock carries to nearby enemies. |
| Hilt Bash / Backhand | Stun 4 s, high threat. | Swings the hilt or gauntlet across the target's jaw; the head snaps aside. |
| Warding Call / Invincible | -40% damage taken for 10 s. | Plants the saber point-down and raises the free hand; a dome of light forms and closes over the Knight. |
| Force Push | Kinetic damage, knockback, knockdown 2 s; finishes Force Leap's cooldown. | Both palms thrust forward from the chest; the target is thrown back and lands flat. |
| Saber Throw | Throws the main-hand saber, builds 3 Focus. | Overhand throw; the blade spins out, strikes, and snaps back to the hand. |
| Freezing Force | Elemental damage to 8 enemies within 8 m, -50% movement for 8 s. | Saber swept low across the ground; a ring of frost spreads from the feet. |
| Guardian Leap / Intercede | Leaps to a friendly target, lowers their threat, -20% damage taken for 6 s. | Sprints a step and leaps, landing beside the ally in a braced guard. |
| Challenging Call | AoE taunt within 15 m (Soresu Form), otherwise threat drop. | Saber raised overhead, shout, a shock ring leaves the body. |
| Taunt | Single-target taunt, 6 s. | Saber pointed at the target, then a small beckoning flick. |
| Enure | +30% maximum health for 10 s, lost when it ends. | Both fists clenched at the sides, red aura crawling up the arms. |
| Focused Defense | 12 charges: each hit taken heals; usable while controlled, not above 70% health. | Hilt pressed to the chest, free hand over it, steady glow. |
| Riposte | Counterattack after a defended hit or a parried attack; cannot miss. | A short deflecting flick that turns into a cut across the target's guard. |
| Guard | Redirects a share of damage from a guarded ally, reduces their threat. | Free hand extended toward the ally with a tether of light. |
| Saber Reflect | Reflects direct single-target ranged, Force and tech attacks for 3 s. | Saber held horizontally above the head in a two-handed block; the blade flares white on each reflect. |
| Combat Focus | Instantly builds 6 Focus. | Brief centring stance, saber lowered, blue flare at the hands. |
| Focused Striking | Passive: shortens Sundering/Warding Strike cooldowns and adds Focus. | — |
| Visionary | Passive: 1 Focus when attacked, once per 6 s. | — |
| Blade Turning | Passive: the first 2 s of Saber Ward give 100% melee/ranged defence. | — |

### Guardian disciplines

**Defense** — the tank discipline. Its actives are the four already listed
above: Warding Strike (builder), Guardian Slash (spender and debuff), Hilt Bash
(stun) and Warding Call (cooldown).

**Vigilance** — burn damage on a single blade.

| Ability | Effect | Animation |
|---|---|---|
| Overhead Slash | Acrobatic attack, heavy weapon damage. | Steps in and brings the saber down in a big overhead arc, almost a small vault. |
| Plasma Brand | Instant elemental damage plus a 12 s burn. | Drags the free hand along the blade and strikes; the saber is sheathed in fire and the wound keeps burning. |
| Vigilant Thrust | Replaces Force Sweep: thrusts the weapon into the ground, energy damage to 8 in 5 m, stuns weak and standard 3 s. | Drives the saber point-first into the floor; a shockwave rolls out. |
| Whirling Blade | Replaces Dispatch: saber thrown at a low-health target, -50% movement 3 s. | Hurls the saber spinning low; it comes back to the hand. |

**Focus** — Force burst, shared actives with Concentration Sentinel.

| Ability | Effect | Animation |
|---|---|---|
| Concentrated Slice | Heavy weapon damage. | Long two-handed diagonal slice with a deep lunge. |
| Zealous Leap | Leaps to the target, immobilizes 1 s; usable while immobilized. | Short flat leap, saber already swinging. |
| Focused Burst | Kinetic Force blast. | Both hands punched forward together, a fist of Force. |
| Force Exhaustion | Slow from 50% to 5% over 3 s, damage each second, then a crush hit. | Hand closes and drags down; the target is bent, then slammed. |

### Jedi Sentinel

| Ability | Effect | Animation |
|---|---|---|
| Zealous Strike / Battering Assault | Multiple strikes with both sabers, builds 6 Focus. | Alternating cross-cuts from both hands, four beats, ending in a wide stance. |
| Twin Saber Throw / Dual Saber Throw | Throws both sabers in a line, damaging up to 8 enemies to 30 m, -50% movement 6 s. | Throws the main hand, then the off hand a beat later; both spin back and are caught together. |
| Zen / Berserk | Spends 30 Centering; effect depends on form — Focus, burn crits, or 30% alacrity for 6 charges. | Sabers crossed in front of the chest, then flung apart with a burst of light; the stance changes with the form. |
| Transcendence / Predation | Spends 30 Centering: group +50% movement, +10% defence for 10 s. | Saber raised, head up, a speed aura washing out over the group. |
| Inspiration / Bloodthirst | Spends 30 Centering: group +10% damage and healing for 10 s. | Both sabers thrust overhead; a column of light, then a ring over nearby allies. |
| Valorous Call / Frenzy | Instantly builds 30 Centering. | Fast saber flourish and a shout, weight dropping into the stance. |
| Rebuke / Cloak of Pain | -20% damage taken, retaliates against attackers, refreshed when hit, 30 s cap. | Sabers held wide and low, body open; energy crackles along both blades. |
| Pacify / Obfuscate | -90% melee and ranged accuracy for 6 s; off the global cooldown. | Hand swept across the target's face, or a fistful of grit thrown at the eyes. |
| Leg Slash / Crippling Slash | Weapon damage, -50% movement and -20% healing for 10 s. | Low slash across the back of the legs, saber kept below the hip. |
| Force Camouflage | 4 s: hard to detect, -50% damage, immune to control, +30% speed; breaks on direct damage. | Drops into a crouch and fades to a translucent shimmer. |
| Guarded by the Force / Undying Rage | -99% damage taken for 4 s. | Sabers crossed in front of the face, a golden shell snapping on. |
| Centering | Passive: builds from Focus-spending attacks and kills; 30 stacks enables Zen, Transcendence, Inspiration. | — |
| Focused Slash | Passive: several attacks refund Focus; Zealous Strike applies Beat Down. | — |
| Dual Wield | Passive: may use two one-handed weapons. | — |

### Sentinel disciplines

**Watchman** — burn damage that heals the group.

| Ability | Effect | Animation |
|---|---|---|
| Cauterize | Weapon damage plus a 9 s elemental burn; needs two sabers. | Overhead two-saber slash; the wound stays lit, and the target smoulders for the duration. |
| Force Melt | Builds 3 Focus, applies a 9 s burn. | Free hand pushed toward the target, palm open; the target's armour glows and blisters. |
| Overload Saber | 15 s: the next 3 melee attacks apply a 6 s burn, stacking 3 times. | Crosses both sabers, drags the free hand along the blades; energy crawls up the edges. |
| Merciless Slash | Both sabers, weapon damage; each use shortens its own cooldown. | Small leap into a double overhead chop, both blades landing together. |
| Zen | Converts Centering: burn crits +100%, burn ticks heal the group. | Sabers held out to the sides, then a slow rise; the blades pulse with each tick. |

**Combat** — Ataru Form, burst inside Precision.

| Ability | Effect | Animation |
|---|---|---|
| Precision / Ferocity | Two stacks: attacks ignore 100% of armour. | Quick flourish, both sabers snapping up; the blades brighten and hum. |
| Blade Rush / Massacre | Both weapons, triggers an extra Ataru strike. | Lunging double slash, one blade leading, the off hand following through. |
| Lance / Gore | Both sabers speared forward, weapon damage, hinders 1.5 s (no charges or escapes). | Steps in and drives both blades forward into the target, holding them there a beat. |
| Clashing Blast / Devastating Blast | Force blast at 10 m; stuns weak and standard for 5 s. | Saber pulled back, then a compressed blast of Force thrown off the blade. |

**Concentration** — Force burst and Shii-Cho.

| Ability | Effect | Animation |
|---|---|---|
| Concentrated Slice | Heavy weapon damage, both weapons if dual wielding. | Long two-handed diagonal slice from shoulder to hip, deep lunge. |
| Zealous Leap | Leaps to the target, weapon damage, immobilizes 1 s; usable while immobilized. | Short, flat leap with the saber already swinging before landing. |
| Focused Burst / Raging Burst | Kinetic blast of Force energy. | Both hands drawn back, then punched forward together; a fist-shaped wave of Force. |
| Force Exhaustion / Force Crush | Slows the target from 50% to 5% over 3 s, damage each second, then a crush hit. | Hand closes slowly into a fist and drags downward; the target is bent and then slammed. |

## Sith Warrior

Mirror of the Jedi Knight: the same kit, effects and animations with Imperial
names. Only the differences are repeated here; each row names the Jedi
equivalent in brackets where the two diverge in wording.

Class kit (Juggernaut and Marauder): Assault (Strike), Vicious Slash (Slash),
Ravage (Blade Barrage), Force Scream (Blade Storm), Smash (Force Sweep),
Sweeping Slash (Cyclone Slash), Vicious Throw (Dispatch), Force Charge (Force
Leap), Disruption (Force Kick), Force Choke (Force Stasis), Saber Ward, Awe's
mirror Intimidating Roar, Unleash (Resolute), Mad Dash (Blade Blitz), Unnatural
Might (Force Might), Heroic Moment, Shii-Cho Form. Animations are the Knight's,
with the Sith variants noted there (shoulder barge for Disruption, a scream for
Force Scream, a roar for Intimidating Roar).

### Sith Juggernaut

Mirror of the Guardian. Same animations; Sith naming.

| Ability | Effect | Animation |
|---|---|---|
| Sundering Assault (Sundering Strike) | 5 rage, -20% armour 45 s. | Two-handed downward chop, sparks on impact. |
| Aegis Assault (Warding Strike) | Immortal only, replaces Sundering Assault: +3% damage reduction 20 s, 6 rage, light damage. | Short chops into a squared guard. |
| Crushing Blow (Guardian Slash) | Immortal only: heavy damage, enables Retaliation, impairs 45 s, splashes while Aegis Assault is up, knocks down weak and standard. | Overhead two-handed smash; the ground cracks and the shock carries. |
| Backhand (Hilt Bash) | Stun 4 s, high threat. | Gauntleted backhand across the jaw. |
| Invincible (Warding Call) | -40% damage taken 10 s. | Saber point-down, free hand up, dome of light closes. |
| Force Push | Damage, knockback, knockdown 2 s; resets Force Charge. | Both palms thrust forward. |
| Saber Throw | Saber thrown, 3 rage. | Overhand throw, blade spins back to the hand. |
| Freezing Force | AoE elemental damage, -50% movement 8 s. | Saber swept low, frost ring. |
| Intercede (Guardian Leap) | Leap to an ally, -threat, -20% damage 6 s. | Leap landing beside the ally in a guard. |
| Taunt | Single-target taunt 6 s. | Saber pointed, then a beckoning flick. |
| Enrage (Combat Focus) | Instantly builds 6 rage. | Brief centring stance with a red flare. |
| Endure Pain (Enure) | +30% maximum health for 10 s, lost when it ends. | Both fists clenched at the sides, red aura crawling up the arms. |
| Focused Defense | 12 charges: each hit taken heals; usable while controlled, not above 70% health. | Hilt pressed to the chest, free hand over it, steady glow. |
| Guard | Redirects damage from an ally, lowers their threat. | Free hand out, tether of light. |
| Saber Reflect | Reflects direct single-target ranged, Force and tech attacks 3 s. | Saber horizontal overhead, white flare on each reflect. |
| Endless Rage (Visionary) | Passive: 1 rage when attacked, once per 6 s. | — |
| Raging Assault (Focused Striking) | Passive: shorter Sundering/Aegis Assault cooldowns, more rage. | — |

**Immortal** — the tank discipline.

| Ability | Effect | Animation |
|---|---|---|
| Aegis Assault | See above; the rotation's builder. | Chops into guard. |
| Crushing Blow | See above; the rotation's spender. | Overhead smash. |
| Backhand | Stun and threat. | Backhand across the jaw. |
| Invincible | 40% damage reduction 10 s. | Saber planted, dome of light. |

**Vengeance** — bleed-and-strike damage.

| Ability | Effect | Animation |
|---|---|---|
| Impale | Heavy weapon damage, single target. | Two-handed thrust driven into the target's chest, held a beat. |
| Shatter | Instant internal damage plus 12 s bleed. | Saber raised and brought down with both hands; the target's armour buckles and leaks dark light. |
| Vengeful Slam | Replaces Smash: shockwave, 8 targets in 5 m, stuns weak and standard 3 s. | Weapon slammed point-first into the ground, ring of Force. |
| Hew | Replaces Vicious Throw: saber throw, -50% movement 3 s, only at or below 30% health. | Hurls the saber; it returns low and fast. |

**Rage** — Force-heavy burst, shared actives with Fury Marauder.

| Ability | Effect | Animation |
|---|---|---|
| Furious Strike | Heavy weapon damage. | Wide two-handed swing with a full body turn. |
| Force Crush | Slow from 50% to 5% over 3 s, damage each second, then a crush hit. | Hand closes and drags down; the target is bent, then slammed. |
| Raging Burst | Kinetic Force blast. | Both hands punched forward, a fist of Force. |
| Obliterate | Jumps to the target, weapon damage, immobilizes 1 s; usable while immobilized. | Short flat leap, saber already swinging. |

### Sith Marauder

Mirror of the Sentinel. Same animations; Sith naming.

| Ability | Effect | Animation |
|---|---|---|
| Battering Assault (Zealous Strike) | Multiple strikes with both sabers, 6 rage. | Alternating cross-cuts, four beats. |
| Dual Saber Throw (Twin Saber Throw) | Both sabers thrown in a line, 8 enemies to 30 m, -50% movement 6 s. | Two throws a beat apart, both caught together. |
| Berserk (Zen) | Spends 30 Fury; form-dependent (rage, bleed crits, or 30% alacrity). | Sabers crossed, then flung apart in a burst of light. |
| Predation (Transcendence) | Group +50% movement, +10% defence 10 s. | Saber raised, speed aura over the group. |
| Bloodthirst (Inspiration) | Group +10% damage and healing 10 s. | Sabers overhead, column of light. |
| Frenzy (Valorous Call) | Instantly builds 30 Fury. | Saber flourish and a shout. |
| Cloak of Pain (Rebuke) | -20% damage, retaliates, refreshes when hit. | Sabers wide and low, energy crackling. |
| Obfuscate (Pacify) | -90% accuracy 6 s, off the global cooldown. | Hand across the target's eyes. |
| Crippling Slash (Leg Slash) | -50% movement, -20% healing 10 s. | Low slash behind the knee. |
| Force Camouflage | 4 s stealth-ish, -50% damage, +30% speed. | Crouch and fade to a shimmer. |
| Undying Rage (Guarded by the Force) | -99% damage 4 s. | Sabers crossed at the face, golden shell. |
| Fury | Passive: builds from rage-spending attacks and kills; 30 enables Berserk, Predation, Bloodthirst. | — |
| Enraged Slash (Focused Slash) | Passive: refunds rage, applies Beat Down. | — |
| Dual Wield | Passive: two one-handed weapons. | — |

**Annihilation** — bleeds that heal the group.

| Ability | Effect | Animation |
|---|---|---|
| Annihilate | Both sabers, weapon damage; shortens its own cooldown. | Double overhead chop with a small leap. |
| Rupture | Weapon damage plus 9 s internal bleed. | Stabbing thrust with both blades, twisted on entry. |
| Force Rend | Builds 3 rage, applies a 9 s bleed. | Free hand pushed forward; dark Force tears at the target. |
| Deadly Saber | 15 s: next 3 melee attacks bleed, stacking 3 times. | Drags the free hand along both blades; red energy runs up the edges. |
| Berserk | Converts Fury: bleed crits +100%, bleed ticks heal the group. | Sabers out to the sides, slow rise, pulse with each tick. |

**Carnage** — Ataru Form burst.

| Ability | Effect | Animation |
|---|---|---|
| Massacre | Both weapons, extra Ataru strike; replaces Vicious Slash. | Lunging double slash, off hand following through. |
| Gore | Both sabers driven forward, hinders 1.5 s. | Steps in, both blades speared into the target and held. |
| Ferocity | Armour penetration +100% for 3 s. | Quick flourish, blades snapping up and brightening. |
| Devastating Blast (Clashing Blast) | Force blast, stuns weak and standard 5 s; replaces Force Scream. | Compressed blast thrown off the saber. |

**Fury** — Force burst, shared actives with Rage Juggernaut.

| Ability | Effect | Animation |
|---|---|---|
| Furious Strike | Heavy weapon damage. | Wide two-handed swing with a full turn. |
| Force Crush | Slow then crush, damage each second. | Hand closes and drags down. |
| Raging Burst | Kinetic Force blast. | Both hands punched forward. |
| Obliterate | Leap to the target, immobilize 1 s. | Short flat leap, saber already moving. |

## Jedi Consular

Class kit, shared by Sage and Shadow. Mirrors are Sith Inquisitor. The Consular
is the first class whose basic attack is a double-bladed weapon; with a
single-blade saber the same animations play with one blade instead.

| Ability | Effect | Animation |
|---|---|---|
| Saber Strike | Weapon damage across a flurry of 3 melee attacks. | Three quick cuts, wrist-led; with a double-blade the staff is twirled between hits. |
| Project | Throws debris at the target, kinetic damage; stuns weak and standard 0.5 s. | Flick of the free hand; chunks of rock and floor tear up and fly at the target. |
| Force Wave | Kinetic damage, knocks back up to 8 enemies in a 15 m cone; knocks down weak and standard 3 s. | Two-handed push from the chest, arms straightening; a wide arc of Force rolls out and the targets leave their feet. |
| Force Lift | Cast: lifts the target helplessly for up to 8 s; heals non-weak targets; damage breaks it. | Hand rises palm-up; the target floats and turns slowly in the air, limbs limp. |
| Force Slow | Kinetic damage, -50% movement 6 s. | Hand pressed downward; mist gathers around the target's legs. |
| Force Stun | Kinetic damage, stun 4 s. | Short, sharp jab of the hand; the target convulses and sags. |
| Mind Snap | Interrupt, 4 s lockout. | A cutting gesture across the air, a small snap of light. |
| Force Valor | 60-minute group buff: +5% Mastery, +10% internal/elemental reduction. | Brief meditation: hands together at the chest, then a soft pulse outward. |
| Force Speed | +150% movement for 2 s; does not break stealth. | Body blurs forward with streaks trailing, feet barely touching. |
| Force of Will | Purges incapacitating and movement-impairing effects. | Arms flung out, white burst, stance reset. |
| Heroic Moment | 2% max health every 3 s for 60 s; needs a companion. | Fist to chest, flare of light. |

### Jedi Sage

| Ability | Effect | Animation |
|---|---|---|
| Weaken Mind | Internal damage over 18 s. | Points two fingers at the target; dark mist settles and keeps eating at it. |
| Cloud Mind | Lowers threat. | Fingers to the temple, then a flick outward; the Sage shimmers and fades slightly. |
| Force Mend | Self-heal, instant. | Palm pressed over the chest, quick green glow. |
| Telekinetic Throw | Channel: kinetic damage, 40 Force over the channel; -50% movement, immobilizes weak and standard. | Both hands forward, palms out; a continuous stream of pebbles and debris hammers the target, which is pinned in place. |
| Mental Alacrity | +20% alacrity, immune to pushback and interrupts, 10 s. | Hands brought together, then a sharp pulse; the casting pose speeds up visibly. |
| Mind Crush | Cast: instant kinetic damage plus 6 s damage. | Hand opens then clenches into a fist; a purple cloud forms around the target and squeezes. |
| Forcequake | Channel at a ground target: 60 Force, energy damage to 8 targets in 8 m, 33% stun chance each second on weak and standard. | Both arms raised overhead; the ground at the target point buckles and erupts in repeated shocks. |
| Vindicate | Restores 40 Force; makes the Sage Weary (slower regen). | Hands drawn in to the chest, light pulled out of the air into the body. |
| Rescue | Lowers an ally's threat and pulls them to the Sage. | Arm extended; the ally is yanked through the air and set down beside the Sage. |
| Rejuvenate | Instant heal plus a 9 s heal-over-time. | Small circular pass of the hand over the ally, green shimmer clinging after. |
| Disturbance | Cast: kinetic damage. | One-handed push from the shoulder; a bolt of compressed air and grit. |
| Force Barrier | Channel: immune to control, damage and debuffs; builds Enduring Bastion shield when it ends. | Arms crossed over the chest, chin down; a blue sphere seals the Sage inside. |
| Force Empowerment | Group +10% Mastery, Endurance, Presence for 10 s. | Both arms raised; a ring of light passes over nearby allies. |
| Phase Walk | Marks the current spot for 10 min; reactivating returns the Sage to it. | Presses a hand to the ground to set the mark; on return, the body dissolves into light and reforms at the mark. |
| Restoration | Cleanses 2 mental or Force effects from an ally. | Brush of the hand over the ally, sparkles falling away. |
| Force Armor | 30 s absorb shield on an ally; can't be reapplied for 20 s. | Hands trace a circle; a bubble forms and seals around the target. |
| Benevolence | Cast: direct heal. | Two-handed cast, beam of light from the palms to the ally. |

**Seer** — healing.

| Ability | Effect | Animation |
|---|---|---|
| Deliverance | Cast: large direct heal. | Both hands forward, a broad beam of white-green light. |
| Healing Trance | Channel: heal over the channel, 60 Force. | Hands held steady, continuous stream; the Sage leans back slightly as it runs. |
| Salvation | Cast at a ground target: heal-over-time to 8 allies in 8 m, 10 s. | Hands raised then lowered; a circle of light spreads on the floor and pulses. |
| Wandering Mend | A mending Force that heals on the next damage taken, then jumps to another ally (up to 4). | A mote of light placed on the ally with a tap; it hops to the next ally when it fires. |

**Telekinetics** — burst casting.

| Ability | Effect | Animation |
|---|---|---|
| Telekinetic Gust | Quick kinetic damage; shortens the next Mind Crush's cast. | A flicked jab of the hand, a small pressure wave. |
| Telekinetic Burst | Replaces Disturbance: cast, kinetic damage, -30% movement 3 s. | Bigger two-handed push, visible distortion of the air. |
| Telekinetic Wave | Cast: kinetic damage to 8 targets within 8 m of the primary. | Arms swept wide; a wave of force rolls outward from the point of impact. |
| Turbulence | Cast: internal damage, always crits targets with Weaken Mind. | Hands drawn apart and snapped together; the target is shaken and folded. |

**Balance** — Force damage over time and self-healing.

| Ability | Effect | Animation |
|---|---|---|
| Vanquish | Replaces Mind Crush: instant kinetic damage, 6 s damage, Vulnerable (+5% Force damage taken) 45 s. | Fist closed and pulled down; purple cloud crushes the target. |
| Sever Force | Internal damage over 18 s, immobilizes 2 s (once per 9 s). | Hand pressed flat toward the target; the target freezes, then withers. |
| Force Serenity | Cast: internal damage, heals the Sage for 50% of it. | One hand out, one hand drawing back to the chest; a thread of light runs back into the Sage. |
| Force in Balance | Internal damage to 8 targets in 5 m, heals the Sage 10% of damage dealt. | Hands pushed down; a pool of Force spreads on the floor and drains the enemies standing in it. |

### Jedi Shadow

Stealth and a double-bladed saber. Most abilities require the double-blade or
electrostaff.

| Ability | Effect | Animation |
|---|---|---|
| Stealth | Out of combat: stealth level +15, movement 85%, breaks on attack. | Drops into a low crouch and fades to a translucent outline. |
| Force Cloak | Leaves combat and stealthed; 10 s near-undetectable. | Body dissolves upward in a shimmer, leaving a faint outline. |
| Shadow Stride | Moves to the enemy target, +75% movement 3 s; doesn't break stealth. | Blur-step across the gap, arriving already turned into the target. |
| Spinning Kick | Stealth only: kinetic damage, stun 2 s, knocks down weak and standard. | Spinning low kick into the target's midsection. |
| Spinning Strike | Weapon damage; only at or below 30% health. | Full-body turn into a two-handed cut with the double-blade. |
| Double Strike | Two hits, weapon damage each. | Two short thrusts, one high, one low, staff snapped back between. |
| Whirling Blow | Weapon damage to 8 targets within 5 m. | Spins the double-blade in a flat full circle around the body at chest height. |
| Deflection | +50% melee and ranged defence 12 s. | Staff held vertically in both hands, a deflect shimmer on the shaft. |
| Force Breach | Effect depends on the active technique: AoE threat, an 18 s Force burn, or a burst of Breaching Shadow. | Slams the staff's tip into the target or the ground; the effect blooms from the point of contact. |
| Shadow Strike | Weapon damage, from behind only. | Steps in behind and drives the blade up through the target's back. |
| Mind Control | Single-target taunt. | Beckoning gesture, a thread of Force to the target. |
| Mass Mind Control | AoE taunt, or a threat drop without Combat Technique. | Both arms spread, a wave of influence through the crowd. |
| Mind Maze | Stealth, out of combat: incapacitates 60 s, one target, not droids. | A slow pass of the hand; the target stands blankly. |
| Resilience | Purges removable effects, +200% resist to Force and tech 3 s. | Brief white shell, staff held across the body. |
| Force Technique | Passive: melee attacks have a 50% chance to add energy damage. | The staff's blade glows; small sparks on each hit. |
| Shadow's Training | Passive: +3% Endurance; Saber Strike restores 1 Force. | — |
| Force Synergy | Passive: Force crits give +5% melee crit for 10 s. | — |

**Kinetic Combat** — tank.

| Ability | Effect | Animation |
|---|---|---|
| Force Pull | Pulls the target to the Shadow, high threat. | Hand snapped back toward the chest; the target is dragged across the floor. |
| Kinetic Ward | 15 charges: +15% shield chance for 20 s, one charge per shield. | Free hand out, a layered shimmer of plates around the body. |
| Slow Time | Kinetic damage to 8 targets, -30% movement 10 s, Weakness (-5% melee/ranged damage) 45 s, high threat. | Both hands pushed down; a dome of slowed light settles over the area. |
| Force Breach | Combat Technique: AoE internal damage, high threat. | Staff tip driven into the ground; a shock ring. |
| Cascading Debris | Channel: 40 Force, damage, -50% movement, stuns weak and standard; may move while channelling. | One hand out, debris streaming; the Shadow can strafe while the staff is planted. |

**Infiltration** — stealth burst.

| Ability | Effect | Animation |
|---|---|---|
| Vaulting Slash | Acrobatic strike; only from stealth or within 15 s of a crit. | A vaulting flip that carries the blade down onto the target. |
| Clairvoyant Strike | Two hits; builds Clairvoyance, giving Project a chance to trigger Shadow Technique. | Two quick staff thrusts, spinning between them. |
| Psychokinetic Blast | Replaces Project: kinetic damage, stuns weak and standard 3 s. | Heavier debris throw, a boulder-sized mass, with a pressure burst on impact. |
| Force Breach | Shadow Technique: releases Breaching Shadow, damage scaling with stacks. | Staff thrust forward; a knot of dark energy detonates on the target. |
| Low Slash | Low cut, incapacitates 4 s; damage breaks it. | Short cut to the back of the legs; the target folds. |

**Serenity** — damage over time.

| Ability | Effect | Animation |
|---|---|---|
| Serenity Strike | Weapon damage, heals the Shadow for 50% of it. | Staff driven into the target and twisted; light runs back up the shaft into the Shadow. |
| Sever Force | Internal damage over 18 s, immobilizes 2 s (once per 9 s). | Hand pressed toward the target; it freezes, then withers. |
| Squelch | Replaces Project: instant kinetic damage, 6 s damage, Vulnerable 45 s. | Crushing gesture with the free hand while the staff is held low. |
| Force in Balance | Internal damage to 8 targets in 5 m, heals 10% of damage dealt. | Hands down; a pool spreads and drains. |

## Sith Inquisitor

Mirror of the Jedi Consular: same gestures, with lightning and dark side
colour in place of light and debris. Shared kit (Sorcerer and Assassin):
Saber Strike, Shock (Project's slot), Overload (Force Wave), Whirlwind (Force
Lift), Force Slow, Electrocute (Force Stun), Jolt (Mind Snap), Mark of Power
(Force Valor), Force Speed, Unbreakable Will (Force of Will), Heroic Moment.

| Ability | Effect | Animation |
|---|---|---|
| Shock | Energy damage; stuns weak and standard 3 s. | Sharp jab of the hand; a fork of lightning cracks from the fingers into the target. |
| Overload | Energy damage, knocks back 8 enemies in a 15 m cone; knocks down weak and standard 3 s. | Two-handed push; a cone of force and static throws the targets off their feet. |
| Whirlwind | Cast: traps the target 8 s; heals non-weak targets; damage breaks it. | Hand lifts and turns; the target spins inside a column of dark wind. |
| Electrocute | Energy damage, stun 4 s. | Both hands thrust out; the target arches and convulses under continuous arcs. |
| Jolt | Interrupt, 4 s lockout. | A snap of the fingers with a small discharge. |
| Unbreakable Will | Purges control and movement effects. | Arms flung wide, red-white burst. |

### Sith Sorcerer

| Ability | Effect | Animation |
|---|---|---|
| Lightning Strike | Cast: energy damage. | One hand forward; a bolt drops from the palm into the target. |
| Force Lightning | Channel: energy damage, 40 Force; -50% movement, immobilizes weak and standard. | Both hands extended, fingers splayed; a continuous stream of lightning, arms shaking with the recoil. |
| Force Storm | Channel at a ground target: 60 Force, damage to 8 in 8 m, 33% stun chance per second on weak and standard. | Arms raised overhead; a storm boils over the target area, bolts striking repeatedly. |
| Crushing Darkness | Cast: instant kinetic damage plus 6 s damage. | Fist closed and pulled down; a dark cloud forms and compresses on the target. |
| Dark Heal | Cast: direct heal. | Both hands forward, a beam of sickly green light. |
| Static Barrier | 30 s absorb shield on an ally; target deionised for 20 s. | Hand circles; a crackling bubble snaps around the target. |
| Force Barrier | Channel: immune to control, damage and debuffs; builds Enduring Bastion. | Arms crossed, chin down; a sphere of dark energy seals the Sorcerer in. |
| Expunge | Cleanses 2 mental or Force effects. | Brush of the hand, dark motes falling away. |
| Resurgence | Instant heal plus 9 s heal-over-time. | Small circular pass of the hand, green shimmer. |
| Unnatural Preservation | Self-heal, instant. | Palm to the chest, quick pulse. |
| Polarity Shift | +20% alacrity, immune to pushback and interrupts, 10 s. | Hands brought together; a charge runs over the robes and the casting speeds up. |
| Extrication | Lowers an ally's threat and pulls them to the Sorcerer. | Arm extended; the ally is dragged through the air. |
| Consuming Darkness | Restores 40 Force; makes the Sorcerer Weary. | Hands drawn in; dark light pulled out of the air into the chest. |
| Phase Walk | Marks a spot for 10 min; returns to it. | Hand pressed to the ground; on return the body collapses into dark light and reforms. |

**Corruption** — healing.

| Ability | Effect | Animation |
|---|---|---|
| Dark Infusion | Cast: large direct heal. | Both hands out, broad beam of green light. |
| Innervate | Channel: heal, 60 Force. | Hands held steady, continuous stream, leaning back as it runs. |
| Revivification | Cast at a ground target: heal-over-time to 8 allies in 8 m. | Hands raised and lowered; a dark-green circle spreads and pulses. |
| Roaming Mend | Heal on the next damage taken, then jumps to another ally (up to 4). | A mote placed with a tap; it hops to the next ally when it fires. |

**Lightning** — burst casting.

| Ability | Effect | Animation |
|---|---|---|
| Lightning Flash | Quick energy damage; shortens the next Crushing Darkness cast. | Flicked jab, a small crack of lightning. |
| Lightning Bolt | Replaces Lightning Strike: cast, energy damage, -30% movement 3 s. | Bigger two-handed cast; a thick bolt with a pressure wave. |
| Chain Lightning | Cast: energy damage to 8 targets within 8 m of the primary. | Arms swept wide; the bolt forks and jumps between targets. |
| Thundering Blast | Cast: internal damage, always crits targets with Affliction. | Hands drawn back, then thrust; a rolling thunderclap and a shockwave. |

**Madness** — damage over time and self-healing.

| Ability | Effect | Animation |
|---|---|---|
| Force Leech | Cast: internal damage, heals 50% of it. | One hand out, one drawing back; a thread of life runs into the Sorcerer. |
| Creeping Terror | Internal damage over 18 s, immobilizes 2 s (once per 9 s). | Hand pushed flat; the target freezes in fear, then withers. |
| Demolish | Replaces Crushing Darkness: instant kinetic, 6 s damage, Vulnerable 45 s. | Fist closed and dragged down; dark cloud crushing the target. |
| Death Field | Internal damage to 8 targets in 5 m, heals 10% of damage dealt. | Hands pushed down; a purple pool spreads and drains. |

### Sith Assassin

Mirror of the Shadow. Same animations, red-black effects.

| Ability | Effect | Animation |
|---|---|---|
| Stealth | Out of combat: stealth +15, movement 85%. | Low crouch, fade to a shimmer. |
| Force Cloak | Leaves combat, 10 s near-undetectable. | Body dissolves upward. |
| Thrash | Two hits, weapon damage each. | Two short thrusts, one high one low. |
| Discharge | Charge-dependent: AoE threat, an 18 s burn, or a burst of Static Charge. | Staff tip slammed into the target or ground; the effect blooms from contact. |
| Maul | Weapon damage, from behind only. | Steps behind and drives the blade up through the back. |
| Assassinate | Weapon damage; only at or below 30% health. | Full turn into a two-handed cut. |
| Lacerate | Weapon damage to 8 targets within 5 m. | Flat full-circle spin of the double-blade. |
| Spike | Stealth only: energy damage, stun 2 s, knocks down weak and standard. | Drives the staff's tip into the target's midsection. |
| Mind Trap | Stealth, out of combat: incapacitates 60 s, not droids. | Slow pass of the hand; the target blanks. |
| Mind Control | Single-target taunt. | Beckoning gesture, a thread of Force. |
| Mass Mind Control | AoE taunt, or threat drop without Dark Charge. | Arms spread, a wave through the crowd. |
| Deflection | +50% melee and ranged defence 12 s. | Staff vertical in both hands, deflect shimmer. |
| Force Shroud | Purges removable effects, +200% resist to Force and tech 3 s. | White shell, staff across the body. |
| Dark Charge / Lightning Charge | Passive: the stance that changes Discharge. | The staff's blade glows with the charge's colour. |
| Assassin's Training | Passive: +3% Endurance; Saber Strike restores 1 Force. | — |

**Darkness** — tank.

| Ability | Effect | Animation |
|---|---|---|
| Force Pull | Pulls the target in, high threat. | Hand snapped back to the chest; the target is dragged. |
| Dark Ward | 15 charges: +15% shield chance 20 s. | Free hand out, layered shimmer of plates. |
| Wither | Kinetic damage to 8, -30% movement 10 s, Weakness 45 s, high threat. | Both hands down; a dome of dark light settles. |
| Discharge | AoE internal damage, high threat. | Staff tip into the ground, shock ring. |
| Depredating Volts | Channel: energy damage, 40 Force, -50% movement, stuns weak and standard; may move while channelling. | One hand out, lightning streaming; the Assassin can strafe. |

**Deception** — stealth burst.

| Ability | Effect | Animation |
|---|---|---|
| Voltaic Slash | Replaces Thrash: two hits; builds Voltage for Shock and Ball Lightning. | Two quick staff thrusts, spinning between them. |
| Reaping Strike | Acrobatic strike; only from stealth or within 15 s of a crit. | Vaulting flip carrying the blade down. |
| Ball Lightning | Replaces Shock: energy damage, stuns weak and standard 3 s. | Both hands punched forward; a sphere of lightning bursts on the target. |
| Discharge | Static Charge release, damage scales with stacks. | Staff thrust; a knot of charge detonates. |
| Low Slash | Low cut, incapacitates 4 s. | Short cut behind the knee. |

**Hatred** — damage over time.

| Ability | Effect | Animation |
|---|---|---|
| Leeching Strike | Weapon damage, heals 50% of it. | Staff driven in and twisted; light runs back up the shaft. |
| Creeping Terror | Internal damage over 18 s, immobilizes 2 s. | Hand pushed flat; the target freezes, then withers. |
| Eradicate | Replaces Shock: instant kinetic, 6 s damage, Vulnerable 45 s. | Crushing gesture with the free hand, staff held low. |
| Death Field | Internal damage to 8 in 5 m, heals 10%. | Hands down; a pool spreads and drains. |

## Trooper

Class kit, shared by Commando and Vanguard. Mirrors are Bounty Hunter. The
Trooper's animations are the most weapon-dependent in the game: the Commando
carries an assault cannon braced at the hip, the Vanguard a rifle held high.

| Ability | Effect | Animation |
|---|---|---|
| Hammer Shot / Rapid Shots | Weapon damage, basic attack. | Two or three braced hip shots; the cannon barely moves, the rifle kicks. |
| Recharge Cells / Vent Heat | Restores 50 energy cells over 3 s. | Slaps a fresh cell into the weapon, or fans the barrel and lets steam off. |
| Reactive Shield / Energy Shield | +25% damage reduction for 12 s. | A personal shield flares out of the belt and settles close to the armour. |
| Hold the Line / Hydraulic Overrides | 6 s immunity to movement effects, knockdown and physics, +30% speed. | Plants a foot, then drives forward with the torso low, arms out for balance. |
| Cryo Grenade / Electro Dart | Energy damage, stun 4 s. | Underhand throw; the burst freezes the target in place (the Sith version is a dart to the chest). |
| Tenacity / Determination | Purges control and movement effects. | Sharp shrug, burst of light off the armour. |
| High Impact Bolt / Rail Shot | Heavy weapon damage; only on incapacitated targets or targets with periodic damage. | Braces the weapon with both hands, fires, and rocks back on the heels; a tracer line to the target. |
| Fortification / Hunter's Boon | 60-minute group buff: +5% Endurance. | Brief attention stance, pulse over the squad. |
| Adrenaline Rush / Kolto Overload | Below 35% health: rapid self-heal up to 35% for 8 s; 3-minute cooldown. | Hunches, then straightens as stims fire; a green-grey glow under the armour. |
| Stealth Scan | Probes scan for stealthed enemies for 10 s. | Tosses small discs that stick in the ground and sweep light. |
| Reserve Powercell / Thermal Sensor Override | Next ability costs no energy/heat; 15 s. | Taps the weapon's power cell; it glows ready. |
| Plasma Cell / Combustible Gas Cylinder | Passive: 25% chance for attacks to add a 6 s burn. | Rounds leave the barrel trailing coloured gas. |
| Heroic Moment | 2% max health every 3 s for 60 s. | Fist to chest, flare. |

### Trooper Commando

| Ability | Effect | Animation |
|---|---|---|
| Charged Bolts / Grav Round | Cast: weapon damage. | Cannon braced at the hip, brief spin-up whine, then a burst; the barrel climbs. |
| Full Auto / Boltstorm | Channel: weapon damage, 24 cells; stuns weak and standard. | Long continuous stream with the cannon shuddering, brass and heat spilling out. |
| Mortar Volley / Death from Above | Channel at a ground target: kinetic damage to 8 in 5 m, 30 cells; knocks down weak and standard. | Cannon angled skyward; shells arc away and drop on the target point. |
| Hail of Bolts / Sweeping Blasters | Channel at a ground target: damage to 8 in 5 m, 32 cells. | Sweeps the muzzle left and right across the area in short bursts. |
| Explosive Round / Missile Blast | Kinetic damage plus splash to 7 nearby weak or standard. | Fires a fat round with a heavy thump; the impact bursts outward. |
| Plasma Grenade / Fusion Missile | Cast: kinetic damage, splash to 8 in 8 m, plus a 6 s burn. | Underhand lob; plasma splashes and sticks to everything it touches. |
| Sticky Grenade / Thermal Detonator | Sticks, then detonates for kinetic damage; knocks back weak and standard. | Slaps the charge onto the target, steps back, and the target panics until it blows. |
| Concussive Round / Concussion Missile | Cast: knocks the target out for up to 60 s. | Single aimed shot; the target's head drops and it stands swaying. |
| Concussion Charge / Jet Boost | Elemental damage, pushes 8 nearby enemies away, -50% movement 4 s. | Fires the cannon into the ground; a blast rings out and throws the crowd back. |
| Tech Override / Power Surge | Next cast is instant, then immune to pushback and interrupts for 6 s. | Taps a wrist console; the weapon vents and the next cast skips its wind-up. |
| Supercharged Cell / Supercharged Gas | Converts 10 Supercharge: restores 10 cells and empowers the active cell for 8 s. | Slaps the cell, vents, and the weapon's glow changes colour. |
| Supercharged Celerity | Group +10% alacrity for 10 s. | Shout and raised fist, a ring over the squad. |
| Supercharge | Passive: certain abilities add a stack; 10 stacks, +0.1% damage and healing each. | The weapon's vents tick up a notch per stack. |
| Medical Probe | Cast: heal. | Launches a small hovering probe that beams green light onto the ally. |
| Med Shot / Kolto Shot | Small instant heal. | Quick burst from the cannon; the same green light, smaller. |
| Bacta Infusion / Emergency Scan | Instant heal. | Slaps an injector against the ally's armour. |
| Advanced Medical Probe / Healing Scan | Cast: larger heal. | A bigger probe, longer beam, held steady with both hands. |
| Successive Treatment / Progressive Scan | Channel: heal over the channel, spreading to four allies. | Green beams leave the Commando and hop from ally to ally, one per tick. |
| Trauma Probe | 6 charges, 3 min: heals the target when damaged. | Probe stuck to the ally's back; it pulses each time they are hit. |
| Kolto Bomb / Kolto Missile | Heals 8 allies within 8 m of a ground target. | Underhand lob of a canister; it bursts into a cloud of kolto. |
| Field Aid / Cure | Cleanses 2 tech or physical effects. | Injector or scanner pass; the debuff's colour drains away. |
| Emergency Medical Probe / Onboard AED | Cast: revives an ally in combat; 5-minute group lockout. | Kneels, deploys a droid or shocks the ally's chest, then helps them up. |
| Electro Net | -50% movement, damage over 9 s, blocks charges and escapes. | Fires a weighted net; it wraps the target, who struggles against it. |
| Disabling Shot | Interrupt, 4 s lockout. | Quick shot at the target's weapon hand; sparks, and the cast collapses. |
| Diversion / Chaff Flare | Lowers threat. | Waves a hand and drops a flare; the Trooper's outline blurs. |
| Propulsion Round | Fires a compressed round to launch backward 20 m. | Points the cannon at the ground and fires; the blast throws the Commando back. |
| Echoing Deterrence / Responsive Safeguards | 6 s: absorbs direct single-target damage, reflects 50%, heals on absorb. | Braces behind the cannon; a hard shell forms and each hit flares and bounces back. |
| Target Lock / Advanced Targeting | Passive: armour penetration and crit bonuses. | — |

**Gunnery** — cannon damage.

| Ability | Effect | Animation |
|---|---|---|
| Grav Round | Replaces Charged Bolts: cast, kinetic damage, -20% armour 45 s, leaves a gravity vortex. | Fires a round that leaves a slow, swirling distortion on the target's chest. |
| Vortex Bolt | Weapon damage; makes the next Grav Round instant. | Quick shot that sinks into the existing vortex and lights it up. |
| Demolition Round | Kinetic damage, +25% against targets with the gravity vortex. | Heavy round; it detonates inside the vortex with a deep, concussive burst. |
| Boltstorm | Replaces Full Auto: channel, 16 cells, stuns weak and standard. | Sustained stream, cannon shaking, muzzle climbing. |
| Supercharged Cell | Converts Supercharge: armour penetration +10% for 8 s. | Cell slap and vent, weapon glow shifts. |

**Combat Medic** — healing.

| Ability | Effect | Animation |
|---|---|---|
| Advanced Medical Probe | Cast: heal. | Big probe, steady beam. |
| Successive Treatment | Channel: spreading heal to four allies. | Beams hopping ally to ally. |
| Trauma Probe | Charges that heal when the target is hit. | Probe stuck to the ally, pulsing. |
| Kolto Bomb | Ground-targeted splash heal. | Lobbed canister bursting into kolto cloud. |
| Supercharged Cell | Converts Supercharge: +5% healing, Advanced Medical Probe free of cooldown. | Cell slap, green glow. |

**Assault Specialist** — burns and explosives.

| Ability | Effect | Animation |
|---|---|---|
| Incendiary Round | Fire damage plus 15 s burn. | Fires a glowing round; the target ignites on impact and keeps burning. |
| Serrated Bolt | Cast: weapon damage plus 15 s internal bleed. | Bursts of serrated rounds; the target's armour is chewed and leaks. |
| Assault Plastique | Sticks, detonates for kinetic damage; knocks down weak and standard. | Underhand throw, slapped on; a blinking charge, then a flat blast. |
| Mag Bolt | Replaces High Impact Bolt: heavy weapon damage. | Braced shot with a hard kick, tracer to the target. |

### Trooper Vanguard

| Ability | Effect | Animation |
|---|---|---|
| Stockstrike / Rocket Punch | Kinetic damage. | Drives the rifle's butt into the target (the Powertech answer is a jet-assisted punch). |
| Ion Pulse / Flame Burst | Elemental damage. | Point-blank shot from the hip; the impact crackles with ion discharge. |
| Explosive Surge / Flame Sweep | Elemental damage to 8 enemies within 5 m. | Slams the weapon down and a blast rings out from the feet. |
| Storm / Jet Charge | Charges a distant target: kinetic damage, interrupt, immobilize 2 s. | Low, rocket-assisted charge that ends with the rifle driven forward. |
| Harpoon / Grapple | Pulls the target in, high threat. | Fires a cable from the wrist and hauls it back hand over hand. |
| Riot Strike / Quell | Interrupt, 4 s lockout. | Short, brutal strike to the target's hands. |
| Ion Wave / Searing Wave | Elemental damage to 8 targets in a 10 m cone. | Sweeps a wide arc with the wrist emitter or flamethrower. |
| Sonic Round / Sonic Missile | Taunt with Ion Cell, otherwise threat drop. | Fires a thumping round; a pressure ring expands from the impact. |
| Neural Surge / Carbonize | Internal damage to 8 in 8 m, stun 2.5 s. | Slams a shock charge into the ground; arcs jump between the enemies. |
| Artillery Blitz / Deadly Onslaught | Channel: kinetic plus elemental damage to 8, knocks down weak and standard; may move. | Calls a strike in with one hand while firing everything else with the other. |
| Battle Focus / Explosive Fuel | +25% ranged and tech crit for 15 s. | Taps the visor, weapon vents; the reticle glows. |
| Neural Jolt / Neural Dart | Long-range taunt. | Fires a dart; the target jolts and turns. |
| Shoulder Cannon | 4 missiles loaded over time, fired one per 1.5 s; off the global cooldown. | A pod unfolds from the shoulder and fires with a hard recoil; the Trooper does not break stride. |
| Flak Shell / Shatter Slug | Kinetic damage to 8 within 8 m of the target. | Fires a shell that bursts on contact into a cone of shrapnel. |
| Guard | Redirects damage from an ally, lowers their threat. | Hand out, tether of light. |
| Into the Fray / Close and Personal | Passive: longer Reactive Shield, area damage heals and restores cells. | — |

**Shield Specialist** — tank.

| Ability | Effect | Animation |
|---|---|---|
| Energy Blast / Heat Blast | Consumes 3 Power Screens: elemental damage, 10 cells, +25% shield absorption 6 s, extra threat; off the global cooldown. | Rips a shot off at contact range; the shield flares bright and the weapon vents. |
| Ion Storm / Firestorm | Replaces Pulse Cannon: cone damage to 8, Impaired (-5% Force and tech damage) 45 s. | Sweeps a wide arc of ionised energy across the front. |
| Riot Gas / Oil Slick | 10 s ground effect: enemies inside are slowed 70% and lose 15% accuracy. | Throws a canister; it bursts into a clinging cloud, and anyone inside slips and stumbles. |
| Transpose / Translocate | Swaps places with a group member and shields them briefly. | Grabs the ally and hurls them behind, stepping into their spot. |

**Plasmatech** — fire damage over time.

| Ability | Effect | Animation |
|---|---|---|
| Plasmatize / Scorch | 30 s fire damage, Susceptible (+5% tech damage taken) 45 s; spreads to a nearby enemy when the target dies. | Blast of plasma that clings and burns; on death it leaps to the next target. |
| Plasma Flare / Immolate | Elemental damage. | Short burst of flame from the wrist or muzzle, target briefly engulfed. |
| Shockstrike / Flaming Fist | Replaces Stockstrike: kinetic plus elemental damage. | Overcharged rifle butt, or a jet-assisted flaming punch. |
| Incendiary Round / Incendiary Missile | Fire damage plus 15 s burn. | Fires a glowing round/missile; the target ignites on impact. |

**Tactics** — close-range burst.

| Ability | Effect | Animation |
|---|---|---|
| Tactical Surge / Magnetic Blast | Replaces Ion Pulse: energy damage. | Point-blank shot wrapped in a magnetic pulse. |
| Cell Burst / Energy Burst | Consumes Energy Lodes for heavy energy damage (up to 4 charges). | Weapon braced, a bright discharge leaving the barrel with a hard kick. |
| Gut / Retractable Blade | Kinetic damage plus 18 s internal bleed. | Drives a knuckle blade or retractable blade into the target's midsection and twists. |
| Assault Plastique / Thermal Detonator | Sticks, then detonates; knocks down weak and standard. | Slap-on charge, step back, flat blast. |

## Bounty Hunter

Mirror of the Trooper, with the jetpack and gauntlet doing much of the work the
Trooper gives to the cannon. Class kit (Mercenary and Powertech): Rapid Shots
(Hammer Shot), Vent Heat, Hunter's Boon (Fortification), Combustible Gas
Cylinder (Plasma Cell), Hydraulic Overrides (Hold the Line), Thermal Sensor
Override, Kolto Overload (Adrenaline Rush), Rail Shot (High Impact Bolt),
Electro Dart (Cryo Grenade), Energy Shield, Determination, Stealth Scan,
Heroic Moment.

| Ability | Effect | Animation |
|---|---|---|
| Rapid Shots | Weapon damage, basic attack. | Alternating hip shots, one pistol at a time, elbows loose. |
| Vent Heat | Vents 50 heat over 3 s. | Fans the blaster and lets a plume of heat off the barrel. |
| Rail Shot | Heavy weapon damage; only on incapacitated targets or targets with periodic damage. | Both arms locked, a hard shot with a long tracer and a kick that rolls the shoulders. |
| Electro Dart | Energy damage, stun 4 s. | Flicks a dart from the gauntlet; the target seizes and drops. |
| Energy Shield | +25% damage reduction 12 s. | A hard shell snaps on over the armour, edges glowing. |
| Hydraulic Overrides | 6 s immunity to movement effects and physics, +30% speed. | Stomps and drives forward, pistons hissing in the leg armour. |
| Thermal Sensor Override | Next ability generates no heat. | Taps the gauntlet's vent; it clicks and cools. |

### Bounty Hunter Mercenary

Dual pistols and wrist rockets.

| Ability | Effect | Animation |
|---|---|---|
| Power Shot | Cast: two powerful shots, weapon damage; needs two blasters. | Both pistols drawn back and charged, then fired together; the arms absorb the recoil. |
| Unload | Channel: weapon damage, 24 heat; stuns weak and standard. | Both pistols held straight out, alternating rapid fire, muzzle climbing. |
| Blazing Bolts | Replaces Unload: brighter, heavier stream. | Same stance, faster and hotter, barrels glowing. |
| Missile Blast | Kinetic damage plus splash to 7 nearby weak or standard. | Wrist rocket launched with a puff of exhaust; the impact bursts outward. |
| Fusion Missile | Cast: kinetic damage, splash to 8 in 8 m, plus a 6 s burn. | A missile from the gauntlet; the blast leaves fire clinging to everything. |
| Explosive Dart | Sticks, then detonates for kinetic damage; knocks back weak and standard. | Throws a dart; it blinks on the target before bursting. |
| Concussion Missile | Cast: knocks the target out up to 60 s. | Missile to the chest; the target sways, dazed. |
| Rapid Scan | Cast: heal. | Wrist emitter held out, steady green beam to the ally. |
| Kolto Shot | Small instant heal. | Quick dart from the gauntlet; a green pulse on the ally. |
| Emergency Scan | Instant heal. | Slaps an injector onto the ally's armour. |
| Cure | Cleanses 2 tech or physical effects. | Injector pass; the debuff drains away. |
| Onboard AED | Cast: revives an ally in combat; 5-minute group lockout. | Kneels and shocks the ally's chest, then pulls them up. |
| Sweeping Blasters | Channel at a ground target: damage to 8 in 5 m, 32 heat. | Both pistols sweep the area in short bursts, torso turning. |
| Death from Above | Channel at a ground target: kinetic damage to 8 in 5 m, 30 heat; knocks down weak and standard. | Jetpack lifts the Hunter into a hover; missiles rain down on the marked area. |
| Jet Boost | Pushes 8 nearby enemies away, elemental damage, -50% movement 4 s. | Fires the wrist jets down and out; the blast throws the crowd back. |
| Chaff Flare | Lowers threat. | Throws a chaff canister; the Hunter's outline blurs in the cloud. |
| Rocket Out | Jets backward 20 m. | Points the gauntlet down and fires, lifting back through the air. |
| Power Surge | Next cast is instant, then immune to pushback and interrupts 6 s. | Taps the gauntlet; the next cast skips its wind-up. |
| Supercharge | Passive: certain abilities add a stack, 10 stacks. | Vents tick up one notch per stack. |
| Supercharged Gas | Converts 10 Supercharge: vents 10 heat and empowers the active cylinder for 8 s. | Vents a cloud of gas; the blasters' glow changes. |
| Supercharged Celerity | Group +10% alacrity 10 s. | Shout and raised fist, a ring over the group. |
| Electro Net | -50% movement, damage over 9 s, blocks escapes. | Fires a weighted net; the target is wrapped and struggling. |
| Disabling Shot | Interrupt, 4 s lockout. | Quick shot to the target's hands. |
| Responsive Safeguards | 6 s absorb of direct single-target damage, reflects 50%, heals per absorb. | Braces; a hard shell forms and glows on each hit. |
| Advanced Targeting | Passive: armour penetration and crit bonuses. | — |
| Dual Wield | Passive: two one-handed weapons. | — |

**Arsenal** — missiles and sustained fire.

| Ability | Effect | Animation |
|---|---|---|
| Tracer Missile | Replaces Power Shot: cast, kinetic damage, -20% armour 45 s, leaves a Heat Signature. | Missile from the wrist with a smoke trail; the target is left glowing and marked. |
| Priming Shot | Weapon damage; makes the next Tracer Missile instant. | Quick pistol shot that lights up the existing signature. |
| Heatseeker Missiles | Kinetic damage, +25% against targets with a Heat Signature. | A volley from the gauntlet that curves in toward the marked target. |
| Blazing Bolts | Replaces Unload: channel, 16 heat, stuns weak and standard. | Sustained dual-pistol stream, barrels climbing. |
| Supercharged Gas | Converts Supercharge: armour penetration +10% for 8 s. | Vents and glows; the blasters' colour shifts. |

**Bodyguard** — healing.

| Ability | Effect | Animation |
|---|---|---|
| Healing Scan | Cast: heal. | Wrist emitter, steady beam. |
| Progressive Scan | Channel: spreading heal to four allies. | Green beams hopping from ally to ally. |
| Kolto Missile | Ground-targeted splash heal to 8 allies in 8 m. | Lobbed canister that bursts into a kolto cloud. |
| Supercharged Gas | Converts Supercharge: +5% healing, Healing Scan free of cooldown. | Vent and green glow. |

**Innovative Ordnance** — burns and bleeds.

| Ability | Effect | Animation |
|---|---|---|
| Incendiary Missile | Fire damage plus 15 s burn. | Missile from the gauntlet; the target ignites on impact. |
| Serrated Shot | Cast: weapon damage plus 15 s internal bleed. | Bursts of serrated rounds; the target's armour is chewed and leaks. |
| Thermal Detonator | Sticks, detonates for kinetic damage, knocks down weak and standard. | Slaps the charge on and steps back; a blinking light, then a flat blast. |
| Mag Shot | Replaces Rail Shot: heavy weapon damage. | Braced shot, long tracer, hard kick. |

### Bounty Hunter Powertech

Single blaster, gauntlet, flamethrower and jetpack.

| Ability | Effect | Animation |
|---|---|---|
| Flame Burst | Elemental damage. | Short burst from the wrist flamethrower at contact range. |
| Flame Sweep | Elemental damage to 8 targets within 5 m. | Holds the gauntlet out and turns a full circle, flame trailing. |
| Searing Wave | Elemental damage to 8 in a 10 m cone. | Long, sustained sweep of the flamethrower across the front. |
| Rocket Punch | Kinetic damage. | Jetpack fires once to drive a gauntleted punch into the target. |
| Grapple | Pulls the target in, high threat. | Cable fired from the wrist, hauled back hand over hand. |
| Jet Charge | Jets to a distant target: kinetic damage, interrupt, immobilize 2 s. | Low jetpack dash ending with the gauntlet driven forward. |
| Neural Dart | Taunt. | Dart from the gauntlet; the target jolts and turns. |
| Sonic Missile | Taunt with Ion Gas Cylinder, otherwise threat drop. | Missile that bursts into a pressure ring. |
| Carbonize | Internal damage to 8 in 8 m, stun 2.5 s. | Sprays carbonite from the wrist; the targets are frozen mid-motion. |
| Shatter Slug | Kinetic damage to 8 within 8 m of the target. | Fires a heavy slug that bursts into shrapnel. |
| Shoulder Cannon | 4 missiles loaded over time, one per 1.5 s, off the global cooldown. | A pod unfolds from the shoulder and fires without breaking stride. |
| Quell | Interrupt, 4 s lockout. | Brutal short strike to the target's hands. |
| Guard | Redirects damage from an ally, lowers their threat. | Hand out, tether of light. |
| Explosive Fuel | +25% ranged and tech crit 15 s. | Vents the gauntlet; flame at the wrist burns brighter. |
| Deadly Onslaught | Channel: kinetic plus elemental damage to 8, knocks down weak and standard; may move. | Unloads everything — blaster, wrist rocket, flamethrower — while walking. |
| Close and Personal | Passive: longer Energy Shield, area damage heals and vents heat. | — |

**Shield Tech** — tank.

| Ability | Effect | Animation |
|---|---|---|
| Heat Blast | Consumes 3 Heat Screens: elemental damage, 10 heat vented, +25% shield absorption 6 s, extra threat; off the global cooldown. | Rips a shot off at contact range; the shield flares and the vents dump heat. |
| Firestorm | Replaces Flame Sweep: cone damage to 8, Impaired (-5% Force and tech damage) 45 s. | Wide, sustained arc of flame across the front. |
| Oil Slick | 10 s ground effect: enemies inside slowed 70%, -15% accuracy. | Throws a canister; it bursts into a slick black pool. |
| Translocate | Swaps places with a group member and shields them briefly. | Grabs the ally and swaps positions in a blur of jet exhaust. |

**Pyrotech** — fire damage over time.

| Ability | Effect | Animation |
|---|---|---|
| Scorch | 30 s fire damage, Susceptible (+5% tech damage) 45 s; spreads on death. | Blast of plasma that clings and burns, then leaps to the next target. |
| Immolate | Elemental damage. | Sprays fuel and ignites it; the target is briefly a fireball. |
| Incendiary Missile | Fire damage plus 15 s burn. | Missile; the target ignites. |
| Flaming Fist | Replaces Rocket Punch: kinetic plus elemental damage. | Jet-assisted punch with the gauntlet lit. |

**Advanced Prototype** — energy burst.

| Ability | Effect | Animation |
|---|---|---|
| Retractable Blade | Kinetic damage plus 18 s internal bleed. | A blade snaps out of the gauntlet and is driven into the target. |
| Magnetic Blast | Replaces Flame Burst: energy damage. | Point-blank shot wrapped in a magnetic pulse. |
| Energy Burst | Consumes Energy Lodes for heavy energy damage (up to 4). | Weapon braced; a bright discharge with a hard kick. |
| Thermal Detonator | Sticks, detonates, knocks down weak and standard. | Slap-on charge and a flat blast. |

## Smuggler

Class kit, shared by Gunslinger and Scoundrel. Mirrors are Imperial Agent. The
Gunslinger adds cover; the Scoundrel adds stealth.

| Ability | Effect | Animation |
|---|---|---|
| Flurry of Bolts / Rifle Shot | Weapon damage, basic attack. | Two or three quick hip shots, blaster rolling with the recoil. |
| Cool Head | Recovers 50 energy over 3 s. | Fans the blaster, shakes out the shooting hand, rolls the shoulder. |
| Distraction | Interrupt, 4 s lockout. | Points and fires a single shot at the target's hands. |
| Lucky Shots / Coordination | 60-minute group buff: +5% crit chance. | Tips the hat brim (or taps the earpiece) and a small pulse goes over the group. |
| Thermal Grenade / Fragmentation Grenade | Kinetic damage plus splash to 7 weak or standard. | Underhand lob; the blast kicks everyone nearby. |
| Surrender / Countermeasures | Lowers threat. | Hands up, palms out, a step back; the Smuggler's outline dims. |
| Flash Grenade | Blinds the target 8 s; damage breaks it. | Lobbed canister that bursts in white light; the target shields its eyes. |
| Defense Screen / Shield Probe | Absorbs damage for 10 s; does not break stealth. | A personal field snaps on, or a probe projects it. |
| Escape | Purges control and movement effects. | Sharp shrug and a hop, restraints falling away. |
| Vital Shot / Corrosive Dart | Internal damage over 18 s. | Quick shot or dart to the shoulder; the wound keeps bleeding. |
| Dodge / Evasion | +200% dodge of melee and ranged for 3 s; does not break stealth. | Drops the shoulder and sways; the body blurs slightly. |
| Heroic Moment | 2% max health every 3 s for 60 s. | Fist to chest, flare. |

### Smuggler Gunslinger

| Ability | Effect | Animation |
|---|---|---|
| Charged Burst | Cast: weapon damage, both blasters if dual wielding. | Both pistols levelled, a short charge glow, then a paired shot with the wrists absorbing it. |
| Quickdraw / Takedown | Weapon damage; only at or below 30% health. | Two fast, low shots from the hip. |
| Flourish Shot / Shatter Shot | Weapon damage, trauma (-20% healing) 10 s. | Twirls the pistol once and fires; the round leaves a visible fracture on the target. |
| Leg Shot | Weapon damage, immobilizes 5 s; damage after 2 s breaks it. | Low shot into the legs; the target is pinned. |
| Below the Belt / Maim | Energy damage, stun 4 s. | A shot aimed low, or a thrown vibroknife; the target doubles over. |
| Speed Shot / Series of Shots | Channel: weapon damage, 20 energy. | Both pistols out, alternating fire, torso rocking. |
| Sweeping Gunfire / Suppressive Fire | Cover only, channel: damage to 8 in 8 m. | Stays low behind cover and rakes the area with fire. |
| Pulse Detonator / Cover Pulse | Cover only: knocks back nearby targets, immobilizes 5 s. | Slaps a charge on the cover and ducks; the blast throws the attackers back. |
| Hunker Down / Entrench | 20 s: immune to control while in cover. | Drops flat behind the cover, elbows braced, head down. |
| Hightail It / Covered Escape | Rolls 18 m forward, purges movement effects, lands crouched; +100% dodge while rolling. | Dives into a forward roll and comes up behind new cover. |
| Bag of Tricks / Imperial Preparation | Finishes the cooldowns of the defensive and movement abilities. | Slaps the blaster, checks the belt, resets stance. |
| Illegal Mods / Target Acquired | +30% accuracy, +15% armour penetration for 10 s. | Ejects a cell, slams in a modified one; the blaster's glow changes. |
| Smuggler's Luck / Laze Target | Next Aimed Shot, Explosive Charge or Wounding Shots always crits. | Points at the target and thumbs the hammer back; the target is outlined. |
| XS Freighter Flyby / Orbital Strike | Cast at a ground target: elemental damage over 9 s to 8 in 8 m; stuns weak and standard. | Keys the commlink; the ship's guns rake the marked area from above. |
| Diversion | -45% accuracy and exposes up to 8 enemies in 8 m for 8 s. | Tosses a device or kicks over a crate; dust and interference fill the area. |
| Scrambling Field / Ballistic Shield | Deploys a 10 m field: allies inside take 20% less damage, 20 s. | Plants a projector; a dome of shimmering energy covers the ground. |
| Take Cover | Rolls into a cover point, or crouches in place. | Dives and settles on one knee behind cover, blaster up. |
| Crouch | Crouches in place, enabling cover-only abilities. | Lowers to a knee without moving. |
| Ready for Anything / Spotter | Passive: stealth detection builds while in cover. | — |
| Dual Wield | Passive: two one-handed weapons. | — |

**Sharpshooter** — cover burst.

| Ability | Effect | Animation |
|---|---|---|
| Aimed Shot / Ambush | Cast: heavy weapon damage. | Long, still aim with both hands, then a hard shot; the whole torso rocks. |
| Trickshot / Followthrough | Weapon damage; usable for 5 s after Charged Burst, Aimed Shot, Quickdraw or a full Penetrating Rounds. | A quick, almost casual follow-up shot without re-aiming. |
| Penetrating Rounds / Penetrating Blasts | Replaces Speed Shot: channel, weapon damage, -20% armour 45 s, 20 energy. | Sustained fire into the same spot, punching through the target's armour. |
| Burst Volley / Sniper Volley | Finishes Penetrating Rounds' cooldown, +2 energy/s, +10% alacrity for 15 s. | Slaps the blaster and rolls the neck; the next shots come faster. |

**Saboteur** — charges and area denial.

| Ability | Effect | Animation |
|---|---|---|
| Shock Charge / Interrogation Probe | Energy damage over 18 s; one active at a time. | Tosses a small device that latches on and crackles. |
| Incendiary Grenade / Plasma Probe | Ground effect: fire damage over 9 s to 8 in 5 m, -70% movement inside; one at a time. | Lobbed canister; flame spreads across the marked ground. |
| Explosive Charge / Explosive Probe | Attaches, detonates when the target takes damage, kinetic damage; knocks down and burns weak and standard. | Planted with a slap; the target is outlined until it blows. |
| Sabotage / EMP Discharge | Energy damage to the target with Shock Charge, stuns 2 s if also under Incendiary Grenade. | Snap of the fingers or a remote trigger; the charges go off together. |

**Dirty Fighting** — bleeds.

| Ability | Effect | Animation |
|---|---|---|
| Dirty Blast | Replaces Charged Burst: weapon damage plus internal bleed. | A low, ugly shot from the hip, no flourish. |
| Wounding Shots / Cull | Channel: weapon damage, each bleed on the target also ticks. | Rakes the target with fire while it is already bleeding out. |
| Hemorrhaging Blast / Weakening Blast | Weapon damage; 10 s of extra damage whenever the target takes damage from Wounding Shots or a bleed. | A hard shot into an existing wound; the target's outline pulses red. |
| Shrap Bomb / Corrosive Grenade | Internal bleed over 24 s to 8 in 5 m. | Lobbed bomb that bursts into shrapnel across the ground. |

### Smuggler Scoundrel

Scattergun and stealth.

| Ability | Effect | Animation |
|---|---|---|
| Blaster Whip | Kinetic damage; grants Upper Hand. | Swings the blaster like a club across the target's face. |
| Quick Shot / Overload Shot | Weapon damage. | Single hip shot, no aim. |
| Back Blast / Backstab | Kinetic damage, from behind only; more from stealth, and grants Upper Hand. | Jams the scattergun into the target's back and fires. |
| Tendon Blast / Sever Tendon | Kinetic damage, -50% movement 12 s. | Blasts the back of the legs with the scattergun, or throws a knife into the calf. |
| Blaster Volley / Carbine Burst | Damage to 8 in a 10 m cone. | Sweeps the blaster across the front in short bursts. |
| Diagnostic Scan | Channel: heal over 3 s. | Scanner held out, green beam playing over the ally. |
| Slow-release Medpac / Kolto Probe | Heal over 18 s, stacks twice. | Darts the ally with a slow-release pack; two can sit at once. |
| Kolto Pack / Kolto Infusion | Cast: consumes Upper Hand for an instant heal plus a 9 s heal. | Slaps a medpac on and holds it there while it works. |
| Pugnacity / Stim Boost | Gains Upper Hand, +10% alacrity 15 s; does not break stealth. | Cracks the neck and rolls the shoulders; a stim hisses. |
| Stack the Deck / Tactical Superiority | Spends Upper Hand: group +10% crit for 10 s. | Signals the crew; a ring passes over nearby allies. |
| Scamper / Exfiltrate | Roll 12 m, +30% dodge while rolling; second use within 10 s. | Combat roll, blaster tucked in. |
| Stealth | Out of combat: stealth +15, movement 85%. | Crouches and fades to a shimmer. |
| Tranquilizer / Sleep Dart | 60 s sleep, out of combat, from stealth, not droids. | Dart to the neck; the target sits down and slumps. |
| Smuggle / Infiltrate | Cloaks group members within 10 m for 15 s; out of combat, from stealth. | A wide gesture; the whole group shimmers and fades. |
| Disappearing Act / Cloaking Screen | Leaves combat, stealth, 10 s near-undetectable. | Drops a smoke pellet; the body is gone before it clears. |
| Dirty Kick / Debilitate | Kinetic damage, stun 4 s. | A hard kick between the legs, or a knife driven into the target's side. |
| Upper Hand / Tactical Advantage | Passive: builds from kills and Blaster Whip/Shiv; 2 charges, 24 s. | A small flourish as the charge is gained. |
| Bushwhack / Toxic Haze | Spends Upper Hand: 8 m area, internal damage over 6 s, stuns weak and standard. | Throws a device that unfolds into spinning blades, or a gas canister. |
| Trick Move / Holotraverse | Moves to a friendly or enemy target, +75% speed for 3 s. | A fast shoulder-first step that blurs across the gap. |

**Sawbones** — healing.

| Ability | Effect | Animation |
|---|---|---|
| Underworld Medicine / Kolto Injection | Cast: direct heal. | Both hands on the medpac, a steady green beam. |
| Kolto Cloud / Recuperative Nanotech | Heals the target and 3 allies within 10 m over 6 s. | Tosses a canister that bursts into a clinging green mist. |
| Kolto Waves | Channel: heals 8 allies in 8 m, 28 energy. | Both hands out; green light pulses across the ground in waves. |
| Emergency Medpac / Surgical Probe | Spends Upper Hand/Tactical Advantage: instant heal. | Slaps a pack on, quick and hard. |
| Bushwhack / Toxic Haze | Spends the charge: area blades or gas, stuns weak and standard. | Device thrown; blades unfold, or gas billows. |

**Scrapper** — stealth burst.

| Ability | Effect | Animation |
|---|---|---|
| Bludgeon / Veiled Strike | Replaces Blaster Whip: kinetic damage, grants Upper Hand. | A short, vicious strike with the blaster's barrel or a knife. |
| Sucker Punch / Laceration | Spends Upper Hand: kinetic damage. | A short, close punch or slash into the target's ribs. |
| Shank Shot / Crippling Slice | Kinetic damage, immobilizes 4 s. | Scattergun blast to the hip, or a low knife cut. |
| Blood Boiler / Volatile Substance | After a few seconds, a bleed triggers an explosion; target Assailable (+7% internal/elemental damage) 45 s. | Injects a probe or a substance; the target's veins glow until it bursts. |

**Ruffian** — bleeds.

| Ability | Effect | Animation |
|---|---|---|
| Point Blank Shot / Lethal Strike | Replaces Back Blast: kinetic plus internal damage; more from stealth, grants Upper Hand. | Scattergun jammed into the target and fired, or a knife driven in. |
| Brutal Shots / Corrosive Assault | Spends Upper Hand: weapon damage plus internal damage per bleed on the target. | Fires into the target's existing wounds. |
| Sanguinary Shot / Toxic Blast | Weapon damage; 10 s of extra damage whenever the target takes damage from Brutal Shots or a bleed; grants Upper Hand. | A shot that opens the wound wider; the target's outline pulses. |
| Shrap Bomb / Corrosive Grenade | Internal bleed over 24 s to 8 in 5 m. | Lobbed bomb bursting into shrapnel. |

## Imperial Agent

Mirror of the Smuggler, with a rifle instead of pistols and a knife instead of
a scattergun. Class kit (Sniper and Operative): Rifle Shot (Flurry of Bolts),
Escape, Coordination (Lucky Shots), Countermeasures (Surrender), Distraction,
Shield Probe (Defense Screen), Evasion (Dodge), Corrosive Dart (Vital Shot),
Adrenaline Probe, Fragmentation Grenade (Thermal Grenade). The Sniper adds
cover; the Operative adds stealth.

| Ability | Effect | Animation |
|---|---|---|
| Rifle Shot | Weapon damage, basic attack. | Shoulders the rifle for a single shot, or fires from the hip. |
| Shield Probe | Absorbs damage 10 s; does not break stealth. | A probe droid pops out and projects a field. |
| Evasion | +200% dodge of melee and ranged for 3 s. | Sways and drops a shoulder, body blurring. |
| Corrosive Dart | Internal poison over 18 s. | Flicks a dart into the target; the wound keeps eating in. |
| Adrenaline Probe | Recovers 50 energy over 3 s. | A small droid drops, links to the Agent's belt, and pumps. |
| Fragmentation Grenade | Kinetic damage plus splash to 7 weak or standard. | Underhand lob; the blast kicks everyone nearby. |

### Imperial Agent Sniper

| Ability | Effect | Animation |
|---|---|---|
| Snipe | Cast: weapon damage. | Rifle shouldered, cheek on the stock, one clean shot. |
| Series of Shots | Channel: weapon damage, 20 energy. | Rifle held at the shoulder, working the trigger in a steady rhythm. |
| Suppressive Fire | Cover only, channel: damage to 8 in 8 m, 45 energy. | Low behind cover, rifle raking the area. |
| Shatter Shot | Weapon damage, trauma (-20% healing) 10 s. | One hard shot; the target's armour visibly fractures. |
| Takedown | Weapon damage; only at or below 30% health. | Fast shot from the hip without re-aiming. |
| Diversion | -45% accuracy, exposes 8 enemies in 8 m for 8 s. | Tosses a device; interference and dust spread. |
| Leg Shot | Weapon damage, immobilizes 5 s. | Low shot into the legs; the target is pinned. |
| Maim | Energy damage, stun 4 s. | Hurls a vibroknife; the target doubles over. |
| Cover Pulse | Cover only: knocks back nearby targets, immobilizes 5 s. | Charge slapped on the cover, then a blast outward. |
| Covered Escape | Rolls 18 m, purges movement effects, +100% dodge while rolling. | Forward roll, rifle hugged to the chest, up behind new cover. |
| Entrench | 20 s: immune to control while in cover. | Flat behind cover, elbows braced, head down. |
| Target Acquired | +30% accuracy, +15% armour penetration for 10 s. | Adjusts the scope and the rifle's gas setting. |
| Ballistic Shield | 10 m field: allies inside take 20% less damage, 20 s. | Plants a projector; a dome of energy covers the ground. |
| Laze Target | Next Ambush, Explosive Probe or Cull always crits. | Paints the target with a laser designator. |
| Orbital Strike | Cast at a ground target: elemental damage over 9 s to 8 in 8 m; knocks down weak and standard. | Keys the commlink; warship fire walks across the marked ground. |
| Imperial Preparation | Finishes the cooldowns of the defensive and movement abilities. | Checks the rifle, taps the belt, resets stance. |
| Take Cover | Rolls into cover, or crouches in place. | Dive and settle on one knee behind cover. |
| Crouch | Crouches in place, enables cover-only abilities. | Lowers to a knee. |
| Spotter | Passive: stealth detection builds in cover. | — |

**Marksmanship** — cover burst.

| Ability | Effect | Animation |
|---|---|---|
| Ambush | Cast: heavy weapon damage. | Long, still aim, then one shot that rocks the whole torso. |
| Followthrough | Weapon damage; usable for 5 s after Snipe, Ambush, Takedown or a full Penetrating Blasts. | A quick second shot without re-aiming. |
| Penetrating Blasts | Replaces Series of Shots: channel, weapon damage, -20% armour 45 s, 20 energy. | Sustained fire into one spot, punching through armour. |
| Sniper Volley | Finishes Penetrating Blasts' cooldown, +2 energy/s, +10% alacrity 15 s. | Works the bolt, rolls the neck; the next shots come faster. |

**Engineering** — probes and area denial.

| Ability | Effect | Animation |
|---|---|---|
| Interrogation Probe | Energy damage over 18 s; one at a time. | A probe launched and clamped on; it sparks for the duration. |
| Plasma Probe | Ground effect: fire damage over 9 s to 8 in 5 m, -70% movement inside; one at a time. | Lobbed canister; plasma spreads across the marked ground. |
| Explosive Probe | Attaches, detonates when the target takes damage; knocks down and burns weak and standard. | Probe planted; the target is outlined until it detonates. |
| EMP Discharge | Energy damage to the target with Interrogation Probe, stuns 2 s if also under Plasma Probe. | A remote trigger; the probes fire together. |

**Virulence** — poisons.

| Ability | Effect | Animation |
|---|---|---|
| Lethal Shot | Replaces Snipe: weapon damage plus internal poison. | A flat, businesslike shot; the wound turns discoloured. |
| Cull | Channel: weapon damage, each poison on the target also ticks. | Works the trigger steadily while the target's poisons surge. |
| Weakening Blast | Weapon damage; 10 s of extra damage whenever the target takes damage from Cull or a poison. | A shot into an existing wound; the target pulses sickly. |
| Corrosive Grenade | Internal poison over 24 s to 8 in 5 m. | Lobbed grenade that bursts into acid across the ground. |

### Imperial Agent Operative

Vibroknife, rifle and stealth.

| Ability | Effect | Animation |
|---|---|---|
| Shiv | Kinetic damage; grants Tactical Advantage. | Short, upward knife stab into the target's midsection. |
| Backstab | Kinetic damage, from behind; more from stealth, grants Tactical Advantage. | Steps in behind and drives the knife up under the ribs. |
| Sever Tendon | Kinetic damage, -50% movement 12 s. | Throws a knife into the back of the leg. |
| Carbine Burst | Damage to 8 in a 10 m cone. | Sweeps the rifle across the front in short bursts. |
| Diagnostic Scan | Channel: heal over 3 s. | Scanner out, green beam over the ally. |
| Kolto Probe | Heal over 18 s, stacks twice. | A probe droid attaches and drips kolto. |
| Kolto Infusion | Cast: spends Tactical Advantage for an instant heal plus a 9 s heal. | Injector pressed to the ally's neck. |
| Stim Boost | Gains Tactical Advantage, +10% alacrity 15 s; does not break stealth. | Jabs a stim into the thigh; the Agent's stance sharpens. |
| Tactical Superiority | Spends Tactical Advantage: group +10% crit for 10 s. | Signals the squad; a ring passes over nearby allies. |
| Toxic Haze | Spends Tactical Advantage: 8 m area, internal damage over 6 s, stuns weak and standard. | Hurls a canister that bursts into poison gas. |
| Exfiltrate | Roll 12 m, +30% dodge while rolling; second use within 10 s. | Combat roll with the rifle tucked. |
| Stealth | Out of combat: stealth +15, movement 85%. | Crouches and fades to a shimmer. |
| Sleep Dart | 60 s sleep, out of combat, from stealth, not droids. | Dart to the neck; the target sits and slumps. |
| Infiltrate | Cloaks group members within 10 m for 15 s. | A gesture; the group shimmers and fades. |
| Cloaking Screen | Leaves combat, stealth, 10 s near-undetectable. | The body folds away in a shimmer of stealth-field light. |
| Debilitate | Energy damage, stun 4 s. | A knife strike to the throat or a rifle butt to the temple. |
| Holotraverse | Moves to a friendly or enemy target, +75% speed for 3 s. | A blur-step across the gap, arriving already turned. |
| Tactical Advantage | Passive: builds from kills and Shiv; 2 charges, 24 s. | A small weapon flourish as the charge is gained. |
| Resuscitation Probe | Cast: revives an ally in combat; 5-minute group lockout. | Kneels and deploys a droid that shocks the ally awake. |
| Toxin Scan | Cleanses 2 tech or physical effects. | Scanner pass; the poison's colour drains out. |

**Medicine** — healing.

| Ability | Effect | Animation |
|---|---|---|
| Kolto Injection | Cast: direct heal. | Both hands on the injector, a steady green beam. |
| Recuperative Nanotech | Heals the target and 3 allies within 10 m over 6 s. | A canister burst; green mist clings to the group. |
| Kolto Waves | Channel: heals 8 allies in 8 m, 28 energy. | Both hands out; green pulses cross the ground. |
| Surgical Probe | Spends Tactical Advantage: instant heal. | A probe snapped out and applied. |
| Toxic Haze | Spends Tactical Advantage: area poison, stuns weak and standard. | Canister thrown; gas billows. |

**Concealment** — stealth burst.

| Ability | Effect | Animation |
|---|---|---|
| Veiled Strike | Replaces Shiv: kinetic damage, grants Tactical Advantage. | A short, hidden knife strike from close in. |
| Laceration | Spends Tactical Advantage: kinetic damage. | Two fast cuts across the target's midsection. |
| Volatile Substance | Injects; on the next poison tick it bursts, damage plus Assailable (+7% internal/elemental) 45 s. | Injector to the neck; the target's veins glow until it erupts. |
| Crippling Slice | Kinetic damage, immobilizes 4 s. | Low knife cut across the back of the legs. |

**Lethality** — poisons.

| Ability | Effect | Animation |
|---|---|---|
| Lethal Strike | Replaces Backstab: kinetic plus internal poison; more from stealth, grants Tactical Advantage. | Knife driven into the target's back and twisted. |
| Corrosive Assault | Spends Tactical Advantage: weapon damage plus internal damage per poison on the target. | Fires into the poisoned wounds. |
| Toxic Blast | Weapon damage; 10 s of extra damage whenever the target takes damage from Corrosive Assault or a poison; grants Tactical Advantage. | A shot that opens the wound wider. |
| Corrosive Grenade | Internal poison over 24 s to 8 in 5 m. | Lobbed grenade bursting into acid. |

## Notes for the animation work

- **Mirrors share clips.** Every Republic ability above has an Imperial twin
  with identical timing, so one clip covers both names. The exceptions are
  cosmetic: the Sith Warrior's interrupt is a shoulder barge rather than a
  kick, and Force Scream/Intimidating Roar read as shouts where the Knight
  gestures.
- **Weapon variants reuse the same clip.** Dual-wield abilities play the main
  hand only when the character has one weapon; double-bladed abilities insert a
  staff twirl between beats that is absent with a single blade. Both are worth
  expecting when matching clips by name.
- **Cast, channel and instant are visible in the animation.** Casts have a
  wind-up the character holds (Charged Bolts, Aimed Shot, Dark Infusion);
  channels loop a repeating motion (Full Auto, Force Lightning, Wounding
  Shots); instants are one-shot gestures that can be cut short by movement.
- **Rooted abilities** (Blade Barrage, Mortar Volley, Penetrating Rounds) lock
  the feet; the few that may be channelled while moving (Force Stasis, Cascading
  Debris, Depredating Volts, Artillery Blitz) keep the upper body animation and
  add leg movement underneath.
- **Where a discipline replaces an ability** (Grav Round for Charged Bolts,
  Massacre for Vicious Slash, Vanquish for Mind Crush), the replacement keeps
  the replaced ability's body motion and changes only the effect at the target,
  so one clip set covers both the base and the discipline version.

