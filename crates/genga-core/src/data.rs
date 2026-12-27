//! Everything an object can point at, except meshes and materials.

use crate::*;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- light
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Light {
    #[serde(rename = "type")]
    pub kind: LightKind,
    /// linear RGB
    pub color: [f32; 3],
    /// watts for point/spot/area, W/m^2 for sun: same numbers as Blender
    pub energy: f32,
    pub use_temperature: bool,
    /// kelvin; multiplies `color` when `use_temperature`
    pub temperature: f32,
    /// radius of point and spot lights in metres: bigger = softer shadows
    pub shadow_soft_size: f32,
    /// sun only: angular diameter in radians
    pub angle: f32,
    /// spot only: full cone angle in radians
    pub spot_size: f32,
    /// spot only: 0..1 softness of the cone edge
    pub spot_blend: f32,
    /// area only
    pub shape: AreaShape,
    pub size: f32,
    pub size_y: f32,
    pub use_shadow: bool,
    pub diffuse_factor: f32,
    pub specular_factor: f32,
    pub animation: AnimData,
}
impl Default for Light {
    fn default() -> Self {
        Light { kind: LightKind::Point, color: [1.0; 3], energy: 10.0, use_temperature: false, temperature: 6500.0, shadow_soft_size: 0.1, angle: 0.00918, spot_size: 45f32.to_radians(), spot_blend: 0.15, shape: AreaShape::Square, size: 0.25, size_y: 0.25, use_shadow: true, diffuse_factor: 1.0, specular_factor: 1.0, animation: AnimData::default() }
    }
}
impl Light {
    pub fn new(kind: LightKind) -> Self {
        let mut l = Light { kind, ..Default::default() };
        if kind == LightKind::Sun {
            l.energy = 1.0;
        }
        l
    }
    /// colour * temperature
    pub fn effective_color(&self) -> [f32; 3] {
        if !self.use_temperature {
            return self.color;
        }
        let t = color::blackbody(self.temperature);
        std::array::from_fn(|i| self.color[i] * t[i])
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LightKind {
    #[default]
    Point,
    Sun,
    Spot,
    Area,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AreaShape {
    #[default]
    Square,
    Rectangle,
    Disk,
    Ellipse,
}

// ---------------------------------------------------------------- camera
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Camera {
    #[serde(rename = "type")]
    pub kind: CameraKind,
    /// focal length in mm (sensor 36 mm wide): 24 wide, 50 normal, 85 portrait
    pub lens: f32,
    pub sensor_width: f32,
    pub sensor_height: f32,
    pub sensor_fit: SensorFit,
    /// orthographic: visible size in metres along the longer side
    pub ortho_scale: f32,
    pub clip_start: f32,
    pub clip_end: f32,
    pub shift_x: f32,
    pub shift_y: f32,
    pub dof: Dof,
    pub animation: AnimData,
}
impl Default for Camera {
    fn default() -> Self {
        Camera { kind: CameraKind::Persp, lens: 50.0, sensor_width: 36.0, sensor_height: 24.0, sensor_fit: SensorFit::Auto, ortho_scale: 6.0, clip_start: 0.1, clip_end: 1000.0, shift_x: 0.0, shift_y: 0.0, dof: Dof::default(), animation: AnimData::default() }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CameraKind {
    #[default]
    Persp,
    Ortho,
    /// 360 degree equirectangular
    Pano,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SensorFit {
    #[default]
    Auto,
    Horizontal,
    Vertical,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dof {
    pub use_dof: bool,
    /// keeps this object sharp; wins over `focus_distance`
    pub focus_object: Option<String>,
    pub focus_distance: f32,
    pub aperture_fstop: f32,
    /// 0 = round
    pub aperture_blades: u32,
    pub aperture_rotation: f32,
    pub aperture_ratio: f32,
}
impl Default for Dof {
    fn default() -> Self {
        Dof { use_dof: false, focus_object: None, focus_distance: 10.0, aperture_fstop: 2.8, aperture_blades: 0, aperture_rotation: 0.0, aperture_ratio: 1.0 }
    }
}
impl Camera {
    /// Half extent of the view at distance 1 (perspective) or in metres (orthographic).
    pub fn half_extent(&self, width: u32, height: u32) -> Vec2 {
        let (w, h) = (width as f32, height as f32);
        let horizontal = match self.sensor_fit {
            SensorFit::Auto => w >= h,
            SensorFit::Horizontal => true,
            SensorFit::Vertical => false,
        };
        let half = if self.kind == CameraKind::Ortho {
            self.ortho_scale * 0.5
        } else {
            let sensor = if self.sensor_fit == SensorFit::Vertical { self.sensor_height } else { self.sensor_width };
            sensor * 0.5 / self.lens.max(0.1)
        };
        if horizontal { vec2(half, half * h / w) } else { vec2(half * w / h, half) }
    }
}

// ---------------------------------------------------------------- curve
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curve {
    pub dimensions: CurveDimensions,
    pub splines: Vec<Spline>,
    pub resolution_u: u32,
    /// radius of the round tube around the curve; 0 = no tube
    pub bevel_depth: f32,
    pub bevel_resolution: u32,
    /// curve object used as the cross-section instead of a circle
    pub bevel_object: Option<String>,
    pub taper_object: Option<String>,
    pub extrude: f32,
    pub offset: f32,
    pub use_fill_caps: bool,
    /// draw only this part of the length, 0..1 (animate to "grow" a line)
    pub bevel_factor_start: f32,
    pub bevel_factor_end: f32,
    pub materials: Vec<Option<String>>,
    pub animation: AnimData,
}
impl Default for Curve {
    fn default() -> Self {
        Curve { dimensions: CurveDimensions::ThreeD, splines: vec![], resolution_u: 12, bevel_depth: 0.0, bevel_resolution: 4, bevel_object: None, taper_object: None, extrude: 0.0, offset: 0.0, use_fill_caps: false, bevel_factor_start: 0.0, bevel_factor_end: 1.0, materials: vec![], animation: AnimData::default() }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurveDimensions {
    #[serde(rename = "2D")]
    TwoD,
    #[default]
    #[serde(rename = "3D")]
    ThreeD,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spline {
    #[serde(rename = "type")]
    pub kind: SplineKind,
    pub points: Vec<CurvePoint>,
    pub use_cyclic: bool,
    /// NURBS
    pub order: u32,
    pub use_endpoint: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SplineKind {
    #[default]
    Bezier,
    Poly,
    Nurbs,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CurvePoint {
    pub co: Vec3,
    pub handle_left: Vec3,
    pub handle_right: Vec3,
    pub handle_left_type: HandleType,
    pub handle_right_type: HandleType,
    /// scales `bevel_depth`
    pub radius: f32,
    /// radians
    pub tilt: f32,
    /// NURBS weight
    pub weight: f32,
}
impl Default for CurvePoint {
    fn default() -> Self {
        CurvePoint { co: Vec3::ZERO, handle_left: Vec3::ZERO, handle_right: Vec3::ZERO, handle_left_type: HandleType::Auto, handle_right_type: HandleType::Auto, radius: 1.0, tilt: 0.0, weight: 1.0 }
    }
}

// ---------------------------------------------------------------- text
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextData {
    pub body: String,
    /// a font file, a family name installed on this machine, or `None` for the built-in font
    pub font: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub size: f32,
    pub align_x: AlignX,
    pub align_y: AlignY,
    pub space_character: f32,
    /// factor for the width of spaces
    pub space_word: f32,
    pub space_line: f32,
    /// slant: how far letters lean to the right per unit of height
    pub shear: f32,
    /// make letters thicker (or thinner when negative) by this much
    pub offset: f32,
    pub extrude: f32,
    pub bevel_depth: f32,
    pub bevel_resolution: u32,
    /// wrap lines at this width in metres; 0 = no wrapping
    pub width: f32,
    pub materials: Vec<Option<String>>,
    pub animation: AnimData,
}
impl Default for TextData {
    fn default() -> Self {
        TextData { body: "Text".into(), font: None, bold: false, italic: false, size: 1.0, align_x: AlignX::Left, align_y: AlignY::TopBaseline, space_character: 1.0, space_word: 1.0, space_line: 1.0, shear: 0.0, offset: 0.0, extrude: 0.0, bevel_depth: 0.0, bevel_resolution: 0, width: 0.0, materials: vec![], animation: AnimData::default() }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AlignX {
    #[default]
    Left,
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AlignY {
    #[default]
    TopBaseline,
    Top,
    Center,
    Bottom,
}

// ---------------------------------------------------------------- armature
/// A skeleton. Bone rest positions are in the armature object's space.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Armature {
    pub bones: IndexMap<String, Bone>,
    /// Standard human bone (see [`HUMAN_BONES`]) -> the bone of this armature that plays it. This is
    /// what lets poses, walks, mocap and lip-sync work on any character.
    pub humanoid: IndexMap<String, String>,
    /// named faces and mouth shapes: "happy", "blink", "aa"...
    pub expressions: IndexMap<String, Expression>,
    /// hair, skirts, ribbons: bones that swing by themselves
    pub springs: Vec<SpringChain>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bone {
    pub parent: Option<String>,
    pub head: Vec3,
    pub tail: Vec3,
    /// radians around the bone's length, Blender's definition
    pub roll: f32,
    /// head stays glued to the parent's tail
    pub use_connect: bool,
    pub use_deform: bool,
    pub hide: bool,
    pub use_inherit_rotation: bool,
    pub inherit_scale: InheritScale,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InheritScale {
    #[default]
    Full,
    /// the parent's scale without the shear that rotation would add
    FixShear,
    /// the parent's scale along the child's own axes
    Aligned,
    /// uniform scale by the parent's change of volume
    Average,
    None,
}
impl Default for Bone {
    fn default() -> Self {
        Bone { parent: None, head: Vec3::ZERO, tail: Vec3::Z, roll: 0.0, use_connect: false, use_deform: true, hide: false, use_inherit_rotation: true, inherit_scale: InheritScale::Full }
    }
}
impl Bone {
    pub fn length(&self) -> f32 {
        (self.tail - self.head).length()
    }
    /// Rest orientation: +Y along the bone, rolled like Blender does it.
    pub fn rest_rotation(&self) -> Quat {
        let d = (self.tail - self.head).normalize_or(Vec3::Y);
        let base = if d.y < -0.99999 { Quat::from_rotation_z(std::f32::consts::PI) } else { Quat::from_rotation_arc(Vec3::Y, d) };
        Quat::from_axis_angle(d, self.roll) * base
    }
    /// Bone space -> armature space, at rest.
    pub fn rest_matrix(&self) -> Mat4 {
        Mat4::from_rotation_translation(self.rest_rotation(), self.head)
    }
    /// The roll that makes the bone's local Z point as close to `z` as possible.
    pub fn roll_for_z(&self, z: Vec3) -> f32 {
        let q = Bone { roll: 0.0, ..self.clone() }.rest_rotation();
        let y = q * Vec3::Y;
        let want = (z - y * z.dot(y)).normalize_or(q * Vec3::Z);
        let have = q * Vec3::Z;
        have.cross(want).dot(y).atan2(have.dot(want))
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Expression {
    /// shape keys to move, on any object of the character
    pub shape_keys: Vec<ShapeBind>,
    /// material colours or UV shifts to change
    pub materials: Vec<MaterialBind>,
    /// bones to move or enlarge: what a drawing cheats, like wider shoulders or a big hand near the lens
    pub bones: Vec<BoneBind>,
    pub is_binary: bool,
    /// what this expression does to blink*, look* and the mouth shapes (aa, ih, ou, ee, oh) while it shows
    pub override_blink: ExpressionOverride,
    pub override_look_at: ExpressionOverride,
    pub override_mouth: ExpressionOverride,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExpressionOverride {
    #[default]
    None,
    /// off as soon as this expression is above 0
    Block,
    /// fades out as this expression fades in
    Blend,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapeBind {
    pub object: String,
    pub shape_key: String,
    pub weight: f32,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialBind {
    pub material: String,
    /// node property path inside the material
    pub path: String,
    pub value: Vec<f32>,
}
/// Added to whatever pose the bone has; everything below the bone goes along.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoneBind {
    pub bone: String,
    /// metres in the armature's rest space, carried along by the bone's parent; also for connected bones
    pub location: Vec3,
    /// factor of the size
    pub scale: f32,
}
impl Default for BoneBind {
    fn default() -> Self {
        BoneBind { bone: String::new(), location: Vec3::ZERO, scale: 1.0 }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpringChain {
    pub name: String,
    /// root to tip
    pub bones: Vec<String>,
    /// pull back to the posed direction
    pub stiffness: f32,
    pub drag: f32,
    /// metres per second^2 scaled like VRM's gravityPower
    pub gravity: f32,
    pub gravity_dir: Vec3,
    pub radius: f32,
    pub colliders: Vec<SpringCollider>,
    /// a skirt: hangs straight down from the hips over legs that stand or walk, and lies on thighs that are lifted
    pub hang: bool,
    /// how much the air pulls, wind as well as the air one runs through: 1 = all of it (VRM), 0 = none
    pub air: f32,
    /// how far the first bone may swing outward, away from the body, from where it rests on its parent: degrees, 0 = any
    pub limit: f32,
}
impl Default for SpringChain {
    fn default() -> Self {
        SpringChain { name: String::new(), bones: vec![], stiffness: 1.0, drag: 0.4, gravity: 0.0, gravity_dir: Vec3::NEG_Z, radius: 0.02, colliders: vec![], hang: false, air: 1.0, limit: 0.0 }
    }
}
/// A sphere (or capsule when `tail` differs from `offset`) that springs may not enter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpringCollider {
    pub bone: String,
    /// in bone space
    pub offset: Vec3,
    pub tail: Vec3,
    pub radius: f32,
}

/// Standard human bone names (the VRM 1.0 humanoid set).
pub const HUMAN_BONES: &[&str] = &[
    "hips", "spine", "chest", "upperChest", "neck", "head", "leftEye", "rightEye", "jaw",
    "leftUpperLeg", "leftLowerLeg", "leftFoot", "leftToes", "rightUpperLeg", "rightLowerLeg", "rightFoot", "rightToes",
    "leftShoulder", "leftUpperArm", "leftLowerArm", "leftHand", "rightShoulder", "rightUpperArm", "rightLowerArm", "rightHand",
    "leftThumbMetacarpal", "leftThumbProximal", "leftThumbDistal", "leftIndexProximal", "leftIndexIntermediate", "leftIndexDistal",
    "leftMiddleProximal", "leftMiddleIntermediate", "leftMiddleDistal", "leftRingProximal", "leftRingIntermediate", "leftRingDistal",
    "leftLittleProximal", "leftLittleIntermediate", "leftLittleDistal",
    "rightThumbMetacarpal", "rightThumbProximal", "rightThumbDistal", "rightIndexProximal", "rightIndexIntermediate", "rightIndexDistal",
    "rightMiddleProximal", "rightMiddleIntermediate", "rightMiddleDistal", "rightRingProximal", "rightRingIntermediate", "rightRingDistal",
    "rightLittleProximal", "rightLittleIntermediate", "rightLittleDistal",
];
/// Expression names every character should offer (VRM 1.0 presets).
pub const EXPRESSIONS: &[&str] = &[
    "happy", "angry", "sad", "relaxed", "surprised", "aa", "ih", "ou", "ee", "oh", "blink", "blinkLeft", "blinkRight", "lookUp", "lookDown", "lookLeft", "lookRight", "neutral",
];

// ---------------------------------------------------------------- images, sounds, collections
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Image {
    /// file on disk, relative to the .genga file; empty when `packed` or generated
    pub filepath: String,
    /// the encoded file itself (PNG, JPEG, HDR, EXR...) carried inside the document
    pub packed: Buf<u8>,
    pub colorspace: ColorSpace,
    /// solid or checker image made on the fly when there is no file
    pub generated: Option<GeneratedImage>,
    /// for numbered sequences and movies used as textures
    pub frame_duration: u32,
    pub frame_start: i32,
}
impl Default for Image {
    fn default() -> Self {
        Image { filepath: String::new(), packed: Buf::new(), colorspace: ColorSpace::Srgb, generated: None, frame_duration: 1, frame_start: 1 }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSpace {
    #[default]
    #[serde(rename = "sRGB")]
    Srgb,
    /// normal maps, roughness, masks
    #[serde(rename = "Non-Color")]
    NonColor,
    #[serde(rename = "Linear Rec.709", alias = "Linear")]
    Linear,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneratedImage {
    pub width: u32,
    pub height: u32,
    pub color: [f32; 4],
    pub uv_grid: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub filepath: String,
    pub packed: Buf<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collection {
    pub objects: Vec<String>,
    pub children: Vec<String>,
    pub hide_viewport: bool,
    pub hide_render: bool,
    /// the point of the collection that sits on the empty when it is instanced
    pub instance_offset: Vec3,
}

/// Background and ambient light, as a node tree ending in World Output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct World {
    pub node_tree: NodeTree,
    /// fog: 0 = off; metres until things fade out
    pub mist_start: f32,
    pub mist_depth: f32,
    pub use_mist: bool,
    pub mist_color: [f32; 3],
    pub animation: AnimData,
}
impl Default for World {
    fn default() -> Self {
        World { node_tree: NodeTree::world_color([0.0509; 3], 1.0), mist_start: 5.0, mist_depth: 25.0, use_mist: false, mist_color: [0.6, 0.7, 0.8], animation: AnimData::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bone_y_runs_along_the_bone_and_roll_aims_z() {
        for tail in [vec3(0.0, 0.0, 1.0), vec3(1.0, 0.2, -0.4), vec3(0.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0)] {
            let mut b = Bone { tail, ..Default::default() };
            assert!((b.rest_rotation() * Vec3::Y).abs_diff_eq(tail.normalize(), 1e-4), "{tail}");
            b.roll = b.roll_for_z(Vec3::X + Vec3::Z * 0.3);
            let y = tail.normalize();
            let want = (Vec3::X + Vec3::Z * 0.3) - y * (Vec3::X + Vec3::Z * 0.3).dot(y);
            assert!((b.rest_rotation() * Vec3::Z).dot(want.normalize()) > 0.999, "{tail}");
        }
    }
    #[test]
    fn camera_fit_follows_the_longer_side() {
        let c = Camera::default();
        let wide = c.half_extent(1920, 1080);
        let tall = c.half_extent(1080, 1920);
        assert!((wide.x - 0.36).abs() < 1e-5 && (tall.y - 0.36).abs() < 1e-5);
    }
}
