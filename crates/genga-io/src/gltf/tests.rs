use super::{write::*, *};
use genga_eval::Evaluator;

fn folder(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("genga-gltf-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn save(dir: &Path, name: &str, mut json: Value, bin: Bin) -> std::path::PathBuf {
    json["asset"] = json!({"version": "2.0"});
    if !bin.accessors.is_empty() {
        (json["accessors"], json["bufferViews"]) = (json!(bin.accessors), json!(bin.views));
    }
    let p = dir.join(name);
    std::fs::write(&p, glb(json, bin.data).unwrap()).unwrap();
    p
}
fn open(p: &Path) -> Imported {
    let r = crate::import(p, &ImportOptions::default()).unwrap();
    r.doc.meshes.values().for_each(|m| m.validate().unwrap());
    r
}
fn near(a: Vec3, b: Vec3, e: f32) {
    assert!(a.abs_diff_eq(b, e), "{a} is not {b}");
}

#[test]
fn every_interpolation() {
    let d = folder("keys");
    let mut b = Bin::default();
    let t = b.times(&[0.0, 0.5, 1.0]);
    let v = b.floats(&[[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 2.0, 0.0]], None, false);
    // in, value, out for each key
    let c = b.floats(&[[0.0f32; 3], [0.0; 3], [4.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0], [0.0; 3], [1.0, 2.0, 0.0], [0.0; 3]], None, false);
    let q = b.floats(&[[0.0f32, 0.0, 0.0, 1.0], [0.0, 0.707_106_8, 0.0, 0.707_106_8], [0.0, 1.0, 0.0, 0.0]], None, false);
    let j = json!({
        "nodes": [{"name": "Step"}, {"name": "Line"}, {"name": "Curve"}, {"name": "Turn"}], "scenes": [{"nodes": [0, 1, 2, 3]}],
        "animations": [{"name": "Move", "samplers": [{"input": t, "output": v, "interpolation": "STEP"}, {"input": t, "output": v}, {"input": t, "output": c, "interpolation": "CUBICSPLINE"}, {"input": t, "output": q}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}, {"sampler": 1, "target": {"node": 1, "path": "translation"}}, {"sampler": 2, "target": {"node": 2, "path": "translation"}}, {"sampler": 3, "target": {"node": 3, "path": "rotation"}}]}],
    });
    let p = save(&d, "a.glb", j, b);
    let r = open(&p);
    let s = Evaluator::new().range(&r.doc, &["Step", "Line", "Curve", "Turn"], &[1.0, 7.0, 13.0, 19.0, 25.0]).unwrap();
    let at = |o: usize, f: usize| Vec3::from(s[o][f].matrix_world.translation);
    near(at(0, 1), Vec3::ZERO, 1e-6);
    near(at(0, 3), Vec3::X, 1e-6);
    near(at(1, 1), vec3(0.5, 0.0, 0.0), 1e-6);
    near(at(1, 3), vec3(1.0, 0.0, 1.0), 1e-6);
    // the Hermite formula of the specification at the middle of both halves
    let hermite = |a: Vec3, m: Vec3, b: Vec3, n: Vec3| (a + b) * 0.5 + (m - n) * 0.5 * 0.125;
    let k = [Vec3::ZERO, Vec3::X, vec3(1.0, 2.0, 0.0)];
    let want = |v: Vec3| vec3(v.x, -v.z, v.y);
    near(at(2, 1), want(hermite(k[0], vec3(4.0, 0.0, 0.0), k[1], vec3(0.0, 1.0, 0.0))), 1e-5);
    near(at(2, 3), want(hermite(k[1], vec3(0.0, 0.0, 2.0), k[2], Vec3::ZERO)), 1e-5);
    // even turning around the upright axis
    for (f, a) in [(1, 45.0f32), (3, 135.0)] {
        near(s[3][f].matrix_world.transform_vector3(Vec3::X), Quat::from_rotation_z(a.to_radians()) * Vec3::X, 3e-4);
    }
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn small_numbers_and_sparse_changes() {
    let d = folder("small");
    let mut b = Bin::default();
    let corners: Vec<[u16; 4]> = [[0u16, 0, 0, 0], [65535, 0, 0, 0], [65535, 65535, 0, 0], [0, 65535, 0, 0]].to_vec();
    let view = b.view(bytemuck::cast_slice(&corners), VERTICES);
    b.views[view]["byteStride"] = json!(8);
    b.accessors.push(json!({"bufferView": view, "componentType": 5123, "normalized": true, "count": 4, "type": "VEC3", "min": [0, 0, 0], "max": [65535, 65535, 0]}));
    let p = b.accessors.len() - 1;
    let i = b.indices(&[0, 1, 2, 0, 2, 3], 4);
    // a key that moves one vertex; the rest is not in the file at all
    let k = b.deltas(&[[0.0; 3], [0.0; 3], [0.0, 0.0, 1.5], [0.0; 3]], true);
    let j = json!({
        "extensionsUsed": ["KHR_mesh_quantization"], "nodes": [{"mesh": 0, "scale": [2, 3, 1]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "indices": i, "targets": [{"POSITION": k}]}], "extras": {"targetNames": ["Pull"]}, "weights": [0.25]}],
    });
    let p = save(&d, "a.glb", j, b);
    assert_eq!(check(&p).unwrap(), Vec::<String>::new());
    let r = open(&p);
    let (n, o) = r.doc.objects.iter().next().unwrap();
    let m = r.doc.mesh_of(n).unwrap();
    assert_eq!((m.vert_count(), &*m.shape_keys[1].name, o.shape_keys["Pull"]), (4, "Pull", 0.25));
    let world = Mat4::from_scale(o.scale);
    let far: Vec<Vec3> = m.positions.iter().map(|p| world.transform_point3(*p)).collect();
    assert!(far.iter().any(|p| p.abs_diff_eq(vec3(2.0, 0.0, 3.0), 1e-4)), "{far:?}");
    let moved: Vec<Vec3> = m.shape_keys[1].positions.iter().zip(m.positions.iter()).map(|(a, b)| *a - *b).filter(|d| *d != Vec3::ZERO).collect();
    assert_eq!(moved, [vec3(0.0, -1.5, 0.0)]);
    std::fs::remove_dir_all(d).unwrap();
}

/// A character of two bones with everything that has to survive.
fn everything() -> Doc {
    let mut doc = Doc::empty();
    // ---- a rig that stands turned, and a tube of 4 rings on it
    let mut a = Armature::default();
    a.bones.insert("Low".into(), Bone { head: Vec3::ZERO, tail: vec3(0.0, 0.1, 1.0), roll: 0.4, ..Default::default() });
    a.bones.insert("High".into(), Bone { head: vec3(0.0, 0.1, 1.0), tail: vec3(0.0, 0.3, 2.0), roll: -1.0, parent: Some("Low".into()), use_connect: true, ..Default::default() });
    let a = doc.add_armature("Rig", a);
    let mut rig = Object::new(ObjectData::Armature(a));
    (rig.location, rig.rotation_euler) = (vec3(1.0, 2.0, 0.5), vec3(0.2, 0.1, 0.9));
    let rig = doc.add_object("Rig", rig);
    let ring = |z: f32| (0..6).map(move |i| { let t = i as f32 / 6.0 * std::f32::consts::TAU; vec3(t.cos() * 0.3, t.sin() * 0.3, z) });
    let positions: Vec<Vec3> = [0.0, 0.7, 1.4, 2.0].into_iter().flat_map(ring).collect();
    let mut corners = vec![];
    for r in 0..3u32 {
        for i in 0..6u32 {
            let (a, b) = (r * 6 + i, r * 6 + (i + 1) % 6);
            corners.extend([a, b, b + 6, a + 6]);
        }
    }
    corners.extend((0..6).rev());
    let offsets = (0..19).map(|i| i * 4).chain([78]).collect();
    let mut m = build::mesh(positions, build::Polygons { offsets, corners }, &[]);
    m.face_smooth = (0..19).map(|f| (f < 18) as u8).collect::<Vec<_>>().into();
    m.face_material = (0..19).map(|f| (f % 5 == 0) as u32).collect::<Vec<_>>().into();
    m.uv_maps = (0..2).map(|k| UvMap { name: uv_name(k), data: (0..78).map(|c| vec2(c as f32 * 0.013, 0.3 + k as f32 * 0.1 * (c % 4) as f32)).collect() }).collect();
    m.colors = vec![ColorAttribute { name: "Color".into(), domain: Domain::Corner, data: (0..78).map(|c| [c as f32 / 78.0, 0.5, 1.0, 1.0]).collect() }];
    m.vertex_groups = vec!["Low".into(), "High".into()];
    let weights: Vec<Vec<VertWeight>> = m.positions.iter().map(|p| {
        let t = (p.z / 2.0).clamp(0.0, 1.0);
        [(0, 1.0 - t), (1, t)].into_iter().filter(|w| w.1 > 0.0).map(|(group, weight)| VertWeight { group, weight }).collect()
    }).collect();
    m.deform = Deform::from_rows(&weights);
    let wide: Vec<Vec3> = m.positions.iter().map(|p| if p.z > 1.0 { vec3(p.x * 1.5, p.y * 1.5, p.z) } else { *p }).collect();
    m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: m.positions.clone() }, ShapeKey { name: "Wide".into(), positions: wide.into() }];
    let mut red = Material::simple([0.8, 0.1, 0.05], 0.0, 0.4);
    red.use_backface_culling = true;
    m.materials = vec![Some(doc.add_material("Red", red)), Some(doc.add_material("Steel", Material::simple([0.7, 0.7, 0.8], 1.0, 0.15)))];
    let m = doc.add_mesh("Tube", m);
    let mut o = Object::new(ObjectData::Mesh(m));
    o.parent = Some(rig.clone());
    o.shape_keys.insert("Wide".into(), 0.0);
    o.modifiers.push(Modifier { name: "Armature".into(), show_viewport: true, show_render: true, kind: ModifierKind::Armature { object: Some(rig.clone()), use_vertex_groups: true, use_deform_preserve_volume: false } });
    let tube = doc.add_object("Tube", o);
    // ---- motion: bones, the rig itself and a face
    let s = doc.scene_mut();
    (s.fps, s.frame_start, s.frame_end) = (24.0, 1, 25);
    let curve = Interpolation::Linear;
    for (f, q) in [(1.0, Quat::IDENTITY), (13.0, Quat::from_rotation_x(1.1)), (25.0, Quat::from_euler(glam::EulerRot::XYZ, 0.3, 0.8, -0.4))] {
        doc.key(Kind::Object, &rig, "pose.bones[\"High\"].rotation_quaternion", f, &[q.w, q.x, q.y, q.z], curve).unwrap();
        doc.key(Kind::Object, &rig, "location", f, &[1.0 + f * 0.1, 2.0, 0.5], curve).unwrap();
        doc.key(Kind::Object, &tube, "shape_keys[\"Wide\"]", f, &[f / 25.0], curve).unwrap();
    }
    // ---- a camera and lights
    let c = doc.add_camera("Eye", Camera { lens: 35.0, ..Default::default() });
    let mut o = Object::new(ObjectData::Camera(c));
    (o.location, o.rotation_euler) = (vec3(3.0, -4.0, 2.0), vec3(1.2, 0.0, 0.6));
    doc.add_object("Eye", o);
    for kind in [LightKind::Sun, LightKind::Point, LightKind::Spot] {
        let l = doc.add_light(&format!("{kind:?}"), Light { kind, energy: 12.0, color: [1.0, 0.5, 0.25], spot_size: 1.0, spot_blend: 0.3, ..Default::default() });
        let mut o = Object::new(ObjectData::Light(l));
        (o.location, o.rotation_euler) = (vec3(0.0, 1.0, 3.0), vec3(0.3, 0.2, 0.1));
        doc.add_object(&format!("{kind:?}"), o);
    }
    doc
}
/// Every vertex of an object in the world, at some frames.
fn world(doc: &Doc, name: &str, frames: &[f32]) -> Vec<Vec<Vec3>> {
    let mut e = Evaluator::new();
    frames.iter().map(|f| {
        let s = e.eval(doc, *f, Quality::Viewport);
        let o = &s.objects[name];
        o.mesh.as_ref().unwrap().positions.iter().map(|p| o.matrix_world.transform_point3(*p)).collect()
    }).collect()
}

#[test]
fn a_character_there_and_back() {
    let d = folder("back");
    let doc = everything();
    let o = ExportOptions { animations: true, ..Default::default() };
    for name in ["a.glb", "b.gltf"] {
        let p = d.join(name);
        assert_eq!(export(&p, &doc, &o).unwrap(), Vec::<String>::new());
        assert_eq!(check(&p).unwrap(), Vec::<String>::new());
        let r = open(&p);
        assert_eq!(r.warnings, Vec::<String>::new());
        let (a, b) = (doc.mesh_of("Tube").unwrap(), r.doc.mesh_of("Tube").unwrap());
        assert_eq!((b.vert_count(), b.face_count(), b.corner_count()), (24, 19, 78), "polygons and joined vertices");
        assert_eq!(b.materials, a.materials);
        assert_eq!(b.uv_maps.len(), 2);
        // corner by corner: find each face of the original by its vertices
        let of = |m: &Mesh, c: usize| m.positions[m.corner_verts[c] as usize];
        let world_a = world(&doc, "Tube", &[1.0])[0].clone();
        let mut found = 0;
        for f in 0..19 {
            let at: Vec<Vec3> = b.face_verts(f).iter().map(|v| world(&r.doc, "Tube", &[1.0])[0][*v as usize]).collect();
            let g = (0..19).find(|g| a.face_verts(*g).iter().all(|v| at.iter().any(|p| p.abs_diff_eq(world_a[*v as usize], 1e-4)))).expect("the face is still there");
            assert_eq!((a.face_smooth[g], a.face_material[g]), (b.face_smooth[f], b.face_material[f]));
            for c in b.face_range(f) {
                let e = a.face_range(g).find(|e| world_a[a.corner_verts[*e] as usize].abs_diff_eq(at[c - b.face_range(f).start], 1e-4)).unwrap();
                for k in 0..2 {
                    assert!(a.uv_maps[k].data[e].abs_diff_eq(b.uv_maps[k].data[c], 1e-6));
                }
                found += 1;
            }
            let _ = of;
        }
        assert_eq!(found, 78);
        assert!(a.colors[0].data.len() == 78 && r.doc.mesh_of("Tube").unwrap().attributes.iter().any(|x| x.name.contains("Color")), "colours nobody uses are kept as an attribute");
        // ---- the same motion, vertex by vertex
        let frames = [1.0, 5.0, 13.0, 16.5, 25.0];
        for ((x, y), f) in world(&doc, "Tube", &frames).iter().zip(world(&r.doc, "Tube", &frames)).zip(frames) {
            for v in &y {
                let off = x.iter().map(|w| w.distance(*v)).fold(f32::INFINITY, f32::min);
                // between two frames the turning is a little different
                assert!(off < if f.fract() == 0.0 { 2e-5 } else { 5e-4 }, "{off} at {f}");
            }
        }
        // ---- rest pose and roll
        let (x, y) = (&doc.armatures["Rig"], &r.doc.armatures["Rig"]);
        for (n, b) in &x.bones {
            let c = &y.bones[n];
            near(b.head, c.head, 1e-5);
            assert!((b.tail - b.head).normalize().dot((c.tail - c.head).normalize()) > 0.9999);
        }
        // ---- camera and lights
        let (x, y) = (&doc.cameras["Eye"], &r.doc.cameras["Eye"]);
        assert!((x.lens - y.lens).abs() < 1e-3);
        for l in ["Sun", "Point", "Spot"] {
            let (x, y) = (&doc.lights[l], &r.doc.lights[l]);
            assert!((x.energy - y.energy).abs() < 1e-3 && x.kind == y.kind && Vec3::from(x.color).abs_diff_eq(Vec3::from(y.color), 1e-4), "{x:?} {y:?}");
        }
        assert!((r.doc.lights["Spot"].spot_size - 1.0).abs() < 1e-4 && (r.doc.lights["Spot"].spot_blend - 0.3).abs() < 1e-4);
        let (x, y) = (doc.objects["Eye"].matrix_basis(), r.doc.objects["Eye"].matrix_basis());
        assert!(x.abs_diff_eq(y, 1e-5), "{x} {y}");
    }
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn clips_keep_their_names_and_do_not_mix() {
    let d = folder("clips");
    let mut doc = everything();
    let up = doc.add_action("Jump", Action::default());
    doc.actions.get_mut(&up).map(Arc::make_mut).unwrap().key("location", 1.0, &[0.0, 0.0, 0.0], Interpolation::Linear);
    doc.actions.get_mut(&up).map(Arc::make_mut).unwrap().key("location", 11.0, &[0.0, 0.0, 5.0], Interpolation::Linear);
    let walk = doc.objects["Rig"].animation.action.clone().unwrap();
    let track = |name: &str, action: &str, end: f32| NlaTrack { name: name.into(), mute: true, strips: vec![NlaStrip { name: name.into(), action: action.into(), frame_start: 1.0, frame_end: end, action_frame_start: 1.0, action_frame_end: end, ..Default::default() }] };
    let a = &mut doc.object_mut("Rig").unwrap().animation;
    a.nla_tracks = vec![track("Walk", &walk, 25.0), track("Jump", &up, 11.0)];
    doc.object_mut("Tube").unwrap().animation = AnimData::default();
    let p = d.join("a.glb");
    export(&p, &doc, &ExportOptions { animations: true, ..Default::default() }).unwrap();
    assert_eq!(check(&p).unwrap(), Vec::<String>::new());
    let quick = import_at(&p, &ImportOptions::default(), 48.0).unwrap().doc;
    assert_eq!((quick.scene.fps, quick.objects["Rig"].animation.nla_tracks[1].strips[0].frame_end), (48.0, 21.0));
    let mut r = open(&p);
    let names: Vec<String> = r.doc.objects["Rig"].animation.nla_tracks.iter().map(|t| t.name.clone()).collect();
    assert_eq!(names, ["Walk", "Jump"]);
    let jump = r.doc.objects["Rig"].animation.nla_tracks[1].strips[0].action.clone();
    r.doc.object_mut("Rig").unwrap().animation.action = Some(jump);
    let s = Evaluator::new().range(&r.doc, &["Rig"], &[6.0]).unwrap();
    near(s[0][0].matrix_world.translation.into(), vec3(0.0, 0.0, 2.5), 1e-4);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn poses_on_twos_stay_on_twos() {
    let d = folder("twos");
    let mut doc = everything();
    doc.object_mut("Rig").unwrap().animation.step = 2;
    let p = d.join("a.glb");
    export(&p, &doc, &ExportOptions { animations: true, ..Default::default() }).unwrap();
    let f = File::open(&p).unwrap();
    let a = &f.json["animations"][0];
    let bones: Vec<&Value> = list(&a["channels"]).iter().filter(|c| c["target"]["path"] == "rotation").map(|c| &a["samplers"][index(&c["sampler"]).unwrap()]).collect();
    assert!(!bones.is_empty() && bones.iter().all(|s| s["interpolation"] == "STEP"));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn materials_there_and_back() {
    let d = folder("look");
    let mut doc = Doc::empty();
    let noise = |r: usize, g: usize, b: usize| png(&image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(16, 16, |x, y| { let v = [x as u8 * 16, y as u8 * 16, 200]; image::Rgb([v[r], v[g], v[b]]) })));
    let color = add_image(&mut doc, "Color", noise(0, 1, 2), ColorSpace::Srgb);
    let data = add_image(&mut doc, "Data", noise(2, 1, 0), ColorSpace::NonColor);
    let mut g = Graph::principled();
    let t = g.image(&Tex { image: color.clone(), transform: Some(([0.25, 0.5], 0.3, [2.0, 3.0])), extension: "MIRROR", ..Default::default() }, "");
    g.feed(&(t, "Color"), "Base Color");
    let t = g.image(&Tex { image: data.clone(), ..Default::default() }, "");
    let green = g.channel(&t, "Green");
    let half = g.math("MULTIPLY", &green, 0.5, "");
    g.feed(&half, "Roughness");
    let values = [("Metallic", 1.0), ("IOR", 1.8), ("Specular IOR Level", 0.3), ("Coat Weight", 0.7), ("Coat Roughness", 0.2), ("Sheen Weight", 1.0), ("Sheen Roughness", 0.6), ("Transmission Weight", 0.4), ("Emission Strength", 3.0), ("Anisotropic", 0.5), ("Thin Film Thickness", 300.0), ("Thin Film IOR", 1.4), ("Alpha", 0.8)];
    for (k, v) in values {
        g.value(k, v);
    }
    g.color("Emission Color", [1.0, 0.5, 0.25]);
    g.color("Sheen Tint", [0.2, 0.4, 0.6]);
    let name = doc.add_material("All", Material { node_tree: g.tree, ..Default::default() });
    let mut m = Primitive::Cube { size: 2.0 }.build();
    m.materials = vec![Some(name)];
    let m = doc.add_mesh("Cube", m);
    doc.add_object("Cube", Object::new(ObjectData::Mesh(m)));
    let p = d.join("a.glb");
    assert_eq!(export(&p, &doc, &ExportOptions::default()).unwrap(), Vec::<String>::new());
    assert_eq!(check(&p).unwrap(), Vec::<String>::new());
    let r = open(&p);
    assert_eq!(r.warnings, Vec::<String>::new());
    let read = |d: &Doc| -> (Vec<f32>, Vec<Vec4>) {
        let tree = &d.materials["All"].node_tree;
        let n = tree.nodes.iter().find(|n| n.1.kind == "ShaderNodeBsdfPrincipled").unwrap().0;
        let b = crate::bake::Baker::new(d, tree);
        let place = |u: f32, v: f32| crate::bake::Place { uv: vec![vec2(u, v); 4], color: Vec4::ONE };
        let numbers = values.iter().map(|(k, _)| b.input(n, k).unwrap().at(&place(0.4, 0.6)).x).collect();
        let looks = ["Base Color", "Roughness", "Emission Color", "Sheen Tint"].iter().flat_map(|k| { let s = b.input(n, k).unwrap(); [(0.1, 0.2), (0.7, 0.35), (0.9, 0.9)].map(|(u, v)| s.at(&place(u, v))) }).collect();
        (numbers, looks)
    };
    let ((a, x), (b, y)) = (read(&doc), read(&r.doc));
    for ((k, _), (a, b)) in values.iter().zip(a.iter().zip(&b)) {
        assert!((a - b).abs() < 1e-3 * a.abs().max(1.0), "{k}: {a} became {b}");
    }
    for (a, b) in x.iter().zip(&y) {
        assert!(a.truncate().abs_diff_eq(b.truncate(), 0.01), "{a} became {b}");
    }
    assert_eq!(r.doc.images[&color].packed, doc.images[&color].packed, "the picture itself is passed on");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn toon_there_and_back() {
    let d = folder("toon");
    let mut doc = Doc::empty();
    let mut g = Graph::toon();
    let values = [("Shade Shift", 0.15), ("Shade Softness", 0.2), ("Outline Width", 2.5), ("Rim Width", 0.3), ("Rim Softness", 0.12), ("Highlight Size", 0.35), ("Deep Shade Amount", 0.4)];
    for (k, v) in values {
        g.value(k, v);
    }
    let colors = [("Color", [0.9, 0.7, 0.6]), ("Shade Color", [0.6, 0.3, 0.35]), ("Rim Color", [0.5, 0.6, 0.7]), ("Emission Color", [0.1, 0.0, 0.2]), ("Outline Color", [0.2, 0.1, 0.1]), ("Deep Shade Color", [0.3, 0.1, 0.2])];
    for (k, c) in colors {
        g.color(k, c);
    }
    let name = doc.add_material("Skin", Material { node_tree: g.tree, ..Default::default() });
    let mut m = Primitive::Cube { size: 2.0 }.build();
    m.materials = vec![Some(name)];
    let m = doc.add_mesh("Cube", m);
    doc.add_object("Cube", Object::new(ObjectData::Mesh(m)));
    let p = d.join("a.glb");
    assert_eq!(export(&p, &doc, &ExportOptions::default()).unwrap(), Vec::<String>::new());
    assert_eq!(check(&p).unwrap(), Vec::<String>::new());
    let r = open(&p);
    let n = r.doc.materials["Skin"].node_tree.nodes.values().find(|n| n.kind == "GengaToon").expect("still a toon material");
    for (k, v) in values {
        assert!((n.inputs[k].as_f32() - v).abs() < 0.01, "{k}: {v} became {:?}", n.inputs[k]);
    }
    for (k, c) in colors {
        let b = Vec4::from(n.inputs[k].as_rgba()).truncate();
        assert!(b.abs_diff_eq(Vec3::from(c), 1e-3), "{k}: {c:?} became {b}");
    }
    std::fs::remove_dir_all(d).unwrap();
}

// ---------------------------------------------------------------- VRM
const FULL: &[(&str, &str, [f32; 3])] = &[
    ("hips", "", [0.0, 1.0, 0.0]), ("spine", "hips", [0.0, 0.1, 0.0]), ("chest", "spine", [0.0, 0.15, 0.0]), ("neck", "chest", [0.0, 0.25, 0.0]), ("head", "neck", [0.0, 0.1, 0.0]), ("leftEye", "head", [0.03, 0.06, 0.08]),
    ("leftUpperArm", "chest", [0.15, 0.2, 0.0]), ("leftLowerArm", "leftUpperArm", [0.25, 0.0, 0.0]), ("leftHand", "leftLowerArm", [0.25, 0.0, 0.0]), ("rightUpperArm", "chest", [-0.15, 0.2, 0.0]), ("rightLowerArm", "rightUpperArm", [-0.25, 0.0, 0.0]),
    ("rightHand", "rightLowerArm", [-0.25, 0.0, 0.0]), ("leftUpperLeg", "hips", [0.1, -0.05, 0.0]), ("leftLowerLeg", "leftUpperLeg", [0.0, -0.45, 0.0]), ("leftFoot", "leftLowerLeg", [0.0, -0.45, 0.0]), ("rightUpperLeg", "hips", [-0.1, -0.05, 0.0]),
    ("rightLowerLeg", "rightUpperLeg", [0.0, -0.45, 0.0]), ("rightFoot", "rightLowerLeg", [0.0, -0.45, 0.0]), ("hair1", "head", [0.0, 0.15, -0.1]), ("hair2", "hair1", [0.0, -0.1, -0.02]), ("hair3", "hair2", [0.0, -0.1, 0.0]), ("twist", "leftLowerArm", [0.12, 0.0, 0.0]),
];
/// A body with bones, one skinned mesh with two shape keys and a material. `side`: 1 faces +Z.
fn body(side: f32) -> (Value, Bin, HashMap<&'static str, usize>) {
    let mut b = Bin::default();
    let numbers: HashMap<&str, usize> = FULL.iter().enumerate().map(|(i, n)| (n.0, i)).collect();
    let mut nodes: Vec<Value> = FULL.iter().map(|n| json!({"name": format!("J_{}", n.0), "translation": [n.2[0] * side, n.2[1], n.2[2] * side]})).collect();
    let mut world: Vec<Vec3> = vec![];
    for (i, n) in FULL.iter().enumerate() {
        let up = numbers.get(n.1).copied();
        world.push(up.map_or(Vec3::ZERO, |u| world[u]) + Vec3::from(n.2) * vec3(side, 1.0, side));
        let kids: Vec<usize> = FULL.iter().enumerate().filter(|k| k.1.1 == n.0).map(|k| k.0).collect();
        if !kids.is_empty() {
            nodes[i]["children"] = json!(kids);
        }
    }
    // a small triangle at each bone, the nose of the face forward
    let v: Vec<[f32; 3]> = world.iter().flat_map(|w| [*w, *w + vec3(0.05, 0.0, 0.0), *w + vec3(0.0, 0.0, 0.05 * side)]).map(|v| v.to_array()).collect();
    let binds: Vec<[f32; 16]> = world.iter().map(|w| Mat4::from_translation(-*w).to_cols_array()).collect();
    let joints: Vec<[u8; 4]> = (0..v.len()).map(|i| [(i / 3) as u8, 0, 0, 0]).collect();
    let weights = vec![[1.0f32, 0.0, 0.0, 0.0]; v.len()];
    let lift = |k: usize| (0..v.len()).map(|i| if i % 3 == k { [0.0, 0.02, 0.0] } else { [0.0; 3] }).collect::<Vec<_>>();
    let ends: Vec<u32> = (0..v.len() as u32).collect();
    let uv = vec![[0.5f32, 0.5]; v.len()];
    let p = json!({
        "attributes": {"POSITION": b.floats(&v, VERTICES, true), "TEXCOORD_0": b.floats(&uv, VERTICES, false), "JOINTS_0": b.bytes(&joints, false), "WEIGHTS_0": b.floats(&weights, VERTICES, false)},
        "indices": b.indices(&ends, v.len()), "material": 0, "targets": [{"POSITION": b.deltas(&lift(1), true)}, {"POSITION": b.deltas(&lift(2), true)}],
    });
    nodes.push(json!({"name": "Body", "mesh": 0, "skin": 0}));
    let pixel = png(&image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(2, 2, image::Rgb([200, 100, 50]))));
    let picture = b.view(&pixel, None);
    let j = json!({
        "scenes": [{"nodes": [0, FULL.len()]}], "nodes": nodes, "meshes": [{"name": "Body", "primitives": [p], "extras": {"targetNames": ["Smile", "Mouth"]}}],
        "skins": [{"joints": (0..FULL.len()).collect::<Vec<_>>(), "inverseBindMatrices": b.floats(&binds, None, false)}],
        "images": [{"bufferView": picture, "mimeType": "image/png"}], "textures": [{"source": 0}],
    });
    (j, b, numbers)
}

fn stands_well(r: &Imported) -> &Armature {
    let (_, o) = r.doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap();
    let a = &r.doc.armatures[o.data.name().unwrap()];
    let of = |b: &str| &a.bones[&a.humanoid[b]];
    near(of("hips").head, vec3(0.0, 0.0, 1.0), 1e-5);
    // looking at -Y, the left hand is at +X
    near(of("leftHand").head, vec3(0.65, 0.0, 1.45), 1e-5);
    near(of("rightHand").head, vec3(-0.65, 0.0, 1.45), 1e-5);
    near(of("leftEye").head, vec3(0.03, -0.08, 1.66), 1e-5);
    assert!((of("leftUpperArm").tail - of("leftLowerArm").head).length() < 1e-5, "bones reach to the next");
    assert!(a.bones.values().all(|b| b.length() > 0.01));
    let body = r.doc.mesh_of("Body").unwrap();
    assert!((body.bounds().min.z - 0.05).abs() < 1e-4);
    a
}

pub(crate) fn vrm0(d: &Path) -> std::path::PathBuf {
    let (mut j, b, n) = body(-1.0);
    let names: Vec<Value> = FULL.iter().take(18).map(|f| json!({"bone": f.0, "node": n[f.0], "useDefaultValues": true})).collect();
    j["materials"] = json!([{"name": "Face", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}, "extensions": {"KHR_materials_unlit": {}}}]);
    j["extensionsUsed"] = json!(["VRM", "KHR_materials_unlit"]);
    j["extensions"] = json!({"VRM": {
        "exporterVersion": "test", "specVersion": "0.0", "meta": {"title": "Test Girl", "author": "Nobody", "licenseName": "CC0", "commercialUssageName": "Allow"},
        "humanoid": {"humanBones": names},
        "firstPerson": {"lookAtTypeName": "Bone", "firstPersonBoneOffset": {"x": 0.0, "y": 0.06, "z": 0.0}, "lookAtHorizontalOuter": {"xRange": 80.0, "yRange": 12.0}},
        "blendShapeMaster": {"blendShapeGroups": [
            {"name": "Joy", "presetName": "joy", "isBinary": true, "binds": [{"mesh": 0, "index": 0, "weight": 100.0}], "materialValues": [{"materialName": "Face", "propertyName": "_Color", "targetValue": [1.0, 0.5, 0.5, 1.0]}]},
            {"name": "A", "presetName": "a", "binds": [{"mesh": 0, "index": 1, "weight": 50.0}]}, {"name": "Wink!", "presetName": "unknown", "binds": []},
        ]},
        "secondaryAnimation": {
            "boneGroups": [{"comment": "Hair", "stiffiness": 0.8, "gravityPower": 0.1, "gravityDir": {"x": 0.0, "y": -1.0, "z": 0.0}, "dragForce": 0.5, "center": -1, "hitRadius": 0.03, "bones": [n["hair1"]], "colliderGroups": [0]}],
            "colliderGroups": [{"node": n["head"], "colliders": [{"offset": {"x": 0.0, "y": 0.1, "z": 0.05}, "radius": 0.09}]}],
        },
        "materialProperties": [{"name": "Face", "shader": "VRM/MToon", "renderQueue": 2000, "floatProperties": {"_ShadeShift": 0.0, "_ShadeToony": 0.9, "_OutlineWidthMode": 1.0, "_OutlineWidth": 0.08, "_CullMode": 0.0}, "vectorProperties": {"_Color": [1.0, 1.0, 1.0, 1.0], "_ShadeColor": [0.5, 0.5, 0.5, 1.0], "_MainTex": [0.0, 0.0, 1.0, 1.0]}, "textureProperties": {"_MainTex": 0}}],
    }});
    save(d, "zero.vrm", j, b)
}
pub(crate) fn vrm1(d: &Path) -> std::path::PathBuf {
    let (mut j, b, n) = body(1.0);
    let names: serde_json::Map<String, Value> = FULL.iter().take(18).map(|f| (f.0.to_string(), json!({"node": n[f.0]}))).collect();
    j["materials"] = json!([{"name": "Face", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "baseColorFactor": [1.0, 0.9, 0.8, 1.0]}, "extensions": {"KHR_materials_unlit": {}, "VRMC_materials_mtoon": {"specVersion": "1.0", "shadeColorFactor": [0.5, 0.4, 0.4], "shadingShiftFactor": -0.1, "shadingToonyFactor": 0.8, "outlineWidthMode": "worldCoordinates", "outlineWidthFactor": 0.0016, "outlineColorFactor": [0.1, 0.0, 0.0], "outlineLightingMixFactor": 0.0}}}]);
    j["extensionsUsed"] = json!(["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint", "VRMC_materials_mtoon", "KHR_materials_unlit"]);
    let with = |j: &mut Value, node: &str, c: Value| j["nodes"][n[node]]["extensions"] = json!({"VRMC_node_constraint": {"specVersion": "1.0", "constraint": c}});
    with(&mut j, "twist", json!({"roll": {"source": n["leftHand"], "rollAxis": "X", "weight": 0.5}}));
    with(&mut j, "hair1", json!({"rotation": {"source": n["neck"], "weight": 0.25}}));
    with(&mut j, "leftEye", json!({"aim": {"source": n["leftHand"], "aimAxis": "PositiveZ", "weight": 1.0}}));
    let joint = |k: &str, h: f32| json!({"node": n[k], "hitRadius": h, "stiffness": 2.0, "gravityPower": 0.3, "gravityDir": [0.0, -1.0, 0.0], "dragForce": 0.6});
    j["extensions"] = json!({
        "VRMC_vrm": {
            "specVersion": "1.0", "meta": {"name": "Test Boy", "authors": ["A", "B"], "licenseUrl": "https://vrm.dev/licenses/1.0/", "commercialUsage": "corporation", "allowRedistribution": true},
            "humanoid": {"humanBones": names},
            "lookAt": {"offsetFromHeadBone": [0.0, 0.06, 0.0], "type": "bone", "rangeMapHorizontalOuter": {"inputMaxValue": 70.0, "outputScale": 9.0}},
            "expressions": {
                "preset": {
                    "happy": {"morphTargetBinds": [{"node": FULL.len(), "index": 0, "weight": 0.8}], "overrideBlink": "block", "overrideMouth": "blend", "materialColorBinds": [{"material": 0, "type": "shadeColor", "targetValue": [1.0, 0.0, 0.0, 1.0]}]},
                    "aa": {"morphTargetBinds": [{"node": FULL.len(), "index": 1, "weight": 1.0}]}, "blink": {"isBinary": true, "morphTargetBinds": []},
                },
                "custom": {"cheeks": {"textureTransformBinds": [{"material": 0, "offset": [0.5, 0.0], "scale": [1.0, 1.0]}]}},
            },
        },
        "VRMC_springBone": {
            "specVersion": "1.0", "colliders": [{"node": n["head"], "shape": {"capsule": {"offset": [0.0, 0.05, 0.0], "tail": [0.0, 0.15, 0.0], "radius": 0.1}}}], "colliderGroups": [{"name": "Head", "colliders": [0]}],
            "springs": [{"name": "Tail", "joints": [joint("hair1", 0.02), joint("hair2", 0.04), {"node": n["hair3"]}], "colliderGroups": [0]}],
        },
    });
    save(d, "one.vrm", j, b)
}

#[test]
fn old_characters() {
    let d = folder("vrm0");
    let r = open(&vrm0(&d));
    let a = stands_well(&r);
    assert_eq!((r.info["title"].as_str(), r.info["authors"].as_str(), r.info["license"].as_str()), (Some("Test Girl"), Some("Nobody"), Some("CC0")));
    let happy = &a.expressions["happy"];
    assert!(happy.is_binary && happy.shape_keys == [ShapeBind { object: "Body".into(), shape_key: "Smile".into(), weight: 1.0 }] && happy.materials.len() == 1);
    // gamma colours become linear ones
    assert!((happy.materials[0].value[1] - color::srgb_to_linear(0.5)).abs() < 1e-5);
    assert!((a.expressions["aa"].shape_keys[0].weight - 0.5).abs() < 1e-6 && a.expressions.contains_key("Wink!"));
    let s = &a.springs[0];
    assert_eq!((s.bones.len(), s.stiffness, s.drag, s.gravity, s.radius), (3, 0.8, 0.5, 0.1, 0.03));
    near(s.gravity_dir, Vec3::NEG_Z, 1e-6);
    // 0.1 above the joint of the head and 0.05 in front of it (these files have Unity's z)
    let c = &s.colliders[0];
    let head = &a.bones[&c.bone];
    near(head.rest_matrix().transform_point3(c.offset), head.head + vec3(0.0, -0.05, 0.1), 1e-5);
    let m = r.doc.materials.values().find(|m| m.node_tree.nodes.contains_key("Anime Toon")).unwrap();
    let t = &m.node_tree.nodes["Anime Toon"];
    assert!(!m.use_backface_culling && (t.inputs["Outline Width"].as_f32() - 0.0008 / 0.0008).abs() < 1e-4);
    assert!((t.inputs["Shade Color"].as_rgba()[0] - color::srgb_to_linear(0.5)).abs() < 1e-4);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn new_characters() {
    let d = folder("vrm1");
    let p = vrm1(&d);
    assert_eq!(check(&p).unwrap(), Vec::<String>::new());
    let r = open(&p);
    let a = stands_well(&r);
    assert_eq!((r.info["title"].as_str(), r.info["authors"].as_str(), &r.info["allowed"]["commercial"]), (Some("Test Boy"), Some("A, B"), &json!("corporation")));
    let happy = &a.expressions["happy"];
    assert_eq!((happy.override_blink, happy.override_mouth, happy.override_look_at), (ExpressionOverride::Block, ExpressionOverride::Blend, ExpressionOverride::None));
    assert!((happy.shape_keys[0].weight - 0.8).abs() < 1e-6 && happy.materials.iter().any(|b| b.value[..3] == [1.0, 0.0, 0.0]));
    assert!(a.expressions["blink"].is_binary && !a.expressions["cheeks"].materials.is_empty());
    let s = &a.springs[0];
    assert_eq!((s.bones.len(), s.stiffness, s.gravity), (2, 2.0, 0.3));
    assert!((s.radius - 0.03).abs() < 1e-6 && (s.drag - 0.6).abs() < 1e-6);
    let c = &s.colliders[0];
    let m = a.bones[&c.bone].rest_matrix();
    near(m.transform_point3(c.tail) - m.transform_point3(c.offset), vec3(0.0, 0.0, 0.1), 1e-5);
    // ---- constraints, seen in what they do
    let rig = r.doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap();
    let kinds: IndexMap<&str, &Constraint> = rig.1.pose.bones.iter().filter_map(|(n, p)| Some((&**n, p.constraints.first()?))).collect();
    assert_eq!(kinds.len(), 3);
    assert!((kinds["J_twist"].influence - 0.5).abs() < 1e-6 && matches!(kinds["J_leftEye"].kind, ConstraintKind::DampedTrack { .. }));
    let posed = |bone: &str, q: Quat| {
        let mut doc = r.doc.clone();
        doc.object_mut(rig.0).unwrap().pose.bones.entry(bone.into()).or_default().rotation_quaternion = q;
        let s = Evaluator::new().range(&doc, &[rig.0], &[1.0]).unwrap()[0][0].bones.clone();
        a.bones.keys().zip(s.iter()).map(|(n, m)| (n.clone(), *m)).collect::<HashMap<_, _>>()
    };
    let (rest, turned) = (posed("J_leftHand", Quat::IDENTITY), posed("J_leftHand", Quat::from_rotation_y(0.8)));
    let q = Quat::from_mat3a(&(turned["J_twist"].matrix3 * rest["J_twist"].matrix3.inverse()));
    let (axis, angle) = q.to_axis_angle();
    assert!((angle - 0.4).abs() < 0.02 && axis.x.abs() > 0.999, "half of the hand's twist, along the arm: {axis} {angle}");
    let eye = rest["J_leftEye"];
    let to = (Vec3::from(rest["J_leftHand"].translation) - Vec3::from(eye.translation)).normalize();
    let forward = {
        // the eye's own forward (glTF +Z, Genga -Y) after the constraint
        let b = a.bones["J_leftEye"].rest_matrix();
        eye.transform_vector3(b.inverse().transform_vector3(Vec3::NEG_Y))
    };
    assert!(forward.normalize().dot(to) > 0.999, "{forward} {to}");
    std::fs::remove_dir_all(d).unwrap();
}

/// Numbers nearly the same, everything else exactly.
fn alike(at: &str, a: &Value, b: &Value) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            assert!(x.keys().all(|k| y.contains_key(k)) && x.len() == y.len(), "{at}: {a} {b}");
            x.iter().for_each(|(k, v)| alike(&format!("{at}/{k}"), v, &y[k]));
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{at}: {a} {b}");
            x.iter().zip(y).for_each(|(a, b)| alike(at, a, b));
        }
        (Value::Number(x), Value::Number(y)) => assert!((x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-4, "{at}: {a} {b}"),
        _ => assert_eq!(a, b, "{at}"),
    }
}

#[test]
fn characters_there_and_back() {
    let d = folder("vrm-back");
    for from in [vrm0(&d), vrm1(&d)] {
        let mut doc = open(&from).doc;
        let first = doc.clone();
        let rig = first.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap().0.clone();
        // somewhere in a scene, posed, moving and smiling, next to something else
        let o = doc.object_mut(&rig).unwrap();
        (o.location, o.rotation_euler) = (vec3(3.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));
        o.expressions.insert("happy".into(), 1.0);
        o.pose.bones.entry("J_leftUpperArm".into()).or_default().rotation_quaternion = Quat::from_rotation_x(1.0);
        let cube = doc.add_mesh("Cube", Primitive::from_name("cube").unwrap().build());
        doc.add_object("Cube", Object::new(ObjectData::Mesh(cube)));
        let p = d.join("out.vrm");
        assert_eq!(export(&p, &doc, &ExportOptions::default()).unwrap(), Vec::<String>::new());
        assert_eq!(check(&p).unwrap(), Vec::<String>::new());
        let r = open(&p);
        assert_eq!(r.warnings, Vec::<String>::new());
        assert!(!r.doc.objects.contains_key("Cube"));
        let (a, b) = (stands_well(&open(&from)).clone(), stands_well(&r).clone());
        for k in ["humanoid", "expressions", "springs"] {
            alike(k, &serde_json::to_value(&a).unwrap()[k], &serde_json::to_value(&b).unwrap()[k]);
        }
        for (n, x) in &a.bones {
            near(x.tail, b.bones[n].tail, 1e-4);
            assert!(x.rest_rotation().angle_between(b.bones[n].rest_rotation()) < 2e-3, "{n}");
        }
        let (x, y) = (&first.objects[&rig], r.doc.objects.values().find(|o| matches!(o.data, ObjectData::Armature(_))).unwrap());
        assert_eq!((&x.props["vrm"]["title"], &x.props["vrm"]["authors"]), (&y.props["vrm"]["title"], &y.props["vrm"]["authors"]));
        alike("look_at", &x.props["vrm"]["look_at"], &y.props["vrm"]["look_at"]);
        for (n, p) in &x.pose.bones {
            assert_eq!(p.constraints.iter().map(|c| (c.influence, c.owner_space, c.target_space, c.kind.label())).collect::<Vec<_>>(), y.pose.bones[n].constraints.iter().map(|c| (c.influence, c.owner_space, c.target_space, c.kind.label())).collect::<Vec<_>>(), "{n}");
        }
        assert_eq!(x.pose.bones.len(), y.pose.bones.len());
    }
    // what is no character says what it lacks
    let e = export(&d.join("x.vrm"), &everything(), &ExportOptions::default()).unwrap_err().to_string();
    assert!(e.contains("\"Rig\" lacks hips"), "{e}");
    std::fs::remove_dir_all(d).unwrap();
}

/// Falling things and swinging hair have no keys; the file gets what physics makes of them.
#[test]
fn physics_becomes_keys() {
    let d = folder("physics");
    let mut doc = open(&vrm1(&d)).doc;
    let rig = doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap().0.clone();
    let run = doc.add_action("Run", Action::default());
    let a = doc.actions.get_mut(&run).map(Arc::make_mut).unwrap();
    a.key("location", 1.0, &[0.0; 3], Interpolation::Linear);
    a.key("location", 13.0, &[1.5, 0.0, 0.0], Interpolation::Linear);
    a.key("location", 25.0, &[0.0; 3], Interpolation::Linear);
    doc.object_mut(&rig).unwrap().animation.action = Some(run);
    let cube = doc.add_mesh("Box", Primitive::from_name("cube").unwrap().build());
    doc.add_object("Box", Object { location: vec3(5.0, 0.0, 6.0), rigid_body: Some(RigidBody::default()), ..Object::new(ObjectData::Mesh(cube.clone())) });
    doc.add_object("Floor", Object { location: vec3(5.0, 0.0, -1.0), scale: vec3(5.0, 5.0, 1.0), rigid_body: Some(RigidBody { kind: RigidBodyKind::Passive, ..Default::default() }), ..Object::new(ObjectData::Mesh(cube)) });
    doc.scene_mut().frame_end = 40;
    let p = d.join("a.glb");
    export(&p, &doc, &ExportOptions { animations: true, ..Default::default() }).unwrap();
    assert_eq!(check(&p).unwrap(), Vec::<String>::new());
    let mut r = open(&p);
    assert!(r.doc.objects["Box"].rigid_body.is_none() && r.doc.armatures.values().all(|a| a.springs.is_empty()));
    r.doc.scene_mut().frame_end = 40;
    let frames = [1.0, 6.0, 13.0, 16.0, 25.0, 40.0];
    let other = r.doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap().0.clone();
    let x = Evaluator::new().range(&doc, &["Box", &rig], &frames).unwrap();
    let y = Evaluator::new().range(&r.doc, &["Box", &other], &frames).unwrap();
    assert!(x[0][2].matrix_world.translation.z < 5.0 && x[0][5].matrix_world.translation.z < 1.1, "it fell on the floor");
    let bones = |d: &Doc, o: &str| d.armatures[d.objects[o].data.name().unwrap()].bones.keys().cloned().collect::<Vec<_>>();
    let (a, b) = (bones(&doc, &rig), bones(&r.doc, &other));
    let mut swing = 0.0f32;
    for f in 0..frames.len() {
        near(x[0][f].matrix_world.translation.into(), y[0][f].matrix_world.translation.into(), 1e-3);
        for (i, n) in a.iter().enumerate() {
            let k = b.iter().position(|m| m == n).unwrap();
            let at = |s: &genga_eval::Sample, i: usize| Vec3::from((s.matrix_world * s.bones[i]).translation);
            near(at(&x[1][f], i), at(&y[1][f], k), 1e-3);
            if n.contains("hair3") {
                let head = a.iter().position(|m| m.contains("hair1")).unwrap();
                let hang = (at(&x[1][f], i) - at(&x[1][f], head)).normalize();
                let first = (at(&x[1][0], i) - at(&x[1][0], head)).normalize();
                swing = swing.max(hang.distance(first));
            }
        }
    }
    assert!(swing > 0.02, "the hair swings: {swing}");
    std::fs::remove_dir_all(d).unwrap();
}

/// "rotation" copies the turn in the nodes' own axes, also between nodes that stand differently.
#[test]
fn copied_turns_between_nodes_with_other_axes() {
    let d = folder("copied");
    let (mut j, b, n) = body(1.0);
    let q = Quat::from_euler(glam::EulerRot::XYZ, 0.4, 1.1, -0.3);
    j["nodes"][n["twist"]]["rotation"] = json!(q.to_array());
    j["nodes"][n["twist"]]["extensions"] = json!({"VRMC_node_constraint": {"specVersion": "1.0", "constraint": {"rotation": {"source": n["leftHand"], "weight": 1.0}}}});
    let names: serde_json::Map<String, Value> = FULL.iter().take(18).map(|f| (f.0.to_string(), json!({"node": n[f.0]}))).collect();
    j["extensions"] = json!({"VRMC_vrm": {"specVersion": "1.0", "meta": {"name": "A", "authors": ["B"], "licenseUrl": "https://vrm.dev/licenses/1.0/"}, "humanoid": {"humanBones": names}}});
    j["extensionsUsed"] = json!(["VRMC_vrm", "VRMC_node_constraint"]);
    let p = save(&d, "a.vrm", j, b);
    let out = d.join("b.vrm");
    let first = open(&p);
    export(&out, &first.doc, &ExportOptions::default()).unwrap();
    for r in [&first, &open(&out)] {
        let (rig, o) = r.doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap();
        let a = &r.doc.armatures[o.data.name().unwrap()];
        // the hand's node turns by this in the file, in its own axes
        let turn = Quat::from_euler(glam::EulerRot::XYZ, 0.3, -0.5, 0.7);
        let genga = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        let hand = a.bones["J_leftHand"].rest_rotation();
        let mut doc = r.doc.clone();
        doc.object_mut(rig).unwrap().pose.bones.entry("J_leftHand".into()).or_default().rotation_quaternion = hand.inverse() * genga * turn * genga.inverse() * hand;
        let bones = Evaluator::new().range(&doc, &[rig], &[1.0]).unwrap()[0][0].bones.clone();
        let i = a.bones.get_index_of("J_twist").unwrap();
        // rest rotation of the node, then the copied turn, against what the bone did from its rest pose
        let did = Quat::from_mat3a(&(bones[i].matrix3 * Mat3A::from_quat(a.bones[i].rest_rotation().inverse())));
        let want = genga * q * turn * q.inverse() * genga.inverse();
        assert!(did.angle_between(want) < 3e-3, "{did} {want}");
    }
    std::fs::remove_dir_all(d).unwrap();
}

/// Wrong values anywhere in the description of a file.
#[test]
fn damaged_values() {
    let d = folder("values");
    let mut fuzz = crate::fuzz::Fuzz::new(250);
    let all = d.join("all.glb");
    export(&all, &everything(), &ExportOptions { animations: true, ..Default::default() }).unwrap();
    fn count(v: &Value) -> usize {
        1 + match v { Value::Array(a) => a.iter().map(count).sum(), Value::Object(o) => o.values().map(count).sum(), _ => 0 }
    }
    fn nth<'a>(v: &'a mut Value, n: &mut usize) -> Option<&'a mut Value> {
        if *n == 0 {
            return Some(v);
        }
        *n -= 1;
        match v {
            Value::Array(a) => a.iter_mut().find_map(|x| nth(x, n)),
            Value::Object(o) => o.values_mut().find_map(|x| nth(x, n)),
            _ => None,
        }
    }
    for (name, p) in [("old", vrm0(&d)), ("new", vrm1(&d)), ("all", all)] {
        let bytes = std::fs::read(&p).unwrap();
        let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let json: Value = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
        let bin = bytes[28 + n..].to_vec();
        let total = count(&json);
        for round in 0..fuzz.rounds {
            let mut j = json.clone();
            for _ in 0..1 + fuzz.rng.index(3) {
                let mut at = 1 + fuzz.rng.index(total - 1);
                let new = [json!(null), json!(-1), json!(0), json!(1), json!(7), json!(4294967295u32), json!(1e30), json!(-0.5), json!("x"), json!([]), json!({}), json!([0, 0, 0, 0]), json!(true), json!(65536), json!([1e38, -1e38, 1e38])][fuzz.rng.index(15)].clone();
                if let Some(v) = nth(&mut j, &mut at) {
                    *v = new;
                }
            }
            let f = d.join("damaged.glb");
            std::fs::write(&f, glb(j, bin.clone()).unwrap()).unwrap();
            fuzz.attempt(&format!("{name} {round}"), &f);
        }
    }
    std::fs::remove_dir_all(d).unwrap();
    fuzz.finish();
}
