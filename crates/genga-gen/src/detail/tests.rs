use super::*;
use crate::paint::from_lab;
use genga_core::{Mesh, Primitive};

/// A ball on a rod: `turn` lays its UV map differently, 1 = mirrored, 2 = a quarter turn.
fn thing(turn: usize) -> RenderMesh {
    let (mut pos, mut ends, mut corners) = (vec![], vec![0u32], vec![]);
    for (m, z) in [(Primitive::IcoSphere { subdivisions: 5, radius: 0.5 }.build(), 0.0), (Primitive::Cylinder { vertices: 32, radius: 0.12, depth: 1.4, caps: true }.build(), -1.0)] {
        let first = pos.len() as u32;
        pos.extend(m.positions.iter().map(|p| *p + Vec3::Z * z));
        m.faces().for_each(|f| { corners.extend(f.iter().map(|v| v + first)); ends.push(corners.len() as u32) });
    }
    let mut m = Mesh { positions: pos.into(), face_offsets: ends.into(), corner_verts: corners.into(), ..Default::default() };
    m.rebuild_edges();
    let t = genga_geo::topo::Topo::new(&m);
    let mut uv = vec![Vec2::ZERO; m.corner_count()];
    genga_geo::uv::project_smart(&t, &mut uv, None, 1.1, Vec3::ONE);
    genga_geo::uv::pack(&t, &mut uv, None, &Default::default());
    drop(t);
    uv.iter_mut().for_each(|p| *p = match turn { 1 => vec2(1.0 - p.x, p.y), 2 => vec2(p.y, 1.0 - p.x), _ => *p });
    genga_geo::uv::set_uv(&mut m, None, uv);
    m.set_smooth(true);
    RenderMesh::from_mesh(&m)
}
fn plain(c: [u8; 3], n: u32) -> RgbaImage {
    RgbaImage::from_pixel(n, n, image::Rgba([c[0], c[1], c[2], 255]))
}
fn maps(c: [u8; 3], n: u32) -> Maps {
    Maps { color: plain(c, n), roughness: plain([255; 3], n), metallic: plain([0; 3], n), normal: plain([128, 128, 255], n) }
}
/// Thin dark grooves around the axis, every 8 cm; 1 = in the middle of one.
fn groove(p: Vec3) -> f32 {
    let z = (p.z / 0.08).rem_euclid(1.0) - 0.5;
    (-(z / 0.07) * (z / 0.07)).exp()
}
/// How a close-up looks before and after: the drawing adds the grooves and is lighter and redder all over.
fn drawn(m: &RenderMesh, maps: &Maps, c: &Close) -> (RgbaImage, RgbaImage) {
    let v = c.view(m, &maps.color, SIDE as usize);
    let [r, u, d] = c.axes();
    let mut both = [plain([178; 3], SIDE), plain([178; 3], SIDE)];
    for (i, s) in v.seen.iter().enumerate().filter(|(_, s)| s.w > 0.0) {
        let (x, y) = (i as u32 % SIDE, i as u32 / SIDE);
        let q = vec2(x as f32 + 0.5, y as f32 + 0.5) / SIDE as f32 - 0.5;
        let p = r * (c.center.x + q.x * c.size) + u * (c.center.y - q.y * c.size) - d * v.depth[i] * c.size;
        let l = s.truncate();
        for (k, l) in [l, l + vec3(7.0 - 22.0 * groove(p), 6.0, 2.0)].into_iter().enumerate() {
            let c = from_lab(l);
            both[k].put_pixel(x, y, image::Rgba([c[0], c[1], c[2], 255]));
        }
    }
    let [a, b] = both;
    (a, b)
}
/// The same picture, larger by `s` and moved by `by` pixels.
fn moved(i: &RgbaImage, s: f32, by: Vec2) -> RgbaImage {
    let n = SIDE as usize;
    let lab: Vec<Vec3> = i.pixels().map(|p| to_lab(p.0)).collect();
    let mid = n as f32 * 0.5;
    RgbaImage::from_fn(SIDE, SIDE, |x, y| { let c = from_lab(register::cubic(&lab, n, (vec2(x as f32, y as f32) - mid - by) / (1.0 + s) + mid)); image::Rgba([c[0], c[1], c[2], 255]) })
}
fn made(m: &RenderMesh, maps: &Maps, free: &[f32], size: u32, skin: Skin) -> Brought {
    made_with(m, maps, free, size, skin, |_, i| i)
}
fn made_with(m: &RenderMesh, maps: &Maps, free: &[f32], size: u32, skin: Skin, change: fn(usize, RgbaImage) -> RgbaImage) -> Brought {
    let plan = plan(m, &[], 0.9, 12);
    let groups = Groups::of(&plan.closes.iter().flat_map(|c| seen(m, &maps.color, c)).map(|c| c.0).collect::<Vec<_>>());
    let fine: Vec<Fine> = plan.closes.iter().enumerate().map(|(i, c)| { let (a, b) = drawn(m, maps, c); fine(m, &maps.color, &groups, c, &a, &change(i, b), &|_, _| false) }).collect();
    let skins = [vec![skin; groups.len()]];
    let (face, part) = (vec![0.0; m.positions.len()], vec![0; m.indices.len()]);
    bring(&Model { mesh: m, maps, free, face: &face, part: &part, skins: &skins }, &groups, &fine, size, 0.7)
}

#[test]
fn close_ups_show_nearly_everything() {
    let m = thing(0);
    let p = plan(&m, &[], 0.9, 14);
    assert!(p.closes.len() <= 14 && p.shown > 0.88 * p.could && p.could > 0.9, "{} of {} with {}", p.shown, p.could, p.closes.len());
    // a wish comes first; a small limit makes the pictures a little larger, no more: half a figure in one
    // picture is drawn badly, so the rest is left out and `shown` says how much there is
    let first = Close::on(vec3(0.0, -0.5, 0.0), 0.0, 0.0, 0.3);
    let few = plan(&m, &[first], 0.4, 6);
    assert!(few.closes[0] == first && few.closes.len() <= 6 && (0.45..0.55).contains(&few.closes[1].size) && few.shown > 0.3 && few.shown < few.could, "{} {:?}", few.shown, few.closes);
}

/// Grooves come back where they were painted, as dark lines and as relief that points the right way, however the UV
/// islands lie. The lighter and redder tone of the drawing does not.
#[test]
fn grooves_come_back_in_their_place() {
    let m = thing(0);
    for turn in 0..3 {
        let m = if turn == 0 { m.clone() } else { thing(turn) };
        let maps = maps([110, 96, 80], 512);
        let b = made(&m, &maps, &vec![1.0; m.positions.len()], 1024, Skin { finish: Some((0.5, 0.0)), grain: 1.0, relief: 1.0, living: false });
        assert!(b.shown > 0.85, "{}", b.shown);
        assert!(b.moved.iter().all(|m| *m < 1.0), "{:?}", b.moved);
        let layout = Layout::new(&m, 1024);
        let (mut dark, mut light, mut above, mut below, mut mean) = (vec![], vec![], vec![], vec![], vec![]);
        for i in 0..1024 * 1024 {
            let Some(t) = layout.texel(i, Vec2::ZERO) else { continue };
            let (x, y) = (i as u32 % 1024, 1023 - i as u32 / 1024);
            let l = to_lab(b.maps.color.get_pixel(x, y).0);
            mean.push(l);
            // not on caps, where the grooves are wide rings
            if t.normal.z.abs() > 0.6 { continue }
            let g = groove(t.position);
            if g > 0.9 { dark.push(l.x) } else if g < 0.05 { light.push(l.x) }
            let e = b.maps.normal.get_pixel(x, y).0;
            let e = vec3(e[0] as f32, e[1] as f32, e[2] as f32) / 127.5 - 1.0;
            let w = (t.tangent * e.x + t.bitangent * e.y + t.normal * e.z).normalize();
            let z = (t.position.z / 0.08).rem_euclid(1.0) - 0.5;
            if (0.03..0.1).contains(&z) { above.push(w.z - t.normal.z) } else if (-0.1..-0.03).contains(&z) { below.push(w.z - t.normal.z) }
        }
        let avg = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        assert!(avg(&light) - avg(&dark) > 9.5, "turn {turn}: {} {}", avg(&light), avg(&dark));
        // the wall above a groove looks down into it, the one below looks up
        assert!(avg(&above) < -0.08 && avg(&below) > 0.08, "turn {turn}: {} {}", avg(&above), avg(&below));
        let right = above.iter().filter(|v| **v < 0.0).count() + below.iter().filter(|v| **v > 0.0).count();
        assert!(right as f32 > 0.9 * (above.len() + below.len()) as f32, "turn {turn}: {right} of {}", above.len() + below.len());
        let mean = mean.iter().sum::<Vec3>() / mean.len() as f32;
        assert!(mean.distance(to_lab([110, 96, 80, 255])) < 1.5, "{mean}");
        // a model that knows no roughness gets the one of its material
        let rough = b.maps.roughness.as_raw().iter().step_by(4).map(|v| *v as f32 / 255.0).sum::<f32>() / (1024.0 * 1024.0);
        assert!((rough - 0.5).abs() < 0.08, "{rough}");
    }
}

/// What is not free stays as it is to the last bit, and the same call gives the same pictures.
#[test]
fn eyes_stay() {
    let m = thing(0);
    let mut maps = maps([110, 96, 80], 1024);
    maps.color.enumerate_pixels_mut().for_each(|(x, y, p)| p.0[0] = 90 + ((x * 7 + y * 3) % 40) as u8);
    let free: Vec<f32> = m.positions.iter().map(|p| if p.z > 0.2 { 0.0 } else { 1.0 }).collect();
    let skin = Skin { finish: Some((0.4, 0.6)), grain: 1.0, relief: 1.0, living: false };
    let (a, b) = (made(&m, &maps, &free, 1024, skin), made(&m, &maps, &free, 1024, skin));
    assert!(a.maps.color == b.maps.color && a.maps.normal == b.maps.normal && a.maps.roughness == b.maps.roughness);
    let layout = Layout::new(&m, 1024);
    let (mut same, mut other) = (0, 0);
    for i in 0..1024 * 1024 {
        let Some(t) = layout.texel(i, Vec2::ZERO) else { continue };
        let (x, y) = (i as u32 % 1024, 1023 - i as u32 / 1024);
        let equal = [(&a.maps.color, &maps.color), (&a.maps.roughness, &maps.roughness), (&a.maps.metallic, &maps.metallic), (&a.maps.normal, &maps.normal)].iter().all(|(a, b)| a.get_pixel(x, y) == b.get_pixel(x, y));
        if t.position.z > 0.25 { assert!(equal, "at {}", t.position); same += 1 } else if t.position.z < 0.1 && !equal { other += 1 }
    }
    assert!(same > 10_000 && other > 100_000, "{same} {other}");
}

/// A drawing that is zoomed and shifted is found again, and one of something else is left out.
#[test]
fn drawings_that_moved_come_back() {
    let m = thing(0);
    let maps = maps([110, 96, 80], 512);
    let c = Close::on(vec3(0.0, 0.0, -0.3), 0.4, 0.0, 1.4);
    let (a, b) = drawn(&m, &maps, &c);
    let lab = |i: &RgbaImage| -> Vec<Vec3> { i.pixels().map(|p| to_lab(p.0)).collect() };
    let n = SIDE as usize;
    let same = register::register(&lab(&a), &lab(&b), n);
    assert!((0..81).map(|i| vec2((i % 9) as f32, (i / 9) as f32) / 8.0).all(|p| same.at(p).0.distance(p) * (n as f32) < 3.0));
    let (s, by) = (-0.07, vec2(23.0, -31.0));
    let w = register::register(&lab(&a), &lab(&moved(&b, s, by)), n);
    assert!(w.fit > 0.9 && !w.still, "{}", w.fit);
    // on the outline of the ball, and on the rod
    for p in [vec2(0.36, 0.3), vec2(0.62, 0.25), vec2(0.5, 0.7), vec2(0.45, 0.85)] {
        let want = (p - 0.5) * (1.0 + s) + 0.5 + by / n as f32;
        let (got, sure) = w.at(p);
        assert!(got.distance(want) * (n as f32) < 3.0 && sure > 0.8, "{p}: {got}, not {want}, {sure}");
    }
    let (_, soft) = drawn(&m, &maps, &c);
    let soft = image::imageops::blur(&soft, 9.0);
    assert!(kept(&a, &soft) > 0.6 && kept(&a, &moved(&soft, -0.2, vec2(0.0, 40.0))) < 0.1, "{} {}", kept(&a, &soft), kept(&a, &moved(&soft, -0.2, vec2(0.0, 40.0))));
    let mut other = plain([178; 3], SIDE);
    for (x, y, p) in other.enumerate_pixels_mut() { if (x / 90 + y / 70) % 2 == 0 { p.0 = [60, 90, 30, 255] } }
    assert!(register::register(&lab(&a), &lab(&other), n).fit < 0.3 && kept(&a, &other) < 0.1);
    // and on the model, with every third drawing moved: the grooves stay nearly as deep as if none had moved
    let layout = Layout::new(&m, 1024);
    let depth = |change: fn(usize, RgbaImage) -> RgbaImage| {
        let b = made_with(&m, &maps, &vec![1.0; m.positions.len()], 1024, Skin { finish: None, grain: 1.0, relief: 1.0, living: false }, change);
        let (mut dark, mut light) = (vec![], vec![]);
        for i in 0..1024 * 1024 {
            let Some(t) = layout.texel(i, Vec2::ZERO).filter(|t| t.normal.z.abs() < 0.6) else { continue };
            let l = to_lab(b.maps.color.get_pixel(i as u32 % 1024, 1023 - i as u32 / 1024).0).x;
            let g = groove(t.position);
            if g > 0.9 { dark.push(l) } else if g < 0.05 { light.push(l) }
        }
        let avg = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
        avg(&light) - avg(&dark)
    };
    let (still, shifted) = (depth(|_, p| p), depth(|i, p| if i % 3 == 0 { moved(&p, 0.05, vec2(-14.0, 17.0)) } else { p }));
    // drawings that are not put back into place would lose their third of the grooves: 0.67
    assert!(still > 9.5 && shifted > still * 0.85, "{still} {shifted}");
}

/// Iron that was drawn as red leather gives nothing, iron that was drawn as iron does; pale skin is still skin.
#[test]
fn another_material_is_left_out() {
    let m = thing(0);
    let c = Close::on(vec3(0.0, 0.0, -0.3), 0.4, 0.0, 1.4);
    let sure = |own: [u8; 3], new: [u8; 3], metal: bool| -> f32 {
        let (old, other) = (maps(own, 256), maps(new, 256));
        let groups = Groups::of(&seen(&m, &old.color, &c).iter().map(|c| c.0).collect::<Vec<_>>());
        let f = fine(&m, &old.color, &groups, &c, &drawn(&m, &old, &c).0, &drawn(&m, &other, &c).0, &|_, _| metal);
        f.sure.iter().copied().fold(0.0, f32::max)
    };
    let (iron, leather, green, dull) = ([120, 118, 122], [130, 60, 45], [90, 140, 40], [80, 105, 75]);
    let all = [sure(iron, leather, true), sure(iron, [140, 142, 150], true), sure(green, dull, false), sure(green, leather, false)];
    assert!(all[0] < 0.1 && all[1] > 0.9 && all[2] > 0.8 && all[3] < 0.1, "{all:?}");
}
