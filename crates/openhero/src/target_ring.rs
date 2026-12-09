//! SWTOR's target ring: the selected character's reticle on the ground, as
//! the game's `abilities/all/all_ui_targeting_reticle_<colour>` effects draw
//! it. Their `proj_outer_ring` projector lays
//! `art/fx/texture/symbol/all_proj_selection_targeting.dds` (two brackets
//! and a pointer) flat on the ground, added to what is there, in pure green
//! for a friend or red for an enemy. It fades in over half a second, then
//! breathes between 90% and 100% of its size every two seconds. Clearing the
//! target (Escape, a click on nothing) takes it away.

use bevy::prelude::*;
use viewer_bodies::{Body, SkinnedBody};

use crate::Game;

/// The game's picture of the ring.
const PICTURE: &str = "/resources/art/fx/texture/symbol/all_proj_selection_targeting.dds";
/// How wide the projector's square is on the ground, metres (the effect's
/// 0.2 scale of the engine projector).
const ACROSS: f32 = 2.0;
/// How far above the feet it lies, so the floor does not cut it.
const LIFT: f32 = 0.03;
/// The effects' colours (`_fxProjectionColor`).
const FRIEND: LinearRgba = LinearRgba::rgb(0.0, 1.0, 0.0);
const ENEMY: LinearRgba = LinearRgba::rgb(1.0, 0.0, 0.0);
/// `_fxProjectionColorIntensity`: up from nothing over this many seconds.
const FADE_IN: f32 = 0.5;
/// `_fxAnimatedScale`: from 90% to full size and back, each way this long.
const BREATHE: f32 = 2.0;

#[derive(Component)]
struct Ring;

/// The ring's material once its picture is read, and whom it is under.
#[derive(Default)]
struct Shown {
    material: Option<Handle<StandardMaterial>>,
    tried: bool,
    on: Option<Entity>,
    since: f32,
}

pub struct TargetRingPlugin;

impl Plugin for TargetRingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup).add_systems(
            PostUpdate,
            place.before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.spawn((
        Ring,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(ACROSS, ACROSS))),
        Transform::default(),
        Visibility::Hidden,
        bevy::light::NotShadowCaster,
    ));
}

/// Puts the ring under the current target, its pointer towards the player,
/// in the target's side's colour; hides it with no target.
#[allow(clippy::too_many_arguments)]
fn place(
    mut commands: Commands,
    game: Res<Game>,
    time: Res<Time>,
    install: Option<Res<viewer::SharedInstall>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    bodies: Query<(Entity, Option<&Body>, &GlobalTransform), With<SkinnedBody>>,
    mut ring: Query<(Entity, &mut Transform, &mut Visibility), With<Ring>>,
    mut shown: Local<Shown>,
) {
    let Ok((ring_entity, mut at, mut visible)) = ring.single_mut() else {
        return;
    };
    // The picture, read once from the install.
    if shown.material.is_none() && !shown.tried {
        let Some(install) = install else { return };
        shown.tried = true;
        let picture = install
            .0
            .read(PICTURE)
            .and_then(Result::ok)
            .ok_or_else(|| "not in the install".to_string())
            .and_then(|bytes| viewer::dds::image(&bytes));
        match picture {
            Ok(image) => {
                let material = materials.add(StandardMaterial {
                    base_color: FRIEND.into(),
                    base_color_texture: Some(images.add(image)),
                    // Additive, as the projector's ADDITIVE type: its black
                    // adds nothing.
                    alpha_mode: AlphaMode::Add,
                    unlit: true,
                    cull_mode: None,
                    depth_bias: 50.0,
                    ..default()
                });
                commands
                    .entity(ring_entity)
                    .insert(MeshMaterial3d(material.clone()));
                shown.material = Some(material);
            }
            Err(why) => warn!("target ring: {PICTURE}: {why}"),
        }
    }
    let Some(material) = shown.material.clone() else {
        return;
    };
    let unit = game.world.unit(viewer::PLAYER).and_then(|me| me.target);
    let found = match unit {
        Some(id) => bodies
            .iter()
            .find(|(_, b, _)| b.is_some_and(|b| b.0 == id))
            .map(|(e, _, t)| (e, *t, game.world.unit(id).is_some_and(|u| u.hostile))),
        None => game
            .picked_npc
            .and_then(|i| game.npcs.get(i))
            .and_then(|npc| {
                let near = viewer::to_bevy(npc.position);
                bodies
                    .iter()
                    .filter(|(_, b, _)| b.is_none())
                    .map(|(e, _, t)| (e, *t, t.translation().distance(near)))
                    .filter(|(_, _, d)| *d <= 2.0)
                    .min_by(|a, b| a.2.total_cmp(&b.2))
                    .map(|(e, t, _)| (e, t, false))
            }),
    };
    let Some((target, root, hostile)) = found else {
        *visible = Visibility::Hidden;
        shown.on = None;
        return;
    };
    let now = time.elapsed_secs();
    if shown.on != Some(target) {
        shown.on = Some(target);
        shown.since = now;
    }
    let age = now - shown.since;
    // The pointer, at the picture's foot (the plane's +Z), towards the
    // player.
    let here = root.translation();
    let player = bodies
        .iter()
        .find(|(_, b, _)| b.is_some_and(|b| b.0 == viewer::PLAYER))
        .map(|(_, _, t)| t.translation());
    let toward = player
        .map(|p| Vec3::new(p.x - here.x, 0.0, p.z - here.z))
        .filter(|d| d.length_squared() > 1e-4)
        .unwrap_or(Vec3::Z);
    let swing = (age / BREATHE).rem_euclid(2.0);
    let breathe = 0.9 + 0.1 * if swing < 1.0 { swing } else { 2.0 - swing };
    at.translation = here + Vec3::Y * LIFT;
    at.rotation = Quat::from_rotation_y(toward.x.atan2(toward.z));
    at.scale = Vec3::splat(breathe);
    *visible = Visibility::Visible;
    let strength = (age / FADE_IN).clamp(0.0, 1.0);
    let colour = (if hostile { ENEMY } else { FRIEND }) * strength;
    let want: Color = colour.into();
    if materials
        .get(&material)
        .is_some_and(|m| m.base_color != want)
        && let Some(mut m) = materials.get_mut(&material)
    {
        m.base_color = want;
    }
}
