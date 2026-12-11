//! The pooled queue for effect model meshes, and the full-screen motion
//! trail accumulation state.


use bevy::light::NotShadowCaster;
use bevy::prelude::*;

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
                .spawn((Transform::IDENTITY, Visibility::Hidden, NotShadowCaster))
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
