# Cutscene and Conversation Runtime Specification

This specification describes the observable cinematic mode, camera interpolation, depth of field, hologram rendering, facial animation blending, stage asset, and pre-rendered video behaviors that OpenHero implements for Star Wars: The Old Republic conversations and cutscenes. Its machine-readable companion lives in [cutscene-spec.json](file:///run/media/system/HD2/working%20files/OpenHero/docs/cutscene-spec.json).

## Runtime Architecture Split

Conversation flow, branching, condition evaluation, and timeline action scheduling live in game scripts and data records rather than in the core engine runtime. The engine provides the low-level primitives that scripts drive during a cutscene. Those primitives cover cinematic lighting, conversation depth of field, timed camera moves and pans, hologram rendering, skeletal facial animation blending, stage markers, character posture inputs, and pre-rendered Bink video playback.

## Cinematic Mode and Lighting

### Entering and Exiting Cinematic Mode

Entering cinematic mode switches the renderer into its cinematic lighting and shadow state, enables conversation depth of field when permitted by graphics settings, and transitions world effect and visibility buckets into cinematic mode. Leaving cinematic mode turns off conversation depth of field, restores normal cloth simulation (`DoClothSimulation` set to `true`), restores non-cinematic lighting state, and resets the runtime cinematic light override to `(-30.0, 40.0, 100.0, true)`.

Conversation cloth simulation is controlled separately by `DoClothSimInConversation`.

### Default Cinematic Lighting Rig

The cinematic lighting rig combines a camera-relative directional key light with an angled ambient fill tint and self-shadowing. The table below lists the ten configuration keys and their default values.

| Configuration Key | Type | Default Value | Purpose |
| --- | --- | --- | --- |
| `CinematicSelfShadow` | `bool` | `true` | Enables character self-shadowing during cutscenes. |
| `CinematicAmbientRed` | `f32` | `0.19` | Red channel of the cinematic ambient fill color. |
| `CinematicAmbientGreen` | `f32` | `0.19` | Green channel of the cinematic ambient fill color. |
| `CinematicAmbientBlue` | `f32` | `0.22` | Blue channel of the cinematic ambient fill color. |
| `CinematicAmbientHorizontal` | `f32` | `-30.0` | Horizontal angle in degrees for cinematic ambient fill. |
| `CinematicAmbientVertical` | `f32` | `-15.0` | Vertical angle in degrees for cinematic ambient fill. |
| `CinematicUseDirectionalLight` | `f32` | `1.0` | Enables the camera-relative cinematic directional key light. |
| `CinematicDirectionalHorizontal` | `f32` | `50.0` | Horizontal angle in degrees for the directional key light. |
| `CinematicDirectionalVertical` | `f32` | `45.0` | Vertical angle in degrees for the directional key light. |
| `CinematicDirectionalIntensity` | `f32` | `1.0` | Intensity multiplier for the directional key light. |

Runtime lighting overrides accept `(horizontal_angle, vertical_angle, distance_or_scale, enabled)`. The renderer multiplies the third float argument by `10.0` before storing the override, which matches the exit-cinematic reset value `(-30.0, 40.0, 100.0, true)`.

## Conversation Depth of Field

Conversation depth of field is gated by `Graphics_ConversationDepthOfField` and `AllowDepthOfField`. When active, the post-processing pipeline accepts smooth target transitions for both focus depth and blur range.

- **Range parameters.** Accepts `(near_range, far_range, blur_max, transition_time)`. The renderer clamps `near_range`, `far_range`, and `transition_time` to a minimum of `0.0`, and clamps `blur_max` to the range `0.1` through `0.935`. When `transition_time` is `0.0` or less, the current range values snap immediately to the new targets.
- **Focus depth.** Accepts `(focus_depth, transition_time)`. The renderer clamps `transition_time` to a minimum of `0.0`, and snaps the current focus depth immediately when `transition_time` is `0.0` or less.
- **Focus visualization.** An optional debug toggle visualizes the in-focus depth band.

## Camera Interpolation and Easing Curves

Timed cutscene camera transitions support four completion events (`OnCameraMoveToDone`, `OnCameraPanDone`, `OnCameraZoomDone`, and `OnCameraLookAtNextDone`).

### Timed Position Moves

A camera position move interpolates from `start_pos` to `end_pos` over `[start_time, end_time]` using normalized progress `t = (now - start_time) / (end_time - start_time)` evaluated through one of the eight easing curves below. When `now` reaches `end_time`, the camera snaps to `end_pos` and fires `OnCameraMoveToDone`.

### Incremental Camera Pans

Timed camera pans apply rotation incrementally rather than overwriting absolute orientation each frame. While `progress < 1.0`, the camera advances `step = clamp(dt / duration, 0.0, 1.0)` and `next_progress = min(progress + step, 1.0)`. It evaluates the easing curve at both `next_progress` and `progress`, takes their difference `delta_weight = curve(next_progress) - curve(progress)`, multiplies the total `(pitch, yaw, roll)` delta by `delta_weight`, and applies that incremental rotation in either local or world space. When `progress` reaches `1.0`, the camera fires `OnCameraPanDone`.

In free-look and orbit camera modes, camera pitch is clamped to `[-pi/2, +pi/2]` (`-1.5707964` to `+1.5707964` radians).

### Easing Curve Formulas

Camera and timeline vector interpolation supports eight curve modes, where `t` is normalized time in `[0.0, 1.0]` and `u = 1.0 - t`.

| Curve Index | Curve Name | Formula |
| --- | --- | --- |
| `0` | `LINEAR` | `start + (end - start) * t` |
| `1` | `HOLD` | `start` (also used as out-of-range fallback) |
| `2` | `EASE_OUT` | `end + (start - end) * u^3` (cubic ease-out) |
| `3` | `EASE_IN` | `start + (end - start) * t^3` (cubic ease-in) |
| `4` | `SMOOTH` | `start * u^3 + start * 3*u^2*t + end * 3*u*t^2 + end * t^3` (cubic smoothstep `3t^2 - 2t^3`) |
| `5` | `TWIST` | `start * u^3 + end * 3*u^2*t + start * 3*u*t^2 + end * t^3` (swapped cubic Bezier) |
| `6` | `INV_SQUARE` | `end + (start - end) * u^2` (quadratic ease-out) |
| `7` | `SQUARE` | `start + (end - start) * t^2` (quadratic ease-in) |

## Hologram Rendering Contract

Hologram mode activates core hologram rendering when the mode value equals `2`, and disables it for other values. The `Holo` material uses `DiffuseMap`, `projectorColor` (default `1, 1, 1, 1`), four indexed hue ramp colors (`projectorHue0` through `projectorHue3`), a scanline color, and the light ramp texture `/art/lights/holo_lightramp_v04`.

Additional hologram shader controls accept a 4-component parameter vector, three float parameters (with the third truncated to a whole number), and an integer parameter clamped to `1` through `31`.

### Default Hologram Color Ramp

When no custom hologram palette is specified, the renderer loads the following five default RGBA colors.

| Slot | Shader Uniform | Default RGBA Float | Equivalent 8-bit RGB |
| --- | --- | --- | --- |
| `0` | `projectorHue0` | `(0.129412, 0.937255, 0.976471, 1.0)` | `(33, 239, 249)` |
| `1` | `projectorHue1` | `(0.203922, 0.627451, 0.792157, 1.0)` | `(52, 160, 202)` |
| `2` | `projectorHue2` | `(0.168627, 0.274510, 0.486275, 1.0)` | `(43, 70, 124)` |
| `3` | `projectorHue3` | `(0.011765, 0.023529, 0.047059, 1.0)` | `(3, 6, 12)` |
| Scanline | Scanline color | `(0.129412, 0.129412, 0.129412, 1.0)` | `(33, 33, 33)` |

Custom hologram palettes supply five RGB colors (`w = 0.0`): indices `0` through `3` for the four hue stops and a fifth color for scanlines.

## Facial Animation and Lip-Sync Blending

Facial animation and lip-sync clips are driven by FaceFX actor and animation set assets bound to a character's Granny skeleton by matching bone names.

1. **Fade-in ramp.** When a facial animation starts, its blend weight ramps linearly from `0.0` to `1.0` at `4.0` per second (`0.25`-second fade-in), clamped to `1.0`.
2. **Per-bone blending.** For every mapped facial bone each frame, the engine evaluates the FaceFX local bone transform, performs shortest-arc quaternion spherical linear interpolation (SLERP) with the character's animated bone rotation using the current blend weight, composes the result with the bone's base quaternion, and blends translation and scale onto the skeletal pose.

## Stages, Posture Inputs, and Pre-Rendered Videos

### World Stages and Offscreen Virtual Stages

World conversation stages use stage mark placements (such as actor marks `NPC1` and `NPC2`, camera marks, and light marks) and placeholder staging meshes under `/engine/staging/` (`engine_staging_human_01.gr2` through `_05.gr2`, `engine_staging_camera.gr2`, and `engine_staging_pointlight.gr2`). Offscreen UI viewports (such as character previews and icon rendering) use a separate virtual-stage render-target system with its own camera, node membership list, and optional bone-attached camera support.

### Character Posture Inputs

Conversation posture overrides drive the character animation graph through two posture inputs: `input_Posture` for the active posture and `input_OverridePosture` for temporary overrides.

### Pre-Rendered Bink Videos

Pre-rendered cinematic movies resolve paths under `\Movies\` and `\Movies\shared\`. Before starting video playback, the client activates the audio mix snapshot `mixsnapshot_prerendered_cinematic` and passes the current movie volume to the video player.
