//! Pixels: the reconstruction filter, averages, when a pixel is clean, buffers for ink lines.

use crate::{bsdf::*, math::*, types::*};

/// Offset from the pixel centre, in pixels, drawn from the Blackman-Harris filter.
#[inline(always)]
pub unsafe fn filter(p: &Params, u: f32) -> f32 {
    unsafe {
        let t = p.tables.add(TAB_FILTER);
        let x = u * (FILTER_RES - 1) as f32;
        let i = min(floor(x), (FILTER_RES - 2) as f32);
        // like Cycles: the window reaches a whole filter width to both sides
        mix(*t.add(i as usize), *t.add(i as usize + 1), x - i) * (2.0 * p.settings.filter_width)
    }
}

/// `x`, `y` count guide pixels.
#[inline(always)]
pub unsafe fn write_guide(p: &Params, x: u32, y: u32, n: V3, depth: f32, ids: [u32; 2], line: V4) {
    unsafe {
        let i = (y * p.width * p.film.guide_scale + x) as usize;
        *p.film.guide_normal.add(i) = n.extend(depth);
        *p.film.guide_ids.add(i) = ids;
        *p.film.guide_line.add(i) = line;
    }
}

/// Average of a pixel: colour with alpha.
#[inline(always)]
unsafe fn average(p: &Params, i: usize) -> V4 {
    unsafe {
        let f = &p.film;
        let k = 1.0 / max(abs((*f.half.add(i)).w), 1.0);
        let mut c = *f.color.add(i) * k;
        if p.settings.flags & SET_CATCHERS != 0 {
            let (b, s) = (*f.behind.add(i) * k, *f.caught.add(i));
            let lit = if s.y > 0.0 { saturate(s.x / s.y) } else { 1.0 };
            c += (b.xyz() * lit).extend(s.z * k * (1.0 - lit) + b.w * lit);
        }
        c
    }
}

/// Turn sums into what the denoiser and the host want.
#[inline(always)]
pub unsafe fn resolve(p: &Params, x: u32, y: u32) {
    unsafe {
        let f = &p.film;
        let to = (y * p.width + x) as usize;
        if p.coarse > 1 {
            // quick first look: stretch the small picture
            let k = p.coarse as f32;
            let (w, h) = (p.width.div_ceil(p.coarse), p.height.div_ceil(p.coarse));
            let (fx, fy) = (clamp((x as f32 + 0.5) / k - 0.5, 0.0, (w - 1) as f32), clamp((y as f32 + 0.5) / k - 0.5, 0.0, (h - 1) as f32));
            let (x0, y0) = (fx as u32, fy as u32);
            let (x1, y1) = (if x0 + 1 < w { x0 + 1 } else { x0 }, if y0 + 1 < h { y0 + 1 } else { y0 });
            let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
            let at = |x: u32, y: u32| (y * p.width + x) as usize;
            let c = average(p, at(x0, y0)).lerp(average(p, at(x1, y0)), tx).lerp(average(p, at(x0, y1)).lerp(average(p, at(x1, y1)), tx), ty);
            *f.out_color.add(to) = c;
            let i = at(((fx + 0.5) as u32).min(w - 1), ((fy + 0.5) as u32).min(h - 1));
            aux(p, i, to);
            return;
        }
        let mut c = average(p, to);
        if p.mode == MODE_RESOLVE && p.settings.flags & SET_CAVITY != 0 {
            c = (c.xyz() * cavity(p, x, y)).extend(c.w);
        }
        *f.out_color.add(to) = c;
        aux(p, to, to);
    }
}
#[inline(always)]
unsafe fn aux(p: &Params, i: usize, to: usize) {
    unsafe {
        let f = &p.film;
        let k = 1.0 / max(abs((*f.half.add(i)).w), 1.0);
        let a = *f.albedo.add(i);
        *f.out_albedo.add(to) = (a.xyz() * k).extend(a.w);
        let n = (*f.normal.add(i)).xyz() * k;
        *f.out_normal.add(to) = p.camera.to_camera.vector(n).extend(if p.settings.flags & SET_DRAWN != 0 { (*f.normal.add(i)).w * k } else { 0.0 });
        let m = *f.motion.add(i) * k;
        *f.out_motion.add(to) = v2(m.x, m.y);
    }
}

/// The drawn layer over what the path tracer made.
#[inline(always)]
pub unsafe fn over(p: &Params, x: u32, y: u32) {
    unsafe {
        let i = (y * p.width + x) as usize;
        let (top, back) = (*p.film.out_color.add(i), *p.film.layer.add(i));
        *p.film.out_color.add(i) = top + back * (1.0 - saturate(top.w));
    }
}

/// Darker in folds, lighter on edges, from how the normal turns between neighbours.
#[inline(always)]
unsafe fn cavity(p: &Params, x: u32, y: u32) -> f32 {
    unsafe {
        let at = |dx: i32, dy: i32| {
            let (x, y) = ((x as i32 + dx).max(0).min(p.width as i32 - 1), (y as i32 + dy).max(0).min(p.height as i32 - 1));
            let i = (y * p.width as i32 + x) as usize;
            let k = 1.0 / max(abs((*p.film.half.add(i)).w), 1.0);
            let n = *p.film.normal.add(i) * k;
            (p.camera.to_camera.vector(n.xyz()), n.w)
        };
        let (_, z) = at(0, 0);
        if z > 1e9 {
            return 1.0;
        }
        let r = max(p.height as f32 / 1080.0, 1.0) as i32;
        let (l, a, u, d) = (at(-r, 0), at(r, 0), at(0, -r), at(0, r));
        let near = |q: f32| if abs(q - z) < 0.02 * z { 1.0 } else { 0.0 };
        let same = near(l.1) * near(a.1) * near(u.1) * near(d.1);
        let bend = (a.0.x - l.0.x + u.0.y - d.0.y) * same;
        if bend > 0.0 { 1.0 + 0.35 * min(bend, 1.0) } else { 1.0 / (1.0 - 0.9 * max(bend, -1.2)) }
    }
}

/// Stop pixels whose two halves agree, and whose neighbours' do too (Dammertz et al. 2010).
#[inline(always)]
pub unsafe fn converge(p: &Params, x: u32, y: u32) {
    unsafe {
        let f = &p.film;
        let i = (y * p.width + x) as usize;
        let me = *f.half.add(i);
        if me.w < p.settings.adaptive_min as f32 {
            return;
        }
        let error = |x: i32, y: i32| {
            if x < 0 || y < 0 || x >= p.width as i32 || y >= p.height as i32 {
                return 0.0;
            }
            let i = (y * p.width as i32 + x) as usize;
            let h = *f.half.add(i);
            let n = max(abs(h.w), 1.0);
            let all = (*f.color.add(i) + if p.settings.flags & SET_CATCHERS != 0 { *f.behind.add(i) } else { V4::splat(0.0) }).xyz() * (1.0 / n);
            let half = h.xyz() * (2.0 / n);
            let d = (all - half).map(abs);
            (d.x + d.y + d.z) / sqrt(max(all.x + all.y + all.z, 1e-3))
        };
        let mut worst = 0.0;
        let mut k = 0;
        while k < 9 {
            worst = max(worst, error(x as i32 + k % 3 - 1, y as i32 + k / 3 - 1));
            k += 1;
        }
        if worst < p.settings.adaptive_threshold {
            (*f.half.add(i)).w = -me.w;
        }
    }
}

pub const COUNT_BLOCK: usize = 4096;
#[inline(always)]
pub unsafe fn count(p: &Params, block: u32) {
    unsafe {
        let n = p.width as usize * p.height as usize;
        let mut i = block as usize * COUNT_BLOCK;
        let end = if i + COUNT_BLOCK < n { i + COUNT_BLOCK } else { n };
        let mut c = v4(0.0, 0.0, 0.0, 0.0);
        while i < end {
            let w = (*p.film.half.add(i)).w;
            c += v4((*p.film.albedo.add(i)).w, abs(w), if w < 0.0 { 1.0 } else { 0.0 }, 0.0);
            i += 1;
        }
        *p.film.out_count.add(block as usize) = c;
    }
}
