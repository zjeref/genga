//! Modifiers: non-destructive geometry changes, applied top to bottom. Type strings, field names
//! and defaults follow Blender. The algorithms are in `genga-geo` (and `genga-sim` for physics).

use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Modifier {
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub show_viewport: bool,
    #[serde(default = "yes")]
    pub show_render: bool,
    #[serde(flatten)]
    pub kind: ModifierKind,
}
fn yes() -> bool { true }
fn d0_5() -> f32 { 0.5 }
fn d1() -> f32 { 1.0 }
fn d0_1() -> f32 { 0.1 }
fn d0_01() -> f32 { 0.01 }
fn d0_001() -> f32 { 0.001 }
fn d0_02() -> f32 { 0.02 }
fn d_neg1() -> f32 { -1.0 }
fn d5() -> f32 { 5f32.to_radians() }
fn d30() -> f32 { 30f32.to_radians() }
fn d45() -> f32 { 45f32.to_radians() }
fn d360() -> f32 { std::f32::consts::TAU }
fn u1() -> u32 { 1 }
fn u2() -> u32 { 2 }
fn u7() -> u32 { 7 }
fn u16_() -> u32 { 16 }
fn x_only() -> [bool; 3] { [true, false, false] }
fn xyz() -> [bool; 3] { [true; 3] }
fn off_x() -> Vec3 { Vec3::X }
fn axis_z() -> Axis { Axis::Z }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ModifierKind {
    // ---- generate
    Subsurf { #[serde(default = "u1")] levels: u32, #[serde(default = "u2")] render_levels: u32, #[serde(default)] subdivision_type: SubdivisionType, #[serde(default = "yes")] use_creases: bool },
    Mirror { #[serde(default = "x_only")] use_axis: [bool; 3], #[serde(default)] use_bisect_axis: [bool; 3], /** keep the other side of the cut */ #[serde(default)] use_bisect_flip_axis: [bool; 3], #[serde(default)] use_clip: bool, #[serde(default = "yes")] use_mirror_merge: bool, #[serde(default = "d0_001")] merge_threshold: f32, /** the copy uses the texture mirrored along U or V */ #[serde(default)] use_mirror_u: bool, #[serde(default)] use_mirror_v: bool, #[serde(default)] mirror_object: Option<String> },
    Array {
        #[serde(default)] fit_type: ArrayFit, #[serde(default = "u2")] count: u32, #[serde(default)] fit_length: f32, #[serde(default)] curve: Option<String>,
        #[serde(default = "yes")] use_relative_offset: bool, #[serde(default = "off_x")] relative_offset_displace: Vec3,
        #[serde(default)] use_constant_offset: bool, #[serde(default = "off_x")] constant_offset_displace: Vec3,
        #[serde(default)] use_object_offset: bool, #[serde(default)] offset_object: Option<String>,
        #[serde(default)] use_merge_vertices: bool, #[serde(default = "d0_01")] merge_threshold: f32,
    },
    Solidify { #[serde(default = "d0_01")] thickness: f32, #[serde(default = "d_neg1")] offset: f32, #[serde(default)] use_even_offset: bool, #[serde(default = "yes")] use_rim: bool, #[serde(default)] use_rim_only: bool, #[serde(default)] use_flip_normals: bool, #[serde(default)] material_offset: i32, #[serde(default)] vertex_group: String },
    Bevel { #[serde(default = "d0_1")] width: f32, #[serde(default = "u1")] segments: u32, #[serde(default = "d0_5")] profile: f32, #[serde(default)] limit_method: BevelLimit, #[serde(default = "d30")] angle_limit: f32, #[serde(default)] affect: BevelAffect, #[serde(default)] vertex_group: String, #[serde(default)] harden_normals: bool },
    Boolean { #[serde(default)] operation: BooleanOp, #[serde(default)] object: Option<String> },
    Decimate { #[serde(default)] decimate_type: DecimateType, #[serde(default = "d1")] ratio: f32, #[serde(default)] iterations: u32, #[serde(default = "d5")] angle_limit: f32 },
    Remesh { #[serde(default = "d0_1")] voxel_size: f32, #[serde(default)] use_smooth_shade: bool },
    Triangulate {},
    Weld { #[serde(default = "d0_001")] merge_threshold: f32 },
    Wireframe { #[serde(default = "d0_02")] thickness: f32, #[serde(default = "yes")] use_replace: bool, #[serde(default)] use_boundary: bool },
    /// revolve around `axis`
    Screw { #[serde(default = "d360")] angle: f32, #[serde(default)] screw_offset: f32, #[serde(default = "u1")] iterations: u32, #[serde(default = "u16_")] steps: u32, #[serde(default = "axis_z")] axis: Axis, #[serde(default)] use_merge_vertices: bool },
    /// wrap a skin around edges; radius comes from the "skin_radius" vertex attribute
    Skin { #[serde(default = "d0_1")] radius: f32, #[serde(default)] branch_smoothing: f32 },
    /// reveal faces over time
    Build { #[serde(default = "d1")] frame_start: f32, #[serde(default = "d100")] frame_duration: f32, #[serde(default)] use_reverse: bool, #[serde(default)] use_random_order: bool, #[serde(default)] seed: u32 },
    Mask { #[serde(default)] vertex_group: String, #[serde(default)] invert_vertex_group: bool, #[serde(default)] threshold: f32 },
    EdgeSplit { #[serde(default = "d30")] split_angle: f32, #[serde(default = "yes")] use_edge_sharp: bool },
    /// Copies of an object (or every object of a collection) on this surface: grass, leaves,
    /// buildings, studs. What people build with geometry nodes "distribute points on faces".
    Scatter {
        #[serde(default)] object: Option<String>, #[serde(default)] collection: Option<String>,
        /// instances per square metre (ignored when `count` > 0)
        #[serde(default = "d1")] density: f32, #[serde(default)] count: u32, #[serde(default)] seed: u32,
        #[serde(default)] vertex_group: String, #[serde(default)] distance_min: f32,
        #[serde(default = "d1")] scale_min: f32, #[serde(default = "d1")] scale_max: f32,
        /// 0 = instances stand along world Z, 1 = along the surface normal
        #[serde(default = "d1")] align_to_normal: f32,
        /// radians of random spin about the instance's Z
        #[serde(default = "d360")] random_rotation: f32, #[serde(default)] random_tilt: f32,
        #[serde(default)] offset: f32, #[serde(default = "yes")] show_surface: bool,
    },
    /// a clay model: ignores the mesh below it and makes its own
    Clay(ClaySettings),
    // ---- deform
    Armature { #[serde(default)] object: Option<String>, #[serde(default = "yes")] use_vertex_groups: bool, /** volume-preserving (dual quaternions) */ #[serde(default)] use_deform_preserve_volume: bool },
    Displace { #[serde(default = "d1")] strength: f32, #[serde(default = "d0_5")] mid_level: f32, #[serde(default)] direction: DisplaceDirection, #[serde(default)] texture: Texture, #[serde(default)] vertex_group: String },
    SimpleDeform { #[serde(default)] deform_method: DeformMethod, #[serde(default)] deform_axis: Axis, /** radians, twist and bend */ #[serde(default = "d45")] angle: f32, /** taper and stretch */ #[serde(default = "d45")] factor: f32, #[serde(default)] origin: Option<String>, #[serde(default = "lim")] limits: [f32; 2] },
    Smooth { #[serde(default = "d0_5")] factor: f32, #[serde(default = "u1")] iterations: u32, #[serde(default = "xyz")] use_axis: [bool; 3], #[serde(default)] vertex_group: String },
    Cast { #[serde(default)] cast_type: CastType, #[serde(default = "d0_5")] factor: f32, #[serde(default)] radius: f32, #[serde(default)] size: f32 },
    Wave { #[serde(default = "yes")] use_x: bool, #[serde(default = "yes")] use_y: bool, #[serde(default = "yes")] use_cyclic: bool, #[serde(default = "d0_5")] height: f32, #[serde(default = "d1_5")] width: f32, #[serde(default = "d1_5")] narrowness: f32, #[serde(default = "d0_25")] speed: f32, #[serde(default)] time_offset: f32, #[serde(default)] vertex_group: String },
    Shrinkwrap { #[serde(default)] target: Option<String>, #[serde(default)] wrap_method: WrapMethod, #[serde(default)] offset: f32, #[serde(default)] vertex_group: String },
    /// bend along a curve object
    Curve { #[serde(default)] object: Option<String>, #[serde(default)] deform_axis: Axis, #[serde(default)] vertex_group: String },
    /// rolling sea surface; animate `time`
    Ocean { #[serde(default = "u7")] resolution: u32, #[serde(default = "d1")] wave_scale: f32, #[serde(default = "d1")] choppiness: f32, #[serde(default = "d30v")] wind_velocity: f32, #[serde(default = "d50")] spatial_size: f32, #[serde(default = "d1")] time: f32, #[serde(default)] seed: u32 },
    // ---- physics
    Cloth(ClothSettings),
    Collision { #[serde(default = "d0_02")] thickness: f32, #[serde(default = "d0_5")] friction: f32 },
}
fn d100() -> f32 { 100.0 }
fn d1_5() -> f32 { 1.5 }
fn d0_25() -> f32 { 0.25 }
fn d30v() -> f32 { 30.0 }
fn d50() -> f32 { 50.0 }
fn lim() -> [f32; 2] { [0.0, 1.0] }

macro_rules! choices {
    ($($(#[$m:meta])* $name:ident { $first:ident $(, $v:ident)* $(,)? })*) => {$(
        $(#[$m])* #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum $name { #[default] $first $(, $v)* }
    )*};
}
choices! {
    Axis { X, Y, Z }
    SubdivisionType { CatmullClark, Simple }
    ArrayFit { FixedCount, FitLength, FitCurve }
    BevelLimit { Angle, None, Weight, Vgroup }
    BevelAffect { Edges, Vertices }
    BooleanOp { Difference, Union, Intersect }
    DecimateType { Collapse, Unsubdiv, Dissolve }
    DisplaceDirection { Normal, X, Y, Z, Rgb }
    DeformMethod { Twist, Bend, Taper, Stretch }
    CastType { Sphere, Cylinder, Cuboid }
    WrapMethod { NearestSurfacepoint, Project, NearestVertex }
}
impl Axis {
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn vec(self) -> Vec3 {
        [Vec3::X, Vec3::Y, Vec3::Z][self as usize]
    }
}

/// Texture for the Displace modifier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Texture {
    #[serde(rename = "type")]
    pub kind: TextureKind,
    pub noise_scale: f32,
    /// octaves
    pub noise_depth: u32,
    pub image: Option<String>,
    pub offset: Vec3,
    pub seed: u32,
}
impl Default for Texture {
    fn default() -> Self {
        Texture { kind: TextureKind::Clouds, noise_scale: 0.25, noise_depth: 2, image: None, offset: Vec3::ZERO, seed: 0 }
    }
}
choices! { TextureKind { Clouds, Voronoi, Musgrave, Wood, Marble, Stucci, Image, None } }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClothSettings {
    pub quality: u32,
    /// kg per square metre of cloth
    pub mass: f32,
    pub tension_stiffness: f32,
    pub bending_stiffness: f32,
    pub damping: f32,
    pub air_damping: f32,
    pub pressure: f32,
    /// vertices in this group stay put
    pub pin_group: String,
    pub collision_distance: f32,
    pub use_self_collision: bool,
    pub frame_start: f32,
}
impl Default for ClothSettings {
    fn default() -> Self {
        ClothSettings { quality: 5, mass: 0.3, tension_stiffness: 15.0, bending_stiffness: 0.5, damping: 5.0, air_damping: 1.0, pressure: 0.0, pin_group: String::new(), collision_distance: 0.015, use_self_collision: false, frame_start: 1.0 }
    }
}

impl Modifier {
    pub fn new(kind: ModifierKind) -> Self {
        Modifier { name: kind.label().into(), show_viewport: true, show_render: true, kind }
    }
}
impl ModifierKind {
    /// `"SUBSURF"` -> that modifier with Blender's defaults.
    pub fn from_type(ty: &str) -> Result<ModifierKind> {
        serde_json::from_value(json!({ "type": ty })).map_err(|_| Error::not_found("modifier type", ty, Self::types().iter().map(|(t, _)| *t)))
    }
    /// (type string, label), in menu order
    pub fn types() -> &'static [(&'static str, &'static str)] {
        &[
            ("SUBSURF", "Subdivision"), ("MIRROR", "Mirror"), ("ARRAY", "Array"), ("SOLIDIFY", "Solidify"), ("BEVEL", "Bevel"), ("BOOLEAN", "Boolean"),
            ("DECIMATE", "Decimate"), ("REMESH", "Remesh"), ("TRIANGULATE", "Triangulate"), ("WELD", "Weld"), ("WIREFRAME", "Wireframe"), ("SCREW", "Screw"),
            ("SKIN", "Skin"), ("BUILD", "Build"), ("MASK", "Mask"), ("EDGE_SPLIT", "Edge Split"), ("SCATTER", "Scatter"), ("CLAY", "Clay"), ("ARMATURE", "Armature"),
            ("DISPLACE", "Displace"), ("SIMPLE_DEFORM", "Simple Deform"), ("SMOOTH", "Smooth"), ("CAST", "Cast"), ("WAVE", "Wave"),
            ("SHRINKWRAP", "Shrinkwrap"), ("CURVE", "Curve"), ("OCEAN", "Ocean"), ("CLOTH", "Cloth"), ("COLLISION", "Collision"),
        ]
    }
    pub fn type_name(&self) -> &'static str {
        use ModifierKind::*;
        match self {
            Subsurf { .. } => "SUBSURF", Mirror { .. } => "MIRROR", Array { .. } => "ARRAY", Solidify { .. } => "SOLIDIFY", Bevel { .. } => "BEVEL", Boolean { .. } => "BOOLEAN",
            Decimate { .. } => "DECIMATE", Remesh { .. } => "REMESH", Triangulate {} => "TRIANGULATE", Weld { .. } => "WELD", Wireframe { .. } => "WIREFRAME", Screw { .. } => "SCREW",
            Skin { .. } => "SKIN", Build { .. } => "BUILD", Mask { .. } => "MASK", EdgeSplit { .. } => "EDGE_SPLIT", Scatter { .. } => "SCATTER", Clay(_) => "CLAY", Armature { .. } => "ARMATURE",
            Displace { .. } => "DISPLACE", SimpleDeform { .. } => "SIMPLE_DEFORM", Smooth { .. } => "SMOOTH", Cast { .. } => "CAST", Wave { .. } => "WAVE",
            Shrinkwrap { .. } => "SHRINKWRAP", Curve { .. } => "CURVE", Ocean { .. } => "OCEAN", Cloth(_) => "CLOTH", Collision { .. } => "COLLISION",
        }
    }
    pub fn label(&self) -> &'static str {
        Self::types().iter().find(|(t, _)| *t == self.type_name()).unwrap().1
    }
    /// Does the result change over time even when no property is animated?
    pub fn is_time_dependent(&self) -> bool {
        matches!(self, ModifierKind::Build { .. } | ModifierKind::Wave { .. } | ModifierKind::Cloth(_))
    }
    /// Only moves vertices, never adds or removes any.
    pub fn is_deform_only(&self) -> bool {
        use ModifierKind::*;
        matches!(self, Armature { .. } | Displace { .. } | SimpleDeform { .. } | Smooth { .. } | Cast { .. } | Wave { .. } | Shrinkwrap { .. } | Curve { .. } | Cloth(_) | Collision { .. })
    }
    /// Other objects this modifier reads.
    pub fn object_refs(&self) -> Vec<&str> {
        use ModifierKind::*;
        fn one(o: &Option<String>) -> Vec<&str> {
            o.as_deref().into_iter().collect()
        }
        match self {
            Mirror { mirror_object, .. } => one(mirror_object),
            Array { curve, offset_object, .. } => curve.as_deref().into_iter().chain(offset_object.as_deref()).collect(),
            Boolean { object, .. } | Scatter { object, .. } | Armature { object, .. } | Curve { object, .. } => one(object),
            SimpleDeform { origin, .. } => one(origin),
            Shrinkwrap { target, .. } => one(target),
            _ => vec![],
        }
    }
    pub fn object_refs_mut(&mut self) -> Vec<&mut Option<String>> {
        use ModifierKind::*;
        match self {
            Mirror { mirror_object: o, .. } | Boolean { object: o, .. } | Scatter { object: o, .. } | Armature { object: o, .. } | Curve { object: o, .. } | SimpleDeform { origin: o, .. } | Shrinkwrap { target: o, .. } => vec![o],
            Array { curve, offset_object, .. } => vec![curve, offset_object],
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_type_builds_from_its_name_and_round_trips() {
        for (t, label) in ModifierKind::types() {
            let k = ModifierKind::from_type(t).unwrap_or_else(|e| panic!("{t}: {e}"));
            assert_eq!(k.type_name(), *t);
            let m = Modifier::new(k);
            assert_eq!(m.name, *label);
            let back: Modifier = serde_json::from_value(serde_json::to_value(&m).unwrap()).unwrap();
            assert_eq!(m, back);
        }
        assert!(ModifierKind::from_type("SUBSRF").unwrap_err().to_string().contains("SUBSURF"));
    }
    /// Values that Blender 5.3 shows on a new modifier.
    #[test]
    fn defaults_like_blender() {
        let get = |t: &str, f: &str| serde_json::to_value(ModifierKind::from_type(t).unwrap()).unwrap()[f].clone();
        for (t, f, v) in [
            ("SCREW", "axis", serde_json::json!("Z")), ("SCREW", "steps", 16.into()), ("WIREFRAME", "use_boundary", false.into()), ("WIREFRAME", "use_replace", true.into()),
            ("WAVE", "use_cyclic", true.into()), ("OCEAN", "resolution", 7.into()), ("OCEAN", "time", 1.0.into()), ("SIMPLE_DEFORM", "deform_axis", "X".into()),
            ("ARRAY", "constant_offset_displace", serde_json::json!([1.0, 0.0, 0.0])), ("ARRAY", "count", 2.into()), ("BEVEL", "limit_method", "ANGLE".into()),
            ("SOLIDIFY", "offset", (-1.0).into()), ("SUBSURF", "render_levels", 2.into()), ("BOOLEAN", "operation", "DIFFERENCE".into()),
        ] {
            assert_eq!(get(t, f), v, "{t}.{f}");
        }
        assert!((get("DECIMATE", "angle_limit").as_f64().unwrap() - 5f64.to_radians()).abs() < 1e-6);
    }
}
