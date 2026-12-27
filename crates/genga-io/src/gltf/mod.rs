//! glTF 2.0 (.gltf, .glb) and what is built on it: VRM characters and VRMA animations.
//!
//! The JSON is read leniently, value by value: a wrong or missing field means its default, a broken
//! part is left out with a warning, and only a file that makes no sense at all is an error.

mod anim;
mod check;
mod export;
mod export_anim;
mod export_material;
mod export_mesh;
mod export_vrm;
mod godot;
mod ready;
mod toon;
mod material;
mod mesh;
mod read;
mod scene;
mod skeleton;
mod vrm;
mod write;
#[cfg(test)]
pub(crate) mod tests;

use crate::{nodes::*, *};
use read::*;
use std::collections::{HashMap, HashSet};

use skeleton::Skeleton;
pub use export::{Made, make};
pub use godot::rest_like_godot;
pub use ready::{close, lit};
pub use toon::{Toon, drawn, picture, toons};
pub use export_anim::takes;
pub(crate) use read::File;
pub use write::glb;
pub use material::extras_group;
pub(crate) use material::{EXTRAS_GROUP, png};

const COLOR_NAME: &str = "Color";

// ---------------------------------------------------------------- reading JSON
pub(crate) fn str_of(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub(crate) fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}
/// A count or a reference; -1 (used for "none" by some exporters) and nonsense are `None`.
pub(crate) fn index(v: &Value) -> Option<usize> {
    v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0 && f.fract() == 0.0 && *f < 9e15).map(|f| f as u64)).map(|u| u as usize)
}
pub(crate) fn num(v: &Value, default: f32) -> f32 {
    v.as_f64().map(|f| f as f32).filter(|f| f.is_finite()).unwrap_or(default)
}
pub(crate) fn nums<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let a = v.as_array().filter(|a| a.len() >= N)?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64().map(|f| f as f32).filter(|f| f.is_finite())?;
    }
    Some(out)
}
fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

fn numbered(base: &str, k: usize) -> String {
    if k == 0 { base.into() } else { format!("{base}.{k:03}") }
}
fn uv_name(k: usize) -> String {
    numbered("UVMap", k)
}
/// Names end up inside property paths like `pose.bones["Arm"]`: no quotes, no control characters.
pub(crate) fn clean_name(n: &str) -> String {
    let s: String = n.chars().take(200).map(|c| match c {
        '"' => '\'',
        '\\' => '/',
        c if c.is_control() => ' ',
        c => c,
    }).collect();
    let s = s.trim();
    if s.is_empty() { "Unnamed".into() } else { s.into() }
}

/// File space to Genga space: Y up to Z up, and the scale.
#[derive(Clone, Copy)]
struct Axes {
    turn: Mat3,
    q: Quat,
    scale: f32,
}
impl Axes {
    /// glTF things face +Z; VRM 0.x characters face -Z. Both shall face -Y.
    fn new(faces_minus_z: bool, scale: f32) -> Self {
        let turn = if faces_minus_z { Mat3::from_cols(Vec3::NEG_X, Vec3::Z, Vec3::Y) } else { Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::NEG_Y) };
        Axes { turn, q: Quat::from_mat3(&turn), scale }
    }
    fn matrix(&self) -> Mat4 {
        Mat4::from_mat3(self.turn * self.scale)
    }
    fn point(&self, v: Vec3) -> Vec3 {
        self.turn * v * self.scale
    }
    fn rotation(&self, r: Quat) -> Quat {
        self.q * r * self.q.inverse()
    }
    fn scaling(&self, s: Vec3) -> Vec3 {
        vec3(s.x, s.z, s.y)
    }
}

struct Import<'a> {
    f: &'a File,
    o: &'a ImportOptions,
    out: Imported,
    scale: f32,
    fps: f32,
    axes: Axes,
    nodes: Vec<scene::Node<'a>>,
    /// nodes of the scene, parents before children
    order: Vec<usize>,
    skeletons: Vec<Skeleton>,
    vrm: Option<vrm::Version>,

    /// encoded, per image of the file; empty = unusable
    pictures: Vec<Buf<u8>>,
    images: Vec<((usize, ColorSpace), String)>,
    materials: HashMap<(Option<usize>, bool), String>,
    /// (material, what) -> (Genga material, path) of values that can be animated
    material_paths: HashMap<(usize, &'static str), Vec<(String, String)>>,
    /// materials that need a node for every value that something changes later
    animated_materials: HashSet<usize>,
    animated_nodes: HashSet<usize>,
}
impl Import<'_> {
    fn warn(&mut self, w: String) {
        warn(&mut self.out.warnings, w);
    }
}
/// Damaged files can have thousands of problems; say each once and stop after some.
fn warn(all: &mut Vec<String>, w: String) {
    const MOST: usize = 60;
    if all.len() < MOST && !all.contains(&w) {
        all.push(w);
    } else if all.len() == MOST && !all.contains(&w) {
        all.push("... and more".into());
    }
}

pub fn import(path: &Path, o: &ImportOptions, fps: f32) -> Result<Imported> {
    let f = File::open(path)?;
    let vrm = vrm::version(&f.json);
    let scale = scale_or(o, 1.0);
    let mut i = Import {
        f: &f,
        o,
        out: Imported::default(),
        scale,
        fps,
        axes: Axes::new(vrm == Some(vrm::Version::V0), scale),
        nodes: vec![],
        order: vec![],
        skeletons: vec![],
        vrm,
        pictures: vec![],
        images: vec![],
        materials: HashMap::new(),
        material_paths: HashMap::new(),
        animated_materials: HashSet::new(),
        animated_nodes: HashSet::new(),
    };
    i.about();
    i.load_images();
    i.read_nodes();
    i.find_animated();
    i.build_skeletons();
    i.build_objects();
    i.build_animations();
    if i.vrm.is_some() {
        i.build_character();
    } else {
        i.guess_humanoids();
    }
    // materials are made on demand, pictures with them; nothing unused is left
    Ok(i.out)
}

impl Import<'_> {
    /// What the file says about itself, and what it needs that Genga does not have.
    fn about(&mut self) {
        const KNOWN: &[&str] = &[
            "KHR_draco_mesh_compression", "KHR_lights_punctual", "KHR_mesh_quantization", "KHR_texture_transform", "KHR_texture_basisu", "EXT_texture_webp", "EXT_meshopt_compression", "KHR_meshopt_compression",
            "EXT_mesh_gpu_instancing", "KHR_animation_pointer", "KHR_node_visibility", "FB_ngon_encoding", "VRM", "VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint", "VRMC_materials_mtoon", "VRMC_vrm_animation",
        ];
        let j = &self.f.json;
        let asset = &j["asset"];
        for k in ["generator", "copyright"] {
            if !str_of(&asset[k]).is_empty() {
                self.out.info.insert(k.into(), asset[k].clone());
            }
        }
        for (k, v) in asset["extras"].as_object().into_iter().flatten().filter(|(_, v)| v.is_string()).take(16) {
            self.out.info.insert(k.clone(), v.clone());
        }
        let variants: Vec<&str> = list(&j["extensions"]["KHR_materials_variants"]["variants"]).iter().map(|v| str_of(&v["name"])).collect();
        if !variants.is_empty() {
            self.out.info.insert("material_variants".into(), json!(variants));
            self.warn(format!("the file has {} sets of materials; the first one is used", variants.len()));
        }
        for e in list(&j["extensionsRequired"]).iter().map(str_of) {
            if !KNOWN.contains(&e) && !e.starts_with("KHR_materials_") {
                self.warn(format!("the file needs the glTF extension {}, which Genga does not know; parts of it may be missing or wrong", shorten(e)));
            }
        }
    }
}

pub use check::check;
pub use export::export;
