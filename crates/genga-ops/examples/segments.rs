//! segments <model> <out.png> [apart]: base colour, metal, roughness and the parts of a mesh.
use genga_core::*;
use genga_ops::{Session, json};
use genga_vision::views::*;
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let mut s = Session::new();
    if a[1].ends_with(".genga") { s = Session::open(&a[1])?.0; } else { s.call("scene.clear", json!({}))?; s.call("file.import", json!({ "path": a[1] }))?; }
    let list: Vec<String> = s.doc.objects.iter().filter(|(n, o)| matches!(o.data, ObjectData::Mesh(_)) && *n != "Cube").map(|(n, _)| n.clone()).collect();
    let e = s.eval();
    let rest = Body::of(&s.doc, &e, Some(&list));
    let apart: f32 = a.get(3).map_or(0.25, |x| x.parse().unwrap());
    let mut out = vec![];
    let views = |b: &Body, out: &mut Vec<image::RgbImage>| for t in [0.3f32, 1.7, 3.3] {
        let eye = Eye::around(rest.bounds.center(), (Quat::from_rotation_z(t) * Vec3::NEG_Y).with_z(0.12), rest.bounds.radius() * 0.95, glam::uvec2(460, 560), 0.3);
        out.push(draw(b, &eye, [70, 74, 84]).picture);
    };
    views(&rest, &mut out);
    for mode in 0..3 {
        let mut b = Body::of(&s.doc, &e, Some(&list));
        for p in &mut b.parts {
            let o = s.doc.object(&p.object)?.clone();
            let m = s.doc.mesh_of(&p.object)?.clone();
            println!("{} mats {:?} {:?}", p.object, o.materials, m.materials);
            let mats: Vec<Option<String>> = (0..m.materials.len().max(o.materials.len()).max(1)).map(|i| o.materials.get(i).cloned().flatten().or(m.materials.get(i).cloned().flatten())).collect();
            let map = |i: &str| -> Vec<f32> {
                let l: Vec<_> = mats.iter().map(|n| genga_io::paint::level(&s.doc, n.as_deref().unwrap_or(""), i, 1024)).collect();
                let uv = &m.uv_maps[0].data;
                (0..m.face_count()).map(|f| { let r = m.face_range(f); let n = r.len() as f32; l[m.material_of(f) as usize].at(r.map(|c| uv[c]).sum::<Vec2>() / n) }).collect()
            };
            let c: Vec<Vec3> = match mode {
                0 => map("Metallic").iter().map(|v| Vec3::splat(*v)).collect(),
                1 => map("Roughness").iter().map(|v| Vec3::splat(*v)).collect(),
                _ => {
                    let l: Vec<_> = mats.iter().map(|n| genga_io::paint::paint(&s.doc, n.as_deref().unwrap_or(""), 1024)).collect();
                    let uv = &m.uv_maps[0].data;
                    let col: Vec<Vec3> = (0..m.face_count()).map(|f| { let r = m.face_range(f); let n = r.len() as f32; let u = r.map(|c| uv[c]).sum::<Vec2>() / n; let p = &l[m.material_of(f) as usize]; p.picture.as_ref().map_or(p.color.truncate(), |i| { let q = i.get_pixel(((u.x.rem_euclid(1.0) * i.width() as f32) as u32).min(i.width() - 1), (((1.0 - u.y.rem_euclid(1.0)) * i.height() as f32) as u32).min(i.height() - 1)).0; vec3(q[0] as f32, q[1] as f32, q[2] as f32) / 255.0 }) }).collect();
                    let parts = genga_geo::parts::parts(&m, &genga_geo::parts::Parts { most: 60, least: 0.002, apart }, Some(&col));
                    println!("{} parts: {:?}", parts.len(), parts.iter().map(|p| (&*p.name, p.faces.len())).collect::<Vec<_>>());
                    let mut c = vec![Vec3::ZERO; m.face_count()];
                    for (i, p) in parts.iter().enumerate() { let mut r = Rng::new(i as u64 * 77 + 5); let k = Vec3::from(color::hsv_to_rgb([r.f32(), 0.4 + 0.5 * r.f32(), 0.35 + 0.6 * r.f32()])); p.faces.iter().for_each(|f| c[*f as usize] = k); }
                    c
                }
            };
            // flat colours: every triangle gets its own corners
            let rm = e.objects[&*p.object].render_mesh.clone().unwrap();
            let (mut at, mut nn, mut cc, mut tt) = (vec![], vec![], vec![], vec![]);
            for (t, tri) in p.tris.iter().enumerate() { let f = rm.tri_face[t] as usize; tt.push([at.len() as u32, at.len() as u32 + 1, at.len() as u32 + 2]); for v in tri { at.push(p.at[*v as usize]); nn.push(p.normal[*v as usize]); cc.push(c[f]); } }
            (p.at, p.normal, p.color, p.tris, p.uv) = (at, nn, cc, tt, vec![]);
            p.paint = p.paint.iter().map(|_| std::sync::Arc::new(genga_io::paint::Paint { color: Vec4::ONE, picture: None, vertex_colors: true })).collect();
        }
        views(&b, &mut out);
    }
    sheet(&out, 6).save(&a[2]).unwrap();
    Ok(())
}
