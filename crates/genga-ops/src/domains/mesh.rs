//! Mesh editing, UVs, vertex groups, shape keys, sculpting: `genga_geo::{select, edit, uv, sculpt}` as
//! operators.
//!
//! Points, directions and lengths are in world space, so half a metre is half a metre whatever the
//! scale of the object. [`Work`] turns the mesh into the axes of the scene for that and back again.

mod along;
mod edit;
mod look;
mod relief;
pub use relief::pattern as brush_pattern;
pub(crate) mod remake;
mod shape;
#[cfg(test)]
mod tests;
mod uv;
mod uv_parts;

use crate::*;
use genga_core::*;
use genga_geo::{
    edit::*,
    select::{self, Region, Select, SelectCx},
    topo::Topo,
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};
use std::{borrow::Cow, collections::HashMap, sync::Arc};

pub(crate) fn register(r: &mut Registry) {
    look::register(r);
    edit::register(r);
    shape::register(r);
    relief::register(r);
    along::register(r);
    uv::register(r);
    uv_parts::register(r);
    remake::register(r);
}

// ---------------------------------------------------------------- parameters

/// Which axes coordinates are given in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Space {
    #[default]
    World,
    /// the object's own axes and size
    Local,
}

/// A direction: `"top"`, `"-x"`, `"front"` or `[x, y, z]`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dir(Vec3);
impl<'de> Deserialize<'de> for Dir {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        select::direction(&Value::deserialize(d)?).map(Dir).map_err(serde::de::Error::custom)
    }
}
impl JsonSchema for Dir {
    fn schema_name() -> Cow<'static, str> {
        "Direction".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["string", "array"], "items": { "type": "number" }, "description": "\"x\", \"-y\", \"top\", \"front\"... or [x, y, z]" })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Axis {
    #[default]
    #[serde(alias = "X")]
    X,
    #[serde(alias = "Y")]
    Y,
    #[serde(alias = "Z")]
    Z,
}

/// Soft selection: neighbours follow, less the further away they are.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Soft {
    /// how far it reaches, metres
    radius: f32,
    /// smooth (default), sphere, root, inverse_square, sharp, linear, constant, random
    falloff: Option<String>,
    /// measure along the surface instead of through the air
    #[serde(default)]
    connected: bool,
}
impl Soft {
    fn get(&self) -> Result<Proportional> {
        if !(self.radius > 0.0 && self.radius.is_finite()) {
            return Err(Error::invalid("the radius of \"proportional\" must be more than 0"));
        }
        Ok(Proportional { radius: self.radius, falloff: self.falloff.as_deref().map_or(Ok(Falloff::Smooth), falloff)?, connected: self.connected })
    }
}

/// Parameters that make no sense get an error here instead of a strange mesh later.
fn finite(what: &str, v: impl IntoIterator<Item = f32>) -> Result<()> {
    if v.into_iter().all(|x| x.is_finite()) { Ok(()) } else { Err(Error::invalid(format!("\"{what}\" is not a number"))) }
}
fn at_most(what: &str, v: u32, max: u32) -> Result<u32> {
    if v <= max { Ok(v) } else { Err(Error::invalid(format!("\"{what}\" is {v}; the most is {max}"))) }
}

// ---------------------------------------------------------------- working on a mesh

/// What an operator takes when `select` is missing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// what is selected in the mesh; nothing selected is an error
    Selected,
    /// the same, but everything when nothing is selected
    Any,
    /// everything, except in edit mode
    All,
}
const NONE: Missing = Missing::Selected;

/// A mesh taken out of the document for editing, in the axes and size it has in the scene, around the
/// origin of its object.
struct Work {
    object: String,
    /// as it is in the document
    base: Arc<Mesh>,
    mesh: Mesh,
    /// from the object's axes to those of `mesh`
    basis: Mat3A,
    origin: Vec3,
    cx: SelectCx,
    editing: bool,
}
impl Work {
    /// For work that measures: `mesh` is turned and sized as in the scene.
    fn world(s: &mut Session, object: Option<&str>) -> Result<Work> {
        Work::new(s, object, Space::World)
    }
    fn new(s: &mut Session, object: Option<&str>, space: Space) -> Result<Work> {
        let mut w = Work::plain(s, object)?;
        let to_world = w.cx.to_world;
        if space == Space::Local {
            w.cx.to_world = Affine3A::IDENTITY;
            w.origin = Vec3::ZERO;
        } else if to_world.matrix3 != Mat3A::IDENTITY {
            let size = to_world.matrix3.determinant().abs();
            if size > 1e-18 && size.is_finite() {
                w.basis = to_world.matrix3;
                w.mesh = turned(&w.base, w.basis);
                w.cx.to_world = Affine3A::from_translation(w.origin);
            } else {
                s.note(format!("\"{}\" is flat (a scale of 0), so lengths and directions are in its own axes", w.object));
                w.cx.to_world = Affine3A::IDENTITY;
                w.origin = Vec3::ZERO;
            }
        }
        Ok(w)
    }
    /// For work that belongs to the object, like UVs and sculpting: `mesh` has the size it has in the
    /// scene but keeps the object's own axes.
    fn sized(s: &mut Session, object: Option<&str>) -> Result<Work> {
        let mut w = Work::plain(s, object)?;
        let m = w.cx.to_world.matrix3;
        let size = Vec3::from_array([m.x_axis, m.y_axis, m.z_axis].map(|a| { let l = a.length(); if l > 1e-9 && l.is_finite() { l } else { 1.0 } }));
        if size.distance(Vec3::ONE) > 1e-6 {
            w.basis = Mat3A::from_diagonal(size);
            w.mesh = turned(&w.base, w.basis);
            w.cx.to_world = w.cx.to_world * Affine3A::from_scale(1.0 / size);
        }
        Ok(w)
    }
    /// For work on marks and weights: `mesh` is in the object's own axes, only selectors use the world.
    fn plain(s: &mut Session, object: Option<&str>) -> Result<Work> {
        let object = s.target(object)?;
        let o = s.doc.object(&object)?.clone();
        let base = match &o.data {
            ObjectData::Mesh(m) => s.doc.mesh(m)?.clone(),
            ObjectData::Curve(_) | ObjectData::Font(_) => return Err(Error::invalid(format!("\"{object}\" is a {} object without an editable mesh; make one with object.convert {{\"objects\": \"{object}\", \"to\": \"mesh\"}}", o.data.type_name()))),
            d => {
                let have: Vec<&str> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Mesh(_))).map(|(n, _)| &**n).take(12).collect();
                let have = if have.is_empty() { "there are none yet, see object.add and mesh.create".into() } else { format!("for example \"{}\"", have.join("\", \"")) };
                return Err(Error::invalid(format!("\"{object}\" is a {} object and has no mesh; pass \"object\" with a mesh object ({have})", d.type_name())));
            }
        };
        let free = o.parent.is_none() && o.constraints.is_empty() && o.animation.is_empty() && o.rigid_body.is_none();
        let to_world = if free { Affine3A::from_mat4(o.matrix_basis()) } else { s.matrix_world(&object)? };
        let n = o.materials.len().max(base.materials.len());
        let materials = (0..n).map(|i| o.material_slot(&base.materials, i).map(String::from)).collect();
        let editing = s.doc.selection.mode == Mode::Edit && (s.doc.selection.active.as_ref() == Some(&object) || s.doc.selection.objects.contains(&object));
        Ok(Work { mesh: (*base).clone(), base, basis: Mat3A::IDENTITY, origin: to_world.translation.into(), cx: SelectCx { to_world, materials }, object, editing })
    }
    fn is_turned(&self) -> bool {
        self.basis != Mat3A::IDENTITY
    }
    /// A point of the caller's space in the axes of `mesh`.
    fn point(&self, p: Vec3) -> Vec3 {
        self.cx.to_world.inverse().transform_point3(p)
    }

    fn resolve(&self, sel: &Option<Select>, missing: Missing) -> Select {
        match (sel, missing) {
            (Some(s), _) => s.clone(),
            (None, Missing::Selected) => Select::Selected,
            (None, Missing::Any) if self.editing || self.mesh.vert_select.contains(&1) => Select::Selected,
            (None, Missing::All) if self.editing => Select::Selected,
            _ => Select::All,
        }
    }
    fn pick(&self, sel: &Option<Select>, d: Domain, missing: Missing) -> Result<Vec<u32>> {
        match self.resolve(sel, missing) {
            Select::All if select::count(&self.mesh, d) > 0 => Ok((0..select::count(&self.mesh, d) as u32).collect()),
            s => s.indices(&Topo::new(&self.mesh), d, &self.cx),
        }
    }
    fn flags(&self, sel: &Option<Select>, d: Domain, missing: Missing) -> Result<Vec<bool>> {
        let mut f = vec![false; select::count(&self.mesh, d)];
        self.pick(sel, d, missing)?.iter().for_each(|i| f[*i as usize] = true);
        Ok(f)
    }
    fn region(&self, sel: &Option<Select>, missing: Missing) -> Result<Region> {
        self.resolve(sel, missing).region(&Topo::new(&self.mesh), &self.cx)
    }

    /// Put the edited mesh into the document with its result selected, and say what is there now.
    fn finish(self, s: &mut Session, mut e: Edited) -> Result<Value> {
        if let Some(n) = e.note.take() {
            s.note(n);
        }
        self.store(s, e.selected())
    }
    /// Put a mesh in working axes into the document.
    fn store(self, s: &mut Session, mut m: Mesh) -> Result<Value> {
        if m.positions.iter().any(|p| !p.is_finite()) {
            return Err(Error::invalid("the result has points without a valid position; the numbers of this call are too large"));
        }
        if self.is_turned() {
            m = self.turned_back(m);
        }
        let r = counts(&self.object, &m);
        let ObjectData::Mesh(name) = &s.doc.object(&self.object)?.data else { unreachable!() };
        let name = name.clone();
        let others: Vec<String> = s.doc.objects.iter().filter(|(n, o)| **n != self.object && matches!(&o.data, ObjectData::Mesh(m) if *m == name)).map(|(n, _)| n.clone()).collect();
        if !others.is_empty() && !m.same_shape(&self.base) {
            let more = if others.len() > 5 { format!(" and {} more", others.len() - 5) } else { String::new() };
            s.note(format!("\"{}\"{more} changed as well: it shares the mesh \"{name}\"", others[..others.len().min(5)].join("\", \"")));
        }
        *s.doc.mesh_of_mut(&self.object)? = Mesh { primitive: None, ..m };
        Ok(r)
    }
    /// Back to the object's axes. Points that did not move get exactly their old coordinates.
    fn turned_back(&self, m: Mesh) -> Mesh {
        let inverse = self.basis.inverse();
        let mut out = turned(&m, inverse);
        let key = |p: &Vec3| p.to_array().map(f32::to_bits);
        let old = turned(&Mesh { positions: self.base.positions.clone(), shape_keys: self.base.shape_keys.clone(), ..Default::default() }, self.basis);
        let mut known: HashMap<[u32; 3], Vec3> = HashMap::with_capacity(old.positions.len());
        let sets = |m: &Mesh| -> Vec<Buf<Vec3>> { std::iter::once(m.positions.clone()).chain(m.shape_keys.iter().map(|k| k.positions.clone())).collect() };
        for (now, was) in sets(&old).iter().zip(sets(&self.base)) {
            now.iter().zip(was.iter()).for_each(|(n, w)| { known.entry(key(n)).or_insert(*w); });
        }
        let fix = |new: &mut Buf<Vec3>, from: &Buf<Vec3>| {
            new.make_mut().iter_mut().zip(from.iter()).for_each(|(n, f)| if let Some(w) = known.get(&key(f)) { *n = *w; });
        };
        fix(&mut out.positions, &m.positions);
        for (k, f) in out.shape_keys.iter_mut().zip(&m.shape_keys) {
            fix(&mut k.positions, &f.positions);
        }
        out
    }
}
/// A mesh with every point multiplied by a matrix. Mirroring turns the faces around, so that they
/// still look outwards.
fn turned(m: &Mesh, by: Mat3A) -> Mesh {
    use rayon::prelude::*;
    let mut out = if by.determinant() < 0.0 { flip(m, &(0..m.face_count() as u32).collect::<Vec<_>>()) } else { m.clone() };
    let all = |b: &Buf<Vec3>| -> Buf<Vec3> { b.par_iter().with_min_len(1 << 14).map(|p| by * *p).collect::<Vec<_>>().into() };
    out.positions = all(&out.positions);
    out.shape_keys.iter_mut().for_each(|k| k.positions = all(&k.positions));
    if !out.corner_normals.is_empty() {
        // `flip` turned them around, but outwards stays outwards
        let n = by.inverse().transpose() * if by.determinant() < 0.0 { -1.0 } else { 1.0 };
        out.corner_normals = out.corner_normals.iter().map(|x| (n * *x).normalize_or(Vec3::Z)).collect::<Vec<_>>().into();
    }
    out
}

/// What there is and what is selected.
fn counts(object: &str, m: &Mesh) -> Value {
    let n = |b: &Buf<u8>| b.iter().filter(|x| **x != 0).count();
    json!({
        "object": object, "verts": m.vert_count(), "edges": m.edge_count(), "faces": m.face_count(),
        "selected": { "verts": n(&m.vert_select), "edges": n(&m.edge_select), "faces": n(&m.face_select) },
    })
}
/// Six digits are enough to read, and `0.1` does not turn into `0.10000000149`.
fn tidy(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap();
            if x == 0.0 || !x.is_finite() {
                return json!(0.0);
            }
            let digits = (5 - x.abs().log10().floor() as i32).clamp(0, 12);
            let k = 10f64.powi(digits);
            json!((x * k).round() / k)
        }
        Value::Array(a) => a.into_iter().map(tidy).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, tidy(v))).collect(),
        v => v,
    }
}
/// The shape key an operator writes to: its index, or `None` for the mesh itself.
fn key_index(m: &Mesh, name: &Option<String>) -> Result<Option<usize>> {
    let Some(n) = name else { return Ok(None) };
    match m.shape_keys.iter().position(|k| k.name == *n) {
        Some(0) => Ok(None),
        Some(i) => Ok(Some(i)),
        None if m.shape_keys.is_empty() => Err(Error::invalid(format!("the mesh has no shape keys; add one with mesh.shape_key {{\"name\": \"{n}\"}}"))),
        None => Err(Error::not_found("shape key", n, m.shape_keys.iter().map(|k| &*k.name))),
    }
}
