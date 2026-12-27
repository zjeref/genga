//! Writing FBX 7.4, binary. The file is made from the finished glTF in memory, so that both formats
//! show the same model and play the same motion. What glTF had to split (polygons, vertices at UV
//! seams) is put together again.
//!
//! Places: a node's matrix in the file = `look.axes` * its matrix in glTF * `own`⁻¹, where `own` turns
//! things with a surface together with their vertices, while bones keep their axes. So nothing in the
//! file is turned by the change of axes, and the engine has nothing to turn either.

use super::write::*;
use crate::{gltf::{File, Made, index, list, num, nums, str_of}, *};
use glam::{DMat4, DQuat, DVec3, DVec4, EulerRot};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// Ticks per second.
const CLOCK: f64 = 46_186_158_000.0;
/// FBX counts in centimetres.
const CM: f64 = 100.0;

/// How a file wants to be seen by the program that reads it.
#[derive(Clone, Debug)]
pub struct Look {
    /// from glTF's axes (Y up, front +Z) to those of the file
    pub axes: DQuat,
    /// the third axis points up
    pub z_up: bool,
    /// name of the picture's file for each picture of the glTF; none: pictures go inside the file
    pub pictures: Option<Vec<String>>,
    pub fps: f32,
}
impl Default for Look {
    fn default() -> Self {
        Look { axes: DQuat::IDENTITY, z_up: false, pictures: None, fps: 24.0 }
    }
}

pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let mut made = gltf::make(&stem(path), doc, o)?;
    super::pictures(&mut made, &stem(path), super::For::Plain)?;
    let (bytes, mut warnings) = write(&made, &Look { fps: doc.scene.fps, ..Default::default() })?;
    write_file(path, &bytes)?;
    warnings.splice(0..0, made.warnings.into_iter().filter(|w| !w.contains("glTF has no area lights")));
    Ok(warnings)
}

type Trs = (DVec3, DQuat, DVec3);
struct Node {
    name: String,
    parent: Option<usize>,
    joint: bool,
    /// in glTF
    trs: Trs,
    id: i64,
    own: DQuat,
}
/// Values of one property over time, as glTF has them.
struct Track {
    times: Vec<f32>,
    values: Vec<[f32; 4]>,
    step: bool,
}
impl Track {
    fn at(&self, t: f32, turn: bool) -> DVec4 {
        let i = self.times.partition_point(|x| *x <= t + 1e-6);
        let v = |i: usize| Vec4::from(self.values[i]).as_dvec4();
        let last = self.times.len() - 1;
        if i == 0 || last == 0 {
            return v(0);
        }
        if i > last {
            return v(last);
        }
        if self.step {
            return v(i - 1);
        }
        let u = ((t - self.times[i - 1]) / (self.times[i] - self.times[i - 1])).clamp(0.0, 1.0) as f64;
        if turn { DVec4::from(DQuat::from_vec4(v(i - 1)).slerp(DQuat::from_vec4(v(i)), u)) } else { v(i - 1).lerp(v(i), u) }
    }
}

struct Writer<'a> {
    f: &'a File,
    look: &'a Look,
    next: i64,
    objects: Vec<Rec>,
    links: Vec<Rec>,
    warnings: Vec<String>,
    /// names the readers would confuse
    names: HashSet<String>,
}
fn d3(v: DVec3) -> Vec<P> {
    v.to_array().map(P::Double).to_vec()
}
fn numbers(m: &DMat4) -> P {
    P::Doubles(m.to_cols_array().to_vec())
}
fn matrix(t: &Trs) -> DMat4 {
    DMat4::from_scale_rotation_translation(t.2, t.1, t.0)
}
/// Degrees around X, then Y, then Z, which is how FBX turns things.
fn degrees(q: DQuat) -> DVec3 {
    let (z, y, x) = q.normalize().to_euler(EulerRot::ZYX);
    // no -0 and no noise
    DVec3::new(x, y, z).map(|v| { let d = v.to_degrees(); if d.abs() < 1e-7 { 0.0 } else { d } })
}
/// The same rotation, said so that it goes on from `last` without a jump.
fn follow(d: DVec3, last: DVec3) -> DVec3 {
    let near = |v: DVec3| DVec3::from_array(std::array::from_fn(|k| v[k] - ((v[k] - last[k]) / 360.0).round() * 360.0));
    let (a, b) = (near(d), near(DVec3::new(d.x + 180.0, 180.0 - d.y, d.z + 180.0)));
    if (b - last).abs().element_sum() < (a - last).abs().element_sum() - 1e-6 { b } else { a }
}
/// Keys that a straight line between their neighbours does not need.
fn thin(times: &[f32], v: &[f64], tolerance: f64) -> Vec<usize> {
    let last = v.len() - 1;
    let mut keep = vec![false; v.len()];
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((a, b)) = open.pop() {
        let line = |i: usize| v[a] + (v[b] - v[a]) * ((times[i] - times[a]) / (times[b] - times[a])) as f64;
        let far = (a + 1..b).map(|i| ((line(i) - v[i]).abs(), i)).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, i)) = far.filter(|f| f.0 > tolerance) {
            keep[i] = true;
            open.extend([(a, i), (i, b)]);
        }
    }
    (0..=last).filter(|i| keep[*i]).collect()
}
fn ticks(t: f32) -> i64 {
    (t as f64 * CLOCK).round() as i64
}

/// The bytes of the file, and what it could not hold.
pub fn write(made: &Made, look: &Look) -> Result<(Vec<u8>, Vec<String>)> {
    let f = File::of(made.json.clone(), made.bin.clone(), 0..made.bin.len(), Path::new("memory"));
    let mut w = Writer { f: &f, look, next: 1_000_000, objects: vec![], links: vec![], warnings: vec![], names: HashSet::new() };
    let nodes = w.nodes();
    let materials = w.materials()?;
    let mut faces = vec![];
    for (i, n) in list(&f.json["nodes"]).iter().enumerate() {
        if let Some(m) = index(&n["mesh"]) {
            if let Some(keys) = w.mesh(&nodes, i, m, index(&n["skin"]), &materials, made, nums::<1>(&json!([n["weights"][0]])).is_some().then(|| &n["weights"]))? {
                faces.push((i, keys));
            }
        }
    }
    w.pose(&nodes);
    let (stacks, end) = w.motion(&nodes, &faces)?;
    if !list(&f.json["cameras"]).is_empty() || f.json["extensions"]["KHR_lights_punctual"].is_object() {
        w.warnings.push("cameras and lights are not written to FBX; their places are".into());
    }
    let bytes = w.file(&stacks, end).ok_or_else(|| Error::unsupported("an .fbx file over 4 GB; export fewer objects or use smaller pictures"))?;
    Ok((bytes, w.warnings))
}

impl Writer<'_> {
    fn id(&mut self) -> i64 {
        self.next += 1;
        self.next
    }
    fn add(&mut self, kind: &str, id: i64, name: &str, class: &str, sub: &str, children: Vec<Rec>) {
        self.objects.push(rec(kind, [id.into(), title(name, class), sub.into()], children));
    }
    fn link(&mut self, child: i64, parent: i64) {
        self.links.push(rec("C", ["OO".into(), child.into(), parent.into()], []));
    }
    fn feed(&mut self, child: i64, parent: i64, property: &str) {
        self.links.push(rec("C", ["OP".into(), child.into(), parent.into(), property.into()], []));
    }

    // ------------------------------------------------------------ places
    /// A place of glTF in the axes of the file.
    fn local(&self, nodes: &[Node], n: usize, t: &Trs) -> Trs {
        let up = nodes[n].parent.map_or(self.look.axes, |p| nodes[p].own);
        let own = nodes[n].own;
        // the axes only trade places
        (up * t.0 * CM, (up * t.1 * own.inverse()).normalize(), (own * t.2).abs())
    }
    fn world(&self, nodes: &[Node], n: usize) -> DMat4 {
        let mut m = matrix(&self.local(nodes, n, &nodes[n].trs));
        let mut at = nodes[n].parent;
        while let Some(p) = at {
            m = matrix(&self.local(nodes, p, &nodes[p].trs)) * m;
            at = nodes[p].parent;
        }
        m
    }
    fn nodes(&mut self) -> Vec<Node> {
        let all = list(&self.f.json["nodes"]);
        let mut parent = vec![None; all.len()];
        for (i, n) in all.iter().enumerate() {
            list(&n["children"]).iter().filter_map(index).filter(|c| *c < all.len()).for_each(|c| parent[c] = Some(i));
        }
        let joints: HashSet<usize> = list(&self.f.json["skins"]).iter().flat_map(|s| list(&s["joints"])).filter_map(index).collect();
        let mut nodes: Vec<Node> = vec![];
        for (i, n) in all.iter().enumerate() {
            let name = unique_name(Some(str_of(&n["name"])).filter(|n| !n.is_empty()).unwrap_or("Node"), |n| self.names.contains(n));
            self.names.insert(name.clone());
            let trs = (
                Vec3::from(nums::<3>(&n["translation"]).unwrap_or([0.0; 3])).as_dvec3(),
                DQuat::from_array(nums::<4>(&n["rotation"]).unwrap_or([0.0, 0.0, 0.0, 1.0]).map(|v| v as f64)).normalize(),
                Vec3::from(nums::<3>(&n["scale"]).unwrap_or([1.0; 3])).as_dvec3(),
            );
            let joint = joints.contains(&i);
            let id = self.id();
            nodes.push(Node { name, parent: parent[i], joint, trs, id, own: if joint { DQuat::IDENTITY } else { self.look.axes } });
        }
        for i in 0..nodes.len() {
            let n = &nodes[i];
            let is_mesh = !all[i]["mesh"].is_null();
            // skinned meshes stand where their skeleton stands
            let trs = match index(&all[i]["skin"]).and_then(|s| self.home(&nodes, s)) {
                Some(h) => { let (s, r, t) = self.world(&nodes, h).to_scale_rotation_translation(); (t, r, s) }
                None => self.local(&nodes, i, &n.trs),
            };
            let mut p: Vec<(&str, &str, &str, &str, Vec<P>)> = vec![];
            // a bone's rest pose is not a rotation that somebody made
            if n.joint {
                p.extend([("RotationActive", "bool", "", "", vec![P::Int(1)]), ("PreRotation", "Vector3D", "Vector", "", d3(degrees(trs.1)))]);
            }
            p.extend([
                ("InheritType", "enum", "", "", vec![P::Int(1)]),
                ("DefaultAttributeIndex", "int", "Integer", "", vec![P::Int(0)]),
                ("Lcl Translation", "Lcl Translation", "", "A", d3(trs.0)),
                ("Lcl Rotation", "Lcl Rotation", "", "A", d3(if n.joint { DVec3::ZERO } else { degrees(trs.1) })),
                ("Lcl Scaling", "Lcl Scaling", "", "A", d3(trs.2)),
            ]);
            let sub = if is_mesh { "Mesh" } else if n.joint { "LimbNode" } else { "Null" };
            let (id, name, up) = (n.id, n.name.clone(), n.parent.map_or(0, |p| nodes[p].id));
            let body = vec![one("Version", 232), settings(p), one("Shading", true), one("Culling", "CullingOff")];
            self.add("Model", id, &name, "Model", sub, body);
            self.link(id, up);
            if !is_mesh {
                let a = self.id();
                let body = if nodes[i].joint {
                    vec![settings([("Size", "double", "Number", "", vec![P::Double(5.0)])]), one("TypeFlags", "Skeleton")]
                } else {
                    vec![one("TypeFlags", "Null")]
                };
                self.add("NodeAttribute", a, "", "NodeAttribute", sub, body);
                self.link(a, id);
            }
        }
        nodes
    }
    /// The node that carries a skeleton.
    fn home(&self, nodes: &[Node], skin: usize) -> Option<usize> {
        let mut n = index(&self.f.json["skins"][skin]["joints"][0]).filter(|n| *n < nodes.len())?;
        while nodes[n].joint {
            n = nodes[n].parent?;
        }
        Some(n)
    }
    fn pose(&mut self, nodes: &[Node]) {
        if !nodes.iter().any(|n| n.joint) {
            return;
        }
        let who: Vec<usize> = (0..nodes.len()).filter(|i| nodes[*i].joint || index(&self.f.json["nodes"][i]["skin"]).is_some()).collect();
        let mut body = vec![one("Type", "BindPose"), one("Version", 100), one("NbPoseNodes", who.len() as i32)];
        for i in who {
            let m = match index(&self.f.json["nodes"][i]["skin"]) {
                Some(s) => self.home(nodes, s).map_or(DMat4::IDENTITY, |h| self.world(nodes, h)),
                None => self.binds(nodes, i).unwrap_or_else(|| self.world(nodes, i)),
            };
            body.push(rec("PoseNode", [], [one("Node", nodes[i].id), rec("Matrix", [numbers(&m)], [])]));
        }
        let id = self.id();
        self.add("Pose", id, "BIND_POSES", "Pose", "BindPose", body);
    }
    /// Where a joint is while nothing is bent, in the file's world.
    fn binds(&self, nodes: &[Node], joint: usize) -> Option<DMat4> {
        list(&self.f.json["skins"]).iter().enumerate().find_map(|(s, skin)| {
            let k = list(&skin["joints"]).iter().position(|j| index(j) == Some(joint))?;
            let m = self.f.floats::<16>(index(&skin["inverseBindMatrices"])?, [0.0; 16]).ok()?;
            let home = self.home(nodes, s).map_or(DMat4::IDENTITY, |h| self.world(nodes, h));
            Some(home * self.cluster(m.get(k)?).inverse())
        })
    }
    /// From the space of the mesh in the file to the space of a bone.
    fn cluster(&self, bind: &[f32; 16]) -> DMat4 {
        let mut m = DMat4::from_cols_array(&bind.map(|v| v as f64)) * DMat4::from_quat(self.look.axes.inverse());
        m.w_axis = (m.w_axis.truncate() * CM).extend(1.0);
        m
    }

    // ------------------------------------------------------------ shapes
    /// Answers with the shape keys: the channel of each and what it stands at.
    #[allow(clippy::too_many_arguments)]
    fn mesh(&mut self, nodes: &[Node], node: usize, m: usize, skin: Option<usize>, materials: &[i64], made: &Made, weights: Option<&Value>) -> Result<Option<Vec<i64>>> {
        let f = self.f;
        let mesh = &f.json["meshes"][m];
        let own = nodes[node].own.as_quat();
        // vertices of the file, one for each of the original mesh
        let mut number: HashMap<u32, i32> = HashMap::new();
        let mut verts: Vec<f64> = vec![];
        // vertex of glTF (part, index) for every vertex, for what belongs to vertices
        let mut from: Vec<(usize, usize)> = vec![];
        let (mut corners, mut normals): (Vec<i32>, Vec<f64>) = Default::default();
        let mut uvs: Vec<Vec<[f32; 2]>> = vec![];
        let mut colors: Vec<f64> = vec![];
        let (mut slots, mut used): (Vec<i32>, Vec<usize>) = Default::default();
        let mut parts = vec![];
        for (k, p) in list(&mesh["primitives"]).iter().enumerate() {
            if index(&p["mode"]).unwrap_or(4) != 4 {
                self.warnings.push(format!("\"{}\" has no faces and was left out of the FBX", str_of(&mesh["name"])));
                continue;
            }
            let get = |n: &str| index(&p["attributes"][n]);
            let pos = f.floats::<3>(get("POSITION").unwrap_or(usize::MAX), [0.0; 3])?;
            let nor = f.floats::<3>(get("NORMAL").unwrap_or(usize::MAX), [0.0; 3])?;
            let ids = made.verts.get(&(m, k)).filter(|v| v.len() == pos.len());
            let indices: Vec<u32> = f.accessor(index(&p["indices"]).unwrap_or(usize::MAX))?.ints::<1>(f)?.into_iter().map(|i| i[0]).collect();
            let of: Vec<i32> = (0..pos.len()).map(|i| {
                let key = ids.map_or((verts.len() / 3 + i) as u32, |v| v[i]);
                *number.entry(key).or_insert_with(|| {
                    verts.extend((own * Vec3::from(pos[i])).to_array().map(|v| v as f64 * CM));
                    from.push((k, i));
                    from.len() as i32 - 1
                })
            }).collect();
            // triangles that start at the same vertex are one polygon
            let ngons = !p["extensions"]["FB_ngon_encoding"].is_null();
            let mut polygons: Vec<Vec<u32>> = vec![];
            for t in indices.chunks_exact(3) {
                match polygons.last_mut() {
                    Some(q) if ngons && q[0] == t[0] && *q.last().unwrap() == t[1] => q.push(t[2]),
                    _ => polygons.push(t.to_vec()),
                }
            }
            let slot = match index(&p["material"]) {
                Some(m) => used.iter().position(|u| *u == m).unwrap_or_else(|| { used.push(m); used.len() - 1 }) as i32,
                None => 0,
            };
            let sets: Vec<Vec<[f32; 2]>> = (0..8).map_while(|i| get(&format!("TEXCOORD_{i}"))).map(|i| f.floats::<2>(i, [0.0; 2])).collect::<Result<_>>()?;
            let tint = get("COLOR_0").map(|i| f.floats::<4>(i, [1.0; 4])).transpose()?;
            let before = corners.len();
            while uvs.len() < sets.len() {
                uvs.push(vec![[0.0; 2]; before]);
            }
            if tint.is_some() && colors.is_empty() {
                colors.resize(before * 4, 1.0);
            }
            for q in &polygons {
                // a corner of one original vertex may come twice after joining
                let last = q.len() - 1;
                for (i, v) in q.iter().enumerate() {
                    let v = *v as usize;
                    corners.push(if i == last { !of[v] } else { of[v] });
                    normals.extend((own * Vec3::from(nor[v])).to_array().map(|x| x as f64));
                    for (k, u) in uvs.iter_mut().enumerate() {
                        u.push(sets.get(k).map_or([0.0; 2], |s| [s[v][0], 1.0 - s[v][1]]));
                    }
                    if !colors.is_empty() || tint.is_some() {
                        colors.extend(tint.as_ref().map_or([1.0; 4], |t| t[v].map(|x| x as f64)));
                    }
                }
                slots.push(slot);
            }
            parts.push((k, p));
        }
        if corners.is_empty() {
            return Ok(None);
        }

        // ---- layers
        let layer = |kind: &str, version: i32, name: &str, by: &str, how: &str, more: Vec<Rec>| {
            rec(kind, [P::Int(0)], [one("Version", version), one("Name", name), one("MappingInformationType", by), one("ReferenceInformationType", how)].into_iter().chain(more))
        };
        let (edges, smooth) = edges(&corners, &normals);
        let mut body = vec![
            rec("Vertices", [P::Doubles(verts.clone())], []),
            rec("PolygonVertexIndex", [P::Ints(corners.clone())], []),
            rec("Edges", [P::Ints(edges)], []),
            one("GeometryVersion", 124),
            layer("LayerElementNormal", 102, "", "ByPolygonVertex", "Direct", vec![rec("Normals", [P::Doubles(normals.clone())], []), rec("NormalsW", [P::Doubles(vec![1.0; corners.len()])], [])]),
            layer("LayerElementSmoothing", 102, "", "ByEdge", "Direct", vec![rec("Smoothing", [P::Ints(smooth)], [])]),
        ];
        let mut layers: Vec<Vec<(&str, i32)>> = vec![vec![("LayerElementNormal", 0), ("LayerElementSmoothing", 0)]];
        if !colors.is_empty() {
            let (list, places) = shared(colors.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]));
            body.push(layer("LayerElementColor", 101, "Color", "ByPolygonVertex", "IndexToDirect", vec![rec("Colors", [P::Doubles(list.into_flattened())], []), rec("ColorIndex", [P::Ints(places)], [])]));
            layers[0].push(("LayerElementColor", 0));
        }
        // only pictures of normals need them
        if used.iter().any(|m| f.json["materials"][*m]["normalTexture"].is_object()) && let Some(u) = uvs.first() {
            let t = tangents(&verts, &corners, &normals, u);
            let w: Vec<f64> = t.iter().map(|t| t[3]).collect();
            let b: Vec<f64> = t.iter().zip(normals.chunks_exact(3)).flat_map(|(t, n)| (DVec3::from_slice(n).cross(DVec3::new(t[0], t[1], t[2])) * t[3]).to_array()).collect();
            body.push(layer("LayerElementBinormal", 102, "UVMap", "ByPolygonVertex", "Direct", vec![rec("Binormals", [P::Doubles(b)], []), rec("BinormalsW", [P::Doubles(w.clone())], [])]));
            body.push(layer("LayerElementTangent", 102, "UVMap", "ByPolygonVertex", "Direct", vec![rec("Tangents", [P::Doubles(t.iter().flat_map(|t| [t[0], t[1], t[2]]).collect())], []), rec("TangentsW", [P::Doubles(w)], [])]));
            layers[0].extend([("LayerElementBinormal", 0), ("LayerElementTangent", 0)]);
        }
        body.push(layer("LayerElementMaterial", 101, "", "ByPolygon", "IndexToDirect", vec![rec("Materials", [P::Ints(slots)], [])]));
        layers[0].push(("LayerElementMaterial", 0));
        for (k, u) in uvs.into_iter().enumerate() {
            let (list, places) = shared(u.into_iter().map(|u| u.map(|v| v as f64)));
            let mut l = layer("LayerElementUV", 101, &if k == 0 { "UVMap".into() } else { format!("UVMap{}", k + 1) }, "ByPolygonVertex", "IndexToDirect", vec![rec("UV", [P::Doubles(list.into_flattened())], []), rec("UVIndex", [P::Ints(places)], [])]);
            l.props[0] = P::Int(k as i32);
            body.push(l);
            if layers.len() <= k {
                layers.push(vec![]);
            }
            layers[k].push(("LayerElementUV", k as i32));
        }
        for (k, l) in layers.into_iter().enumerate() {
            body.push(rec("Layer", [P::Int(k as i32)], [one("Version", 100)].into_iter().chain(l.into_iter().map(|(t, i)| rec("LayerElement", [], [one("Type", t), one("TypedIndex", i)])))));
        }
        let name = nodes[node].name.clone();
        let g = self.id();
        self.add("Geometry", g, &name, "Geometry", "Mesh", body);
        self.link(g, nodes[node].id);
        for m in used {
            if let Some(m) = materials.get(m) {
                self.link(*m, nodes[node].id);
            }
        }

        // ---- weights
        if let Some(s) = skin {
            let joints: Vec<usize> = list(&f.json["skins"][s]["joints"]).iter().filter_map(index).collect();
            let binds = f.floats::<16>(index(&f.json["skins"][s]["inverseBindMatrices"]).unwrap_or(usize::MAX), [0.0; 16])?;
            let mut rows: Vec<(Vec<i32>, Vec<f64>)> = vec![Default::default(); joints.len()];
            for (k, p) in &parts {
                let (mut j, mut w) = (vec![], vec![]);
                for set in 0.. {
                    let Some(a) = index(&p["attributes"][&format!("JOINTS_{set}")]) else { break };
                    j.push(f.accessor(a)?.ints::<4>(f)?);
                    w.push(f.floats::<4>(index(&p["attributes"][&format!("WEIGHTS_{set}")]).unwrap_or(usize::MAX), [0.0; 4])?);
                }
                for (v, (_, i)) in from.iter().enumerate().filter(|x| x.1.0 == *k) {
                    for (j, w) in j.iter().zip(&w).flat_map(|(j, w)| j[*i].into_iter().zip(w[*i])).filter(|x| x.1 > 0.0) {
                        if let Some(r) = rows.get_mut(j as usize) {
                            r.0.push(v as i32);
                            r.1.push(w as f64);
                        }
                    }
                }
            }
            let d = self.id();
            self.add("Deformer", d, &name, "Deformer", "Skin", vec![one("Version", 101), one("Link_DeformAcuracy", 50.0), one("SkinningType", "Linear")]);
            self.link(d, g);
            let home = self.home(nodes, s).map_or(DMat4::IDENTITY, |h| self.world(nodes, h));
            for ((j, bind), (v, w)) in joints.iter().zip(&binds).zip(rows) {
                let t = self.cluster(bind);
                let mut body = vec![one("Version", 100), rec("UserData", ["".into(), "".into()], [])];
                // bones without vertices are listed as well, so that every reader knows their rest pose
                if !v.is_empty() {
                    body.extend([rec("Indexes", [P::Ints(v)], []), rec("Weights", [P::Doubles(w)], [])]);
                }
                body.extend([rec("Transform", [numbers(&t)], []), rec("TransformLink", [numbers(&(home * t.inverse()))], [])]);
                let c = self.id();
                self.add("Deformer", c, &nodes[*j].name, "SubDeformer", "Cluster", body);
                self.link(c, d);
                self.link(nodes[*j].id, c);
            }
        }

        // ---- shape keys
        let names = list(&mesh["extras"]["targetNames"]);
        let count = parts.iter().map(|(_, p)| list(&p["targets"]).len()).max().unwrap_or(0);
        if count == 0 {
            return Ok(Some(vec![]));
        }
        let b = self.id();
        self.add("Deformer", b, &name, "Deformer", "BlendShape", vec![one("Version", 100)]);
        self.link(b, g);
        let mut channels = vec![];
        for t in 0..count {
            let title = names.get(t).map(str_of).filter(|n| !n.is_empty()).map_or_else(|| format!("Key {}", t + 1), String::from);
            let now = weights.map_or(0.0, |w| num(&w[t], 0.0)) as f64 * 100.0;
            let (mut at, mut move_by, mut turn_by): (Vec<i32>, Vec<f64>, Vec<f64>) = Default::default();
            for (k, p) in &parts {
                let Some(d) = index(&p["targets"][t]["POSITION"]) else { continue };
                let d = f.floats::<3>(d, [0.0; 3])?;
                let n = index(&p["targets"][t]["NORMAL"]).map(|n| f.floats::<3>(n, [0.0; 3])).transpose()?;
                for (v, (_, i)) in from.iter().enumerate().filter(|x| x.1.0 == *k) {
                    let n = n.as_ref().map_or([0.0; 3], |n| n[*i]);
                    if d[*i] != [0.0; 3] || n != [0.0; 3] {
                        at.push(v as i32);
                        move_by.extend((own * Vec3::from(d[*i])).to_array().map(|x| x as f64 * CM));
                        turn_by.extend((own * Vec3::from(n)).to_array().map(|x| x as f64));
                    }
                }
            }
            // a list without entries would make some readers stumble
            if at.is_empty() {
                (at, move_by, turn_by) = (vec![0], vec![0.0; 3], vec![0.0; 3]);
            }
            let (c, s) = (self.id(), self.id());
            self.add("Deformer", c, &title, "SubDeformer", "BlendShapeChannel", vec![one("Version", 100), one("DeformPercent", now), rec("FullWeights", [P::Doubles(vec![100.0])], [])]);
            self.add("Geometry", s, &title, "Geometry", "Shape", vec![one("Version", 100), rec("Indexes", [P::Ints(at)], []), rec("Vertices", [P::Doubles(move_by)], []), rec("Normals", [P::Doubles(turn_by)], [])]);
            self.link(c, b);
            self.link(s, c);
            channels.push(c);
        }
        Ok(Some(channels))
    }

    // ------------------------------------------------------------ materials
    fn materials(&mut self) -> Result<Vec<i64>> {
        let f = self.f;
        let mut pictures: HashMap<(usize, &str), i64> = HashMap::new();
        let mut out = vec![];
        for m in list(&f.json["materials"]) {
            let pbr = &m["pbrMetallicRoughness"];
            let base = nums::<4>(&pbr["baseColorFactor"]).unwrap_or([1.0; 4]).map(|v| v as f64);
            let glow = nums::<3>(&m["emissiveFactor"]).unwrap_or([0.0; 3]).map(|v| v as f64);
            let strength = num(&m["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"], 1.0) as f64;
            let (metal, rough) = (num(&pbr["metallicFactor"], 1.0).clamp(0.0, 1.0) as f64, num(&pbr["roughnessFactor"], 1.0).clamp(0.0, 1.0) as f64);
            let see = str_of(&m["alphaMode"]) == "BLEND";
            let color = [base[0], base[1], base[2]].map(P::Double).to_vec();
            let id = self.id();
            let p = vec![
                ("DiffuseColor", "Color", "", "A", color.clone()),
                ("DiffuseFactor", "Number", "", "A", vec![P::Double(1.0)]),
                ("EmissiveColor", "Color", "", "A", glow.map(P::Double).to_vec()),
                ("EmissiveFactor", "Number", "", "A", vec![P::Double(strength)]),
                ("AmbientColor", "Color", "", "A", vec![P::Double(0.0); 3]),
                ("SpecularColor", "Color", "", "A", vec![P::Double(0.5); 3]),
                ("SpecularFactor", "Number", "", "A", vec![P::Double(0.25)]),
                ("ShininessExponent", "Number", "", "A", vec![P::Double((1.0 - rough).powi(2) * 100.0)]),
                ("ReflectionColor", "Color", "", "A", vec![P::Double(1.0); 3]),
                ("ReflectionFactor", "Number", "", "A", vec![P::Double(metal)]),
                ("TransparencyFactor", "Number", "", "A", vec![P::Double(if see { 1.0 - base[3] } else { 0.0 })]),
                ("Opacity", "double", "Number", "", vec![P::Double(if see { base[3] } else { 1.0 })]),
                ("Shininess", "double", "Number", "", vec![P::Double((1.0 - rough).powi(2) * 100.0)]),
                ("Reflectivity", "double", "Number", "", vec![P::Double(metal)]),
            ];
            self.add("Material", id, str_of(&m["name"]), "Material", "", vec![one("Version", 102), one("ShadingModel", "phong"), one("MultiLayer", 0), settings(p)]);
            let maps = [(&pbr["baseColorTexture"], "DiffuseColor"), (&m["normalTexture"], "NormalMap"), (&m["emissiveTexture"], "EmissiveColor"), (&m["fbx"]["roughness"], "ShininessExponent"), (&m["fbx"]["metal"], "ReflectionFactor")];
            for (t, feeds) in maps {
                let Some(image) = index(&t["index"]).and_then(|t| index(&f.json["textures"][t]["source"])) else { continue };
                let tex = match pictures.get(&(image, feeds)) {
                    Some(t) => *t,
                    None => {
                        let t = self.picture(image, &f.json["textures"][index(&t["index"]).unwrap_or(0)])?;
                        pictures.insert((image, feeds), t);
                        t
                    }
                };
                self.feed(tex, id, feeds);
                if feeds == "DiffuseColor" && matches!(str_of(&m["alphaMode"]), "BLEND" | "MASK") {
                    self.feed(tex, id, "TransparentColor");
                }
            }
            out.push(id);
        }
        Ok(out)
    }
    fn picture(&mut self, image: usize, texture: &Value) -> Result<i64> {
        let i = &self.f.json["images"][image];
        let name = Some(str_of(&i["name"])).filter(|n| !n.is_empty()).unwrap_or("Picture").to_string();
        let inside = self.look.pictures.is_none();
        let ext = if str_of(&i["mimeType"]) == "image/jpeg" { "jpg" } else { "png" };
        let file = match &self.look.pictures {
            Some(p) => p.get(image).cloned().unwrap_or_default(),
            None => if name.to_lowercase().ends_with(&format!(".{ext}")) { name.clone() } else { format!("{name}.{ext}") },
        };
        let wrap = |k: &str| (index(&self.f.json["samplers"][index(&texture["sampler"]).unwrap_or(usize::MAX)][k]) == Some(33071)) as i32;
        let (s, t) = (wrap("wrapS"), wrap("wrapT"));
        let (v, x) = (self.id(), self.id());
        let mut body = vec![one("Type", "Clip"), settings([("Path", "KString", "XRefUrl", "", vec![file.as_str().into()]), ("RelPath", "KString", "XRefUrl", "", vec![file.as_str().into()])]), one("UseMipMap", 0), one("Filename", file.as_str()), one("RelativeFilename", file.as_str())];
        if inside {
            body.push(rec("Content", [P::Bytes(self.f.view(index(&i["bufferView"]).unwrap_or(usize::MAX))?.0.to_vec())], []));
        }
        self.add("Video", v, &name, "Video", "Clip", body);
        let body = vec![
            one("Type", "TextureVideoClip"), one("Version", 202), rec("TextureName", [title(&name, "Texture")], []),
            settings([("WrapModeU", "enum", "", "", vec![P::Int(s)]), ("WrapModeV", "enum", "", "", vec![P::Int(t)]), ("UVSet", "KString", "", "", vec!["UVMap".into()]), ("UseMaterial", "bool", "", "", vec![P::Int(1)])]),
            rec("Media", [title(&name, "Video")], []), one("FileName", file.as_str()), one("RelativeFilename", file.as_str()),
            rec("ModelUVTranslation", [P::Double(0.0), P::Double(0.0)], []), rec("ModelUVScaling", [P::Double(1.0), P::Double(1.0)], []), one("Texture_Alpha_Source", "None"), rec("Cropping", [P::Int(0), P::Int(0), P::Int(0), P::Int(0)], []),
        ];
        self.add("Texture", x, &name, "Texture", "", body);
        self.link(v, x);
        Ok(x)
    }

    // ------------------------------------------------------------ motion
    /// Every clip as a take of its own. Answers with their names and ends, and the longest end.
    fn motion(&mut self, nodes: &[Node], faces: &[(usize, Vec<i64>)]) -> Result<(Vec<(String, i64)>, i64)> {
        type Clip = (String, HashMap<(usize, &'static str), Track>, HashMap<usize, (Vec<f32>, Vec<f32>, bool)>);
        let f = self.f;
        let mut clips: Vec<Clip> = vec![];
        // what moves in any clip gets keys in all of them: some players keep the last pose otherwise
        let mut moves: IndexSet<(usize, &'static str)> = IndexSet::new();
        for a in list(&f.json["animations"]) {
            let (mut tracks, mut weights) = (HashMap::new(), HashMap::new());
            for c in list(&a["channels"]) {
                let (Some(n), Some(s)) = (index(&c["target"]["node"]), index(&c["sampler"])) else { continue };
                let s = &a["samplers"][s];
                let (x, y) = (index(&s["input"]).unwrap_or(usize::MAX), index(&s["output"]).unwrap_or(usize::MAX));
                let times: Vec<f32> = f.floats::<1>(x, [0.0])?.into_iter().map(|t| t[0]).collect();
                let step = str_of(&s["interpolation"]) == "STEP";
                let path = match str_of(&c["target"]["path"]) {
                    "translation" => "T",
                    "rotation" => "R",
                    "scale" => "S",
                    "weights" => {
                        let v = f.accessor(y)?.floats::<1>(f, [0.0])?.into_iter().map(|v| v[0]).collect();
                        weights.insert(n, (times, v, step));
                        continue;
                    }
                    _ => continue,
                };
                tracks.insert((n, path), Track { times, values: f.floats::<4>(y, [0.0, 0.0, 0.0, 1.0])?, step });
                moves.insert((n, path));
            }
            clips.push((str_of(&a["name"]).to_string(), tracks, weights));
        }
        let fps = self.look.fps.max(1.0);
        let mut stacks: Vec<(String, i64)> = vec![];
        for (name, tracks, weights) in clips {
            let name = unique_name(if name.is_empty() { "Take" } else { &name }, |n| stacks.iter().any(|s| s.0 == n));
            let length = tracks.values().filter_map(|t| t.times.last()).chain(weights.values().filter_map(|w| w.0.last())).fold(0.0f32, |a, b| a.max(*b));
            // whole frames and the keys between them
            let grid = |own: &[f32]| {
                let mut g: Vec<f32> = (0..=(length * fps + 1e-3) as usize).map(|i| i as f32 / fps).chain(own.iter().copied()).chain([length]).collect();
                g.sort_by(f32::total_cmp);
                g.dedup_by(|b, a| *b - *a < 1e-4);
                g
            };
            let (stack, layer) = (self.id(), self.id());
            let end = ticks(length);
            let span = [("LocalStart", 0), ("LocalStop", end), ("ReferenceStart", 0), ("ReferenceStop", end)].map(|(n, v)| (n, "KTime", "Time", "", vec![P::Long(v)]));
            self.add("AnimationStack", stack, &name, "AnimStack", "", vec![settings(span)]);
            self.add("AnimationLayer", layer, "BaseLayer", "AnimLayer", "", vec![]);
            self.link(layer, stack);
            // curves of every moving property, side by side
            let made: Vec<(Vec<f32>, [Vec<f64>; 3], bool)> = moves.par_iter().map(|(n, path)| {
                let node = &nodes[*n];
                let track = tracks.get(&(*n, *path)).filter(|t| !t.times.is_empty() && t.values.len() == t.times.len());
                let step = track.is_some_and(|t| t.step);
                let times = match track {
                    Some(t) if t.times.len() > 1 => if step { t.times.clone() } else { grid(&t.times) },
                    _ => if length > 0.0 { vec![0.0, length] } else { vec![0.0] },
                };
                let still = self.local(nodes, *n, &node.trs);
                let mut last = DVec3::ZERO;
                let mut out: [Vec<f64>; 3] = Default::default();
                for t in &times {
                    let mut trs = node.trs;
                    if let Some(k) = track {
                        let v = k.at(*t, *path == "R");
                        match *path {
                            "T" => trs.0 = v.truncate(),
                            "R" => trs.1 = DQuat::from_vec4(v).normalize(),
                            _ => trs.2 = v.truncate(),
                        }
                    }
                    let l = self.local(nodes, *n, &trs);
                    let v = match *path {
                        "T" => l.0,
                        "R" => { last = follow(degrees(if node.joint { still.1.inverse() * l.1 } else { l.1 }), last); last }
                        _ => l.2,
                    };
                    (0..3).for_each(|k| out[k].push(v[k]));
                }
                (times, out, step)
            }).collect();
            for ((n, path), (times, values, step)) in moves.iter().zip(made) {
                let (property, tolerance) = match *path {
                    "T" => ("Lcl Translation", 5e-4),
                    "R" => ("Lcl Rotation", 2e-3),
                    _ => ("Lcl Scaling", 1e-5),
                };
                let c = self.id();
                let d = ["d|X", "d|Y", "d|Z"];
                self.add("AnimationCurveNode", c, path, "AnimCurveNode", "", vec![settings((0..3).map(|k| (d[k], "Number", "", "A", vec![P::Double(values[k][0])])))]);
                self.link(c, layer);
                self.feed(c, nodes[*n].id, property);
                for k in 0..3 {
                    self.curve(&times, &values[k], tolerance, step, c, d[k]);
                }
            }
            for (node, channels) in faces {
                let now = &f.json["nodes"][*node]["weights"];
                let track = weights.get(node);
                for (k, channel) in channels.iter().enumerate() {
                    let (times, v, step) = match track {
                        Some((t, w, step)) if w.len() == t.len() * channels.len() => (t.clone(), (0..t.len()).map(|i| w[i * channels.len() + k] as f64 * 100.0).collect(), *step),
                        // the face of the last clip must not stay
                        _ if length > 0.0 => (vec![0.0, length], vec![num(&now[k], 0.0) as f64 * 100.0; 2], false),
                        _ => continue,
                    };
                    let v: Vec<f64> = v;
                    let c = self.id();
                    self.add("AnimationCurveNode", c, "DeformPercent", "AnimCurveNode", "", vec![settings([("d|DeformPercent", "Number", "", "A", vec![P::Double(v[0])])])]);
                    self.link(c, layer);
                    self.feed(c, *channel, "DeformPercent");
                    self.curve(&times, &v, 1e-2, step, c, "d|DeformPercent");
                }
            }
            stacks.push((name, end));
        }
        let end = stacks.iter().map(|s| s.1).max().unwrap_or(0);
        Ok((stacks, end))
    }
    fn curve(&mut self, times: &[f32], v: &[f64], tolerance: f64, step: bool, node: i64, property: &str) {
        let keep = if step { (0..v.len()).collect() } else { thin(times, v, tolerance) };
        let id = self.id();
        // 2: hold the value, 4: a straight line to the next key
        self.add("AnimationCurve", id, "", "AnimCurve", "", vec![
            one("Default", v[0]), one("KeyVer", 4008),
            rec("KeyTime", [P::Longs(keep.iter().map(|i| ticks(times[*i])).collect())], []),
            rec("KeyValueFloat", [P::Floats(keep.iter().map(|i| v[*i] as f32).collect())], []),
            rec("KeyAttrFlags", [P::Ints(vec![if step { 2 } else { 4 }])], []),
            rec("KeyAttrDataFloat", [P::Floats(vec![0.0; 4])], []),
            rec("KeyAttrRefCount", [P::Ints(vec![keep.len() as i32])], []),
        ]);
        self.feed(id, node, property);
    }

    // ------------------------------------------------------------ the rest
    fn file(&mut self, stacks: &[(String, i64)], end: i64) -> Option<Vec<u8>> {
        let who = concat!("Genga ", env!("CARGO_PKG_VERSION"));
        let text = |n: &'static str, v: &str| (n, "KString", "", "", vec![P::from(v)]);
        let header = rec("FBXHeaderExtension", [], [
            one("EncryptionType", 0),
            rec("CreationTimeStamp", [], [("Version", 1000), ("Year", 2020), ("Month", 3), ("Day", 31), ("Hour", 21), ("Minute", 36), ("Second", 23), ("Millisecond", 473)].map(|(n, v)| one(n, v))),
            one("Creator", who),
            rec("SceneInfo", [title("GlobalInfo", "SceneInfo"), "UserData".into()], [
                one("Type", "UserData"), one("Version", 100),
                rec("MetaData", [], [one("Version", 100)].into_iter().chain(["Title", "Subject", "Author", "Keywords", "Revision", "Comment"].map(|n| one(n, "")))),
                settings([("Original", "Compound", "", "", vec![]), text("Original|ApplicationVendor", "Genga"), text("Original|ApplicationName", "Genga"), text("Original|ApplicationVersion", env!("CARGO_PKG_VERSION")),
                    ("LastSaved", "Compound", "", "", vec![]), text("LastSaved|ApplicationVendor", "Genga"), text("LastSaved|ApplicationName", "Genga"), text("LastSaved|ApplicationVersion", env!("CARGO_PKG_VERSION"))]),
            ]),
        ]);
        let int = |n: &'static str, v: i32| (n, "int", "Integer", "", vec![P::Int(v)]);
        let (up, front, sign) = if self.look.z_up { (2, 1, -1) } else { (1, 2, 1) };
        // the number that stands for a rate; 14 = as given
        let mode = [(30.0, 6), (24.0, 11), (25.0, 10), (60.0, 3), (50.0, 7), (120.0, 1), (48.0, 5)].iter().find(|(f, _)| (f - self.look.fps).abs() < 1e-3).map_or(14, |m| m.1);
        let globals = rec("GlobalSettings", [], [one("Version", 1000), settings([
            int("UpAxis", up), int("UpAxisSign", 1), int("FrontAxis", front), int("FrontAxisSign", sign), int("CoordAxis", 0), int("CoordAxisSign", 1), int("OriginalUpAxis", up), int("OriginalUpAxisSign", 1),
            ("UnitScaleFactor", "double", "Number", "", vec![P::Double(1.0)]), ("OriginalUnitScaleFactor", "double", "Number", "", vec![P::Double(1.0)]),
            ("AmbientColor", "ColorRGB", "Color", "", vec![P::Double(0.0); 3]), ("DefaultCamera", "KString", "", "", vec!["Producer Perspective".into()]),
            ("TimeMode", "enum", "", "", vec![P::Int(mode)]), ("TimeProtocol", "enum", "", "", vec![P::Int(2)]), ("SnapOnFrameMode", "enum", "", "", vec![P::Int(0)]),
            ("TimeSpanStart", "KTime", "Time", "", vec![P::Long(0)]), ("TimeSpanStop", "KTime", "Time", "", vec![P::Long(if end > 0 { end } else { CLOCK as i64 })]),
            ("CustomFrameRate", "double", "Number", "", vec![P::Double(if mode == 14 { self.look.fps as f64 } else { -1.0 })]),
        ])]);
        let first = stacks.first().map_or("", |s| &s.0);
        let doc = self.id();
        let documents = rec("Documents", [], [one("Count", 1), rec("Document", [doc.into(), "".into(), "Scene".into()], [
            settings([("SourceObject", "object", "", "", vec![]), ("ActiveAnimStackName", "KString", "", "", vec![first.into()])]), one("RootNode", 0i64),
        ])]);
        let mut kinds: IndexMap<&str, i32> = IndexMap::from([("GlobalSettings", 1)]);
        self.objects.iter().for_each(|o| *kinds.entry(&o.name).or_default() += 1);
        let definitions = rec("Definitions", [], [one("Version", 100), one("Count", kinds.values().sum::<i32>())].into_iter().chain(kinds.iter().map(|(k, n)| rec("ObjectType", [(*k).into()], [one("Count", *n)]))));
        let takes = rec("Takes", [], [one("Current", first)].into_iter().chain(stacks.iter().map(|(n, end)| {
            rec("Take", [n.as_str().into()], [one("FileName", format!("{n}.tak")), rec("LocalTime", [P::Long(0), P::Long(*end)], []), rec("ReferenceTime", [P::Long(0), P::Long(*end)], [])])
        })));
        file(header, vec![one("Creator", who), globals, documents, rec("References", [], []), definitions, rec("Objects", [], std::mem::take(&mut self.objects)), rec("Connections", [], std::mem::take(&mut self.links)), takes])
    }
}
/// Along the first UV map at every corner, by the same rule as every engine and baker; the last number is the side of the binormal.
fn tangents(verts: &[f64], corners: &[i32], normals: &[f64], uv: &[[f32; 2]]) -> Vec<[f64; 4]> {
    struct Faces<'a> {
        verts: &'a [f64],
        corners: &'a [i32],
        normals: &'a [f64],
        uv: &'a [[f32; 2]],
        /// corners of the triangles
        tris: Vec<[usize; 3]>,
        out: Vec<Option<[f32; 4]>>,
    }
    impl bevy_mikktspace::Geometry for Faces<'_> {
        fn num_faces(&self) -> usize { self.tris.len() }
        fn num_vertices_of_face(&self, _: usize) -> usize { 3 }
        fn position(&self, f: usize, v: usize) -> [f32; 3] {
            let c = self.corners[self.tris[f][v]];
            let i = if c < 0 { !c } else { c } as usize;
            std::array::from_fn(|k| self.verts[i * 3 + k] as f32)
        }
        fn normal(&self, f: usize, v: usize) -> [f32; 3] { std::array::from_fn(|k| self.normals[self.tris[f][v] * 3 + k] as f32) }
        fn tex_coord(&self, f: usize, v: usize) -> [f32; 2] { self.uv[self.tris[f][v]] }
        fn set_tangent(&mut self, t: Option<bevy_mikktspace::TangentSpace>, f: usize, v: usize) {
            let c = self.tris[f][v];
            if let (Some(t), None) = (t, self.out[c]) { self.out[c] = Some(t.tangent_encoded()) }
        }
    }
    let (mut tris, mut first) = (vec![], 0);
    for (i, c) in corners.iter().enumerate() {
        if *c < 0 { tris.extend((first + 1..i).map(|k| [first, k, k + 1])); first = i + 1 }
    }
    let mut f = Faces { verts, corners, normals, uv, tris, out: vec![None; corners.len()] };
    _ = bevy_mikktspace::generate_tangents(&mut f);
    f.out.iter().map(|t| t.unwrap_or([1.0, 0.0, 0.0, 1.0]).map(|v| v as f64)).collect()
}
/// Equal values once, and which one each corner has.
fn shared<const N: usize>(all: impl Iterator<Item = [f64; N]>) -> (Vec<[f64; N]>, Vec<i32>) {
    let mut seen: HashMap<[u64; N], i32> = HashMap::new();
    let mut list = vec![];
    let places = all.map(|v| *seen.entry(v.map(f64::to_bits)).or_insert_with(|| { list.push(v); list.len() as i32 - 1 })).collect();
    (list, places)
}
/// Every edge once, as the corner where it starts, and whether light runs smoothly over it: engines
/// that compute their own normals keep the hard edges that way.
fn edges(corners: &[i32], normals: &[f64]) -> (Vec<i32>, Vec<i32>) {
    let vert = |c: usize| { let v = corners[c]; if v < 0 { !v } else { v } };
    let same = |a: usize, b: usize| (0..3).map(|k| (normals[a * 3 + k] - normals[b * 3 + k]).powi(2)).sum::<f64>() < 1e-6;
    struct Edge {
        first: i32,
        /// corners at the vertex with the smaller and the larger number
        ends: (usize, usize),
        smooth: bool,
        faces: usize,
    }
    let mut all: IndexMap<(i32, i32), Edge> = IndexMap::new();
    let mut start = 0;
    for c in 0..corners.len() {
        let next = if corners[c] < 0 { start } else { c + 1 };
        if corners[c] < 0 {
            start = c + 1;
        }
        let (a, b) = (vert(c), vert(next));
        let (key, ends) = if a <= b { ((a, b), (c, next)) } else { ((b, a), (next, c)) };
        let e = all.entry(key).or_insert(Edge { first: c as i32, ends, smooth: true, faces: 0 });
        e.smooth &= same(e.ends.0, ends.0) && same(e.ends.1, ends.1);
        e.faces += 1;
    }
    (all.values().map(|e| e.first).collect(), all.values().map(|e| (e.smooth && e.faces > 1) as i32).collect())
}
