//! Who depends on whom. Every object has a few nodes (its own animated settings, its world matrix, its
//! bones, its geometry, the copies it makes); datablocks have one. The graph is rebuilt only when
//! somebody starts to refer to something else; values changing does not touch it.

use crate::{animate, expr::Expr, rig::Rig};
use genga_core::*;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

pub(crate) type Id = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Node {
    Scene,
    /// all rigid bodies together
    Rigid,
    // datablocks that only cause re-evaluation
    Action(u32),
    Mesh(u32),
    Image(u32),
    // datablocks with animation
    Curve(u32),
    Text(u32),
    Light(u32),
    Camera(u32),
    Material(u32),
    World(u32),
    // parts of objects
    /// properties with animation and drivers applied
    Obj(u32),
    /// world matrix
    Xf(u32),
    /// final bones
    Pose(u32),
    Geom(u32),
    /// what an object draws besides itself: collection instance, scattered copies, particles
    Copies(u32),
    /// one bone or IK chain of an armature whose bones cannot be evaluated in one go: (object, unit)
    Unit(u32, u32),
}

impl Node {
    /// The kind of datablock a node holds the values of.
    pub fn kind(self) -> Option<Kind> {
        Some(match self {
            Node::Scene => Kind::Scene,
            Node::Obj(_) => Kind::Object,
            Node::Curve(_) => Kind::Curve,
            Node::Text(_) => Kind::Text,
            Node::Light(_) => Kind::Light,
            Node::Camera(_) => Kind::Camera,
            Node::Material(_) => Kind::Material,
            Node::World(_) => Kind::World,
            _ => return None,
        })
    }
}

/// Lists of ids in one array.
#[derive(Default)]
pub(crate) struct Csr {
    start: Vec<u32>,
    items: Vec<Id>,
}
impl Csr {
    fn new(n: usize, pairs: &[(Id, Id)]) -> Csr {
        let mut start = vec![0u32; n + 1];
        for (a, _) in pairs {
            start[*a as usize + 1] += 1;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut at = start.clone();
        let mut items = vec![0; pairs.len()];
        for (a, b) in pairs {
            items[at[*a as usize] as usize] = *b;
            at[*a as usize] += 1;
        }
        Csr { start, items }
    }
    pub fn of(&self, i: Id) -> &[Id] {
        &self.items[self.start[i as usize] as usize..self.start[i as usize + 1] as usize]
    }
}

/// A driver ready to run.
pub(crate) struct Compiled {
    pub driver: Driver,
    pub expr: Expr,
}

/// The nodes something needs, for evaluating it alone at another frame.
pub(crate) struct Cone {
    pub nodes: Vec<Id>,
    pub member: Vec<bool>,
}

pub(crate) struct Graph {
    base: [u32; 14],
    /// (object, unit) of the split armatures' nodes
    units: Vec<(u32, u32)>,
    unit_base: HashMap<u32, u32>,
    pub count: usize,
    pub names: Vec<Arc<str>>,
    pub deps: Csr,
    pub users: Csr,
    pub level: Vec<u32>,
    pub levels: usize,
    /// nodes that must be looked at again when the frame changes
    pub timed: Vec<Id>,
    /// objects that can look different at another frame
    pub moving: Vec<u32>,
    /// (user, dependency) pairs that were cut to break cycles
    cut: HashSet<(Id, Id)>,
    /// drivers that read an object as its keys have it, because its own drivers come later: (user, object's node)
    keyed: HashSet<(Id, Id)>,
    pub drivers: HashMap<Id, Arc<[Compiled]>>,
    pub rigs: Vec<Option<Arc<Rig>>>,
    /// by quality: is some collection of the object visible?
    pub shown: [Vec<bool>; 2],
    /// objects that something else needs the geometry of
    pub wanted: Vec<bool>,
    /// nodes that run a simulation
    pub physics: Vec<bool>,
    pub has_bodies: bool,
    pub bodies: Vec<u32>,
    /// objects with a COLLISION modifier or a rigid body, and force fields
    pub colliders: Vec<u32>,
    pub fields: Vec<u32>,
    /// (armature object, expression, bind index) that move a shape key of an object
    pub shape_binds: HashMap<u32, Vec<Bind>>,
    /// the same for materials
    pub material_binds: HashMap<u32, Vec<Bind>>,
    pub warnings: Vec<String>,
    cones: Mutex<HashMap<(Id, bool), Arc<Cone>>>,
}
pub(crate) struct Bind {
    pub armature: u32,
    pub expression: String,
    pub index: usize,
}

/// What one part of an object reads. Two versions of an object with equal links share a graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Dep<'a> {
    Data(Kind, &'a str),
    Obj(&'a str),
    Xf(&'a str),
    Bone(&'a str, &'a str),
    Pose(&'a str),
    Geom(&'a str),
    Copies(&'a str),
    /// the evaluated curve of a curve object
    CurveOf(&'a str),
    Colliders,
    Fields,
    Rigid,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part<'a> {
    Obj,
    Xf,
    Bone(&'a str),
    Geom,
    Copies,
}
#[derive(PartialEq)]
pub(crate) struct Links<'a> {
    deps: Vec<(Part<'a>, Dep<'a>)>,
    data: &'a ObjectData,
    drivers: &'a [Driver],
    /// (bone, chain length, constraint index) of IK
    ik: Vec<(&'a str, u32, usize)>,
    timed: [bool; 3],
    cloth: bool,
    body: bool,
    active: bool,
    collider: bool,
    field: bool,
    materials: Vec<Option<&'a str>>,
}

fn target_deps<'a>(k: &'a ConstraintKind, out: &mut Vec<Dep<'a>>) {
    for (t, bone) in k.targets() {
        out.push(if bone.is_empty() { Dep::Xf(t) } else { Dep::Bone(t, bone) });
        if !bone.is_empty() {
            out.push(Dep::Xf(t));
        }
    }
    match k {
        ConstraintKind::FollowPath { target: Some(t), .. } => out.push(Dep::CurveOf(t)),
        ConstraintKind::Shrinkwrap { target: Some(t), .. } => out.push(Dep::Geom(t)),
        _ => {}
    }
}
fn anim_deps(a: &AnimData) -> Vec<Dep<'_>> {
    let strips = a.nla_tracks.iter().flat_map(|t| &t.strips).map(|s| &*s.action);
    let mut out: Vec<Dep> = a.action.as_deref().into_iter().chain(strips).map(|n| Dep::Data(Kind::Action, n)).collect();
    for v in a.drivers.iter().filter(|d| !d.mute).flat_map(|d| &d.variables) {
        if v.kind == DriverVarKind::SingleProp {
            match Kind::parse(&v.id_type) {
                Ok(Kind::Object) if v.data_path.starts_with("matrix_world") => out.push(Dep::Xf(&v.id)),
                Ok(Kind::Object) | Err(_) => out.push(Dep::Obj(&v.id)),
                Ok(k) => out.push(Dep::Data(k, &v.id)),
            }
            continue;
        }
        for (o, b) in [(&v.id, &v.bone), (&v.id2, &v.bone2)] {
            if o.is_empty() {
                continue;
            }
            // a local transform is what the channels say, no need to wait for parents and constraints
            if v.kind == DriverVarKind::Transforms && v.space != Space::World {
                out.push(Dep::Obj(o));
                continue;
            }
            out.push(Dep::Xf(o));
            if !b.is_empty() {
                out.push(Dep::Bone(o, b));
            }
        }
    }
    out
}

impl<'a> Links<'a> {
    pub fn of(o: &'a Object) -> Links<'a> {
        let mut deps: Vec<(Part, Dep)> = vec![];
        let mut put = |p: Part<'a>, d: Dep<'a>| deps.push((p, d));
        for d in anim_deps(&o.animation) {
            put(Part::Obj, d);
        }
        if let Some(p) = &o.parent {
            put(Part::Xf, Dep::Xf(p));
            if let Some(b) = &o.parent_bone {
                put(Part::Xf, Dep::Bone(p, b));
            }
        }
        let mut t = vec![];
        for c in &o.constraints {
            target_deps(&c.kind, &mut t);
        }
        t.drain(..).for_each(|d| put(Part::Xf, d));
        let active = o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Active);
        if active {
            put(Part::Xf, Dep::Rigid);
        }
        let mut ik = vec![];
        if let ObjectData::Armature(_) = &o.data {
            for (name, b) in &o.pose.bones {
                for (i, c) in b.constraints.iter().enumerate() {
                    if let ConstraintKind::Ik { chain_count, .. } = &c.kind {
                        ik.push((&**name, *chain_count, i));
                    }
                    target_deps(&c.kind, &mut t);
                    t.drain(..).for_each(|d| put(Part::Bone(name), d));
                }
            }
        }
        match &o.data {
            ObjectData::Mesh(m) => put(Part::Geom, Dep::Data(Kind::Mesh, m)),
            ObjectData::Curve(c) => put(Part::Geom, Dep::Data(Kind::Curve, c)),
            ObjectData::Font(t) => put(Part::Geom, Dep::Data(Kind::Text, t)),
            _ => {}
        }
        let mut timed_geom = false;
        for m in &o.modifiers {
            let refs = m.kind.object_refs();
            timed_geom |= m.kind.is_time_dependent();
            // relative to its targets, so its own place counts as well
            if !refs.is_empty() || matches!(m.kind, ModifierKind::Cloth(_) | ModifierKind::Scatter { .. }) {
                put(Part::Geom, Dep::Xf(""));
            }
            for r in refs {
                put(Part::Geom, Dep::Xf(r));
                match m.kind {
                    ModifierKind::Armature { .. } => put(Part::Geom, Dep::Pose(r)),
                    ModifierKind::Curve { .. } | ModifierKind::Array { .. } => {
                        put(Part::Geom, Dep::CurveOf(r));
                        if let ModifierKind::Array { offset_object, .. } = &m.kind {
                            if offset_object.as_deref() == Some(r) {
                                continue;
                            }
                        }
                    }
                    ModifierKind::Mirror { .. } | ModifierKind::SimpleDeform { .. } => {}
                    _ => put(Part::Geom, Dep::Geom(r)),
                }
            }
            match &m.kind {
                ModifierKind::Displace { texture: Texture { image: Some(i), .. }, .. } => put(Part::Geom, Dep::Data(Kind::Image, i)),
                ModifierKind::Scatter { object, collection, .. } => {
                    put(Part::Copies, Dep::Geom(""));
                    if let Some(o) = object {
                        put(Part::Copies, Dep::Copies(o));
                    }
                    if let Some(c) = collection {
                        put(Part::Copies, Dep::Data(Kind::Collection, c));
                    }
                }
                ModifierKind::Cloth(_) => {
                    put(Part::Geom, Dep::Colliders);
                    put(Part::Geom, Dep::Fields);
                }
                _ => {}
            }
        }
        if let Some(c) = &o.instance_collection {
            put(Part::Copies, Dep::Data(Kind::Collection, c));
        }
        for p in &o.particle_systems {
            put(Part::Copies, Dep::Geom(""));
            put(Part::Copies, Dep::Xf(""));
            put(Part::Copies, Dep::Fields);
            if p.collide {
                put(Part::Copies, Dep::Colliders);
            }
            if let Some(o) = &p.instance_object {
                put(Part::Copies, Dep::Geom(o));
                put(Part::Copies, Dep::Obj(o));
            }
        }
        Links {
            deps,
            data: &o.data,
            drivers: &o.animation.drivers,
            ik,
            timed: [animate::is_timed(&o.animation), timed_geom, !o.particle_systems.is_empty()],
            cloth: o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Cloth(_))),
            body: o.rigid_body.is_some(),
            active,
            collider: o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Passive) || o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Collision { .. })),
            field: o.force_field.is_some(),
            materials: o.materials.iter().map(|m| m.as_deref()).collect(),
        }
    }
}

/// Can `new` be evaluated with the graph made for `old`? Only names and references matter.
pub(crate) fn same_structure(old: &Doc, new: &Doc) -> bool {
    fn keys<T>(a: &IndexMap<String, Arc<T>>, b: &IndexMap<String, Arc<T>>) -> bool {
        a.len() == b.len() && a.keys().zip(b.keys()).all(|(x, y)| x == y)
    }
    fn anim<T>(a: &IndexMap<String, Arc<T>>, b: &IndexMap<String, Arc<T>>, f: fn(&T) -> &AnimData, more: fn(&T, &T) -> bool) -> bool {
        keys(a, b) && a.values().zip(b.values()).all(|(x, y)| Arc::ptr_eq(x, y) || same_anim(f(x), f(y)) && more(x, y))
    }
    fn same_anim(a: &AnimData, b: &AnimData) -> bool {
        animate::is_timed(a) == animate::is_timed(b) && a.drivers == b.drivers && anim_deps(a) == anim_deps(b)
    }
    fn all<T: PartialEq>(a: &IndexMap<String, Arc<T>>, b: &IndexMap<String, Arc<T>>) -> bool {
        keys(a, b) && a.values().zip(b.values()).all(|(x, y)| Arc::ptr_eq(x, y) || x == y)
    }
    keys(&old.objects, &new.objects)
        && keys(&old.meshes, &new.meshes)
        && keys(&old.images, &new.images)
        && keys(&old.actions, &new.actions)
        && all(&old.collections, &new.collections)
        && all(&old.armatures, &new.armatures)
        && anim(&old.curves, &new.curves, |c| &c.animation, |a, b| a.bevel_object == b.bevel_object && a.taper_object == b.taper_object)
        && anim(&old.texts, &new.texts, |c| &c.animation, |_, _| true)
        && anim(&old.lights, &new.lights, |c| &c.animation, |_, _| true)
        && anim(&old.cameras, &new.cameras, |c| &c.animation, |_, _| true)
        && anim(&old.materials, &new.materials, |c| &c.animation, |_, _| true)
        && anim(&old.worlds, &new.worlds, |c| &c.animation, |_, _| true)
        && (Arc::ptr_eq(&old.scene, &new.scene) || same_anim(&old.scene.animation, &new.scene.animation))
        && old.objects.values().zip(new.objects.values()).all(|(a, b)| Arc::ptr_eq(a, b) || Links::of(a) == Links::of(b))
}

impl Graph {
    pub fn id(&self, n: Node) -> Id {
        match n {
            Node::Scene => 0,
            Node::Rigid => 1,
            Node::Action(i) => self.base[0] + i,
            Node::Mesh(i) => self.base[1] + i,
            Node::Image(i) => self.base[2] + i,
            Node::Curve(i) => self.base[3] + i,
            Node::Text(i) => self.base[4] + i,
            Node::Light(i) => self.base[5] + i,
            Node::Camera(i) => self.base[6] + i,
            Node::Material(i) => self.base[7] + i,
            Node::World(i) => self.base[8] + i,
            Node::Obj(i) => self.base[9] + i,
            Node::Xf(i) => self.base[10] + i,
            Node::Pose(i) => self.base[11] + i,
            Node::Geom(i) => self.base[12] + i,
            Node::Copies(i) => self.base[13] + i,
            Node::Unit(o, u) => self.unit_base[&o] + u,
        }
    }
    pub fn node(&self, id: Id) -> Node {
        if id < 2 {
            return if id == 0 { Node::Scene } else { Node::Rigid };
        }
        let objects_end = self.base[13] + self.names.len() as u32;
        if id >= objects_end {
            let (o, u) = self.units[(id - objects_end) as usize];
            return Node::Unit(o, u);
        }
        let k = self.base.partition_point(|b| *b <= id) - 1;
        let i = id - self.base[k];
        [Node::Action, Node::Mesh, Node::Image, Node::Curve, Node::Text, Node::Light, Node::Camera, Node::Material, Node::World, Node::Obj, Node::Xf, Node::Pose, Node::Geom, Node::Copies][k](i)
    }
    pub fn is_split(&self, object: u32) -> bool {
        self.unit_base.contains_key(&object)
    }
    /// Was this dependency dropped because it closes a circle?
    pub fn is_cut(&self, user: Id, dep: Id) -> bool {
        !self.cut.is_empty() && self.cut.contains(&(user, dep))
    }

    pub fn build(doc: &Doc) -> Graph {
        let mut warnings = vec![];
        let mut base = [0u32; 14];
        let n_obj = doc.objects.len();
        let sizes = [doc.actions.len(), doc.meshes.len(), doc.images.len(), doc.curves.len(), doc.texts.len(), doc.lights.len(), doc.cameras.len(), doc.materials.len(), doc.worlds.len(), n_obj, n_obj, n_obj, n_obj, n_obj];
        let mut at = 2;
        for (b, s) in base.iter_mut().zip(sizes) {
            *b = at;
            at += s as u32;
        }
        let links: Vec<Links> = doc.objects.values().map(|o| Links::of(o)).collect();
        let rigs: Vec<Option<Arc<Rig>>> = doc
            .objects
            .iter()
            .zip(&links)
            .map(|((name, o), l)| match &o.data {
                ObjectData::Armature(a) => doc.armatures.get(a).map(|a| Arc::new(Rig::new(name, a, o, &l.ik, &mut warnings))),
                _ => None,
            })
            .collect();
        let mut g = Graph {
            base,
            units: vec![],
            unit_base: HashMap::new(),
            count: at as usize,
            names: doc.objects.keys().map(|k| (&**k).into()).collect(),
            deps: Csr::default(),
            users: Csr::default(),
            level: vec![],
            levels: 0,
            timed: vec![],
            moving: vec![],
            cut: HashSet::new(),
            keyed: HashSet::new(),
            drivers: HashMap::new(),
            rigs,
            shown: [shown(doc, |c| c.hide_viewport), shown(doc, |c| c.hide_render)],
            wanted: vec![false; n_obj],
            physics: vec![],
            has_bodies: links.iter().any(|l| l.active),
            bodies: (0..n_obj as u32).filter(|i| links[*i as usize].body).collect(),
            colliders: (0..n_obj as u32).filter(|i| links[*i as usize].collider).collect(),
            fields: (0..n_obj as u32).filter(|i| links[*i as usize].field).collect(),
            shape_binds: HashMap::new(),
            material_binds: HashMap::new(),
            warnings: vec![],
            cones: Mutex::default(),
        };
        g.collect_binds(doc);
        g.compile_drivers(doc, &mut warnings);

        // First with one node per skeleton. Where a skeleton is part of a circle (a hand reaches for
        // something that hangs on the same character), look at its bones one by one.
        let mut edges = g.edges(doc, &links);
        loop {
            let mut loops = circles(g.count, &Csr::new(g.count, &edges));
            if g.read_keys(&loops, &mut edges, doc) {
                loops = circles(g.count, &Csr::new(g.count, &edges));
            }
            let tangled: Vec<u32> = loops.iter().flatten().filter_map(|id| if let Node::Pose(o) = g.node(*id) { Some(o) } else { None }).filter(|o| !g.is_split(*o)).collect();
            if tangled.is_empty() {
                if !loops.is_empty() {
                    g.cut_circles(&mut edges, doc, &mut warnings);
                }
                break;
            }
            for o in tangled {
                g.unit_base.insert(o, g.count as u32);
                let units = g.rigs[o as usize].as_ref().map_or(0, |r| r.units.len()) as u32;
                g.units.extend((0..units).map(|u| (o, u)));
                g.count += units as usize;
            }
            edges = g.edges(doc, &links);
        }
        g.deps = Csr::new(g.count, &edges);
        let back: Vec<(Id, Id)> = edges.iter().map(|(a, b)| (*b, *a)).collect();
        g.users = Csr::new(g.count, &back);

        // levels: everything on one level can run in parallel
        g.level = vec![0; g.count];
        let mut waiting: Vec<u32> = (0..g.count as u32).map(|i| g.deps.of(i).len() as u32).collect();
        let mut todo: Vec<Id> = (0..g.count as u32).filter(|i| waiting[*i as usize] == 0).collect();
        while let Some(i) = todo.pop() {
            for u in g.users.of(i) {
                g.level[*u as usize] = g.level[*u as usize].max(g.level[i as usize] + 1);
                waiting[*u as usize] -= 1;
                if waiting[*u as usize] == 0 {
                    todo.push(*u);
                }
            }
        }
        g.levels = g.level.iter().max().map_or(0, |l| *l as usize + 1);

        let mut timed = HashSet::new();
        for (i, l) in links.iter().enumerate() {
            let i = i as u32;
            for (on, n) in l.timed.iter().zip([Node::Obj(i), Node::Geom(i), Node::Copies(i)]) {
                if *on {
                    timed.insert(g.id(n));
                }
            }
            if g.rigs[i as usize].as_ref().is_some_and(|r| r.has_springs) {
                timed.insert(g.id(Node::Pose(i)));
            }
        }
        for (id, a) in g.animated_data(doc) {
            if animate::is_timed(a) {
                timed.insert(id);
            }
        }
        timed.extend(g.keyed.iter().filter(|(_, o)| timed.contains(o)).map(|(u, _)| *u).collect::<Vec<_>>());
        timed.extend(g.drivers.iter().filter(|(_, d)| d.iter().any(|d| d.expr.names.iter().any(|n| n == "frame"))).map(|(id, _)| *id));
        g.physics = vec![false; g.count];
        if g.has_bodies {
            timed.insert(g.id(Node::Rigid));
            g.physics[1] = true;
        }
        for (i, l) in links.iter().enumerate() {
            let i = i as u32;
            for (on, n) in [(l.cloth, Node::Geom(i)), (l.timed[2], Node::Copies(i)), (g.rigs[i as usize].as_ref().is_some_and(|r| r.has_springs), Node::Pose(i))] {
                let id = g.id(n) as usize;
                g.physics[id] = on;
            }
        }
        g.timed = timed.into_iter().collect();
        g.timed.sort_unstable();
        let mut reached = vec![false; g.count];
        let mut todo = g.timed.clone();
        todo.iter().for_each(|i| reached[*i as usize] = true);
        while let Some(i) = todo.pop() {
            for u in g.users.of(i) {
                if !std::mem::replace(&mut reached[*u as usize], true) {
                    todo.push(*u);
                }
            }
        }
        g.moving = (0..n_obj as u32).filter(|o| [Node::Xf(*o), Node::Geom(*o), Node::Copies(*o)].iter().any(|n| reached[g.id(*n) as usize])).collect();
        for o in 0..n_obj as u32 {
            g.wanted[o as usize] = g.users.of(g.id(Node::Geom(o))).iter().any(|u| *u != g.id(Node::Copies(o)));
        }
        g.warnings = warnings;
        g
    }

    /// Datablocks other than objects that carry animation.
    fn animated_data<'a>(&self, doc: &'a Doc) -> Vec<(Id, &'a AnimData)> {
        let mut v = vec![(self.id(Node::Scene), &doc.scene.animation)];
        v.extend(doc.curves.values().enumerate().map(|(i, x)| (self.id(Node::Curve(i as u32)), &x.animation)));
        v.extend(doc.texts.values().enumerate().map(|(i, x)| (self.id(Node::Text(i as u32)), &x.animation)));
        v.extend(doc.lights.values().enumerate().map(|(i, x)| (self.id(Node::Light(i as u32)), &x.animation)));
        v.extend(doc.cameras.values().enumerate().map(|(i, x)| (self.id(Node::Camera(i as u32)), &x.animation)));
        v.extend(doc.materials.values().enumerate().map(|(i, x)| (self.id(Node::Material(i as u32)), &x.animation)));
        v.extend(doc.worlds.values().enumerate().map(|(i, x)| (self.id(Node::World(i as u32)), &x.animation)));
        v
    }
    fn collect_binds(&mut self, doc: &Doc) {
        for (i, o) in doc.objects.values().enumerate() {
            let ObjectData::Armature(a) = &o.data else { continue };
            let Some(a) = doc.armatures.get(a) else { continue };
            for (name, e) in &a.expressions {
                let bind = |index| Bind { armature: i as u32, expression: name.clone(), index };
                for (k, b) in e.shape_keys.iter().enumerate() {
                    if let Some(t) = doc.objects.get_index_of(&b.object) {
                        self.shape_binds.entry(t as u32).or_default().push(bind(k));
                    }
                }
                for (k, b) in e.materials.iter().enumerate() {
                    if let Some(t) = doc.materials.get_index_of(&b.material) {
                        self.material_binds.entry(t as u32).or_default().push(bind(k));
                    }
                }
            }
        }
    }
    fn compile_drivers(&mut self, doc: &Doc, warnings: &mut Vec<String>) {
        let mut all: Vec<(Id, String, &AnimData)> = doc.objects.iter().enumerate().filter(|(_, (_, o))| !o.animation.drivers.is_empty()).map(|(i, (n, o))| (self.id(Node::Obj(i as u32)), n.clone(), &o.animation)).collect();
        all.extend(self.animated_data(doc).into_iter().filter(|(_, a)| !a.drivers.is_empty()).map(|(id, a)| (id, self.label(id, doc), a)));
        for (id, name, a) in all {
            let mut done: Vec<Compiled> = vec![];
            for d in a.drivers.iter().filter(|d| !d.mute) {
                let vars: Vec<&str> = d.variables.iter().map(|v| &*v.name).collect();
                match Expr::parse(&d.expression, &vars) {
                    Ok(expr) => done.push(Compiled { driver: d.clone(), expr }),
                    Err(e) => warnings.push(format!("driver of {name} `{}`: {e}", d.data_path)),
                }
            }
            // a driver that reads what another one of the same datablock writes runs after it
            let after = |a: &Compiled, b: &Compiled| a.driver.variables.iter().any(|v| reads(v, &name, &b.driver));
            let mut sorted: Vec<Compiled> = vec![];
            while !done.is_empty() {
                let i = (0..done.len()).find(|i| !(0..done.len()).any(|j| j != *i && after(&done[*i], &done[j]))).unwrap_or(0);
                sorted.push(done.remove(i));
            }
            if !sorted.is_empty() {
                self.drivers.insert(id, sorted.into());
            }
        }
    }

    fn edges(&self, doc: &Doc, links: &[Links]) -> Vec<(Id, Id)> {
        let mut out: Vec<(Id, Id)> = Vec::with_capacity(links.len() * 6);
        let object = |n: &str| doc.objects.get_index_of(n).map(|i| i as u32);
        let drawn = |m: u32, push: &mut dyn FnMut(Id)| {
            [Node::Obj(m), Node::Xf(m), Node::Geom(m), Node::Copies(m)].into_iter().for_each(|x| push(self.id(x)));
            if let ObjectData::Light(l) = &doc.objects[m as usize].data {
                doc.lights.get_index_of(l).into_iter().for_each(|l| push(self.id(Node::Light(l as u32))));
            }
        };
        // the nodes behind a dependency of `own`
        let resolve = |d: &Dep, own: u32, push: &mut dyn FnMut(Id)| {
            let get = |n: &str| if n.is_empty() { Some(own) } else { object(n) };
            match d {
                Dep::Data(k, n) => {
                    let i = |i: Option<usize>| i.map(|i| i as u32);
                    let node = match k {
                        Kind::Action => i(doc.actions.get_index_of(*n)).map(Node::Action),
                        Kind::Mesh => i(doc.meshes.get_index_of(*n)).map(Node::Mesh),
                        Kind::Image => i(doc.images.get_index_of(*n)).map(Node::Image),
                        Kind::Curve => i(doc.curves.get_index_of(*n)).map(Node::Curve),
                        Kind::Text => i(doc.texts.get_index_of(*n)).map(Node::Text),
                        Kind::Light => i(doc.lights.get_index_of(*n)).map(Node::Light),
                        Kind::Camera => i(doc.cameras.get_index_of(*n)).map(Node::Camera),
                        Kind::Material => i(doc.materials.get_index_of(*n)).map(Node::Material),
                        Kind::World => i(doc.worlds.get_index_of(*n)).map(Node::World),
                        Kind::Scene => Some(Node::Scene),
                        Kind::Collection => {
                            for m in doc.collection_objects(n).iter().filter_map(|m| object(m)) {
                                drawn(m, push);
                            }
                            None
                        }
                        _ => None,
                    };
                    if let Some(x) = node {
                        push(self.id(x));
                    }
                }
                Dep::Obj(n) => { if let Some(o) = get(n) { push(self.id(Node::Obj(o))) } }
                Dep::Xf(n) => { if let Some(o) = get(n) { push(self.id(Node::Xf(o))) } }
                Dep::Geom(n) => { if let Some(o) = get(n) { push(self.id(Node::Geom(o))) } }
                Dep::Pose(n) => { if let Some(o) = get(n) { push(self.id(Node::Pose(o))) } }
                Dep::Copies(n) => {
                    if let Some(o) = get(n) {
                        drawn(o, push);
                    }
                }
                Dep::Bone(n, b) => {
                    if let Some(o) = get(n) {
                        let b = self.rigs[o as usize].as_deref().and_then(|r| r.bone(b));
                        push(self.id(b.map_or(Node::Pose(o), |b| self.bone_node(o, b))));
                    }
                }
                Dep::CurveOf(n) => {
                    if let Some((o, c)) = get(n).and_then(|o| match &doc.objects[o as usize].data { ObjectData::Curve(c) => Some((o, doc.curves.get_index_of(c)?)), _ => None }) {
                        push(self.id(Node::Obj(o)));
                        push(self.id(Node::Curve(c as u32)));
                    }
                }
                Dep::Colliders => self.colliders.iter().filter(|c| **c != own).for_each(|c| { push(self.id(Node::Geom(*c))); push(self.id(Node::Xf(*c))); }),
                Dep::Fields => self.fields.iter().filter(|c| **c != own).for_each(|c| { push(self.id(Node::Obj(*c))); push(self.id(Node::Xf(*c))); }),
                Dep::Rigid => push(self.id(Node::Rigid)),
            }
        };
        for (i, l) in links.iter().enumerate() {
            let i = i as u32;
            let (obj, xf, pose, geom, copies) = (self.id(Node::Obj(i)), self.id(Node::Xf(i)), self.id(Node::Pose(i)), self.id(Node::Geom(i)), self.id(Node::Copies(i)));
            out.push((xf, obj));
            if l.data.is_geometry() {
                out.push((geom, obj));
            }
            let rig = self.rigs[i as usize].as_deref();
            if let Some(rig) = rig {
                if rig.has_springs || rig.needs_world {
                    out.push((pose, xf));
                }
                if rig.has_springs {
                    self.fields.iter().filter(|c| **c != i).for_each(|c| out.extend([(pose, self.id(Node::Obj(*c))), (pose, self.id(Node::Xf(*c)))]));
                }
                if self.is_split(i) {
                    for (u, unit) in rig.units.iter().enumerate() {
                        let id = self.id(Node::Unit(i, u as u32));
                        out.extend([(pose, id), (id, obj), (id, xf)]);
                        out.extend(unit.deps.iter().map(|d| (id, self.id(Node::Unit(i, *d)))));
                    }
                }
                out.push((pose, obj));
            }
            if l.deps.iter().any(|(p, _)| *p == Part::Copies) {
                out.push((copies, obj));
            }
            for (part, d) in &l.deps {
                let user = match part {
                    Part::Obj => obj,
                    Part::Xf => xf,
                    Part::Geom => geom,
                    Part::Copies => copies,
                    Part::Bone(b) => {
                        // bones of the same armature are ordered inside the rig
                        if matches!(d, Dep::Bone(t, _) if object(t) == Some(i)) {
                            continue;
                        }
                        match rig.and_then(|r| r.bone(b)) {
                            Some(b) if self.is_split(i) => self.id(Node::Unit(i, rig.unwrap().unit_of[b])),
                            Some(_) => pose,
                            None => continue,
                        }
                    }
                };
                // a driver that reads its own object's place or bones gets them as the keys and the parent have them
                if *part == Part::Obj && matches!(d, Dep::Bone(t, _) if object(t) == Some(i)) {
                    continue;
                }
                if *part == Part::Obj && matches!(d, Dep::Xf(t) if object(t) == Some(i)) {
                    let o = &doc.objects[i as usize];
                    if let Some(p) = o.parent.as_deref() {
                        let mut push = |dep| out.push((obj, dep));
                        resolve(&Dep::Xf(p), i, &mut push);
                        o.parent_bone.iter().for_each(|b| resolve(&Dep::Bone(p, b), i, &mut push));
                    }
                    continue;
                }
                // reading your own channels is fine, drivers are ordered among themselves
                resolve(d, i, &mut |dep| if !(dep == user && dep == obj) { out.push((user, dep)) });
            }
            if self.shape_binds.contains_key(&i) {
                out.extend(self.shape_binds[&i].iter().map(|b| (geom, self.id(Node::Obj(b.armature)))));
            }
        }
        for (m, binds) in &self.material_binds {
            out.extend(binds.iter().map(|b| (self.id(Node::Material(*m)), self.id(Node::Obj(b.armature)))));
        }
        for (id, a) in self.animated_data(doc) {
            for d in anim_deps(a) {
                resolve(&d, u32::MAX, &mut |dep| if dep != id { out.push((id, dep)) });
            }
        }
        for (i, c) in doc.curves.values().enumerate() {
            for o in [&c.bevel_object, &c.taper_object].into_iter().flatten() {
                // the geometry of whoever uses this curve
                let users = links.iter().enumerate().filter(|(_, l)| matches!(l.data, ObjectData::Curve(n) if doc.curves.get_index_of(n) == Some(i)));
                for (u, _) in users {
                    resolve(&Dep::CurveOf(o), u32::MAX, &mut |dep| out.push((self.id(Node::Geom(u as u32)), dep)));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
    /// Which node has the final matrix of a bone.
    pub fn bone_node(&self, object: u32, bone: usize) -> Node {
        match self.rigs[object as usize].as_deref() {
            Some(r) if self.is_split(object) && !r.sprung[bone] => Node::Unit(object, r.unit_of[bone]),
            _ => Node::Pose(object),
        }
    }

    /// Two objects may drive each other as long as no property needs itself: whoever reads a property that is
    /// only keyed does not have to wait for the drivers of its object. Returns whether that opened a circle.
    fn read_keys(&mut self, loops: &[Vec<Id>], edges: &mut Vec<(Id, Id)>, doc: &Doc) -> bool {
        let mut place = HashMap::new();
        loops.iter().enumerate().for_each(|(l, ids)| place.extend(ids.iter().map(|i| (*i, l))));
        let mut free: Vec<(Id, Id)> = vec![];
        for (user, dep) in edges.iter().copied().filter(|(u, d)| u != d && place.contains_key(u) && place.get(u) == place.get(d)) {
            let (Node::Obj(o), Some(mine)) = (self.node(dep), self.drivers.get(&user)) else { continue };
            let name = &*self.names[o as usize];
            let theirs = self.drivers.get(&dep);
            let waits = mine.iter().flat_map(|d| &d.driver.variables).any(|v| theirs.is_some_and(|t| t.iter().any(|t| reads(v, name, &t.driver))));
            // a material also takes its colours from the armature's expressions
            let shows = matches!(self.node(user), Node::Material(m) if self.material_binds.get(&m).is_some_and(|b| b.iter().any(|b| b.armature == o)));
            if !waits && !shows {
                free.push((user, dep));
            }
        }
        if free.is_empty() {
            return false;
        }
        edges.retain(|e| !free.contains(e));
        for (user, dep) in &free {
            let Node::Obj(o) = self.node(*dep) else { continue };
            let actions = anim_deps(&doc.objects[o as usize].animation).into_iter().filter_map(|d| if let Dep::Data(Kind::Action, n) = d { doc.actions.get_index_of(n) } else { None });
            edges.extend(actions.map(|a| (*user, self.id(Node::Action(a as u32)))));
        }
        edges.sort_unstable();
        edges.dedup();
        self.keyed.extend(free);
        true
    }
    pub fn is_keyed(&self, user: Id, dep: Id) -> bool {
        !self.keyed.is_empty() && self.keyed.contains(&(user, dep))
    }
    /// Nodes that look at a datablock directly, without a dependency, because that would close a circle.
    pub fn onlookers(&self, changed: &[Id]) -> Vec<Id> {
        let of = |dep: Id| match self.node(dep) {
            Node::Obj(i) | Node::Xf(i) | Node::Pose(i) | Node::Geom(i) | Node::Copies(i) | Node::Unit(i, _) => self.id(Node::Obj(i)),
            _ => dep,
        };
        let mut out: Vec<Id> = self.cut.iter().chain(&self.keyed).filter(|(_, dep)| changed.contains(&of(*dep))).map(|(user, _)| *user).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Drop the dependencies that close circles, and say so. What an object needs from itself stays,
    /// and drivers give way first, then bones that cling to a surface, other constraints and at last
    /// parents.
    fn cut_circles(&mut self, edges: &mut Vec<(Id, Id)>, doc: &Doc, warnings: &mut Vec<String>) {
        let deps = Csr::new(self.count, edges);
        let object = |n: Node| match n {
            Node::Obj(i) | Node::Xf(i) | Node::Pose(i) | Node::Geom(i) | Node::Copies(i) | Node::Unit(i, _) => Some(i),
            _ => None,
        };
        let loose = |user: Id, dep: Id| {
            let (user, dep) = (self.node(user), self.node(dep));
            let of = object(user);
            match (user, dep) {
                _ if of.is_some() && of == object(dep) => 0,
                (Node::Xf(i), Node::Xf(p)) if doc.objects[i as usize].parent.as_deref() == Some(&*self.names[p as usize]) => 1,
                // a bone held to a shape that hangs on the same skeleton: the shape can do without
                (Node::Pose(_) | Node::Unit(..), Node::Geom(_)) => 3,
                (Node::Xf(_) | Node::Pose(_) | Node::Unit(..) | Node::Geom(_) | Node::Copies(_), _) => 2,
                _ => 4,
            }
        };
        let mut cut = HashSet::new();
        // depth first; an edge back to a node on the current path closes a circle
        let mut state = vec![0u8; self.count];
        for root in 0..self.count as u32 {
            if state[root as usize] != 0 {
                continue;
            }
            let mut path: Vec<(Id, usize)> = vec![(root, 0)];
            state[root as usize] = 1;
            while let Some((n, k)) = path.last_mut() {
                let n = *n;
                let Some(d) = deps.of(n).get(*k).copied() else {
                    state[n as usize] = 2;
                    path.pop();
                    continue;
                };
                *k += 1;
                match state[d as usize] {
                    0 => {
                        state[d as usize] = 1;
                        path.push((d, 0));
                    }
                    1 => {
                        let from = path.iter().position(|(p, _)| *p == d).unwrap_or(0);
                        let ring: Vec<Id> = path[from..].iter().map(|(p, _)| *p).collect();
                        let next = |i: usize| ring[(i + 1) % ring.len()];
                        let at = (0..ring.len()).max_by_key(|i| loose(ring[*i], next(*i))).unwrap();
                        cut.insert((ring[at], next(at)));
                        let names: Vec<String> = ring.iter().chain([&d]).map(|p| self.label(*p, doc)).collect();
                        warnings.push(format!("dependency cycle: {}. Ignored that {} depends on {}", names.join(" -> "), names[at], names[at + 1]));
                        // go on from where the circle was opened
                        for (p, _) in path.drain(from + at + 1..) {
                            state[p as usize] = 0;
                        }
                    }
                    _ => {}
                }
            }
        }
        self.cut = cut;
        edges.retain(|e| !self.cut.contains(e));
    }
    pub fn label(&self, id: Id, doc: &Doc) -> String {
        let key = |k: Kind, i: u32| format!("{} \"{}\"", k.label(), doc.names(k).get(i as usize).unwrap_or(&"?"));
        match self.node(id) {
            Node::Scene => "the scene".into(),
            Node::Rigid => "the rigid bodies".into(),
            Node::Action(i) => key(Kind::Action, i),
            Node::Mesh(i) => key(Kind::Mesh, i),
            Node::Image(i) => key(Kind::Image, i),
            Node::Curve(i) => key(Kind::Curve, i),
            Node::Text(i) => key(Kind::Text, i),
            Node::Light(i) => key(Kind::Light, i),
            Node::Camera(i) => key(Kind::Camera, i),
            Node::Material(i) => key(Kind::Material, i),
            Node::World(i) => key(Kind::World, i),
            Node::Obj(i) => format!("the settings of \"{}\"", self.names[i as usize]),
            Node::Xf(i) => format!("the place of \"{}\"", self.names[i as usize]),
            Node::Pose(i) => format!("the bones of \"{}\"", self.names[i as usize]),
            Node::Geom(i) => format!("the shape of \"{}\"", self.names[i as usize]),
            Node::Copies(i) => format!("the copies made by \"{}\"", self.names[i as usize]),
            Node::Unit(o, u) => {
                let r = self.rigs[o as usize].as_ref().unwrap();
                format!("bone \"{}\" of \"{}\"", r.bones[*r.units[u as usize].bones.last().unwrap() as usize].name, self.names[o as usize])
            }
        }
    }

    /// Everything `root` needs, itself included. Without `rigid`, bodies follow their animation.
    pub fn cone(&self, root: Id, rigid: bool) -> Arc<Cone> {
        if let Some(c) = self.cones.lock().unwrap().get(&(root, rigid)) {
            return c.clone();
        }
        let c = Arc::new(self.cone_of(&[root], rigid));
        self.cones.lock().unwrap().insert((root, rigid), c.clone());
        c
    }
    pub fn cone_of(&self, roots: &[Id], rigid: bool) -> Cone {
        let mut member = vec![false; self.count];
        let mut nodes = vec![];
        let skip = self.id(Node::Rigid);
        let mut todo = roots.to_vec();
        while let Some(i) = todo.pop() {
            if i == skip && !rigid || std::mem::replace(&mut member[i as usize], true) {
                continue;
            }
            nodes.push(i);
            todo.extend(self.deps.of(i));
        }
        nodes.sort_unstable();
        Cone { nodes, member }
    }
}

fn shown(doc: &Doc, hidden: fn(&Collection) -> bool) -> Vec<bool> {
    let n = doc.collections.len();
    let mut has_parent = vec![false; n];
    for c in doc.collections.values() {
        for k in c.children.iter().filter_map(|k| doc.collections.get_index_of(k)) {
            has_parent[k] = true;
        }
    }
    // visible from the top down
    let mut visible = vec![false; n];
    let mut todo: Vec<usize> = (0..n).filter(|i| !has_parent[*i]).collect();
    while let Some(i) = todo.pop() {
        let c = &doc.collections[i];
        if !hidden(c) && !std::mem::replace(&mut visible[i], true) {
            todo.extend(c.children.iter().filter_map(|k| doc.collections.get_index_of(k)));
        }
    }
    let mut listed = vec![false; doc.objects.len()];
    let mut out = vec![false; doc.objects.len()];
    for (i, c) in doc.collections.values().enumerate() {
        for o in c.objects.iter().filter_map(|o| doc.objects.get_index_of(o)) {
            listed[o] = true;
            out[o] |= visible[i];
        }
    }
    out.iter().zip(listed).map(|(v, l)| *v || !l).collect()
}

/// Does the variable read what `driver`, a driver of the object `name`, writes?
fn reads(v: &DriverVar, name: &str, driver: &Driver) -> bool {
    let writes = &*driver.data_path;
    if v.kind == DriverVarKind::SingleProp {
        let whole = v.data_path.starts_with("matrix_world") && props::split_bone(writes).is_none();
        return (v.id.is_empty() || v.id == name) && (whole || v.data_path.strip_prefix(writes).is_some_and(|rest| {
            let part = match rest.trim_matches(['.', '[', ']']) { "x" => Some(0), "y" => Some(1), "z" => Some(2), n => n.parse::<u32>().ok() };
            part.is_none_or(|i| i == driver.array_index)
        }));
    }
    let world = v.kind != DriverVarKind::Transforms || v.space == Space::World;
    [(&v.id, &v.bone), (&v.id2, &v.bone2)].into_iter().any(|(o, bone)| *o == name && match props::split_bone(writes) {
        Some((moved, _)) => bone == moved || world && !bone.is_empty(),
        None => (world || bone.is_empty()) && ["location", "rotation", "scale"].iter().any(|p| writes.starts_with(p)),
    })
}

/// Groups of nodes that depend on each other in a circle (Tarjan, without recursion).
fn circles(n: usize, deps: &Csr) -> Vec<Vec<Id>> {
    const NEW: u32 = u32::MAX;
    let (mut index, mut low, mut on) = (vec![NEW; n], vec![0u32; n], vec![false; n]);
    let (mut stack, mut out, mut next) = (vec![], vec![], 0u32);
    for root in 0..n as u32 {
        if index[root as usize] != NEW {
            continue;
        }
        let mut path: Vec<(Id, usize)> = vec![(root, 0)];
        while let Some((v, k)) = path.last_mut() {
            let v = *v as usize;
            if *k == 0 && index[v] == NEW {
                (index[v], low[v]) = (next, next);
                next += 1;
                stack.push(v as Id);
                on[v] = true;
            }
            if let Some(w) = deps.of(v as Id).get(*k).copied() {
                *k += 1;
                let w = w as usize;
                if index[w] == NEW {
                    path.push((w as Id, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            path.pop();
            if let Some((p, _)) = path.last() {
                low[*p as usize] = low[*p as usize].min(low[v]);
            }
            if low[v] == index[v] {
                let mut group = vec![];
                loop {
                    let w = stack.pop().unwrap();
                    on[w as usize] = false;
                    group.push(w);
                    if w as usize == v {
                        break;
                    }
                }
                if group.len() > 1 || deps.of(v as Id).contains(&(v as Id)) {
                    out.push(group);
                }
            }
        }
    }
    out
}
