//! Fog, smoke and fire: media inside objects and in the whole world.

use crate::{integrator::medium_program, math::*, sampling::{Rng, hash}, shade::*, trace::Tracer, types::*};

/// What the ray is inside of: up to three objects at once, plus the world. Each is (instance, material)
/// or !0. Not a list: one that is read with a changing index has to live in memory, and everything
/// around it does too; on a GPU all of that then moves along each time the rays are sorted.
#[derive(Clone, Copy)]
pub struct Media {
    a: [u32; 2],
    b: [u32; 2],
    c: [u32; 2],
}
/// What happened on the way.
pub struct Travel {
    /// light that is left (or the weight of the scattering event)
    pub weight: V3,
    pub glow: V3,
    /// metres to the scattering event; infinite = went through
    pub scatter: f32,
    pub g: f32,
    /// light scattered per metre at the place that was asked for, as much of it as comes back; and its `g`
    pub seen: V3,
    pub seen_g: f32,
}

impl Media {
    /// a medium further away than this is not looked at
    pub const FARTHEST: f32 = 1e4;
    pub const NONE: Media = Media { a: [!0; 2], b: [!0; 2], c: [!0; 2] };
    #[inline(always)]
    pub fn cross(&mut self, instance: u32, material: u32, entering: bool) {
        if entering && (self.a[0] == instance || self.b[0] == instance || self.c[0] == instance) {
            return;
        }
        let (old, new) = if entering { (!0, [instance, material]) } else { (instance, [!0; 2]) };
        if self.a[0] == old {
            self.a = new;
        } else if self.b[0] == old {
            self.b = new;
        } else if self.c[0] == old {
            self.c = new;
        }
    }
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.a[0] & self.b[0] & self.c[0] == !0
    }

    #[inline(always)]
    unsafe fn varies(&self, p: &Params) -> bool {
        let of = |e: [u32; 2]| unsafe { e[0] != !0 && (*p.materials.add(e[1] as usize)).flags & MAT_THICK_STEPS != 0 };
        p.settings.flags & SET_THICK_STEPS != 0 || of(self.a) || of(self.b) || of(self.c)
    }
    #[inline(always)]
    unsafe fn at<T: Tracer, const UNEVEN: bool>(&self, p: &Params, x: V3, d: V3, t: f32) -> Medium {
        unsafe {
            let mut m = Medium::default();
            let mut weight = 0.0;
            let mut k = 0;
            while k < 4 {
                let e = match k {
                    0 => self.a,
                    1 => self.b,
                    2 => self.c,
                    _ => [!0; 2],
                };
                let (start, thick, known) = if k == 3 {
                    (p.world.volume, p.settings.flags & SET_THICK_STEPS != 0, p.world.medium)
                } else if e[0] == !0 {
                    (!0, false, Medium::default())
                } else {
                    let m = &*aligned(p.materials.add(e[1] as usize));
                    (m.volume, m.flags & MAT_THICK_STEPS != 0, m.medium)
                };
                k += 1;
                if start == !0 {
                    continue;
                }
                let one = if UNEVEN && thick { medium_program::<T>(p, start, e[0], x, d, t) } else { known };
                let w = one.scattering.max(V3::ZERO).max_component();
                m.absorption += one.absorption.max(V3::ZERO);
                m.scattering += one.scattering.max(V3::ZERO);
                m.emission += one.emission.max(V3::ZERO);
                m.anisotropy += one.anisotropy * w;
                weight += w;
            }
            m.anisotropy = if weight > 0.0 { clamp(m.anisotropy / weight, -0.95, 0.95) } else { 0.0 };
            m
        }
    }

    /// Go `len` metres. `tp`: light carried so far, chooses the colour that decides where to stop;
    /// `stop`: share of the rays that may scatter on the way (0 = only dim: shadow rays); `first`: a random
    /// number, best an evenly spread one, for the first place to stop. With `LOOK`, `ask`
    /// hears about how thick and how one-sided the medium is (0 = not known) and answers with a place,
    /// metres, whose light the caller wants to look at.
    #[inline(always)]
    pub unsafe fn travel<T: Tracer, const LOOK: bool>(&self, p: &Params, o: V3, d: V3, len: f32, tp: V3, stop: f32, first: f32, rng: &mut Rng, mut ask: impl FnMut(f32, f32) -> f32) -> Travel {
        unsafe {
            let w = tp + V3::splat(1e-6);
            let w = w / (w.x + w.y + w.z);
            let varies = self.varies(p);
            let even = if varies { Medium::default() } else { self.at::<T, false>(p, o, d, 0.0) };
            let st = even.absorption + even.scattering;
            let grid = if varies { self.grid(p) } else { (!0, V3::ZERO, V3::ZERO, 0.0) };
            // asked in one place only: a second one makes the compiler keep the whole state of a path in memory
            let look = if !LOOK {
                f32::INFINITY
            } else {
                ask(if grid.0 != !0 { thickness(p, grid, o, d, len) } else { (st.x + st.y + st.z) * (1.0 / 3.0) }, even.anisotropy)
            };
            if grid.0 != !0 {
                return self.walk::<T>(p, grid, o, d, len, w, stop > 0.0, first, rng, look);
            }
            // even media need one step, which is exact. Those without a grid (uneven air, or it depends on the
            // direction) are cut into pieces, at another place in every sample; hard edges come out up to
            // 1 % too bright
            let steps = if !varies { 1 } else if stop > 0.0 { 24 } else { 12 };
            let dt = len / steps as f32;
            let c = rng.next();
            let pick = |v: V3| if c < w.x { v.x } else if c < w.x + w.y { v.y } else { v.z };
            let goal = -ln(max(1.0 - first, 1e-7));
            let goal = if stop > 0.0 && rng.next() < stop { goal } else { f32::INFINITY };
            // how many rays get as far as here
            let reach = |tr: V3| max(1.0 - stop + stop * w.dot(tr), 1e-20);
            let jitter = rng.next();
            let mut r = Travel { weight: V3::ZERO, glow: V3::ZERO, scatter: f32::INFINITY, g: 0.0, seen: V3::ZERO, seen_g: 0.0 };
            let mut tau = V3::ZERO;
            let mut k = 0;
            while k < steps {
                let start = k as f32 * dt;
                let t = start + jitter * dt;
                let m = if varies { media_program::<T>(p, *self, o + d * t, d, t) } else { even };
                let st = m.absorption + m.scattering;
                if look >= start && look <= start + dt {
                    (r.seen, r.seen_g) = ((tau + st * (look - start)).map(|x| exp(-x)) * m.scattering, m.anisotropy);
                }
                if r.scatter == f32::INFINITY {
                    let (a, b) = (pick(tau), pick(tau + st * dt));
                    if m.emission.max_component() > 0.0 {
                        let part = st.map(|s| if s * dt > 1e-4 { (1.0 - exp(-s * dt)) / s } else { dt });
                        let tr = tau.map(|t| exp(-t));
                        r.glow += tr * part * m.emission * (1.0 / reach(tr));
                    }
                    if b > goal && b > a {
                        let t = clamp((goal - a) / (b - a), 0.0, 1.0) * dt;
                        let tr = (tau + st * t).map(|x| exp(-x));
                        r.weight = tr * m.scattering / max(stop * w.dot(tr * st), 1e-20);
                        (r.scatter, r.g) = (start + t, m.anisotropy);
                    }
                }
                if r.scatter < f32::INFINITY && !(look > start + dt && look < f32::INFINITY) {
                    return r;
                }
                tau += st * dt;
                k += 1;
            }
            if r.scatter == f32::INFINITY {
                let tr = tau.map(|x| exp(-x));
                r.weight = tr / reach(tr);
            }
            r
        }
    }
}

/// All media at `x` together, uneven ones too. A function of its own: with a copy of it in every loop the
/// driver sometimes makes a program that is twice as slow.
#[inline(never)]
#[allow(improper_ctypes_definitions)]
unsafe extern "C" fn media_program<T: Tracer>(p: &Params, media: Media, x: V3, d: V3, t: f32) -> Medium {
    unsafe { media.at::<T, true>(T::launched(p), x, d, t) }
}

/// Two words of four for each cell: least and greatest extinction (per metre and colour), and in `w` of
/// the first the brightest glow, in the second nothing.
pub const CELL: usize = 2;
/// places per side of a cell that [`measure`] looks at
const LOOKS: u32 = 4;

/// `MODE_CELLS`: look at the medium in cell (x, y / ny, y % ny) of `Params::cells[coarse]`. A highest value
/// that was only met by chance may be a little too low. The walk stays right then, see [`Media::walk`],
/// but not where it takes a place for empty that is not; so the looks reach a little into the neighbours.
pub unsafe fn measure<T: Tracer>(p: &Params, x: u32, y: u32) {
    unsafe {
        let c = &*aligned(p.cells.add(p.coarse as usize));
        let inst = &*aligned(p.instances.add(c.instance as usize));
        let (cy, cz) = (y % c.ny, y / c.ny);
        let i = (cz * c.ny + cy) * c.nx + x;
        let corner = v3(x as f32, cy as f32, cz as f32);
        let mut rng = Rng(hash(i ^ 0x9e37_79b9));
        let (mut lo, mut hi, mut glow) = (V3::splat(1e30), V3::ZERO, 0.0f32);
        let mut n = 0;
        while n < LOOKS * LOOKS * LOOKS {
            let at = v3((n % LOOKS) as f32 + rng.next(), (n / LOOKS % LOOKS) as f32 + rng.next(), (n / (LOOKS * LOOKS)) as f32 + rng.next());
            n += 1;
            // 0.1 of a cell beyond every side
            let q = corner + at * (1.2 / LOOKS as f32) - V3::splat(0.1);
            let q = c.lo + (q / c.per).max(V3::ZERO).min(c.size);
            let place = inst.object_to_world.point(q);
            let mut k = 0;
            while k < inst.slot_count {
                let index = *p.slots.add((inst.slots + k) as usize);
                let m = &*aligned(p.materials.add(index as usize));
                k += 1;
                if m.volume == !0 {
                    continue;
                }
                let one = if m.flags & MAT_THICK_STEPS != 0 { medium_program::<T>(p, m.volume, c.instance, place, v3(0.0, 0.0, 1.0), 0.0) } else { m.medium };
                let st = one.absorption.max(V3::ZERO) + one.scattering.max(V3::ZERO);
                (lo, hi, glow) = (lo.min(st), hi.max(st), max(glow, one.emission.max_component()));
            }
        }
        // it can be a little more or less between the looks
        let more = (hi - lo) * 0.1;
        let to = c.list.add(i as usize * CELL);
        *to = (lo - more).max(V3::ZERO).extend(glow);
        *to.add(1) = (hi + more).extend(0.0);
    }
}

/// A ray's way through the coarse grid of an object, cell by cell (Amanatides and Woo 1987).
#[derive(Clone, Copy)]
struct Way {
    /// metres to the next border on each axis, and from border to border
    next: V3,
    step: V3,
    at: [i32; 3],
    side: [i32; 3],
}
impl Way {
    #[inline(always)]
    unsafe fn new(p: &Params, c: &Cells, o: V3, d: V3) -> Way {
        unsafe {
            let inst = &*aligned(p.instances.add(c.instance as usize));
            let a = (inst.world_to_object.point(o) - c.lo) * c.per;
            let b = inst.world_to_object.vector(d) * c.per;
            let cell = |a: f32, n: u32| clamp(a, 0.0, n as f32 - 1.0) as i32;
            let at = [cell(a.x, c.nx), cell(a.y, c.ny), cell(a.z, c.nz)];
            let way = b.map(|b| if abs(b) > 1e-9 { 1.0 / b } else { 1e30 });
            let first = |a: f32, at: i32, b: f32, way: f32| if abs(b) > 1e-9 { max((at as f32 + (b > 0.0) as u32 as f32 - a) * way, 0.0) } else { 1e30 };
            let side = |b: f32| if b > 0.0 { 1 } else { -1 };
            Way { next: v3(first(a.x, at[0], b.x, way.x), first(a.y, at[1], b.y, way.y), first(a.z, at[2], b.z, way.z)), step: way.map(abs), at, side: [side(b.x), side(b.y), side(b.z)] }
        }
    }
    #[inline(always)]
    fn edge(&self) -> f32 {
        min(self.next.x, min(self.next.y, self.next.z))
    }
    #[inline(always)]
    fn advance(&mut self) {
        let n = self.next;
        if n.x <= n.y && n.x <= n.z {
            (self.next.x, self.at[0]) = (n.x + self.step.x, self.at[0] + self.side[0]);
        } else if n.y <= n.z {
            (self.next.y, self.at[1]) = (n.y + self.step.y, self.at[1] + self.side[1]);
        } else {
            (self.next.z, self.at[2]) = (n.z + self.step.z, self.at[2] + self.side[2]);
        }
    }
    /// Least and greatest extinction here, and the glow.
    #[inline(always)]
    unsafe fn look(&self, c: &Cells) -> (V3, V3, f32) {
        let cell = |a: i32, n: u32| if a < 0 { 0 } else if a >= n as i32 { n - 1 } else { a as u32 };
        let i = (cell(self.at[2], c.nz) * c.ny + cell(self.at[1], c.ny)) * c.nx + cell(self.at[0], c.nx);
        unsafe {
            let (a, b) = (*c.list.add(i as usize * CELL), *c.list.add(i as usize * CELL + 1));
            (a.xyz(), b.xyz(), a.w)
        }
    }
}
/// About how thick the medium is on this way, per metre, from the grid alone.
#[inline(always)]
unsafe fn thickness(p: &Params, (main, less, more, _): (u32, V3, V3, f32), o: V3, d: V3, len: f32) -> f32 {
    unsafe {
        let c = &*aligned(p.cells.add(main as usize));
        let mut way = Way::new(p, c, o, d);
        let (mut t, mut tau, mut round) = (0.0, 0.0, 0);
        // hardly anything is seen of what comes after
        while t < len && tau < 6.0 && round < 512 {
            round += 1;
            let (lo, hi, _) = way.look(c);
            let st = lo + hi + less + more;
            let edge = min(way.edge(), len);
            tau += (st.x + st.y + st.z) * (1.0 / 6.0) * max(edge - t, 0.0);
            t = max(edge, t);
            way.advance();
        }
        tau / max(t, 1e-9)
    }
}
impl Media {
    /// The grid to walk through, and what all other media here add to its values: least and greatest
    /// extinction, glow. The first is !0 if one of them has no grid.
    #[inline(always)]
    unsafe fn grid(&self, p: &Params) -> (u32, V3, V3, f32) {
        unsafe {
            let (mut main, mut lo, mut hi, mut glow) = (!0, V3::ZERO, V3::ZERO, 0.0f32);
            let mut add = |least: V3, most: V3, light: f32| (lo, hi, glow) = (lo + least, hi + most, max(glow, light));
            let thick = |m: &Medium| m.absorption.max(V3::ZERO) + m.scattering.max(V3::ZERO);
            if p.world.volume != !0 {
                if p.settings.flags & SET_THICK_STEPS != 0 {
                    return (!0, V3::ZERO, V3::ZERO, 0.0);
                }
                let m = &p.world.medium;
                add(thick(m), thick(m), m.emission.max_component());
            }
            let mut k = 0;
            while k < 3 {
                let e = match k {
                    0 => self.a,
                    1 => self.b,
                    _ => self.c,
                };
                k += 1;
                if e[0] == !0 {
                    continue;
                }
                let m = &*aligned(p.materials.add(e[1] as usize));
                if m.flags & MAT_THICK_STEPS == 0 {
                    let m = &m.medium;
                    add(thick(m), thick(m), m.emission.max_component());
                    continue;
                }
                let n = (*aligned(p.instances.add(e[0] as usize))).cells;
                if n == !0 {
                    return (!0, V3::ZERO, V3::ZERO, 0.0);
                }
                if main == !0 {
                    main = n;
                } else {
                    let c = &*aligned(p.cells.add(n as usize));
                    add(c.least, c.most, c.glow);
                }
            }
            (main, lo, hi, glow)
        }
    }

    /// [`Media::travel`] through an uneven medium whose bounds are known roughly. Places are drawn as if it were as
    /// thick as its thickest place in the cell; there it is asked how thick it really is. Where to stop:
    /// weighted tracking with one choice for all colours (Kutz et al. 2017). How much light gets through:
    /// residual ratio tracking (Novák et al. 2014), the middle between least and most exactly, what is more or
    /// less by chance. Both are right on average even if a place turns out thicker than the bound.
    #[inline(always)]
    unsafe fn walk<T: Tracer>(&self, p: &Params, (main, less, more, glows): (u32, V3, V3, f32), o: V3, d: V3, len: f32, w: V3, stop: bool, first: f32, rng: &mut Rng, mut look: f32) -> Travel {
        unsafe {
            let c = &*aligned(p.cells.add(main as usize));
            let mut way = Way::new(p, c, o, d);
            // light needs a look in every cell, however thin the medium is
            let often = 1.0 / min(way.step.x, min(way.step.y, way.step.z));
            let mut r = Travel { weight: V3::ZERO, glow: V3::ZERO, scatter: f32::INFINITY, g: 0.0, seen: V3::ZERO, seen_g: 0.0 };
            // extinction so far as the grid knows it, and what is certain of it; what chance makes of the
            // difference; the weight of a ray that may stop
            let (mut sure, mut rest, mut left) = (V3::ZERO, V3::ONE, V3::ONE);
            let mut t = 0.0;
            let mut goal = -ln(max(1.0 - first, 1e-7));
            let (mut lo, mut hi, mut glow) = way.look(c);
            let mut round = 0;
            'way: loop {
                let going = r.scatter == f32::INFINITY;
                let free = stop && going;
                // from cell to cell up to where the medium has to be asked. A loop of its own: rays that walk
                // together then also ask together, and asking is what takes the time
                let (rate, looking) = loop {
                    round += 1;
                    if round > 4096 {
                        break 'way;
                    }
                    let (least, most) = (lo + less, hi + more);
                    let rate = max(if free { most.max_component() } else { 0.5 * (most - least).max_component() }, if going && max(glow, glows) > 0.0 { often } else { 0.0 });
                    let edge = min(min(way.edge(), len), if look >= t { look } else { f32::INFINITY });
                    let ahead = max(edge - t, 0.0);
                    let here = goal < rate * ahead;
                    let by = if here { goal / rate } else { ahead };
                    sure += (least + most) * (0.5 * by);
                    t += by;
                    goal -= rate * by;
                    let looking = !here && look <= t;
                    if here || looking {
                        break (rate, looking);
                    }
                    if t >= len || (!free && look == f32::INFINITY && min(sure.x, min(sure.y, sure.z)) > 32.0) {
                        break 'way;
                    }
                    way.advance();
                    (lo, hi, glow) = way.look(c);
                };
                let known = (lo + less + hi + more) * 0.5;
                let m = media_program::<T>(p, *self, o + d * t, d, t);
                let st = m.absorption + m.scattering;
                if looking {
                    (r.seen, r.seen_g) = (sure.map(|x| exp(-x)) * rest * m.scattering, m.anisotropy);
                    look = f32::INFINITY;
                    if !going {
                        return r;
                    }
                    continue;
                }
                goal = -ln(max(1.0 - rng.next(), 1e-7));
                if going {
                    r.glow += (if stop { left } else { sure.map(|x| exp(-x)) * rest }) * m.emission * (1.0 / rate);
                }
                if free {
                    let (a, b) = (left * m.scattering, left * (V3::splat(rate) - st));
                    let (yes, no) = (w.dot(a), w.dot(b.map(abs)));
                    let share = yes / max(yes + no, 1e-30);
                    if rng.next() < share {
                        r.weight = a * (1.0 / (rate * share));
                        (r.scatter, r.g) = (t, m.anisotropy);
                        if look == f32::INFINITY {
                            return r;
                        }
                    } else {
                        left = b * (1.0 / (rate * max(1.0 - share, 1e-30)));
                    }
                }
                if !stop || look < f32::INFINITY {
                    rest = rest * (V3::ONE - (st - known) * (1.0 / rate));
                    // hardly anything comes through: half of the rays carry it
                    if !stop && look == f32::INFINITY && (sure.map(|x| exp(-x)) * rest).map(abs).max_component() < 0.05 {
                        if rng.next() < 0.5 {
                            rest = V3::ZERO;
                            break;
                        }
                        rest *= 2.0;
                    }
                }
            }
            if r.scatter == f32::INFINITY {
                r.weight = if stop { left } else { sure.map(|x| exp(-x)) * rest };
            }
            r
        }
    }
}
