//! `mesh.loft`: light solids from outlines one after another.

use super::object::{Placement, place_new};
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

pub(crate) fn register(r: &mut Registry) {
    r.op("mesh.loft", loft);
}

/// Build a light solid from cross-sections one after another: bottle, barrel, stave, blade, horn, handle, column, ring. Few faces, exact sizes: `{"name": "Vase", "sides": 12, "sections": [[0, 0.1], [0.12, 0.2], [0.26, 0.07], [0.3, 0.1]]}` has height and width of each section.
#[derive(Deserialize, JsonSchema)]
struct Loft {
    /// from one end to the other: [height, width] or [height, width, depth], or {"at": [x, y, z], "size": width or [width, depth], "turn": degrees, "outline": [[x, y], ...]}. Width 0 is a point
    sections: Vec<Section>,
    /// "circle" (default), "square", or points [[x, y], ...] counter-clockwise seen from the end. With `size` 1 (default) points are metres
    outline: Option<Outline>,
    /// corners of a circle (default 12)
    sides: Option<u32>,
    /// the last section joins the first: a ring, a hoop, a frame. In the outline x then points away from the middle and y upwards
    #[serde(default)]
    closed: bool,
    /// close both ends (default true)
    caps: Option<bool>,
    /// true: every outline stays level. Default: it stands across the path through the `at` points, as on a horn or a handle
    #[serde(default)]
    level: bool,
    /// edges bent by more than this many degrees stay hard (default 40); 0 = all
    hard: Option<f32>,
    /// wood and brushed metal: the fibres run from the first section to the last (they follow the X axis of an object, so the object is turned and looks the same)
    #[serde(default)]
    grain: bool,
    /// existing material to use
    material: Option<String>,
    #[serde(flatten)]
    place: Placement,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Outline {
    Named(OutlineName),
    Points(Vec<[f32; 2]>),
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum OutlineName {
    Circle,
    Square,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Section {
    Short(Vec<f32>),
    Full {
        at: At,
        size: Option<Size>,
        turn: Option<f32>,
        /// another shape from here on, with as many points as the first one: a groove that runs out, a square foot that becomes round
        outline: Option<Vec<[f32; 2]>>,
    },
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(untagged)]
enum At {
    Height(f32),
    Point([f32; 3]),
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Size {
    One(f32),
    Two([f32; 2]),
}

fn loft(s: &mut Session, mut p: Loft) -> Result<Value> {
    let wrong = |t: String| Err(Error::invalid(t));
    if p.sections.len() < 2 || p.closed && p.sections.len() < 3 {
        return wrong(format!("\"sections\" has {} entries; a solid needs at least 2, a closed ring 3", p.sections.len()));
    }
    if let Some(m) = &p.material { s.doc.material(m)?; }
    let outline: Vec<Vec2> = match &p.outline {
        None | Some(Outline::Named(OutlineName::Circle)) => {
            let n = p.sides.unwrap_or(12);
            if !(3..=512).contains(&n) { return wrong(format!("\"sides\" is {n}; 3 to 512 are possible")) }
            (0..n).map(|i| Vec2::from_angle((i as f32 + 0.5) / n as f32 * std::f32::consts::TAU) * 0.5).collect()
        }
        Some(Outline::Named(OutlineName::Square)) => vec![vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(0.5, 0.5), vec2(-0.5, 0.5)],
        Some(Outline::Points(l)) if l.len() < 3 => return wrong("\"outline\" needs at least 3 points [x, y]".into()),
        Some(Outline::Points(l)) => l.iter().map(|p| Vec2::from(*p)).collect(),
    };
    let area: f32 = (0..outline.len()).map(|i| outline[i].perp_dot(outline[(i + 1) % outline.len()])).sum();
    let mut spots: Vec<(Vec3, Vec2, f32)> = vec![];
    let mut shapes: Vec<Vec<Vec2>> = vec![];
    for (i, x) in p.sections.iter().enumerate() {
        shapes.push(match x {
            Section::Full { outline: Some(o), .. } if o.len() == outline.len() => o.iter().map(|p| Vec2::from(*p)).collect(),
            Section::Full { outline: Some(o), .. } => return wrong(format!("the outline of section {i} has {} points and the first one {}; they need the same number", o.len(), outline.len())),
            _ => shapes.last().unwrap_or(&outline).clone(),
        });
        let v = match x {
            Section::Short(v) if v.len() == 2 || v.len() == 3 => (Vec3::Z * v[0], vec2(v[1], *v.get(2).unwrap_or(&v[1])), 0.0),
            Section::Short(v) => return wrong(format!("section {i} has {} numbers; it is [height, width] or [height, width, depth]", v.len())),
            Section::Full { at, size, turn, .. } => (
                match at { At::Height(z) => Vec3::Z * *z, At::Point(p) => Vec3::from(*p) },
                match size { None => Vec2::ONE, Some(Size::One(v)) => Vec2::splat(*v), Some(Size::Two(v)) => Vec2::from(*v) },
                turn.unwrap_or(0.0).to_radians(),
            ),
        };
        if !(v.0.is_finite() && v.1.is_finite() && v.2.is_finite()) { return wrong(format!("section {i} has a number that is none")) }
        spots.push(v);
    }
    // the outline lies in X and Y where the path goes up, and turns with it as little as possible
    let (k, n) = (spots.len(), outline.len());
    let mut frames = vec![Quat::IDENTITY; k];
    if !p.level {
        let way = |i: usize| {
            let (a, b) = if p.closed { ((i + k - 1) % k, (i + 1) % k) } else { (i.saturating_sub(1), (i + 1).min(k - 1)) };
            (spots[b].0 - spots[a].0).normalize_or_zero()
        };
        // first towards the far end, then along the path: a bent stave does not twist
        let main = (spots[k - 1].0 - spots[0].0).normalize_or(Vec3::Z);
        let mut last = if p.closed || main.dot(Vec3::Z) < -0.999 { Vec3::Z } else { main };
        let mut q = Quat::from_rotation_arc(Vec3::Z, last);
        for (i, f) in frames.iter_mut().enumerate() {
            let d = way(i);
            if d != Vec3::ZERO {
                // a path that goes down is a solid drawn from top to bottom, not one on its head
                let d = if i == 0 && d.dot(Vec3::Z) < -0.999 { Vec3::Z } else if last.dot(d) < -0.999 { last } else { d };
                q = Quat::from_rotation_arc(last, d) * q;
                last = d;
            }
            *f = q;
        }
        // a ring: x away from the middle, y up, whatever point it starts at
        let up: Vec3 = (0..k).map(|i| (spots[i].0 - spots[0].0).cross(spots[(i + 1) % k].0 - spots[0].0)).sum();
        if p.closed && up.length() > 1e-9 {
            let turns = up.normalize();
            let up = if turns.dot(vec3(0.02, -0.1, 1.0)) < 0.0 { -turns } else { turns };
            for (i, f) in frames.iter_mut().enumerate() {
                let x = way(i).cross(turns).normalize_or_zero();
                if x != Vec3::ZERO {
                    let z = x.cross(up).normalize();
                    *f = Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z));
                }
            }
        }
    }
    let mut points: Vec<Vec3> = vec![];
    let mut rows: Vec<Vec<u32>> = vec![];
    for (i, (at, size, turn)) in spots.iter().enumerate() {
        let first = points.len() as u32;
        if size.abs().max_element() < 1e-6 && !p.closed && (i == 0 || i == k - 1) {
            points.push(*at);
            rows.push(vec![first; n]);
        } else {
            points.extend(shapes[i].iter().map(|o| *at + frames[i] * Vec2::from_angle(*turn).rotate(*o * *size).extend(0.0)));
            rows.push((0..n as u32).map(|j| first + j).collect());
        }
    }
    let mut faces: Vec<Vec<u32>> = vec![];
    for i in 0..if p.closed { k } else { k - 1 } {
        let (a, b) = (&rows[i], &rows[(i + 1) % k]);
        for j in 0..n {
            let mut f = vec![a[j], a[(j + 1) % n], b[(j + 1) % n], b[j]];
            f.dedup();
            if f.len() > 1 && f[0] == f[f.len() - 1] { f.pop(); }
            if f.len() > 2 { faces.push(f) }
        }
    }
    if p.caps.unwrap_or(true) && !p.closed {
        if rows[0][0] != rows[0][1] { faces.push(rows[0].iter().rev().copied().collect()) }
        if rows[k - 1][0] != rows[k - 1][1] { faces.push(rows[k - 1].clone()) }
    }
    let mut m = Mesh::from_polygons(points, &faces, &[])?;
    // faces look outwards, whichever way the path or the outline was given
    let volume: f32 = (0..m.face_count()).map(|f| m.face_center(f).dot(m.face_normal_raw(f))).sum();
    if volume < 0.0 || p.closed && volume == 0.0 && area < 0.0 {
        for f in &mut faces { f.reverse() }
        m = Mesh::from_polygons(m.positions.to_vec(), &faces, &[])?;
    }
    if p.grain && !p.closed {
        let turn = Quat::from_rotation_arc(Vec3::X, (spots[k - 1].0 - spots[0].0).normalize_or(Vec3::X));
        m.positions.make_mut().iter_mut().for_each(|p| *p = turn.inverse() * *p);
        m.touch();
        let given = p.place.rotation.map_or(Vec3::ZERO, |r| r.0.map(f32::to_radians));
        let all = Quat::from_euler(EulerRot::ZYX, given.z, given.y, given.x) * turn;
        let (z, y, x) = all.to_euler(EulerRot::ZYX);
        p.place.rotation = Some(Xyz(vec3(x, y, z).map(f32::to_degrees)));
    }
    m.set_smooth_by_angle(p.hard.unwrap_or(40.0).clamp(0.0, 180.0).to_radians());
    if let Some(name) = p.material { m.materials = vec![Some(name)] }
    let triangles = m.tri_count();
    let data = s.doc.add_mesh(p.place.name.as_deref().unwrap_or("Loft"), m);
    let name = place_new(s, ObjectData::Mesh(data), "Loft", &p.place)?;
    let mut r = super::places(s, std::slice::from_ref(&name));
    r["triangles"] = json!(triangles);
    Ok(r)
}
