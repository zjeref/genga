//! Copies of objects spread over a surface.
//!
//! Every triangle has its own endless list of random points, each with the density at which it
//! appears. So changing the density or the count only adds or removes points, the others stay.

use crate::carry::{QuickMap, group_weights};
use crate::modifiers::*;
use crate::*;
use rayon::prelude::*;

struct Dot {
    /// instances per square metre from which on this one is there
    from: f32,
    tri: u32,
    /// weights of the second and third corner
    at: [f32; 2],
    /// its own random numbers
    seed: u64,
}
fn mix(a: u64, b: u64) -> u64 {
    let x = (a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ x >> 31
}

/// Density and distances are measured in world space, and the scale of the surface object does not
/// reach the copies. The transforms are in the space of the surface object.
pub fn scatter(m: &Arc<Mesh>, k: &ModifierKind, cx: &ModifierContext) -> Result<Output> {
    let ModifierKind::Scatter { object, collection, density, count, seed, vertex_group, distance_min, scale_min, scale_max, align_to_normal, random_rotation, random_tilt, offset, show_surface } = k else {
        return Ok(Output { mesh: m.clone(), instances: vec![] });
    };
    let mesh = if *show_surface { m.clone() } else { Arc::new(Mesh { materials: m.materials.clone(), ..Mesh::default() }) };
    let objects: Vec<String> = match (object, collection) {
        (Some(o), _) => vec![o.clone()],
        (None, Some(c)) => cx.scene.collection_objects(c),
        _ => vec![],
    };
    let world = cx.matrix_world;
    let back = world.inverse();
    if objects.is_empty() || m.face_count() == 0 || !back.is_finite() {
        return Ok(Output { mesh, instances: vec![] });
    }
    let (tris, face) = m.triangulate();
    let pos: Vec<Vec3> = m.positions.iter().map(|p| world.transform_point3(*p)).collect();
    let group = group_weights(m, vertex_group);
    let verts = |t: usize| tris[t].map(|c| m.corner_verts[c as usize] as usize);
    let heavy = |t: usize| group.as_ref().map_or(1.0, |g| { let v = verts(t); g[v[0]].max(g[v[1]]).max(g[v[2]]) }).clamp(0.0, 1.0);
    let area: Vec<f32> = (0..tris.len()).into_par_iter().map(|t| {
        let q = verts(t).map(|v| pos[v]);
        let a = (q[1] - q[0]).cross(q[2] - q[0]).length() * 0.5;
        if a.is_finite() && heavy(t) > 0.0 { a } else { 0.0 }
    }).collect();
    let total: f64 = area.iter().map(|a| *a as f64).sum();
    let gap = if distance_min.is_finite() { distance_min.max(0.0) } else { 0.0 };

    // everything up to a density, in the order of appearance
    let dots = |limit: f64| -> Vec<Dot> {
        let mut out: Vec<Dot> = (0..tris.len())
            .into_par_iter()
            .flat_map_iter(|t| {
                let own = mix(*seed as u64 + 1, t as u64);
                let (mut from, area) = (0.0f64, area[t] as f64);
                let mut i = 0;
                std::iter::from_fn(move || {
                    let id = mix(own, i);
                    let mut r = Rng::new(id);
                    from -= (1.0 - r.f32() as f64).ln() / area;
                    i += 1;
                    let (mut u, mut v) = (r.f32(), r.f32());
                    if u + v > 1.0 {
                        (u, v) = (1.0 - u, 1.0 - v);
                    }
                    (from <= limit).then_some(Dot { from: from as f32, tri: t as u32, at: [u, v], seed: id })
                })
                .fuse()
            })
            .filter(|d| {
                let Some(g) = &group else { return true };
                let [a, b, c] = verts(d.tri as usize).map(|v| g[v]);
                Rng::new(mix(d.seed, 1)).f32() < a + (b - a) * d.at[0] + (c - a) * d.at[1]
            })
            .collect();
        out.par_sort_unstable_by(|a, b| a.from.total_cmp(&b.from).then((a.tri, a.seed).cmp(&(b.tri, b.seed))));
        out
    };
    let place = |d: &Dot| {
        let [a, b, c] = verts(d.tri as usize).map(|v| pos[v]);
        a + (b - a) * d.at[0] + (c - a) * d.at[1]
    };
    // the first ones win, later ones too close to them go
    let spread = |list: Vec<Dot>, most: usize| -> Vec<Dot> {
        if gap <= 0.0 {
            let mut list = list;
            list.truncate(most);
            return list;
        }
        let mut cells: QuickMap<(i32, i32, i32), Vec<Vec3>> = Default::default();
        let mut kept = vec![];
        for d in list {
            if kept.len() >= most {
                break;
            }
            let p = place(&d);
            let c = (p / gap).floor().as_ivec3();
            let free = (0..27).all(|i| cells.get(&(c.x + i % 3 - 1, c.y + i / 3 % 3 - 1, c.z + i / 9 - 1)).is_none_or(|l| l.iter().all(|q| q.distance_squared(p) >= gap * gap)));
            if free {
                cells.entry((c.x, c.y, c.z)).or_default().push(p);
                kept.push(d);
            }
        }
        kept
    };
    const MOST: f64 = 2e7;
    let dots = if total <= 0.0 {
        vec![]
    } else if *count > 0 {
        if *count as f64 > MOST {
            return Err(Error::invalid(format!("scatter: count {count} is too much; use at most {MOST:.0}")));
        }
        // more and more until there are enough, or no more fit
        let full = if gap > 0.0 { 40.0 * total / (gap as f64 * gap as f64) + 1000.0 } else { f64::INFINITY };
        let mut tries = (*count as f64 * 1.3 + 30.0).min(full);
        loop {
            let out = spread(dots(tries / total), *count as usize);
            if out.len() >= *count as usize || tries >= full.min(MOST) {
                break out;
            }
            tries = (tries * 3.0).min(full).min(MOST);
        }
    } else {
        let density = if density.is_finite() { density.max(0.0) as f64 } else { 0.0 };
        if density * total > MOST {
            return Err(Error::invalid(format!("scatter: density {density} would make {:.0} copies on {total:.1} square metres; use {:.3} or less, or `count`", density * total, MOST / total)));
        }
        spread(dots(density), usize::MAX)
    };

    let smooth = !m.face_smooth.is_empty();
    let vn = if smooth { m.vert_normals() } else { vec![] };
    // normals turn with the inverse transpose
    let turn = Mat3::from(back.matrix3).transpose();
    let (lo, hi) = (scale_min.min(*scale_max), scale_max.max(*scale_min));
    let instances = dots
        .into_par_iter()
        .map(|d| {
            let mut r = Rng::new(mix(d.seed, 2));
            let v = verts(d.tri as usize);
            let f = face[d.tri as usize] as usize;
            let flat = || { let [a, b, c] = v.map(|v| m.positions[v]); (b - a).cross(c - a) };
            let n = if smooth && m.is_smooth(f) { vn[v[0]] * (1.0 - d.at[0] - d.at[1]) + vn[v[1]] * d.at[0] + vn[v[2]] * d.at[1] } else { flat() };
            let n = (turn * n).normalize_or(Vec3::Z);
            let up = Quat::IDENTITY.slerp(Quat::from_rotation_arc(Vec3::Z, n), align_to_normal.clamp(0.0, 1.0));
            // always the same amount of random numbers, so that one setting does not change another
            let (scale, spin, tilt, towards, which, random) = (r.f32(), r.f32(), r.f32(), r.f32() * std::f32::consts::TAU, r.index(objects.len()), r.f32());
            let turn = up * Quat::from_axis_angle(vec3(towards.cos(), towards.sin(), 0.0), tilt * random_tilt) * Quat::from_rotation_z(spin * random_rotation);
            let at = place(&d) + up * Vec3::Z * *offset;
            (objects[which].clone(), back * Affine3A::from_scale_rotation_translation(Vec3::splat(lo + (hi - lo) * scale), turn, at), random)
        })
        .collect();
    Ok(Output { mesh, instances })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::prim;

    struct Two;
    impl Resolver for Two {
        fn matrix_world(&self, _: &str) -> Option<Affine3A> { None }
        fn mesh(&self, _: &str) -> Option<Arc<Mesh>> { None }
        fn curve(&self, _: &str) -> Option<Arc<Curve>> { None }
        fn skin_matrices(&self, _: &str) -> Option<Arc<IndexMap<String, Affine3A>>> { None }
        fn image(&self, _: &str) -> Option<Arc<Image>> { None }
        fn collection_objects(&self, _: &str) -> Vec<String> { vec!["Tree".into(), "Bush".into()] }
    }
    fn run(m: &Mesh, settings: Value, world: Affine3A) -> Output {
        let mut s = settings;
        s["type"] = "SCATTER".into();
        let m = Arc::new(m.clone());
        let cx = ModifierContext { frame: 1.0, fps: 24.0, render: false, matrix_world: world, scene: &Two };
        apply(&m, &serde::Deserialize::deserialize(&s).unwrap(), &cx).unwrap()
    }
    fn at(o: &Output) -> Vec<Vec3> {
        o.instances.iter().map(|i| i.1.translation.into()).collect()
    }
    #[test]
    fn density_and_stability() {
        let id = Affine3A::IDENTITY;
        let g = prim("grid");
        let a = run(&g, json!({"object": "Tree", "density": 250.0}), id);
        assert!((900..1100).contains(&a.instances.len()), "{}", a.instances.len());
        let b = run(&g, json!({"object": "Tree", "density": 300.0}), id);
        assert!(b.instances.len() > a.instances.len());
        assert!(a.instances.iter().all(|i| b.instances.contains(i)), "more density keeps what was there");
        assert_ne!(at(&a), at(&run(&g, json!({"object": "Tree", "density": 250.0, "seed": 1}), id)));
        // twice as large means four times as many, and the copies do not grow
        let big = run(&g, json!({"object": "Tree", "density": 250.0}), Affine3A::from_scale(Vec3::splat(2.0)));
        assert!((3700..4300).contains(&big.instances.len()));
        let real = Affine3A::from_scale(Vec3::splat(2.0)) * big.instances[7].1;
        assert!((real.transform_vector3(Vec3::X).length() - 1.0).abs() < 1e-5);
        assert!(b.instances.iter().all(|i| (0.0..1.0).contains(&i.2)));
    }
    #[test]
    fn count_and_distance() {
        let s = prim("uv_sphere");
        let id = Affine3A::IDENTITY;
        let few = run(&s, json!({"object": "Tree", "count": 77, "distance_min": 0.2}), id);
        let more = run(&s, json!({"object": "Tree", "count": 120, "distance_min": 0.2}), id);
        assert_eq!((few.instances.len(), more.instances.len()), (77, 120));
        assert_eq!(few.instances[..], more.instances[..77]);
        let p = at(&more);
        assert!((0..p.len()).all(|i| (0..i).all(|j| p[i].distance(p[j]) >= 0.2)));
        // no more fit
        let full = run(&s, json!({"object": "Tree", "count": 100000, "distance_min": 0.2}), id).instances.len();
        assert!((190..400).contains(&full), "{full}");
        // they stand upright on the surface
        for (i, p) in few.instances.iter().zip(at(&few)) {
            assert!(i.1.transform_vector3(Vec3::Z).dot(p.normalize()) > 0.98);
        }
        let up = run(&s, json!({"object": "Tree", "count": 50, "align_to_normal": 0.0, "random_rotation": 0.0, "offset": 0.5, "scale_min": 0.5, "scale_max": 2.0}), id);
        assert!(up.instances.iter().all(|i| { let x = i.1.transform_vector3(Vec3::X); x.normalize().distance(Vec3::X) < 1e-4 && (0.5..2.0).contains(&x.length()) }));
        assert!(at(&up).iter().any(|p| p.z > 1.0));
    }
    #[test]
    fn groups_collections_and_odd_input() {
        let mut g = prim("grid");
        let id = Affine3A::IDENTITY;
        g.vertex_groups = vec!["right".into()];
        g.deform = Deform::from_rows(&g.positions.iter().map(|p| vec![VertWeight { group: 0, weight: (p.x > 0.0) as u32 as f32 }]).collect::<Vec<_>>());
        let r = run(&g, json!({"collection": "Garden", "density": 100.0, "vertex_group": "right", "show_surface": false}), id);
        assert!(r.instances.len() > 100 && at(&r).iter().all(|p| p.x > 0.0) && r.mesh.vert_count() == 0);
        assert!(["Tree", "Bush"].iter().all(|n| r.instances.iter().filter(|i| i.0 == *n).count() > 50));
        assert!(run(&g, json!({"density": 100.0}), id).instances.is_empty());
        assert!(run(&g, json!({"object": "Tree", "density": 10.0}), Affine3A::from_scale(Vec3::ZERO)).instances.is_empty());
        assert!(run(&Mesh::default(), json!({"object": "Tree"}), id).instances.is_empty());
        let cx = ModifierContext { frame: 1.0, fps: 24.0, render: false, matrix_world: id, scene: &Two };
        let much = Modifier::new(serde_json::from_value(json!({"type": "SCATTER", "object": "Tree", "density": 1e12})).unwrap());
        assert!(apply(&Arc::new(g), &much, &cx).is_err());
    }
}
