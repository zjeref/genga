//! Geometry algorithms on `genga_core::Mesh`. Pure functions: data in, data out, no scene access
//! except through [`Resolver`].
//!
//! Owner M1: `topo`, `select`, `edit`, `uv`, `sculpt`. Owner M2: `modifiers` (and what it needs:
//! `bevel`, subdivision, booleans, decimation, remeshing...), `curve`, `text`. `bvh` is finished.

pub mod bake;
pub mod bevel;
pub mod boolean;
pub mod bvh;
pub mod cells;
mod carry;
pub mod clay;
pub mod curve;
pub mod decimate;
pub mod edit;
pub mod fill;
pub mod finish;
pub mod join;
pub mod limbs;
pub mod loose;
pub mod modifiers;
mod ocean;
pub mod remesh;
pub mod parts;
pub mod repair;
pub mod retopo;
mod sample;
mod scatter;
pub mod sculpt;
pub mod select;
mod skin;
mod solid;
pub mod subdiv;
pub mod text;
mod texture;
pub mod topo;
pub mod uv;

pub use carry::transformed;

use genga_core::*;
use std::sync::Arc;

/// How geometry code looks at the rest of the scene.
pub trait Resolver {
    fn matrix_world(&self, object: &str) -> Option<Affine3A>;
    /// evaluated polygon mesh of any geometry object, in its object space
    fn mesh(&self, object: &str) -> Option<Arc<Mesh>>;
    fn curve(&self, object: &str) -> Option<Arc<Curve>>;
    /// per bone name: rest space -> posed space, in the armature object's space
    fn skin_matrices(&self, armature_object: &str) -> Option<Arc<IndexMap<String, Affine3A>>>;
    fn image(&self, name: &str) -> Option<Arc<Image>>;
    fn collection_objects(&self, name: &str) -> Vec<String>;
}
/// Knows nothing; for tests and for modifiers that need no other object.
pub struct NoScene;
impl Resolver for NoScene {
    fn matrix_world(&self, _: &str) -> Option<Affine3A> { None }
    fn mesh(&self, _: &str) -> Option<Arc<Mesh>> { None }
    fn curve(&self, _: &str) -> Option<Arc<Curve>> { None }
    fn skin_matrices(&self, _: &str) -> Option<Arc<IndexMap<String, Affine3A>>> { None }
    fn image(&self, _: &str) -> Option<Arc<Image>> { None }
    fn collection_objects(&self, _: &str) -> Vec<String> { vec![] }
}
