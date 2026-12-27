//! A smooth human body around the preset skeleton, for tests and pictures.

use super::{body::Body, moves::skeleton};
use crate::*;
use genga_core::{preview::*, *};

/// Half thickness of the body at the head and tail of a bone, in heights.
fn radii(role: &str) -> [f32; 2] {
    let n = role.trim_start_matches("left").trim_start_matches("right");
    match n {
        "hips" => [0.068, 0.062],
        "spine" => [0.06, 0.06],
        "chest" => [0.062, 0.068],
        "upperChest" => [0.068, 0.05],
        "neck" => [0.034, 0.03],
        "head" => [0.05, 0.05],
        "UpperLeg" => [0.046, 0.033],
        "LowerLeg" => [0.034, 0.022],
        "Foot" => [0.024, 0.02],
        "Toes" => [0.019, 0.012],
        "Shoulder" => [0.034, 0.036],
        "UpperArm" => [0.032, 0.025],
        "LowerArm" => [0.024, 0.017],
        "Hand" => [0.014, 0.016],
        n if n.contains("Thumb") => [0.0068, 0.0055],
        n if super::armature::is_finger(n) => [0.0046, 0.004],
        _ => [0.0, 0.0],
    }
}
/// The union of rounded bones as one closed mesh with cells of `cell` metres.
pub(super) fn figure(a: &Armature, cell: f32) -> Mesh {
    let height = a.bones.values().map(|b| b.tail.z).fold(0.0, f32::max);
    let mut caps: Vec<(Vec3, Vec3, f32, f32, f32)> = vec![];
    let mut b = Aabb::EMPTY;
    for (role, bone) in &a.humanoid {
        let [r0, r1] = radii(role).map(|r| r * height);
        if r0 == 0.0 {
            continue;
        }
        let bone = &a.bones[bone];
        let (h, mut t) = (bone.head, bone.tail);
        if role == "head" { t.z -= r1 }
        // the trunk is wider than deep; two columns make it so
        let wide = match &**role { "hips" => 0.045, "spine" => 0.035, "chest" => 0.045, "upperChest" => 0.05, "leftHand" | "rightHand" => 0.013, _ => 0.0 } * height;
        let side = if role.ends_with("Hand") { Vec3::Y } else { Vec3::X } * wide;
        let blend = r0.min(r1) * 0.7;
        for s in if wide > 0.0 { vec![-1.0, 0.0, 1.0] } else { vec![0.0] } {
            caps.push((h + side * s, t + side * s, r0, r1, blend));
        }
    }
    for (h, t, r0, r1, _) in &caps {
        let r = Vec3::splat(r0.max(*r1) + cell * 3.0);
        b = b.union(&Aabb::new(h.min(*t) - r, h.max(*t) + r));
    }
    let n = (b.size() / cell).ceil().as_usizevec3() + 1;
    let id = |x: usize, y: usize, z: usize| x + n.x * (y + n.y * z);
    let mut f = vec![1e3f32; n.x * n.y * n.z];
    for (h, t, r0, r1, k) in &caps {
        let d = *t - *h;
        let reach = r0.max(*r1) + cell * 3.0 + k;
        let lo = ((h.min(*t) - reach - b.min) / cell).floor().max(Vec3::ZERO).as_usizevec3();
        let hi = ((h.max(*t) + reach - b.min) / cell).ceil().as_usizevec3().min(n - 1);
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let p = b.min + vec3(x as f32, y as f32, z as f32) * cell;
                    let u = ((p - *h).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                    let v = p.distance(*h + d * u) - (r0 + (r1 - r0) * u);
                    let o = &mut f[id(x, y, z)];
                    // smooth union
                    let m = (k - (*o - v).abs()).max(0.0) / k;
                    *o = o.min(v) - m * m * k * 0.25;
                }
            }
        }
    }
    // surface nets: one vertex in each cell the surface passes, one quad for each crossed edge
    let mut vert = vec![u32::MAX; f.len()];
    let (mut points, mut faces) = (vec![], vec![]);
    for z in 0..n.z - 1 {
        for y in 0..n.y - 1 {
            for x in 0..n.x - 1 {
                let corner = |i: usize| (x + (i & 1), y + (i >> 1 & 1), z + (i >> 2));
                let v: [f32; 8] = std::array::from_fn(|i| { let c = corner(i); f[id(c.0, c.1, c.2)] });
                let (mut sum, mut hits) = (Vec3::ZERO, 0.0);
                for i in 0..8 {
                    for a in [1, 2, 4] {
                        let j = i | a;
                        if j != i && (v[i] < 0.0) != (v[j] < 0.0) {
                            let at = |i: usize| vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
                            sum += at(i).lerp(at(j), v[i] / (v[i] - v[j]));
                            hits += 1.0;
                        }
                    }
                }
                if hits > 0.0 {
                    vert[id(x, y, z)] = points.len() as u32;
                    points.push(b.min + (vec3(x as f32, y as f32, z as f32) + sum / hits) * cell);
                }
            }
        }
    }
    for z in 1..n.z - 1 {
        for y in 1..n.y - 1 {
            for x in 1..n.x - 1 {
                let i = id(x, y, z);
                for (step, u, w) in [(1, n.x, n.x * n.y), (n.x, n.x * n.y, 1), (n.x * n.y, 1, n.x)] {
                    let (p, q) = (f[i], f[i + step]);
                    if (p < 0.0) != (q < 0.0) {
                        let mut quad = vec![vert[i - u - w], vert[i - w], vert[i], vert[i - u]];
                        if p >= 0.0 { quad.reverse() }
                        faces.push(quad);
                    }
                }
            }
        }
    }
    let mut m = Mesh::from_polygons(points, &faces, &[]).unwrap();
    m.set_smooth(true);
    m
}

/// A session with a human skeleton "Rig" and its body "Body", not bound yet.
pub(super) fn person(cell: f32, preset: Value) -> Session {
    let mut s = Session::with(Doc::empty());
    let mut p = json!({ "preset": "human", "name": "Rig" });
    p.as_object_mut().unwrap().extend(preset.as_object().unwrap().clone());
    s.call("armature.add", p).unwrap();
    let ObjectData::Armature(a) = &s.doc.object("Rig").unwrap().data else { unreachable!() };
    let m = figure(s.doc.armature(a).unwrap(), cell);
    s.doc.add_mesh("Body", m);
    s.doc.add_object("Body", Object::new(ObjectData::Mesh("Body".into())));
    s
}
/// Bones as thin wedges, to see where they are.
fn sticks(doc: &Doc, rig: &str, posed: &[Affine3A]) -> Mesh {
    let (a, sk) = skeleton(doc, rig).unwrap();
    let body = Body::new(&a, &sk);
    let (mut points, mut faces) = (vec![], vec![]);
    for (i, m) in posed.iter().enumerate() {
        let l = sk.length(i);
        let r = l * if body.role(i).is_some_and(|r| r.ends_with("Eye")) { 0.3 } else { 0.08 };
        let base = points.len() as u32;
        for p in [vec3(0.0, 0.0, 0.0), vec3(r, l * 0.12, 0.0), vec3(0.0, l * 0.12, r * 2.0), vec3(-r, l * 0.12, 0.0), vec3(0.0, l * 0.12, -r), vec3(0.0, l, 0.0)] {
            points.push(m.transform_point3(p));
        }
        for t in [[0, 2, 1], [0, 3, 2], [0, 4, 3], [0, 1, 4], [5, 1, 2], [5, 2, 3], [5, 3, 4], [5, 4, 1]] {
            faces.push(t.map(|i| i + base).to_vec());
        }
    }
    Mesh::from_polygons(points, &faces, &[]).unwrap()
}
/// Draw all meshes of the scene (and the skeleton beside itself) into a tile of a contact sheet.
pub(super) fn draw(s: &mut Session, p: &mut Picture, tile: [usize; 4], dir: Vec3, centre: Vec3, radius: f32, bones: bool) {
    let e = s.eval();
    let mut own = vec![];
    let mut items = vec![];
    for (n, o) in &e.objects {
        if let Some(m) = &o.mesh {
            items.push(Item { mesh: m, transform: o.matrix_world, color: [0.62, 0.5, 0.42], edges: false });
        } else if bones && !o.bones.is_empty() {
            own.push((sticks(&s.doc, n, &o.bones), o.matrix_world));
        }
    }
    items.extend(own.iter().map(|(m, t)| Item { mesh: m, transform: *t, color: [0.2, 0.75, 0.9], edges: false }));
    let cam = EvalCamera {
        object: "".into(),
        camera: std::sync::Arc::new(Camera { kind: CameraKind::Ortho, ortho_scale: 2.0 * radius * tile[2].max(tile[3]) as f32 / tile[2].min(tile[3]) as f32, clip_start: 0.0, clip_end: 40.0, ..Default::default() }),
        transform: Affine3A::from_rotation_translation(look_rotation(dir), centre - dir.normalize() * 20.0),
        prev_transform: Affine3A::IDENTITY,
        focus_distance: 1.0,
    };
    let vp = cam.projection(tile[2] as u32, tile[3] as u32) * cam.view();
    p.draw(&items, &vp, dir.normalize(), tile);
}
/// Colour faces by the bone that moves them most.
pub(super) fn paint_weights(doc: &mut Doc, mesh: &str) {
    let m = doc.mesh_mut(mesh).unwrap();
    let main: Vec<u32> = (0..m.vert_count()).map(|v| m.deform.of(v).iter().max_by(|a, b| a.weight.total_cmp(&b.weight)).map_or(0, |w| w.group + 1)).collect();
    let mat: Vec<u32> = (0..m.face_count()).map(|f| main[m.face_verts(f)[0] as usize]).collect();
    m.face_material = mat.into();
    m.materials = vec![None; m.vertex_groups.len() + 1];
}
/// Where pictures go: `GENGA_PICTURES`, or nowhere.
pub(super) fn save(p: &Picture, name: &str) {
    if let Ok(dir) = std::env::var("GENGA_PICTURES") {
        p.save(std::path::Path::new(&dir).join(name)).unwrap();
    }
}
