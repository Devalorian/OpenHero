//! The player's and the target's faces, drawn into the HUD's portrait discs.
//!
//! The game renders each character's face into its own portrait frame. This
//! does the same with one small camera a portrait: the camera sits in front of
//! the character's head joint, looking at it, and draws into a 192-texel image
//! that the HUD shows clipped to the round disc of its frame.
//!
//! A portrait camera sees only [`PORTRAIT_LAYER`], which every body's pieces
//! are given beside layer 0, so the main camera keeps drawing them. Its far
//! plane is short, so a character standing behind the one a portrait is for
//! cannot show through. Its lights are on that same layer, so the scene is lit
//! exactly as it was.
//!
//! Nothing here reads the game's files: the face is the geometry the viewer
//! already draws, seen from in front of the head.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, ImageRenderTarget, RenderTarget};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use viewer::Stage;
use viewer::tune::Tunable;
use viewer_bodies::{Body, SkinnedBody, animate_skinned_bodies, head_joint};
use viewer_hud as hud;

use crate::Game;

/// The layer the portrait cameras draw. Every body's pieces are also on layer
/// 0, so the main camera keeps drawing them.
pub const PORTRAIT_LAYER: usize = 1;

/// Texels a side. The disc is 72 pixels, and a large window scales the UI up.
const SIZE: u32 = 192;

/// Metres from the face to the camera: far enough back to hold the head and
/// the top of the shoulders, which is the framing the game uses.
const REACH: f32 = 0.62;

/// How far a portrait camera sees. A character behind this one is further
/// from the camera than this, so it cannot appear in the frame.
const SIGHT: f32 = 1.15;

/// The faces the program has rendered, for the HUD's discs to draw.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Portraits {
    pub player: Option<Handle<Image>>,
    pub target: Option<Handle<Image>>,
    /// Incremented each time the player portrait camera finishes a 12-frame capture.
    pub player_capture_gen: u64,
    /// Incremented each time the target portrait camera finishes a 12-frame capture.
    pub target_capture_gen: u64,
}

/// Which character a portrait camera draws.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Portrait {
    Player,
    Target,
}

pub struct PortraitPlugin;

/// Snapshot state so each portrait renders a motionless bust once per body
/// (matching SWTOR) rather than a live moving camera.
#[derive(Resource, Default)]
struct SnapshotState {
    player_entity: Option<Entity>,
    player_frames_left: u8,
    target_entity: Option<Entity>,
    target_frames_left: u8,
}

impl Plugin for PortraitPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Portraits>()
            .init_resource::<SnapshotState>()
            .add_systems(Startup, start)
            .add_systems(
                Update,
                mark_pieces
                    .in_set(Stage::Animation)
                    .after(animate_skinned_bodies),
            )
            .add_systems(
                PostUpdate,
                aim.after(bevy::transform::TransformSystems::Propagate),
            );
    }
}

fn blank(images: &mut Assets<Image>) -> Handle<Image> {
    let mut image = Image::new_fill(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    // An image a camera draws into needs to be usable as a target as well,
    // and readable back for the Flash HUD's `img://rtt_*` portraits.
    image.texture_descriptor.usage |= TextureUsages::RENDER_ATTACHMENT
        | TextureUsages::COPY_DST
        | TextureUsages::COPY_SRC
        | TextureUsages::TEXTURE_BINDING;
    images.add(image)
}

fn camera(commands: &mut Commands, image: Handle<Image>, order: isize, kind: Portrait) {
    commands.spawn((
        Camera3d::default(),
        Camera {
            order,
            // Off until a character is found, so an empty disc costs nothing.
            is_active: false,
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
        RenderTarget::Image(ImageRenderTarget {
            handle: image,
            scale_factor: 1.0,
        }),
        Projection::Perspective(PerspectiveProjection {
            fov: 26f32.to_radians(),
            near: 0.05,
            far: SIGHT,
            ..default()
        }),
        Transform::default(),
        RenderLayers::layer(PORTRAIT_LAYER),
        Msaa::Off,
        Tonemapping::KhronosPbrNeutral,
        bevy::render::view::ColorGrading {
            global: bevy::render::view::ColorGradingGlobal {
                post_saturation: viewer::tune::Lighting::current().saturation.clamp(0.0, 2.0),
                ..default()
            },
            ..default()
        },
        kind,
    ));
}

fn start(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut portraits: ResMut<Portraits>,
) {
    let player = blank(&mut images);
    let target = blank(&mut images);
    portraits.player = Some(player.clone());
    portraits.target = Some(target.clone());
    camera(&mut commands, player, -2, Portrait::Player);
    camera(&mut commands, target, -1, Portrait::Target);
    // The scene's own lights are on layer 0 and do not reach these cameras, so
    // without their own lights the faces would come out black.
    commands.spawn((
        DirectionalLight {
            illuminance: 12_000.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(0.8, 1.4, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
        RenderLayers::layer(PORTRAIT_LAYER),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 3_000.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(-1.6, 0.6, -1.0).looking_at(Vec3::ZERO, Vec3::Y),
        RenderLayers::layer(PORTRAIT_LAYER),
    ));
}

/// Puts every mesh under a `Body` (head, hair, eyes, horns, armor, weapons)
/// on the portrait layer as well as layer 0, and re-arms the portrait snapshot
/// whenever new meshes finish attaching to the player or target body.
fn mark_pieces(
    mut commands: Commands,
    mut snap: ResMut<SnapshotState>,
    bodies: Query<(Entity, &Body)>,
    children: Query<&Children>,
    meshes: Query<
        Entity,
        (
            With<Mesh3d>,
            Without<RenderLayers>,
            Without<viewer_bodies::fx::FxNode>,
        ),
    >,
) {
    if meshes.is_empty() {
        return;
    }
    let layers = RenderLayers::from_layers(&[0, PORTRAIT_LAYER, 2]);
    let mut stack = Vec::new();
    for (root, body) in &bodies {
        let mut added = false;
        stack.clear();
        stack.push(root);
        while let Some(e) = stack.pop() {
            if meshes.get(e).is_ok() {
                commands.entity(e).insert(layers.clone());
                added = true;
            }
            if let Ok(ch) = children.get(e) {
                for child in ch.iter() {
                    stack.push(child);
                }
            }
        }
        if added {
            if body.0 == viewer::PLAYER {
                snap.player_frames_left = snap.player_frames_left.max(12);
            } else if snap.target_entity == Some(root) {
                snap.target_frames_left = snap.target_frames_left.max(12);
            }
        }
    }
}

/// Aims each portrait camera at its character's face for a few frames when
/// that body first appears, then freezes it so the portrait stays motionless.
fn aim(
    game: Res<Game>,
    mut snap: ResMut<SnapshotState>,
    mut portraits: ResMut<Portraits>,
    mut views: Query<(&Portrait, &mut Transform, &mut Camera)>,
    bodies: Query<(Entity, &Body, &SkinnedBody, &GlobalTransform)>,
    joints: Query<&GlobalTransform>,
) {
    let target = game.world.unit(viewer::PLAYER).and_then(|me| me.target);
    for (kind, mut transform, mut camera) in &mut views {
        let who = match kind {
            Portrait::Player => Some(viewer::PLAYER),
            Portrait::Target => target,
        };
        let found = who.and_then(|who| bodies.iter().find(|(_, body, _, _)| body.0 == who));
        let Some((entity, _, body, root)) = found else {
            camera.is_active = false;
            match kind {
                Portrait::Player => {
                    snap.player_entity = None;
                    snap.player_frames_left = 0;
                }
                Portrait::Target => {
                    snap.target_entity = None;
                    snap.target_frames_left = 0;
                }
            }
            continue;
        };
        let snap = &mut *snap;
        let (tracked, frames_left) = match kind {
            Portrait::Player => (&mut snap.player_entity, &mut snap.player_frames_left),
            Portrait::Target => (&mut snap.target_entity, &mut snap.target_frames_left),
        };
        if *tracked != Some(entity) {
            *tracked = Some(entity);
            // Render several frames after spawn so skinning, textures, and RenderLayers settle.
            *frames_left = 12;
        }
        if *frames_left == 0 {
            camera.is_active = false;
            continue;
        }
        let Some(head) = head_joint(body).and_then(|joint| joints.get(joint).ok()) else {
            camera.is_active = false;
            continue;
        };
        // A character's model faces +Z in its rest pose, and the root's turn
        // is what carries that into the world. Angle slightly 3/4 like SWTOR.
        let turn = root.rotation() * Vec3::Z;
        let flat = Vec3::new(turn.x, 0.0, turn.z).normalize_or_zero();
        let facing = if flat.length_squared() > 0.0 {
            Quat::from_rotation_y(0.30) * flat
        } else {
            Quat::from_rotation_y(0.30) * Vec3::Z
        };
        let at = head.translation();
        let look = at - Vec3::Y * 0.04;
        transform.translation = look + facing * (REACH + 0.04);
        transform.look_at(look, Vec3::Y);
        camera.is_active = true;
        *frames_left -= 1;
        if *frames_left == 0 {
            match kind {
                Portrait::Player => {
                    portraits.player_capture_gen = portraits.player_capture_gen.wrapping_add(1);
                }
                Portrait::Target => {
                    portraits.target_capture_gen = portraits.target_capture_gen.wrapping_add(1);
                }
            }
        }
    }
}

/// The HUD's discs draw whatever the portraits have drawn so far.
pub fn faces(portraits: &Portraits, model: &mut hud::Model) {
    model.player_portrait = portraits.player.clone();
    model.target_portrait = portraits.target.clone();
}
