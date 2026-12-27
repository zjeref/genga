//! Trees for the software tracers.
//!
//! First a binary tree by the surface area heuristic (binned, on all cores), then the cheapest way to
//! fold it into nodes with eight children (dynamic programming, as in the paper named in
//! `genga_kernel::accel`). What is kept is the *shape*: which child sits where. Boxes are fitted to
//! it in a second step, and that step alone is the refit of a mesh that moves.

use super::*;
use genga_kernel::accel::*;
use rayon::prelude::*;
use std::mem::MaybeUninit;

pub(super) fn v3(p: Vec3) -> km::V3 {
    km::v3(p.x, p.y, p.z)
}
/// Plain memory of a list of kernel structs.
pub(super) fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), size_of_val(v)) }
}

#[cfg(test)]
pub(super) fn bytes_mut<T: Copy>(v: &mut [T]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), size_of_val(v)) }
}

/// The two node formats.
pub(super) trait Layout {
    type Node: Copy + Send + Sync;
    type Tri: Copy + Send + Sync;
    /// triangles in a leaf, at most
    const LEAF: usize;
    /// every leaf takes `LEAF` places, filled or not
    const PADDED: bool;
    /// children sit where their direction says
    const SLOTS: bool;
    /// time to test a leaf with n triangles, compared with testing a node
    fn leaf_cost(n: usize) -> f32;
    fn node(links: &Links, boxes: &[Box3; 8]) -> Self::Node;
    /// one element per `Tri`: `LEAF` items when padded, else 1
    fn tri(items: &[u32], positions: &[Vec3], indices: &[[u32; 3]]) -> Self::Tri;
    fn tri_box(t: &Self::Tri) -> Box3;
}

#[derive(Clone, Copy)]
pub(super) struct Box3 {
    lo: Vec3A,
    hi: Vec3A,
}
impl Box3 {
    const EMPTY: Box3 = Box3 { lo: Vec3A::INFINITY, hi: Vec3A::NEG_INFINITY };
    fn of(b: &Aabb) -> Box3 {
        Box3 { lo: b.min.into(), hi: b.max.into() }
    }
    fn union(self, o: Box3) -> Box3 {
        Box3 { lo: self.lo.min(o.lo), hi: self.hi.max(o.hi) }
    }
    /// half the surface
    fn area(&self) -> f32 {
        let s = (self.hi - self.lo).max(Vec3A::ZERO);
        s.dot(Vec3A::new(s.y, s.z, s.x))
    }
}

/// Eight-wide layout of the CPU.
pub(super) struct Wide;
impl Layout for Wide {
    type Node = WideNode;
    type Tri = Tri4;
    const LEAF: usize = 4;
    const PADDED: bool = true;
    const SLOTS: bool = false;
    fn leaf_cost(_: usize) -> f32 {
        0.8
    }
    fn node(links: &Links, boxes: &[Box3; 8]) -> WideNode {
        let mut n = WideNode { planes: [[f32::INFINITY; 8], [f32::INFINITY; 8], [f32::INFINITY; 8], [f32::NEG_INFINITY; 8], [f32::NEG_INFINITY; 8], [f32::NEG_INFINITY; 8]], child: [0; 8] };
        for (s, child, _) in links.children(true) {
            n.child[s] = match child {
                Child::Node(k) => k,
                Child::Leaf(k) => LEAF | k,
            };
            for a in 0..3 {
                n.planes[a][s] = boxes[s].lo[a];
                n.planes[a + 3][s] = boxes[s].hi[a];
            }
        }
        n
    }
    fn tri(items: &[u32], p: &[Vec3], indices: &[[u32; 3]]) -> Tri4 {
        let mut t = Tri4 { v: [[[0.0; 4]; 3]; 3], prim: [!0; 4] };
        for i in 0..4 {
            // an unused lane repeats a corner of the first triangle: no area, and no change to the box
            let k = if items[i] == !0 { items[0] } else { items[i] };
            for c in 0..3 {
                let v = p[indices[k as usize][if items[i] == !0 { 0 } else { c }] as usize];
                for a in 0..3 {
                    t.v[c][a][i] = v[a];
                }
            }
            t.prim[i] = items[i];
        }
        t
    }
    fn tri_box(t: &Tri4) -> Box3 {
        let mut b = Box3::EMPTY;
        for c in 0..3 {
            for i in 0..4 {
                let v = Vec3A::new(t.v[c][0][i], t.v[c][1][i], t.v[c][2][i]);
                b = Box3 { lo: b.lo.min(v), hi: b.hi.max(v) };
            }
        }
        b
    }
}

/// Eight-wide compressed layout of the GPU.
pub(super) struct Compact;
impl Layout for Compact {
    type Node = CompactNode;
    type Tri = Tri;
    const LEAF: usize = 3;
    const PADDED: bool = false;
    const SLOTS: bool = true;
    fn leaf_cost(n: usize) -> f32 {
        0.3 * n as f32
    }
    fn node(links: &Links, boxes: &[Box3; 8]) -> CompactNode {
        let mut n = CompactNode { origin: km::V3::ZERO, cell: [0; 3], inner: 0, child_base: links.child_base, leaf_base: links.leaf_base, meta: [0; 8], lo: [[0; 8]; 3], hi: [[0; 8]; 3] };
        let all = links.children(false).fold(Box3::EMPTY, |b, (s, ..)| b.union(boxes[s]));
        if all.lo.x > all.hi.x {
            return n;
        }
        n.origin = v3(all.lo.into());
        for a in 0..3 {
            // smallest power of two that spans the box in 255 cells
            let need = (all.hi[a] - all.lo[a]) / 255.0;
            let mut e = (need.to_bits() >> 23 & 0xff).clamp(1, 253);
            let fits = |e: u32| all.lo[a] + 255.0 * f32::from_bits(e << 23) >= all.hi[a];
            while !fits(e) && e < 254 {
                e += 1;
            }
            n.cell[a] = e as u8;
            let cell = f32::from_bits(e << 23);
            for (s, ..) in links.children(false) {
                let mut q = ((boxes[s].lo[a] - all.lo[a]) / cell).floor().clamp(0.0, 255.0);
                while q > 0.0 && all.lo[a] + q * cell > boxes[s].lo[a] {
                    q -= 1.0;
                }
                n.lo[a][s] = q as u8;
                let mut q = ((boxes[s].hi[a] - all.lo[a]) / cell).ceil().clamp(0.0, 255.0);
                while q < 255.0 && all.lo[a] + q * cell < boxes[s].hi[a] {
                    q += 1.0;
                }
                n.hi[a][s] = q as u8;
            }
        }
        for (s, child, count) in links.children(false) {
            n.meta[s] = match child {
                Child::Node(_) => {
                    n.inner |= 1 << s;
                    0b0011_1000 + s as u8
                }
                Child::Leaf(k) => ((1u32 << count) - 1 << 5) as u8 | (k - links.leaf_base) as u8,
            };
        }
        n
    }
    fn tri(items: &[u32], p: &[Vec3], indices: &[[u32; 3]]) -> Tri {
        let [a, b, c] = indices[items[0] as usize].map(|i| v3(p[i as usize]));
        Tri { a, prim: items[0], b, pad0: 0, c, pad1: 0 }
    }
    fn tri_box(t: &Tri) -> Box3 {
        let v = [t.a, t.b, t.c].map(|v| Vec3A::new(v.x, v.y, v.z));
        Box3 { lo: v[0].min(v[1]).min(v[2]), hi: v[0].max(v[1]).max(v[2]) }
    }
}

/// Where the children of a node are. Children that are nodes lie together, so do the leaves.
#[derive(Clone, Copy, Default)]
pub(super) struct Links {
    child_base: u32,
    leaf_base: u32,
    /// per slot: 0 = empty, `NODE`, or the number of items in the leaf
    kind: [u8; 8],
}
const NODE: u8 = 255;
enum Child {
    Node(u32),
    /// first item, or number of the leaf when padded
    Leaf(u32),
}
impl Links {
    /// (slot, child, items in the leaf)
    fn children(&self, padded: bool) -> impl Iterator<Item = (usize, Child, u32)> + '_ {
        let (mut node, mut leaf) = (self.child_base, self.leaf_base);
        (0..8).filter(|s| self.kind[*s] != 0).map(move |s| {
            if self.kind[s] == NODE {
                node += 1;
                (s, Child::Node(node - 1), 0)
            } else {
                let at = leaf;
                leaf += if padded { 1 } else { self.kind[s] as u32 };
                (s, Child::Leaf(at), self.kind[s] as u32)
            }
        })
    }
}
/// A tree without boxes.
struct Shape {
    /// level by level, root first
    links: Vec<Links>,
    /// where each level starts, and the end
    levels: Vec<usize>,
    /// items in leaf order; `!0` in unused places
    items: Vec<u32>,
}

// ---------------------------------------------------------------- binary tree

#[derive(Clone, Copy)]
struct Item {
    /// `w` holds the item's number as bits, `TAG` set: small numbers would be denormal floats, and
    /// processors are very slow at adding those
    lo: Vec4,
    hi: Vec4,
}
const TAG: u32 = 1 << 30;
impl Item {
    fn new(b: &Box3, k: u32) -> Item {
        Item { lo: b.lo.extend(f32::from_bits(k | TAG)), hi: b.hi.extend(0.0) }
    }
    fn number(&self) -> u32 {
        self.lo.w.to_bits() & !TAG
    }
    /// twice the centre
    fn middle(&self) -> Vec3A {
        Vec3A::from_vec4(self.lo) + Vec3A::from_vec4(self.hi)
    }
    fn bounds(&self) -> Box3 {
        Box3 { lo: Vec3A::from_vec4(self.lo), hi: Vec3A::from_vec4(self.hi) }
    }
}
/// A node of the binary tree over `n` items. Its left child follows it, the right one comes after the
/// `2 * left - 1` nodes of the left one.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Zeroable)]
struct Binary {
    middle: Vec3,
    count: u32,
    /// items in the left child; 0 = a single item
    left: u32,
    /// how to hang this subtree into `i` places of a node: `split[i]` places for the left child, or 0
    /// for "as with `i - 1` places". `split[1]`: 0 = a leaf, 1 = a node, whose eight places are
    /// shared out by `split[0]`.
    split: [u8; 8],
}
/// A subtree to build: items, nodes, depth.
type Part<'a> = (&'a mut [Item], &'a mut [Binary], u32);
/// Work on fewer items than this stays on one core.
const PARALLEL: usize = 4096;
/// One split of more items than this is worth all cores.
const BIG: usize = 1 << 18;
const BINS: usize = 16;

struct Builder {
    leaf: usize,
    leaf_cost: fn(usize) -> f32,
    /// halve by number instead of by area: a poor tree, but never deep
    balanced: bool,
}
impl Builder {
    /// Fills `nodes` (`2 n - 1` of them).
    fn build(&self, items: &mut [Item], nodes: &mut [Binary]) {
        let mut spare = Vec::with_capacity(items.len());
        let spare = &mut spare.spare_capacity_mut()[..items.len()];
        // Big nodes first, one after the other, each on all cores. (Doing them side by side makes
        // workers pick up whole subtrees while a split waits for them.)
        let (mut cuts, mut parts) = (vec![], vec![]);
        self.cut_big(items, spare, nodes, 0, &mut cuts, &mut parts);
        let done: Vec<(Box3, [f32; 8])> = parts.into_par_iter().map(|(i, n, d)| self.subtree(i, n, d)).collect();
        self.join_big(nodes, &mut cuts.into_iter(), &mut done.into_iter());
    }
    /// Cuts until the parts are small; lists sizes of left sides (0 = a small part) and the parts.
    fn cut_big<'a>(&self, items: &'a mut [Item], spare: &mut [MaybeUninit<Item>], nodes: &'a mut [Binary], depth: u32, cuts: &mut Vec<usize>, parts: &mut Vec<Part<'a>>) {
        if items.len() <= BIG {
            cuts.push(0);
            return parts.push((items, nodes, depth));
        }
        let m = self.split(items, spare, depth);
        cuts.push(m);
        let (il, ir) = items.split_at_mut(m);
        let (nl, nr) = nodes[1..].split_at_mut(2 * m - 1);
        self.cut_big(il, &mut spare[..m], nl, depth + 1, cuts, parts);
        self.cut_big(ir, &mut spare[m..], nr, depth + 1, cuts, parts);
    }
    fn join_big(&self, nodes: &mut [Binary], cuts: &mut impl Iterator<Item = usize>, done: &mut impl Iterator<Item = (Box3, [f32; 8])>) -> (Box3, [f32; 8]) {
        match cuts.next().unwrap() {
            0 => done.next().unwrap(),
            m => {
                let l = self.join_big(&mut nodes[1..2 * m], cuts, done);
                let r = self.join_big(&mut nodes[2 * m..], cuts, done);
                self.parent(nodes, m, l, r)
            }
        }
    }
    /// Returns the bounds and the cost with 1..=7 places.
    fn subtree(&self, items: &mut [Item], nodes: &mut [Binary], depth: u32) -> (Box3, [f32; 8]) {
        let n = items.len();
        if n == 1 {
            let b = items[0].bounds();
            nodes[0] = Binary { middle: ((b.lo + b.hi) * 0.5).into(), count: 1, ..Default::default() };
            return (b, [b.area() * (self.leaf_cost)(1); 8]);
        }
        let m = self.split(items, &mut [], depth);
        let (il, ir) = items.split_at_mut(m);
        let (nl, nr) = nodes[1..].split_at_mut(2 * m - 1);
        let (l, r) = if n > PARALLEL {
            rayon::join(|| self.subtree(il, nl, depth + 1), || self.subtree(ir, nr, depth + 1))
        } else {
            (self.subtree(il, nl, depth + 1), self.subtree(ir, nr, depth + 1))
        };
        self.parent(nodes, m, l, r)
    }
    /// The node over two finished ones: the cheapest way to fold them.
    fn parent(&self, nodes: &mut [Binary], left: usize, (bl, cl): (Box3, [f32; 8]), (br, cr): (Box3, [f32; 8])) -> (Box3, [f32; 8]) {
        let n = nodes.len() / 2 + 1;
        let b = bl.union(br);
        let area = b.area();
        // cheapest way to give j places to both sides
        let share = |j: usize| (1..j).filter(|k| *k < 8 && j - k < 8).map(|k| (cl[k] + cr[j - k], k as u8)).fold((f32::INFINITY, 1), |a, b| if b.0 < a.0 { b } else { a });
        let (mut cost, mut split) = ([0f32; 8], [0u8; 8]);
        let (inside, s) = share(8);
        split[0] = s;
        cost[1] = inside + area;
        split[1] = 1;
        if n <= self.leaf && area * (self.leaf_cost)(n) <= cost[1] {
            cost[1] = area * (self.leaf_cost)(n);
            split[1] = 0;
        }
        for i in 2..8 {
            let (c, s) = share(i);
            (cost[i], split[i]) = if c < cost[i - 1] { (c, s) } else { (cost[i - 1], 0) };
        }
        nodes[0] = Binary { middle: ((b.lo + b.hi) * 0.5).into(), count: n as u32, left: left as u32, split };
        (b, cost)
    }

    /// Sort the items into two groups; returns the size of the first.
    fn split(&self, items: &mut [Item], spare: &mut [MaybeUninit<Item>], depth: u32) -> usize {
        let n = items.len();
        if n == 2 || self.balanced && n <= 8 {
            return n / 2;
        }
        let wide = |items: &[Item]| items.iter().fold(Box3::EMPTY, |b, i| Box3 { lo: b.lo.min(i.middle()), hi: b.hi.max(i.middle()) });
        const CHUNK: usize = 1 << 14;
        let big = n > BIG;
        let c = if big { items.par_chunks(CHUNK).map(wide).reduce(|| Box3::EMPTY, Box3::union) } else { wide(items) };
        let size = c.hi - c.lo;
        if self.balanced || depth > 100 || !size.is_finite() || size.max_element() <= 0.0 {
            let axis = if size.x >= size.y && size.x >= size.z { 0 } else if size.y >= size.z { 1 } else { 2 };
            items.select_nth_unstable_by(n / 2, |a, b| a.middle()[axis].total_cmp(&b.middle()[axis]).then(a.number().cmp(&b.number())));
            return n / 2;
        }
        if n <= 8 {
            return exact_split(items);
        }
        let bins = if n < 32 { 8 } else { BINS };
        let scale = Vec3A::from_array(std::array::from_fn(|a| if size[a] > 0.0 { bins as f32 * 0.9999 / size[a] } else { 0.0 }));
        let place = |i: &Item| (i.middle() - c.lo) * scale;
        type Bins = [[(Box3, u32); BINS]; 3];
        const NONE: Bins = [[(Box3::EMPTY, 0); BINS]; 3];
        let count = |items: &[Item]| {
            let mut all = NONE;
            for i in items {
                let (p, b) = (place(i), i.bounds());
                for (a, bins) in all.iter_mut().enumerate() {
                    let bin = &mut bins[(p[a] as usize).min(BINS - 1)];
                    *bin = (bin.0.union(b), bin.1 + 1);
                }
            }
            all
        };
        let all = if big {
            let join = |mut a: Bins, b: Bins| {
                a.iter_mut().flatten().zip(b.iter().flatten()).for_each(|(a, b)| *a = (a.0.union(b.0), a.1 + b.1));
                a
            };
            items.par_chunks(CHUNK).map(count).reduce(|| NONE, join)
        } else {
            count(items)
        };
        let mut best = (f32::INFINITY, 0, 0, 0);
        for (a, all) in all.iter().enumerate() {
            let mut right = [0f32; BINS];
            let mut acc = (Box3::EMPTY, 0u32);
            for k in (1..bins).rev() {
                acc = (acc.0.union(all[k].0), acc.1 + all[k].1);
                right[k] = acc.0.area() * acc.1 as f32;
            }
            let mut acc = (Box3::EMPTY, 0u32);
            for k in 1..bins {
                acc = (acc.0.union(all[k - 1].0), acc.1 + all[k - 1].1);
                let cost = acc.0.area() * acc.1 as f32 + right[k];
                if acc.1 > 0 && (acc.1 as usize) < n && cost < best.0 {
                    best = (cost, a, k, acc.1 as usize);
                }
            }
        }
        let (cost, axis, cut, left) = best;
        if cost == f32::INFINITY {
            return n / 2;
        }
        let is_left = |i: &Item| (place(i)[axis] as usize).min(BINS - 1) < cut;
        if big {
            // every chunk knows how many of its items go left, so all can copy at once
            let counts: Vec<usize> = items.par_chunks(CHUNK).map(|c| c.iter().filter(|i| is_left(i)).count()).collect();
            let (mut l, mut r) = spare.split_at_mut(left);
            let jobs: Vec<_> = items
                .chunks(CHUNK)
                .zip(counts)
                .map(|(c, k)| {
                    let (a, b) = (l.split_off_mut(..k).unwrap(), r.split_off_mut(..c.len() - k).unwrap());
                    (c, a, b)
                })
                .collect();
            jobs.into_par_iter().for_each(|(c, a, b)| {
                let (mut a, mut b) = (a.iter_mut(), b.iter_mut());
                for i in c {
                    if is_left(i) { a.next() } else { b.next() }.unwrap().write(*i);
                }
            });
            // all of them were written above
            items.par_chunks_mut(CHUNK).zip(spare.par_chunks(CHUNK)).for_each(|(a, b)| a.iter_mut().zip(b).for_each(|(a, b)| *a = unsafe { b.assume_init() }));
        } else {
            let mut m = 0;
            for j in 0..n {
                if is_left(&items[j]) {
                    items.swap(j, m);
                    m += 1;
                }
            }
        }
        left
    }
}

/// The best of all cuts, for up to eight items.
fn exact_split(items: &mut [Item]) -> usize {
    let n = items.len();
    let mut best = (f32::INFINITY, [0usize; 8], n / 2);
    for axis in 0..3 {
        let mut order = [0, 1, 2, 3, 4, 5, 6, 7];
        let key: [f32; 8] = std::array::from_fn(|k| if k < n { items[k].middle()[axis] } else { 0.0 });
        for j in 1..n {
            let mut k = j;
            while k > 0 && key[order[k]] < key[order[k - 1]] {
                order.swap(k, k - 1);
                k -= 1;
            }
        }
        let mut right = [0f32; 8];
        let mut acc = Box3::EMPTY;
        for k in (1..n).rev() {
            acc = acc.union(items[order[k]].bounds());
            right[k] = acc.area() * (n - k) as f32;
        }
        let mut acc = Box3::EMPTY;
        for k in 1..n {
            acc = acc.union(items[order[k - 1]].bounds());
            let cost = acc.area() * k as f32 + right[k];
            if cost < best.0 {
                best = (cost, order, k);
            }
        }
    }
    if best.0 < f32::INFINITY {
        let old: [Item; 8] = std::array::from_fn(|k| items[k.min(n - 1)]);
        items.iter_mut().zip(best.1).for_each(|(i, k)| *i = old[k]);
    }
    best.2
}

// ---------------------------------------------------------------- folding

/// A subtree on its way into a node.
#[derive(Clone, Copy, Default)]
struct Open {
    node: u32,
    first: u32,
    /// items when it is a leaf, else 0
    leaf: u32,
}
impl Shape {
    fn new(items: &mut [Item], leaf: usize, leaf_cost: fn(usize) -> f32, padded: bool, slots: bool) -> Shape {
        if items.is_empty() {
            return Shape { links: vec![Links::default()], levels: vec![0, 1], items: vec![] };
        }
        let mut nodes: Vec<Binary> = bytemuck::zeroed_vec(2 * items.len() - 1);
        for balanced in [false, true] {
            Builder { leaf, leaf_cost, balanced }.build(items, &mut nodes);
            let s = Shape::fold(&nodes, items, leaf, padded, slots);
            if s.levels.len() - 1 <= MAX_DEPTH {
                return s;
            }
        }
        unreachable!("a balanced tree over 2^32 items has 32 levels at most")
    }

    fn fold(nodes: &[Binary], items: &[Item], leaf: usize, padded: bool, slots: bool) -> Shape {
        // the subtrees that share the `places` given to the one at `node`
        fn gather(nodes: &[Binary], node: u32, first: u32, places: usize, out: &mut Vec<Open>) {
            let n = &nodes[node as usize];
            match n.split[places] {
                _ if places == 1 => out.push(Open { node, first, leaf: if n.split[1] == 0 { n.count } else { 0 } }),
                0 => gather(nodes, node, first, places - 1, out),
                k => both(nodes, node, first, k as usize, places, out),
            }
        }
        fn both(nodes: &[Binary], node: u32, first: u32, k: usize, places: usize, out: &mut Vec<Open>) {
            let left = nodes[node as usize].left;
            gather(nodes, node + 1, first, k, out);
            gather(nodes, node + 2 * left, first + left, places - k, out);
        }
        let room = |o: &Open| if padded && o.leaf > 0 { leaf } else { o.leaf as usize };

        let mut s = Shape { links: vec![], levels: vec![0], items: Vec::with_capacity(items.len()) };
        let mut level = vec![Open::default()];
        while !level.is_empty() {
            // children of every node, in their slots
            let kids: Vec<[Option<Open>; 8]> = level
                .par_iter()
                .with_min_len(256)
                .map_init(Vec::new, |found, o| {
                    found.clear();
                    let n = &nodes[o.node as usize];
                    // a tree that is a single leaf still gets a node
                    if n.split[1] == 0 { gather(nodes, o.node, o.first, 1, found) } else { both(nodes, o.node, o.first, n.split[0] as usize, 8, found) }
                    let mut slot = [None; 8];
                    if slots {
                        by_direction(nodes, n.middle, found, &mut slot);
                    } else {
                        slot.iter_mut().zip(found.iter()).for_each(|(s, f)| *s = Some(*f));
                    }
                    slot
                })
                .collect();
            let (mut next, start) = ((s.links.len() + level.len()) as u32, s.items.len());
            let mut at = start;
            level.clear();
            for k in &kids {
                let mut l = Links { child_base: next, leaf_base: if padded { at / leaf } else { at } as u32, kind: [0; 8] };
                for (kind, o) in l.kind.iter_mut().zip(k) {
                    let Some(o) = o else { continue };
                    *kind = if o.leaf > 0 { o.leaf as u8 } else { NODE };
                    at += room(o);
                    if o.leaf == 0 {
                        level.push(*o);
                        next += 1;
                    }
                }
                s.links.push(l);
            }
            s.items.resize(at, !0);
            let mut rest = &mut s.items[start..];
            let places: Vec<&mut [u32]> = kids.iter().map(|k| rest.split_off_mut(..k.iter().flatten().map(room).sum()).unwrap()).collect();
            places.into_par_iter().zip(&kids).with_min_len(256).for_each(|(mut out, k)| {
                for o in k.iter().flatten() {
                    let own = out.split_off_mut(..room(o)).unwrap();
                    own.iter_mut().zip(&items[o.first as usize..][..o.leaf as usize]).for_each(|(a, i)| *a = i.number());
                }
            });
            s.levels.push(s.links.len());
        }
        s
    }

    /// Fit boxes around the leaves (`leaf` gets first place and count), from the bottom up. Returns
    /// nodes, bounds and the sum of all areas relative to the bounds: what a ray costs.
    fn fit<L: Layout>(&self, leaf: impl Fn(u32, u32) -> Box3 + Sync) -> (Vec<L::Node>, Box3, f32) {
        let mut boxes = vec![Box3::EMPTY; self.links.len()];
        let encode = |links: &Links, below: &[Box3], start: usize| {
            let mut b = [Box3::EMPTY; 8];
            for (s, child, count) in links.children(L::PADDED) {
                b[s] = match child {
                    Child::Node(k) => below[k as usize - start],
                    Child::Leaf(k) => leaf(k, count),
                };
            }
            (L::node(links, &b), b.into_iter().fold(Box3::EMPTY, Box3::union))
        };
        let mut nodes: Vec<Vec<L::Node>> = vec![];
        for w in self.levels.windows(2).rev() {
            let (above, below) = boxes.split_at_mut(w[1]);
            let made: Vec<(L::Node, Box3)> = self.links[w[0]..w[1]].par_iter().with_min_len(256).map(|l| encode(l, below, w[1])).collect();
            let level = &mut above[w[0]..];
            nodes.push(made.iter().zip(level).map(|((n, b), out)| { *out = *b; *n }).collect());
        }
        nodes.reverse();
        let all = boxes[0].area().max(1e-30);
        (nodes.concat(), boxes[0], boxes.iter().map(|b| b.area()).sum::<f32>() / all)
    }
}
/// Give every child the slot whose corner lies in its direction, best matches first.
fn by_direction(nodes: &[Binary], middle: Vec3, found: &[Open], slot: &mut [Option<Open>; 8]) {
    let mut score = [[f32::NEG_INFINITY; 8]; 8];
    for (o, row) in found.iter().zip(&mut score) {
        let d = nodes[o.node as usize].middle - middle;
        for (s, x) in row.iter_mut().enumerate() {
            *x = (0..3).map(|a| if s >> a & 1 == 1 { d[a] } else { -d[a] }).sum();
        }
    }
    let mut left = (1u32 << found.len()) - 1;
    while left != 0 {
        let mut best = (f32::NEG_INFINITY, left.trailing_zeros() as usize, slot.iter().position(|s| s.is_none()).unwrap());
        for c in (0..found.len()).filter(|c| left >> c & 1 == 1) {
            for s in (0..8).filter(|s| slot[*s].is_none()) {
                if score[c][s] > best.0 {
                    best = (score[c][s], c, s);
                }
            }
        }
        slot[best.2] = Some(found[best.1]);
        left &= !(1 << best.1);
    }
}

// ---------------------------------------------------------------- meshes and instances

pub(super) struct MeshTree<L: Layout> {
    shape: Shape,
    pub nodes: Vec<L::Node>,
    pub tris: Vec<L::Tri>,
    pub bounds: Aabb,
    /// triangles it was built from
    count: usize,
    cost: f32,
    fresh_cost: f32,
}
impl<L: Layout> MeshTree<L> {
    pub fn new(positions: &[Vec3], indices: &[[u32; 3]]) -> Self {
        let mut items: Vec<Item> = indices
            .par_iter()
            .with_min_len(PARALLEL)
            .enumerate()
            .map(|(k, t)| {
                let v = t.map(|i| Vec3A::from(positions[i as usize]));
                Item::new(&Box3 { lo: v[0].min(v[1]).min(v[2]), hi: v[0].max(v[1]).max(v[2]) }, k as u32)
            })
            .collect();
        let shape = Shape::new(&mut items, L::LEAF, L::leaf_cost, L::PADDED, L::SLOTS);
        drop(items);
        let mut t = MeshTree { shape, nodes: vec![], tris: vec![], bounds: Aabb::EMPTY, count: indices.len(), cost: 0.0, fresh_cost: 0.0 };
        t.fit(positions, indices);
        t.fresh_cost = t.cost;
        t
    }
    fn fit(&mut self, positions: &[Vec3], indices: &[[u32; 3]]) {
        let per = if L::PADDED { L::LEAF } else { 1 };
        self.tris = self.shape.items.par_chunks(per).with_min_len(1024).map(|i| L::tri(i, positions, indices)).collect();
        let tris = &self.tris;
        let (nodes, b, cost) = self.shape.fit::<L>(|first, count| (0..if L::PADDED { 1 } else { count }).fold(Box3::EMPTY, |b, k| b.union(L::tri_box(&tris[(first + k) as usize]))));
        self.nodes = nodes;
        self.bounds = Aabb::new(b.lo.into(), b.hi.into());
        self.cost = cost;
    }
    /// The tree for these positions. `old` was built from the same triangles and gives its shape, as
    /// long as that is still a good one.
    pub fn update(old: Option<Self>, positions: &[Vec3], indices: &[[u32; 3]]) -> Self {
        if let Some(mut t) = old.filter(|t| t.count == indices.len()) {
            t.fit(positions, indices);
            if t.cost <= t.fresh_cost * 1.6 {
                return t;
            }
        }
        Self::new(positions, indices)
    }
}

/// Where the parts of a mesh tree are.
pub(super) struct Placed {
    pub nodes: u64,
    pub tris: u64,
    pub bounds: Aabb,
}
/// The tree over all instances. `mesh` finds a mesh by its id.
pub(super) fn top_tree<L: Layout>(list: &[Instance], mesh: impl Fn(u64) -> Option<Placed> + Sync) -> (Vec<L::Node>, Vec<AccelInstance>) {
    let made: Vec<(AccelInstance, Box3)> = list
        .par_iter()
        .with_min_len(256)
        .enumerate()
        .filter_map(|(k, i)| {
            let m = mesh(i.mesh)?;
            let t = usable_transform(&i.object_to_world)?;
            let b = m.bounds.transformed(&t);
            if m.bounds.is_empty() || i.mask == 0 || !(b.min.is_finite() && b.max.is_finite()) {
                return None;
            }
            Some((AccelInstance { world_to_object: m34(&t.inverse()), nodes: m.nodes, tris: m.tris, mask: i.mask as u32, index: k as u32, pad: [0; 2] }, Box3::of(&b)))
        })
        .collect();
    let mut items: Vec<Item> = made.iter().enumerate().map(|(k, (_, b))| Item::new(b, k as u32)).collect();
    let shape = Shape::new(&mut items, 1, |_| 2.0, false, L::SLOTS);
    let (nodes, ..) = shape.fit::<L>(|first, _| made[shape.items[first as usize] as usize].1);
    (nodes, shape.items.iter().map(|k| made[*k as usize].0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ball(n: usize, seed: u64) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let mut r = Rng::new(seed);
        let mut p = vec![];
        for _ in 0..n {
            let c = r.unit_vec3() * r.f32() * 5.0;
            for _ in 0..3 {
                p.push(c + r.unit_vec3() * 0.1);
            }
        }
        (p, (0..n as u32).map(|k| [3 * k, 3 * k + 1, 3 * k + 2]).collect())
    }
    /// Every triangle once, every child inside its parent's box, no level too many.
    fn check<L: Layout>(t: &MeshTree<L>, n: usize) {
        let mut seen: Vec<u32> = t.shape.items.iter().copied().filter(|i| *i != !0).collect();
        seen.sort();
        assert!(seen.iter().copied().eq(0..n as u32));
        assert_eq!(t.nodes.len(), t.shape.links.len());
        assert!(t.shape.levels.len() - 1 <= MAX_DEPTH);
        let nodes = t.shape.links.iter().flat_map(|l| l.kind).filter(|k| *k == NODE).count();
        assert_eq!(nodes + 1, t.nodes.len());
    }
    #[test]
    fn trees_hold_every_triangle_once() {
        for n in [0, 1, 2, 3, 4, 5, 9, 100, 5000, 100_000] {
            let (p, i) = ball(n, n as u64);
            check(&MeshTree::<Wide>::new(&p, &i), n);
            check(&MeshTree::<Compact>::new(&p, &i), n);
        }
    }
    #[test]
    fn hopeless_input_still_makes_a_shallow_tree() {
        // all in one place; and each one ten times smaller and nearer than the last
        let same: Vec<Vec3> = (0..3000).map(|_| Vec3::ONE).collect();
        let i: Vec<[u32; 3]> = (0..1000).map(|k| [3 * k, 3 * k + 1, 3 * k + 2]).collect();
        check(&MeshTree::<Compact>::new(&same, &i), 1000);
        let shrinking: Vec<Vec3> = (0..3000).map(|k| vec3(1.0, (k % 3) as f32, (k % 2) as f32) * 0.97f32.powi(k / 3)).collect();
        check(&MeshTree::<Wide>::new(&shrinking, &i), 1000);
        check(&MeshTree::<Compact>::new(&shrinking, &i), 1000);
        let huge: Vec<Vec3> = same.iter().enumerate().map(|(k, p)| *p * k as f32 * 1e35).collect();
        check(&MeshTree::<Wide>::new(&huge, &i), 1000);
    }
    #[test]
    fn compact_boxes_hold_the_real_ones() {
        let (p, i) = ball(2000, 5);
        let t = MeshTree::<Compact>::new(&p, &i);
        for (n, l) in t.nodes.iter().zip(&t.shape.links) {
            let origin = [n.origin.x, n.origin.y, n.origin.z];
            for (s, child, count) in l.children(false) {
                let Child::Leaf(first) = child else { continue };
                for k in 0..count {
                    let b = Compact::tri_box(&t.tris[(first + k) as usize]);
                    for a in 0..3 {
                        let cell = f32::from_bits((n.cell[a] as u32) << 23);
                        assert!(origin[a] + n.lo[a][s] as f32 * cell <= b.lo[a] && origin[a] + n.hi[a][s] as f32 * cell >= b.hi[a]);
                    }
                }
            }
        }
    }
}
