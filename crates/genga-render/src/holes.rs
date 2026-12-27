//! Holes in leaves, hair and lace. Where a material is certainly solid is found out once for the parts of a
//! triangle; ray-tracing hardware can keep that beside the triangle (an opacity micromap), and a shadow ray
//! that ends there need not ask the material. Everything else stays a question. Also certain holes: the
//! hardware would skip them without counting them, but a path may only go through so many of them
//! (`transparent_bounces`).

use crate::{lights::kv, shaders::{Cut, MaterialInfo}, sync::texture_box};
use genga_core::*;
use genga_kernel::{math::{V2, V3, V4, v2, v3, v4}, shade::{NoProbe, ShadeInput}, svm::{self, Programs, input}};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

/// The states a part can have, as the hardware wants them.
const SOLID: u8 = 1;
/// ask; a ray that only takes certain answers goes through
const ASK: u8 = 2;
/// Whole triangles in [`Holes::index`]: solid, ask.
pub(crate) const ALL_SOLID: i32 = -2;
pub(crate) const ALL_ASK: i32 = -3;

/// One triangle divided into 4^level parts, 2 bits each, in the order of [`place`].
pub(crate) struct Map {
    pub level: u32,
    pub states: Vec<u8>,
}
/// What the triangles of a mesh look like to a ray.
pub(crate) struct Holes {
    pub maps: Vec<Arc<Map>>,
    /// the map of each triangle, `ALL_SOLID` or `ALL_ASK`
    pub index: Vec<i32>,
}

impl Holes {
    pub fn is_like(&self, other: &Holes) -> bool {
        self.index == other.index && self.maps.len() == other.maps.len() && self.maps.iter().zip(&other.maps).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

/// Steps along the edge of a triangle when nothing says how fine a pattern is.
const STEPS: u32 = 512;
const MOST_STEPS: u32 = 4096;
/// the finest division: 65536 parts, 16 KB
const MOST_LEVEL: u32 = 8;
/// so many places are looked at for one picture; what is left over stays a question
const BUDGET: usize = 24 << 20;

/// Remembers what it found, as long as somebody asks for it.
#[derive(Default)]
pub(crate) struct Finder {
    turn: u64,
    maps: HashMap<u64, (u64, Option<Arc<Map>>)>,
    /// the mesh is held so that the addresses of its lists stay taken: its number is made from them
    meshes: HashMap<u64, (u64, Arc<RenderMesh>, Option<Arc<Holes>>)>,
}
/// Values at the corners of a triangle that a pattern may depend on.
#[derive(Clone, Copy)]
struct Corners {
    uv: [V2; 3],
    color: [V4; 3],
    /// 0..1 in the box of the mesh, and in metres
    place: [V3; 3],
    at: [V3; 3],
}

impl Finder {
    /// Start of a new picture.
    pub fn next(&mut self) {
        let turn = self.turn;
        self.maps.retain(|_, m| m.0 + 50 > turn);
        self.meshes.retain(|_, m| m.0 == turn);
        self.turn += 1;
    }
    /// Two lists of materials with the same number have the same holes.
    pub fn kinds(slots: &[&MaterialInfo]) -> u64 {
        slots.iter().fold(slots.len() as u64, |k, m| hash(k, &[m.cut.map_or(m.shadow.is_some() as u64, |c| c.key), m.backface_culling as u64, (m.emission > 0.0 || m.volume.is_some()) as u64]))
    }
    /// `slots`: the materials of an instance. `None`: nothing in this mesh is certain, or it is not worth it.
    pub fn find(&mut self, programs: &Programs, mesh: &Arc<RenderMesh>, slots: &[&MaterialInfo], moves: bool) -> Option<Arc<Holes>> {
        // a lamp asks its own surface; a medium has to know when a ray comes in
        if slots.iter().any(|m| m.emission > 0.0 || m.volume.is_some()) || !slots.iter().any(|m| m.cut.is_some()) {
            return None;
        }
        let by_place = slots.iter().filter_map(|m| m.cut).any(|c| c.inputs & (1 << input::GENERATED | 1 << input::OBJECT_POSITION) != 0);
        if by_place && moves {
            // they would be others in every picture
            return None;
        }
        let name = hash(Self::kinds(slots), &[mesh.topology, mesh.uvs.id() as u64, mesh.tri_material.id() as u64, mesh.colors.id() as u64, if by_place { mesh.positions.id() as u64 } else { 0 }]);
        let turn = self.turn;
        if let Some(m) = self.meshes.get_mut(&name) {
            m.0 = turn;
            return m.2.clone();
        }
        let holes = self.look(programs, mesh, slots).map(Arc::new);
        self.meshes.insert(name, (turn, mesh.clone(), holes.clone()));
        holes
    }
    fn look(&mut self, programs: &Programs, mesh: &RenderMesh, slots: &[&MaterialInfo]) -> Option<Holes> {
        let (lo, size) = texture_box(mesh);
        let corners = |t: usize| {
            let i = mesh.indices[t].map(|i| i as usize);
            let at = i.map(|i| mesh.positions[i]);
            Corners {
                uv: i.map(|i| mesh.uvs.get(i).map_or(v2(0.0, 0.0), |u| v2(u.x, u.y))),
                color: i.map(|i| mesh.colors.get(i).map_or(v4(1.0, 1.0, 1.0, 1.0), |c| v4(c[0], c[1], c[2], c[3]))),
                place: at.map(|p| kv((p - lo) / size)),
                at: at.map(|p| v3(p.x, p.y, p.z)),
            }
        };
        // ---- which triangles are alike
        let mut wanted: HashMap<u64, i32> = HashMap::new();
        let mut maps: Vec<(u64, usize, u32)> = vec![];
        let mut index = Vec::with_capacity(mesh.tri_count());
        let mut spent = 0;
        for t in 0..mesh.tri_count() {
            let slot = (*mesh.tri_material.get(t).unwrap_or(&0) as usize).min(slots.len() - 1);
            let m = slots[slot];
            // a side that is not there from behind is never certain
            let Some(cut) = m.cut.filter(|_| !m.backface_culling) else {
                index.push(if m.shadow.is_none() && !m.backface_culling { ALL_SOLID } else { ALL_ASK });
                continue;
            };
            let c = corners(t);
            let key = c.key(&cut);
            let n = match wanted.get(&key) {
                Some(n) => *n,
                None => {
                    let steps = c.steps(&cut);
                    let known = self.maps.contains_key(&key);
                    let cost = if known { 0 } else { (steps as usize).pow(2) / 2 };
                    let n = if steps > MOST_STEPS || spent + cost > BUDGET {
                        ALL_ASK
                    } else {
                        spent += cost;
                        maps.push((key, t, steps));
                        maps.len() as i32 - 1
                    };
                    wanted.insert(key, n);
                    n
                }
            };
            index.push(n);
        }
        // ---- look at them
        let turn = self.turn;
        let run = Host(*programs);
        for (key, t, steps) in &maps {
            let m = slots[(mesh.tri_material.get(*t).copied().unwrap_or(0) as usize).min(slots.len() - 1)];
            self.maps.entry(*key).or_insert_with(|| (turn, corners(*t).look(&run, m.shadow.unwrap_or(0), *steps).map(Arc::new))).0 = turn;
        }
        // triangles without any certain part need no map
        let mut kept = vec![];
        let number: Vec<i32> = maps
            .iter()
            .map(|(key, ..)| match &self.maps[key].1 {
                Some(m) => {
                    kept.push(m.clone());
                    kept.len() as i32 - 1
                }
                None => ALL_ASK,
            })
            .collect();
        if kept.is_empty() {
            return None;
        }
        index.iter_mut().filter(|i| **i >= 0).for_each(|i| *i = number[*i as usize]);
        Some(Holes { maps: kept, index })
    }
}

struct Host(Programs);
unsafe impl Sync for Host {}

impl Corners {
    fn key(&self, cut: &Cut) -> u64 {
        let mut k = cut.key;
        let mut add = |used: u32, v: &[f32]| {
            if cut.inputs & used as u64 != 0 {
                k = v.iter().fold(k, |k, v| hash(k, &[v.to_bits() as u64]));
            }
        };
        for i in 0..3 {
            add(1 << input::UV, &[self.uv[i].x, self.uv[i].y]);
            add(1 << input::COLOR | 1 << input::COLOR_ALPHA, &[self.color[i].x, self.color[i].y, self.color[i].z, self.color[i].w]);
            add(1 << input::GENERATED, &[self.place[i].x, self.place[i].y, self.place[i].z]);
            add(1 << input::OBJECT_POSITION, &[self.at[i].x, self.at[i].y, self.at[i].z]);
        }
        k
    }
    /// Places along an edge, a power of two: every pixel of a picture is met.
    fn steps(&self, cut: &Cut) -> u32 {
        if cut.texels == 0 {
            return STEPS;
        }
        let longest = |p: [V3; 3]| (0..3).map(|i| (p[i] - p[(i + 1) % 3]).length()).fold(0.0, f32::max);
        let has = |i: u32| cut.inputs & 1 << i != 0;
        let mut l = 0.0f32;
        if has(input::UV) {
            l = l.max(longest(self.uv.map(|u| v3(u.x, u.y, 0.0))));
        }
        if has(input::GENERATED) {
            l = l.max(longest(self.place));
        }
        if has(input::OBJECT_POSITION) {
            l = l.max(longest(self.at));
        }
        // something between the place and the picture may make it smaller
        let steps = l * cut.texels as f32 * if cut.is_plain { 1.0 } else { 4.0 };
        if steps < MOST_STEPS as f32 { (steps.ceil() as u32).max(16).next_power_of_two() } else { MOST_STEPS + 1 }
    }
    /// `None`: no part is certain.
    fn look(&self, run: &Host, start: u32, steps: u32) -> Option<Map> {
        let n = steps as usize;
        let level = (steps.ilog2() - 2).min(MOST_LEVEL);
        let step = n >> level;
        // ---- where is all of it there
        let mut seen = vec![false; (n + 1) * (n + 1)];
        seen.par_chunks_mut(n + 1).enumerate().for_each(|(j, row)| {
            let run = &run.0;
            for (i, out) in row[..=n - j].iter_mut().enumerate() {
                let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
                let w = 1.0 - u - v;
                let mix = |p: &[V3; 3]| p[0] * w + p[1] * u + p[2] * v;
                let s = ShadeInput {
                    uv: self.uv[0] * w + self.uv[1] * u + self.uv[2] * v,
                    color: self.color[0] * w + self.color[1] * u + self.color[2] * v,
                    generated: mix(&self.place),
                    object_position: mix(&self.at),
                    barycentric: v2(u, v),
                    ..ShadeInput::NEUTRAL
                };
                let t = unsafe { svm::transmittance(run, start, &s, &NoProbe) };
                *out = t.x.max(t.y).max(t.z) <= 0.0001;
            }
        });
        // ---- a part is what all places in it say
        let parts = 1usize << level;
        let rows: Vec<Vec<(u32, u8)>> = (0..parts)
            .into_par_iter()
            .map(|y| {
                let mut out = Vec::with_capacity(2 * (parts - y));
                for x in 0..parts - y {
                    for upper in [false, true] {
                        if upper && x + y + 2 > parts {
                            continue;
                        }
                        let mut all = true;
                        for b in 0..=step {
                            for a in 0..=step - b {
                                let (i, j) = if upper { ((x + 1) * step - a, (y + 1) * step - b) } else { (x * step + a, y * step + b) };
                                all &= seen[j * (n + 1) + i];
                            }
                        }
                        out.push((place(x as u32, y as u32, upper, level), if all { SOLID } else { ASK }));
                    }
                }
                out
            })
            .collect();
        let mut states = vec![0u8; (1usize << (2 * level)).div_ceil(4)];
        let mut certain = false;
        for (k, s) in rows.into_iter().flatten() {
            certain |= s != ASK;
            states[k as usize / 4] |= s << (k % 4 * 2);
        }
        certain.then_some(Map { level, states })
    }
}

/// Number of a part: the hardware goes along a curve through the triangle. `x` and `y` count along the edges
/// to the second and the third corner; `upper`: the one that stands on its head beyond (x, y).
pub(crate) fn place(x: u32, y: u32, upper: bool, level: u32) -> u32 {
    // In every division the four parts are: first corner, middle, second corner, third corner. The middle one
    // is turned around, and so are the ones inside it.
    let all = (1u32 << level) - 1;
    let z = (all - x - y - upper as u32) & all;
    let low = !(x ^ z) & all;
    let t = (x ^ y) & low;
    let mut f = t;
    f ^= f >> 1;
    f ^= f >> 2;
    f ^= f >> 4;
    f ^= f >> 8;
    let high = ((f ^ x) & !low) | t;
    let spread = |mut v: u32| {
        v = (v | v << 8) & 0x00ff_00ff;
        v = (v | v << 4) & 0x0f0f_0f0f;
        v = (v | v << 2) & 0x3333_3333;
        (v | v << 1) & 0x5555_5555
    };
    spread(low) | spread(high) << 1
}

fn hash(k: u64, v: &[u64]) -> u64 {
    v.iter().fold(k, |k, v| (k ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29) ^ v >> 7)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Every part has its own number, and parts that follow each other touch.
    #[test]
    fn a_curve_through_the_parts_of_a_triangle() {
        for level in 0..=5 {
            let n = 1u32 << level;
            let mut at = vec![None; 1 << (2 * level)];
            for y in 0..n {
                for x in 0..n - y {
                    for upper in [false, true] {
                        if upper && x + y + 2 > n {
                            continue;
                        }
                        let k = place(x, y, upper, level) as usize;
                        let c = if upper { [(x + 1, y), (x, y + 1), (x + 1, y + 1)] } else { [(x, y), (x + 1, y), (x, y + 1)] };
                        assert!(at[k].replace(c).is_none(), "level {level}: {k} twice");
                    }
                }
            }
            let at: Vec<_> = at.into_iter().map(|c| c.expect("every number is used")).collect();
            for w in at.windows(2) {
                assert!(w[0].iter().any(|c| w[1].contains(c)), "level {level}: {w:?}");
            }
        }
    }
}
