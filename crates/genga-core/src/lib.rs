//! # genga-core
//!
//! The scene data model. A [`Doc`] is one open file: objects, meshes, materials, actions and one
//! scene. Names are identity (like Blender): objects refer to meshes, materials and parents by name.
//!
//! Conventions, everywhere in Genga:
//! * right-handed, **Z up**, metres; cameras look down their local **-Z** with **+Y** up
//! * angles in the data model are **radians** (same as Blender's Python API)
//! * colours are **scene-linear** Rec.709 RGB(A) unless a name says `srgb`
//! * property names match Blender's Python API wherever the same thing exists there
//! * datablocks live in `Arc`s: cloning a `Doc` is cheap, that is how undo and render threads work.
//!   Mutate through `Doc::*_mut` (copy on write). Caches compare `Arc::ptr_eq`.

pub mod anim;
pub mod buf;
pub mod clay;
pub mod color;
pub mod data;
pub mod doc;
pub mod error;
pub mod eval;
pub mod file;
pub mod grade;
pub mod history;
pub mod human;
pub mod math;
pub mod mesh;
pub mod modifier;
pub mod nodes;
pub mod object;
pub mod preview;
pub mod primitives;
pub mod props;
pub mod render_mesh;
pub mod scene;

pub use anim::*;
pub use buf::Buf;
pub use clay::*;
pub use data::*;
pub use doc::*;
pub use error::{Error, Result};
pub use eval::*;
pub use grade::{ColorTable, Curves, Grade, ScreenKey};
pub use history::*;
pub use human::*;
pub use math::*;
pub use mesh::*;
pub use modifier::*;
pub use nodes::*;
pub use object::*;
pub use render_mesh::*;
pub use scene::*;

pub use glam;
pub use indexmap::{IndexMap, IndexSet};
pub use serde_json::{Value, json};
