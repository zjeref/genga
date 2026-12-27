//! Cutting parts out of a model that turn or slide on their own: they become mesh objects below the body, with
//! their origin on the hinge or axle.

use super::*;
use genga_geo::boolean::boolean;
use genga_vision::views::{Body, Eye, View, draw};
use rayon::prelude::*;

/// A part to take out.
pub(super) struct Piece {
    pub name: String,
    /// closed, world space: what is inside goes with the part
    pub cutter: Mesh,
    /// what is taken from the body: the cutter, or more, so that nothing rubs
    pub gap: Option<Mesh>,
    /// taken out of the part itself, so that a lid is hollow
    pub core: Option<Mesh>,
    /// new shape that goes with it: the box behind the front of a drawer
    pub extra: Option<Mesh>,
    pub pivot: Vec3,
    /// turn it around the pivot, so that a wheel that was steered looks straight ahead
    pub turn: Quat,
    pub props: Vec<(&'static str, Value)>,
    /// how much of the surface it may take with it, 0..1: more than that is no door but a wall
    pub most: f32,
}

/// The model from one side in parallel projection.
pub(super) struct Side {
    pub view: View,
    light: Vec<f32>,
    pub w: usize,
    pub h: usize,
    /// metres per pixel
    pub px: f32,
}
impl Side {
    /// `from`: where the viewer stands.
    pub fn new(b: &Body, from: Vec3) -> Side {
        const LONG: f32 = 560.0;
        let size = b.bounds.size();
        let px = b.bounds.radius() * 2.0 / LONG;
        let n = (LONG + 16.0) as u32;
        let eye = Eye { view: Affine3A::from_rotation_translation(look_rotation(-from), b.bounds.center() + from * size.length()).inverse(), focal: 1.0 / px, flat: true, size: glam::uvec2(n, n) };
        let view = draw(b, &eye, [128; 3]);
        let light = view.picture.pixels().map(|p| (p.0[0] as f32 * 0.3 + p.0[1] as f32 * 0.59 + p.0[2] as f32 * 0.11) / 255.0).collect();
        Side { view, light, w: n as usize, h: n as usize, px }
    }
    pub fn depth(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 { f32::INFINITY } else { self.view.depth[y as usize * self.w + x as usize] }
    }
    fn light(&self, x: i32, y: i32) -> f32 {
        self.light[y.clamp(0, self.h as i32 - 1) as usize * self.w + x.clamp(0, self.w as i32 - 1) as usize]
    }
    pub fn color(&self, x: i32, y: i32) -> Vec3 {
        Vec3::from(self.view.picture.get_pixel(x.clamp(0, self.w as i32 - 1) as u32, y.clamp(0, self.h as i32 - 1) as u32).0.map(|c| c as f32 / 255.0))
    }
    /// The pixel of a place, and back again.
    pub fn at(&self, p: Vec3) -> Vec2 {
        self.view.eye.see(p).truncate()
    }
    pub fn place(&self, x: f32, y: f32, depth: f32) -> Vec3 {
        let (o, d) = self.view.eye.ray(vec2(x, y));
        o + d * depth
    }
    /// For every row (`across`) or column of a part of the picture the share of it that is a thin dark line, a
    /// groove or a step: where a lid or door ends.
    pub fn lines(&self, x: std::ops::Range<i32>, y: std::ops::Range<i32>, across: bool) -> Vec<f32> {
        let (rows, along) = if across { (y, x) } else { (x, y) };
        let far = 5;
        let deep = self.px * 2.0;
        rows.map(|r| {
            let (mut hit, mut all) = (0.0, 0.0);
            for a in along.clone() {
                let at = |d: i32| if across { (a, r + d) } else { (r + d, a) };
                let dep = |d: i32| { let (x, y) = at(d); self.depth(x, y) };
                let (up, mid, down) = (dep(-far), dep(0), dep(far));
                if !(up.is_finite() && down.is_finite()) {
                    continue;
                }
                all += 1.0;
                let lum = |d: i32| { let (x, y) = at(d); self.light(x, y) };
                let band = |s: i32| (far..far + 3).map(|k| lum(k * s)).sum::<f32>() / 3.0;
                let line = (-1..=1).map(lum).fold(f32::MAX, f32::min);
                let dark = line < 0.72 * band(1).min(band(-1));
                let groove = !mid.is_finite() || mid > up.max(down) + deep;
                let step = (dep(-2) - dep(2)).abs() > 2.0 * deep;
                hit += if dark || groove { 1.0 } else if step { 0.8 } else { 0.0 };
            }
            // a line that is only on a small part of the model says nothing
            if all > 0.3 * along.len() as f32 { hit / all } else { 0.0 }
        }).collect()
    }
    /// Things that stick out of a wall: rectangles in pixels (x0, y0, x1, y1) and the depth of the wall behind.
    pub fn knobs(&self, out: f32) -> Vec<([i32; 4], f32)> {
        let (w, h) = (self.w as i32, self.h as i32);
        // the wall is what most of the surroundings are
        const R: i32 = 60;
        let wall: Vec<f32> = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            if !self.depth(x, y).is_finite() { return f32::INFINITY; }
            let mut l: Vec<f32> = (-3..=3).flat_map(|a| (-3..=3).map(move |b| (a, b))).map(|(a, b)| self.depth(x + a * R / 3, y + b * R / 3)).filter(|d| d.is_finite()).collect();
            l.sort_by(f32::total_cmp);
            l.get(l.len() * 6 / 10).copied().unwrap_or(f32::INFINITY)
        }).collect();
        let on: Vec<bool> = (0..(w * h) as usize).map(|i| self.view.depth[i] + out < wall[i]).collect();
        let mut seen = vec![false; on.len()];
        let mut list = vec![];
        for s in 0..on.len() {
            if !on[s] || seen[s] { continue; }
            let (mut todo, mut r, mut n) = (vec![s as i32], [w, h, 0, 0], 0);
            let mut behind = vec![];
            seen[s] = true;
            while let Some(i) = todo.pop() {
                let (x, y) = (i % w, i / w);
                r = [r[0].min(x), r[1].min(y), r[2].max(x + 1), r[3].max(y + 1)];
                n += 1;
                behind.push(wall[i as usize]);
                for (a, b) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (p, q) = (x + a, y + b);
                    let j = q * w + p;
                    if p >= 0 && q >= 0 && p < w && q < h && on[j as usize] && !seen[j as usize] {
                        seen[j as usize] = true;
                        todo.push(j);
                    }
                }
            }
            if n > 40 {
                behind.sort_by(f32::total_cmp);
                list.push((r, behind[behind.len() / 2]));
            }
        }
        list
    }
}
/// The highest value between two places and where it is.
pub(super) fn top(v: &[f32], r: std::ops::Range<usize>) -> (usize, f32) {
    let r = r.start.min(v.len())..r.end.min(v.len());
    r.map(|i| (i, v[i])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
}

/// What new inner faces look like: a place on the texture of the model.
#[derive(Clone)]
pub(super) struct Cover {
    materials: Vec<Option<String>>,
    slot: u32,
    uv: Option<(String, Vec2)>,
}
impl Cover {
    /// The colour of the face that `rate` likes best (smallest).
    pub fn of(s: &Session, job: &Job, w: &Whole, rate: impl Fn(usize) -> f32) -> Cover {
        let f = (0..w.mesh.face_count()).min_by(|a, b| rate(*a).total_cmp(&rate(*b))).unwrap_or(0);
        let k = w.start.partition_point(|s| s[1] <= f) - 1;
        let m = s.doc.mesh_of(&job.objects[k]).unwrap();
        let f = f - w.start[k][1];
        let uv = m.uv_maps.get(m.active_uv).map(|u| { let r = m.face_range(f); (u.name.clone(), r.clone().map(|c| u.data[c]).sum::<Vec2>() / r.len() as f32) });
        Cover { materials: slots(s, &job.objects[k]), slot: m.material_of(f), uv }
    }
    fn dress(&self, mut m: Mesh) -> Mesh {
        m.materials = self.materials.clone();
        m.face_material = vec![self.slot; m.face_count()].into();
        if let Some((name, at)) = &self.uv {
            // tiny, but not a point: a point has no direction for a normal map
            let data = (0..m.corner_count()).map(|c| { let p = m.positions[m.corner_verts[c] as usize]; *at + (p.truncate() + vec2(p.z, p.z * 0.7)) * 1e-4 }).collect::<Vec<_>>();
            m.uv_maps = vec![UvMap { name: name.clone(), data: data.into() }];
        }
        m
    }
}
/// The materials of an object as its mesh would list them.
fn slots(s: &Session, n: &str) -> Vec<Option<String>> {
    let (o, m) = (s.doc.object(n).unwrap(), s.doc.mesh_of(n).unwrap());
    (0..o.materials.len().max(m.materials.len())).map(|i| o.materials.get(i).cloned().flatten().or(m.materials.get(i).cloned().flatten())).collect()
}

/// A block.
pub(super) fn block(a: Vec3, b: Vec3, look: &Cover) -> Mesh {
    let (a, b) = (a.min(b), a.max(b));
    prism(&[vec2(a.x, a.y), vec2(b.x, a.y), vec2(b.x, b.y), vec2(a.x, b.y)], &|_| a.z, &|_| b.z, look)
}
/// An upright column over a convex outline (counter-clockwise from above). Bottom and top may be curved.
pub(super) fn prism(outline: &[Vec2], low: &dyn Fn(Vec2) -> f32, high: &dyn Fn(Vec2) -> f32, look: &Cover) -> Mesh {
    let n = outline.len() as u32;
    let c = outline.iter().sum::<Vec2>() / n as f32;
    let curved = |f: &dyn Fn(Vec2) -> f32| outline.iter().any(|p| (f(*p) - f(c)).abs() > 1e-5) || (f(c.lerp(outline[0], 0.5)) - f(c)).abs() > 1e-5;
    let rings: &[f32] = &[1.0, 0.92, 0.8, 0.6, 0.35];
    let (mut at, mut faces): (Vec<Vec3>, Vec<Vec<u32>>) = (vec![], vec![]);
    let mut first = [0u32; 2];
    for (k, f) in [low, high].into_iter().enumerate() {
        first[k] = at.len() as u32;
        let rings = if curved(f) { rings } else { &rings[..1] };
        for r in rings {
            at.extend(outline.iter().map(|p| { let q = c.lerp(*p, *r); q.extend(f(q)) }));
        }
        let side = |a: u32, b: u32, c: u32, d: u32| if k == 1 { vec![a, b, c, d] } else { vec![d, c, b, a] };
        for r in 1..rings.len() as u32 {
            let (o, i) = (first[k] + (r - 1) * n, first[k] + r * n);
            faces.extend((0..n).map(|j| side(o + j, o + (j + 1) % n, i + (j + 1) % n, i + j)));
        }
        let last = first[k] + (rings.len() as u32 - 1) * n;
        let mut cap: Vec<u32> = (last..last + n).collect();
        if k == 0 { cap.reverse(); }
        faces.push(cap);
    }
    faces.extend((0..n).map(|j| vec![first[0] + j, first[0] + (j + 1) % n, first[1] + (j + 1) % n, first[1] + j]));
    look.dress(Mesh::from_polygons(at, &faces, &[]).unwrap())
}
/// A round drum around an axis, from `from` to `to`.
pub(super) fn drum(from: Vec3, to: Vec3, radius: f32, look: &Cover) -> Mesh {
    const N: usize = 48;
    let turn = Quat::from_rotation_arc(Vec3::Z, (to - from).normalize_or(Vec3::Z));
    let ring: Vec<Vec2> = (0..N).map(|i| Vec2::from_angle(i as f32 / N as f32 * std::f32::consts::TAU) * radius).collect();
    let l = from.distance(to);
    let m = prism(&ring, &|_| 0.0, &|_| l, look);
    genga_geo::transformed(&m, &Affine3A::from_rotation_translation(turn, from))
}
/// Both together.
pub(super) fn both(a: &Mesh, b: &Mesh) -> Result<Mesh> {
    boolean(a, &[(b, Affine3A::IDENTITY)], BooleanOp::Union)
}

/// The convex outline around points, counter-clockwise.
pub(super) fn outline(mut p: Vec<Vec2>) -> Vec<Vec2> {
    p.sort_by(|a, b| (a.x, a.y).partial_cmp(&(b.x, b.y)).unwrap());
    p.dedup();
    let half = |p: &mut dyn Iterator<Item = Vec2>| {
        let mut h: Vec<Vec2> = vec![];
        for q in p {
            while h.len() > 1 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(q - h[h.len() - 1]) <= 0.0 { h.pop(); }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut h = half(&mut p.iter().copied());
    h.extend(half(&mut p.iter().rev().copied()));
    h
}
/// The part of a convex outline that is at least `by` inside of another one.
pub(super) fn inside(of: &[Vec2], limit: &[Vec2], by: f32) -> Vec<Vec2> {
    let mut out = of.to_vec();
    for (i, a) in limit.iter().enumerate() {
        let d = (limit[(i + 1) % limit.len()] - *a).normalize_or_zero();
        let n = vec2(-d.y, d.x);
        let far = |p: Vec2| (p - *a).dot(n) - by;
        let old = std::mem::take(&mut out);
        for (j, p) in old.iter().enumerate() {
            let q = old[(j + 1) % old.len()];
            let (u, v) = (far(*p), far(q));
            if u >= 0.0 { out.push(*p); }
            if (u >= 0.0) != (v >= 0.0) { out.push(p.lerp(q, u / (u - v))); }
        }
    }
    // short sides of a rounded corner would make slivers
    let size = out.iter().fold(Vec2::ZERO, |a, p| a.max(p.abs())).max_element();
    let mut clean: Vec<Vec2> = vec![];
    for p in out {
        if clean.last().is_none_or(|q| q.distance(p) > size * 1e-3) && clean.first().is_none_or(|q| q.distance(p) > size * 1e-3) { clean.push(p); }
    }
    clean
}
/// Where the surface crosses the height `z`.
pub(super) fn slice(m: &Mesh, z: f32) -> Vec<Vec2> {
    m.edges.iter().filter_map(|e| {
        let (a, b) = (m.positions[e[0] as usize], m.positions[e[1] as usize]);
        ((a.z < z) != (b.z < z)).then(|| a.lerp(b, (z - a.z) / (b.z - a.z)).truncate())
    }).collect()
}

/// What became of the surface that was to be seen on a model: the share of it that is gone, and the share that each
/// object of `new` holds. Both 0..1.
pub(super) fn compare(old: &Whole, new: &Whole) -> (f32, Vec<f32>) {
    let size = old.bounds().size().max_element();
    let m = &old.mesh;
    let tris: Vec<[Vec3; 3]> = m.triangulate().0.iter().map(|t| t.map(|c| m.positions[m.corner_verts[c as usize] as usize])).collect();
    let area = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5;
    let all = tris.iter().map(area).sum::<f32>().max(1e-20);
    let none = || (0.0f32, 0.0f32, vec![0.0f32; new.start.len()]);
    let (seen, gone, held) = tris.par_iter().fold(none, |mut sum, t| {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        let side = n.any_orthonormal_vector();
        let count = (area(t) / all * 20000.0).ceil().max(1.0);
        let part = area(t) / count;
        for j in 0..count as usize {
            // spread evenly over the triangle
            let (mut u, mut v) = ((0.5 + j as f32 * 0.754_877_7).fract(), (0.5 + j as f32 * 0.569_840_3).fract());
            if u + v > 1.0 { (u, v) = (1.0 - u, 1.0 - v); }
            let p = t[0] + (t[1] - t[0]) * u + (t[2] - t[0]) * v;
            // walls inside of a model may go: nobody sees them
            let open = [1.0f32, -1.0].iter().any(|k| {
                let n = n * *k;
                let from = p + n * 1e-4 * size;
                old.bvh.ray(from, n, 3.0 * size).is_none() || (0..8).any(|i| old.bvh.ray(from, (n + Quat::from_axis_angle(n, i as f32 * std::f32::consts::FRAC_PI_4) * side).normalize_or(n), 3.0 * size).is_none())
            });
            if !open { continue; }
            sum.0 += part;
            match new.bvh.nearest(p, 0.01 * size) {
                Some(h) => sum.2[new.start.partition_point(|s| s[1] <= h.face as usize) - 1] += part,
                None => sum.1 += part,
            }
        }
        sum
    }).reduce(none, |mut a, b| { a.0 += b.0; a.1 += b.1; a.2.iter_mut().zip(b.2).for_each(|(a, b)| *a += b); a });
    let seen = seen.max(1e-20);
    (gone / seen, held.into_iter().map(|h| h / seen).collect())
}
/// Nothing can be cut out cleanly: the model stays as it came, a fixed object, and the answer says so.
pub(super) fn refuse(s: &mut Session, job: &Job, kind: Kind, why: &str) -> Result<Vec<String>> {
    let (what, how) = match kind {
        Kind::Vehicle => ("wheels were", "Mark each wheel as a vertex group \"stiff.wheel_FL\", \"stiff.wheel_BR\" and so on"),
        Kind::Machine => ("turning part was", "Give its middle in `points`: {\"rotor\": [x, y, z]}"),
        _ => ("door or lid was", "Mark it as the vertex group \"stiff.lid\" or \"stiff.door\""),
    };
    s.note(format!("no {what} found that can be cut out cleanly ({why}): the model is unchanged and stays a fixed object. {how}, or use `kind` \"object\""));
    s.doc.object_mut(&job.objects[0])?.props.insert(KIND.into(), json!("object"));
    Ok(vec![])
}

/// Cut the pieces out, hollow the body and put everything together. The new names in the same order; pieces that
/// turned out empty are left out. If the model would lose something of its surface, nothing is cut and the list is empty.
pub(super) fn cut(s: &mut Session, job: &Job, pieces: Vec<Piece>, hollow: Option<Mesh>, kind: Kind) -> Result<Vec<String>> {
    let (before, old) = (s.doc.clone(), Whole::of(s, &job.objects)?);
    let mut most = vec![];
    let body = job.objects.iter().max_by(|a, b| { let mut v = |n: &str| s.bounds(n).map_or(0.0, |b| b.size().element_product()); v(a).total_cmp(&v(b)) }).unwrap().clone();
    s.doc.object_mut(&body)?.props.insert(KIND.into(), json!(kind.name()));
    let mut names = vec![];
    for (i, p) in pieces.iter().enumerate() {
        s.progress(0.4 + 0.5 * i as f32 / pieces.len() as f32, "cutting out the moving parts")?;
        let mut mesh: Option<Mesh> = None;
        let mut whole = None;
        for n in &job.objects {
            let t = s.matrix_world(n)?;
            let mut m = genga_geo::transformed(s.doc.mesh_of(n)?, &t);
            m.materials = slots(s, n);
            let b = p.cutter.bounds();
            let inside = m.positions.iter().filter(|q| q.cmpge(b.min).all() && q.cmple(b.max).all()).count();
            if inside == 0 {
                continue;
            }
            if inside == m.vert_count() && *n != body {
                // it is an object of its own already
                whole = Some(n.clone());
                break;
            }
            let part = boolean(&m, &[(&p.cutter, Affine3A::IDENTITY)], BooleanOp::Intersect)?;
            if part.face_count() < 4 {
                continue;
            }
            let rest = boolean(&m, &[(p.gap.as_ref().unwrap_or(&p.cutter), Affine3A::IDENTITY)], BooleanOp::Difference)?;
            let rest = genga_geo::transformed(&rest, &t.inverse());
            put(s, n, rest)?;
            mesh = Some(match mesh { None => part, Some(a) => both(&a, &part)? });
        }
        let place = Affine3A::from_translation(p.pivot);
        let straight = Affine3A::from_quat(p.turn) * place.inverse();
        let name = match (whole, mesh) {
            (Some(n), _) => {
                let t = s.matrix_world(&n)?;
                let m = genga_geo::transformed(s.doc.mesh_of(&n)?, &(straight * t));
                put(s, &n, m)?;
                n
            }
            (None, Some(mut m)) => {
                if let Some(c) = &p.core {
                    m = boolean(&m, &[(c, Affine3A::IDENTITY)], BooleanOp::Difference)?;
                }
                if let Some(x) = &p.extra {
                    m = both(&m, x)?;
                }
                let m = genga_geo::transformed(&m, &straight);
                let n = unique_name(&p.name, |n| s.doc.objects.contains_key(n) || s.doc.meshes.contains_key(n));
                s.doc.meshes.insert(n.clone(), std::sync::Arc::new(m));
                s.doc.add_object(&n, Object::new(ObjectData::Mesh(n.clone())));
                n
            }
            _ => continue,
        };
        let o = s.doc.object_mut(&name)?;
        (o.parent, o.parent_bone, o.matrix_parent_inverse) = (Some(body.clone()), None, Mat4::IDENTITY);
        p.props.iter().for_each(|(k, v)| { o.props.insert(k.to_string(), v.clone()); });
        s.set_matrix_world(&name, place)?;
        names.push(name);
        most.push(p.most);
    }
    if let Some(h) = hollow {
        let t = s.matrix_world(&body)?;
        let mut m = genga_geo::transformed(s.doc.mesh_of(&body)?, &t);
        m.materials = slots(s, &body);
        let m = boolean(&m, &[(&h, Affine3A::IDENTITY)], BooleanOp::Difference)?;
        put(s, &body, genga_geo::transformed(&m, &t.inverse()))?;
    }
    let mut all = job.objects.clone();
    all.extend(names.iter().filter(|n| !job.objects.contains(n)).cloned());
    let (gone, held) = compare(&old, &Whole::of(s, &all)?);
    let big = names.iter().zip(&most).map(|(n, l)| (n, l, held[all.iter().position(|a| a == n).unwrap()])).find(|b| b.2 > *b.1);
    let why = if gone > 0.01 { format!("{:.0} % of its surface would be lost", gone * 100.0) } else if let Some((n, _, h)) = big { format!("\"{n}\" would take {:.0} % of the surface with it", h * 100.0) } else { return Ok(names) };
    s.doc = before;
    refuse(s, job, kind, &why)
}
fn put(s: &mut Session, n: &str, m: Mesh) -> Result<()> {
    *s.doc.mesh_of_mut(n)? = m;
    s.doc.object_mut(n)?.materials.clear();
    Ok(())
}

/// The answer, with a picture: closed and open, or the wheels marked.
pub(super) fn answer(s: &mut Session, job: &Job, names: &[String], open: f32) -> Result<Value> {
    if names.is_empty() {
        let e = s.eval();
        let b = Body::of(&s.doc, &e, Some(&job.objects));
        let picture = show(job, sketch::parts(&b, &b, &[]))?;
        return Ok(json!({ "armature": null, "parts": [], "kind": "object", "picture": picture, "next": "nothing was cut: read the warning" }));
    }
    let all: Vec<String> = job.objects.iter().chain(names).cloned().collect();
    let e = s.eval();
    let b = Body::of(&s.doc, &e, Some(&all));
    let mut lines = vec![];
    let mut list = vec![];
    for n in names {
        let at = Vec3::from(s.matrix_world(n)?.translation);
        let o = s.doc.object(n)?;
        let axis = o.props.get("axis").and_then(|a| serde_json::from_value::<[f32; 3]>(a.clone()).ok()).map_or(Vec3::Z, Vec3::from);
        lines.push((at, axis));
        let mut v = json!({ "name": n, "at": xyz(at) });
        for k in ["joint", "axis", "max", "radius", "steer"] {
            if let Some(x) = o.props.get(k) { v[k] = x.clone(); }
        }
        list.push(v);
    }
    // the same picture with everything moved a little, to see that the parts are free
    let mut moved = Body::of(&s.doc, &e, Some(&all));
    for (n, (at, axis)) in names.iter().zip(&lines) {
        let o = s.doc.object(n)?;
        let slide = o.props.get("joint").is_some_and(|j| j == "slide");
        let max = o.props.get("max").and_then(|m| m.as_f64()).unwrap_or(30.0) as f32;
        let q = Quat::from_axis_angle(*axis, (max * open).to_radians());
        // front wheels are shown in a curve
        let q = if o.props.get("steer") == Some(&json!(true)) { Quat::from_rotation_z(0.55) * q } else { q };
        for p in moved.parts.iter_mut().filter(|p| *p.object == **n) {
            p.at.iter_mut().for_each(|v| *v = if slide { *v + *axis * max * open } else { *at + q * (*v - *at) });
            if !slide { p.normal.iter_mut().for_each(|v| *v = q * *v); }
        }
    }
    let picture = show(job, sketch::parts(&b, &moved, &lines))?;
    Ok(json!({ "armature": null, "parts": names, "joints": list, "picture": picture, "next": "the parts are children of the model: turn or slide them around their own origin, asset.move animates them" }))
}

/// Parts from an earlier call: a second cut would only cut them again.
pub(super) fn fresh(s: &Session, job: &Job) -> Result<()> {
    let old: Vec<&String> = job.objects.iter().filter(|n| s.doc.object(n).is_ok_and(|o| o.props.contains_key("joint"))).collect();
    if old.is_empty() {
        return Ok(());
    }
    Err(Error::invalid(format!("this model has its moving parts already: {}. Undo the last asset.rig to cut it in another way", old.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "))))
}
/// The places in `points` by name; other names are an error.
pub(super) fn known(job: &Job, names: &[&str]) -> Result<BTreeMap<String, Vec3>> {
    job.points.iter().map(|(n, v)| match names.iter().find(|k| k.eq_ignore_ascii_case(n)) {
        Some(k) => Ok((k.to_string(), Vec3::from(*v))),
        None => Err(Error::not_found("place in `points`", n, names.iter().copied())),
    }).collect()
}
