//! The contract between the integrator and the node evaluator ([`crate::svm`]).

use core::cell::Cell;
use crate::math::*;

/// Everything a node can ask about the point being shaded. World space unless noted.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ShadeInput {
    pub position: V3,
    /// interpolated normal, on the viewer's side
    pub normal: V3,
    /// true triangle normal, on the viewer's side
    pub geo_normal: V3,
    /// unit vector towards where the ray came from
    pub incoming: V3,
    /// along increasing U; zero when there are no UVs
    pub tangent: V3,
    /// -1 or 1: V grows along `normal x tangent * tangent_sign`
    pub tangent_sign: f32,
    pub uv: V2,
    /// vertex colour (white when the mesh has none)
    pub color: V4,
    /// object space
    pub object_position: V3,
    /// object space, on the viewer's side
    pub object_normal: V3,
    /// 0..1 inside the object's bounding box
    pub generated: V3,
    /// width of one pixel (or of the ray's blur) at this point, metres: pick mip levels and bump step
    pub footprint: f32,
    /// the same in UV units
    pub footprint_uv: f32,
    pub barycentric: V2,
    /// how U and V grow over the surface: world-space gradients, UV units per metre (zero without UVs).
    /// Bump needs them to look at a texture a little to the side
    pub grad_u: V3,
    pub grad_v: V3,
    /// 1 / size of the object's bounding box per axis (object space): `generated` per object-space unit
    pub generated_scale: V3,
    /// metres to the nearest edge of the triangle (Wireframe)
    pub edge_distance: f32,
    /// curvature: 0.5 = flat, above = edges sticking out, below = creases. 0.5 when not computed
    pub pointiness: f32,

    pub object_to_world: M34,
    pub world_to_object: M34,
    pub object_color: V4,
    /// 0..1 per instance
    pub object_random: f32,
    pub object_index: f32,
    pub material_index: f32,
    /// 0..1 per connected piece of mesh (0 if not computed)
    pub random_per_island: f32,
    /// 0..1, or -1 when this is not a particle
    pub particle_age: f32,

    /// 1 when the ray hit the back side
    pub backfacing: f32,
    /// `RAY_*` bits
    pub ray: u32,
    /// metres travelled by this ray
    pub ray_length: f32,
    pub ray_depth: f32,
    /// camera space: +X right, +Y up, z = metres in front of the camera
    pub camera_position: V3,
    /// the camera's +X and +Y axes in world space, unit
    pub camera_right: V3,
    pub camera_up: V3,
    /// 0..1 across the picture, from the bottom left
    pub window: V2,
    pub time: f32,
    pub frame: f32,
    /// two uniform random numbers for this hit; a Mix Shader uses the first to pick a side
    pub rnd: V2,
}
impl ShadeInput {
    /// A neutral point at the origin facing up, for tests and constant folding.
    pub const NEUTRAL: ShadeInput = ShadeInput {
        position: V3::ZERO, normal: v3(0.0, 0.0, 1.0), geo_normal: v3(0.0, 0.0, 1.0), incoming: v3(0.0, 0.0, 1.0), tangent: v3(1.0, 0.0, 0.0), tangent_sign: 1.0, uv: v2(0.0, 0.0),
        color: v4(1.0, 1.0, 1.0, 1.0), object_position: V3::ZERO, object_normal: v3(0.0, 0.0, 1.0), generated: V3::ZERO, footprint: 0.0, footprint_uv: 0.0, barycentric: v2(0.0, 0.0),
        grad_u: v3(1.0, 0.0, 0.0), grad_v: v3(0.0, 1.0, 0.0), generated_scale: V3::ONE, edge_distance: 1.0, pointiness: 0.5, object_to_world: M34::IDENTITY, world_to_object: M34::IDENTITY, object_color: v4(1.0, 1.0, 1.0, 1.0), object_random: 0.0, object_index: 0.0, material_index: 0.0, random_per_island: 0.0,
        particle_age: -1.0, backfacing: 0.0, ray: RAY_CAMERA, ray_length: 0.0, ray_depth: 0.0, camera_position: V3::ZERO, camera_right: v3(1.0, 0.0, 0.0), camera_up: v3(0.0, 1.0, 0.0), window: v2(0.5, 0.5), time: 0.0, frame: 0.0, rnd: v2(0.5, 0.5),
    };
}
pub const RAY_CAMERA: u32 = 1;
pub const RAY_SHADOW: u32 = 2;
pub const RAY_DIFFUSE: u32 = 4;
pub const RAY_GLOSSY: u32 = 8;
/// perfectly sharp reflection or refraction
pub const RAY_SINGULAR: u32 = 16;
pub const RAY_REFLECTION: u32 = 32;
pub const RAY_TRANSMISSION: u32 = 64;

/// What the surface does with light at one point. There is always exactly one: a Mix Shader picks a
/// side at random, Add Shader picks one with double `weight` (emission is simply added).
///
/// Light leaving the surface = `alpha * (emission + weight * scattered) + (1 - alpha) * behind`.
/// Both `alpha` and `emission` already contain the shares of all mixed shaders, they are never picked
/// at random; `emission` is not scaled by `weight`. Mixing with a white Transparent BSDF becomes
/// `alpha`, so [`CLOSURE_TRANSPARENT`] only appears for tinted or added ones.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Closure {
    /// `CLOSURE_*`
    pub kind: u32,
    /// multiplies whatever comes back from this surface
    pub weight: V3,
    /// after bump and normal maps, unit, on the viewer's side
    pub normal: V3,
    /// already rotated by "Anisotropic Rotation"
    pub tangent: V3,
    /// probability that the surface is there at all (alpha)
    pub alpha: f32,
    pub color: V3,
    pub emission: V3,
    pub metallic: f32,
    pub roughness: f32,
    pub ior: f32,
    pub transmission: f32,
    /// "Specular IOR Level": 0.5 = exactly what the IOR says
    pub specular: f32,
    pub specular_tint: V3,
    pub anisotropic: f32,
    pub diffuse_roughness: f32,
    pub subsurface: f32,
    /// mean free path per channel, metres (radius * scale)
    pub subsurface_radius: V3,
    pub subsurface_anisotropy: f32,
    pub sheen: f32,
    pub sheen_roughness: f32,
    pub sheen_tint: V3,
    pub coat: f32,
    pub coat_roughness: f32,
    pub coat_ior: f32,
    pub coat_tint: V3,
    pub coat_normal: V3,
    /// nanometres; 0 = none
    pub thin_film_thickness: f32,
    pub thin_film_ior: f32,
    pub toon: Toon,
}
/// Extra inputs of the "Anime Toon" node; see `node_defs.txt` for what each one does.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Toon {
    pub shade_color: V3,
    pub shade_shift: f32,
    pub shade_softness: f32,
    pub deep_shade_color: V3,
    pub deep_shade_amount: f32,
    pub shadow_strength: f32,
    pub highlight_color: V3,
    pub highlight_size: f32,
    pub highlight_softness: f32,
    pub rim_color: V3,
    pub rim_width: f32,
    pub rim_softness: f32,
    pub matcap: V3,
    pub ambient: f32,
    pub outline_width: f32,
    pub outline_color: V3,
    /// 0 = a round spot, 1 = a ring around the head
    pub highlight_stretch: f32,
    /// width of a rim that is measured in the picture (pixels at 1080p); 0 = none
    pub rim_pixels: f32,
    /// 1 = that rim only on the side of the main light, -1 = only on the other side
    pub rim_direction: f32,
    /// how much of eyes and brows right behind it is seen
    pub see_through: f32,
    /// 1 = the shade is worked out from the colour, 0 = `shade_color`
    pub auto_shade: f32,
    /// cast shadows as an animator draws them: 0.5 = small gaps closed, none from a fold right beside;
    /// 1 = for faces, where only the fringe and what is far away count; 0 = exactly as they fall
    pub simple_shadows: f32,
    pub pad: [f32; 2],
}
pub const CLOSURE_NONE: u32 = 0;
pub const CLOSURE_PRINCIPLED: u32 = 1;
/// Lambert, or Oren-Nayar when `diffuse_roughness` > 0
pub const CLOSURE_DIFFUSE: u32 = 2;
pub const CLOSURE_GLOSSY: u32 = 3;
pub const CLOSURE_GLASS: u32 = 4;
pub const CLOSURE_REFRACTION: u32 = 5;
pub const CLOSURE_TRANSLUCENT: u32 = 6;
/// goes straight through, tinted by `color`
pub const CLOSURE_TRANSPARENT: u32 = 7;
/// only `emission`
pub const CLOSURE_EMISSION: u32 = 8;
pub const CLOSURE_HOLDOUT: u32 = 9;
pub const CLOSURE_SHEEN: u32 = 10;
pub const CLOSURE_SUBSURFACE: u32 = 11;
/// `GengaToon`: uses `color` as the lit colour, plus `toon`
pub const CLOSURE_TOON: u32 = 12;
/// `ShaderNodeBsdfToon`: size = `roughness`, smooth = `metallic`; glossy when `transmission` > 0
pub const CLOSURE_TOON_BSDF: u32 = 13;

impl Closure {
    /// Principled with Blender's defaults.
    pub const DEFAULT: Closure = Closure {
        kind: CLOSURE_PRINCIPLED, weight: V3::ONE, normal: v3(0.0, 0.0, 1.0), tangent: v3(1.0, 0.0, 0.0), alpha: 1.0, color: v3(0.8, 0.8, 0.8), emission: V3::ZERO, metallic: 0.0, roughness: 0.5,
        ior: 1.5, transmission: 0.0, specular: 0.5, specular_tint: V3::ONE, anisotropic: 0.0, diffuse_roughness: 0.0, subsurface: 0.0, subsurface_radius: v3(0.05, 0.01, 0.005),
        subsurface_anisotropy: 0.0, sheen: 0.0, sheen_roughness: 0.5, sheen_tint: V3::ONE, coat: 0.0, coat_roughness: 0.03, coat_ior: 1.5, coat_tint: V3::ONE, coat_normal: v3(0.0, 0.0, 1.0),
        thin_film_thickness: 0.0, thin_film_ior: 1.33, toon: Toon::DEFAULT,
    };
}
impl Toon {
    pub const DEFAULT: Toon = Toon {
        shade_color: v3(0.45, 0.4, 0.55), shade_shift: 0.0, shade_softness: 0.02, deep_shade_color: v3(0.25, 0.2, 0.35), deep_shade_amount: 0.0, shadow_strength: 1.0, highlight_color: V3::ZERO,
        highlight_size: 0.1, highlight_softness: 0.02, rim_color: V3::ZERO, rim_width: 0.3, rim_softness: 0.05, matcap: V3::ZERO, ambient: 0.15, outline_width: 1.0, outline_color: v3(0.02, 0.01, 0.02),
        highlight_stretch: 0.0, rim_pixels: 0.0, rim_direction: 0.0, see_through: 0.0, auto_shade: 0.0, simple_shadows: 0.0, pad: [0.0; 2],
    };
}

/// Homogeneous or procedural medium at one point, per metre.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Medium {
    pub absorption: V3,
    pub scattering: V3,
    /// Henyey-Greenstein g
    pub anisotropy: f32,
    pub emission: V3,
}

/// Rays a node may need (Ambient Occlusion). The integrator implements it with the real scene.
pub trait Probe {
    /// 1 = nothing near, 0 = fully covered, for `samples` rays over the hemisphere around `n`.
    /// `slot`: number of the question, from 1, if it is one of those that were known in advance; else 0
    unsafe fn openness(&self, p: V3, n: V3, distance: f32, samples: u32, rnd: V2, slot: u32) -> f32;
    /// Light that arrives at a surface facing `n`, for "Shader to RGB": what a white diffuse surface and
    /// a white glossy one of this `roughness` would show towards `v`. Best answered with the real
    /// lights and shadows but without noise; the default is a soft lamp from the upper left.
    #[inline(always)]
    unsafe fn light(&self, _p: V3, n: V3, v: V3, roughness: f32, _rnd: V2) -> (V3, V3) {
        let l = v3(-0.45, -0.55, 0.7035624);
        let h = (l + v).normalize();
        let a = max(roughness * roughness, 0.01);
        let shine = powf(max(n.dot(h), 0.0), 2.0 / (a * a)) * min(0.25 / (a * a), 50.0);
        (V3::splat(max(n.dot(l), 0.0)), V3::splat(shine))
    }
}
/// A program on a graphics card cannot trace rays itself, see `integrator::surface_program`. Nearly all its
/// questions are known before it runs (`given`, see `integrator::ahead`). For others it gets the answers that
/// are known already, notes the first question without one and goes on as if all was open. The caller traces
/// the rays and runs it again.
pub struct Questions {
    pub given: V4,
    pub answers: V4,
    /// how many answers there are; further questions than `MOST` are not noted
    pub known: u32,
    asked: Cell<u32>,
    pub next: Cell<Question>,
}
/// See [`Probe::openness`]; `samples` = 0: nothing was asked.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Question {
    pub p: V3,
    pub n: V3,
    pub distance: f32,
    pub samples: u32,
}
impl Question {
    pub const MANY: u32 = 16;
    #[inline(always)]
    pub fn at_most(self, rays: u32) -> Question {
        Question { samples: if self.samples > rays { rays } else { self.samples }, ..self }
    }
}
impl Questions {
    pub const MOST: u32 = 4;
    #[inline(always)]
    pub fn new(given: V4, answers: V4, known: u32) -> Questions {
        Questions { given, answers, known, asked: Cell::new(0), next: Cell::new(Question { p: V3::ZERO, n: V3::ZERO, distance: 0.0, samples: 0 }) }
    }
}
impl Probe for Questions {
    #[inline(always)]
    unsafe fn openness(&self, p: V3, n: V3, distance: f32, samples: u32, _: V2, slot: u32) -> f32 {
        let one = |v: &V4, k: u32| match k { 0 => v.x, 1 => v.y, 2 => v.z, _ => v.w };
        if slot > 0 {
            return one(&self.given, slot - 1);
        }
        let k = self.asked.get();
        self.asked.set(k + 1);
        if k < self.known {
            return one(&self.answers, k);
        }
        if k == self.known && k < Self::MOST {
            self.next.set(Question { p, n, distance, samples: if samples < 1 { 1 } else if samples > Question::MANY { Question::MANY } else { samples } });
        }
        1.0
    }
}
/// No scene: always open.
pub struct NoProbe;
impl Probe for NoProbe {
    #[inline(always)]
    unsafe fn openness(&self, _: V3, _: V3, _: f32, _: u32, _: V2, _: u32) -> f32 {
        1.0
    }
}
