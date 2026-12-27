//! Mesh data for scripts: arrays in bulk, single elements, layers, weights, spatial queries, noise.

use crate::{host::*, shapes};
use bytemuck::{cast_slice, cast_slice_mut};
use genga_core::{
    glam::{IVec3, Vec2Swizzles, ivec3},
    *,
};
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

/// A mesh array as scripts see it.
enum Data {
    F(Vec<f32>),
    I(Vec<i64>),
}
impl Data {
    fn val(self) -> Val {
        match self {
            Data::F(v) => Val::F(v),
            Data::I(v) => Val::I(v),
        }
    }
}
fn bad_layer(kind: &str, name: &str, have: Vec<&str>) -> Error {
    Error::not_found(kind, name, have)
}
fn uv<'a>(m: &'a Mesh, n: &str) -> Result<&'a UvMap> {
    m.uv_maps.iter().find(|u| u.name == n).ok_or_else(|| bad_layer("UV map", n, m.uv_maps.iter().map(|u| &*u.name).collect()))
}
fn color<'a>(m: &'a Mesh, n: &str) -> Result<&'a ColorAttribute> {
    m.colors.iter().find(|u| u.name == n).ok_or_else(|| bad_layer("colour attribute", n, m.colors.iter().map(|u| &*u.name).collect()))
}
fn attr<'a>(m: &'a Mesh, n: &str) -> Result<&'a Attribute> {
    m.attributes.iter().find(|u| u.name == n).ok_or_else(|| bad_layer("attribute", n, m.attributes.iter().map(|u| &*u.name).collect()))
}
fn key<'a>(m: &'a Mesh, n: &str) -> Result<&'a ShapeKey> {
    m.shape_keys.iter().find(|u| u.name == n).ok_or_else(|| bad_layer("shape key", n, m.shape_keys.iter().map(|u| &*u.name).collect()))
}
const NAMES: &[&str] = &[
    "position", "vert_select", "vert_normal", "edge_verts", "edge_sharp", "edge_seam", "edge_crease", "edge_bevel", "edge_select", "face_start", "face_total", "face_material",
    "face_smooth", "face_select", "face_normal", "face_center", "face_area", "corner_vert", "corner_edge", "corner_normal", "uv:NAME", "color:NAME", "attr:NAME", "key:NAME",
];

/// Whole array, or the numbers of one element.
fn read(m: &Mesh, what: &str, at: Option<usize>) -> Result<Data> {
    let n = |d: Domain| match d {
        Domain::Point => m.vert_count(),
        Domain::Edge => m.edge_count(),
        Domain::Face => m.face_count(),
        Domain::Corner => m.corner_count(),
    };
    let check = |len: usize| match at {
        Some(i) if i >= len => Err(Error::invalid(format!("index {i} out of range, there are {len}"))),
        _ => Ok(()),
    };
    // optional arrays are empty when every element has the default
    fn ints<T: Copy + Into<i64>>(b: &[T], len: usize, at: Option<usize>) -> Data {
        let get = |i: usize| b.get(i).map_or(0, |v| (*v).into());
        Data::I(match at {
            Some(i) => vec![get(i)],
            None => (0..len).map(get).collect(),
        })
    }
    fn nums(b: &[f32], width: usize, len: usize, at: Option<usize>, fill: f32) -> Data {
        Data::F(match at {
            Some(i) => (i * width..(i + 1) * width).map(|k| b.get(k).copied().unwrap_or(fill)).collect(),
            None if b.is_empty() => vec![fill; len * width],
            None => b.to_vec(),
        })
    }
    if let Some((group, name)) = what.split_once(':') {
        return Ok(match group {
            "uv" => {
                check(n(Domain::Corner))?;
                nums(cast_slice(&uv(m, name)?.data), 2, n(Domain::Corner), at, 0.0)
            }
            "color" => {
                let c = color(m, name)?;
                check(n(c.domain))?;
                nums(cast_slice(&c.data), 4, n(c.domain), at, 1.0)
            }
            "key" => {
                check(m.vert_count())?;
                nums(cast_slice(&key(m, name)?.positions), 3, m.vert_count(), at, 0.0)
            }
            _ => {
                let a = attr(m, name)?;
                let len = n(a.domain);
                check(len)?;
                match &a.data {
                    AttributeData::Float(b) => nums(b, 1, len, at, 0.0),
                    AttributeData::Int(b) => ints(b, len, at),
                    AttributeData::Vector(b) => nums(cast_slice(b), 3, len, at, 0.0),
                    AttributeData::Color(b) => nums(cast_slice(b), 4, len, at, 1.0),
                }
            }
        });
    }
    let (v, e, f, c) = (m.vert_count(), m.edge_count(), m.face_count(), m.corner_count());
    let len = match what.split('_').next() {
        Some("position" | "vert") => v,
        Some("edge") => e,
        Some("face") => f,
        _ => c,
    };
    check(len)?;
    Ok(match what {
        "position" => nums(cast_slice(&m.positions), 3, v, at, 0.0),
        "vert_select" => ints(&m.vert_select, v, at),
        "edge_verts" => match at {
            Some(i) => Data::I(m.edges[i].iter().map(|x| *x as i64).collect()),
            None => Data::I(m.edges.iter().flatten().map(|x| *x as i64).collect()),
        },
        "edge_sharp" => ints(&m.edge_sharp, e, at),
        "edge_seam" => ints(&m.edge_seam, e, at),
        "edge_select" => ints(&m.edge_select, e, at),
        "edge_crease" => nums(&m.edge_crease, 1, e, at, 0.0),
        "edge_bevel" => nums(&m.edge_bevel_weight, 1, e, at, 0.0),
        "face_start" => ints(&m.face_offsets[..f], f, at),
        "face_total" => {
            let t = |i: usize| m.face_range(i).len() as i64;
            Data::I(at.map_or_else(|| (0..f).map(t).collect(), |i| vec![t(i)]))
        }
        "face_verts" => match at {
            Some(i) => Data::I(m.face_verts(i).iter().map(|x| *x as i64).collect()),
            None => ints(&m.corner_verts, c, None),
        },
        "face_material" => ints(&m.face_material, f, at),
        "face_smooth" => ints(&m.face_smooth, f, at),
        "face_select" => ints(&m.face_select, f, at),
        "corner_vert" => ints(&m.corner_verts, c, at),
        "corner_edge" => ints(&m.corner_edges, c, at),
        "face_normal" => match at {
            Some(i) => Data::F(m.face_normal_raw(i).normalize_or(Vec3::Z).to_array().to_vec()),
            None => Data::F(cast_slice(&m.face_normals()).to_vec()),
        },
        // Blender's `polygon.center` is the mean of the corners
        "face_center" => {
            let mean = |i: usize| m.face_verts(i).iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / m.face_range(i).len().max(1) as f32;
            Data::F(at.map_or_else(|| (0..f).flat_map(|i| mean(i).to_array()).collect(), |i| mean(i).to_array().to_vec()))
        }
        "face_area" => {
            let area = |i: usize| m.face_normal_raw(i).length() * 0.5;
            Data::F(at.map_or_else(|| (0..f).into_par_iter().map(area).collect(), |i| vec![area(i)]))
        }
        "vert_normal" => Data::F(cast_slice(&m.vert_normals()).to_vec()),
        "corner_normal" => {
            let faces = m.face_normals();
            let verts = m.vert_normals();
            let mut out = vec![Vec3::Z; c];
            for i in 0..f {
                for k in m.face_range(i) {
                    out[k] = if !m.corner_normals.is_empty() { m.corner_normals[k] } else if m.is_smooth(i) { verts[m.corner_verts[k] as usize] } else { faces[i] };
                }
            }
            Data::F(cast_slice(&out).to_vec())
        }
        o => return Err(Error::not_found("mesh data", o, NAMES.iter().copied())),
    })
}

/// Write a whole array, or one element of it.
fn write(m: &mut Mesh, what: &str, at: Option<usize>, v: &Val) -> Result<()> {
    let floats = || Args(std::slice::from_ref(v)).nums(0);
    let ints = || -> Result<Vec<i64>> {
        Ok(match v {
            Val::I(v) => v.clone(),
            _ => floats()?.iter().map(|f| *f as i64).collect(),
        })
    };
    fn put<T: Clone>(dst: &mut [T], src: Vec<T>, width: usize, at: Option<usize>) -> Result<()> {
        let have = dst.len() / width.max(1);
        let dst = match at {
            Some(i) => dst.get_mut(i * width..(i + 1) * width).ok_or_else(|| Error::invalid(format!("index {i} out of range, there are {have}")))?,
            None => dst,
        };
        if dst.len() != src.len() {
            return Err(Error::invalid(format!("this needs {} numbers, got {}", dst.len(), src.len())));
        }
        dst.clone_from_slice(&src);
        Ok(())
    }
    /// Give an optional array its full length first.
    fn full<T: Clone>(b: &mut Buf<T>, n: usize, d: T) -> &mut Vec<T> {
        let v = b.make_mut();
        if v.len() != n {
            v.clear();
            v.resize(n, d);
        }
        v
    }
    let (nv, ne, nf, nc) = (m.vert_count(), m.edge_count(), m.face_count(), m.corner_count());
    let count = |d: Domain| match d {
        Domain::Point => nv,
        Domain::Edge => ne,
        Domain::Face => nf,
        Domain::Corner => nc,
    };
    let flags = |b: &mut Buf<u8>, n: usize| put(full(b, n, 0), ints()?.iter().map(|x| (*x != 0) as u8).collect(), 1, at);
    if let Some((group, name)) = what.split_once(':') {
        match group {
            "uv" => {
                uv(m, name)?;
                let l = m.uv_maps.iter_mut().find(|u| u.name == name).unwrap();
                put(cast_slice_mut(full(&mut l.data, nc, Vec2::ZERO)), floats()?, 2, at)?;
            }
            "color" => {
                color(m, name)?;
                let l = m.colors.iter_mut().find(|u| u.name == name).unwrap();
                put(cast_slice_mut(full(&mut l.data, count(l.domain), [1.0; 4])), floats()?, 4, at)?;
            }
            "key" => {
                key(m, name)?;
                let first = m.shape_keys[0].name == name;
                let l = m.shape_keys.iter_mut().find(|u| u.name == name).unwrap();
                put(cast_slice_mut(full(&mut l.positions, nv, Vec3::ZERO)), floats()?, 3, at)?;
                if first {
                    m.positions = m.shape_keys[0].positions.clone();
                }
            }
            _ => {
                attr(m, name)?;
                let l = m.attributes.iter_mut().find(|u| u.name == name).unwrap();
                let n = count(l.domain);
                match &mut l.data {
                    AttributeData::Float(b) => put(full(b, n, 0.0), floats()?, 1, at)?,
                    AttributeData::Int(b) => put(full(b, n, 0), ints()?.iter().map(|x| *x as i32).collect(), 1, at)?,
                    AttributeData::Vector(b) => put(cast_slice_mut(full(b, n, Vec3::ZERO)), floats()?, 3, at)?,
                    AttributeData::Color(b) => put(cast_slice_mut(full(b, n, [1.0; 4])), floats()?, 4, at)?,
                }
            }
        }
        return Ok(());
    }
    match what {
        "position" => {
            put(cast_slice_mut(m.positions.make_mut()), floats()?, 3, at)?;
            // a base mesh with shape keys: the basis is the mesh
            if !m.shape_keys.is_empty() {
                m.shape_keys[0].positions = m.positions.clone();
            }
            m.touch();
        }
        "vert_select" => flags(&mut m.vert_select, nv)?,
        "edge_select" => flags(&mut m.edge_select, ne)?,
        "face_select" => flags(&mut m.face_select, nf)?,
        "face_smooth" => flags(&mut m.face_smooth, nf)?,
        "edge_sharp" => flags(&mut m.edge_sharp, ne)?,
        "edge_seam" => flags(&mut m.edge_seam, ne)?,
        "edge_crease" => put(full(&mut m.edge_crease, ne, 0.0), floats()?, 1, at)?,
        "edge_bevel" => put(full(&mut m.edge_bevel_weight, ne, 0.0), floats()?, 1, at)?,
        "face_material" => put(full(&mut m.face_material, nf, 0), ints()?.iter().map(|x| (*x).max(0) as u32).collect(), 1, at)?,
        "corner_normal" => put(cast_slice_mut(full(&mut m.corner_normals, nc, Vec3::Z)), floats()?, 3, at)?,
        "edge_verts" => {
            let v: Vec<u32> = ints()?.iter().map(|x| *x as u32).collect();
            if let Some(b) = v.iter().find(|x| **x as usize >= nv) {
                return Err(Error::invalid(format!("an edge uses vertex {b}, but there are only {nv} vertices")));
            }
            put(cast_slice_mut(m.edges.make_mut()), v, 2, at)?;
        }
        "face_start" | "face_total" | "corner_vert" | "corner_edge" => return Err(Error::invalid("build faces with `mesh.from_pydata(vertices, edges, faces)`")),
        o => return Err(Error::invalid(format!("`{o}` is computed and cannot be set"))),
    }
    // recipes only describe untouched shapes; selection is not part of the shape
    if !matches!(what, "vert_select" | "edge_select" | "face_select") {
        m.touch();
    }
    Ok(())
}

impl Host {
    /// A mesh of the document, or a temporary one of the script (names starting with a NUL).
    pub fn mesh(&mut self, name: &str) -> Result<&Arc<Mesh>> {
        if name.starts_with('\0') {
            return self.temp.get(name).ok_or_else(|| Error::other("this temporary mesh was freed (to_mesh_clear)"));
        }
        self.doc()?.mesh(name)
    }
    pub fn mesh_mut(&mut self, name: &str) -> Result<&mut Mesh> {
        self.touch(Kind::Mesh, name);
        if name.starts_with('\0') {
            return self.temp.get_mut(name).map(Arc::make_mut).ok_or_else(|| Error::other("this temporary mesh was freed (to_mesh_clear)"));
        }
        self.doc()?.mesh_mut(name)
    }
    pub(crate) fn flush_weights(&mut self) -> Result<()> {
        if let Some((name, rows)) = self.weights.take() {
            let m = self.mesh_mut(&name)?;
            m.deform = if rows.iter().all(|r| r.is_empty()) { Default::default() } else { Deform::from_rows(&rows) };
        }
        Ok(())
    }
    /// Weights of a mesh as one list per vertex, kept while a script edits them.
    fn rows(&mut self, name: &str) -> Result<&mut Vec<Vec<VertWeight>>> {
        if self.weights.as_ref().is_none_or(|w| w.0 != name) {
            self.flush_weights()?;
            let m = self.mesh(name)?;
            let rows = m.deform.to_rows(m.vert_count());
            self.weights = Some((name.into(), rows));
        }
        Ok(&mut self.weights.as_mut().unwrap().1)
    }
}

/// A spatial index with the mesh it was made from.
#[derive(Clone)]
pub struct Tree {
    bvh: Arc<MeshBvh>,
    mesh: Arc<Mesh>,
}
impl Tree {
    fn new(mesh: Arc<Mesh>) -> Tree {
        Tree { bvh: Arc::new(MeshBvh::new(&mesh)), mesh }
    }
}
/// Do two triangles cut each other?
fn cross(a: &[Vec3; 3], b: &[Vec3; 3]) -> bool {
    let cuts = |a: &[Vec3; 3], b: &[Vec3; 3]| {
        let n = (b[1] - b[0]).cross(b[2] - b[0]);
        (0..3).any(|i| {
            let (p, q) = (a[i], a[(i + 1) % 3]);
            let (dp, dq) = ((p - b[0]).dot(n), (q - b[0]).dot(n));
            if dp * dq > 0.0 || dp == dq {
                return false;
            }
            let x = p + (q - p) * (dp / (dp - dq));
            (0..3).all(|k| (b[(k + 1) % 3] - b[k]).cross(x - b[k]).dot(n) >= -1e-7 * n.length_squared())
        })
    };
    cuts(a, b) || cuts(b, a)
}

/// Unique layer name across what shares names in Blender.
fn free_name(m: &Mesh, base: &str) -> String {
    unique_name(base, |n| m.uv_maps.iter().any(|u| u.name == n) || m.colors.iter().any(|u| u.name == n) || m.attributes.iter().any(|u| u.name == n))
}

/// Remove, rename or reorder a layer by kind.
fn layer_names(m: &Mesh, kind: &str) -> Vec<String> {
    match kind {
        "uv" => m.uv_maps.iter().map(|x| x.name.clone()).collect(),
        "color" => m.colors.iter().map(|x| x.name.clone()).collect(),
        "key" => m.shape_keys.iter().map(|x| x.name.clone()).collect(),
        "group" => m.vertex_groups.clone(),
        _ => m.attributes.iter().map(|x| x.name.clone()).collect(),
    }
}

/// Build a mesh from Blender's `from_pydata` input: flat positions, edge pairs, face corners and sizes.
pub fn from_pydata(positions: Vec<Vec3>, edges: Vec<[u32; 2]>, corners: Vec<u32>, sizes: &[u32]) -> Result<Mesh> {
    let n = positions.len();
    if let Some((i, e)) = edges.iter().enumerate().find(|(_, e)| e.iter().any(|v| *v as usize >= n)) {
        return Err(Error::invalid(format!("edge {i} {e:?} uses a vertex that does not exist, there are {n} vertices (indices start at 0)")));
    }
    let mut offsets = Vec::with_capacity(sizes.len() + 1);
    let mut at = 0;
    offsets.push(0u32);
    for (i, s) in sizes.iter().enumerate() {
        if *s < 3 {
            return Err(Error::invalid(format!("face {i} has {s} vertices, a face needs at least 3 (pass two-vertex items as edges)")));
        }
        let f = &corners[at..at + *s as usize];
        if let Some(b) = f.iter().find(|v| **v as usize >= n) {
            return Err(Error::invalid(format!("face {i} uses vertex {b}, but there are only {n} vertices (indices start at 0)")));
        }
        at += *s as usize;
        offsets.push(at as u32);
    }
    let mut m = Mesh { positions: positions.into(), edges: edges.into(), face_offsets: if sizes.is_empty() { Buf::new() } else { offsets.into() }, corner_verts: corners.into(), ..Default::default() };
    if !m.face_offsets.is_empty() {
        m.rebuild_edges();
    }
    Ok(m)
}

/// New geometry is selected, like in Blender.
fn select_all(m: &mut Mesh) {
    m.vert_select = vec![1; m.vert_count()].into();
    m.edge_select = vec![1; m.edge_count()].into();
    m.face_select = vec![1; m.face_count()].into();
}

pub fn functions(t: &mut HashMap<&'static str, Func>) {
    // vertices, edges, faces, corners
    t.insert("mesh_counts", |h, a| {
        let m = h.mesh(a.str(0)?)?;
        Ok(Val::I(vec![m.vert_count() as i64, m.edge_count() as i64, m.face_count() as i64, m.corner_count() as i64]))
    });
    t.insert("mesh_read", |h, a| Ok(read(h.mesh(a.str(0)?)?, a.str(1)?, None)?.val()));
    t.insert("mesh_at", |h, a| {
        let (name, what, i) = (a.str(0)?, a.str(1)?, a.index(2)?);
        if matches!(what, "vert_normal" | "corner_normal") {
            let k = (name.to_string(), what.to_string());
            if !h.derived.contains_key(&k) {
                let Data::F(v) = read(h.mesh(name)?, what, None)? else { unreachable!() };
                h.derived.insert(k.clone(), Arc::new(v));
            }
            let v = &h.derived[&k];
            return v.get(i * 3..i * 3 + 3).map(|v| Val::F(v.to_vec())).ok_or_else(|| Error::invalid(format!("index {i} out of range")));
        }
        Ok(read(h.mesh(name)?, what, Some(i))?.val())
    });
    t.insert("mesh_write", |h, a| {
        let v = a.0.get(2).ok_or_else(|| Error::invalid("nothing to write"))?;
        write(h.mesh_mut(a.str(0)?)?, a.str(1)?, None, v)?;
        Ok(().into())
    });
    t.insert("mesh_put", |h, a| {
        let v = a.0.get(3).ok_or_else(|| Error::invalid("nothing to write"))?;
        write(h.mesh_mut(a.str(0)?)?, a.str(1)?, Some(a.index(2)?), v)?;
        Ok(().into())
    });
    // name, positions, edge vertices, face corners, face sizes
    t.insert("mesh_pydata", |h, a| {
        let p = a.nums(1)?;
        let pos: Vec<Vec3> = p.chunks_exact(3).map(Vec3::from_slice).collect();
        let edges = a.indices(2)?.chunks_exact(2).map(|e| [e[0], e[1]]).collect();
        let new = from_pydata(pos, edges, a.indices(3)?, &a.indices(4)?)?;
        let m = h.mesh_mut(a.str(0)?)?;
        *m = Mesh { materials: std::mem::take(&mut m.materials), vertex_groups: std::mem::take(&mut m.vertex_groups), ..new };
        select_all(m);
        Ok(().into())
    });
    // positions, faces, their sizes -> normals of the faces, then of the vertices
    t.insert("mesh_normals", |_, a| {
        let co: Vec<Vec3> = a.nums(0)?.chunks_exact(3).map(Vec3::from_slice).collect();
        let (corners, sizes) = (a.indices(1)?, a.indices(2)?);
        if corners.iter().any(|c| *c as usize >= co.len()) {
            return Err(Error::invalid("a face uses a vertex that does not exist"));
        }
        let mut verts = vec![Vec3::ZERO; co.len()];
        let mut out = Vec::with_capacity((sizes.len() + co.len()) * 3);
        let mut rest = &corners[..];
        for n in sizes {
            let f;
            (f, rest) = rest.split_at((n as usize).min(rest.len()));
            let p = |i: usize| co[f[i % f.len()] as usize];
            let normal = match f.len() {
                0 => Vec3::ZERO,
                4 => (p(2) - p(0)).cross(p(3) - p(1)),
                n => (1..n - 1).map(|i| (p(i) - p(0)).cross(p(i + 1) - p(0))).sum(),
            }
            .normalize_or_zero();
            for (i, v) in f.iter().enumerate() {
                // weighted by the angle of the corner, like in Blender
                let (a, b) = (p(i + f.len() - 1) - p(i), p(i + 1) - p(i));
                verts[*v as usize] += normal * a.normalize_or_zero().dot(b.normalize_or_zero()).clamp(-1.0, 1.0).acos();
            }
            out.extend(normal.to_array());
        }
        for (n, p) in verts.iter().zip(&co) {
            out.extend(n.try_normalize().or(p.try_normalize()).unwrap_or(Vec3::Z).to_array());
        }
        Ok(Val::F(out))
    });
    // a standard shape: name of the mesh to fill, shape, parameters
    t.insert("mesh_shape", |h, a| {
        let new = shapes::build(a.str(1)?, a.val(2))?;
        let m = h.mesh_mut(a.str(0)?)?;
        *m = new;
        select_all(m);
        Ok(().into())
    });
    t.insert("mesh_clear", |h, a| {
        let m = h.mesh_mut(a.str(0)?)?;
        *m = Mesh { materials: std::mem::take(&mut m.materials), vertex_groups: std::mem::take(&mut m.vertex_groups), ..Default::default() };
        Ok(().into())
    });
    // copy all of one mesh into another
    t.insert("mesh_assign", |h, a| {
        let m = (**h.mesh(a.str(1)?)?).clone();
        *h.mesh_mut(a.str(0)?)? = m;
        Ok(().into())
    });
    t.insert("mesh_check", |h, a| Ok(h.mesh(a.str(0)?)?.validate().err().map(|e| e.to_string()).into()));
    t.insert("mesh_transform", |h, a| {
        let mat = a.mat4(1)?;
        let m = h.mesh_mut(a.str(0)?)?;
        m.positions.make_mut().iter_mut().for_each(|p| *p = mat.transform_point3(*p));
        if a.yes(2) || !m.shape_keys.is_empty() {
            for k in &mut m.shape_keys {
                k.positions.make_mut().iter_mut().for_each(|p| *p = mat.transform_point3(*p));
            }
        }
        m.touch();
        Ok(().into())
    });
    t.insert("mesh_flip", |h, a| {
        let m = h.mesh_mut(a.str(0)?)?;
        let n = m.face_count();
        let ranges: Vec<_> = if a.some(1) {
            a.nums(1)?.iter().map(|f| *f as usize).filter(|f| *f < n).map(|f| m.face_range(f)).collect()
        } else {
            (0..n).map(|f| m.face_range(f)).collect()
        };
        fn rev<T: Clone>(b: &mut Buf<T>, r: &[std::ops::Range<usize>]) {
            if !b.is_empty() {
                let v = b.make_mut();
                // the first corner stays first
                r.iter().for_each(|r| v[r.start + 1..r.end].reverse());
            }
        }
        rev(&mut m.corner_verts, &ranges);
        m.uv_maps.iter_mut().for_each(|u| rev(&mut u.data, &ranges));
        m.colors.iter_mut().filter(|c| c.domain == Domain::Corner).for_each(|u| rev(&mut u.data, &ranges));
        m.corner_normals = Buf::new();
        m.rebuild_edges();
        m.touch();
        Ok(().into())
    });
    // bevel a mesh in place: "EDGES" or "VERTICES", which ones, width, segments, profile, clamp, harden;
    // returns the new faces, or nothing when it did not change
    t.insert("mesh_bevel", |h, a| {
        let name = a.str(0)?;
        let o = genga_geo::bevel::BevelOptions { width: a.f32(3)?, segments: a.index(4)?.max(1) as u32, profile: a.f32(5)?, clamp: a.yes(6), harden_normals: a.yes(7) };
        let which: Vec<u32> = a.nums(2)?.iter().map(|i| *i as u32).collect();
        let m = h.mesh(name)?.clone();
        let (new, faces) = if a.str(1)? == "VERTICES" { genga_geo::bevel::bevel_verts(&m, &which, &o)? } else { genga_geo::bevel::bevel_edges(&m, &which, &[], &o)? };
        if faces.is_empty() {
            return Ok(().into());
        }
        *h.mesh_mut(name)? = new;
        Ok(json!(faces).into())
    });
    t.insert("mesh_smooth", |h, a| {
        let m = h.mesh_mut(a.str(0)?)?;
        if a.some(2) { m.set_smooth_by_angle(a.f32(2)?) } else { m.set_smooth(a.yes(1)) }
        Ok(().into())
    });
    // triangles as corner indices, and the face of each
    t.insert("mesh_tris", |h, a| {
        let m = h.mesh(a.str(0)?)?;
        let (tris, faces) = m.triangulate();
        Ok(json!([tris.iter().flatten().collect::<Vec<_>>(), faces]).into())
    });
    // the object's mesh after modifiers (or without: second argument false), as a temporary mesh
    t.insert("mesh_eval", |h, a| {
        let name = a.str(0)?;
        let plain = match h.doc()?.mesh_of(name) {
            Ok(m) => Some(m.clone()),
            Err(_) => None,
        };
        let m = if a.yes(1) || plain.is_none() {
            h.session()?.eval().objects.get(name).and_then(|o| o.mesh.clone()).or(plain)
        } else {
            plain
        };
        let m = m.ok_or_else(|| Error::invalid(format!("\"{name}\" has no geometry, so there is no mesh to make")))?;
        let id = unique_name("\0eval", |n| h.temp.contains_key(n));
        h.temp.insert(id.clone(), m);
        Ok(id.into())
    });
    t.insert("mesh_new_temp", |h, _| {
        let id = unique_name("\0new", |n| h.temp.contains_key(n));
        h.temp.insert(id.clone(), Arc::new(Mesh::default()));
        Ok(id.into())
    });
    t.insert("mesh_free", |h, a| {
        h.touch(Kind::Mesh, a.str(0)?);
        Ok(h.temp.shift_remove(a.str(0)?).is_some().into())
    });
    // put a temporary mesh into the document
    t.insert("mesh_keep", |h, a| {
        let m = h.mesh(a.str(0)?)?.clone();
        Ok(h.doc()?.add_mesh(a.str(1)?, m).into())
    });

    // ------------------------------------------------------------ layers
    t.insert("layers", |h, a| Ok(layer_names(h.mesh(a.str(0)?)?, a.str(1)?).into()));
    t.insert("layer_info", |h, a| {
        let m = h.mesh(a.str(0)?)?;
        let name = a.str(2)?;
        Ok(match a.str(1)? {
            "color" => json!([color(m, name)?.domain, "COLOR"]),
            "attr" => {
                let x = attr(m, name)?;
                json!([x.domain, match x.data { AttributeData::Float(_) => "FLOAT", AttributeData::Int(_) => "INT", AttributeData::Vector(_) => "VECTOR", AttributeData::Color(_) => "COLOR" }])
            }
            _ => json!(["CORNER", "VECTOR2"]),
        }.into())
    });
    // mesh, kind, name, and for colours and attributes: domain, type
    t.insert("layer_new", |h, a| {
        let (kind, name) = (a.str(1)?, a.str(2)?);
        let domain: Domain = if a.some(3) { serde_json::from_value(a.val(3).clone()).map_err(|_| Error::not_found("domain", a.text(3).unwrap_or(""), ["POINT", "EDGE", "FACE", "CORNER"]))? } else { Domain::Point };
        let m = h.mesh_mut(a.str(0)?)?;
        let n = match domain {
            Domain::Point => m.vert_count(),
            Domain::Edge => m.edge_count(),
            Domain::Face => m.face_count(),
            Domain::Corner => m.corner_count(),
        };
        let name = match kind {
            "group" => unique_name(name, |n| m.vertex_groups.iter().any(|g| g == n)),
            "key" => unique_name(name, |n| m.shape_keys.iter().any(|g| g.name == n)),
            _ => free_name(m, name),
        };
        match kind {
            "uv" => {
                // like Blender: a copy of the active map, else every face fills the square
                let data = match m.uv_maps.get(m.active_uv) {
                    Some(u) => u.data.clone(),
                    None => {
                        let mut d = vec![Vec2::ZERO; m.corner_count()];
                        for f in 0..m.face_count() {
                            let r = m.face_range(f);
                            let k = r.len();
                            for (i, c) in r.enumerate() {
                                d[c] = match k {
                                    3 | 4 => [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)][i],
                                    _ => Vec2::from_angle(std::f32::consts::TAU * i as f32 / k as f32).yx() * 0.5 + 0.5,
                                };
                            }
                        }
                        d.into()
                    }
                };
                m.uv_maps.push(UvMap { name: name.clone(), data });
                m.touch();
            }
            "color" => m.colors.push(ColorAttribute { name: name.clone(), domain, data: vec![[1.0; 4]; n].into() }),
            "group" => m.vertex_groups.push(name.clone()),
            "key" => m.shape_keys.push(ShapeKey { name: name.clone(), positions: m.positions.clone() }),
            _ => {
                let data = match a.text(4).unwrap_or("FLOAT") {
                    "FLOAT" => AttributeData::Float(vec![0.0; n].into()),
                    "INT" | "BOOLEAN" | "INT8" => AttributeData::Int(vec![0; n].into()),
                    "FLOAT_VECTOR" | "VECTOR" => AttributeData::Vector(vec![Vec3::ZERO; n].into()),
                    "FLOAT_COLOR" | "BYTE_COLOR" | "COLOR" => AttributeData::Color(vec![[1.0; 4]; n].into()),
                    o => return Err(Error::not_found("attribute type", o, ["FLOAT", "INT", "BOOLEAN", "FLOAT_VECTOR", "FLOAT_COLOR"])),
                };
                m.attributes.push(Attribute { name: name.clone(), domain, data });
            }
        }
        m.touch();
        Ok(name.into())
    });
    t.insert("layer_remove", |h, a| {
        let (mesh, kind, name) = (a.str(0)?, a.str(1)?, a.str(2)?);
        let m = h.mesh_mut(mesh)?;
        let i = layer_names(m, kind).iter().position(|n| n == name).ok_or_else(|| Error::not_found("layer", name, layer_names(m, kind).iter().map(|s| &**s)))?;
        match kind {
            "uv" => {
                m.uv_maps.remove(i);
                m.active_uv = m.active_uv.min(m.uv_maps.len().saturating_sub(1));
            }
            "color" => {
                m.colors.remove(i);
                m.active_color = m.active_color.min(m.colors.len().saturating_sub(1));
            }
            "key" => drop(m.shape_keys.remove(i)),
            "group" => {
                m.vertex_groups.remove(i);
                let g = i as u32;
                let mut rows = m.deform.to_rows(m.vert_count());
                for r in &mut rows {
                    r.retain(|w| w.group != g);
                    r.iter_mut().filter(|w| w.group > g).for_each(|w| w.group -= 1);
                }
                m.deform = if rows.iter().all(|r| r.is_empty()) { Default::default() } else { Deform::from_rows(&rows) };
            }
            _ => drop(m.attributes.remove(i)),
        }
        m.touch();
        Ok(().into())
    });
    t.insert("layer_rename", |h, a| {
        let (kind, old, new) = (a.str(1)?, a.str(2)?, a.str(3)?);
        let m = h.mesh_mut(a.str(0)?)?;
        let all = layer_names(m, kind);
        let i = all.iter().position(|n| n == old).ok_or_else(|| Error::not_found("layer", old, all.iter().map(|s| &**s)))?;
        let new = unique_name(new, |n| n != old && all.iter().any(|x| x == n));
        match kind {
            "uv" => m.uv_maps[i].name = new.clone(),
            "color" => m.colors[i].name = new.clone(),
            "key" => m.shape_keys[i].name = new.clone(),
            "group" => m.vertex_groups[i] = new.clone(),
            _ => m.attributes[i].name = new.clone(),
        }
        m.touch();
        Ok(new.into())
    });

    // ------------------------------------------------------------ weights
    t.insert("weight_add", |h, a| {
        let (g, w) = (a.index(1)? as u32, a.f32(3)?.clamp(0.0, 1.0));
        let mode = a.text(4).unwrap_or("REPLACE");
        let verts = a.indices(2)?;
        let rows = h.rows(a.str(0)?)?;
        let n = rows.len();
        for v in verts {
            let r = rows.get_mut(v as usize).ok_or_else(|| Error::invalid(format!("there is no vertex {v}, the mesh has {n}")))?;
            match (r.iter_mut().find(|x| x.group == g), mode) {
                (Some(x), "ADD") => x.weight = (x.weight + w).min(1.0),
                (Some(x), "SUBTRACT") => x.weight = (x.weight - w).max(0.0),
                (Some(x), _) => x.weight = w,
                (None, "SUBTRACT") => {}
                (None, _) => r.push(VertWeight { group: g, weight: w }),
            }
        }
        Ok(().into())
    });
    t.insert("weight_remove", |h, a| {
        let g = a.index(1)? as u32;
        let verts = a.indices(2)?;
        let rows = h.rows(a.str(0)?)?;
        for v in verts {
            if let Some(r) = rows.get_mut(v as usize) {
                r.retain(|w| w.group != g);
            }
        }
        Ok(().into())
    });
    t.insert("weights_of", |h, a| {
        let (name, v) = (a.str(0)?, a.index(1)?);
        let row = match &h.weights {
            Some((n, rows)) if n == name => rows.get(v).cloned().unwrap_or_default(),
            _ => {
                let m = h.mesh(name)?;
                if v < m.vert_count() { m.deform.of(v).to_vec() } else { vec![] }
            }
        };
        Ok(json!(row.iter().map(|w| (w.group, w.weight)).collect::<Vec<_>>()).into())
    });
    // every vertex of a group with its weight
    t.insert("weights_in", |h, a| {
        h.flush_weights()?;
        let g = a.index(1)? as u32;
        let m = h.mesh(a.str(0)?)?;
        Ok(json!((0..m.vert_count()).filter_map(|v| m.deform.of(v).iter().find(|w| w.group == g).map(|w| (v, w.weight))).collect::<Vec<_>>()).into())
    });
    // all weights: one [[group, weight]...] per vertex
    t.insert("weights_all", |h, a| {
        h.flush_weights()?;
        let m = h.mesh(a.str(0)?)?;
        Ok(if m.deform.is_empty() { ().into() } else { json!((0..m.vert_count()).map(|v| m.deform.of(v).iter().map(|w| (w.group, w.weight)).collect::<Vec<_>>()).collect::<Vec<_>>()).into() })
    });
    t.insert("weights_put", |h, a| {
        let rows: Vec<Vec<(u32, f32)>> = serde_json::from_value(a.val(1).clone())?;
        h.flush_weights()?;
        let m = h.mesh_mut(a.str(0)?)?;
        if rows.len() != m.vert_count() {
            return Err(Error::invalid("one list of weights per vertex is needed"));
        }
        m.deform = Deform::from_rows(&rows.iter().map(|r| r.iter().map(|(group, weight)| VertWeight { group: *group, weight: *weight }).collect()).collect::<Vec<_>>());
        Ok(().into())
    });

    // ------------------------------------------------------------ spatial index
    t.insert("bvh_new", |h, a| {
        let pos: Vec<Vec3> = a.nums(0)?.chunks_exact(3).map(Vec3::from_slice).collect();
        let m = from_pydata(pos, vec![], a.indices(1)?, &a.indices(2)?)?;
        h.bvhs.push(Some(Tree::new(Arc::new(m))));
        Ok((h.bvhs.len() - 1).into())
    });
    t.insert("bvh_mesh", |h, a| {
        let m = h.mesh(a.str(0)?)?.clone();
        h.bvhs.push(Some(Tree::new(m)));
        Ok((h.bvhs.len() - 1).into())
    });
    t.insert("bvh_object", |h, a| {
        let name = a.str(0)?;
        let bvh = h.session()?.bvh(name).ok_or_else(|| Error::invalid(format!("\"{name}\" has no faces")))?;
        let mesh = h.session()?.eval().objects.get(name).and_then(|o| o.mesh.clone()).unwrap_or_default();
        h.bvhs.push(Some(Tree { bvh, mesh }));
        Ok((h.bvhs.len() - 1).into())
    });
    t.insert("bvh_free", |h, a| {
        if let Some(b) = h.bvhs.get_mut(a.index(0)?) {
            *b = None;
        }
        Ok(().into())
    });
    fn bvh<'a>(h: &'a Host, a: &Args) -> Result<&'a MeshBvh> {
        h.bvhs.get(a.index(0)?).and_then(|b| b.as_ref()).map(|b| &*b.bvh).ok_or_else(|| Error::other("this BVHTree belongs to an earlier run; build it again"))
    }
    t.insert("bvh_ray", |h, a| Ok(hit(bvh(h, a)?.ray(a.vec3(1)?, a.vec3(2)?.normalize_or_zero(), if a.some(3) { a.f32(3)? } else { f32::INFINITY }))));
    t.insert("bvh_near", |h, a| Ok(hit(bvh(h, a)?.nearest(a.vec3(1)?, if a.some(2) { a.f32(2)? } else { f32::INFINITY }))));
    t.insert("bvh_range", |h, a| {
        let (p, r) = (a.vec3(1)?, a.f32(2)?);
        let mut faces = std::collections::BTreeSet::new();
        bvh(h, a)?.within(p, r, |f| {
            faces.insert(f);
        });
        Ok(json!(faces).into())
    });

    // pairs of polygons that cut each other
    t.insert("bvh_overlap", |h, a| {
        let tree = |i: usize| h.bvhs.get(a.index(i)?).and_then(|b| b.clone()).ok_or_else(|| Error::other("this BVHTree belongs to an earlier run; build it again"));
        let (x, y) = (tree(0)?, tree(1)?);
        let tris = |m: &Mesh| -> Vec<([Vec3; 3], u32)> {
            let (t, f) = m.triangulate();
            t.iter().zip(f).map(|(t, f)| (t.map(|c| m.positions[m.corner_verts[c as usize] as usize]), f)).collect()
        };
        let (tx, ty) = (tris(&x.mesh), tris(&y.mesh));
        let mut of_face: HashMap<u32, Vec<usize>> = HashMap::new();
        ty.iter().enumerate().for_each(|(i, t)| of_face.entry(t.1).or_default().push(i));
        let mut out = std::collections::BTreeSet::new();
        for (t, f) in &tx {
            let c = (t[0] + t[1] + t[2]) / 3.0;
            let r = t.iter().map(|p| p.distance(c)).fold(0.0, f32::max);
            let mut near = std::collections::BTreeSet::new();
            y.bvh.within(c, r, |g| {
                near.insert(g);
            });
            for g in near {
                if !out.contains(&(*f, g)) && of_face[&g].iter().any(|i| cross(t, &ty[*i].0)) {
                    out.insert((*f, g));
                }
            }
        }
        Ok(json!(out).into())
    });

    // ------------------------------------------------------------ noise
    t.insert("noise", |_, a| Ok(noise(a.vec3(0)?, a.text(1).unwrap_or("")).into()));
    t.insert("noise_fractal", |_, a| {
        let (kind, p) = (a.str(0)?, a.vec3(1)?);
        let f = |i: usize| a.f32(i);
        Ok(fractal(kind, p, f(2)?, f(3)?, f(4)?, f(5)?, f(6)?, a.text(7).unwrap_or("")).into())
    });
    t.insert("noise_cell", |_, a| Ok(cell(a.vec3(0)?.floor().as_ivec3(), 0).into()));
    t.insert("noise_voronoi", |_, a| {
        let (d, p) = voronoi(a.vec3(0)?, a.text(1).unwrap_or("DISTANCE"), if a.some(2) { a.f32(2)? } else { 2.5 });
        Ok(json!([d, p]).into())
    });
}

// ---------------------------------------------------------------- noise

/// 0..1 from a lattice point.
fn cell(p: IVec3, salt: u32) -> f32 {
    let mut h = (p.x as u32).wrapping_mul(0x8da6_b343) ^ (p.y as u32).wrapping_mul(0xd816_3841) ^ (p.z as u32).wrapping_mul(0xcb1a_b31f) ^ salt.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h as f32 / u32::MAX as f32
}
/// Gradient noise, about -1..1.
fn perlin(p: Vec3) -> f32 {
    let i = p.floor();
    let f = p - i;
    let i = i.as_ivec3();
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let g = |x: i32, y: i32, z: i32| {
        const D: [[f32; 3]; 12] = [
            [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0],
            [1.0, 0.0, -1.0], [-1.0, 0.0, -1.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0, 1.0, -1.0], [0.0, -1.0, -1.0],
        ];
        let d = D[((cell(i + ivec3(x, y, z), 7) * 12.0) as usize).min(11)];
        Vec3::from(d).dot(f - vec3(x as f32, y as f32, z as f32))
    };
    let x = |y, z| lerp(g(0, y, z), g(1, y, z), u.x);
    lerp(lerp(x(0, 0), x(1, 0), u.y), lerp(x(0, 1), x(1, 1), u.y), u.z)
}
fn voronoi(p: Vec3, metric: &str, exp: f32) -> ([f32; 4], [Vec3; 4]) {
    let base = p.floor().as_ivec3();
    let mut all = vec![];
    for x in -2..=2 {
        for y in -2..=2 {
            for z in -2..=2 {
                let c = base + ivec3(x, y, z);
                let q = c.as_vec3() + vec3(cell(c, 1), cell(c, 2), cell(c, 3));
                let d = (q - p).abs();
                let dist = match metric {
                    "DISTANCE_SQUARED" => d.length_squared(),
                    "MANHATTAN" => d.element_sum(),
                    "CHEBYCHEV" => d.max_element(),
                    "MINKOVSKY" | "MINKOWSKI" => (d.x.powf(exp) + d.y.powf(exp) + d.z.powf(exp)).powf(1.0 / exp),
                    "MINKOVSKY_HALF" => (d.x.sqrt() + d.y.sqrt() + d.z.sqrt()).powi(2),
                    "MINKOVSKY_FOUR" => (d.x.powi(4) + d.y.powi(4) + d.z.powi(4)).sqrt().sqrt(),
                    _ => d.length(),
                };
                all.push((dist, q));
            }
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    (std::array::from_fn(|i| all[i].0), std::array::from_fn(|i| all[i].1))
}
/// Noise of a basis, -1..1.
fn noise(p: Vec3, basis: &str) -> f32 {
    let v = |f: fn([f32; 4]) -> f32| f(voronoi(p, "DISTANCE", 2.5).0) * 2.0 - 1.0;
    match basis {
        "VORONOI_F1" => v(|d| d[0]),
        "VORONOI_F2" => v(|d| d[1]),
        "VORONOI_F3" => v(|d| d[2]),
        "VORONOI_F4" => v(|d| d[3]),
        "VORONOI_F2F1" => v(|d| d[1] - d[0]),
        "VORONOI_CRACKLE" => v(|d| ((d[1] - d[0]) * 10.0).min(1.0)),
        "CELLNOISE" => cell(p.floor().as_ivec3(), 0) * 2.0 - 1.0,
        _ => perlin(p),
    }
}
#[allow(clippy::too_many_arguments)]
fn fractal(kind: &str, mut p: Vec3, h: f32, lac: f32, octaves: f32, offset: f32, gain: f32, basis: &str) -> f32 {
    let n = |p: Vec3| noise(p, basis);
    let whole = octaves.clamp(0.0, 32.0);
    let steps = whole.ceil() as u32;
    let share = |i: u32| (whole - i as f32).min(1.0);
    match kind {
        "turbulence" => {
            // H = hard, lac = frequency factor, gain = amplitude factor
            let (mut s, mut amp, mut freq) = (0.0, 1.0, 1.0);
            for i in 0..steps {
                let v = n(p * freq);
                s += amp * share(i) * if h != 0.0 { v.abs() } else { v };
                amp *= gain;
                freq *= lac;
            }
            s
        }
        "multi" => {
            let mut v = 1.0;
            for i in 0..steps {
                v *= share(i) * lac.powf(-h * i as f32) * n(p) + 1.0;
                p *= lac;
            }
            v
        }
        "hetero" => {
            let mut v = offset + n(p);
            for i in 1..steps {
                p *= lac;
                v += share(i) * (n(p) + offset) * lac.powf(-h * i as f32) * v;
            }
            v
        }
        "hybrid" => {
            let mut v = n(p) + offset;
            let mut w = gain * v;
            for i in 1..steps {
                p *= lac;
                w = w.min(1.0);
                let s = (n(p) + offset) * lac.powf(-h * i as f32);
                v += share(i) * w * s;
                w *= gain * s;
            }
            v
        }
        "ridged" => {
            let ridge = |p: Vec3| (offset - n(p).abs()).powi(2);
            let mut s = ridge(p);
            let mut v = s;
            for i in 1..steps {
                p *= lac;
                let w = (s * gain).clamp(0.0, 1.0);
                s = ridge(p) * w;
                v += share(i) * s * lac.powf(-h * i as f32);
            }
            v
        }
        _ => {
            let mut v = 0.0;
            for i in 0..steps {
                v += share(i) * n(p) * lac.powf(-h * i as f32);
                p *= lac;
            }
            v
        }
    }
}
