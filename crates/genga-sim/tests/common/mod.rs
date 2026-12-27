#![allow(dead_code)]
use genga_core::*;
use genga_sim::*;
use std::sync::Arc;

pub const T: SimTime = SimTime { frame_start: 1.0, fps: 24.0, gravity: Vec3::new(0.0, 0.0, -9.81) };

pub fn mesh(name: &str) -> Arc<RenderMesh> {
    RenderMesh::from_mesh(&Primitive::from_name(name).unwrap().build()).shared()
}
pub fn at(x: f32, y: f32, z: f32) -> Affine3A {
    Affine3A::from_translation(vec3(x, y, z))
}
pub fn scaled(x: f32, y: f32, z: f32, s: Vec3) -> Affine3A {
    Affine3A::from_scale_rotation_translation(s, Quat::IDENTITY, vec3(x, y, z))
}
pub fn body(name: &str, mesh: &Arc<RenderMesh>, transform: Affine3A, f: impl FnOnce(&mut RigidBody)) -> BodyInput {
    let mut settings = RigidBody { linear_damping: 0.0, angular_damping: 0.0, ..Default::default() };
    f(&mut settings);
    BodyInput { object: name.into(), settings, mesh: mesh.clone(), transform }
}
/// The primitives are 2 m big: a floor of 100 x 100 m with its top at z = 0.
pub fn floor(f: impl FnOnce(&mut RigidBody)) -> BodyInput {
    body("floor", &mesh("cube"), scaled(0.0, 0.0, -1.0, vec3(50.0, 50.0, 1.0)), |s| {
        s.kind = RigidBodyKind::Passive;
        s.collision_shape = CollisionShape::Box;
        f(s)
    })
}
pub struct Rig {
    pub cache: RigidCache,
    pub bodies: Box<dyn Fn(f32) -> Vec<BodyInput>>,
    pub fields: Vec<FieldInput>,
    pub t: SimTime,
}
impl Rig {
    pub fn new(b: Vec<BodyInput>) -> Rig {
        Rig { cache: RigidCache::default(), bodies: Box::new(move |_| b.clone()), fields: vec![], t: T }
    }
    pub fn at(&mut self, frame: f32) -> Arc<IndexMap<Arc<str>, Affine3A>> {
        let f = self.fields.clone();
        self.cache.transforms(1, self.t, frame, &mut |k| (self.bodies)(k), &mut |_| f.clone())
    }
    pub fn pos(&mut self, frame: f32, name: &str) -> Vec3 {
        self.at(frame)[name].translation.into()
    }
}
