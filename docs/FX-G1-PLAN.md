# Plan for item G1: effect and node lifetimes from the client's rules

Item G1 replaces OpenHero's guessed effect and node lifetimes with the rules the client follows. The rules are recorded in `FX-PARITY-AUDIT.md`, under unknown 5. This plan lists what changes, in what order, and what must be checked before the change is handed over.

## 1. Two questions to answer first

The change cannot be finished safely until these two questions are answered. Both are about the client, so both are research in the client binary.

1. **Do live particles keep drawing after their effect is removed?** The client removes most effects at the moment their appearance ends. A hit appearance usually has no caster animation and no projectile, so its effects are removed as soon as its steps have run. If live particles vanished with the effect, hit sparks would never be seen. So the client probably lets live particles finish, but this is inferred. The answer decides what OpenHero does when it removes an effect.
2. **Does any node class stop itself?** OpenHero currently ends models, emitters, projectors and lights after their authored duration, or after their particle lifespan for emitters. Whether the client does the same for any of them was not read. Lightning nodes are also unread. Each node class must be checked, because removing a real rule would leave nodes running forever.

## 2. The rules to implement

These rules come from the audit. Each one is observed in the client unless it is marked as inferred.

**Nodes.**

- A node stops only through its stop trigger (`_fxWhenToStop`, `_fxStopFxName` and `_fxStopDelay`), unless question 2 finds a class that stops itself.
- Starting and stopping use the same delay rule. A delay above zero waits that long. Otherwise the action happens at once.

**Groups.**

- A group's timer type decides what its fire rate does. A `NEVERFIRE` group never fires. A `ONESHOT` group stops itself when its fire-rate timer fires. A `TICKER` group raises a tick event each time its fire-rate timer fires.
- A group's timeout only raises the timeout event. It does not stop the group, and it does not stop the group's children.
- Stopping a group raises its stop event and cancels its fire-rate timer. It does not stop its children, and it does not cancel its timeout.

**The master group and the whole effect.**

- When the master's timeout passes, the client cancels every node's timers, raises the timeout event and destroys the effect.
- When the master stops, it raises its stop event. If no timeout is pending, the effect is destroyed 5 seconds later.

**Appearances.** An appearance is one run of an ability's appearance script. In OpenHero, each effect cue (an ability's use, or its hit) stands for one appearance.

- After an appearance's steps have run, the appearance ends at once, unless it is waiting on a caster animation or a projectile.
- An appearance that played a caster animation ends when one of these happens:
  - The animation action finishes. Its effects end in the usual way.
  - The caster starts another ability's animation. Its effects end at once.
  - The ability's activation ends, for an ability with a cast or channel time. Its effects end in the usual way if the ability succeeded, and at once if it failed or was interrupted. That the time checked is the cast or channel time is inferred.
  - The caster dies, or is interrupted, stunned or knocked back. Its effects end at once. Which caster events the client uses here was not found, so this list is inferred.
- An appearance that launched a projectile ends 1 second after the projectile arrives. Its effects end in the usual way.
- Ending effects in the usual way means this: an effect with a master timeout keeps running until the timeout destroys it, and an effect without one is removed at once.
- Ending effects at once means every effect of the appearance is removed at once.
- The `StopFX` command removes the effect stored under its handle at once.

## 3. Changes, in order

Each step builds and runs on its own, so a mistake can be found at the step that made it.

1. **Appearance data.** The ability script mapper records, for each appearance script, whether it plays a caster animation and whether it launches a projectile. The armory stores this with the ability's resolved effects for its use and its hit.
2. **Appearance runtime.** A new appearance record is kept for each effect cue. It holds the caster, the ability, the effects it started, and what it waits on. The effect graph removes an effect when its appearance ends, by the rules in section 2.
3. **Appearance end signals.** OpenHero's game already raises events for a broken cast, an interruption and a death. The plan adds these signals:
   - the end of the caster's ability animation, from the body animation player;
   - the start of the caster's next ability animation;
   - the end of a cast or channel, with its success or failure;
   - the arrival of each projectile, with the 1-second wait after it.
4. **Master and group rules.** The effect graph follows the master and group rules in section 2. A group timeout no longer stops the group. A stopped master is destroyed after 5 seconds instead of 1.5 seconds.
5. **Node rules.** The guessed node lifetimes are removed, by the answer to question 2.
6. **`StopFX`.** The script's `StopFX` command removes the effect stored under its handle at once, at the time of its step. It replaces the current timed stop.
7. **Sound guard.** The guard that keeps guessed lifetimes from cutting looping sounds is removed, because no guessed lifetime remains.

## 4. Legacy code that this change replaces

Each of these is removed in the step named. Anything not removed is listed in the handoff.

| Legacy code | What it does now | Step |
| --- | --- | --- |
| The run-time table at effect spawn | Guesses each effect's run time from the cast time, the channel time, the buff time, the master timeout, or 4 seconds. Clamps them to between 0.3 and 16 seconds. | 2 |
| The effect's maximum age and the 1.5-second stop grace | Ends an effect when its guessed run time passes. | 2 and 4 |
| The effect stop list | Removes only channel effects when a cast is broken or interrupted, and every effect when a unit dies. | 3 |
| The projectile arrival shortcut | Ends a projectile effect 0.15 seconds after its mover arrives. | 3 |
| Group timeouts that raise a stop event | Stops a group when its timeout passes. | 4 |
| Node timeouts from model, projector and light durations and from emitter particle lifespans | Ends a node after a guessed time. | 5 |
| The timed stop from `StopFX` | Stops an effect at a fixed time after the cast starts. | 6 |
| The guessed-end guard on sound stops | Keeps guessed lifetimes from stopping sounds. | 7 |

These paths are not changed by G1, and they stay listed as legacy:

- the tick rates guessed from control script names (`LightsaberSparks`, `Hatred` and `effFxControlScript`);
- the tick rate guessed for channels, between 0.25 and 1 second;
- the clamp of an authored fire rate to between 0.08 and 5 seconds;
- the cutscene stop, which ends an effect as a timeout would;
- the appearance-script runtime in the `openhero` crate, which no code uses yet.

## 5. Checks before handover

- Audit the full diff against the rules in section 2.
- Trace five real abilities through the compiled engine, from the game event to the removal of each effect. The five abilities should cover an instant melee attack with a caster animation, a blaster or thrown projectile, a channel, a cast-time ability, and a hit appearance with no animation or projectile. For each effect, record when it starts, when its appearance ends, and when it is removed. Also record which sounds start and stop.
- Count how many of the 22,595 effects change their lifetime, and by how much, for the abilities the game loads.
- Hand the build to the user for a visual and audio check.
