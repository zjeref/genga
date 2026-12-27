//! Human motion on any rig: a character as joints and sizes ([`Figure`]), one drawing of it
//! ([`Stance`]), inverse kinematics, and clips on its layers.

pub mod body;
pub mod bvh;
mod clip;
mod figure;
mod ik;
mod retarget;
pub mod sides;

pub use clip::*;
pub use figure::*;
pub use ik::{Foot, Grip};
pub use retarget::retarget;
