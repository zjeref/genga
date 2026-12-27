//! The background: its program, the picture baked from it, and the sun in it.

use super::{SunDisc, WorldInfo, images::Store, nodes::{ImageKey, Lower}, program::{Flow, Val}};
use genga_core::*;
use genga_kernel::{math::*, shade::*, svm::{self, Programs, input as attr, op}};
use rayon::prelude::*;
use std::sync::Arc;

/// The world as compiled last time.
#[derive(Default)]
pub struct Backdrop {
    world: Option<Arc<World>>,
    groups: Vec<(String, Arc<NodeGroup>)>,
    compiled: bool,
    pub code: Vec<u32>,
    pub volume: Option<Vec<u32>>,
    pub medium: Option<Medium>,
    pub images: Vec<u32>,
    pub warnings: Vec<String>,
    constant: Option<[f32; 3]>,
    /// the picture must be made again at every frame
    moves: bool,
    sky: Option<SunInSky>,
    /// frame of the last bake
    baked: Option<f32>,
}
/// A Sky Texture with a disc: which direction reaches it, and where its sun is.
struct SunInSky {
    /// program that turns a world direction into what the node gets
    vector: Vec<u32>,
    sun: V3,
    angle: f32,
}

impl Backdrop {
    /// Returns whether the code changed.
    pub fn compile(&mut self, scene: &EvalScene, slot: &dyn Fn(&ImageKey) -> Option<u32>) -> bool {
        let same = match (&self.world, &scene.world) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if self.compiled && same && self.warnings.is_empty() && self.groups.iter().all(|(n, g)| scene.node_groups.get(n).is_some_and(|h| Arc::ptr_eq(g, h))) {
            return false;
        }
        *self = Backdrop { world: scene.world.clone(), compiled: true, ..Default::default() };
        let empty = NodeTree::default();
        let tree = scene.world.as_ref().map_or(&empty, |w| &w.node_tree);
        let mut l = Lower::new(tree, &scene.node_groups, slot);
        let black = l.b.vec3([0.0; 3]);
        let end = |v: Val| Flow::End { op: op::END_VALUE, p: 0, args: vec![v] };
        let mut flow = end(black);
        if let Some(out) = l.output_node(0, "ShaderNodeOutputWorld") {
            flow = l.background(out);
            let medium = l.volume(out);
            self.volume = medium.as_ref().and_then(|f| l.b.finish(f));
            self.medium = medium.and_then(|f| super::steady(&f, self.volume.as_deref()));
        } else if scene.world.is_some() {
            l.warn("there is no World Output node".into());
        }
        if l.broken {
            let pink = l.b.vec3([1.0, 0.0, 1.0]);
            flow = end(pink);
        }
        if let Flow::End { args, .. } = &flow {
            self.constant = l.b.get(args[0]).map(|c| if c.len() == 1 { [c[0]; 3] } else { [c[0], c[1], c[2]] });
        }
        self.moves = l.b.reads(attr::SECONDS) || l.b.reads(attr::FRAME);
        if let Some((vector, sun, angle)) = l.sun {
            self.sky = l.b.finish(&end(vector)).map(|vector| SunInSky { vector, sun: v3(sun[0], sun[1], sun[2]), angle });
        }
        self.code = l.b.finish(&flow).unwrap_or_else(|| {
            l.warn("too many nodes".into());
            l.b.finish(&end(black)).unwrap()
        });
        self.warnings = std::mem::take(&mut l.warnings);
        self.images = l.used_images.iter().filter_map(slot).collect();
        self.groups = l.used_groups.iter().map(|(n, g)| (n.to_string(), g.clone())).collect();
        true
    }

    pub fn bake(&mut self, scene: &EvalScene, store: &Store, images_changed: bool, out: &mut WorldInfo) {
        let still_good = self.baked.is_some_and(|f| f == scene.frame || !self.moves) && !(images_changed && !self.images.is_empty());
        if still_good {
            return;
        }
        self.baked = Some(scene.frame);
        out.version += 1;
        out.constant = self.constant;
        out.sun = None;
        if self.constant.is_some() {
            (out.width, out.height, out.pixels) = (0, 0, Arc::default());
            return;
        }
        let images = store.on_host();
        let programs = Programs { code: self.code.as_ptr(), images: images.as_ptr() };
        let input = ShadeInput { ray: RAY_DIFFUSE, ray_depth: 1.0, time: scene.time, frame: scene.frame, ..ShadeInput::NEUTRAL };
        // as fine as the finest picture in it, within reason, and in step with its texels (or a mip
        // level's): then not one small sun falls between two samples
        let mut width = self.images.iter().filter_map(|i| store.picture(*i)).map(|p| p.desc.width).max().unwrap_or(1).max(1);
        while width < 1024 {
            width *= 2;
        }
        while width > 2048 {
            width /= 2;
        }
        let height = width / 2;
        let look = |d: V3, ray: u32| {
            let c = unsafe { svm::world(&programs, 0, d, &ShadeInput { ray, footprint_uv: 1.0 / width as f32, ..input }) };
            // endless or negative light would break the sampling
            c.map(|x| if x.is_finite() { clamp(x, 0.0, 1e9) } else { 0.0 })
        };
        let mut pixels = vec![[0f32; 4]; (width * height) as usize];
        pixels.par_chunks_mut(width as usize).enumerate().for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                let d = WorldInfo::direction((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32);
                let c = look(v3(d[0], d[1], d[2]), RAY_DIFFUSE);
                *p = [c.x, c.y, c.z, 1.0];
            }
        });
        (out.width, out.height, out.pixels) = (width, height, Arc::new(pixels));
        if let Some(s) = &self.sky {
            if let Some(d) = s.find(&images) {
                // the disc alone: with it minus without it; its edge is darker than its middle
                let middle = look(d, RAY_DIFFUSE | RAY_SINGULAR) - look(d, RAY_DIFFUSE);
                let r = middle.max(V3::ZERO) * 0.8;
                if r.max_component() > 0.0 {
                    out.sun = Some(SunDisc { direction: [d.x, d.y, d.z], angle: s.angle, radiance: [r.x, r.y, r.z] });
                }
            }
        }
    }
}
impl SunInSky {
    /// The world direction that the nodes in front of the sky turn into the sun's.
    fn find(&self, images: &[svm::ImageDesc]) -> Option<V3> {
        let p = Programs { code: self.vector.as_ptr(), images: images.as_ptr() };
        let miss = |d: V3| {
            let v = unsafe { svm::world(&p, 0, d, &ShadeInput::NEUTRAL) };
            1.0 - v.normalize().dot(self.sun)
        };
        if miss(self.sun) < 1e-7 {
            return Some(self.sun);
        }
        let mut best = (f32::MAX, self.sun);
        let mut width = 0.12;
        for i in 0..4096 {
            // spread evenly over the ball
            let z = 1.0 - (2 * i + 1) as f32 / 4096.0;
            let (r, a) = (safe_sqrt(1.0 - z * z), i as f32 * 2.399_963_2);
            let d = v3(r * cos(a), r * sin(a), z);
            let m = miss(d);
            if m < best.0 {
                best = (m, d);
            }
        }
        while width > 1e-7 {
            let (t, b) = best.1.frame();
            let from = best;
            for k in 0..8 {
                let a = k as f32 * PI / 4.0;
                let d = (from.1 + (t * cos(a) + b * sin(a)) * width).normalize();
                let m = miss(d);
                if m < best.0 {
                    best = (m, d);
                }
            }
            if best.0 == from.0 {
                width *= 0.5;
            }
        }
        (best.0 < 1e-5).then_some(best.1)
    }
}
