//! Physics: rigid bodies, cloth, particles, spring bones.
//!
//! Every solver is a cache over time: ask for a frame and it continues from the latest earlier frame
//! it has computed; asking for an earlier frame reads the cache. `key` identifies everything the
//! result depends on (settings, meshes, animation): when it changes, the cache starts over. Results
//! are deterministic. Before `frame_start` everything follows its animation.
//!
//! Solvers never look at a `Doc`: the caller passes closures that give the animated inputs at any
//! frame, already evaluated.

use genga_core::*;
use std::sync::Arc;

mod cloth;
mod collide;
mod fields;
mod folds;
mod hull;
mod noise;
mod particles;
mod rigid;
mod solver;
mod spring;
mod timeline;

pub use cloth::ClothCache;
pub use hull::{Hull, hull, hull_whole, hulls};
pub use particles::ParticleCache;
pub use rigid::{RigidCache, best_shape, check_bodies, is_closed, solid_volume};
pub use spring::SpringCache;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimTime {
    pub frame_start: f32,
    pub fps: f32,
    pub gravity: Vec3,
}

/// A rigid body as its animation places it at one frame.
#[derive(Clone)]
pub struct BodyInput {
    pub object: Arc<str>,
    pub settings: RigidBody,
    /// object space; used for hull and mesh shapes and for box/sphere sizes
    pub mesh: Arc<RenderMesh>,
    pub transform: Affine3A,
}
#[derive(Clone)]
pub struct FieldInput {
    pub field: ForceField,
    pub transform: Affine3A,
}
#[derive(Clone)]
pub struct ColliderInput {
    pub mesh: Arc<RenderMesh>,
    pub transform: Affine3A,
    pub thickness: f32,
    pub friction: f32,
}

/// Cloth input at one frame: the mesh as animation and earlier modifiers leave it.
#[derive(Clone)]
pub struct ClothInput {
    pub mesh: Arc<Mesh>,
    pub transform: Affine3A,
    pub colliders: Vec<ColliderInput>,
    pub fields: Vec<FieldInput>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub rotation: Quat,
    /// metres, after randomness and grow/shrink
    pub size: f32,
    /// 0..1 through its life
    pub age: f32,
    /// 0..1, fixed for this particle
    pub random: f32,
}
#[derive(Clone)]
pub struct EmitterInput {
    pub mesh: Arc<Mesh>,
    pub transform: Affine3A,
    pub colliders: Vec<ColliderInput>,
    pub fields: Vec<FieldInput>,
}
/// Bones as animation and constraints pose them at one frame, before springs.
#[derive(Clone)]
pub struct SpringInput {
    /// per bone of the armature: bone space -> armature space, posed
    pub pose: Arc<[Affine3A]>,
    pub object_to_world: Affine3A,
    /// winds and other fields that move the air
    pub fields: Vec<FieldInput>,
}
