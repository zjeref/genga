//! Keeps evaluated frames up to date: works out which nodes are affected by a change, computes them
//! level by level (in parallel), and runs simulations.

use crate::{
    Quality,
    copies,
    geometry::{Geom, Memo, Recipe, Stem, cook, finish, run, start},
    graph::{Cone, Graph, Id, Node, same_structure},
    scene,
    state::{Cx, Look, Out, State, compute, pose, recipe},
};
use genga_core::*;
use genga_sim::*;
use rayon::prelude::*;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Keeps everything it computed: the next call only redoes what changed (other frame, edited
/// datablocks). Use one evaluator per open document.
///
/// Results depend only on the document and the frame, never on what was evaluated before.
#[derive(Default)]
pub struct Evaluator {
    /// the document as of the last call
    doc: Doc,
    graph: Option<Arc<Graph>>,
    /// goes up with every change of the document
    revision: u64,
    work: Workshop,
    frames: Vec<Finished>,
    /// frames that were thrown away lately; asking for one again means we should keep more
    dropped: VecDeque<(u32, Quality)>,
    room: usize,
    clock: u64,
    warnings: Vec<String>,
    pub(crate) shown: crate::held::Shown,
}

/// What evaluating leaves behind besides frames.
#[derive(Default)]
struct Workshop {
    memo: Memo,
    sims: HashMap<SimId, Sim>,
    /// per node: a number that changes with its datablock
    versions: Vec<u64>,
    next_version: u64,
    /// simulation keys by the nodes they depend on, for the current document
    keys: HashMap<(Id, bool), u64>,
}
/// Which simulation: kind, object, number within the object, and quality where it matters.
type SimId = (SimKind, Arc<str>, usize, Quality);
struct Sim {
    cache: Cache,
    /// what the cache was computed from, see [`Workshop::sim_key`]
    key: u64,
    /// the scene around it at the frame it asked about last
    side: Option<State>,
}
enum Cache {
    Rigid(RigidCache),
    Cloth(ClothCache),
    Particles(ParticleCache),
    Spring(SpringCache),
}

struct Finished {
    state: State,
    scene: Option<Arc<EvalScene>>,
    layout: scene::Layout,
    used: u64,
    /// the revision `scene` was built for
    built: u64,
    /// objects whose drawing may be out of date in `scene`
    touched: Vec<u32>,
    /// materials, lights, world... changed
    touched_data: bool,
}

/// One object at one frame, see [`Evaluator::range`].
#[derive(Clone, Debug)]
pub struct Sample {
    pub frame: f32,
    pub matrix_world: Affine3A,
    /// with animation and drivers applied, before constraints
    pub object: Arc<Object>,
    /// armatures: posed bones, bone space -> armature space
    pub bones: Arc<[Affine3A]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimKind {
    RigidBodies,
    Springs,
    Cloth,
    Particles,
}
/// How far one simulation is, see [`Evaluator::simulated`].
#[derive(Clone, Debug)]
pub struct Simulated {
    pub kind: SimKind,
    /// empty for rigid bodies: they are simulated together
    pub object: Arc<str>,
    /// which particle system, or which cloth modifier, of the object
    pub index: usize,
    /// cloth is computed separately for the viewport and the final render
    pub quality: Quality,
    /// first and last frame that are ready; `None` before anything was computed
    pub frames: Option<(f32, f32)>,
    pub warnings: Vec<String>,
}

impl Evaluator {
    pub fn new() -> Self {
        Self::default()
    }

    /// The scene at a frame (fractions are fine). The same document, frame and quality give the same
    /// `Arc`, and whatever did not change since an earlier call keeps its `Arc` as well.
    pub fn eval(&mut self, doc: &Doc, frame: f32, quality: Quality) -> Arc<EvalScene> {
        let frame = if frame.is_finite() { frame } else { doc.scene.frame_start as f32 };
        self.sync(doc);
        self.work.memo.tick();
        self.clock += 1;
        // (a state can have gone on to another frame since its scene was made)
        let ready = |f: &Finished| f.state.frame == frame && f.state.quality == quality && f.built == self.revision && f.scene.as_ref().is_some_and(|s| s.frame == frame);
        if let Some(f) = self.frames.iter_mut().find(|f| ready(f)) {
            f.used = self.clock;
            let scene = f.scene.clone().unwrap();
            self.collect_warnings(frame, quality);
            return scene;
        }
        let g = self.graph.clone().unwrap();
        // a frame earlier, for motion blur; the same thing when nothing moves
        if !g.moving.is_empty() {
            self.frame(&g, frame - 1.0, quality);
        }
        let now = self.frame(&g, frame, quality);
        let before = if g.moving.is_empty() { None } else { self.frames.iter().position(|f| f.state.frame == frame - 1.0 && f.state.quality == quality).filter(|b| *b != now) };
        let cx = Cx { doc: &self.doc, g: &g };
        let mut f = std::mem::replace(&mut self.frames[now], Finished::empty());
        let prev = before.map(|b| &self.frames[b].state);
        scene::build(cx, &f.state, prev, &mut f.scene, &mut f.layout, &f.touched, f.touched_data);
        f.touched.clear();
        f.touched_data = false;
        f.built = self.revision;
        let scene = f.scene.clone().unwrap();
        self.frames[now] = f;
        self.collect_warnings(frame, quality);
        scene
    }

    /// What was wrong with the scene of the last [`Evaluator::eval`]: cycles, missing properties,
    /// drivers and modifiers that failed, simulations that went wrong.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The simulations of a document that were asked for so far, and which frames of them are ready. Computes nothing.
    pub fn simulated(&mut self, doc: &Doc) -> Vec<Simulated> {
        self.sync(doc);
        self.sims()
    }
    fn sims(&mut self) -> Vec<Simulated> {
        let Some(g) = self.graph.clone() else { return vec![] };
        let cx = Cx { doc: &self.doc, g: &g };
        let ids: Vec<SimId> = self.work.sims.keys().cloned().collect();
        let mut out = vec![];
        for id in ids {
            let Some(key) = self.work.sim_key(cx, &id) else { continue };
            let s = &self.work.sims[&id];
            let (computed, warnings) = match &s.cache {
                Cache::Rigid(c) => (c.computed(), c.warnings()),
                Cache::Cloth(c) => (c.computed(), c.warnings()),
                Cache::Particles(c) => (c.computed(), c.warnings()),
                Cache::Spring(c) => (c.computed(), c.warnings()),
            };
            // what was computed before the last change does not count any more
            let fresh = s.key == key;
            let first = self.doc.scene.frame_start as f32;
            let (kind, object, index, quality) = id;
            out.push(Simulated { kind, object, index, quality, frames: computed.filter(|_| fresh).map(|c| (first, c)), warnings: if fresh { warnings.to_vec() } else { vec![] } });
        }
        out.sort_by(|a, b| (a.kind as u8, &a.object, a.index, a.quality as u8).cmp(&(b.kind as u8, &b.object, b.index, b.quality as u8)));
        out
    }

    /// Objects at many frames without evaluating the rest of the scene: motion paths, baking,
    /// export. One list per object, one entry per frame.
    pub fn range(&mut self, doc: &Doc, objects: &[&str], frames: &[f32]) -> Result<Vec<Vec<Sample>>> {
        self.sync(doc);
        let g = self.graph.clone().unwrap();
        let ids: Vec<u32> = objects.iter().map(|n| self.doc.object(n).map(|_| self.doc.objects.get_index_of(*n).unwrap() as u32)).collect::<Result<_>>()?;
        let roots: Vec<Id> = ids.iter().flat_map(|i| [g.id(Node::Obj(*i)), g.id(Node::Xf(*i)), g.id(Node::Pose(*i))]).collect();
        let cone = g.cone_of(&roots, true);
        let cx = Cx { doc: &self.doc, g: &g };
        let take = |st: &State| -> Vec<Sample> { ids.iter().map(|i| { let i = *i as usize; Sample { frame: st.frame, matrix_world: st.xf[i], object: st.objs[i].clone(), bones: st.pose[i].clone().unwrap_or_default() } }).collect() };
        let mut rows: Vec<Vec<Sample>> = vec![];
        if cone.nodes.iter().any(|n| g.physics[*n as usize]) {
            let mut st = State::new(&self.doc, Quality::Viewport, false);
            for f in frames {
                self.work.advance(cx, &mut st, *f, Some(&cone), None);
                rows.push(take(&st));
            }
        } else {
            // each thread walks through its own piece of time
            let piece = frames.len().div_ceil(rayon::current_num_threads()).max(4);
            rows = frames
                .par_chunks(piece)
                .flat_map_iter(|frames| {
                    let mut st = State::new(cx.doc, Quality::Viewport, false);
                    let mut w = Workshop::default();
                    frames.iter().map(|f| { w.advance(cx, &mut st, *f, Some(&cone), None); take(&st) }).collect::<Vec<_>>()
                })
                .collect();
        }
        let mut out: Vec<Vec<Sample>> = vec![Vec::with_capacity(frames.len()); ids.len()];
        for r in rows {
            out.iter_mut().zip(r).for_each(|(o, s)| o.push(s));
        }
        Ok(out)
    }

    fn collect_warnings(&mut self, frame: f32, q: Quality) {
        self.warnings.clear();
        let Some(g) = self.graph.clone() else { return };
        self.warnings.extend(g.warnings.iter().cloned());
        if let Some(f) = self.frames.iter().find(|f| f.state.frame == frame && f.state.quality == q) {
            for (id, w) in &f.state.warnings {
                self.warnings.extend(w.iter().map(|w| format!("{}: {w}", g.label(*id, &self.doc))));
            }
            for (i, geom) in f.state.geom.iter().enumerate() {
                self.warnings.extend(geom.iter().flat_map(|g| &g.warnings).map(|w| format!("\"{}\": {w}", g.names[i])));
            }
        }
        for s in self.sims().into_iter().filter(|s| s.quality == q || s.kind != SimKind::Cloth) {
            self.warnings.extend(s.warnings.into_iter().map(|w| if s.object.is_empty() { format!("rigid bodies: {w}") } else { format!("\"{}\": {w}", s.object) }));
        }
    }

    /// Bring our copy of the document up to date and note which nodes are affected.
    fn sync(&mut self, doc: &Doc) {
        let first = self.graph.is_none();
        for (i, (n, old)) in self.doc.meshes.iter().enumerate() {
            // nearly always the same one at the same place
            if doc.meshes.get_index(i).is_some_and(|(_, m)| Arc::ptr_eq(old, m)) {
                continue;
            }
            if let Some(m) = doc.meshes.get(n).filter(|m| !Arc::ptr_eq(old, m) && !old.same_shape(m)) {
                self.work.memo.edited(old, m);
            }
        }
        if first || !same_structure(&self.doc, doc) {
            let mut new = doc.clone();
            // selecting vertices makes a new mesh with the same shape: not a change for us
            for (n, m) in &mut new.meshes {
                if let Some(old) = self.doc.meshes.get(n).filter(|o| !Arc::ptr_eq(o, m) && o.same_shape(m)) {
                    *m = old.clone();
                }
            }
            let g = Arc::new(Graph::build(&new));
            self.work.new_graph(&self.doc, self.graph.as_deref(), &new, &g);
            self.doc = new;
            self.graph = Some(g);
            self.frames.clear();
            self.dropped.clear();
            self.room = 4;
            self.revision += 1;
            return;
        }
        let g = self.graph.clone().unwrap();
        let mut changed: Vec<Id> = vec![];
        fn update<T>(have: &mut IndexMap<String, Arc<T>>, new: &IndexMap<String, Arc<T>>, same: impl Fn(&T, &T) -> bool, mut f: impl FnMut(u32)) {
            for (i, (a, b)) in have.values_mut().zip(new.values()).enumerate() {
                if !Arc::ptr_eq(a, b) && !same(a, b) {
                    *a = b.clone();
                    f(i as u32);
                }
            }
        }
        macro_rules! update { ($($map:ident $node:ident $same:expr;)*) => { $(update(&mut self.doc.$map, &doc.$map, $same, |i| changed.push(g.id(Node::$node(i))));)* } }
        update! {
            objects Obj |_, _| false;
            meshes Mesh |a, b| a.same_shape(b);
            images Image |_, _| false;
            actions Action |_, _| false;
            curves Curve |_, _| false;
            texts Text |_, _| false;
            lights Light |_, _| false;
            cameras Camera |_, _| false;
            materials Material |_, _| false;
            worlds World |_, _| false;
        }
        let mut scene_differs = false;
        if !Arc::ptr_eq(&self.doc.scene, &doc.scene) {
            // time settings reach into simulations and "on twos"
            let (a, b) = (&self.doc.scene, &doc.scene);
            let time = |s: &Scene| (s.fps, s.gravity, s.frame_start);
            if time(a) != time(b) {
                changed.extend(&g.timed);
                self.work.keys.clear();
            }
            // simulations that read a scene property must not start over because time goes on
            let still = |s: &Scene| Scene { frame_current: 0.0, cursor_location: Vec3::ZERO, cursor_rotation: Vec3::ZERO, ..s.clone() };
            scene_differs = !g.users.of(g.id(Node::Scene)).is_empty() && still(a) != still(b);
            self.doc.scene = doc.scene.clone();
            changed.push(g.id(Node::Scene));
        }
        let mut other = false;
        if self.doc.node_groups.len() != doc.node_groups.len() || self.doc.node_groups.iter().zip(&doc.node_groups).any(|(a, b)| a.0 != b.0 || !Arc::ptr_eq(a.1, b.1)) {
            self.doc.node_groups = doc.node_groups.clone();
            other = true;
        }
        if self.doc.path != doc.path {
            self.doc.path = doc.path.clone();
            other = true;
        }
        if changed.is_empty() && !other {
            return;
        }
        self.revision += 1;
        changed.extend(g.onlookers(&changed));
        self.work.changed(&g, &changed, scene_differs);
        for f in &mut self.frames {
            f.state.pending.extend(&changed);
            f.touched_data = true;
        }
    }

    /// Make sure a frame is evaluated; gives its place in `frames`.
    fn frame(&mut self, g: &Arc<Graph>, frame: f32, quality: Quality) -> usize {
        let same = |f: &Finished| f.state.frame == frame && f.state.quality == quality;
        let mut at = self.frames.iter().position(same);
        if at.is_none() {
            let key = (frame.to_bits(), quality);
            if let Some(i) = self.dropped.iter().position(|d| *d == key) {
                self.dropped.remove(i);
                self.room = (self.room + 4).min(24);
            }
            // reuse the frame that was not needed for the longest time, but not the one just made for motion blur
            let clock = self.clock;
            let oldest = self.frames.iter().enumerate().filter(|(_, f)| f.state.quality == quality && f.used != clock).min_by_key(|(_, f)| f.used).map(|(i, _)| i);
            let heavy = self.frames.iter().map(|f| f.layout.moving_bytes).max().unwrap_or(0);
            let room = self.room.min(600_000_000usize.checked_div(heavy).unwrap_or(usize::MAX).max(3));
            let i = match oldest {
                Some(i) if self.frames.len() >= room => {
                    self.dropped.push_back((self.frames[i].state.frame.to_bits(), quality));
                    if self.dropped.len() > 48 {
                        self.dropped.pop_front();
                    }
                    i
                }
                _ => {
                    if self.frames.len() >= room {
                        let i = self.frames.iter().enumerate().min_by_key(|(_, f)| f.used).unwrap().0;
                        self.frames.swap_remove(i);
                    }
                    // start from the latest one: most of it stays the same
                    let latest = self.frames.iter().filter(|f| f.state.quality == quality).max_by_key(|f| f.used);
                    let new = match latest {
                        Some(f) => Finished { state: f.state.clone(), scene: f.scene.clone(), layout: f.layout.clone(), used: 0, built: f.built, touched: f.touched.clone(), touched_data: f.touched_data },
                        None => Finished { state: State::new(&self.doc, quality, false), ..Finished::empty() },
                    };
                    self.frames.push(new);
                    self.frames.len() - 1
                }
            };
            at = Some(i);
        }
        let at = at.unwrap();
        let mut f = std::mem::replace(&mut self.frames[at], Finished::empty());
        f.used = self.clock;
        let cx = Cx { doc: &self.doc, g };
        let changed = self.work.advance(cx, &mut f.state, frame, None, None);
        for id in changed {
            match g.node(id) {
                Node::Obj(i) | Node::Xf(i) | Node::Geom(i) | Node::Copies(i) | Node::Pose(i) => f.touched.push(i),
                Node::Light(_) | Node::Camera(_) | Node::Material(_) | Node::World(_) | Node::Scene => f.touched_data = true,
                _ => {}
            }
        }
        self.frames[at] = f;
        at
    }
}
impl Finished {
    fn empty() -> Finished {
        Finished { state: State::new(&Doc::default(), Quality::Viewport, false), scene: None, layout: Default::default(), used: 0, built: 0, touched: vec![], touched_data: false }
    }
}

impl Workshop {
    fn changed(&mut self, g: &Graph, ids: &[Id], scene_differs: bool) {
        self.keys.clear();
        for id in ids {
            if *id != g.id(Node::Scene) || scene_differs {
                self.next_version += 1;
                self.versions[*id as usize] = self.next_version;
            }
        }
        for s in self.sims.values_mut().filter_map(|s| s.side.as_mut()) {
            s.pending.extend(ids);
        }
    }
    /// Another graph: node numbers changed. Datablocks that are the same keep their version, so
    /// simulations that have nothing to do with the change go on.
    fn new_graph(&mut self, old: &Doc, old_graph: Option<&Graph>, new: &Doc, g: &Graph) {
        let old_versions = std::mem::take(&mut self.versions);
        self.versions = vec![0; g.count];
        self.keys.clear();
        for s in self.sims.values_mut() {
            s.side = None;
        }
        let mut set = |id: Id, before: Option<Id>| {
            self.versions[id as usize] = match before {
                Some(b) => old_versions[b as usize],
                None => {
                    self.next_version += 1;
                    self.next_version
                }
            };
        };
        macro_rules! keep { ($($map:ident $node:ident,)*) => { $(for (i, (n, a)) in new.$map.iter().enumerate() {
            let before = old_graph.and_then(|og| old.$map.get_full(n).filter(|(.., b)| Arc::ptr_eq(a, b)).map(|(j, ..)| og.id(Node::$node(j as u32))));
            set(g.id(Node::$node(i as u32)), before);
        })* } }
        keep!(objects Obj, meshes Mesh, images Image, actions Action, curves Curve, texts Text, lights Light, cameras Camera, materials Material, worlds World,);
        set(0, old_graph.filter(|_| old.scene.animation == new.scene.animation).map(|_| 0));
        // simulations of objects that are gone
        self.sims.retain(|(kind, o, ..), _| *kind == SimKind::RigidBodies || new.objects.contains_key(&**o));
    }

    /// Bring a state to a frame. Only nodes of `cone` count, if given; `skip` is left alone.
    /// Returns what changed.
    fn advance(&mut self, cx: Cx, st: &mut State, frame: f32, cone: Option<&Cone>, skip: Option<Id>) -> Vec<Id> {
        let g = cx.g;
        let wanted = |id: Id| cone.is_none_or(|c| c.member[id as usize]) && Some(id) != skip;
        let mut marked = vec![false; g.count];
        let mut buckets: Vec<Vec<Id>> = vec![vec![]; g.levels];
        let mut mark = |id: Id, buckets: &mut Vec<Vec<Id>>| {
            if wanted(id) && !std::mem::replace(&mut marked[id as usize], true) {
                buckets[g.level[id as usize] as usize].push(id);
            }
        };
        if !st.ready {
            match cone {
                Some(c) => c.nodes.iter().for_each(|i| mark(*i, &mut buckets)),
                None => (0..g.count as Id).for_each(|i| mark(i, &mut buckets)),
            }
        } else {
            for id in std::mem::take(&mut st.pending) {
                mark(id, &mut buckets);
            }
            if st.frame != frame {
                g.timed.iter().for_each(|i| mark(*i, &mut buckets));
                mark(g.id(Node::Scene), &mut buckets);
            }
            if g.has_bodies && buckets.iter().any(|b| !b.is_empty()) {
                // the simulation finds out by itself whether it is affected
                mark(g.id(Node::Rigid), &mut buckets);
            }
        }
        st.pending.clear();
        st.frame = frame;
        st.ready = true;
        let mut changed = vec![];
        for level in 0..buckets.len() {
            let mut ids = std::mem::take(&mut buckets[level]);
            if ids.is_empty() {
                continue;
            }
            ids.sort_unstable();
            let mut done: Vec<Id> = vec![];
            let is_geom = |id: &Id| matches!(g.node(*id), Node::Geom(_));
            let (sims, rest): (Vec<Id>, Vec<Id>) = ids.into_iter().partition(|i| g.physics[*i as usize]);
            let (geoms, plain): (Vec<Id>, Vec<Id>) = rest.into_iter().partition(is_geom);
            // cheap ones first
            let view: &State = st;
            let results: Vec<(Id, (Out, Vec<String>))> = if plain.len() < 32 { plain.iter().map(|i| (*i, compute(cx, view, *i))).collect() } else { plain.par_iter().with_min_len(16).map(|i| (*i, compute(cx, view, *i))).collect() };
            for (id, (out, bad)) in results {
                if !bad.is_empty() || !st.warnings.is_empty() {
                    if bad.is_empty() { st.warnings.remove(&id); } else { st.warnings.insert(id, bad); }
                }
                if st.put(g, id, out) {
                    done.push(id);
                }
            }
            done.extend(self.geometry(cx, st, &geoms));
            for id in sims {
                if self.simulate(cx, st, id) {
                    done.push(id);
                }
            }
            for id in &done {
                g.users.of(*id).iter().for_each(|u| mark(*u, &mut buckets));
            }
            changed.extend(done);
        }
        changed
    }

    /// Geometry of many objects: known results first, equal work only once, the rest in parallel.
    fn geometry(&mut self, cx: Cx, st: &mut State, ids: &[Id]) -> Vec<Id> {
        let g = cx.g;
        let view: &State = st;
        let plan = |id: &Id| {
            let Node::Geom(i) = g.node(*id) else { unreachable!() };
            // hidden in the final render and nobody needs it: save the work
            let o = &view.objs[i as usize];
            let idle = view.quality == Quality::Render && !g.wanted[i as usize] && (copies::hidden(o, view.quality) || !g.shown[1][i as usize]);
            let r = if idle { None } else { recipe(Look { cx, st: view, user: *id }, i) };
            // most of the time nothing changed
            let old = r.as_ref().and_then(|r| view.geom[i as usize].as_ref().filter(|g| g.recipe == *r).cloned());
            (*id, i, r, old)
        };
        let plans: Vec<_> = if ids.len() < 64 { ids.iter().map(plan).collect() } else { ids.par_iter().with_min_len(32).map(plan).collect() };
        let mut results: Vec<(Id, u32, Option<Arc<Geom>>)> = Vec::with_capacity(plans.len());
        // recipe -> everybody who wants it
        let mut todo: Vec<(Recipe, Vec<(Id, u32)>)> = vec![];
        let mut by_source: HashMap<usize, Vec<usize>> = HashMap::new();
        for (id, i, r, old) in plans {
            let Some(r) = r else {
                results.push((id, i, None));
                continue;
            };
            if let Some(g) = old.or_else(|| self.memo.find(&r)) {
                results.push((id, i, Some(g)));
                continue;
            }
            let same = by_source.entry(r.source.id()).or_default();
            // linked copies come in crowds: look at the few newest only
            match same.iter().rev().take(4).find(|k| todo[**k].0 == r) {
                Some(k) => todo[*k].1.push((id, i)),
                None => {
                    self.memo.of(&r.source);
                    same.push(todo.len());
                    todo.push((r, vec![(id, i)]));
                }
            }
        }
        let memo = &self.memo;
        type Cooked = (Vec<(Id, u32)>, (Arc<Geom>, Option<Stem>));
        let work = |(r, who): (Recipe, Vec<(Id, u32)>)| -> Cooked {
            let kept = memo.get(&r.source);
            (who, cook(r, kept))
        };
        let cooked: Vec<Cooked> = if todo.len() == 1 { todo.into_iter().map(work).collect() } else { todo.into_par_iter().map(work).collect() };
        for (who, (geom, stem)) in cooked {
            self.memo.add(geom.clone(), stem);
            results.extend(who.into_iter().map(|(id, i)| (id, i, Some(geom.clone()))));
        }
        results.sort_unstable_by_key(|r| r.0);
        results.into_iter().filter_map(|(id, i, g)| st.put_geom(i, g).then_some(id)).collect()
    }

    /// Everything node `root` depends on, as one number.
    fn key(&mut self, cx: Cx, root: Id, bodies: bool) -> u64 {
        if let Some(k) = self.keys.get(&(root, bodies)) {
            return *k;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let cone = if root == cx.g.id(Node::Rigid) { Arc::new(cx.g.cone_of(&scene::body_roots(cx.g), false)) } else { cx.g.cone(root, bodies) };
        for n in &cone.nodes {
            let v = self.versions[*n as usize];
            if v != 0 {
                v.hash(&mut h);
            }
        }
        // which skeleton, which collections: the graph holds those, not versions
        for n in &cone.nodes {
            if let Node::Pose(i) = cx.g.node(*n) {
                if let Some(r) = &cx.g.rigs[i as usize] {
                    (Arc::as_ptr(&r.armature) as usize).hash(&mut h);
                }
            }
        }
        let s = &cx.doc.scene;
        [s.fps, s.gravity.x, s.gravity.y, s.gravity.z, s.frame_start as f32].map(|x| x.to_bits()).hash(&mut h);
        let k = h.finish();
        self.keys.insert((root, bodies), k);
        k
    }

    /// Run the simulation behind a node. Returns whether its result changed.
    fn simulate(&mut self, cx: Cx, st: &mut State, id: Id) -> bool {
        match cx.g.node(id) {
            Node::Rigid => self.rigid(cx, st),
            Node::Pose(i) => self.springs(cx, st, id, i),
            Node::Geom(i) => self.cloth(cx, st, id, i),
            Node::Copies(i) => self.particles(cx, st, id, i),
            _ => false,
        }
    }
    /// Take a simulation out of the store while it runs, so that others can run inside it.
    fn borrow(&mut self, id: &SimId, key: u64, new: impl Fn() -> Cache) -> Sim {
        let mut s = self.sims.remove(id).unwrap_or_else(|| Sim { cache: new(), key, side: None });
        s.key = key;
        s
    }
    /// Identifies everything a simulation depends on; `None` when the document has no such simulation.
    fn sim_key(&mut self, cx: Cx, id: &SimId) -> Option<u64> {
        let (kind, object, n, _) = id;
        if *kind == SimKind::RigidBodies {
            return cx.g.has_bodies.then(|| self.key(cx, cx.g.id(Node::Rigid), false));
        }
        let (i, _, o) = cx.doc.objects.get_full(&**object)?;
        let (exists, node) = match kind {
            SimKind::Cloth => (o.modifiers.iter().filter(|m| matches!(m.kind, ModifierKind::Cloth(_))).count() > *n, Node::Geom(i as u32)),
            SimKind::Particles => (o.particle_systems.get(*n).is_some_and(|p| p.count > 0), Node::Copies(i as u32)),
            _ => (cx.g.rigs[i].as_ref().is_some_and(|r| r.has_springs), Node::Pose(i as u32)),
        };
        exists.then(|| self.key(cx, cx.g.id(node), true) ^ *n as u64)
    }

    fn rigid(&mut self, cx: Cx, st: &mut State) -> bool {
        if st.no_bodies {
            return false;
        }
        let cone = cx.g.cone_of(&scene::body_roots(cx.g), false);
        let sim_id: SimId = (SimKind::RigidBodies, "".into(), 0, Quality::Viewport);
        let Some(key) = self.sim_key(cx, &sim_id) else { return false };
        let mut sim = self.borrow(&sim_id, key, || Cache::Rigid(RigidCache::default()));
        let mut side = sim.side.take().unwrap_or_else(|| State::new(cx.doc, Quality::Viewport, true));
        let hold = RefCell::new((&mut *self, &mut side));
        let mut bodies = |f: f32| {
            let mut h = hold.borrow_mut();
            let (w, side) = &mut *h;
            w.advance(cx, side, f, Some(&cone), None);
            let fall_back = || Arc::new(RenderMesh::default());
            cx.g.bodies
                .iter()
                .filter_map(|i| {
                    let i = *i as usize;
                    let b = side.objs[i].rigid_body.as_ref()?;
                    let mesh = side.geom[i].as_ref().map_or_else(fall_back, |g| g.render.clone());
                    Some(BodyInput { object: cx.g.names[i].clone(), settings: b.clone(), mesh, transform: side.xf[i] })
                })
                .collect()
        };
        let mut fields = |f: f32| {
            let mut h = hold.borrow_mut();
            let (w, side) = &mut *h;
            w.advance(cx, side, f, Some(&cone), None);
            force_fields(cx, side, None)
        };
        let Cache::Rigid(cache) = &mut sim.cache else { unreachable!() };
        let out = cache.transforms(key, time(cx), st.frame, &mut bodies, &mut fields);
        sim.side = Some(side);
        self.sims.insert(sim_id, sim);
        let changed = !Arc::ptr_eq(&out, &st.bodies) && *out != *st.bodies;
        st.bodies = out;
        changed
    }

    fn springs(&mut self, cx: Cx, st: &mut State, id: Id, i: u32) -> bool {
        let rig = cx.g.rigs[i as usize].clone().unwrap();
        let raw = pose(Look { cx, st, user: id }, i);
        let sim_id: SimId = (SimKind::Springs, cx.g.names[i as usize].clone(), 0, Quality::Viewport);
        let Some(key) = self.sim_key(cx, &sim_id) else { return false };
        let mut sim = self.borrow(&sim_id, key, || Cache::Spring(SpringCache::default()));
        let Cache::Spring(cache) = &mut sim.cache else { unreachable!() };
        let side = &mut sim.side;
        let now: &State = st;
        let mut input = |f: f32| {
            if f == now.frame {
                return SpringInput { pose: raw.clone(), object_to_world: now.xf[i as usize], fields: force_fields(cx, now, None) };
            }
            let side = self.around(cx, side, id, f, Quality::Viewport);
            SpringInput { pose: pose(Look { cx, st: side, user: id }, i), object_to_world: side.xf[i as usize], fields: force_fields(cx, side, None) }
        };
        let moved = cache.bones(key, time(cx), &rig.armature, now.frame, &mut input);
        let mut p = raw.to_vec();
        let mut set = vec![false; p.len()];
        for (b, m) in moved.iter().filter(|(b, _)| *b < rig.bones.len()) {
            (p[*b], set[*b]) = (*m, true);
        }
        // what hangs below follows
        if !moved.is_empty() {
            for b in rig.units.iter().flat_map(|u| &u.bones).map(|b| *b as usize) {
                if let Some(parent) = rig.bones[b].parent.map(|p| p as usize).filter(|_| !set[b] && rig.sprung[b]) {
                    p[b] = p[parent] * raw[parent].inverse() * raw[b];
                }
            }
        }
        self.sims.insert(sim_id, sim);
        st.put(cx.g, id, Out::Pose(p.into()))
    }

    fn cloth(&mut self, cx: Cx, st: &mut State, id: Id, i: u32) -> bool {
        let Some(r) = recipe(Look { cx, st, user: id }, i) else { return st.put_geom(i, None) };
        self.memo.of(&r.source);
        let mut w = start(&r, self.memo.get(&r.source));
        let mut from = 0;
        let all: Vec<usize> = r.modifiers.iter().enumerate().filter(|(_, m)| matches!(m.kind, ModifierKind::Cloth(_))).map(|(k, _)| k).collect();
        for (n, k) in all.iter().enumerate() {
            let ModifierKind::Cloth(settings) = &r.modifiers[*k].kind else { unreachable!() };
            run(&mut w, &r, from..*k, self.memo.get(&r.source));
            from = k + 1;
            let sim_id: SimId = (SimKind::Cloth, cx.g.names[i as usize].clone(), n, st.quality);
            let Some(key) = self.sim_key(cx, &sim_id) else { continue };
            let mut sim = self.borrow(&sim_id, key, || Cache::Cloth(ClothCache::default()));
            let Cache::Cloth(cache) = &mut sim.cache else { unreachable!() };
            let side = &mut sim.side;
            let now: &State = st;
            let mut input = |f: f32| {
                let (at, mesh);
                if f == now.frame && n == 0 {
                    (at, mesh) = (now, w.mesh.clone());
                } else {
                    at = self.around(cx, side, id, f, now.quality);
                    let r = recipe(Look { cx, st: at, user: id }, i);
                    mesh = r.map_or_else(Default::default, |r| {
                        let mut w = start(&r, self.memo.get(&r.source));
                        // an earlier cloth in the same stack counts as not simulated here
                        run(&mut w, &r, 0..*k, self.memo.get(&r.source));
                        w.mesh
                    });
                }
                ClothInput { mesh, transform: at.xf[i as usize], colliders: colliders(cx, at, Some(i)), fields: force_fields(cx, at, Some(i)) }
            };
            let p = cache.positions(key, time(cx), settings, now.frame, &mut input);
            self.sims.insert(sim_id, sim);
            if p.len() == w.mesh.vert_count() && p.iter().all(|p| p.is_finite()) {
                w.moved(p.to_vec());
            }
        }
        let n = r.modifiers.len();
        run(&mut w, &r, from..n, self.memo.get(&r.source));
        let source = r.source.clone();
        let g = finish(w, r, self.memo.get(&source));
        // the recipe does not say how the cloth fell, so it cannot be used to find this again
        self.memo.remember_tables(&g);
        st.put_geom(i, Some(g))
    }

    fn particles(&mut self, cx: Cx, st: &mut State, id: Id, i: u32) -> bool {
        let systems = st.objs[i as usize].particle_systems.clone();
        let mut lists = vec![];
        for (n, p) in systems.iter().enumerate().filter(|(_, p)| p.count > 0) {
            let sim_id: SimId = (SimKind::Particles, cx.g.names[i as usize].clone(), n, Quality::Viewport);
            let Some(key) = self.sim_key(cx, &sim_id) else { continue };
            let mut sim = self.borrow(&sim_id, key, || Cache::Particles(ParticleCache::default()));
            let Cache::Particles(cache) = &mut sim.cache else { unreachable!() };
            let side = &mut sim.side;
            let now: &State = st;
            let mut input = |f: f32| {
                // particles look the same in the viewport and in the render, so they start from the same mesh
                let at = if f == now.frame && now.quality == Quality::Viewport { now } else { self.around(cx, side, id, f, Quality::Viewport) };
                let around = if p.collide { colliders(cx, at, Some(i)) } else { vec![] };
                EmitterInput { mesh: at.geom[i as usize].as_ref().map(|g| g.mesh.clone()).unwrap_or_default(), transform: at.xf[i as usize], colliders: around, fields: force_fields(cx, at, Some(i)) }
            };
            lists.push((n, cache.particles(key, time(cx), p, now.frame, &mut input)));
            self.sims.insert(sim_id, sim);
        }
        let mut bad = vec![];
        let c = copies::copies(Look { cx, st, user: id }, i, &lists, &mut bad);
        if bad.is_empty() { st.warnings.remove(&id); } else { st.warnings.insert(id, bad); }
        st.put(cx.g, id, Out::Copies(c))
    }

    /// The scene around node `root` (without computing it) at another frame.
    fn around<'s>(&mut self, cx: Cx, side: &'s mut Option<State>, root: Id, frame: f32, q: Quality) -> &'s State {
        let st = side.get_or_insert_with(|| State::new(cx.doc, q, false));
        let cone = cx.g.cone(root, true);
        self.advance(cx, st, frame, Some(&cone), Some(root));
        st
    }
}

fn time(cx: Cx) -> SimTime {
    let s = &cx.doc.scene;
    SimTime { frame_start: s.frame_start as f32, fps: s.fps, gravity: s.gravity }
}
/// Things to bounce off, except object `own`.
fn colliders(cx: Cx, st: &State, own: Option<u32>) -> Vec<ColliderInput> {
    let one = |i: &u32| {
        let o = &st.objs[*i as usize];
        let g = st.geom[*i as usize].as_ref()?;
        let from_modifier = o.modifiers.iter().filter(|m| m.show_viewport).find_map(|m| if let ModifierKind::Collision { thickness, friction } = m.kind { Some((thickness, friction)) } else { None });
        let (thickness, friction) = from_modifier.or_else(|| o.rigid_body.as_ref().filter(|b| b.kind == RigidBodyKind::Passive && b.enabled).map(|b| (0.02, b.friction)))?;
        Some(ColliderInput { mesh: g.render.clone(), transform: st.xf[*i as usize], thickness, friction })
    };
    cx.g.colliders.iter().filter(|i| Some(**i) != own).filter_map(one).collect()
}
fn force_fields(cx: Cx, st: &State, own: Option<u32>) -> Vec<FieldInput> {
    cx.g.fields.iter().filter(|i| Some(**i) != own).filter_map(|i| Some(FieldInput { field: st.objs[*i as usize].force_field.clone()?, transform: st.xf[*i as usize] })).collect()
}
