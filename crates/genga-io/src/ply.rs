//! PLY: text and binary (both byte orders), polygons, colours, normals, UVs, point clouds.

use crate::{build::*, text, *};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Num { I8, U8, I16, U16, I32, U32, F32, F64 }
impl Num {
    fn parse(s: &str) -> Option<Num> {
        Some(match s {
            "char" | "int8" => Num::I8,
            "uchar" | "uint8" => Num::U8,
            "short" | "int16" => Num::I16,
            "ushort" | "uint16" => Num::U16,
            "int" | "int32" => Num::I32,
            "uint" | "uint32" => Num::U32,
            "float" | "float32" => Num::F32,
            "double" | "float64" => Num::F64,
            _ => return None,
        })
    }
    fn size(self) -> usize {
        match self {
            Num::I8 | Num::U8 => 1,
            Num::I16 | Num::U16 => 2,
            Num::I32 | Num::U32 | Num::F32 => 4,
            Num::F64 => 8,
        }
    }
    fn read(self, b: &[u8], big: bool) -> f64 {
        macro_rules! get {
            ($t:ty) => {{
                let a = b[..size_of::<$t>()].try_into().unwrap();
                (if big { <$t>::from_be_bytes(a) } else { <$t>::from_le_bytes(a) }) as f64
            }};
        }
        match self {
            Num::I8 => get!(i8),
            Num::U8 => get!(u8),
            Num::I16 => get!(i16),
            Num::U16 => get!(u16),
            Num::I32 => get!(i32),
            Num::U32 => get!(u32),
            Num::F32 => get!(f32),
            Num::F64 => get!(f64),
        }
    }
    /// Colours are 0..255 or 0..65535 in integer types and 0..1 in floating point.
    fn unit(self) -> f32 {
        match self {
            Num::U8 | Num::I8 => 1.0 / 255.0,
            Num::U16 | Num::I16 => 1.0 / 65535.0,
            _ => 1.0,
        }
    }
}
struct Prop {
    name: String,
    kind: Num,
    /// type of the item count, for lists
    list: Option<Num>,
}
struct Element {
    name: String,
    count: usize,
    props: Vec<Prop>,
}
/// Values of one element: numbers per scalar property, lists flattened with their ends.
#[derive(Default)]
struct Table {
    rows: usize,
    scalars: Vec<Vec<f32>>,
    lists: Vec<(Vec<u32>, Vec<f64>)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Format { Text, Little, Big }

pub fn import(path: &Path, o: &ImportOptions) -> Result<Imported> {
    let bytes = read_file(path)?;
    let mut out = Imported::default();
    let m = parse(&bytes, scale_or(o, 1.0), &mut out.warnings).map_err(|e| Error::io(path, e))?;
    add_mesh_object(&mut out.doc, &stem(path), m);
    Ok(out)
}

fn header(b: &[u8]) -> Result<(Format, Vec<Element>, usize)> {
    let bad = |m: String| Error::invalid(format!("PLY header: {m}"));
    if !b.starts_with(b"ply") {
        return Err(Error::invalid("not a PLY file"));
    }
    let (mut at, mut format, mut elements): (usize, _, Vec<Element>) = (0, None, vec![]);
    loop {
        let line = &b[at..];
        let end = line.iter().take(1 << 16).position(|c| *c == b'\n' || *c == b'\r').ok_or_else(|| bad("no \"end_header\"".into()))?;
        at += end + if line[end] == b'\r' && line.get(end + 1) == Some(&b'\n') { 2 } else { 1 };
        let text = String::from_utf8_lossy(&line[..end]).into_owned();
        let w: Vec<&str> = text.split_whitespace().collect();
        match w[..] {
            ["format", f, ..] => {
                format = Some(match f {
                    "ascii" => Format::Text,
                    "binary_little_endian" => Format::Little,
                    "binary_big_endian" => Format::Big,
                    f => return Err(bad(format!("unknown format \"{f}\""))),
                })
            }
            ["element", name, count, ..] => {
                let count = count.parse().map_err(|_| bad(format!("bad count in \"{text}\"")))?;
                elements.push(Element { name: name.into(), count, props: vec![] });
            }
            ["property", ref p @ ..] => {
                let e = elements.last_mut().ok_or_else(|| bad("a property before any element".into()))?;
                let num = |s: &str| Num::parse(s).ok_or_else(|| bad(format!("unknown type \"{s}\"")));
                match *p {
                    ["list", n, k, name, ..] => e.props.push(Prop { name: name.into(), kind: num(k)?, list: Some(num(n)?) }),
                    [k, name, ..] => e.props.push(Prop { name: name.into(), kind: num(k)?, list: None }),
                    _ => return Err(bad(format!("cannot read \"{text}\""))),
                }
            }
            ["end_header"] => break,
            _ => {}
        }
    }
    Ok((format.ok_or_else(|| bad("no \"format\" line".into()))?, elements, at))
}

/// Rows of a binary element. Missing data ends the table early.
fn binary(e: &Element, b: &[u8], big: bool) -> (Table, usize) {
    let mut t = Table { scalars: vec![vec![]; e.props.len()], lists: (0..e.props.len()).map(|_| Default::default()).collect(), ..Default::default() };
    // where each property starts when every row has lists as long as the first one
    let mut stride = 0;
    let mut layout = vec![];
    for p in &e.props {
        let n = match p.list {
            Some(k) if b.len() >= stride + k.size() => {
                let n = k.read(&b[stride..], big);
                stride += k.size();
                (n.max(0.0) as usize).min(b.len())
            }
            _ => 1,
        };
        layout.push((stride, n));
        stride = stride.saturating_add(n.saturating_mul(p.kind.size()));
    }
    let same = |r: &[u8]| e.props.iter().zip(&layout).all(|(p, (at, n))| p.list.is_none_or(|k| k.read(&r[at - k.size()..], big) == *n as f64));
    if stride > 0 && e.count > 0 && e.count.checked_mul(stride).is_some_and(|s| s <= b.len()) && b[..e.count * stride].par_chunks_exact(stride).with_min_len(4096).all(same) {
        t.rows = e.count;
        let rows = &b[..e.count * stride];
        for (i, (p, (at, n))) in e.props.iter().zip(&layout).enumerate() {
            let size = p.kind.size();
            if p.list.is_some() {
                t.lists[i].0 = (1..=e.count).map(|k| (k * n) as u32).collect();
                t.lists[i].1 = rows.par_chunks_exact(stride).with_min_len(4096).flat_map_iter(|r| (0..*n).map(move |k| p.kind.read(&r[at + k * size..], big))).collect();
            } else {
                t.scalars[i] = rows.par_chunks_exact(stride).with_min_len(4096).map(|r| p.kind.read(&r[*at..], big) as f32).collect();
            }
        }
        return (t, rows.len());
    }
    let mut at = 0;
    'rows: for _ in 0..e.count {
        // measure first, so that a cut-off row adds nothing
        let mut end = at;
        for p in &e.props {
            let n = match p.list {
                Some(k) => {
                    let Some(r) = b.get(end..end + k.size()) else { break 'rows };
                    end += k.size();
                    k.read(r, big).max(0.0) as usize
                }
                None => 1,
            };
            match n.checked_mul(p.kind.size()).and_then(|s| end.checked_add(s)) {
                Some(e) if e <= b.len() => end = e,
                _ => break 'rows,
            }
        }
        for (i, p) in e.props.iter().enumerate() {
            let size = p.kind.size();
            if let Some(k) = p.list {
                let n = k.read(&b[at..], big).max(0.0) as usize;
                at += k.size();
                let l = &mut t.lists[i];
                l.1.extend((0..n).map(|k| p.kind.read(&b[at + k * size..], big)));
                l.0.push(l.1.len() as u32);
                at += n * size;
            } else {
                t.scalars[i].push(p.kind.read(&b[at..], big) as f32);
                at += size;
            }
        }
        debug_assert_eq!(at, end);
        t.rows += 1;
        if e.props.is_empty() {
            t.rows = e.count;
            break;
        }
    }
    (t, at)
}

/// Rows of a text element, one line each.
fn ascii(e: &Element, b: &[u8]) -> (Table, usize) {
    // find the end of this element's lines
    let (mut end, mut seen) = (0, 0);
    while seen < e.count && end < b.len() {
        let n = b[end..].iter().position(|c| *c == b'\n').map_or(b.len() - end, |n| n + 1);
        seen += !b[end..end + n].trim_ascii().is_empty() as usize;
        end += n;
    }
    let fresh = || Table { scalars: vec![vec![]; e.props.len()], lists: (0..e.props.len()).map(|_| Default::default()).collect(), ..Default::default() };
    let parts: Vec<Table> = text::chunks(&b[..end], rayon::current_num_threads() * 4).into_par_iter().map(|c| {
        let mut t = fresh();
        for mut l in text::lines(c).filter(|l| !l.trim_ascii().is_empty()) {
            for (i, p) in e.props.iter().enumerate() {
                if p.list.is_some() {
                    let n = text::next_f32(&mut l).unwrap_or(0.0).max(0.0) as usize;
                    let list = &mut t.lists[i];
                    for _ in 0..n {
                        let w = text::word(&mut l);
                        if w.is_empty() {
                            break;
                        }
                        // whole numbers beyond 2^24 do not fit an f32
                        list.1.push(text::i64_of(w).map(|v| v as f64).or(text::f32_of(w).map(|v| v as f64)).unwrap_or(-1.0));
                    }
                    list.0.push(list.1.len() as u32);
                } else {
                    t.scalars[i].push(text::next_f32(&mut l).unwrap_or(0.0));
                }
            }
            t.rows += 1;
        }
        t
    }).collect();
    let mut t = fresh();
    for p in parts {
        t.rows += p.rows;
        for (a, b) in t.scalars.iter_mut().zip(p.scalars) {
            a.extend(b);
        }
        for (a, b) in t.lists.iter_mut().zip(p.lists) {
            let base = a.1.len() as u32;
            a.0.extend(b.0.iter().map(|e| e + base));
            a.1.extend(b.1);
        }
    }
    (t, end)
}

pub fn parse(b: &[u8], scale: f32, warnings: &mut Vec<String>) -> Result<Mesh> {
    let (format, elements, mut at) = header(b)?;
    let mut tables: Vec<(&Element, Table)> = vec![];
    for e in &elements {
        let (t, used) = match format {
            Format::Text => ascii(e, &b[at..]),
            f => binary(e, &b[at..], f == Format::Big),
        };
        at += used;
        let short = t.rows < e.count;
        if short {
            warnings.push(format!("the file is cut off: {} {} entries announced, {} found", e.count, e.name, t.rows));
        }
        tables.push((e, t));
        if short {
            break;
        }
    }
    let table = |n: &str| tables.iter().find(|t| t.0.name == n);
    let (ve, vt) = table("vertex").ok_or_else(|| Error::invalid("the file has no \"vertex\" element"))?;
    let column = |e: &Element, names: &[&str]| e.props.iter().position(|p| p.list.is_none() && names.contains(&&*p.name.to_lowercase()));
    let col = |names: &[&str]| column(ve, names);
    let (Some(x), Some(y), Some(z)) = (col(&["x"]), col(&["y"]), col(&["z"])) else { return Err(Error::invalid("the vertices have no x, y, z")) };
    let nv = vt.rows;
    if nv > u32::MAX as usize / 2 {
        return Err(Error::unsupported("more than 2 billion vertices"));
    }
    let s = &vt.scalars;
    let vec = |a: usize, b: usize, c: usize, i: usize| vec3(s[a][i], s[b][i], s[c][i]);
    let broken = AtomicBool::new(false);
    let positions: Vec<Vec3> = (0..nv).into_par_iter().with_min_len(4096).map(|i| {
        let p = vec(x, y, z, i) * scale;
        if p.is_finite() { p } else { broken.store(true, Relaxed); Vec3::ZERO }
    }).collect();
    if broken.into_inner() {
        warnings.push("some vertices have impossible positions and were moved to the origin".into());
    }

    let mut faces = Polygons { offsets: vec![0], corners: vec![] };
    let mut kept_rows: Vec<u32> = vec![]; // which row of the file each face is
    let mut texcoords: Option<Vec<Vec2>> = None;
    let mut dropped = 0;
    if let Some((fe, ft)) = table("face") {
        let list = |names: &[&str]| fe.props.iter().position(|p| p.list.is_some() && names.contains(&&*p.name.to_lowercase()));
        if let Some(i) = list(&["vertex_indices", "vertex_index"]) {
            let (ends, items) = &ft.lists[i];
            let uv = list(&["texcoord", "texcoords"]).map(|k| &ft.lists[k]).filter(|(e, _)| e.iter().zip(ends).all(|(a, b)| *a == b * 2));
            faces.corners = items.par_iter().with_min_len(1 << 14).map(|v| if *v >= 0.0 && *v < nv as f64 { *v as u32 } else { u32::MAX }).collect();
            faces.offsets.extend(ends);
            let good: Vec<bool> = (0..faces.len()).into_par_iter().with_min_len(4096).map(|f| !faces.is_bad(f, nv)).collect();
            dropped = good.iter().filter(|g| !**g).count();
            kept_rows = (0..faces.len() as u32).filter(|f| good[*f as usize]).collect();
            let corner_uv = |c: usize, uv: &(Vec<u32>, Vec<f64>)| vec2(uv.1[c * 2] as f32, uv.1[c * 2 + 1] as f32);
            if dropped > 0 {
                let old = std::mem::replace(&mut faces, Polygons { offsets: vec![0], corners: vec![] });
                let mut uvs = vec![];
                for f in &kept_rows {
                    let r = old.offsets[*f as usize] as usize..old.offsets[*f as usize + 1] as usize;
                    faces.corners.extend_from_slice(&old.corners[r.clone()]);
                    faces.offsets.push(faces.corners.len() as u32);
                    uvs.extend(uv.iter().flat_map(|u| r.clone().map(|c| corner_uv(c, u))));
                }
                texcoords = uv.map(|_| uvs);
            } else {
                texcoords = uv.map(|u| (0..faces.corners.len()).map(|c| corner_uv(c, u)).collect());
            }
        }
    } else if let Some((_, t)) = table("tristrips") {
        // long strips with -1 between them
        for items in t.lists.iter().map(|l| &l.1) {
            let (mut a, mut b, mut odd) = (-1.0, -1.0, false);
            for &c in items {
                if c < 0.0 {
                    (a, b, odd) = (-1.0, -1.0, false);
                    continue;
                }
                if a >= 0.0 {
                    let t = if odd { [b, a, c] } else { [a, b, c] };
                    if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && t.iter().all(|v| *v < nv as f64) {
                        faces.corners.extend(t.map(|v| v as u32));
                        faces.offsets.push(faces.corners.len() as u32);
                    }
                    odd = !odd;
                }
                (a, b) = (b, c);
            }
        }
    }
    if dropped > 0 {
        warnings.push(format!("{dropped} faces were left out: they use a vertex twice, have fewer than 3 corners or refer to vertices that do not exist"));
    }
    let mut lines = vec![];
    if let Some((e, t)) = table("edge") {
        if let (Some(a), Some(b)) = (column(e, &["vertex1"]), column(e, &["vertex2"])) {
            lines = (0..t.rows).map(|i| [t.scalars[a][i] as u32, t.scalars[b][i] as u32]).filter(|e| e[0] != e[1] && e.iter().all(|v| (*v as usize) < nv)).collect();
        }
    }
    let mut m = mesh(positions, faces, &lines);

    let mut taken = vec![x, y, z];
    let uvs = [(["u", "s", "texture_u"], ["v", "t", "texture_v"])].iter().find_map(|(a, b)| Some((col(a)?, col(b)?)));
    if let Some((u, v)) = uvs {
        taken.extend([u, v]);
        if texcoords.is_none() && m.face_count() > 0 {
            texcoords = Some(m.corner_verts.par_iter().with_min_len(4096).map(|i| vec2(s[u][*i as usize], s[v][*i as usize])).collect());
        }
    }
    if let Some(t) = texcoords {
        m.uv_maps.push(UvMap { name: "UVMap".into(), data: t.into() });
    }
    // integer colours are sRGB like picture files
    let rgba = |e: &Element, t: &Table| -> Option<(Vec<usize>, Vec<[f32; 4]>)> {
        let c: Vec<usize> = [["red", "r", "diffuse_red"], ["green", "g", "diffuse_green"], ["blue", "b", "diffuse_blue"]].iter().map(|n| column(e, n)).collect::<Option<_>>()?;
        let a = column(e, &["alpha", "a"]);
        let unit = e.props[c[0]].kind.unit();
        let get = |i: usize| {
            let q = [0, 1, 2].map(|k| { let v = t.scalars[c[k]][i] * unit; if unit < 1.0 { color::srgb_to_linear(v) } else { v } });
            [q[0], q[1], q[2], a.map_or(1.0, |a| t.scalars[a][i] * e.props[a].kind.unit())]
        };
        Some((c.iter().copied().chain(a).collect(), (0..t.rows).into_par_iter().with_min_len(4096).map(get).collect()))
    };
    if let Some((used, data)) = rgba(ve, vt) {
        taken.extend(used);
        m.colors.push(ColorAttribute { name: "Color".into(), domain: Domain::Point, data: data.into() });
    } else if let (Some(r), Some(g), Some(b)) = (col(&["f_dc_0"]), col(&["f_dc_1"]), col(&["f_dc_2"])) {
        warnings.push("this looks like a Gaussian splat; its points and base colours were imported, not the splats".into());
        let f = |v: f32| color::srgb_to_linear((0.5 + 0.2820948 * v).clamp(0.0, 1.0));
        m.colors.push(ColorAttribute { name: "Color".into(), domain: Domain::Point, data: (0..nv).map(|i| [f(s[r][i]), f(s[g][i]), f(s[b][i]), 1.0]).collect::<Vec<_>>().into() });
        taken = (0..ve.props.len()).collect();
    }
    if let Some((_, data)) = table("face").filter(|_| m.colors.is_empty()).and_then(|(e, t)| rgba(e, t)) {
        let mut c = Vec::with_capacity(m.corner_count());
        for (f, row) in kept_rows.iter().enumerate() {
            c.extend(std::iter::repeat_n(data[*row as usize], m.face_range(f).len()));
        }
        m.colors.push(ColorAttribute { name: "Color".into(), domain: Domain::Corner, data: c.into() });
    }
    if let (Some(a), Some(b), Some(c)) = (col(&["nx", "normal_x"]), col(&["ny", "normal_y"]), col(&["nz", "normal_z"])) {
        taken.extend([a, b, c]);
        let fnrm = m.face_normals();
        let mut n = Vec::with_capacity(m.corner_count());
        for f in 0..m.face_count() {
            n.extend(m.face_verts(f).iter().map(|v| vec(a, b, c, *v as usize).normalize_or(fnrm[f])));
        }
        set_normals(&mut m, n);
    }
    // whatever else is stored per vertex: confidence, quality, temperature...
    for (i, p) in ve.props.iter().enumerate().filter(|(i, p)| p.list.is_none() && !taken.contains(i)).take(32) {
        m.attributes.push(Attribute { name: p.name.clone(), domain: Domain::Point, data: AttributeData::Float(s[i].clone().into()) });
    }
    Ok(m)
}
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Binary PLY: everything in one mesh, in the world, with normals, UVs and colours.
pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let mut warnings = vec![];
    let meshes = world_meshes(doc, o, &mut warnings)?;
    let has_uv = meshes.iter().any(|p| !p.mesh.uv_maps.is_empty());
    let has_color = meshes.iter().any(|p| !p.mesh.colors.is_empty());
    // flat things need none, and without them neighbours share their vertices
    let has_normal = meshes.iter().any(|p| !p.mesh.corner_normals.is_empty() || p.mesh.face_smooth.iter().any(|s| *s != 0));
    if meshes.iter().any(|p| p.materials.iter().any(|m| m.is_some())) {
        warnings.push("PLY holds no materials; only shape, normals, UVs and vertex colours were written".into());
    }
    let long = meshes.par_iter().any(|p| (0..p.mesh.face_count()).any(|f| p.mesh.face_range(f).len() > 255));
    let row = 12 + 12 * has_normal as usize + 8 * has_uv as usize + 4 * has_color as usize;

    struct Part {
        verts: Vec<Vec<u8>>,
        /// file vertex per corner, then the number of file vertices
        numbers: Vec<u32>,
        count: usize,
        edges: Vec<[u32; 2]>,
    }
    let parts: Vec<Part> = meshes.par_iter().map(|p| {
        let m = &p.mesh;
        let normals = if has_normal { corner_normals(m) } else { vec![] };
        let uv = m.uv_maps.get(m.active_uv).filter(|u| u.data.len() == m.corner_count());
        let color = m.colors.get(m.active_color).filter(|c| !c.data.is_empty());
        let byte = |c: [f32; 4]| {
            let rgb = color::linear_to_srgb8([c[0], c[1], c[2]]);
            [rgb[0], rgb[1], rgb[2], (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8]
        };
        let paint: Vec<[u8; 4]> = color.map_or(vec![], |c| c.data.par_iter().map(|c| byte(*c)).collect());
        let on_corner = color.is_some_and(|c| c.domain == Domain::Corner);
        // a file vertex per different (vertex, normal, uv, colour)
        let same = |a: usize, b: usize| (!has_normal || normals[a] == normals[b]) && uv.is_none_or(|u| u.data[a] == u.data[b]) && (!on_corner || paint[a] == paint[b]);
        let (first, numbers) = split_corners(m, &same);
        let mut used = vec![u32::MAX; m.vert_count()];
        first.iter().enumerate().rev().for_each(|(i, c)| used[m.corner_verts[*c as usize] as usize] = i as u32);
        let lonely: Vec<u32> = (0..m.vert_count() as u32).filter(|v| used[*v as usize] == u32::MAX).collect();
        lonely.iter().enumerate().for_each(|(i, v)| used[*v as usize] = (first.len() + i) as u32);
        let put = |out: &mut Vec<u8>, v: usize, c: Option<usize>| {
            out.extend_from_slice(bytemuck::bytes_of(&m.positions[v]));
            if has_normal {
                out.extend_from_slice(bytemuck::bytes_of(&c.map_or(Vec3::Z, |c| normals[c])));
            }
            if has_uv {
                out.extend_from_slice(bytemuck::bytes_of(&uv.zip(c).map_or(Vec2::ZERO, |(u, c)| u.data[c])));
            }
            if has_color {
                let k = if on_corner { c.map(|c| paint[c]) } else { paint.get(v).copied() };
                out.extend_from_slice(&k.unwrap_or([255; 4]));
            }
        };
        let mut verts: Vec<Vec<u8>> = first.par_chunks(1 << 15).map(|c| {
            let mut out = Vec::with_capacity(c.len() * row);
            c.iter().for_each(|c| put(&mut out, m.corner_verts[*c as usize] as usize, Some(*c as usize)));
            out
        }).collect();
        verts.push(lonely.iter().fold(vec![], |mut out, v| { put(&mut out, *v as usize, None); out }));
        let mut held = vec![false; m.edge_count()];
        m.corner_edges.iter().for_each(|e| held[*e as usize] = true);
        let edges = m.edges.iter().zip(&held).filter(|e| !e.1).map(|(e, _)| e.map(|v| used[v as usize])).collect();
        Part { verts, numbers, count: first.len() + lonely.len(), edges }
    }).collect();

    let count: usize = parts.iter().map(|p| p.count).sum();
    if count > i32::MAX as usize {
        return Err(Error::unsupported("a PLY file with more than two billion vertices"));
    }
    let faces: usize = meshes.iter().map(|p| p.mesh.face_count()).sum();
    let edges: usize = parts.iter().map(|p| p.edges.len()).sum();
    let mut head = format!("ply\nformat binary_little_endian 1.0\ncomment written by Genga\nelement vertex {count}\nproperty float x\nproperty float y\nproperty float z\n");
    for (on, text) in [(has_normal, "property float nx\nproperty float ny\nproperty float nz\n"), (has_uv, "property float s\nproperty float t\n"), (has_color, "property uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar alpha\n")] {
        if on {
            head += text;
        }
    }
    head += &format!("element face {faces}\nproperty list {} int vertex_indices\n", if long { "int" } else { "uchar" });
    if edges > 0 {
        head += &format!("element edge {edges}\nproperty int vertex1\nproperty int vertex2\n");
    }
    let mut out = vec![(head + "end_header\n").into_bytes()];
    let (mut base, mut loose) = (0u32, vec![]);
    let mut tail = vec![];
    for (p, m) in parts.into_iter().zip(&meshes) {
        let m = &m.mesh;
        out.extend(p.verts);
        let all: Vec<u32> = (0..m.face_count() as u32).collect();
        tail.extend(all.par_chunks(1 << 15).map(|c| {
            let mut out = Vec::with_capacity(c.len() * 17);
            for f in c {
                let r = m.face_range(*f as usize);
                if long { out.extend((r.len() as i32).to_le_bytes()) } else { out.push(r.len() as u8) }
                p.numbers[r].iter().for_each(|i| out.extend((i + base).to_le_bytes()));
            }
            out
        }).collect::<Vec<_>>());
        p.edges.iter().flatten().for_each(|v| loose.extend((v + base).to_le_bytes()));
        base += p.count as u32;
    }
    out.extend(tail);
    out.push(loose);
    write_pieces(path, &out)?;
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn there_and_back() {
        let dir = std::env::temp_dir().join(format!("genga-ply-{}", std::process::id()));
        let path = dir.join("a.ply");
        // a polygon with 300 corners, a loose edge, a cube with colours per corner
        let ring: Vec<Vec3> = (0..300).map(|i| { let a = i as f32 / 300.0 * std::f32::consts::TAU; vec3(a.cos(), a.sin(), 1.0) }).chain([vec3(5.0, 0.0, 0.0), vec3(6.0, 0.0, 0.0)]).collect();
        let disc = mesh(ring, Polygons { offsets: vec![0, 300], corners: (0..300).collect() }, &[[300, 301]]);
        let mut cube = Primitive::Cube { size: 2.0 }.build();
        cube.touch();
        cube.colors = vec![ColorAttribute { name: "Color".into(), domain: Domain::Corner, data: (0..24).map(|i| [i as f32 / 24.0, 0.5, 0.25, 1.0]).collect() }];
        let mut doc = Doc::empty();
        for (n, m) in [("Disc", disc.clone()), ("Cube", cube.clone())] {
            let d = doc.add_mesh(n, m);
            doc.add_object(n, Object::new(ObjectData::Mesh(d)));
        }
        export(&path, &doc, &ExportOptions::default()).unwrap();
        let r = crate::import(&path, &ImportOptions::default()).unwrap();
        let m = r.doc.meshes.values().next().unwrap();
        m.validate().unwrap();
        assert_eq!((m.face_count(), m.corner_count()), (7, 324));
        let used: std::collections::HashSet<u32> = m.corner_edges.iter().copied().collect();
        assert_eq!(m.edge_count() - used.len(), 1);
        for (c, v) in cube.corner_verts.iter().enumerate() {
            let k = m.corner_verts[300 + c] as usize;
            assert_eq!(m.positions[k], cube.positions[*v as usize]);
            let (a, b) = (m.colors[0].data[if m.colors[0].domain == Domain::Corner { 300 + c } else { k }], cube.colors[0].data[c]);
            assert!(Vec4::from(a).abs_diff_eq(Vec4::from(b), 0.01), "{a:?} {b:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    const TEXT: &str = "ply\nformat ascii 1.0\ncomment hi\nelement vertex 5\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty float quality\nelement face 2\nproperty list uchar int vertex_indices\nend_header\n0 0 0 255 0 0 0.5\n1 0 0 0 255 0 1\n1 1 0 0 0 255 2\n0 1 0 255 255 255 3\n0.5 0.5 1 0 0 0 4\n4 0 1 2 3\n3 0 1 4\n";
    #[test]
    fn text_with_colours_and_quads() {
        let mut w = vec![];
        let m = parse(TEXT.as_bytes(), 1.0, &mut w).unwrap();
        m.validate().unwrap();
        assert_eq!((m.vert_count(), m.face_count(), m.corner_count()), (5, 2, 7));
        assert_eq!(m.colors[0].data[1], [0.0, 1.0, 0.0, 1.0]);
        assert!(matches!(&m.attributes[0].data, AttributeData::Float(q) if q[4] == 4.0));
        assert!(w.is_empty(), "{w:?}");
    }
    #[test]
    fn both_byte_orders() {
        for big in [false, true] {
            let mut b = format!("ply\r\nformat binary_{}_endian 1.0\r\nelement vertex 4\r\nproperty double x\r\nproperty short y\r\nproperty float z\r\nelement face 2\r\nproperty uchar tag\r\nproperty list ushort uint vertex_index\r\nend_header\r\n", if big { "big" } else { "little" }).into_bytes();
            macro_rules! put { ($v:expr) => { if big { b.extend($v.to_be_bytes()) } else { b.extend($v.to_le_bytes()) } }; }
            for (x, y, z) in [(0.0f64, 0i16, 0.0f32), (1.5, 0, 0.0), (1.5, 2, 0.0), (0.0, 2, -1.0)] {
                put!(x);
                put!(y);
                put!(z);
            }
            // different sizes: no fixed stride
            for f in [&[0u32, 1, 2][..], &[0, 1, 2, 3]] {
                b.push(7);
                put!((f.len() as u16));
                f.iter().for_each(|i| put!(*i));
            }
            let mut w = vec![];
            let m = parse(&b, 2.0, &mut w).unwrap();
            m.validate().unwrap();
            assert_eq!((m.face_count(), m.corner_count(), m.positions[3]), (2, 7, vec3(0.0, 4.0, -2.0)));
            // cut anywhere: no crash
            for n in 0..b.len() {
                if let Ok(m) = parse(&b[..n], 1.0, &mut w) {
                    m.validate().unwrap();
                }
            }
        }
    }
}
