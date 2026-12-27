//! What a finished but stiff model from the generator needs to live: [`face()`] gives a head real eyes that look
//! and close and a mouth that opens, [`clean`] takes marks off its skin, [`calm`] takes the edges of old faces out of its light, [`stray`] and [`spill`] what is painted beside the hands and behind the neck in a wrong place, [`neck`] puts a finer head on a body, [`Seam`] makes one skin of a bare chest and that head, [`dye`] gives the back of the head the colour of the hair, and [`hand`] a hand with five fingers. Works on the mesh and its picture alone; the operators around it are in
//! `genga-ops/src/domains/asset_parts.rs`. Everywhere: metres, Z up, the figure looks to -Y, its left is +X.

mod clean;
mod dye;
mod face;
mod find;
mod hair;
mod hand;
mod join;
mod sew;
mod soup;
mod view;
#[cfg(test)]
mod tests;

pub use clean::{calm, clean, spill, stray};
pub use dye::dye;
pub use face::{EXTRA, Face, KEYS, face};
pub use find::{Eye, Features, find, find_from};
pub use hair::{Metal, Tail, tails};
pub use hand::{Hand, hand};
pub use join::{Joined, neck};
pub use sew::Seam;
pub use soup::{Soup, Tri};
pub use view::View;
