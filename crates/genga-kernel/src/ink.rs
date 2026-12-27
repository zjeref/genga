//! Where ink lines belong: a test between two neighbouring samples of the line buffers. Pure functions,
//! the same on every device.

use crate::math::*;

/// What the line buffers know about a sample.
#[derive(Clone, Copy)]
pub struct Sample {
    pub normal: V3,
    /// metres in front of the camera
    pub depth: f32,
    /// 0 = nothing there
    pub object: u32,
    /// upper half: material, lower half: connected piece of the mesh
    pub part: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rules {
    /// a step in depth counts from here: x + y * depth metres
    pub step: V2,
    /// cosine and angle where folds start
    pub fold_cos: f32,
    pub fold: f32,
    /// `INK_*`
    pub flags: u32,
}
pub const INK_SILHOUETTE: u32 = 1;
pub const INK_DEPTH: u32 = 2;
pub const INK_CREASE: u32 = 4;
pub const INK_MATERIAL: u32 = 8;

/// The outline of a shape in front of something well behind it.
pub const OUTER: u8 = 7;
/// Full strength of all other lines; below that they are uncertain.
pub const INNER: u8 = 6;
/// Cracks are followed as soon as they reach this fraction of `Rules::step`, so that a line whose strength
/// goes up and down does not fall apart. What is drawn depends on the average strength along the line.
pub const FAINT: f32 = 0.3;
/// a gap this many steps deep makes an outline
const DEEP: f32 = 12.0;

#[inline(always)]
fn angle(c: f32) -> f32 {
    acos(clamp(c, -1.0, 1.0))
}

/// Strength of the line between `a` and `b`: 0 = none, up to [`INNER`], or [`OUTER`]. `before` and
/// `after` are the samples beyond them on both sides (`None` at the border of the picture).
#[inline(always)]
pub fn line_between(r: &Rules, before: Option<Sample>, a: &Sample, b: &Sample, after: Option<Sample>) -> u8 {
    let has = |f: u32| r.flags & f != 0;
    let size = r.step.x + r.step.y * min(a.depth, b.depth);
    if a.object != b.object {
        if !has(INK_SILHOUETTE) {
            return 0;
        }
        // two things of one material in one plane read as one thing (and where they overlap, which of them
        // is met changes from sample to sample)
        if a.object != 0 && b.object != 0 && a.part >> 16 == b.part >> 16 && abs(a.depth - b.depth) < size && a.normal.dot(b.normal) > 0.999 {
            return 0;
        }
        return if a.object == 0 || b.object == 0 || abs(a.depth - b.depth) > size * DEEP { OUTER } else { INNER };
    }
    if a.object == 0 {
        return 0;
    }
    if has(INK_MATERIAL) && a.part >> 16 != b.part >> 16 {
        return INNER;
    }
    let before = before.filter(|s| s.object == a.object);
    let after = after.filter(|s| s.object == a.object);
    let step = b.depth - a.depth;
    let mut strength = 0.0;
    // A steep or curved surface changes its slope steadily, so the step lies between the steps on both
    // sides. A gap sticks out. Next to the end of the surface there is nothing to compare with, but
    // there is another line anyway.
    if has(INK_DEPTH) && abs(step) > size * 0.1 {
        if let (Some(o), Some(q)) = (before, after) {
            let (s, t) = (a.depth - o.depth, q.depth - b.depth);
            let gap = max(step - max(s, t), min(s, t) - step) / size;
            if gap > DEEP {
                return OUTER;
            }
            // another piece of the mesh, a lock of hair for example: a small gap is enough
            let (from, to) = if a.part != b.part { (0.1, 0.5) } else { (FAINT, 1.6) };
            strength = saturate((gap - from) / (to - from));
        }
    }
    if has(INK_CREASE) && strength < 1.0 {
        let near = a.normal.dot(b.normal);
        // a small bevel spreads the fold over a few samples
        let (o, q) = (before.map_or(a.normal, |s| s.normal), after.map_or(b.normal, |s| s.normal));
        let wide = o.dot(q);
        if min(wide, near) < r.fold_cos {
            let (wide, near) = (angle(wide), angle(near));
            let side = max(angle(o.dot(a.normal)), angle(b.normal.dot(q)));
            let total = if near > wide * 0.45 && near >= side { max(wide, near) } else { near };
            strength = max(strength, saturate((total / r.fold - 0.7) / 0.5));
        }
    }
    // not a number: no line
    if strength > 0.0 { min(strength * INNER as f32 + 0.999, INNER as f32) as u8 } else { 0 }
}
