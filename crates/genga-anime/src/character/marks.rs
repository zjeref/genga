//! The signs of manga: sweat drop, anger mark, tears, eyes as stars. Every one is a shape of one
//! mesh that sleeps as a point inside the head until its expression calls it.

use super::{body::b, geo::*, head::HeadShape, looks::*, spec::*};
use genga_core::*;
use std::f32::consts::{PI, TAU};

/// Names of the signs; each is an expression too.
pub const MARKS: &[&str] = &["sweatDrop", "angerMark", "tears", "tearDrop", "wetEyes", "starEyes", "heartEyes", "spiralEyes", "blushCheeks", "blushLines", "gloom", "exclaim", "question"];
/// Signs that come with a mood: expression, sign, how much.
pub const WITH: &[(&str, &str, f32)] = &[("cry", "tears", 1.0), ("tearful", "wetEyes", 1.0), ("braveSmile", "wetEyes", 1.0), ("shy", "blushCheeks", 1.0), ("shy", "blushLines", 1.0), ("dizzy", "spiralEyes", 1.0), ("starry", "starEyes", 1.0), ("sobbing", "tears", 1.0)];

const SLEEP: Vec3 = vec3(0.0, 0.03, 0.5);

/// The sleeping mesh, and for every sign where its vertices go. In heads.
pub fn build(h: &HeadShape, p: &Person, shelf: &mut super::outfit::Shelf) -> (Shape, Vec<Vec<Vec3>>) {
    let one = [1.0; 3];
    let flat = |shelf: &mut super::outfit::Shelf, n: &str, c: &str, line: f32| {
        let c = hex(c);
        shelf.add(n, Finish { glow: true, shadow: 0.0, line, line_color: std::array::from_fn(|i| c[i] * 0.10 + 0.01), ..Finish::flat(c, one) })
    };
    let water = flat(shelf, "Water", "#a9dcf5", 0.7);
    let wet = flat(shelf, "Wet Rim", "#e6f5fd", 0.0);
    let red = flat(shelf, "Anger", "#d9252f", 0.0);
    let gold = flat(shelf, "Star", "#ffd23c", 0.6);
    let pink = flat(shelf, "Heart", "#f2527d", 0.6);
    let white = flat(shelf, "Mark White", "#ffffff", 0.0);
    let black = flat(shelf, "Mark Black", "#1d1a22", 0.0);
    // blood under the skin, shade on the face
    let on_skin = |c: [f32; 3]| -> Rgb { std::array::from_fn(|i| p.skin[i] * c[i]) };
    let rose = shelf.add("Blush", Finish::flat(on_skin([0.98, 0.50, 0.48]), one).always());
    let deep = shelf.add("Blush Lines", Finish::flat(on_skin([0.80, 0.22, 0.22]), one).always());
    let gray = shelf.add("Gloom", Finish::flat(hex("#5b69a6"), one).always());
    let e = h.eye;
    let mut all: Vec<Shape> = vec![];
    for name in MARKS {
        let mut s = Shape::default();
        // a plate on the face: outline (angle -> half sizes), middle
        let on_face = |s: &mut Shape, at: &dyn Fn(f32, f32) -> Vec2, out: f32, mat: u16, cols: usize| {
            let mut t = Shape::default();
            let ids = t.sheet(cols, 4, true, mat, |u, v| vec2(u, v), |u, v| { let q = at(u * TAU, 1.0 - v * 0.8); Vert::new(h.front(q.x, q.y) - Vec3::Y * out, Skin::default()) });
            t.cap(&ids[3], true, mat, Vec2::ZERO, Vec3::ZERO);
            face_to(&mut t, Vec3::NEG_Y);
            s.add(&t);
        };
        // over the pupils: `at(angle)` in the plane of the eye
        let on_eye = |s: &mut Shape, at: &dyn Fn(f32) -> Vec2, out: f32, mat: u16, cols: usize| {
            for side in 0..2 {
                let m = if side == 0 { 1.0 } else { -1.0 };
                let n = vec3(0.326 * m, -0.945, 0.0);
                let x = vec3(0.945, 0.326 * m, 0.0);
                let c = h.eye_center(side) + n * (0.26 + out);
                let mut t = Shape::default();
                let ids = t.sheet(cols, 2, true, mat, |u, v| vec2(u, v), |u, v| { let q = at(u * TAU) * lerp(1.0, 0.3, v); Vert::new(c + x * q.x + Vec3::Z * q.y, Skin::default()) });
                t.cap(&ids[1], true, mat, Vec2::ZERO, Vec3::ZERO);
                face_to(&mut t, n);
                t.thicken(None, |_| 0.004);
                s.add(&t);
            }
        };
        let r = e.iris.x.max(0.055).min(e.up.max(0.05) * 1.05);
        let front = -0.560;
        match *name {
            "sweatDrop" => drop(&mut s, vec3(0.300, -0.430, 0.700), 0.060, 0.18, water),
            "angerMark" => {
                // four bent strokes around a gap
                let c = vec3(-0.215, front, 0.800);
                for i in 0..4 {
                    let turn = Vec2::from_angle(i as f32 * PI * 0.5 + 0.2);
                    let pts: Vec<Vec3> = (0..=8).map(|k| { let a = lerp(-0.25, PI * 0.5 + 0.25, k as f32 / 8.0); let q = turn.rotate(vec2(0.082, 0.082) - vec2(a.cos(), a.sin()) * 0.060); c + vec3(q.x, 0.10 * q.x.abs(), q.y) }).collect();
                    let path = Path::new(&pts);
                    Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 6, rows: 14, mat: red }.add(&mut s, |v| vec2(0.0125, 0.006) * (0.35 + 0.65 * (v * PI).sin()), |_| Skin::default());
                }
            }
            "tears" | "tearDrop" => {
                let low = e.z - e.down * 0.92;
                for m in [1.0f32, -1.0] {
                    if *name == "tearDrop" {
                        if m > 0.0 {
                            let q = h.front(e.x + e.half * 0.62, low - 0.045);
                            drop(&mut s, q - Vec3::Y * 0.012, 0.026, 0.075, water);
                        }
                        continue;
                    }
                    // a stream that widens down to the jaw
                    let mut t = Shape::default();
                    t.sheet(9, 16, false, water, |u, v| vec2(u, v), |u, v| {
                        let k = u * 2.0 - 1.0;
                        let wave = 0.006 * (v * 13.0 + m).sin();
                        let z = lerp(low + 0.004, 0.075, v);
                        let x = (e.x + 0.016 * v + wave + k * lerp(0.040, 0.030, v) * (1.0 - smoothstep(0.90, 1.0, v) * 0.6)).min(0.33);
                        let q = h.front(x, z);
                        Vert::new(vec3(q.x * m, q.y - 0.006 - 0.010 * (1.0 - k * k), q.z), Skin::default())
                    });
                    face_to(&mut t, Vec3::NEG_Y);
                    t.thicken(None, |_| 0.004);
                    s.add(&t);
                    // water on the lower lid
                    let pts: Vec<Vec3> = (0..=8).map(|i| { let k = i as f32 / 4.0 - 1.0; let q = h.front(e.x + e.half * 0.86 * k, e.z - e.down * (1.0 - k * k * 0.62) + 0.008); vec3(q.x * m, q.y - 0.006, q.z) }).collect();
                    let path = Path::new(&pts);
                    Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 6, rows: 12, mat: water }.add(&mut s, |v| vec2(0.013, 0.007) * (0.3 + 0.7 * (v * PI).sin()), |_| Skin::default());
                }
            }
            "wetEyes" => {
                // water stands on the raised lower lid, and a second light swims in the iris
                let pose = super::faces::faces().into_iter().find(|f| f.name == "tearful").unwrap().pose;
                for m in [1.0f32, -1.0] {
                    let pts: Vec<Vec3> = (0..=12).map(|i| { let q = h.lids(lerp(0.05, 0.97, i as f32 / 12.0), &pose, 0)[1]; let p = h.front(q.x, q.y + 0.007); vec3(p.x * m, p.y - 0.001, p.z) }).collect();
                    let path = Path::new(&pts);
                    Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 6, rows: 16, mat: wet }.add(&mut s, |v| vec2(0.0098, 0.006) * (0.25 + 0.75 * (v * PI).sin()), |_| Skin::default());
                    // a bead that is about to fall from the outer corner
                    let q = h.lids(0.84, &pose, 0)[1];
                    let pts: Vec<Vec3> = (0..=6).map(|i| { let p = h.front(q.x, q.y + 0.010 - 0.050 * i as f32 / 6.0); vec3(p.x * m, p.y - 0.006, p.z) }).collect();
                    let path = Path::new(&pts);
                    Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 8, rows: 8, mat: water }.add(&mut s, |v| vec2(0.0145, 0.009) * (v.powf(0.7) * PI * 0.92).sin().max(0.05), |_| Skin::default());
                }
                let (rx, low) = (e.iris.x, -e.down * 0.02);
                on_eye(&mut s, &|a| vec2(rx * 0.38 + a.sin() * rx * 0.24, low + a.cos() * rx * 0.20), 0.012, white, 20);
            }
            "starEyes" => on_eye(&mut s, &|a| { let k = (a * 2.5).cos().abs(); let q = lerp(0.52, 1.0, k.powf(1.5)) * r * 1.12; vec2(a.sin(), a.cos()) * q }, 0.020, gold, 40),
            "heartEyes" => on_eye(&mut s, &|a| {
                // the classic curve
                let (sn, cs) = (a.sin(), a.cos());
                vec2(16.0 * sn.powi(3), 13.0 * cs - 5.0 * (2.0 * a).cos() - 2.0 * (3.0 * a).cos() - (4.0 * a).cos() + 2.0) * (r / 15.5)
            }, 0.020, pink, 32),
            "spiralEyes" => {
                on_eye(&mut s, &|a| vec2(a.sin(), a.cos()) * (r * 1.20), 0.014, white, 24);
                for side in 0..2 {
                    let m = if side == 0 { 1.0 } else { -1.0 };
                    let (n, x) = (vec3(0.326 * m, -0.945, 0.0), vec3(0.945, 0.326 * m, 0.0));
                    let c = h.eye_center(side) + n * (0.26 + 0.026);
                    let pts: Vec<Vec3> = (0..=30).map(|i| { let t = i as f32 / 30.0; let a = t * TAU * 2.6; c + (x * a.cos() * m + Vec3::Z * a.sin()) * (0.04 + 0.96 * t) * r * 1.02 }).collect();
                    let path = Path::new(&pts);
                    Tube { path: &path, up: &|_| n, cols: 4, rows: 48, mat: black }.add(&mut s, |_| vec2(r * 0.085, 0.004), |_| Skin::default());
                }
            }
            "blushCheeks" => for m in [1.0f32, -1.0] {
                let c = vec2(e.x + 0.030, e.z - e.down - 0.052);
                on_face(&mut s, &|a, k| vec2((c.x + a.sin() * 0.066 * k) * m, c.y + a.cos() * 0.030 * k), 0.005, rose, 28);
            },
            "blushLines" => for m in [1.0f32, -1.0] {
                for i in 0..4 {
                    let c = vec2(e.x + 0.030 + (i as f32 - 1.5) * 0.032, e.z - e.down - 0.052);
                    let pts: Vec<Vec3> = (0..5).map(|k| { let t = k as f32 / 2.0 - 1.0; let q = h.front(c.x + 0.012 * t, c.y + 0.026 * t); vec3(q.x * m, q.y - 0.009, q.z) }).collect();
                    let path = Path::new(&pts);
                    Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 5, rows: 8, mat: deep }.add(&mut s, |v| vec2(0.0050, 0.0025) * (0.25 + 0.75 * (v * PI).sin()), |_| Skin::default());
                }
            },
            // long strokes in front of the fringe, down to the eyes
            "gloom" => for i in 0..11 {
                let x = lerp(-0.345, 0.345, i as f32 / 10.0);
                let low = [0.56, 0.47, 0.60, 0.53, 0.63, 0.57, 0.64, 0.52, 0.61, 0.46, 0.55][i];
                let pts: Vec<Vec3> = (0..6).map(|k| vec3(x, front - 0.012 + 1.05 * x * x, lerp(0.90 - 0.5 * x * x, low, k as f32 / 5.0))).collect();
                let path = Path::new(&pts);
                Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 5, rows: 8, mat: gray }.add(&mut s, |v| vec2(0.0085, 0.003) * (1.0 - v * 0.80), |_| Skin::default());
            },
            _ => {
                // over the head: ! or ?
                let c = vec3(0.0, -0.10, 1.36);
                let pts: Vec<Vec3> = if *name == "exclaim" { vec![vec3(0.0, 0.0, 0.17), vec3(0.0, 0.0, 0.08), vec3(0.0, 0.0, -0.035)] } else { [(-0.062, 0.105), (-0.040, 0.155), (0.012, 0.172), (0.060, 0.135), (0.050, 0.080), (0.006, 0.040), (0.0, -0.030)].map(|(x, z)| vec3(x, 0.0, z)).to_vec() };
                let pts: Vec<Vec3> = pts.into_iter().map(|p| p + c).collect();
                let path = Path::new(&pts);
                let ex = *name == "exclaim";
                let mat = if ex { red } else { black };
                Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 8, rows: 16, mat }.add(&mut s, |v| if ex { vec2(lerp(0.036, 0.012, v), 0.016) } else { vec2(0.017, 0.012) }, |_| Skin::default());
                drop(&mut s, c - Vec3::Z * 0.090, 0.024, 0.044, mat);
            }
        }
        all.push(s);
    }
    let mut mesh = Shape::default();
    let mut to: Vec<Vec<Vec3>> = vec![];
    let total: usize = all.iter().map(|s| s.verts.len()).sum();
    let mut from = 0;
    let small = |p: Vec3| SLEEP + (p - SLEEP) * 0.004;
    for s in &all {
        let mut own: Vec<Vec3> = all.iter().flat_map(|s| s.verts.iter().map(|v| small(v.p))).collect();
        for (i, v) in s.verts.iter().enumerate() {
            own[from + i] = v.p;
        }
        from += s.verts.len();
        debug_assert_eq!(own.len(), total);
        to.push(own);
        mesh.add(s);
    }
    mesh.all(|v| (v.p, v.skin) = (small(v.p), Skin::one(b::HEAD)));
    (mesh, to)
}
/// Turn a sheet so that it looks along `d`.
fn face_to(t: &mut Shape, d: Vec3) {
    if t.normals().iter().map(|n| n.dot(d)).sum::<f32>() < 0.0 {
        t.flip();
    }
}
/// A drop: round below, a point above.
fn drop(s: &mut Shape, at: Vec3, r: f32, tall: f32, mat: u16) {
    let mut t = Shape::default();
    let ids = t.sheet(10, 9, true, mat, |u, v| vec2(u, v), |u, v| {
        let (a, k) = (u * TAU, v * PI);
        let w = r * k.sin().max(0.02) * (1.0 - v).max(0.02).powf(0.45) * 1.25;
        Vert::new(at + vec3(a.cos() * w, a.sin() * w * 0.55, lerp(-0.42, 0.58, v) * tall), Skin::default())
    });
    t.cap(&ids[0], false, mat, Vec2::ZERO, Vec3::ZERO);
    t.cap(&ids[8], true, mat, Vec2::ZERO, Vec3::ZERO);
    s.add(&t);
}
