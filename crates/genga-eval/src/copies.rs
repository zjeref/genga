//! What an object draws besides its own geometry: collection instances, scattered copies, particles.

use crate::{
    Quality,
    geometry::Geom,
    once,
    state::{Copies, Copy, Look},
};
use genga_core::*;
use genga_sim::Particle;
use std::sync::{Arc, OnceLock};

const MOST: usize = 5_000_000;

/// Everything object `i` draws besides itself. `particles`: (particle system, its particles).
pub(crate) fn copies(look: Look, i: u32, particles: &[(usize, Arc<Vec<Particle>>)], bad: &mut Vec<String>) -> Option<Arc<Copies>> {
    let doc = look.cx.doc;
    let scatter = |m: &Modifier| matches!(m.kind, ModifierKind::Scatter { .. });
    // animation changes numbers, not whether there is something to copy
    let o = &doc.objects[i as usize];
    if o.instance_collection.is_none() && o.particle_systems.is_empty() && !o.modifiers.iter().any(scatter) {
        return None;
    }
    let o = look.obj(i);
    let mut out = Copies::default();
    let seed = hash(look.cx.g.names[i as usize].as_bytes());
    if let Some(c) = &o.instance_collection {
        let back = Affine3A::from_translation(-doc.collections.get(c).map_or(Vec3::ZERO, |c| c.instance_offset));
        for name in members(doc, c, look.st.quality) {
            let Some(m) = look.index(&name) else { continue };
            add_object(look, m, back * look.xf(m), None, seed, &mut out);
        }
    }
    let scattered = o.modifiers.iter().any(scatter).then(|| look.geom(i)).flatten();
    for (name, place, random) in scattered.into_iter().flat_map(|g| &g.instances) {
        let Some(m) = look.index(name) else { continue };
        add_object(look, m, *place, Some(*random), seed, &mut out);
        if out.items.len() > MOST {
            bad.push(format!("over {MOST} copies; the rest is left out. Lower the density"));
            break;
        }
    }
    for (k, list) in particles {
        if let Some(p) = o.particle_systems.get(*k) {
            add_particles(look, i, p, list, &mut out);
        }
    }
    Some(Arc::new(out))
}

/// Objects drawn by an instance of a collection: its own hiding does not count, that of
/// collections inside it does.
fn members(doc: &Doc, name: &str, q: Quality) -> Vec<String> {
    let (mut out, mut todo, mut seen) = (IndexSet::new(), vec![name], IndexSet::new());
    while let Some(n) = todo.pop() {
        let Some(c) = doc.collections.get(n).filter(|_| seen.insert(n)) else { continue };
        if n != name && if q == Quality::Render { c.hide_render } else { c.hide_viewport } {
            continue;
        }
        out.extend(c.objects.iter().cloned());
        todo.extend(c.children.iter().rev().map(|c| &**c));
    }
    out.into_iter().collect()
}

/// The material of each slot, with the object's own choice first.
pub(crate) fn slots(o: &Object, g: &Geom) -> Arc<[Option<String>]> {
    let n = o.materials.len().max(g.mesh.materials.len());
    (0..n).map(|i| o.material_slot(&g.mesh.materials, i).map(String::from)).collect()
}
/// Does the object draw its own shape?
pub(crate) fn draws_itself(o: &Object, q: Quality) -> bool {
    !o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Scatter { show_surface: false, .. }) && if q == Quality::Render { m.show_render } else { m.show_viewport })
}
pub(crate) fn hidden(o: &Object, q: Quality) -> bool {
    if q == Quality::Render { o.hide_render } else { o.hide_viewport }
}

/// One copy of object `m` with everything it draws. `random`: fixed value from a scatter, else made
/// from names.
fn add_object(look: Look, m: u32, place: Affine3A, random: Option<f32>, seed: u64, out: &mut Copies) {
    let q = look.st.quality;
    let o = look.obj(m);
    // what is scattered is often hidden itself, that is fine; members of collections are not
    if random.is_none() && hidden(o, q) {
        return;
    }
    let name = &look.cx.g.names[m as usize];
    let r = random.unwrap_or_else(|| unit(hash(name.as_bytes()) ^ seed.rotate_left(17)));
    if let Some(g) = look.geom(m).filter(|g| g.render.tri_count() > 0 && draws_itself(o, q)) {
        out.items.push(Copy {
            mesh: g.render.clone(), place, in_world: false, materials: slots(o, g), visibility: Visibility::of(o), color: o.color, random: r, pass_index: o.pass_index, display_type: o.display_type, particle_age: -1.0,
            step: Vec3::ZERO, faces_camera: false,
        });
    }
    if let ObjectData::Light(l) = &o.data {
        out.lights.extend(look.cx.doc.lights.get_index_of(l).map(|l| (look.st.lights[l].clone(), place)));
    }
    if let Some(c) = look.copies(m) {
        let world_to_copy = place * look.xf(m).inverse();
        out.items.extend(c.items.iter().enumerate().take(MOST.saturating_sub(out.items.len())).map(|(k, i)| Copy {
            place: if i.in_world { world_to_copy * i.place } else { place * i.place },
            in_world: false,
            random: unit(hash(&(k as u64).to_le_bytes()) ^ (i.random.to_bits() as u64) << 20 ^ (r.to_bits() as u64)),
            ..i.clone()
        }));
        out.lights.extend(c.lights.iter().map(|(l, p)| (l.clone(), place * *p)));
    }
}

fn add_particles(look: Look, i: u32, p: &ParticleSystem, list: &[Particle], out: &mut Copies) {
    let o = look.obj(i);
    let fps = look.cx.doc.scene.fps.max(1e-3);
    let other = p.instance_object.as_deref().and_then(|n| look.index(n)).and_then(|m| Some((look.obj(m), look.geom(m)?)));
    let (mesh, own_scale, mut materials, base) = match &other {
        Some((m, g)) => (g.render.clone(), m.scale, slots(m, g), *m),
        None => (shape_mesh(p.shape).clone(), Vec3::ONE, vec![o.materials.iter().flatten().next().cloned().or_else(|| look.geom(i).and_then(|g| g.mesh.materials.iter().flatten().next().cloned()))].into(), o),
    };
    if let Some(m) = &p.material {
        materials = vec![Some(m.clone()); materials.len().max(1)].into();
    }
    let room = MOST.saturating_sub(out.items.len());
    out.items.extend(list.iter().take(room).map(|a| {
        let step = a.velocity / fps;
        let place = match (p.shape, &other) {
            (ParticleShape::Streak, None) => {
                let along = a.velocity.try_normalize().unwrap_or(Vec3::Z);
                Affine3A::from_scale_rotation_translation(vec3(a.size * 0.12, a.size.max(step.length()), a.size * 0.12), Quat::from_rotation_arc(Vec3::Y, along), a.position)
            }
            _ => Affine3A::from_scale_rotation_translation(own_scale * a.size, a.rotation, a.position),
        };
        Copy {
            mesh: mesh.clone(), place, in_world: true, materials: materials.clone(), visibility: Visibility::of(base), color: base.color, random: a.random, pass_index: base.pass_index, display_type: o.display_type, particle_age: a.age,
            step, faces_camera: other.is_none() && p.shape == ParticleShape::Billboard,
        }
    }));
}

/// Built-in particle shapes, one metre big.
fn shape_mesh(s: ParticleShape) -> &'static Arc<RenderMesh> {
    static SHAPES: [OnceLock<Arc<RenderMesh>>; 5] = [const { OnceLock::new() }; 5];
    once(&SHAPES[s as usize], || {
        let mut m = match s {
            ParticleShape::Sphere | ParticleShape::Streak => Primitive::IcoSphere { subdivisions: 2, radius: 0.5 }.build(),
            ParticleShape::Cube => Primitive::Cube { size: 1.0 }.build(),
            ParticleShape::Billboard => Primitive::Plane { size: 1.0 }.build(),
            ParticleShape::Petal => petal(),
        };
        m.set_smooth(!matches!(s, ParticleShape::Cube));
        RenderMesh::from_mesh(&m)
    })
}
/// A cupped leaf, pointed at one end and notched at the other like a cherry petal.
fn petal() -> Mesh {
    // half width, height at the edge, height in the middle
    let rows: [(f32, f32, f32); 4] = [(0.16, -0.3, -0.3), (0.31, 0.0, 0.0), (0.32, 0.27, 0.24), (0.17, 0.46, 0.37)];
    let point = |x: f32, y: f32| vec3(x, y, 0.55 * x * x + 0.25 * y * y);
    let mut p = vec![point(0.0, -0.5)];
    let mut faces: Vec<Vec<u32>> = vec![vec![0, 2, 1], vec![0, 1, 3]];
    for (k, (x, edge, middle)) in rows.into_iter().enumerate() {
        p.extend([point(0.0, middle), point(x, edge), point(-x, edge)]);
        if k > 0 {
            let b = k as u32 * 3 + 1;
            let a = b - 3;
            faces.extend([vec![a, a + 1, b + 1, b], vec![a, b, b + 2, a + 2]]);
        }
    }
    let uvs: Vec<Vec2> = faces.iter().flatten().map(|v| p[*v as usize].truncate() + 0.5).collect();
    let mut m = Mesh::from_polygons(p, &faces, &[]).expect("indices are right");
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: uvs.into() }];
    m
}

/// FNV-1a, finished so that all bits are good.
pub(crate) fn hash(b: &[u8]) -> u64 {
    let h = b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
    let h = (h ^ h >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    h ^ h >> 32
}
pub(crate) fn unit(h: u64) -> f32 {
    let h = (h ^ h >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (h >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn built_in_shapes_are_sound() {
        petal().validate().unwrap();
        for s in [ParticleShape::Sphere, ParticleShape::Cube, ParticleShape::Petal, ParticleShape::Billboard, ParticleShape::Streak] {
            let m = shape_mesh(s);
            assert!(m.tri_count() > 0 && m.bounds.size().max_element() <= 1.001, "{s:?} {:?}", m.bounds);
        }
        assert!(shape_mesh(ParticleShape::Petal).normals.iter().all(|n| n.z > 0.0), "one side up");
    }
}
