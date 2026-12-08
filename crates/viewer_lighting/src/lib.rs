//! Room lighting for the OpenHero program: how a room's lighting profile
//! becomes Bevy lights, and how those lights follow the player.
//!
//! An area's lighting is read before its scene is built, into
//! [`AreaLighting`]. Each room keeps its own set of lights, worked out by
//! [`room_light`]. While the program runs, [`update_room_lighting`] finds the
//! room the camera is in and eases the ambient fill, the directional lights,
//! bloom, fog, the cubemap and the colour grading toward that room's values.
//! The placed lamps nearest the camera get shadows, the character rim light
//! turns with the camera, and the sky scene follows it.
//!
//! The program tells this crate where to judge the room from by writing
//! [`LightFocus`] each frame, so this crate does not need the program's game
//! state. The light levels come from `data/tuning/lighting.txt` and change
//! while the program runs.

use bevy::light::cluster::{ClusterConfig, ClusterFarZMode};
use bevy::pbr::DistanceFog;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use viewer::MainCamera;
use viewer::tune::{Lighting, Tunable, Tuned};

/// Where the room lighting is judged from this frame, in Bevy space, and
/// whether a change of room should snap at once rather than ease. A camera
/// cut in a cutscene snaps; walking between rooms eases. `None` leaves the
/// lights as they are.
#[derive(Resource, Default)]
pub struct LightFocus(pub Option<(Vec3, bool)>);

/// Overrides room lighting with a neutral three-point studio rig while the
/// character creator is open.
#[derive(Resource, Default)]
pub struct StudioLighting {
    pub active: bool,
    pub facing: f32,
    /// Character-screen lighting: one directional key light and an ambient
    /// light, with no fill or rim. Holds the camera's forward direction, with
    /// the key coming from in front of the character, to the camera's left
    /// and above.
    pub css: Option<Vec3>,
}

/// The lighting systems that follow the camera. They run in the lighting
/// stage, after the world stage has moved the camera and the player.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct LightingSet;

/// Adds the room lighting systems. The program still spawns the first
/// lights in its own setup, from [`room_light`] and the tuned values.
pub struct LightingPlugin;

impl Plugin for LightingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LightFocus>()
            .init_resource::<StudioLighting>()
            .add_systems(
                Update,
                (
                    retune_lights,
                    update_room_lighting,
                    shadow_near_lamps,
                    update_character_rim,
                    sync_skyscene,
                )
                    .chain()
                    .in_set(LightingSet),
            )
            .configure_sets(Update, LightingSet.in_set(viewer::Stage::Lighting))
            .add_systems(
                Update,
                report_environment
                    .in_set(viewer::Stage::Lighting)
                    .after(LightingSet),
            );
    }
}

/// One line once Bevy has filtered the camera's cubemap, so a still run can
/// tell whether the probe pass ran at all.
pub fn report_environment(
    camera: Query<&bevy::light::EnvironmentMapLight, With<MainCamera>>,
    mut said: Local<bool>,
) {
    if *said {
        return;
    }
    if let Ok(light) = camera.single() {
        let line = format!(
            "environment map: diffuse and specular built, intensity {:.2}",
            light.intensity
        );
        println!("{line}");
        *said = true;
    }
}

/// The cubemap's average radiance, from the linear values its sRGB texels
/// decode to. Every fourth texel is enough to find an average.
pub fn mean_radiance(size: u32, faces: &[u8]) -> f32 {
    let linear = |value: u8| {
        let value = value as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let side = size as usize;
    let mut sum = 0.0f64;
    let mut count = 0.0f64;
    for face in faces.chunks_exact(side * side * 4) {
        for texel in face.as_chunks::<4>().0.iter().step_by(4) {
            let red = linear(texel[0]);
            let green = linear(texel[1]);
            let blue = linear(texel[2]);
            sum += (0.2126 * red + 0.7152 * green + 0.0722 * blue) as f64;
            count += 1.0;
        }
    }
    (sum / count.max(1.0)) as f32
}

/// A cubemap image from its six faces, in the order a cubemap is addressed.
pub fn cube_image(size: u32, faces: Vec<u8>) -> Image {
    use bevy::render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    };
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        faces,
        // The art is sRGB; a sampler turns it into linear light, which is
        // what an environment light is meant to be. Keep the main-world asset
        // because Bevy's `generate_environment_map_light` reads its descriptor
        // in the main world when building the irradiance and specular maps.
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image
}

/// Preloaded lighting assets for one room zone in an area.
pub struct LoadedZone {
    pub zone: swtor_world::lighting::RoomZone,
    pub room: RoomLight,
    /// The ramp and the lamps the room was lit from, kept so its lights can
    /// be worked out again when the tuning changes.
    pub ramp: Option<Vec<[f32; 3]>>,
    pub lamps: Vec<swtor_world::lighting::Lamp>,
    pub environment: Option<(Handle<Image>, f32)>,
    pub color_cube: Option<Handle<Image>>,
}

/// The area's own lighting, read from its files before the scene is built:
/// each room's settings, the lights its rooms place, the ramp the chosen
/// room is shaded by, the cubemap it reflects, its 3D colour cube, per-room
/// lighting zones, and skyscene anchors.
#[derive(Resource)]
pub struct AreaLighting {
    pub lighting: swtor_world::lighting::Lighting,
    pub lamps: Vec<swtor_world::lighting::Lamp>,
    pub fx_lights: Vec<swtor_world::lighting::FxAreaLight>,
    pub ramp: Option<Vec<[f32; 3]>>,
    /// The room's cubemap, with the average radiance its texels hold.
    pub environment: Option<(Handle<Image>, f32)>,
    /// The arrival room's 3D colour grading LUT, when named.
    pub color_cube: Option<Handle<Image>>,
    /// Identity 3D LUT fallback when a room names no colour cube.
    pub identity_lut: Handle<Image>,
    /// All room zones with matched profiles for dynamic room transitions.
    pub zones: Vec<LoadedZone>,
    /// Bidirectional room-to-room portal adjacency from `\engine\portal.p`.
    pub portals: std::collections::HashMap<String, std::collections::HashSet<String>>,
    /// Camera anchor (Bevy metres) for each skyscene room, keyed by lowercase name.
    pub sky_anchors: std::collections::HashMap<String, Vec3>,
}

/// Tags one of the active room's directional lights so `update_room_lighting`
/// can smoothly blend its colour, strength and direction across room transitions.
#[derive(Component)]
pub struct RoomLightSlot(pub usize);

/// Subtle camera-relative rim light driven by the active room's
/// `rimlight_intensity`, separating characters from darker alcoves.
#[derive(Component)]
pub struct CharacterRimLight;

/// Subtle camera-relative key light so characters retain facial readability
/// and eye catchlights in cool-lit interiors and conversations.
#[derive(Component)]
pub struct CharacterKeyLight;

/// A placed skybox / space-scene mesh kept centred on the main camera.
#[derive(Component)]
pub struct SkyPart {
    pub room: String,
    pub local_offset: Vec3,
}

/// Live room-transition state: tracks which room zone the player occupies,
/// crossfades the 3D colour cube, and selects the active skyscene room.
#[derive(Resource)]
pub struct RoomTransition {
    pub active_zone: Option<usize>,
    pub active_sky: Option<String>,
    pub lut_blend: f32,
    pub active_rim: f32,
}

/// What a room's profile says, for the run's log: which profile was read,
/// how it lights the room and where its key light stands.
pub fn lighting_line(lighting: &swtor_world::lighting::Lighting) -> String {
    let c = |colour: [f32; 3]| format!("{:.2},{:.2},{:.2}", colour[0], colour[1], colour[2]);
    let mut line = format!(
        "lighting: profile {} ({}), front {}, side {}, back {}, intensity {:.2}, azimuth {:.1} deg, polar {:.1} deg",
        lighting.profile,
        lighting.model,
        c(lighting.front),
        c(lighting.side),
        c(lighting.back),
        lighting.intensity,
        lighting.azimuth,
        lighting.polar
    );
    if let Some(map) = &lighting.illumination_map {
        line.push_str(&format!(", ramp {map}"));
    }
    if let Some(map) = &lighting.environment_map {
        line.push_str(&format!(", environment map {map}"));
    }
    line
}

/// A placed lamp, so the viewer can decide which ones cast shadows. The
/// strength is the lamp's own, scaled by its reach, before the tuned lumens
/// multiply it, so a change to the lumens can be applied to lamps already
/// placed.
#[derive(Component)]
pub struct RoomLamp {
    /// Name of the room `.dat` this lamp was placed in (lowercased), used to
    /// prevent lamps behind bulkheads in other rooms from bleeding through walls.
    pub room: String,
    pub strength: f32,
    /// Per-lamp inner-cone multiplier derived from the `.lit` `falloff` curve.
    pub falloff_inner_scale: f32,
    /// Optional authored inner cone half-angle in radians from `.lit` `0xcf95209d`.
    pub authored_inner_angle: Option<f32>,
    /// Optional authored outer cone half-angle in radians from `.lit` `0x8fbc0a98`.
    pub authored_outer_angle: Option<f32>,
    /// Whether this lamp is restricted to its owning room (`0x279a7732`).
    pub restrict_to_room: bool,
    /// Whether this lamp is allowed to cast shadows (`0xdbcfd77f`).
    pub casts_shadows: bool,
    /// Smooth fade factor (`0.0` = hidden, `1.0` = full brightness) so lamps
    /// never pop in or out when entering or leaving active range.
    pub fade: f32,
    /// Target fade computed on the last selection pass (`0.0..=1.0`).
    pub target_fade: f32,
}

/// A dynamic point light spawned from an area `\engine\fxplaceable.fxp`
/// `.fxspec` (`_fxLightList`), smoothly faded by room and portal adjacency.
#[derive(Component)]
pub struct FxAreaLamp {
    pub room: String,
    pub base_intensity: f32,
    pub fade: f32,
}

/// The practice arena's sun, so a change to its tuned strength reaches it.
#[derive(Component)]
pub struct ArenaSun;

/// Applies new values from `data/tuning/lighting.txt` to the lights that are
/// already placed: every lamp's strength and cone, the camera's cluster
/// reach, and the practice arena's sun and fill. Room lights and the cubemap
/// are handled by `update_room_lighting`, which eases them to the new levels.
pub fn retune_lights(
    tune: Res<Tuned<Lighting>>,
    area_lighting: Option<Res<AreaLighting>>,
    mut lamps: Query<(&RoomLamp, Option<&mut SpotLight>, Option<&mut PointLight>)>,
    mut camera: Query<(&mut ClusterConfig, &mut AmbientLight), With<MainCamera>>,
    mut gradings: Query<&mut bevy::render::view::ColorGrading>,
    mut suns: Query<&mut DirectionalLight, With<ArenaSun>>,
) {
    if !tune.is_changed() || tune.is_added() {
        return;
    }
    let post_saturation = tune.saturation.clamp(0.0, 2.0);
    for mut grading in &mut gradings {
        grading.global.post_saturation = post_saturation;
    }
    for (lamp, spot, point) in &mut lamps {
        let intensity = tune.lamp_lumens * lamp.strength * lamp_light() * lamp.fade;
        if let Some(mut light) = spot {
            light.intensity = intensity;
            let outer_raw = lamp.authored_outer_angle.unwrap_or(tune.lamp_outer_angle);
            let inner_raw = lamp
                .authored_inner_angle
                .unwrap_or(tune.lamp_inner_angle * lamp.falloff_inner_scale);
            let (inner, outer) = lamp_cone(inner_raw.min(outer_raw), outer_raw);
            light.inner_angle = inner;
            light.outer_angle = outer;
        }
        if let Some(mut light) = point {
            light.intensity = intensity;
        }
    }
    for mut sun in &mut suns {
        sun.illuminance = tune.arena_sun * light_scale();
    }
    if let Ok((mut clusters, mut ambient)) = camera.single_mut() {
        if let ClusterConfig::FixedZ { z_config, .. } = &mut *clusters {
            z_config.far_z_mode = ClusterFarZMode::Constant(tune.cluster_far);
        }
        if area_lighting.is_none() {
            ambient.brightness = tune.arena_ambient * light_scale();
        }
    }
}

/// `OPENHERO_LAMP_LIGHT`, `OPENHERO_ENV_LIGHT`, `OPENHERO_BLOOM`,
/// `OPENHERO_LUT`, `OPENHERO_RAMP_LIGHT` and `OPENHERO_AMBIENT_LIGHT`:
/// multipliers for tuning visuals without rebuilding, cached once at startup
/// so hot `Update` systems do not lock the OS environment every frame.
pub fn lamp_light() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| multiplier("OPENHERO_LAMP_LIGHT"))
}

/// A multiplier on the two directional lights a `textured` room's ramp makes,
/// so how much a room is carried by that light is checked against the game
/// without a build.
pub fn ramp_light() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| multiplier("OPENHERO_RAMP_LIGHT"))
}

/// A multiplier on the flat fill a room's profile makes.
pub fn ambient_light() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| multiplier("OPENHERO_AMBIENT_LIGHT"))
}

pub fn environment_light() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| multiplier("OPENHERO_ENV_LIGHT"))
}

pub fn bloom_light() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| multiplier("OPENHERO_BLOOM"))
}

pub fn lut_light() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| multiplier("OPENHERO_LUT"))
}

fn light_log_enabled() -> bool {
    static VAL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| std::env::var_os("OPENHERO_LIGHT_LOG").is_some())
}

fn room_log_enabled() -> bool {
    static VAL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| std::env::var_os("OPENHERO_ROOM_LOG").is_some())
}

/// Keeps the active `skyscene` room's skyboxes and starfields centred on the
/// main camera so cockpit windows and outdoor skies always show the sky scene.
pub fn sync_skyscene(
    transition: Option<Res<RoomTransition>>,
    camera: Query<&Transform, (With<MainCamera>, Without<SkyPart>)>,
    mut skies: Query<(&SkyPart, &mut Transform, &mut Visibility)>,
) {
    let Ok(cam) = camera.single() else { return };
    let active = transition.as_ref().and_then(|t| t.active_sky.as_deref());
    for (sky, mut transform, mut vis) in &mut skies {
        let show = active.is_some_and(|name| name == sky.room);
        *vis = if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if show {
            transform.translation = cam.translation + sky.local_offset;
        }
    }
}

/// Keeps the subtle character rim light oriented opposite the camera's forward
/// direction so characters in darker rooms retain crisp rim separation.
// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_character_rim(
    focus: Res<LightFocus>,
    studio: Option<Res<StudioLighting>>,
    transition: Option<Res<RoomTransition>>,
    camera: Query<
        &Transform,
        (
            With<MainCamera>,
            Without<CharacterRimLight>,
            Without<CharacterKeyLight>,
        ),
    >,
    mut rim: Query<
        (&mut Transform, &mut DirectionalLight),
        (With<CharacterRimLight>, Without<CharacterKeyLight>),
    >,
    mut key: Query<
        (&mut Transform, &mut DirectionalLight),
        (With<CharacterKeyLight>, Without<CharacterRimLight>),
    >,
) {
    let Ok(cam) = camera.single() else { return };
    let studio_active = studio.is_some_and(|s| s.active);
    let in_cutscene = focus.0.is_some_and(|(_, cut)| cut);
    if let Ok((mut transform, mut light)) = rim.single_mut() {
        if studio_active {
            light.illuminance = 0.0;
        } else {
            let mut back = cam.forward().as_vec3();
            back.y = 0.0;
            let back = back.normalize_or(Vec3::NEG_Z);
            let toward = (back * 0.85 + Vec3::Y * 0.45).normalize();
            *transform = light_transform(toward);
            let rim_mult = transition
                .as_ref()
                .map_or(1.0, |t| t.active_rim)
                .clamp(0.0, 3.0);
            // Keep camera-attached rim gentle during normal exploration so
            // turning the camera does not wash directional light over walls;
            // use full strength in close-up conversations.
            let mode_scale = if in_cutscene { 1.0 } else { 0.35 };
            let target_illum =
                Lighting::current().character_rim_light * rim_mult * mode_scale * light_scale();
            if (light.illuminance - target_illum).abs() > 0.1 {
                light.illuminance = target_illum;
            }
        }
    }
    if let Ok((mut transform, mut light)) = key.single_mut() {
        if studio_active || !in_cutscene {
            if light.illuminance > 0.0 {
                light.illuminance = 0.0;
            }
        } else {
            let mut to_cam = -cam.forward().as_vec3();
            to_cam.y = 0.0;
            let to_cam = to_cam.normalize_or(Vec3::Z);
            let right = cam.right().as_vec3();
            let toward = (to_cam * 0.72 + right * 0.48 + Vec3::Y * 0.50).normalize();
            *transform = light_transform(toward);
            let target_illum = 820.0 * light_scale();
            if (light.illuminance - target_illum).abs() > 0.1 {
                light.illuminance = target_illum;
            }
        }
    }
}

/// The share of a room's cubemap that lights it. A room with a sky over it
/// takes the whole map; an interior takes the tuned `environment_light_interior`
/// share of it.
/// Whether a room has an actual outdoor daylight sun rather than being an
/// interior room (such as a starship cockpit) that sets `is_outdoor = true`
/// only to display a space skyscene outside its windows. In HeroEngine, a
/// `light_polar` past the horizon (`toward.y <= 0`) with directional shadows
/// off signals that the room has no sun.
pub fn has_outdoor_sun(lighting: &swtor_world::lighting::Lighting) -> bool {
    lighting.outdoor && (lighting.shadows || viewer::dir_to_bevy(lighting.toward()).y > 0.05)
}

pub fn environment_share(lighting: &swtor_world::lighting::Lighting) -> f32 {
    if has_outdoor_sun(lighting) {
        Lighting::current().outdoor_environment
    } else {
        Lighting::current().environment_light_interior
    }
}

/// The widest outer angle a lamp's cone may have, in radians (about 80
/// degrees). A spot light's shadow map covers twice its outer angle, so a
/// cone of 90 degrees needs a shadow map of 180 degrees, which cannot be
/// drawn. A lamp with such a cone goes dark whenever it is one of the
/// lamps given a shadow map, and the set of those lamps changes as the
/// camera moves, so the room flickers. At 1.4 radians a walk through the
/// Jedi Knight's ship shows no such change.
pub const LAMP_OUTER_ANGLE_MAX: f32 = 1.4;

/// Inner-cone multiplier derived from a `.lit` lamp's falloff texture name.
pub fn falloff_inner_scale(falloff: Option<&str>) -> f32 {
    let Some(name) = falloff else {
        return 1.0;
    };
    let lower = name.to_ascii_lowercase();
    if lower.contains("falloff_center") {
        0.45
    } else if lower.contains("falloff_exponential") {
        0.65
    } else if lower.contains("falloff_linear") {
        0.80
    } else {
        1.0
    }
}

/// A lamp cone's inner and outer angles, with the outer angle held to
/// [`LAMP_OUTER_ANGLE_MAX`] and the inner angle kept inside the outer one.
pub fn lamp_cone(inner: f32, outer: f32) -> (f32, f32) {
    let outer = outer.clamp(0.01, LAMP_OUTER_ANGLE_MAX);
    (inner.clamp(0.0, outer), outer)
}

pub fn lamps_to_shadow(mut lamps: Vec<(f32, Entity)>, count: usize, reach: f32) -> Vec<Entity> {
    lamps.retain(|(distance, _)| *distance <= reach);
    lamps.sort_by(|a, b| a.0.total_cmp(&b.0));
    lamps
        .into_iter()
        .take(count)
        .map(|(_, lamp)| lamp)
        .collect()
}

/// How many lamps are allowed shadows this frame. `OPENHERO_LAMP_SHADOWS` sets
/// the count, which is how the leak is measured: the same room with and without
/// shows what a lamp was lighting through a bulkhead.
pub fn lamp_shadow_count() -> usize {
    static OVERRIDE: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let over = *OVERRIDE.get_or_init(|| {
        std::env::var("OPENHERO_LAMP_SHADOWS")
            .ok()
            .and_then(|value| value.trim().parse().ok())
    });
    over.unwrap_or_else(|| Lighting::current().lamp_shadows_near)
}

/// Default maximum distance in metres from the camera at which placed room
/// lamps remain active. Beyond this distance (plus each lamp's own range),
/// lamps are hidden so Bevy's light clustering skips distant rooms.
pub const DEFAULT_LAMP_ACTIVE_REACH: f32 = 60.0;

/// Maximum distance in metres from the camera at which placed room lamps
/// remain active. `OPENHERO_LAMP_REACH=0` or `off` disables lamp distance
/// culling.
pub fn lamp_active_reach() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| {
        match std::env::var("OPENHERO_LAMP_REACH").ok().as_deref().map(str::trim) {
            None | Some("") => DEFAULT_LAMP_ACTIVE_REACH,
            Some(v) if v.eq_ignore_ascii_case("off") => 0.0,
            Some(v) => v
                .parse::<f32>()
                .ok()
                .filter(|d| d.is_finite())
                .map(|d| d.max(0.0))
                .unwrap_or(DEFAULT_LAMP_ACTIVE_REACH),
        }
    })
}

/// Maximum number of placed `RoomLamp` spotlights kept active simultaneously
/// around the camera. Non-shadowed clustered spotlights are cheap on the GPU
/// (shadow maps are capped separately by `lamp_shadows_near`), so 96 keeps
/// the active room and all portal-visible adjacent rooms lit without eviction.
pub const DEFAULT_MAX_ACTIVE_LAMPS: usize = 96;

/// Turns shadows on for the lamps nearest the camera, activates the closest
/// `DEFAULT_MAX_ACTIVE_LAMPS` (prioritizing lamps in the player's current room
/// so lamps behind bulkheads in other rooms do not bleed through walls), and
/// smoothly fades lamp intensity in and out instead of popping visibility.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn shadow_near_lamps(
    time: Res<Time>,
    focus: Res<LightFocus>,
    area_lighting: Option<Res<AreaLighting>>,
    transition: Option<Res<RoomTransition>>,
    camera: Query<&GlobalTransform, With<MainCamera>>,
    mut lights: Query<
        (
            Entity,
            &GlobalTransform,
            Option<&mut SpotLight>,
            Option<&mut PointLight>,
            &mut Visibility,
            &mut RoomLamp,
        ),
        (With<RoomLamp>, Without<FxAreaLamp>),
    >,
    mut fx_lamps: Query<
        (&GlobalTransform, &mut PointLight, &mut Visibility, &mut FxAreaLamp),
        (With<FxAreaLamp>, Without<RoomLamp>),
    >,
    mut candidates: Local<Vec<(f32, f32, f32, bool, Entity)>>,
    mut active_fades: Local<std::collections::HashMap<Entity, f32>>,
    mut casters: Local<std::collections::HashSet<Entity>>,
    mut last_state: Local<Option<(Vec3, Vec3, Option<usize>, usize)>>,
    mut cached_room_lower: Local<(Option<String>, Option<String>)>,
    mut last_lumens_scale: Local<f32>,
) {
    let cam_tf = camera.single().ok();
    let eye = if let Some((pos, _)) = focus.0 {
        pos
    } else if let Some(tf) = cam_tf {
        tf.translation()
    } else {
        return;
    };
    let forward = cam_tf
        .map(|tf| tf.forward().as_vec3())
        .unwrap_or(Vec3::NEG_Z);
    let active_zone = transition.as_ref().and_then(|t| t.active_zone);
    let active_room = active_zone
        .and_then(|idx| area_lighting.as_deref()?.zones.get(idx))
        .map(|z| z.zone.room.as_str());
    let lamp_count = lights.iter().len();
    let initial_pass = last_state.is_none_or(|(_, _, _, n)| n != lamp_count);
    let needs_reselect = initial_pass
        || last_state.is_none_or(|(prev_pos, prev_fwd, prev_zone, _)| {
            prev_zone != active_zone
                || prev_pos.distance_squared(eye) >= 0.25
                || prev_fwd.dot(forward) < 0.985
        });

    if needs_reselect {
        *last_state = Some((eye, forward, active_zone, lamp_count));

        let count = lamp_shadow_count();
        let reach = Lighting::current().lamp_shadow_reach;
        let active_reach = lamp_active_reach();
        active_fades.clear();
        casters.clear();
        candidates.clear();

        const ACTIVE_HYSTERESIS_M: f32 = 4.0;
        const VIEW_FORWARD_BONUS_M: f32 = 10.0;
        // Lamps in rooms with no portal connection (when an area has no portal
        // data at all) fade out beyond short doorway reach. When an area has
        // `\engine\portal.p` doorways, the active room and all portal-connected
        // rooms share full active reach so visible adjoining rooms are already
        // lit before you walk into them, while non-connected rooms stay off.
        const UNLINKED_ROOM_FADE_START_M: f32 = 3.5;
        const UNLINKED_ROOM_MAX_REACH_M: f32 = 7.5;

        let active_room_lower = active_room.map(str::to_ascii_lowercase);
        let has_portals = area_lighting
            .as_deref()
            .is_some_and(|al| !al.portals.is_empty());
        let connected_rooms = active_room_lower
            .as_deref()
            .and_then(|r| area_lighting.as_deref()?.portals.get(r));

        for (entity, transform, spot, point, _, lamp) in &lights {
            let light_range = spot
                .as_ref()
                .map(|s| s.range)
                .or_else(|| point.as_ref().map(|p| p.range))
                .unwrap_or(12.0);
            let was_shadow = spot
                .as_ref()
                .map(|s| s.shadow_maps_enabled)
                .or_else(|| point.as_ref().map(|p| p.shadow_maps_enabled))
                .unwrap_or(false);
            let delta = transform.translation() - eye;
            let d = delta.length();
            let same_room = active_room_lower
                .as_deref()
                .is_none_or(|room| lamp.room == room);
            let portal_adjacent = !same_room
                && !lamp.restrict_to_room
                && connected_rooms.is_some_and(|set| set.contains(&lamp.room));
            // When the area has explicit `\engine\portal.p` doorways, rooms
            // with no portal link to the active room are behind solid walls
            // and should not bleed light into the active room.
            if !same_room && !portal_adjacent && (has_portals || lamp.restrict_to_room) {
                continue;
            }
            let (fade_start, limit) = if same_room || portal_adjacent {
                if active_reach > 0.0 {
                    let lim = active_reach + light_range;
                    (lim * 0.75, lim)
                } else {
                    (f32::INFINITY, f32::INFINITY)
                }
            } else {
                (UNLINKED_ROOM_FADE_START_M, UNLINKED_ROOM_MAX_REACH_M)
            };
            if d > limit {
                continue;
            }
            let dist_fade = if limit.is_finite() && d > fade_start {
                1.0 - ((d - fade_start) / (limit - fade_start).max(0.01)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if dist_fade <= 0.005 {
                continue;
            }
            let dir_dot = if d > 0.01 {
                (delta / d).dot(forward).max(0.0)
            } else {
                1.0
            };
            let room_penalty = if same_room { 0.0 } else { 10.0 };
            let active_score = d + room_penalty
                - dir_dot * VIEW_FORWARD_BONUS_M
                - if lamp.target_fade > 0.01 {
                    ACTIVE_HYSTERESIS_M
                } else {
                    0.0
                };
            candidates.push((active_score, d, dist_fade, was_shadow, entity));
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        if active_reach > 0.0 && candidates.len() > DEFAULT_MAX_ACTIVE_LAMPS {
            candidates.truncate(DEFAULT_MAX_ACTIVE_LAMPS);
        }
        for &(_, _, dist_fade, _, entity) in candidates.iter() {
            active_fades.insert(entity, dist_fade);
        }
        if count > 0 && reach > 0.0 {
            const SHADOW_HYSTERESIS_M: f32 = 3.0;
            const SHADOW_VIEW_BONUS_M: f32 = 6.0;
            let mut ranked: Vec<(f32, Entity)> = candidates
                .iter()
                .filter(|&&(_, d, _, _, _)| d <= reach)
                .map(|&(active_score, d, _, was_caster, entity)| {
                    let view_bonus = (d - active_score).clamp(0.0, VIEW_FORWARD_BONUS_M)
                        * (SHADOW_VIEW_BONUS_M / VIEW_FORWARD_BONUS_M);
                    let score = d
                        - view_bonus
                        - if was_caster { SHADOW_HYSTERESIS_M } else { 0.0 };
                    (score, entity)
                })
                .collect();
            ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
            casters.extend(ranked.into_iter().take(count).map(|(_, entity)| entity));
        }

        for (entity, _, spot, point, _, mut lamp) in &mut lights {
            let target = active_fades.get(&entity).copied().unwrap_or(0.0);
            lamp.target_fade = target;
            if initial_pass {
                lamp.fade = target;
            }
            let wanted_shadow = target > 0.01 && lamp.casts_shadows && casters.contains(&entity);
            if let Some(mut light) = spot {
                if light.shadow_maps_enabled != wanted_shadow {
                    light.shadow_maps_enabled = wanted_shadow;
                }
            }
            if let Some(mut light) = point {
                if light.shadow_maps_enabled != wanted_shadow {
                    light.shadow_maps_enabled = wanted_shadow;
                }
            }
        }
    }

    // Smoothly fade every lamp's intensity toward its target every frame so
    // room and doorway transitions ease organically instead of popping.
    const LAMP_FADE_RATE: f32 = 3.0;
    let dt = time.delta_secs().min(0.1);
    let step = 1.0 - (-dt * LAMP_FADE_RATE).exp();
    let lumens_scale = Lighting::current().lamp_lumens * lamp_light();
    let lumens_changed = (*last_lumens_scale - lumens_scale).abs() > 1e-3;
    *last_lumens_scale = lumens_scale;

    for (_, _, spot, point, mut visibility, mut lamp) in &mut lights {
        let fading = (lamp.fade - lamp.target_fade).abs() > 0.002;
        if !initial_pass && !fading && lamp.fade == lamp.target_fade && !lumens_changed {
            continue;
        }
        if fading {
            lamp.fade += (lamp.target_fade - lamp.fade) * step;
        } else {
            lamp.fade = lamp.target_fade;
        }
        let visible = lamp.fade > 0.004;
        let wanted_vis = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted_vis {
            *visibility = wanted_vis;
        }
        let wanted_intensity = if visible {
            lumens_scale * lamp.strength * lamp.fade
        } else {
            0.0
        };
        if let Some(mut light) = spot
            && (light.intensity - wanted_intensity).abs() > 1.0
        {
            light.intensity = wanted_intensity;
        }
        if let Some(mut light) = point
            && (light.intensity - wanted_intensity).abs() > 1.0
        {
            light.intensity = wanted_intensity;
        }
    }

    // Smoothly fade area `_fxLightList` point lights by room/portal adjacency.
    if cached_room_lower.0.as_deref() != active_room {
        cached_room_lower.0 = active_room.map(str::to_string);
        cached_room_lower.1 = active_room.map(str::to_ascii_lowercase);
    }
    let active_room_lower = cached_room_lower.1.as_deref();
    let has_portals = area_lighting
        .as_deref()
        .is_some_and(|al| !al.portals.is_empty());
    let connected_rooms = active_room_lower
        .and_then(|r| area_lighting.as_deref()?.portals.get(r));
    for (tf, mut light, mut visibility, mut fx) in &mut fx_lamps {
        let d = tf.translation().distance(eye);
        let same_room = active_room_lower.is_none_or(|room| fx.room == room);
        let portal_adjacent = !same_room
            && connected_rooms.is_some_and(|set| set.contains(&fx.room));
        let in_scope = same_room || portal_adjacent || (!has_portals && d <= 12.0);
        let target = if in_scope && d <= light.range + 35.0 {
            1.0
        } else {
            0.0
        };
        if (fx.fade - target).abs() > 0.002 {
            fx.fade += (target - fx.fade) * step;
        } else {
            fx.fade = target;
        }
        let visible = fx.fade > 0.004;
        let wanted_vis = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted_vis {
            *visibility = wanted_vis;
        }
        let wanted_intensity = if visible {
            fx.base_intensity * fx.fade
        } else {
            0.0
        };
        if (light.intensity - wanted_intensity).abs() > 1.0 {
            light.intensity = wanted_intensity;
        }
    }
}

/// Tracks which room zone the player stands in and smoothly blends ambient
/// fill, directional lights, bloom, fog, environment cubemap, 3D colour cube,
/// and active skyscene room as the player walks between rooms.
// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_room_lighting(
    mut commands: Commands,
    time: Res<Time>,
    focus: Res<LightFocus>,
    studio: Option<Res<StudioLighting>>,
    tune: Res<Tuned<Lighting>>,
    area_lighting: Option<ResMut<AreaLighting>>,
    transition: Option<ResMut<RoomTransition>>,
    mut clear_color: ResMut<ClearColor>,
    mut camera: Query<
        (
            Entity,
            &mut AmbientLight,
            Option<&mut Bloom>,
            Option<&mut DistanceFog>,
            Option<&mut viewer::colorcube::ColorCube>,
            Option<&mut viewer::colorcube::ColorCubeParams>,
        ),
        With<MainCamera>,
    >,
    mut dir_lights: Query<(&RoomLightSlot, &mut DirectionalLight, &mut Transform)>,
    mut last_env: Local<Option<(AssetId<Image>, u32)>>,
    mut was_studio: Local<bool>,
) {
    if let Some(studio) = studio.as_deref()
        && studio.active
    {
        let entered_studio = !*was_studio;
        *was_studio = true;
        *last_env = None;
        if let Some(mut transition) = transition {
            // Force a clean room-resource reapply when the creator closes.
            transition.active_zone = None;
        }
        clear_color.0 = Color::srgb(0.03, 0.04, 0.07);
        if let Ok((cam_entity, mut ambient, _bloom, fog, _cube, cube_params)) = camera.single_mut()
        {
            ambient.color = Color::srgb(0.84, 0.87, 0.94);
            ambient.brightness = 140.0;
            if entered_studio {
                commands
                    .entity(cam_entity)
                    .remove::<bevy::light::GeneratedEnvironmentMapLight>()
                    .remove::<bevy::light::EnvironmentMapLight>();
            }
            if let Some(mut fog) = fog {
                fog.color = Color::srgba(0.03, 0.04, 0.07, 0.0);
            }
            if let Some(mut params) = cube_params {
                params.blend = 0.0;
                params.strength = 0.0;
            }
        }
        if let Some(forward) = studio.css {
            let back = -forward.normalize_or(Vec3::NEG_Z);
            let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
            let key_dir = back * 0.70 - right * 0.45 + Vec3::Y * 0.55;
            if let Ok((_, mut ambient, ..)) = camera.single_mut() {
                ambient.color = Color::srgb(0.62, 0.72, 0.95);
                ambient.brightness = 260.0;
            }
            clear_color.0 = Color::srgb(0.01, 0.015, 0.03);
            for (slot, mut light, mut transform) in &mut dir_lights {
                if slot.0 == 0 {
                    light.color = Color::srgb(1.0, 0.95, 0.88);
                    light.illuminance = 2600.0;
                    *transform = light_transform(key_dir);
                } else {
                    light.illuminance = 0.0;
                }
            }
            return;
        }
        let turn = Quat::from_rotation_y(-studio.facing + std::f32::consts::PI);
        let key_dir = turn * Vec3::new(0.45, 0.55, 0.70);
        let fill_dir = turn * Vec3::new(-0.70, 0.25, 0.65);
        let rim_dir = turn * Vec3::new(-0.35, 0.45, -0.82);
        for (slot, mut light, mut transform) in &mut dir_lights {
            match slot.0 {
                0 => {
                    light.color = Color::srgb(1.0, 0.96, 0.92);
                    light.illuminance = 2200.0;
                    *transform = light_transform(key_dir);
                }
                1 => {
                    light.color = Color::srgb(0.85, 0.91, 1.0);
                    light.illuminance = 750.0;
                    *transform = light_transform(fill_dir);
                }
                2 => {
                    light.color = Color::srgb(0.92, 0.96, 1.0);
                    light.illuminance = 950.0;
                    *transform = light_transform(rim_dir);
                }
                _ => {
                    light.illuminance = 0.0;
                }
            }
        }
        return;
    }
    *was_studio = false;
    let (Some(mut area_lighting), Some(mut transition)) = (area_lighting, transition) else {
        return;
    };
    if area_lighting.zones.is_empty() {
        return;
    }
    // New values in `data/tuning/lighting.txt`: every room's lights are worked
    // out again, and forgetting the active room makes this frame apply its
    // cubemap strength again as well. The lights then ease to the new levels
    // like they do on a room change.
    if tune.is_changed() && !tune.is_added() {
        for zone in &mut area_lighting.zones {
            zone.room = room_light(&zone.zone.lighting, zone.ramp.as_deref(), &zone.lamps);
        }
        transition.active_zone = None;
    }
    let area_lighting = &*area_lighting;
    let Some((pos, snap_cutscene_cut)) = focus.0 else {
        return;
    };
    // Pick the best room zone containing or nearest to the camera, by the same
    // rule the lighting tests pin down: the nearest room, then indoors before
    // outdoors, then the smaller room.
    let Some(target_idx) = swtor_world::lighting::zone_at_iter(
        area_lighting.zones.iter().map(|z| &z.zone),
        pos.to_array(),
    ) else {
        return;
    };
    let dt = time.delta_secs().min(0.1);
    let target = &area_lighting.zones[target_idx];
    let Ok((cam_entity, mut ambient, bloom, fog, cube, cube_params)) = camera.single_mut() else {
        return;
    };

    if light_log_enabled() {
        let illums: Vec<f32> = target.room.lights.iter().map(|l| l.illuminance).collect();
        eprintln!(
            "light {} amb {:.1} dirs {:?}",
            target.zone.room, target.room.brightness, illums
        );
    }

    // Detect room change for discrete resources (cubemap, LUT crossfade, sky).
    let room_changed = transition.active_zone != Some(target_idx);
    let alpha = if snap_cutscene_cut && room_changed {
        1.0
    } else {
        1.0 - (-dt * tune.room_blend_rate).exp()
    };
    if room_changed {
        if room_log_enabled() {
            eprintln!(
                "room {} from ({:.2}, {:.2}, {:.2})",
                target.zone.room, pos.x, pos.y, pos.z
            );
        }
        transition.active_zone = Some(target_idx);
        transition.active_sky = target
            .zone
            .lighting
            .skyscene_room
            .as_deref()
            .map(str::to_ascii_lowercase);
        if let Some((env, mean)) = &target.environment {
            let intensity = tune.environment_light
                * environment_share(&target.zone.lighting)
                * environment_light()
                / mean.max(0.0001);
            let env_key = (env.id(), (intensity * 100.0).round() as u32);
            if *last_env != Some(env_key) {
                *last_env = Some(env_key);
                commands
                    .entity(cam_entity)
                    .remove::<bevy::light::EnvironmentMapLight>()
                    .insert(bevy::light::GeneratedEnvironmentMapLight {
                        environment_map: env.clone(),
                        intensity,
                        ..default()
                    });
            }
        }
        if let Some(mut cc) = cube {
            let next_lut = target
                .color_cube
                .clone()
                .unwrap_or_else(|| area_lighting.identity_lut.clone());
            if cc.lut_b.id() != next_lut.id() {
                cc.lut_a = cc.lut_b.clone();
                cc.lut_b = next_lut;
                transition.lut_blend = if snap_cutscene_cut { 1.0 } else { 0.0 };
            }
        }
    }

    // Smoothly advance 3D colour cube crossfade.
    transition.lut_blend = (transition.lut_blend + dt * tune.colour_cube_blend_rate).min(1.0);
    transition.active_rim += (target.zone.lighting.rim - transition.active_rim) * alpha;
    if let Some(mut params) = cube_params {
        params.blend = transition.lut_blend;
        let target_strength = if target.color_cube.is_some() {
            lut_light().clamp(0.0, 1.0)
        } else {
            0.0
        };
        params.strength += (target_strength - params.strength) * alpha;
    }

    // Smoothly blend ambient fill.
    let outdoor_sun = has_outdoor_sun(&target.zone.lighting);
    let interior_share = if outdoor_sun {
        1.0
    } else {
        tune.ambient_interior
    };
    let target_ambient_brightness = ambient_light()
        * interior_share
        * if target.environment.is_some() {
            target.room.brightness * tune.environment_ambient
        } else {
            target.room.brightness
        };
    if (ambient.brightness - target_ambient_brightness).abs() > 0.05 {
        ambient.brightness += (target_ambient_brightness - ambient.brightness) * alpha;
    }
    let a_cur = ambient.color.to_srgba();
    let a_tgt = target.room.ambient.to_srgba();
    if (a_cur.red - a_tgt.red).abs()
        + (a_cur.green - a_tgt.green).abs()
        + (a_cur.blue - a_tgt.blue).abs()
        > 0.002
    {
        ambient.color = Color::srgb(
            a_cur.red + (a_tgt.red - a_cur.red) * alpha,
            a_cur.green + (a_tgt.green - a_cur.green) * alpha,
            a_cur.blue + (a_tgt.blue - a_cur.blue) * alpha,
        );
    }

    // Smoothly blend directional room lights and sync shadow-casting state so
    // moving between outdoor and indoor zones toggles sun cascades properly.
    // When `enable_scrolling_light_textures` is enabled on an outdoor room,
    // apply gentle drifting cloud-shadow modulation to the primary sun.
    let cloud_mod = if outdoor_sun && target.zone.lighting.scrolling.enabled {
        let sc = &target.zone.lighting.scrolling;
        let speed = (sc.u_speed.hypot(sc.v_speed)).max(0.05);
        let phase = time.elapsed_secs() * speed * 0.65;
        let drift = 0.5 + 0.5 * (phase.sin() * 0.6 + (phase * 0.43 + 1.3).cos() * 0.4);
        let contrast = sc.final_contrast.clamp(0.5, 3.0) * 0.04;
        1.0 - contrast * (1.0 - drift)
    } else {
        1.0
    };
    for (slot, mut light, mut transform) in &mut dir_lights {
        if let Some(tgt) = target.room.lights.get(slot.0) {
            let desired_illum = if slot.0 == 0 {
                tgt.illuminance * cloud_mod
            } else {
                tgt.illuminance
            };
            if (light.illuminance - desired_illum).abs() > 0.1 {
                light.illuminance += (desired_illum - light.illuminance) * alpha;
            }
            let wanted_shadows = tgt.shadows && light.illuminance > 5.0;
            if light.shadow_maps_enabled != wanted_shadows {
                light.shadow_maps_enabled = wanted_shadows;
            }
            let c_cur = light.color.to_srgba();
            let c_tgt = tgt.colour.to_srgba();
            if (c_cur.red - c_tgt.red).abs()
                + (c_cur.green - c_tgt.green).abs()
                + (c_cur.blue - c_tgt.blue).abs()
                > 0.002
            {
                light.color = Color::srgb(
                    c_cur.red + (c_tgt.red - c_cur.red) * alpha,
                    c_cur.green + (c_tgt.green - c_cur.green) * alpha,
                    c_cur.blue + (c_tgt.blue - c_cur.blue) * alpha,
                );
            }
            let target_rot = light_transform(tgt.toward).rotation;
            if transform.rotation.angle_between(target_rot) > 0.001 {
                transform.rotation = transform.rotation.slerp(target_rot, alpha);
            }
        } else {
            if light.illuminance > 0.05 {
                light.illuminance *= 1.0 - alpha;
            } else if light.illuminance > 0.0 {
                light.illuminance = 0.0;
            }
            if light.shadow_maps_enabled {
                light.shadow_maps_enabled = false;
            }
        }
    }

    // Smoothly blend bloom and fog, applying room bloom layer weights and cutoff.
    if let Some(mut bloom) = bloom {
        let layers = target.zone.lighting.bloom_layers;
        let layer_weight = ((layers[0] + layers[1] + layers[2]) / 2.1).clamp(0.5, 1.5);
        let target_bloom =
            (tune.bloom * target.zone.lighting.bloom_intensity * layer_weight * bloom_light())
                .clamp(0.0, tune.bloom_max);
        if (bloom.intensity - target_bloom).abs() > 0.001 {
            bloom.intensity += (target_bloom - bloom.intensity) * alpha;
        }
        let target_thresh = target.zone.lighting.bloom_cutoff.clamp(0.25, 2.0);
        if (bloom.prefilter.threshold - target_thresh).abs() > 0.01 {
            bloom.prefilter.threshold += (target_thresh - bloom.prefilter.threshold) * alpha;
        }
    }
    if let Some(mut fog) = fog {
        let c = target.zone.lighting.fog_colour;
        let f_cur = fog.color.to_srgba();
        let max_alpha = 0.45;
        let tgt_a = target
            .zone
            .lighting
            .fog_max
            .max(target.zone.lighting.fog_min)
            .clamp(0.0, max_alpha);
        if (f_cur.red - c[0]).abs()
            + (f_cur.green - c[1]).abs()
            + (f_cur.blue - c[2]).abs()
            + (f_cur.alpha - tgt_a).abs()
            > 0.002
        {
            fog.color = Color::srgba(
                f_cur.red + (c[0] - f_cur.red) * alpha,
                f_cur.green + (c[1] - f_cur.green) * alpha,
                f_cur.blue + (c[2] - f_cur.blue) * alpha,
                f_cur.alpha + (tgt_a - f_cur.alpha) * alpha,
            );
        }
        // Keep fog start/end distances synchronized with the active room zone
        // (10 m game units) so indoor fog distances never carry over outdoors.
        // Outdoor planets keep foreground cliffs crisp and fade distant peaks
        // gently into sky haze.
        let min_start = if outdoor_sun {
            120.0
        } else {
            15.0
        };
        let min_ramp = if outdoor_sun {
            500.0
        } else {
            60.0
        };
        let tgt_start = (target.zone.lighting.fog_start * 10.0).max(min_start);
        let tgt_end = tgt_start + (target.zone.lighting.fog_ramp * 10.0).max(min_ramp);
        let same_falloff = matches!(
            fog.falloff,
            bevy::pbr::FogFalloff::Linear { start, end }
                if (start - tgt_start).abs() < 0.05 && (end - tgt_end).abs() < 0.05
        );
        if !same_falloff {
            fog.falloff = bevy::pbr::FogFalloff::Linear {
                start: tgt_start,
                end: tgt_end,
            };
        }
    }

    // Smoothly adjust clear colour between indoor space and outdoor sky.
    let dark_sky = !outdoor_sun;
    let tgt_clear = if dark_sky {
        [0.02, 0.03, 0.05]
    } else {
        [0.52, 0.62, 0.72]
    };
    let cc = clear_color.0.to_srgba();
    if (cc.red - tgt_clear[0]).abs()
        + (cc.green - tgt_clear[1]).abs()
        + (cc.blue - tgt_clear[2]).abs()
        > 0.002
    {
        clear_color.0 = Color::srgb(
            cc.red + (tgt_clear[0] - cc.red) * alpha,
            cc.green + (tgt_clear[1] - cc.green) * alpha,
            cc.blue + (tgt_clear[2] - cc.blue) * alpha,
        );
    }
}

pub fn multiplier(name: &str) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|value: &f32| value.is_finite() && *value >= 0.0)
        .unwrap_or(1.0)
}

/// `OPENHERO_LIGHT_SCALE`: a multiplier on every light a room's profile
/// makes, so two runs can be compared without a build.
pub fn light_scale() -> f32 {
    static VAL: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *VAL.get_or_init(|| {
        std::env::var("OPENHERO_LIGHT_SCALE")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .filter(|scale: &f32| scale.is_finite() && *scale >= 0.0)
            .unwrap_or(1.0)
    })
}

/// One room's profile as Bevy lights: its ambient fill and up to three
/// directional lights.
pub struct RoomLight {
    pub ambient: Color,
    pub brightness: f32,
    pub lights: Vec<OneLight>,
}

pub struct OneLight {
    pub colour: Color,
    pub illuminance: f32,
    /// Towards the light, in Bevy's axes.
    pub toward: Vec3,
    pub shadows: bool,
}

/// The darkest and brightest colours of a room's ramp, each scaled so the
/// ramp's brightest texel is full.
///
/// The texels are a gradient of hue and relative strength, not a light
/// level; the room's own intensity sets the level. `fill_warm_space` runs
/// from black to a warm grey, and the ship's interior ramp from a dark blue
/// to a lighter one. A room that names no ramp falls back to its front
/// colour, at a tenth of it for the dark end.
pub fn ramp_ends(ramp: Option<&[[f32; 3]]>, front: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let Some(ramp) = ramp.filter(|ramp| !ramp.is_empty()) else {
        return ([front[0] * 0.1, front[1] * 0.1, front[2] * 0.1], front);
    };
    let peak = ramp
        .iter()
        .flat_map(|colour| *colour)
        .fold(0.0f32, f32::max)
        .max(0.001);
    let scale = |colour: [f32; 3]| {
        [
            colour[0] / peak * front[0],
            colour[1] / peak * front[1],
            colour[2] / peak * front[2],
        ]
    };
    (scale(ramp[0]), scale(ramp[ramp.len() - 1]))
}

/// A light standing ten metres along `toward`, shining at the origin.
///
/// `looking_at` has no answer when the light looks straight along its up
/// axis, and a ceiling light does exactly that: its up is leaned onto z
/// first so the transform is a turn rather than a nan.
pub fn light_transform(toward: Vec3) -> Transform {
    let toward = toward.normalize_or(Vec3::Y);
    let up = if toward.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    Transform::from_translation(toward * 10.0).looking_at(Vec3::ZERO, up)
}

/// Turns a room's profile into the lights the viewer spawns.
///
/// A `three_point` room gets its key light along `light_azimuth`/
/// `light_polar`, a fill from the other side in the profile's side colour and
/// a rim in its back colour. A `textured` room gets no sun, because the game
/// shades it from the ramp its `illumination_map` names: its brightest end
/// lights the room from above and its darkest from below. Both get an ambient
/// fill mixed from the front and side colours, tinted the way the room is and
/// strong enough to carry an interior on its own.
pub fn room_light(
    lighting: &swtor_world::lighting::Lighting,
    ramp: Option<&[[f32; 3]]>,
    lamps: &[swtor_world::lighting::Lamp],
) -> RoomLight {
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let colour = |c: [f32; 3]| Color::srgb(c[0], c[1], c[2]);
    let fill = mix(lighting.front, lighting.side, 0.5);
    // The ambient's colour carries the room's tint; its strength carries the
    // brightness, so a grey side light does not dim the tint as well.
    let brightest = fill[0].max(fill[1]).max(fill[2]).max(0.001);
    let tint = [
        fill[0] / brightest,
        fill[1] / brightest,
        fill[2] / brightest,
    ];
    let scale = light_scale();
    let tune = Lighting::current();
    let mut lights = Vec::new();
    let toward = viewer::dir_to_bevy(lighting.toward());
    if lighting.three_point() {
        // A polar past the horizon puts the light below the room, which the
        // game uses to say there is none; hold it just above instead.
        let key = if toward.y < 0.08 {
            Vec3::new(toward.x, 0.08, toward.z).normalize_or(Vec3::Y)
        } else {
            toward.normalize_or(Vec3::Y)
        };
        lights.push(OneLight {
            colour: colour(lighting.front),
            illuminance: tune.key_light * lighting.intensity * luma(lighting.front),
            toward: key,
            shadows: lighting.shadows,
        });
        lights.push(OneLight {
            colour: colour(lighting.side),
            illuminance: tune.fill_light * lighting.intensity * luma(lighting.side),
            toward: Vec3::new(-key.x, 0.35, -key.z).normalize_or(Vec3::Y),
            shadows: false,
        });
        if luma(lighting.back) > 0.02 {
            lights.push(OneLight {
                colour: colour(lighting.back),
                illuminance: tune.rim_light
                    * lighting.intensity
                    * lighting.rim
                    * luma(lighting.back),
                toward: Vec3::new(-key.x, 0.1, -key.z).normalize_or(Vec3::NEG_Z),
                shadows: false,
            });
        }
    } else if has_outdoor_sun(lighting) {
        // Outdoor planets (such as Tython) use `static_light_model = textured`
        // with a daytime light ramp (`tyt_exterior_lightramp`) and a real sun
        // direction (`light_azimuth`/`light_polar`). Use the ramp's bright end
        // as a daylight directional sun and its dark end as sky/bounce fill so
        // outdoor terrain and ruins are sunlit instead of lit like an indoor
        // ship corridor.
        let (low, high) = ramp_ends(ramp, lighting.front);
        // Outdoor profiles give the sun past the horizon (Tython's polar is
        // 139 degrees): read as the way the light travels, the sun stands
        // the other way round, 49 degrees up, which lights the faces the
        // game's own screenshots show lit (the Jedi Temple's front).
        let toward = if toward.y < 0.0 { -toward } else { toward };
        let sun_dir = if toward.y < 0.35 {
            Vec3::new(toward.x, 0.55, toward.z).normalize_or(Vec3::new(0.4, 0.75, 0.5).normalize())
        } else {
            toward.normalize_or(Vec3::new(0.4, 0.75, 0.5).normalize())
        };
        lights.push(OneLight {
            colour: colour(high),
            illuminance: tune.outdoor_sun * lighting.intensity,
            toward: sun_dir,
            shadows: lighting.shadows,
        });
        lights.push(OneLight {
            colour: colour(low),
            illuminance: tune.outdoor_fill * lighting.intensity,
            toward: Vec3::new(-sun_dir.x, 0.45, -sun_dir.z).normalize_or(Vec3::Y),
            shadows: false,
        });
    } else {
        // The room's ramp runs from its darkest end to its brightest. Two
        // slightly angled opposing directional lights approximate that ramp
        // across both horizontal floors and vertical walls without blowing out
        // flat decks or overpowering the room's placed lamps.
        let (low, high) = ramp_ends(ramp, lighting.front);
        lights.push(OneLight {
            colour: colour(high),
            illuminance: tune.ramp_high_light * lighting.intensity * ramp_light(),
            toward: Vec3::new(0.25, 0.94, 0.22).normalize(),
            shadows: false,
        });
        lights.push(OneLight {
            colour: colour(low),
            illuminance: tune.ramp_low_light * lighting.intensity * ramp_light(),
            toward: Vec3::new(-0.25, -0.94, -0.22).normalize(),
            shadows: false,
        });
    }
    // The room's own fixtures. Its lamps hang at the ceiling, so the light a
    // room gets from them comes from above, in their colour rather than the
    // profile's ramp colour. This is what makes the barracks read warm and a
    // corridor read blue: rooms whose lamps are amber get amber from above.
    if let Some((lamp_colour, lamp_strength)) = lamp_fill(lamps) {
        lights.push(OneLight {
            colour: colour(lamp_colour),
            illuminance: tune.lamp_room_fill * lighting.intensity * lamp_strength,
            toward: Vec3::Y,
            shadows: false,
        });
    }
    for light in &mut lights {
        light.illuminance *= scale;
    }
    RoomLight {
        ambient: colour(tint),
        brightness: scale * tune.ambient_fill * lighting.intensity * luma(fill),
        lights,
    }
}

/// The colour a room's fixtures put into it, weighted by their strength, and
/// their mean strength. `None` when the room places no lamp at all.
pub fn lamp_fill(lamps: &[swtor_world::lighting::Lamp]) -> Option<([f32; 3], f32)> {
    let mut sum = [0.0f32; 3];
    let mut weights = 0.0f32;
    for lamp in lamps {
        let weight = lamp.intensity.max(0.0);
        for (axis, part) in sum.iter_mut().enumerate() {
            *part += lamp.colour[axis] * weight;
        }
        weights += weight;
    }
    if lamps.is_empty() || weights <= 0.0 {
        return None;
    }
    let colour = [sum[0] / weights, sum[1] / weights, sum[2] / weights];
    Some((colour, weights / lamps.len() as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_takes_the_colour_of_its_lamps_weighted_by_strength() {
        let lamp = |colour: [f32; 3], intensity: f32| swtor_world::lighting::Lamp {
            room: "a_room".into(),
            position: [0.0; 3],
            range: 8.0,
            colour,
            intensity,
            profile: None,
            falloff: None,
            lens: None,
            rotation: [0.0; 3],
            light_type: swtor_world::lighting::LightType::Omni,
            inner_angle: None,
            outer_angle: None,
            shadow_angle: None,
            shadow_dead_zone: 0.01,
            shadow_depth_bias_modifier: 0.0,
            source_offset: 0.0,
            casts_shadows: false,
            restrict_to_room: false,
            reflect: false,
            do_bump: true,
            do_specular: true,
            do_heightmaps: true,
            do_granny: true,
            do_characters: true,
            do_speed_tree: true,
            do_water: true,
            aux_enum_3bit: 0,
            secondary_colour: None,
        };
        assert!(lamp_fill(&[]).is_none(), "a room with no lamp adds no fill");
        let warm = lamp_fill(&[lamp([1.0, 0.5, 0.0], 1.0), lamp([1.0, 0.5, 0.0], 3.0)]);
        assert_eq!(warm, Some(([1.0, 0.5, 0.0], 2.0)));
        let mixed = lamp_fill(&[lamp([0.0, 0.0, 1.0], 1.0), lamp([1.0, 1.0, 1.0], 1.0)]);
        assert_eq!(mixed.map(|(colour, _)| colour), Some([0.5, 0.5, 1.0]));
    }

    #[test]
    fn a_lamp_cone_stays_narrow_enough_for_its_shadow_map() {
        assert_eq!(lamp_cone(1.3, 1.57), (1.3, LAMP_OUTER_ANGLE_MAX));
        assert_eq!(lamp_cone(1.5, 1.57), (LAMP_OUTER_ANGLE_MAX, LAMP_OUTER_ANGLE_MAX));
        assert_eq!(lamp_cone(0.72, 1.15), (0.72, 1.15));
    }

    #[test]
    fn only_the_nearest_lamps_inside_reach_cast_shadows() {
        let lamp = Entity::from_bits;
        // A lamp every metre along a corridor, so more of them sit inside the
        // 30 m reach than the cap allows and the cap is what decides.
        let mut asked: Vec<(f32, Entity)> =
            (0..40).map(|i| (i as f32, lamp(100 + i as u64))).collect();
        // One lamp far beyond any room the player could be in.
        let tune = Lighting::default();
        asked.push((tune.lamp_shadow_reach + 1.0, lamp(999)));
        let chosen = lamps_to_shadow(asked, tune.lamp_shadows_near, tune.lamp_shadow_reach);
        assert_eq!(chosen.len(), tune.lamp_shadows_near);
        assert_eq!(chosen[0], lamp(100), "the nearest lamp comes first");
        assert!(
            !chosen.contains(&lamp(999)),
            "a lamp out of reach is left dark"
        );
        assert!(
            !chosen.contains(&lamp(100 + tune.lamp_shadows_near as u64)),
            "one lamp past the cap is left without a shadow"
        );
    }
}
