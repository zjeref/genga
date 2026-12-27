//! The result of evaluating a [`Doc`] at one frame: what renderers, exporters and the viewport read.
//! Built by `genga-eval`. Unchanged parts keep the same `Arc`s from frame to frame, so a consumer can
//! tell what to re-upload with `Arc::ptr_eq`, and `RenderMesh::topology` tells it whether a changed
//! mesh only moved.

use crate::*;
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct EvalScene {
    pub frame: f32,
    /// seconds since frame_start
    pub time: f32,
    /// scene settings with animation applied
    pub scene: Arc<Scene>,
    /// everything drawable: one entry per object, per collection instance, per scattered copy, per particle
    pub instances: Vec<EvalInstance>,
    pub lights: Vec<EvalLight>,
    pub camera: Option<EvalCamera>,
    pub world: Option<Arc<World>>,
    /// materials in use, animation applied
    pub materials: IndexMap<String, Arc<Material>>,
    pub images: IndexMap<String, Arc<Image>>,
    pub node_groups: IndexMap<String, Arc<NodeGroup>>,
    /// folder that relative image paths start from
    pub base_dir: std::path::PathBuf,
    /// every object, drawable or not
    pub objects: IndexMap<String, EvalObject>,
}

#[derive(Clone, Debug)]
pub struct EvalInstance {
    /// the object it belongs to (for a particle or scattered copy: the emitter)
    pub object: Arc<str>,
    pub mesh: Arc<RenderMesh>,
    pub transform: Affine3A,
    /// where it was one frame earlier, for motion vectors
    pub prev_transform: Affine3A,
    /// `None` = the same shape as `mesh`; otherwise same topology
    pub prev_mesh: Option<Arc<RenderMesh>>,
    /// material name per slot
    pub materials: Arc<[Option<String>]>,
    pub visibility: Visibility,
    pub color: [f32; 4],
    /// 0..1, fixed per instance
    pub random: f32,
    pub pass_index: i32,
    pub display_type: DisplayType,
    /// particle age 0..1, or -1
    pub particle_age: f32,
}

/// Which rays see an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Visibility(pub u8);
impl Visibility {
    pub const CAMERA: u8 = 1;
    pub const DIFFUSE: u8 = 2;
    pub const GLOSSY: u8 = 4;
    pub const TRANSMISSION: u8 = 8;
    pub const SHADOW: u8 = 16;
    pub const SHADOW_CATCHER: u8 = 32;
    pub const HOLDOUT: u8 = 64;
    /// normal object
    pub const ALL: Visibility = Visibility(31);
    pub fn of(o: &Object) -> Self {
        let f = |b: bool, v: u8| if b { v } else { 0 };
        Visibility(
            f(o.visible_camera, 1) | f(o.visible_diffuse, 2) | f(o.visible_glossy, 4) | f(o.visible_transmission, 8) | f(o.visible_shadow, 16) | f(o.is_shadow_catcher, 32) | f(o.is_holdout, 64),
        )
    }
    pub fn has(self, bits: u8) -> bool {
        self.0 & bits == bits
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EvalLight {
    pub object: Arc<str>,
    pub light: Arc<Light>,
    /// shines along local -Z
    pub transform: Affine3A,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EvalCamera {
    pub object: Arc<str>,
    pub camera: Arc<Camera>,
    pub transform: Affine3A,
    pub prev_transform: Affine3A,
    /// `dof.focus_object` resolved to metres in front of the camera
    pub focus_distance: f32,
}

#[derive(Clone, Debug, Default)]
pub struct EvalObject {
    pub matrix_world: Affine3A,
    /// after hide flags and hidden collections
    pub visible: bool,
    /// geometry after modifiers (polygons), in object space
    pub mesh: Option<Arc<Mesh>>,
    pub render_mesh: Option<Arc<RenderMesh>>,
    /// armatures: per bone, in the armature's `bones` order, bone space -> armature space, posed
    pub bones: Arc<[Affine3A]>,
}

impl EvalScene {
    /// World-space box around everything drawable (infinite-ish helpers excluded by the caller).
    pub fn bounds(&self) -> Aabb {
        self.instances.iter().filter(|i| i.visibility.0 & Visibility::CAMERA != 0).fold(Aabb::EMPTY, |b, i| b.union(&i.mesh.bounds.transformed(&i.transform)))
    }
    pub fn bounds_of(&self, object: &str) -> Aabb {
        self.instances.iter().filter(|i| &*i.object == object).fold(Aabb::EMPTY, |b, i| b.union(&i.mesh.bounds.transformed(&i.transform)))
    }
    pub fn tri_count(&self) -> usize {
        self.instances.iter().map(|i| i.mesh.tri_count()).sum()
    }
}
impl EvalCamera {
    pub fn position(&self) -> Vec3 {
        self.transform.translation.into()
    }
    /// World -> camera (looking down -Z).
    pub fn view(&self) -> Mat4 {
        let (_, r, t) = self.transform.to_scale_rotation_translation();
        Mat4::from_rotation_translation(r, t).inverse()
    }
    /// Camera -> clip, depth 0..1 (wgpu convention).
    pub fn projection(&self, width: u32, height: u32) -> Mat4 {
        let c = &self.camera;
        let h = c.half_extent(width, height);
        let longest = h.x.max(h.y) * 2.0;
        let (sx, sy) = (c.shift_x * longest, c.shift_y * longest);
        if c.kind == CameraKind::Ortho {
            let (n, f) = (c.clip_start, c.clip_end.max(c.clip_start + 1e-3));
            Mat4::from_cols(
                vec4(1.0 / h.x, 0.0, 0.0, 0.0),
                vec4(0.0, 1.0 / h.y, 0.0, 0.0),
                vec4(0.0, 0.0, 1.0 / (n - f), 0.0),
                vec4(-sx / h.x, -sy / h.y, n / (n - f), 1.0),
            )
        } else {
            let n = c.clip_start.max(1e-4);
            let f = c.clip_end.max(n * 1.001);
            let (l, r, b, t) = ((sx - h.x) * n, (sx + h.x) * n, (sy - h.y) * n, (sy + h.y) * n);
            Mat4::from_cols(
                vec4(2.0 * n / (r - l), 0.0, 0.0, 0.0),
                vec4(0.0, 2.0 * n / (t - b), 0.0, 0.0),
                vec4((r + l) / (r - l), (t + b) / (t - b), f / (n - f), -1.0),
                vec4(0.0, 0.0, n * f / (n - f), 0.0),
            )
        }
    }
    /// World point -> (x, y) in 0..1 from the bottom left, plus metres in front of the camera.
    pub fn project(&self, p: Vec3, width: u32, height: u32) -> Vec3 {
        let v = self.view().transform_point3(p);
        let c = self.projection(width, height) * v.extend(1.0);
        vec3(c.x / c.w * 0.5 + 0.5, c.y / c.w * 0.5 + 0.5, -v.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_puts_the_middle_in_the_middle() {
        for kind in [CameraKind::Persp, CameraKind::Ortho] {
            let c = EvalCamera {
                object: "c".into(),
                camera: Arc::new(Camera { kind, ..Default::default() }),
                transform: Affine3A::from_rotation_translation(look_rotation(vec3(0.0, 5.0, 0.0)), vec3(0.0, -5.0, 1.0)),
                prev_transform: Affine3A::IDENTITY,
                focus_distance: 5.0,
            };
            let p = c.project(vec3(0.0, 0.0, 1.0), 1920, 1080);
            assert!(p.abs_diff_eq(vec3(0.5, 0.5, 5.0), 1e-4), "{p}");
            assert!(c.project(vec3(1.0, 0.0, 1.0), 1920, 1080).x > 0.5, "+X is right when looking along +Y");
            assert!(c.project(vec3(0.0, 0.0, 2.0), 1920, 1080).y > 0.5);
        }
        // edge of a 50 mm view at distance 5 is 5 * 18/50
        let c = Camera::default();
        assert!((c.half_extent(1920, 1080).x * 5.0 - 1.8).abs() < 1e-4);
    }
}
