# Lighting and Combat Visual Effects Specification

This specification describes the observable file formats, shader contracts, rendering stages, and combat visual-effects budgeting behavior that OpenHero implements to match Star Wars: The Old Republic. Its machine-readable companion lives in `lighting-vfx-spec.json`.

## Placed Room Light Properties

Every `\engine\light.lit` placement inside `room.dat` carries 32-bit binary property identifiers. The table below lists all 24 primary lighting properties, their types, and their runtime clamp bounds.

| Property ID (Hex) | Property ID (u32) | Name | Value Type | Runtime Clamp and Behavior |
| --- | --- | --- | --- | --- |
| `0x36a29a30` | `916625968` | `LightType` | Enum | Selects directional, omni, spot, or projected light type. |
| `0xa67ae663` | `2793072227` | `Color` | `vec4` RGBA | Linear RGBA light colour. |
| `0x16e929fd` | `384379389` | `Range` | Decimal string or `f32` | Light influence radius. |
| `0xbc68cff3` | `3160985587` | `Intensity` | Decimal string | Light intensity multiplier. |
| `0xcf95209d` | `3482656925` | `InnerAngle` | `f32` radians | Spotlight inner cone half-angle. |
| `0x8fbc0a98` | `2411465368` | `OuterAngle` | `f32` radians | Spotlight outer cone half-angle. |
| `0x429c878a` | `1117554570` | `RampMap` | Texture path | Attenuation ramp texture. |
| `0x6c84a1cd` | `1820631501` | `IlluminationMap` | Texture path | Projected lens or gobo texture. |
| `0x3b92d7b4` | `999479220` | `Falloff` | String | Distance falloff mode or curve. |
| `0x279a7732` | `664434482` | `RestrictToRoom` | `bool` | Confines light contribution to its owning room. |
| `0x01cdb4fd` | `30258429` | `Reflect` | `bool` | Enables specular reflection contribution. |
| `0x26794861` | `645482593` | `DoBump` | `bool` | Enables normal-mapped lighting. |
| `0x3ee0998e` | `1054906766` | `DoSpecular` | `bool` | Enables specular highlights. |
| `0xc5b29609` | `3316815369` | `DoHeightmaps` | `bool` | Allows the light to illuminate terrain heightmaps. |
| `0x925224ae` | `2454856878` | `DoGranny` | `bool` | Allows the light to illuminate static world models. |
| `0x0d59b255` | `223982165` | `DoCharacters` | `bool` | Allows the light to illuminate characters. |
| `0x3902c81a` | `956483610` | `DoSpeedTree` | `bool` | Allows the light to illuminate trees and foliage. |
| `0xb37cb64c` | `3011294796` | `DoWater` | `bool` | Allows the light to illuminate water surfaces. |
| `0xdbcfd77f` | `3687831423` | `CastsShadows` | `bool` | Enables per-lamp shadow casting. |
| `0xea6e4f13` | `3933097747` | `ShadowAngle` | `f32` radians | Clamped to `0.7853982` through `1.5707964` (45 to 90 degrees). |
| `0x1be9d670` | `468309616` | `ShadowDeadZone` | `f32` | Clamped to a minimum of `0.01`. |
| `0x00e272d3` | `14840531` | `ShadowDepthBiasModifier` | `f32` | Per-lamp shadow depth bias adjustment. |
| `0x373e229e` | `926818974` | `CubeShadows` | `bool` | Disabled at runtime; omnidirectional cube shadows are inactive. |
| `0x6cb280ce` | `1823637710` | `SourceOffset` | `f32` | Offsets the effective light origin along its aim axis. |

Three auxiliary property identifiers also appear in `room.dat` light records: `0xb4375ba7` is an ignored float field, `0x71a31565` stores a 3-bit unsigned integer flag, and `0x94ee4662` acts as a secondary color alias.

### LightType Enum Values

The `LightType` property (`0x36a29a30`) encodes one of seven sequential integer values.

| Integer Value | Enum Name |
| --- | --- |
| `0` | `HSLEnumUndefined` |
| `1` | `DIRECTIONAL` |
| `2` | `OMNI` |
| `3` | `SPOT` |
| `4` | `PROJECTED` |
| `5` | `UNKNOWN` |
| `6` | `END_VALUE` |

## Environment Lighting Models and Budgets

Area lighting profiles support three static lighting models (`ambient_diffuse`, `three_point`, and `textured`) and two dynamic lighting models (`ambient_diffuse` and `three_point`). Profile properties use seven value types: boolean, float, color, string, color list, float timeline, and color timeline. Spatial environment regions blend smoothly over the active room profile using a percentage override weight.

Room visibility uses a portal-and-cell graph linking rooms through `\engine\portal.p` doorway portals and room bounds. Active lights and shadows are capped by the configuration keys `StaticLightsLimit`, `StaticLightsCompareValueLimit`, `DynamicLightsLimit`, `DynamicLightsCompareValueLimit`, `ShadowLimit`, `Graphics_ShadowQuality`, `Graphics_ShadowMapCascades`, `Graphics_ShadowMapResolution`, `ShadowMapCameraDepth`, `ShadowMapCameraDistance`, `Graphics_Bloom`, and `Graphics_SSAO`. Directional shadows support up to 8 cascades.

## Forward Rendering Stage Order

The rendering pipeline uses a multi-pass forward architecture that stays identical across both DX9 and DX12 backends.

1. Depth prepass writing scene depth for SSAO and depth-tested soft particles.
2. Directional cascaded shadow maps (up to 8 cascades) and point or spot light shadow maps.
3. Skyscene pass.
4. Opaque geometry base pass with directional and environment lighting.
5. Additive per-light forward passes for omni, spot, and box-bounded room lights.
6. Surface decals and projected light or telegraph decals.
7. Alpha-masked and lit transparent surfaces.
8. Distance-sorted unlit transparency, particles, trails, lightning strips, and blaster bolts.
9. Screen distortion and hologram or Force ghost character overlays.
10. SSAO evaluation and blur.
11. Multi-tap bloom blur and bloom composite with integrated FXAA.
12. Color lookup table remap, depth of field, and optional colorblind post-processing.

## Shader Bundle Format and Parameter Contracts

Compiled shaders are packaged in `shaders/shaders.bin`. The file starts with a 16-byte header (`version = 5`, `entry_count = 642`), followed by 642 fixed-size 192-byte index entries (`effect_name[75]`, `permutation_name[75]`, 2 padding bytes, and ten 32-bit metadata integers where field 8 records the shader blob byte size). Compiled Shader Model 3.0 vertex and pixel shader blobs with constant tables follow sequentially after the index table.

The key shader parameter contracts are summarized below and listed in full inside `lighting-vfx-spec.json` alongside all 69 runtime material definitions.

- **World surfaces (`Uber`).** Reads fog parameters (`FogColor0`, `FogColorRange`, `FogColorSky`, `IsTwoColorFog`, `FogParams0`, `FogParams1`), shadow toggles (`SampleShadows`, `DisableSelfShadowing`), alpha cutoff (`AlphaRef`, `DiffuseTextureAlphaMax`), and bloom mask control (`alphaAsBloomAmount`).
- **Bloom and anti-aliasing (`BloomBlurPass`, `BloomComposite`).** `BloomBlurPass` applies `filterTaps` to the scene buffer, and `BloomComposite` combines the bloom buffers with `bloomParams`, `screenSize`, `renderTargetSize`, and FXAA thresholds (`fxaaQualitySubpix`, `fxaaQualityEdgeThreshold`, `fxaaQualityEdgeThresholdMin`).
- **Particles (`Particle`, `ParticleHue`, `ParticleSecondTexture`).** Sample `diffuseMapSampler` and `zPrePassDepthTextureSampler` using `SoftParticleParams`, `bloomMaterialParams`, fog parameters, 3-to-4-stop hue ramps (`ParticleHue0` through `ParticleHue3`), and optional second-texture alpha erosion (`ParticleTexture2`, `ParticleParams0`).
- **Blaster bolts (`BlasterBolt`).** Uses a dedicated batched shader reading `ParticleHue0` through `ParticleHue2`, `bloomMaterialParams`, fog parameters, and `diffuseMapSampler`.
- **Dual-layer ground projectors (`Projection_Dual_Planar_ADD`).** Reads `diffuseLightColor`, `projectTwoSided`, `projectorColor`, `projectorFalloff`, `projector2Falloff`, and per-layer hue ramps (`projectorHue0` through `projectorHue2` and `projector2Hue0` through `projector2Hue2`).
- **Character overlays (`Holo`, `ForceGhost`).** `Holo` animates scanlines with `Clock` and `projectorHue0` through `projectorHue3`. `ForceGhost` applies `hologramConstants`, `ParticleHue0`, and Gaussian blur controls.

## Combat Visual Effects Execution and Budgeting

Ability appearance scripts trigger projectile lifecycle events (`OnProjectileCollide`, `OnProjectileNear`, and `OnProjectileTimeout`) tracked per combat transaction. Blaster bolts use a dedicated batched geometry path with reusable visual configurations instead of spawning separate generic particle emitters per shot.

Each `.fxspec` asset instantiates a timed graph of effect nodes covering group timers, particle emitters (`point`, `box`, `ellipsoid`, `capsule`, and `spray`), 3D effect models, dynamic lights, procedural lightning strips, surface projectors, audio cues, dynamic reparenting attachers, model alpha faders, transform and parabolic arc animators, and spring followers. Particle rendering batches work into five geometry types: billboards, 3D meshes, nested `.fxspec` spawns, trail ribbons (plus optional full-screen trail accumulation via `PostAccumBlend`), and lightning strips.

### Combat FX Relevance and Budget Controller

To keep frame rates steady during dense group combat, active effects are budgeted by a proportional-derivative (PD) feedback controller configured by `FxLimit` and `FxRelevance`.

1. **Per-frame threshold update.** Count currently active effects (`active_count`) and compute `error = 1.0 - (active_count / max_fx_limit)` and `delta_error = error - prev_error`. Compute `adjustment = (error * kp + delta_error * kd) * dt`, then update `threshold = clamp(threshold - adjustment, min_threshold, max_threshold)`. When active effects exceed `max_fx_limit`, `error` becomes negative and `threshold` rises smoothly to cull lower-priority effects without sudden pop-in.
2. **Per-effect relevance score.** For an effect at `fx_pos` with bounding radius `radius`, compute Euclidean distance `d` from the camera. Evaluate angular screen coverage `angular = min(1.0, (2.0 * radius) / (d * fov_scale))` and linear distance falloff `linear = 1.0 - (d / max_distance)`. The effect's relevance score is `max(angular, linear)`. Effects scoring below `threshold` are throttled or skipped.
