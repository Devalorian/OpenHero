# Reconstructing Area Transitions, Portals, Travel, & Class Arrivals

Design plan for reconstructing SWTOR's server-side area-to-area transitions, taxi/shuttle travel, ship galaxy-map links, and class-specific arrival points from local `world.*`, `tax.*`, `mpn.*`, and `area.dat` data (Slice 10: *"Two areas and the way between them"*).

---

## 1. Local Client Data vs. Server-Side Data

### Available Locally in Client `.tor` / GOM Archives
- **Area & world metadata (`crates/swtor_world/src/arealist.rs`, `areas.rs`):** `world.*` area IDs (`mapDataContainerAreaID`), `area.dat` arrival paths (`arrival_*`), room/portal geometry, and `MapNoteRecord` (`mpn.*`, `known.rs:2134`).
- **Taxi networks (`tax.*`, `crates/fmt_swtor/src/gom/known.rs:2181-2190`):** `TaxiRecord` and `TaxiRoute` definitions (nodes, connections, spline/waypoint paths).
- **Interactive anchors (`plc.*`, `spn.*`):** Ship airlock doors (`plc.location.ship.*.ship_door_interior`), planetary shuttles, flashpoint entrance phase walls, and taxi droids.

### Server-Side Only (Absent from Client Files)
- Explicit `(source_area, trigger_or_placeable) -> (dest_area_id, dest_arrival_name)` teleport bindings
- Class-specific starting `arrival_*` selection (`Area::arrival()` currently picks the first `arrival_*` path regardless of class, `docs/HARDCODED-GAMEPLAY-AUDIT.md:86`)
- Taxi unlock state per character, Quick Travel bind points, and Emergency Fleet Pass cooldowns

---

## 2. Reconstruction Model & Code Attachment Points

### A. Area Transition Graph (`crates/swtor_world/src/travel.rs` + `data/travel/transitions.txt`)
- Define a compact transition table mapping `(source_area_id, anchor_or_trigger_id)` → `(dest_area_id, dest_arrival, condition)`:
  - **Auto-inferred links:** Match ship airlock doors (`ship_door_interior`) to the ship's currently docked planet (`galaxy_location`), and match flashpoint/phase-wall placeables by area FQN stem (e.g. `esseles`, `black_talon`).
  - **Explicit overrides:** `data/travel/transitions.txt` handles planetary orbital stations, elevators between distinct `area.dat` zones, and shuttle transfers.
- **In-session area unloading & reloading (`crates/openhero/src/main.rs`):**
  - Currently OpenHero requires restarting the binary to change areas (`README.md:506`). Add a clean `AreaTransition` state that tears down area entities, evicts `Upgraded*` material caches (`RW-01`), preserves player `Unit` / `quests::Log` / `wardrobe` / `ActiveParty`, shows the SWTOR loading screen (`c1dafeb`), and runs the existing worker-threaded load pipeline (`SpawnerWalk`, `LookPrefetch`, `ArmBuild`).

### B. Class-Specific Arrival Points (`crates/swtor_world/src/areas.rs`)
- Replace `Area::arrival()`'s first-path fallback with a matcher checking `arrival_*` path names against the player's base class/faction (e.g. `jedi_knight`, `republic`, `empire`, `sith_warrior`), falling back to `data/travel/arrivals.txt` and `Collision::spawn_feet` (`8a78272`).

### C. Taxi, Quick Travel, & Ship Galaxy Map (`crates/fmt_swtor/src/gom/known.rs:2190`)
- **Taxi pads (`tax.*`):** Interacting with a taxi droid opens the unlocked destination list from `TaxiRecord`; picking a route spawns a speeder mount and glides the player along the `TaxiRoute` spline (or instant-fades if no spline is present).
- **Quick Travel & Ship Galaxy Map:** Persist discovered bind points (`mpn.*` bind terminals) in `OPENHERO_SETTINGS/travel.txt`; interacting with the player ship's Galaxy Map console lets the player pick any planet in `data/areas.txt` / `mapAreasDataProto` and updates the ship's docked destination (and exterior planet skybox when supported).

---

## 3. Interaction with the Optimization Pass (`docs/OPTIMIZATION-AUDIT.md`)

- **`RW-01` (`Upgraded*` Cache Eviction & GPU DDS — CRITICAL for Multi-Area Sessions):** Currently `Upgraded*` material caches in `crates/viewer` never evict handles on area unload, and uncompressed RGBA8 textures hold permanent CPU copies. Clearing `Upgraded*` + dropping CPU buffers on area teardown is essential so transitioning between 3–4 areas does not leak GBs of RAM/VRAM.
- **`RW-08` (`main.rs` Split & Streaming):** Decomposing `show_area` (currently 1,043 lines inside `main.rs`) into a clean `AreaSession` lifecycle makes area-to-area unloading/reloading safe and maintainable.
- **`OPT-21` (`arealist::resolve_ids`):** Parallelizing `area.dat` validation speeds up dynamic discovery from `mapAreasDataProto`.
- **`RW-05` & `RW-06` (`PrototypeCatalog` & `AppearanceCache`):** Keeping `SharedInstall`, `SharedCatalog`, `AppearanceCache`, and `prepare_clips` alive across area transitions makes the second area load dramatically faster than the first.

---

## 4. Suggested Rollout Order

1. **Phase A (pure Rust, unit-testable without SWTOR):** Implement `TransitionGraph`, `data/travel/{transitions,arrivals}.txt`, class-aware `Area::arrival()`, and `travel.txt` bind-point persistence.
2. **Phase B (after `RW-01` cache eviction + `RW-08` `show_area` cleanup):** Enable in-session `AreaTransition` teardown/reload behind the loading screen without restarting OpenHero.
3. **Phase C (travel UX):** Wire `tax.*` speeder rides, Quick Travel bind points, and the player ship's Galaxy Map console.
