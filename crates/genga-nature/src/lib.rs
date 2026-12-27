//! Nature for games: trees that grow from a few numbers, with their leaves, bark, three steps of detail and wind.
//!
//! What a kind of tree looks like is data (`kinds/*.json`); a folder in `GENGA_NATURE` goes before the built-in ones.
//! Everything here is drawn and grown by this code: no scans, no pictures from elsewhere.

mod bark;
mod crown;
mod far;
pub mod godot;
mod ground;
mod grow;
mod kind;
mod leaf;
mod low;
mod paint;
mod plant;
mod strip;
mod tree;
mod wood;

pub use ground::{Ground, ground, grounds};
pub use grow::{Limb, Skeleton, grow};
pub use kind::{Bark, Crown, Kind, Leaf, Season, Style, Wish, kinds};
pub use paint::Picture;
pub use plant::{plant, plants};
pub use tree::{Part, Pictures, Tree, tree};

/// A tree or a small plant, whichever the wish names.
pub fn make(w: &Wish) -> genga_core::Result<(Tree, Pictures)> {
    if plants().contains(&w.kind.as_str()) { plant(w) } else { tree(w) }
}

#[cfg(test)]
mod tests;
