# Combat Visual Effects Handoff

## Worktree and Build State

- **Worktree**: `/run/media/system/HD2/working files/OpenHero-combat-vfx`
- **Branch**: `combat-visuals-complete` (branched from `main` at `883799b`; uncommitted, not merged)
- **Main checkout warning**: `/run/media/system/HD2/working files/OpenHero` currently has an unrelated in-progress merge conflict on `flash-hud`. Do not modify that checkout.
- **Incremental build**: Run `./scripts/viewer-quick.sh` from `/run/media/system/HD2/working files/OpenHero-combat-vfx`. That script builds inside the `kjk-dev` distrobox container in 15 to 42 seconds without recompiling Bevy.
- **Launching the viewer**: Run `./target-box/release/openhero` directly on the host so it uses the NVIDIA RTX 3060 Vulkan driver. Launching inside `distrobox enter kjk-dev` falls back to `llvmpipe` and exits.
- **Unit tests**: Run `cargo test --release -p fmt_swtor -p swtor_world -- fx gom::epp actions sfx`. All 52 tests currently pass.
- **Reference specification**: Full SWTOR archive and binary census results are documented in `docs/COMBAT-VFX-REFERENCE.md`.
- **Diagnostic tools**: `crates/cli/examples/vfx_census.rs` re-runs the full archive census, and `crates/cli/examples/vfx_inspect.rs` inspects a single ability's resolved scripts and `.fxspec` nodes.

### Modified and New Files

- `crates/fmt_swtor/src/fxspec.rs` — Fixed curve interpolation (`I`/`O`/`H`), curve loop modes and periods (`O`/`L`/`P` plus `;seconds`), `FxFollower` field names, projector target flags (`_fxProjectOnModelsInFxOnly`, `_fxProjectOnCharacters`, `_fxProjectOnCaster`, `_fxProjectOnTarget`), and missing fields on emitters, lights, lightning, models, projectors, arcs, and sounds.
- `crates/fmt_swtor/src/gom/epp.rs` — Added all 27 `effAppAction_*` command kinds, all 123 `effAppParam_*` keys, all 43 `effAppCondition_*` step conditions, all 19 `effAppActor_*` roles, and all 13 `effAppImplicitVar_*` dynamic bindings from `client.gom`.
- `crates/swtor_world/src/actions.rs` — Preserved `step_conditions` and `stop_effects` on `ScriptPlays`.
- `crates/swtor_world/src/sfx.rs` — Added `_fxAudioStartEvent` reading and stopped skipping numeric `.fxspec` names.
- `crates/swtor_world/src/fx.rs` — Added all 17 `FxTrigger` variants, `apply_implicit_bindings`, multi-hop `.EmitSpec` chaining, scalar and capsule radius parsing, neutral buoyancy (`1.0`) conversion to `(raw - 1.0) * 9.81`, `_fxTintColor` multiplication into `.DiffuseColor`, `fmt_swtor::mat::install_path` material lookup, and `project_on_world` filtering against FX-model-only and character-only projectors.
- `crates/viewer_bodies/src/fx.rs` — Fixed additive RGB fade scaling for `AlphaMode::Add` across billboards, models, projectors, and lightning. Fixed `FxTrail` age-based fading, `FxBillboard` follow displacement integration, `has_unfired_stop_or_timeout` key prefixes, `trigger_matches` default source matching, `FxTimerType::NeverFire` and `ONFXTICK` re-firing, `ActiveTransformer` cycle counts, `ActiveMover` forward fallback and arrival position caching, `StartAttacher` same-frame and detach support, `StopNode` cleanup, `is_ground_bone` foot-bone filtering, `build_debris_picks` grouping, and `owner_caster` channel cancellation.
- `crates/viewer_bodies/src/soft_particle.wgsl` — Wired `SoftParticle_Sharpness` contrast exponent.
- `crates/openhero/src/main.rs` — Added `step_passes` condition filtering, `role_default_bone` fallbacks, `apply_implicit_bindings`, effect-sourced `epp.*` routing to `fx_hit`, bone-aware FX deduplication, `Event::Interrupted` channel cancellation, and `Event::Healed` impact FX cues.

---

## Remaining Ignored Fields and Runtime Assumptions

The list below comes from an automated diff of all 22,595 `.fxspec` files, all 36,804 `.prt` files, and all `Fx*` / `Resolved*` structs against the current renderer.

### Priority 1: Highest Visual Impact

1. **Per-particle random range sampling**
   - `.InitialRotation2D` (2,401 files use `<-180,180,360,0>`), `.DeltaRotation2D` (569 files use `<-1,1,0.5,0>`), `.LifeSpan`, `.InitialParticleVelocity`, `.Trajectory`, and `.NumberToEmit` currently call `.midpoint()`.
   - Symmetric ranges like `<-180,180>` and `<-1,1>` collapse to `0.0`, so particles in a burst all spawn upright with zero spin.
   - Store the full `Range` (min, max, mid, bias) on `ResolvedEmitter` and sample per particle using a deterministic hash seed.

2. **Animated `.XScale2D` and `.YScale2D` curves**
   - Both properties are full `Curve<f32>` timelines in `.prt` files, but `swtor_world/src/fx.rs` samples them once at `t = 0.25` and freezes them as `base_scale: [f32; 2]`.
   - Particles that squash or stretch over their lifetime stay locked to their `t = 0.25` aspect ratio.
   - Store `Curve<f32>` for both axes on `ResolvedEmitter` and `FxBillboard`, and sample them at `(elapsed, lifespan)` each frame.

3. **Lightning UV scrolling and bloom tier**
   - `FxLightning.uv_scroll_rate` and `FxLightning.bloom_mode` are already parsed in `fmt_swtor/src/fxspec.rs`, but `swtor_world/src/fx.rs` does not copy them into `ResolvedLightning`.
   - Copy both fields into `ResolvedLightning` and `FxBeam`, scroll `mat.uv_transform` each frame in `step_fx`, and derive the lightning HDR multiplier from `bloom_mode`.

4. **`FxTransformArc` target overrides**
   - `FxTransformArc.target_loc`, `target_loc_bone`, and `target_offset` are already parsed in `fmt_swtor/src/fxspec.rs`, but `viewer_bodies/src/fx.rs` hardcodes `AttachTarget::Target` and `"vfx_aim01"` for every arc.
   - Copy those three fields into `ResolvedArc` and resolve the arc endpoint from them in `ActionKind::StartArc`.

5. **`.InitialRotation3D` for `GRANNY` 3D mesh bursts**
   - 1,312 `.prt` files author `.InitialRotation3D` (for example `(90,0,0)`, `(0,90,0)`, `(90,90,180)`, or per-axis ranges).
   - `swtor_world/src/fx.rs` ignores this property, so 3D mesh bursts always spawn unrotated.
   - Parse `.InitialRotation3D` in `swtor_world/src/fx.rs` and apply it as the starting rotation of each `GRANNY` piece in `spawn_model_node`.

6. **Model fade-in and fade-out curves**
   - `FxModel.fade_in`, `fade_out`, `how_to_start`, and `how_to_stop` are parsed in `fmt_swtor/src/fxspec.rs`.
   - `swtor_world/src/fx.rs` only uses `fade_in + fade_out` as a duration fallback, and `spawn_model_node` passes `fade_in: None` and `fade_out: None` into `FxTimedMesh`.
   - Pass model fade durations or curves into `ResolvedModel` and `FxTimedMesh` so 3D models fade smoothly on start and stop.

7. **Unemitted `FxTrigger` events**
   - All 17 `FxTrigger` variants are parsed so none misfire at `t = 0`.
   - Eleven variants do not yet emit matching `FxEvent`s in `step_fx_instances`: `OnExpire`, `OnCollide`, `OnLostTarget`, `OnAnimationNote`, `OnTransformStart`, `OnTransformStop`, `OnTransformReverse`, `OnTransformRepeat`, `OnTransformArcApex`, `OnModelFaderRepeat`, and `OnModelFaderReverse`.
   - Emit `TransformStart`, `TransformStop`, `TransformReverse`, `TransformRepeat`, `TransformArcApex` (at `u >= 0.5`), `ModelFaderRepeat`, and `ModelFaderReverse` from the existing `ActiveTransformer`, `ActiveArc`, and `ActiveFader` loops.

### Priority 2: Medium Visual Impact and Runtime Assumptions

8. **`.UseSoftParticles` boolean gate** — 1,011 `.prt` files set `.UseSoftParticles` (`813` false, `198` true). Currently soft particles activate whenever `.SoftParticle_MaxDepth > 0`, even when `.UseSoftParticles=false`.
9. **`_fxUseHue` XML gate** — 24,048 XML emitters carry `_fxUseHue=true`. Currently only `.UseParticleHueing` in `.prt` is checked.
10. **Spot lights (`FxLight.is_spot`, `inner_angle`, `outer_angle`)** — Already parsed, but `spawn_light_node` spawns every light as a `PointLight` instead of a `SpotLight` when `is_spot` is true.
11. **Transformer reverse curves and extra curve shapes** — 13,808 transformers set `_trUseOneReverseCurve=true` with `_trReverseCurveType`, and some use `SQUARE`, `INV_SQUARE`, `TWIST`, or `HOLD`. `ActiveTransformer` currently reuses the forward curve and only implements linear, ease-in, ease-out, and smooth.
12. **`FxFollower` 3-axis movement speed and rotation speed** — `FxFollower.move_speed` and `rotation_speed` are parsed in `fxspec.rs` but ignored in `swtor_world/src/fx.rs`.
13. **`_fxStartTick` and `_fxStopTick`** — Not tracked on `ONFXTICK` nodes, so nodes meant to start or stop on a specific tick number trigger on every tick.
14. **`epp` `StopFx` (`COMMAND_KIND = 11`)** — Parsed into `ScriptPlays.stop_effects`, but `crates/openhero/src/main.rs` does not yet queue timed stop actions from it.
15. **Kit-load-time assumptions in `crates/openhero/src/main.rs`**
    - `ServerTravelTime` (`@trDuration`) is estimated at kit-load time using a fixed `12.0 m` distance instead of the live caster-to-target distance at cast time.
    - `fx.on_appearance_end` adds a fixed `0.6 s` delay instead of using the actual animation clip length.
    - `apply_implicit_bindings` passes `None` for weapon crystal color at kit-load time, so `@param` bindings using `PrimaryMeleeData` do not receive the player's equipped saber color at cast time.
16. **Particle burst caps and mesh-projector approximations**
    - Bursts are capped at 12 billboards (`GRANNY` at 8, continuous bursts at 4).
    - Character and FX-model projectors (`UVSPACE`, `_fxProjectOnModelsInFxOnly`, character-only) are approximated with a `PointLight` flash rather than projecting a texture onto the character or FX mesh.
17. **Minor rendering flags not wired**
    - `FxEmitter.draw_order`, `.DepthBias` (6,866 non-1.0), `.BackFace` (579 false), `.AlphaFalloff` (1,064 non-zero), `.FarAlphaFalloff` (1,420 non-zero), `.CollisionResponse` (`COLLIDE_BOUNCE`/`STOP`/`DIE`), and `_fxCollidable` (18,081 true).

## Verified Unit Rules (Do Not Regress)

- `.Buoyancy` neutral is `1.0` in HeroEngine, not `0.0`. Convert via `(raw - 1.0) * 9.81`.
- `.InitialRotation2D` is authored in degrees. `.DeltaRotation2D`, `.DeltaRotation3D`, and projector `_fxAnimatedRotation` are authored in radians or radians per second.
- `.TrailColor1` and `.TrailColor2` are the fading tail (alpha `0`). `.TrailColor3` and `.TrailColor4` are the bright head (alpha `0.5` to `1.0`).
- Bevy's `AlphaMode::Add` ignores `base_color.a`, so additive materials must multiply their RGB channels by fade.
- Bevy's `StandardMaterial` with `unlit: true` ignores `emissive`, so HDR glow multipliers must go into `base_color` RGB.
