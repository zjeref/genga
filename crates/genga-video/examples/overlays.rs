//! Draws every kind of strip over a painted backdrop: `overlays <folder> [width height] [name part]`.

use image::{Rgba, RgbaImage};
use genga_core::{Doc, json};
use genga_video::Overlay;
use std::time::Instant;

fn backdrop(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / h as f32, y as f32 / h as f32);
        let mid = w as f32 / h as f32 / 2.0;
        let sky = [90.0 + 150.0 * v, 140.0 + 60.0 * v, 230.0 - 60.0 * v];
        let hill = 0.68 + 0.06 * (u * 4.0).sin() + 0.02 * (u * 17.0).sin();
        let sun = ((u - mid * 1.4).powi(2) + (v - 0.3).powi(2)).sqrt();
        let mut c = sky;
        if sun < 0.09 { c = [255.0, 244.0, 200.0] } else if sun < 0.2 { let k = (0.2 - sun) / 0.11 * 0.6; c = std::array::from_fn(|i| c[i] + ([255.0, 230.0, 170.0][i] - c[i]) * k) }
        if v > hill { c = [40.0 + 20.0 * v, 96.0 + 40.0 * (1.0 - v), 70.0] }
        // somebody: head, hair, body
        let head = ((u - mid) / 0.085).powi(2) + ((v - 0.40) / 0.105).powi(2);
        let hair = ((u - mid) / 0.105).powi(2) + ((v - 0.37) / 0.12).powi(2);
        if (u - mid).abs() < 0.05 + (v - 0.5).max(0.0) * 0.38 && v > 0.48 { c = [196.0, 58.0, 66.0] }
        if hair < 1.0 { c = [48.0, 38.0, 72.0] }
        if head < 1.0 && v > 0.36 { c = [248.0, 214.0, 190.0] }
        for s in [-1.0, 1.0] { if ((u - mid - s * 0.035) / 0.012).powi(2) + ((v - 0.41) / 0.02).powi(2) < 1.0 { c = [30.0, 40.0, 90.0] } }
        Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255])
    })
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize, d: u32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h) = (n(1, 960), n(2, 540));
    let base = backdrop(w, h);
    let text = |v: genga_core::Value| { let mut b = json!({"type": "TEXT", "frame_start": 1, "frame_end": 49}); b.as_object_mut().unwrap().extend(v.as_object().unwrap().clone()); json!([b]) };
    let fx = |e: &str, v: genga_core::Value| { let mut b = json!({"type": "EFFECT", "effect": e, "frame_start": 1, "frame_end": 49}); b.as_object_mut().unwrap().extend(v.as_object().unwrap().clone()); json!([b]) };
    let all = [
        ("t-sub", text(json!({"text": "I never thought the wind would carry us this far from home, and yet here we are."}))),
        ("t-speaker", text(json!({"text": "Run! <i>Now!</i>", "speaker": "Haruka", "color": [1.0, 0.9, 0.4, 1.0]}))),
        ("t-box", text(json!({"text": "Boxed subtitle with <b>bold</b> words", "box_color": [0.0, 0.0, 0.0, 0.6], "outline": 0.0}))),
        ("t-title", text(json!({"text": "The Last Kite\nof Summer", "style": "TITLE", "size": 0.14}))),
        ("t-lower", text(json!({"text": "Mira Tanaka\nPilot, 3rd Air Rescue Wing", "style": "LOWER_THIRD", "size": 0.05, "box_color": [0.01, 0.012, 0.03, 0.75], "outline_color": [1.0, 0.35, 0.05, 1.0]}))),
        ("t-caption", text(json!({"text": "Three years earlier", "style": "CAPTION"}))),
        ("t-japanese", text(json!({"text": "風が強く吹いている。もう行かなきゃ!\nHello 世界"}))),
        ("t-arabic", text(json!({"text": "الريح تعرف الطريق إلى البيت 123"}))),
        ("t-hindi", text(json!({"text": "हवा घर का रास्ता जानती है। 🪁😀"}))),
        ("t-type", text(json!({"text": "Letters appear one by one", "typewriter": 48}))),
        ("e-focus", fx("FOCUS_LINES", json!({}))),
        ("e-focus-black", fx("FOCUS_LINES", json!({"color": [0, 0, 0, 1], "strength": 0.6}))),
        ("e-speed", fx("SPEED_LINES", json!({}))),
        ("e-impact", fx("IMPACT_FRAME", json!({"step": 100}))),
        ("e-impact2", fx("IMPACT_FRAME", json!({"step": 24}))),
        ("e-flash", fx("FLASH", json!({}))),
        ("e-shake", fx("SHAKE", json!({"strength": 2}))),
        ("e-zoom", fx("ZOOM_BLUR", json!({}))),
        ("e-film", fx("OLD_FILM", json!({}))),
        ("e-glitch", fx("GLITCH", json!({}))),
    ];
    let mut o = Overlay::default();
    for (name, strips) in all {
        if a.get(3).is_some_and(|p| !name.contains(&**p)) {
            continue;
        }
        let mut d = Doc::empty();
        d.scene_mut().strips = genga_core::file::from_value(json!({"genga": 1, "scene": {"strips": strips}})).map(|l| l.doc.scene.strips.clone()).unwrap();
        let mut p = base.clone();
        let t = Instant::now();
        let notes = o.draw(&mut p, &d, 25.0);
        let first = t.elapsed();
        let mut q = base.clone();
        o.draw(&mut q, &d, 25.0);
        let t = Instant::now();
        for _ in 0..10 {
            o.draw(&mut q, &d, 25.0);
        }
        println!("{name:15} first {:6.1} ms, then {:5.2} ms {notes:?}", first.as_secs_f32() * 1e3, t.elapsed().as_secs_f32() * 100.0);
        p.save(format!("{}/{name}.png", a[0])).unwrap();
    }
}
