//! The picture of a rig: the model from four sides with its bones on top.

use super::*;
use genga_vision::{views::*, *};

/// Left side orange, right side blue, the middle white.
fn tint(n: &str) -> [u8; 3] {
    if n.starts_with("Left") || n.ends_with(".L") || n.ends_with("_L") { [255, 140, 50] } else if n.starts_with("Right") || n.ends_with(".R") || n.ends_with("_R") { [80, 170, 255] } else { [255, 255, 255] }
}
/// The model darkened, from the front, half left, the left and behind.
fn stage(b: &Body, front: Vec3) -> Vec<(Eye, image::RgbImage)> {
    [0.0f32, 0.75, std::f32::consts::FRAC_PI_2, std::f32::consts::PI].iter().map(|t| {
        let from = Quat::from_rotation_z(*t) * front;
        let size = b.bounds.size();
        let wide = size.with_z(0.0).length() > size.z;
        let eye = Eye::around(b.bounds.center(), from.with_z(0.12), b.bounds.radius() * if wide { 0.95 } else { 0.9 }, if wide { glam::uvec2(640, 560) } else { glam::uvec2(520, 680) }, 0.3);
        let mut img = draw(b, &eye, [52, 54, 60]).picture;
        img.pixels_mut().for_each(|p| p.0 = p.0.map(|c| (c as f32 * 0.8) as u8));
        (eye, img)
    }).collect()
}
pub(super) fn bones(b: &Body, a: &Armature, place: &Affine3A, front: Vec3) -> image::RgbImage {
    let views: Vec<image::RgbImage> = stage(b, front).into_iter().map(|(eye, mut img)| {
        for (n, bone) in a.bones.iter().filter(|b| b.1.parent.is_some() || a.bones.len() == 1) {
            let (p, q) = (eye.see(place.transform_point3(bone.head)).truncate(), eye.see(place.transform_point3(bone.tail)).truncate());
            let big = !["Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|f| n.contains(f));
            line(&mut img, p, q, tint(n), if big { 1.4 } else { 0.7 });
            dot(&mut img, p, if big { 3.2 } else { 1.4 }, tint(n));
        }
        img
    }).collect();
    sheet(&views, 4)
}
/// The model with its moving parts marked, at rest and moved.
pub(super) fn parts(rest: &Body, moved: &Body, lines: &[(Vec3, Vec3)]) -> image::RgbImage {
    // an open lid stands higher than the closed chest
    let mut all = rest.bounds;
    moved.parts.iter().flat_map(|p| &p.at).for_each(|p| all.add(*p));
    let size = all.radius();
    let mut views = vec![];
    for (b, t, marks) in [(rest, 0.6f32, true), (moved, 0.6, false), (rest, -1.35, true), (moved, -0.5, false)] {
        let eye = Eye::around(all.center(), (Quat::from_rotation_z(t) * Vec3::NEG_Y).with_z(0.3), size * 1.05, glam::uvec2(560, 500), 0.3);
        let mut img = draw(b, &eye, [52, 54, 60]).picture;
        for (at, axis) in lines.iter().filter(|_| marks) {
            let (p, q) = (eye.see(*at - *axis * size * 0.14).truncate(), eye.see(*at + *axis * size * 0.14).truncate());
            line(&mut img, p, q, [255, 80, 200], 1.6);
            dot(&mut img, eye.see(*at).truncate(), 3.6, [255, 255, 255]);
        }
        views.push(img);
    }
    sheet(&views, 4)
}
