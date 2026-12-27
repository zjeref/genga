//! Characters made by code: a short description becomes a figure with skeleton, face, hair and
//! clothes. Start with [`create`]; [`spec::Spec`] is the description.

pub mod body;
mod build;
pub mod cheats;
pub mod faces;
pub mod geo;
mod game;
mod hair;
mod head;
mod looks;
pub mod marks;
mod outfit;
mod paint;
pub mod presets;
mod props;
mod rig;
pub mod spec;
pub mod words;

pub(crate) use body::{BONES, lone_hand};
pub use build::{Made, PART, PROP, all, create, parts, spec_of, update};

#[cfg(test)]
mod tests;
