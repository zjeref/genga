//! Rendering. `EvalScene` in, pictures out.
//!
//! ```no_run
//! # fn f(scene: &genga_core::EvalScene) -> genga_core::Result<()> {
//! let mut r = genga_render::Renderer::new(genga_core::Device::Auto)?;
//! r.picture(scene)?.save("out.png").unwrap();
//! # Ok(()) }
//! ```
//! Layers: [`Renderer`] traces and denoises (HDR [`Frame`] with extra buffers) → [`post`] adds ink
//! lines, glow, grading and the view transform → 8-bit picture.

mod device;
mod holes;
mod lights;
pub mod post;
mod renderer;
mod round;
pub mod shaders;
mod sync;
mod tables;
#[cfg(test)]
mod tests;

pub use device::{DeviceInfo, devices, prepare};
pub use renderer::*;

use genga_core::*;

/// Where to look from and how big the picture is.
#[derive(Clone, Debug)]
pub struct View {
    pub camera: EvalCamera,
    pub width: u32,
    pub height: u32,
}
impl View {
    /// The scene's camera at the scene's resolution.
    pub fn of(scene: &EvalScene) -> Result<View> {
        let camera = scene.camera.clone().ok_or_else(|| Error::invalid("the scene has no camera; add one with object.add {\"type\": \"CAMERA\"} or pass a view"))?;
        let (width, height) = scene.scene.render.size();
        Ok(View { camera, width, height })
    }
    /// Shows more around the same picture: 1.1 = a tenth more in both directions.
    pub fn widen(&mut self, by: f32) {
        let c = std::sync::Arc::make_mut(&mut self.camera.camera);
        c.lens /= by;
        c.ortho_scale *= by;
        c.shift_x /= by;
        c.shift_y /= by;
    }
    /// For [`Frame::blur`].
    pub fn blur(&self) -> [f32; 2] {
        let c = &self.camera.camera;
        if !c.dof.use_dof || c.kind != CameraKind::Persp {
            return [0.0; 2];
        }
        let k = c.lens * 0.5e-3 / c.dof.aperture_fstop.max(1e-3) * self.height as f32 / (2.0 * c.half_extent(self.width, self.height).y.max(1e-6));
        [k / self.camera.focus_distance.max(1e-3), k]
    }
    /// For [`Frame::pixel_size`].
    pub fn pixel_size(&self) -> [f32; 2] {
        let c = &self.camera.camera;
        let size = c.half_extent(self.width, self.height).y * 2.0 / self.height.max(1) as f32;
        if c.kind == CameraKind::Ortho { [size, 0.0] } else { [0.0, size] }
    }
}

/// A traced picture before grading. Row 0 is the top. `color`, `albedo` and `motion` have
/// `width * height` entries. The buffers that ink lines are found in (`normal`, `depth`,
/// `instance_id`, `material_id`, `line`) may be finer: `width * aux_scale` by `height * aux_scale`,
/// one sample each, so that lines can be drawn smoothly.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// 0 or 1: the line buffers have the size of the picture
    pub aux_scale: u32,
    /// scene-linear, premultiplied alpha; denoised when that is switched on
    pub color: Vec<[f32; 4]>,
    pub albedo: Vec<[f32; 3]>,
    /// world space, zero where there is nothing
    pub normal: Vec<[f32; 3]>,
    /// metres in front of the camera; infinity where there is nothing
    pub depth: Vec<f32>,
    /// pixels moved since the previous frame (x right, y down)
    pub motion: Vec<[f32; 2]>,
    /// index into `EvalScene::instances` + 1; 0 = nothing
    pub instance_id: Vec<u32>,
    /// changes wherever an ink line may be wanted between two surfaces: upper half the material, lower half
    /// the piece of the mesh
    pub material_id: Vec<u32>,
    /// linear RGB + width factor for ink lines, from the material (empty = use `LineSettings`)
    pub line: Vec<[f32; 4]>,
    /// ink lines that the device found already, one byte per sample of the line buffers: strength of the
    /// crack to the right (low four bits) and below. The line buffers then only hold what lies beside
    /// a crack. Empty = `post` looks for lines itself.
    pub net: Vec<u8>,
    /// a pixel of the picture covers `[0] + [1] * depth` metres ([`View::pixel_size`]); tells ink lines
    /// how big a step in depth is. Zeros = not known, then a 50 mm lens is assumed.
    pub pixel_size: [f32; 2],
    /// the lens blurs a point at `depth` over a radius of |[0] - [1] / depth| pixels ([`View::blur`])
    pub blur: [f32; 2],
    pub stats: Stats,
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Stats {
    /// "NVIDIA GeForce RTX 5060 (OptiX)"
    pub device: String,
    /// average samples per pixel really taken
    pub samples: f32,
    pub rays: u64,
    pub sync_ms: f32,
    pub trace_ms: f32,
    pub denoise_ms: f32,
    /// what removed the noise: "OptiX", "built-in", or empty
    pub denoiser: String,
}
