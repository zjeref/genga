//! One texture scale for many parts: every part laid flat at its true size, clean and packed.

use super::*;

/// How [`lay_true`] and [`pack_true`] work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Even {
    /// keep layouts that are clean already, only their scale changes
    pub keep: bool,
    /// cut islands longer than this, metres; default: what suits the surface
    pub longest: Option<f32>,
    /// edges bent by more than this are cut when a part is laid out anew (radians)
    pub angle: f32,
}
impl Default for Even {
    fn default() -> Self {
        Even { keep: true, longest: None, angle: 66f32.to_radians() }
    }
}
/// What is wrong with a layout: nothing when all three are small.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flaws {
    /// part of the covered area where faces lie on each other
    pub overlap: f64,
    /// 1 = none
    pub stretch: f64,
    pub mirrored: usize,
}
impl Flaws {
    pub fn clean(&self) -> bool {
        self.overlap < 0.004 && self.stretch < 1.12 && self.mirrored == 0
    }
}
pub fn flaws(t: &Topo, uv: &[Vec2], size: Vec3) -> Flaws {
    let all: Vec<u32> = (0..t.m.face_count() as u32).collect();
    let l = islands(t, uv, None, size);
    let surface: f64 = l.iter().map(|i| i.surface).sum();
    // what has no area in the layout is not a layout
    let lost: f64 = l.iter().filter(|i| i.area < 1e-14).map(|i| i.surface).sum();
    let stretch = if lost > surface * 1e-3 || l.is_empty() { f64::INFINITY } else { l.iter().map(|i| i.stretch * i.surface).sum::<f64>() / surface.max(1e-300) };
    Flaws { overlap: overlap(t.m, uv, &all).0, stretch, mirrored: l.iter().map(|i| i.flipped).sum() }
}

/// Lay a mesh flat in metres. Islands may lie on each other afterwards, [`pack_true`] puts them side by
/// side. Returns the layout, what is wrong with its islands, and whether it is a new one.
pub fn lay_true(t: &Topo, size: Vec3, o: &Even) -> (Vec<Vec2>, Flaws, bool) {
    let m = t.m;
    let old = active_uv(m);
    // the scale of the picture is the same in every island, and each is looked at by itself
    let judge = |uv: &mut Vec<Vec2>| {
        true_scale(t, uv, size);
        let longest = o.longest.unwrap_or_else(|| (islands(t, uv, None, size).iter().map(|i| i.surface).sum::<f64>().sqrt() * 1.3) as f32);
        crate::finish::split_long(t, uv, longest.max(1e-6));
        apart(t, uv);
        flaws(t, uv, size)
    };
    if o.keep && !m.uv_maps.is_empty() {
        let mut uv = old;
        let f = judge(&mut uv);
        if f.clean() {
            return (uv, f, false);
        }
    }
    let mut best: Option<(Vec<Vec2>, Flaws)> = None;
    for way in 0..3 {
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        if way < 2 {
            // sharp edges first; when that folds or stretches, more cuts
            let auto = AutoSeams { angle: if way == 0 { o.angle } else { o.angle * 0.5 }, ..Default::default() };
            let cuts = find_seams(t, None, &auto, size);
            flatten(t, &mut uv, &Charts::new(t, None, |e, _, _| cuts[e as usize]), Keep::Lengths, size);
        } else {
            project_smart(t, &mut uv, None, 50f32.to_radians(), size);
        }
        if uv.iter().any(|u| !u.is_finite()) {
            continue;
        }
        let f = judge(&mut uv);
        let worse = |a: &Flaws, b: &Flaws| a.overlap * 20.0 + a.stretch > b.overlap * 20.0 + b.stretch;
        if best.as_ref().is_none_or(|b| worse(&b.1, &f)) {
            best = Some((uv, f));
        }
        if f.clean() {
            break;
        }
    }
    let (uv, f) = best.unwrap_or_else(|| (vec![Vec2::ZERO; m.corner_count()], Flaws::default()));
    (uv, f, true)
}
/// Every island as large in the layout as on the mesh, mirrored ones turned over.
fn true_scale(t: &Topo, uv: &mut [Vec2], size: Vec3) {
    for i in islands(t, uv, None, size) {
        if i.area > 0.0 && i.surface > 0.0 {
            let k = (i.surface / i.area).sqrt() as f32;
            let flip = if i.flipped * 2 > i.faces.len() { -1.0 } else { 1.0 };
            transform(t.m, uv, &i.faces, Vec2::ZERO, 0.0, vec2(k * flip, k), (i.min + i.max) * 0.5);
        }
    }
}
/// Move the islands apart in rows, so that only faces of one and the same island can lie on each other.
fn apart(t: &Topo, uv: &mut [Vec2]) {
    let c = Charts::of_layout(t, uv, None);
    let boxes: Vec<(Vec2, Vec2)> = c.faces.iter().map(|f| bounds(t.m, uv, f)).collect();
    let wide = boxes.iter().map(|b| (b.1 - b.0).element_product().max(0.0)).sum::<f32>().sqrt().max(boxes.iter().map(|b| b.1.x - b.0.x).fold(0.0, f32::max)) * 1.1;
    let gap = wide * 1e-3;
    let (mut at, mut tall) = (Vec2::ZERO, 0f32);
    for (f, (lo, hi)) in c.faces.iter().zip(&boxes) {
        let s = *hi - *lo;
        if at.x > 0.0 && at.x + s.x > wide {
            at = vec2(0.0, at.y + tall + gap);
            tall = 0.0;
        }
        transform(t.m, uv, f, at - *lo, 0.0, Vec2::ONE, Vec2::ZERO);
        at.x += s.x + gap;
        tall = tall.max(s.y);
    }
}
/// Pack a layout in metres into the unit square as big as possible. Returns how many metres the square
/// is wide then.
pub fn pack_true(t: &Topo, uv: &mut [Vec2], margin: f32) -> f32 {
    let p = pack(t, uv, None, &Pack { margin, rotate: true, scale: true });
    1.0 / p.scale.max(1e-12)
}
