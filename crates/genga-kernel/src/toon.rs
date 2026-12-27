//! The anime engine. Nothing in it is random: every light is a point or a small disc looked at from
//! fixed places, colours are the ones that the material says, so a picture has no noise and does not
//! flicker.
//!
//! * [`dress`] turns any material into the few colours a drawing needs. Anime Toon says them itself;
//!   the others are painted: soft steps of light, brushed edges, colours that vary a little.
//! * [`shade`] puts light on it. The strongest light draws the shapes of the shade, the others only
//!   tint. The lit colour is exactly the material's colour, whatever the lamp's power is.
//! * [`pixel`] first takes four samples per pixel. They fill the buffers for ink lines too, and share
//!   one look at material and light where they meet the same surface. [`MODE_TOON_FINE`] then samples
//!   those pixels again that differ from a neighbour.
//!
//! Solid view is here too: all that needs no more than the first hit.

use crate::{bsdf::Bsdf, film, integrator::*, light::*, math::*, sampling, shade::*, svm::noise, trace::*, types::*};

/// Lights that are looked at closely; the others are too weak to matter for a drawing.
const MAIN: usize = 4;
/// Sine of the largest half angle a light may have for its shadows: more needs more samples.
const LARGEST: f32 = 0.025;

#[derive(Clone, Copy)]
struct Seen {
    dir: V3,
    dist: f32,
    /// irradiance on a surface that faces the light
    power: V3,
    strength: f32,
    /// sine of the half angle
    size: f32,
    shadow: bool,
}

/// The light as one ray from its middle.
#[inline(always)]
fn middle(l: &Light, p: V3) -> Seen {
    let to = if l.kind == LIGHT_TRIANGLE { l.position + (l.x + l.y) * (1.0 / 3.0) - p } else { l.position - p };
    let shadow = l.has(LIGHT_SHADOW);
    if l.kind == LIGHT_SUN {
        let e = l.radiance * if l.sun_size > 0.0 { PI * l.sun_size * (2.0 - l.sun_size) } else { 1.0 };
        return Seen { dir: l.position, dist: f32::INFINITY, power: e, strength: e.max_component(), size: safe_sqrt(2.0 * l.sun_size), shadow };
    }
    let d2 = max(to.length_sq(), 1e-8);
    let d = sqrt(d2);
    let dir = to * (1.0 / d);
    if l.kind == LIGHT_THING {
        // as much of the box as is seen from here; and a thing throws no shadow on its own light
        let (a, h) = (dir.map(abs), l.x);
        let seen = 4.0 * (a.x * h.y * h.z + a.y * h.x * h.z + a.z * h.x * h.y);
        let own = min(h.x / max(a.x, 1e-6), min(h.y / max(a.y, 1e-6), h.z / max(a.z, 1e-6)));
        let e = l.radiance * (seen / max(d2, l.area));
        return Seen { dir, dist: max(d - own * 1.001 - 1e-4, 0.0), power: e, strength: e.max_component(), size: sqrt(l.area * INV_PI) / d, shadow };
    }
    let (e, r) = match l.kind {
        LIGHT_SPHERE | LIGHT_SPOT => {
            let i = if l.radius > 0.0 { l.radiance * (PI * l.radius * l.radius) } else { l.radiance };
            (i * if l.kind == LIGHT_SPOT { l.spot(-dir) } else { 1.0 }, l.radius)
        }
        _ => {
            let c = -dir.dot(l.dir);
            (l.radiance * (l.area * if l.has(LIGHT_TWO_SIDED) { abs(c) } else { max(c, 0.0) }), sqrt(l.area * INV_PI))
        }
    };
    let e = e * (1.0 / max(d2, l.area));
    Seen { dir, dist: d, power: e, strength: e.max_component(), size: r / d, shadow }
}

/// A surface as a drawing sees it.
pub(crate) struct Dress {
    pub color: V3,
    pub toon: Toon,
    pub n: V3,
    /// painted, not drawn: soft steps
    pub painted: bool,
    /// brush strokes, about -1..1
    brush: V2,
    /// the real surface: which way it faces, and what it belongs to
    ng: V3,
    own: u32,
    /// size of a metre of the thing
    scale: f32,
}

/// 1 = yellow, orange, red, brown; 0 = grey and all cool colours.
#[inline(always)]
fn warmth(c: V3) -> f32 {
    smoothstep(0.02, 0.16, (c.x - c.z) / max(c.max_component(), 1e-4))
}
/// The shade an animator would choose: darker, richer, warm colours lean to red, others to blue. White
/// and cream get a light lilac grey, and skin the lightest: rose, never grey.
#[inline(always)]
fn shade_of(c: V3) -> V3 {
    let grey = c.luminance();
    let rich = (V3::splat(grey) + (c - V3::splat(grey)) * 1.15).max(V3::ZERO);
    let most = max(c.max_component(), 1e-4);
    let pale = smoothstep(0.25, 0.8, grey);
    // the greyer, the less blue
    let plain = 1.0 - smoothstep(0.05, 0.25, (most - min(min(c.x, c.y), c.z)) / most);
    let cool = v3(0.38, 0.42, 0.60).lerp(v3(0.46, 0.43, 0.53), plain).lerp(v3(0.58, 0.61, 0.78).lerp(v3(0.63, 0.61, 0.72), plain), pale);
    let (low, high) = ((c.y - c.z) / most, (c.x - c.z) / most);
    let skin = smoothstep(0.35, 0.6, most) * smoothstep(0.24, 0.32, high) * smoothstep(0.85, 0.65, high) * smoothstep(0.0, 0.04, low) * smoothstep(0.62, 0.5, low / max(high, 1e-3));
    let warm = v3(0.56, 0.42, 0.45).lerp(v3(0.70, 0.62, 0.66), pale * smoothstep(0.55, 0.25, high));
    let warm = warm.lerp(v3(0.90, 0.65, 0.66), skin * smoothstep(0.2, 0.55, grey));
    rich * cool.lerp(warm, warmth(c))
}

/// Large strokes: noise whose pattern keeps about the same size in the picture at any distance.
#[inline(always)]
fn brush(i: &ShadeInput) -> V2 {
    let scale = i.object_to_world.vector(v3(0.577, 0.577, 0.577)).length();
    let level = log2(max(i.footprint, 1e-6) * 90.0);
    let k = floor(level);
    // two neighbouring sizes; one fades out while the other fades in, so a zoom never jumps
    let at = |k: f32| {
        let q = i.object_position * (scale * exp2(-k));
        let q = v3(q.x + i.object_random * 17.0, q.y, q.z);
        v2(noise::perlin(v4(q.x, q.y, q.z, 0.0), 3), noise::perlin(v4(q.z * 1.7 + 9.0, q.x * 1.7, q.y * 1.7, 0.0), 3))
    };
    at(k).lerp(at(k + 1.0), level - k)
}

#[inline(always)]
pub(crate) unsafe fn dress(p: &Params, c: &Closure, m: &MaterialData, i: &ShadeInput, own: u32) -> Dress {
    if c.kind == CLOSURE_TOON {
        let mut toon = c.toon;
        toon.shade_color = toon.shade_color.lerp(shade_of(c.color), toon.auto_shade);
        return Dress { color: c.color, toon, n: c.normal, painted: false, brush: v2(0.0, 0.0), ng: i.geo_normal, own, scale: i.object_to_world.vector(v3(0.577, 0.577, 0.577)).length() };
    }
    let painted = m.flags & MAT_CEL == 0;
    let brush = if painted { brush(i) } else { v2(0.0, 0.0) };
    let metal = if c.kind == CLOSURE_GLOSSY { 1.0 } else if c.kind == CLOSURE_PRINCIPLED { c.metallic } else { 0.0 };
    let shine = match c.kind {
        CLOSURE_PRINCIPLED | CLOSURE_GLOSSY => sqr(1.0 - c.roughness) * mix(min(2.0 * c.specular, 1.5), 1.0, metal),
        CLOSURE_GLASS => 1.0,
        _ => 0.0,
    };
    // pigments are never quite the same
    let mut color = c.color * (1.0 + 0.07 * brush.y);
    color = color * v3(1.025, 1.0, 0.96).lerp(v3(0.975, 1.0, 1.04), 0.5 + 0.8 * brush.x);
    let mut toon = Toon {
        shade_softness: if painted { 0.09 } else { 0.012 },
        highlight_color: V3::splat(0.55).lerp(c.color, metal) * shine,
        highlight_size: if shine > 0.02 { 0.03 + 0.4 * c.roughness } else { 0.0 },
        highlight_softness: if painted { 0.12 + 0.5 * c.roughness } else { 0.03 },
        ambient: 0.35,
        ..Toon::DEFAULT
    };
    if metal > 0.0 {
        // bands of a horizon: bright sky, a dark line, light from the ground
        let r = c.normal.dot(i.incoming) * 2.0;
        let up = c.normal.z * r - i.incoming.z + 0.12 * brush.x;
        let s = if painted { 0.10 + 0.25 * c.roughness } else { 0.02 };
        let band = mix(0.42, 0.10, smoothstep(-0.30 - s, -0.30 + s, up));
        let band = mix(band, 1.05, smoothstep(0.04 - s, 0.04 + s, up));
        let band = mix(band, 0.62, smoothstep(0.55 - s, 0.55 + s, up));
        toon.matcap = c.color * (band * 0.62 * metal);
        color = color.lerp(color * 0.38, metal);
    }
    _ = p;
    toon.shade_color = shade_of(color);
    toon.deep_shade_color = toon.shade_color * 0.6;
    toon.deep_shade_amount = if painted { 0.5 } else { 0.0 };
    Dress { color, toon, n: c.normal, painted, brush, ng: i.geo_normal, own, scale: 1.0 }
}

/// Is there something solid in the way? Leaves and hair count where they are not clear.
#[inline(always)]
unsafe fn covered<T: Tracer>(p: &Params, tracer: &T, d: &Dress, mut o: V3, dir: V3, mut far: f32, size: V2, rays: &mut u32) -> bool {
    unsafe {
        if d.toon.simple_shadows > 0.0 {
            return covered_simply(p, tracer, d, o, dir, far, size, rays);
        }
        if d.ng.dot(dir) < 0.0 {
            // the real surface faces away, but the normals that shade it do not: such a shape must not
            // throw its coarse shadow on itself. Go through to where it ends.
            *rays += 1;
            let hit = tracer.closest(o, dir, 0.0, far, SEE_SHADOW | SEE_SHADOW_CLEAR);
            if hit.is_miss() {
                return false;
            }
            if hit.instance == d.own {
                let t = hit.t * 1.0001 + 1e-5;
                o += dir * t;
                far -= t;
            }
        }
        blocked(p, tracer, o, dir, far, size, rays)
    }
}
/// As an animator would draw it. What is right beside (a nose, a fold) throws nothing on the thing itself.
/// For the others it counts what most of a wide light says, but with a sharp edge: gaps between locks of
/// hair close, stray hairs leave nothing. On a face only the fringe right in front of it counts, not the
/// hair on the other side of the head.
#[inline(always)]
unsafe fn covered_simply<T: Tracer>(p: &Params, tracer: &T, d: &Dress, o: V3, dir: V3, far: f32, size: V2, rays: &mut u32) -> bool {
    unsafe {
        let simple = min(d.toon.simple_shadows * 2.0, 1.0);
        let reach = BESIDE * simple * d.scale;
        if far > reach && blocked(p, tracer, o + dir * reach, dir, far - reach, size, rays) {
            return true;
        }
        if d.ng.dot(dir) < 0.0 {
            // the way goes through the thing itself, past what it wraps: its normals know best
            return false;
        }
        let reach = min(mix(reach, FRINGE * d.scale, saturate(d.toon.simple_shadows * 2.0 - 1.0)), far);
        let (x, y) = dir.frame();
        let (mut yes, mut no) = (0, 0);
        let mut k = 0;
        while k < 7 && yes < 4 && no < 4 {
            let q = *MOST.get_unchecked(k) * (WIDE * simple);
            if beside(p, tracer, d, o, (dir + x * q.x + y * q.y).normalize(), reach, size, rays) { yes += 1 } else { no += 1 }
            k += 1;
            // three far apart agree: that is the answer
            if k == 3 && (yes == 0 || no == 0) {
                break;
            }
        }
        yes > no
    }
}
/// Another thing within `reach`?
#[inline(always)]
unsafe fn beside<T: Tracer>(p: &Params, tracer: &T, d: &Dress, mut o: V3, dir: V3, mut reach: f32, size: V2, rays: &mut u32) -> bool {
    unsafe {
        let mut k = 0;
        while k < 4 && reach > 0.0 {
            k += 1;
            *rays += 1;
            let hit = tracer.closest(o, dir, 0.0, reach, SEE_SHADOW | SEE_SHADOW_CLEAR);
            if hit.is_miss() {
                return false;
            }
            if hit.instance != d.own {
                let inst = &*p.instances.add(hit.instance as usize);
                let s = spot(p, inst, &hit, dir, hit.t, 0.0, RAY_SHADOW, 0, v2(0.5, 0.5), size, false);
                let m = &*p.materials.add(s.material as usize);
                if !absent(m, &s.input) && (m.flags & MAT_CLEAR == 0 || closure(p, tracer, m, &s, m.shadow, true).color.luminance() < 0.5) {
                    return true;
                }
            }
            let t = hit.t * 1.0001 + 1e-5;
            o += dir * t;
            reach -= t;
        }
        false
    }
}
#[inline(always)]
unsafe fn blocked<T: Tracer>(p: &Params, tracer: &T, mut o: V3, dir: V3, mut far: f32, size: V2, rays: &mut u32) -> bool {
    unsafe {
        *rays += 1;
        if tracer.blocked(o, dir, 0.0, far, SEE_SHADOW | SEE_CUT) {
            return true;
        }
        if p.settings.flags & SET_CLEAR_SHADOWS == 0 {
            return false;
        }
        let mut k = 0;
        while k < 12 {
            k += 1;
            *rays += 1;
            let hit = tracer.closest(o, dir, 0.0, far, SEE_SHADOW_CLEAR);
            if hit.is_miss() {
                return false;
            }
            let inst = &*p.instances.add(hit.instance as usize);
            let s = spot(p, inst, &hit, dir, hit.t, 0.0, RAY_SHADOW, 0, v2(0.5, 0.5), size, false);
            let m = &*p.materials.add(s.material as usize);
            if !absent(m, &s.input) && (m.flags & MAT_CLEAR == 0 || closure(p, tracer, m, &s, m.shadow, true).color.luminance() < 0.5) {
                return true;
            }
            o = s.back();
            far -= hit.t;
        }
        true
    }
}
/// within so many metres a thing's own shadow is left out
const BESIDE: f32 = 0.24;
/// and on a face that of hair farther away than this
const FRINGE: f32 = 0.05;
/// sine of the half angle of the light that is asked, and where on it
const WIDE: f32 = 0.11;
const MOST: [V2; 7] = [v2(0.0, 1.0), v2(-0.866, -0.5), v2(0.866, -0.5), v2(0.0, 0.0), v2(0.0, -0.6), v2(-0.52, 0.3), v2(0.52, 0.3)];

/// How much of a lamp counts: an ordinary one gives exactly the painted colour.
#[inline(always)]
fn level(e: f32) -> f32 {
    1.0 - exp(-4.0 * e)
}

/// Light on a surface at `o`, seen from `wo`. `u` picks a place on the lights (0.5, 0.5 = the middle).
/// `open`: nothing throws a shadow on it. Returns the colour, the direction of the main light and how
/// many rays it took.
#[inline(always)]
pub(crate) unsafe fn shade<T: Tracer>(p: &Params, tracer: &T, d: &Dress, o: V3, wo: V3, u: V2, open: bool, size: V2) -> (V3, V3, u32) {
    unsafe {
        let dark = Seen { dir: V3::ZERO, dist: 0.0, power: V3::ZERO, strength: 0.0, size: 0.0, shadow: false };
        let mut main = [dark; MAIN];
        // the strongest few, strongest first; which way the surface faces does not matter, or the main
        // light would change from one side of a face to the other
        let total = p.lights.drawn_count;
        let mut i = 0;
        while i < total {
            let mut s = middle(&*p.lights.drawn.add(i as usize), o);
            let mut k = 0;
            while k < MAIN {
                let m = main.get_unchecked_mut(k);
                if s.strength > m.strength {
                    core::mem::swap(&mut s, m);
                }
                k += 1;
            }
            i += 1;
        }
        let sky = p.world.constant;
        let sky_most = max(sky.max_component(), 0.0);
        if total == 0 {
            // no lamps: the sky lights things from above
            main[0] = Seen { dir: v3(-0.36, -0.52, 0.775), dist: f32::INFINITY, power: V3::splat(sky_most * PI), strength: sky_most * PI, size: 0.0, shadow: false };
        }
        let t = &d.toon;
        let n = d.n;
        let soft = max(t.shade_softness, 1e-3);
        let shift = t.shade_shift + 0.14 * d.brush.x;
        let mut rays = 0;
        // light and colour of the main lights, tint of the others
        let (mut unlit, mut key, mut key_sum) = (1.0f32, V3::ZERO, 1e-6f32);
        let (mut fill, mut fill_sum) = (V3::ZERO, 0.0f32);
        let (mut spark, mut near) = (0.0f32, 0.0f32);
        let (mut deep, mut tone) = (1.0f32, 1.0f32);
        let best = max(main[0].strength, 1e-20);
        let mut k = 0;
        while k < MAIN {
            let s = *main.get_unchecked(k);
            k += 1;
            if s.strength <= 1e-6 || s.strength < 0.01 * best {
                continue;
            }
            // a light as strong as the main one draws shapes too; going from one to the other is smooth
            let rank = if k == 1 { 1.0 } else { smoothstep(0.55, 1.0, s.strength / best) };
            let nl = n.dot(s.dir) + shift;
            let on = smoothstep(-soft, soft, nl);
            let round = smoothstep(-0.25, 1.0, nl);
            let power = level(s.strength);
            near = max(near, power);
            let mut free = 1.0;
            if s.shadow && !open && (on > 0.0 || (rank < 1.0 && round > 0.0)) && t.shadow_strength > 0.0 {
                let (x, y) = s.dir.frame();
                let q = sampling::disk(u) * min(s.size, LARGEST);
                let q = q + d.brush * 0.02;
                let dir = (s.dir + x * q.x + y * q.y).normalize();
                let far = s.dist * 0.9999;
                if covered(p, tracer, d, o, dir, far, size, &mut rays) {
                    free = 1.0 - t.shadow_strength;
                }
            }
            let tint = s.power * (1.0 / s.strength);
            let lit = on * free * power;
            unlit *= 1.0 - rank * lit;
            key += tint * (rank * lit);
            key_sum += rank * lit;
            let f = (1.0 - rank) * round * free * power * min(s.strength / best * 2.0, 1.0);
            fill += tint * f;
            fill_sum += f;
            if k == 1 {
                deep = smoothstep(-soft, soft, nl + 0.55);
                tone = mix(0.84, 1.0, smoothstep(0.42 - soft * 2.0, 0.42 + soft * 2.0, nl)) * mix(0.93, 1.0, smoothstep(0.75 - soft * 2.0, 0.75 + soft * 2.0, nl));
                if t.highlight_size > 0.0 {
                    let mut h = (s.dir + wo).normalize();
                    let mut m = n;
                    let mut size = t.highlight_size;
                    if t.highlight_stretch > 0.0 {
                        // the ring on hair: sideways the surface counts as flat, and the locks make teeth
                        let side = v3(-wo.y, wo.x, 1e-6).normalize();
                        let k = t.highlight_stretch;
                        m = (m - side * (m.dot(side) * k)).normalize();
                        h = (h - side * (h.dot(side) * k)).normalize();
                        let turn = atan2(n.y, n.x);
                        size *= 1.0 + k * (0.5 * noise::perlin(v4(turn * 9.0, 0.0, 0.0, 0.0), 1) + 0.35 * noise::perlin(v4(turn * 23.0, 4.0, 0.0, 0.0), 1));
                    }
                    let edge = 1.0 - 0.25 * size;
                    let w = max(t.highlight_softness * 0.25, 1e-3);
                    spark = smoothstep(edge - w, edge + w, m.dot(h)) * mix(1.0, smoothstep(0.05, 0.3, n.dot(wo)), t.highlight_stretch) * lit;
                }
            }
        }
        let lit = 1.0 - unlit;
        let key = V3::ONE.lerp(key * (1.0 / key_sum), 0.85 * saturate(key_sum * 1e3));
        // the sky colours the shade; where no lamp reaches, it is all the light there is
        // (blue on skin makes it green and dead: warm colours take less of it)
        let air = V3::ONE.lerp(sky * (1.0 / max(sky_most, 1e-6)), if sky_most > 1e-4 { t.ambient * mix(0.7, 0.15, warmth(d.color)) } else { 0.0 });
        let bright = max(near, mix(0.06, 1.0, level(sky_most)));
        let deepest = t.deep_shade_amount * (1.0 - deep);
        let mut under = t.shade_color.lerp(t.deep_shade_color, deepest) * air * bright;
        let mut over = d.color * key;
        if d.painted {
            over = over * tone;
            under = under * (0.92 + 0.12 * n.z);
        }
        let f = saturate(fill_sum);
        if f > 0.0 {
            let tint = fill * (1.0 / fill_sum);
            under = under.lerp(d.color * tint, 0.5 * f);
            over = over * V3::ONE.lerp(tint, 0.2 * f);
        }
        let around = 1.0 - saturate(n.dot(wo));
        let w = max(t.rim_softness, 1e-3);
        let rim = if t.rim_pixels > 0.0 { 0.0 } else { smoothstep(1.0 - t.rim_width - w, 1.0 - t.rim_width + w, around) };
        let c = under.lerp(over, lit) + t.highlight_color * spark + t.rim_color * rim + t.matcap * mix(0.55 * bright, 1.0, lit);
        (c, main[0].dir, rays)
    }
}

/// How close other things are, 0..1: the soft dark a painter puts where things touch. A few short rays in
/// fixed directions, so that nothing flickers.
#[inline(always)]
unsafe fn contact<T: Tracer>(tracer: &T, d: &Dress, o: V3, depth: f32, rays: &mut u32) -> f32 {
    let (x, y) = d.ng.frame();
    let reach = min(0.13 * depth, 0.6);
    let mut sum = 0.0;
    let mut k = 0;
    while k < CONTACT {
        // turned a little by the strokes, which hides that there are so few
        let a = k as f32 * (TAU / CONTACT as f32) + 0.4 + 1.2 * d.brush.x;
        let dir = (d.ng * 0.55 + x * cos(a) + y * sin(a)).normalize();
        *rays += 1;
        let hit = unsafe { tracer.closest(o, dir, 0.0, reach, SEE_SHADOW) };
        if !hit.is_miss() {
            sum += sqr(1.0 - hit.t / reach);
        }
        k += 1;
    }
    saturate(sum * (1.6 / CONTACT as f32))
}
const CONTACT: u32 = 5;

/// Fixed, well spread places: `k` in the pixel, and on lens or lights.
#[inline(always)]
fn spread(k: u32) -> (V2, V2) {
    let s = k as f32;
    (v2(fract(0.5 + s * 0.754_877_7), fract(0.5 + s * 0.569_840_3)), v2(fract(0.5 + s * 0.819_172_5), fract(0.5 + s * 0.671_043_6)))
}
fn size(p: &Params) -> V2 {
    v2(p.width as f32, p.height as f32)
}
/// Pixels of a picture as large as this one per pixel at 1080p.
#[inline(always)]
fn scale(p: &Params) -> f32 {
    sqrt(p.width as f32 * p.height as f32 * (1.0 / (1920.0 * 1080.0)))
}

/// Colour of ink on a surface: dark, but of the same kind; warm brown on skin, deep blue on blue hair.
#[inline(always)]
fn ink_on(c: V3) -> V3 {
    let most = max(c.max_component(), 1e-4);
    let h = c.map(|x| saturate(x / most));
    let h = h.map(|x| x * x * x * x);
    h * min(0.018 + 0.05 * most, most * 0.4)
}

/// What the samples of a pixel share.
struct Shot {
    sky: V3,
    /// this surface was lit already: every sample that meets it takes the same light
    seen: Lit,
}
#[derive(Clone, Copy)]
struct Lit {
    instance: u32,
    material: u32,
    normal: V3,
    depth: f32,
    light: V3,
    albedo: V3,
    line: V4,
}

/// `MODE_TOON`, `MODE_TOON_FINE`, and `MODE_GUIDES`: what covers the middle of each sub-pixel (`samples` = all of them).
#[inline(always)]
pub unsafe fn pixel<T: Tracer>(p: &Params, tracer: &T, x: u32, y: u32) {
    unsafe {
        let f = &p.film;
        let guides = p.mode == MODE_GUIDES;
        let fine = p.mode == MODE_TOON_FINE;
        let i = if guides { 0 } else { (y * p.width + x) as usize };
        let mut first = 0;
        if fine && p.settings.flags & SET_EVERY != 0 {
            first = (*f.half.add(i)).w as u32;
        } else if fine {
            let before = (*f.half.add(i)).w as u32;
            let blurred = p.camera.aperture > 0.0 && is_blurred(p, x, y);
            // the first four samples are replaced, later ones are added
            if before > GRID && !blurred || before <= GRID && !blurred && !is_edge(p, x, y) {
                return;
            }
            first = if before > GRID { before } else { 0 };
            // few pixels go on: the card packs them together
            tracer.reorder(1, 1);
        }
        let grid = !fine && !guides && p.coarse == 1;
        let count = if grid { GRID } else { p.samples };
        let mut out = Sums { color: V4::splat(0.0), half: V3::ZERO, albedo: V3::ZERO, normal: V4::splat(0.0), motion: v2(0.0, 0.0), behind: V4::splat(0.0), caught: V3::ZERO, rays: 0 };
        let none = Lit { instance: !0, material: 0, normal: V3::ZERO, depth: 0.0, light: V3::ZERO, albedo: V3::ZERO, line: V4::splat(0.0) };
        let mut shot = Shot { sky: v3(-1.0, 0.0, 0.0), seen: none };
        // neighbours look at different corners of a light, so that soft shadows show up as differences
        let corner = v2(0.25 + 0.5 * (x & 1) as f32, 0.25 + 0.5 * (y & 1) as f32);
        // the lens is noise, spread evenly over neighbours
        let turn = v2(fract(52.982_918 * fract(0.067_110_56 * x as f32 + 0.005_837_15 * y as f32)), fract(52.982_918 * fract(0.005_837_15 * x as f32 + 0.067_110_56 * y as f32 + 0.37)));
        let mut k = 0;
        while k < count {
            let (u, mut l) = if grid { (v2(0.25 + 0.5 * (k & 1) as f32, 0.25 + 0.5 * (k >> 1) as f32), corner) } else { spread(first + k) };
            let lens = if guides || (grid && p.camera.aperture <= 0.0) { None } else { Some(v2(fract(l.x + turn.x), fract(l.y + turn.y))) };
            if grid {
                l = corner;
            }
            let (pos, guide) = if guides {
                // a thread takes all sub-pixels of its pixel: starting one costs more than a ray
                let s = f.guide_scale;
                let (x, y) = (x * s + k % s, y * s + k / s);
                (v2(x as f32 + 0.5, y as f32 + 0.5) * (1.0 / s as f32), Some((x, y)))
            } else {
                (v2(x as f32 + u.x, y as f32 + u.y) * p.coarse as f32, if grid && p.settings.flags & SET_LINES != 0 { Some((x * 2 + (k & 1), y * 2 + (k >> 1))) } else { None })
            };
            draw(p, tracer, grid, guides, pos, if grid { None } else { lens }, l, guide, &mut shot, &mut out);
            k += 1;
        }
        if guides {
            return;
        }
        let keep = first > 0;
        let put = |b: *mut V4, v: V4| *b.add(i) = if keep { *b.add(i) + v } else { v };
        let rays = if fine && !keep { (*f.albedo.add(i)).w } else { 0.0 };
        put(f.color, out.color);
        put(f.albedo, out.albedo.extend(out.rays as f32 + rays));
        put(f.normal, out.normal);
        put(f.motion, v4(out.motion.x, out.motion.y, 0.0, 0.0));
        *f.half.add(i) = V3::ZERO.extend((first + count) as f32);
    }
}
/// samples of `MODE_TOON`
pub const GRID: u32 = 4;

/// Does the averaged picture change at this pixel, as the eye sees it?
#[inline(always)]
unsafe fn is_edge(p: &Params, x: u32, y: u32) -> bool {
    unsafe {
        let at = |dx: i32, dy: i32| {
            let (x, y) = ((x as i32 + dx).max(0).min(p.width as i32 - 1), (y as i32 + dy).max(0).min(p.height as i32 - 1));
            let c = *p.film.out_color.add((y * p.width as i32 + x) as usize);
            v4(sqrt(clamp(c.x, 0.0, 1.0)), sqrt(clamp(c.y, 0.0, 1.0)), sqrt(clamp(c.z, 0.0, 1.0)), c.w)
        };
        let c = at(0, 0);
        let mut k = 0;
        while k < 9 {
            if k != 4 {
                let d = (at(k % 3 - 1, k / 3 - 1) - c).map(abs);
                if max(max(d.x, d.y), max(d.z, d.w)) > 0.035 {
                    return true;
                }
            }
            k += 1;
        }
        false
    }
}
/// Radius of the blurred image of a point `depth` metres away, in pixels.
#[inline(always)]
fn blur(p: &Params, depth: f32) -> f32 {
    let far = if p.camera.kind == CAMERA_ORTHO { abs(p.camera.focus - depth) / p.camera.focus } else { abs(1.0 / p.camera.focus - 1.0 / max(depth, 1e-4)) };
    p.camera.aperture * far * p.height as f32 / (2.0 * p.camera.half.y)
}
/// Does the lens blur what is here, or spread something near over it?
#[inline(always)]
unsafe fn is_blurred(p: &Params, x: u32, y: u32) -> bool {
    unsafe {
        let mut k = 0;
        while k < 25 {
            let (a, r) = ((k % 8) as f32 * (TAU / 8.0) + (k / 8) as f32 * 0.4, if k == 24 { 0.0 } else { [3.0, 10.0, 30.0][(k / 8) as usize] * scale(p) });
            let (qx, qy) = (clamp(x as f32 + cos(a) * r, 0.0, (p.width - 1) as f32) as u32, clamp(y as f32 + sin(a) * r, 0.0, (p.height - 1) as f32) as u32);
            let z = (*p.film.out_normal.add((qy * p.width + qx) as usize)).w;
            if blur(p, z) > r + 0.6 {
                return true;
            }
            k += 1;
        }
        false
    }
}

#[inline(always)]
unsafe fn draw<T: Tracer>(p: &Params, tracer: &T, grid: bool, only: bool, pos: V2, lens: Option<V2>, u: V2, guide: Option<(u32, u32)>, shot: &mut Shot, out: &mut Sums) {
    unsafe {
        let set = &p.settings;
        let size = size(p);
        let layers = set.flags & SET_LAYERS != 0;
        let mut r = p.camera.ray(pos, size, lens);
        let (mut tp, mut ray, mut mask) = (V3::ONE, RAY_CAMERA, SEE_CAMERA);
        let (mut travelled, mut bounce, mut clear) = (0.0, 0, 0);
        let mut width = r.width;
        let (mut described, mut moved) = (false, false);
        // on the way through hair to eyes and brows
        let (mut over, mut held, mut k_over, mut left) = (false, V3::ZERO, 0.0, 1.0);
        let mut guide = guide;
        let mut turn = 0;
        while turn < 1024 {
            turn += 1;
            let hit = tracer.closest(r.o, r.d, r.near, r.far, mask);
            out.rays += 1;
            if hit.is_miss() {
                if let Some((x, y)) = guide {
                    film::write_guide(p, x, y, V3::ZERO, f32::INFINITY, [0; 2], v4(-1.0, -1.0, -1.0, 0.0));
                }
                if only {
                    return;
                }
                if over {
                    break;
                }
                if !moved && bounce == 0 {
                    out.motion += pos - p.camera.project(r.d, true, true, size);
                    out.normal.w += 1e10;
                }
                if bounce == 0 && layers {
                    return cover(out, false, 1.0 - (tp.x + tp.y + tp.z) * (1.0 / 3.0));
                }
                // a painted sky is slow; within a pixel it is one colour
                let c = if bounce == 0 {
                    if shot.sky.x < 0.0 {
                        shot.sky = backdrop::<T>(p, r.d, ray, bounce, r.spread);
                    }
                    shot.sky
                } else {
                    backdrop::<T>(p, r.d, ray, bounce, r.spread)
                };
                if !described {
                    out.albedo += c.min(V3::ONE);
                }
                if bounce == 0 && set.flags & SET_TRANSPARENT_FILM != 0 {
                    return cover(out, false, 1.0 - (tp.x + tp.y + tp.z) * (1.0 / 3.0));
                }
                if bounce == 0 {
                    cover(out, false, 1.0);
                }
                return add(p, out, false, tp * c, false);
            }
            if hit.instance >= p.lights.first_instance {
                let l = &*p.lights.list.add(*p.lights.of_instance.add((hit.instance - p.lights.first_instance) as usize) as usize);
                // met on the way in; the way out is behind it
                if l.intersect(r.o, r.d, 0.0).is_some_and(|t| t >= hit.t * 0.9999) && !only {
                    add(p, out, false, tp * l.seen(r.d) * l.specular, false);
                }
                r.near = hit.t * (1.0 + 2e-6) + 1e-7;
                continue;
            }
            let inst = &*p.instances.add(hit.instance as usize);
            width += r.spread * hit.t;
            let s = spot(p, inst, &hit, r.d, travelled + hit.t, width, ray, bounce, v2(0.5, 0.5), size, false);
            let i = &s.input;
            let m = &*p.materials.add(s.material as usize);
            let depth = p.camera.depth(i.position);
            let holdout = inst.flags & INST_HOLDOUT != 0 && ray & RAY_CAMERA != 0;
            if grid && bounce == 0 && clear == 0 && hit.instance == shot.seen.instance && s.material == shot.seen.material && i.normal.dot(shot.seen.normal) > 0.97 && abs(depth - shot.seen.depth) < 6.0 * i.footprint {
                let l = &shot.seen;
                describe(p, &mut guide, inst, &hit, &s, depth, l.line);
                out.motion += pos - p.camera.project(before(p, inst, &hit), false, true, size);
                out.normal += i.normal.extend(depth);
                out.albedo += l.albedo;
                cover(out, false, 1.0);
                return add(p, out, false, l.light, false);
            }
            let c = closure(p, tracer, m, &s, m.start, false);
            // behind hair only the front of eyes and brows counts
            let gone = absent(m, i) || (over && (m.flags & MAT_OVER == 0 || i.backfacing > 0.0));
            // half-transparent things are mixed on the first surface and cut out behind
            let through = if gone { 1.0 } else if c.kind == CLOSURE_TRANSPARENT { 1.0 } else if only { if c.alpha < 0.5 { 1.0 } else { 0.0 } } else { 1.0 - c.alpha };
            if through >= 1.0 && !holdout {
                if c.kind == CLOSURE_TRANSPARENT && !gone {
                    tp *= (c.weight * c.color).lerp(V3::ONE, 1.0 - c.alpha);
                }
                clear += 1;
                if clear > set.transparent_bounces {
                    if bounce == 0 && !over {
                        cover(out, false, 1.0);
                    }
                    break;
                }
                (r.o, r.near) = (s.back(), 0.0);
                r.far -= hit.t;
                travelled += hit.t;
                continue;
            }
            let drawn = c.kind == CLOSURE_TOON;
            let traced = !drawn && m.flags & MAT_TRACED != 0;
            // a material whose outline colour was never touched uses the colour of the scene
            let line = {
                let own = drawn && (c.toon.outline_color - v3(0.02, 0.01, 0.02)).map(abs).max_component() > 1e-3;
                let w = if drawn { c.toon.outline_width } else if only || m.flags & MAT_CEL != 0 { 1.0 } else if traced { 0.0 } else { 0.6 };
                let k = ink_on(c.color);
                if own { c.toon.outline_color.extend(w) } else { v4(-1.0 - k.x, -1.0 - k.y, -1.0 - k.z, w) }
            };
            if through < 0.5 && !over {
                describe(p, &mut guide, inst, &hit, &s, depth, line);
            }
            if only {
                return;
            }
            if !moved && bounce == 0 {
                moved = true;
                out.motion += pos - p.camera.project(before(p, inst, &hit), false, true, size);
                out.normal.w += depth;
            }
            if !described && layers && traced {
                out.albedo += (c.color * c.weight + c.emission.min(V3::ONE)).min(V3::ONE);
            }
            // holes, and what the other layer has
            if holdout || c.kind == CLOSURE_HOLDOUT || (layers && traced && bounce == 0) {
                return;
            }
            // what is seen of this surface; the rest of the ray goes on
            let here = tp * (1.0 - through);
            if bounce == 0 && !over {
                cover(out, false, (1.0 - through) * (tp.x + tp.y + tp.z) * (1.0 / 3.0));
            }
            let d = dress(p, &c, m, i, hit.instance);
            if !described {
                described = true;
                out.albedo += (d.color * c.weight + c.emission.min(V3::ONE)).min(V3::ONE);
                out.normal += c.normal.extend(0.0);
            }
            let (mut light, key, rays) = shade(p, tracer, &d, s.front(), i.incoming, u, over, size);
            out.rays += rays;
            if d.painted && bounce == 0 {
                light = light * V3::ONE.lerp(v3(0.42, 0.36, 0.48), contact(tracer, &d, s.front(), depth, &mut out.rays));
            }
            if drawn && d.toon.rim_pixels > 0.0 && bounce == 0 && !over {
                light += d.toon.rim_color * rim(p, tracer, &d, i, pos, depth, key, &mut out.rays);
            }
            let bsdf = if drawn { None } else { Some(Bsdf::new(p.tables, &c, i.geo_normal, i.incoming, i.backfacing > 0.0, 0.0)) };
            light = light * c.weight + if let Some(b) = &bsdf { b.under * c.emission } else { c.emission };
            let dim = if bounce == 0 && p.world.mist_depth > 0.0 { 1.0 - mist(p, depth) } else { 1.0 };
            light = p.world.mist_color.lerp(light, dim);
            if over {
                add(p, out, false, here * light * k_over, false);
                left *= through;
                tp *= through;
                clear += 1;
                if left < 0.02 || clear > set.transparent_bounces {
                    break;
                }
                (r.o, r.near) = (s.back(), 0.0);
                r.far -= hit.t;
                continue;
            }
            if drawn && d.toon.see_through > 0.0 && set.flags & SET_OVER != 0 && bounce == 0 && through < 0.5 {
                let reach = min(depth * 0.12, 0.3);
                out.rays += 1;
                if !tracer.closest(s.back(), r.d, 0.0, reach, SEE_OVER).is_miss() {
                    (over, held, k_over, left) = (true, tp * light, d.toon.see_through, 1.0);
                    (r.o, r.near, r.far, mask, clear) = (s.back(), 0.0, reach, SEE_OVER, 0);
                    continue;
                }
            }
            if grid && bounce == 0 && clear == 0 && through == 0.0 && m.flags & MAT_CLEAR == 0 {
                shot.seen = Lit { instance: hit.instance, material: s.material, normal: i.normal, depth, light, albedo: (d.color * c.weight).min(V3::ONE), line };
            }
            add(p, out, false, here * light, false);
            if through > 0.02 && clear < set.transparent_bounces {
                clear += 1;
                tp *= through;
                (r.o, r.near) = (s.back(), 0.0);
                r.far -= hit.t;
                travelled += hit.t;
                continue;
            }
            // mirrors and clear glass show what is behind them
            let Some((dir, w, kind)) = bsdf.and_then(|b| b.mirror()) else { return };
            bounce += 1;
            if bounce > 6 {
                return;
            }
            shot.seen.instance = !0;
            tp = here * w * c.weight * dim;
            let passes = kind & RAY_TRANSMISSION != 0;
            (r.o, r.d, r.near, r.far) = (if passes { s.back() } else { s.front() }, dir, 0.0, f32::INFINITY);
            (ray, mask, travelled) = (kind, if passes { SEE_TRANSMISSION } else { SEE_GLOSSY }, 0.0);
        }
        if over {
            // the hair itself, as far as nothing was found behind it
            add(p, out, false, held * (1.0 - k_over * (1.0 - left)), false);
        }
    }
}

/// Note what a sub-pixel shows, once.
#[inline(always)]
unsafe fn describe(p: &Params, guide: &mut Option<(u32, u32)>, inst: &InstanceData, hit: &Hit, s: &Spot, depth: f32, line: V4) {
    unsafe {
        let Some((x, y)) = guide.take() else { return };
        let mesh = &*p.meshes.add(inst.mesh as usize);
        let part = if mesh.islands.is_null() { 0 } else { *mesh.islands.add(hit.prim as usize) };
        // material above, connected piece of the mesh below
        let what = sampling::hash(s.material + 1) << 16 | (sampling::hash(part + 7) & 0xffff);
        film::write_guide(p, x, y, s.input.normal, depth, [hit.instance + 1, what], line);
    }
}

/// Light around the edge, as wide in the picture as the material says: a few pixels further out there is
/// nothing, or only something far behind.
#[inline(always)]
unsafe fn rim<T: Tracer>(p: &Params, tracer: &T, d: &Dress, i: &ShadeInput, pos: V2, depth: f32, key: V3, rays: &mut u32) -> f32 {
    unsafe {
        let n = p.camera.to_camera.vector(d.n);
        let flat = v2(n.x, n.y);
        let len = flat.length();
        // surfaces that face the camera have no edge near them
        let k = smoothstep(0.25, 0.5, len);
        if k <= 0.0 {
            return 0.0;
        }
        let out = flat * (1.0 / len);
        let l = p.camera.to_camera.vector(key);
        let side = out.dot(v2(l.x, l.y) * (1.0 / max(v2(l.x, l.y).length(), 1e-3)));
        let toward = d.toon.rim_direction;
        let k = k * mix(1.0, smoothstep(-0.1, 0.35, side * copysign(1.0, toward)), abs(toward));
        if k <= 0.0 {
            return 0.0;
        }
        let far = d.toon.rim_pixels * scale(p);
        let r = p.camera.ray(v2(pos.x + out.x * far, pos.y - out.y * far), size(p), None);
        *rays += 1;
        let hit = tracer.closest(r.o, r.d, r.near, r.far, SEE_CAMERA);
        let z = if hit.is_miss() { f32::INFINITY } else { p.camera.depth(r.o + r.d * hit.t) };
        if z > depth + 40.0 * i.footprint { k } else { 0.0 }
    }
}

/// Solid view: one ray, the clay look, no light from the scene.
#[inline(always)]
pub unsafe fn solid<T: Tracer>(p: &Params, tracer: &T, x: u32, y: u32) {
    unsafe {
        Sums::collect(p, x, y, |sample, out| {
            let size = size(p);
            let (u, lens) = spread(sample);
            let pos = v2(x as f32 + u.x, y as f32 + u.y) * p.coarse as f32;
            let r = p.camera.ray(pos, size, Some(lens));
            let mut near = r.near;
            let mut hit = tracer.closest(r.o, r.d, near, r.far, SEE_CAMERA);
            // lamps are not drawn
            let mut k = 0;
            while !hit.is_miss() && hit.instance >= p.lights.first_instance && k < 64 {
                near = hit.t * (1.0 + 2e-6) + 1e-7;
                hit = tracer.closest(r.o, r.d, near, r.far, SEE_CAMERA);
                k += 1;
            }
            out.rays += 1 + k;
            if hit.is_miss() || hit.instance >= p.lights.first_instance {
                out.motion += pos - p.camera.project(r.d, true, true, size);
                out.normal.w += 1e10;
                if p.settings.flags & SET_TRANSPARENT_FILM == 0 {
                    cover(out, false, 1.0);
                    let t = saturate(y as f32 * p.coarse as f32 / size.y);
                    out.color += v3(0.062, 0.065, 0.071).lerp(v3(0.030, 0.031, 0.034), t).extend(0.0);
                }
                return;
            }
            let inst = &*p.instances.add(hit.instance as usize);
            let s = spot(p, inst, &hit, r.d, hit.t, 0.0, RAY_CAMERA, 0, v2(0.5, 0.5), size, false);
            let color = (*p.materials.add(s.material as usize)).solid.xyz();
            let (n, w) = (p.camera.to_camera.vector(s.input.normal), p.camera.to_camera.vector(s.input.incoming));
            out.motion += pos - p.camera.project(before(p, inst, &hit), false, true, size);
            out.normal += s.input.normal.extend(p.camera.depth(s.input.position));
            out.albedo += color;
            cover(out, false, 1.0);
            out.color += studio(color, n.normalize(), w.normalize()).extend(0.0);
        })
    }
}

/// Lamps fixed to the camera, `n` and `wo` in camera space.
#[inline(always)]
fn studio(color: V3, n: V3, wo: V3) -> V3 {
    // key from the upper left, cool fill from the right, light from below-behind
    let lamps = [(v3(-0.42, 0.62, 0.66), v3(0.80, 0.79, 0.77)), (v3(0.78, 0.18, 0.60), v3(0.24, 0.26, 0.30)), (v3(0.15, -0.75, 0.64), v3(0.12, 0.12, 0.13))];
    let (mut d, mut s) = (v3(0.10, 0.10, 0.11), 0.0);
    let mut k = 0;
    while k < 3 {
        let (l, e) = unsafe { *lamps.get_unchecked(k) };
        let c = (n.dot(l) + 0.25) / 1.25;
        d += e * max(c, 0.0);
        let h = (l + wo).normalize();
        let x = max(n.dot(h), 0.0);
        let x4 = sqr(sqr(x));
        s += x4 * x4 * x4 * x4 * e.x;
        k += 1;
    }
    color * d + V3::splat(0.10 * s)
}
