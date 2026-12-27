//! From a mesh, curve or text to what is drawn: shape keys, modifiers, triangles. Results are kept
//! and recognised by what went in.

use crate::{
    once, draw::DrawTopo,
    rig::Rig,
    skin::{ShapeTable, SkinTable, apply_shapes, skin},
};
use genga_core::*;
use genga_geo::{Resolver, modifiers::ModifierContext};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, OnceLock},
};

#[derive(Clone)]
pub(crate) enum Source {
    Mesh(Arc<Mesh>),
    /// curve, bevel shape with the scale of its object, taper
    Curve(Arc<Curve>, Option<(Arc<Curve>, Vec3)>, Option<Arc<Curve>>),
    Text(Arc<TextData>),
}
impl Source {
    pub fn id(&self) -> usize {
        match self {
            Source::Mesh(m) => Arc::as_ptr(m) as usize,
            Source::Curve(c, ..) => Arc::as_ptr(c) as usize,
            Source::Text(t) => Arc::as_ptr(t) as usize,
        }
    }
}
impl PartialEq for Source {
    fn eq(&self, o: &Self) -> bool {
        let opt = |a: &Option<Arc<Curve>>, b: &Option<Arc<Curve>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        match (self, o) {
            (Source::Mesh(a), Source::Mesh(b)) => Arc::ptr_eq(a, b),
            (Source::Curve(a, b, c), Source::Curve(x, y, z)) => {
                let bevel = match (b, y) {
                    (Some(b), Some(y)) => Arc::ptr_eq(&b.0, &y.0) && b.1 == y.1,
                    (b, y) => b.is_none() && y.is_none(),
                };
                Arc::ptr_eq(a, x) && bevel && opt(c, z)
            }
            (Source::Text(a), Source::Text(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Another object as modifiers see it.
#[derive(Clone, Default)]
pub(crate) struct Input {
    pub name: String,
    /// its space -> the space of the object being evaluated
    pub place: Affine3A,
    pub mesh: Option<Arc<Mesh>>,
    pub curve: Option<Arc<Curve>>,
    pub pose: Option<(Arc<Rig>, Arc<[Affine3A]>)>,
}
fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    a.as_ref().map(Arc::as_ptr) == b.as_ref().map(Arc::as_ptr)
}
impl PartialEq for Input {
    fn eq(&self, o: &Self) -> bool {
        self.name == o.name
            && self.place == o.place
            && same(&self.mesh, &o.mesh)
            && same(&self.curve, &o.curve)
            && match (&self.pose, &o.pose) {
                (Some((a, p)), Some((b, q))) => Arc::ptr_eq(a, b) && (Arc::ptr_eq(p, q) || p == q),
                (None, None) => true,
                _ => false,
            }
    }
}

/// Everything the shape of an object depends on.
#[derive(Clone, PartialEq)]
pub(crate) struct Recipe {
    pub source: Source,
    /// (shape key, value), only what is not zero
    pub shapes: Vec<(u32, f32)>,
    /// only those that are switched on
    pub modifiers: Vec<Modifier>,
    pub render: bool,
    /// set when a modifier depends on time
    pub frame: Option<f32>,
    pub fps: f32,
    /// set when a modifier depends on how the object stands in the world
    pub world: Affine3A,
    pub inputs: Vec<Input>,
    pub images: Vec<(String, Arc<Image>)>,
    pub collections: Vec<(String, Vec<String>)>,
}

pub(crate) struct Geom {
    pub recipe: Recipe,
    pub mesh: Arc<Mesh>,
    pub render: Arc<RenderMesh>,
    /// what SCATTER wants copied: object, place in this object's space, 0..1
    pub instances: Vec<(String, Affine3A, f32)>,
    pub warnings: Vec<String>,
    topo: Arc<DrawTopo>,
    skin: Option<Arc<SkinTable>>,
    bvh: OnceLock<Arc<genga_geo::bvh::MeshBvh>>,
}
impl Geom {
    pub fn bvh(&self) -> &genga_geo::bvh::MeshBvh {
        once(&self.bvh, || genga_geo::bvh::MeshBvh::new(&self.mesh))
    }
    pub fn bytes(&self) -> usize {
        self.mesh.vert_count() * 12 + self.render.positions.len() * 24 + self.mesh.corner_normals.len() * 12
    }
}

/// Results of earlier evaluations for one source.
#[derive(Default)]
pub(crate) struct Kept {
    /// holds on to the source, so that its address keeps meaning the same thing
    source: Option<Source>,
    geoms: Vec<Arc<Geom>>,
    shapes: OnceLock<Arc<ShapeTable>>,
    /// meshes after the modifiers that need nothing from outside
    stems: Vec<Stem>,
    topos: Vec<Arc<DrawTopo>>,
    skins: Vec<Arc<SkinTable>>,
    used: u64,
}
pub(crate) type Stem = (Recipe, Work);
#[derive(Default)]
pub(crate) struct Memo {
    kept: HashMap<usize, Kept>,
    clock: u64,
}
impl Memo {
    pub fn find(&self, r: &Recipe) -> Option<Arc<Geom>> {
        self.kept.get(&r.source.id())?.geoms.iter().rev().find(|g| g.recipe == *r).cloned()
    }
    pub fn of(&mut self, s: &Source) -> &Kept {
        let k = self.kept.entry(s.id()).or_default();
        k.used = self.clock;
        k.source.get_or_insert_with(|| s.clone());
        k
    }
    /// `new` is an edited `old`: tables that still fit are worth trying, and with them the renderers'
    /// triangles stay the same while someone drags vertices around.
    pub fn edited(&mut self, old: &Arc<Mesh>, new: &Arc<Mesh>) {
        let Some(k) = self.kept.get(&(Arc::as_ptr(old) as usize)) else { return };
        let (topos, skins) = (k.topos.clone(), k.skins.clone());
        let s = Source::Mesh(new.clone());
        self.of(&s);
        let k = self.kept.get_mut(&s.id()).unwrap();
        if k.topos.is_empty() {
            (k.topos, k.skins) = (topos, skins);
        }
    }
    pub fn get(&self, s: &Source) -> Option<&Kept> {
        self.kept.get(&s.id())
    }
    /// Tables that make the next frame of the same object quick.
    pub fn remember_tables(&mut self, g: &Geom) {
        self.of(&g.recipe.source);
        let k = self.kept.get_mut(&g.recipe.source.id()).unwrap();
        fn note<T>(list: &mut Vec<Arc<T>>, new: &Arc<T>) {
            if !list.iter().any(|t| Arc::ptr_eq(t, new)) {
                if list.len() >= 4 {
                    list.remove(0);
                }
                list.push(new.clone());
            }
        }
        note(&mut k.topos, &g.topo);
        g.skin.iter().for_each(|s| note(&mut k.skins, s));
    }
    pub fn add(&mut self, g: Arc<Geom>, stem: Option<Stem>) {
        self.remember_tables(&g);
        let k = self.kept.entry(g.recipe.source.id()).or_default();
        k.used = self.clock;
        if let Some(s) = stem {
            if k.stems.len() >= 4 {
                k.stems.remove(0);
            }
            k.stems.push(s);
        }
        // forget what nobody shows any more, except the last few
        const IDLE: usize = 3;
        if k.geoms.len() >= IDLE {
            let idle = k.geoms.iter().filter(|g| Arc::strong_count(g) == 1).count();
            let mut drop = (idle + 1).saturating_sub(IDLE) + k.geoms.len().saturating_sub(64);
            k.geoms.retain(|g| {
                let go = drop > 0 && Arc::strong_count(g) == 1;
                drop -= go as usize;
                !go
            });
        }
        k.geoms.push(g);
    }
    /// Once per evaluation: let go of sources that are no longer used.
    pub fn tick(&mut self) {
        self.clock += 1;
        if self.clock % 64 == 0 {
            let old = self.clock.saturating_sub(256);
            self.kept.retain(|_, k| k.used > old || k.geoms.iter().any(|g| Arc::strong_count(g) > 1));
        }
    }
}

impl Resolver for Recipe {
    fn matrix_world(&self, object: &str) -> Option<Affine3A> {
        self.input(object).map(|i| self.world * i.place)
    }
    fn mesh(&self, object: &str) -> Option<Arc<Mesh>> {
        self.input(object)?.mesh.clone()
    }
    fn curve(&self, object: &str) -> Option<Arc<Curve>> {
        self.input(object)?.curve.clone()
    }
    fn skin_matrices(&self, object: &str) -> Option<Arc<IndexMap<String, Affine3A>>> {
        let (rig, pose) = self.input(object)?.pose.as_ref()?;
        Some(Arc::new(rig.bones.iter().zip(&**pose).map(|(b, p)| (b.name.clone(), *p * b.rest_inv)).collect()))
    }
    fn image(&self, name: &str) -> Option<Arc<Image>> {
        self.images.iter().find(|(n, _)| n == name).map(|(_, i)| i.clone())
    }
    fn collection_objects(&self, name: &str) -> Vec<String> {
        self.collections.iter().find(|(n, _)| n == name).map(|(_, o)| o.clone()).unwrap_or_default()
    }
}
impl Recipe {
    fn input(&self, object: &str) -> Option<&Input> {
        self.inputs.iter().find(|i| i.name == object)
    }
}

/// A mesh on its way through the modifiers.
#[derive(Clone)]
pub(crate) struct Work {
    pub mesh: Arc<Mesh>,
    /// what `mesh` was deformed from, as long as its vertices only moved
    rest: Option<Arc<Mesh>>,
    pub instances: Vec<(String, Affine3A, f32)>,
    pub warnings: Vec<String>,
    skin: Option<Arc<SkinTable>>,
}

impl Work {
    /// Vertices went somewhere else.
    pub fn moved(&mut self, positions: Vec<Vec3>) {
        self.mesh = Arc::new(Mesh { positions: positions.into(), corner_normals: Buf::new(), primitive: None, ..(*self.mesh).clone() });
    }
}

/// The mesh before modifiers.
pub(crate) fn start(r: &Recipe, kept: Option<&Kept>) -> Work {
    let mut warnings = vec![];
    let rest = match &r.source {
        Source::Mesh(m) => m.clone(),
        Source::Curve(c, bevel, taper) => {
            // the size of the bevel object counts, its place and turn do not
            let bevel = bevel.as_ref().map(|(b, scale)| {
                let mut b = Cow::Borrowed(&**b);
                if *scale != Vec3::ONE {
                    for p in b.to_mut().splines.iter_mut().flat_map(|s| &mut s.points) {
                        (p.co, p.handle_left, p.handle_right) = (p.co * *scale, p.handle_left * *scale, p.handle_right * *scale);
                    }
                }
                b
            });
            Arc::new(genga_geo::curve::to_mesh(c, bevel.as_deref(), taper.as_deref()))
        }
        Source::Text(t) => Arc::new(genga_geo::text::to_mesh(t).unwrap_or_else(|e| {
            warnings.push(e.to_string());
            Mesh::default()
        })),
    };
    let mesh = if r.shapes.is_empty() || !matches!(r.source, Source::Mesh(_)) {
        rest.clone()
    } else {
        let table = match kept {
            Some(k) => once(&k.shapes, || ShapeTable::new(&rest)).clone(),
            None => Arc::new(ShapeTable::new(&rest)),
        };
        apply_shapes(&rest, &table, &r.shapes)
    };
    Work { mesh, rest: Some(rest), instances: vec![], warnings, skin: None }
}

/// Run some of the recipe's modifiers (CLOTH and COLLISION do nothing here).
pub(crate) fn run(w: &mut Work, r: &Recipe, which: std::ops::Range<usize>, kept: Option<&Kept>) {
    for m in &r.modifiers[which] {
        if let ModifierKind::Armature { object: Some(o), use_vertex_groups, use_deform_preserve_volume } = &m.kind {
            if let Some((Input { place, .. }, (rig, pose))) = r.input(o).and_then(|i| Some((i, i.pose.as_ref()?))) {
                if *use_vertex_groups && !w.mesh.deform.is_empty() {
                    let known = w.skin.iter().chain(kept.into_iter().flat_map(|k| k.skins.iter().rev()));
                    let t = SkinTable::get(&w.mesh, rig, known);
                    w.mesh = skin(&w.mesh, &t, pose, &place.inverse(), *use_deform_preserve_volume);
                    w.skin = Some(t);
                }
            }
            continue;
        }
        if matches!(m.kind, ModifierKind::Cloth(_) | ModifierKind::Collision { .. } | ModifierKind::Armature { .. }) {
            continue;
        }
        let cx = ModifierContext { frame: r.frame.unwrap_or(0.0), fps: r.fps, render: r.render, matrix_world: r.world, scene: r };
        let before = w.mesh.clone();
        match genga_geo::modifiers::apply(&w.mesh, m, &cx) {
            Ok(out) => {
                w.mesh = out.mesh;
                w.instances.extend(out.instances);
            }
            Err(e) => w.warnings.push(format!("modifier \"{}\": {e}", m.name)),
        }
        let moved_only = m.kind.is_deform_only() || w.mesh.corner_verts.ptr_eq(&before.corner_verts) && w.mesh.vert_count() == before.vert_count();
        if !moved_only {
            // still the same in every frame? then the triangles may be chosen from it
            w.rest = w.rest.take().filter(|rest| Arc::ptr_eq(rest, &before)).map(|_| w.mesh.clone());
        }
    }
}

/// Turn the finished mesh into triangles.
pub(crate) fn finish(w: Work, recipe: Recipe, kept: Option<&Kept>) -> Arc<Geom> {
    let known = kept.into_iter().flat_map(|k| k.topos.iter().rev());
    let topo = DrawTopo::get(&w.mesh, w.rest.as_deref(), known);
    let render = Arc::new(topo.fill(&w.mesh));
    Arc::new(Geom { recipe, render, mesh: w.mesh, instances: w.instances, warnings: w.warnings, topo, skin: w.skin, bvh: OnceLock::new() })
}

/// The number of modifiers at the start that depend on nothing but the source.
fn stem_len(m: &[Modifier]) -> usize {
    m.iter().position(|m| !m.kind.object_refs().is_empty() || m.kind.is_time_dependent() || matches!(m.kind, ModifierKind::Scatter { .. })).unwrap_or(m.len())
}

/// Do all of it, for recipes without cloth. The second result is worth keeping: see [`Memo::add`].
pub(crate) fn cook(recipe: Recipe, kept: Option<&Kept>) -> (Arc<Geom>, Option<Stem>) {
    let n = recipe.modifiers.len();
    let k = stem_len(&recipe.modifiers);
    if k == 0 || k == n {
        let mut w = start(&recipe, kept);
        run(&mut w, &recipe, 0..n, kept);
        return (finish(w, recipe, kept), None);
    }
    let stem = Recipe { modifiers: recipe.modifiers[..k].to_vec(), frame: None, world: Affine3A::IDENTITY, inputs: vec![], collections: vec![], ..recipe.clone() };
    let known = kept.and_then(|c| c.stems.iter().rev().find(|(r, _)| *r == stem)).map(|(_, w)| w.clone());
    let new = known.is_none();
    let mut w = known.unwrap_or_else(|| {
        let mut w = start(&stem, kept);
        run(&mut w, &stem, 0..k, kept);
        if stem.shapes.is_empty() {
            w.rest = Some(w.mesh.clone());
        }
        w
    });
    let keep = new.then(|| (stem, w.clone()));
    run(&mut w, &recipe, k..n, kept);
    (finish(w, recipe, kept), keep)
}
