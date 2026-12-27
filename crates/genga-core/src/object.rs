//! Objects: something with a place in the scene. What it *is* lives in a datablock it points to.

use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Object {
    #[serde(flatten)]
    pub data: ObjectData,

    pub location: Vec3,
    pub rotation_mode: RotationMode,
    /// radians; used unless `rotation_mode` is QUATERNION or AXIS_ANGLE
    pub rotation_euler: Vec3,
    /// JSON and F-curves use Blender's order (w, x, y, z)
    #[serde(with = "quat_wxyz")]
    pub rotation_quaternion: Quat,
    /// angle, x, y, z
    pub rotation_axis_angle: [f32; 4],
    pub scale: Vec3,

    pub parent: Option<String>,
    /// attach to this bone of the parent armature (at its tail, like Blender)
    pub parent_bone: Option<String>,
    pub matrix_parent_inverse: Mat4,

    /// per slot; `None` falls back to the mesh's own material for that slot
    pub materials: Vec<Option<String>>,
    pub modifiers: Vec<Modifier>,
    pub constraints: Vec<Constraint>,
    /// shape key name -> value (0 = off, 1 = full)
    pub shape_keys: IndexMap<String, f32>,
    /// armatures only: how each bone is posed. Bones that are not listed are at rest.
    pub pose: Pose,
    /// armatures only: how strongly each of [`Armature::expressions`] shows, 0..1
    pub expressions: IndexMap<String, f32>,

    pub hide_viewport: bool,
    pub hide_render: bool,
    pub hide_select: bool,
    pub visible_camera: bool,
    pub visible_diffuse: bool,
    pub visible_glossy: bool,
    pub visible_transmission: bool,
    pub visible_shadow: bool,
    /// only shadows and reflections of this object show (for compositing over footage)
    pub is_shadow_catcher: bool,
    pub is_holdout: bool,

    /// linear RGBA; Object Info node and solid view "object colour"
    pub color: [f32; 4],
    pub pass_index: i32,
    pub display_type: DisplayType,
    pub show_name: bool,
    pub show_in_front: bool,
    pub show_wire: bool,
    pub empty_display_type: EmptyDisplay,
    pub empty_display_size: f32,

    /// empties only: draw a copy of this collection here
    pub instance_collection: Option<String>,

    pub rigid_body: Option<RigidBody>,
    pub force_field: Option<ForceField>,
    pub particle_systems: Vec<ParticleSystem>,

    pub animation: AnimData,
    /// free-form custom properties
    pub props: serde_json::Map<String, Value>,
}

impl Default for Object {
    fn default() -> Self {
        Object {
            data: ObjectData::Empty,
            location: Vec3::ZERO,
            rotation_mode: RotationMode::Xyz,
            rotation_euler: Vec3::ZERO,
            rotation_quaternion: Quat::IDENTITY,
            rotation_axis_angle: [0.0, 0.0, 1.0, 0.0],
            scale: Vec3::ONE,
            parent: None,
            parent_bone: None,
            matrix_parent_inverse: Mat4::IDENTITY,
            materials: vec![],
            modifiers: vec![],
            constraints: vec![],
            shape_keys: IndexMap::new(),
            pose: Pose::default(),
            expressions: IndexMap::new(),
            hide_viewport: false,
            hide_render: false,
            hide_select: false,
            visible_camera: true,
            visible_diffuse: true,
            visible_glossy: true,
            visible_transmission: true,
            visible_shadow: true,
            is_shadow_catcher: false,
            is_holdout: false,
            color: [1.0; 4],
            pass_index: 0,
            display_type: DisplayType::Textured,
            show_name: false,
            show_in_front: false,
            show_wire: false,
            empty_display_type: EmptyDisplay::PlainAxes,
            empty_display_size: 1.0,
            instance_collection: None,
            rigid_body: None,
            force_field: None,
            particle_systems: vec![],
            animation: AnimData::default(),
            props: Default::default(),
        }
    }
}

/// `{"type": "MESH", "data": "Cube"}`
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ObjectData {
    #[default]
    Empty,
    Mesh(String),
    Curve(String),
    /// 3D text (Blender calls the type FONT)
    Font(String),
    Light(String),
    Camera(String),
    Armature(String),
}
impl ObjectData {
    /// Blender's type name: "MESH", "LIGHT", ...
    pub fn type_name(&self) -> &'static str {
        match self {
            ObjectData::Empty => "EMPTY",
            ObjectData::Mesh(_) => "MESH",
            ObjectData::Curve(_) => "CURVE",
            ObjectData::Font(_) => "FONT",
            ObjectData::Light(_) => "LIGHT",
            ObjectData::Camera(_) => "CAMERA",
            ObjectData::Armature(_) => "ARMATURE",
        }
    }
    /// Name of the datablock, if this type has one.
    pub fn name(&self) -> Option<&str> {
        match self {
            ObjectData::Empty => None,
            ObjectData::Mesh(n) | ObjectData::Curve(n) | ObjectData::Font(n) | ObjectData::Light(n) | ObjectData::Camera(n) | ObjectData::Armature(n) => Some(n),
        }
    }
    pub fn name_mut(&mut self) -> Option<&mut String> {
        match self {
            ObjectData::Empty => None,
            ObjectData::Mesh(n) | ObjectData::Curve(n) | ObjectData::Font(n) | ObjectData::Light(n) | ObjectData::Camera(n) | ObjectData::Armature(n) => Some(n),
        }
    }
    /// Does it produce triangles?
    pub fn is_geometry(&self) -> bool {
        matches!(self, ObjectData::Mesh(_) | ObjectData::Curve(_) | ObjectData::Font(_))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DisplayType {
    #[default]
    Textured,
    Solid,
    Wire,
    Bounds,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EmptyDisplay {
    #[default]
    PlainAxes,
    Arrows,
    SingleArrow,
    Circle,
    Cube,
    Sphere,
    Cone,
}

impl Object {
    pub fn new(data: ObjectData) -> Self {
        Object { data, ..Default::default() }
    }
    /// Current rotation whatever the mode.
    pub fn rotation(&self) -> Quat {
        rotation_of(self.rotation_mode, self.rotation_euler, self.rotation_quaternion, self.rotation_axis_angle)
    }
    /// Set rotation in whatever mode the object uses; Euler angles stay close to the current ones.
    pub fn set_rotation(&mut self, q: Quat) {
        set_rotation_of(self.rotation_mode, &mut self.rotation_euler, &mut self.rotation_quaternion, &mut self.rotation_axis_angle, q);
    }
    /// location * rotation * scale, before parent and constraints (Blender's `matrix_basis`)
    pub fn matrix_basis(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation(), self.location)
    }
    pub fn set_matrix_basis(&mut self, m: &Mat4) {
        let (t, r, s) = decompose(m);
        self.location = t;
        self.scale = s;
        self.set_rotation(r);
    }
    pub fn modifier(&self, name: &str) -> Result<&Modifier> {
        self.modifiers.iter().find(|m| m.name == name).ok_or_else(|| Error::not_found("modifier", name, self.modifiers.iter().map(|m| &*m.name)))
    }
    /// Effective material name for a slot.
    pub fn material_slot<'a>(&'a self, mesh_materials: &'a [Option<String>], slot: usize) -> Option<&'a str> {
        self.materials.get(slot).and_then(|m| m.as_deref()).or_else(|| mesh_materials.get(slot).and_then(|m| m.as_deref()))
    }
}

pub(crate) fn rotation_of(mode: RotationMode, e: Vec3, q: Quat, aa: [f32; 4]) -> Quat {
    match mode {
        RotationMode::Quaternion => q.normalize(),
        RotationMode::AxisAngle => vec3(aa[1], aa[2], aa[3]).try_normalize().map_or(Quat::IDENTITY, |a| Quat::from_axis_angle(a, aa[0])),
        m => euler_to_quat(e, m),
    }
}
pub(crate) fn set_rotation_of(mode: RotationMode, e: &mut Vec3, q: &mut Quat, aa: &mut [f32; 4], r: Quat) {
    match mode {
        RotationMode::Quaternion => *q = if q.dot(r) < 0.0 { -r } else { r },
        RotationMode::AxisAngle => {
            let (a, t) = r.to_axis_angle();
            *aa = [t, a.x, a.y, a.z];
        }
        m => *e = quat_to_euler_near(r, m, *e),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pose {
    pub bones: IndexMap<String, PoseBone>,
}

/// A bone's offset from its rest pose, in the bone's own axes (Y runs along the bone).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PoseBone {
    pub location: Vec3,
    pub rotation_mode: RotationMode,
    #[serde(with = "quat_wxyz")]
    pub rotation_quaternion: Quat,
    pub rotation_euler: Vec3,
    pub rotation_axis_angle: [f32; 4],
    pub scale: Vec3,
    pub constraints: Vec<Constraint>,
    /// 0..1: how much IK with `use_stretch` may lengthen this bone; 0 = never
    pub ik_stretch: f32,
}
impl Default for PoseBone {
    fn default() -> Self {
        PoseBone {
            location: Vec3::ZERO,
            rotation_mode: RotationMode::Quaternion,
            rotation_quaternion: Quat::IDENTITY,
            rotation_euler: Vec3::ZERO,
            rotation_axis_angle: [0.0, 0.0, 1.0, 0.0],
            scale: Vec3::ONE,
            constraints: vec![],
            ik_stretch: 0.0,
        }
    }
}
impl PoseBone {
    pub fn rotation(&self) -> Quat {
        rotation_of(self.rotation_mode, self.rotation_euler, self.rotation_quaternion, self.rotation_axis_angle)
    }
    pub fn set_rotation(&mut self, q: Quat) {
        set_rotation_of(self.rotation_mode, &mut self.rotation_euler, &mut self.rotation_quaternion, &mut self.rotation_axis_angle, q);
    }
    pub fn matrix_basis(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation(), self.location)
    }
}

/// `[w, x, y, z]`, the order Blender's API and files use.
pub mod quat_wxyz {
    use glam::Quat;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(q: &Quat, s: S) -> Result<S::Ok, S::Error> {
        [q.w, q.x, q.y, q.z].serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Quat, D::Error> {
        let [w, x, y, z] = <[f32; 4]>::deserialize(d)?;
        Ok(Quat::from_xyzw(x, y, z, w))
    }
}

/// Something that changes an object's (or bone's) transform after its own location/rotation/scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mute: bool,
    /// 0..1
    #[serde(default = "one")]
    pub influence: f32,
    /// the space the owner's transform is changed in
    #[serde(default)]
    pub owner_space: Space,
    /// the space the target's transform is read in
    #[serde(default)]
    pub target_space: Space,
    /// bone targets: 0 = the bone's head, 1 = its tail
    #[serde(default)]
    pub head_tail: f32,
    #[serde(flatten)]
    pub kind: ConstraintKind,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Space {
    #[default]
    World,
    /// what the owner's own location/rotation/scale say: without parents and, for bones, without the rest pose
    Local,
    /// bones only: like LOCAL, but with the rest pose kept in
    LocalWithParent,
    /// bones only: the armature object's space
    Pose,
    /// bone targets only: the target's local change, turned into the axes of the owner's rest pose
    LocalOwnerOrient,
}
fn one() -> f32 { 1.0 }
fn yes() -> bool { true }
fn t_neg_z() -> TrackAxis { TrackAxis::NegativeZ }
fn t_y() -> TrackAxis { TrackAxis::Y }
fn t_neg_y() -> TrackAxis { TrackAxis::NegativeY }

/// Target: an object, or a bone of an armature object when `subtarget` is set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConstraintKind {
    CopyLocation { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default = "yes")] use_x: bool, #[serde(default = "yes")] use_y: bool, #[serde(default = "yes")] use_z: bool, #[serde(default)] use_offset: bool, #[serde(default)] invert_x: bool, #[serde(default)] invert_y: bool, #[serde(default)] invert_z: bool },
    CopyRotation { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default = "yes")] use_x: bool, #[serde(default = "yes")] use_y: bool, #[serde(default = "yes")] use_z: bool, #[serde(default)] invert_x: bool, #[serde(default)] invert_y: bool, #[serde(default)] invert_z: bool, #[serde(default)] mix_mode: MixMode },
    /// with `use_offset` the own scale is multiplied by the target's
    CopyScale { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default = "yes")] use_x: bool, #[serde(default = "yes")] use_y: bool, #[serde(default = "yes")] use_z: bool, #[serde(default)] use_offset: bool, #[serde(default = "one")] power: f32 },
    CopyTransforms { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default)] mix_mode: MixMode },
    /// `None` = no limit on that side
    LimitLocation { #[serde(default)] min: [Option<f32>; 3], #[serde(default)] max: [Option<f32>; 3] },
    /// radians
    LimitRotation { #[serde(default)] min: [Option<f32>; 3], #[serde(default)] max: [Option<f32>; 3] },
    LimitScale { #[serde(default)] min: [Option<f32>; 3], #[serde(default)] max: [Option<f32>; 3] },
    LimitDistance { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default)] distance: f32, #[serde(default)] limit_mode: LimitMode },
    /// point `track_axis` at the target, keep `up_axis` up. Cameras: NEGATIVE_Z and Y.
    TrackTo { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default = "t_neg_z")] track_axis: TrackAxis, #[serde(default = "t_y")] up_axis: TrackAxis },
    /// shortest rotation that points `track_axis` at the target
    DampedTrack { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default = "t_y")] track_axis: TrackAxis },
    LockedTrack { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default = "t_y")] track_axis: TrackAxis, #[serde(default = "t_y")] lock_axis: TrackAxis },
    /// stretch along Y to reach the target; `rest_length` 0 = measure at rest
    StretchTo { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default)] rest_length: f32, #[serde(default = "one")] bulge: f32, #[serde(default)] keep_axis: KeepAxis },
    /// ride along a curve object. `offset_factor` 0..1 is the place on the curve (animate it).
    FollowPath { #[serde(default)] target: Option<String>, #[serde(default)] offset_factor: f32, #[serde(default)] use_curve_follow: bool, #[serde(default = "t_y")] forward_axis: TrackAxis, #[serde(default = "t_neg_y")] up_axis: TrackAxis },
    ChildOf { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default)] inverse_matrix: Mat4 },
    /// bones only: bend `chain_count` bones (0 = up to the root) so this bone's tail reaches the target
    Ik { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default)] pole_target: Option<String>, #[serde(default)] pole_subtarget: String, /** radians */ #[serde(default)] pole_angle: f32, #[serde(default)] chain_count: u32, #[serde(default)] use_rotation: bool, #[serde(default = "yes")] use_stretch: bool },
    /// never go below the target's plane
    Floor { #[serde(default)] target: Option<String>, #[serde(default)] subtarget: String, #[serde(default)] offset: f32 },
    Shrinkwrap { #[serde(default)] target: Option<String>, #[serde(default)] distance: f32, #[serde(default)] wrap_mode: WrapSide },
    /// follow several bones or objects at once, the way a skin follows its bones
    Armature { #[serde(default)] targets: Vec<WeightedTarget> },
}
/// How a copied rotation or transform meets the own one. ADD is for rotations; FULL and SPLIT are
/// for whole transforms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MixMode {
    #[default]
    Replace,
    /// add the angles
    #[serde(alias = "OFFSET")]
    Add,
    /// as if the target were the parent
    Before,
    /// as if the target were the child
    After,
    /// the same by plain matrix multiplication, which can shear
    BeforeFull,
    AfterFull,
    /// location, rotation and scale each on their own
    BeforeSplit,
    AfterSplit,
}
/// How a stretched owner is rolled around its length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum KeepAxis {
    /// by the shortest turn
    #[default]
    SwingY,
    /// X stays in the plane it was in
    PlaneX,
    PlaneZ,
}
/// Where a shrinkwrapped owner may be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WrapSide {
    /// on the surface, `distance` away on the side it is on
    #[default]
    OnSurface,
    /// inside is fine; from outside it goes to the surface
    Inside,
    /// outside is fine; from inside it goes to the surface
    Outside,
    /// always on the surface, `distance` outside
    OutsideSurface,
    AboveSurface,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeightedTarget {
    pub target: Option<String>,
    pub subtarget: String,
    /// shares; they need not add up to 1
    pub weight: f32,
    /// world to target where it does not move the owner: its place at rest, inverted
    pub inverse_matrix: Mat4,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LimitMode {
    #[default]
    #[serde(rename = "LIMITDIST_INSIDE")]
    Inside,
    #[serde(rename = "LIMITDIST_OUTSIDE")]
    Outside,
    #[serde(rename = "LIMITDIST_ONSURFACE")]
    OnSurface,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackAxis {
    #[serde(rename = "X", alias = "TRACK_X", alias = "UP_X", alias = "FORWARD_X", alias = "LOCK_X")]
    X,
    #[serde(rename = "Y", alias = "TRACK_Y", alias = "UP_Y", alias = "FORWARD_Y", alias = "LOCK_Y")]
    Y,
    #[serde(rename = "Z", alias = "TRACK_Z", alias = "UP_Z", alias = "FORWARD_Z", alias = "LOCK_Z")]
    Z,
    #[serde(rename = "NEGATIVE_X", alias = "TRACK_NEGATIVE_X", alias = "TRACK_FORWARD_X")]
    NegativeX,
    #[serde(rename = "NEGATIVE_Y", alias = "TRACK_NEGATIVE_Y", alias = "TRACK_FORWARD_Y")]
    NegativeY,
    #[serde(rename = "NEGATIVE_Z", alias = "TRACK_NEGATIVE_Z", alias = "TRACK_FORWARD_Z")]
    NegativeZ,
}
impl TrackAxis {
    pub fn vec(self) -> Vec3 {
        match self {
            TrackAxis::X => Vec3::X,
            TrackAxis::Y => Vec3::Y,
            TrackAxis::Z => Vec3::Z,
            TrackAxis::NegativeX => Vec3::NEG_X,
            TrackAxis::NegativeY => Vec3::NEG_Y,
            TrackAxis::NegativeZ => Vec3::NEG_Z,
        }
    }
}
impl Constraint {
    pub fn new(kind: ConstraintKind) -> Self {
        Constraint { name: kind.label().into(), mute: false, influence: 1.0, owner_space: Space::World, target_space: Space::World, head_tail: 0.0, kind }
    }
}
impl ConstraintKind {
    pub const TYPES: &'static [&'static str] = &[
        "COPY_LOCATION", "COPY_ROTATION", "COPY_SCALE", "COPY_TRANSFORMS", "LIMIT_LOCATION", "LIMIT_ROTATION", "LIMIT_SCALE", "LIMIT_DISTANCE", "TRACK_TO", "DAMPED_TRACK",
        "LOCKED_TRACK", "STRETCH_TO", "FOLLOW_PATH", "CHILD_OF", "IK", "FLOOR", "SHRINKWRAP", "ARMATURE",
    ];
    /// `"TRACK_TO"` -> that constraint with default settings and no target.
    pub fn from_type(ty: &str) -> Result<ConstraintKind> {
        serde_json::from_value(json!({ "type": ty })).map_err(|_| Error::not_found("constraint type", ty, Self::TYPES.iter().copied()))
    }
    /// Name shown for a new constraint, and its Blender type string.
    pub fn label(&self) -> &'static str {
        use ConstraintKind::*;
        match self {
            CopyLocation { .. } => "Copy Location",
            CopyRotation { .. } => "Copy Rotation",
            CopyScale { .. } => "Copy Scale",
            CopyTransforms { .. } => "Copy Transforms",
            LimitLocation { .. } => "Limit Location",
            LimitRotation { .. } => "Limit Rotation",
            LimitScale { .. } => "Limit Scale",
            LimitDistance { .. } => "Limit Distance",
            TrackTo { .. } => "Track To",
            DampedTrack { .. } => "Damped Track",
            LockedTrack { .. } => "Locked Track",
            StretchTo { .. } => "Stretch To",
            FollowPath { .. } => "Follow Path",
            ChildOf { .. } => "Child Of",
            Ik { .. } => "IK",
            Floor { .. } => "Floor",
            Shrinkwrap { .. } => "Shrinkwrap",
            Armature { .. } => "Armature",
        }
    }
    /// (object, bone) names this constraint depends on
    pub fn targets(&self) -> Vec<(&str, &str)> {
        use ConstraintKind::*;
        match self {
            CopyLocation { target, subtarget, .. } | CopyRotation { target, subtarget, .. } | CopyScale { target, subtarget, .. } | CopyTransforms { target, subtarget, .. }
            | LimitDistance { target, subtarget, .. } | TrackTo { target, subtarget, .. } | DampedTrack { target, subtarget, .. } | LockedTrack { target, subtarget, .. }
            | StretchTo { target, subtarget, .. } | ChildOf { target, subtarget, .. } | Floor { target, subtarget, .. } => target.iter().map(|t| (&**t, &**subtarget)).collect(),
            FollowPath { target, .. } | Shrinkwrap { target, .. } => target.iter().map(|t| (&**t, "")).collect(),
            Ik { target, subtarget, pole_target, pole_subtarget, .. } => target.iter().map(|t| (&**t, &**subtarget)).chain(pole_target.iter().map(|t| (&**t, &**pole_subtarget))).collect(),
            Armature { targets } => targets.iter().filter_map(|t| Some((t.target.as_deref()?, &*t.subtarget))).collect(),
            LimitLocation { .. } | LimitRotation { .. } | LimitScale { .. } => vec![],
        }
    }
    pub fn target_mut(&mut self) -> Vec<&mut Option<String>> {
        use ConstraintKind::*;
        match self {
            CopyLocation { target, .. } | CopyRotation { target, .. } | CopyScale { target, .. } | CopyTransforms { target, .. } | LimitDistance { target, .. }
            | TrackTo { target, .. } | DampedTrack { target, .. } | LockedTrack { target, .. } | StretchTo { target, .. } | ChildOf { target, .. } | Floor { target, .. }
            | FollowPath { target, .. } | Shrinkwrap { target, .. } => vec![target],
            Ik { target, pole_target, .. } => vec![target, pole_target],
            Armature { targets } => targets.iter_mut().map(|t| &mut t.target).collect(),
            LimitLocation { .. } | LimitRotation { .. } | LimitScale { .. } => vec![],
        }
    }
}

// ---------------------------------------------------------------- physics settings

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RigidBody {
    /// ACTIVE is moved by physics, PASSIVE only collides
    #[serde(rename = "type")]
    pub kind: RigidBodyKind,
    pub mass: f32,
    pub collision_shape: CollisionShape,
    pub friction: f32,
    pub restitution: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    /// follow the animation until it is switched off (animate this to drop a carried object)
    pub kinematic: bool,
    pub enabled: bool,
    /// start velocity, m/s
    pub initial_velocity: Vec3,
    /// start spin, radians/s
    pub initial_angular_velocity: Vec3,
}
impl Default for RigidBody {
    fn default() -> Self {
        RigidBody { kind: RigidBodyKind::Active, mass: 1.0, collision_shape: CollisionShape::ConvexHull, friction: 0.5, restitution: 0.0, linear_damping: 0.04, angular_damping: 0.1, kinematic: false, enabled: true, initial_velocity: Vec3::ZERO, initial_angular_velocity: Vec3::ZERO }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RigidBodyKind {
    #[default]
    Active,
    Passive,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CollisionShape {
    Box,
    Sphere,
    Capsule,
    Cylinder,
    Cone,
    #[default]
    ConvexHull,
    Mesh,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForceField {
    #[serde(rename = "type")]
    pub kind: ForceKind,
    pub strength: f32,
    pub flow: f32,
    pub noise: f32,
    /// 0 = no falloff
    pub falloff_power: f32,
    /// 0 = unlimited
    pub distance_max: f32,
    pub seed: u32,
}
impl Default for ForceField {
    fn default() -> Self {
        ForceField { kind: ForceKind::Force, strength: 1.0, flow: 0.0, noise: 0.0, falloff_power: 0.0, distance_max: 0.0, seed: 0 }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ForceKind {
    #[default]
    Force,
    /// blows along the object's local +Z
    Wind,
    Vortex,
    Turbulence,
    Drag,
}

/// Emitters: petals, sparks, rain, snow, dust... or hair-style static scatter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParticleSystem {
    pub name: String,
    pub count: u32,
    pub seed: u32,
    pub frame_start: f32,
    pub frame_end: f32,
    /// frames
    pub lifetime: f32,
    /// 0..1
    pub lifetime_random: f32,
    pub emit_from: EmitFrom,
    /// m/s along the surface normal
    pub normal_velocity: f32,
    /// m/s in the object's axes
    pub object_velocity: Vec3,
    /// m/s, random direction
    pub random_velocity: f32,
    /// radians/s
    pub angular_velocity: f32,
    /// multiplies scene gravity
    pub gravity: f32,
    pub drag: f32,
    /// m/s^2 of swirling air
    pub turbulence: f32,
    pub turbulence_scale: f32,
    pub size: f32,
    /// 0..1
    pub size_random: f32,
    /// fraction of the life spent growing in / shrinking out
    pub grow: f32,
    pub shrink: f32,
    /// draw this object at every particle; `None` = built-in `shape`
    pub instance_object: Option<String>,
    pub shape: ParticleShape,
    pub material: Option<String>,
    /// bounce off objects that have a COLLISION modifier or a passive rigid body
    pub collide: bool,
    pub bounce: f32,
}
impl Default for ParticleSystem {
    fn default() -> Self {
        ParticleSystem {
            name: "Particles".into(), count: 1000, seed: 0, frame_start: 1.0, frame_end: 200.0, lifetime: 50.0, lifetime_random: 0.0, emit_from: EmitFrom::Face,
            normal_velocity: 1.0, object_velocity: Vec3::ZERO, random_velocity: 0.0, angular_velocity: 0.0, gravity: 1.0, drag: 0.0, turbulence: 0.0, turbulence_scale: 1.0,
            size: 0.05, size_random: 0.0, grow: 0.0, shrink: 0.0, instance_object: None, shape: ParticleShape::Sphere, material: None, collide: false, bounce: 0.5,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EmitFrom {
    Vert,
    #[default]
    Face,
    Volume,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ParticleShape {
    #[default]
    Sphere,
    Cube,
    /// flat leaf/petal, tumbles
    Petal,
    /// always faces the camera
    Billboard,
    /// stretched along its motion: rain, sparks
    Streak,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_constraint_builds_from_its_type() {
        for t in ConstraintKind::TYPES {
            let c = Constraint::new(ConstraintKind::from_type(t).unwrap_or_else(|e| panic!("{t}: {e}")));
            let v = serde_json::to_value(&c).unwrap();
            assert_eq!(v["type"], *t);
            assert_eq!(serde_json::from_value::<Constraint>(v).unwrap(), c);
        }
    }
    #[test]
    fn object_json_reads_like_blender() {
        let o = Object { rotation_quaternion: Quat::from_xyzw(0.1, 0.2, 0.3, 0.9), ..Object::new(ObjectData::Mesh("Cube".into())) };
        let v = serde_json::to_value(&o).unwrap();
        assert_eq!((v["type"].as_str(), v["data"].as_str()), (Some("MESH"), Some("Cube")));
        assert!((v["rotation_quaternion"][0].as_f64().unwrap() - 0.9).abs() < 1e-6, "w comes first");
        assert_eq!(serde_json::from_value::<Object>(v).unwrap(), o);
        assert_eq!(serde_json::from_value::<Object>(json!({"type": "EMPTY"})).unwrap(), Object::default());
        assert_eq!(serde_json::from_value::<Object>(json!({})).unwrap_err().to_string().contains("type"), true);
    }
}
