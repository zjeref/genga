//! Moving points, sculpting, and everything a mesh carries: normals, marks, materials, colours, vertex
//! groups, shape keys.

use super::edit::{half, middle, one, up, yes};
use super::*;
use genga_geo::sculpt::{self, Brush, Kind as BrushKind, Lay, Pressed, Sculptor, stroke_with_detail};

const RAD: f32 = std::f32::consts::PI / 180.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Axes {
    #[default]
    World,
    /// along the axes of the object, still in metres
    Local,
    /// z = where the selection faces, x = level with the ground
    Normal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PivotWord {
    /// average of the selected vertices
    Median,
    /// middle of their box
    Bounds,
    /// origin of the object
    Origin,
    /// 3D cursor
    Cursor,
    /// every connected part about its own middle
    Individual,
}
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "\"pivot\" is median, bounds, origin, cursor, individual or a point [x, y, z]")]
enum Pivot {
    Word(PivotWord),
    Point([f32; 3]),
}
/// Move, turn and size a part of a mesh: first the size, then the rotation, then the move. With
/// `proportional` the surroundings follow softly. (To move whole objects use object.transform.)
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Transform {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// metres
    #[serde(rename = "move")]
    offset: Option<[f32; 3]>,
    /// degrees about x, y, z
    rotate: Option<[f32; 3]>,
    /// factors; -1 mirrors
    scale: Option<Xyz>,
    /// what stays in place when turning and sizing: median (default), bounds, origin, cursor,
    /// individual, or a point
    pivot: Option<Pivot>,
    /// the axes that `move`, `rotate` and `scale` mean
    #[serde(default)]
    space: Axes,
    proportional: Option<Soft>,
    /// change only this shape key
    shape_key: Option<String>,
}
fn transform(s: &mut Session, p: Transform) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    let (offset, turn, size) = (Vec3::from(p.offset.unwrap_or_default()), Vec3::from(p.rotate.unwrap_or_default()), p.scale.map_or(Vec3::ONE, |x| x.0));
    if p.offset.is_none() && p.rotate.is_none() && p.scale.is_none() {
        return Err(Error::invalid("nothing to do; pass \"move\", \"rotate\" or \"scale\""));
    }
    finite("move", offset.to_array())?;
    finite("rotate", turn.to_array())?;
    finite("scale", size.to_array())?;
    let m = &w.mesh;
    let key = key_index(m, &p.shape_key)?;
    let on = w.flags(&p.select, Domain::Point, NONE)?;
    let chosen: Vec<u32> = (0..on.len() as u32).filter(|v| on[*v as usize]).collect();
    let at = shape(m, key);
    let weight = match &p.proportional {
        Some(s) => influence(m, &on, &s.get()?),
        None => on.iter().map(|b| *b as u8 as f32).collect(),
    };
    let faces = |on: &dyn Fn(usize) -> bool| -> Quat {
        let picked = w.resolve(&p.select, NONE).mask(&Topo::new(m), Domain::Face, &w.cx).unwrap_or_default();
        let mut n: Vec3 = (0..m.face_count()).filter(|f| picked[*f] && on(m.face_verts(*f)[0] as usize)).map(|f| m.face_normal_raw(f)).sum();
        if n.length() < 1e-12 {
            let vn = m.vert_normals();
            n = chosen.iter().filter(|v| on(**v as usize)).map(|v| vn[*v as usize]).sum();
        }
        let z = n.normalize_or(Vec3::Z);
        let x = Vec3::Z.cross(z).try_normalize().unwrap_or(Vec3::X);
        Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z))
    };
    let how = |axes: Quat, pivot: Vec3| Move { translation: axes * offset, rotation: axes * euler_to_quat(turn * RAD, RotationMode::Xyz) * axes.inverse(), scale: size, pivot, axes };
    let axes = |on: &dyn Fn(usize) -> bool| match p.space {
        Axes::World => Quat::IDENTITY,
        Axes::Local => Affine3A::from_mat3(w.basis.into()).to_scale_rotation_translation().1,
        Axes::Normal => faces(on),
    };
    let new: Vec<Vec3> = if p.pivot == Some(Pivot::Word(PivotWord::Individual)) {
        let (group, centers) = selected_islands(&Mesh { positions: at.clone().into(), ..m.clone() }, &on);
        if centers.len() > 2000 && p.space == Axes::Normal {
            return Err(Error::invalid(format!("{} separate parts with a normal space each; select fewer", centers.len())));
        }
        let moves: Vec<Move> = centers.iter().enumerate().map(|(i, c)| how(axes(&|v| group[v] == i as u32), *c)).collect();
        // others follow the nearest part
        let tree = p.proportional.is_some().then(|| PointTree::new(chosen.iter().map(|v| (at[*v as usize], *v))));
        (0..at.len())
            .map(|v| {
                let g = if on[v] { group[v] } else { tree.as_ref().filter(|_| weight[v] > 0.0).and_then(|t| t.nearest(at[v], f32::INFINITY)).map_or(u32::MAX, |n| group[n.0 as usize]) };
                moves.get(g as usize).map_or(at[v], |m| m.apply(at[v], weight[v]))
            })
            .collect()
    } else {
        let pivot = match p.pivot {
            Some(Pivot::Point(q)) => { finite("pivot", q)?; w.point(q.into()) }
            Some(Pivot::Word(PivotWord::Origin)) => Vec3::ZERO,
            Some(Pivot::Word(PivotWord::Cursor)) => w.point(s.doc.scene.cursor_location),
            Some(Pivot::Word(PivotWord::Bounds)) => Aabb::from_points(chosen.iter().map(|v| &at[*v as usize])).center(),
            _ => middle(&Mesh { positions: at.clone().into(), ..Default::default() }, &chosen),
        };
        let by = how(axes(&|_| true), pivot);
        at.iter().zip(&weight).map(|(p, w)| by.apply(*p, *w)).collect()
    };
    let mut out = m.clone();
    set_shape(&mut out, key, new);
    // a mirrored part would be inside out
    if size.x * size.y * size.z < 0.0 && key.is_none() {
        let turn: Vec<u32> = (0..m.face_count() as u32).filter(|f| m.face_verts(*f as usize).iter().all(|v| on[*v as usize])).collect();
        out = flip(&out, &turn);
    }
    let moved = weight.iter().filter(|w| **w > 0.0).count();
    if p.select.is_some() {
        select_verts(&mut out, &w, &p.select)?;
    }
    let mut r = w.store(s, out)?;
    r["moved"] = json!(moved);
    Ok(r)
}
/// Leave what the operator worked on selected.
fn select_verts(m: &mut Mesh, w: &Work, sel: &Option<Select>) -> Result<()> {
    if w.resolve(sel, Missing::Any).domain().is_some() {
        let r = w.region(sel, Missing::Any)?;
        select::set_elements(m, &r.verts, &r.edges, &r.faces);
    } else {
        select::set_selection(m, &w.flags(sel, Domain::Point, Missing::Any)?, Domain::Point);
    }
    Ok(())
}
/// Positions in, positions out, for operators that only move vertices.
fn reshape(s: &mut Session, w: Work, select: &Option<Select>, key: &Option<String>, soft: &Option<Soft>, f: impl FnOnce(&Mesh, &[Vec3], &[f32]) -> Vec<Vec3>) -> Result<Value> {
    let m = &w.mesh;
    let key = key_index(m, key)?;
    let on = w.flags(select, Domain::Point, Missing::Any)?;
    let weight: Vec<f32> = match soft {
        Some(s) => influence(m, &on, &s.get()?),
        None => on.iter().map(|b| *b as u8 as f32).collect(),
    };
    let at = shape(m, key);
    let new = f(m, &at, &weight);
    let (mut moved, mut most) = (0, 0f32);
    for (a, b) in at.iter().zip(&new) {
        let d = a.distance(*b);
        moved += (d > 0.0) as usize;
        most = most.max(d);
    }
    let mut out = m.clone();
    set_shape(&mut out, key, new);
    if select.is_some() {
        select_verts(&mut out, &w, select)?;
    }
    let mut r = w.store(s, out)?;
    r["moved"] = json!(moved);
    r["furthest"] = json!(most);
    Ok(tidy(r))
}

/// Even out bumps by pulling vertices towards their neighbours.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Smooth {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// 0 to 1 per round
    #[serde(default = "half")]
    factor: f32,
    #[serde(default = "one")]
    iterations: u32,
    /// smooth without shrinking
    #[serde(default)]
    keep_volume: bool,
    /// leave open borders where they are
    #[serde(default)]
    pin_borders: bool,
    proportional: Option<Soft>,
    shape_key: Option<String>,
}
fn smooth(s: &mut Session, p: Smooth) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("factor", [p.factor])?;
    at_most("iterations", p.iterations, 10_000)?;
    reshape(s, w, &p.select, &p.shape_key, &p.proportional, |m, at, weight| smooth_positions(m, at, weight, p.factor.clamp(-1.0, 1.0), p.iterations, p.keep_volume, p.pin_borders))
}

/// Shrink or fatten: move vertices along their normals, outwards for a positive `distance`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShrinkFatten {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// metres; negative goes inwards
    distance: f32,
    /// go further at corners, so that the faces move by `distance` (even thickness)
    #[serde(default)]
    even: bool,
    proportional: Option<Soft>,
    shape_key: Option<String>,
}
fn shrink_fatten_op(s: &mut Session, p: ShrinkFatten) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("distance", [p.distance])?;
    reshape(s, w, &p.select, &p.shape_key, &p.proportional, |m, at, weight| shrink_fatten(m, at, weight, p.distance, p.even))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DeformKind {
    /// turn one end against the other; amount in degrees
    Twist,
    /// into an arc of `amount` degrees, towards `towards`
    Bend,
    /// make the far end thicker or thinner: -1 = a point, 1 = twice as wide
    Taper,
    /// longer and thinner: 1 = twice as long
    Stretch,
    /// slant by `amount` degrees towards `towards`
    Shear,
    /// 1 = a ball
    ToSphere,
    /// away from the centre by metres
    PushPull,
    /// along the normals by metres
    #[serde(alias = "shrink_fatten")]
    Inflate,
    /// every vertex by up to `amount` metres in a random direction
    #[serde(alias = "random")]
    Randomize,
    /// smooth hills and dents of `amount` metres, `size` metres wide
    Noise,
}
/// Force a part of a mesh into a shape: twist, bend, taper, stretch, shear, to_sphere, push_pull,
/// inflate, randomize or noise, measured over the box around it. Needs enough vertices along the axis
/// (mesh.subdivide, mesh.loop_cut).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Deform {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    kind: DeformKind,
    /// degrees for twist, bend and shear; metres for push_pull, inflate, randomize and noise; else a factor
    amount: f32,
    /// the long direction
    #[serde(default = "up")]
    axis: Dir,
    /// where bend and shear lean to; default: to the right
    towards: Option<Dir>,
    /// default: the middle
    center: Option<[f32; 3]>,
    #[serde(default)]
    seed: u64,
    /// noise: size of the bumps, metres
    #[serde(default = "metre")]
    size: f32,
    proportional: Option<Soft>,
    shape_key: Option<String>,
}
fn metre() -> f32 {
    1.0
}
fn deform_op(s: &mut Session, p: Deform) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("amount", [p.amount, p.size])?;
    let (kind, angle) = match p.kind {
        DeformKind::Twist => (Deform2::Twist, true),
        DeformKind::Bend => (Deform2::Bend, true),
        DeformKind::Taper => (Deform2::Taper, false),
        DeformKind::Stretch => (Deform2::Stretch, false),
        DeformKind::Shear => (Deform2::Shear, true),
        DeformKind::ToSphere => (Deform2::ToSphere, false),
        DeformKind::PushPull => (Deform2::PushPull, false),
        DeformKind::Inflate => (Deform2::Inflate, false),
        DeformKind::Randomize => (Deform2::Randomize, false),
        DeformKind::Noise => (Deform2::Noise, false),
    };
    let axis = p.axis.0;
    let towards = p.towards.map_or(if axis.x.abs() > 0.9 { Vec3::Z } else { Vec3::X }, |d| d.0);
    let o = Bend { kind, amount: if angle { p.amount * RAD } else { p.amount }, axis, towards, center: p.center.map(|c| w.point(c.into())), seed: p.seed, size: p.size };
    if matches!(p.kind, DeformKind::Twist | DeformKind::Bend) {
        let on = w.flags(&p.select, Domain::Point, Missing::Any)?;
        let mut h: Vec<f32> = w.mesh.positions.iter().zip(&on).filter(|x| *x.1).map(|x| x.0.dot(axis)).collect();
        h.sort_by(f32::total_cmp);
        let gap = h.last().unwrap_or(&0.0) - h.first().unwrap_or(&0.0);
        h.dedup_by(|a, b| *a - *b < gap * 1e-4);
        let need = (p.amount.abs() / 45.0).ceil() as usize + 1;
        if h.len() < need.min(4) {
            s.note(format!("there are vertices at only {} heights along the axis, so the shape stays coarse; cut the long edges first (mesh.loop_cut {{\"cuts\": 10}} or mesh.subdivide)", h.len()));
        }
    }
    reshape(s, w, &p.select, &p.shape_key, &p.proportional, |m, at, weight| deform(m, at, weight, &o))
}

/// Mirror planes: `"x"`, `"xz"` or `["x", "z"]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mirrors([bool; 3]);
impl<'de> Deserialize<'de> for Mirrors {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let text = match &v {
            Value::String(s) => s.clone(),
            Value::Array(a) => a.iter().map(|x| x.as_str().unwrap_or("?")).collect(),
            Value::Null => String::new(),
            _ => "?".into(),
        };
        let mut out = [false; 3];
        for c in text.to_lowercase().chars() {
            match "xyz".find(c) {
                Some(i) => out[i] = true,
                None => return Err(serde::de::Error::custom(format!("\"symmetry\" is \"x\", \"xy\" or [\"x\", \"y\"], got {v}"))),
            }
        }
        Ok(Mirrors(out))
    }
}
impl JsonSchema for Mirrors {
    fn schema_name() -> Cow<'static, str> {
        "Mirrors".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["string", "array"], "items": { "type": "string" }, "description": "\"x\", \"xy\" or [\"x\", \"y\"]: the object's own axes" })
    }
}
/// One brush stroke over the surface, as if drawn by hand. Brushes: draw, clay, clay_strips, inflate,
/// smooth, flatten, fill, scrape, pinch, crease, grab, snake_hook, layer, nudge, mask. The mesh needs
/// many vertices: `radius` should cover several of them. Divide it first (mesh.subdivide), or pass
/// `detail` and the brush makes them where it goes.
///
/// With `pattern` the brush presses a relief in. Prints, one at every point: bolt, rivet, screw,
/// bullet_hole, or a picture file (white = high). Along the stroke: weld, stitches (`radius` is half
/// their width). Painted on, fixed to the surface: cast, hammered, dents, scratches, brushed, knurl,
/// tread, cracks, pores, wrinkles, leather, scales, weave, bark, stone. For a whole object at once:
/// mesh.emboss.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Sculpt {
    object: Option<String>,
    /// default: draw; with a pattern: layer, which gives it the same height everywhere
    brush: Option<String>,
    /// [[x, y, z], ...] or with pressure 0 to 1 [[x, y, z, pressure], ...]; taken to the nearest point
    /// of the surface. For grab, snake_hook and nudge the way from the first point on is the pull
    points: Vec<Vec<f32>>,
    /// metres
    radius: f32,
    /// 0 to 1; default 0.5 for most brushes. One pass of draw at 1 raises by half the radius
    strength: Option<f32>,
    /// smooth (default), sphere, root, inverse_square, sharp, linear, constant
    falloff: Option<String>,
    /// dig instead of raise, spread instead of pinch, erase the mask
    #[serde(default)]
    invert: bool,
    /// do the same on the other side
    #[serde(default)]
    symmetry: Mirrors,
    /// smoothing mixed in, 0 to 1
    #[serde(default)]
    autosmooth: f32,
    /// distance between dabs, in radii
    #[serde(default = "fifth")]
    spacing: f32,
    /// leave surfaces alone that look away from the brush, like the back of a thin sheet
    #[serde(default = "yes")]
    front_only: bool,
    /// dynamic topology: the surface under the brush gets triangles with sides of about this length,
    /// metres (try radius / 8); fine parts become coarser too
    detail: Option<f32>,
    /// sculpt into this shape key: a layer that can be turned up and down
    shape_key: Option<String>,
    /// a built-in pattern, a picture file or an image of the document
    pattern: Option<String>,
    /// metres until the pattern repeats; default: depends on the pattern and the radius. Prints are as
    /// large as the brush
    pattern_size: Option<f32>,
    /// metres that the highest place of the pattern stands out; instead of `strength`
    height: Option<f32>,
    /// turn the pattern, degrees
    #[serde(default)]
    roll: f32,
    /// scatter this many prints around the points, each turned and sized a little differently
    spray: Option<u32>,
    /// spray: how far from the points, metres; default: three times the radius
    spread: Option<f32>,
    /// another number = other places
    #[serde(default)]
    seed: u64,
    /// stay inside the face group where the stroke begins; see mesh.face_groups
    #[serde(default)]
    within: bool,
}
fn fifth() -> f32 {
    0.2
}
fn sculpt_op(s: &mut Session, p: Sculpt) -> Result<Value> {
    let name = p.brush.as_deref().unwrap_or(if p.pattern.is_some() { "layer" } else { "draw" });
    let kind = BrushKind::parse(name)?;
    finite("pattern_size", [p.pattern_size.unwrap_or(1.0), p.height.unwrap_or(0.0), p.roll, p.spread.unwrap_or(0.0)])?;
    let pressed = match &p.pattern {
        Some(n) => {
            if !kind.presses() {
                return Err(Error::invalid(format!("the brush \"{name}\" cannot press a pattern in; use layer, draw, inflate, clay or mask")));
            }
            let (pattern, lay, k) = super::relief::pattern(&s.doc, n)?;
            let size = p.pattern_size.unwrap_or(k * p.radius);
            if size <= 0.0 {
                return Err(Error::invalid("\"pattern_size\" must be more than 0"));
            }
            Some(Pressed { pattern: Arc::new(pattern), lay, size, roll: p.roll * RAD })
        }
        None => None,
    };
    let prints = pressed.as_ref().is_some_and(|x| x.lay == Lay::Stamp);
    if p.spray.is_some() && !prints {
        return Err(Error::invalid("\"spray\" scatters prints; pass a \"pattern\" like rivet, bullet_hole or a picture"));
    }
    if pressed.as_ref().is_some_and(|x| x.lay == Lay::Along) && p.points.len() < 2 {
        return Err(Error::invalid(format!("\"{}\" runs along the stroke; pass at least two points", p.pattern.as_deref().unwrap_or(""))));
    }
    // a print has its own shape; the brush must not round it off
    let plain = if pressed.as_ref().is_some_and(|x| x.lay != Lay::Surface) { Falloff::Constant } else { Falloff::Smooth };
    let falloff = p.falloff.as_deref().map_or(Ok(plain), falloff)?;
    if !(p.radius > 0.0 && p.radius.is_finite()) {
        return Err(Error::invalid("\"radius\" must be more than 0"));
    }
    finite("strength", [p.strength.unwrap_or(0.0), p.autosmooth, p.spacing])?;
    if p.points.is_empty() {
        return Err(Error::invalid("\"points\" is empty; pass at least one [x, y, z] on the surface"));
    }
    if let Some(i) = p.points.iter().position(|q| !(3..=4).contains(&q.len()) || q.iter().any(|x| !x.is_finite())) {
        return Err(Error::invalid(format!("point {i} is not [x, y, z] or [x, y, z, pressure]")));
    }
    if kind.drags() && p.points.len() < 2 {
        return Err(Error::invalid(format!("\"{}\" pulls from the first point to the others; pass at least two", name)));
    }
    let w = Work::sized(s, p.object.as_deref())?;
    if w.mesh.face_count() == 0 {
        return Err(Error::invalid(format!("\"{}\" has no faces to sculpt", w.object)));
    }
    let key = key_index(&w.mesh, &p.shape_key)?;
    let mut tool = Sculptor::new(&w.mesh, key);
    let mut points: Vec<(Vec3, f32)> = p.points.iter().map(|q| (w.point(vec3(q[0], q[1], q[2])), q.get(3).copied().unwrap_or(1.0).clamp(0.0, 1.0))).collect();
    let mut off = 0f32;
    if let Some(hit) = tool.nearest(points[0].0) {
        let by = hit.position - points[0].0;
        off = by.length();
        if kind.drags() {
            points.iter_mut().for_each(|q| q.0 += by);
        } else {
            for q in &mut points {
                if let Some(h) = tool.nearest(q.0) {
                    off = off.max(h.position.distance(q.0));
                    q.0 = h.position;
                }
            }
        }
    }
    if off > p.radius {
        s.note(format!("some points were {off:.3} m away from the surface and were taken to it"));
    }
    let strength = match p.height {
        Some(h) if kind == BrushKind::Layer => h / (0.25 * p.radius),
        Some(_) => return Err(Error::invalid("\"height\" belongs to the layer brush; use \"strength\" with the others")),
        None => p.strength.unwrap_or(kind.strength()),
    };
    let brush = Brush { kind, radius: p.radius, strength, falloff, invert: p.invert, symmetry: p.symmetry.0, autosmooth: p.autosmooth.clamp(0.0, 1.0), front_only: p.front_only, spacing: p.spacing, within: p.within };
    if prints {
        return stamp(s, w, key, brush, &points, pressed.unwrap(), &p);
    }
    if let Some(detail) = p.detail {
        let before = w.mesh.face_count();
        let (out, most) = stroke_with_detail(&w.mesh, key, brush, pressed.as_ref(), &points, detail)?;
        let mut r = w.store(s, out)?;
        r["faces_before"] = json!(before);
        r["furthest"] = json!(most);
        return Ok(tidy(r));
    }
    let was = shape(&w.mesh, key);
    tool.press(pressed);
    let changed = tool.stroke(brush, &points);
    let most = changed.verts.iter().map(|v| was[*v as usize].distance(tool.positions()[*v as usize])).fold(0.0, f32::max);
    if changed.verts.len() < 12 {
        s.note(format!("the brush reached only {} vertices; make it bigger, divide the mesh (mesh.subdivide) or pass \"detail\": {}", changed.verts.len(), tidy(json!(p.radius / 8.0))));
    }
    let mut out = w.mesh.clone();
    tool.write(&mut out, key);
    let mut r = w.store(s, out)?;
    r["changed"] = json!(changed.verts.len());
    r["furthest"] = json!(most);
    Ok(tidy(r))
}
/// Prints of a pattern, one after the other.
fn stamp(s: &mut Session, w: Work, key: Option<usize>, brush: Brush, points: &[(Vec3, f32)], pressed: Pressed, p: &Sculpt) -> Result<Value> {
    // place, and what makes this print different from the others: size and turn
    let mut prints: Vec<(Vec3, f32, f32, f32)> = points.iter().map(|(q, f)| (*q, *f, 1.0, 0.0)).collect();
    if let Some(n) = p.spray {
        let n = at_most("spray", n, 5000)?;
        let tool = Sculptor::new(&w.mesh, key);
        let mut r = Rng::new(p.seed ^ 0x5b7a);
        let spread = p.spread.unwrap_or(3.0 * brush.radius).max(0.0);
        prints = (0..n).filter_map(|_| {
            // anywhere on the line through the points, then sideways
            let (i, t) = (r.index(points.len().max(2) - 1), r.f32());
            let (a, b) = (points[i], points[(i + 1).min(points.len() - 1)]);
            let (d, a_) = (r.unit_vec3() * spread * r.f32().sqrt(), a.0.lerp(b.0, t));
            let (size, turn) = (r.range(0.65, 1.15), r.range(-180.0, 180.0) * RAD);
            tool.nearest(a_ + d).map(|h| (h.position, a.1 + (b.1 - a.1) * t, size, turn))
        }).collect();
    }
    let before = w.mesh.face_count();
    let mut m = w.mesh.clone();
    let was = shape(&m, key);
    let mut tool = Sculptor::new(&m, key);
    let (mut changed, mut most, mut least) = (0, 0f32, usize::MAX);
    for (q, f, size, turn) in &prints {
        let one = Brush { radius: brush.radius * size, ..brush };
        let print = Pressed { roll: pressed.roll + turn, ..pressed.clone() };
        if let Some(d) = p.detail {
            let (out, far) = stroke_with_detail(&m, key, one, Some(&print), &[(*q, *f)], d)?;
            (m, most) = (out, most.max(far));
        } else {
            tool.press(Some(print));
            let n = tool.stroke(one, &[(*q, *f)]).verts.len();
            (changed, least) = (changed + n, least.min(n));
        }
    }
    if p.detail.is_none() {
        tool.write(&mut m, key);
        most = was.iter().zip(tool.positions()).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        if least < 150 {
            s.note(format!("a print reached only {least} vertices, too few to show its shape; pass \"detail\": {}", tidy(json!(brush.radius / 24.0))));
        }
    }
    let mut r = w.store(s, m)?;
    r["prints"] = json!(prints.len());
    if p.detail.is_some() { r["faces_before"] = json!(before) } else { r["changed"] = json!(changed) }
    r["furthest"] = json!(most);
    Ok(tidy(r))
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MaskAction {
    /// give `value` to what `select` picks
    #[default]
    Set,
    /// remove the mask
    Clear,
    Invert,
    /// soften its edge; `value` = rounds
    Blur,
}
/// The sculpting mask: what is masked is protected from brushes. Painted with mesh.sculpt
/// {"brush": "mask"}, or set here from a selection.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MaskP {
    object: Option<String>,
    #[serde(default)]
    action: MaskAction,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    value: Option<f32>,
}
fn mask_op(s: &mut Session, p: MaskP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    finite("value", p.value)?;
    let mut tool = Sculptor::new(&w.mesh, None);
    match p.action {
        MaskAction::Set => {
            let on = w.flags(&p.select, Domain::Point, Missing::Any)?;
            tool.edit_mask(|v, x| if on[v as usize] { p.value.unwrap_or(1.0) } else { x });
        }
        MaskAction::Clear => tool.edit_mask(|_, _| 0.0),
        MaskAction::Invert => tool.edit_mask(|_, x| 1.0 - x),
        MaskAction::Blur => tool.blur_mask(p.value.unwrap_or(1.0).clamp(1.0, 1000.0) as u32),
    }
    let n = tool.mask().iter().filter(|x| **x > 0.0).count();
    let mut out = w.mesh.clone();
    sculpt::write_mask(&mut out, tool.mask());
    let mut r = w.store(s, out)?;
    r["masked"] = json!(n);
    Ok(r)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum NormalsAction {
    /// make neighbouring faces agree and look outwards
    #[default]
    #[serde(alias = "recalculate", alias = "outside")]
    Outward,
    #[serde(alias = "inside")]
    Inward,
    /// turn the faces around
    Flip,
    /// custom normals so that bevels shade like the flat faces beside them
    Weighted,
    /// remove custom normals
    Reset,
}
/// Repair or change which way faces look.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Normals {
    object: Option<String>,
    #[serde(default)]
    action: NormalsAction,
    /// default: everything (in edit mode what is selected)
    select: Option<Select>,
}
fn normals(s: &mut Session, p: Normals) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let m = &w.mesh;
    let within = || w.flags(&p.select, Domain::Face, Missing::All);
    let (out, n) = match p.action {
        NormalsAction::Outward => point_outside(m, Some(&within()?), false),
        NormalsAction::Inward => point_outside(m, Some(&within()?), true),
        NormalsAction::Flip => {
            let f = w.pick(&p.select, Domain::Face, Missing::All)?;
            (flip(m, &f), f.len())
        }
        NormalsAction::Weighted => (weighted_normals(m), m.face_count()),
        NormalsAction::Reset => (Mesh { corner_normals: Buf::new(), ..m.clone() }, if m.corner_normals.is_empty() { 0 } else { m.face_count() }),
    };
    if p.action == NormalsAction::Weighted && (0..m.face_count()).all(|f| !m.is_smooth(f)) {
        s.note("all faces are shaded flat, so weighted normals change nothing; use mesh.shade {\"smooth\": true} first");
    }
    let mut r = w.store(s, out)?;
    r["changed"] = json!(n);
    Ok(r)
}

/// Smooth or flat shading of faces. With `angle` hard edges stay crisp. (object.shade does whole
/// objects.)
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Shade {
    object: Option<String>,
    /// default: everything (in edit mode what is selected)
    select: Option<Select>,
    #[serde(default = "yes")]
    smooth: bool,
    /// edges bent by more than this many degrees stay crisp, for example 30
    angle: Option<f32>,
}
fn shade_op(s: &mut Session, p: Shade) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("angle", p.angle)?;
    let out = shade(&w.mesh, &w.flags(&p.select, Domain::Face, Missing::All)?, p.smooth, p.angle.map(|a| a.clamp(0.0, 180.0) * RAD));
    let (smooth, sharp) = (out.face_smooth.iter().filter(|x| **x != 0).count(), out.edge_sharp.iter().filter(|x| **x != 0).count());
    let mut r = w.store(s, out)?;
    r["smooth_faces"] = json!(smooth);
    r["sharp_edges"] = json!(sharp);
    Ok(r)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MarkP {
    /// where a UV layout is cut open
    Seam,
    /// never shade smooth across it
    Sharp,
    /// how much a SUBSURF modifier keeps the edge sharp, 0 to 1
    Crease,
    /// width factor for bevels, 0 to 1
    #[serde(alias = "bevel_weight")]
    Bevel,
}
/// Mark edges as UV seams or sharp, or give them a crease or bevel weight.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MarkOp {
    object: Option<String>,
    /// default: what is selected in the mesh. `{"sharp": 30}` takes edges by angle
    select: Option<Select>,
    what: MarkP,
    /// 1 marks, 0 removes the mark
    #[serde(default = "metre")]
    value: f32,
}
fn mark_op(s: &mut Session, p: MarkOp) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    finite("value", [p.value])?;
    let edges = w.pick(&p.select, Domain::Edge, NONE)?;
    let mut out = w.mesh.clone();
    let what = match p.what { MarkP::Seam => Mark::Seam, MarkP::Sharp => Mark::Sharp, MarkP::Crease => Mark::Crease, MarkP::Bevel => Mark::Bevel };
    mark(&mut out, &edges, what, p.value);
    select::set_elements(&mut out, &[], &edges, &[]);
    let total = match p.what {
        MarkP::Seam => out.edge_seam.iter().filter(|x| **x != 0).count(),
        MarkP::Sharp => out.edge_sharp.iter().filter(|x| **x != 0).count(),
        MarkP::Crease => out.edge_crease.iter().filter(|x| **x > 0.0).count(),
        MarkP::Bevel => out.edge_bevel_weight.iter().filter(|x| **x > 0.0).count(),
    };
    let mut r = w.store(s, out)?;
    r["marked"] = json!(edges.len());
    r["marked_in_mesh"] = json!(total);
    Ok(r)
}

/// Set how sharp edges stay under a subdivision surface: crease 0 = round, 1 = sharp.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Crease {
    object: Option<String>,
    /// default: what is selected in the mesh. `{"sharp": 30}` takes edges by angle
    select: Option<Select>,
    /// 0 to 1; with `add` -1 to 1
    value: f32,
    /// add to the crease that is there instead of replacing it
    #[serde(default)]
    add: bool,
}
fn crease(s: &mut Session, p: Crease) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    finite("value", [p.value])?;
    let edges = w.pick(&p.select, Domain::Edge, NONE)?;
    let mut out = w.mesh.clone();
    if p.add {
        let mut c = out.edge_crease.to_vec();
        c.resize(out.edge_count(), 0.0);
        edges.iter().for_each(|e| c[*e as usize] = (c[*e as usize] + p.value).clamp(0.0, 1.0));
        out.edge_crease = if c.iter().all(|x| *x == 0.0) { Buf::new() } else { c.into() };
    } else {
        mark(&mut out, &edges, Mark::Crease, p.value);
    }
    select::set_elements(&mut out, &[], &edges, &[]);
    let total = out.edge_crease.iter().filter(|x| **x > 0.0).count();
    let mut r = w.store(s, out)?;
    r["marked"] = json!(edges.len());
    r["marked_in_mesh"] = json!(total);
    Ok(r)
}

/// Give faces a material. The object gets a slot for it when it has none.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MaterialP {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// name of an existing material
    material: String,
}
fn material(s: &mut Session, p: MaterialP) -> Result<Value> {
    s.doc.material(&p.material)?;
    let w = Work::plain(s, p.object.as_deref())?;
    let faces = w.pick(&p.select, Domain::Face, Missing::Any)?;
    let mut out = w.mesh.clone();
    let slot = match w.cx.materials.iter().position(|m| m.as_ref() == Some(&p.material)) {
        Some(i) => i,
        None if faces.len() == out.face_count() && w.cx.materials.iter().all(|m| m.is_none()) => {
            out.materials.resize(out.materials.len().max(1), None);
            out.materials[0] = Some(p.material.clone());
            0
        }
        None => {
            // slot 0 is what faces without a material use
            out.materials.resize(w.cx.materials.len().max(1), None);
            out.materials.push(Some(p.material.clone()));
            out.materials.len() - 1
        }
    };
    set_material(&mut out, &faces, slot as u32);
    if p.select.is_some() {
        select::set_elements(&mut out, &[], &[], &faces);
    }
    let mut r = w.store(s, out)?;
    r["slot"] = json!(slot);
    r["changed"] = json!(faces.len());
    Ok(r)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ColorOn {
    /// one colour per vertex: blends between them
    #[serde(alias = "vertices", alias = "point")]
    Verts,
    /// one per face corner: hard borders between faces are possible
    #[serde(alias = "corner")]
    Corners,
}
/// Paint vertex colours. A material shows them through an Attribute (Color Attribute) node.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ColorP {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    color: Color,
    /// name of the colour attribute; default: the active one, else "Color"
    name: Option<String>,
    /// for a new attribute; default: corners, or verts when vertices are picked
    on: Option<ColorOn>,
    /// 1 = replace, less = mix with what is there
    #[serde(default = "metre")]
    factor: f32,
    proportional: Option<Soft>,
}
fn color(s: &mut Session, p: ColorP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("factor", [p.factor])?;
    let mut out = w.mesh.clone();
    let name = p.name.clone().or_else(|| out.colors.get(out.active_color).map(|c| c.name.clone())).unwrap_or_else(|| "Color".into());
    let sel = w.resolve(&p.select, Missing::Any);
    let domain = match (out.colors.iter().find(|c| c.name == name), p.on) {
        (Some(c), _) => c.domain,
        (None, Some(ColorOn::Verts)) => Domain::Point,
        (None, Some(ColorOn::Corners)) => Domain::Corner,
        (None, None) if p.proportional.is_some() || matches!(sel.domain(), Some(Domain::Point | Domain::Edge)) || out.face_count() == 0 => Domain::Point,
        _ => Domain::Corner,
    };
    // whole faces when faces are meant, else every corner at a picked vertex
    let by_face = domain == Domain::Corner && p.proportional.is_none() && !matches!(sel.domain(), Some(Domain::Point | Domain::Edge));
    let mut weight: Vec<(u32, f32)> = vec![];
    if by_face {
        for f in w.pick(&p.select, Domain::Face, Missing::Any)? {
            weight.extend(out.face_range(f as usize).map(|c| (c as u32, 1.0)));
        }
    } else {
        let on = w.flags(&p.select, Domain::Point, Missing::Any)?;
        let v: Vec<f32> = match &p.proportional { Some(s) => influence(&w.mesh, &on, &s.get()?), None => on.iter().map(|b| *b as u8 as f32).collect() };
        if domain == Domain::Corner {
            weight.extend(out.corner_verts.iter().zip(0..).map(|(x, c)| (c, v[*x as usize])).filter(|x| x.1 > 0.0));
        } else {
            weight.extend((0..).zip(v).filter(|x| x.1 > 0.0));
        }
    }
    // make it if missing, then mix
    paint(&mut out, &name, domain, &[], [1.0; 4]);
    let i = out.active_color;
    let new = Vec4::from(p.color.0);
    let data = out.colors[i].data.make_mut();
    for (c, x) in &weight {
        let old = Vec4::from(data[*c as usize]);
        data[*c as usize] = old.lerp(new, (x * p.factor).clamp(0.0, 1.0)).to_array();
    }
    let mut r = w.store(s, out)?;
    r["name"] = json!(name);
    r["on"] = json!(if domain == Domain::Corner { "corners" } else { "verts" });
    r["changed"] = json!(weight.len());
    Ok(r)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GroupAction {
    /// set the weight; makes the group when it is new
    #[default]
    #[serde(alias = "set", alias = "replace")]
    Assign,
    Add,
    Subtract,
    Multiply,
    /// take the vertices out of the group
    Remove,
    /// delete the whole group
    Delete,
    /// rename the group to `to`
    Rename,
    /// even the weights out; `weight` = strength
    Smooth,
    /// make the weights of all groups add up to 1, keeping at most `limit` groups per vertex
    Normalize,
    /// copy to the other side of the object: Arm.L becomes Arm.R
    Mirror,
}
/// 0 at `from`, 1 at `to`, even in between.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Gradient {
    from: [f32; 3],
    to: [f32; 3],
}
/// Vertex groups: named sets of vertices with weights from 0 to 1, for bones, cloth pins, particles and
/// modifiers.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Group {
    object: Option<String>,
    /// name of the group (not needed for `normalize`)
    name: Option<String>,
    #[serde(default)]
    action: GroupAction,
    /// 0 to 1
    #[serde(default = "metre")]
    weight: f32,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// weights fade out around the selection
    proportional: Option<Soft>,
    /// weights rise along a line from 0 to `weight`
    gradient: Option<Gradient>,
    /// for `rename`
    to: Option<String>,
    /// for `normalize`: groups per vertex, 0 = any number
    #[serde(default)]
    limit: usize,
}
fn group(s: &mut Session, p: Group) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("weight", [p.weight])?;
    let mut out = w.mesh.clone();
    let name = || p.name.clone().filter(|n| !n.is_empty()).ok_or_else(|| Error::invalid("pass \"name\", the name of the vertex group"));
    let known = |m: &Mesh, n: &str| m.vertex_groups.iter().position(|g| g == n).ok_or_else(|| Error::not_found("vertex group", n, m.vertex_groups.iter().map(|g| &**g)));
    let mut shown = p.name.clone();
    match p.action {
        GroupAction::Assign | GroupAction::Add | GroupAction::Subtract | GroupAction::Multiply | GroupAction::Remove => {
            let n = name()?;
            let g = if p.action == GroupAction::Remove { known(&out, &n)? as u32 } else { vertex_group(&mut out, &n) };
            let on = w.flags(&p.select, Domain::Point, Missing::Any)?;
            let mut weight: Vec<f32> = match &p.proportional { Some(s) => influence(&w.mesh, &on, &s.get()?), None => on.iter().map(|b| *b as u8 as f32).collect() };
            if let Some(r) = p.gradient {
                finite("gradient", r.from.into_iter().chain(r.to))?;
                let (a, b) = (w.point(r.from.into()), w.point(r.to.into()));
                let d = b - a;
                if d.length_squared() < 1e-20 {
                    return Err(Error::invalid("\"from\" and \"to\" of the gradient are the same point"));
                }
                weight.iter_mut().zip(w.mesh.positions.iter()).for_each(|(x, p)| *x *= ((*p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0));
            }
            let mode = match p.action { GroupAction::Add => WeightMode::Add, GroupAction::Subtract => WeightMode::Subtract, GroupAction::Multiply => WeightMode::Multiply, _ => WeightMode::Replace };
            let soft = p.proportional.is_some() || p.gradient.is_some();
            let items = weight.iter().enumerate().filter(|(v, x)| **x > 0.0 || on[*v] && !soft).map(|(v, x)| (v as u32, (p.action != GroupAction::Remove).then_some(x * p.weight)));
            set_weights(&mut out, g, items.collect::<Vec<_>>(), mode);
        }
        GroupAction::Delete => { let g = known(&out, &name()?)?; remove_group(&mut out, g as u32) }
        GroupAction::Rename => {
            let g = known(&out, &name()?)?;
            let to = p.to.clone().filter(|t| !t.is_empty()).ok_or_else(|| Error::invalid("pass \"to\", the new name"))?;
            if out.vertex_groups.iter().any(|x| *x == to) && out.vertex_groups[g] != to {
                return Err(Error::invalid(format!("there is already a vertex group \"{to}\"")));
            }
            shown = Some(to.clone());
            out.vertex_groups[g] = to;
        }
        GroupAction::Smooth => {
            let g = known(&out, &name()?)? as u32;
            let on = w.flags(&p.select, Domain::Point, Missing::Any)?;
            smooth_weights(&mut out, g, &on, p.weight.clamp(0.0, 1.0), 4);
        }
        GroupAction::Normalize => {
            let on = w.flags(&p.select, Domain::Point, Missing::Any)?;
            normalize_weights(&mut out, &on, p.limit);
        }
        GroupAction::Mirror => {
            let n = name()?;
            let g = known(&out, &n)? as u32;
            let to = mirror_name(&n);
            // the weight of the closest vertex on the other side, in the object's own axes
            let tree = PointTree::new(w.base.positions.iter().copied().zip(0..));
            let old = group_weights(&out, g);
            let h = vertex_group(&mut out, &to);
            let near = w.base.bounds().size().max_element().max(1e-6) * 0.05;
            let new: Vec<(u32, Option<f32>)> = w.base.positions.iter().zip(0..).map(|(p, v)| (v, tree.nearest(vec3(-p.x, p.y, p.z), near).map(|x| old[x.0 as usize]).filter(|x| *x > 0.0))).filter(|(v, x)| h != g || x.is_some() || old[*v as usize] == 0.0).collect();
            set_weights(&mut out, h, new, WeightMode::Replace);
            shown = Some(to);
        }
    }
    let groups = out.vertex_groups.clone();
    let mut r = json!(null);
    if let Some(g) = shown.as_ref().and_then(|n| groups.iter().position(|g| g == n)) {
        let l: Vec<f32> = out.deform.weights.iter().filter(|x| x.group == g as u32).map(|x| x.weight).collect();
        r = json!({ "name": shown, "verts": l.iter().filter(|x| **x > 0.0).count(), "mean_weight": l.iter().sum::<f32>() / l.len().max(1) as f32 });
    }
    let mut all = w.store(s, out)?;
    if !r.is_null() {
        all["group"] = r;
    }
    all["groups"] = json!(groups);
    Ok(tidy(all))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum KeyAction {
    /// a new key; it looks like the mesh until it is changed (mesh.transform {"shape_key": name}...)
    Add,
    /// a new key from the shape all keys together give now
    FromMix,
    /// set `value` on the object
    Value,
    Remove,
    /// rename to `to`
    Rename,
    /// make the key look like the mesh again, for the picked vertices
    Reset,
    /// the shape shown now becomes the mesh, all keys go away
    Apply,
}
/// Shape keys: other versions of a shape (smile, blink, bulge) that can be mixed in from 0 to 1 and
/// animated. The values belong to the object, so two objects with one mesh can differ.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShapeKeyP {
    object: Option<String>,
    /// name of the key (not needed for `apply`)
    name: Option<String>,
    /// default: value when the key exists and `value` is given, else add
    action: Option<KeyAction>,
    /// 0 = off, 1 = full
    value: Option<f32>,
    /// for `rename`
    to: Option<String>,
    /// for `reset`; default: everything
    select: Option<Select>,
}
fn shape_key(s: &mut Session, p: ShapeKeyP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    finite("value", p.value)?;
    let m = &w.mesh;
    let have = |n: &str| m.shape_keys.iter().position(|k| k.name == n);
    let action = p.action.unwrap_or(if p.value.is_some() && p.name.as_deref().is_some_and(|n| have(n).is_some()) { KeyAction::Value } else { KeyAction::Add });
    let name = match (&p.name, action) {
        (Some(n), _) if !n.is_empty() => n.clone(),
        (_, KeyAction::Apply) => String::new(),
        (_, KeyAction::Add | KeyAction::FromMix) => format!("Key {}", m.shape_keys.len().max(1)),
        _ => return Err(Error::invalid("pass \"name\", the name of the shape key")),
    };
    let known = || match have(&name) {
        Some(0) => Err(Error::invalid(format!("\"{name}\" is the basis, the mesh itself"))),
        Some(i) => Ok(i),
        None => Err(Error::not_found("shape key", &name, m.shape_keys.iter().skip(1).map(|k| &*k.name))),
    };
    let values = s.doc.object(&w.object)?.shape_keys.clone();
    let users: Vec<String> = s.doc.objects.iter().filter(|(_, o)| o.data == s.doc.objects[&w.object].data).map(|(n, _)| n.clone()).collect();
    let mut out = m.clone();
    let mut changed = true;
    match action {
        KeyAction::Add | KeyAction::FromMix => {
            if have(&name).is_some() {
                return Err(Error::invalid(format!("there is already a shape key \"{name}\"; pass \"value\" to use it or another name")));
            }
            let from = (action == KeyAction::FromMix).then(|| mix_shape_keys(m, |k| values.get(k).copied().unwrap_or(0.0)));
            add_shape_key(&mut out, &name, from);
            s.doc.object_mut(&w.object)?.shape_keys.insert(name.clone(), p.value.unwrap_or(0.0));
        }
        KeyAction::Value => {
            known()?;
            let v = p.value.ok_or_else(|| Error::invalid("pass \"value\", from 0 (off) to 1 (full)"))?;
            s.doc.object_mut(&w.object)?.shape_keys.insert(name.clone(), v);
            changed = false;
        }
        KeyAction::Remove => {
            out.shape_keys.remove(known()?);
            if out.shape_keys.len() == 1 {
                out.shape_keys.clear();
            }
            for u in &users {
                s.doc.object_mut(u)?.shape_keys.shift_remove(&name);
            }
        }
        KeyAction::Rename => {
            let i = known()?;
            let to = p.to.clone().filter(|t| !t.is_empty()).ok_or_else(|| Error::invalid("pass \"to\", the new name"))?;
            if have(&to).is_some_and(|j| j != i) {
                return Err(Error::invalid(format!("there is already a shape key \"{to}\"")));
            }
            out.shape_keys[i].name = to.clone();
            for u in &users {
                let o = s.doc.object_mut(u)?;
                if let Some((at, _, v)) = o.shape_keys.shift_remove_full(&name) {
                    o.shape_keys.shift_insert(at, to.clone(), v);
                }
            }
            if users.iter().any(|u| s.doc.objects[u].animation.action.is_some()) {
                s.note("animation of this key still uses the old name; key it again");
            }
        }
        KeyAction::Reset => {
            let i = known()?;
            let on = w.flags(&p.select, Domain::Point, Missing::All)?;
            let basis = m.shape_keys[0].positions.clone();
            out.shape_keys[i].positions.make_mut().iter_mut().enumerate().filter(|(v, _)| on[*v]).for_each(|(v, q)| *q = basis[v]);
        }
        KeyAction::Apply => {
            if m.shape_keys.is_empty() {
                return Err(Error::invalid(format!("\"{}\" has no shape keys", w.object)));
            }
            let mix = mix_shape_keys(m, |k| values.get(k).copied().unwrap_or(0.0));
            out.shape_keys.clear();
            set_positions(&mut out, mix);
            for u in &users {
                s.doc.object_mut(u)?.shape_keys.clear();
            }
        }
    }
    let object = w.object.clone();
    let list: Vec<String> = out.shape_keys.iter().skip(1).map(|k| k.name.clone()).collect();
    let mut r = if changed { w.store(s, out)? } else { counts(&object, m) };
    let now = &s.doc.object(&object)?.shape_keys;
    r["shape_keys"] = list.into_iter().map(|k| { let v = now.get(&k).copied().unwrap_or(0.0); (k, json!(v)) }).collect();
    Ok(tidy(r))
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.transform", transform);
    r.op("mesh.smooth", smooth);
    r.op("mesh.shrink_fatten", shrink_fatten_op);
    r.op("mesh.deform", deform_op);
    r.op("mesh.sculpt", sculpt_op);
    r.op("mesh.mask", mask_op);
    r.op("mesh.normals", normals);
    r.op("mesh.shade", shade_op);
    r.op("mesh.mark", mark_op);
    r.op("mesh.crease", crease);
    r.op("mesh.material", material);
    r.op("mesh.color", color);
    r.op("mesh.group", group);
    r.op("mesh.shape_key", shape_key);
}
