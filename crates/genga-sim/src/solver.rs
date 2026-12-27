//! The inner loop of cloth: edges that keep their length and hinges that keep their angle, eight at a
//! time.
//!
//! Inside a patch the constraints run in a fixed order, each one building on the one before, so they
//! cannot be done side by side. Eight different patches can: every lane works through its own patch.

use genga_core::*;
use std::{cell::UnsafeCell, ops::Range};
use wide::{f32x4, f32x8};

const LANES: usize = 8;

/// Shared access to an array where the patches guarantee that no two threads touch the same element.
pub(crate) struct Cells<'a>(&'a [UnsafeCell<Vec4>]);
unsafe impl Sync for Cells<'_> {}
impl<'a> Cells<'a> {
    pub fn new(v: &'a mut [Vec4]) -> Self {
        // SAFETY: UnsafeCell<T> has the layout of T, and the borrow is exclusive
        Cells(unsafe { &*(v as *mut [Vec4] as *const [UnsafeCell<Vec4>]) })
    }
    fn raw(&self, i: u32) -> Vec4 {
        debug_assert!((i as usize) < self.0.len());
        // SAFETY: see the type; indices come from the model, which was built for this length
        unsafe { *self.0.get_unchecked(i as usize).get() }
    }
    fn put(&self, i: u32, v: Vec4) {
        debug_assert!((i as usize) < self.0.len());
        // SAFETY: as above
        unsafe { *self.0.get_unchecked(i as usize).get() = v }
    }
    pub fn get(&self, i: u32) -> Vec3 {
        self.raw(i).truncate()
    }
    pub fn set(&self, i: u32, v: Vec3) {
        self.put(i, v.extend(0.0));
    }
    fn load(&self, i: &[u32; LANES]) -> V {
        let half = |k: usize| f32x4::transpose(std::array::from_fn(|j| f32x4::from_array(self.raw(i[k + j]).to_array())));
        let ([ax, ay, az, _], [bx, by, bz, _]) = (half(0), half(4));
        V(join(ax, bx), join(ay, by), join(az, bz))
    }
    fn store(&self, i: &[u32; LANES], v: V) {
        let ([ax, bx], [ay, by], [az, bz]) = (split(v.0), split(v.1), split(v.2));
        for (k, h) in [[ax, ay, az, f32x4::ZERO], [bx, by, bz, f32x4::ZERO]].into_iter().enumerate() {
            for (j, r) in f32x4::transpose(h).into_iter().enumerate() {
                self.put(i[k * 4 + j], Vec4::from_array(r.to_array()));
            }
        }
    }
}
fn join(a: f32x4, b: f32x4) -> f32x8 {
    bytemuck::cast([a, b])
}
fn split(v: f32x8) -> [f32x4; 2] {
    bytemuck::cast(v)
}

/// Eight vectors.
#[derive(Clone, Copy)]
struct V(f32x8, f32x8, f32x8);
impl V {
    fn dot(self, o: V) -> f32x8 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: V) -> V {
        V(self.1 * o.2 - self.2 * o.1, self.2 * o.0 - self.0 * o.2, self.0 * o.1 - self.1 * o.0)
    }
}
impl std::ops::Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}
impl std::ops::Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}
impl std::ops::Mul<f32x8> for V {
    type Output = V;
    fn mul(self, k: f32x8) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Edge {
    pub v: [u32; 2],
    pub rest: f32,
    /// 1 / stiffness
    pub give: f32,
}
#[derive(Clone, Copy)]
pub(crate) struct Bend {
    /// the shared edge, then the corners opposite to it
    pub v: [u32; 4],
    pub k: [f32; 4],
    /// signed curvature at rest
    pub rest: f32,
    pub give: f32,
}
/// Time step and the time constants of the inner friction, divided by it.
#[derive(Clone, Copy)]
pub(crate) struct Rates {
    pub dt: f32,
    pub edge: f32,
    pub bend: f32,
}

struct Edges {
    v: [[u32; LANES]; 2],
    w: [f32x8; 2],
    rest: f32x8,
    /// correction per metre when it is too long, and when it is too short
    pull: f32x8,
    push: f32x8,
}
struct Bends {
    v: [[u32; LANES]; 4],
    k: [f32x8; 4],
    /// k times inverse mass
    w: [f32x8; 4],
    rest: f32x8,
    curved: bool,
    strength: f32x8,
}
/// Up to eight patches that are solved together.
pub(crate) struct Pack {
    pub patches: Range<usize>,
    edges: Vec<Edges>,
    bends: Vec<Bends>,
}
fn lanes(f: impl Fn(usize) -> f32) -> f32x8 {
    let a: [f32; LANES] = std::array::from_fn(f);
    a.into()
}
impl Pack {
    /// One list of constraints per lane. `spare`: eight elements that nothing else uses.
    pub fn new(patches: Range<usize>, edges: &[&[Edge]], bends: &[&[Bend]], inv_mass: &[f32], r: &Rates, spare: u32) -> Pack {
        let inv = 1.0 / (r.dt * r.dt);
        let w = |v: u32| inv_mass.get(v as usize).copied().unwrap_or(0.0);
        let rows = |n: usize| 0..n;
        let edges = rows(edges.iter().map(|e| e.len()).max().unwrap_or(0))
            .map(|row| {
                let at = |l: usize| edges.get(l).and_then(|e| e.get(row));
                // cloth gives way to being pushed together: it would fold finer than the mesh can show
                let strength = |l: usize, soft: f32| at(l).map_or(0.0, |e| 1.0 / ((1.0 + r.edge) * (w(e.v[0]) + w(e.v[1])) + e.give * inv * soft));
                Edges {
                    v: [0, 1].map(|k| std::array::from_fn(|l| at(l).map_or(spare + l as u32, |e| e.v[k]))),
                    w: [0, 1].map(|k| lanes(|l| at(l).map_or(0.0, |e| w(e.v[k])))),
                    rest: lanes(|l| at(l).map_or(0.0, |e| e.rest)),
                    pull: lanes(|l| strength(l, 1.0)),
                    push: lanes(|l| strength(l, 4.0)),
                }
            })
            .collect();
        let bends = rows(bends.iter().map(|b| b.len()).max().unwrap_or(0))
            .map(|row| {
                let at = |l: usize| bends.get(l).and_then(|e| e.get(row));
                Bends {
                    // a corner without weight must not be written: it may be one of the others
                    v: [0, 1, 2, 3].map(|k| std::array::from_fn(|l| at(l).filter(|b| b.k[k] != 0.0).map_or(spare + l as u32, |b| b.v[k]))),
                    k: [0, 1, 2, 3].map(|k| lanes(|l| at(l).map_or(0.0, |b| b.k[k]))),
                    w: [0, 1, 2, 3].map(|k| lanes(|l| at(l).map_or(0.0, |b| b.k[k] * w(b.v[k])))),
                    rest: lanes(|l| at(l).map_or(0.0, |b| b.rest)),
                    curved: (0..LANES).any(|l| at(l).is_some_and(|b| b.rest != 0.0)),
                    strength: lanes(|l| at(l).map_or(0.0, |b| {
                        let sum: f32 = (0..4).map(|k| w(b.v[k]) * b.k[k] * b.k[k]).sum();
                        1.0 / ((1.0 + r.bend) * sum + b.give * inv)
                    })),
                }
            })
            .collect();
        Pack { patches, edges, bends }
    }
    /// Constraints of any vertices, sorted so that those side by side have none in common.
    pub fn loose(edges: &[Edge], bends: &[Bend], inv_mass: &[f32], r: &Rates, spare: u32) -> Pack {
        fn sorted<T: Copy>(list: &[T], verts: impl Fn(&T) -> Vec<u32>) -> Vec<Vec<T>> {
            let mut rows: Vec<(Vec<T>, Vec<u32>)> = vec![];
            for c in list {
                let v = verts(c);
                let recent = rows.len().saturating_sub(64);
                match rows[recent..].iter_mut().find(|r| r.0.len() < LANES && !v.iter().any(|v| r.1.contains(v))) {
                    Some(r) => {
                        r.0.push(*c);
                        r.1.extend(v);
                    }
                    None => rows.push((vec![*c], v)),
                }
            }
            // from rows to lanes
            let mut out = vec![];
            for (r, _) in rows {
                out.push(r);
            }
            out
        }
        let mut all = Pack { patches: 0..0, edges: vec![], bends: vec![] };
        for row in sorted(edges, |e| e.v.to_vec()) {
            let l: Vec<&[Edge]> = row.chunks(1).collect();
            all.edges.append(&mut Pack::new(0..0, &l, &[], inv_mass, r, spare).edges);
        }
        for row in sorted(bends, |b| (0..4).filter(|k| b.k[*k] != 0.0).map(|k| b.v[k]).collect()) {
            let l: Vec<&[Bend]> = row.chunks(1).collect();
            all.bends.append(&mut Pack::new(0..0, &[], &l, inv_mass, r, spare).bends);
        }
        all
    }
    /// Once through all constraints, forwards or backwards.
    pub fn solve(&self, x: &Cells, prev: &Cells, r: &Rates, back: bool) {
        let (edge, bend) = (f32x8::splat(r.edge), f32x8::splat(r.bend));
        if back {
            self.edges.iter().rev().for_each(|e| e.solve(x, prev, edge));
            self.bends.iter().rev().for_each(|b| b.solve(x, prev, bend));
        } else {
            self.bends.iter().for_each(|b| b.solve(x, prev, bend));
            self.edges.iter().for_each(|e| e.solve(x, prev, edge));
        }
    }
}
const TINY: f32 = 1e-9;
impl Edges {
    #[inline]
    fn solve(&self, x: &Cells, prev: &Cells, friction: f32x8) {
        let [a, b] = &self.v;
        let (pa, pb) = (x.load(a), x.load(b));
        let d = pb - pa;
        let l = d.dot(d).sqrt().max(f32x8::splat(TINY));
        let n = d * (f32x8::ONE / l);
        let c = l - self.rest;
        let moving = n.dot((pb - prev.load(b)) - (pa - prev.load(a)));
        let k = (c + friction * moving) * c.simd_lt(f32x8::ZERO).select(self.push, self.pull);
        x.store(a, pa + n * (k * self.w[0]));
        x.store(b, pb - n * (k * self.w[1]));
    }
}
impl Bends {
    #[inline]
    fn solve(&self, x: &Cells, prev: &Cells, friction: f32x8) {
        let p: [V; 4] = std::array::from_fn(|i| x.load(&self.v[i]));
        let [k0, k1, k2, k3] = self.k;
        let mut c = p[0] * k0 + p[1] * k1 + p[2] * k2 + p[3] * k3;
        let q: [V; 4] = std::array::from_fn(|i| p[i] - prev.load(&self.v[i]));
        let moving = q[0] * k0 + q[1] * k1 + q[2] * k2 + q[3] * k3;
        if self.curved {
            let e = p[1] - p[0];
            let up = e.cross(p[2] - p[0]) - e.cross(p[3] - p[0]);
            let l = up.dot(up).sqrt().max(f32x8::splat(1e-20));
            c = c - up * (self.rest / l);
        }
        let k = (c + moving * friction) * self.strength;
        for i in 0..4 {
            x.store(&self.v[i], p[i] - k * self.w[i]);
        }
    }
}
