//! Compiles node trees to programs for `genga_kernel::svm`, loads images, bakes the world.
//!
//! * [`nodes`]: what every node means, as values
//! * [`closures`]: shader sockets: what is picked, what shines, what lets light through
//! * [`program`]: values to instructions and registers
//! * [`tables`], [`images`], [`sky`]: data the programs look things up in

mod closures;
pub mod images;
mod nodes;
pub mod painter;
mod program;
mod sky;
mod tables;
#[cfg(test)]
mod tests;
mod world;

use images::Store;
use genga_core::*;
use genga_kernel::{
    math::*,
    shade::{Medium, CLOSURE_EMISSION, Closure, NoProbe, ShadeInput},
    svm::{self, ImageDesc, Programs},
};
use nodes::{ImageKey, Lower};
use program::Flow;
use rayon::prelude::*;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

/// Memory for textures when nothing else is asked for: leaves room for geometry on an 8 GB card.
pub const TEXTURE_BUDGET: usize = 3 << 30;

/// All programs and images of a scene, in the layout the kernel reads.
/// `update` after every scene change, then `upload` to the device.
pub struct ShaderSet {
    pub code: Vec<u32>,
    /// per scene material (same order as `EvalScene::materials`), then one default material
    pub materials: Vec<MaterialInfo>,
    pub world: WorldInfo,
    /// bumped whenever `code` / the images changed in the last `update`
    pub code_version: u64,
    pub texels_version: u64,
    /// bytes all pictures together may take; the largest are halved until they fit
    pub texture_budget: usize,
    compiled: IndexMap<String, Compiled>,
    /// for objects without a material
    plain: Option<Compiled>,
    store: Store,
    backdrop: world::Backdrop,
    uploaded: Option<(u64, u64)>,
}
impl Default for ShaderSet {
    fn default() -> Self {
        ShaderSet {
            code: vec![],
            materials: vec![],
            world: WorldInfo::default(),
            code_version: 0,
            texels_version: 0,
            texture_budget: TEXTURE_BUDGET,
            compiled: IndexMap::new(),
            plain: None,
            store: Store::default(),
            backdrop: Default::default(),
            uploaded: None,
        }
    }
}
#[derive(Clone, Copy)]
pub struct MaterialInfo {
    /// surface program, index into `code`
    pub start: u32,
    /// when the result is the same everywhere: skip the program and use this (normals still come
    /// from the surface)
    pub constant: Option<Closure>,
    pub volume: Option<u32>,
    /// the medium if it is the same everywhere; else it has to be sampled in small steps
    pub medium: Option<Medium>,
    /// alpha or a transparent shader may let rays through: shadow rays must run the program
    pub may_be_transparent: bool,
    /// the program for `svm::transmittance`; `Some` exactly when `may_be_transparent`
    pub shadow: Option<u32>,
    /// average emitted radiance, to decide whether to sample it as a light; 0 = not emissive
    pub emission: f32,
    pub is_toon: bool,
    pub has_subsurface: bool,
    /// asks the scene while shading: Ambient Occlusion
    pub traces_rays: bool,
    /// and some of it is only known while the program runs, or its holes or its light depend on it
    pub asks_late: bool,
    /// what it always asks, index into `code`, see `genga_kernel::integrator::ahead`
    pub asks: Option<u32>,
    /// the program for light that bounces off it unseen, and its result if that is the same everywhere
    pub far: u32,
    pub far_constant: Option<Closure>,
    pub backface_culling: bool,
    /// looks different at another time without anybody changing it
    pub moves: bool,
    /// the medium depends on the place alone (and the time), so its bounds can be measured
    pub bounds: bool,
    /// the holes in it, if they stay where they are however it is looked at
    pub cut: Option<Cut>,
}
/// Holes that depend on nothing but the place in a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// changes with the program and its images
    pub key: u64,
    /// the values at the corners that it reads: one bit for each `svm::input`
    pub inputs: u64,
    /// pixels along the longest side of its largest image; 0 = no image
    pub texels: u32,
    /// nothing moves or stretches the image
    pub is_plain: bool,
}
/// The background, baked to a latitude-longitude picture for importance sampling.
#[derive(Clone, Default)]
pub struct WorldInfo {
    /// program for sharp background seen directly by the camera
    pub start: u32,
    pub width: u32,
    pub height: u32,
    /// linear radiance as diffuse rays see it, without the sun disc. Row 0 = straight up. Laid out like
    /// Blender's environment images; use `WorldInfo::direction` / `WorldInfo::uv`
    pub pixels: Arc<Vec<[f32; 4]>>,
    /// one colour everywhere (no need to sample it)
    pub constant: Option<[f32; 3]>,
    pub volume: Option<u32>,
    pub medium: Option<Medium>,
    /// the sun disc of a Sky Texture: too small and bright for the picture, sample it like a sun lamp
    pub sun: Option<SunDisc>,
    /// bumped whenever `pixels`, `constant` or `sun` changed
    pub version: u64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunDisc {
    /// unit vector towards the sun
    pub direction: [f32; 3],
    /// angular diameter, radians
    pub angle: f32,
    /// average over the disc; irradiance = radiance * pi * sin(angle / 2)^2
    pub radiance: [f32; 3],
}
impl WorldInfo {
    /// Middle of the picture = +X, moving right turns towards -Y; `u` and `v` in 0..1 from the top left.
    pub fn direction(u: f32, v: f32) -> [f32; 3] {
        let (phi, theta) = ((0.5 - u) * std::f32::consts::TAU, v * std::f32::consts::PI);
        [theta.sin() * phi.cos(), theta.sin() * phi.sin(), theta.cos()]
    }
    /// The inverse of `direction`.
    pub fn uv(d: [f32; 3]) -> [f32; 2] {
        [0.5 - d[1].atan2(d[0]) / std::f32::consts::TAU, d[2].clamp(-1.0, 1.0).acos() / std::f32::consts::PI]
    }
}

/// One material after compiling.
struct Compiled {
    material: Arc<Material>,
    groups: Vec<(String, Arc<NodeGroup>)>,
    images: Vec<u32>,
    /// surface, transparency for shadow rays, medium
    surface: Vec<u32>,
    /// `surface` without bumps and questions, if that differs
    far: Option<Vec<u32>>,
    asks: Option<Vec<u32>>,
    shadow: Option<Vec<u32>>,
    volume: Option<Vec<u32>>,
    /// emitted light, while its average is not known
    shine: Option<Vec<u32>>,
    info: MaterialInfo,
    warnings: Vec<String>,
}
impl Compiled {
    fn is_current(&self, m: &Arc<Material>, scene: &EvalScene) -> bool {
        // what had a problem is tried again: the missing thing may be there now
        Arc::ptr_eq(&self.material, m) && self.warnings.is_empty() && self.groups.iter().all(|(n, g)| scene.node_groups.get(n).is_some_and(|h| Arc::ptr_eq(g, h)))
    }
}
const NO_INFO: MaterialInfo = MaterialInfo { start: 0, constant: None, volume: None, medium: None, may_be_transparent: false, shadow: None, emission: 0.0, is_toon: false, has_subsurface: false, traces_rays: false, asks_late: false, asks: None, far: 0, far_constant: None, backface_culling: false, moves: false, bounds: false, cut: None };

/// The medium of a volume program that depends on nothing but its own numbers.
fn steady(f: &Flow, code: Option<&[u32]>) -> Option<Medium> {
    let p = Programs { code: code?.as_ptr(), images: std::ptr::null() };
    matches!(f, Flow::End { args, .. } if args.iter().all(|a| a.is_constant())).then(|| unsafe { svm::medium(&p, 0, &ShadeInput::NEUTRAL) })
}
/// The result of a surface program that depends on nothing.
fn unchanging(f: &Flow, code: Option<&[u32]>) -> Option<Closure> {
    let p = Programs { code: code?.as_ptr(), images: std::ptr::null() };
    matches!(f, Flow::End { args, .. } if args.iter().all(|a| a.is_constant())).then(|| unsafe { svm::surface(&p, 0, &ShadeInput::NEUTRAL, &NoProbe) })
}
fn compile(material: &Arc<Material>, groups: &IndexMap<String, Arc<NodeGroup>>, slot: &dyn Fn(&ImageKey) -> Option<u32>) -> Compiled {
    let mut l = Lower::new(&material.node_tree, groups, slot);
    let mut info = MaterialInfo { backface_culling: material.use_backface_culling, ..NO_INFO };
    let (mut surface, mut shadow, mut volume, mut shine, mut asks) = (None, None, None, None, None);
    if let Some(out) = l.output_node(0, "ShaderNodeOutputMaterial") {
        let (flow, light, passing, traits) = l.surface(out);
        let medium = l.volume(out);
        (info.is_toon, info.has_subsurface) = (traits.is_toon, traits.has_subsurface);
        info.moves = l.b.reads(svm::input::SECONDS) || l.b.reads(svm::input::FRAME);
        surface = l.b.finish(&flow);
        info.traces_rays = l.b.traces_rays;
        info.constant = unchanging(&flow, surface.as_deref());
        info.asks_late = l.asks_late || passing.into_iter().chain([light]).any(|v| l.b.made_of(&[v]).1 & 1 << svm::op::OPENNESS != 0);
        if !l.asks.is_empty() {
            asks = Some(std::iter::once(l.asks.len() as u32).chain(l.asks.iter().flatten().copied()).collect());
        }
        let value = |v| Flow::End { op: svm::op::END_VALUE, p: 0, args: vec![v] };
        info.cut = passing.filter(|_| !traits.adds_clear).and_then(|v| {
            use svm::{input::*, op};
            let (inputs, ops) = l.b.made_of(&[v]);
            let bits = |v: &[u32]| v.iter().fold(0u64, |a, b| a | 1 << b);
            let known = bits(&[UV, COLOR, COLOR_ALPHA, GENERATED, OBJECT_POSITION, PARAMETRIC]);
            let turned = bits(&[op::BUMP, op::NORMAL_MAP, op::FRESNEL, op::LAYER_WEIGHT, op::TANGENT, op::WIREFRAME, op::IMAGE_PROJECT, op::OPENNESS, op::LIGHT, op::SPACE, op::ENVIRONMENT, op::SKY, op::ANIME_SKY, op::PICK]);
            let stretched = bits(&[op::MAPPING, op::VMATH, op::COMBINE, op::TRANSFORM, op::ROTATE, op::TURN]);
            (inputs & !known == 0 && inputs != 0 && ops & turned == 0).then_some(Cut { key: 0, inputs, texels: 0, is_plain: ops & stretched == 0 })
        });
        shadow = passing.map(|v| l.b.finish(&value(v)));
        if !l.b.is(light, 0.0) {
            shine = Some(l.b.finish(&value(light)));
        }
        volume = medium.as_ref().map(|f| l.b.finish(f));
        if let Some(Flow::End { args, .. }) = &medium {
            use svm::{input::*, op};
            let (inputs, ops) = l.b.made_of(args);
            let bits = |v: &[u32]| v.iter().fold(0u64, |a, b| a | 1 << b);
            // these know a direction; a medium has none
            let turned = bits(&[NORMAL, GEO_NORMAL, INCOMING, REFLECTION, RAY_LENGTH]);
            info.bounds = inputs & turned == 0 && ops & bits(&[op::BUMP, op::NORMAL_MAP, op::FRESNEL, op::LAYER_WEIGHT, op::TANGENT, op::WIREFRAME, op::IMAGE_PROJECT, op::OPENNESS, op::LIGHT]) == 0;
        }
        info.medium = medium.and_then(|f| steady(&f, volume.as_ref()?.as_deref()));
        if surface.is_none() || [&shadow, &volume, &shine].iter().any(|c| matches!(c, Some(None))) {
            l.warn("too many nodes for one material".into());
            l.broken = true;
        }
    } else {
        l.warn("there is no Material Output node".into());
    }
    let mut warnings = std::mem::take(&mut l.warnings);
    warnings.sort();
    let (images, used_groups) = (l.used_images.iter().filter_map(slot).collect(), l.used_groups.iter().map(|(n, g)| (n.to_string(), g.clone())).collect());
    if l.broken || surface.is_none() {
        return Compiled { material: material.clone(), groups: used_groups, images: vec![], warnings, ..magenta(material) };
    }
    let mut far = None;
    if info.constant.is_none() && !info.is_toon {
        let mut l = Lower::new_far(&material.node_tree, groups, slot);
        if let Some(out) = l.output_node(0, "ShaderNodeOutputMaterial") {
            let flow = l.surface(out).0;
            far = l.b.finish(&flow).filter(|c| !l.broken && Some(c) != surface.as_ref());
            info.far_constant = unchanging(&flow, far.as_deref());
        }
    }
    Compiled {
        material: material.clone(),
        groups: used_groups,
        images,
        surface: surface.unwrap(),
        far,
        asks,
        shadow: shadow.flatten(),
        volume: volume.flatten(),
        shine: shine.flatten(),
        info,
        warnings,
    }
}
/// What a material looks like that cannot be compiled.
fn magenta(material: &Arc<Material>) -> Compiled {
    let c = Closure { kind: CLOSURE_EMISSION, color: V3::ZERO, emission: v3(1.0, 0.0, 1.0), weight: V3::ZERO, ..Closure::DEFAULT };
    let mut b = program::Builder::default();
    let (zero, one, pink) = (b.float(0.0), b.float(1.0), b.vec3([1.0, 0.0, 1.0]));
    let none = program::Val::NONE;
    let flow = Flow::End { op: svm::op::END_SIMPLE, p: CLOSURE_EMISSION, args: vec![none, zero, one, pink, zero, none, zero, one, zero, zero, zero, zero, zero, zero, zero] };
    // too weak to matter as a lamp: a mistake must not light the room
    let info = MaterialInfo { constant: Some(c), backface_culling: material.use_backface_culling, ..NO_INFO };
    Compiled { material: material.clone(), groups: vec![], images: vec![], surface: b.finish(&flow).unwrap(), far: None, asks: None, shadow: None, volume: None, shine: None, info, warnings: vec![] }
}
/// Average light a program gives off, over a patch of picture and space.
fn average_shine(code: &[u32], images: &[ImageDesc]) -> f32 {
    let p = Programs { code: code.as_ptr(), images: images.as_ptr() };
    let n = 12;
    let mut sum = 0.0;
    for i in 0..n * n {
        let (u, v) = (((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32);
        let w = fract(i as f32 * 0.618_034);
        let q = v3(u, v, w);
        let s = ShadeInput { uv: v2(u, v), footprint_uv: 1.0 / n as f32, footprint: 1.0 / n as f32, generated: q, position: q * 2.0 - V3::ONE, object_position: q * 2.0 - V3::ONE, object_random: w, ..ShadeInput::NEUTRAL };
        let l = unsafe { svm::value(&p, 0, &s, &NoProbe) }.luminance();
        if l.is_finite() {
            sum += max(l, 0.0);
        }
    }
    sum / (n * n) as f32
}

impl ShaderSet {
    /// Recompile what changed. Problems (missing image, unknown node) become warnings and a magenta
    /// material, never a failed render.
    pub fn update(&mut self, scene: &EvalScene) -> Vec<String> {
        // compile
        let old = std::mem::take(&mut self.compiled);
        let store = Mutex::new(&mut self.store);
        let slot = |k: &ImageKey| -> Option<u32> {
            if let ImageKey::Scene(n) = k {
                scene.images.get(n)?;
            }
            Some(store.lock().unwrap().slot(k))
        };
        let slot: &(dyn Fn(&ImageKey) -> Option<u32> + Sync) = &slot;
        let mut stale: Vec<(usize, &Arc<Material>)> = vec![];
        let mut kept = old;
        for (i, (name, m)) in scene.materials.iter().enumerate() {
            if !kept.get(name).is_some_and(|c| c.is_current(m, scene)) {
                stale.push((i, m));
            }
        }
        let new: Vec<(usize, Compiled)> = stale.par_iter().with_min_len(4).map(|(i, m)| (*i, compile(m, &scene.node_groups, slot))).collect();
        let mut changed = !new.is_empty() || kept.len() != scene.materials.len();
        let mut new: std::collections::HashMap<usize, Compiled> = new.into_iter().collect();
        let mut compiled = IndexMap::with_capacity(scene.materials.len());
        for (i, name) in scene.materials.keys().enumerate() {
            changed |= kept.get_index_of(name) != Some(i);
            let c = new.remove(&i).or_else(|| kept.get_mut(name).map(|c| std::mem::replace(c, magenta(&c.material))));
            compiled.insert(name.clone(), c.unwrap());
        }
        if self.plain.is_none() {
            self.plain = Some(compile(&Arc::new(Material::default()), &scene.node_groups, slot));
            changed = true;
        }
        changed |= self.backdrop.compile(scene, slot);
        self.compiled = compiled;

        // images
        let mut warnings: Vec<String> = vec![];
        for (name, c) in &self.compiled {
            warnings.extend(c.warnings.iter().map(|w| format!("material \"{name}\": {w}")));
        }
        warnings.extend(self.backdrop.warnings.iter().map(|w| format!("world: {w}")));
        let used: HashSet<u32> = self.compiled.values().flat_map(|c| &c.images).chain(&self.backdrop.images).copied().collect();
        let before = self.store.version;
        self.store.update(&used, scene, self.texture_budget, &mut warnings);
        let images_changed = self.store.version != before;
        self.texels_version = self.store.version;

        // what depends on them
        let host = self.store.on_host();
        let ready = Images(&host);
        self.compiled.par_values_mut().chain(&mut self.plain).for_each(|c| {
            if let Some(code) = &c.shine {
                if c.info.emission == 0.0 || images_changed && !c.images.is_empty() {
                    c.info.emission = average_shine(code, ready.0);
                }
            }
        });
        self.backdrop.bake(scene, &self.store, images_changed, &mut self.world);

        // one block of code
        if changed {
            let mut code = vec![];
            let mut put = |c: &[u32]| {
                let at = code.len() as u32;
                code.extend_from_slice(c);
                at
            };
            self.materials.clear();
            for c in self.compiled.values().chain(&self.plain) {
                let mut info = c.info;
                info.start = put(&c.surface);
                info.far = c.far.as_ref().map_or(info.start, |c| put(c));
                info.asks = c.asks.as_ref().map(|c| put(c));
                info.volume = c.volume.as_ref().map(|c| put(c));
                info.shadow = c.shadow.as_ref().map(|c| put(c));
                info.may_be_transparent = info.shadow.is_some();
                self.materials.push(info);
            }
            self.world.start = put(&self.backdrop.code);
            self.world.volume = self.backdrop.volume.as_ref().map(|c| put(c));
            self.world.medium = self.backdrop.medium;
            if self.code != code {
                self.code = code;
                self.code_version += 1;
            }
        } else {
            for (info, c) in self.materials.iter_mut().zip(self.compiled.values().chain(&self.plain)) {
                info.emission = c.info.emission;
            }
        }
        for (info, c) in self.materials.iter_mut().zip(self.compiled.values().chain(&self.plain)) {
            let (Some(cut), Some(code)) = (&mut info.cut, &c.shadow) else { continue };
            let pictures: Vec<&Arc<images::Picture>> = c.images.iter().filter_map(|i| self.store.picture(*i)).collect();
            cut.key = code.iter().map(|c| *c as u64).chain(pictures.iter().map(|p| p.id)).fold(1, |k, v| (k ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29));
            cut.texels = pictures.iter().map(|p| p.desc.width.max(p.desc.height)).max().unwrap_or(0);
        }
        warnings
    }

    /// Put code and images on a device and get the value for `Params::programs`. Only what changed
    /// since the last call is sent. `device(key, Some(bytes))` stores bytes under a key and returns
    /// their address, `device(key, None)` frees a key; keys are small numbers, add your own base.
    /// Always use the same device with one `ShaderSet`.
    pub fn upload(&mut self, device: &mut dyn FnMut(u64, Option<&[u8]>) -> Result<u64>) -> Result<Programs> {
        let code = match self.uploaded {
            Some((v, a)) if v == self.code_version => a,
            _ => device(0, Some(bytemuck::cast_slice(&self.code)))?,
        };
        self.uploaded = Some((self.code_version, code));
        let images = self.store.upload(1, device)?;
        Ok(Programs { code: code as _, images: images as _ })
    }
    /// Run programs in this process, without a device. The pointers are good until the next `update`.
    pub fn on_host(&self) -> HostPrograms<'_> {
        HostPrograms { code: &self.code, images: self.store.on_host() }
    }
}
/// What one output of a node returns at some points, for node previews, tools and tests. `tree` may be
/// any tree; groups and images come from `scene`.
pub fn evaluate(scene: &EvalScene, tree: &NodeTree, node: &str, output: &str, points: &[ShadeInput]) -> Result<Vec<[f32; 3]>> {
    let node = tree.nodes.get_key_value(node).ok_or_else(|| Error::not_found("node", node, tree.nodes.keys().map(|k| &**k)))?.0;
    let store = Mutex::new(Store::default());
    let slot = |k: &ImageKey| -> Option<u32> {
        if let ImageKey::Scene(n) = k {
            scene.images.get(n)?;
        }
        Some(store.lock().unwrap().slot(k))
    };
    let mut l = Lower::new(tree, &scene.node_groups, &slot);
    let v = l.output(nodes::At { level: 0, node }, output, 0).val;
    let code = l.b.finish(&Flow::End { op: svm::op::END_VALUE, p: 0, args: vec![v] });
    let (broken, mut warnings, used) = (l.broken, std::mem::take(&mut l.warnings), l.used_images.iter().filter_map(&slot).collect());
    drop(l);
    let Some(code) = code.filter(|_| !broken) else { return Err(Error::invalid(warnings.join("; "))) };
    let mut store = store.into_inner().unwrap();
    store.update(&used, scene, TEXTURE_BUDGET, &mut warnings);
    let images = store.on_host();
    let ready = Images(&images);
    Ok(points
        .par_iter()
        .with_min_len(64)
        .map(|s| {
            let p = Programs { code: code.as_ptr(), images: ready.get() };
            let v = unsafe { svm::value(&p, 0, s, &NoProbe) };
            [v.x, v.y, v.z]
        })
        .collect())
}
pub struct HostPrograms<'a> {
    code: &'a [u32],
    images: Vec<ImageDesc>,
}
impl HostPrograms<'_> {
    pub fn programs(&self) -> Programs {
        Programs { code: self.code.as_ptr(), images: self.images.as_ptr() }
    }
}
struct Images<'a>(&'a [ImageDesc]);
unsafe impl Sync for Images<'_> {}
impl Images<'_> {
    fn get(&self) -> *const ImageDesc {
        self.0.as_ptr()
    }
}
