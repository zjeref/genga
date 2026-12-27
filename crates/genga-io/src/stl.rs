//! STL: triangles without anything else, binary or text. Z is up already.

use crate::{build::*, text, *};
use rayon::prelude::*;

pub fn import(path: &Path, o: &ImportOptions) -> Result<Imported> {
    let bytes = read_file(path)?;
    let mut out = Imported::default();
    let (mesh, name) = parse(&bytes, scale_or(o, 1.0), &mut out.warnings).map_err(|e| Error::io(path, e))?;
    let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| stem(path));
    add_mesh_object(&mut out.doc, &name, mesh);
    Ok(out)
}

pub fn parse(b: &[u8], scale: f32, warnings: &mut Vec<String>) -> Result<(Mesh, Option<String>)> {
    let count = b.get(80..84).map(|c| u32::from_le_bytes(c.try_into().unwrap()) as usize);
    let looks_text = b.trim_ascii_start().starts_with(b"solid") && b[..b.len().min(4096)].windows(5).any(|w| w == b"facet" || w == b"endso");
    let (points, name) = match count {
        // many binary files start with "solid" too: the size decides
        Some(n) if n.checked_mul(50).and_then(|s| s.checked_add(84)) == Some(b.len()) || !looks_text => {
            let have = (b.len() - 84) / 50;
            if have < n {
                warnings.push(format!("the file is cut off: {n} triangles announced, {have} found"));
            }
            (binary(&b[84..84 + have.min(n) * 50]), None)
        }
        _ if looks_text => ascii(b, warnings)?,
        _ => return Err(Error::invalid("not an STL file")),
    };
    if points.len() > u32::MAX as usize / 2 {
        return Err(Error::unsupported("more than 700 million triangles"));
    }
    let (mut corners, unique) = weld(&points);
    let positions: Vec<Vec3> = unique.par_iter().with_min_len(4096).map(|i| points[*i as usize] * scale).collect();
    let bad = |t: &[u32]| t[0] == t[1] || t[1] == t[2] || t[0] == t[2] || t.iter().any(|v| !positions[*v as usize].is_finite());
    let dropped = corners.par_chunks_exact(3).with_min_len(4096).filter(|t| bad(t)).count();
    if dropped > 0 {
        corners = corners.chunks_exact(3).filter(|t| !bad(t)).flatten().copied().collect();
        warnings.push(format!("{dropped} triangles without area were left out"));
    }
    let mut m = mesh(positions, Polygons::triangles(corners), &[]);
    if dropped > 0 {
        drop_unused(&mut m);
    }
    Ok((m, name))
}

fn binary(b: &[u8]) -> Vec<Vec3> {
    b.par_chunks_exact(50).with_min_len(4096).flat_map_iter(|t| (0..3).map(move |k| le_vec3(&t[12 + k * 12..]))).collect()
}

fn ascii(b: &[u8], warnings: &mut Vec<String>) -> Result<(Vec<Vec3>, Option<String>)> {
    let first = text::lines(b).next().unwrap_or(b"");
    let name = text::name(first.trim_ascii_start().strip_prefix(b"solid").unwrap_or(b""));
    let parts: Vec<(Vec<Vec3>, usize)> = text::chunks(b, rayon::current_num_threads() * 4)
        .into_par_iter()
        .map(|c| {
            let (mut v, mut bad) = (vec![], 0);
            for mut l in text::lines(c) {
                if text::word(&mut l).eq_ignore_ascii_case(b"vertex") {
                    let p = [(); 3].map(|_| text::next_f32(&mut l));
                    bad += p.contains(&None) as usize;
                    v.push(Vec3::from(p.map(|x| x.unwrap_or(f32::NAN))));
                }
            }
            (v, bad)
        })
        .collect();
    let bad: usize = parts.iter().map(|p| p.1).sum();
    if bad > 0 {
        warnings.push(format!("{bad} vertex lines could not be read"));
    }
    let mut points = parts.into_iter().map(|p| p.0).collect::<Vec<_>>().concat();
    if points.len() % 3 != 0 {
        warnings.push("the file ends in the middle of a triangle".into());
        points.truncate(points.len() / 3 * 3);
    }
    Ok((points, Some(name)))
}

/// Binary STL of all meshes as they stand in the world.
pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let mut warnings = vec![];
    let meshes = world_meshes(doc, o, &mut warnings)?;
    let mut out = Vec::with_capacity(84 + meshes.iter().map(|m| m.mesh.tri_count()).sum::<usize>() * 50);
    let mut head = b"binary STL written by Genga".to_vec();
    head.resize(84, 0);
    out.extend(head);
    for w in &meshes {
        let m = &w.mesh;
        let (tris, _) = m.triangulate();
        let rows: Vec<[u8; 50]> = tris.par_iter().with_min_len(4096).map(|t| {
            let p = t.map(|c| m.positions[m.corner_verts[c as usize] as usize]);
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let mut r = [0u8; 50];
            r[..48].copy_from_slice(bytemuck::cast_slice(&[n, p[0], p[1], p[2]]));
            r
        }).collect();
        out.extend(rows.as_flattened());
    }
    let n = (out.len() - 84) / 50;
    let n = u32::try_from(n).map_err(|_| Error::unsupported("more than 4 billion triangles in one STL file"))?;
    out[80..84].copy_from_slice(&n.to_le_bytes());
    write_file(path, &out)?;
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRIANGLE: &str = "solid my part\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1e0 0\n  endloop\n endfacet\n facet normal 0 0 1\n  outer loop\n   vertex 1 0 0\n   vertex 1 1 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid my part\n";
    #[test]
    fn text_file() {
        let mut w = vec![];
        let (m, name) = parse(TRIANGLE.as_bytes(), 2.0, &mut w).unwrap();
        m.validate().unwrap();
        assert_eq!((m.vert_count(), m.face_count(), m.edge_count(), name.as_deref()), (4, 2, 5, Some("my part")));
        assert_eq!(m.bounds().max, vec3(2.0, 2.0, 0.0));
        assert!(w.is_empty());
    }
    #[test]
    fn broken_files_do_not_crash() {
        let mut w = vec![];
        assert!(parse(b"", 1.0, &mut w).is_err());
        assert!(parse(b"hello", 1.0, &mut w).is_err());
        assert!(parse(b"solid\nfacet\nvertex 1 2\nvertex", 1.0, &mut w).is_ok());
        let mut b = vec![0u8; 84 + 75];
        b[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
        w.clear();
        let (m, _) = parse(&b, 1.0, &mut w).unwrap();
        assert_eq!(m.face_count(), 0);
        assert_eq!(w.len(), 2, "{w:?}");
    }
}
