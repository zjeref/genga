use super::*;
use image::{Rgba, RgbaImage};
use genga_core::*;

/// A ball with a painted face: UVs are the front view.
pub(super) fn head() -> (Mesh, RgbaImage) {
    let (cols, rows) = (40usize, 24usize);
    let mut p = vec![];
    let mut faces: Vec<[u32; 4]> = vec![];
    for j in 0..=rows {
        for i in 0..cols {
            let (a, b) = (i as f32 / cols as f32 * std::f32::consts::TAU, (0.02 + 0.96 * j as f32 / rows as f32) * std::f32::consts::PI);
            p.push(vec3(0.08 * b.sin() * a.cos(), 0.10 * b.sin() * a.sin(), 0.12 - 0.12 * b.cos()));
        }
    }
    for j in 0..rows {
        for i in 0..cols {
            let (a, b) = ((j * cols + i) as u32, (j * cols + (i + 1) % cols) as u32);
            faces.push([a, b, b + cols as u32, a + cols as u32]);
        }
    }
    let mut m = Mesh::from_polygons(p, &faces, &[]).unwrap();
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: m.corner_verts.iter().map(|v| { let p = m.positions[*v as usize]; vec2(p.x / 0.2 + 0.5, p.z / 0.25) }).collect() }];
    m.materials = vec![Some("Skin".into())];
    let mut pic = RgbaImage::from_pixel(500, 500, Rgba([236, 196, 176, 255]));
    for (x, y, c) in pic.enumerate_pixels_mut() {
        let q = vec2((x as f32 / 500.0 - 0.5) * 0.2, (1.0 - y as f32 / 500.0) * 0.25);
        for s in [-1.0, 1.0] {
            let d = (q - vec2(s * 0.030, 0.135)) / vec2(0.013, 0.0075);
            if d.length() < 1.0 {
                *c = Rgba([238, 236, 236, 255]);
            }
            if q.distance(vec2(s * 0.030, 0.135)) < 0.0065 {
                *c = Rgba([60, 40, 30, 255]);
            }
        }
        if q.x.abs() < 0.020 && (q.y - 0.085).abs() < 0.0012 {
            *c = Rgba([120, 50, 50, 255]);
        }
    }
    (m, pic)
}

#[test]
fn a_painted_face_gets_eyes_and_a_mouth() {
    let (m, pic) = head();
    let o = face(&m, Affine3A::IDENTITY, &pic, 0.0, None, None).unwrap();
    o.mesh.validate().unwrap();
    let [l, r] = o.found.eyes;
    assert!((l.center().x - 0.030).abs() < 0.002 && (r.center().x + 0.030).abs() < 0.002, "{l:?} {r:?}");
    assert!((l.iris - vec2(0.030, 0.135)).length() < 0.002 && (l.radius - 0.0065).abs() < 0.0015, "{l:?}");
    assert!((o.found.mouth[0].x + 0.020).abs() < 0.004 && (o.found.mouth[0].y - 0.085).abs() < 0.002, "{:?}", o.found.mouth);
    let key = |n: &str| &o.mesh.shape_keys.iter().find(|k| k.name == n).unwrap().positions;
    // the hole is closed by the lids: seen from the front, no ball is left
    let ball: Vec<bool> = (0..o.mesh.vert_count()).map(|v| !o.mesh.deform.of(v).is_empty()).collect();
    let shut = |k: &str| {
        let p = key(k);
        let (tri, of) = o.mesh.triangulate();
        let mut front = (f32::INFINITY, false);
        for (t, _) in tri.iter().zip(of) {
            let v = t.map(|c| o.mesh.corner_verts[c as usize] as usize);
            let q = v.map(|v| vec2(p[v].x, p[v].z));
            let at = vec2(0.030, 0.136);
            let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
            let w = [(q[1] - at).perp_dot(q[2] - at), (q[2] - at).perp_dot(q[0] - at), (q[0] - at).perp_dot(q[1] - at)].map(|w| w / area);
            if w.iter().all(|w| *w >= 0.0) {
                let y = (0..3).map(|i| w[i] * p[v[i]].y).sum::<f32>();
                if y < front.0 { front = (y, !ball[v[0]]) }
            }
        }
        front.1
    };
    assert!(shut("blink") && shut("blinkLeft") && !shut("blinkRight") && !shut("happy"));
    // the chin goes down, the forehead stays
    let moved = |k: &str, from: f32, to: f32| key(k).iter().zip(o.mesh.positions.iter()).filter(|(_, p)| p.z > from && p.z < to && p.y < -0.05).map(|(q, p)| q.distance(*p)).fold(0.0, f32::max);
    assert!(moved("aa", 0.05, 0.08) > 0.008 && moved("aa", 0.17, 0.24) < 1e-5);
}

#[test]
fn a_ball_without_a_face_says_what_to_do() {
    let (m, _) = head();
    let e = face(&m, Affine3A::IDENTITY, &RgbaImage::from_pixel(8, 8, Rgba([236, 196, 176, 255])), 0.0, None, None).err().unwrap();
    assert!(e.to_string().contains("eyes"), "{e}");
}

/// A figure turned from an outline (radius, height), seen from the front: UVs are the front view of 1 x 2 metres.
fn turned(line: &[(f32, f32)], scale: f32, paint: impl Fn(Vec2) -> [u8; 3]) -> (Mesh, RgbaImage) {
    let cols = 40usize;
    let mut p = vec![];
    for (r, z) in line {
        for i in 0..cols {
            let a = i as f32 / cols as f32 * std::f32::consts::TAU;
            p.push(vec3(r * a.cos(), r * a.sin(), *z));
        }
    }
    let mut faces: Vec<Vec<u32>> = vec![(0..cols as u32).rev().collect()];
    for j in 0..line.len() - 1 {
        for i in 0..cols {
            let (a, b) = ((j * cols + i) as u32, (j * cols + (i + 1) % cols) as u32);
            faces.push(vec![a, b, b + cols as u32, a + cols as u32]);
        }
    }
    faces.push((0..cols as u32).map(|i| i + ((line.len() - 1) * cols) as u32).collect());
    let mut m = Mesh::from_polygons(p, &faces, &[]).unwrap();
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: m.corner_verts.iter().map(|v| { let p = m.positions[*v as usize]; vec2(p.x + 0.5, p.z * 0.5) }).collect() }];
    m.positions.make_mut().iter_mut().for_each(|p| *p *= scale);
    m.materials = vec![Some("Skin".into())];
    (m, RgbaImage::from_fn(1000, 2000, |x, y| { let [r, g, b] = paint(vec2(x as f32 / 1000.0 - 0.5, 2.0 - y as f32 / 1000.0)); Rgba([r, g, b, 255]) }))
}

/// A figure with a face, and spots like eyes, larger than those, in other places: (x, z) from the middle.
fn spotted(eyes: bool, more: &[(f32, f32)]) -> (Mesh, RgbaImage) {
    let paint = |q: Vec2| {
        let mut all: Vec<(f32, f32, f32)> = more.iter().map(|p| (p.0, p.1, 1.4)).collect();
        if eyes { all.push((0.035, 1.50, 1.0)) }
        for (x, z, k) in all {
            let d = vec2(q.x.abs() - x, q.y - z) / k;
            if d.length() < 0.007 { return [60, 40, 30] }
            if (d / vec2(0.015, 0.008)).length() < 1.0 { return [238, 236, 236] }
        }
        // the shirt has nearly the colour of skin
        if q.x.abs() < 0.022 && (q.y - 1.44).abs() < 0.0015 { [120, 50, 50] } else if q.y > 1.56 { [70, 45, 30] } else if q.y > 1.30 { [236, 196, 176] } else { [230, 188, 166] }
    };
    // the neck lies behind the chin, as in every head
    let trunk = [(0.12, 1.1), (0.15, 1.15), (0.15, 1.2), (0.12, 1.27), (0.075, 1.295), (0.03, 1.31), (0.03, 1.36)];
    let ball = (1..30).map(|i| { let a = (0.12 + 0.86 * i as f32 / 30.0) * std::f32::consts::PI; (0.10 * a.sin(), 1.51 - 0.13 * a.cos()) });
    turned(&trunk.into_iter().chain(ball).collect::<Vec<_>>(), 1.0, paint)
}
fn eyes_of((m, pic): &(Mesh, RgbaImage)) -> Result<Features> {
    find(&View::new(&Soup::new(m, Affine3A::IDENTITY), pic, 1.1, 420))
}

#[test]
fn eyes_are_looked_for_in_the_middle_of_the_head() {
    // beside the neck; in the hair; as far apart as the head is wide
    for more in [(0.060, 1.285), (0.050, 1.595), (0.080, 1.50)] {
        let f = eyes_of(&spotted(true, &[more])).unwrap();
        assert!(f.eyes.iter().all(|e| (e.center().x.abs() - 0.035).abs() < 0.004 && (e.center().y - 1.50).abs() < 0.004), "{more:?}: {:?}", f.eyes);
    }
}

#[test]
fn a_shadow_above_one_eye_does_not_make_it_taller() {
    let (m, mut pic) = spotted(true, &[]);
    for (x, y, p) in pic.enumerate_pixels_mut() {
        let q = vec2(x as f32 / 1000.0 - 0.5, 2.0 - y as f32 / 1000.0);
        if q.distance(vec2(0.035, 1.510)) < 0.0075 && q.y > 1.504 { *p = Rgba([60, 40, 30, 255]) }
    }
    let f = eyes_of(&(m, pic)).unwrap();
    let tall = f.eyes.map(|e| e.up + e.low);
    assert!((tall[0] / tall[1] - 1.0).abs() < 0.12 && (f.eyes[0].center().y - f.eyes[1].center().y).abs() < 0.003, "{f:?}");
}

#[test]
fn a_large_head_is_looked_for_further_down() {
    let (m, pic) = spotted(true, &[]);
    let s = Soup::new(&m, Affine3A::IDENTITY);
    // the first height cuts through the face
    assert!(find_from(&s, &pic, &[1.47]).is_err());
    let (from, f) = find_from(&s, &pic, &[1.47, 1.1]).unwrap();
    assert!(from == 1.1 && f.eyes.iter().all(|e| (e.center().y - 1.50).abs() < 0.004), "{from} {f:?}");
}

#[test]
fn a_creature_with_green_skin_has_eyes_too() {
    let (m, mut pic) = spotted(true, &[]);
    pic.pixels_mut().filter(|p| p[0] > 200 && p[2] < 200).for_each(|p| *p = Rgba([110, 160, 60, 255]));
    let f = eyes_of(&(m, pic)).unwrap();
    assert!(f.skin.y < 0.0 && f.eyes.iter().all(|e| (e.center().x.abs() - 0.035).abs() < 0.004 && (e.center().y - 1.50).abs() < 0.004), "{f:?}");
}

/// A grey beard down to a coat that stands further forward, a moustache, and hair over one cheek.
#[test]
fn a_beard_does_not_hide_the_eyes() {
    let (mut m, mut pic) = spotted(true, &[]);
    for (x, y, p) in pic.enumerate_pixels_mut() {
        let q = vec2(x as f32 / 1000.0 - 0.5, 2.0 - y as f32 / 1000.0);
        let moustache = q.x.abs() < 0.03 && (1.446..1.462).contains(&q.y);
        if q.y < 1.432 || moustache || q.x > 0.055 && q.y < 1.56 { *p = Rgba([186, 184, 182, 255]) }
    }
    m.positions.make_mut().iter_mut().filter(|p| p.z < 1.40).for_each(|p| p.y -= 0.08);
    let f = eyes_of(&(m, pic)).unwrap();
    assert!(f.eyes.iter().all(|e| (e.center().x.abs() - 0.035).abs() < 0.004 && (e.center().y - 1.50).abs() < 0.004), "{:?}", f.eyes);
}

#[test]
fn without_a_sure_pair_of_eyes_there_is_no_face() {
    for more in [&[(0.060, 1.285)][..], &[(0.050, 1.595)], &[(0.080, 1.50)], &[]] {
        let o = spotted(false, more);
        assert!(eyes_of(&o).is_err_and(|e| e.to_string().contains("no eyes were found")), "{more:?}");
        assert!(face(&o.0, Affine3A::IDENTITY, &o.1, 1.1, None, None).is_err());
    }
    // a chest that comes further forward than the chin, as from behind the neck goes on into the back
    let (mut m, pic) = spotted(true, &[]);
    m.positions.make_mut().iter_mut().filter(|p| p.z < 1.40).for_each(|p| p.y -= 0.08);
    assert!(eyes_of(&(m, pic)).is_err());
    // two pairs that both could be it
    let e = eyes_of(&spotted(false, &[(0.035, 1.53), (0.035, 1.46)])).unwrap_err().to_string();
    assert!(e.contains("not sure"), "{e}");
}

#[test]
fn a_finer_head_takes_the_place_of_the_old_one() {
    let paint = |q: Vec2| {
        for s in [-1.0, 1.0] {
            if q.distance(vec2(s * 0.035, 1.50)) < 0.007 { return [60, 40, 30] }
            if ((q - vec2(s * 0.035, 1.50)) / vec2(0.015, 0.008)).length() < 1.0 { return [238, 236, 236] }
        }
        if q.x.abs() < 0.022 && (q.y - 1.44).abs() < 0.0015 { [120, 50, 50] } else if q.y > 1.56 { [70, 45, 30] } else if q.y > 1.30 { [236, 196, 176] } else { [40, 70, 160] }
    };
    let round = |n: usize| (1..n).map(move |i| { let a = (0.12 + 0.86 * i as f32 / n as f32) * std::f32::consts::PI; (0.10 * a.sin(), 1.51 - 0.13 * a.cos()) });
    let trunk = [(0.10, 0.0), (0.12, 0.5), (0.15, 1.0), (0.15, 1.2), (0.12, 1.27), (0.075, 1.295), (0.05, 1.31), (0.05, 1.36)];
    let (mut body, pic) = turned(&trunk.iter().copied().chain(round(12)).collect::<Vec<_>>(), 1.0, paint);
    // asset.rig keeps in one piece what is marked like this
    body.vertex_groups = vec!["stiff.cap".into(), "stiff.belt".into()];
    let marked = |p: Vec3| p.z < 0.9;
    body.deform = Deform::from_rows(&body.positions.iter().map(|p| if marked(*p) { vec![VertWeight { group: 1, weight: 1.0 }] } else if p.z > 1.56 { vec![VertWeight { group: 0, weight: 1.0 }] } else { vec![] }).collect::<Vec<_>>());
    let bust = [(0.115, 1.24), (0.085, 1.28), (0.05, 1.32), (0.05, 1.36)];
    let (head, fine) = turned(&bust.iter().copied().chain(round(30)).collect::<Vec<_>>(), 0.7, paint);
    let o = neck((&body, Affine3A::IDENTITY, &pic), (&head, Affine3A::from_translation(vec3(0.3, 0.1, -0.5)), &fine), &|_, _| false).unwrap();
    assert!((o.scale - 1.0 / 0.7).abs() < 0.06 && o.alike > 0.85, "{} {}", o.scale, o.alike);
    // nothing of the shirt in the picture of the head is left, and what is added below goes on in the colour of the skin
    let (slot, skin) = o.under.as_ref().unwrap();
    assert!(o.head.f.iter().any(|f| f.mat == *slot));
    for f in &o.head.f {
        let c = super::view::texel(if f.mat == *slot { skin } else { &fine }, (f.uv[0] + f.uv[1] + f.uv[2]) / 3.0);
        assert!(c[2] < c[0].saturating_add(20) && (f.mat != *slot || c.iter().zip([236u8, 196, 176]).all(|(a, b)| a.abs_diff(b) < 6)), "{c:?}");
    }
    let top = |s: &Soup| s.f.iter().flat_map(|f| f.v).map(|v| s.p[v as usize].z).fold(f32::MIN, f32::max);
    assert!((top(&o.head) - top(&Soup::new(&body, Affine3A::IDENTITY))).abs() < 0.02 && top(&o.body) < 1.37, "{} {}", top(&o.head), top(&o.body));
    // the bust of the new head is wider than the collar and does not come out of it
    let round_neck = |p: Vec3| p.truncate().length();
    let shirt = |z: f32| if z < 1.27 { lerp(0.15, 0.12, (z - 1.2) / 0.07) } else { lerp(0.12, 0.075, (z - 1.27) / 0.025) };
    assert!(o.head.f.iter().flat_map(|f| f.v).map(|v| o.head.p[v as usize]).all(|p| !(1.2..1.29).contains(&p.z) || round_neck(p) < shirt(p.z)));
    let mut all = o.body.clone();
    all.append(&o.head, 1);
    let m = all.mesh(Affine3A::IDENTITY).unwrap();
    m.validate().unwrap();
    // a cap went with the old head
    assert_eq!(m.vertex_groups, ["stiff.belt"]);
    let belt = 0;
    let rows = m.deform.to_rows(m.vert_count());
    assert!(m.positions.iter().zip(&rows).all(|(p, r)| marked(*p) == r.iter().any(|w| w.group == belt && w.weight > 0.9)));
    // an old brim that hangs far behind the head, in the colour of the shirt, goes when it is marked as a helmet
    let (brim, _) = turned(&[(0.05, 1.31), (0.05, 1.33)], 1.0, paint);
    for (name, stays) in [("stiff.helmet", false), ("stiff.pack", true)] {
        let mut old = Soup::new(&body, Affine3A::IDENTITY);
        let mut more = Soup::new(&brim, Affine3A::from_translation(vec3(0.0, 0.22, 0.0)));
        let g = more.group(name);
        more.w = vec![vec![VertWeight { group: g, weight: 1.0 }]; more.p.len()];
        more.f.iter_mut().for_each(|f| f.uv = [vec2(0.5, 0.6); 3]);
        old.append(&more, 0);
        let old = old.mesh(Affine3A::IDENTITY).unwrap();
        let o = neck((&old, Affine3A::IDENTITY, &pic), (&head, Affine3A::from_translation(vec3(0.3, 0.1, -0.5)), &fine), &|_, _| false).unwrap();
        assert_eq!(o.body.f.iter().any(|f| o.body.p[f.v[0] as usize].y > 0.17), stays, "{name}");
    }
    // a beard that goes with the old head and that the new one does not have
    assert!(o.twice < 0.01 && o.lost < 0.01, "{} {}", o.twice, o.lost);
    let (beard, _) = turned(&[(0.05, 1.12), (0.06, 1.25), (0.05, 1.38)], 1.0, paint);
    let mut old = Soup::new(&body, Affine3A::IDENTITY);
    let mut more = Soup::new(&beard, Affine3A::from_translation(vec3(0.0, -0.20, 0.0)));
    let g = more.group("stiff.helmet");
    more.w = vec![vec![VertWeight { group: g, weight: 1.0 }]; more.p.len()];
    more.f.iter_mut().for_each(|f| f.uv = [vec2(0.5, 0.8); 3]);
    old.append(&more, 0);
    let o = neck((&old.mesh(Affine3A::IDENTITY).unwrap(), Affine3A::IDENTITY, &pic), (&head, Affine3A::from_translation(vec3(0.3, 0.1, -0.5)), &fine), &|_, _| false).unwrap();
    assert!(o.lost > 0.15, "{}", o.lost);
    // no open edge: there is no gap to look into
    let mut sides = std::collections::HashMap::new();
    m.corner_edges.iter().for_each(|e| *sides.entry(*e).or_insert(0) += 1);
    assert!(sides.values().filter(|n| **n == 1).count() == 0, "{}", sides.values().filter(|n| **n == 1).count());
    // the light tip of a pony tail goes, and what is left of it is closed there and not drawn to the neck
    let mut fair = Soup::new(&head, Affine3A::IDENTITY);
    let tone = |z: f32| { let f = fair.f.iter().find(|f| (fair.p[f.v[0] as usize].z - z).abs() < 0.01).unwrap(); f.uv };
    let (dark, light) = (tone(1.60 * 0.7), tone(1.40 * 0.7));
    let (rope, _) = turned(&(0..20).map(|i| (0.02, 1.61 - 0.02 * i as f32)).rev().collect::<Vec<_>>(), 0.7, paint);
    let mut rope = Soup::new(&rope, Affine3A::from_translation(vec3(0.0, 0.12, 0.0)));
    for f in &mut rope.f {
        f.uv = if rope.p[f.v[0] as usize].z > 1.30 * 0.7 { dark } else { light };
    }
    fair.append(&rope, 0);
    let o = neck((&body, Affine3A::IDENTITY, &pic), (&fair.mesh(Affine3A::IDENTITY).unwrap(), Affine3A::IDENTITY, &fine), &|_, _| false).unwrap();
    let behind = |v: &u32| o.head.p[*v as usize].y > 0.13;
    assert!(o.head.f.iter().any(|f| f.v.iter().all(behind)));
    assert!(o.head.f.iter().all(|f| f.v.iter().all(behind) || !f.v.iter().any(behind)));
    // a stranger does not fit
    let (other, green) = turned(&[(0.4, 0.0), (0.4, 0.1), (0.1, 0.2)], 1.0, |_| [30, 200, 40]);
    assert!(neck((&body, Affine3A::IDENTITY, &pic), (&other, Affine3A::IDENTITY, &green), &|_, _| false).is_err());
}

#[test]
fn what_hangs_on_a_thread_after_a_cut_goes() {
    let mut s = Soup::default();
    let mut at = std::collections::HashMap::new();
    let all = std::collections::HashSet::new();
    // a wall, a thread and a patch above it, of small squares
    for (x0, x1, z0, z1) in [(-20, 20, 0, 30), (0, 1, 30, 34), (-3, 4, 34, 41)] {
        for (x, z) in (x0..x1).flat_map(|x| (z0..z1).map(move |z| (x, z))) {
            let v = [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)].map(|k| *at.entry(k).or_insert_with(|| s.vert(vec3(k.0 as f32 * 0.01, -0.1, k.1 as f32 * 0.01), vec![])));
            [[0, 1, 2], [0, 2, 3]].iter().for_each(|t| s.f.push(super::soup::Tri { v: t.map(|i: usize| v[i]), uv: [Vec2::ZERO; 3], mat: 0 }));
        }
    }
    let wall = 40 * 30 * 2;
    s.threads(&all, Vec2::ZERO, 0.27);
    let top = s.f.iter().flat_map(|f| f.v).map(|v| s.p[v as usize].z).fold(0.0, f32::max);
    assert!(s.f.len() >= wall && s.f.len() < wall + 6 && top < 0.325, "{} {top}", s.f.len());
    // without anything on a thread nothing changes
    let n = s.f.len();
    s.threads(&all, Vec2::ZERO, 0.27);
    assert_eq!(s.f.len(), n);
}

#[test]
fn the_stump_of_a_pony_tail_goes_and_the_neck_stays() {
    // a flat hood with a hole for the neck in the middle, and behind it a tube that stands on it: both are open
    let (n, h) = (40usize, 0.02f32);
    let hole = |x: f32, y: f32| x.hypot(y) < 0.07;
    let tube = |x: f32, y: f32| x.hypot(y - 0.2) < 0.045;
    let mut s = Soup::default();
    let at = |i: usize| (i as f32 - n as f32 * 0.5) * h;
    for j in 0..=n {
        for i in 0..=n {
            s.vert(vec3(at(i), at(j), 0.0), vec![]);
        }
    }
    let face = |v: [u32; 3]| super::soup::Tri { v, uv: [Vec2::ZERO; 3], mat: 0 };
    let id = |i: usize, j: usize| (j * (n + 1) + i) as u32;
    for (i, j) in (0..n).flat_map(|j| (0..n).map(move |i| (i, j))) {
        let (x, y) = (at(i) + h * 0.5, at(j) + h * 0.5);
        if !hole(x, y) && !tube(x, y) {
            s.f.extend([face([id(i, j), id(i + 1, j), id(i + 1, j + 1)]), face([id(i, j), id(i + 1, j + 1), id(i, j + 1)])]);
        }
    }
    let mut last = super::join::rims(&s.f).into_iter().find(|r| { let m = r.iter().map(|v| s.p[v.0 as usize]).sum::<Vec3>() / r.len() as f32; r.len() < 60 && (m.y - 0.2).abs() < 0.02 }).unwrap().iter().map(|v| v.0).collect::<Vec<_>>();
    let sides = |s: &Soup| super::join::rims(&s.f).iter().max_by_key(|r| r.len()).unwrap().iter().map(|r| s.p[r.0 as usize].to_array().map(f32::to_bits)).collect();
    let before = sides(&s);
    for k in 1..=3 {
        let row: Vec<u32> = last.iter().map(|v| { let p = s.p[*v as usize]; s.vert(p.with_z(0.015 * k as f32), vec![]) }).collect();
        for i in 0..last.len() {
            let j = (i + 1) % last.len();
            s.f.extend([face([last[j], last[i], row[i]]), face([last[j], row[i], row[j]])]);
        }
        last = row;
    }
    let neck = |s: &Soup| super::join::rims(&s.f).iter().flatten().filter(|r| s.p[r.0 as usize].truncate().length() < 0.11).count();
    let (high, old) = (s.p.iter().map(|p| p.z).fold(0.0, f32::max), neck(&s));
    s.stumps(&before, Vec2::ZERO, 0.27);
    let top = s.f.iter().flat_map(|f| f.v).map(|v| s.p[v as usize].z).fold(0.0, f32::max);
    assert!(high > 0.04 && top < 0.02 && neck(&s) == old, "{high} {top} {old} {}", neck(&s));
}
#[test]
fn a_collar_loses_teeth_behind_the_neck_only() {
    // a tube that is open above: two narrow teeth, one in front and one behind, and a broad step at the left
    let (n, h) = (120usize, 0.01f32);
    let top = |i: usize| match i { 27..=33 | 87..=93 => 0.13, 100.. | 0..=20 => 0.14, _ => 0.10 };
    let mut s = Soup::default();
    for j in 0..=14 {
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            s.vert(vec3(0.1 * a.cos(), 0.1 * a.sin(), j as f32 * h), vec![]);
        }
    }
    let id = |i: usize, j: usize| (j * n + i % n) as u32;
    for (i, j) in (0..n).flat_map(|i| (0..14).map(move |j| (i, j))).filter(|(i, j)| (*j as f32 + 0.5) * h < top(*i)) {
        let face = |v: [u32; 3]| super::soup::Tri { v, uv: [Vec2::ZERO; 3], mat: 0 };
        s.f.extend([face([id(i, j), id(i + 1, j), id(i + 1, j + 1)]), face([id(i, j), id(i + 1, j + 1), id(i, j + 1)])]);
    }
    let before = s.p.iter().filter(|p| p.z == 0.0).map(|p| p.to_array().map(f32::to_bits)).collect();
    let high = |s: &Soup, x: f32, y: f32| s.f.iter().flat_map(|f| f.v).map(|v| s.p[v as usize]).filter(|p| p.truncate().distance(vec2(x, y)) < 0.012).map(|p| p.z).fold(0.0, f32::max);
    assert!(high(&s, 0.0, 0.1) > 0.129);
    s.teeth(&before, Vec2::ZERO, 0.27);
    let now = [high(&s, 0.0, 0.1), high(&s, 0.0, -0.1), high(&s, 0.1, 0.0)];
    assert!(now[0] < 0.112 && now[1] > 0.129 && now[2] > 0.139, "{now:?}");
}
#[test]
fn a_hand_painted_on_the_hip_goes_and_a_belt_stays() {
    let paint = |q: Vec2| {
        // the belt goes around, the patch is on one side only
        if (q.y - 1.0).abs() < 0.03 { [60, 40, 30] } else if (vec2(q.x + 0.10, q.y - 0.80) / vec2(0.03, 0.05)).length() < 1.0 { [236, 196, 176] } else { [40, 70, 160] }
    };
    let line: Vec<(f32, f32)> = (0..90).map(|i| (0.15, 0.02 * i as f32)).collect();
    let (m, mut pic) = turned(&line, 1.0, paint);
    let s = Soup::new(&m, Affine3A::IDENTITY);
    let before = pic.clone();
    assert_eq!(stray(&s, &mut pic, &[]).unwrap(), 0);
    assert!(pic == before);
    assert_eq!(stray(&s, &mut pic, &[vec3(-0.2, -0.15, 0.85), vec3(0.2, -0.15, 0.85)]).unwrap(), 1);
    let at = |x: f32, z: f32| super::view::texel(&pic, vec2(x + 0.5, z * 0.5));
    assert!(at(-0.10, 0.80)[2] > 150 && at(-0.10, 0.80)[0] < 60, "{:?}", at(-0.10, 0.80));
    assert_eq!((at(-0.10, 1.0), at(0.10, 0.80)), ([60, 40, 30], [40, 70, 160]));
}

#[test]
fn skin_on_a_hood_goes_and_the_neck_stays() {
    let skin = [236u8, 196, 176];
    let spot = |q: Vec2, x: f32| (vec2(q.x - x, q.y - 1.30) / vec2(0.03, 0.03)).length() < 1.0;
    let line: Vec<(f32, f32)> = (0..90).map(|i| (0.15, 0.02 * i as f32)).collect();
    for (both, n) in [(false, 1), (true, 0)] {
        let (m, mut pic) = turned(&line, 1.0, |q| if q.y > 1.45 || spot(q, -0.08) || both && spot(q, 0.08) { skin } else { [235, 205, 110] });
        let before = pic.clone();
        assert_eq!(spill(&Soup::new(&m, Affine3A::IDENTITY), &mut pic, super::view::lab(skin), vec3(0.0, 0.0, 1.35), 0.27).unwrap(), n);
        let at = |x: f32, z: f32| super::view::texel(&pic, vec2(x + 0.5, z * 0.5));
        if both {
            assert!(pic == before);
        } else {
            assert!(at(-0.08, 1.30).iter().zip([235u8, 205, 110]).all(|(a, b)| a.abs_diff(b) < 12), "{:?}", at(-0.08, 1.30));
            assert_eq!(at(-0.05, 1.50), skin);
        }
    }
}

#[test]
fn a_pony_tail_is_found_and_the_face_is_not() {
    let paint = |q: Vec2| if q.y > 1.50 { [70, 45, 30] } else { [236, 196, 176] };
    let ball: Vec<(f32, f32)> = (1..24).map(|i| { let a = i as f32 / 24.0 * std::f32::consts::PI; (0.10 * a.sin(), 1.51 - 0.13 * a.cos()) }).collect();
    let (skull, pic) = turned(&ball, 1.0, paint);
    let (rope, _) = turned(&(0..20).map(|i| (0.02, 1.61 + 0.02 * i as f32)).collect::<Vec<_>>(), 1.0, paint);
    let mut both = Soup::new(&skull, Affine3A::IDENTITY);
    let first = both.p.len() as u32;
    both.append(&Soup::new(&rope, Affine3A::from_translation(vec3(0.0, 0.17, -0.38))), 0);
    let eyes = [vec3(0.032, -0.08, 1.50), vec3(-0.032, -0.08, 1.50)];
    let t = tails(&both.mesh(Affine3A::IDENTITY).unwrap(), Affine3A::IDENTITY, &pic, eyes, &|_, _| false, 3);
    assert_eq!(t.len(), 1);
    // a helmet with a plume, marked or of metal, and the ears of a bald head do not swing
    let mut marked = both.clone();
    marked.groups = vec!["stiff.helmet".into()];
    marked.w.iter_mut().for_each(|w| *w = vec![VertWeight { group: 0, weight: 1.0 }]);
    // nor does the brim of a hat, or a tail that is one piece with a cape of another colour
    let mut hat = both.clone();
    let (brim, _) = turned(&[(0.12, 1.57), (0.20, 1.55), (0.26, 1.54)], 1.0, paint);
    hat.append(&Soup::new(&brim, Affine3A::IDENTITY), 0);
    let mut cape = both.clone();
    let (light, n) = (both.f.iter().find(|f| super::view::texel(&pic, f.uv[0])[0] > 200).unwrap().uv, cape.p.len() as u32);
    cape.p.extend([vec3(-0.4, 0.2, 0.9), vec3(0.4, 0.2, 0.9)]);
    cape.w.extend([vec![], vec![]]);
    let low: Vec<u32> = (first..n).filter(|v| cape.p[*v as usize].z < 1.35).collect();
    cape.f.extend(low.iter().map(|v| Tri { v: [n, n + 1, *v], uv: light, mat: 0 }));
    let bald = RgbaImage::from_pixel(8, 8, Rgba([110, 150, 60, 255]));
    // open hair from ear to ear lies on the shoulders
    let (shell, _) = turned(&(0..12).map(|i| (0.09, 1.60 + 0.02 * i as f32)).collect::<Vec<_>>(), 1.0, paint);
    let mut shell = Soup::new(&shell, Affine3A::from_translation(vec3(0.0, 0.02, -0.32)));
    let p = shell.p.clone();
    shell.f.retain(|f| f.v.iter().all(|v| p[*v as usize].y > 0.015 && p[*v as usize].truncate().length() > 0.06));
    let mut open = Soup::new(&skull, Affine3A::IDENTITY);
    open.append(&shell, 0);
    // a dark suit that hangs together with dark hair does not either
    let mut suit = both.clone();
    suit.groups = vec!["Head".into(), "LeftUpperArm".into()];
    suit.w.iter_mut().enumerate().for_each(|(i, w)| *w = vec![VertWeight { group: (i as u32 >= first && i % 5 == 0) as u32, weight: 1.0 }]);
    for (n, (s, pic, metal)) in [(&marked, &pic, false), (&both, &pic, true), (&both, &bald, false), (&suit, &pic, false), (&hat, &pic, false), (&cape, &pic, false), (&open, &pic, false)].into_iter().enumerate() {
        assert!(tails(&s.mesh(Affine3A::IDENTITY).unwrap(), Affine3A::IDENTITY, pic, eyes, &|_, _| metal, 3).is_empty(), "{n}");
    }
    let t = &t[0];
    assert!(t.points.len() == 4 && t.points[0].z > 1.50 && t.points[3].z < 1.29, "{:?}", t.points);
    assert!(t.verts.iter().all(|v| v.0 >= first) && t.verts.len() * 10 > rope.vert_count() * 9, "{} of {}", t.verts.len(), rope.vert_count());
    assert!((t.radius - 0.02).abs() < 0.008, "{}", t.radius);
    // a second shell beside it is the same tail, one further away is another
    for (x, n) in [(0.03, 1), (0.16, 2)] {
        let mut more = both.clone();
        more.append(&Soup::new(&rope, Affine3A::from_translation(vec3(x, 0.17, -0.38))), 0);
        let t = tails(&more.mesh(Affine3A::IDENTITY).unwrap(), Affine3A::IDENTITY, &pic, eyes, &|_, _| false, 3);
        assert!(t.len() == n && t.iter().map(|t| t.verts.len()).sum::<usize>() * 10 > rope.vert_count() * 18, "{x}: {:?}", t.iter().map(|t| t.verts.len()).collect::<Vec<_>>());
    }
}

#[test]
fn a_pony_tail_that_the_picture_cut_off_gets_its_tip_back() {
    let paint = |q: Vec2| if q.y > 1.50 { [70, 45, 30] } else { [236, 196, 176] };
    let ball: Vec<(f32, f32)> = (1..24).map(|i| { let a = i as f32 / 24.0 * std::f32::consts::PI; (0.10 * a.sin(), 1.51 - 0.13 * a.cos()) }).collect();
    let (skull, pic) = turned(&ball, 1.0, paint);
    let (rope, _) = turned(&(0..20).map(|i| (0.02, 1.61 + 0.02 * i as f32)).collect::<Vec<_>>(), 1.0, paint);
    let mut head = Soup::new(&skull, Affine3A::IDENTITY);
    head.append(&Soup::new(&rope, Affine3A::from_translation(vec3(0.0, 0.17, -0.38))), 0);
    let eyes = [vec3(0.032, -0.08, 1.50), vec3(-0.032, -0.08, 1.50)];
    let low = |s: &Soup| s.p.iter().map(|p| p.z).fold(f32::MAX, f32::min);
    // clothes behind the neck, with the end of the old tail on them or without
    for (end, dark) in [(1.13f32, true), (1.13, false)] {
        let (coat, own) = turned(&(0..30).map(|i| (0.16, 0.95 + 0.012 * i as f32)).collect::<Vec<_>>(), 1.0, |_| [220, 190, 60]);
        let mut own = own;
        let mut coat = Soup::new(&coat, Affine3A::IDENTITY);
        let (w, h) = own.dimensions();
        // one corner of the picture is hair
        (0..w / 20).flat_map(|x| (0..h / 20).map(move |y| (x, y))).for_each(|(x, y)| own.put_pixel(x, y, Rgba([70, 45, 30, 255])));
        for i in 0..coat.f.len() {
            let m = coat.f[i].v.iter().map(|v| coat.p[*v as usize]).sum::<Vec3>() / 3.0;
            let is = dark && m.y > 0.1 && m.x.abs() < 0.03 && m.z > end;
            coat.f[i].uv = [if is { vec2(0.02, 0.98) } else { vec2(0.6, 0.5) }; 3];
        }
        let mut long = head.clone();
        let n = super::hair::tips(&mut long, &pic, eyes, &|_, _| false, (&coat, &own)).unwrap();
        assert_eq!(n, 1);
        assert!(long.p.iter().zip(&head.p).all(|(a, b)| a == b || b.y > 0.1 && b.z < 1.46));
        // a tail that ends there keeps its length and only loses the hard edge
        let end = if dark { end } else { low(&head) - 0.005 };
        assert!(low(&head) > 1.22 && (low(&long) - end).abs() < if dark { 0.03 } else { 0.005 }, "{} {}", low(&head), low(&long));
        // it lies on the clothes, thinner than before, and the face has not moved
        let tip: Vec<Vec3> = long.p.iter().copied().filter(|p| p.z < end + if dark { 0.03 } else { 0.01 }).collect();
        assert!(!tip.is_empty() && tip.iter().all(|p| p.y > 0.15 && p.x.abs() < 0.016), "{tip:?}");
    }
}

#[test]
fn a_speck_and_a_line_go_and_a_pair_stays() {
    let (m, mut pic) = head();
    let at = |x: f32, z: f32| ((x / 0.2 + 0.5) * 500.0, (1.0 - z / 0.25) * 500.0);
    let f = find(&View::new(&Soup::new(&m, Affine3A::IDENTITY), &pic, 0.0, 420)).unwrap();
    let mut dot = |x: f32, z: f32, size: [f32; 2], c: [u8; 3]| {
        let (u, v) = at(x, z);
        pic.enumerate_pixels_mut().filter(|(i, j, _)| ((*i as f32 - u) / size[0]).hypot((*j as f32 - v) / size[1]) < 1.0).for_each(|(_, _, p)| *p = Rgba([c[0], c[1], c[2], 255]));
    };
    dot(0.034, 0.105, [4.0, 4.0], [255, 236, 226]);
    dot(0.0, 0.118, [28.0, 2.0], [246, 214, 196]);
    dot(0.045, 0.095, [4.0, 4.0], [150, 100, 80]);
    dot(-0.045, 0.095, [4.0, 4.0], [150, 100, 80]);
    // the skin takes the light as it is, the eye keeps its normal map
    let mut normal = RgbaImage::from_pixel(250, 250, Rgba([100, 160, 230, 255]));
    calm(&m, Affine3A::IDENTITY, &mut normal, &pic, &f, 0.0);
    assert_eq!((normal.get_pixel(125, 130).0, normal.get_pixel((250.0 * (0.030 / 0.2 + 0.5)) as u32, (250.0 * (1.0 - 0.135 / 0.25)) as u32).0), ([128, 128, 255, 255], [100, 160, 230, 255]));
    let old = pic.clone();
    let n = clean(&m, Affine3A::IDENTITY, &mut pic, &f, 0.0);
    let color = |p: &RgbaImage, x: f32, z: f32| { let (u, v) = at(x, z); let c = p.get_pixel(u as u32, v as u32).0; [c[0], c[1], c[2]] };
    assert_eq!(n, 2);
    for (x, z) in [(0.034, 0.105), (0.0, 0.118)] {
        assert!(color(&pic, x, z).iter().zip([236u8, 196, 176]).all(|(a, b)| a.abs_diff(b) < 4), "{:?}", color(&pic, x, z));
    }
    for (x, z) in [(0.045, 0.095), (-0.045, 0.095), (0.030, 0.135), (0.0, 0.085)] {
        assert_eq!(color(&pic, x, z), color(&old, x, z));
    }
}
/// A tube around the Z axis that is open above and below; `at`: radius and height by angle and row.
fn tube(n: usize, rows: usize, at: impl Fn(f32, usize) -> (f32, f32)) -> Soup {
    let mut s = Soup::default();
    for (j, i) in (0..=rows).flat_map(|j| (0..n).map(move |i| (j, i))) {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let (r, z) = at(a, j);
        s.vert(vec3(r * a.cos(), r * a.sin(), z), vec![]);
    }
    let id = |i: usize, j: usize| (j * n + i % n) as u32;
    for (i, j) in (0..n).flat_map(|i| (0..rows).map(move |j| (i, j))) {
        let face = |v: [u32; 3]| super::soup::Tri { v, uv: [Vec2::ZERO; 3], mat: 0 };
        s.f.extend([face([id(i, j), id(i + 1, j), id(i + 1, j + 1)]), face([id(i, j), id(i + 1, j + 1), id(i, j + 1)])]);
    }
    s
}
#[test]
fn a_neck_and_a_bare_chest_become_one_skin() {
    // a chest with an uneven edge, and a narrower neck above it with other steps
    let chest = tube(90, 8, |a, j| (0.16 + 0.02 * (3.0 * a).cos() - 0.004 * j as f32, 0.02 * j as f32 + if j == 8 { 0.01 * (7.0 * a).sin() } else { 0.0 }));
    let neck = tube(64, 6, |_, j| (0.09, 0.24 + 0.02 * j as f32));
    let ring = |s: &Soup, high: bool| super::join::rims(&s.f).into_iter().max_by(|a, b| { let z = |r: &super::join::Rim| s.p[r[0].0 as usize].z * if high { 1.0 } else { -1.0 }; z(a).total_cmp(&z(b)) }).unwrap();
    let seam = Seam::new((&chest, &ring(&chest, true)), (&neck, &ring(&neck, false)), Vec2::ZERO).unwrap();
    // it leaves the chest inwards and comes to the neck from below
    let r = |t: f32| seam.place(1.0, t).truncate().length();
    assert!(r(0.1) < r(0.0) && (r(0.9) - r(1.0)).abs() < 0.01 && r(0.5) > 0.085, "{} {} {}", r(0.0), r(0.5), r(1.0));
    // also when both have fewer faces than at the time when the seam was measured
    let less = |s: &Soup| Soup::new(&genga_geo::decimate::collapse(&s.mesh(Affine3A::IDENTITY).unwrap(), 0.3), Affine3A::IDENTITY);
    for (chest, neck, rows) in [(chest.clone(), neck.clone(), 4), (less(&chest), less(&neck), 1)] {
        let mut all = chest.clone();
        all.append(&neck, 0);
        let n = all.f.len();
        assert!(seam.sew(&mut all, 0, rows));
        all.mesh(Affine3A::IDENTITY).unwrap().validate().unwrap();
        // the outer ends only are open, and the skin looks outward everywhere
        let open = super::join::rims(&all.f);
        assert_eq!(open.len(), 2);
        assert!(open.iter().flatten().all(|v| { let z = all.p[v.0 as usize].z; !(0.05..0.33).contains(&z) }));
        for f in &all.f[n..] {
            let [a, b, c] = f.v.map(|v| all.p[v as usize]);
            let (out, mid) = ((b - a).cross(c - a), (a + b + c) / 3.0);
            assert!(out.dot(mid.with_z(0.0)) > 0.0 || out.z > 0.0, "{mid}");
            assert!(f.uv.iter().all(|u| u.x >= 0.0 && u.x < 1.0 && u.y > 0.0 && u.y < 1.0));
        }
    }
    // without a second edge there is nothing to sew
    assert!(!seam.sew(&mut chest.clone(), 0, 1));
    // where the edge is a shoulder plate, the skin comes out from under it
    let mut plate = seam.clone();
    plate.armour(|p| (p.x > 0.0) as u8 as f32, 0.04);
    let low = |a: f32| (0..=20).map(|t| plate.place(a, t as f32 / 20.0).z).fold(f32::MAX, f32::min);
    assert!(low(0.0) < plate.place(0.0, 0.0).z - 0.03 && low(3.1) > plate.place(3.1, 0.0).z - 0.01);
    let mut all = chest.clone();
    all.append(&neck, 0);
    assert!(plate.sew(&mut all, 0, 4) && super::join::rims(&all.f).len() == 2);
    all.mesh(Affine3A::IDENTITY).unwrap().validate().unwrap();
}
#[test]
fn a_turned_in_edge_never_stands_out() {
    // the opening is closer to the axis in front than the neck is wide
    let edge = |a: f32| if a.sin() < 0.0 { 0.06 } else { 0.13 };
    let mut s = tube(80, 3, |a, j| (edge(a), 0.02 * j as f32));
    let ring = super::join::rims(&s.f).into_iter().find(|r| s.p[r[0].0 as usize].z > 0.05).unwrap();
    let n = s.p.len();
    s.turn_in(&ring, Vec3::ZERO, Vec3::Z, 0.11, 0.27);
    // row by row, each vertex below one of the edge
    let wide = |i: usize| s.p[i].truncate().length();
    assert!(s.p.len() > n + 3 * ring.len() && (0..3 * ring.len()).all(|k| wide(n + k) <= wide(ring[k % ring.len()].0 as usize) + 1e-5));
}
#[test]
fn the_end_of_long_hair_goes_from_a_hood() {
    // a hood that gets wider downwards; behind, a sheet stands off its edge, where hair had grown onto it
    let (n, rows) = (90usize, 14usize);
    let mut s = tube(n, rows, |_, j| (0.10 + 0.004 * (rows - j) as f32, 0.01 * j as f32));
    let ring: Vec<u32> = (0..n).map(|i| (rows * n + i) as u32).collect();
    let behind: Vec<u32> = ring.iter().copied().filter(|v| { let p = s.p[*v as usize]; p.y > 0.8 * p.truncate().length() }).collect();
    let out: Vec<u32> = behind.iter().map(|v| { let p = s.p[*v as usize]; let d = p.truncate().normalize() * 0.05; s.vert(p + vec3(d.x, d.y, 0.004), vec![]) }).collect();
    for k in 1..behind.len() {
        for v in [[behind[k - 1], out[k], out[k - 1]], [behind[k - 1], behind[k], out[k]]] {
            s.f.push(super::soup::Tri { v, uv: [Vec2::ZERO; 3], mat: 0 });
        }
    }
    let before = s.p.iter().filter(|p| p.z == 0.0).map(|p| p.to_array().map(f32::to_bits)).collect();
    let far = |s: &Soup| s.f.iter().flat_map(|f| f.v).map(|v| s.p[v as usize]).filter(|p| p.z > 0.09).map(|p| p.truncate().length()).fold(0.0, f32::max);
    let front = |s: &Soup| s.f.iter().flat_map(|f| f.v).map(|v| s.p[v as usize]).filter(|p| p.y < 0.0).map(|p| p.z).fold(0.0, f32::max);
    let old = front(&s);
    s.ledges(&before, Vec2::ZERO, 0.27).unwrap();
    assert!(far(&s) < 0.13 && front(&s) == old && s.f.len() > n * rows, "{} {}", far(&s), front(&s));
    // a hood without such a thing stays as it is
    let mut plain = tube(n, rows, |_, j| (0.10 + 0.004 * (rows - j) as f32, 0.01 * j as f32));
    let count = plain.f.len();
    plain.ledges(&before, Vec2::ZERO, 0.27).unwrap();
    assert_eq!(plain.f.len(), count);
}
#[test]
fn a_cap_that_the_generator_made_up_gets_the_colour_of_the_hair() {
    // seen from the front both heads have brown hair above the brow; behind, the new one has a grey cap
    let (brown, grey, skin) = ([70u8, 45, 35], [125u8, 122, 120], [236u8, 196, 176]);
    let ball = |behind: [u8; 3]| {
        let (mut m, _) = head();
        // the picture: front at the left, back at the right
        let uv: Vec<Vec2> = (0..m.face_count()).flat_map(|f| { let back = m.face_center(f).y > 0.01; m.face_verts(f).iter().map(move |v| (back, *v)).collect::<Vec<_>>() }).map(|(back, v)| { let p = m.positions[v as usize]; vec2(0.25 + p.x * 2.5 + if back { 0.5 } else { 0.0 }, p.z * 4.0) }).collect();
        m.uv_maps[0].data = uv.into();
        let pic = RgbaImage::from_fn(512, 512, |x, y| { let z = (512 - y) as f32 / 2048.0; let [r, g, b] = if z < 0.10 { skin } else if x > 256 { behind } else { brown }; Rgba([r, g, b, 255]) });
        (Soup::new(&m, Affine3A::IDENTITY), pic)
    };
    let ((new, mut pic), (old, was)) = (ball(grey), ball(brown));
    let before = pic.clone();
    assert!(dye(&new, &mut pic, (&old, &was), 0.0, 0.24));
    let near = |a: &Rgba<u8>, b: [u8; 3]| (0..3).all(|k| a[k].abs_diff(b[k]) < 14);
    assert!(near(pic.get_pixel(384, 60), brown) && near(pic.get_pixel(384, 440), skin) && pic.get_pixel(128, 60) == before.get_pixel(128, 60), "{:?} {:?}", pic.get_pixel(384, 60), pic.get_pixel(384, 440));
    // a cap that the whole figure has as well is one
    let (old, was) = ball(grey);
    let mut same = before.clone();
    assert!(!dye(&new, &mut same, (&old, &was), 0.0, 0.24) && same == before);
}
