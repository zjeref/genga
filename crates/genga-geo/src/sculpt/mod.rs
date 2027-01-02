//! Sculpting: brushes that push a surface around. A [`Sculptor`] holds one mesh ready for work: a tree
//! over its faces that follows the shape, normals and neighbours. Strokes are fed point by point and
//! only touch what lies under the brush, so half a million vertices keep up with the hand.

mod detail;
mod groups;
mod levels;
mod pattern;
mod surface;
mod tree;

pub use detail::*;
pub use groups::*;
pub use levels::*;
pub use pattern::*;
pub use surface::*;
pub use tree::Hit;

use crate::topo::Topo;
use genga_core::*;
use rayon::prelude::*;
use std::{ops::Range, sync::Arc};
use tree::Tree;

/// What a brush does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// raise along the direction of the surface under the brush
    #[default]
    Draw,
    /// build up in flat layers: fills hollows first
    Clay,
    /// clay with a square tip that follows the stroke
    ClayStrips,
    /// every point along its own normal
    Inflate,
    Smooth,
    /// towards the average plane
    Flatten,
    /// only lift what lies below the plane
    Fill,
    /// only take off what stands above the plane
    Scrape,
    /// pull together towards the stroke
    Pinch,
    /// a sharp line: pinch and draw
    Crease,
    /// carry what was under the brush at the start of the stroke
    Grab,
    /// pull material out along the stroke
    SnakeHook,
    /// raise by a fixed height, no matter how often the brush passes
    Layer,
    /// push along the surface in stroke direction
    Nudge,
    /// protect from other brushes
    Mask,
}
impl Kind {
    /// Names, and what the brush is good for.
    pub const NAMES: [(&'static str, Kind); 15] = [
        ("draw", Kind::Draw),
        ("clay", Kind::Clay),
        ("clay_strips", Kind::ClayStrips),
        ("inflate", Kind::Inflate),
        ("smooth", Kind::Smooth),
        ("flatten", Kind::Flatten),
        ("fill", Kind::Fill),
        ("scrape", Kind::Scrape),
        ("pinch", Kind::Pinch),
        ("crease", Kind::Crease),
        ("grab", Kind::Grab),
        ("snake_hook", Kind::SnakeHook),
        ("layer", Kind::Layer),
        ("nudge", Kind::Nudge),
        ("mask", Kind::Mask),
    ];
    pub fn parse(s: &str) -> Result<Kind> {
        let k = s.to_lowercase().replace([' ', '-'], "_");
        Self::NAMES.iter().find(|n| n.0 == k).map(|n| n.1).ok_or_else(|| Error::not_found("brush", s, Self::NAMES.iter().map(|n| n.0)))
    }
    /// A strength that suits most uses.
    pub fn strength(self) -> f32 {
        match self {
            Kind::Grab | Kind::SnakeHook | Kind::Mask | Kind::Layer => 1.0,
            _ => 0.5,
        }
    }
    /// Does the stroke's motion matter rather than its place? Those brushes hold on to what they took.
    pub fn drags(self) -> bool {
        matches!(self, Kind::Grab | Kind::SnakeHook | Kind::Nudge)
    }
    /// Can it press a pattern into the surface?
    pub fn presses(self) -> bool {
        !self.drags() && self != Kind::Smooth
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub kind: Kind,
    pub radius: f32,
    /// 0 to 1 (more is allowed). One pass of `draw` at 1 raises by half the radius.
    pub strength: f32,
    pub falloff: Falloff,
    /// dig instead of raise, spread instead of pinch, erase the mask...
    pub invert: bool,
    /// mirror every stroke across x, y, z = 0
    pub symmetry: [bool; 3],
    /// smoothing mixed into every dab, 0 to 1
    pub autosmooth: f32,
    /// leave surfaces alone that look away from the brush (the back of a thin sheet)
    pub front_only: bool,
    /// distance between dabs, in radii
    pub spacing: f32,
    /// stay inside the face group where the stroke begins
    pub within: bool,
}
impl Default for Brush {
    fn default() -> Self {
        Brush { kind: Kind::Draw, radius: 0.5, strength: 0.5, falloff: Falloff::Smooth, invert: false, symmetry: [false; 3], autosmooth: 0.0, front_only: true, spacing: 0.2, within: false }
    }
}
/// What a stroke step changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changed {
    /// vertices that moved or whose mask changed
    pub verts: Vec<u32>,
    /// vertices whose normal is new: `verts` and their neighbours
    pub normals: Vec<u32>,
}
impl Changed {
    /// Smallest stretch of the vertex array that holds every change.
    pub fn range(&self) -> Range<usize> {
        let (lo, hi) = self.normals.iter().chain(&self.verts).fold((u32::MAX, 0), |r, v| (r.0.min(*v), r.1.max(v + 1)));
        if lo < hi { lo as usize..hi as usize } else { 0..0 }
    }
    fn add(&mut self, o: Changed) {
        self.verts.extend(o.verts);
        self.normals.extend(o.normals);
    }
    fn tidy(mut self) -> Changed {
        for l in [&mut self.verts, &mut self.normals] {
            l.sort_unstable();
            l.dedup();
        }
        self
    }
}
/// Name of the vertex attribute that keeps the mask; the same as in Blender.
pub const MASK: &str = ".sculpt_mask";

/// A mesh being sculpted.
pub struct Sculptor {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    /// 0 = free, 1 = protected
    mask: Vec<f32>,
    face_offsets: Buf<u32>,
    corner_verts: Buf<u32>,
    face_normals: Vec<Vec3>,
    vert_faces: Table,
    neighbours: Table,
    /// on an open border
    border: Vec<bool>,
    /// face group per face; empty when there are none
    groups: Vec<i32>,
    tree: Tree,
    /// what the brush presses in
    pressed: Option<Pressed>,
    stroke: Option<Stroke>,
    // workspace, one entry per vertex, all zero between dabs
    sum: Vec<Vec3>,
    weight: Vec<(f32, f32)>,
    mark: Vec<u32>,
    stamp: u32,
    face_mark: Vec<u32>,
}
/// Vertices or faces that are worth more than one thread. On a busy machine waking others takes longer
/// than a small dab.
const MANY: usize = 1 << 13;
fn map<T: Sync, R: Send>(items: &[T], many: usize, f: impl Fn(&T) -> R + Send + Sync) -> Vec<R> {
    if items.len() < many { items.iter().map(f).collect() } else { items.par_iter().with_min_len(many / 4).map(f).collect() }
}

/// Rows of numbers.
struct Table {
    offsets: Vec<u32>,
    items: Vec<u32>,
}
impl Table {
    fn build<'a>(rows: impl Iterator<Item = &'a [u32]>) -> Table {
        let (mut offsets, mut items) = (vec![0], vec![]);
        for r in rows {
            items.extend_from_slice(r);
            offsets.push(items.len() as u32);
        }
        Table { offsets, items }
    }
    fn row(&self, i: u32) -> &[u32] {
        &self.items[self.offsets[i as usize] as usize..self.offsets[i as usize + 1] as usize]
    }
}
/// A stroke under way.
struct Stroke {
    brush: Brush,
    /// the shape when it began
    before: Vec<Vec3>,
    before_normals: Vec<Vec3>,
    first: Vec3,
    last: Vec3,
    /// where the surface under the brush looks to
    normal: Vec3,
    /// way still to go before the next dab
    left: f32,
    /// grab: vertices and influence per mirror image
    held: Vec<Vec<(u32, f32)>>,
    /// layer: how much of the height each vertex has
    height: Vec<f32>,
    before_mask: Vec<f32>,
    /// length of the stroke up to the dab at work
    run: f32,
    /// per mirror image: the face group it stays in
    inside: Vec<Option<i32>>,
}

impl Sculptor {
    /// Get a mesh ready. `key`: work on that shape key instead of the basis.
    pub fn new(m: &Mesh, key: Option<usize>) -> Sculptor {
        let positions = crate::edit::shape(m, key);
        let t = Topo::new(m);
        let (vc, ve, ec) = (t.vert_corners(), t.vert_edges(), t.edge_corners());
        let vert_faces = {
            let rows: Vec<Vec<u32>> = (0..m.vert_count()).map(|v| vc[v].iter().map(|c| t.face_of(*c)).collect()).collect();
            Table::build(rows.iter().map(|r| &r[..]))
        };
        let border_edge = |e: u32| ec[e as usize].len() == 1;
        let border: Vec<bool> = (0..m.vert_count()).map(|v| ve[v].iter().any(|e| border_edge(*e))).collect();
        // the rim of an open surface only follows itself, so it does not creep inwards
        let rows: Vec<Vec<u32>> = (0..m.vert_count()).into_par_iter().map(|v| ve[v].iter().filter(|e| !border[v] || border_edge(**e)).map(|e| t.across(*e, v as u32)).collect()).collect();
        let n = m.vert_count();
        let mask = m.attributes.iter().find(|a| a.name == MASK && a.domain == Domain::Point).and_then(|a| match &a.data { AttributeData::Float(d) if d.len() == n => Some(d.to_vec()), _ => None }).unwrap_or_else(|| vec![0.0; n]);
        let tree = Tree::new(&positions, &m.face_offsets, &m.corner_verts);
        let mut s = Sculptor {
            normals: vec![Vec3::Z; n],
            mask,
            face_offsets: m.face_offsets.clone(),
            corner_verts: m.corner_verts.clone(),
            face_normals: vec![Vec3::ZERO; m.face_count()],
            vert_faces,
            neighbours: Table::build(rows.iter().map(|r| &r[..])),
            border,
            groups: face_groups(m),
            tree,
            pressed: None,
            stroke: None,
            sum: vec![Vec3::ZERO; n],
            weight: vec![(0.0, 0.0); n],
            mark: vec![0; n],
            stamp: 0,
            face_mark: vec![0; m.face_count()],
            positions,
        };
        s.face_normals = (0..m.face_count()).into_par_iter().map(|f| s.face_normal(f as u32)).collect();
        s.normals = (0..n as u32).into_par_iter().map(|v| s.vert_normal(v)).collect();
        s
    }
    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }
    pub fn normals(&self) -> &[Vec3] {
        &self.normals
    }
    pub fn mask(&self) -> &[f32] {
        &self.mask
    }
    /// The pattern for the strokes that follow; `None` for a plain brush.
    pub fn press(&mut self, p: Option<Pressed>) {
        self.pressed = p;
    }
    /// Take over new face groups, which may have changed without the shape.
    pub fn regroup(&mut self, m: &Mesh) {
        self.groups = face_groups(m);
    }
    /// Put the shape and the mask into the mesh this was made from.
    pub fn write(&self, m: &mut Mesh, key: Option<usize>) {
        crate::edit::set_shape(m, key, self.positions.clone());
        write_mask(m, &self.mask);
    }
    /// First point of the surface along a ray, as it is now.
    pub fn pick(&self, origin: Vec3, dir: Vec3) -> Option<Hit> {
        self.tree.ray(origin, dir, &self.positions, &self.face_offsets, &self.corner_verts)
    }
    /// Closest point of the surface, as it is now.
    pub fn nearest(&self, p: Vec3) -> Option<Hit> {
        self.tree.nearest(p, &self.positions, &self.face_offsets, &self.corner_verts)
    }

    fn face(&self, f: u32) -> &[u32] {
        &self.corner_verts[self.face_offsets[f as usize] as usize..self.face_offsets[f as usize + 1] as usize]
    }
    fn face_normal(&self, f: u32) -> Vec3 {
        let v = self.face(f);
        let o = self.positions[v[0] as usize];
        v[1..].windows(2).map(|w| (self.positions[w[0] as usize] - o).cross(self.positions[w[1] as usize] - o)).sum()
    }
    fn vert_normal(&self, v: u32) -> Vec3 {
        self.vert_faces.row(v).iter().map(|f| self.face_normals[*f as usize]).sum::<Vec3>().normalize_or(Vec3::Z)
    }

    // ------------------------------------------------------------ strokes

    /// Start a stroke at a point on the surface.
    pub fn begin(&mut self, brush: Brush, at: Vec3, pressure: f32) -> Changed {
        let brush = Brush { radius: if brush.radius.is_finite() { brush.radius.max(1e-9) } else { 1e-9 }, spacing: brush.spacing.clamp(0.02, 2.0), ..brush };
        let brush = match brush.kind {
            // the outline of single dabs would show
            Kind::Layer => Brush { spacing: brush.spacing.min(0.06), ..brush },
            // loosens the tangles it makes
            Kind::Nudge => Brush { autosmooth: brush.autosmooth.max(0.4), ..brush },
            _ => brush,
        };
        let runs = self.pressed.as_ref().is_some_and(|p| p.lay == Lay::Along);
        // a print is done with one dab: the next one would find the surface changed and tilted
        let brush = if self.prints() { Brush { spacing: 1.0, ..brush } } else { brush };
        let inside = images(brush.symmetry).map(|i| if brush.within && at.is_finite() && !self.groups.is_empty() { self.nearest(at * i).map(|h| self.groups[h.face as usize]) } else { None }).collect();
        self.stroke = Some(Stroke {
            brush,
            before: self.positions.clone(),
            before_normals: self.normals.clone(),
            first: at,
            last: at,
            normal: Vec3::ZERO,
            // a seam starts where the hand starts, and needs to know first where it goes
            left: if runs { 0.0 } else { brush.radius * brush.spacing },
            held: vec![],
            height: if brush.kind == Kind::Layer { vec![0.0; self.positions.len()] } else { vec![] },
            before_mask: if brush.kind == Kind::Mask { self.mask.clone() } else { vec![] },
            run: 0.0,
            inside,
        });
        if brush.kind == Kind::Grab {
            let held = images(brush.symmetry).enumerate().map(|(k, i)| self.under(at * i, brush.radius).into_iter().filter(|x| self.inside(k, x.0)).map(|(v, d)| (v, brush.falloff.at(d))).collect()).collect();
            self.stroke.as_mut().unwrap().held = held;
        }
        if brush.kind.drags() || runs || !at.is_finite() { Changed::default() } else { self.dab(at, Vec3::ZERO, pressure).tidy() }
    }
    /// Go on to the next point. Dabs are set at even distances along the way.
    pub fn stroke_to(&mut self, at: Vec3, pressure: f32) -> Changed {
        let prints = self.prints();
        let Some(s) = &mut self.stroke else { return Changed::default() };
        if !at.is_finite() || prints && !s.brush.kind.drags() {
            return Changed::default();
        }
        if s.brush.kind == Kind::Grab {
            s.last = at;
            return self.drag(at, pressure);
        }
        let step = s.brush.radius * s.brush.spacing;
        let mut out = Changed::default();
        let (from, way) = (s.last, at - s.last);
        let len = way.length();
        if len <= 0.0 {
            return out;
        }
        let dir = way / len;
        let mut gone = s.left;
        // a jump across the scene must not hang the window
        let step = step.max(len / 4096.0);
        let run = s.run;
        while gone <= len {
            self.stroke.as_mut().unwrap().run = run + gone;
            out.add(self.dab(from + dir * gone, dir * step, pressure));
            gone += step;
        }
        let s = self.stroke.as_mut().unwrap();
        s.left = gone - len;
        s.run = run + len;
        s.last = at;
        out.tidy()
    }
    fn prints(&self) -> bool {
        self.pressed.as_ref().is_some_and(|p| p.lay == Lay::Stamp) && self.stroke.as_ref().is_none_or(|s| s.brush.kind != Kind::Smooth)
    }
    /// One more dab in place, for brushes that keep working while the button is held.
    pub fn hold(&mut self, pressure: f32) -> Changed {
        match &self.stroke {
            Some(s) if !s.brush.kind.drags() && !self.prints() => { let at = s.last; self.dab(at, Vec3::ZERO, pressure).tidy() }
            _ => Changed::default(),
        }
    }
    /// Finish. Returns whether a stroke was under way.
    pub fn end(&mut self) -> bool {
        self.stroke.take().is_some()
    }
    /// Take the current stroke back.
    pub fn cancel(&mut self) -> Changed {
        let Some(s) = self.stroke.take() else { return Changed::default() };
        let moved: Vec<(u32, Vec3)> = s.before.iter().zip(0..).filter(|(p, v)| **p != self.positions[*v as usize]).map(|(p, v)| (v, *p)).collect();
        let mut out = self.place(moved);
        if !s.before_mask.is_empty() {
            out.verts.extend((0..self.mask.len() as u32).filter(|v| self.mask[*v as usize] != s.before_mask[*v as usize]));
            self.mask = s.before_mask;
        }
        out.tidy()
    }
    /// A whole stroke at once, for scripts. Points are taken as they are; a single point gets the
    /// effect of one full pass.
    pub fn stroke(&mut self, brush: Brush, points: &[(Vec3, f32)]) -> Changed {
        let Some((first, rest)) = points.split_first() else { return Changed::default() };
        let mut out = self.begin(brush, first.0, first.1);
        if rest.is_empty() {
            for _ in 1..(1.0 / brush.spacing.clamp(0.02, 2.0)).round() as u32 {
                out.add(self.hold(first.1));
            }
        }
        for p in rest {
            out.add(self.stroke_to(p.0, p.1));
        }
        self.end();
        out.tidy()
    }

    /// May the stroke change this vertex? The rim of a face group stays where it is, so it stays sharp.
    fn inside(&self, image: usize, v: u32) -> bool {
        match self.stroke.as_ref().and_then(|s| s.inside.get(image).copied().flatten()) {
            Some(g) => self.vert_faces.row(v).iter().all(|f| self.groups[*f as usize] == g),
            None => true,
        }
    }
    /// Vertices within the radius and their distance as part of it.
    fn under(&self, at: Vec3, radius: f32) -> Vec<(u32, f32)> {
        let leaves = self.tree.within(at, radius);
        let one = |l: &u32| self.tree.owned(*l).iter().filter_map(|v| { let d = self.positions[*v as usize].distance_squared(at); (d < radius * radius).then(|| (*v, d.sqrt() / radius)) }).collect::<Vec<_>>();
        if leaves.len() > 256 { leaves.par_iter().flat_map_iter(one).collect() } else { leaves.iter().flat_map(one).collect() }
    }
    /// Average normal and middle of the surface under the brush.
    fn area(&self, under: &[(u32, f32)], at: Vec3, was: Vec3) -> (Vec3, Vec3) {
        // the side the brush touches decides, not the far side of a thin part
        let first = |any: bool| under.iter().filter(|x| any || self.normals[x.0 as usize].dot(was) > 0.0).min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let lead = first(false).or_else(|| first(true)).map_or(Vec3::Z, |x| self.normals[x.0 as usize]);
        let (mut n, mut c, mut w) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        for (v, d) in under {
            let k = Falloff::Smooth.at(d / 0.75);
            let m = self.normals[*v as usize];
            if k > 0.0 && m.dot(lead) > 0.0 {
                n += m * k;
                c += (self.positions[*v as usize] - at) * k;
                w += k;
            }
        }
        (n.normalize_or(lead), at + if w > 0.0 { c / w } else { Vec3::ZERO })
    }

    /// Set the brush down once. `way`: the motion since the last dab.
    fn dab(&mut self, at: Vec3, way: Vec3, pressure: f32) -> Changed {
        let Some(s) = &self.stroke else { return Changed::default() };
        let b = s.brush;
        let r = b.radius;
        // dabs overlap: a pass of them should give what `strength` says, however close they are
        let share = b.spacing.min(1.0);
        let k = b.strength * pressure.max(0.0);
        let sign = if b.invert { -1.0 } else { 1.0 };
        let mut touched: Vec<u32> = vec![];
        if b.kind == Kind::Smooth {
            return self.even_out(at, sign * k);
        }
        self.stamp += 1;
        let mut lead = Vec3::ZERO;
        let smooth_once = |k: f32| 1.0 - (1.0 - k.clamp(0.0, 1.0)).powf(share);
        for (nth, image) in images(b.symmetry).enumerate() {
            let way = way * image;
            // what is dragged lies where the hand comes from
            let at = at * image - if b.kind.drags() { way } else { Vec3::ZERO };
            // a square tip reaches into the corners of its box
            let strips = b.kind == Kind::ClayStrips;
            // the other groups do not count for the direction either
            let under = |at: Vec3| { let mut u = self.under(at, if strips { r * std::f32::consts::SQRT_2 } else { r }); if b.within { u.retain(|x| self.inside(nth, x.0)) } u };
            let first = under(at);
            if first.is_empty() {
                continue;
            }
            let was = self.stroke.as_ref().unwrap().normal;
            let (mut near_by, mut at) = (first, at);
            if !b.kind.drags() {
                // the surface has moved since the point was taken: follow it
                let (n, _) = self.area(&near_by, at, was * image);
                let near = [n, -n].into_iter().filter_map(|d| self.pick(at, d)).filter(|h| h.distance < r && h.normal.dot(n) > 0.0).min_by(|a, b| a.distance.total_cmp(&b.distance));
                if let Some(h) = near.filter(|h| h.distance > r * 0.01) {
                    at = h.position;
                    near_by = under(at);
                }
                if image == Vec3::ONE {
                    lead = n;
                }
            }
            let under = near_by;
            let near: Vec<(u32, f32)> = if strips { under.iter().map(|(v, d)| (*v, d * std::f32::consts::SQRT_2)).collect() } else { vec![] };
            let (n, c) = self.area(if strips { &near } else { &under }, at, was * image);
            let along = way.reject_from_normalized(n).normalize_or_zero();
            let side = n.cross(along);
            let stroke = self.stroke.as_ref().unwrap();
            // the print of a mirrored stroke is mirrored too
            let hand = image.element_product();
            let print = self.pressed.as_ref().filter(|_| b.kind != Kind::Smooth).map(|p| {
                let x = if along != Vec3::ZERO && p.lay != Lay::Stamp { along } else {
                    let up = (Vec3::Z * image).reject_from_normalized(n);
                    let up = if up.length() > 0.3 { up.normalize() } else { (Vec3::Y * image).reject_from_normalized(n).normalize_or(n.any_orthonormal_vector()) };
                    Quat::from_axis_angle(n, p.roll * hand) * (up.cross(n) * hand)
                };
                (p, x, n.cross(x) * hand)
            });
            let pressed = |i: usize, p: Vec3| match &print {
                None => 1.0,
                Some((t, x, y)) => {
                    let q = p - at;
                    match t.lay {
                        Lay::Surface => t.on_surface(stroke.before[i] * image, stroke.before_normals[i] * image),
                        Lay::Stamp => t.pattern.at(q.dot(*x) / r * 0.5 + 0.5, q.dot(*y) / r * 0.5 + 0.5),
                        Lay::Along => { let v = q.dot(*y) / r; if v.abs() < 1.0 { t.pattern.at((stroke.run + q.dot(*x)) / t.size, v * 0.5 + 0.5) } else { 0.0 } }
                    }
                }
            };
            let one = |(v, d): &(u32, f32)| -> Option<(u32, Vec3, f32)> {
                let i = *v as usize;
                let p = self.positions[i];
                let mut f = b.falloff.at(*d);
                if b.falloff == Falloff::Random {
                    f *= Rng::new(*v as u64).f32();
                }
                if b.front_only && b.kind != Kind::SnakeHook {
                    f *= smoothstep(-0.1, 0.25, self.normals[i].dot(n));
                }
                if strips {
                    let q = p - at;
                    let (x, y) = if along == Vec3::ZERO { (q.reject_from_normalized(n).length(), 0.0) } else { (q.dot(along).abs(), q.dot(side).abs()) };
                    f = smoothstep(1.0, 0.6, x.max(y) / r) * smoothstep(-0.1, 0.25, self.normals[i].dot(n)).max(if b.front_only { 0.0 } else { 1.0 });
                }
                let free = 1.0 - self.mask[i];
                if f <= 0.0 || free <= 0.0 && b.kind != Kind::Mask || !self.inside(nth, *v) {
                    return None;
                }
                let weight = f;
                let h = pressed(i, p);
                // only brushes that lift can go the other way where the pattern is hollow
                let f = f * if matches!(b.kind, Kind::Draw | Kind::Inflate | Kind::Layer) { h } else { h.max(0.0) };
                if f == 0.0 {
                    return None;
                }
                let plane = |lift: f32| (p - c).dot(n) - lift;
                let d = match b.kind {
                    Kind::Draw => n * (sign * k * f * share * r * 0.5),
                    Kind::Inflate => self.normals[i] * (sign * k * f * share * r * 0.5),
                    Kind::Clay | Kind::ClayStrips => {
                        let h = plane(sign * k * r * if strips { 0.16 } else { 0.2 });
                        if h * sign < 0.0 { n * (-h * f * (share * 1.5).min(1.0)) } else { Vec3::ZERO }
                    }
                    Kind::Flatten | Kind::Fill | Kind::Scrape => {
                        let h = plane(0.0);
                        // inverted: exaggerate what sticks out
                        let on = match b.kind { Kind::Fill => h < 0.0, Kind::Scrape => h > 0.0, _ => true };
                        if on { n * (-h * sign * smooth_once(k) * f) } else { Vec3::ZERO }
                    }
                    Kind::Pinch | Kind::Crease => {
                        let q = (at - p).reject_from_normalized(n);
                        // along the stroke nothing is pulled, only from its sides
                        let q = if along == Vec3::ZERO { q } else { q.reject_from_normalized(along) };
                        let pull = q * (f * smooth_once(k.min(2.0) * 0.5));
                        if b.kind == Kind::Pinch { pull * sign } else { pull - n * (sign * k * f * f * share * r * 0.35) }
                    }
                    Kind::SnakeHook => way * f * k.min(1.0),
                    Kind::Nudge => way.reject_from_normalized(n) * f * k.min(1.0) * 0.7,
                    // measured from the shape before the stroke; see `apply`
                    Kind::Layer => stroke.before_normals[i] * (sign * k * r * 0.25 * f),
                    Kind::Mask => vec3(sign * k * f * (share * 2.0).min(1.0), 0.0, 0.0),
                    Kind::Grab | Kind::Smooth => Vec3::ZERO,
                };
                Some((*v, d, weight))
            };
            let moves: Vec<_> = if under.len() > MANY { under.par_iter().filter_map(one).collect() } else { under.iter().filter_map(one).collect() };
            self.collect(moves, &mut touched);
        }
        self.stroke.as_mut().unwrap().normal = lead;
        self.apply(touched, b)
    }
    /// Smooth. Fine meshes take several rounds, or nothing would be seen.
    fn even_out(&mut self, at: Vec3, k: f32) -> Changed {
        let b = self.stroke.as_ref().unwrap().brush;
        let share = k.signum() * (1.0 - (1.0 - k.abs().min(1.0)).powf(b.spacing.min(1.0)));
        let lists: Vec<Vec<(u32, f32)>> = images(b.symmetry).map(|i| self.under(at * i, b.radius)).collect();
        let rounds = ((lists[0].len() as f32).sqrt() / 8.0).clamp(1.0, 12.0) as u32;
        let mut done = vec![];
        for _ in 0..rounds {
            self.stamp += 1;
            let mut touched = vec![];
            for (nth, list) in lists.iter().enumerate() {
                let moves = map(list, MANY, |(v, d)| { let f = if self.inside(nth, *v) { b.falloff.at(*d) * (1.0 - self.mask[*v as usize]) } else { 0.0 }; (*v, (self.average(*v) - self.positions[*v as usize]) * f * share, f) });
                self.collect(moves, &mut touched);
            }
            for v in &touched {
                let i = *v as usize;
                let (sum, (w, most)) = (std::mem::take(&mut self.sum[i]), std::mem::take(&mut self.weight[i]));
                if w > 0.0 {
                    self.positions[i] += sum * (most / w);
                }
            }
            done = touched;
        }
        self.place(done.into_iter().map(|v| (v, self.positions[v as usize])).collect())
    }
    /// Add up what the mirror images want.
    fn collect(&mut self, moves: Vec<(u32, Vec3, f32)>, touched: &mut Vec<u32>) {
        for (v, d, w) in moves {
            let i = v as usize;
            if self.mark[i] != self.stamp {
                self.mark[i] = self.stamp;
                touched.push(v);
            }
            self.sum[i] += d;
            self.weight[i] = (self.weight[i].0 + w, self.weight[i].1.max(w));
        }
    }
    fn apply(&mut self, touched: Vec<u32>, b: Brush) -> Changed {
        let mut moved = Vec::with_capacity(touched.len());
        let layer = b.kind == Kind::Layer;
        for v in &touched {
            let i = *v as usize;
            let (sum, (w, most)) = (std::mem::take(&mut self.sum[i]), std::mem::take(&mut self.weight[i]));
            // where images overlap the effect stays the same
            let d = sum * if w > 0.0 { most / w } else { 0.0 };
            if b.kind == Kind::Mask {
                self.mask[i] = (self.mask[i] + d.x).clamp(0.0, 1.0);
                continue;
            }
            let d = d * (1.0 - self.mask[i]);
            if layer {
                let s = self.stroke.as_mut().unwrap();
                let new = d.length();
                if new > s.height[i] {
                    s.height[i] = new;
                    moved.push((*v, s.before[i] + d));
                }
                continue;
            }
            if d != Vec3::ZERO && d.is_finite() {
                moved.push((*v, self.positions[i] + d));
            }
        }
        if b.kind == Kind::Mask {
            return Changed { verts: touched, normals: vec![] };
        }
        if b.autosmooth > 0.0 && b.kind != Kind::Smooth {
            let share = 1.0 - (1.0 - b.autosmooth.clamp(0.0, 1.0)).powf(b.spacing.min(1.0));
            let list: Vec<u32> = moved.iter().map(|m| m.0).collect();
            let mut out = self.place(moved);
            let even: Vec<(u32, Vec3)> = map(&list, MANY, |v| { let p = self.positions[*v as usize]; (*v, p + (self.average(*v) - p) * share * (1.0 - self.mask[*v as usize])) });
            out.add(self.place(even));
            return out;
        }
        self.place(moved)
    }
    /// Grab: everything held follows the hand.
    fn drag(&mut self, at: Vec3, pressure: f32) -> Changed {
        let s = self.stroke.as_mut().unwrap();
        let b = s.brush;
        let by = (at - s.first) * (b.strength * pressure.max(0.0)).min(1.0) * if b.invert { -1.0 } else { 1.0 };
        let held = std::mem::take(&mut s.held);
        let mut touched = vec![];
        self.stamp += 1;
        for (image, list) in images(b.symmetry).zip(&held) {
            self.collect(list.iter().map(|(v, w)| (*v, by * image * *w, *w)).collect(), &mut touched);
        }
        let mut moved = Vec::with_capacity(touched.len());
        for v in touched {
            let i = v as usize;
            let (sum, (w, most)) = (std::mem::take(&mut self.sum[i]), std::mem::take(&mut self.weight[i]));
            if w > 0.0 {
                moved.push((v, self.stroke.as_ref().unwrap().before[i] + sum * (most / w) * (1.0 - self.mask[i])));
            }
        }
        self.stroke.as_mut().unwrap().held = held;
        self.place(moved).tidy()
    }
    fn average(&self, v: u32) -> Vec3 {
        let r = self.neighbours.row(v);
        if r.is_empty() || self.border[v as usize] && r.len() != 2 {
            return self.positions[v as usize];
        }
        r.iter().map(|w| self.positions[*w as usize]).sum::<Vec3>() / r.len() as f32
    }
    /// Move vertices; normals and the tree follow.
    fn place(&mut self, moved: Vec<(u32, Vec3)>) -> Changed {
        if moved.is_empty() {
            return Changed::default();
        }
        for (v, p) in &moved {
            self.positions[*v as usize] = *p;
        }
        self.stamp += 1;
        let stamp = self.stamp;
        let mut faces = vec![];
        for (v, _) in &moved {
            for f in self.vert_faces.row(*v) {
                if self.face_mark[*f as usize] != stamp {
                    self.face_mark[*f as usize] = stamp;
                    faces.push(*f);
                }
            }
        }
        let new = map(&faces, MANY, |f| self.face_normal(*f));
        let mut around = vec![];
        for (f, n) in faces.iter().zip(new) {
            self.face_normals[*f as usize] = n;
            let r = self.face_offsets[*f as usize] as usize..self.face_offsets[*f as usize + 1] as usize;
            for v in &self.corner_verts[r] {
                if self.mark[*v as usize] != stamp {
                    self.mark[*v as usize] = stamp;
                    around.push(*v);
                }
            }
        }
        let new = map(&around, MANY, |v| self.vert_normal(*v));
        around.iter().zip(new).for_each(|(v, n)| self.normals[*v as usize] = n);
        self.tree.follow(&faces, &self.positions, &self.face_offsets, &self.corner_verts);
        Changed { verts: moved.into_iter().map(|m| m.0).collect(), normals: around }
    }

    // ------------------------------------------------------------ whole mesh

    /// Change the whole mask: `f` gets the vertex and its value.
    pub fn edit_mask(&mut self, f: impl Fn(u32, f32) -> f32 + Sync) {
        self.mask = self.mask.par_iter().enumerate().map(|(v, m)| f(v as u32, *m).clamp(0.0, 1.0)).collect();
    }
    /// Soften the edge of the mask.
    pub fn blur_mask(&mut self, times: u32) {
        for _ in 0..times {
            self.mask = (0..self.mask.len() as u32).into_par_iter().map(|v| { let r = self.neighbours.row(v); if r.is_empty() { self.mask[v as usize] } else { (self.mask[v as usize] + r.iter().map(|w| self.mask[*w as usize]).sum::<f32>()) / (r.len() + 1) as f32 } }).collect();
        }
    }
}
/// Signs of the mirror images, the original first.
fn images(symmetry: [bool; 3]) -> impl Iterator<Item = Vec3> {
    (0..8usize).filter(move |i| (0..3).all(|k| i >> k & 1 == 0 || symmetry[k])).map(|i| Vec3::from_array(std::array::from_fn(|k| if i >> k & 1 == 1 { -1.0 } else { 1.0 })))
}
/// Keep a mask in the mesh; an empty one is removed.
pub fn write_mask(m: &mut Mesh, mask: &[f32]) {
    m.attributes.retain(|a| a.name != MASK);
    if mask.iter().any(|x| *x != 0.0) {
        m.attributes.push(Attribute { name: MASK.into(), domain: Domain::Point, data: AttributeData::Float(mask.to_vec().into()) });
    }
}
#[cfg(test)]
mod tests;
