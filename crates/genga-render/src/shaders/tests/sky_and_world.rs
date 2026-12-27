//! The background: baked picture, sun disc, camera tricks, skies.

use super::*;

fn world(nodes: &[(&str, &str)], links: &[[&str; 4]]) -> Tree {
    let mut t = tree(nodes, links);
    t.nodes["Out"] = Node::new("ShaderNodeOutputWorld").unwrap();
    t.nodes.insert("B".into(), Node::new("ShaderNodeBackground").unwrap());
    t.links.push(LinkText(["B", "Background", "Out", "Surface"]).into());
    t
}
fn bake(t: Tree) -> (ShaderSet, WorldInfo) {
    let sc = EvalScene { world: Some(Arc::new(World { node_tree: t, ..Default::default() })), ..Default::default() };
    let mut s = ShaderSet::default();
    let w = s.update(&sc);
    assert!(w.is_empty(), "{w:?}");
    let i = s.world.clone();
    (s, i)
}
/// Light from everywhere: the integral of the picture over the ball.
fn total(w: &WorldInfo) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for y in 0..w.height {
        let (a, b) = (y as f64 / w.height as f64 * std::f64::consts::PI, (y + 1) as f64 / w.height as f64 * std::f64::consts::PI);
        let solid = (a.cos() - b.cos()) * std::f64::consts::TAU / w.width as f64;
        for p in &w.pixels[(y * w.width) as usize..][..w.width as usize] {
            for c in 0..3 {
                sum[c] += p[c] as f64 * solid;
            }
        }
    }
    sum
}
fn seen(s: &ShaderSet, d: [f32; 3], ray: u32) -> V3 {
    let host = s.on_host();
    unsafe { svm::world(&host.programs(), s.world.start, v3(d[0], d[1], d[2]).normalize(), &ShadeInput { ray, ..ShadeInput::NEUTRAL }) }
}

#[test]
fn plain_worlds_are_constant() {
    let (_, w) = bake(Tree::world_color([0.1, 0.2, 0.3], 2.0));
    assert_eq!(w.constant.map(|c| c.map(|x| (x * 1000.0).round())), Some([200.0, 400.0, 600.0]));
    assert!(w.pixels.is_empty() && w.sun.is_none());
    let mut s = ShaderSet::default();
    s.update(&EvalScene::default());
    assert_eq!(s.world.constant, Some([0.0; 3]));
}

#[test]
fn the_baked_picture_holds_the_light_of_the_world() {
    // (1 + x)^2, (1 + y)^2, (1 + z)^2 over the ball: 4 pi (1 + 1/3) each
    let mut t = world(&[("C", "ShaderNodeTexCoord"), ("A", "ShaderNodeVectorMath"), ("M", "ShaderNodeVectorMath")], &[["C", "Generated", "A", "Vector"], ["A", "Vector", "M", "Vector"], ["A", "Vector", "M", "Vector_001"], ["M", "Vector", "B", "Color"]]);
    t.nodes["A"].inputs.insert("Vector_001".into(), SocketValue::Vector([1.0; 3].into()));
    choose(&mut t, "M", "operation", "MULTIPLY");
    let (s, w) = bake(t);
    let want = 4.0 * std::f64::consts::PI * 4.0 / 3.0;
    for c in total(&w) {
        assert!((c / want - 1.0).abs() < 1e-4, "{c} {want}");
    }
    // and the picture is the right way round
    for d in [[0.3, 0.5, 0.8], [-0.9, 0.1, -0.2], [0.1, -0.7, 0.4]] {
        let l = v3(d[0], d[1], d[2]).normalize();
        let [u, v] = WorldInfo::uv([l.x, l.y, l.z]);
        let p = w.pixels[(v * w.height as f32) as usize * w.width as usize + (u * w.width as f32) as usize];
        close(seen(&s, d, RAY_DIFFUSE), [p[0], p[1], p[2]], 0.02);
        let back = WorldInfo::direction(u, v);
        close(l, back, 1e-5);
    }
}

#[test]
fn small_bright_lamps_in_a_picture_keep_their_power() {
    for (w, h) in [(300usize, 150usize), (1500, 750), (3000, 1500), (4096, 2048)] {
        let mut light = image::Rgb32FImage::from_pixel(w as u32, h as u32, image::Rgb([0.01; 3]));
        // three small suns
        for (x, y) in [(w / 7, h / 3), (w / 2, h / 2 + 1), (w * 4 / 5 + 1, h / 5)] {
            light.put_pixel(x as u32, y as u32, image::Rgb([5000.0, 4000.0, 3000.0]));
        }
        let mut want = 0.0;
        for (_, y, p) in light.enumerate_pixels() {
            let edge = |y: f64| (y / h as f64 * std::f64::consts::PI).cos();
            want += p.0[0] as f64 * (edge(y as f64) - edge(y as f64 + 1.0)) * std::f64::consts::TAU / w as f64;
        }
        let mut bytes = std::io::Cursor::new(vec![]);
        image::DynamicImage::from(light).write_to(&mut bytes, image::ImageFormat::OpenExr).unwrap();
        let mut t = world(&[("E", "ShaderNodeTexEnvironment")], &[["E", "Color", "B", "Color"]]);
        choose(&mut t, "E", "image", "I");
        let mut sc = EvalScene { world: Some(Arc::new(World { node_tree: t, ..Default::default() })), ..Default::default() };
        sc.images.insert("I".into(), Arc::new(Image { filepath: "i.exr".into(), packed: bytes.into_inner().into(), colorspace: ColorSpace::Linear, ..Default::default() }));
        let mut s = ShaderSet::default();
        let start = std::time::Instant::now();
        let warnings = s.update(&sc);
        assert!(warnings.is_empty(), "{warnings:?}");
        let got = total(&s.world)[0];
        println!("{w}x{h}: {:.4} of the light, {:?}", got / want, start.elapsed());
        assert!((got / want - 1.0).abs() < 0.03, "{w}x{h}: {got} instead of {want}");
    }
}

#[test]
fn the_camera_can_see_another_world_than_the_scene() {
    let mut t = tree(&[("L", "ShaderNodeLightPath"), ("Mix", "ShaderNodeMixShader"), ("A", "ShaderNodeBackground"), ("B", "ShaderNodeBackground")], &[["L", "Is Camera Ray", "Mix", "Fac"], ["A", "Background", "Mix", "Shader"], ["B", "Background", "Mix", "Shader_001"], ["Mix", "Shader", "Out", "Surface"]]);
    t.nodes["Out"] = Node::new("ShaderNodeOutputWorld").unwrap();
    paint(&mut t, "A", "Color", [1.0, 0.0, 0.0]);
    paint(&mut t, "B", "Color", [0.0, 0.0, 1.0]);
    let (s, w) = bake(t);
    assert_eq!(w.pixels[1234], [1.0, 0.0, 0.0, 1.0]);
    close(seen(&s, [0.0, 0.0, 1.0], RAY_CAMERA), [0.0, 0.0, 1.0], 1e-6);
    close(seen(&s, [0.0, 0.0, 1.0], RAY_GLOSSY), [1.0, 0.0, 0.0], 1e-6);
}

#[test]
fn the_sun_of_a_sky_is_reported_and_only_sharp_rays_see_it() {
    let mut t = world(&[("S", "ShaderNodeTexSky")], &[["S", "Color", "B", "Color"]]);
    let (height, turn) = (0.6f32, 0.8f32);
    choose(&mut t, "S", "sun_elevation", height);
    choose(&mut t, "S", "sun_rotation", turn);
    let (s, w) = bake(t.clone());
    let sun = w.sun.expect("the disc is on by default");
    // rotation turns from +Y to +X
    let d = [turn.sin() * height.cos(), turn.cos() * height.cos(), height.sin()];
    close(v3(sun.direction[0], sun.direction[1], sun.direction[2]), d, 1e-4);
    assert!((sun.angle - 0.545f32.to_radians()).abs() < 1e-4, "{}", sun.angle);
    let (sharp, soft) = (seen(&s, d, RAY_CAMERA), seen(&s, d, RAY_DIFFUSE));
    assert!(sharp.x > 1000.0 * soft.x && sun.radiance[0] > 1000.0 * soft.x, "{sharp:?} {soft:?}");
    assert!(w.pixels.iter().all(|p| p[0] < 100.0 && p[0] >= 0.0));
    // a turned sky has a turned sun
    let mut u = world(&[("S", "ShaderNodeTexSky"), ("C", "ShaderNodeTexCoord"), ("M", "ShaderNodeMapping")], &[["C", "Generated", "M", "Vector"], ["M", "Vector", "S", "Vector"], ["S", "Color", "B", "Color"]]);
    u.nodes["S"].props = t.nodes["S"].props.clone();
    u.nodes["M"].inputs.insert("Rotation".into(), SocketValue::Vector([0.0, 0.0, 0.5].into()));
    let turned = bake(u).1.sun.expect("found by searching").direction;
    let a = turn + 0.5;
    close(v3(turned[0], turned[1], turned[2]), [a.sin() * height.cos(), a.cos() * height.cos(), height.sin()], 1e-3);
    choose(&mut t, "S", "sun_disc", false);
    assert!(bake(t).1.sun.is_none());
}

#[test]
fn skies_stay_sane_at_any_setting() {
    for (kind, inputs, numbers) in [("ShaderNodeTexSky", vec![], vec!["sun_elevation", "sun_rotation", "altitude", "air_density", "dust_density", "aerosol_density", "ozone_density"]), ("GengaSkyAnime", vec!["Cloud Amount", "Cloud Scale", "Star Amount", "Sun Size"], vec![])] {
        let def = node_def(kind).unwrap();
        for value in [-1e6, -2.0, 0.0, 0.3, 1.0, 50.0, 1e6f32] {
            let mut t = world(&[("S", kind)], &[["S", "Color", "B", "Color"]]);
            for n in &numbers {
                if def.props.iter().any(|p| p.name == *n) {
                    choose(&mut t, "S", n, value);
                }
            }
            for n in &inputs {
                assert!(def.input(n).is_some(), "{n}");
                set(&mut t, "S", n, value);
            }
            let (s, w) = bake(t);
            assert!(w.pixels.iter().flatten().all(|x| x.is_finite() && *x >= 0.0));
            for d in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.3, 0.2, 0.01]] {
                let c = seen(&s, d, RAY_CAMERA);
                assert!(c.x >= 0.0 && (c.x + c.y + c.z).is_finite(), "{kind} {value} {d:?}: {c:?}");
            }
        }
    }
}
