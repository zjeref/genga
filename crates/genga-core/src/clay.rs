//! Clay: solids that melt into each other. The data of the CLAY modifier; `genga_geo::clay` turns it
//! into a mesh.

use crate::*;
use serde::{Deserialize, Serialize};

/// A clay model: shapes worked in from first to last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaySettings {
    pub shapes: Vec<ClayShape>,
    /// 1 = normal, 2 = twice as fine, 0.5 = coarse
    pub detail: f32,
    /// how much finer the final render is than the viewport
    pub render_detail: f32,
    /// big polygons where the surface is flat; off = the same size everywhere
    pub adaptive: bool,
}
impl Default for ClaySettings {
    fn default() -> Self {
        ClaySettings { shapes: vec![], detail: 1.0, render_detail: 2.0, adaptive: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClayShape {
    pub name: String,
    #[serde(flatten)]
    pub solid: Solid,
    pub op: ClayOp,
    /// metres over which the surface (and the colour) flows into what is already there; 0 = a sharp edge
    pub blend: f32,
    pub location: Vec3,
    /// radians, XYZ
    pub rotation: Vec3,
    pub scale: Vec3,
    /// scene-linear; `None` = grey for new clay, and cuts keep the colour of what they cut
    pub color: Option<[f32; 3]>,
    /// a material of its own instead of the colour: glass, chrome
    pub material: Option<String>,
    /// copies on the other side of the model's x = 0, y = 0, z = 0 planes
    pub mirror: [bool; 3],
    /// this many copies, each moved by `step` and turned by `turn` around the model's `axis`
    pub count: u32,
    pub step: Vec3,
    /// radians per copy
    pub turn: f32,
    pub axis: Axis,
    /// radians per metre around the shape's own Z
    pub twist: f32,
    /// radians per metre along the shape's own Z, towards X
    pub bend: f32,
    /// width at the top of the shape compared to its middle, minus 1: -0.5 = half as wide
    pub taper: f32,
    /// wall thickness of a hollow shape; 0 = solid
    pub hollow: f32,
    /// metres added all around (also rounds the edges)
    pub grow: f32,
    pub hide: bool,
}
impl Default for ClayShape {
    fn default() -> Self {
        ClayShape {
            name: String::new(), solid: Solid::default(), op: ClayOp::Add, blend: 0.0, location: Vec3::ZERO, rotation: Vec3::ZERO, scale: Vec3::ONE, color: None, material: None, mirror: [false; 3],
            count: 1, step: Vec3::ZERO, turn: 0.0, axis: Axis::Z, twist: 0.0, bend: 0.0, taper: 0.0, hollow: 0.0, grow: 0.0, hide: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClayOp {
    #[default]
    Add,
    /// take away from everything before
    Cut,
    /// keep only what is inside this shape too
    Intersect,
    /// only colour, no shape: cheeks, stripes, spots
    Paint,
}

/// Centred on its own origin unless it says otherwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Solid {
    /// ball or egg; full size
    Sphere { size: Vec3 },
    Box { size: Vec3, #[serde(default)] round: f32 },
    /// stands along Z; `top` = radius at the top when it differs
    Cylinder { radius: f32, height: f32, #[serde(default)] top: Option<f32>, #[serde(default)] round: f32 },
    /// from one point to another, thick or thin at either end: limbs, fingers
    Capsule { from: Vec3, to: Vec3, radius: f32, #[serde(default)] end: Option<f32> },
    /// ring around Z; `arc` radians of it
    Torus { radius: f32, thick: f32, #[serde(default = "full")] arc: f32 },
    /// a tube through points [x, y, z, radius]
    Tube { points: Vec<[f32; 4]>, #[serde(default)] closed: bool, #[serde(default = "yes")] smooth: bool },
    /// a flat outline (x, y) made `height` thick along Z
    Extrude { outline: Vec<Vec2>, height: f32, #[serde(default)] smooth: bool, #[serde(default)] round: f32 },
    /// an outline (distance from the axis, z) turned around Z
    Revolve { outline: Vec<Vec2>, #[serde(default)] smooth: bool, #[serde(default)] round: f32 },
    /// everything below z = 0; only to cut or intersect with
    Plane {},
    /// shapes that are worked together first, then used as one
    Group { shapes: Vec<ClayShape> },
}
fn full() -> f32 {
    std::f32::consts::TAU
}
fn yes() -> bool {
    true
}
impl Default for Solid {
    fn default() -> Self {
        Solid::Sphere { size: Vec3::ONE }
    }
}
impl Solid {
    pub const NAMES: [&str; 10] = ["sphere", "box", "cylinder", "capsule", "torus", "tube", "extrude", "revolve", "plane", "group"];
    pub fn name(&self) -> &'static str {
        match self {
            Solid::Sphere { .. } => "sphere",
            Solid::Box { .. } => "box",
            Solid::Cylinder { .. } => "cylinder",
            Solid::Capsule { .. } => "capsule",
            Solid::Torus { .. } => "torus",
            Solid::Tube { .. } => "tube",
            Solid::Extrude { .. } => "extrude",
            Solid::Revolve { .. } => "revolve",
            Solid::Plane {} => "plane",
            Solid::Group { .. } => "group",
        }
    }
}
impl ClaySettings {
    /// Materials used by single shapes, in order of appearance: slots 1, 2... of the mesh.
    pub fn materials(&self) -> Vec<String> {
        fn walk(v: &[ClayShape], out: &mut Vec<String>) {
            for s in v.iter().filter(|s| !s.hide) {
                if let Some(m) = &s.material {
                    if !out.contains(m) {
                        out.push(m.clone());
                    }
                }
                if let Solid::Group { shapes } = &s.solid {
                    walk(shapes, out);
                }
            }
        }
        let mut out = vec![];
        walk(&self.shapes, &mut out);
        out
    }
    pub fn materials_mut(&mut self) -> Vec<&mut Option<String>> {
        fn walk<'a>(v: &'a mut [ClayShape], out: &mut Vec<&'a mut Option<String>>) {
            for s in v {
                out.push(&mut s.material);
                if let Solid::Group { shapes } = &mut s.solid {
                    walk(shapes, out);
                }
            }
        }
        let mut out = vec![];
        walk(&mut self.shapes, &mut out);
        out
    }
}
