//! From pictures and a story, or from a manga, to a film.

use crate::*;

mod board;
mod colors;
mod data;
mod like;
mod make;
mod manga;
mod project;
mod sheet;
mod speaker;
mod voice;

pub(super) fn register(r: &mut Registry) {
    project::register(r);
    manga::register(r);
    sheet::register(r);
    like::register(r);
    voice::register(r);
    make::register(r);
}
