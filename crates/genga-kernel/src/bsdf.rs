//! How a surface scatters light. [`Bsdf::new`] turns a [`Closure`] into lobes, [`Bsdf::eval`] asks how
//! much light goes from one direction to another, [`Bsdf::sample`] picks a direction.
//!
//! Principled is layered from the top: sheen, coat, then a mix of metal, glass and "dielectric film
//! over diffuse or subsurface". Everything with the base roughness shares one GGX lobe, so
//! the common case costs one microfacet evaluation. Energy lost by single-scattering GGX is put back
//! by scaling with tabulated albedos (Turquin 2019); the tables come from `genga_render::tables`.

use crate::{math::*, sampling, shade::*};

/// Below this the lobe is a perfect mirror: it is never evaluated, only sampled.
pub const MIN_ALPHA: f32 = 5e-4;

// ---------------------------------------------------------------- tables
/// Albedo of GGX with a white Fresnel term, by roughness and cosine.
pub const TAB_GGX: usize = 0;
pub const GGX_RES: usize = 32;
/// Albedo of a rough dielectric reflection divided by the smooth Fresnel reflectance.
pub const TAB_DIELECTRIC: usize = TAB_GGX + GGX_RES * GGX_RES;
pub const VOL_RES: usize = 16;
/// Reflection plus refraction of rough glass, entering and leaving.
pub const TAB_GLASS_IN: usize = TAB_DIELECTRIC + VOL_RES * VOL_RES * VOL_RES;
pub const TAB_GLASS_OUT: usize = TAB_GLASS_IN + VOL_RES * VOL_RES * VOL_RES;
/// Inverse cumulative Blackman-Harris filter, 0..1 -> -0.5..0.5.
pub const TAB_FILTER: usize = TAB_GLASS_OUT + VOL_RES * VOL_RES * VOL_RES;
pub const FILTER_RES: usize = 256;
/// Mean of [`TAB_GGX`] over all directions, by roughness.
pub const TAB_GGX_MEAN: usize = TAB_FILTER + FILTER_RES;
pub const TAB_SIZE: usize = TAB_GGX_MEAN + GGX_RES;

/// Table coordinate of a cosine: finer towards grazing angles.
#[inline(always)]
pub fn mu_to_table(mu: f32) -> f32 {
    safe_sqrt(mu)
}
/// Table coordinate of an index of refraction >= 1.
#[inline(always)]
pub fn ior_to_table(ior: f32) -> f32 {
    safe_sqrt(abs((ior - 1.0) / (ior + 1.0)))
}
pub fn table_to_ior(x: f32) -> f32 {
    let f = min(x * x, 0.99);
    (1.0 + f) / (1.0 - f)
}
#[inline(always)]
unsafe fn table2(t: *const f32, n: usize, x: f32, y: f32) -> f32 {
    unsafe {
        let (fx, fy) = (saturate(x) * (n - 1) as f32, saturate(y) * (n - 1) as f32);
        let (ix, iy) = (min(floor(fx), (n - 2) as f32), min(floor(fy), (n - 2) as f32));
        let (tx, ty) = (fx - ix, fy - iy);
        let p = t.add(iy as usize * n + ix as usize);
        mix(mix(*p, *p.add(1), tx), mix(*p.add(n), *p.add(n + 1), tx), ty)
    }
}
/// GGX counts light that bounces between facets as lost. The factor that puts it back, for facets that
/// reflect `f` on average (Kulla & Conty 2017): every bounce colours the light once more.
#[inline(always)]
unsafe fn restore(tables: *const f32, tr: f32, tm: f32, f: V3) -> V3 {
    unsafe {
        let e = max(table2(tables.add(TAB_GGX), GGX_RES, tm, tr), 0.05);
        let x = saturate(tr) * (GGX_RES - 1) as f32;
        let i = min(floor(x), (GGX_RES - 2) as f32);
        let p = tables.add(TAB_GGX_MEAN + i as usize);
        let mean = mix(*p, *p.add(1), x - i);
        let lost = (1.0 - e) / e;
        f.map(|f| 1.0 + lost * f * mean / (1.0 - saturate(f) * (1.0 - mean)))
    }
}
#[inline(always)]
unsafe fn table3(t: *const f32, n: usize, x: f32, y: f32, z: f32) -> f32 {
    unsafe {
        let fz = saturate(z) * (n - 1) as f32;
        let iz = min(floor(fz), (n - 2) as f32);
        let p = t.add(iz as usize * n * n);
        mix(table2(p, n, x, y), table2(p.add(n * n), n, x, y), fz - iz)
    }
}

// ---------------------------------------------------------------- Fresnel
/// Unpolarised reflectance; `eta` = index on the far side / index on this side.
#[inline(always)]
pub fn fresnel(c: f32, eta: f32) -> f32 {
    let g2 = eta * eta - 1.0 + c * c;
    if g2 <= 0.0 {
        return 1.0;
    }
    let g = sqrt(g2);
    let a = (g - c) / (g + c);
    let b = (c * (g + c) - 1.0) / (c * (g - c) + 1.0);
    0.5 * a * a * (1.0 + b * b)
}
#[inline(always)]
pub fn f0_of(eta: f32) -> f32 {
    sqr((eta - 1.0) / (eta + 1.0))
}
#[inline(always)]
fn eta_of(f0: f32) -> f32 {
    let s = safe_sqrt(min(f0, 0.999));
    (1.0 + s) / (1.0 - s)
}
#[inline(always)]
fn pow5(x: f32) -> f32 {
    let x2 = x * x;
    x2 * x2 * x
}
/// Colour of a thin film: real reflectance of film on a base, integrated over the eye's response
/// (Belcour & Barla 2017). `base`: reflectance at normal incidence.
#[cfg_attr(target_arch = "nvptx64", inline(never))]
fn thin_film(cos1: f32, film_ior: f32, thickness: f32, base: V3) -> V3 {
    // fades out so that zero thickness is no film
    let eta2 = mix(1.0, film_ior, smoothstep(0.0, 30.0, thickness));
    let sin2 = (1.0 - cos1 * cos1) / (eta2 * eta2);
    if sin2 >= 1.0 {
        return V3::ONE;
    }
    let cos2 = sqrt(1.0 - sin2);
    let r12 = fresnel(cos1, eta2);
    let t121 = 1.0 - r12;
    let phi12 = if eta2 < 1.0 { PI } else { 0.0 };
    let eta3 = base.map(eta_of);
    let r23 = eta3.map(|e| fresnel(cos2, e / eta2));
    let phi = eta3.map(|e| if e < eta2 { PI } else { 0.0 }) + V3::splat(PI - phi12);
    let opd = 2.0 * eta2 * thickness * cos2;
    let r123 = (r23 * r12).map(|x| clamp(x, 1e-5, 0.9999));
    let r = r123.map(sqrt);
    let rs = v3(t121 * t121 * r23.x / (1.0 - r123.x), t121 * t121 * r23.y / (1.0 - r123.y), t121 * t121 * r23.z / (1.0 - r123.z));
    let mut out = V3::splat(r12) + rs;
    let mut cm = rs - V3::splat(t121);
    for m in 1..3 {
        cm *= r;
        let m = m as f32;
        out += 2.0 * cm * film_sensitivity(m * opd, phi * m);
    }
    out.max(V3::ZERO)
}
/// Fourier transform of the colour matching functions, as Gaussians; optical path in nanometres.
#[inline(always)]
fn film_sensitivity(opd: f32, shift: V3) -> V3 {
    let ph = TAU * opd * 1e-9;
    let g = |val: f32, pos: f32, var: f32, s: f32| val * sqrt(TAU * var) * cos(pos * ph + s) * exp(-ph * ph * var);
    let x = g(5.4856e-13, 1.6810e6, 4.3278e9, shift.x) + g(9.7470e-14, 2.2399e6, 4.5282e9, shift.x);
    let y = g(4.4201e-13, 1.7953e6, 9.3046e9, shift.y);
    let z = g(5.2481e-13, 2.2084e6, 6.6121e9, shift.z);
    let (x, y, z) = (x / 1.0685e-7, y / 1.0685e-7, z / 1.0685e-7);
    v3(3.2404542 * x - 1.5371385 * y - 0.4985314 * z, -0.969266 * x + 1.8760108 * y + 0.041556 * z, 0.0556434 * x - 0.2040259 * y + 1.0572252 * z)
}

// ---------------------------------------------------------------- GGX, local frame, z = normal
#[inline(always)]
pub fn ggx_d(h: V3, ax: f32, ay: f32) -> f32 {
    let q = sqr(h.x / ax) + sqr(h.y / ay) + h.z * h.z;
    1.0 / (PI * ax * ay * q * q)
}
#[inline(always)]
fn ggx_lambda(v: V3, ax: f32, ay: f32) -> f32 {
    let t2 = (sqr(ax * v.x) + sqr(ay * v.y)) / max(v.z * v.z, 1e-20);
    0.5 * (sqrt(1.0 + t2) - 1.0)
}
/// Half vector among those visible from `v` (Dupuy & Benyoub 2023).
#[inline(always)]
pub fn ggx_sample(v: V3, ax: f32, ay: f32, u: V2) -> V3 {
    let w = v3(v.x * ax, v.y * ay, v.z).normalize();
    let phi = TAU * u.x;
    let z = (1.0 - u.y) * (1.0 + w.z) - w.z;
    let r = safe_sqrt(1.0 - z * z);
    let h = v3(r * cos(phi) + w.x, r * sin(phi) + w.y, z + w.z);
    v3(h.x * ax, h.y * ay, max(h.z, 1e-9)).normalize()
}
/// What a half vector drawn by [`ggx_sample`] still has to be multiplied with: shadowing of the
/// second direction.
#[inline(always)]
pub fn ggx_g2_over_g1(o: V3, i: V3, ax: f32, ay: f32) -> f32 {
    let (lo, li) = (ggx_lambda(o, ax, ay), ggx_lambda(v3(i.x, i.y, abs(i.z)), ax, ay));
    (1.0 + lo) / (1.0 + lo + li)
}
#[inline(always)]
pub fn refract(o: V3, h: V3, eta: f32) -> Option<V3> {
    let c = o.dot(h);
    let s2 = (1.0 - c * c) / (eta * eta);
    if s2 >= 1.0 {
        return None;
    }
    Some((h * (c / eta - safe_sqrt(1.0 - s2)) - o * (1.0 / eta)).normalize())
}

// ---------------------------------------------------------------- diffuse and sheen
const FON_1: f32 = 0.5 - 2.0 / (3.0 * PI);
const FON_2: f32 = 2.0 / 3.0 - 28.0 / (15.0 * PI);
/// Oren-Nayar with the light that single scattering loses put back (Portsmouth, Kutz, Hill 2024).
/// Without the 1/pi.
#[inline(always)]
fn rough_diffuse(color: V3, r: f32, o: V3, i: V3) -> V3 {
    let s = o.dot(i) - o.z * i.z;
    let t = if s > 0.0 { s / max(max(o.z, i.z), 1e-6) } else { s };
    let a = 1.0 / (1.0 + FON_1 * r);
    let albedo = |mu: f32| {
        let m = 1.0 - mu;
        let g = m * (0.0571085289 + m * (0.491881867 + m * (-0.332181442 + m * 0.0714429953)));
        (1.0 + r * g) * a
    };
    let avg = a * (1.0 + FON_2 * r);
    let ms = max(1.0 - albedo(o.z), 1e-7) * max(1.0 - albedo(i.z), 1e-7) / max(1.0 - avg, 1e-7);
    color.map(|c| c * a * (1.0 + r * t) + c * c * avg / (1.0 - c * (1.0 - avg)) * ms)
}

/// Fibre layer of Zeltner, Burley & Chiang 2022, with the fits of MaterialX (Apache 2.0).
#[derive(Clone, Copy)]
struct Sheen {
    a: f32,
    b: f32,
    albedo: f32,
}
impl Sheen {
    #[inline(always)]
    fn new(mu: f32, roughness: f32) -> Sheen {
        let (x, y) = (clamp(mu, 1e-4, 0.9999), clamp(roughness, 0.01, 1.0));
        let s = y * (0.0206607 + 1.58491 * y) / (0.0379424 + y * (1.32227 + y));
        let m = y * (-0.193854 + y * (-1.14885 + y * (1.7932 - 0.95943 * y * y))) / (0.046391 + y);
        let o = y * (0.000654023 + (-0.0207818 + 0.119681 * y) * y) / (1.26264 + y * (-1.92021 + y));
        Sheen {
            a: (2.58126 * x + 0.813703 * y) * y / (1.0 + 0.310327 * x * x + 2.60994 * x * y),
            b: safe_sqrt(1.0 - x) * (y - 1.0) * y * y * y / (0.0000254053 + 1.71228 * x - 1.71506 * x * y + 1.34174 * y * y),
            albedo: saturate(exp(-0.5 * sqr((x - m) / s)) / (s * 2.5066283) + o),
        }
    }
    /// Includes the cosine; integrates to 1. `i` in a frame whose +X leans towards the viewer.
    #[inline(always)]
    fn eval(&self, i: V3) -> f32 {
        let w = v3(self.a * i.x + self.b * i.z, self.a * i.y, i.z);
        let l2 = w.length_sq();
        max(w.z, 0.0) * INV_PI * self.a * self.a / (l2 * l2)
    }
    #[inline(always)]
    fn sample(&self, u: V2) -> V3 {
        let w = sampling::cosine_hemisphere(u);
        v3((w.x - w.z * self.b) / self.a, w.y / self.a, w.z).normalize()
    }
}

// ---------------------------------------------------------------- the whole thing
/// Internal kind: scattering in a medium.
const CLOSURE_PHASE: u32 = 100;
#[derive(Clone, Copy)]
pub struct Bsdf {
    pub n: V3,
    t: V3,
    b: V3,
    pub geo: V3,
    /// direction to the viewer, world and local
    pub wo: V3,
    o: V3,
    ax: f32,
    ay: f32,
    /// far index / near index of refraction, seen from the viewer's side
    eta: f32,
    /// colour of the base GGX lobe: Schlick-like f0..f90 minus the metal edge term `edge` ...
    metal_f0: V3,
    metal_f90: V3,
    metal_edge: V3,
    /// ... plus real Fresnel times these
    spec: V3,
    spec_f0: V3,
    /// index of the layer over diffuse: the same from both sides, unlike `eta`
    spec_ior: f32,
    glass_r: V3,
    glass_t: V3,
    film: f32,
    film_ior: f32,
    pub diffuse: V3,
    diffuse_roughness: f32,
    pub translucent: V3,
    coat: f32,
    coat_alpha: f32,
    coat_ior: f32,
    coat_n: V3,
    sheen_w: V3,
    sheen: Sheen,
    sheen_x: V3,
    /// what goes into the random walk
    pub subsurface: V3,
    toon_size: f32,
    toon_smooth: f32,
    /// what is left for emission from under coat and sheen
    pub under: V3,
    /// lobe probabilities; they add up to 1 unless nothing scatters
    p_base: f32,
    p_coat: f32,
    p_sheen: f32,
    p_diffuse: f32,
    p_translucent: f32,
    pub p_subsurface: f32,
    kind: u32,
    /// roughness of the smoothest lobe
    pub roughness: f32,
}
/// Light going from `wi` to the viewer, cosine included.
#[derive(Clone, Copy)]
pub struct Eval {
    pub diffuse: V3,
    pub specular: V3,
    pub pdf: f32,
}
#[derive(Clone, Copy)]
pub struct Sample {
    pub wi: V3,
    /// f * cos / pdf
    pub weight: V3,
    /// solid-angle density; infinite for mirrors and clear glass
    pub pdf: f32,
    /// `RAY_*` bits for the next ray; 0 = absorbed
    pub ray: u32,
    /// how much of `weight` is diffuse, 0..1 (lights may treat the two differently)
    pub diffuse_share: f32,
    pub roughness: f32,
}
impl Sample {
    pub const NONE: Sample = Sample { wi: V3::ZERO, weight: V3::ZERO, pdf: 0.0, ray: 0, diffuse_share: 0.0, roughness: 1.0 };
}

/// Pull a bent normal back until the viewer sees its front and the mirror direction stays above the
/// real surface: otherwise bump maps and low-poly silhouettes get black spots.
#[inline(always)]
fn valid_normal(n: V3, geo: V3, wo: V3) -> V3 {
    let r = wo.reflect(n);
    let floor = min(0.9 * geo.dot(wo), 0.01);
    let low = geo.dot(r);
    if low >= floor && n.dot(wo) > 1e-4 {
        return n;
    }
    let r = if n.dot(wo) > 1e-4 { r } else { wo.reflect(geo) };
    let low = geo.dot(r);
    let r = if low < floor { (r + geo * (floor - low)).normalize() } else { r };
    (wo + r).normalize()
}

/// What a shadow ray keeps when it goes through a surface that is the same everywhere.
#[inline(always)]
pub fn transmittance(c: &Closure) -> V3 {
    if c.kind == CLOSURE_TRANSPARENT { (V3::ONE - (V3::ONE - c.weight * c.color) * c.alpha).map(saturate) } else { V3::splat(1.0 - c.alpha) }
}

/// Something lies over the glowing surface, so its light depends on where it is seen from.
#[inline(always)]
pub fn is_covered(c: &Closure) -> bool {
    c.kind == CLOSURE_PRINCIPLED && (c.coat > 0.0 || c.sheen > 0.0)
}
/// [`Bsdf::under`] alone.
#[inline(always)]
pub unsafe fn under(tables: *const f32, c: &Closure, geo: V3, wo: V3) -> V3 {
    unsafe {
        let n = valid_normal(c.normal, geo, wo);
        Bsdf { n, geo, wo, o: v3(0.0, 0.0, max(wo.dot(n), 1e-4)), ..Bsdf::EMPTY }.layers(tables, c, 0.0)
    }
}

impl Bsdf {
    const EMPTY: Bsdf = Bsdf {
        n: V3::ZERO, t: V3::ZERO, b: V3::ZERO, geo: V3::ZERO, wo: V3::ZERO, o: V3::ZERO, ax: 1.0, ay: 1.0, eta: 1.5, metal_f0: V3::ZERO, metal_f90: V3::ZERO, metal_edge: V3::ZERO, spec: V3::ZERO,
        spec_f0: V3::ZERO, spec_ior: 1.5, glass_r: V3::ZERO, glass_t: V3::ZERO, film: 0.0, film_ior: 1.33, diffuse: V3::ZERO, diffuse_roughness: 0.0, translucent: V3::ZERO, coat: 0.0, coat_alpha: 1.0, coat_ior: 1.5,
        coat_n: V3::ZERO, sheen_w: V3::ZERO, sheen: Sheen { a: 1.0, b: 0.0, albedo: 0.0 }, sheen_x: V3::ZERO, subsurface: V3::ZERO, toon_size: 0.0, toon_smooth: 0.0, under: V3::ONE, p_base: 0.0, p_coat: 0.0, p_sheen: 0.0,
        p_diffuse: 0.0, p_translucent: 0.0, p_subsurface: 0.0, kind: 0, roughness: 1.0,
    };

    /// A point in a medium instead of a surface: Henyey-Greenstein.
    #[inline(always)]
    pub fn phase(wo: V3, g: f32) -> Bsdf {
        Bsdf { n: wo, geo: wo, wo, kind: CLOSURE_PHASE, toon_size: g, p_diffuse: 1.0, ..Self::EMPTY }
    }
    /// White Lambert, for light leaving a subsurface walk.
    #[inline(always)]
    pub fn lambert(n: V3, geo: V3) -> Bsdf {
        let (t, b) = n.frame();
        Bsdf { n, t, b, geo, wo: n, o: v3(0.0, 0.0, 1.0), diffuse: V3::ONE, p_diffuse: 1.0, kind: CLOSURE_DIFFUSE, ..Self::EMPTY }
    }

    /// `min_roughness`: floor against fireflies; `inside`: the ray hit the back of the surface.
    #[inline(always)]
    pub unsafe fn new(tables: *const f32, c: &Closure, geo: V3, wo: V3, inside: bool, min_roughness: f32) -> Bsdf {
        unsafe {
            let mut s = Self::EMPTY;
            s.kind = c.kind;
            s.geo = geo;
            s.wo = wo;
            let glassy = c.kind == CLOSURE_GLASS || c.kind == CLOSURE_REFRACTION;
            let shiny = c.kind == CLOSURE_PRINCIPLED || c.kind == CLOSURE_GLOSSY || glassy;
            s.n = valid_normal(c.normal, geo, wo);
            // frame: along the given tangent when the surface is brushed
            let (t, b) = s.n.frame();
            let along = c.tangent - s.n * c.tangent.dot(s.n);
            let l2 = along.length_sq();
            (s.t, s.b) = if shiny && c.anisotropic != 0.0 && l2 > 1e-12 {
                let t = along * rsqrt(l2);
                (t, s.n.cross(t))
            } else {
                (t, b)
            };
            s.o = v3(wo.dot(s.t), wo.dot(s.b), max(wo.dot(s.n), 1e-4));
            let mu = s.o.z;

            if shiny {
                let r = max(saturate(c.roughness), min_roughness);
                s.roughness = r;
                let a = r * r;
                // stretch one way, squeeze the other; negative = the other way round
                let aspect = sqrt(1.0 - 0.9 * min(abs(c.anisotropic), 1.0));
                (s.ax, s.ay) = if c.anisotropic >= 0.0 { (a / aspect, a * aspect) } else { (a * aspect, a / aspect) };
                (s.ax, s.ay) = if a < MIN_ALPHA { (0.0, 0.0) } else { (clamp(s.ax, MIN_ALPHA, 1.0), clamp(s.ay, MIN_ALPHA, 1.0)) };
            }
            // tables are by roughness, cosine, index
            let (tr, tm) = (sqrt(max(sqrt(s.ax * s.ay), 0.0)), mu_to_table(mu));
            let color = c.color.max(V3::ZERO);

            match c.kind {
                CLOSURE_DIFFUSE => {
                    s.diffuse = color;
                    s.diffuse_roughness = saturate(c.diffuse_roughness);
                }
                CLOSURE_TRANSLUCENT => s.translucent = color,
                // Cycles lets light in as through very rough skin
                CLOSURE_SUBSURFACE => (s.subsurface, s.eta) = (color, 1.4),
                CLOSURE_SHEEN => {
                    s.set_sheen(color, c.sheen_roughness);
                }
                CLOSURE_TOON_BSDF => {
                    s.diffuse = color;
                    s.toon_size = saturate(c.roughness);
                    s.toon_smooth = saturate(c.metallic);
                }
                CLOSURE_GLOSSY => {
                    let k = color * restore(tables, tr, tm, color.map(saturate));
                    (s.metal_f0, s.metal_f90) = (k, k);
                }
                CLOSURE_GLASS | CLOSURE_REFRACTION => {
                    let ior = max(c.ior, 1e-3);
                    s.eta = if inside { 1.0 / ior } else { ior };
                    s.set_glass(tables, color, color, tr, tm);
                    if c.kind == CLOSURE_REFRACTION {
                        s.glass_r = V3::ZERO;
                        s.glass_t = color;
                    }
                    (s.film, s.film_ior) = (c.thin_film_thickness, c.thin_film_ior);
                }
                CLOSURE_PRINCIPLED => s.principled(tables, c, color, inside, min_roughness, tr, tm),
                _ => {}
            }
            s.choose();
            s
        }
    }

    #[inline(always)]
    fn set_sheen(&mut self, w: V3, roughness: f32) {
        self.sheen = Sheen::new(self.o.z, roughness);
        self.sheen_w = w * self.sheen.albedo;
        let x = self.wo - self.n * self.o.z;
        let l2 = x.length_sq();
        self.sheen_x = if l2 > 1e-10 { x * rsqrt(l2) } else { self.t };
    }
    #[inline(always)]
    unsafe fn set_glass(&mut self, tables: *const f32, r: V3, t: V3, tr: f32, tm: f32) {
        unsafe {
            let (table, ior) = if self.eta >= 1.0 { (TAB_GLASS_IN, self.eta) } else { (TAB_GLASS_OUT, 1.0 / self.eta) };
            let e = if self.ax == 0.0 { 1.0 } else { max(table3(tables.add(table), VOL_RES, tm, tr, ior_to_table(ior)), 0.05) };
            self.glass_r = r / e;
            self.glass_t = t / e;
        }
    }

    /// Sheen and coat of a principled surface; returns what they let through.
    #[inline(always)]
    unsafe fn layers(&mut self, tables: *const f32, c: &Closure, min_roughness: f32) -> V3 {
        unsafe {
            let mut left = V3::ONE;
            if c.sheen > 0.0 {
                self.set_sheen(c.sheen_tint.max(V3::ZERO) * c.sheen, c.sheen_roughness);
                left *= 1.0 - min(self.sheen_w.max_component(), 1.0);
            }
            if c.coat > 0.0 {
                self.coat = min(c.coat, 1.0);
                self.coat_ior = max(c.coat_ior, 1.0001);
                let r = max(saturate(c.coat_roughness), min_roughness);
                self.coat_alpha = if r * r < MIN_ALPHA { 0.0 } else { r * r };
                self.coat_n = valid_normal(c.coat_normal, self.geo, self.wo);
                let cn = max(self.wo.dot(self.coat_n), 1e-4);
                let ratio = if self.coat_alpha == 0.0 { 1.0 } else { table3(tables.add(TAB_DIELECTRIC), VOL_RES, mu_to_table(cn), r, ior_to_table(self.coat_ior)) };
                let e = fresnel(cn, self.coat_ior) * ratio * self.coat;
                // light crosses the tinted varnish on its way in and out
                let cos_in = safe_sqrt(1.0 - (1.0 - cn * cn) / sqr(self.coat_ior));
                let tint = c.coat_tint.map(|x| if x >= 1.0 { 1.0 } else { mix(1.0, powf(max(x, 0.0), 1.0 / max(cos_in, 1e-3)), self.coat) });
                self.coat *= left.x;
                left = left * tint * (1.0 - e);
            }
            left
        }
    }
    #[inline(always)]
    unsafe fn principled(&mut self, tables: *const f32, c: &Closure, color: V3, inside: bool, min_roughness: f32, tr: f32, tm: f32) {
        unsafe {
            let mu = self.o.z;
            let left = self.layers(tables, c, min_roughness);
            self.under = left;

            let metallic = saturate(c.metallic);
            if metallic > 0.0 {
                // reflectance at 0 degrees = base colour, near 82 degrees = tinted (Hoffman 2023)
                let edge = color.lerp(V3::ONE, 0.462_664_4) * (V3::ONE - c.specular_tint.map(saturate)) * 17.651_29;
                let avg = color + (V3::ONE - color) * (1.0 / 21.0) - edge * (1.0 / 126.0);
                let k = if self.ax == 0.0 { V3::ONE } else { restore(tables, tr, tm, avg.map(saturate)) } * left * metallic;
                self.metal_f0 = color * k;
                self.metal_f90 = k;
                self.metal_edge = edge * k;
            }
            let rest = left * (1.0 - metallic);
            let ior = max(c.ior, 1.0001);
            let trans = saturate(c.transmission);
            if metallic < 1.0 && trans > 0.0 {
                self.eta = if inside { 1.0 / ior } else { ior };
                let tint = color.map(safe_sqrt);
                self.set_glass(tables, rest * trans, rest * trans * tint, tr, tm);
            }
            if metallic < 1.0 && trans < 1.0 {
                let rest = rest * (1.0 - trans);
                // the level scales the reflectance at normal incidence; 0.5 keeps it
                let f0 = min(f0_of(ior) * 2.0 * max(c.specular, 0.0), 0.999);
                let ior = if c.specular == 0.5 { ior } else { eta_of(f0) };
                if trans == 0.0 {
                    self.eta = ior;
                }
                let mut albedo = V3::ZERO;
                if f0 > 0.0 {
                    let fr = fresnel(mu, ior);
                    let ratio = if self.ax == 0.0 { 1.0 } else { table3(tables.add(TAB_DIELECTRIC), VOL_RES, tm, tr, ior_to_table(ior)) };
                    let k = if self.ax == 0.0 { 1.0 } else { restore(tables, tr, tm, V3::splat(f0 + (1.0 - f0) / 21.0)).x };
                    self.spec = rest * k;
                    self.spec_ior = ior;
                    self.spec_f0 = c.specular_tint.max(V3::ZERO) * f0;
                    let s = saturate((fr - f0) / (1.0 - f0));
                    albedo = self.spec_f0.lerp(V3::ONE, s) * (ratio * k);
                }
                let under = rest * (1.0 - saturate(albedo.max_component()));
                let sss = saturate(c.subsurface);
                self.diffuse = under * color * (1.0 - sss);
                self.diffuse_roughness = saturate(c.diffuse_roughness);
                self.subsurface = under * color * sss;
            }
            (self.film, self.film_ior) = (c.thin_film_thickness, max(c.thin_film_ior, 1.0));
        }
    }

    /// Share the samples between the lobes by how much light each one is likely to send back.
    #[inline(always)]
    fn choose(&mut self) {
        let mu = self.o.z;
        let base = if self.has_base() { let (r, t) = self.base_color(mu); r + t } else { V3::ZERO };
        self.p_base = base.max_component();
        self.p_coat = if self.coat > 0.0 { self.coat * max(fresnel(max(self.wo.dot(self.coat_n), 1e-4), self.coat_ior), 0.05) } else { 0.0 };
        self.p_sheen = self.sheen_w.max_component();
        self.p_diffuse = self.diffuse.max_component();
        self.p_translucent = self.translucent.max_component();
        self.p_subsurface = self.subsurface.max_component();
        let sum = self.p_base + self.p_coat + self.p_sheen + self.p_diffuse + self.p_translucent + self.p_subsurface;
        let k = if sum > 1e-12 { 1.0 / sum } else { 0.0 };
        self.p_base *= k;
        self.p_coat *= k;
        self.p_sheen *= k;
        self.p_diffuse *= k;
        self.p_translucent *= k;
        self.p_subsurface *= k;
    }
    #[inline(always)]
    fn has_base(&self) -> bool {
        self.kind == CLOSURE_PRINCIPLED || self.kind == CLOSURE_GLOSSY || self.kind == CLOSURE_GLASS || self.kind == CLOSURE_REFRACTION
    }

    /// Reflected and refracted colour of the base lobe for a facet seen at cosine `c`.
    #[inline(always)]
    fn base_color(&self, c: f32) -> (V3, V3) {
        let m = saturate(1.0 - c);
        let m5 = pow5(m);
        let mut metal = (self.metal_f0 + (self.metal_f90 - self.metal_f0) * m5 - self.metal_edge * (c * m5 * m)).max(V3::ZERO);
        if self.kind == CLOSURE_GLOSSY {
            return (metal, V3::ZERO);
        }
        let f = fresnel(c, self.eta);
        let f0 = f0_of(self.spec_ior);
        let schlick = saturate((fresnel(c, self.spec_ior) - f0) / max(1.0 - f0, 1e-6));
        let mut spec = self.spec_f0.lerp(V3::ONE, schlick);
        let mut glass = V3::splat(f);
        if self.film > 0.0 {
            // same average brightness laws, other colours
            let base = self.metal_f0 / max(self.metal_f90.max_component(), 1e-6);
            if self.metal_f90.x > 0.0 {
                metal = thin_film(c, self.film_ior, self.film, base) * self.metal_f90;
            }
            let g = thin_film(c, self.film_ior, self.film, V3::splat(f0_of(self.eta)));
            spec = g;
            glass = if f >= 1.0 { V3::ONE } else { g.min(V3::ONE) };
        }
        if self.kind == CLOSURE_REFRACTION {
            return (V3::ZERO, if f >= 1.0 { V3::ZERO } else { self.glass_t });
        }
        (metal + spec * self.spec + glass * self.glass_r, (V3::ONE - glass) * self.glass_t)
    }
    #[inline(always)]
    fn local(&self, w: V3) -> V3 {
        v3(w.dot(self.t), w.dot(self.b), w.dot(self.n))
    }
    #[inline(always)]
    fn world(&self, w: V3) -> V3 {
        self.t * w.x + self.b * w.y + self.n * w.z
    }
    /// Only mirrors and clear glass: lights cannot be sampled for it.
    #[inline(always)]
    pub fn is_singular(&self) -> bool {
        self.p_diffuse + self.p_translucent + self.p_sheen <= 0.0 && (self.p_base <= 0.0 || self.ax == 0.0) && (self.p_coat <= 0.0 || self.coat_alpha == 0.0)
    }
    /// Shows a clear picture of something else: the denoiser should look at that instead.
    #[inline(always)]
    pub fn is_mirror(&self) -> bool {
        self.p_base > 0.6 && self.roughness < 0.1
    }
    /// The one sharp ray a drawing needs: through glass, or off metal. Direction, factor, `RAY_*`.
    #[inline(always)]
    pub fn mirror(&self) -> Option<(V3, V3, u32)> {
        if self.p_base < 0.5 || self.roughness > 0.35 {
            return None;
        }
        let (r, t) = self.base_color(self.o.z);
        let n = v3(0.0, 0.0, 1.0);
        if t.max_component() > r.max_component() {
            return refract(self.o, n, self.eta).map(|d| (self.world(d), t, RAY_TRANSMISSION | RAY_SINGULAR));
        }
        Some((self.world(self.o.reflect(n)), r, RAY_GLOSSY | RAY_REFLECTION | RAY_SINGULAR))
    }
    /// Direction of light that goes under the skin: bent like in glass of the same roughness.
    #[inline(always)]
    pub fn enter(&self, u: V2) -> V3 {
        let h = if self.ax > 0.0 { ggx_sample(self.o, self.ax, self.ay, u) } else { v3(0.0, 0.0, 1.0) };
        match refract(self.o, h, self.eta).map(|d| self.world(d)) {
            Some(d) if d.dot(self.geo) < 0.0 => d,
            _ => -self.wo,
        }
    }
    /// Light may arrive from behind.
    #[inline(always)]
    pub fn transmits(&self) -> bool {
        self.glass_t.max_component() > 0.0 || self.p_translucent > 0.0
    }
    /// Everything the denoiser should treat as the colour of the surface.
    #[inline(always)]
    pub fn albedo(&self) -> V3 {
        let mu = self.o.z;
        let base = if self.has_base() { let (r, t) = self.base_color(mu); r + t } else { V3::ZERO };
        self.diffuse + self.subsurface + self.translucent + self.sheen_w + base + V3::splat(if self.coat > 0.0 { self.coat * fresnel(mu, self.coat_ior) } else { 0.0 })
    }

    #[inline(always)]
    fn toon(&self, i: V3) -> f32 {
        // even brightness inside the size angle, fading over the smooth angle, albedo 1
        let a = self.toon_size * (PI * 0.5);
        let s = self.toon_smooth * (PI * 0.5);
        let (a, s) = (min(a, PI * 0.5), min(s, PI * 0.5 - min(a, PI * 0.5)));
        let ang = acos(i.z);
        let v = if ang < a { 1.0 } else if ang < a + s { 1.0 - (ang - a) / s } else { 0.0 };
        let end = sqr(sin(min(a + s * 0.5, PI * 0.5)));
        v * i.z * INV_PI / max(end, 1e-4)
    }

    /// Mirrors and clear glass give nothing here.
    #[inline(always)]
    pub fn eval(&self, wi: V3) -> Eval {
        if self.kind == CLOSURE_PHASE {
            let p = sampling::hg(-wi.dot(self.wo), self.toon_size);
            return Eval { diffuse: V3::splat(p), specular: V3::ZERO, pdf: p };
        }
        let i = self.local(wi);
        let mut e = Eval { diffuse: V3::ZERO, specular: V3::ZERO, pdf: 0.0 };
        if i.z > 0.0 {
            if self.p_diffuse > 0.0 {
                if self.kind == CLOSURE_TOON_BSDF {
                    e.diffuse += self.diffuse * self.toon(i);
                    e.pdf += self.p_diffuse * i.z * INV_PI;
                } else {
                    let f = if self.diffuse_roughness > 0.0 { rough_diffuse(self.diffuse, self.diffuse_roughness, self.o, i) } else { self.diffuse };
                    e.diffuse += f * (i.z * INV_PI);
                    e.pdf += self.p_diffuse * i.z * INV_PI;
                }
            }
            if self.p_base > 0.0 && self.ax > 0.0 {
                let h = (self.o + i).normalize();
                let d = ggx_d(h, self.ax, self.ay) / (4.0 * self.o.z);
                let (lo, li) = (ggx_lambda(self.o, self.ax, self.ay), ggx_lambda(i, self.ax, self.ay));
                let (r, t) = self.base_color(self.o.dot(h));
                let (pr, pt) = (r.max_component(), t.max_component());
                e.specular += r * (d / (1.0 + lo + li));
                e.pdf += self.p_base * d / (1.0 + lo) * if pt > 0.0 { pr / (pr + pt) } else { 1.0 };
            }
            if self.p_sheen > 0.0 {
                let y = self.n.cross(self.sheen_x);
                let f = self.sheen.eval(v3(wi.dot(self.sheen_x), wi.dot(y), i.z));
                e.specular += self.sheen_w * f;
                e.pdf += self.p_sheen * f;
            }
        } else if i.z < 0.0 {
            if self.p_translucent > 0.0 {
                e.diffuse += self.translucent * (-i.z * INV_PI);
                e.pdf += self.p_translucent * -i.z * INV_PI;
            }
            if self.p_base > 0.0 && self.ax > 0.0 && self.glass_t.max_component() > 0.0 {
                let h = (self.o + i * self.eta).normalize();
                let h = if h.z < 0.0 { -h } else { h };
                let (ho, hi) = (self.o.dot(h), i.dot(h));
                if ho > 0.0 && hi < 0.0 {
                    let q = ho + self.eta * hi;
                    let j = ggx_d(h, self.ax, self.ay) * ho * -hi * sqr(self.eta) / (self.o.z * max(q * q, 1e-12));
                    let (lo, li) = (ggx_lambda(self.o, self.ax, self.ay), ggx_lambda(v3(i.x, i.y, -i.z), self.ax, self.ay));
                    let (r, t) = self.base_color(ho);
                    let (pr, pt) = (r.max_component(), t.max_component());
                    if pt > 0.0 {
                        e.specular += t * (j / (1.0 + lo + li));
                        e.pdf += self.p_base * j / (1.0 + lo) * pt / (pr + pt);
                    }
                }
            }
        }
        if self.p_coat > 0.0 && self.coat_alpha > 0.0 {
            let (co, ci) = (max(self.wo.dot(self.coat_n), 1e-4), wi.dot(self.coat_n));
            if ci > 0.0 {
                let h = (self.wo + wi).normalize();
                let hz = h.dot(self.coat_n);
                let a = self.coat_alpha;
                // rejection from the normal, for precision at small roughness
                let hp = h - self.coat_n * hz;
                let q = hp.length_sq() / (a * a) + hz * hz;
                let d = 1.0 / (PI * a * a * q * q) / (4.0 * co);
                let l = |c: f32| 0.5 * (sqrt(1.0 + a * a * (1.0 - c * c) / (c * c)) - 1.0);
                let (lo, li) = (l(co), l(min(ci, 1.0)));
                e.specular += V3::splat(self.coat * fresnel(self.wo.dot(h), self.coat_ior) * d / (1.0 + lo + li));
                e.pdf += self.p_coat * d / (1.0 + lo);
            }
        }
        e
    }

    /// `pick` chooses the lobe, `u` the direction. Subsurface is handled by the caller: when
    /// `pick < p_subsurface`, start a walk instead.
    #[inline(always)]
    pub fn sample(&self, pick: f32, u: V2) -> Sample {
        if self.kind == CLOSURE_PHASE {
            let d = sampling::henyey_greenstein(u, self.toon_size);
            let z = -self.wo;
            let (t, b) = z.frame();
            return Sample { wi: (t * d.x + b * d.y + z * d.z).normalize(), weight: V3::ONE, pdf: sampling::hg(d.z, self.toon_size), ray: RAY_DIFFUSE, diffuse_share: 1.0, roughness: 1.0 };
        }
        let mut x = pick - self.p_subsurface;
        let (mut wi, mut ray, mut rough) = (V3::ZERO, 0u32, 1.0f32);
        let mut done = false;
        // the exact weight, where dividing the evaluation by its density would be imprecise
        let mut exact = V3::splat(-1.0);
        if self.p_base > 0.0 {
            if x < self.p_base {
                let v = clamp(x / self.p_base, 0.0, 0.999_999_9);
                let h = if self.ax > 0.0 { ggx_sample(self.o, self.ax, self.ay, u) } else { v3(0.0, 0.0, 1.0) };
                let c = self.o.dot(h);
                let (r, t) = self.base_color(c);
                let (pr, pt) = (r.max_component(), t.max_component());
                if pr + pt <= 0.0 {
                    return Sample::NONE;
                }
                let k = pr / (pr + pt);
                let sharp = if self.ax > 0.0 { 0 } else { RAY_SINGULAR };
                let (d, w, p) = if v < k {
                    ray = RAY_GLOSSY | RAY_REFLECTION | sharp;
                    let d = self.o.reflect(h);
                    if d.z <= 0.0 {
                        return Sample::NONE;
                    }
                    (d, r, k)
                } else {
                    ray = RAY_TRANSMISSION | sharp | if sharp == 0 { RAY_GLOSSY } else { 0 };
                    match refract(self.o, h, self.eta) {
                        Some(d) if d.z < 0.0 => (d, t, 1.0 - k),
                        _ => return Sample::NONE,
                    }
                };
                wi = self.world(d);
                rough = self.roughness;
                if sharp != 0 {
                    return Sample { wi, weight: w / (p * self.p_base), pdf: f32::INFINITY, ray, diffuse_share: 0.0, roughness: 0.0 };
                }
                // no other lobes
                if self.p_base >= 0.9999 {
                    exact = w * (ggx_g2_over_g1(self.o, d, self.ax, self.ay) / p);
                }
                done = true;
            }
            x -= self.p_base;
        }
        if !done && self.p_coat > 0.0 {
            if x < self.p_coat {
                let (t, b) = self.coat_n.frame();
                let o = v3(self.wo.dot(t), self.wo.dot(b), max(self.wo.dot(self.coat_n), 1e-4));
                let a = self.coat_alpha;
                let h = if a > 0.0 { ggx_sample(o, a, a, u) } else { v3(0.0, 0.0, 1.0) };
                let d = o.reflect(h);
                if d.z <= 0.0 {
                    return Sample::NONE;
                }
                wi = t * d.x + b * d.y + self.coat_n * d.z;
                ray = RAY_GLOSSY | RAY_REFLECTION;
                rough = sqrt(a);
                if a == 0.0 {
                    return Sample { wi, weight: V3::splat(self.coat * fresnel(o.z, self.coat_ior) / self.p_coat), pdf: f32::INFINITY, ray: ray | RAY_SINGULAR, diffuse_share: 0.0, roughness: 0.0 };
                }
                done = true;
            }
            x -= self.p_coat;
        }
        if !done && self.p_sheen > 0.0 {
            if x < self.p_sheen {
                let d = self.sheen.sample(u);
                wi = self.sheen_x * d.x + self.n.cross(self.sheen_x) * d.y + self.n * d.z;
                ray = RAY_DIFFUSE | RAY_REFLECTION;
                done = true;
            }
            x -= self.p_sheen;
        }
        if !done && self.p_translucent > 0.0 && x < self.p_translucent {
            let d = sampling::cosine_hemisphere(u);
            wi = self.world(v3(d.x, d.y, -d.z));
            ray = RAY_DIFFUSE | RAY_TRANSMISSION;
            done = true;
        }
        if !done {
            if self.p_diffuse <= 0.0 {
                return Sample::NONE;
            }
            wi = self.world(sampling::cosine_hemisphere(u));
            ray = RAY_DIFFUSE | RAY_REFLECTION;
        }
        let e = self.eval(wi);
        if !(e.pdf > 1e-12) {
            return Sample::NONE;
        }
        let f = e.diffuse + e.specular;
        Sample { wi, weight: if exact.x >= 0.0 { exact } else { f / e.pdf }, pdf: e.pdf, ray, diffuse_share: e.diffuse.max_component() / max(f.max_component(), 1e-20), roughness: rough }
    }
}
