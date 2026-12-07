//! Forgetting upgraded materials whose source is gone.
//!
//! Each material extension (eyes, skin, hair, garments, sabers, terrain,
//! vegetation, holograms, layered effects) keeps the materials it made by
//! the `StandardMaterial` it made them from, so a material many meshes share
//! is upgraded once. Those caches hold their materials, and with them every
//! texture, for as long as the run lasts. When an area is left (or a body
//! re-dressed) the source materials are freed, and their upgrades must go
//! too, or every area visited stays in memory.

use std::collections::HashSet;

use bevy::prelude::*;

/// A cache of upgraded materials keyed by the material they came from.
pub trait ForgetMaterials: Resource {
    /// Lets go of every upgrade made from one of `gone`.
    fn forget(&mut self, gone: &HashSet<AssetId<StandardMaterial>>);
}

/// Prunes `C` of upgrades whose source material was freed this frame.
pub fn prune<C: ForgetMaterials + Component<Mutability = bevy::ecs::component::Mutable>>(
    mut events: MessageReader<AssetEvent<StandardMaterial>>,
    mut cache: ResMut<C>,
) {
    let gone: HashSet<AssetId<StandardMaterial>> = events
        .read()
        .filter_map(|e| match e {
            AssetEvent::Removed { id } => Some(*id),
            _ => None,
        })
        .collect();
    if !gone.is_empty() {
        cache.forget(&gone);
    }
}
