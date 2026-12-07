# Movement and Combat Functional Specification

This document defines the clean-room functional and interface specification for character movement, locomotion physics, world collision, animation driving, combat facing, projectile lifecycle events, cover geometry, and combat logging in OpenHero. It pairs with the machine-readable schema in `movement-combat-spec.json`.

## Coordinate Scale and Simulation Split

All world-space positions, distances, speeds, and accelerations use world units where 1.0 unit equals 10.0 meters.

Character simulation is divided into two layers.

- The real-time frame loop handles horizontal locomotion, gravity, air steering, slope slipping, ground snapping, collision resolution, boundary leashing, unstuck detection, animation network parameters, upper-body aiming, projectile flight triggers, and cover point queries.
- The gameplay rules layer handles ability eligibility, cooldowns, global cooldowns, resource costs, damage and healing formulas, buff and debuff ticks, threat tables, combat rolls, and character state serialization.

## Ground Movement and Arrival Damping

Each frame, a grounded character in the active moving state converts its heading from degrees to radians (`radians = degrees * pi / 180`), computes horizontal displacement `(-cos(heading), 0, -sin(heading)) * speed * dt`, and advances through the world collision solver.

Non-player characters approaching a destination point damp their speed linearly once their distance to the destination falls below `0.25 * speed`. At the end of each frame, measured character velocity is computed as `(currentPosition - previousPosition - teleportDisplacement) / dt`, and any pending teleport displacement is cleared.

Walk, run, sprint, and backpedal speeds are supplied dynamically by the character's movement state rather than fixed in the physics integrator. A bearing angle of `95.0` degrees separates forward movement from backpedaling. Standard locomotion turning uses a normal turn rate of `360.0` degrees per second and a fast turn rate of `1440.0` degrees per second.

## Gravity, Air Control, and Slope Slipping

When a character jumps or leaves walkable ground, vertical and horizontal motion follow an explicit per-frame integrator.

1. Vertical velocity accelerates downward at `-2.5` world units per second squared (`-25.0 m/s^2`) and clamps to a terminal velocity of `-7.0` world units per second (`-70.0 m/s`).
2. Horizontal velocity steers toward the desired horizontal velocity using `alpha = min(dt, 1.0)` via `v = v + (desired - v) * alpha`. Horizontal components with magnitude below `0.0001` world units per second snap to `0.0`.
3. Total fall distance accumulates `-vy * dt` each frame while airborne.

Default freefall transition thresholds are `-0.6` world units per second (`-6.0 m/s`) for vertical velocity and `0.25` world units (`2.5 m`) for vertical drop distance.

When a character stands on a surface steeper than the configured slip angle (default reference check `30.0` degrees, compared via `sin(angle)`), the downhill vector is computed as `normalize(cross(cross(normal, (0, -1, 0)), normal))`. Velocity is projected onto that downhill vector with `max(dot(v, downhill), 0.0)` so the character slides down the slope without climbing it.

## Collision, Ground Snapping, Leashing, and Unstuck Recovery

- **Collision resolution.** Character displacement is resolved against world geometry using a `0.95` surface-normal dot-product threshold for wall slides and `0.96` / `0.04` step blend weights. Vertical character bounding queries use a `0.17` world unit (`1.7 m`) eye-height offset and `0.1` world unit (`1.0 m`) vertical clearance steps.
- **Ground snapping.** Ground snapping probes downward by `0.2` world units (`2.0 m`) with a default `0.05` world unit (`0.5 m`) snap tolerance. Before applying a ground snap on the player character, the engine queries whether the character is currently casting or channeling an ability.
- **Movement leashing.** When a horizontal boundary leash is active for a player character (defined by an enabled flag, a center point, and a maximum radius), the engine checks squared horizontal distance from the leash center. If the character moves outside `maxRadius^2` by more than `1e-10` squared world units, the character's horizontal coordinates are restored to the previous frame's position while preserving vertical height.
- **Unstuck recovery.** If the local player character is falling or slipping and moves by less than `1e-10` squared world units per frame, a stuck timer accumulates frame delta time. Once the timer reaches `1.0` second, an unstuck recovery callback fires; otherwise the timer resets to `0.0`.

## Combat Facing, Aiming, and Impact Quadrants

Upper-body and head aiming wraps yaw deltas into `[-180.0, +180.0]` degrees, applies a vertical target offset of `0.18` world units (`1.8 m`), and blends aim angles using turn rates of `720.0`, `150.0`, `120.0`, `100.0`, and `45.0` degrees per second.

Incoming attack direction is classified into four quadrants relative to the defender's facing by wrapping the relative angle into `[-180.0, +180.0]` degrees and splitting at `45.0` degrees (front) and `135.0` degrees (rear), with angles between `45.0` and `135.0` degrees classified as left or right flank hits.

## Animation Metadata Format (`<aam>`) and Control Parameters

Character animation metadata files use an XML document with root element `<aam>` and eight top-level sections: `header`, `inputs`, `events`, `masks`, `networks`, `switches`, `overlays`, and `actions`.

- **Reserved event IDs.** Event IDs `0`, `1`, and `2` are reserved for action begin, action end, and blend-out. Custom clip events (such as weapon strike frames and footsteps) are declared in `<events>` and stored in animation event tracks; firing or skipping an event invokes the gameplay event callback.
- **Network update strategies.** Sub-networks specify an `updateStrategy` of `always`, `changed`, or `once`, along with blend-in time, blend-out time, expiration duration, and maximum LOD.
- **Action flags.** Each action entry supports boolean and timing flags for full-body locking, character lock, snap blending, holding past end, locking until end, ambient playback, ambient termination, mask-based stopping, immediate playback, transition insertion when behind or hiding, duration mode, follow-up actions, and rejection handling.
- **Control parameters.** Locomotion, combat, weapon, stance, posture, stealth, stun, knockdown, death, cover, and aiming states are driven through named animation network control parameters, enumerated completely in `movement-combat-spec.json`.

## Projectile Events, Cover Geometry, and Combat Logs

- **Projectile lifecycle.** Projectiles are tracked by transaction ID and support registration, unregistration, target reassignment, collision triggers, near-miss triggers, timeout triggers, cover-state queries, and effect-event execution callbacks.
- **Cover geometry.** World cover points define a type (`AUTOMATIC`, `MANUAL`, or `EXCLUSION`), a dirty flag, an edge anchor point (`vec3`), an edge length (`float`), and an edge direction (`vec3`). Characters also expose portable-cover and active-cover-object state alongside stealth state and melee reach.
- **Collision capsule sizing.** Character collision uses a single universal sweep solver with an `8 cm` (`0.008` world unit) margin, `0.04` / `0.96` step blends, `2.0 m` ground-snap probe, `1.7 m` eye height, `1.0 m` midpoint offset, and `±0.95` normal dot thresholds against each character's runtime collision radius rather than a hardcoded per-body-type radius table.
- **Space combat overlay contract.** Space combat flight controllers enforce `±80°` pitch/aim limits and `±45°`/`±90°`/`±135°` quadrant thresholds, and push firing arcs, missile lock arcs, aiming pips, speed readouts, and blaster, engine, and shield power levels to the space overlay Flash movie.
- **Pathability table contract.** `server/tbl/kynpathability.tbl` maps `<assetSpec pathType="...">` entries to three navigation terrain states: `PT_WALKABLE`, `PT_WALKABLE_AVOID`, and `PT_NOT_WALKABLE`. Runtime NPC pathfinding executes on the server rather than the client.
- **Combat logs.** Combat log output writes plain text files into a `CombatLogs` directory using filenames prefixed with `combat_` and ending in `.txt`.

## Open Specification Gaps

The following gameplay-layer behaviors live in script or server data rather than the native client engine.

1. Client-side ability queue window timing, castbar prediction, and local cooldown synchronization rules in gameplay scripts.
