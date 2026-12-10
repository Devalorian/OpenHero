# Live appearance script runner

This plan covers audit items S1 to S8 in `FX-PARITY-AUDIT.md`. It replaces OpenHero's fixed "use" and "hit" effect lists with the client's own way of playing an ability's effects: an appearance script that runs live for each cast. Item G1 (`FX-G1-PLAN.md`) is paused at step 2. Its remaining steps fit inside this work, as noted below.

## 1. What OpenHero does today

- When a kit is built, the armory reads each ability's appearance scripts once. It sorts every effect they play into a fixed "use" list and a fixed "hit" list.
- Steps are filtered once, at load time. A step that needs a death blow, cover, stealth, a mount or being out of combat is always dropped. A step gated on a combat result is kept only if the result list includes a normal hit or a critical hit. So misses, parries, deflections and dodges never play their own effects.
- Scripts are kept or dropped by tests on their names, and some abilities have rules of their own. The audit lists all of them under stage 1.
- The fight's use event plays the "use" list, and each hit plays the "hit" list.
- A step runner (`openhero/src/epp_runtime.rs`) exists but is never created. Its condition numbers, result numbers, Else rule, guaranteed steps and appearance end were not checked against the client.

## 2. What the client does

These points come from the private notes and the game data. Section 3 records the checks.

- Every cast starts the appearance script. Steps without a trigger run at once.
- Other steps wait on one of eight trigger lists: caster animation notes (once, or every time), target animation notes, projectile collision, projectile proximity and projectile timeout (each by projectile name), guaranteed steps that run before the end if their trigger never came, and steps that run when the appearance ends.
- Each step's conditions are checked when the step runs, against the state of that cast.
- The script's commands play effects, projectiles, animations, sounds, camera shakes, barks and grunts. They also stop effects by handle, set variables, roll random values, fire hit notes, replay the appearance for the next combat result, and change dye.
- The runner itself is client HeroScript, not native code. `ReplayAppearance`, `GetNextResult` and `SkipNextResult` run only in HeroScript.

## 3. Research answers

Each question was answered from the client's compiled scripts and the game data. The raw findings are in the private notes. Every answer that is an inference is also listed in section 5.

### 3.1 Which scripts run for a cast

- An ability names its activation script itself. That script plays when the ability is used.
- Every other script is named by an effect of the ability. An effect plays a script in one of two ways. The first is an appearance action inside a sub-effect. The second is the effect's appearance list, which is keyed by the sub-effect's number, counted from 1, and which may mark the script as played on apply.
- Variants of a script (by range, weapon, ammunition or talent) are not chosen on the client. Each variant sits in its own sub-effect, and each sub-effect has conditions that the server checks. The client plays only the scripts of the sub-effects that ran.
- A census of all 108,765 effect records found 71,893 sub-effects that play a script. Of these, 23,191 have conditions. The conditions by name, with the number of sub-effects each gates, are: IfCalledByEffect 10,010; unnamed 8,614; IsAlive 4,845; IsEnemy 1,566; HasEffect 1,423; NOTHasEffect 1,033; IsPlayer 1,006; IfDifficulty 878; InRange 543; Else 521; HasAbility 386; IfElseBlock 286; IsObject 262; IsInCombat 210; IfToughness 192; IfSpellHit 169; NOTPassesConditional 152; ImmuneByResolve 139; RandomChance 128; and NOTIfPrimaryTarget 127. Smaller names are in the census output of `effect_conditions_census`.
- For example, Mortar Volley's long, middle and short range scripts sit in three sub-effects of one effect. Each is gated by an `InRange` condition with a maximum and a minimum distance: 10 and 2.001, then 2 and 1.001, and so on.

### 3.2 Conditions

All 43 condition numbers are named in the game's own enum. Every condition of a step is checked in order, and the first one that fails stops the step.

| Number | Condition | How it is checked |
| --- | --- | --- |
| 1 | Invalid | Passes. |
| 2, 3 | If alerted, if not alerted | The caster's alert state. |
| 4, 5 | If auto-attacking, if not | The caster's auto attack. |
| 6, 7 | If caster body type, if not | Integer list 63 holds body types (`effAppBodyType`: 2 humanoid and so on). |
| 8, 9 | If death blow, if not | The hit killed the target. |
| 10 | If not executed | Integer 58 is an appearance number. A negative number, or one past the count, passes. Otherwise the condition fails when that appearance has already executed. |
| 11, 12 | If has more enemies, if not | The caster has more enemies. |
| 13, 14 | If in combat, if not | The caster is in combat. |
| 15, 16 | If in cover, if not | The caster is in cover. |
| 17, 18 | If effect result, if not | Integer list 59 holds results. The current result matches a value when they are equal, or when one is a glancing critical hit (111) and the other is a critical hit (32) or a glancing hit (63). |
| 19, 20 | If stealthed, if not | The caster is stealthed. |
| 21, 22 | If target body type, if not | As 6 and 7, for the target. |
| 23, 24 | If target is caster, if not | The target is the caster. |
| 25, 26 | If weapon type, if not | Integer 4 is the actor, integer 60 the weapon slot (`cbtSlot`: 2 primary ranged, 3 secondary melee, 4 secondary ranged, 5 primary melee), bool 61 "drawn", and integer list 62 the weapon types (`cbtType`: 2 blaster, 3 lightsaber, 6 rifle, 7 double-bladed lightsaber, 8 cannon and so on). An empty slot fails. Type 1 in the list matches any weapon. |
| 27, 28 | If variable, if not | A script variable has one of the listed values. |
| 29 | Else | Fails when the last step checked passed. Otherwise it passes only when the last step's result was not a pass. |
| 30 | Random chance | Float 80 is a percentage. It passes when the percentage is at least a random draw from 0 to 100. |
| 31, 32 | Is alignment, is not | The caster's alignment. |
| 33, 34 | If target exists, if not | The script has a target. |
| 35 | Is class | The caster's class. |
| 36, 37 | If target is not the local ship, if it is | Space combat. |
| 38 to 41 | Caster and target body size | As the body types, for size. |
| 42, 43 | If mounted, if not | The caster is mounted. |

- After the checks, the client stores the step's result as a pass (1) or a fail (7). A pass sets "last step passed". A fail clears it, unless the failed step had an Else condition. This makes a run of Else steps an if and else-if chain.
- The combat results (`effResult`) that scripts test are 1 hit, 3 resisted, 10 immune, 30 miss, 31 parry, 32 critical hit, 53 deflect, 62 dodge, 63 glancing hit and 111 glancing critical hit. The unused runner OpenHero had used other numbers for miss, dodge, parry and deflect, and those were wrong.

### 3.3 Triggers

- One trigger list waits on caster animation notes and runs each step once. A census of all 20,655 scripts found 7,106 scripts that use it, with 70 different notes. The most used notes are 0 (2,311 scripts), 1 (2,265), 12 (1,691), 7 (1,111), 18 (860), 50 (733), 64 (728), 49 (419), 2 (393) and 51 (355).
- The list for caster notes that repeat is read by the client but used by no script.
- The target note list is used by 119 scripts, with 11 notes: 1 (65 scripts), 12 (18), 47 (15), 50 (12), 0 (4), 48 (4), 2 (2), 99 (2), and 7, 10 and 11 (1 each).
- The projectile lists are keyed by projectile name. The collide list is used by 1,266 scripts, the near list by 382 and the timeout list by 60.
- The guaranteed list is used by 4,336 scripts, and the end list by 395. The client runs the guaranteed steps that have not yet run in a separate pass, after which the end steps run.
- 229 scripts replay the appearance.

### 3.4 Combat results

- Each appearance keeps a list of combat results and a cursor into it. The current result is the one under the cursor.
- The commands that move the cursor (`GetNextResult`, `SkipNextResult`) and `ReplayAppearance` run in the client's scripts, but the code that runs them could not be named. Their behaviour in OpenHero is inferred (section 5).

### 3.5 Animation notes

- The note numbers are the event numbers of the animation files: 7 right weapon fire, 12 right weapon hit, 18 right swing start, 64 left swing start, 65 left weapon hit and so on. Note 0 is the start of a clip, 1 its end and 2 its blend-out.
- A `SetHitNote` command fires a note at once, without waiting for a clip.

### 3.6 End of the script

- The script ends when its appearance ends, by the rule G1 found. At that moment, the guaranteed steps that never ran, and then the end steps, run.

## 4. Changes, in order

1. **Script data at load.** Done. The armory builds a plan for each script an ability plays. A plan holds the parsed script and each effect command's effect, resolved once with its roles, bones and projectile data and without any timing. Scripts the ability names start on its use, and scripts its effects name start on its hit.
2. **The runner.** Done. The runner is plain logic in the world crate (`appearance_script`), with tests. It runs untriggered steps at the start, note and projectile steps when they arrive, and the guaranteed and end steps at the end. It checks every condition by the client's rules, with the defaults in section 5 for state OpenHero does not have.
3. **Inputs.** Done. Each use and hit of an ability with scripts starts its runs. A hit carries its combat result (hit, critical hit, parry, resist). The bodies report every animation note, including the built-in begin, end and blend-out notes. The projectile tracker reports collide, near and timeout events by projectile name. The end of each run's appearance ends the run.
4. **Outputs.** Done, except for animations. `PlayFX` and `PlayProjectile` start their effect under the run's appearance. `StopFX` removes the effects started under its handle at once. Camera shakes, voice cues and weapon commands go to their existing players. `PlayAnim` is only reported in the effect log, because the body still picks the ability's animations itself.
5. **Removal of the old path.** Not done. The old "use" and "hit" lists are still built. They play only when `OPENHERO_OLD_FX` is set, for comparison.
6. **Checks.** Not done.

### Legacy paths that remain

- The armory's `ability_clips_and_fx` still builds the "use" and "hit" lists, with its load-time step filter, its trigger delays and its name rules. The lists play only with `OPENHERO_OLD_FX` set, or for an ability without scripts.
- `legacy_kept_scripts` still chooses which scripts play by their names (range, dual-wield, ammunition, double-bladed, burst, charge and passive-skill rules). It stays until the server-side sub-effect conditions are evaluated. The same rules drop every script whose name ends in `.channel_end`, so the end animation and end effect of a channel, such as Force Lightning's, still do not play. In the game data these scripts start when the channel's effect is removed.
- Sounds named in scripts (`audio_` effects) still play through the older ability sound path, not through the runner.
- The body's driver still chooses the ability's clips from the list the armory builds.
- `openhero/src/epp_runtime.rs` is still in the tree and still unused.

## 5. Inferences

Each of these rules could not be read from the client. OpenHero uses them until better evidence turns up.

1. The guaranteed pass runs when the appearance ends. Its steps play no animations, because the animation they would follow is over.
2. `GetNextResult` and `SkipNextResult` both move the cursor to the next result.
3. A later hit of the same use, such as a channel's next tick, replays the use's script. Every step that waits on a note or a projectile may run once more, and the cursor moves to the next result. Guaranteed and end steps are not replayed. This follows the client's "replay looping appearance" effect trigger. Hits in the same frame are the targets of one area attack and do not replay.
4. Until a hit arrives, a script sees an ordinary hit as its result. The client gets its results with the activation, and OpenHero's fight sends them with each hit.
5. OpenHero's fight does not say how an attack was defended, so a defended attack shows as a parry (31).
6. `If not executed` with appearance number 0 fails when another run of the same script already played its first step for the same use, within 0.05 seconds. Another number is read as a step of the run.
7. The weapon check reads "drawn" as always true.
8. State OpenHero does not have gets a fixed default. Alerted means in combat. Auto-attacking and "has more enemies" are false. Every body is humanoid. Body size checks fail ("if") or pass ("if not"). Alignment and class checks fail. The target is never the local ship. Variables start unset.
9. A random variable roll is seeded by the run, so it is repeatable.
10. Effects that start after the appearance ended (from end steps) live by their own timeouts, and looping ones are not started.
11. An effect slot a script leaves to the default follows the body the script starts on: the caster for a use script and the target for a hit script.
12. The blend-out note (2) arrives together with the end note (1). A clip replaced before its end still reports both notes.
13. A caster note counts for a run only while the caster plays that run's ability animation. Notes from the 0.3 seconds before a run starts are given to it, because the body and the effects hear the same fight event in separate systems.
