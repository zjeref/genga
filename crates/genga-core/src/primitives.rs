//! Geometry of the parametric shapes in [`Primitive`]. Every shape has a UV map and outward faces.

use crate::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[derive(Default)]
struct B {
    p: Vec<Vec3>,
    f: Vec<Vec<u32>>,
    uv: Vec<Vec2>,
}
impl B {
    fn v(&mut self, p: Vec3) -> u32 {
        self.p.push(p);
        self.p.len() as u32 - 1
    }
    fn face(&mut self, v: &[u32], uv: &[Vec2]) {
        self.f.push(v.to_vec());
        self.uv.extend_from_slice(uv);
    }
    fn done(self, smooth: bool) -> Mesh {
        let mut m = Mesh::from_polygons(self.p, &self.f, &[]).expect("primitives are valid");
        m.uv_maps.push(UvMap { name: "UVMap".into(), data: self.uv.into() });
        m.set_smooth(smooth);
        m
    }
}
const QUAD: [Vec2; 4] = [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)];

impl Primitive {
    pub fn from_name(name: &str) -> Result<Primitive> {
        let alias = match name.to_lowercase().replace([' ', '-'], "_").as_str() {
            "sphere" | "ball" | "uvsphere" => "uv_sphere".into(),
            "box" => "cube".into(),
            "icosphere" => "ico_sphere".into(),
            "donut" => "torus".into(),
            "suzanne" => "monkey".into(),
            n => n.to_string(),
        };
        let v = if alias == "rounded_box" { json!({"shape": alias, "size": [2.0, 2.0, 2.0], "radius": 0.2}) } else { json!({ "shape": alias }) };
        serde_json::from_value(v).map_err(|_| Error::not_found("primitive", name, Self::NAMES.iter().copied()))
    }
    pub const NAMES: &'static [&'static str] = &["plane", "cube", "circle", "uv_sphere", "ico_sphere", "cylinder", "cone", "torus", "grid", "rounded_box", "capsule", "monkey"];
    pub fn label(&self) -> &'static str {
        match self {
            Primitive::Plane { .. } => "Plane",
            Primitive::Cube { .. } => "Cube",
            Primitive::Circle { .. } => "Circle",
            Primitive::UvSphere { .. } => "Sphere",
            Primitive::IcoSphere { .. } => "Icosphere",
            Primitive::Cylinder { .. } => "Cylinder",
            Primitive::Cone { .. } => "Cone",
            Primitive::Torus { .. } => "Torus",
            Primitive::Grid { .. } => "Grid",
            Primitive::RoundedBox { .. } => "RoundedBox",
            Primitive::Capsule { .. } => "Capsule",
            Primitive::Monkey => "Monkey",
        }
    }

    /// Make the mesh. `Mesh::primitive` is set, so files store only the recipe.
    pub fn build(&self) -> Mesh {
        let mut m = match self {
            Primitive::Plane { size } => grid(1, 1, *size),
            Primitive::Grid { x_subdivisions, y_subdivisions, size } => grid((*x_subdivisions).clamp(1, 4000), (*y_subdivisions).clamp(1, 4000), *size),
            Primitive::Cube { size } => cube(Vec3::splat(*size)),
            Primitive::Circle { vertices, radius, fill } => circle((*vertices).clamp(3, 100_000), *radius, *fill),
            Primitive::UvSphere { segments, rings, radius } => {
                let r = (*rings).clamp(3, 4000);
                let prof: Vec<Vec2> = (0..=r).map(|i| { let a = PI * i as f32 / r as f32 - FRAC_PI_2; vec2(a.cos(), a.sin()) * *radius }).collect();
                lathe(&prof, (*segments).clamp(3, 4000), true)
            }
            Primitive::IcoSphere { subdivisions, radius } => ico((*subdivisions).clamp(1, 8), *radius),
            Primitive::Cylinder { vertices, radius, depth, caps } => cone((*vertices).clamp(3, 100_000), *radius, *radius, *depth, *caps),
            Primitive::Cone { vertices, radius1, radius2, depth } => cone((*vertices).clamp(3, 100_000), *radius1, *radius2, *depth, true),
            Primitive::Torus { major_segments, minor_segments, major_radius, minor_radius } => torus((*major_segments).clamp(3, 4000), (*minor_segments).clamp(3, 4000), *major_radius, *minor_radius),
            Primitive::RoundedBox { size, radius, segments } => rounded_box(*size, *radius, (*segments).clamp(1, 32)),
            Primitive::Capsule { segments, rings, radius, depth } => {
                let (r, h) = ((*rings).clamp(2, 1000), (depth * 0.5 - radius).max(0.0));
                let half = |i: u32, base: f32| { let a = base + FRAC_PI_2 * i as f32 / r as f32; vec2(a.cos(), a.sin()) * *radius };
                let prof: Vec<Vec2> = (0..=r).map(|i| half(i, -FRAC_PI_2) - vec2(0.0, h)).chain((0..=r).map(|i| half(i, 0.0) + vec2(0.0, h))).collect();
                lathe(&prof, (*segments).clamp(3, 4000), true)
            }
            Primitive::Monkey => monkey(),
        };
        m.primitive = Some(self.clone());
        m
    }
}

fn grid(nx: u32, ny: u32, size: f32) -> Mesh {
    let mut b = B::default();
    let at = |i: u32, n: u32| i as f32 / n as f32;
    for y in 0..=ny {
        for x in 0..=nx {
            b.v(vec3((at(x, nx) - 0.5) * size, (at(y, ny) - 0.5) * size, 0.0));
        }
    }
    let w = nx + 1;
    for y in 0..ny {
        for x in 0..nx {
            let (i, u) = (y * w + x, vec2(at(x, nx), at(y, ny)));
            let d = vec2(1.0 / nx as f32, 1.0 / ny as f32);
            b.face(&[i, i + 1, i + w + 1, i + w], &QUAD.map(|q| u + q * d));
        }
    }
    b.done(false)
}

fn cube(size: Vec3) -> Mesh {
    let mut b = B::default();
    for i in 0..8 {
        b.v((vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) - 0.5) * size);
    }
    // -X, +X, -Y, +Y, -Z, +Z, unfolded as a cross
    let faces = [([2, 0, 4, 6], (0, 1)), ([1, 3, 7, 5], (2, 1)), ([0, 1, 5, 4], (1, 1)), ([3, 2, 6, 7], (3, 1)), ([2, 3, 1, 0], (1, 0)), ([4, 5, 7, 6], (1, 2))];
    for (v, (cx, cy)) in faces {
        b.face(&v, &QUAD.map(|q| (vec2(cx as f32, cy as f32) + q) * vec2(0.25, 1.0 / 3.0)));
    }
    b.done(false)
}

fn ring(i: u32, n: u32) -> Vec2 {
    let a = TAU * i as f32 / n as f32;
    vec2(a.cos(), a.sin())
}

fn circle(n: u32, r: f32, fill: bool) -> Mesh {
    let p: Vec<Vec3> = (0..n).map(|i| (ring(i, n) * r).extend(0.0)).collect();
    if fill {
        let mut b = B { p, ..Default::default() };
        let uv: Vec<Vec2> = (0..n).map(|i| ring(i, n) * 0.5 + 0.5).collect();
        b.face(&(0..n).collect::<Vec<_>>(), &uv);
        return b.done(false);
    }
    let e: Vec<[u32; 2]> = (0..n).map(|i| [i, (i + 1) % n]).collect();
    Mesh::from_polygons(p, &[] as &[Vec<u32>], &e).unwrap()
}

/// Spin a profile (radius, z), bottom to top, around Z. Zero radius at the ends closes to a pole.
fn lathe(prof: &[Vec2], n: u32, smooth: bool) -> Mesh {
    let mut b = B::default();
    let total: f32 = prof.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>().max(1e-9);
    let mut along = 0.0;
    let mut rows: Vec<(u32, bool, f32)> = vec![]; // first vertex, is pole, v
    for (k, q) in prof.iter().enumerate() {
        if k > 0 {
            along += prof[k - 1].distance(*q);
        }
        let pole = q.x.abs() < 1e-6 * total;
        let start = b.p.len() as u32;
        for i in 0..if pole { 1 } else { n } {
            b.v((ring(i, n) * if pole { 0.0 } else { q.x }).extend(q.y));
        }
        rows.push((start, pole, along / total));
    }
    for w in rows.windows(2) {
        let ((a, pa, va), (c, pc, vc)) = (w[0], w[1]);
        for i in 0..n {
            let j = (i + 1) % n;
            let (u0, u1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            let um = (u0 + u1) * 0.5;
            match (pa, pc) {
                (true, true) => {}
                (true, false) => b.face(&[a, c + j, c + i], &[vec2(um, va), vec2(u1, vc), vec2(u0, vc)]),
                (false, true) => b.face(&[a + i, a + j, c], &[vec2(u0, va), vec2(u1, va), vec2(um, vc)]),
                (false, false) => b.face(&[a + i, a + j, c + j, c + i], &[vec2(u0, va), vec2(u1, va), vec2(u1, vc), vec2(u0, vc)]),
            }
        }
    }
    b.done(smooth)
}

fn cone(n: u32, r1: f32, r2: f32, depth: f32, caps: bool) -> Mesh {
    let mut b = B::default();
    let h = depth * 0.5;
    let row = |b: &mut B, r: f32, z: f32| -> (u32, bool) {
        let s = b.p.len() as u32;
        let pole = r.abs() < 1e-7;
        for i in 0..if pole { 1 } else { n } {
            b.v((ring(i, n) * r).extend(z));
        }
        (s, pole)
    };
    let ((a, pa), (c, pc)) = (row(&mut b, r1, -h), row(&mut b, r2, h));
    for i in 0..n {
        let j = (i + 1) % n;
        let (u0, u1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let um = (u0 + u1) * 0.5;
        match (pa, pc) {
            (true, true) => {}
            (true, false) => b.face(&[a, c + j, c + i], &[vec2(um, 0.5), vec2(u1, 1.0), vec2(u0, 1.0)]),
            (false, true) => b.face(&[a + i, a + j, c], &[vec2(u0, 0.5), vec2(u1, 0.5), vec2(um, 1.0)]),
            _ => b.face(&[a + i, a + j, c + j, c + i], &[vec2(u0, 0.5), vec2(u1, 0.5), vec2(u1, 1.0), vec2(u0, 1.0)]),
        }
    }
    let sides = b.f.len();
    let cap = |b: &mut B, start: u32, flip: bool, cx: f32| {
        let mut v: Vec<u32> = (0..n).map(|i| start + i).collect();
        let mut uv: Vec<Vec2> = (0..n).map(|i| ring(i, n) * 0.24 + vec2(cx, 0.25)).collect();
        if flip {
            v.reverse();
            uv.reverse();
        }
        b.face(&v, &uv);
    };
    if caps && !pa {
        cap(&mut b, a, true, 0.75);
    }
    if caps && !pc {
        cap(&mut b, c, false, 0.25);
    }
    let mut m = b.done(false);
    // round sides, flat caps
    let smooth: Vec<u8> = (0..m.face_count()).map(|f| (f < sides) as u8).collect();
    m.face_smooth = smooth.into();
    m
}

fn torus(n: u32, k: u32, big: f32, small: f32) -> Mesh {
    let mut b = B::default();
    for i in 0..n {
        let d = ring(i, n);
        for j in 0..k {
            let q = ring(j, k);
            b.v((d * (big + small * q.x)).extend(small * q.y));
        }
    }
    for i in 0..n {
        for j in 0..k {
            let (i1, j1) = ((i + 1) % n, (j + 1) % k);
            let (u, v) = (i as f32 / n as f32, j as f32 / k as f32);
            let d = vec2(1.0 / n as f32, 1.0 / k as f32);
            b.face(&[i * k + j, i1 * k + j, i1 * k + j1, i * k + j1], &QUAD.map(|q| vec2(u, v) + q * d));
        }
    }
    b.done(true)
}

fn sphere_uv(p: Vec3) -> Vec2 {
    let d = p.normalize_or(Vec3::Z);
    vec2(d.y.atan2(d.x) / TAU + 0.5, d.z.clamp(-1.0, 1.0).asin() / PI + 0.5)
}

fn ico(sub: u32, r: f32) -> Mesh {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut p: Vec<Vec3> = [[-1., t, 0.], [1., t, 0.], [-1., -t, 0.], [1., -t, 0.], [0., -1., t], [0., 1., t], [0., -1., -t], [0., 1., -t], [t, 0., -1.], [t, 0., 1.], [-t, 0., -1.], [-t, 0., 1.]]
        .map(|v| Vec3::from(v).normalize())
        .to_vec();
    let mut f: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9],
        [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 1..sub {
        let mut mid = std::collections::HashMap::new();
        let mut m = |a: u32, b: u32, p: &mut Vec<Vec3>| *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
            p.push(((p[a as usize] + p[b as usize]) * 0.5).normalize());
            p.len() as u32 - 1
        });
        f = f.iter().flat_map(|&[a, b, c]| {
            let (x, y, z) = (m(a, b, &mut p), m(b, c, &mut p), m(c, a, &mut p));
            [[a, x, z], [b, y, x], [c, z, y], [x, y, z]]
        }).collect();
    }
    let mut b = B::default();
    for t in &f {
        let mut uv = t.map(|i| sphere_uv(p[i as usize]));
        // keep triangles that cross the back seam in one piece
        if uv.iter().any(|u| u.x > 0.75) {
            for u in uv.iter_mut().filter(|u| u.x < 0.25) {
                u.x += 1.0;
            }
        }
        b.face(t, &uv);
    }
    b.p = p.into_iter().map(|v| v * r).collect();
    b.done(false)
}

/// Rows of vertices over the unit cube, pulled onto a box whose edges and corners are round.
fn rounded_box(size: Vec3, radius: f32, seg: u32) -> Mesh {
    let half = size.abs() * 0.5;
    let r = radius.clamp(0.0, half.min_element());
    if r <= 1e-6 {
        return cube(size);
    }
    let inner = half - Vec3::splat(r);
    // coordinates along one axis: a quarter arc, a flat part, a quarter arc
    let steps: Vec<(f32, f32)> = (0..=seg).map(|i| (-1.0, (FRAC_PI_2 * 0.5 * (i as f32 / seg as f32 - 1.0)).tan())).chain((0..=seg).map(|i| (1.0, (FRAC_PI_2 * 0.5 * i as f32 / seg as f32).tan()))).collect();
    let n = steps.len() as u32;
    let mut b = B::default();
    // the flat sides stay flat to the light, only the rounded rim bends it
    let mut normals = vec![];
    let mut seen: std::collections::HashMap<[i32; 3], u32> = Default::default();
    let q = 1e5 / size.max_element().max(1e-6);
    for (axis, sign) in [(0, -1.0f32), (0, 1.0), (1, -1.0), (1, 1.0), (2, -1.0), (2, 1.0)] {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut idx = vec![0u32; (n * n) as usize];
        for j in 0..n {
            for i in 0..n {
                let (a, c) = (steps[i as usize], steps[j as usize]);
                let (mut dir, mut base) = (Vec3::ZERO, Vec3::ZERO);
                dir[axis] = sign;
                dir[u] = a.1;
                dir[v] = c.1;
                base[axis] = sign * inner[axis];
                base[u] = a.0 * inner[u];
                base[v] = c.0 * inner[v];
                let p = base + dir.normalize() * r;
                let key = (p * q).round().to_array().map(|x| x as i32);
                idx[(j * n + i) as usize] = *seen.entry(key).or_insert_with(|| {
                    b.p.push(p);
                    normals.push(dir.normalize());
                    b.p.len() as u32 - 1
                });
            }
        }
        for j in 0..n - 1 {
            for i in 0..n - 1 {
                let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let mut vs = c.map(|(x, y)| idx[(y * n + x) as usize]);
                let mut uv = c.map(|(x, y)| {
                    let p = b.p[idx[(y * n + x) as usize] as usize];
                    vec2((p[u] / half[u].max(1e-9)) * 0.5 + 0.5, (p[v] / half[v].max(1e-9)) * 0.5 + 0.5)
                });
                if sign < 0.0 {
                    vs.reverse();
                    uv.reverse();
                }
                // flat parts vanish when a side is all radius
                let mut keep: Vec<usize> = vec![];
                for k in 0..4 {
                    if !keep.iter().any(|&o| vs[o] == vs[k]) {
                        keep.push(k);
                    }
                }
                if keep.len() >= 3 {
                    b.face(&keep.iter().map(|k| vs[*k]).collect::<Vec<_>>(), &keep.iter().map(|k| uv[*k]).collect::<Vec<_>>());
                }
            }
        }
    }
    let mut m = b.done(true);
    m.corner_normals = m.corner_verts.iter().map(|v| normals[*v as usize]).collect::<Vec<_>>().into();
    m
}

/// An original little monkey head for testing materials: skull, muzzle, ears, brow and eyes.
fn monkey() -> Mesh {
    let ball = |c: Vec3, r: Vec3, rot: Quat, seg: u32, shape: &dyn Fn(Vec3) -> Vec3| {
        let mut m = Primitive::UvSphere { segments: seg, rings: seg / 2, radius: 1.0 }.build();
        for p in m.positions.make_mut() {
            *p = c + rot * (shape(*p) * r);
        }
        m
    };
    let plain = |p: Vec3| p;
    let mut parts = vec![
        // skull: a little flat in the face, narrower at the jaw
        ball(vec3(0.0, 0.05, 0.12), vec3(0.78, 0.76, 0.8), Quat::IDENTITY, 48, &|p| vec3(p.x * (1.0 + 0.12 * p.z), if p.y < 0.0 { p.y * 0.82 } else { p.y }, p.z)),
        // muzzle with a dent for the mouth
        ball(vec3(0.0, -0.52, -0.26), vec3(0.42, 0.36, 0.33), Quat::IDENTITY, 40, &|p| {
            let mouth = 0.16 * (-((p.z + 0.18) / 0.07).powi(2)).exp() * smoothstep(0.0, 0.5, -p.y) * smoothstep(0.95, 0.5, p.x.abs());
            p * (1.0 - mouth)
        }),
        // nose
        ball(vec3(0.0, -0.87, -0.12), vec3(0.11, 0.06, 0.07), Quat::IDENTITY, 16, &plain),
        // brow
        ball(vec3(0.0, -0.5, 0.42), vec3(0.52, 0.2, 0.1), Quat::from_rotation_x(-0.35), 32, &|p| vec3(p.x, p.y + 0.5 * p.x * p.x, p.z - 0.5 * p.x * p.x)),
    ];
    for s in [-1.0f32, 1.0] {
        // ears: dished discs
        parts.push(ball(vec3(s * 0.92, 0.12, 0.2), vec3(0.32, 0.1, 0.38), Quat::from_rotation_z(s * -0.45), 32, &|p| {
            let d = vec2(p.x, p.z).length();
            vec3(p.x, p.y + if p.y < 0.0 { 1.3 * (1.0 - d * d).max(0.0) } else { 0.0 }, p.z)
        }));
        parts.push(ball(vec3(s * 0.27, -0.57, 0.2), vec3(0.17, 0.12, 0.19), Quat::IDENTITY, 24, &plain));
        parts.push(ball(vec3(s * 0.26, -0.675, 0.2), vec3(0.07, 0.04, 0.085), Quat::IDENTITY, 16, &plain));
    }
    let mut b = B::default();
    for m in &parts {
        let base = b.p.len() as u32;
        b.p.extend_from_slice(&m.positions);
        for f in m.faces() {
            b.f.push(f.iter().map(|v| v + base).collect());
        }
        b.uv.extend_from_slice(&m.uv_maps[0].data);
    }
    b.done(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn volume(m: &Mesh) -> f32 {
        let (t, _) = m.triangulate();
        t.iter().map(|t| { let q = t.map(|c| m.positions[m.corner_verts[c as usize] as usize]); q[0].dot(q[1].cross(q[2])) / 6.0 }).sum()
    }
    /// every edge used by exactly two faces, in opposite directions
    fn closed(m: &Mesh) -> bool {
        let mut n = vec![0i32; m.edge_count()];
        let mut count = vec![0; m.edge_count()];
        for f in 0..m.face_count() {
            for c in m.face_range(f) {
                let e = m.corner_edges[c] as usize;
                count[e] += 1;
                n[e] += if m.edges[e][0] == m.corner_verts[c] { 1 } else { -1 };
            }
        }
        n.iter().all(|x| *x == 0) && count.iter().all(|c| *c == 2)
    }
    #[test]
    fn all_shapes_are_valid_with_uvs() {
        for n in Primitive::NAMES {
            let p = Primitive::from_name(n).unwrap();
            let m = p.build();
            m.validate().unwrap_or_else(|e| panic!("{n}: {e}"));
            assert_eq!(m.primitive.as_ref(), Some(&p));
            if m.face_count() > 0 {
                assert_eq!(m.uv_maps[0].data.len(), m.corner_count(), "{n}");
            }
        }
        assert!(Primitive::from_name("cubee").unwrap_err().to_string().contains("cube"));
    }
    #[test]
    fn solids_are_closed_and_point_outwards() {
        let cases: Vec<(&str, f32)> = vec![("cube", 8.0), ("uv_sphere", 4.0), ("ico_sphere", 3.6), ("cylinder", 6.2), ("cone", 2.05), ("torus", 1.2), ("capsule", 1.25), ("rounded_box", 7.8), ("monkey", 1.0)];
        for (n, want) in cases {
            let m = Primitive::from_name(n).unwrap().build();
            assert!(closed(&m), "{n} is not closed");
            let v = volume(&m);
            assert!(v > want * 0.93 && (v < want * 1.1 || n == "monkey"), "{n}: volume {v}, expected about {want}");
        }
        let (p, g) = (Primitive::from_name("plane").unwrap().build(), Primitive::from_name("grid").unwrap().build());
        assert!(p.face_normals()[0].z > 0.99 && g.face_count() == 100);
    }
    #[test]
    fn counts_match_blender() {
        let c = |n: &str| { let m = Primitive::from_name(n).unwrap().build(); (m.vert_count(), m.edge_count(), m.face_count()) };
        assert_eq!(c("cube"), (8, 12, 6));
        assert_eq!(c("uv_sphere"), (482, 992, 512));
        assert_eq!(c("ico_sphere"), (42, 120, 80));
        assert_eq!(c("cylinder"), (64, 96, 34));
        assert_eq!(c("cone"), (33, 64, 33));
        assert_eq!(c("torus"), (576, 1152, 576));
        assert_eq!(c("circle"), (32, 32, 0));
    }
}
