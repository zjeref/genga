//! The path tracer.
//!
//! One loop per pixel; every turn follows one ray. A path that ends makes room for the next sample at
//! once: the threads of a GPU run in groups, and a group that waits for its longest path is idle.
//! Whatever lives across a ray has to be saved and loaded again each time, so [`Path`] is kept small:
//! what can be worked out again is not in it.

use crate::{bsdf::{self, Bsdf}, film, integrator::*, light::*, math::*, sampling::*, shade::*, subsurface::Walk, toon, trace::*, types::*, volume::Media};

// What a kernel can do beyond plain surfaces. Everything costs all rays something, so there are
// several kernels, see `integrator::kernel_of`.
/// light under the skin
pub const WITH_SKIN: u32 = 1;
/// shadows of leaves and coloured glass, glowing textures
pub const WITH_CLEAR: u32 = 2;
/// fog and smoke
pub const WITH_MEDIA: u32 = 4;
/// shadow catchers, toon materials, questions that are only known while a material runs
pub const WITH_RARE: u32 = 8;
/// materials that ask what is near them: the Ambient Occlusion node
pub const WITH_NEARBY: u32 = 16;
/// rays per question in mirrors
const FEW: u32 = 3;

/// The ray that is being followed, and its history.
struct Path {
    o: V3,
    d: V3,
    near: f32,
    far: f32,
    /// how much of the light it finds reaches the camera
    tp: V3,
    /// density with which the last bounce chose this direction; infinite = nothing else could find it
    pdf: f32,
    /// what this sample has seen so far
    light: V3,
    /// metres since the last bounce, through transparent surfaces
    travelled: f32,
    /// the ray as a thin cone, to pick texture detail
    width: f32,
    spread: f32,
    /// roughness that sharp surfaces are raised to
    smoothed: f32,
    /// normal at the last bounce, as the light tree saw it
    n: u32,
    /// for the denoiser: what mirrors have done to the colour of the surface seen in them
    tint: u32,
    /// `SEE_*` of what it can hit, `RAY_*` << 8, flags, share of diffuse light << 24
    is: u32,
    /// bounces: all, diffuse, glossy
    count: u32,
    /// through glass, through transparent surfaces, in media
    count2: u32,
    /// lamp whose light was counted last on this ray
    lamp: u32,
    /// number of the sample, turns << 20
    sample: u32,
    rng: Rng,
    walk: Walk,
    media: Media,
    /// light that the last turn found, if nothing is in the way: from a lamp to the surface, ...
    ask: Ask,
    /// ... and to a place in the medium before it
    ask_beam: Ask,
    /// the media that those two are in
    asked_in: Media,
}
/// A shadow ray that has yet to be traced. All rays of a turn start next to each other: whatever is alive
/// when a ray starts has to be saved, and here that is only the path.
struct Ask {
    o: V3,
    /// `value`: what the camera gets; `dist` 0 = nothing to ask
    to: Gathered,
    /// seen through a shadow catcher
    behind: bool,
}
impl Ask {
    const NOTHING: Ask = Ask { o: V3::ZERO, to: Gathered { dir: V3::ZERO, dist: 0.0, value: V3::ZERO, target: [!0; 2], shadow: true }, behind: false };
}
/// only emission counts from here on
const LAST: u32 = 1 << 16;
/// went through a shadow catcher
const CAUGHT: u32 = 1 << 17;
/// the denoiser knows colour and normal
const DESCRIBED: u32 = 1 << 18;
/// ... and the movement
const MOVED: u32 = 1 << 19;
/// the pixel is not transparent here
const COVERED: u32 = 1 << 20;
/// the last bounce: light only came from the side of the normal
const ONE_SIDED: u32 = 1 << 21;
/// the last bounce was in a medium, not on a surface
const FREE: u32 = 1 << 22;
/// the path has ended
const OVER: u32 = 1 << 23;

/// Bits of `InstanceData::sort` and the keys below [`SORT_FIRST`].
pub const SORT_BITS: u32 = 5;
/// one more: light that bounces off unseen runs other programs, see `MaterialData::far`
const UNSEEN: u32 = 1 << SORT_BITS;
pub const SORT_FIRST: u32 = 4;

/// steps under the skin in one go: sorting the threads after each one costs more than those that wait
const STEPS: u32 = 16;
const TURN: u32 = 1 << 20;
const MOST_TURNS: u32 = 4095;
/// counters have 10 bits each
const ONE: [u32; 3] = [1, 1 << 10, 1 << 20];
/// in `count2`: this bounce has used up its evenly spread numbers for media
const SPENT: u32 = 1 << 31;
pub const MOST_BOUNCES: u32 = 1000;

impl Path {
    #[inline(always)]
    fn has(&self, flag: u32) -> bool {
        self.is & flag != 0
    }
    #[inline(always)]
    fn ray(&self) -> u32 {
        self.is >> 8 & 0xff
    }
    #[inline(always)]
    fn become_ray(&mut self, mask: u32, ray: u32) {
        self.is = self.is & !0xffff | mask | ray << 8;
    }
    #[inline(always)]
    fn bounce(&self) -> u32 {
        self.count & 1023
    }
    #[inline(always)]
    fn diffuse(&self) -> u32 {
        self.count >> 10 & 1023
    }
    #[inline(always)]
    fn share(&self) -> f32 {
        (self.is >> 24) as f32 * (1.0 / 255.0)
    }
    /// The last bounce, as the light tree saw it.
    #[inline(always)]
    fn from(&self) -> Receiver {
        Receiver { p: self.o - self.d * self.travelled, n: unpack_dir(self.n), one_sided: self.has(ONE_SIDED), len: 0.0 }
    }
}

/// The numbers of the sample that a path belongs to.
#[inline(always)]
unsafe fn numbers(p: &Params, pixel: u32, sample: u32) -> Sampler {
    Sampler::new(pixel % p.width, pixel / p.width, sample, p.settings.log2_samples, p.settings.seed)
}
/// Where in the picture a sample lies.
#[inline(always)]
unsafe fn place(p: &Params, pixel: u32, s: &Sampler) -> V2 {
    let u = s.pair(DIM_FILTER);
    unsafe { v2((pixel % p.width) as f32 + 0.5 + film::filter(p, u.x), (pixel / p.width) as f32 + 0.5 + film::filter(p, u.y)) * p.coarse as f32 }
}
#[inline(always)]
unsafe fn start(p: &Params, pixel: u32, sample: u32) -> Path {
    unsafe {
        let s = numbers(p, pixel, sample);
        let cam = p.camera.ray(place(p, pixel, &s), v2(p.width as f32, p.height as f32), Some(s.pair(DIM_LENS)));
        Path {
            o: cam.o, d: cam.d, near: cam.near, far: cam.far, tp: V3::ONE, pdf: f32::INFINITY, light: V3::ZERO, travelled: 0.0, width: cam.width, spread: cam.spread, smoothed: 0.0, n: pack_dir(cam.d), tint: pack_color(V3::ONE),
            is: SEE_CAMERA | RAY_CAMERA << 8 | FREE, count: 0, count2: 0, lamp: !0, sample, rng: s.stream(0), walk: Walk::NONE, media: Media::NONE,
            ask: Ask::NOTHING, ask_beam: Ask::NOTHING, asked_in: Media::NONE,
        }
    }
}

/// Add `p.samples` samples to a pixel.
#[inline(always)]
pub unsafe fn pixel<T: Tracer, const F: u32>(p: &Params, tracer: &T, x: u32, y: u32) {
    unsafe {
        let pixel = y * p.width + x;
        let half = p.film.half.add(pixel as usize);
        let done = (*half).w;
        // finished already
        if done < 0.0 {
            return;
        }
        let mut rays = 0;
        let mut r = start(p, pixel, done as u32);
        loop {
            // ---- the shadow rays of the last turn
            let ask = core::mem::replace(&mut r.ask, Ask::NOTHING);
            answer::<T, F>(p, tracer, pixel, &mut r, ask, &mut rays);
            if F & WITH_MEDIA != 0 {
                let ask = core::mem::replace(&mut r.ask_beam, Ask::NOTHING);
                answer::<T, F>(p, tracer, pixel, &mut r, ask, &mut rays);
            }
            if r.has(OVER) {
                // ---- the sample is complete
                let f = &p.film;
                if !r.has(DESCRIBED) {
                    put(f.albedo, pixel, unpack_color(r.tint).extend(0.0));
                }
                put(f.color, pixel, r.light.extend(if r.has(COVERED) { 1.0 } else { 0.0 }));
                let sample = r.sample & (TURN - 1);
                if sample & 1 == 1 {
                    put(f.half, pixel, r.light.extend(0.0));
                }
                let next = sample + 1;
                if next >= (*half).w as u32 + p.samples {
                    break;
                }
                r = start(p, pixel, next);
            }
            r.sample += TURN;
            if !follow::<T, F>(p, tracer, pixel, &mut r, &mut rays) || r.sample >> 20 >= MOST_TURNS {
                r.is |= OVER;
            }
        }
        (*half).w += p.samples as f32;
        (*p.film.albedo.add(pixel as usize)).w += rays as f32;
    }
}
#[inline(always)]
unsafe fn put(b: *mut V4, pixel: u32, v: V4) {
    unsafe {
        let b = b.add(pixel as usize);
        *b = *aligned(b) + v;
    }
}
/// Light on its way to the camera, fireflies cut off. Broken numbers never get into the picture.
#[inline(always)]
fn tame(p: &Params, c: V3, indirect: bool) -> V3 {
    let limit = if indirect { p.settings.clamp_indirect } else { p.settings.clamp_direct };
    let sum = c.x + c.y + c.z;
    if !(sum > 0.0) || !sum.is_finite() { V3::ZERO } else if limit > 0.0 && sum > 3.0 * limit { c * (3.0 * limit / sum) } else { c }
}
#[inline(always)]
unsafe fn give<const F: u32>(p: &Params, pixel: u32, r: &mut Path, c: V3, indirect: bool, caught: bool) {
    let c = tame(p, c, indirect);
    if F & WITH_RARE == 0 || !caught {
        r.light += c;
    } else if c.max_component() > 0.0 {
        unsafe { put(p.film.behind, pixel, c.extend(0.0)) };
    }
}
/// Trace a shadow ray, and add its light if it arrives.
#[inline(always)]
unsafe fn answer<T: Tracer, const F: u32>(p: &Params, tracer: &T, pixel: u32, r: &mut Path, ask: Ask, rays: &mut u32) {
    unsafe {
        let g = &ask.to;
        if !(g.dist > 0.0) {
            return;
        }
        *rays += 1;
        if tracer.blocked(ask.o, g.dir, 0.0, g.dist * 0.9999, SEE_SHADOW | SEE_CUT) {
            return;
        }
        let mut light = g.value;
        if F & WITH_CLEAR != 0 && p.settings.flags & SET_CLEAR_SHADOWS != 0 {
            light *= see_through::<T, F>(p, tracer, ask.o, g, r.asked_in, &mut r.rng, rays);
        }
        if F & WITH_RARE != 0 && ask.behind {
            put(p.film.behind, pixel, light.extend(0.0));
        } else {
            r.light += light;
        }
    }
}
#[inline(always)]
unsafe fn cover<const F: u32>(p: &Params, pixel: u32, r: &mut Path) {
    if F & WITH_RARE != 0 && r.has(CAUGHT) {
        unsafe { put(p.film.behind, pixel, v4(0.0, 0.0, 0.0, 1.0)) };
    } else {
        r.is |= COVERED;
    }
}

/// A point where light changes direction.
struct Vertex {
    bsdf: Bsdf,
    front: V3,
    back: V3,
    catcher: bool,
    /// in a medium, not on a surface
    free: bool,
    width: f32,
    /// medium under the skin, and the factor for going there
    skin: Option<(Walk, V3)>,
    instance: u32,
    material: u32,
    backfacing: bool,
}

/// Follow the ray, shade what it meets, choose where to go on and ask a light. False: the path ends.
#[inline(always)]
unsafe fn follow<T: Tracer, const F: u32>(p: &Params, tracer: &T, pixel: u32, r: &mut Path, rays: &mut u32) -> bool {
    unsafe {
        r.asked_in = r.media;
        let walking = F & WITH_SKIN != 0 && r.walk.instance != !0;
        let mut steps = 0;
        let mut lost = false;
        let hit = loop {
            if walking {
                (r.near, r.far) = (0.0, r.walk.distance(r.tp, &mut r.rng));
            }
            let hit = tracer.closest(r.o, r.d, r.near, r.far, if walking { 0xff } else { r.is & 0xff });
            *rays += 1;
            steps += 1;
            if !walking || !hit.is_miss() || steps >= STEPS {
                break hit;
            }
            if !step(p, r, &hit) {
                lost = true;
                break hit;
            }
        };
        // threads that do the same go on together
        let key = if walking {
            if hit.is_miss() { 1 } else { 2 }
        } else if hit.is_miss() {
            0
        } else if hit.instance >= p.lights.first_instance {
            3
        } else {
            (*p.instances.add(hit.instance as usize)).sort | if r.ray() & RAY_DIFFUSE != 0 { UNSEEN } else { 0 }
        };
        tracer.reorder(key, SORT_BITS + 1);
        let set = &p.settings;
        let size = v2(p.width as f32, p.height as f32);
        let bounce = r.bounce();

        let v: Vertex = 'vertex: {
            if walking {
                // under the skin until out again; leaves it like chalk
                if lost || !step(p, r, &hit) {
                    return false;
                }
                if hit.instance != r.walk.instance {
                    return true;
                }
                let (s, _) = locate(p, &*aligned(p.instances.add(hit.instance as usize)), &hit, r.d, hit.t, r.width, RAY_DIFFUSE | RAY_REFLECTION, bounce, v2(0.0, 0.0), true);
                r.walk = Walk::NONE;
                r.become_ray(r.is & 0xff, RAY_DIFFUSE | RAY_REFLECTION);
                break 'vertex Vertex { bsdf: Bsdf::lambert(s.input.normal, s.input.geo_normal), front: s.front(), back: s.back(), catcher: false, free: false, width: r.width, skin: None, instance: hit.instance, material: s.material, backfacing: false };
            }

            // ---- media between here and there
            if F & WITH_MEDIA != 0 && set.flags & SET_VOLUMES != 0 && (p.world.volume != !0 || !r.media.is_empty()) {
                let end = if hit.is_miss() { r.far } else { hit.t };
                let (from, len) = (r.o + r.d * r.near, clamp(end - r.near, 0.0, Media::FARTHEST));
                let (caught, live) = (r.has(CAUGHT), !r.has(LAST));
                let (u, uv, pick, first) = if r.count2 & SPENT != 0 {
                    (v2(r.rng.next(), r.rng.next()), v2(r.rng.next(), r.rng.next()), r.rng.next(), r.rng.next())
                } else {
                    r.count2 |= SPENT;
                    let (s, dims) = (numbers(p, pixel, r.sample & (TURN - 1)), DIM_BOUNCE + bounce * DIMS);
                    let pick = s.pair(dims + D_FOG_PICK);
                    (s.pair(dims + D_FOG), s.pair(dims + D_FOG_UV), pick.x, pick.y)
                };
                // every ray collects the light on its way, see `beam`; stopping there is only for further bounces
                let stop = if live && r.count2 >> 20 & 1023 < set.volume_bounces { 1.0 } else { 0.0 };
                let mut asked = None;
                let t = r.media.travel::<T, true>(p, from, r.d, len, r.tp, stop, first, &mut r.rng, |sigma, g| {
                    if live {
                        asked = beam(p, from, r.d, len, sigma, g, u, uv, pick);
                    }
                    asked.as_ref().map_or(f32::INFINITY, |a: &(f32, Gathered)| a.0)
                });
                if let Some((at, g)) = asked {
                    let light = r.tp * g.value * t.seen * hg(r.d.dot(g.dir), t.seen_g);
                    r.ask_beam = later::<F>(p, pixel, r, from + r.d * at, g, light, bounce > 0, caught);
                }
                give::<F>(p, pixel, r, r.tp * t.glow, bounce > 1, caught);
                r.tp *= t.weight;
                if t.scatter < f32::INFINITY {
                    let q = r.o + r.d * (r.near + t.scatter);
                    if bounce == 0 {
                        cover::<F>(p, pixel, r);
                    }
                    if !r.has(DESCRIBED) {
                        r.is |= DESCRIBED;
                        put(p.film.albedo, pixel, unpack_color(r.tint).extend(0.0));
                    }
                    r.count2 += ONE[2];
                    break 'vertex Vertex { bsdf: Bsdf::phase(-r.d, t.g), front: q, back: q, catcher: false, free: true, width: r.width, skin: None, instance: !0, material: 0, backfacing: false };
                }
            }

            // ---- nothing hit
            if hit.is_miss() {
                if !r.has(MOVED) && bounce == 0 {
                    let m = place(p, pixel, &numbers(p, pixel, r.sample & (TURN - 1))) - p.camera.project(r.d, true, true, size);
                    put(p.film.motion, pixel, v4(m.x, m.y, 0.0, 0.0));
                    put(p.film.normal, pixel, v4(0.0, 0.0, 0.0, 1e10));
                }
                let sky = sky::<T>(p, r);
                if !r.has(DESCRIBED) {
                    r.is |= DESCRIBED;
                    put(p.film.albedo, pixel, (unpack_color(r.tint) * sky.min(V3::ONE)).extend(0.0));
                }
                if bounce == 0 {
                    if set.flags & SET_TRANSPARENT_FILM != 0 {
                        let a = 1.0 - (r.tp.x + r.tp.y + r.tp.z) * (1.0 / 3.0);
                        put(if F & WITH_RARE != 0 && r.has(CAUGHT) { p.film.behind } else { p.film.color }, pixel, v4(0.0, 0.0, 0.0, a));
                        return false;
                    }
                    cover::<F>(p, pixel, r);
                }
                give::<F>(p, pixel, r, r.tp * sky, bounce > 1, r.has(CAUGHT));
                return false;
            }

            // ---- a lamp: rays see it and pass
            if hit.instance >= p.lights.first_instance {
                let index = *p.lights.of_instance.add((hit.instance - p.lights.first_instance) as usize);
                let l = &*aligned(p.lights.list.add(index as usize));
                // the stand-in is met twice, on the way in and out; count the light once
                let bounced = r.pdf < f32::INFINITY;
                let from = r.from();
                let t = l.intersect(if bounced { from.p } else { r.o }, r.d, 0.0).map(|t| t - if bounced { r.travelled } else { 0.0 });
                let inside = l.radius > 0.0 && (r.o - l.position).length_sq() < 1.3 * l.radius * l.radius;
                if let Some(t) = t.filter(|t| *t > 0.0 && (*t >= hit.t * 0.9999 || (inside && r.lamp != hit.instance))) {
                    r.lamp = hit.instance;
                    let w = if !bounced { 1.0 } else if F & WITH_MEDIA != 0 && r.has(FREE) { 0.0 } else { mis(r.pdf, density(p, &from, index) * l.pdf(from.p, r.d, r.travelled + t)) };
                    let share = mix(l.specular, l.diffuse, r.share());
                    give::<F>(p, pixel, r, r.tp * l.seen(r.d) * (w * share), bounce > 1, r.has(CAUGHT));
                }
                r.near = hit.t * (1.0 + 2e-6) + 1e-7;
                return true;
            }

            // ---- a surface
            let inst = &*aligned(p.instances.add(hit.instance as usize));
            let clears = r.count2 >> 10 & 1023;
            let sampler = numbers(p, pixel, r.sample & (TURN - 1));
            let rnd = if clears > 0 { v2(r.rng.next(), r.rng.next()) } else { sampler.pair(DIM_BOUNCE + bounce * DIMS + D_SHADER) };
            let alpha_rnd = r.rng.next();
            let width = r.width + r.spread * hit.t;
            let ray = r.ray();
            let given = asked_ahead::<T, F>(p, tracer, inst, &hit, r, rnd);
            let (s, _) = locate(p, inst, &hit, r.d, r.travelled + hit.t, width, ray, bounce, rnd, false);
            let m = &*aligned(p.materials.add(s.material as usize));
            let unseen = ray & RAY_DIFFUSE != 0;
            let c = if m.flags & (if unseen { MAT_CONSTANT | MAT_VOLUME_ONLY | MAT_FAR_CONSTANT } else { MAT_CONSTANT | MAT_VOLUME_ONLY }) != 0 {
                constant(p, &s, false)
            } else {
                program::<T, F>(p, tracer, inst, &hit, r.d, r.travelled + hit.t, width, ray, bounce, rnd, if unseen { m.far } else { m.start }, false, given)
            };
            let i = &s.input;

            // ---- does it let the ray through? What is drawn is in another layer
            let other = F & WITH_RARE != 0 && set.flags & SET_LAYERS != 0 && ray & RAY_CAMERA != 0 && (m.flags & MAT_TRACED == 0 || c.kind == CLOSURE_TOON);
            let gone = other || absent(m, i);
            let clear = gone || c.kind == CLOSURE_TRANSPARENT;
            let holdout = inst.flags & INST_HOLDOUT != 0 && ray & RAY_CAMERA != 0;
            if !holdout && (clear || alpha_rnd >= c.alpha) {
                if c.kind == CLOSURE_TRANSPARENT && !gone && alpha_rnd < c.alpha {
                    give::<F>(p, pixel, r, r.tp * c.emission, bounce > 1, r.has(CAUGHT));
                    r.tp *= c.weight * c.color;
                }
                // (what is drawn does not count as a transparent surface)
                r.count2 += if other { 0 } else { ONE[1] };
                if (!other && clears + 1 > set.transparent_bounces) || r.tp.max_component() < 1e-6 {
                    if bounce == 0 {
                        cover::<F>(p, pixel, r);
                    }
                    return false;
                }
                if F & WITH_MEDIA != 0 && m.volume != !0 {
                    r.media.cross(hit.instance, s.material, i.backfacing == 0.0);
                }
                r.o = s.back();
                r.travelled += hit.t;
                r.far -= hit.t;
                r.near = 0.0;
                r.width = width;
                return true;
            }

            if !r.has(MOVED) && bounce == 0 {
                r.is |= MOVED;
                let m = place(p, pixel, &sampler) - p.camera.project(before(p, inst, &hit), false, true, size);
                put(p.film.motion, pixel, v4(m.x, m.y, 0.0, 0.0));
                put(p.film.normal, pixel, v4(0.0, 0.0, 0.0, p.camera.depth(i.position)));
            }
            if holdout || c.kind == CLOSURE_HOLDOUT {
                return false;
            }
            if bounce == 0 && p.world.mist_depth > 0.0 {
                let m = mist(p, p.camera.depth(i.position));
                give::<F>(p, pixel, r, r.tp * p.world.mist_color * m, false, r.has(CAUGHT));
                r.tp *= 1.0 - m;
            }
            let catcher = F & WITH_RARE != 0 && inst.flags & INST_CATCHER != 0 && ray & RAY_CAMERA != 0;
            if bounce == 0 && !catcher {
                cover::<F>(p, pixel, r);
            }

            // ---- light
            let painted = F & WITH_RARE != 0 && c.kind == CLOSURE_TOON;
            let bsdf = if catcher { Bsdf::lambert(i.normal, i.geo_normal) } else { Bsdf::new(p.tables, &c, i.geo_normal, i.incoming, i.backfacing > 0.0, r.smoothed) };
            if c.emission.max_component() > 0.0 && !catcher {
                let mut w = 1.0;
                if r.pdf < f32::INFINITY && inst.lights != !0 {
                    let index = *p.lights.of_triangle.add((inst.lights + hit.prim) as usize);
                    if index != !0 {
                        let (l, from) = (&*aligned(p.lights.list.add(index as usize)), r.from());
                        w = if F & WITH_MEDIA != 0 && r.has(FREE) { 0.0 } else { mis(r.pdf, density(p, &from, index) * l.pdf(from.p, r.d, r.travelled + hit.t)) };
                    }
                }
                give::<F>(p, pixel, r, r.tp * bsdf.under * c.emission * w, bounce > 1, r.has(CAUGHT));
            }
            r.tp *= c.weight;
            if !r.has(DESCRIBED) && !catcher {
                let a = if painted { c.color } else { bsdf.albedo() } * c.weight;
                let tint = unpack_color(r.tint);
                if bsdf.is_mirror() && bounce < 4 {
                    r.tint = pack_color(tint * a);
                } else {
                    r.is |= DESCRIBED;
                    put(p.film.albedo, pixel, (tint * (a + c.emission.min(V3::ONE)).min(V3::ONE)).extend(0.0));
                    put(p.film.normal, pixel, bsdf.n.extend(0.0));
                }
            }
            if r.has(LAST) {
                return false;
            }
            if painted {
                let u = v2(r.rng.next(), r.rng.next());
                let (light, _, n) = toon::shade(p, tracer, &toon::dress(p, &c, m, i, hit.instance), s.front(), i.incoming, u, false, size);
                *rays += n;
                give::<F>(p, pixel, r, r.tp * light, bounce > 1, r.has(CAUGHT));
                return false;
            }
            let skin = if F & WITH_SKIN != 0 && bsdf.p_subsurface > 0.0 {
                let color = c.color.max(V3::splat(1e-4));
                Some((Walk::new(c.color, c.subsurface_radius, c.subsurface_anisotropy, hit.instance), bsdf.subsurface / color))
            } else {
                None
            };
            Vertex { bsdf, front: s.front(), back: s.back(), catcher, free: false, width, skin, instance: hit.instance, material: s.material, backfacing: i.backfacing > 0.0 }
        };

        // ================ a vertex: gather light, choose where to go
        let sampler = numbers(p, pixel, r.sample & (TURN - 1));
        let dims = DIM_BOUNCE + bounce * DIMS;
        let n = pack_dir(v.bsdf.n);
        let at = Receiver { p: v.front, n: unpack_dir(n), one_sided: !v.bsdf.transmits(), len: 0.0 };
        // (light that falls on a medium is found on the way, see `beam`)
        let direct = if v.free || v.bsdf.is_singular() { None } else { gather(p, &at, &v.bsdf, v.catcher, sampler.pair(dims + D_LIGHT), sampler.pair(dims + D_LIGHT_UV)) };
        let tp = r.tp;
        let (indirect, caught) = (bounce > 0, r.has(CAUGHT));

        // the next piece of the path, before the shadow ray: then the surface need not be remembered
        let mut ends = r.has(LAST);
        if v.catcher {
            // straight on; what lies behind is darkened at the end by the light that was missing
            r.is |= CAUGHT;
            (r.o, r.near, r.far) = (v.back, 0.0, f32::INFINITY);
        } else {
            let u = sampler.pair(dims + D_LOBE);
            let uv = sampler.pair(dims + D_DIR);
            (r.width, r.near, r.far, r.travelled, r.lamp) = (v.width, 0.0, f32::INFINITY, 0.0, !0);
            r.count += ONE[0];
            r.count2 &= !SPENT;
            r.n = n;
            r.is = r.is & !(ONE_SIDED | FREE) | if at.one_sided { ONE_SIDED } else { 0 } | if v.free { FREE } else { 0 };
            if let (true, Some((walk, k)), true) = (F & WITH_SKIN != 0, v.skin, u.x < v.bsdf.p_subsurface) {
                r.tp *= k * (1.0 / v.bsdf.p_subsurface);
                r.walk = walk;
                (r.o, r.d) = (v.back, v.bsdf.enter(uv));
                r.count += ONE[1];
                ends |= r.diffuse() > set.diffuse_bounces;
            } else {
                let s = v.bsdf.sample(u.x, uv);
                r.tp *= s.weight;
                r.d = s.wi;
                r.pdf = s.pdf;
                r.is = r.is & 0x00ff_ffff | ((s.diffuse_share * 255.0 + 0.5) as u32) << 24;
                let passes = s.ray & RAY_TRANSMISSION != 0;
                r.o = if passes { v.back } else { v.front };
                if F & WITH_MEDIA != 0 && passes && (*p.materials.add(v.material as usize)).volume != !0 {
                    r.media.cross(v.instance, v.material, !v.backfacing);
                }
                ends |= s.ray == 0 || !(r.tp.max_component() > 0.0);
                // a sharp reflection after a dull one: caustics
                ends |= set.flags & SET_NO_CAUSTICS != 0 && r.diffuse() > 0 && s.ray & RAY_GLOSSY != 0;
                let (mask, last) = if F & WITH_MEDIA != 0 && v.free {
                    // the last ray only finds light, it does not scatter again
                    (SEE_CAMERA | SEE_DIFFUSE, r.count2 >> 20 & 1023 > set.volume_bounces)
                } else if s.ray & RAY_DIFFUSE != 0 {
                    r.count += ONE[1];
                    (SEE_DIFFUSE, r.diffuse() > set.diffuse_bounces)
                } else if passes {
                    r.count2 += ONE[0];
                    (SEE_TRANSMISSION, r.count2 & 1023 > set.transmission_bounces)
                } else {
                    r.count += ONE[2];
                    (SEE_GLOSSY, r.count >> 20 > set.glossy_bounces)
                };
                r.become_ray(mask, s.ray);
                if last || bounce + 1 > set.max_bounces {
                    r.is |= LAST;
                }
                r.smoothed = max(r.smoothed, 0.4 * set.blur_glossy * s.roughness * s.roughness);
                r.spread += 0.25 * s.roughness * s.roughness;
                let fast = set.flags & SET_FAST != 0;
                if bounce + 1 > if fast { 1 } else { 2 } && !r.has(LAST) {
                    let m = max(r.tp.max_component(), 0.0);
                    let q = clamp(if fast { m } else { sqrt(m) }, 0.05, 1.0);
                    ends |= r.rng.next() >= q;
                    r.tp *= 1.0 / q;
                }
            }
        }

        // ---- shadow ray
        if let Some(g) = direct {
            let o = if g.dir.dot(v.bsdf.n) > 0.0 { v.front } else { v.back };
            let light = tp * g.value;
            if v.catcher {
                // leaves and the like count as solid here
                let lit = !g.shadow || !tracer.blocked(o, g.dir, 0.0, g.dist * 0.9999, SEE_SHADOW | SEE_SHADOW_CLEAR);
                *rays += g.shadow as u32;
                let e = light.luminance();
                put(p.film.caught, pixel, v4(if lit { e } else { 0.0 }, e, 0.0, 0.0));
            } else {
                r.ask = later::<F>(p, pixel, r, o, g, light, indirect, caught);
            }
        }
        if v.catcher {
            put(p.film.caught, pixel, v4(0.0, 0.0, 1.0, 0.0));
        }
        !ends
    }
}

/// One step of a walk inside an object: turn in the medium, or arrive at a surface. False: given up.
#[inline(always)]
unsafe fn step(p: &Params, r: &mut Path, hit: &Hit) -> bool {
    r.walk.steps += 1;
    if hit.is_miss() {
        r.tp *= r.walk.weight(r.tp, r.far, true);
        r.o += r.d * r.far;
        let (t, b) = r.d.frame();
        let w = henyey_greenstein(v2(r.rng.next(), r.rng.next()), r.walk.g);
        r.d = (t * w.x + b * w.y + r.d * w.z).normalize();
        let q = if r.walk.steps > 8 { min(r.tp.max_component(), 1.0) } else { 1.0 };
        if r.walk.steps > p.settings.walk_steps || r.rng.next() >= q {
            return false;
        }
        r.tp *= 1.0 / q;
        return true;
    }
    r.tp *= r.walk.weight(r.tp, hit.t, false);
    if hit.instance == r.walk.instance {
        return true;
    }
    // something else is inside the wax: ignore it
    r.o += r.d * (hit.t * (1.0 + 2e-6) + 1e-7);
    r.walk.steps <= p.settings.walk_steps
}

/// The answer of a surface program. `given`: see [`asked_ahead`].
#[inline(always)]
unsafe fn program<T: Tracer, const F: u32>(p: &Params, tracer: &T, inst: &InstanceData, hit: &Hit, d: V3, travelled: f32, width: f32, ray: u32, depth: u32, rnd: V2, start: u32, through: bool, given: V4) -> Closure {
    unsafe {
        if F & WITH_RARE != 0 {
            let (mut s, corners) = locate(p, inst, hit, d, travelled, width, ray, depth, rnd, false);
            detail(p, inst, hit, &mut s, &corners, v2(p.width as f32, p.height as f32));
            return answered(tracer, s.off, rnd, |answers, known| input_program::<T>(p, s.input, start, through, given, answers, known));
        }
        if F & WITH_NEARBY != 0 {
            return given_program::<T>(p, *hit, d, travelled, width, ray, depth, rnd, start, through, given);
        }
        surface_program::<T>(p, *hit, d, travelled, width, ray, depth, rnd, start, through)
    }
}
/// What the material at `hit` asks about its surroundings. This comes first, while nothing of the surface has
/// to be kept over the rays. Only what is seen, directly or in a mirror, gets answers.
#[inline(always)]
unsafe fn asked_ahead<T: Tracer, const F: u32>(p: &Params, tracer: &T, inst: &InstanceData, hit: &Hit, r: &Path, rnd: V2) -> V4 {
    unsafe {
        if F & WITH_NEARBY == 0 || inst.flags & INST_ASKS == 0 || r.ray() & RAY_DIFFUSE != 0 {
            return V4::splat(1.0);
        }
        let (s, _) = locate(p, inst, hit, r.d, 0.0, 0.0, 0, 0, rnd, false);
        ahead(p, tracer, (*p.materials.add(s.material as usize)).asks, &s, rnd, if r.ray() & RAY_CAMERA != 0 { Question::MANY } else { FEW })
    }
}

/// `light` from `g` reaches the camera if it gets to `o`: the next turn finds out.
#[inline(always)]
unsafe fn later<const F: u32>(p: &Params, pixel: u32, r: &mut Path, o: V3, g: Gathered, light: V3, indirect: bool, caught: bool) -> Ask {
    unsafe {
        if !g.shadow {
            give::<F>(p, pixel, r, light, indirect, caught);
            return Ask::NOTHING;
        }
        let light = tame(p, light, indirect);
        Ask { o, to: Gathered { dist: if light.max_component() > 0.0 { g.dist } else { 0.0 }, value: light, ..g }, behind: F & WITH_RARE != 0 && caught }
    }
}

/// How much of the light of `g` gets through leaves, coloured glass and fog; for a glowing surface with
/// a texture also how bright the spot is that the ray aims at, relative to the average.
#[inline(always)]
unsafe fn see_through<T: Tracer, const F: u32>(p: &Params, tracer: &T, mut o: V3, g: &Gathered, mut media: Media, rng: &mut Rng, rays: &mut u32) -> V3 {
    unsafe {
        let aimed = g.target[0] != !0;
        let mut far = if aimed { g.dist * 1.001 } else { g.dist * 0.9999 };
        let mut light = V3::ONE;
        let mut count = 0;
        loop {
            let hit = tracer.closest(o, g.dir, 0.0, far, SEE_SHADOW_CLEAR);
            *rays += 1;
            if F & WITH_MEDIA != 0 && p.settings.flags & SET_VOLUMES != 0 && (p.world.volume != !0 || !media.is_empty()) {
                light *= media.travel::<T, false>(p, o, g.dir, min(if hit.is_miss() { far } else { hit.t }, Media::FARTHEST), V3::ONE, 0.0, rng.next(), rng, |_, _| f32::INFINITY).weight;
            }
            if hit.is_miss() {
                return if aimed { V3::ZERO } else { light };
            }
            let inst = &*aligned(p.instances.add(hit.instance as usize));
            let rnd = v2(rng.next(), rng.next());
            let (s, _) = locate(p, inst, &hit, g.dir, hit.t, 0.0, RAY_SHADOW, 0, rnd, false);
            let m = &*aligned(p.materials.add(s.material as usize));
            let here = hit.instance == g.target[0] && hit.prim == g.target[1];
            let gone = absent(m, &s.input);
            if !here && !gone && m.flags & MAT_CLEAR == 0 {
                return V3::ZERO;
            }
            if !gone || here {
                let c = if m.flags & (MAT_CONSTANT | MAT_VOLUME_ONLY) != 0 {
                    constant(p, &s, !here)
                } else {
                    // where holes or light depend on what is near, the slow kernel is at work
                    let given = if F & WITH_RARE != 0 { ahead(p, tracer, m.asks, &s, rnd, Question::MANY) } else { V4::splat(1.0) };
                    program::<T, F>(p, tracer, inst, &hit, g.dir, hit.t, 0.0, RAY_SHADOW, 0, rnd, if here { m.start } else { m.shadow }, !here, given)
                };
                if here {
                    let l = &*p.lights.list.add(*p.lights.of_triangle.add((inst.lights + hit.prim) as usize) as usize);
                    let average = max((l.radiance.x + l.radiance.y + l.radiance.z) * (1.0 / 3.0), 1e-20);
                    let under = if bsdf::is_covered(&c) { bsdf::under(p.tables, &c, s.input.geo_normal, s.input.incoming) } else { V3::ONE };
                    return light * under * c.emission * (c.alpha / average);
                }
                light *= c.color;
            }
            count += 1;
            if light.max_component() < 1e-5 || count > p.settings.transparent_bounces {
                return V3::ZERO;
            }
            if F & WITH_MEDIA != 0 && m.volume != !0 {
                media.cross(hit.instance, s.material, s.input.backfacing == 0.0);
            }
            o = s.back();
            far -= hit.t;
        }
    }
}

/// Radiance from beyond the scene.
#[inline(always)]
unsafe fn sky<T: Tracer>(p: &Params, r: &Path) -> V3 {
    unsafe {
        let w = &p.world;
        let sharp = r.pdf == f32::INFINITY;
        if !sharp && r.has(FREE) {
            // `beam` has counted it
            return V3::ZERO;
        }
        let mut c = if sharp {
            backdrop::<T>(p, r.d, r.ray(), r.bounce(), r.spread)
        } else if w.map.is_null() {
            w.constant
        } else {
            w.radiance(r.d) * mis(r.pdf, w.pdf(r.d))
        };
        // suns as rays see them; the camera does not
        if r.bounce() > 0 {
            let (l, from) = (&p.lights, r.from());
            let mut k = 0;
            while k < l.sun_count {
                let index = l.local_count + k;
                k += 1;
                let s = &*l.list.add(index as usize);
                // 1 - cos without cancellation
                let off = 0.5 * (r.d - s.position).length_sq();
                if s.has(LIGHT_HITTABLE) && off < s.sun_size && !(sharp && s.has(LIGHT_IN_SKY))  {
                    let w = if sharp { 1.0 } else { mis(r.pdf, density(p, &from, index) * s.pdf(from.p, r.d, 0.0)) };
                    c += s.radiance * (w * mix(s.specular, s.diffuse, r.share()));
                }
            }
        }
        c
    }
}

/// How often light `index` is among the candidates of [`gather`], on average.
#[inline(always)]
unsafe fn density(p: &Params, from: &Receiver, index: u32) -> f32 {
    unsafe {
        let l = &p.lights;
        if index >= l.local_count {
            return if l.sun_count <= LOOK_AT_ALL { 1.0 } else { LOOK_AT_ALL as f32 / l.sun_count as f32 };
        }
        if index < l.alone { 1.0 } else { l.draws() as f32 * l.pick_pdf(from, index) }
    }
}

struct Gathered {
    dir: V3,
    dist: f32,
    /// light sent on to the viewer if nothing is in the way, divided by the odds of choosing it
    value: V3,
    target: [u32; 2],
    shadow: bool,
}
/// Look at several lights, keep one in proportion to what it would contribute.
#[inline(always)]
unsafe fn gather(p: &Params, at: &Receiver, bsdf: &Bsdf, catcher: bool, u: V2, uv: V2) -> Option<Gathered> {
    unsafe {
        let l = &p.lights;
        let few = l.sun_count <= LOOK_AT_ALL;
        let from_tree = l.draws();
        let locals = l.alone + from_tree;
        let suns = if few { l.sun_count } else { LOOK_AT_ALL };
        // a sky of one colour is found by the bounces alone, except on shadow catchers
        let skies = if !p.world.map.is_null() || (catcher && p.world.constant.max_component() > 0.0) { 1 } else { 0 };
        let n = locals + suns + skies;
        let mut best = Gathered { dir: V3::ZERO, dist: 0.0, value: V3::ZERO, target: [!0; 2], shadow: true };
        let (mut sum, mut best_w, mut choice) = (0.0f32, 0.0f32, u.y);
        let mut k = 0;
        while k < n {
            let shift = k as f32;
            k += 1;
            let uv = v2(fract(uv.x + shift * 0.754_877_7), fract(uv.y + shift * 0.569_840_3));
            let (mut diffuse, mut specular, mut flags, mut target) = (1.0, 1.0, LIGHT_SHADOW | LIGHT_HITTABLE, [!0; 2]);
            let (t, often);
            if k <= locals + suns {
                let index;
                if k <= locals {
                    if k <= l.alone {
                        (index, often) = (k - 1, 1.0);
                    } else {
                        let (i, pr) = l.pick(at, fract(u.x + shift / from_tree as f32));
                        (index, often) = (i, pr * from_tree as f32);
                    }
                } else if few {
                    (index, often) = (l.local_count + k - 1 - locals, 1.0);
                } else {
                    let s = (u.x * l.sun_count as f32) as u32 + (k - 1 - locals) * l.sun_count / suns;
                    (index, often) = (l.local_count + s % l.sun_count, suns as f32 / l.sun_count as f32);
                }
                if often <= 0.0 {
                    continue;
                }
                let light = &*aligned(l.list.add(index as usize));
                t = light.sample(at.p, uv);
                (diffuse, specular, flags) = (light.diffuse, light.specular, light.flags);
                if light.has(LIGHT_TEXTURED) {
                    target = [light.instance, light.prim];
                }
            } else {
                often = 1.0;
                t = if p.world.map.is_null() {
                    let c = cosine_hemisphere(uv);
                    let (x, y) = at.n.frame();
                    Towards { dir: x * c.x + y * c.y + at.n * c.z, dist: f32::INFINITY, radiance: p.world.constant, pdf: c.z * INV_PI }
                } else {
                    p.world.sample(uv)
                };
                if p.world.map.is_null() {
                    flags = LIGHT_SHADOW;
                }
            }
            if !(t.pdf > 0.0) || t.radiance.max_component() <= 0.0 {
                continue;
            }
            let e = bsdf.eval(t.dir);
            let mut f = (e.diffuse * diffuse + e.specular * specular) * t.radiance;
            if t.pdf < f32::INFINITY {
                let d = t.pdf * often;
                f *= if flags & LIGHT_HITTABLE != 0 && !catcher { mis(d, e.pdf) / d } else { 1.0 / d };
            } else {
                f *= 1.0 / often;
            }
            let w = f.x + f.y + f.z;
            if !(w > 0.0) || !w.is_finite() {
                continue;
            }
            sum += w;
            let c = choice * sum;
            if c < w {
                choice = c / w;
                best_w = w;
                best = Gathered { dir: t.dir, dist: t.dist, value: f, target, shadow: flags & LIGHT_SHADOW != 0 };
            } else {
                choice = min((c - w) / (sum - w), 0.999_999_94);
            }
        }
        if best_w <= 0.0 {
            return None;
        }
        best.value *= sum / best_w;
        Some(best)
    }
}

/// The light that shines on a piece of a ray through a medium: choose a lamp, or the sky, and a place on
/// the ray where to ask for it. Close to a lamp the light changes quickly, so places are chosen by the angle
/// at which the lamp sees the ray (Kulla and Fajardo 2012), or by how far one can see in a medium of
/// extinction `sigma` (0 = it changes on the way: anywhere). `value` still lacks the medium itself.
#[inline(always)]
unsafe fn beam(p: &Params, o: V3, d: V3, len: f32, sigma: f32, g: f32, u: V2, uv: V2, mut choice: f32) -> Option<(f32, Gathered)> {
    unsafe {
        let (l, sky) = (&p.lights, &p.world);
        let few = l.sun_count <= LOOK_AT_ALL;
        let from_tree = l.draws();
        let locals = l.alone + from_tree;
        let suns = if few { l.sun_count } else { LOOK_AT_ALL };
        let n = locals + suns + (!sky.map.is_null() || sky.constant.max_component() > 0.0) as u32;
        if n == 0 || !(len > 0.0) {
            return None;
        }
        let along = Receiver { p: o, n: d, one_sided: false, len };
        let mut best = (0.0, Gathered { dir: V3::ZERO, dist: 0.0, value: V3::ZERO, target: [!0; 2], shadow: true });
        let (mut sum, mut best_w) = (0.0f32, 0.0f32);
        let mut k = 0;
        while k < n {
            let shift = k as f32;
            let (index, often) = if k < l.alone {
                (k, 1.0)
            } else if k < locals {
                let (i, pr) = l.pick(&along, fract(u.x + (k - l.alone) as f32 / from_tree as f32));
                (i, pr * from_tree as f32)
            } else if few {
                (l.local_count + k - locals, 1.0)
            } else {
                let s = (u.x * l.sun_count as f32) as u32 + (k - locals) * l.sun_count / suns;
                (l.local_count + s % l.sun_count, suns as f32 / l.sun_count as f32)
            };
            let (near, is_sky) = (k < locals, k >= locals + suns);
            k += 1;
            if !is_sky && often <= 0.0 {
                continue;
            }
            let light = &*aligned(l.list.add(if is_sky { 0 } else { index as usize }));
            // ---- where on the ray
            let (from, to) = if near { light.along(o, d, len) } else { (0.0, len) };
            if !(from < to) {
                continue;
            }
            let v = fract(u.y + shift * 0.618_034);
            let faded = 1.0 - exp(-sigma * (to - from));
            let even = faded > 1e-5;
            let by_sight = |v: f32| min(from + if even { -ln(1.0 - v * faded) / sigma } else { v * (to - from) }, to);
            let (t, by_angle, share);
            if near {
                let way = light.position - o;
                let mid = way.dot(d);
                let off = sqrt(max(way.length_sq() - mid * mid, 1e-8));
                let (a, b) = (atan2(from - mid, off), atan2(to - mid, off));
                // the further into the medium the lamp is, the more there is to see before it
                share = if sigma > 0.0 { 1.0 - 0.5 * (1.0 - exp(-sigma * max(mid - from, 0.0))) } else { 0.75 };
                t = if v < share { clamp(mid + off * tan(mix(a, b, v / share)), from, to) } else { by_sight(min((v - share) / (1.0 - share), 0.999_999_9)) };
                by_angle = off / (max(b - a, 1e-9) * (off * off + (t - mid) * (t - mid)));
            } else {
                (t, by_angle, share) = (by_sight(v), 0.0, 0.0);
            }
            let by_depth = if even { sigma * exp(-sigma * (t - from)) / faded } else { 1.0 / (to - from) };
            let pdf = mix(by_depth, by_angle, share);
            // ---- and what it gets there
            let uv = v2(fract(uv.x + shift * 0.754_877_7), fract(uv.y + shift * 0.569_840_3));
            let (s, often, flags) = if is_sky {
                let map = !sky.map.is_null();
                let (dir, mapped) = if map && uv.x < 0.5 {
                    (sky.sample(v2(uv.x * 2.0, uv.y)).dir, 0.5)
                } else {
                    let h = henyey_greenstein(if map { v2(uv.x * 2.0 - 1.0, uv.y) } else { uv }, g);
                    let (x, y) = d.frame();
                    (x * h.x + y * h.y + d * h.z, if map { 0.5 } else { 0.0 })
                };
                let pdf = mix(hg(d.dot(dir), g), if map { sky.pdf(dir) } else { 0.0 }, mapped);
                (Towards { dir, dist: f32::INFINITY, radiance: if map { sky.radiance(dir) } else { sky.constant }, pdf }, 1.0, LIGHT_SHADOW)
            } else {
                (light.sample(o + d * t, uv), often / light.diffuse, light.flags)
            };
            if !(s.pdf > 0.0) || !(pdf > 0.0) {
                continue;
            }
            let f = s.radiance * (1.0 / (often * pdf * if s.pdf < f32::INFINITY { s.pdf } else { 1.0 }));
            let w = (f.x + f.y + f.z) * hg(d.dot(s.dir), g) * exp(-sigma * t);
            if !(w > 0.0) || !w.is_finite() {
                continue;
            }
            sum += w;
            let c = choice * sum;
            if c < w {
                choice = c / w;
                best_w = w;
                let target = if flags & LIGHT_TEXTURED != 0 { [light.instance, light.prim] } else { [!0; 2] };
                best = (t, Gathered { dir: s.dir, dist: s.dist, value: f, target, shadow: flags & LIGHT_SHADOW != 0 });
            } else {
                choice = min((c - w) / (sum - w), 0.999_999_94);
            }
        }
        if best_w <= 0.0 {
            return None;
        }
        best.1.value *= sum / best_w;
        Some(best)
    }
}
