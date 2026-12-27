//! What sound and pictures both need to know about the strips of a document.

use genga_core::*;
use std::{borrow::Cow, path::Path, sync::Arc, time::SystemTime};

/// The strips at a frame, with animated properties (`strips["Music"].volume`) applied.
pub fn strips_at(doc: &Doc, frame: f32) -> Cow<'_, [Strip]> {
    let sets: Vec<props::Set> = curves(doc).map(|c| props::Set { path: &c.data_path, index: c.array_index, value: c.eval(frame) }).collect();
    if sets.is_empty() {
        return Cow::Borrowed(&doc.scene.strips);
    }
    let mut s = Scene { strips: doc.scene.strips.clone(), ..Default::default() };
    props::apply(&mut s, Kind::Scene, &sets);
    Cow::Owned(s.strips)
}
fn curves(doc: &Doc) -> impl Iterator<Item = &FCurve> {
    let action = doc.scene.animation.action.as_ref().and_then(|a| doc.actions.get(a));
    action.into_iter().flat_map(|a| &a.fcurves).filter(|c| !c.mute && !c.keyframes.is_empty() && c.data_path.starts_with("strips["))
}
/// The curve that animates one number of a strip.
pub fn strip_curve<'a>(doc: &'a Doc, strip: usize, field: &str) -> Option<&'a FCurve> {
    let name = &doc.scene.strips[strip].name;
    curves(doc).find(|c| match props::parse_path(&c.data_path).as_deref() {
        Ok([_, which, props::Seg::Name(f)]) => {
            f == field
                && match which {
                    props::Seg::Index(i) => *i == strip,
                    props::Seg::Key(k) => k == name,
                    _ => false,
                }
        }
        _ => false,
    })
}

/// Which file, and which state of it: the key of the caches for sounds, pictures and scenes.
#[derive(Clone, PartialEq)]
pub enum Source {
    File(std::path::PathBuf, u64, SystemTime),
    Packed(Buf<u8>),
}
impl Source {
    pub fn file(path: &Path) -> Result<Source> {
        let m = std::fs::metadata(path).map_err(|e| Error::io(path, e))?;
        if m.is_dir() {
            return Err(Error::io(path, "this is a folder, not a file"));
        }
        Ok(Source::File(path.into(), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
    }
    pub fn same(&self, o: &Source) -> bool {
        match (self, o) {
            (Source::Packed(a), Source::Packed(b)) => a.ptr_eq(b),
            (Source::File(..), Source::File(..)) => self == o,
            _ => false,
        }
    }
}

/// Other .genga files used as shots. Loaded once, again when they changed on disk.
#[derive(Default)]
pub struct Shots(Vec<(Source, Arc<Doc>)>);
impl Shots {
    /// `doc.path` of the result is set, so relative paths inside it work.
    pub fn load(&mut self, path: &Path) -> Result<Arc<Doc>> {
        let s = Source::file(path)?;
        if let Some(h) = self.0.iter().find(|h| h.0.same(&s)) {
            return Ok(h.1.clone());
        }
        let mut d = file::load(path)?.doc;
        d.path = Some(path.into());
        let d = Arc::new(d);
        self.0.retain(|h| !matches!(&h.0, Source::File(p, ..) if p == path));
        self.0.push((s, d.clone()));
        Ok(d)
    }
}
/// Scenes inside scenes inside scenes: more is a circle.
pub const MAX_DEPTH: usize = 4;
/// The frame of a shot that is shown at a frame of the film. Shots run at their own speed: a 30 fps
/// scene in a 24 fps film keeps its timing.
pub fn shot_frame(strip: &Strip, first: f32, film: &Scene, shot: &Scene, frame: f32) -> f32 {
    first + (frame - strip.frame_start) * shot.fps.max(1e-3) / film.fps.max(1e-3)
}
