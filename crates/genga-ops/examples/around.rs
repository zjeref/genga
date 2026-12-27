//! around <out.png> <model>...: every model from four sides, one row each, with its size and piece count.
use genga_core::*;
use genga_ops::{Session, json};
use genga_vision::views::*;
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let mut out = vec![];
    for f in &a[2..] {
        let mut s = Session::new();
        s.call("scene.clear", json!({}))?;
        if f.ends_with(".genga") { s = Session::open(f)?.0; } else { s.call("file.import", json!({ "path": f }))?; }
        let e = s.eval();
        let list: Vec<String> = s.doc.objects.iter().filter(|(n, o)| matches!(o.data, ObjectData::Mesh(_)) && *n != "Cube").map(|(n, _)| n.clone()).collect();
        let b = Body::of(&s.doc, &e, Some(&list));
        for n in &list {
            let m = s.doc.mesh_of(n)?;
            println!("{f}: {n} verts {} faces {} materials {:?} size {:?} min {:?}", m.vert_count(), m.face_count(), s.doc.object(n)?.materials.len(), b.bounds.size(), b.bounds.min);
        }
        if let Ok(w) = genga_vision::Words::load() {
            let w = w.around(&b)?;
            println!("  {:?}", w[..5].iter().map(|w| format!("{} ({}) {:.2}", w.word, w.kind, w.sure)).collect::<Vec<_>>());
        }
        for t in [0.0f32, 0.8, 1.571, 3.14] {
            let eye = Eye::around(b.bounds.center(), (Quat::from_rotation_z(t) * Vec3::NEG_Y).with_z(0.25), b.bounds.radius() * 0.95, glam::uvec2(400, 360), 0.3);
            out.push(draw(&b, &eye, [70, 74, 84]).picture);
        }
    }
    sheet(&out, 8).save(&a[1]).unwrap();
    Ok(())
}
