//! Contact sheets of the mesh tools, to look at: `cargo run -p genga-geo --example looks -- edit /tmp/edit.png`

use genga_core::preview::{Item, Picture};
use genga_core::*;
use genga_geo::edit::*;
use genga_geo::select::{set_elements, set_selection};
use genga_geo::topo::{NONE, Topo};
use genga_geo::uv::*;
use genga_geo::sculpt::{Brush, Kind, Sculptor};
use serde_json::{Value, json};

fn prim(v: Value) -> Mesh {
    serde_json::from_value::<Primitive>(v).unwrap().build()
}
/// Meshes in rows, selected faces orange.
fn sheet(cells: &[Mesh], columns: usize, dir: Vec3, path: &str) {
    let wires = cells.iter().all(|m| m.face_count() < 10000);
    const CELL: usize = 300;
    let mut p = Picture::new(columns * CELL, cells.len().div_ceil(columns) * CELL);
    let d = dir.normalize();
    for (i, m) in cells.iter().enumerate() {
        let parts = [true, false].map(|on| {
            let f: Vec<u32> = (0..m.face_count() as u32).filter(|f| m.face_select.get(*f as usize).is_some_and(|s| *s != 0) == on).collect();
            extract(m, &f, &[], &[])
        });
        let items: Vec<Item> = parts.iter().zip([[0.9, 0.5, 0.15], [0.55, 0.56, 0.6]]).filter(|p| p.0.face_count() > 0).map(|(m, color)| Item { mesh: m, transform: Affine3A::IDENTITY, color, edges: wires }).collect();
        let turn = look_rotation(d).inverse();
        let seen = Aabb::from_points(&m.positions.iter().map(|p| turn * *p).collect::<Vec<_>>());
        let r = seen.size().truncate().max_element().max(1e-6) * 0.53;
        let to_view = Mat4::from_translation(-seen.center()) * Mat4::from_quat(turn);
        let k = seen.size().z + 1e-3;
        let vp = Mat4::from_translation(vec3(0.0, 0.0, 0.5)) * Mat4::from_scale(vec3(1.0 / r, 1.0 / r, -0.5 / k)) * to_view;
        p.draw(&items, &vp, d, [i % columns * CELL, i / columns * CELL, CELL, CELL]);
    }
    p.save(path).unwrap();
    println!("{path}");
}
fn all(m: &Mesh) -> Vec<bool> {
    vec![true; m.face_count()]
}
fn faces(m: &Mesh) -> Vec<u32> {
    (0..m.face_count() as u32).collect()
}
fn edges(m: &Mesh) -> Vec<u32> {
    (0..m.edge_count() as u32).collect()
}
fn find(m: &Mesh, p: Vec3) -> u32 {
    (0..m.face_count() as u32).min_by(|a, b| m.face_center(*a as usize).distance(p).total_cmp(&m.face_center(*b as usize).distance(p))).unwrap()
}
fn borders(m: &Mesh) -> Vec<u32> {
    let t = Topo::new(m);
    (0..m.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1).collect()
}
fn moved(m: &Mesh, by: Vec3) -> Mesh {
    let mut m = m.clone();
    let p = m.positions.iter().map(|p| *p + by).collect();
    set_positions(&mut m, p);
    m
}
fn both(a: &Mesh, b: &Mesh) -> Mesh {
    let mut p: Vec<Vec3> = a.positions.to_vec();
    p.extend(&*b.positions);
    let f: Vec<Vec<u32>> = a.faces().map(|f| f.to_vec()).chain(b.faces().map(|f| f.iter().map(|v| v + a.vert_count() as u32).collect())).collect();
    Mesh::from_polygons(p, &f, &[]).unwrap()
}

fn edit(path: &str) {
    let cube = prim(json!({"shape": "cube"}));
    let grid = prim(json!({"shape": "grid", "x_subdivisions": 8, "y_subdivisions": 8}));
    let ball = prim(json!({"shape": "uv_sphere", "segments": 24, "rings": 12}));
    let cyl = prim(json!({"shape": "cylinder", "vertices": 24}));
    let torus = prim(json!({"shape": "torus", "major_segments": 32, "minor_segments": 12}));
    let top = |m: &Mesh| find(m, vec3(0.0, 0.0, 9.0));
    let pull = |pull, steps, scale| Extrude { pull, steps, scale };
    let ring: Vec<u32> = (0..64).filter(|f| { let c = grid.face_center(*f as usize).abs().max_element(); c > 0.3 && c < 0.7 }).collect();
    let cap: Vec<u32> = (0..ball.face_count() as u32).filter(|f| ball.face_center(*f as usize).z > 0.4).collect();
    let i = |thickness, depth| Inset { thickness, depth, boundary: true, even: true };
    let mut c: Vec<Mesh> = vec![];
    // extrude, inset
    c.push(extrude_region(&cube, &[top(&cube)], &[], &[], &pull(Pull::Normal(2.0), 4, 0.8)).unwrap().selected());
    c.push(extrude_region(&grid, &ring, &[], &[], &pull(Pull::Normal(0.4), 1, 1.0)).unwrap().selected());
    c.push(extrude_region(&ball, &cap, &[], &[], &pull(Pull::Even(0.3), 1, 1.0)).unwrap().selected());
    c.push(extrude_faces(&ball, &faces(&ball), &pull(Pull::Normal(0.15), 1, 0.6)).selected());
    c.push(extrude_region(&grid, &faces(&grid), &[], &[], &pull(Pull::Normal(0.3), 1, 1.0)).unwrap().selected());
    c.push(inset_region(&grid, &ring, &i(0.07, 0.1)).selected());
    c.push(inset_region(&ball, &cap, &i(0.12, -0.1)).selected());
    c.push(inset_faces(&cyl, &faces(&cyl), &i(0.05, -0.05)).selected());
    // cuts
    c.push(subdivide(&cube, &edges(&cube), &Subdivide { cuts: 4, smooth: 1.0, ..Default::default() }).selected());
    c.push(subdivide(&cyl, &edges(&cyl), &Subdivide { cuts: 1, ..Default::default() }).selected());
    c.push(subdivide(&grid, &grid.corner_edges[grid.face_range(27)].to_vec(), &Subdivide { cuts: 3, ..Default::default() }).selected());
    c.push(loop_cut(&cyl, { let t = Topo::new(&cyl); (0..cyl.edge_count() as u32).find(|e| t.edge_ring(*e).0.len() == 24).unwrap() }, 3, 0.5, 0.0).unwrap().selected());
    c.push(bisect(&torus, &all(&torus), Vec3::ZERO, vec3(0.3, 1.0, 0.4), Clear::Above, true).unwrap().selected());
    let circle: Vec<Vec3> = (0..20).map(|i| { let a = i as f32 / 20.0 * std::f32::consts::TAU; vec3(a.cos() * 0.6, -3.0, a.sin() * 0.6) }).collect();
    c.push(knife(&ball, None, &circle, Vec3::Y, true, false).unwrap().mesh);
    c.push(knife(&cube, None, &circle, Vec3::Y, true, true).unwrap().mesh);
    c.push(poke(&cyl, &faces(&cyl), 0.2).selected());
    // joining
    let two = both(&moved(&ball, vec3(0.0, 0.0, 1.6)), &moved(&cube, vec3(0.0, 0.0, -1.6)));
    let ends: Vec<u32> = (0..two.face_count() as u32).filter(|f| { let c = two.face_center(*f as usize); f < &(ball.face_count() as u32) && c.z < 1.0 || c.z > -0.61 && c.z < 0.0 }).collect();
    c.push(bridge(&two, &ends, &[], &Bridge { segments: 8, ..Default::default() }).unwrap().selected());
    let side = both(&moved(&cube, vec3(-2.0, 0.0, 0.0)), &moved(&cube, vec3(2.0, 0.0, 0.0)));
    c.push(bridge(&side, &[5, 11], &[], &Bridge { segments: 12, smooth: 1.0, twist: 0 }).unwrap().selected());
    let open = delete(&cyl, Delete::Faces, &[top(&cyl)]).mesh;
    c.push(fill(&open, &borders(&open), &[], &Fill::default()).unwrap().selected());
    let bowl = delete(&ball, Delete::Faces, &cap).mesh;
    c.push(fill(&bowl, &borders(&bowl), &[], &Fill { smooth: 1.0, method: FillMethod::Grid, ..Default::default() }).unwrap().selected());
    let profile = Mesh::from_polygons::<[u32; 3]>([(0.0, -1.0), (0.6, -1.0), (0.6, -0.9), (0.1, -0.8), (0.1, 0.0), (0.7, 0.4), (0.8, 1.0)].map(|(x, z)| vec3(x, 0.0, z)).to_vec(), &[], &(0..6).map(|i| [i, i + 1]).collect::<Vec<_>>()).unwrap();
    c.push(spin(&profile, &[], &(0..6).collect::<Vec<_>>(), &[], Vec3::ZERO, Vec3::Z, 6.3, 32).unwrap().mesh);
    c.push(spin(&prim(json!({"shape": "plane", "size": 0.8})), &[0], &[], &[], vec3(1.5, 0.0, 0.0), Vec3::Y, -4.0, 20).unwrap().selected());
    let half = knife(&cube, None, &[vec3(-2.0, 0.0, 0.8), vec3(-0.3, 0.0, -0.2), vec3(0.2, 0.0, 1.9)], Vec3::Y, false, false).unwrap().mesh;
    c.push(symmetrize(&half, 0, false, 1e-4).unwrap().selected());
    c.push(dissolve_limited(&prim(json!({"shape": "monkey"})), &faces(&prim(json!({"shape": "monkey"}))), 0.15).mesh);
    // shapes
    let bar = { let m = subdivide(&cube, &edges(&cube), &Subdivide { cuts: 15, ..Default::default() }).mesh; let p = m.positions.iter().map(|p| *p * vec3(0.3, 0.2, 1.0)).collect(); let mut m = m; set_positions(&mut m, p); m };
    let bend = |kind, amount| Bend { kind, amount, axis: Vec3::Z, towards: Vec3::X, center: None, seed: 3, size: 0.5 };
    for (kind, amount) in [(Deform2::Twist, 3.0), (Deform2::Bend, 2.0), (Deform2::Taper, -0.8), (Deform2::Shear, 0.6), (Deform2::ToSphere, 1.0)] {
        let mut m = bar.clone();
        let p = deform(&m, &m.positions, &vec![1.0; m.vert_count()], &bend(kind, amount));
        set_positions(&mut m, p);
        c.push(m);
    }
    let fine = prim(json!({"shape": "grid", "x_subdivisions": 40, "y_subdivisions": 40}));
    let mut m = fine.clone();
    let p = deform(&m, &m.positions, &vec![1.0; m.vert_count()], &bend(Deform2::Noise, 0.25));
    set_positions(&mut m, p);
    c.push(m.clone());
    let p = smooth_positions(&m, &m.positions, &vec![1.0; m.vert_count()], 0.5, 10, true, true);
    set_positions(&mut m, p);
    c.push(m);
    let mut m = fine.clone();
    let mid = (0..m.vert_count()).min_by(|a, b| m.positions[*a].length().total_cmp(&m.positions[*b].length())).unwrap();
    let on: Vec<bool> = (0..m.vert_count()).map(|v| v == mid).collect();
    let w = influence(&m, &on, &Proportional { radius: 0.8, falloff: Falloff::Smooth, connected: true });
    let p = m.positions.iter().zip(&w).map(|(p, w)| *p + Vec3::Z * 0.8 * *w).collect();
    set_positions(&mut m, p);
    c.push(m);
    for m in &c {
        m.validate().unwrap();
    }
    sheet(&c, 8, vec3(-0.6, 1.0, -0.7), path);
}
/// Left: the mesh with a checker texture (red shades: mirrored). Right: its layout, one colour per island.
fn uv_sheet(cells: &[Mesh], columns: usize, dir: Vec3, path: &str) {
    const CELL: usize = 340;
    let mut p = Picture::new(columns * CELL * 2, cells.len().div_ceil(columns) * CELL);
    let d = dir.normalize();
    let turn = look_rotation(d).inverse();
    for (i, m) in cells.iter().enumerate() {
        let (ox, oy) = (i % columns * CELL * 2, i / columns * CELL);
        let uv = active_uv(m);
        let t = Topo::new(m);
        let charts = Charts::of_layout(&t, &uv, None);
        let seen = Aabb::from_points(&m.positions.iter().map(|p| turn * *p).collect::<Vec<_>>());
        let k = 0.94 * CELL as f32 / seen.size().truncate().max_element().max(1e-6);
        let mut depth = vec![f32::NEG_INFINITY; CELL * CELL];
        let (tris, face) = m.triangulate();
        for (tri, f) in tris.iter().zip(&face) {
            let q = tri.map(|c| turn * m.positions[m.corner_verts[c as usize] as usize] - seen.center());
            let light = m.face_normal_raw(*f as usize).normalize_or(Vec3::Z).dot(vec3(0.4, -0.5, 0.75).normalize()) * 0.35 + 0.65;
            let s = q.map(|q| vec2(CELL as f32 * 0.5 + q.x * k, CELL as f32 * 0.5 - q.y * k));
            let u = tri.map(|c| uv[c as usize]);
            let mirrored = (u[1] - u[0]).perp_dot(u[2] - u[0]) < 0.0;
            raster(s, CELL, |x, y, w| {
                let z = q[0].z * w[0] + q[1].z * w[1] + q[2].z * w[2];
                if z > depth[y * CELL + x] {
                    depth[y * CELL + x] = z;
                    let c = u[0] * w[0] + u[1] * w[1] + u[2] * w[2];
                    let g = c * 16.0;
                    let dark = (g.x.floor() as i64 + g.y.floor() as i64).rem_euclid(2) == 0;
                    let tint = color::hsv_to_rgb([c.x.rem_euclid(1.0) * 0.8, 0.45, 1.0]);
                    let a = if dark { 0.35 } else { 0.95 } * light;
                    let rgb = if mirrored { [1.0, 0.1, 0.1] } else { tint };
                    p.rgb[(oy + y) * columns * CELL * 2 + ox + x] = rgb.map(|v| (v * a * 255.0) as u8);
                }
            });
        }
        // the layout
        let to = |u: Vec2| vec2(u.x * (CELL - 20) as f32 + 10.0, (1.0 - u.y) * (CELL - 20) as f32 + 10.0);
        let mut hits = vec![NONE; CELL * CELL];
        let mut put = |x: usize, y: usize, rgb: [u8; 3]| p.rgb[(oy + y) * columns * CELL * 2 + ox + CELL + x] = rgb;
        for y in 10..CELL - 10 { for x in 10..CELL - 10 { put(x, y, [20, 21, 25]); } }
        for (tri, f) in tris.iter().zip(&face) {
            let c = charts.of[*f as usize];
            let h = color::hsv_to_rgb([c as f32 * 0.381 % 1.0, 0.5, 0.75]).map(|v| (v * 255.0) as u8);
            raster(tri.map(|c| to(uv[c as usize])), CELL, |x, y, _| {
                let old = &mut hits[y * CELL + x];
                put(x, y, if *old != NONE && *old != *f { [255, 0, 0] } else { h });
                *old = *f;
            });
        }
        for f in 0..m.face_count() {
            let r = m.face_range(f);
            for c in r.clone() {
                let (a, b) = (to(uv[c]), to(uv[if c + 1 == r.end { r.start } else { c + 1 }]));
                let border = !t.edge_corners()[m.corner_edges[c] as usize].iter().any(|d| *d as usize != c && charts.point[*d as usize] == charts.point[t.next(c as u32) as usize]);
                let n = a.distance(b).ceil().clamp(1.0, 2000.0) as usize;
                for i in 0..=n {
                    let q = a.lerp(b, i as f32 / n as f32);
                    if q.x >= 0.0 && q.y >= 0.0 && (q.x as usize) < CELL && (q.y as usize) < CELL && (border || m.face_count() < 1500) {
                        put(q.x as usize, q.y as usize, if border { [255, 255, 255] } else { [70, 72, 80] });
                    }
                }
            }
        }
    }
    p.save(path).unwrap();
    println!("{path}");
}
fn raster(s: [Vec2; 3], size: usize, mut put: impl FnMut(usize, usize, [f32; 3])) {
    let a = (s[1] - s[0]).perp_dot(s[2] - s[0]);
    if a == 0.0 || !a.is_finite() {
        return;
    }
    let lo = s[0].min(s[1]).min(s[2]).max(Vec2::ZERO);
    let hi = s[0].max(s[1]).max(s[2]).min(Vec2::splat(size as f32 - 1.0));
    for y in lo.y as usize..=hi.y.max(0.0) as usize {
        for x in lo.x as usize..=hi.x.max(0.0) as usize {
            let q = vec2(x as f32 + 0.5, y as f32 + 0.5);
            let w = [(s[1] - q).perp_dot(s[2] - q) / a, (s[2] - q).perp_dot(s[0] - q) / a, (s[0] - q).perp_dot(s[1] - q) / a];
            if w.iter().all(|w| *w >= 0.0) && x < size && y < size {
                put(x, y, w);
            }
        }
    }
}
/// Seams found, laid flat, packed; says how good it is.
fn auto(name: &str, m: &Mesh, o: &AutoSeams) -> Mesh {
    let mut m = m.clone();
    let time = std::time::Instant::now();
    let t = Topo::new(&m);
    let cut = find_seams(&t, None, o, Vec3::ONE);
    let c = Charts::new(&t, None, |e, _, _| cut[e as usize]);
    let mut uv = active_uv(&m);
    let e = flatten(&t, &mut uv, &c, Keep::Lengths, Vec3::ONE);
    let t1 = time.elapsed();
    let p = pack(&t, &mut uv, None, &Pack::default());
    println!("{name:>14}: {} faces, {} islands, energy {e:.3}, stretch {:.3}, fill {:.2}, {:.0} + {:.0} ms", m.face_count(), p.islands, stretch(&m, &uv), p.fill, t1.as_secs_f64() * 1e3, (time.elapsed() - t1).as_secs_f64() * 1e3);
    set_uv(&mut m, None, uv);
    m
}
fn stretch(m: &Mesh, uv: &[Vec2]) -> f64 {
    let i = islands(&Topo::new(m), uv, None, Vec3::ONE);
    i.iter().map(|i| i.stretch * i.surface).sum::<f64>() / i.iter().map(|i| i.surface).sum::<f64>()
}
fn uv(path: &str) {
    let cube = prim(json!({"shape": "cube"}));
    let ball = prim(json!({"shape": "uv_sphere"}));
    let cyl = prim(json!({"shape": "cylinder"}));
    let torus = prim(json!({"shape": "torus"}));
    let monkey = prim(json!({"shape": "monkey"}));
    let cone = prim(json!({"shape": "cone"}));
    let ico = prim(json!({"shape": "ico_sphere", "subdivisions": 4}));
    let capsule = prim(json!({"shape": "capsule"}));
    let o = AutoSeams::default();
    let whole = AutoSeams { angle: 9.0, ..o };
    let smart = |m: &Mesh| { let mut m = m.clone(); let mut uv = active_uv(&m); let t = Topo::new(&m); let n = project_smart(&t, &mut uv, None, 66f32.to_radians(), Vec3::ONE); let p = pack(&t, &mut uv, None, &Pack::default()); println!("smart {n} islands, fill {:.2}, stretch {:.3}", p.fill, stretch(&m, &uv)); set_uv(&mut m, None, uv); m };
    let all = |m: &Mesh| faces(m);
    let with = |m: &Mesh, f: &dyn Fn(&Mesh, &mut [Vec2])| { let mut m = m.clone(); let mut uv = active_uv(&m); f(&m, &mut uv); set_uv(&mut m, None, uv); m };
    let extruded = extrude_region(&cube, &[find(&cube, vec3(0.0, 0.0, 9.0))], &[], &[], &Extrude { pull: Pull::Normal(2.0), steps: 4, scale: 0.8 }).unwrap().mesh;
    let c = vec![
        auto("cube", &cube, &o),
        auto("cube whole", &cube, &whole),
        auto("ball", &ball, &o),
        auto("cylinder", &cyl, &o),
        auto("cylinder whole", &cyl, &whole),
        auto("torus", &torus, &o),
        auto("monkey", &monkey, &o),
        auto("cone", &cone, &o),
        auto("ico", &ico, &o),
        auto("capsule", &capsule, &o),
        smart(&monkey),
        smart(&ball),
        smart(&extruded),
        with(&cube, &|m, uv| project_cube(m, uv, &all(m), Vec3::ZERO, 2.0)),
        with(&ball, &|m, uv| project_sphere(m, uv, &all(m), Vec3::ZERO, Vec3::Z)),
        with(&cyl, &|m, uv| project_cylinder(m, uv, &all(m), Vec3::ZERO, Vec3::Z, true)),
        with(&torus, &|m, uv| { let t = Topo::new(m); let n = follow_quads(&t, uv, 0, None, Follow::LengthAverage).unwrap().len(); println!("follow {n}"); pack(&t, uv, None, &Pack::default()); }),
        with(&monkey, &|m, uv| { project_faces(m, uv, &all(m), Vec3::ONE); pack(&Topo::new(m), uv, None, &Pack::default()); }),
    ];
    uv_sheet(&c, 3, vec3(-0.6, 1.0, -0.7), path);
}
/// Meshes with seams for another program to unwrap, and the numbers of what came back.
fn compare(write: bool, path: &str) {
    let o = AutoSeams::default();
    let shapes = [("ball", json!({"shape": "uv_sphere"})), ("cone", json!({"shape": "cone"})), ("torus", json!({"shape": "torus"})), ("capsule", json!({"shape": "capsule"})), ("ico", json!({"shape": "ico_sphere", "subdivisions": 4})), ("monkey", json!({"shape": "monkey"})), ("cylinder", json!({"shape": "cylinder"}))];
    if write {
        let mut out = serde_json::Map::new();
        for (n, p) in shapes {
            let m = prim(p);
            let cut = find_seams(&Topo::new(&m), None, &o, Vec3::ONE);
            let seams: Vec<_> = m.edges.iter().zip(&cut).filter(|c| *c.1).map(|c| c.0).collect();
            out.insert(n.into(), json!({"verts": m.positions.iter().map(|p| p.to_array()).collect::<Vec<_>>(), "faces": m.faces().collect::<Vec<_>>(), "seams": seams}));
        }
        std::fs::write(path, Value::from(out).to_string()).unwrap();
        return;
    }
    let back: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<[f32; 2]>>> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for (n, p) in shapes {
        let m = prim(p);
        let t = Topo::new(&m);
        let cut = find_seams(&t, None, &o, Vec3::ONE);
        let say = |who: &str, uv: &[Vec2]| {
            let i = islands(&t, uv, None, Vec3::ONE);
            println!("{n:>9} {who:<14} {:>4} islands  stretch {:.3}  fill {:.3}  flipped {}", i.len(), stretch(&m, uv), i.iter().map(|i| i.area).sum::<f64>(), i.iter().map(|i| i.flipped).sum::<usize>());
        };
        for (who, uv) in &back[n] {
            say(who, &uv.iter().map(|u| Vec2::from(*u)).collect::<Vec<_>>());
        }
        let mut uv = active_uv(&m);
        for (who, keep) in [("GENGA lengths", Keep::Lengths), ("GENGA angles", Keep::Angles)] {
            flatten(&t, &mut uv, &Charts::new(&t, None, |e, _, _| cut[e as usize]), keep, Vec3::ONE);
            pack(&t, &mut uv, None, &Pack::default());
            say(who, &uv);
        }
        project_smart(&t, &mut uv, None, 66f32.to_radians(), Vec3::ONE);
        pack(&t, &mut uv, None, &Pack::default());
        say("GENGA smart", &uv);
    }
}
fn sculpt(path: &str) {
    let ball = prim(json!({"shape": "ico_sphere", "subdivisions": 7}));
    let front: Vec<(Vec3, f32)> = (0..=24).map(|i| { let a = (i as f32 / 24.0 - 0.5) * 1.6; (vec3(a.sin() * 0.9, -a.cos(), 0.25 + 0.2 * (a * 4.0).sin()).normalize(), 1.0) }).collect();
    let base = Brush { radius: 0.3, strength: 1.0, ..Default::default() };
    let mut c = vec![];
    let mut show = |b: Brush, points: &[(Vec3, f32)], start: Option<&Mesh>| {
        let mut m = start.unwrap_or(&ball).clone();
        let mut s = Sculptor::new(&m, None);
        s.stroke(b, points);
        s.write(&mut m, None);
        m.validate().unwrap();
        c.push(m);
    };
    for kind in [Kind::Draw, Kind::Clay, Kind::ClayStrips, Kind::Inflate, Kind::Crease, Kind::Layer, Kind::Flatten, Kind::Nudge] {
        show(Brush { kind, ..base }, &front, None);
    }
    show(Brush { kind: Kind::Draw, invert: true, ..base }, &front, None);
    show(Brush { kind: Kind::Crease, invert: true, ..base }, &front, None);
    let pull = |to: Vec3| -> Vec<(Vec3, f32)> { let a = vec3(0.4, -0.8, 0.45).normalize(); (0..=20).map(|i| (a.lerp(to, i as f32 / 20.0), 1.0)).collect() };
    show(Brush { kind: Kind::Grab, radius: 0.5, ..base }, &pull(vec3(0.7, -1.4, 0.9)), None);
    show(Brush { kind: Kind::SnakeHook, radius: 0.35, symmetry: [true, false, false], ..base }, &pull(vec3(1.2, -1.2, 1.4)), None);
    // on something rough
    let mut rough = ball.clone();
    let p = deform(&rough, &rough.positions, &vec![1.0; rough.vert_count()], &Bend { kind: Deform2::Noise, amount: 0.12, axis: Vec3::Z, towards: Vec3::X, center: None, seed: 2, size: 0.15 });
    set_positions(&mut rough, p);
    for kind in [Kind::Smooth, Kind::Flatten, Kind::Fill, Kind::Scrape] {
        show(Brush { kind, radius: 0.35, ..base }, &front, Some(&rough));
    }
    sheet(&c, 4, vec3(-0.35, 1.0, -0.35), path);
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let _ = (set_elements, set_selection);
    match a[0].as_str() {
        "edit" => edit(&a[1]),
        "uv" => uv(&a[1]),
        "uv-write" => compare(true, &a[1]),
        "uv-read" => compare(false, &a[1]),
        "sculpt" => sculpt(&a[1]),
        "dense" => {
            let o = AutoSeams::default();
            let monkey = prim(json!({"shape": "monkey"}));
            auto("dense torus", &prim(json!({"shape": "torus", "major_segments": 400, "minor_segments": 250})), &o);
            auto("dense monkey", &subdivide(&monkey, &edges(&monkey), &Subdivide { cuts: 4, smooth: 1.0, ..Default::default() }).mesh, &o);
        }
        x => panic!("no sheet {x}"),
    }
}
