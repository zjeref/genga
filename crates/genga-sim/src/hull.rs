//! Simple convex shapes around a model, for collisions in game engines.

use genga_core::*;
use rapier3d::{parry::transformation::vhacd::VHACDParameters, prelude as rp};

/// A closed convex solid of triangles.
#[derive(Clone, Debug, Default)]
pub struct Hull {
    pub points: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
}
impl Hull {
    pub fn volume(&self) -> f32 {
        let Some(c) = self.points.first() else { return 0.0 };
        self.faces.iter().map(|f| { let [a, b, d] = f.map(|i| self.points[i as usize] - *c); a.dot(b.cross(d)) }).sum::<f32>() / 6.0
    }
}
fn rv(v: Vec3) -> rp::Vector {
    rp::Vector::from_array(v.to_array())
}

/// The convex solid around points. It has at most 26 corners, so it can cut a little off round things.
pub fn hull(points: &[Vec3]) -> Option<Hull> {
    let points: Vec<Vec3> = points.iter().copied().filter(|p| p.is_finite()).collect();
    let b = Aabb::from_points(&points);
    let long = b.size().max_element();
    if points.is_empty() || long <= 0.0 {
        return None;
    }
    // looked at as if it were as long as wide, so that the corners of boards are found as well
    let size = b.size().max(Vec3::splat(long * 1e-3));
    let mut far: Vec<Vec3> = vec![];
    for i in 0..27 {
        let d = vec3((i % 3) as f32, (i / 3 % 3) as f32, (i / 9) as f32) - 1.0;
        if d != Vec3::ZERO {
            let p = *points.iter().max_by(|a, b| (**a / size).dot(d).total_cmp(&(**b / size).dot(d))).unwrap();
            if !far.iter().any(|f| f.distance(p) < long * 1e-4) {
                far.push(p);
            }
        }
    }
    // flat things get a thickness
    let thin = size.map(|s| if s <= long * 1.01e-3 { long * 0.005 } else { 0.0 });
    if thin != Vec3::ZERO {
        far = far.iter().flat_map(|p| [*p - thin, *p + thin]).collect();
    }
    let p: Vec<_> = far.iter().map(|p| rv(*p)).collect();
    let s = std::panic::catch_unwind(|| rp::SharedShape::convex_hull(&p)).ok().flatten()?;
    from_shape(&s)
}
/// The convex solid with all the corners it has: for a shape that somebody made, where a corner cut off makes a ramp
/// too steep to climb. With more than 64 points it is as `hull`.
pub fn hull_whole(points: &[Vec3]) -> Option<Hull> {
    let long = Aabb::from_points(points).size().max_element();
    let mut own: Vec<Vec3> = vec![];
    for p in points {
        if !p.is_finite() || own.len() > 64 { return hull(points) }
        if !own.iter().any(|q| q.distance(*p) < long * 1e-4) { own.push(*p) }
    }
    let p: Vec<_> = own.iter().map(|p| rv(*p)).collect();
    let whole = (4..=64).contains(&p.len()).then(|| std::panic::catch_unwind(|| rp::SharedShape::convex_hull(&p)).ok().flatten()).flatten();
    // flat ones get their thickness there
    whole.and_then(|s| from_shape(&s)).or_else(|| hull(points))
}
fn from_shape(s: &rp::SharedShape) -> Option<Hull> {
    let (p, faces) = s.as_convex_polyhedron()?.to_trimesh();
    let h = Hull { points: p.into_iter().map(|p| Vec3::from_array(p.to_array())).collect(), faces };
    (h.volume() > 0.0).then_some(h)
}
/// Up to `most` convex solids that together fill a hollow or branching model better than one.
pub fn hulls(points: &[Vec3], faces: &[[u32; 3]], most: usize) -> Vec<Hull> {
    let one = || hull(points).into_iter().collect::<Vec<_>>();
    if most <= 1 || faces.is_empty() {
        return one();
    }
    let p: Vec<_> = points.iter().map(|p| rv(*p)).collect();
    let made = std::panic::catch_unwind(|| rp::SharedShape::convex_decomposition_with_params(&p, faces, &VHACDParameters { max_convex_hulls: most as u32, resolution: 64, ..Default::default() }));
    let Ok(s) = made else { return one() };
    let mut out: Vec<Hull> = s.as_compound().into_iter().flat_map(|c| c.shapes()).filter_map(|(at, s)| {
        let h = from_shape(s)?;
        let turn = Quat::from_array(at.rotation.to_array());
        hull(&h.points.iter().map(|p| turn * *p + Vec3::from_array(at.translation.to_array())).collect::<Vec<_>>())
    }).collect();
    let all: f32 = out.iter().map(|h| h.volume()).sum();
    out.retain(|h| h.volume() > all * 0.005);
    if out.is_empty() { one() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shape_that_was_given_keeps_its_corners() {
        // a step of a spiral ramp: 0.17 up over 26 degrees, from 0.4 to 1.2 m
        let at = |r: f32, a: f32, z: f32| vec3(r * a.to_radians().cos(), r * a.to_radians().sin(), z);
        let top = [at(0.4, 40.0, 0.17), at(1.2, 40.0, 0.17), at(1.21, 53.0, 0.255), at(1.2, 66.0, 0.34), at(0.4, 66.0, 0.34)];
        let all: Vec<Vec3> = top.iter().flat_map(|p| [*p, *p - Vec3::Z * 0.1]).collect();
        let h = hull_whole(&all).unwrap();
        for p in &all { assert!(h.points.iter().any(|q| q.distance(*p) < 1e-3), "{p} is gone") }
        // more than a few: the outline is enough
        let many: Vec<Vec3> = (0..500).map(|i| at(1.0, i as f32 * 7.3, i as f32 * 0.002)).collect();
        assert!(hull_whole(&many).unwrap().points.len() <= 26);
        assert!(hull_whole(&[]).is_none());
    }
    #[test]
    fn boxes_and_corners() {
        let cube = |at: Vec3, s: Vec3| (0..8).map(move |i| at + s * vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32)).collect::<Vec<_>>();
        let h = hull(&cube(Vec3::ZERO, vec3(4.0, 0.2, 1.0))).unwrap();
        assert!(h.points.len() == 8 && h.faces.len() == 12 && (h.volume() - 0.8).abs() < 1e-4, "{h:?}");
        // a flat square is still a solid
        assert!(hull(&[Vec3::ZERO, Vec3::X, Vec3::Y, vec3(1.0, 1.0, 0.0)]).unwrap().volume() > 0.0);
        // an L of two boards is better as two
        let mut p = cube(Vec3::ZERO, vec3(2.0, 1.0, 0.2));
        p.extend(cube(vec3(0.0, 0.0, 0.2), vec3(0.2, 1.0, 1.8)));
        let side = [[0u32, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        let f: Vec<[u32; 3]> = side.iter().copied().chain(side.iter().map(|f| f.map(|i| i + 8))).collect();
        let many: f32 = hulls(&p, &f, 6).iter().map(Hull::volume).sum();
        assert!(many < hull(&p).unwrap().volume() * 0.6 && many > 0.6, "{many}");
    }
}
