//! A better mesh for an old one: new topology, repair, levels of detail, parts; and baking, which
//! brings the look of one object into the textures of another.

use super::*;
use crate::domains::num;
use image::RgbaImage;
use genga_geo::{bake as geo, decimate, parts, repair, retopo};
use genga_io::pbr;
use genga_render::shaders::painter::{Body, Painter, Place, Skin};
use rayon::prelude::*;

// ---------------------------------------------------------------- baking

/// The surface a texture is baked from: triangles in world space and the material of each slot.
#[derive(Clone, Default)]
pub(crate) struct Look {
    pub mesh: RenderMesh,
    pub materials: Vec<Option<String>>,
    /// the objects it is made of, and the one of each triangle: patterns lie in their space
    pub bodies: Vec<Body>,
    pub tri_body: Vec<u32>,
}
impl Look {
    pub fn add(&mut self, m: &RenderMesh, to_world: Affine3A, materials: impl Iterator<Item = Option<String>>) {
        let (nv, nm) = (self.mesh.positions.len() as u32, self.materials.len() as u32);
        let n = to_world.matrix3.inverse().transpose();
        let turned = to_world.matrix3.determinant() < 0.0;
        fn fill<T: Copy>(to: &mut Buf<T>, from: &Buf<T>, before: usize, n: usize, plain: T) {
            // either everybody has it or nobody
            if to.is_empty() && from.is_empty() {
                return;
            }
            let v = to.make_mut();
            v.resize(before, plain);
            v.extend(from.iter().copied());
            v.resize(before + n, plain);
        }
        let k = m.positions.len();
        fill(&mut self.mesh.uvs, &m.uvs, nv as usize, k, Vec2::ZERO);
        fill(&mut self.mesh.colors, &m.colors, nv as usize, k, [1.0; 4]);
        self.mesh.positions.make_mut().extend(m.positions.iter().map(|p| to_world.transform_point3(*p)));
        self.mesh.normals.make_mut().extend(m.normals.iter().map(|x| (n * *x).normalize_or(Vec3::Z)));
        self.mesh.indices.make_mut().extend(m.indices.iter().map(|t| { let [a, b, c] = t.map(|v| v + nv); if turned { [a, c, b] } else { [a, b, c] } }));
        self.mesh.tri_material.make_mut().extend(m.tri_material.iter().map(|i| i + nm));
        self.materials.extend(materials);
        if self.materials.is_empty() {
            self.materials.push(None);
        }
        // triangles without a slot belong to the last one
        let last = self.materials.len() as u32 - 1;
        self.mesh.tri_material.make_mut().iter_mut().for_each(|i| *i = (*i).min(last));
        self.mesh.bounds = Aabb::from_points(self.mesh.positions.iter());
    }
    /// The same, and remember which object it is, so that patterns in its own space can be read.
    pub fn add_body(&mut self, m: &RenderMesh, body: Body, materials: impl Iterator<Item = Option<String>>) {
        self.tri_body.resize(self.mesh.indices.len(), 0);
        self.add(m, body.to_world, materials);
        self.tri_body.resize(self.mesh.indices.len(), self.bodies.len() as u32);
        self.bodies.push(body);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Map {
    Color,
    Roughness,
    Metallic,
    /// details of the shape and the normal maps of the source
    Normal,
    /// ambient occlusion: how much of the sky a place sees
    Ao,
    Emission,
    Alpha,
    /// how far the source lies above (white) or below (black) the target; grey = on it. `height_range` in
    /// the answer: metres from black to white
    Height,
}
impl Map {
    pub(crate) const LOOK: [Map; 4] = [Map::Color, Map::Roughness, Map::Metallic, Map::Normal];
    pub fn name(self) -> &'static str {
        match self {
            Map::Color => "color",
            Map::Roughness => "roughness",
            Map::Metallic => "metallic",
            Map::Normal => "normal",
            Map::Ao => "ao",
            Map::Emission => "emission",
            Map::Alpha => "alpha",
            Map::Height => "height",
        }
    }
    fn is_color(self) -> bool {
        matches!(self, Map::Color | Map::Emission)
    }
}
#[derive(Clone, Debug)]
pub(crate) struct BakeOptions {
    pub maps: Vec<Map>,
    pub size: u32,
    /// how far the surfaces may be apart, metres
    pub reach: f32,
    /// ambient occlusion: how far a wall still darkens, metres
    pub far: f32,
    pub rays: u32,
    /// part of the progress of the whole call
    pub during: (f32, f32),
}
/// What asset.finish wants beside it.
#[derive(Default)]
pub(crate) struct Extra {
    /// hard edges to be shown round
    pub round: Option<genga_geo::finish::Rims>,
    /// how far above the surface details may lie that are only painted on it, and which bodies they are
    pub above: Option<(f32, Vec<bool>)>,
}
pub(crate) struct Baked {
    pub maps: Vec<(Map, RgbaImage)>,
    /// maps that have the same value everywhere
    pub even: Vec<(Map, Vec3)>,
    /// a picture holds light up to 1; this many times brighter it is
    pub glow: f32,
    /// metres from black to white in the height map
    pub rise: f32,
    /// part of the used pixels that found nothing
    pub missed: f32,
    /// part of the texture that is used
    pub used: f32,
}
/// What a place of the source looks like.
type At<'a> = Box<dyn Fn(Map, Vec2, Vec4) -> Vec4 + Send + Sync + 'a>;

/// Read the materials of `from` at the places that belong to the texture pixels of `to`.
pub(crate) fn bake(s: &mut Session, doc: &Doc, from: &Look, to: &RenderMesh, o: &BakeOptions) -> Result<Baked> {
    bake_with(s, doc, from, to, o, &Extra::default())
}
pub(crate) fn bake_with(s: &mut Session, doc: &Doc, from: &Look, to: &RenderMesh, o: &BakeOptions, extra: &Extra) -> Result<Baked> {
    if to.uvs.is_empty() {
        return Err(Error::invalid("the target has no UV map; make one with mesh.uv_unwrap"));
    }
    if from.mesh.indices.is_empty() {
        return Err(Error::invalid("there is no surface to bake from"));
    }
    let during = |k: f32| o.during.0 + (o.during.1 - o.during.0) * k;
    s.progress(during(0.0), "Baking: reading materials")?;
    let empty = NodeTree::principled();
    let trees: Vec<NodeTree> = from.materials.iter().map(|m| m.as_ref().and_then(|m| doc.materials.get(m)).map_or_else(|| empty.clone(), |m| pbr::flat(doc, &m.node_tree))).collect();
    let mut readers: Vec<pbr::Reader> = trees.iter().map(|t| pbr::Reader::new(doc, t, &Default::default())).collect();
    let mut warned = vec![];
    // what is more than pictures and numbers is worked out as the renderer does it
    let known = from.tri_body.len() == from.mesh.indices.len();
    let mut hard = vec![];
    let surfaces: Vec<pbr::Surface> = readers
        .iter_mut()
        .map(|r| {
            let mut x = r.surface();
            x.plain();
            hard.push(known && !x.warnings.is_empty());
            if !known { warned.append(&mut x.warnings) }
            x.warnings.clear();
            x
        })
        .collect();
    let painter = if hard.contains(&true) { Some(painter(s, doc, from)) } else { None };
    if let Some(p) = &painter { warned.extend(p.warnings.iter().cloned()) }
    let eye = painter.as_ref().map(|p| (p.eye(), from.materials.iter().map(|m| p.find(m.as_deref())).collect::<Vec<usize>>()));
    warned.sort();
    warned.dedup();
    for w in warned.into_iter().take(3) {
        s.note(w);
    }
    let normal_maps: Vec<Option<(Arc<genga_io::bake::Picture>, genga_io::nodes::Tex, f32)>> = readers.iter().zip(&surfaces).map(|(r, x)| x.normal.as_ref().and_then(|(t, k)| Some((r.picture(&t.image)?, t.clone(), *k)))).collect();
    let looks: Vec<At> = surfaces
        .iter()
        .map(|x| -> At {
            Box::new(move |m, uv, color| {
                let get = |n: &str| { let p = x.get(n); p.value.at(&genga_io::bake::Place { uv: vec![uv; p.uv.len().max(1)], color }) };
                match m {
                    Map::Color => get("Base Color"),
                    Map::Roughness => get("Roughness"),
                    Map::Metallic => get("Metallic"),
                    Map::Emission => get("Emission Color") * get("Emission Strength").x.max(0.0),
                    Map::Alpha => if matches!(x.alpha, pbr::Alpha::Opaque) { Vec4::ONE } else { get("Alpha") },
                    _ => Vec4::ONE,
                }
            })
        })
        .collect();
    let origin = geo::Origin::new(&from.mesh);
    let n = o.size as usize;
    let layout = geo::Layout::new(to, o.size);
    let widths = pixel_widths(to, o.size);
    let used = layout.tri.iter().filter(|t| **t != u32::MAX).count();
    if used == 0 {
        return Err(Error::invalid("the UV map of the target lies outside the texture; pack it with mesh.uv_pack or make a new one with mesh.uv_unwrap"));
    }
    let nm = o.maps.len();
    let mut px: Vec<Vec<Vec4>> = vec![vec![Vec4::ZERO; n * n]; nm];
    let mut missed = 0usize;
    // in stripes, so that it can be cancelled and tells how far it is
    let stripe = (n / 16).max(1);
    for y0 in (0..n).step_by(stripe) {
        s.progress(during(0.05 + 0.85 * y0 as f32 / n as f32), "Baking")?;
        let range = y0 * n..((y0 + stripe) * n).min(n * n);
        let rows: Vec<Option<Vec<Vec4>>> = range
            .clone()
            .into_par_iter()
            .with_min_len(64)
            .map(|i| {
                let mut sum = vec![Vec4::ZERO; nm];
                let mut hits = 0.0;
                let mut seen = false;
                let memo = std::cell::RefCell::new(vec![]);
                for (turn, q) in [vec2(-0.25, -0.25), vec2(0.25, 0.25), vec2(-0.25, 0.25), vec2(0.25, -0.25)].into_iter().enumerate() {
                    let Some(t) = layout.texel(i, q) else { continue };
                    seen = true;
                    let over = extra.above.as_ref().and_then(|(h, which)| origin.over(t.position, t.normal, *h, |tri| which[from.tri_body[tri as usize] as usize]));
                    let Some(mut f) = over.or_else(|| origin.at(t.position, t.normal, o.reach)) else { continue };
                    hits += 1.0;
                    if let Some(r) = &extra.round { f.normal = r.round(f.position, f.normal, from.tri_body[f.tri as usize]) }
                    let tri = from.mesh.indices[f.tri as usize];
                    let mix2 = |b: &Buf<Vec2>| if b.is_empty() { Vec2::ZERO } else { (0..3).map(|k| b[tri[k] as usize] * f.weights[k]).sum() };
                    let uv = mix2(&from.mesh.uvs);
                    let color = if from.mesh.colors.is_empty() { Vec4::ONE } else { (0..3).map(|k| Vec4::from(from.mesh.colors[tri[k] as usize]) * f.weights[k]).sum() };
                    let slot = from.mesh.tri_material[f.tri as usize] as usize;
                    let skin: Option<Skin> = eye.as_ref().filter(|_| hard[slot]).map(|(e, number)| {
                        let own = from.tri_body[f.tri as usize];
                        let [a, b, c] = tri.map(|v| from.mesh.positions[v as usize]);
                        let geo_normal = (b - a).cross(c - a).normalize_or(f.normal);
                        let at = Place { position: f.position, normal: f.normal, geo_normal, uv, grad: gradients(&from.mesh, tri), color, width: widths[t.tri as usize], pick: ((turn as f32 + (i as f32 * 0.618_034).fract()) * 0.25).fract(), island: 0.0 };
                        let open = |p: Vec3, d: Vec3, far: f32, rays: u32| {
                            let inside = d.dot(f.normal) < 0.0;
                            if let Some(m) = memo.borrow().iter().find(|m: &&(bool, f32, f32)| m.0 == inside && m.1 == far) { return m.2 }
                            let blocked = |a: Vec3, b: Vec3| origin.hit(a, b, far).is_some_and(|t| !inside || from.tri_body[t as usize] == own);
                            let v = geo::openness(p, d, far, rays.max(24), &mut Rng::new(i as u64), blocked);
                            memo.borrow_mut().push((inside, far, v));
                            v
                        };
                        e.look(number[slot], &at, &from.bodies[own as usize], &open)
                    });
                    for (k, m) in o.maps.iter().enumerate() {
                        let before = sum[k];
                        sum[k] += match m {
                            Map::Normal => {
                                let mut w = skin.map_or(f.normal, |s| s.normal);
                                if skin.is_some() {
                                } else if let Some((pic, tex, strength)) = &normal_maps[slot] {
                                    w = mapped(&from.mesh, f.tri, f.normal, pic.sample(place(tex, uv), tex.extension, tex.closest), *strength).unwrap_or(w);
                                }
                                vec3(w.dot(t.tangent), w.dot(t.bitangent), w.dot(t.normal)).extend(1.0)
                            }
                            // one place per pixel: the rays are many
                            Map::Ao if hits == 1.0 => {
                                let mut r = Rng::new(i as u64);
                                Vec4::splat(origin.openness(f.position, f.normal, o.far, o.rays, &mut r))
                            }
                            Map::Height => Vec4::splat((f.position - t.position).dot(t.normal)),
                            Map::Ao => before / (hits - 1.0),
                            m => match skin {
                                Some(s) => match m {
                                    Map::Color => s.color.extend(1.0),
                                    Map::Roughness => Vec4::splat(s.roughness),
                                    Map::Metallic => Vec4::splat(s.metallic),
                                    Map::Emission => s.emission.extend(1.0),
                                    _ => Vec4::splat(s.alpha),
                                },
                                None => looks[slot](*m, uv, color),
                            },
                        };
                    }
                }
                if hits == 0.0 {
                    return seen.then(Vec::new);
                }
                Some(sum.into_iter().map(|v| v / hits).collect())
            })
            .collect();
        for (i, r) in range.zip(rows) {
            match r {
                Some(v) if v.is_empty() => missed += 1,
                Some(v) => v.into_iter().zip(&mut px).for_each(|(v, p)| p[i] = v.truncate().extend(1.0)),
                None => {}
            }
        }
    }
    s.progress(during(0.92), "Baking: filling the gaps")?;
    let (mut glow, mut rise) = (1.0, 0.0);
    let mut even = vec![];
    let maps = o.maps.iter().zip(px).map(|(m, mut p)| {
        if *m == Map::Emission {
            glow = p.iter().filter(|v| v.w > 0.0).fold(1.0f32, |g, v| g.max(v.truncate().max_element()));
            p.par_iter_mut().for_each(|v| *v = (v.truncate() / glow).extend(v.w));
        }
        if *m == Map::Height {
            rise = p.iter().filter(|v| v.w > 0.0).fold(1e-9f32, |a, v| a.max(v.x.abs())) * 2.0;
            p.par_iter_mut().filter(|v| v.w > 0.0).for_each(|v| *v = Vec3::splat(v.x / rise + 0.5).extend(1.0));
        }
        if *m == Map::Normal {
            p.par_iter_mut().filter(|v| v.w > 0.0).for_each(|v| *v = v.truncate().normalize_or(Vec3::Z).extend(1.0));
        }
        let mut used = p.iter().filter(|v| v.w > 0.0).map(|v| v.truncate());
        if let Some(first) = used.next().filter(|a| used.all(|b| b.abs_diff_eq(*a, 2e-3))) { even.push((*m, first)) }
        geo::spread(&mut p, n);
        (*m, paint(&p, n, *m))
    });
    let maps = maps.collect();
    Ok(Baked { maps, even, glow, rise, missed: missed as f32 / used as f32, used: used as f32 / (n * n) as f32 })
}
/// The materials of a surface as programs.
fn painter(s: &mut Session, doc: &Doc, from: &Look) -> Painter {
    let mut e = (*s.eval_render(doc, doc.scene.frame_current as f32)).clone();
    e.instances.clear();
    e.materials = from.materials.iter().flatten().filter_map(|m| Some((m.clone(), doc.materials.get(m)?.clone()))).collect();
    e.images = doc.images.clone();
    e.node_groups = doc.node_groups.clone();
    Painter::new(&e)
}
/// How U and V grow over a triangle, per metre.
fn gradients(m: &RenderMesh, t: [u32; 3]) -> [Vec3; 2] {
    if m.uvs.is_empty() {
        return [Vec3::ZERO; 2];
    }
    let [a, b, c] = t.map(|v| m.positions[v as usize]);
    let [p, q, r] = t.map(|v| m.uvs[v as usize]);
    let (e1, e2) = (b - a, c - a);
    let x = e1.cross(e2);
    let k = 1.0 / x.length_squared().max(1e-30);
    let (g1, g2) = (e2.cross(x) * k, x.cross(e1) * k);
    let (u, v) = (q - p, r - p);
    [g1 * u.x + g2 * v.x, g1 * u.y + g2 * v.y]
}
/// Metres that a pixel of the texture covers, per triangle.
fn pixel_widths(m: &RenderMesh, size: u32) -> Vec<f32> {
    m.indices
        .par_iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| m.positions[v as usize]);
            let [p, q, r] = t.map(|v| m.uvs[v as usize]);
            let (area, pixels) = ((b - a).cross(c - a).length(), (q - p).perp_dot(r - p).abs() * (size as f32).powi(2));
            if pixels > 1e-9 { (area / pixels).sqrt() } else { 0.0 }
        })
        .collect()
}
/// Pixels with v = 0 first to a picture with the first row at the top.
fn paint(p: &[Vec4], n: usize, m: Map) -> RgbaImage {
    let mut out = RgbaImage::new(n as u32, n as u32);
    out.par_chunks_exact_mut(n * 4).enumerate().for_each(|(y, row)| {
        for (x, o) in row.chunks_exact_mut(4).enumerate() {
            let v = p[(n - 1 - y) * n + x];
            let c = match m {
                Map::Normal => {
                    // the empty parts look straight up
                    let v = v.truncate().normalize_or(Vec3::Z);
                    (v * 0.5 + 0.5).to_array().map(|x| (x * 255.0).round() as u8)
                }
                m if m.is_color() => color::linear_to_srgb8(v.truncate().clamp(Vec3::ZERO, Vec3::ONE).to_array()),
                _ => [(v.x.clamp(0.0, 1.0) * 255.0).round() as u8; 3],
            };
            o.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    });
    out
}
fn place(t: &genga_io::nodes::Tex, uv: Vec2) -> Vec2 {
    let Some((o, r, s)) = t.transform else { return uv };
    let q = uv * Vec2::from(s);
    let (sin, cos) = r.sin_cos();
    vec2(q.x * cos - q.y * sin, q.x * sin + q.y * cos) + Vec2::from(o)
}
/// A normal from the normal map of the source.
fn mapped(m: &RenderMesh, tri: u32, n: Vec3, c: Vec4, strength: f32) -> Option<Vec3> {
    let t = m.indices[tri as usize];
    let [p, q, r] = t.map(|v| m.positions[v as usize]);
    let [a, b, c2] = t.map(|v| m.uvs[v as usize]);
    let (e1, e2, u1, u2) = (q - p, r - p, b - a, c2 - a);
    let det = u1.perp_dot(u2);
    if det.abs() < 1e-14 {
        return None;
    }
    let du = (e1 * u2.y - e2 * u1.y) * det.signum();
    let x = (du - n * n.dot(du)).try_normalize()?;
    let y = n.cross(x) * det.signum();
    let v = c.truncate() * 2.0 - 1.0;
    Some((x * (v.x * strength) + y * (v.y * strength) + n * v.z.max(0.05)).normalize_or(n))
}

/// Put baked maps into the document and wire them up as one material.
pub(crate) fn dress(s: &mut Session, name: &str, baked: Baked) -> Result<(String, Map2)> {
    dress_as(s, name, baked, None)
}
/// The same for glass: what is even becomes a number instead of a picture.
pub(crate) fn dress_as(s: &mut Session, name: &str, baked: Baked, glass: Option<Clear>) -> Result<(String, Map2)> {
    let mut tree = NodeTree::principled();
    let shader = tree.main_shader().ok_or_else(|| Error::other("no shader"))?;
    tree.nodes[&shader].set_input("Metallic", &json!(0.0))?;
    tree.nodes[&shader].set_input("Roughness", &json!(0.5))?;
    let mut images = Map2::new();
    if let Some(c) = glass {
        tree.nodes[&shader].set_input("Transmission Weight", &json!(c.transmission))?;
        tree.nodes[&shader].set_input("Alpha", &json!(c.alpha))?;
    }
    let flat = !baked.maps.iter().any(|m| m.0 == Map::Normal);
    for (m, i) in baked.maps {
        if let Some((_, v)) = baked.even.iter().find(|e| glass.is_some() && e.0 == m) {
            match m {
                Map::Color => tree.nodes[&shader].set_input("Base Color", &json!([v.x, v.y, v.z, 1.0]))?,
                Map::Roughness => tree.nodes[&shader].set_input("Roughness", &json!(v.x))?,
                Map::Emission => {
                    tree.nodes[&shader].set_input("Emission Color", &json!([v.x, v.y, v.z, 1.0]))?;
                    tree.nodes[&shader].set_input("Emission Strength", &json!(baked.glow))?;
                }
                _ => {}
            }
            continue;
        }
        let image = Image { packed: crate::pictures::png(&i).into(), colorspace: if m.is_color() { ColorSpace::Srgb } else { ColorSpace::NonColor }, ..Default::default() };
        let image = s.doc.add_image(&format!("{name} {}", m.name()), image);
        images.insert(m.name().into(), json!(image));
        let mut t = Node::new("ShaderNodeTexImage")?;
        t.set_prop("image", &json!(image))?;
        t.label = m.name().into();
        let t = tree.add(t);
        match m {
            Map::Color => tree.link(&t, "Color", &shader, "Base Color")?,
            Map::Roughness => tree.link(&t, "Color", &shader, "Roughness")?,
            Map::Metallic => tree.link(&t, "Color", &shader, "Metallic")?,
            Map::Alpha => tree.link(&t, "Color", &shader, "Alpha")?,
            Map::Emission => {
                tree.link(&t, "Color", &shader, "Emission Color")?;
                tree.nodes[&shader].set_input("Emission Strength", &json!(baked.glow))?;
            }
            // the normal map shows the same details already
            Map::Height if flat => {
                let mut k = Node::new("ShaderNodeDisplacement")?;
                k.set_input("Scale", &json!(baked.rise))?;
                k.set_input("Midlevel", &json!(0.5))?;
                let k = tree.add(k);
                tree.link(&t, "Color", &k, "Height")?;
                let out = tree.nodes.iter().find(|n| n.1.kind == "ShaderNodeOutputMaterial").map(|n| n.0.clone()).ok_or_else(|| Error::other("no output"))?;
                tree.link(&k, "Displacement", &out, "Displacement")?;
            }
            Map::Height => {}
            Map::Normal => {
                let k = tree.add(Node::new("ShaderNodeNormalMap")?);
                tree.link(&t, "Color", &k, "Color")?;
                tree.link(&k, "Normal", &shader, "Normal")?;
            }
            // light in corners is what the renderer works out itself; game engines want the picture
            Map::Ao => {
                let group = genga_io::gltf::extras_group(&mut s.doc);
                let mut g = Node::new("ShaderNodeGroup")?;
                g.set_prop("node_tree", &json!(group))?;
                g.inputs.insert("Thickness".into(), SocketValue::Float(0.0));
                let g = tree.add(g);
                tree.link(&t, "Color", &g, "Occlusion")?;
            }
        }
    }
    tree.arrange();
    let name = s.doc.add_material(name, Material { node_tree: tree, ..Default::default() });
    Ok((name, images))
}
type Map2 = serde_json::Map<String, Value>;

/// Everything that `objects` show, in world space, also when they are hidden.
pub(crate) fn look_of(s: &mut Session, objects: &[String]) -> Result<Look> {
    let mut doc = s.doc.clone();
    for n in objects {
        let o = doc.object_mut(n)?;
        (o.hide_viewport, o.hide_render) = (false, false);
    }
    let frame = doc.scene.frame_current as f32;
    let e = s.eval_render(&doc, frame);
    let mut l = Look::default();
    for i in e.instances.iter().filter(|i| objects.iter().any(|n| **n == *i.object)) {
        l.add_body(&i.mesh, Body::of(i), i.materials.iter().cloned());
    }
    Ok(l)
}
/// How much light goes through a material: glass and water by transmission, thin cloth by alpha. Nothing for solid
/// ones; pictures with holes, like leaves, count as solid.
#[derive(Clone, Copy)]
pub(crate) struct Clear {
    pub transmission: f32,
    pub alpha: f32,
}
pub(crate) fn clear(d: &Doc, material: &str) -> Option<Clear> {
    let tree = pbr::flat(d, &d.materials.get(material)?.node_tree);
    let mut r = pbr::Reader::new(d, &tree, &Default::default());
    let mut x = r.surface();
    x.plain();
    let fixed = |n: &str, usual: f32| x.get(n).constant().map_or(usual, |v| v.x);
    let c = Clear { transmission: fixed("Transmission Weight", 0.0), alpha: if x.alpha == pbr::Alpha::Blend { fixed("Alpha", 1.0) } else { 1.0 } };
    (c.transmission * (1.0 - fixed("Metallic", 0.0)) > 0.5 || c.alpha < 0.9).then_some(c)
}
/// Which faces are glass: they hide nothing. Empty when none is. `worn`: the materials of the object, which come before
/// those of its mesh.
pub(crate) fn clear_faces(d: &Doc, m: &Mesh, worn: &[Option<String>]) -> Vec<bool> {
    let name = |i: usize| worn.get(i).and_then(|n| n.as_ref()).or_else(|| m.materials.get(i)?.as_ref());
    let slots: Vec<bool> = (0..m.materials.len().max(worn.len())).map(|i| name(i).is_some_and(|n| clear(d, n).is_some())).collect();
    if !slots.contains(&true) { return vec![] }
    (0..m.face_count()).map(|f| slots.get(m.material_of(f) as usize) == Some(&true)).collect()
}
/// Does a material show more than one colour?
pub(crate) fn is_painted(d: &Doc, material: &str) -> bool {
    d.materials.get(material).is_some_and(|m| m.node_tree.nodes.values().any(|n| n.kind.starts_with("ShaderNodeTex") || n.kind == "ShaderNodeVertexColor" || n.kind == "ShaderNodeAttribute"))
}
fn picture_size(v: Option<u32>, auto: u32) -> Result<u32> {
    match v {
        None => Ok(auto),
        Some(v) if (16..=8192).contains(&v) => Ok(v),
        Some(v) => Err(Error::invalid(format!("\"size\" is {v}; a texture has 16 to 8192 pixels per side, for example 2048"))),
    }
}
fn report_missed(s: &mut Session, missed: f32) {
    if missed > 0.01 {
        s.note(format!("{:.0}% of the texture found no surface to read and took the colours beside it; raise \"distance\"", (missed * 100.0).ceil()));
    }
}

/// Bake the look of objects into the textures of another one: colours, roughness, metal, the details of
/// the shape as a normal map, dark corners.
///
/// Typical: `from` a detailed model, `to` a light one at the same place. Without `from`, all materials
/// of the object itself (also procedural ones like noise and mixed nodes) become one set of pictures,
/// ready for game engines. The target gets a new material with the pictures.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BakeP {
    /// objects to read; default: the target itself
    from: Option<Names>,
    /// object that gets the textures; needs a UV map without overlaps, one is made when it has none
    to: Option<String>,
    /// default: color, roughness, metallic, normal
    maps: Option<Vec<Map>>,
    /// pixels per side of the textures (default 2048)
    size: Option<u32>,
    /// how far the two surfaces may be apart, metres; default: 4% of the size of the target
    distance: Option<f32>,
    /// ao: how far away a wall still darkens, metres; default: 20% of the size of the target
    ao_distance: Option<f32>,
    /// ao: rays per pixel
    #[serde(default = "rays")]
    ao_samples: u32,
    /// name of the new material; default: name of the target and "baked"
    material: Option<String>,
}
fn rays() -> u32 {
    48
}
fn bake_op(s: &mut Session, p: BakeP) -> Result<Value> {
    let to = Work::plain(s, p.to.as_deref())?.object;
    let mut from = match &p.from {
        Some(n) => s.targets(Some(n))?.iter().flat_map(|n| s.doc.with_descendants(n)).collect(),
        None => vec![to.clone()],
    };
    from.retain(|n| s.doc.mesh_of(n).is_ok() || !matches!(s.doc.objects[n].data, ObjectData::Mesh(_) | ObjectData::Empty));
    if from.is_empty() {
        return Err(Error::invalid("none of the objects in \"from\" has a surface; pass mesh objects"));
    }
    if from.len() > 1 {
        from.retain(|n| *n != to);
    }
    let mut maps = p.maps.unwrap_or_else(|| Map::LOOK.to_vec());
    maps.dedup();
    if maps.is_empty() {
        return Err(Error::invalid("\"maps\" is empty; choose from color, roughness, metallic, normal, ao, height, emission, alpha"));
    }
    let size = picture_size(p.size, 2048)?;
    let source = look_of(s, &from)?;
    if s.doc.mesh_of(&to)?.uv_maps.is_empty() {
        s.sub("mesh.uv_unwrap", json!({ "object": to }))?;
        s.note(format!("\"{to}\" had no UV map and got one"));
    }
    let target = look_of(s, std::slice::from_ref(&to))?.mesh;
    let span = target.bounds.size().length().max(1e-6);
    finite("distance", p.distance.into_iter().chain(p.ao_distance))?;
    let o = BakeOptions { maps, size, reach: p.distance.unwrap_or(span * 0.04).max(span * 1e-5), far: p.ao_distance.unwrap_or(span * 0.2).max(span * 1e-5), rays: p.ao_samples.clamp(4, 1024), during: (0.0, 0.98) };
    let doc = s.doc.clone();
    let baked = bake(s, &doc, &source, &target, &o)?;
    report_missed(s, baked.missed);
    let (used, rise) = (baked.used, baked.rise);
    let (material, images) = dress(s, p.material.as_deref().unwrap_or(&format!("{to} baked")), baked)?;
    s.sub("material.assign", json!({ "objects": to, "material": material }))?;
    Ok(tidy(json!({ "object": to, "material": material, "images": images, "size": size, "used": used, "height_range": (rise > 0.0).then_some(rise) })))
}

// ---------------------------------------------------------------- new topology

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Symmetric {
    #[default]
    None,
    /// left and right the same when the old shape nearly is
    Auto,
    X,
    Y,
    Z,
}
/// `true`, `false` or an angle in degrees.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Sharp {
    Yes(bool),
    Angle(f32),
}
/// Rebuild a mesh with even quads that follow its shape, for editing, animating, sculpting and games.
///
/// Turns dense or messy triangles (from scans, generators, booleans, sculpting) into a clean mesh with
/// about as many faces as you ask for. What the textures showed is baked into new ones, together with
/// the details of the shape that no longer fit the mesh; weights of bones come along.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RetopoP {
    object: Option<String>,
    /// how many faces the new mesh should have, about: 500 a prop for a phone, 5000 a character, 20000 a detailed one
    #[serde(default = "faces")]
    faces: usize,
    /// only quads (default) or even triangles
    #[serde(default = "yes")]
    quads: bool,
    /// keep edges sharper than 40 degrees, or than the angle given here; false: round them
    #[serde(default = "sharp")]
    keep_sharp: Sharp,
    /// both halves the same, across an axis of the object: "x" (left and right), "y", "z", or "auto" when it nearly is
    #[serde(default)]
    symmetry: Symmetric,
    /// smaller faces where the shape is thin: 0 all the same size, 1 most different
    #[serde(default = "half")]
    adapt: f32,
    /// bake colours, roughness, metal and details into new textures; default: when the object has textures
    bake: Option<bool>,
    /// pixels per side of the new textures; default: from the number of faces
    texture: Option<u32>,
    /// keep the old object, hidden, under this name
    keep: Option<String>,
}
fn faces() -> usize {
    5000
}
fn sharp() -> Sharp {
    Sharp::Yes(true)
}
fn half() -> f32 {
    0.5
}
fn yes() -> bool {
    true
}
fn retopo_op(s: &mut Session, p: RetopoP) -> Result<Value> {
    let w = Work::sized(s, p.object.as_deref())?;
    let old = w.mesh.clone();
    if old.face_count() == 0 {
        return Err(Error::invalid(format!("\"{}\" has no faces to rebuild", w.object)));
    }
    if !(12..=1_000_000).contains(&p.faces) {
        return Err(Error::invalid(format!("\"faces\" is {}; use 12 to 1000000, for example 5000", p.faces)));
    }
    finite("adapt", [p.adapt])?;
    let sharp = match p.keep_sharp {
        Sharp::Yes(false) => None,
        Sharp::Yes(true) => Some(40.0),
        Sharp::Angle(a) if a > 0.0 && a < 180.0 => Some(a),
        Sharp::Angle(a) => return Err(Error::invalid(format!("\"keep_sharp\" is {a}; use true, false or an angle between 0 and 180 degrees"))),
    };
    let object = w.object.clone();
    s.progress(0.0, "Reading the shape")?;
    let mirror = match p.symmetry {
        Symmetric::None => None,
        Symmetric::Auto => mirror_of(&old),
        a => {
            let axis = a as usize - Symmetric::X as usize;
            let y = repair::symmetry(&old, axis);
            if let Some(y) = y.filter(|y| y.error > 0.03) {
                s.note(format!("the two halves were not alike ({:.0}% of the size apart on average), so one side changed a lot", y.error * 100.0));
            }
            Some((axis, y.map_or(0.0, |y| y.at)))
        }
    };
    s.progress(0.05, "Laying new faces")?;
    let mut new = retopo::retopo(&old, &retopo::Retopo { faces: p.faces, quads: p.quads, sharp: sharp.map(f32::to_radians), adapt: p.adapt.clamp(0.0, 1.0), mirror, seed: 0 })?;
    if !p.quads {
        new.set_smooth(true);
    }
    let tree = genga_geo::bvh::MeshBvh::new(&old);
    carry_weights(&old, &tree, &mut new);
    if !old.shape_keys.is_empty() {
        s.note("shape keys belong to the old points and are gone; keep the old object with \"keep\" if they matter");
    }
    let bad = retopo::misfit(&new, &old);
    if bad > 0.03 {
        s.note(format!("about {:.0}% of the surface does not fit: it has parts thinner than these faces. Use more \"faces\", take apart what overlaps (mesh.parts), or keep the triangles and lighten them with mesh.lod", bad * 100.0));
    }
    // how well it fits, as part of the size
    let size = old.bounds().size().length().max(1e-9);
    let off: f32 = new.positions.par_iter().map(|q| tree.nearest(*q, f32::INFINITY).map_or(0.0, |h| h.distance)).sum::<f32>() / new.vert_count().max(1) as f32 / size;
    let names: Vec<String> = w.cx.materials.iter().flatten().cloned().collect();
    let do_bake = p.bake.unwrap_or_else(|| names.iter().any(|m| is_painted(&s.doc, m)));
    let mut source = Look::default();
    if do_bake {
        source.add(&RenderMesh::from_mesh(&old), Affine3A::IDENTITY, w.cx.materials.iter().cloned());
    } else {
        // every face takes the material of the place below it
        new.materials = old.materials.clone();
        if !old.face_material.is_empty() {
            let of: Vec<u32> = (0..new.face_count()).into_par_iter().map(|f| tree.nearest(new.face_center(f), f32::INFINITY).map_or(0, |h| old.material_of(h.face as usize))).collect();
            new.face_material = of.into();
        }
        if !old.uv_maps.is_empty() {
            s.note("the UV map is gone; make a new one with mesh.uv_unwrap, or pass \"bake\": true");
        }
    }
    if let Some(name) = &p.keep {
        let mut o = (**s.doc.object(&object)?).clone();
        (o.hide_viewport, o.hide_render) = (true, true);
        let data = s.doc.add_mesh(name, (*w.base).clone());
        o.data = ObjectData::Mesh(data);
        s.doc.add_object(name, o);
    }
    let faces = new.face_count();
    let quads = new.faces().filter(|f| f.len() == 4).count() as f32 / faces.max(1) as f32;
    let mut r = w.store(s, new)?;
    if do_bake {
        s.progress(0.5, "Unwrapping")?;
        unwrap(s, &object)?;
        let size_px = picture_size(p.texture, if faces < 1500 { 1024 } else if faces < 30_000 { 2048 } else { 4096 })?;
        let target = RenderMesh::from_mesh(&Work::sized(s, Some(&object))?.mesh);
        let doc = s.doc.clone();
        let baked = bake(s, &doc, &source, &target, &BakeOptions { maps: Map::LOOK.to_vec(), size: size_px, reach: size * 0.03, far: size, rays: 8, during: (0.55, 0.97) })?;
        report_missed(s, baked.missed);
        let (material, images) = dress(s, &object, baked)?;
        s.sub("material.assign", json!({ "objects": object, "material": material }))?;
        r["material"] = json!(material);
        r["images"] = json!(images);
    }
    r["quads"] = num(quads);
    r["off"] = json!(off);
    if let Some((axis, _)) = mirror {
        r["symmetry"] = json!(["x", "y", "z"][axis]);
    }
    Ok(tidy(r))
}
/// A new UV map for a texture that is baked anyway: few seams when that fills the texture well, else
/// many flat pieces, which always works.
pub(crate) fn unwrap(s: &mut Session, object: &str) -> Result<()> {
    let m = s.doc.mesh_of(object)?;
    if m.faces().filter(|f| f.len() == 4).count() * 10 > m.face_count() * 9 {
        let r = s.sub("mesh.uv_unwrap", json!({ "object": object, "method": "auto" }))?;
        let good = |k: &str, f: &dyn Fn(f64) -> bool| r[k].as_f64().is_some_and(f);
        if good("fill", &|x| x > 0.4) && good("stretch", &|x| x < 1.3) && good("overlap", &|x| x < 0.01) {
            return Ok(());
        }
    }
    s.sub("mesh.uv_unwrap", json!({ "object": object, "method": "smart", "margin": 0.003 }))?;
    Ok(())
}
/// The mirror plane of a shape that is nearly the same on both sides.
pub(crate) fn mirror_of(m: &Mesh) -> Option<(usize, f32)> {
    let best = [0, 1].into_iter().filter_map(|a| repair::symmetry(m, a)).min_by(|a, b| a.error.total_cmp(&b.error))?;
    (best.error < 0.006).then_some((best.axis, best.at))
}
/// Weights of bones and other vertex groups for a new mesh on the same surface.
fn carry_weights(old: &Mesh, tree: &genga_geo::bvh::MeshBvh, new: &mut Mesh) {
    if old.vertex_groups.is_empty() || old.deform.is_empty() {
        return;
    }
    let rows: Vec<Vec<VertWeight>> = new
        .positions
        .par_iter()
        .map(|p| {
            let Some(h) = tree.nearest(*p, f32::INFINITY) else { return vec![] };
            let mut sum: Vec<VertWeight> = vec![];
            for (c, k) in face_weights(old, h.face, h.position) {
                for w in old.deform.of(old.corner_verts[c as usize] as usize) {
                    match sum.iter_mut().find(|x| x.group == w.group) {
                        Some(x) => x.weight += w.weight * k,
                        None => sum.push(VertWeight { weight: w.weight * k, ..*w }),
                    }
                }
            }
            sum.retain(|w| w.weight > 1e-4);
            sum
        })
        .collect();
    new.vertex_groups = old.vertex_groups.clone();
    new.deform = Deform::from_rows(&rows);
}

// ---------------------------------------------------------------- repair, levels, parts

/// Make a found mesh usable: closes holes, takes apart edges with more than two faces, turns faces the
/// right way out, removes doubles, crumbs and needles. For models from scans, generators and careless
/// exports. The answer says what was wrong and what is left.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RepairP {
    object: Option<String>,
    /// close holes: true (all), false, or only those with at most this many edges
    #[serde(default = "all_holes")]
    holes: Holes,
    /// remove loose pieces smaller than this part of the whole (default 0.02); 0 keeps everything
    #[serde(default = "crumbs")]
    crumbs: f32,
    /// pull in needles that stick out
    #[serde(default = "yes")]
    spikes: bool,
    /// also remove pieces inside that nobody can see; what is behind glass stays
    #[serde(default)]
    hidden: bool,
    /// parts that float, as the head of a hammer above its handle, are joined with a short bar
    #[serde(default)]
    join: bool,
}
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Holes {
    Yes(bool),
    UpTo(usize),
}
fn all_holes() -> Holes {
    Holes::Yes(true)
}
fn crumbs() -> f32 {
    0.02
}
/// Parts float when they are further apart than this part of the whole.
pub(crate) const FLOATS: f32 = 0.004;
fn repair_op(s: &mut Session, p: RepairP) -> Result<Value> {
    if !(0.0..1.0).contains(&p.crumbs) {
        return Err(Error::invalid(format!("\"crumbs\" is {}; it is a part of the whole, 0 to 1, for example 0.02", p.crumbs)));
    }
    let w = Work::plain(s, p.object.as_deref())?;
    let state = |m: &Mesh| { let (open, crowded, pieces) = repair::flaws(m); json!({ "open_edges": open, "crowded_edges": crowded, "pieces": pieces }) };
    let before = state(&w.mesh);
    let holes = match p.holes { Holes::Yes(false) => None, Holes::Yes(true) => Some(0), Holes::UpTo(n) => Some(n.max(3)) };
    s.progress(0.1, "Repairing")?;
    let (m, done) = repair::repair(&w.mesh, &repair::Repair { crumbs: p.crumbs, spikes: p.spikes, holes });
    let clear = if p.hidden { clear_faces(&s.doc, &m, &s.doc.object(&w.object)?.materials) } else { vec![] };
    let (m, inner) = match p.hidden.then(|| repair::drop_hidden_but_glass(&m, &clear)) {
        Some((less, n)) if n > 0 => {
            // what nobody sees may still close the skin from behind
            let shows = crate::domains::asset::inside_shows;
            if shows(&less) > shows(&m) + 0.0005 {
                s.note("the pieces inside stay: without them one could look into the model");
                (m, 0)
            } else {
                (less, n)
            }
        }
        _ => (m, 0),
    };
    let (m, gaps) = if p.join { genga_geo::loose::join_parts(&m, m.bounds().size().length() * FLOATS, 1) } else { (m, vec![]) };
    let after = state(&m);
    let mut changed: serde_json::Map<String, Value> = json!(done).as_object().unwrap().iter().filter(|(_, v)| **v != json!(0)).map(|(k, v)| (k.clone(), v.clone())).collect();
    if inner > 0 {
        changed.insert("hidden".into(), json!(inner));
    }
    if !gaps.is_empty() {
        changed.insert("joined".into(), json!(gaps.len()));
    }
    let mut r = if changed.is_empty() { counts(&w.object, &w.mesh) } else { w.store(s, m)? };
    r["changed"] = json!(changed);
    r["before"] = before;
    r["after"] = after;
    Ok(r)
}

/// Lighter copies of an object for the distance (levels of detail): each has fewer triangles, keeps UVs
/// and textures and stays at the same place. They are hidden; export them by name.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LodP {
    object: Option<String>,
    /// how many copies (default 3); each has half the triangles of the one before
    levels: Option<usize>,
    /// or the size of each copy as part of the original: [0.5, 0.2, 0.05]
    ratios: Option<Vec<f32>>,
    /// show them side by side instead of hiding them
    #[serde(default)]
    show: bool,
}
fn lod_op(s: &mut Session, p: LodP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let ratios = match (p.ratios, p.levels) {
        (Some(r), _) if !r.is_empty() && r.len() <= 8 && r.iter().all(|x| *x > 0.0 && *x < 1.0) => r,
        (Some(_), _) => return Err(Error::invalid("\"ratios\" takes 1 to 8 numbers between 0 and 1, for example [0.5, 0.25, 0.1]")),
        (None, n) => (1..=at_most("levels", n.unwrap_or(3) as u32, 8)?.max(1)).map(|i| 0.5f32.powi(i as i32)).collect(),
    };
    let old = s.doc.object(&w.object)?.clone();
    let home: Vec<String> = s.doc.collections_of(&w.object).map(String::from).collect();
    let place = s.matrix_world(&w.object)?;
    let step = s.bounds(&w.object)?.size().x * 1.25;
    if !w.base.shape_keys.is_empty() {
        s.note("the copies have no shape keys");
    }
    let mut out = vec![json!({ "object": w.object, "triangles": w.base.tri_count() })];
    let mut last = (*w.base).clone();
    last.shape_keys.clear();
    for (i, ratio) in ratios.iter().enumerate() {
        s.progress(i as f32 / ratios.len() as f32, "Making levels of detail")?;
        // from the last level: faster, and the levels resemble each other
        let k = ratio * w.base.tri_count() as f32 / last.tri_count().max(1) as f32;
        let m = if k < 1.0 { decimate::collapse(&last, k) } else { decimate::collapse(&w.base, *ratio) };
        let tris = m.tri_count();
        if tris == 0 {
            s.note(format!("level {} would have no triangles left, so the levels end there", i + 1));
            break;
        }
        let name = format!("{}_LOD{}", w.object, i + 1);
        let data = s.doc.add_mesh(&name, m.clone());
        let o = Object { data: ObjectData::Mesh(data), hide_viewport: !p.show, hide_render: !p.show, ..(*old).clone() };
        let n = s.doc.add_object(&name, o);
        for c in &home {
            s.doc.collection_mut(c)?.objects.push(n.clone());
        }
        if p.show {
            let mut t = place;
            t.translation.x += step * (i + 1) as f32;
            s.set_matrix_world(&n, t)?;
        }
        out.push(json!({ "object": n, "triangles": tris }));
        last = m;
    }
    Ok(json!({ "levels": out }))
}

/// Split one mesh into the parts a person would name: wheels, legs, a lid, a head. It looks for
/// creases, jumps in thickness and changes of colour, and names the parts after their place
/// ("left_wheel_front", "leg_back_right"). The largest part stays the object, the others become objects
/// of their own, turn around their middle and move with it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PartsP {
    object: Option<String>,
    /// at most this many parts
    #[serde(default = "sixteen")]
    most: usize,
    /// no part smaller than this share of the surface
    #[serde(default = "crumbs")]
    least: f32,
    /// how different neighbours must be to be two parts: 0.2 gives many, 1 few
    #[serde(default = "half")]
    apart: f32,
    /// also split where the colour changes
    #[serde(default = "yes")]
    colors: bool,
    /// false: only store the parts as vertex groups
    #[serde(default = "yes")]
    separate: bool,
    /// close the openings where parts were taken off
    #[serde(default = "yes")]
    cap: bool,
}
fn sixteen() -> usize {
    16
}
fn parts_op(s: &mut Session, p: PartsP) -> Result<Value> {
    finite("least", [p.least, p.apart])?;
    let w = Work::sized(s, p.object.as_deref())?;
    if w.mesh.face_count() == 0 {
        return Err(Error::invalid(format!("\"{}\" has no faces to split", w.object)));
    }
    s.progress(0.05, "Looking for parts")?;
    let colors = if p.colors { face_colors(&s.doc, &w.mesh, &w.cx.materials) } else { None };
    let found = parts::parts(&w.mesh, &parts::Parts { most: p.most.clamp(1, 200), least: p.least.clamp(0.0, 0.5), apart: p.apart.clamp(0.05, 2.0) }, colors.as_deref());
    let object = w.object.clone();
    let total = w.mesh.face_count() as f32;
    let mut out: Vec<Value> = found.iter().map(|x| json!({ "name": x.name, "faces": x.faces.len(), "share": num(x.faces.len() as f32 / total) })).collect();
    if found.len() < 2 {
        s.note("it looks like one part; try \"apart\": 0.25, or take a part off by hand with mesh.separate and a selector");
        return Ok(json!({ "object": object, "parts": out }));
    }
    if !p.separate {
        let mut m = (*w.base).clone();
        let mut rows = m.deform.to_rows(m.vert_count());
        for (x, o) in found.iter().zip(&mut out) {
            let name = genga_core::unique_name(&x.name, |n| m.vertex_groups.iter().any(|g| g == n));
            let g = m.vertex_groups.len() as u32;
            o["name"] = json!(name);
            m.vertex_groups.push(name);
            let verts: std::collections::BTreeSet<u32> = x.faces.iter().flat_map(|f| m.face_verts(*f as usize)).copied().collect();
            verts.into_iter().for_each(|v| rows[v as usize].push(VertWeight { group: g, weight: 1.0 }));
        }
        m.deform = Deform::from_rows(&rows);
        *s.doc.mesh_of_mut(&object)? = m;
        return Ok(json!({ "object": object, "vertex_groups": out }));
    }
    let main = (0..found.len()).max_by_key(|i| found[*i].faces.len()).unwrap();
    let old = s.doc.object(&object)?.clone();
    let home: Vec<String> = s.doc.collections_of(&object).map(String::from).collect();
    let closed = repair::flaws(&w.base).0 == 0;
    let close = |m: Mesh| if p.cap && closed { fill_holes(&m, None, 0).0.mesh } else { m };
    let tidy_up = |mut m: Mesh| { (m.vert_select, m.edge_select, m.face_select) = Default::default(); m.primitive = None; m };
    let place = s.matrix_world(&object)?;
    let mut others = vec![];
    for (i, x) in found.iter().enumerate().filter(|(i, _)| *i != main) {
        let m = tidy_up(close(extract(&w.base, &x.faces, &[], &[])));
        let data = s.doc.add_mesh(&x.name, m);
        let o = Object { data: ObjectData::Mesh(data), animation: Default::default(), ..(*old).clone() };
        let n = s.doc.add_object(&x.name, o);
        for c in &home {
            s.doc.collection_mut(c)?.objects.push(n.clone());
        }
        out[i]["name"] = json!(n);
        others.push(n);
    }
    let rest = tidy_up(close(extract(&w.base, &found[main].faces, &[], &[])));
    out[main]["name"] = json!(object);
    *s.doc.mesh_of_mut(&object)? = rest;
    for n in &others {
        s.set_matrix_world(n, place)?;
    }
    s.sub("object.origin", json!({ "objects": others, "to": "center" }))?;
    for n in &others {
        crate::domains::object::set_parent(s, n, &object, None, true)?;
    }
    Ok(json!({ "object": object, "parts": out }))
}
/// Base colours at places given by UV, colour attribute and material slot.
fn colors_at(d: &Doc, materials: &[Option<String>], n: usize, what: &str, at: impl Fn(usize) -> (Vec2, Vec4, u32) + Sync) -> Vec<Vec3> {
    let one = NodeTree::principled();
    let names: Vec<Option<&String>> = if materials.is_empty() { vec![None] } else { materials.iter().map(|m| m.as_ref()).collect() };
    let trees: Vec<NodeTree> = names.iter().map(|n| n.and_then(|n| d.materials.get(n)).map_or_else(|| one.clone(), |m| pbr::flat(d, &m.node_tree))).collect();
    let mut readers: Vec<pbr::Reader> = trees.iter().map(|t| pbr::Reader::new(d, t, &Default::default())).collect();
    let looks: Vec<pbr::Surface> = readers.iter_mut().map(|r| { let mut x = r.surface(); x.plain(); x }).collect();
    (0..n)
        .into_par_iter()
        .with_min_len(256)
        .map(|i| {
            let (uv, color, slot) = at(i);
            let p = looks[(slot as usize).min(looks.len() - 1)].get(what);
            p.value.at(&genga_io::bake::Place { uv: vec![uv; p.uv.len().max(1)], color }).truncate()
        })
        .collect()
}
/// The colour in the middle of each face, `None` when all are the same.
fn face_colors(d: &Doc, m: &Mesh, materials: &[Option<String>]) -> Option<Vec<Vec3>> {
    let uv = m.uv_maps.get(m.active_uv).filter(|u| u.data.len() == m.corner_count());
    let col = m.colors.get(m.active_color).filter(|c| c.domain == Domain::Corner && c.data.len() == m.corner_count());
    let out = colors_at(d, materials, m.face_count(), "Base Color", |f| {
        let r = m.face_range(f);
        let k = 1.0 / r.len().max(1) as f32;
        let at = uv.map_or(Vec2::ZERO, |u| u.data[r.clone()].iter().sum::<Vec2>() * k);
        (at, col.map_or(Vec4::ONE, |c| c.data[r.clone()].iter().map(|c| Vec4::from(*c)).sum::<Vec4>() * k), m.material_of(f))
    });
    out.iter().any(|c| c.distance(out[0]) > 0.02).then_some(out)
}
/// The colour in the middle of each triangle.
pub(crate) fn look_colors(d: &Doc, l: &Look) -> Vec<Vec3> {
    look_values(d, l, "Base Color")
}
/// An input of the material in the middle of each triangle.
pub(crate) fn look_values(d: &Doc, l: &Look, what: &str) -> Vec<Vec3> {
    let m = &l.mesh;
    colors_at(d, &l.materials, m.indices.len(), what, |i| {
        let t = m.indices[i];
        let uv = if m.uvs.is_empty() { Vec2::ZERO } else { t.iter().map(|v| m.uvs[*v as usize]).sum::<Vec2>() / 3.0 };
        let color = if m.colors.is_empty() { Vec4::ONE } else { t.iter().map(|v| Vec4::from(m.colors[*v as usize])).sum::<Vec4>() / 3.0 };
        (uv, color, m.tri_material[i])
    })
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.retopo", retopo_op);
    r.op("mesh.bake", bake_op);
    r.op("mesh.repair", repair_op);
    r.op("mesh.lod", lod_op);
    r.op("mesh.parts", parts_op);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(s: &mut Session, op: &str, p: Value) -> (Value, Vec<String>) {
        let r = s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
        for (n, m) in &s.doc.meshes {
            m.validate().unwrap_or_else(|e| panic!("{op} {p} broke {n}: {e}"));
        }
        (r.result, r.warnings)
    }
    fn pixels(s: &Session, image: &Value) -> RgbaImage {
        image::load_from_memory(&s.doc.images[image.as_str().unwrap()].packed).unwrap().to_rgba8()
    }
    /// Colours of a picture at the middle of each face, with the place of the face.
    fn on_faces(s: &Session, object: &str, image: &Value) -> Vec<(Vec3, Vec3)> {
        let (m, i) = (s.doc.mesh_of(object).unwrap(), pixels(s, image));
        let uv = genga_geo::uv::active_uv(m);
        (0..m.face_count())
            .map(|f| {
                let r = m.face_range(f);
                let at = uv[r.clone()].iter().sum::<Vec2>() / r.len() as f32;
                let q = i.get_pixel(((at.x * i.width() as f32) as u32).min(i.width() - 1), (((1.0 - at.y) * i.height() as f32) as u32).min(i.height() - 1));
                (m.face_center(f), vec3(q[0] as f32, q[1] as f32, q[2] as f32) / 255.0)
            })
            .collect()
    }
    /// A dense ball, red on the left (+X) and blue on the right.
    fn two_colors() -> Session {
        let mut s = Session::with(Doc::empty());
        go(&mut s, "object.add", json!({"type": "ico_sphere", "name": "Ball", "size": 2, "params": {"subdivisions": 6}}));
        go(&mut s, "material.add", json!({"name": "Red", "color": "#ff0000", "roughness": 0.2, "objects": "Ball"}));
        go(&mut s, "material.add", json!({"name": "Blue", "color": "#0000ff", "roughness": 0.8}));
        let m = s.doc.mesh_of_mut("Ball").unwrap();
        m.materials = vec![Some("Red".into()), Some("Blue".into())];
        m.face_material = (0..m.face_count()).map(|f| (m.face_center(f).x < 0.0) as u32).collect::<Vec<_>>().into();
        s.doc.object_mut("Ball").unwrap().materials.clear();
        s
    }
    #[test]
    fn retopo_keeps_the_look() {
        let mut s = two_colors();
        let (r, w) = go(&mut s, "mesh.retopo", json!({"object": "Ball", "faces": 800, "bake": true, "texture": 512, "keep": "Old", "symmetry": "x"}));
        assert!(w.is_empty(), "{w:?}");
        assert!((500..1200).contains(&r["faces"].as_u64().unwrap()) && r["quads"] == 1.0 && r["off"].as_f64().unwrap() < 0.005, "{r}");
        assert!(s.doc.objects["Old"].hide_render);
        let colors = on_faces(&s, "Ball", &r["images"]["color"]);
        for (p, c) in colors.iter().filter(|(p, _)| p.x.abs() > 0.1) {
            assert!(if p.x > 0.0 { c.x > 0.9 && c.z < 0.1 } else { c.z > 0.9 && c.x < 0.1 }, "{p} {c}");
        }
        let rough = on_faces(&s, "Ball", &r["images"]["roughness"]);
        assert!(rough.iter().filter(|(p, _)| p.x > 0.1).all(|(_, c)| (c.x - 0.2).abs() < 0.02));
        // a ball on a ball: the normal map is nearly flat
        let n = on_faces(&s, "Ball", &r["images"]["normal"]);
        assert!(n.iter().all(|(_, c)| c.z > 0.95), "{:?}", n.iter().map(|c| c.1.z).fold(1.0, f32::min));
        // without baking the materials stay
        let mut s = two_colors();
        let (r, _) = go(&mut s, "mesh.retopo", json!({"object": "Ball", "faces": 800}));
        assert!(r["images"].is_null());
        let m = s.doc.mesh_of("Ball").unwrap();
        assert!((0..m.face_count()).all(|f| m.face_center(f).x.abs() < 0.1 || (m.material_of(f) == 1) == (m.face_center(f).x < 0.0)));
    }
    #[test]
    fn details_become_a_normal_map() {
        // a flat square gets the slopes of a wavy one
        let mut s = Session::with(Doc::empty());
        go(&mut s, "object.add", json!({"type": "grid", "name": "Wave", "size": [2, 2, 0], "params": {"x_subdivisions": 200, "y_subdivisions": 200}}));
        go(&mut s, "object.add", json!({"type": "plane", "name": "Flat", "size": [2, 2, 0]}));
        let m = s.doc.mesh_of_mut("Wave").unwrap();
        m.positions = m.positions.iter().map(|p| p.with_z((p.x * 10.0).sin() * 0.03)).collect::<Vec<_>>().into();
        m.set_smooth(true);
        let (r, w) = go(&mut s, "mesh.bake", json!({"from": "Wave", "to": "Flat", "maps": ["normal", "ao", "height"], "size": 256}));
        assert!(w.is_empty(), "{w:?}");
        // the height map: white on the crests, and how many metres that is
        assert!((r["height_range"].as_f64().unwrap() - 0.06).abs() < 1e-3, "{r}");
        let h = pixels(&s, &r["images"]["height"]);
        for x in [20u32, 77, 128, 201] {
            let want = 0.5 + 0.5 * (((x as f32 + 0.5) / 256.0 * 2.0 - 1.0) * 10.0).sin();
            assert!((h.get_pixel(x, 128)[0] as f32 / 255.0 - want).abs() < 0.03, "{x}: {:?} instead of {want}", h.get_pixel(x, 128));
        }
        let i = pixels(&s, &r["images"]["normal"]);
        for x in [20u32, 77, 128, 201] {
            // u runs along x on a plane
            let at = (x as f32 + 0.5) / 256.0 * 2.0 - 1.0;
            let n = vec3(-0.3 * (at * 10.0).cos(), 0.0, 1.0).normalize();
            let p = i.get_pixel(x, 128);
            let got = vec3(p[0] as f32, p[1] as f32, p[2] as f32) / 127.5 - 1.0;
            assert!(got.distance(n) < 0.04, "{x}: {got} instead of {n}");
        }
        assert!(s.doc.node_groups.contains_key("glTF Material Output"));
        let e = s.call("mesh.bake", json!({"from": "Nothing", "to": "Flat"})).unwrap_err().to_string();
        assert!(e.contains("Nothing"), "{e}");
        // too far away: said, not hidden
        go(&mut s, "object.transform", json!({"objects": "Wave", "location": [0, 0, 3]}));
        let (_, w) = go(&mut s, "mesh.bake", json!({"from": "Wave", "to": "Flat", "maps": ["color"], "size": 64}));
        assert!(w.iter().any(|w| w.contains("distance")), "{w:?}");
    }
    #[test]
    fn many_materials_become_one() {
        let mut s = two_colors();
        s.doc.mesh_of_mut("Ball").unwrap().uv_maps.clear();
        let (r, w) = go(&mut s, "mesh.bake", json!({"to": "Ball", "size": 512, "maps": ["color"]}));
        assert!(w.iter().any(|w| w.contains("UV")), "{w:?}");
        let colors = on_faces(&s, "Ball", &r["images"]["color"]);
        assert!(colors.iter().filter(|(p, _)| p.x.abs() > 0.1).all(|(p, c)| (c.x > c.z) == (p.x > 0.0)));
        assert_eq!(s.doc.mesh_of("Ball").unwrap().face_material.len(), 0);
    }
    #[test]
    fn repair_says_what_it_did() {
        let mut s = Session::with(Doc::empty());
        go(&mut s, "object.add", json!({"type": "sphere", "name": "A"}));
        go(&mut s, "mesh.delete", json!({"object": "A", "select": {"faces": [3, 4, 200]}, "what": "faces"}));
        let (r, _) = go(&mut s, "mesh.repair", json!({"object": "A"}));
        assert_eq!((&r["changed"]["filled_holes"], &r["after"]["open_edges"]), (&json!(2), &json!(0)), "{r}");
        assert!(r["before"]["open_edges"].as_u64().unwrap() > 0);
        let (r, _) = go(&mut s, "mesh.repair", json!({"object": "A"}));
        assert_eq!(r["changed"], json!({}));
        assert!(s.call("mesh.repair", json!({"object": "A", "crumbs": 5})).unwrap_err().to_string().contains("0.02"));
    }
    #[test]
    fn levels_get_lighter() {
        let mut s = two_colors();
        let (r, _) = go(&mut s, "mesh.lod", json!({"object": "Ball", "levels": 3}));
        let n: Vec<u64> = r["levels"].as_array().unwrap().iter().map(|l| l["triangles"].as_u64().unwrap()).collect();
        assert!(n.len() == 4 && n.windows(2).all(|w| (w[1] as f32 / w[0] as f32 - 0.5).abs() < 0.05), "{n:?}");
        assert!(s.doc.objects["Ball_LOD2"].hide_render);
        assert!(s.call("mesh.lod", json!({"object": "Ball", "ratios": [2]})).unwrap_err().to_string().contains("between 0 and 1"));
    }
    #[test]
    fn a_stool_comes_apart() {
        let mut s = Session::with(Doc::empty());
        let mut all = vec![json!("Seat")];
        go(&mut s, "object.add", json!({"type": "cylinder", "name": "Seat", "size": [1, 1, 0.1], "location": [0, 0, 1]}));
        for (x, y) in [(-0.3, -0.3), (0.3, -0.3), (-0.3, 0.3), (0.3, 0.3)] {
            let (r, _) = go(&mut s, "object.add", json!({"type": "cylinder", "name": "L", "size": [0.08, 0.08, 1], "location": [x, y, 0.47]}));
            all.push(r["objects"][0]["name"].clone());
        }
        if all.iter().any(|a| a.is_null()) {
            all = s.doc.objects.keys().map(|k| json!(k)).collect();
        }
        for o in &all[1..] {
            go(&mut s, "mesh.boolean", json!({"object": "Seat", "with": o, "operation": "union", "keep": false}));
        }
        let (r, _) = go(&mut s, "mesh.parts", json!({"object": "Seat"}));
        let names: Vec<&str> = r["parts"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(["left_leg_front", "right_leg_front", "left_leg_back", "right_leg_back"].iter().all(|n| names.contains(n)), "{names:?}");
        for n in &names {
            assert_eq!(repair::flaws(s.doc.mesh_of(n).unwrap()).0, 0, "{n} is open");
        }
        assert_eq!(s.doc.objects["left_leg_front"].parent.as_deref(), Some("Seat"));
        let b = s.bounds("left_leg_front").unwrap();
        assert!((b.center() - vec3(0.3, -0.3, 0.45)).length() < 0.1, "{b:?}");
    }
}
