//! [`Doc`](genga_core::Doc) + frame -> [`EvalScene`](genga_core::EvalScene).
//!
//! `graph` knows who depends on whom, `state` holds the values of one frame, `evaluator` brings
//! states up to date. The other modules each compute one kind of value:
//! `animate` + `expr` (curves, strips, drivers), `constraints`, `rig` + `pose` + `ik` (bones),
//! `skeleton` (posing for tools), `skin` + `geometry` + `draw` (shapes), `copies` (instances), `scene` (the result).

mod animate;
mod constraints;
mod copies;
mod draw;
mod evaluator;
mod expr;
mod geometry;
mod graph;
mod held;
mod ik;
mod pose;
mod rig;
mod scene;
mod skeleton;
mod skin;
mod state;

pub use animate::held_frame;
pub use evaluator::{Evaluator, Sample, SimKind, Simulated};
pub use expr::Expr;
pub use held::drawing;
pub use skeleton::Skeleton;

/// Get a shared value, making it if it is missing. `make` runs without the cell's lock (at worst twice):
/// it may use rayon, and a thread that waits inside rayon picks up other work, which could then wait for
/// this same lock for ever.
fn once<T>(cell: &std::sync::OnceLock<std::sync::Arc<T>>, make: impl FnOnce() -> T) -> &std::sync::Arc<T> {
    if let Some(v) = cell.get() {
        return v;
    }
    let v = std::sync::Arc::new(make());
    cell.get_or_init(|| v)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// viewport subdivision levels, `hide_viewport`
    #[default]
    Viewport,
    /// render levels, `hide_render`
    Render,
}
