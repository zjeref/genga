//! The scene: time, camera, rendering, look, and the video/audio timeline.

use crate::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub name: String,
    pub frame_start: i32,
    pub frame_end: i32,
    pub frame_current: f32,
    pub fps: f32,
    /// in the film, figures are drawn anew only at every so many frames and held in between: 2 = "on twos". The camera and the place move in every frame.
    pub figures_every: u32,
    /// the camera that renders (markers can switch it over time)
    pub camera: Option<String>,
    pub world: Option<String>,
    pub gravity: Vec3,
    pub cursor_location: Vec3,
    pub cursor_rotation: Vec3,
    pub markers: Vec<Marker>,
    /// from these frames on another world surrounds the scene: films with several places
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub world_cuts: Vec<WorldCut>,
    pub render: RenderSettings,
    pub view: ViewSettings,
    pub line: LineSettings,
    pub post: PostSettings,
    /// sound, subtitles, titles, overlays, screen effects; the rendered scene is the bottom layer
    pub strips: Vec<Strip>,
    pub tool: ToolSettings,
    pub animation: AnimData,
    pub props: serde_json::Map<String, Value>,
}
impl Default for Scene {
    fn default() -> Self {
        Scene {
            name: "Scene".into(), frame_start: 1, frame_end: 250, frame_current: 1.0, fps: 24.0, figures_every: 1, camera: None, world: None, gravity: vec3(0.0, 0.0, -9.81),
            cursor_location: Vec3::ZERO, cursor_rotation: Vec3::ZERO, markers: vec![], world_cuts: vec![], render: RenderSettings::default(), view: ViewSettings::default(),
            line: LineSettings::default(), post: PostSettings::default(), strips: vec![], tool: ToolSettings::default(), animation: AnimData::default(), props: Default::default(),
        }
    }
}
impl Scene {
    /// Camera in use at a frame: the last marker with a camera at or before it, else `camera`.
    pub fn camera_at(&self, frame: f32) -> Option<&str> {
        self.markers.iter().filter(|m| m.camera.is_some() && m.frame <= frame).max_by(|a, b| a.frame.total_cmp(&b.frame)).and_then(|m| m.camera.as_deref()).or(self.camera.as_deref())
    }
    /// World in use at a frame: the last of `world_cuts` at or before it, else `world`.
    pub fn world_at(&self, frame: f32) -> Option<&str> {
        self.world_cuts.iter().filter(|c| c.frame <= frame).max_by(|a, b| a.frame.total_cmp(&b.frame)).map(|c| &*c.world).or(self.world.as_deref())
    }
    pub fn seconds(&self, frame: f32) -> f32 {
        (frame - self.frame_start as f32) / self.fps
    }
}

/// From this frame on this world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldCut {
    pub frame: f32,
    pub world: String,
}

/// A named frame. With a camera it is a cut: from here on that camera renders.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    pub name: String,
    pub frame: f32,
    pub camera: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Engine {
    /// physically based path tracing: reflections, glass, soft light, bounce light
    #[default]
    #[serde(alias = "CYCLES")]
    Path,
    /// the same light transport with few bounces and samples plus denoising: near real time
    #[serde(alias = "BLENDER_EEVEE", alias = "BLENDER_EEVEE_NEXT", alias = "EEVEE")]
    Fast,
    /// cel shading with ink outlines, noise free: anime
    #[serde(alias = "ANIME")]
    Toon,
    /// studio-lit clay, ignores scene lights: for working
    #[serde(alias = "BLENDER_WORKBENCH", alias = "WORKBENCH")]
    Solid,
}
impl Engine {
    pub const ALL: [Engine; 4] = [Engine::Path, Engine::Fast, Engine::Toon, Engine::Solid];
    pub fn label(self) -> &'static str {
        match self {
            Engine::Path => "Path Tracer",
            Engine::Fast => "Fast",
            Engine::Toon => "Anime (Toon)",
            Engine::Solid => "Solid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderSettings {
    pub engine: Engine,
    pub device: Device,
    pub resolution_x: u32,
    pub resolution_y: u32,
    /// percent of the resolution actually rendered
    pub resolution_percentage: u32,
    /// samples per pixel for final renders
    pub samples: u32,
    /// samples per pixel in the viewport
    pub preview_samples: u32,
    /// stop early where the image is already clean
    pub use_adaptive_sampling: bool,
    pub adaptive_threshold: f32,
    pub use_denoising: bool,
    pub denoiser: Denoiser,
    /// trace a quarter of the pixels, in PATH with an eighth of the samples; the AI denoiser draws the picture in
    /// full size. For finished pictures of PATH and FAST on a card with OptiX, elsewhere it changes nothing
    pub upscale: Upscale,
    pub max_bounces: u32,
    pub diffuse_bounces: u32,
    pub glossy_bounces: u32,
    pub transmission_bounces: u32,
    pub transparent_max_bounces: u32,
    pub volume_bounces: u32,
    /// limits fireflies; 0 = off
    pub sample_clamp_direct: f32,
    pub sample_clamp_indirect: f32,
    /// blurs reflections seen through other bounces, again against fireflies
    pub blur_glossy: f32,
    pub use_caustics: bool,
    pub seed: u32,
    /// different noise every frame
    pub use_animated_seed: bool,
    /// pixels
    pub filter_width: f32,
    /// world background becomes alpha
    pub film_transparent: bool,
    pub use_motion_blur: bool,
    /// fraction of a frame the shutter is open; 0.5 = film standard
    pub motion_blur_shutter: f32,
    /// scene positions rendered per frame when blurring
    pub motion_blur_steps: u32,
    /// where renders go: "renders/shot_####.png" or "film.mp4"
    pub filepath: String,
    /// H.264/H.265 quality, 0 (best) .. 51; 18 looks lossless
    pub video_quality: u32,
}
impl Default for RenderSettings {
    fn default() -> Self {
        RenderSettings {
            engine: Engine::Path, device: Device::Auto, resolution_x: 1920, resolution_y: 1080, resolution_percentage: 100, samples: 128, preview_samples: 64,
            use_adaptive_sampling: true, adaptive_threshold: 0.01, use_denoising: true, denoiser: Denoiser::Auto, upscale: Upscale::Auto, max_bounces: 12, diffuse_bounces: 4, glossy_bounces: 4,
            transmission_bounces: 12, transparent_max_bounces: 8, volume_bounces: 0, sample_clamp_direct: 0.0, sample_clamp_indirect: 10.0, blur_glossy: 1.0,
            use_caustics: true, seed: 0, use_animated_seed: true, filter_width: 1.5, film_transparent: false, use_motion_blur: false, motion_blur_shutter: 0.5,
            motion_blur_steps: 8, filepath: "renders/".into(), video_quality: 18,
        }
    }
}
impl RenderSettings {
    /// Final pixel size, after the percentage. Always at least 1x1.
    pub fn size(&self) -> (u32, u32) {
        let f = |v: u32| ((v as u64 * self.resolution_percentage as u64 + 50) / 100).max(1) as u32;
        (f(self.resolution_x), f(self.resolution_y))
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Device {
    /// ray-tracing cores, else CUDA, else CPU
    #[default]
    Auto,
    #[serde(alias = "GPU")]
    Optix,
    Cuda,
    Cpu,
}
/// See [`RenderSettings::upscale`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Upscale {
    /// films yes, single pictures no
    #[default]
    Auto,
    On,
    Off,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Denoiser {
    /// OptiX AI denoiser when there is an RTX card, else the built-in one
    #[default]
    Auto,
    Optix,
    #[serde(alias = "OPENIMAGEDENOISE")]
    Builtin,
}

/// How linear light becomes a picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewSettings {
    pub view_transform: ViewTransform,
    pub look: Look,
    /// stops
    pub exposure: f32,
    pub gamma: f32,
}
impl Default for ViewSettings {
    fn default() -> Self {
        ViewSettings { view_transform: ViewTransform::AgX, look: Look::None, exposure: 0.0, gamma: 1.0 }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewTransform {
    /// film-like highlights that desaturate: realistic scenes
    #[default]
    AgX,
    Filmic,
    /// exact colours: flat graphics, anime
    Standard,
    Raw,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Look {
    #[default]
    None,
    #[serde(rename = "Very High Contrast")]
    VeryHighContrast,
    #[serde(rename = "High Contrast")]
    HighContrast,
    #[serde(rename = "Medium High Contrast")]
    MediumHighContrast,
    #[serde(rename = "Medium Low Contrast")]
    MediumLowContrast,
    #[serde(rename = "Low Contrast")]
    LowContrast,
    Punchy,
    Greyscale,
}

/// Ink lines around things. On by default with the TOON engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineSettings {
    /// AUTO = only with the TOON engine
    pub mode: LineMode,
    /// pixels at 1080p; scales with resolution. Materials scale it with "Outline Width".
    pub thickness: f32,
    /// linear RGBA; anime usually wants a dark tint, not black
    pub color: [f32; 4],
    /// 0 = `color`, 1 = a dark ink of the surface's own colour: warm brown on skin, deep blue on blue hair.
    /// Materials with an outline colour of their own keep it.
    pub color_from_surface: f32,
    /// width of lines inside a shape, compared to its outline
    pub inner: f32,
    /// how much a line swells where the shape turns down and away from the light; 0 = even width
    pub pressure: f32,
    /// outer contour of objects
    pub silhouette: bool,
    /// where one part of the same object passes in front of another
    pub depth: bool,
    /// folds sharper than this (radians)
    pub crease: bool,
    pub crease_angle: f32,
    pub material: bool,
    /// thinner lines far away
    pub distance_fade: f32,
    /// hand-drawn wobble in pixels, redrawn every `wobble_step` frames
    pub wobble: f32,
    pub wobble_step: u32,
}
impl Default for LineSettings {
    fn default() -> Self {
        LineSettings { mode: LineMode::Auto, thickness: 2.0, color: [0.02, 0.012, 0.02, 1.0], color_from_surface: 0.7, inner: 0.7, pressure: 0.5, silhouette: true, depth: true, crease: true, crease_angle: 1.05, material: true, distance_fade: 0.0, wobble: 0.0, wobble_step: 3 }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LineMode {
    #[default]
    Auto,
    On,
    Off,
}

/// Lens and grading effects, applied in this order. Every amount is 0 = off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostSettings {
    pub bloom: f32,
    /// brightness where glow starts
    pub bloom_threshold: f32,
    /// fraction of the image height
    pub bloom_radius: f32,
    pub bloom_color: [f32; 3],
    /// light streaks across bright spots
    pub streaks: f32,
    pub chromatic_aberration: f32,
    pub lens_distortion: f32,
    pub vignette: f32,
    pub sharpen: f32,
    /// 0 = unchanged; -1..1
    pub contrast: f32,
    pub saturation: f32,
    /// blue (-1) .. orange (1)
    pub temperature: f32,
    pub tint: f32,
    /// added to shadows / multiplied into highlights, linear RGB
    pub lift: [f32; 3],
    /// middle tones, 1 = unchanged
    pub mid: [f32; 3],
    pub gain: [f32; 3],
    /// on the finished colours, after the view transform
    #[serde(skip_serializing_if = "Curves::is_none")]
    pub curves: Curves,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lut: Option<Arc<ColorTable>>,
    pub lut_strength: f32,
    /// soft coloured light over the whole picture, like anime compositing
    pub diffusion: f32,
    pub film_grain: f32,
    pub paper: f32,
    /// colour levels per channel; 0 = off
    pub posterize: u32,
    /// comic dots in the shadows
    pub halftone: f32,
    pub halftone_scale: f32,
    /// cinema bars: target aspect ratio, e.g. 2.39; 0 = off
    pub letterbox: f32,
}
impl Default for PostSettings {
    fn default() -> Self {
        PostSettings {
            bloom: 0.0, bloom_threshold: 1.0, bloom_radius: 0.08, bloom_color: [1.0; 3], streaks: 0.0, chromatic_aberration: 0.0, lens_distortion: 0.0, vignette: 0.0, sharpen: 0.0,
            contrast: 0.0, saturation: 0.0, temperature: 0.0, tint: 0.0, lift: [0.0; 3], mid: [1.0; 3], gain: [1.0; 3], curves: Curves::default(), lut: None, lut_strength: 1.0, diffusion: 0.0, film_grain: 0.0, paper: 0.0, posterize: 0,
            halftone: 0.0, halftone_scale: 6.0, letterbox: 0.0,
        }
    }
}

/// One item on the video/audio timeline. Later strips in higher channels draw on top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Strip {
    #[serde(default)]
    pub name: String,
    #[serde(default = "one_u32")]
    pub channel: u32,
    pub frame_start: f32,
    /// exclusive
    pub frame_end: f32,
    #[serde(default)]
    pub mute: bool,
    /// frames; sound fades its volume, everything else its opacity
    #[serde(default)]
    pub fade_in: f32,
    #[serde(default)]
    pub fade_out: f32,
    /// pictures and films: take the green screen away
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<ScreenKey>,
    /// pictures, films and scenes: their own colours
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Arc<Grade>>,
    #[serde(flatten)]
    pub kind: StripKind,
}
fn one_u32() -> u32 { 1 }
fn one() -> f32 { 1.0 }
fn white() -> [f32; 4] { [1.0; 4] }
fn center() -> [f32; 2] { [0.5, 0.5] }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StripKind {
    Sound {
        /// name of a Sound datablock
        sound: String,
        #[serde(default = "one")]
        volume: f32,
        /// -1 left .. 1 right
        #[serde(default)]
        pan: f32,
        /// seconds of the file to skip
        #[serde(default)]
        offset: f32,
        #[serde(default = "one")]
        pitch: f32,
        #[serde(default)]
        repeat: bool,
        /// lower this strip while SPEECH strips play, 0..1
        #[serde(default)]
        duck: f32,
        #[serde(default)]
        speech: bool,
    },
    Text(TextStrip),
    Image {
        image: String,
        #[serde(default = "center")]
        location: [f32; 2],
        #[serde(default = "one")]
        scale: f32,
        #[serde(default = "one")]
        opacity: f32,
    },
    /// a video file, covering the frame
    Movie {
        filepath: String,
        #[serde(default)]
        offset: f32,
        #[serde(default = "one")]
        opacity: f32,
    },
    /// another .genga file as a shot; its own scene and camera cuts render here
    Scene {
        filepath: String,
        /// first frame of that file to show
        #[serde(default = "one")]
        scene_frame_start: f32,
    },
    Color {
        /// linear RGBA
        color: [f32; 4],
        #[serde(default = "one")]
        opacity: f32,
    },
    Effect {
        effect: ScreenEffect,
        #[serde(default = "one")]
        strength: f32,
        #[serde(default = "white")]
        color: [f32; 4],
        /// 0..1 from the left / from the bottom
        #[serde(default = "center")]
        center: [f32; 2],
        #[serde(default)]
        seed: u32,
        /// frames each drawing is held
        #[serde(default = "two_u32")]
        step: u32,
    },
}
fn two_u32() -> u32 { 2 }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ScreenEffect {
    /// lines rushing towards `center`
    FocusLines,
    /// horizontal motion lines
    SpeedLines,
    /// high-contrast inverted drawing for a hit
    ImpactFrame,
    /// full-screen flash that decays over the strip
    Flash,
    Shake,
    ZoomBlur,
    /// old-film dirt and flicker
    OldFilm,
    Glitch,
    /// cinema bars above and below
    Letterbox,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStrip {
    pub text: String,
    pub style: TextStyle,
    pub font: Option<String>,
    /// fraction of the image height
    pub size: f32,
    /// linear RGBA
    pub color: [f32; 4],
    pub outline_color: [f32; 4],
    /// fraction of the letter size
    pub outline: f32,
    /// box behind the text; alpha 0 = none
    pub box_color: [f32; 4],
    /// centre of the text, 0..1 from the left / from the bottom; `None` = the style's place
    pub location: Option<[f32; 2]>,
    /// letters appear one by one over this many frames; 0 = at once
    pub typewriter: f32,
    /// who speaks; shown small above the line when not empty
    pub speaker: String,
}
impl Default for TextStrip {
    fn default() -> Self {
        TextStrip { text: String::new(), style: TextStyle::Subtitle, font: None, size: 0.05, color: [1.0; 4], outline_color: [0.0, 0.0, 0.0, 1.0], outline: 0.08, box_color: [0.0; 4], location: None, typewriter: 0.0, speaker: String::new() }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TextStyle {
    /// bottom centre, wrapped
    #[default]
    Subtitle,
    /// big, middle
    Title,
    /// lower left name tag
    LowerThird,
    /// top centre
    Caption,
}

/// Editing helpers shared by the GUI and the edit operators.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolSettings {
    /// vertex, edge, face
    pub mesh_select_mode: [bool; 3],
    pub use_snap: bool,
    pub snap_element: SnapElement,
    pub use_proportional_edit: bool,
    pub proportional_falloff: Falloff,
    pub proportional_size: f32,
    pub transform_pivot_point: Pivot,
    pub transform_orientation: Orientation,
    /// key changed objects automatically
    pub use_keyframe_insert_auto: bool,
    pub use_mesh_mirror_x: bool,
}
impl Default for ToolSettings {
    fn default() -> Self {
        ToolSettings { mesh_select_mode: [true, false, false], use_snap: false, snap_element: SnapElement::Increment, use_proportional_edit: false, proportional_falloff: Falloff::Smooth, proportional_size: 1.0, transform_pivot_point: Pivot::MedianPoint, transform_orientation: Orientation::Global, use_keyframe_insert_auto: false, use_mesh_mirror_x: false }
    }
}
macro_rules! choices {
    ($($name:ident { $first:ident $(, $v:ident)* $(,)? })*) => {$(
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum $name { #[default] $first $(, $v)* }
    )*};
}
choices! {
    SnapElement { Increment, Vertex, Edge, Face, Volume, Grid }
    Falloff { Smooth, Sphere, Root, Sharp, Linear, Constant, InverseSquare, Random }
    Pivot { MedianPoint, ActiveElement, IndividualOrigins, Cursor, BoundingBoxCenter }
    Orientation { Global, Local, Normal, View, Cursor }
}
impl Falloff {
    /// 1 at distance 0, 0 at distance 1
    pub fn at(self, d: f32) -> f32 {
        let x = (1.0 - d).clamp(0.0, 1.0);
        match self {
            Falloff::Smooth => x * x * (3.0 - 2.0 * x),
            Falloff::Sphere => (2.0 * x - x * x).sqrt(),
            Falloff::Root => x.sqrt(),
            Falloff::Sharp => x * x,
            Falloff::Linear => x,
            Falloff::Constant => (x > 0.0) as u32 as f32,
            Falloff::InverseSquare => x * (2.0 - x),
            // whoever uses it multiplies by a random number per element
            Falloff::Random => x,
        }
    }
}
