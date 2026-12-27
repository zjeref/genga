//! The "Add Mesh" shapes with vertices, faces and UVs in the order Blender makes them, so that
//! scripts which pick vertices or faces by index get the ones they expect.

use genga_core::*;
use serde_json::Value;
use std::collections::HashMap;
use std::f32::consts::TAU;

#[derive(Default)]
struct Build {
    v: Vec<Vec3>,
    f: Vec<Vec<u32>>,
    uv: Vec<Vec2>,
}
impl Build {
    fn face(&mut self, verts: &[u32], uvs: &[Vec2]) {
        self.f.push(verts.to_vec());
        self.uv.extend_from_slice(uvs);
    }
    fn done(self, edges: &[[u32; 2]]) -> Result<Mesh> {
        // Blender lists a face's edges starting with the one that closes it
        let mut seen = std::collections::HashSet::new();
        let mut list = vec![];
        for f in &self.f {
            for i in 0..f.len() {
                let (a, b) = (f[(i + f.len() - 1) % f.len()], f[i]);
                if seen.insert((a.min(b), a.max(b))) {
                    list.push([a, b]);
                }
            }
        }
        list.extend_from_slice(edges);
        let mut m = Mesh::from_polygons(self.v, &self.f, &list)?;
        if !self.uv.is_empty() {
            m.uv_maps = vec![UvMap { name: "UVMap".into(), data: self.uv.into() }];
        }
        Ok(m)
    }
}
fn around(i: u32, n: u32) -> Vec2 {
    let a = TAU * i as f32 / n as f32;
    vec2(a.sin(), a.cos())
}
fn at(p: Vec2, r: f32, z: f32) -> Vec3 {
    vec3(p.x * r, p.y * r, z)
}
const QUAD: [Vec2; 4] = [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)];

fn cube(size: f32) -> Build {
    let mut b = Build::default();
    let h = size / 2.0;
    for i in 0..8 {
        b.v.push(vec3(if i & 4 != 0 { h } else { -h }, if i & 2 != 0 { h } else { -h }, if i & 1 != 0 { h } else { -h }));
    }
    let q = |x: f32, y: f32| [vec2(x, y), vec2(x + 0.25, y), vec2(x + 0.25, y + 0.25), vec2(x, y + 0.25)];
    for (i, f) in [[0, 1, 3, 2], [2, 3, 7, 6], [6, 7, 5, 4], [4, 5, 1, 0]].iter().enumerate() {
        b.face(f, &q(0.375, 0.25 * i as f32));
    }
    b.face(&[2, 6, 4, 0], &q(0.125, 0.5));
    b.face(&[7, 3, 1, 5], &q(0.625, 0.5));
    b
}
fn grid(nx: u32, ny: u32, size: f32) -> Build {
    let mut b = Build::default();
    let w = nx + 1;
    let uv = |x: u32, y: u32| vec2(x as f32 / nx as f32, y as f32 / ny as f32);
    for y in 0..=ny {
        for x in 0..=nx {
            let p = (uv(x, y) - 0.5) * size;
            b.v.push(vec3(p.x, p.y, 0.0));
        }
    }
    for y in 0..ny {
        for x in 0..nx {
            let i = y * w + x;
            b.face(&[i, i + 1, i + w + 1, i + w], &[uv(x, y), uv(x + 1, y), uv(x + 1, y + 1), uv(x, y + 1)]);
        }
    }
    b
}
#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Nothing,
    Ngon,
    Fan,
}
fn circle(n: u32, r: f32, fill: Fill) -> Result<Mesh> {
    let mut b = Build::default();
    let at = |i: u32| around(i, n) * vec2(-1.0, 1.0);
    let uv = |i: u32| at(i % n) * 0.5 + 0.5;
    if fill == Fill::Fan {
        b.v.push(Vec3::ZERO);
    }
    b.v.extend((0..n).map(|i| (at(i) * r).extend(0.0)));
    let mut edges = vec![];
    match fill {
        Fill::Nothing => edges = (0..n).map(|i| [(i + 1) % n, i]).collect(),
        Fill::Ngon => {
            let (f, u): (Vec<u32>, Vec<Vec2>) = (0..n).map(|i| (i, uv(i))).unzip();
            b.face(&f, &u);
        }
        Fill::Fan => (0..n).for_each(|i| b.face(&[0, 1 + i, 1 + (i + 1) % n], &[Vec2::splat(0.5), uv(i), uv(i + 1)])),
    }
    b.done(&edges)
}
/// Cylinders and cones: two rings, or one ring and a tip.
fn tube(n: u32, r1: f32, r2: f32, depth: f32, fill: Fill) -> Result<Mesh> {
    let mut b = Build::default();
    let h = depth / 2.0;
    let disc = |cx: f32, i: u32| vec2(cx, 0.25) + around(i % n, n) * 0.24;
    let (low, high) = (0.75, 0.25);
    let fan = fill == Fill::Fan;
    let (r1, r2) = (r1.max(0.0), r2.max(0.0));
    if r1 == 0.0 && r2 == 0.0 {
        return Err(Error::invalid("a cone needs at least one radius above 0"));
    }
    if r1 > 0.0 && r2 > 0.0 {
        let c = if fan { 2 } else { 0 };
        if fan {
            b.v.extend([vec3(0.0, 0.0, -h), vec3(0.0, 0.0, h)]);
        }
        for i in 0..n {
            b.v.extend([at(around(i, n), r1, -h), at(around(i, n), r2, h)]);
        }
        let (lo, hi) = (|i: u32| c + 2 * (i % n), |i: u32| c + 2 * (i % n) + 1);
        // without ends the sides get the whole picture
        let v0 = if fill == Fill::Nothing { 0.0 } else { 0.5 };
        for i in 0..n {
            if fan {
                b.face(&[0, lo(i), lo(i + 1)], &[vec2(low, 0.25), disc(low, i), disc(low, i + 1)]);
                b.face(&[1, hi(i + 1), hi(i)], &[vec2(high, 0.25), disc(high, i + 1), disc(high, i)]);
            }
            if fill == Fill::Ngon && i == n - 2 {
                let order: Vec<u32> = (0..n).map(|k| (n + 1 - k) % n).collect();
                b.face(&order.iter().map(|k| hi(*k)).collect::<Vec<_>>(), &order.iter().map(|k| disc(high, *k)).collect::<Vec<_>>());
            }
            let (u, w) = (1.0 - i as f32 / n as f32, 1.0 - (i + 1) as f32 / n as f32);
            b.face(&[lo(i), hi(i), hi(i + 1), lo(i + 1)], &[vec2(u, v0), vec2(u, 1.0), vec2(w, 1.0), vec2(w, v0)]);
        }
        if fill == Fill::Ngon {
            b.face(&(0..n).map(lo).collect::<Vec<_>>(), &(0..n).map(|i| disc(low, i)).collect::<Vec<_>>());
        }
        return b.done(&[]);
    }
    let tip_up = r1 > 0.0;
    // one ring; the flat side is below when the tip points up
    let ring: Vec<Vec3> = (0..n).map(|i| at(around(i, n), if tip_up { r1 } else { r2 }, if tip_up { -h } else { h })).collect();
    if tip_up {
        let first = fan as u32;
        if fan {
            b.v.push(vec3(0.0, 0.0, -h));
        }
        b.v.extend(ring);
        let tip = b.v.len() as u32;
        b.v.push(vec3(0.0, 0.0, h));
        let p = |i: u32| first + i % n;
        let side = |i: u32| if fill == Fill::Nothing { around(i % n, n) * 0.5 + 0.5 } else { disc(high, i) };
        let mid = if fill == Fill::Nothing { Vec2::splat(0.5) } else { vec2(high, 0.25) };
        for i in 0..n {
            if fan {
                b.face(&[0, p(i), p(i + 1)], &[vec2(low, 0.25), disc(low, i), disc(low, i + 1)]);
            }
            if fill == Fill::Ngon && i == n - 2 {
                b.face(&(0..n).collect::<Vec<_>>(), &(0..n).map(|k| disc(low, k)).collect::<Vec<_>>());
            }
            b.face(&[p(i), tip, p(i + 1)], &[side(i), mid, side(i + 1)]);
        }
    } else {
        b.v.push(vec3(0.0, 0.0, -h));
        b.v.extend(ring);
        if fan {
            b.v.push(vec3(0.0, 0.0, h));
        }
        let p = |i: u32| 1 + i % n;
        for i in 0..n {
            if fill == Fill::Ngon && i == n - 2 {
                let order: Vec<u32> = (0..n).map(|k| (n + 1 - k) % n).collect();
                b.face(&order.iter().map(|k| p(*k)).collect::<Vec<_>>(), &order.iter().map(|k| disc(high, *k)).collect::<Vec<_>>());
            }
            b.face(&[0, p(i), p(i + 1)], &[vec2(low, 0.25), disc(low, i), disc(low, i + 1)]);
            if fan {
                b.face(&[n + 1, p(i + 1), p(i)], &[vec2(high, 0.25), disc(high, i + 1), disc(high, i)]);
            }
        }
    }
    b.done(&[])
}

/// Which vertices of a sphere's first meridian (top to bottom, one bit each, highest bit = top) come
/// after all others. In Blender this depends on rounding; measured for the usual sizes.
const LATE: &[(u32, u32, u64)] = &[
    (32, 16, 0b01101010001011110),
    (16, 8, 0b011000100),
    (24, 12, 0b0011000000100),
    (64, 32, 0b000010111110001000101011111000000),
    (48, 24, 0b0001101010001001010001100),
    (12, 8, 0b010101110),
    (8, 6, 0b0010100),
    (16, 16, 0b00010100101010000),
    (20, 10, 0b01000010010),
    (24, 16, 0b01111001111011110),
    (32, 32, 0b011111101011000010011000100011000),
    (16, 12, 0b0001000001000),
    (10, 8, 0b010101010),
    (64, 16, 0b00010111111101100),
    (32, 8, 0b010101110),
];

fn uv_sphere(n: u32, rings: u32, r: f32) -> Result<Mesh> {
    let mut b = Build::default();
    let inner = rings - 1;
    let ring = |c: u32, k: u32| {
        let t = std::f32::consts::PI * k as f32 / rings as f32;
        at(around(c, n), r * t.sin(), r * t.cos())
    };
    let late = LATE.iter().find(|l| (l.0, l.1) == (n, rings)).map_or(0, |l| l.2);
    let is_late = |k: u32| late >> (rings - k) & 1 == 1;
    let mut first = vec![0u32; rings as usize + 1];
    for k in 0..=rings {
        if !is_late(k) {
            first[k as usize] = b.v.len() as u32;
            b.v.push(ring(0, k));
        }
    }
    let base = b.v.len() as u32;
    for c in 1..n {
        b.v.extend((1..rings).map(|k| ring(c, k)));
    }
    for k in 0..=rings {
        if is_late(k) {
            first[k as usize] = b.v.len() as u32;
            b.v.push(ring(0, k));
        }
    }
    let id = |c: u32, k: u32| if k == 0 || k == rings || c.is_multiple_of(n) { first[k as usize] } else { base + (c - 1) * inner + k - 1 };
    let start = (0.75 * n as f32).floor();
    for c in 0..n {
        let mut u = (start - c as f32) / n as f32;
        if u <= 1e-6 {
            u += 1.0;
        }
        let w = u - 1.0 / n as f32;
        let v = |k: u32| 1.0 - k as f32 / rings as f32;
        b.face(&[id(c, 1), id(c, 0), id(c + 1, 1)], &[vec2(u, v(1)), vec2((u + w) / 2.0, 1.0), vec2(w, v(1))]);
        b.face(&[id(c, rings), id(c, inner), id(c + 1, inner)], &[vec2((u + w) / 2.0, 0.0), vec2(u, v(inner)), vec2(w, v(inner))]);
        for k in 1..inner {
            b.face(&[id(c, k + 1), id(c, k), id(c + 1, k), id(c + 1, k + 1)], &[vec2(u, v(k + 1)), vec2(u, v(k)), vec2(w, v(k)), vec2(w, v(k + 1))]);
        }
    }
    b.done(&[])
}

fn ico_sphere(levels: u32, r: f32) -> Result<Mesh> {
    let mut b = Build::default();
    let (z, w) = (1.0 / 5f32.sqrt(), 2.0 / 5f32.sqrt());
    b.v.push(vec3(0.0, 0.0, -1.0));
    let turn = |deg: f32| vec2(deg.to_radians().cos() * w, deg.to_radians().sin() * w);
    b.v.extend([-36.0, -108.0, 180.0, 108.0, 36.0].map(|d| turn(d).extend(-z)));
    b.v.extend([-72.0, -144.0, 144.0, 72.0, 0.0].map(|d| turn(d).extend(z)));
    b.v.push(vec3(0.0, 0.0, 1.0));
    const F: [[u32; 3]; 20] = [
        [0, 1, 2], [1, 0, 5], [0, 2, 3], [0, 3, 4], [0, 4, 5], [1, 5, 10], [2, 1, 6], [3, 2, 7], [4, 3, 8], [5, 4, 9],
        [1, 10, 6], [2, 6, 7], [3, 7, 8], [4, 8, 9], [5, 9, 10], [6, 10, 11], [7, 6, 11], [8, 7, 11], [9, 8, 11], [10, 9, 11],
    ];
    // the unfolded net, in columns of 1/11 and rows of 0.1575
    const U: [[(i32, i32); 3]; 20] = [
        [(2, 0), (3, 1), (1, 1)], [(3, 1), (4, 0), (5, 1)], [(10, 0), (11, 1), (9, 1)], [(8, 0), (9, 1), (7, 1)], [(6, 0), (7, 1), (5, 1)],
        [(3, 1), (5, 1), (4, 2)], [(1, 1), (3, 1), (2, 2)], [(9, 1), (11, 1), (10, 2)], [(7, 1), (9, 1), (8, 2)], [(5, 1), (7, 1), (6, 2)],
        [(3, 1), (4, 2), (2, 2)], [(1, 1), (2, 2), (0, 2)], [(9, 1), (10, 2), (8, 2)], [(7, 1), (8, 2), (6, 2)], [(5, 1), (6, 2), (4, 2)],
        [(2, 2), (4, 2), (3, 3)], [(0, 2), (2, 2), (1, 3)], [(8, 2), (10, 2), (9, 3)], [(6, 2), (8, 2), (7, 3)], [(4, 2), (6, 2), (5, 3)],
    ];
    let mut faces: Vec<([u32; 3], [Vec2; 3])> = F.iter().zip(U).map(|(f, u)| (*f, u.map(|(x, y)| vec2(x as f32 / 11.0, y as f32 * 0.157461)))).collect();
    for _ in 1..levels {
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        for (f, _) in &faces {
            for i in 0..3 {
                let (a, c) = (f[(i + 2) % 3], f[i]);
                mid.entry((a.min(c), a.max(c))).or_insert_with(|| {
                    b.v.push((b.v[a as usize] + b.v[c as usize]).normalize());
                    b.v.len() as u32 - 1
                });
            }
        }
        let cut: Vec<_> = faces.iter().map(|(f, u)| {
            let m = |i: usize| mid[&(f[i].min(f[(i + 1) % 3]), f[i].max(f[(i + 1) % 3]))];
            let n = |i: usize| (u[i] + u[(i + 1) % 3]) / 2.0;
            (*f, *u, [m(0), m(1), m(2)], [n(0), n(1), n(2)])
        }).collect();
        faces = cut.iter().map(|(f, u, m, n)| ([f[0], m[0], m[2]], [u[0], n[0], n[2]])).collect();
        for (f, u, m, n) in cut.iter().rev() {
            faces.push(([m[2], m[1], f[2]], [n[2], n[1], u[2]]));
            faces.push(([m[2], m[0], m[1]], [n[2], n[0], n[1]]));
            faces.push(([m[0], f[1], m[1]], [n[0], u[1], n[1]]));
        }
    }
    b.v.iter_mut().for_each(|v| *v *= r);
    faces.iter().for_each(|(f, u)| b.face(f, u));
    b.done(&[])
}

fn torus(n: u32, k: u32, big: f32, small: f32) -> Result<Mesh> {
    let mut b = Build::default();
    for i in 0..n {
        let a = TAU * i as f32 / n as f32;
        for j in 0..k {
            let t = TAU * j as f32 / k as f32;
            let d = big + small * t.cos();
            b.v.push(vec3(a.cos() * d, a.sin() * d, small * t.sin()));
        }
    }
    let start = |i: u32, n: u32| ((i + n.div_ceil(2)) % n) as f32 / n as f32;
    for i in 0..n {
        for j in 0..k {
            let (i1, j1) = ((i + 1) % n, (j + 1) % k);
            let (u, v) = (start(i, n), start(j, k));
            let (w, x) = (u + 1.0 / n as f32, v + 1.0 / k as f32);
            b.face(&[i * k + j, i1 * k + j, i1 * k + j1, i * k + j1], &[vec2(u, v), vec2(w, v), vec2(w, x), vec2(u, x)]);
        }
    }
    b.done(&[])
}

/// Build a shape from the parameters of `bpy.ops.mesh.primitive_*_add` (missing ones = Blender's
/// defaults). Names: plane, cube, circle, uv_sphere, ico_sphere, cylinder, cone, torus, grid, monkey.
pub fn build(shape: &str, p: &Value) -> Result<Mesh> {
    let num = |k: &str, d: f64| p.get(k).and_then(Value::as_f64).unwrap_or(d) as f32;
    let int = |k: &str, d: u32, min: u32| p.get(k).and_then(Value::as_f64).map_or(d, |v| v.clamp(0.0, 1e6) as u32).max(min);
    let fill = |k: &str, d: &str| match p.get(k).and_then(Value::as_str).unwrap_or(d) {
        "NOTHING" => Ok(Fill::Nothing),
        "NGON" => Ok(Fill::Ngon),
        "TRIFAN" => Ok(Fill::Fan),
        o => Err(Error::not_found(k, o, ["NOTHING", "NGON", "TRIFAN"])),
    };
    let recipe = |shape: &str, more: Value| {
        let mut v = more;
        v["shape"] = shape.into();
        serde_json::from_value::<Primitive>(v).ok()
    };
    let size = num("size", 2.0);
    let (mut m, r) = match shape {
        "cube" => (cube(size).done(&[])?, recipe("cube", json!({"size": size}))),
        "plane" => {
            let h = size / 2.0;
            let mut b = Build { v: vec![vec3(-h, -h, 0.0), vec3(h, -h, 0.0), vec3(-h, h, 0.0), vec3(h, h, 0.0)], ..Default::default() };
            b.face(&[0, 1, 3, 2], &QUAD);
            (b.done(&[])?, recipe("plane", json!({"size": size})))
        }
        "circle" => (circle(int("vertices", 32, 3), num("radius", 1.0), fill("fill_type", "NOTHING")?)?, None),
        "uv_sphere" => (uv_sphere(int("segments", 32, 3), int("ring_count", 16, 3), num("radius", 1.0))?, None),
        "ico_sphere" => (ico_sphere(int("subdivisions", 2, 1).min(9), num("radius", 1.0))?, None),
        "cylinder" => (tube(int("vertices", 32, 3), num("radius", 1.0), num("radius", 1.0), num("depth", 2.0), fill("end_fill_type", "NGON")?)?, None),
        "cone" => (tube(int("vertices", 32, 3), num("radius1", 1.0), num("radius2", 0.0), num("depth", 2.0), fill("end_fill_type", "NGON")?)?, None),
        "torus" => (torus(int("major_segments", 48, 3), int("minor_segments", 12, 3), num("major_radius", 1.0), num("minor_radius", 0.25))?, None),
        "grid" => (grid(int("x_subdivisions", 10, 1), int("y_subdivisions", 10, 1), size).done(&[])?, None),
        "monkey" => {
            let mut m = Primitive::Monkey.build();
            let k = size / 2.0;
            if k != 1.0 {
                m.positions.make_mut().iter_mut().for_each(|v| *v *= k);
                m.touch();
            }
            return Ok(m);
        }
        o => return Err(Error::not_found("shape", o, ["plane", "cube", "circle", "uv_sphere", "ico_sphere", "cylinder", "cone", "torus", "grid", "monkey"])),
    };
    // files store the recipe, so it may only stay when it gives back the very same arrays
    m.primitive = r.filter(|r| {
        let b = r.build();
        b.positions == m.positions && b.corner_verts == m.corner_verts && b.face_offsets == m.face_offsets && b.edges == m.edges && b.uv_maps == m.uv_maps && b.face_smooth == m.face_smooth
    });
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vertices, faces and UVs measured in Blender 5.3.1.
    #[test]
    fn same_as_blender() {
        let all: Value = serde_json::from_str(include_str!("../tests/data/shapes.json")).unwrap();
        let cases = [
            ("cube", "cube", json!({})),
            ("plane", "plane", json!({})),
            ("circle5", "circle", json!({"vertices": 5})),
            ("circle5n", "circle", json!({"vertices": 5, "fill_type": "NGON"})),
            ("circle5t", "circle", json!({"vertices": 5, "fill_type": "TRIFAN"})),
            ("uv5_4", "uv_sphere", json!({"segments": 5, "ring_count": 4})),
            ("uv8_6", "uv_sphere", json!({"segments": 8, "ring_count": 6})),
            ("ico1", "ico_sphere", json!({"subdivisions": 1})),
            ("ico2", "ico_sphere", json!({})),
            ("cyl5", "cylinder", json!({"vertices": 5})),
            ("cyl5n", "cylinder", json!({"vertices": 5, "end_fill_type": "NOTHING"})),
            ("cyl5t", "cylinder", json!({"vertices": 5, "end_fill_type": "TRIFAN"})),
            ("cone5", "cone", json!({"vertices": 5})),
            ("cone5r", "cone", json!({"vertices": 5, "radius2": 0.5})),
            ("cone0", "cone", json!({"vertices": 6, "radius1": 0, "radius2": 1})),
            ("conet", "cone", json!({"vertices": 6, "end_fill_type": "TRIFAN"})),
            ("torus", "torus", json!({"major_segments": 5, "minor_segments": 4})),
            ("grid32", "grid", json!({"x_subdivisions": 3, "y_subdivisions": 2})),
        ];
        for (key, shape, p) in cases {
            let m = build(shape, &p).unwrap();
            m.validate().unwrap();
            let r = &all[key];
            let v: Vec<[f32; 3]> = serde_json::from_value(r["v"].clone()).unwrap();
            assert_eq!(m.vert_count(), v.len(), "{key}");
            for (i, (a, b)) in m.positions.iter().zip(&v).enumerate() {
                assert!((*a - Vec3::from(*b)).length() < 1e-4, "{key} vertex {i}: {a} vs {b:?}");
            }
            let faces: Vec<Vec<u32>> = serde_json::from_value(r["f"].clone()).unwrap();
            let ours: Vec<Vec<u32>> = m.faces().map(|f| f.to_vec()).collect();
            let uv: Vec<[f32; 2]> = serde_json::from_value(r["uv"].clone()).unwrap_or_default();
            if shape == "uv_sphere" {
                // the order of a column's faces varies in Blender; everything else is the same
                let mut start = 0;
                for f in &faces {
                    let g = ours.iter().position(|o| o == f).unwrap_or_else(|| panic!("{key}: no face {f:?}"));
                    for (k, c) in m.face_range(g).enumerate() {
                        assert!((m.uv_maps[0].data[c] - Vec2::from(uv[start + k])).length() < 1e-3, "{key} uv of {f:?}");
                    }
                    start += f.len();
                }
                assert_eq!(faces.len(), ours.len());
                continue;
            }
            assert_eq!(ours, faces, "{key}");
            for (a, b) in m.uv_maps.iter().flat_map(|u| u.data.iter()).zip(&uv) {
                assert!((*a - Vec2::from(*b)).length() < 1e-3, "{key} uv {a} vs {b:?}");
            }
        }
    }
    #[test]
    fn spheres_of_usual_sizes_are_complete() {
        for &(s, r, _) in LATE {
            let m = build("uv_sphere", &json!({"segments": s, "ring_count": r})).unwrap();
            m.validate().unwrap();
            assert_eq!(m.vert_count() as u32, s * (r - 1) + 2);
        }
        let m = build("uv_sphere", &json!({})).unwrap();
        // measured: the pole is vertex 0, the ring below it 473
        assert!(m.positions[0].z > 0.999 && (m.positions[473].z - (std::f32::consts::PI / 16.0).cos()).abs() < 1e-5);
        assert_eq!(build("ico_sphere", &json!({"subdivisions": 4})).unwrap().vert_count(), 642);
    }
    #[test]
    fn recipes_only_when_exact() {
        for shape in ["cube", "plane"] {
            let m = build(shape, &json!({"size": 1.5})).unwrap();
            if let Some(p) = &m.primitive {
                assert_eq!(p.build().corner_verts, m.corner_verts);
            }
        }
        assert!(build("uv_sphere", &json!({})).unwrap().primitive.is_none());
        assert!(build("blob", &json!({})).unwrap_err().to_string().contains("ico_sphere"));
    }
}
