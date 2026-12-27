//! Finding the lowest point of a function of many numbers (L-BFGS).

use std::collections::VecDeque;

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
/// Walk `x` downhill. `f` returns the value and writes the gradient.
pub(crate) fn descend(x: &mut [f64], steps: usize, f: &mut dyn FnMut(&[f64], &mut [f64]) -> f64) -> f64 {
    let n = x.len();
    let mut g = vec![0.0; n];
    let mut v = f(x, &mut g);
    let mut past: VecDeque<(Vec<f64>, Vec<f64>, f64)> = VecDeque::new();
    let (mut new, mut ng) = (vec![0.0; n], vec![0.0; n]);
    let mut still = 0;
    for _ in 0..steps {
        let mut d = g.clone();
        let mut alphas = vec![];
        for (s, y, r) in past.iter().rev() {
            let a = dot(s, &d) * r;
            d.iter_mut().zip(y).for_each(|(d, y)| *d -= a * y);
            alphas.push(a);
        }
        match past.back() {
            Some((s, y, _)) => { let k = dot(s, y) / dot(y, y).max(1e-300); d.iter_mut().for_each(|d| *d *= k) }
            // the first step moves nothing further than 1 cm
            None => { let k = 0.01 / g.iter().fold(1e-12, |m: f64, g| m.max(g.abs())); d.iter_mut().for_each(|d| *d *= k) }
        }
        for ((s, y, r), a) in past.iter().zip(alphas.iter().rev()) {
            let b = dot(y, &d) * r;
            d.iter_mut().zip(s).for_each(|(d, s)| *d += (a - b) * s);
        }
        let slope = -dot(&g, &d);
        if slope >= 0.0 || !slope.is_finite() {
            if past.is_empty() { break }
            past.clear();
            continue;
        }
        let mut t = 1.0;
        let mut ok = false;
        let mut nv = v;
        for _ in 0..12 {
            new.iter_mut().zip(x.iter()).zip(&d).for_each(|((n, x), d)| *n = x - t * d);
            nv = f(&new, &mut ng);
            if nv <= v + 1e-4 * t * slope {
                ok = true;
                break;
            }
            t *= 0.4;
        }
        if !ok {
            if past.is_empty() { break }
            past.clear();
            continue;
        }
        let s: Vec<f64> = new.iter().zip(x.iter()).map(|(a, b)| a - b).collect();
        let y: Vec<f64> = ng.iter().zip(&g).map(|(a, b)| a - b).collect();
        let sy = dot(&s, &y);
        if sy > 1e-12 {
            past.push_back((s, y, 1.0 / sy));
            if past.len() > 12 { past.pop_front(); }
        }
        still = if v - nv < 1e-5 * v.abs() { still + 1 } else { 0 };
        x.copy_from_slice(&new);
        std::mem::swap(&mut g, &mut ng);
        v = nv;
        if still > 4 { break }
    }
    v
}

/// Small least squares problem with derivatives by trying (Levenberg-Marquardt). `f` writes the
/// residuals. Returns their sum of squares.
pub(crate) fn fit<const N: usize>(x: &mut [f32; N], steps: usize, f: &dyn Fn(&[f32; N], &mut Vec<f32>)) -> f32 {
    let (mut r, mut q) = (vec![], vec![]);
    f(x, &mut r);
    let sum = |r: &[f32]| r.iter().map(|r| r * r).sum::<f32>();
    let mut cost = sum(&r);
    let mut damp = 1e-2;
    for _ in 0..steps {
        let mut cols: Vec<Vec<f32>> = Vec::with_capacity(N);
        for i in 0..N {
            let mut y = *x;
            y[i] += 1e-3;
            f(&y, &mut q);
            cols.push(q.iter().zip(&r).map(|(a, b)| (a - b) * 1e3).collect());
        }
        let mut a = [[0f64; N]; N];
        let mut b = [0f64; N];
        for i in 0..N {
            for j in 0..=i {
                a[i][j] = cols[i].iter().zip(&cols[j]).map(|(p, q)| (p * q) as f64).sum();
                a[j][i] = a[i][j];
            }
            b[i] = -cols[i].iter().zip(&r).map(|(p, q)| (p * q) as f64).sum::<f64>();
        }
        let mut better = false;
        for _ in 0..5 {
            let mut m = a;
            (0..N).for_each(|i| m[i][i] += damp * (m[i][i] + 1e-3));
            let Some(d) = linear(m, b) else { damp *= 10.0; continue };
            let mut y = *x;
            y.iter_mut().zip(d).for_each(|(y, d)| *y += (d as f32).clamp(-0.5, 0.5));
            f(&y, &mut q);
            let c = sum(&q);
            if c < cost {
                better = cost - c > 1e-4 * cost;
                (*x, cost) = (y, c);
                std::mem::swap(&mut r, &mut q);
                damp = (damp * 0.3).max(1e-6);
                break;
            }
            damp *= 6.0;
        }
        if !better { break }
    }
    cost
}
fn linear<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for i in 0..N {
        let p = (i..N).max_by(|p, q| a[*p][i].abs().total_cmp(&a[*q][i].abs()))?;
        if a[p][i].abs() < 1e-12 { return None }
        a.swap(i, p);
        b.swap(i, p);
        for j in i + 1..N {
            let k = a[j][i] / a[i][i];
            for c in i..N { a[j][c] -= k * a[i][c] }
            b[j] -= k * b[i];
        }
    }
    for i in (0..N).rev() {
        b[i] = (b[i] - (i + 1..N).map(|j| a[i][j] * b[j]).sum::<f64>()) / a[i][i];
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_find_the_bottom() {
        // Rosenbrock's valley
        let mut x = vec![-1.2, 1.0, -1.0, 2.0];
        descend(&mut x, 400, &mut |x, g| {
            g.fill(0.0);
            (0..2).map(|k| { let (a, b) = (x[2 * k], x[2 * k + 1]); let q = b - a * a; g[2 * k] = -400.0 * a * q - 2.0 * (1.0 - a); g[2 * k + 1] = 200.0 * q; 100.0 * q * q + (1.0 - a) * (1.0 - a) }).sum()
        });
        assert!(x.iter().all(|x| (x - 1.0).abs() < 1e-3), "{x:?}");
        let mut y = [-1.2f32, 1.0];
        fit(&mut y, 100, &|x, r| { r.clear(); r.extend([10.0 * (x[1] - x[0] * x[0]), 1.0 - x[0]]) });
        assert!((y[0] - 1.0).abs() < 1e-2 && (y[1] - 1.0).abs() < 1e-2, "{y:?}");
    }
}
