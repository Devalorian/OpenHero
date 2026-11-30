//! Pieces of KJK's SWTOR layer written ahead of time, away from the game's
//! files. Nothing here reads SWTOR data: each module takes plain numbers
//! that the layer's own decoder supplies, and returns plain numbers in the
//! shapes KJK reads.
//!
//! - [`math`]: small vector, quaternion and transform types (no
//!   dependencies, so the crate builds anywhere).
//! - [`camera`]: a stage's origin from an actor mark, SWTOR camera marks as
//!   KOTOR placed cameras, and the keys of a "Move Camera To Mark" clip.
//! - [`conventions`]: SWTOR's mark conventions read off a stage's own marks.
//! - [`stats`]: SWTOR stats as the fields of KJK's combat sheet.
//! - [`mat`]: SWTOR's material files, and the texture maps they give a
//!   KJK mesh.
//! - [`wheel`]: where the dialogue wheel's slots stand, and which one the
//!   pointer or stick picks.
//! - [`combat`]: over-time effects, cast bars and channels, threat and
//!   guard, resources, stacks and buffs.
//!
//! Every convention the public data leaves open (SWTOR's axes, units,
//! angle signs, which way its field of view is measured, the stat curves)
//! is a setting, marked `[verify]` where its default is a guess.

pub mod camera;
pub mod combat;
pub mod conventions;
pub mod stats;
pub mod wheel;

// The format readers moved to `fmt_swtor`; re-exported so paths stay the same.
pub use fmt_swtor::{facefx, jba, mat, math, wwise};
