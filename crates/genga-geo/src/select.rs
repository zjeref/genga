//! Pointing at parts of a mesh. [`Select`] is the JSON language agents use (`{"facing": "top"}`); it
//! resolves to vertices, edges or faces. Also the functions a window needs for clicking around.

use crate::topo::*;
use genga_core::*;
use rayon::prelude::*;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};
use std::borrow::Cow;

/// A description of vertices, edges or faces. See [`Select::HELP`] for the JSON form.
#[derive(Clone, Debug, PartialEq)]
pub enum Select {
    All,
    None,
    /// what is selected in the mesh
    Selected,
    /// open borders
    Boundary,
    /// where the surface is not a clean sheet: wires, more than two faces, neighbours wound against each other
    NonManifold,
    /// parts of no face
    Loose,
    Seam,
    /// edges marked sharp
    MarkedSharp,
    Faces(Vec<u32>),
    Edges(Vec<u32>),
    Verts(Vec<u32>),
    /// faces pointing along a direction, within degrees
    Normal { dir: Vec3, angle: f32 },
    /// the elements furthest along a direction
    Side { dir: Vec3, tolerance: Option<f32> },
    Box { min: Vec3, max: Vec3 },
    Sphere { center: Vec3, radius: f32 },
    Material(String),
    Group { name: String, min: f32 },
    /// faces of a face group
    FaceGroup(Vec<i32>),
    /// faces that were given a name
    Named(String),
    /// edges bent by at least this many degrees
    Sharp(f32),
    /// everything connected to these
    Linked(Box<Select>),
    Loop(Box<Select>),
    Ring(Box<Select>),
    Nearest { point: Vec3, count: usize },
    /// biggest faces, longest edges
    Largest(usize),
    Smallest(usize),
    Sides(usize),
    Random { ratio: f32, seed: u64 },
    /// shortest way between two vertices, or two faces
    Path { from: u32, to: u32, over: Over },
    Similar { what: Similar, to: Box<Select>, tolerance: f32 },
    /// whatever shares a vertex with these
    Touching(Box<Select>),
    And(Vec<Select>),
    Or(Vec<Select>),
    Not(Box<Select>),
    Grow(u32, Box<Select>),
    Shrink(u32, Box<Select>),
}

/// Faces, edges and vertices to work on together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub faces: Vec<u32>,
    pub edges: Vec<u32>,
    pub verts: Vec<u32>,
}

/// How elements resemble each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Similar {
    /// face or vertex direction, degrees
    Normal,
    /// faces in the same plane, metres
    Coplanar,
    /// face area, relative
    Area,
    /// number of corners of a face, faces at an edge, edges at a vertex
    Sides,
    Material,
    /// edge length or face perimeter, relative
    Length,
    /// edge direction, degrees
    Direction,
    /// how much an edge is bent, degrees
    Angle,
}
impl Similar {
    const NAMES: [(&'static str, Similar); 8] = [
        ("normal", Similar::Normal),
        ("coplanar", Similar::Coplanar),
        ("area", Similar::Area),
        ("sides", Similar::Sides),
        ("material", Similar::Material),
        ("length", Similar::Length),
        ("direction", Similar::Direction),
        ("angle", Similar::Angle),
    ];
    fn domain(self) -> Domain {
        match self {
            Similar::Length | Similar::Direction | Similar::Angle => Domain::Edge,
            _ => Domain::Face,
        }
    }
}

/// What selectors need to know besides the mesh.
#[derive(Clone, Debug)]
pub struct SelectCx {
    /// directions and points of selectors are in this space (identity: the mesh's own)
    pub to_world: Affine3A,
    /// material names by slot, as the object shows them
    pub materials: Vec<Option<String>>,
}
impl SelectCx {
    pub fn of(m: &Mesh) -> SelectCx {
        SelectCx { to_world: Affine3A::IDENTITY, materials: m.materials.clone() }
    }
}

const DIRECTIONS: [(&str, Vec3); 14] = [
    ("top", Vec3::Z),
    ("bottom", Vec3::NEG_Z),
    ("left", Vec3::NEG_X),
    ("right", Vec3::X),
    ("front", Vec3::NEG_Y),
    ("back", Vec3::Y),
    ("up", Vec3::Z),
    ("down", Vec3::NEG_Z),
    ("+x", Vec3::X),
    ("-x", Vec3::NEG_X),
    ("+y", Vec3::Y),
    ("-y", Vec3::NEG_Y),
    ("+z", Vec3::Z),
    ("-z", Vec3::NEG_Z),
];
/// `"top"`, `"-x"`, or `[x, y, z]`; front is -Y, right is +X, like the views of the numpad.
pub fn direction(v: &Value) -> Result<Vec3> {
    if let Some(s) = v.as_str() {
        let l = s.to_lowercase();
        let l = if ["x", "y", "z"].contains(&&*l) { format!("+{l}") } else { l };
        return DIRECTIONS.iter().find(|d| d.0 == l).map(|d| d.1).ok_or_else(|| Error::not_found("direction", s, DIRECTIONS.iter().map(|d| d.0)));
    }
    let d = vector(v)?;
    d.try_normalize().ok_or_else(|| Error::invalid(format!("direction {v} has no length")))
}
fn vector(v: &Value) -> Result<Vec3> {
    let a: Vec<f32> = v.as_array().into_iter().flatten().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
    match a[..] {
        [x, y, z] if a.iter().all(|x| x.is_finite()) => Ok(vec3(x, y, z)),
        _ => Err(Error::invalid(format!("expected [x, y, z], got {v}"))),
    }
}
fn number(v: &Value) -> Result<f32> {
    v.as_f64().map(|x| x as f32).ok_or_else(|| Error::invalid(format!("expected a number, got {v}")))
}
fn index(v: &Value) -> Result<u32> {
    v.as_u64().and_then(|x| u32::try_from(x).ok()).ok_or_else(|| Error::invalid(format!("expected an element number, got {v}")))
}
fn index_list(v: &Value) -> Result<Vec<u32>> {
    match v {
        Value::Array(a) => a.iter().map(index).collect(),
        v => Ok(vec![index(v)?]),
    }
}

impl Select {
    /// The whole language, for help texts.
    pub const HELP: &'static str = "\"all\", \"none\", \"selected\", \"boundary\" (open borders), \"nonmanifold\", \"loose\", \"seam\", \"sharp\" (marked edges), or one of: \
{\"faces\": [0, 4]}, {\"edges\": [..]}, {\"verts\": [..]}; {\"facing\": \"top\"|\"bottom\"|\"front\"|\"back\"|\"left\"|\"right\"|[x,y,z], \"angle\": 30} faces that point there; \
{\"side\": \"top\", \"tolerance\": 0.01} what lies furthest there; {\"box\": {\"min\": [..], \"max\": [..]}}; {\"sphere\": {\"center\": [..], \"radius\": 1}}; {\"material\": \"Red\"}; {\"group\": \"Arm\", \"min\": 0.5}; {\"face_group\": 2}; \
{\"sharp\": 30} edges bent by that many degrees or more; {\"loop\": edge}, {\"ring\": edge}; {\"linked\": face} everything connected; {\"nearest\": [x,y,z], \"count\": 1}; {\"largest\": 2}, {\"smallest\": 2}; \
{\"sides\": 4} faces with that many corners; {\"random\": 0.3, \"seed\": 1}; {\"path\": [vert, vert]}, {\"face_path\": [face, face]} shortest way; \
{\"similar\": \"normal\"|\"coplanar\"|\"area\"|\"sides\"|\"material\"|\"length\"|\"direction\"|\"angle\", \"to\": select, \"tolerance\": 5}; {\"touching\": select} what shares a vertex with it. \
Combine: {\"and\": [..]}, {\"or\": [..]}, {\"not\": select}, {\"grow\": 2, \"of\": select}, {\"shrink\": 1, \"of\": select}. A list means \"or\". Front is -Y, right is +X.";
    const WORDS: [(&'static str, Select); 8] = [
        ("all", Select::All),
        ("none", Select::None),
        ("selected", Select::Selected),
        ("boundary", Select::Boundary),
        ("nonmanifold", Select::NonManifold),
        ("loose", Select::Loose),
        ("seam", Select::Seam),
        ("sharp", Select::MarkedSharp),
    ];
    const KEYS: [&'static str; 27] = [
        "faces", "edges", "verts", "facing", "normal", "side", "box", "sphere", "material", "group", "face_group", "sharp", "linked", "loop", "ring", "nearest", "largest", "smallest", "sides", "random", "path", "face_path", "similar", "touching", "and", "or", "not",
    ];

    pub fn parse(v: &Value) -> Result<Select> {
        match v {
            Value::String(s) => {
                let l = s.to_lowercase().replace([' ', '-', '_'], "");
                Self::WORDS.iter().find(|w| w.0 == l).map(|w| w.1.clone()).ok_or_else(|| {
                    if DIRECTIONS.iter().any(|d| d.0 == s.to_lowercase()) {
                        Error::invalid(format!("write {{\"facing\": \"{s}\"}} for faces that point there, or {{\"side\": \"{s}\"}} for what lies furthest there"))
                    } else {
                        Error::not_found("selector", s, Self::WORDS.iter().map(|w| w.0).chain(Self::KEYS))
                    }
                })
            }
            Value::Array(a) if a.iter().any(|x| x.is_number()) => Err(Error::invalid("a plain list of numbers does not say what they are; write {\"faces\": [..]}, {\"edges\": [..]} or {\"verts\": [..]}")),
            Value::Array(a) => Ok(Select::Or(a.iter().map(Self::parse).collect::<Result<_>>()?)),
            Value::Object(o) => Self::parse_object(o),
            v => Err(Error::invalid(format!("expected a selector such as \"all\" or {{\"facing\": \"top\"}}, got {v}"))),
        }
    }
    fn parse_object(o: &serde_json::Map<String, Value>) -> Result<Select> {
        let mut found: Vec<Select> = vec![];
        let mut extras: Vec<&str> = vec![];
        let sub = |v: &Value| Ok::<_, Error>(Box::new(Self::parse(v)?));
        // "linked", "loop" and "ring" take numbers or another selector
        let pick = |v: &Value, numbers: fn(Vec<u32>) -> Select| match index_list(v) {
            Ok(l) => Ok(Box::new(numbers(l))),
            Err(_) if v.is_object() || v.is_string() => sub(v),
            Err(e) => Err(e),
        };
        let extra = |k: &str| o.get(k).filter(|v| !v.is_null());
        let float = |k: &str, default: f32| extra(k).map_or(Ok(default), number);
        for (k, v) in o {
            let s = match &**k {
                "faces" | "face" => Select::Faces(index_list(v)?),
                "edges" | "edge" => Select::Edges(index_list(v)?),
                "verts" | "vertices" | "vert" | "vertex" | "points" => Select::Verts(index_list(v)?),
                "facing" | "normal" => {
                    extras.push("angle");
                    Select::Normal { dir: direction(v)?, angle: float("angle", 30.0)? }
                }
                "side" => {
                    extras.push("tolerance");
                    Select::Side { dir: direction(v)?, tolerance: extra("tolerance").map(number).transpose()? }
                }
                "box" => {
                    let (a, b) = match v {
                        Value::Object(b) => (b.get("min"), b.get("max")),
                        Value::Array(a) if a.len() == 2 => (a.first(), a.get(1)),
                        _ => (None, None),
                    };
                    let (Some(a), Some(b)) = (a, b) else { return Err(Error::invalid(format!("\"box\" wants {{\"min\": [x, y, z], \"max\": [x, y, z]}}, got {v}"))) };
                    let (a, b) = (vector(a)?, vector(b)?);
                    Select::Box { min: a.min(b), max: a.max(b) }
                }
                "sphere" => match (v.get("center"), v.get("radius")) {
                    (Some(c), Some(r)) => Select::Sphere { center: vector(c)?, radius: number(r)? },
                    _ => return Err(Error::invalid(format!("\"sphere\" wants {{\"center\": [x, y, z], \"radius\": r}}, got {v}"))),
                },
                "material" => Select::Material(v.as_str().map(String::from).unwrap_or_else(|| v.to_string())),
                "group" => {
                    extras.push("min");
                    Select::Group { name: v.as_str().ok_or_else(|| Error::invalid("\"group\" wants the name of a vertex group"))?.into(), min: float("min", 0.0)? }
                }
                "face_group" => {
                    let one = |v: &Value| v.as_i64().and_then(|x| i32::try_from(x).ok()).ok_or_else(|| Error::invalid("\"face_group\" wants a number, several numbers [2, 5] or a name; mesh.face_groups shows them"));
                    match v {
                        Value::String(n) => Select::Named(n.clone()),
                        Value::Array(a) => Select::FaceGroup(a.iter().map(one).collect::<Result<_>>()?),
                        v => Select::FaceGroup(vec![one(v)?]),
                    }
                }
                "sharp" => Select::Sharp(number(v)?),
                "linked" => Select::Linked(pick(v, Select::Faces)?),
                "loop" => Select::Loop(pick(v, Select::Edges)?),
                "ring" => Select::Ring(pick(v, Select::Edges)?),
                "nearest" => {
                    extras.push("count");
                    Select::Nearest { point: vector(v)?, count: extra("count").map_or(Ok(1), index)?.max(1) as usize }
                }
                "largest" => Select::Largest(index(v)? as usize),
                "smallest" => Select::Smallest(index(v)? as usize),
                "sides" => Select::Sides(index(v)? as usize),
                "random" => {
                    extras.push("seed");
                    Select::Random { ratio: number(v)?, seed: extra("seed").map_or(Ok(0), index)? as u64 }
                }
                "path" | "face_path" => match index_list(v)?[..] {
                    [from, to] => Select::Path { from, to, over: if k == "path" { Over::Verts } else { Over::Faces } },
                    _ => return Err(Error::invalid(format!("\"{k}\" wants the numbers of two {}", if k == "path" { "vertices" } else { "faces" }))),
                },
                "similar" => {
                    extras.extend(["to", "tolerance"]);
                    let n = v.as_str().unwrap_or("");
                    let what = Similar::NAMES.iter().find(|s| s.0 == n).ok_or_else(|| Error::not_found("similarity", n, Similar::NAMES.iter().map(|s| s.0)))?.1;
                    let default = match what {
                        Similar::Normal | Similar::Direction | Similar::Angle => 1.0,
                        Similar::Coplanar => 1e-4,
                        _ => 0.01,
                    };
                    Select::Similar { what, to: sub(o.get("to").unwrap_or(&json!("selected")))?, tolerance: float("tolerance", default)? }
                }
                "touching" => Select::Touching(sub(v)?),
                "and" => Select::And(v.as_array().ok_or_else(|| Error::invalid("\"and\" wants a list of selectors"))?.iter().map(Self::parse).collect::<Result<_>>()?),
                "or" => Select::Or(v.as_array().ok_or_else(|| Error::invalid("\"or\" wants a list of selectors"))?.iter().map(Self::parse).collect::<Result<_>>()?),
                "not" => Select::Not(sub(v)?),
                "grow" | "shrink" => {
                    extras.push("of");
                    let of = sub(o.get("of").unwrap_or(&json!("selected")))?;
                    if k == "grow" { Select::Grow(index(v)?, of) } else { Select::Shrink(index(v)?, of) }
                }
                "angle" | "tolerance" | "min" | "count" | "seed" | "of" | "to" => continue,
                _ => return Err(Error::not_found("selector", k, Self::KEYS.into_iter().chain(["grow", "shrink"]))),
            };
            found.push(s);
        }
        if let Some(k) = o.keys().find(|k| ["angle", "tolerance", "min", "count", "seed", "of", "to"].contains(&&***k) && !extras.contains(&&***k)) {
            return Err(Error::invalid(format!("\"{k}\" does not belong to this selector: {}", Value::Object(o.clone()))));
        }
        match found.len() {
            0 => Err(Error::invalid("empty selector {}; for example {\"facing\": \"top\"} or \"all\"")),
            1 => Ok(found.pop().unwrap()),
            _ => Ok(Select::And(found)),
        }
    }

    /// What this selector is about by itself, if it is about one kind of element.
    pub fn domain(&self) -> Option<Domain> {
        Some(match self {
            Select::Faces(_) | Select::Normal { .. } | Select::Material(_) | Select::FaceGroup(_) | Select::Named(_) | Select::Linked(_) | Select::Sides(_) | Select::Path { over: Over::Faces, .. } => Domain::Face,
            Select::Edges(_) | Select::Sharp(_) | Select::MarkedSharp | Select::Seam | Select::Boundary | Select::NonManifold | Select::Loop(_) | Select::Ring(_) | Select::Path { .. } => Domain::Edge,
            Select::Verts(_) | Select::Group { .. } | Select::Loose => Domain::Point,
            Select::Similar { what, to, .. } => if *what == Similar::Sides { to.domain()? } else { what.domain() },
            Select::Not(s) | Select::Grow(_, s) | Select::Shrink(_, s) | Select::Touching(s) => s.domain()?,
            Select::And(l) | Select::Or(l) => {
                let mut d = l.iter().filter_map(|s| s.domain());
                let first = d.next()?;
                return d.all(|x| x == first).then_some(first);
            }
            _ => return None,
        })
    }

    /// Element numbers; an empty result is an error that says what there is instead.
    pub fn indices(&self, t: &Topo, d: Domain, cx: &SelectCx) -> Result<Vec<u32>> {
        let mask = self.mask(t, d, cx)?;
        let out: Vec<u32> = mask.iter().zip(0..).filter(|(b, _)| **b).map(|(_, i)| i).collect();
        if out.is_empty() { Err(self.empty(t, d, cx)) } else { Ok(out) }
    }
    /// Everything meant, whatever kind it is. Selectors about one kind give only that kind; others give
    /// all whole faces, edges and vertices inside. Fails when there is nothing.
    pub fn region(&self, t: &Topo, cx: &SelectCx) -> Result<Region> {
        let mut r = Region::default();
        let list = |b: &[bool]| -> Vec<u32> { b.iter().zip(0..).filter(|(b, _)| **b).map(|(_, i)| i).collect() };
        let main = if t.m.face_count() > 0 { Domain::Face } else if t.m.edge_count() > 0 { Domain::Edge } else { Domain::Point };
        let one = self.domain().or(matches!(self, Select::Nearest { .. } | Select::Largest(_) | Select::Smallest(_) | Select::Random { .. }).then_some(main));
        match one {
            Some(Domain::Face) => r.faces = self.indices(t, Domain::Face, cx)?,
            Some(Domain::Edge) => r.edges = self.indices(t, Domain::Edge, cx)?,
            Some(_) => r.verts = self.indices(t, Domain::Point, cx)?,
            None => {
                let v = self.mask(t, Domain::Point, cx)?;
                // the highest vertices, not the faces whose middle is highest
                let of = |d| if matches!(self, Select::Side { .. }) { Ok(convert(t, &v, Domain::Point, d)) } else { self.mask(t, d, cx) };
                r = Region { faces: list(&of(Domain::Face)?), edges: list(&of(Domain::Edge)?), verts: list(&v) };
                if r == Region::default() {
                    return Err(self.empty(t, main, cx));
                }
            }
        }
        Ok(r)
    }
    /// One flag per vertex, edge or face. May be empty of `true`; fails for things that do not exist.
    pub fn mask(&self, t: &Topo, d: Domain, cx: &SelectCx) -> Result<Vec<bool>> {
        let m = t.m;
        let n = count(m, d);
        let list = |items: &[u32], from: Domain| -> Result<Vec<bool>> {
            let have = count(m, from);
            let mut out = vec![false; have];
            for i in items {
                *out.get_mut(*i as usize).ok_or_else(|| Error::invalid(format!("{} {i} does not exist; the mesh has {have} {}{}", singular(from), plural(from), if have > 0 { format!(" (0 to {})", have - 1) } else { String::new() })))? = true;
            }
            Ok(convert(t, &out, from, d))
        };
        let from_edges = |f: &(dyn Fn(usize) -> bool + Sync)| convert(t, &(0..m.edge_count()).map(f).collect::<Vec<_>>(), Domain::Edge, d);
        let from_faces = |f: &(dyn Fn(usize) -> bool + Sync)| convert(t, &(0..m.face_count()).into_par_iter().with_min_len(2048).map(f).collect::<Vec<_>>(), Domain::Face, d);
        let from_verts = |f: &(dyn Fn(usize) -> bool + Sync)| convert(t, &(0..m.vert_count()).into_par_iter().with_min_len(4096).map(f).collect::<Vec<_>>(), Domain::Point, d);
        // normals in the selector's space, by their transposed inverse
        let world = cx.to_world != Affine3A::IDENTITY;
        let normal_matrix = Mat3A::from(cx.to_world.matrix3).inverse().transpose();
        let turn = |n: Vec3| if world { Vec3::from(normal_matrix * Vec3A::from(n)).normalize_or(Vec3::Z) } else { n };
        let place = |v: u32| if world { cx.to_world.transform_point3(m.positions[v as usize]) } else { m.positions[v as usize] };
        Ok(match self {
            Select::All => vec![true; n],
            Select::None => vec![false; n],
            Select::Selected => {
                let flags = flags(m, d);
                if flags.len() == n { flags.iter().map(|x| *x != 0).collect() } else { vec![false; n] }
            }
            Select::Boundary if d == Domain::Face => from_faces(&|f| m.corner_edges[m.face_range(f)].iter().any(|e| t.edge_valence(*e) == 1)),
            Select::Boundary => from_edges(&|e| t.edge_valence(e as u32) == 1),
            Select::NonManifold => {
                let bad: Vec<bool> = (0..m.edge_count() as u32).map(|e| !is_manifold(t, e)).collect();
                if d == Domain::Face { from_faces(&|f| m.corner_edges[m.face_range(f)].iter().any(|e| bad[*e as usize])) } else { convert(t, &bad, Domain::Edge, d) }
            }
            Select::Loose if d == Domain::Point => from_verts(&|v| t.vert_edges()[v].is_empty()),
            Select::Loose => from_edges(&|e| t.edge_valence(e as u32) == 0),
            Select::Seam => from_edges(&|e| m.edge_seam.get(e).is_some_and(|s| *s != 0)),
            Select::MarkedSharp => from_edges(&|e| m.edge_sharp.get(e).is_some_and(|s| *s != 0)),
            Select::Faces(l) => list(l, Domain::Face)?,
            Select::Edges(l) => list(l, Domain::Edge)?,
            Select::Verts(l) => list(l, Domain::Point)?,
            Select::Normal { dir, angle } => {
                let cos = angle.clamp(0.0, 180.0).to_radians().cos() - 1e-5;
                from_faces(&|f| { let r = m.face_normal_raw(f); r != Vec3::ZERO && turn(r.normalize_or(Vec3::Z)).dot(*dir) >= cos })
            }
            Select::Side { dir, tolerance } => {
                let h: Vec<f32> = (0..n).into_par_iter().with_min_len(2048).map(|i| average(m, d, i, place).dot(*dir)).collect();
                let (lo, hi) = h.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |a, x| (a.0.min(*x), a.1.max(*x)));
                let tol = tolerance.unwrap_or((hi - lo) * 1e-4 + hi.abs() * 1e-6);
                h.iter().map(|x| *x >= hi - tol).collect()
            }
            Select::Box { min, max } => {
                let b = Aabb::new(*min - 1e-6, *max + 1e-6);
                from_verts(&|v| b.contains(place(v as u32)))
            }
            Select::Sphere { center, radius } => from_verts(&|v| place(v as u32).distance(*center) <= radius + 1e-6),
            Select::Material(name) => {
                let slots = cx.materials.len().max(1);
                let hit: Vec<u32> = (0..slots as u32).filter(|s| cx.materials.get(*s as usize).and_then(|m| m.as_deref()) == Some(&**name)).collect();
                let hit = match name.parse::<u32>() {
                    _ if !hit.is_empty() => hit,
                    Ok(slot) if (slot as usize) < slots => vec![slot],
                    _ => return Err(Error::not_found("material", name, cx.materials.iter().flatten().map(|m| &**m))),
                };
                from_faces(&|f| hit.contains(&m.material_of(f)))
            }
            Select::Group { name, min } => {
                let g = m.vertex_groups.iter().position(|g| g == name).ok_or_else(|| Error::not_found("vertex group", name, m.vertex_groups.iter().map(|g| &**g)))? as u32;
                from_verts(&|v| m.deform.of(v).iter().any(|w| w.group == g && w.weight > 0.0 && w.weight >= *min))
            }
            Select::FaceGroup(g) => {
                let all = crate::sculpt::face_groups(m);
                from_faces(&|f| g.contains(&all.get(f).copied().unwrap_or(1)))
            }
            Select::Named(n) => {
                let on = crate::sculpt::named_faces(m, n).ok_or_else(|| Error::not_found("named face group", n, crate::sculpt::face_names(m).iter().map(|s| &**s)))?;
                from_faces(&|f| on.get(f).is_some_and(|x| *x != 0))
            }
            Select::Sharp(deg) => {
                let a = bend_angles(t);
                let limit = deg.to_radians() - 1e-4;
                from_edges(&|e| a[e] >= limit)
            }
            Select::Linked(s) => {
                let from = s.mask(t, Domain::Point, cx)?;
                let (g, k) = vert_islands(m);
                let mut hit = vec![false; k];
                from.iter().zip(&g).filter(|(b, _)| **b).for_each(|(_, g)| hit[*g as usize] = true);
                from_verts(&|v| hit[g[v] as usize])
            }
            Select::Loop(s) | Select::Ring(s) => {
                let mut out = vec![false; m.edge_count()];
                for e in s.indices(t, Domain::Edge, cx)? {
                    if !out[e as usize] {
                        let l = if matches!(self, Select::Loop(_)) { t.edge_loop(e).0 } else { t.edge_ring(e).0 };
                        l.into_iter().for_each(|e| out[e as usize] = true);
                    }
                }
                if d == Domain::Face && matches!(self, Select::Ring(_)) {
                    // the band of quads between the ring's edges
                    from_faces(&|f| m.corner_edges[m.face_range(f)].iter().filter(|e| out[**e as usize]).count() == 2)
                } else {
                    convert(t, &out, Domain::Edge, d)
                }
            }
            Select::Nearest { point, count } => {
                let p = if world { cx.to_world.inverse().transform_point3(*point) } else { *point };
                let mut near: Vec<(f32, f32, u32)> = (0..n as u32).into_par_iter().with_min_len(1024).map(|i| { let (a, b) = distance(t, d, i, p); (a, b, i) }).collect();
                let k = (*count).min(n);
                let less = |a: &(f32, f32, u32), b: &(f32, f32, u32)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2));
                if k > 0 && k < n {
                    near.select_nth_unstable_by(k - 1, less);
                }
                let mut out = vec![false; n];
                near[..k].iter().for_each(|x| out[x.2 as usize] = true);
                out
            }
            Select::Largest(k) | Select::Smallest(k) => {
                let from = if d == Domain::Edge { Domain::Edge } else { Domain::Face };
                let mut s: Vec<(f32, u32)> = (0..count(m, from) as u32).map(|i| (size(m, from, i), i)).collect();
                if matches!(self, Select::Largest(_)) {
                    s.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                } else {
                    s.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                }
                let mut out = vec![false; s.len()];
                s.iter().take(*k).for_each(|x| out[x.1 as usize] = true);
                convert(t, &out, from, d)
            }
            Select::Sides(k) => from_faces(&|f| m.face_range(f).len() == *k),
            Select::Random { ratio, seed } => {
                let mut r = Rng::new(*seed);
                (0..n).map(|_| r.f32() < *ratio).collect()
            }
            Select::Path { from, to, over } => {
                let have = if *over == Over::Verts { m.vert_count() } else { m.face_count() };
                if let Some(bad) = [from, to].into_iter().find(|i| **i as usize >= have) {
                    return Err(Error::invalid(format!("{} {bad} does not exist; there are {have}", if *over == Over::Verts { "vertex" } else { "face" })));
                }
                let p = shortest_path(t, *over, *from, *to).ok_or_else(|| Error::invalid(format!("no way from {from} to {to}: they are in separate parts of the mesh")))?;
                match over {
                    Over::Faces => list(&p, Domain::Face)?,
                    Over::Verts if d == Domain::Point => list(&p, Domain::Point)?,
                    Over::Verts => list(&p.windows(2).filter_map(|w| t.find_edge(w[0], w[1])).collect::<Vec<_>>(), Domain::Edge)?,
                }
            }
            Select::Similar { what, to, tolerance } => {
                let from = if *what == Similar::Sides || *what == Similar::Normal && d == Domain::Point { d } else { what.domain() };
                convert(t, &similar(t, *what, from, &to.indices(t, from, cx)?, *tolerance), from, d)
            }
            Select::Touching(s) => {
                let near = s.domain().map_or_else(|| s.mask(t, Domain::Point, cx), |x| Ok(convert(t, &s.mask(t, x, cx)?, x, Domain::Point)))?;
                touching(m, &near, d)
            }
            Select::And(l) => {
                let mut out = vec![true; n];
                for s in l {
                    out.iter_mut().zip(s.mask(t, d, cx)?).for_each(|(a, b)| *a &= b);
                }
                out
            }
            Select::Or(l) => {
                let mut out = vec![false; n];
                for s in l {
                    out.iter_mut().zip(s.mask(t, d, cx)?).for_each(|(a, b)| *a |= b);
                }
                out
            }
            Select::Not(s) => s.mask(t, d, cx)?.into_iter().map(|b| !b).collect(),
            Select::Grow(k, s) => (0..*k).try_fold(s.mask(t, d, cx)?, |a, _| Ok::<_, Error>(more(t, &a, d)))?,
            Select::Shrink(k, s) => (0..*k).try_fold(s.mask(t, d, cx)?, |a, _| Ok::<_, Error>(less(t, &a, d)))?,
        })
    }

    /// Why a selector matched nothing, and what would.
    fn empty(&self, t: &Topo, d: Domain, cx: &SelectCx) -> Error {
        let m = t.m;
        let what = plural(d);
        if count(m, d) == 0 {
            return Error::invalid(format!("the mesh has no {what} ({} vertices, {} edges, {} faces)", m.vert_count(), m.edge_count(), m.face_count()));
        }
        // it may have found something of another kind
        for other in [Domain::Face, Domain::Edge, Domain::Point] {
            if other != d {
                let found = self.mask(t, other, cx).map_or(0, |x| x.iter().filter(|b| **b).count());
                if found > 0 && self.domain().is_none_or(|x| x == other) {
                    return Error::invalid(format!("the selection holds {found} {} but no whole {}; use {{\"touching\": ...}} to take the {what} around it, or select {what}", if found == 1 { singular(other) } else { plural(other) }, singular(d)));
                }
            }
        }
        let world = cx.to_world != Affine3A::IDENTITY;
        let space = if world { "world" } else { "local" };
        let msg = match self {
            Select::Selected => format!("nothing is selected in the mesh; pass \"select\", for example \"all\", {{\"facing\": \"top\"}} or {{\"{what}\": [0]}}"),
            Select::None => format!("\"none\" selects no {what}"),
            Select::Normal { dir, angle } => {
                let nm = Mat3A::from(cx.to_world.matrix3).inverse().transpose();
                let normals: Vec<Vec3> = m.face_normals().iter().map(|n| Vec3::from(nm * Vec3A::from(*n)).normalize_or(Vec3::Z)).collect();
                let best = normals.iter().map(|n| n.dot(*dir)).fold(-1.0f32, f32::max).clamp(-1.0, 1.0).acos().to_degrees();
                let sides: Vec<String> = DIRECTIONS[..6].iter().filter_map(|(name, d)| { let k = normals.iter().filter(|n| n.dot(*d) > 0.86).count(); (k > 0).then(|| format!("{name} {k}")) }).collect();
                format!("no face points {} within {angle} degrees ({space} space); the closest is {best:.0} degrees off. Faces by direction: {}", show(*dir), if sides.is_empty() { "none along an axis".into() } else { sides.join(", ") })
            }
            Select::Box { min, max } => { let b = m.bounds().transformed(&cx.to_world); format!("no {what} inside the box {} to {}; the mesh spans {} to {} in {space} space", show(*min), show(*max), show(b.min), show(b.max)) }
            Select::Sphere { center, radius } => { let b = m.bounds().transformed(&cx.to_world); format!("no {what} within {radius} of {}; the mesh spans {} to {} in {space} space", show(*center), show(b.min), show(b.max)) }
            Select::Material(n) => format!("material \"{n}\" is in a slot, but no face uses it"),
            Select::Group { name, min } => {
                let g = m.vertex_groups.iter().position(|g| g == name).unwrap_or(0) as u32;
                let top = m.deform.weights.iter().filter(|w| w.group == g).map(|w| w.weight).fold(0.0, f32::max);
                format!("no {what} with weight {min} or more in group \"{name}\"; its largest weight is {top}")
            }
            Select::FaceGroup(g) => {
                let mut all = crate::sculpt::face_groups(m);
                all.sort_unstable();
                all.dedup();
                if all.is_empty() { "the mesh has no face groups; make some with mesh.face_groups {\"by\": \"sharp\"}".into() } else { format!("no face is in group {}; there are {}", g.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(" or "), all.iter().take(30).map(|g| g.to_string()).collect::<Vec<_>>().join(", ")) }
            }
            Select::Named(n) => format!("no face has the name \"{n}\" any more"),
            Select::Sharp(deg) => format!("no edge is bent by {deg} degrees or more; the sharpest has {:.0}", bend_angles(t).into_iter().fold(0.0, f32::max).to_degrees()),
            Select::Sides(k) => {
                let mut h: std::collections::BTreeMap<usize, usize> = Default::default();
                m.faces().for_each(|f| *h.entry(f.len()).or_default() += 1);
                format!("no face has {k} sides; there are {}", h.iter().take(12).map(|(s, n)| format!("{n} with {s}")).collect::<Vec<_>>().join(", "))
            }
            Select::Boundary => "the mesh has no open border: it is closed".into(),
            Select::NonManifold => "nothing is non-manifold: the mesh is clean".into(),
            Select::Loose => "nothing is loose".into(),
            Select::Seam => "no edge is marked as a seam; see mesh.mark".into(),
            Select::MarkedSharp => "no edge is marked sharp; {\"sharp\": 30} finds edges by angle, mesh.mark marks them".into(),
            Select::And(l) => {
                let parts: Vec<String> = l.iter().map(|s| s.mask(t, d, cx).map_or("an error".into(), |x| x.iter().filter(|b| **b).count().to_string())).collect();
                format!("no {what} match all parts of \"and\"; alone they match {}", parts.join(", "))
            }
            Select::Shrink(..) => format!("nothing is left after shrinking the selection of {what}"),
            _ => format!("the selection matches no {what}; the mesh has {} vertices, {} edges, {} faces", m.vert_count(), m.edge_count(), m.face_count()),
        };
        Error::invalid(msg)
    }
}
fn show(v: Vec3) -> String {
    if let Some(d) = DIRECTIONS[..6].iter().find(|d| d.1.distance(v) < 1e-4) {
        return d.0.into();
    }
    let r = |x: f32| ((x * 1000.0).round() / 1000.0) + 0.0;
    format!("[{}, {}, {}]", r(v.x), r(v.y), r(v.z))
}
impl<'de> Deserialize<'de> for Select {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Select::parse(&Value::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}
impl JsonSchema for Select {
    fn schema_name() -> Cow<'static, str> {
        "Select".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["string", "object", "array"], "description": "elements: \"all\", {\"facing\": \"top\"}, {\"faces\": [0]}, {\"sharp\": 30}...; full list in the help of mesh.select" })
    }
}

fn singular(d: Domain) -> &'static str {
    match d {
        Domain::Point => "vertex",
        Domain::Edge => "edge",
        Domain::Face => "face",
        Domain::Corner => "corner",
    }
}
fn plural(d: Domain) -> &'static str {
    match d {
        Domain::Point => "verts",
        Domain::Edge => "edges",
        Domain::Face => "faces",
        Domain::Corner => "corners",
    }
}
/// How many elements of a kind the mesh has.
pub fn count(m: &Mesh, d: Domain) -> usize {
    match d {
        Domain::Point => m.vert_count(),
        Domain::Edge => m.edge_count(),
        Domain::Face => m.face_count(),
        Domain::Corner => m.corner_count(),
    }
}
fn flags(m: &Mesh, d: Domain) -> &Buf<u8> {
    match d {
        Domain::Edge => &m.edge_select,
        Domain::Face => &m.face_select,
        _ => &m.vert_select,
    }
}
/// Mean position of an element's vertices.
fn average(m: &Mesh, d: Domain, i: usize, place: impl Fn(u32) -> Vec3) -> Vec3 {
    match d {
        Domain::Edge => (place(m.edges[i][0]) + place(m.edges[i][1])) * 0.5,
        Domain::Face => { let v = m.face_verts(i); v.iter().map(|v| place(*v)).sum::<Vec3>() / v.len() as f32 }
        _ => place(i as u32),
    }
}
/// Middle of a vertex, edge or face.
pub fn center(m: &Mesh, d: Domain, i: u32) -> Vec3 {
    average(m, d, i as usize, |v| m.positions[v as usize])
}
fn size(m: &Mesh, d: Domain, i: u32) -> f32 {
    match d {
        Domain::Edge => { let [a, b] = m.edges[i as usize]; m.positions[a as usize].distance(m.positions[b as usize]) }
        _ => m.face_normal_raw(i as usize).length() * 0.5,
    }
}
/// Distance to the element, then to its middle (decides between faces that share the closest point).
fn distance(t: &Topo, d: Domain, i: u32, p: Vec3) -> (f32, f32) {
    let m = t.m;
    let at = |v: u32| m.positions[v as usize];
    let c = center(m, d, i).distance(p);
    let near = match d {
        Domain::Edge => {
            let [a, b] = m.edges[i as usize].map(at);
            let u = (b - a) * ((p - a).dot(b - a) / (b - a).length_squared().max(1e-30)).clamp(0.0, 1.0);
            (a + u).distance(p)
        }
        Domain::Face => {
            let v = m.face_verts(i as usize);
            (1..v.len() - 1).map(|k| crate::bvh::closest_on_triangle(p, [at(v[0]), at(v[k]), at(v[k + 1])]).distance(p)).fold(f32::INFINITY, f32::min)
        }
        _ => c,
    };
    // differences below a millionth are noise
    ((near * 1e6).round() * 1e-6, c)
}
/// Angle between the two faces of every edge, in radians; 0 for borders and wires.
pub fn bend_angles(t: &Topo) -> Vec<f32> {
    let n = t.m.face_normals();
    t.edge_corners().iter().map(|c| if let [a, b] = c { n[t.face_of(*a) as usize].dot(n[t.face_of(*b) as usize]).clamp(-1.0, 1.0).acos() } else { 0.0 }).collect()
}
/// Exactly two faces, wound the same way.
pub fn is_manifold(t: &Topo, e: u32) -> bool {
    matches!(t.edge_corners()[e as usize], [a, b] if t.m.corner_verts[a as usize] != t.m.corner_verts[b as usize])
}

/// Turn a selection of one kind into another. Upwards (vertices to faces) an element counts when all
/// of its parts are selected; downwards (faces to vertices) every part of a selected one does.
pub fn convert(t: &Topo, from: &[bool], a: Domain, b: Domain) -> Vec<bool> {
    let m = t.m;
    let verts = |hit: &mut dyn FnMut(u32)| match a {
        Domain::Face => (0..m.face_count()).filter(|f| from[*f]).for_each(|f| m.face_verts(f).iter().for_each(|v| hit(*v))),
        _ => (0..m.edge_count()).filter(|e| from[*e]).for_each(|e| m.edges[e].iter().for_each(|v| hit(*v))),
    };
    match (a, b) {
        _ if a == b => from.to_vec(),
        (_, Domain::Point) => {
            let mut out = vec![false; m.vert_count()];
            verts(&mut |v| out[v as usize] = true);
            out
        }
        (Domain::Face, Domain::Edge) => {
            let mut out = vec![false; m.edge_count()];
            (0..m.face_count()).filter(|f| from[*f]).for_each(|f| m.corner_edges[m.face_range(f)].iter().for_each(|e| out[*e as usize] = true));
            out
        }
        (Domain::Edge, Domain::Face) => (0..m.face_count()).map(|f| m.corner_edges[m.face_range(f)].iter().all(|e| from[*e as usize])).collect(),
        (_, Domain::Edge) => m.edges.iter().map(|e| from[e[0] as usize] && from[e[1] as usize]).collect(),
        (_, Domain::Face) => m.faces().map(|f| f.iter().all(|v| from[*v as usize])).collect(),
        _ => vec![false; count(m, b)],
    }
}
/// Elements that share a vertex with the flagged vertices.
fn touching(m: &Mesh, near: &[bool], d: Domain) -> Vec<bool> {
    match d {
        Domain::Face => m.faces().map(|f| f.iter().any(|v| near[*v as usize])).collect(),
        Domain::Edge => m.edges.iter().map(|e| near[e[0] as usize] || near[e[1] as usize]).collect(),
        _ => {
            let mut out = near.to_vec();
            m.edges.iter().filter(|e| near[e[0] as usize] || near[e[1] as usize]).for_each(|e| e.iter().for_each(|v| out[*v as usize] = true));
            out
        }
    }
}
/// One step more all around (across faces, so corners fill up too).
pub fn more(t: &Topo, sel: &[bool], d: Domain) -> Vec<bool> {
    let m = t.m;
    let v = convert(t, sel, d, Domain::Point);
    if d == Domain::Face {
        return touching(m, &v, d);
    }
    let mut out = v.clone();
    m.faces().filter(|f| f.iter().any(|x| v[*x as usize])).for_each(|f| f.iter().for_each(|x| out[*x as usize] = true));
    m.edges.iter().filter(|e| v[e[0] as usize] || v[e[1] as usize]).for_each(|e| e.iter().for_each(|x| out[*x as usize] = true));
    convert(t, &out, Domain::Point, d)
}
/// One step less all around.
pub fn less(t: &Topo, sel: &[bool], d: Domain) -> Vec<bool> {
    let m = t.m;
    // vertices next to something that is not selected
    let mut rim = vec![false; m.vert_count()];
    match d {
        Domain::Face => (0..m.face_count()).filter(|f| !sel[*f]).for_each(|f| m.face_verts(f).iter().for_each(|v| rim[*v as usize] = true)),
        _ => {
            let v = convert(t, sel, d, Domain::Point);
            rim.iter_mut().zip(&v).for_each(|(r, v)| *r = !v);
            let out = rim.clone();
            m.faces().filter(|f| f.iter().any(|x| out[*x as usize])).for_each(|f| f.iter().for_each(|x| rim[*x as usize] = true));
            m.edges.iter().filter(|e| out[e[0] as usize] || out[e[1] as usize]).for_each(|e| e.iter().for_each(|x| rim[*x as usize] = true));
        }
    }
    (0..sel.len()).map(|i| sel[i] && !match d {
        Domain::Face => m.face_verts(i).iter().any(|v| rim[*v as usize]),
        Domain::Edge => m.edges[i].iter().any(|v| rim[*v as usize]),
        _ => rim[i],
    }).collect()
}
/// Elements that resemble any of `to`.
pub fn similar(t: &Topo, what: Similar, d: Domain, to: &[u32], tolerance: f32) -> Vec<bool> {
    let m = t.m;
    let n = count(m, d);
    let near = |keys: Vec<f32>, relative: bool| -> Vec<bool> {
        let mut want: Vec<f32> = to.iter().map(|i| keys[*i as usize]).collect();
        want.sort_by(f32::total_cmp);
        keys.iter().map(|k| {
            let i = want.partition_point(|w| w < k);
            [i.wrapping_sub(1), i].iter().filter_map(|i| want.get(*i)).any(|w| (w - k).abs() <= if relative { tolerance * w.abs().max(1e-12) } else { tolerance })
        }).collect()
    };
    let directions = |v: Vec<Vec3>, signed: bool, extra: Option<Vec<f32>>| -> Vec<bool> {
        let cos = if extra.is_some() { 0.9999 } else { tolerance.to_radians().cos() - 1e-6 };
        // many samples often point the same few ways
        let mut want: Vec<(Vec3, f32)> = vec![];
        for i in to {
            let w = (v[*i as usize], extra.as_ref().map_or(0.0, |e| e[*i as usize]));
            if want.len() < 4096 && !want.iter().any(|x| x.0.dot(w.0) > 0.999999 && (x.1 - w.1).abs() < tolerance * 0.1) {
                want.push(w);
            }
        }
        (0..v.len()).into_par_iter().with_min_len(1024).map(|i| want.iter().any(|w| { let c = v[i].dot(w.0); (if signed { c } else { c.abs() }) >= cos && extra.as_ref().is_none_or(|e| (e[i] - w.1).abs() <= tolerance) })).collect()
    };
    match what {
        Similar::Normal if d == Domain::Point => directions(m.vert_normals(), true, None),
        Similar::Normal => directions(m.face_normals(), true, None),
        Similar::Coplanar => {
            let n = m.face_normals();
            let h = (0..n.len()).map(|f| n[f].dot(m.face_center(f))).collect();
            directions(n, true, Some(h))
        }
        Similar::Area => near((0..n as u32).map(|f| size(m, Domain::Face, f)).collect(), true),
        Similar::Sides => {
            let k: Vec<usize> = match d {
                Domain::Face => m.faces().map(|f| f.len()).collect(),
                Domain::Edge => (0..n as u32).map(|e| t.edge_valence(e)).collect(),
                _ => (0..n).map(|v| t.vert_edges()[v].len()).collect(),
            };
            let want: std::collections::HashSet<usize> = to.iter().map(|i| k[*i as usize]).collect();
            k.iter().map(|k| want.contains(k)).collect()
        }
        Similar::Material => {
            let want: std::collections::HashSet<u32> = to.iter().map(|f| m.material_of(*f as usize)).collect();
            (0..n).map(|f| want.contains(&m.material_of(f))).collect()
        }
        Similar::Length => near((0..n as u32).map(|e| size(m, Domain::Edge, e)).collect(), true),
        Similar::Direction => directions(m.edges.iter().map(|e| (m.positions[e[1] as usize] - m.positions[e[0] as usize]).normalize_or_zero()).collect(), false, None),
        Similar::Angle => near(bend_angles(t).into_iter().map(f32::to_degrees).collect(), false),
    }
}

/// Selected elements of a mesh.
pub fn selection(m: &Mesh, d: Domain) -> Vec<u32> {
    flags(m, d).iter().zip(0..).filter(|(s, _)| **s != 0).map(|(_, i)| i).collect()
}
/// The most specific kind that is selected: faces, else edges, else vertices.
pub fn selected_domain(m: &Mesh) -> Option<Domain> {
    [Domain::Face, Domain::Edge, Domain::Point].into_iter().find(|d| flags(m, *d).contains(&1))
}
/// Select these and their parts, nothing else.
pub fn set_elements(m: &mut Mesh, verts: &[u32], edges: &[u32], faces: &[u32]) {
    let (mut v, mut e, mut f) = (vec![0u8; m.vert_count()], vec![0u8; m.edge_count()], vec![0u8; m.face_count()]);
    for i in faces {
        f[*i as usize] = 1;
        for c in m.face_range(*i as usize) {
            v[m.corner_verts[c] as usize] = 1;
            e[m.corner_edges[c] as usize] = 1;
        }
    }
    for i in edges {
        e[*i as usize] = 1;
        m.edges[*i as usize].iter().for_each(|x| v[*x as usize] = 1);
    }
    verts.iter().for_each(|i| v[*i as usize] = 1);
    let pack = |x: Vec<u8>| if x.contains(&1) { x.into() } else { Buf::new() };
    (m.vert_select, m.edge_select, m.face_select) = (pack(v), pack(e), pack(f));
}
/// Select exactly these elements of one kind; the other kinds follow (as when clicking in that mode).
pub fn set_selection(m: &mut Mesh, mask: &[bool], d: Domain) {
    let (v, e, f) = {
        let t = Topo::new(m);
        let v = convert(&t, mask, d, Domain::Point);
        (v, convert(&t, mask, d, Domain::Edge), convert(&t, mask, d, Domain::Face))
    };
    let pack = |x: &[bool]| if x.contains(&true) { x.iter().map(|b| *b as u8).collect() } else { Buf::new() };
    (m.vert_select, m.edge_select, m.face_select) = (pack(&v), pack(&e), pack(&f));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prim(v: Value) -> Mesh {
        serde_json::from_value::<Primitive>(v).unwrap().build()
    }
    fn n(m: &Mesh, s: Value, d: Domain) -> usize {
        let sel = Select::parse(&s).unwrap_or_else(|e| panic!("{s}: {e}"));
        sel.mask(&Topo::new(m), d, &SelectCx::of(m)).unwrap_or_else(|e| panic!("{s}: {e}")).iter().filter(|b| **b).count()
    }
    fn err(m: &Mesh, s: Value, d: Domain) -> String {
        match Select::parse(&s) {
            Ok(sel) => sel.indices(&Topo::new(m), d, &SelectCx::of(m)).unwrap_err().to_string(),
            Err(e) => e.to_string(),
        }
    }
    use Domain::{Edge, Face, Point};

    #[test]
    fn selectors_on_a_cube() {
        let m = prim(json!({"shape": "cube"}));
        for (s, v, e, f) in [
            (json!("all"), 8, 12, 6),
            (json!({"facing": "top"}), 4, 4, 1),
            (json!({"side": "top"}), 4, 4, 1),
            (json!({"normal": [0, -1, 0.1], "angle": 10}), 4, 4, 1),
            (json!({"box": {"min": [-2, -2, 0], "max": [2, 2, 2]}}), 4, 4, 1),
            (json!({"sharp": 80}), 8, 12, 6),
            (json!({"sharp": 91}), 0, 0, 0),
            (json!({"or": [{"facing": "top"}, {"facing": "front"}]}), 6, 7, 2),
            (json!([{"facing": "top"}, {"facing": "front"}]), 6, 7, 2),
            (json!({"and": [{"facing": "top"}, {"facing": "front"}]}), 2, 1, 0),
            (json!({"not": {"facing": "top"}}), 4, 8, 5),
            (json!({"nearest": [0.9, 0, 1.2]}), 1, 1, 1),
            (json!({"linked": 0}), 8, 12, 6),
            (json!({"ring": 0}), 8, 4, 4),
            (json!({"grow": 1, "of": {"facing": "top"}}), 8, 12, 5),
            (json!({"touching": {"facing": "top"}}), 8, 8, 5),
            (json!({"sides": 4}), 8, 12, 6),
            (json!({"similar": "normal", "to": {"faces": [5]}, "tolerance": 91}), 8, 12, 5),
            (json!({"path": [0, 7]}), 4, 3, 0),
        ] {
            assert_eq!((n(&m, s.clone(), Point), n(&m, s.clone(), Edge), n(&m, s.clone(), Face)), (v, e, f), "{s}");
        }
    }
    #[test]
    fn natural_domains() {
        for (s, d) in [
            (json!({"facing": "top"}), Some(Face)),
            (json!({"sharp": 30}), Some(Edge)),
            (json!({"not": {"loop": 3}}), Some(Edge)),
            (json!({"group": "a"}), Some(Point)),
            (json!("all"), None),
            (json!({"and": [{"facing": "top"}, {"box": [[0, 0, 0], [1, 1, 1]]}]}), Some(Face)),
            (json!({"or": [{"faces": 1}, {"edges": 1}]}), None),
        ] {
            assert_eq!(Select::parse(&s).unwrap().domain(), d, "{s}");
        }
    }
    #[test]
    fn grids_grow_and_shrink() {
        let m = prim(json!({"shape": "grid", "x_subdivisions": 4, "y_subdivisions": 4}));
        assert_eq!(n(&m, json!("boundary"), Edge), 16);
        assert_eq!(n(&m, json!("boundary"), Face), 12);
        assert_eq!(n(&m, json!({"grow": 1, "of": {"faces": [5]}}), Face), 9);
        assert_eq!(n(&m, json!({"shrink": 1, "of": {"grow": 1, "of": {"faces": [5]}}}), Face), 4, "borders do not shrink");
        assert_eq!(n(&m, json!({"grow": 1, "of": {"verts": [0]}}), Point), 4);
        assert_eq!(n(&m, json!({"side": "right"}), Point), 5);
        assert_eq!(n(&m, json!({"side": "right"}), Face), 4);
        assert_eq!(n(&m, json!({"nearest": [0, 0, 0], "count": 4}), Face), 4);
        let half = n(&m, json!({"random": 0.5, "seed": 3}), Edge);
        assert!(half > 10 && half < 30 && half == n(&m, json!({"random": 0.5, "seed": 3}), Edge));
    }
    #[test]
    fn world_space_follows_the_object() {
        let m = prim(json!({"shape": "cube"}));
        let cx = SelectCx { to_world: Affine3A::from_scale_rotation_translation(vec3(1.0, 1.0, 3.0), Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), vec3(0.0, 0.0, 10.0)), materials: vec![] };
        let t = Topo::new(&m);
        // local +Z now points to world -Y (front)
        let f = Select::parse(&json!({"facing": "front"})).unwrap().indices(&t, Face, &cx).unwrap();
        assert!(m.face_normals()[f[0] as usize].z > 0.9 && f.len() == 1);
        let f = Select::parse(&json!({"nearest": [0, 0, 100]})).unwrap().indices(&t, Face, &cx).unwrap();
        assert!(m.face_normals()[f[0] as usize].y > 0.9);
    }
    #[test]
    fn mistakes_get_answers() {
        let mut m = prim(json!({"shape": "plane"}));
        m.materials = vec![Some("Red".into())];
        for (s, d, want) in [
            (json!({"facing": "bottom"}), Face, "top 1"),
            (json!({"faces": [7]}), Face, "has 1 faces (0 to 0)"),
            (json!({"material": "Rad"}), Face, "did you mean \"Red\""),
            (json!({"sharp": 30}), Edge, "the sharpest has 0"),
            (json!({"edges": [0]}), Face, "1 edge but no whole face"),
            (json!("selected"), Face, "nothing is selected"),
            (json!({"box": {"min": [5, 5, 5], "max": [6, 6, 6]}}), Point, "spans [-1, -1, 0] to [1, 1, 0]"),
            (json!({"facng": "top"}), Face, "did you mean \"facing\""),
            (json!("top"), Face, "{\"facing\": \"top\"}"),
            (json!([1, 2]), Face, "{\"faces\": [..]}"),
            (json!({"facing": "top", "seed": 1}), Face, "\"seed\" does not belong"),
            (json!({"sides": 5}), Face, "1 with 4"),
            (json!({"group": "Arm"}), Point, "there are no vertex groups"),
        ] {
            let e = err(&m, s.clone(), d);
            assert!(e.contains(want), "{s}: {e}");
        }
    }
    #[test]
    fn flags_follow_the_clicked_kind() {
        let mut m = prim(json!({"shape": "cube"}));
        let top = Select::parse(&json!({"side": "top"})).unwrap().mask(&Topo::new(&m), Point, &SelectCx::of(&m)).unwrap();
        set_selection(&mut m, &top, Point);
        assert_eq!((selection(&m, Point).len(), selection(&m, Edge).len(), selection(&m, Face).len()), (4, 4, 1));
        m.validate().unwrap();
        assert_eq!(selected_domain(&m), Some(Face));
    }
}
