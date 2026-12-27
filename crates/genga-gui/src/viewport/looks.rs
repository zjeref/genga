//! What a material looks like in the quick preview: a colour or, when nodes feed it, small pictures
//! baked in the background with the renderer's own node code.

use super::gpu::MaterialMaps;
use genga_core::*;
use genga_kernel::{math as km, shade::ShadeInput};
use rayon::prelude::*;
use std::{collections::HashMap, sync::{Arc, Mutex, OnceLock, mpsc::{Sender, channel}}, time::Instant};

/// Plain values of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub base: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emit: [f32; 3],
    /// shade colour and how far the shadow reaches into the light
    pub toon: Option<([f32; 3], f32)>,
    /// colour in solid view
    pub solid: [f32; 4],
    baked: bool,
}
impl Default for Look {
    fn default() -> Self {
        Look { base: [0.8, 0.8, 0.8, 1.0], metallic: 0.0, roughness: 0.5, emit: [0.0; 3], toon: None, solid: [0.8, 0.8, 0.8, 1.0], baked: false }
    }
}
impl Look {
    pub fn of(m: &Material) -> Look {
        let mut l = Look { solid: m.preview_color(), ..Default::default() };
        let Some((name, n)) = main(&m.node_tree) else { return l };
        let num = |k: &str, d: f32| n.inputs.get(k).map_or(d, |v| v.as_f32());
        let col = |k: &str| n.inputs.get(k).map(|v| v.as_rgba());
        l.base = col("Base Color").or(col("Color")).unwrap_or(l.solid);
        l.baked = ["Base Color", "Color", "Shade Color", "Roughness", "Metallic", "Normal", "Alpha"].iter().any(|s| m.node_tree.input_link(name, s).is_some());
        match &*n.kind {
            "GengaToon" => {
                let s = col("Shade Color").unwrap_or([0.4, 0.4, 0.5, 1.0]);
                l.toon = Some(([s[0], s[1], s[2]], num("Shade Shift", 0.0)));
            }
            "ShaderNodeEmission" => {
                let k = num("Strength", 1.0);
                l.emit = std::array::from_fn(|i| l.base[i] * k);
                l.base = [0.0, 0.0, 0.0, 1.0];
            }
            "ShaderNodeBsdfDiffuse" => l.roughness = 1.0,
            "ShaderNodeBsdfGlossy" | "ShaderNodeBsdfAnisotropic" | "ShaderNodeBsdfMetallic" => (l.metallic, l.roughness) = (1.0, num("Roughness", 0.5)),
            "ShaderNodeBsdfGlass" | "ShaderNodeBsdfRefraction" => (l.base[3], l.roughness) = (0.25, num("Roughness", 0.0)),
            "ShaderNodeBsdfTransparent" => l.base[3] = 0.05,
            _ => {
                (l.metallic, l.roughness) = (num("Metallic", 0.0), num("Roughness", 0.5));
                let k = num("Emission Strength", 0.0);
                if let Some(e) = col("Emission Color") {
                    l.emit = std::array::from_fn(|i| e[i] * k);
                }
                l.base[3] = num("Alpha", 1.0) * (1.0 - 0.75 * num("Transmission Weight", 0.0) * (1.0 - l.metallic));
            }
        }
        l
    }
    pub fn is_glassy(&self) -> bool {
        self.base[3] < 0.99
    }
}

/// The shader that says what it looks like: behind a mix (a leaf that lets light through, a cut-out) the first one with a colour.
fn main(t: &NodeTree) -> Option<(&String, &genga_core::Node)> {
    t.main_shader().and_then(|n| t.nodes.get_key_value(&n)).or(t.surface())
}

type Key = (usize, usize);
#[derive(Default)]
pub struct Looks {
    plain: HashMap<usize, (Arc<Material>, Look)>,
    baked: Arc<Mutex<HashMap<Key, Baked>>>,
}
struct Baked {
    maps: Option<Arc<MaterialMaps>>,
    /// the mesh the maps were made for, and the one of the last picture. They keep the addresses alive.
    made: Option<Arc<RenderMesh>>,
    seen: Option<Arc<RenderMesh>>,
    /// being made
    runs: bool,
    used: Instant,
    /// keeps the address in the key alive
    _of: (Arc<Material>, Buf<Vec2>),
}

impl Looks {
    pub fn look(&mut self, m: &Arc<Material>) -> &Look {
        if self.plain.len() > 4000 {
            self.plain.clear();
        }
        &self.plain.entry(Arc::as_ptr(m) as usize).or_insert_with(|| (m.clone(), Look::of(m))).1
    }
    /// Pictures for a material on a mesh; `None` while they are being made or when it needs none.
    pub fn maps(&mut self, scene: &Arc<EvalScene>, m: &Arc<Material>, mesh: &Arc<RenderMesh>, ctx: &egui::Context) -> Option<Arc<MaterialMaps>> {
        if !self.look(m).baked || mesh.uvs.is_empty() {
            return None;
        }
        let on_surface = needs_surface(m);
        // a mesh that bends has other points in every frame, but the same UV map
        let key = (Arc::as_ptr(m) as usize, if on_surface { mesh.uvs.id() } else { 0 });
        let mut b = self.baked.lock().unwrap();
        // three pictures of 512 x 512 each: what was not shown for a while goes, or a slider of a material fills the memory
        if b.len() >= 32 && !b.contains_key(&key) {
            b.retain(|_, x| x.runs || x.used.elapsed().as_secs() < 5);
        }
        let x = b.entry(key).or_insert_with(|| Baked { maps: None, made: None, seen: None, runs: false, used: Instant::now(), _of: (m.clone(), mesh.uvs.clone()) });
        let is = |a: &Option<Arc<RenderMesh>>| a.as_ref().is_some_and(|a| Arc::ptr_eq(a, mesh));
        let fits = x.made.is_some() && (!on_surface || is(&x.made));
        // the first time at once; later only when it has come to rest, never for every frame of a movement
        let start = !x.runs && !fits && (x.made.is_none() || is(&x.seen));
        x.seen = Some(mesh.clone());
        x.used = Instant::now();
        let maps = x.maps.clone();
        if start {
            x.runs = true;
            let (scene, baked, ctx, m, mesh) = (scene.clone(), self.baked.clone(), ctx.clone(), m.clone(), mesh.clone());
            one_by_one(move || {
                // the view is closed, or it was not looked at for a while
                if Arc::strong_count(&baked) == 1 || !baked.lock().unwrap().contains_key(&key) {
                    return;
                }
                let maps = bake(&scene, &m, on_surface.then_some(&*mesh));
                if let Some(x) = baked.lock().unwrap().get_mut(&key) {
                    (x.maps, x.made, x.runs) = (maps.map(Arc::new), Some(mesh), false);
                }
                ctx.request_repaint();
            });
        } else if !fits && !x.runs {
            ctx.request_repaint();
        }
        maps
    }
    /// Pictures still being made, or to be made as soon as the mesh rests?
    pub fn busy(&self) -> bool {
        self.baked.lock().unwrap().iter().any(|(k, b)| b.runs || b.made.is_none() || k.1 != 0 && !matches!((&b.made, &b.seen), (Some(a), Some(s)) if Arc::ptr_eq(a, s)))
    }
}

/// One after another on a thread of its own. Each uses all processors by itself, and needs about 60 MB: as tasks of
/// rayon, which starts the next one while it waits for a part of this one, the sixty pieces of a chest took 4 GB.
fn one_by_one(f: impl FnOnce() + Send + 'static) {
    type Task = Box<dyn FnOnce() + Send>;
    static LINE: OnceLock<Mutex<Sender<Task>>> = OnceLock::new();
    let line = LINE.get_or_init(|| {
        let (tx, rx) = channel::<Task>();
        std::thread::spawn(move || rx.into_iter().for_each(|f| _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))));
        Mutex::new(tx)
    });
    let _ = line.lock().unwrap().send(Box::new(f));
}
/// Does the result depend on more than the UV coordinates?
fn needs_surface(m: &Material) -> bool {
    let t = &m.node_tree;
    let mut todo: Vec<&str> = t.surface().map(|s| &**s.0).into_iter().collect();
    let mut seen = std::collections::HashSet::new();
    while let Some(n) = todo.pop() {
        if !seen.insert(n) {
            continue;
        }
        let Some(node) = t.nodes.get(n) else { continue };
        let vector = t.input_link(n, "Vector").is_some();
        match &*node.kind {
            "ShaderNodeTexCoord" => {
                if t.links.iter().any(|l| l.from_node == n && l.from_socket != "UV") {
                    return true;
                }
            }
            "ShaderNodeTexImage" | "ShaderNodeUVMap" => {}
            k if k.starts_with("ShaderNodeTex") && !vector => return true,
            "ShaderNodeNewGeometry" | "ShaderNodeObjectInfo" | "ShaderNodeVertexColor" | "ShaderNodeAttribute" | "ShaderNodeGroup" => return true,
            _ => {}
        }
        todo.extend(t.links.iter().filter(|l| l.to_node == n).map(|l| &*l.from_node));
    }
    false
}

fn v3(v: Vec3) -> km::V3 {
    km::v3(v.x, v.y, v.z)
}
fn point(p: Vec3, n: Vec3, uv: Vec2, b: &Aabb, color: [f32; 4]) -> ShadeInput {
    let s = b.size().max(Vec3::splat(1e-6));
    let g = (p - b.min) / s;
    // SAFETY: plain numbers, all zero is a valid value
    let mut i: ShadeInput = unsafe { std::mem::zeroed() };
    (i.position, i.object_position) = (v3(p), v3(p));
    (i.normal, i.geo_normal, i.object_normal, i.incoming) = (v3(n), v3(n), v3(n), v3(n));
    i.tangent = v3(n.any_orthonormal_vector());
    i.tangent_sign = 1.0;
    i.uv = km::v2(uv.x, uv.y);
    i.color = km::v4(color[0], color[1], color[2], color[3]);
    i.generated = v3(g);
    i.generated_scale = v3(1.0 / s);
    i.pointiness = 0.5;
    i.edge_distance = 1.0;
    (i.object_to_world, i.world_to_object) = (km::M34::IDENTITY, km::M34::IDENTITY);
    i.object_color = km::v4(1.0, 1.0, 1.0, 1.0);
    i
}

const SIZE: usize = 512;
fn bake(scene: &EvalScene, m: &Material, mesh: Option<&RenderMesh>) -> Option<MaterialMaps> {
    let t = &m.node_tree;
    let (name, _) = main(t)?;
    let mut points: Vec<ShadeInput> = (0..SIZE * SIZE)
        .map(|i| {
            let uv = vec2((i % SIZE) as f32 + 0.5, (SIZE - 1 - i / SIZE) as f32 + 0.5) / SIZE as f32;
            point(uv.extend(0.0), Vec3::Z, uv, &Aabb::new(Vec3::ZERO, Vec3::ONE), [1.0; 4])
        })
        .collect();
    let mut covered = vec![true; SIZE * SIZE];
    if let Some(r) = mesh {
        covered.fill(false);
        cover(r, &mut points, &mut covered);
    }
    let value = |socket: &str| -> Option<Vec<[f32; 3]>> {
        let l = t.input_link(name, socket)?;
        genga_render::shaders::evaluate(scene, t, &l.from_node, &l.from_socket, &points).map_err(|e| log::warn!("preview of a material: {e}")).ok()
    };
    let picture = |f: &(dyn Fn(usize) -> [u8; 4] + Sync)| {
        let mut px: Vec<[u8; 4]> = (0..SIZE * SIZE).into_par_iter().map(f).collect();
        spread(&mut px, &covered);
        Arc::new(image::RgbaImage::from_raw(SIZE as u32, SIZE as u32, px.concat()).unwrap())
    };
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let plain = Look::of(m);
    // the shader undoes this gamma
    let g = |x: f32| byte(x.max(0.0).powf(1.0 / 2.2));
    let holes = value("Alpha");
    let there = |i: usize| holes.as_ref().map_or(255, |a| byte(a[i][0]));
    let colors = |c: Vec<[f32; 3]>| picture(&|i| [g(c[i][0]), g(c[i][1]), g(c[i][2]), there(i)]);
    let own = || holes.is_some().then(|| vec![[plain.base[0], plain.base[1], plain.base[2]]; SIZE * SIZE]);
    let base = value("Base Color").or_else(|| value("Color")).or_else(own).map(colors);
    if plain.toon.is_some() {
        return Some(MaterialMaps { base, rough_metal: None, normal: value("Shade Color").map(colors) });
    }
    let (rough, metal) = (value("Roughness"), value("Metallic"));
    let rough_metal = (rough.is_some() || metal.is_some()).then(|| {
        let get = |v: &Option<Vec<[f32; 3]>>, i: usize, d: f32| v.as_ref().map_or(byte(d), |v| byte((v[i][0] + v[i][1] + v[i][2]) / 3.0));
        picture(&|i| [255, get(&rough, i, plain.roughness), get(&metal, i, plain.metallic), 255])
    });
    let normal = t.input_link(name, "Normal").filter(|l| t.nodes.get(&l.from_node).is_some_and(|n| n.kind == "ShaderNodeNormalMap")).and_then(|l| t.input_link(&l.from_node, "Color")).and_then(|l| {
        let c = genga_render::shaders::evaluate(scene, t, &l.from_node, &l.from_socket, &points).ok()?;
        Some(picture(&|i| [byte(c[i][0]), byte(c[i][1]), byte(c[i][2]), 255]))
    });
    Some(MaterialMaps { base, rough_metal, normal })
}
/// Which place of the surface each texel shows.
fn cover(r: &RenderMesh, points: &mut [ShadeInput], covered: &mut [bool]) {
    let n = SIZE as f32;
    for t in &r.indices {
        let i = t.map(|i| i as usize);
        let uv = i.map(|i| r.uvs[i]);
        // tiles outside 0..1 repeat
        let base = uv[0].min(uv[1]).min(uv[2]).floor();
        let q = uv.map(|u| (u - base) * n);
        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
        if area.abs() < 1e-9 || !area.is_finite() {
            continue;
        }
        let (lo, hi) = (q[0].min(q[1]).min(q[2]), q[0].max(q[1]).max(q[2]));
        if hi.x - lo.x > n * 4.0 || hi.y - lo.y > n * 4.0 {
            continue;
        }
        for y in (lo.y - 1.0).floor().max(0.0) as usize..=(hi.y + 1.0) as usize {
            for x in (lo.x - 1.0).floor().max(0.0) as usize..=(hi.x + 1.0) as usize {
                let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
                let (b, c) = ((p - q[0]).perp_dot(q[2] - q[0]) / area, (q[1] - q[0]).perp_dot(p - q[0]) / area);
                let a = 1.0 - b - c;
                if a.min(b).min(c) < 0.0 {
                    continue;
                }
                let k = (SIZE - 1 - y % SIZE) * SIZE + x % SIZE;
                let mix = |v: [Vec3; 3]| v[0] * a + v[1] * b + v[2] * c;
                let col = if r.colors.is_empty() { [1.0; 4] } else { std::array::from_fn(|k| r.colors[i[0]][k] * a + r.colors[i[1]][k] * b + r.colors[i[2]][k] * c) };
                points[k] = point(mix(i.map(|i| r.positions[i])), mix(i.map(|i| r.normals[i])).normalize_or(Vec3::Z), p / n + base, &r.bounds, col);
                covered[k] = true;
            }
        }
    }
}
/// Grow the covered texels a little, so that seams do not show.
fn spread(px: &mut [[u8; 4]], covered: &[bool]) {
    let mut done = covered.to_vec();
    for _ in 0..4 {
        let (from, was) = (px.to_vec(), done.clone());
        for y in 0..SIZE {
            for x in 0..SIZE {
                let i = y * SIZE + x;
                if was[i] {
                    continue;
                }
                let near = [(x > 0).then(|| i - 1), (x + 1 < SIZE).then(|| i + 1), (y > 0).then(|| i - SIZE), (y + 1 < SIZE).then(|| i + SIZE)];
                if let Some(j) = near.into_iter().flatten().find(|j| was[*j]) {
                    (px[i], done[i]) = (from[j], true);
                }
            }
        }
    }
}
