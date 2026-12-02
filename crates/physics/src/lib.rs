//! Runtime physics simulation for OpenHero.
//!
//! - [`cloth`]: Particle and bone-chain simulation for hair, lekku, skirts,
//!   and capes.
//! - [`ragdoll`]: Active ragdolls built from skeleton capsules and Rapier
//!   joints.

pub mod cloth;
pub mod ragdoll;
