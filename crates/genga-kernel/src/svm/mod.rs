//! Shader virtual machine: runs node trees that `genga_render::shaders` compiled.
//!
//! A program is a list of `u32`: word 0 says where its constants start, instructions follow. An
//! instruction is one word `op | register << 8 | parameter << 16`, then its operands packed two per
//! word, then sometimes raw data (tables). An operand is a register or, with [`CONST`], a constant;
//! vectors take three neighbours, or with [`SPLAT`] one number three times. Results go to registers of
//! one `f32` each. The compiler reuses registers as soon as a value is not needed any more.
//!
//! A program ends with one of the `END_*` instructions, whose operands are the answer. Mix Shader
//! compiles to [`op::PICK`], a jump, so only the shader that was picked is evaluated.

use crate::{math::*, shade::*};
use core::mem::MaybeUninit;

pub mod color;
pub mod image;
pub mod maths;
pub mod noise;
pub mod sky;
pub mod textures;
pub mod vectors;
pub mod voronoi;

pub use image::ImageDesc;

/// Pointers to everything compiled programs read. Same layout on host and device.
/// `genga_render::shaders::ShaderSet::upload` fills it in.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Programs {
    /// all programs back to back
    pub code: *const u32,
    pub images: *const ImageDesc,
}
unsafe impl Send for Programs {}
unsafe impl Sync for Programs {}

/// Registers of the machine.
pub const REGISTERS: usize = 96;
/// Operand: index into the program's constants instead of a register.
pub const CONST: u32 = 0x8000;
/// Vector operand: the same number for x, y and z.
pub const SPLAT: u32 = 0x4000;
/// Operand of a normal or tangent that is not connected: take the surface's own.
pub const NONE: u32 = 0xffff;

/// Instruction numbers, dense so that `match` becomes a jump table.
pub mod op {
    // values: common ones first
    pub const INPUT: u32 = 0;
    pub const IMAGE: u32 = 1;
    pub const MATH: u32 = 2;
    pub const VMATH: u32 = 3;
    pub const VTOF: u32 = 4;
    pub const BLEND: u32 = 5;
    pub const RAMP: u32 = 6;
    pub const NOISE: u32 = 7;
    pub const COMBINE: u32 = 8;
    pub const TRANSFORM: u32 = 9;
    pub const MAP_RANGE: u32 = 10;
    pub const CLAMP: u32 = 11;
    pub const TABLE: u32 = 12;
    pub const COLOR: u32 = 13;
    pub const HSV: u32 = 14;
    pub const BRIGHT_CONTRAST: u32 = 15;
    pub const GAMMA: u32 = 16;
    pub const BUMP: u32 = 17;
    pub const NORMAL_MAP: u32 = 18;
    pub const FRESNEL: u32 = 19;
    pub const LAYER_WEIGHT: u32 = 20;
    pub const MAPPING: u32 = 21;
    pub const ROTATE: u32 = 22;
    pub const SPACE: u32 = 23;
    pub const TANGENT: u32 = 24;
    pub const WIREFRAME: u32 = 25;
    pub const VORONOI: u32 = 26;
    pub const WAVE: u32 = 27;
    pub const MAGIC: u32 = 28;
    pub const CHECKER: u32 = 29;
    pub const BRICK: u32 = 30;
    pub const GRADIENT: u32 = 31;
    pub const WHITE_NOISE: u32 = 32;
    pub const IMAGE_PROJECT: u32 = 33;
    pub const ENVIRONMENT: u32 = 34;
    pub const SKY: u32 = 35;
    pub const ANIME_SKY: u32 = 36;
    pub const OPENNESS: u32 = 37;
    pub const LIGHT: u32 = 38;
    pub const PICK: u32 = 39;
    pub const TURN: u32 = 40;
    // ends: the operands are the result
    pub const FIRST_END: u32 = 41;
    pub const END_VALUE: u32 = 41;
    pub const END_PRINCIPLED: u32 = 42;
    pub const END_SIMPLE: u32 = 43;
    pub const END_TOON: u32 = 44;
    pub const END_MEDIUM: u32 = 45;
}
/// What [`op::INPUT`] reads; bits 6..8 of the parameter say to look a little to the side (Bump).
pub mod input {
    pub const POSITION: u32 = 0;
    pub const NORMAL: u32 = 1;
    pub const GEO_NORMAL: u32 = 2;
    pub const INCOMING: u32 = 3;
    pub const TANGENT: u32 = 4;
    pub const UV: u32 = 5;
    pub const COLOR: u32 = 6;
    pub const OBJECT_POSITION: u32 = 7;
    pub const OBJECT_NORMAL: u32 = 8;
    pub const GENERATED: u32 = 9;
    pub const CAMERA_POSITION: u32 = 10;
    pub const WINDOW: u32 = 11;
    pub const REFLECTION: u32 = 12;
    pub const PARAMETRIC: u32 = 13;
    pub const OBJECT_LOCATION: u32 = 14;
    pub const OBJECT_COLOR: u32 = 15;
    pub const VIEW_VECTOR: u32 = 16;
    /// from here on: single numbers
    pub const FIRST_SCALAR: u32 = 17;
    pub const COLOR_ALPHA: u32 = 17;
    pub const OBJECT_ALPHA: u32 = 18;
    pub const OBJECT_INDEX: u32 = 19;
    pub const MATERIAL_INDEX: u32 = 20;
    pub const OBJECT_RANDOM: u32 = 21;
    pub const ISLAND_RANDOM: u32 = 22;
    pub const PARTICLE_AGE: u32 = 23;
    pub const BACKFACING: u32 = 24;
    pub const POINTINESS: u32 = 25;
    pub const VIEW_DEPTH: u32 = 26;
    pub const VIEW_DISTANCE: u32 = 27;
    pub const RAY_LENGTH: u32 = 28;
    pub const RAY_DEPTH: u32 = 29;
    pub const SECONDS: u32 = 30;
    pub const FRAME: u32 = 31;
    /// 32 + n: bit n of `ShadeInput::ray`
    pub const RAY_BIT: u32 = 32;
}

/// The machine's state: small, so that it fits a GPU stack.
pub struct Vm {
    /// next word to read
    pc: *const u32,
    start: *const u32,
    constants: *const u32,
    images: *const ImageDesc,
    /// random number for picking shaders, used up and stretched again by every pick
    pick: f32,
    registers: [MaybeUninit<f32>; REGISTERS],
}
impl Vm {
    #[inline(always)]
    pub unsafe fn new(p: &Programs, start: u32, pick: f32) -> Vm {
        unsafe {
            let start = p.code.add(start as usize);
            Vm { pc: start.add(1), start, constants: start.add(*start as usize), images: p.images, pick, registers: [const { MaybeUninit::uninit() }; REGISTERS] }
        }
    }
    /// 16-bit operand number `i` of the current instruction
    #[inline(always)]
    unsafe fn arg(&self, i: usize) -> u32 {
        let w = unsafe { *self.pc.add(i >> 1) };
        if i & 1 == 0 { w & 0xffff } else { w >> 16 }
    }
    #[inline(always)]
    unsafe fn read(&self, a: u32, k: u32) -> f32 {
        unsafe {
            let i = ((a & 0x3fff) + if a & SPLAT != 0 { 0 } else { k }) as usize;
            if a & CONST != 0 { f32::from_bits(*self.constants.add(i)) } else { self.registers.get_unchecked(i).assume_init() }
        }
    }
    #[inline(always)]
    pub unsafe fn f(&self, i: usize) -> f32 {
        unsafe { self.read(self.arg(i), 0) }
    }
    #[inline(always)]
    pub unsafe fn v(&self, i: usize) -> V3 {
        unsafe {
            let a = self.arg(i);
            v3(self.read(a, 0), self.read(a, 1), self.read(a, 2))
        }
    }
    /// A direction, or `own` when nothing is connected.
    #[inline(always)]
    pub unsafe fn dir(&self, i: usize, own: V3) -> V3 {
        unsafe {
            if self.arg(i) == NONE {
                return own;
            }
            let v = self.v(i);
            let l = v.length_sq();
            if l > 1e-20 && l < 1e20 { v * rsqrt(l) } else { own }
        }
    }
    /// the same without setting its length to 1: Blender takes linked normals as they are here
    #[inline(always)]
    unsafe fn slant(&self, i: usize, own: V3) -> V3 {
        unsafe { if self.arg(i) == NONE { own } else { self.v(i) } }
    }
    /// raw word after `n` operands
    #[inline(always)]
    unsafe fn word(&self, n: usize, i: usize) -> u32 {
        unsafe { *self.pc.add(n.div_ceil(2) + i) }
    }
    #[inline(always)]
    unsafe fn next(&mut self, operands: usize, words: usize) {
        self.pc = unsafe { self.pc.add(operands.div_ceil(2) + words) };
    }
    #[inline(always)]
    unsafe fn set(&mut self, i: u32, v: f32) {
        unsafe { self.registers.get_unchecked_mut(i as usize).write(v) };
    }
    #[inline(always)]
    unsafe fn set3(&mut self, i: u32, v: V3) {
        unsafe {
            self.set(i, v.x);
            self.set(i + 1, v.y);
            self.set(i + 2, v.z);
        }
    }

    /// Run until an `END_*` instruction and return its first word; `f`, `v` and `dir` then read its
    /// operands.
    #[inline(always)]
    pub unsafe fn run<P: Probe>(&mut self, s: &ShadeInput, probe: &P) -> u32 {
        unsafe {
            loop {
                let w = *self.pc;
                self.pc = self.pc.add(1);
                let (o, out, p) = (w & 0xff, w >> 8 & 0xff, w >> 16);
                match o {
                    op::INPUT => {
                        if p & 63 < input::FIRST_SCALAR {
                            self.set3(out, vectors::input3(s, p & 63, p >> 6));
                        } else {
                            self.set(out, vectors::input1(s, p & 63));
                        }
                    }
                    op::IMAGE => {
                        let d = &*self.images.add(self.word(1, 0) as usize);
                        let uv = self.v(0);
                        let c = image::sample(d, v2(uv.x, uv.y), s.footprint_uv, p & 7, image::extend_of(p));
                        self.next(1, 1);
                        self.image_result(out, p, c);
                    }
                    op::MATH => {
                        let r = maths::math(p & 0xff, self.f(0), self.f(1), self.f(2));
                        self.next(3, 0);
                        self.set(out, if p & 0x100 != 0 { saturate(r) } else { r });
                    }
                    op::VMATH => {
                        let r = maths::vector_math(p, self.v(0), self.v(1), self.v(2));
                        self.next(3, 0);
                        self.set3(out, r);
                    }
                    op::VTOF => {
                        let r = maths::vector_to_float(p, self.v(0), self.v(1));
                        self.next(2, 0);
                        self.set(out, r);
                    }
                    op::BLEND => {
                        let t = self.f(0);
                        let t = if p & 0x100 != 0 { saturate(t) } else { t };
                        let r = color::blend(p & 0xff, t, self.v(1), self.v(2));
                        self.next(3, 0);
                        self.set3(out, if p & 0x200 != 0 { r.map(saturate) } else { r });
                    }
                    op::RAMP => {
                        let c = ramp(self.pc.add(1), p >> 2, p & 3, self.f(0));
                        self.next(1, (p >> 2) as usize * 5);
                        self.set3(out, c.xyz());
                        self.set(out + 3, c.w);
                    }
                    op::NOISE => {
                        let v = self.v(0);
                        let k = self.f(2);
                        let f = noise::Fractal { kind: p & 7, dims: (p >> 3 & 3) + 1, normalize: p & 32 != 0, seen: if p & 0x80 != 0 { noise::SEEN_FAR } else { !0 }, detail: self.f(3), roughness: self.f(4), lacunarity: self.f(5), offset: self.f(6), gain: self.f(7) };
                        // 1D noise runs along W
                        let q = if f.dims == 1 { v4(self.f(1), 0.0, 0.0, 0.0) } else { v.extend(self.f(1)) } * k;
                        let color = p & 64 != 0;
                        let r = noise::noise_texture(q, &f, self.f(8), color);
                        self.next(9, 0);
                        if color { self.set3(out, r) } else { self.set(out, r.x) }
                    }
                    op::COMBINE => {
                        let r = v3(self.f(0), self.f(1), self.f(2));
                        self.next(3, 0);
                        self.set3(out, r);
                    }
                    op::TRANSFORM => {
                        // 12 constants: a 3x4 matrix, row by row
                        let v = self.v(0);
                        let m = self.arg(1);
                        let row = |k: u32| self.read(m, k) * v.x + self.read(m, k + 1) * v.y + self.read(m, k + 2) * v.z + self.read(m, k + 3);
                        let r = v3(row(0), row(4), row(8));
                        self.next(2, 0);
                        self.set3(out, if p != 0 { maths::safe_normalize(r) } else { r });
                    }
                    op::MAP_RANGE => {
                        let r = maths::map_range(p & 3, p & 4 != 0, self.f(0), self.f(1), self.f(2), self.f(3), self.f(4), self.f(5));
                        self.next(6, 0);
                        self.set(out, r);
                    }
                    op::CLAMP => {
                        let (x, a, b) = (self.f(0), self.f(1), self.f(2));
                        self.next(3, 0);
                        self.set(out, if p != 0 && a > b { clamp(x, b, a) } else { clamp(x, a, b) });
                    }
                    op::TABLE => {
                        // evenly spaced curves: first x, last x, then n rows of 3 or 4 values. Every channel
                        // has its own x, or (bit 0) all share one
                        let (n, wide) = (p >> 2, 3 + (p >> 1 & 1));
                        let (x, t) = (self.v(0), self.pc.add(1));
                        let x = if p & 1 != 0 { V3::splat(x.x) } else { x };
                        let r = v3(table(t, 0, n, wide, x.x), table(t, 1, n, wide, x.y), table(t, 2, n, wide, x.z));
                        let w = if wide == 4 { table(t, 3, n, wide, x.x) } else { 0.0 };
                        self.next(1, 2 + (n * wide) as usize);
                        self.set3(out, r);
                        if wide == 4 {
                            self.set(out + 3, w);
                        }
                    }
                    op::COLOR => {
                        let c = self.v(0);
                        self.next(1, 0);
                        self.set3(
                            out,
                            match p {
                                0 => color::rgb_to_hsv(c),
                                1 => color::hsv_to_rgb(c),
                                2 => color::rgb_to_hsl(c),
                                _ => color::hsl_to_rgb(c),
                            },
                        );
                    }
                    op::HSV => {
                        let c = self.v(4);
                        let h = color::rgb_to_hsv(c);
                        let r = color::hsv_to_rgb(v3(fract(h.x + self.f(0) + 0.5), saturate(h.y * self.f(1)), h.z * self.f(2)));
                        let r = c.lerp(r, self.f(3)).max(V3::ZERO);
                        self.next(5, 0);
                        self.set3(out, r);
                    }
                    op::BRIGHT_CONTRAST => {
                        let (a, b) = (1.0 + self.f(2), self.f(1) - self.f(2) * 0.5);
                        let r = self.v(0).map(|c| max(a * c + b, 0.0));
                        self.next(3, 0);
                        self.set3(out, r);
                    }
                    op::GAMMA => {
                        let g = self.f(1);
                        let r = self.v(0).map(|c| if c > 0.0 { powf(c, g) } else { c });
                        self.next(2, 0);
                        self.set3(out, r);
                    }
                    op::BUMP => {
                        let n = self.slant(0, s.normal);
                        let r = vectors::bump(s, n, self.f(1), self.f(2), self.f(3), self.f(4), self.f(5), p);
                        self.next(6, 0);
                        self.set3(out, r);
                    }
                    op::NORMAL_MAP => {
                        let r = vectors::normal_map(s, p, self.f(0), self.v(1));
                        self.next(2, 0);
                        self.set3(out, r);
                    }
                    op::FRESNEL => {
                        let e = max(self.f(0), 1e-5);
                        let r = vectors::fresnel(self.slant(1, s.normal).dot(s.incoming), if s.backfacing != 0.0 { 1.0 / e } else { e });
                        self.next(2, 0);
                        self.set(out, r);
                    }
                    op::LAYER_WEIGHT => {
                        let r = vectors::layer_weight(s, self.f(0), self.slant(1, s.normal), p != 0);
                        self.next(2, 0);
                        self.set(out, r);
                    }
                    op::MAPPING => {
                        let r = vectors::mapping(p, self.v(0), self.v(1), self.v(2), self.v(3));
                        self.next(4, 0);
                        self.set3(out, r);
                    }
                    op::ROTATE => {
                        let r = vectors::rotate(p, self.v(0), self.v(1), self.v(2), self.f(3));
                        self.next(4, 0);
                        self.set3(out, r);
                    }
                    op::SPACE => {
                        let r = vectors::change_space(s, p, self.v(0));
                        self.next(1, 0);
                        self.set3(out, r);
                    }
                    op::TANGENT => self.set3(out, vectors::tangent(s, p)),
                    op::WIREFRAME => {
                        let size = self.f(0) * if p != 0 { s.footprint } else { 1.0 };
                        self.next(1, 0);
                        self.set(out, (s.edge_distance < size * 0.5) as u32 as f32);
                    }
                    op::VORONOI => {
                        let dims = (p >> 3 & 3) + 1;
                        let k = self.f(2);
                        let v = voronoi::Voronoi {
                            dims,
                            feature: p & 7,
                            metric: p >> 5 & 3,
                            normalize: p & 128 != 0,
                            full: p & 256 != 0,
                            detail: self.f(3),
                            roughness: max(self.f(4), 0.0),
                            lacunarity: self.f(5),
                            smoothness: clamp(self.f(6) * 0.5, 0.0, 0.5),
                            exponent: self.f(7),
                            randomness: saturate(self.f(8)),
                        };
                        let q = self.v(0);
                        let q = match dims {
                            1 => v4(self.f(1), 0.0, 0.0, 0.0),
                            2 => v4(q.x, q.y, 0.0, 0.0),
                            3 => q.extend(0.0),
                            _ => q.extend(self.f(1)),
                        } * k;
                        let c = voronoi::voronoi(q, &v);
                        self.next(9, 0);
                        self.set(out, c.distance);
                        if v.full {
                            self.set3(out + 1, c.color);
                            let q = if k != 0.0 { c.position / k } else { V4::splat(0.0) };
                            let (xyz, w) = if dims == 1 { (V3::ZERO, q.x) } else { (q.xyz(), q.w) };
                            self.set3(out + 4, xyz);
                            self.set(out + 7, w);
                        }
                    }
                    op::WAVE => {
                        let r = textures::wave(self.v(0) * self.f(1), p & 1 != 0, p >> 1 & 3, p >> 3 & 3, self.f(2), self.f(3), self.f(4), self.f(5), self.f(6));
                        self.next(7, 0);
                        self.set(out, r);
                    }
                    op::MAGIC => {
                        let r = textures::magic(self.v(0) * self.f(1), p, self.f(2));
                        self.next(3, 0);
                        self.set3(out, r);
                    }
                    op::CHECKER => {
                        let r = textures::checker(self.v(0) * self.f(1));
                        self.next(2, 0);
                        self.set(out, r);
                    }
                    op::BRICK => {
                        let b = textures::Brick {
                            offset: self.f(7),
                            squash: self.f(8),
                            offset_every: p & 0xff,
                            squash_every: p >> 8,
                            mortar: self.f(2),
                            smooth: self.f(3),
                            bias: self.f(4),
                            width: self.f(5),
                            height: self.f(6),
                        };
                        let r = textures::brick(self.v(0) * self.f(1), &b);
                        self.next(9, 0);
                        self.set(out, r.0);
                        self.set(out + 1, r.1);
                    }
                    op::GRADIENT => {
                        let r = textures::gradient(self.v(0), p);
                        self.next(1, 0);
                        self.set(out, r);
                    }
                    op::WHITE_NOISE => {
                        let (dims, q) = ((p & 3) + 1, self.v(0));
                        let w = self.f(1);
                        self.next(2, 0);
                        let r = noise::white(q, w, dims, p & 4 != 0);
                        if p & 4 != 0 { self.set3(out, r) } else { self.set(out, r.x) }
                    }
                    op::IMAGE_PROJECT => {
                        let d = &*self.images.add(self.word(2, 0) as usize);
                        let c = vectors::project_image(d, s, self.v(0), p, self.f(1));
                        self.next(2, 1);
                        self.image_result(out, p, c);
                    }
                    op::ENVIRONMENT => {
                        let d = &*self.images.add(self.word(1, 0) as usize);
                        let v = self.v(0);
                        self.next(1, 1);
                        let (uv, extend) = if p & 8 != 0 { (image::ball_uv(v), image::EXTEND) } else { (image::globe_uv(v), image::GLOBE) };
                        self.set3(out, image::sample(d, uv, s.footprint_uv, p & 7, extend).xyz());
                    }
                    op::SKY => {
                        let d = &*self.images.add(self.word(1, 0) as usize);
                        let r = sky::physical(d, self.pc.add(2), self.v(0), s.ray & (RAY_CAMERA | RAY_SINGULAR) != 0);
                        self.next(1, 1 + sky::PHYSICAL_WORDS);
                        self.set3(out, r);
                    }
                    op::ANIME_SKY => {
                        let a = sky::Anime {
                            zenith: self.v(1),
                            horizon: self.v(2),
                            ground: self.v(3),
                            cloud: self.v(4),
                            cloud_shade: self.v(5),
                            amount: self.f(6),
                            scale: self.f(7),
                            softness: self.f(8),
                            drift: self.f(9),
                            sun_color: self.v(10),
                            sun_size: self.f(11),
                            stars: self.f(12),
                            sun: self.v(13),
                        };
                        let r = sky::anime(self.v(0), &a);
                        self.next(14, 0);
                        self.set3(out, r);
                    }
                    op::OPENNESS => {
                        let (n, d) = (self.dir(0, s.normal), self.f(1));
                        self.next(2, 0);
                        let r = probe.openness(s.position, if p & 0x8000 != 0 { -n } else { n }, d, p & 0xff, s.rnd, p >> 8 & 7);
                        self.set(out, r);
                    }
                    op::LIGHT => {
                        let (diffuse, glossy) = probe.light(s.position, self.dir(0, s.normal), s.incoming, self.f(1), s.rnd);
                        self.next(2, 0);
                        self.set3(out, diffuse);
                        self.set3(out + 3, glossy);
                    }
                    op::TURN => {
                        let r = vectors::turn(self.v(0), self.dir(1, s.normal), self.f(2));
                        self.next(3, 0);
                        self.set3(out, r);
                    }
                    op::PICK => {
                        // probability of the second shader, then where its code starts
                        let t = saturate(self.f(0));
                        if self.pick < t {
                            self.pick /= t;
                            self.pc = self.start.add(self.word(1, 0) as usize);
                        } else {
                            self.pick = min((self.pick - t) / max(1.0 - t, 1e-7), 0.99999994);
                            self.next(1, 1);
                        }
                    }
                    _ => return w,
                }
            }
        }
    }
    /// The same as a function of its own: one copy of all nodes per kernel is enough to compile.
    #[inline(never)]
    unsafe fn run_apart(&mut self, s: &ShadeInput, q: &Questions) -> u32 {
        unsafe { self.run(s, q) }
    }
    /// The answer of `END_VALUE`; `run` may be called again for the code behind it.
    #[inline(always)]
    pub unsafe fn end_value(&mut self) -> V3 {
        unsafe {
            let v = self.v(0);
            self.next(1, 0);
            v
        }
    }
    #[inline(always)]
    unsafe fn image_result(&mut self, out: u32, p: u32, c: V4) {
        unsafe {
            self.set3(out, c.xyz());
            if p & 64 != 0 {
                self.set(out + 3, c.w);
            }
        }
    }
}

/// `n` elements of position + RGBA, sorted.
#[inline(always)]
unsafe fn ramp(t: *const u32, n: u32, mode: u32, x: f32) -> V4 {
    unsafe {
        let at = |i: u32| t.add(i as usize * 5);
        let num = |p: *const u32, k: usize| f32::from_bits(*p.add(k));
        let color = |p: *const u32| v4(num(p, 1), num(p, 2), num(p, 3), num(p, 4));
        // first element to the right of x
        let mut i = 0;
        while i < n && num(at(i), 0) <= x {
            i += 1;
        }
        if i == 0 {
            return color(at(0));
        }
        let a = at(i - 1);
        if i == n || mode == 0 {
            return color(a);
        }
        let b = at(i);
        let u = (x - num(a, 0)) / max(num(b, 0) - num(a, 0), 1e-9);
        color(a).lerp(color(b), if mode == 2 { u * u * (3.0 - 2.0 * u) } else { u })
    }
}
/// `n` samples of channel `c` of `channels`, over the range in the first two words; straight lines beyond
/// the ends.
#[inline(always)]
unsafe fn table(t: *const u32, c: u32, n: u32, channels: u32, x: f32) -> f32 {
    unsafe {
        let num = |i: u32| f32::from_bits(*t.add(i as usize));
        let (lo, hi) = (num(0), num(1));
        let u = (x - lo) / (hi - lo) * (n - 1) as f32;
        let i = min(max(floor(u), 0.0), (n - 2) as f32);
        let at = |i: u32| num(2 + i * channels + c);
        mix(at(i as u32), at(i as u32 + 1), u - i)
    }
}

/// Run the surface program that starts at `code[start]`.
#[inline(always)]
pub unsafe fn surface<P: Probe>(p: &Programs, start: u32, input: &ShadeInput, probe: &P) -> Closure {
    unsafe {
        let mut vm = Vm::new(p, start, input.rnd.x);
        let w = vm.run(input, probe);
        vm.closure(w, input)
    }
}
impl Vm {
    #[inline(always)]
    unsafe fn closure(&self, w: u32, s: &ShadeInput) -> Closure {
        unsafe {
            let kind = w >> 16;
            let mut c = Closure { kind, normal: s.normal, coat_normal: s.normal, tangent: s.tangent, ..Closure::DEFAULT };
            if w & 0xff < op::END_PRINCIPLED {
                return Closure { kind: CLOSURE_NONE, ..c };
            }
            let color = |i| self.v(i).map(|x| clamp(x, 0.0, 1e6));
            c.normal = self.dir(0, s.normal);
            c.weight = color(1);
            c.alpha = saturate(self.f(2));
            // negative light is a trick that people use
            c.emission = self.v(3).map(|x| clamp(x, -1e9, 1e9));
            c.color = color(4);
            match w & 0xff {
                op::END_PRINCIPLED => {
                    c.tangent = self.dir(5, s.tangent);
                    c.metallic = saturate(self.f(6));
                    c.roughness = saturate(self.f(7));
                    c.ior = max(self.f(8), 1e-5);
                    c.transmission = saturate(self.f(9));
                    c.specular = max(self.f(10), 0.0);
                    c.specular_tint = color(11);
                    c.anisotropic = saturate(self.f(12));
                    c.diffuse_roughness = saturate(self.f(13));
                    c.subsurface = saturate(self.f(14));
                    c.subsurface_radius = color(15);
                    c.subsurface_anisotropy = clamp(self.f(16), 0.0, 0.9);
                    c.sheen = max(self.f(17), 0.0);
                    c.sheen_roughness = saturate(self.f(18));
                    c.sheen_tint = color(19);
                    c.coat = saturate(self.f(20));
                    c.coat_roughness = saturate(self.f(21));
                    c.coat_ior = max(self.f(22), 1.0);
                    c.coat_tint = color(23);
                    c.coat_normal = self.dir(24, s.normal);
                    c.thin_film_thickness = max(self.f(25), 0.0);
                    c.thin_film_ior = max(self.f(26), 1e-5);
                }
                op::END_TOON => {
                    c.toon = Toon {
                        shade_color: color(5),
                        shade_shift: self.f(6),
                        shade_softness: max(self.f(7), 0.0),
                        deep_shade_color: color(8),
                        deep_shade_amount: self.f(9),
                        shadow_strength: saturate(self.f(10)),
                        highlight_color: color(11),
                        highlight_size: self.f(12),
                        highlight_softness: max(self.f(13), 0.0),
                        rim_color: color(14),
                        rim_width: self.f(15),
                        rim_softness: max(self.f(16), 0.0),
                        matcap: color(17),
                        ambient: self.f(18),
                        outline_width: max(self.f(19), 0.0),
                        outline_color: color(20),
                        highlight_stretch: saturate(self.f(21)),
                        rim_pixels: max(self.f(22), 0.0),
                        rim_direction: clamp(self.f(23), -1.0, 1.0),
                        see_through: saturate(self.f(24)),
                        auto_shade: saturate(self.f(25)),
                        simple_shadows: saturate(self.f(26)),
                        pad: [0.0; 2],
                    };
                }
                _ => {
                    // the few numbers the single-purpose shaders have; the compiler maps them
                    c.tangent = self.dir(5, s.tangent);
                    c.roughness = saturate(self.f(6));
                    c.ior = max(self.f(7), 1e-5);
                    c.anisotropic = clamp(self.f(8), -0.99, 0.99);
                    c.diffuse_roughness = saturate(self.f(9));
                    c.metallic = saturate(self.f(10));
                    c.transmission = saturate(self.f(11));
                    c.subsurface = saturate(self.f(12));
                    c.subsurface_radius = color(13);
                    c.subsurface_anisotropy = clamp(self.f(14), 0.0, 0.9);
                }
            }
            c
        }
    }
}
/// How much light goes straight through the surface, per channel: run the program
/// `MaterialInfo::shadow` for shadow rays. No randomness, and only the nodes that matter are evaluated.
#[inline(always)]
pub unsafe fn transmittance<P: Probe>(p: &Programs, start: u32, input: &ShadeInput, probe: &P) -> V3 {
    unsafe { value(p, start, input, probe).map(saturate) }
}
/// The three numbers a program ends with.
#[inline(always)]
pub unsafe fn value<P: Probe>(p: &Programs, start: u32, input: &ShadeInput, probe: &P) -> V3 {
    unsafe {
        let mut vm = Vm::new(p, start, input.rnd.x);
        vm.run(input, probe);
        vm.v(0)
    }
}
/// [`surface`] and [`transmittance`] in one, so that the integrator holds one copy of the machine.
/// `through`: run a `MaterialInfo::shadow` program; the answer is in `color`.
#[inline(always)]
pub unsafe fn material<P: Probe>(p: &Programs, start: u32, through: bool, input: &ShadeInput, probe: &P) -> Closure {
    unsafe {
        let mut vm = Vm::new(p, start, input.rnd.x);
        let w = vm.run(input, probe);
        if through { Closure { kind: CLOSURE_NONE, color: vm.v(0).map(saturate), ..Closure::DEFAULT } } else { vm.closure(w, input) }
    }
}
/// The same on a device, with the one copy of the interpreter that worlds and media use.
#[inline(always)]
pub unsafe fn material_apart(p: &Programs, start: u32, through: bool, input: &ShadeInput, q: &Questions) -> Closure {
    unsafe {
        let mut vm = Vm::new(p, start, input.rnd.x);
        let w = vm.run_apart(input, q);
        if through { Closure { kind: CLOSURE_NONE, color: vm.v(0).map(saturate), ..Closure::DEFAULT } } else { vm.closure(w, input) }
    }
}
/// Radiance of a world program in direction `dir` (unit, pointing away from the scene).
/// `input.ray` tells what kind of ray left the scene, `footprint_uv` how wide it is (1 = the whole
/// circle). The sun disc of a Sky Texture is only drawn for `RAY_CAMERA` and `RAY_SINGULAR`; other rays
/// must sample `WorldInfo::sun` like a lamp.
#[inline(always)]
pub unsafe fn world(p: &Programs, start: u32, dir: V3, input: &ShadeInput) -> V3 {
    let s = ShadeInput { position: dir, normal: -dir, geo_normal: -dir, incoming: -dir, object_position: dir, object_normal: -dir, generated: dir, ..*input };
    unsafe {
        let mut vm = Vm::new(p, start, input.rnd.x);
        vm.run_apart(&s, &Questions::new(V4::splat(1.0), V4::splat(1.0), Questions::MOST));
        vm.v(0)
    }
}
/// Medium of a volume program at a point.
#[inline(always)]
pub unsafe fn medium(p: &Programs, start: u32, input: &ShadeInput) -> Medium {
    unsafe {
        let mut vm = Vm::new(p, start, input.rnd.x);
        vm.run_apart(input, &Questions::new(V4::splat(1.0), V4::splat(1.0), Questions::MOST));
        let sane = |v: V3| v.map(|x| clamp(x, 0.0, 1e9));
        Medium { absorption: sane(vm.v(0)), scattering: sane(vm.v(1)), anisotropy: clamp(vm.f(2), -0.99, 0.99), emission: sane(vm.v(3)) }
    }
}
