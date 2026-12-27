//! Quick pictures without a graphics card: neutral light and the plain colours or the picture of a material, for judging
//! shape and layout. Also tells which objects can be seen in a picture.
//!
//! A visibility buffer (nearest triangle per sample) is filled by all cores at once; shading, soft
//! corners, one shadow and outlines are worked out from it.

use image::{Rgb, RgbImage};
use genga_core::*;
use rayon::prelude::*;
use std::{collections::HashMap, sync::{Arc, Mutex, Weak, atomic::{AtomicU64, Ordering::Relaxed}}};

/// What to draw and how.
pub struct Shot<'a> {
    pub scene: &'a EvalScene,
    pub camera: EvalCamera,
    pub width: u32,
    pub height: u32,
    /// draw this instance?
    pub show: &'a (dyn Fn(&EvalInstance) -> bool + Sync),
    /// metre grid: on the ground in perspective, behind everything in views along an axis
    pub grid: bool,
    pub wire: bool,
}
/// How much of an object the picture shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// share of the picture, 0..1
    pub area: f32,
    /// where it shows, as near to the middle of its visible part as possible, 0..1 from the top left
    pub center: Vec2,
}
pub struct Drawn {
    pub image: RgbImage,
    pub seen: IndexMap<String, Seen>,
}

/// Samples per pixel side.
const SS: usize = 2;
/// Behind everything.
const NOTHING: u64 = 0;

/// The nearest triangle for every sample.
struct Hits {
    w: usize,
    h: usize,
    /// nearness (float bits, larger = nearer) in the upper half, triangle number + 1 in the lower
    cells: Vec<AtomicU64>,
    /// instances drawn and the number of their first triangle
    drawn: Vec<(usize, u64)>,
}
impl Hits {
    fn new(shot: &Shot, view_proj: &Mat4, ortho: bool, w: usize, h: usize) -> Hits {
        let mut cells = Vec::with_capacity(w * h);
        cells.resize_with(w * h, || AtomicU64::new(NOTHING));
        let mut out = Hits { w, h, cells, drawn: vec![] };
        let mut first = 0u64;
        for (k, i) in shot.scene.instances.iter().enumerate() {
            let n = i.mesh.indices.len() as u64;
            if n == 0 || i.visibility.0 & Visibility::CAMERA == 0 || !(shot.show)(i) || first + n >= u32::MAX as u64 {
                continue;
            }
            out.drawn.push((k, first));
            first += n;
        }
        let clear = |i: &EvalInstance, slot: u32| {
            let m = i.materials.get(slot as usize).and_then(|m| shot.scene.materials.get(m.as_deref()?));
            m.is_some_and(|m| m.preview_color()[3] < 0.6 || m.node_tree.surface().is_some_and(|(_, n)| n.kind == "ShaderNodeBsdfGlass" || n.inputs.get("Transmission Weight").is_some_and(|t| t.as_f32() > 0.5)))
        };
        out.drawn.par_iter().for_each(|(k, first)| {
            let i = &shot.scene.instances[*k];
            let m = *view_proj * Mat4::from(i.transform);
            let corners = i.mesh.bounds.corners().map(|c| m * c.extend(1.0));
            // wholly outside one side of the picture
            if (0..2).any(|a| corners.iter().all(|c| c[a] > c.w) || corners.iter().all(|c| c[a] < -c.w)) || corners.iter().all(|c| c.z < 0.0) || !m.is_finite() {
                return;
            }
            // far fewer pixels than triangles: some of the triangles will do
            let step = if corners.iter().all(|c| c.z > 0.0) {
                let (a, b) = corners.iter().map(|c| c.truncate().truncate() / c.w).fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(p), b.max(p)));
                let px = (b - a).clamp(Vec2::ZERO, Vec2::splat(4.0)) * vec2(w as f32, h as f32) * 0.5;
                ((i.mesh.indices.len() as f32 / (16.0 * px.x.max(4.0) * px.y.max(4.0))) as usize).max(1)
            } else {
                1
            };
            let see_through: Vec<bool> = (0..i.materials.len().max(1) as u32).map(|s| clear(i, s)).collect();
            i.mesh.indices.par_chunks(4096).enumerate().for_each(|(c, tris)| {
                for (t, tri) in tris.iter().enumerate().step_by(step) {
                    let n = c * 4096 + t;
                    let p = tri.map(|v| m * i.mesh.positions[v as usize].extend(1.0));
                    let slot = i.mesh.tri_material.get(n).copied().unwrap_or(0) as usize;
                    out.triangle(p, ortho, *first + n as u64 + 1, see_through.get(slot).copied().unwrap_or(false));
                }
            });
        });
        out
    }
    /// `p`: clip space. Parts nearer than the near plane are cut off.
    fn triangle(&self, p: [Vec4; 3], ortho: bool, id: u64, see_through: bool) {
        let inside = p.map(|q| q.z >= 0.0);
        match inside.iter().filter(|i| **i).count() {
            0 => {}
            3 => self.fill(p, ortho, id, see_through),
            _ => {
                let mut poly: [Vec4; 4] = [Vec4::ZERO; 4];
                let mut n = 0;
                for k in 0..3 {
                    let (a, b) = (p[k], p[(k + 1) % 3]);
                    if inside[k] {
                        poly[n] = a;
                        n += 1;
                    }
                    if inside[k] != inside[(k + 1) % 3] {
                        poly[n] = a.lerp(b, a.z / (a.z - b.z));
                        n += 1;
                    }
                }
                for k in 2..n {
                    self.fill([poly[0], poly[k - 1], poly[k]], ortho, id, see_through);
                }
            }
        }
    }
    fn fill(&self, p: [Vec4; 3], ortho: bool, id: u64, see_through: bool) {
        let (w, h) = (self.w as f32, self.h as f32);
        // x, y in samples and a nearness that is linear in the picture
        let q = p.map(|c| {
            let k = 1.0 / c.w.max(1e-9);
            vec3((c.x * k * 0.5 + 0.5) * w, (0.5 - c.y * k * 0.5) * h, if ortho { 2.0 - c.z } else { k })
        });
        let [a, b, c] = q;
        let area = (b - a).truncate().perp_dot((c - a).truncate());
        if area == 0.0 || !area.is_finite() {
            return;
        }
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        let (x0, x1) = ((lo.x - 0.5).ceil().max(0.0) as usize, ((hi.x + 0.5).floor().min(w)) as usize);
        let (y0, y1) = ((lo.y - 0.5).ceil().max(0.0) as usize, ((hi.y + 0.5).floor().min(h)) as usize);
        let k = 1.0 / area;
        for y in y0..y1 {
            for x in x0..x1 {
                let s = vec2(x as f32 + 0.5, y as f32 + 0.5);
                let u = (b.truncate() - s).perp_dot(c.truncate() - s) * k;
                let v = (c.truncate() - s).perp_dot(a.truncate() - s) * k;
                let t = 1.0 - u - v;
                if u < 0.0 || v < 0.0 || t < 0.0 || (see_through && (x + y) & 1 == 0) {
                    continue;
                }
                let near = (a.z * u + b.z * v + c.z * t).max(f32::MIN_POSITIVE);
                let key = (near.to_bits() as u64) << 32 | id;
                let cell = &self.cells[y * self.w + x];
                if cell.load(Relaxed) < key {
                    cell.fetch_max(key, Relaxed);
                }
            }
        }
    }
    fn nearness(&self, x: usize, y: usize) -> f32 {
        f32::from_bits((self.cells[y * self.w + x].load(Relaxed) >> 32) as u32)
    }
    /// Instance and triangle at a sample.
    fn at(&self, i: usize) -> Option<(usize, usize)> {
        let id = self.cells[i].load(Relaxed) & 0xffff_ffff;
        let id = id.checked_sub(1)?;
        let d = self.drawn.partition_point(|d| d.1 <= id) - 1;
        Some((self.drawn[d].0, (id - self.drawn[d].1) as usize))
    }
}

/// What a sample shows.
#[derive(Clone, Copy)]
struct Surface {
    position: Vec3,
    normal: Vec3,
    color: Vec3,
    instance: u32,
    /// metres in front of the camera
    depth: f32,
    glow: bool,
}

/// Only find out what can be seen: a small picture's worth of work.
pub fn visible(shot: &Shot) -> IndexMap<String, Seen> {
    let (w, h) = (shot.width as usize, shot.height as usize);
    let vp = shot.camera.projection(shot.width, shot.height) * shot.camera.view();
    count(shot.scene, &Hits::new(shot, &vp, shot.camera.camera.kind == CameraKind::Ortho, w, h))
}
fn count(scene: &EvalScene, hits: &Hits) -> IndexMap<String, Seen> {
    let mut names: IndexMap<&str, (u32, u64, u64)> = IndexMap::new();
    let of: Vec<usize> = scene.instances.iter().map(|i| names.insert_full(&*i.object, (0, 0, 0)).0).collect();
    for i in 0..hits.cells.len() {
        if let Some((k, _)) = hits.at(i) {
            let s = &mut names[of[k]];
            *s = (s.0 + 1, s.1 + (i % hits.w) as u64, s.2 + (i / hits.w) as u64);
        }
    }
    let mean: Vec<Vec2> = names.values().map(|(c, x, y)| vec2(*x as f32, *y as f32) / *c as f32).collect();
    // the middle of a ground or a ring can be on something else: take the nearest place that shows it
    let mut best = vec![(f32::INFINITY, Vec2::ZERO); mean.len()];
    for y in (0..hits.h).step_by(2) {
        for x in (0..hits.w).step_by(2) {
            if let Some((k, _)) = hits.at(y * hits.w + x) {
                let (p, b) = (vec2(x as f32, y as f32), &mut best[of[k]]);
                let d = p.distance_squared(mean[of[k]]);
                if d < b.0 {
                    *b = (d, p);
                }
            }
        }
    }
    let (all, size) = (hits.cells.len() as f32, vec2(hits.w as f32, hits.h as f32));
    let center = |k: usize| if best[k].0.is_finite() { best[k].1 } else { mean[k] } / size;
    names.iter().enumerate().filter(|(_, (_, s))| s.0 > 0).map(|(k, (n, s))| (n.to_string(), Seen { area: s.0 as f32 / all, center: center(k) })).collect()
}

/// Draw the shot.
pub fn draw(shot: &Shot) -> Drawn {
    let (w, h) = (shot.width as usize * SS, shot.height as usize * SS);
    let cam = &shot.camera;
    let ortho = cam.camera.kind == CameraKind::Ortho;
    let vp = cam.projection(shot.width, shot.height) * cam.view();
    let hits = Hits::new(shot, &vp, ortho, w, h);
    let (_, rot, eye) = cam.transform.to_scale_rotation_translation();
    let half = cam.camera.half_extent(shot.width, shot.height);
    let longest = half.x.max(half.y) * 2.0;
    let shift = vec2(cam.camera.shift_x, cam.camera.shift_y) * longest;
    // start and direction (1 m deep) of the line through a sample
    let ray = |x: f32, y: f32| {
        let s = vec2(x / w as f32 * 2.0 - 1.0, 1.0 - y / h as f32 * 2.0) * half + shift;
        if ortho { (eye + rot * s.extend(0.0), rot * Vec3::NEG_Z) } else { (eye, rot * s.extend(-1.0)) }
    };
    let pictures = pictures(shot, &hits);
    let looks: Vec<Vec<Look>> = shot.scene.instances.iter().map(|i| looks(shot.scene, i, &pictures)).collect();
    let turned: Vec<Mat3> = shot.scene.instances.iter().map(|i| Mat3::from(i.transform.matrix3).inverse().transpose()).collect();
    let surfaces: Vec<Option<Surface>> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (k, t) = hits.at(i)?;
            let (o, d) = ray((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            Some(surface(&shot.scene.instances[k], k, t, o, d, &looks[k], turned[k]))
        })
        .collect();

    // the sun of this picture stands behind the viewer's left shoulder
    let (right, back) = (rot * Vec3::X, rot * Vec3::Z);
    let flat_back = vec3(back.x, back.y, 0.0).normalize_or(rot * Vec3::NEG_Y);
    let sun = (-0.55 * right + 0.55 * flat_back + Vec3::Z * 1.15).normalize();
    let shadow = Shadow::new(shot, sun, &surfaces, w.max(h));

    let scale = surfaces.iter().flatten().step_by(97).map(|s| s.depth).fold((0.0, 0), |(a, n), d| (a + d, n + 1));
    let typical = if scale.1 > 0 { scale.0 / scale.1 as f32 } else { 1.0 };
    let px = |s: &Surface| if ortho { half.x * 2.0 / w as f32 } else { s.depth * half.x * 2.0 / w as f32 };
    let sky = |y: usize| Vec3::splat(0.075).lerp(Vec3::splat(0.032), y as f32 / h as f32);
    let ground = Grid::new(shot, half, typical);
    let spots = Spots::new();
    // light, and what the light falls on: 1 for front sides, less for back sides
    let light = |x: usize, y: usize, s: &Surface, d: Vec3| {
        let to_eye = if ortho { -d } else { (eye - s.position).normalize_or(Vec3::Z) };
        let front = s.normal.dot(to_eye) >= -0.02;
        let n = if front { s.normal } else { -s.normal };
        let toward = n.dot(sun).max(0.0);
        let lit = if toward > 0.0 { shadow.lit(s.position + n * px(s) * 2.0) * toward } else { 0.0 };
        let dome = 0.5 + 0.5 * n.z;
        let open = spots.open(&surfaces, w, h, x, y, s, n, typical * 0.06 / px(s));
        (0.62 * lit + open * (0.16 + 0.34 * dome + 0.16 * n.dot(to_eye).max(0.0))) * if front { 1.0 } else { 0.75 }
    };
    let mut color = vec![Vec3::ZERO; w * h];
    color.par_chunks_mut(w * SS).enumerate().for_each(|(row, out)| {
        for column in 0..w / SS {
            // samples of a pixel on the same smooth surface share their light
            let mut known: [(usize, f32); SS * SS] = [(0, 0.0); SS * SS];
            let mut count = 0;
            for k in 0..SS * SS {
                let (x, y) = (column * SS + k % SS, row * SS + k / SS);
                let i = y * w + x;
                let (o, d) = ray(x as f32 + 0.5, y as f32 + 0.5);
                let c = &mut out[k / SS * w + x];
                let Some(s) = &surfaces[i] else {
                    *c = ground.over(sky(y), o, d, f32::INFINITY, rot);
                    continue;
                };
                if s.glow {
                    *c = s.color;
                    continue;
                }
                let same = known[..count].iter().find(|(j, _)| surfaces[*j].as_ref().is_some_and(|q| q.instance == s.instance && q.normal.dot(s.normal) > 0.995));
                let l = match same {
                    Some((_, l)) => *l,
                    None => {
                        let l = light(x, y, s, d);
                        known[count] = (i, l);
                        count += 1;
                        l
                    }
                };
                // a thin dark line around objects
                let other = |q: &Option<Surface>| q.as_ref().is_none_or(|q| q.instance != s.instance);
                let edge = (x + 1 < w && other(&surfaces[i + 1])) || (y + 1 < h && other(&surfaces[i + w]));
                *c = ground.over(s.color * l * if edge { 0.35 } else { 1.0 }, o, d, s.depth, rot);
            }
        }
    });
    if shot.wire {
        wire(shot, &vp, ortho, &hits, &mut color);
    }
    let bright: Vec<f32> = (0..=4096).map(|i| color::linear_to_srgb(i as f32 / 4096.0)).collect();
    let image = RgbImage::from_par_fn(shot.width, shot.height, |x, y| {
        let mut c = Vec3::ZERO;
        for sy in 0..SS {
            for sx in 0..SS {
                // average what the eye sees, so that thin lines stay visible
                let q = color[(y as usize * SS + sy) * w + x as usize * SS + sx].min(Vec3::ONE);
                c += Vec3::from(q.to_array().map(|v| bright[(v.max(0.0) * 4096.0 + 0.5) as usize]));
            }
        }
        Rgb((c / (SS * SS) as f32 * 255.0 + 0.5).to_array().map(|v| v as u8))
    });
    Drawn { image, seen: count(shot.scene, &hits) }
}

/// A picture that colours a surface, made small.
struct Small {
    w: usize,
    h: usize,
    texels: Vec<Vec3>,
    mean: Vec3,
}
impl Small {
    fn at(&self, uv: Vec2) -> Vec3 {
        let (x, y) = (uv.x - uv.x.floor(), 1.0 - (uv.y - uv.y.floor()));
        self.texels[((y * self.h as f32) as usize).min(self.h - 1) * self.w + ((x * self.w as f32) as usize).min(self.w - 1)]
    }
}
/// The picture behind an input, and whether it lies on the UVs as they are.
fn picture_of<'a>(t: &'a NodeTree, node: &str, socket: &str) -> Option<(&'a str, bool)> {
    let mut l = t.input_link(node, socket)?;
    for _ in 0..4 {
        let n = t.nodes.get(&l.from_node)?;
        if n.kind == "ShaderNodeTexImage" {
            let plain = t.input_link(&l.from_node, "Vector").is_none_or(|v| t.nodes.get(&v.from_node).is_some_and(|n| n.kind == "ShaderNodeUVMap"));
            return Some((n.props.get("image")?.as_str()?, plain));
        }
        l = t.links.iter().find(|k| k.to_node == l.from_node && (k.to_socket.starts_with("Color") || matches!(&*k.to_socket, "A" | "B" | "Input")))?;
    }
    None
}
/// The pictures of all materials that show. They are kept for the next look, as long as the document has them.
fn pictures(shot: &Shot, hits: &Hits) -> HashMap<String, Arc<Small>> {
    static KEPT: Mutex<Vec<(Weak<Image>, usize, Arc<Small>)>> = Mutex::new(vec![]);
    let scene = shot.scene;
    let mut names: IndexSet<&str> = IndexSet::new();
    for m in hits.drawn.iter().flat_map(|(k, _)| scene.instances[*k].materials.iter().flatten()) {
        let Some(m) = scene.materials.get(&**m) else { continue };
        let Some((n, _)) = m.node_tree.surface() else { continue };
        names.extend(["Base Color", "Color", "Emission Color"].iter().filter_map(|s| Some(picture_of(&m.node_tree, n, s)?.0)));
    }
    let largest = if names.len() > 8 { 512 } else { 1024 };
    let known: Vec<(Weak<Image>, usize, Arc<Small>)> = KEPT.lock().unwrap().clone();
    let all: Vec<(&str, &Arc<Image>, Arc<Small>)> = names.par_iter().filter_map(|n| {
        let i = scene.images.get(*n)?;
        if let Some(k) = known.iter().find(|k| k.1 == largest && std::ptr::eq(k.0.as_ptr(), Arc::as_ptr(i)) && k.0.strong_count() > 0) { return Some((*n, i, k.2.clone())) }
        let (w, h, texels) = genga_render::shaders::images::small(n, i, &scene.base_dir, scene.frame.floor() as i32, largest).ok()?;
        let mean = texels.iter().sum::<Vec3>() / texels.len().max(1) as f32;
        (!texels.is_empty()).then(|| (*n, i, Arc::new(Small { w, h, texels, mean })))
    }).collect();
    *KEPT.lock().unwrap() = all.iter().take(8).filter(|a| a.1.frame_duration <= 1).map(|a| (Arc::downgrade(a.1), largest, a.2.clone())).collect();
    all.into_iter().map(|a| (a.0.to_string(), a.2)).collect()
}

/// How a material slot looks.
#[derive(Clone)]
struct Look {
    color: Vec3,
    /// gives light
    glow: bool,
    /// takes the colours painted on the mesh
    painted: bool,
    /// colours the surface instead of `color`
    picture: Option<Arc<Small>>,
    /// where it gives light, and how strong
    light: Option<(Arc<Small>, f32)>,
}
fn looks(scene: &EvalScene, i: &EvalInstance, pictures: &HashMap<String, Arc<Small>>) -> Vec<Look> {
    let of = |name: Option<&str>| {
        let (color, glow) = plain_look(scene, i, name);
        let mut l = Look { color, glow, painted: name.is_none(), picture: None, light: None };
        let Some((t, (n, node))) = name.and_then(|n| scene.materials.get(n)).and_then(|m| Some((&m.node_tree, m.node_tree.surface()?))) else { return l };
        let find = |s: &str| picture_of(t, n, s).and_then(|(p, plain)| Some((pictures.get(p)?, plain)));
        l.painted = ["Base Color", "Color"].iter().filter_map(|s| t.input_link(n, s)).any(|k| t.nodes.get(&k.from_node).is_some_and(|f| f.kind == "ShaderNodeVertexColor"));
        match find("Base Color").or(find("Color")) {
            Some((p, true)) if !i.mesh.uvs.is_empty() => l.picture = Some(p.clone()),
            Some((p, _)) => l.color = p.mean,
            None => {}
        }
        let k = node.inputs.get("Emission Strength").map_or(0.0, |s| s.as_f32());
        if k > 0.0 && let Some((p, plain)) = find("Emission Color") {
            l.glow = false;
            if plain && !i.mesh.uvs.is_empty() { l.light = Some((p.clone(), k)) }
        }
        l
    };
    if i.materials.is_empty() { vec![of(None)] } else { i.materials.iter().map(|m| of(m.as_deref())).collect() }
}
/// Colour and "gives light" by the numbers of a material.
fn plain_look(scene: &EvalScene, i: &EvalInstance, name: Option<&str>) -> (Vec3, bool) {
    let Some(m) = name.and_then(|n| scene.materials.get(n)) else { return (Vec3::from_slice(&i.color[..3]) * 0.8, false) };
    let c = Vec3::from_slice(&m.preview_color()[..3]);
    if let Some((_, n)) = m.node_tree.surface() {
        let k = n.inputs.get("Emission Strength").map_or(0.0, |s| s.as_f32());
        let e = n.inputs.get("Emission Color").map_or(Vec3::ZERO, |c| c.as_vec3());
        if k > 0.0 && e.max_element() * k > 0.5 {
            return (e, true);
        }
        if n.kind == "ShaderNodeEmission" {
            return (c, true);
        }
    }
    // black things still need a shape
    (c.max(Vec3::splat(0.012)), false)
}

fn surface(i: &EvalInstance, k: usize, t: usize, o: Vec3, d: Vec3, looks: &[Look], turned: Mat3) -> Surface {
    let m = &i.mesh;
    let tri = m.indices[t];
    let [a, b, c] = tri.map(|v| i.transform.transform_point3(m.positions[v as usize]));
    let (e1, e2) = (b - a, c - a);
    let flat = e1.cross(e2);
    let den = flat.dot(d);
    let depth = if den.abs() > 1e-20 { flat.dot(a - o) / den } else { (a - o).dot(d) / d.length_squared() };
    let p = o + d * depth;
    // barycentric coordinates in the triangle's plane
    let q = p - a;
    let l = flat.length_squared().max(1e-30);
    let v = (q.cross(e2).dot(flat) / l).clamp(0.0, 1.0);
    let w = (e1.cross(q).dot(flat) / l).clamp(0.0, 1.0 - v);
    let n = tri.map(|v| m.normals.get(v as usize).copied().unwrap_or(Vec3::ZERO));
    let n = n[0] * (1.0 - v - w) + n[1] * v + n[2] * w;
    let normal = (turned * n).try_normalize().filter(|n| n.is_finite()).unwrap_or(flat.normalize_or(Vec3::Z));
    let slot = m.tri_material.get(t).copied().unwrap_or(0) as usize;
    let look = looks.get(slot).or(looks.first());
    let (mut color, mut glow) = look.map_or((Vec3::splat(0.8), false), |l| (l.color, l.glow));
    if let Some(l) = look.filter(|l| l.picture.is_some() || l.light.is_some()) && m.uvs.len() == m.positions.len() {
        let uv = tri.map(|v| m.uvs[v as usize]);
        let uv = uv[0] * (1.0 - v - w) + uv[1] * v + uv[2] * w;
        if let Some(p) = &l.picture { color = p.at(uv).max(Vec3::splat(0.012)) }
        if let Some((p, k)) = &l.light {
            let e = p.at(uv);
            if e.max_element() * k > 0.5 { (color, glow) = (e.min(Vec3::ONE), true) }
        }
    }
    if !glow && look.is_some_and(|l| l.painted) && !m.colors.is_empty() {
        let c = tri.map(|v| Vec3::from_slice(&m.colors[v as usize][..3]));
        color = c[0] * (1.0 - v - w) + c[1] * v + c[2] * w;
    }
    Surface { position: p, normal, color, instance: k as u32, depth, glow }
}

/// Where to look around a sample, in 16 turns.
struct Spots([[Vec2; Spots::N]; 16]);
impl Spots {
    const N: usize = 10;
    fn new() -> Spots {
        let mut all = [[Vec2::ZERO; Self::N]; 16];
        for (t, turn) in all.iter_mut().enumerate() {
            for (k, spot) in turn.iter_mut().enumerate() {
                let a = t as f32 * 0.3927 + k as f32 * 2.39996;
                *spot = Vec2::from_angle(a) * ((k as f32 + 0.5) / Self::N as f32).sqrt();
            }
        }
        Spots(all)
    }
    /// How open the surroundings are, 0..1: darkens corners and the places where things touch.
    #[allow(clippy::too_many_arguments)]
    fn open(&self, all: &[Option<Surface>], w: usize, h: usize, x: usize, y: usize, s: &Surface, n: Vec3, reach: f32) -> f32 {
        let reach = reach.clamp(3.0, 60.0);
        // the limit in metres keeps in step with the reach in samples
        let limit = w as f32 / (reach * 1.5 * s.depth.abs().max(1e-6));
        let mut dark = 0.0;
        for spot in &self.0[(x * 7 + y * 13) % 16] {
            let q = vec2(x as f32, y as f32) + *spot * reach;
            if q.x < 0.0 || q.y < 0.0 || q.x >= w as f32 || q.y >= h as f32 {
                continue;
            }
            if let Some(q) = &all[q.y as usize * w + q.x as usize] {
                let d = q.position - s.position;
                let l = d.length();
                dark += ((n.dot(d) / l.max(1e-9)) - 0.08).max(0.0) * (1.0 - l * limit).clamp(0.0, 1.0);
            }
        }
        (1.0 - 1.7 * dark / Self::N as f32).clamp(0.25, 1.0)
    }
}

/// A shadow map around what the picture shows.
struct Shadow {
    hits: Option<Hits>,
    vp: Mat4,
}
impl Shadow {
    /// `size`: how fine, about the picture's own samples.
    fn new(shot: &Shot, sun: Vec3, seen: &[Option<Surface>], size: usize) -> Shadow {
        let size = size.clamp(512, 1536);
        let to_light = Mat4::from_quat(look_rotation(-sun)).inverse();
        let pts: Vec<Vec3> = seen.iter().step_by(61).flatten().map(|s| to_light.transform_point3(s.position)).collect();
        if pts.len() < 4 {
            return Shadow { hits: None, vp: Mat4::IDENTITY };
        }
        // far away ground would blur everything: keep the middle 96 %
        let range = |k: usize| {
            let mut v: Vec<f32> = pts.iter().map(|p| p[k]).collect();
            v.sort_by(f32::total_cmp);
            let (a, b) = (v[v.len() / 50], v[v.len() - 1 - v.len() / 50]);
            let pad = (b - a).max(0.01) * 0.12;
            (a - pad, b + pad)
        };
        let ((x0, x1), (y0, y1)) = (range(0), range(1));
        let mut depth = Aabb::EMPTY;
        for i in shot.scene.instances.iter().filter(|i| (shot.show)(i) && !i.mesh.bounds.is_empty()) {
            depth = depth.union(&i.mesh.bounds.transformed(&(Affine3A::from_mat4(to_light) * i.transform)));
        }
        let (near, far) = (depth.max.z + 0.01, depth.min.z - 0.01);
        let vp = Mat4::from_cols(vec4(2.0 / (x1 - x0), 0.0, 0.0, 0.0), vec4(0.0, 2.0 / (y1 - y0), 0.0, 0.0), vec4(0.0, 0.0, 1.0 / (far - near), 0.0), vec4(-(x1 + x0) / (x1 - x0), -(y1 + y0) / (y1 - y0), -near / (far - near), 1.0)) * to_light;
        if !vp.is_finite() {
            return Shadow { hits: None, vp };
        }
        Shadow { hits: Some(Hits::new(shot, &vp, true, size, size)), vp }
    }
    /// 1 = in the light.
    fn lit(&self, p: Vec3) -> f32 {
        let Some(h) = &self.hits else { return 1.0 };
        let c = self.vp.transform_point3(p);
        let (x, y) = ((c.x * 0.5 + 0.5) * h.w as f32, (0.5 - c.y * 0.5) * h.h as f32);
        let bias = 1.5e-3;
        let mut n = 0.0;
        for dy in [-0.9f32, 0.1, 1.1] {
            for dx in [-0.9f32, 0.1, 1.1] {
                let (qx, qy) = (x + dx, y + dy);
                let outside = qx < 0.0 || qy < 0.0 || qx >= h.w as f32 || qy >= h.h as f32;
                if outside || h.nearness(qx as usize, qy as usize) <= 2.0 - c.z + bias {
                    n += 1.0;
                }
            }
        }
        n / 9.0
    }
}

/// Lines every metre (or 0.1 m, 10 m...).
struct Grid {
    on: bool,
    ortho: bool,
    step: f32,
    /// width of a sample, in metres at 1 m (perspective) or everywhere (orthographic)
    sample: f32,
}
/// A round step: 1, 2 or 5 times a power of ten.
pub fn nice_step(v: f32) -> f32 {
    let p = 10f32.powf(v.max(1e-6).log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * p).find(|s| *s >= v * 0.999).unwrap_or(p * 10.0)
}
impl Grid {
    fn new(shot: &Shot, half: Vec2, typical: f32) -> Grid {
        let ortho = shot.camera.camera.kind == CameraKind::Ortho;
        let width = if ortho { half.x * 2.0 } else { typical * half.x * 2.0 };
        Grid { on: shot.grid, ortho, step: nice_step(width / shot.width as f32 * 45.0), sample: half.x * 2.0 / (shot.width as usize * SS) as f32 }
    }
    fn over(&self, c: Vec3, o: Vec3, d: Vec3, depth: f32, rot: Quat) -> Vec3 {
        if !self.on {
            return c;
        }
        let line = |v: f32, px: f32| {
            let q = v / self.step;
            let off = (q - q.round()).abs() * self.step;
            let axis = q.round() == 0.0;
            let k = (1.0 - off / px.max(1e-9) + 0.5).clamp(0.0, 1.0);
            (k * if axis { 0.55 } else if (q.round() as i64) % 5 == 0 { 0.3 } else { 0.16 }, axis && k > 0.0)
        };
        if self.ortho {
            if depth.is_finite() {
                return c;
            }
            let (a, b) = (o.dot(rot * Vec3::X), o.dot(rot * Vec3::Y));
            let k = line(a, self.sample).0.max(line(b, self.sample).0);
            return c.lerp(Vec3::splat(0.55), k);
        }
        // the ground plane
        let t = -o.z / d.z;
        if !(t > 0.0 && t < depth * 0.9999 && t.is_finite()) {
            return c;
        }
        let p = o + d * t;
        let px = t * self.sample;
        let fade = (1.0 - px * 6.0 / self.step).clamp(0.0, 1.0);
        let steep = (d.z.abs() / d.length()).max(0.05);
        let ((a, x0), (b, y0)) = (line(p.x, px / steep.sqrt()), line(p.y, px / steep.sqrt()));
        let tint = if y0 && b >= a { vec3(0.75, 0.12, 0.12) } else if x0 && a >= b { vec3(0.15, 0.6, 0.1) } else { Vec3::splat(0.5) };
        c.lerp(tint, a.max(b) * fade)
    }
}

/// Polygon edges on top of the surfaces that are in front.
fn wire(shot: &Shot, vp: &Mat4, ortho: bool, hits: &Hits, color: &mut [Vec3]) {
    let (w, h) = (hits.w as f32, hits.h as f32);
    for i in shot.scene.instances.iter().filter(|i| (shot.show)(i)) {
        let Some(m) = shot.scene.objects.get(&*i.object).and_then(|o| o.mesh.as_ref()) else { continue };
        let m4 = *vp * Mat4::from(i.transform);
        for e in m.edges.iter() {
            let [a, b] = e.map(|v| m4 * m.positions[v as usize].extend(1.0));
            let Some((a, b)) = cut(a, b) else { continue };
            let at = |c: Vec4| vec3((c.x / c.w * 0.5 + 0.5) * w, (0.5 - c.y / c.w * 0.5) * h, if ortho { 2.0 - c.z } else { 1.0 / c.w });
            let (a, b) = (at(a), at(b));
            let n = (b - a).truncate().abs().max_element().ceil().clamp(1.0, 6000.0);
            for s in 0..=n as usize {
                let p = a.lerp(b, s as f32 / n);
                if p.x < 0.0 || p.y < 0.0 || p.x >= w || p.y >= h {
                    continue;
                }
                let (x, y) = (p.x as usize, p.y as usize);
                if p.z * if ortho { 1.0 } else { 1.004 } + if ortho { 2e-3 } else { 0.0 } >= hits.nearness(x, y) {
                    let c = &mut color[y * hits.w + x];
                    *c = c.lerp(vec3(0.004, 0.006, 0.02), 0.85);
                }
            }
        }
    }
}
/// The part of a line in front of the near plane.
pub fn cut(a: Vec4, b: Vec4) -> Option<(Vec4, Vec4)> {
    match (a.z >= 0.0, b.z >= 0.0) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        (true, false) => Some((a, a.lerp(b, a.z / (a.z - b.z)))),
        (false, true) => Some((b.lerp(a, b.z / (b.z - a.z)), b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn shot_of(z: f32, kind: CameraKind) -> (EvalScene, EvalCamera) {
        let mesh = Arc::new(RenderMesh::from_mesh(&Primitive::from_name("cube").unwrap().build()));
        let inst = |n: &str, at: Vec3| EvalInstance { object: n.into(), mesh: mesh.clone(), transform: Affine3A::from_translation(at), prev_transform: Affine3A::IDENTITY, prev_mesh: None, materials: [].into(), visibility: Visibility::ALL, color: [1.0; 4], random: 0.0, pass_index: 0, display_type: DisplayType::Textured, particle_age: -1.0 };
        let scene = EvalScene { instances: vec![inst("Front", Vec3::ZERO), inst("Back", vec3(0.0, 6.0, z))], ..Default::default() };
        let t = Affine3A::from_rotation_translation(look_rotation(Vec3::Y), vec3(0.0, -10.0, 0.0));
        (scene, EvalCamera { object: "c".into(), camera: Arc::new(Camera { kind, ortho_scale: 8.0, ..Default::default() }), transform: t, prev_transform: t, focus_distance: 5.0 })
    }
    #[test]
    fn nearer_things_hide_farther_ones() {
        for kind in [CameraKind::Persp, CameraKind::Ortho] {
            let (scene, camera) = shot_of(0.0, kind);
            let shot = Shot { scene: &scene, camera, width: 200, height: 200, show: &|_| true, grid: false, wire: true };
            let d = draw(&shot);
            assert_eq!(d.seen.keys().collect::<Vec<_>>(), ["Front"], "{kind:?}");
            let s = d.seen["Front"];
            assert!((s.center - 0.5).abs().max_element() < 0.02, "{s:?}");
            // 2 m of the picture's width at the cube's front face, 9 m away
            let side = if kind == CameraKind::Ortho { 2.0 / 8.0 } else { 2.0 / (9.0 * 36.0 / 50.0) };
            assert!((s.area - side * side).abs() < 0.004, "{} {}", s.area, side * side);
            // half a height up: now it looks out above
            let (scene, camera) = shot_of(2.0, kind);
            let shot = Shot { scene: &scene, camera, ..shot };
            assert_eq!(visible(&shot).len(), 2);
        }
    }
    #[test]
    fn a_picture_colours_what_it_lies_on() {
        // the left half red, the right half dark; the red half gives light in the second material
        let mut png = vec![];
        let halves = image::RgbImage::from_fn(64, 64, |x, _| if x < 32 { Rgb([255, 0, 0]) } else { Rgb([20, 20, 20]) });
        halves.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let mut paint = Material::default();
        let n = paint.node_tree.add(Node::new("ShaderNodeTexImage").unwrap());
        paint.node_tree.nodes[&*n].props.insert("image".into(), "Halves".into());
        let mut lamp = paint.clone();
        paint.node_tree.link(&n, "Color", "Principled BSDF", "Base Color").unwrap();
        lamp.node_tree.link(&n, "Color", "Principled BSDF", "Emission Color").unwrap();
        lamp.node_tree.nodes["Principled BSDF"].inputs.insert("Emission Strength".into(), SocketValue::Float(2.0));
        for (m, right) in [(paint, 0..60), (lamp, 90..256)] {
            let (mut scene, camera) = shot_of(0.0, CameraKind::Ortho);
            let quad = Mesh::from_polygons(vec![vec3(-1.0, 0.0, -1.0), vec3(1.0, 0.0, -1.0), vec3(1.0, 0.0, 1.0), vec3(-1.0, 0.0, 1.0)], &[[0u32, 1, 2, 3]], &[]).unwrap();
            let mut quad = RenderMesh::from_mesh(&quad);
            quad.uvs = quad.positions.iter().map(|p| vec2(p.x + 1.0, p.z + 1.0) * 0.4999).collect::<Vec<_>>().into();
            scene.instances.truncate(1);
            (scene.instances[0].mesh, scene.instances[0].materials) = (Arc::new(quad), [Some("M".into())].into());
            scene.materials.insert("M".into(), Arc::new(m));
            scene.images.insert("Halves".into(), Arc::new(Image { packed: png.clone().into(), ..Default::default() }));
            let d = draw(&Shot { scene: &scene, camera, width: 200, height: 200, show: &|_| true, grid: false, wire: false });
            let (a, b) = (d.image.get_pixel(88, 100).0, d.image.get_pixel(112, 100).0);
            assert!(a[0] > 120 && (a[1] < 40) == (right.start == 0 || a[0] > 250), "{a:?}");
            assert!(right.contains(&(b[0] as i32)) && b[0].abs_diff(b[1]) < 12, "{b:?}");
        }
        // painted on the mesh itself, as clay is
        let (mut scene, camera) = shot_of(0.0, CameraKind::Ortho);
        let mut m = Material::default();
        let n = m.node_tree.add(Node::new("ShaderNodeVertexColor").unwrap());
        m.node_tree.link(&n, "Color", "Principled BSDF", "Base Color").unwrap();
        let mut cube = (*scene.instances[0].mesh).clone();
        cube.colors = vec![[0.0, 0.6, 0.0, 1.0]; cube.positions.len()].into();
        (scene.instances[0].mesh, scene.instances[0].materials) = (Arc::new(cube), [Some("M".into())].into());
        scene.materials.insert("M".into(), Arc::new(m));
        let g = draw(&Shot { scene: &scene, camera, width: 100, height: 100, show: &|_| true, grid: false, wire: false }).image.get_pixel(50, 50).0;
        assert!(g[1] > 100 && g[0] < 20, "{g:?}");
    }
    #[test]
    fn standing_inside_works() {
        // walls cross the near plane
        let (scene, mut camera) = shot_of(0.0, CameraKind::Persp);
        camera.transform = Affine3A::from_rotation_translation(look_rotation(vec3(1.0, 0.2, 0.1)), vec3(-0.9, 0.0, 0.0));
        let shot = Shot { scene: &scene, camera, width: 64, height: 64, show: &|_| true, grid: true, wire: false };
        assert!(visible(&shot)["Front"].area > 0.999);
        draw(&shot);
    }
    #[test]
    fn steps_are_round() {
        for (v, want) in [(0.7, 1.0), (1.0, 1.0), (1.3, 2.0), (3.0, 5.0), (0.04, 0.05), (7000.0, 10000.0)] {
            assert!((nice_step(v) / want - 1.0).abs() < 1e-4, "{v} {}", nice_step(v));
        }
    }
}
