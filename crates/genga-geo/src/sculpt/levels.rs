//! Sculpting in levels: a rough mesh and finer ones on top of it. Work on the fine one goes along when
//! the rough one changes, and the other way round.
//!
//! Each level remembers how its points differ from the smoothly divided level below, in the directions
//! of that surface. That is why pores stay pores when an arm gets thicker.

use super::*;
use crate::subdiv::subdivide;

/// More levels than this do not fit into memory for any mesh worth sculpting.
pub const MOST_LEVELS: usize = 8;
/// Points a finest level may have.
const MOST_POINTS: usize = 12_000_000;

/// The level at work, and how many there are; `(0, 1)` for a plain mesh.
pub fn level_of(m: &Mesh) -> (usize, usize) {
    m.levels.as_ref().map_or((0, 1), |l| (l.below.len(), l.below.len() + 1 + l.above.len()))
}
fn divide(m: &Mesh, smooth: bool) -> Arc<Mesh> {
    subdivide(&Arc::new(Mesh { levels: None, primitive: None, ..m.clone() }), 1, if smooth { SubdivisionType::CatmullClark } else { SubdivisionType::Simple }, true)
}
/// Did somebody cut or join faces since the levels were made?
fn fits(low: &Mesh, high: &Mesh) -> Result<()> {
    if high.vert_count() == low.vert_count() + low.edge_count() + low.face_count() && high.face_count() == low.corner_count() {
        return Ok(());
    }
    Err(Error::invalid("faces of this mesh were added or removed since its levels were made, so they no longer fit together; keep what you see with mesh.levels {\"action\": \"flatten\"} and add new ones"))
}
/// Right, forward and up at every point of a surface.
fn axes(m: &Mesh) -> Vec<Mat3> {
    let n = m.vert_normals();
    let mut to = vec![Vec3::ZERO; m.vert_count()];
    for e in m.edges.iter() {
        for (a, b) in [(e[0], e[1]), (e[1], e[0])] {
            if to[a as usize] == Vec3::ZERO {
                to[a as usize] = m.positions[b as usize] - m.positions[a as usize];
            }
        }
    }
    n.into_par_iter().zip(to).map(|(n, t)| { let x = t.reject_from_normalized(n).normalize_or(n.any_orthonormal_vector()); Mat3::from_cols(x, n.cross(x), n) }).collect()
}
fn raise(base: &Mesh, detail: &[Vec3]) -> Vec<Vec3> {
    let a = axes(base);
    base.positions.par_iter().zip(a).zip(detail).map(|((p, a), d)| *p + a * *d).collect()
}
fn measure(base: &Mesh, high: &[Vec3]) -> Vec<Vec3> {
    let a = axes(base);
    base.positions.par_iter().zip(a).zip(high).map(|((p, a), h)| a.transpose() * (*h - *p)).collect()
}
/// A change of the fine points as the rough ones feel it: what is smaller than a rough face averages out.
fn coarser(low: &Mesh, fine: &[Vec3]) -> Vec<Vec3> {
    let (nv, ne) = (low.vert_count(), low.edge_count());
    let mut edge = vec![(Vec3::ZERO, 0f32); nv];
    for (i, e) in low.edges.iter().enumerate() {
        for v in e {
            edge[*v as usize].0 += fine[nv + i];
            edge[*v as usize].1 += 1.0;
        }
    }
    let mut face = vec![(Vec3::ZERO, 0f32); nv];
    for (i, f) in low.faces().enumerate() {
        for v in f {
            face[*v as usize].0 += fine[nv + ne + i];
            face[*v as usize].1 += 1.0;
        }
    }
    (0..nv).map(|v| {
        let (mut sum, mut w) = (fine[v], 1.0);
        for (x, k) in [(edge[v], 2.0), (face[v], 1.0)] {
            if x.1 > 0.0 {
                sum += x.0 / x.1 * k;
                w += k;
            }
        }
        sum / w
    }).collect()
}
/// Values at the rough points, spread evenly over the finer mesh.
fn finer<T: Copy + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>>(low: &Mesh, x: &[T]) -> Vec<T> {
    let mut out = x.to_vec();
    out.extend(low.edges.iter().map(|e| (x[e[0] as usize] + x[e[1] as usize]) * 0.5));
    out.extend(low.faces().map(|f| f[1..].iter().fold(x[f[0] as usize], |a, v| a + x[*v as usize]) * (1.0 / f.len() as f32)));
    out
}
fn minus(a: &[Vec3], b: &[Vec3]) -> Vec<Vec3> {
    a.iter().zip(b).map(|(a, b)| *a - *b).collect()
}
fn plus(a: &[Vec3], b: &[Vec3]) -> Vec<Vec3> {
    a.iter().zip(b).map(|(a, b)| *a + *b).collect()
}
fn mask_of(m: &Mesh) -> Option<Vec<f32>> {
    m.attributes.iter().find(|a| a.name == MASK && a.domain == Domain::Point).and_then(|a| match &a.data { AttributeData::Float(d) => Some(d.to_vec()), _ => None })
}
/// First small face of each rough one.
fn first_child(low: &Mesh) -> impl Iterator<Item = usize> + '_ {
    low.face_offsets.iter().take(low.face_count()).map(|o| *o as usize)
}

/// Put `count` finer levels on top and go to the finest. `smooth`: round the shape as usual; otherwise
/// it keeps its edges.
pub fn add_levels(m: &Mesh, count: usize, smooth: bool) -> Result<Mesh> {
    let (now, all) = level_of(m);
    if all - 1 + count > MOST_LEVELS {
        return Err(Error::invalid(format!("{} levels are the most; the mesh has {all}", MOST_LEVELS + 1)));
    }
    let mut m = go_to_level(m, all - 1).map_err(|e| if now == all - 1 { Error::invalid(e.to_string()) } else { e })?;
    if m.face_count() == 0 {
        return Err(Error::invalid("the mesh has no faces"));
    }
    for _ in 0..count {
        let points = m.vert_count() + m.edge_count() + m.face_count();
        if points > MOST_POINTS {
            return Err(Error::invalid(format!("the next level would have {:.1} million points, the most is {} million; start from a mesh with fewer faces (mesh.retopo)", points as f32 / 1e6, MOST_POINTS / 1_000_000)));
        }
        let high = divide(&m, smooth);
        let mut l = m.levels.take().map_or_else(SculptLevels::default, |l| (*l).clone());
        let n = high.vert_count();
        l.below.push(SculptLevel { mesh: Arc::new(Mesh { primitive: None, ..m }), detail: vec![Vec3::ZERO; n].into(), smooth });
        m = Mesh { levels: Some(Arc::new(l)), ..(*high).clone() };
    }
    Ok(m)
}
/// The mesh at another level, 0 is the roughest.
pub fn go_to_level(m: &Mesh, level: usize) -> Result<Mesh> {
    let (_, all) = level_of(m);
    if level >= all {
        return Err(Error::invalid(if all == 1 { "the mesh has no levels; add some with mesh.levels {\"action\": \"add\"}".into() } else { format!("there is no level {level}; they go from 0 to {}", all - 1) }));
    }
    let mut m = m.clone();
    while level_of(&m).0 > level {
        m = down(m)?;
    }
    while level_of(&m).0 < level {
        m = up(m)?;
    }
    Ok(m)
}
fn up(mut low: Mesh) -> Result<Mesh> {
    let mut l = (*low.levels.take().unwrap()).clone();
    let step = l.above.remove(0);
    fits(&low, &step.mesh)?;
    let base = divide(&low, step.smooth);
    let mut high = (*step.mesh).clone();
    let was = high.positions.to_vec();
    let now = raise(&base, &step.detail);
    // layers: what was added below is spread over the fine points, their own detail stays
    let mut keys: Vec<ShapeKey> = vec![];
    for k in &low.shape_keys {
        let change = minus(&k.positions, &low.positions);
        let offset = match high.shape_keys.iter().find(|h| h.name == k.name) {
            Some(h) => {
                let fine = minus(&h.positions, &was);
                let change = minus(&change, &coarser(&low, &fine));
                if change.iter().all(|c| c.length_squared() < 1e-14) { fine } else { plus(&fine, &finer(&low, &change)) }
            }
            None => finer(&low, &change),
        };
        keys.push(ShapeKey { name: k.name.clone(), positions: plus(&now, &offset).into() });
    }
    if let Some(k) = keys.first_mut() {
        k.positions = now.clone().into();
    }
    high.shape_keys = keys;
    high.positions = now.into();
    high.materials = low.materials.clone();
    match mask_of(&low) {
        Some(x) => write_mask(&mut high, &finer(&low, &x)),
        None => write_mask(&mut high, &[]),
    }
    let (g, h) = (face_groups(&low), face_groups(&high));
    let first: Vec<usize> = first_child(&low).collect();
    let spread = |f: &dyn Fn(usize) -> i32| -> Vec<i32> { (0..low.face_count()).flat_map(|i| std::iter::repeat_n(f(i), low.face_range(i).len())).collect() };
    if g.is_empty() || h.is_empty() || first.iter().zip(&g).any(|(c, g)| h[*c] != *g) {
        write_groups(&mut high, &if g.is_empty() { vec![] } else { spread(&|i| g[i]) });
    }
    if first.iter().enumerate().any(|(i, c)| high.material_of(*c) != low.material_of(i)) {
        high.face_material = spread(&|i| low.material_of(i) as i32).into_iter().map(|x| x as u32).collect::<Vec<_>>().into();
    }
    l.below.push(SculptLevel { mesh: Arc::new(low), ..step });
    high.levels = Some(Arc::new(l));
    Ok(high)
}
fn down(mut high: Mesh) -> Result<Mesh> {
    let mut l = (*high.levels.take().unwrap()).clone();
    let step = l.below.pop().unwrap();
    fits(&step.mesh, &high)?;
    let mut low = (*step.mesh).clone();
    // how the fine points moved since they were made from this level
    let was = raise(&divide(&low, step.smooth), &step.detail);
    let moved = minus(&high.positions, &was);
    let still = moved.iter().all(|d| d.length_squared() < 1e-14);
    if !still {
        low.positions = plus(&low.positions, &coarser(&low, &moved)).into();
    }
    low.shape_keys = high.shape_keys.iter().map(|k| ShapeKey { name: k.name.clone(), positions: plus(&low.positions, &coarser(&low, &minus(&k.positions, &high.positions))).into() }).collect();
    if let Some(k) = low.shape_keys.first_mut() {
        k.positions = low.positions.clone();
    }
    low.materials = high.materials.clone();
    write_mask(&mut low, &mask_of(&high).map(|x| x[..step.mesh.vert_count()].to_vec()).unwrap_or_default());
    let first: Vec<usize> = first_child(&step.mesh).collect();
    let g = face_groups(&high);
    write_groups(&mut low, &if g.is_empty() { vec![] } else { first.iter().map(|c| g[*c]).collect::<Vec<_>>() });
    low.face_material = if high.face_material.is_empty() { Buf::new() } else { first.iter().map(|c| high.material_of(*c)).collect::<Vec<_>>().into() };
    let detail = if still { step.detail } else { measure(&divide(&low, step.smooth), &high.positions).into() };
    l.above.insert(0, SculptLevel { mesh: Arc::new(high), detail, smooth: step.smooth });
    low.levels = Some(Arc::new(l));
    Ok(low)
}
