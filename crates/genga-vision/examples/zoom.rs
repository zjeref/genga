//! zoom <model file> <out.png>: hands and face close up, with the points of the small networks.
use genga_core::*;
use genga_vision::{views::*, *};
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let r = genga_io::import(&a[1], &Default::default())?;
    let e = genga_eval::Evaluator::new().eval(&r.doc, 1.0, genga_eval::Quality::Viewport);
    let b = Body::of(&r.doc, &e, None);
    let people = People::load(Need { parts: true, ..Default::default() })?;
    let mut out = vec![];
    for i in 0..4 {
        let t = [0.0f32, 0.6, -0.6, 3.14][i];
        let eye = Eye::around(b.bounds.center(), vec3(t.sin(), -t.cos(), 0.25), b.bounds.radius(), glam::uvec2(1440, 1920), 0.5);
        let v = draw(&b, &eye, [128, 128, 128]);
        let rect = Rect::around(b.bounds.corners().map(|c| eye.see(c).truncate()));
        let p = people.look(&v.picture, &rect)?;
        let crop = |c: Vec2, r: f32| Rect { min: c - r, max: c + r };
        let mut img = v.picture.clone();
        let mut boxes = vec![];
        for s in 0..2 {
            let (w, e) = (p.at[at::WRIST[s]], p.at[at::ELBOW[s]]);
            let arm = (w - e).length();
            let c = w + (w - e) * 0.35;
            let box_ = crop(c, arm * 0.5);
            let d = w - e;
            let m = people.hand(&v.picture, &box_, d.x.atan2(-d.y))?;
            println!("hand {s} {:.2}", m.mean_score(0..21));
            for f in 0..5 {
                let mut last = m.at[0];
                for k in 1 + f * 4..5 + f * 4 {
                    line(&mut img, last, m.at[k], [[255, 80, 80], [255, 200, 60], [90, 255, 90], [80, 200, 255], [230, 120, 255]][f], 1.2);
                    last = m.at[k];
                }
            }
            boxes.push(box_);
        }
        let f = Rect::around((at::FACE..at::FACE + 68).map(|i| p.at[i]));
        let m = people.face(&v.picture, &crop(f.center(), f.size().max_element() * 0.6), 0.0)?;
        println!("face {:.2}", m.mean_score(0..106));
        for (i, q) in m.at.iter().enumerate() {
            dot(&mut img, *q, 1.5, if i % 10 == 0 { [255, 60, 60] } else { [255, 255, 255] });
        }
        boxes.push(crop(f.center(), f.size().max_element() * 0.8));
        for b in boxes {
            let s = b.size().x.max(8.0) as u32;
            let c = image::imageops::crop_imm(&img, b.min.x.max(0.0) as u32, b.min.y.max(0.0) as u32, s, s).to_image();
            out.push(image::imageops::resize(&c, 420, 420, image::imageops::FilterType::Triangle));
        }
    }
    sheet(&out, 3).save(&a[2]).unwrap();
    Ok(())
}
