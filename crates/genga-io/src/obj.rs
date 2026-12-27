//! Wavefront OBJ with MTL materials. Read in parallel: the text is cut into pieces at line ends,
//! every piece is parsed on its own, and references are resolved afterwards.

use crate::{build::*, nodes::*, text::*, *};
use rayon::prelude::*;
use std::collections::HashMap;

/// Y up, -Z front -> Z up, -Y front
fn to_genga(p: Vec3) -> Vec3 {
    vec3(p.x, -p.z, p.y)
}
fn from_genga(p: Vec3) -> Vec3 {
    vec3(p.x, p.z, -p.y)
}

const NONE: u32 = u32::MAX;
const RELATIVE: u32 = 0x8000_0000;
const BIAS: i64 = 0x4000_0000;

#[derive(Default)]
struct Piece<'a> {
    v: Vec<Vec3>,
    /// sRGB; empty, or one per vertex
    colors: Vec<[f32; 3]>,
    vt: Vec<Vec2>,
    vn: Vec<Vec3>,
    /// number of corners up to the end of each face
    ends: Vec<u32>,
    /// vertex, uv, normal
    corners: Vec<[u32; 3]>,
    lines: Vec<(u32, [u32; 2])>,
    /// (faces read before it, what changes)
    events: Vec<(u32, Event<'a>)>,
    bad_lines: usize,
    curves: usize,
}
#[derive(Clone, Copy)]
enum Event<'a> {
    Object(&'a [u8]),
    Group(&'a [u8]),
    Material(&'a [u8]),
    Library(&'a [u8]),
    Smooth(u32),
}

/// OBJ counts from 1; negative numbers count back from the latest element. Those can only be
/// resolved when it is known how many elements earlier pieces have.
fn encode(w: &[u8], seen: usize) -> u32 {
    match i64_of(w) {
        Some(i) if i > 0 => (i - 1).min(RELATIVE as i64 - 1) as u32,
        Some(i) if i < 0 => RELATIVE + (seen as i64 + i + BIAS).clamp(0, RELATIVE as i64 - 2) as u32,
        _ => NONE,
    }
}
fn resolve(i: u32, base: usize) -> u32 {
    if i < RELATIVE || i == NONE { i } else { (base as i64 + (i - RELATIVE) as i64 - BIAS).try_into().unwrap_or(NONE) }
}

fn parse_piece(b: &[u8]) -> Piece<'_> {
    let mut p = Piece::default();
    let mut points: Vec<u32> = vec![];
    for line in lines(b) {
        let mut l = line;
        match word(&mut l) {
            b"v" => {
                let c = [(); 3].map(|_| next_f32(&mut l));
                p.bad_lines += c.contains(&None) as usize;
                p.v.push(Vec3::from(c.map(|x| x.unwrap_or(0.0))));
                // three more numbers are a colour; one more is a weight, which nothing uses
                if let (Some(r), Some(g), Some(b)) = (next_f32(&mut l), next_f32(&mut l), next_f32(&mut l)) {
                    p.colors.resize(p.v.len() - 1, NO_COLOR);
                    p.colors.push([r, g, b]);
                }
            }
            b"vt" => p.vt.push(vec2(next_f32(&mut l).unwrap_or(0.0), next_f32(&mut l).unwrap_or(0.0))),
            b"vn" => {
                let c = [(); 3].map(|_| next_f32(&mut l).unwrap_or(0.0));
                p.vn.push(Vec3::from(c));
            }
            b"f" | b"fo" => {
                loop {
                    let w = word(&mut l);
                    if w.is_empty() || w[0] == b'#' {
                        break;
                    }
                    let mut s = w.split(|c| *c == b'/');
                    let mut at = |n: usize| s.next().map_or(NONE, |t| encode(t, n));
                    p.corners.push([at(p.v.len()), at(p.vt.len()), at(p.vn.len())]);
                }
                p.ends.push(p.corners.len() as u32);
            }
            b"l" => {
                points.clear();
                while let w @ [_, ..] = word(&mut l) {
                    points.push(encode(w.split(|c| *c == b'/').next().unwrap_or(w), p.v.len()));
                }
                p.lines.extend(points.windows(2).map(|w| (p.ends.len() as u32, [w[0], w[1]])));
            }
            b"o" => p.events.push((p.ends.len() as u32, Event::Object(l))),
            b"g" => p.events.push((p.ends.len() as u32, Event::Group(l))),
            b"usemtl" => p.events.push((p.ends.len() as u32, Event::Material(l))),
            b"mtllib" => p.events.push((p.ends.len() as u32, Event::Library(l))),
            b"s" => {
                let g = match word(&mut l) {
                    b"off" => 0,
                    w => i64_of(w).map_or(1, |i| i.clamp(0, u32::MAX as i64) as u32),
                };
                p.events.push((p.ends.len() as u32, Event::Smooth(g)));
            }
            b"curv" | b"curv2" | b"surf" => p.curves += 1,
            _ => {}
        }
    }
    if !p.colors.is_empty() {
        p.colors.resize(p.v.len(), NO_COLOR);
    }
    p
}

/// A stretch of faces of one piece that share everything.
struct Run {
    piece: usize,
    faces: std::ops::Range<usize>,
    object: usize,
    group: usize,
    material: usize,
    smooth: u32,
}

/// A vertex line without a colour.
const NO_COLOR: [f32; 3] = [f32::NAN; 3];

pub fn import(path: &Path, o: &ImportOptions) -> Result<Imported> {
    let mut bytes = read_file(path)?;
    // "\" at the end of a line continues it
    for i in memchr_all(&bytes, b'\\') {
        let end = if bytes.get(i + 1) == Some(&b'\r') { i + 2 } else { i + 1 };
        if bytes.get(end) == Some(&b'\n') {
            bytes[i..=end].fill(b' ');
        }
    }
    let mut out = Imported::default();
    let pieces: Vec<Piece> = chunks(&bytes, rayon::current_num_threads() * 4).into_par_iter().map(parse_piece).collect();
    if pieces.iter().all(|p| p.v.is_empty()) {
        return Err(Error::io(path, "no vertices in it; is this an OBJ file?"));
    }
    if pieces.iter().map(|p| p.corners.len().max(p.v.len())).sum::<usize>() > RELATIVE as usize - 2 {
        return Err(Error::io(path, "more than 2 billion corners"));
    }
    let count = |f: fn(&Piece) -> usize| pieces.iter().map(f).sum::<usize>();
    let bad = count(|p| p.bad_lines);
    if bad > 0 {
        out.warnings.push(format!("{bad} vertex lines could not be read"));
    }
    if count(|p| p.curves) > 0 {
        out.warnings.push("curves and surfaces (curv, surf) are not supported and were left out".into());
    }

    // names and settings in file order
    let mut names: [IndexSet<String>; 3] = Default::default(); // objects, groups, materials
    let has_objects = pieces.iter().flat_map(|p| &p.events).any(|e| matches!(e.1, Event::Object(_)));
    let (mut object, mut group, mut material, mut smooth) = (NONE as usize, NONE as usize, NONE as usize, 0);
    let (mut runs, mut libraries): (Vec<Run>, IndexSet<String>) = Default::default();
    for (piece, p) in pieces.iter().enumerate() {
        let mut from = 0;
        for (at, e) in p.events.iter().map(|(a, e)| (*a as usize, Some(*e))).chain([(p.ends.len(), None)]) {
            if at > from {
                runs.push(Run { piece, faces: from..at, object, group, material, smooth });
                from = at;
            }
            match e {
                Some(Event::Object(n)) => (object, smooth) = (names[0].insert_full(name(n)).0, 0),
                Some(Event::Group(n)) => group = names[1].insert_full(name(n)).0,
                Some(Event::Material(n)) => material = names[2].insert_full(name(n)).0,
                Some(Event::Smooth(g)) => smooth = g,
                Some(Event::Library(n)) => drop(libraries.insert(name(n))),
                None => {}
            }
        }
    }
    // files without "o" often use groups as objects
    let by_group = !has_objects && (2..=2000).contains(&names[1].len());
    let mut parts: IndexMap<usize, Vec<&Run>> = IndexMap::new();
    for r in &runs {
        parts.entry(if by_group { r.group } else { r.object }).or_default().push(r);
    }

    let scale = scale_or(o, 1.0);
    let bases: Vec<[usize; 3]> = pieces.iter().scan([0; 3], |s, p| {
        let b = *s;
        *s = [s[0] + p.v.len(), s[1] + p.vt.len(), s[2] + p.vn.len()];
        Some(b)
    }).collect();
    let v: Vec<Vec3> = pieces.par_iter().flat_map_iter(|p| p.v.iter().map(|v| if v.is_finite() { to_genga(*v) * scale } else { Vec3::ZERO })).collect();
    let vt: Vec<Vec2> = pieces.par_iter().flat_map_iter(|p| p.vt.iter().copied()).collect();
    let vn: Vec<Vec3> = pieces.par_iter().flat_map_iter(|p| p.vn.iter().map(|v| to_genga(*v).normalize_or_zero())).collect();
    let colors: Vec<[f32; 4]> = if pieces.iter().all(|p| p.colors.is_empty()) {
        vec![]
    } else {
        pieces.par_iter().flat_map_iter(|p| (0..p.v.len()).map(|i| {
            let c = p.colors.get(i).copied().unwrap_or(NO_COLOR).map(|x| color::srgb_to_linear(x.clamp(0.0, 1.0)));
            [c[0], c[1], c[2], 1.0]
        })).collect()
    };

    let mut lines: Vec<[u32; 2]> = pieces.iter().zip(&bases).flat_map(|(p, b)| p.lines.iter().map(|l| l.1.map(|i| resolve(i, b[0])))).collect();
    lines.retain(|l| l[0] != l[1] && l.iter().all(|i| (*i as usize) < v.len()));
    if parts.is_empty() {
        // no faces: a point cloud or a wire
        parts.insert(NONE as usize, vec![]);
    }
    let whole = parts.len() == 1;
    let first_part = *parts.keys().next().unwrap();
    let all = Source { pieces: &pieces, bases: &bases, v: &v, vt: &vt, vn: &vn, colors: &colors, groups: &names[1], by_group };
    let built: Vec<(usize, Mesh, Vec<usize>, usize)> = parts.into_par_iter().map(|(id, runs)| {
        let (m, slots, dropped) = all.build(&runs, whole, if id == first_part { &lines } else { &[] });
        (id, m, slots, dropped)
    }).collect();

    let library = materials(path, &libraries, &mut out);
    let base = stem(path);
    let mut dropped = 0;
    for (id, mut m, slots, bad) in built {
        dropped += bad;
        for s in slots {
            m.materials.push(names[2].get_index(s).map(|n| {
                if !out.doc.materials.contains_key(n) {
                    let mat = library.get(n).map(|d| build_material(d, n, path, &mut out));
                    if mat.is_none() {
                        out.warnings.push(format!("material \"{n}\" is not described in any .mtl file; a plain one was made"));
                    }
                    out.doc.materials.insert(n.clone(), Arc::new(mat.unwrap_or_default()));
                }
                n.clone()
            }));
        }
        if m.vert_count() > 0 {
            let n = names[by_group as usize].get_index(id).filter(|n| !n.is_empty()).unwrap_or(&base);
            add_mesh_object(&mut out.doc, n, m);
        }
    }
    if dropped > 0 {
        out.warnings.push(format!("{dropped} faces were left out: they use a vertex twice, have fewer than 3 corners or refer to vertices that do not exist"));
    }
    Ok(out)
}
fn memchr_all(b: &[u8], c: u8) -> Vec<usize> {
    b.par_chunks(1 << 20).enumerate().flat_map_iter(|(k, p)| p.iter().enumerate().filter(move |x| *x.1 == c).map(move |x| k * (1 << 20) + x.0)).collect()
}

struct Source<'a> {
    pieces: &'a [Piece<'a>],
    bases: &'a [[usize; 3]],
    v: &'a [Vec3],
    vt: &'a [Vec2],
    vn: &'a [Vec3],
    colors: &'a [[f32; 4]],
    groups: &'a IndexSet<String>,
    by_group: bool,
}
impl Source<'_> {
    /// One mesh, the material number of each slot, and how many faces were unusable.
    fn build(&self, runs: &[&Run], whole: bool, lines: &[[u32; 2]]) -> (Mesh, Vec<usize>, usize) {
        let total: usize = runs.iter().map(|r| r.faces.len()).sum();
        let mut slots: IndexSet<usize> = IndexSet::new();
        let (mut face_slot, mut face_smooth, mut face_group) = (Vec::with_capacity(total), Vec::with_capacity(total), Vec::with_capacity(total));
        let mut faces = Polygons { offsets: Vec::with_capacity(total + 1), corners: vec![] };
        faces.offsets.push(0);
        // copy the runs, resolving relative numbers; [v, vt, vn] of every corner
        let mut corners: Vec<[u32; 3]> = Vec::with_capacity(runs.iter().map(|r| self.corner_range(r).len()).sum());
        for r in runs {
            let (p, base) = (&self.pieces[r.piece], self.bases[r.piece]);
            let range = self.corner_range(r);
            let shift = corners.len() as u32;
            faces.offsets.extend(p.ends[r.faces.clone()].iter().map(|e| e - range.start as u32 + shift));
            corners.par_extend(p.corners[range].par_iter().with_min_len(1 << 14).map(|c| [resolve(c[0], base[0]), resolve(c[1], base[1]), resolve(c[2], base[2])]));
            let slot = slots.insert_full(r.material).0 as u32;
            face_slot.resize(faces.len(), slot);
            face_smooth.resize(faces.len(), r.smooth);
            face_group.resize(faces.len(), r.group);
        }
        faces.corners = corners.par_iter().with_min_len(1 << 14).map(|c| c[0]).collect();
        // leave out what a mesh cannot hold
        let good: Vec<bool> = (0..faces.len()).into_par_iter().with_min_len(4096).map(|f| !faces.is_bad(f, self.v.len())).collect();
        let dropped = good.iter().filter(|g| !**g).count();
        if dropped > 0 {
            let old = std::mem::take(&mut faces);
            faces.offsets.push(0);
            let mut kept = vec![];
            for f in (0..old.len()).filter(|f| good[*f]) {
                let r = old.offsets[f] as usize..old.offsets[f + 1] as usize;
                faces.corners.extend_from_slice(&old.corners[r.clone()]);
                kept.extend_from_slice(&corners[r]);
                faces.offsets.push(faces.corners.len() as u32);
            }
            corners = kept;
            fn keep<T>(v: &mut Vec<T>, good: &[bool]) {
                let mut g = good.iter();
                v.retain(|_| *g.next().unwrap());
            }
            keep(&mut face_slot, &good);
            keep(&mut face_smooth, &good);
            keep(&mut face_group, &good);
        }
        // vertices of this object only
        let mut lines = lines.to_vec();
        let used: Vec<u32> = if whole {
            (0..self.v.len() as u32).collect()
        } else {
            let mut u: Vec<u32> = faces.corners.iter().chain(lines.as_flattened()).copied().collect();
            u.par_sort_unstable();
            u.dedup();
            let at = |i: u32| u.binary_search(&i).unwrap_or(0) as u32;
            faces.corners.par_iter_mut().with_min_len(4096).for_each(|c| *c = at(*c));
            lines.as_flattened_mut().iter_mut().for_each(|c| *c = at(*c));
            u
        };
        let face_count = faces.len();
        let offsets = faces.offsets.clone();
        let mut m = mesh(used.par_iter().with_min_len(1 << 14).map(|i| self.v[*i as usize]).collect(), faces, &lines);
        // some objects of a file may have colours and others not
        if !self.colors.is_empty() && used.iter().any(|i| !self.colors[*i as usize][0].is_nan()) {
            let color = |i: &u32| Some(self.colors[*i as usize]).filter(|c| !c[0].is_nan()).unwrap_or([1.0; 4]);
            m.colors.push(ColorAttribute { name: "Color".into(), domain: Domain::Point, data: used.iter().map(color).collect::<Vec<_>>().into() });
        }
        if corners.par_iter().any(|c| (c[1] as usize) < self.vt.len()) {
            let data: Vec<Vec2> = corners.par_iter().with_min_len(4096).map(|c| self.vt.get(c[1] as usize).copied().unwrap_or(Vec2::ZERO)).collect();
            m.uv_maps.push(UvMap { name: "UVMap".into(), data: data.into() });
        }
        if slots.len() > 1 {
            m.face_material = face_slot.into();
        }
        if face_smooth.iter().any(|s| *s != 0) {
            m.face_smooth = face_smooth.iter().map(|s| (*s != 0) as u8).collect();
            sharpen_between_groups(&mut m, &face_smooth);
        }
        if corners.par_iter().any(|c| (c[2] as usize) < self.vn.len()) {
            let fnrm = m.face_normals();
            let mut n = Vec::with_capacity(corners.len());
            for f in 0..face_count {
                for c in &corners[offsets[f] as usize..offsets[f + 1] as usize] {
                    n.push(self.vn.get(c[2] as usize).copied().filter(|v| *v != Vec3::ZERO).unwrap_or(fnrm[f]));
                }
            }
            set_normals(&mut m, n);
        }
        if !self.by_group {
            self.vertex_groups(&mut m, &face_group);
        }
        (m, slots.into_iter().collect(), dropped)
    }
    fn corner_range(&self, r: &Run) -> std::ops::Range<usize> {
        let e = &self.pieces[r.piece].ends;
        (if r.faces.start == 0 { 0 } else { e[r.faces.start - 1] as usize })..e[r.faces.end - 1] as usize
    }
    /// "g" inside an object: a vertex group per name.
    fn vertex_groups(&self, m: &mut Mesh, face_group: &[usize]) {
        let ids: IndexSet<usize> = face_group.iter().copied().filter(|g| self.groups.get_index(*g).is_some_and(|n| !n.is_empty() && n != "default" && n != "(null)")).collect();
        if ids.len() < 2 || ids.len() > 256 {
            return;
        }
        let mut rows: Vec<Vec<VertWeight>> = vec![vec![]; m.vert_count()];
        for f in 0..m.face_count() {
            let Some(g) = ids.get_index_of(&face_group[f]) else { continue };
            for v in m.face_verts(f) {
                let r = &mut rows[*v as usize];
                if !r.iter().any(|w| w.group == g as u32) {
                    r.push(VertWeight { group: g as u32, weight: 1.0 });
                }
            }
        }
        m.vertex_groups = ids.iter().map(|g| self.groups[*g].clone()).collect();
        m.deform = Deform::from_rows(&rows);
    }
}
/// Faces of different smoothing groups do not blend.
fn sharpen_between_groups(m: &mut Mesh, group: &[u32]) {
    let mut first = vec![0u32; m.edge_count()];
    let mut sharp = vec![0u8; m.edge_count()];
    for f in 0..m.face_count() {
        for c in m.face_range(f) {
            let e = m.corner_edges[c] as usize;
            if first[e] == 0 {
                first[e] = group[f];
            } else if first[e] != group[f] {
                sharp[e] = 1;
            }
        }
    }
    if sharp.contains(&1) {
        m.edge_sharp = sharp.into();
    }
}

// ---------------------------------------------------------------- MTL

#[derive(Clone, Debug, Default)]
struct Mtl {
    /// keyword (lower case) -> numbers
    values: HashMap<String, Vec<f32>>,
    /// keyword (lower case) -> file, options
    maps: HashMap<String, (String, MapOptions)>,
}
#[derive(Clone, Debug)]
struct MapOptions {
    offset: [f32; 2],
    scale: [f32; 2],
    bump: f32,
    clamp: bool,
}

fn materials(path: &Path, libraries: &IndexSet<String>, out: &mut Imported) -> HashMap<String, Mtl> {
    let mut all = HashMap::new();
    let mut read = |n: &str| read_sibling(path, n, false).map(|b| parse_mtl(&b, &mut all));
    for l in libraries {
        // several names on one line, or one name with spaces
        if let Err(e) = read(l) {
            if !l.contains(' ') || l.split_whitespace().filter(|n| read(n).is_ok()).count() == 0 {
                out.warnings.push(e.to_string());
            }
        }
    }
    if libraries.is_empty() {
        let _ = read(&format!("{}.mtl", stem(path)));
    }
    all
}
fn parse_mtl(b: &[u8], all: &mut HashMap<String, Mtl>) {
    let mut now: Option<String> = None;
    for line in lines(b) {
        let mut l = line;
        let key = String::from_utf8_lossy(word(&mut l)).to_lowercase();
        if key == "newmtl" {
            let n = name(l);
            all.insert(n.clone(), Mtl::default());
            now = Some(n);
            continue;
        }
        let Some(m) = now.as_ref().and_then(|n| all.get_mut(n)) else { continue };
        if key.starts_with("map_") || matches!(&*key, "bump" | "norm" | "refl" | "disp" | "decal") {
            let mut op = MapOptions { offset: [0.0; 2], scale: [1.0; 2], bump: 1.0, clamp: false };
            loop {
                let mut rest = l;
                let w = word(&mut rest);
                let mut numbers = |n: usize| -> Vec<f32> {
                    // -o and -s take one to three numbers
                    (0..n).map_while(|_| {
                        let mut t = rest;
                        let v = next_f32(&mut t);
                        if v.is_some() {
                            rest = t;
                        }
                        v
                    }).collect()
                };
                match w {
                    b"-o" => { let v = numbers(3); op.offset = [v.first().copied().unwrap_or(0.0), v.get(1).copied().unwrap_or(0.0)] }
                    b"-s" => { let v = numbers(3); op.scale = [v.first().copied().unwrap_or(1.0), v.get(1).copied().unwrap_or(1.0)] }
                    b"-t" => drop(numbers(3)),
                    b"-mm" => drop(numbers(2)),
                    b"-bm" => op.bump = numbers(1).first().copied().unwrap_or(1.0),
                    b"-boost" | b"-texres" => drop(numbers(1)),
                    b"-clamp" => op.clamp = word(&mut rest) == b"on",
                    b"-blendu" | b"-blendv" | b"-cc" | b"-imfchan" | b"-type" => drop(word(&mut rest)),
                    _ => break,
                }
                l = rest;
            }
            m.maps.insert(key, (name(l), op));
        } else {
            m.values.insert(key, std::iter::from_fn(|| next_f32(&mut l)).collect());
        }
    }
}

fn build_material(d: &Mtl, mat_name: &str, path: &Path, out: &mut Imported) -> Material {
    let mut g = Graph::principled();
    let rgb = |k: &str| d.values.get(k).filter(|v| !v.is_empty()).map(|v| [v[0], *v.get(1).unwrap_or(&v[0]), *v.get(2).unwrap_or(&v[0])].map(|x| if x.is_finite() { x.max(0.0) } else { 0.0 }));
    let one = |k: &str| d.values.get(k).and_then(|v| v.first().copied()).filter(|v| v.is_finite());
    let illum = one("illum").unwrap_or(2.0) as i32;
    let mirror = illum == 3 || illum == 5 || illum == 7;
    g.color("Base Color", rgb("kd").unwrap_or([0.8; 3]));
    // classic exponent -> roughness, as Blender does it
    g.value("Roughness", one("pr").unwrap_or_else(|| 1.0 - (one("ns").unwrap_or(250.0).clamp(0.0, 1000.0) / 1000.0).sqrt()).clamp(0.0, 1.0));
    g.value("Metallic", one("pm").unwrap_or(if mirror { rgb("ka").map_or(0.0, |k| (k[0] + k[1] + k[2]) / 3.0) } else { 0.0 }).clamp(0.0, 1.0));
    if let Some(ks) = rgb("ks") {
        g.value("Specular IOR Level", ((ks[0] + ks[1] + ks[2]) / 3.0).clamp(0.0, 1.0));
    }
    if let Some(n) = one("ni") {
        g.value("IOR", n.clamp(1.0, 4.0));
    }
    let alpha = one("d").or(one("tr").map(|t| 1.0 - t)).unwrap_or(1.0).clamp(0.0, 1.0);
    g.value("Alpha", alpha);
    if let Some(ke) = rgb("ke").filter(|k| *k != [0.0; 3]) {
        g.color("Emission Color", ke);
        g.value("Emission Strength", 1.0);
    }
    if let Some(v) = one("ps") {
        g.value("Sheen Weight", v.clamp(0.0, 1.0));
    }
    if let Some(v) = one("pc") {
        g.value("Coat Weight", v.clamp(0.0, 1.0));
        g.value("Coat Roughness", one("pcr").unwrap_or(0.0).clamp(0.0, 1.0));
    }
    if let Some(v) = one("aniso") {
        g.value("Anisotropic", v.clamp(0.0, 1.0));
        g.value("Anisotropic Rotation", one("anisor").unwrap_or(0.0).clamp(0.0, 1.0));
    }
    if let Some(tf) = one("tf").filter(|_| matches!(illum, 6 | 7 | 9) && alpha == 1.0) {
        g.value("Transmission Weight", tf.clamp(0.0, 1.0));
    }
    let mut picture = |g: &mut Graph, keys: &[&str], label: &str, cs: ColorSpace| -> Option<(String, f32)> {
        let (file, op) = keys.iter().find_map(|k| d.maps.get(*k)).filter(|m| !m.0.is_empty())?;
        let bytes = match read_sibling(path, file, true) {
            Ok(b) if image_kind(&b).is_some() || file.to_lowercase().ends_with(".tga") => b,
            Ok(_) => {
                out.warnings.push(format!("material \"{mat_name}\": \"{}\" is not a picture", shorten(file)));
                return None;
            }
            Err(e) => {
                out.warnings.push(format!("material \"{mat_name}\": {e}"));
                return None;
            }
        };
        let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
        let moved = op.offset != [0.0; 2] || op.scale != [1.0; 2];
        let t = Tex { image: add_image(&mut out.doc, base, bytes, cs), transform: moved.then_some((op.offset, 0.0, op.scale)), extension: if op.clamp { "EXTEND" } else { "REPEAT" }, ..Default::default() };
        g.next_row();
        Some((g.image(&t, label), op.bump))
    };
    if let Some((i, _)) = picture(&mut g, &["map_kd"], "Base Color", ColorSpace::Srgb) {
        g.feed(&(i.clone(), "Color"), "Base Color");
        // cut-out pictures: the same file is used as the alpha map
        if d.maps.get("map_d").map(|m| &m.0) == d.maps.get("map_kd").map(|m| &m.0) {
            g.feed(&(i, "Alpha"), "Alpha");
        }
    }
    if d.maps.get("map_d").map(|m| &m.0) != d.maps.get("map_kd").map(|m| &m.0) {
        if let Some((i, _)) = picture(&mut g, &["map_d"], "Alpha", ColorSpace::NonColor) {
            g.feed(&(i, "Color"), "Alpha");
        }
    }
    for (keys, input, cs) in [(&["map_pr", "map_ns"][..], "Roughness", ColorSpace::NonColor), (&["map_pm", "refl"], "Metallic", ColorSpace::NonColor), (&["map_ks"], "Specular IOR Level", ColorSpace::NonColor), (&["map_ke"], "Emission Color", ColorSpace::Srgb)] {
        if let Some((i, _)) = picture(&mut g, keys, input, cs) {
            if input == "Emission Color" {
                g.value("Emission Strength", 1.0);
            }
            g.feed(&(i, "Color"), input);
        }
    }
    if let Some((i, strength)) = picture(&mut g, &["norm", "map_kn"], "Normal", ColorSpace::NonColor) {
        let n = g.normal_map(&i, strength, "");
        g.feed(&n, "Normal");
    } else if let Some((i, strength)) = picture(&mut g, &["map_bump", "bump"], "Normal", ColorSpace::NonColor) {
        // files called "bump" hold a normal map more often than a height map: blue tells them apart
        let n = if is_normal_map(&g, &i, &out.doc) {
            g.normal_map(&i, strength, "")
        } else {
            let b = g.add("ShaderNodeBump", "", -300.0);
            g.set(&b, "Strength", SocketValue::Float(strength.clamp(0.0, 1.0)));
            g.set(&b, "Distance", SocketValue::Float(0.01));
            g.link(&(i, "Color"), &b, "Height");
            (b, "Normal")
        };
        g.feed(&n, "Normal");
    }
    Material { node_tree: g.tree, ..Default::default() }
}
fn is_normal_map(g: &Graph, node: &str, doc: &Doc) -> bool {
    let Some(i) = g.tree.nodes[node].props.get("image").and_then(|v| v.as_str()).and_then(|n| doc.images.get(n)) else { return false };
    let Some(p) = decode_picture(&i.packed) else { return false };
    let p = p.thumbnail(32, 32).to_rgb8();
    let n = p.pixels().len().max(1) as f32;
    let mean = p.pixels().fold([0.0; 3], |a, q| std::array::from_fn(|k| a[k] + q.0[k] as f32 / n));
    mean[2] > 160.0 && mean[2] > mean[0] + 40.0 && mean[2] > mean[1] + 40.0
}
// ---------------------------------------------------------------- writing

/// Numbers that mean something in five decimals; the shortest text that reads back the same.
fn put(out: &mut Vec<u8>, v: f32) {
    use std::io::Write;
    out.push(b' ');
    if v == 0.0 || !v.is_finite() {
        out.push(b'0');
    } else if v.abs() < 1e-5 || v.abs() >= 1e9 {
        let _ = write!(out, "{v:e}");
    } else {
        let _ = write!(out, "{v}");
    }
}
/// Lines made in parallel, in order.
fn text<T: Sync>(all: &[T], line: impl Fn(&mut Vec<u8>, &T) + Sync) -> Vec<Vec<u8>> {
    all.par_chunks(1 << 14).map(|c| {
        let mut out = Vec::with_capacity(c.len() * 32);
        c.iter().for_each(|v| line(&mut out, v));
        out
    }).collect()
}
fn index(out: &mut Vec<u8>, mut n: usize) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    loop {
        i -= 1;
        d[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&d[i..]);
}
/// Names stand at the end of a line; only line breaks can hurt. Material names must not have spaces
/// for many programs.
fn one_word(n: &str) -> String {
    n.chars().map(|c| if c.is_whitespace() || c.is_control() { '_' } else { c }).collect()
}

pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let mut warnings = vec![];
    let all = world_meshes(doc, o, &mut warnings)?;
    let mut mtl = Vec::new();
    let mut words: IndexMap<String, String> = IndexMap::new();
    for name in all.iter().flat_map(|p| p.materials.iter().flatten()) {
        if !words.contains_key(name) && doc.materials.contains_key(name) {
            let w = unique_name(&one_word(name), |n| words.values().any(|w| w == n));
            words.insert(name.clone(), w);
        }
    }
    let mut pictures = Pictures { doc, dir: path.with_file_name(format!("{}_textures", one_word(&stem(path)))), done: IndexMap::new(), album: Default::default() };
    for (name, word) in &words {
        write_material(doc, name, word, &all, &mut pictures, &mut mtl, &mut warnings)?;
    }

    let mut out: Vec<Vec<u8>> = vec![b"# Genga\n".to_vec()];
    if !words.is_empty() {
        let file = path.with_extension("mtl");
        write_file(&file, &mtl)?;
        out.push(format!("mtllib {}\n", file.file_name().unwrap().to_string_lossy()).into_bytes());
    }
    struct Part {
        out: Vec<Vec<u8>>,
        count: [usize; 3],
        /// per corner: number of its UV and its normal
        uv: Vec<u32>,
        normal: Vec<u32>,
    }
    let parts: Vec<Part> = all.par_iter().map(|p| {
        let m = &p.mesh;
        let mut out = vec![format!("o {}\n", p.name.replace(['\n', '\r'], " ")).into_bytes()];
        // ---- positions, with colours
        let colors: Vec<[f32; 3]> = m.colors.get(m.active_color).filter(|c| !c.data.is_empty()).map_or(vec![], |c| {
            let rgb = |c: [f32; 4]| [0, 1, 2].map(|k| color::linear_to_srgb(c[k].clamp(0.0, 1.0)));
            if c.domain == Domain::Corner {
                let mut sum = vec![(Vec4::ZERO, 0u32); m.vert_count()];
                for (v, c) in m.corner_verts.iter().zip(c.data.iter()) {
                    let s = &mut sum[*v as usize];
                    *s = (s.0 + Vec4::from(*c), s.1 + 1);
                }
                sum.iter().map(|(c, n)| if *n == 0 { [1.0; 3] } else { rgb((*c / *n as f32).to_array()) }).collect()
            } else {
                c.data.iter().map(|c| rgb(*c)).collect()
            }
        });
        let verts: Vec<u32> = (0..m.vert_count() as u32).collect();
        out.extend(text(&verts, |b, v| {
            b.push(b'v');
            from_genga(m.positions[*v as usize]).to_array().iter().for_each(|x| put(b, *x));
            colors.get(*v as usize).into_iter().flatten().for_each(|x| put(b, *x));
            b.push(b'\n');
        }));
        // ---- UVs and normals, each different one once
        let uv: Vec<Vec3> = m.uv_maps.get(m.active_uv).map_or(vec![], |u| u.data.iter().map(|v| v.extend(0.0)).collect());
        let normals: Vec<Vec3> = corner_normals(m).par_iter().map(|n| (from_genga(*n) * 1e4).round() / 1e4 + Vec3::ZERO).collect();
        let (uv_at, uv_first) = weld(&uv);
        let (n_at, n_first) = weld(&normals);
        out.extend(text(&uv_first, |b, i| {
            b.extend(b"vt");
            uv[*i as usize].truncate().to_array().iter().for_each(|x| put(b, *x));
            b.push(b'\n');
        }));
        out.extend(text(&n_first, |b, i| {
            b.extend(b"vn");
            normals[*i as usize].to_array().iter().for_each(|x| put(b, *x));
            b.push(b'\n');
        }));
        Part { count: [m.vert_count(), uv_first.len(), n_first.len()], out, uv: uv_at, normal: n_at }
    }).collect();
    let mut at = [1usize; 3];
    for (Part { out: head, count, uv: uv_at, normal: n_at }, p) in parts.into_iter().zip(&all) {
        let m = &p.mesh;
        out.extend(head);
        // ---- faces, in stretches with one material and smoothing
        let faces: Vec<u32> = (0..m.face_count() as u32).collect();
        let key = |f: u32| (m.material_of(f as usize), m.is_smooth(f as usize));
        let mut last = (u32::MAX, true);
        let named = p.materials.iter().flatten().any(|n| words.contains_key(n));
        for run in faces.chunk_by(|a, b| key(*a) == key(*b)) {
            let k = key(run[0]);
            if named && k.0 != last.0 {
                let w = p.materials.get(k.0 as usize).and_then(|n| words.get(n.as_ref()?));
                out.push(format!("usemtl {}\n", w.map_or("(null)", |w| w)).into_bytes());
            }
            if k.1 != last.1 || last.0 == u32::MAX {
                out.push(if k.1 { b"s 1\n".to_vec() } else { b"s off\n".to_vec() });
            }
            last = k;
            out.extend(text(run, |b, f| {
                b.push(b'f');
                for c in m.face_range(*f as usize) {
                    b.push(b' ');
                    index(b, at[0] + m.corner_verts[c] as usize);
                    b.push(b'/');
                    if !uv_at.is_empty() {
                        index(b, at[1] + uv_at[c] as usize);
                    }
                    b.push(b'/');
                    index(b, at[2] + n_at[c] as usize);
                }
                b.push(b'\n');
            }));
        }
        // ---- edges without a face
        let mut used = vec![false; m.edge_count()];
        m.corner_edges.iter().for_each(|e| used[*e as usize] = true);
        let loose: Vec<[u32; 2]> = m.edges.iter().zip(&used).filter(|e| !e.1).map(|e| *e.0).collect();
        out.extend(text(&loose, |b, e| {
            b.push(b'l');
            for v in e {
                b.push(b' ');
                index(b, at[0] + *v as usize);
            }
            b.push(b'\n');
        }));
        (0..3).for_each(|k| at[k] += count[k]);
    }
    write_pieces(path, &out)?;
    Ok(warnings)
}

/// Pictures next to the file, each written once.
struct Pictures<'a> {
    doc: &'a Doc,
    dir: std::path::PathBuf,
    /// image name -> path as the material file has it
    done: IndexMap<String, Option<String>>,
    album: crate::bake::Album,
}
impl Pictures<'_> {
    fn save(&mut self, name: &str, bytes: &[u8], ext: &str) -> Result<String> {
        let clean: String = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default().chars().map(|c| if c.is_alphanumeric() || "-_.()".contains(c) { c } else { '_' }).take(80).collect();
        let folder = self.dir.file_name().unwrap().to_string_lossy().into_owned();
        let taken = |n: &str| self.done.values().flatten().any(|d| d.eq_ignore_ascii_case(&format!("{folder}/{n}.{ext}")));
        let file = format!("{}.{ext}", unique_name(if clean.is_empty() { "picture" } else { &clean }, taken));
        write_file(&self.dir.join(&file), bytes)?;
        Ok(format!("{folder}/{file}"))
    }
    fn original(&mut self, image: &str) -> Result<Option<String>> {
        if let Some(d) = self.done.get(image) {
            return Ok(d.clone());
        }
        let p = self.doc.images.get(image).and_then(|i| pbr::portable(self.doc, i));
        let saved = p.map(|(b, ext)| self.save(image, &b, ext)).transpose()?;
        self.done.insert(image.into(), saved.clone());
        Ok(saved)
    }
}

fn write_material(doc: &Doc, name: &str, word: &str, all: &[Placed], pictures: &mut Pictures, out: &mut Vec<u8>, warnings: &mut Vec<String>) -> Result<()> {
    use pbr::*;
    use std::io::Write;
    let m = &doc.materials[name];
    let tree = flat(doc, &m.node_tree);
    let mut r = Reader::new(doc, &tree, &pictures.album);
    pictures.album.trim();
    let mut s = r.surface();
    s.plain();
    let mut warn = |w: String| warnings.push(format!("material \"{name}\": {w}"));
    s.warnings.drain(..).for_each(&mut warn);
    // the UVs of everything with this material
    let bounds = |_: &str| {
        let mut b = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for p in all.iter().filter(|p| p.materials.iter().flatten().any(|m| m == name)) {
            for v in p.mesh.uv_maps.get(p.mesh.active_uv).into_iter().flat_map(|u| u.data.iter()) {
                b = (b.0.min(*v), b.1.max(*v));
            }
        }
        if b.0.is_finite() && b.1.is_finite() { b } else { (Vec2::ZERO, Vec2::ONE) }
    };
    let average = |p: &Prop| p.constant().or(p.plain.as_ref().map(|p| p.factor)).unwrap_or(Vec4::ONE);
    let num = |k: &str| average(s.get(k)).x;
    let mut line = |k: &str, v: &[f32]| {
        out.extend(k.as_bytes());
        v.iter().for_each(|v| put(out, (*v * 1e6).round() / 1e6));
        out.push(b'\n');
    };
    let (color, rough, metal, spec) = (average(s.get("Base Color")), num("Roughness"), num("Metallic"), num("Specular IOR Level"));
    let glass = num("Transmission Weight");
    let alpha = if s.alpha == Alpha::Opaque { 1.0 } else { average(s.get("Alpha")).x };
    let glow = average(s.get("Emission Color")).truncate() * num("Emission Strength");
    line(&format!("newmtl {word}"), &[]);
    line("Ns", &[(1.0 - rough).clamp(0.0, 1.0).powi(2) * 1000.0]);
    line("Ka", &[metal.max(0.0); 3]);
    line("Kd", &color.to_array()[..3]);
    line("Ks", &[spec; 3]);
    line("Ke", &glow.to_array());
    line("Ni", &[num("IOR")]);
    line("d", &[alpha]);
    if glass > 0.0 {
        line("Tf", &[glass; 3]);
    }
    line("illum", &[if glass > 0.0 { 6.0 } else if metal > 0.0 { 3.0 } else { 2.0 }]);
    line("Pr", &[rough]);
    line("Pm", &[metal]);
    for (key, k) in [("Ps", "Sheen Weight"), ("Pc", "Coat Weight"), ("Pcr", "Coat Roughness"), ("aniso", "Anisotropic"), ("anisor", "Anisotropic Rotation")] {
        if num(k) != 0.0 && (key != "Pcr" || num("Coat Weight") != 0.0) {
            line(key, &[num(k)]);
        }
    }

    let options = |t: &Tex| {
        let mut o = String::new();
        if let Some((l, r, s)) = t.transform {
            if r != 0.0 {
                return None;
            }
            o += &format!(" -o {} {} 0 -s {} {} 1", l[0], l[1], s[0], s[1]);
        }
        if t.extension == "EXTEND" {
            o += " -clamp on";
        }
        Some(o)
    };
    let mut color_file = None;
    for (key, k, srgb) in [("map_Kd", "Base Color", true), ("map_d", "Alpha", false), ("map_Pr", "Roughness", false), ("map_Pm", "Metallic", false), ("map_Ks", "Specular IOR Level", false), ("map_Ke", "Emission Color", true)] {
        let p = s.get(k);
        if p.constant().is_some() || (k == "Alpha" && s.alpha == Alpha::Opaque) || (k == "Emission Color" && s.get("Emission Strength").constant() == Some(bake::grey(0.0))) {
            continue;
        }
        let Some(plain) = &p.plain else {
            // fall through to the drawn picture
            draw_picture(&r, p, k, srgb, &bounds, word, key, pictures, out, &mut warn, &options)?;
            continue;
        };
        if plain.colors.is_some() {
            if plain.pic.is_none() {
                continue; // the colours are in the mesh
            }
            warn("vertex colours over a picture are not possible in this format".into());
        }
        let white = plain.factor.truncate().abs_diff_eq(Vec3::ONE, 1e-4);
        let (t, channel) = plain.pic.as_ref().expect("not constant");
        let space = doc.images[&t.image].colorspace == ColorSpace::Srgb;
        let whole = *channel == Channel::Rgb || r.picture(&t.image).is_some_and(|i| i.is_grey() && *channel != Channel::One(3));
        // "map_d" of a picture that is also the colour means its alpha
        let shared = k == "Alpha" && *channel == Channel::One(3) && color_file.as_ref() == Some(&t.image);
        match options(t).filter(|_| white && (shared || whole && space == srgb)) {
            Some(op) => {
                if let Some(f) = pictures.original(&t.image)? {
                    let _ = writeln!(out, "{key}{op} {f}");
                    if k == "Base Color" {
                        color_file = Some(t.image.clone());
                    }
                }
            }
            None => draw_picture(&r, p, k, srgb, &bounds, word, key, pictures, out, &mut warn, &options)?,
        }
    }
    if let Some((t, strength)) = &s.normal {
        if let (Some(op), Some(f)) = (options(t), pictures.original(&t.image)?) {
            let bm = if *strength != 1.0 { format!(" -bm {strength}") } else { String::new() };
            let _ = writeln!(out, "map_Bump{bm}{op} {f}");
        }
    }
    out.push(b'\n');
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn draw_picture(r: &pbr::Reader, p: &pbr::Prop, k: &str, srgb: bool, bounds: &dyn Fn(&str) -> (Vec2, Vec2), word: &str, key: &str, pictures: &mut Pictures, out: &mut Vec<u8>, warn: &mut dyn FnMut(String), options: &dyn Fn(&Tex) -> Option<String>) -> Result<()> {
    use std::io::Write;
    // factors go into the picture: many readers ignore them when there is one
    let whole = pbr::Prop { value: match &p.value { bake::Source::Is(v) => bake::Source::Is(*v), bake::Source::Varies(f) => bake::Source::Varies(Box::new(f)) }, plain: None, uv: p.uv.clone(), colors: p.colors, size: p.size };
    match pbr::combine(r, &[(pbr::WHOLE, &whole)], Vec4::ONE, srgb, bounds) {
        Ok(c) => {
            let name = format!("{word}_{}", k.to_lowercase().replace(' ', "_"));
            let f = pictures.save(&name, &gltf::png(&c.image), "png")?;
            pictures.done.insert(name, Some(f.clone()));
            let _ = writeln!(out, "{key}{} {f}", options(&c.place).unwrap_or_default());
        }
        Err(e) => warn(format!("the picture of \"{k}\" was left out: {e}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("genga-io-obj-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn read(d: &Path, text: &str) -> Imported {
        std::fs::write(d.join("a.obj"), text).unwrap();
        crate::import(d.join("a.obj"), &ImportOptions::default()).unwrap()
    }

    #[test]
    fn numbers_from_the_end_polygons_and_smoothing() {
        let d = folder("read");
        let r = read(&d, "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0.5 1.5 0 1 0 0\nvt 0 0\nvt 1 0\nvt 1 1\no House\ns 1\nf -5/-3 -4/-2 -3/-1 5 -2\ns off\nf 1 3 2\nf 1 1 2\nf 1 2 99\nl 1 5 2\n");
        let m = r.doc.mesh_of("House").unwrap();
        m.validate().unwrap();
        assert_eq!((m.vert_count(), m.face_count(), m.corner_count()), (5, 2, 8));
        assert_eq!(m.face_verts(0), [0, 1, 2, 4, 3]);
        assert_eq!(m.positions[2], vec3(1.0, 0.0, 1.0), "Y up became Z up");
        assert_eq!((m.is_smooth(0), m.is_smooth(1)), (true, false));
        assert_eq!(m.uv_maps[0].data[2], vec2(1.0, 1.0));
        assert_eq!(m.colors[0].data[4], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(m.edges.iter().filter(|e| e.contains(&4)).count(), 4, "two of the face, two loose");
        assert!(r.warnings.iter().any(|w| w.starts_with("2 faces were left out")), "{:?}", r.warnings);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn there_and_back() {
        let d = folder("back");
        let mut doc = Doc::empty();
        let mut m = Primitive::from_name("cube").unwrap().build();
        m.touch();
        m.uv_maps = vec![UvMap { name: "UVMap".into(), data: (0..24).map(|i| vec2(i as f32 * 0.1, 0.123_456_78 * i as f32)).collect() }];
        m.colors = vec![ColorAttribute { name: "Color".into(), domain: Domain::Point, data: (0..8).map(|i| [i as f32 / 8.0, 0.5, 0.25, 1.0]).collect() }];
        m.face_material = vec![0, 1, 0, 1, 0, 1].into();
        m.face_smooth = vec![1, 1, 0, 0, 0, 0].into();
        let mut blue = Material::simple([0.1, 0.2, 0.7], 1.0, 0.25);
        let picture = gltf::png(&image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(4, 4, |x, y| image::Rgb([x as u8 * 60, y as u8 * 60, 9]))));
        let i = add_image(&mut doc, "Checks.png", picture.clone(), ColorSpace::Srgb);
        let mut g = Graph::principled();
        let t = g.image(&Tex { image: i, ..Default::default() }, "");
        g.feed(&(t, "Color"), "Base Color");
        g.value("Alpha", 0.5);
        blue.diffuse_color = None;
        doc.add_material("Blue Metal", blue);
        doc.add_material("Picture", Material { node_tree: g.tree, ..Default::default() });
        m.materials = vec![Some("Blue Metal".into()), Some("Picture".into())];
        doc.add_mesh("M", m.clone());
        let mut o = Object::new(ObjectData::Mesh("M".into()));
        (o.location, o.scale) = (vec3(1.0, 2.0, 3.0), vec3(1.0, -2.0, 1.0));
        let to_world = o.matrix_basis();
        doc.add_object("Box", o);
        let w = crate::export(d.join("sub dir/x.obj"), &doc, &ExportOptions::default()).unwrap();
        assert!(w.is_empty(), "{w:?}");
        let r = crate::import(d.join("sub dir/x.obj"), &ImportOptions::default()).unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let b = r.doc.mesh_of("Box").unwrap();
        b.validate().unwrap();
        assert_eq!((b.vert_count(), b.face_count()), (8, 6));
        for v in 0..8 {
            assert!(b.positions[v].abs_diff_eq(to_world.transform_point3(m.positions[v]), 1e-6));
            assert!(Vec4::from(b.colors[0].data[v]).abs_diff_eq(Vec4::from(m.colors[0].data[v]), 1e-6));
        }
        let uvs = |m: &Mesh, f: usize| m.face_range(f).map(|c| (m.corner_verts[c], m.uv_maps[0].data[c])).collect::<Vec<_>>();
        for f in 0..6 {
            // mirrored: the other way round
            assert_eq!(uvs(b, f), uvs(&m, f).into_iter().rev().collect::<Vec<_>>());
            assert_eq!(b.is_smooth(f), m.is_smooth(f));
            assert_eq!(b.materials[b.material_of(f) as usize].as_ref().unwrap().as_str(), ["Blue_Metal", "Picture"][f % 2]);
            assert!(b.face_normals()[f].dot(b.face_center(f) - vec3(1.0, 2.0, 3.0)) > 0.0);
        }
        let blue = &r.doc.materials["Blue_Metal"].node_tree.nodes["Principled BSDF"];
        assert_eq!(blue.inputs["Base Color"].as_rgba(), [0.1, 0.2, 0.7, 1.0]);
        assert_eq!((blue.inputs["Metallic"].as_f32(), blue.inputs["Roughness"].as_f32()), (1.0, 0.25));
        assert_eq!(*r.doc.images["Checks.png"].packed, *picture, "the file itself, not a new one");
        assert_eq!(r.doc.materials["Picture"].node_tree.nodes["Principled BSDF"].inputs["Alpha"].as_f32(), 0.5);
        std::fs::remove_dir_all(d).unwrap();
    }
}
