//! [`super::finish`] on the device, for pictures that are on it already: `genga_kernel::develop` does the
//! work, this file says what and in which order.

use super::{ink, finish::{Finish, Tile}, glow, lens::Lens, view::{Grade, Lut}};
use crate::device::{Backend, Key};
use bytemuck::cast_slice;
use image::RgbaImage;
use genga_core::*;
use genga_kernel::{develop::{self as kd, Develop, Found, Layer, Net}, math as km, types::*};
use std::sync::Arc;

const NET: Key = 125;
const FOUND: Key = 126;
const COUNT: Key = 127;
const INK: Key = 130;
const PICTURE: Key = 131;
const TABLE: Key = 132;
const GRAIN: Key = 133;
const PAPER: Key = 134;
const BENT: Key = 135;
const BENT_INK: Key = 136;
const STREAKS: Key = 137;
// one key per level
const BLOOM: Key = 140;
const SOFT: Key = 160;

/// Tables that are on the device already.
#[derive(Default)]
pub struct Room {
    lut: Option<(Arc<Lut>, u64)>,
    grain: Option<(Arc<Tile>, u64)>,
    paper: Option<(Arc<Tile>, u64)>,
}
fn keep<T>(d: &mut dyn Backend, at: &mut Option<(Arc<T>, u64)>, key: Key, new: &Arc<T>, bytes: &[u8]) -> Result<u64> {
    if !at.as_ref().is_some_and(|(old, _)| Arc::ptr_eq(old, new)) {
        *at = Some((new.clone(), d.upload(key, bytes)?));
    }
    Ok(at.as_ref().unwrap().1)
}

/// Find ink lines in the line buffers that `p` points to and bring home what `ink::draw` needs of them.
/// `f` keeps its memory from picture to picture; entries that do not lie beside a line are old.
pub fn net(d: &mut dyn Backend, p: &Params, set: &LineSettings, view: &crate::View, f: &mut crate::Frame) -> Result<()> {
    let s = p.film.guide_scale;
    let (w, h) = (p.width * s, p.height * s);
    let n = w as usize * h as usize;
    (f.width, f.height, f.aux_scale, f.pixel_size, f.blur) = (p.width, p.height, s, view.pixel_size(), view.blur());
    if f.net.len() != n {
        (f.net, f.depth, f.instance_id, f.material_id, f.line) = (vec![0; n], vec![0.0; n], vec![0; n], vec![0; n], vec![[0.0; 4]; n]);
    }
    let mut most = n as u32 / 16;
    let mut p = *p;
    p.develop = Develop { net: Net { rules: ink::rules(set, p.width, p.height, f.pixel_size), at: d.output(NET, n)? as _, ..Net::NONE }, ..Develop::NONE };
    let run = |d: &mut dyn Backend, p: &Params, mode: u32| d.launch(&Params { mode, y0: 0, ..*p }, w, h);
    run(d, &p, MODE_NET)?;
    let found = loop {
        let v = &mut p.develop.net;
        (v.found, v.count, v.most) = (d.output(FOUND, most as usize * size_of::<Found>())? as _, d.output(COUNT, 4)? as _, most);
        run(d, &p, MODE_FOUND)?;
        let mut count = [0u32];
        d.download(COUNT, bytemuck::cast_slice_mut(&mut count))?;
        if count[0] <= most {
            let mut v = vec![[0u32; size_of::<Found>() / 4]; count[0] as usize];
            d.download(FOUND, bytemuck::cast_slice_mut(&mut v))?;
            break v;
        }
        most = count[0];
    };
    d.download(NET, &mut f.net)?;
    for v in found {
        let i = v[4] as usize;
        f.line[i] = ink::color([v[0], v[1], v[2], v[3]].map(f32::from_bits), set.color, set.color_from_surface);
        (f.depth[i], f.instance_id[i], f.material_id[i]) = (f32::from_bits(v[5]), v[6], v[7]);
    }
    Ok(())
}

/// `color`: address of the traced light, `width * height` of `p`. `ink`: from [`super::ink`], or empty.
pub fn develop(d: &mut dyn Backend, room: &mut Room, p: &Params, color: u64, ink: &[u32], scene: &Scene, frame: f32) -> Result<RgbaImage> {
    let (w, h) = (p.width, p.height);
    let n = w as usize * h as usize;
    let s = &scene.post;
    let gain = scene.view.exposure.exp2();
    let fx = Finish::new(s, w as usize, h as usize, frame);
    let lut = Lut::of(&scene.view, Grade::of(s));
    let table = match &*lut {
        Lut::Curve(t) => cast_slice(t),
        Lut::Cube(t) => cast_slice(t),
    };
    let mut p = *p;
    let v = &mut p.develop;
    *v = Develop {
        color: Layer { at: color as _, w, h },
        out: d.output(PICTURE, n * 4)? as _,
        table: keep(d, &mut room.lut, TABLE, &lut, table)? as _,
        cube: matches!(*lut, Lut::Cube(_)) as u32,
        gain,
        sharpen: s.sharpen.max(0.0),
        vignette: s.vignette.max(0.0),
        halftone: fx.halftone.as_ref().map_or(0.0, |t| t.amount),
        halftone_step: fx.halftone.as_ref().map_or(0.0, |t| t.step.x),
        posterize: fx.levels.unwrap_or(0.0),
        bars: km::v2(fx.bars.x, fx.bars.y),
        ..Develop::NONE
    };
    if !ink.is_empty() {
        v.ink = d.upload(INK, cast_slice(ink))? as _;
    }
    if let Some(g) = &fx.grain {
        (v.grain, v.grain_shift) = (g.amount, g.shift.map(|(x, y)| [x as u32, y as u32]));
        v.grain_tile = keep(d, &mut room.grain, GRAIN, &g.tile, cast_slice(&g.tile.0))? as _;
    }
    if let Some((amount, t)) = &fx.paper {
        v.paper = *amount;
        v.paper_tile = keep(d, &mut room.paper, PAPER, t, cast_slice(&t.0))? as _;
    }
    let run = |d: &mut dyn Backend, v: &Develop, mode: u32, y0: u32, (w, h): (u32, u32)| d.launch(&Params { mode, y0, develop: *v, ..p }, w, h);

    if let Some(l) = Lens::new(w as usize, h as usize, s.lens_distortion, s.chromatic_aberration) {
        let mut v = p.develop;
        (v.lens, v.from) = (kd::Lens { unit: l.unit, bend: l.bend, zoom: l.zoom, split: l.split }, v.color);
        v.to = Layer { at: d.output(BENT, n * 16)? as _, w, h };
        if !v.ink.is_null() {
            v.to_ink = d.output(BENT_INK, n * 4)? as _;
        }
        run(d, &v, MODE_LENS, 0, (w, h))?;
        (p.develop.color, p.develop.ink) = (v.to, v.to_ink);
    }

    // ---- light that spreads
    let mut v = p.develop;
    let (bloom, streaks, diffusion) = (s.bloom.max(0.0), s.streaks.max(0.0), s.diffusion.max(0.0));
    let half = h as f32 * 0.5;
    let size = (w.div_ceil(2), h.div_ceil(2));
    let layer = |d: &mut dyn Backend, key: Key, (w, h): (u32, u32)| Ok::<_, Error>(Layer { at: d.output(key, w as usize * h as usize * 16)? as _, w, h });
    // half the picture's size, blurred: level i spreads over 2^i pixels and gets weights[i]
    let spread = |d: &mut dyn Backend, v: &Develop, base: Layer, key: Key, weights: &[f32]| -> Result<()> {
        let mut levels = vec![base];
        while levels.len() < weights.len() && levels.last().is_some_and(|l| l.w.max(l.h) > 2) {
            let from = *levels.last().unwrap();
            let to = layer(d, key + levels.len() as Key, (from.w.div_ceil(2), from.h.div_ceil(2)))?;
            run(d, &Develop { from, to, light: kd::LIGHT_ALL, ..*v }, MODE_SHRINK, 0, (to.w, to.h))?;
            levels.push(to);
        }
        // what cannot be made smaller goes to the last level
        let last = levels.len() - 1;
        run(d, &Develop { from: Layer::NONE, to: levels[last], keep: weights[last..].iter().sum(), ..*v }, MODE_ENLARGE, 0, (levels[last].w, levels[last].h))?;
        for i in (0..last).rev() {
            run(d, &Develop { from: levels[i + 1], to: levels[i], keep: weights[i], ..*v }, MODE_ENLARGE, 0, (levels[i].w, levels[i].h))?;
        }
        Ok(())
    };
    if bloom + streaks > 0.0 {
        (v.threshold, v.moved) = (s.bloom_threshold.max(1e-3), bloom.min(1.0));
        let base = layer(d, BLOOM, size)?;
        run(d, &Develop { from: v.color, to: base, light: kd::LIGHT_BRIGHT, ..v }, MODE_SHRINK, 0, size)?;
        if streaks > 0.0 {
            let to = layer(d, STREAKS, size)?;
            for (columns, lines) in [(0, size.1), (1, size.0)] {
                run(d, &Develop { from: base, to, keep: streaks, ..v }, MODE_STREAK, columns, (lines, 1))?;
            }
            v.streaks = to;
        }
        if bloom > 0.0 {
            spread(d, &v, base, BLOOM, &glow::octaves(1.0, s.bloom_radius.clamp(0.0, 1.0) * half * 0.5))?;
            let c = s.bloom_color;
            (v.bloom, v.bloom_tint) = (base, km::v4(c[0], c[1], c[2], 1.0) * bloom);
        }
    }
    if diffusion > 0.0 {
        let base = layer(d, SOFT, size)?;
        run(d, &Develop { from: v.color, to: base, light: kd::LIGHT_SOFT, ..v }, MODE_SHRINK, 0, size)?;
        spread(d, &v, base, SOFT, &glow::octaves(half * 0.008, half * 0.035))?;
        (v.soft, v.diffusion) = (base, diffusion.min(1.0));
    }
    v.flat = (bloom + streaks + diffusion + v.vignette == 0.0 && !fx.varies()) as u32;

    run(d, &v, MODE_PICTURE, 0, (w, h))?;
    let mut out = vec![0u8; n * 4];
    d.download(PICTURE, &mut out)?;
    Ok(RgbaImage::from_raw(w, h, out).unwrap())
}
