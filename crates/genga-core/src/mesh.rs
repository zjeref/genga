//! Polygon meshes: vertices, edges and n-gon faces with corners ("loops"), plus attributes.
//!
//! Layout is structure-of-arrays, like Blender's: face `f` owns corners
//! `face_offsets[f]..face_offsets[f + 1]`, corner `c` is at vertex `corner_verts[c]` and starts edge
//! `corner_edges[c]` (which runs to the next corner). Faces wind counter-clockwise seen from outside.
//!
//! Optional arrays are either empty (= default everywhere) or have exactly one entry per element.

use crate::*;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mesh {
    /// Set while the mesh is still exactly this parametric shape. Files then store the recipe, not
    /// the arrays, so scenes stay short enough to read and edit as text. Editing clears it.
    pub primitive: Option<Primitive>,

    pub positions: Buf<Vec3>,
    pub edges: Buf<[u32; 2]>,
    /// `faces + 1` entries (or empty when there are no faces)
    pub face_offsets: Buf<u32>,
    pub corner_verts: Buf<u32>,
    pub corner_edges: Buf<u32>,

    /// per face: material slot index
    pub face_material: Buf<u32>,
    /// per face: 1 = smooth shaded
    pub face_smooth: Buf<u8>,
    /// per edge: 1 = never smooth across this edge
    pub edge_sharp: Buf<u8>,
    /// per edge: 1 = UV seam
    pub edge_seam: Buf<u8>,
    /// per edge, 0..1: how much subdivision keeps this edge sharp
    pub edge_crease: Buf<f32>,
    /// per edge, 0..1
    pub edge_bevel_weight: Buf<f32>,
    /// per corner: imported split normals; empty = computed from smooth/sharp flags
    pub corner_normals: Buf<Vec3>,

    pub uv_maps: Vec<UvMap>,
    pub active_uv: usize,
    pub colors: Vec<ColorAttribute>,
    pub active_color: usize,

    /// names; weights are in `deform`
    pub vertex_groups: Vec<String>,
    pub deform: Deform,
    /// index 0 is the basis. Values live on the *object* (`Object::shape_keys`), so two characters
    /// can share a mesh and still have different expressions.
    pub shape_keys: Vec<ShapeKey>,

    /// edit-mode selection: 1 = selected, empty = nothing. Not part of the shape.
    pub vert_select: Buf<u8>,
    pub edge_select: Buf<u8>,
    pub face_select: Buf<u8>,

    /// any other named per-element data
    pub attributes: Vec<Attribute>,
    /// material per slot; an object can override single slots (`Object::materials`)
    pub materials: Vec<Option<String>>,
    /// rougher and finer versions for sculpting; this mesh is the one at work. See `genga_geo::sculpt`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub levels: Option<std::sync::Arc<SculptLevels>>,
}
/// The other levels of a mesh that is sculpted from rough to fine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SculptLevels {
    /// rougher ones, the roughest first
    pub below: Vec<SculptLevel>,
    /// finer ones, the next one first
    pub above: Vec<SculptLevel>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SculptLevel {
    pub mesh: std::sync::Arc<Mesh>,
    /// what is between this level and its neighbour towards the one at work: for every point of the
    /// finer of the two, how far it is from the divided rough one, in the axes of that surface
    pub detail: Buf<Vec3>,
    /// divided round, not flat
    pub smooth: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UvMap {
    pub name: String,
    /// per corner
    pub data: Buf<Vec2>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Domain {
    #[default]
    Point,
    Edge,
    Face,
    Corner,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorAttribute {
    pub name: String,
    /// `Point` or `Corner`
    pub domain: Domain,
    /// linear RGBA
    pub data: Buf<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attribute {
    pub name: String,
    pub domain: Domain,
    pub data: AttributeData,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "values", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AttributeData {
    Float(Buf<f32>),
    Int(Buf<i32>),
    Vector(Buf<Vec3>),
    Color(Buf<[f32; 4]>),
}

impl AttributeData {
    /// `n` zeros (white for colours) of the same type.
    pub fn filled(&self, n: usize) -> AttributeData {
        match self {
            AttributeData::Float(_) => AttributeData::Float(vec![0.0; n].into()),
            AttributeData::Int(_) => AttributeData::Int(vec![0; n].into()),
            AttributeData::Vector(_) => AttributeData::Vector(vec![Vec3::ZERO; n].into()),
            AttributeData::Color(_) => AttributeData::Color(vec![[1.0; 4]; n].into()),
        }
    }
    /// Copy all values of `src` (same type) to position `at`, taken in `order` when given.
    pub fn write(&mut self, at: usize, src: &AttributeData, order: Option<&[usize]>) {
        fn put<T: Copy>(d: &mut Buf<T>, at: usize, s: &Buf<T>, order: Option<&[usize]>) {
            let d = &mut d.make_mut()[at..at + s.len()];
            match order {
                None => d.copy_from_slice(s),
                Some(o) => d.iter_mut().zip(o).for_each(|(x, i)| *x = s[*i]),
            }
        }
        match (self, src) {
            (AttributeData::Float(d), AttributeData::Float(s)) => put(d, at, s, order),
            (AttributeData::Int(d), AttributeData::Int(s)) => put(d, at, s, order),
            (AttributeData::Vector(d), AttributeData::Vector(s)) => put(d, at, s, order),
            (AttributeData::Color(d), AttributeData::Color(s)) => put(d, at, s, order),
            _ => {}
        }
    }
}

/// Vertex weights in compressed rows: vertex `v` has `weights[offsets[v]..offsets[v + 1]]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Deform {
    /// `verts + 1` entries, or empty when nothing is weighted
    pub offsets: Buf<u32>,
    pub weights: Buf<VertWeight>,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable, Serialize, Deserialize)]
pub struct VertWeight {
    pub group: u32,
    pub weight: f32,
}
impl Deform {
    pub fn is_empty(&self) -> bool {
        self.weights.is_empty()
    }
    pub fn of(&self, vert: usize) -> &[VertWeight] {
        if self.offsets.is_empty() { &[] } else { &self.weights[self.offsets[vert] as usize..self.offsets[vert + 1] as usize] }
    }
    pub fn from_rows(rows: &[Vec<VertWeight>]) -> Self {
        let mut offsets = Vec::with_capacity(rows.len() + 1);
        let mut weights = Vec::new();
        offsets.push(0);
        for r in rows {
            weights.extend_from_slice(r);
            offsets.push(weights.len() as u32);
        }
        Deform { offsets: offsets.into(), weights: weights.into() }
    }
    pub fn to_rows(&self, verts: usize) -> Vec<Vec<VertWeight>> {
        (0..verts).map(|v| self.of(v).to_vec()).collect()
    }
    pub fn weight(&self, vert: usize, group: u32) -> f32 {
        self.of(vert).iter().find(|w| w.group == group).map_or(0.0, |w| w.weight)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapeKey {
    pub name: String,
    /// per vertex, absolute positions; what is applied is the difference to the basis
    pub positions: Buf<Vec3>,
}

/// Parametric shapes. Same names and defaults as Blender's "Add > Mesh" menu, plus a few that save
/// agents work. Generated by `genga_geo::primitives`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Primitive {
    Plane { #[serde(default = "d2")] size: f32 },
    Cube { #[serde(default = "d2")] size: f32 },
    Circle { #[serde(default = "n32")] vertices: u32, #[serde(default = "d1")] radius: f32, #[serde(default)] fill: bool },
    UvSphere { #[serde(default = "n32")] segments: u32, #[serde(default = "n16")] rings: u32, #[serde(default = "d1")] radius: f32 },
    IcoSphere { #[serde(default = "n2")] subdivisions: u32, #[serde(default = "d1")] radius: f32 },
    Cylinder { #[serde(default = "n32")] vertices: u32, #[serde(default = "d1")] radius: f32, #[serde(default = "d2")] depth: f32, #[serde(default = "yes")] caps: bool },
    Cone { #[serde(default = "n32")] vertices: u32, #[serde(default = "d1")] radius1: f32, #[serde(default)] radius2: f32, #[serde(default = "d2")] depth: f32 },
    Torus { #[serde(default = "n48")] major_segments: u32, #[serde(default = "n12")] minor_segments: u32, #[serde(default = "d1")] major_radius: f32, #[serde(default = "dq")] minor_radius: f32 },
    Grid { #[serde(default = "n10")] x_subdivisions: u32, #[serde(default = "n10")] y_subdivisions: u32, #[serde(default = "d2")] size: f32 },
    /// box with bevelled edges; `size` is full extent per axis
    RoundedBox { size: Vec3, radius: f32, #[serde(default = "n4")] segments: u32 },
    Capsule { #[serde(default = "n32")] segments: u32, #[serde(default = "n8")] rings: u32, #[serde(default = "dh")] radius: f32, #[serde(default = "d2")] depth: f32 },
    /// the test monkey stand-in: a stylised head made from scratch (not Blender's Suzanne)
    Monkey,
}
fn d1() -> f32 { 1.0 }
fn d2() -> f32 { 2.0 }
fn dh() -> f32 { 0.5 }
fn dq() -> f32 { 0.25 }
fn n2() -> u32 { 2 }
fn n4() -> u32 { 4 }
fn n8() -> u32 { 8 }
fn n10() -> u32 { 10 }
fn n12() -> u32 { 12 }
fn n16() -> u32 { 16 }
fn n32() -> u32 { 32 }
fn n48() -> u32 { 48 }
fn yes() -> bool { true }

impl Mesh {
    /// Build from vertices and polygons (what Blender calls `from_pydata`). Edges are derived;
    /// `loose_edges` adds edges that belong to no face.
    pub fn from_polygons<F: AsRef<[u32]>>(positions: Vec<Vec3>, faces: &[F], loose_edges: &[[u32; 2]]) -> Result<Mesh> {
        let n = positions.len() as u32;
        let mut offsets = Vec::with_capacity(faces.len() + 1);
        let mut corners = Vec::with_capacity(faces.len() * 4);
        offsets.push(0);
        for (i, f) in faces.iter().enumerate() {
            let f = f.as_ref();
            if f.len() < 3 {
                return Err(Error::invalid(format!("face {i} has {} vertices, needs at least 3", f.len())));
            }
            if let Some(bad) = f.iter().find(|v| **v >= n) {
                return Err(Error::invalid(format!("face {i} uses vertex {bad}, but there are only {n} vertices")));
            }
            corners.extend_from_slice(f);
            offsets.push(corners.len() as u32);
        }
        if let Some(bad) = loose_edges.iter().flatten().find(|v| **v >= n) {
            return Err(Error::invalid(format!("an edge uses vertex {bad}, but there are only {n} vertices")));
        }
        let mut m = Mesh {
            positions: positions.into(),
            edges: loose_edges.to_vec().into(),
            face_offsets: if faces.is_empty() { Buf::new() } else { offsets.into() },
            corner_verts: corners.into(),
            ..Default::default()
        };
        m.rebuild_edges();
        Ok(m)
    }

    pub fn vert_count(&self) -> usize {
        self.positions.len()
    }
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }
    pub fn face_count(&self) -> usize {
        self.face_offsets.len().saturating_sub(1)
    }
    pub fn corner_count(&self) -> usize {
        self.corner_verts.len()
    }
    pub fn tri_count(&self) -> usize {
        self.corner_count() - 2 * self.face_count()
    }
    pub fn face_range(&self, f: usize) -> Range<usize> {
        self.face_offsets[f] as usize..self.face_offsets[f + 1] as usize
    }
    pub fn face_verts(&self, f: usize) -> &[u32] {
        &self.corner_verts[self.face_range(f)]
    }
    pub fn faces(&self) -> impl ExactSizeIterator<Item = &[u32]> + '_ {
        (0..self.face_count()).map(|f| self.face_verts(f))
    }
    pub fn is_smooth(&self, f: usize) -> bool {
        self.face_smooth.get(f).is_some_and(|s| *s != 0)
    }
    pub fn material_of(&self, f: usize) -> u32 {
        self.face_material.get(f).copied().unwrap_or(0)
    }
    pub fn set_smooth(&mut self, smooth: bool) {
        self.face_smooth = if smooth { vec![1; self.face_count()].into() } else { Buf::new() };
    }
    /// Shade smooth, but keep edges sharper than `angle` (radians) crisp.
    pub fn set_smooth_by_angle(&mut self, angle: f32) {
        self.set_smooth(true);
        let normals = self.face_normals();
        let cos = angle.cos();
        let mut first = vec![u32::MAX; self.edge_count()];
        let mut sharp = vec![0u8; self.edge_count()];
        for f in 0..self.face_count() {
            for c in self.face_range(f) {
                let e = self.corner_edges[c] as usize;
                if first[e] == u32::MAX {
                    first[e] = f as u32;
                } else if normals[first[e] as usize].dot(normals[f]) < cos {
                    sharp[e] = 1;
                }
            }
        }
        self.edge_sharp = if sharp.contains(&1) { sharp.into() } else { Buf::new() };
    }
    pub fn bounds(&self) -> Aabb {
        Aabb::from_points(&*self.positions)
    }
    /// Same data except for the selection? Pointer comparisons only: fast, may say `false` for
    /// equal copies. Caches use it so that clicking around does not re-run modifiers.
    pub fn same_shape(&self, o: &Mesh) -> bool {
        self.positions.ptr_eq(&o.positions)
            && self.edges.ptr_eq(&o.edges)
            && self.face_offsets.ptr_eq(&o.face_offsets)
            && self.corner_verts.ptr_eq(&o.corner_verts)
            && self.face_material == o.face_material
            && self.face_smooth == o.face_smooth
            && self.edge_sharp == o.edge_sharp
            && self.edge_crease == o.edge_crease
            && self.edge_bevel_weight == o.edge_bevel_weight
            && self.corner_normals.ptr_eq(&o.corner_normals)
            && (self.active_uv, self.active_color) == (o.active_uv, o.active_color)
            && self.uv_maps.len() == o.uv_maps.len()
            && self.uv_maps.iter().zip(&o.uv_maps).all(|(a, b)| a.name == b.name && a.data.ptr_eq(&b.data))
            && self.colors.len() == o.colors.len()
            && self.colors.iter().zip(&o.colors).all(|(a, b)| a.name == b.name && a.data.ptr_eq(&b.data))
            && self.vertex_groups == o.vertex_groups
            && self.deform.weights.ptr_eq(&o.deform.weights)
            && self.shape_keys.len() == o.shape_keys.len()
            && self.shape_keys.iter().zip(&o.shape_keys).all(|(a, b)| a.name == b.name && a.positions.ptr_eq(&b.positions))
            && self.attributes == o.attributes
            && self.materials == o.materials
    }
    /// Call after changing geometry by hand: the mesh is no longer its parametric recipe.
    pub fn touch(&mut self) {
        self.primitive = None;
    }

    /// Recompute `edges`/`corner_edges` from the faces, keeping existing edges (and their
    /// attributes) and adding missing ones at the end.
    pub fn rebuild_edges(&mut self) {
        let old = self.edges.len();
        let mut map: std::collections::HashMap<u64, u32> = std::collections::HashMap::with_capacity(old + self.corner_count() / 2);
        let key = |a: u32, b: u32| ((a.min(b) as u64) << 32) | a.max(b) as u64;
        let mut edges = self.edges.to_vec();
        for (i, e) in edges.iter().enumerate() {
            map.entry(key(e[0], e[1])).or_insert(i as u32);
        }
        let mut corner_edges = vec![0u32; self.corner_count()];
        for f in 0..self.face_count() {
            let r = self.face_range(f);
            for c in r.clone() {
                let next = if c + 1 == r.end { r.start } else { c + 1 };
                let (a, b) = (self.corner_verts[c], self.corner_verts[next]);
                corner_edges[c] = *map.entry(key(a, b)).or_insert_with(|| {
                    edges.push([a, b]);
                    edges.len() as u32 - 1
                });
            }
        }
        let n = edges.len();
        fn grow<T: Clone + Default>(b: &mut Buf<T>, n: usize) {
            if !b.is_empty() && b.len() != n {
                b.make_mut().resize(n, T::default());
            }
        }
        grow(&mut self.edge_sharp, n);
        grow(&mut self.edge_seam, n);
        grow(&mut self.edge_crease, n);
        grow(&mut self.edge_bevel_weight, n);
        grow(&mut self.edge_select, n);
        self.edges = edges.into();
        self.corner_edges = corner_edges.into();
    }

    /// Area-weighted face normals (Newell), normalised. Degenerate faces give +Z.
    pub fn face_normals(&self) -> Vec<Vec3> {
        use rayon::prelude::*;
        (0..self.face_count()).into_par_iter().with_min_len(1024).map(|f| self.face_normal_raw(f).normalize_or(Vec3::Z)).collect()
    }
    /// Newell normal; its length is twice the face area.
    pub fn face_normal_raw(&self, f: usize) -> Vec3 {
        let v = self.face_verts(f);
        let p = |i: usize| self.positions[v[i] as usize];
        match v.len() {
            3 => (p(1) - p(0)).cross(p(2) - p(0)),
            4 => (p(2) - p(0)).cross(p(3) - p(1)),
            n => (0..n).map(|i| p(i).cross(p((i + 1) % n))).fold(Vec3::ZERO, |a, b| a + b),
        }
    }
    pub fn face_center(&self, f: usize) -> Vec3 {
        let v = self.face_verts(f);
        v.iter().map(|i| self.positions[*i as usize]).sum::<Vec3>() / v.len() as f32
    }

    /// Angle-weighted vertex normals over all faces.
    pub fn vert_normals(&self) -> Vec<Vec3> {
        let fnrm = self.face_normals();
        let mut n = vec![Vec3::ZERO; self.vert_count()];
        for f in 0..self.face_count() {
            let v = self.face_verts(f);
            for i in 0..v.len() {
                n[v[i] as usize] += fnrm[f] * self.corner_angle(v, i);
            }
        }
        for (i, x) in n.iter_mut().enumerate() {
            *x = x.normalize_or(self.positions[i].normalize_or(Vec3::Z));
        }
        n
    }
    pub(crate) fn corner_angle(&self, face: &[u32], i: usize) -> f32 {
        let k = face.len();
        let p = self.positions[face[i] as usize];
        let a = (self.positions[face[(i + k - 1) % k] as usize] - p).normalize_or_zero();
        let b = (self.positions[face[(i + 1) % k] as usize] - p).normalize_or_zero();
        a.dot(b).clamp(-1.0, 1.0).acos()
    }

    /// Check every invariant in the module docs. Tests of mesh code should end with this.
    pub fn validate(&self) -> Result<()> {
        let (nv, ne, nf, nc) = (self.vert_count(), self.edge_count(), self.face_count(), self.corner_count());
        let bad = |m: String| Err(Error::invalid(format!("broken mesh: {m}")));
        if self.positions.iter().any(|p| !p.is_finite()) {
            return bad("a vertex position is not finite".into());
        }
        if let Some(e) = self.edges.iter().find(|e| e[0] as usize >= nv || e[1] as usize >= nv || e[0] == e[1]) {
            return bad(format!("edge {e:?} with {nv} vertices"));
        }
        if nf > 0 && (self.face_offsets[0] != 0 || self.face_offsets[nf] as usize != nc) || nf == 0 && nc != 0 {
            return bad("face_offsets do not cover the corners".into());
        }
        if self.corner_edges.len() != nc {
            return bad(format!("{} corner_edges for {nc} corners", self.corner_edges.len()));
        }
        for f in 0..nf {
            if self.face_offsets[f + 1] < self.face_offsets[f] + 3 {
                return bad(format!("face {f} has fewer than 3 corners"));
            }
            let r = self.face_range(f);
            for c in r.clone() {
                let next = if c + 1 == r.end { r.start } else { c + 1 };
                let (a, b) = (self.corner_verts[c], self.corner_verts[next]);
                let Some(e) = self.edges.get(self.corner_edges[c] as usize) else { return bad(format!("corner {c}: edge out of range")) };
                if a as usize >= nv || !(e[0] == a && e[1] == b || e[0] == b && e[1] == a) {
                    return bad(format!("corner {c}: edge {e:?} does not join {a} and {b}"));
                }
            }
        }
        let len = |name: &str, have: usize, want: usize| if have != 0 && have != want { bad(format!("{name} has {have} entries, wants {want}")) } else { Ok(()) };
        len("face_material", self.face_material.len(), nf)?;
        len("face_smooth", self.face_smooth.len(), nf)?;
        len("edge_sharp", self.edge_sharp.len(), ne)?;
        len("edge_seam", self.edge_seam.len(), ne)?;
        len("edge_crease", self.edge_crease.len(), ne)?;
        len("edge_bevel_weight", self.edge_bevel_weight.len(), ne)?;
        len("corner_normals", self.corner_normals.len(), nc)?;
        len("vert_select", self.vert_select.len(), nv)?;
        len("edge_select", self.edge_select.len(), ne)?;
        len("face_select", self.face_select.len(), nf)?;
        for u in &self.uv_maps {
            len(&format!("uv map {}", u.name), u.data.len(), nc)?;
        }
        for c in &self.colors {
            len(&format!("colour attribute {}", c.name), c.data.len(), if c.domain == Domain::Corner { nc } else { nv })?;
        }
        len("deform.offsets", self.deform.offsets.len(), nv + 1)?;
        if let Some(w) = self.deform.weights.iter().find(|w| w.group as usize >= self.vertex_groups.len()) {
            return bad(format!("weight for vertex group {} of {}", w.group, self.vertex_groups.len()));
        }
        for k in &self.shape_keys {
            len(&format!("shape key {}", k.name), k.positions.len(), nv)?;
        }
        Ok(())
    }

    /// Triangles as corner indices, plus the face each came from. Quads split along the diagonal
    /// that does not fold; larger faces are ear-clipped.
    pub fn triangulate(&self) -> (Vec<[u32; 3]>, Vec<u32>) {
        let mut tris = Vec::with_capacity(self.tri_count());
        let mut face = Vec::with_capacity(self.tri_count());
        for f in 0..self.face_count() {
            let r = self.face_range(f);
            let s = r.start as u32;
            match r.len() {
                3 => tris.push([s, s + 1, s + 2]),
                4 => {
                    let p: [Vec3; 4] = std::array::from_fn(|i| self.positions[self.corner_verts[r.start + i] as usize]);
                    let good = |a: usize, b: usize, c: usize, d: usize| {
                        (p[b] - p[a]).cross(p[c] - p[a]).dot((p[c] - p[a]).cross(p[d] - p[a])) > 0.0
                    };
                    let d02 = good(0, 1, 2, 3);
                    let d13 = good(1, 2, 3, 0);
                    let use02 = if d02 == d13 { (p[2] - p[0]).length_squared() <= (p[3] - p[1]).length_squared() * 1.0001 } else { d02 };
                    if use02 {
                        tris.extend([[s, s + 1, s + 2], [s, s + 2, s + 3]]);
                    } else {
                        tris.extend([[s, s + 1, s + 3], [s + 1, s + 2, s + 3]]);
                    }
                }
                _ => self.ear_clip(f, &mut tris),
            }
            face.resize(tris.len(), f as u32);
        }
        (tris, face)
    }

    fn ear_clip(&self, f: usize, out: &mut Vec<[u32; 3]>) {
        let r = self.face_range(f);
        let n = self.face_normal_raw(f).normalize_or(Vec3::Z);
        let u = n.any_orthonormal_vector();
        let v = n.cross(u);
        let pts: Vec<Vec2> = r.clone().map(|c| { let p = self.positions[self.corner_verts[c] as usize]; vec2(p.dot(u), p.dot(v)) }).collect();
        let cross = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
        let mut idx: Vec<usize> = (0..pts.len()).collect();
        while idx.len() > 3 {
            let m = idx.len();
            let ear = (0..m).find(|&i| {
                let (a, b, c) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
                cross(pts[a], pts[b], pts[c]) > 0.0
                    && idx.iter().all(|&k| {
                        k == a || k == b || k == c || pts[k] == pts[a] || pts[k] == pts[b] || pts[k] == pts[c]
                            || !(cross(pts[a], pts[b], pts[k]) >= 0.0 && cross(pts[b], pts[c], pts[k]) >= 0.0 && cross(pts[c], pts[a], pts[k]) >= 0.0)
                    })
            });
            // a degenerate polygon has no proper ear: clip anything so we always finish
            let i = ear.unwrap_or(0);
            out.push([idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]].map(|k| (r.start + k) as u32));
            idx.remove(i);
        }
        out.push([idx[0], idx[1], idx[2]].map(|k| (r.start + k) as u32));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub fn cube() -> Mesh {
        let p = (0..8).map(|i| vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) * 2.0 - Vec3::ONE).collect();
        Mesh::from_polygons(p, &[[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]], &[]).unwrap()
    }
    #[test]
    fn cube_topology() {
        let m = cube();
        m.validate().unwrap();
        assert_eq!((m.vert_count(), m.edge_count(), m.face_count(), m.tri_count()), (8, 12, 6, 12));
        for f in 0..6 {
            assert!(m.face_normals()[f].dot(m.face_center(f)) > 0.9, "face {f} points inwards");
        }
    }
    #[test]
    fn concave_ngon_triangulates_to_its_area() {
        // an L shape
        let p = [[0., 0.], [3., 0.], [3., 1.], [1., 1.], [1., 3.], [0., 3.]].map(|q| vec3(q[0], q[1], 0.0)).to_vec();
        let m = Mesh::from_polygons(p, &[[0, 1, 2, 3, 4, 5]], &[]).unwrap();
        let (t, _) = m.triangulate();
        let area: f32 = t.iter().map(|t| { let q = t.map(|c| m.positions[m.corner_verts[c as usize] as usize]); (q[1] - q[0]).cross(q[2] - q[0]).z * 0.5 }).sum();
        assert_eq!(t.len(), 4);
        assert!((area - 5.0).abs() < 1e-4);
    }
    #[test]
    fn bad_input_is_refused() {
        let e = Mesh::from_polygons(vec![Vec3::ZERO; 3], &[[0, 1, 9]], &[]).unwrap_err();
        assert!(e.to_string().contains("vertex 9"));
    }
    #[test]
    fn serde_small_is_plain_large_is_packed() {
        let mut m = cube();
        let t = serde_json::to_string(&m).unwrap();
        assert!(t.contains("[-1.0,-1.0,-1.0]"), "{t}");
        assert_eq!(serde_json::from_str::<Mesh>(&t).unwrap(), m);
        m.positions = (0..1000).map(|i| Vec3::splat(i as f32)).collect();
        let t = serde_json::to_string(&m).unwrap();
        assert!(t.contains("\"z:"));
        assert_eq!(serde_json::from_str::<Mesh>(&t).unwrap(), m);
    }
}
