//! see <model file> <out.png> [views]: draw a model from all sides with the points the network finds.
use genga_core::*;
use genga_vision::{views::*, *};
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let r = genga_io::import(&a[1], &Default::default())?;
    let e = genga_eval::Evaluator::new().eval(&r.doc, 1.0, genga_eval::Quality::Viewport);
    let b = Body::of(&r.doc, &e, None);
    println!("{} triangles, {:?}", b.tri_count(), b.bounds);
    let n: usize = a.get(3).map_or(8, |n| n.parse().unwrap());
    let people = People::load(Default::default())?;
    let mut out = vec![];
    for i in 0..n {
        let t = i as f32 / n as f32 * std::f32::consts::TAU;
        let eye = Eye::around(b.bounds.center(), vec3(t.sin(), -t.cos(), 0.15), b.bounds.radius(), glam::uvec2(480, 640), 0.5);
        
        let v = draw(&b, &eye, [128, 128, 128]);
        let rect = Rect::around(b.bounds.corners().map(|c| eye.see(c).truncate()));
        let p = people.look(&v.picture, &rect)?;
        println!("   raw {}", [0usize,3,5,7,9,11,13,15,17,30,60,80,95,99,103,111,115,120,131].iter().map(|i| format!("{i}:{:.1}", p.score[*i])).collect::<Vec<_>>().join(" "));
        let mut img = v.picture;
        draw_person(&mut img, &p);
        out.push(img);
    }
    sheet(&out, 4).save(&a[2]).unwrap();
    Ok(())
}
