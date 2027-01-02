//! Everything the host hands to the kernel. Same memory layout on host and device: `repr(C)`,
//! pointers are device addresses.

use crate::{accel::Accel, develop::Develop, light::*, math::*, shade::{Closure, Medium}, svm::Programs};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Params {
    pub accel: Accel,
    pub programs: Programs,
    pub meshes: *const MeshData,
    pub instances: *const InstanceData,
    /// coarse grids over uneven media, see `InstanceData::cells`
    pub cells: *const Cells,
    /// where every instance was one frame earlier
    pub previous: *const M34,
    /// material index per slot, see `InstanceData::slots`
    pub slots: *const u32,
    pub materials: *const MaterialData,
    /// one per material, used by those with `MAT_CONSTANT`
    pub closures: *const Closure,
    /// see `genga_render::tables`
    pub tables: *const f32,
    pub lights: Lights,
    pub world: World,
    pub camera: Camera,
    pub film: Film,
    pub settings: Settings,
    pub develop: Develop,

    /// size of the picture
    pub width: u32,
    pub height: u32,
    /// what this launch does: `MODE_*`
    pub mode: u32,
    /// first pixel of this launch
    pub x0: u32,
    pub y0: u32,
    /// samples to add per pixel
    pub samples: u32,
    /// the picture is traced at 1/`coarse` of its size for a quick first look; 1 = full
    pub coarse: u32,
    pub pad: u32,
}
unsafe impl Send for Params {}
unsafe impl Sync for Params {}

pub const MODE_PATH: u32 = 0;
/// noise-free anime shading, one fixed sub-pixel position per sample
pub const MODE_TOON: u32 = 1;
/// studio-lit clay
pub const MODE_SOLID: u32 = 2;
/// normals, depth, ids, line colours: one centred ray per (sub-)pixel
pub const MODE_GUIDES: u32 = 3;
/// sums to averages, ready to denoise or download
pub const MODE_RESOLVE: u32 = 4;
/// find pixels that are clean enough
pub const MODE_CONVERGE: u32 = 5;
/// add up rays and samples, `film::COUNT_BLOCK` pixels per launch pixel
pub const MODE_COUNT: u32 = 6;
/// after `MODE_TOON` and `MODE_RESOLVE`: again with more samples, where neighbouring pixels differ or the
/// lens blurs
pub const MODE_TOON_FINE: u32 = 7;
/// the picture so far (`out_color`) over `Film::layer`
pub const MODE_OVER: u32 = 8;
/// how thick the medium of `Params::cells[coarse]` is, place by place, see `volume::measure`
pub const MODE_CELLS: u32 = 9;
// from light to the finished picture, see `develop`
/// half the size, blurred a little
pub const MODE_SHRINK: u32 = 20;
/// add a smaller picture to a bigger one
pub const MODE_ENLARGE: u32 = 21;
/// one launch pixel per row (`y0` = 0) or column (`y0` = 1)
pub const MODE_STREAK: u32 = 22;
pub const MODE_LENS: u32 = 23;
pub const MODE_PICTURE: u32 = 24;
/// find ink lines between the samples of the line buffers
pub const MODE_NET: u32 = 25;
/// list the samples beside them
pub const MODE_FOUND: u32 = 26;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MeshData {
    pub positions: *const V3,
    pub normals: *const V3,
    /// null = no UVs
    pub uvs: *const V2,
    /// null = white
    pub colors: *const V4,
    pub indices: *const [u32; 3],
    pub tri_material: *const u32,
    /// connected piece per triangle; null = one piece
    pub islands: *const u32,
    pub lo: V3,
    pub island_count: u32,
    pub size: V3,
    pub pad: [u32; 3],
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InstanceData {
    pub object_to_world: M34,
    pub world_to_object: M34,
    pub color: V4,
    /// vertex positions one frame earlier; null = same shape
    pub previous: *const V3,
    pub mesh: u32,
    /// first entry of this instance in `Params::slots`, and how many
    pub slots: u32,
    pub slot_count: u32,
    pub flags: u32,
    /// first entry of this instance in `Lights::of_triangle`, or !0
    pub lights: u32,
    pub random: f32,
    pub pass_index: f32,
    pub particle_age: f32,
    /// largest stretch of the transform
    pub scale: f32,
    /// ray offset that is safe anywhere on this instance: `offset.x + offset.y * |p|`
    pub offset: V2,
    /// which hits to shade together, see `path::SORT_FIRST`
    pub sort: u32,
    /// grid of its uneven medium in `Params::cells`, or !0
    pub cells: u32,
    /// a multiple of 16 bytes: read four words at a time
    pub pad: u32,
}
/// A coarse grid over the bounding box of an instance, with bounds of its medium in every cell.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Cells {
    /// the box, object space
    pub lo: V3,
    pub nx: u32,
    pub size: V3,
    pub ny: u32,
    /// cells per unit of object space
    pub per: V3,
    pub nz: u32,
    /// least and greatest extinction of all cells, per metre
    pub least: V3,
    pub instance: u32,
    pub most: V3,
    /// brightest light
    pub glow: f32,
    /// see `volume::CELL`
    pub list: *mut V4,
    pub pad: [u32; 2],
}
/// shows only the shadows that fall on it
pub const INST_CATCHER: u32 = 1;
/// cuts a hole in the picture
pub const INST_HOLDOUT: u32 = 2;
/// one of its materials asks about its surroundings, see `MaterialData::asks`
pub const INST_ASKS: u32 = 4;

// Instance masks of rays. The first four are Blender's visibility switches.
pub const SEE_CAMERA: u32 = 1;
pub const SEE_DIFFUSE: u32 = 2;
pub const SEE_GLOSSY: u32 = 4;
pub const SEE_TRANSMISSION: u32 = 8;
/// casts shadows and is solid
pub const SEE_SHADOW: u32 = 16;
/// casts shadows, but some of its materials let light through (or glow with a texture)
pub const SEE_SHADOW_CLEAR: u32 = 32;
/// has a material with `MAT_OVER`
pub const SEE_OVER: u32 = 64;
/// `SEE_SHADOW_CLEAR`, and the hardware knows where it is certainly solid. Only for `Tracer::blocked`: such a ray
/// goes through all that is not certain
pub const SEE_CUT: u32 = 128;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MaterialData {
    /// surface program
    pub start: u32,
    /// volume program or !0
    pub volume: u32,
    /// program for shadow rays, with MAT_CLEAR
    pub shadow: u32,
    pub flags: u32,
    /// colour in solid view
    pub solid: V4,
    pub index: f32,
    /// what is inside, unless MAT_THICK_STEPS
    pub medium: Medium,
    /// its program for light that bounces off it unseen: no bumps, nothing asked
    pub far: u32,
    /// what it always asks about its surroundings: where in the code that is written, or !0
    pub asks: u32,
    pub pad: [u32; 3],
}
pub const MAT_CONSTANT: u32 = 1;
pub const MAT_CLEAR: u32 = 2;
pub const MAT_TOON: u32 = 4;
pub const MAT_CULL: u32 = 8;
pub const MAT_EMITS: u32 = 16;
/// nothing on the surface, only a medium inside
pub const MAT_VOLUME_ONLY: u32 = 32;
/// the medium differs from place to place: go through it in small steps
pub const MAT_THICK_STEPS: u32 = 64;
/// `genga_core::AnimeStyle` of materials that are not Anime Toon; neither = painted
pub const MAT_CEL: u32 = 128;
pub const MAT_TRACED: u32 = 256;
/// seen through materials with "See Through"
pub const MAT_OVER: u32 = 512;
/// for light that bounces off it unseen it is alike everywhere, see `MaterialData::far`
pub const MAT_FAR_CONSTANT: u32 = 1024;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct World {
    pub start: u32,
    /// volume program or !0
    pub volume: u32,
    /// `map_width` x `map_height` radiance, latitude-longitude; null = `constant`
    pub map: *const V4,
    pub map_width: u32,
    pub map_height: u32,
    /// importance table: `cdf_height + 1` row sums, then `cdf_width + 1` per row
    pub cdf: *const f32,
    pub cdf_width: u32,
    pub cdf_height: u32,
    /// the only colour, or the average one
    pub constant: V3,
    pub mist_start: f32,
    pub mist_color: V3,
    /// 0 = no mist
    pub mist_depth: f32,
    /// the air, unless SET_THICK_STEPS
    pub medium: Medium,
}
// addresses on the device, not used on this side
unsafe impl Send for World {}
unsafe impl Sync for World {}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Camera {
    pub to_world: M34,
    /// world to camera, one frame earlier and now
    pub previous: M34,
    pub to_camera: M34,
    /// half extent at distance 1, or in metres for orthographic
    pub half: V2,
    pub previous_half: V2,
    /// in the units of `half`
    pub shift: V2,
    pub kind: u32,
    pub blades: u32,
    pub aperture: f32,
    pub aperture_rotation: f32,
    pub aperture_ratio: f32,
    pub focus: f32,
    pub clip_start: f32,
    pub clip_end: f32,
    /// how wide a ray is for textures, in pixels
    pub detail: f32,
    pub pad: u32,
}
pub const CAMERA_PERSP: u32 = 0;
pub const CAMERA_ORTHO: u32 = 1;
pub const CAMERA_PANO: u32 = 2;

/// Buffers of the picture, `width * height` each unless noted. Sums are over samples.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Film {
    /// sum of radiance, sum of alpha
    pub color: *mut V4,
    /// sum of every other sample; w = samples taken, negative when the pixel is finished
    pub half: *mut V4,
    /// sum; w = rays traced
    pub albedo: *mut V4,
    /// sum of world normals; w unused
    pub normal: *mut V4,
    /// sum of pixels moved since the last frame; w unused
    pub motion: *mut V4,
    /// shadow catchers: light seen behind them, their coverage; then shadowed and unshadowed light
    pub behind: *mut V4,
    pub caught: *mut V4,

    // written by MODE_RESOLVE
    pub out_color: *mut V4,
    pub out_albedo: *mut V4,
    /// camera space, for the denoiser
    pub out_normal: *mut V4,
    pub out_motion: *mut V2,
    /// written by MODE_COUNT: rays, samples, finished pixels per block
    pub out_count: *mut V4,

    // written by MODE_GUIDES, `width * guide_scale` by `height * guide_scale`
    /// world normal, depth
    pub guide_normal: *mut V4,
    pub guide_ids: *mut [u32; 2],
    /// colour and width factor of ink lines. Negative: the scene's line colour, and -1 - x is the ink
    /// that suits the surface, to be mixed in as the scene wants
    pub guide_line: *mut V4,
    /// the finished path-traced layer, for `MODE_OVER`
    pub layer: *mut V4,
    pub guide_scale: u32,
    pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    pub max_bounces: u32,
    pub diffuse_bounces: u32,
    pub glossy_bounces: u32,
    pub transmission_bounces: u32,
    pub transparent_bounces: u32,
    pub volume_bounces: u32,
    pub clamp_direct: f32,
    pub clamp_indirect: f32,
    pub blur_glossy: f32,
    pub filter_width: f32,
    pub seed: u32,
    pub log2_samples: u32,
    pub adaptive_threshold: f32,
    /// samples every pixel gets before `MODE_CONVERGE` may stop it
    pub adaptive_min: u32,
    pub walk_steps: u32,
    pub time: f32,
    pub frame: f32,
    pub flags: u32,
    pub pad: [u32; 2],
}
pub const SET_TRANSPARENT_FILM: u32 = 1;
pub const SET_NO_CAUSTICS: u32 = 2;
/// some shadow casters let light through: shadow rays must look closer
pub const SET_CLEAR_SHADOWS: u32 = 4;
/// some object or the world has a medium
pub const SET_VOLUMES: u32 = 8;
pub const SET_CATCHERS: u32 = 16;
/// the medium of the world differs from place to place: go through it in small steps
pub const SET_THICK_STEPS: u32 = 64;
/// solid view: shade folds and edges
pub const SET_CAVITY: u32 = 128;
/// real-time engine: roulette earlier, cheaper far bounces
pub const SET_FAST: u32 = 32;
// what the lean path kernel cannot do, see `integrator::kernel_of`
/// light under the skin, shadows of clear things, glowing textures
pub const SET_RICH: u32 = 256;
/// shadow catchers, toon materials, questions that are only known while a material runs
pub const SET_RARE: u32 = 512;
/// some material asks what is near it: the Ambient Occlusion node
pub const SET_NEARBY: u32 = 32768;
/// `MODE_TOON` fills the buffers for ink lines as well (`guide_scale` is 2)
pub const SET_LINES: u32 = 1024;
/// two layers: `MODE_TOON` leaves holes where `MAT_TRACED` is seen, `MODE_PATH` looks through all the rest
pub const SET_LAYERS: u32 = 2048;
/// something has a `MAT_OVER` material
pub const SET_OVER: u32 = 4096;
/// the anime engine: `MODE_RESOLVE` leaves the depth in `out_normal.w`
pub const SET_DRAWN: u32 = 8192;
/// `MODE_TOON_FINE` adds samples to every pixel: moments of motion blur
pub const SET_EVERY: u32 = 16384;

const _: () = assert!(size_of::<Cells>() % 16 == 0 && size_of::<InstanceData>() % 16 == 0 && size_of::<MeshData>() % 16 == 0 && size_of::<MaterialData>() % 16 == 0 && size_of::<Closure>() % 16 == 0 && size_of::<Light>() % 16 == 0);
