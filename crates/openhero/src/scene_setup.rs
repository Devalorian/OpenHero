//! Camera, lighting, sky, texture upscaling, and animated material setup.

use super::*;

/// Builds what every run needs before an area is chosen: the main camera
/// with the settings that do not depend on the area, the HUD and the
/// crosshair. The area's own lighting is added to the camera by [`setup`].
pub(crate) fn setup_base(
    tune: Res<Tuned<Lighting>>,
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    mut images: ResMut<Assets<Image>>,
) {
    let started = std::time::Instant::now();
    commands.spawn((
        Camera3d::default(),
        bevy::camera::visibility::RenderLayers::from_layers(&[0, 2]),
        // The pass judges props from `play`'s frame, and `tor occlusion`
        // reads the same one: said out loud rather than left to Bevy's
        // default, so the two cannot drift.
        Projection::Perspective(PerspectiveProjection {
            fov: FOV_Y.to_radians(),
            far: 10_000.0,
            ..default()
        }),
        // Khronos PBR Neutral keeps colours faithful below 0.8 (unlike
        // Reinhard, which greyed midtones) and smoothly compresses HDR
        // highlights and emissive strips into bloom instead of clipping.
        Tonemapping::KhronosPbrNeutral,
        bevy::render::view::ColorGrading {
            global: bevy::render::view::ColorGradingGlobal {
                post_saturation: tune.saturation.clamp(0.0, 2.0),
                ..default()
            },
            ..default()
        },
        DebandDither::Enabled,
        // SSAO requires MSAA off; FXAA keeps edges smooth at low cost.
        // Explicit `DepthPrepass` guarantees live scene depth for soft particles
        // and depth-tested distortion even when SSAO is toggled off.
        Msaa::Off,
        bevy::core_pipeline::prepass::DepthPrepass,
        Fxaa::default(),
        ScreenSpaceAmbientOcclusion::default(),
        // Bevy builds the light cluster grid from the previous frame's
        // contents unless it is told otherwise: the far plane follows the
        // farthest light seen and `dynamic_resizing` follows the index
        // count. A ship with 121 lamps gives those two rules something to
        // oscillate over, and the room strobes between two brightnesses a
        // frame apart. A fixed grid answers the same way every frame.
        ClusterConfig::FixedZ {
            total: 4096,
            z_slices: 24,
            z_config: ClusterZConfig {
                first_slice_depth: 1.0,
                far_z_mode: ClusterFarZMode::Constant(tune.cluster_far),
            },
            dynamic_resizing: false,
        },
        Transform::from_xyz(0.0, 3.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        MainCamera,
    ));
    let install = open_or_shared_install(&mut commands, shared_install.as_deref());
    // The record catalog takes seconds to build and every area needs it:
    // start it now, on a worker, while the picker or the loading screen is
    // up (`CatalogBuild`).
    if let Some(install) = &install {
        start_catalog_build(&mut commands, install.clone());
    }
    // The run's clips and skeleton likewise (`viewer_bodies::prepare_clips`).
    commands.insert_resource(ClipsBuild(
        bevy::tasks::AsyncComputeTaskPool::get().spawn(async { viewer_bodies::prepare_clips() }),
    ));
    let art = hud::uiart::load_with_install(install.as_deref(), &mut images);
    info!(
        "perf: setup_base (uiart) took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    if art.is_empty() {
        eprintln!("hud: the game's interface pictures were not read; drawing the flat panels");
    } else {
        eprintln!("hud: {} interface pictures from the game", art.len());
    }
    hud::spawn(&mut commands, &mut images, &art);
    commands.spawn((
        Text::new("+"),
        TextFont {
            font_size: FontSize::Px(28.0),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            margin: UiRect {
                left: Val::Px(-8.0),
                top: Val::Px(-17.0),
                ..default()
            },
            ..default()
        },
        Visibility::Hidden,
        Reticle,
    ));
}

/// Runtime Depth-of-Field control resource synced to Bevy's `DepthOfField`
/// component on `MainCamera` (mirrors HeroEngine's `SetDepthOfField` API).
#[derive(Resource, Debug, Clone)]
pub(crate) struct CinematicDepthOfField {
    pub enabled: bool,
    pub focal_distance: f32,
    pub aperture_f_stops: f32,
    pub sensor_height: f32,
    pub max_circle_of_confusion_diameter: f32,
}

impl Default for CinematicDepthOfField {
    fn default() -> Self {
        Self {
            enabled: false,
            focal_distance: 6.0,
            aperture_f_stops: 2.8,
            sensor_height: 0.01866,
            max_circle_of_confusion_diameter: 32.0,
        }
    }
}

/// Syncs [`CinematicDepthOfField`] changes onto `MainCamera`.
pub(crate) fn sync_cinematic_dof(
    mut commands: Commands,
    dof: Res<CinematicDepthOfField>,
    cameras: Query<Entity, With<MainCamera>>,
) {
    if !dof.is_changed() {
        return;
    }
    for cam in &cameras {
        if dof.enabled {
            commands.entity(cam).insert(bevy::post_process::dof::DepthOfField {
                mode: bevy::post_process::dof::DepthOfFieldMode::Gaussian,
                focal_distance: dof.focal_distance.max(0.1),
                aperture_f_stops: dof.aperture_f_stops.max(0.5),
                sensor_height: dof.sensor_height.max(0.001),
                max_circle_of_confusion_diameter: dof.max_circle_of_confusion_diameter.max(1.0),
                ..default()
            });
        } else {
            commands
                .entity(cam)
                .remove::<bevy::post_process::dof::DepthOfField>();
        }
    }
}

/// Cinematic light override resource (`SetCinematicLightData`).
#[derive(Resource, Debug, Clone)]
pub(crate) struct CinematicLightData {
    pub enabled: bool,
    pub key_direction: Vec3,
    pub key_color: [f32; 3],
    pub key_intensity: f32,
    pub rim_color: [f32; 3],
    pub rim_intensity: f32,
    pub ambient_color: [f32; 3],
    pub ambient_brightness: f32,
}

impl Default for CinematicLightData {
    fn default() -> Self {
        Self {
            enabled: false,
            key_direction: Vec3::new(-0.4, -0.7, -0.5).normalize(),
            key_color: [1.0, 0.96, 0.9],
            key_intensity: 1.0,
            rim_color: [0.45, 0.65, 1.0],
            rim_intensity: 0.5,
            ambient_color: [0.35, 0.4, 0.5],
            ambient_brightness: 250.0,
        }
    }
}

/// Applies [`CinematicLightData`] overrides to the character key/rim lights and
/// camera ambient light while cinematic lighting is enabled.
pub(crate) fn sync_cinematic_light_data(
    cine: Res<CinematicLightData>,
    mut key_lights: Query<
        (&mut DirectionalLight, &mut Transform),
        (
            With<viewer_lighting::CharacterKeyLight>,
            Without<viewer_lighting::CharacterRimLight>,
        ),
    >,
    mut rim_lights: Query<
        &mut DirectionalLight,
        (
            With<viewer_lighting::CharacterRimLight>,
            Without<viewer_lighting::CharacterKeyLight>,
        ),
    >,
    mut ambients: Query<&mut AmbientLight, With<MainCamera>>,
) {
    if !cine.enabled {
        return;
    }
    let dir = cine.key_direction.normalize_or(Vec3::NEG_Y);
    for (mut light, mut tf) in &mut key_lights {
        light.color = Color::srgb(cine.key_color[0], cine.key_color[1], cine.key_color[2]);
        light.illuminance = (cine.key_intensity * 4_500.0).max(0.0);
        *tf = Transform::IDENTITY.looking_to(dir, Vec3::Y);
    }
    for mut light in &mut rim_lights {
        light.color = Color::srgb(cine.rim_color[0], cine.rim_color[1], cine.rim_color[2]);
        light.illuminance = (cine.rim_intensity * 2_500.0).max(0.0);
    }
    for mut ambient in &mut ambients {
        ambient.color = Color::srgb(
            cine.ambient_color[0],
            cine.ambient_color[1],
            cine.ambient_color[2],
        );
        ambient.brightness = cine.ambient_brightness.max(0.0);
    }
}

/// Builds a wider near-cascade configuration for directional lights so shadows
/// stay solid well past the player instead of thinning or vanishing a few metres
/// ahead of the third-person camera.
pub(crate) fn directional_shadow_cascades() -> bevy::light::CascadeShadowConfig {
    bevy::light::CascadeShadowConfigBuilder {
        num_cascades: 2,
        minimum_distance: 0.1,
        first_cascade_far_bound: 25.0,
        maximum_distance: 90.0,
        overlap_proportion: 0.2,
    }
    .build()
}

// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn setup(
    tune: Res<Tuned<Lighting>>,
    mut commands: Commands,
    game: Res<Game>,
    area_play: Option<Res<AreaPlay>>,
    lighting: Option<Res<AreaLighting>>,
    animation: Option<Res<AnimationSet>>,
    camera: Single<Entity, With<MainCamera>>,
    mut clear_color: ResMut<ClearColor>,
    mut cluster_settings: Option<ResMut<GlobalClusterSettings>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Areas like player ships and stations place 100+ point lights, which can
    // overflow the default 1024 Z-slice cluster capacity on the first frames.
    if let Some(settings) = cluster_settings.as_deref_mut()
        && let Some(gpu) = settings.gpu_clustering.as_mut()
    {
        gpu.initial_z_slice_list_capacity = gpu.initial_z_slice_list_capacity.max(4096);
    }
    let area_mode = area_play.is_some();
    // The practice arena and outdoor areas stand under a daytime sky; indoor
    // rooms below turn it dark again.
    clear_color.0 = Color::srgb(0.52, 0.62, 0.72);
    if let Some(area_light) = &lighting
        && (!area_light.lighting.outdoor
            || (!area_light.lighting.three_point() && area_light.lighting.polar > 90.0))
    {
        // Indoor rooms and space-facing interiors sit in dark space rather
        // than a bright daytime sky.
        clear_color.0 = Color::srgb(0.02, 0.03, 0.05);
    }
    // A room lights itself from its profile; the practice arena keeps a sun.
    let room = lighting.as_ref().map(|lighting| {
        room_light(
            &lighting.lighting,
            lighting.ramp.as_deref(),
            &lighting.lamps,
        )
    });
    let ambient = match &room {
        Some(room) => AmbientLight {
            color: room.ambient,
            // A room with an environment map lights itself from that, so the
            // flat fill stays low and preserves shadow contrast.
            brightness: ambient_light()
                * if lighting
                    .as_ref()
                    .is_some_and(|lighting| lighting.environment.is_some())
                {
                    room.brightness * tune.environment_ambient
                } else {
                    room.brightness
                },
            ..default()
        },
        None => AmbientLight {
            color: Color::srgb(0.92, 0.95, 1.0),
            brightness: tune.arena_ambient * light_scale(),
            ..default()
        },
    };
    let bloom_scale = lighting
        .as_ref()
        .map_or(1.0, |l| l.lighting.bloom_intensity)
        * bloom_light();
    let camera = camera.entity();
    commands.entity(camera).insert(ambient);
    if bloom_scale > 0.01 {
        commands.entity(camera).insert(Bloom {
            intensity: (tune.bloom * bloom_scale).clamp(0.0, tune.bloom_max),
            low_frequency_boost: 0.65,
            low_frequency_boost_curvature: 0.9,
            high_pass_frequency: 1.0,
            prefilter: BloomPrefilter {
                threshold: 1.05,
                threshold_softness: 0.35,
            },
            composite_mode: BloomCompositeMode::Additive,
            ..default()
        });
    }
    if let Some(area_light) = &lighting
        && area_light.lighting.fog_max > 0.01
        && area_light.lighting.fog_ramp > 0.0
    {
        let c = area_light.lighting.fog_colour;
        // [verify] the fog's unit. The ship's interiors give a start of 9 and a
        // ramp of 12 at a 52% maximum; read as 10-metre game units that is a
        // haze from 90 m, which never shows inside a room, and read as metres
        // it is a white wash over a 15 m room that the game's own footage does
        // not show. Until the unit and the colour are settled with a reference
        // frame, the game units stay, so an interior is left unfogged rather
        // than greyed out.
        let start = (area_light.lighting.fog_start * 10.0).max(0.0);
        let end = start + (area_light.lighting.fog_ramp * 10.0).max(1.0);
        commands.entity(camera).insert(DistanceFog {
            color: Color::srgba(
                c[0],
                c[1],
                c[2],
                area_light.lighting.fog_max.clamp(0.0, 1.0),
            ),
            falloff: FogFalloff::Linear { start, end },
            ..default()
        });
    }
    // The room's own cubemap, filtered on the GPU into its diffuse and
    // specular light by Bevy's probe pass.
    if let Some((environment, mean)) = lighting.as_ref().and_then(|lighting| {
        lighting
            .environment
            .as_ref()
            .map(|(handle, mean)| (handle.clone(), *mean))
    }) {
        commands
            .entity(camera)
            .insert(bevy::light::GeneratedEnvironmentMapLight {
                environment_map: environment,
                intensity: tune.environment_light
                    * environment_share(&lighting.as_ref().unwrap().lighting)
                    * environment_light()
                    / mean.max(0.0001),
                ..default()
            });
    }
    if let Some(area_light) = &lighting {
        let active_lut = area_light
            .color_cube
            .clone()
            .unwrap_or_else(|| area_light.identity_lut.clone());
        let lut_strength = if area_light.color_cube.is_some() {
            lut_light().clamp(0.0, 1.0)
        } else {
            0.0
        };
        commands.entity(camera).insert((
            viewer::colorcube::ColorCube {
                lut_a: active_lut.clone(),
                lut_b: active_lut,
            },
            viewer::colorcube::ColorCubeParams::new(0.0, lut_strength),
        ));
        let active_zone = area_light.zones.iter().position(|z| {
            z.zone
                .lighting
                .profile
                .eq_ignore_ascii_case(&area_light.lighting.profile)
        });
        commands.insert_resource(RoomTransition {
            active_zone,
            active_sky: area_light
                .lighting
                .skyscene_room
                .as_deref()
                .map(str::to_ascii_lowercase),
            lut_blend: 1.0,
            active_rim: area_light.lighting.rim,
        });
    }
    match &room {
        Some(room) => {
            let cascade_config = directional_shadow_cascades();
            for (slot, light) in room.lights.iter().enumerate() {
                commands.spawn((
                    DirectionalLight {
                        color: light.colour,
                        illuminance: light.illuminance,
                        // Cast soft shadows from the primary upper light so the
                        // player and companions ground cleanly on the deck.
                        shadow_maps_enabled: light.shadows || slot == 0,
                        shadow_depth_bias: 0.015,
                        shadow_normal_bias: 0.6,
                        ..default()
                    },
                    cascade_config.clone(),
                    light_transform(light.toward),
                    RoomLightSlot(slot),
                ));
            }
            // Subtle camera-relative character rim light driven by the room's
            // `rimlight_intensity` so characters read cleanly in dark alcoves.
            let rim_strength = lighting
                .as_ref()
                .map_or(1.0, |l| l.lighting.rim)
                .clamp(0.0, 3.0);
            commands.spawn((
                DirectionalLight {
                    color: Color::srgb(0.85, 0.92, 1.0),
                    illuminance: tune.character_rim_light * rim_strength * light_scale(),
                    shadow_maps_enabled: false,
                    ..default()
                },
                light_transform(Vec3::new(0.0, 0.35, -1.0)),
                CharacterRimLight,
            ));
            commands.spawn((
                DirectionalLight {
                    color: Color::srgb(1.0, 0.96, 0.91),
                    illuminance: 180.0 * light_scale(),
                    shadow_maps_enabled: false,
                    ..default()
                },
                light_transform(Vec3::new(0.45, 0.50, 0.72)),
                viewer_lighting::CharacterKeyLight,
            ));
        }
        None => {
            commands.spawn((
                DirectionalLight {
                    illuminance: tune.arena_sun * light_scale(),
                    shadow_maps_enabled: true,
                    shadow_depth_bias: 0.015,
                    shadow_normal_bias: 0.6,
                    ..default()
                },
                directional_shadow_cascades(),
                Transform::from_xyz(4.0, 10.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
                ArenaSun,
            ));
        }
    }
    // The lights the rooms place. Instance positions in `*.dat` are already in
    // Y-up Bevy metres (same space as placed props). Each lamp's range comes
    // from its instance scale (10-metre game units), and its turn is the
    // fixture's own: a lamp's light leaves it along its local +Z, which the
    // ship's own turns point down for 92% of them.
    if let Some(lighting) = &lighting {
        for lamp in &lighting.lamps {
            // Bevy spotlights use inverse-square falloff, so tall atrium
            // fixtures (15-35 m range in Carrick Station vs 8 m on class
            // ships) need super-linear range scaling to still reach the floor
            // while keeping 8 m ship lamps at 1.0x.
            let reach_scale = (lamp.range / 8.0).powf(1.5).clamp(0.35, 6.0);
            // A spot shines along its own -Z, so the fixture's +Z becomes that.
            let shines = viewer::model::placement_rotation(lamp.rotation) * Vec3::Z;
            let dir = shines.normalize_or(Vec3::NEG_Y);
            let turn = Quat::from_rotation_arc(Vec3::NEG_Z, dir);
            let pos = Vec3::from(lamp.position) + dir * (lamp.source_offset * 10.0);
            let falloff_scale = viewer_lighting::falloff_inner_scale(lamp.falloff.as_deref());
            let outer_raw = lamp.outer_angle.unwrap_or(tune.lamp_outer_angle);
            let inner_raw = lamp
                .inner_angle
                .unwrap_or(tune.lamp_inner_angle * falloff_scale);
            let (inner_angle, outer_angle) =
                viewer_lighting::lamp_cone(inner_raw.min(outer_raw), outer_raw);
            let room_lamp = RoomLamp {
                room: lamp.room.to_ascii_lowercase(),
                strength: lamp.intensity * reach_scale,
                falloff_inner_scale: falloff_scale,
                authored_inner_angle: lamp.inner_angle,
                authored_outer_angle: lamp.outer_angle,
                restrict_to_room: lamp.restrict_to_room,
                casts_shadows: lamp.casts_shadows,
                fade: 0.0,
                target_fade: 0.0,
            };
            let depth_bias = (0.015 + lamp.shadow_depth_bias_modifier).clamp(0.001, 0.25);
            if lamp.light_type == swtor_world::lighting::LightType::Omni {
                commands.spawn((
                    PointLight {
                        color: Color::srgb(lamp.colour[0], lamp.colour[1], lamp.colour[2]),
                        intensity: 0.0,
                        range: lamp.range,
                        radius: 0.15,
                        shadow_maps_enabled: false,
                        shadow_depth_bias: depth_bias,
                        shadow_normal_bias: 0.8,
                        ..default()
                    },
                    Transform::from_translation(pos),
                    Visibility::Hidden,
                    room_lamp,
                ));
            } else {
                commands.spawn((
                    SpotLight {
                        color: Color::srgb(lamp.colour[0], lamp.colour[1], lamp.colour[2]),
                        intensity: 0.0,
                        range: lamp.range,
                        inner_angle,
                        outer_angle,
                        radius: 0.15,
                        shadow_maps_enabled: false,
                        shadow_depth_bias: depth_bias,
                        shadow_normal_bias: 0.8,
                        ..default()
                    },
                    Transform::from_translation(pos).with_rotation(turn),
                    Visibility::Hidden,
                    room_lamp,
                ));
            }
        }
        // Spawn dynamic `_fxLightList` point lights declared by area
        // `\engine\fxplaceable.fxp` nodes (torches, braziers, holo consoles).
        for fx_light in &lighting.fx_lights {
            let base_intensity =
                (fx_light.intensity * 180_000.0 * lamp_light()).clamp(5_000.0, 2_500_000.0);
            commands.spawn((
                PointLight {
                    color: Color::srgb(fx_light.colour[0], fx_light.colour[1], fx_light.colour[2]),
                    intensity: 0.0,
                    range: fx_light.range,
                    radius: 0.2,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(Vec3::from(fx_light.position)),
                Visibility::Hidden,
                viewer_lighting::FxAreaLamp {
                    room: fx_light.room.clone(),
                    base_intensity,
                    fade: 0.0,
                },
            ));
        }
    }
    let capsule = meshes.add(Capsule3d::new(0.35, 1.1));
    let nose = meshes.add(Cuboid::new(0.2, 0.2, 0.4));
    // `show_area` builds the player's dressed body (defaulting to Vette) once
    // the install is open; the placeholder would otherwise stand in the same place.
    let dressed_player = area_mode
        && !viewer::run_env::var("OPENHERO_PLAYER").is_ok_and(|value| {
            let v = value.trim();
            v.is_empty() || v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("off")
        });
    for u in &game.world.units {
        if area_mode && u.id != PLAYER {
            continue;
        }
        if u.id == PLAYER && dressed_player {
            continue;
        }
        let colour = if !u.hostile {
            Color::srgb(0.25, 0.45, 0.85)
        } else if u.brain.as_ref().is_some_and(|b| b.reach > 1_000) {
            Color::srgb(0.75, 0.35, 0.25) // ranged
        } else {
            Color::srgb(0.8, 0.22, 0.22) // melee
        };
        let material = materials.add(colour);
        let root = commands
            .spawn((
                Transform::default(),
                Visibility::Inherited,
                Body(u.id),
                Tint(material.clone(), colour),
            ))
            .id();
        let animated = animation
            .as_ref()
            .filter(|_| u.id == PLAYER)
            .map(|set| std::sync::Arc::new((**set).clone()));
        if let Some(set) = animated {
            attach_animated_body(&mut commands, &mut meshes, set, root, material, None);
        } else {
            commands
                .entity(root)
                .insert((Mesh3d(capsule.clone()), MeshMaterial3d(material.clone())))
                .with_children(|c| {
                    // Shows which way the body faces.
                    c.spawn((
                        Mesh3d(nose.clone()),
                        MeshMaterial3d(material),
                        Transform::from_xyz(0.0, 0.35, -0.4),
                    ));
                });
        }
    }
    if !area_mode {
        commands.spawn((
            Mesh3d(meshes.add(Torus::new(0.5, 0.62))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(1.0, 0.85, 0.2),
                unlit: true,
                ..default()
            })),
            Transform::default(),
            Visibility::Hidden,
            TargetMarker,
        ));
    }
}

/// The light levels a room's profile is turned into are in
/// `data/tuning/lighting.txt` (`viewer::tune::Lighting`), so they can be
/// changed while the viewer runs.
use viewer::tune::{Lighting, Tuned};

/// Pairs of 1x and 2x texture handles for the player and NPCs so conversations
/// can swap in 2x upscaled textures and restore 1x when the conversation ends.
#[derive(Resource, Default)]
pub(crate) struct CharacterUpscalePairs(pub(crate) Vec<viewer::materials::UpscalePair>);

/// Texture swaps for the current upscale mode, keyed by the texture to
/// replace.
pub(crate) type TextureSwaps = std::collections::HashMap<AssetId<Image>, Handle<Image>>;

pub(crate) fn wants_swap(mat: &StandardMaterial, swaps: &TextureSwaps) -> bool {
    [&mat.base_color_texture, &mat.normal_map_texture]
        .into_iter()
        .any(|tex| tex.as_ref().is_some_and(|h| swaps.contains_key(&h.id())))
}

pub(crate) fn swap_textures(mat: &mut StandardMaterial, swaps: &TextureSwaps) {
    for tex in [&mut mat.base_color_texture, &mut mat.normal_map_texture] {
        if let Some(h) = tex
            && let Some(to) = swaps.get(&h.id())
        {
            *h = to.clone();
        }
    }
}

/// Changes only the assets that `differs` picks and returns how many.
/// `Assets::iter_mut` would flag every asset as modified, so the render
/// world re-prepares all of them and the collection reads as changed again
/// next frame.
pub(crate) fn set_where<A: Asset>(
    assets: &mut ResMut<Assets<A>>,
    differs: impl Fn(&A) -> bool,
    mut apply: impl FnMut(&mut A),
) -> usize {
    let ids: Vec<AssetId<A>> = assets
        .iter()
        .filter(|(_, a)| differs(a))
        .map(|(id, _)| id)
        .collect();
    for &id in &ids {
        if let Some(mut a) = assets.get_mut(id) {
            apply(&mut a);
        }
    }
    ids.len()
}

/// Updates the opt-in conversation CAS sharpen uniform and 2x texture swaps
/// across player and NPC materials when entering or leaving conversations.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_character_texture_options(
    game: Res<Game>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    mut creator: Option<ResMut<creator::CreatorScreen>>,
    mut pairs: Option<ResMut<CharacterUpscalePairs>>,
    mut images: ResMut<Assets<Image>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut skins: ResMut<Assets<viewer::skin::SkinMaterial>>,
    mut hairs: ResMut<Assets<viewer::hair::HairMaterial>>,
    mut garments: ResMut<Assets<viewer::garment::GarmentMaterial>>,
    mut upscaled_cache: Local<std::collections::HashMap<AssetId<Image>, Handle<Image>>>,
    mut last_sharpen: Local<Option<f32>>,
    mut last_upscale: Local<Option<bool>>,
) {
    if let Some(builder) = builder.as_deref_mut()
        && !builder.library.upscale_pairs.is_empty()
        && let Some(pairs) = pairs.as_deref_mut()
    {
        pairs.0.append(&mut builder.library.upscale_pairs);
        *last_upscale = None;
    }
    if let Some(creator) = creator.as_deref_mut()
        && !creator.library.upscale_pairs.is_empty()
        && let Some(pairs) = pairs.as_deref_mut()
    {
        pairs.0.append(&mut creator.library.upscale_pairs);
        *last_upscale = None;
    }

    let in_closeup = game.talk.is_some() || game.creating;
    let sharpen_on = (in_closeup && game.menu.subtitle.conversation_sharpen)
        || std::env::var_os("OPENHERO_CHAR_SHARPEN").is_some_and(|v| v == "1");
    let target = if sharpen_on { 0.65 } else { 0.0 };
    if *last_sharpen != Some(target)
        || skins.is_changed()
        || hairs.is_changed()
        || garments.is_changed()
    {
        *last_sharpen = Some(target);
        set_where(
            &mut skins,
            |m| m.extension.sharpen != target,
            |m| m.extension.sharpen = target,
        );
        set_where(
            &mut hairs,
            |m| m.extension.sharpen != target,
            |m| m.extension.sharpen = target,
        );
        set_where(
            &mut garments,
            |m| m.extension.sharpen != target,
            |m| m.extension.sharpen = target,
        );
    }

    let upscale_active = (in_closeup && game.menu.subtitle.character_upscale_2x)
        || std::env::var_os("OPENHERO_CHAR_UPSCALE").is_some_and(|v| v == "1");
    if let Some(pairs) = pairs.as_deref_mut()
        && (*last_upscale != Some(upscale_active)
            || skins.is_changed()
            || hairs.is_changed()
            || garments.is_changed())
    {
        if upscale_active {
            let mut ensure_2x = |h1: &Handle<Image>| -> Option<Handle<Image>> {
                if let Some(cached) = upscaled_cache.get(&h1.id()) {
                    return Some(cached.clone());
                }
                let src = images.get(h1)?;
                let up = viewer::materials::upscale_image_2x(src)?;
                let h2 = images.add(up);
                upscaled_cache.insert(h1.id(), h2.clone());
                Some(h2)
            };
            for pair in &mut pairs.0 {
                if pair.base_2x.is_none()
                    && let Some(h1) = &pair.base_1x
                {
                    pair.base_2x = ensure_2x(h1);
                }
                if pair.normal_2x.is_none()
                    && let Some(n1) = &pair.normal_1x
                {
                    pair.normal_2x = ensure_2x(n1);
                }
            }
        }
        let changed_mode = *last_upscale != Some(upscale_active);
        *last_upscale = Some(upscale_active);
        let swaps: TextureSwaps = pairs
            .0
            .iter()
            .flat_map(|p| [(&p.base_1x, &p.base_2x), (&p.normal_1x, &p.normal_2x)])
            .filter_map(|(one, two)| {
                let (one, two) = (one.as_ref()?, two.as_ref()?);
                Some(if upscale_active {
                    (one.id(), two.clone())
                } else {
                    (two.id(), one.clone())
                })
            })
            .collect();
        let mut swapped = 0usize;
        if !swaps.is_empty() {
            swapped += set_where(
                &mut standard,
                |m| wants_swap(m, &swaps),
                |m| swap_textures(m, &swaps),
            );
            swapped += set_where(
                &mut skins,
                |m| wants_swap(&m.base, &swaps),
                |m| swap_textures(&mut m.base, &swaps),
            );
            swapped += set_where(
                &mut hairs,
                |m| wants_swap(&m.base, &swaps),
                |m| swap_textures(&mut m.base, &swaps),
            );
            swapped += set_where(
                &mut garments,
                |m| wants_swap(&m.base, &swaps),
                |m| swap_textures(&mut m.base, &swaps),
            );
        }
        if changed_mode && swapped > 0 {
            println!(
                "character 2x upscale: swapped {swapped} material(s) to {}",
                if upscale_active { "2x" } else { "1x" }
            );
        }
    }
}

/// Tells the room lighting where to judge the room from this frame: always
/// the player's position (using the cutscene pose while a cutscene holds them,
/// and otherwise the player unit). Using the player rather than the cutscene
/// camera's `shot.eye` prevents tight reverse-angle shots from drifting across
/// room bounds and snapping the lighting to an adjacent room.
pub(crate) fn light_focus(
    game: Res<Game>,
    cutscene: Res<CutsceneState>,
    creating: Option<Res<creator::CreatorScreen>>,
    mut focus: ResMut<LightFocus>,
    mut studio: ResMut<viewer_lighting::StudioLighting>,
) {
    studio.active = creating.is_some();
    if let Some(screen) = creating.as_deref() {
        studio.facing = screen.yaw;
    }
    // SWTOR's creator films from its stage marks with its own lighting.
    studio.css = creating
        .as_deref()
        .and_then(|s| s.shot)
        .map(|(t, _)| t.forward().as_vec3());
    let in_cutscene = cutscene.player_pose.is_some()
        || game
            .talk
            .as_ref()
            .and_then(|t| t.director.as_ref())
            .and_then(|d| d.shot)
            .is_some();
    let player_pos = cutscene.player_pose.map(|pose| Vec3::from(pose.position)).or_else(|| {
        game.world
            .units
            .iter()
            .find(|u| u.id == PLAYER)
            .map(|player| viewer::to_bevy(player.position))
    });
    focus.0 = player_pos.map(|pos| (pos, in_cutscene));
}

/// Scrolls and rotates `uv_transform` on all `AnimatedUV` displays and holograms.
pub(crate) fn animate_materials(
    time: Res<Time>,
    area: Option<Res<AreaMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(area) = area else { return };
    if area.library.animated.is_empty() {
        return;
    }
    let elapsed = time.elapsed_secs();
    for anim in &area.library.animated {
        if let Some(mut mat) = materials.get_mut(&anim.handle) {
            let offset = Vec2::new(
                (anim.scroll.x * elapsed).fract(),
                (anim.scroll.y * elapsed).fract(),
            );
            let scale = bevy::math::Affine2::from_scale(anim.scale);
            let translate = bevy::math::Affine2::from_translation(offset);
            mat.uv_transform = if anim.rotation_speed.abs() > 1e-5 {
                let to_origin = bevy::math::Affine2::from_translation(-anim.pivot);
                let rot = bevy::math::Affine2::from_angle(anim.rotation_speed * elapsed);
                let from_origin = bevy::math::Affine2::from_translation(anim.pivot);
                translate * from_origin * rot * to_origin * scale
            } else {
                translate * scale
            };
        }
    }
}
