//! Plants, birds, snakes, fish and spiders: chains of bones along the middle of whatever sticks out. Only the
//! shape of the mesh is used.

use crate::{beast::*, rig};
use genga_core::glam::FloatExt;
use genga_core::*;
use genga_geo::{bvh::MeshBvh, limbs::*};

/// Places that may be given in `points`: plants the first bend of the stem, the others head and tail.
pub const NAMES: &[&str] = &["stem", "top", "head", "tail"];

struct Shape {
    f: Flesh,
    place: Affine3A,
    size: Vec3,
    m: Maker,
}
impl Shape {
    /// The model with its middle over the origin.
    fn new(whole: &Mesh) -> Result<Shape> {
        let b = whole.bounds();
        let place = Affine3A::from_translation(b.center().with_z(b.min.z));
        let at: Vec<Vec3> = whole.positions.iter().map(|p| *p - Vec3::from(place.translation)).collect();
        let tris: Vec<[u32; 3]> = whole.triangulate().0.iter().map(|t| t.map(|c| whole.corner_verts[c as usize])).collect();
        let mesh = Mesh::from_polygons(at.clone(), &tris, &[])?;
        let size = b.size().max(Vec3::splat(1e-5));
        let mut m = Maker { a: Armature::default() };
        m.bone("root", "", Vec3::ZERO, Vec3::Z * 0.1 * size.max_element());
        m.a.bones[0].use_deform = false;
        Ok(Shape { f: Flesh { skin: Skin::new(&at, &tris), bvh: MeshBvh::new(&mesh), height: size.z }, place, size, m })
    }
    fn done(self, warnings: Vec<String>) -> rig::Rig {
        rig::Rig { armature: self.m.a, place: self.place, height: self.size.z, fingers: [false; 2], warnings }
    }
    /// The middle and the reach of everything between two heights.
    fn layer(&self, a: f32, b: f32) -> Option<(Vec3, f32)> {
        let p: Vec<Vec3> = self.f.skin.at.iter().copied().filter(|p| (a..b).contains(&p.z)).collect();
        if p.is_empty() { return None; }
        let c = Aabb::from_points(&p).center();
        let mut r: Vec<f32> = p.iter().map(|p| p.with_z(0.0).distance(c.with_z(0.0))).collect();
        r.sort_by(f32::total_cmp);
        Some((c, r[r.len() * 9 / 10]))
    }
}
fn numbered(name: &str, n: usize) -> Vec<String> {
    (0..n).map(|i| if i == 0 { name.into() } else { format!("{name}{i}") }).collect()
}

/// A stem that sways and branches or large leaves on it; a pot stays where it is.
pub fn plant(whole: &Mesh, known: &[(usize, Vec3)]) -> Result<rig::Rig> {
    let mut s = Shape::new(whole)?;
    let given = |i: usize| known.iter().find(|k| k.0 == i).map(|k| k.1 - Vec3::from(s.place.translation));
    let (h, long) = (s.size.z, s.size.max_element());
    const N: usize = 40;
    let layers: Vec<Option<(Vec3, f32)>> = (0..N).map(|i| s.layer(h * i as f32 / N as f32, h * (i + 1) as f32 / N as f32)).collect();
    let r = |i: usize| layers[i].map_or(0.0, |l| l.1);
    // a waist above something wide at the bottom: a pot
    let waist = (1..N * 6 / 10).min_by(|a, b| r(*a).total_cmp(&r(*b))).unwrap();
    let foot = (0..waist).map(r).fold(0.0f32, f32::max);
    let pot = foot > 1.5 * r(waist) && foot > 0.08 * long;
    let low = given(0).map_or(if pot { h * (waist as f32 + 0.5) / N as f32 } else { 0.0 }, |p| p.z);
    let middle = |z: f32| layers[((z / h * N as f32) as usize).min(N - 1)].map_or(Vec3::Z * z, |l| l.0.with_z(z));
    if pot || low > 0.02 * h {
        s.m.bone("pot", "root", Vec3::ZERO, vec3(0.0, 0.0, low * 0.9));
    }

    // what sticks out: far from the stem and thin
    let start = middle(low + 0.02 * h);
    let step = 0.012 * long;
    let roots: Vec<u32> = s.f.skin.groups(|_| true).iter().map(|g| *g.iter().min_by(|a, b| s.f.skin.at[**a as usize].distance(start).total_cmp(&s.f.skin.at[**b as usize].distance(start))).unwrap()).collect();
    let mut arms: Vec<(Vec<Vec3>, f32)> = vec![];
    for (tip, _) in s.f.skin.tips(&roots, 0.12 * long) {
        let t = s.f.skin.at[tip as usize];
        if t.z < low + 0.05 * h { continue; }
        let l = s.f.skin.follow(&[tip], step, 1.5 * long);
        // a leaf gets wide right behind its tip: that is not where it hangs on the stem
        let k = l.base(((0.14 * long / step) as usize).max(4)).min(l.at.len() - 1);
        let length = l.along()[k];
        let mut g: Vec<f32> = l.girth[1..=k.max(1).min(l.girth.len() - 1)].to_vec();
        g.sort_by(f32::total_cmp);
        let thick = g.get(g.len() / 2).copied().unwrap_or(f32::MAX) / std::f32::consts::PI;
        let base = l.at[k];
        if length > 0.13 * long && thick < 0.75 * length && t.with_z(0.0).distance(middle(t.z).with_z(0.0)) > 0.1 * long {
            let n = if length > 0.3 * long { 3 } else { 2 };
            // the leaf hangs on the stem although the line may end a little before it
            let mut at: Vec<Vec3> = (0..=n).map(|i| l.point(k + 1, 1.0 - i as f32 / n as f32)).collect();
            at[0] = base;
            arms.push((at, length));
        }
    }
    arms.sort_by(|a, b| b.1.total_cmp(&a.1));
    arms.truncate(24);
    // counted from below, around the stem
    arms.sort_by(|a, b| a.0[0].z.total_cmp(&b.0[0].z));

    let mut joints: Vec<f32> = arms.iter().map(|a| a.0[0].z).collect();
    joints.sort_by(f32::total_cmp);
    let crown = h * 0.94;
    let top = given(1).map_or(if arms.len() < 3 { crown } else { joints[joints.len() * 3 / 4].max(low + 0.12 * h) }, |p| p.z);
    let n = (((top - low) / long * 6.0).round() as usize).clamp(2, 5);
    let line: Vec<Vec3> = (0..=n).map(|i| middle(low + (top - low) * i as f32 / n as f32)).collect();
    let stem = numbered("stem", n);
    let up = if s.m.a.bones.contains_key("pot") { "pot" } else { "root" };
    s.m.chain(&stem, up, &line);
    for (i, (at, _)) in arms.iter().enumerate() {
        let from = at[0].z;
        let k = (0..n).find(|k| line[k + 1].z >= from).unwrap_or(n - 1);
        let names: Vec<String> = (0..at.len() - 1).map(|j| if j == 0 { format!("branch{}", i + 1) } else { format!("branch{}_{j}", i + 1) }).collect();
        s.m.chain(&names, &stem[k], at);
    }
    Ok(s.done(vec![]))
}
/// Two legs, two wings, a tail. It looks to -Y.
pub fn bird(whole: &Mesh, known: &[(usize, Vec3)]) -> Result<rig::Rig> {
    let mut s = Shape::new(whole)?;
    let shift = Vec3::from(s.place.translation);
    let given = |i: usize| known.iter().find(|k| k.0 == i).map(|k| k.1 - shift);
    let (size, h) = (s.size, s.size.z);
    let long = size.y.max(h);
    let at = s.f.skin.at.clone();
    let spread = size.x > 1.25 * size.y.min(1.5 * h);
    // the beak is the foremost point that is not a foot or wing
    let slim = |p: &Vec3| p.x.abs() < 0.2 * size.x;
    let beak = given(2).unwrap_or_else(|| at.iter().copied().filter(|p| slim(p) && p.z > 0.45 * h).min_by(|a, b| (a.y - 0.3 * a.z).total_cmp(&(b.y - 0.3 * b.z))).unwrap_or(vec3(0.0, -size.y / 2.0, 0.8 * h)));
    let rear = given(3).unwrap_or_else(|| at.iter().copied().filter(|p| slim(p) && p.z > 0.1 * h).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or(vec3(0.0, size.y / 2.0, 0.4 * h)));
    let inner = |s: &Shape, p: Vec3, d: Vec3| s.f.slice(if s.f.bvh.contains(p) { p } else { s.f.bvh.nearest(p, long).map_or(p, |q| q.position - q.normal * 0.05 * long) }, d);
    let head = inner(&s, beak + vec3(0.0, 0.14 * long, 0.02 * h), Vec3::NEG_Y).center.with_x(0.0);
    let feet: Vec<Vec<u32>> = s.f.skin.groups(|p| p.z < 0.05 * h).into_iter().filter(|g| g.len() > 2).collect();
    let foot = |side: f32| feet.iter().map(|g| (g, Aabb::from_points(&g.iter().map(|v| at[*v as usize]).collect::<Vec<_>>()))).filter(|(_, b)| b.center().x * side > 0.0).max_by_key(|(g, _)| g.len()).map(|(_, b)| b);
    let standing = foot(1.0).is_some() && foot(-1.0).is_some();
    let belly = inner(&s, vec3(0.0, (beak.y + rear.y) * 0.5, if standing { head.z * 0.5 + 0.02 * h } else { h * 0.45 }), (head - rear).normalize_or(Vec3::NEG_Y));
    let hips = belly.center.with_x(0.0).lerp(rear.with_x(0.0), 0.25);
    let neck = belly.center.with_x(0.0).lerp(head, 0.55);
    let chest = hips.lerp(neck, 0.55);
    s.m.chain(&["hips", "spine", "neck"].map(String::from), "root", &[hips, chest, neck, head]);
    s.m.bone("head", "neck", head, beak.with_x(0.0));
    let tail = hips.lerp(rear.with_x(0.0), 0.5);
    s.m.bone("tail", "hips", tail, rear.with_x(0.0));
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let n = |b: &str| format!("{b}.{}", ["L", "R"][k]);
        let shoulder = vec3(side * belly.side.max(0.1 * size.x) * 0.7, chest.y, chest.z + 0.3 * belly.up);
        let line = if spread {
            let tip = at.iter().copied().max_by(|a, b| (a.x * side).total_cmp(&(b.x * side))).unwrap();
            let p = |t: f32| { let q = shoulder.lerp(tip, t); s.f.center(q, tip - shoulder, 0.15 * size.x) };
            [shoulder, p(0.35), p(0.68), tip]
        } else {
            // folded: along the side of the body
            let side_at = |y: f32, z: f32| s.f.bvh.ray(vec3(side * size.x, y, z), Vec3::NEG_X * side, size.x * 1.5).map_or(vec3(side * belly.side, y, z), |q| q.position - q.normal * 0.02 * long);
            let (y, z) = (chest.y.lerp(rear.y, 0.62), hips.z * 0.92);
            [side_at(chest.y, chest.z + 0.1 * belly.up), side_at(chest.y.lerp(y, 0.35), chest.z.lerp(z, 0.35)), side_at(chest.y.lerp(y, 0.7), chest.z.lerp(z, 0.7)), side_at(y, z)]
        };
        s.m.chain(&[n("wing"), n("wing1"), n("wing2")], "spine", &line);
        if let (true, Some(b)) = (standing, foot(side)) {
            let sole = b.center().with_z(0.0);
            let hip = vec3(sole.x * 0.9, hips.y.lerp(sole.y, 0.5), hips.z * 0.85);
            let z = hip.z;
            let knee = vec3(sole.x, hip.y.min(sole.y) - 0.06 * z, 0.55 * z);
            let heel = vec3(sole.x, sole.y + 0.1 * z, 0.16 * z);
            let ball = vec3(sole.x, sole.y.lerp(b.min.y, 0.3), 0.04 * z);
            s.m.bone(&n("thigh"), "hips", hip, knee);
            s.m.bone(&n("shin"), &n("thigh"), knee, heel);
            s.m.bone(&n("foot"), &n("shin"), heel, ball);
            s.m.bone(&n("toes"), &n("foot"), ball, vec3(sole.x, b.min.y, 0.03 * z));
        }
    }
    let w = if standing { vec![] } else { vec!["no two feet touch the ground, so it has no leg bones".to_string()] };
    Ok(s.done(w))
}
/// Many legs: a body with chains to the ground. No legs: a chain from head to tail. It looks to -Y.
pub fn other(whole: &Mesh, known: &[(usize, Vec3)]) -> Result<rig::Rig> {
    let mut s = Shape::new(whole)?;
    let shift = Vec3::from(s.place.translation);
    let given = |i: usize| known.iter().find(|k| k.0 == i).map(|k| k.1 - shift);
    let long = s.size.max_element();
    let step = 0.012 * long;
    let feet: Vec<Vec<u32>> = s.f.skin.groups(|p| p.z < 0.06 * s.size.z).into_iter().filter(|g| g.len() > 2).collect();
    let legs: Vec<Vec<Vec3>> = feet.iter().filter_map(|g| {
        let l = s.f.skin.follow(g, step, 1.2 * long);
        let k = l.base(4).min(l.at.len() - 1);
        let sole = l.at[0].with_z(0.0);
        (l.along()[k] > 0.15 * long).then(|| vec![l.at[k], l.point(k + 1, 0.62), l.point(k + 1, 0.3), sole])
    }).collect();
    if legs.len() >= 5 {
        let hub = legs.iter().map(|l| l[0]).sum::<Vec3>() / legs.len() as f32;
        let r = legs.iter().map(|l| l[0].distance(hub)).fold(0.0f32, f32::max);
        let front = given(2).unwrap_or(hub + Vec3::NEG_Y * r * 1.2);
        s.m.bone("body", "root", hub + Vec3::Y * r * 0.6, hub + Vec3::NEG_Y * r * 0.4);
        s.m.bone("head", "body", hub + Vec3::NEG_Y * r * 0.4, front);
        for (side, end) in [(1.0f32, "L"), (-1.0, "R")] {
            let mut l: Vec<&Vec<Vec3>> = legs.iter().filter(|l| l[3].x * side > 0.0).collect();
            l.sort_by(|a, b| a[3].y.total_cmp(&b[3].y));
            for (i, at) in l.iter().enumerate() {
                let i = i + 1;
                s.m.chain(&[format!("leg{i}.{end}"), format!("leg{i}_1.{end}"), format!("leg{i}_2.{end}")], "body", at);
            }
        }
        return Ok(s.done(vec![]));
    }
    // the two ends that are farthest apart along the skin
    let far = |d: &[f32]| (0..d.len()).filter(|i| d[*i].is_finite()).max_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap_or(0) as u32;
    let big = s.f.skin.groups(|_| true).swap_remove(0);
    let a = given(3).map_or_else(|| far(&s.f.skin.walk(&[big[0]])), |p| s.f.skin.nearest(p));
    let b = given(2).map_or_else(|| far(&s.f.skin.walk(&[a])), |p| s.f.skin.nearest(p));
    // the head looks to -Y
    let (a, b) = if given(2).is_none() && given(3).is_none() && s.f.skin.at[a as usize].y < s.f.skin.at[b as usize].y { (b, a) } else { (a, b) };
    let d = s.f.skin.walk(&[a]);
    let total = d[b as usize];
    const N: usize = 48;
    let mut line = Line { step: total / N as f32, ..Default::default() };
    line.at.push(s.f.skin.at[a as usize]);
    line.girth.push(0.0);
    for i in 1..N {
        if let Some(r) = s.f.skin.rings(&d, total * i as f32 / N as f32).first() {
            line.at.push(r.0);
            line.girth.push(r.1);
        }
    }
    line.at.push(s.f.skin.at[b as usize]);
    line.girth.push(0.0);
    let length = line.along().last().copied().unwrap_or(long);
    let mut g = line.girth.clone();
    g.sort_by(f32::total_cmp);
    let thick = (g[g.len() / 2] / std::f32::consts::PI).max(1e-6);
    let n = ((length / thick).round() as usize).clamp(4, 16);
    let at: Vec<Vec3> = (0..=n).map(|i| line.point(line.at.len(), 1.0 - i as f32 / n as f32)).collect();
    s.m.bone("body", "root", at[1], at[2]);
    s.m.bone("head", "body", at[1], at[0]);
    let mut up = "body".to_string();
    for i in 2..n {
        let name = if i == n - 1 { "tail".into() } else { format!("body{}", i - 1) };
        s.m.bone(&name, &up, at[i], at[i + 1]);
        up = name;
    }
    Ok(s.done(vec![]))
}
