//! UV layouts.

use super::edit::yes;
use super::*;
use genga_geo::uv::{self, AutoSeams, Charts, Follow, Keep, Pack};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Method {
    /// cut along the marked seams, or find good ones when none are marked; then lay flat and pack
    #[default]
    Auto,
    /// cut only along marked seams (mesh.mark {"what": "seam"})
    #[serde(alias = "angle_based", alias = "conformal")]
    Seams,
    /// many flat pieces, no distortion: groups faces that bend by less than `angle`
    #[serde(alias = "smart_project")]
    Smart,
    /// from six sides, each face from the one it looks to; `size` metres fill the texture
    #[serde(alias = "box")]
    Cube,
    /// around `axis`
    Cylinder,
    /// around `axis`, longitude and latitude
    Sphere,
    /// flat, seen from `direction`
    #[serde(alias = "view", alias = "planar")]
    Flat,
    /// through a camera: the picture fills the texture
    Camera,
    /// quads as a straight grid that starts at `face`: for hoses, belts, roads
    Follow,
    /// every face by itself, for light maps
    #[serde(alias = "lightmap")]
    Faces,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum KeepP {
    /// the texture has the same size everywhere, as well as possible
    #[default]
    Lengths,
    /// no shear, but sizes vary
    Angles,
}
/// Make UVs: where every point of the surface lies on a texture. The default finds seams by itself,
/// lays the pieces flat with little distortion and packs them into the square. Look at the result with
/// mesh.uv_layout.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Unwrap {
    object: Option<String>,
    /// faces; default: everything (in edit mode what is selected)
    select: Option<Select>,
    #[serde(default)]
    method: Method,
    /// auto and smart: edges bent by more than this many degrees are cut (default 66)
    angle: Option<f32>,
    /// gap between islands, as part of the texture: 0.005 = 5 pixels of 1024
    #[serde(default = "gap")]
    margin: f32,
    #[serde(default)]
    keep: KeepP,
    /// cylinder and sphere: the object's own axis
    #[serde(default = "super::edit::up")]
    axis: Dir,
    /// flat: from which side, in the object's own axes (default "front")
    direction: Option<Dir>,
    /// cube and flat: metres that fill the texture; default: the whole selection fits
    size: Option<f32>,
    /// camera object; default: the one of the scene
    camera: Option<String>,
    /// follow: number of the first quad; default: the first of the selection with four corners
    face: Option<u32>,
    /// projections: move and size the result so that it fills the square
    #[serde(default)]
    fit: bool,
    /// UV map to write; made when missing. Default: the active one
    name: Option<String>,
    /// auto: also mark the seams that were found in the mesh
    #[serde(default)]
    mark_seams: bool,
}
fn gap() -> f32 {
    0.005
}
/// The faces to work on; no flags when it is all of them.
struct Chosen {
    faces: Vec<u32>,
    flags: Option<Vec<bool>>,
}
fn choose(w: &Work, select: &Option<Select>) -> Result<Chosen> {
    if w.mesh.face_count() == 0 {
        return Err(Error::invalid(format!("\"{}\" has no faces to put a texture on", w.object)));
    }
    let faces = w.pick(select, Domain::Face, Missing::All)?;
    let flags = (faces.len() < w.mesh.face_count()).then(|| { let mut f = vec![false; w.mesh.face_count()]; faces.iter().for_each(|i| f[*i as usize] = true); f });
    Ok(Chosen { faces, flags })
}
fn map_index(m: &Mesh, name: &Option<String>) -> Result<usize> {
    match name {
        Some(n) => m.uv_maps.iter().position(|u| u.name == *n).ok_or_else(|| Error::not_found("UV map", n, m.uv_maps.iter().map(|u| &*u.name))),
        None if m.uv_maps.is_empty() => Err(Error::invalid("the mesh has no UV map yet; make one with mesh.uv_unwrap")),
        None => Ok(m.active_uv.min(m.uv_maps.len() - 1)),
    }
}
/// Write UVs into the mesh of the object; the shape stays exactly as it is.
fn write(s: &mut Session, w: Work, name: Option<&str>, uv: Vec<Vec2>, seams: Option<Vec<bool>>, select: &Option<Select>, faces: &[u32]) -> Result<(String, Value)> {
    let mut out = (*w.base).clone();
    let name = uv::set_uv(&mut out, name, uv);
    if let Some(l) = seams {
        out.edge_seam = l.iter().map(|b| *b as u8).collect();
    }
    if select.is_some() {
        select::set_elements(&mut out, &[], &[], faces);
    }
    // nothing moved, so there is nothing to turn back
    let w = Work { basis: Mat3A::IDENTITY, ..w };
    Ok((name, w.store(s, out)?))
}
/// Numbers about a layout: how well it fits, and the biggest islands up to `limit`.
pub(super) fn layout_info(t: &Topo, layout: &[Vec2], chosen: Option<&[bool]>, size: Vec3, limit: usize) -> Value {
    let l = uv::islands(t, layout, chosen, size);
    let faces: Vec<u32> = l.iter().flat_map(|i| i.faces.iter().copied()).collect();
    let (surface, area) = l.iter().fold((0.0, 0.0), |s, i| (s.0 + i.surface, s.1 + i.area));
    let (over, fill) = uv::overlap(t.m, layout, &faces);
    let (lo, hi) = uv::bounds(t.m, layout, &faces);
    let mut r = json!({
        "islands": l.len(),
        "fill": fill,
        "stretch": l.iter().map(|i| i.stretch * i.surface).sum::<f64>() / surface.max(1e-300),
        "overlap": over,
        "mirrored_faces": l.iter().map(|i| i.flipped).sum::<usize>(),
        "min": lo, "max": hi,
        "metres_per_texture": if area > 0.0 { (surface / area).sqrt() } else { 0.0 },
    });
    if limit > 0 {
        let mut order: Vec<usize> = (0..l.len()).collect();
        order.sort_by(|a, b| l[*b].area.total_cmp(&l[*a].area).then(a.cmp(b)));
        r["list"] = order.iter().take(limit).map(|i| { let i = &l[*i]; json!({ "face": i.faces[0], "faces": i.faces.len(), "min": i.min, "max": i.max, "area": i.area, "stretch": i.stretch }) }).collect();
    }
    r
}
/// Fit the UVs of faces into the unit square, keeping their proportions.
fn fit(m: &Mesh, layout: &mut [Vec2], faces: &[u32]) {
    let (lo, hi) = uv::bounds(m, layout, faces);
    let k = (hi - lo).max_element();
    if k > 0.0 && k.is_finite() {
        uv::transform(m, layout, faces, vec2(0.5, 0.5) - (lo + hi) * 0.5, 0.0, Vec2::splat(1.0 / k), (lo + hi) * 0.5);
    }
}
fn unwrap(s: &mut Session, p: Unwrap) -> Result<Value> {
    let w = Work::sized(s, p.object.as_deref())?;
    finite("angle", p.angle)?;
    finite("margin", [p.margin])?;
    if p.size.is_some_and(|x| !(x > 0.0 && x.is_finite())) {
        return Err(Error::invalid("\"size\" must be more than 0"));
    }
    let c = choose(&w, &p.select)?;
    let m = &w.mesh;
    let t = Topo::new(m);
    let chosen = c.flags.as_deref();
    let mut layout = match p.name.as_ref().and_then(|n| m.uv_maps.iter().find(|u| u.name == *n)) {
        Some(u) if u.data.len() == m.corner_count() => u.data.to_vec(),
        _ => uv::active_uv(m),
    };
    let map = p.name.clone().or_else(|| m.uv_maps.get(m.active_uv).map(|u| u.name.clone())).unwrap_or_default();
    let pins = uv::pins(m, &map);
    let angle = p.angle.unwrap_or(66.0).clamp(1.0, 180.0).to_radians();
    let one = Vec3::ONE;
    let b = c.faces.iter().flat_map(|f| m.face_verts(*f as usize)).fold(Aabb::EMPTY, |mut b, v| { b.add(m.positions[*v as usize]); b });
    let keep = if p.keep == KeepP::Angles { Keep::Angles } else { Keep::Lengths };
    let mut seams = None;
    let mut arrange = false;
    let mut how = p.method;
    let marked = |e: &u32| m.edge_seam.get(*e as usize).is_some_and(|s| *s != 0);
    if how == Method::Auto && c.faces.iter().any(|f| m.corner_edges[m.face_range(*f as usize)].iter().any(marked)) {
        how = Method::Seams;
    }
    match how {
        Method::Auto | Method::Seams => {
            let auto = AutoSeams { angle, ..Default::default() };
            let mut charts = Charts::of_seams(&t, chosen);
            if how == Method::Auto {
                seams = Some(uv::find_seams(&t, chosen, &auto, one));
            } else {
                // a ball without a seam cannot lie flat
                let closed: Vec<usize> = (0..charts.faces.len()).filter(|i| charts.border(&t, *i).next().is_none()).collect();
                if !closed.is_empty() {
                    let mut part = vec![false; m.face_count()];
                    closed.iter().flat_map(|i| &charts.faces[*i]).for_each(|f| part[*f as usize] = true);
                    let mut found = uv::find_seams(&t, Some(&part), &auto, one);
                    found.iter_mut().enumerate().for_each(|(e, b)| *b |= marked(&(e as u32)));
                    seams = Some(found);
                    s.note(format!("{} closed part(s) without a seam cannot lie flat, so cuts were found for them; mesh.mark {{\"what\": \"seam\"}} marks your own", closed.len()));
                }
            }
            if let Some(found) = &seams {
                charts = Charts::new(&t, chosen, |e, _, _| found[e as usize]);
            }
            let (_, folded) = uv::flatten_pinned(&t, &mut layout, &charts, keep, one, &pins);
            if folded > 0 {
                s.note(format!("{folded} island(s) fold over, because their pinned points do not fit together; mesh.uv_pin {{\"clear\": true}} removes the pins"));
            }
            arrange = true;
        }
        Method::Smart => { uv::project_smart(&t, &mut layout, chosen, angle, one); arrange = true; }
        Method::Faces => { uv::project_faces(m, &mut layout, &c.faces, one); arrange = true; }
        Method::Cube => uv::project_cube(m, &mut layout, &c.faces, b.center(), p.size.unwrap_or(b.size().max_element())),
        Method::Cylinder => uv::project_cylinder(m, &mut layout, &c.faces, b.center(), p.axis.0, true),
        Method::Sphere => uv::project_sphere(m, &mut layout, &c.faces, b.center(), p.axis.0),
        Method::Flat => {
            let d = p.direction.map_or(Vec3::NEG_Y, |d| d.0);
            let right = Vec3::Z.cross(d).try_normalize().unwrap_or(Vec3::X);
            let up = d.cross(right);
            let across = |a: Vec3| { let (lo, hi) = b.corners().iter().map(|c| c.dot(a)).fold((f32::INFINITY, f32::NEG_INFINITY), |r, x| (r.0.min(x), r.1.max(x))); hi - lo };
            let k = 1.0 / p.size.unwrap_or(across(right).max(across(up))).max(1e-9);
            uv::project_flat(m, &mut layout, &c.faces, b.center(), right * k, up * k);
        }
        Method::Camera => {
            let name = match &p.camera {
                Some(n) => n.clone(),
                None => s.doc.scene.camera.clone().ok_or_else(|| Error::invalid("the scene has no camera; pass \"camera\""))?,
            };
            let to_clip = camera_matrix(s, &name)? * Mat4::from(w.cx.to_world);
            let behind = uv::project_view(m, &mut layout, &c.faces, &to_clip);
            if behind > 0 {
                s.note(format!("{behind} face corners lie behind \"{name}\" and keep their old UVs"));
            }
        }
        Method::Follow => {
            let first = p.face.or_else(|| c.faces.iter().copied().find(|f| m.face_range(*f as usize).len() == 4));
            let first = first.ok_or_else(|| Error::invalid("the method \"follow\" lays out faces with four corners, and there are none here; use \"auto\""))?;
            let done = uv::follow_quads(&t, &mut layout, first, chosen, Follow::default())?;
            if done.len() < c.faces.len() {
                s.note(format!("{} of {} faces were reached from face {first}: only quads that hang together without a seam are", done.len(), c.faces.len()));
            }
            fit(m, &mut layout, &done);
        }
    }
    if arrange {
        // other methods than laying flat do not look at pins
        let used: &[bool] = if matches!(how, Method::Auto | Method::Seams) { &pins } else { &[] };
        arrange_free(s, &t, &mut layout, chosen, used, &Pack { margin: p.margin.clamp(0.0, 0.5), ..Default::default() }, false);
    } else if p.fit {
        fit(m, &mut layout, &c.faces);
    }
    if layout.iter().any(|u| !u.is_finite()) {
        return Err(Error::other("the layout has invalid coordinates; the mesh may have faces without area, see mesh.cleanup"));
    }
    let i = layout_info(&t, &layout, chosen, one, 0);
    let cuts = seams.as_ref().map(|l| l.iter().filter(|b| **b).count());
    drop(t);
    let old = p.name.or_else(|| w.base.uv_maps.get(w.base.active_uv).map(|u| u.name.clone())).unwrap_or_else(|| "UVMap".into());
    let (name, mut r) = write(s, w, Some(&old), layout, seams.filter(|_| p.mark_seams), &p.select, &c.faces)?;
    r["uv_map"] = json!(name);
    if let Some(n) = cuts {
        r["seams_found"] = json!(n);
    }
    r.as_object_mut().unwrap().extend(i.as_object().unwrap().clone());
    Ok(tidy(r))
}
/// World to clip space of a camera object; the picture is -1 to 1.
fn camera_matrix(s: &mut Session, name: &str) -> Result<Mat4> {
    let ObjectData::Camera(data) = &s.doc.object(name)?.data else {
        return Err(Error::invalid(format!("\"{name}\" is not a camera")));
    };
    let camera = s.doc.camera(data)?.clone();
    if camera.kind == CameraKind::Pano {
        return Err(Error::invalid(format!("\"{name}\" is a panorama camera; only perspective and orthographic ones can project UVs")));
    }
    let r = &s.doc.scene.render;
    let (w, h) = (r.resolution_x.max(1), r.resolution_y.max(1));
    let transform = s.matrix_world(name)?;
    let c = EvalCamera { object: name.into(), camera, transform, prev_transform: transform, focus_distance: 1.0 };
    Ok(c.projection(w, h) * c.view())
}

/// Arrange the UV islands in the square without overlap, as big as possible.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PackP {
    object: Option<String>,
    /// faces; default: everything (in edit mode what is selected). Islands stay whole
    select: Option<Select>,
    /// gap between islands, as part of the texture
    #[serde(default = "gap")]
    margin: f32,
    /// islands may turn
    #[serde(default = "yes")]
    rotate: bool,
    /// islands may change size, all by the same factor
    #[serde(default = "yes")]
    scale: bool,
    /// first give all islands the same texture density
    #[serde(default = "yes")]
    average: bool,
    /// UV map; default: the active one
    name: Option<String>,
}
fn pack(s: &mut Session, p: PackP) -> Result<Value> {
    finite("margin", [p.margin])?;
    let (average, o) = (p.average, Pack { margin: p.margin.clamp(0.0, 0.5), rotate: p.rotate, scale: p.scale });
    change(s, &p.object, &p.select, &p.name, true, |s, t, layout, c, pins| {
        arrange_free(s, t, layout, c.flags.as_deref(), pins, &o, average);
        Ok(())
    })
}
/// Pack all islands but those with a pin.
fn arrange_free(s: &mut Session, t: &Topo, layout: &mut [Vec2], chosen: Option<&[bool]>, pins: &[bool], o: &Pack, average: bool) {
    let (free, held) = if pins.is_empty() { (vec![], 0) } else { uv::free_islands(t, layout, chosen, pins) };
    let chosen = if held > 0 { Some(&free[..]) } else { chosen };
    if average {
        uv::average_scale(t, layout, chosen, Vec3::ONE);
    }
    uv::pack(t, layout, chosen, o);
    if held > 0 {
        s.note(format!("{held} island(s) with pinned points stay where they are; the others were packed without looking at them, so they may overlap"));
    }
}
/// Load a layout, let `f` change it, store it. With `whole` the faces grow to whole islands.
fn change(s: &mut Session, object: &Option<String>, select: &Option<Select>, name: &Option<String>, whole: bool, f: impl FnOnce(&mut Session, &Topo, &mut [Vec2], &Chosen, &[bool]) -> Result<()>) -> Result<Value> {
    let w = Work::sized(s, object.as_deref())?;
    let at = map_index(&w.mesh, name)?;
    let map = &w.mesh.uv_maps[at];
    let (name, mut layout) = (map.name.clone(), map.data.to_vec());
    layout.resize(w.mesh.corner_count(), Vec2::ZERO);
    let mut c = choose(&w, select)?;
    let t = Topo::new(&w.mesh);
    if let Some(flags) = c.flags.as_mut().filter(|_| whole) {
        let charts = Charts::of_layout(&t, &layout, None);
        let mut hit = vec![false; charts.faces.len()];
        c.faces.iter().for_each(|f| hit[charts.of[*f as usize] as usize] = true);
        flags.iter_mut().zip(&charts.of).for_each(|(b, i)| *b = hit[*i as usize]);
        c.faces = flags.iter().zip(0..).filter(|(b, _)| **b).map(|(_, f)| f).collect();
    }
    f(s, &t, &mut layout, &c, &uv::pins(&w.mesh, &name))?;
    if layout.iter().any(|u| !u.is_finite()) {
        return Err(Error::invalid("the result has invalid coordinates; the numbers of this call are too large"));
    }
    let i = layout_info(&t, &layout, c.flags.as_deref(), Vec3::ONE, 0);
    drop(t);
    let (name, mut r) = write(s, w, Some(&name), layout, None, select, &c.faces)?;
    r["uv_map"] = json!(name);
    r.as_object_mut().unwrap().extend(i.as_object().unwrap().clone());
    Ok(tidy(r))
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "\"scale\" is one number or [u, v]")]
enum Uv2 {
    One(f32),
    Two([f32; 2]),
}
impl Uv2 {
    fn get(self) -> Vec2 {
        match self {
            Uv2::One(x) => Vec2::splat(x),
            Uv2::Two(v) => v.into(),
        }
    }
}
/// Move, turn and size UVs: the texture appears moved, turned and sized the other way round.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TransformUv {
    object: Option<String>,
    /// faces; default: everything (in edit mode what is selected)
    select: Option<Select>,
    /// [u, v]; 1 = the whole texture
    #[serde(rename = "move")]
    offset: Option<[f32; 2]>,
    /// degrees, counter-clockwise
    #[serde(default)]
    rotate: f32,
    /// one factor or [u, v]: 4 repeats the texture four times, -1 mirrors
    scale: Option<Uv2>,
    /// [u, v]; default: the middle of the UVs
    pivot: Option<[f32; 2]>,
    /// take the whole islands of the picked faces; off: only these faces, torn off from the rest
    #[serde(default = "yes")]
    islands: bool,
    /// first move and size them so that they fill the square
    #[serde(default)]
    fit: bool,
    /// UV map; default: the active one
    name: Option<String>,
}
fn uv_transform(s: &mut Session, p: TransformUv) -> Result<Value> {
    let (offset, size) = (Vec2::from(p.offset.unwrap_or_default()), p.scale.map_or(Vec2::ONE, Uv2::get));
    finite("move", offset.to_array())?;
    finite("scale", size.to_array())?;
    finite("rotate", [p.rotate])?;
    finite("pivot", p.pivot.unwrap_or_default())?;
    if p.offset.is_none() && p.scale.is_none() && p.rotate == 0.0 && !p.fit {
        return Err(Error::invalid("nothing to do; pass \"move\", \"rotate\", \"scale\" or \"fit\""));
    }
    change(s, &p.object, &p.select, &p.name, p.islands, |_, t, layout, c, _| {
        if p.fit {
            fit(t.m, layout, &c.faces);
        }
        let (lo, hi) = uv::bounds(t.m, layout, &c.faces);
        let pivot = p.pivot.map_or((lo + hi) * 0.5, Vec2::from);
        uv::transform(t.m, layout, &c.faces, offset, p.rotate.to_radians(), size, pivot);
        Ok(())
    })
}

/// Relax a layout: lengths inside each island get closer to those on the mesh, islands keep their
/// place, direction and size.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Relax {
    object: Option<String>,
    /// faces; default: everything (in edit mode what is selected). Islands stay whole
    select: Option<Select>,
    #[serde(default = "hundred")]
    iterations: u32,
    /// UV map; default: the active one
    name: Option<String>,
}
fn hundred() -> u32 {
    100
}
fn relax(s: &mut Session, p: Relax) -> Result<Value> {
    at_most("iterations", p.iterations, 10_000)?;
    change(s, &p.object, &p.select, &p.name, true, |_, t, layout, c, pins| {
        uv::minimize_stretch(t, layout, c.flags.as_deref(), p.iterations as usize, Vec3::ONE, pins);
        Ok(())
    })
}

/// Pin UV points: mesh.uv_unwrap and mesh.uv_relax keep them exactly where they are and fit the rest
/// of the island around them; mesh.uv_pack leaves islands with a pin alone.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PinP {
    object: Option<String>,
    /// vertices whose UVs are held; default: what is selected in edit mode
    select: Option<Select>,
    /// take the pins away instead (without `select`: all of them)
    #[serde(default)]
    clear: bool,
    /// UV map; default: the active one
    name: Option<String>,
}
fn uv_pin(s: &mut Session, p: PinP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let map = w.mesh.uv_maps[map_index(&w.mesh, &p.name)?].name.clone();
    let verts = w.pick(&p.select, Domain::Point, if p.clear { Missing::All } else { Missing::Selected })?;
    let mut hit = vec![false; w.mesh.vert_count()];
    verts.iter().for_each(|v| hit[*v as usize] = true);
    let mut pins = uv::pins(&w.mesh, &map);
    pins.resize(w.mesh.corner_count(), false);
    pins.iter_mut().zip(w.mesh.corner_verts.iter()).filter(|x| hit[*x.1 as usize]).for_each(|x| *x.0 = !p.clear);
    let n = pins.iter().filter(|p| **p).count();
    let mut out = (*w.base).clone();
    let name = uv::pin_name(&map);
    out.attributes.retain(|a| a.name != name);
    if n > 0 {
        out.attributes.push(Attribute { name, domain: Domain::Corner, data: AttributeData::Int(pins.iter().map(|p| *p as i32).collect::<Vec<_>>().into()) });
    }
    let mut r = Work { basis: Mat3A::IDENTITY, ..w }.store(s, out)?;
    r["uv_map"] = json!(map);
    r["pinned_corners"] = json!(n);
    Ok(tidy(r))
}

/// Measure a UV layout: islands, how much of the square is filled, stretch (1 = none), overlap and
/// mirrored faces, and how many metres the texture covers.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InfoUv {
    object: Option<String>,
    /// faces; default: everything (in edit mode what is selected)
    select: Option<Select>,
    /// UV map; default: the active one
    name: Option<String>,
    /// list this many of the biggest islands
    #[serde(default = "twenty")]
    limit: usize,
}
fn twenty() -> usize {
    20
}
fn uv_info(s: &mut Session, p: InfoUv) -> Result<Value> {
    let w = Work::sized(s, p.object.as_deref())?;
    let at = map_index(&w.mesh, &p.name)?;
    let c = choose(&w, &p.select)?;
    let map = &w.mesh.uv_maps[at];
    let mut layout = map.data.to_vec();
    layout.resize(w.mesh.corner_count(), Vec2::ZERO);
    let mut r = layout_info(&Topo::new(&w.mesh), &layout, c.flags.as_deref(), Vec3::ONE, p.limit);
    let o = r.as_object_mut().unwrap();
    o.shift_insert(0, "object".into(), json!(w.object));
    o.shift_insert(1, "uv_map".into(), json!(map.name));
    o.shift_insert(2, "maps".into(), w.mesh.uv_maps.iter().map(|u| json!(u.name)).collect());
    Ok(tidy(r))
}
/// Draw a UV layout to a PNG file, to look at it or to paint on: each island in its own colour,
/// mirrored faces red.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Layout {
    object: Option<String>,
    /// where to write the picture (.png)
    path: String,
    /// faces; default: everything (in edit mode what is selected)
    select: Option<Select>,
    /// pixels
    #[serde(default = "thousand")]
    size: u32,
    /// UV map; default: the active one
    name: Option<String>,
}
fn thousand() -> u32 {
    1024
}
fn layout(s: &mut Session, p: Layout) -> Result<Value> {
    let w = Work::sized(s, p.object.as_deref())?;
    let at = map_index(&w.mesh, &p.name)?;
    let c = choose(&w, &p.select)?;
    let mut data = w.mesh.uv_maps[at].data.to_vec();
    data.resize(w.mesh.corner_count(), Vec2::ZERO);
    if !(64..=8192).contains(&p.size) {
        return Err(Error::invalid(format!("\"size\" is {}; use 64 to 8192 pixels", p.size)));
    }
    let path = std::path::Path::new(&p.path);
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return Err(Error::invalid(format!("\"{}\" must end in .png", p.path)));
    }
    let t = Topo::new(&w.mesh);
    uv::picture(&t, &data, c.flags.as_deref(), p.size as usize).save(path)?;
    let mut r = layout_info(&t, &data, c.flags.as_deref(), Vec3::ONE, 0);
    r["path"] = json!(p.path);
    Ok(tidy(r))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MapAction {
    /// a new map, a copy of the active one
    #[default]
    Add,
    Remove,
    /// rename to `to`
    Rename,
    /// use this one for editing and textures
    Active,
}
/// Add, remove, rename or activate UV maps. A mesh can have several, for example one for the texture
/// and one for a light map.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MapP {
    object: Option<String>,
    name: String,
    #[serde(default)]
    action: MapAction,
    /// for `rename`
    to: Option<String>,
}
fn uv_map(s: &mut Session, p: MapP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let mut out = w.mesh.clone();
    let taken = |m: &Mesh, n: &str| m.uv_maps.iter().any(|u| u.name == n);
    match p.action {
        MapAction::Add => {
            if p.name.is_empty() || taken(&out, &p.name) {
                return Err(Error::invalid(format!("there is already a UV map \"{}\"", p.name)));
            }
            let data = uv::active_uv(&out);
            uv::set_uv(&mut out, Some(&p.name), data);
        }
        MapAction::Active => out.active_uv = map_index(&out, &Some(p.name))?,
        MapAction::Remove => {
            let i = map_index(&out, &Some(p.name))?;
            out.uv_maps.remove(i);
            out.active_uv = if out.active_uv > i { out.active_uv - 1 } else { out.active_uv }.min(out.uv_maps.len().saturating_sub(1));
        }
        MapAction::Rename => {
            let i = map_index(&out, &Some(p.name))?;
            let to = p.to.filter(|t| !t.is_empty()).ok_or_else(|| Error::invalid("pass \"to\", the new name"))?;
            if out.uv_maps[i].name != to && taken(&out, &to) {
                return Err(Error::invalid(format!("there is already a UV map \"{to}\"")));
            }
            out.uv_maps[i].name = to;
        }
    }
    let names: Vec<String> = out.uv_maps.iter().map(|u| u.name.clone()).collect();
    let active = names.get(out.active_uv).cloned();
    let object = w.object.clone();
    w.store(s, out)?;
    Ok(json!({ "object": object, "uv_maps": names, "active": active }))
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.uv_unwrap", unwrap);
    r.op("mesh.uv_pack", pack);
    r.op("mesh.uv_transform", uv_transform);
    r.op("mesh.uv_relax", relax);
    r.op("mesh.uv_pin", uv_pin);
    r.op("mesh.uv_info", uv_info).read_only();
    r.op("mesh.uv_layout", layout).read_only();
    r.op("mesh.uv_map", uv_map);
}
