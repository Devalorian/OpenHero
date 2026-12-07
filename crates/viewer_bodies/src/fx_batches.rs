//! Pooled dynamic batch submission queues for combat VFX trails, lightning
//! strips, 3D mesh particles, and motion trail accumulation state.
//!
//! Each queue collapses active primitives sharing the same texture/material
//! state into a single dynamic mesh draw call per frame.

use std::collections::HashMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

/// Key grouping dynamic ribbon trails or lightning strips into one draw call.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FxStripBatchKey {
    pub texture: Option<AssetId<Image>>,
    pub additive: bool,
}

struct PooledStripBatch {
    entity: Entity,
    mesh: Handle<Mesh>,
    _texture: Option<Handle<Image>>,
    was_visible: bool,
    last_vert_count: usize,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl PooledStripBatch {
    fn clear_frame(&mut self) {
        self.positions.clear();
        self.normals.clear();
        self.uvs.clear();
        self.colors.clear();
        self.indices.clear();
    }

    fn push_strip(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        uvs: &[[f32; 2]],
        colors: &[[f32; 4]],
        indices: &[u32],
    ) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(positions);
        self.normals.extend_from_slice(normals);
        self.uvs.extend_from_slice(uvs);
        self.colors.extend_from_slice(colors);
        self.indices.extend(indices.iter().map(|&idx| base + idx));
    }

    fn flush(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
    ) {
        if self.indices.is_empty() {
            if self.was_visible {
                commands.entity(self.entity).try_insert(Visibility::Hidden);
                self.was_visible = false;
            }
            return;
        }
        if !self.was_visible {
            commands.entity(self.entity).try_insert(Visibility::Visible);
            self.was_visible = true;
        }
        let vert_count = self.positions.len();
        if vert_count != self.last_vert_count {
            let mut new_mesh = Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::MAIN_WORLD
                    | bevy::asset::RenderAssetUsages::RENDER_WORLD,
            );
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone());
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals.clone());
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs.clone());
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colors.clone());
            new_mesh.insert_indices(bevy::mesh::Indices::U32(self.indices.clone()));
            self.mesh = meshes.add(new_mesh);
            self.last_vert_count = vert_count;
            commands
                .entity(self.entity)
                .try_insert(Mesh3d(self.mesh.clone()));
        } else if let Some(mut mesh) = meshes.get_mut(&self.mesh) {
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colors.clone());
            mesh.insert_indices(bevy::mesh::Indices::U32(self.indices.clone()));
        }
    }
}

fn spawn_strip_batch(
    texture: Option<&Handle<Image>>,
    additive: bool,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> PooledStripBatch {
    let mut mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::MAIN_WORLD | bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    // Seed with one degenerate triangle so Bevy's MeshAllocator never sees a 0-byte slab.
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 3]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; 3]);
    mesh.insert_indices(bevy::mesh::Indices::U32(vec![0, 0, 0]));
    let mesh_handle = meshes.add(mesh);
    let mat_handle = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: texture.cloned(),
        emissive: LinearRgba::BLACK,
        unlit: true,
        alpha_mode: if additive {
            AlphaMode::Add
        } else {
            AlphaMode::Blend
        },
        cull_mode: None,
        ..default()
    });
    let entity = commands
        .spawn((
            Mesh3d(mesh_handle.clone()),
            MeshMaterial3d(mat_handle),
            Transform::IDENTITY,
            Visibility::Hidden,
            NotShadowCaster,
            bevy::camera::visibility::NoFrustumCulling,
        ))
        .id();
    PooledStripBatch {
        entity,
        mesh: mesh_handle,
        _texture: texture.cloned(),
        was_visible: false,
        last_vert_count: 3,
        positions: Vec::with_capacity(256),
        normals: Vec::with_capacity(256),
        uvs: Vec::with_capacity(256),
        colors: Vec::with_capacity(256),
        indices: Vec::with_capacity(384),
    }
}

/// Pooled dynamic ribbon trail batcher (`TrailBatch` queue).
#[derive(Resource, Default)]
pub struct FxTrailBatches {
    batches: HashMap<FxStripBatchKey, PooledStripBatch>,
    submitted_this_frame: usize,
}

impl FxTrailBatches {
    pub fn begin_frame(&mut self) {
        self.submitted_this_frame = 0;
        for b in self.batches.values_mut() {
            b.clear_frame();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit(
        &mut self,
        texture: Option<&Handle<Image>>,
        additive: bool,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        uvs: &[[f32; 2]],
        colors: &[[f32; 4]],
        indices: &[u32],
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        if indices.is_empty() {
            return;
        }
        let key = FxStripBatchKey {
            texture: texture.map(Handle::id),
            additive,
        };
        let batch = self
            .batches
            .entry(key)
            .or_insert_with(|| spawn_strip_batch(texture, additive, commands, meshes, materials));
        batch.push_strip(positions, normals, uvs, colors, indices);
        self.submitted_this_frame += 1;
    }

    pub fn flush(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        for b in self.batches.values_mut() {
            b.flush(commands, meshes);
        }
    }

    pub fn submitted_count(&self) -> usize {
        self.submitted_this_frame
    }
}

/// Pooled dynamic lightning strip batcher (`LightningBatch` queue).
#[derive(Resource, Default)]
pub struct FxLightningBatches {
    batches: HashMap<FxStripBatchKey, PooledStripBatch>,
    submitted_this_frame: usize,
}

impl FxLightningBatches {
    pub fn begin_frame(&mut self) {
        self.submitted_this_frame = 0;
        for b in self.batches.values_mut() {
            b.clear_frame();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit(
        &mut self,
        texture: Option<&Handle<Image>>,
        additive: bool,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        uvs: &[[f32; 2]],
        colors: &[[f32; 4]],
        indices: &[u32],
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
    ) {
        if indices.is_empty() {
            return;
        }
        let key = FxStripBatchKey {
            texture: texture.map(Handle::id),
            additive,
        };
        let batch = self
            .batches
            .entry(key)
            .or_insert_with(|| spawn_strip_batch(texture, additive, commands, meshes, materials));
        batch.push_strip(positions, normals, uvs, colors, indices);
        self.submitted_this_frame += 1;
    }

    pub fn flush(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        for b in self.batches.values_mut() {
            b.flush(commands, meshes);
        }
    }

    pub fn submitted_count(&self) -> usize {
        self.submitted_this_frame
    }
}

/// One pooled 3D mesh particle instance submitted into [`FxModelBatches`].
#[derive(Clone, Debug)]
pub struct ModelBatchEntry {
    pub mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
    pub transform: Transform,
}

/// Pooled 3D mesh particle queue (`ModelBatch`) reusing spawned mesh entities
/// across frames instead of churning entity allocations.
#[derive(Resource, Default)]
pub struct FxModelBatches {
    pool: Vec<Entity>,
    active_count: usize,
    pending: Vec<ModelBatchEntry>,
}

impl FxModelBatches {
    pub fn begin_frame(&mut self) {
        self.pending.clear();
    }

    pub fn submit(&mut self, entry: ModelBatchEntry) {
        self.pending.push(entry);
    }

    pub fn flush(&mut self, commands: &mut Commands) {
        let needed = self.pending.len();
        while self.pool.len() < needed {
            let ent = commands
                .spawn((
                    Transform::IDENTITY,
                    Visibility::Hidden,
                    NotShadowCaster,
                ))
                .id();
            self.pool.push(ent);
        }
        for (i, entry) in self.pending.drain(..).enumerate() {
            commands.entity(self.pool[i]).try_insert((
                Mesh3d(entry.mesh),
                MeshMaterial3d(entry.material),
                entry.transform,
                Visibility::Visible,
            ));
        }
        for &ent in &self.pool[needed..] {
            commands.entity(ent).try_insert(Visibility::Hidden);
        }
        self.active_count = needed;
    }

    pub fn active_count(&self) -> usize {
        self.active_count
    }
}

/// Full-screen motion trail accumulation state (`EnableAccumTrails` / `EndAccumTrails`).
#[derive(Resource, Debug, Clone)]
pub struct FxAccumTrailState {
    pub enabled: bool,
    pub decay_rate: f32,
    pub tint: [f32; 3],
    /// Live smoothed blend weight (`0.0..=1.0`) driven by `sync_post_accum_blend`.
    pub active_blend: f32,
}

impl Default for FxAccumTrailState {
    fn default() -> Self {
        Self {
            enabled: false,
            decay_rate: 0.85,
            tint: [0.85, 0.92, 1.0],
            active_blend: 0.0,
        }
    }
}

impl FxAccumTrailState {
    /// Activates accumulation trails (`EnableAccumTrails`).
    pub fn enable(&mut self, decay_rate: f32) {
        self.enabled = true;
        self.decay_rate = decay_rate.clamp(0.0, 0.99);
        self.active_blend = self.active_blend.max(0.15);
    }

    /// Activates accumulation trails with a custom tint (`EnableAccumTrails`).
    pub fn enable_with_tint(&mut self, decay_rate: f32, tint: [f32; 3]) {
        self.tint = tint;
        self.enable(decay_rate);
    }

    /// Ends accumulation trails (`EndAccumTrails`), allowing the active trail
    /// weight to decay smoothly to zero.
    pub fn disable(&mut self) {
        self.enabled = false;
    }
}
