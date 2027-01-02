//! Strokes that bring their own vertices ("dynamic topology"): the surface under the brush gets
//! triangles of a wanted size before the stroke and again where the stroke stretched it.

use super::*;
use crate::{bvh::closest_on_triangle, edit::refine};

/// Vertices the last stroke moved, while [`stroke_with_detail`] is at work.
const MOVED: &str = ".genga_moved";

/// Triangles with sides of about `detail` in the part of the surface a stroke will touch.
pub fn refine_under(m: &Mesh, key: Option<usize>, brush: &Brush, points: &[Vec3], detail: f32) -> Result<Mesh> {
    let r = brush.radius * 1.1;
    let points = if brush.kind == Kind::Grab { &points[..points.len().min(1)] } else { points };
    let length: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let faces = (length * 2.0 + r * 3.0) * r * images(brush.symmetry).count() as f32 / (0.43 * detail * detail);
    if detail > 0.0 && faces > 4e6 {
        return Err(Error::invalid(format!("a detail of {detail} under this stroke means about {:.0} million triangles; use a bigger one", faces / 1e6)));
    }
    let step = (brush.radius * 0.5).max(1e-9);
    let mut path: Vec<Vec3> = points.iter().take(1).copied().collect();
    for w in points.windows(2) {
        let n = ((w[0].distance(w[1]) / step).ceil() as usize).clamp(1, 4096);
        path.extend((1..=n).map(|i| w[0].lerp(w[1], i as f32 / n as f32)));
    }
    let path: Vec<Vec3> = images(brush.symmetry).flat_map(|i| path.iter().map(move |p| *p * i)).collect();
    let whole = Aabb::from_points(&path);
    let reach = |b: &Aabb, q: Vec3| q.distance_squared(q.clamp(b.min, b.max)) <= r * r;
    refine(m, key, detail, |m, p, f| {
        let v = m.face_verts(f as usize);
        let at = |i: usize| p[v[i] as usize];
        let b = Aabb::from_points(v.iter().map(|v| &p[*v as usize]));
        if !(b.min.cmple(whole.max + r).all() && b.max.cmpge(whole.min - r).all()) {
            return false;
        }
        path.iter().any(|q| reach(&b, *q) && (2..v.len()).any(|i| closest_on_triangle(*q, [at(0), at(i - 1), at(i)]).distance_squared(*q) <= r * r))
    })
}

/// [`Sculptor::stroke`] on a surface that gets the vertices it needs, with sides of about `detail`.
/// Returns the new mesh and how far the furthest vertex went.
pub fn stroke_with_detail(m: &Mesh, key: Option<usize>, brush: Brush, pressed: Option<&Pressed>, points: &[(Vec3, f32)], detail: f32) -> Result<(Mesh, f32)> {
    let mut m = m.clone();
    // what is pulled out gets longer all the time and needs new vertices on the way; a hair more than
    // whole steps, or rounding would swallow the last dab of a piece
    let step = brush.radius * brush.spacing.clamp(0.02, 2.0);
    let parts = if matches!(brush.kind, Kind::SnakeHook | Kind::Nudge) { cut(points, step * ((0.4 / brush.spacing.clamp(0.02, 2.0)).ceil() + 1e-3)) } else { vec![points.to_vec()] };
    let mut far = 0f32;
    for part in parts {
        m = refine_under(&m, key, &brush, &part.iter().map(|p| p.0).collect::<Vec<_>>(), detail)?;
        let mut s = Sculptor::new(&m, key);
        s.press(pressed.cloned());
        let was = s.positions.clone();
        let changed = s.stroke(brush, &part);
        s.write(&mut m, key);
        let mut most = 0f32;
        let mut moved = vec![0f32; m.vert_count()];
        for v in &changed.verts {
            let d = was[*v as usize].distance(s.positions[*v as usize]);
            moved[*v as usize] = (d > 0.0) as u8 as f32;
            most = most.max(d);
        }
        // the tip goes on where the last piece left it
        far += most;
        if most > 0.0 {
            m.attributes.push(Attribute { name: MOVED.into(), domain: Domain::Point, data: AttributeData::Float(moved.into()) });
            let moved = |m: &Mesh, v: u32| m.attributes.iter().any(|a| a.name == MOVED && matches!(&a.data, AttributeData::Float(d) if d[v as usize] > 0.3));
            let r = refine(&m, key, detail, |m, _, f| m.face_verts(f as usize).iter().any(|v| moved(m, *v)));
            m = r?;
            m.attributes.retain(|a| a.name != MOVED);
        }
    }
    Ok((m, far))
}
/// Pieces of this length; each starts where the last one ended.
fn cut(points: &[(Vec3, f32)], length: f32) -> Vec<Vec<(Vec3, f32)>> {
    let total: f32 = points.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
    let length = length.max(total / 500.0).max(1e-9);
    let mut out = vec![vec![]];
    let mut gone = 0.0;
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            let from = points[i - 1];
            let way = from.0.distance(p.0);
            let mut at = length - gone;
            while at < way {
                let t = at / way;
                let q = (from.0.lerp(p.0, t), from.1 + (p.1 - from.1) * t);
                out.last_mut().unwrap().push(q);
                out.push(vec![q]);
                at += length;
            }
            gone = way - (at - length);
        }
        out.last_mut().unwrap().push(*p);
    }
    out.retain(|p| p.len() > 1);
    out
}
