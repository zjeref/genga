//! A small evaluator for the physics operators: whole scenes with bodies, cloth and particles, without
//! the rest of the animation system.
#![allow(dead_code)]
use genga_core::*;
use genga_ops::Session;
use genga_sim::*;
use std::{collections::HashMap, sync::Arc};

pub struct Drawn {
    pub object: String,
    pub mesh: Arc<Mesh>,
    pub place: Affine3A,
    pub color: [f32; 3],
    pub particle: bool,
}
#[derive(Default)]
pub struct Mini {
    rigid: RigidCache,
    cloth: HashMap<String, ClothCache>,
    particles: HashMap<(String, usize), ParticleCache>,
    render: HashMap<String, Arc<RenderMesh>>,
}
/// Location keys only.
fn place(d: &Doc, n: &str, f: f32) -> Affine3A {
    let mut o = (*d.objects[n]).clone();
    if let Some(a) = o.animation.action.as_ref().and_then(|a| d.actions.get(a)) {
        for i in 0..3 {
            if let Some(c) = a.curve("location", i) {
                o.location[i as usize] = c.eval(f);
            }
        }
    }
    Affine3A::from_mat4(o.matrix_basis())
}
pub fn color_of(d: &Doc, name: Option<&str>) -> [f32; 3] {
    name.and_then(|n| d.materials.get(n)).and_then(|m| m.diffuse_color).map_or([0.55, 0.55, 0.58], |c| [c[0], c[1], c[2]])
}
impl Mini {
    fn shape(&mut self, d: &Doc, n: &str) -> Option<Arc<RenderMesh>> {
        if let Some(m) = self.render.get(n) {
            return Some(m.clone());
        }
        let m = RenderMesh::from_mesh(d.mesh_of(n).ok()?).shared();
        self.render.insert(n.into(), m.clone());
        Some(m)
    }
    pub fn particles(&mut self, s: &Session, n: &str, k: usize, f: f32) -> Arc<Vec<Particle>> {
        let d = &s.doc;
        let set = d.objects[n].particle_systems[k].clone();
        let (fields, colliders) = (fields(d), self.colliders(d, n));
        let mesh = d.mesh_of(n).unwrap().clone();
        let c = self.particles.entry((n.into(), k)).or_default();
        let p = c.particles(1, time(d), &set, f, &mut |f| EmitterInput { mesh: mesh.clone(), transform: place(d, n, f), colliders: if set.collide { colliders.clone() } else { vec![] }, fields: fields.clone() });
        assert!(c.warnings().is_empty(), "{n}: {:?}", c.warnings());
        p
    }
    fn colliders(&mut self, d: &Doc, not: &str) -> Vec<ColliderInput> {
        let names: Vec<String> = d.objects.keys().filter(|n| *n != not).cloned().collect();
        names.iter().filter_map(|n| {
            let o = &d.objects[n];
            let c = o.modifiers.iter().find_map(|m| if let ModifierKind::Collision { thickness, friction } = m.kind { Some((thickness, friction)) } else { None });
            let c = c.or(o.rigid_body.as_ref().filter(|b| b.kind == RigidBodyKind::Passive).map(|b| (0.02, b.friction)))?;
            Some(ColliderInput { mesh: self.shape(d, n)?, transform: place(d, n, 1.0), thickness: c.0, friction: c.1 })
        }).collect()
    }
    /// Everything that would be drawn at a frame.
    pub fn frame(&mut self, s: &Session, f: f32) -> Vec<Drawn> {
        let d = &s.doc;
        let t = time(d);
        let mut out = vec![];
        let bodies: Vec<BodyInput> = d.objects.iter().filter_map(|(n, o)| Some(BodyInput { object: n.as_str().into(), settings: o.rigid_body.clone()?, mesh: self.shape(d, n)?, transform: place(d, n, 1.0) })).collect();
        let moved = if bodies.is_empty() { Default::default() } else { self.rigid.transforms(1, t, f, &mut |_| bodies.clone(), &mut |_| fields(d)) };
        for (n, o) in &d.objects {
            let Ok(mesh) = d.mesh_of(n) else { continue };
            let here = moved.get(n.as_str()).copied().unwrap_or_else(|| place(d, n, f));
            let slot = o.materials.iter().flatten().next().or(mesh.materials.iter().flatten().next());
            let color = color_of(d, slot.map(|s| &**s));
            let cloth = o.modifiers.iter().find_map(|m| if let ModifierKind::Cloth(c) = &m.kind { Some(c.clone()) } else { None });
            let mut mesh = mesh.clone();
            if let Some(c) = cloth {
                let (fields, colliders) = (fields(d), self.colliders(d, n));
                let cache = self.cloth.entry(n.clone()).or_default();
                let m = mesh.clone();
                let p = cache.positions(1, t, &c, f, &mut |_| ClothInput { mesh: m.clone(), transform: here, colliders: colliders.clone(), fields: fields.clone() });
                assert!(cache.warnings().is_empty(), "{n}: {:?}", cache.warnings());
                let mut x = (*mesh).clone();
                x.positions = p.to_vec().into();
                x.touch();
                mesh = Arc::new(x);
            }
            if !o.hide_render && mesh.face_count() > 0 {
                out.push(Drawn { object: n.clone(), mesh, place: here, color, particle: false });
            }
            for k in 0..o.particle_systems.len() {
                let p = &o.particle_systems[k];
                let (shape, scale, own) = match &p.instance_object {
                    Some(i) => (d.mesh_of(i).unwrap().clone(), d.objects[i].scale, d.mesh_of(i).unwrap().materials.first().cloned().flatten()),
                    None => (Arc::new(match p.shape { ParticleShape::Petal => Primitive::Circle { vertices: 7, radius: 0.5, fill: true }, _ => Primitive::IcoSphere { subdivisions: 1, radius: 0.5 } }.build()), Vec3::ONE, None),
                };
                let name = p.material.clone().or(own);
                let base = color_of(d, name.as_deref());
                // mixed colours come from a ramp in the material
                let ramp: Vec<[f32; 3]> = name.and_then(|m| d.materials.get(&m).cloned()).and_then(|m| {
                    let r = m.node_tree.nodes.get("Colors")?.props.get("color_ramp")?["elements"].as_array()?.iter().map(|e| { let c = color::parse_color(&e["color"]).unwrap(); [c[0], c[1], c[2]] }).collect();
                    Some(r)
                }).unwrap_or(vec![base]);
                let streak = p.shape == ParticleShape::Streak && p.instance_object.is_none();
                for a in self.particles(s, n, k, f).iter() {
                    let place = if streak {
                        let long = a.size.max(a.velocity.length() / t.fps);
                        Affine3A::from_scale_rotation_translation(vec3(a.size * 0.12, long, a.size * 0.12), Quat::from_rotation_arc(Vec3::Y, a.velocity.normalize_or(Vec3::Z)), a.position)
                    } else {
                        Affine3A::from_scale_rotation_translation(scale * a.size, a.rotation, a.position)
                    };
                    out.push(Drawn { object: n.clone(), mesh: shape.clone(), place, color: ramp[(a.random * ramp.len() as f32) as usize % ramp.len()], particle: true });
                }
            }
        }
        out
    }
}
pub fn time(d: &Doc) -> SimTime {
    SimTime { frame_start: d.scene.frame_start as f32, fps: d.scene.fps, gravity: d.scene.gravity }
}
pub fn fields(d: &Doc) -> Vec<FieldInput> {
    d.objects.iter().filter_map(|(n, o)| Some(FieldInput { field: o.force_field.clone()?, transform: place(d, n, 1.0) })).collect()
}
