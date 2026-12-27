//! Images: reading files, wrapping, mip levels, the memory budget.

use super::*;
use images::{Pixels, decode, finish};
use image::{DynamicImage, ImageFormat, Rgb32FImage, RgbImage, RgbaImage, buffer::ConvertBuffer};
use std::{io::Cursor, path::Path};

fn packed(img: &DynamicImage, format: ImageFormat, name: &str, colorspace: ColorSpace) -> Image {
    let mut bytes = Cursor::new(vec![]);
    img.write_to(&mut bytes, format).unwrap();
    Image { filepath: name.into(), packed: bytes.into_inner().into(), colorspace, ..Default::default() }
}
fn png(img: RgbaImage, colorspace: ColorSpace) -> Image {
    packed(&img.into(), ImageFormat::Png, "x.png", colorspace)
}
fn with(images: Vec<(String, Image)>) -> EvalScene {
    EvalScene { images: images.into_iter().map(|(n, i)| (n, Arc::new(i))).collect(), ..Default::default() }
}
/// An image node called N. Somebody reads Alpha, otherwise Color is what shows over black.
fn node(extension: &str, interpolation: &str) -> Tree {
    let mut t = tree(&[("N", "ShaderNodeTexImage"), ("R", "NodeReroute")], &[["N", "Alpha", "R", "Input"]]);
    choose(&mut t, "N", "image", "I");
    choose(&mut t, "N", "extension", extension);
    choose(&mut t, "N", "interpolation", interpolation);
    t
}
fn at(u: f32, v: f32, footprint_uv: f32) -> ShadeInput {
    ShadeInput { uv: v2(u, v), footprint_uv, ..ShadeInput::NEUTRAL }
}

#[test]
fn every_file_format_gives_the_same_picture() {
    let base = RgbImage::from_fn(9, 5, |x, y| image::Rgb([(x * 28) as u8, (y * 60) as u8, ((x * y) * 7) as u8]));
    let light: Rgb32FImage = base.convert();
    let deep: image::ImageBuffer<image::Rgb<u16>, Vec<u16>> = base.convert();
    let whole = DynamicImage::from(base.clone());
    use ImageFormat::*;
    for (img, format, name, colorspace, error) in [
        (whole.clone(), Png, "a.png", ColorSpace::Srgb, 0.0),
        (whole.clone(), WebP, "a.webp", ColorSpace::Srgb, 0.0),
        (whole.clone(), Tga, "a.tga", ColorSpace::Srgb, 0.0),
        (whole.clone(), Bmp, "a.bmp", ColorSpace::Srgb, 0.0),
        (whole.clone(), Tiff, "a.tif", ColorSpace::NonColor, 0.0),
        (whole.clone(), Jpeg, "a.jpg", ColorSpace::Srgb, 0.12),
        (deep.clone().into(), Png, "a.png", ColorSpace::Srgb, 1e-6),
        (deep.into(), Tiff, "a.tiff", ColorSpace::NonColor, 1e-6),
        (light.clone().into(), Hdr, "a.hdr", ColorSpace::Linear, 0.005),
        (light.into(), OpenExr, "a.exr", ColorSpace::Linear, 1e-6),
    ] {
        let d = decode("a", &packed(&img, format, name, colorspace), Path::new(""), 1).unwrap();
        assert_eq!((d.width, d.height, d.alpha), (9, 5, false), "{format:?}");
        let floats = matches!(format, Hdr | OpenExr);
        assert_eq!(d.srgb, colorspace == ColorSpace::Srgb && !floats);
        let numbers: Vec<f32> = match d.pixels {
            Pixels::U8(p, 4) => p.iter().map(|x| *x as f32 / 255.0).collect(),
            Pixels::U16(p, 4) => p.iter().map(|x| *x as f32 / 65535.0).collect(),
            Pixels::F32(p, 4) => p,
            _ => panic!("{format:?}: not grey"),
        };
        let off = numbers.chunks_exact(4).zip(base.pixels()).flat_map(|(a, b)| (0..3).map(move |i| (a[i] - b.0[i] as f32 / 255.0).abs())).fold(0.0, f32::max);
        assert!(off <= error, "{format:?}: {off}");
    }
    let broken = Image { filepath: "a.png".into(), packed: b"not a picture".to_vec().into(), ..Default::default() };
    assert!(decode("a", &broken, Path::new(""), 1).is_err());
}

#[test]
fn edges_repeat_stop_mirror_or_end() {
    // left red, right green
    let img = RgbaImage::from_fn(2, 1, |x, _| image::Rgba(if x == 0 { [255, 0, 0, 255] } else { [0, 255, 0, 255] }));
    let sc = with(vec![("I".into(), png(img, ColorSpace::NonColor))]);
    // u = -0.25, 0.25, 0.75, 1.25, 1.75, 2.25; the red part
    let points = [-0.25, 0.25, 0.75, 1.25, 1.75, 2.25].map(|u| at(u, 0.5, 0.0));
    for (mode, red, there) in [("REPEAT", [0, 1, 0, 1, 0, 1], [1; 6]), ("EXTEND", [1, 1, 0, 0, 0, 0], [1; 6]), ("CLIP", [0, 1, 0, 0, 0, 0], [0, 1, 1, 0, 0, 0]), ("MIRROR", [1, 1, 0, 0, 1, 1], [1; 6])] {
        for filter in ["Closest", "Linear"] {
            let c = evaluate(&sc, &node(mode, filter), "N", "Color", &points).unwrap();
            let a = evaluate(&sc, &node(mode, filter), "N", "Alpha", &points).unwrap();
            assert_eq!(c.iter().map(|c| c[0].round() as i32).collect::<Vec<_>>(), red, "{mode} {filter}");
            assert_eq!(a.iter().map(|c| c[0].round() as i32).collect::<Vec<_>>(), there, "{mode} {filter}");
        }
    }
    // far away and broken coordinates
    for u in [1e6, -1e20, f32::INFINITY, f32::NAN] {
        assert!(evaluate(&sc, &node("REPEAT", "Cubic"), "N", "Color", &[at(u, 0.0, 0.0)]).unwrap()[0].iter().all(|x| x.is_finite()));
    }
}

#[test]
fn distant_pictures_blend_light_not_numbers() {
    // black and white squares, one texel each, and half of them see-through and red
    let squares = |x: u32, y: u32| (x + y) % 2 == 0;
    let bw = RgbaImage::from_fn(64, 64, |x, y| image::Rgba(if squares(x, y) { [255; 4] } else { [0, 0, 0, 255] }));
    let holes = RgbaImage::from_fn(64, 64, |x, y| image::Rgba(if squares(x, y) { [255, 0, 0, 0] } else { [0, 255, 0, 255] }));
    let sc = |i: &RgbaImage, c| with(vec![("I".into(), png(i.clone(), c))]);
    let look = |sc: &EvalScene, out: &str, width: f32| evaluate(sc, &node("REPEAT", "Linear"), "N", out, &[at(0.3, 0.7, width)]).unwrap()[0];
    for c in [ColorSpace::Srgb, ColorSpace::NonColor] {
        let sc = sc(&bw, c);
        for width in [0.05, 0.3, 1.0, 50.0] {
            let g = look(&sc, "Color", width);
            assert!((g[0] - 0.5).abs() < 0.004, "{c:?} {width}: {g:?}");
        }
    }
    let sc = sc(&holes, ColorSpace::Srgb);
    // the red of what cannot be seen does not bleed in
    let c = look(&sc, "Color", 1.0);
    assert!(c[0] < 1e-3 && (c[1] - 1.0).abs() < 0.01 && (look(&sc, "Alpha", 1.0)[0] - 0.5).abs() < 0.004, "{c:?}");
    // odd sizes lose nothing on the way down
    let odd = RgbaImage::from_fn(7, 3, |x, y| image::Rgba([((x * 3 + y) * 12) as u8, 0, 0, 255]));
    let mean = odd.pixels().map(|p| p.0[0] as f32 / 255.0).sum::<f32>() / 21.0;
    let p = finish(decode("a", &png(odd, ColorSpace::NonColor), Path::new(""), 1).unwrap());
    let last = p.bytes[p.desc.offset[p.desc.levels as usize - 1] as usize * 4] as f32 / 255.0;
    assert!((last - mean).abs() < 0.03, "{last} {mean}");
}

#[test]
fn pictures_shrink_to_the_budget_and_grow_back() {
    let noise = |k: u32| png(RgbaImage::from_fn(64, 64, |x, y| image::Rgba([(x * 7 + k) as u8, (y * 5) as u8, (x * y) as u8, 255])), ColorSpace::Srgb);
    let user = |n: &str| {
        let mut t = node("REPEAT", "Linear");
        choose(&mut t, "N", "image", n);
        t.links.push(LinkText(["N", "Color", "Out", "Surface"]).into());
        material(t)
    };
    let mut sc = with((0..3).map(|i| (format!("I{i}"), noise(i))).collect());
    for i in 0..3 {
        sc.materials.insert(format!("M{i}"), Arc::new(user(&format!("I{i}"))));
    }
    let whole = 64 * 64 * 4 * 4 / 3;
    let widths = |s: &ShaderSet| (0..3).filter_map(|i| s.store.picture(i)).map(|p| p.desc.width).collect::<Vec<_>>();
    let mut s = ShaderSet { texture_budget: whole * 2, ..Default::default() };
    let w = s.update(&sc);
    assert!(w.len() == 1 && w[0].contains("textures need"), "{w:?}");
    assert_eq!(widths(&s).iter().filter(|w| **w == 32).count(), 2, "{:?}", widths(&s));
    let total: usize = (0..3).filter_map(|i| s.store.picture(i)).map(|p| p.bytes.len()).sum();
    assert!(total <= s.texture_budget);
    // the same again: nothing is loaded twice
    let version = s.texels_version;
    s.update(&sc);
    assert_eq!(s.texels_version, version);
    // room again
    sc.materials.shift_remove("M1");
    assert!(s.update(&sc).is_empty());
    assert_eq!(widths(&s), [64, 64]);
    assert!(s.store.picture(1).is_none() && s.texels_version > version);
}

#[test]
fn devices_get_each_picture_once_and_free_it() {
    let img = |r: u8| png(RgbaImage::from_pixel(4, 4, image::Rgba([r, 1, 2, 255])), ColorSpace::Srgb);
    let mut sc = with(vec![("I".into(), img(1)), ("J".into(), img(2))]);
    let user = |n: &str| {
        let mut t = node("REPEAT", "Linear");
        choose(&mut t, "N", "image", n);
        t.links.push(LinkText(["N", "Color", "Out", "Surface"]).into());
        Arc::new(material(t))
    };
    sc.materials.insert("A".into(), user("I"));
    sc.materials.insert("B".into(), user("J"));
    let mut memory: std::collections::HashMap<u64, Vec<u8>> = Default::default();
    let mut log = vec![];
    let mut s = ShaderSet::default();
    let mut send = |s: &mut ShaderSet| {
        log.clear();
        s.upload(&mut |key, bytes| {
            log.push((key, bytes.is_some()));
            Ok(match bytes {
                Some(b) => memory.entry(key).insert_entry(b.to_vec()).get().as_ptr() as u64,
                None => {
                    memory.remove(&key).expect("was there");
                    0
                }
            })
        })
        .unwrap();
        log.sort();
        log.clone()
    };
    s.update(&sc);
    assert_eq!(send(&mut s), [(0, true), (1, true), (2, true), (3, true)]);
    s.update(&sc);
    assert_eq!(send(&mut s), []);
    sc.materials.shift_remove("A");
    s.update(&sc);
    let sent = send(&mut s);
    assert!(sent.contains(&(2, false)) && !sent.contains(&(3, true)), "{sent:?}");
    sc.images.insert("J".into(), Arc::new(img(9)));
    s.update(&sc);
    assert_eq!(send(&mut s), [(1, true), (3, true)]);
}

#[test]
fn sequences_generated_and_missing_images() {
    let dir = std::env::temp_dir().join(format!("genga-images-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in 1..=3u8 {
        RgbaImage::from_pixel(2, 2, image::Rgba([f * 50, 0, 0, 255])).save(dir.join(format!("shot_{f:04}.png"))).unwrap();
    }
    let many = Image { filepath: "//shot_0001.png".into(), colorspace: ColorSpace::NonColor, frame_duration: 3, frame_start: 10, ..Default::default() };
    let mut sc = EvalScene { base_dir: dir.clone(), ..with(vec![("I".into(), many)]) };
    for (frame, value) in [(1.0, 50.0), (10.0, 50.0), (11.4, 100.0), (12.0, 150.0), (90.0, 150.0)] {
        sc.frame = frame;
        let c = evaluate(&sc, &node("REPEAT", "Linear"), "N", "Color", &[at(0.5, 0.5, 0.0)]).unwrap()[0];
        assert!((c[0] * 255.0 - value).abs() < 1e-3, "frame {frame}: {c:?}");
    }
    // a file that turns up later
    let one = Image { filepath: "late.png".into(), colorspace: ColorSpace::NonColor, ..Default::default() };
    let mut sc = EvalScene { base_dir: dir.clone(), ..with(vec![("I".into(), one)]) };
    let mut t = node("REPEAT", "Linear");
    t.links.push(LinkText(["N", "Color", "Out", "Surface"]).into());
    sc.materials.insert("M".into(), Arc::new(material(t)));
    let mut s = ShaderSet::default();
    let w = s.update(&sc);
    assert!(w.len() == 1 && w[0].contains("late.png"), "{w:?}");
    close(shade(&s, &ShadeInput::NEUTRAL).emission, [1.0, 0.0, 1.0], 1e-6);
    let version = s.texels_version;
    s.update(&sc);
    assert_eq!(s.texels_version, version);
    RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255])).save(dir.join("late.png")).unwrap();
    assert!(s.update(&sc).is_empty());
    close(shade(&s, &ShadeInput::NEUTRAL).emission, [0.0, 1.0, 0.0], 1e-6);
    std::fs::remove_dir_all(&dir).unwrap();
    // made on the spot
    let g = |uv_grid| Image { generated: Some(GeneratedImage { width: 256, height: 128, color: [0.5, 0.25, 1.0, 0.5], uv_grid }), ..Default::default() };
    let sc = with(vec![("I".into(), g(false))]);
    let c = evaluate(&sc, &node("REPEAT", "Linear"), "N", "Color", &[at(0.1, 0.9, 0.0)]).unwrap()[0];
    assert!((c[0] - 0.5).abs() < 0.005 && (c[1] - 0.25).abs() < 0.005 && c[2] == 1.0, "{c:?}");
    let sc = with(vec![("I".into(), g(true))]);
    let c = evaluate(&sc, &node("REPEAT", "Linear"), "N", "Color", &(0..64).map(|i| at(i as f32 / 64.0, 0.4, 0.0)).collect::<Vec<_>>()).unwrap();
    assert!(c.iter().any(|x| x[0] > 0.5) && c.iter().any(|x| x[0] < 0.05));
}
