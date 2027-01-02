//! # genga-gen
//!
//! From a picture (or words) to a 3D model, on this computer. The heavy work is done by two programs
//! that are downloaded once ([`setup`]) and run as separate processes ([`engine`]):
//! * trellis.cpp (MIT) with Microsoft's TRELLIS.2 (MIT): picture to model
//! * stable-diffusion.cpp (MIT) with Z-Image-Turbo (Apache-2.0): words to picture; with
//!   FLUX.2 klein (Apache-2.0): the subject of a picture in another pose and from other sides; and with
//!   AnimeGen-I2V (Apache-2.0): the drawings between two pictures; and with Wan2.2-VACE-Fun
//!   (Apache-2.0): the drawings along the movement of a scene ([`follow`])
//!
//! Around them: [`picture`] cuts the subject out and says what is wrong with a picture, [`likeness`]
//! finds the camera a picture was taken with and measures how well a model matches it, [`paint`]
//! brings colours and details of the picture back onto the model, [`faces`] compares heads inside their
//! outlines and takes over the face of a given picture, [`detail`] brings redrawn close-ups of a finished
//! model back as fine colour, relief and roughness, [`motion`] evens out the colours of
//! drawn movement and measures whether anything moves.

pub mod detail;
pub mod engine;
pub mod faces;
pub mod follow;
pub mod likeness;
pub mod motion;
pub mod paint;
pub mod picture;
pub mod setup;

pub use genga_core::{Error, Result};
