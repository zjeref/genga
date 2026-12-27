//! Acting. Everything here works on any [`Figure`](crate::motion::Figure) and ends in ordinary keyed clips.

mod fit;
mod gait;
mod gestures;
mod hands;
mod moods;
mod moves;
mod pose;
mod score;

pub use fit::*;
pub use gait::*;
pub use gestures::*;
pub use hands::*;
pub use moods::*;
pub use moves::*;
pub use pose::*;
pub use score::*;

use genga_core::*;

/// What the ground is at a place: the first surface below a point. `None` = nothing there.
pub type Ground<'a> = dyn Fn(Vec3) -> Option<(f32, Vec3)> + 'a;
