//! Dedicated batched blaster bolt fast path.
//!
//! Instead of spawning individual capsule entities or generic particle emitters
//! per blaster shot, this system registers reusable visual configurations and
//! submits all active bolts sharing a configuration into a single dynamic mesh
//! batch rendered with the `blaster_bolt.wgsl` three-stop hue-ramp shader.

use std::collections::HashMap;

use bevy::light::NotShadowCaster;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use play::{AbilityId, EntityId};

use crate::projectile_oracle::{ProjectileOracle, ProjectileTransactionId};

/// Default visual configuration ID for standard red blaster bolts.
pub const DEFAULT_BLASTER_CONFIG_ID: u64 = 1;
/// Visual configuration ID for blue/ion/Republic blaster bolts.
pub const BLUE_BLASTER_CONFIG_ID: u64 = 2;
/// Visual configuration ID for green/toxic blaster bolts.
pub const GREEN_BLASTER_CONFIG_ID: u64 = 3;
/// Visual configuration ID for yellow/gold blaster bolts.
pub const YELLOW_BLASTER_CONFIG_ID: u64 = 4;

/// Extended material combining Bevy's unlit additive pipeline with the
/// three-stop GPU hue-ramp blaster bolt shader.
pub type BlasterBoltMaterial = ExtendedMaterial<StandardMaterial, BlasterBoltExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct BlasterBoltUniform {
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub bloom_gain: f32,
    pub alpha_cutoff: f32,
    pub use_procedural: u32,
    pub _pad: u32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, BlasterBoltUniform)]
pub struct BlasterBoltExt {
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub bloom_gain: f32,
    pub alpha_cutoff: f32,
    pub use_procedural: u32,
}

impl From<&BlasterBoltExt> for BlasterBoltUniform {
    fn from(ext: &BlasterBoltExt) -> Self {
        Self {
            hue0: ext.hue0,
            hue1: ext.hue1,
            hue2: ext.hue2,
            bloom_gain: ext.bloom_gain,
            alpha_cutoff: ext.alpha_cutoff,
            use_procedural: ext.use_procedural,
            _pad: 0,
        }
    }
}

impl MaterialExtension for BlasterBoltExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/blaster_bolt.wgsl".into()
    }
}

/// Selects a built-in blaster visual configuration ID from an ability or
/// projectile name (blue/ion, green/acid, yellow/gold, or default red).
pub fn config_id_from_name(name: &str) -> u64 {
    let lower = name.to_ascii_lowercase();
    if lower.contains("ion")
        || lower.contains("cryo")
        || lower.contains("blue")
        || lower.contains("pulse")
        || lower.contains("republic")
    {
        BLUE_BLASTER_CONFIG_ID
    } else if lower.contains("acid")
        || lower.contains("poison")
        || lower.contains("corrosive")
        || lower.contains("green")
    {
        GREEN_BLASTER_CONFIG_ID
    } else if lower.contains("yellow") || lower.contains("gold") || lower.contains("solar") {
        YELLOW_BLASTER_CONFIG_ID
    } else {
        DEFAULT_BLASTER_CONFIG_ID
    }
}

/// Reusable visual configuration for a class of blaster bolts.
#[derive(Debug, Clone)]
pub struct BlasterVisualConfig {
    /// Outer halo hue stop (`.w` = luminance position, typically `0.0`).
    pub hue0: Vec4,
    /// Mid-body hue stop (`.w` = luminance position, typically `0.5`).
    pub hue1: Vec4,
    /// Hot plasma core hue stop (`.w` = luminance position, typically `1.0`).
    pub hue2: Vec4,
    /// Emissive bloom multiplier.
    pub bloom_gain: f32,
    /// Visual length of one bolt in metres.
    pub length_m: f32,
    /// Visual half-width of one bolt in metres.
    pub width_m: f32,
    /// Default bolt travel speed in metres per second.
    pub speed_m: f32,
    /// Optional diffuse bolt texture (uses procedural plasma profile when `None`).
    pub texture: Option<Handle<Image>>,
}

impl BlasterVisualConfig {
    /// Standard red/orange blaster bolt preset.
    pub fn red_default() -> Self {
        Self {
            hue0: Vec4::new(0.85, 0.08, 0.04, 0.0),
            hue1: Vec4::new(1.00, 0.32, 0.12, 0.55),
            hue2: Vec4::new(1.00, 0.96, 0.90, 0.95),
            bloom_gain: 4.5,
            length_m: 1.35,
            width_m: 0.09,
            speed_m: 40.0,
            texture: None,
        }
    }

    /// Blue/cyan Republic or ion blaster bolt preset.
    pub fn blue_ion() -> Self {
        Self {
            hue0: Vec4::new(0.05, 0.30, 0.95, 0.0),
            hue1: Vec4::new(0.25, 0.72, 1.00, 0.55),
            hue2: Vec4::new(0.92, 0.98, 1.00, 0.95),
            bloom_gain: 4.5,
            length_m: 1.35,
            width_m: 0.09,
            speed_m: 40.0,
            texture: None,
        }
    }

    /// Green blaster bolt preset.
    pub fn green() -> Self {
        Self {
            hue0: Vec4::new(0.06, 0.75, 0.15, 0.0),
            hue1: Vec4::new(0.35, 1.00, 0.28, 0.55),
            hue2: Vec4::new(0.92, 1.00, 0.92, 0.95),
            bloom_gain: 4.2,
            length_m: 1.35,
            width_m: 0.09,
            speed_m: 40.0,
            texture: None,
        }
    }

    /// Yellow/gold blaster bolt preset.
    pub fn yellow() -> Self {
        Self {
            hue0: Vec4::new(0.95, 0.55, 0.05, 0.0),
            hue1: Vec4::new(1.00, 0.85, 0.22, 0.55),
            hue2: Vec4::new(1.00, 0.98, 0.88, 0.95),
            bloom_gain: 4.5,
            length_m: 1.35,
            width_m: 0.09,
            speed_m: 40.0,
            texture: None,
        }
    }
}

/// One blaster bolt waiting to leave a weapon muzzle or actively flying.
#[derive(Debug, Clone)]
pub struct ActiveBlasterBolt {
    pub config_id: u64,
    pub muzzle: Option<Entity>,
    pub from: Vec3,
    pub to: Vec3,
    pub wait_secs: f32,
    pub launched: bool,
    pub travelled: f32,
    pub speed_m: f32,
    pub tx_id: Option<ProjectileTransactionId>,
}

struct BlasterBatch {
    entity: Entity,
    mesh: Handle<Mesh>,
    material: Handle<BlasterBoltMaterial>,
    config: BlasterVisualConfig,
    was_visible: bool,
    last_vert_count: usize,
}

/// Formats the canonical blaster material name (`BlasterMaterial_%d_%.1f`,
/// fallback `BlasterMaterial_errorMaterial`).
pub fn blaster_material_name(config_id: u64, speed_he: f32) -> String {
    if config_id == 0 {
        "BlasterMaterial_errorMaterial".to_string()
    } else {
        format!("BlasterMaterial_{config_id}_{speed_he:.1}")
    }
}

/// Debug toggles matching SWTOR's `BlastersDrawErrorMaterial`,
/// `BlastersDrawMuzzleLocators`, and `BlastersPause`.
#[derive(Debug, Clone, Copy, Default)]
pub struct BlasterDebugFlags {
    pub draw_error_material: bool,
    pub draw_muzzle_locators: bool,
    pub pause: bool,
}

/// Pooled batched blaster bolt renderer and flight manager.
#[derive(Resource, Default)]
pub struct BlasterBatchSystem {
    configs: HashMap<u64, BlasterVisualConfig>,
    batches: HashMap<u64, BlasterBatch>,
    bolts: Vec<ActiveBlasterBolt>,
    pub debug: BlasterDebugFlags,
}

impl BlasterBatchSystem {
    /// Registers or updates a reusable blaster visual configuration.
    pub fn update_visual_config(
        &mut self,
        config_id: u64,
        config: BlasterVisualConfig,
        materials: Option<&mut Assets<BlasterBoltMaterial>>,
    ) {
        if let Some(batch) = self.batches.get_mut(&config_id) {
            batch.config = config.clone();
            if let Some(mats) = materials
                && let Some(mut mat) = mats.get_mut(&batch.material)
            {
                mat.base.base_color_texture = config.texture.clone();
                mat.extension.hue0 = config.hue0;
                mat.extension.hue1 = config.hue1;
                mat.extension.hue2 = config.hue2;
                let (base_w, bloom_w) = crate::fx::pack_bloom_material_params(3, true);
                mat.extension.bloom_gain = config.bloom_gain * (base_w + bloom_w * 0.5);
                mat.extension.use_procedural = u32::from(config.texture.is_none());
            }
        }
        self.configs.insert(config_id, config);
    }

    /// Removes a visual configuration and despawns its pooled batch entity.
    pub fn delete_visual_config(&mut self, config_id: u64, commands: &mut Commands) {
        self.configs.remove(&config_id);
        if let Some(batch) = self.batches.remove(&config_id) {
            commands.entity(batch.entity).try_despawn();
        }
    }

    /// Queues a blaster bolt into the dedicated batched fast path.
    #[allow(clippy::too_many_arguments)]
    pub fn fire_bolt(
        &mut self,
        config_id: u64,
        muzzle: Option<Entity>,
        fallback_from: Vec3,
        to: Vec3,
        wait_secs: f32,
        speed_override: Option<f32>,
        oracle_meta: Option<(EntityId, Option<EntityId>, AbilityId, f32)>,
        oracle: Option<&mut ProjectileOracle>,
    ) {
        self.ensure_default_configs();
        let speed_m = speed_override.unwrap_or_else(|| {
            self.configs
                .get(&config_id)
                .map_or(40.0, |c| c.speed_m)
        });
        let tx_id = if wait_secs <= 0.0 {
            if let (Some((caster, target, ability, near_m)), Some(orc)) = (oracle_meta, oracle) {
                Some(orc.register(
                    caster,
                    target,
                    ability,
                    "blaster_bolt",
                    fallback_from,
                    to,
                    speed_m,
                    near_m,
                    4.0,
                ))
            } else {
                None
            }
        } else {
            None
        };
        self.bolts.push(ActiveBlasterBolt {
            config_id,
            muzzle,
            from: fallback_from,
            to,
            wait_secs: wait_secs.max(0.0),
            launched: wait_secs <= 0.0,
            travelled: 0.0,
            speed_m,
            tx_id,
        });
    }

    /// Returns the number of active and queued bolts.
    pub fn active_count(&self) -> usize {
        self.bolts.len()
    }

    fn ensure_default_configs(&mut self) {
        self.configs
            .entry(DEFAULT_BLASTER_CONFIG_ID)
            .or_insert_with(BlasterVisualConfig::red_default);
        self.configs
            .entry(BLUE_BLASTER_CONFIG_ID)
            .or_insert_with(BlasterVisualConfig::blue_ion);
        self.configs
            .entry(GREEN_BLASTER_CONFIG_ID)
            .or_insert_with(BlasterVisualConfig::green);
        self.configs
            .entry(YELLOW_BLASTER_CONFIG_ID)
            .or_insert_with(BlasterVisualConfig::yellow);
    }

    /// Steps every active blaster bolt and rebuilds the pooled crossed-quad
    /// batch meshes in one pass per visual configuration.
    pub fn step(
        &mut self,
        dt: f32,
        places: &Query<&GlobalTransform>,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<BlasterBoltMaterial>,
    ) {
        self.ensure_default_configs();
        if self.debug.pause {
            return;
        }

        // Advance bolts and drop any that have reached their target.
        self.bolts.retain_mut(|bolt| {
            if !bolt.launched {
                bolt.wait_secs -= dt;
                if bolt.wait_secs > 0.0 {
                    return true;
                }
                bolt.launched = true;
                if let Some(m) = bolt.muzzle
                    && let Ok(xf) = places.get(m)
                {
                    bolt.from = xf.translation();
                }
            }
            bolt.travelled += bolt.speed_m * dt;
            let total = bolt.from.distance(bolt.to);
            bolt.travelled < total
        });

        // Group live bolt indices by visual config ID.
        let mut by_cfg: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, bolt) in self.bolts.iter().enumerate() {
            if bolt.launched {
                by_cfg.entry(bolt.config_id).or_default().push(i);
            }
        }

        // Ensure a pooled batch entity exists for every active config.
        for &cfg_id in by_cfg.keys() {
            if !self.batches.contains_key(&cfg_id) {
                let cfg = self
                    .configs
                    .get(&cfg_id)
                    .cloned()
                    .unwrap_or_else(BlasterVisualConfig::red_default);
                let mut mesh = Mesh::new(
                    bevy::mesh::PrimitiveTopology::TriangleList,
                    bevy::asset::RenderAssetUsages::MAIN_WORLD
                        | bevy::asset::RenderAssetUsages::RENDER_WORLD,
                );
                // Seed with one degenerate triangle so Bevy's MeshAllocator never sees a 0-byte slab.
                mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
                mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 3]);
                mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3]);
                mesh.insert_indices(bevy::mesh::Indices::U32(vec![0, 0, 0]));
                let mesh_handle = meshes.add(mesh);
                let mat_handle = materials.add(BlasterBoltMaterial {
                    base: StandardMaterial {
                        base_color: Color::WHITE,
                        base_color_texture: cfg.texture.clone(),
                        emissive: LinearRgba::BLACK,
                        unlit: true,
                        alpha_mode: AlphaMode::Add,
                        cull_mode: None,
                        ..default()
                    },
                    extension: BlasterBoltExt {
                        hue0: cfg.hue0,
                        hue1: cfg.hue1,
                        hue2: cfg.hue2,
                        bloom_gain: {
                            let (base_w, bloom_w) = crate::fx::pack_bloom_material_params(3, true);
                            cfg.bloom_gain * (base_w + bloom_w * 0.5)
                        },
                        alpha_cutoff: 0.0079,
                        use_procedural: u32::from(cfg.texture.is_none()),
                    },
                });
                let entity = commands
                    .spawn((
                        Mesh3d(mesh_handle.clone()),
                        MeshMaterial3d(mat_handle.clone()),
                        Transform::IDENTITY,
                        Visibility::Visible,
                        NotShadowCaster,
                        bevy::camera::visibility::NoFrustumCulling,
                    ))
                    .id();
                self.batches.insert(
                    cfg_id,
                    BlasterBatch {
                        entity,
                        mesh: mesh_handle,
                        material: mat_handle,
                        config: cfg,
                        was_visible: true,
                        last_vert_count: 3,
                    },
                );
            }
        }

        // Rebuild crossed-quad geometry for each pooled batch.
        for (&cfg_id, batch) in &mut self.batches {
            let Some(indices) = by_cfg.get(&cfg_id) else {
                if batch.was_visible {
                    commands.entity(batch.entity).try_insert(Visibility::Hidden);
                    batch.was_visible = false;
                }
                continue;
            };
            if !batch.was_visible {
                commands.entity(batch.entity).try_insert(Visibility::Visible);
                batch.was_visible = true;
            }
            // Each bolt is 2 orthogonal crossed quads (8 vertices, 12 indices)
            // so it stays volumetric from every viewing angle.
            let mut positions = Vec::with_capacity(indices.len() * 8);
            let mut normals = Vec::with_capacity(indices.len() * 8);
            let mut uvs = Vec::with_capacity(indices.len() * 8);
            let mut tris = Vec::with_capacity(indices.len() * 12);

            let half_len = batch.config.length_m * 0.5;
            let half_w = batch.config.width_m * 0.5;

            for &bi in indices {
                let bolt = &self.bolts[bi];
                let total = bolt.from.distance(bolt.to).max(0.001);
                let dir = (bolt.to - bolt.from) / total;
                let center = bolt.from + dir * bolt.travelled;
                let tail = center - dir * half_len.min(bolt.travelled);
                let head = center + dir * half_len.min((total - bolt.travelled).max(0.05));

                let up_ref = if dir.y.abs() > 0.95 { Vec3::X } else { Vec3::Y };
                let right = dir.cross(up_ref).normalize_or_zero();
                let up = right.cross(dir).normalize_or_zero();

                for (axis, norm) in [(right, up), (up, right)] {
                    let base_v = positions.len() as u32;
                    let off = axis * half_w;
                    positions.push((tail - off).to_array());
                    positions.push((tail + off).to_array());
                    positions.push((head + off).to_array());
                    positions.push((head - off).to_array());
                    let n = norm.to_array();
                    normals.extend_from_slice(&[n, n, n, n]);
                    uvs.extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
                    tris.extend_from_slice(&[
                        base_v,
                        base_v + 1,
                        base_v + 2,
                        base_v,
                        base_v + 2,
                        base_v + 3,
                    ]);
                }
            }

            let vert_count = positions.len();
            if vert_count == 0 {
                if batch.was_visible {
                    commands.entity(batch.entity).try_insert(Visibility::Hidden);
                    batch.was_visible = false;
                }
                continue;
            }
            if vert_count != batch.last_vert_count {
                let mut new_mesh = Mesh::new(
                    bevy::mesh::PrimitiveTopology::TriangleList,
                    bevy::asset::RenderAssetUsages::MAIN_WORLD
                        | bevy::asset::RenderAssetUsages::RENDER_WORLD,
                );
                new_mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
                new_mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
                new_mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
                new_mesh.insert_indices(bevy::mesh::Indices::U32(tris));
                batch.mesh = meshes.add(new_mesh);
                batch.last_vert_count = vert_count;
                commands
                    .entity(batch.entity)
                    .try_insert(Mesh3d(batch.mesh.clone()));
            } else if let Some(mut mesh) = meshes.get_mut(&batch.mesh) {
                mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
                mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
                mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
                mesh.insert_indices(bevy::mesh::Indices::U32(tris));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_configs_exist_and_fire_queues_bolt() {
        let mut sys = BlasterBatchSystem::default();
        sys.fire_bolt(
            DEFAULT_BLASTER_CONFIG_ID,
            None,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 20.0),
            0.0,
            None,
            None,
            None,
        );
        assert_eq!(sys.active_count(), 1);
    }
}
