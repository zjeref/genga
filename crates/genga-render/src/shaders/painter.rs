//! What a material looks like at single places, worked out on the processor by the same programs that
//! pictures are made with: for baking to textures.

use super::*;
use genga_kernel::shade::Probe;

/// The object that a place belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub to_world: Affine3A,
    pub to_object: Affine3A,
    /// box around its mesh, object space
    pub bounds: Aabb,
    pub color: [f32; 4],
    pub random: f32,
    pub pass_index: i32,
}
impl Body {
    pub fn of(i: &EvalInstance) -> Body {
        Body { to_world: i.transform, to_object: i.transform.inverse(), bounds: i.mesh.bounds, color: i.color, random: i.random, pass_index: i.pass_index }
    }
}
/// A place on a surface, world space.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub position: Vec3,
    pub normal: Vec3,
    pub geo_normal: Vec3,
    pub uv: Vec2,
    /// how U and V grow over the surface, per metre
    pub grad: [Vec3; 2],
    pub color: Vec4,
    /// size of the texture pixel, metres
    pub width: f32,
    /// 0..1, picks one side of a Mix Shader
    pub pick: f32,
    /// 0..1 per loose piece
    pub island: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct Skin {
    pub color: Vec3,
    pub roughness: f32,
    pub metallic: f32,
    /// after bump and normal maps
    pub normal: Vec3,
    pub emission: Vec3,
    pub alpha: f32,
}
/// How open a place is: (position, direction, distance, rays) -> 0..1.
pub type Openness<'a> = &'a dyn Fn(Vec3, Vec3, f32, u32) -> f32;
struct Eyes<'a>(Openness<'a>);
impl Probe for Eyes<'_> {
    unsafe fn openness(&self, p: V3, n: V3, distance: f32, samples: u32, _: V2, _: u32) -> f32 {
        (self.0)(vec3(p.x, p.y, p.z), vec3(n.x, n.y, n.z), distance, samples)
    }
}
fn v(a: Vec3) -> V3 {
    v3(a.x, a.y, a.z)
}
fn back(a: V3) -> Vec3 {
    vec3(a.x, a.y, a.z)
}
fn rows(a: &Affine3A) -> M34 {
    let (m, t) = (a.matrix3.transpose(), a.translation);
    let row = |r: Vec3A, t: f32| v4(r.x, r.y, r.z, t);
    M34 { r: [row(m.x_axis, t.x), row(m.y_axis, t.y), row(m.z_axis, t.z)] }
}

pub struct Painter {
    set: ShaderSet,
    names: Vec<String>,
    time: f32,
    frame: f32,
    pub warnings: Vec<String>,
}
impl Painter {
    pub fn new(scene: &EvalScene) -> Painter {
        let mut set = ShaderSet::default();
        let warnings = set.update(scene);
        Painter { set, names: scene.materials.keys().cloned().collect(), time: scene.time, frame: scene.frame, warnings }
    }
    /// Number of a material, for [`Eye::look`]; the default material when it is not there.
    pub fn find(&self, name: Option<&str>) -> usize {
        name.and_then(|n| self.names.iter().position(|m| m == n)).unwrap_or(self.names.len())
    }
    pub fn eye(&self) -> Eye<'_> {
        Eye { host: self.set.on_host(), of: self }
    }
}
pub struct Eye<'a> {
    host: HostPrograms<'a>,
    of: &'a Painter,
}
unsafe impl Sync for Eye<'_> {}
impl Eye<'_> {
    pub fn look(&self, material: usize, at: &Place, body: &Body, open: Openness) -> Skin {
        let q = body.to_object.transform_point3(at.position);
        let size = body.bounds.size();
        let inv = Vec3::select(size.cmpgt(Vec3::ZERO), size.recip(), Vec3::ZERO);
        let to_object = rows(&body.to_object);
        let on = (body.to_world.matrix3.transpose() * at.normal).normalize_or(at.normal);
        let tangent = at.grad[0].reject_from_normalized(at.normal).normalize_or(Vec3::ZERO);
        let sign = if at.normal.cross(tangent).dot(at.grad[1]) < 0.0 { -1.0 } else { 1.0 };
        let input = ShadeInput {
            position: v(at.position),
            normal: v(at.normal),
            geo_normal: v(at.geo_normal),
            incoming: v(at.normal),
            tangent: v(tangent),
            tangent_sign: sign,
            uv: v2(at.uv.x, at.uv.y),
            color: v4(at.color.x, at.color.y, at.color.z, at.color.w),
            object_position: v(q),
            object_normal: v(on),
            generated: v((q - body.bounds.min) * inv),
            generated_scale: v(inv),
            footprint: at.width,
            footprint_uv: at.width * at.grad[0].length().max(at.grad[1].length()),
            grad_u: v(at.grad[0]),
            grad_v: v(at.grad[1]),
            object_to_world: rows(&body.to_world),
            world_to_object: to_object,
            object_color: v4(body.color[0], body.color[1], body.color[2], body.color[3]),
            object_random: body.random,
            object_index: body.pass_index as f32,
            material_index: material as f32,
            random_per_island: at.island,
            time: self.of.time,
            frame: self.of.frame,
            rnd: v2(at.pick, at.pick),
            ..ShadeInput::NEUTRAL
        };
        let info = &self.of.set.materials[material.min(self.of.set.materials.len() - 1)];
        let c = unsafe { svm::surface(&self.host.programs(), info.start, &input, &Eyes(open)) };
        Skin { color: back(c.color), roughness: c.roughness, metallic: c.metallic, normal: back(c.normal), emission: back(c.emission), alpha: c.alpha }
    }
}
