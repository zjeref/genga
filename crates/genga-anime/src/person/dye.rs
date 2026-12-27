//! One colour for the hair of a head that was made from its front alone.

use super::{Soup, clean::{Texel, from_lab, texels}, join::color, view::lab};
use genga_core::*;
use image::RgbaImage;
use rayon::prelude::*;

fn differ(a: Vec3, b: Vec3) -> f32 {
    (a - b).abs().dot(vec3(0.45, 1.0, 1.0))
}
/// The colour that most of a surface has, and the share of it that has it.
fn main_color(list: &[(Vec3, f32)]) -> Option<(Vec3, f32)> {
    let all: f32 = list.iter().map(|c| c.1).sum();
    let near = |c: Vec3| list.iter().filter(|o| differ(o.0, c) < 12.0).fold((Vec3::ZERO, 0.0), |s, o| (s.0 + o.0 * o.1, s.1 + o.1));
    let best = list.par_iter().step_by((list.len() / 300).max(1)).map(|c| near(c.0)).max_by(|a, b| a.1.total_cmp(&b.1))?;
    (best.1 > 0.0).then(|| (best.0 / best.1, best.1 / all))
}
/// A generator that sees a head from the front only makes up what is behind: a cap in another colour, where the figure
/// has the hair of its brow all round. `head`, on its place, gets that colour there; `body` is the whole figure with its
/// old head. Only where the old head has
/// one colour there and nothing of the other. True when something changed.
pub fn dye(head: &Soup, pic: &mut RgbaImage, body: (&Soup, &RgbaImage), chin: f32, size: f32) -> bool {
    // colour, height, direction and area of every face
    type Face = (Vec3, f32, f32, f32);
    let look = |s: &Soup, pic: &RgbaImage| -> Vec<Face> {
        s.f.par_iter().map(|f| {
            let [a, b, c] = f.v.map(|v| s.p[v as usize]);
            let n = (b - a).cross(c - a);
            (color(f, pic), (a.z + b.z + c.z) / 3.0, n.normalize_or_zero().y, n.length() * 0.5)
        }).collect()
    };
    let (new, old) = (look(head, pic), look(body.0, body.1));
    let crown = |l: &[Face], from: f32, dir: std::ops::Range<f32>| -> Vec<(Vec3, f32)> { l.iter().filter(|f| f.1 > chin + from * size && dir.contains(&f.2)).map(|f| (f.0, f.3)).collect() };
    // beside and behind: the main colour of the old head, and the largest one of the new head that the old one has not
    let (own, was) = (crown(&new, 0.45, -0.2..2.0), crown(&old, 0.45, -0.2..2.0));
    let share = |l: &[(Vec3, f32)], c: Vec3, near: f32| l.iter().filter(|f| differ(f.0, c) < near).map(|f| f.1).sum::<f32>() / l.iter().map(|f| f.1).sum::<f32>().max(1e-9);
    let Some((right, much)) = main_color(&was) else { return false };
    // light and shade of one colour do not count
    let other = |c: Vec3| (c - right).with_x(0.0).length() > 9.0 && differ(c, right) > 16.0;
    let Some((wrong, _)) = main_color(&own.iter().copied().filter(|c| other(c.0)).collect::<Vec<_>>()) else { return false };
    // the brow, which the picture did show, has the colour of the old head
    let brow = crown(&new, 0.45, -2.0..-0.4);
    if much < 0.4 || !other(wrong) || share(&own, wrong, 14.0) < 0.3 || share(&was, wrong, 14.0) > 0.35 * share(&own, wrong, 14.0) || share(&brow, right, 20.0) < 0.2 {
        return false;
    }
    let hair = main_color(&new.iter().filter(|f| differ(f.0, right) < 20.0).map(|f| (f.0, f.3)).collect::<Vec<_>>()).map_or(right, |c| c.0);
    // all that hangs together with the back of the head in the wrong colour
    let mut at: Vec<Vec<u32>> = vec![vec![]; head.p.len()];
    head.f.iter().enumerate().for_each(|(i, f)| f.v.iter().for_each(|v| at[*v as usize].push(i as u32)));
    let mut on: Vec<bool> = new.iter().map(|f| f.1 > chin + 0.45 * size && f.2 > -0.2 && differ(f.0, wrong) < 14.0).collect();
    let mut open: Vec<usize> = (0..on.len()).filter(|i| on[*i]).collect();
    while let Some(i) = open.pop() {
        for o in head.f[i].v.iter().flat_map(|v| &at[*v as usize]).map(|o| *o as usize) {
            if !on[o] && differ(new[o].0, wrong) < 20.0 {
                on[o] = true;
                open.push(o);
            }
        }
    }
    // with the faces around it, where both colours run into each other
    let near: Vec<bool> = { let mut v = vec![false; head.p.len()]; head.f.iter().zip(&on).filter(|x| *x.1).for_each(|(f, _)| f.v.iter().for_each(|k| v[*k as usize] = true)); v };
    let part = Soup { f: head.f.iter().filter(|f| f.v.iter().any(|v| near[*v as usize])).copied().collect(), ..head.clone() };
    let (step, weigh) = (hair - wrong, vec3(0.45, 1.0, 1.0));
    let across = step * weigh;
    let old = pic.clone();
    for Texel(x, y, ..) in texels(&part, &old, f32::MIN) {
        let from = old.get_pixel(x, y).0;
        let c = lab([from[0], from[1], from[2]]);
        // how much of the wrong colour is in it; what is neither of both stays
        let t = 1.0 - ((c - wrong) * weigh).dot(across) / across.length_squared();
        let w = t.clamp(0.0, 1.0) * (1.0 - smoothstep(16.0, 30.0, ((c - wrong) * weigh - across * (1.0 - t)).with_x(0.0).length()));
        if w > 0.0 {
            let c = from_lab(c + step * w).to_array().map(|v| v.round().clamp(0.0, 255.0) as u8);
            pic.get_pixel_mut(x, y).0[..3].copy_from_slice(&c);
        }
    }
    true
}
