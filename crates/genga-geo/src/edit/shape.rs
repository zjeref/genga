//! Moving vertices: transform with falloff, smooth, bend, twist and friends. Positions in, positions
//! out; [`set_shape`] puts them into the mesh or into one shape key.

use super::*;

/// Falloffs by name; the names of the proportional editing tool.
pub const FALLOFFS: [(&str, Falloff); 8] = [
    ("smooth", Falloff::Smooth),
    ("sphere", Falloff::Sphere),
    ("root", Falloff::Root),
    ("inverse_square", Falloff::InverseSquare),
    ("sharp", Falloff::Sharp),
    ("linear", Falloff::Linear),
    ("constant", Falloff::Constant),
    ("random", Falloff::Random),
];
pub fn falloff(name: &str) -> Result<Falloff> {
    let k = name.to_lowercase().replace([' ', '-'], "_");
    FALLOFFS.iter().find(|n| n.0 == k).map(|n| n.1).ok_or_else(|| Error::invalid(format!("no falloff \"{name}\"; use {}", FALLOFFS.map(|n| n.0).join(", "))))
}
/// Vertices around the moved ones follow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proportional {
    pub radius: f32,
    pub falloff: Falloff,
    /// measure along the surface instead of through the air
    pub connected: bool,
}

/// Points for nearest-neighbour queries.
pub struct PointTree {
    /// splits in the middle of every range, axis by depth of the largest extent
    points: Vec<(Vec3, u32)>,
    axes: Vec<u8>,
}
impl PointTree {
    pub fn new(points: impl IntoIterator<Item = (Vec3, u32)>) -> PointTree {
        let mut points: Vec<(Vec3, u32)> = points.into_iter().collect();
        let mut axes = vec![0; points.len()];
        fn build(p: &mut [(Vec3, u32)], axes: &mut [u8]) {
            if p.len() < 2 {
                return;
            }
            let b = Aabb::from_points(p.iter().map(|p| &p.0));
            let s = b.size();
            let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
            let mid = p.len() / 2;
            p.select_nth_unstable_by(mid, |a, b| a.0[axis].total_cmp(&b.0[axis]));
            axes[mid] = axis as u8;
            let (l, r) = p.split_at_mut(mid);
            let (la, ra) = axes.split_at_mut(mid);
            if l.len() > 4096 {
                rayon::join(|| build(l, la), || build(&mut r[1..], &mut ra[1..]));
            } else {
                build(l, la);
                build(&mut r[1..], &mut ra[1..]);
            }
        }
        build(&mut points, &mut axes);
        PointTree { points, axes }
    }
    /// The nearest point closer than `max`: its number and distance.
    pub fn nearest(&self, p: Vec3, max: f32) -> Option<(u32, f32)> {
        let mut best = (NONE, if max.is_finite() { max * max } else { f32::INFINITY });
        let mut todo = vec![(0usize, self.points.len(), 0f32)];
        while let Some((a, b, d)) = todo.pop() {
            if a >= b || d > best.1 {
                continue;
            }
            let mid = a + (b - a) / 2;
            let (q, i) = self.points[mid];
            let d2 = q.distance_squared(p);
            if d2 < best.1 || d2 == best.1 && (best.0 == NONE || i < best.0) {
                best = (i, d2);
            }
            let x = p[self.axes[mid] as usize] - q[self.axes[mid] as usize];
            let (near, far) = if x < 0.0 { ((a, mid), (mid + 1, b)) } else { ((mid + 1, b), (a, mid)) };
            todo.push((far.0, far.1, x * x));
            todo.push((near.0, near.1, 0.0));
        }
        (best.0 != NONE).then(|| (best.0, best.1.sqrt()))
    }
}

/// Influence per vertex: 1 for flagged ones, fading around them.
pub fn influence(m: &Mesh, verts: &[bool], p: &Proportional) -> Vec<f32> {
    let distance: Vec<f32> = if p.connected {
        surface_distance(&Topo::new(m), &indices(verts), p.radius)
    } else {
        let tree = PointTree::new((0..m.vert_count()).filter(|v| verts[*v]).map(|v| (m.positions[v], v as u32)));
        m.positions.par_iter().enumerate().with_min_len(256).map(|(v, q)| if verts[v] { 0.0 } else { tree.nearest(*q, p.radius).map_or(f32::INFINITY, |n| n.1) }).collect()
    };
    distance.iter().enumerate().map(|(v, d)| if verts[v] { 1.0 } else if !d.is_finite() { 0.0 } else { p.falloff.at(d / p.radius.max(1e-20)) * if p.falloff == Falloff::Random { unit(v as u64) } else { 1.0 } }).collect()
}
/// Distance along the surface from the nearest of `from`, up to `max` (infinite beyond). Walks edges
/// and across faces, so the pattern stays round on grids.
pub fn surface_distance(t: &Topo, from: &[u32], max: f32) -> Vec<f32> {
    let m = t.m;
    let mut d = vec![f32::INFINITY; m.vert_count()];
    let mut heap = std::collections::BinaryHeap::new();
    for v in from {
        d[*v as usize] = 0.0;
        heap.push((Nearest(0.0), *v));
    }
    let at = |v: u32| m.positions[v as usize];
    // distance at c when known at a and b, for a front running through the triangle
    let through = |a: u32, b: u32, c: u32, da: f32, db: f32| -> f32 {
        let (e, p) = (at(b) - at(a), at(c) - at(a));
        let l = e.length();
        if l <= 0.0 {
            return f32::INFINITY;
        }
        let ux = p.dot(e) / l;
        let uy = (p.length_squared() - ux * ux).max(0.0).sqrt();
        // the source, unfolded into the plane on the other side of ab
        let sx = (da * da - db * db + l * l) / (2.0 * l);
        let h = da * da - sx * sx;
        if h < 0.0 {
            return f32::INFINITY;
        }
        let sy = -h.sqrt();
        // the straight way must pass between a and b
        let x = sx + (ux - sx) * (-sy / (uy - sy).max(1e-20));
        if x < -1e-6 * l || x > l * (1.0 + 1e-6) { f32::INFINITY } else { ((ux - sx).powi(2) + (uy - sy).powi(2)).sqrt() }
    };
    while let Some((Nearest(k), v)) = heap.pop() {
        if k > d[v as usize] {
            continue;
        }
        let mut offer = |d: &mut Vec<f32>, u: u32, x: f32| {
            if x < d[u as usize] * (1.0 - 1e-6) && x <= max {
                d[u as usize] = x;
                heap.push((Nearest(x), u));
            }
        };
        for e in &t.vert_edges()[v as usize] {
            let u = t.across(*e, v);
            let x = k + at(u).distance(at(v));
            offer(&mut d, u, x);
        }
        for c in &t.vert_corners()[v as usize] {
            let f = m.face_verts(t.face_of(*c) as usize);
            let n = f.len();
            let i = f.iter().position(|x| *x == v).unwrap();
            for b in [f[(i + 1) % n], f[(i + n - 1) % n]] {
                let db = d[b as usize];
                if db <= k + at(b).distance(at(v)) {
                    for c in f.iter().filter(|c| **c != v && **c != b) {
                        let x = through(v, b, *c, k, db);
                        offer(&mut d, *c, x);
                    }
                }
            }
        }
    }
    d
}
/// A repeatable number from 0 to 1.
pub(crate) fn unit(seed: u64) -> f32 {
    let x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Vertices of the shape that is being edited: the mesh itself or one of its shape keys.
pub fn shape(m: &Mesh, key: Option<usize>) -> Vec<Vec3> {
    match key.and_then(|k| m.shape_keys.get(k)) {
        Some(k) if k.positions.len() == m.vert_count() => k.positions.to_vec(),
        _ => m.positions.to_vec(),
    }
}
/// Put positions back where [`shape`] took them from. Changing the basis moves the whole mesh, other
/// keys follow.
pub fn set_shape(m: &mut Mesh, key: Option<usize>, p: Vec<Vec3>) {
    match key.filter(|k| *k > 0 && *k < m.shape_keys.len()) {
        Some(k) => {
            m.shape_keys[k].positions = p.into();
            m.primitive = None;
        }
        None => set_positions(m, p),
    }
}

/// Move, turn and size about a point: scale first, then rotate, then move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub pivot: Vec3,
    /// scale works along these axes
    pub axes: Quat,
}
impl Default for Move {
    fn default() -> Self {
        Move { translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE, pivot: Vec3::ZERO, axes: Quat::IDENTITY }
    }
}
impl Move {
    /// The point after `w` of the way (0 to 1).
    pub fn apply(&self, p: Vec3, w: f32) -> Vec3 {
        if w == 0.0 {
            return p;
        }
        let d = self.axes * ((self.axes.inverse() * (p - self.pivot)) * Vec3::ONE.lerp(self.scale, w));
        let r = if w == 1.0 { self.rotation } else { Quat::IDENTITY.slerp(self.rotation, w) };
        self.pivot + r * d + self.translation * w
    }
    pub fn is_identity(&self) -> bool {
        self.translation == Vec3::ZERO && self.scale == Vec3::ONE && self.rotation.angle_between(Quat::IDENTITY) == 0.0
    }
}
/// Groups of flagged vertices that hang together through edges with both ends flagged, for "each part
/// about its own middle". Returns the group per vertex and the groups' middles.
pub fn selected_islands(m: &Mesh, verts: &[bool]) -> (Vec<u32>, Vec<Vec3>) {
    let mut u = Union::new(m.vert_count());
    m.edges.iter().filter(|e| verts[e[0] as usize] && verts[e[1] as usize]).for_each(|e| { u.join(e[0], e[1]); });
    let (mut group, _) = u.groups();
    let mut number = vec![NONE; m.vert_count()];
    let mut boxes: Vec<Aabb> = vec![];
    for v in 0..m.vert_count() {
        if !verts[v] {
            group[v] = NONE;
            continue;
        }
        let g = group[v] as usize;
        if number[g] == NONE {
            number[g] = boxes.len() as u32;
            boxes.push(Aabb::EMPTY);
        }
        group[v] = number[g];
        boxes[group[v] as usize].add(m.positions[v]);
    }
    (group, boxes.iter().map(|b| b.center()).collect())
}

/// Pull vertices towards the average of their neighbours. `keep_volume` undoes the shrinking (the
/// shape gets smoother but not smaller); `pin_borders` leaves open borders where they are.
pub fn smooth_positions(m: &Mesh, p: &[Vec3], weight: &[f32], factor: f32, iterations: u32, keep_volume: bool, pin_borders: bool) -> Vec<Vec3> {
    let t = Topo::new(m);
    let border = {
        let mut b = vec![false; m.vert_count()];
        t.edge_corners().iter().enumerate().filter(|(_, c)| c.len() == 1).for_each(|(e, _)| m.edges[e].iter().for_each(|v| b[*v as usize] = true));
        b
    };
    let near = t.vert_edges();
    let mut p = p.to_vec();
    // the second step pushes back what the first one shrank
    let back = 1.0 / (0.1 - 1.0 / factor.clamp(0.01, 1.0));
    for _ in 0..iterations.min(10_000) {
        for f in if keep_volume { vec![factor.clamp(0.01, 1.0), back] } else { vec![factor] } {
            p = (0..p.len())
                .into_par_iter()
                .with_min_len(1024)
                .map(|v| {
                    let e = &near[v];
                    if weight[v] == 0.0 || e.is_empty() || pin_borders && border[v] {
                        return p[v];
                    }
                    let mean = e.iter().map(|e| p[t.across(*e, v as u32) as usize]).sum::<Vec3>() / e.len() as f32;
                    p[v] + (mean - p[v]) * f * weight[v]
                })
                .collect();
        }
    }
    p
}
/// Move points along their normals: outwards for a positive `distance`. Where whole faces have a weight
/// of 1, only those count for the normal. `even` goes further at corners, so that the faces, not the
/// points, move by that much.
pub fn shrink_fatten(m: &Mesh, p: &[Vec3], weight: &[f32], distance: f32, even: bool) -> Vec<Vec3> {
    let posed = Mesh { positions: if *p == *m.positions { m.positions.clone() } else { p.to_vec().into() }, ..m.clone() };
    let faces = 0..m.face_count() as u32;
    let all = extrude::normals_at(&posed, faces.clone(), even);
    let own = extrude::normals_at(&posed, faces.filter(|f| m.face_verts(*f as usize).iter().all(|v| weight[*v as usize] >= 1.0)), even);
    (0..p.len()).map(|v| p[v] + if own[v] != Vec3::ZERO { own[v] } else { all[v] } * (distance * weight[v])).collect()
}

/// Shapes a selection can be forced into; see [`deform`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deform2 {
    Twist,
    Bend,
    Taper,
    Stretch,
    Shear,
    ToSphere,
    PushPull,
    Inflate,
    Randomize,
    Noise,
}
#[derive(Clone, Copy, Debug)]
pub struct Bend {
    pub kind: Deform2,
    /// radians for twist, bend and shear; metres for push/pull, inflate, randomize and noise; else a factor
    pub amount: f32,
    /// the long direction
    pub axis: Vec3,
    /// where bend and shear lean to; across `axis`
    pub towards: Vec3,
    pub center: Option<Vec3>,
    pub seed: u64,
    /// size of the noise bumps
    pub size: f32,
}
/// Twist, bend, taper... the vertices, measured over the box around the weighted ones.
pub fn deform(m: &Mesh, p: &[Vec3], weight: &[f32], o: &Bend) -> Vec<Vec3> {
    let on: Vec<Vec3> = p.iter().zip(weight).filter(|(_, w)| **w > 0.0).map(|(p, _)| *p).collect();
    if on.is_empty() {
        return p.to_vec();
    }
    let a = o.axis.normalize_or(Vec3::Z);
    let u = (o.towards - a * o.towards.dot(a)).try_normalize().unwrap_or_else(|| if a.x.abs() < 0.9 { (Vec3::X - a * a.x).normalize() } else { (Vec3::NEG_Y - a * -a.y).normalize() });
    let v = a.cross(u);
    let to = |p: Vec3| vec3(p.dot(u), p.dot(v), p.dot(a));
    let from = |q: Vec3| u * q.x + v * q.y + a * q.z;
    let b = Aabb::from_points(&on.iter().map(|p| to(*p)).collect::<Vec<_>>());
    let c = o.center.map_or(b.center(), to);
    let length = (b.max.z - b.min.z).max(1e-9);
    let normals = if matches!(o.kind, Deform2::Inflate | Deform2::Noise) { Mesh { positions: p.to_vec().into(), ..m.clone() }.vert_normals() } else { vec![] };
    let mean = on.iter().map(|p| to(*p).distance(c)).sum::<f32>() / on.len() as f32;
    let k = o.amount;
    let one = |i: usize| -> Vec3 {
        let q = to(p[i]);
        // 0 at the start, 1 at the end
        let h = (q.z - b.min.z) / length;
        let d = q - c;
        let new = match o.kind {
            Deform2::Twist => { let (s, co) = (k * (h - 0.5)).sin_cos(); vec3(c.x + d.x * co - d.y * s, c.y + d.x * s + d.y * co, q.z) }
            Deform2::Bend => {
                if k.abs() < 1e-6 {
                    return p[i];
                }
                let r = length / k;
                let (s, co) = ((q.z - c.z) / r).sin_cos();
                vec3(c.x + r - (r - d.x) * co, q.y, c.z + (r - d.x) * s)
            }
            Deform2::Taper => { let s = 1.0 + k * h; vec3(c.x + d.x * s, c.y + d.y * s, q.z) }
            Deform2::Stretch => { let s = 1.0 + k; let w = 1.0 / s.abs().max(1e-3).sqrt(); vec3(c.x + d.x * w, c.y + d.y * w, c.z + d.z * s) }
            Deform2::Shear => vec3(q.x + k.clamp(-1.55, 1.55).tan() * (q.z - c.z), q.y, q.z),
            Deform2::ToSphere => c + d.lerp(d.normalize_or_zero() * mean, k),
            Deform2::PushPull => c + d + d.normalize_or_zero() * k,
            Deform2::Inflate => return p[i] + normals[i] * k,
            Deform2::Randomize => {
                let r = |n: u64| unit((i as u64).wrapping_mul(3).wrapping_add(n).wrapping_add(o.seed.wrapping_mul(0x1234_5678_9ABC_DEF1)));
                // even over a ball
                let (z, t) = (r(0) * 2.0 - 1.0, r(1) * std::f32::consts::TAU);
                let w = (1.0 - z * z).sqrt();
                return p[i] + vec3(w * t.cos(), w * t.sin(), z) * r(2).cbrt() * k;
            }
            Deform2::Noise => {
                let s = o.size.abs().max(1e-6);
                let q = p[i] / s;
                let n = (0..4).map(|o2| { let f = (1 << o2) as f32; gradient_noise(q * f, o.seed.wrapping_add(o2)) / f }).sum::<f32>();
                return p[i] + normals[i] * n * k;
            }
        };
        from(new)
    };
    (0..p.len()).into_par_iter().with_min_len(1024).map(|i| match weight[i] {
        0.0 => p[i],
        w => p[i].lerp(one(i), w),
    }).collect()
}
/// Smooth noise around 0, about -1 to 1, with bumps of size 1.
pub(crate) fn gradient_noise(p: Vec3, seed: u64) -> f32 {
    let i = p.floor();
    let f = p - i;
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let i = i.as_i64vec3();
    let corner = |x: i64, y: i64, z: i64| {
        let c = i + glam::I64Vec3::new(x, y, z);
        let h = (c.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (c.y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (c.z as u64).wrapping_mul(0x1656_67B1_9E37_79F9) ^ seed.wrapping_mul(0xD6E8_FEB8_6659_FD93);
        let g = vec3(unit(h), unit(h ^ 0x5555), unit(h ^ 0xAAAA_0000)) * 2.0 - 1.0;
        g.dot(f - vec3(x as f32, y as f32, z as f32))
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x = |y: i64, z: i64| lerp(corner(0, y, z), corner(1, y, z), w.x);
    lerp(lerp(x(0, 0), x(1, 0), w.y), lerp(x(0, 1), x(1, 1), w.y), w.z) * 1.5
}
