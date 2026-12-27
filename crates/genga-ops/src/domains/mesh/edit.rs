//! Extrude, inset, bevel, cut, fill, delete, merge...

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ExtrudeMode {
    /// connected faces stay together
    #[default]
    Region,
    /// every face by itself
    Individual,
    /// edges become faces
    Edges,
    /// vertices become edges
    Verts,
}
/// Pull faces, edges or vertices out of the surface; the walls between old and new place are made.
/// The pulled elements stay selected. Give `distance` (along the average normal, negative = inwards)
/// or `offset` (a vector).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExtrudeP {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// metres along the normal, for all steps together
    distance: Option<f32>,
    /// move by this vector instead
    offset: Option<[f32; 3]>,
    #[serde(default)]
    mode: ExtrudeMode,
    /// move every vertex along its own normal, so that walls get the same thickness everywhere (to
    /// give a bent sheet thickness)
    #[serde(default)]
    even: bool,
    /// cuts along the way
    #[serde(default = "one")]
    steps: u32,
    /// size of each new ring compared with the one before: 0.5 with steps 3 tapers
    #[serde(default = "full")]
    scale: f32,
    #[serde(default)]
    space: Space,
}
pub(super) fn one() -> u32 {
    1
}
pub(super) fn full() -> f32 {
    1.0
}
fn extrude(s: &mut Session, p: ExtrudeP) -> Result<Value> {
    let w = Work::new(s, p.object.as_deref(), p.space)?;
    finite("distance", p.distance)?;
    finite("offset", p.offset.unwrap_or_default())?;
    finite("scale", [p.scale])?;
    at_most("steps", p.steps, 10_000)?;
    let pull = match (p.distance, p.offset) {
        (Some(_), Some(_)) => return Err(Error::invalid("pass either \"distance\" or \"offset\", not both")),
        (None, None) => return Err(Error::invalid("how far? pass \"distance\" (metres along the normal) or \"offset\" ([x, y, z])")),
        (None, Some(o)) => Pull::Offset(o.into()),
        (Some(d), None) if p.even => Pull::Even(d),
        (Some(d), None) => Pull::Normal(d),
    };
    let o = Extrude { steps: p.steps.max(1), scale: p.scale, ..Extrude::new(pull) };
    let e = match p.mode {
        ExtrudeMode::Region => {
            let r = w.region(&p.select, NONE)?;
            extrude_region(&w.mesh, &r.faces, &r.edges, &r.verts, &o)?
        }
        ExtrudeMode::Individual => extrude_faces(&w.mesh, &w.pick(&p.select, Domain::Face, NONE)?, &o),
        ExtrudeMode::Edges => extrude_region(&w.mesh, &[], &w.pick(&p.select, Domain::Edge, NONE)?, &[], &o)?,
        ExtrudeMode::Verts => extrude_region(&w.mesh, &[], &[], &w.pick(&p.select, Domain::Point, NONE)?, &o)?,
    };
    w.finish(s, e)
}

/// Make smaller faces inside faces, with a rim around them. The inner faces stay selected, so an
/// extrusion can follow.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InsetP {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// width of the rim, metres
    thickness: f32,
    /// raise the inner faces, negative sinks them
    #[serde(default)]
    depth: f32,
    /// every face by itself instead of connected faces together
    #[serde(default)]
    individual: bool,
    /// also inset at open borders of the mesh
    #[serde(default = "yes")]
    boundary: bool,
    /// the rim is equally wide everywhere; off: corners move by `thickness`
    #[serde(default = "yes")]
    even: bool,
}
pub(super) fn yes() -> bool {
    true
}
fn inset(s: &mut Session, p: InsetP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("thickness", [p.thickness, p.depth])?;
    let faces = w.pick(&p.select, Domain::Face, NONE)?;
    let o = Inset { thickness: p.thickness, depth: p.depth, boundary: p.boundary, even: p.even };
    let e = if p.individual { inset_faces(&w.mesh, &faces, &o) } else { inset_region(&w.mesh, &faces, &o) };
    w.finish(s, e)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Affect {
    #[default]
    Edges,
    /// cut off corners
    #[serde(alias = "vertices")]
    Verts,
}
/// Round or chamfer edges (or corners). The new faces stay selected.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Bevel {
    object: Option<String>,
    /// default: what is selected in the mesh, else every edge. `{"sharp": 30}` takes the hard edges
    select: Option<Select>,
    /// metres
    width: f32,
    /// more make it rounder
    #[serde(default = "one")]
    segments: u32,
    /// 0.5 = round, 1 = square outwards, 0 = inwards
    #[serde(default = "half")]
    profile: f32,
    #[serde(default)]
    affect: Affect,
    /// make the width smaller where neighbouring edges would overlap
    #[serde(default = "yes")]
    clamp: bool,
    /// flat faces keep flat shading next to a smooth bevel
    #[serde(default)]
    harden_normals: bool,
    /// scale the width of each edge by its bevel weight (mesh.mark)
    #[serde(default)]
    weights: bool,
}
pub(super) fn half() -> f32 {
    0.5
}
fn bevel(s: &mut Session, p: Bevel) -> Result<Value> {
    use genga_geo::bevel::*;
    let w = Work::world(s, p.object.as_deref())?;
    finite("width", [p.width, p.profile])?;
    if p.width <= 0.0 {
        return Err(Error::invalid("\"width\" must be more than 0"));
    }
    at_most("segments", p.segments, 1000)?;
    let o = BevelOptions { width: p.width, segments: p.segments.max(1), profile: p.profile.clamp(0.0, 1.0), clamp: p.clamp, harden_normals: p.harden_normals };
    let (mesh, faces) = if p.affect == Affect::Verts {
        bevel_verts(&w.mesh, &w.pick(&p.select, Domain::Point, Missing::Any)?, &o)?
    } else {
        let mut edges = w.pick(&p.select, Domain::Edge, Missing::Any)?;
        if p.weights {
            edges.retain(|e| w.mesh.edge_bevel_weight.get(*e as usize).is_some_and(|x| *x > 0.0));
        }
        let factor: Vec<f32> = if p.weights { edges.iter().map(|e| w.mesh.edge_bevel_weight[*e as usize]).collect() } else { vec![] };
        if edges.is_empty() {
            return Err(Error::invalid("none of these edges has a bevel weight; set some with mesh.mark {\"what\": \"bevel\"}"));
        }
        bevel_edges(&w.mesh, &edges, &factor, &o)?
    };
    if faces.is_empty() {
        s.note("nothing was bevelled: only edges between two faces can be");
    }
    w.finish(s, Edited { mesh, faces, ..Default::default() })
}

/// Cut a ring of quads all the way around, across one of its edges. The new edges stay selected.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LoopCut {
    object: Option<String>,
    /// number of an edge the cut crosses; or use `select`
    edge: Option<u32>,
    /// the edge as a selector, for example `{"nearest": [1, 0, 0]}`; the first match counts
    select: Option<Select>,
    #[serde(default = "one")]
    cuts: u32,
    /// -1 to 1: towards the first or second vertex of the edge
    #[serde(default)]
    slide: f32,
    /// 1 = bulge to follow the curvature
    #[serde(default)]
    smooth: f32,
}
fn loop_cut_op(s: &mut Session, p: LoopCut) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("slide", [p.slide, p.smooth])?;
    at_most("cuts", p.cuts, 10_000)?;
    let edge = match p.edge {
        Some(e) => w.pick(&Some(Select::Edges(vec![e])), Domain::Edge, NONE)?[0],
        None => w.pick(&p.select, Domain::Edge, NONE)?[0],
    };
    let e = loop_cut(&w.mesh, edge, p.cuts.max(1), p.slide.clamp(-1.0, 1.0), p.smooth)?;
    w.finish(s, e)
}

/// Slide loops of edges over the surface (edge slide), or single vertices along one of their edges
/// (vertex slide). The shape stays as it is where it is flat, and textures stay in place.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SlideP {
    object: Option<String>,
    /// loops of edges, for example `{"loop": 12}`, or vertices; default: what is selected in the mesh
    select: Option<Select>,
    /// part of the way to the next vertex, -1 to 1; negative goes to the other side. Default 0.5
    factor: Option<f32>,
    /// with `factor`: the loop takes the shape of the next loop on that side, every vertex equally far
    /// from it
    #[serde(default)]
    even: bool,
    /// instead of `factor`: metres, the same for all
    distance: Option<f32>,
    /// which side is positive; needed for vertices
    towards: Option<Dir>,
}
fn slide(s: &mut Session, p: SlideP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("factor", p.factor.into_iter().chain(p.distance))?;
    let factor = p.factor.unwrap_or(0.5).clamp(-1.0, 1.0);
    let way = match p.distance {
        Some(_) if p.factor.is_some() => return Err(Error::invalid("pass \"factor\" or \"distance\", not both")),
        Some(d) => Way::Distance(d),
        None if p.even => Way::Even(factor),
        None => Way::Part(factor),
    };
    let r = w.region(&p.select, NONE)?;
    let (e, moved) = if !r.edges.is_empty() {
        slide_edges(&w.mesh, &r.edges, way, p.towards.map(|d| d.0))?
    } else {
        let to = p.towards.ok_or_else(|| Error::invalid("single vertices need \"towards\": the direction in which to look for an edge, for example \"top\" or [1, 0, 0]"))?;
        slide_verts(&w.mesh, &r.verts, way, to.0)?
    };
    let mut r = w.finish(s, e)?;
    r["average_move"] = tidy(json!(moved.to_array()));
    Ok(r)
}

/// Divide faces and edges into smaller ones: a quad with one cut becomes four.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SubdivideP {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// new vertices per edge
    #[serde(default = "one")]
    cuts: u32,
    /// 0 = flat, 1 = round the shape
    #[serde(default)]
    smooth: f32,
    /// random bumps, relative to the edge length
    #[serde(default)]
    fractal: f32,
    #[serde(default)]
    seed: u64,
    /// divide faces with five or more corners into quads; off: they only get more corners
    #[serde(default = "yes")]
    ngons: bool,
}
fn subdivide_op(s: &mut Session, p: SubdivideP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("smooth", [p.smooth, p.fractal])?;
    let edges = w.pick(&p.select, Domain::Edge, Missing::Any)?;
    let cuts = at_most("cuts", p.cuts, 1000)?.max(1);
    let grow = (cuts as u64 + 1).pow(2) * edges.len() as u64 / 2;
    if grow > 60_000_000 {
        return Err(Error::invalid(format!("{cuts} cuts would give about {} million faces; use fewer, or a SUBSURF modifier", grow / 1_000_000)));
    }
    let e = subdivide(&w.mesh, &edges, &Subdivide { cuts, smooth: p.smooth, ngons: p.ngons, fractal: p.fractal, seed: p.seed });
    w.finish(s, e)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ClearP {
    #[default]
    None,
    /// remove the side the normal points to
    #[serde(alias = "outer")]
    Above,
    /// remove the other side
    #[serde(alias = "inner")]
    Below,
}
/// Cut a mesh along a plane, optionally removing one side and closing the cut. The new edges stay
/// selected.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Bisect {
    object: Option<String>,
    /// faces to cut; default: everything (in edit mode what is selected)
    select: Option<Select>,
    /// a point of the plane; default: the origin of the object
    point: Option<[f32; 3]>,
    /// where the plane faces
    normal: Dir,
    #[serde(default)]
    clear: ClearP,
    /// close the cut with a face; without `clear` both halves get one
    #[serde(default)]
    fill: bool,
    #[serde(default)]
    space: Space,
}
fn bisect_op(s: &mut Session, p: Bisect) -> Result<Value> {
    let w = Work::new(s, p.object.as_deref(), p.space)?;
    let faces = w.flags(&p.select, Domain::Face, Missing::All)?;
    let clear = match p.clear { ClearP::None => Clear::Nothing, ClearP::Above => Clear::Above, ClearP::Below => Clear::Below };
    let at = p.point.map_or(Vec3::ZERO, |q| w.point(q.into()));
    let e = bisect(&w.mesh, &faces, at, p.normal.0, clear, p.fill)?;
    if e.verts.is_empty() && e.edges.is_empty() && e.faces.is_empty() {
        let d: Vec<f32> = w.mesh.positions.iter().map(|q| (*q - at).dot(p.normal.0)).collect();
        let (lo, hi) = d.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |r, x| (r.0.min(*x), r.1.max(*x)));
        s.note(format!("the plane does not cut through these faces: the mesh lies from {lo:.3} to {hi:.3} m along the normal"));
    }
    w.finish(s, e)
}

/// Cut along a line, as if drawn on the surface with a knife. The new edges stay selected. For a cut
/// along a whole plane see mesh.bisect.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Knife {
    object: Option<String>,
    /// faces that may be cut; default: everything (in edit mode what is selected)
    select: Option<Select>,
    /// [[x, y, z], ...] corners of the line; they need not lie on the surface
    points: Vec<[f32; 3]>,
    /// where the line is projected to: "bottom" cuts what is seen from above
    direction: Dir,
    /// join the last point to the first
    #[serde(default)]
    closed: bool,
    /// also cut what is hidden behind other faces
    #[serde(default)]
    through: bool,
    #[serde(default)]
    space: Space,
}
fn knife_op(s: &mut Session, p: Knife) -> Result<Value> {
    let w = Work::new(s, p.object.as_deref(), p.space)?;
    finite("points", p.points.iter().flatten().copied())?;
    let faces = match w.resolve(&p.select, Missing::All) {
        Select::All => None,
        _ => Some(w.flags(&p.select, Domain::Face, Missing::All)?),
    };
    let points: Vec<Vec3> = p.points.iter().map(|q| w.point((*q).into())).collect();
    let e = knife(&w.mesh, faces.as_deref(), &points, p.direction.0, p.closed, p.through)?;
    w.finish(s, e)
}

/// Connect open borders or loops of edges with faces, such as two holes or two rings. Selected faces
/// are removed and their borders joined, so two opposite faces become a tunnel.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BridgeP {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// faces along the way
    #[serde(default = "one")]
    segments: u32,
    /// turn the second loop by this many vertices
    #[serde(default)]
    twist: i32,
    /// 0 = straight, 1 = leave both loops at a right angle (needs segments)
    #[serde(default)]
    smooth: f32,
}
fn bridge_op(s: &mut Session, p: BridgeP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("smooth", [p.smooth])?;
    at_most("segments", p.segments, 10_000)?;
    let r = w.region(&p.select, NONE)?;
    let e = bridge(&w.mesh, &r.faces, &r.edges, &Bridge { segments: p.segments.max(1), twist: p.twist, smooth: p.smooth })?;
    w.finish(s, e)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum FillKind {
    /// a grid where the outline allows it, else one face, or triangles when it is not flat
    #[default]
    Auto,
    Grid,
    /// one face, whatever its number of corners
    #[serde(alias = "ngon", alias = "face")]
    Polygon,
    Triangles,
}
/// Close loops of edges, or make a face (edge) from single vertices. `"select": "boundary"` closes all
/// holes of a mesh.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FillP {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    #[serde(default)]
    method: FillKind,
    /// grid: quads along the first side
    span: Option<u32>,
    /// grid: which corner comes first
    offset: Option<u32>,
    /// grid: 1 = bulge to follow the curvature around the hole
    #[serde(default)]
    smooth: f32,
}
fn fill_op(s: &mut Session, p: FillP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("smooth", [p.smooth])?;
    let mut r = w.region(&p.select, NONE)?;
    if !r.faces.is_empty() && r.edges.is_empty() {
        r.edges = w.pick(&p.select, Domain::Edge, NONE)?;
    }
    if r.edges.is_empty() && r.verts.is_empty() {
        r.verts = w.pick(&p.select, Domain::Point, NONE)?;
    }
    let method = match p.method { FillKind::Auto => FillMethod::Auto, FillKind::Grid => FillMethod::Grid, FillKind::Polygon => FillMethod::Ngon, FillKind::Triangles => FillMethod::Triangles };
    let e = fill(&w.mesh, &r.edges, &r.verts, &Fill { method, span: p.span, offset: p.offset, smooth: p.smooth })?;
    w.finish(s, e)
}

/// Turn a profile around an axis, like on a lathe or potter's wheel: edges become a surface, faces a
/// solid. A full turn closes. `copies` makes separate copies in a circle instead.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Spin {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// degrees
    #[serde(default = "turn")]
    angle: f32,
    /// default: one per 11.25 degrees
    steps: Option<u32>,
    #[serde(default = "up")]
    axis: Dir,
    /// a point on the axis; default: the origin of the object
    center: Option<[f32; 3]>,
    #[serde(default)]
    copies: bool,
    #[serde(default)]
    space: Space,
}
fn turn() -> f32 {
    360.0
}
pub(super) fn up() -> Dir {
    Dir(Vec3::Z)
}
fn spin_op(s: &mut Session, p: Spin) -> Result<Value> {
    let w = Work::new(s, p.object.as_deref(), p.space)?;
    finite("angle", [p.angle])?;
    finite("center", p.center.unwrap_or_default())?;
    let r = w.region(&p.select, Missing::Any)?;
    let steps = at_most("steps", p.steps.unwrap_or((p.angle.abs() / 11.25).round() as u32), 100_000)?.max(1);
    let center = p.center.map_or(Vec3::ZERO, |c| w.point(c.into()));
    let make = if p.copies { spin_copies } else { spin };
    let e = make(&w.mesh, &r.faces, &r.edges, &r.verts, center, p.axis.0, p.angle.to_radians(), steps)?;
    w.finish(s, e)
}

/// Copy a part of a mesh within the mesh. The copies stay selected.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Duplicate {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// move each copy this much from the one before
    #[serde(default, rename = "move")]
    offset: Option<[f32; 3]>,
    /// turn each copy from the one before, degrees about x, y, z
    rotate: Option<[f32; 3]>,
    /// size each copy against the one before
    scale: Option<Xyz>,
    /// what turning and sizing leaves in place; default: the middle of the selection
    pivot: Option<[f32; 3]>,
    #[serde(default = "one")]
    count: u32,
    #[serde(default)]
    space: Space,
}
fn duplicate_op(s: &mut Session, p: Duplicate) -> Result<Value> {
    let w = Work::new(s, p.object.as_deref(), p.space)?;
    let r = w.region(&p.select, NONE)?;
    let (offset, turn, size) = (Vec3::from(p.offset.unwrap_or_default()), Vec3::from(p.rotate.unwrap_or_default()), p.scale.map_or(Vec3::ONE, |x| x.0));
    finite("move", offset.to_array())?;
    finite("rotate", turn.to_array())?;
    finite("scale", size.to_array())?;
    let total = (r.faces.len() + r.edges.len() + r.verts.len()) as u64 * p.count as u64;
    if total > 50_000_000 {
        return Err(Error::invalid(format!("{} copies would make {} million elements; use fewer, or an ARRAY modifier", p.count, total / 1_000_000)));
    }
    let pivot = p.pivot.map_or_else(|| middle(&w.mesh, &w.pick(&p.select, Domain::Point, NONE).unwrap_or_default()), |q| w.point(q.into()));
    let q = euler_to_quat(turn * std::f32::consts::PI / 180.0, RotationMode::Xyz);
    let step = Affine3A::from_translation(offset + pivot) * Affine3A::from_scale_rotation_translation(size, q, Vec3::ZERO) * Affine3A::from_translation(-pivot);
    let place: Vec<Affine3A> = (0..p.count.max(1))
        .scan(Affine3A::IDENTITY, |at, i| {
            *at = step * *at;
            // plain steps stay exact
            Some(if turn == Vec3::ZERO && size == Vec3::ONE { Affine3A::from_translation(offset * (i + 1) as f32) } else { *at })
        })
        .collect();
    let e = duplicate(&w.mesh, &r.faces, &r.edges, &r.verts, &place);
    w.finish(s, e)
}
pub(super) fn middle(m: &Mesh, verts: &[u32]) -> Vec3 {
    // measured from the first one, so that far from the origin nothing gets lost
    let o = verts.first().map_or(Vec3::ZERO, |v| m.positions[*v as usize]);
    o + verts.iter().map(|v| m.positions[*v as usize] - o).sum::<Vec3>() / verts.len().max(1) as f32
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Side {
    /// the half at x < 0 is copied over the other one
    #[default]
    NegativeToPositive,
    PositiveToNegative,
}
/// Make a mesh the same on both sides of a plane through the origin of the object, by copying one half
/// over the other. `Arm.L` and `Arm.R` vertex groups swap on the copy.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Symmetrize {
    object: Option<String>,
    /// the object's own axis
    #[serde(default)]
    axis: Axis,
    #[serde(default)]
    direction: Side,
    /// vertices this close to the plane are joined, metres
    #[serde(default = "tenth_of_mm")]
    threshold: f32,
}
pub(super) fn tenth_of_mm() -> f32 {
    1e-4
}
fn symmetrize_op(s: &mut Session, p: Symmetrize) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    finite("threshold", [p.threshold])?;
    let e = symmetrize(&w.mesh, p.axis as usize, p.direction == Side::PositiveToNegative, p.threshold.max(0.0))?;
    if e.mesh.vert_count() == 0 {
        return Err(Error::invalid(format!("there is nothing on the {} side; try the other \"direction\"", if p.direction == Side::PositiveToNegative { "positive" } else { "negative" })));
    }
    w.finish(s, e)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum What {
    /// vertices and everything that uses them
    #[serde(alias = "vertices")]
    Verts,
    /// edges and the faces beside them
    Edges,
    /// faces, and what is left over of their borders
    Faces,
    /// faces, their edges stay as wires
    OnlyFaces,
    /// edges and faces, vertices stay
    EdgesAndFaces,
}
/// Delete vertices, edges or faces.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteP {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// default: what the selector is about
    what: Option<What>,
}
fn delete_op(s: &mut Session, p: DeleteP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let what = match p.what {
        Some(What::Verts) => Delete::Verts,
        Some(What::Edges) => Delete::Edges,
        Some(What::Faces) => Delete::Faces,
        Some(What::OnlyFaces) => Delete::OnlyFaces,
        Some(What::EdgesAndFaces) => Delete::EdgesAndFaces,
        None => {
            let r = w.region(&p.select, NONE)?;
            if !r.faces.is_empty() { Delete::Faces } else if !r.edges.is_empty() { Delete::Edges } else { Delete::Verts }
        }
    };
    let items = w.pick(&p.select, what.domain(), NONE)?;
    let was = [w.mesh.vert_count(), w.mesh.edge_count(), w.mesh.face_count()];
    let e = delete(&w.mesh, what, &items);
    let gone = [was[0] - e.mesh.vert_count(), was[1] - e.mesh.edge_count(), was[2] - e.mesh.face_count()];
    let mut r = w.finish(s, e)?;
    r["deleted"] = json!({ "verts": gone[0], "edges": gone[1], "faces": gone[2] });
    Ok(r)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Dissolve {
    /// join faces that touch into one
    Faces,
    /// join the two faces beside each edge
    Edges,
    /// join the faces around each vertex
    #[serde(alias = "vertices")]
    Verts,
    /// simplify: join faces that are flat to within `angle` and drop vertices on straight lines
    Limited,
}
/// Remove elements without leaving a hole: the faces around them are joined.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DissolveP {
    object: Option<String>,
    /// default: what is selected in the mesh; for `limited` everything
    select: Option<Select>,
    /// default: what the selector is about; `limited` when only `angle` is given
    what: Option<Dissolve>,
    /// for `limited`: how much joined faces may bend, degrees (default 5)
    angle: Option<f32>,
    /// for faces and edges: also drop vertices that are left on a straight run
    #[serde(default = "yes")]
    verts: bool,
}
fn dissolve(s: &mut Session, p: DissolveP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    let what = match p.what {
        Some(x) => x,
        None if p.angle.is_some() => Dissolve::Limited,
        None => {
            let r = w.region(&p.select, NONE)?;
            if !r.faces.is_empty() { Dissolve::Faces } else if !r.edges.is_empty() { Dissolve::Edges } else { Dissolve::Verts }
        }
    };
    let e = match what {
        Dissolve::Faces => dissolve_faces(&w.mesh, &w.pick(&p.select, Domain::Face, NONE)?, p.verts),
        Dissolve::Edges => dissolve_edges(&w.mesh, &w.pick(&p.select, Domain::Edge, NONE)?, p.verts),
        Dissolve::Verts => dissolve_verts(&w.mesh, &w.pick(&p.select, Domain::Point, NONE)?),
        Dissolve::Limited => {
            let a = p.angle.unwrap_or(5.0);
            finite("angle", [a])?;
            dissolve_limited(&w.mesh, &w.pick(&p.select, Domain::Face, Missing::All)?, a.clamp(0.0, 180.0).to_radians())
        }
    };
    let gone = w.mesh.face_count() as i64 - e.mesh.face_count() as i64;
    let mut r = w.finish(s, e)?;
    r["faces_joined"] = json!(gone);
    Ok(r)
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MergeWord {
    /// one vertex in the middle of all
    Center,
    /// one vertex at the 3D cursor
    Cursor,
    /// every connected group into its own middle
    Collapse,
    /// one vertex where the first one is (the first of a `{"verts": [..]}` list, else the lowest number)
    First,
    Last,
}
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "\"to\" is center, cursor, collapse, first, last or a point [x, y, z]")]
enum MergeTo {
    Word(MergeWord),
    Point([f32; 3]),
}
/// Join vertices: those closer than `distance` (doubles), or all selected ones into one place (`to`).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Merge {
    object: Option<String>,
    /// default: what is selected in the mesh; with `distance` everything
    select: Option<Select>,
    /// metres; default 0.0001 when `to` is missing
    distance: Option<f32>,
    to: Option<MergeTo>,
}
fn merge(s: &mut Session, p: Merge) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    let e = match (p.to, p.distance) {
        (Some(_), Some(_)) => return Err(Error::invalid("pass either \"distance\" (join what is close) or \"to\" (join everything selected into one place)")),
        (None, d) => {
            let d = d.unwrap_or(1e-4);
            finite("distance", [d])?;
            merge_by_distance(&w.mesh, &w.flags(&p.select, Domain::Point, Missing::All)?, d.max(0.0), true)
        }
        (Some(MergeTo::Word(MergeWord::Collapse)), _) => collapse(&w.mesh, &w.pick(&p.select, Domain::Edge, NONE)?),
        (Some(to), _) => {
            let verts = w.pick(&p.select, Domain::Point, NONE)?;
            let order = if let Some(Select::Verts(l)) = &p.select { l.clone() } else { verts.clone() };
            let at = match to {
                MergeTo::Point(q) => { finite("to", q)?; Some(w.point(q.into())) }
                MergeTo::Word(MergeWord::Cursor) => Some(w.point(s.doc.scene.cursor_location)),
                MergeTo::Word(MergeWord::First) => Some(w.mesh.positions[order[0] as usize]),
                MergeTo::Word(MergeWord::Last) => Some(w.mesh.positions[*order.last().unwrap() as usize]),
                _ => None,
            };
            merge_to(&w.mesh, &verts, at)
        }
    };
    let gone = w.mesh.vert_count() - e.mesh.vert_count();
    let mut r = w.finish(s, e)?;
    r["merged"] = json!(gone);
    Ok(r)
}

/// Disconnect faces from the rest of the mesh (nothing moves), or tear the mesh open along edges.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Split {
    object: Option<String>,
    /// faces to disconnect, or edges to tear; default: what is selected in the mesh
    select: Option<Select>,
}
fn split(s: &mut Session, p: Split) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let r = w.region(&p.select, NONE)?;
    let e = if !r.faces.is_empty() {
        split_faces(&w.mesh, &r.faces)
    } else if !r.edges.is_empty() {
        split_edges(&w.mesh, &r.edges)
    } else {
        return Err(Error::invalid("only vertices are selected; mesh.split needs faces (to disconnect) or edges (to tear)"));
    };
    let more = e.mesh.vert_count() - w.mesh.vert_count();
    let mut r = w.finish(s, e)?;
    r["new_verts"] = json!(more);
    Ok(r)
}

/// Hide parts of a mesh while it is edited, or show everything again. Hidden parts cannot be picked in the
/// window; renders still show them.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HideP {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// hide everything else instead
    #[serde(default)]
    others: bool,
    /// true: show everything that is hidden, and select it
    #[serde(default)]
    show: bool,
}
fn hide_op(s: &mut Session, p: HideP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let new = if p.show {
        reveal(&w.mesh).ok_or_else(|| Error::invalid(format!("nothing is hidden in \"{}\"", w.object)))?
    } else {
        let r = w.region(&p.select, NONE)?;
        let (d, list) = if !r.faces.is_empty() { (Domain::Face, r.faces) } else if !r.edges.is_empty() { (Domain::Edge, r.edges) } else { (Domain::Point, r.verts) };
        let mut hit = vec![p.others; select::count(&w.mesh, d)];
        list.iter().for_each(|i| hit[*i as usize] = !p.others);
        hide(&w.mesh, &hit, d)
    };
    let left = new.face_count() - Hidden::of(&new).faces.map_or(0, |f| f.iter().filter(|x| **x != 0).count());
    let mut r = w.store(s, new)?;
    r["faces_in_view"] = json!(left);
    Ok(r)
}

/// Rip the mesh open along edges or at a vertex and move one side away: a hole or slit appears. The
/// moved side stays selected. (mesh.split takes whole faces off; mesh.knife cuts without opening.)
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rip {
    object: Option<String>,
    /// a line of edges, or single vertices; default: what is selected in the mesh
    select: Option<Select>,
    /// metres; the side that lies in this direction goes along. Default: tear without moving
    offset: Option<[f32; 3]>,
}
fn rip_op(s: &mut Session, p: Rip) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    let offset = Vec3::from(p.offset.unwrap_or_default());
    finite("offset", offset.to_array())?;
    let r = w.region(&p.select, NONE)?;
    if !r.faces.is_empty() {
        return Err(Error::invalid("mesh.rip needs a line of edges or a vertex, but whole faces are selected; mesh.split takes faces off"));
    }
    let mut e = rip(&w.mesh, &r.edges, &r.verts, offset)?;
    let mut at = e.mesh.positions.to_vec();
    e.verts.iter().for_each(|v| at[*v as usize] += offset);
    set_positions(&mut e.mesh, at);
    let more = e.mesh.vert_count() - w.mesh.vert_count();
    let mut r = w.finish(s, e)?;
    r["new_verts"] = json!(more);
    Ok(r)
}

/// Repair a mesh: join doubles, remove loose points and edges, collapse faces without area, close
/// holes if asked, and make all faces look outwards. Says how much of each there was and what is still
/// wrong.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CleanupP {
    object: Option<String>,
    /// join vertices closer than this, metres; 0 = leave them
    #[serde(default = "tenth_of_mm")]
    distance: f32,
    #[serde(default = "yes")]
    loose: bool,
    #[serde(default = "yes")]
    degenerate: bool,
    /// close holes with up to this many edges; 0 = all of them. Default: leave them
    holes: Option<usize>,
    #[serde(default = "yes")]
    normals: bool,
}
fn cleanup_op(s: &mut Session, p: CleanupP) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("distance", [p.distance])?;
    let (mesh, done) = cleanup(&w.mesh, &Cleanup { doubles: (p.distance > 0.0).then_some(p.distance), loose: p.loose, degenerate: p.degenerate, holes: p.holes, normals: p.normals });
    let left = info(&mesh, &Affine3A::IDENTITY).problems;
    let d = json!({ "merged_verts": done.merged_verts, "loose_verts": done.loose_verts, "loose_edges": done.loose_edges, "degenerate_faces": done.degenerate_faces, "filled_holes": done.filled_holes, "flipped_faces": done.flipped_faces });
    let mut r = w.finish(s, Edited { mesh, ..Default::default() })?;
    r["fixed"] = d;
    r["problems_left"] = json!(left);
    Ok(r)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Diagonal {
    /// the one that does not fold, else the shorter one
    #[default]
    Best,
    Shortest,
    Longest,
    /// from the first corner
    Fixed,
}
/// Cut faces into triangles, quads along the diagonal that does not fold.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Triangulate {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// how quads are cut
    #[serde(default)]
    diagonal: Diagonal,
}
fn triangulate_op(s: &mut Session, p: Triangulate) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    let how = match p.diagonal { Diagonal::Best => QuadCut::Best, Diagonal::Shortest => QuadCut::Shortest, Diagonal::Longest => QuadCut::Longest, Diagonal::Fixed => QuadCut::Fixed };
    let e = triangulate(&w.mesh, &w.pick(&p.select, Domain::Face, Missing::Any)?, how);
    w.finish(s, e)
}

/// Join pairs of triangles into quads, the best pairs first.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Quads {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// how much the two triangles may bend, degrees
    #[serde(default = "forty")]
    angle: f32,
    /// how far corners may be from square, degrees
    #[serde(default = "forty")]
    shape_angle: f32,
}
fn forty() -> f32 {
    40.0
}
fn quads(s: &mut Session, p: Quads) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("angle", [p.angle, p.shape_angle])?;
    let e = tris_to_quads(&w.mesh, &w.pick(&p.select, Domain::Face, Missing::Any)?, p.angle.clamp(0.0, 180.0).to_radians(), p.shape_angle.clamp(0.0, 180.0).to_radians());
    let left = e.mesh.faces().filter(|f| f.len() == 3).count();
    let mut r = w.finish(s, e)?;
    r["triangles_left"] = json!(left);
    Ok(r)
}

/// Put a vertex into the middle of faces and join it to their corners.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Poke {
    object: Option<String>,
    /// default: what is selected in the mesh
    select: Option<Select>,
    /// raise the middle along the normal, metres
    #[serde(default)]
    offset: f32,
}
fn poke_op(s: &mut Session, p: Poke) -> Result<Value> {
    let w = Work::world(s, p.object.as_deref())?;
    finite("offset", [p.offset])?;
    let e = poke(&w.mesh, &w.pick(&p.select, Domain::Face, NONE)?, p.offset);
    w.finish(s, e)
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.extrude", extrude);
    r.op("mesh.inset", inset);
    r.op("mesh.bevel", bevel);
    r.op("mesh.loop_cut", loop_cut_op);
    r.op("mesh.slide", slide);
    r.op("mesh.subdivide", subdivide_op);
    r.op("mesh.bisect", bisect_op);
    r.op("mesh.knife", knife_op);
    r.op("mesh.bridge", bridge_op);
    r.op("mesh.fill", fill_op);
    r.op("mesh.spin", spin_op);
    r.op("mesh.duplicate", duplicate_op);
    r.op("mesh.symmetrize", symmetrize_op);
    r.op("mesh.delete", delete_op);
    r.op("mesh.dissolve", dissolve);
    r.op("mesh.merge", merge);
    r.op("mesh.split", split);
    r.op("mesh.rip", rip_op);
    r.op("mesh.hide", hide_op);
    r.op("mesh.cleanup", cleanup_op);
    r.op("mesh.triangulate", triangulate_op);
    r.op("mesh.quads", quads);
    r.op("mesh.poke", poke_op);
}
