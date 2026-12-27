//! Does the skin hold when the model moves? Each bone is turned alone by 60 degrees: edges that get more than three
//! times as long are torn, and skin that follows a bone far away although another one is next to it has gone astray.

use super::*;
use crate::domains::anim::Weights;
use rayon::prelude::*;

/// One mesh in the space of the skeleton.
pub(super) struct Piece<'a> {
    pub mesh: &'a Mesh,
    pub at: Vec<Vec3>,
}

fn below(a: &Armature) -> Vec<Vec<bool>> {
    let up: Vec<Option<usize>> = a.bones.values().map(|b| b.parent.as_ref().and_then(|p| a.bones.get_index_of(p))).collect();
    (0..up.len()).map(|b| (0..up.len()).map(|mut i| loop { if i == b { break true } match up[i] { Some(p) => i = p, None => break false } }).collect()).collect()
}
/// The edges that tear when a bone turns.
fn torn(p: &Piece, w: &Weights, a: &Armature, moves: &[bool], bone: usize, size: f32) -> Vec<u32> {
    let b = &a.bones[bone];
    let along = (b.tail - b.head).normalize_or(Vec3::Z);
    let turn = Quat::from_axis_angle(if along.x.abs() > 0.8 { Vec3::Y } else { Vec3::X }, 60f32.to_radians());
    let to: Vec<Vec3> = p.at.iter().zip(&w.rows).map(|(q, r)| {
        let k: f32 = r.iter().filter(|r| moves[r.0 as usize]).map(|r| r.1).sum();
        if k == 0.0 { *q } else { *q + (b.head + turn * (*q - b.head) - *q) * k }
    }).collect();
    p.mesh.edges.iter().enumerate().filter(|(_, [x, y])| {
        let (x, y) = (*x as usize, *y as usize);
        // tiny edges count when the gap can be seen
        to[x].distance(to[y]) > 3.0 * p.at[x].distance(p.at[y]).max(0.002 * size)
    }).map(|e| e.0 as u32).collect()
}
fn turning(a: &Armature) -> Vec<usize> {
    a.bones.iter().enumerate().filter(|(_, (n, b))| b.use_deform && b.parent.is_some() && !n.eq_ignore_ascii_case("hips")).map(|(i, _)| i).collect()
}

/// Torn edges and vertices gone astray, counted for each bone; bones without any are left out. Models differ in how fine
/// they are, so also: torn edges for each 1000 edges, and how long they are together in cm.
pub(super) fn count(pieces: &[Piece], w: &[Weights], a: &Armature, size: f32) -> Value {
    let moves = below(a);
    let name = |b: usize| a.bones.get_index(b).unwrap().0.clone();
    let mut tears: BTreeMap<String, usize> = BTreeMap::new();
    let mut astray: BTreeMap<String, usize> = BTreeMap::new();
    let (mut edges, mut all, mut long) = (0, 0, 0.0);
    let bones: Vec<(usize, Vec3, Vec3)> = a.bones.values().enumerate().filter(|b| b.1.use_deform).map(|(i, b)| (i, b.head, b.tail)).collect();
    // eyes hold only their ball, whatever is next to it
    let eye: Vec<bool> = a.bones.keys().map(|n| n.ends_with("Eye")).collect();
    let far = |q: Vec3, b: &(usize, Vec3, Vec3)| { let d = b.2 - b.1; q.distance(b.1 + d * ((q - b.1).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0)) };
    for (p, w) in pieces.iter().zip(w) {
        for (b, n) in turning(a).into_par_iter().map(|b| (b, torn(p, w, a, &moves[b], b, size))).collect::<Vec<_>>() {
            if !n.is_empty() { *tears.entry(name(b)).or_default() += n.len(); }
            all += n.len();
            long += n.iter().map(|e| { let [x, y] = p.mesh.edges[*e as usize]; p.at[x as usize].distance(p.at[y as usize]) }).sum::<f32>();
        }
        edges += p.mesh.edge_count();
        let lost: Vec<usize> = (0..p.at.len()).into_par_iter().filter_map(|v| {
            let q = p.at[v];
            // the way to the bones that hold it, against the way to the nearest one
            let own: f32 = w.rows[v].iter().filter_map(|r| Some(far(q, bones.iter().find(|b| b.0 == r.0 as usize)?) * r.1)).sum();
            let near = bones.iter().filter(|b| !eye[b.0]).map(|b| (far(q, b), b.0)).min_by(|a, b| a.0.total_cmp(&b.0))?;
            (own > 3.0 * near.0 + 0.08 * size).then_some(near.1)
        }).collect();
        lost.into_iter().for_each(|b| *astray.entry(name(b)).or_default() += 1);
    }
    json!({ "torn_edges": tears, "astray": astray, "torn_per_1000": num(1000.0 * all as f32 / edges.max(1) as f32), "torn_cm": num(100.0 * long) })
}
