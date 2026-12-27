//! Films are written, read back and compared: colours, times, sound, sizes.
//! Reading back H.264, HEVC and AV1 needs an NVIDIA card or an installed ffmpeg; without them those
//! checks are left out.

use image::{Rgba, RgbaImage};
use genga_video::*;
use std::{path::PathBuf, sync::Arc};

fn file(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("films");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}
fn options(width: u32, height: u32, fps: f32) -> VideoOptions {
    VideoOptions { width, height, fps, quality: 10 }
}
fn fields(w: u32, h: u32) -> RgbaImage {
    let step = [0u8, 90, 180, 255];
    RgbaImage::from_fn(w, h, |x, y| {
        let k = (x * 8 / w + y * 8 / h * 8) as usize;
        Rgba([step[k % 4], step[k / 4 % 4], step[k / 16], 255])
    })
}
/// Largest difference in the middle of the 64 fields.
fn worst(a: &RgbaImage, b: &RgbaImage) -> u8 {
    let (w, h) = a.dimensions();
    let at = |k: u32| ((k % 8 * 2 + 1) * w / 16, (k / 8 * 2 + 1) * h / 16);
    (0..64).map(at).flat_map(|(x, y)| (0..3).map(move |c| (x, y, c))).map(|(x, y, c)| a.get_pixel(x, y)[c].abs_diff(b.get_pixel(x, y)[c])).max().unwrap()
}

#[test]
fn colours() {
    let p = fields(320, 240);
    for (name, codec) in [("c.mp4", None), ("c-hevc.mp4", Some(Codec::Hevc)), ("c-av1.mp4", Some(Codec::Av1)), ("c.mov", None), ("c.webm", None), ("c.gif", None), ("c.webp", None), ("c.apng", None)] {
        let f = file(name);
        let mut v = match VideoWriter::create_with(&f, &options(320, 240, 30.0), None, codec) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{name} left out: {e}");
                continue;
            }
        };
        let by = v.encoder_name();
        // turned round halfway, so that a mixed-up order shows
        let q = image::imageops::rotate180(&p);
        (0..20).for_each(|i| v.write(if i < 11 { &p } else { &q }).unwrap());
        v.finish().unwrap();
        let mut m = match Movie::open(&f) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{name} not checked: {e}");
                continue;
            }
        };
        let i = m.info();
        assert_eq!((i.width, i.height), (320, 240), "{name}");
        // GIF counts in 1/100 s, animations in 1/1000 s
        assert!((i.seconds - 20.0 / 30.0).abs() < 0.006, "{name}: {i:?}");
        for k in [0, 5, 10, 11, 19, 3, 12] {
            let d = worst(if k < 11 { &p } else { &q }, &m.at((k as f64 + 0.5) / 30.0).unwrap());
            assert!(d <= 3, "{name} by {by}, picture {k}: a colour is off by {d}");
        }
    }
}

/// A flash and a beep every half second must sit at the same moment in the finished file.
#[test]
fn sound_and_picture_together() {
    for name in ["s.mp4", "s.webm", "s.mov"] {
        let (f, fps, n) = (file(name), 23.976f32, 60);
        let real = 24000.0 / 1001.0;
        let samples = (n as f64 / real * 48000.0) as usize;
        let beep = |i: usize| {
            let k = (i as f64 / 48000.0 * real) as usize; // picture at this sample
            if k % 12 == 5 { (i as f32 * 0.4).sin() * 0.6 } else { 0.0 }
        };
        let left: Vec<f32> = (0..samples).map(beep).collect();
        let sound = Audio { rate: 48000, right: left.clone(), left };
        let mut v = VideoWriter::create_with(&f, &options(320, 180, fps), Some(Arc::new(sound)), None).unwrap();
        (0..n).for_each(|k| v.write(&RgbaImage::from_pixel(320, 180, if k % 12 == 5 { Rgba([255; 4]) } else { Rgba([20, 20, 20, 255]) })).unwrap());
        v.finish().unwrap();

        let a = Audio::load(&f).unwrap();
        assert!((a.left.len() as i64 - samples as i64).abs() <= 1, "{name}: {} samples, expected {samples}", a.left.len());
        let level = |k: usize| {
            let (s, e) = ((k as f64 / real * 48000.0) as usize + 200, ((k + 1) as f64 / real * 48000.0) as usize - 200);
            a.left[s..e].iter().map(|v| v * v).sum::<f32>() / (e - s) as f32
        };
        let mut m = match Movie::open(&f) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{name} not checked: {e}");
                continue;
            }
        };
        assert!((m.info().seconds as f64 - n as f64 / real).abs() < 0.002 && (m.info().fps - fps).abs() < 0.03, "{:?}", m.info());
        for k in 0..n {
            let white = m.at((k as f64 + 0.5) / real).unwrap().get_pixel(100, 100)[0] > 128;
            assert_eq!(white, k % 12 == 5, "{name}: picture {k}");
            assert_eq!(level(k) > 0.1, k % 12 == 5, "{name}: sound at picture {k}: {}", level(k));
        }
        // and to the sample: where the first beep starts
        let on = a.left.iter().position(|v| v.abs() > 0.1).unwrap() as i64;
        let want = (5.0 / real * 48000.0) as i64;
        assert!((on - want).abs() < 100, "{name}: beep at {on}, expected {want}");
    }
}

#[test]
fn odd_sizes_and_tiny_ones() {
    for (w, h) in [(321, 241), (1, 1), (7, 300), (33, 18)] {
        let f = file(&format!("o{w}x{h}.mp4"));
        let p = RgbaImage::from_pixel(w, h, Rgba([200, 60, 30, 255]));
        let mut v = VideoWriter::create(&f, &options(w, h, 24.0), None).unwrap();
        assert_eq!(v.notes().iter().any(|n| n.contains("even")), w % 2 + h % 2 > 0, "{w}x{h} {:?}", v.notes());
        (0..3).for_each(|_| v.write(&p).unwrap());
        assert!(v.write(&RgbaImage::new(w + 1, h)).is_err(), "a picture of another size");
        v.finish().unwrap();
        if let Ok(mut m) = Movie::open(&f) {
            let i = m.info();
            assert_eq!((i.width, i.height), (w.next_multiple_of(2), h.next_multiple_of(2)));
            let q = *m.at(0.05).unwrap().get_pixel(i.width - 1, i.height - 1);
            assert!((0..3).all(|c| q[c].abs_diff([200, 60, 30][c]) <= 3), "{q:?}: no dark edge");
        }
    }
}

#[test]
fn cancelled_and_wrong() {
    for name in ["x.mp4", "x.webm", "x.gif"] {
        let f = file(name);
        std::fs::write(&f, "the film from yesterday").unwrap();
        let mut v = VideoWriter::create(&f, &options(320, 180, 24.0), None).unwrap();
        (0..30).for_each(|_| v.write(&fields(320, 180)).unwrap());
        drop(v);
        assert_eq!(std::fs::read(&f).unwrap(), b"the film from yesterday");
        let left: Vec<_> = std::fs::read_dir(f.parent().unwrap()).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.starts_with(&format!(".{name}"))).collect();
        assert!(left.is_empty(), "{left:?}");
    }
    // two films under one name at once: both are finished, the later one stays
    let f = file("twice.mp4");
    let mut both = [16, 32].map(|w| VideoWriter::create(&f, &options(w * 10, 180, 24.0), None).unwrap());
    for _ in 0..5 { both.iter_mut().zip([160, 320]).for_each(|(v, w)| v.write(&fields(w, 180)).unwrap()) }
    for (v, w) in both.into_iter().zip([160, 320]) {
        v.finish().unwrap();
        assert_eq!(Movie::open(&f).unwrap().info().width, w);
    }
    let e = |name: &str, o: VideoOptions| VideoWriter::create(file(name), &o, None).err().unwrap().to_string();
    assert!(e("x.avi", options(320, 180, 24.0)).contains(".mp4"));
    assert!(e("x.mp4", options(0, 180, 24.0)).contains("width"));
    assert!(VideoWriter::create(file("e.mp4"), &options(320, 180, 24.0), None).unwrap().finish().is_err(), "no pictures");
    assert!(Movie::open(file("none.mp4")).is_err());
}

#[test]
fn sound_files() {
    // one second and a bit, exactly as long afterwards, and nothing moved
    let v: Vec<f32> = (0..50_001).map(|i| 0.5 * (i as f32 * 0.05).sin() * (i as f32 / 9000.0).sin()).collect();
    let a = Audio { rate: 48000, left: v.clone(), right: v.iter().map(|v| -v).collect() };
    for b in [Audio::decode(&a.to_m4a().unwrap()).unwrap(), Audio::decode(&a.to_wav()).unwrap()] {
        assert_eq!((b.rate, b.left.len()), (48000, a.left.len()));
        let e = b.left.iter().zip(&a.left).chain(b.right.iter().zip(&a.right)).map(|(x, y)| (x - y).powi(2)).sum::<f32>() / 100_002.0;
        assert!(e.sqrt() < 0.003, "{}", e.sqrt());
    }
    assert!(a.save("x.mp3").is_err() && Audio::silence(48000, 0).to_m4a().is_err());
}

#[test]
fn damaged_files_are_refused_or_read() {
    let v: Vec<f32> = (0..9000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    let a = Audio { rate: 48000, left: v.clone(), right: v };
    let f = file("d.mp4");
    let mut w = VideoWriter::create(&f, &options(64, 64, 24.0), Some(&a)).unwrap();
    (0..5).for_each(|_| w.write(&fields(64, 64)).unwrap());
    w.finish().unwrap();
    let mut rng = genga_core::Rng::new(5);
    let mut below = |n: usize| (rng.f32() * n as f32) as usize % n;
    for whole in [a.to_wav(), a.to_m4a().unwrap(), std::fs::read(&f).unwrap()] {
        assert!(Audio::decode(&whole).is_ok());
        for k in 0..400 {
            let mut b = whole.clone();
            if k % 4 == 0 {
                b.truncate(below(b.len()));
            }
            for _ in 0..below(12) {
                let at = below(b.len().clamp(1, 1500));
                if let Some(x) = b.get_mut(at) {
                    *x = [0, 255, below(256) as u8][k % 3];
                }
            }
            // no crash, and no sound out of nothing
            if let Ok(s) = Audio::decode(&b) {
                assert!(s.left.len() < 1_000_000 && s.left.iter().all(|v| v.is_finite()), "{}", s.left.len());
            }
        }
    }
}
