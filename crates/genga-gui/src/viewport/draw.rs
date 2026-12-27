//! From the evaluated scene to lists the graphics card can draw: grouping copies, colours, what is
//! outside the view.

use super::{Overlays, Shading, SolidColor, Style, gpu::*, looks::Looks, nav::Eye, overlay::rgba};
use genga_core::*;
use rayon::prelude::*;
use std::{collections::{HashMap, HashSet}, sync::Arc};

/// Things computed once per evaluated scene.
pub struct Prepared {
    pub scene: Arc<EvalScene>,
    groups: Vec<Group>,
    /// per instance: middle and radius of its box in the world
    balls: Vec<(Vec3, f32)>,
    /// box around the geometry
    pub bounds: Aabb,
    /// radius of a ball around the world's origin that holds everything, lamps and cameras too
    pub size: f32,
    triangles: usize,
    /// polygon mesh of the triangles, for wires
    polygons: HashMap<usize, Arc<Mesh>>,
}
struct Group {
    mesh: Arc<RenderMesh>,
    slots: Arc<[u32]>,
    items: Vec<u32>,
}
/// Material slots a mesh uses, remembered from scene to scene.
#[derive(Default)]
pub struct SlotCache(HashMap<u64, Arc<[u32]>>);
impl SlotCache {
    fn of(&mut self, m: &RenderMesh) -> Arc<[u32]> {
        let find = || {
            let first = m.tri_material.first().copied().unwrap_or(0);
            if m.tri_material.par_iter().with_min_len(16384).all(|s| *s == first) {
                return [first].into();
            }
            let mut s: Vec<u32> = m.tri_material.iter().copied().collect::<HashSet<_>>().into_iter().collect();
            s.sort_unstable();
            s.into()
        };
        if m.topology == 0 {
            return find();
        }
        if self.0.len() > 100_000 {
            self.0.clear();
        }
        self.0.entry(m.topology).or_insert_with(find).clone()
    }
}

impl Prepared {
    pub fn new(scene: Arc<EvalScene>, slots: &mut SlotCache) -> Prepared {
        let mut at: HashMap<usize, u32> = HashMap::with_capacity(scene.instances.len().min(4096));
        let mut groups: Vec<Group> = vec![];
        let mut triangles = 0;
        for (i, x) in scene.instances.iter().enumerate() {
            let g = *at.entry(Arc::as_ptr(&x.mesh) as usize).or_insert_with(|| {
                groups.push(Group { mesh: x.mesh.clone(), slots: slots.of(&x.mesh), items: vec![] });
                groups.len() as u32 - 1
            });
            groups[g as usize].items.push(i as u32);
            triangles += x.mesh.tri_count();
        }
        let balls: Vec<(Vec3, f32)> = scene
            .instances
            .par_iter()
            .with_min_len(1024)
            .map(|x| {
                let b = &x.mesh.bounds;
                if b.is_empty() {
                    return (x.transform.translation.into(), 0.0);
                }
                let m = x.transform.matrix3;
                let s = Vec3::from(m.x_axis).length().max(Vec3::from(m.y_axis).length()).max(Vec3::from(m.z_axis).length());
                (x.transform.transform_point3(b.center()), b.radius() * s)
            })
            .collect();
        let bounds = scene.instances.iter().filter(|i| i.mesh.tri_count() > 0).fold(Aabb::EMPTY, |b, i| b.union(&i.mesh.bounds.transformed(&i.transform)));
        let far = |p: Vec3| if p.is_finite() { p.length() } else { 0.0 };
        let mut size = if bounds.is_empty() { 1.0 } else { far(bounds.min.abs().max(bounds.max.abs())) };
        for o in scene.objects.values().filter(|o| o.visible) {
            size = size.max(far(o.matrix_world.translation.into()));
        }
        let polygons = scene.objects.values().filter_map(|o| Some((Arc::as_ptr(o.render_mesh.as_ref()?) as usize, o.mesh.clone()?))).collect();
        Prepared { scene, groups, balls, bounds, size, triangles, polygons }
    }
    pub fn ball(&self, i: usize) -> (Vec3, f32) {
        self.balls[i]
    }
}

/// What besides the scene decides how objects look.
pub struct DrawCx<'a> {
    pub eye: &'a Eye,
    pub style: &'a Style,
    pub overlays: &'a Overlays,
    pub selected: &'a IndexSet<String>,
    pub active: Option<&'a str>,
    /// outlines around selected objects
    pub outline: bool,
    /// only these are shown (local view)
    pub only: Option<&'a IndexSet<String>>,
    /// objects shown with another mesh for now (sculpting, hidden faces); `None` = not at all
    pub instead: &'a HashMap<String, Option<Arc<RenderMesh>>>,
    /// those show their colours instead of the material (painting, masks)
    pub paint: bool,
    /// draws nothing but depth and lines
    pub picture: bool,
    pub ctx: &'a egui::Context,
}

pub fn random_color(name: &str) -> [f32; 4] {
    let mut h = 0xcbf29ce484222325u64;
    name.bytes().for_each(|b| h = (h ^ b as u64).wrapping_mul(0x100000001b3));
    let mut r = Rng::new(h);
    let c = egui::ecolor::Hsva::new(r.f32(), r.range(0.35, 0.6), r.range(0.55, 0.85), 1.0).to_rgb();
    [c[0], c[1], c[2], 1.0]
}

/// Fill the mesh part of a frame.
pub fn meshes(f: &mut Frame3d, p: &Prepared, looks: &mut Looks, cx: &DrawCx) {
    let scene = &p.scene;
    let shading = cx.style.shading;
    let wire_mode = shading == Shading::Wire;
    // sides of the view, pointing inwards: a ball outside of one is not seen
    let planes: Vec<Vec4> = {
        let m = (cx.eye.proj * cx.eye.view).transpose();
        [m.w_axis + m.x_axis, m.w_axis - m.x_axis, m.w_axis + m.y_axis, m.w_axis - m.y_axis].into_iter().map(|q| q / q.truncate().length().max(1e-20)).collect()
    };
    let cull = p.triangles > 200_000 && !cx.picture || p.triangles > 2_000_000;
    let visible = |i: u32| {
        let x = &scene.instances[i as usize];
        if cx.only.is_some_and(|o| !o.contains(&*x.object)) || x.visibility.0 & Visibility::HOLDOUT != 0 && cx.picture {
            return false;
        }
        if cull {
            let (c, r) = p.balls[i as usize];
            return planes.iter().all(|q| q.dot(c.extend(1.0)) > -r);
        }
        true
    };
    let has_instead = !cx.instead.is_empty();
    let alpha_all = if cx.style.xray && !wire_mode { cx.style.xray_alpha } else { 1.0 };
    let wire_overlay = cx.overlays.on && cx.overlays.wireframe && !cx.picture;
    let mut glassy: Vec<(f32, Arc<RenderMesh>, Option<u32>, Inst, Option<Arc<MaterialMaps>>)> = vec![];
    let mut wires: Vec<(Arc<Mesh>, Vec<Inst>)> = vec![];
    for g in &p.groups {
        let seen: Vec<u32> = g.items.par_iter().with_min_len(2048).copied().filter(|i| visible(*i)).collect();
        if seen.is_empty() {
            continue;
        }
        let vertex_color = !g.mesh.colors.is_empty();
        let mut spare: Vec<Inst> = vec![];
        for (k, slot) in g.slots.iter().enumerate() {
            // copies with the same pictures are drawn together
            let mut sets: Vec<(Option<Arc<MaterialMaps>>, Vec<Inst>)> = vec![];
            // the last look: many objects in a row have the same material
            let alike = !cx.picture && !cx.paint && (shading == Shading::Material || matches!(cx.style.color, SolidColor::Material | SolidColor::Vertex | SolidColor::Single));
            let mut last: Option<(Option<&str>, Inst, Option<Arc<MaterialMaps>>, f32)> = None;
            for &i in &seen {
                let x = &scene.instances[i as usize];
                if x.display_type == DisplayType::Bounds || wire_mode || x.display_type == DisplayType::Wire {
                    continue;
                }
                let swap = if has_instead { cx.instead.get(&*x.object) } else { None };
                let name = x.materials.get(*slot as usize).and_then(|m| m.as_deref());
                let mut inst = Inst::new(&x.transform);
                let mut maps = None;
                let mut alpha = 1.0;
                if cx.picture {
                    inst = inst.color([0.0; 4]);
                } else if let Some(l) = last.as_ref().filter(|l| l.0 == name) {
                    (inst, maps, alpha) = (l.1.placed(&x.transform), l.2.clone(), l.3);
                } else {
                    let mat = name.and_then(|n| scene.materials.get(n));
                    if shading == Shading::Material {
                        let look = mat.map(|m| looks.look(m).clone()).unwrap_or_default();
                        let mut base = look.base;
                        let (mut rough, mut metal) = (look.roughness, look.metallic);
                        alpha = base[3];
                        maps = mat.and_then(|m| looks.maps(scene, m, &x.mesh, cx.ctx));
                        if let Some(m) = &maps {
                            if m.base.is_some() {
                                base = [1.0; 4];
                            }
                            if m.rough_metal.is_some() {
                                (rough, metal) = (1.0, 1.0);
                            }
                        }
                        base[3] = alpha;
                        inst = inst.color(base);
                        let bits = look.toon.is_some() as u8 | (maps.as_ref().is_some_and(|m| m.normal.is_some()) as u8) << 1;
                        inst.mat = [(metal * 255.0) as u8, (rough * 255.0) as u8, bits, 0];
                        inst = inst.emit(match look.toon {
                            Some((s, shift)) => [s[0], s[1], s[2], shift],
                            None => [look.emit[0], look.emit[1], look.emit[2], 0.0],
                        });
                    } else {
                        let (c, rough) = match cx.style.color {
                            SolidColor::Material => mat.map_or(([0.8, 0.8, 0.8, 1.0], 0.4), |m| {
                                let l = looks.look(m);
                                (l.solid, l.roughness)
                            }),
                            SolidColor::Object => (x.color, 0.4),
                            SolidColor::Random => (random_color(&x.object), 0.4),
                            SolidColor::Vertex | SolidColor::Single => ([0.8, 0.8, 0.8, 1.0], 0.4),
                        };
                        inst = inst.color([c[0], c[1], c[2], 1.0]);
                        inst.mat = [0, (rough.clamp(0.0, 1.0) * 255.0) as u8, 0, if cx.style.color == SolidColor::Vertex && vertex_color { 255 } else { 0 }];
                    }
                    if cx.paint && swap.is_some() {
                        // a matt surface in its own colours
                        inst = inst.color([1.0; 4]);
                        inst.mat = [0, 200, 0, 255];
                        maps = None;
                        alpha = 1.0;
                    }
                    if alike {
                        last = Some((name, inst, maps.clone(), alpha));
                    }
                }
                inst.id = i + 1;
                let mesh = match swap {
                    Some(None) => continue,
                    Some(Some(m)) => m,
                    None => &g.mesh,
                };
                if alpha * alpha_all < 0.99 && !cx.picture {
                    glassy.push(((p.balls[i as usize].0 - cx.eye.pos).dot(cx.eye.forward()), mesh.clone(), (g.slots.len() > 1).then_some(*slot), inst, maps));
                } else if swap.is_some() {
                    let first = f.instances.len() as u32;
                    f.instances.push(inst);
                    f.meshes.push(MeshDraw { mesh: mesh.clone(), slot: (g.slots.len() > 1).then_some(*slot), instances: first..first + 1, textures: maps });
                } else {
                    let same = |a: &Option<Arc<MaterialMaps>>| match (a, &maps) {
                        (None, None) => true,
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        _ => false,
                    };
                    match sets.iter_mut().find(|s| same(&s.0)) {
                        Some(s) => s.1.push(inst),
                        None => sets.push((maps, vec![inst])),
                    }
                }
                if k == 0 && cx.outline && cx.selected.contains(&*x.object) {
                    let mut o = inst;
                    o.mat[2] = if cx.active == Some(&*x.object) { 8 } else { 0 };
                    if swap.is_none() {
                        spare.push(o);
                    }
                }
            }
            for (maps, list) in sets {
                let first = f.instances.len() as u32;
                f.instances.extend(list);
                f.meshes.push(MeshDraw { mesh: g.mesh.clone(), slot: (g.slots.len() > 1).then_some(*slot), instances: first..f.instances.len() as u32, textures: maps });
            }
        }
        if !spare.is_empty() {
            let first = f.instances.len() as u32;
            f.instances.extend(spare);
            f.outlined.push(MeshDraw { mesh: g.mesh.clone(), slot: None, instances: first..f.instances.len() as u32, textures: None });
        }
        // wires
        let Some(poly) = p.polygons.get(&(Arc::as_ptr(&g.mesh) as usize)) else { continue };
        let only_wire = poly.face_count() == 0 && poly.edge_count() > 0;
        let list: Vec<Inst> = seen
            .iter()
            .filter_map(|&i| {
                let x = &scene.instances[i as usize];
                let shown = wire_mode || only_wire || wire_overlay || x.display_type == DisplayType::Wire;
                if !shown || cx.picture && !only_wire || has_instead && cx.instead.contains_key(&*x.object) {
                    return None;
                }
                let c = if cx.outline && cx.selected.contains(&*x.object) {
                    rgba(if cx.active == Some(&*x.object) { crate::theme::ACTIVE } else { crate::theme::SELECTED })
                } else if wire_mode {
                    [0.0, 0.0, 0.0, 0.85]
                } else {
                    [0.0, 0.0, 0.0, if only_wire { 0.9 } else { 0.35 }]
                };
                let mut n = Inst::new(&x.transform).color(c);
                n.mat = [4, 0, 0, 0];
                Some(n)
            })
            .collect();
        if !list.is_empty() {
            wires.push((poly.clone(), list));
        }
    }
    for (mesh, list) in wires {
        let first = f.instances.len() as u32;
        let count = list.len() as u32;
        f.instances.extend(list);
        f.wires.push(WireDraw { mesh, edges: Some(first), picked_edges: None, dots: None, faces: None, count, through: wire_mode && cx.style.xray_wire, active_vert: u32::MAX });
    }
    if glassy.len() < 5000 {
        glassy.sort_by(|a, b| b.0.total_cmp(&a.0));
    }
    for (_, mesh, slot, inst, textures) in glassy {
        let first = f.instances.len() as u32;
        f.instances.push(inst);
        f.glassy.push(MeshDraw { mesh, slot, instances: first..first + 1, textures });
    }
}

/// View from the light over a scene: rows for the shader, and how far to push points off surfaces.
pub fn shadow_view(sun: Vec3, b: &Aabb) -> (Mat4, f32) {
    let r = b.radius().max(0.01);
    let rot = look_rotation(-sun);
    let to = Mat4::from_rotation_translation(rot, b.center()).inverse();
    let scale = Mat4::from_cols(vec4(1.0 / r, 0.0, 0.0, 0.0), vec4(0.0, 1.0 / r, 0.0, 0.0), vec4(0.0, 0.0, -0.5 / r, 0.0), vec4(0.0, 0.0, 0.5, 1.0));
    (scale * to, r * 3.0 / 2048.0)
}
/// Scene lights for the material preview.
pub fn scene_lights(scene: &EvalScene, at: Vec3) -> Vec<LightUniform> {
    let mut l: Vec<(f32, LightUniform)> = scene
        .lights
        .iter()
        .map(|l| {
            let (x, c) = (&l.light, l.light.effective_color());
            let pos: Vec3 = l.transform.translation.into();
            let dir = l.transform.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
            // watts to radiance times area over distance squared
            let (kind, k) = match x.kind {
                LightKind::Point => (0.0, x.energy / (4.0 * std::f32::consts::PI)),
                LightKind::Sun => (1.0, x.energy),
                LightKind::Spot => (2.0, x.energy / (4.0 * std::f32::consts::PI)),
                LightKind::Area => (3.0, x.energy / std::f32::consts::PI),
            };
            let (outer, inner) = ((x.spot_size * 0.5).cos(), (x.spot_size * 0.5 * (1.0 - x.spot_blend * 0.8)).cos());
            let weight = if kind == 1.0 { f32::INFINITY } else { k / pos.distance_squared(at).max(0.01) };
            (weight, LightUniform { pos: pos.extend(kind).into(), dir: dir.extend(outer).into(), color: [c[0] * k, c[1] * k, c[2] * k, inner.max(outer + 1e-3)] })
        })
        .collect();
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    l.into_iter().take(16).map(|l| l.1).collect()
}
