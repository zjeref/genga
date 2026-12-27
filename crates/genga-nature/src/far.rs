//! The picture for far away: the finished tree seen straight from one side, with its colours and the way it faces.

use crate::{paint::Picture, tree::Part};
use genga_core::*;
use rayon::prelude::*;

/// Looks along `into` at a square of `wide` metres whose lower middle is `foot`. The bark colour is one mean colour.
pub fn view(parts: &[(&Part, Option<&Picture>, Vec3)], into: Vec3, foot: Vec3, wide: f32, size: usize) -> Picture {
    let n = size * 2;
    let right = into.cross(Vec3::Z).normalize();
    // depth, then what is seen; each band of rows on its own
    let bands = 16;
    let rows = n / bands;
    let done: Vec<(Vec<Vec4>, Vec<Vec3>)> = (0..bands).into_par_iter().map(|band| {
        let (y0, y1) = (band * rows, (band + 1) * rows);
        let mut depth = vec![f32::MAX; n * rows];
        let mut color = vec![Vec4::ZERO; n * rows];
        let mut normal = vec![Vec3::Z; n * rows];
        for (part, picture, plain) in parts {
            for t in &part.near {
                let i = t.map(|i| i as usize);
                let p = i.map(|i| { let d = part.points[i] - foot; vec3((d.dot(right) / wide + 0.5) * n as f32, (1.0 - d.z / wide) * n as f32, d.dot(into)) });
                let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                let area = (p[1] - p[0]).truncate().perp_dot((p[2] - p[0]).truncate());
                if area.abs() < 1e-6 || hi.y < y0 as f32 || lo.y >= y1 as f32 { continue }
                for y in (lo.y.max(y0 as f32) as usize)..=(hi.y as usize).min(y1 - 1) {
                    for x in lo.x.max(0.0) as usize..=(hi.x.max(0.0) as usize).min(n - 1) {
                        let q = vec2(x as f32 + 0.5, y as f32 + 0.5);
                        let a = (p[1].truncate() - q).perp_dot(p[2].truncate() - q) / area;
                        let b = (p[2].truncate() - q).perp_dot(p[0].truncate() - q) / area;
                        let c = 1.0 - a - b;
                        if a < 0.0 || b < 0.0 || c < 0.0 { continue }
                        let z = p[0].z * a + p[1].z * b + p[2].z * c;
                        let at = (y - y0) * n + x;
                        if z >= depth[at] { continue }
                        let open = part.colors[i[0]][3] * a + part.colors[i[1]][3] * b + part.colors[i[2]][3] * c;
                        let seen = match picture {
                            Some(p) => { let v = p.at(part.uvs[i[0]] * a + part.uvs[i[1]] * b + part.uvs[i[2]] * c).0; if v.w < 0.4 { continue } v.truncate() }
                            None => *plain,
                        };
                        depth[at] = z;
                        color[at] = (seen * lerp(0.6, 1.0, open)).extend(1.0);
                        let m = (part.normals[i[0]] * a + part.normals[i[1]] * b + part.normals[i[2]] * c).normalize_or(-into);
                        normal[at] = vec3(m.dot(right), m.z, (-m.dot(into)).max(0.12)).normalize();
                    }
                }
            }
        }
        (color, normal)
    }).collect();
    let mut p = Picture::new(n, n);
    p.color = done.iter().flat_map(|d| d.0.iter().copied()).collect();
    p.normal = done.into_iter().flat_map(|d| d.1).collect();
    p.half()
}
