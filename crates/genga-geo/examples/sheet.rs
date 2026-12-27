//! Pictures of what this crate makes: cargo run -p genga-geo --example sheet -- text out.png
use genga_core::*;
use genga_geo::modifiers;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};

type Cell = (Mesh, bool);

/// One picture per cell, each framed on its own.
fn show(cells: Vec<Cell>, columns: usize, dir: Vec3, path: &str) {
    let rows = cells.len().div_ceil(columns);
    let (cw, ch) = (1800 / columns, 1800 / columns * 3 / 4);
    let mut p = preview::Picture::new(cw * columns, ch * rows);
    let dir = dir.normalize();
    let right = dir.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
    let look = Mat3::from_cols(right, right.cross(dir), -dir).transpose();
    for (i, (mesh, edges)) in cells.iter().enumerate() {
        let (lo, hi) = mesh.positions.iter().map(|p| look * *p).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |a, p| (a.0.min(p), a.1.max(p)));
        if lo.x > hi.x {
            continue;
        }
        let (mid, size) = ((lo + hi) * 0.5, (hi - lo).max(Vec3::splat(1e-5)));
        let half = (size.x / cw as f32).max(size.y / ch as f32) * 0.54;
        // to -1..1 across and 0..1 away from the eye
        let scale = vec3(1.0 / (half * cw as f32), 1.0 / (half * ch as f32), -0.8 / size.z);
        let project = Affine3A::from_translation(vec3(0.0, 0.0, 0.5)) * Affine3A::from_scale(scale) * Affine3A::from_translation(-mid) * Affine3A::from_mat3(look);
        let item = [preview::Item { mesh, transform: Affine3A::IDENTITY, color: [0.5, 0.55, 0.62], edges: *edges }];
        p.draw(&item, &Mat4::from(project), dir, [i % columns * cw, i / columns * ch, cw, ch]);
    }
    p.save(path).unwrap();
}
fn text(t: TextData) -> Mesh {
    let (m, warnings) = genga_geo::text::to_mesh_with_warnings(&t).unwrap();
    warnings.iter().for_each(|w| println!("{w}"));
    m.validate().unwrap();
    m
}
fn prim(name: &str) -> Mesh {
    Primitive::from_name(name).unwrap().build()
}
#[derive(Default)]
struct Scene(HashMap<String, (Affine3A, Arc<Mesh>)>, Option<Arc<Curve>>, IndexMap<String, Affine3A>);
impl genga_geo::Resolver for Scene {
    fn matrix_world(&self, o: &str) -> Option<Affine3A> { self.0.get(o).map(|x| x.0) }
    fn mesh(&self, o: &str) -> Option<Arc<Mesh>> { Some(self.0.get(o)?.1.clone()) }
    fn curve(&self, _: &str) -> Option<Arc<Curve>> { self.1.clone() }
    fn skin_matrices(&self, _: &str) -> Option<Arc<IndexMap<String, Affine3A>>> { Some(Arc::new(self.2.clone())) }
    fn image(&self, _: &str) -> Option<Arc<Image>> { None }
    fn collection_objects(&self, _: &str) -> Vec<String> { vec![] }
}
/// Apply a stack of modifiers written like in the operators, angles in radians.
fn stack(m: &Mesh, list: Value, scene: &Scene) -> Mesh {
    let mut m = Arc::new(m.clone());
    for k in list.as_array().unwrap() {
        let kind: ModifierKind = serde_json::from_value(k.clone()).unwrap_or_else(|e| panic!("! {k}: {e}"));
        let c = modifiers::ModifierContext { frame: 30.0, fps: 24.0, render: false, matrix_world: Affine3A::IDENTITY, scene };
        m = modifiers::apply(&m, &Modifier::new(kind), &c).unwrap_or_else(|e| panic!("! {k}: {e}")).mesh;
        m.validate().unwrap_or_else(|e| panic!("! {k}: {e}"));
    }
    m.as_ref().clone()
}
fn shape(name: &str, v: &Value) -> Vec<Spline> {
    genga_geo::curve::shapes::shape(name, v.as_object().unwrap()).unwrap()
}
/// An open vase.
fn bowl_of(outline: &Mesh) -> Mesh {
    stack(outline, json!([{"type": "SCREW", "steps": 20, "use_merge_vertices": true}]), &Scene::default())
}
/// An outline drawn upright and pulled `h` deep.
fn prism(outline: &[(f32, f32)], h: f32) -> Mesh {
    let n = outline.len() as u32;
    let pos = [0.0, h].iter().flat_map(|z| outline.iter().map(move |p| vec3(p.0, p.1, *z))).collect();
    let mut faces: Vec<Vec<u32>> = vec![(0..n).rev().collect(), (n..2 * n).collect()];
    faces.extend((0..n).map(|i| vec![i, (i + 1) % n, (i + 1) % n + n, i + n]));
    Mesh::from_polygons(pos, &faces, &[]).unwrap()
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.get(1).map_or("sheet.png", |s| s);
    let t = |body: &str| TextData { body: body.into(), extrude: 0.1, ..Default::default() };
    match args[0].as_str() {
        "text" => show(
            vec![
                (text(TextData { bevel_depth: 0.02, bevel_resolution: 3, ..t("Genga") }), false),
                (text(TextData { bevel_depth: 0.03, bevel_resolution: 1, bold: true, ..t("AWM&") }), true),
                (text(TextData { bevel_depth: 0.02, bevel_resolution: 2, font: Some("Times New Roman".into()), ..t("Serif Qg") }), false),
                (text(t("नमस्ते")), false),
                (text(t("مرحبا")), false),
                (text(t("日本語 한글")), false),
                (text(TextData { width: 6.0, align_x: AlignX::Center, extrude: 0.05, ..t("Wrapped text that is centred in a box of six metres, AVATAR To Ty") }), false),
                (text(TextData { italic: true, bold: true, bevel_depth: 0.015, ..t("Slanted 50%") }), false),
                (text(TextData { font: Some("Impact".into()), bevel_depth: 0.04, bevel_resolution: 4, ..t("SALE 8@") }), true),
            ],
            3,
            vec3(0.0, 0.35, -1.0),
            path,
        ),
        "bevel" => {
            let none = Scene::default();
            let b = |m: &Mesh, width: f32, segments: u32, profile: f32| stack(m, json!([{"type": "BEVEL", "width": width, "segments": segments, "profile": profile}]), &none);
            let l = prism(&[(0., 0.), (2., 0.), (2., 1.), (1., 1.), (1., 2.), (0., 2.)], 1.0);
            let star: Vec<(f32, f32)> = (0..10).map(|i| { let a = i as f32 * 0.6283185; let r = if i % 2 == 0 { 1.0 } else { 0.45 }; (r * a.cos(), r * a.sin()) }).collect();
            let star = prism(&star, 0.4);
            // steps with an inner corner where one edge goes in and two go out
            let mut steps = prim("cube");
            let hole = Affine3A::from_translation(vec3(1.0, -1.0, 1.0));
            steps = genga_geo::boolean::boolean(&steps, &[(&prim("cube"), hole)], BooleanOp::Difference).unwrap();
            let letters = text(TextData { extrude: 0.15, ..t("Rg") });
            let letters = stack(&letters, json!([{"type": "WELD"}, {"type": "DECIMATE", "decimate_type": "DISSOLVE", "angle_limit": 0.02}]), &none);
            let monkey = prim("monkey");
            show(
                vec![
                    (b(&prim("cube"), 0.3, 1, 0.5), true), (b(&prim("cube"), 0.3, 2, 0.5), true), (b(&prim("cube"), 0.5, 6, 0.5), true), (b(&prim("cube"), 9.0, 8, 0.5), true),
                    (b(&prim("cube"), 0.5, 6, 0.8), true), (b(&prim("cube"), 0.5, 6, 0.2), true), (b(&prim("cube"), 0.5, 4, 1.0), true), (b(&prim("cylinder"), 0.2, 4, 0.5), true),
                    (b(&l, 0.15, 1, 0.5), true), (b(&l, 0.15, 4, 0.5), true), (b(&star, 0.06, 3, 0.5), true), (b(&steps, 0.2, 4, 0.5), true),
                    (b(&prim("cone"), 0.15, 4, 0.5), true), (b(&prim("ico_sphere"), 0.1, 3, 0.5), true), (b(&letters, 0.012, 3, 0.5), true), (b(&monkey, 0.02, 2, 0.5), true),
                ],
                4,
                vec3(-0.6, 1.0, -0.8),
                path,
            )
        }
        "boolean" => {
            use BooleanOp::*;
            let b = |a: &Mesh, with: &[(&Mesh, Affine3A)], op| { let m = genga_geo::boolean::boolean(a, with, op).unwrap(); m.validate().unwrap(); m };
            let at = |x: f32, y: f32, z: f32| Affine3A::from_translation(vec3(x, y, z));
            let (cube, ball) = (prim("cube"), Primitive::UvSphere { segments: 32, rings: 16, radius: 1.25 }.build());
            let rod = |axis: Vec3| Affine3A::from_quat(Quat::from_rotation_arc(Vec3::Z, axis));
            let rods = Primitive::Cylinder { vertices: 32, radius: 0.6, depth: 3.0, caps: true }.build();
            let round = b(&cube, &[(&ball, Affine3A::IDENTITY)], Intersect);
            let classic = b(&round, &[(&rods, rod(Vec3::X)), (&rods, rod(Vec3::Y)), (&rods, rod(Vec3::Z))], Difference);
            let plate = genga_geo::transformed(&cube, &Affine3A::from_scale(vec3(1.5, 1.0, 0.12)));
            let letters = text(TextData { extrude: 0.3, size: 1.1, align_x: AlignX::Center, align_y: AlignY::Center, ..t("Genga") });
            let monkey = prim("monkey");
            let grid = Primitive::Grid { x_subdivisions: 12, y_subdivisions: 12, size: 3.0 }.build();
            let hills = genga_geo::transformed(&stack(&grid, json!([{"type": "WAVE", "height": 0.3, "width": 0.8, "speed": 0.1}]), &Scene::default()), &Affine3A::IDENTITY);
            let steps = b(&cube, &[(&cube, at(1.0, -1.0, 1.0))], Difference);
            let bevelled = stack(&steps, json!([{"type": "BEVEL", "width": 0.15, "segments": 4}]), &Scene::default());
            let mut smooth = ball.clone();
            smooth.set_smooth(true);
            let holes: Vec<(&Mesh, Affine3A)> = (0..15).map(|i| (&rods, Affine3A::from_scale_rotation_translation(Vec3::splat(0.25), Quat::IDENTITY, vec3((i % 5) as f32 * 0.5 - 1.0, (i / 5) as f32 * 0.6 - 0.6, 0.0)))).collect();
            show(
                vec![
                    (classic, true), (b(&cube, &[(&ball, at(0.6, -0.6, 0.6))], Difference), true), (b(&smooth, &[(&cube, at(-0.9, -0.9, 0.9))], Difference), false), (b(&cube, &[(&cube, at(1.0, -0.5, 0.5))], Union), true),
                    (b(&plate, &[(&letters, Affine3A::IDENTITY)], Difference), true), (b(&plate, &holes, Difference), true), (steps, true), (bevelled, true),
                    (b(&monkey, &[(&cube, at(-1.0, 0.0, 0.8))], Difference), true), (b(&hills, &[(&rods, Affine3A::IDENTITY)], Difference), true), (b(&cube, &[(&hills, at(0.0, 0.0, 0.2))], Intersect), true), (b(&monkey, &[(&grid, Affine3A::from_rotation_y(1.2))], Difference), true),
                ],
                4,
                vec3(0.6, 1.0, -0.8),
                path,
            )
        }
        "skin" => {
            let wires = |p: &[[f32; 3]], e: &[[u32; 2]], r: &[f32]| {
                let mut m = Mesh::from_polygons(p.iter().map(|p| Vec3::from(*p)).collect(), &[] as &[Vec<u32>], e).unwrap();
                if !r.is_empty() {
                    m.attributes.push(Attribute { name: "skin_radius".into(), domain: Domain::Point, data: AttributeData::Float(r.to_vec().into()) });
                }
                m
            };
            let star = |n: u32| (1..=n).map(|i| [0, i]).collect::<Vec<_>>();
            let y = wires(&[[0., 0., 0.], [0., 0., 1.], [1., 0., 2.], [-1., 0., 2.]], &[[0, 1], [1, 2], [1, 3]], &[]);
            let cross = wires(&[[0., 0., 0.], [1., 0., 0.], [-1., 0., 0.], [0., 1., 0.], [0., -1., 0.], [0., 0., 1.], [0., 0., -1.]], &star(6), &[]);
            let t = wires(&[[0., 0., 0.], [0., 0., 1.], [1., 0., 1.], [-1., 0., 1.]], &[[0, 1], [1, 2], [1, 3]], &[]);
            let fan = wires(&[[0., 0., 0.], [-0.8, 0., 1.], [-0.3, 0.2, 1.2], [0.3, -0.2, 1.2], [0.8, 0., 1.]], &star(4), &[0.15, 0.08, 0.08, 0.08, 0.08]);
            let man = wires(
                &[[0., 0., 1.0], [0., 0., 1.35], [0., 0., 1.6], [0., 0., 1.78], [0., 0., 1.95], [0.25, 0., 1.55], [0.55, 0.05, 1.3], [0.8, -0.05, 1.15], [-0.25, 0., 1.55], [-0.55, 0.05, 1.3], [-0.8, -0.05, 1.15], [0.15, 0., 0.9], [0.2, -0.03, 0.5], [0.22, 0.03, 0.08], [0.23, -0.15, 0.03], [-0.15, 0., 0.9], [-0.2, -0.03, 0.5], [-0.22, 0.03, 0.08], [-0.23, -0.15, 0.03]],
                &[[0, 1], [1, 2], [2, 3], [3, 4], [2, 5], [5, 6], [6, 7], [2, 8], [8, 9], [9, 10], [0, 11], [11, 12], [12, 13], [13, 14], [0, 15], [15, 16], [16, 17], [17, 18]],
                &[0.14, 0.15, 0.1, 0.07, 0.13, 0.08, 0.06, 0.05, 0.08, 0.06, 0.05, 0.1, 0.08, 0.055, 0.04, 0.1, 0.08, 0.055, 0.04],
            );
            let loops = wires(&(0..12).map(|i| { let a = i as f32 * 0.5235988; [a.cos(), a.sin(), (a * 3.0).cos() * 0.4] }).collect::<Vec<_>>(), &(0..12).map(|i| [i, (i + 1) % 12]).collect::<Vec<_>>(), &[]);
            let ball = Primitive::IcoSphere { subdivisions: 1, radius: 1.0 }.build();
            let s = |m: &Mesh, r: f32, k: f32, level: u32| stack(m, json!([{"type": "SKIN", "radius": r, "branch_smoothing": k}, {"type": "SUBSURF", "levels": level}]), &Scene::default());
            show(
                vec![
                    (s(&y, 0.25, 0.0, 0), true), (s(&t, 0.25, 0.0, 0), true), (s(&cross, 0.25, 0.0, 0), true), (s(&fan, 0.1, 0.0, 0), true),
                    (s(&y, 0.25, 0.0, 2), true), (s(&t, 0.25, 0.6, 2), true), (s(&cross, 0.25, 0.0, 2), true), (s(&fan, 0.1, 0.0, 2), true),
                    (s(&man, 0.1, 0.0, 0), true), (s(&man, 0.1, 0.0, 2), true), (s(&loops, 0.12, 0.0, 1), true), (s(&ball, 0.06, 0.0, 1), true),
                ],
                4,
                vec3(0.5, 1.0, -0.4),
                path,
            )
        }
        "ocean" => {
            let o = |v: Value| { let mut v = v; v["type"] = "OCEAN".into(); stack(&prim("plane"), json!([v]), &Scene::default()) };
            show(
                vec![
                    (o(json!({"resolution": 12, "time": 1.0})), false), (o(json!({"resolution": 12, "time": 1.0, "choppiness": 0.0})), false),
                    (o(json!({"resolution": 12, "time": 4.0, "wave_scale": 2.0, "seed": 3})), false), (o(json!({"resolution": 14, "wind_velocity": 6.0, "wave_scale": 0.5})), false),
                    (o(json!({"resolution": 14, "spatial_size": 200.0, "wave_scale": 5.0, "choppiness": 1.5})), false), (o(json!({"resolution": 7})), true),
                ],
                2,
                vec3(0.5, 1.0, -0.35),
                path,
            )
        }
        "modifiers" => {
            let at = |x: f32, y: f32, z: f32| Affine3A::from_translation(vec3(x, y, z));
            let ball = Primitive::UvSphere { segments: 24, rings: 12, radius: 1.0 }.build();
            let way = Curve { splines: shape("arc", &json!({"radius": 2, "angle": 200})), ..Default::default() };
            let mut scene = Scene::default();
            for (n, t, m) in [("ball", at(0.8, -0.8, 0.8), ball.clone()), ("ground", at(0.0, 0.0, 0.0), ball.clone()), ("way", Affine3A::IDENTITY, prim("cube")), ("rig", Affine3A::IDENTITY, prim("cube"))] {
                scene.0.insert(n.into(), (t, Arc::new(m)));
            }
            scene.1 = Some(Arc::new(way));
            scene.2 = [("low".to_string(), Affine3A::IDENTITY), ("high".into(), Affine3A::from_rotation_y(1.2))].into_iter().collect();
            let d = |m: &Mesh, v: Value| stack(m, json!([v]), &scene);
            let (cube, monkey) = (prim("cube"), prim("monkey"));
            let grid = Primitive::Grid { x_subdivisions: 40, y_subdivisions: 40, size: 4.0 }.build();
            let post = stack(&genga_geo::transformed(&cube, &Affine3A::from_scale(vec3(0.3, 0.3, 1.5))), json!([{"type": "SUBSURF", "levels": 4, "subdivision_type": "SIMPLE"}]), &scene);
            let mut limb = post.clone();
            limb.vertex_groups = vec!["low".into(), "high".into()];
            limb.deform = Deform::from_rows(&limb.positions.iter().map(|p| { let w = (p.z * 1.5 + 0.5).clamp(0.0, 1.0); vec![VertWeight { group: 0, weight: 1.0 - w }, VertWeight { group: 1, weight: w }] }).collect::<Vec<_>>());
            let bowl = Mesh::from_polygons([(0.0, 0.0), (0.6, 0.0), (0.9, 0.5), (0.7, 1.1), (0.8, 1.4)].map(|(x, z)| vec3(x, 0.0, z)).to_vec(), &[] as &[Vec<u32>], &[[0, 1], [1, 2], [2, 3], [3, 4]]).unwrap();
            let sheet = Primitive::Grid { x_subdivisions: 30, y_subdivisions: 30, size: 1.6 }.build();
            let over = genga_geo::transformed(&sheet, &at(0.0, 0.0, 1.6));
            let copies = {
                let c = modifiers::ModifierContext { frame: 1.0, fps: 24.0, render: false, matrix_world: Affine3A::IDENTITY, scene: &scene };
                let kind = serde_json::from_value(json!({"type": "SCATTER", "object": "x", "count": 300, "distance_min": 0.12, "scale_min": 0.5})).unwrap();
                let out = modifiers::apply(&Arc::new(ball.clone()), &Modifier::new(kind), &c).unwrap();
                let cone = Primitive::Cone { vertices: 8, radius1: 0.05, radius2: 0.0, depth: 0.2 }.build();
                let part = |m, t| genga_geo::join::Part { mesh: m, transform: t, materials: None };
                let list: Vec<_> = out.instances.iter().map(|i| part(&cone, i.1 * at(0.0, 0.0, 0.1))).chain([part(&out.mesh, Affine3A::IDENTITY)]).collect();
                genga_geo::join::join(&list)
            };
            let y = Mesh::from_polygons([[0., 0., 0.], [0., 0., 1.], [1., 0., 2.], [-1., 0., 2.]].map(Vec3::from).to_vec(), &[] as &[Vec<u32>], &[[0, 1], [1, 2], [1, 3]]).unwrap();
            let mut half = monkey.clone();
            half.positions.make_mut().iter_mut().for_each(|p| p.x += 0.35);
            let cells = vec![
                (d(&monkey, json!({"type": "SUBSURF", "levels": 1})), true),
                (d(&half, json!({"type": "MIRROR", "use_bisect_axis": [true, false, false]})), true),
                (d(&cube, json!({"type": "ARRAY", "count": 4, "relative_offset_displace": [1.2, 0.0, 0.3]})), true),
                (d(&bowl_of(&bowl), json!({"type": "SOLIDIFY", "thickness": 0.1, "use_even_offset": true})), true),
                (d(&cube, json!({"type": "BEVEL", "width": 0.3, "segments": 4})), true),
                (d(&cube, json!({"type": "BOOLEAN", "object": "ball"})), true),
                (d(&stack(&monkey, json!([{"type": "SUBSURF", "levels": 2}]), &scene), json!({"type": "DECIMATE", "ratio": 0.05})), true),
                (d(&monkey, json!({"type": "REMESH", "voxel_size": 0.08})), true),
                (d(&monkey, json!({"type": "TRIANGULATE"})), true),
                (d(&ball, json!({"type": "WELD", "merge_threshold": 0.3})), true),
                (d(&monkey, json!({"type": "WIREFRAME", "thickness": 0.03})), false),
                (d(&bowl, json!({"type": "SCREW", "steps": 24})), true),
                (d(&y, json!({"type": "SKIN", "radius": 0.25})), true),
                (d(&monkey, json!({"type": "BUILD", "frame_duration": 50.0})), true),
                (d(&limb, json!({"type": "MASK", "vertex_group": "high"})), true),
                (d(&stack(&cube, json!([{"type": "EDGE_SPLIT"}]), &scene), json!({"type": "SOLIDIFY", "thickness": 0.3, "offset": 1.0})), true),
                (copies, false),
                (d(&limb, json!({"type": "ARMATURE", "object": "rig"})), true),
                (d(&grid, json!({"type": "DISPLACE", "strength": 0.9, "texture": {"type": "CLOUDS", "noise_scale": 1.0}})), true),
                (d(&post, json!({"type": "SIMPLE_DEFORM", "deform_method": "TWIST", "deform_axis": "Z", "angle": 3.0})), true),
                (d(&monkey, json!({"type": "SMOOTH", "factor": 0.8, "iterations": 10})), true),
                (d(&stack(&cube, json!([{"type": "SUBSURF", "levels": 3, "subdivision_type": "SIMPLE"}]), &scene), json!({"type": "CAST", "factor": 0.7})), true),
                (d(&grid, json!({"type": "WAVE", "height": 0.4, "width": 1.0, "speed": 0.05})), true),
                (d(&over, json!({"type": "SHRINKWRAP", "target": "ground", "offset": 0.05})), true),
                (d(&genga_geo::transformed(&post, &Affine3A::from_rotation_y(1.5707964)), json!({"type": "CURVE", "object": "way"})), true),
                (d(&cube, json!({"type": "OCEAN", "resolution": 9})), false),
            ];
            show(cells, 6, vec3(-0.5, 1.0, -0.6), path)
        }
        "curves" => {
            let flat = |name: &str, v: Value| genga_geo::curve::to_mesh(&Curve { dimensions: CurveDimensions::TwoD, splines: shape(name, &v), extrude: 0.1, bevel_depth: 0.04, bevel_resolution: 3, ..Default::default() }, None, None);
            let pipe = |splines: Vec<Spline>, r: f32| genga_geo::curve::to_mesh(&Curve { splines, bevel_depth: r, use_fill_caps: true, ..Default::default() }, None, None);
            let through = |p: &[[f32; 3]]| vec![Spline { points: p.iter().map(|p| CurvePoint { co: Vec3::from(*p), ..Default::default() }).collect(), ..Default::default() }];
            let zero = json!({});
            let icon = "M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z";
            let gauge = "M12 2a10 10 0 100 20 10 10 0 000-20zm0 4a6 6 0 11-.001 12.001A6 6 0 0112 6zm-1 2v5l4 2 1-2-3-1.500V8z";
            let svg = |d: &str| genga_geo::curve::to_mesh(&Curve { dimensions: CurveDimensions::TwoD, splines: genga_geo::curve::svg::path(d).unwrap(), extrude: 1.0, bevel_depth: 0.2, bevel_resolution: 2, ..Default::default() }, None, None);
            let rail = Curve { splines: shape("star", &json!({"radius": 0.25, "inner": 0.15})), dimensions: CurveDimensions::TwoD, ..Default::default() };
            let horn = Curve { splines: through(&[[0.0, 1.0, 0.0], [1.0, 0.7, 0.0], [2.0, 0.0, 0.0]]), ..Default::default() };
            let wild = through(&[[0.0, 0.0, 0.0], [1.0, 0.5, 0.5], [2.0, -0.5, 1.0], [3.0, 0.0, 0.0], [2.0, 1.0, -0.5]]);
            show(
                vec![
                    (flat("ring", zero.clone()), true), (flat("star", zero.clone()), true), (flat("gear", zero.clone()), true), (flat("heart", zero.clone()), true),
                    (flat("arrow", zero.clone()), true), (flat("pie", json!({"angle": 280, "inner": 0.5})), true), (flat("rectangle", json!({"corner": 0.3})), true), (flat("polygon", zero.clone()), true),
                    (pipe(shape("helix", &zero), 0.1), false), (pipe(shape("spiral", &zero), 0.06), false), (pipe(shape("wave", &zero), 0.08), false), (pipe(wild.clone(), 0.15), true),
                    (svg(icon), true), (svg(gauge), true), (genga_geo::curve::to_mesh(&Curve { splines: wild, use_fill_caps: true, ..Default::default() }, Some(&rail), None), true), (genga_geo::curve::to_mesh(&Curve { splines: shape("spiral", &json!({"turns": 1.5, "height": 1.0})), bevel_depth: 0.25, use_fill_caps: true, ..Default::default() }, None, Some(&horn)), true),
                ],
                4,
                vec3(0.3, 0.8, -1.0),
                path,
            )
        }
        // results of the other program: sheet -- cases out.png cases.json name...
        "cases" => {
            let cases: Value = std::fs::read_to_string(&args[2]).unwrap().parse().unwrap();
            let raw = |v: &Value| {
                let p: Vec<[f32; 3]> = serde_json::from_value(v["verts"].clone()).unwrap();
                let f: Vec<Vec<u32>> = serde_json::from_value(v["faces"].clone()).unwrap();
                let e: Vec<[u32; 2]> = serde_json::from_value(v["edges"].clone()).unwrap();
                Mesh::from_polygons(p.into_iter().map(Vec3::from).collect(), &f, &e).unwrap()
            };
            let mut cells = vec![];
            for c in cases.as_array().unwrap().iter().filter(|c| args[3..].iter().any(|a| c["name"] == a.as_str())) {
                cells.push((stack(&raw(&c["mesh"]), c["modifiers"].clone(), &Scene::default()), true));
                cells.push((raw(&c["result"]), true));
            }
            show(cells, 2, vec3(-0.6, 1.0, -0.4), path)
        }
        x => panic!("no sheet called {x}"),
    }
}
