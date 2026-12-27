//! # genga-vision
//!
//! What Genga can see: people and their joints in pictures ([`People`]), a skeleton for a mesh
//! ([`rig`]), motion from a film ([`mocap`]), the camera and light of a photo ([`photo`]), depth.
//!
//! The networks run inside the process, on the processor. Their weights are not part of Genga:
//! [`models`] knows where they come from, under which licence, and fetches them when asked to.

pub mod beast;
pub mod chains;
pub mod joints;
pub mod models;
mod net;
mod people;
pub mod person;
pub mod motion;
pub mod photo;
pub mod rig;
mod solve;
mod track;
pub mod views;
mod watch;
mod words;

pub use people::*;
pub use watch::*;
pub use words::*;
