//! Cloth: extended position based dynamics with many small steps.
//!
//! The material is described per area, not per vertex: weight in kg/m^2, stretch stiffness in N/m,
//! bending stiffness in N m. That makes the fall of the cloth independent of how fine its mesh is and
//! of the frame rate. The settings keep the numbers people know from Blender: `mass` 0.3 is cotton of
//! 0.3 kg/m^2, `tension_stiffness` 15 is 1500 N/m, `bending_stiffness` 0.5 is 5e-5 N m.
//!
//! Vertices are sorted into patches of a few hundred. Patches are solved side by side, what joins
//! them one after the other; the patches depend on the mesh only, so the result does not depend on
//! the number of threads.

use crate::{collide::*, fields::*, folds::*, noise, solver::*, timeline::*, *};
use rayon::prelude::*;
use std::{cmp::Reverse, collections::BinaryHeap, collections::HashMap, ops::Range};

const STRETCH: f32 = 100.0; // N/m per unit of tension_stiffness
const BEND: f32 = 1e-4; // N m per unit of bending_stiffness
const SHEAR: f32 = 0.15; // of the stretch stiffness
const AIR: f32 = 1.2; // kg/m^3
/// how fast something that got inside is pushed out, m/s
const PUSH: f32 = 1.0;

#[derive(Default)]
pub struct ClothCache {
    key: Option<(u64, SimTime, ClothSettings)>,
    frames: Timeline<State>,
    model: Option<Model>,
    colliders: Colliders,
    /// pinned vertices as the animation has them at a frame
    goals: Option<(i32, Vec<Vec3>)>,
    out: Option<(f32, Arc<Vec<Vec3>>)>,
    warnings: Warnings,
    pace: Pace,
}
/// Seconds per frame on one thread and on many. Small cloth, or any cloth on a busy machine, is
/// faster on one; the result is the same.
#[derive(Default)]
struct Pace {
    cost: [f32; 2],
    frames: u32,
}
impl Pace {
    fn run<T>(&mut self, verts: usize, f: impl FnOnce(bool) -> T) -> T {
        if verts < 800 {
            return f(false);
        }
        self.frames += 1;
        let faster = (self.cost[1] < self.cost[0]) as usize;
        // now and then look whether the other way has become better
        let way = if self.frames <= 2 { self.frames as usize % 2 } else if self.frames % 48 == 0 { 1 - faster } else { faster };
        let clock = std::time::Instant::now();
        let out = f(way == 1);
        let took = clock.elapsed().as_secs_f32();
        let c = &mut self.cost[way];
        *c = if *c == 0.0 || self.frames % 48 == 0 { took } else { *c * 0.8 + took * 0.2 };
        out
    }
}
/// `f` for 0..n, on many threads if `wide`.
fn each<T: Send>(wide: bool, n: usize, least: usize, f: impl Fn(usize) -> T + Sync + Send) -> Vec<T> {
    if wide { (0..n).into_par_iter().with_min_len(least).map(f).collect() } else { (0..n).map(f).collect() }
}
struct State {
    x: Vec<Vec3>,
    v: Vec<Vec3>,
    frozen: bool,
}

struct Model {
    /// everything is simulated around this point: small numbers are exact numbers
    origin: Vec3,
    /// mesh vertex -> particle
    particle: Vec<u32>,
    /// particle -> a mesh vertex
    vertex: Vec<u32>,
    /// particles of each patch
    patches: Vec<Range<usize>>,
    packs: Vec<Pack>,
    /// what crosses patch borders
    between: Pack,
    /// length of the arrays: particles, then spare elements for lanes without work
    len: usize,
    rates: Rates,
    tree: Tree,
    tris: Vec<[u32; 3]>,
    /// particle -> its triangles
    around: (Vec<u32>, Vec<u32>),
    inv_mass: Vec<f32>,
    /// 0..1
    pin: Vec<f32>,
    /// pinned particle and how far this one can be from it
    tether: Vec<(u32, f32)>,
    rest: Vec<Vec3>,
    closed: bool,
    volume: f32,
    edge: f32,
}

impl ClothCache {
    /// Vertex positions in object space at `frame`.
    pub fn positions(&mut self, key: u64, t: SimTime, s: &ClothSettings, frame: f32, input: &mut dyn FnMut(f32) -> ClothInput) -> Arc<Vec<Vec3>> {
        if self.key.as_ref().is_none_or(|k| k.0 != key || k.1 != t || k.2 != *s) {
            *self = ClothCache { key: Some((key, t, s.clone())), ..Default::default() };
        }
        if let Some((_, o)) = self.out.as_ref().filter(|o| o.0 == frame) {
            return o.clone();
        }
        let (k, u) = split(frame, s.frame_start);
        let now = input(frame);
        let still = |now: &ClothInput| Arc::new(now.mesh.positions.to_vec());
        if k < 0 || !frame.is_finite() || !(t.fps > 0.0) || now.mesh.positions.is_empty() || (k == 0 && u == 0.0) || !now.transform.is_finite() {
            return still(&now);
        }
        let a = self.frame(k, t, s, input);
        let b = if u > 0.0 { self.frame(k + 1, t, s, input) } else { a.clone() };
        let m = self.model.as_ref().unwrap();
        if now.mesh.positions.len() != m.particle.len() {
            self.warnings.add("the cloth's mesh changes its number of vertices over time; put modifiers that do this after the cloth");
            return still(&now);
        }
        let back = now.transform.inverse();
        if !back.is_finite() {
            return still(&now);
        }
        let out: Vec<Vec3> = m
            .particle
            .par_iter()
            .with_min_len(4096)
            .enumerate()
            .map(|(i, p)| {
                let p = *p as usize;
                // pinned: exactly where the animation has it, between frames too
                if m.pin[p] >= 1.0 { now.mesh.positions[i] } else { back.transform_point3(a.x[p].lerp(b.x[p], u) + m.origin) }
            })
            .collect();
        let out = Arc::new(out);
        self.out = Some((frame, out.clone()));
        out
    }
    /// Last whole frame computed so far.
    pub fn computed(&self) -> Option<f32> {
        Some(self.frames.reached()? as f32 + self.key.as_ref()?.2.frame_start)
    }
    /// What went wrong or deserves attention, each thing once.
    pub fn warnings(&self) -> &[String] {
        self.warnings.list()
    }

    fn frame(&mut self, k: i32, t: SimTime, s: &ClothSettings, input: &mut dyn FnMut(f32) -> ClothInput) -> Arc<State> {
        if let Some(f) = self.frames.get(k) {
            return f;
        }
        let at = |k: i32| s.frame_start + k as f32;
        if self.model.is_none() {
            let first = input(at(0));
            let m = Model::new(&first, t, s, &mut self.warnings);
            // cloth on something that is already moving starts with that speed
            let mut v = Vec3::ZERO;
            if m.pin.iter().any(|p| *p >= 1.0) {
                let next = input(at(1));
                let (a, b) = (m.goals(&first), m.goals(&next));
                let pinned: Vec<usize> = (0..a.len()).filter(|i| m.pin[*i] >= 1.0).collect();
                v = (pinned.iter().map(|i| b[*i] - a[*i]).sum::<Vec3>() * t.fps / pinned.len() as f32).clamp_length_max(50.0);
            }
            let x = m.goals(&first);
            let n = x.len();
            self.frames.put(0, State { x, v: vec![v; n], frozen: false }, n * 24);
            self.model = Some(m);
        }
        let (mut j, mut state) = self.frames.before(k).expect("frame 0 is always there");
        while j < k {
            let m = self.model.as_ref().unwrap();
            if self.colliders.frame() != Some(j) || self.goals.as_ref().is_none_or(|g| g.0 != j) {
                let before = input(at(j));
                self.colliders.set(j, &before.colliders, m.origin);
                self.goals = Some((j, m.goals(&before)));
            }
            j += 1;
            let now = input(at(j));
            self.colliders.advance(j, &now.colliders, m.origin);
            let to = m.goals(&now);
            let next = if state.frozen {
                State { x: state.x.clone(), v: vec![Vec3::ZERO; state.v.len()], frozen: true }
            } else {
                let step = Step { m, s, t, shells: &self.colliders.shells, fields: Fields::new(&now.fields), from: &self.goals.as_ref().unwrap().1, to: &to, time: at(j) / t.fps };
                let next = self.pace.run(m.vertex.len(), |wide| step.run(&state, wide));
                if next.x.iter().all(|x| x.is_finite() && x.abs().max_element() < 1e6) {
                    next
                } else {
                    self.warnings.add(format!("the cloth simulation went wrong at frame {} and stands still from there; is something pinned inside a collider, or moving very fast?", at(j)));
                    State { x: state.x.clone(), v: vec![Vec3::ZERO; state.v.len()], frozen: true }
                }
            };
            self.goals = Some((j, to));
            let bytes = next.x.len() * 24;
            if self.frames.put(j, next, bytes) {
                self.warnings.add("the cloth simulation needs a lot of memory; some frames are not kept and are computed again when needed");
            }
            state = self.frames.get(j).unwrap();
        }
        state
    }
}

impl Model {
    fn new(input: &ClothInput, t: SimTime, s: &ClothSettings, warn: &mut Warnings) -> Model {
        let mesh = &*input.mesh;
        let finite = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
        let origin = finite(input.transform.translation.into());
        let world: Vec<Vec3> = mesh.positions.iter().map(|p| finite(input.transform.transform_point3(*p) - origin)).collect();
        // imported meshes are cut open where the texture has a seam: sew them up
        let mut sides = vec![0u8; mesh.edge_count()];
        mesh.corner_edges.iter().for_each(|e| sides[*e as usize] = sides[*e as usize].saturating_add(1));
        let mut rim = vec![false; world.len()];
        mesh.edges.iter().zip(&sides).filter(|(_, n)| **n < 2).flat_map(|(e, _)| e).for_each(|v| rim[*v as usize] = true);
        let mut seen: HashMap<[u32; 3], u32> = HashMap::new();
        let mut same: Vec<u32> = (0..world.len() as u32).collect();
        for i in (0..world.len()).filter(|i| rim[*i]) {
            same[i] = *seen.entry((world[i] + 0.0).to_array().map(f32::to_bits)).or_insert(i as u32);
        }
        // pins
        let group = mesh.vertex_groups.iter().position(|g| *g == s.pin_group);
        if group.is_none() && !s.pin_group.is_empty() {
            warn.add(format!("the pin group \"{}\" does not exist; the cloth is not held anywhere", s.pin_group));
        }
        let pin_of = |i: usize| group.map_or(0.0, |g| mesh.deform.weight(i, g as u32)).clamp(0.0, 1.0);

        // geometry over welded vertices
        let (tri_corners, tri_face) = mesh.triangulate();
        let tris: Vec<[u32; 3]> = tri_corners.iter().map(|t| t.map(|c| same[mesh.corner_verts[c as usize] as usize])).collect();
        let area = |t: &[u32; 3]| (world[t[1] as usize] - world[t[0] as usize]).cross(world[t[2] as usize] - world[t[0] as usize]).length() * 0.5;
        let mut face_area = vec![0.0f32; mesh.face_count()];
        let mut vert_area = vec![0.0f32; world.len()];
        for (t, f) in tris.iter().zip(&tri_face) {
            let a = area(t);
            face_area[*f as usize] += a;
            t.iter().for_each(|v| vert_area[*v as usize] += a / 3.0);
        }
        let density = pos(s.mass, 0.3).clamp(1e-3, 1e4);
        let y = pos(s.tension_stiffness, 15.0).max(1e-3) * STRETCH;
        // springs: (a, b) -> area they stand for, times their share of the stiffness
        let mut springs: IndexMap<(u32, u32), f32> = IndexMap::new();
        let mut spring = |a: u32, b: u32, k: f32| {
            if a != b {
                *springs.entry((a.min(b), a.max(b))).or_insert(0.0) += k;
            }
        };
        for f in 0..mesh.face_count() {
            let v: Vec<u32> = mesh.face_verts(f).iter().map(|v| same[*v as usize]).collect();
            let a = face_area[f];
            for i in 0..v.len() {
                spring(v[i], v[(i + 1) % v.len()], if v.len() == 3 { a } else { a * 0.5 });
            }
            if v.len() == 4 {
                spring(v[0], v[2], a * SHEAR);
                spring(v[1], v[3], a * SHEAR);
            }
        }
        for (t, f) in tris.iter().zip(&tri_face) {
            if mesh.face_range(*f as usize).len() > 4 {
                (0..3).for_each(|i| spring(t[i], t[(i + 1) % 3], area(t) * SHEAR));
            }
        }
        // edges without faces are cords, as if 2 cm wide
        const CORD: f32 = 0.02;
        let mut cords: Vec<Vec<u32>> = vec![vec![]; world.len()];
        for (e, _) in mesh.edges.iter().zip(&sides).filter(|(_, n)| **n == 0) {
            let [a, b] = e.map(|v| same[v as usize]);
            let l = world[a as usize].distance(world[b as usize]);
            spring(a, b, l * CORD);
            for (v, w) in [(a, b), (b, a)] {
                vert_area[v as usize] += l * CORD * 0.5;
                cords[v as usize].push(w);
            }
        }

        // sort into patches
        let mut order: Vec<u32> = (0..world.len() as u32).filter(|i| same[*i as usize] == *i).collect();
        let n = order.len();
        let mut cuts = vec![];
        // eight at least, so that every lane has work
        let most = (n / 8).clamp(40, 320);
        fn halve(v: &mut [u32], base: usize, most: usize, p: &[Vec3], cuts: &mut Vec<Range<usize>>) {
            if v.len() <= most {
                cuts.push(base..base + v.len());
                return;
            }
            let b = v.iter().fold(Aabb::EMPTY, |mut b, i| { b.add(p[*i as usize]); b });
            let d = b.size();
            let axis = if d.x >= d.y && d.x >= d.z { 0 } else if d.y >= d.z { 1 } else { 2 };
            let m = v.len() / 2;
            v.select_nth_unstable_by(m, |a, b| p[*a as usize][axis].total_cmp(&p[*b as usize][axis]).then(a.cmp(b)));
            let (l, r) = v.split_at_mut(m);
            halve(l, base, most, p, cuts);
            halve(r, base + m, most, p, cuts);
        }
        halve(&mut order, 0, most, &world, &mut cuts);

        // how far each vertex is from the nearest pinned one, along the cloth
        let mut next_to: Vec<Vec<(u32, f32)>> = vec![vec![]; world.len()];
        for (a, b) in springs.keys() {
            let l = world[*a as usize].distance(world[*b as usize]);
            next_to[*a as usize].push((*b, l));
            next_to[*b as usize].push((*a, l));
        }
        let mut reach = vec![(u32::MAX, f32::INFINITY); world.len()];
        #[derive(PartialEq)]
        struct By(f32, u32);
        impl Eq for By {}
        impl PartialOrd for By { fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
        impl Ord for By { fn cmp(&self, o: &Self) -> std::cmp::Ordering { self.0.total_cmp(&o.0).then(self.1.cmp(&o.1)) } }
        let mut heap = BinaryHeap::new();
        for i in order.iter().filter(|i| pin_of(**i as usize) >= 0.999) {
            reach[*i as usize] = (*i, 0.0);
            heap.push(Reverse(By(0.0, *i)));
        }
        while let Some(Reverse(By(d, i))) = heap.pop() {
            if d > reach[i as usize].1 {
                continue;
            }
            for (j, l) in &next_to[i as usize] {
                if d + l < reach[*j as usize].1 {
                    reach[*j as usize] = (reach[i as usize].0, d + l);
                    heap.push(Reverse(By(d + l, *j)));
                }
            }
        }
        // from the pins outwards: one sweep then carries a pull through the whole patch
        for c in &cuts {
            order[c.clone()].sort_by(|a, b| reach[*a as usize].1.total_cmp(&reach[*b as usize].1).then(a.cmp(b)));
        }
        let mut particle = vec![0u32; world.len()];
        order.iter().enumerate().for_each(|(new, old)| particle[*old as usize] = new as u32);
        for i in 0..world.len() {
            particle[i] = particle[same[i] as usize];
        }
        let p = |v: u32| particle[v as usize];
        let rest: Vec<Vec3> = order.iter().map(|i| world[*i as usize]).collect();
        let pin: Vec<f32> = order.iter().map(|i| { let w = pin_of(*i as usize); if w >= 0.999 { 1.0 } else { w } }).collect();
        let mean = vert_area.iter().sum::<f32>() / n.max(1) as f32;
        let inv_mass: Vec<f32> = order.iter().zip(&pin).map(|(i, w)| if *w >= 1.0 { 0.0 } else { 1.0 / (density * vert_area[*i as usize].max(mean * 0.05).max(1e-9)) }).collect();
        let strain = density * 10.0 * 1.0 / y;
        let tether = order.iter().map(|i| { let r = reach[*i as usize]; if r.0 == u32::MAX || r.1 == 0.0 || strain > 0.05 { (u32::MAX, 0.0) } else { (p(r.0), r.1 * (1.01 + strain)) } }).collect();

        let mut inside: Vec<(Vec<Edge>, Vec<Bend>)> = vec![Default::default(); cuts.len() + 1];
        let between = cuts.len();
        let patch_of = |v: u32| cuts.partition_point(|c| c.end <= v as usize);
        let mut long = 0.0;
        for ((a, b), k) in &springs {
            let (a, b) = (p(*a), p(*b));
            let l = rest[a as usize].distance(rest[b as usize]);
            long += l;
            let e = Edge { v: [a.min(b), a.max(b)], rest: l, give: l * l / (y * k.max(1e-12)) };
            if inv_mass[a as usize] + inv_mass[b as usize] == 0.0 {
                continue;
            }
            let (i, j) = (patch_of(a), patch_of(b));
            inside[if i == j { i } else { between }].0.push(e);
        }
        let edge = long / springs.len().max(1) as f32;
        // bending across every edge between two triangles
        let stiff = pos(s.bending_stiffness, 0.5).max(0.0) * BEND;
        let mut bends = vec![];
        if stiff > 0.0 {
            let mut half: HashMap<(u32, u32), (u32, bool)> = HashMap::with_capacity(tris.len() * 2);
            for t in &tris {
                let t = t.map(p);
                for i in 0..3 {
                    let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
                    match half.get_mut(&(a.min(b), a.max(b))) {
                        None => { half.insert((a.min(b), a.max(b)), (c, false)); }
                        Some((d, used)) if !*used && *d != c => {
                            *used = true;
                            bends.extend(Bend::hinge([b, a, *d, c], &rest, stiff));
                        }
                        _ => {}
                    }
                }
            }
            for (i, c) in cords.iter().enumerate().filter(|(_, c)| c.len() == 2) {
                let v = [p(i as u32), p(c[0]), p(c[1]), p(i as u32)];
                let l = (rest[v[0] as usize].distance(rest[v[1] as usize]) + rest[v[0] as usize].distance(rest[v[2] as usize])) * 0.5;
                if l > 1e-6 {
                    bends.push(Bend { v, k: [-2.0, 1.0, 1.0, 0.0], rest: 0.0, give: l * l * l / (stiff * CORD) });
                }
            }
        }
        for b in bends {
            let i = b.v.map(patch_of);
            inside[if i.iter().all(|k| *k == i[0]) { i[0] } else { between }].1.push(b);
        }
        for (e, b) in &mut inside {
            e.sort_by_key(|e| e.v);
            b.sort_by_key(|b| b.v);
        }
        let dt = 1.0 / (t.fps * substeps(t, s) as f32);
        let damp = pos(s.damping, 5.0).clamp(0.0, 1000.0);
        let rates = Rates { dt, edge: damp * 1e-4 / dt, bend: damp * 4e-4 / dt };
        let spare = |k: usize| (n + k * 8) as u32;
        let packs: Vec<Pack> = (0..cuts.len())
            .step_by(8)
            .enumerate()
            .map(|(k, i)| {
                let r = i..(i + 8).min(cuts.len());
                let (e, b): (Vec<&[Edge]>, Vec<&[Bend]>) = inside[r.clone()].iter().map(|p| (&p.0[..], &p.1[..])).unzip();
                Pack::new(r, &e, &b, &inv_mass, &rates, spare(k))
            })
            .collect();
        let len = n + (packs.len() + 1) * 8;
        let between = Pack::loose(&inside[between].0, &inside[between].1, &inv_mass, &rates, spare(packs.len()));
        let tris: Vec<[u32; 3]> = tris.iter().map(|t| t.map(p)).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
        let mut start = vec![0u32; n + 1];
        tris.iter().flatten().for_each(|v| start[*v as usize + 1] += 1);
        (0..n).for_each(|i| start[i + 1] += start[i]);
        let mut fill = start.clone();
        let mut list = vec![0u32; tris.len() * 3];
        for (k, t) in tris.iter().enumerate() {
            for v in t {
                list[fill[*v as usize] as usize] = k as u32;
                fill[*v as usize] += 1;
            }
        }
        let mut turns: HashMap<(u32, u32), i32> = HashMap::new();
        tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).for_each(|(a, b)| *turns.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 });
        let closed = !tris.is_empty() && turns.values().all(|t| *t == 0);
        let volume = volume(&tris, &rest);
        if s.pressure != 0.0 && !closed {
            warn.add("the cloth has pressure but its mesh is not closed; it blows out of the holes");
        }
        let tree = Tree::new(if s.use_self_collision { &tris } else { &[] }, &rest);
        Model { origin, particle, vertex: order, patches: cuts, packs, between, len, rates, tree, tris, around: (start, list), inv_mass, pin, tether, rest, closed, volume, edge }
    }
    /// Particles where the animation has them.
    fn goals(&self, input: &ClothInput) -> Vec<Vec3> {
        if input.mesh.positions.len() != self.particle.len() || !input.transform.is_finite() {
            return self.rest.clone();
        }
        self.vertex.iter().zip(&self.rest).map(|(v, r)| { let p = input.transform.transform_point3(input.mesh.positions[*v as usize]) - self.origin; if p.is_finite() { p } else { *r } }).collect()
    }
}
fn pos(v: f32, or: f32) -> f32 {
    if v.is_finite() { v } else { or }
}
fn volume(tris: &[[u32; 3]], x: &[Vec3]) -> f32 {
    tris.iter().map(|t| x[t[0] as usize].dot(x[t[1] as usize].cross(x[t[2] as usize]))).sum::<f32>() / 6.0
}

impl Bend {
    /// Quadratic bending energy of two triangles (Bergou et al., "A Quadratic Bending Model for
    /// Inextensible Surfaces").
    fn hinge(v: [u32; 4], rest: &[Vec3], stiff: f32) -> Option<Bend> {
        let x = v.map(|i| rest[i as usize]);
        let (e, a, b) = (x[1] - x[0], x[2] - x[0], x[3] - x[0]);
        let (c, d) = (x[2] - x[1], x[3] - x[1]);
        let (sa, sb) = (e.cross(a).length(), e.cross(b).length());
        if sa < 1e-12 || sb < 1e-12 {
            return None;
        }
        let (c0a, c0b, c1a, c1b) = (e.dot(a) / sa, e.dot(b) / sb, -e.dot(c) / sa, -e.dot(d) / sb);
        let k = [c1a + c1b, c0a + c0b, -c0a - c1a, -c0b - c1b];
        if k.iter().any(|k| !(k.abs() < 100.0)) {
            return None;
        }
        let area = (sa + sb) * 0.5;
        let mut b = Bend { v, k, rest: 0.0, give: area / (3.0 * stiff) };
        let bent = (0..4).map(|i| x[i] * k[i]).sum::<Vec3>();
        b.rest = bent.dot(b.up(x));
        if b.rest.abs() < 1e-4 * e.length() {
            b.rest = 0.0;
        }
        Some(b)
    }
    /// Mean normal of the two triangles.
    fn up(&self, x: [Vec3; 4]) -> Vec3 {
        let e = x[1] - x[0];
        (e.cross(x[2] - x[0]) - e.cross(x[3] - x[0])).normalize_or_zero()
    }
}

/// Everything that is fixed while one frame is computed.
struct Step<'a> {
    m: &'a Model,
    s: &'a ClothSettings,
    t: SimTime,
    shells: &'a [Shell],
    fields: Fields,
    from: &'a [Vec3],
    to: &'a [Vec3],
    time: f32,
}
#[derive(Clone, Copy)]
struct Touch {
    vert: u32,
    shell: u32,
    near: Near,
    /// the side of an open surface this vertex is on
    side: f32,
}
/// What one look at the colliders leaves for the next one in the same frame.
struct Hold {
    /// how deep a vertex is inside
    deep: Vec<f32>,
    /// per vertex and collider
    last: Vec<Last>,
    /// where the vertices were, and when
    x: Vec<Vec3>,
    s: f32,
}
#[derive(Clone, Copy)]
struct Last {
    near: Option<Near>,
    /// the surface is not nearer than this
    free: f32,
    /// how far the vertex went over the surface since the triangle was searched
    slid: f32,
}
fn substeps(t: SimTime, s: &ClothSettings) -> usize {
    (120.0 * s.quality.clamp(1, 80) as f32 / t.fps - 1e-3).ceil().clamp(1.0, 4000.0) as usize
}
impl Step<'_> {
    fn run(&self, start: &State, wide: bool) -> State {
        let (m, n) = (self.m, start.x.len());
        let frame = 1.0 / self.t.fps;
        let sub = substeps(self.t, self.s);
        // forces and contacts are looked up a few times per frame
        let rounds = sub.div_ceil(5);
        let Rates { dt, .. } = m.rates;
        let fill = |v: &[Vec3]| -> Vec<Vec4> { v.iter().map(|v| v.extend(0.0)).chain(std::iter::repeat_n(Vec4::ZERO, m.len - n)).collect() };
        let (mut x, mut v) = (fill(&start.x), fill(&start.v));
        let mut prev = x.clone();
        let mut hold = Hold { deep: vec![0.0; if self.shells.is_empty() { 0 } else { n }], last: vec![Last { near: None, free: 0.0, slid: 0.0 }; n * self.shells.len()], x: vec![], s: 0.0 };
        let (mut air, mut done) = (vec![], 0);
        for round in 0..rounds {
            let steps = sub / rounds + (round < sub % rounds) as usize;
            let (s0, s1) = (done as f32 / sub as f32, (done + steps) as f32 / sub as f32);
            let span = steps as f32 * dt;
            let (x3, v3): (Vec<Vec3>, Vec<Vec3>) = x[..n].iter().zip(&v).map(|(x, v)| (x.truncate(), v.truncate())).unzip();
            if round % 5 == 0 && !self.fields.is_empty() {
                air = self.air(&x3, &v3, self.time - (1.0 - s0) * frame, wide);
            }
            let accel = self.forces(&x3, &v3, &air, span, wide);
            let touches = self.touches(&x3, &v3, &mut hold, s0, s1 - s0, span, wide);
            let folds = if self.s.use_self_collision { self.folds(&x3, &v3, span, wide) } else { vec![] };
            for j in 0..steps {
                let at = (done + j + 1) as f32 / sub as f32;
                let back = (done + j) % 2 == 1;
                {
                    let (cx, cp, cv) = (Cells::new(&mut x), Cells::new(&mut prev), Cells::new(&mut v));
                    let go = |p: &Pack| {
                        for i in m.patches[p.patches.start].start..m.patches[p.patches.end - 1].end {
                            let k = i as u32;
                            let old = cx.get(k);
                            cp.set(k, old);
                            let w = m.pin[i];
                            if w >= 1.0 {
                                cx.set(k, self.from[i].lerp(self.to[i], at));
                                continue;
                            }
                            let mut new = old + (cv.get(k) + accel[i] * dt) * dt;
                            if w > 0.0 {
                                // a soft pin: a spring whose strength grows towards 1
                                let pull = w / (1.0 - w) * 20.0 * dt;
                                new = new.lerp(self.from[i].lerp(self.to[i], at), pull / (1.0 + pull));
                            }
                            cx.set(k, new);
                        }
                        p.solve(&cx, &cp, &m.rates, back);
                    };
                    if wide { m.packs.par_iter().for_each(go) } else { m.packs.iter().for_each(go) }
                    m.between.solve(&cx, &cp, &m.rates, back);
                }
                if !folds.is_empty() {
                    self.unfold(&folds, &mut x, &mut prev, dt, wide);
                }
                let (cx, cp, cv) = (Cells::new(&mut x), Cells::new(&mut prev), Cells::new(&mut v));
                let end = |pack: &Pack| {
                    for (p, touch) in pack.patches.clone().map(|p| (&m.patches[p], &touches[p])) {
                        for i in p.clone() {
                            let (to, reach) = m.tether[i];
                            if to != u32::MAX {
                                // a pinned vertex: nobody writes it here
                                let t = self.from[to as usize].lerp(self.to[to as usize], at);
                                let d = cx.get(i as u32) - t;
                                let l2 = d.length_squared();
                                if l2 > reach * reach {
                                    cx.set(i as u32, t + d * (reach / l2.sqrt()));
                                }
                            }
                        }
                        for t in touch {
                            self.touch(t, &cx, &cp, at, 1.0 / sub as f32, dt);
                        }
                        let (per, calm) = (1.0 / dt, 1.0 - 0.1 * dt);
                        for i in p.clone() {
                            let k = i as u32;
                            let new = (cx.get(k) - cp.get(k)) * per;
                            cv.set(k, new.clamp_length_max(150.0) * calm);
                        }
                    }
                };
                if wide { m.packs.par_iter().for_each(end) } else { m.packs.iter().for_each(end) }
            }
            done += steps;
        }
        let out = |v: Vec<Vec4>| v[..n].iter().map(|v| v.truncate()).collect();
        State { x: out(x), v: out(v), frozen: false }
    }

    /// What the fields do at each vertex. Looked up once per frame, it is slow.
    fn air(&self, x: &[Vec3], v: &[Vec3], time: f32, wide: bool) -> Vec<Push> {
        each(wide, x.len(), 256, |i| {
            let q = x[i] + self.m.origin;
            let mut p = self.fields.at(q, v[i], time);
            let speed = p.air.length();
            if speed > 1e-3 {
                // real wind is never even; its eddies travel with it
                let q = q - p.air * time;
                p.air += (noise::curl(q * 1.7, 11) * 0.22 + noise::curl(q * 0.6 + Vec3::splat(time * 0.4), 12) * 0.18) * speed;
            }
            p
        })
    }

    /// Accelerations from gravity, fields, moving air and pressure.
    fn forces(&self, x: &[Vec3], v: &[Vec3], push: &[Push], span: f32, wide: bool) -> Vec<Vec3> {
        let (m, s) = (self.m, self.s);
        let density = pos(s.mass, 0.3).clamp(1e-3, 1e4);
        let air = pos(s.air_damping, 1.0).max(0.0);
        let blow = pos(s.pressure, 0.0) * 10.0;
        // like gas in a closed bag: it gives way when the bag grows
        let blow = if blow != 0.0 && m.closed && m.volume.abs() > 1e-9 { blow * (m.volume / volume(&m.tris, x)).clamp(0.0, 3.0) } else { blow };
        let gravity = if self.t.gravity.is_finite() { self.t.gravity } else { Vec3::ZERO };
        // per triangle: force per mass, and the area
        let tri: Vec<(Vec3, f32)> = each(wide, m.tris.len(), 512, |t| {
            let t = &m.tris[t];
            let [a, b, c] = t.map(|i| x[i as usize]);
            let n = (b - a).cross(c - a);
            let twice = n.length();
            if !(twice > 1e-14) {
                return (Vec3::ZERO, 0.0);
            }
            let n = n / twice;
            let mut f = n * (blow / density);
            if air > 0.0 {
                let v = (v[t[0] as usize] + v[t[1] as usize] + v[t[2] as usize]) / 3.0;
                let wind = if push.is_empty() { Vec3::ZERO } else { (push[t[0] as usize].air + push[t[1] as usize].air + push[t[2] as usize].air) / 3.0 };
                let r = wind - v;
                let across = r.dot(n);
                let along = r - n * across;
                // no more than what brings the cloth to the air's speed
                let calm = |rate: f32| { let q = rate * span; 1.0 / (1.0 + q) * rate };
                f += n * across * calm(0.6 * AIR * across.abs() / density * air) + along * calm(0.02 * AIR * along.length() / density * air);
            }
            (f, twice * 0.5)
        });
        each(wide, x.len(), 1024, |i| {
            if m.pin[i] >= 1.0 {
                return Vec3::ZERO;
            }
            let (mut f, mut area) = (Vec3::ZERO, 0.0);
            for t in &m.around.1[m.around.0[i] as usize..m.around.0[i + 1] as usize] {
                let (g, a) = tri[*t as usize];
                f += g * a;
                area += a;
            }
            let mut a = gravity + if area > 0.0 { f / area } else { Vec3::ZERO };
            if let Some(p) = push.get(i) {
                a += p.accel - v[i] * (p.drag / (1.0 + p.drag * span));
                if area == 0.0 {
                    a += (p.air - v[i]) * 2.0 * air;
                }
            }
            if a.is_finite() { a.clamp_length_max(1e4) } else { gravity }
        })
    }

    /// Which vertices may touch which collider triangle until the next look, per patch.
    fn touches(&self, x: &[Vec3], v: &[Vec3], hold: &mut Hold, s0: f32, ds: f32, span: f32, wide: bool) -> Vec<Vec<Touch>> {
        let (m, shells) = (self.m, self.shells.len());
        if shells == 0 {
            return vec![vec![]; m.patches.len()];
        }
        let first = s0 == 0.0;
        let thick = pos(self.s.collision_distance, 0.015).max(0.0);
        let mut parts = vec![];
        let (mut deep, mut last) = (&mut hold.deep[..], &mut hold.last[..]);
        let old = std::mem::replace(&mut hold.x, x.to_vec());
        let gone = s0 - std::mem::replace(&mut hold.s, s0);
        for p in &m.patches {
            let (a, c);
            (a, deep) = deep.split_at_mut(p.len());
            (c, last) = last.split_at_mut(p.len() * shells);
            parts.push((a, c));
        }
        let look = |(p, (deep, last)): (&Range<usize>, (&mut [f32], &mut [Last]))| {
            let mut out = vec![];
            let fast = v[p.clone()].iter().map(|v| v.length_squared()).fold(0.0, f32::max).sqrt();
            let whole = Aabb::from_points(&x[p.clone()]);
            let was = deep.to_vec();
            deep.fill(0.0);
            for (k, shell) in self.shells.iter().enumerate() {
                let near_by = shell.thickness + thick + shell.travel * ds + 9.81 * span * span + 1e-4;
                // the longest look at the start of a frame finds what is far inside
                let most = (near_by + fast * span * 1.5).max(if shell.closed() { was.iter().fold(shell.thickness + 0.15, |a, b| a.max(b * 1.3)) } else { 0.0 });
                if !shell.reaches(&whole, most) {
                    continue;
                }
                let side = |n: &Near| if shell.closed() { 1.0 } else { n.side };
                // neighbours are near neighbouring triangles
                let mut hint = None;
                for (j, i) in p.clone().enumerate() {
                    if m.inv_mass[i] == 0.0 {
                        continue;
                    }
                    let need = near_by + v[i].length() * span * 1.5;
                    let l = &mut last[j * shells + k];
                    if let Some(o) = old.get(i) {
                        // it was far away and cannot have come close since
                        l.free -= (x[i].distance(*o) + shell.travel * gone) * 1.001;
                        if l.free > need {
                            continue;
                        }
                        if let Some(near) = l.near.filter(|n| n.side > 0.0 || !shell.closed()) {
                            // it lies where it lay: the same triangle will do
                            l.slid += (x[i] - *o - shell.moved(&near, gone)).length();
                            if l.slid < 0.1 * (shell.thickness + thick) {
                                let near = shell.again(&near, x[i], s0);
                                l.near = Some(near);
                                out.push(Touch { vert: i as u32, shell: k as u32, near, side: side(&near) });
                                continue;
                            }
                        }
                    }
                    let mut r = need;
                    if shell.closed() && first && shell.around(x[i]) {
                        r = r.max(shell.thickness + 0.15);
                    }
                    r = r.max(was[j] * 1.3);
                    // not farther away than a triangle that is known already
                    for t in [l.near.map(|n| n.tri), hint].into_iter().flatten() {
                        r = r.min(shell.distance(t, x[i], s0) * 1.001 + 1e-6);
                    }
                    let near = shell.nearest(x[i], s0, r);
                    *l = Last { near, free: near.map_or(r, |n| n.distance), slid: 0.0 };
                    let Some(near) = near else { continue };
                    hint = Some(near.tri);
                    if shell.closed() && near.side < 0.0 {
                        deep[j] = deep[j].max(near.distance);
                    }
                    if near.distance > need && near.side > 0.0 {
                        continue;
                    }
                    out.push(Touch { vert: i as u32, shell: k as u32, near, side: side(&near) });
                }
            }
            out
        };
        if wide { m.patches.par_iter().zip(parts).map(look).collect() } else { m.patches.iter().zip(parts).map(look).collect() }
    }
    fn touch(&self, t: &Touch, x: &Cells, prev: &Cells, at: f32, ds: f32, dt: f32) {
        let shell = &self.shells[t.shell as usize];
        let p = x.get(t.vert);
        // half of the cloth's own distance on top of the collider's
        let apart = shell.thickness + pos(self.s.collision_distance, 0.015).max(0.0);
        if shell.clear(t.near.tri, p, at, t.side, apart) {
            return;
        }
        let near = shell.again(&t.near, p, at);
        let gap = near.distance * near.side * t.side;
        let need = apart - gap;
        if need <= 0.0 {
            return;
        }
        let n = if gap >= 0.0 { near.normal } else { -near.normal };
        let carried = shell.moved(&near, ds);
        let old = prev.get(t.vert);
        let coming = (-(p - old - carried).dot(n)).max(0.0);
        let c = need.min(coming + PUSH * dt);
        let mut p = p + n * c;
        // being pushed out must not add speed
        let old = old + n * (c - coming).max(0.0);
        let slide = p - old - carried;
        let slide = slide - n * slide.dot(n);
        let (l, most) = (slide.length(), shell.friction * c);
        p -= if l <= most { slide } else { slide * (most / l) };
        x.set(t.vert, p);
        prev.set(t.vert, old);
    }

    /// Vertices close to other parts of the cloth.
    fn folds(&self, x: &[Vec3], v: &[Vec3], span: f32, wide: bool) -> Vec<Fold> {
        let m = self.m;
        let thick = self.thick();
        // neighbours in the mesh are always close; the bending keeps them apart
        m.tree.find(&Search { tris: &m.tris, rest: &m.rest, x, v, thick, family: (m.edge * 2.2).max(thick * 1.2), span }, wide)
    }
    /// How far two layers stay apart.
    fn thick(&self) -> f32 {
        pos(self.s.collision_distance, 0.015).clamp(self.m.edge * 0.25, self.m.edge.max(1e-4))
    }
    /// Push vertices and triangles that came too close apart.
    fn unfold(&self, folds: &[Fold], x: &mut [Vec4], prev: &mut [Vec4], dt: f32, wide: bool) {
        let m = self.m;
        let thick = self.thick();
        let fix: Vec<Option<(Vec3, Vec3, f32)>> = each(wide, folds.len(), 512, |f| {
            let f = &folds[f];
            let t = m.tris[f.tri as usize];
            let c = t.map(|i| x[i as usize].truncate());
            let p = x[f.vert as usize].truncate();
            let n = (c[1] - c[0]).cross(c[2] - c[0]);
            let up = (p - c[0]).dot(n) * f.side;
            if up > 0.0 && up * up > thick * thick * n.length_squared() {
                return None;
            }
            let w = nearest_on_triangle(p, c);
            let d = p - (c[0] * w.x + c[1] * w.y + c[2] * w.z);
            let l = d.length();
            let face = n.normalize_or_zero() * f.side;
            let gap = if d.dot(face) >= 0.0 { l } else { -l };
            if gap >= thick || l > thick * 3.0 {
                return None;
            }
            let n = if l > 1e-6 { d / gap } else { face };
            let wm = [m.inv_mass[t[0] as usize], m.inv_mass[t[1] as usize], m.inv_mass[t[2] as usize]];
            let sum = m.inv_mass[f.vert as usize] + wm[0] * w.x * w.x + wm[1] * w.y * w.y + wm[2] * w.z * w.z;
            if !(sum > 0.0) {
                return None;
            }
            let o = t.map(|i| prev[i as usize].truncate());
            let rel = (p - prev[f.vert as usize].truncate()) - ((c[0] - o[0]) * w.x + (c[1] - o[1]) * w.y + (c[2] - o[2]) * w.z);
            let coming = (-rel.dot(n)).max(0.0);
            let push = (thick - gap).min(coming + 0.5 * PUSH * dt);
            let slide = rel - n * rel.dot(n);
            let rub = (0.3 * push / slide.length().max(1e-9)).min(1.0);
            Some(((n * push - slide * rub) / sum, w, coming))
        });
        // several at one vertex share the work, or together they would push too far
        let mut sum = vec![(Vec3::ZERO, 0.0f32); m.rest.len()];
        for (f, r) in folds.iter().zip(&fix) {
            let Some((c, w, _)) = r else { continue };
            let t = m.tris[f.tri as usize];
            for (i, k) in [(f.vert, 1.0), (t[0], -w.x), (t[1], -w.y), (t[2], -w.z)] {
                let s = &mut sum[i as usize];
                s.0 += *c * (k * k.abs() * m.inv_mass[i as usize]);
                s.1 += k.abs();
            }
        }
        for (x, (d, n)) in x.iter_mut().zip(sum).filter(|(_, s)| s.1 > 0.0) {
            *x += (d / n).extend(0.0);
        }
    }
}
