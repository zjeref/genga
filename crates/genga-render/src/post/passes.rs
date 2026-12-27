//! Single buffers of a [`Frame`] as pictures, for looking at a scene.

use crate::Frame;
use image::RgbaImage;
use genga_core::*;
use rayon::prelude::*;

/// Names for [`pass`].
pub const PASSES: [&str; 6] = ["depth", "normal", "albedo", "objects", "materials", "motion"];

/// One buffer of the frame as a picture. Black = nothing there.
/// - `depth`: near is bright, far is dark ([`depth_range`] gives the metres)
/// - `normal`: world X, Y, Z as red, green, blue; 0 is middle grey
/// - `albedo`: surface colour without light
/// - `objects`, `materials`: a colour of its own for each
/// - `motion`: hue = direction (red right, green down, cyan left, violet up), brightness = distance since the last frame
pub fn pass(f: &Frame, name: &str) -> Result<RgbaImage> {
    let fine = f.aux_scale.max(1) as usize;
    let have = |len: usize, scale: usize| {
        let want = f.width as usize * f.height as usize * scale * scale;
        if len == want { Ok(()) } else { Err(Error::invalid(format!("this picture was rendered without the \"{name}\" pass ({len} values instead of {want}); render it again with that pass"))) }
    };
    Ok(match name {
        "depth" => {
            have(f.depth.len(), fine)?;
            let [near, far] = depth_range(f).unwrap_or([1.0, 1.0]);
            // even steps of 1 / distance: a scene with a far background still shows its near parts
            let (a, b) = (1.0 / near.max(1e-4), 1.0 / far.max(1e-4));
            picture(f, fine, |i| {
                let z = f.depth[i];
                if !z.is_finite() {
                    return Vec3::ZERO;
                }
                let t = if a > b { ((1.0 / z.max(1e-4) - b) / (a - b)).clamp(0.0, 1.0) } else { 0.5 };
                Vec3::splat(0.12 + 0.88 * t.powf(0.8))
            })
        }
        "normal" => {
            have(f.normal.len(), fine)?;
            picture(f, fine, |i| {
                let n = Vec3::from(f.normal[i]);
                if n == Vec3::ZERO { n } else { n * 0.5 + 0.5 }
            })
        }
        "albedo" => {
            have(f.albedo.len(), 1)?;
            picture(f, 1, |i| Vec3::from(f.albedo[i].map(color::linear_to_srgb)))
        }
        "objects" => {
            have(f.instance_id.len(), fine)?;
            picture(f, fine, |i| number_color(f.instance_id[i]))
        }
        "materials" => {
            have(f.material_id.len(), fine)?;
            let known = f.instance_id.len() == f.material_id.len();
            picture(f, fine, |i| if known && f.instance_id[i] == 0 { Vec3::ZERO } else { number_color((f.material_id[i] >> 16) + 1) })
        }
        "motion" => {
            have(f.motion.len(), 1)?;
            let length = |m: &[f32; 2]| m[0].hypot(m[1]);
            let most = upper(f.motion.iter().map(length).collect(), 0.995).unwrap_or(0.0).max(1.0);
            picture(f, 1, |i| {
                let m = f.motion[i];
                let hue = (m[1].atan2(m[0]) / std::f32::consts::TAU).rem_euclid(1.0);
                color::hsv_to_rgb([hue, 1.0, (length(&m) / most).min(1.0).sqrt()]).into()
            })
        }
        _ => return Err(Error::not_found("pass", name, PASSES)),
    })
}

/// Distance in metres of the nearest and the farthest surface in the picture (without the outermost
/// hundredth on both sides). `None` when the picture is empty.
pub fn depth_range(f: &Frame) -> Option<[f32; 2]> {
    let near = upper(f.depth.iter().map(|z| -z).collect(), 0.99)?;
    Some([-near, upper(f.depth.clone(), 0.99)?])
}

/// The value that a `part` of all finite ones do not exceed.
fn upper(mut v: Vec<f32>, part: f32) -> Option<f32> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    let k = ((v.len() - 1) as f32 * part) as usize;
    Some(*v.select_nth_unstable_by(k, f32::total_cmp).1)
}

/// Neighbouring numbers get very different colours; 0 is black.
fn number_color(i: u32) -> Vec3 {
    if i == 0 {
        return Vec3::ZERO;
    }
    let k = i - 1;
    let hue = (k as f64 * 0.618_033_988_75).fract() as f32;
    // hues come back after 8, so change strength and brightness then
    let [s, v] = [[0.65, 0.95], [0.9, 0.65], [0.45, 1.0], [0.75, 0.45], [0.45, 0.7]][(k / 8 % 5) as usize];
    color::hsv_to_rgb([hue, s, v]).into()
}

/// Mean colour of the `scale` x `scale` samples of every pixel.
fn picture(f: &Frame, scale: usize, color: impl Fn(usize) -> Vec3 + Sync) -> RgbaImage {
    let w = f.width as usize;
    let mut out = vec![0u8; w * f.height as usize * 4];
    let k = 255.0 / (scale * scale) as f32;
    out.par_chunks_mut((w * 4).max(1)).enumerate().for_each(|(y, row)| {
        for (x, o) in row.chunks_exact_mut(4).enumerate() {
            let sum: Vec3 = (0..scale * scale).map(|i| color((y * scale + i / scale) * w * scale + x * scale + i % scale)).sum();
            let c = sum * k + 0.5;
            o.copy_from_slice(&[c.x as u8, c.y as u8, c.z as u8, 255]);
        }
    });
    RgbaImage::from_raw(f.width, f.height, out).unwrap()
}

#[cfg(test)]
mod tests {
    use super::{super::testing::*, *};

    #[test]
    fn every_pass_shows_its_buffer() {
        let mut f = shoot(&cast(0.0), &cast_camera(), 320, 180, 2, None);
        f.motion = (0..320 * 180).map(|i| [(i % 320) as f32 - 160.0, 0.0]).collect();
        let [near, far] = depth_range(&f).unwrap();
        assert!(near > 2.0 && near < 5.0 && far > 8.0, "{near} {far}");
        let all: Vec<RgbaImage> = PASSES.iter().map(|n| pass(&f, n).unwrap()).collect();
        save("passes.png", &sheet(&all, 3));
        let at = |p: usize, x: u32, y: u32| all[p].get_pixel(x, y).0;
        // sky: nothing; the girl's belly is nearer than the ground behind her
        assert_eq!([0, 1, 2, 3, 4].map(|p| at(p, 40, 10)), [[0, 0, 0, 255]; 5]);
        assert!(at(0, 145, 60)[0] > at(0, 40, 80)[0] && at(0, 40, 80)[0] > 25);
        // the ground looks up
        assert_eq!(at(1, 40, 80), [128, 128, 255, 255]);
        assert_ne!(at(3, 145, 60), at(3, 40, 80));
        // left moves left (cyan), right moves right (red)
        assert!(at(5, 5, 50)[2] > 200 && at(5, 5, 50)[0] < 5 && at(5, 315, 50)[0] > 200 && at(5, 315, 50)[2] < 5);
    }
    #[test]
    fn numbers_get_distinct_colors() {
        let colors: Vec<Vec3> = (1..=34).map(number_color).collect();
        for (i, a) in colors.iter().enumerate() {
            for (j, b) in colors[..i].iter().enumerate() {
                let d = (*a - *b).abs().max_element();
                assert!(d > if i - j < 8 { 0.08 } else { 0.03 }, "{i} and {j}: {a} {b}");
            }
        }
    }
    #[test]
    fn mistakes_are_explained() {
        let f = shoot(&cast(0.0), &cast_camera(), 32, 18, 1, None);
        let e = pass(&f, "normals").unwrap_err().to_string();
        assert!(e.contains("did you mean \"normal\"") && e.contains("motion"), "{e}");
        let e = pass(&Frame { motion: vec![], ..f }, "motion").unwrap_err().to_string();
        assert!(e.contains("without the \"motion\" pass"), "{e}");
        for n in PASSES {
            assert_eq!(pass(&Frame::default(), n).unwrap().dimensions(), (0, 0));
        }
        let bad = Frame { width: 2, height: 1, depth: vec![f32::NAN, f32::NEG_INFINITY], normal: vec![[f32::NAN; 3]; 2], albedo: vec![[f32::NAN; 3]; 2], motion: vec![[f32::NAN; 2]; 2], instance_id: vec![u32::MAX; 2], material_id: vec![u32::MAX - 1; 2], ..Default::default() };
        PASSES.iter().for_each(|n| { pass(&bad, n).unwrap(); });
    }
    /// Pieces of a mesh are told apart for the ink lines, not here.
    #[test]
    fn one_colour_for_each_material() {
        let f = Frame { width: 3, height: 1, instance_id: vec![1; 3], material_id: vec![5 << 16 | 1, 5 << 16 | 2, 6 << 16 | 1], ..Default::default() };
        let p = pass(&f, "materials").unwrap();
        assert_eq!(p.get_pixel(0, 0), p.get_pixel(1, 0));
        assert_ne!(p.get_pixel(0, 0), p.get_pixel(2, 0));
    }
}
