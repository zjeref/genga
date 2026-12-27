//! Direct solver for the symmetric positive definite systems of surface flattening. The unknowns are
//! split in halves by the place of their vertices again and again (nested dissection); every part
//! becomes one small dense matrix, so the work is in tight loops and runs in parallel.

use genga_core::Vec3;

/// One entry per pair of neighbours and per vertex: a `D`x`D` block (row major), lower and upper both
/// allowed; blocks of the same place are added up.
pub struct System<const D: usize> {
    /// per vertex: neighbours (sorted, with itself) and their blocks
    rows: Vec<Vec<(u32, [[f64; D]; D])>>,
}
impl<const D: usize> System<D> {
    pub fn new(n: usize) -> Self {
        System { rows: vec![vec![]; n] }
    }
    /// Add to block (i, j) only; the caller adds the mirrored one.
    pub fn add(&mut self, i: u32, j: u32, b: [[f64; D]; D]) {
        let row = &mut self.rows[i as usize];
        let slot = match row.iter_mut().find(|x| x.0 == j) {
            Some(s) => &mut s.1,
            None => {
                row.push((j, [[0.0; D]; D]));
                &mut row.last_mut().unwrap().1
            }
        };
        for r in 0..D {
            for c in 0..D {
                slot[r][c] += b[r][c];
            }
        }
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    /// Largest diagonal entry.
    pub fn scale(&self) -> f64 {
        self.rows.iter().enumerate().flat_map(|(i, r)| r.iter().filter(move |x| x.0 as usize == i).flat_map(|x| (0..D).map(|k| x.1[k][k]))).fold(0.0, f64::max)
    }
    /// Add to the diagonal of a vertex.
    pub fn stiffen(&mut self, i: u32, by: f64) {
        let mut b = [[0.0; D]; D];
        (0..D).for_each(|k| b[k][k] = by);
        self.add(i, i, b);
    }
    #[cfg(test)]
    pub fn times(&self, x: &[[f64; D]]) -> Vec<[f64; D]> {
        self.rows.iter().map(|r| { let mut o = [0.0; D]; for (j, b) in r { for (k, row) in b.iter().enumerate() { for c in 0..D { o[k] += row[c] * x[*j as usize][c]; } } } o }).collect()
    }
}

/// The factorised system: solve for as many right hand sides as needed.
pub struct Solver<const D: usize> {
    root: Option<Part>,
    /// per vertex: when it is eliminated
    order: Vec<u32>,
}
/// Vertices eliminated together, after those of the parts below.
struct Part {
    own: Vec<u32>,
    /// later vertices they touch
    rim: Vec<u32>,
    /// where `rim` is found in the part above: its `own`, then its `rim`
    up: Vec<u32>,
    /// column major, `own + rim` rows, `own` columns, in scalars
    l: Vec<f64>,
    kids: Vec<Part>,
    /// vertices of this part and all below
    size: usize,
}
const LEAF: usize = 48;

impl<const D: usize> Solver<D> {
    /// `place` only steers how the vertices are divided; any values give the right result.
    pub fn new(a: &System<D>, place: &[Vec3]) -> Self {
        let n = a.len();
        let mut order = vec![0u32; n];
        let all: Vec<u32> = (0..n as u32).collect();
        let mut side = vec![0u8; n];
        let tree = dissect(a, place, all, &mut side);
        let mut next = 0;
        number(&tree, &mut order, &mut next);
        let root = (n > 0).then(|| factor(a, &order, tree).0);
        Solver { root, order }
    }
    pub fn solve(&self, b: &[[f64; D]]) -> Vec<[f64; D]> {
        assert_eq!(b.len(), self.order.len());
        let mut x = vec![[0.0; D]; b.len()];
        b.iter().zip(&self.order).for_each(|(b, o)| x[*o as usize] = *b);
        if let Some(r) = &self.root {
            forward(r, &mut x);
            backward(r, &mut x, &[]);
        }
        self.order.iter().map(|o| x[*o as usize]).collect()
    }
}
struct Split {
    own: Vec<u32>,
    kids: Vec<Split>,
}
fn dissect<const D: usize>(a: &System<D>, place: &[Vec3], mut v: Vec<u32>, side: &mut [u8]) -> Split {
    if v.len() <= LEAF {
        return Split { own: v, kids: vec![] };
    }
    let (lo, hi) = v.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |b, i| (b.0.min(place[*i as usize]), b.1.max(place[*i as usize])));
    let s = hi - lo;
    let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
    let mid = v.len() / 2;
    v.select_nth_unstable_by(mid, |x, y| place[*x as usize][axis].total_cmp(&place[*y as usize][axis]).then(x.cmp(y)));
    let right = v.split_off(mid);
    v.iter().for_each(|i| side[*i as usize] = 1);
    right.iter().for_each(|i| side[*i as usize] = 2);
    // the border belongs to the side where it is shorter
    let border = |from: &[u32], other: u8, side: &[u8]| -> Vec<u32> { from.iter().copied().filter(|i| a.rows[*i as usize].iter().any(|(j, _)| side[*j as usize] == other)).collect() };
    let (bl, br) = (border(&v, 2, side), border(&right, 1, side));
    let (cut, from_left) = if bl.len() <= br.len() { (bl, true) } else { (br, false) };
    v.iter().chain(&right).for_each(|i| side[*i as usize] = 0);
    cut.iter().for_each(|i| side[*i as usize] = 3);
    let (mut l, mut r) = (v, right);
    if from_left { &mut l } else { &mut r }.retain(|i| side[*i as usize] != 3);
    cut.iter().for_each(|i| side[*i as usize] = 0);
    let kids = [l, r].into_iter().filter(|p| !p.is_empty()).map(|p| dissect(a, place, p, side)).collect();
    Split { own: cut, kids }
}
fn number(s: &Split, order: &mut [u32], next: &mut u32) {
    s.kids.iter().for_each(|k| number(k, order, next));
    for v in &s.own {
        order[*v as usize] = *next;
        *next += 1;
    }
}
/// Factor a part; what remains for the later unknowns goes to the parent (dense, lower half).
fn factor<const D: usize>(a: &System<D>, order: &[u32], s: Split) -> (Part, Vec<f64>) {
    let mut kids = s.kids.into_iter();
    let done: Vec<(Part, Vec<f64>)> = match (kids.next(), kids.next()) {
        (Some(x), Some(y)) => {
            let (x, y) = rayon::join(|| factor(a, order, x), || factor(a, order, y));
            vec![x, y]
        }
        (Some(x), None) => vec![factor(a, order, x)],
        _ => vec![],
    };
    let own = s.own;
    let last = own.iter().map(|v| order[*v as usize]).max();
    let first = own.iter().map(|v| order[*v as usize]).min();
    let mut rim: Vec<u32> = own.iter().flat_map(|v| a.rows[*v as usize].iter().map(|e| e.0)).filter(|j| last.is_some_and(|l| order[*j as usize] > l)).chain(done.iter().flat_map(|k| k.0.rim.iter().copied()).filter(|j| first.is_none_or(|f| order[*j as usize] < f) || last.is_none_or(|l| order[*j as usize] > l))).collect();
    rim.sort_unstable_by_key(|j| order[*j as usize]);
    rim.dedup();
    let local = |j: u32| -> usize { let o = order[j as usize]; if last.is_some_and(|l| o <= l) { (o - first.unwrap()) as usize } else { own.len() + rim.binary_search_by_key(&o, |r| order[*r as usize]).unwrap() } };
    let (k, m) = (own.len() * D, (own.len() + rim.len()) * D);
    let mut f = vec![0f64; m * m];
    for (i, v) in own.iter().enumerate() {
        for (j, b) in &a.rows[*v as usize] {
            // earlier unknowns were handled below
            if first.is_some_and(|x| order[*j as usize] < x) {
                continue;
            }
            let r = local(*j);
            for c in 0..D {
                for q in 0..D {
                    let (row, col) = (r * D + q, i * D + c);
                    if row >= col {
                        f[col * m + row] += b[c][q];
                    }
                }
            }
        }
    }
    let mut parts = vec![];
    let mut size = own.len();
    for (mut kid, up) in done {
        size += kid.size;
        kid.up = kid.rim.iter().map(|j| local(*j) as u32).collect();
        let at = &kid.up;
        let n = at.len() * D;
        let g = |i: usize| at[i / D] as usize * D + i % D;
        for c in 0..n {
            let col = g(c);
            for r in c..n {
                let row = g(r);
                let (row, col) = if row >= col { (row, col) } else { (col, row) };
                f[col * m + row] += up[c * n + r];
            }
        }
        parts.push(kid);
    }
    cholesky(&mut f, m, k);
    let n = m - k;
    let mut up = vec![0f64; n * n];
    for c in 0..n {
        up[c * n + c..(c + 1) * n].copy_from_slice(&f[(k + c) * m + k + c..(k + c + 1) * m]);
    }
    f.truncate(k * m);
    f.shrink_to_fit();
    (Part { own, rim, up: vec![], l: f, kids: parts, size }, up)
}
/// Eliminate the first `k` columns of a dense symmetric matrix (lower half, column major).
fn cholesky(f: &mut [f64], m: usize, k: usize) {
    use rayon::prelude::*;
    const B: usize = 32;
    let mut at = 0;
    while at < k {
        let end = (at + B).min(k);
        for j in at..end {
            let (before, rest) = f.split_at_mut(j * m);
            let col = &mut rest[..m];
            for p in at..j {
                let x = &before[p * m..(p + 1) * m];
                let w = x[j];
                if w != 0.0 {
                    col[j..].iter_mut().zip(&x[j..]).for_each(|(c, x)| *c -= w * x);
                }
            }
            // a pivot that vanished belongs to a free direction: hold it still
            let d = if col[j] > 1e-30 { col[j].sqrt() } else { 1e15 };
            col[j] = d;
            col[j + 1..].iter_mut().for_each(|x| *x /= d);
        }
        let (done, rest) = f.split_at_mut(end * m);
        let panel = &done[at * m..];
        let update = |(i, col): (usize, &mut [f64])| {
            let j = end + i;
            let mut p = 0;
            while p + 4 <= end - at {
                let c: [&[f64]; 4] = std::array::from_fn(|q| &panel[(p + q) * m + j..(p + q + 1) * m]);
                let w = c.map(|c| c[0]);
                for (r, x) in col[j..].iter_mut().enumerate() {
                    *x -= w[0] * c[0][r] + w[1] * c[1][r] + w[2] * c[2][r] + w[3] * c[3][r];
                }
                p += 4;
            }
            while p < end - at {
                let c = &panel[p * m + j..(p + 1) * m];
                let w = c[0];
                col[j..].iter_mut().zip(c).for_each(|(x, c)| *x -= w * c);
                p += 1;
            }
        };
        if (m - end) * (m - end) > 1 << 15 {
            rest.par_chunks_exact_mut(m).enumerate().for_each(update);
        } else {
            rest.chunks_exact_mut(m).enumerate().for_each(update);
        }
        at = end;
    }
}
/// Work worth its own thread.
const FORK: usize = 2000;
/// `x` holds the vertices of this part and those below, in order. Returns what the rim still has to
/// take in.
fn forward<const D: usize>(p: &Part, x: &mut [[f64; D]]) -> Vec<f64> {
    let k = p.own.len() * D;
    let mut v = vec![0f64; k + p.rim.len() * D];
    let (below, own) = x.split_at_mut(p.size - p.own.len());
    let mut take = |kid: &Part, up: Vec<f64>| kid.up.iter().zip(up.chunks_exact(D)).for_each(|(at, u)| v[*at as usize * D..][..D].iter_mut().zip(u).for_each(|(v, u)| *v += u));
    match &p.kids[..] {
        [a, b] => {
            let (l, r) = below.split_at_mut(a.size);
            let (x, y) = if p.size > FORK { rayon::join(|| forward(a, l), || forward(b, r)) } else { (forward(a, l), forward(b, r)) };
            take(a, x);
            take(b, y);
        }
        [a] => { let u = forward(a, below); take(a, u) }
        _ => {}
    }
    v.chunks_exact_mut(D).zip(own.iter()).for_each(|(v, x)| v.iter_mut().zip(x).for_each(|(v, x)| *v += x));
    let m = v.len();
    let (head, tail) = v.split_at_mut(k);
    for c in 0..k {
        let col = &p.l[c * m..(c + 1) * m];
        head[c] /= col[c];
        let w = head[c];
        head[c + 1..].iter_mut().zip(&col[c + 1..k]).for_each(|(v, l)| *v -= w * l);
        tail.iter_mut().zip(&col[k..]).for_each(|(v, l)| *v -= w * l);
    }
    own.iter_mut().zip(head.chunks_exact(D)).for_each(|(x, v)| x.copy_from_slice(v));
    v.split_off(k)
}
fn backward<const D: usize>(p: &Part, x: &mut [[f64; D]], rim: &[f64]) {
    let k = p.own.len() * D;
    let (below, own) = x.split_at_mut(p.size - p.own.len());
    let mut v: Vec<f64> = own.iter().flatten().chain(rim).copied().collect();
    let m = v.len();
    for c in (0..k).rev() {
        let col = &p.l[c * m..(c + 1) * m];
        // four running sums: the compiler may not reorder a single one
        let (a, b) = (&v[c + 1..], &col[c + 1..]);
        let mut s = [0f64; 4];
        let (qa, qb) = (a.chunks_exact(4), b.chunks_exact(4));
        let rest: f64 = qa.remainder().iter().zip(qb.remainder()).map(|(a, b)| a * b).sum();
        qa.zip(qb).for_each(|(a, b)| (0..4).for_each(|i| s[i] += a[i] * b[i]));
        v[c] = (v[c] - rest - s.iter().sum::<f64>()) / col[c];
    }
    own.iter_mut().zip(v.chunks_exact(D)).for_each(|(x, v)| x.copy_from_slice(v));
    let gather = |kid: &Part| -> Vec<f64> { kid.up.iter().flat_map(|at| v[*at as usize * D..][..D].iter().copied()).collect() };
    match &p.kids[..] {
        [a, b] => {
            let (l, r) = below.split_at_mut(a.size);
            let (ra, rb) = (gather(a), gather(b));
            if p.size > FORK {
                rayon::join(|| backward(a, l, &ra), || backward(b, r, &rb));
            } else {
                backward(a, l, &ra);
                backward(b, r, &rb);
            }
        }
        [a] => backward(a, below, &gather(a)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn solves_grids() {
        for n in [1usize, 3, 40] {
            let at = |x: usize, y: usize| (y * n + x) as u32;
            let mut a = System::<2>::new(n * n);
            let mut place = vec![Vec3::ZERO; n * n];
            for y in 0..n {
                for x in 0..n {
                    let i = at(x, y);
                    place[i as usize] = genga_core::vec3(x as f32, y as f32, 0.0);
                    a.add(i, i, [[4.5, 0.3], [0.3, 5.0]]);
                    for (u, v) in [(x + 1, y), (x, y + 1)] {
                        if u < n && v < n {
                            // not symmetric as a block: its mirror is the transpose
                            a.add(i, at(u, v), [[-1.0, 0.2], [-0.1, -1.0]]);
                            a.add(at(u, v), i, [[-1.0, -0.1], [0.2, -1.0]]);
                        }
                    }
                }
            }
            let want: Vec<[f64; 2]> = (0..n * n).map(|i| [(i as f64 * 0.37).sin(), i as f64 / 100.0]).collect();
            let b = a.times(&want);
            for place in [place, vec![Vec3::ZERO; n * n]] {
                let got = Solver::new(&a, &place).solve(&b);
                let worst = got.iter().zip(&want).flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()]).fold(0.0, f64::max);
                assert!(worst < 1e-9, "{n}: {worst}");
            }
        }
    }
}
