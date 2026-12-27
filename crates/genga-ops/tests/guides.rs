//! film.guides: which pictures come out, that they fit onto each other, and what is said about camera and feet.
use image::GrayImage;
use genga_core::*;
use genga_ops::{Reply, Session};
use std::path::PathBuf;

/// Mira on a meadow, a ball that rolls, a house that stands; the camera travels evenly. 24 frames a second, frames 1 to 49.
fn session() -> Session {
    let mut s = Session::new();
    for (op, p) in [
        ("file.new", json!({ "empty": true })),
        ("scene.set", json!({ "fps": 24, "frame_start": 1, "frame_end": 49, "width": 1280, "height": 720 })),
        ("render.settings", json!({ "engine": "TOON", "device": "CPU", "samples": 1 })),
        ("object.add", json!({ "type": "plane", "name": "Meadow", "size": 30, "color": "#7fb64a" })),
        ("object.add", json!({ "type": "cube", "name": "House", "size": [2, 2, 3], "location": [-3, 5, 1.5], "color": "#c0a080" })),
        ("object.add", json!({ "type": "uv_sphere", "name": "Ball", "size": 0.6, "location": [1.5, 0, 0.3], "color": "#d03030" })),
        ("anim.keys", json!({ "object": "Ball", "path": "location.x", "keys": [[1, 1.0], [49, 1.8]] })),
        ("light.add", json!({ "type": "SUN", "name": "Sun", "rotation": [40, 20, 0] })),
        ("character.create", json!({ "name": "Mira", "preset": "girl", "location": [0, 0, 0] })),
        ("camera.add", json!({ "name": "Cam", "location": [0.4, -5, 1.4], "rotation": [85, 0, 4], "lens": 35 })),
        ("anim.keys", json!({ "object": "Cam", "path": "location.x", "keys": [[1, 0.2], [49, 0.6]], "interpolation": "linear" })),
    ] {
        s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
    }
    s
}
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("genga_guides_{}_{name}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    d
}
fn guides(s: &mut Session, mut p: Value) -> Reply {
    let o = p.as_object_mut().unwrap();
    for (k, v) in [("width", json!(256)), ("key_width", json!(256)), ("samples", json!(1))] { o.entry(k).or_insert(v); }
    s.call("film.guides", p.clone()).unwrap_or_else(|e| panic!("{p}: {e}"))
}
fn grey(d: &std::path::Path, file: &str) -> GrayImage {
    image::open(d.join(file)).unwrap_or_else(|e| panic!("{file}: {e}")).to_luma8()
}
/// Share of the picture that is white.
fn white(p: &GrayImage) -> f32 {
    p.pixels().map(|p| p.0[0] as f32 / 255.0).sum::<f32>() / (p.width() * p.height()) as f32
}

#[test]
fn a_whole_set_that_fits_together() {
    let (mut s, d) = (session(), folder("set"));
    let r = guides(&mut s, json!({ "path": d, "fps": 8, "keys": { "begin": 1, "end": 46 }, "things": ["Ball"] }));
    let v = &r.result;
    // 49 frames are 17 pictures at 8 a second: 1, 4, 7 ... 49
    assert_eq!((v["pictures"].as_u64(), v["size"].clone(), v["frames"].clone()), (Some(17), json!([256, 144]), json!([1.0, 49.0])));
    assert_eq!(v["folders"], json!(["plain", "place", "depth", "lines", "figure_depth", "figure_lines", "pose", "mask_Mira", "mask_Ball", "shadow_Mira", "shadow_Ball"]));
    for f in v["folders"].as_array().unwrap() {
        assert_eq!(std::fs::read_dir(d.join(f.as_str().unwrap())).unwrap().count(), 17, "{f}");
    }
    assert!(d.join("keys/begin.png").is_file() && d.join("keys/end.png").is_file());
    let read = |n: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(d.join(n)).unwrap()).unwrap() };
    let (camera, frames, joints) = (read("camera.json"), read("frames.json"), read("joints.json"));
    assert_eq!((camera.as_array().unwrap().len(), joints.as_array().unwrap().len()), (17, 17));
    assert_eq!((camera[1]["frame"].as_f64(), frames["keys"][1]["picture"].as_u64()), (Some(4.0), Some(16)));
    assert!(camera[16].get("slide_to_next").is_none() && camera[0]["slide_to_next"][0].as_f64().unwrap().abs() > 0.5, "{camera}");

    // where the picture differs from the empty place there is a person, a thing, or a shadow of theirs; and nowhere else
    let (plain, place) = (grey(&d, "plain/0009.png"), grey(&d, "place/0009.png"));
    let all: Vec<GrayImage> = ["mask_Mira", "mask_Ball", "shadow_Mira", "shadow_Ball"].iter().map(|n| grey(&d, &format!("{n}/0009.png"))).collect();
    assert!(white(&all[0]) > 0.02 && white(&all[1]) > 0.001 && white(&all[2]) > 0.001, "{:?}", all.iter().map(white).collect::<Vec<_>>());
    let (w, h) = plain.dimensions();
    let mut lost = 0;
    for y in 3..h - 3 {
        for x in 3..w - 3 {
            let other = plain.get_pixel(x, y).0[0].abs_diff(place.get_pixel(x, y).0[0]) > 24;
            // ink stands a little outside of the body
            let told = all.iter().any(|m| (y - 3..=y + 3).any(|y| (x - 3..=x + 3).any(|x| m.get_pixel(x, y).0[0] > 40)));
            if other && !told { lost += 1 }
        }
    }
    assert!(lost < 15, "{lost} pixels differ outside of all masks and shadows");
    // she stands in front of the meadow that is seen behind her, and the sky is black
    let depth = grey(&d, "depth/0009.png");
    let her: Vec<u8> = depth.pixels().zip(all[0].pixels()).filter(|x| x.1.0[0] == 255).map(|x| x.0.0[0]).collect();
    assert!(her.iter().map(|x| *x as f32).sum::<f32>() / her.len() as f32 > depth.get_pixel(w / 2, 2).0[0] as f32 + 60.0);
    assert_eq!(depth.get_pixel(w - 3, 2).0[0], 0);

    assert!(v["camera"].as_str().unwrap().contains("even"), "{}", v["camera"]);
    assert_eq!(v["feet"], "no foot slides while it stands");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);

    // a shorter one into the same folder leaves nothing of the longer one
    guides(&mut s, json!({ "path": d, "fps": 8, "pictures": 5, "sets": ["mask"], "things": ["Ball"], "keys": [1] }));
    assert_eq!(std::fs::read_dir(d.join("mask_Mira")).unwrap().count(), 5);
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_face_is_in_the_lines_and_the_place_can_stay_out() {
    let (mut s, d) = (session(), folder("face"));
    s.call("camera.add", json!({ "name": "Near", "location": [0, -1.4, 1.5], "rotation": [88, 0, 0], "lens": 50, "active": true })).unwrap();
    let sets = ["mask", "depth", "lines", "figure_depth", "figure_lines"];
    guides(&mut s, json!({ "path": d, "pictures": 1, "width": 832, "sets": ["mask", "depth", "lines", "figure_depth", "figure_lines", "pose"], "keys": [] }));
    let [mask, depth, lines, alone, ink] = sets.map(|n| grey(&d, &format!("{n}/0001.png")));
    let j: Value = serde_json::from_str(&std::fs::read_to_string(d.join("joints.json")).unwrap()).unwrap();
    let eyes: Vec<[f32; 2]> = [15, 14].iter().map(|k| { let p = &j[0]["people"]["Mira"]["seen"][*k]; [p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32] }).collect();
    let apart = (eyes[0][0] - eyes[1][0]).abs();
    assert!(apart > 40.0, "{eyes:?}");
    let around = |p: &GrayImage, [x, y]: [f32; 2], r: f32| {
        let v: Vec<f32> = p.enumerate_pixels().filter(|(a, b, _)| (*a as f32 - x).abs() < r && (*b as f32 - y).abs() < r).map(|x| x.2.0[0] as f32 / 255.0).collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    // open eyes with an iris, and a bare cheek
    for e in &eyes {
        let (eye, cheek) = (around(&lines, *e, 0.25 * apart), around(&lines, [e[0], e[1] + 0.62 * apart], 0.12 * apart));
        assert!(eye > 0.12 && cheek < 0.03, "eye {eye}, cheek {cheek}");
    }
    let (w, h) = mask.dimensions();
    let (mut place, mut other) = (0, 0);
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let m = |r: u32| (y - r..=y + r).flat_map(move |y| (x - r..=x + r).map(move |x| (x, y))).map(|(x, y)| mask.get_pixel(x, y).0[0]);
            if m(4).all(|v| v == 0) {
                assert_eq!((alone.get_pixel(x, y).0[0], ink.get_pixel(x, y).0[0]), (0, 0), "{x}, {y}");
                place += (depth.get_pixel(x, y).0[0] > 0) as u32;
            } else if m(1).all(|v| v == 255) && (alone.get_pixel(x, y) != depth.get_pixel(x, y) || ink.get_pixel(x, y) != lines.get_pixel(x, y)) {
                other += 1;
            }
        }
    }
    assert!(place > 1000 && other == 0, "{place}, {other}");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn what_moves_without_a_name_is_told() {
    let (mut s, d) = (session(), folder("moving"));
    let r = guides(&mut s, json!({ "path": d, "pictures": 5, "sets": ["mask", "place"], "keys": [1] }));
    assert_eq!(r.result["folders"], json!(["place", "mask_Mira", "mask_moving"]));
    assert!(r.warnings.iter().any(|w| w.contains("Ball moves too") && w.contains("scenery")), "{:?}", r.warnings);
    // as scenery it stays in the place, and one person has the plain name
    let r = guides(&mut s, json!({ "path": d, "pictures": 5, "sets": ["mask", "place"], "scenery": "Ball", "keys": [1] }));
    assert_eq!((r.result["folders"].clone(), r.warnings.len()), (json!(["place", "mask"]), 0));
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_jerk_and_a_slide_are_told() {
    let (mut s, d) = (session(), folder("faults"));
    s.call("anim.keys", json!({ "object": "Cam", "path": "location.x", "keys": [[1, 0.2], [22, 0.38], [25, 0.55], [28, 0.42], [49, 0.6]], "interpolation": "linear" })).unwrap();
    // she glides along like a chess piece
    s.call("anim.keys", json!({ "object": "Mira", "path": "location.x", "keys": [[1, 0], [25, 0], [49, 0.5]], "interpolation": "linear" })).unwrap();
    let r = guides(&mut s, json!({ "path": d, "fps": 8, "sets": ["pose"], "keys": [] }));
    let told = r.warnings.join("\n");
    assert!(told.contains("the camera jerks at pictures 8 to 10"), "{told}");
    assert!(told.contains("Mira's left foot slides 50 cm at pictures 9 to 17") && told.contains("Mira's right foot"), "{told}");
    assert!(r.result["camera"].as_str().unwrap().contains("it jerks") && r.result["feet"].as_str().unwrap().contains("slides"));
    // who walks does not slide
    let mut s = session();
    s.call("act.walk", json!({ "character": "Mira", "to": [1.2, 0], "frame_start": 1 })).unwrap();
    let r = guides(&mut s, json!({ "path": d, "fps": 12, "sets": ["pose"], "keys": [] }));
    assert_eq!(r.result["feet"], "no foot slides while it stands");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn twice_as_large_is_twice_as_good() {
    let (mut s, d) = (session(), folder("large"));
    for w in [416, 832] { guides(&mut s, json!({ "path": d.join(w.to_string()), "width": w, "pictures": 1, "sets": ["lines", "mask", "shadow", "pose"], "things": ["Ball"], "keys": [] })); }
    for n in ["lines", "mask_Mira", "shadow_Mira", "pose"] {
        let [a, b] = [416, 832].map(|w| grey(&d.join(w.to_string()), &format!("{n}/0001.png")));
        let (x, y) = (white(&a), white(&b));
        // lines grow with the picture: they cover the same share of it
        assert!((x / y - 1.0).abs() < 0.2, "{n}: {x} {y}");
        assert_eq!(b.width(), 832);
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn mistakes_are_explained() {
    let (mut s, d) = (session(), folder("mistakes"));
    s.call("camera.add", json!({ "name": "Second", "location": [3, -4, 1.4], "rotation": [85, 0, 40], "active": false })).unwrap();
    let mut fails = |p: Value, want: &str| {
        let mut q = p.clone();
        q["path"] = json!(d);
        let e = s.call("film.guides", q).expect_err(want).to_string();
        assert!(e.contains(want), "{p}: {e}");
    };
    fails(json!({ "pictures": 16 }), "4n+1 pictures: 13 or 17, not 16");
    fails(json!({ "pictures": 81 }), "at most 33 fit");
    fails(json!({ "sets": ["normals"] }), "shadow");
    fails(json!({ "keys": [100] }), "frame 100 is not in this shot");
    fails(json!({ "people": ["Ball"] }), "objects go into \"things\"");
    fails(json!({ "things": ["Watch"] }), "Watch");
    fails(json!({ "shot": "Shot 09" }), "shot.add makes one");
    fails(json!({ "frame_start": 40, "frame_end": 20 }), "before the first");
    fails(json!({ "near": 5, "far": 2 }), "must be more than near");
    fails(json!({ "width": 20 }), "64 to 4096");
    s.doc.scene_mut().markers.push(Marker { name: "cut".into(), frame: 20.0, camera: Some("Second".into()), ..Default::default() });
    let e = s.call("film.guides", json!({ "path": d })).unwrap_err().to_string();
    assert!(e.contains("cut at frame 20"), "{e}");
    assert!(!d.exists(), "nothing is written when the call is wrong");
}

#[test]
fn held_drawings_are_held_in_every_set() {
    let (mut s, d) = (session(), folder("twos"));
    s.call("act.walk", json!({ "character": "Mira", "to": [1.0, 0.0], "frame_start": 1 })).unwrap();
    s.call("scene.set", json!({ "figures_every": 2 })).unwrap();
    let r = guides(&mut s, json!({ "path": d, "fps": 24, "frame_start": 21, "frame_end": 25, "sets": ["mask", "pose", "depth"], "keys": [21], "width": 512 }));
    assert_eq!(r.result["drawings"], 3, "{}", r.result);
    let f: Value = serde_json::from_str(&std::fs::read_to_string(d.join("frames.json")).unwrap()).unwrap();
    assert_eq!(f["drawings"]["of_picture"], json!([1, 1, 2, 2, 3]));
    let j: Value = serde_json::from_str(&std::fs::read_to_string(d.join("joints.json")).unwrap()).unwrap();
    let body = |k: usize| j[k]["people"]["Mira"]["neck_hips_head_arms_legs"].clone();
    // a drawing stands where it is drawn; the camera hardly moves here
    assert_eq!(body(0), body(1));
    assert_ne!(body(1), body(2));
    assert_eq!(body(2), body(3));
}
